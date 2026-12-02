use super::*;
use huggler::RunStatus;

const HEADER_HEIGHT: f32 = 36.;
const RESIZE_HANDLE: f32 = 5.;
const DEFAULT_HEIGHT: f32 = 252.;
const MIN_HEIGHT: f32 = 132.;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum PanelTab {
    #[cfg(target_os = "macos")]
    Terminal,
    Traces,
    Background,
}

const TABS: &[PanelTab] = &[
    #[cfg(target_os = "macos")]
    PanelTab::Terminal,
    PanelTab::Traces,
    PanelTab::Background,
];

impl PanelTab {
    fn label(self) -> &'static str {
        match self {
            #[cfg(target_os = "macos")]
            Self::Terminal => "Terminal",
            Self::Traces => "Traces",
            Self::Background => "Background",
        }
    }
}

pub(super) struct BottomPanel {
    active: Option<PanelTab>,
    last_tab: PanelTab,
    preferred_height: f32,
    focus: FocusHandle,
    header_focus: FocusHandle,
}

impl BottomPanel {
    pub(super) fn new(cx: &App) -> Self {
        Self {
            active: None,
            last_tab: TABS[0],
            preferred_height: DEFAULT_HEIGHT,
            focus: cx.focus_handle(),
            header_focus: cx.focus_handle(),
        }
    }

    pub(super) fn show(&mut self, tab: PanelTab) {
        self.active = Some(tab);
        self.last_tab = tab;
    }

    pub(super) fn is_showing(&self, tab: PanelTab) -> bool {
        self.active == Some(tab)
    }

    fn content_has_focus(&self, window: &Window, cx: &App) -> bool {
        self.focus.contains_focused(window, cx) && !self.header_focus.contains_focused(window, cx)
    }

    pub(super) fn height(&self, window: &Window) -> f32 {
        if self.active.is_some() {
            self.preferred_height
                .clamp(MIN_HEIGHT, Self::max_height(window))
        } else {
            HEADER_HEIGHT + 1.
        }
    }

    fn max_height(window: &Window) -> f32 {
        (f32::from(window.viewport_size().height) - 260.).max(MIN_HEIGHT)
    }
}

#[derive(Clone)]
struct ResizeBottomPanel(ThreadId);

fn run_label(status: RunStatus) -> Option<&'static str> {
    match status {
        RunStatus::Starting => Some("Starting"),
        RunStatus::Running => Some("Running"),
        RunStatus::Waiting => Some("Waiting"),
        _ => None,
    }
}

impl Desktop {
    fn background_processes(
        &self,
        thread: &ConversationDetail,
        cx: &Context<Self>,
    ) -> Vec<AnyElement> {
        let mut processes = Vec::new();
        if let Some(status) = thread
            .foreground_run
            .as_ref()
            .and_then(|run| run_label(run.status))
        {
            processes.push(hint(format!("Conversation agent · {status}"), cx).into_any_element());
        }
        for side in self
            .threads
            .iter()
            .filter(|side| side_chat::side_chat_parent(&side.id) == Some(thread.id.0.as_str()))
        {
            if let Some(status) = side.status.and_then(run_label) {
                processes.push(hint(format!("{} · {status}", side.name), cx).into_any_element());
            }
        }
        if self
            .threads
            .iter()
            .any(|summary| summary.id == thread.id && summary.active_children)
        {
            processes.push(hint("Delegated agent work active", cx).into_any_element());
        }
        #[cfg(target_os = "macos")]
        processes.extend(
            self.workspaces[&thread.id]
                .terminal
                .background_rows(&thread.id, cx),
        );
        processes
    }

    pub(crate) fn toggle_bottom_panel(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.local_workspace_visible() {
            return;
        }
        let Some(thread) = self.current.as_ref() else {
            return;
        };
        let panel = &mut self
            .workspaces
            .get_mut(&thread.id)
            .expect("selected workspace")
            .bottom_panel;
        if panel.active.take().is_some() {
            if panel.content_has_focus(window, cx) {
                self.focus_workspace(window, cx);
            }
            cx.notify();
        } else {
            let tab = panel.last_tab;
            self.show_bottom_tab(tab, true, window, cx);
        }
    }

    fn show_bottom_tab(
        &mut self,
        tab: PanelTab,
        focus_terminal: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(thread) = self.current.as_ref().map(|thread| thread.id.clone()) else {
            return;
        };
        let panel = &self.workspaces[&thread].bottom_panel;
        if !panel.is_showing(tab) && panel.content_has_focus(window, cx) {
            self.focus_workspace(window, cx);
        }
        let workspace = self
            .workspaces
            .get_mut(&thread)
            .expect("selected workspace");
        workspace.bottom_panel.show(tab);
        #[cfg(not(target_os = "macos"))]
        let _ = focus_terminal;
        match tab {
            #[cfg(target_os = "macos")]
            PanelTab::Terminal => {
                if workspace.terminal.never_launched() {
                    self.open_terminal(
                        &thread,
                        terminal_pane::TerminalLaunch::Shell {
                            focus: focus_terminal,
                        },
                        window,
                        cx,
                    );
                } else if focus_terminal {
                    workspace.terminal.focus_active(window, cx);
                }
            }
            PanelTab::Traces => self.refresh_trace_list(),
            PanelTab::Background => {}
        }
        cx.notify();
    }

