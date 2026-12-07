use super::*;
use crate::settings::projects::{SavedProject, pick_checkouts};
use gpui_component::{
    IndexPath,
    list::{List, ListDelegate, ListEvent, ListItem},
    popover::Popover,
    tooltip::Tooltip,
};
use std::path::Path;

#[derive(PartialEq, Eq)]
pub(super) enum CheckoutSelection {
    Project(PathBuf),
    Checkout(PathBuf),
}

pub(super) struct ProjectPicker {
    projects: Vec<SavedProject>,
    selected: Option<PathBuf>,
    matches: Vec<usize>,
}

fn project_path_label(path: &Path) -> String {
    if let Some(relative) = dirs::home_dir().and_then(|home| path.strip_prefix(home).ok()) {
        return Path::new("~").join(relative).display().to_string();
    }
    let full = path.to_string_lossy();
    if full.chars().count() <= 42 {
        return full.into_owned();
    }
    let start = full
        .char_indices()
        .rev()
        .nth(39)
        .map_or(0, |(index, _)| index);
    format!("…{}", &full[start..])
}

impl ListDelegate for ProjectPicker {
    type Item = ListItem;

    fn items_count(&self, _: usize, _: &App) -> usize {
        self.matches.len()
    }

    fn render_item(
        &mut self,
        ix: IndexPath,
        _: &mut Window,
        cx: &mut Context<ListState<Self>>,
    ) -> Option<ListItem> {
        let project = &self.projects[*self.matches.get(ix.row)?];
        let paths = project
            .checkouts()
            .map(|path| path.display().to_string())
            .collect::<Vec<_>>()
            .join("\n");
        let detail = match project.repositories.as_slice() {
            [] => "No repositories".into(),
            [root] => project_path_label(root),
            paths => format!("{} repositories", paths.len()),
        };
        let row = h_flex()
            .id("project-row")
            .w_full()
            .min_w_0()
            .gap_2()
            .child(Icon::new(IconName::Folder).small().flex_shrink_0())
            .child(
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .items_start()
                    .child(label(project.name.clone()).w_full().truncate())
                    .child(hint(detail, cx).w_full().text_xs().truncate()),
            )
            .child(
                div()
                    .w_5()
                    .flex_shrink_0()
                    .when(self.selected.as_ref() == Some(&project.id), |mark| {
                        mark.child(Icon::new(IconName::Check).small())
                    }),
            )
            .when(!paths.is_empty(), |row| {
                row.tooltip(move |window, cx| Tooltip::new(paths.clone()).build(window, cx))
            });
        Some(
            ListItem::new(ix.row)
                .rounded_md()
                .child(control!(format!("project/{}", project.name), row)),
        )
    }

    fn render_empty(
        &mut self,
        _: &mut Window,
        cx: &mut Context<ListState<Self>>,
    ) -> impl IntoElement {
        hint(
            if self.projects.is_empty() {
                "No saved projects"
            } else {
                "No matching projects"
            },
            cx,
        )
        .p_2()
    }

    fn perform_search(
        &mut self,
        query: &str,
        _: &mut Window,
        _: &mut Context<ListState<Self>>,
    ) -> Task<()> {
        let query = query.to_lowercase();
        self.matches = self
            .projects
            .iter()
            .enumerate()
            .filter_map(|(index, project)| {
                (project.name.to_lowercase().contains(&query)
                    || project
                        .checkouts()
                        .any(|root| root.to_string_lossy().to_lowercase().contains(&query)))
                .then_some(index)
            })
            .collect();
        Task::ready(())
    }

    fn set_selected_index(
        &mut self,
        _: Option<IndexPath>,
        _: &mut Window,
        _: &mut Context<ListState<Self>>,
    ) {
    }
}

