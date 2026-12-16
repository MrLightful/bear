#!/usr/bin/env python3
"""Drive the native PR actions with a local GitHub fixture and a scripted Codex peer."""
from http.server import BaseHTTPRequestHandler
import json
import shlex
import sqlite3
from pathlib import Path
import subprocess
import sys
import tempfile
import threading
import time
from concurrent.futures import ThreadPoolExecutor
from urllib.parse import parse_qs, urlsplit

from desktop_check import ROOT, isolated_env, launch_thread, local_http_server, run_window, send_message


DRAFT_TITLE = "Share the workers and the metadata across conversation worktrees"


GH = """#!/usr/bin/env python3
import json
import os
from pathlib import Path
import sys
import time

assert sys.argv[1:] == ["auth", "token", "--hostname", "github.com"]
scenario = json.loads(Path(os.environ["PR_FIXTURE"]).read_text())
if scenario == "offline":
    sys.exit(1)
if scenario == "timeout":
    time.sleep(120)
    sys.exit(1)
print("fixture-token")
"""

SSH = """#!/usr/bin/env python3
import os
from pathlib import Path
import sys

if "-G" in sys.argv:
    sys.exit(0)
assert sys.argv[-2:] == ["git@github.com", "git-receive-pack '/fixture/project.git'"]
os.execvp("git", ["git", "receive-pack", str(Path(__file__).with_name("remote.git"))])
"""


def github_response(fixture, query, variables):
    if query.lstrip().startswith("query PullRequestByNumber"):
        assert variables["owner"] == "fixture" and variables["repo"] == "project"
        number = variables["number"]
        repository = {"nameWithOwner": "fixture/project", "pullRequest": None}
        if number in (25, 26):
            repository["pullRequest"] = {
                "number": number, "url": f"https://github.com/fixture/project/pull/{number}",
                "title": "Fixture merged reference" if number == 25 else "Assistant closed reference",
                "state": "MERGED" if number == 25 else "CLOSED",
                "createdAt": "2025-01-01T00:00:00Z",
                "author": {"login": "fixture-user", "displayName": "Fixture Author", "avatarUrl": None},
            }
        return {"data": {"repository": repository}}
    if query.startswith("query PullRequestBase"):
        assert variables == {"owner": "fixture", "repo": "project"}
        return {"data": {"repository": {"defaultBranchRef": {"name": "main"}}}}
    pr = json.loads(fixture.read_text())
    if pr == "switch_branch":
        assert variables["head"] == "review"
        subprocess.run(
            ["git", "-C", fixture.parent / "checkout", "switch", "-qc", "other-topic"],
            check=True,
        )
        fixture.write_text("null")
        pr = None
    if isinstance(pr, dict) and "next" in pr:
        fixture.write_text(json.dumps(pr["next"]))
        pr = pr["current"]
    if isinstance(pr, dict) and "fixture_change" in pr and variables.get("head") == "review":
        # Apply new local work while the final status request is in flight.
        change = pr.pop("fixture_change")
        if change == "edit":
            (fixture.parent / "checkout" / "new-work.txt").write_text("New work\n")
        else:
            subprocess.run(["git", "-C", fixture.parent / "checkout", "switch", "-q", "other-topic"], check=True)
        fixture.write_text(json.dumps(pr))
    if variables.get("head") == "other-topic":
        pr = None
    multiple = isinstance(pr, list)
    assert pr is not None or "mutation" not in query
    if "mutation" in query:
        assert not multiple
        assert variables["id"] == pr["id"] and variables["head"] == pr["headRefOid"]
        assert "expectedHeadOid: $head" in query
        if "enablePullRequestAutoMerge" in query:
            operation = "enablePullRequestAutoMerge"
            if pr["isMergeQueueEnabled"]:
                assert "method" not in variables
            else:
                assert variables["method"] == "SQUASH"
            pr["autoMergeRequest"] = {"mergeMethod": "SQUASH"}
        elif "enqueuePullRequest" in query:
            operation = "enqueuePullRequest"
            assert "method" not in variables
            pr["mergeQueueEntry"] = {"id": "queue-entry"}
        else:
            operation = "mergePullRequest"
            assert variables["method"] == "SQUASH"
            pr["state"] = "MERGED"
        fixture.write_text(json.dumps(pr))
        receipt = "mergeQueueEntry" if operation == "enqueuePullRequest" else "pullRequest"
        return {"data": {operation: {receipt: {"id": pr["id"]}}}}
    else:
        head = variables["head"]
        if head == "main" or fixture.with_name("references-only").exists():
            assert variables == {"owner": "fixture", "repo": "project", "head": head, "ref": f"refs/heads/{head}"}
            assert pr is None
            return {"data": {"repository": {"ref": None, "recent": {"nodes": []}}}}
        assert variables["head"] in ("review", "other-topic")
        assert variables == {
            "owner": "fixture", "repo": "project",
            "head": variables["head"], "ref": f"refs/heads/{variables['head']}",
        }
        opened = pr if multiple else [pr] if pr and pr["state"] == "OPEN" else []
        recent = [pr] if pr and not opened else []
        return {"data": {"repository": {
            "ref": {"associatedPullRequests": {"nodes": opened}, "recent": {"nodes": recent}},
            "recent": {"nodes": []}
        }}}


