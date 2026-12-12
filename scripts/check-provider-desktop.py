#!/usr/bin/env python3
"""Exercise instance discovery in a macOS qualification build using isolated state."""
import json
import os
import shlex
from pathlib import Path
import sqlite3
import subprocess
import sys
import tempfile

from desktop_check import ROOT, isolated_env, launch_thread, run_window, send_message


def check_provider_presets(executable, tmp, env):
    state = tmp / "presets-state"
    checkout = tmp / "presets-checkout"
    subprocess.run(["git", "init", "--quiet", checkout], check=True)
    fixture = str(ROOT / "tests/fixtures/providers/replay.py")
    cursor = tmp / "Cursor CLI"
    cursor.write_text(
        '#!/bin/sh\nif [ "$*" = "--version" ]; then echo 2026.11.19-f005e9d; exit; fi\n'
        'test "$*" = "acp" || exit 2\n'
        f'exec {shlex.join([sys.executable, "-B", fixture, "cursor"])}\n'
    )
    cursor.chmod(0o755)
    fx = Path(env["HOME"]) / ".local/bin/fx"
    fx.parent.mkdir(parents=True)
    fx.write_text(
        '#!/bin/sh\nif [ "$*" = "--version" ]; then echo 0.0.13; exit; fi\n'
        'test "$*" = "acp" || exit 2\n'
        f'exec {shlex.join([sys.executable, "-B", fixture, "fx"])}\n'
    )
    fx.chmod(0o755)
    run_window(executable, state, [
        {"key": "cmd-,"}, {"click": "Providers"}, {"see": "provider/fx"},
        {"click": "Add provider"},
        *[{"see": f"provider/{key}"} for key in (
            "antigravity", "cursor", "grok", "kiro", "muse", "opencode", "pi"
        )],
        {"click": "provider/cursor"}, {"see": "Installation guide"},
        {"click": "Custom executable"}, {"click": "CLI executable"}, {"type": str(cursor)},
        {"click": "Save path"}, {"click": "Back to Settings"}, {"click": "Back to workspace"},
        {"click": "model-automatic"}, {"absent": "provider/Cursor"},
        {"absent": "provider/Antigravity"}, {"see": "provider/fx"},
        {"key": "escape"}, {"key": "cmd-,"}, {"click": "General"}, {"click": "Ask for approval"},
    ], env)
    assert json.loads((state / "preferences.json").read_text())["providerExecutables"] == {
        "cursor": str(cursor)
    }
    run_window(executable, state, [
        {"key": "cmd-,"}, {"click": "Providers"}, {"click": "provider/cursor"},
        {"see": "v2026.11.19-f005e9d"}, {"see": "model-enabled/grok-build"},
        {"click": "Back to Settings"}, {"click": "Back to workspace"}, {"key": "cmd-shift-n"}, {"click": "Git checkout"},
        {"key": "cmd-a"}, {"type": str(checkout)}, {"click": "model-automatic"},
        {"click": "provider/Cursor"}, {"click": "model-option/grok-build"},
        {"click": "Conversation name"}, {"type": "Cursor replay"}, {"click": "Open conversation"},
        {"see": "status/Ready"}, {"see": "model/grok-build"},
        *send_message("fresh"), {"click": "permission/reject_once"},
        {"see": "Ready/Cursor replay/Completed"},
    ], env)
    with sqlite3.connect(state / "huggler.sqlite3") as db:
        assert db.execute("SELECT provider_instance FROM thread").fetchall() == [("cursor",)]

    config = tmp / "override.json"
    config.write_text(json.dumps([
        {"id": "cursor", "driver": "cursor", "executable": sys.executable,
         "args": ["-B", fixture, "cursor"]},
        *[{"id": f"agent-{index}", "driver": "acpRegistry", "executable": sys.executable,
           "args": ["-B", fixture, "registry"]} for index in range(4)],
    ]))
    cursor.unlink()
    run_window(executable, state, [
        {"key": "cmd-,"}, {"click": "Providers"}, {"click": "provider/cursor"},
        {"see": "model-enabled/grok-build"}, {"click": "Advanced settings"},
        {"absent": "Save path"}, {"click": "Add provider"}, {"see": "provider/muse"},
        {"click": "Back to Settings"}, {"click": "Back to workspace"}, {"key": "cmd-n"}, {"click": "model-automatic"},
        {"see": "provider/cursor"}, {"absent": "provider/Cursor"},
    ], dict(env, HUGGLER_PROVIDERS=str(config)))


