mod agent_activity;
mod archive;
pub(crate) mod archive_names;
mod attachments;
mod backlog;
mod bottom_panel;
mod document_tabs;
mod file_tree;
pub(crate) mod follow_ups;
mod launch_workspace;
pub(crate) mod markdown_view;
mod mcp_status;
mod models;
mod overview;
mod project_access;
mod project_actions;
mod projects;
mod pull_requests;
mod queue;
mod side_chat;
pub(crate) use side_chat::is_side_chat;
mod sidebar;
mod skills;
mod suggestions;
mod svg_preview;
#[cfg(target_os = "macos")]
mod terminal;
#[cfg(target_os = "macos")]
mod terminal_pane;
mod thread_markers;
mod traces;
mod transcript;

use attachments::Attachments;
use backlog::{Backlog, DraftError, LaunchDraft};
pub(crate) use document_tabs::DOCUMENT_CONTEXT;
use document_tabs::{Document, DocumentTabs};
use file_tree::{FileAction, FileTree};
use gpui_component::list::ListState;
use launch_workspace::{LaunchWorkspace, WorkspaceMode};
use models::Models;
pub(crate) use models::ProviderCatalog;
use transcript::TurnClock;
#[cfg(unix)]
pub(crate) use transcript::permission_card;

use self::launch_workspace::{LaunchProgress, WorktreeStage};
use crate::{
    changes::{Changes, OpenDiff, RevertFinished, compact_file_count},
    git,
    paths::StoragePaths,
    questions::Questions,
    settings::{FollowUp, Preferences, SendShortcut, Settings, SettingsEvent, SettingsTarget},
    ui::{PANEL_GAP, field, heading, hint, label, panel_frame},
};
use gpui::{prelude::*, *};
use gpui_component::{
    ActiveTheme, Disableable, Icon, IconName, Selectable, Sizable,
    button::{Button, ButtonVariants},
    h_flex,
    input::{Input, InputEvent, InputState},
    v_flex,
};
use huggler::{
    Action, Command, CommandId, ConversationDetail, ConversationSummary, HistoryCursor, Huggler,
    ModelOptions, Provider, ProviderInstanceId, RunId, SteerOutcome, ThreadId,
};
use std::{
    collections::{HashMap, HashSet},
    fs,
    path::{Path, PathBuf},
    sync::Arc,
};
use uuid::Uuid;

const NARROW_VIEWPORT_WIDTH: Pixels = px(900.);
const WORKSPACE_HEADER_HEIGHT: Rems = Rems(2.5);

pub(crate) const COMPOSER_CONTEXT: &str = "HugglerComposer";

fn prefers_reduced_motion() -> bool {
    #[cfg(target_os = "macos")]
    {
        objc2_app_kit::NSWorkspace::sharedWorkspace().accessibilityDisplayShouldReduceMotion()
    }
    #[cfg(not(target_os = "macos"))]
    {
        false
    }
}

fn history_at_bottom(scroll: &ScrollHandle) -> bool {
    scroll.max_offset().height + scroll.offset().y <= px(2.)
}

pub(crate) fn conversation_error_response(message: &str, cx: &App) -> Div {
    control!(
        format!("error/{message}"),
        div()
            .min_w_0()
            .text_sm()
            .text_color(cx.theme().danger)
            .child(message.to_owned()),
    )
}

struct ConversationError {
    after: Option<huggler::MessageId>,
    message: String,
    unsent_message: Option<String>,
}

struct Workspace {
    root: PathBuf,
    agent_repositories_pending: bool,
    project_access: project_access::ProjectAccess,
    main_worktree: Option<PathBuf>,
    worktree_initialized: bool,
    files: Entity<FileTree>,
    changes: Entity<Changes>,
    documents: DocumentTabs,
    traces: traces::Traces,
    bottom_panel: bottom_panel::BottomPanel,
    draft: Entity<InputState>,
    queue: queue::MessageQueue,
    side_chats: side_chat::SideChats,
    attachments: Attachments,
    errors: Vec<ConversationError>,
    questions: HashMap<huggler::RequestId, Entity<Questions>>,
    #[cfg(target_os = "macos")]
    terminal: terminal_pane::TerminalPane,
}