class GitHubHandler(BaseHTTPRequestHandler):
    def do_GET(self):
        assert self.headers["Authorization"] == "Bearer fixture-token"
        url = urlsplit(self.path)
        next_page = False
        head_sha = "a" * 40
        first = {"number": 12, "title": "Fixture open reference", "state": "open",
                 "draft": False, "head": {"sha": head_sha}}
        second = {"number": 13, "title": DRAFT_TITLE, "state": "open", "draft": True}
        if url.path == f"/repos/fixture/project/commits/{head_sha}/check-runs":
            query = parse_qs(url.query)
            assert query["filter"] == ["latest"]
            next_page = query["page"] == ["1"]
            requests = {"check_runs": [{"conclusion": "success" if next_page else None}]}
        elif url.path == "/repos/fixture/project/pulls/12":
            requests = dict(first, additions=898, deletions=999)
        elif url.path == "/repos/fixture/project/pulls/13":
            requests = dict(second, additions=12, deletions=4)
        elif url.path == "/repos/fixture/project/pulls/25":
            requests = {"number": 25, "title": "Fixture merged reference", "state": "closed",
                        "draft": False, "merged_at": "2025-01-01T00:00:00Z"}
        else:
            assert url.path == "/repos/fixture/project/pulls"
            query = parse_qs(url.query)
            unrelated = {"number": 90, "title": "Unrelated PR", "state": "open", "draft": False}
            head = query.get("head")
            if head == ["fixture:review"]:
                assert query["state"] == ["all"]
                next_page = query["page"] == ["1"]
                requests = [first] if next_page else [second]
            elif head:
                requests = []
            else:
                requests = [first, second, unrelated] if query else [first]
        data = json.dumps(requests).encode()
        self.send_response(200)
        self.send_header("Content-Type", "application/json")
        self.send_header("Content-Length", str(len(data)))
        if next_page:
            self.send_header("Link", f'<{url.path}?page=2>; rel="next"')
        self.end_headers()
        self.wfile.write(data)

    def do_POST(self):
        assert self.headers["Authorization"] == "Bearer fixture-token"
        payload = json.loads(self.rfile.read(int(self.headers["Content-Length"])))
        if payload.get("query", "").lstrip().startswith("query BranchPullRequests"):
            with self.server.lock:
                scenario = json.loads(self.server.fixture.read_text())
                changing = isinstance(scenario, dict) and "fixture_change" in scenario
                terminal_ready = scenario.get("terminal_ready") if isinstance(scenario, dict) else None
            if terminal_ready:
                # Return the merged PR only after the workspace shell is running.
                ready = Path(terminal_ready)
                deadline = time.monotonic() + 10
                while not ready.exists() and time.monotonic() < deadline:
                    time.sleep(0.05)
                assert ready.exists()
            if changing:
                # Both the selected-PR watcher and auto-settlement watcher must
                # snapshot the old checkout before the fixture changes it.
                self.server.settlement_barrier.wait(timeout=10)
        with self.server.lock:
            if self.path == "/graphql":
                response = github_response(self.server.fixture, payload["query"], payload["variables"])
                status = 200
            else:
                assert self.path == "/repos/fixture/project/pulls"
                response, status = create_pr(self.server.fixture, payload)
        data = json.dumps(response).encode("utf-8")
        self.send_response(status)
        self.send_header("Content-Type", "application/json")
        self.send_header("Content-Length", str(len(data)))
        self.end_headers()
        self.wfile.write(data)

    def log_message(self, format, *args):
        pass


