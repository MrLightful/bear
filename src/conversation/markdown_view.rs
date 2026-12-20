mod mermaid;
mod response_image;
pub(super) use response_image::load_github_avatar;

use super::{
    Desktop, attachments,
    document_tabs::{Document, open_workspace_file},
    history_at_bottom, pull_requests, suggestions,
    transcript::transcript_muted,
};
use crate::github::Checkout;
use anyhow::{Context as _, Result, ensure};
use gpui::{prelude::*, *};
use gpui_component::{
    ActiveTheme, Icon, IconName, h_flex,
    text::{LINK_ICON_SPACE, LinkHandler, LinkPreview, TextView, TextViewStyle},
    v_flex,
};
use markdown::mdast::Node;
use percent_encoding::percent_decode_str;
use std::{
    borrow::Cow,
    cell::Cell,
    path::{Component, Path, PathBuf},
    rc::Rc,
    sync::Arc,
};

pub(crate) fn prose(
    id: String,
    source: &str,
    response: ResponseRenderContext<'_>,
    window: &mut Window,
    cx: &mut App,
) -> Div {
    // A keyed entry follows the rendered response. Leave large messages
    // uncached so expanding one cannot retain a second large parse tree.
    const MAX_CACHED_SOURCE_BYTES: usize = 16 * 1024;
    let markdown = if source.len() <= MAX_CACHED_SOURCE_BYTES {
        let parsed =
            window.use_keyed_state(SharedString::from(format!("prose/{id}")), cx, |_, _| {
                Arc::new(Markdown::parse(source.to_owned(), false))
            });
        if parsed.read(cx).source != source {
            parsed.update(cx, |parsed, _| {
                *parsed = Arc::new(Markdown::parse(source.to_owned(), false));
            });
        }
        parsed.read(cx).clone()
    } else {
        Arc::new(Markdown::parse(source.to_owned(), false))
    };
    if (source.contains('#') || source.contains("https://github.com/"))
        && let Some(checkout) = &response.pull_requests
        && let Some(root) = &markdown.root
        && let Some(linked) = pull_requests::link_prose(
            source,
            root,
            checkout,
            response.pull_request_repositories,
            response.executor,
            cx,
        )
    {
        return Markdown::parse(linked, false).render_blocks(
            id,
            source,
            Some(&response),
            None,
            window,
            cx,
        );
    }
    markdown.render_blocks(id, source, Some(&response), None, window, cx)
}

pub(super) fn has_caption_references(text: &str) -> bool {
    !suggestions::mention_references(text).is_empty()
        || !pull_requests::caption_links(text).is_empty()
}

pub(super) fn mention_preview() -> gpui_component::text::LinkPreview {
    gpui_component::text::LinkPreview {
        icon: |_| None,
        pill: suggestions::pill_icon,
        tooltip: Arc::new(|_, _, _| None),
        on_layout: {
            #[cfg(all(feature = "qualification", target_os = "macos"))]
            {
                Some(|url, bounds, cx| {
                    if !crate::qualification::scripted() {
                        return;
                    }
                    let label = if pull_requests::Reference::from_url(url).is_some() {
                        format!("pr-link/{url}")
                    } else if let Some(label) = suggestions::pill_label(url) {
                        format!("Mention/{label}")
                    } else {
                        return;
                    };
                    crate::qualification::observe_bounds(label.into(), bounds, cx);
                })
            }
            #[cfg(not(all(feature = "qualification", target_os = "macos")))]
            {
                None
            }
        },
    }
}

