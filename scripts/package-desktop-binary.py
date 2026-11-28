#!/usr/bin/env python3
"""Package a Linux or Windows release executable with its license notices."""
import argparse
from pathlib import Path
import re
import shutil
import tempfile
import tomllib

from cargo_notices import write_notices

ROOT = Path(__file__).resolve().parents[1]


def package(target):
    windows = target.endswith("-pc-windows-msvc")
    executable = "bear.exe" if windows else "bear"
    binary = ROOT / "target" / target / "release" / executable
    version = tomllib.loads((ROOT / "Cargo.toml").read_text(encoding="utf-8"))["package"]["version"]
    name = f"bear-{version}-{target}"
    output = ROOT / "target" / "distribution"
    output.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory(dir=output) as tmp:
        staging = Path(tmp)
        contents = staging / name
        write_notices(ROOT, contents, target, [])
        shutil.copy2(binary, contents / executable)
        archive = Path(shutil.make_archive(
            staging / name, "zip" if windows else "gztar", root_dir=staging, base_dir=name
        ))
        archive.replace(output / archive.name)
    print(output / archive.name)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("target", help="Rust target triple for Linux GNU or Windows MSVC")
    options = parser.parse_args()
    if not re.fullmatch(r"[a-z0-9_]+-(unknown-linux-gnu|pc-windows-msvc)", options.target):
        parser.error("expected a Linux GNU or Windows MSVC target triple")
    package(options.target)
