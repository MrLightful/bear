use super::*;
use crate::app_updates::{self, CheckStatus, InstallStatus, UpdateChecker};
use huggler::RunStatus;

use std::time::Instant;

impl Desktop {
    pub(super) fn navigation_brand(&self, cx: &Context<Self>) -> Div {
        let checker = self.update_checker.read(cx);
        h_flex()
            .h_7()
            .justify_start()
            .gap_2()
            .child(
                control!(
                    "Bear logo",
                    svg()
                        .path("icons/bear-wordmark.svg")
                        .w_full()
                        .h_6()
                        .text_color(cx.theme().foreground)
                )
                .w(rems(5.25))
                .min_w_0(),
            )
            .when_some(checker.available.as_ref(), |brand, update| {
                let (_name, label, tooltip) = match &checker.install_status {
                    InstallStatus::Installing => (
                        "Installing update",
                        "Installing…",
                        format!("Installing Bear {}", update.version),
                    ),
                    InstallStatus::Installed => (
                        "Update installed",
                        "Installed",
                        format!("Quit and reopen Bear to use {}", update.version),
                    ),
                    InstallStatus::Failed(error) => ("Update Bear", "Retry update", error.clone()),
                    InstallStatus::Idle if checker.can_install() => (
                        "Update Bear",
                        "Update",
                        format!("Install Bear {}", update.version),
                    ),
                    InstallStatus::Idle => (
                        "Download Bear",
                        "Download",
                        format!("Download Bear {}", update.version),
                    ),
                };
                let manual_download = (!checker.can_install()).then(|| update.release_url.clone());
                let update_checker = self.update_checker.clone();
                brand.child(
                    control!(
                        _name,
                        Button::new("update-bear")
                            .small()
                            .compact()
                            .primary()
                            .label(label)
                            .tooltip(tooltip)
                            .disabled(
                                checker.install_locked() || checker.status == CheckStatus::Checking
                            )
                            .on_click(move |_, _, cx| {
                                if let Some(url) = &manual_download {
                                    app_updates::open_release(url, cx);
                                } else {
                                    update_checker.update(cx, UpdateChecker::install);
                                }
                            })
                    )
                    .flex_shrink_0(),
                )
            })
    }
}

pub(super) struct ConversationCheckout {
    pub(super) root: PathBuf,
    pub(super) main_worktree: Option<PathBuf>,
}

pub(super) fn conversation_checkout(
    runtime: &Huggler,
    id: &ThreadId,
    saved_checkouts: &[PathBuf],
    archived_sources: &mut Option<HashMap<PathBuf, PathBuf>>,
) -> huggler::Result<ConversationCheckout> {
    let root = runtime.thread_checkout(id)?;
    let main_worktree = if root.join(".git").is_file() {
        git::main_worktree(&root).ok()
    } else if !root.exists() && runtime.thread_checkout_is_archived(id).unwrap_or(false) {
        archived_sources
            .get_or_insert_with(|| archived_worktree_sources(runtime, saved_checkouts))
            .get(&root)
            .cloned()
    } else {
        None
    };
    Ok(ConversationCheckout {
        root,
        main_worktree,
    })
}

// Git removes archived checkouts, but Huggler keeps their allocations.
fn archived_worktree_sources(
    runtime: &Huggler,
    saved_checkouts: &[PathBuf],
) -> HashMap<PathBuf, PathBuf> {
    let mut sources = HashMap::new();
    for checkout in saved_checkouts {
        // Explicit associations for launches from saved linked checkouts take
        // precedence. For older launches, use the saved main checkout.
        if !git::main_worktree(checkout).is_ok_and(|main| main == *checkout) {
            continue;
        }
        if let Ok(project) = runtime.open_project(checkout)
            && let Ok(worktrees) = runtime.allocated_workspaces(&project.id)
        {
            sources.extend(
                worktrees
                    .into_iter()
                    .map(|worktree| (worktree.root, checkout.clone())),
            );
        }
    }
    sources
}

