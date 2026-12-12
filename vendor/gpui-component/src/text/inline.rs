use std::{
    ops::Range,
    rc::Rc,
    sync::{Arc, Mutex},
};

use gpui::{
    App, BorderStyle, Bounds, CursorStyle, Edges, Element, ElementId, GlobalElementId, Half,
    HighlightStyle, Hitbox, HitboxBehavior, Hsla, InspectorElementId, IntoElement, LayoutId,
    MouseMoveEvent, MouseUpEvent, Pixels, Point, SharedString, StyledText, TextAlign, TextLayout,
    Window, fill, point, px, quad,
};

use crate::{
    ActiveTheme, IconName, IconNamed, global_state::GlobalState, input::Selection,
    text::node::LinkMark,
};

use super::{LinkHandler, LinkPreview};

// Keep the icon and its label together while the paragraph wraps.
use super::LINK_ICON_SPACE;
type LinkRanges = Vec<(Range<usize>, LinkMark)>;
type HighlightRanges = Vec<(Range<usize>, HighlightStyle)>;
struct LinkIcon {
    start: usize,
    icon: IconName,
    pill: bool,
}

type LinkIcons = Vec<LinkIcon>;

fn decorate_links(
    text: &mut SharedString,
    mut links: LinkRanges,
    mut highlights: HighlightRanges,
    preview: &LinkPreview,
) -> (LinkRanges, HighlightRanges, LinkIcons) {
    let mut icons = links
        .iter()
        .filter_map(|(range, link)| {
            let pill = (preview.pill)(&link.url);
            let is_pill = pill.is_some();
            let icon = pill.or_else(|| (preview.icon)(&link.url))?;
            Some(LinkIcon { start: range.start, icon, pill: is_pill })
        })
        .collect::<Vec<_>>();
    if icons.is_empty() {
        return (links, highlights, icons);
    }
    icons.sort_by_key(|icon| icon.start);
    icons.dedup_by_key(|icon| icon.start);

    let shift = |index: usize| {
        index + icons.partition_point(|icon| icon.start < index) * LINK_ICON_SPACE.len()
    };
    for (range, _) in &mut links {
        *range = shift(range.start)..shift(range.end);
    }
    for (range, _) in &mut highlights {
        *range = shift(range.start)..shift(range.end);
    }

    let mut decorated = String::new();
    let mut end = 0;
    for icon in &mut icons {
        let original = icon.start;
        decorated.push_str(&text[end..original]);
        icon.start = decorated.len();
        decorated.push_str(LINK_ICON_SPACE);
        end = original;
    }
    decorated.push_str(&text[end..]);
    *text = decorated.into();
    (links, highlights, icons)
}

// Size the padding with the surrounding text so it scales with the font.
const CODE_PADDING: &str = "\u{202f}";

/// A inline element used to render a inline text and support selectable.
///
/// All text in TextView (including the CodeBlock) used this for text rendering.
pub(super) struct Inline {
    id: ElementId,
    text: SharedString,
    code_padding: Vec<Range<usize>>,
    code_background: Option<(Hsla, Pixels)>,
    links: Rc<Vec<(Range<usize>, LinkMark)>>,
    highlights: Vec<(Range<usize>, HighlightStyle)>,
    styled_text: StyledText,
    on_link_click: Option<LinkHandler>,
    link_preview: Option<LinkPreview>,
    icons: LinkIcons,
    pills: LinkRanges,

    state: Arc<Mutex<InlineState>>,
}

/// The inline text state, used RefCell to keep the selection state.
#[derive(Debug, Default, PartialEq)]
pub(crate) struct InlineState {
    /// The text that actually rendering, matched with selection.
    pub(super) text: SharedString,
    icon_spacers: Vec<usize>,
    pub(super) selection: Option<Selection>,
}

impl InlineState {
    /// Save actually rendered text for selected text to use.
    pub(crate) fn set_text(&mut self, text: SharedString) {
        self.text = text;
        self.icon_spacers.clear();
    }

    pub(super) fn append_selection(&self, text: &mut String) {
        let Some(selection) = &self.selection else {
            return;
        };
        let mut start = selection.start;
        for &spacer in &self.icon_spacers {
            if spacer >= selection.end {
                break;
            }
            let spacer_end = spacer + LINK_ICON_SPACE.len();
            if spacer_end > start {
                if spacer > start {
                    text.push_str(&self.text[start..spacer]);
                }
                start = spacer_end;
            }
        }
        if start < selection.end {
            text.push_str(&self.text[start..selection.end]);
        }
    }
}

