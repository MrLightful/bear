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
pub(crate) struct SavedProject {
    pub name: String,
    pub root: PathBuf,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub icon: Option<ProjectIcon>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub repositories: Vec<PathBuf>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub actions: Vec<ProjectAction>,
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
            root,
            icon: None,
            repositories: Vec::new(),
            actions: Vec::new(),
        }
    }

    pub(crate) fn checkouts(&self) -> impl Iterator<Item = &PathBuf> {
        std::iter::once(&self.root).chain(&self.repositories)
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

    pub(crate) fn saved_checkout_project(&self, checkout: &Path) -> Option<&SavedProject> {
        self.prefs
            .projects
            .iter()
            .find(|project| project.checkouts().any(|path| path == checkout))
    }

    pub(crate) fn checkout_project(&self, checkout: &Path) -> Option<&SavedProject> {
        self.saved_checkout_project(checkout)
            .or_else(|| self.saved_checkout_project(self.prefs.worktree_projects.get(checkout)?))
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

    pub(crate) fn save_project(
        &mut self,
        checkouts: &[PathBuf],
        cx: &mut Context<Self>,
    ) -> Result<()> {
        let Some((root, repositories)) = checkouts.split_first() else {
            return Ok(());
        };
        // The native picker controls selection order. Reuse an existing
        // project regardless of which of its checkouts was returned first.
        let owner = checkouts
            .iter()
            .find_map(|path| self.saved_checkout_project(path))
            .map(|project| project.root.clone());
        if let Some(owner) = owner {
            return self.attach_repositories(&owner, checkouts, cx);
        }
        let mut prefs = self.prefs.clone();
        let mut project = SavedProject::new(root.clone());
        project.repositories = repositories.to_vec();
        prefs.projects.push(project);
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
            .find(|project| project.root == root)
            .context("This project was removed. Add it again to attach repositories.")?;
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
                .then(a.root.cmp(&b.root))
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
        project: Option<PathBuf>,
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
                        if let Some(root) = project {
                            view.attach_repositories(&root, &paths, cx)
                        } else {
                            view.save_project(&paths, cx)
                        }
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
            .find(|project| project.root == root)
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
            .find(|project| project.root == *root)
        {
            project.name = name.to_owned();
            if self.persist_projects(prefs, cx).is_ok() {
                self.project_editor = None;
            }
        }
    }

    pub(super) fn projects_panel(&self, cx: &Context<Self>) -> Div {
        let add_project = Button::new("add-project")
            .small()
            .icon(IconName::Plus)
            .label(if self.adding_project {
                "Opening picker…"
            } else {
                "Add project"
            })
            .disabled(self.adding_project)
            .on_click(
                cx.listener(|view, _, window, cx| view.choose_repositories(None, window, cx)),
            );
        v_flex()
            .gap_3()
            .child(
                h_flex()
                    .justify_end()
                    .child(control!("Add project", add_project)),
            )
            .when(self.prefs.projects.is_empty(), |panel| {
                panel.child(hint("Choose one or more Git checkouts for a project.", cx))
            })
            .when(!self.prefs.projects.is_empty(), |panel| {
                panel.child(
                    v_flex()
                        .rounded_lg()
                        .border_1()
                        .border_color(cx.theme().border)
                        .bg(cx.theme().sidebar)
                        .children(self.prefs.projects.iter().enumerate().map(
                            |(index, project)| {
                                v_flex()
                                    .when(index > 0, |row| {
                                        row.border_t_1().border_color(cx.theme().border)
                                    })
                                    .child(self.project_row(project, cx))
                            },
                        )),
                )
            })
    }

    fn project_row(&self, project: &SavedProject, cx: &Context<Self>) -> impl IntoElement {
        let root = project.root.clone();
        let name = project.name.clone();
        let mut row = v_flex()
            .id(SharedString::from(root.to_string_lossy().into_owned()))
            .gap_1()
            .px_3()
            .py_2();
        if let Some((_, input)) = self
            .project_editor
            .as_ref()
            .filter(|(root, _)| *root == project.root)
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
            row = row.child(
                h_flex()
                    .gap_2()
                    .flex_wrap()
                    .children(project.icon.iter().map(|icon| icon.render(px(20.))))
                    .child(label(name.clone()).flex_1().min_w_0().truncate())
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
                                        if let Err(error) = view.set_project_icon(&root, None, cx) {
                                            view.error = Some(format!("{error:#}"));
                                            cx.notify();
                                        }
                                    }
                                }))
                        ))
                    })
                    .child(control!(
                        format!("Project actions/{name}"),
                        Button::new("project-actions")
                            .small()
                            .ghost()
                            .label("Actions")
                            .on_click(cx.listener({
                                let root = root.clone();
                                move |view, _, window, cx| {
                                    view.open_project_actions(root.clone(), window, cx);
                                }
                            }))
                    ))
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
                    ))
                    .child(control!(
                        format!("Remove project/{}", project.name),
                        Button::new("remove-project")
                            .small()
                            .ghost()
                            .label("Remove")
                            .tooltip("Remove from saved projects")
                            .on_click(cx.listener({
                                let root = project.root.clone();
                                move |view, _, _, cx| {
                                    let mut prefs = view.prefs.clone();
                                    prefs.projects.retain(|project| project.root != root);
                                    let _ = view.persist_projects(prefs, cx);
                                }
                            }))
                    )),
            );
        }
        row.child(hint(project.root.display().to_string(), cx).truncate())
            .children(project.repositories.iter().map(|path| {
                let root = project.root.clone();
                let repository = path.clone();
                h_flex()
                    .id(SharedString::from(path.to_string_lossy().into_owned()))
                    .gap_2()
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
                                if let Some(project) = prefs
                                    .projects
                                    .iter_mut()
                                    .find(|project| project.root == root)
                                {
                                    project.repositories.retain(|path| *path != repository);
                                    let _ = view.persist_projects(prefs, cx);
                                }
                            }))
                    ))
            }))
            .child(h_flex().child(control!(
                format!("Attach repositories/{}", project.name),
                Button::new("attach-repositories")
                    .small()
                    .ghost()
                    .icon(IconName::Plus)
                    .label("Attach repositories")
                    .disabled(self.adding_project)
                    .on_click(cx.listener({
                        let root = project.root.clone();
                        move |view, _, window, cx| {
                            view.choose_repositories(Some(root.clone()), window, cx);
                        }
                    }))
            )))
    }
}
