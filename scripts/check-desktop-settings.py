#!/usr/bin/env python3
"""Drive native settings and verify their effects on new and existing conversations."""
import argparse
from functools import partial
import hashlib
from http.server import SimpleHTTPRequestHandler
import json
from pathlib import Path
import plistlib
import shutil
import sqlite3
import stat
import subprocess
import tempfile
import tomllib

from desktop_check import ROOT, isolated_env, launch_thread, local_http_server, run_window


def check_background_notifications(executable):
    with tempfile.TemporaryDirectory(prefix="bear background notifications ") as directory:
        root = Path(directory)
        env = dict(isolated_env(root),
                   HUGGLER_CODEX=str(ROOT / "tests/fixtures/context-provider.py"),
                   HUGGLER_UI_SYSTEM_NOTIFICATIONS="1")
        name = "Background completion notification check"
        run_window(executable, root / "state", [
            {"click": "First message"}, {"type": name}, {"click": "Send first message"},
            {"see_background_notification": name},
        ], env)
    print("macOS delivered the completion notification while Bear was in the background")


def check_app_updates(executable, state, env):
    def release(tag, assets=()):
        return dict(env, HUGGLER_UI_APP_RELEASE=json.dumps({
            "tag_name": tag, "draft": False, "prerelease": False, "assets": assets,
        }))

    run_window(executable, state, [
        {"click": "Download Bear"},
        {"opened_url": "https://github.com/MrLightful/bear/releases/tag/v999.0.0"},
        {"resize": [1120, 740]},
        {"click": "Settings"}, {"click": "General"}, {"click": "Check for Updates"},
        {"see": "Bear 999.0.0 is available to download."},
        {"click": "Back to Settings"}, {"click": "Back to workspace"},
        "check_for_updates", {"see": "View Release"}, {"click": "Back to workspace"},
        {"click": "Open projects"}, {"click": "Add project"},
        {"click": "Project name"}, {"type": "Draft"},
        "check_for_updates", {"click": "Create project"}, {"see": "Attach repositories/Draft"},
    ], release("v999.0.0"))
    run_window(executable, state, [
        {"key": "cmd-,"}, {"click": "General"}, {"see": "Bear is up to date."},
        {"click": "Back to Settings"}, {"click": "Back to workspace"},
        {"see": "Bear logo"}, {"absent": "Update Bear"},
    ], release("v0.0.0"))

    def bundle(path, version):
        binary = path / "Contents/MacOS/bear"
        binary.parent.mkdir(parents=True)
        shutil.copy2(executable, binary)
        info = {
            "CFBundleIdentifier": "dev.huggler.stage2",
            "CFBundleExecutable": "bear",
            "CFBundlePackageType": "APPL",
            "CFBundleShortVersionString": version,
        }
        binary.parent.parent.joinpath("Info.plist").write_bytes(plistlib.dumps(info))
        subprocess.run(["codesign", "--force", "--sign", "-", path], check=True)
        return binary

    version = tomllib.loads((ROOT / "Cargo.toml").read_text())["package"]["version"]
    installed = state / "Installed Applications" / "My Bear.app"
    binary = bundle(installed, version)
    replacement = state / "package" / "Bear.app"
    bundle(replacement, "999.0.0")
    arch = subprocess.check_output(["lipo", "-archs", binary], text=True).strip()
    archive = state / f"bear-999.0.0-macos-{arch}.zip"
    subprocess.run(["ditto", "-c", "-k", "--norsrc", "--keepParent", replacement, archive], check=True)
    with archive.open("rb") as file:
        digest = hashlib.file_digest(file, "sha256").hexdigest()
    asset = dict(name=archive.name, size=archive.stat().st_size, digest=f"sha256:{digest}")

    def installed_version():
        return plistlib.loads((installed / "Contents/Info.plist").read_bytes())["CFBundleShortVersionString"]

    with local_http_server(partial(SimpleHTTPRequestHandler, directory=state)) as server:
        download = {"HUGGLER_UI_APP_UPDATE_DOWNLOAD": f"{server}/{archive.name}"}
        invalid = dict(asset, digest="sha256:" + "0" * 64)
        run_window(binary, state, [
            {"resize": [1120, 740]}, {"click": "Settings"}, {"click": "General"},
            {"see": "Bear 999.0.0 is ready to install."}, {"click": "Install Update"},
            {"see": "The Bear update download failed its checksum check."},
            {"see": "Install Update"},
        ], dict(release("v999.0.0", [invalid]), **download))
        assert installed_version() == version
        run_window(binary, state, [
            {"resize": [640, 440]}, {"drag_x": ["Resize conversations", -100]},
            {"right_of": ["Update Bear", "Bear logo"]}, {"same_line": ["Update Bear", "Bear logo"]},
            {"click": "Update Bear"}, {"see": "Update installed"},
            {"resize": [1120, 740]}, {"click": "Settings"}, {"click": "General"},
            {"see": "Bear 999.0.0 is installed. Quit and reopen Bear to use it."},
            {"absent": "Install Update"},
        ], dict(release("v999.0.0", [asset]), **download))
    assert installed_version() == "999.0.0"
    subprocess.run(["codesign", "--verify", "--strict", installed], check=True)
    run_window(binary, state, [{"see": "Bear logo"}], release("v0.0.0"))


