use super::*;
use crate::github::{github_api_origin, github_authorization};
use serde::Deserialize;
use std::{
    collections::{BTreeMap, BTreeSet},
    time::Duration,
};

#[derive(Default)]
pub(super) struct Overview {
    thread: Option<ThreadId>,
    branches: Vec<(PathBuf, CheckoutRef)>,
    repositories: Option<Result<Vec<RepositoryPullRequests>, String>>,
    task: Option<Task<()>>,
}

#[derive(PartialEq)]
enum CheckoutRef {
    Branch(String),
    Detached(String),
}

#[derive(PartialEq)]
struct RepositoryPullRequests {
    name: String,
    requests: Vec<PullRequest>,
    load_failed: bool,
}

#[derive(Deserialize, PartialEq)]
struct PullRequest {
    number: u64,
    title: String,
    state: String,
    draft: bool,
    merged_at: Option<String>,
    additions: Option<u64>,
    deletions: Option<u64>,
    head: Option<PullRequestHead>,
    #[serde(skip)]
    checks: CheckSummary,
}

#[derive(Deserialize, PartialEq)]
struct PullRequestHead {
    sha: String,
}

#[derive(Clone, Copy, Default, PartialEq)]
struct CheckSummary {
    passed: usize,
    total: usize,
    failed: bool,
}

#[derive(Deserialize)]
struct CheckRuns {
    check_runs: Vec<CheckRun>,
}

