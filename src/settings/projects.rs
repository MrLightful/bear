use super::*;
use crate::git;
use base64::{Engine as _, engine::general_purpose::STANDARD};
use std::io::{Cursor, Read as _};

const MAX_ICON_FILE_BYTES: u64 = 16 * 1024 * 1024;
const ICON_EDGE: u32 = 64;

#[derive(Clone)]
pub(crate) struct ProjectIcon(Arc<Image>);

impl ProjectIcon {
    fn load(path: &Path) -> Result<Self> {
        ensure!(path.metadata()?.is_file(), "Choose an image file.");
        let mut file = fs::File::open(path)?;
        let mut bytes = Vec::new();
        (&mut file)
            .take(MAX_ICON_FILE_BYTES + 1)
            .read_to_end(&mut bytes)?;
        ensure!(
            bytes.len() as u64 <= MAX_ICON_FILE_BYTES,
            "Choose an image under 16 MB."
        );
        let mut reader = image::ImageReader::new(Cursor::new(bytes)).with_guessed_format()?;
        let mut limits = image::Limits::default();
        limits.max_image_width = Some(8192);
        limits.max_image_height = Some(8192);
        limits.max_alloc = Some(64 * 1024 * 1024);
        reader.limits(limits);
        let thumbnail = reader
            .decode()
            .context(
                "Choose a PNG, JPEG, WebP, GIF, BMP, or TIFF image up to 8192 pixels per side.",
            )?
            .thumbnail(ICON_EDGE, ICON_EDGE)
            .into_rgba8();
        let mut png = Cursor::new(Vec::new());
        image::DynamicImage::ImageRgba8(thumbnail).write_to(&mut png, image::ImageFormat::Png)?;
        Ok(Self(Arc::new(Image::from_bytes(
            ImageFormat::Png,
            png.into_inner(),
        ))))
    }

    pub(crate) fn render(&self, size: Pixels) -> Img {
        img(self.0.clone())
            .size(size)
            .flex_none()
            .object_fit(ObjectFit::Contain)
    }
}

impl Serialize for ProjectIcon {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(&STANDARD.encode(&self.0.bytes))
    }
}

impl<'de> Deserialize<'de> for ProjectIcon {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let encoded = String::deserialize(deserializer)?;
        let bytes = STANDARD.decode(encoded).map_err(serde::de::Error::custom)?;
        Ok(Self(Arc::new(Image::from_bytes(ImageFormat::Png, bytes))))
    }
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(from = "ProjectRecord")]
pub(crate) struct SavedProject {
    pub name: String,
    pub id: PathBuf,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub archived: bool,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub(crate) legacy_checkout_membership: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub icon: Option<ProjectIcon>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub repositories: Vec<PathBuf>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub actions: Vec<ProjectAction>,
}

#[derive(Deserialize)]
struct ProjectRecord {
    name: String,
    id: Option<PathBuf>,
    root: Option<PathBuf>,
    #[serde(default)]
    archived: bool,
    #[serde(default)]
    legacy_checkout_membership: bool,
    icon: Option<ProjectIcon>,
    #[serde(default)]
    repositories: Vec<PathBuf>,
    #[serde(default)]
    actions: Vec<ProjectAction>,
}

impl From<ProjectRecord> for SavedProject {
    fn from(mut record: ProjectRecord) -> Self {
        if let Some(root) = &record.root {
            record.repositories.insert(0, root.clone());
        }
        let legacy_checkout_membership = record.legacy_checkout_membership || record.root.is_some();
        Self {
            name: record.name,
            id: record.id.or(record.root).unwrap_or_else(new_project_id),
            archived: record.archived,
            legacy_checkout_membership,
            icon: record.icon,
            repositories: record.repositories,
            actions: record.actions,
        }
    }
}

fn new_project_id() -> PathBuf {
    uuid::Uuid::new_v4().to_string().into()
}

#[derive(Clone, Serialize, Deserialize)]
pub(crate) struct ProjectAction {
    pub name: String,
    pub command: String,
}

impl SavedProject {
    pub(super) fn new(root: PathBuf) -> Self {
        let name = root
            .file_name()
            .and_then(|name| name.to_str())
            .unwrap_or("Project")
            .to_owned();
        Self {
            name,
            id: root.clone(),
            archived: false,
            legacy_checkout_membership: false,
            icon: None,
            repositories: vec![root],
            actions: Vec::new(),
        }
    }

