use super::*;
use crate::github::{Checkout, github_authorization};
use gpui_component::{
    StyledExt,
    text::{LINK_ICON_SPACE, TextView, TextViewStyle},
};
use huggler::repository::github::{PullRequestState, PullRequestSummary};
use std::collections::{HashMap, HashSet};
use std::ops::Range;
use std::time::{Duration, Instant};

#[derive(Clone, Debug, Eq, Hash, PartialEq)]
pub(super) struct Reference {
    pub repository: String,
    pub number: u64,
}

impl Reference {
    pub fn parse(target: &str) -> Option<Self> {
        let (repository, number) = target.rsplit_once('/')?;
        let (owner, repo) = repository.split_once('/')?;
        git::github_repository_path(owner, repo)?;
        Some(Self {
            repository: repository.to_owned(),
            number: pr_number(number)?,
        })
    }

    pub fn from_url(url: &str) -> Option<Self> {
        let path = url
            .strip_prefix("https://github.com/")?
            .split(['?', '#'])
            .next()?;
        let (repository, number) = path.split_once("/pull/")?;
        Self::parse(&format!("{repository}/{}", number.trim_end_matches('/')))
    }

    pub fn label(&self) -> String {
        format!("#{}", self.number)
    }

    pub fn url(&self) -> String {
        format!(
            "https://github.com/{}/pull/{}",
            self.repository, self.number
        )
    }

    pub fn markdown(&self) -> String {
        format!("[{}]({})", self.label(), self.url())
    }

    pub fn marker(&self) -> String {
        format!(
            "[{}](bear-pr:{}/{})",
            self.label(),
            self.repository,
            self.number
        )
    }
}

fn pr_number(text: &str) -> Option<u64> {
    if !text.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    text.parse::<i32>()
        .ok()
        .filter(|&number| number > 0)
        .map(|number| number as u64)
}

impl Desktop {
    pub(super) fn picker_pr_checkout(&self, root: PathBuf) -> Checkout {
        if let Some(thread) = &self.current {
            return self.pull_request_checkout(&thread.id);
        }
        Checkout {
            runtime: self.runtime.clone(),
            thread: None,
            root,
        }
    }
}

/// Stop a GitHub request when its picker is replaced or dismissed.
pub(super) struct AbortOnDrop<T>(pub tokio::task::JoinHandle<T>);

impl<T> AbortOnDrop<T> {
    pub async fn result(mut self) -> Result<T, tokio::task::JoinError> {
        (&mut self.0).await
    }
}

impl<T> Drop for AbortOnDrop<T> {
    fn drop(&mut self) {
        self.0.abort();
    }
}

pub(super) fn github_repositories(
    roots: &[PathBuf],
) -> impl Iterator<Item = (PathBuf, String)> + '_ {
    let mut seen = HashSet::new();
    roots.iter().filter_map(move |root| {
        let repository = git::checkout_github_repository(root).ok()?;
        seen.insert(repository.to_ascii_lowercase())
            .then(|| (root.clone(), repository))
    })
}