pub(crate) fn caption(
    id: String,
    text: &str,
    width: Pixels,
    github: Option<(Checkout, tokio::runtime::Handle)>,
    window: &mut Window,
    cx: &mut App,
) -> Option<Div> {
    let mut references = suggestions::mention_references(text)
        .into_iter()
        .map(|mention| {
            let markdown = mention.pill_markdown();
            (mention.range, mention.label, markdown, true)
        })
        .collect::<Vec<_>>();
    if github.is_some() {
        references.extend(pull_requests::caption_links(text).into_iter().map(|link| {
            let markdown = link.markdown();
            (link.range, link.pr.label(), markdown, false)
        }));
    }
    if references.is_empty() {
        return None;
    }
    references.sort_by_key(|(range, _, _, _)| range.start);
    let mut source = String::new();
    let mut visible = String::new();
    let mut end = 0;
    for (range, label, markdown, pill) in references {
        if range.start < end {
            continue;
        }
        let prefix = &text[end..range.start];
        escape_caption(prefix, &mut source);
        visible.push_str(prefix);
        visible.push_str(LINK_ICON_SPACE);
        visible.push_str(&label);
        if pill {
            visible.push_str("\u{202f}\u{202f}");
        }
        source.push_str(&markdown);
        end = range.end;
    }
    escape_caption(&text[end..], &mut source);
    visible.push_str(&text[end..]);
    let style = window.text_style();
    let caption_size = rems(0.875);
    let font_size = caption_size.to_pixels(window.rem_size());
    let run = style.to_run(visible.len());
    let width = window
        .text_system()
        .shape_text(visible.into(), font_size, &[run], None, None)
        .map_or(width, |lines| {
            let measured = lines
                .iter()
                .map(|line| line.width())
                .fold(px(0.), Pixels::max);
            (measured.ceil() + px(1.)).min(width)
        });
    Some(
        div()
            .w(width)
            .max_w_full()
            .min_w_0()
            .text_size(caption_size)
            .line_height(attachments::MESSAGE_LINE_HEIGHT)
            .child(
                TextView::markdown(SharedString::from(id), source, window, cx)
                    .style(TextViewStyle {
                        highlight_theme: cx.theme().highlight_theme.clone(),
                        is_dark: cx.theme().mode.is_dark(),
                        inline_code_radius: crate::ui::INLINE_CHIP_RADIUS,
                        ..Default::default()
                    })
                    .link_preview(github.map_or_else(mention_preview, |(checkout, executor)| {
                        pull_requests::link_preview(checkout, executor)
                    }))
                    .on_link_click(Arc::new(|url, _, cx| pull_requests::open_link(url, cx)))
                    .selectable(true),
            ),
    )
}

fn escape_caption(text: &str, output: &mut String) {
    for ch in text.chars() {
        match ch {
            '\n' => output.push_str("  \n"),
            ' ' => output.push_str("&#32;"),
            '\t' => output.push_str("&#9;"),
            '\r' => (),
            ch => {
                if ch.is_ascii_punctuation() {
                    output.push('\\');
                }
                output.push(ch);
            }
        }
    }
}

#[cfg(unix)]
pub(crate) use suggestions::contains_mention_links;

pub(crate) fn contains_mermaid_fence(source: &str) -> bool {
    source.lines().any(|line| {
        ["```", "~~~"].iter().any(|marker| {
            line.split_once(marker).is_some_and(|(_, info)| {
                info.trim_start_matches(['`', '~'])
                    .split_whitespace()
                    .next()
                    .is_some_and(mermaid::is_language)
            })
        })
    })
}

pub(crate) struct ResponseRenderContext<'a> {
    pub(crate) run: &'a huggler::RunId,
    pub(crate) checkout: Option<&'a Path>,
    pub(crate) pull_requests: Option<crate::github::Checkout>,
    pub(crate) pull_request_repositories: &'a [String],
    pub(crate) desktop: Option<WeakEntity<Desktop>>,
    pub(crate) executor: &'a tokio::runtime::Handle,
    pub(crate) preview_scroll: PreviewScroll,
}

#[derive(Clone)]
pub(crate) enum PreviewScroll {
    Deferred(Rc<Cell<bool>>),
    Immediate(ScrollHandle),
}

impl PreviewScroll {
    fn content_changed(&self) {
        match self {
            Self::Deferred(changed) => changed.set(true),
            Self::Immediate(scroll) => {
                if history_at_bottom(scroll) {
                    scroll.scroll_to_bottom();
                }
            }
        }
    }
}

pub(super) struct Markdown {
    source: String,
    root: Option<markdown::mdast::Root>,
    definitions: String,
    document: bool,
}

impl Markdown {
    pub(super) fn new(source: &str) -> Self {
        Self::parse(safe_markdown(source, false, false), true)
    }

    pub(super) fn message(source: &str) -> Self {
        Self::parse(safe_markdown(source, true, false), false)
    }

