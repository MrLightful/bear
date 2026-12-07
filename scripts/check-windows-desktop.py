#!/usr/bin/env python3
"""Verify the Windows desktop subsystem and the PR command standard streams."""

import json
from pathlib import Path
import struct
import subprocess
import sys
import tempfile


def check_subsystem(executable):
    with executable.open("rb") as binary:
        binary.seek(0x3C)
        (header_offset,) = struct.unpack("<I", binary.read(4))
        binary.seek(header_offset)
        assert binary.read(4) == b"PE\0\0", "Expected a Windows executable"
        # Skip the COFF header, then read Subsystem from the PE optional header.
        binary.seek(header_offset + 4 + 20 + 68)
        (subsystem,) = struct.unpack("<H", binary.read(2))
        assert subsystem == 2, f"Expected Windows GUI subsystem, got {subsystem}"


def check_pull_request_commands(executable, root):
    def git(*args):
        return subprocess.check_output(["git", *args], cwd=root, text=True).strip()

    git("init", "-q", "-b", "topic")
    git(
        "-c", "user.name=Bear Fixture", "-c", "user.email=bear@example.invalid",
        "-c", "commit.gpgsign=false", "commit", "--allow-empty", "-qm", "Fixture",
    )
    git("remote", "add", "origin", "https://github.com/fixture/example.git")
    oid = git("rev-parse", "HEAD")
    target = json.dumps({
        "root": str(root),
        "configured_base": None,
        "branch": {
            "owner": "fixture",
            "repo": "example",
            "head": "topic",
            "local_branch": "topic",
            "local_oid": oid,
            "remote": "origin",
            "set_upstream": True,
            "synced": False,
        },
    })

    def run(mode, payload):
        return subprocess.run(
            [executable, mode, target], input=payload, capture_output=True,
            encoding="utf-8", timeout=30,
        )

    inspect = run("--inspect-pull-request", "")
    assert inspect.returncode == 0, inspect
    result = json.loads(inspect.stdout)
    assert result["repository"] == "fixture/example", result
    assert result["head_oid"] == oid, result

    # Reach title validation via stdin without pushing a branch or contacting GitHub.
    publish = run("--publish-pull-request", json.dumps({
        "head_oid": oid, "pending_tree": None, "title": "", "body": "Fixture",
    }))
    assert publish.returncode != 0, publish
    assert "The PR title must be a single nonempty line." in publish.stderr, publish


if __name__ == "__main__":
    executable = Path(sys.argv[1]).resolve(strict=True)
    check_subsystem(executable)
    with tempfile.TemporaryDirectory() as checkout:
        check_pull_request_commands(executable, Path(checkout))
