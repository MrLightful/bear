use super::{
    document_tabs::tab_icon_button,
    terminal::{StatusChanged, TerminalView},
    *,
};
use gpui_component::{IconNamed, button::ButtonCustomVariant, scroll::ScrollableElement};

const DEFAULT_HEIGHT: f32 = 236.;
const MIN_HEIGHT: f32 = 100.;
const RESIZE_HANDLE: f32 = 5.;
const HEADER_HEIGHT: f32 = 32.;

#[derive(Default)]
pub(super) struct TerminalPane {
    tabs: Vec<TerminalTab>,
    active: Option<usize>,
    next_id: usize,
    scroll: ScrollHandle,
    open: bool,
    height: Option<f32>,
}

struct TerminalTab {
    id: usize,
    shell: Result<Entity<TerminalView>, String>,
    name: Option<String>,
}

pub(super) enum TerminalLaunch<'a> {
    Shell,
    Restart(usize),
    Action { name: &'a str, command: &'a str },
}

#[derive(Clone)]
struct ResizeTerminal(ThreadId);

impl TerminalPane {
    pub(super) fn release(&mut self, cx: &mut App) {
        for tab in self.tabs.drain(..) {
            if let Ok(terminal) = tab.shell {
                terminal.update(cx, |terminal, _| terminal.stop());
            }
        }
        self.active = None;
    }

    pub(super) fn has_running_terminal(&self, cx: &App) -> bool {
        self.tabs.iter().any(|tab| {
            tab.shell
                .as_ref()
                .is_ok_and(|terminal| terminal.read(cx).is_running())
        })
    }

    pub(super) fn running_rows(&self, thread: &ThreadId, cx: &Context<Desktop>) -> Vec<AnyElement> {
        self.tabs
            .iter()
            .filter(|tab| {
                tab.shell
                    .as_ref()
                    .is_ok_and(|terminal| terminal.read(cx).is_running())
            })
            .map(|tab| {
                let thread = thread.clone();
                let id = tab.id;
                let name = tab.name.clone().unwrap_or_else(|| format!("Terminal {id}"));
                control!(
                    format!("Show terminal/{name}"),
                    Button::new(("overview-terminal", id))
                        .small()
                        .compact()
                        .ghost()
                        .w_full()
                        .justify_start()
                        .icon(IconName::SquareTerminal)
                        .tooltip(format!("Show {name}"))
                        .child(label(name).min_w_0().truncate())
                        .on_click(cx.listener(move |view, _, window, cx| {
                            let Some(workspace) = view.workspaces.get_mut(&thread) else {
                                return;
                            };
                            let pane = &mut workspace.terminal;
                            if let Some(index) = pane.index_of(id) {
                                pane.open = true;
                                pane.select(index);
                                pane.focus_active(window, cx);
                                cx.notify();
                            }
                        }))
                )
                .into_any_element()
            })
            .collect()
    }

    pub(super) fn is_focused(&self, window: &Window, cx: &App) -> bool {
        self.active_tab()
            .and_then(|tab| tab.shell.as_ref().ok())
            .is_some_and(|terminal| terminal.read(cx).is_focused(window))
    }

    fn active_tab(&self) -> Option<&TerminalTab> {
        self.active.and_then(|index| self.tabs.get(index))
    }

    pub(super) fn focus_active(&self, window: &mut Window, cx: &App) {
        if let Some(terminal) = self.active_tab().and_then(|tab| tab.shell.as_ref().ok()) {
            terminal.read(cx).focus(window);
        }
    }

    fn instance_sidebar(&self, thread: &ThreadId, dock_width: f32, cx: &Context<Desktop>) -> Div {
        let width = (dock_width * 0.44).min(148.);
        div()
            .relative()
            .w(px(width))
            .h_full()
            .flex_shrink_0()
            .border_l_1()
            .border_color(cx.theme().sidebar_border)
            .bg(cx.theme().sidebar)
            .p_1()
            .child(
                v_flex()
                    .id("terminal-instances")
                    .size_full()
                    .gap_0p5()
                    .overflow_y_scroll()
                    .track_scroll(&self.scroll)
                    .children(self.tabs.iter().enumerate().map(|(index, tab)| {
                        tab.selector(thread, self.active == Some(index), width < 112., cx)
                    })),
            )
            .vertical_scrollbar(&self.scroll)
    }