    fn parse(source: String, document: bool) -> Self {
        let root = match markdown::to_mdast(&source, &markdown::ParseOptions::gfm()) {
            Ok(Node::Root(root)) => Some(root),
            _ => None,
        };
        let definitions = root
            .iter()
            .flat_map(|root| &root.children)
            .filter(|node| matches!(node, Node::Definition(_)))
            .filter_map(|node| node_source(node, &source))
            .collect::<Vec<_>>()
            .join("\n");
        Self {
            source,
            root,
            definitions,
            document,
        }
    }

    pub(super) fn render(
        &self,
        id: String,
        raw: &str,
        heading: Option<(&str, &ScrollHandle)>,
        window: &mut Window,
        cx: &mut App,
    ) -> Div {
        self.render_blocks(id, raw, None, heading, window, cx)
    }

    fn render_blocks(
        &self,
        id: String,
        raw: &str,
        response: Option<&ResponseRenderContext<'_>>,
        heading: Option<(&str, &ScrollHandle)>,
        window: &mut Window,
        cx: &mut App,
    ) -> Div {
        let document = self.document;
        let mut body = v_flex()
            .w_full()
            .min_w_0()
            .gap_2()
            .text_sm()
            .line_height(relative(1.55))
            .when(document, |body| body.gap_3().line_height(relative(1.65)));
        let Some(root) = &self.root else {
            return body.child(raw.to_owned());
        };
        let on_link_click = response.and_then(workspace_link_handler);
        let link_preview = response.and_then(|response| {
            Some(pull_requests::link_preview(
                response.pull_requests.clone()?,
                response.executor.clone(),
            ))
        });
        let anchor = heading.and_then(|(fragment, scroll)| {
            Some((
                heading_index(root, fragment)?,
                ScrollAnchor::for_handle(scroll.clone()),
            ))
        });
        let blocks = MarkdownBlock {
            source: &self.source,
            definitions: &self.definitions,
            in_list: false,
            quote_depth: 0,
            document,
            images: response,
            on_link_click: on_link_click.as_ref(),
            link_preview: link_preview.as_ref(),
            root,
        };
        for (index, node) in root.children.iter().enumerate() {
            if let Some(block) = blocks.render(node, &format!("{id}-{index}"), window, cx) {
                body = match anchor.as_ref().filter(|(target, _)| index == *target) {
                    Some((_, anchor)) => body.child(
                        div()
                            .id("markdown-heading-anchor")
                            .anchor_scroll(Some(anchor.clone()))
                            .child(block),
                    ),
                    None => body.child(block),
                };
            }
        }
        if let Some((_, anchor)) = anchor {
            anchor.scroll_to(window, cx);
            window.on_next_frame(|window, _| window.refresh());
        }
        body
    }
}

fn heading_index(root: &markdown::mdast::Root, fragment: &str) -> Option<usize> {
    let mut slugs = std::collections::HashSet::new();
    root.children.iter().enumerate().find_map(|(index, node)| {
        if !matches!(node, Node::Heading(_)) {
            return None;
        }
        let base: String = node
            .to_string()
            .chars()
            .flat_map(char::to_lowercase)
            .filter_map(|c| match c {
                ' ' => Some('-'),
                '-' | '_' => Some(c),
                c if c.is_alphanumeric() => Some(c),
                _ => None,
            })
            .collect();
        let mut slug = base.clone();
        for suffix in 1.. {
            if slugs.insert(slug.clone()) {
                break;
            }
            slug = format!("{base}-{suffix}");
        }
        (slug == fragment).then_some(index)
    })
}

struct MarkdownBlock<'a> {
    source: &'a str,
    definitions: &'a str,
    in_list: bool,
    quote_depth: usize,
    document: bool,
    images: Option<&'a ResponseRenderContext<'a>>,
    on_link_click: Option<&'a LinkHandler>,
    link_preview: Option<&'a LinkPreview>,
    root: &'a markdown::mdast::Root,
}

