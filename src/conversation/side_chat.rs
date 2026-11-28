use super::*;
use huggler::{ForkMode, RequestId, Role, RunStatus};

const ID_PREFIX: &str = "bear-side-chat:";
const HISTORY_LIMIT: usize = 100;
pub(super) const COMMANDS: [&str; 2] = ["/btw", "/side"];

pub(super) fn thread_id(parent: &ThreadId) -> ThreadId {
    ThreadId(format!("{ID_PREFIX}{}", parent.0))
}

pub(super) fn is_side_chat(id: &ThreadId) -> bool {
    side_chat_parent(id).is_some()
}

pub(super) fn side_chat_parent(id: &ThreadId) -> Option<&str> {
    id.0.strip_prefix(ID_PREFIX)
}

pub(super) fn needs_attention(summary: &ConversationSummary) -> bool {
    summary.needs_approval || summary.needs_answer
}

pub(super) fn command_prompt(text: &str) -> Option<&str> {
    let text = text.trim();
    let end = text.find(char::is_whitespace).unwrap_or(text.len());
    COMMANDS
        .contains(&&text[..end])
        .then(|| text[end..].trim_start())
}

pub(super) struct SideChat {
    pub(super) draft: Entity<InputState>,
    detail: Option<ConversationDetail>,
    questions: HashMap<RequestId, Entity<Questions>>,
    bodies: HashMap<huggler::MessageId, String>,
    scroll: ScrollHandle,
    error: Option<String>,
}

impl Desktop {
    pub(super) fn ensure_side_chat(
        &mut self,
        parent: &ThreadId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let side = &mut self.workspaces.get_mut(parent).unwrap().side_chat;
        if side.is_some() {
            return;
        }
        let draft = cx.new(|cx| {
            InputState::new(window, cx)
                .auto_grow(2, 5)
                .placeholder("Ask a side question")
        });
        cx.subscribe(&draft, |_, _, event, cx| {
            if matches!(event, InputEvent::Change) {
                cx.notify();
            }
        })
        .detach();
        *side = Some(SideChat {
            draft,
            detail: None,
            questions: HashMap::new(),
            bodies: HashMap::new(),
            scroll: ScrollHandle::new(),
            error: None,
        });
    }

    pub(super) fn restore_side_chat(
        &mut self,
        parent: &ThreadId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let id = thread_id(parent);
        if self.workspaces[parent]
            .side_chat
            .as_ref()
            .is_some_and(|side| side.detail.is_some())
            || self.threads.iter().any(|summary| summary.id == id)
        {
            self.ensure_side_chat(parent, window, cx);
            self.watch_side_chat(parent, window, cx);
        }
    }

    pub(super) fn side_chat_focused(&self, window: &Window, cx: &App) -> bool {
        self.workspace_tab == WorkspaceTab::SideChat
            && self
                .current
                .as_ref()
                .and_then(|thread| self.workspaces[&thread.id].side_chat.as_ref())
                .is_some_and(|side| side.draft.focus_handle(cx).is_focused(window))
    }

    pub(super) fn reveal_side_chat(
        &mut self,
        parent: &ThreadId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.ensure_side_chat(parent, window, cx);
        self.workspace_tab = WorkspaceTab::SideChat;
        let wide = window.viewport_size().width >= NARROW_VIEWPORT_WIDTH;
        if !self.right_sidebar.is_open(wide) {
            self.right_sidebar.toggle(false);
        }
        self.workspaces[parent]
            .side_chat
            .as_ref()
            .unwrap()
            .draft
            .focus_handle(cx)
            .focus(window);

        cx.notify();
    }

    pub(super) fn open_side_chat(
        &mut self,
        prompt: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let parent = self.current.as_ref().unwrap().id.clone();
        self.reveal_side_chat(&parent, window, cx);
        self.suggestions = Default::default();
        if !prompt.is_empty()
            && let Err(error) = self.send_side_message(&parent, prompt, window, cx)
        {
            let draft = self.workspaces[&parent]
                .side_chat
                .as_ref()
                .unwrap()
                .draft
                .clone();
            if draft.read(cx).value().trim().is_empty() {
                draft.update(cx, |input, cx| {
                    input.set_value(prompt.to_owned(), window, cx)
                });
            } else {
                self.set_side_error(&parent, error.to_string(), cx);
                return;
            }
            self.set_side_error(&parent, error.to_string(), cx);
        }
        self.prompt
            .update(cx, |input, cx| input.set_value("", window, cx));
        cx.notify();
    }

    pub(super) fn submit_side_chat(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(parent) = self.current.as_ref().map(|thread| thread.id.clone()) else {
            return;
        };
        let Some(side) = &self.workspaces[&parent].side_chat else {
            return;
        };
        let draft = side.draft.clone();
        let prompt = draft.read(cx).value();
        if prompt.trim().is_empty() {
            return;
        }
        if let Err(error) = self.send_side_message(&parent, &prompt, window, cx) {
            self.set_side_error(&parent, error.to_string(), cx);
        } else {
            draft.update(cx, |input, cx| input.set_value("", window, cx));
        }
    }

