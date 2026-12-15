use super::*;
use crate::github::{Action as PrAction, Checkout, Status};
use crate::open_in::OpenIn;
use anyhow::Context as _;
use gpui_component::menu::{DropdownMenu, PopupMenuItem};
use huggler::RunStatus;
use huggler::repository::github::{MergeMethod, PullRequestUpdate};
use std::time::Duration;

impl PrAction {
    fn label(self) -> &'static str {
        match self {
            Self::Create => "Create PR",
            Self::Resolve => "Resolve",
            Self::Fix => "Fix",
            Self::Update(PullRequestUpdate::Merge(_)) => "Merge",
            Self::Update(PullRequestUpdate::EnableAutoMerge(_)) => "Auto-merge",
            Self::Update(PullRequestUpdate::Enqueue) => "Queue merge",
            Self::View => "View PR",
            Self::Draft => "View draft",
            Self::AutoMergeEnabled => "Auto-merge on",
            Self::Queued => "Merge queued",
            Self::Merged => "Merged",
            Self::Closed => "PR closed",
        }
    }

    fn tooltip(self) -> &'static str {
        match self {
            Self::Create => "Queue a request to write and publish a pull request",
            Self::Resolve => "Ask this conversation to resolve merge conflicts",
            Self::Fix => "Ask this conversation to fix failed checks or address requested changes",
            Self::Update(PullRequestUpdate::Merge(_)) => "Review and merge the pull request",
            Self::Update(PullRequestUpdate::EnableAutoMerge(_)) => {
                "Merge automatically once GitHub’s requirements are met"
            }
            Self::Update(PullRequestUpdate::Enqueue) => {
                "Review and add the pull request to GitHub’s merge queue"
            }
            Self::View => "Open the pull request on GitHub",
            Self::Draft => "Open the draft pull request on GitHub",
            Self::AutoMergeEnabled => "Auto-merge is enabled. Open the pull request on GitHub.",
            Self::Queued => "The pull request is in GitHub’s merge queue. Open it on GitHub.",
            Self::Merged => "Open the merged pull request on GitHub",
            Self::Closed => "Open the closed pull request on GitHub",
        }
    }
}

impl Desktop {
    pub(super) fn workspace_launcher(&self, root: &Path, cx: &Context<Self>) -> Div {
        let view = cx.weak_entity();
        let path = root.display().to_string();
        let launcher = Button::new("open-project")
            .small()
            .compact()
            .ghost()
            .label("Open in")
            .dropdown_caret(true)
            .dropdown_menu_with_anchor(Corner::TopRight, move |mut menu, _, _| {
                for destination in OpenIn::OPTIONS {
                    let view = view.clone();
                    let name = destination.label();
                    menu = menu.item(
                        PopupMenuItem::element(move |_, _| {
                            control!(format!("Open workspace in {name}"), div().child(name))
                        })
                        .on_click(move |_, _, cx| {
                            let _ = view.update(cx, |view, cx| {
                                view.run_project_action(cx, move |root| {
                                    destination.open_workspace(&root)
                                });
                            });
                        }),
                    );
                }
                let path = path.clone();
                menu.separator().item(
                    PopupMenuItem::element(|_, _| {
                        control!("Copy checkout path", div().child("Copy checkout path"))
                    })
                    .on_click(move |_, _, cx| {
                        cx.write_to_clipboard(ClipboardItem::new_string(path.clone()));
                    }),
                )
            });
        control!("Open in", launcher).flex_shrink_0()
    }

    pub(super) fn pull_request_control(&self, cx: &Context<Self>) -> Option<impl IntoElement> {
        let thread = self.current.as_ref().unwrap();
        let busy = self.pull_request_busy(&thread.id);
        let action = match &self.pull_request {
            Some(status) => status.action()?,
            None => PrAction::Create,
        };
        let tooltip = match &self.pull_request {
            _ if busy => "Updating pull request…".into(),
            None => "Checking pull request status…".into(),
            Some(Status::Create {
                unavailable: Some(reason),
                ..
            }) => {
                format!("GitHub status is unavailable. {reason}")
            }
            _ => action.tooltip().into(),
        };
        let label = if busy {
            "Updating PR…"
        } else if self.pull_request.is_none() {
            "Checking PR…"
        } else {
            action.label()
        };
        let button = Button::new("pull-request-action")
            .small()
            .label(label)
            .tooltip(tooltip)
            .disabled(busy || self.pull_request.is_none());
        let button = if let Some(Status::Multiple(requests)) = &self.pull_request {
            let requests = requests.clone();
            button
                .dropdown_menu_with_anchor(Corner::TopRight, move |mut menu, _, _| {
                    for pr in &requests {
                        let url = pr.url().to_owned();
                        menu = menu.item(
                            PopupMenuItem::new(format!(
                                "{} #{} → {}",
                                pr.repository(),
                                pr.number(),
                                pr.base_branch(),
                            ))
                            .on_click(move |_, _, cx| cx.open_url(&url)),
                        );
                    }
                    menu
                })
                .into_any_element()
        } else {
            button
                .on_click(cx.listener(move |view, _, window, cx| {
                    view.activate_pull_request(action, window, cx);
                }))
                .into_any_element()
        };
        Some(control!(label, button))
    }

