#!/usr/bin/env python3
"""Drive a complete local coding cycle in the native macOS qualification window."""
import json
import os
from pathlib import Path
import shlex
import sqlite3
import subprocess
import sys
import tempfile

from desktop_check import ROOT, isolated_env, launch_thread, run_window, send_message


def check_shortcuts(binary):
    with tempfile.TemporaryDirectory(prefix="bear keyboard shortcuts ") as tmp:
        root = Path(tmp)
        checkout = root / "checkout"
        subprocess.run(["git", "init", "-q", "-b", "main", checkout], check=True)
        (checkout / "notes.txt").write_text("Shortcut fixture\n")
        env = isolated_env(root)
        env["HUGGLER_CODEX"] = str(ROOT / "tests/fixtures/desktop-coding-peer.py")
        run_window(binary, root / "state", [
            *launch_thread(checkout, "Keyboard shortcuts", current=True),
            {"resize": [1120, 740]}, {"see": "thread/Keyboard shortcuts"}, {"see": "Changes tab"},
            {"key": "cmd-b"}, {"absent": "thread/Keyboard shortcuts"},
            {"key": "cmd-b"}, {"see": "thread/Keyboard shortcuts"},
            {"key": "cmd-alt-b"}, {"absent": "Changes tab"},
            {"key": "cmd-alt-b"}, {"see": "Changes tab"},
            {"click": "All files tab"}, {"click": "Workspace file/notes.txt"},
            {"see": "Document text/Shortcut fixture\n"},
            {"key": "ctrl-tab"}, {"see": "Message"},
            {"key": "ctrl-shift-tab"}, {"see": "Document text/Shortcut fixture\n"},
            {"click": "Document mode/Raw"}, {"click": "Raw editor"}, {"type": "Updated"},
            {"key": "cmd-w"}, {"see": "Discard document edits"},
            {"key": "ctrl-tab"}, {"key": "cmd-alt-b"},
            {"see": "Discard document edits"}, {"see": "All files tab"},
            {"click": "Keep editing"}, {"see": "Raw editor"},
            {"resize": [640, 440]}, {"key": "cmd-shift-j"},
            {"see": "Message"}, {"absent": "All files tab"},
            {"key": "cmd-alt-b"}, {"see": "All files tab"},
            {"key": "ctrl-tab"}, {"see": "Raw editor"}, {"absent": "All files tab"},
            {"key": "cmd-w"}, {"click": "Discard document edits"}, {"see": "Message"},
            *send_message("Wait for my next instruction."),
            {"see": "writing/Waiting for your instruction."},
            {"click": "Message"}, {"type": "Review @notes"},
            {"see": "suggestion/notes.txt"}, {"key": "enter"}, {"see": "Remove @notes.txt"},
            {"key": "enter"}, {"see": "Queued"}, {"see": "Mention/@notes.txt"},
            {"click": "Edit queued/Review [notes.txt](notes.txt) "},
            {"see": "Remove @notes.txt"}, {"key": "cmd-right"}, {"type": "@notes"},
            {"see": "suggestion/notes.txt"}, {"key": "enter"}, {"see": "Remove @notes.txt"},
            {"click": "Save queued message"}, {"see": "Mention/@notes.txt"},
            {"key": "cmd-shift-k"}, {"see": "Queue paused"},
        ], env)
    print("Native shortcuts toggle sidebars, cycle tabs, jump to Chat, and stop the current thread")


def check_workspace_preview_reload(binary):
    with tempfile.TemporaryDirectory(prefix="bear workspace preview ") as tmp:
        root = Path(tmp)
        checkout = root / "checkout"
        subprocess.run(["git", "init", "-q", checkout], check=True)
        fixtures = ROOT / "tests/fixtures/attachments"
        for name in ("report.pdf", "diagram.png"):
            (checkout / name).write_bytes((fixtures / name).read_bytes())
        (checkout / "notes.txt").write_text("Original text")
        run_window(binary, root / "state", [
            *launch_thread(checkout, "Preview workspace", current=True),
            {"resize": [1440, 820]}, {"click": "All files tab"},
            {"click": "Workspace file/notes.txt"}, {"click": "Keep open File tab/notes.txt"},
            {"click": "Document mode/Raw"}, {"click": "Raw editor"}, {"key": "cmd-a"},
            {"type": "Unsaved editor draft"},
            {"click": "Workspace file/report.pdf"}, {"see": "PDF page/1"},
            {"click": "Keep open File tab/report.pdf"},
            {"click": "Workspace file/diagram.png"}, {"see": "Rendered image"},
            {"click": "Chat tab"}, {"click": "Message"}, {"type": "Unsent conversation draft"},
            *launch_thread(checkout, "Other workspace", current=True),
            {"click": "thread/Preview workspace"}, {"click": "Message"},
            {"key": "cmd-a"}, {"key": "cmd-c"}, {"clipboard_text": "Unsent conversation draft"},
            {"click": "File tab/report.pdf"}, {"see": "PDF page/1"},
            {"click": "File tab/diagram.png"}, {"see": "Rendered image"},
            {"click": "File tab/notes.txt"}, {"see": "Raw editor"},
            {"click": "Copy document"},
            {"clipboard_text": "Unsaved editor draft"},
            {"key": "cmd-w"}, {"click": "Discard document edits"},
        ], isolated_env(root))