    fn send_side_message(
        &mut self,
        parent: &ThreadId,
        prompt: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> huggler::Result<()> {
        let id = thread_id(parent);
        let workspace = &self.workspaces[parent];
        if !workspace.root.is_dir() {
            return Err(huggler::Error::Invalid(
                "Restore the checkout before sending a side message.".into(),
            ));
        }
        let side = workspace.side_chat.as_ref().unwrap();
        // Check storage when there is no snapshot so a failed refresh cannot
        // cause a second fork attempt after the first prompt was accepted.
        let exists = side.detail.is_some()
            || self.threads.iter().any(|summary| summary.id == id)
            || match self.runtime.detail(&id, None, "", 1) {
                Ok(_) => true,
                Err(huggler::Error::NotFound(_)) => false,
                Err(error) => return Err(error),
            };
        let enqueue = || Action::Enqueue {
            text: prompt.to_owned(),
        };
        let action = if exists {
            enqueue()
        } else {
            let source = self.current.as_ref().unwrap();
            let latest_completed = source
                .latest_run
                .as_ref()
                .filter(|run| run.status == RunStatus::Completed)
                .map(|run| run.id.clone());
            let name = format!("Side chat · {}", source.name);
            let instance = source.provider_instance.clone();
            let model = source.model.clone();
            let options = source.model_options.clone();
            let (through, snapshot) = if latest_completed.is_some() {
                (latest_completed, None)
            } else {
                let snapshot = self.runtime.read(parent)?;
                let through = snapshot
                    .runs
                    .iter()
                    .rev()
                    .find(|run| run.status == RunStatus::Completed)
                    .map(|run| run.id.clone());
                (through, Some(snapshot))
            };
            if let Some(through) = through {
                Action::Fork {
                    source: parent.clone(),
                    through,
                    name,
                    instance,
                    model,
                    mode: ForkMode::Portable,
                    text: prompt.to_owned(),
                }
            } else {
                // No completed turn exists to fork. Use the same checkout with
                // a fresh session and keep the first message retryable.
                let snapshot = snapshot.expect("source snapshot when no completed turn exists");
                let project = if snapshot.worktree_path.is_some() {
                    self.runtime.open_project(&workspace.root)?.id
                } else {
                    snapshot.project
                };
                self.runtime.dispatch(Command {
                    id: CommandId(Uuid::new_v4().to_string()),
                    thread_id: id.clone(),
                    action: Action::LaunchModelSelection {
                        project,
                        name,
                        model,
                        instance,
                        options,
                    },
                })?;
                enqueue()
            }
        };
        self.runtime.dispatch(Command {
            id: CommandId(Uuid::new_v4().to_string()),
            thread_id: id,
            action,
        })?;
        self.watch_side_chat(parent, window, cx);
        Ok(())
    }

    pub(super) fn set_side_error(
        &mut self,
        parent: &ThreadId,
        error: String,
        cx: &mut Context<Self>,
    ) {
        self.workspaces
            .get_mut(parent)
            .unwrap()
            .side_chat
            .as_mut()
            .unwrap()
            .error = Some(error);
        cx.notify();
    }

    fn refresh_side_chat(
        &mut self,
        parent: &ThreadId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> huggler::Result<i64> {
        let detail = self
            .runtime
            .detail(&thread_id(parent), None, "", HISTORY_LIMIT)?;
        let side = self
            .workspaces
            .get_mut(parent)
            .unwrap()
            .side_chat
            .as_mut()
            .unwrap();
        Questions::reconcile(&mut side.questions, &self.runtime, &detail, window, cx);
        side.bodies.retain(|id, _| {
            detail
                .history
                .messages
                .iter()
                .any(|item| item.message.id == *id)
        });
        for item in detail.history.messages.iter().filter(|item| item.truncated) {
            if !side.bodies.contains_key(&item.message.id)
                && let Ok(text) = self.runtime.read_message_body(&detail.id, &item.message.id)
            {
                side.bodies.insert(item.message.id.clone(), text);
            }
        }
        if history_at_bottom(&side.scroll) {
            side.scroll.scroll_to_bottom();
        }
        let sequence = detail.history.sequence;
        side.detail = Some(detail);
        side.error = None;
        cx.notify();
        Ok(sequence)
    }

    fn watch_side_chat(&mut self, parent: &ThreadId, window: &mut Window, cx: &mut Context<Self>) {
        let mut cursor = match self.refresh_side_chat(parent, window, cx) {
            Ok(cursor) => cursor,
            Err(error) => {
                self.set_side_error(parent, error.to_string(), cx);
                return;
            }
        };
        let watched_parent = parent.clone();
        let id = thread_id(parent);
        let runtime = self.runtime.clone();
        let subscription = cx.spawn_in(window, async move |view, cx| {
            loop {
                let change = runtime.wait_for_change(&id, cursor).await;
                match view.update_in(cx, |view, window, cx| {
                    let result =
                        change.and_then(|_| view.refresh_side_chat(&watched_parent, window, cx));
                    if let Err(error) = &result {
                        view.set_side_error(&watched_parent, error.to_string(), cx);
                    }
                    result
                }) {
                    Ok(Ok(next)) => cursor = next,
                    _ => break,
                }
            }
        });
        self.side_chat_updates = Some(subscription);
    }

    pub(super) fn side_chat_panel(
        &self,
        parent: &ThreadId,
        width: Pixels,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let Some(side) = &self.workspaces[parent].side_chat else {
            return div();
        };
        let mut history = v_flex()
            .id("side-chat-history")
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .track_scroll(&side.scroll)
            .px_3()
            .py_2()
            .gap_3();
        let mut stop = None;
        if let Some(detail) = &side.detail {
            if detail.history.older.is_some() {
                history = history.child(hint("Showing the latest 100 messages", cx).text_xs());
            }
            for item in &detail.history.messages {
                let message = &item.message;
                let text = side.bodies.get(&message.id).unwrap_or(&message.text);
                let is_user = message.role == Role::User;
                let content = if is_user {
                    h_flex().justify_end().child(
                        div()
                            .max_w((width - px(24.)) * 0.88)
                            .bg(cx.theme().muted)
                            .rounded_xl()
                            .px_3()
                            .py_2()
                            .child(text.clone()),
                    )
                } else {
                    markdown_view::prose(
                        format!("side-{}", message.id.0),
                        text,
                        markdown_view::ResponseRenderContext {
                            run: &message.run_id,
                            checkout: None,
                            desktop: None,
                            executor: &self.executor,
                            scroll: &side.scroll,
                        },
                        window,
                        cx,
                    )
                };
                history = history.child(control!(
                    format!("Side {}/{text}", if is_user { "question" } else { "reply" }),
                    div().w_full().flex_shrink_0().text_sm().child(content),
                ));
            }
            if !detail.streaming_text.is_empty() {
                history = history.child(div().text_sm().child(detail.streaming_text.clone()));
            }
            if let Some(error) = detail
                .latest_run
                .as_ref()
                .and_then(|run| run.error.as_ref())
            {
                history = history.child(conversation_error_response(error, cx));
            }
            history = history.children(
                detail
                    .permissions
                    .iter()
                    .map(|request| Self::permission(detail, request, cx)),
            );
            history = history.children(
                detail
                    .questions
                    .iter()
                    .filter_map(|q| side.questions.get(&q.id).cloned()),
            );
            if detail.foreground_run.is_some() || detail.queued_count > 0 {
                let status = if detail.queue_held {
                    "Queue paused"
                } else {
                    "Working…"
                };
                history = history.child(hint(status, cx).text_xs());
                let id = detail.id.clone();
                let parent = parent.clone();
                let paused = detail.queue_held && detail.foreground_run.is_none();
                stop = Some(
                    (if paused {
                        Button::new("resume-side-chat")
                            .small()
                            .ghost()
                            .label("Resume")
                    } else {
                        Self::stop_icon("stop-side-chat", "Stop side chat", cx)
                    })
                    .on_click(cx.listener(move |view, _, window, cx| {
                        let command = CommandId(Uuid::new_v4().to_string());
                        let result = if paused {
                            view.runtime.dispatch(Command {
                                id: command,
                                thread_id: id.clone(),
                                action: Action::ResumeQueue,
                            })
                        } else {
                            view.runtime.stop_thread(command, id.clone())
                        };
                        match result {
                            Ok(_) => view.watch_side_chat(&parent, window, cx),
                            Err(error) => view.set_side_error(&parent, error.to_string(), cx),
                        }
                    })),
                );
            }
        } else {
            history = history.child(
                hint(
                    "The first side question includes context from any completed turns in the main chat.",
                    cx,
                )
                .text_sm(),
            );
        }
        let shortcut = self.settings.read(cx).preferences().send_shortcut;
        v_flex().size_full().child(history).child(
            Self::composer_surface(cx)
                .flex_shrink_0()
                .mx_2()
                .mb_2()
                .children(
                    side.error
                        .iter()
                        .map(|error| conversation_error_response(error, cx)),
                )
                .child(self.message_input(suggestions::Composer::SideChat, &side.draft, window, cx))
                .child(
                    h_flex()
                        .justify_end()
                        .gap_2()
                        .children(stop)
                        .child(control!(
                                "Send side message",
                                Self::send_icon(
                                    "send-side-chat",
                                    format!("Send side message ({})", shortcut.label())
                                )
                                .primary()
                                .disabled(side.draft.read(cx).value().trim().is_empty())
                                .on_click(cx.listener(
                                    |view, _, window, cx| view.submit_side_chat(window, cx)
                                ))
                            )),
                ),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::command_prompt;

    #[test]
    fn only_leading_standalone_aliases_open_side_chat() {
        assert_eq!(command_prompt("/btw"), Some(""));
        assert_eq!(
            command_prompt(" /side\nWhat changed? "),
            Some("What changed?")
        );
        assert_eq!(command_prompt("/btw Explain /side"), Some("Explain /side"));
        for text in ["/sideways", "Use /btw", "/btw/file", "//side"] {
            assert_eq!(command_prompt(text), None);
        }
    }
}