impl MarkdownBlock<'_> {
    fn render(&self, node: &Node, id: &str, window: &mut Window, cx: &mut App) -> Option<Div> {
        match node {
            // GPUI Component's intrinsic list layout can under-measure wrapped
            // rows. Give each marker and its contents separate flex columns.
            Node::List(list) => Some(
                v_flex()
                    .gap_1()
                    .children(
                        list.children
                            .iter()
                            .enumerate()
                            .filter_map(|(index, node)| {
                                let Node::ListItem(item) = node else {
                                    return None;
                                };
                                let marker = match list.start {
                                    Some(start) => {
                                        format!("{}.", u64::from(start) + index as u64)
                                    }
                                    _ => "•".into(),
                                };
                                let children = Self {
                                    in_list: true,
                                    ..*self
                                }
                                .children(
                                    &item.children,
                                    &format!("{id}-{index}"),
                                    window,
                                    cx,
                                );
                                Some(
                                    h_flex()
                                        .items_start()
                                        .gap_2()
                                        .child(
                                            div()
                                                .min_w(px(14.))
                                                .text_right()
                                                .text_color(transcript_muted(cx))
                                                .children(item.checked.is_none().then_some(marker))
                                                .children(item.checked.map(|checked| {
                                                    div()
                                                        .mt_1()
                                                        .size_3()
                                                        .border_1()
                                                        .rounded_sm()
                                                        .border_color(cx.theme().border)
                                                        .when(checked, |div| {
                                                            div.child(
                                                                Icon::new(IconName::Check).size_3(),
                                                            )
                                                        })
                                                })),
                                        )
                                        .child(children.flex_1().min_w_0()),
                                )
                            }),
                    ),
            ),
            Node::Definition(_) => None,
            Node::Code(code)
                if code.lang.as_deref().is_some_and(mermaid::is_language)
                    && node_source(node, self.source).is_some_and(mermaid::is_closed) =>
            {
                let Some(images) = self.images else {
                    return self.text_block(node, id, window, cx);
                };
                Some(mermaid::render(
                    id,
                    &code.value,
                    |window, cx| self.text_block(node, id, window, cx),
                    images.preview_scroll.clone(),
                    window,
                    cx,
                ))
            }
            Node::Paragraph(paragraph) if self.images.is_some() => self
                .response_paragraph(node, &paragraph.children, id, window, cx)
                .or_else(|| self.text_block(node, id, window, cx)),
            Node::Blockquote(quote) if self.images.is_some() && contains_custom_block(node) => {
                Some(
                    Self {
                        quote_depth: self.quote_depth + 1,
                        ..*self
                    }
                    .children(&quote.children, id, window, cx)
                    .pl_3()
                    .border_l_2()
                    .border_color(cx.theme().border),
                )
            }
            _ => self.text_block(node, id, window, cx),
        }
    }

    fn text_block(&self, node: &Node, id: &str, window: &mut Window, cx: &mut App) -> Option<Div> {
        let position = node.position()?;
        let source = node_source(node, self.source)?;
        Some(self.text(
            source,
            position.start.column.saturating_sub(1),
            matches!(node, Node::Heading(_)),
            id,
            window,
            cx,
        ))
    }

    fn text(
        &self,
        source: &str,
        prefix_width: usize,
        heading: bool,
        id: &str,
        window: &mut Window,
        cx: &mut App,
    ) -> Div {
        let source = standalone_source(source, prefix_width, self.in_list, self.quote_depth);
        let source = if self.definitions.is_empty() {
            source.into_owned()
        } else {
            format!("{source}\n\n{}", self.definitions)
        };
        let source = if self.images.is_some() {
            safe_markdown(&source, true, self.on_link_click.is_some())
        } else {
            source
        };
        let style = TextViewStyle {
            highlight_theme: cx.theme().highlight_theme.clone(),
            inline_code_radius: crate::ui::INLINE_CHIP_RADIUS,
            is_dark: cx.theme().mode.is_dark(),
            ..Default::default()
        }
        .heading_font_size({
            let document = self.document;
            move |level, _| {
                px(match (document, level) {
                    (true, 1) => 28.,
                    (true, 2) => 21.,
                    (true, 3) => 17.,
                    (_, 1) => 20.,
                    (_, 2) => 18.,
                    _ => 15.,
                })
            }
        });
        div()
            .w_full()
            .min_w_0()
            .when(self.document && heading, |block| block.mt_3())
            .child(
                TextView::markdown(SharedString::from(id.to_owned()), source, window, cx)
                    .style(style)
                    .when_some(self.on_link_click.cloned(), TextView::on_link_click)
                    .when(!self.document, |view| {
                        view.link_preview(
                            self.link_preview.cloned().unwrap_or_else(mention_preview),
                        )
                    })
                    .selectable(true),
            )
    }

    fn response_paragraph(
        &self,
        node: &Node,
        children: &[Node],
        id: &str,
        window: &mut Window,
        cx: &mut App,
    ) -> Option<Div> {
        let images = self.images?;
        let position = node.position()?;
        let prefix = position.start.column.saturating_sub(1);
        let mut start = position.start.offset;
        let mut body = v_flex().w_full().min_w_0().gap_2();
        for (index, child) in children.iter().enumerate() {
            let Some(image) = inline_image(child, self.root) else {
                continue;
            };
            let span = child.position()?;
            let before = &self.source[start..span.start.offset];
            if !before.trim().is_empty() {
                body = body.child(self.text(
                    before,
                    prefix,
                    false,
                    &format!("{id}-text-{index}"),
                    window,
                    cx,
                ));
            }
            body = body.child(response_image::render(
                &format!("{id}-image-{index}"),
                image,
                images,
                window,
                cx,
            ));
            start = span.end.offset;
        }
        if start == position.start.offset {
            return None;
        }
        let after = &self.source[start..position.end.offset];
        if !after.trim().is_empty() {
            body = body.child(self.text(after, prefix, false, &format!("{id}-end"), window, cx));
        }
        Some(body)
    }

    fn children(&self, nodes: &[Node], id: &str, window: &mut Window, cx: &mut App) -> Div {
        v_flex().gap_1().children(
            nodes.iter().enumerate().filter_map(|(index, node)| {
                self.render(node, &format!("{id}-{index}"), window, cx)
            }),
        )
    }
}

