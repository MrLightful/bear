use super::*;
use gpui_component::menu::{DropdownMenu, PopupMenuItem};
use huggler::providers::codex::mcp_settings::{
    EffectiveMcpServer, EffectiveMcpSettings, McpConfigOrigin, McpProjectAvailability,
    ProjectMcpEdit,
};
use uuid::Uuid;

#[derive(Default)]
pub(super) struct Panel {
    instance: Option<ProviderInstanceId>,
    checkouts: Vec<Checkout>,
    checkout: Option<PathBuf>,
    settings: Option<EffectiveMcpSettings>,
    pending: Option<Uuid>,
    error: Option<String>,
}

struct Checkout {
    path: PathBuf,
    name: String,
}

fn project_checkouts(repositories: Vec<PathBuf>) -> Vec<Checkout> {
    let mut checkouts = Vec::new();
    let mut seen = HashSet::new();
    for repository in repositories {
        let (main, linked) =
            crate::git::linked_worktrees(&repository).unwrap_or_else(|_| (repository, Vec::new()));
        if seen.insert(main.clone()) {
            checkouts.push(Checkout {
                name: format!("Main checkout · {}", main.display()),
                path: main,
            });
        }
        for worktree in linked {
            if seen.insert(worktree.path.clone()) {
                let branch = worktree.branch.as_deref().unwrap_or("Detached worktree");
                checkouts.push(Checkout {
                    name: format!("{branch} · {}", worktree.path.display()),
                    path: worktree.path,
                });
            }
        }
    }
    checkouts
}

impl Settings {
    pub(super) fn load_project_mcp(&mut self, cx: &mut Context<Self>) {
        self.project_mcp = Panel::default();
        let Some(project) = self.project(&self.detail_project) else {
            return;
        };
        if project.repositories.is_empty() {
            return;
        }
        let repositories = project.repositories.clone();
        self.project_mcp.instance = self
            .runtime
            .provider_instances()
            .filter(|instance| instance.driver == Provider::Codex)
            .min_by_key(|instance| {
                (
                    instance.id.as_str() != Provider::Codex.key(),
                    instance.id.as_str(),
                )
            })
            .map(|instance| instance.id.clone());
        let request = Uuid::new_v4();
        self.project_mcp.pending = Some(request);
        let job = cx.background_spawn(async move { project_checkouts(repositories) });
        cx.spawn(async move |view, cx| {
            let checkouts = job.await;
            let _ = view.update(cx, |view, cx| {
                let panel = &mut view.project_mcp;
                if panel.pending != Some(request) {
                    return;
                }
                panel.pending = None;
                panel.checkout = checkouts.first().map(|checkout| checkout.path.clone());
                panel.checkouts = checkouts;
                view.update_project_mcp(None, cx);
                cx.notify();
            });
        })
        .detach();
    }

