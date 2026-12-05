#!/usr/bin/env python3
"""Capture the README hero from an isolated Bear qualification session."""

import argparse
import json
import os
from pathlib import Path
import shutil
import subprocess
import tempfile

from desktop_check import ROOT, isolated_env, launch_thread, run_window, send_message


def prepare_checkout(checkout, env):
    def git(*args):
        subprocess.run(["git", "-C", checkout, *args], check=True, env=env)

    checkout.mkdir()
    git("init", "-qb", "webhook-retries")
    (checkout / "docs").mkdir()
    (checkout / "src").mkdir()
    (checkout / "tests").mkdir()
    guide = checkout / "docs/webhooks.md"
    delivery = checkout / "src/delivery.py"
    tests = checkout / "tests/test_delivery.py"
    guide.write_text("# Webhook delivery\n")
    delivery.write_text("def should_retry(status):\n    return False\n")
    tests.write_text("import unittest\n")
    (checkout / ".git/info/exclude").write_text("/frames.ndjson\n__pycache__/\n")
    git("add", ".")
    git("-c", "user.name=Bear Fixture", "-c", "user.email=fixture@example.test",
        "-c", "commit.gpgsign=false", "-c", "core.hooksPath=/dev/null",
        "commit", "-qm", "Initial webhook delivery")

    guide.write_text("# Webhook delivery\n\nRetry rate-limited and unavailable deliveries.\n")
    delivery.write_text("def should_retry(status):\n    return status in (429, 503)\n")
    tests.write_text("""import unittest
from src.delivery import should_retry

class DeliveryTests(unittest.TestCase):
    def test_rate_limit(self):
        self.assertTrue(should_retry(429))

    def test_service_unavailable(self):
        self.assertTrue(should_retry(503))

    def test_permanent_failure(self):
        self.assertFalse(should_retry(400))
""")


def scene(checkout, image):
    attention = "Replay failed invoice events"
    ready = ["Document event payloads", "Rotate webhook signing keys"]
    working = "Webhook delivery retries"
    history = [
        "Review how webhook deliveries are sent.",
        "Which failures should we retry?",
        "What should the tests cover?",
        "What should readers know about retry behavior?",
    ]
    queued = ["Add a test for a past Retry-After date.", "Update the changelog with the retry behavior."]
    terminal_ready = checkout / ".git/terminal-ready"

    return [
        {"resize": [1440, 920]},
        *launch_thread(checkout, attention, current=True),
        *send_message("Replay the failed invoice events."),
        {"see": f"Needs attention/{attention}/Approval requested"},
        *[step for title in ready for step in launch_thread(checkout, title, current=True)],
        *launch_thread(checkout, working, current=True),
        *[step for question in history for step in [
            *send_message(question), {"see": f"Ready/{working}/Completed"},
        ]],
        *send_message("/btw"),
        {"click": "Side chat message"}, {"type": "Does each attempt have its own timeout?"},
        {"click": "Send side message"}, {"contains": "Side reply/Yes."},
        *send_message("Implement the retry policy and run the delivery tests."),
        {"see": f"Working/{working}/Running"},
        *[step for message in queued for step in [
            {"click": "Message"}, {"type": message}, {"click": "Queue message"},
        ]],
        {"click": "Changes tab"},
        *[{"see": f"Changed/{file}"} for file in ["docs/webhooks.md", "src/delivery.py", "tests/test_delivery.py"]],
        {"click": "Terminal tab"}, {"see": "Terminal grid"},
        {"type": f"python3 -m unittest discover -s tests && echo ready > .git/{terminal_ready.name}"},
        {"key": "enter"}, {"file_text": [str(terminal_ready), "ready\n"]},
        # Visit an earlier turn first so the capture verifies the return to the live end.
        {"click": "turn/1"}, {"see": "Scroll to end"},
        {"key": "cmd-shift-j"}, {"absent": "Scroll to end"},
        {"see": f"active-turn/{len(history) + 1}"},
        *[{"above": [f"Queued/{message}", "Message"]} for message in queued],
        {"see": "section/Needs attention/1"}, {"see": "section/Ready/2"}, {"see": "section/Working/1"},
        {"hover": "Changes tab"},
        {"screenshot": {"name": "README desktop", "path": str(image) if image else None}},
    ]


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("executable", type=Path, help="Bear binary built with --features qualification")
    parser.add_argument("--output", type=Path, default=ROOT / "docs/images/bear-desktop.png")
    parser.add_argument("--check-only", action="store_true", help="verify the scene without capturing pixels")
    args = parser.parse_args()

    with tempfile.TemporaryDirectory(prefix="bear-readme-") as temporary:
        case = Path(temporary).resolve()
        state = case / "state"
        state.mkdir()
        checkout = case / "relay"
        env = {key: value for key, value in isolated_env(case).items() if not key.startswith("GIT_")}
        env.update(GIT_CONFIG_GLOBAL=os.devnull, GIT_CONFIG_NOSYSTEM="1")
        prepare_checkout(checkout, env)
        shell = case / "shell"
        shell.write_text("#!/bin/sh\nexport PS1='relay $ '\nexport BASH_SILENCE_DEPRECATION_WARNING=1\nexec /bin/bash --noprofile --norc -i\n")
        shell.chmod(0o755)
        env.update(
            HUGGLER_README_SCREENSHOT="1",
            HUGGLER_CODEX=str(ROOT / "tests/fixtures/context-provider.py"),
            HUGGLER_CLAUDE_ACP=str(case / "missing-claude-agent"),
            SHELL=str(shell),
        )
        (state / "preferences.json").write_text(json.dumps({
            "appearance": "dark", "followUp": "queue", "askForAgentApproval": True,
        }))
        image = None if args.check_only else case / "bear-desktop.png"
        run_window(args.executable.resolve(strict=True), state, scene(checkout, image), env)
        if image is not None:
            args.output.parent.mkdir(parents=True, exist_ok=True)
            shutil.copyfile(image, args.output)
            print(f"Captured {args.output}")
        else:
            print("README desktop scene passed")


if __name__ == "__main__":
    main()