def check_models(executable, tmp, env):
    checkout = tmp.resolve() / "model-checkout"
    state = tmp / "model-state"
    subprocess.run(["git", "init", "--quiet", checkout], check=True)
    env = dict(env, HUGGLER_CODEX=str(ROOT / "tests/fixtures/context-provider.py"))
    default = "model-automatic"
    run_window(executable, state, [
        {"click": default}, {"see": "provider/available"}, {"see": "provider/Codex"},
        {"absent": "provider/Claude Agent"}, {"absent": "provider/unavailable"},
        {"key": "escape"}, {"click": "First message"},
        {"key": "cmd-shift-n"}, {"click": "Git checkout"}, {"key": "cmd-a"}, {"type": str(checkout)},
        {"see": "provider-status/Codex app-server · version unknown · login unverified · 2 models"},
        {"click": default}, {"see": "model-option/fixture-fast/name/Fixture Fast"},
        {"right_of": ["Edit", "Model search and results"]},
        {"see": "model-option/fixture-fast"}, {"type": "Fixture Deep"},
        {"absent": "model-option/fixture-fast"}, {"key": "enter"}, {"see": "model/fixture-deep"},
        {"click": "model/fixture-deep"}, {"click": "provider/available"}, {"see": default},
        {"see": "model-option/grok-build"}, {"absent": "model-option/fixture-deep"},
        {"key": "escape"}, {"click": default}, {"click": "provider/Codex"},
        {"click": "model-option/fixture-deep"}, {"click": "model/fixture-deep"},
        {"click": "Effort"}, {"click": "effort/high"}, {"click": "Fast mode off"}, {"see": "Fast mode on"},
        {"click": "Save favorite"}, {"see": "Remove favorite"},
        {"key": "escape"}, {"click": "Conversation name"}, {"type": "Models"},
        {"click": "Open conversation"}, {"see": "status/Ready"}, {"see": "model/fixture-deep"},
        *send_message("First turn"), {"see": "Ready/Models/Completed"},
        {"click": "model/fixture-deep"}, {"see": "Fast mode on"},
        {"click": "Fast mode on"}, {"see": "Fast mode off"},
        {"click": "Save favorite"}, {"see": "Remove favorite"},
        {"click": "Favorites"}, {"see": "model-favorite/fixture-deep/High · Fast"},
        {"see": "model-favorite/fixture-deep/High · Standard"}, {"click": "provider/Codex"},
        {"click": "Edit"}, {"see": "Models"}, {"see": "provider/codex"},
        {"click": "Back to workspace"}, *send_message("Standard turn"), {"see": "Codex/reply Standard turn"},
        {"see": "Ready/Models/Completed"},
        {"click": "Message"}, {"type": "Second turn"}, {"click": "model/fixture-deep"},
        {"click": "model-option/fixture-fast"}, {"see": "model/fixture-fast"},
        {"click": "model/fixture-fast"}, {"see": "Effort"}, {"absent": "Fast mode on"},
        {"absent": "Fast mode off"}, {"key": "escape"},
        {"click": "Send"}, {"see": "Codex/reply Second turn"}, {"see": "Ready/Models/Completed"},
    ], env)
    frames_path = checkout / "frames.ndjson"
    frames = [json.loads(line) for line in frames_path.read_text().splitlines()]
    assert sum(frame.get("method") == "model/list" for frame in frames) == 1
    preferences = json.loads((state / "preferences.json").read_text())
    assert "defaultModels" not in preferences
    assert [favorite["options"] for favorite in preferences["modelFavorites"]] == [
        {"effort": "high", "service_tier": "priority"},
        {"effort": "high", "service_tier": "default"},
    ]
    run_window(executable, state, [
        {"see": "model/fixture-fast"}, {"click": "model/fixture-fast"}, {"click": "Favorites"},
        {"click": "model-favorite/fixture-deep/High · Fast"}, {"click": "model/fixture-deep"},
        {"see": "Fast mode on"}, {"see": "Remove favorite"}, {"click": "Remove favorite"},
        {"click": "Favorites"}, {"absent": "model-favorite/fixture-deep/High · Fast"},
        {"see": "model-favorite/fixture-deep/High · Standard"}, {"key": "escape"},
        {"click": "model/fixture-deep"}, {"click": "model-option/fixture-fast"},
        {"see": "model/fixture-fast"}, {"click": "model/fixture-fast"},
        {"click": "model-option/fixture-deep"}, {"see": "model/fixture-deep"},
        *send_message("Explicit turn"), {"see": "Codex/reply Explicit turn"},
        {"see": "Ready/Models/Completed"},
        {"key": "cmd-n"}, {"click": "model/fixture-deep"}, {"see": "Fast mode off"},
        {"click": "provider/available"},
        {"see": "model-option/grok-build"}, {"click": "Favorites"},
        {"click": "model-favorite/fixture-deep/High · Standard"},
        {"click": "model/fixture-deep"}, {"see": "Fast mode off"}, {"key": "escape"},
    ], env)
    frames = [json.loads(line) for line in (checkout / "frames.ndjson").read_text().splitlines()]
    for methods in (("thread/start", "thread/resume"), ("turn/start",)):
        assert [f["params"].get("model") for f in frames if f.get("method") in methods] == [
            "fixture-deep", "fixture-deep", "fixture-fast", "fixture-deep"]
    turns = [f["params"] for f in frames if f.get("method") == "turn/start"]
    assert [p.get("effort") for p in turns] == ["high", "high", None, None]
    assert [p.get("serviceTierForTurn") for p in turns] == ["priority", "default", None, None]
    assert turns[0]["collaborationMode"]["settings"]["reasoning_effort"] == "high"
    config = checkout / "codex-fixture-config.json"
    config.write_text(json.dumps({"model": "fixture-deep", "model_reasoning_effort": "high", "service_tier": "priority"}))
    run_window(executable, state, [
        {"click": "model/fixture-deep"}, {"see": "model-option/fixture-deep/name/Fixture Deep"},
        {"see": "Fast mode on"}, {"click": "Effort"},
        {"absent": "effort/default"}, {"click": "effort/medium"}, {"click": "Effort"}, {"click": "effort/high"},
        {"key": "escape"}, *send_message("Configured defaults"),
        {"see": "Codex/reply Configured defaults"}, {"see": "Ready/Models/Completed"},
    ], env)
    frames = [json.loads(line) for line in frames_path.read_text().splitlines()]
    configured = [f["params"] for f in frames if f.get("method") == "turn/start"][-1]
    assert configured["model"] == "fixture-deep"
    assert configured["effort"] == configured["collaborationMode"]["settings"]["reasoning_effort"] == "high"
    assert "serviceTierForTurn" not in configured
    config.unlink()
    (checkout / "empty-model-list").touch()
    run_window(executable, state, [
        {"click": "model/fixture-deep"}, {"see": "model-status/This provider listed no models."},
        {"absent": "model-option-automatic"},
        {"see": "Retry models"}, {"key": "escape"},
        *send_message("Empty catalog"), {"see": "Codex/reply Empty catalog"},
        {"see": "Ready/Models/Completed"},
    ], env)


