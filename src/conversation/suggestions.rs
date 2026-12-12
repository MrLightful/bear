use super::*;
use gpui_component::{
    Icon, StyledExt,
    input::{Enter, Escape, IndentInline, MoveDown, MoveUp},
    kbd::Kbd,
    tooltip::Tooltip,
};
use huggler::ProviderSkill;
use std::{collections::HashSet, path::Path};

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Composer {
    Starter,
    Main,
    SideChat,
    Editor(&'static str),
}

const LIMIT: usize = 6;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    Paths,
    Skills,
    PullRequests,
}

#[derive(Clone, PartialEq, Eq)]
struct Trigger {
    kind: Kind,
    start: usize,
    end: usize,
    query: String,
    side_chat_commands: bool,
}

impl Trigger {
    fn at(text: &str, cursor: usize, main_composer: bool) -> Option<Self> {
        let before = text.get(..cursor)?;
        let start = before
            .char_indices()
            .rev()
            .find(|(_, ch)| ch.is_whitespace())
            .map_or(0, |(ix, ch)| ix + ch.len_utf8());
        let mut end = cursor
            + text[cursor..]
                .find(char::is_whitespace)
                .unwrap_or(text.len() - cursor);
        let kind = match before.as_bytes().get(start) {
            Some(b'@') => Kind::Paths,
            Some(b'#') => {
                let token = &text[start + 1..end];
                end = start
                    + 1
                    + token
                        .bytes()
                        .take_while(|byte| byte.is_ascii_alphanumeric() || b"-_./#".contains(byte))
                        .count();
                if cursor > end || text[end..].starts_with(char::is_alphanumeric) {
                    return None;
                }
                end = start + 1 + text[start + 1..end].trim_end_matches('.').len();
                if cursor > end {
                    return None;
                }
                let query = &text[start + 1..end];
                if !query.bytes().all(|byte| byte.is_ascii_digit()) && !query.contains('/') {
                    return None;
                }
                Kind::PullRequests
            }
            Some(b'/') if !text[start + 1..end].contains(['/', '\\']) => Kind::Skills,
            _ => return None,
        };
        let side_chat_commands =
            main_composer && kind == Kind::Skills && text[..start].trim().is_empty();
        if main_composer && !side_chat_commands && side_chat::command_prompt(text).is_some() {
            return None;
        }
        let query = if kind == Kind::PullRequests {
            text[start + 1..end].to_lowercase()
        } else {
            before[start + 1..].to_lowercase()
        };
        Some(Self {
            kind,
            start,
            end,
            query,
            side_chat_commands,
        })
    }

    fn utf16_range(&self, text: &str) -> std::ops::Range<usize> {
        let end = self.end + usize::from(text[self.end..].starts_with(' '));
        text[..self.start].encode_utf16().count()..text[..end].encode_utf16().count()
    }
}

struct PathMatch {
    path: String,
    name: String,
    search_path: String,
    is_directory: bool,
}

impl PathMatch {
    fn new(path: &Path, is_directory: bool) -> Option<Self> {
        let name = path.file_name()?.to_str()?.to_owned();
        let path = path.to_str()?.to_owned();
        if path.chars().any(char::is_control) {
            return None;
        }
        Some(Self {
            name,
            search_path: path.to_lowercase(),
            path,
            is_directory,
        })
    }

    fn reference(&self) -> String {
        format!(
            "[@{}](bear-file:{})",
            escape_label(&self.name),
            encode_path(&self.path)
        )
    }
}

fn escape_label(text: &str) -> String {
    let mut label = String::new();
    for ch in text.chars() {
        if "\\[]*_&<`".contains(ch) {
            label.push('\\');
        }
        label.push(ch);
    }
    label
}

fn encode_path(path: &str) -> String {
    let mut destination = String::new();
    for byte in path.bytes() {
        if byte.is_ascii_alphanumeric() || b"-._~/".contains(&byte) {
            destination.push(char::from(byte));
        } else {
            use std::fmt::Write;
            let _ = write!(destination, "%{byte:02X}");
        }
    }
    destination
}

fn checkout_paths(
    root: &Path,
    starter: bool,
    base: Option<&str>,
) -> anyhow::Result<Vec<PathMatch>> {
    let root = if starter {
        git::checkout_root(root)?
    } else {
        root.to_path_buf()
    };
    let mut directories = HashSet::new();
    let paths = if let Some(base) = base {
        git::files_at(&root, base)?
    } else if root.join(".git").exists() {
        git::workspace_files(&root)?
            .into_iter()
            .filter(|path| fs::symlink_metadata(root.join(path)).is_ok_and(|m| m.is_file()))
            .collect()
    } else {
        let mut files = Vec::new();
        let mut pending = vec![PathBuf::new()];
        while let Some(dir) = pending.pop() {
            let entries = match fs::read_dir(root.join(&dir)) {
                Ok(entries) => entries,
                Err(error) if dir.as_os_str().is_empty() => return Err(error.into()),
                Err(_) => continue,
            };
            for entry in entries.flatten() {
                let path = dir.join(entry.file_name());
                let Ok(kind) = entry.file_type() else {
                    continue;
                };
                if entry.file_name() == ".git" {
                    continue;
                }
                if kind.is_file() {
                    files.push(path);
                } else if kind.is_dir() {
                    directories.insert(path.clone());
                    pending.push(path);
                }
            }
        }
        files
    };
    // Derive Git folders from the same paths that are visible to file search.
    for path in &paths {
        for parent in path
            .ancestors()
            .skip(1)
            .take_while(|p| !p.as_os_str().is_empty())
        {
            if !directories.insert(parent.to_path_buf()) {
                break;
            }
        }
    }
    let mut matches: Vec<_> = paths
        .iter()
        .filter_map(|path| PathMatch::new(path, false))
        .chain(
            directories
                .iter()
                .filter_map(|path| PathMatch::new(path, true)),
        )
        .collect();
    matches.sort_unstable_by(|a, b| a.path.cmp(&b.path));
    matches.dedup_by(|a, b| a.path == b.path);
    Ok(matches)
}

