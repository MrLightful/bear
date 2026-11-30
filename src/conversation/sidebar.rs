use super::*;
use huggler::RunStatus;

use std::time::Instant;

pub(super) struct Sidebar {
    pub(super) width: f32,
    pub(super) focus: FocusHandle,
    open: Option<bool>,
    transition: Option<(Instant, f32)>,
}

impl Sidebar {
    pub(super) fn new(width: f32, cx: &mut App) -> Self {
        Self {
            width,
            focus: cx.focus_handle(),
            open: None,
            transition: None,
        }
    }

    pub(super) fn is_open(&self, default: bool) -> bool {
        self.open.unwrap_or(default)
    }

    fn progress(&self, open: bool) -> f32 {
        let target = if open { 1.0 } else { 0.0 };
        let Some((start, from)) = self.transition else {
            return target;
        };
        let elapsed = (start.elapsed().as_secs_f32() / 0.18).min(1.0);
        target + (from - target) * (1.0 - elapsed).powi(3)
    }

    pub(super) fn toggle(&mut self, was_open: bool) {
        let from = self.progress(was_open);
        self.open = Some(!was_open);
        self.transition = Some((Instant::now(), from));
        #[cfg(target_os = "macos")]
        if objc2_app_kit::NSWorkspace::sharedWorkspace().accessibilityDisplayShouldReduceMotion() {
            self.transition = None;
        }
    }

    pub(super) fn fraction(&mut self, default: bool, window: &mut Window) -> f32 {
        let open = self.is_open(default);
        let fraction = self.progress(open);
        if fraction == if open { 1.0 } else { 0.0 } {
            self.transition = None;
        } else {
            window.request_animation_frame();
        }
        fraction
    }
}

#[derive(Clone, Copy)]
pub(super) enum SidebarEdge {
    Left,
    Right,
}

impl SidebarEdge {
    pub(super) fn max_width(
        self,
        viewport: f32,
        narrow: bool,
        opposite_width: f32,
        opposite_fraction: f32,
    ) -> f32 {
        // The narrow right sidebar overlays the conversation. Wide windows share
        // the remaining space equally when both preferred widths cannot fit.
        match (narrow, self) {
            (true, Self::Right) => viewport - 160.,
            (true, Self::Left) => viewport - 400.,
            (false, _) => {
                let available = viewport - 400.;
                available - opposite_width.min(available / 2.) * opposite_fraction
            }
        }
        .max(160.)
    }

