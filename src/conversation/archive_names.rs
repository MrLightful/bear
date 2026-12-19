//! Huggler restores a removed worktree at its recorded path and keeps
//! project.root reserved in the meantime. Move the *reservation*, never the
//! checkout, out of the short-name pool. Keep this schema adapter isolated until
//! Huggler exposes relocation through its workspace API.
use super::launch_workspace;
use crate::git;
use anyhow::{Context, Result, ensure};
use rusqlite::{Connection, OpenFlags, TransactionBehavior, params};
use std::{
    fs,
    path::{Path, PathBuf},
};
use uuid::Uuid;

pub struct Relocation {
    pub old: PathBuf,
    pub new: PathBuf,
}

fn database(state: &Path) -> Result<Connection> {
    let db = Connection::open_with_flags(
        state.join(huggler::StorageLayout::default().database_path),
        OpenFlags::SQLITE_OPEN_READ_WRITE,
    )?;
    ensure!(
        matches!(
            db.query_row("PRAGMA user_version", [], |row| row.get::<_, i64>(0))?,
            51 | 52
        ),
        "Review archived worktree relocation for this Huggler schema"
    );
    db.execute_batch("PRAGMA foreign_keys=ON")?;
    Ok(db)
}

fn missing(path: &Path) -> bool {
    fs::symlink_metadata(path).is_err_and(|e| e.kind() == std::io::ErrorKind::NotFound)
}

// Only ordinary managed allocations. Delegations, attachments and independent
// projects may have other owners and must never be redirected by path alone.
const CANDIDATES: &str = "
    SELECT p.root, a.common_dir, r.merged_tip, c.path IS NOT NULL
    FROM allocated_workspace a JOIN project p ON p.id=a.project
    LEFT JOIN archive_request r ON r.path=p.root
    LEFT JOIN archived_checkout c ON c.path=p.root AND c.common_dir=a.common_dir
    WHERE (r.path IS NOT NULL OR c.path IS NOT NULL)
      AND (?1 IS NULL OR p.root=?1)
      AND a.launch_until IS NULL
      AND EXISTS (SELECT 1 FROM thread WHERE project=p.id)
      AND NOT EXISTS (SELECT 1 FROM thread WHERE project=p.id AND NOT settled)
      AND NOT EXISTS (SELECT 1 FROM run r JOIN thread t ON t.id=r.thread_id
          WHERE t.project=p.id AND (r.status IN ('queued','starting','running','waiting')
            OR EXISTS (SELECT 1 FROM native_child n WHERE n.run_id=r.id AND n.active)))
      AND NOT EXISTS (SELECT 1 FROM worktree WHERE path=p.root)
      AND NOT EXISTS (SELECT 1 FROM workspace_setup WHERE project=p.id AND state='running')
      AND NOT EXISTS (SELECT 1 FROM build_cache WHERE checkout=p.root)";