fn project_paths(repositories: &[PathBuf]) -> anyhow::Result<Vec<PathMatch>> {
    let mut matches = Vec::new();
    for (source, folder) in
        repositories
            .iter()
            .zip(super::launch_workspace::project_checkout_names(
                repositories,
            ))
    {
        let base = git::branches(source)?.default;
        let Some(base) = base else { continue };
        matches.extend(PathMatch::new(&folder, true));
        matches.extend(
            checkout_paths(source, true, Some(&base.reference))?
                .into_iter()
                .filter_map(|entry| PathMatch::new(&folder.join(entry.path), entry.is_directory)),
        );
    }
    matches.sort_unstable_by(|a, b| a.path.cmp(&b.path));
    Ok(matches)
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum ReferenceKind {
    File,
    Skill,
    PullRequest,
}

impl ReferenceKind {
    fn icon(self) -> IconName {
        match self {
            Self::File => IconName::File,
            Self::Skill => IconName::BookOpen,
            Self::PullRequest => IconName::GitHub,
        }
    }
}

const PILL_SCHEME: &str = "bear-pill:";

pub(super) struct ComposerReference {
    pub range: std::ops::Range<usize>,
    pub label: String,
    kind: ReferenceKind,
    provider_text: String,
}

fn reserved_references(text: &str) -> Vec<ComposerReference> {
    use percent_encoding::percent_decode_str;

    // The reserved destinations distinguish picker references from ordinary Markdown.
    // Match them in code and prose alike so selections render wherever the menu opens.
    let mut references = Vec::new();
    for (delimiter, _) in text.match_indices("](bear-") {
        let Some((destination, _)) = text[delimiter + 2..].split_once(')') else {
            continue;
        };
        let (marker, label, kind, provider_text) =
            if let Some(path) = destination.strip_prefix("bear-file:") {
                let Ok(decoded) = percent_decode_str(path).decode_utf8() else {
                    continue;
                };
                let Some(entry) = PathMatch::new(Path::new(decoded.as_ref()), false) else {
                    continue;
                };
                let label = escape_label(&entry.name);
                (
                    entry.reference(),
                    format!("@{}", entry.name),
                    ReferenceKind::File,
                    format!("[{label}]({path})"),
                )
            } else if let Some((name, path)) = destination
                .strip_prefix("bear-skill:")
                .and_then(|s| s.split_once(':'))
            {
                let (Ok(name), Ok(path)) = (
                    percent_decode_str(name).decode_utf8(),
                    percent_decode_str(path).decode_utf8(),
                ) else {
                    continue;
                };
                if !valid_skill_name(&name) || (!path.is_empty() && !valid_skill_path(&path)) {
                    continue;
                }
                let provider_text = if path.is_empty() {
                    format!("${name}")
                } else {
                    format!("[${name}]({path})")
                };
                (
                    skill_reference(&name, &path),
                    format!("/{name}"),
                    ReferenceKind::Skill,
                    provider_text,
                )
            } else if let Some(target) = destination.strip_prefix("bear-pr:") {
                let Some(pr) = pull_requests::Reference::parse(target) else {
                    continue;
                };
                (
                    pr.marker(),
                    pr.label(),
                    ReferenceKind::PullRequest,
                    pr.markdown(),
                )
            } else {
                continue;
            };
        let end = delimiter + destination.len() + 3;
        let Some(start) = end.checked_sub(marker.len()) else {
            continue;
        };
        if text.get(start..end) == Some(marker.as_str())
            && references
                .last()
                .is_none_or(|last: &ComposerReference| last.range.end <= start)
        {
            references.push(ComposerReference {
                range: start..end,
                label,
                kind,
                provider_text,
            });
        }
    }
    references
}

impl ComposerReference {
    pub(super) fn icon(&self) -> IconName {
        self.kind.icon()
    }

    pub(super) fn pill_markdown(&self) -> String {
        let kind = match self.kind {
            ReferenceKind::File => "file",
            ReferenceKind::Skill => "skill",
            ReferenceKind::PullRequest => unreachable!("PRs use their own links"),
        };
        format!(
            "[{}]({PILL_SCHEME}{kind}:{})",
            super::markdown_view::escape_markdown(&self.label),
            encode_path(&self.label),
        )
    }
}

fn pill_parts(url: &str) -> Option<(ReferenceKind, &str)> {
    let (kind, label) = url.strip_prefix(PILL_SCHEME)?.split_once(':')?;
    let kind = match kind {
        "file" => ReferenceKind::File,
        "skill" => ReferenceKind::Skill,
        _ => return None,
    };
    Some((kind, label))
}

pub(super) fn pill_icon(url: &str) -> Option<IconName> {
    pill_parts(url).map(|(kind, _)| kind.icon())
}

#[cfg(all(feature = "qualification", target_os = "macos"))]
pub(super) fn pill_label(url: &str) -> Option<std::borrow::Cow<'_, str>> {
    let (_, label) = pill_parts(url)?;
    percent_encoding::percent_decode_str(label)
        .decode_utf8()
        .ok()
}

pub(super) fn mention_references(text: &str) -> Vec<ComposerReference> {
    let mut references = reserved_references(text);
    references.retain(|reference| reference.kind != ReferenceKind::PullRequest);
    extend_native_mentions(text, &mut references);
    references
}

#[cfg(unix)]
pub(crate) fn contains_mention_links(text: &str) -> bool {
    text.contains("[@") || text.contains("[$") || text.contains("](bear-skill:")
}

pub(super) fn explicit_mention(raw: &str) -> Option<ComposerReference> {
    if !["[@", "[$", "[/"]
        .iter()
        .any(|prefix| raw.starts_with(prefix))
    {
        return None;
    }
    mention_references(raw)
        .into_iter()
        .find(|reference| reference.range == (0..raw.len()))
}

