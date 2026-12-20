use super::*;
use gpui_component::{
    Side,
    menu::{PopupMenu, PopupMenuItem},
    popover::Popover,
};
use huggler::{ForkMode, RequestId, Role, RunStatus};

const ID_PREFIX: &str = "bear-side-chat:";
const MULTIPLE_ID_PREFIX: &str = "bear-side-chat-v2:";
const HISTORY_LIMIT: usize = 100;
pub(super) const COMMANDS: [&str; 2] = ["/btw", "/side"];

pub(crate) fn is_side_chat(id: &ThreadId) -> bool {
    side_chat_parent(id).is_some()
}

pub(super) fn side_chat_parent(id: &ThreadId) -> Option<&str> {
    if let Some(encoded) = id.0.strip_prefix(MULTIPLE_ID_PREFIX) {
        return encoded.split_once(':').map(|(_, parent)| parent);
    }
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

#[derive(Default)]
pub(super) struct SideChats {
    open: Vec<SideChat>,
    active: usize,
    menu: Option<Entity<PopupMenu>>,
}

impl SideChats {
    pub(super) fn active(&self) -> Option<&SideChat> {
        self.open.get(self.active)
    }

    fn active_mut(&mut self) -> Option<&mut SideChat> {
        self.open.get_mut(self.active)
    }

    fn index_of(&self, id: &ThreadId) -> Option<usize> {
        self.open.iter().position(|side| &side.id == id)
    }

    fn push(&mut self, side: SideChat) -> usize {
        self.open.push(side);
        self.open.len() - 1
    }

    fn remove_active(&mut self) -> usize {
        self.open.remove(self.active);
        self.active.min(self.open.len().saturating_sub(1))
    }
}

pub(super) struct SideChat {
    id: ThreadId,
    name: String,
    saved: bool,
    pub(super) draft: Entity<InputState>,
    detail: Option<ConversationDetail>,
    questions: HashMap<RequestId, Entity<Questions>>,
    bodies: HashMap<huggler::MessageId, String>,
    scroll: ScrollHandle,
    error: Option<String>,
}

struct SideChatMenuEntry {
    id: ThreadId,
    label: String,
    selected: bool,
    pending: bool,
}

impl Desktop {
    fn side_chat_summaries<'a>(
        &'a self,
        parent: &'a ThreadId,
    ) -> impl Iterator<Item = &'a ConversationSummary> {
        self.threads
            .iter()
            .filter(move |summary| side_chat_parent(&summary.id) == Some(parent.0.as_str()))
    }

    pub(super) fn shows_side_chat(&self, parent: &ThreadId) -> bool {
        self.workspaces[parent].side_chats.active().is_some()
            || self.side_chat_requests.contains(parent)
            || self.side_chat_summaries(parent).next().is_some()
    }

    fn add_side_chat(
        &mut self,
        parent: &ThreadId,
        id: ThreadId,
        name: String,
        saved: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> usize {
        let draft = cx.new(|cx| {
            InputState::new(window, cx)
                .auto_grow(1, 3)
                .placeholder("Ask a side question")
        });
        Self::observe_composer(&draft, window, cx);
        self.workspaces
            .get_mut(parent)
            .unwrap()
            .side_chats
            .push(SideChat {
                id,
                name,
                saved,
                draft,
                detail: None,
                questions: HashMap::new(),
                bodies: HashMap::new(),
                scroll: ScrollHandle::new(),
                error: None,
            })
    }

    pub(super) fn restore_side_chats(
        &mut self,
        parent: &ThreadId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.workspaces.get_mut(parent).unwrap().side_chats.menu = None;
        let summaries: Vec<_> = self
            .side_chat_summaries(parent)
            .filter(|summary| !self.stash.contains(&summary.id))
            .map(|summary| (summary.id.clone(), summary.name.clone()))
            .collect();
        for (id, name) in summaries.into_iter().rev() {
            if self.workspaces[parent].side_chats.index_of(&id).is_none() {
                self.add_side_chat(parent, id, name, true, window, cx);
            }
        }
        if self.workspaces[parent]
            .side_chats
            .active()
            .is_some_and(|side| side.saved)
        {
            self.watch_side_chat(parent, window, cx);
        }
    }

    fn activate_side_chat(
        &mut self,
        parent: &ThreadId,
        index: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.side_chat_updates = None;
        self.suggestions = Default::default();
        let sides = &mut self.workspaces.get_mut(parent).unwrap().side_chats;
        sides.active = index;
        sides.menu = None;
        if let Some(side) = sides.active() {
            side.draft.focus_handle(cx).focus(window);
            if side.saved {
                self.watch_side_chat(parent, window, cx);
            }
        } else {
            self.focus_workspace(window, cx);
        }
        cx.notify();
    }

    fn show_side_chat(&mut self, window: &mut Window) {
        let wide = window.viewport_size().width >= NARROW_VIEWPORT_WIDTH;
        if !self.right_sidebar.is_open(wide) {
            self.right_sidebar.toggle(false);
        }
    }

    pub(super) fn select_side_chat(
        &mut self,
        parent: &ThreadId,
        id: &ThreadId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.current.as_ref().map(|thread| &thread.id) != Some(parent) {
            return;
        }
        let index = match self.workspaces[parent].side_chats.index_of(id) {
            Some(index) => index,
            None => {
                let Some(summary) = self.threads.iter().find(|summary| &summary.id == id) else {
                    return;
                };
                let name = summary.name.clone();
                if let Err(error) = self.stash.set(id, false) {
                    self.report_error(format!("Could not reopen side chat. {error}"), cx);
                    return;
                }
                self.add_side_chat(parent, id.clone(), name, true, window, cx)
            }
        };
        self.show_side_chat(window);
        self.activate_side_chat(parent, index, window, cx);
    }

    pub(super) fn reveal_side_chat_needing_input(
        &mut self,
        parent: &ThreadId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let pending_open = self
            .side_chat_summaries(parent)
            .find(|summary| needs_attention(summary) && !self.stash.contains(&summary.id))
            .map(|summary| summary.id.clone());
        if let Some(id) = pending_open {
            self.select_side_chat(parent, &id, window, cx);
        } else {
            self.show_side_chat(window);
            cx.notify();
        }
    }

    pub(super) fn new_side_chat(
        &mut self,
        parent: &ThreadId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let id = ThreadId(format!(
            "{MULTIPLE_ID_PREFIX}{}:{}",
            Uuid::new_v4(),
            parent.0
        ));
        let sides = &self.workspaces[parent].side_chats;
        let used_names: HashSet<_> = self
            .side_chat_summaries(parent)
            .map(|summary| summary.name.as_str())
            .chain(sides.open.iter().map(|side| side.name.as_str()))
            .collect();
        let parent_name = &self.current.as_ref().unwrap().name;
        let name = (1..)
            .map(|number| format!("Side chat {number} · {parent_name}"))
            .find(|name| !used_names.contains(name.as_str()))
            .unwrap();
        if !self.side_chat_requests.contains(parent)
            && let Err(error) = self.side_chat_requests.set(parent, true)
        {
            self.report_error(
                format!("Could not remember the side chat request. {error}"),
                cx,
            );
        }
        let index = self.add_side_chat(parent, id, name, false, window, cx);
        self.show_side_chat(window);
        self.activate_side_chat(parent, index, window, cx);
    }

    pub(super) fn open_side_chat(
        &mut self,
        prompt: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let parent = self.current.as_ref().unwrap().id.clone();
        self.new_side_chat(&parent, window, cx);
        if !prompt.is_empty()
            && let Err(error) = self.send_side_message(&parent, prompt, window, cx)
        {
            let side = self.workspaces[&parent].side_chats.active().unwrap();
            side.draft.update(cx, |input, cx| {
                input.set_value(prompt.to_owned(), window, cx)
            });
            self.set_side_error(&side.id.clone(), error.to_string(), cx);
        }
        self.prompt
            .update(cx, |input, cx| input.set_value("", window, cx));
        cx.notify();
    }

    fn close_side_chat(&mut self, parent: &ThreadId, window: &mut Window, cx: &mut Context<Self>) {
        let sides = &mut self.workspaces.get_mut(parent).unwrap().side_chats;
        let Some(side) = sides.active() else {
            return;
        };
        if side.saved
            && let Err(error) = self.stash.set(&side.id, true)
        {
            self.report_error(format!("Could not close side chat. {error}"), cx);
            return;
        }
        let index = sides.remove_active();
        self.activate_side_chat(parent, index, window, cx);
    }

    pub(super) fn submit_side_chat(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(parent) = self.current.as_ref().map(|thread| thread.id.clone()) else {
            return;
        };
        let Some(side) = self.workspaces[&parent].side_chats.active() else {
            return;
        };
        let id = side.id.clone();
        let draft = side.draft.clone();
        let prompt = draft.read(cx).value();
        if prompt.trim().is_empty() {
            return;
        }
        if let Err(error) = self.send_side_message(&parent, &prompt, window, cx) {
            self.set_side_error(&id, error.to_string(), cx);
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
        let workspace = &self.workspaces[parent];
        if !workspace.root.is_dir() {
            return Err(huggler::Error::Invalid(
                "Restore the checkout before sending a side message.".into(),
            ));
        }
        let side = workspace.side_chats.active().unwrap();
        let id = side.id.clone();
        let exists = side.saved
            || match self.runtime.detail(&id, None, "", 1) {
                Ok(_) => true,
                Err(huggler::Error::NotFound(_)) => false,
                Err(error) => return Err(error),
            };
        let name = side.name.clone();
        let prompt = suggestions::provider_text(prompt);
        let enqueue = || Action::Enqueue {
            text: prompt.to_string(),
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
                    name: name.clone(),
                    instance,
                    model,
                    mode: ForkMode::Portable,
                    text: prompt.to_string(),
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
                        name: name.clone(),
                        model,
                        instance,
                        options,
                    },
                })?;
                enqueue()
            }
        };
        let result = self.runtime.dispatch(Command {
            id: CommandId(Uuid::new_v4().to_string()),
            thread_id: id.clone(),
            action,
        });
        // A fresh session can be created before its first enqueue succeeds.
        if result.is_ok() || self.runtime.detail(&id, None, "", 1).is_ok() {
            let side = self
                .workspaces
                .get_mut(parent)
                .unwrap()
                .side_chats
                .active_mut()
                .unwrap();
            side.saved = true;
            if result.is_ok() {
                side.scroll.scroll_to_bottom();
            }
            self.watch_side_chat(parent, window, cx);
        }
        result?;
        Ok(())
    }

    pub(super) fn set_side_error(&mut self, id: &ThreadId, error: String, cx: &mut Context<Self>) {
        if let Some(side) = side_chat_parent(id)
            .and_then(|parent| self.workspaces.get_mut(&ThreadId(parent.to_owned())))
            .and_then(|workspace| {
                workspace
                    .side_chats
                    .open
                    .iter_mut()
                    .find(|side| &side.id == id)
            })
        {
            side.error = Some(error);
            side.scroll.scroll_to_bottom();
            cx.notify();
        }
    }

    fn refresh_side_chat(
        &mut self,
        id: &ThreadId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> huggler::Result<i64> {
        let parent = ThreadId(side_chat_parent(id).unwrap().to_owned());
        let detail = self.runtime.detail(id, None, "", HISTORY_LIMIT)?;
        let side = self
            .workspaces
            .get_mut(&parent)
            .unwrap()
            .side_chats
            .active_mut()
            .unwrap();
        debug_assert_eq!(&side.id, id);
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
        let id = self.workspaces[parent]
            .side_chats
            .active()
            .unwrap()
            .id
            .clone();
        let mut cursor = match self.refresh_side_chat(&id, window, cx) {
            Ok(cursor) => cursor,
            Err(error) => {
                self.set_side_error(&id, error.to_string(), cx);
                return;
            }
        };
        let runtime = self.runtime.clone();
        let subscription = cx.spawn_in(window, async move |view, cx| {
            loop {
                let change = runtime.wait_for_change(&id, cursor).await;
                match view.update_in(cx, |view, window, cx| {
                    let result = change.and_then(|_| view.refresh_side_chat(&id, window, cx));
                    if let Err(error) = &result {
                        view.set_side_error(&id, error.to_string(), cx);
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

    fn side_chat_menu_entries(&self, parent: &ThreadId) -> Vec<SideChatMenuEntry> {
        let sides = &self.workspaces[parent].side_chats;
        let summaries: HashMap<_, _> = self
            .side_chat_summaries(parent)
            .map(|summary| (&summary.id, summary))
            .collect();
        let open = sides
            .open
            .iter()
            .enumerate()
            .map(|(index, side)| SideChatMenuEntry {
                id: side.id.clone(),
                label: side.name.clone(),
                selected: index == sides.active,
                pending: summaries
                    .get(&side.id)
                    .is_some_and(|summary| needs_attention(summary)),
            });
        let closed = self
            .side_chat_summaries(parent)
            .filter(|summary| self.stash.contains(&summary.id))
            .map(|summary| SideChatMenuEntry {
                id: summary.id.clone(),
                label: format!("Reopen {}", summary.name),
                selected: false,
                pending: needs_attention(summary),
            });
        open.chain(closed).collect()
    }

    fn open_side_chat_menu(
        &mut self,
        parent: &ThreadId,
        keyboard: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let entries = self.side_chat_menu_entries(parent);
        if entries.is_empty() {
            return;
        }
        let focus = if keyboard {
            window.focused(cx)
        } else {
            self.workspaces[parent]
                .side_chats
                .active()
                .map(|side| side.draft.focus_handle(cx))
                .or_else(|| Some(self.prompt.focus_handle(cx)))
        };
        let view = cx.weak_entity();
        let menu = PopupMenu::build(window, cx, |menu, _, cx| {
            let mut menu = menu
                .check_side(Side::Right)
                .max_w(px(300.))
                .max_h(px(300.))
                .scrollable(true)
                .when_some(focus, PopupMenu::action_context);
            for entry in entries {
                let (view, parent) = (view.clone(), parent.clone());
                let id = entry.id;
                menu = menu.item(
                    PopupMenuItem::new(entry.label)
                        .checked(entry.selected)
                        .when(entry.pending, |item| {
                            item.icon(sidebar::Section::Attention.icon(cx))
                        })
                        .on_click(move |_, window, cx| {
                            let (view, parent, id) = (view.clone(), parent.clone(), id.clone());
                            // Move focus to the selected draft after the menu restores its trigger focus.
                            window.defer(cx, move |window, cx| {
                                let _ = view.update(cx, |view, cx| {
                                    view.select_side_chat(&parent, &id, window, cx);
                                });
                            });
                        }),
                );
            }
            menu
        });
        let target = parent.clone();
        cx.subscribe(&menu, move |view, _, _: &DismissEvent, cx| {
            view.workspaces.get_mut(&target).unwrap().side_chats.menu = None;
            cx.notify();
        })
        .detach();
        menu.focus_handle(cx).focus(window);
        self.workspaces.get_mut(parent).unwrap().side_chats.menu = Some(menu);
        cx.notify();
    }

    fn side_chat_header(&self, parent: &ThreadId, cx: &Context<Self>) -> Div {
        let sides = &self.workspaces[parent].side_chats;
        let active = sides.active();
        let label = active.map_or("Side chats", |side| &side.name).to_owned();
        let has_chats = active.is_some()
            || self
                .side_chat_summaries(parent)
                .any(|summary| self.stash.contains(&summary.id));
        let keyboard_parent = parent.clone();
        let mouse_parent = parent.clone();
        let selector = Button::new("switch-side-chat")
            .small()
            .ghost()
            .compact()
            .w_full()
            .min_w_0()
            .justify_start()
            .child(
                h_flex()
                    .min_w_0()
                    .gap_1p5()
                    .child(div().min_w_0().truncate().child(label))
                    .child(Icon::new(IconName::ChevronDown).xsmall().flex_shrink_0()),
            )
            .tooltip("Switch or reopen a side chat")
            .on_click(cx.listener(move |view, event: &ClickEvent, window, cx| {
                if event.is_keyboard() {
                    view.open_side_chat_menu(&keyboard_parent, true, window, cx);
                }
            }));
        let picker = Popover::new("side-chat-picker")
            .appearance(false)
            .overlay_closable(false)
            .trigger(selector)
            .open(sides.menu.is_some())
            .on_open_change(cx.listener(move |view, open, window, cx| {
                if *open {
                    view.open_side_chat_menu(&mouse_parent, false, window, cx);
                } else {
                    view.workspaces
                        .get_mut(&mouse_parent)
                        .unwrap()
                        .side_chats
                        .menu = None;
                    cx.notify();
                }
            }));
        let picker = if let Some(menu) = &sides.menu {
            picker.child(menu.clone())
        } else {
            picker
        };
        let create_parent = parent.clone();
        let close_parent = parent.clone();
        h_flex()
            .min_w_0()
            .flex_shrink_0()
            .gap_1()
            .px_2()
            .py_1()
            .border_b_1()
            .border_color(cx.theme().border)
            .when(
                self.side_chat_summaries(parent).any(needs_attention),
                |header| {
                    header.child(control!(
                        "Side chat needs input",
                        div()
                            .id("side-chat-attention")
                            .child(sidebar::Section::Attention.icon(cx))
                            .tooltip(|window, cx| {
                                gpui_component::tooltip::Tooltip::new("Side chat needs input")
                                    .build(window, cx)
                            })
                    ))
                },
            )
            .child(div().flex_1().min_w_0().overflow_hidden().map(|slot| {
                if has_chats {
                    slot.child(control!("Switch side chat", picker))
                } else {
                    slot.px_1p5().child(hint("Side chats", cx).text_sm())
                }
            }))
            .child(control!(
                "New side chat",
                Button::new("new-side-chat")
                    .flex_shrink_0()
                    .small()
                    .ghost()
                    .icon(IconName::Plus)
                    .tooltip("New side chat")
                    .on_click(cx.listener(move |view, _, window, cx| {
                        view.new_side_chat(&create_parent, window, cx);
                    }))
            ))
            .when(active.is_some(), |header| {
                header.child(control!(
                    "Close side chat",
                    Button::new("close-side-chat")
                        .flex_shrink_0()
                        .small()
                        .ghost()
                        .icon(IconName::Close)
                        .tooltip("Close side chat")
                        .on_click(cx.listener(move |view, _, window, cx| {
                            view.close_side_chat(&close_parent, window, cx);
                        }))
                ))
            })
    }

    pub(super) fn side_chat_panel(
        &self,
        parent: &ThreadId,
        width: Pixels,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let panel = panel_frame(v_flex(), cx).child(self.side_chat_header(parent, cx));
        let Some(side) = self.workspaces[parent].side_chats.active() else {
            return panel.flex_shrink_0();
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
                let text = if is_user {
                    text.as_str()
                } else {
                    follow_ups::split(text).0
                };
                let content = if is_user {
                    let max_width = (width - px(24.)) * 0.88;
                    let caption = markdown_view::caption(
                        format!("side-user-{}", message.id.0),
                        text,
                        (max_width - rems(1.5).to_pixels(window.rem_size())).max(px(0.)),
                        None,
                        window,
                        cx,
                    );
                    h_flex().justify_end().child(
                        div()
                            .max_w(max_width)
                            .bg(cx.theme().muted)
                            .rounded_xl()
                            .px_3()
                            .py_2()
                            .child(caption.unwrap_or_else(|| div().child(text.to_owned()))),
                    )
                } else {
                    markdown_view::prose(
                        format!("side-{}", message.id.0),
                        text,
                        markdown_view::ResponseRenderContext {
                            pull_requests: None,
                            pull_request_repositories: &[],
                            run: &message.run_id,
                            checkout: None,
                            desktop: None,
                            executor: &self.executor,
                            preview_scroll: markdown_view::PreviewScroll::Immediate(
                                side.scroll.clone(),
                            ),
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
            let streaming = follow_ups::visible_stream(&detail.streaming_text);
            if !streaming.is_empty() {
                history = history.child(markdown_view::Markdown::message(streaming).render(
                    format!("side-stream-{}", side.id.0),
                    streaming,
                    None,
                    window,
                    cx,
                ));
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
                            Err(error) => view.set_side_error(&id, error.to_string(), cx),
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
        history = history.children(
            side.error
                .iter()
                .map(|error| conversation_error_response(error, cx)),
        );
        panel
            .flex_1()
            // Keep the composer usable when the bottom panel shortens the sidebar overlay.
            .min_h(rems(10.))
            .child(history)
            .child(
                Self::composer_surface(cx)
                    .flex_shrink_0()
                    .p_2()
                    .mx_2()
                    .mb_2()
                    .child(
                        h_flex()
                            .items_end()
                            .gap_1()
                            .child(
                                self.message_input(
                                    suggestions::Composer::SideChat,
                                    &side.draft,
                                    window,
                                    cx,
                                )
                                .flex_1()
                                .min_w_0(),
                            )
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
    use super::{ThreadId, command_prompt, side_chat_parent};

    #[test]
    fn resolves_the_parent_for_legacy_and_multiple_side_chats() {
        let parent = "imported:thread";
        for id in [
            "bear-side-chat:imported:thread",
            "bear-side-chat-v2:first:imported:thread",
            "bear-side-chat-v2:second:imported:thread",
        ] {
            assert_eq!(side_chat_parent(&ThreadId(id.into())), Some(parent));
        }
        assert_eq!(side_chat_parent(&ThreadId(parent.into())), None);
    }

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
