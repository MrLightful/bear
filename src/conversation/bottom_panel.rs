use super::{sidebar::PanelTransition, *};
use crate::background;
use crate::ui::{keyboard_scroll_area, section_title};
use huggler::{Change, NativeChild, NativeChildStatus, NativeThreadId, RunStatus};

const HEADER_HEIGHT: f32 = 36.;
const COLLAPSED_HEIGHT: f32 = HEADER_HEIGHT + 2.;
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
    transition: PanelTransition,
    focus: FocusHandle,
    header_focus: FocusHandle,
    jobs: Vec<background::Job>,
    jobs_loaded: bool,
    stop_error: Option<(Uuid, String)>,
    agents: Vec<NativeChild>,
    agent_updates: AgentUpdates,
    selected_process: Option<ProcessId>,
    process_list_scroll: ScrollHandle,
}

impl BottomPanel {
    pub(super) fn new(cx: &App) -> Self {
        Self {
            active: None,
            last_tab: TABS[0],
            preferred_height: DEFAULT_HEIGHT,
            transition: PanelTransition::default(),
            focus: cx.focus_handle(),
            header_focus: cx.focus_handle(),
            jobs: Vec::new(),
            jobs_loaded: false,
            stop_error: None,
            agents: Vec::new(),
            agent_updates: AgentUpdates::Loading,
            selected_process: None,
            process_list_scroll: ScrollHandle::new(),
        }
    }

    pub(super) fn show(&mut self, tab: PanelTab) {
        if self.active.is_none() {
            self.transition.retarget(false);
        }
        self.active = Some(tab);
        self.last_tab = tab;
    }

    pub(super) fn is_showing(&self, tab: PanelTab) -> bool {
        self.active == Some(tab)
    }

    fn content_has_focus(&self, window: &Window, cx: &App) -> bool {
        self.focus.contains_focused(window, cx) && !self.header_focus.contains_focused(window, cx)
    }

    pub(super) fn fraction(&mut self, window: &mut Window) -> f32 {
        self.transition.fraction(self.active.is_some(), window)
    }

    pub(super) fn height(&self, fraction: f32, window: &Window) -> f32 {
        COLLAPSED_HEIGHT + (self.expanded_height(window) - COLLAPSED_HEIGHT) * fraction
    }

    fn expanded_height(&self, window: &Window) -> f32 {
        self.preferred_height
            .clamp(MIN_HEIGHT, Self::max_height(window))
    }