    pub(crate) fn repository_title(&self, root: &Path) -> String {
        if self.repositories.len() == 1 {
            self.name.clone()
        } else {
            format!(
                "{} / {}",
                self.name,
                root.file_name()
                    .unwrap_or(root.as_os_str())
                    .to_string_lossy()
            )
        }
    }

    pub(crate) fn checkouts(&self) -> impl Iterator<Item = &PathBuf> {
        self.repositories.iter()
    }
}

#[derive(Debug)]
pub(crate) struct AgentProjectCatalog(pub PathBuf);

impl huggler::application::AgentProjectCatalog for AgentProjectCatalog {
    fn repositories(&self) -> Vec<(PathBuf, String)> {
        let Ok(prefs) = Preferences::load(&self.0) else {
            return Vec::new();
        };
        let mut seen = HashSet::new();
        let mut entries = Vec::new();
        for project in prefs.projects.iter().filter(|project| !project.archived) {
            for checkout in project.checkouts() {
                if seen.insert(checkout.clone()) {
                    entries.push((checkout.clone(), project.repository_title(checkout)));
                }
            }
        }
        entries
    }
}

pub(crate) fn pick_checkouts(
    multiple: bool,
    cx: &mut App,
) -> impl Future<Output = Result<Vec<PathBuf>>> + use<> {
    let executor = cx.background_executor().clone();
    let choice = pick_paths(
        PathPromptOptions {
            files: false,
            directories: true,
            multiple,
            prompt: Some(
                if multiple {
                    "Choose Git checkouts"
                } else {
                    "Choose Git checkout"
                }
                .into(),
            ),
        },
        cx,
    );
    async move {
        let paths = choice.await?;
        executor
            .spawn(async move {
                let mut roots = Vec::new();
                for path in paths
                    .into_iter()
                    .take(if multiple { usize::MAX } else { 1 })
                {
                    let root = git::checkout_root(&path)
                        .and_then(|root| Ok(root.canonicalize()?))
                        .with_context(|| {
                            format!("Could not open a Git checkout at {}", path.display())
                        })?;
                    ensure!(root.to_str().is_some(), "Git checkout path requires UTF-8");
                    if !roots.contains(&root) {
                        roots.push(root);
                    }
                }
                Ok(roots)
            })
            .await
    }
}

impl Settings {
    pub(crate) fn saved_projects(&self) -> &[SavedProject] {
        &self.prefs.projects
    }

    pub(crate) fn project(&self, id: &Path) -> Option<&SavedProject> {
        self.prefs.projects.iter().find(|project| project.id == id)
    }

    pub(crate) fn thread_project(
        &self,
        thread: &huggler::ThreadId,
        checkout: Option<(&Path, Option<&Path>)>,
    ) -> Option<&SavedProject> {
        if let Some(id) = self.prefs.thread_projects.get(&thread.0) {
            return self.project(id);
        }
        let (root, main) = checkout?;
        self.workspace_project(root, main)
            .filter(|project| project.legacy_checkout_membership)
    }

    pub(crate) fn assign_thread_project(
        &mut self,
        thread: &huggler::ThreadId,
        id: &Path,
        cx: &mut Context<Self>,
    ) -> Result<()> {
        ensure!(
            self.project(id).is_some_and(|project| !project.archived),
            "Restore this project before starting a conversation."
        );
        let mut prefs = self.prefs.clone();
        prefs
            .thread_projects
            .insert(thread.0.clone(), id.to_owned());
        self.persist_projects(prefs, cx)
    }

    pub(crate) fn freeze_project_membership(
        &mut self,
        membership: Vec<(String, PathBuf)>,
        cx: &mut Context<Self>,
    ) -> Result<()> {
        let mut prefs = self.prefs.clone();
        for (thread, project) in membership {
            prefs.thread_projects.entry(thread).or_insert(project);
        }
        for project in &mut prefs.projects {
            project.legacy_checkout_membership = false;
        }
        self.persist_projects(prefs, cx)
    }

