use super::{
    document_tabs::tab_icon_button,
    terminal::{StatusChanged, TerminalView},
    *,
};
use gpui_component::{IconNamed, button::ButtonCustomVariant, scroll::ScrollableElement};

const HEADER_HEIGHT: f32 = 32.;

#[derive(Default)]
pub(super) struct TerminalPane {
    tabs: Vec<TerminalTab>,
    active: Option<usize>,
    watched: Option<usize>,
    next_id: usize,
    scroll: ScrollHandle,
}

struct TerminalTab {
    id: usize,
    shell: Result<Entity<TerminalView>, String>,
    name: Option<String>,
}

pub(super) enum TerminalLaunch<'a> {
    Shell { focus: bool },
    Restart(usize),
    Action { name: &'a str, command: &'a str },
}

impl TerminalPane {
    pub(super) fn release(&mut self, cx: &mut App) {
        for tab in self.tabs.drain(..) {
            if let Ok(terminal) = tab.shell {
                terminal.update(cx, |terminal, _| terminal.stop());
            }
        }
        self.active = None;
        self.watched = None;
    }

    pub(super) fn has_running_terminal(&self, cx: &App) -> bool {
        self.tabs.iter().any(|tab| {
            tab.shell
                .as_ref()
                .is_ok_and(|terminal| terminal.read(cx).is_running())
        })
    }

    pub(super) fn background_rows(
        &self,
        thread: &ThreadId,
        cx: &Context<Desktop>,
    ) -> Vec<AnyElement> {
        self.tabs
            .iter()
            .filter(|tab| {
                self.watched == Some(tab.id)
                    || tab
                        .shell
                        .as_ref()
                        .is_ok_and(|terminal| terminal.read(cx).is_running())
            })
            .map(|tab| {
                let thread = thread.clone();
                let id = tab.id;
                let name = tab.display_name();
                let watching = self.watched == Some(id);
                let action = if watching {
                    format!("Stop watching {name}")
                } else {
                    format!("Watch {name}")
                };
                control!(
                    action.clone(),
                    Button::new(("background-terminal", id))
                        .small()
                        .compact()
                        .ghost()
                        .w_full()
                        .justify_start()
                        .icon(IconName::SquareTerminal)
                        .selected(watching)
                        .tooltip(action)
                        .child(label(name).min_w_0().truncate())
                        .on_click(cx.listener(move |view, _, _, cx| {
                            if let Some(workspace) = view.workspaces.get_mut(&thread) {
                                let pane = &mut workspace.terminal;
                                pane.watched =
                                    (!watching && pane.index_of(id).is_some()).then_some(id);
                                cx.notify();
                            }
                        }))
                )
                .into_any_element()
            })
            .collect()
    }

    pub(super) fn watched_contents(&self, thread: &ThreadId, cx: &Context<Desktop>) -> Option<Div> {
        let tab = self.tabs.get(self.index_of(self.watched?)?)?;
        Some(tab.contents(thread, cx))
    }

    pub(super) fn never_launched(&self) -> bool {
        self.next_id == 0
    }

    fn active_tab(&self) -> Option<&TerminalTab> {
        self.active.and_then(|index| self.tabs.get(index))
    }

    pub(super) fn focus_active(&self, window: &mut Window, cx: &App) {
        if let Some(tab) = self.active_tab() {
            tab.focus(window, cx);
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
        let restarting_watch = matches!(launch, TerminalLaunch::Restart(id) if pane.watched == Some(id))
            && workspace
                .bottom_panel
                .is_showing(bottom_panel::PanelTab::Background);
        if restarting_watch {
            pane.tabs[index].focus(window, cx);
        } else {
            workspace
                .bottom_panel
                .show(bottom_panel::PanelTab::Terminal);
            pane.select(index);
            if !matches!(launch, TerminalLaunch::Shell { focus: false }) {
                pane.focus_active(window, cx);
            }
        }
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
        if pane.watched == Some(id) {
            pane.watched = None;
        }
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
        thread: &ThreadId,
        width: Pixels,
        cx: &Context<Self>,
    ) -> Div {
        let pane = &self.workspaces[thread].terminal;
        let new_thread = thread.clone();
        let header = h_flex()
            .h(px(HEADER_HEIGHT))
            .flex_shrink_0()
            .px_2()
            .gap_1()
            .border_b_1()
            .border_color(cx.theme().sidebar_border)
            .child(div().flex_1())
            .children(self.terminal_action_picker(thread, cx))
            .child(control!(
                "New terminal",
                tab_icon_button("new-terminal", IconName::Plus.path(), rems(0.875), cx)
                    .small()
                    .size_6()
                    .p_0()
                    .tooltip("New terminal")
                    .on_click(cx.listener(move |view, _, window, cx| {
                        view.open_terminal(
                            &new_thread,
                            TerminalLaunch::Shell { focus: true },
                            window,
                            cx,
                        )
                    }))
            ));
        let contents = pane.active_tab().map_or_else(
            || {
                control!(
                    "No terminals open",
                    hint("No terminals open", cx).px_3().py_2()
                )
            },
            |tab| tab.contents(thread, cx),
        );
        v_flex().size_full().min_h_0().child(header).child(
            h_flex()
                .flex_1()
                .min_h_0()
                .overflow_hidden()
                .child(contents.h_full().flex_1().min_w_0().overflow_hidden())
                .when(!pane.tabs.is_empty(), |body| {
                    body.child(pane.instance_sidebar(thread, f32::from(width), cx))
                }),
        )
    }
}

impl TerminalTab {
    fn display_name(&self) -> String {
        let id = self.id;
        match &self.name {
            Some(name) => format!("{name} · {id}"),
            None => format!("Terminal {id}"),
        }
    }

    fn focus(&self, window: &mut Window, cx: &App) {
        if let Ok(terminal) = &self.shell {
            terminal.read(cx).focus(window);
        }
    }

    fn selector(
        &self,
        thread: &ThreadId,
        active: bool,
        compact: bool,
        cx: &Context<Desktop>,
    ) -> impl IntoElement {
        let id = self.id;
        let name = self.display_name();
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