def check_general(executable, state, env):
    env = dict(env, HUGGLER_CODEX=str(ROOT / "tests/fixtures/context-provider.py"))
    general = [{"key": "cmd-,"}, {"click": "General"}]
    notification = "conversation-completed/Shortcut check"
    question_prompt = "ask one question"
    state.mkdir()
    prefs = state / "preferences.json"
    prefs.write_text(json.dumps({"agentNotifications": False}))
    run_window(executable, state, [
        {"resize": [640, 440]}, *general,
        {"click": "⌘Enter"}, {"click": "Back to Settings"}, {"click": "Back to workspace"},
        {"click": "First message"}, {"type": "Shortcut check"}, {"key": "enter"},
        {"type": "Second line"}, {"see": "First message"}, {"key": "cmd-enter"},
        {"contains": "Codex/reply"}, {"absent": notification},
        {"resize": [1120, 740]},
        {"click": "Message"}, {"type": question_prompt}, {"key": "cmd-enter"}, {"see": "Dismiss questions"},
        {"click": "Message"}, {"type": "Queued follow-up"}, {"click": "Queue message"},
        {"above": ["Queued/Queued follow-up", "Message"]}, {"absent": "You/Queued follow-up"},
        {"click": "Queued"}, {"absent": "Queued/Queued follow-up"}, {"click": "Queued"},
        {"click": "Edit queued/Queued follow-up"}, {"click": "Queued message text"},
        {"key": "cmd-a"}, {"type": "Edited follow-up"}, {"click": "Save queued message"},
        {"click": "Message"}, {"type": "Send this first"}, {"click": "Queue message"},
        {"above": ["Queued/Edited follow-up", "Queued/Send this first"]},
        {"drag_y": ["Drag queued/Send this first", -44]},
        {"above": ["Queued/Send this first", "Queued/Edited follow-up"]},
        {"click": "Message"}, {"type": "Delete this follow-up"}, {"click": "Queue message"},
        {"click": "Delete queued/Delete this follow-up"}, {"absent": "Queued/Delete this follow-up"},
        {"absent": "You/Delete this follow-up"},
        {"click": "Message"}, {"type": "Steer from queue"}, {"click": "Queue message"},
        {"above": ["Queued/Edited follow-up", "Queued/Steer from queue"]},
        {"hover": "Queued/Steer from queue"}, {"click": "Steer queued/Steer from queue"},
        {"see": "You/Steer from queue"}, {"absent": "Queued/Steer from queue"},
        {"above": ["Queued/Send this first", "Queued/Edited follow-up"]},
        {"click": "Edit queued/Edited follow-up"}, {"click": "Queued message text"},
        {"key": "cmd-a"}, {"type": "Recover this unsaved draft"},
        {"click": "Queued"}, {"absent": "Queued message text"}, {"click": "Queued"},
        {"click": "Dismiss questions"},
        {"above": ["Codex/reply Send this first", "Codex/reply Edited follow-up"]},
        {"click": "Copy message"}, {"clipboard_text": "Recover this unsaved draft"},
        {"absent": notification},
        {"resize": [1120, 860]}, *general,
        {"click": "Steer"}, {"click": "Agent notifications"}, {"click": "Keep awake while agents run"},
        {"click": "Back to Settings"}, {"click": "Back to workspace"},
        {"resize": [1120, 740]},
        {"click": "Message"}, {"type": question_prompt}, {"key": "cmd-enter"}, {"see": "Dismiss questions"},
        {"click": "Message"}, {"type": "Steered follow-up"}, {"click": "Send follow-up"},
        {"see": "You/Steered follow-up"}, {"absent": "Queued"},
        {"click": "Message"}, {"type": "Steered by shortcut"}, {"key": "cmd-enter"},
        {"see": "You/Steered by shortcut"}, {"absent": "Queued"},
        {"click": "Dismiss questions"}, {"see": f"Codex/reply {question_prompt}"}, {"absent": notification},
    ], env)
    saved = json.loads(prefs.read_text())
    assert {key: saved[key] for key in ("sendShortcut", "followUp", "agentNotifications", "keepAwake")} == {
        "sendShortcut": "commandEnter", "followUp": "steer", "agentNotifications": True, "keepAwake": True,
    }
    with sqlite3.connect(state / "huggler.sqlite3") as db:
        messages = db.execute("SELECT text, run_id FROM message WHERE role='user' ORDER BY rowid").fetchall()
        assert [text for text, _ in messages] == [
            "Shortcut check\nSecond line", question_prompt, "Edited follow-up", "Send this first",
            "Delete this follow-up", "Steer from queue", "Steer from queue",
            question_prompt, "Steered follow-up", "Steered by shortcut",
        ]
        assert messages[1][1] != messages[2][1]
        assert messages[6][1] == messages[1][1]
        assert messages[7][1] == messages[8][1] == messages[9][1]
        for index in (4, 5):
            assert db.execute(
                "SELECT status, started_at_ms FROM run WHERE id=?", (messages[index][1],),
            ).fetchone() == ("interrupted", None)
    # Preferences from older installs may omit the notification setting.
    del saved["agentNotifications"]
    prefs.write_text(json.dumps(saved))
    run_window(executable, state, [
        {"absent": notification},
        {"click": "Message"}, {"type": "After relaunch"}, {"key": "enter"}, {"type": "Second line"},
        {"key": "cmd-enter"}, {"see": "You/After relaunch\nSecond line"},
        {"see": "Codex/reply After relaunch\nSecond line"}, {"absent": notification},
        {"resize": [1120, 860]}, *general, {"click": "Agent notifications"},
    ], env)
    assert json.loads(prefs.read_text())["agentNotifications"] is False


def check_generated_titles(executable, state, env):
    env = dict(env, BEAR_GENERATE_TITLES="0",
               HUGGLER_CODEX=str(ROOT / "tests/fixtures/context-provider.py"))
    toggle_titles = [
        {"key": "cmd-,"}, {"click": "General"}, {"click": "Generate conversation titles"},
        {"click": "Back to Settings"}, {"click": "Back to workspace"},
    ]
    prefs = state / "preferences.json"
    run_window(executable, state, [
        {"resize": [640, 440]}, *toggle_titles,
    ], env)
    assert json.loads(prefs.read_text())["generateConversationTitles"] is True
    run_window(executable, state, [
        {"resize": [1120, 740]},
        {"click": "First message"}, {"type": "Please investigate why the upload stalls."},
        {"click": "Send first message"}, {"see": "thread/Upload stall investigation"},
        {"contains": "Codex/reply"},
        {"key": "cmd-n"}, {"click": "First message"}, {"type": "Keep my chosen conversation title."},
        {"key": "cmd-shift-n"}, {"click": "Conversation name"}, {"type": "My title"},
        {"click": "Send first message"}, {"see": "thread/My title"}, {"contains": "Codex/reply"},
    ], env)
    run_window(executable, state, [
        *toggle_titles,
        {"key": "cmd-n"}, {"click": "First message"}, {"type": "Please investigate why the upload stalls."},
        {"click": "Send first message"}, {"see": "thread/Investigate why the upload stalls"},
        {"contains": "Codex/reply"},
    ], dict(env, BEAR_GENERATE_TITLES="1"))
    assert json.loads(prefs.read_text())["generateConversationTitles"] is False
    with sqlite3.connect(state / "huggler.sqlite3") as db:
        assert db.execute("SELECT name FROM thread ORDER BY rowid").fetchall() == [
            ("Upload stall investigation",), ("My title",), ("Investigate why the upload stalls",),
        ]
    frames = (json.loads(line) for log in state.rglob("frames.ndjson")
              for line in log.read_text().splitlines())
    assert sum((frame.get("params", {}).get("outputSchema") or {}).get("required") == ["title"]
               for frame in frames) == 1