fn is_unescaped_link(text: &str, start: usize) -> bool {
    let prefix = &text.as_bytes()[..start];
    !prefix.ends_with(b"!")
        && prefix
            .iter()
            .rev()
            .take_while(|&&byte| byte == b'\\')
            .count()
            .is_multiple_of(2)
}

fn bare_skill_name(source: &str) -> &str {
    source
        .split(|ch: char| !ch.is_alphanumeric() && !matches!(ch, '-' | '_' | '.' | ':'))
        .next()
        .unwrap_or_default()
        .trim_end_matches(['.', ':'])
}

fn is_bare_skill_name(name: &str) -> bool {
    // Dollar amounts and conventional shell constants are common in prose.
    name.chars().any(char::is_lowercase)
        || name.contains(['-', '.', ':']) && name.chars().any(char::is_alphabetic)
}

fn extend_native_mentions(text: &str, references: &mut Vec<ComposerReference>) {
    // History contains the provider forms. Match the exact file label and
    // destination emitted by the picker, and the native Codex skill syntax.
    for (delimiter, _) in text.match_indices("](") {
        let Some((destination, _)) = text[delimiter + 2..].split_once(')') else {
            break;
        };
        let end = delimiter + destination.len() + 3;
        if Path::new(destination)
            .file_name()
            .is_some_and(|name| name.eq_ignore_ascii_case("SKILL.md"))
            && valid_skill_path(destination)
            && let Some(start) = text[..delimiter].rfind("[$")
            && is_unescaped_link(text, start)
            && let Some(name) = text
                .get(start + 2..delimiter)
                .filter(|name| valid_skill_name(name))
        {
            references.push(ComposerReference {
                range: start..end,
                label: format!("/{name}"),
                kind: ReferenceKind::Skill,
                provider_text: text[start..end].to_owned(),
            });
        } else if !destination.is_empty()
            && let Ok(path) = percent_encoding::percent_decode_str(destination).decode_utf8()
            && encode_path(&path) == destination
            && let Some(entry) = PathMatch::new(Path::new(path.as_ref()), false)
        {
            let label = escape_label(&entry.name);
            for prefix in ["[@", "["] {
                let Some(start) = delimiter.checked_sub(prefix.len() + label.len()) else {
                    continue;
                };
                if is_unescaped_link(text, start)
                    && text
                        .get(start..delimiter)
                        .is_some_and(|raw| raw.strip_prefix(prefix) == Some(&label))
                {
                    references.push(ComposerReference {
                        range: start..end,
                        label: format!("@{}", entry.name),
                        kind: ReferenceKind::File,
                        provider_text: text[start..end].to_owned(),
                    });
                    break;
                }
            }
        }
    }
    // Markdown's text nodes exclude code and link destinations.
    // Restrict bare names to skill slugs so prices and shell variables stay text.
    if text.contains('$')
        && let Ok(root) = markdown::to_mdast(text, &markdown::ParseOptions::gfm())
    {
        fn skills(node: &markdown::mdast::Node, text: &str, out: &mut Vec<ComposerReference>) {
            use markdown::mdast::Node;
            match node {
                Node::Text(node) => {
                    let Some(pos) = node.position.as_ref() else {
                        return;
                    };
                    let source = &text[pos.start.offset..pos.end.offset];
                    for (offset, _) in source.match_indices('$') {
                        let start = pos.start.offset + offset;
                        if text[..start].ends_with(|ch: char| {
                            ch.is_alphanumeric() || matches!(ch, '$' | '\\' | '_')
                        }) {
                            continue;
                        }
                        let name = bare_skill_name(&source[offset + 1..]);
                        if !is_bare_skill_name(name) {
                            continue;
                        }
                        let end = start + 1 + name.len();
                        if text[end..].starts_with('$') {
                            continue;
                        }
                        out.push(ComposerReference {
                            range: start..end,
                            label: format!("/{name}"),
                            kind: ReferenceKind::Skill,
                            provider_text: text[start..end].to_owned(),
                        });
                    }
                }
                Node::Link(_) | Node::LinkReference(_) => {}
                _ => {
                    if let Some(children) = node.children() {
                        for child in children {
                            skills(child, text, out);
                        }
                    }
                }
            }
        }
        skills(&root, text, references);
    }
    references.sort_by_key(|reference| {
        (
            reference.range.start,
            std::cmp::Reverse(reference.range.end),
        )
    });
    let mut end = 0;
    references.retain(|reference| {
        if reference.range.start < end {
            return false;
        }
        end = reference.range.end;
        true
    });
}

pub(super) fn composer_references(
    text: &str,
    history: bool,
    include_prs: bool,
) -> Vec<ComposerReference> {
    let mut references = reserved_references(text);
    if history {
        extend_native_mentions(text, &mut references);
    }
    if !include_prs {
        references.retain(|reference| reference.kind != ReferenceKind::PullRequest);
        return references;
    }
    for (range, label) in pull_requests::pasted_references(text) {
        if references
            .iter()
            .all(|existing| existing.range.end <= range.start || existing.range.start >= range.end)
        {
            references.push(ComposerReference {
                provider_text: text[range.clone()].to_owned(),
                range,
                label,
                kind: ReferenceKind::PullRequest,
            });
        }
    }
    references.sort_unstable_by_key(|reference| reference.range.start);
    references
}

pub(super) fn provider_text(text: &str) -> std::borrow::Cow<'_, str> {
    let references = reserved_references(text);
    if references.is_empty() {
        return text.into();
    }
    let mut result = String::new();
    let mut end = 0;
    for reference in references {
        result.push_str(&text[end..reference.range.start]);
        result.push_str(&reference.provider_text);
        end = reference.range.end;
    }
    result.push_str(&text[end..]);
    result.into()
}

fn skill_reference(name: &str, path: &str) -> String {
    format!(
        "[/{}](bear-skill:{}:{})",
        escape_label(name),
        encode_path(name),
        encode_path(path)
    )
}