pub fn reclaim(state: &Path, only: Option<&Path>) -> Result<Vec<Relocation>> {
    let mut db = database(state)?;
    let rows = db
        .prepare(CANDIDATES)?
        .query_map([only.and_then(Path::to_str)], |row| {
            Ok((
                PathBuf::from(row.get::<_, String>(0)?),
                PathBuf::from(row.get::<_, String>(1)?),
                row.get::<_, Option<String>>(2)?,
                row.get::<_, bool>(3)?,
            ))
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    let mut moves = Vec::new();
    for (old, common, expected, archived) in rows {
        if !missing(&old)
            || !old.file_name().and_then(|n| n.to_str()).is_some_and(|n| {
                (4..=8).contains(&n.len()) && n.bytes().all(|c| c.is_ascii_lowercase())
            })
        {
            continue;
        }
        let result = (|| -> Result<Relocation> {
            if !archived {
                recover_missing(&mut db, &old, &common, expected.as_deref())?;
            }
            let new = old.with_file_name(format!("restored-{}", Uuid::new_v4().simple()));
            let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
            let from = old.to_str().unwrap();
            let to = new.to_str().unwrap();
            ensure!(
                missing(&old) && missing(&new) && tx.prepare(CANDIDATES)?.exists([from])?,
                "Checkout changed during archive"
            );
            ensure!(
                tx.execute(
                    "UPDATE archived_checkout SET path=?2 WHERE path=?1",
                    [from, to]
                )? == 1
            );
            tx.execute("DELETE FROM archive_request WHERE path=?1", [from])?;
            tx.execute(
                "UPDATE workspace_launch SET path=?2 WHERE path=?1",
                [from, to],
            )?;
            let threads = tx.prepare("SELECT t.id FROM thread t JOIN project p ON p.id=t.project WHERE p.root=? AND t.worktree_path IS NULL")?
                .query_map([from], |row| Ok(huggler::ThreadId(row.get(0)?)))?
                .collect::<rusqlite::Result<Vec<_>>>()?;
            ensure!(tx.execute("UPDATE project SET root=?2 WHERE root=?1", [from, to])? == 1);
            tx.commit()?;
            for id in threads {
                if launch_workspace::worktree_repositories(state, &id, &old)
                    .is_some_and(|repos| repos.is_empty())
                    && let Err(e) = launch_workspace::record_worktree(state, &id, &new)
                {
                    eprintln!("Could not update worktree history for {id}: {e}");
                }
            }
            Ok(Relocation {
                old: old.clone(),
                new,
            })
        })();
        match result {
            Ok(change) => moves.push(change),
            Err(error) => eprintln!("Cannot release {}: {error:#}", old.display()),
        }
    }
    Ok(moves)
}

// Older installs can have an archive request and a missing folder, but no
// saved checkout. Recover only from Git's exact, unlocked, prunable entry.
fn recover_missing(
    db: &mut Connection,
    path: &Path,
    common: &Path,
    expected: Option<&str>,
) -> Result<()> {
    let run = |args: &[&str]| -> Result<Vec<u8>> {
        let result = git::checkout_command(common)
            .arg("--git-dir=.")
            .args(args)
            .output()?;
        ensure!(
            result.status.success(),
            "Git could not verify archived worktree: {}",
            String::from_utf8_lossy(&result.stderr)
        );
        Ok(result.stdout)
    };
    let root = path.to_str().context("Invalid worktree path")?;
    let list = run(&["worktree", "list", "--porcelain", "-z"])?;
    let key = format!("worktree {root}");
    let mut record = std::str::from_utf8(&list)?
        .split("\0\0")
        .map(|entry| entry.split('\0'))
        .find(|fields| fields.clone().next() == Some(key.as_str()))
        .context("No Git registration")?;
    let tip = record
        .clone()
        .find_map(|field| field.strip_prefix("HEAD "))
        .context("Missing Git commit")?;
    ensure!(expected.is_none_or(|expected| expected == tip));
    let branch = record
        .clone()
        .find_map(|field| field.strip_prefix("branch refs/heads/"));
    ensure!(
        record.clone().any(|field| field.starts_with("prunable "))
            && !record.any(|field| field.starts_with("locked"))
    );
    let admin = fs::read_dir(common.join("worktrees"))?
        .flatten()
        .map(|entry| entry.path())
        .find(|admin| {
            fs::read_to_string(admin.join("gitdir"))
                .is_ok_and(|p| Path::new(p.trim_end()) == path.join(".git"))
        })
        .context("Cannot verify worktree index")?;
    for lock in [
        "index.lock",
        "HEAD.lock",
        "locked",
        "MERGE_HEAD",
        "CHERRY_PICK_HEAD",
        "BISECT_START",
        "REVERT_HEAD",
        "rebase-merge",
        "rebase-apply",
        "sequencer",
    ] {
        ensure!(missing(&admin.join(lock)), "Worktree is busy");
    }
    ensure!(
        admin.join("index").is_file()
            && git::checkout_command(&admin)
                .arg("--git-dir=.")
                .arg("--work-tree=.")
                .args(["diff-index", "--cached", "--quiet", tip, "--"])
                .status()?
                .success(),
        "Worktree index may contain edits"
    );
    let reference = format!("refs/huggler/archive/{}", Uuid::new_v4());
    run(&["update-ref", &reference, tip, ""])?;
    let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
    ensure!(missing(path) && tx.prepare(CANDIDATES)?.exists([root])?);
    tx.execute(
        "INSERT INTO archived_checkout(path,common_dir,commit_id,git_ref,branch) VALUES(?,?,?,?,?)",
        params![root, common.to_str(), tip, reference, branch],
    )?;
    tx.commit()?;
    ensure!(missing(path), "The worktree reappeared during recovery");
    run(&["worktree", "remove", "--", root])?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use huggler::{
        Action, Command, CommandId, Huggler, HugglerOptions, ThreadId, workspace::WorktreeBranch,
    };

    fn options(state: &Path) -> HugglerOptions {
        let mut options = HugglerOptions::new(state);
        options.storage.worktree_words = vec!["cedar".into()];
        options
    }

    fn dispatch(runtime: &Huggler, thread: &ThreadId, action: Action) -> Result<()> {
        runtime.dispatch(Command {
            id: CommandId(Uuid::new_v4().to_string()),
            thread_id: thread.clone(),
            action,
        })?;
        Ok(())
    }

    enum Scenario {
        Clean,
        Missing,
        Staged,
    }

    #[test]
    fn reuse_then_restore_even_after_restart() -> Result<()> {
        exercise(Scenario::Clean)
    }

    #[test]
    fn recover_missing_worktree_from_prunable_registration() -> Result<()> {
        exercise(Scenario::Missing)
    }

    #[test]
    fn missing_worktree_with_staged_changes_keeps_its_index() -> Result<()> {
        exercise(Scenario::Staged)
    }

    fn exercise(scenario: Scenario) -> Result<()> {
        let temp = tempfile::tempdir()?;
        let state = temp.path().canonicalize()?;
        tokio::runtime::Runtime::new()?.block_on(async {
            let runtime = Huggler::open(options(&state)).await?;
            let source = runtime.create_scratch(&state.join("source"))?;
            runtime.promote_scratch(&source.id)?;
            fs::write(source.root.join("tracked"), "base")?;
            assert!(
                git::checkout_command(&source.root)
                    .args(["add", "tracked"])
                    .status()?
                    .success()
            );
            assert!(
                git::checkout_command(&source.root)
                    .args([
                        "-c",
                        "user.email=test@example.org",
                        "-c",
                        "user.name=Test",
                        "-c",
                        "commit.gpgsign=false",
                        "commit",
                        "-qm",
                        "Initial"
                    ])
                    .status()?
                    .success()
            );
            let checkout = runtime.allocate_workspace_on_branch(
                &source.id,
                "HEAD",
                WorktreeBranch::Exact("feature"),
            )?;
            let thread = ThreadId(Uuid::new_v4().to_string());
            let second = ThreadId(Uuid::new_v4().to_string());
            for id in [&thread, &second] {
                runtime.launch(
                    CommandId(id.0.clone()),
                    id.clone(),
                    checkout.id.clone(),
                    "Archive test".into(),
                    None,
                )?;
                launch_workspace::record_worktree(&state, id, &checkout.root)?;
            }
            let archive = || Action::ArchiveConversation { merged_tip: None };
            dispatch(&runtime, &thread, archive())?;
            assert!(checkout.root.is_dir());
            assert!(reclaim(&state, None)?.is_empty());
            fs::write(checkout.root.join("unsaved"), "local work")?;
            dispatch(&runtime, &second, archive())?;
            assert!(reclaim(&state, None)?.is_empty());
            assert_eq!(
                fs::read_to_string(checkout.root.join("unsaved"))?,
                "local work"
            );
            // Even with the entire dictionary occupied by a protected checkout,
            // the desktop can still create a new branch and conversation.
            let (overflow, managed) = launch_workspace::prepare(
                &runtime,
                source.clone(),
                launch_workspace::WorkspaceMode::Worktree,
                None,
                "overflow",
                "Overflow",
                |_| {},
            )?;
            assert!(managed && overflow.root != checkout.root);
            assert_eq!(
                git::checkout_branch(&overflow.root).as_deref(),
                Some("overflow")
            );
            if matches!(scenario, Scenario::Staged) {
                assert!(
                    git::checkout_command(&checkout.root)
                        .args(["add", "unsaved"])
                        .status()?
                        .success()
                );
                let index = git::checkout_command(&checkout.root)
                    .args(["rev-parse", "--path-format=absolute", "--git-path", "index"])
                    .output()?;
                let index = PathBuf::from(std::str::from_utf8(&index.stdout)?.trim_end());
                let before = fs::read(&index)?;
                fs::remove_dir_all(&checkout.root)?;
                assert!(reclaim(&state, None)?.is_empty());
                assert_eq!(fs::read(index)?, before);
                assert_eq!(runtime.thread_checkout(&thread)?, checkout.root);
                runtime.close().await?;
                return Ok(());
            }
            if matches!(scenario, Scenario::Missing) {
                fs::remove_dir_all(&checkout.root)?;
            } else {
                dispatch(&runtime, &second, Action::SetSettled { settled: false })?;
                fs::remove_file(checkout.root.join("unsaved"))?;
                dispatch(&runtime, &second, archive())?;
            }
            assert!(!checkout.root.exists());
            let only = matches!(scenario, Scenario::Clean).then_some(checkout.root.as_path());
            assert_eq!(reclaim(&state, only)?.len(), 1);
            assert!(reclaim(&state, None)?.is_empty());
            let replacement = runtime.allocate_workspace(&source.id)?;
            assert_eq!(replacement.root, checkout.root);
            fs::write(replacement.root.join("tracked"), "another conversation")?;
            runtime.close().await?;
            let runtime = Huggler::open(options(&state)).await?;
            let restored = runtime.thread_checkout(&thread)?;
            assert_ne!(restored, replacement.root);
            assert_eq!(restored, runtime.thread_checkout(&second)?);
            assert!(!restored.exists());
            assert!(runtime.thread_checkout_is_archived(&thread)?);
            dispatch(&runtime, &thread, Action::SetSettled { settled: false })?;
            assert_eq!(git::checkout_branch(&restored).as_deref(), Some("feature"));
            assert_eq!(fs::read_to_string(restored.join("tracked"))?, "base");
            assert_eq!(
                fs::read_to_string(replacement.root.join("tracked"))?,
                "another conversation"
            );
            assert!(launch_workspace::worktree_repositories(&state, &thread, &restored).is_some());
            runtime.close().await?;
            Ok(())
        })
    }
}
