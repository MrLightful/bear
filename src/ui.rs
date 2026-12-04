use gpui::{prelude::*, *};
use gpui_component::{
    ActiveTheme, Selectable, Sizable, Theme,
    button::{Button, ButtonVariants},
    input::{Input, InputState},
    v_flex,
};
use std::{path::PathBuf, rc::Rc};

pub(crate) const INLINE_CHIP_RADIUS: Pixels = px(5.);
pub(crate) const PANEL_GAP: Pixels = px(8.);
pub(crate) const PANEL_RADIUS: Pixels = px(10.);

pub(crate) fn panel_frame(panel: Div, cx: &App) -> Div {
    panel
        .rounded(PANEL_RADIUS)
        .border_1()
        .border_color(cx.theme().border)
        .bg(cx.theme().background)
        .overflow_hidden()
}

pub(crate) fn init_theme(cx: &mut App) {
    let theme = Theme::global_mut(cx);
    // Lunaris's Paper & Ink palette, converted from OKLCH to sRGB for GPUI.
    let light = Rc::make_mut(&mut theme.light_theme);
    let dark = Rc::make_mut(&mut theme.dark_theme);
    for palette in [&mut *light, &mut *dark] {
        palette.radius = Some(8);
        palette.radius_lg = Some(14);
    }
    light.colors.background = Some("#ffffff".into());
    light.colors.foreground = Some("#0c0a09".into());
    light.colors.sidebar = Some("#fafaf9".into());
    light.colors.popover = light.colors.background.clone();
    light.colors.primary = Some("#1c1917".into());
    light.colors.primary_foreground = light.colors.sidebar.clone();
    light.colors.primary_hover = Some("#292524".into());
    light.colors.primary_active = light.colors.foreground.clone();
    light.colors.secondary = Some("#f5f5f4".into());
    light.colors.secondary_foreground = light.colors.primary.clone();
    light.colors.secondary_hover = Some("#efeeed".into());
    light.colors.secondary_active = Some("#e7e5e4".into());
    light.colors.muted_foreground = Some("#79716b".into());
    light.colors.border = Some("#e7e5e4".into());
    light.colors.input = light.colors.border.clone();
    light.colors.ring = Some("#a6a09b".into());
    light.colors.danger = Some("#e7000b".into());

    dark.colors.background = Some("#0c0a09".into());
    dark.colors.foreground = Some("#fafaf9".into());
    dark.colors.sidebar = Some("#1c1917".into());
    dark.colors.popover = dark.colors.background.clone();
    dark.colors.primary = Some("#e7e5e4".into());
    dark.colors.primary_foreground = dark.colors.sidebar.clone();
    dark.colors.primary_hover = dark.colors.foreground.clone();
    dark.colors.primary_active = Some("#d6d3d1".into());
    dark.colors.secondary = Some("#292524".into());
    dark.colors.secondary_foreground = dark.colors.foreground.clone();
    dark.colors.secondary_hover = Some("#33302e".into());
    dark.colors.secondary_active = Some("#3b3634".into());
    dark.colors.muted_foreground = Some("#a6a09b".into());
    dark.colors.border = Some("#ffffff1a".into());
    dark.colors.input = Some("#ffffff26".into());
    dark.colors.ring = Some("#79716b".into());
    dark.colors.danger = Some("#ff6467".into());

    for colors in [&mut light.colors, &mut dark.colors] {
        colors.accent = colors.secondary.clone();
        colors.accent_foreground = colors.secondary_foreground.clone();
        colors.muted = colors.secondary.clone();
        colors.sidebar_accent = colors.accent.clone();
        colors.sidebar_accent_foreground = colors.accent_foreground.clone();
        colors.sidebar_border = colors.border.clone();
        colors.sidebar_foreground = colors.foreground.clone();
        colors.popover_foreground = colors.foreground.clone();
        colors.danger_foreground = Some("#0c0a09".into());
        colors.danger_hover = colors.danger.clone();
        colors.danger_active = colors.danger.clone();
    }
    light.colors.danger_foreground = light.colors.background.clone();

    let active = if theme.is_dark() {
        theme.dark_theme.clone()
    } else {
        theme.light_theme.clone()
    };
    theme.apply_config(&active);
}

pub(crate) fn pick_paths(
    options: PathPromptOptions,
    cx: &mut App,
) -> impl Future<Output = anyhow::Result<Vec<PathBuf>>> + use<> {
    #[cfg(all(feature = "qualification", target_os = "macos"))]
    let scripted = crate::qualification::take_file_selection(cx);
    #[cfg(not(all(feature = "qualification", target_os = "macos")))]
    let scripted: Option<Vec<PathBuf>> = None;
    let choice = scripted.is_none().then(|| cx.prompt_for_paths(options));
    async move {
        match choice {
            Some(choice) => Ok(choice.await??.unwrap_or_default()),
            None => Ok(scripted.unwrap_or_default()),
        }
    }
}