    pub(super) fn bottom_panel(
        &self,
        thread: &ConversationDetail,
        width: Pixels,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let panel = &self.workspaces[&thread.id].bottom_panel;
        let height = panel.height(window);
        let resize_thread = thread.id.clone();
        let header = h_flex()
            .track_focus(&panel.header_focus)
            .h(px(HEADER_HEIGHT))
            .flex_shrink_0()
            .px_2()
            .gap_1()
            .children(TABS.iter().copied().map(|tab| {
                let label = tab.label();
                control!(
                    format!("{label} tab"),
                    Button::new(label)
                        .ghost()
                        .small()
                        .compact()
                        .label(label)
                        .selected(panel.active == Some(tab))
                        .when(panel.active == Some(tab), |button| {
                            button
                                .bg(cx.theme().sidebar_accent)
                                .text_color(cx.theme().sidebar_accent_foreground)
                        })
                        .on_click(cx.listener(move |view, event: &ClickEvent, window, cx| {
                            view.show_bottom_tab(tab, !event.is_keyboard(), window, cx);
                        }))
                )
            }))
            .child(div().flex_1())
            .child(control!(
                if panel.active.is_some() {
                    "Hide bottom panel"
                } else {
                    "Show bottom panel"
                },
                Button::new("toggle-bottom-panel")
                    .ghost()
                    .small()
                    .size_6()
                    .p_0()
                    .icon(if panel.active.is_some() {
                        IconName::PanelBottomOpen
                    } else {
                        IconName::PanelBottom
                    })
                    .selected(panel.active.is_some())
                    .tooltip_with_action("Toggle bottom panel", &crate::ToggleBottomPanel, None)
                    .on_click(cx.listener(|view, _, window, cx| {
                        view.toggle_bottom_panel(window, cx);
                    }))
            ));
        v_flex()
            .track_focus(&panel.focus)
            .w_full()
            .h(px(height))
            .flex_shrink_0()
            .overflow_hidden()
            .bg(cx.theme().sidebar)
            .child(if panel.active.is_some() {
                control!(
                    "Resize bottom panel",
                    crate::ui::resize_handle("resize-bottom-panel", window, cx)
                        .h(px(RESIZE_HANDLE))
                        .w_full()
                        .flex_shrink_0()
                        .cursor_row_resize()
                        .tooltip(|window, cx| {
                            gpui_component::tooltip::Tooltip::new(
                                "Resize bottom panel with the Up and Down arrow keys",
                            )
                            .build(window, cx)
                        })
                        .on_key_down(cx.listener(move |view, event: &KeyDownEvent, window, cx| {
                            if event.keystroke.modifiers.modified() {
                                return;
                            }
                            let delta = match event.keystroke.key.as_str() {
                                "up" => 16.,
                                "down" => -16.,
                                _ => return,
                            };
                            if let Some(workspace) = view.workspaces.get_mut(&resize_thread) {
                                workspace.bottom_panel.preferred_height = (height + delta)
                                    .clamp(MIN_HEIGHT, BottomPanel::max_height(window));
                                cx.stop_propagation();
                                cx.notify();
                            }
                        }))
                        .occlude()
                        .border_t_1()
                        .border_color(cx.theme().sidebar_border)
                        .hover(|style| style.bg(cx.theme().sidebar_accent))
                        .on_drag(ResizeBottomPanel(thread.id.clone()), |_, _, _, cx| cx
                            .new(|_| EmptyView))
                )
            } else {
                div().h_px().w_full().bg(cx.theme().sidebar_border)
            })
            .child(header)
            .when_some(panel.active, |panel, tab| {
                let body = match tab {
                    #[cfg(target_os = "macos")]
                    PanelTab::Terminal => {
                        self.terminal_pane(&thread.id, width, cx).into_any_element()
                    }
                    PanelTab::Traces => self
                        .trace_panel(&thread.id, width, window, cx)
                        .into_any_element(),
                    PanelTab::Background => {
                        let processes = self.background_processes(thread, cx);
                        let list = v_flex()
                            .id("background-processes")
                            .h_full()
                            .overflow_y_scroll()
                            .px_3()
                            .py_2()
                            .gap_1()
                            .when(processes.is_empty(), |body| {
                                body.child(control!(
                                    "No active processes",
                                    hint("No active processes", cx)
                                ))
                            })
                            .children(processes);
                        #[cfg(target_os = "macos")]
                        if let Some(output) = self.workspaces[&thread.id]
                            .terminal
                            .watched_contents(&thread.id, cx)
                        {
                            h_flex()
                                .size_full()
                                .child(list.w(width * 0.36).max_w(px(240.)).flex_none())
                                .child(
                                    v_flex()
                                        .h_full()
                                        .flex_1()
                                        .min_w_0()
                                        .overflow_hidden()
                                        .border_l_1()
                                        .border_color(cx.theme().sidebar_border)
                                        .child(
                                            hint("Interactive terminal", cx)
                                                .text_xs()
                                                .px_2()
                                                .py_1()
                                                .flex_shrink_0(),
                                        )
                                        .child(output),
                                )
                                .into_any_element()
                        } else {
                            list.w_full().into_any_element()
                        }
                        #[cfg(not(target_os = "macos"))]
                        list.w_full().into_any_element()
                    }
                };
                panel.child(
                    div()
                        .flex_1()
                        .min_h_0()
                        .overflow_hidden()
                        .border_t_1()
                        .border_color(cx.theme().sidebar_border)
                        .bg(cx.theme().background)
                        .child(body),
                )
            })
            .on_drag_move(cx.listener(
                move |view, event: &DragMoveEvent<ResizeBottomPanel>, window, cx| {
                    if let Some(workspace) = view.workspaces.get_mut(&event.drag(cx).0) {
                        let height = f32::from(event.bounds.bottom() - event.event.position.y);
                        workspace.bottom_panel.preferred_height =
                            height.clamp(MIN_HEIGHT, BottomPanel::max_height(window));
                        cx.notify();
                    }
                },
            ))
    }
}