def create_pr(fixture, payload):
    scenario = json.loads(fixture.with_name("create.json").read_text())
    assert json.loads(fixture.read_text()) is None
    assert payload == scenario["payload"]
    remote = fixture.with_name("remote.git")
    published = subprocess.check_output(
        ["git", "--git-dir", remote, "rev-parse", "refs/heads/review"], text=True,
    ).strip()
    if "headRefOid" in scenario["pr"]:
        assert published == scenario["pr"]["headRefOid"]
    scenario["pr"]["headRefOid"] = published
    fixture.write_text(json.dumps(scenario["pr"]))
    if scenario.get("lost_receipt"):
        return {"message": "Simulated response failure after creation"}, 503
    return {"number": scenario["pr"]["number"]}, 201


def github_api(fixture):
    return local_http_server(
        GitHubHandler, fixture=fixture, lock=threading.Lock(), settlement_barrier=threading.Barrier(2),
    )


def check(binary, *, settlement_only=False, references_only=False, overview_only=False):
    with (
        tempfile.TemporaryDirectory(prefix="huggler desktop PR ") as tmp,
        github_api(Path(tmp) / "pr.json") as origin,
    ):
        root = Path(tmp)
        checkout = root / "repository"
        state = root / "state"
        remote = root / "remote.git"

        def git(*args):
            return subprocess.check_output(["git", "-C", checkout, *args], text=True).strip()

        def commit(message, *body):
            git("-c", "user.name=Fixture", "-c", "user.email=fixture@example.test",
                "-c", "commit.gpgsign=false", "commit", "--allow-empty", "-qm", message, *body)
            return git("rev-parse", "HEAD")

        def remote_ref(branch):
            return subprocess.check_output(
                ["git", "--git-dir", remote, "rev-parse", f"refs/heads/{branch}"], text=True,
            ).strip()

        checkout.mkdir()
        git("init", "-q", "-b", "main")
        git("init", "-q", "--bare", "-b", "main", str(remote))
        git("config", "user.name", "Fixture")
        git("config", "user.email", "fixture@example.test")
        git("config", "commit.gpgsign", "false")
        (checkout / ".gitignore").write_text("*.log\n")
        (checkout / "unstaged.txt").write_text("Original content\n")
        (checkout / "removed.txt").write_text("Remove this\n")
        git("add", "-A")
        base = commit("Base")
        git("push", str(remote), "main")
        git("remote", "add", "origin", "ssh://git@github.com/fixture/project.git")
        git("update-ref", "refs/remotes/origin/main", base)
        git("symbolic-ref", "refs/remotes/origin/HEAD", "refs/remotes/origin/main")
        worktree = root / "checkout"
        git("worktree", "add", "-qb", "review", str(worktree))
        checkout = worktree
        env = isolated_env(root)
        env.update(PATH=f"{root}:{env['PATH']}",
                   HUGGLER_CODEX=str(ROOT / "tests/fixtures/desktop-coding-peer.py"),
                   PR_FIXTURE=str(root / "pr.json"),
                   HUGGLER_QUALIFICATION_GITHUB_API=origin)
        ssh = root / "fixture-ssh"
        ssh.write_text(SSH)
        ssh.chmod(0o755)
        env["GIT_SSH_COMMAND"] = "'" + str(ssh) + "'"
        gh = root / "gh"
        gh.write_text(GH)
        gh.chmod(0o755)
        fixture = Path(env["PR_FIXTURE"])

        pr = {
            "id": "fixture-pr", "number": 12, "url": "https://github.com/fixture/project/pull/12",
            "state": "OPEN", "isDraft": False, "baseRefName": "main",
            "mergeable": "MERGEABLE", "mergeStateStatus": "CLEAN", "canBeRebased": True, "reviewDecision": None,
            "viewerCanEnableAutoMerge": False, "autoMergeRequest": None, "isMergeQueueEnabled": False,
            "mergeQueueEntry": None, "isCrossRepository": False,
            "headRepository": {"nameWithOwner": "fixture/project"},
            "repository": {"nameWithOwner": "fixture/project", "viewerPermission": "WRITE",
                           "mergeCommitAllowed": False, "squashMergeAllowed": True, "rebaseMergeAllowed": True},
            "commits": {"nodes": [{"commit": {"statusCheckRollup": None}}]},
        }

        if overview_only:
            check_overview(binary, state, checkout, env, fixture)
            return
        if references_only:
            check_references(binary, state, checkout, env, fixture)
            return
        if settlement_only:
            (checkout / "unstaged.txt").write_text("Updated content\nNew line\n")
            git("add", "unstaged.txt")
            pr["headRefOid"] = commit("Review settlement")
            git("branch", "other-topic")
            check_settlement(binary, state, checkout, env, fixture, pr)
            return

        # Keep one-shot PR-action fixtures independent of background policy polling.
        state.mkdir()
        (state / "preferences.json").write_text(json.dumps({"autoSettleMergedPrs": False}))

        def show(data, *steps):
            fixture.write_text(json.dumps(data))
            run_window(binary, state, steps, env)

        def expect_creation(pr, title, body="Verification details for this fixture.", *, lost_receipt=False, base="main"):
            fixture.with_name("create.json").write_text(json.dumps({
                "pr": pr,
                "payload": {"head": "review", "base": base, "title": title, "body": body},
                "lost_receipt": lost_receipt,
            }))

        hidden = ({"absent": "Checking PR…"}, {"absent": "Create PR"})
        show(None, *launch_thread(checkout, "Review", current=True), {"see": "Hide overview"}, *hidden)
        (checkout / "ignored.log").write_text("Ignore this.\n")
        show(None, {"see": "Hide overview"}, *hidden)

        # Local changes alone make Create PR available. GitHub receives the commit made by the click.
        (checkout / "staged.txt").write_text("Staged content\n")
        git("add", "staged.txt")
        (checkout / "unstaged.txt").write_text("Updated content\n")
        (checkout / "removed.txt").unlink()
        (checkout / "new.txt").write_text("New content\n")
        status = git("--no-optional-locks", "status", "--porcelain")
        show("switch_branch", {"click": "Create PR"}, {"contains": "checkout or PR base changed since Create PR"})
        assert git("branch", "--show-current") == "other-topic"
        assert git("rev-parse", "HEAD") == base
        assert git("status", "--porcelain") == status
        git("switch", "-q", "review")

        git_dir = Path(git("rev-parse", "--absolute-git-dir"))
        index = git_dir / "index"
        index_before = index.read_bytes()
        commit_message = root / "commit-message.json"
        commit_message.write_text(json.dumps("invalid"))
        show(None, {"click": "Create PR"}, {"contains": "commit subject must be a single nonempty line"})
        assert git("rev-parse", "HEAD") == base
        assert index.read_bytes() == index_before
        assert git("status", "--porcelain") == status
        assert json.loads(fixture.read_text()) is None
        commit_message.write_text(json.dumps("edit"))
        show(None, {"click": "Create PR"}, {"contains": "changed while drafting the pull request"})
        assert git("rev-parse", "HEAD") == base
        assert git("status", "--porcelain") == status
        assert (checkout / "new.txt").read_text() == "New content, edited during generation.\n"
        (checkout / "new.txt").write_text("New content\n")

        show("offline", {"click": "Create PR"}, {"contains": "include uncommitted changes"})
        assert git("rev-parse", "HEAD") == base
        assert git("status", "--porcelain") == status
        commit_message.write_text(json.dumps("success"))
        hooks = root / "hooks"
        hooks.mkdir()
        hook = hooks / "pre-commit"
        hook.write_text("#!/bin/sh\ngit add -f -- ignored.log || exit 2\nexit 1\n")
        hook.chmod(0o755)
        git("config", "core.hooksPath", str(hooks))
        index_before = index.read_bytes()
        show(None, {"click": "Create PR"}, {"contains": "Commit changes for the pull request"})
        assert git("rev-parse", "HEAD") == base
        assert index.read_bytes() == index_before
        assert not index.with_name("index.lock").exists()
        hook.unlink()
        # A single-branch checkout can lack both copies of the base ref.
        git("update-ref", "-d", "refs/remotes/origin/main")
        git("update-ref", "-d", "refs/heads/main")
        expect_creation(pr, "Update review fixtures", "Cover staged, unstaged, new, and removed files.")
        def release_when_pr_is_queued():
            deadline = time.monotonic() + 15
            with sqlite3.connect(state / "huggler.sqlite3") as db:
                while not db.execute(
                    "SELECT 1 FROM run WHERE status='queued' AND EXISTS "
                    "(SELECT 1 FROM run WHERE status='running')"
                ).fetchone():
                    assert time.monotonic() < deadline, "Create PR did not queue behind the running turn"
                    time.sleep(.05)
            assert git("rev-parse", "HEAD") == base
            assert json.loads(fixture.read_text()) is None
            (root / "finish-review").touch()

        with ThreadPoolExecutor() as pool:
            queued = pool.submit(release_when_pr_is_queued)
            show(None, {"see": "Create PR"}, {"right_of": ["Hide overview", "Create PR"]},
                 *send_message("Finish the pending review changes."),
                 {"contains": "Preparing the final review change."},
                 {"click": "Create PR"}, {"see": "You//create-pr"}, {"see": "Merge"})
            queued.result()
        head = git("rev-parse", "HEAD")
        pr["headRefOid"] = head
        assert head == remote_ref("review") and git("rev-parse", "HEAD^") == base
        assert git("rev-parse", "@{upstream}") == head
        assert git("status", "--porcelain") == ""
        assert git("diff", "--name-status", base, head).splitlines() == [
            "A\tnew.txt", "D\tremoved.txt", "A\tstaged.txt", "M\tunstaged.txt",
        ]
        assert git("show", "HEAD:new.txt") == "Final content from the running turn."
        assert git("show", "HEAD:staged.txt") == "Staged content"
        assert git("show", "HEAD:unstaged.txt") == "Updated content"
        assert (checkout / "ignored.log").read_text() == "Ignore this.\n"
        git("update-ref", "refs/remotes/origin/main", base)
        git("update-ref", "refs/heads/main", base)
        show(None, {"see": "Create PR"})

        # A tracked branch can also be ahead. Reconcile a lost create receipt.
        git("config", "branch.review.gh-merge-base", "release")
        git("push", str(remote), f"{base}:refs/heads/release")
        git("update-ref", "refs/remotes/origin/release", base)
        # Status and creation both use the topic head if its upstream is the PR base.
        git("branch", "--set-upstream-to=origin/release")
        show(pr, {"see": "Merge"})
        head = commit("Second review")
        pr = dict(pr, headRefOid=head, baseRefName="release")
        expect_creation(pr, "Second review", lost_receipt=True, base="release")
        show(None, {"click": "Create PR"}, {"see": "Merge"})
        assert git("rev-parse", "@{upstream}") == head
        show("offline", {"click": "Create PR"},
             {"contains": "https://github.com/fixture/project/compare/release...review?expand=1"})

        git("config", "branch.review.pushRemote", "fork")
        show(None, {"click": "Create PR"}, {"contains": "different Git push remote configured"})
        assert json.loads(fixture.read_text()) is None
        git("config", "--unset", "branch.review.pushRemote")

        # A stale tracking ref must not let Create PR overwrite newer remote work.
        git("switch", "-qc", "other-work")
        newer = commit("Another developer's commit")
        git("push", str(remote), "HEAD:refs/heads/review")
        git("switch", "-q", "review")
        show(None, {"click": "Create PR"}, {"contains": "Push the selected branch"})
        assert remote_ref("review") == newer
        assert git("rev-parse", "HEAD") == head
        assert json.loads(fixture.read_text()) is None

        # Single-branch clones can have an upstream configured outside the fetch refspec.
        git("config", "remote.origin.fetch", "+refs/heads/main:refs/remotes/origin/main")
        git("update-ref", "-d", "refs/remotes/origin/review")
        show(pr, {"see": "Merge"})
        assert git("config", "branch.review.merge") == "refs/heads/review"
        git("config", "remote.origin.fetch", "+refs/heads/*:refs/remotes/origin/*")
        git("update-ref", "refs/remotes/origin/review", head)

        show({"current": None, "next": pr}, {"click": "Create PR"},
             {"contains": "The checkout or pull request status changed"})
        show("timeout", {"see": "Checking PR…"}, {"see": "Create PR"})
        show(dict(pr, isDraft=True), {"see": "View draft"})
        show(dict(pr, mergeStateStatus="BLOCKED"), {"see": "View PR"})
        rebase_only = dict(pr["repository"], squashMergeAllowed=False)
        show(dict(pr, repository=rebase_only, canBeRebased=False), {"see": "View PR"})
        show(dict(pr, repository=rebase_only, canBeRebased=False, isMergeQueueEnabled=True,
                  mergeStateStatus="BLOCKED", viewerCanEnableAutoMerge=True),
             {"see": "Auto-merge"}, {"next_prompt_answer": 1}, {"click": "Auto-merge"},
             {"see": "Auto-merge on"})
        show(dict(pr, mergeStateStatus="BLOCKED", viewerCanEnableAutoMerge=True),
             {"see": "Auto-merge"}, {"next_prompt_answer": 1}, {"click": "Auto-merge"},
             {"see": "Auto-merge on"})
        show(dict(pr, isMergeQueueEnabled=True), {"resize": [640, 440]}, {"see": "Queue merge"},
             {"next_prompt_answer": 1}, {"click": "Queue merge"},
             {"right_of": ["Show overview", "Merge queued"]})
        show(pr, {"see": "Merge"}, {"next_prompt_answer": 0}, {"click": "Merge"}, {"see": "Merge"})
        assert json.loads(fixture.read_text())["state"] == "OPEN"
        changed_head = dict(pr, headRefOid="0" * 40)
        show({"current": pr, "next": changed_head}, {"see": "Merge"}, {"next_prompt_answer": 1},
             {"click": "Merge"}, {"contains": "The checkout or pull request status changed"})
        assert json.loads(fixture.read_text()) == changed_head
        show(pr, {"see": "Merge"}, {"next_prompt_answer": 1}, {"click": "Merge"}, {"see": "Merged"})
        show(dict(pr, state="CLOSED"), {"see": "PR closed"})
        show(dict(pr, mergeable="CONFLICTING"), {"see": "Resolve"}, {"click": "Resolve"},
             {"contains": f"You/Resolve the merge conflicts for {pr['url']}"},
             {"see": "Codex/Received the pull request task."})
        failed = {"state": "PENDING", "contexts": {"nodes": [{"conclusion": "TIMED_OUT"}]}}
        commits = {"nodes": [{"commit": {"statusCheckRollup": failed}}]}
        show(dict(pr, commits=commits, mergeStateStatus="BLOCKED"),
             {"click": "Message"}, {"type": "Review the staged result."},
             {"see": "Fix"}, {"click": "Fix"},
             {"contains": f"You/Fix the failed checks or address requested changes for {pr['url']}"},
             {"click": "Send"}, {"see": "Codex/Reviewed the staged result."})
        show(dict(pr, reviewDecision="CHANGES_REQUESTED"), {"see": "Fix"})
        show(dict(pr, headRefOid="0" * 40), {"see": "View PR"})
        show([pr, dict(pr, id="another-pr", number=13, baseRefName="release")], {"see": "View PR"})
        blob = git("hash-object", "-w", "--stdin")
        subprocess.run(["git", "-C", checkout, "update-index", "--index-info"],
                       input=f"100644 {blob} 1\tconflict.txt\n100644 {blob} 2\tconflict.txt\n",
                       text=True, check=True)
        show(None, {"see": "Resolve"}, {"click": "Resolve"},
             {"contains": "You/Resolve the Git conflicts in this checkout and continue the operation in progress."},
             {"see": "Codex/Received the pull request task."})

        # Local commits on the base branch do not make it a PR head.
        checkout = root / "repository"
        commit("Local commit on main")
        (checkout / "local.txt").write_text("Local changes on main.\n")
        show(None, *launch_thread(checkout, "Base checkout", current=True), {"see": "Hide overview"}, *hidden)
    print("Native PR actions passed with a local GitHub fixture and a scripted Codex peer")