impl Inline {
    pub(super) fn new(
        id: impl Into<ElementId>,
        state: Arc<Mutex<InlineState>>,
        links: Vec<(Range<usize>, LinkMark)>,
        highlights: Vec<(Range<usize>, HighlightStyle)>,
        on_link_click: Option<LinkHandler>,
        link_preview: Option<LinkPreview>,
    ) -> Self {
        let mut state_guard = state.lock().unwrap();
        let mut text = state_guard.text.clone();
        let (mut links, highlights, icons) = if let Some(preview) = &link_preview {
            decorate_links(&mut text, links, highlights, preview)
        } else {
            (links, highlights, Vec::new())
        };
        let mut pills = Vec::new();
        if let Some(preview) = &link_preview {
            links.retain(|(range, link)| {
                if (preview.pill)(&link.url).is_some() {
                    pills.push((range.clone(), link.clone()));
                    false
                } else {
                    true
                }
            });
        }
        state_guard.set_text(text.clone());
        state_guard.icon_spacers = icons.iter().map(|icon| icon.start).collect();
        drop(state_guard);
        Self {
            id: id.into(),
            links: Rc::new(links),
            highlights,
            text: text.clone(),
            code_padding: Vec::new(),
            code_background: None,
            styled_text: StyledText::new(text),
            state,
            on_link_click,
            link_preview,
            icons,
            pills,
        }
    }

    pub(super) fn with_inline_code(
        mut self,
        mut code_ranges: Vec<Range<usize>>,
        background: Hsla,
        radius: Pixels,
    ) -> Self {
        if code_ranges.is_empty() && self.pills.is_empty() {
            return self;
        }

        // Code ranges refer to the text before link spacers were inserted.
        let icon_starts: Vec<_> = self
            .icons
            .iter()
            .enumerate()
            .map(|(count, icon)| icon.start - count * LINK_ICON_SPACE.len())
            .collect();
        for range in &mut code_ranges {
            range.start +=
                icon_starts.partition_point(|&index| index <= range.start) * LINK_ICON_SPACE.len();
            range.end +=
                icon_starts.partition_point(|&index| index < range.end) * LINK_ICON_SPACE.len();
        }

        code_ranges.extend(self.pills.iter().map(|(range, _)| range.clone()));
        code_ranges.sort_unstable_by_key(|range| range.start);
        let mut code_edges: Vec<usize> = Vec::new();
        for range in code_ranges {
            if let Some(end) = code_edges.last_mut().filter(|end| **end > range.start) {
                *end = (*end).max(range.end);
            } else {
                code_edges.extend([range.start, range.end]);
            }
        }

        let mut text = String::new();
        let mut previous = 0;
        for &edge in &code_edges {
            text.push_str(&self.text[previous..edge]);
            let start = text.len();
            text.push_str(CODE_PADDING);
            self.code_padding.push(start..text.len());
            previous = edge;
        }
        text.push_str(&self.text[previous..]);
        self.text = text.into();

        let display_range = |range: &Range<usize>| {
            let start = code_edges.partition_point(|&edge| edge <= range.start);
            let end = code_edges.partition_point(|&edge| edge < range.end);
            (range.start + start * CODE_PADDING.len())..(range.end + end * CODE_PADDING.len())
        };
        self.links = Rc::new(
            self.links
                .iter()
                .filter(|(range, _)| !range.is_empty())
                .map(|(range, link)| (display_range(range), link.clone()))
                .collect(),
        );
        for (range, _) in &mut self.pills {
            *range = display_range(range);
        }
        for (range, _) in &mut self.highlights {
            *range = display_range(range);
        }
        for icon in &mut self.icons {
            icon.start += code_edges.partition_point(|&edge| edge <= icon.start) * CODE_PADDING.len();
        }
        self.code_background = Some((background, radius));

        self
    }