    fn index_of(&self, id: usize) -> Option<usize> {
        self.tabs.iter().position(|tab| tab.id == id)
    }

    fn select(&mut self, index: usize) {
        self.active = Some(index);
        self.scroll.scroll_to_item(index);
    }
}

impl Desktop {
    pub(super) fn open_terminal(
        &mut self,
        thread: &ThreadId,
        launch: TerminalLaunch<'_>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self
            .right_sidebar
            .is_open(window.viewport_size().width >= NARROW_VIEWPORT_WIDTH)
        {
            self.right_sidebar.toggle(false);
        }
        let workspace = self.workspaces.get_mut(thread).expect("terminal workspace");
        let pane = &mut workspace.terminal;
        let replace = if let TerminalLaunch::Restart(id) = launch {
            let Some(index) = pane.index_of(id) else {
                return;
            };
            if pane.tabs[index]
                .shell
                .as_ref()
                .is_ok_and(|terminal| terminal.read(cx).is_running())
            {
                return;
            }
            Some(index)
        } else {
            None
        };
        let (name, command) = match launch {
            TerminalLaunch::Action { name, command } => (Some(name.to_owned()), Some(command)),
            _ => (None, None),
        };
        let shell = TerminalView::start(&self.runtime, &workspace.root, command, window, cx)
            .map_err(|error| format!("{error:#}"));
        if let Ok(terminal) = &shell {
            cx.subscribe(terminal, |_, _, _: &StatusChanged, cx| cx.notify())
                .detach();
        }
        let index = if let Some(index) = replace {
            pane.tabs[index] = TerminalTab {
                id: pane.tabs[index].id,
                shell,
                name,
            };
            index
        } else {
            pane.next_id += 1;
            pane.tabs.push(TerminalTab {
                id: pane.next_id,
                shell,
                name,
            });
            pane.tabs.len() - 1
        };
        pane.open = true;
        pane.select(index);
        pane.focus_active(window, cx);
        cx.notify();
    }

    fn close_terminal(
        &mut self,
        thread: &ThreadId,
        id: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let pane = &mut self
            .workspaces
            .get_mut(thread)
            .expect("terminal workspace")
            .terminal;
        let Some(index) = pane.index_of(id) else {
            return;
        };
        if let Ok(terminal) = pane.tabs.remove(index).shell {
            terminal.update(cx, |terminal, _| terminal.stop());
        }
        match pane.active {
            Some(active) if active == index => {
                if pane.tabs.is_empty() {
                    pane.active = None;
                    self.focus_workspace(window, cx);
                } else {
                    pane.select(index.min(pane.tabs.len() - 1));
                    pane.focus_active(window, cx);
                }
            }
            Some(active) if active > index => pane.select(active - 1),
            _ => {}
        }
        cx.notify();
    }