def check_overview(binary, state, checkout, env, fixture):
    fixture.write_text("null")
    run_window(binary, state, [
        *launch_thread(checkout, "PR overview", current=True),
        *send_message("Inspect [#25](https://github.com/fixture/project/pull/25) please."),
        {"see": "Open in"},
        {"see": "#12 Fixture open reference"},
        {"see": f"#13 {DRAFT_TITLE}"},
        {"see": "#25 Fixture merged reference"},
        {"absent": "#90 Unrelated PR"},
        {"click": f"#13 {DRAFT_TITLE}"},
        {"opened_url": "https://github.com/fixture/project/pull/13"},
        *launch_thread(checkout, "Another conversation", current=True),
        {"see": f"#13 {DRAFT_TITLE}"},
        {"absent": "#25 Fixture merged reference"},
        {"click": "Open in"}, {"see": "Open workspace in Finder"},
        {"see": "Open workspace in Terminal"}, {"see": "Open workspace in VS Code"},
        {"key": "escape"},
        {"resize": [640, 640]}, {"see": "Show overview"}, {"absent": "Open in"},
        {"click": "Show overview"}, {"see": "Resize overview"}, {"click": "Open in"},
        {"see": "Open workspace in Finder"}, {"key": "escape"},
    ], env)
    print("Conversation PR overview and Open in menu passed at wide and compact widths")