    fn paint_code_backgrounds(&self, layout: &TextLayout, window: &mut Window, cx: &App) {
        let Some((color, radius)) = self.code_background else {
            return;
        };
        let bounds = layout.bounds();
        let line_height = layout.line_height();
        let align = window.text_style().text_align;
        for padding in self.code_padding.chunks_exact(2) {
            let code = padding[0].start..padding[1].end;
            let color = if self.pills.iter().any(|(range, _)| range.start == padding[0].end) {
                cx.theme().muted_foreground.opacity(0.20)
            } else {
                color
            };
            let mut line_start = self.text[..code.start].rfind('\n').map_or(0, |ix| ix + 1);
            while line_start < code.end {
                let (Some(line), Some(origin)) = (
                    layout.line_layout_for_index(line_start),
                    layout.position_for_index(line_start),
                ) else {
                    break;
                };
                let shaped = &line.unwrapped_layout;
                let row_ends = line.wrap_boundaries().iter().map(|boundary| {
                    let glyph = &shaped.runs[boundary.run_ix].glyphs[boundary.glyph_ix];
                    (glyph.index, glyph.position.x)
                });
                let mut row_start = 0;
                let mut row_left = px(0.);
                // A wrap boundary is the start of the next row. Use its unwrapped
                // x coordinate to also get the right edge of the preceding row.
                for (row, (row_end, row_right)) in
                    row_ends.chain([(line.len(), shaped.width)]).enumerate()
                {
                    let start = code.start.saturating_sub(line_start).max(row_start);
                    let end = (code.end - line_start).min(row_end);
                    if start < end {
                        let remaining_width = bounds.size.width - (row_right - row_left);
                        let left = bounds.left()
                            + match align {
                                TextAlign::Left => px(0.),
                                TextAlign::Center => remaining_width.half(),
                                TextAlign::Right => remaining_width,
                            };
                        let top = origin.y + line_height * row;
                        let x_start = left + shaped.x_for_index(start) - row_left;
                        let x_end = left + shaped.x_for_index(end) - row_left;
                        if x_end > x_start {
                            let rect = Bounds::from_corners(
                                point(x_start, top + px(1.)),
                                point(x_end, top + line_height - px(1.)),
                            );
                            window.paint_quad(fill(rect, color).corner_radii(radius));
                        }
                    }
                    row_start = row_end;
                    row_left = row_right;
                }
                line_start += line.len() + 1;
            }
        }
    }

    fn source_offset(&self, display_offset: usize) -> usize {
        display_offset
            - self
                .code_padding
                .iter()
                .take_while(|range| range.start < display_offset)
                .map(|range| range.end.min(display_offset) - range.start)
                .sum::<usize>()
    }

    /// Get link at given mouse position.
    fn link_for_position(
        layout: &TextLayout,
        links: &Vec<(Range<usize>, LinkMark)>,
        position: Point<Pixels>,
    ) -> Option<LinkMark> {
        let offset = layout.index_for_position(position).ok()?;
        for (range, link) in links.iter() {
            if range.contains(&offset) {
                return Some(link.clone());
            }
        }

        None
    }

    /// Paint selected bounds for debug.
    #[allow(unused)]
    fn paint_selected_bounds(&self, bounds: Bounds<Pixels>, window: &mut Window, cx: &mut App) {
        window.paint_quad(gpui::PaintQuad {
            bounds,
            background: cx.theme().blue.alpha(0.01).into(),
            corner_radii: gpui::Corners::default(),
            border_color: gpui::transparent_black(),
            border_style: BorderStyle::default(),
            border_widths: gpui::Edges::all(px(0.)),
        });
    }

    fn layout_selections(
        &self,
        text_layout: &TextLayout,
        window: &mut Window,
        cx: &mut App,
    ) -> (bool, bool, Option<Selection>) {
        let Some(text_view_state) = GlobalState::global(cx).text_view_state() else {
            return (false, false, None);
        };

        let text_view_state = text_view_state.read(cx);
        let is_selectable = text_view_state.is_selectable();
        if !text_view_state.has_selection() {
            return (is_selectable, false, None);
        }

        let line_height = window.line_height();
        let selection_bounds = text_view_state.selection_bounds();

        // Use for debug selection bounds
        // self.paint_selected_bounds(selection_bounds, window, cx);

        let mut selection: Option<Selection> = None;
        let mut offset = 0;
        let mut chars = self.text.chars().peekable();
        while let Some(c) = chars.next() {
            let Some(pos) = text_layout.position_for_index(offset) else {
                offset += c.len_utf8();
                continue;
            };

            let mut char_width = line_height.half();
            if let Some(next_pos) = text_layout.position_for_index(offset + 1) {
                if next_pos.y == pos.y {
                    char_width = next_pos.x - pos.x;
                }
            }

            if point_in_text_selection(pos, char_width, &selection_bounds, line_height) {
                if selection.is_none() {
                    selection = Some((offset..offset).into());
                }

                let next_offset = offset + c.len_utf8();
                selection.as_mut().unwrap().end = next_offset;
            }

            offset += c.len_utf8();
        }

        (true, true, selection)
    }