pub(super) async fn choices(
    checkout: Checkout,
    roots: Vec<PathBuf>,
    query: &str,
) -> Result<Vec<(Reference, String)>, &'static str> {
    let (qualified, query) = query
        .rsplit_once('#')
        .map_or((None, query), |(repo, number)| {
            (Some(repo.to_owned()), number)
        });
    let number = if query.is_empty() && qualified.is_none() {
        None
    } else {
        let Some(number) = pr_number(query) else {
            return Ok(Vec::new());
        };
        Some(number)
    };
    let is_qualified = qualified.is_some();
    let repositories = tokio::task::spawn_blocking(move || {
        github_repositories(&roots)
            .filter(|(_, repository)| {
                qualified
                    .as_ref()
                    .is_none_or(|name| name.eq_ignore_ascii_case(repository))
            })
            .collect::<Vec<_>>()
    })
    .await
    .map_err(|_| "Could not read GitHub remotes")?;
    if repositories.is_empty() {
        return if is_qualified {
            Ok(Vec::new())
        } else {
            Err("Choose a checkout with a GitHub remote")
        };
    }
    let authorization = github_authorization()
        .await
        .map_err(|_| "Sign in with GitHub CLI to find pull requests")?;
    let mut choices = Vec::new();
    let mut any_success = false;
    let mut jobs = tokio::task::JoinSet::new();
    for (index, (root, repository)) in repositories.into_iter().enumerate() {
        let context = Checkout {
            root,
            ..checkout.clone()
        };
        let Ok(client) = context.authenticated_repository_client(&repository, &authorization)
        else {
            continue;
        };
        jobs.spawn(async move {
            let result = if let Some(number) = number {
                match client.github_pull_request(number).await {
                    Ok(pr) => Ok(vec![(
                        Reference {
                            repository: pr.repository,
                            number: pr.number,
                        },
                        pr.title,
                    )]),
                    Err(huggler::Error::NotFound(_)) => Ok(Vec::new()),
                    Err(error) => Err(error),
                }
            } else {
                client.list().await.map(|items| {
                    items
                        .into_iter()
                        .filter_map(|item| {
                            let pr = Reference::parse(&format!("{repository}/{}", item.key))?;
                            Some((pr, item.title))
                        })
                        .collect()
                })
            };
            (index, result)
        });
    }
    while let Some(result) = jobs.join_next().await {
        if let Ok((index, Ok(mut items))) = result {
            any_success = true;
            items.sort_by(|a, b| b.0.number.cmp(&a.0.number));
            choices.extend(
                items
                    .into_iter()
                    .enumerate()
                    .map(|(rank, item)| ((rank, index), item)),
            );
        }
    }
    if !any_success {
        return Err("Could not load pull requests from GitHub");
    }
    // Interleave repositories so each can appear in the compact picker.
    choices.sort_unstable_by_key(|(order, _)| *order);
    Ok(choices.into_iter().map(|(_, item)| item).collect())
}

struct DisplayLink<'a> {
    range: Range<usize>,
    pr: Reference,
    url: &'a str,
}

impl DisplayLink<'_> {
    fn markdown(&self) -> String {
        format!("[{}](<{}>)", self.pr.label(), self.url)
    }
}

fn caption_links(text: &str) -> Vec<DisplayLink<'_>> {
    let mut links = pasted_links(text);
    links.extend(text.match_indices("[#").filter_map(|(start, _)| {
        let digits = text[start + 2..]
            .bytes()
            .take_while(u8::is_ascii_digit)
            .count();
        let label_end = start + 2 + digits;
        let destination = text[label_end..].strip_prefix("](")?;
        let (url, _) = destination.split_once(')')?;
        let pr = Reference::from_url(url)?;
        (text[start + 1..label_end] == pr.label()).then_some(DisplayLink {
            range: start..label_end + url.len() + 3,
            pr,
            url,
        })
    }));
    links.sort_unstable_by_key(|link| link.range.start);
    links
}

pub(super) fn has_caption_links(text: &str) -> bool {
    !caption_links(text).is_empty()
}

pub(super) fn pasted_references(text: &str) -> impl Iterator<Item = (Range<usize>, String)> + '_ {
    pasted_links(text)
        .into_iter()
        .map(|link| (link.range, link.pr.label()))
}

pub(super) fn explicit_references(text: &str) -> Vec<Reference> {
    use markdown::mdast::Node;

    fn collect(node: &Node, references: &mut Vec<Reference>) {
        if let Node::Link(link) = node {
            references.extend(Reference::from_url(&link.url));
        } else if let Some(children) = node.children() {
            for child in children {
                collect(child, references);
            }
        }
    }

    let mut references = Vec::new();
    if text.contains("https://github.com/")
        && let Ok(root) = markdown::to_mdast(text, &markdown::ParseOptions::gfm())
    {
        collect(&root, &mut references);
    }
    references
}

fn pasted_links(text: &str) -> Vec<DisplayLink<'_>> {
    if !text.contains("https://github.com/") {
        return Vec::new();
    }
    let Ok(markdown::mdast::Node::Root(root)) =
        markdown::to_mdast(text, &markdown::ParseOptions::gfm())
    else {
        return Vec::new();
    };
    let mut links = Vec::new();
    for node in &root.children {
        collect_pasted_links(node, text, &mut links);
    }
    links
}

