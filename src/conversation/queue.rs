use super::*;
use huggler::{MessageId, Role, RunStatus};

#[derive(Default)]
pub(super) struct MessageQueue {
    messages: Vec<QueuedMessage>,
    collapsed: bool,
    editing: Option<QueueEdit>,
    expired_draft: Option<String>,
}

struct QueueEdit {
    run: RunId,
    input: Entity<InputState>,
    original: String,
}

struct QueuedMessage {
    run: RunId,
    id: MessageId,
    preview: String,
    has_files: bool,
}

#[derive(Clone)]
struct QueueDrag {
    thread: ThreadId,
    run: RunId,
    preview: String,
}

impl MessageQueue {
    pub(super) fn hides_run(&self, detail: &ConversationDetail, run: &RunId) -> bool {
        Self::hidden(&self.messages, detail, run)
    }

    fn hidden(queued: &[QueuedMessage], detail: &ConversationDetail, run: &RunId) -> bool {
        queued.iter().any(|message| &message.run == run)
            || detail.activity.iter().any(|activity| {
                &activity.run_id == run
                    && activity.status == RunStatus::Interrupted
                    && activity.turn_duration_ms.is_none()
            })
    }

    fn move_action(&self, run: &RunId, target: &RunId) -> Option<Action> {
        let source = self
            .messages
            .iter()
            .position(|message| &message.run == run)?;
        let destination = self
            .messages
            .iter()
            .position(|message| &message.run == target)?;
        if source == destination {
            return None;
        }
        let before = self
            .messages
            .get(destination + usize::from(source < destination))
            .map(|message| message.run.clone());
        Some(Action::MoveQueued {
            run: run.clone(),
            before,
        })
    }

    pub(super) fn is_empty(&self) -> bool {
        self.messages.is_empty()
    }

    pub(super) fn has_expired_draft(&self) -> bool {
        self.expired_draft.is_some()
    }

    pub(super) fn read_detail(
        &mut self,
        runtime: &Huggler,
        thread: &ThreadId,
        before: Option<&HistoryCursor>,
        cx: &App,
    ) -> huggler::Result<ConversationDetail> {
        const PAGE_SIZE: usize = 32;
        let mut detail = runtime.detail(thread, before, "", PAGE_SIZE)?;
        let messages = Self::read_messages(runtime, &detail)?;
        let mut history = Self::visible_history(&mut detail, &messages);
        // Queued and canceled messages still occupy slots in Huggler's raw history.
        // Read enough older messages to fill the visible page and advance its cursor.
        while history.len() < PAGE_SIZE {
            let Some(older) = detail.history.older.as_ref() else {
                break;
            };
            let mut page = match runtime.detail(thread, Some(older), "", PAGE_SIZE - history.len())
            {
                Err(huggler::Error::HistoryChanged) => break,
                result => result?,
            };
            let mut visible = Self::visible_history(&mut page, &messages);
            visible.append(&mut history);
            history = visible;
            detail.history.older = page.history.older;
            detail.activity.extend(page.activity);
        }
        detail.history.messages = history;
        self.messages = messages;
        if let Some(text) = self.take_expired_draft(cx) {
            self.expired_draft = Some(text);
        }
        Ok(detail)
    }

    fn take_expired_draft(&mut self, cx: &App) -> Option<String> {
        let edit = self.editing.as_ref()?;
        if self.messages.iter().any(|message| message.run == edit.run) {
            return None;
        }
        let edit = self.editing.take()?;
        let text = edit.input.read(cx).value();
        (text.as_str() != edit.original).then(|| text.to_string())
    }

    fn visible_history(
        detail: &mut ConversationDetail,
        queued: &[QueuedMessage],
    ) -> Vec<huggler::HistoryItem> {
        let mut history = std::mem::take(&mut detail.history.messages);
        history.retain(|item| !Self::hidden(queued, detail, &item.message.run_id));
        history
    }

