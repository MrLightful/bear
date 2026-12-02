use super::*;
use gpui_component::menu::{DropdownMenu, PopupMenuItem};
use huggler::{Project, ProjectId, application::AgentProjectAccess};

#[derive(Default)]
pub(super) struct ProjectAccess {
    run: Option<RunId>,
    grants: HashMap<PathBuf, ProjectGrant>,
    registering: bool,
}

struct ProjectGrant {
    title: String,
    project: ProjectId,
}

struct Destination {
    root: PathBuf,
    title: String,
    granted: bool,
}

impl Desktop {
    pub(super) fn project_access_control(
        &self,
        thread: &ConversationDetail,
        cx: &Context<Self>,
    ) -> Option<Div> {
        let run = thread.foreground_run.as_ref()?;
        if run.status.terminal() {
            return None;
        }
        let workspace = &self.workspaces[&thread.id];
        if self
            .model_catalogs
            .get(&(thread.provider_instance.clone(), workspace.root.clone()))
            .and_then(|catalog| catalog.read(cx).report())
            .is_some_and(|report| !report.agent_tools)
        {
            return None;
        }
        let settings = self.settings.read(cx);
        let mut seen = HashSet::new();
        let mut destinations = Vec::new();
        if workspace.project_access.run.as_ref() == Some(&run.id) {
            for (root, grant) in &workspace.project_access.grants {
                seen.insert(root.clone());
                destinations.push(Destination {
                    root: root.clone(),
                    title: grant.title.clone(),
                    granted: true,
                });
            }
        }
        for project in settings
            .saved_projects()
            .iter()
            .filter(|project| !project.archived)
        {
            for root in project.checkouts() {
                if root == &workspace.root
                    || workspace.main_worktree.as_ref() == Some(root)
                    || !seen.insert(root.clone())
                {
                    continue;
                }
                let title = if project.repositories.len() == 1 {
                    project.name.clone()
                } else {
                    format!(
                        "{} / {}",
                        project.name,
                        root.file_name()
                            .unwrap_or(root.as_os_str())
                            .to_string_lossy()
                    )
                };
                destinations.push(Destination {
                    root: root.clone(),
                    title,
                    granted: false,
                });
            }
        }
        if destinations.is_empty() {
            return None;
        }
        destinations.sort_by(|left, right| {
            left.title
                .cmp(&right.title)
                .then(left.root.cmp(&right.root))
        });
        let mut title_counts = HashMap::new();
        for destination in &destinations {
            *title_counts.entry(destination.title.clone()).or_insert(0) += 1;
        }
        let view = cx.weak_entity();
        let thread = thread.id.clone();
        let run = run.id.clone();
        Some(
            control!(
                "Project access",
                Button::new("project-access")
                    .small()
                    .compact()
                    .ghost()
                    .label("Project access")
                    .dropdown_caret(true)
                    .disabled(workspace.project_access.registering)
                    .tooltip(
                        "Allow this run to discover a repository and launch a conversation there"
                    )
                    .dropdown_menu_with_anchor(Corner::BottomRight, move |mut menu, _, _| {
                        for destination in &destinations {
                            let Destination {
                                root,
                                title,
                                granted,
                            } = destination;
                            let action = if *granted { "Revoke" } else { "Allow" };
                            let mut label = format!("{action} {title}");
                            if title_counts[title] > 1 {
                                label.push_str(&format!(" ({})", root.display()));
                            }
                            let (view, thread, run) = (view.clone(), thread.clone(), run.clone());
                            let root = root.clone();
                            let title = (!*granted).then(|| title.clone());
                            menu = menu.item(
                                PopupMenuItem::element(move |_, _| {
                                    control!(label.clone(), div().child(label.clone()))
                                })
                                .on_click(move |_, _, cx| {
                                    let _ = view.update(cx, |view, cx| {
                                        view.change_project_access(
                                            thread.clone(),
                                            run.clone(),
                                            root.clone(),
                                            title.clone(),
                                            cx,
                                        );
                                    });
                                }),
                            );
                        }
                        menu
                    })
            )
            .flex_shrink_0(),
        )
    }

    fn change_project_access(
        &mut self,
        thread: ThreadId,
        run: RunId,
        root: PathBuf,
        title: Option<String>,
        cx: &mut Context<Self>,
    ) {
        let Some(workspace) = self.workspaces.get_mut(&thread) else {
            return;
        };
        if workspace.project_access.registering {
            return;
        }
        let Some(title) = title else {
            let result = self.set_project_access(&thread, &run, &root, None, cx);
            self.report_project_access(&thread, result, cx);
            return;
        };
        workspace.project_access.registering = true;
        cx.notify();

        let runtime = self.runtime.clone();
        let checkout = root.clone();
        let registration = cx.background_spawn(async move { runtime.open_project(checkout) });
        cx.spawn(async move |view, cx| {
            let result = registration.await;
            let _ = view.update(cx, |view, cx| {
                let Some(workspace) = view.workspaces.get_mut(&thread) else {
                    return;
                };
                workspace.project_access.registering = false;
                let result = result.and_then(|project| {
                    view.set_project_access(&thread, &run, &root, Some((title, project)), cx)
                });
                view.report_project_access(&thread, result, cx);
            });
        })
        .detach();
    }

    fn report_project_access(
        &mut self,
        thread: &ThreadId,
        result: huggler::Result<()>,
        cx: &mut Context<Self>,
    ) {
        match result {
            Ok(()) => cx.notify(),
            Err(error) => self.record_error(Some(thread), error.to_string(), None, cx),
        }
    }

    fn set_project_access(
        &mut self,
        thread: &ThreadId,
        run: &RunId,
        root: &Path,
        grant: Option<(String, Project)>,
        cx: &App,
    ) -> huggler::Result<()> {
        let foreground = self.runtime.detail(thread, None, "", 1)?.foreground_run;
        if !foreground
            .is_some_and(|foreground| foreground.id == *run && !foreground.status.terminal())
        {
            return Err(huggler::Error::Invalid("The run has already ended.".into()));
        }
        let access = &mut self
            .workspaces
            .get_mut(thread)
            .ok_or(huggler::Error::Closed)?
            .project_access;
        if access.run.as_ref() != Some(run) {
            access.run = Some(run.clone());
            access.grants.clear();
        }
        let Some((title, project)) = grant else {
            if let Some(grant) = access.grants.get(root) {
                self.runtime
                    .set_agent_project_access(run, &grant.project, None)?;
                access.grants.remove(root);
            }
            return Ok(());
        };
        if !self
            .settings
            .read(cx)
            .saved_projects()
            .iter()
            .any(|project| {
                !project.archived && project.checkouts().any(|checkout| checkout == root)
            })
        {
            return Err(huggler::Error::Invalid(
                "The repository is no longer in an active project.".into(),
            ));
        }
        if project.root != root {
            return Err(huggler::Error::Invalid(
                "The saved Git checkout has moved.".into(),
            ));
        }
        self.runtime.set_agent_project_access(
            run,
            &project.id,
            Some(&AgentProjectAccess {
                title: title.clone(),
                can_launch: true,
                ..Default::default()
            }),
        )?;
        access.grants.insert(
            root.to_owned(),
            ProjectGrant {
                title,
                project: project.id,
            },
        );
        Ok(())
    }
}