fn collect_pasted_links<'a>(
    node: &markdown::mdast::Node,
    source: &'a str,
    links: &mut Vec<DisplayLink<'a>>,
) {
    if let markdown::mdast::Node::Link(link) = node {
        let Some(position) = &link.position else {
            return;
        };
        let range = position.start.offset..position.end.offset;
        let Some(raw) = source.get(range.clone()) else {
            return;
        };
        let url = raw
            .strip_prefix('<')
            .and_then(|raw| raw.strip_suffix('>'))
            .unwrap_or(raw);
        if url == link.url
            && let Some(pr) = Reference::from_url(url)
        {
            links.push(DisplayLink { range, pr, url });
        }
    } else if let Some(children) = node.children() {
        for child in children {
            collect_pasted_links(child, source, links);
        }
    }
}

enum Preview {
    Loading,
    Ready(PullRequestSummary, Avatar),
    Missing,
    Unavailable,
}

#[derive(Clone, Default)]
enum Avatar {
    #[default]
    Pending,
    Requested(Option<Arc<RenderImage>>),
}

#[derive(Default)]
struct PreviewCache(HashMap<Reference, (Instant, Entity<Preview>)>);
impl Global for PreviewCache {}

fn preview(
    pr: Reference,
    checkout: &Checkout,
    executor: &tokio::runtime::Handle,
    cx: &mut App,
) -> Entity<Preview> {
    cx.default_global::<PreviewCache>();
    let key = Reference {
        repository: pr.repository.to_ascii_lowercase(),
        number: pr.number,
    };
    let now = Instant::now();
    let mut initial = Preview::Loading;
    if let Some((started, preview)) = cx.global::<PreviewCache>().0.get(&key) {
        let elapsed = now.duration_since(*started);
        match preview.read(cx) {
            Preview::Loading => return preview.clone(),
            Preview::Missing if elapsed < Duration::from_secs(300) => return preview.clone(),
            Preview::Unavailable if elapsed < Duration::from_secs(30) => return preview.clone(),
            Preview::Ready(..) if elapsed < Duration::from_secs(300) => return preview.clone(),
            Preview::Ready(pr, avatar) => initial = Preview::Ready(pr.clone(), avatar.clone()),
            Preview::Missing | Preview::Unavailable => {}
        }
    }
    let checkout = checkout.clone();
    let executor = executor.clone();
    let preview = cx.new(|cx: &mut Context<Preview>| {
        let task = executor.spawn(async move {
            checkout
                .repository_client(&pr.repository)
                .await?
                .github_pull_request(pr.number)
                .await
                .map_err(anyhow::Error::from)
        });
        cx.spawn(async move |view, cx| {
            let current = match task.await {
                Ok(Ok(pr)) => pr,
                result => {
                    let missing = matches!(
                        result,
                        Ok(Err(ref error)) if matches!(error.downcast_ref(), Some(huggler::Error::NotFound(_)))
                    );
                    let _ = view.update(cx, |preview, cx| {
                        if matches!(preview, Preview::Loading) || missing {
                            *preview = if missing { Preview::Missing } else { Preview::Unavailable };
                            cx.notify();
                        }
                    });
                    return;
                }
            };
            let _ = view.update(cx, |preview, cx| {
                let avatar = match preview {
                    Preview::Ready(previous, Avatar::Requested(Some(image)))
                        if previous
                            .author
                            .as_ref()
                            .and_then(|author| author.avatar_url.as_ref())
                            == current
                                .author
                                .as_ref()
                                .and_then(|author| author.avatar_url.as_ref()) =>
                    {
                        Avatar::Requested(Some(image.clone()))
                    }
                    _ => Avatar::Pending,
                };
                *preview = Preview::Ready(current, avatar);
                cx.notify();
            });
        })
        .detach();
        initial
    });
    let cache = &mut cx.global_mut::<PreviewCache>().0;
    if cache.len() >= 256
        && let Some(oldest) = cache
            .iter()
            .min_by_key(|(_, (time, _))| *time)
            .map(|(key, _)| key.clone())
    {
        cache.remove(&oldest);
    }
    cache.insert(key, (now, preview.clone()));
    preview
}