fn valid_skill_name(name: &str) -> bool {
    !name.is_empty() && !name.chars().any(|ch| ch.is_control() || ch.is_whitespace())
}

fn valid_skill_path(path: &str) -> bool {
    Path::new(path).is_absolute() && !path.contains(')') && !path.chars().any(char::is_control)
}

#[derive(Clone)]
struct Choice {
    label: String,
    icon: IconName,
    detail: String,
    replacement: String,
}

enum Catalog {
    Paths(Vec<PathMatch>),
    Skills(Vec<ProviderSkill>),
    PullRequests(Vec<Choice>),
}

impl Catalog {
    fn matches(&self, query: &str) -> Vec<Choice> {
        match self {
            Self::Paths(paths) => {
                let mut matches: Vec<_> = paths
                    .iter()
                    .filter_map(|entry| {
                        let offset = entry.search_path.find(query)?;
                        let name = entry.search_path.rsplit('/').next().unwrap_or_default();
                        let rank = match_rank(name, query).unwrap_or(3);
                        Some(((rank, offset, entry.path.len(), &entry.path), entry))
                    })
                    .collect();
                if matches.len() > LIMIT {
                    matches.select_nth_unstable_by(LIMIT, |a, b| a.0.cmp(&b.0));
                    matches.truncate(LIMIT);
                }
                matches.sort_unstable_by(|a, b| a.0.cmp(&b.0));
                matches
                    .into_iter()
                    .map(|(_, entry)| Choice {
                        label: entry.name.clone(),
                        icon: if entry.is_directory {
                            IconName::Folder
                        } else {
                            IconName::File
                        },
                        detail: Path::new(&entry.path)
                            .parent()
                            .and_then(Path::to_str)
                            .unwrap_or_default()
                            .into(),
                        replacement: format!("{} ", entry.reference()),
                    })
                    .collect()
            }
            Self::PullRequests(choices) => choices.iter().take(LIMIT).cloned().collect(),
            Self::Skills(skills) => {
                let query = query.strip_prefix("skill:").unwrap_or(query);
                let mut matches = Vec::new();
                for same_name in skills.chunk_by(|a, b| a.name == b.name) {
                    for skill in same_name {
                        let rank = match_rank(&skill.name.to_lowercase(), query).or_else(|| {
                            skill.description.as_ref().and_then(|description| {
                                description.to_lowercase().contains(query).then_some(3)
                            })
                        });
                        if let Some(rank) = rank
                            && let Some(choice) = skill_choice(skill, same_name.len() > 1)
                        {
                            matches.push((rank, choice));
                        }
                    }
                }
                matches.sort_by_key(|(rank, _)| *rank);
                matches
                    .into_iter()
                    .take(LIMIT)
                    .map(|(_, choice)| choice)
                    .collect()
            }
        }
    }
}

fn skill_choice(skill: &ProviderSkill, ambiguous: bool) -> Option<Choice> {
    if !valid_skill_name(&skill.name) {
        return None;
    }
    let (detail, path) = if ambiguous {
        // Codex resolves same-name mentions by native path and stops at the first `)`.
        let path = skill.path.to_str().filter(|path| valid_skill_path(path))?;
        let detail = skill
            .scope
            .as_ref()
            .map_or_else(|| path.to_owned(), |scope| format!("{scope} · {path}"));
        (detail, path)
    } else {
        let detail = skill.description.as_ref().or(skill.scope.as_ref());
        let path = if bare_skill_name(&skill.name) == skill.name && is_bare_skill_name(&skill.name)
        {
            ""
        } else {
            skill
                .path
                .to_str()
                .filter(|path| valid_skill_path(path))
                .unwrap_or_default()
        };
        (detail.cloned().unwrap_or_default(), path)
    };
    let replacement = format!("{} ", skill_reference(&skill.name, path));
    Some(Choice {
        label: format!("/{}", skill.name),
        icon: IconName::BookOpen,
        detail,
        replacement,
    })
}

fn match_rank(name: &str, query: &str) -> Option<u8> {
    if name == query {
        Some(0)
    } else if name.starts_with(query) {
        Some(1)
    } else {
        name.contains(query).then_some(2)
    }
}

struct Menu {
    trigger: Trigger,
    selected: usize,
    catalog: Result<Catalog, &'static str>,
    choices: Vec<Choice>,
    _load: Option<Task<()>>,
}

impl Menu {
    fn load(
        &mut self,
        job: impl Future<Output = Option<Result<Catalog, &'static str>>> + 'static,
        cx: &mut Context<Desktop>,
    ) {
        // Closing or replacing this menu cancels delivery to it.
        self._load = Some(cx.spawn(async move |view, cx| {
            let Some(result) = job.await else { return };
            let _ = view.update(cx, |view, cx| {
                if let Some(menu) = &mut view.suggestions.menu {
                    menu.catalog = result;
                    menu.filter();
                    cx.notify();
                }
            });
        }));
    }

    fn filter(&mut self) {
        let query = &self.trigger.query;
        self.choices.clear();
        if self.trigger.side_chat_commands {
            self.choices.extend(
                side_chat::COMMANDS
                    .into_iter()
                    .filter(|command| command[1..].starts_with(query))
                    .map(|command| Choice {
                        label: command.into(),
                        icon: IconName::PanelRightOpen,
                        detail: "Start a new side chat".into(),
                        replacement: format!("{command} "),
                    }),
            );
        }
        if let Ok(catalog) = &self.catalog {
            self.choices.extend(catalog.matches(query));
            self.choices.truncate(LIMIT);
        }
        self.selected = self.selected.min(self.choices.len().saturating_sub(1));
    }
}

#[derive(Default)]
pub(super) struct Suggestions {
    menu: Option<Menu>,
    owner: Option<EntityId>,
    dismissed: Option<Trigger>,
}

