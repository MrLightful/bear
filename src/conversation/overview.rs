use super::*;
use crate::github::{github_api_origin, github_authorization};
use huggler::RunStatus;
use serde::Deserialize;
use std::time::Duration;

#[derive(Default)]
pub(super) struct Overview {
    thread: Option<ThreadId>,
    branches: Vec<(PathBuf, String)>,
    repositories: Option<Result<Vec<RepositoryPullRequests>, String>>,
    task: Option<Task<()>>,
}

#[derive(PartialEq)]
struct RepositoryPullRequests {
    name: String,
    requests: Result<Vec<PullRequest>, String>,
}

#[derive(Deserialize, PartialEq)]
struct PullRequest {
    number: u64,
    title: String,
    state: String,
    draft: bool,
    merged_at: Option<String>,
}

impl PullRequest {
    fn state_label(&self) -> &str {
        if self.merged_at.is_some() {
            "Merged"
        } else if self.state == "closed" {
            "Closed"
        } else if self.draft {
            "Draft"
        } else {
            "Open"
        }
    }
}

async fn repository_pull_requests(
    client: &reqwest::Client,
    authorization: &str,
    repository: &str,
) -> anyhow::Result<Vec<PullRequest>> {
    let url = format!("{}/repos/{repository}/pulls", github_api_origin());
    let mut requests = Vec::new();
    for page in 1.. {
        let response = client
            .get(&url)
            .header(reqwest::header::AUTHORIZATION, authorization)
            .query(&[
                ("state", "all"),
                ("per_page", "100"),
                ("page", &page.to_string()),
            ])
            .send()
            .await?
            .error_for_status()?;
        let has_next = response
            .headers()
            .get(reqwest::header::LINK)
            .is_some_and(|link| {
                link.to_str()
                    .is_ok_and(|link| link.contains("rel=\"next\""))
            });
        let mut items = serde_json::from_slice::<Vec<PullRequest>>(&response.bytes().await?)?;
        requests.append(&mut items);
        if !has_next {
            break;
        }
    }
    Ok(requests)
}

async fn load_pull_requests(
    repositories: Vec<String>,
) -> anyhow::Result<Vec<RepositoryPullRequests>> {
    if repositories.is_empty() {
        return Ok(Vec::new());
    }
    let authorization = github_authorization().await?;
    let client = reqwest::Client::builder()
        .user_agent("Bear")
        .redirect(reqwest::redirect::Policy::none())
        .timeout(Duration::from_secs(20))
        .build()?;
    let mut jobs = tokio::task::JoinSet::new();
    for name in repositories {
        let client = client.clone();
        let authorization = authorization.clone();
        jobs.spawn(async move {
            let requests = repository_pull_requests(&client, &authorization, &name)
                .await
                .map_err(|_| "Could not load pull requests from GitHub.".to_owned());
            RepositoryPullRequests { name, requests }
        });
    }
    let mut results = Vec::new();
    while let Some(result) = jobs.join_next().await {
        results.push(result?);
    }
    results.sort_unstable_by(|a, b| a.name.cmp(&b.name));
    Ok(results)
}

fn section_heading(title: &'static str) -> Div {
    h_flex()
        .min_h_6()
        .gap_2()
        .child(crate::ui::section_title(title))
}

fn section(header: Div, cx: &App) -> Div {
    v_flex()
        .w_full()
        .flex_shrink_0()
        .gap_1()
        .border_t_1()
        .border_color(cx.theme().sidebar_border)
        .pt_2()
        .child(header)
}

fn run_label(status: RunStatus) -> Option<&'static str> {
    match status {
        RunStatus::Starting => Some("Starting"),
        RunStatus::Running => Some("Running"),
        RunStatus::Waiting => Some("Waiting"),
        _ => None,
    }
}