    /// Paint the selection background.
    fn paint_selection(
        selection: &Selection,
        text_layout: &TextLayout,
        bounds: &Bounds<Pixels>,
        window: &mut Window,
        cx: &mut App,
    ) {
        let mut start = selection.start;
        let mut end = selection.end;
        if end < start {
            std::mem::swap(&mut start, &mut end);
        }
        let Some(start_position) = text_layout.position_for_index(start) else {
            return;
        };
        let Some(end_position) = text_layout.position_for_index(end) else {
            return;
        };

        let line_height = text_layout.line_height();
        if start_position.y == end_position.y {
            window.paint_quad(quad(
                Bounds::from_corners(
                    start_position,
                    point(end_position.x, end_position.y + line_height),
                ),
                px(0.),
                cx.theme().selection,
                Edges::default(),
                gpui::transparent_black(),
                BorderStyle::default(),
            ));
        } else {
            window.paint_quad(quad(
                Bounds::from_corners(
                    start_position,
                    point(bounds.right(), start_position.y + line_height),
                ),
                px(0.),
                cx.theme().selection,
                Edges::default(),
                gpui::transparent_black(),
                BorderStyle::default(),
            ));

            if end_position.y > start_position.y + line_height {
                window.paint_quad(quad(
                    Bounds::from_corners(
                        point(bounds.left(), start_position.y + line_height),
                        point(bounds.right(), end_position.y),
                    ),
                    px(0.),
                    cx.theme().selection,
                    Edges::default(),
                    gpui::transparent_black(),
                    BorderStyle::default(),
                ));
            }

            window.paint_quad(quad(
                Bounds::from_corners(
                    point(bounds.left(), end_position.y),
                    point(end_position.x, end_position.y + line_height),
                ),
                px(0.),
                cx.theme().selection,
                Edges::default(),
                gpui::transparent_black(),
                BorderStyle::default(),
            ));
        }
    }
}

impl IntoElement for Inline {
    type Element = Self;

    fn into_element(self) -> Self::Element {
        self
    }
}

impl Element for Inline {
    type RequestLayoutState = ();
    type PrepaintState = Hitbox;