def check_worktrees(executable, state, env):
    run_window(executable, state, [
        {"resize": [640, 440]}, {"key": "cmd-,"}, {"center_x": ["Appearance", 320]},
        {"absent": "Done"}, {"same_line": ["Show conversations", "Back to workspace"]},
        *({"right_of": [f"settings-chevron/{name}", f"settings-summary/{name}"]}
          for name in ("Appearance", "Providers", "Worktrees")),
        {"resize": [1120, 740]}, {"click": "Worktrees"}, {"resize": [640, 440]},
        {"same_line": ["Show conversations", "Back to Settings"]},
        {"see": "automatic-cleanup/Off"}, {"click": "Clean up worktrees now"},
        {"see": "No unused worktrees found."}, {"click": "automatic-cleanup/On"},
        {"click": "Back to Settings"}, {"see": "Providers"}, {"click": "Back to workspace"},
    ], env)
    assert json.loads((state / "preferences.json").read_text())["automaticWorktreeCleanup"] is True

    checkout = state / "checkout"
    subprocess.run(["git", "init", "-qb", "main", checkout], check=True)
    (checkout / "tracked.txt").write_text("Original content")
    subprocess.run(["git", "-C", checkout, "add", "tracked.txt"], check=True)
    subprocess.run([
        "git", "-C", checkout, "-c", "user.name=Fixture", "-c", "user.email=fixture@example.com",
        "-c", "commit.gpgsign=false", "-c", "core.hooksPath=/dev/null",
        "commit", "-qm", "Initial commit",
    ], check=True)
    env = dict(env, HUGGLER_CODEX=str(ROOT / "tests/fixtures/context-provider.py"))
    run_window(executable, state, launch_thread(checkout, "Worktree check", branch="worktree-check"), env)
    with sqlite3.connect(state / "huggler.sqlite3") as db:
        path, project = db.execute(
            "SELECT p.root, p.id FROM allocated_workspace a JOIN project p ON p.id = a.project"
        ).fetchone()

    open_worktrees = [{"key": "cmd-,"}, {"click": "Worktrees"}]
    finder = f"Open in Finder/{path}"
    remove = f"Remove worktree/{path}"
    status = f"Worktree status/{path}/"
    run_window(executable, state, [
        *open_worktrees, {"see": finder}, {"see": status + "Used by 1 conversation"}, {"absent": remove},
    ], env)

    # An archived owner still protects files on disk without counting as active.
    with sqlite3.connect(state / "huggler.sqlite3") as db:
        db.execute("UPDATE thread SET settled=1 WHERE project=?", (project,))
    run_window(executable, state, [
        *open_worktrees, {"see": finder}, {"see": status + "Archived · Worktree kept on disk"},
        {"absent": status + "Used by 1 conversation"}, {"absent": remove},
    ], env)

    # Keep startup cleanup from racing the manual removal checks below.
    preferences = state / "preferences.json"
    preferences.write_text(json.dumps({**json.loads(preferences.read_text()), "automaticWorktreeCleanup": False}))

    # Set up an unused allocation while Bear is closed.
    with sqlite3.connect(state / "huggler.sqlite3") as db:
        db.execute("DELETE FROM event WHERE thread_id IN (SELECT id FROM thread WHERE project=?)", (project,))
        db.execute("DELETE FROM thread WHERE project=?", (project,))
    worktree = Path(path)
    (worktree / "frames.ndjson").unlink(missing_ok=True)
    note = worktree / "local-note.txt"
    note.write_text("Keep local work")
    run_window(executable, state, [
        *open_worktrees, {"see": finder},
        {"next_prompt_answer": 1}, {"click": remove}, {"contains": f"Could not remove {path}."},
    ], env)
    assert note.read_text() == "Keep local work"

    note.unlink()
    tracked = worktree / "tracked.txt"
    subprocess.run(["git", "-C", worktree, "update-index", "--assume-unchanged", "tracked.txt"], check=True)
    tracked.write_text("Hidden local work")
    run_window(executable, state, [
        *open_worktrees, {"see": finder},
        {"next_prompt_answer": 1}, {"click": remove}, {"contains": "tracked files hidden from Git status"},
    ], env)
    assert tracked.read_text() == "Hidden local work"
    tracked.write_text("Original content")
    subprocess.run(["git", "-C", worktree, "update-index", "--no-assume-unchanged", "tracked.txt"], check=True)

    run_window(executable, state, [
        *open_worktrees, {"see": finder},
        {"next_prompt_answer": 0}, {"click": remove}, {"see": finder},
        {"next_prompt_answer": 1}, {"click": remove}, {"see": "Worktree removed."}, {"absent": finder},
    ], env)
    assert not worktree.exists()