def check(binary):
    with tempfile.TemporaryDirectory(prefix="huggler desktop coding ") as tmp:
        root = Path(tmp)
        checkout = root / "checkout"
        state = root / "state"
        name = "answer [v1].txt"
        committed_name = "branch-only.md"
        committed_markdown = "# Committed on topic\n\nKeep **source** intact.\n"
        subprocess.run(["git", "init", "-q", "-b", "main", checkout], check=True)

        def git(*args):
            return subprocess.check_output(["git", "-C", checkout, *args], text=True).strip()

        git("config", "user.name", "Fixture")
        git("config", "user.email", "fixture@example.test")
        git("config", "commit.gpgsign", "false")
        git("config", "core.hooksPath", os.devnull)
        (checkout / "base-only.txt").touch()
        (checkout / "base-only-link.txt").symlink_to("base-only.txt")
        git("add", "base-only.txt", "base-only-link.txt")
        git("commit", "-qm", "Default branch")
        default_commit = git("rev-parse", "HEAD")
        git("switch", "-qc", "topic")
        git("rm", "-q", "base-only.txt", "base-only-link.txt")
        git("commit", "-qm", "Topic branch")
        topic_commit = git("rev-parse", "HEAD")
        remote = root / "remote.git"
        subprocess.run(["git", "init", "--bare", "-q", "-b", "main", remote], check=True)
        git("remote", "add", "origin", str(remote))
        git("push", "-q", "origin", "main", "topic")
        git("symbolic-ref", "refs/remotes/origin/HEAD", "refs/remotes/origin/main")

        def advance_remote(branch, parent):
            commit = git("-C", str(remote), "-c", "user.name=Fixture", "-c", "user.email=fixture@example.test",
                         "-c", "commit.gpgSign=false", "commit-tree", f"{branch}^{{tree}}", "-p", parent,
                         "-m", f"Remote {branch} update")
            git("-C", str(remote), "update-ref", f"refs/heads/{branch}", commit)
            return commit

        remote_main = advance_remote("main", default_commit)
        remote_topic = advance_remote("topic", topic_commit)
        (checkout / ".git" / "info" / "exclude").write_text("/fixture-tree/\n")
        (checkout / "fixture-tree" / "empty").mkdir(parents=True)
        (checkout / "fixture-tree" / "nested").mkdir()
        (checkout / "fixture-tree" / "nested" / "entry.txt").write_text("Fixture attachment\n")
        markdown = "# Review notes\n\nKeep **source** intact.\n"
        edited_markdown = "# Updated review notes\n\nKeep **source** intact."
        markdown_path = "fixture-tree/nested/review.md"
        (checkout / markdown_path).write_text(markdown)
        (checkout / "fixture-tree" / "linked-entry").symlink_to("nested/entry.txt")
        env = isolated_env(root)
        # A host launched from another repository must still run the provider
        # against each conversation's selected worktree.
        subprocess.run(["git", "init", "-q", root], check=True)
        env.update(GIT_DIR=str(root / ".git"), GIT_WORK_TREE=str(root),
                   GIT_COMMON_DIR=str(root / ".git"), GIT_INDEX_FILE=str(root / ".git/index"))
        env["HUGGLER_CODEX"] = str(ROOT / "tests/fixtures/desktop-coding-peer.py")
        env["HUGGLER_PROMPT_SUGGESTIONS"] = "1"
        default_state = root / "default-state"
        run_window(binary, default_state, [
            *launch_thread(checkout, "Full access", current=True),
            *send_message("Check the default permissions."),
            {"see": "Codex/Full access confirmed."},
            {"key": "cmd-,"}, {"click": "General"}, {"click": "Ask for approval"},
        ], env)
        prefs = json.loads((default_state / "preferences.json").read_text())
        assert prefs["askForAgentApproval"] is True
        run_window(binary, default_state, [
            {"see": "Codex/Full access confirmed."},
            *send_message("Check the saved permissions."),
            {"see": "Codex/Approval mode confirmed."},
        ], env)
        state.mkdir()
        (state / "preferences.json").write_text(json.dumps({"askForAgentApproval": True}))
        run_window(binary, state, [
            {"see": "First message"}, {"right_of": ["Send first message", "Attach files"]}, {"absent": "Conversation options"},
            *launch_thread(checkout, "Implementation", current=True),
            {"see": "Ready/Implementation/New conversation"},
            {"resize": [1120, 740]},
            {"center_x": ["Resize conversations", 300]}, {"center_x": ["Resize overview", 772]},
            {"drag_x": ["Resize conversations", 40]}, {"center_x": ["Resize conversations", 340]},
            {"drag_x": ["Resize overview", 40]}, {"center_x": ["Resize overview", 812]},
            {"see": "Changes tab"}, {"absent": "Refresh changes"},
            {"right_of": ["Changes tab", "All files tab"]},
            {"click": "All files tab"}, {"see": "Workspace file/fixture-tree"}, {"absent": "Workspace file/.git"},
            {"hover": "Workspace file/fixture-tree"},
            {"max_height": ["Attach to chat/fixture-tree", 24]}, {"max_height": ["Open in/fixture-tree", 24]},
            {"click": "Open in/fixture-tree"}, {"see": "Open Finder/fixture-tree"},
            {"see": "Open Terminal/fixture-tree"}, {"see": "Open VS Code/fixture-tree"},
            {"key": "escape"}, {"absent": "Open Finder/fixture-tree"}, {"absent": "Workspace file/fixture-tree/nested"},
            {"click": "Workspace file/fixture-tree"}, {"see": "Workspace file/fixture-tree/nested"},
            {"click": "Workspace file/fixture-tree/empty"}, {"see": "Empty folder"},
            {"click": "Workspace file/fixture-tree/nested"}, {"see": "Workspace file/fixture-tree/nested/entry.txt"},
            {"click": f"Workspace file/{markdown_path}"}, {"see": "Rendered Markdown"},
            {"click": "Copy document"}, {"clipboard_text": markdown},
            {"click": "Document mode/Raw"}, {"see": "Raw editor"},
            {"absent": "Rendered Markdown"}, {"click": "Raw editor"}, {"key": "cmd-a"},
            {"type": edited_markdown},
            {"file_size": [str(checkout / markdown_path), len(markdown)]},
            {"click": "Document mode/Preview"}, {"see": "Rendered Markdown"},
            {"click": "Document mode/Raw"}, {"see": "Raw editor"},
            {"click": "Copy document"}, {"clipboard_text": edited_markdown},
            {"key": "cmd-s"}, {"file_size": [str(checkout / markdown_path), len(edited_markdown)]},
            {"click": "Document mode/Preview"}, {"see": "Rendered Markdown"}, {"key": "cmd-w"},
            {"click": "Workspace file/fixture-tree/nested/entry.txt"},
            {"see": "Document text/Fixture attachment\n"}, {"absent": "Message"},
            {"click": "Document mode/Raw"}, {"see": "Raw editor"},
            {"click": "Raw editor"}, {"key": "cmd-a"}, {"type": "Unsaved plain text"},
            {"key": "cmd-w"}, {"see": "Discard document edits"}, {"click": "Keep editing"},
            {"click": "Copy document"}, {"clipboard_text": "Unsaved plain text"},
            {"key": "cmd-w"}, {"click": "Discard document edits"}, {"see": "Message"},
            {"click": "Workspace file/fixture-tree/nested/entry.txt"},
            {"see": "Document text/Fixture attachment\n"},
            {"right_of": ["File tab/fixture-tree/nested/entry.txt", "Chat tab"]},
            {"click": "Chat tab"}, {"see": "Message"}, {"absent": "Close Chat tab"},
            {"click": "Workspace file/fixture-tree/nested/entry.txt"},
            {"see": "Document text/Fixture attachment\n"}, {"absent": "Remove entry.txt"},
            {"click": "Open in/fixture-tree/nested/entry.txt"}, {"see": "Open Finder/fixture-tree/nested/entry.txt"},
            {"hover": "Open Finder/fixture-tree/nested/entry.txt"}, {"see": "Open Finder/fixture-tree/nested/entry.txt"},
            {"key": "escape"}, {"absent": "Open Finder/fixture-tree/nested/entry.txt"},
            {"hover": "Workspace file/fixture-tree/nested/entry.txt"},
            {"click": "Attach to chat/fixture-tree/nested/entry.txt"},
            {"click": "Close File tab/fixture-tree/nested/entry.txt"},
            {"absent": "File tab/fixture-tree/nested/entry.txt"}, {"see": "Message"},
            {"click": "Message"}, {"key": "cmd-a"}, {"key": "cmd-c"},
            {"clipboard_text": "⟦Attachment 1: entry.txt⟧"}, {"key": "right"}, {"key": "backspace"},
            {"click": "Workspace file/fixture-tree"}, {"absent": "Workspace file/fixture-tree/nested/entry.txt"},
            {"drag_x": ["Resize all files", 136]}, {"center_x": ["Resize all files", 948]},
            {"hover": "Workspace file/fixture-tree"},
            {"click": "Open in/fixture-tree"}, {"see": "Open Finder/fixture-tree"},
            {"key": "escape"}, {"absent": "Open Finder/fixture-tree"},
            {"click": "Changes tab"}, {"see": "All changes"}, {"absent": "Workspace file/fixture-tree"},
            {"drag_x": ["Resize changes", -136]}, {"center_x": ["Resize changes", 812]},
            {"click": "Hide changes"}, {"absent": "Changes tab"},
            {"drag_x": ["Resize conversations", 200]}, {"center_x": ["Resize conversations", 540]},
            {"drag_x": ["Resize conversations", -200]}, {"center_x": ["Resize conversations", 340]},
            {"click": "Show changes"}, {"see": "Changes tab"}, {"center_x": ["Resize changes", 812]},
            {"click": "section/Ready/1"}, {"absent": "thread/Implementation"},
            {"click": "section/Ready/1"}, {"see": "thread/Implementation"},
            {"right_of": ["Send", "Attach files"]}, {"absent": "Send plan"},
            {"absent": "Checking PR…"}, {"absent": "Create PR"}, {"absent": "Open in"},
            {"click": "Overview tab"}, {"click": "Open in"}, {"see": "Open workspace in Finder"},
            {"key": "escape"}, {"click": "Changes tab"},
            {"click": "Message"}, {"type": "Create the answer file."},
            {"click": "All files tab"}, {"hover": "Workspace file/fixture-tree"}, {"click": "Attach to chat/fixture-tree"},
            {"absent": "Workspace file/fixture-tree/nested"}, {"click": "Workspace file/fixture-tree"},
            {"hover": "Workspace file/fixture-tree/linked-entry"}, {"click": "Attach to chat/fixture-tree/linked-entry"},
            {"click": "Changes tab"}, {"click": "Send"},
            {"see": "writing/Checking the requested filename. I will confirm the path with you before "
                    "creating the answer file in this checkout."},
            {"click": "Command 1 output"},
            {"see": "command-output/Checkout ready"},
            {"see": "Needs attention/Implementation/Answer requested"},
            {"click": "answer/filename"}, {"type": name}, {"click": "Create"},
            {"click": "thread/Implementation"}, {"click": "Submit answers"},
            {"see": "Needs attention/Implementation/Approval requested"},
            {"click": "permission/allow_once"}, {"see": "Codex/Created the answer file."},
            {"see": "Ready/Implementation/Completed"}, {"absent": "status/Completed"},
            {"click": "Hide conversations"}, {"absent": "thread/Implementation"},
            {"right_of": [f"Changed/{name}", "Message"]},
            {"click": "Hide changes"}, {"absent": f"Changed/{name}"},
            {"click": "Show conversations"}, {"see": "thread/Implementation"},
            {"click": "Show changes"},
            {"center_x": ["Resize conversations", 340]}, {"center_x": ["Resize changes", 812]},
            {"right_of": [f"Changed/{name}", "Message"]}, {"absent": "Publish"}, {"absent": "Checks"},
            *send_message("Use a single line."), {"see": "Codex/Corrected the answer."},
            {"click": "Hide conversations"}, {"absent": "thread/Implementation"},
        ], env)
        assert (checkout / markdown_path).read_text() == edited_markdown
        assert (checkout / "fixture-tree/nested/entry.txt").read_text() == "Fixture attachment\n"
        assert (checkout / name).read_text() == "42\n"
        (checkout / committed_name).write_text(committed_markdown)
        git("add", "--", name, committed_name)
        git("commit", "-qm", "Produce the expected answer")
        (checkout / name).write_text("staged change\n")
        git("add", "--", name)
        (checkout / name).write_text("later edit\n")
        other = root / "other"
        subprocess.run(["git", "init", "-q", other], check=True)
        run_window(binary, state, [
            {"see": "thread/Implementation"}, {"see": "Codex/Corrected the answer."}, {"resize": [640, 440]},
            {"absent": "Checking PR…"}, {"absent": "Create PR"}, {"absent": "Open in"},
            {"absent": f"Changed/{name}"}, {"click": "Show overview"}, {"click": "Changes tab"}, {"see": f"Changed/{name}"},
            {"click": f"Open in/{name}"}, {"see": f"Open Finder/{name}"},
            {"see": f"Open Terminal/{name}"}, {"see": f"Open VS Code/{name}"},
            {"key": "escape"}, {"absent": f"Open Finder/{name}"},
            {"click": f"Changed/{name}"}, {"see": f"Document/{name}"},
            {"absent": "Changes tab"}, {"see": "Chat tab"},
            {"click": f"Close Diff tab/All changes/{name}"}, {"see": "Message"},
            {"resize": [1120, 740]}, {"click": "Show changes"},
            {"click": f"Changed/{name}"}, {"see": f"Document/{name}"}, {"click": "Chat tab"},
            {"click": "Message"}, {"type": "Wait for my next instruction."},
            {"click": "Create"}, *launch_thread(other, "Review"),
            {"see": "No changes"}, {"absent": f"Changed/{name}"},
            {"absent": f"Diff tab/All changes/{name}"},
            {"click": "All files tab"}, {"see": "No files in this workspace"},
            {"click": "thread/Implementation"}, {"see": f"Workspace file/{name}"},
            {"see": f"Diff tab/All changes/{name}"}, {"see": "Message"},
            {"click": "Changes tab"}, {"see": f"Changed/{name}"}, {"click": "Send"},
            {"see": "Working/Implementation/Running"}, {"see": "Stop thread"}, {"absent": "Queue message"},
            {"click": "Message"}, {"type": "Review the staged result."}, {"see": "Queue message"},
            {"key": "enter"}, {"see": "Queued"},
            {"in_lower_half": "section/Working/1"}, {"see": "Working/Implementation/Running"},
            {"click": "thread/Review"}, {"absent": "thread/Implementation"}, {"click": "section/Working/1"},
            {"see": "Working/Implementation/Running"}, {"click": "section/Working/1"}, {"absent": "thread/Implementation"},
            {"click": "section/Working/1"}, {"click": "thread/Implementation"},
            {"see": "writing/Waiting for your instruction."}, {"click": "Stop thread"},
            {"see": "Queue paused"}, {"see": "Needs attention/Implementation/Queue paused"},
        ], env)
        assert git("show", f":{name}") == "staged change"
        assert (checkout / name).read_text() == "later edit\n"
        other_name = "draft.txt"
        (checkout / other_name).write_text("keep this\n")
        expected_patch = subprocess.check_output([
            "git", "-C", checkout, "diff-index", "--patch", "--full-index", "--no-renames",
            "--no-color", "--no-ext-diff", "--no-textconv", "--ignore-submodules=dirty",
            default_commit, "--", committed_name,
        ], text=True)
        topic_before_launches = git("rev-parse", "refs/heads/topic")
        run_window(binary, state, [
            {"click": "Resume queue"}, {"see": "Codex/Reviewed the staged result."},
            {"click": "Create"}, {"click": "Choose project"},
            {"click": "Add project"}, {"click": "Project name"}, {"type": "checkout"},
            {"click": "Create project"}, {"next_file_selection": [str(checkout)]},
            {"click": "Attach repositories/checkout"}, {"click": "New conversation"},
            {"see": "From main (remote)"}, {"click": "First message"}, {"type": "Please start from default @base-only"},
            {"see": "suggestion/base-only.txt"}, {"absent": "suggestion/base-only-link.txt"}, {"key": "enter"},
            {"click": "Send first message"}, {"see": "Codex/Started from the default branch."},
            {"see": "thread/Start from default base-only.txt"},
            {"click": "Create"}, *launch_thread(checkout, "Isolated review", branch="feature/review", base="origin/topic"),
            {"click": "Changes tab"}, {"see": "Changed/base-only.txt"},
            {"click": "All changes"}, {"see": "Change filter/Uncommitted files"},
            {"key": "down"}, {"key": "down"}, {"key": "enter"},
            {"see": "Working tree clean"}, {"absent": f"Changed/{name}"},
            {"click": "thread/Implementation"}, {"see": f"Changed/{name}"},
            {"resize": [1120, 740]}, {"see": "All changes"}, {"see": f"Changed/{other_name}"},
            {"see": f"Changed/{committed_name}"}, {"hover": f"Changed/{committed_name}"},
            {"absent": f"Revert/{committed_name}"},
            {"click": f"Open in/{committed_name}"}, {"see": f"Open VS Code/{committed_name}"},
            {"absent": f"Open VS Code/{name}"}, {"key": "escape"},
            {"click": f"Changed/{committed_name}"}, {"see": "Diff line/+# Committed on topic"},
            {"absent": "Revert document"}, {"click": "Copy document"}, {"clipboard_text": expected_patch},
            {"click": "Document mode/Preview"}, {"see": "Rendered Markdown"},
            {"absent": "Diff line/+# Committed on topic"},
            {"click": "Copy document"}, {"clipboard_text": committed_markdown},
            {"key": "cmd-w"}, {"see": "Message"},
            {"click": f"Open in/{name}"}, {"see": f"Open VS Code/{name}"},
            {"absent": f"Open VS Code/{committed_name}"}, {"key": "escape"},
            {"click": f"Changed/{name}"}, {"see": f"Diff tab/All changes/{name}"},
            {"see": f"Document/{name}"}, {"contains": "+later edit"},
            {"click": f"Changed/{other_name}"}, {"see": f"Document/{other_name}"},
            {"absent": f"Diff tab/All changes/{name}"}, {"contains": "+keep this"},
            {"click": "All files tab"}, {"click": f"Workspace file/{name}"},
            {"see": f"File tab/{name}"}, {"absent": f"Diff tab/All changes/{other_name}"},
            {"click": "Changes tab"}, {"click": f"Changed/{name}"},
            {"see": f"Diff tab/All changes/{name}"}, {"absent": f"File tab/{name}"},
            {"click": f"Keep open Diff tab/All changes/{name}"},
            {"absent": f"Keep open Diff tab/All changes/{name}"},
            {"click": f"Changed/{other_name}"}, {"see": f"Document/{other_name}"},
            {"contains": "+keep this"}, {"key": "cmd-w"},
            {"absent": f"Diff tab/All changes/{other_name}"}, {"see": f"Document/{name}"},
            {"key": "cmd-l"}, {"see": "Message"}, {"see": f"Diff tab/All changes/{name}"},
            {"click": "All changes"}, {"click": "Change filter/Uncommitted files"},
            {"see": "Uncommitted files"}, {"see": f"Changed/{name}"},
            {"absent": f"Changed/{committed_name}"}, {"see": f"Changed/{other_name}"},
            {"click": f"Changed/{name}"}, {"see": f"Diff tab/Uncommitted files/{name}"},
            {"see": "Diff line/-42"}, {"see": "Diff line/+later edit"},
            {"click": "Document mode/Patch"}, {"contains": "-42\n+later edit"},
            {"click": "Document mode/Unified"}, {"see": "Diff line/+later edit"}, {"key": "cmd-w"},
            {"absent": f"Diff tab/Uncommitted files/{name}"}, {"see": f"Document/{name}"},
            {"key": "cmd-w"}, {"absent": f"Diff tab/All changes/{name}"}, {"see": "Message"},
            {"click": "Uncommitted files"}, {"click": "Change filter/All changes"},
            {"see": f"Changed/{committed_name}"}, {"see": f"Changed/{name}"},
            {"hover": f"Changed/{name}"}, {"click": f"Revert/{name}"},
            {"see": "Confirm file revert"}, {"key": "escape"},
            {"absent": "Confirm file revert"},
            {"file_size": [str(checkout / name), len("later edit\n")]},
            {"hover": f"Changed/{name}"}, {"click": f"Revert/{name}"},
            {"click": "Confirm file revert"}, {"see": f"Changed/{name}"},
            {"click": "All changes"}, {"click": "Change filter/Uncommitted files"},
            {"absent": f"Changed/{name}"}, {"see": f"Changed/{other_name}"},
            {"file_size": [str(checkout / other_name), len("keep this\n")]},
            {"click": f"Changed/{other_name}"}, {"see": "Diff line/+keep this"},
            {"click": "Document mode/Raw"}, {"see": "Raw editor"},
            {"click": "Copy document"}, {"clipboard_text": "keep this\n"},
            {"click": "Raw editor"}, {"key": "cmd-a"}, {"type": "edited from the diff"},
            {"click": "Save document"}, {"file_size": [str(checkout / other_name), len("edited from the diff")]},
            {"click": "Document mode/Preview"}, {"see": "Document text/edited from the diff"},
            {"click": "Document mode/Unified"}, {"see": "Diff line/+edited from the diff"},
            {"click": "Revert document"}, {"see": "Confirm file revert"}, {"click": "Cancel file revert"},
            {"see": "Diff line/+edited from the diff"}, {"click": "Revert document"}, {"click": "Confirm file revert"},
            {"see": "Working tree clean"}, {"see": "This file has no changes in this comparison."},
            {"absent": "Revert document"},
        ], env)
        assert git("status", "--short") == ""
        assert (checkout / name).read_text() == "42\n"
        assert not (checkout / other_name).exists()

        with sqlite3.connect(state / "huggler.sqlite3") as db:
            roots = dict(db.execute("SELECT t.name,p.root FROM thread t JOIN project p ON t.project=p.id"))
        assert Path(roots["Implementation"]) == checkout.resolve()
        for thread, expected_commit, expected_branch in [
            ("Start from default base-only.txt", remote_main, "huggler/start-from-default-base-only-txt"),
            ("Isolated review", remote_topic, "feature/review"),
        ]:
            worktree = Path(roots[thread])
            assert worktree != checkout.resolve() and worktree.joinpath(".git").is_file()
            assert subprocess.check_output(["git", "-C", worktree, "rev-parse", "HEAD"], text=True).strip() == expected_commit
            assert subprocess.check_output(["git", "-C", worktree, "branch", "--show-current"], text=True).strip() == expected_branch
        assert git("branch", "--show-current") == "topic"
        assert git("rev-parse", "feature/review") == remote_topic
        assert git("rev-parse", "refs/heads/main") == default_commit
        assert git("rev-parse", "refs/heads/topic") == topic_before_launches

        git("-C", str(remote), "update-ref", "-d", "refs/heads/topic")
        worktrees = git("worktree", "list", "--porcelain")
        run_window(binary, root / "failed-fetch-state", [
            *launch_thread(checkout, "Missing remote base", branch="missing-remote-base", base="origin/topic")[:-1],
            {"contains": "Could not fetch origin/topic"},
            {"contains": "The remote no longer advertises refs/heads/topic."},
        ], env)
        assert git("worktree", "list", "--porcelain") == worktrees
        assert not git("branch", "--list", "missing-remote-base")

        (checkout / other_name).write_text("first edit\n")
        run_window(binary, state, [
            {"click": "Changes tab"}, {"see": "All changes"}, {"see": f"Changed/{committed_name}"},
            {"hover": f"Changed/{committed_name}"}, {"click": f"Approve/{committed_name}"},
            {"see": f"Changed/{other_name}"}, {"absent": f"Changed/{committed_name}"},
            {"click": "All changes"}, {"click": "Change filter/Uncommitted files"},
            {"see": f"Changed/{other_name}"},
            {"hover": f"Changed/{other_name}"}, {"click": f"Approve/{other_name}"},
            {"see": "No changes to review"},
            {"click": "Uncommitted files"}, {"click": "Change filter/All changes"},
            {"see": f"Changed/{name}"}, {"absent": f"Changed/{other_name}"},
            {"click": "All changes"}, {"click": "Change filter/Approved"},
            {"see": f"Changed/{committed_name}"}, {"see": f"Changed/{other_name}"},
            {"click": f"Changed/{other_name}"}, {"see": f"Diff tab/Uncommitted files/{other_name}"},
            {"contains": "+first edit"}, {"key": "cmd-w"}, {"see": "Message"},
            {"click": f"Open in/{other_name}"}, {"see": f"Open Finder/{other_name}"},
            {"key": "escape"}, {"absent": f"Open Finder/{other_name}"},
        ], env)
        assert git("status", "--short") == f"?? {other_name}"
        assert (checkout / other_name).read_text() == "first edit\n"
        (checkout / other_name).write_text("later edit\n")
        run_window(binary, state, [
            {"see": f"Changed/{other_name}"}, {"absent": f"Changed/{committed_name}"},
            {"click": "All changes"}, {"click": "Change filter/Approved"},
            {"see": f"Changed/{committed_name}"}, {"absent": f"Changed/{other_name}"},
            {"hover": f"Changed/{committed_name}"}, {"click": f"Undo approval/{committed_name}"},
            {"see": "No approved files"},
            {"click": "Approved"}, {"click": "Change filter/All changes"},
            {"see": f"Changed/{committed_name}"}, {"see": f"Changed/{other_name}"},
        ], env)
        assert git("status", "--short") == f"?? {other_name}"

        (checkout / name).write_text("bulk staged edit\n")
        git("add", "--", name)
        (checkout / name).write_text("bulk working edit\n")
        protected = "approved-only.txt"
        (checkout / protected).write_text("keep this approved file\n")
        run_window(binary, state, [
            {"click": "Changes tab"}, {"see": "All changes"}, {"see": f"Changed/{committed_name}"},
            {"click": "All changes"}, {"click": "Change filter/Uncommitted files"},
            {"see": "Uncommitted files"}, {"absent": f"Changed/{committed_name}"},
            {"see": f"Changed/{name}"}, {"see": f"Changed/{other_name}"},
            {"click": "File actions"}, {"click": "Approve all"},
            {"see": "No changes to review"},
            {"click": "Uncommitted files"}, {"click": "Change filter/Approved"},
            {"see": "Approved"}, {"see": f"Changed/{name}"}, {"see": f"Changed/{other_name}"},
            {"see": f"Changed/{protected}"}, {"absent": f"Changed/{committed_name}"},
            {"click": "File actions"}, {"click": "Undo all approvals"},
            {"see": "No approved files"},
            {"click": "Approved"}, {"click": "Change filter/Uncommitted files"},
            {"see": "Uncommitted files"}, {"hover": f"Changed/{protected}"},
            {"click": f"Approve/{protected}"}, {"absent": f"Changed/{protected}"},
            {"click": "File actions"}, {"click": "Revert all"},
            {"see": "Confirm revert all"}, {"click": "Cancel file revert"},
            {"absent": "Confirm revert all"},
            {"file_size": [str(checkout / name), len("bulk working edit\n")]},
            {"file_size": [str(checkout / other_name), len("later edit\n")]},
            {"click": "File actions"}, {"click": "Revert all"},
            {"click": "Confirm revert all"}, {"see": "No changes to review"},
        ], env)
        assert git("status", "--short") == f"?? {protected}"
        assert git("show", f":{name}") == "42"
        assert (checkout / name).read_text() == "42\n"
        assert not (checkout / other_name).exists()
        assert (checkout / protected).read_text() == "keep this approved file\n"

        (checkout / name).write_text("staged change\n")
        git("add", "--", name)
        (checkout / name).write_text("later edit\n")
        git("branch", "checkout-review")
        conflicting = root / "conflicting"
        git("worktree", "add", "-qb", "ignored-file-conflict", str(conflicting))
        (conflicting / "base-only.txt").write_text("tracked on the target branch\n")
        git("-C", str(conflicting), "add", "base-only.txt")
        git("-C", str(conflicting), "commit", "-qm", "Track the local filename")
        git("worktree", "remove", str(conflicting))
        (checkout / ".git/info/exclude").write_text("base-only.txt\n")
        private_file = checkout / "base-only.txt"
        private_file.write_text("keep this local file\n")
        run_window(binary, state, [
            {"key": "cmd-shift-n"}, {"click": "Choose project"}, {"type": "checkout"},
            {"see": "project/checkout"}, {"key": "enter"}, {"absent": "project/checkout"},
            {"click": "Conversation name"}, {"type": "Current branch review"},
            {"see": "From main (remote)"}, {"click": "Choose workspace"}, {"click": "Current checkout"},
            {"click": "Choose checkout branch"}, {"see": "branch/checkout-review"},
            {"type": "checkout-review"}, {"key": "down"}, {"key": "enter"},
            {"see": "Switch to checkout-review"}, {"click": "Open conversation"}, {"see": "status/Ready"},
            {"key": "cmd-shift-n"}, {"click": "Conversation name"}, {"type": "Conflicting branch"},
            {"see": "From main (remote)"}, {"click": "Choose workspace"}, {"click": "Current checkout"},
            {"click": "Choose checkout branch"}, {"see": "branch/checkout-review"},
            {"type": "ignored-file-conflict"}, {"click": "branch/ignored-file-conflict"},
            {"see": "Switch to ignored-file-conflict"}, {"click": "Open conversation"},
            {"contains": "untracked working tree files would be overwritten"},
        ], env)
        with sqlite3.connect(state / "huggler.sqlite3") as db:
            roots = dict(db.execute("SELECT t.name,p.root FROM thread t JOIN project p ON t.project=p.id"))
        assert Path(roots["Current branch review"]) == checkout.resolve()
        assert "Conflicting branch" not in roots
        assert git("branch", "--show-current") == "checkout-review"
        assert private_file.read_text() == "keep this local file\n"
        assert git("show", f":{name}") == "staged change"
        assert (checkout / name).read_text() == "later edit\n"
    print("Native conversation, queue and sidebar file list passed with a scripted Codex peer")