#[derive(Deserialize)]
struct CheckRun {
    conclusion: Option<String>,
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

#[derive(Default)]
struct RepositoryScope {
    heads: BTreeSet<String>,
    numbers: BTreeSet<u64>,
}

fn conversation_references(
    runtime: &Huggler,
    thread: &ThreadId,
) -> huggler::Result<Vec<pull_requests::Reference>> {
    let mut references = HashSet::new();
    let mut before = None;
    loop {
        let page = runtime
            .detail(thread, before.as_ref(), "https://github.com/", 100)?
            .history;
        for item in page.messages {
            let (preview, truncated) = item
                .files
                .as_ref()
                .map_or((item.message.text.as_str(), item.truncated), |files| {
                    (files.caption.as_str(), files.truncated)
                });
            let full = truncated
                .then(|| runtime.read_message_body(thread, &item.message.id))
                .transpose()?;
            references.extend(pull_requests::explicit_references(
                full.as_deref().unwrap_or(preview),
            ));
        }
        before = page.older;
        if before.is_none() {
            return Ok(references.into_iter().collect());
        }
    }
}

async fn branch_pull_requests(
    client: &reqwest::Client,
    authorization: &str,
    repository: &str,
    head: &str,
) -> anyhow::Result<Vec<PullRequest>> {
    let url = format!("{}/repos/{repository}/pulls", github_api_origin());
    let mut requests = Vec::new();
    for page in 1.. {
        let response = client
            .get(&url)
            .header(reqwest::header::AUTHORIZATION, authorization)
            .query(&[
                ("state", "all"),
                ("head", head),
                ("per_page", "100"),
                ("page", &page.to_string()),
            ])
            .send()
            .await?
            .error_for_status()?;
        let has_next = has_next_page(&response);
        let mut items = serde_json::from_slice::<Vec<PullRequest>>(&response.bytes().await?)?;
        requests.append(&mut items);
        if !has_next {
            break;
        }
    }
    Ok(requests)
}

fn has_next_page(response: &reqwest::Response) -> bool {
    response
        .headers()
        .get(reqwest::header::LINK)
        .and_then(|link| link.to_str().ok())
        .is_some_and(|link| link.contains("rel=\"next\""))
}

async fn pull_request_detail(
    client: &reqwest::Client,
    authorization: &str,
    repository_url: &str,
    number: u64,
) -> anyhow::Result<PullRequest> {
    let response = client
        .get(format!("{repository_url}/pulls/{number}"))
        .header(reqwest::header::AUTHORIZATION, authorization)
        .send()
        .await?
        .error_for_status()?;
    let pr = serde_json::from_slice::<PullRequest>(&response.bytes().await?)?;
    anyhow::ensure!(pr.number == number);
    Ok(pr)
}

async fn pull_request_checks(
    client: &reqwest::Client,
    authorization: &str,
    repository_url: &str,
    head: &PullRequestHead,
) -> anyhow::Result<CheckSummary> {
    anyhow::ensure!(head.sha.len() == 40 && head.sha.bytes().all(|byte| byte.is_ascii_hexdigit()));
    let url = format!("{repository_url}/commits/{}/check-runs", head.sha);
    let mut summary = CheckSummary::default();
    for page in 1.. {
        let response = client
            .get(&url)
            .header(reqwest::header::AUTHORIZATION, authorization)
            .query(&[
                ("filter", "latest"),
                ("per_page", "100"),
                ("page", &page.to_string()),
            ])
            .send()
            .await?
            .error_for_status()?;
        let has_next = has_next_page(&response);
        let runs = serde_json::from_slice::<CheckRuns>(&response.bytes().await?)?;
        summary.total += runs.check_runs.len();
        for run in runs.check_runs {
            match run.conclusion.as_deref() {
                Some("success") => summary.passed += 1,
                Some("failure" | "timed_out" | "action_required" | "startup_failure") => {
                    summary.failed = true;
                }
                _ => {}
            }
        }
        if !has_next {
            break;
        }
    }
    Ok(summary)
}

async fn load_pull_requests(
    branches: Vec<git::GitHubBranch>,
    references: Vec<pull_requests::Reference>,
) -> anyhow::Result<Vec<RepositoryPullRequests>> {
    let mut repositories = BTreeMap::<String, RepositoryScope>::new();
    for branch in branches {
        let repository = format!("{}/{}", branch.owner, branch.repo).to_ascii_lowercase();
        repositories
            .entry(repository)
            .or_default()
            .heads
            .insert(format!("{}:{}", branch.owner, branch.head));
    }
    for reference in references {
        repositories
            .entry(reference.repository.to_ascii_lowercase())
            .or_default()
            .numbers
            .insert(reference.number);
    }
    if repositories.is_empty() {
        return Ok(Vec::new());
    }
    let authorization = github_authorization().await?;
    let client = reqwest::Client::builder()
        .user_agent("Bear")
        .redirect(reqwest::redirect::Policy::none())
        .timeout(Duration::from_secs(20))
        .build()?;
    let origin = github_api_origin();
    let mut jobs = tokio::task::JoinSet::new();
    for (name, scope) in repositories {
        let client = client.clone();
        let authorization = authorization.clone();
        let origin = origin.clone();
        jobs.spawn(async move {
            let mut requests = BTreeMap::new();
            let mut load_failed = false;
            for head in scope.heads {
                match branch_pull_requests(&client, &authorization, &name, &head).await {
                    Ok(items) => requests.extend(items.into_iter().map(|pr| (pr.number, pr))),
                    Err(_) => load_failed = true,
                }
            }
            let repository_url = format!("{origin}/repos/{name}");
            let numbers: BTreeSet<_> = scope
                .numbers
                .into_iter()
                .chain(requests.keys().copied())
                .collect();
            for number in numbers {
                match pull_request_detail(&client, &authorization, &repository_url, number).await {
                    Ok(pr) => {
                        requests.insert(number, pr);
                    }
                    Err(_) if !requests.contains_key(&number) => load_failed = true,
                    Err(_) => {}
                }
            }
            let mut checks_by_head = BTreeMap::new();
            for pr in requests.values_mut() {
                if let Some(head) = &pr.head {
                    if !checks_by_head.contains_key(&head.sha) {
                        let checks =
                            pull_request_checks(&client, &authorization, &repository_url, head)
                                .await
                                .unwrap_or_default();
                        checks_by_head.insert(head.sha.clone(), checks);
                    }
                    pr.checks = checks_by_head[&head.sha];
                }
            }
            RepositoryPullRequests {
                name,
                requests: requests.into_values().rev().collect(),
                load_failed,
            }
        });
    }
    let mut results = Vec::new();
    while let Some(result) = jobs.join_next().await {
        let repo = result?;
        if repo.load_failed || !repo.requests.is_empty() {
            results.push(repo);
        }
    }
    results.sort_unstable_by(|a, b| a.name.cmp(&b.name));
    Ok(results)
}

fn pull_request_row(repository: &str, pr: &PullRequest, cx: &App) -> impl IntoElement {
    let (added, removed, _) = crate::changes::change_colors(cx);
    let state = pr.state_label();
    let muted = cx.theme().muted_foreground;
    let icon_color = match state {
        "Open" => added,
        "Closed" => removed,
        _ => muted,
    };
    let title = format!("#{} {}", pr.number, pr.title);
    let mut tooltip = format!("{title} · {state}");
    let url = pull_requests::Reference {
        repository: repository.to_owned(),
        number: pr.number,
    }
    .url();
    let stats = h_flex()
        .gap_2()
        .child(div().child(format!("#{}", pr.number)))
        .when_some(
            pr.additions.zip(pr.deletions),
            |stats, (additions, deletions)| {
                stats.child(
                    h_flex()
                        .gap_1()
                        .child(div().text_color(added).child(format!("+{additions}")))
                        .child(div().text_color(removed).child(format!("−{deletions}"))),
                )
            },
        );
    let mut metadata = h_flex()
        .w_full()
        .justify_between()
        .gap_2()
        .text_xs()
        .text_color(muted)
        .child(stats);
    let CheckSummary {
        passed,
        total,
        failed,
    } = pr.checks;
    if total > 0 {
        tooltip.push_str(&format!(" · {passed} of {total} checks passed"));
        let color = if failed {
            removed
        } else if passed == total {
            added
        } else {
            muted
        };
        metadata = metadata.child(
            h_flex()
                .flex_shrink_0()
                .gap_1()
                .child(div().size(px(5.)).rounded_full().bg(color))
                .child(div().child(format!("{passed}/{total}"))),
        );
    }
    let mut button = Button::new(("overview-pr", pr.number as usize))
        .ghost()
        .small()
        .h_auto()
        .px_2()
        .py_1()
        .w_full()
        .flex_col()
        .cursor_pointer()
        .tooltip(tooltip)
        .child(
            h_flex()
                .w_full()
                .min_w_0()
                .items_start()
                .gap_2()
                .child(
                    Icon::default()
                        .path("icons/pull-request.svg")
                        .small()
                        .mt_0p5()
                        .flex_shrink_0()
                        .text_color(icon_color),
                )
                .child(
                    v_flex()
                        .flex_1()
                        .min_w_0()
                        .child(label(pr.title.clone()).w_full().truncate())
                        .child(metadata),
                ),
        )
        .on_click(move |_, _, cx| pull_requests::open_link(&url, cx));
    // Stretch Button's inner label container across the row.
    button.style().align_items = Some(AlignItems::Stretch);
    control!(title, button)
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
        let runtime = self.runtime.clone();
        self.overview.task = Some(cx.spawn(async move |view, cx| {
            let mut history_sequence = None;
            let mut references = Vec::new();
            loop {
                let Ok(Some((checkouts, sequence))) = view.update(cx, |view, cx| {
                    if view.overview.thread.as_ref() != Some(&id) {
                        return None;
                    }
                    let workspace = view.workspaces.get(&id)?;
                    let thread = view.current.as_ref().filter(|thread| thread.id == id)?;
                    let mut checkouts = workspace
                        .changes
                        .read(cx)
                        .repo_checkouts()
                        .collect::<Vec<_>>();
                    checkouts.sort_unstable();
                    checkouts.dedup();
                    Some((checkouts, thread.history.sequence))
                }) else {
                    break;
                };
                let refresh_history =
                    (history_sequence != Some(sequence)).then(|| (runtime.clone(), id.clone()));
                let (branches, github_branches, new_references) = background
                    .spawn(async move {
                        let github_branches = checkouts
                            .iter()
                            .filter_map(|root| {
                                let branch = git::github_branch(root).ok()?;
                                let default = branch.cached_default_branch(root);
                                let base = branch.configured_pr_base(root).ok().flatten();
                                Some(match base.as_deref().or(default.as_deref()) {
                                    Some(base) => {
                                        branch.pr_head(default.as_deref().unwrap_or(base), base)
                                    }
                                    None => branch,
                                })
                            })
                            .collect();
                        let branches = checkouts
                            .into_iter()
                            .filter_map(|root| {
                                let branch = git::checkout_branch(&root)
                                    .map(CheckoutRef::Branch)
                                    .or_else(|| {
                                    git::worktree_head(&root).ok().map(CheckoutRef::Detached)
                                })?;
                                Some((root, branch))
                            })
                            .collect::<Vec<_>>();
                        let references = refresh_history.and_then(|(runtime, thread)| {
                            conversation_references(&runtime, &thread).ok()
                        });
                        (branches, github_branches, references)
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
                if let Some(new_references) = new_references {
                    references = new_references;
                    history_sequence = Some(sequence);
                }
                let job = pull_requests::AbortOnDrop(
                    executor.spawn(load_pull_requests(github_branches, references.clone())),
                );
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
        window: &mut Window,
        cx: &mut Context<Self>,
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
        let mut details = panel_frame(v_flex(), cx).px_2().py_1p5().gap_0p5().child(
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
            details =
                details.children(self.overview.branches.iter().map(|(root, checkout_ref)| {
                    let (value, title) = match checkout_ref {
                        CheckoutRef::Branch(branch) => (branch, branch.clone()),
                        CheckoutRef::Detached(head) => (
                            head,
                            format!(
                                "Detached HEAD ({})",
                                head.chars().take(7).collect::<String>()
                            ),
                        ),
                    };
                    let tooltip = value.clone();
                    let title = if root == &workspace.root {
                        title
                    } else {
                        let repository = root.strip_prefix(&workspace.root).unwrap_or(root);
                        format!("{} · {title}", repository.display())
                    };
                    h_flex()
                        .id(SharedString::from(format!(
                            "overview-ref-{}",
                            root.display()
                        )))
                        .gap_2()
                        .child(
                            label(title)
                                .id("ref-label")
                                .flex_1()
                                .min_w_0()
                                .truncate()
                                .tooltip(move |window, cx| {
                                    gpui_component::tooltip::Tooltip::new(tooltip.clone())
                                        .build(window, cx)
                                }),
                        )
                        .when(matches!(checkout_ref, CheckoutRef::Branch(_)), |row| {
                            let branch = value.clone();
                            let copied_at = window.use_keyed_state(
                                SharedString::from(format!(
                                    "overview-copy-{}-{}-{branch}",
                                    thread.id.0,
                                    root.display()
                                )),
                                cx,
                                |_, _| None::<std::time::Instant>,
                            );
                            let feedback = Duration::from_secs(2);
                            let copied =
                                copied_at.read(cx).is_some_and(|at| at.elapsed() < feedback);
                            row.child(control!(
                                "Copy branch",
                                Button::new("overview-copy-branch")
                                    .ghost()
                                    .small()
                                    .compact()
                                    .icon(if copied {
                                        IconName::Check
                                    } else {
                                        IconName::Copy
                                    })
                                    .when(content_width >= px(250.), |button| button
                                        .label("Copy branch"))
                                    .tooltip(if copied { "Copied" } else { "Copy branch" })
                                    .on_click(cx.listener(move |_, _, _, cx| {
                                        cx.write_to_clipboard(ClipboardItem::new_string(
                                            branch.clone(),
                                        ));
                                        copied_at.update(cx, |at, _| {
                                            *at = Some(std::time::Instant::now())
                                        });
                                        cx.notify();
                                        cx.spawn(async move |view, cx| {
                                            cx.background_executor().timer(feedback).await;
                                            let _ = view.update(cx, |_, cx| cx.notify());
                                        })
                                        .detach();
                                    }))
                            ))
                        })
                }));
        }
        let checkout = v_flex()
            .w_full()
            .flex_shrink_0()
            .gap_2()
            .child(
                h_flex()
                    .gap_2()
                    .child(heading(name).flex_1().min_w_0().truncate())
                    .child(self.workspace_launcher(&workspace.root, cx)),
            )
            .child(details);
        let prs = section(section_heading("Pull requests"), cx).child(
            match self.overview.repositories.as_ref().filter(|_| current) {
                None => hint("Loading pull requests…", cx),
                Some(Err(error)) => hint(error.clone(), cx),
                Some(Ok(repos)) if repos.is_empty() => {
                    hint("No pull requests for this conversation", cx)
                }
                Some(Ok(repos)) => {
                    v_flex()
                        .gap_2()
                        .children(repos.iter().enumerate().map(|(index, repo)| {
                            div().id(("overview-repo", index)).child(
                                v_flex()
                                    .gap_0p5()
                                    .child(hint(repo.name.clone(), cx).min_w_0())
                                    .when(repo.load_failed, |section| {
                                        section.child(hint(
                                            "Some pull requests could not be loaded.",
                                            cx,
                                        ))
                                    })
                                    .children(
                                        repo.requests
                                            .iter()
                                            .map(|pr| pull_request_row(&repo.name, pr, cx)),
                                    ),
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
                    .child(prs),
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

    #[cfg(target_os = "macos")]
    fn launch_project_action(
        &mut self,
        thread: &ThreadId,
        action: &crate::settings::projects::ProjectAction,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self
            .current
            .as_ref()
            .is_none_or(|current| current.id != *thread)
        {
            return;
        }
        if !action.command.trim().is_empty() && !action.command.contains('\0') {
            self.open_terminal(
                thread,
                super::terminal_pane::TerminalLaunch::Action {
                    name: &action.name,
                    command: &action.command,
                },
                window,
                cx,
            );
        }
    }
}