struct InlineImage<'a> {
    destination: &'a str,
    alt: &'a str,
    link: Option<&'a str>,
}

fn definition_url<'a>(nodes: &'a [Node], identifier: &str) -> Option<&'a str> {
    nodes.iter().find_map(|node| match node {
        Node::Definition(definition) if definition.identifier == identifier => {
            Some(definition.url.as_str())
        }
        _ => definition_url(node.children()?, identifier),
    })
}

fn inline_image<'a>(node: &'a Node, root: &'a markdown::mdast::Root) -> Option<InlineImage<'a>> {
    match node {
        Node::Image(image) => Some(InlineImage {
            destination: &image.url,
            alt: &image.alt,
            link: None,
        }),
        Node::ImageReference(image) => Some(InlineImage {
            destination: definition_url(&root.children, &image.identifier)?,
            alt: &image.alt,
            link: None,
        }),
        Node::Link(_)
        | Node::LinkReference(_)
        | Node::Emphasis(_)
        | Node::Strong(_)
        | Node::Delete(_) => match node.children()?.as_slice() {
            [child] => {
                let mut image = inline_image(child, root)?;
                let link = match node {
                    Node::Link(link) => Some(link.url.as_str()),
                    Node::LinkReference(link) => definition_url(&root.children, &link.identifier),
                    _ => image.link,
                };
                image.link = link.filter(|url| web_url(url));
                Some(image)
            }
            _ => None,
        },
        _ => None,
    }
}

fn contains_custom_block(node: &Node) -> bool {
    matches!(node, Node::Image(_) | Node::ImageReference(_))
        || matches!(node, Node::Code(code) if code.lang.as_deref().is_some_and(mermaid::is_language))
        || node
            .children()
            .is_some_and(|children| children.iter().any(contains_custom_block))
}

fn standalone_source(
    source: &str,
    prefix_width: usize,
    in_list: bool,
    quote_depth: usize,
) -> Cow<'_, str> {
    if (!in_list || prefix_width == 0) && quote_depth == 0 {
        return source.into();
    }
    let Some((first, rest)) = source.split_once('\n') else {
        return source.into();
    };
    // The first line starts at the block's marker. Continuation lines still
    // carry the list indentation in the original source.
    let mut standalone = String::with_capacity(source.len());
    standalone.push_str(first);
    standalone.push('\n');
    for line in rest.split_inclusive('\n') {
        let mut content = line;
        for _ in 0..quote_depth {
            let Some(quote) = content.trim_start_matches(' ').strip_prefix('>') else {
                break;
            };
            content = quote.strip_prefix(' ').unwrap_or(quote);
        }
        let prefix = content
            .bytes()
            .take(if in_list {
                prefix_width.saturating_sub(line.len() - content.len())
            } else {
                0
            })
            .take_while(|byte| *byte == b' ')
            .count();
        standalone.push_str(&content[prefix..]);
    }
    standalone.into()
}

