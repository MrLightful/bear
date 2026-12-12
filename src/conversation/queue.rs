use super::*;
use huggler::{MessageId, RunActivity, RunStatus};
use std::{
    cell::RefCell,
    time::{Duration, Instant},
};

const QUEUE_REORDER_DURATION: Duration = Duration::from_millis(160);

#[derive(Default)]
pub(super) struct MessageQueue {
    messages: Vec<QueuedMessage>,
    collapsed: bool,
    editing: Option<QueueEdit>,
    expired_draft: Option<String>,
    scroll: ScrollHandle,
    reorder: RefCell<Option<QueueReorder>>,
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

struct QueueReorder {
    run: RunId,
    preview: WeakEntity<QueueDragPreview>,
    reduce_motion: bool,
    invalidated: bool,
    offsets: HashMap<RunId, RowOffset>,
}

struct RowOffset {
    from: Pixels,
    to: Pixels,
    started: Instant,
}

impl RowOffset {
    fn sample(&self, now: Instant) -> Pixels {
        let remaining = (1.0
            - now.duration_since(self.started).as_secs_f32()
                / QUEUE_REORDER_DURATION.as_secs_f32())
        .max(0.0);
        self.to + (self.from - self.to) * remaining.powi(3)
    }
}

impl MessageQueue {
    pub(super) fn edits_input(&self, input: EntityId) -> bool {
        !self.collapsed
            && self
                .editing
                .as_ref()
                .is_some_and(|edit| edit.input.entity_id() == input)
    }

    pub(super) fn hides_run(&self, detail: &ConversationDetail, run: &RunId) -> bool {
        Self::hidden(&self.messages, &detail.activity, run)
    }

    fn hidden(queued: &[QueuedMessage], activity: &[RunActivity], run: &RunId) -> bool {
        queued.iter().any(|message| &message.run == run)
            || activity.iter().any(|activity| {
                &activity.run_id == run
                    && (activity.status == RunStatus::Queued
                        || (activity.status == RunStatus::Interrupted
                            && activity.turn_duration_ms.is_none()))
            })
    }

    fn row_index(&self, run: &RunId) -> Option<usize> {
        self.messages.iter().position(|message| &message.run == run)
    }

    fn move_action(&self, source: usize, destination: usize) -> Option<Action> {
        if source == destination {
            return None;
        }
        let before = self
            .messages
            .get(destination + usize::from(source < destination))
            .map(|message| message.run.clone());
        Some(Action::MoveQueued {
            run: self.messages[source].run.clone(),
            before,
        })
    }

    // Use the unshifted rows for hit testing so a moving row cannot change its
    // own insertion threshold. Scroll offsets convert those bounds to window coordinates.
    fn drag_destination(&self, source: usize, pointer: Point<Pixels>) -> usize {
        if !self.scroll.bounds().contains(&pointer) {
            return source;
        }
        let scroll_y = self
            .scroll
            .offset()
            .y
            .clamp(-self.scroll.max_offset().height, px(0.));
        let y = pointer.y - scroll_y;
        for (index, _) in self.messages.iter().enumerate() {
            let Some(bounds) = self.scroll.bounds_for_item(index) else {
                return source;
            };
            if y < bounds.top() + bounds.size.height / 2. {
                return if index > source { index - 1 } else { index };
            }
        }
        self.messages.len() - 1
    }