    pub(super) fn handle(
        self,
        name: &'static str,
        width: f32,
        max_width: f32,
        narrow: bool,
        window: &mut Window,
        cx: &mut Context<Desktop>,
    ) -> Div {
        let handle = crate::ui::resize_handle(name, window, cx)
            .size_full()
            .occlude()
            .cursor_col_resize()
            .tooltip(move |window, cx| {
                gpui_component::tooltip::Tooltip::new(format!(
                    "{name} with the Left and Right arrow keys"
                ))
                .build(window, cx)
            })
            .on_key_down(cx.listener(move |view, event: &KeyDownEvent, _, cx| {
                if event.keystroke.modifiers.modified() {
                    return;
                }
                let delta = match event.keystroke.key.as_str() {
                    "left" => -16.,
                    "right" => 16.,
                    _ => return,
                };
                match self {
                    Self::Left => view.navigation.width = (width + delta).clamp(160., max_width),
                    Self::Right => {
                        view.right_sidebar.width = (width - delta).clamp(160., max_width);
                    }
                }
                cx.stop_propagation();
                cx.notify();
            }))
            .hover(|style| style.bg(cx.theme().border))
            .on_drag(self, |_, _, _, cx| cx.new(|_| EmptyView));
        control!(name, handle)
            .absolute()
            .top_0()
            .bottom_0()
            .w(px(8.))
            .map(|handle| match self {
                Self::Left => handle.left(px(width - 4.)),
                Self::Right => handle
                    .right(px(width - 4.))
                    .when(narrow, |handle| handle.top_10()),
            })
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub(super) enum Section {
    Attention,
    Ready,
    Working,
    Settled,
    Stash,
}

impl Section {
    fn label(self) -> &'static str {
        match self {
            Self::Attention => "Needs attention",
            Self::Ready => "Ready",
            Self::Working => "Working",
            Self::Settled => "Settled",
            Self::Stash => "Stash",
        }
    }

    pub(super) fn icon(self, cx: &App) -> Icon {
        let (icon, light, dark) = match self {
            Self::Attention => (IconName::TriangleAlert, 0x9a470c, 0xf6aa61),
            Self::Ready => (IconName::ArrowRight, 0x177243, 0x63ce91),
            Self::Working => (IconName::LoaderCircle, 0x285eaa, 0x7fb3ff),
            Self::Settled => (IconName::Check, 0x5d6576, 0xaaa7bc),
            Self::Stash => {
                return Icon::new(IconName::Inbox)
                    .small()
                    .text_color(cx.theme().muted_foreground);
            }
        };
        Icon::new(icon)
            .small()
            .text_color(rgb(if cx.theme().is_dark() { dark } else { light }))
    }
}

fn activity(thread: &ConversationSummary, stashed: bool) -> (Section, &'static str) {
    if thread.needs_approval {
        return (Section::Attention, "Approval requested");
    }
    if thread.needs_answer {
        return (Section::Attention, "Answer requested");
    }
    if stashed {
        return (Section::Stash, "Stashed");
    }
    if thread.settled {
        return (Section::Settled, "Settled");
    }
    match thread.status {
        Some(RunStatus::Failed) => (Section::Attention, "Run failed"),
        Some(RunStatus::Queued) if thread.queue_held => (Section::Attention, "Queue paused"),
        Some(RunStatus::Queued) => (Section::Working, "Queued"),
        Some(RunStatus::Starting) => (Section::Working, "Starting"),
        Some(RunStatus::Running) => (Section::Working, "Running"),
        Some(RunStatus::Waiting) => (Section::Working, "Finishing"),
        _ if thread.active_children => (Section::Working, "Subagent working"),
        Some(RunStatus::Interrupted) => (Section::Ready, "Stopped"),
        Some(RunStatus::Completed) => (Section::Ready, "Completed"),
        None => (Section::Ready, "New conversation"),
    }
}

impl Desktop {
    pub(super) fn conversation_sidebar(
        &self,
        width: f32,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let scroll = window
            .use_keyed_state("threads-scroll", cx, |_, _| ScrollHandle::new())
            .read(cx)
            .clone();
        let mut list = crate::ui::keyboard_scroll_area("threads", &scroll, window, cx)
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .overflow_y_scroll();
        let side_chats_needing_attention: HashSet<_> = self
            .threads
            .iter()
            .filter(|thread| side_chat::needs_attention(thread))
            .filter_map(|thread| side_chat::side_chat_parent(&thread.id))
            .collect();
        let mut grouped: HashMap<Section, Vec<_>> = HashMap::new();
        for thread in &self.threads {
            if side_chat::is_side_chat(&thread.id) {
                continue;
            }
            // Opening a conversation and queuing its first message publish
            // separate updates. Skip the transient row without a run.
            if thread.status.is_none() && self.pending_first_messages.contains(&thread.id) {
                continue;
            }
            let stashed = self.stash.contains(&thread.id);
            let side_attention = side_chats_needing_attention.contains(thread.id.0.as_str());
            let (section, status) =
                if side_attention && !thread.needs_approval && !thread.needs_answer {
                    (Section::Attention, "Side chat needs input")
                } else {
                    activity(thread, stashed)
                };
            grouped
                .entry(section)
                .or_default()
                .push((thread, status, stashed, side_attention));
        }
        for section in [
            Section::Attention,
            Section::Ready,
            Section::Working,
            Section::Stash,
            Section::Settled,
        ] {
            // Keep the space above the lower groups even when Working is empty.
            if section == Section::Working {
                list = list.child(div().flex_grow());
            }
            let Some(rows) = grouped.remove(&section) else {
                continue;
            };

            let title = section.label();
            let count = rows.len();
            let selected = self
                .current
                .as_ref()
                .filter(|_| self.local_workspace_visible())
                .map(|t| &t.id);
            // Before the user toggles a lower group, keep just the open thread visible.
            let expanded = self.expanded_sections.get(&section).copied();
            let visible = |thread: &ConversationSummary| {
                expanded.unwrap_or(
                    matches!(section, Section::Attention | Section::Ready)
                        || Some(&thread.id) == selected,
                )
            };
            let fully_expanded = rows.iter().all(|(thread, _, _, _)| visible(thread));
            let header = Button::new(SharedString::from(format!("toggle-{title}")))
                .w_full()
                .small()
                .compact()
                .ghost()
                .justify_start()
                .child(
                    h_flex()
                        // Fit inside the sidebar padding, border, and compact button padding.
                        .w(px(width - 37.))
                        .gap_1p5()
                        .child(section.icon(cx))
                        .child(
                            div().min_w_0().flex_1().overflow_hidden().child(
                                div()
                                    .w_full()
                                    .truncate()
                                    .text_xs()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(cx.theme().muted_foreground)
                                    .child(format!("{title} ({count})")),
                            ),
                        )
                        .child(
                            Icon::new(if fully_expanded {
                                IconName::ChevronDown
                            } else {
                                IconName::ChevronRight
                            })
                            .xsmall()
                            .text_color(cx.theme().muted_foreground),
                        ),
                )
                .on_click(cx.listener(move |view, _, _, cx| {
                    view.expanded_sections.insert(section, !fully_expanded);
                    cx.notify();
                }));
            let group = v_flex()
                .flex_shrink_0()
                .pb_3()
                .gap_1()
                .child(control!(format!("section/{title}/{count}"), header))
                .children(
                    rows.into_iter()
                        .filter(|(thread, _, _, _)| visible(thread))
                        .map(|(thread, status, stashed, side_attention)| {
                            self.sidebar_row(
                                thread,
                                (section, status),
                                stashed,
                                side_attention,
                                width,
                                cx,
                            )
                        }),
                );
            list = list.child(group);
        }
        list
    }