fn node_source<'a>(node: &Node, source: &'a str) -> Option<&'a str> {
    let pos = node.position()?;
    source.get(pos.start.offset..pos.end.offset)
}

// GPUI's renderer can load images and open links. Keep raw HTML and image URLs
// inert. Workspace file links are only enabled when a scoped handler is installed.
fn safe_markdown(source: &str, omit_unsafe_definitions: bool, workspace_links: bool) -> String {
    fn visit(
        node: &Node,
        source: &str,
        omit_unsafe_definitions: bool,
        workspace_links: bool,
        edits: &mut Vec<(std::ops::Range<usize>, String)>,
    ) {
        let allowed_link =
            |url: &str| web_url(url) || (workspace_links && workspace_link_path(url).is_some());
        let replacement = match node {
            Node::Link(link) => node_source(node, source).and_then(|raw| {
                if omit_unsafe_definitions
                    && let Some(reference) = suggestions::explicit_mention(raw)
                {
                    return Some(reference.pill_markdown());
                }
                (!allowed_link(&link.url)).then(|| escape_markdown(raw))
            }),
            Node::Image(image) => Some(escape_markdown(&image.alt)),
            Node::ImageReference(image) => Some(escape_markdown(&image.alt)),
            Node::Html(_) => node
                .position()
                .map(|pos| escape_markdown(&source[pos.start.offset..pos.end.offset])),
            Node::Definition(link) if !allowed_link(&link.url) && omit_unsafe_definitions => {
                Some(String::new())
            }
            Node::Definition(link) if !allowed_link(&link.url) => node
                .position()
                .map(|pos| escape_markdown(&source[pos.start.offset..pos.end.offset])),
            _ => None,
        };
        if let Some(replacement) = replacement
            && let Some(pos) = node.position()
        {
            edits.push((pos.start.offset..pos.end.offset, replacement));
        } else if let Some(children) = node.children() {
            for child in children {
                visit(
                    child,
                    source,
                    omit_unsafe_definitions,
                    workspace_links,
                    edits,
                );
            }
        }
    }
    let mut safe = source.to_owned();
    if source.contains(['[', '<'])
        && let Ok(tree) = markdown::to_mdast(source, &markdown::ParseOptions::gfm())
    {
        let mut edits = Vec::new();
        visit(
            &tree,
            source,
            omit_unsafe_definitions,
            workspace_links,
            &mut edits,
        );
        for (span, text) in edits.into_iter().rev() {
            safe.replace_range(span, &text);
        }
    }
    safe
}

pub(super) fn escape_markdown(text: &str) -> String {
    let mut escaped = String::with_capacity(text.len());
    for character in text.chars() {
        if character.is_ascii_punctuation() {
            escaped.push('\\');
        }
        escaped.push(character);
    }
    escaped
}

fn workspace_link_handler(response: &ResponseRenderContext<'_>) -> Option<LinkHandler> {
    let desktop = response.desktop.clone()?;
    let checkout = response.checkout?.to_owned();
    Some(Arc::new(move |url, window, cx| {
        if web_url(url) {
            pull_requests::open_link(url, cx);
            return;
        }
        let Some(path) = workspace_link_path(url) else {
            return;
        };
        let heading = url
            .split_once('#')
            .and_then(|(_, fragment)| {
                percent_decode_str(fragment)
                    .decode_utf8()
                    .ok()
                    .map(Cow::into_owned)
            })
            .filter(|fragment| !fragment.is_empty());
        let _ = desktop.update(cx, |desktop, cx| {
            let Some(thread) = desktop.current.as_ref().map(|thread| thread.id.clone()) else {
                return;
            };
            if desktop.workspaces[&thread].root != checkout {
                return;
            }
            let root = checkout.clone();
            let job = cx.background_spawn(async move {
                resolve_workspace_link(&root, &path).map(Path::to_path_buf)
            });
            let checkout = checkout.clone();
            cx.spawn_in(window, async move |view, cx| {
                let Some(relative) = job.await else {
                    return;
                };
                let _ = view.update_in(cx, |desktop, window, cx| {
                    if desktop
                        .current
                        .as_ref()
                        .is_some_and(|current| current.id == thread)
                        && desktop.workspaces[&thread].root == checkout
                    {
                        desktop.open_document_at_heading(
                            Document::File(relative.into()),
                            heading,
                            window,
                            cx,
                        );
                    }
                });
            })
            .detach();
        });
    }))
}