def check_editor_reload(binary):
    with tempfile.TemporaryDirectory(prefix="huggler desktop editor ") as tmp:
        root = Path(tmp)
        checkout = root / "checkout"
        subprocess.run(["git", "init", "-qb", "main", checkout], check=True)
        path = checkout / "notes.txt"
        path.write_text("Original notes\n")
        (checkout / "other.txt").write_text("Another file\n")
        env = isolated_env(root)
        env["HUGGLER_CODEX"] = str(ROOT / "tests/fixtures/desktop-coding-peer.py")
        open_notes = {"click": "Workspace file/notes.txt"}
        raw = {"click": "Document mode/Raw"}
        run_window(binary, root / "state", [
            *launch_thread(checkout, "First editor", current=True),
            {"resize": [1120, 740]}, {"click": "All files tab"},
            open_notes, raw, {"see": "Raw editor"},
            {"key": "cmd-,"}, {"click": "Back to workspace"}, {"see": "Raw editor"},
            {"key": "cmd-a"}, {"type": "First edit"},
            {"absent": "Keep open File tab/notes.txt"},
            {"click": "Workspace file/other.txt"}, {"see": "Document text/Another file\n"},
            {"see": "File tab/notes.txt"},
            {"click": "Close File tab/other.txt"}, {"see": "Raw editor"},
            {"click": "Copy document"}, {"clipboard_text": "First edit"}, {"key": "cmd-s"},
            {"file_size": [str(path), len("First edit")]},
            {"click": "Document mode/Preview"}, {"see": "Document text/First edit"},
            *launch_thread(checkout, "Second editor", current=True),
            open_notes, raw, {"see": "Raw editor"}, {"click": "Raw editor"},
            {"key": "cmd-a"}, {"type": "Edited from another conversation"}, {"key": "cmd-s"},
            {"file_size": [str(path), len("Edited from another conversation")]},
            {"click": "thread/First editor"}, open_notes,
            {"see": "Document text/Edited from another conversation"},
            raw, {"see": "Raw editor"}, {"click": "Copy document"},
            {"clipboard_text": "Edited from another conversation"},
            {"click": "Raw editor"}, {"key": "cmd-a"}, {"type": "Unsaved draft"},
            {"click": "Document mode/Preview"}, open_notes, raw,
            {"click": "Copy document"}, {"clipboard_text": "Unsaved draft"},
            {"key": "cmd-w"}, {"click": "Discard document edits"}, {"see": "Message"},
        ], env)
        assert path.read_text() == "Edited from another conversation"
    print("Native Raw editor reload, draft preservation and focus restoration passed")