    fn drag_offsets(&self, window: &Window, cx: &App) -> (Option<usize>, Vec<Pixels>) {
        let mut reorder = self.reorder.borrow_mut();
        let Some(drag) = reorder.as_mut() else {
            return (None, Vec::new());
        };
        let dragging = cx.has_active_drag() && drag.preview.upgrade().is_some();
        if drag.invalidated {
            if !dragging {
                *reorder = None;
            }
            return (None, Vec::new());
        }
        let Some(source) = self.row_index(&drag.run) else {
            *reorder = None;
            return (None, Vec::new());
        };
        let destination = if dragging {
            self.drag_destination(source, window.mouse_position())
        } else {
            source
        };
        let origin = self.scroll.bounds_for_item(source);
        let target = self.scroll.bounds_for_item(destination);
        let now = Instant::now();
        let mut animating = false;
        let offsets = self
            .messages
            .iter()
            .enumerate()
            .map(|(index, message)| {
                let desired = match (origin, target) {
                    (Some(origin), Some(target)) if index == source && destination > source => {
                        target.bottom() - origin.bottom()
                    }
                    (Some(origin), Some(target)) if index == source => target.top() - origin.top(),
                    (Some(origin), _) if source < index && index <= destination => {
                        -origin.size.height
                    }
                    (Some(origin), _) if destination <= index && index < source => {
                        origin.size.height
                    }
                    _ => px(0.),
                };
                if drag.reduce_motion {
                    return desired;
                }
                let motion = drag
                    .offsets
                    .entry(message.run.clone())
                    .or_insert(RowOffset {
                        from: px(0.),
                        to: px(0.),
                        started: now,
                    });
                if motion.to != desired {
                    *motion = RowOffset {
                        from: motion.sample(now),
                        to: desired,
                        started: now,
                    };
                }
                let current = motion.sample(now);
                animating |= current != desired;
                current
            })
            .collect();
        if animating {
            window.request_animation_frame();
        }
        if dragging || animating {
            (Some(source), offsets)
        } else {
            *reorder = None;
            (None, Vec::new())
        }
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
        detail
            .history
            .messages
            .retain(|item| !Self::hidden(&messages, &detail.activity, &item.message.run_id));
        // Queued and canceled messages still occupy slots in Huggler's raw history.
        // Read enough older messages to fill the visible page and advance its cursor.
        while detail.history.messages.len() < PAGE_SIZE {
            let Some(older) = detail.history.older.as_ref() else {
                break;
            };
            let mut page = match runtime.history_with_activity(
                thread,
                Some(older),
                "",
                PAGE_SIZE - detail.history.messages.len(),
            ) {
                Err(huggler::Error::HistoryChanged) => break,
                result => result?,
            };
            page.history
                .messages
                .retain(|item| !Self::hidden(&messages, &page.activity, &item.message.run_id));
            page.history.messages.append(&mut detail.history.messages);
            detail.history = page.history;
            for activity in page.activity {
                if !detail
                    .activity
                    .iter()
                    .any(|existing| existing.run_id == activity.run_id)
                {
                    detail.activity.push(activity);
                }
            }
        }
        // A queue refresh can dispatch or insert a message mid-drag. Invalidate the
        // preview instead of applying a drop against a different set of row bounds.
        if let Some(drag) = self.reorder.get_mut()
            && !self
                .messages
                .iter()
                .map(|message| &message.run)
                .eq(messages.iter().map(|message| &message.run))
        {
            drag.invalidated = true;
        }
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

    fn read_messages(
        runtime: &Huggler,
        detail: &ConversationDetail,
    ) -> huggler::Result<Vec<QueuedMessage>> {
        if detail.queued_count == 0 {
            return Ok(Vec::new());
        }
        Ok(runtime
            .queued_messages(&detail.id)?
            .into_iter()
            .map(|message| {
                let source = message.preview.as_str();
                let end = queue_preview_end(source);
                // The store caps history previews in bytes. If a link opened in the
                // visible prefix has no closing parenthesis, resolve it from the body.
                let body = (message.truncated
                    && source[..end].match_indices('[').any(|(start, _)| {
                        source[start..]
                            .split_once("](")
                            .is_none_or(|(_, destination)| !destination.contains(')'))
                    }))
                .then(|| {
                    runtime
                        .read_message_body(&detail.id, &message.message_id)
                        .ok()
                })
                .flatten();
                let (source, end, truncated) = body
                    .as_deref()
                    .map_or((source, end, message.truncated), |body| {
                        (body, queue_preview_end(body), false)
                    });
                let mut preview = source[..end].to_owned();
                if truncated || end < source.len() {
                    preview.push('…');
                }
                let has_files = !message.attachment_names.is_empty();
                if has_files {
                    if !preview.trim().is_empty() {
                        preview.push_str(" · ");
                    }
                    preview.push_str("Attachments");
                }
                QueuedMessage {
                    run: message.run_id,
                    id: message.message_id,
                    preview,
                    has_files,
                }
            })
            .collect())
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

    fn queue_steering_target<'a>(&self, thread: &'a ConversationDetail) -> Option<&'a RunId> {
        let run = thread.foreground_run.as_ref()?;
        (run.status == RunStatus::Running
            && run.native_turn.is_some()
            && self.runtime.provider_instances().any(|provider| {
                provider.id == thread.provider_instance && provider.driver == Provider::Codex
            }))
        .then_some(&run.id)
    }