def check_projects(executable, root, env):
    root.mkdir()
    root = root.resolve()
    state = root / "state"
    first, second, local = (root / name for name in ("atlas", "beacon ", "local "))
    api, docs, desktop = (root / name for name in ("api", "docs", "desktop"))
    for checkout in (first, second, local, api, docs, desktop):
        subprocess.run(["git", "init", "-qb", "main", checkout], check=True)
    for checkout in (first, api, desktop):
        (checkout / "tracked.txt").write_text(checkout.name)
        subprocess.run(["git", "-C", checkout, "add", "tracked.txt"], check=True)
        subprocess.run([
            "git", "-C", checkout, "-c", "user.name=Fixture", "-c", "user.email=fixture@example.org",
            "commit", "-qm", "Initial checkout",
        ], check=True)
    nested = first / "nested"
    nested.mkdir()
    env = dict(env, HUGGLER_CODEX=str(ROOT / "tests/fixtures/context-provider.py"))
    run_window(executable, state, [
        {"above": ["Choose project", "First message"]},
        {"click": "Choose project"}, {"click": "Add project"},
        {"click": "Project name"}, {"type": "atlas"}, {"click": "Create project"},
        {"next_file_selection": [str(nested), str(api), str(first)]}, {"click": "Attach repositories/atlas"},
        {"next_file_selection": [str(desktop), str(api)]}, {"click": "Attach repositories/atlas"},
        {"click": "Rename project/atlas"}, {"key": "cmd-a"}, {"type": "Atlas App"}, {"key": "enter"},
        {"click": "Back to Projects"}, {"click": "Add project"}, {"click": "Project name"},
        {"type": "beacon"}, {"click": "Create project"},
        {"next_file_selection": [str(second)]}, {"click": "Attach repositories/beacon"},
        {"click": "Back to Projects"}, {"click": "Project details/Atlas App"},
        {"next_file_selection": [str(docs), str(second)]},
        {"click": "Attach repositories/Atlas App"},
        {"contains": "already belongs to beacon"},
        {"absent": f"Detach repository/{docs}"},
        {"next_file_selection": [str(docs)]}, {"click": "Attach repositories/Atlas App"},
        {"see": f"Detach repository/{docs}"},
        {"click": f"Detach repository/{docs}"}, {"absent": f"Detach repository/{docs}"},
    ], env)
    projects = json.loads((state / "preferences.json").read_text())["projects"]
    assert [(project["name"], project["repositories"]) for project in projects] == [
        ("Atlas App", [str(first), str(api), str(desktop)]),
        ("beacon", [str(second)]),
    ]
    assert docs.is_dir()

    run_window(executable, state, [
        {"resize": [640, 440]}, {"click": "Choose project"}, {"see": "project/Atlas App"},
        {"type": "BEACON"}, {"absent": "project/Atlas App"}, {"see": "project/beacon"}, {"key": "enter"},
        {"absent": "project/beacon"}, {"click": "First message"}, {"type": "Reuse Beacon"},
        {"click": "Send first message"}, {"see": "Codex/reply Reuse Beacon"},
        {"key": "cmd-shift-n"}, {"click": "Choose project"}, {"type": "desktop"},
        {"click": "project/Atlas App"}, {"see": "New worktree for each repository"},
        {"click": "Conversation name"}, {"type": "Reuse Atlas"},
        {"click": "Back to message"}, {"click": "First message"}, {"type": "Inspect @api/tracked"},
        {"see": "suggestion/tracked.txt"}, {"key": "enter"}, {"click": "Send first message"},
        {"contains": "Codex/reply"},
        {"key": "cmd-shift-n"}, {"next_file_selection": [str(first)]}, {"click": "Browse"},
        {"see": "Choose workspace"}, {"click": "Choose workspace"}, {"click": "Current checkout"},
        {"click": "Conversation name"}, {"type": "Atlas checkout only"},
        {"click": "Open conversation"}, {"see": "Ready/Atlas checkout only/New conversation"},
        {"key": "cmd-shift-n"}, {"next_file_selection": [str(local)]}, {"click": "Browse"},
        {"see": "Choose workspace"}, {"click": "Conversation name"}, {"type": "One-time checkout"},
        {"click": "Open conversation"}, {"see": "Ready/One-time checkout/New conversation"},
    ], env)
    with sqlite3.connect(state / "huggler.sqlite3") as db:
        roots = dict(db.execute("SELECT thread.name, project.root FROM thread JOIN project ON thread.project = project.id"))
        workspace = Path(roots.pop("Reuse Atlas"))
        assert roots == {
            "Reuse Beacon": str(second), "Atlas checkout only": str(first), "One-time checkout": str(local),
        }
    for source in (first, api, desktop):
        checkout = workspace / source.name
        assert (checkout / "tracked.txt").read_text() == source.name
        listing = subprocess.check_output(["git", "-C", source, "worktree", "list", "--porcelain"], text=True)
        assert f"worktree {checkout}" in listing.splitlines()
    frames = [json.loads(line) for line in (workspace / "frames.ndjson").read_text().splitlines()]
    assert any(frame.get("method") == "thread/start" and frame["params"]["cwd"] == str(workspace) for frame in frames)
    assert any(
        frame.get("method") == "turn/start" and "[tracked.txt](api/tracked.txt)" in json.dumps(frame["params"])
        for frame in frames
    )
    (workspace / "atlas/tracked.txt").write_text("atlas edited\n")
    (workspace / "api/tracked.txt").write_text("api edited\n")
    (workspace / "desktop/committed.txt").write_text("desktop committed\n")
    subprocess.run(["git", "-C", workspace / "desktop", "add", "committed.txt"], check=True)
    subprocess.run([
        "git", "-C", workspace / "desktop", "-c", "user.name=Fixture", "-c", "user.email=fixture@example.org",
        "commit", "-qm", "Commit in detached worktree",
    ], check=True)
    run_window(executable, state, [
        {"resize": [1120, 740]}, {"click": "thread/Reuse Atlas"}, {"click": "Changes tab"},
        {"see": "Changed/atlas/tracked.txt"}, {"see": "Changed/api/tracked.txt"},
        {"see": "Changed/desktop/committed.txt"},
        {"click": "Changed/api/tracked.txt"}, {"see": "Diff line/+api edited"},
        {"click": "Chat tab"}, {"hover": "Changed/api/tracked.txt"}, {"click": "Revert/api/tracked.txt"},
        {"click": "Confirm file revert"}, {"absent": "Changed/api/tracked.txt"},
        {"see": "Changed/atlas/tracked.txt"},
    ], env)
    assert (workspace / "api/tracked.txt").read_text() == "api"
    assert (workspace / "atlas/tracked.txt").read_text() == "atlas edited\n"
    assert first.is_dir()
    lifecycle = root / "lifecycle"
    run_window(executable, lifecycle, [
        {"click": "Open projects"}, {"click": "Add project"}, {"click": "Project name"},
        {"type": "Research"}, {"click": "Create project"}, {"click": "New conversation"},
        {"click": "First message"}, {"type": "Scratch research"}, {"click": "Send first message"},
        {"see": "Codex/reply Scratch research"},
        {"click": "Open projects"}, {"click": "Project details/Research"}, {"click": "New conversation"},
        {"click": "First message"}, {"type": "Pending research"}, {"click": "Save to Backlog"},
        {"see": "Draft card/Pending research"},
        {"click": "Open projects"}, {"click": "Project details/Research"}, {"see": "Project conversation/Scratch research"},
        {"click": "Archive project"}, {"absent": "Project details/Research"},
        {"absent": "thread/Scratch research"}, {"see": "Archived projects"},
    ], env)
    with sqlite3.connect(lifecycle / "huggler.sqlite3") as db:
        assert db.execute("SELECT name FROM thread").fetchall() == [("Scratch research",)]
        scratch = Path(db.execute("SELECT root FROM project WHERE id IN (SELECT project FROM thread)").fetchone()[0])
    scratch_file = scratch / "research.txt"
    scratch_file.write_text("Project-owned content")
    project, = json.loads((lifecycle / "preferences.json").read_text())["projects"]
    assert project["archived"] and "repositories" not in project
    assert len(list((lifecycle / "backlog").glob("*.draft"))) == 1
    run_window(executable, lifecycle, [
        {"click": "Choose project"}, {"absent": "project/Research"}, {"key": "escape"},
        {"click": "Backlog"}, {"absent": "Draft card/Pending research"},
        {"click": "Open projects"}, {"click": "Archived projects"}, {"click": "Project details/Research"},
        {"click": "Restore project"}, {"see": "thread/Scratch research"},
        {"click": "Backlog"}, {"see": "Draft card/Pending research"},
        {"click": "Open projects"}, {"click": "Project details/Research"},
        {"next_prompt_answer": 0}, {"click": "Delete project"}, {"see": "thread/Scratch research"},
        {"next_prompt_answer": 1}, {"click": "Delete project"},
        {"absent": "Project details/Research"}, {"absent": "thread/Scratch research"},
    ], env)
    with sqlite3.connect(lifecycle / "huggler.sqlite3") as db:
        assert db.execute("SELECT count(*) FROM thread").fetchone() == (0,)
        assert db.execute("SELECT count(*) FROM message").fetchone() == (0,)
    assert not list((lifecycle / "backlog").glob("*.draft"))
    assert not scratch.exists()
    preferences = json.loads((lifecycle / "preferences.json").read_text())
    assert "projects" not in preferences and "threadProjects" not in preferences

    legacy = root / "legacy-project"
    run_window(executable, legacy, launch_thread(first, "Legacy conversation", current=True), env)
    legacy_pref_file = legacy / "preferences.json"
    legacy_preferences = json.loads(legacy_pref_file.read_text()) if legacy_pref_file.exists() else {}
    legacy_preferences["projects"] = [{"name": "Legacy", "root": str(first), "archived": True}]
    legacy_pref_file.write_text(json.dumps(legacy_preferences))
    run_window(executable, legacy, [
        {"see": "First message"}, {"absent": "thread/Legacy conversation"},
        {"click": "Open projects"}, {"click": "Archived projects"}, {"click": "Project details/Legacy"},
        {"click": "Restore project"}, {"click": f"Detach repository/{first}"},
        {"absent": f"Detach repository/{first}"}, {"see": "Project conversation/Legacy conversation"},
    ], env)
    legacy_preferences = json.loads(legacy_pref_file.read_text())
    legacy_project, = legacy_preferences["projects"]
    assert "repositories" not in legacy_project and "legacy_checkout_membership" not in legacy_project
    assert list(legacy_preferences["threadProjects"].values()) == [str(first)]