impl Desktop {
    pub(super) fn insert_file_reference(
        &mut self,
        path: &Path,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(reference) = PathMatch::new(path, false) else {
            self.report_error("Could not attach this path to the message.".into(), cx);
            return;
        };
        self.prompt.update(cx, |input, cx| {
            let value = input.value();
            let end = value.encode_utf16().count();
            let separator = if value.ends_with(char::is_whitespace) || value.is_empty() {
                ""
            } else {
                " "
            };
            let reference = format!("{separator}{} ", reference.reference());
            input.replace_text_in_range(Some(end..end), &reference, window, cx);
        });
    }

    pub(super) fn observe_composer(
        input: &Entity<InputState>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        cx.observe_in(input, window, |view, input, window, cx| {
            view.snap_inline_cursor(&input, window, cx);
            view.update_suggestions(&input, window, cx);
        })
        .detach();
        cx.subscribe_in(
            input,
            window,
            |view, input, event, window, cx| match event {
                InputEvent::Change => cx.notify(),
                InputEvent::Focus | InputEvent::Blur => view.update_suggestions(input, window, cx),
                _ => {}
            },
        )
        .detach();
    }

    pub(super) fn composer_is_active(&self, input: &Entity<InputState>) -> bool {
        if self.backlog.open {
            return self.backlog_draft_for(input).is_some();
        }
        self.local_workspace_visible()
            && if let Some(thread) = &self.current {
                let workspace = &self.workspaces[&thread.id];
                (input == &self.prompt && workspace.documents.active().is_none())
                    || workspace.queue.edits_input(input.entity_id())
                    || workspace
                        .side_chats
                        .active()
                        .is_some_and(|side| &side.draft == input)
            } else {
                !self.launch_setup && self.launching.is_none() && input == &self.starter
            }
    }

    fn trigger(
        &self,
        input: &Entity<InputState>,
        window: &mut Window,
        cx: &mut App,
    ) -> Option<Trigger> {
        let main_composer = input == &self.prompt;
        let starter = self.starter.entity_id();
        input.update(cx, |input, cx| {
            if !input.focus_handle(cx).is_focused(window)
                || input.marked_text_range(window, cx).is_some()
                || input
                    .selected_text_range(false, window, cx)
                    .is_some_and(|s| !s.range.is_empty())
            {
                return None;
            }
            Trigger::at(&input.value(), input.cursor(), main_composer).filter(|trigger| {
                trigger.kind != Kind::PullRequests || main_composer || cx.entity_id() == starter
            })
        })
    }

    fn update_suggestions(
        &mut self,
        input: &Entity<InputState>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.composer_is_active(input) {
            return;
        }
        let owner = input.entity_id();
        if self.suggestions.owner != Some(owner) {
            if !input.focus_handle(cx).is_focused(window) {
                return;
            }
            self.suggestions = Suggestions {
                owner: Some(owner),
                ..Default::default()
            };
        }
        let Some(trigger) = self.trigger(input, window, cx) else {
            self.suggestions.dismissed = None;
            if self.suggestions.menu.take().is_some() {
                cx.notify();
            }
            return;
        };
        if self.suggestions.dismissed.as_ref() == Some(&trigger) {
            return;
        }
        self.suggestions.dismissed = None;
        if let Some(menu) = &mut self.suggestions.menu
            && menu.trigger.kind == trigger.kind
            && menu.trigger.start == trigger.start
            && (trigger.kind != Kind::PullRequests || menu.trigger.query == trigger.query)
        {
            if menu.trigger != trigger {
                menu.trigger = trigger;
                menu.selected = 0;
                menu.filter();
                cx.notify();
            }
            return;
        }
        let draft = self.backlog_draft_for(input);
        let (instance, checkout) = draft.map_or_else(
            || self.model_source(cx),
            |draft| (draft.instance.clone(), draft.checkout.clone()),
        );
        let mut menu = Menu {
            selected: 0,
            choices: Vec::new(),
            catalog: Err(match trigger.kind {
                Kind::Paths => "Searching paths…",
                Kind::Skills => "Loading skills…",
                Kind::PullRequests => "Loading pull requests…",
            }),
            _load: None,
            trigger,
        };
        menu.filter();
        if menu.trigger.kind == Kind::PullRequests {
            let roots = if let Some(thread) = &self.current {
                self.workspaces[&thread.id]
                    .changes
                    .read(cx)
                    .repo_checkouts()
                    .collect()
            } else {
                self.launch_project(cx)
                    .map(|project| project.checkouts().cloned().collect())
                    .unwrap_or_else(|| vec![checkout.clone()])
            };
            let context = self.picker_pr_checkout(checkout);
            let query = menu.trigger.query.clone();
            let job = self.executor.spawn(async move {
                if !query.is_empty() {
                    tokio::time::sleep(std::time::Duration::from_millis(180)).await;
                }
                pull_requests::choices(context, roots, &query)
                    .await
                    .map(|choices| {
                        Catalog::PullRequests(
                            choices
                                .into_iter()
                                .map(|(pr, title)| Choice {
                                    label: format!("{} {}", pr.label(), title),
                                    icon: IconName::GitHub,
                                    detail: pr.repository.clone(),
                                    replacement: pr.marker(),
                                })
                                .collect(),
                        )
                    })
            });
            let job = pull_requests::AbortOnDrop(job);
            menu.load(async move { job.result().await.ok() }, cx);
        } else if menu.trigger.kind == Kind::Paths
            && checkout.as_os_str().is_empty()
            && draft.is_none_or(|draft| draft.repositories.is_empty())
        {
            menu.catalog = Err("Choose a checkout to search paths");
        } else {
            let kind = menu.trigger.kind;
            let starter = input == &self.starter || draft.is_some();
            let repositories = draft.map_or_else(
                || {
                    self.launch_project(cx)
                        .filter(|project| starter && !project.repositories.is_empty())
                        .map(|project| project.checkouts().cloned().collect::<Vec<_>>())
                        .unwrap_or_default()
                },
                |draft| draft.repositories.clone(),
            );
            let mode = draft.map_or_else(
                || self.launch_workspace.requested_mode(),
                |draft| draft.workspace_mode,
            );
            let worktree = starter && mode == WorkspaceMode::Worktree;
            let selected = if let Some(draft) = draft {
                draft.selected_branch.as_ref()
            } else {
                self.launch_workspace
                    .selected_branch(mode)
                    .filter(|_| starter)
            }
            .map(|branch| branch.reference.clone());
            let state_dir = self.selection_file.parent().unwrap().to_owned();
            let runtime = self.runtime.clone();
            let job = cx.background_spawn(async move {
                match kind {
                    Kind::Paths if !repositories.is_empty() => project_paths(&repositories)
                        .map(Catalog::Paths)
                        .map_err(|_| "Could not read project paths"),
                    Kind::Paths => {
                        let base = if worktree && selected.is_none() {
                            git::branches(&checkout)
                                .map_err(|_| "Could not read workspace paths")?
                                .default
                                .map(|branch| branch.reference)
                        } else {
                            selected
                        };
                        checkout_paths(&checkout, starter, base.as_deref())
                            .map(Catalog::Paths)
                            .map_err(|_| "Could not read workspace paths")
                    }
                    Kind::PullRequests => unreachable!("PR suggestions use the GitHub client"),
                    Kind::Skills => {
                        let cwd = if checkout.as_os_str().is_empty() {
                            state_dir
                        } else if starter {
                            git::checkout_root(&checkout)
                                .map_err(|_| "Could not locate checkout")?
                        } else {
                            checkout
                        };
                        runtime
                            .list_provider_skills(instance.as_str(), cwd)
                            .await
                            .map_err(|_| "Could not load provider skills")?
                            .map(Catalog::Skills)
                            .ok_or("Skill discovery is unavailable for this provider")
                    }
                }
            });
            menu.load(async move { Some(job.await) }, cx);
        }
        self.suggestions.menu = Some(menu);
        cx.notify();
    }