def check_legacy_model_favorites(executable, tmp, env):
    state = tmp / "favorite-migration"
    state.mkdir()
    preferences = state / "preferences.json"
    legacy = {
        "provider": "codex", "model": "fixture-deep", "name": "Fixture Deep",
        "options": {"effort": None, "service_tier": None},
    }
    existing = {
        "provider": "codex", "model": "fixture-deep", "name": "Previous model name",
        "options": {"effort": "high", "service_tier": "priority"},
    }
    offline = dict(existing, provider="unavailable", model="offline-model", name="Offline Model")
    preferences.write_text(json.dumps({
        "defaultModels": [None, legacy, existing, None, None],
        "modelFavorites": [existing, offline],
    }))
    migrated = "model-favorite/fixture-deep/Medium · Standard"
    unavailable = "unavailable-model-favorite/offline-model/High · Fast"
    run_window(executable, state, [
        {"click": "Settings"}, {"absent": "Default Models"}, {"click": "Back to workspace"},
        {"click": "model/fixture-deep"}, {"see": "Fast mode on"}, {"absent": "Edit default models"},
        {"see": "model-option/fixture-deep"}, {"type": "Automatic"},
        {"absent": "model-option-automatic"}, {"absent": "model-option/fixture-deep"},
        {"click": "Favorites"}, {"click": unavailable}, {"see": "model/fixture-deep"},
        {"click": "remove-model-favorite/unavailable/offline-model/High · Fast"}, {"absent": unavailable},
        {"type": "Fixture Deep"},
        {"see": "model-favorite/fixture-deep/High · Fast"}, {"click": migrated},
        {"click": "model/fixture-deep"}, {"click": "Remove favorite"},
        {"click": "Favorites"}, {"absent": migrated}, {"see": "model-favorite/fixture-deep/High · Fast"},
    ], dict(env, HUGGLER_CODEX=str(ROOT / "tests/fixtures/context-provider.py")))
    saved = json.loads(preferences.read_text())
    assert "defaultModels" not in saved
    assert saved["modelFavorites"] == [existing]


