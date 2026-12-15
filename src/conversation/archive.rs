use super::*;
use crate::{
    changes::ReviewRepository,
    git::{ChangeScope, LineCounts},
    github::{Checkout, Status},
};
use huggler::repository::github::PullRequest;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::time::Duration;

#[derive(Default)]
pub(super) struct Archive {
    scroll: UniformListScrollHandle,
    pub(super) metadata: HashMap<ThreadId, Option<Metadata>>,
    pub(super) pending: HashSet<ThreadId>,
    pub(super) optimistic_archives: HashMap<ThreadId, Option<i64>>,
    pub(super) list_revision: i64,
    pub(super) error: Option<String>,
    loading: Option<Task<()>>,
}

#[derive(Clone, Deserialize, Serialize)]
pub(super) struct PullRequestLink {
    number: u64,
    url: String,
}

impl From<&PullRequest> for PullRequestLink {
    fn from(pr: &PullRequest) -> Self {
        Self {
            number: pr.number(),
            url: pr.url().into(),
        }
    }
}

#[derive(Clone, Deserialize, Serialize)]
pub(super) struct Metadata {
    pr: Option<PullRequestLink>,
    changes: Option<(usize, usize)>,
    main_worktree: Option<PathBuf>,
}

impl Metadata {
    fn path(state: &Path, thread: &ThreadId) -> PathBuf {
        let key = Sha256::digest(thread.0.as_bytes());
        state.join("archive-metadata").join(format!("{key:x}.json"))
    }

    fn read(state: &Path, thread: &ThreadId) -> Option<Self> {
        serde_json::from_reader(fs::File::open(Self::path(state, thread)).ok()?).ok()
    }

    pub(super) fn save(&self, state: &Path, thread: &ThreadId) -> anyhow::Result<()> {
        let path = Self::path(state, thread);
        let directory = path.parent().expect("archive metadata directory");
        fs::create_dir_all(directory)?;
        let mut temp = tempfile::NamedTempFile::new_in(directory)?;
        serde_json::to_writer(temp.as_file_mut(), self)?;
        temp.persist(path)?;
        Ok(())
    }

    pub(super) async fn capture(
        state: &Path,
        runtime: &Arc<Huggler>,
        thread: &ThreadId,
        pr: Option<PullRequestLink>,
        executor: &tokio::runtime::Handle,
    ) -> Option<Self> {
        let root = runtime.thread_checkout(thread).ok()?;
        let repositories = launch_workspace::worktree_repositories(state, thread, &root);
        let checkout = root.clone();
        let snapshot = executor.spawn_blocking(move || {
            let changes = archive_changes(&checkout, repositories.unwrap_or_default());
            (changes, git::main_worktree(&checkout).ok())
        });
        let pr = if pr.is_some() {
            pr
        } else {
            let checkout = Checkout {
                runtime: runtime.clone(),
                thread: Some(thread.clone()),
                root,
            };
            match tokio::time::timeout(Duration::from_secs(2), checkout.status()).await {
                Ok(Status::Found { pr, .. }) => Some(PullRequestLink::from(pr.as_ref())),
                _ => None,
            }
        };
        let (changes, main_worktree) = snapshot.await.ok()?;
        let previous = Self::read(state, thread);
        Some(Self {
            pr: pr.or_else(|| previous.as_ref()?.pr.clone()),
            changes: changes.or_else(|| previous.as_ref()?.changes),
            main_worktree: main_worktree.or_else(|| previous?.main_worktree),
        })
    }
}

fn archive_changes(root: &Path, mut repositories: Vec<ReviewRepository>) -> Option<(usize, usize)> {
    if repositories.is_empty() {
        repositories.push(ReviewRepository::default());
    }
    let mut total = LineCounts::default();
    for repository in repositories {
        let checkout = repository.checkout(root).ok()?;
        let snapshot = repository.snapshot(&checkout, ChangeScope::All).ok()?;
        for file in snapshot.files {
            total.added += file.lines.added;
            total.removed += file.lines.removed;
        }
    }
    Some((total.added, total.removed))
}

#[derive(Clone, Copy)]
struct Columns {
    title: Pixels,
    pr: Pixels,
    changes: Pixels,
    project: Pixels,
    action: Pixels,
    compact: bool,
}

impl Columns {
    fn new(width: Pixels) -> Self {
        let compact = width < px(600.);
        let (pr, changes, project, action) = if compact {
            (px(52.), px(90.), px(76.), px(44.))
        } else {
            (px(84.), px(120.), px(152.), px(88.))
        };
        Self {
            title: (width - pr - changes - project - action - px(34.)).max(px(0.)),
            pr,
            changes,
            project,
            action,
            compact,
        }
    }

    fn row(self) -> Div {
        h_flex().w_full().px_4().text_sm()
    }