    fn read_messages(
        runtime: &Huggler,
        detail: &ConversationDetail,
    ) -> huggler::Result<Vec<QueuedMessage>> {
        let mut messages = Vec::new();
        if detail.queued_count > 0 {
            // The transcript is paginated independently of the delivery queue.
            let snapshot = runtime.read(&detail.id)?;
            let queued: HashSet<_> = snapshot
                .runs
                .iter()
                .filter(|run| run.status == RunStatus::Queued)
                .map(|run| &run.id)
                .collect();
            for message in snapshot.messages {
                if message.role != Role::User || !queued.contains(&message.run_id) {
                    continue;
                }
                let (body, has_files) = if let Some(item) =
                    detail.history.messages.iter().find(|item| {
                        item.message.id == message.id && snapshot.cursor == detail.history.sequence
                    }) {
                    (
                        item.files
                            .as_ref()
                            .map_or(item.message.text.as_str(), |files| files.caption.as_str())
                            .to_owned(),
                        item.files.is_some(),
                    )
                } else {
                    let body = runtime.read_message_body(&detail.id, &message.id)?;
                    let has_files = body != message.text;
                    (body, has_files)
                };
                let mut preview: String = body.chars().take(240).collect();
                if preview.len() < body.len() {
                    preview.push('…');
                }
                if has_files {
                    if !preview.trim().is_empty() {
                        preview.push_str(" · ");
                    }
                    preview.push_str("Attachments");
                }
                messages.push(QueuedMessage {
                    run: message.run_id,
                    id: message.id,
                    preview,
                    has_files,
                });
            }
        }
        Ok(messages)
    }
}

impl Desktop {
    fn dispatch_queue_action(&self, thread: ThreadId, action: Action) -> huggler::Result<()> {
        self.runtime
            .dispatch(Command {
                id: CommandId(Uuid::new_v4().to_string()),
                thread_id: thread,
                action,
            })
            .map(|_| ())
    }

    fn queue_action(&mut self, thread: ThreadId, action: Action, cx: &mut Context<Self>) {
        let result = self
            .dispatch_queue_action(thread, action)
            .and_then(|_| self.refresh(cx));
        self.report(result, cx);
    }

    fn move_queued(&mut self, drag: &QueueDrag, target: &RunId, cx: &mut Context<Self>) {
        let Some(thread) = self
            .current
            .as_ref()
            .filter(|thread| thread.id == drag.thread)
        else {
            return;
        };
        if let Some(action) = self.workspaces[&thread.id]
            .queue
            .move_action(&drag.run, target)
        {
            self.queue_action(thread.id.clone(), action, cx);
        }
    }

    pub(super) fn expired_queue_edit(
        &self,
        thread: &ThreadId,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let id = thread.clone();
        h_flex()
            .mx_4()
            .pb_2()
            .gap_2()
            .flex_wrap()
            .child(hint(
                "This message left the queue before your edit was saved.",
                cx,
            ))
            .child(control!(
                "Copy message",
                Button::new("copy-expired-queue-edit")
                    .small()
                    .ghost()
                    .label("Copy message")
                    .on_click(cx.listener(move |view, _, window, cx| {
                        let queue = &mut view.workspaces.get_mut(&id).unwrap().queue;
                        if let Some(text) = queue.expired_draft.take() {
                            cx.write_to_clipboard(ClipboardItem::new_string(text));
                        }
                        view.prompt.focus_handle(cx).focus(window);
                        cx.notify();
                    }))
            ))
    }