impl Workspace {
    fn refresh_after_checkout_update(&self, tab: WorkspaceTab, cx: &mut App) {
        WorkspaceTab::Changes.refresh(self, cx);
        if tab == WorkspaceTab::AllFiles {
            tab.refresh(self, cx);
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum WorkspaceTab {
    Overview,
    AllFiles,
    Changes,
}

impl WorkspaceTab {
    fn label(self) -> &'static str {
        match self {
            Self::Overview => "Overview",
            Self::AllFiles => "All files",
            Self::Changes => "Changes",
        }
    }

    fn refresh(self, workspace: &Workspace, cx: &mut App) {
        match self {
            Self::AllFiles => workspace.files.update(cx, |tree, cx| tree.refresh(cx)),
            Self::Changes => workspace.changes.update(cx, |panel, cx| panel.refresh(cx)),
            Self::Overview => {}
        }
    }
}

pub struct Desktop {
    settings: Entity<Settings>,
    update_checker: Entity<crate::app_updates::UpdateChecker>,
    show_settings: bool,
    show_skills: bool,
    show_archive: bool,
    archive: archive::Archive,
    skills: Option<Entity<skills::Skills>>,
    backlog: Backlog,
    #[cfg(unix)]
    remote_project: Option<Entity<crate::machines::RemoteProject>>,
    #[cfg(unix)]
    remote_projects: HashMap<
        (huggler::EnvironmentId, huggler::ProjectId),
        Entity<crate::machines::RemoteProject>,
    >,
    navigation: sidebar::Sidebar,
    right_sidebar: sidebar::Sidebar,
    workspace_tab: WorkspaceTab,
    overview: overview::Overview,
    focus: FocusHandle,
    workspaces: HashMap<ThreadId, Workspace>,
    unsaved_worktree_history: HashSet<ThreadId>,
    runtime: Arc<Huggler>,
    executor: tokio::runtime::Handle,
    selection_file: PathBuf,
    scratch_root: PathBuf,
    threads: Vec<ConversationSummary>,
    sidebar_checkouts: HashMap<ThreadId, Option<sidebar::ConversationCheckout>>,
    project_launches: HashMap<ThreadId, PathBuf>,
    sidebar_saved_checkouts: Vec<PathBuf>,
    sidebar_checkout_lookup: Option<Task<()>>,
    stash: thread_markers::ThreadMarkers,
    side_chat_requests: thread_markers::ThreadMarkers,
    #[cfg(target_os = "macos")]
    agent_activity: agent_activity::AgentActivity,
    expanded_sections: HashMap<sidebar::Section, bool>,
    current: Option<ConversationDetail>,
    pull_request: Option<crate::github::Status>,
    pull_request_repositories: Vec<String>,
    pull_request_watch: Option<Task<()>>,
    merged_pr_watch: Option<Task<()>>,
    pull_request_action: HashSet<ThreadId>,
    checkout_unavailable: bool,
    before: Option<HistoryCursor>,
    subscription: Option<Task<()>>,
    jobs: crate::background::Session,
    background_updates: Option<(Task<()>, Task<()>)>,
    side_chat_updates: Option<Task<()>>,
    command_log: Option<CommandLog>,
    expanded_activity: HashSet<(RunId, Option<String>)>,
    turn_clock: Option<Entity<TurnClock>>,
    full_messages: HashMap<huggler::MessageId, String>,
    file_preview: Option<((huggler::MessageId, usize), attachments::FilePreview)>,
    thread_updates: Option<Task<()>>,
    history_scroll: ScrollHandle,
    checkout: Entity<InputState>,
    picked_checkout: Option<projects::CheckoutSelection>,
    project_picker: Option<Entity<ListState<projects::ProjectPicker>>>,
    checkout_browse: Option<Task<()>>,
    launch_workspace: LaunchWorkspace,
    branch: Entity<InputState>,
    launching: Option<LaunchProgress>,
    pending_first_messages: HashSet<ThreadId>,
    name: Entity<InputState>,
    starter: Entity<InputState>,
    starter_attachments: Attachments,
    launch_setup: bool,
    prompt: Entity<InputState>,
    suggestions: suggestions::Suggestions,
    launch_provider: Option<ProviderInstanceId>,
    launch_model: Option<String>,
    launch_model_options: ModelOptions,
    model_picker: Option<Entity<ListState<Models>>>,
    mcp_status: Option<mcp_status::McpStatus>,
    mcp_status_focus: FocusHandle,
    model_catalogs: HashMap<(ProviderInstanceId, PathBuf), Entity<ProviderCatalog>>,
    checkout_preload: Option<Task<()>>,
    error: Option<String>,
}

struct CommandLog {
    run: RunId,
    item: String,
    content: Option<huggler::Result<huggler::CommandOutput>>,
    _reader: Task<()>,
}

impl Desktop {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        runtime: Arc<Huggler>,
        executor: tokio::runtime::Handle,
        paths: StoragePaths,
        prefs: Preferences,
        load_error: Option<String>,
        agent_instructions: Arc<crate::agent_instructions::AgentInstructions>,
        jobs: crate::background::Session,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let state = paths.state_dir();
        let settings = cx.new(|cx| {
            Settings::new(
                prefs,
                &paths,
                runtime.clone(),
                load_error,
                executor.clone(),
                window,
                cx,
            )
        });
        let catalog_fallback = state.clone();
        #[cfg(target_os = "macos")]
        cx.on_app_quit(|view, cx| {
            for workspace in view.workspaces.values_mut() {
                workspace.terminal.release(cx);
            }
            std::future::ready(())
        })
        .detach();
        cx.observe(&settings, move |view, settings, cx| {
            let prefs = settings.read(cx).preferences();
            agent_instructions.set_prompt_suggestions(prefs.shows_prompt_suggestions());
            #[cfg(target_os = "macos")]
            view.agent_activity.update_preferences(prefs, &view.threads);
            view.load_sidebar_checkouts(cx);
            if view.current.is_none() {
                view.preload_models(cx);
            }
            cx.notify();
        })
        .detach();
        settings.update(cx, |settings, cx| settings.refresh_provider_setup(cx));
        let update_checker = settings.read(cx).update_checker.clone();
        cx.observe(&update_checker, |_, _, cx| cx.notify()).detach();
        if crate::app_updates::should_check_on_startup() {
            update_checker.update(cx, crate::app_updates::UpdateChecker::check);
        }
        cx.subscribe_in(
            &settings,
            window,
            move |view: &mut Self, _, event, window, cx| {
                match event {
                    SettingsEvent::DeleteProject(id) => view.delete_project(id, window, cx),
                    SettingsEvent::ProjectArchived(id) => {
                        view.hide_archived_project(id, window, cx)
                    }
                    SettingsEvent::NewProjectConversation(id) => {
                        view.new_conversation(false, window, cx);
                        view.choose_checkout(
                            projects::CheckoutSelection::Project(id.clone()),
                            window,
                            cx,
                        );
                    }
                    SettingsEvent::OpenProjectConversation(id) => {
                        if !view.project_is_archived(id, cx) && view.leave_settings(cx) {
                            let result = view.select(id.clone(), window, cx);
                            view.report(result, cx);
                        }
                    }
                    SettingsEvent::Back => {
                        if view.leave_settings(cx) {
                            view.focus_workspace(window, cx);
                        }
                    }
                    #[cfg(unix)]
                    SettingsEvent::OpenMachine(machine, connection) => {
                        view.open_machine(machine.clone(), connection.clone(), window, cx)
                    }
                    #[cfg(unix)]
                    SettingsEvent::ForgetMachine(machine) => {
                        let key = (machine.environment.clone(), machine.project.clone());
                        if view
                            .remote_projects
                            .get(&key)
                            .is_some_and(|project| project.read(cx).is_for(machine))
                            && let Some(removed) = view.remote_projects.remove(&key)
                            && view.remote_project.as_ref() == Some(&removed)
                        {
                            view.close_remote_machine(cx);
                        }
                    }
                    SettingsEvent::ProviderModels(id, refresh) => {
                        let (_, checkout) = view.model_source(cx);
                        let directory = if checkout.is_dir() {
                            checkout
                        } else {
                            catalog_fallback.clone()
                        };
                        let catalog = view.catalog_for((id.clone(), directory), *refresh, cx);
                        view.settings.update(cx, |settings, cx| {
                            settings.set_model_catalog(id, catalog, cx)
                        });
                    }
                }
                cx.notify();
            },
        )
        .detach();
        let (stash, stash_error) =
            thread_markers::ThreadMarkers::load(state.join("stashed-conversations"));
        let (side_chat_requests, side_chat_requests_error) =
            thread_markers::ThreadMarkers::load(state.join("side-chat-requests"));
        let mut view = Self {
            settings,
            update_checker,
            show_settings: false,
            show_skills: false,
            show_archive: false,
            archive: archive::Archive::default(),
            skills: None,
            backlog: Backlog::default(),
            #[cfg(unix)]
            remote_project: None,
            #[cfg(unix)]
            remote_projects: HashMap::new(),
            navigation: sidebar::Sidebar::new(288., cx),
            right_sidebar: sidebar::Sidebar::new(336., cx),
            workspace_tab: WorkspaceTab::Overview,
            overview: Default::default(),
            focus: cx.focus_handle(),
            workspaces: HashMap::new(),
            unsaved_worktree_history: HashSet::new(),
            runtime,
            executor,
            scratch_root: paths.scratch_dir(),
            selection_file: state.join("selected-thread"),
            threads: Vec::new(),
            sidebar_checkouts: HashMap::new(),
            project_launches: HashMap::new(),
            sidebar_saved_checkouts: Vec::new(),
            sidebar_checkout_lookup: None,
            stash,
            side_chat_requests,
            #[cfg(target_os = "macos")]
            agent_activity: agent_activity::AgentActivity::default(),
            expanded_sections: HashMap::new(),
            current: None,
            pull_request: None,
            pull_request_repositories: Vec::new(),
            pull_request_watch: None,
            merged_pr_watch: None,
            pull_request_action: HashSet::new(),
            checkout_unavailable: false,
            before: None,
            subscription: None,
            jobs,
            background_updates: None,
            side_chat_updates: None,
            command_log: None,
            expanded_activity: HashSet::new(),
            turn_clock: None,
            full_messages: HashMap::new(),
            file_preview: None,
            thread_updates: None,
            history_scroll: ScrollHandle::new(),
            checkout: cx.new(|cx| {
                InputState::new(window, cx)
                    .default_value(
                        std::env::current_dir()
                            .ok()
                            .filter(|root| root.join(".git").exists())
                            .map(|root| root.to_string_lossy().into_owned())
                            .unwrap_or_default(),
                    )
                    .placeholder("/path/to/project")
            }),
            picked_checkout: None,
            project_picker: None,
            checkout_browse: None,
            branch: cx
                .new(|cx| InputState::new(window, cx).placeholder("Generated from the title")),
            launch_workspace: LaunchWorkspace::default(),
            launching: None,
            pending_first_messages: HashSet::new(),
            name: cx.new(|cx| InputState::new(window, cx).placeholder("Name this conversation…")),
            launch_setup: false,
            starter_attachments: Attachments::default(),
            starter: cx.new(|cx| {
                InputState::new(window, cx)
                    .auto_grow(2, 7)
                    .placeholder("Describe a task or ask a question…")
            }),
            prompt: cx.new(|cx| InputState::new(window, cx).auto_grow(2, 5)),
            suggestions: suggestions::Suggestions::default(),
            launch_provider: None,
            launch_model: None,
            launch_model_options: ModelOptions::default(),
            model_picker: None,
            mcp_status: None,
            mcp_status_focus: cx.focus_handle(),
            model_catalogs: HashMap::new(),
            checkout_preload: None,
            error: None,
        };
        cx.subscribe(&view.checkout, |view, input, event, cx| {
            if matches!(event, InputEvent::Change) {
                if view.picked_checkout.is_some()
                    && view.launch_checkout(cx).as_os_str()
                        != std::ffi::OsStr::new(input.read(cx).value().as_str())
                {
                    view.picked_checkout = None;
                }
                if view.current.is_none() {
                    view.suggestions = Default::default();
                }
                view.launch_model = None;
                view.launch_model_options = ModelOptions::default();
                view.model_picker = None;
                view.mcp_status = None;
                view.launch_workspace = LaunchWorkspace::default();
                view.load_launch_branches(true, cx);
                let delay = cx
                    .background_executor()
                    .timer(std::time::Duration::from_millis(300));
                view.checkout_preload = Some(cx.spawn(async move |view, cx| {
                    delay.await;
                    let _ = view.update(cx, |view, cx| view.preload_models(cx));
                }));
                cx.notify();
            }
        })
        .detach();
        cx.subscribe(&view.name, |_, _, event, cx| {
            if matches!(event, InputEvent::Change) {
                cx.notify();
            }
        })
        .detach();
        Self::observe_composer(&view.starter, window, cx);
        cx.observe_window_activation(window, |view, window, cx| {
            if window.is_window_active() {
                view.watch_pull_request(cx);
            }
        })
        .detach();
        let restored = view.restore(window, cx);
        view.load_sidebar_checkouts(cx);
        view.watch_merged_prs(window, cx);
        #[cfg(target_os = "macos")]
        view.agent_activity
            .update_preferences(view.settings.read(cx).preferences(), &view.threads);
        if let Ok(mut revision) = restored {
            let runtime = view.runtime.clone();
            view.thread_updates = Some(cx.spawn_in(window, async move |view, cx| {
                loop {
                    let result = runtime.wait_for_conversation_list(revision).await;
                    let done = result.is_err();
                    if view
                        .update_in(cx, |view, _, cx| match result {
                            Ok(list) => {
                                revision = list.revision;
                                view.archive.list_revision = revision;
                                view.archive
                                    .optimistic_archives
                                    .retain(|_, confirmed| confirmed.is_none_or(|r| r > revision));
                                #[cfg(target_os = "macos")]
                                view.agent_activity
                                    .update_threads(&view.threads, &list.threads);
                                for thread in &list.threads {
                                    if thread.status.is_some() {
                                        view.pending_first_messages.remove(&thread.id);
                                    }
                                }
                                view.threads = list.threads;
                                view.load_archive_metadata(cx);
                                view.load_sidebar_checkouts(cx);
                                cx.notify();
                            }
                            Err(error) => view.report(Err(error), cx),
                        })
                        .is_err()
                        || done
                    {
                        break;
                    }
                }
            }));
        }
        view.report(restored.map(|_| ()), cx);
        for (error, title) in [
            (stash_error, "Could not load stashed conversations"),
            (
                side_chat_requests_error,
                "Could not load side chat requests",
            ),
        ] {
            if let Some(error) = error {
                view.report_error(format!("{title}. {error}"), cx);
            }
        }
        view
    }

    fn checkout_unavailable_for(&self, thread: &ThreadId) -> bool {
        !self.workspaces[thread].root.is_dir()
            || self
                .runtime
                .thread_checkout_is_archived(thread)
                .unwrap_or(false)
    }

    fn has_running_workspace_terminal(&self, thread: &ThreadId, cx: &App) -> bool {
        #[cfg(target_os = "macos")]
        {
            let mut running = self
                .workspaces
                .values()
                .filter(|workspace| workspace.terminal.has_running_terminal(cx))
                .peekable();
            if running.peek().is_none() {
                return false;
            }
            let Ok(root) = self.runtime.thread_checkout(thread) else {
                return false;
            };
            running.any(|workspace| workspace.root.starts_with(&root))
        }
        #[cfg(not(target_os = "macos"))]
        {
            let _ = (thread, cx);
            false
        }
    }

    fn dispatch_archive_action(
        &mut self,
        thread: ThreadId,
        action: Action,
        pr: Option<archive::PullRequestLink>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let automatic = matches!(
            &action,
            Action::ArchiveConversation {
                merged_tip: Some(_)
            }
        );
        let archiving = matches!(&action, Action::ArchiveConversation { .. });
        let Ok(root) = self.runtime.thread_checkout(&thread) else {
            self.report_error("Could not locate the conversation checkout.".into(), cx);
            return;
        };
        if archiving
            && self
                .workspaces
                .values()
                .any(|w| w.root == root && w.documents.has_edits())
        {
            if !automatic {
                self.report_error(
                    "Save or discard editor changes before archiving.".into(),
                    cx,
                );
            }
            return;
        }
        let jobs = self.jobs.path().to_owned();
        if !self.archive.pending.insert(thread.clone()) {
            return;
        }
        let optimistic = archiving && !automatic;
        if optimistic {
            self.archive
                .optimistic_archives
                .insert(thread.clone(), None);
            cx.notify();
        }
        if self.show_archive && !automatic {
            self.archive.error = None;
        }
        let state = self
            .selection_file
            .parent()
            .expect("state directory")
            .to_owned();
        let runtime = self.runtime.clone();
        let executor = self.executor.clone();
        let pr = pr.or_else(|| {
            if self
                .current
                .as_ref()
                .is_some_and(|current| current.id == thread)
                && let Some(crate::github::Status::Found { pr, .. }) = &self.pull_request
            {
                Some(archive::PullRequestLink::from(pr.as_ref()))
            } else {
                None
            }
        });
        #[cfg(target_os = "macos")]
        let terminal_was_running = archiving
            && self
                .workspaces
                .get(&thread)
                .is_some_and(|workspace| workspace.terminal.has_running_terminal(cx));
        let target = thread.clone();
        let task = self.executor.spawn(async move {
            let metadata = if archiving {
                archive::Metadata::capture(&state, &runtime, &target, pr, &executor).await
            } else {
                None
            };
            executor
                .spawn_blocking(move || {
                    if archiving
                        && crate::background::jobs(&jobs, &root)
                            .iter()
                            .any(|j| j.outcome.is_none())
                    {
                        return Err(if automatic {
                            huggler::Error::Busy
                        } else {
                            huggler::Error::Invalid(
                                "Stop running background processes before archiving.".into(),
                            )
                        });
                    }
                    let command = Command {
                        id: CommandId(Uuid::new_v4().to_string()),
                        thread_id: target.clone(),
                        action,
                    };
                    runtime.dispatch(command.clone())?;
                    Ok::<_, huggler::Error>((command, metadata, runtime, state, root))
                })
                .await
                .map_err(|error| huggler::Error::Worker(error.to_string()))?
        });
        let executor = self.executor.clone();
        cx.spawn_in(window, async move |view, cx| {
            let committed = task
                .await
                .unwrap_or_else(|error| Err(huggler::Error::Worker(error.to_string())));
            let result = match committed {
                Err(error) => Err(error),
                Ok((command, metadata, runtime, state, root)) => {
                    #[cfg(target_os = "macos")]
                    let retry_cleanup = archiving
                        && view
                            .update_in(cx, |view, _, cx| {
                                let Some(workspace) = view.workspaces.get_mut(&thread) else {
                                    return false;
                                };
                                let running = workspace.terminal.has_running_terminal(cx);
                                workspace.terminal.release(cx);
                                cx.notify();
                                running || terminal_was_running
                            })
                            .unwrap_or(false);
                    executor
                        .spawn_blocking(move || {
                            // A live terminal lease prevented checkout removal on the first
                            // dispatch. Replaying the receipt retries cleanup after closure.
                            #[cfg(target_os = "macos")]
                            if retry_cleanup && let Err(error) = runtime.dispatch(command.clone()) {
                                eprintln!("Could not retry archived checkout cleanup: {error}");
                            }
                            let target = command.thread_id;
                            let moves = if archiving
                                && runtime
                                    .thread_checkout_is_archived(&target)
                                    .unwrap_or(false)
                            {
                                archive_names::reclaim(&state, Some(&root)).unwrap_or_else(
                                    |error| {
                                        eprintln!("Could not release archived name: {error:#}");
                                        Vec::new()
                                    },
                                )
                            } else {
                                Vec::new()
                            };
                            let revision = if optimistic {
                                runtime.conversation_list().ok().map(|list| list.revision)
                            } else {
                                None
                            };
                            if let Some(metadata) = &metadata
                                && let Err(error) = metadata.save(&state, &target)
                            {
                                eprintln!("Could not save archive metadata: {error:#}");
                            }
                            (metadata, revision, moves)
                        })
                        .await
                        .map_err(|error| huggler::Error::Worker(error.to_string()))
                }
            };
            let _ = view.update_in(cx, |view, window, cx| {
                view.archive.pending.remove(&thread);
                if optimistic {
                    // Keep hiding the row until the sidebar has a post-dispatch snapshot.
                    // A failed dispatch immediately exposes the latest summary again.
                    let revision = result.as_ref().ok().and_then(|(_, revision, _)| *revision);
                    if let Some(revision) = revision.filter(|r| *r > view.archive.list_revision) {
                        view.archive
                            .optimistic_archives
                            .insert(thread.clone(), Some(revision));
                    } else {
                        view.archive.optimistic_archives.remove(&thread);
                    }
                }
                if let Ok((_, _, moves)) = &result
                    && !moves.is_empty()
                {
                    view.settings
                        .update(cx, |settings, _| settings.relocate_worktrees(moves));
                    view.sidebar_checkout_lookup = None;
                    view.sidebar_checkouts.retain(|_, item| {
                        !item
                            .as_ref()
                            .is_some_and(|item| moves.iter().any(|m| m.old == item.root))
                    });
                    view.load_sidebar_checkouts(cx);
                    let ids = view
                        .workspaces
                        .iter()
                        .filter(|(_, w)| moves.iter().any(|m| w.root == m.old))
                        .map(|(id, _)| id.clone())
                        .collect::<Vec<_>>();
                    for id in ids {
                        let result = view.ensure_workspace(&id, window, cx);
                        view.report(result, cx);
                    }
                    view.watch_background_agents(cx);
                    view.watch_pull_request(cx);
                }
                if !archiving
                    && result.is_ok()
                    && let Some(workspace) = view.workspaces.get(&thread)
                {
                    workspace.refresh_after_checkout_update(view.workspace_tab, cx);
                    view.resolve_main_worktree(thread.clone(), cx);
                    if view
                        .current
                        .as_ref()
                        .is_some_and(|current| current.id == thread)
                    {
                        view.watch_pull_request(cx);
                    }
                }
                if let Ok((Some(metadata), _, _)) = &result {
                    view.archive.metadata.insert(thread, Some(metadata.clone()));
                }
                let result = result.map(|_| ());
                if let Some(current) = &view.current {
                    view.checkout_unavailable = view.checkout_unavailable_for(&current.id);
                }
                if !automatic || !matches!(result, Err(huggler::Error::Busy)) {
                    if view.show_archive
                        && !automatic
                        && let Err(error) = &result
                    {
                        let action = if archiving { "archive" } else { "reopen" };
                        view.archive.error =
                            Some(format!("Could not {action} conversation. {error}"));
                    }
                    view.report(result, cx);
                }
            });
        })
        .detach();
    }

    fn report(&mut self, result: huggler::Result<()>, cx: &mut Context<Self>) {
        if let Err(error) = result {
            self.report_error(error.to_string(), cx);
        }
        cx.notify();
    }

    fn report_error(&mut self, message: String, cx: &mut Context<Self>) {
        let thread = self.current.as_ref().map(|thread| thread.id.clone());
        self.record_error(thread.as_ref(), message, None, cx);
    }

    fn record_error(
        &mut self,
        thread: Option<&ThreadId>,
        message: String,
        unsent_message: Option<String>,
        cx: &mut Context<Self>,
    ) {
        if let Some(workspace) = thread.and_then(|id| self.workspaces.get_mut(id)) {
            let after = self
                .current
                .as_ref()
                .filter(|current| Some(&current.id) == thread && self.before.is_none())
                .and_then(|current| current.history.messages.last())
                .map(|item| item.message.id.clone());
            workspace.errors.push(ConversationError {
                after,
                message,
                unsent_message,
            });
            if self.current.as_ref().map(|thread| &thread.id) == thread
                && self.before.is_none()
                && history_at_bottom(&self.history_scroll)
            {
                self.history_scroll.scroll_to_bottom();
            }
        } else if thread.is_none() {
            self.error = Some(message);
        }
        cx.notify();
    }

    fn restore(&mut self, window: &mut Window, cx: &mut Context<Self>) -> huggler::Result<i64> {
        let list = self.runtime.conversation_list()?;
        self.archive.list_revision = list.revision;
        self.threads = list.threads;
        let migration_error = self.migrate_project_membership(cx).err();
        let saved = fs::read_to_string(&self.selection_file).ok();
        let mut threads = self
            .threads
            .iter()
            .filter(|t| !side_chat::is_side_chat(&t.id) && !self.project_is_archived(&t.id, cx));
        let selected = threads
            .clone()
            .find(|t| Some(&t.id.0) == saved.as_ref())
            .or_else(|| threads.find(|t| !self.stash.contains(&t.id)));
        if let Some(thread) = selected {
            self.select(thread.id.clone(), window, cx)?;
        } else {
            self.starter.focus_handle(cx).focus(window);
            self.load_launch_branches(false, cx);
            self.preload_models(cx);
        }
        if let Some(error) = migration_error {
            self.report_error(format!("Could not migrate saved projects. {error:#}"), cx);
        }
        Ok(list.revision)
    }

    #[cfg(unix)]
    fn open_machine(
        &mut self,
        machine: crate::machines::SavedMachine,
        connection: Option<std::sync::Arc<huggler::machine::Connection>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.show_settings = false;
        self.show_archive = false;
        self.show_skills = false;
        self.backlog.open = false;
        self.error = None;
        let key = (machine.environment.clone(), machine.project.clone());
        if self.remote_project.as_ref() != self.remote_projects.get(&key) {
            self.pause_remote_machine(cx);
        }
        let view = self.remote_projects.entry(key).or_insert_with(|| {
            cx.new(|cx| {
                crate::machines::RemoteProject::new(
                    machine.clone(),
                    self.executor.clone(),
                    window,
                    cx,
                )
            })
        });
        view.update(cx, |view, cx| view.open(machine, connection, window, cx));
        self.remote_project = Some(view.clone());
        self.focus.focus(window);
        cx.notify();
    }

    fn pause_remote_machine(&self, _cx: &mut Context<Self>) {
        #[cfg(unix)]
        if let Some(project) = &self.remote_project {
            project.update(_cx, |view, cx| view.pause_railway(cx));
        }
    }

    fn close_remote_machine(&mut self, cx: &mut Context<Self>) {
        self.pause_remote_machine(cx);
        #[cfg(unix)]
        {
            self.remote_project = None;
        }
    }

    fn showing_settings_or_skills(&self) -> bool {
        self.show_settings || self.show_skills
    }

    fn local_workspace_visible(&self) -> bool {
        !self.showing_settings_or_skills()
            && !self.show_archive
            && !self.backlog.open
            && !self.remote_open()
    }

    fn remote_open(&self) -> bool {
        #[cfg(unix)]
        return self.remote_project.is_some();
        #[cfg(not(unix))]
        false
    }

    fn evict_current_workspace_media(&mut self, cx: &mut App) {
        if let Some(current) = &self.current
            && let Some(workspace) = self.workspaces.get_mut(&current.id)
        {
            workspace.documents.evict_media_previews(cx);
        }
    }

    fn select(
        &mut self,
        id: ThreadId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> huggler::Result<()> {
        self.launching = None;
        self.project_picker = None;
        self.checkout_browse = None;
        self.ensure_workspace(&id, window, cx)?;
        self.show_archive = false;
        self.show_skills = false;
        self.backlog.open = false;
        self.close_remote_machine(cx);
        self.mcp_status = None;
        self.workspaces[&id].refresh_after_checkout_update(self.workspace_tab, cx);
        self.workspaces
            .get_mut(&id)
            .expect("selected workspace")
            .documents
            .show_chat();
        if self.current.as_ref().is_some_and(|thread| thread.id == id) {
            self.focus_workspace(window, cx);
            self.checkout_unavailable = self.checkout_unavailable_for(&id);
            self.watch_pull_request(cx);
            return Ok(());
        }
        let snapshot = self.workspaces.get_mut(&id).unwrap().queue.read_detail(
            &self.runtime,
            &id,
            None,
            cx,
        )?;
        self.evict_current_workspace_media(cx);
        let mut cursor = snapshot.history.sequence;
        self.file_preview = None;
        self.command_log = None;
        self.expanded_activity.clear();
        self.full_messages.clear();
        self.checkout_unavailable = self.checkout_unavailable_for(&id);
        self.prompt = self.workspaces[&id].draft.clone();
        self.suggestions = Default::default();
        self.model_picker = None;
        self.launch_workspace.close_picker();
        self.current = Some(snapshot);
        self.watch_background_agents(cx);
        self.side_chat_updates = None;
        self.restore_side_chats(&id, window, cx);
        self.refresh_traces(None);
        self.pull_request = None;
        self.watch_pull_request(cx);
        self.preload_models(cx);
        self.before = None;
        self.focus_workspace(window, cx);
        self.history_scroll.scroll_to_bottom();
        let runtime = self.runtime.clone();
        let selected = id.clone();
        self.subscription = Some(cx.spawn(async move |view, cx| {
            loop {
                let change = runtime.wait_for_change(&selected, cursor).await;
                match view.update(cx, |view, cx| -> Option<i64> {
                    if view.current.as_ref()?.id != selected {
                        return None;
                    }
                    let old = view.current.as_ref()?;
                    let foreground = old.foreground_run.as_ref().map(|r| r.id.clone());
                    let latest = old.latest_run.as_ref().map(|r| (r.id.clone(), r.status));
                    let result = change.and_then(|_| view.refresh(cx));
                    if let Err(error) = result {
                        view.report(Err(error), cx);
                        return None;
                    }
                    cx.notify();
                    let thread = view.current.as_ref()?;
                    let finished = foreground.is_some()
                        && foreground.as_ref() != thread.foreground_run.as_ref().map(|r| &r.id);
                    let latest_finished = thread.latest_run.as_ref().is_some_and(|r| {
                        r.status.terminal()
                            && latest
                                .as_ref()
                                .is_none_or(|(id, status)| id != &r.id || *status != r.status)
                    });
                    let sequence = thread.history.sequence;
                    if finished || latest_finished {
                        view.workspaces[&selected]
                            .refresh_after_checkout_update(view.workspace_tab, cx);
                        view.watch_pull_request(cx);
                    }
                    Some(sequence)
                }) {
                    Ok(Some(next)) => cursor = next,
                    _ => break,
                }
            }
        }));
        fs::write(&self.selection_file, id.0)?;
        Ok(())
    }

    fn has_worktree_history(&self, id: &ThreadId) -> bool {
        self.workspaces[id].worktree_initialized || self.unsaved_worktree_history.contains(id)
    }

    fn ensure_workspace(
        &mut self,
        id: &ThreadId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> huggler::Result<()> {
        let root = self.runtime.thread_checkout(id)?;
        if self
            .workspaces
            .get(id)
            .is_none_or(|workspace| workspace.root != root)
        {
            let state = self.selection_file.parent().expect("state directory");
            let repositories = launch_workspace::worktree_repositories(state, id, &root);
            let runtime = self.runtime.clone();
            let thread = id.clone();
            let checkout = root.clone();
            let state = state.to_owned();
            let registration = cx.background_spawn(async move {
                launch_workspace::bind_workspace_repositories(&runtime, &thread, &state, &checkout);
            });
            let thread = id.clone();
            cx.spawn(async move |view, cx| {
                registration.await;
                let _ = view.update(cx, |view, cx| {
                    if let Some(workspace) = view.workspaces.get_mut(&thread) {
                        workspace.agent_repositories_pending = false;
                        cx.notify();
                    }
                });
            })
            .detach();
            let worktree_initialized = repositories.is_some();
            let approvals_file = self.selection_file.with_file_name("file-approvals.json");
            let changes = cx.new(|cx| {
                Changes::new(
                    root.clone(),
                    repositories.unwrap_or_default(),
                    approvals_file,
                    id.0.clone(),
                    cx,
                )
            });
            let files = cx.new(|_| FileTree::new(root.clone()));
            let thread = id.clone();
            cx.subscribe_in(&files, window, move |view, _, action, window, cx| {
                if !view
                    .current
                    .as_ref()
                    .is_some_and(|current| current.id == thread)
                {
                    return;
                }
                match action {
                    FileAction::Open { path, keep_open } => {
                        view.open_sidebar_document(
                            Document::File(path.clone()),
                            *keep_open,
                            window,
                            cx,
                        );
                    }
                    FileAction::AttachFile(path) => {
                        view.return_to_chat(window, cx);
                        view.attach_workspace_file(&thread, path.clone(), window, cx);
                    }
                    FileAction::AttachReference(path) => {
                        view.return_to_chat(window, cx);
                        view.insert_file_reference(path, window, cx);
                    }
                    FileAction::OpenIn(destination, path) => {
                        let destination = *destination;
                        let path = path.clone();
                        view.run_project_action(cx, move |root| {
                            destination.open_file(&root, &path)
                        });
                    }
                }
            })
            .detach();
            let thread = id.clone();
            cx.observe(&changes, move |view, _, cx| {
                if view
                    .current
                    .as_ref()
                    .is_some_and(|current| current.id == thread)
                {
                    cx.notify();
                }
            })
            .detach();
            let thread = id.clone();
            cx.subscribe_in(
                &changes,
                window,
                move |view, _, action: &OpenDiff, window, cx| {
                    if view
                        .current
                        .as_ref()
                        .is_some_and(|current| current.id == thread)
                    {
                        view.open_sidebar_document(
                            Document::Diff(action.row.clone()),
                            action.keep_open,
                            window,
                            cx,
                        );
                    }
                },
            )
            .detach();
            let thread = id.clone();
            cx.subscribe_in(
                &changes,
                window,
                move |view, _, result: &RevertFinished, window, cx| {
                    view.refresh_reverted_documents(&thread, result, window, cx);
                },
            )
            .detach();
            if let Some(workspace) = self.workspaces.get_mut(id) {
                workspace.documents.evict_media_previews(cx);
                workspace.documents = DocumentTabs::default();
                workspace.root = root;
                workspace.changes = changes;
                workspace.files = files;
                workspace.agent_repositories_pending = true;
                workspace.main_worktree = None;
                self.resolve_main_worktree(id.clone(), cx);
                return Ok(());
            }
            let draft = cx.new(|cx| {
                InputState::new(window, cx)
                    .auto_grow(2, 5)
                    .placeholder("Describe a task or ask a question")
            });
            Self::observe_composer(&draft, window, cx);
            self.workspaces.insert(
                id.clone(),
                Workspace {
                    root,
                    agent_repositories_pending: true,
                    project_access: Default::default(),
                    main_worktree: None,
                    worktree_initialized,
                    files,
                    changes,
                    documents: DocumentTabs::default(),
                    traces: traces::Traces::default(),
                    bottom_panel: bottom_panel::BottomPanel::new(cx),
                    draft,
                    queue: queue::MessageQueue::default(),
                    side_chats: Default::default(),
                    attachments: Attachments::default(),
                    errors: Vec::new(),
                    questions: HashMap::new(),
                    #[cfg(target_os = "macos")]
                    terminal: terminal_pane::TerminalPane::default(),
                },
            );
            self.resolve_main_worktree(id.clone(), cx);
        }
        Ok(())
    }

    fn refresh(&mut self, cx: &mut Context<Self>) -> huggler::Result<()> {
        if let Some(old) = &self.current {
            let queue = &mut self.workspaces.get_mut(&old.id).unwrap().queue;
            let thread = match queue.read_detail(&self.runtime, &old.id, self.before.as_ref(), cx) {
                Err(huggler::Error::HistoryChanged) => {
                    self.before = None;
                    queue.read_detail(&self.runtime, &old.id, None, cx)?
                }
                result => result?,
            };
            if self.before.is_none()
                && history_at_bottom(&self.history_scroll)
                && (thread.history.messages.last().map(|m| &m.message.id)
                    != old.history.messages.last().map(|m| &m.message.id)
                    || thread.streaming_text != old.streaming_text
                    || thread.activity != old.activity
                    || thread
                        .latest_run
                        .as_ref()
                        .and_then(|run| run.error.as_ref())
                        != old.latest_run.as_ref().and_then(|run| run.error.as_ref()))
            {
                self.history_scroll.scroll_to_bottom();
            }
            if self.command_log.as_ref().is_some_and(|log| {
                !thread
                    .activity
                    .iter()
                    .any(|activity| activity.run_id == log.run)
            }) {
                self.command_log = None;
            }
            self.expanded_activity.retain(|(run, group)| {
                thread.activity.iter().any(|activity| {
                    &activity.run_id == run
                        && (group.is_some() || activity.status.producing_output())
                })
            });
            self.full_messages.retain(|id, _| {
                thread
                    .history
                    .messages
                    .iter()
                    .any(|item| &item.message.id == id)
            });
            self.checkout_unavailable = self.checkout_unavailable_for(&thread.id);
            let previous_sequence = old.history.sequence;
            self.current = Some(thread);
            self.refresh_traces(Some(previous_sequence));
        }
        Ok(())
    }

    fn choose_checkout(
        &mut self,
        selection: projects::CheckoutSelection,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let path = match &selection {
            projects::CheckoutSelection::Checkout(path) => path.clone(),
            projects::CheckoutSelection::Project(id) => self
                .settings
                .read(cx)
                .project(id)
                .and_then(|project| project.repositories.first())
                .cloned()
                .unwrap_or_default(),
        };
        let changed = self.picked_checkout.as_ref() != Some(&selection);
        self.picked_checkout = Some(selection);
        if self.checkout.read(cx).value().as_str() != path.to_string_lossy().as_ref() {
            self.checkout.update(cx, |input, cx| {
                input.set_value(path.to_string_lossy().into_owned(), window, cx)
            });
        } else if changed {
            // Changing between a project and its primary checkout can leave
            // the text unchanged, so the input won't reset the branch controls.
            self.launch_workspace = LaunchWorkspace::default();
            self.load_launch_branches(false, cx);
            self.suggestions = Default::default();
        }
        if changed {
            self.branch
                .update(cx, |input, cx| input.set_value("", window, cx));
        }
        self.project_picker = None;
        self.error = None;
        self.focus_workspace(window, cx);
        cx.notify();
    }

    fn leave_settings(&mut self, cx: &mut Context<Self>) -> bool {
        if self.show_settings && !self.settings.update(cx, |settings, cx| settings.leave(cx)) {
            return false;
        }
        self.show_settings = false;
        true
    }

    fn dismiss_workspace_popovers(&mut self) {
        self.suggestions = Default::default();
        self.model_picker = None;
        self.mcp_status = None;
        self.project_picker = None;
        self.checkout_browse = None;
        self.launch_workspace.close_picker();
    }

    fn open_settings(
        &mut self,
        target: SettingsTarget<'_>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.dismiss_workspace_popovers();
        self.show_archive = false;
        self.show_skills = false;
        self.pause_remote_machine(cx);
        self.show_settings = true;
        self.settings
            .update(cx, |settings, cx| settings.opened(target, window, cx));
        self.settings.read(cx).focus.focus(window);
        cx.notify();
    }

    pub(crate) fn check_for_updates(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.open_settings(SettingsTarget::AppUpdates, window, cx);
    }

    fn focus_workspace(&self, window: &mut Window, cx: &App) {
        if self.show_settings {
            self.settings.read(cx).focus.focus(window);
            return;
        }
        if self.show_skills {
            if let Some(skills) = &self.skills {
                skills.read(cx).focus(window, cx);
            }
            return;
        }
        if self.show_archive || self.backlog.open || self.remote_open() {
            self.focus.focus(window);
            return;
        }
        match &self.current {
            None if self.launch_setup && self.launching.is_none() => {
                self.name.focus_handle(cx).focus(window)
            }
            None if self.launching.is_none() => self.starter.focus_handle(cx).focus(window),
            Some(thread) => {
                let documents = &self.workspaces[&thread.id].documents;
                let focus = match documents.active() {
                    Some(_) => documents
                        .active_editor_focus(cx)
                        .unwrap_or_else(|| self.focus.clone()),
                    None => self.prompt.focus_handle(cx),
                };
                focus.focus(window);
            }
            _ => self.focus.focus(window),
        }
    }

    pub(super) fn focus_message(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.showing_settings_or_skills()
            || self.show_archive
            || self.backlog.open
            || self.launching.is_some()
        {
            return;
        }
        #[cfg(unix)]
        if let Some(project) = &self.remote_project {
            project.read(cx).focus_message(window, cx);
            return;
        }
        let input = match &self.current {
            Some(_) => {
                self.return_to_chat(window, cx);
                self.close_workspace_overlay(window);
                &self.prompt
            }
            None if !self.launch_setup => &self.starter,
            None => return,
        };
        self.model_picker = None;
        self.mcp_status = None;
        self.project_picker = None;
        self.launch_workspace.close_picker();
        input.focus_handle(cx).focus(window);
        cx.notify();
    }

    fn new_conversation(&mut self, setup: bool, window: &mut Window, cx: &mut Context<Self>) {
        if !self.leave_settings(cx) {
            return;
        }
        self.show_archive = false;
        self.show_skills = false;
        self.backlog.open = false;
        self.error = None;
        self.dismiss_workspace_popovers();
        self.launch_setup = setup;
        self.close_remote_machine(cx);
        if self.current.is_none() {
            self.focus_workspace(window, cx);
            cx.notify();
            return;
        }
        self.subscription = None;
        self.background_updates = None;
        self.side_chat_updates = None;
        self.command_log = None;
        self.evict_current_workspace_media(cx);
        self.current = None;
        self.pull_request_watch = None;
        self.pull_request = None;
        self.launch_workspace = LaunchWorkspace::default();
        self.launch_provider = None;
        self.launch_model = None;
        self.launch_model_options = ModelOptions::default();
        self.load_launch_branches(false, cx);
        self.preload_models(cx);
        self.error = None;
        self.name
            .update(cx, |input, cx| input.set_value("", window, cx));
        self.branch
            .update(cx, |input, cx| input.set_value("", window, cx));
        self.focus_workspace(window, cx);
        cx.notify();
    }

    fn launch_draft(&self, cx: &App) -> LaunchDraft {
        let message = self.starter.read(cx).value().to_string();
        let name = self.name.read(cx).value();
        let name = name.trim();
        let derive_title = name.is_empty();
        let name = if derive_title {
            self.starter_attachments.title(&message)
        } else {
            name.to_owned()
        };
        let checkout = self.launch_checkout(cx);
        let repositories = self
            .launch_project(cx)
            .filter(|project| project.repositories.len() > 1)
            .map(|project| project.checkouts().cloned().collect::<Vec<_>>())
            .unwrap_or_default();
        let workspace_mode = if !repositories.is_empty() {
            WorkspaceMode::Worktree
        } else if checkout.as_os_str().is_empty() {
            WorkspaceMode::Current
        } else {
            self.launch_workspace.requested_mode()
        };
        let (model, options) = self.launch_model_selection(cx);
        LaunchDraft {
            name,
            derive_title,
            message,
            project_name: self.launch_project_name(cx),
            project_id: self.launch_project(cx).map(|project| project.id.clone()),
            checkout,
            checkout_root: None,
            repositories,
            workspace_mode,
            selected_branch: self
                .launch_workspace
                .selected_branch(workspace_mode)
                .cloned(),
            branch: self.branch.read(cx).value().trim().to_owned(),
            model: model.map(str::to_owned),
            model_options: options.clone(),
            instance: self.launch_provider(cx),
        }
    }

    fn launch(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.launching.is_some()
            || self.checkout_browse.is_some()
            || self.starter_attachments.loading
            || (self.name.read(cx).value().trim().is_empty()
                && self.starter.read(cx).value().trim().is_empty()
                && self
                    .starter_attachments
                    .is_empty(&self.starter.read(cx).value()))
        {
            return;
        }
        let draft = self.launch_draft(cx);
        let attachments = self.starter_attachments.take();
        self.starter
            .update(cx, |input, cx| input.set_value("", window, cx));
        self.start_launch(draft, attachments, None, window, cx);
    }

    fn start_launch(
        &mut self,
        draft: LaunchDraft,
        attachments: Attachments,
        saved_draft: Option<Uuid>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let LaunchDraft {
            name,
            derive_title,
            project_name,
            project_id,
            message,
            checkout,
            checkout_root,
            repositories,
            workspace_mode,
            selected_branch,
            branch,
            model,
            model_options,
            instance,
        } = draft;
        let saved_roots: HashSet<_> = self
            .settings
            .read(cx)
            .saved_projects()
            .iter()
            .flat_map(|project| project.checkouts().cloned())
            .collect();
        let scratch_root = self.scratch_root.clone();
        let state = self
            .selection_file
            .parent()
            .expect("state directory")
            .to_owned();
        let scratch = checkout.as_os_str().is_empty();
        let runtime = self.runtime.clone();
        let id = ThreadId(saved_draft.unwrap_or_else(Uuid::new_v4).to_string());
        if let Some(project) = &project_id
            && let Err(error) = self.settings.update(cx, |settings, cx| {
                settings.assign_thread_project(&id, project, cx)
            })
        {
            if let Some(draft) = saved_draft {
                self.backlog
                    .errors
                    .insert(draft, DraftError::Delivery(error.to_string()));
            } else {
                self.starter_attachments = attachments;
                self.starter
                    .update(cx, |input, cx| input.set_value(message, window, cx));
                self.report_error(error.to_string(), cx);
            }
            cx.notify();
            return;
        }
        if let Some(project) = &project_id {
            self.project_launches.insert(id.clone(), project.clone());
        }
        if let Some(draft) = saved_draft {
            self.backlog.sending = Some(draft);
        }
        self.launching = Some(LaunchProgress {
            thread: id.clone(),
            title: name.clone(),
            stage: (saved_draft.is_none() && workspace_mode == WorkspaceMode::Worktree)
                .then_some(WorktreeStage::ResolveBase),
        });
        self.project_picker = None;
        self.launch_workspace.close_picker();
        self.suggestions = Default::default();
        self.focus.focus(window);
        self.error = None;
        cx.notify();
        let thread = id.clone();
        let first_message = (!message.trim().is_empty() || !attachments.is_empty(&message))
            .then(|| attachments.action(&message));
        if first_message.is_some() {
            self.pending_first_messages.insert(id.clone());
        }
        let launch_name = name.clone();
        let (report_stage, mut stages) = tokio::sync::mpsc::unbounded_channel();
        let title_provider = (derive_title
            && self
                .settings
                .read(cx)
                .preferences()
                .generates_conversation_titles())
        .then(|| {
            runtime
                .provider_instances()
                .find(|provider| provider.id == instance && provider.driver == Provider::Codex)
                .cloned()
        })
        .flatten();
        let executor = self.executor.clone();
        let launch = cx.background_spawn(async move {
            let generate_title = title_provider.is_some();
            let send = |checkout: Option<&Path>, generate_title: bool| -> huggler::Result<()> {
                if let Some(checkout) = checkout {
                    launch_workspace::bind_workspace_repositories(
                        &runtime, &thread, &state, checkout,
                    );
                }
                let Some(action) = first_message else {
                    return Ok(());
                };
                let title_checkout = checkout.filter(|_| generate_title);
                let title_job = title_provider.zip(title_checkout).and_then(|(provider, checkout)| {
                    let expected = runtime.thread_title(&thread).ok()?;
                    if expected.as_str() != name {
                        return None;
                    }
                    let context = launch_workspace::title_context(&action)?;
                    Some((provider, checkout.to_owned(), expected, context))
                });
                runtime.dispatch(Command {
                    id: CommandId(saved_draft.map_or_else(
                        || Uuid::new_v4().to_string(),
                        |id| format!("backlog-send-{id}"),
                    )),
                    thread_id: thread.clone(),
                    action,
                })?;
                if let Some((provider, checkout, expected, context)) = title_job {
                    let runtime = runtime.clone();
                    executor.spawn(async move {
                        launch_workspace::generate_title(
                            &runtime, provider, checkout, expected, context, project_name,
                        )
                        .await;
                    });
                }
                Ok(())
            };
            // Launch and enqueue commit separately. A retry uses the existing
            // conversation and the same enqueue ID, even after an app restart.
            if saved_draft.is_some() && backlog::has_draft_conversation(&runtime, &thread)? {
                // A previously accepted enqueue can replay its receipt. Only
                // generate here if the first enqueue never created a run.
                let root = runtime.thread_checkout(&thread).ok();
                let generate_title = generate_title
                    && runtime
                        .detail(&thread, None, "", 1)
                        .is_ok_and(|detail| detail.latest_run.is_none());
                return Ok((send(root.as_deref(), generate_title), None, None));
            }
            if saved_draft.is_some() && workspace_mode == WorkspaceMode::Worktree {
                let _ = report_stage.send(Some(WorktreeStage::ResolveBase));
            }
            let open = |project: &huggler::Project| {
                runtime.dispatch(Command {
                    id: CommandId(Uuid::new_v4().to_string()),
                    thread_id: thread.clone(),
                    action: Action::LaunchModelSelection {
                        project: project.id.clone(),
                        instance,
                        name: name.clone(),
                        model,
                        options: model_options,
                    },
                })
            };
            if let Some(primary) = repositories.first() {
                fs::create_dir_all(&scratch_root)?;
                let workspace = launch_workspace::ProjectWorktrees::prepare(
                    &runtime,
                    &scratch_root,
                    &thread,
                    &repositories,
                    |stage| {
                        let _ = report_stage.send(Some(stage));
                    },
                )?;
                let setup_record = match workspace.record(&state, &thread) {
                    Ok(path) => path,
                    Err(error) => return Err(workspace.cleanup(error)),
                };
                if let Err(error) = open(&workspace.project) {
                    let _ = fs::remove_file(setup_record);
                    return Err(workspace.cleanup(error.into()));
                }
                return Ok((
                    send(Some(&workspace.project.root), generate_title),
                    Some((workspace.project.root, primary.clone())),
                    None,
                ));
            }
            let source = if scratch {
                fs::create_dir_all(&scratch_root)?;
                let mut path = scratch_root.join(&thread.0);
                if saved_draft.is_some() && path.try_exists()? {
                    path = scratch_root.join(format!("{thread}-{}", Uuid::new_v4()));
                }
                runtime.create_scratch(&path)?
            } else {
                if saved_draft.is_some() && !checkout.try_exists()? {
                    anyhow::bail!("The saved checkout is missing. Restore it and retry.");
                }
                let project = runtime.open_project(&checkout)?;
                if let Some(root) = &checkout_root {
                    anyhow::ensure!(
                        project.root == *root,
                        "The saved checkout now points to a different Git repository. Restore the original checkout and retry."
                    );
                }
                anyhow::ensure!(
                    !saved_roots.contains(&checkout) || project.root == checkout,
                    "The saved project checkout has moved. Choose a Git checkout for this conversation."
                );
                project
            };
            let source_root = source.root.clone();
            let (project, allocated) = launch_workspace::prepare(
                &runtime,
                source,
                workspace_mode,
                selected_branch,
                &branch,
                &name,
                |stage| {
                    let _ = report_stage.send(stage);
                },
            )?;
            let setup_record = allocated.then(|| {
                let _ = report_stage.send(Some(WorktreeStage::OpenConversation));
                launch_workspace::record_worktree(&state, &thread, &project.root)
            });
            if let Err(error) = open(&project) {
                let error = error.into();
                return Err(if allocated {
                    if let Some(Ok(path)) = setup_record {
                        let _ = fs::remove_file(path);
                    }
                    launch_workspace::release_after_failure(&runtime, &project, error)
                } else {
                    error
                });
            }
            let sent = send(Some(&project.root), generate_title);
            // A saved linked checkout can define its own actions. Git only reports
            // the repository's main checkout from the newly allocated worktree.
            let worktree_project = (allocated
                && saved_roots.contains(&source_root)
                && git::main_worktree(&project.root).is_ok_and(|main| main != source_root))
            .then_some((project.root, source_root));
            let history_error = setup_record.and_then(Result::err);
            anyhow::Ok((sent, worktree_project, history_error))
        });
        cx.spawn_in(window, async move |view, cx| {
            while let Some(stage) = stages.recv().await {
                let _ = view.update_in(cx, |v, _, cx| {
                    if let Some(progress) = v.launching.as_mut().filter(|p| p.thread == id) {
                        progress.stage = stage;
                        cx.notify();
                    }
                });
            }
            let result = launch.await;
            let _ = view.update_in(cx, |v, w, cx| {
                v.project_launches.remove(&id);
                let still_open = v.launching.as_ref().is_some_and(|p| p.thread == id);
                if still_open {
                    v.launching = None;
                }
                if saved_draft.is_some() {
                    v.backlog.sending = None;
                }
                match result {
                    Ok((sent, worktree_project, history_error)) => {
                        if sent.is_err() {
                            v.pending_first_messages.remove(&id);
                        }
                        if history_error.is_some() {
                            v.unsaved_worktree_history.insert(id.clone());
                        }
                        let saved = worktree_project.map(|(worktree, root)| {
                            v.settings.update(cx, |settings, cx| {
                                settings.save_worktree_project(worktree, root, cx)
                            })
                        });
                        let cleanup = saved_draft
                            .filter(|_| sent.is_ok())
                            .map(|draft| v.remove_saved_draft(draft));
                        let failed_draft = saved_draft.filter(|_| sent.is_err());
                        let result = (|| {
                            if sent.is_err() && saved_draft.is_none() {
                                v.ensure_workspace(&id, w, cx)?;
                                v.workspaces.get_mut(&id).unwrap().attachments = attachments;
                                v.workspaces[&id]
                                    .draft
                                    .update(cx, |input, cx| input.set_value(message, w, cx));
                            }
                            if still_open
                                && !v.project_is_archived(&id, cx)
                                && !v.showing_settings_or_skills()
                                && !v.show_archive
                                && (v.backlog.open == saved_draft.is_some())
                                && (saved_draft.is_none() || sent.is_ok())
                            {
                                v.select(id.clone(), w, cx)?;
                            }
                            sent
                        })();
                        let target = v.workspaces.contains_key(&id).then_some(&id);
                        if let (Some(draft), Err(error)) = (failed_draft, &result) {
                            v.backlog.errors.insert(
                                draft,
                                DraftError::Delivery(format!("Could not send draft. {error}")),
                            );
                        } else if let Err(error) = result {
                            v.record_error(target, error.to_string(), None, cx);
                        }
                        if let Some(Err(error)) = cleanup {
                            v.record_error(
                                target,
                                format!(
                                    "Message sent. Could not remove its Backlog draft. {error}"
                                ),
                                None,
                                cx,
                            );
                        }
                        if let Some(Err(error)) = saved {
                            v.record_error(target, format!("{error:#}"), None, cx);
                        }
                        if let Some(error) = history_error {
                            v.record_error(
                                target,
                                format!("Could not save worktree setup history. {error:#}"),
                                None,
                                cx,
                            );
                        }
                    }
                    Err(error) => {
                        v.pending_first_messages.remove(&id);
                        if saved_draft.is_none()
                            && v.starter.read(cx).value().is_empty()
                            && v.starter_attachments.is_empty("")
                        {
                            v.starter_attachments = attachments;
                            v.starter
                                .update(cx, |input, cx| input.set_value(message, w, cx));
                        }
                        let mut error = format!("Could not open {launch_name}. {error:#}");
                        if saved_draft.is_none()
                            && project_id.is_some()
                            && let Err(cleanup) = v
                                .settings
                                .update(cx, |settings, cx| settings.clear_thread_project(&id, cx))
                        {
                            error.push_str(&format!(
                                " Could not clear project membership. {cleanup}"
                            ));
                        }
                        if let Some(draft) = saved_draft {
                            v.backlog.errors.insert(draft, DraftError::Delivery(error));
                        } else {
                            v.error = Some(error);
                        }
                        if still_open {
                            v.focus_workspace(w, cx);
                        }
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn send(&mut self, window: &mut Window, cx: &mut Context<Self>) -> huggler::Result<()> {
        let Some(thread) = &self.current else {
            return Ok(());
        };
        let text = self.prompt.read(cx).value().to_string();
        let workspace = &self.workspaces[&thread.id];
        let attachments = &workspace.attachments;
        if workspace.agent_repositories_pending || attachments.loading {
            return Ok(());
        }
        if text.trim().is_empty() && attachments.is_empty(&text) {
            return Ok(());
        }
        if let Some(prompt) = side_chat::command_prompt(&text) {
            if attachments.is_empty(&text) {
                self.open_side_chat(prompt, window, cx);
            } else if let Some(references) = attachments.side_chat_references(&text) {
                let parent = thread.id.clone();
                self.new_side_chat(&parent, window, cx);
                self.prompt
                    .update(cx, |input, cx| input.set_value(references, window, cx));
            } else {
                return Err(huggler::Error::Invalid(
                    "Side chat accepts text only. Send /side on its own to keep the attachments in the main chat.".into(),
                ));
            }
            return Ok(());
        }
        let compact = text.trim() == "/compact";
        if compact && !attachments.is_empty(&text) {
            return Err(huggler::Error::Invalid(
                "Remove the draft attachments before running /compact.".into(),
            ));
        }
        if thread.foreground_run.is_none() && thread.queued_count == 0 {
            let archived = self.runtime.thread_checkout_is_archived(&thread.id)?;
            self.checkout_unavailable = archived || !self.workspaces[&thread.id].root.is_dir();
            if self.checkout_unavailable && !archived {
                // Keep the draft when the checkout was removed outside Bear.
                cx.notify();
                return Ok(());
            }
        }
        let steer = !compact
            && attachments.is_empty(&text)
            && self.settings.read(cx).preferences().follow_up == FollowUp::Steer;
        let steering_text = steer.then(|| suggestions::provider_text(&text).into_owned());
        let action = if compact {
            Action::Compact
        } else if let Some(text) = &steering_text {
            Action::SendAuto { text: text.clone() }
        } else {
            attachments.action(&text)
        };
        let receipt = self.runtime.dispatch(Command {
            id: CommandId(Uuid::new_v4().to_string()),
            thread_id: thread.id.clone(),
            action,
        })?;
        if let Some(text) = steering_text.filter(|_| receipt.message_id.is_none()) {
            self.watch_steering(receipt, text, window, cx);
        }
        self.workspaces
            .get_mut(&thread.id)
            .unwrap()
            .attachments
            .take();
        self.prompt
            .update(cx, |input, cx| input.set_value("", window, cx));
        if self.stash.contains(&thread.id)
            && let Err(error) = self.stash.set(&thread.id, false)
        {
            self.report_error(
                format!("Message submitted. Could not unstash conversation. {error}"),
                cx,
            );
        }
        self.refresh(cx)
    }

    fn watch_steering(
        &self,
        receipt: huggler::Receipt,
        text: String,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        let runtime = self.runtime.clone();
        cx.spawn_in(window, async move |view, cx| {
            let mut cursor = receipt.event_sequences.last().copied().unwrap_or_default();
            let thread = receipt.thread_id;
            let command = receipt.command_id;
            let result = loop {
                match runtime.steer_outcome(&thread, &command) {
                    Ok(SteerOutcome::Pending) => {
                        match runtime.wait_for_change(&thread, cursor).await {
                            Ok(sequence) => cursor = sequence,
                            Err(error) => {
                                break format!("Could not check follow-up delivery. {error}");
                            }
                        }
                    }
                    Ok(SteerOutcome::Accepted) => return,
                    Ok(SteerOutcome::Rejected(reason)) => {
                        break format!("Could not steer the turn. {reason}");
                    }
                    Ok(SteerOutcome::Uncertain) => {
                        break "Could not confirm delivery of the follow-up.".into();
                    }
                    Err(error) => break format!("Could not check follow-up delivery. {error}"),
                }
            };
            let _ = view.update_in(cx, |view, _, cx| {
                view.record_error(Some(&thread), result, Some(text), cx);
            });
        })
        .detach();
    }

    fn choose_provider(&mut self, id: &ProviderInstanceId, cx: &mut Context<Self>) {
        if self.launch_provider(cx) != *id {
            self.launch_provider = Some(id.clone());
            self.launch_model = None;
            self.launch_model_options = ModelOptions::default();
            self.mcp_status = None;
            if self.current.is_none() {
                self.suggestions = Default::default();
            }
            self.preload_models(cx);
        }
    }

    pub(crate) fn toggle_navigation(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let narrow = window.viewport_size().width < NARROW_VIEWPORT_WIDTH;
        let open = self.navigation.is_open(!self.show_settings || !narrow);
        if open && self.navigation.focus.contains_focused(window, cx) {
            self.focus_workspace(window, cx);
        }
        self.navigation.toggle(open);
        cx.notify();
    }

    fn close_workspace_overlay(&mut self, window: &Window) {
        if window.viewport_size().width < NARROW_VIEWPORT_WIDTH && self.right_sidebar.is_open(false)
        {
            self.right_sidebar.toggle(true);
        }
    }

    pub(crate) fn toggle_workspace_sidebar(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.local_workspace_visible() {
            return;
        }
        let Some(thread) = &self.current else {
            return;
        };
        let open = self
            .right_sidebar
            .is_open(window.viewport_size().width >= NARROW_VIEWPORT_WIDTH);
        if open && self.right_sidebar.focus.contains_focused(window, cx) {
            self.focus_workspace(window, cx);
        }
        self.right_sidebar.toggle(open);
        if !open {
            let workspace = &self.workspaces[&thread.id];
            self.workspace_tab.refresh(workspace, cx);
            if self.workspace_tab != WorkspaceTab::Changes {
                WorkspaceTab::Changes.refresh(workspace, cx);
            }
        }
        cx.notify();
    }

    pub(crate) fn jump_to_latest_message(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.local_workspace_visible()
            && let Some(thread) = &self.current
        {
            if self.workspaces[&thread.id].documents.active().is_some()
                || (window.viewport_size().width < NARROW_VIEWPORT_WIDTH
                    && self.right_sidebar.is_open(false))
            {
                self.focus_message(window, cx);
            }
            self.scroll_to_end(cx);
        }
    }

    fn can_stop_thread(thread: &ConversationDetail) -> bool {
        thread.foreground_run.is_some() || (thread.queued_count > 0 && !thread.queue_held)
    }

    pub(crate) fn stop_current_thread(&mut self, cx: &mut Context<Self>) {
        if self.local_workspace_visible()
            && let Some(thread) = self
                .current
                .as_ref()
                .filter(|thread| Self::can_stop_thread(thread))
        {
            let result = self
                .runtime
                .stop_thread(CommandId(Uuid::new_v4().to_string()), thread.id.clone())
                .map(|_| ());
            self.report(result, cx);
        }
    }

    fn navigation_toggle(&self, open: bool, cx: &Context<Self>) -> Div {
        let action = if open {
            "Hide conversations"
        } else {
            "Show conversations"
        };
        control!(
            action,
            Button::new("toggle-navigation")
                .ghost()
                .small()
                .icon(if open {
                    IconName::PanelLeftClose
                } else {
                    IconName::PanelLeftOpen
                })
                .selected(open)
                .tooltip_with_action(action, &crate::ToggleConversations, None)
                .on_click(cx.listener(|view, _, window, cx| view.toggle_navigation(window, cx)))
        )
    }

    fn workspace_header(&self, navigation_open: bool, right_open: bool, cx: &Context<Self>) -> Div {
        let (project, title) = match &self.current {
            Some(thread) => (
                self.workspace_project_name(&thread.id, &self.workspaces[&thread.id], cx),
                thread.name.as_str(),
            ),
            None => (self.launch_project_name(cx), "Create"),
        };
        let crumb = h_flex()
            .ml_2()
            .flex_1()
            .min_w_0()
            .gap_2()
            .text_sm()
            .child(
                Icon::new(IconName::Folder)
                    .small()
                    .text_color(cx.theme().muted_foreground),
            )
            .child(
                div()
                    .max_w(relative(0.40))
                    .truncate()
                    .text_color(cx.theme().muted_foreground)
                    .child(project.unwrap_or_else(|| "Workspace".into())),
            )
            .child(div().text_color(cx.theme().muted_foreground).child("/"))
            .child(
                div()
                    .min_w_0()
                    .truncate()
                    .font_weight(FontWeight::MEDIUM)
                    .child(title.to_owned()),
            );
        h_flex()
            .h(WORKSPACE_HEADER_HEIGHT)
            .flex_shrink_0()
            .px_4()
            .border_b_1()
            .border_color(cx.theme().border)
            .gap_2()
            .child(self.navigation_toggle(navigation_open, cx))
            .child(crumb)
            .when(self.current.is_some(), |header| {
                let action = match (self.workspace_tab, right_open) {
                    (WorkspaceTab::Overview, true) => "Hide overview",
                    (WorkspaceTab::Overview, false) => "Show overview",
                    (WorkspaceTab::AllFiles, true) => "Hide all files",
                    (WorkspaceTab::AllFiles, false) => "Show all files",
                    (WorkspaceTab::Changes, true) => "Hide changes",
                    (WorkspaceTab::Changes, false) => "Show changes",
                };
                header
                    .children(self.pull_request_control(cx))
                    .child(control!(
                        action,
                        Button::new("toggle-right-sidebar")
                            .ghost()
                            .small()
                            .icon(if right_open {
                                IconName::PanelRightClose
                            } else {
                                IconName::PanelRightOpen
                            })
                            .selected(right_open)
                            .tooltip_with_action(action, &crate::ToggleWorkspaceSidebar, None)
                            .on_click(cx.listener(|view, _, window, cx| {
                                view.toggle_workspace_sidebar(window, cx);
                            }))
                    ))
            })
    }

    fn workspace_tabs(&self, width: f32, workspace: &Workspace, cx: &Context<Self>) -> Div {
        let changed_file_count = workspace.changes.read(cx).changed_file_count();
        h_flex()
            .flex_shrink_0()
            .min_h(px(40.))
            .flex_wrap()
            .py_1()
            .px_1()
            .gap_0p5()
            .border_b_1()
            .border_color(cx.theme().border)
            .children(
                [
                    WorkspaceTab::Overview,
                    WorkspaceTab::AllFiles,
                    WorkspaceTab::Changes,
                ]
                .into_iter()
                .map(|tab| {
                    let label = tab.label();
                    control!(
                        format!("{label} tab"),
                        Button::new(label)
                            .label(label)
                            .when_some(
                                changed_file_count.filter(|_| tab == WorkspaceTab::Changes),
                                |button, count| {
                                    button.child(
                                        div()
                                            .text_size(rems(0.6875))
                                            .line_height(relative(1.))
                                            .text_color(cx.theme().muted_foreground)
                                            .child(compact_file_count(count)),
                                    )
                                }
                            )
                            .ghost()
                            .small()
                            .px_1p5()
                            .when(width < 350., |button| button.xsmall().h_6().px_1())
                            .selected(self.workspace_tab == tab)
                            .when(self.workspace_tab == tab, |button| {
                                button
                                    .bg(cx.theme().sidebar_accent)
                                    .text_color(cx.theme().sidebar_accent_foreground)
                            })
                            .on_click(cx.listener(move |view, _, _, cx| {
                                view.workspace_tab = tab;
                                if let Some(thread) = &view.current {
                                    let workspace = &view.workspaces[&thread.id];
                                    tab.refresh(workspace, cx);
                                }
                                cx.notify();
                            }))
                    )
                }),
            )
    }

    fn send_controls(
        &self,
        attachments: &Attachments,
        _name: &'static str,
        button: Button,
        cx: &Context<Self>,
    ) -> Div {
        h_flex()
            .gap_2()
            .flex_shrink_0()
            .child(self.attach_button(attachments, cx))
            .child(control!(_name, button.primary()))
    }

    fn send_icon(id: &'static str, tooltip: impl Into<SharedString>) -> Button {
        Button::new(id)
            .size_8()
            .px_0()
            .rounded(px(999.))
            .child(Icon::new(IconName::ArrowUp).with_size(px(16.)))
            .tooltip(tooltip)
    }

    fn stop_icon(id: &'static str, tooltip: &'static str, cx: &App) -> Button {
        Button::new(id)
            .size_8()
            .px_0()
            .rounded(px(999.))
            .child(
                div()
                    .size_3()
                    .rounded_sm()
                    .bg(cx.theme().secondary_foreground),
            )
            .tooltip(tooltip)
    }

    fn composer_surface(cx: &App) -> Div {
        panel_frame(v_flex(), cx).p_3().gap_2()
    }

    fn launch_form(
        &self,
        compact: bool,
        width: Pixels,
        window: &Window,
        cx: &Context<Self>,
    ) -> AnyElement {
        if let Some(progress) = &self.launching {
            return self.launch_history(progress, width, cx).into_any_element();
        }
        let check = self
            .model_catalogs
            .get(&self.model_source(cx))
            .map(|check| check.read(cx));
        let checkout_empty = self.launch_checkout(cx).as_os_str().is_empty();
        let browsing = self.checkout_browse.is_some();
        let text = self.starter.read(cx).value();
        let empty_message = text.trim().is_empty() && self.starter_attachments.is_empty(&text);
        let draft_unavailable = empty_message || browsing || self.starter_attachments.loading;
        if !self.launch_setup {
            let title = self.launch_project_name(cx).map_or_else(
                || "What should we build?".into(),
                |name| format!("What should we build in {name}?"),
            );
            let composer = Self::composer_surface(cx)
                .w_full()
                .child(self.message_input(
                    suggestions::Composer::Starter,
                    &self.starter,
                    window,
                    cx,
                ))
                .children(self.attachment_list(&self.starter_attachments, cx))
                .child(
                    h_flex()
                        .flex_wrap()
                        .gap_2()
                        .child(self.model_control(cx))
                        .child(div().flex_1().min_w_0())
                        .child(self.save_backlog_button(draft_unavailable, cx))
                        .child(self.mcp_status_control(window, cx))
                        .child(
                            self.send_controls(
                                &self.starter_attachments,
                                "Send first message",
                                Self::send_icon(
                                    "send-first",
                                    format!(
                                        "Send ({})",
                                        self.settings.read(cx).preferences().send_shortcut.label()
                                    ),
                                )
                                .disabled(draft_unavailable)
                                .on_click(cx.listener(|v, _, w, cx| v.launch(w, cx))),
                                cx,
                            ),
                        ),
                );
            let body = v_flex()
                .on_drop(cx.listener(Self::drop_attachments))
                .w_full()
                .max_w(px(736.))
                .p_4()
                .gap_2()
                .child(heading(title).text_xl().mb_1())
                .child(h_flex().child(self.project_control(window, cx)))
                .when_some(self.error.as_ref(), |body, error| {
                    body.child(conversation_error_response(error, cx))
                })
                .child(composer)
                .when(!checkout_empty, |body| {
                    body.child(self.launch_checkout_controls(cx))
                });
            return v_flex()
                .id("starter")
                .flex_1()
                .min_h_0()
                .items_center()
                .overflow_y_scroll()
                .child(body.flex_shrink_0().my_auto())
                .into_any_element();
        }
        let launcher = Self::composer_surface(cx)
            .on_drop(cx.listener(Self::drop_attachments))
            .w_full()
            .children(self.attachment_list(&self.starter_attachments, cx))
            .child(control!(
                "Conversation name",
                Input::new(&self.name).appearance(false)
            ))
            .child(
                h_flex()
                    .gap_2()
                    .flex_wrap()
                    .child(self.model_control(cx))
                    .child(div().flex_1().min_w_0())
                    .child(self.save_backlog_button(draft_unavailable, cx))
                    .child(
                        self.send_controls(
                            &self.starter_attachments,
                            if empty_message {
                                "Open conversation"
                            } else {
                                "Send first message"
                            },
                            (if empty_message {
                                Button::new("launch")
                                    .small()
                                    .label("Open conversation")
                                    .icon(IconName::ArrowRight)
                            } else {
                                Self::send_icon("launch", "Send")
                            })
                            .disabled(
                                browsing
                                    || self.starter_attachments.loading
                                    || (empty_message
                                        && self.name.read(cx).value().trim().is_empty()),
                            )
                            .on_click(cx.listener(|v, _, w, cx| v.launch(w, cx))),
                            cx,
                        ),
                    ),
            );
        let context = h_flex()
            .items_end()
            .gap_3()
            .when(compact, |row| row.flex_col().items_start())
            .child(
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .gap_1()
                    .when(compact, |field| field.w_full().flex_none())
                    .child(label("Git checkout"))
                    .child(
                        h_flex()
                            .gap_1()
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .child(control!("Git checkout", Input::new(&self.checkout))),
                            )
                            .child(control!(
                                "Browse",
                                Button::new("browse")
                                    .ghost()
                                    .icon(IconName::FolderOpen)
                                    .tooltip("Browse")
                                    .disabled(browsing)
                                    .on_click(cx.listener(|v, _, w, cx| v.browse_project(w, cx)))
                            )),
                    ),
            )
            .when(
                !checkout_empty
                    && !self.is_multi_repo_launch(cx)
                    && self.launch_workspace.mode() == WorkspaceMode::Worktree,
                |row| {
                    row.child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .when(compact, |field| field.w_full().flex_none())
                            .child(field("New worktree branch (optional)", &self.branch)),
                    )
                },
            );
        let body = v_flex()
            .w_full()
            .max_w(px(736.))
            .p_4()
            .gap_3()
            .child(h_flex().child(control!(
                "Back to message",
                Button::new("back-to-message")
                    .small()
                    .ghost()
                    .icon(IconName::ChevronLeft)
                    .label("Back to message")
                    .on_click(cx.listener(|v, _, w, cx| v.new_conversation(false, w, cx)))
            )))
            .when_some(self.error.as_ref(), |body, error| {
                body.child(conversation_error_response(error, cx))
            })
            .child(launcher)
            .when(!checkout_empty, |body| {
                body.child(self.launch_checkout_controls(cx))
            })
            .child(context)
            .child(h_flex().child(self.project_control(window, cx)))
            .child(
                h_flex()
                    .gap_2()
                    .flex_wrap()
                    .child(control!(
                        "Check provider",
                        Button::new("check-provider")
                            .small()
                            .ghost()
                            .label("Check provider")
                            .disabled(checkout_empty || check.is_some_and(ProviderCatalog::loading))
                            .on_click(cx.listener(|view, _, _, cx| {
                                view.catalog(true, cx);
                            }))
                    ))
                    .when_some(check, |row, check| {
                        let status = check.status();
                        row.child(control!(
                            format!("provider-status/{status}"),
                            hint(status, cx)
                        ))
                    }),
            );
        v_flex()
            .id("launch-form")
            .flex_1()
            .min_h_0()
            .items_center()
            .overflow_y_scroll()
            .child(body.flex_shrink_0().my_auto())
            .into_any_element()
    }

    fn conversation(
        &self,
        thread: &ConversationDetail,
        width: Pixels,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let last_run = thread
            .foreground_run
            .as_ref()
            .or(thread.latest_run.as_ref());
        let busy = thread.foreground_run.is_some() || thread.queued_count > 0;
        let can_stop = Self::can_stop_thread(thread);
        let attachments = &self.workspaces[&thread.id].attachments;
        let text = self.prompt.read(cx).value();
        let empty_draft =
            attachments.loading || (text.trim().is_empty() && attachments.is_empty(&text));
        #[cfg(all(feature = "qualification", target_os = "macos"))]
        let status = match last_run.map(|run| run.status) {
            Some(huggler::RunStatus::Running | huggler::RunStatus::Completed) => None,
            Some(status) => Some(format!("{status:?}")),
            None => Some("Ready".to_owned()),
        };
        let message_input =
            self.message_input(suggestions::Composer::Main, &self.prompt, window, cx);
        // Qualification checks observe conversation state without rendering a status label.
        #[cfg(all(feature = "qualification", target_os = "macos"))]
        let message_input = match status {
            Some(status) => {
                crate::qualification::observe(format!("status/{status}").into(), message_input)
            }
            None => message_input,
        };
        let workspace = &self.workspaces[&thread.id];
        let stop = can_stop.then(|| {
            control!(
                "Stop thread",
                Self::stop_icon("stop-turn", "Stop", cx)
                    .tooltip_with_action("Stop thread", &crate::StopCurrentThread, None)
                    .on_click(cx.listener(|view, _, _, cx| view.stop_current_thread(cx))),
            )
        });
        let preferences = self.settings.read(cx).preferences();
        let (_action_label, action) =
            if busy && attachments.is_empty(&text) && preferences.follow_up == FollowUp::Steer {
                ("Send follow-up", "Send follow-up")
            } else if busy {
                ("Queue message", "Queue")
            } else {
                ("Send", "Send")
            };
        let send = Self::send_icon(
            "send",
            format!("{action} ({})", preferences.send_shortcut.label()),
        )
        .disabled(empty_draft || workspace.agent_repositories_pending)
        .on_click(cx.listener(|view, _, window, cx| {
            let result = view.send(window, cx);
            view.report(result, cx);
        }));
        let pending = thread.permissions.len() + thread.questions.len();
        let fresh = !self.has_worktree_history(&thread.id)
            && last_run.is_none()
            && thread.history.messages.is_empty()
            && self.before.is_none()
            && pending == 0
            && workspace.errors.is_empty()
            && !self.checkout_unavailable
            && !busy;
        let transcript_width = Self::transcript_width(width);
        let width = width.min(px(800.));
        let scroll_to_end_visibility = (!fresh).then(|| {
            window.use_keyed_state(
                SharedString::from(format!("show-scroll-to-end-{}", thread.id)),
                cx,
                |_, _| false,
            )
        });
        let show_scroll_to_end = self.before.is_some()
            || scroll_to_end_visibility
                .as_ref()
                .is_some_and(|visible| *visible.read(cx));
        let page = v_flex()
            .flex_1()
            .min_h_0()
            .when(fresh, |page| page.justify_center())
            .when(!fresh, |page| {
                page.child(self.transcript(thread, transcript_width, window, cx))
            })
            .when_some(scroll_to_end_visibility, |page, visible| {
                let history = self.history_scroll.clone();
                page.on_children_prepainted(move |_, _, cx| {
                    // The scroll handle has clamped the offset against the current layout.
                    let next = !history_at_bottom(&history);
                    if *visible.read(cx) != next {
                        visible.update(cx, |visible, cx| {
                            *visible = next;
                            cx.notify();
                        });
                    }
                })
            })
            .when(pending != 0, |page| {
                page.child(
                    div()
                        .id("permissions")
                        .w(width)
                        .mx_auto()
                        .px_5()
                        .max_h(relative(0.30))
                        .overflow_y_scroll()
                        .children(
                            thread
                                .permissions
                                .iter()
                                .map(|r| Self::permission(thread, r, cx)),
                        )
                        .children(
                            thread
                                .questions
                                .iter()
                                .filter_map(|q| workspace.questions.get(&q.id).cloned()),
                        ),
                )
            });
        let column = v_flex()
            .w(width)
            .mx_auto()
            .relative()
            .when(show_scroll_to_end, |column| {
                column.child(Self::scroll_to_end_button(cx))
            })
            .when(fresh, |column| {
                column.child(heading("What should we build?").text_xl().mx_4().mb_3())
            })
            .when(workspace.queue.has_expired_draft(), |column| {
                column.child(self.expired_queue_edit(&thread.id, cx))
            })
            .when(!workspace.queue.is_empty(), |column| {
                column.child(self.message_queue(thread, window, cx))
            })
            .child(
                Self::composer_surface(cx)
                    .on_drop(cx.listener(Self::drop_attachments))
                    .mx_4()
                    .mb_2()
                    .child(message_input)
                    .children(self.attachment_list(attachments, cx))
                    .child(
                        h_flex()
                            .flex_wrap()
                            .gap_2()
                            .child(self.model_control(cx))
                            .child(div().flex_1().min_w_0())
                            .child(self.mcp_status_control(window, cx))
                            .child(
                                h_flex()
                                    .gap_2()
                                    .flex_shrink_0()
                                    .child(self.attach_button(attachments, cx))
                                    .children(stop)
                                    .when(!can_stop || !empty_draft, |row| {
                                        row.child(control!(_action_label, send.primary()))
                                    }),
                            ),
                    ),
            )
            .pb_2();
        page.child(column)
    }

    fn scroll_to_end_button(cx: &Context<Self>) -> Div {
        h_flex()
            .absolute()
            .left_0()
            .right_0()
            .bottom(relative(1.))
            .justify_center()
            .pb_2()
            .child(control!(
                "Scroll to end",
                Button::new("scroll-to-end")
                    .size(px(30.))
                    .p_0()
                    .rounded(px(999.))
                    .border_color(cx.theme().border)
                    .shadow_sm()
                    .block_mouse_except_scroll()
                    .tooltip_with_action(
                        "Jump to latest message",
                        &crate::JumpToLatestMessage,
                        None
                    )
                    .child(Icon::new(IconName::ArrowDown).with_size(px(16.)))
                    .on_click(cx.listener(|view, _, _, cx| view.scroll_to_end(cx)))
            ))
    }
}

impl Render for Desktop {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        #[cfg(all(feature = "qualification", target_os = "macos"))]
        crate::qualification::begin_frame(cx);

        let clock_start = self
            .current
            .as_ref()
            .filter(|_| !self.show_settings && self.before.is_none())
            .and_then(|detail| detail.foreground_run.as_ref())
            .filter(|run| {
                matches!(
                    run.status,
                    huggler::RunStatus::Starting | huggler::RunStatus::Running
                )
            })
            .and_then(|run| run.started_at_ms.map(|start| (run.id.clone(), start)));
        self.turn_clock = match clock_start {
            Some((id, _))
                if self
                    .turn_clock
                    .as_ref()
                    .is_some_and(|clock| clock.read(cx).run == id) =>
            {
                self.turn_clock.take()
            }
            Some((id, start)) => Some(cx.new(|cx| TurnClock::new(id, start, cx))),
            None => None,
        };

        if let Some(thread) = &self.current {
            let workspace = self
                .workspaces
                .get_mut(&thread.id)
                .expect("selected workspace");
            Questions::reconcile(&mut workspace.questions, &self.runtime, thread, window, cx);
        }

        use sidebar::SidebarEdge;
        let viewport = f32::from(window.viewport_size().width);
        let narrow = window.viewport_size().width < NARROW_VIEWPORT_WIDTH;
        let right_open = self.right_sidebar.is_open(!narrow);
        let navigation_default = !self.show_settings || !narrow;
        let navigation_open = self.navigation.is_open(navigation_default);
        let left = self.navigation.fraction(navigation_default, window);
        let remote = self.remote_open();
        let right = if self.current.is_some() && self.local_workspace_visible() {
            self.right_sidebar.fraction(!narrow, window)
        } else {
            0.
        };
        let bottom = if self.local_workspace_visible() {
            self.current.as_ref().map_or(0., |thread| {
                self.workspaces
                    .get_mut(&thread.id)
                    .expect("selected workspace")
                    .bottom_panel
                    .fraction(window)
            })
        } else {
            0.
        };
        self.sync_overview(
            right_open
                && self.local_workspace_visible()
                && self.workspace_tab == WorkspaceTab::Overview,
            cx,
        );
        let gap = f32::from(PANEL_GAP);
        let sidebar_space = viewport - gap * if narrow { 3. } else { 4. } - 2.;
        let left_max =
            SidebarEdge::Left.max_width(sidebar_space, narrow, self.right_sidebar.width, right);
        let right_max =
            SidebarEdge::Right.max_width(sidebar_space, narrow, self.navigation.width, left);
        let left_width = self.navigation.width.min(left_max);
        let right_width = self.right_sidebar.width.min(right_max);
        let right_docked = if narrow { 0. } else { right };
        let conversation_width = px(viewport
            - 2. * gap
            - (left_width + gap) * left
            - (right_width + gap) * right_docked
            - 2.);
        let overlay_top = PANEL_GAP + WORKSPACE_HEADER_HEIGHT.to_pixels(window.rem_size()) + px(1.);

        div()
            .flex()
            .track_focus(&self.focus)
            .capture_key_down(cx.listener(Self::cancel_queue_drag))
            .when(
                self.local_workspace_visible()
                    && self.current.as_ref().is_some_and(|thread| {
                        self.workspaces[&thread.id].documents.active().is_some()
                    }),
                |layout| layout.key_context(DOCUMENT_CONTEXT),
            )
            .when(
                !remote && !self.backlog.open && !self.show_skills && !self.show_archive,
                |layout| {
                    layout
                        .on_action(cx.listener(Self::close_active_document))
                        .on_action(cx.listener(Self::save_active_document))
                },
            )
            .on_action(cx.listener(|v, _: &crate::OpenSettings, w, cx| {
                v.open_settings(SettingsTarget::Overview, w, cx)
            }))
            .on_action(
                cx.listener(|v, _: &crate::NewConversation, w, cx| {
                    v.new_conversation(false, w, cx)
                }),
            )
            .on_action(
                cx.listener(|v, _: &crate::NewConversationWithSetup, w, cx| {
                    v.new_conversation(true, w, cx);
                }),
            )
            .relative()
            .size_full()
            .p(PANEL_GAP)
            .bg(cx.theme().sidebar)
            .text_color(cx.theme().foreground)
            .when(left > 0., |layout| {
                layout.child(
                    h_flex()
                        .w(px(left_width * left))
                        .mr(PANEL_GAP * left)
                        .flex_shrink_0()
                        .overflow_hidden()
                        .justify_end()
                        .child(
                            panel_frame(v_flex(), cx)
                                .h_full()
                                .w(px(left_width))
                                .track_focus(&self.navigation.focus)
                                .flex_shrink_0()
                                .p_3()
                                .gap_3()
                                .child(self.navigation_brand(cx))
                                .child(
                                    v_flex()
                                        .gap_1()
                                        .child(control!(
                                            "Create",
                                            Button::new("new")
                                                .small()
                                                .compact()
                                                .w_full()
                                                .ghost()
                                                .justify_start()
                                                .icon(IconName::Plus)
                                                .label("Create")
                                                .on_click(cx.listener(|view, _, w, cx| {
                                                    view.new_conversation(false, w, cx)
                                                })),
                                        ))
                                        .child(control!(
                                            "Settings",
                                            Button::new("settings")
                                                .small()
                                                .compact()
                                                .w_full()
                                                .justify_start()
                                                .ghost()
                                                .icon(IconName::Settings)
                                                .label("Settings")
                                                .selected(
                                                    self.show_settings
                                                        && !self
                                                            .settings
                                                            .read(cx)
                                                            .showing_projects()
                                                )
                                                .on_click(cx.listener(|view, _, w, cx| {
                                                    view.open_settings(
                                                        SettingsTarget::Overview,
                                                        w,
                                                        cx,
                                                    )
                                                }))
                                        ))
                                        .child(control!(
                                            "Open projects",
                                            Button::new("projects")
                                                .small()
                                                .compact()
                                                .w_full()
                                                .ghost()
                                                .justify_start()
                                                .icon(IconName::Folder)
                                                .label("Projects")
                                                .on_click(cx.listener(|view, _, w, cx| {
                                                    view.open_settings(
                                                        SettingsTarget::Projects,
                                                        w,
                                                        cx,
                                                    );
                                                }))
                                        ))
                                        .child(control!(
                                            "Skills",
                                            Button::new("skills")
                                                .small()
                                                .compact()
                                                .w_full()
                                                .justify_start()
                                                .ghost()
                                                .icon(IconName::BookOpen)
                                                .label("Skills")
                                                .selected(self.show_skills)
                                                .on_click(cx.listener(|view, _, w, cx| {
                                                    view.open_skills(w, cx)
                                                }))
                                        ))
                                        .child(control!(
                                            "Backlog",
                                            Button::new("backlog")
                                                .small()
                                                .compact()
                                                .w_full()
                                                .justify_start()
                                                .ghost()
                                                .icon(IconName::GalleryVerticalEnd)
                                                .label("Backlog")
                                                .selected(
                                                    self.backlog.open
                                                        && !self.showing_settings_or_skills()
                                                )
                                                .on_click(cx.listener(|view, _, w, cx| {
                                                    view.open_backlog(w, cx)
                                                }))
                                        )),
                                )
                                .child(
                                    div()
                                        .w_full()
                                        .h_px()
                                        .flex_shrink_0()
                                        .bg(cx.theme().sidebar_border),
                                )
                                .map(|sidebar| {
                                    #[cfg(unix)]
                                    let sidebar = sidebar.children(
                                        self.settings
                                            .read(cx)
                                            .preferences()
                                            .machines
                                            .iter()
                                            .enumerate()
                                            .map(|(index, machine)| {
                                                let machine = machine.clone();
                                                let name = machine
                                                    .checkout
                                                    .file_name()
                                                    .unwrap_or(machine.checkout.as_os_str())
                                                    .to_string_lossy();
                                                let title =
                                                    format!("{} · {name}", machine.target.name());
                                                control!(
                                                    format!("machine/{title}"),
                                                    Button::new(("machine", index))
                                                        .label(title)
                                                        .small()
                                                        .compact()
                                                        .ghost()
                                                        .justify_start()
                                                        .w_full()
                                                        .on_click(cx.listener(
                                                            move |view, _, w, cx| {
                                                                view.open_machine(
                                                                    machine.clone(),
                                                                    None,
                                                                    w,
                                                                    cx,
                                                                )
                                                            }
                                                        ))
                                                )
                                            }),
                                    );
                                    sidebar
                                })
                                .child(self.conversation_sidebar(left_width - 2., window, cx)),
                        ),
                )
            })
            .child({
                let workspace = panel_frame(v_flex(), cx)
                    .flex_1()
                    .min_h_0()
                    .when(self.local_workspace_visible(), |pane| {
                        pane.child(self.workspace_header(navigation_open, right_open, cx))
                            .child(self.document_tab_strip(window, cx))
                    })
                    .when(
                        remote && !self.showing_settings_or_skills() && !navigation_open,
                        |pane| {
                            pane.child(
                                div()
                                    .px_4()
                                    .py_1()
                                    .child(self.navigation_toggle(navigation_open, cx)),
                            )
                        },
                    )
                    .child(if self.show_settings {
                        let toggle = self.navigation_toggle(navigation_open, cx);
                        let threads = self.settings.read(cx).detail_project_id().map_or_else(
                            Vec::new,
                            |id| {
                                self.threads
                                    .iter()
                                    .filter(|thread| {
                                        !side_chat::is_side_chat(&thread.id)
                                            && self
                                                .conversation_project(&thread.id, cx)
                                                .is_some_and(|project| project.id == id)
                                    })
                                    .map(|thread| (thread.id.clone(), thread.name.clone()))
                                    .collect()
                            },
                        );
                        self.settings
                            .update(cx, |settings, cx| {
                                settings.panel(toggle, threads, window, cx)
                            })
                            .into_any_element()
                    } else if self.show_skills {
                        self.skills_page(navigation_open, cx).into_any_element()
                    } else if self.show_archive {
                        self.archive_page(navigation_open, conversation_width, window, cx)
                            .into_any_element()
                    } else if self.backlog.open {
                        self.backlog_page(navigation_open, conversation_width, window, cx)
                            .into_any_element()
                    } else {
                        match &self.current {
                            #[cfg(unix)]
                            _ if remote => self
                                .remote_project
                                .as_ref()
                                .unwrap()
                                .clone()
                                .into_any_element(),
                            Some(thread) => {
                                let workspace = &self.workspaces[&thread.id];
                                match workspace.documents.active() {
                                    Some(tab) => tab
                                        .render(
                                            &workspace.changes,
                                            &workspace.documents,
                                            window,
                                            cx,
                                        )
                                        .into_any_element(),
                                    None => self
                                        .conversation(thread, conversation_width, window, cx)
                                        .into_any_element(),
                                }
                            }
                            None => self.launch_form(
                                conversation_width < px(800.),
                                conversation_width,
                                window,
                                cx,
                            ),
                        }
                    });
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .min_h_0()
                    .gap(PANEL_GAP)
                    .child(workspace)
                    .when_some(
                        self.current
                            .as_ref()
                            .filter(|_| self.local_workspace_visible()),
                        |pane, thread| {
                            pane.child(self.bottom_panel(
                                thread,
                                conversation_width,
                                bottom,
                                window,
                                cx,
                            ))
                        },
                    )
            })
            .when(left == 1., |layout| {
                layout.child(SidebarEdge::Left.handle(
                    "Resize conversations",
                    left_width,
                    left_max,
                    window,
                    cx,
                ))
            })
            .when_some(
                self.current
                    .as_ref()
                    .filter(|_| right > 0. && !self.show_settings),
                |layout, thread| {
                    let workspace = &self.workspaces[&thread.id];
                    let panel = match self.workspace_tab {
                        WorkspaceTab::Overview => self
                            .overview_panel(
                                thread,
                                px(right_width) - window.rem_size() * 1.5 - px(2.),
                                window,
                                cx,
                            )
                            .into_any_element(),
                        WorkspaceTab::AllFiles => workspace.files.clone().into_any_element(),
                        WorkspaceTab::Changes => workspace.changes.clone().into_any_element(),
                    };
                    layout.child(
                        div()
                            .w(px(right_width * right))
                            .ml(PANEL_GAP * right_docked)
                            .overflow_hidden()
                            .flex_shrink_0()
                            // Keep file clicks inside the panel even when it covers the workspace.
                            .occlude()
                            .when(narrow, |panel| {
                                panel.absolute().right(PANEL_GAP).top(overlay_top).bottom(
                                    PANEL_GAP * 2.
                                        + px(workspace.bottom_panel.height(bottom, window)),
                                )
                            })
                            .child(
                                v_flex()
                                    .w(px(right_width))
                                    .track_focus(&self.right_sidebar.focus)
                                    .h_full()
                                    .child(
                                        panel_frame(v_flex(), cx)
                                            .flex_1()
                                            .min_h_0()
                                            .child(self.workspace_tabs(
                                                right_width - 2.,
                                                workspace,
                                                cx,
                                            ))
                                            .child(
                                                div()
                                                    .flex_1()
                                                    .min_h_0()
                                                    .overflow_hidden()
                                                    .child(panel),
                                            ),
                                    )
                                    .when(self.shows_side_chat(&thread.id), |sidebar| {
                                        sidebar
                                            .child(
                                                div()
                                                    .h(PANEL_GAP)
                                                    .flex_shrink_0()
                                                    .when(narrow, |gutter| {
                                                        gutter.bg(cx.theme().sidebar)
                                                    }),
                                            )
                                            .child(self.side_chat_panel(
                                                &thread.id,
                                                px(right_width - 2.),
                                                window,
                                                cx,
                                            ))
                                    }),
                            ),
                    )
                },
            )
            .when_some(
                self.current
                    .as_ref()
                    .filter(|_| !self.show_settings && right == 1.),
                |layout, thread| {
                    let resize = match self.workspace_tab {
                        WorkspaceTab::Overview => "Resize overview",
                        WorkspaceTab::AllFiles => "Resize all files",
                        WorkspaceTab::Changes => "Resize changes",
                    };
                    layout.child(
                        SidebarEdge::Right
                            .handle(resize, right_width, right_max, window, cx)
                            .when(narrow, |handle| {
                                handle
                                    .top(overlay_top)
                                    .bottom(
                                        PANEL_GAP * 2.
                                            + px(self.workspaces[&thread.id]
                                                .bottom_panel
                                                .height(bottom, window)),
                                    )
                                    .right(px(right_width) + PANEL_GAP / 2.)
                            }),
                    )
                },
            )
            .on_drag_move(
                cx.listener(move |view, event: &DragMoveEvent<SidebarEdge>, _, cx| {
                    let x = f32::from(event.event.position.x - event.bounds.left());
                    match event.drag(cx) {
                        SidebarEdge::Left => {
                            view.navigation.width = (x - gap * 1.5).clamp(160., left_max)
                        }
                        SidebarEdge::Right => {
                            let edge = if narrow { gap } else { gap * 1.5 };
                            view.right_sidebar.width = (viewport - x - edge).clamp(160., right_max)
                        }
                    }
                    cx.notify();
                }),
            )
            .children(gpui_component::Root::render_dialog_layer(window, cx))
    }
}