def check_suggestions(executable, tmp, env):
    checkout = tmp.resolve() / "suggestion-checkout"
    state = tmp / "suggestion-state"
    subprocess.run(["git", "init", "--quiet", checkout], check=True)
    (checkout / "docs").mkdir()
    (checkout / "docs" / "Setup (local).md").touch()
    (checkout / "docs" / "Setup.md").touch()
    (checkout / ".gitignore").write_text("private.md\nprivate-folder/\n")
    (checkout / "private-folder").mkdir()
    (checkout / "private-folder" / "hidden.md").touch()
    (checkout / "private.md").touch()
    env = dict(env, HUGGLER_CODEX=str(ROOT / "tests/fixtures/context-provider.py"))
    build_skill = "$build-guide"
    lint_skill = "$lint.guide"
    first = f"{build_skill} Read [Setup (local).md](docs/Setup%20%28local%29.md) first"
    followup = (
        f"🛠 Use {lint_skill} please with [Setup.md](docs/Setup.md) in [docs](docs) and "
        f"[$shared-skill]({checkout / 'user skills' / 'SKILL.md'}) again"
    )
    ready = "Ready/$build-guide Read Setup (local).md first/Completed"
    run_window(executable, state, [
        {"key": "cmd-shift-n"}, {"click": "Git checkout"}, {"key": "cmd-a"},
        {"type": str(checkout / "docs")}, {"click": "Back to message"},
        {"click": "First message"}, {"type": "[Setup.md](docs/Setup.md)"},
        {"absent": "Remove @Setup.md"},
        {"key": "cmd-a"}, {"type": "```\n@setup"},
        {"see": "suggestion/Setup.md"}, {"key": "enter"}, {"see": "Remove @Setup.md"},
        {"key": "cmd-a"}, {"type": "/build"}, {"see": "suggestion//build-guide"},
        {"key": "enter"}, {"see": "Remove /build-guide"}, {"type": "Read @setup"},
        {"see": "suggestion/Setup.md"}, {"see": "suggestion/Setup (local).md"},
        {"key": "down"}, {"key": "tab"}, {"see": "Remove @Setup (local).md"},
        {"key": "backspace"}, {"key": "backspace"}, {"absent": "Remove @Setup (local).md"},
        {"key": "cmd-z"}, {"see": "Remove @Setup (local).md"}, {"type": " first"},
        {"key": "enter"}, {"see": ready},
        {"see": "Mention//build-guide"}, {"see": "Mention/@Setup (local).md"},
        {"click": "Message"}, {"type": "Use /guide"},
        {"see": "suggestion//build-guide"}, {"see": "suggestion//lint.guide"},
        {"absent": "suggestion//disabled-guide"}, {"absent": "suggestion//other-checkout"},
        {"key": "escape"}, {"absent": "suggestion//lint.guide"},
        {"key": "cmd-a"}, {"type": "🛠 Use /lint please"},
        {"key": "alt-left"}, {"key": "left"}, {"see": "suggestion//lint.guide"},
        {"click": "suggestion//lint.guide"}, {"see": "Remove /lint.guide"},
        {"key": "cmd-right"}, {"type": " with @private"}, {"see": "No matching paths"}, {"absent": "suggestion/private-folder"},
        *[{"key": "backspace"}] * len("private"), {"type": "setup"},
        {"see": "suggestion/Setup.md"}, {"key": "enter"}, {"type": "in @docs"},
        {"see": "suggestion/docs"}, {"key": "enter"}, {"type": "and /shared"},
        {"see": "suggestion//shared-skill"}, {"key": "down"}, {"key": "enter"},
        {"type": "again"},
        {"key": "enter"}, {"see": f"You/{followup}"}, {"see": ready},
        {"see": "Mention//lint.guide"}, {"see": "Mention//shared-skill"},
        {"see": "Mention/@Setup.md"}, {"see": "Mention/@docs"},
    ], env)
    frames = [json.loads(line) for line in (checkout / "frames.ndjson").read_text().splitlines()]
    assert [frame["params"]["input"][0]["text"] for frame in frames if frame.get("method") == "turn/start"] == [first, followup]


