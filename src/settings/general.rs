use super::*;
use crate::app_updates::{self, CheckStatus, InstallStatus};
use gpui_component::switch::Switch;

#[derive(Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) enum SendShortcut {
    #[default]
    Enter,
    CommandEnter,
}

impl SendShortcut {
    pub(crate) fn label(self) -> &'static str {
        match self {
            Self::Enter => "Enter",
            Self::CommandEnter if cfg!(target_os = "macos") => "⌘Enter",
            Self::CommandEnter => "Ctrl+Enter",
        }
    }

    pub(super) fn is_default(&self) -> bool {
        *self == Self::default()
    }
}

#[derive(Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub(crate) enum FollowUp {
    #[default]
    Queue,
    Steer,
}

impl FollowUp {
    pub(super) fn is_default(&self) -> bool {
        *self == Self::default()
    }
}

fn setting(
    title: &'static str,
    description: impl Into<SharedString>,
    input: impl IntoElement,
    cx: &App,
) -> Div {
    h_flex()
        .flex_wrap()
        .gap_x_3()
        .gap_y_2()
        .px_3()
        .py_2()
        .child(
            v_flex()
                .flex_1()
                .min_w(px(176.))
                .gap_0p5()
                .child(label(title))
                .child(hint(description, cx).text_xs()),
        )
        .child(div().flex_shrink_0().ml_auto().child(input))
}

fn setting_section(title: &'static str, rows: impl IntoIterator<Item = Div>, cx: &App) -> Div {
    v_flex()
        .gap_2()
        .child(section_title(title))
        .child(
            settings_group(cx).children(rows.into_iter().enumerate().map(|(index, row)| {
                row.when(index > 0, |row| {
                    row.border_t_1().border_color(cx.theme().border)
                })
            })),
        )
}

fn toggle(id: &'static str, title: &'static str, enabled: bool) -> Button {
    Button::new(id).ghost().tooltip(title).child(
        Switch::new((id, 0_u32))
            .label(if enabled { "On" } else { "Off" })
            .checked(enabled),
    )
}

impl Settings {
    fn app_updates(&self, cx: &Context<Self>) -> Div {
        let checker = self.update_checker.read(cx);
        let status = match (
            &checker.install_status,
            checker.status,
            checker.available.as_ref(),
        ) {
            (InstallStatus::Installing, _, Some(update)) => {
                format!("Installing Bear {}…", update.version)
            }
            (InstallStatus::Installed, _, Some(update)) => format!(
                "Bear {} is installed. Quit and reopen Bear to use it.",
                update.version
            ),
            (_, CheckStatus::Idle, _) => "Check GitHub for the latest release.".into(),
            (_, CheckStatus::Checking, _) => "Checking for updates…".into(),
            (InstallStatus::Failed(error), _, _) => error.clone(),
            (_, CheckStatus::Checked, Some(update)) if checker.can_install() => {
                format!("Bear {} is ready to install.", update.version)
            }
            (_, CheckStatus::Checked, Some(update)) => {
                format!("Bear {} is available to download.", update.version)
            }
            (_, CheckStatus::Checked, None) => "Bear is up to date.".into(),
            (_, CheckStatus::Failed, _) => "Could not check GitHub for updates.".into(),
        };
        let release = match checker.available.as_ref() {
            Some(update) => Some(("View Release", update.release_url.clone())),
            None if checker.status == CheckStatus::Failed => {
                Some(("View Releases", app_updates::RELEASES_URL.into()))
            }
            None => None,
        };
        let actions = h_flex().gap_2().child(control!(
            "Check for Updates",
            Button::new("check-for-app-updates")
                .label("Check for Updates")
                .small()
                .disabled(checker.status == CheckStatus::Checking || checker.install_locked())
                .on_click(cx.listener(|view, _, _, cx| {
                    view.update_checker.update(cx, UpdateChecker::check);
                }))
        ));
        let actions = actions
            .when(
                checker.can_install() && !checker.install_locked(),
                |actions| {
                    actions.child(control!(
                        "Install Update",
                        Button::new("install-app-update")
                            .label("Install Update")
                            .primary()
                            .small()
                            .disabled(checker.status == CheckStatus::Checking)
                            .on_click(cx.listener(|view, _, _, cx| {
                                view.update_checker.update(cx, UpdateChecker::install);
                            }))
                    ))
                },
            )
            .when_some(release, |actions, (label, url)| {
                actions.child(control!(
                    label,
                    Button::new("view-app-release")
                        .label(label)
                        .small()
                        .on_click(move |_, _, cx| app_updates::open_release(&url, cx))
                ))
            });
        control!(
            status.clone(),
            setting(
                concat!("Bear ", env!("CARGO_PKG_VERSION")),
                status,
                actions,
                cx,
            )
        )
    }