    fn id(&self) -> Option<ElementId> {
        Some(self.id.clone())
    }

    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        global_element_id: Option<&GlobalElementId>,
        inspector_id: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, Self::RequestLayoutState) {
        let text_style = window.text_style();

        let mut runs = Vec::new();
        let mut ix = 0;
        for (range, highlight) in self.highlights.iter() {
            if ix < range.start {
                runs.push(text_style.clone().to_run(range.start - ix));
            }
            runs.push(text_style.clone().highlight(*highlight).to_run(range.len()));
            ix = range.end;
        }
        if ix < self.text.len() {
            runs.push(text_style.to_run(self.text.len() - ix));
        }

        self.styled_text = StyledText::new(self.text.clone()).with_runs(runs);
        let (layout_id, _) =
            self.styled_text
                .request_layout(global_element_id, inspector_id, window, cx);

        (layout_id, ())
    }

    fn prepaint(
        &mut self,
        id: Option<&GlobalElementId>,
        inspector_id: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut Self::RequestLayoutState,
        window: &mut Window,
        cx: &mut App,
    ) -> Self::PrepaintState {
        self.styled_text
            .prepaint(id, inspector_id, bounds, &mut (), window, cx);

        let position = window.mouse_position();
        let layout = self.styled_text.layout().clone();
        if let Some(observe) = self
            .link_preview
            .as_ref()
            .and_then(|preview| preview.on_layout)
        {
            for (range, link) in self.links.iter().chain(&self.pills) {
                if let (Some(start), Some(end)) = (
                    layout.position_for_index(range.start),
                    layout.position_for_index(range.end),
                ) {
                    let width = if end.y == start.y {
                        end.x - start.x
                    } else {
                        window.line_height()
                    };
                    observe(
                        &link.url,
                        Bounds::new(start, gpui::size(width, window.line_height())),
                        cx,
                    );
                }
            }
        }
        if let Some(preview) = &self.link_preview
            && bounds.contains(&position)
            && window.content_mask().bounds.contains(&position)
            && let Some(link) = Self::link_for_position(&layout, &self.links, position)
            && let Some(view) = (preview.tooltip)(&link.url, window, cx)
        {
            let links = self.links.clone();
            window.set_tooltip(gpui::AnyTooltip {
                view,
                mouse_position: position + point(px(0.), window.line_height()),
                check_visible_and_update: Rc::new(move |_, window, _| {
                    bounds.contains(&window.mouse_position())
                        && Self::link_for_position(&layout, &links, window.mouse_position())
                            .is_some_and(|hovered| hovered.url == link.url)
                }),
            });
        }
        window.insert_hitbox(bounds, HitboxBehavior::Normal)
    }

    fn paint(
        &mut self,
        global_id: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut Self::RequestLayoutState,
        prepaint: &mut Self::PrepaintState,
        window: &mut Window,
        cx: &mut App,
    ) {
        let current_view = window.current_view();
        let hitbox = prepaint;
        let mut state = self.state.lock().unwrap();

        let text_layout = self.styled_text.layout().clone();
        self.paint_code_backgrounds(&text_layout, window, cx);
        self.styled_text
            .paint(global_id, None, bounds, &mut (), &mut (), window, cx);

        let line_height = text_layout.line_height();
        for icon in &self.icons {
            if let (Some(start), Some(end), Some(line)) = (
                text_layout.position_for_index(icon.start),
                text_layout.position_for_index(icon.start + LINK_ICON_SPACE.len()),
                text_layout.line_layout_for_index(icon.start),
            ) {
                let shaped = &line.unwrapped_layout;
                let size = (end.x - start.x - px(2.)).min(shaped.font_size);
                if start.y == end.y && size > px(0.) {
                    let text_system = cx.text_system();
                    let font = text_system.resolve_font(&window.text_style().font());
                    let cap_height = text_system.cap_height(font, shaped.font_size);
                    let baseline = (line_height + shaped.ascent - shaped.descent) / 2.;
                    let origin = start + point(px(0.), baseline - (cap_height + size) / 2.);
                    let _ = window.paint_svg(
                        Bounds::new(origin, gpui::size(size, size)),
                        icon.icon.clone().path(),
                        Default::default(),
                        if icon.pill { cx.theme().muted_foreground } else { cx.theme().link },
                        cx,
                    );
                }
            }
        }

        // layout selections
        let (is_selectable, is_selection, selection) =
            self.layout_selections(&text_layout, window, cx);

        // The shared state holds the original text for copying.
        state.selection = selection.as_ref().map(|selection| {
            (self.source_offset(selection.start)..self.source_offset(selection.end)).into()
        });

        if is_selection || is_selectable {
            window.set_cursor_style(CursorStyle::IBeam, &hitbox);
        }

        // link cursor pointer
        let mouse_position = window.mouse_position();
        if let Some(_) = Self::link_for_position(&text_layout, &self.links, mouse_position) {
            window.set_cursor_style(CursorStyle::PointingHand, &hitbox);
        }

        if let Some(selection) = &selection {
            Self::paint_selection(selection, &text_layout, &bounds, window, cx);
        }

        // Refresh when the pointer enters or leaves a link, including when it
        // leaves the entire text element in one mouse event.
        if self.link_preview.is_some() {
            let hitbox = hitbox.clone();
            let text_layout = text_layout.clone();
            let links = self.links.clone();
            let mut hovered =
                Self::link_for_position(&text_layout, &links, mouse_position).map(|link| link.url);
            window.on_mouse_event(move |event: &MouseMoveEvent, phase, window, cx| {
                if !phase.bubble() {
                    return;
                }
                let updated = hitbox
                    .is_hovered(window)
                    .then(|| {
                        Self::link_for_position(&text_layout, &links, event.position)
                            .map(|link| link.url)
                    })
                    .flatten();
                if hovered != updated {
                    hovered = updated;
                    cx.notify(current_view);
                }
            });
        }

        if !is_selection {
            // click to open link
            window.on_mouse_event({
                let links = self.links.clone();
                let text_layout = text_layout.clone();

                let on_link_click = self.on_link_click.clone();
                let hitbox = hitbox.clone();
                move |event: &MouseUpEvent, phase, window, cx| {
                    if (on_link_click.is_some() && event.button != gpui::MouseButton::Left)
                        || !bounds.contains(&event.position)
                        || !phase.bubble()
                        || !hitbox.is_hovered(window)
                    {
                        return;
                    }

                    if let Some(link) =
                        Self::link_for_position(&text_layout, &links, event.position)
                    {
                        cx.stop_propagation();
                        if let Some(handler) = &on_link_click {
                            handler(&link.url, window, cx);
                        } else {
                            cx.open_url(&link.url);
                        }
                    }
                }
            });
        }
    }
}