def check_mcp_settings(executable, tmp, env):
    state = tmp / "mcp-settings-state"
    state.mkdir()
    (state / "mcp-settings-overridden").touch()
    config = state / "mcp-settings-fixture.json"
    config.write_text(json.dumps({
        "model": "fixture-fast",
        "mcp_servers": {
            "notes.v2": {"url": "https://example.org/notes", "bearer_token_env_var": "NOTES_TOKEN"}
        },
    }))
    env = dict(env, HUGGLER_CODEX=str(ROOT / "tests/fixtures/context-provider.py"))
    settings = [
        {"resize": [960, 860]}, {"key": "cmd-,"}, {"click": "Providers"},
        {"see": "MCP servers"}, {"absent": "Add MCP server"}, {"click": "MCP servers"},
    ]
    run_window(executable, state, [
        *settings,
        {"see": "MCP settings/notes.v2/Enabled"}, {"absent": "MCP settings/managed/Enabled"},
        {"click": "Disable MCP/notes.v2"}, {"see": "MCP settings/notes.v2/Disabled"},
        {"see": "MCP setting overridden"},
        {"click": "Edit MCP/notes.v2"}, {"click": "Server URL"}, {"key": "cmd-a"},
        {"type": "https://example.org/updated"},
        {"click": "MCP servers"}, {"absent": "Server URL"},
        {"click": "MCP servers"}, {"click": "Save MCP server"},
        {"absent": "Server URL"}, {"click": "Enable MCP/notes.v2"},
        {"see": "MCP settings/notes.v2/Enabled"},
        {"click": "Add MCP server"}, {"type": "test-tools"}, {"click": "Stdio"},
        {"click": "Command"}, {"type": "/usr/bin/false"}, {"click": "Arguments"},
        {"type": '--name "two words"'}, {"click": "Save MCP server"},
        {"see": "MCP settings/test-tools/Enabled"},
    ], env)
    assert json.loads(config.read_text()) == {
        "model": "fixture-fast",
        "mcp_servers": {
            "notes.v2": {"url": "https://example.org/updated", "bearer_token_env_var": "NOTES_TOKEN",
                      "enabled": True},
            "test-tools": {"command": "/usr/bin/false", "args": ["--name", "two words"]},
        },
    }
    run_window(executable, state, [
        *settings, {"see": "MCP settings/test-tools/Enabled"},
        {"click": "Remove MCP/test-tools"}, {"click": "Cancel MCP removal"},
        {"see": "MCP settings/test-tools/Enabled"}, {"click": "Remove MCP/test-tools"},
        {"click": "Confirm MCP removal"}, {"absent": "MCP settings/test-tools/Enabled"},
        {"click": "Remove MCP/notes.v2"}, {"click": "Confirm MCP removal"},
        {"see": "No user MCP servers"},
        {"click": "Add MCP server"}, {"type": "bear"},
        {"click": "Server URL"}, {"type": "https://example.org/mcp"},
        {"click": "Save MCP server"}, {"see": "MCP settings error"},
        {"click": "Cancel MCP edit"}, {"see": "No user MCP servers"},
    ], env)
    assert json.loads(config.read_text()) == {"model": "fixture-fast", "mcp_servers": {}}
    frames = [json.loads(line) for line in (state / "frames.ndjson").read_text().splitlines()]
    assert sum(frame.get("method") == "config/batchWrite" for frame in frames) == 6
    assert all(frame.get("method") not in ("thread/start", "turn/start") for frame in frames)