fn is_owned_scratch(scratch_root: &Path, root: &Path, thread: &ThreadId) -> bool {
    let Ok(thread_id) = Uuid::parse_str(&thread.0) else {
        return false;
    };
    let name = thread_id.to_string();
    root.parent() == Some(scratch_root)
        && root
            .file_name()
            .and_then(|file| file.to_str())
            .is_some_and(|folder| {
                folder == name
                    || folder
                        .strip_prefix(&name)
                        .and_then(|suffix| suffix.strip_prefix('-'))
                        .is_some_and(|suffix| Uuid::parse_str(suffix).is_ok())
            })
}

impl Desktop {
    pub(super) fn conversation_project<'a>(
        &self,
        thread: &ThreadId,
        cx: &'a App,
    ) -> Option<&'a SavedProject> {
        let workspace = self.workspaces.get(thread);
        let cached = self.sidebar_checkouts.get(thread).and_then(Option::as_ref);
        let root = workspace
            .map(|workspace| workspace.root.as_path())
            .or_else(|| cached.map(|checkout| checkout.root.as_path()));
        let main = workspace
            .and_then(|workspace| workspace.main_worktree.as_deref())
            .or_else(|| cached.and_then(|checkout| checkout.main_worktree.as_deref()));
        let checkout = root.map(|root| (root, main));
        self.settings.read(cx).thread_project(thread, checkout)
    }

    pub(super) fn migrate_project_membership(
        &mut self,
        cx: &mut Context<Self>,
    ) -> anyhow::Result<()> {
        let checkouts: Vec<_> = self
            .settings
            .read(cx)
            .saved_projects()
            .iter()
            .filter(|project| project.legacy_checkout_membership)
            .flat_map(|project| project.checkouts().cloned())
            .collect();
        if checkouts.is_empty() {
            return Ok(());
        }
        self.load_backlog()?;
        let mut archived_sources = None;
        let settings = self.settings.read(cx);
        let mut membership = self.legacy_draft_membership(cx);
        for thread in &self.threads {
            if side_chat::is_side_chat(&thread.id) {
                continue;
            }
            let checkout = sidebar::conversation_checkout(
                &self.runtime,
                &thread.id,
                &checkouts,
                &mut archived_sources,
            )?;
            if let Some(project) = settings.thread_project(
                &thread.id,
                Some((&checkout.root, checkout.main_worktree.as_deref())),
            ) {
                membership.push((thread.id.0.clone(), project.id.clone()));
            }
        }
        self.settings.update(cx, |settings, cx| {
            settings.freeze_project_membership(membership, cx)
        })
    }

    pub(super) fn project_is_archived(&self, thread: &ThreadId, cx: &App) -> bool {
        self.conversation_project(thread, cx)
            .is_some_and(|project| project.archived)
    }

    pub(super) fn hide_archived_project(
        &mut self,
        id: &Path,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if matches!(&self.picked_checkout, Some(CheckoutSelection::Project(project)) if project == id)
        {
            self.choose_checkout(CheckoutSelection::Checkout(PathBuf::new()), window, cx);
        }
        if self
            .current
            .as_ref()
            .is_some_and(|current| self.project_is_archived(&current.id, cx))
        {
            self.clear_project_conversation(cx);
        }
        cx.notify();
    }

    fn clear_project_conversation(&mut self, cx: &mut App) {
        self.subscription = None;
        self.background_updates = None;
        self.side_chat_updates = None;
        self.command_log = None;
        self.pull_request_watch = None;
        self.pull_request = None;
        self.evict_current_workspace_media(cx);
        self.current = None;
        let _ = fs::remove_file(&self.selection_file);
    }

    pub(super) fn delete_project(
        &mut self,
        id: &Path,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Err(error) = self.remove_project(id, window, cx) {
            self.settings
                .update(cx, |settings, cx| settings.project_error(error, cx));
        }
    }

    fn remove_project(
        &mut self,
        id: &Path,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> anyhow::Result<()> {
        anyhow::ensure!(
            self.launching.is_none()
                && !self.project_launches.values().any(|project| project == id),
            "Wait for the conversation to open before deleting the project."
        );
        self.load_backlog()?;
        let settings = self.settings.read(cx);
        let Some(project) = settings.project(id) else {
            return Ok(());
        };
        let list = self.runtime.conversation_list()?;
        anyhow::ensure!(
            !project.legacy_checkout_membership,
            "Restart Bear after resolving the project migration error before deleting this project."
        );
        let members: HashSet<_> = list
            .threads
            .iter()
            .filter(|thread| {
                settings
                    .thread_project(&thread.id, None)
                    .is_some_and(|owner| owner.id == id)
            })
            .map(|thread| thread.id.clone())
            .collect();
        let threads: Vec<_> = list
            .threads
            .iter()
            .filter(|thread| {
                members.contains(&thread.id)
                    || side_chat::side_chat_parent(&thread.id)
                        .is_some_and(|parent| members.contains(&ThreadId(parent.to_owned())))
            })
            .collect();
        anyhow::ensure!(
            threads.iter().all(|thread| {
                thread.status.is_none_or(huggler::RunStatus::terminal)
                    && !thread.active_children
                    && !self.has_running_workspace_terminal(&thread.id, cx)
            }),
            "Stop active conversations and terminals before deleting this project."
        );

        let drafts = self.project_draft_ids(id, cx);
        let state = self
            .selection_file
            .parent()
            .expect("state directory")
            .to_owned();
        let scratch_root = self.scratch_root.canonicalize().ok();
        let mut scratch = Vec::new();
        if let Some(scratch_root) = &scratch_root {
            let mut other_roots = HashSet::new();
            for thread in &list.threads {
                let root = self.runtime.thread_checkout(&thread.id)?;
                if !threads.iter().any(|member| member.id == thread.id) {
                    other_roots.insert(root);
                } else if is_owned_scratch(scratch_root, &root, &thread.id)
                    && launch_workspace::worktree_repositories(&state, &thread.id, &root)
                        .is_none_or(|repositories| repositories.is_empty())
                    && root.is_dir()
                    && !root.join(".git").try_exists()?
                    && !fs::read_dir(&root)?.any(|entry| {
                        entry.map_or(true, |entry| {
                            entry.path().is_dir()
                                && entry.path().join(".git").try_exists().unwrap_or(true)
                        })
                    })
                {
                    scratch.push(root);
                }
            }
            scratch.retain(|root| !other_roots.contains(root));
        }
        let mut pending = threads;
        while !pending.is_empty() {
            let count = pending.len();
            let mut failure = None;
            let mut blocked = Vec::new();
            for thread in pending {
                let thread_id = &thread.id;
                if let Err(error) = self.runtime.delete_thread(thread_id) {
                    failure = Some(error);
                    blocked.push(thread);
                    continue;
                }
                if let Some(mut workspace) = self.workspaces.remove(thread_id) {
                    workspace.documents.evict_media_previews(cx);
                }
                self.threads.retain(|thread| thread.id != *thread_id);
                if self
                    .current
                    .as_ref()
                    .is_some_and(|current| current.id == *thread_id)
                {
                    self.clear_project_conversation(cx);
                }
                self.stash.set(thread_id, false)?;
                archive::remove_thread_metadata(&state, thread_id)?;
                launch_workspace::remove_thread_metadata(&state, thread_id)?;
                crate::changes::clear_thread_approvals(&state, &thread_id.0)?;
            }
            if blocked.len() == count {
                return Err(anyhow::anyhow!(
                    "Could not delete every conversation. {}",
                    failure.unwrap()
                ));
            }
            pending = blocked;
        }
        for path in scratch {
            match fs::remove_dir_all(path) {
                Err(error) if error.kind() != std::io::ErrorKind::NotFound => {
                    return Err(error.into());
                }
                _ => {}
            }
        }
        for draft in drafts {
            self.remove_saved_draft(draft)?;
        }
        self.hide_archived_project(id, window, cx);
        self.settings.update(cx, |settings, cx| {
            settings.finish_project_deletion(id, window, cx)
        })
    }

    pub(super) fn resolve_main_worktree(&self, thread: ThreadId, cx: &mut Context<Self>) {
        let root = self.workspaces[&thread].root.clone();
        let lookup = cx.background_spawn(async move { git::main_worktree(&root).ok() });
        cx.spawn(async move |view, cx| {
            let main_worktree = lookup.await;
            let _ = view.update(cx, |view, cx| {
                if let Some(workspace) = view.workspaces.get_mut(&thread) {
                    workspace.main_worktree = main_worktree;
                    cx.notify();
                }
            });
        })
        .detach();
    }

    pub(super) fn workspace_project_name(
        &self,
        thread: &ThreadId,
        workspace: &Workspace,
        cx: &App,
    ) -> Option<String> {
        let settings = self.settings.read(cx);
        let main_worktree = workspace.main_worktree.as_deref();
        settings
            .thread_project(thread, Some((&workspace.root, main_worktree)))
            .map(|project| project.name.clone())
            .or_else(|| Some(main_worktree?.file_name()?.to_string_lossy().into_owned()))
    }

    pub(super) fn launch_checkout(&self, cx: &App) -> PathBuf {
        match &self.picked_checkout {
            Some(CheckoutSelection::Checkout(path)) => return path.clone(),
            Some(CheckoutSelection::Project(_)) => {
                return self
                    .launch_project(cx)
                    .and_then(|project| project.repositories.first())
                    .cloned()
                    .unwrap_or_default();
            }
            None => {}
        }
        let checkout = self.checkout.read(cx).value();
        let path = Path::new(checkout.as_str());
        if self
            .settings
            .read(cx)
            .saved_checkout_project(path)
            .is_some()
        {
            path.into()
        } else {
            PathBuf::from(checkout.trim())
        }
    }

    pub(super) fn launch_project<'a>(&self, cx: &'a App) -> Option<&'a SavedProject> {
        let Some(CheckoutSelection::Project(root)) = &self.picked_checkout else {
            return None;
        };
        self.settings
            .read(cx)
            .project(root)
            .filter(|project| !project.archived)
    }

    pub(super) fn is_multi_repo_launch(&self, cx: &App) -> bool {
        self.launch_project(cx)
            .is_some_and(|project| project.repositories.len() > 1)
    }

    pub(super) fn launch_project_name(&self, cx: &App) -> Option<String> {
        let root = self.launch_checkout(cx);
        self.launch_project(cx)
            .map(|project| project.name.clone())
            .or_else(|| {
                root.file_name()
                    .map(|name| name.to_string_lossy().into_owned())
            })
    }

    pub(super) fn project_control(&self, window: &Window, cx: &Context<Self>) -> Div {
        let trigger = Button::new("choose-project")
            .small()
            .ghost()
            .icon(IconName::Folder)
            .dropdown_caret(true)
            .tooltip("Choose project")
            .child(
                div().max_w(px(200.)).truncate().child(
                    self.launch_project_name(cx)
                        .unwrap_or_else(|| "Choose project".into()),
                ),
            )
            .on_click(cx.listener(|view, event: &ClickEvent, window, cx| {
                if event.is_keyboard() {
                    if view.project_picker.is_some() {
                        view.close_project_picker(window, cx);
                    } else {
                        view.open_project_picker(window, cx);
                    }
                }
            }));
        let picker = Popover::new("project-picker")
            .anchor(Corner::TopLeft)
            .p_1()
            .trigger(trigger)
            .open(self.project_picker.is_some())
            .on_open_change(cx.listener(|view, open, window, cx| {
                if *open {
                    view.open_project_picker(window, cx);
                } else {
                    view.close_project_picker(window, cx);
                }
            }));
        let picker = if let Some(list) = &self.project_picker {
            let viewport = window.viewport_size();
            let width = px(336.).min(viewport.width - px(24.));
            let height = (viewport.height / 2. - px(120.)).clamp(px(88.), px(216.));
            picker.child(
                v_flex()
                    .w(width)
                    .child(
                        List::new(list)
                            .search_placeholder("Search projects")
                            .max_h(height),
                    )
                    .child(
                        v_flex()
                            .pt_1()
                            .border_t_1()
                            .border_color(cx.theme().border)
                            .child(control!(
                                "Add project",
                                Button::new("add-project")
                                    .small()
                                    .ghost()
                                    .w_full()
                                    .justify_start()
                                    .icon(IconName::Plus)
                                    .label("Add project")
                                    .on_click(cx.listener(|view, _, window, cx| {
                                        view.open_settings(SettingsTarget::NewProject, window, cx)
                                    }))
                            ))
                            .child(control!(
                                "Start without a project",
                                Button::new("projectless")
                                    .small()
                                    .ghost()
                                    .w_full()
                                    .justify_start()
                                    .icon(IconName::Minus)
                                    .label("Start without a project")
                                    .on_click(cx.listener(|view, _, window, cx| {
                                        view.choose_checkout(
                                            CheckoutSelection::Checkout(PathBuf::new()),
                                            window,
                                            cx,
                                        );
                                    }))
                            )),
                    ),
            )
        } else {
            picker
        };
        control!("Choose project", picker)
    }

    pub(super) fn open_project_picker(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.suggestions = Default::default();
        self.model_picker = None;
        self.mcp_status = None;
        self.launch_workspace.close_picker();
        let settings = self.settings.read(cx);
        let projects: Vec<_> = settings
            .saved_projects()
            .iter()
            .filter(|p| !p.archived)
            .cloned()
            .collect();
        let selected = self.launch_project(cx).map(|project| project.id.clone());
        let list = cx.new(|cx| {
            let matches = (0..projects.len()).collect();
            let mut state = ListState::new(
                ProjectPicker {
                    projects,
                    selected,
                    matches,
                },
                window,
                cx,
            )
            .searchable(true);
            state.set_selected_index(Some(IndexPath::default()), window, cx);
            state
        });
        cx.subscribe_in(&list, window, |view, list, event, window, cx| {
            if view.project_picker.as_ref() != Some(list) {
                return;
            }
            match event {
                ListEvent::Confirm(ix) => {
                    let picker = list.read(cx).delegate();
                    if let Some(index) = picker.matches.get(ix.row) {
                        view.choose_checkout(
                            CheckoutSelection::Project(picker.projects[*index].id.clone()),
                            window,
                            cx,
                        );
                    }
                }
                ListEvent::Cancel => view.close_project_picker(window, cx),
                ListEvent::Select(_) => (),
            }
        })
        .detach();
        list.focus_handle(cx).focus(window);
        self.project_picker = Some(list);
        cx.notify();
    }

    fn close_project_picker(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.project_picker.take().is_some() {
            self.focus_workspace(window, cx);
            cx.notify();
        }
    }

    pub(super) fn browse_project(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.close_project_picker(window, cx);
        if self.checkout_browse.is_some() {
            return;
        }
        let checkouts = pick_checkouts(false, cx);
        self.checkout_browse = Some(cx.spawn_in(window, async move |view, cx| {
            let result = checkouts.await;
            let _ = view.update_in(cx, |view, window, cx| {
                view.checkout_browse = None;
                match result {
                    Ok(paths) => {
                        if let Some(root) = paths.first() {
                            view.choose_checkout(
                                CheckoutSelection::Checkout(root.clone()),
                                window,
                                cx,
                            );
                        }
                    }
                    Err(error) => view.report_error(format!("{error:#}"), cx),
                }
                cx.notify();
            });
        }));
    }
}