    pub(super) fn message_queue(
        &self,
        thread: &ConversationDetail,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let queue = &self.workspaces[&thread.id].queue;
        let id = thread.id.clone();
        let border = cx.theme().border;
        let title = if thread.queue_held {
            "Queue paused"
        } else {
            "Queued"
        };
        v_flex()
            .mx_6()
            .flex_shrink_0()
            .rounded_t_lg()
            .border_1()
            .border_b_0()
            .border_color(border)
            .child(
                h_flex()
                    .px_2()
                    .py_1()
                    .child(
                        control!(
                            title,
                            Button::new("toggle-message-queue")
                                .ghost()
                                .small()
                                .w_full()
                                .justify_start()
                                .text_color(cx.theme().muted_foreground)
                                .label(title)
                                .on_click(cx.listener(move |view, _, window, cx| {
                                    let queue = &mut view.workspaces.get_mut(&id).unwrap().queue;
                                    queue.collapsed = !queue.collapsed;
                                    if let Some(edit) = &queue.editing {
                                        if queue.collapsed {
                                            view.prompt.focus_handle(cx).focus(window);
                                        } else {
                                            edit.input.focus_handle(cx).focus(window);
                                        }
                                    }
                                    cx.notify();
                                }))
                        )
                        .flex_1()
                        .min_w_0()
                        .relative()
                        .child(
                            div()
                                .absolute()
                                .right_2()
                                .top_0()
                                .bottom_0()
                                .flex()
                                .items_center()
                                .text_color(cx.theme().muted_foreground)
                                .child(
                                    Icon::new(if queue.collapsed {
                                        IconName::ChevronRight
                                    } else {
                                        IconName::ChevronDown
                                    })
                                    .xsmall(),
                                ),
                        ),
                    )
                    .when(thread.queue_held, |row| {
                        let id = thread.id.clone();
                        row.child(control!(
                            "Resume queue",
                            Button::new("resume-queue")
                                .small()
                                .label("Resume queue")
                                .on_click(cx.listener(move |view, _, _, cx| {
                                    view.queue_action(id.clone(), Action::ResumeQueue, cx);
                                }))
                        ))
                    }),
            )
            .when(!queue.collapsed, |panel| {
                panel.child(
                    v_flex()
                        .id("queued-messages")
                        .border_t_1()
                        .border_color(border)
                        .max_h((window.viewport_size().height * 0.32).min(px(240.)))
                        .overflow_y_scroll()
                        .children(queue.messages.iter().enumerate().map(|(index, message)| {
                            self.queued_row(thread, queue, index, message, cx)
                        })),
                )
            })
    }