fn checkout_relative<'a>(checkout: &Path, path: &'a Path) -> Result<&'a Path> {
    if !path.is_absolute() {
        return Ok(path.strip_prefix(".").unwrap_or(path));
    }
    let canonical = checkout.canonicalize()?;
    if let Ok(relative) = path
        .strip_prefix(checkout)
        .or_else(|_| path.strip_prefix(&canonical))
    {
        return Ok(relative);
    }
    // Resolving a Windows UNC path can authenticate to a network share before
    // its scope is established. Only try alternate root spellings on Unix.
    ensure!(cfg!(unix), "Path is outside the checkout");
    // Accept aliases of the checkout's parent directories (for example /var
    // on macOS). The scoped reader still checks every component below the root.
    let root = path
        .ancestors()
        .skip(1)
        .find(|parent| {
            parent.file_name() == canonical.file_name()
                && parent
                    .canonicalize()
                    .is_ok_and(|parent| parent == canonical)
        })
        .context("Path is outside the checkout")?;
    Ok(path.strip_prefix(root)?)
}

fn resolve_workspace_link<'a>(checkout: &Path, path: &'a Path) -> Option<&'a Path> {
    let relative = checkout_relative(checkout, path).ok()?;
    let file = open_workspace_file(checkout, relative).ok()?;
    file.metadata().ok()?.is_file().then_some(relative)
}

fn workspace_link_path(value: &str) -> Option<PathBuf> {
    let path = value.split(['?', '#']).next()?;
    let path = path
        .rsplit_once(':')
        .filter(|(_, line)| !line.is_empty() && line.bytes().all(|byte| byte.is_ascii_digit()))
        .map_or(path, |(path, _)| path);
    let path = percent_decode_str(path).decode_utf8().ok()?;
    if path.starts_with("//") || path.contains([':', '\\', '\0']) {
        return None;
    }
    let path = PathBuf::from(path.as_ref());
    if path.file_name().is_none()
        || path.components().any(|component| {
            matches!(component, Component::ParentDir | Component::Prefix(_))
                || matches!(component, Component::Normal(name) if name.eq_ignore_ascii_case(".git"))
        })
    {
        return None;
    }
    Some(path)
}

fn web_url(value: &str) -> bool {
    url::Url::parse(value).is_ok_and(|url| matches!(url.scheme(), "http" | "https"))
}

#[cfg(test)]
mod tests {
    use super::{
        heading_index, node_source, resolve_workspace_link, safe_markdown, standalone_source,
        workspace_link_path,
    };
    use markdown::{ParseOptions, mdast::Node};
    use std::path::Path;

    #[test]
    fn response_markdown_renders_explicit_mentions_in_prose() {
        let file = "[@README.md](bear-file:README.md)";
        let skill = "[/build-guide](bear-skill:build-guide:)";
        let source =
            format!("See **{file}** and {skill}. Compare `{file}` and [README.md](README.md).");
        let rendered = safe_markdown(&source, true, true);
        assert!(rendered.contains("**[\\@README\\.md](bear-pill:file:%40README.md)**"));
        assert!(rendered.contains("(bear-pill:skill:/build-guide)"));
        assert!(rendered.contains(&format!("`{file}`")));
        assert!(rendered.contains("[README.md](README.md)"));
    }