    fn update_project_mcp(
        &mut self,
        edit: Option<(String, ProjectMcpEdit)>,
        cx: &mut Context<Self>,
    ) {
        let panel = &mut self.project_mcp;
        let (Some(instance), Some(checkout)) = (panel.instance.clone(), panel.checkout.clone())
        else {
            return;
        };
        if panel.pending.is_some()
            || !self
                .runtime
                .provider_instances()
                .any(|registered| registered.id == instance && registered.driver == Provider::Codex)
        {
            return;
        }
        let write = if let Some((name, edit)) = edit {
            let Some(settings) = panel.settings.as_ref() else {
                return;
            };
            if settings.project.availability == McpProjectAvailability::Inactive {
                return;
            }
            Some((settings.revision.clone(), name, edit))
        } else {
            None
        };
        let request = Uuid::new_v4();
        panel.pending = Some(request);
        panel.error = None;
        let runtime = self.runtime.clone();
        let job = cx.background_spawn(async move {
            let save_error = if let Some((revision, name, edit)) = write {
                runtime
                    .write_project_mcp_settings(instance.as_str(), &checkout, revision, name, edit)
                    .await
                    .err()
            } else {
                None
            };
            // Refresh even after a rejected write so a stale revision can be retried.
            let settings = runtime
                .read_effective_mcp_settings(instance.as_str(), &checkout)
                .await;
            (save_error, settings)
        });
        cx.spawn(async move |view, cx| {
            let (save_error, settings) = job.await;
            let _ = view.update(cx, |view, cx| {
                let panel = &mut view.project_mcp;
                if panel.pending != Some(request) {
                    return;
                }
                panel.pending = None;
                panel.error = save_error.map(|error| error.to_string());
                panel.settings = match settings {
                    Ok(settings) => settings,
                    Err(error) => {
                        panel.error.get_or_insert_with(|| error.to_string());
                        None
                    }
                };
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    fn change_project_mcp_target(
        &mut self,
        cx: &mut Context<Self>,
        change: impl FnOnce(&mut Panel),
    ) {
        let panel = &mut self.project_mcp;
        if self.page != Page::ProjectMcp || panel.pending.is_some() {
            return;
        }
        change(panel);
        panel.settings = None;
        panel.error = None;
        self.update_project_mcp(None, cx);
        cx.notify();
    }

    pub(super) fn project_mcp_panel(&self, cx: &Context<Self>) -> Div {
        let panel = &self.project_mcp;
        let busy = panel.pending.is_some();
        let providers = self.runtime.provider_instances().collect::<Vec<_>>();
        let instance = providers
            .iter()
            .find(|instance| Some(&instance.id) == panel.instance.as_ref());
        let provider_label =
            |id: &ProviderInstanceId| self.runtime.output().provider_label(id.as_str()).to_owned();
        let provider_options = providers
            .iter()
            .map(|instance| (instance.id.clone(), provider_label(&instance.id)))
            .collect::<Vec<_>>();
        let checkout_options = panel
            .checkouts
            .iter()
            .map(|checkout| (checkout.path.clone(), checkout.name.clone()))
            .collect::<Vec<_>>();
        let checkout_name = checkout_options
            .iter()
            .find(|(path, _)| Some(path) == panel.checkout.as_ref())
            .map(|(_, name)| name.clone());
        let selected_instance = panel.instance.clone();
        let view = cx.weak_entity();
        let providers_menu = Button::new("project-mcp-provider")
            .small()
            .label(instance.map_or_else(
                || "Select provider".into(),
                |instance| provider_label(&instance.id),
            ))
            .disabled(busy)
            .dropdown_caret(true)
            .dropdown_menu(move |mut menu, _, _| {
                menu = menu.scrollable(true);
                for (id, name) in &provider_options {
                    let selected = selected_instance.as_ref() == Some(id);
                    let (id, view) = (id.clone(), view.clone());
                    menu = menu.item(
                        PopupMenuItem::element({
                            let name = name.clone();
                            move |_, _| control!(name.clone(), div().child(name.clone()))
                        })
                        .checked(selected)
                        .on_click(move |_, _, cx| {
                            let _ = view.update(cx, |view, cx| {
                                view.change_project_mcp_target(cx, |panel| {
                                    panel.instance = Some(id.clone());
                                });
                            });
                        }),
                    );
                }
                menu
            });

        let selected_checkout = panel.checkout.clone();
        let view = cx.weak_entity();
        let checkout_menu = Button::new("project-mcp-checkout")
            .small()
            .max_w_full()
            .child(
                div()
                    .truncate()
                    .child(checkout_name.unwrap_or_else(|| "Select checkout".into())),
            )
            .disabled(busy || checkout_options.len() <= 1)
            .dropdown_caret(true)
            .dropdown_menu(move |mut menu, _, _| {
                menu = menu.scrollable(true);
                for (path, name) in &checkout_options {
                    let selected = selected_checkout.as_ref() == Some(path);
                    let (path, view) = (path.clone(), view.clone());
                    menu = menu.item(
                        PopupMenuItem::element({
                            let name = name.clone();
                            move |_, _| control!(name.clone(), div().child(name.clone()))
                        })
                        .checked(selected)
                        .on_click(move |_, _, cx| {
                            let _ = view.update(cx, |view, cx| {
                                view.change_project_mcp_target(cx, |panel| {
                                    panel.checkout = Some(path.clone());
                                });
                            });
                        }),
                    );
                }
                menu
            });

        let supported = instance.is_some_and(|instance| instance.driver == Provider::Codex);
        v_flex()
            .gap_2()
            .when_some(self.project(&self.detail_project), |section, project| {
                section.child(section_title(project.name.clone()))
            })
            .child(
                h_flex()
                    .gap_2()
                    .flex_wrap()
                    .child(control!("Project MCP provider", providers_menu))
                    .when(supported, |row| {
                        row.child(control!("Project MCP checkout", checkout_menu))
                    })
                    .when(supported, |row| {
                        row.child(control!(
                            "Refresh project MCP",
                            Button::new("refresh-project-mcp")
                                .small()
                                .label("Refresh")
                                .disabled(busy || panel.checkout.is_none())
                                .on_click(
                                    cx.listener(|view, _, _, cx| view.update_project_mcp(None, cx))
                                )
                        ))
                    }),
            )
            .when(busy, |section| {
                section.child(hint("Loading project MCP settings…", cx))
            })
            .when(!busy && !supported, |section| {
                section.child(control!(
                    "Project MCP unsupported",
                    hint(
                        "Project MCP settings are available for Codex instances.",
                        cx
                    )
                ))
            })
            .when_some(panel.error.as_ref(), |section, error| {
                section.child(control!(
                    format!("Project MCP error/{error}"),
                    hint(error.clone(), cx).text_color(cx.theme().danger)
                ))
            })
            .when(
                !busy
                    && supported
                    && panel.checkout.is_some()
                    && panel.settings.is_none()
                    && panel.error.is_none(),
                |section| {
                    section.child(hint(
                        "This Codex version does not expose effective MCP settings.",
                        cx,
                    ))
                },
            )
            .when_some(panel.settings.as_ref(), |section, settings| {
                let inactive = settings.project.availability == McpProjectAvailability::Inactive;
                section
                    .child(hint(
                        format!("Project config · {}", settings.project.file.display()),
                        cx,
                    ))
                    .when(inactive, |section| {
                        section.child(control!(
                            "Project MCP inactive",
                            hint(
                                "Codex has not activated this checkout’s project configuration.",
                                cx
                            )
                        ))
                    })
                    .when(settings.servers.is_empty(), |section| {
                        section.child(hint("No effective MCP servers.", cx))
                    })
                    .children(
                        settings
                            .servers
                            .iter()
                            .map(|server| self.project_mcp_row(server, busy || inactive, cx)),
                    )
            })
    }

    fn project_mcp_row(&self, entry: &EffectiveMcpServer, locked: bool, cx: &Context<Self>) -> Div {
        let name = &entry.server.name;
        let effective = state(entry.server.enabled);
        let project = entry.project_enabled.map_or("Inherit", state);
        let source = entry
            .enabled_origin
            .as_ref()
            .map_or_else(|| "Default or unreported".into(), origin_label);
        let reserved = *name == self.runtime.output().name;
        v_flex()
            .gap_1()
            .pt_2()
            .border_t_1()
            .border_color(cx.theme().border)
            .child(label(name.clone()))
            .child(control!(
                format!("Project MCP effective/{name}/{effective}/{source}"),
                hint(format!("Effective · {effective} · {source}"), cx)
            ))
            .when_some(entry.connection_origin.as_ref(), |row, origin| {
                row.child(hint(
                    format!("Connection source · {}", origin_label(origin)),
                    cx,
                ))
            })
            .when_some(entry.args_origin.as_ref(), |row, origin| {
                row.child(hint(
                    format!("Arguments source · {}", origin_label(origin)),
                    cx,
                ))
            })
            .child(control!(
                format!("Project MCP override/{name}/{project}"),
                hint(format!("Project override · {project}"), cx)
            ))
            .when(reserved, |row| {
                row.child(hint("Reserved for Bear’s built-in tools", cx))
            })
            .child(
                h_flex().gap_1().flex_wrap().children(
                    [
                        ("Inherit", None, ProjectMcpEdit::Inherit),
                        ("Enable", Some(true), ProjectMcpEdit::Enable),
                        ("Disable", Some(false), ProjectMcpEdit::Disable),
                    ]
                    .map(|(caption, enabled, edit)| {
                        let selected = enabled == entry.project_enabled;
                        let name = name.clone();
                        let id = SharedString::from(format!("Project MCP {caption}/{name}"));
                        control!(
                            id.clone(),
                            choice(id, caption, selected)
                                .disabled(locked || reserved)
                                .when(!selected, |button| {
                                    button.on_click(cx.listener(move |view, _, _, cx| {
                                        view.update_project_mcp(Some((name.clone(), edit)), cx);
                                    }))
                                })
                        )
                    }),
                ),
            )
    }
}

fn state(enabled: bool) -> &'static str {
    if enabled { "Enabled" } else { "Disabled" }
}

fn origin_label(origin: &McpConfigOrigin) -> String {
    let mut label = origin.layer.clone();
    if let Some(file) = &origin.file {
        label.push_str(&format!(" · {}", file.display()));
    }
    if let Some(profile) = &origin.profile {
        label.push_str(&format!(" · {profile}"));
    }
    label
}
