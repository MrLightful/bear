#!/usr/bin/env python3
"""Verify the production app packages, with an optional app launch."""
import argparse
import filecmp
from pathlib import Path
import plistlib
import sqlite3
import subprocess
import tempfile
import time

from desktop_check import huggler_package, installer, isolated_env


def launch_and_quit(app, case):
    env = isolated_env(case)
    # Use the ordinary application entry point with a fresh home and no overrides.
    database = Path(env["HOME"]) / ".bear/userdata/huggler.sqlite3"
    process = subprocess.Popen([app / "Contents/MacOS/bear"], env=env, cwd="/")
    print(f"Checking Bear (PID {process.pid})", flush=True)
    try:
        until = time.monotonic() + 30
        while not database.exists():
            if process.poll() is not None or time.monotonic() >= until:
                raise RuntimeError(f"App failed to open its default database at {database}")
            time.sleep(0.1)
        # Address this process by PID so other installed copies are unaffected.
        subprocess.run(["osascript", "-l", "JavaScript", "-e", """
            ObjC.import('AppKit')
            function run([pid]) {
                for (let i = 0; i < 150; i++) {
                    const app = $.NSRunningApplication.runningApplicationWithProcessIdentifier(Number(pid))
                    if (!app.isNil() && app.finishedLaunching) {
                        if (!app.terminate) throw Error('AppKit rejected Quit for the installed app')
                        return
                    }
                    delay(0.1)
                }
                throw Error('AppKit did not report the installed app ready')
            }
        """, str(process.pid)], check=True)
        returncode = process.wait(timeout=20)
        if returncode:
            raise RuntimeError(f"Installed app exited with status {returncode}")
    finally:
        if process.poll() is None:
            process.kill()
            process.wait()
        print(f"Bear PID {process.pid} exited ({process.returncode})", flush=True)
    with sqlite3.connect(database) as db:
        schema = db.execute("PRAGMA user_version").fetchone()[0]
        migrations = Path(huggler_package()["manifest_path"]).parent / "migrations"
        expected = max(int(path.stem) for path in migrations.glob("[0-9]*.sql"))
        assert schema == expected, (schema, expected)
        print("Production app opened default state and quit, schema", schema)


def create_disk_image(app, image, case):
    volume = case / "Bear Disk Image"
    volume.mkdir()
    subprocess.run(["ditto", app, volume / app.name], check=True)
    (volume / "Applications").symlink_to("/Applications")
    subprocess.run([
        "hdiutil", "create", "-srcfolder", volume, "-volname", "Bear",
        "-fs", "HFS+", "-format", "UDZO", image,
    ], check=True)
    subprocess.run(["hdiutil", "verify", image], check=True)

    mount = case / "Mounted Bear"
    mount.mkdir()
    subprocess.run([
        "hdiutil", "attach", "-readonly", "-nobrowse", "-mountpoint", mount, image,
    ], check=True)
    try:
        shortcut = mount / "Applications"
        if not shortcut.is_symlink() or shortcut.readlink() != Path("/Applications"):
            raise RuntimeError("DMG is missing the Applications shortcut")
        copied = case / "Copied from DMG" / app.name
        copied.parent.mkdir()
        subprocess.run(["ditto", mount / app.name, copied], check=True)
        subprocess.run(["codesign", "--verify", "--strict", copied], check=True)
        for source in app.rglob("*"):
            relative = source.relative_to(app)
            if source.is_file() and not filecmp.cmp(source, copied / relative, shallow=False):
                raise RuntimeError(f"DMG app differs from ZIP: {relative}")
    finally:
        subprocess.run(["hdiutil", "detach", mount], check=True)


def check(output, *, package_only=False, dmg=False):
    output.mkdir(parents=True, exist_ok=True)
    with (tempfile.TemporaryDirectory(prefix="huggler release ") as tmp,
          tempfile.TemporaryDirectory(dir=output) as staging):
        case = Path(tmp)
        bundle = case / "build/Bear.app"
        installer.install(bundle)
        info = plistlib.loads((bundle / "Contents/Info.plist").read_bytes())
        assert info["CFBundleName"] == info["CFBundleDisplayName"] == "Bear"
        assert info["CFBundleExecutable"] == "bear"
        version = info["CFBundleShortVersionString"]
        arch = subprocess.check_output(["lipo", "-archs", bundle / "Contents/MacOS/bear"], text=True).strip()
        archive = Path(staging) / f"bear-{version}-macos-{arch}.zip"
        subprocess.run(["ditto", "-c", "-k", "--norsrc", "--keepParent", bundle, archive], check=True)
        apps = case / "Installed Applications"
        subprocess.run(["ditto", "-x", "-k", archive, apps], check=True)
        installed = apps / bundle.name
        subprocess.run(["codesign", "--verify", "--strict", installed], check=True)
        contents = installed / "Contents"
        icon = contents / "Resources/Bear.icns"
        installed_info = plistlib.loads((contents / "Info.plist").read_bytes())
        assert installed_info["CFBundleIconFile"] == icon.name
        assert filecmp.cmp(icon, installer.ROOT / "icons/Bear.icns", shallow=False)
        files = {p.relative_to(contents).as_posix(): p.stat().st_size for p in contents.rglob("*") if p.is_file()}
        assert files.keys() == {
            "MacOS/bear", "Info.plist", "_CodeSignature/CodeResources",
            "Resources/LICENSE.txt", "Resources/Third-party notices.txt", "Resources/Rust-library.html",
            "Resources/Bear.icns",
        }, sorted(files)
        executable = contents / "MacOS/bear"
        links = subprocess.check_output(["otool", "-L", executable], text=True).splitlines()[1:]
        assert links and all(line.lstrip().startswith(("/usr/lib/", "/System/Library/")) for line in links), links
        print(f"{arch}, minimum macOS {info['LSMinimumSystemVersion']}, {len(links)} system libraries")
        print(f"{archive.name}: {archive.stat().st_size} zipped, {sum(files.values())} installed bytes")
        for path, size in sorted(files.items()):
            print(f"  {size:>10}  {path}")
        if not package_only:
            launch_and_quit(installed, case)
        if dmg:
            image = archive.with_suffix(".dmg")
            create_disk_image(installed, image, case)
            image.replace(output / image.name)
        archive.replace(output / archive.name)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--package-only", action="store_true", help="verify the archive without launching the app")
    parser.add_argument("--dmg", action="store_true", help="also create and verify a drag-to-Applications disk image")
    parser.add_argument("output", type=Path, help="directory for the release packages")
    options = parser.parse_args()
    check(options.output.resolve(), package_only=options.package_only, dmg=options.dmg)