def check_project_mcp_settings(executable, tmp, env):
    state = tmp / "project-mcp-state"
    main = tmp.resolve() / "project-mcp-main"
    linked = tmp.resolve() / "project-mcp-linked"
    git_env = {key: value for key, value in env.items() if not key.startswith("GIT_")}
    git_env.update(GIT_CONFIG_GLOBAL=os.devnull, GIT_CONFIG_NOSYSTEM="1")
    subprocess.run(["git", "init", "-qb", "main", main], check=True, env=git_env)
    subprocess.run([
        "git", "-C", main, "-c", "commit.gpgsign=false",
        "-c", "user.name=Fixture", "-c", "user.email=fixture@example.org",
        "commit", "--allow-empty", "-qm", "Initial checkout",
    ], check=True, env=git_env)
    subprocess.run(
        ["git", "-C", main, "worktree", "add", "-qb", "linked", linked], check=True, env=git_env,
    )
    (main / "mcp-managed").touch()
    (linked / "mcp-stale-once").touch()
    fixture = str(ROOT / "tests/fixtures/context-provider.py")
    providers = tmp / "project-mcp-providers.json"
    providers.write_text(json.dumps([
        {"id": "alternate-codex", "driver": "codex", "executable": fixture,
         "args": ["--alternate-mcp-fixture"]},
        {"id": "unsupported", "driver": "acpRegistry", "executable": sys.executable},
    ]))
    env = dict(env, HUGGLER_CODEX=fixture, HUGGLER_PROVIDERS=str(providers))
    state.mkdir()
    (state / "preferences.json").write_text(json.dumps({
        "projects": [{"id": str(main), "name": "MCP fixture", "repositories": [str(main)]}],
    }))
    open_project = [
        {"resize": [1120, 860]}, {"click": "Open projects"}, {"click": "Project details/MCP fixture"},
        {"click": "Project MCP settings"},
    ]
    override = "Project MCP override/docs/"
    effective = "Project MCP effective/docs/"
    select_checkout = {"click": "Project MCP checkout"}
    main_choice = {"click": f"Main checkout · {main}"}
    linked_choice = {"click": f"linked · {linked}"}
    main_file = main / ".codex/config.toml"
    linked_file = linked / ".codex/config.toml"
    run_window(executable, state, [
        *open_project,
        {"see": effective + "Enabled/sessionFlags"}, {"see": override + "Inherit"},
        {"click": "Project MCP Disable/docs"}, {"see": override + "Disabled"},
        {"see": effective + "Enabled/sessionFlags"},
        select_checkout, linked_choice,
        {"see": effective + "Enabled/user"}, {"see": override + "Inherit"},
        {"click": "Project MCP Enable/docs"}, {"contains": "Codex configuration changed."},
        {"see": override + "Inherit"},
        {"click": "Project MCP Enable/docs"}, {"see": override + "Enabled"},
        {"see": effective + f"Enabled/project · {linked_file}"},
        select_checkout, main_choice,
        {"see": override + "Disabled"}, {"see": effective + "Enabled/sessionFlags"},
        {"click": "Project MCP Inherit/docs"}, {"see": override + "Inherit"},
        select_checkout, linked_choice,
        {"see": override + "Enabled"},
        {"click": "Project MCP provider"}, {"click": "alternate-codex"},
        {"click": "Project MCP Inherit/docs"}, {"see": override + "Inherit"},
        {"see": effective + "Enabled/user · alternate"},
        {"click": "Project MCP Enable/docs"}, {"see": override + "Enabled"},
        {"click": "Project MCP provider"}, {"click": "unsupported"},
        {"see": "Project MCP unsupported"}, {"absent": "Project MCP Disable/docs"},
    ], env)
    assert "enabled" not in main_file.read_text()
    assert "enabled = true" in linked_file.read_text()

    alternate_log = linked / "alternate-mcp-frames.ndjson"
    alternate_reads = [json.loads(line)["params"] for line in alternate_log.read_text().splitlines()
                       if json.loads(line).get("method") == "config/read"]
    # A read, both writes' validation probes, and the post-save refreshes.
    assert len(alternate_reads) >= 7
    assert all(read == {"cwd": str(linked), "includeLayers": True} for read in alternate_reads)
    assert not (main / alternate_log.name).exists()

    linked_log = linked / "frames.ndjson"
    previous_frames = linked_log.read_text().splitlines()
    (linked / "mcp-inactive").touch()
    run_window(executable, state, [
        *open_project, {"see": effective + "Enabled/sessionFlags"},
        select_checkout, linked_choice,
        {"see": "Project MCP inactive"}, {"see": effective + "Enabled/user"},
        {"click": "Project MCP Disable/docs"},
    ], env)
    assert "enabled = true" in linked_file.read_text()
    assert sum(json.loads(line).get("method") == "config/read"
               for line in linked_log.read_text().splitlines()[len(previous_frames):]) == 1
    (linked / "mcp-inactive").unlink()
    invalid_config = linked_file.read_text() + "\n[\n"
    linked_file.write_text(invalid_config)
    run_window(executable, state, [
        *open_project, {"see": effective + "Enabled/sessionFlags"}, select_checkout, linked_choice,
        {"see": override + "Enabled"}, {"click": "Project MCP Disable/docs"},
        {"contains": "Couldn’t edit the Codex project MCP configuration."},
        {"see": override + "Enabled"},
    ], env)
    assert linked_file.read_text() == invalid_config

    # At minimum window size, scroll the menu to a worktree past the visible rows.
    for index in range(10):
        branch = f"worktree-{index}"
        extra = tmp.resolve() / branch
        subprocess.run(
            ["git", "-C", main, "worktree", "add", "-qb", branch, extra], check=True, env=git_env,
        )
    extra_config = extra / ".codex/config.toml"
    extra_config.parent.mkdir()
    extra_config.write_text("[mcp_servers.docs]\nenabled = false\n")
    run_window(executable, state, [
        *open_project, {"see": effective + "Enabled/sessionFlags"}, {"resize": [640, 440]},
        select_checkout, {"hover": main_choice["click"]}, {"key": "up"},
        {"click": f"{branch} · {extra}"},
        {"see": effective + f"Disabled/project · {extra_config}"},
    ], env)

    for checkout in (main, linked):
        frames = [json.loads(line) for line in (checkout / "frames.ndjson").read_text().splitlines()]
        reads = [frame["params"] for frame in frames if frame.get("method") == "config/read"]
        assert reads and all(read == {"cwd": str(checkout), "includeLayers": True} for read in reads)