pub(super) struct Sidebar {
    pub(super) width: f32,
    pub(super) focus: FocusHandle,
    open: Option<bool>,
    transition: PanelTransition,
}

impl Sidebar {
    pub(super) fn new(width: f32, cx: &mut App) -> Self {
        Self {
            width,
            focus: cx.focus_handle(),
            open: None,
            transition: PanelTransition::default(),
        }
    }

    pub(super) fn is_open(&self, default: bool) -> bool {
        self.open.unwrap_or(default)
    }

    pub(super) fn toggle(&mut self, was_open: bool) {
        self.transition.retarget(was_open);
        self.open = Some(!was_open);
    }

    pub(super) fn fraction(&mut self, default: bool, window: &mut Window) -> f32 {
        let open = self.is_open(default);
        self.transition.fraction(open, window)
    }
}

#[derive(Default)]
pub(super) struct PanelTransition(Option<(Instant, f32)>);

impl PanelTransition {
    fn progress(&self, open: bool) -> f32 {
        let target = if open { 1.0 } else { 0.0 };
        let Some((start, from)) = self.0 else {
            return target;
        };
        let elapsed = (start.elapsed().as_secs_f32() / 0.18).min(1.0);
        target + (from - target) * (1.0 - elapsed).powi(3)
    }

    pub(super) fn retarget(&mut self, was_open: bool) {
        let from = self.progress(was_open);
        self.0 = (!prefers_reduced_motion()).then(|| (Instant::now(), from));
    }