def check_references(binary, state, checkout, env, fixture):
    fixture.with_name("references-only").touch()
    fixture.write_text("null")
    merged = "https://github.com/fixture/project/pull/25"
    attachment = checkout / "unstaged.txt"
    closed = "https://github.com/fixture/project/pull/26"
    pasted = merged + "?tab=files#discussion_r1"
    replied = closed + "?tab=files"
    run_window(binary, state, [
        *launch_thread(checkout, "PR references", current=True),
        {"click": "Message"}, {"type": "#"}, {"see": "suggestion/#12 Fixture open reference"},
        {"type": "99"}, {"see": "No matching pull requests"},
        {"key": "cmd-a"}, {"type": "Inspect #25"}, {"see": "suggestion/#25 Fixture merged reference"},
        {"key": "enter"}, {"see": "Remove #25"},
        {"type": "please."}, {"click": "Send"},
        {"see": f"pr-link/{merged}"}, {"see": f"pr-link/{closed}"},
        {"absent": "pr-link/https://github.com/fixture/project/pull/98"},
        {"hover": f"pr-link/{merged}"}, {"see": "pr-preview/fixture/project/25"},
        {"see": "pr-preview-state/Merged"}, {"see": "pr-preview-author/Fixture Author (@fixture-user)"},
        {"hover": "Message"}, {"absent": "pr-preview/fixture/project/25"},
        {"click": f"pr-link/{merged}"}, {"opened_url": merged},
        {"click": "Message"}, {"type": "Inspect pasted "},
        {"clipboard_write": pasted}, {"key": "cmd-v"}, {"see": "Remove #25"},
        {"click": "Send"}, {"see": f"pr-link/{pasted}"}, {"see": f"pr-link/{replied}"},
        {"hover": f"pr-link/{pasted}"}, {"see": "pr-preview/fixture/project/25"},
        {"click": f"pr-link/{pasted}"}, {"opened_url": pasted},
        {"key": "cmd-n"}, {"click": "Choose project"},
        {"next_file_selection": [str(checkout)]}, {"click": "Add project"},
        {"click": "First message"}, {"type": "Attach proof for #fixture/project#25"},
        {"see": "suggestion/#25 Fixture merged reference"}, {"key": "enter"},
        {"see": "Remove #25"},
        {"next_file_selection": [str(attachment)]}, {"click": "Attach files"},
        {"see": "Remove unstaged.txt"}, {"click": "Send first message"},
        {"see": "Codex/Received the PR and attachment."}, {"see": f"pr-link/{merged}"},
        {"click": "thread/PR references"},
    ], env)
    run_window(binary, state, [
        {"see": f"pr-link/{merged}"}, {"see": f"pr-link/{closed}"},
        {"hover": f"pr-link/{closed}"}, {"see": "pr-preview/fixture/project/26"},
        {"see": "pr-preview-state/Closed"},
    ], env)
    fixture.write_text(json.dumps("offline"))
    run_window(binary, state, [
        {"click": "Message"}, {"type": "#25"},
        {"see": "Sign in with GitHub CLI to find pull requests"},
        {"see": f"pr-link/{merged}"},
        {"hover": f"pr-link/{merged}"}, {"see": "Pull request details unavailable"},
        {"click": f"pr-link/{merged}"}, {"opened_url": merged},
    ], env)
    print("Inline PR picker, saved links, hover cards and offline fallback passed")