def check_mcp_status(executable, tmp, env):
    state = tmp / "mcp-state"
    state.mkdir()
    (state / "mcp-status-delay").touch()
    checkout = tmp.resolve() / "mcp-checkout"
    subprocess.run(["git", "init", "--quiet", checkout], check=True)
    env = dict(env, HUGGLER_CODEX=str(ROOT / "tests/fixtures/context-provider.py"))
    trigger = "MCP server status"
    run_window(executable, state, [
        {"see": "First message"}, {"click": trigger},
        {"see": "MCP/Archive/0 tools"}, {"see": "MCP/Reference/1 tool"},
        {"see": "MCP/Notes/Needs auth"}, {"see": "MCP/Calendar/Error"},
        {"above": ["MCP servers", trigger]},
        {"key": "tab"}, "release_enter", {"see": "Checking MCP servers…"},
        {"key": "escape"}, {"absent": "MCP servers"},
        {"click": trigger}, {"click": "Open MCP settings"},
        {"see": "Add MCP server"}, {"absent": "Refresh MCP status"},
        {"click": "Back to workspace"},
        {"click": trigger}, {"click": "Authenticate MCP/Notes"},
        {"file_text": [str(state / "mcp-login.json"), json.dumps(["mcp", "login", "Notes"])]},
    ], env)
    run_window(executable, state, [
        *launch_thread(checkout, "MCP status"),
        {"resize": [640, 440]}, {"click": trigger}, {"see": "MCP/Workspace Tools/3 tools"},
        {"above": ["MCP servers", trigger]},
        {"click": "Authenticate MCP/Notes"},
        {"file_text": [str(checkout / "mcp-login.json"), json.dumps(["mcp", "login", "Notes"])]},
        {"see": "Terminal grid"}, {"absent": "MCP servers"},
    ], env)
    for cwd in (state, checkout):
        frames = [json.loads(line) for line in (cwd / "frames.ndjson").read_text().splitlines()]
        assert any(frame.get("method") == "mcpServerStatus/list" for frame in frames)
        assert all(frame.get("method") != "turn/start" for frame in frames)


