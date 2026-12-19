#!/usr/bin/env python3
"""Exercise peer exchange and management tools in the installed macOS GPUI app."""
from http.server import BaseHTTPRequestHandler
import json
from pathlib import Path
import subprocess
import tempfile
from urllib.parse import urlsplit

from desktop_check import ROOT, install_check, isolated_env, launch_thread, local_http_server, run_window, send_message


class GitHubFixture(BaseHTTPRequestHandler):
    def do_GET(self):
        path = urlsplit(self.path).path
        if path == "/repos/fixture/destination/pulls":
            self.send_json([{"number": 31, "title": "Destination pull request", "state": "open"}])
            return
        titles = {
            "/repos/fixture/project/issues/12": "Fixture issue",
            "/repos/fixture/destination/issues/12": "Destination issue",
            "/repos/fixture/destination/issues": "Destination issue",
        }
        title = titles.get(path)
        if title is None:
            self.send_error(404)
            return
        item = {
            "number": 12, "title": title, "state": "open",
            "html_url": f"https://github.com{path.removeprefix('/repos').removesuffix('/12')}/12",
        }
        self.send_json([item] if path.endswith("/issues") else item)

    def send_json(self, data):
        assert self.headers["Authorization"] == "Bearer fixture-token"
        self.send_response(200)
        self.send_header("Content-Type", "application/json")
        self.end_headers()
        self.wfile.write(json.dumps(data).encode())


def check_cross_project(executable, root, checkout, env):
    destination = root / "destination"
    subprocess.run(["git", "init", "-q", "-b", "main", destination], check=True)
    subprocess.run(["git", "-C", destination, "-c", "user.name=Fixture",
                    "-c", "user.email=fixture@example.com", "commit", "-qm", "Initial",
                    "--allow-empty", "--no-gpg-sign"], check=True)
    subprocess.run(["git", "-C", destination, "remote", "add", "origin",
                    "https://github.com/fixture/destination.git"], check=True)
    other = root / "other"
    subprocess.run(["git", "init", "-q", "-b", "main", other], check=True)
    archived = root / "archived"
    subprocess.run(["git", "init", "-q", "-b", "main", archived], check=True)
    state = root / "cross-project"
    state.mkdir()
    (state / "preferences.json").write_text(json.dumps({
        "askForAgentApproval": True,
        "projects": [{"name": "Source repository", "id": "source",
                      "repositories": [str(checkout.resolve())]},
                     {"name": "Destination", "id": "destination",
                      "repositories": [str(destination.resolve())]},
                     {"name": "Destination", "id": "other",
                      "repositories": [str(other.resolve())]},
                     {"name": "Archived", "id": "archived", "archived": True,
                      "repositories": [str(archived.resolve())]}],
    }))
    allow = f"Allow Destination ({destination.resolve()})"
    revoke = f"Revoke Destination ({destination.resolve()})"
    attachment = checkout / "notes.txt"
    attachment.write_text("File picker fixture")
    repositories = [{"click": "Add attachments"}, {"key": "up"}]
    run_window(executable, state, [
        *launch_thread(checkout, "Source", "Claude Agent", branch="cross-project-source"),
        {"see": "Attach files"}, {"absent": "Add attachments"},
        *send_message("Exercise cross-project launch"),
        {"see": "permission/allow_once"},
        {"absent": "Project access"},
        {"next_file_selection": [str(attachment)]},
        {"click": "Add attachments"}, {"click": "Attach files"},
        {"see": "Remove notes.txt"}, {"click": "Remove notes.txt"},
        *repositories, {"click": "Allow Source repository"},
        {"click": "permission/allow_once"},
        {"see": "permission/allow_once"},
        *repositories, {"see": f"Allow Destination ({other.resolve()})"}, {"click": allow},
        {"click": "permission/allow_once"},
        {"see": "thread/Cross-project conversation"},
        {"see": "permission/allow_once"},
        *repositories, {"click": revoke},
        {"click": "permission/allow_once"},
        {"see": "Claude Agent/Verified cross-project access"},
        {"see": "Attach files"}, {"absent": "Add attachments"},
    ], env)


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
            check_cross_project(executable, root, checkout, env)
        print("Cross-project grants, launches, and revocation passed over Bear MCP.")
        print("GPUI showed agent-managed conversations and the peer exchange. GitHub reads used the local fixture.")


if __name__ == "__main__":
    check()