impl Desktop {
    fn overview_project<'a>(
        &self,
        thread: &ThreadId,
        cx: &'a App,
    ) -> Option<&'a crate::settings::projects::SavedProject> {
        let workspace = &self.workspaces[thread];
        self.conversation_project(thread, cx).or_else(|| {
            self.settings
                .read(cx)
                .workspace_project(&workspace.root, workspace.main_worktree.as_deref())
        })
    }

    pub(super) fn sync_overview(&mut self, visible: bool, cx: &mut Context<Self>) {
        let id = self
            .current
            .as_ref()
            .filter(|_| visible)
            .map(|thread| &thread.id);
        if self.overview.thread.as_ref() == id {
            return;
        }
        let id = id.cloned();
        self.overview = Overview {
            thread: id.clone(),
            ..Default::default()
        };
        let Some(id) = id else { return };
        let executor = self.executor.clone();
        let background = cx.background_executor().clone();
        self.overview.task = Some(cx.spawn(async move |view, cx| {
            loop {
                let Ok(Some((checkouts, repository_roots))) = view.update(cx, |view, cx| {
                    if view.overview.thread.as_ref() != Some(&id) {
                        return None;
                    }
                    let workspace = view.workspaces.get(&id)?;
                    let mut checkouts = workspace
                        .changes
                        .read(cx)
                        .repo_checkouts()
                        .collect::<Vec<_>>();
                    checkouts.sort_unstable();
                    checkouts.dedup();
                    let mut repository_roots = checkouts.clone();
                    if let Some(project) = view.overview_project(&id, cx) {
                        repository_roots.extend(project.repositories.iter().cloned());
                    }
                    Some((checkouts, repository_roots))
                }) else {
                    break;
                };
                let (branches, repositories) = background
                    .spawn(async move {
                        let branches = checkouts
                            .into_iter()
                            .filter_map(|root| {
                                let branch = git::checkout_branch(&root).or_else(|| {
                                    git::worktree_head(&root).ok().map(|head| {
                                        format!(
                                            "Detached HEAD ({})",
                                            head.chars().take(7).collect::<String>()
                                        )
                                    })
                                })?;
                                Some((root, branch))
                            })
                            .collect::<Vec<_>>();
                        let repositories = pull_requests::github_repositories(&repository_roots)
                            .map(|(_, repository)| repository)
                            .collect::<Vec<_>>();
                        (branches, repositories)
                    })
                    .await;
                if view
                    .update(cx, |view, cx| {
                        if view.overview.branches != branches {
                            view.overview.branches = branches;
                            cx.notify();
                        }
                    })
                    .is_err()
                {
                    break;
                }
                let job =
                    pull_requests::AbortOnDrop(executor.spawn(load_pull_requests(repositories)));
                let result = job
                    .result()
                    .await
                    .map_err(|_| "Could not load pull requests.".to_owned())
                    .and_then(|result| result.map_err(|error| error.to_string()));
                if view
                    .update(cx, |view, cx| {
                        if view.overview.repositories.as_ref() != Some(&result) {
                            view.overview.repositories = Some(result);
                            cx.notify();
                        }
                    })
                    .is_err()
                {
                    break;
                }
                background.timer(Duration::from_secs(30)).await;
            }
        }));
    }

    pub(super) fn overview_panel(
        &self,
        thread: &ConversationDetail,
        content_width: Pixels,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let workspace = &self.workspaces[&thread.id];
        let project = self.overview_project(&thread.id, cx);
        let current = self.overview.thread.as_ref() == Some(&thread.id);
        let checkout_name = workspace
            .root
            .file_name()
            .unwrap_or(workspace.root.as_os_str())
            .to_string_lossy()
            .into_owned();
        let name = project.map_or_else(|| checkout_name.clone(), |project| project.name.clone());
        let path = workspace.root.display().to_string();
        let checkout_kind = match &workspace.main_worktree {
            Some(main) if main != &workspace.root => "Worktree",
            Some(_) => "Checkout",
            None => "Workspace",
        };
        let mut details = v_flex()
            .rounded_md()
            .bg(cx.theme().muted)
            .px_2()
            .py_1p5()
            .gap_0p5()
            .child(
                h_flex()
                    .id("overview-checkout-path")
                    .gap_2()
                    .child(Icon::new(IconName::Folder).xsmall().flex_shrink_0())
                    .child(label(checkout_name).flex_1().min_w_0().truncate())
                    .child(hint(checkout_kind, cx).flex_shrink_0())
                    .tooltip(move |window, cx| {
                        gpui_component::tooltip::Tooltip::new(path.clone()).build(window, cx)
                    }),
            );
        if current {
            details = details.children(self.overview.branches.iter().map(|(root, branch)| {
                let branch = if root == &workspace.root {
                    branch.clone()
                } else {
                    let repository = root.strip_prefix(&workspace.root).unwrap_or(root);
                    format!("{} · {branch}", repository.display())
                };
                h_flex()
                    .gap_2()
                    .child(label(branch).flex_1().min_w_0().truncate())
                    .child(hint("Branch", cx).flex_shrink_0())
            }));
        }
        let checkout = v_flex()
            .w_full()
            .flex_shrink_0()
            .gap_2()
            .child(heading(name).min_w_0().truncate())
            .child(details);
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
        processes.extend(workspace.terminal.running_rows(&thread.id, cx));
        let activity = section(section_heading("Background"), cx)
            .when(processes.is_empty(), |section| {
                section.child(hint("No active processes", cx))
            })
            .children(processes);

        let prs = section(section_heading("Pull requests"), cx).child(
            match self.overview.repositories.as_ref().filter(|_| current) {
                None => hint("Loading pull requests…", cx),
                Some(Err(error)) => hint(error.clone(), cx),
                Some(Ok(repos)) if repos.is_empty() => hint("No GitHub repositories", cx),
                Some(Ok(repos)) => {
                    v_flex()
                        .gap_2()
                        .children(repos.iter().enumerate().map(|(index, repo)| {
                            div().id(("overview-repo", index)).child(
                                v_flex()
                                    .gap_0p5()
                                    .child(hint(repo.name.clone(), cx).min_w_0())
                                    .child(match &repo.requests {
                                        Err(error) => hint(error.clone(), cx),
                                        Ok(prs) if prs.is_empty() => hint("No pull requests", cx),
                                        Ok(prs) => v_flex().children(prs.iter().map(|pr| {
                                            let title = format!("#{} {}", pr.number, pr.title);
                                            let url = pull_requests::Reference {
                                                repository: repo.name.clone(),
                                                number: pr.number,
                                            }
                                            .url();
                                            control!(
                                                title.clone(),
                                                Button::new(("overview-pr", pr.number as usize))
                                                    .ghost()
                                                    .small()
                                                    .compact()
                                                    .w_full()
                                                    .justify_start()
                                                    .tooltip(format!(
                                                        "{title} · {}",
                                                        pr.state_label()
                                                    ))
                                                    .child(
                                                        h_flex()
                                                            .flex_1()
                                                            .min_w_0()
                                                            .gap_2()
                                                            .justify_between()
                                                            .child(
                                                                label(title)
                                                                    .flex_1()
                                                                    .min_w_0()
                                                                    .truncate()
                                                            )
                                                            .child(
                                                                hint(
                                                                    pr.state_label().to_owned(),
                                                                    cx
                                                                )
                                                                .flex_shrink_0()
                                                            )
                                                    )
                                                    .on_click(move |_, _, cx| {
                                                        pull_requests::open_link(&url, cx)
                                                    })
                                            )
                                        })),
                                    }),
                            )
                        }))
                }
            },
        );
        v_flex()
            .id(SharedString::from(format!("overview-{}", thread.id.0)))
            .size_full()
            .overflow_y_scroll()
            .px_3()
            .py_2()
            .child(
                v_flex()
                    .w(content_width)
                    .flex_shrink_0()
                    .gap_3()
                    .child(checkout)
                    .map(|panel| {
                        #[cfg(target_os = "macos")]
                        let panel = panel.child(self.overview_actions(thread, cx));
                        panel
                    })
                    .child(prs)
                    .child(activity),
            )
    }

    #[cfg(target_os = "macos")]
    fn overview_actions(&self, thread: &ConversationDetail, cx: &Context<Self>) -> Div {
        let workspace = &self.workspaces[&thread.id];
        let project = self.overview_project(&thread.id, cx);
        let actions = project
            .map(|project| project.actions.as_slice())
            .unwrap_or_default();
        let root = project
            .map(|project| &project.id)
            .or(workspace.main_worktree.as_ref())
            .cloned();
        let header = section_heading("Actions").when_some(root, |header, root| {
            header.child(control!(
                "Configure project actions",
                Button::new("overview-configure")
                    .ghost()
                    .small()
                    .compact()
                    .size_6()
                    .p_0()
                    .icon(IconName::Settings)
                    .tooltip("Configure actions")
                    .on_click(cx.listener(move |view, _, window, cx| {
                        view.open_settings(
                            SettingsTarget::ProjectDetails(root.clone()),
                            window,
                            cx,
                        );
                    }))
            ))
        });
        section(header, cx)
            .when(actions.is_empty(), |section| {
                section.child(hint("No actions configured", cx))
            })
            .children(actions.iter().cloned().enumerate().map(|(index, action)| {
                let id = thread.id.clone();
                let name = action.name.clone();
                control!(
                    format!("Run {name}"),
                    Button::new(("overview-action", index))
                        .small()
                        .compact()
                        .ghost()
                        .w_full()
                        .justify_start()
                        .icon(Icon::default().path("icons/play.svg"))
                        .tooltip(format!("Run {name}"))
                        .child(label(name).min_w_0().truncate())
                        .on_click(cx.listener(move |view, _, window, cx| {
                            view.launch_project_action(&id, &action, window, cx);
                        }))
                )
            }))
    }
}
