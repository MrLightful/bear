use super::*;
use gpui_component::tooltip::Tooltip;
use std::{
    io::{Read, Seek, SeekFrom},
    time::Duration,
};

#[derive(Clone, Copy, PartialEq, Eq)]
struct ContextUsage {
    tokens: u64,
    capacity: u64,
}

#[derive(Clone, PartialEq, Eq)]
struct Source {
    thread: ThreadId,
    provider: ProviderInstanceId,
    run: RunId,
    native_turn: Option<huggler::NativeTurnId>,
    running: bool,
}

pub(super) struct ContextUsageWatch {
    source: Source,
    usage: Option<ContextUsage>,
    _task: Task<()>,
}

impl Desktop {
    pub(super) fn watch_context_usage(&mut self, cx: &mut Context<Self>) {
        let Some((source, home)) = self.current.as_ref().and_then(|thread| {
            let run = thread
                .foreground_run
                .as_ref()
                .or(thread.latest_run.as_ref())?;
            let instance = self.runtime.provider_instances().find(|instance| {
                instance.id == thread.provider_instance && instance.driver == Provider::Codex
            })?;
            let source = Source {
                thread: thread.id.clone(),
                provider: instance.id.clone(),
                run: run.id.clone(),
                native_turn: run.native_turn.clone(),
                running: thread.foreground_run.is_some(),
            };
            Some((source, codex_home(instance)?))
        }) else {
            self.context_usage = None;
            return;
        };
        let mut previous_usage = None;
        if let Some(watch) = &self.context_usage {
            if watch.source == source {
                return;
            }
            if watch.source.thread == source.thread && watch.source.provider == source.provider {
                previous_usage = watch.usage;
            }
        }

        let runtime = self.runtime.clone();
        let sampled_source = source.clone();
        let task = cx.spawn(async move |view, cx| {
            let background = cx.background_executor().clone();
            let thread = sampled_source.thread.clone();
            let native = background
                .spawn(async move { runtime.read(&thread).ok()?.native_thread })
                .await;
            let mut path = None;
            loop {
                let home = home.clone();
                let native_id = native.as_ref().map(|id| id.0.clone());
                let (next_path, usage) = background
                    .spawn(async move {
                        let path = path
                            .filter(|path: &PathBuf| path.is_file())
                            .or_else(|| find_rollout(&home.join("sessions"), &native_id?, 3));
                        let usage = path.as_deref().and_then(read_usage);
                        (path, usage)
                    })
                    .await;
                path = next_path;
                let result = view.update(cx, |view, cx| {
                    let Some(watch) = &mut view.context_usage else {
                        return false;
                    };
                    if watch.source != sampled_source {
                        return false;
                    }
                    if watch.usage != usage {
                        watch.usage = usage;
                        cx.notify();
                    }
                    watch.source.running && native.is_some()
                });
                if !matches!(result, Ok(true)) {
                    break;
                }
                background.timer(Duration::from_secs(2)).await;
            }
        });
        self.context_usage = Some(ContextUsageWatch {
            source,
            usage: previous_usage,
            _task: task,
        });
    }

    pub(super) fn composer_status_controls(&self, window: &Window, cx: &Context<Self>) -> Div {
        let usage = self.context_usage.as_ref().and_then(|watch| watch.usage);
        let (value, tooltip) = match usage {
            Some(usage) => {
                let percent = (100. * usage.tokens as f64 / usage.capacity as f64).round();
                (
                    format!("{percent:.0}%"),
                    format!(
                        "{percent:.0}% of the context window used ({} of {} tokens)",
                        usage.tokens, usage.capacity
                    ),
                )
            }
            None => ("—".into(), "Context usage unavailable".into()),
        };
        let tooltip: SharedString = tooltip.into();
        let _control_name = format!("Context usage/{value}");
        let context = h_flex()
            .id("context-usage")
            .gap_1()
            .h_6()
            .text_xs()
            .text_color(cx.theme().muted_foreground)
            .child(Icon::new(IconName::ChartPie).with_size(px(14.)))
            .child(value)
            .tooltip(move |window, cx| Tooltip::new(tooltip.clone()).build(window, cx));

        h_flex()
            .gap_2()
            .flex_shrink_0()
            .child(control!(_control_name, context))
            .child(self.mcp_status_control(window, cx))
    }
}

fn codex_home(instance: &huggler::ProviderInstance) -> Option<PathBuf> {
    let env = |key| {
        instance
            .environment()
            .get(key)
            .map(PathBuf::from)
            .or_else(|| std::env::var_os(key).map(PathBuf::from))
            .filter(|path| !path.as_os_str().is_empty())
    };
    instance
        .home
        .clone()
        .or_else(|| env("CODEX_HOME"))
        .or_else(|| {
            env("HOME")
                .or_else(dirs::home_dir)
                .map(|home| home.join(".codex"))
        })
}

fn find_rollout(directory: &Path, native_id: &str, depth: usize) -> Option<PathBuf> {
    // Codex stores active rollouts under sessions/YYYY/MM/DD.
    fs::read_dir(directory)
        .ok()?
        .flatten()
        .filter_map(|entry| {
            let kind = entry.file_type().ok()?;
            if kind.is_dir() && depth > 0 {
                return find_rollout(&entry.path(), native_id, depth - 1);
            }
            let name = entry.file_name();
            let ids = name
                .to_str()?
                .strip_prefix("rollout-")?
                .strip_suffix(".jsonl")?
                .get(20..)?;
            let thread = ids.split_once('_').map_or(ids, |(thread, _)| thread);
            (kind.is_file() && thread == native_id).then(|| entry.path())
        })
        .max()
}

fn read_usage(path: &Path) -> Option<ContextUsage> {
    // Bound work per refresh even when tool output makes a rollout large.
    const MAX_TAIL: u64 = 1024 * 1024;
    let mut file = fs::File::open(path).ok()?;
    let end = file.metadata().ok()?.len();
    let start = end.saturating_sub(MAX_TAIL);
    file.seek(SeekFrom::Start(start)).ok()?;
    let mut tail = Vec::with_capacity((end - start) as usize);
    file.take(end - start).read_to_end(&mut tail).ok()?;

    tail.split(|&byte| byte == b'\n').rev().find_map(|line| {
        let line = std::str::from_utf8(line).ok()?;
        if !line.contains("\"token_count\"") {
            return None;
        }
        let record: serde_json::Value = serde_json::from_str(line).ok()?;
        if record["type"] != "event_msg" || record["payload"]["type"] != "token_count" {
            return None;
        }
        let info = &record["payload"]["info"];
        let tokens = info["last_token_usage"]["total_tokens"].as_u64()?;
        let capacity = info["model_context_window"].as_u64()?;
        (capacity > 0).then_some(ContextUsage { tokens, capacity })
    })
}