    #[test]
    fn response_markdown_preserves_workspace_links() {
        let source = concat!(
            "Added [Release Please](/checkout/.github/workflows/release-please.yml) ",
            "and a [changelog][changes]. [Guide](</checkout/docs/Release Guide.md#publish>)\n\n",
            "[changes]: /checkout/CHANGELOG.md:12",
        );
        let sanitized = safe_markdown(source, true, true);
        let tree = markdown::to_mdast(&sanitized, &ParseOptions::gfm()).unwrap();
        let paragraph = &tree.children().unwrap()[0];
        let children = paragraph.children().unwrap();
        assert!(
            matches!(&children[1], Node::Link(link) if link.url.ends_with("release-please.yml"))
        );
        assert!(matches!(&children[3], Node::LinkReference(link) if link.identifier == "changes"));
        assert!(
            matches!(&children[5], Node::Link(link) if link.url.ends_with("Release Guide.md#publish"))
        );
        let Node::Definition(definition) = &tree.children().unwrap()[1] else {
            panic!("expected the workspace link definition");
        };
        assert_eq!(
            workspace_link_path(&definition.url).as_deref(),
            Some(Path::new("/checkout/CHANGELOG.md"))
        );
        assert_eq!(
            workspace_link_path("./docs/Release%20Guide.md#publish").as_deref(),
            Some(Path::new("./docs/Release Guide.md"))
        );
        assert_ne!(safe_markdown(source, true, false), sanitized);
    }

    #[test]
    fn response_markdown_keeps_unsafe_destinations_inert() {
        for target in [
            "javascript:alert(1)",
            "file:///etc/hosts",
            "//host/share",
            "docs/%2e%2e/secret",
            ".git/config",
        ] {
            let source = format!("[open](<{target}>)");
            let sanitized = safe_markdown(&source, true, true);
            let tree = markdown::to_mdast(&sanitized, &ParseOptions::gfm()).unwrap();
            let children = tree.children().unwrap()[0].children().unwrap();
            assert!(children.iter().all(|node| matches!(node, Node::Text(_))));
        }
        let web = "[release](https://example.com/release)";
        assert_eq!(safe_markdown(web, true, true), web);
    }

    #[test]
    fn heading_fragments_match_formatted_and_duplicate_headings() {
        let Node::Root(root) = markdown::to_mdast(
            "# Release guide\n\n## Publish the `Rust` crate!\n\n## Publish the Rust crate",
            &ParseOptions::gfm(),
        )
        .unwrap() else {
            panic!("expected a Markdown root");
        };
        assert_eq!(heading_index(&root, "publish-the-rust-crate"), Some(1));
        assert_eq!(heading_index(&root, "publish-the-rust-crate-1"), Some(2));
        assert_eq!(heading_index(&root, "absent"), None);
    }

    #[test]
    fn workspace_links_resolve_only_to_regular_checkout_files() {
        let dir = tempfile::tempdir().unwrap();
        let checkout = dir.path().join("checkout");
        std::fs::create_dir(&checkout).unwrap();
        let file = checkout.join("README.md");
        let outside = dir.path().join("outside.md");
        std::fs::write(&file, "example").unwrap();
        std::fs::write(&outside, "outside").unwrap();

        assert_eq!(
            resolve_workspace_link(&checkout, &file),
            Some(Path::new("README.md"))
        );
        assert!(resolve_workspace_link(&checkout, &outside).is_none());
        assert!(resolve_workspace_link(&checkout, Path::new("missing.md")).is_none());

        #[cfg(unix)]
        {
            let alias = checkout.join("alias.md");
            std::os::unix::fs::symlink(outside, &alias).unwrap();
            assert!(resolve_workspace_link(&checkout, &alias).is_none());
        }
    }

    #[test]
    fn standalone_list_blocks_keep_quotes_and_code_indentation() {
        let source = "1. > First line\n   > Second line\n\n   ```text\n     two spaces\n   ```";
        let tree = markdown::to_mdast(source, &markdown::ParseOptions::gfm()).unwrap();
        let list = &tree.children().unwrap()[0];
        let item = &list.children().unwrap()[0];
        let blocks = item.children().unwrap();
        assert_eq!(
            standalone_source(node_source(&blocks[0], source).unwrap(), 3, true, 0),
            "> First line\n> Second line"
        );
        assert_eq!(
            standalone_source(node_source(&blocks[1], source).unwrap(), 3, true, 0),
            "```text\n  two spaces\n```"
        );
    }
}