    fn move_suggestion(&mut self, backwards: bool, cx: &mut Context<Self>) {
        let Some(menu) = &mut self.suggestions.menu else {
            return;
        };
        let count = menu.choices.len();
        if count != 0 {
            let step = if backwards { count - 1 } else { 1 };
            menu.selected = (menu.selected + step) % count;
            cx.stop_propagation();
            cx.notify();
        }
    }

    fn accept_suggestion(
        &mut self,
        input: &Entity<InputState>,
        choice: Option<(Trigger, String)>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(menu) = &self.suggestions.menu else {
            return false;
        };
        let replacement = match choice {
            Some((trigger, replacement)) if trigger == menu.trigger => replacement,
            Some(_) => return false,
            None => {
                let Some(choice) = menu.choices.get(menu.selected) else {
                    return false;
                };
                choice.replacement.clone()
            }
        };
        if self.suggestions.owner != Some(input.entity_id())
            || !self.composer_is_active(input)
            || self.trigger(input, window, cx).as_ref() != Some(&menu.trigger)
        {
            return false;
        }
        let menu = self.suggestions.menu.take().unwrap();
        input.update(cx, |input, cx| {
            let text = input.value();
            let range = menu.trigger.utf16_range(&text);
            let replacement = if menu.trigger.kind == Kind::PullRequests
                && (menu.trigger.end == text.len() || text[menu.trigger.end..].starts_with(' '))
            {
                format!("{replacement} ")
            } else {
                replacement
            };
            input.replace_text_in_range(Some(range), &replacement, window, cx);
        });
        cx.stop_propagation();
        cx.notify();
        true
    }

    fn submit_composer(
        &mut self,
        composer: Composer,
        input: &Entity<InputState>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match composer {
            Composer::Starter => {
                let text = input.read(cx).value();
                if !text.trim().is_empty() || !self.starter_attachments.is_empty(&text) {
                    self.launch(window, cx);
                }
            }
            Composer::Main => {
                let result = self.send(window, cx);
                self.report(result, cx);
            }
            Composer::SideChat => self.submit_side_chat(window, cx),
            Composer::Editor(_) => {}
        }
    }