    fn header(self, cx: &App) -> Div {
        self.row()
            .h_8()
            .flex_shrink_0()
            .border_b_1()
            .border_color(cx.theme().border)
            .text_color(cx.theme().muted_foreground)
            .text_xs()
            .children(
                [
                    ("Title", self.title),
                    ("PR", self.pr),
                    ("Changes", self.changes),
                    ("Project", self.project),
                    ("Action", self.action),
                ]
                .into_iter()
                .map(|(label, width)| div().w(width).pl_1p5().truncate().child(label)),
            )
    }
}

impl Desktop {
    pub(super) fn open_archive(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.leave_settings(cx) {
            return;
        }
        if !self.show_archive {
            self.archive.scroll = UniformListScrollHandle::new();
            self.archive.error = None;
        }
        self.dismiss_workspace_popovers();
        self.show_skills = false;
        self.backlog.open = false;
        self.close_remote_machine(cx);
        self.show_archive = true;
        self.load_sidebar_checkouts(cx);
        self.load_archive_metadata(cx);
        self.focus.focus(window);
        cx.notify();
    }

    pub(super) fn load_archive_metadata(&mut self, cx: &mut Context<Self>) {
        if !self.show_archive || self.archive.loading.is_some() {
            return;
        }
        let pending: Vec<_> = self
            .threads
            .iter()
            .filter(|thread| sidebar::is_archived(thread))
            .filter(|thread| !self.archive.metadata.contains_key(&thread.id))
            .map(|thread| thread.id.clone())
            .collect();
        if pending.is_empty() {
            return;
        }
        let state = self
            .selection_file
            .parent()
            .expect("state directory")
            .to_owned();
        let read = cx.background_spawn(async move {
            pending
                .into_iter()
                .map(|id| {
                    let metadata = Metadata::read(&state, &id);
                    (id, metadata)
                })
                .collect::<Vec<_>>()
        });
        self.archive.loading = Some(cx.spawn(async move |view, cx| {
            let rows = read.await;
            let _ = view.update(cx, |view, cx| {
                view.archive.loading = None;
                for (id, metadata) in rows {
                    view.archive.metadata.entry(id).or_insert(metadata);
                }
                view.load_archive_metadata(cx);
                cx.notify();
            });
        }));
    }

    pub(super) fn archive_page(
        &self,
        navigation_open: bool,
        width: Pixels,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let rows: Vec<_> = self
            .threads
            .iter()
            .enumerate()
            .filter_map(|(index, thread)| {
                (sidebar::is_archived(thread) && !self.project_is_archived(&thread.id, cx))
                    .then_some(index)
            })
            .collect();
        let columns = Columns::new(width);
        let empty = rows.is_empty();
        let list = uniform_list(
            "archived-conversations",
            rows.len(),
            cx.processor(move |view, range: std::ops::Range<usize>, _, cx| {
                range
                    .map(|index| view.archive_row(&view.threads[rows[index]], columns, cx))
                    .collect::<Vec<_>>()
            }),
        )
        .size_full()
        .with_sizing_behavior(ListSizingBehavior::Auto)
        .track_scroll(self.archive.scroll.clone());

        v_flex()
            .flex_1()
            .min_h_0()
            .child(
                h_flex()
                    .h_10()
                    .flex_shrink_0()
                    .px_4()
                    .border_b_1()
                    .border_color(cx.theme().border)
                    .gap_2()
                    .child(self.navigation_toggle(navigation_open, cx))
                    .child(control!("Archived conversations", label("Archived"))),
            )
            .when_some(self.archive.error.as_deref(), |page, error| {
                page.child(
                    div()
                        .px_4()
                        .py_2()
                        .child(conversation_error_response(error, cx)),
                )
            })
            .when(empty, |page| {
                let message = "No archived conversations";
                page.child(control!(message, hint(message, cx)).p_4())
            })
            .when(!empty, |page| {
                page.child(columns.header(cx)).child(
                    crate::ui::keyboard_scroll_viewport(
                        "archive-viewport",
                        &self.archive.scroll,
                        window,
                        cx,
                    )
                    .w_full()
                    .flex_1()
                    .min_h_0()
                    .child(list),
                )
            })
    }