def check_provider_setup(executable, root, env):
    state = root / "provider-setup"
    codex = root / "test-codex"
    codex.write_text("""#!/bin/sh
set -eu
if test "$*" = '--version'; then
    printf 'codex-cli %s\n' "${FIXTURE_CODEX_VERSION:-0.169.0}"
    exit 0
fi
test "$*" = 'login status'
# The composer startup check and the Providers page both see a signed-out account.
if test -f "$HOME/status-checked-in-settings"; then
    echo 'Logged in using ChatGPT' >&2
else
    if test -f "$HOME/status-checked"; then
        touch "$HOME/status-checked-in-settings"
    fi
    touch "$HOME/status-checked"
    echo 'Not logged in' >&2
    exit 1
fi
""")
    codex.chmod(0o755)
    run_window(executable, state, [
        {"resize": [640, 440]},
        {"click": "model-automatic"}, {"see": "model-status/Connect a provider in Settings."},
        {"absent": "provider/Codex"}, {"see": "Edit"}, {"key": "escape"},
        {"key": "cmd-,"}, {"see": "Appearance"}, {"see": "Providers"},
        {"absent": "provider/codex"}, {"absent": "Dark"},
        {"click": "Providers"}, {"right_of": ["Add provider", "provider/codex"]},
        {"absent": "provider/claudeAgent"},
        {"min_height": ["provider/codex", 64]}, {"max_height": ["provider/codex", 80]},
        {"above": ["provider/codex", "Provider title"]},
        {"absent": "CLI executable"},
        {"see": "Sign-in needed"}, {"see": "v0.169.0"}, {"absent": "Update to v0.170.0"},
        {"above": ["Back to Settings", "v0.169.0"]}, {"above": ["Back to Settings", "Refresh setup"]},
        {"above": ["Back to Settings", "Provider title"]}, {"above": ["Provider title", "provider-status-message"]},
        {"see": "Copy sign-in command"}, {"see": "Advanced settings"}, {"absent": "CLI executable"},
        {"absent": "API key"}, {"absent": "Sign in with ChatGPT"},
        {"click": "Refresh setup"}, {"see": "Connected"},
        {"right_of": ["v0.169.0", "Provider title"]}, {"right_of": ["Connected", "v0.169.0"]},
        {"above": ["Provider title", "Models"]},
        {"absent": "provider-status-message"},
        {"absent": "Copy sign-in command"}, {"absent": "Codex sign-in guide"},
        {"click": "Add provider"}, {"see": "Choose a provider"}, {"absent": "Provider title"},
        {"see": "provider-card-status/claudeAgent/Installation needed"},
        {"see": "provider/codex"}, {"click": "provider/claudeAgent"},
        {"absent": "provider/claudeAgent"}, {"absent": "Choose a provider"},
        {"absent": "provider-status-message"}, {"absent": "Copy sign-in command"},
        {"above": ["Provider title", "Installation guide"]},
        {"see": "Installation guide"}, {"absent": "Models"}, {"absent": "Environment"}, {"absent": "Advanced settings"},
        {"absent": "Refresh setup"}, {"absent": "CLI executable"},
        {"click": "Custom executable"}, {"see": "CLI executable"}, {"absent": "Save path"},
        {"click": "provider/codex"}, {"see": "Connected"}, {"absent": "CLI executable"},
        {"click": "Back to Settings"},
        {"see": "Appearance"}, {"absent": "provider/codex"}, {"click": "Back to workspace"},
    ], dict(env, HUGGLER_CODEX=str(codex)))
    assert (Path(env["HOME"]) / "status-checked").exists()
    managed = state / "providers/codex/bin/codex"
    managed.parent.mkdir(parents=True)
    managed.write_bytes(codex.read_bytes())
    managed.chmod(0o755)
    prefs = state / "preferences.json"
    prefs.write_text(json.dumps({"codexExecutable": str(managed)}))
    run_window(executable, state, [
        {"key": "cmd-,"}, {"click": "Providers"}, {"absent": "provider/codex"},
        {"click": "Add provider"}, {"click": "provider/codex"}, {"see": "Install Codex"},
        {"click": "Back to Settings"},
    ], env)
    managed.with_name("codex-code-mode-host").write_bytes(codex.read_bytes())
    managed.with_name("codex-code-mode-host").chmod(0o755)
    run_window(executable, state, [
        {"resize": [640, 440]}, {"key": "cmd-,"}, {"click": "Providers"}, {"click": "provider/codex"},
        {"above": ["Back to Settings", "v0.169.0"]}, {"right_of": ["v0.169.0", "Provider title"]},
        {"right_of": ["Update to v0.170.0", "v0.169.0"]}, {"absent": "Connected"},
        {"above": ["Back to Settings", "Reset to defaults"]},
        {"click": "Back to Settings"},
    ], env)
    run_window(executable, state, [
        {"key": "cmd-,"}, {"click": "Providers"}, {"click": "provider/codex"},
        {"right_of": ["Connected", "v0.170.0"]}, {"absent": "Update to v0.170.0"}, {"click": "Back to Settings"},
    ], dict(env, FIXTURE_CODEX_VERSION="0.170.0"))

    # Block the provider directory so installation fails before any download.
    broken = root / "provider-install-error"
    broken.mkdir()
    (broken / "providers").touch()
    (broken / "preferences.json").write_text(json.dumps({
        "codexExecutable": str(broken / "providers/codex/bin/codex"),
    }))
    error = "provider-setup-error/Could not open the provider folder."
    run_window(executable, broken, [
        {"key": "cmd-,"}, {"click": "Providers"}, {"click": "Add provider"}, {"click": "provider/codex"},
        {"click": "Install Codex"}, {"see": "Setup failed"},
        {"right_of": ["Setup failed", "Provider title"]},
        {"above": ["Provider title", error]}, {"above": [error, "Install Codex"]},
        {"click": "Back to Settings"},
    ], env)