    pub(crate) fn clear_thread_project(
        &mut self,
        thread: &huggler::ThreadId,
        cx: &mut Context<Self>,
    ) -> Result<()> {
        let mut prefs = self.prefs.clone();
        prefs.thread_projects.remove(&thread.0);
        self.persist_projects(prefs, cx)
    }

    pub(crate) fn saved_checkout_project(&self, checkout: &Path) -> Option<&SavedProject> {
        self.prefs
            .projects
            .iter()
            .find(|project| project.checkouts().any(|path| path == checkout))
    }

    pub(crate) fn checkout_project(&self, checkout: &Path) -> Option<&SavedProject> {
        self.saved_checkout_project(checkout).or_else(|| {
            let source = self.prefs.worktree_projects.get(checkout)?;
            self.project(source)
                .or_else(|| self.saved_checkout_project(source))
        })
    }

    pub(crate) fn workspace_project(
        &self,
        checkout: &Path,
        main_worktree: Option<&Path>,
    ) -> Option<&SavedProject> {
        self.checkout_project(checkout)
            .or_else(|| self.checkout_project(main_worktree?))
    }

    pub(crate) fn save_worktree_project(
        &mut self,
        worktree: PathBuf,
        root: PathBuf,
        cx: &mut Context<Self>,
    ) -> Result<()> {
        let mut prefs = self.prefs.clone();
        prefs.worktree_projects.insert(worktree, root);
        self.persist_projects(prefs, cx)
    }

    fn attach_repositories(
        &mut self,
        root: &Path,
        repositories: &[PathBuf],
        cx: &mut Context<Self>,
    ) -> Result<()> {
        let mut prefs = self.prefs.clone();
        let project = prefs
            .projects
            .iter_mut()
            .find(|project| project.id == root)
            .context("This project was removed. Add it again to attach repositories.")?;
        ensure!(
            !project.legacy_checkout_membership,
            "Resolve the project migration error and restart Bear before changing repositories."
        );
        let previous_count = project.repositories.len();
        for path in repositories {
            if project.checkouts().any(|checkout| checkout == path) {
                continue;
            }
            if let Some(owner) = self.saved_checkout_project(path) {
                anyhow::bail!("{} already belongs to {}.", path.display(), owner.name);
            }
            project.repositories.push(path.clone());
        }
        if project.repositories.len() == previous_count {
            return Ok(());
        }
        self.persist_projects(prefs, cx)
    }

    pub(super) fn persist_projects(
        &mut self,
        mut prefs: Preferences,
        cx: &mut Context<Self>,
    ) -> Result<()> {
        prefs.projects.sort_by(|a, b| {
            a.name
                .to_lowercase()
                .cmp(&b.name.to_lowercase())
                .then(a.id.cmp(&b.id))
        });
        if self.persist(prefs, cx) {
            Ok(())
        } else {
            Err(anyhow::anyhow!(
                "{}",
                self.error.as_deref().unwrap_or("Could not save projects")
            ))
        }
    }