    pub(super) fn terminal_pane(
        &self,
        thread: &ConversationDetail,
        max_height: f32,
        dock_width: f32,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let thread = &thread.id;
        let pane = &self.workspaces[thread].terminal;
        let open = pane.open;
        let height = pane
            .height
            .unwrap_or(DEFAULT_HEIGHT)
            .clamp(MIN_HEIGHT, max_height);
        let toggle = if open {
            "Collapse terminal"
        } else {
            "Expand terminal"
        };
        let toggle_thread = thread.clone();
        let new_thread = thread.clone();
        let header = h_flex()
            .h(px(HEADER_HEIGHT))
            .flex_shrink_0()
            .px_2()
            .gap_1()
            .when(open, |header| {
                header
                    .bg(cx.theme().sidebar)
                    .border_b_1()
                    .border_color(cx.theme().sidebar_border)
            })
            .child(control!(
                toggle,
                (if open {
                    tab_icon_button(
                        "toggle-terminal",
                        IconName::ChevronDown.path(),
                        rems(0.875),
                        cx,
                    )
                    .size_6()
                    .p_0()
                } else {
                    Button::new("toggle-terminal")
                        .ghost()
                        .icon(IconName::ChevronRight)
                        .label("Terminal")
                })
                .small()
                .compact()
                .flex_none()
                .tooltip(toggle)
                .on_click(cx.listener(move |view, _, window, cx| {
                    let pane = &mut view
                        .workspaces
                        .get_mut(&toggle_thread)
                        .expect("terminal workspace")
                        .terminal;
                    pane.open = !open;
                    if open {
                        if pane.is_focused(window, cx) {
                            view.focus_workspace(window, cx);
                        }
                    } else if pane.next_id == 0 {
                        view.open_terminal(&toggle_thread, TerminalLaunch::Shell, window, cx);
                    } else if let Some(index) = pane.active {
                        pane.scroll.scroll_to_item(index);
                        pane.focus_active(window, cx);
                    }
                    cx.notify();
                }))
            ))
            .when(open, |header| {
                header
                    .child(label("Terminal").flex_1().min_w_0().truncate())
                    .children(self.terminal_action_picker(thread, cx))
                    .child(control!(
                        "New terminal",
                        tab_icon_button("new-terminal", IconName::Plus.path(), rems(0.875), cx)
                            .small()
                            .size_6()
                            .p_0()
                            .flex_shrink_0()
                            .tooltip("New terminal")
                            .on_click(cx.listener(move |view, _, window, cx| {
                                view.open_terminal(&new_thread, TerminalLaunch::Shell, window, cx)
                            }))
                    ))
            });
        let resize_thread = thread.clone();
        let drag = ResizeTerminal(thread.clone());
        v_flex()
            .w_full()
            .flex_shrink_0()
            .child(if open {
                control!(
                    "Resize terminal",
                    crate::ui::resize_handle("resize-terminal", window, cx)
                        .h(px(RESIZE_HANDLE))
                        .w_full()
                        .flex_shrink_0()
                        .cursor_row_resize()
                        .tooltip(|window, cx| {
                            gpui_component::tooltip::Tooltip::new(
                                "Resize terminal with the Up and Down arrow keys",
                            )
                            .build(window, cx)
                        })
                        .on_key_down(cx.listener(move |view, event: &KeyDownEvent, _, cx| {
                            if event.keystroke.modifiers.modified() {
                                return;
                            }
                            let delta = match event.keystroke.key.as_str() {
                                "up" => 16.,
                                "down" => -16.,
                                _ => return,
                            };
                            if let Some(workspace) = view.workspaces.get_mut(&resize_thread) {
                                workspace.terminal.height =
                                    Some((height + delta).clamp(MIN_HEIGHT, max_height));
                                cx.stop_propagation();
                                cx.notify();
                            }
                        }))
                        .occlude()
                        .border_b_1()
                        .border_color(cx.theme().sidebar_border)
                        .hover(|style| style.bg(cx.theme().sidebar_accent))
                        .on_drag(drag, |_, _, _, cx| cx.new(|_| EmptyView))
                )
            } else {
                div().h_px().w_full().bg(cx.theme().sidebar_border)
            })
            .child(header)
            .when(open, |container| {
                let contents = pane.active_tab().map_or_else(
                    || {
                        control!(
                            "No terminals open",
                            hint("No terminals open", cx).px_3().py_2()
                        )
                    },
                    |tab| tab.contents(thread, cx),
                );
                container.child(
                    h_flex()
                        .w_full()
                        .h(px(height - RESIZE_HANDLE - HEADER_HEIGHT))
                        .min_h_0()
                        .overflow_hidden()
                        .bg(cx.theme().background)
                        .child(contents.h_full().flex_1().min_w_0().overflow_hidden())
                        .when(!pane.tabs.is_empty(), |body| {
                            body.child(pane.instance_sidebar(thread, dock_width, cx))
                        }),
                )
            })
            .on_drag_move(cx.listener(
                move |view, event: &DragMoveEvent<ResizeTerminal>, window, cx| {
                    let height = f32::from(window.viewport_size().height - event.event.position.y);
                    if let Some(workspace) = view.workspaces.get_mut(&event.drag(cx).0) {
                        workspace.terminal.height = Some(height.clamp(MIN_HEIGHT, max_height));
                        cx.notify();
                    }
                },
            ))
    }
}