    fn steer_queued(
        &mut self,
        thread: ThreadId,
        run: RunId,
        active: RunId,
        message: &MessageId,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> huggler::Result<()> {
        let text = self.runtime.read_message_body(&thread, message)?;
        if text.trim().is_empty() {
            return Err(huggler::Error::Invalid("empty steering message".into()));
        }
        // Claim the queued run before steering. If the scheduler already took it,
        // cancellation fails and the message follows its normal delivery path.
        self.dispatch_queue_action(thread.clone(), Action::CancelQueued { run })?;
        match self.runtime.dispatch(Command {
            id: CommandId(Uuid::new_v4().to_string()),
            thread_id: thread.clone(),
            action: Action::Steer {
                active,
                text: text.clone(),
            },
        }) {
            Ok(receipt) => self.watch_steering(receipt, text, window, cx),
            Err(error) => self.record_error(
                Some(&thread),
                format!("Could not steer the turn. {error}"),
                Some(text),
                cx,
            ),
        }
        self.refresh(cx)
    }

    fn drop_queued(&mut self, drag: &QueueDrag, window: &mut Window, cx: &mut Context<Self>) {
        let Some(thread) = self
            .current
            .as_ref()
            .filter(|thread| thread.id == drag.thread)
        else {
            return;
        };
        let queue = &self.workspaces[&thread.id].queue;
        if !queue
            .reorder
            .borrow()
            .as_ref()
            .is_some_and(|reorder| reorder.run == drag.run && !reorder.invalidated)
        {
            return;
        }
        let Some(source) = queue.row_index(&drag.run) else {
            return;
        };
        let destination = queue.drag_destination(source, window.mouse_position());
        if let Some(action) = queue.move_action(source, destination) {
            queue.reorder.borrow_mut().take();
            self.queue_action(thread.id.clone(), action, cx);
        }
    }

    pub(super) fn cancel_queue_drag(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if event.keystroke.key == "escape"
            && self.current.as_ref().is_some_and(|thread| {
                self.workspaces[&thread.id]
                    .queue
                    .reorder
                    .borrow()
                    .as_ref()
                    .is_some_and(|drag| drag.preview.upgrade().is_some())
            })
            && cx.stop_active_drag(window)
        {
            cx.stop_propagation();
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
        window: &mut Window,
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
        panel_frame(v_flex(), cx)
            .mx_4()
            .mb(PANEL_GAP)
            .flex_shrink_0()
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
                let (source, offsets) = queue.drag_offsets(window, cx);
                panel.child(
                    v_flex()
                        .id("queued-messages")
                        .border_t_1()
                        .border_color(border)
                        .max_h((window.viewport_size().height * 0.32).min(px(240.)))
                        .overflow_y_scroll()
                        .track_scroll(&queue.scroll)
                        .on_drop(cx.listener(Self::drop_queued))
                        .children(queue.messages.iter().enumerate().map(|(index, message)| {
                            let offset = offsets.get(index).copied().unwrap_or_default();
                            let row = self.queued_row(
                                thread,
                                queue,
                                message,
                                source == Some(index),
                                window,
                                cx,
                            );
                            div().flex_shrink_0().child(
                                div().relative().top(offset).child(row).when(
                                    source == Some(index),
                                    |row| {
                                        row.child(
                                            div()
                                                .absolute()
                                                .inset_0()
                                                .mx_2()
                                                .my_1()
                                                .rounded_md()
                                                .border_1()
                                                .border_color(
                                                    cx.theme().muted_foreground.opacity(0.48),
                                                )
                                                .bg(cx.theme().muted.opacity(0.65)),
                                        )
                                    },
                                ),
                            )
                        })),
                )
            })
    }