    // The consumer owns the policy; dispatch revalidates eligibility in the store.
    pub(super) fn watch_merged_prs(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let runtime = self.runtime.clone();
        let executor = self.executor.clone();
        let background = cx.background_executor().clone();
        self.merged_pr_watch = Some(cx.spawn_in(window, async move |view, cx| {
            loop {
                let candidates = view.update(cx, |view, cx| {
                    if !view.settings.read(cx).preferences().auto_settle_merged_prs {
                        return Vec::new();
                    }
                    view.threads
                        .iter()
                        .filter(|thread| {
                            eligible_for_auto_settlement(thread, view.stash.contains(&thread.id))
                        })
                        .map(|thread| thread.id.clone())
                        .collect::<Vec<_>>()
                });
                let Ok(candidates) = candidates else { break };
                for id in candidates {
                    let runtime = runtime.clone();
                    let target = id.clone();
                    let checked_sequence = executor
                        .spawn(async move {
                            let Ok(thread) = runtime.detail(&target, None, "", 1) else {
                                return None;
                            };
                            let Ok(root) = runtime.thread_checkout(&target) else {
                                return None;
                            };
                            let sequence = thread.history.sequence;
                            let checkout = Checkout {
                                runtime,
                                thread: Some(target),
                                root,
                            };
                            checkout
                                .current_merged_pr()
                                .await
                                .map(|(tip, pr)| (sequence, tip, pr))
                        })
                        .await
                        .unwrap_or(None);
                    if let Some((sequence, tip, pr)) = checked_sequence
                        && view
                            .update_in(cx, |view, window, cx| {
                                if view.settings.read(cx).preferences().auto_settle_merged_prs
                                    && view.threads.iter().any(|thread| {
                                        thread.id == id
                                            && eligible_for_auto_settlement(
                                                thread,
                                                view.stash.contains(&id),
                                            )
                                    })
                                    && view
                                        .runtime
                                        .detail(&id, None, "", 1)
                                        .is_ok_and(|thread| thread.history.sequence == sequence)
                                {
                                    view.dispatch_archive_action(
                                        id,
                                        Action::ArchiveConversation {
                                            merged_tip: Some(tip),
                                        },
                                        Some(archive::PullRequestLink::from(&pr)),
                                        window,
                                        cx,
                                    );
                                }
                            })
                            .is_err()
                    {
                        return;
                    }
                }
                background.timer(Duration::from_secs(60)).await;
            }
        }));
    }

    pub(super) fn watch_pull_request(&mut self, cx: &mut Context<Self>) {
        self.pull_request_repositories.clear();
        let Some(thread) = &self.current else { return };
        let id = thread.id.clone();
        let checkout = self.pull_request_checkout(&id);
        let roots = self.workspaces[&id]
            .changes
            .read(cx)
            .repo_checkouts()
            .collect::<Vec<_>>();
        let executor = self.executor.clone();
        let background = cx.background_executor().clone();
        self.pull_request_watch = Some(cx.spawn(async move |view, cx| {
            loop {
                let scan_roots = roots.clone();
                let repositories = executor
                    .spawn_blocking(move || {
                        pull_requests::github_repositories(&scan_roots)
                            .map(|(_, repository)| repository)
                            .collect()
                    })
                    .await
                    .unwrap_or_default();
                if !matches!(
                    view.update(cx, |view, cx| {
                        if view.current.as_ref().is_none_or(|thread| thread.id != id) {
                            return false;
                        }
                        if view.pull_request_repositories != repositories {
                            view.pull_request_repositories = repositories;
                            cx.notify();
                        }
                        true
                    }),
                    Ok(true)
                ) {
                    break;
                }

                let read = checkout.clone();
                let status = executor
                    .spawn(async move { read.status().await })
                    .await
                    .unwrap_or(Status::Hidden);
                let still_selected = view.update(cx, |view, cx| {
                    if view.current.as_ref().is_none_or(|thread| thread.id != id) {
                        return false;
                    }
                    view.pull_request = Some(status);
                    cx.notify();
                    true
                });
                if !matches!(still_selected, Ok(true)) {
                    break;
                }
                background.timer(Duration::from_secs(20)).await;
            }
        }));
    }