def check_model_refresh(executable, root, fixture, env):
    state = root / "model-refresh"
    codex = root / "codex-refresh-fixture"
    codex.write_text("""#!/bin/sh
case "$*" in
    'login status') echo 'Logged in using ChatGPT' >&2; exit 0;;
    '--version') echo 'codex-cli 0.170.0'; exit 0;;
esac
if test -f model-list-requested; then
    touch empty-model-list
else
    touch model-list-requested
fi
exec "$MODEL_FIXTURE" "$@"
""")
    codex.chmod(0o755)
    run_window(executable, state, [
        {"key": "cmd-,"}, {"click": "Providers"}, {"click": "provider/codex"},
        {"see": "Connected"}, {"see": "model-enabled/fixture-fast"},
        {"absent": "Refresh models"}, {"click": "Refresh setup"},
        {"see": "Connected"}, {"see": "No models"},
        {"absent": "model-enabled/fixture-fast"}, {"absent": "Refresh models"},
        {"click": "Back to Settings"},
    ], dict(env, HUGGLER_CODEX=str(codex), MODEL_FIXTURE=str(fixture)))


def check_models_and_runtime(executable, root, checkout, fixture, env):
    state = root / "models-and-runtime"
    home = root / "codex config"
    home.mkdir()
    codex = root / "codex-model-fixture"
    codex.write_text("""#!/bin/sh
if test "$*" = 'login status'; then
    echo 'Logged in using ChatGPT' >&2
    exit 0
fi
if test "$#" -gt 1 && test "$1" = '--profile'; then
    test "$2" = 'fixture profile' || exit 2
    test "$CODEX_HOME" = "$EXPECTED_CODEX_HOME" || exit 2
    touch "$CODEX_HOME/received-runtime-options"
fi
if test "${FIXTURE_PROVIDER_VARIABLE-}" = 'value with spaces=1'; then
    touch "$EXPECTED_CODEX_HOME/received-environment"
fi
exec "$MODEL_FIXTURE" "$@"
""")
    codex.chmod(0o755)
    env = dict(env, HUGGLER_CODEX=str(codex), MODEL_FIXTURE=str(fixture), EXPECTED_CODEX_HOME=str(home))
    open_provider = [
        {"key": "cmd-,"}, {"click": "Providers"}, {"click": "provider/codex"},
        {"see": "model-enabled/fixture-fast"}, {"see": "model-enabled/fixture-deep"},
    ]
    run_window(executable, state, [
        *launch_thread(checkout, "Models check"),
        {"click": "model-automatic"},
        {"above": ["model-option/fixture-fast", "model-option/fixture-deep"]},
        {"key": "escape"},
        *open_provider,
        {"absent": "Launch arguments"}, {"absent": "CLI executable"},
        {"click": "Models"}, {"absent": "model-enabled/fixture-fast"}, {"click": "Models"},
        {"above": ["model-enabled/fixture-fast", "model-enabled/fixture-deep"]},
        {"click": "model-up/fixture-deep"},
        {"above": ["model-enabled/fixture-deep", "model-enabled/fixture-fast"]},
        {"click": "model-enabled/fixture-deep"}, {"absent": "model-up/fixture-deep"},
        {"click": "Back to Settings"}, {"click": "Back to workspace"}, {"click": "model-automatic"},
        {"see": "model-option/fixture-fast"}, {"absent": "model-option/fixture-deep"},
        {"key": "escape"},
    ], env)
    run_window(executable, state, [
        {"resize": [1120, 840]},
        *open_provider,
        {"absent": "model-up/fixture-deep"}, {"click": "model-enabled/fixture-deep"},
        {"above": ["model-enabled/fixture-deep", "model-enabled/fixture-fast"]},
        {"click": "Advanced settings"}, {"click": "Codex config directory"}, {"type": str(home)},
        {"click": "Launch arguments"}, {"type": "--profile 'fixture profile'"},
        {"click": "Save runtime settings"}, {"click": "Advanced settings"},
        {"click": "Environment"}, {"click": "Add variable"},
        {"click": "variable-value/0"}, {"type": "value with spaces=1"},
        {"click": "Back to Settings"},
        {"see": "settings-error/Start variable names with a letter or underscore and use only letters, numbers, and underscores."},
        {"key": "cmd-n"}, {"see": "variable-name/0"},
        {"click": "variable-name/0"}, {"type": "FIXTURE_PROVIDER_VARIABLE"},
        {"click": "thread/Models check"},
        {"click": "model-automatic"},
        {"above": ["model-option/fixture-deep", "model-option/fixture-fast"]},
        {"key": "escape"},
    ], env)
    prefs = state / "preferences.json"
    preferences = json.loads(prefs.read_text())
    assert preferences["runtimeOverrides"]["codex"] == {"home": str(home), "args": ["--profile", "fixture profile"]}
    assert preferences["providerEnvironment"] == {"codex": {"FIXTURE_PROVIDER_VARIABLE": "value with spaces=1"}}
    assert stat.S_IMODE(prefs.stat().st_mode) == 0o600
    assert not (home / "received-environment").exists()
    run_window(executable, state, [
        *open_provider, {"click": "Environment"}, {"see": "environment-variable/FIXTURE_PROVIDER_VARIABLE"},
        {"click": "Edit variables"}, {"click": "remove-variable/0"}, {"click": "Cancel variable changes"},
        {"see": "environment-variable/FIXTURE_PROVIDER_VARIABLE"}, {"click": "Back to Settings"},
    ], env)
    assert (home / "received-runtime-options").is_file()
    assert (home / "received-environment").is_file()
    run_window(executable, state, [
        *open_provider, {"above": ["model-enabled/fixture-deep", "model-enabled/fixture-fast"]},
        {"click": "Environment"}, {"see": "environment-variable/FIXTURE_PROVIDER_VARIABLE"},
        {"click": "Reset to defaults"}, {"click": "Cancel reset"},
        {"above": ["model-enabled/fixture-deep", "model-enabled/fixture-fast"]},
        {"click": "Reset to defaults"}, {"click": "Restore defaults"},
        {"above": ["model-enabled/fixture-fast", "model-enabled/fixture-deep"]},
        {"absent": "environment-variable/FIXTURE_PROVIDER_VARIABLE"}, {"click": "Back to Settings"},
    ], env)
    assert json.loads((state / "preferences.json").read_text()) == {
        "appearance": "system", "agentNotifications": True, "codexExecutable": None,
        "automaticWorktreeCleanup": False,
        "autoSettleMergedPrs": True,
    }