    pub(super) fn general(&self, cx: &Context<Self>) -> Div {
        let shortcuts = [SendShortcut::Enter, SendShortcut::CommandEnter].map(|shortcut| {
            let name = shortcut.label();
            control!(
                name,
                choice(name, name, self.prefs.send_shortcut == shortcut).on_click(cx.listener(
                    move |view, _, _, cx| {
                        let mut prefs = view.prefs.clone();
                        prefs.send_shortcut = shortcut;
                        view.persist(prefs, cx);
                    }
                ))
            )
        });
        let follow_ups =
            [(FollowUp::Queue, "Queue"), (FollowUp::Steer, "Steer")].map(|(mode, name)| {
                control!(
                    name,
                    choice(name, name, self.prefs.follow_up == mode).on_click(cx.listener(
                        move |view, _, _, cx| {
                            let mut prefs = view.prefs.clone();
                            prefs.follow_up = mode;
                            view.persist(prefs, cx);
                        }
                    ))
                )
            });
        v_flex().gap_5()
            .child(setting_section("App updates", [self.app_updates(cx)], cx))
            .child(setting_section("Conversations", [
setting("Send message with",
                match self.prefs.send_shortcut {
                    SendShortcut::Enter => "Shift+Enter adds a new line.",
                    SendShortcut::CommandEnter => "Enter adds a new line.",
                },
                h_flex().gap_1().children(shortcuts),
                cx,
            ),
setting("Follow-up behavior",
                "Steer sends text into a running Codex turn. Other follow-ups queue.",
                h_flex().gap_1().children(follow_ups),
                cx,
            ),
setting("Generate conversation titles",
                "Let Codex suggest a title in the background for new local conversations without a custom title.",
                control!(
                    "Generate conversation titles",
                    toggle(
                        "generate-conversation-titles",
                        "Generate conversation titles",
                        self.prefs.generates_conversation_titles(),
                    )
                    .on_click(cx.listener(|view, _, _, cx| {
                        let mut prefs = view.prefs.clone();
                        prefs.generate_conversation_titles = Some(!prefs.generates_conversation_titles());
                        view.persist(prefs, cx);
                    }))
                ),
                cx,
            ),
setting("Suggest follow-up actions",
                "Show suggested next steps after an agent replies.",
                control!(
                    "Suggest follow-up actions",
                    toggle(
                        "prompt-suggestions",
                        "Suggest follow-up actions",
                        self.prefs.shows_prompt_suggestions(),
                    )
                    .on_click(cx.listener(|view, _, _, cx| {
                        let mut prefs = view.prefs.clone();
                        prefs.prompt_suggestions = Some(!prefs.shows_prompt_suggestions());
                        view.persist(prefs, cx);
                    }))
                ),
                cx,
            ),
], cx))
            .child(setting_section("Workflow", [
setting("Auto-archive merged PRs",
                "Archive idle conversations when their pull request is merged and remove eligible worktrees.",
                control!("Auto-archive merged PRs", toggle("auto-settle-merged-prs", "Auto-archive merged PRs", self.prefs.auto_settle_merged_prs)
                    .on_click(cx.listener(|view, _, _, cx| {
                        let mut prefs = view.prefs.clone();
                        prefs.auto_settle_merged_prs = !prefs.auto_settle_merged_prs;
                        view.persist(prefs, cx);
                    }))),
                cx,
            ),
setting("Agent permissions",
                "Full access skips tool approval prompts for Codex and ACP agents. Restart Bear to apply.",
                h_flex().gap_1().children(
                    [(false, "Full access"), (true, "Ask for approval")].map(|(ask, name)| {
                        control!(
                            name,
                            choice(name, name, self.prefs.ask_for_agent_approval == ask)
                                .on_click(cx.listener(move |view, _, _, cx| {
                                    let mut prefs = view.prefs.clone();
                                    prefs.ask_for_agent_approval = ask;
                                    view.persist(prefs, cx);
                                }))
                        )
                    }),
                ),
                cx,
            ),
], cx))
            .child(setting_section("Alerts & power", [
setting("Agent notifications",
                if cfg!(target_os = "macos") {
                    "Show a macOS notification when a conversation finishes while Bear is in the background."
                } else {
                    "Available on macOS."
                },
                control!(
                    "Agent notifications",
                    toggle(
                        "agent-notifications",
                        "Agent notifications",
                        self.prefs.agent_notifications
                    )
                    .disabled(!cfg!(target_os = "macos"))
                    .on_click(cx.listener(|view, _, _, cx| {
                        let mut prefs = view.prefs.clone();
                        prefs.agent_notifications = !prefs.agent_notifications;
                        view.persist(prefs, cx);
                    }))
                ),
                cx,
            ),
setting("Keep awake while agents run",
                if cfg!(target_os = "macos") {
                    "Prevent idle system sleep while Bear is running agents."
                } else {
                    "Available on macOS."
                },
                control!(
                    "Keep awake while agents run",
                    toggle(
                        "keep-awake",
                        "Keep awake while agents run",
                        self.prefs.keep_awake
                    )
                    .disabled(!cfg!(target_os = "macos"))
                    .on_click(cx.listener(|view, _, _, cx| {
                        let mut prefs = view.prefs.clone();
                        prefs.keep_awake = !prefs.keep_awake;
                        view.persist(prefs, cx);
                    }))
                ),
                cx,
            ),
], cx))
    }
}