    fn max_height(window: &Window) -> f32 {
        (f32::from(window.viewport_size().height) - 260.).max(MIN_HEIGHT)
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum AgentUpdates {
    Loading,
    Current,
    Unavailable,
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

#[derive(Clone, PartialEq, Eq)]
enum ProcessId {
    Job(Uuid),
    SubAgent(RunId, NativeThreadId),
    Conversation,
    SideChat(ThreadId),
}

impl ProcessId {
    fn for_agent(agent: &NativeChild) -> Self {
        Self::SubAgent(agent.run_id.clone(), agent.thread_id.clone())
    }

    fn element_id(&self) -> SharedString {
        match self {
            Self::Job(id) => format!("job/{id}").into(),
            Self::SubAgent(run, thread) => format!("sub-agent/{}/{}", run.0, thread.0).into(),
            Self::Conversation => "conversation-agent".into(),
            Self::SideChat(thread) => format!("side-chat/{}", thread.0).into(),
        }
    }

    fn presentation(&self) -> (&'static str, IconName) {
        match self {
            Self::Job(_) => ("Command", IconName::SquareTerminal),
            Self::SubAgent(..) => ("Sub-agent", IconName::Bot),
            Self::Conversation => ("Conversation", IconName::Bot),
            Self::SideChat(_) => ("Side chat", IconName::PanelRight),
        }
    }
}

struct BackgroundProcess<'a> {
    id: ProcessId,
    name: &'a str,
    status: &'static str,
    state: ProcessState,
    message: Option<&'a str>,
    job: Option<&'a background::Job>,
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum ProcessState {
    NeedsInput,
    Active,
    Failed,
    Finished,
    Unknown,
}

impl ProcessState {
    fn section(self) -> &'static str {
        match self {
            Self::NeedsInput | Self::Active => "Active",
            Self::Failed | Self::Finished => "Finished",
            Self::Unknown => "Unknown",
        }
    }

    fn color(self, cx: &App) -> Hsla {
        let palette = match self {
            Self::NeedsInput => (0x9a470c, 0xf6aa61),
            Self::Active => (0x285eaa, 0x7fb3ff),
            Self::Failed => return cx.theme().danger.blend(cx.theme().foreground.opacity(0.38)),
            _ => {
                return cx
                    .theme()
                    .muted_foreground
                    .blend(cx.theme().foreground.opacity(0.24));
            }
        };
        rgb(if cx.theme().is_dark() {
            palette.1
        } else {
            palette.0
        })
        .into()
    }
}

impl BackgroundProcess<'_> {
    fn row_name(&self) -> &str {
        if matches!(&self.id, ProcessId::SubAgent(..))
            && let Some(name) = self
                .name
                .strip_prefix("/root/")
                .filter(|name| !name.is_empty())
        {
            return name;
        }
        self.name
    }
}

impl Desktop {
    pub(super) fn watch_background_agents(&mut self, cx: &mut Context<Self>) {
        self.background_updates = None;
        let Some(thread) = &self.current else {
            return;
        };
        let id = thread.id.clone();
        let panel = &mut self.workspaces.get_mut(&id).unwrap().bottom_panel;
        if !panel.is_showing(PanelTab::Background) {
            return;
        }
        panel.agent_updates = AgentUpdates::Loading;
        let runtime = self.runtime.clone();
        let session = self.jobs.path().to_owned();
        let root = self.workspaces[&id].root.clone();
        let target = id.clone();
        let jobs = cx.spawn(async move |view, cx| {
            loop {
                let session = session.clone();
                let root = root.clone();
                let snapshot = cx
                    .background_executor()
                    .spawn(async move { background::jobs(&session, &root) })
                    .await;
                let updated = view.update(cx, |view, cx| {
                    let panel = &mut view.workspaces.get_mut(&target)?.bottom_panel;
                    if !panel.jobs_loaded || panel.jobs != snapshot {
                        panel.jobs = snapshot;
                        panel.jobs_loaded = true;
                        cx.notify();
                    }
                    Some(())
                });
                if !matches!(updated, Ok(Some(()))) {
                    break;
                }
                cx.background_executor()
                    .timer(std::time::Duration::from_millis(500))
                    .await;
            }
        });
        let agents = cx.spawn(async move |view, cx| {
            let initial = cx
                .background_executor()
                .spawn({
                    let id = id.clone();
                    async move { runtime.subscribe(&id, None) }
                })
                .await;
            let outcome: huggler::Result<()> = async {
                let (snapshot, mut updates) = initial?;
                view.update(cx, |view, cx| {
                    let panel = &mut view.workspaces.get_mut(&id)?.bottom_panel;
                    panel.agents = snapshot.native_children;
                    panel.agent_updates = AgentUpdates::Current;
                    cx.notify();
                    Some(())
                })
                .ok()
                .flatten()
                .ok_or(huggler::Error::Closed)?;
                loop {
                    let Change::NativeChild { child } = updates.next().await?.change else {
                        continue;
                    };
                    let updated = view.update(cx, |view, cx| {
                        let panel = &mut view.workspaces.get_mut(&id)?.bottom_panel;
                        if let Some(agent) = panel.agents.iter_mut().find(|agent| {
                            agent.run_id == child.run_id && agent.thread_id == child.thread_id
                        }) {
                            *agent = child;
                        } else {
                            panel.agents.push(child);
                        }
                        cx.notify();
                        Some(())
                    });
                    if !matches!(updated, Ok(Some(()))) {
                        return Ok(());
                    }
                }
            }
            .await;
            if outcome.is_err() {
                let _ = view.update(cx, |view, cx| {
                    if let Some(workspace) = view.workspaces.get_mut(&id) {
                        workspace.bottom_panel.agent_updates = AgentUpdates::Unavailable;
                        cx.notify();
                    }
                });
            }
        });
        self.background_updates = Some((agents, jobs));
    }

