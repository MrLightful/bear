#!/usr/bin/env python3
"""Build a per-user Bear Windows installer from an existing portable ZIP."""
import argparse
import os
from pathlib import Path
import re
import shutil
import struct
import subprocess
import tempfile
import tomllib
import zipfile

ROOT = Path(__file__).resolve().parents[1]
TARGETS = {
    "x86_64-pc-windows-msvc": ("x64", 0x8664),
    "aarch64-pc-windows-msvc": ("arm64", 0xAA64),
}


def makensis():
    found = shutil.which("makensis")
    if found:
        return found
    for variable in ("ProgramFiles(x86)", "ProgramFiles", "ProgramW6432"):
        if os.environ.get(variable):
            candidate = Path(os.environ[variable]) / "NSIS" / "makensis.exe"
            if candidate.is_file():
                return str(candidate)
    raise RuntimeError("NSIS (makensis) was not found on PATH or under Program Files")


def package(target):
    arch, expected_machine = TARGETS[target]
    version = tomllib.loads((ROOT / "Cargo.toml").read_text(encoding="utf-8"))["package"]["version"]
    if not re.fullmatch(r"[0-9]+\.[0-9]+\.[0-9]+", version) or any(
        int(part) > 65535 for part in version.split(".")
    ):
        raise ValueError(f"Cannot encode {version} as a Windows file version")
    name = f"bear-{version}-{target}"
    output = ROOT / "target" / "distribution"
    installer = output / f"{name}-setup.exe"

    with tempfile.TemporaryDirectory(dir=output) as tmp:
        staging = Path(tmp)
        with zipfile.ZipFile(output / f"{name}.zip") as archive:
            for filename in ("bear.exe", "LICENSE.txt", "Rust-library.html", "Third-party notices.txt"):
                with archive.open(f"{name}/{filename}") as source, (staging / filename).open("wb") as dest:
                    shutil.copyfileobj(source, dest)

        with (staging / "bear.exe").open("rb") as binary:
            if binary.read(2) != b"MZ":
                raise ValueError("Bear ZIP did not contain a Windows executable")
            binary.seek(0x3C)
            binary.seek(struct.unpack("<I", binary.read(4))[0])
            if binary.read(4) != b"PE\0\0" or struct.unpack("<H", binary.read(2))[0] != expected_machine:
                raise ValueError(f"Bear ZIP did not contain a native {arch} executable")

        shutil.copy2(ROOT / "scripts" / "windows-installer.nsi", staging / "windows-installer.nsi")
        shutil.copy2(ROOT / "icons" / "bear.ico", staging / "bear.ico")
        flag = "/" if os.name == "nt" else "-"
        subprocess.run(
            [makensis(), f"{flag}DBEAR_VERSION={version}", f"{flag}DBEAR_ARCH={arch}", "windows-installer.nsi"],
            cwd=staging,
            check=True,
        )
        result = staging / "bear-desktop-installer.exe"
        if result.stat().st_size == 0:
            raise RuntimeError("NSIS produced an empty installer")
        result.replace(installer)
    print(installer)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("target", choices=TARGETS)
    package(parser.parse_args().target)
