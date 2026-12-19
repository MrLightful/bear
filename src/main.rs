#![cfg_attr(windows, windows_subsystem = "windows")]

// Only the installed qualification build needs names for the painted controls.
macro_rules! control {
    ($name:expr, $child:expr $(,)?) => {{
        #[cfg(all(feature = "qualification", target_os = "macos"))]
        let key = SharedString::from($name);
        let element = div().child($child);
        #[cfg(all(feature = "qualification", target_os = "macos"))]
        let element = crate::qualification::observe(key, element);
        element
    }};
}

mod agent_instructions;
mod app_updates;
mod assets;
mod background;
mod changes;
mod file_icons;
mod fonts;
mod git;
mod github;
#[cfg(unix)]
mod machines;
mod open_in;
mod paths;
mod questions;
mod settings;
mod ui;

mod conversation;
#[cfg(all(feature = "qualification", target_os = "macos"))]
mod qualification;

use anyhow::{Context as _, Result};
use conversation::{Desktop, archive_names};
use gpui::{prelude::*, *};
use gpui_component::{Root, WindowExt};
use huggler::{Huggler, Provider};
use std::{path::PathBuf, sync::Arc};

const APP_ID: &str = "dev.huggler.stage2";
actions!(
    huggler_desktop,
    [
        Quit,
        CheckForUpdates,
        OpenSettings,
        NewConversation,
        NewConversationWithSetup,
        FocusMessage,
        SendMessage,
        CloseDocument,
        SaveDocument,
        ToggleConversations,
        ToggleWorkspaceSidebar,
        ToggleBottomPanel,
        NextWorkspaceTab,
        PreviousWorkspaceTab,
        JumpToLatestMessage,
        StopCurrentThread
    ]
);