    fn sidebar_row(
        &self,
        thread: &ConversationSummary,
        (section, status): (Section, &'static str),
        stashed: bool,
        side_attention: bool,
        width: f32,
        cx: &Context<Self>,
    ) -> Div {
        let id = thread.id.clone();
        let selected =
            self.local_workspace_visible() && self.current.as_ref().is_some_and(|t| t.id == id);
        let attention = section == Section::Attention;
        let can_stash = !thread.settled
            && !stashed
            && !thread.needs_approval
            && !thread.needs_answer
            && !side_attention;
        // Button measures its custom label at its intrinsic width. Bound it to the
        // space inside the sidebar and row padding so long names get an ellipsis.
        let content = v_flex()
            .w(px(width - if can_stash { 108. } else { 76. }))
            .items_start()
            .child(
                div()
                    .w_full()
                    .truncate()
                    .text_size(crate::ui::control_text_size())
                    .when(selected, |title| title.font_weight(FontWeight::SEMIBOLD))
                    .child(thread.name.clone()),
            )
            .when(attention, |row| {
                row.child(
                    div()
                        .text_xs()
                        .text_color(cx.theme().muted_foreground)
                        .child(status),
                )
            });
        let settled = thread.settled;
        let action = if settled { "Unsettle" } else { "Settle" };
        let group = "conversation-row";
        let enabled = settled
            || (!thread.needs_approval
                && !thread.needs_answer
                && !side_attention
                && !thread.active_children
                && thread.status.is_none_or(RunStatus::terminal));
        let stash_action = if stashed { "Unstash" } else { "Stash" };
        let target = id.clone();
        let name = thread.name.clone();
        let stash = control!(
            format!("{stash_action}/{}", thread.name),
            Button::new(SharedString::from(format!("stash-{}", thread.id.0)))
                .ghost()
                .small()
                .opacity(0.)
                .group_hover(group, |style| style.opacity(1.))
                .focus(|style| style.opacity(1.))
                .icon(if stashed {
                    IconName::Undo2
                } else {
                    IconName::Inbox
                })
                .tooltip(stash_action)
                .on_click(cx.listener(move |view, _, window, cx| {
                    cx.stop_propagation();
                    if let Err(error) = view.stash.set(&target, !stashed) {
                        window.push_notification(
                            Notification::error(format!("{name}: {error}"))
                                .title(format!("Could not {}", stash_action.to_lowercase())),
                            cx,
                        );
                    }
                    cx.notify();
                }))
        );
        let target = id.clone();
        let settlement = control!(
            format!("{action}/{}", thread.name),
            Button::new(SharedString::from(format!("settlement-{}", thread.id.0)))
                .ghost()
                .small()
                .compact()
                .opacity(0.)
                .group_hover(group, |style| style.opacity(1.))
                .focus(|style| style.opacity(1.))
                .icon(if settled {
                    IconName::Undo2
                } else {
                    IconName::CircleCheck
                })
                .tooltip(action)
                .disabled(!enabled)
                .on_click(cx.listener(move |view, _, _, cx| {
                    cx.stop_propagation();
                    let result = view
                        .runtime
                        .dispatch(Command {
                            id: CommandId(Uuid::new_v4().to_string()),
                            thread_id: target.clone(),
                            action: Action::SetSettled { settled: !settled },
                        })
                        .map(|_| ());
                    view.report(result, cx);
                }))
        );
        control!(
            format!("thread/{}", thread.name),
            Button::new(SharedString::from(id.0.clone()))
                .group(group)
                .w_full()
                .compact()
                .justify_start()
                .when(attention, |button| button.h_10())
                .child(control!(
                    format!("{}/{}/{}", section.label(), thread.name, status),
                    content
                ))
                .when(stashed || can_stash, |button| button.child(stash))
                .when(!stashed, |button| button.child(settlement))
                .tooltip(format!("{} · {status}", thread.name))
                .ghost()
                .selected(selected)
                .on_click(cx.listener(move |view, _, window, cx| {
                    if !view.leave_settings(cx) {
                        return;
                    }
                    let result = view.select(id.clone(), window, cx);
                    if result.is_ok() && status == "Side chat needs input" {
                        view.reveal_side_chat_needing_input(&id, window, cx);
                    }
                    view.report(result, cx);
                })),
        )
    }
}