    fn queued_row(
        &self,
        thread: &ConversationDetail,
        queue: &MessageQueue,
        index: usize,
        message: &QueuedMessage,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let row = v_flex()
            .id(SharedString::from(message.run.0.clone()))
            .px_3()
            .py_2()
            .flex_shrink_0();
        if let Some(edit) = queue
            .editing
            .as_ref()
            .filter(|edit| edit.run == message.run)
        {
            let input = edit.input.clone();
            let id = thread.id.clone();
            let run = message.run.clone();
            let cancel_id = id.clone();
            return row
                .gap_2()
                .child(control!("Queued message text", Input::new(&input)))
                .child(
                    h_flex()
                        .justify_end()
                        .gap_2()
                        .child(control!(
                            "Cancel edit",
                            Button::new("cancel-queued-edit")
                                .small()
                                .ghost()
                                .label("Cancel")
                                .on_click(cx.listener(move |view, _, window, cx| {
                                    view.workspaces.get_mut(&cancel_id).unwrap().queue.editing =
                                        None;
                                    view.prompt.focus_handle(cx).focus(window);
                                    cx.notify();
                                }))
                        ))
                        .child(control!(
                            "Save queued message",
                            Button::new("save-queued-edit")
                                .small()
                                .label(if message.has_files {
                                    "Save without attachments"
                                } else {
                                    "Save"
                                })
                                .disabled(input.read(cx).value().trim().is_empty())
                                .on_click(cx.listener(move |view, _, window, cx| {
                                    let text = input.read(cx).value().to_string();
                                    let result = view.dispatch_queue_action(
                                        id.clone(),
                                        Action::EditQueued {
                                            run: run.clone(),
                                            text,
                                        },
                                    );
                                    if result.is_ok() {
                                        view.workspaces.get_mut(&id).unwrap().queue.editing = None;
                                        view.prompt.focus_handle(cx).focus(window);
                                    }
                                    let result = result.and_then(|_| view.refresh(cx));
                                    view.report(result, cx);
                                }))
                        )),
                )
                .into_any_element();
        }

        let drag = QueueDrag {
            thread: thread.id.clone(),
            run: message.run.clone(),
            preview: message.preview.clone(),
        };
        let target = drag.run.clone();
        let drop_target = target.clone();
        let edit_thread = thread.id.clone();
        let edit_run = target.clone();
        let edit_message = message.id.clone();
        let delete_thread = thread.id.clone();
        let hover = cx.theme().secondary_hover;
        row.drag_over(move |style, drag: &QueueDrag, _, _| {
            if drag.run != target {
                style.bg(hover)
            } else {
                style
            }
        })
        .on_drop(cx.listener(move |view, drag: &QueueDrag, _, cx| {
            view.move_queued(drag, &drop_target, cx);
        }))
        .child(
            h_flex()
                .gap_2()
                .child(control!(
                    format!("Drag queued/{}", message.preview),
                    div()
                        .id("drag-queued-message")
                        .cursor_grab()
                        .flex_shrink_0()
                        .px_1()
                        .py_1()
                        .text_color(cx.theme().muted_foreground)
                        .child(Icon::new(IconName::Menu).xsmall())
                        .on_drag(drag.clone(), |drag, _, _, cx| {
                            cx.new(|_| QueueDragPreview(drag.preview.clone()))
                        })
                ))
                .child(
                    control!(
                        format!("Queued/{}", message.preview),
                        div()
                            .w_full()
                            .truncate()
                            .text_sm()
                            .child(message.preview.clone())
                    )
                    .flex_1()
                    .min_w_0(),
                )
                .children(
                    [
                        (index.checked_sub(1), IconName::ArrowUp, "Move up"),
                        (Some(index + 1), IconName::ArrowDown, "Move down"),
                    ]
                    .into_iter()
                    .map(|(target, icon, label)| {
                        let target = target
                            .and_then(|index| queue.messages.get(index))
                            .map(|message| message.run.clone());
                        let drag = drag.clone();
                        Button::new(label)
                            .ghost()
                            .xsmall()
                            .icon(icon)
                            .tooltip(label)
                            .disabled(target.is_none())
                            .on_click(cx.listener(move |view, _, _, cx| {
                                if let Some(target) = &target {
                                    view.move_queued(&drag, target, cx);
                                }
                            }))
                    }),
                )
                .child(control!(
                    format!("Edit queued/{}", message.preview),
                    Button::new("edit-queued-message")
                        .ghost()
                        .xsmall()
                        .icon(Icon::default().path("icons/pencil.svg"))
                        .tooltip("Edit queued message")
                        .disabled(queue.editing.is_some())
                        .on_click(cx.listener(move |view, _, window, cx| {
                            match view.runtime.read_message_body(&edit_thread, &edit_message) {
                                Ok(text) => {
                                    let input = cx.new(|cx| {
                                        InputState::new(window, cx)
                                            .auto_grow(2, 4)
                                            .default_value(text.clone())
                                    });
                                    cx.subscribe(&input, |_, _, event, cx| {
                                        if matches!(event, InputEvent::Change) {
                                            cx.notify();
                                        }
                                    })
                                    .detach();
                                    input.focus_handle(cx).focus(window);
                                    view.workspaces.get_mut(&edit_thread).unwrap().queue.editing =
                                        Some(QueueEdit {
                                            run: edit_run.clone(),
                                            input,
                                            original: text,
                                        });
                                    cx.notify();
                                }
                                Err(error) => view.report(Err(error), cx),
                            }
                        }))
                ))
                .child(control!(
                    format!("Delete queued/{}", message.preview),
                    Button::new("delete-queued-message")
                        .ghost()
                        .xsmall()
                        .icon(Icon::default().path("icons/trash.svg"))
                        .tooltip("Delete queued message")
                        .on_click(cx.listener(move |view, _, _, cx| {
                            view.queue_action(
                                delete_thread.clone(),
                                Action::CancelQueued {
                                    run: drag.run.clone(),
                                },
                                cx,
                            );
                        }))
                )),
        )
        .into_any_element()
    }
}

struct QueueDragPreview(String);

impl Render for QueueDragPreview {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .max_w(px(320.))
            .truncate()
            .px_3()
            .py_2()
            .rounded_md()
            .border_1()
            .border_color(cx.theme().border)
            .bg(cx.theme().background)
            .text_sm()
            .child(self.0.clone())
    }
}
