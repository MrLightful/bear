#!/usr/bin/env python3
"""Build and install the native GPUI host as an ad-hoc signed macOS .app."""
import argparse
import fcntl
import json
from pathlib import Path
import plistlib
import re
import shutil
import subprocess
import sys
import tempfile

from cargo_notices import write_notices

ROOT = Path(__file__).resolve().parents[1]


def install(destination, *, identifier="dev.huggler.stage2", qualification=False):
    if sys.platform != "darwin":
        raise SystemExit("This installer targets macOS.")
    if destination.exists():
        raise SystemExit(f"Select an unused install location: {destination}")
    target = ROOT / "target" / "desktop"
    manifest = ROOT / "Cargo.toml"
    metadata = json.loads(subprocess.check_output([
        "cargo", "metadata", "--locked", "--no-deps", "--format-version", "1", "--manifest-path", manifest
    ]))
    args = ["cargo", "build", "--locked", "--release", "--manifest-path", manifest, "--target-dir", target]
    features = ["--features", "qualification"] if qualification else []
    destination.parent.mkdir(parents=True, exist_ok=True)
    target.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory(dir=destination.parent) as staging:
        bundle = Path(staging) / destination.name
        executable = bundle / "Contents/MacOS/bear"
        executable.parent.mkdir(parents=True)
        # Cargo puts both build variants at the same path. Copy the one we requested
        # before a concurrent qualification or production install can replace it.
        with (target / "installer.lock").open("a") as lock:
            fcntl.flock(lock, fcntl.LOCK_EX)
            # License collection uses frozen Cargo metadata, which can require
            # sources for dependencies Cargo did not build on this platform.
            subprocess.run(["cargo", "fetch", "--locked", "--manifest-path", manifest], check=True)
            messages = subprocess.check_output([*args, *features, "--message-format=json-render-diagnostics"])
            artifacts = (json.loads(line) for line in messages.splitlines())
            binary, = (msg["executable"] for msg in artifacts if msg["reason"] == "compiler-artifact"
                       and msg["target"]["name"] == "bear" and msg["executable"])
            shutil.copy2(binary, executable)
        assemble(bundle, executable, metadata["packages"][0], identifier, features)
        bundle.rename(destination)
    return destination / "Contents/MacOS/bear"


def assemble(bundle, executable, package, identifier, features):
    contents = bundle / "Contents"
    arch = subprocess.check_output(["lipo", "-archs", executable], text=True).strip()
    triple = {"arm64": "aarch64-apple-darwin", "x86_64": "x86_64-apple-darwin"}[arch]
    build = subprocess.check_output(["vtool", "-show-build", executable], text=True)
    minimum = re.search(r"^\s*minos (\S+)$", build, re.MULTILINE)
    if not minimum:
        minimum = re.search(
            r"^\s*cmd LC_VERSION_MIN_MACOSX\n\s*cmdsize \d+\n\s*version (\S+)$", build, re.MULTILINE
        )
    if not minimum:
        raise ValueError("Unable to read deployment target from the executable")
    resources = contents / "Resources"
    write_notices(ROOT, resources, triple, features)
    icon = ROOT / "icons/Bear.icns"
    shutil.copy2(icon, resources / icon.name)
    version = package["version"].split("-", 1)[0].split("+", 1)[0]
    major, minor, patch = map(int, version.split("."))
    info = {
        "CFBundleExecutable": "bear", "CFBundleIdentifier": identifier,
        "CFBundleName": "Bear", "CFBundleDisplayName": "Bear", "CFBundlePackageType": "APPL",
        "CFBundleIconFile": icon.name,
        "CFBundleShortVersionString": version,
        # Start above the legacy integer build numbers.
        "CFBundleVersion": f"{major + 4}.{minor}.{patch}",
        "NSHighResolutionCapable": True, "LSMinimumSystemVersion": minimum[1],
    }
    (contents / "Info.plist").write_bytes(plistlib.dumps(info))
    subprocess.run(["codesign", "--sign", "-", str(bundle)], check=True)
    subprocess.run(["codesign", "--verify", "--strict", str(bundle)], check=True)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("destination", type=Path)
    parser.add_argument("--qualification", action="store_true", help="enable the scripted window driver")
    options = parser.parse_args()
    install(options.destination.absolute(), qualification=options.qualification)