def check_transcript(binary):
    command = "/bin/zsh -lc 'cargo test --locked --test context'"
    with tempfile.TemporaryDirectory(prefix="huggler desktop transcript ") as tmp:
        root = Path(tmp)
        checkout = root / "checkout"
        state = root / "state"
        subprocess.run(["git", "init", "-q", checkout], check=True)
        env = isolated_env(root)
        (checkout / "notes.txt").write_text("Fixture notes\n")
        env["HUGGLER_CODEX"] = str(ROOT / "tests/fixtures/desktop-transcript-peer.py")
        run_window(binary, state, [
            *launch_thread(checkout, "Transcript review"),
            {"resize": [640, 550]},
            {"click": "Message"}, {"type": "Review the latest changes."}, {"key": "shift-enter"},
            {"type": "Summarize the checks."}, {"key": "enter"},
            {"see": "You/Review the latest changes.\nSummarize the checks."},
            {"see": "activity/2 tool calls · 2 messages"},
            {"contains": "commentary/I’ll check the transcript"}, {"see": "activity-item/docs / lookup"},
            {"resize": [1120, 740]},
            {"absent": "commentary/I’ll start with the conversation layout."},
            {"absent": "Command 1 output"},
            {"max_height": ["elapsed-time", 24]},
            {"absent": "message-duration/Duration unavailable"},
            {"click": "activity/2 tool calls · 2 messages"},
            {"see": "commentary/I’ll start with the conversation layout."}, {"see": "Command 1 output"},
            {"see": "Context compacted"}, {"contains": "Codex/## Review summary"},
            {"see": "activity/2 tool calls · 2 messages"}, {"see": "activity/1 tool call"},
            {"absent": "elapsed-time"},
            {"contains": "message-duration/"},
            {"absent": "activity-item/docs / lookup"},
            {"click": "activity/2 tool calls · 2 messages"}, {"see": "activity-item/docs / lookup"},
            {"click": "activity/1 tool call"}, {"see": "activity-item/src/conversation.rs"},
            {"above": ["Changes tab", "Traces tab"]}, {"click": "Traces tab"},
            {"see": "Trace/docs / lookup"}, {"see": "Trace/src/conversation.rs"},
            {"see": f"Trace/{command}"}, {"absent": "Trace/Context compacted"},
            {"click": "Trace filter/MCP"}, {"see": "Trace/docs / lookup"},
            {"absent": f"Trace/{command}"},
            {"click": "Trace/docs / lookup"}, {"see": "Tool trace/docs / lookup"},
            {"max_height": ["Tool trace/docs / lookup", 24]},
            {"right_of": ["Trace tab/docs / lookup", "Chat tab"]},
            {"contains": "Trace Input/"}, {"contains": "Trace Result/"},
            {"see": "Trace field/query"}, {"see": "Trace field/message"},
            {"click": "Document mode/Raw"}, {"absent": "Trace field/query"},
            {"contains": "Trace Input/"}, {"contains": "Trace Result/"},
            {"click": "Document mode/Fields"}, {"see": "Trace field/query"},
            {"click": "All files tab"}, {"click": "Workspace file/notes.txt"},
            {"absent": "Trace tab/docs / lookup"},
            {"click": "Traces tab"}, {"click": "Trace/docs / lookup"},
            {"see": "Trace field/query"}, {"absent": "File tab/notes.txt"},
            {"click": "Keep open Trace tab/docs / lookup"},
            {"click": "Trace filter/Std"}, {"absent": "Trace/docs / lookup"},
            {"click": "Trace/src/conversation.rs"}, {"see": "Trace field/Modified"},
            {"click": "Document mode/Raw"}, {"absent": "Trace field/Modified"},
            {"contains": "Trace Input/"},
            {"click": f"Trace/{command}"},
            {"max_height": [f"Tool trace/{command}", 24]},
            {"see": "Trace Command/cargo test --locked --test context"},
            {"click": "Document mode/Raw"}, {"see": f"Trace Command/{command}"},
            {"click": "Document mode/Summary"},
            {"see": "Trace Output/All 12 checks passed."},
            {"see": "Trace tab/docs / lookup"},
            {"click": f"Trace/{command}"},
            {"key": "cmd-w"}, {"absent": f"Trace tab/{command}"},
            {"see": "Tool trace/docs / lookup"},
            {"click": "Close Trace tab/docs / lookup"}, {"see": "Message"},
            {"click": "Trace filter/All"}, {"see": "Trace/docs / lookup"},
            {"resize": [640, 440]},
            {"see": "Trace/docs / lookup"},
            {"in_lower_half": "Traces tab"},
            {"screenshot": {"name": "Traces in the compact bottom panel", "component": "Traces tab"}},
        ], env)
        run_window(binary, state, [
            {"see": "Context compacted"}, {"contains": "Codex/## Review summary"},
            {"click": "activity/2 tool calls · 2 messages"}, {"click": "Command 1 output"},
            {"see": "command-output/All 12 checks passed."},
            {"click": "Traces tab"}, {"see": "Trace/docs / lookup"},
            {"click": f"Trace/{command}"},
            {"see": "Trace Output/All 12 checks passed."},
        ], env)
    print("Native transcript activity, tool trace filters and saved command output passed")