def main():
    executable = Path(sys.argv[1]).resolve()
    with tempfile.TemporaryDirectory(prefix="huggler discovery ") as directory:
        tmp = Path(directory)
        missing = tmp / "missing"
        config = tmp / "providers.json"
        config.write_text(json.dumps([
            {"id": "unavailable", "driver": "cursor", "executable": str(missing)},
            {"id": "available", "driver": "acpRegistry", "executable": sys.executable,
             "args": ["-B", str(ROOT / "tests/fixtures/providers/replay.py"), "registry"]},
        ]))
        status = "provider-status/"
        steps = [
            {"key": "cmd-shift-n"}, {"click": "Git checkout"}, {"key": "cmd-a"}, {"type": str(tmp)},
            {"click": "model-automatic"}, {"absent": "provider/unavailable"},
            {"absent": "provider/Codex"}, {"see": "provider/available"},
            {"see": "model-status/Choose a provider to load models."},
            {"click": "Edit"}, {"see": "Installation guide"}, {"absent": "Models"},
            {"click": "Back to workspace"}, {"click": "model-automatic"},
            {"see": "model-status/Choose a provider to load models."}, {"click": "provider/available"},
            {"see": "model-option/grok-build/name/Grok Build"},
            {"click": "model-option/grok-build"}, {"absent": "model-option/grok-build"},
            {"click": "Check provider"},
            {"see": status + "ACP v1 · 1 · login unverified · 2 models"},
        ]
        env = dict(isolated_env(tmp), HUGGLER_PROVIDERS=str(config), HUGGLER_CODEX=str(missing))
        check_provider_presets(executable, tmp, env)
        check_models(executable, tmp, env)
        check_legacy_model_favorites(executable, tmp, env)
        check_suggestions(executable, tmp, env)
        check_mcp_settings(executable, tmp, env)
        check_project_mcp_settings(executable, tmp, env)
        check_mcp_status(executable, tmp, env)
        state = tmp / "state"
        run_window(executable, state, steps, env)
        checkout = tmp / "original"
        moved = tmp / "moved"
        subprocess.run(["git", "init", "--quiet", checkout], check=True)
        # Launching from a Git hook must still register the selected checkout.
        subprocess.run(["git", "init", "--quiet", tmp], check=True)
        config.write_text(json.dumps([{"id": "unavailable", "driver": "cursor", "executable": str(missing)}]))
        run_window(executable, state, [
            *launch_thread(checkout, "Original"), *send_message("Try Codex"),
            {"see": "status/Failed"},
        ], dict(env, GIT_DIR=str(tmp / ".git"), GIT_WORK_TREE=str(tmp)))
        with sqlite3.connect(state / "huggler.sqlite3") as db:
            assert db.execute("SELECT root FROM project").fetchall() == [(str(checkout.resolve()),)]
        checkout.rename(moved)
        run_window(executable, state, [
            {"see": "Checkout unavailable"}, {"see": "You/Try Codex"},
            {"click": "Choose another checkout"}, *launch_thread(moved, "Recovered"),
            {"absent": "Checkout unavailable"}, {"click": "thread/Original"},
            {"see": "Checkout unavailable"}, {"see": "You/Try Codex"},
        ], env)
        # Removing the inner .git leaves a directory inside a valid parent checkout.
        # The sidebar must report the missing inner repository.
        (moved / ".git").rename(tmp / "disconnected-git")
        run_window(executable, state, [
            {"click": "thread/Recovered"},
            {"contains": "not a git repository"},
        ], dict(env, LC_ALL="C"))
    print("Native window provider discovery passed")


if __name__ == "__main__":
    main()