    fn choose_repositories(
        &mut self,
        project: PathBuf,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.adding_project {
            return;
        }
        self.adding_project = true;
        self.error = None;
        let checkouts = pick_checkouts(true, cx);
        cx.spawn_in(window, async move |view, cx| {
            let result = checkouts.await;
            let _ = view.update_in(cx, |view, _, cx| {
                view.adding_project = false;
                view.error = result
                    .and_then(|paths| {
                        if paths.is_empty() {
                            return Ok(());
                        }
                        view.attach_repositories(&project, &paths, cx)
                    })
                    .err()
                    .map(|error| format!("{error:#}"));
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    fn set_project_icon(
        &mut self,
        root: &Path,
        icon: Option<ProjectIcon>,
        cx: &mut Context<Self>,
    ) -> Result<()> {
        let mut prefs = self.prefs.clone();
        let project = prefs
            .projects
            .iter_mut()
            .find(|project| project.id == root)
            .context("This project was removed. Add it again to set an icon.")?;
        project.icon = icon;
        self.persist_projects(prefs, cx)
    }

    fn choose_project_icon(&mut self, root: PathBuf, cx: &mut Context<Self>) {
        if self.choosing_project_icon {
            return;
        }
        self.choosing_project_icon = true;
        self.error = None;
        let choice = pick_paths(
            PathPromptOptions {
                files: true,
                directories: false,
                multiple: false,
                prompt: Some("Choose project icon".into()),
            },
            cx,
        );
        let executor = cx.background_executor().clone();
        cx.spawn(async move |view, cx| {
            let result: Result<Option<ProjectIcon>> = async {
                let Some(path) = choice.await?.into_iter().next() else {
                    return Ok(None);
                };
                executor
                    .spawn(async move { ProjectIcon::load(&path) })
                    .await
                    .map(Some)
            }
            .await;
            let _ = view.update(cx, |view, cx| {
                view.choosing_project_icon = false;
                view.error = result
                    .and_then(|icon| match icon {
                        Some(icon) => view.set_project_icon(&root, Some(icon), cx),
                        None => Ok(()),
                    })
                    .err()
                    .map(|error| format!("Could not set project icon. {error:#}"));
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    fn rename_project(&mut self, cx: &mut Context<Self>) {
        let Some((root, input)) = &self.project_editor else {
            return;
        };
        let name = input.read(cx).value();
        let name = name.trim();
        if name.is_empty() {
            return;
        }
        let mut prefs = self.prefs.clone();
        if let Some(project) = prefs
            .projects
            .iter_mut()
            .find(|project| project.id == *root)
        {
            project.name = name.to_owned();
            if self.persist_projects(prefs, cx).is_ok() {
                self.project_editor = None;
            }
        }
    }

    pub(super) fn begin_project(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let input = cx.new(|cx| InputState::new(window, cx).placeholder("Project name"));
        cx.subscribe_in(&input, window, |view, _, event, window, cx| match event {
            InputEvent::Change => cx.notify(),
            InputEvent::PressEnter { .. } => view.create_project(window, cx),
            _ => (),
        })
        .detach();
        input.focus_handle(cx).focus(window);
        self.project_name = Some(input);
        cx.notify();
    }

    fn create_project(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(input) = &self.project_name else {
            return;
        };
        let name = input.read(cx).value();
        let name = name.trim();
        if name.is_empty() {
            return;
        }
        let id = new_project_id();
        let mut prefs = self.prefs.clone();
        prefs.projects.push(SavedProject {
            id: id.clone(),
            name: name.to_owned(),
            archived: false,
            legacy_checkout_membership: false,
            icon: None,
            repositories: Vec::new(),
            actions: Vec::new(),
        });
        if self.persist_projects(prefs, cx).is_ok() {
            self.open_project_details(id, window, cx);
        }
    }

    pub(super) fn projects_panel(&self, cx: &Context<Self>) -> Div {
        let active = self
            .prefs
            .projects
            .iter()
            .filter(|project| !project.archived);
        let archived = self
            .prefs
            .projects
            .iter()
            .filter(|project| project.archived);
        let has_active = active.clone().next().is_some();
        let archived_count = archived.clone().count();

        v_flex()
            .gap_5()
            .child(
                v_flex()
                    .gap_2()
                    .child(
                        h_flex()
                            .justify_between()
                            .gap_2()
                            .flex_wrap()
                            .child(section_title("Active projects"))
                            .when(self.project_name.is_none(), |header| {
                                header.child(control!(
                                    "Add project",
                                    Button::new("add-project")
                                        .small()
                                        .primary()
                                        .icon(IconName::Plus)
                                        .label("Add project")
                                        .on_click(cx.listener(|view, _, window, cx| {
                                            view.begin_project(window, cx);
                                        }))
                                ))
                            }),
                    )
                    .when_some(self.project_name.as_ref(), |section, input| {
                        section.child(
                            settings_group(cx)
                                .p_3()
                                .gap_3()
                                .child(crate::ui::field("Project name", input))
                                .child(
                                    h_flex()
                                        .justify_end()
                                        .gap_2()
                                        .child(
                                            Button::new("cancel-project")
                                                .small()
                                                .ghost()
                                                .label("Cancel")
                                                .on_click(cx.listener(|view, _, window, cx| {
                                                    view.project_name = None;
                                                    view.focus.focus(window);
                                                    cx.notify();
                                                })),
                                        )
                                        .child(control!(
                                            "Create project",
                                            Button::new("create-project")
                                                .small()
                                                .primary()
                                                .label("Create project")
                                                .disabled(input.read(cx).value().trim().is_empty())
                                                .on_click(cx.listener(|view, _, window, cx| {
                                                    view.create_project(window, cx);
                                                })),
                                        )),
                                ),
                        )
                    })
                    .when(!has_active && self.project_name.is_none(), |section| {
                        section.child(settings_group(cx).p_3().child(hint(
                            "Add a project to group repositories and conversations.",
                            cx,
                        )))
                    })
                    .when(has_active, |section| {
                        section.child(self.project_rows(active, cx))
                    }),
            )
            .when(archived_count > 0, |panel| {
                panel.child(
                    v_flex()
                        .gap_2()
                        .child(control!(
                            "Archived projects",
                            Button::new("toggle-archived-projects")
                                .ghost()
                                .w_full()
                                .justify_start()
                                .child(
                                    h_flex()
                                        .gap_2()
                                        .child(
                                            Icon::new(if self.show_archived_projects {
                                                IconName::ChevronDown
                                            } else {
                                                IconName::ChevronRight
                                            })
                                            .small()
                                        )
                                        .child(section_title("Archived projects"))
                                        .child(hint(archived_count.to_string(), cx)),
                                )
                                .on_click(cx.listener(|view, _, _, cx| {
                                    view.show_archived_projects = !view.show_archived_projects;
                                    cx.notify();
                                })),
                        ))
                        .when(self.show_archived_projects, |section| {
                            section.child(self.project_rows(archived, cx))
                        }),
                )
            })
    }

    fn project_rows<'a>(
        &self,
        projects: impl Iterator<Item = &'a SavedProject>,
        cx: &Context<Self>,
    ) -> Div {
        settings_group(cx).children(projects.enumerate().map(|(index, project)| {
            let id = project.id.clone();
            let repositories = match project.repositories.as_slice() {
                [] => "No repositories".into(),
                [path] => path.display().to_string(),
                paths => format!("{} repositories", paths.len()),
            };

            div()
                .when(index > 0, |row| {
                    row.border_t_1().border_color(cx.theme().border)
                })
                .child(control!(
                    format!("Project details/{}", project.name),
                    destination_row(SharedString::from(id.to_string_lossy().into_owned()))
                        .tooltip(project.name.clone())
                        .child(
                            h_flex()
                                .w_full()
                                .min_w_0()
                                .gap_3()
                                .child(
                                    h_flex()
                                        .size_7()
                                        .flex_shrink_0()
                                        .justify_center()
                                        .rounded_md()
                                        .bg(cx.theme().secondary)
                                        .text_color(cx.theme().muted_foreground)
                                        .children(
                                            project.icon.iter().map(|icon| icon.render(px(20.)))
                                        )
                                        .when(project.icon.is_none(), |tile| {
                                            tile.child(Icon::new(IconName::Folder).small())
                                        }),
                                )
                                .child(
                                    v_flex()
                                        .flex_1()
                                        .min_w_0()
                                        .child(label(project.name.clone()).truncate())
                                        .child(hint(repositories, cx).text_xs().truncate()),
                                )
                                .child(
                                    Icon::new(IconName::ChevronRight)
                                        .small()
                                        .text_color(cx.theme().muted_foreground)
                                ),
                        )
                        .on_click(cx.listener(move |view, _, window, cx| {
                            view.open_project_details(id.clone(), window, cx);
                        }))
                ))
        }))
    }

    pub(super) fn project_details_panel(
        &self,
        threads: Vec<(huggler::ThreadId, String)>,
        cx: &Context<Self>,
    ) -> Div {
        let project = self.project(&self.detail_project);
        v_flex()
            .gap_5()
            .when_some(project, |panel, project| {
                panel.child(self.project_identity(project, cx))
            })
            .when(project.is_none(), |panel| {
                panel.child(heading(
                    self.detail_project
                        .file_name()
                        .unwrap_or_default()
                        .to_string_lossy()
                        .into_owned(),
                ))
            })
            .when_some(
                project.filter(|project| !project.archived),
                |panel, project| {
                    let id = project.id.clone();
                    panel.child(
                        v_flex()
                            .gap_2()
                            .child(
                                h_flex()
                                    .justify_between()
                                    .gap_2()
                                    .flex_wrap()
                                    .child(section_title("Conversations"))
                                    .child(control!(
                                        "New conversation",
                                        Button::new("new-project-conversation")
                                            .small()
                                            .icon(IconName::Plus)
                                            .label("New conversation")
                                            .on_click(cx.listener(move |_, _, _, cx| {
                                                cx.emit(SettingsEvent::NewProjectConversation(
                                                    id.clone(),
                                                ));
                                            })),
                                    )),
                            )
                            .when(threads.is_empty(), |section| {
                                section.child(hint("No conversations yet.", cx))
                            })
                            .children(threads.into_iter().map(|(id, name)| {
                                control!(
                                    format!("Project conversation/{name}"),
                                    Button::new(SharedString::from(id.0.clone()))
                                        .small()
                                        .ghost()
                                        .w_full()
                                        .justify_start()
                                        .child(div().min_w_0().truncate().child(name))
                                        .on_click(cx.listener(move |_, _, _, cx| {
                                            cx.emit(SettingsEvent::OpenProjectConversation(
                                                id.clone(),
                                            ));
                                        }))
                                )
                            })),
                    )
                },
            )
            .when_some(project, |panel, project| {
                panel.child(self.project_repositories(project, cx))
            })
            .child(self.project_actions_panel(cx))
            .when_some(project, |panel, project| {
                let id = project.id.clone();
                panel.child(
                    v_flex()
                        .gap_2()
                        .border_t_1()
                        .border_color(cx.theme().border)
                        .pt_4()
                        .child(section_title("Project management"))
                        .child(
                            h_flex()
                                .gap_2()
                                .flex_wrap()
                                .child(control!(
                                    if project.archived {
                                        "Restore project"
                                    } else {
                                        "Archive project"
                                    },
                                    Button::new("archive-project")
                                        .small()
                                        .label(if project.archived {
                                            "Restore project"
                                        } else {
                                            "Archive project"
                                        })
                                        .on_click(cx.listener({
                                            let id = id.clone();
                                            move |view, _, window, cx| {
                                                let mut prefs = view.prefs.clone();
                                                if let Some(project) =
                                                    prefs.projects.iter_mut().find(|p| p.id == id)
                                                {
                                                    project.archived = !project.archived;
                                                    let archived = project.archived;
                                                    if view.persist_projects(prefs, cx).is_ok()
                                                        && archived
                                                    {
                                                        view.show_page(Page::Projects, window, cx);
                                                        cx.emit(SettingsEvent::ProjectArchived(
                                                            id.clone(),
                                                        ));
                                                    }
                                                }
                                            }
                                        })),
                                ))
                                .child(control!(
                                    "Delete project",
                                    Button::new("delete-project")
                                        .small()
                                        .danger()
                                        .label("Delete project")
                                        .on_click(cx.listener(move |view, _, window, cx| {
                                            view.confirm_project_deletion(id.clone(), window, cx);
                                        })),
                                )),
                        ),
                )
            })
    }

    fn confirm_project_deletion(
        &mut self,
        id: PathBuf,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(project) = self.project(&id) else {
            return;
        };
        #[cfg(all(feature = "qualification", target_os = "macos"))]
        let scripted = crate::qualification::take_prompt_answer(cx);
        #[cfg(not(all(feature = "qualification", target_os = "macos")))]
        let scripted: Option<usize> = None;
        let prompt = scripted.is_none().then(|| window.prompt(
            gpui::PromptLevel::Warning,
            &format!("Delete {}?", project.name),
            Some("This permanently deletes the project, its conversations, and its saved drafts. This also removes project-owned scratch files. Git checkouts and worktrees stay on disk."),
            &["Cancel", "Delete project"], cx,
        ));
        cx.spawn(async move |view, cx| {
            let answer = match prompt {
                Some(prompt) => prompt.await.ok(),
                None => scripted,
            };
            if answer == Some(1) {
                let _ = view.update(cx, |_, cx| cx.emit(SettingsEvent::DeleteProject(id)));
            }
        })
        .detach();
    }

    pub(crate) fn finish_project_deletion(
        &mut self,
        id: &Path,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<()> {
        let mut prefs = self.prefs.clone();
        prefs.projects.retain(|project| project.id != id);
        prefs.thread_projects.retain(|_, project| project != id);
        prefs.worktree_projects.retain(|_, project| project != id);
        self.persist_projects(prefs, cx)?;
        self.show_page(Page::Projects, window, cx);
        Ok(())
    }

    pub(crate) fn project_error(&mut self, error: anyhow::Error, cx: &mut Context<Self>) {
        self.error = Some(format!("{error:#}"));
        cx.notify();
    }

    fn project_identity(&self, project: &SavedProject, cx: &Context<Self>) -> impl IntoElement {
        let root = project.id.clone();
        let name = project.name.clone();
        let mut row = settings_group(cx)
            .id(SharedString::from(root.to_string_lossy().into_owned()))
            .gap_2()
            .p_3();
        if let Some((_, input)) = self
            .project_editor
            .as_ref()
            .filter(|(root, _)| *root == project.id)
        {
            row = row.child(
                h_flex()
                    .gap_2()
                    .flex_wrap()
                    .child(
                        div()
                            .flex_1()
                            .min_w(px(128.))
                            .child(control!("Project name", Input::new(input))),
                    )
                    .child(control!(
                        "Save name",
                        Button::new("save-name")
                            .small()
                            .label("Save name")
                            .disabled(input.read(cx).value().trim().is_empty())
                            .on_click(cx.listener(|view, _, _, cx| view.rename_project(cx)))
                    ))
                    .child(control!(
                        "Cancel rename",
                        Button::new("cancel-rename")
                            .small()
                            .ghost()
                            .label("Cancel")
                            .on_click(cx.listener(|view, _, _, cx| {
                                view.project_editor = None;
                                cx.notify();
                            }))
                    )),
            );
        } else {
            row = row
                .child(
                    h_flex()
                        .gap_3()
                        .child(
                            h_flex()
                                .size_8()
                                .flex_shrink_0()
                                .justify_center()
                                .rounded_md()
                                .bg(cx.theme().secondary)
                                .children(project.icon.iter().map(|icon| icon.render(px(24.))))
                                .when(project.icon.is_none(), |tile| {
                                    tile.child(Icon::new(IconName::Folder).small())
                                }),
                        )
                        .child(
                            v_flex()
                                .min_w_0()
                                .child(heading(name.clone()).truncate())
                                .when(project.archived, |name| name.child(hint("Archived", cx))),
                        ),
                )
                .child(
                    h_flex()
                        .gap_1()
                        .flex_wrap()
                        .child(control!(
                            format!("Upload icon/{name}"),
                            Button::new("upload-project-icon")
                                .small()
                                .ghost()
                                .label(if project.icon.is_some() {
                                    "Change icon"
                                } else {
                                    "Upload icon"
                                })
                                .disabled(self.choosing_project_icon)
                                .on_click(cx.listener({
                                    let root = root.clone();
                                    move |view, _, _, cx| view.choose_project_icon(root.clone(), cx)
                                }))
                        ))
                        .when(project.icon.is_some(), |row| {
                            row.child(control!(
                                format!("Remove icon/{name}"),
                                Button::new("remove-project-icon")
                                    .small()
                                    .ghost()
                                    .label("Remove icon")
                                    .disabled(self.choosing_project_icon)
                                    .on_click(cx.listener({
                                        let root = root.clone();
                                        move |view, _, _, cx| {
                                            if let Err(error) =
                                                view.set_project_icon(&root, None, cx)
                                            {
                                                view.error = Some(format!("{error:#}"));
                                                cx.notify();
                                            }
                                        }
                                    }))
                            ))
                        })
                        .child(control!(
                            format!("Rename project/{name}"),
                            Button::new("rename-project")
                                .small()
                                .ghost()
                                .label("Rename")
                                .on_click(cx.listener(move |view, _, window, cx| {
                                    let input = cx.new(|cx| {
                                        InputState::new(window, cx).default_value(name.clone())
                                    });
                                    cx.subscribe(&input, |view, _, event, cx| match event {
                                        InputEvent::Change => cx.notify(),
                                        InputEvent::PressEnter { .. } => view.rename_project(cx),
                                        _ => (),
                                    })
                                    .detach();
                                    input.focus_handle(cx).focus(window);
                                    view.project_editor = Some((root.clone(), input));
                                    cx.notify();
                                }))
                        )),
                );
        }
        row
    }

    fn project_repositories(&self, project: &SavedProject, cx: &Context<Self>) -> Div {
        v_flex()
            .gap_2()
            .child(
                h_flex()
                    .justify_between()
                    .gap_2()
                    .child(section_title("Repositories"))
                    .when(!project.repositories.is_empty(), |row| {
                        row.child(control!(
                            "Project MCP settings",
                            Button::new("open-project-mcp")
                                .small()
                                .label("MCP")
                                .on_click(cx.listener(|view, _, window, cx| {
                                    view.show_page(Page::ProjectMcp, window, cx);
                                }))
                        ))
                    }),
            )
            .child(settings_group(cx)
                .when(project.repositories.is_empty(), |group| {
                    group.child(hint("No repositories attached.", cx).px_3().py_2())
                })
                .children(project.repositories.iter().enumerate().map(|(index, path)| {
                let root = project.id.clone();
                let repository = path.clone();
                h_flex()
                    .id(SharedString::from(path.to_string_lossy().into_owned()))
                    .gap_2()
                    .px_3()
                    .py_2()
                    .when(index > 0, |row| row.border_t_1().border_color(cx.theme().border))
                    .child(
                        hint(path.display().to_string(), cx)
                            .flex_1()
                            .min_w_0()
                            .truncate(),
                    )
                    .child(control!(
                        format!("Detach repository/{}", path.display()),
                        Button::new("detach-repository")
                            .small()
                            .ghost()
                            .label("Detach")
                            .tooltip("Detach repository")
                            .on_click(cx.listener(move |view, _, _, cx| {
                                let mut prefs = view.prefs.clone();
                                if let Some(project) =
                                    prefs.projects.iter_mut().find(|project| project.id == root)
                                {
                                    if project.legacy_checkout_membership {
                                        view.project_error(anyhow::anyhow!("Resolve the project migration error and restart Bear before changing repositories."), cx);
                                        return;
                                    }
                                    project.repositories.retain(|path| *path != repository);
                                    let _ = view.persist_projects(prefs, cx);
                                }
                            }))
                    ))
            })))
            .child(h_flex().child(control!(
                format!("Attach repositories/{}", project.name),
                Button::new("attach-repositories")
                    .small()
                    .ghost()
                    .icon(IconName::Plus)
                    .label("Attach repositories")
                    .disabled(self.adding_project)
                    .on_click(cx.listener({
                        let root = project.id.clone();
                        move |view, _, window, cx| {
                            view.choose_repositories(root.clone(), window, cx);
                        }
                    }))
            )))
    }
}

#[cfg(test)]
mod tests {
    use super::SavedProject;
    use std::path::{Path, PathBuf};

    #[test]
    fn legacy_project_keeps_its_identity_and_primary_checkout() {
        let legacy = serde_json::json!({
            "name": "Atlas",
            "root": "/atlas",
            "repositories": ["/api"],
            "actions": [{"name": "Test", "command": "cargo test"}],
        });
        let project: SavedProject = serde_json::from_value(legacy).unwrap();
        assert_eq!(project.id, Path::new("/atlas"));
        assert_eq!(
            project.repositories,
            [PathBuf::from("/atlas"), PathBuf::from("/api")]
        );
        assert!(project.legacy_checkout_membership);
        assert!(!project.archived);
        assert_eq!(project.actions[0].command, "cargo test");
        let project: SavedProject =
            serde_json::from_value(serde_json::to_value(project).unwrap()).unwrap();
        assert_eq!(project.repositories.len(), 2);
    }

    #[test]
    fn archived_group_round_trips_without_repositories() {
        let project: SavedProject = serde_json::from_value(serde_json::json!({
            "name": "Research",
            "id": "research-id",
            "archived": true,
        }))
        .unwrap();
        assert!(project.archived);
        assert!(!project.legacy_checkout_membership);
        assert_eq!(project.checkouts().count(), 0);
        let encoded = serde_json::to_value(project).unwrap();
        assert_eq!(encoded["id"], "research-id");
        assert_eq!(encoded["archived"], true);
        assert!(encoded.get("repositories").is_none());
    }
}