def check_manual_compaction(binary, screenshot=None):
    with tempfile.TemporaryDirectory(prefix="bear manual compaction ") as tmp:
        root = Path(tmp)
        checkout = root / "checkout"
        state = root / "state"
        subprocess.run(["git", "init", "-q", checkout], check=True)
        env = isolated_env(root)
        env.update(
            HUGGLER_CODEX=str(ROOT / "tests/fixtures/desktop-transcript-peer.py"),
            HUGGLER_MANUAL_COMPACTION_FIXTURE="1",
        )
        run_window(binary, state, [
            *launch_thread(checkout, "Manual compaction"),
            *send_message("Keep this context."),
            {"see": "Codex/Context saved."},
            *send_message("/compact"),
            {"see": "Context compacted"},
            *([{"screenshot": {"name": "Manual context compaction", "path": str(screenshot)}}]
              if screenshot else []),
        ], env)
        run_window(binary, state, [
            {"see": "Context compacted"},
            *send_message("Continue after compaction."),
            {"see": "Codex/Continued after compaction."},
        ], env)
    print("Native manual compaction uses the existing Codex thread and survives relaunch")


def check_virtual_lists(binary):
    recorded = ("/bin/zsh -lc 'python3 " + "x" * 512)[:512]
    with tempfile.TemporaryDirectory(prefix="huggler virtual lists ") as tmp:
        root = Path(tmp)
        checkout = root / "checkout"
        subprocess.run(["git", "init", "-q", checkout], check=True)
        for index in range(80):
            (checkout / f"file-{index:02}.txt").write_text(f"Fixture {index}\n")
        env = isolated_env(root)
        env["HUGGLER_CODEX"] = str(ROOT / "tests/fixtures/desktop-transcript-peer.py")
        env["HUGGLER_TRACE_LIST_FIXTURE"] = "1"
        changes_end = {"click_from_bottom_right": ["Changes list", [4, 32]]}
        traces_end = {"click_from_bottom_right": ["Traces list", [4, 8]]}
        run_window(binary, root / "state", [
            *launch_thread(checkout, "Virtual lists", current=True),
            {"resize": [1120, 740]}, "show_scrollbars", {"click": "Changes tab"},
            {"see": "Changed/file-00.txt"}, {"absent": "Changed/file-79.txt"},
            changes_end,
            {"absent": "Changed/file-00.txt"}, {"see": "Changed/file-79.txt"},
            {"click": "All changes"}, {"click": "Change filter/Uncommitted files"},
            {"see": "Uncommitted files"}, {"see": "Changed/file-00.txt"},
            {"click": "Uncommitted files"}, {"click": "Change filter/All changes"},
            {"see": "All changes"}, {"click": "Changed/file-79.txt"},
            {"see": "Diff tab/All changes/file-79.txt"},
            {"click": "Close Diff tab/All changes/file-79.txt"},
            *send_message("Record traces."),
            {"click": "Traces tab"}, {"see": "Trace/fixture command 54"},
            {"absent": "Load older traces"},
            traces_end,
            {"absent": "Trace/fixture command 54"}, {"click": "Load older traces"},
            traces_end,
            {"click": f"Trace/{recorded}"}, {"see": "Trace Output/Trace result 0"},
            {"contains": "Trace Command/python3 "},
            {"absent": f"Trace Command/{recorded}"},
            {"click": "Document mode/Raw"}, {"see": f"Trace Command/{recorded}"},
            {"click": "Trace filter/Std"}, {"see": "Trace/fixture command 54"},
            {"absent": f"Trace/{recorded}"},
            {"click_from_bottom_right": ["Traces list", [0.5, 8]]},
            {"key": "pagedown"}, {"absent": "Trace/fixture command 54"},
            {"key": "end"}, {"see": "Load older traces"},
            {"key": "home"}, {"see": "Trace/fixture command 54"},
        ], env)
    print("Virtualized Changes and Traces scroll, open rows, and load older traces")