    pub(super) fn pull_request_checkout(&self, id: &ThreadId) -> Checkout {
        Checkout {
            runtime: self.runtime.clone(),
            thread: Some(id.clone()),
            root: self.workspaces[id].root.clone(),
        }
    }

    fn pull_request_busy(&self, id: &ThreadId) -> bool {
        let root = &self.workspaces[id].root;
        self.pull_request_action
            .iter()
            .any(|active| &self.workspaces[active].root == root)
    }

    fn activate_pull_request(
        &mut self,
        action: PrAction,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(thread) = &self.current else { return };
        let Some(status) = &self.pull_request else {
            return;
        };
        if self.pull_request_busy(&thread.id) || status.action() != Some(action) {
            return;
        }
        match (status, action) {
            (Status::Create { branch, .. }, PrAction::Create) => {
                let id = thread.id.clone();
                let result = (|| {
                    let action = crate::github::create_request(&self.workspaces[&id].root, branch)?;
                    let receipt = self.runtime.dispatch(Command {
                        id: CommandId(Uuid::new_v4().to_string()),
                        thread_id: id.clone(),
                        action,
                    })?;
                    receipt.run_id.context("Create PR did not enqueue a turn")
                })();
                match result {
                    Ok(run) => {
                        self.pull_request_action.insert(id.clone());
                        cx.notify();
                        let runtime = self.runtime.clone();
                        let job = self.executor.spawn({
                            let id = id.clone();
                            async move { runtime.wait(&id, &run).await }
                        });
                        cx.spawn(async move |view, cx| {
                            let result = job
                                .await
                                .context("Wait for the queued pull request")
                                .and_then(|result| result.map(|_| ()).map_err(Into::into));
                            let _ = view.update(cx, |view, cx| {
                                if let Some(workspace) = view.workspaces.get(&id) {
                                    workspace.refresh_after_checkout_update(view.workspace_tab, cx);
                                }
                                view.finish_pull_request_action(id, Some(result), cx);
                            });
                        })
                        .detach();
                    }
                    Err(error) => self.finish_pull_request_action(id, Some(Err(error)), cx),
                }
            }
            (Status::Conflicts | Status::Found { .. }, PrAction::Resolve | PrAction::Fix) => {
                self.handoff_pull_request(action, status.clone(), cx);
            }
            (Status::Found { branch, pr, .. }, PrAction::Update(update)) => {
                let branch = branch.clone();
                let pr = pr.clone();
                let target = format!(
                    "{} #{} into {}",
                    pr.repository(),
                    pr.number(),
                    pr.base_branch(),
                );
                let (title, button, method) = match update {
                    PullRequestUpdate::Merge(method) => {
                        ("Merge pull request?", "Merge", Some(method))
                    }
                    PullRequestUpdate::EnableAutoMerge(method) => {
                        ("Enable auto-merge?", "Enable auto-merge", method)
                    }
                    PullRequestUpdate::Enqueue => {
                        ("Add pull request to the merge queue?", "Queue merge", None)
                    }
                };
                let detail = match method {
                    Some(method) => {
                        let description = match method {
                            MergeMethod::Merge => "Create a merge commit",
                            MergeMethod::Squash => "Squash and merge",
                            MergeMethod::Rebase => "Rebase and merge",
                        };
                        format!("{description}. {target}.")
                    }
                    None => target,
                };
                let id = thread.id.clone();
                let checkout = self.pull_request_checkout(&id);
                let executor = self.executor.clone();
                self.pull_request_action.insert(id.clone());
                cx.notify();
                #[cfg(all(feature = "qualification", target_os = "macos"))]
                let scripted = crate::qualification::take_prompt_answer(cx);
                #[cfg(not(all(feature = "qualification", target_os = "macos")))]
                let scripted: Option<usize> = None;
                let choice = scripted.is_none().then(|| {
                    window.prompt(
                        PromptLevel::Warning,
                        title,
                        Some(&detail),
                        &["Cancel", button],
                        cx,
                    )
                });
                cx.spawn(async move |view, cx| {
                    let answer = match choice {
                        Some(choice) => choice.await.ok(),
                        None => scripted,
                    };
                    let result = if answer == Some(1) {
                        Some(
                            executor
                                .spawn(async move { checkout.update(&branch, &pr, update).await })
                                .await
                                .context("Run pull request action")
                                .and_then(|result| result),
                        )
                    } else {
                        None
                    };
                    let _ = view.update(cx, |view, cx| {
                        view.finish_pull_request_action(id, result, cx);
                    });
                })
                .detach();
            }
            (Status::Found { pr, .. }, _) => cx.open_url(pr.url()),
            _ => {}
        }
    }