pub(super) fn link_preview(
    checkout: Checkout,
    executor: tokio::runtime::Handle,
) -> gpui_component::text::LinkPreview {
    gpui_component::text::LinkPreview {
        icon: |url| Reference::from_url(url).map(|_| IconName::GitHub),
        tooltip: Arc::new(move |url, _, cx| {
            let pr = Reference::from_url(url)?;
            let state = preview(pr.clone(), &checkout, &executor, cx);
            Some(
                cx.new(|_| Card {
                    pr,
                    state,
                    executor: executor.clone(),
                })
                .into(),
            )
        }),
        on_layout: {
            #[cfg(all(feature = "qualification", target_os = "macos"))]
            {
                Some(|url, bounds, cx| {
                    if crate::qualification::scripted() && Reference::from_url(url).is_some() {
                        crate::qualification::observe_bounds(
                            format!("pr-link/{url}").into(),
                            bounds,
                            cx,
                        );
                    }
                })
            }
            #[cfg(not(all(feature = "qualification", target_os = "macos")))]
            {
                None
            }
        },
    }
}

pub(super) fn open_link(url: &str, cx: &mut App) {
    #[cfg(all(feature = "qualification", target_os = "macos"))]
    if crate::qualification::record_open_url(url, cx) {
        return;
    }
    cx.open_url(url);
}

struct Card {
    pr: Reference,
    state: Entity<Preview>,
    executor: tokio::runtime::Handle,
}

impl Render for Card {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if let Preview::Ready(pr, Avatar::Pending) = self.state.read(cx)
            && let Some(url) = pr
                .author
                .as_ref()
                .and_then(|author| author.avatar_url.clone())
        {
            let task = self
                .executor
                .spawn(super::markdown_view::load_github_avatar(url.clone()));
            self.state.update(cx, |state, cx| {
                if let Preview::Ready(_, avatar) = state {
                    *avatar = Avatar::Requested(None);
                }
                cx.spawn(async move |state, cx| {
                    let Ok(Some(image)) = task.await else { return };
                    let _ = state.update(cx, |state, cx| {
                        if let Preview::Ready(pr, avatar) = state
                            && pr
                                .author
                                .as_ref()
                                .and_then(|author| author.avatar_url.as_ref())
                                == Some(&url)
                        {
                            *avatar = Avatar::Requested(Some(image));
                            cx.notify();
                        }
                    });
                })
                .detach();
            });
        }
        let muted = cx.theme().muted_foreground;
        let mut card = v_flex()
            .w(px(360.).min((window.viewport_size().width - px(24.)).max(px(0.))))
            .p_3()
            .gap_1()
            .popover_style(cx)
            .text_sm();
        let mut header = h_flex()
            .gap_2()
            .text_xs()
            .text_color(muted)
            .child(gpui_component::Icon::new(IconName::GitHub).small())
            .child(div().min_w_0().truncate().child(format!(
                "{} {}",
                self.pr.repository,
                self.pr.label()
            )));
        match self.state.read(cx) {
            Preview::Loading => card.child(header).child("Loading pull request…"),
            Preview::Missing | Preview::Unavailable => card.child(header).child(control!(
                "Pull request details unavailable",
                div().child("Pull request details unavailable")
            )),
            Preview::Ready(pr, avatar) => {
                let avatar = match avatar {
                    Avatar::Requested(image) => image.clone(),
                    Avatar::Pending => None,
                };
                let (status, color) = match pr.state {
                    PullRequestState::Open => ("Open", cx.theme().green),
                    PullRequestState::Merged => ("Merged", cx.theme().link),
                    PullRequestState::Closed => ("Closed", cx.theme().red),
                    PullRequestState::Unknown => ("Unknown", muted),
                };
                header = header.child(control!(
                    format!("pr-preview-state/{status}"),
                    h_flex()
                        .gap_1()
                        .flex_shrink_0()
                        .child(div().size(px(6.)).rounded_full().bg(color))
                        .child(status)
                ));
                let age = chrono::DateTime::parse_from_rfc3339(&pr.created_at)
                    .ok()
                    .map(|opened| {
                        let time = chrono::Utc::now()
                            .signed_duration_since(opened)
                            .max(chrono::Duration::zero());
                        if time.num_days() >= 1 {
                            format!("Opened {}d ago", time.num_days())
                        } else if time.num_hours() >= 1 {
                            format!("Opened {}h ago", time.num_hours())
                        } else if time.num_minutes() >= 1 {
                            format!("Opened {}m ago", time.num_minutes())
                        } else {
                            "Opened just now".into()
                        }
                    });
                let author = pr.author.as_ref().and_then(|author| {
                    match (&author.display_name, &author.login) {
                        (Some(name), Some(login)) if name != login => {
                            Some(format!("{name} (@{login})"))
                        }
                        (Some(name), _) => Some(name.clone()),
                        (_, Some(login)) => Some(format!("@{login}")),
                        _ => None,
                    }
                });
                card = card.child(header).child(control!(
                    format!("pr-preview/{}/{}", pr.repository, pr.number),
                    div()
                        .font_weight(gpui::FontWeight::SEMIBOLD)
                        .child(pr.title.clone())
                ));
                if author.is_some() || age.is_some() {
                    card = card.child(
                        h_flex()
                            .gap_2()
                            .text_xs()
                            .text_color(muted)
                            .when_some(avatar, |row, image| {
                                row.child(img(image).size(px(16.)).rounded_full().flex_shrink_0())
                            })
                            .when_some(author, |row, author| {
                                row.child(control!(
                                    format!("pr-preview-author/{author}"),
                                    div().truncate().child(author)
                                ))
                            })
                            .when_some(age, |row, age| row.child(div().flex_shrink_0().child(age))),
                    );
                }
                card
            }
        }
    }
}