pub(crate) fn control_text_size() -> Rems {
    rems(0.8125)
}

pub(crate) fn resize_handle(
    id: &'static str,
    axis: Axis,
    window: &mut Window,
    cx: &mut App,
) -> Stateful<Div> {
    let focus = window
        .use_keyed_state(id, cx, |_, cx| {
            cx.focus_handle().tab_index(0).tab_stop(true)
        })
        .read(cx)
        .clone();
    let ring = cx.theme().ring;
    let foreground = cx.theme().foreground;
    let focused = focus.is_focused(window);
    let thickness = if focused { px(3.) } else { px(2.) };
    let grip_size = match axis {
        Axis::Horizontal => size(thickness, px(24.)),
        Axis::Vertical => size(px(24.), thickness),
    };
    div()
        .id(id)
        .group(id)
        .track_focus(&focus)
        .flex()
        .items_center()
        .justify_center()
        .child(
            div()
                .id("grip")
                .w(grip_size.width)
                .h(grip_size.height)
                .rounded_full()
                .bg(if focused {
                    foreground
                } else {
                    cx.theme().muted_foreground.opacity(0.45)
                })
                .when(!focused, |grip| {
                    grip.group_hover(id, move |style| style.bg(ring))
                })
                .group_active(id, move |style| style.bg(foreground)),
        )
        // Preserve the editor or terminal focus while dragging.
        .capture_any_mouse_down(|event, window, _| {
            if event.button == MouseButton::Left {
                window.prevent_default();
            }
        })
        .on_click(move |_, window, _| focus.focus(window))
}

pub(crate) fn keyboard_scroll_viewport(
    id: impl Into<ElementId>,
    scroll: &UniformListScrollHandle,
    window: &mut Window,
    cx: &mut App,
) -> Stateful<Div> {
    keyboard_scroll_target(id, &scroll.0.borrow().base_handle, window, cx)
}

pub(crate) fn keyboard_scroll_area(
    id: impl Into<ElementId>,
    scroll: &ScrollHandle,
    window: &mut Window,
    cx: &mut App,
) -> Stateful<Div> {
    keyboard_scroll_target(id, scroll, window, cx).track_scroll(scroll)
}

fn keyboard_scroll_target(
    id: impl Into<ElementId>,
    scroll: &ScrollHandle,
    window: &mut Window,
    cx: &mut App,
) -> Stateful<Div> {
    let id = id.into();
    let focus = window
        .use_keyed_state(id.clone(), cx, |_, cx| {
            cx.focus_handle().tab_index(0).tab_stop(true)
        })
        .read(cx)
        .clone();
    let scroll = scroll.clone();
    let ring = cx.theme().ring;
    div()
        .id(id)
        .track_focus(&focus)
        .border_1()
        .border_color(transparent_black())
        .focus(move |style| style.border_color(ring))
        .on_key_down(move |event, window, cx| {
            if !focus.is_focused(window)
                || event.keystroke.modifiers.modified()
                || scroll.max_offset().height <= px(0.)
            {
                return;
            }
            let offset = scroll.offset();
            let page = scroll.bounds().size.height;
            let y = match event.keystroke.key.as_str() {
                "up" => offset.y + px(32.),
                "down" => offset.y - px(32.),
                "pageup" => offset.y + page,
                "pagedown" => offset.y - page,
                "home" => px(0.),
                "end" => -scroll.max_offset().height,
                _ => return,
            };
            scroll.set_offset(point(
                offset.x,
                y.clamp(-scroll.max_offset().height, px(0.)),
            ));
            window.refresh();
            cx.stop_propagation();
        })
}

pub fn heading(text: impl Into<SharedString>) -> Div {
    div()
        .text_lg()
        .font_weight(FontWeight::SEMIBOLD)
        .child(text.into())
}

pub fn section_title(text: impl Into<SharedString>) -> Div {
    div()
        .text_sm()
        .font_weight(FontWeight::SEMIBOLD)
        .child(text.into())
}

pub fn label(text: impl Into<SharedString>) -> Div {
    div()
        .text_size(control_text_size())
        .font_weight(FontWeight::MEDIUM)
        .child(text.into())
}

pub fn hint(text: impl Into<SharedString>, cx: &App) -> Div {
    div()
        .text_size(control_text_size())
        .text_color(cx.theme().muted_foreground)
        .child(text.into())
}

pub fn field(name: &'static str, state: &Entity<InputState>) -> Div {
    v_flex()
        .gap_1()
        .child(label(name))
        .child(control!(name, Input::new(state)))
}

pub fn choice(id: impl Into<ElementId>, title: impl Into<SharedString>, selected: bool) -> Button {
    Button::new(id)
        .small()
        .label(title)
        .selected(selected)
        .when(selected, |button| button.primary())
}