/// Check if a `pos` is within a `bounds`, considering multi-line selections.
fn point_in_text_selection(
    pos: Point<Pixels>,
    char_width: Pixels,
    bounds: &Bounds<Pixels>,
    line_height: Pixels,
) -> bool {
    let top = bounds.top();
    let bottom = bounds.bottom();
    let left = bounds.left();
    let right = bounds.right();

    // Out of the vertical bounds
    if pos.y + line_height < top || pos.y >= bottom {
        return false;
    }

    let single_line = (bottom - top) <= line_height;
    if single_line {
        // If it's a single line selection, just check horizontal bounds
        return pos.x + char_width.half() >= left && pos.x + char_width.half() <= right;
    }

    let is_above = pos.y <= top;
    let is_below = pos.y + line_height >= bottom;

    if is_above {
        return pos.x + char_width.half() >= left;
    } else if is_below {
        return pos.x + char_width.half() <= right;
    } else {
        return true;
    }
}

#[cfg(test)]
mod tests {
    use super::point_in_text_selection;
    use gpui::{Bounds, point, px, size};

    #[test]
    fn test_point_in_text_selection() {
        let line_height = px(20.);
        let char_width = px(10.);
        let bounds = Bounds {
            origin: point(px(50.), px(50.)),
            size: size(px(100.), px(100.)),
        };

        // First line but haft line height, true
        // | p --------|
        // | selection |
        // |-----------|
        assert!(point_in_text_selection(
            point(px(50.), px(40.)),
            char_width,
            &bounds,
            line_height
        ));

        // First line in selection, true
        // | p --------|
        // | selection |
        // |-----------|
        assert!(point_in_text_selection(
            point(px(50.), px(50.)),
            char_width,
            &bounds,
            line_height
        ));
        // First line, but left out of selection, false
        // p |-----------|
        //   | selection |
        //   |-----------|
        assert!(!point_in_text_selection(
            point(px(40.), px(50.)),
            char_width,
            &bounds,
            line_height
        ));
        // First line but right out of selection, true
        // |-----------| p
        // | selection |
        // |-----------|
        assert!(point_in_text_selection(
            point(px(160.), px(50.)),
            char_width,
            &bounds,
            line_height
        ));

        // Middle line in selection, true
        // |-----------|
        // |     p     |
        // |-----------|
        assert!(point_in_text_selection(
            point(px(100.), px(70.)),
            char_width,
            &bounds,
            line_height
        ));
        // Middle line, but left out of selection, true
        //   |-----------|
        // p | selection |
        //   |-----------|
        assert!(point_in_text_selection(
            point(px(40.), px(70.)),
            char_width,
            &bounds,
            line_height
        ));
        // Middle line, but right out of selection, true
        // |-----------|
        // | selection | p
        // |-----------|
        assert!(point_in_text_selection(
            point(px(160.), px(70.)),
            char_width,
            &bounds,
            line_height
        ));

        // Last line in selection, true
        // |-----------|
        // | selection |
        // |------- p -|
        assert!(point_in_text_selection(
            point(px(100.), px(140.)),
            char_width,
            &bounds,
            line_height
        ));
        // Last line, but left out of selection, true
        //
        //   |-----------|
        //   | selection |
        // p |-----------|
        assert!(point_in_text_selection(
            point(px(40.), px(140.)),
            char_width,
            &bounds,
            line_height
        ));
        // Last line, but right out of selection, false
        // |-----------|
        // | selection |
        // |-----------| p
        assert!(!point_in_text_selection(
            point(px(160.), px(140.)),
            char_width,
            &bounds,
            line_height
        ));

        // Out of vertical bounds (top), false
        //       p
        // |-----------|
        // | selection |
        // |-----------|
        assert!(!point_in_text_selection(
            point(px(100.), px(20.)),
            char_width,
            &bounds,
            line_height
        ));
        // Out of vertical bounds (bottom), false
        // |-----------|
        // | selection |
        // |-----------|
        //       p
        assert!(!point_in_text_selection(
            point(px(100.), px(160.)),
            char_width,
            &bounds,
            line_height
        ));
    }
}