pub(super) fn caption(
    id: String,
    text: &str,
    width: Pixels,
    checkout: Checkout,
    executor: tokio::runtime::Handle,
    window: &mut Window,
    cx: &mut App,
) -> Option<Div> {
    let links = caption_links(text);
    if links.is_empty() {
        return None;
    }
    let mut source = String::new();
    let mut visible = String::new();
    let mut end = 0;
    for link in links {
        let range = &link.range;
        if range.start < end {
            continue;
        }
        let prefix = &text[end..range.start];
        escape_caption(prefix, &mut source);
        visible.push_str(prefix);
        visible.push_str(LINK_ICON_SPACE);
        visible.push_str(&link.pr.label());
        source.push_str(&link.markdown());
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
            .text_size(caption_size)
            .line_height(attachments::MESSAGE_LINE_HEIGHT)
            .child(
                TextView::markdown(SharedString::from(id), source, window, cx)
                    .style(TextViewStyle {
                        highlight_theme: cx.theme().highlight_theme.clone(),
                        is_dark: cx.theme().mode.is_dark(),
                        ..Default::default()
                    })
                    .link_preview(link_preview(checkout, executor))
                    .on_link_click(Arc::new(|url, _, cx| open_link(url, cx)))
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

pub(super) fn link_prose(
    source: &str,
    root: &markdown::mdast::Root,
    checkout: &Checkout,
    repositories: &[String],
    executor: &tokio::runtime::Handle,
    cx: &mut App,
) -> Option<String> {
    let mut references = Vec::new();
    let mut pasted = Vec::new();
    for child in &root.children {
        if !repositories.is_empty() {
            prose_references(child, source, &mut references);
        }
        collect_pasted_links(child, source, &mut pasted);
    }
    let mut replacements = pasted
        .into_iter()
        .map(|link| {
            let markdown = link.markdown();
            (link.range, markdown)
        })
        .collect::<Vec<_>>();
    for (range, number) in references {
        let mut found = None;
        let mut ambiguous = false;
        for repository in repositories {
            let reference = Reference {
                repository: repository.clone(),
                number,
            };
            let result = preview(reference.clone(), checkout, executor, cx);
            match result.read(cx) {
                Preview::Ready(..) if found.is_none() => found = Some(reference),
                Preview::Missing => {}
                _ => ambiguous = true,
            }
        }
        let Some(reference) = found.filter(|_| !ambiguous) else {
            continue;
        };
        replacements.push((range, reference.markdown()));
    }
    if replacements.is_empty() {
        return None;
    }
    replacements.sort_unstable_by_key(|(range, _)| range.start);
    let mut output = String::new();
    let mut end = 0;
    for (range, markdown) in replacements {
        output.push_str(&source[end..range.start]);
        output.push_str(&markdown);
        end = range.end;
    }
    output.push_str(&source[end..]);
    Some(output)
}

fn prose_references(
    node: &markdown::mdast::Node,
    source: &str,
    references: &mut Vec<(Range<usize>, u64)>,
) {
    use markdown::mdast::Node;
    match node {
        Node::Text(text) => {
            let Some(pos) = &text.position else { return };
            let segment = &source[pos.start.offset..pos.end.offset];
            for (offset, _) in segment.match_indices('#') {
                let start = pos.start.offset + offset;
                let before = source[..start].chars().next_back();
                if before
                    .is_some_and(|ch| ch.is_alphanumeric() || matches!(ch, '#' | '_' | '/' | '\\'))
                {
                    continue;
                }
                let digits = &segment[offset + 1..];
                let len = digits.bytes().take_while(u8::is_ascii_digit).count();
                if digits[len..]
                    .starts_with(|ch: char| ch.is_alphanumeric() || matches!(ch, '_' | '/' | '#'))
                {
                    continue;
                }
                if let Some(number) = pr_number(&digits[..len]) {
                    references.push((start..start + 1 + len, number));
                }
            }
        }
        Node::Root(_)
        | Node::Paragraph(_)
        | Node::Blockquote(_)
        | Node::List(_)
        | Node::ListItem(_)
        | Node::Table(_)
        | Node::TableRow(_)
        | Node::TableCell(_)
        | Node::Emphasis(_)
        | Node::Strong(_)
        | Node::Delete(_) => {
            if let Some(children) = node.children() {
                for child in children {
                    prose_references(child, source, references);
                }
            }
        }
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::{Reference, caption_links, pasted_references, prose_references, suggestions};

    #[test]
    fn prose_references_skip_code_headings_and_link_fragments() {
        let text = "# Heading #19\n\nFix (#25), **#26** and `#27`, see [guide](guide.md#28). \\#29\n\n```\n#30\n```";
        let markdown::mdast::Node::Root(root) =
            markdown::to_mdast(text, &markdown::ParseOptions::gfm()).unwrap()
        else {
            panic!("expected a Markdown root");
        };
        let mut references = Vec::new();
        for node in &root.children {
            prose_references(node, text, &mut references);
        }
        assert_eq!(
            references
                .into_iter()
                .map(|(range, number)| (&text[range], number))
                .collect::<Vec<_>>(),
            [("#25", 25), ("#26", 26)]
        );
    }

    #[test]
    fn pasted_pr_urls_keep_the_full_destination_and_skip_code() {
        let url = "https://github.com/fixture/project/pull/25?tab=files#discussion_r1";
        let source =
            format!("See {url}, `{url}`, and https://github.com/fixture/project/issues/25.");
        let pasted = pasted_references(&source).collect::<Vec<_>>();
        assert_eq!(pasted.len(), 1);
        assert_eq!(&source[pasted[0].0.clone()], url);
        assert_eq!(pasted[0].1, "#25");
        assert_eq!(suggestions::provider_text(&source), source);
        assert_eq!(
            caption_links(&source)[0].markdown(),
            format!("[#25](<{url}>)")
        );
    }

    #[test]
    fn saved_reference_keeps_its_repository_and_rejects_non_pr_destinations() {
        let text = "Inspect [#25](https://github.com/fixture/first/pull/25) and [#25](https://github.com/fixture/second/pull/25).";
        let links = caption_links(text);
        assert_eq!(links.len(), 2);
        assert_eq!(links[0].pr.repository, "fixture/first");
        assert_eq!(links[1].pr.repository, "fixture/second");
        assert_eq!(&text[links[1].range.clone()], links[1].pr.markdown());
        assert_eq!(
            suggestions::provider_text(&format!("Inspect {}", links[0].pr.marker())),
            format!("Inspect {}", links[0].pr.markdown())
        );
        for url in [
            "https://github.com/fixture/first/issues/25",
            "https://github.com.evil.test/fixture/first/pull/25",
            "https://github.com/fixture/first/pull/0",
        ] {
            assert!(Reference::from_url(url).is_none());
        }
    }
}