    fn handoff_pull_request(&mut self, action: PrAction, status: Status, cx: &mut Context<Self>) {
        let id = self.current.as_ref().unwrap().id.clone();
        let checkout = self.pull_request_checkout(&id);
        self.pull_request_action.insert(id.clone());
        cx.notify();
        let job = self
            .executor
            .spawn(async move { checkout.handoff(&status, action).await });
        cx.spawn(async move |view, cx| {
            let result = job
                .await
                .context("Run pull request action")
                .and_then(|result| result);
            let _ = view.update(cx, |view, cx| {
                let result = result.and_then(|text| {
                    view.runtime.dispatch(Command {
                        id: CommandId(Uuid::new_v4().to_string()),
                        thread_id: id.clone(),
                        action: Action::Enqueue { text },
                    })?;
                    Ok(())
                });
                view.finish_pull_request_action(id, Some(result), cx);
            });
        })
        .detach();
    }

    fn finish_pull_request_action(
        &mut self,
        id: ThreadId,
        result: Option<anyhow::Result<()>>,
        cx: &mut Context<Self>,
    ) {
        self.pull_request_action.remove(&id);
        if self.current.as_ref().is_some_and(|thread| thread.id == id)
            && let Some(result) = result
        {
            if let Err(error) = result {
                self.record_error(Some(&id), format!("{error:#}"), None, cx);
            }
            self.pull_request = None;
            self.watch_pull_request(cx);
        }
        cx.notify();
    }

    pub(super) fn run_project_action(
        &self,
        cx: &mut Context<Self>,
        action: impl FnOnce(PathBuf) -> anyhow::Result<()> + Send + 'static,
    ) {
        let Some(thread) = &self.current else { return };
        let id = thread.id.clone();
        let root = self.workspaces[&id].root.clone();
        let job = cx.background_spawn(async move { action(root) });
        cx.spawn(async move |view, cx| {
            let result = job.await;
            let _ = view.update(cx, |view, cx| {
                if let Err(error) = result {
                    view.record_error(Some(&id), error.to_string(), None, cx);
                }
            });
        })
        .detach();
    }
}

fn eligible_for_auto_settlement(thread: &ConversationSummary, stashed: bool) -> bool {
    !stashed
        && !thread.settled
        && !thread.needs_approval
        && !thread.needs_answer
        && !thread.active_children
        && !thread.queue_held
        && thread.status.is_none_or(RunStatus::terminal)
}

#[cfg(test)]
mod auto_settlement_tests {
    use super::eligible_for_auto_settlement;
    use huggler::{ConversationSummary, RunStatus, ThreadId};

    #[test]
    fn only_idle_unsettled_conversations_are_candidates() {
        let idle = ConversationSummary {
            id: ThreadId("idle".into()),
            name: "Idle".into(),
            settled: false,
            status: Some(RunStatus::Completed),
            completed_run: None,
            needs_approval: false,
            needs_answer: false,
            queue_held: false,
            active_children: false,
        };
        assert!(eligible_for_auto_settlement(&idle, false));
        assert!(!eligible_for_auto_settlement(&idle, true));
        for status in [
            RunStatus::Queued,
            RunStatus::Starting,
            RunStatus::Running,
            RunStatus::Waiting,
        ] {
            assert!(!eligible_for_auto_settlement(
                &ConversationSummary {
                    status: Some(status),
                    ..idle.clone()
                },
                false
            ));
        }
        for blocked in [
            ConversationSummary {
                settled: true,
                ..idle.clone()
            },
            ConversationSummary {
                needs_approval: true,
                ..idle.clone()
            },
            ConversationSummary {
                needs_answer: true,
                ..idle.clone()
            },
            ConversationSummary {
                active_children: true,
                ..idle.clone()
            },
            ConversationSummary {
                queue_held: true,
                ..idle
            },
        ] {
            assert!(!eligible_for_auto_settlement(&blocked, false));
        }
    }
}
