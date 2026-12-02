use gpui::{prelude::*, *};
use gpui_component::{
    ActiveTheme, Selectable, Sizable, Theme,
    button::{Button, ButtonVariants},
    input::{Input, InputState},
    v_flex,
};
use std::{path::PathBuf, rc::Rc};

pub(crate) const INLINE_CHIP_RADIUS: Pixels = px(5.);

pub(crate) fn init_theme(cx: &mut App) {
    let theme = Theme::global_mut(cx);
    let dark = &mut Rc::make_mut(&mut theme.dark_theme).colors;
    dark.background = Some("#171615".into());
    dark.sidebar = Some("#201e1c".into());
    dark.sidebar_accent = Some("#302d2a".into());
    dark.secondary = dark.sidebar_accent.clone();
    dark.secondary_hover = Some("#3a3632".into());
    dark.secondary_active = dark.secondary_hover.clone();
    dark.muted = Some("#2c2926".into());
    dark.muted_foreground = Some("#aaa49e".into());
    dark.border = Some("#34312e".into());
    dark.sidebar_border = dark.border.clone();
    dark.popover = Some("#252220".into());
    dark.accent = dark.sidebar_accent.clone();

    let light = &mut Rc::make_mut(&mut theme.light_theme).colors;
    light.background = Some("#f9f9f9".into());
    light.sidebar = Some("#f4f4f4".into());
    light.sidebar_accent = Some("#dfdfdf".into());
    light.secondary = Some("#efefef".into());
    light.secondary_hover = Some("#eaeaea".into());
    light.secondary_active = light.sidebar_accent.clone();
    light.muted = light.secondary.clone();
    light.muted_foreground = Some("#606060".into());
    light.border = Some("#dfdfdf".into());
    light.sidebar_border = light.border.clone();
    light.popover = Some("#fafafa".into());
    light.accent = light.secondary.clone();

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

pub(crate) fn resize_handle(id: &'static str, window: &mut Window, cx: &mut App) -> Stateful<Div> {
    let focus = window
        .use_keyed_state(id, cx, |_, cx| {
            cx.focus_handle().tab_index(0).tab_stop(true)
        })
        .read(cx)
        .clone();
    let ring = cx.theme().ring;
    div()
        .id(id)
        .track_focus(&focus)
        .focus(move |style| style.bg(ring))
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