    pub(super) fn message_input(
        &self,
        composer: Composer,
        input: &Entity<InputState>,
        window: &Window,
        cx: &Context<Self>,
    ) -> Div {
        let _name = match composer {
            Composer::Starter => "First message",
            Composer::Main => "Message",
            Composer::SideChat => "Side chat message",
            Composer::Editor(name) => name,
        };
        let editor = matches!(composer, Composer::Editor(_));
        let shortcut = self.settings.read(cx).preferences().send_shortcut;
        let mut key_context = KeyContext::parse(COMPOSER_CONTEXT).expect("composer key context");
        if !editor && shortcut == SendShortcut::CommandEnter {
            key_context.add("command_to_send");
        }
        let field = div()
            .key_context(key_context)
            .relative()
            .capture_action({
                let input = input.clone();
                cx.listener(move |view, action: &Enter, window, cx| {
                    if action.secondary || !input.focus_handle(cx).is_focused(window) {
                        return;
                    }
                    let side_chat_command = composer == Composer::Main
                        && side_chat::command_prompt(&input.read(cx).value()).is_some();
                    if !side_chat_command && view.accept_suggestion(&input, None, window, cx) {
                        return;
                    }
                    if !editor
                        && shortcut == SendShortcut::Enter
                        && input.update(cx, |input, cx| {
                            input.marked_text_range(window, cx).is_none()
                        })
                    {
                        cx.stop_propagation();
                        view.submit_composer(composer, &input, window, cx);
                    }
                })
            })
            .capture_action({
                let input = input.clone();
                cx.listener(move |view, _: &crate::SendMessage, window, cx| {
                    if !editor
                        && input.focus_handle(cx).is_focused(window)
                        && input.update(cx, |input, cx| {
                            input.marked_text_range(window, cx).is_none()
                        })
                    {
                        cx.stop_propagation();
                        view.submit_composer(composer, &input, window, cx);
                    }
                })
            });
        let mut field = field
            .capture_action({
                let input = input.clone();
                cx.listener(move |view, _: &gpui_component::input::Paste, window, cx| {
                    if !input.focus_handle(cx).is_focused(window) {
                        return;
                    }
                    let handled = if matches!(composer, Composer::Starter | Composer::Main) {
                        view.paste_attachments(&input, window, cx)
                    } else {
                        cx.read_from_clipboard()
                            .and_then(|clipboard| clipboard.text())
                            .is_some_and(|text| {
                                view.replace_partial_pill_selection(&input, Some(&text), window, cx)
                            })
                    };
                    if handled {
                        cx.stop_propagation();
                    }
                })
            })
            .capture_action({
                let input = input.clone();
                cx.listener(
                    move |view, _: &gpui_component::input::Backspace, window, cx| {
                        if view.edit_inline_pill(
                            &input,
                            attachments::Direction::Backward,
                            true,
                            window,
                            cx,
                        ) {
                            cx.stop_propagation();
                        }
                    },
                )
            })
            .capture_action({
                let input = input.clone();
                cx.listener(move |view, _: &gpui_component::input::Delete, window, cx| {
                    if view.edit_inline_pill(
                        &input,
                        attachments::Direction::Forward,
                        true,
                        window,
                        cx,
                    ) {
                        cx.stop_propagation();
                    }
                })
            })
            .capture_action({
                let input = input.clone();
                cx.listener(
                    move |view, _: &gpui_component::input::MoveRight, window, cx| {
                        if view.edit_inline_pill(
                            &input,
                            attachments::Direction::Forward,
                            false,
                            window,
                            cx,
                        ) {
                            cx.stop_propagation();
                        }
                    },
                )
            })
            .capture_action({
                let input = input.clone();
                cx.listener(
                    move |view, _: &gpui_component::input::MoveLeft, window, cx| {
                        if view.edit_inline_pill(
                            &input,
                            attachments::Direction::Backward,
                            false,
                            window,
                            cx,
                        ) {
                            cx.stop_propagation();
                        }
                    },
                )
            })
            .capture_action({
                let input = input.clone();
                cx.listener(move |view, _: &gpui_component::input::Cut, window, cx| {
                    if view.replace_partial_pill_selection(&input, None, window, cx) {
                        cx.stop_propagation();
                    }
                })
            })
            .capture_key_down({
                let input = input.clone();
                cx.listener(move |view, event: &KeyDownEvent, window, cx| {
                    let key = &event.keystroke;
                    if !key.modifiers.platform
                        && !key.modifiers.control
                        && let Some(text) = key
                            .key_char
                            .as_deref()
                            .filter(|text| !text.is_empty() && !text.chars().any(char::is_control))
                        && view.replace_partial_pill_selection(&input, Some(text), window, cx)
                    {
                        cx.stop_propagation();
                    }
                })
            })
            .child(control!(
                _name,
                Input::new(input)
                    .appearance(editor)
                    .inline_elements(self.composer_pills(input, window, cx))
            ));
        if !editor && input.read(cx).text().len() == 0 && !input.focus_handle(cx).is_focused(window)
        {
            let shortcut = window
                .highest_precedence_binding_for_action(&crate::FocusMessage)
                .and_then(|binding| {
                    binding
                        .keystrokes()
                        .first()
                        .map(|key| Kbd::format(key.as_keystroke()))
                });
            field = field.when_some(shortcut, |field, shortcut| {
                let text = SharedString::from(format!("{shortcut} to focus"));
                field.child(
                    control!(text.clone(), hint(text, cx).text_xs())
                        .absolute()
                        .top_1()
                        .right_2(),
                )
            });
        }
        let Some(menu) = self.suggestions.menu.as_ref().filter(|_| {
            self.suggestions.owner == Some(input.entity_id())
                && input.focus_handle(cx).is_focused(window)
        }) else {
            return field;
        };
        let mut popup = v_flex()
            .id("message-suggestions")
            .w(px(328.))
            .p_1()
            .popover_style(cx)
            .occlude();
        if menu.choices.is_empty() {
            let status = menu
                .catalog
                .as_ref()
                .err()
                .copied()
                .unwrap_or(match menu.trigger.kind {
                    Kind::Paths => "No matching paths",
                    Kind::Skills => "No matching skills",
                    Kind::PullRequests => "No matching pull requests",
                });
            popup = popup.child(control!(status, hint(status, cx).px_2().py_1()));
        } else {
            for (index, choice) in menu.choices.iter().enumerate() {
                let input = input.clone();
                let selection = (menu.trigger.clone(), choice.replacement.clone());
                let detail = choice.detail.clone();
                popup = popup.child(control!(
                    format!("suggestion/{}", choice.label),
                    h_flex()
                        .id(index)
                        .h_7()
                        .min_w_0()
                        .gap_2()
                        .px_2()
                        .rounded_md()
                        .text_size(crate::ui::control_text_size())
                        .cursor_pointer()
                        .when(index == menu.selected, |row| row.bg(cx.theme().list_active))
                        .on_mouse_move(cx.listener(move |view, _, _, cx| {
                            if let Some(menu) = &mut view.suggestions.menu
                                && menu.selected != index
                            {
                                menu.selected = index;
                                cx.notify();
                            }
                        }))
                        .on_mouse_down(MouseButton::Left, |_, window, _| window.prevent_default())
                        .on_click(cx.listener(move |view, _, window, cx| {
                            view.accept_suggestion(&input, Some(selection.clone()), window, cx);
                        }))
                        .when(!detail.is_empty(), |row| {
                            row.tooltip(move |window, cx| {
                                Tooltip::new(detail.clone()).build(window, cx)
                            })
                        })
                        .child(Icon::new(choice.icon.clone()).small().flex_shrink_0())
                        .child(
                            div()
                                .max_w(relative(0.65))
                                .truncate()
                                .child(choice.label.clone())
                        )
                        .child(
                            div()
                                .text_color(cx.theme().popover_foreground.opacity(0.72))
                                .flex_1()
                                .min_w_0()
                                .truncate()
                                .child(choice.detail.clone())
                        )
                ));
            }
        }
        if menu.trigger.kind == Kind::PullRequests
            && !menu.trigger.query.is_empty()
            && matches!(&menu.catalog, Ok(Catalog::PullRequests(choices)) if choices.len() > LIMIT)
        {
            popup = popup.child(
                hint("Type #owner/repo#number to choose a repository", cx)
                    .px_2()
                    .py_1(),
            );
        }
        field = field
            .capture_action(cx.listener(|view, _: &MoveUp, _, cx| view.move_suggestion(true, cx)))
            .capture_action(
                cx.listener(|view, _: &MoveDown, _, cx| view.move_suggestion(false, cx)),
            )
            .capture_action({
                let input = input.clone();
                cx.listener(move |view, _: &IndentInline, window, cx| {
                    view.accept_suggestion(&input, None, window, cx);
                })
            })
            .capture_action(cx.listener(|view, _: &Escape, _, cx| {
                if let Some(menu) = view.suggestions.menu.take() {
                    view.suggestions.dismissed = Some(menu.trigger);
                    cx.stop_propagation();
                    cx.notify();
                }
            }))
            .child(
                div().absolute().left_0().top_0().child(
                    deferred(
                        anchored()
                            .anchor(Corner::BottomLeft)
                            .offset(point(px(0.), px(-6.)))
                            .child(popup),
                    )
                    .with_priority(1),
                ),
            );
        field
    }
}