impl TerminalTab {
    fn selector(
        &self,
        thread: &ThreadId,
        active: bool,
        compact: bool,
        cx: &Context<Desktop>,
    ) -> impl IntoElement {
        let id = self.id;
        let name = self
            .name
            .clone()
            .unwrap_or_else(|| format!("Terminal {id}"));
        let _key = format!("Terminal tab/{name}");
        let close_label = format!("Close {name}");
        let close_thread = thread.clone();
        let select_thread = thread.clone();
        let theme = cx.theme();
        let running = self
            .shell
            .as_ref()
            .is_ok_and(|terminal| terminal.read(cx).is_running());
        let foreground = if active {
            theme.foreground
        } else {
            theme.muted_foreground
        };
        let hover = theme.muted;
        let short_name = if compact && self.name.is_none() {
            format!("#{id}")
        } else {
            name.clone()
        };
        let tooltip = if running {
            name.clone()
        } else {
            format!("{name} · Stopped")
        };

        h_flex()
            .id(("terminal-instance", id))
            .w_full()
            .h_7()
            .flex_shrink_0()
            .rounded_md()
            .pr_0p5()
            .when(active, |row| row.bg(theme.sidebar_accent))
            .when(!active, |row| row.hover(move |style| style.bg(hover)))
            .child(
                control!(
                    _key,
                    Button::new("select")
                        .custom(ButtonCustomVariant::new(cx).foreground(foreground))
                        .small()
                        .h_full()
                        .w_full()
                        .min_w_0()
                        .justify_start()
                        .overflow_hidden()
                        .pl_1p5()
                        .pr_0()
                        .tooltip(tooltip)
                        .child(
                            h_flex()
                                .min_w_0()
                                .gap_1()
                                .when(!compact || self.name.is_none(), |row| {
                                    row.child(
                                        Icon::new(if running {
                                            IconName::SquareTerminal
                                        } else {
                                            IconName::CircleX
                                        })
                                        .xsmall()
                                        .flex_shrink_0()
                                        .text_color(foreground),
                                    )
                                })
                                .child(
                                    div()
                                        .min_w_0()
                                        .truncate()
                                        .text_size(crate::ui::control_text_size())
                                        .when(active, |name| name.font_weight(FontWeight::SEMIBOLD))
                                        .child(short_name),
                                ),
                        )
                        .on_click(cx.listener(move |view, event: &ClickEvent, window, cx| {
                            let pane = &mut view
                                .workspaces
                                .get_mut(&select_thread)
                                .expect("terminal workspace")
                                .terminal;
                            if let Some(index) = pane.index_of(id) {
                                pane.select(index);
                                if !event.is_keyboard() {
                                    pane.focus_active(window, cx);
                                }
                                cx.notify();
                            }
                        }))
                )
                .flex_1()
                .min_w_0()
                .h_full(),
            )
            .child(control!(
                close_label.clone(),
                tab_icon_button("close", IconName::Close.path(), px(12.), cx)
                    .size(px(22.))
                    .flex_shrink_0()
                    .p_0()
                    .tooltip(close_label)
                    .on_click(cx.listener(move |view, _, window, cx| {
                        view.close_terminal(&close_thread, id, window, cx)
                    }))
            ))
    }

    fn contents(&self, thread: &ThreadId, cx: &Context<Desktop>) -> Div {
        let terminal = self.shell.as_ref().ok();
        let running = terminal.is_some_and(|terminal| terminal.read(cx).is_running());
        let status = self
            .shell
            .as_ref()
            .err()
            .map(String::as_str)
            .or_else(|| terminal.and_then(|terminal| terminal.read(cx).status()));
        let thread = thread.clone();
        let id = self.id;
        v_flex()
            .flex_1()
            .min_h_0()
            .when(status.is_some() || !running, |body| {
                body.child(
                    h_flex()
                        .flex_shrink_0()
                        .gap_2()
                        .px_2()
                        .py_1()
                        .when_some(status, |bar, status| {
                            bar.child(
                                control!(
                                    status.to_owned(),
                                    hint(status.to_owned(), cx).w_full().truncate()
                                )
                                .flex_1()
                                .min_w_0(),
                            )
                        })
                        .when(!running, |bar| {
                            bar.child(control!(
                                "Restart terminal",
                                Button::new("restart-terminal")
                                    .ghost()
                                    .small()
                                    .compact()
                                    .flex_none()
                                    .label("Restart")
                                    .on_click(cx.listener(move |view, _, window, cx| {
                                        view.open_terminal(
                                            &thread,
                                            TerminalLaunch::Restart(id),
                                            window,
                                            cx,
                                        );
                                    }))
                            ))
                        }),
                )
            })
            .when_some(terminal, |body, terminal| {
                body.child(
                    div()
                        .flex_1()
                        .min_h_0()
                        .overflow_hidden()
                        .child(terminal.clone()),
                )
            })
    }
}