def check(executable):
    with tempfile.TemporaryDirectory(prefix="huggler settings ") as directory:
        root = Path(directory)
        checkout, state = root / "checkout", root / "state"
        subprocess.run(["git", "init", "-q", checkout], check=True)
        # Model discovery writes the fixture's protocol log in the checkout.
        with (checkout / ".git/info/exclude").open("a") as exclude:
            exclude.write("\n/frames.ndjson\n")
        env = dict(isolated_env(root), HUGGLER_CLAUDE_ACP=str(root / "missing-claude-agent"))
        check_app_updates(executable, root / "updates", env)
        check_general(executable, root / "general", env)
        check_generated_titles(executable, root / "generated-titles", env)
        check_worktrees(executable, root / "worktrees", env)
        check_projects(executable, root / "projects", env)
        check_provider_setup(executable, root, env)
        fixture = ROOT / "tests/fixtures/context-provider.py"
        check_model_refresh(executable, root, fixture, env)
        prefs = state / "preferences.json"
        state.mkdir()
        prefs.write_text(json.dumps({"codexExecutable": str(state / "providers/codex/bin/codex")}))
        run_window(executable, state, [
            *launch_thread(checkout, "Original"),
            {"key": "cmd-n"}, {"key": "cmd-shift-n"}, {"click": "Conversation name"}, {"type": "After setup"},
            {"key": "cmd-,"}, {"click": "Appearance"}, {"absent": "provider/codex"},
            {"click": "Dark"}, {"click": "Back to Settings"}, {"absent": "Dark"},
            {"click": "Providers"}, {"absent": "CLI executable"},
            {"see": "No providers detected"}, {"absent": "provider/codex"}, {"absent": "provider/claudeAgent"},
            {"click": "Add provider"}, {"see": "Choose a provider"}, {"see": "provider/claudeAgent"},
            {"click": "provider/codex"}, {"see": "Install Codex"},
            {"absent": "Models"}, {"absent": "Advanced settings"}, {"absent": "CLI executable"},
            {"click": "Custom executable"}, {"click": "CLI executable"}, {"key": "cmd-a"}, {"type": "relative/path"}, {"click": "Save path"},
            {"see": "settings-error/Enter the full path to the executable."},
            {"click": "Add provider"}, {"see": "CLI executable"}, {"see": "Install Codex"},
            {"click": "CLI executable"}, {"key": "cmd-a"}, {"type": str(fixture)},
            {"click": "Add provider"}, {"click": "provider/claudeAgent"},
            {"see": "Installation guide"}, {"absent": "CLI executable"},
            {"click": "Back to Settings"}, {"click": "Back to workspace"},
            {"click": "model-automatic"}, {"absent": "provider/Claude Agent"},
            {"see": "Edit"}, {"key": "escape"},
            {"click": "Open conversation"}, {"see": "status/Ready"},
        ], env)
        saved = {
            "appearance": "dark", "agentNotifications": True, "codexExecutable": str(fixture),
            "automaticWorktreeCleanup": False,
            "autoSettleMergedPrs": True,
        }
        actual = json.loads(prefs.read_text())
        assert actual == saved, actual
        prefs.write_text(json.dumps(dict(saved, provider="claudeAgent")))
        # Hold checkout discovery until Settings saves a new appearance. This
        # makes navigation during launch deterministic even on fast filesystems.
        git = root / "git"
        git.write_text("""#!/bin/sh
case "$*" in
  *'rev-parse --show-toplevel')
    for i in $(seq 1 200); do
      grep -q '"light"' "$HUGGLER_STATE_DIR/preferences.json" && break
      sleep 0.1
    done
    grep -q '"light"' "$HUGGLER_STATE_DIR/preferences.json" || exit 1
    ;;
esac
exec /usr/bin/git "$@"
""")
        git.chmod(0o755)
        run_window(executable, state, [
            {"resize": [640, 440]}, {"see": "Hide conversations"}, {"key": "cmd-n"},
            {"key": "cmd-shift-n"}, {"click": "Git checkout"}, {"key": "cmd-a"}, {"type": str(checkout)},
            {"click": "Conversation name"}, {"type": "After restart"},
            {"click": "Open conversation"}, {"key": "cmd-,"}, {"see": "Show conversations"},
            {"click": "Appearance"}, {"click": "Light"},
            {"resize": [1120, 740]},
            {"see": "thread/After restart"}, {"click": "Back to Settings"}, {"click": "Back to workspace"}, {"resize": [640, 440]}, {"see": "status/Ready"},
            {"see": "thread/After restart"},
            {"click": "Settings"}, {"resize": [1120, 740]}, {"click": "Appearance"}, {"click": "Dark"}, {"click": "Back to Settings"}, {"click": "Back to workspace"},
            {"key": "cmd-n"}, {"key": "cmd-shift-n"}, {"click": "Conversation name"}, {"type": "Background"},
            {"click": "Open conversation"}, {"click": "thread/Original"},
            {"click": "Settings"}, {"click": "Appearance"}, {"click": "Light"}, {"see": "thread/Background"}, {"click": "Back to Settings"}, {"click": "Back to workspace"},
            {"click": "Message"}, {"type": "Review my draft"},
            {"click": "Settings"}, {"click": "Back to workspace"},
            {"click": "Changes tab"}, {"see": "All changes"},
            {"click": "Hide changes"}, {"absent": "Changes tab"}, {"click": "Send"},
            {"see": "Codex/reply Review my draft"},
        ], dict(env, PATH=f"{root}:{env['PATH']}"))
        with sqlite3.connect(state / "huggler.sqlite3") as db:
            assert dict(db.execute("SELECT name,provider_instance FROM thread")) == {
                "Original": "codex", "After setup": "codex", "After restart": "codex",
                "Background": "codex",
            }
            selected = (state / "selected-thread").read_text()
            assert db.execute("SELECT name FROM thread WHERE id=?", (selected,)).fetchone() == ("Original",)
        # A process-level override wins over the saved executable.
        run_window(executable, state, [
            {"key": "cmd-,"}, {"click": "Providers"}, {"click": "Add provider"}, {"click": "provider/codex"},
            {"click": "Custom executable"}, {"see": "CLI executable"}, {"absent": "Save path"},
            {"click": "Back to Settings"}, {"click": "Back to workspace"}, {"click": "Message"}, {"type": "Check override"}, {"click": "Send"},
            {"see": "status/Failed"},
        ], dict(env, HUGGLER_CODEX=str(root / "missing")))
        run_window(executable, state, [
            {"key": "cmd-,"}, {"click": "Appearance"}, {"click": "System"},
            {"click": "Back to Settings"}, {"click": "Providers"}, {"click": "provider/codex"},
            {"click": "Advanced settings"}, {"click": "CLI executable"},
            {"key": "cmd-a"}, {"key": "backspace"}, {"click": "Add provider"}, {"click": "provider/claudeAgent"},
            {"see": "provider/codex"}, {"click": "Back to Settings"}, {"click": "Back to workspace"}, {"see": "Message"},
        ], env)
        assert json.loads(prefs.read_text()) == {
            "appearance": "system", "agentNotifications": True, "codexExecutable": None,
            "automaticWorktreeCleanup": False,
            "autoSettleMergedPrs": True,
        }
        claude_env = {key: value for key, value in env.items() if key != "HUGGLER_CLAUDE_ACP"}
        claude = root / "claude"
        claude.write_text('#!/bin/sh\ntest "$*" = "auth status --json" && echo \'{"loggedIn":true}\'\n')
        claude.chmod(0o755)
        open_claude = [{"key": "cmd-,"}, {"click": "Providers"}, {"click": "provider/claudeAgent"}]
        prefs.write_text(json.dumps(dict(json.loads(prefs.read_text()), claudeAgentExecutable=env["HUGGLER_CLAUDE_ACP"])))
        run_window(executable, state, [
            {"key": "cmd-,"}, {"click": "Providers"}, {"absent": "provider/claudeAgent"},
            {"click": "Add provider"}, {"click": "provider/claudeAgent"}, {"see": "Installation guide"},
            {"click": "Custom executable"}, {"click": "CLI executable"}, {"key": "cmd-a"}, {"type": str(claude)}, {"click": "Save path"}, {"click": "Back to Settings"},
        ], claude_env)
        assert json.loads(prefs.read_text())["claudeAgentExecutable"] == str(claude)
        run_window(executable, state, [
            *open_claude, {"see": "Connected"}, {"see": "Models"}, {"see": "Advanced settings"},
            {"absent": "Custom executable"}, {"right_of": ["provider/claudeAgent", "provider/codex"]},
            {"right_of": ["Add provider", "provider/claudeAgent"]},
            {"click": "Add provider"}, {"see": "Choose a provider"}, {"see": "provider/opencode"},
            {"click": "provider/claudeAgent"}, {"see": "Connected"}, {"click": "Back to Settings"},
        ], dict(claude_env, HUGGLER_CODEX=str(fixture)))
        check_models_and_runtime(executable, root, checkout, fixture, env)
    print("Native settings, shortcuts, drafts and provider persistence passed")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("executable", type=Path)
    parser.add_argument("--background-notifications", action="store_true",
                        help="check Notification Center with an authorized, bundled qualification build")
    args = parser.parse_args()
    if args.background_notifications:
        check_background_notifications(args.executable.resolve())
    else:
        check(args.executable.resolve())