fn main() -> Result<()> {
    let mut args = std::env::args_os().skip(1);
    if let Some(
        mode @ ("--background"
        | "--supervise"
        | "--inspect-pull-request"
        | "--publish-pull-request"),
    ) = args.next().as_deref().and_then(std::ffi::OsStr::to_str)
    {
        if mode == "--supervise" {
            let result = background::supervise(args);
            if let Err(error) = &result {
                println!("Error {error:#}");
            }
            return result;
        }
        #[cfg(windows)]
        {
            use windows_sys::Win32::System::Console::{ATTACH_PARENT_PROCESS, AttachConsole};

            // SAFETY: This runs before startup creates threads or uses standard I/O.
            // A parent without a console can still supply redirected streams.
            unsafe { AttachConsole(ATTACH_PARENT_PROCESS) };
        }
        if mode == "--background" {
            return background::launch(args);
        }
        let target = args
            .next()
            .and_then(|arg| arg.into_string().ok())
            .context("Expected the pull request target")?;
        anyhow::ensure!(args.next().is_none(), "Unexpected pull request argument");
        if mode == "--inspect-pull-request" {
            println!("{}", github::inspect_pull_request(&target)?);
        } else {
            let url =
                tokio::runtime::Runtime::new()?.block_on(github::publish_from_stdin(&target))?;
            println!("{url}");
        }
        return Ok(());
    }
    let paths = paths::StoragePaths::discover()?;
    #[cfg(all(feature = "qualification", target_os = "macos"))]
    let driver = qualification::load()?;

    #[cfg(all(feature = "qualification", target_os = "macos"))]
    let interactive = driver.is_none();
    #[cfg(not(all(feature = "qualification", target_os = "macos")))]
    let interactive = true;
    #[cfg(all(feature = "qualification", target_os = "macos"))]
    let focus_window = interactive
        || driver
            .as_ref()
            .is_some_and(|steps| steps.iter().any(qualification::Step::captures_window));
    #[cfg(not(all(feature = "qualification", target_os = "macos")))]
    let focus_window = interactive;

    let (mut prefs, load_error) = match settings::Preferences::load(&paths.state_dir()) {
        Ok(prefs) => (prefs, None),
        Err(error) => (
            settings::Preferences::default(),
            Some(format!("Could not read settings. {error}")),
        ),
    };
    let mut options = paths.runtime_options()?;
    options.agent_tools = true;
    let jobs = background::Session::new()?;
    let agent_instructions = Arc::new(agent_instructions::AgentInstructions::new(
        prefs.shows_prompt_suggestions(),
        jobs.launcher()?,
    ));
    options.output.text = agent_instructions.clone();
    options.codex.workspace_write = true;
    let state = paths.state_dir();
    options.codex.executable = std::env::var_os("HUGGLER_CODEX")
        .map(PathBuf::from)
        .or_else(|| prefs.codex_executable.clone())
        .unwrap_or_else(|| {
            settings::default_executable(&state, Provider::Codex, &options.codex.executable)
        });
    options.claude_agent.executable = std::env::var_os("HUGGLER_CLAUDE_ACP")
        .map(PathBuf::from)
        .or_else(|| prefs.claude_agent_executable.clone())
        .unwrap_or_else(|| {
            settings::default_executable(
                &state,
                Provider::ClaudeAgent,
                &options.claude_agent.executable,
            )
        });
    if let Some(path) = std::env::var_os("HUGGLER_PROVIDERS") {
        let file = std::fs::File::open(path).context("open provider instance configuration")?;
        options.instances =
            serde_json::from_reader(file).context("parse provider instance list")?;
        anyhow::ensure!(
            options
                .instances
                .iter()
                .all(|instance| !matches!(instance.id.as_str(), "codex" | "claudeAgent")),
            "HUGGLER_PROVIDERS must use unique IDs distinct from codex and claudeAgent"
        );
    }
    prefs.configure_providers(&mut options, &state)?;
    let executor = tokio::runtime::Runtime::new()?;
    options.agent_project_catalog = Some(Arc::new(settings::projects::AgentProjectCatalog(
        state.clone(),
    )));
    options.agent_repository_access = Some(Arc::new(github::AgentGitHubAccess(
        executor.handle().clone(),
    )));
    let runtime = Arc::new(executor.block_on(Huggler::open(options))?);
    // The runtime now holds the database owner lock. Reclaim legacy names
    // before any workspace paths are cached by the desktop.
    match archive_names::reclaim(&state, None) {
        Ok(moves) => prefs.relocate_worktrees(&state, &moves),
        Err(error) => eprintln!("Could not reclaim archived worktree names: {error:#}"),
    }
    let cleanup_runtime = runtime.clone();
    let cleanup_state = paths.state_dir();
    executor.spawn(async move {
        loop {
            match settings::Preferences::load(&cleanup_state) {
                Ok(prefs) if prefs.automatic_worktree_cleanup => {
                    let runtime = cleanup_runtime.clone();
                    match tokio::task::spawn_blocking(move || runtime.cleanup_orphaned_worktrees())
                        .await
                    {
                        Ok(Ok(_)) => {}
                        Ok(Err(error)) => {
                            eprintln!("Could not clean up worktrees: {error}");
                        }
                        Err(error) => {
                            eprintln!("Worktree cleanup task failed: {error}");
                        }
                    }
                }
                Ok(_) => {}
                Err(error) => eprintln!("Could not read cleanup preference: {error}"),
            }
            tokio::time::sleep(std::time::Duration::from_secs(60 * 60)).await;
        }
    });

    #[cfg(unix)]
    runtime.set_service_host(
        huggler::services::Kind::Terminal,
        Some(Box::new(huggler::services::terminal::TerminalHost)),
    )?;

    let app = Application::new().with_assets(assets::Assets);
    app.run(move |cx| {
        gpui_component::init(cx);
        fonts::init(cx);
        ui::init_theme(cx);
        // GPUI maps secondary to Command on macOS and Control on other platforms.
        cx.bind_keys([
            KeyBinding::new("secondary-q", Quit, None),
            KeyBinding::new("secondary-,", OpenSettings, None),
            KeyBinding::new("secondary-n", NewConversation, None),
            KeyBinding::new("secondary-shift-n", NewConversationWithSetup, None),
            KeyBinding::new(
                "shift-enter",
                gpui_component::input::Enter { secondary: true },
                Some("HugglerComposer > Input"),
            ),
            KeyBinding::new(
                "secondary-enter",
                SendMessage,
                Some("HugglerComposer && command_to_send > Input"),
            ),
            KeyBinding::new("secondary-l", FocusMessage, None),
            KeyBinding::new("secondary-b", ToggleConversations, None),
            KeyBinding::new("secondary-alt-b", ToggleWorkspaceSidebar, None),
            KeyBinding::new("secondary-j", ToggleBottomPanel, None),
            KeyBinding::new("ctrl-tab", NextWorkspaceTab, None),
            KeyBinding::new("ctrl-shift-tab", PreviousWorkspaceTab, None),
            KeyBinding::new("secondary-shift-j", JumpToLatestMessage, None),
            KeyBinding::new("secondary-shift-k", StopCurrentThread, None),
            KeyBinding::new(
                "secondary-w",
                CloseDocument,
                Some(conversation::DOCUMENT_CONTEXT),
            ),
            KeyBinding::new(
                "secondary-s",
                SaveDocument,
                Some(conversation::DOCUMENT_CONTEXT),
            ),
        ]);
        cx.set_menus(vec![
            Menu {
                name: "Bear".into(),
                items: vec![
                    MenuItem::action("Create", NewConversation),
                    MenuItem::action("Create with Setup…", NewConversationWithSetup),
                    MenuItem::action("Settings…", OpenSettings),
                    MenuItem::action("Check for Updates…", CheckForUpdates),
                    MenuItem::action("Focus Message", FocusMessage),
                    MenuItem::action("Stop Current Thread", StopCurrentThread),
                    MenuItem::separator(),
                    MenuItem::action("Quit Bear", Quit),
                ],
            },
            Menu {
                name: "View".into(),
                items: vec![
                    MenuItem::action("Toggle Conversations", ToggleConversations),
                    MenuItem::action("Toggle Workspace Sidebar", ToggleWorkspaceSidebar),
                    MenuItem::action("Toggle Bottom Panel", ToggleBottomPanel),
                    MenuItem::separator(),
                    MenuItem::action("Next Workspace Tab", NextWorkspaceTab),
                    MenuItem::action("Previous Workspace Tab", PreviousWorkspaceTab),
                    MenuItem::action("Jump to Latest Message", JumpToLatestMessage),
                ],
            },
        ]);

        let handle = executor.handle().clone();
        let owner = runtime.clone();
        cx.on_app_quit(move |_| {
            // GPUI bounds the time it will poll a quit future. Join provider workers
            // here while the Tokio executor is still running, including on macOS Quit.
            if let Err(error) = executor.block_on(owner.close()) {
                eprintln!("Could not close Bear: {error}");
            }
            std::future::ready(())
        })
        .detach();
        cx.on_window_closed(|cx| {
            if cx.windows().is_empty() {
                cx.quit();
            }
        })
        .detach();

        let bounds = Bounds::centered(None, size(px(1120.), px(740.)), cx);
        let window_handle = cx
            .open_window(
                WindowOptions {
                    window_bounds: Some(WindowBounds::Windowed(bounds)),
                    window_min_size: Some(size(px(640.), px(440.))),
                    focus: focus_window,
                    app_id: Some(APP_ID.into()),
                    ..Default::default()
                },
                |window, cx| {
                    window.set_window_title("Bear");
                    let view = cx.new(|cx| {
                        Desktop::new(
                            runtime,
                            handle,
                            paths,
                            prefs,
                            load_error,
                            agent_instructions,
                            jobs,
                            window,
                            cx,
                        )
                    });
                    let desktop = view.downgrade();
                    window.on_window_should_close(cx, move |window, cx| {
                        desktop
                            .update(cx, |view, cx| view.can_close_with_edits(window, cx))
                            .unwrap_or(true)
                    });
                    cx.new(|cx| Root::new(view, window, cx))
                },
            )
            .expect("open Bear window");
        cx.on_action(move |_: &Quit, cx| {
            cx.defer(move |cx| {
                let _ = AnyWindowHandle::from(window_handle).update(cx, |root, window, cx| {
                    let Ok(root) = root.downcast::<Root>() else {
                        return;
                    };
                    let Ok(desktop) = root.read(cx).view().clone().downcast::<Desktop>() else {
                        return;
                    };
                    desktop.update(cx, |view, cx| {
                        if view.can_close_with_edits(window, cx) {
                            cx.quit();
                        }
                    });
                });
            });
        });
        desktop_action::<CheckForUpdates>(window_handle, Desktop::check_for_updates, cx);
        desktop_action::<FocusMessage>(window_handle, Desktop::focus_message, cx);
        desktop_action::<ToggleConversations>(window_handle, Desktop::toggle_navigation, cx);
        desktop_action::<ToggleWorkspaceSidebar>(
            window_handle,
            Desktop::toggle_workspace_sidebar,
            cx,
        );
        desktop_action::<ToggleBottomPanel>(window_handle, Desktop::toggle_bottom_panel, cx);
        desktop_action::<NextWorkspaceTab>(
            window_handle,
            |view, window, cx| {
                view.cycle_workspace_tab(false, window, cx);
            },
            cx,
        );
        desktop_action::<PreviousWorkspaceTab>(
            window_handle,
            |view, window, cx| {
                view.cycle_workspace_tab(true, window, cx);
            },
            cx,
        );
        desktop_action::<JumpToLatestMessage>(window_handle, Desktop::jump_to_latest_message, cx);
        desktop_action::<StopCurrentThread>(
            window_handle,
            |view, _, cx| {
                view.stop_current_thread(cx);
            },
            cx,
        );
        if focus_window {
            cx.activate(true);
        }
        #[cfg(all(feature = "qualification", target_os = "macos"))]
        if let Some(driver) = driver {
            qualification::run(driver, window_handle.into(), cx);
        }
    });
    Ok(())
}

// A dismissed popover can leave GPUI without a focused element to route through.
fn desktop_action<A: Action>(
    window_handle: WindowHandle<Root>,
    perform: fn(&mut Desktop, &mut Window, &mut Context<Desktop>),
    cx: &mut App,
) {
    cx.on_action(move |_: &A, cx| {
        cx.defer(move |cx| {
            let _ = AnyWindowHandle::from(window_handle).update(cx, |root, window, cx| {
                if window.has_active_dialog(cx) || window.has_active_sheet(cx) {
                    return;
                }
                if let Ok(root) = root.downcast::<Root>()
                    && let Ok(desktop) = root.read(cx).view().clone().downcast::<Desktop>()
                {
                    desktop.update(cx, |view, cx| perform(view, window, cx));
                }
            });
        });
    });
}