def check_archive_worktree(binary):
    with tempfile.TemporaryDirectory(prefix="bear archive worktree ") as tmp:
        root = Path(tmp)
        checkout = root / "checkout"
        state = root / "state"
        subprocess.run(["git", "init", "-q", "-b", "main", checkout], check=True)
        (checkout / "file.txt").write_text("original")
        subprocess.run(["git", "-C", checkout, "add", "file.txt"], check=True)
        subprocess.run(["git", "-C", checkout, "-c", "user.name=Fixture", "-c", "user.email=a@b",
                        "-c", "commit.gpgsign=false", "commit", "-qm", "base"], check=True)
        env = isolated_env(root)
        env["HUGGLER_CODEX"] = str(ROOT / "tests/fixtures/desktop-coding-peer.py")
        run_window(binary, state, [
            *launch_thread(checkout, "Archive smoke"),
            {"hover": "thread/Archive smoke"}, {"click": "Archive/Archive smoke"},
            {"see": "Reopen conversation"}, {"click": "Reopen conversation"},
            {"see": "thread/Archive smoke"}, {"click": "All files tab"},
            {"see": "Workspace file/file.txt"},
        ], env)
        with sqlite3.connect(state / "huggler.sqlite3") as db:
            path, settled = db.execute(
                "SELECT root, settled FROM thread JOIN project ON project.id=thread.project"
            ).fetchone()
            assert not settled and Path(path).name.startswith("restored-")
            assert (Path(path) / "file.txt").read_text() == "original"

        output = root / "terminal-after-blocked-archive.txt"
        run_window(binary, state, [
            *send_message("Review the staged result."),
            {"see": "Ready/Archive smoke/Completed"},
            {"click": "Terminal tab"}, {"see": "Terminal grid"},
            {"click": "All files tab"}, {"click": "Workspace file/file.txt"},
            {"click": "Document mode/Raw"}, {"click": "Raw editor"}, {"type": "Unsaved"},
            {"hover": "thread/Archive smoke"}, {"click": "Archive/Archive smoke"},
            {"click": "Terminal grid"},
            {"type": f"cat file.txt > {shlex.quote(str(output))}"}, {"key": "enter"},
            {"file_text": [str(output), "original"]},
            {"click": "Close File tab/file.txt"}, {"click": "Discard document edits"},
            {"see": "error/Save or discard editor changes before archiving."},
        ], env)
        run_window(binary, state, [
            {"click": "Terminal tab"}, {"see": "Terminal grid"},
            {"hover": "thread/Archive smoke"}, {"click": "Archive/Archive smoke"},
            {"see": "section/Archived/1"}, {"absent": "thread/Archive smoke"},
            {"see": "Reopen conversation"}, {"absent": "Terminal grid"},
        ], env)
        with sqlite3.connect(state / "huggler.sqlite3") as db:
            assert db.execute("SELECT settled FROM thread").fetchone() == (1,)
        assert not Path(path).exists()