    pub(super) fn fraction(&mut self, open: bool, window: &mut Window) -> f32 {
        let fraction = self.progress(open);
        if fraction == if open { 1.0 } else { 0.0 } {
            self.0 = None;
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
        window: &mut Window,
        cx: &mut Context<Desktop>,
    ) -> Div {
        let handle = crate::ui::resize_handle(name, Axis::Horizontal, window, cx)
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
            .on_drag(self, |_, _, _, cx| cx.new(|_| EmptyView));
        control!(name, handle)
            .absolute()
            .top(PANEL_GAP)
            .bottom(PANEL_GAP)
            .w(PANEL_GAP)
            .map(|handle| match self {
                Self::Left => handle.left(px(width) + PANEL_GAP),
                Self::Right => handle.right(px(width) + PANEL_GAP),
            })
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub(super) enum Section {
    Attention,
    Ready,
    Working,
    Archived,
    Stash,
}

impl Section {
    fn label(self) -> &'static str {
        match self {
            Self::Attention => "Needs attention",
            Self::Ready => "Ready",
            Self::Working => "Working",
            Self::Archived => "Archived",
            Self::Stash => "Stash",
        }
    }

    pub(super) fn icon(self, cx: &App) -> Icon {
        let (icon, light, dark) = match self {
            Self::Attention => (IconName::TriangleAlert, 0x9a470c, 0xf6aa61),
            Self::Ready => (IconName::ArrowRight, 0x177243, 0x63ce91),
            Self::Working => (IconName::LoaderCircle, 0x285eaa, 0x7fb3ff),
            Self::Archived => (IconName::Check, 0x5d6576, 0xaaa7bc),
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

pub(super) fn is_archived(thread: &ConversationSummary) -> bool {
    thread.settled && !side_chat::is_side_chat(&thread.id)
}

fn archive_count_label(count: usize) -> String {
    match count {
        0..=999 => count.to_string(),
        1_000..=999_999 => format!("{}K+", count / 1_000),
        _ => format!("{}M+", count / 1_000_000),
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
        return (Section::Archived, "Archived");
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

// Short sidebars use flex layout to pin the lower groups to the bottom.
const VIRTUAL_SIDEBAR_THRESHOLD: usize = 64;

#[derive(Clone, Copy)]
enum SidebarRow {
    Section(Section, usize, bool),
    Thread(usize, Section, &'static str, bool, bool),
    Spacer,
    SectionGap,
    Archive(usize),
}

impl Desktop {
    pub(super) fn conversation_sidebar(
        &self,
        width: f32,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let side_chats_needing_attention: HashSet<_> = self
            .threads
            .iter()
            .filter(|thread| side_chat::needs_attention(thread))
            .filter_map(|thread| side_chat::side_chat_parent(&thread.id))
            .collect();
        let mut archived_count = 0;
        let mut grouped: HashMap<Section, Vec<_>> = HashMap::new();
        for (index, thread) in self.threads.iter().enumerate() {
            if side_chat::is_side_chat(&thread.id) || self.project_is_archived(&thread.id, cx) {
                continue;
            }
            archived_count += usize::from(thread.settled);
            if self.archive.optimistic_archives.contains_key(&thread.id) {
                continue;
            }
            // Opening a conversation and queuing its first message publish
            // separate updates. Skip the transient row without a run.
            if thread.status.is_none() && self.pending_first_messages.contains(&thread.id) {
                continue;
            }
            let stashed = !thread.settled && self.stash.contains(&thread.id);
            let side_attention = side_chats_needing_attention.contains(thread.id.0.as_str());
            let (section, status) =
                if side_attention && !thread.needs_approval && !thread.needs_answer {
                    (Section::Attention, "Side chat needs input")
                } else {
                    activity(thread, stashed)
                };
            if section == Section::Archived {
                continue;
            }
            grouped
                .entry(section)
                .or_default()
                .push((index, status, stashed, side_attention));
        }
        let selected = self
            .current
            .as_ref()
            .filter(|_| self.local_workspace_visible());
        let mut sidebar_rows = Vec::new();
        for section in [
            Section::Attention,
            Section::Ready,
            Section::Working,
            Section::Stash,
        ] {
            // Keep the space above the lower groups even when Working is empty.
            if section == Section::Working {
                sidebar_rows.push(SidebarRow::Spacer);
            }
            let Some(rows) = grouped.remove(&section) else {
                continue;
            };

            let expanded = self.expanded_sections.get(&section).copied();
            let visible = |index: usize| {
                expanded.unwrap_or(
                    matches!(section, Section::Attention | Section::Ready)
                        || selected.is_some_and(|thread| thread.id == self.threads[index].id),
                )
            };
            let fully_expanded = rows.iter().all(|(index, _, _, _)| visible(*index));
            sidebar_rows.push(SidebarRow::Section(section, rows.len(), fully_expanded));
            sidebar_rows.extend(rows.into_iter().filter_map(
                |(index, status, stashed, attention)| {
                    visible(index).then_some(SidebarRow::Thread(
                        index, section, status, stashed, attention,
                    ))
                },
            ));
            sidebar_rows.push(SidebarRow::SectionGap);
        }
        sidebar_rows.push(SidebarRow::Archive(archived_count));
        if sidebar_rows.len() >= VIRTUAL_SIDEBAR_THRESHOLD {
            return Self::virtual_sidebar(sidebar_rows, width, window, cx);
        }
        let scroll = window
            .use_keyed_state("threads-scroll", cx, |_, _| ScrollHandle::new())
            .read(cx)
            .clone();
        let mut sidebar = crate::ui::keyboard_scroll_area("threads", &scroll, window, cx)
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .overflow_y_scroll();
        for row in sidebar_rows {
            sidebar = sidebar.child(self.render_sidebar_row(row, width, cx));
        }
        sidebar
    }

    fn virtual_sidebar(
        rows: Vec<SidebarRow>,
        width: f32,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        // Only row kinds affect height. Preserve measured heights when titles
        // or status labels change, and keep the same scroll offset on updates.
        let layout: Vec<_> = rows
            .iter()
            .map(|row| match row {
                SidebarRow::Section(..) => 0,
                SidebarRow::Thread(_, Section::Attention, ..) => 1,
                SidebarRow::Thread(..) => 2,
                SidebarRow::Spacer => 3,
                SidebarRow::SectionGap => 4,
                SidebarRow::Archive(..) => 5,
            })
            .collect();
        let state = window.use_keyed_state("virtual-threads", cx, |_, _| {
            (
                gpui::ListState::new(layout.len(), ListAlignment::Top, px(160.)),
                layout.clone(),
            )
        });
        let list = state.update(cx, |(list, previous), _| {
            if *previous != layout {
                let first = previous
                    .iter()
                    .zip(&layout)
                    .take_while(|(old, new)| old == new)
                    .count();
                let anchor = list.logical_scroll_top();
                list.splice(first..previous.len(), layout.len() - first);
                list.scroll_to(anchor);
                *previous = layout;
            }
            list.clone()
        });
        let focus = window
            .use_keyed_state("threads", cx, |_, cx| {
                cx.focus_handle().tab_index(0).tab_stop(true)
            })
            .read(cx)
            .clone();
        let desktop = cx.weak_entity();
        let keys = list.clone();
        let ring = cx.theme().ring;
        div()
            .id("virtual-threads")
            .track_focus(&focus)
            .border_1()
            .border_color(transparent_black())
            .focus(move |style| style.border_color(ring))
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .on_key_down(move |event, window, cx| {
                if !focus.is_focused(window) || event.keystroke.modifiers.modified() {
                    return;
                }
                let page = keys.viewport_bounds().size.height;
                match event.keystroke.key.as_str() {
                    "up" => keys.scroll_by(px(-32.)),
                    "down" => keys.scroll_by(px(32.)),
                    "pageup" => keys.scroll_by(-page),
                    "pagedown" => keys.scroll_by(page),
                    "home" => keys.scroll_to(ListOffset {
                        item_ix: 0,
                        offset_in_item: px(0.),
                    }),
                    "end" => keys.scroll_to(ListOffset {
                        item_ix: keys.item_count(),
                        offset_in_item: px(0.),
                    }),
                    _ => return,
                }
                window.refresh();
                cx.stop_propagation();
            })
            .child(
                gpui::list(list, move |index, _, cx| {
                    desktop
                        .update(cx, |view, cx| {
                            view.render_sidebar_row(rows[index], width, cx)
                                .into_any_element()
                        })
                        .unwrap_or_else(|_| div().into_any_element())
                })
                .size_full(),
            )
    }

    fn render_sidebar_row(&self, row: SidebarRow, width: f32, cx: &Context<Self>) -> Div {
        match row {
            SidebarRow::Spacer => div().flex_grow(),
            SidebarRow::SectionGap => div().h_3().flex_shrink_0(),
            SidebarRow::Thread(index, section, status, stashed, attention) => {
                div().flex_shrink_0().pt_1().child(self.sidebar_row(
                    &self.threads[index],
                    (section, status),
                    stashed,
                    attention,
                    width,
                    cx,
                ))
            }
            SidebarRow::Section(section, count, fully_expanded) => {
                let title = section.label();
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
                div()
                    .flex_shrink_0()
                    .child(control!(format!("section/{title}/{count}"), header))
            }
            SidebarRow::Archive(count) => {
                let count = archive_count_label(count);
                div().flex_shrink_0().child(control!(
                    format!("section/Archived/{count}"),
                    Button::new("open-archive")
                        .w_full()
                        .small()
                        .compact()
                        .ghost()
                        .justify_start()
                        .selected(self.show_archive)
                        .child(
                            h_flex()
                                .w(px(width - 37.))
                                .gap_1p5()
                                .child(Section::Archived.icon(cx))
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w_0()
                                        .truncate()
                                        .text_xs()
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_color(cx.theme().muted_foreground)
                                        .child(format!("Archived ({count})")),
                                )
                                .child(
                                    Icon::new(IconName::ChevronRight)
                                        .xsmall()
                                        .text_color(cx.theme().muted_foreground),
                                ),
                        )
                        .on_click(cx.listener(|view, _, window, cx| {
                            view.open_archive(window, cx);
                        })),
                ))
            }
        }
    }

    pub(super) fn load_sidebar_checkouts(&mut self, cx: &mut Context<Self>) {
        if self.sidebar_checkout_lookup.is_some()
            || (!self.show_archive
                && !self
                    .settings
                    .read(cx)
                    .saved_projects()
                    .iter()
                    .any(|project| project.legacy_checkout_membership))
        {
            return;
        }
        let mut saved_checkouts: Vec<_> = self
            .settings
            .read(cx)
            .saved_projects()
            .iter()
            .flat_map(|project| project.checkouts().cloned())
            .collect();
        saved_checkouts.sort_unstable();
        if self.sidebar_saved_checkouts != saved_checkouts {
            self.sidebar_checkouts.clear();
            self.sidebar_saved_checkouts.clone_from(&saved_checkouts);
        }
        let ids: HashSet<_> = self
            .threads
            .iter()
            .filter(|thread| !side_chat::is_side_chat(&thread.id))
            .map(|thread| thread.id.clone())
            .collect();
        self.sidebar_checkouts.retain(|id, _| ids.contains(id));
        let pending: Vec<_> = ids
            .into_iter()
            .filter(|id| !self.sidebar_checkouts.contains_key(id))
            .collect();
        if pending.is_empty() {
            return;
        }
        let runtime = self.runtime.clone();
        let lookup = cx.background_spawn(async move {
            let mut archived_sources = None;
            pending
                .into_iter()
                .map(|id| {
                    let checkout = conversation_checkout(
                        &runtime,
                        &id,
                        &saved_checkouts,
                        &mut archived_sources,
                    )
                    .ok();
                    (id, checkout)
                })
                .collect::<Vec<_>>()
        });
        self.sidebar_checkout_lookup = Some(cx.spawn(async move |view, cx| {
            let checkouts = lookup.await;
            let _ = view.update(cx, |view, cx| {
                view.sidebar_checkout_lookup = None;
                view.sidebar_checkouts.extend(checkouts);
                view.load_sidebar_checkouts(cx);
                cx.notify();
            });
        }));
    }

    fn sidebar_project_icon<'a>(
        &self,
        thread: &ThreadId,
        cx: &'a App,
    ) -> Option<&'a crate::settings::projects::ProjectIcon> {
        self.conversation_project(thread, cx)?.icon.as_ref()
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
        let icon = self.sidebar_project_icon(&id, cx);
        let content_width = width - if can_stash { 108. } else { 76. };
        let icon_size = px(16.);
        let icon_gap = px(8.);
        let title_width = px(content_width)
            - if icon.is_some() {
                icon_size + icon_gap
            } else {
                px(0.)
            };
        let title = v_flex()
            .w(title_width)
            .items_start()
            .child(
                div()
                    .w(title_width)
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
        let content = h_flex()
            .items_start()
            .w(px(content_width))
            .gap(icon_gap)
            .children(icon.map(|icon| icon.render(icon_size)))
            .child(title);
        let settled = thread.settled;
        let action = if settled { "Reopen" } else { "Archive" };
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
                .on_click(cx.listener(move |view, _, _, cx| {
                    cx.stop_propagation();
                    if let Err(error) = view.stash.set(&target, !stashed) {
                        view.report_error(
                            format!("Could not {} {name}. {error}", stash_action.to_lowercase()),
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
                .on_click(cx.listener(move |view, _, window, cx| {
                    cx.stop_propagation();
                    let action = if settled {
                        Action::SetSettled { settled: false }
                    } else {
                        Action::ArchiveConversation { merged_tip: None }
                    };
                    view.dispatch_archive_action(target.clone(), action, None, window, cx);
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

#[cfg(test)]
mod tests {
    use super::archive_count_label;

    #[test]
    fn archive_count_is_exact_below_a_thousand_and_compact_above() {
        for (count, label) in [
            (0, "0"),
            (999, "999"),
            (1_000, "1K+"),
            (1_999, "1K+"),
            (2_000, "2K+"),
            (1_000_000, "1M+"),
        ] {
            assert_eq!(archive_count_label(count), label);
        }
    }
}