    fn archive_row(
        &self,
        thread: &ConversationSummary,
        columns: Columns,
        cx: &Context<Self>,
    ) -> Div {
        let id = thread.id.clone();
        let target = id.clone();
        let metadata = self.archive.metadata.get(&id).and_then(Option::as_ref);
        let project = self.archive_project(&id, metadata, cx);
        let pr = metadata.and_then(|metadata| metadata.pr.as_ref());
        let changes = metadata.and_then(|metadata| metadata.changes);
        let title = control!(
            format!("thread/{}", thread.name),
            Button::new(SharedString::from(format!("archived-title-{}", id.0)))
                .ghost()
                .small()
                .compact()
                .justify_start()
                .w(columns.title)
                .tooltip(thread.name.clone())
                .child(
                    div()
                        .w((columns.title - px(16.)).max(px(0.)))
                        .truncate()
                        .child(thread.name.clone())
                )
                .on_click(cx.listener(move |view, _, window, cx| {
                    let result = view.select(target.clone(), window, cx);
                    if view.show_archive
                        && let Err(error) = &result
                    {
                        view.archive.error = Some(format!("Could not open conversation. {error}"));
                    }
                    view.report(result, cx);
                }))
        );
        let pr = match pr {
            Some(pr) => {
                let url = pr.url.clone();
                control!(
                    format!("archived-pr/{}", pr.number),
                    Button::new(SharedString::from(format!("archived-pr-{}", id.0)))
                        .ghost()
                        .small()
                        .compact()
                        .w_full()
                        .justify_start()
                        .text_color(cx.theme().muted_foreground)
                        .label(format!("#{}", pr.number))
                        .tooltip("Open pull request on GitHub")
                        .on_click(move |_, _, cx| {
                            #[cfg(all(feature = "qualification", target_os = "macos"))]
                            if crate::qualification::record_open_url(&url, cx) {
                                return;
                            }
                            cx.open_url(&url);
                        })
                )
            }
            None => hint("—", cx).pl_1p5(),
        };
        let (added_color, removed_color, _) = crate::changes::change_colors(cx);
        let changes = match changes {
            Some((0, 0)) => hint("0", cx),
            Some((added, removed)) => h_flex()
                .gap_1()
                .text_xs()
                .when(added > 0, |cell| {
                    cell.child(
                        div()
                            .text_color(added_color)
                            .child(format!("+{}", line_count(added))),
                    )
                })
                .when(removed > 0, |cell| {
                    cell.child(
                        div()
                            .text_color(removed_color)
                            .child(format!("-{}", line_count(removed))),
                    )
                }),
            None => hint("—", cx),
        };
        let reopen = Button::new(SharedString::from(format!("reopen-archived-{}", id.0)))
            .small()
            .compact()
            .ghost()
            .icon(IconName::Undo2)
            .text_color(cx.theme().muted_foreground)
            .when(!columns.compact, |button| button.label("Reopen"))
            .tooltip("Reopen conversation")
            .disabled(self.archive.pending.contains(&id))
            .on_click(cx.listener(move |view, _, window, cx| {
                view.dispatch_archive_action(
                    id.clone(),
                    Action::SetSettled { settled: false },
                    None,
                    window,
                    cx,
                );
            }));
        columns
            .row()
            .h_10()
            .border_b_1()
            .border_color(cx.theme().border)
            .child(div().w(columns.title).overflow_hidden().child(title))
            .child(div().w(columns.pr).overflow_hidden().child(pr))
            .child(
                div()
                    .w(columns.changes)
                    .pl_1p5()
                    .overflow_hidden()
                    .child(control!(
                        format!(
                            "archived-changes/{:?}",
                            metadata.and_then(|entry| entry.changes)
                        ),
                        changes
                    )),
            )
            .child(
                div()
                    .w(columns.project)
                    .px_1p5()
                    .truncate()
                    .text_xs()
                    .text_color(cx.theme().muted_foreground)
                    .child(control!(
                        format!(
                            "archived-project/{}",
                            project.as_deref().unwrap_or_default()
                        ),
                        div()
                            .truncate()
                            .child(project.unwrap_or_else(|| "—".into()))
                    )),
            )
            .child(
                div()
                    .w(columns.action)
                    .child(control!(format!("Reopen/{}", thread.name), reopen)),
            )
    }

    fn archive_project(
        &self,
        id: &ThreadId,
        metadata: Option<&Metadata>,
        cx: &App,
    ) -> Option<String> {
        if let Some(project) = self.conversation_project(id, cx) {
            return Some(project.name.clone());
        }
        let checkout = self.sidebar_checkouts.get(id)?.as_ref()?;
        if checkout.root.starts_with(&self.scratch_root) {
            return Some("Scratch".into());
        }
        let main = metadata
            .and_then(|entry| entry.main_worktree.as_deref())
            .or(checkout.main_worktree.as_deref());
        self.settings
            .read(cx)
            .workspace_project(&checkout.root, main)
            .map(|project| project.name.clone())
            .or_else(|| {
                let root =
                    main.or_else(|| checkout.root.exists().then_some(checkout.root.as_path()))?;
                Some(root.file_name()?.to_string_lossy().into_owned())
            })
    }
}

fn line_count(count: usize) -> String {
    if count < 1_000 {
        count.to_string()
    } else {
        format!("{:.1}k", count as f64 / 1_000.)
    }
}

pub(super) fn remove_thread_metadata(state: &Path, thread: &ThreadId) -> std::io::Result<()> {
    match fs::remove_file(Metadata::path(state, thread)) {
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
        result => result,
    }
}