def check_background_process(binary, screenshot=None):
    with tempfile.TemporaryDirectory(prefix="bear background process ") as tmp:
        root = Path(tmp)
        checkout = root / "checkout"
        subprocess.run(["git", "init", "-q", "-b", "main", checkout], check=True)
        (checkout / "app.sh").write_text("echo 'Listening on localhost'\nexec sleep 60\n")
        env = isolated_env(root)
        env["HUGGLER_CODEX"] = str(ROOT / "tests/fixtures/desktop-coding-peer.py")
        running = "Background process/sh app.sh · Running"
        run_window(binary, root / "state", [
            *launch_thread(checkout, "Test app", current=True),
            *send_message("Start the test app."),
            {"see": "Codex/Started the test app."},
            {"click": "Background tab"}, {"see": running},
            {"see": "Background group/Active"},
            {"click": "Traces tab"}, {"click": "Background tab"},
            {"click": running}, {"see": "Stop background process"},
            {"see": "Background command output"},
            {"above": ["Stop background process", "Background command output"]},
            *([{"screenshot": {"name": "Background app", "path": str(screenshot)}}]
              if screenshot else []),
            {"click": "Stop background process"},
            {"see": "Background process/sh app.sh · Stopped"},
            {"see": "Background group/Finished"},
            {"absent": "Background group/Active"},
            {"see": "Background command output"},
            {"absent": "Stop background process"},
        ], env)