    fn queued_row(
        &self,
        thread: &ConversationDetail,
        queue: &MessageQueue,
        message: &QueuedMessage,
        ghost: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let group = "queued-message-row";
        let row = v_flex()
            .id(SharedString::from(message.run.0.clone()))
            .group(group)
            .px_3()
            .py_2()
            .flex_shrink_0()
            .when(ghost, |row| row.invisible());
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
                .child(self.message_input(
                    suggestions::Composer::Editor("Queued message text"),
                    &input,
                    window,
                    cx,
                ))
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
                                    let text = suggestions::provider_text(&input.read(cx).value())
                                        .into_owned();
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

        let steering_target = (!message.has_files)
            .then(|| self.queue_steering_target(thread))
            .flatten();
        let drag = QueueDrag {
            thread: thread.id.clone(),
            run: message.run.clone(),
            preview: message.preview.clone(),
        };
        let target = drag.run.clone();
        let edit_thread = thread.id.clone();
        let edit_run = target.clone();
        let edit_message = message.id.clone();
        let caption = queued_caption(
            format!("queue-{}", message.id.0),
            &message.preview,
            window.viewport_size().width,
            window,
            cx,
        );
        let delete_thread = thread.id.clone();
        let hover_foreground = cx.theme().foreground;
        let desktop = cx.entity().downgrade();
        row.child(
            h_flex()
                .gap_2()
                .child(control!(
                    format!("Drag queued/{}", message.preview),
                    div()
                        .id("drag-queued-message")
                        .cursor_grabbing()
                        .hover(move |style| style.cursor_grab().text_color(hover_foreground))
                        .flex_shrink_0()
                        .px_1()
                        .py_1()
                        .text_color(cx.theme().muted_foreground)
                        .child(Icon::new(IconName::Menu).xsmall())
                        .on_drag(drag.clone(), move |drag, _, _, cx| {
                            let preview = cx.new(|_| QueueDragPreview(drag.preview.clone()));
                            let _ = desktop.update(cx, |view, cx| {
                                let queue = &view.workspaces[&drag.thread].queue;
                                *queue.reorder.borrow_mut() = Some(QueueReorder {
                                    run: drag.run.clone(),
                                    preview: preview.downgrade(),
                                    reduce_motion: prefers_reduced_motion(),
                                    invalidated: false,
                                    offsets: HashMap::new(),
                                });
                                cx.notify();
                            });
                            preview
                        })
                ))
                .child(
                    control!(
                        format!("Queued/{}", message.preview),
                        div().w_full().truncate().text_sm().child(caption)
                    )
                    .flex_1()
                    .min_w_0(),
                )
                .children(steering_target.map(|active| {
                    let active = active.clone();
                    let thread = thread.id.clone();
                    let run = message.run.clone();
                    let id = message.id.clone();
                    control!(
                        format!("Steer queued/{}", message.preview),
                        Button::new("steer-queued-message")
                            .ghost()
                            .xsmall()
                            .label("Steer")
                            .opacity(0.)
                            .group_hover(group, |style| style.opacity(1.))
                            .focus(|style| style.opacity(1.))
                            .tooltip("Send into the current turn")
                            .on_click(cx.listener(move |view, _, window, cx| {
                                let result = view.steer_queued(
                                    thread.clone(),
                                    run.clone(),
                                    active.clone(),
                                    &id,
                                    window,
                                    cx,
                                );
                                view.report(result, cx);
                            }))
                    )
                }))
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
                                    Self::observe_composer(&input, window, cx);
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

fn queue_preview_end(text: &str) -> usize {
    let Some((end, _)) = text.char_indices().nth(240) else {
        return text.len();
    };
    suggestions::mention_references(text)
        .into_iter()
        .find(|reference| reference.range.start < end && end < reference.range.end)
        .map_or(end, |reference| reference.range.end)
}

fn queued_caption(id: String, text: &str, width: Pixels, window: &mut Window, cx: &mut App) -> Div {
    let caption = markdown_view::caption(id, text, width, None, window, cx);
    div()
        .min_w_0()
        .truncate()
        .map(|caption_view| match caption {
            Some(caption) => caption_view
                .max_h(attachments::MESSAGE_LINE_HEIGHT)
                .child(caption),
            None => caption_view.child(text.to_owned()),
        })
}

struct QueueDragPreview(String);

impl Render for QueueDragPreview {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let width = px(320.);
        h_flex()
            .gap_2()
            .max_w(width)
            .px_2()
            .py_1()
            .rounded_md()
            .shadow_md()
            .bg(cx.theme().popover)
            .text_color(cx.theme().popover_foreground)
            .text_sm()
            .child(
                Icon::new(IconName::Menu)
                    .xsmall()
                    .text_color(cx.theme().muted_foreground),
            )
            .child(queued_caption(
                "queue-drag".into(),
                &self.0,
                width,
                window,
                cx,
            ))
    }
}

#[cfg(test)]
mod tests {
    use super::queue_preview_end;

    #[test]
    fn preview_keeps_a_file_mention_whole_at_the_cutoff() {
        let prefix = "é".repeat(230);
        let mention = "[@Setup.md](docs/Setup.md)";
        let text = format!("{prefix} {mention} and continue");
        assert_eq!(
            &text[..queue_preview_end(&text)],
            format!("{prefix} {mention}")
        );
    }
}