def check_settlement(binary, state, checkout, env, fixture, pr):
    state.mkdir()
    preferences = state / "preferences.json"
    preferences.write_text(json.dumps({"autoSettleMergedPrs": False}))

    def show(data, *steps):
        fixture.write_text(json.dumps(data))
        run_window(binary, state, steps, env)

    def assert_settled(expected):
        with sqlite3.connect(state / "huggler.sqlite3") as db:
            rows = db.execute("SELECT settled FROM thread ORDER BY name").fetchall()
            assert rows == [(int(expected),), (int(expected),)], rows

    # Leave one conversation unselected; the policy must cover it too.
    show(pr, *launch_thread(checkout, "Background", current=True),
         *launch_thread(checkout, "Selected", current=True),
         *send_message("Review the staged result."), {"see": "Ready/Selected/Completed"})
    merged = dict(pr, state="MERGED")
    show(merged, {"see": "Merged"})
    assert_settled(False)
    # Exercise the actual preference control and its persisted opt-out.
    show(pr, {"click": "Settings"}, {"click": "General"},
         {"click": "Auto-archive merged PRs"})
    assert json.loads(preferences.read_text())["autoSettleMergedPrs"] is True

    for change in ("edit", "switch"):
        show(dict(merged, fixture_change=change), {"see": "Merged"}, {"absent": "section/Archived/2"})
        assert "fixture_change" not in json.loads(fixture.read_text())
        assert_settled(False)
        (checkout / "new-work.txt").unlink(missing_ok=True)
        subprocess.run(["git", "-C", checkout, "switch", "-q", "review"], check=True)

    show(dict(pr, state="CLOSED"), {"see": "PR closed"})
    assert_settled(False)
    ready = fixture.with_name("terminal-ready")
    show(dict(merged, terminal_ready=str(ready)),
         {"click": "Terminal tab"}, {"see": "Terminal grid"},
         {"type": f"touch {shlex.quote(str(ready))}"}, {"key": "enter"},
         {"see": "section/Archived/2"}, {"see": "No terminals open"}, {"absent": "Terminal grid"})
    assert_settled(True)
    show(merged, {"click": "section/Archived/2"}, {"see": "Archived conversations"},
         {"see": "archived-changes/Some((2, 1))"}, {"see": "archived-project/repository"},
         {"click": "archived-pr/12"}, {"opened_url": pr["url"]})
    show(pr, {"click": "Settings"}, {"click": "General"},
         {"click": "Auto-archive merged PRs"})
    assert json.loads(preferences.read_text())["autoSettleMergedPrs"] is False
    with sqlite3.connect(state / "huggler.sqlite3") as db:
        db.execute("UPDATE thread SET settled=0")
    show(merged, {"see": "Merged"})
    assert_settled(False)
    print("Merged PR settlement, background conversations, checkout races and opt-out passed")


if __name__ == "__main__":
    check(Path(sys.argv[1]).resolve(), settlement_only="--settlement-only" in sys.argv[2:],
          references_only="--references-only" in sys.argv[2:],
          overview_only="--overview-only" in sys.argv[2:])