def check_background_agents(binary, screenshot=None):
    with tempfile.TemporaryDirectory(prefix="bear background agents ") as tmp:
        root = Path(tmp)
        checkout = root / "checkout"
        state = root / "state"
        subprocess.run(["git", "init", "-q", "-b", "main", checkout], check=True)
        env = isolated_env(root)
        env["HUGGLER_CODEX"] = str(ROOT / "tests/fixtures/desktop-transcript-peer.py")
        env["HUGGLER_BACKGROUND_FIXTURE"] = "1"
        reply = "Background message/I reviewed the changes. The new workflow passes."
        checker_reply = "Background message/I checked the fixtures."
        reviewer = "Background process//root/reviewer"
        checker = "Background process//root/checker · Completed"
        run_window(binary, state, [
            *launch_thread(checkout, "Background review", current=True),
            {"click": "Background tab"}, {"see": "No background activity yet"},
            *send_message("Delegate the review."),
            {"see": f"{reviewer} · Running"},
            {"click": f"{reviewer} · Running"},
            {"see": "Background detail//root/reviewer"},
            {"see": checker},
            {"above": ["Background group/Active", "Background group/Finished"]},
            {"see": "Background detail//root/reviewer"},
            {"see": "Codex/The review is delegated."},
            {"see": reply}, {"absent": checker_reply},
            {"right_of": ["Background process details", "Background process list"]},
            {"click": checker}, {"see": checker_reply}, {"absent": reply},
            {"resize": [640, 550]},
            {"click": f"{reviewer} · Completed"}, {"see": reply}, {"absent": checker_reply},
            {"resize": [1120, 740]},
            *([{"screenshot": {"name": "Background sub-agent reply", "path": str(screenshot)}}]
              if screenshot else []),
        ], env)
        run_window(binary, state, [
            {"click": "thread/Background review"},
            {"click": "Background tab"},
            {"see": "Background group/Finished"},
            {"right_of": ["Background process details", "Background process list"]},
            {"click": f"{reviewer} · Completed"},
            {"see": reply}, {"absent": checker_reply},
        ], env)
    print("Background switches between sub-agent replies and restores saved results")


if __name__ == "__main__":
    binary = Path(sys.argv[1]).resolve()
    check_shortcuts(binary)
    check_workspace_preview_reload(binary)
    check(binary)
    check_editor_reload(binary)
    check_transcript(binary)
    check_manual_compaction(binary)
    check_virtual_lists(binary)
    check_background_agents(binary)
    check_background_process(binary)
    check_archive_worktree(binary)