    fn background_processes<'a>(
        &'a self,
        thread: &'a ConversationDetail,
        panel: &'a BottomPanel,
    ) -> Vec<BackgroundProcess<'a>> {
        let mut processes: Vec<_> = panel
            .agents
            .iter()
            .rev()
            .map(|agent| BackgroundProcess {
                id: ProcessId::for_agent(agent),
                name: &agent.path,
                status: agent_activity::native_child_status(agent.status),
                state: match agent.status {
                    NativeChildStatus::RequiresAction => ProcessState::NeedsInput,
                    NativeChildStatus::Starting | NativeChildStatus::Running => {
                        ProcessState::Active
                    }
                    NativeChildStatus::Failed | NativeChildStatus::Disconnected => {
                        ProcessState::Failed
                    }
                    NativeChildStatus::Unknown => ProcessState::Unknown,
                    _ => ProcessState::Finished,
                },
                message: agent.result.as_deref(),
                job: None,
            })
            .collect();
        processes.extend(panel.jobs.iter().map(|job| BackgroundProcess {
            id: ProcessId::Job(job.id),
            name: &job.command,
            status: match job.outcome.as_deref() {
                None => "Running",
                Some("Stopped") => "Stopped",
                Some(_) => "Exited",
            },
            state: if job.outcome.is_none() {
                ProcessState::Active
            } else {
                ProcessState::Finished
            },
            message: None,
            job: Some(job),
        }));
        processes.extend(self.threads.iter().filter_map(|side| {
            if side_chat::side_chat_parent(&side.id) != Some(thread.id.0.as_str()) {
                return None;
            }
            Some(BackgroundProcess {
                id: ProcessId::SideChat(side.id.clone()),
                name: &side.name,
                status: run_label(side.status?)?,
                state: ProcessState::Active,
                message: None,
                job: None,
            })
        }));
        if let Some(status) = thread
            .foreground_run
            .as_ref()
            .and_then(|run| run_label(run.status))
        {
            processes.push(BackgroundProcess {
                id: ProcessId::Conversation,
                name: "Conversation agent",
                status,
                state: ProcessState::Active,
                message: Some(follow_ups::visible_stream(&thread.streaming_text)),
                job: None,
            });
        }
        processes.sort_by_key(|process| process.state);
        processes
    }

    fn background_activity(
        &self,
        thread: &ConversationDetail,
        panel: &BottomPanel,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let processes = self.background_processes(thread, panel);
        let selected = processes
            .iter()
            .find(|process| panel.selected_process.as_ref() == Some(&process.id))
            .or_else(|| processes.first());
        let unavailable = panel.agent_updates == AgentUpdates::Unavailable;
        let loading = !panel.jobs_loaded || panel.agent_updates == AgentUpdates::Loading;
        let body = v_flex()
            .size_full()
            .overflow_hidden()
            .when(unavailable, |body| {
                body.child(
                    h_flex()
                        .px_3()
                        .py_1()
                        .gap_2()
                        .flex_shrink_0()
                        .border_b_1()
                        .border_color(cx.theme().border)
                        .child(Icon::new(IconName::TriangleAlert).small().flex_shrink_0())
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .child(hint("Sub-agent updates unavailable", cx)),
                        )
                        .child(
                            Button::new("retry-background-agents")
                                .small()
                                .compact()
                                .label("Retry")
                                .on_click(cx.listener(|view, _, _, cx| {
                                    view.watch_background_agents(cx);
                                    cx.notify();
                                })),
                        ),
                )
            });
        let Some(selected) = selected else {
            return body.when(!unavailable, |body| {
                body.child(
                    v_flex()
                        .flex_1()
                        .justify_center()
                        .items_center()
                        .p_3()
                        .gap_1()
                        .text_center()
                        .when(loading, |empty| {
                            empty.child(hint("Loading background activity…", cx))
                        })
                        .when(!loading, |empty| {
                            empty
                                .child(control!(
                                    "No background activity yet",
                                    section_title("No background activity yet")
                                ))
                                .child(hint(
                                    "Commands, sub-agents, and live conversations appear here.",
                                    cx,
                                ))
                        }),
                )
            });
        };
        let list = keyboard_scroll_area(
            "background-processes",
            &panel.process_list_scroll,
            window,
            cx,
        )
        .h_full()
        .w_full()
        .overflow_y_scroll()
        .child(
            v_flex().min_w_0().p_1().gap_2().children(
                processes
                    .chunk_by(|a, b| a.state.section() == b.state.section())
                    .map(|group| {
                        let label = group[0].state.section();
                        v_flex()
                            .min_w_0()
                            .gap_0p5()
                            .child(control!(
                                format!("Background group/{label}"),
                                div()
                                    .px_2()
                                    .py_1()
                                    .text_xs()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(cx.theme().muted_foreground)
                                    .child(format!("{label}  ·  {}", group.len()))
                            ))
                            .children(group.iter().map(|process| {
                                self.background_process_row(&thread.id, process, &selected.id, cx)
                            }))
                    }),
            ),
        );
        body.child(
            h_flex()
                .flex_1()
                .min_h_0()
                .overflow_hidden()
                .child(
                    control!("Background process list", list)
                        .h_full()
                        .w(px(224.))
                        .max_w(relative(0.43))
                        .flex_shrink_0()
                        .bg(cx.theme().sidebar)
                        .border_r_1()
                        .border_color(cx.theme().border),
                )
                .child(control!(
                    "Background process details",
                    self.background_process_detail(&thread.id, selected, window, cx)
                )),
        )
    }

    fn background_process_row(
        &self,
        thread: &ThreadId,
        process: &BackgroundProcess<'_>,
        selected: &ProcessId,
        cx: &Context<Self>,
    ) -> Div {
        let active = selected == &process.id;
        let id = process.id.clone();
        let thread = thread.clone();
        let title = format!("{} · {}", process.name, process.status);
        let (kind, icon) = id.presentation();
        control!(
            format!("Background process/{title}"),
            Button::new(id.element_id())
                .ghost()
                .small()
                .w_full()
                .min_w_0()
                .h(px(40.))
                .px_2()
                .justify_start()
                .overflow_hidden()
                .selected(active)
                .tooltip(format!("{kind} · {title}"))
                .child(
                    h_flex()
                        .gap_2()
                        .w_full()
                        .min_w_0()
                        .child(
                            Icon::new(icon)
                                .small()
                                .flex_shrink_0()
                                .text_color(cx.theme().muted_foreground),
                        )
                        .child(
                            v_flex()
                                .flex_1()
                                .min_w_0()
                                .items_start()
                                .child(
                                    div()
                                        .max_w_full()
                                        .truncate()
                                        .when(active, |name| name.font_weight(FontWeight::SEMIBOLD))
                                        .child(process.row_name().to_owned()),
                                )
                                .child(
                                    div()
                                        .text_xs()
                                        .max_w_full()
                                        .truncate()
                                        .text_color(process.state.color(cx))
                                        .child(process.status),
                                ),
                        ),
                )
                .on_click(cx.listener(move |view, _, _, cx| {
                    if let Some(workspace) = view.workspaces.get_mut(&thread) {
                        let panel = &mut workspace.bottom_panel;
                        if panel.selected_process.as_ref() != Some(&id) {
                            panel.selected_process = Some(id.clone());
                            cx.notify();
                        }
                    }
                }))
        )
    }

    fn background_process_detail(
        &self,
        thread: &ThreadId,
        process: &BackgroundProcess<'_>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let thread_id = thread.clone();
        let (kind, _) = process.id.presentation();
        let context = match process.job {
            Some(job) => format!("{kind} · PID {}", job.pid),
            None => kind.to_owned(),
        };
        let mut header = h_flex()
            .w_full()
            .min_w_0()
            .flex_shrink_0()
            .px_3()
            .py_2()
            .gap_2()
            .border_b_1()
            .border_color(cx.theme().border)
            .child(
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .child(control!(
                        format!("Background detail/{}", process.name),
                        section_title(process.name.to_owned())
                            .id("background-detail-title")
                            .truncate()
                            .tooltip({
                                let title = process.name.to_owned();
                                move |window, cx| {
                                    gpui_component::tooltip::Tooltip::new(title.clone())
                                        .build(window, cx)
                                }
                            }),
                    ))
                    .child(
                        h_flex()
                            .gap_1()
                            .text_xs()
                            .overflow_hidden()
                            .child(
                                div()
                                    .flex_shrink_0()
                                    .text_color(process.state.color(cx))
                                    .child(process.status),
                            )
                            .child(
                                div()
                                    .truncate()
                                    .text_color(cx.theme().muted_foreground)
                                    .child(format!("· {context}")),
                            ),
                    ),
            );
        let mut content = v_flex().min_w_0().px_3().py_2().gap_2();
        if let Some(job) = process.job {
            let id = job.id;
            if job.outcome.is_none() {
                header = header.child(control!(
                    "Stop background process",
                    Button::new("stop-background-job")
                        .small()
                        .compact()
                        .label("Stop")
                        .on_click(cx.listener(move |view, _, _, cx| {
                            let result = background::stop(view.jobs.path(), id);
                            if let Some(workspace) = view.workspaces.get_mut(&thread_id) {
                                workspace.bottom_panel.stop_error =
                                    result.err().map(|error| (id, error.to_string()));
                                cx.notify();
                            }
                        })),
                ));
            }
            let stop_error = &self.workspaces[thread].bottom_panel.stop_error;
            content = content
                .when_some(
                    stop_error
                        .as_ref()
                        .filter(|(job_id, _)| *job_id == id && job.outcome.is_none()),
                    |body, (_, error)| {
                        body.child(
                            hint(format!("Couldn’t stop command. {error}"), cx)
                                .text_color(cx.theme().danger),
                        )
                    },
                )
                .when_some(
                    job.outcome
                        .as_deref()
                        .filter(|outcome| *outcome != process.status),
                    |body, outcome| body.child(hint(outcome.to_owned(), cx).text_xs()),
                )
                .when(job.output.is_empty(), |body| {
                    body.child(hint(
                        if job.outcome.is_none() {
                            "Waiting for output…"
                        } else {
                            "No output captured."
                        },
                        cx,
                    ))
                })
                .when(!job.output.is_empty(), |body| {
                    body.child(control!(
                        "Background command output",
                        div()
                            .text_xs()
                            .line_height(px(18.))
                            .font_family(cx.theme().mono_font_family.clone())
                            .child(job.output.clone()),
                    ))
                });
        } else if let ProcessId::SideChat(side) = &process.id {
            let side = side.clone();
            return v_flex().flex_1().min_w_0().h_full().child(
                header.child(
                    Button::new("open-background-side-chat")
                        .small()
                        .compact()
                        .label("Open side chat")
                        .on_click(cx.listener(move |view, _, window, cx| {
                            view.select_side_chat(&thread_id, &side, window, cx);
                        })),
                ),
            );
        } else if let Some(text) = process.message.filter(|text| !text.trim().is_empty()) {
            let message = markdown_view::Markdown::message(text).render(
                process.id.element_id().to_string(),
                text,
                None,
                window,
                cx,
            );
            content = content.child(control!(format!("Background message/{text}"), message));
        } else {
            content = content.child(hint(
                if matches!(
                    process.state,
                    ProcessState::NeedsInput | ProcessState::Active
                ) {
                    "Waiting for a reply…"
                } else {
                    "No result reported."
                },
                cx,
            ));
        }

        let scroll_id: SharedString =
            format!("background-output/{}/{}", thread.0, process.id.element_id()).into();
        let scroll = window
            .use_keyed_state(scroll_id.clone(), cx, |_, _| ScrollHandle::new())
            .read(cx)
            .clone();
        v_flex().flex_1().min_w_0().h_full().child(header).child(
            keyboard_scroll_area(scroll_id, &scroll, window, cx)
                .flex_1()
                .min_h_0()
                .w_full()
                .overflow_y_scroll()
                .child(content),
        )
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
        if panel.active.is_some() {
            panel.transition.retarget(true);
            panel.active = None;
            self.background_updates = None;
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
        if tab != PanelTab::Background {
            self.background_updates = None;
        }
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
            PanelTab::Background
                if self.background_updates.is_none()
                    || self.workspaces[&thread].bottom_panel.agent_updates
                        == AgentUpdates::Unavailable =>
            {
                self.watch_background_agents(cx);
            }
            PanelTab::Background => {}
        }
        cx.notify();
    }

    pub(super) fn bottom_panel(
        &self,
        thread: &ConversationDetail,
        width: Pixels,
        fraction: f32,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let panel = &self.workspaces[&thread.id].bottom_panel;
        // Keep the terminal grid at its expanded size throughout the reveal.
        let expanded = panel.active.is_some() || fraction > 0.;
        let height = panel.expanded_height(window);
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
        let contents = v_flex()
            .track_focus(&panel.focus)
            .w_full()
            .h(px(if expanded { height - 2. } else { HEADER_HEIGHT }))
            .flex_shrink_0()
            .overflow_hidden()
            .when(expanded, |contents| {
                contents.child(control!(
                    "Resize bottom panel",
                    crate::ui::resize_handle("resize-bottom-panel", Axis::Vertical, window, cx)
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
                        .on_drag(ResizeBottomPanel(thread.id.clone()), |_, _, _, cx| cx
                            .new(|_| EmptyView))
                ))
            })
            .child(header)
            .when(expanded, |contents| {
                let tab = panel.last_tab;
                let body = match tab {
                    #[cfg(target_os = "macos")]
                    PanelTab::Terminal => {
                        self.terminal_pane(&thread.id, width, cx).into_any_element()
                    }
                    PanelTab::Traces => self
                        .trace_panel(&thread.id, width, window, cx)
                        .into_any_element(),
                    PanelTab::Background => self
                        .background_activity(thread, panel, window, cx)
                        .into_any_element(),
                };
                contents.child(
                    div()
                        .flex_1()
                        .min_h_0()
                        .overflow_hidden()
                        .border_t_1()
                        .border_color(cx.theme().sidebar_border)
                        .child(body),
                )
            });
        panel_frame(v_flex(), cx)
            .w_full()
            .h(px(panel.height(fraction, window)))
            .flex_shrink_0()
            .child(contents)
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
