#!/usr/bin/env python3
"""Exercise peer exchange and management tools in the installed macOS GPUI app."""
from http.server import BaseHTTPRequestHandler
import json
from pathlib import Path
import subprocess
import tempfile

from desktop_check import ROOT, install_check, isolated_env, launch_thread, local_http_server, run_window, send_message


class GitHubFixture(BaseHTTPRequestHandler):
    def do_GET(self):
        if self.path != "/repos/fixture/project/issues/12":
            self.send_error(404)
            return
        assert self.headers["Authorization"] == "Bearer fixture-token"
        self.send_response(200)
        self.send_header("Content-Type", "application/json")
        self.end_headers()
        self.wfile.write(json.dumps({
            "number": 12, "title": "Fixture issue", "state": "open",
            "html_url": "https://github.com/fixture/project/issues/12",
        }).encode())


def check():
    with tempfile.TemporaryDirectory(prefix="huggler desktop peers ") as tmp:
        root = Path(tmp)
        checkout = root / "project"
        subprocess.run(["git", "init", "-q", "-b", "main", checkout], check=True)
        subprocess.run(["git", "-C", checkout, "-c", "user.name=Fixture",
                        "-c", "user.email=fixture@example.com", "commit", "-qm", "Initial",
                        "--allow-empty", "--no-gpg-sign"], check=True)
        subprocess.run(["git", "-C", checkout, "remote", "add", "origin",
                        "https://github.com/fixture/project.git"], check=True)
        gh = root / "gh"
        gh.write_text("#!/bin/sh\nprintf '%s\\n' fixture-token\n")
        gh.chmod(0o755)
        executable = install_check(root / "Bear Qualification.app")
        fixture = str(ROOT / "tests/fixtures/peer-acp.py")
        env = isolated_env(root)
        env.update(PATH=f"{root}:{env['PATH']}", HUGGLER_CLAUDE_ACP=fixture, HUGGLER_CODEX=fixture)
        prompt = "create peers " + json.dumps({
            "clientRequestId": "review", "threads": [{"title": "Reviewer", "prompt": "Review 2+2."}],
        })
        state = root / "state"
        state.mkdir()
        (state / "preferences.json").write_text(json.dumps({"askForAgentApproval": True}))
        with local_http_server(GitHubFixture) as origin:
            env["HUGGLER_QUALIFICATION_GITHUB_API"] = origin
            run_window(executable, state, [
                *launch_thread(checkout, "Author", "Claude Agent", current=True),
                *send_message("Exercise Bear management tools"),
                {"see": "Claude Agent/Verified Bear management tools"},
                {"see": "thread/Managed Author"},
                {"see": "thread/Independent Conversation"},
                *send_message(prompt),
                {"click": "thread/Reviewer"}, {"see": "Managed Author/Review 2+2."},
                {"click": "permission/allow_once"}, {"click": "permission/allow_once"},
                {"see": "Ready/Reviewer/Completed"}, {"click": "thread/Managed Author"},
                {"see": "Reviewer/2+2=4"}, {"see": "Claude Agent/Received 2+2=4"},
            ], env)
        print("GPUI showed agent-managed conversations and the peer exchange. GitHub reads used the local fixture.")


if __name__ == "__main__":
    check()