#[cfg(test)]
mod tests {
    use super::{Menu, Trigger};

    fn skill_fixture_path() -> &'static str {
        if cfg!(windows) {
            r"C:\some user directory\SKILL.md"
        } else {
            "/some user directory/SKILL.md"
        }
    }

    #[test]
    fn mentions_round_trip_through_provider_syntax() {
        use super::{
            PathMatch, composer_references, mention_references, provider_text, skill_reference,
        };
        use std::path::Path;

        let path = PathMatch::new(Path::new("docs/Sétup (local) [v2].md"), false).unwrap();
        let draft = format!(
            "🛠 Use {} with {}, then {}.",
            skill_reference("lint.guide", ""),
            path.reference(),
            skill_reference("shared-skill", skill_fixture_path()),
        );
        let labels = ["/lint.guide", "@Sétup (local) [v2].md", "/shared-skill"];
        for (references, text) in [
            (composer_references(&draft, false, true), draft.as_str()),
            (
                mention_references(&provider_text(&draft)),
                provider_text(&draft).as_ref(),
            ),
        ] {
            assert_eq!(
                references
                    .iter()
                    .map(|reference| reference.label.as_str())
                    .collect::<Vec<_>>(),
                labels
            );
            assert!(
                references
                    .iter()
                    .all(|reference| text.is_char_boundary(reference.range.start)
                        && text.is_char_boundary(reference.range.end))
            );
        }
        assert_eq!(
            provider_text(&draft),
            format!(
                r"🛠 Use $lint.guide with [Sétup (local) \[v2\].md](docs/S%C3%A9tup%20%28local%29%20%5Bv2%5D.md), then [$shared-skill]({}).",
                skill_fixture_path()
            )
        );
    }

    #[test]
    fn composer_keeps_ordinary_markdown_and_mentions_use_complete_names() {
        use super::{composer_references, mention_references};

        assert!(composer_references("[README.md](README.md) and `$guide`", false, true).is_empty());
        let text = "Use $lint.guide. Budget $40, keep $HOME and `$local`, and see [$link](https://example.com).";
        let references = mention_references(text);
        assert_eq!(references.len(), 1);
        assert_eq!(references[0].label, "/lint.guide");
        assert_eq!(&text[references[0].range.clone()], "$lint.guide");
    }

    #[test]
    fn skill_names_round_trip_with_case_and_native_paths() {
        use super::{mention_references, provider_text, skill_choice};
        use huggler::ProviderSkill;

        for name in ["Build-Guide", "3d-tools", "PDF", "review+format"] {
            let skill = ProviderSkill {
                name: name.into(),
                path: skill_fixture_path().into(),
                description: None,
                scope: None,
            };
            let choice = skill_choice(&skill, false).unwrap();
            let native = provider_text(&choice.replacement);
            let mentions = mention_references(&native);
            assert_eq!(mentions.len(), 1, "{native}");
            assert_eq!(mentions[0].label, format!("/{name}"));
        }
    }

    #[test]
    fn escaped_links_and_images_stay_literal_in_history() {
        let source = r"Example \[README.md](README.md) and ![preview.png](preview.png)";
        assert!(super::mention_references(source).is_empty());
    }

    #[test]
    fn side_chat_suggestions_match_the_leading_command_without_provider_skills() {
        let choices = |text: &str, main_composer| {
            let mut menu = Menu {
                trigger: Trigger::at(text, text.len(), main_composer).unwrap(),
                selected: 0,
                catalog: Err("Skill discovery is unavailable for this provider"),
                choices: Vec::new(),
                _load: None,
            };
            menu.filter();
            menu.choices
                .into_iter()
                .map(|choice| choice.replacement)
                .collect::<Vec<_>>()
        };

        assert_eq!(choices("/", true), ["/btw ", "/side "]);
        assert_eq!(choices("  /bt", true), ["/btw "]);
        assert_eq!(choices("/btw", true), ["/btw "]);
        assert_eq!(choices("/si", true), ["/side "]);
        assert_eq!(choices("/side", true), ["/side "]);
        assert!(choices("/sideways", true).is_empty());
        assert!(choices("Use /side", true).is_empty());
        assert!(choices("/side", false).is_empty());
        assert!(Trigger::at("/side @path", "/side @path".len(), true).is_none());
    }
}
