#!/usr/bin/env python3
"""Smoke-test the installer and uninstaller on an isolated Windows CI runner."""
import argparse
import hashlib
import os
from pathlib import Path
import subprocess
import tempfile
import time
import tomllib
import winreg
import zipfile

ROOT = Path(__file__).resolve().parents[1]
UNINSTALL_KEY = r"Software\Microsoft\Windows\CurrentVersion\Uninstall\Bear.Desktop"
REGISTRY_ACCESS = winreg.KEY_READ | winreg.KEY_WOW64_64KEY


def uninstall_info():
    try:
        key = winreg.OpenKey(winreg.HKEY_CURRENT_USER, UNINSTALL_KEY, 0, REGISTRY_ACCESS)
    except FileNotFoundError:
        return None
    with key:
        return {
            name: winreg.QueryValueEx(key, name)[0]
            for name in ("DisplayName", "DisplayVersion", "InstallLocation", "UninstallString")
        }


def check(target):
    version = tomllib.loads((ROOT / "Cargo.toml").read_text(encoding="utf-8"))["package"]["version"]
    name = f"bear-{version}-{target}"
    output = ROOT / "target" / "distribution"
    installer = output / f"{name}-setup.exe"
    with zipfile.ZipFile(output / f"{name}.zip") as archive:
        hashes = {
            filename: hashlib.sha256(archive.read(f"{name}/{filename}")).digest()
            for filename in ("bear.exe", "LICENSE.txt", "Rust-library.html", "Third-party notices.txt")
        }
    shortcut = Path(os.environ["APPDATA"]) / "Microsoft/Windows/Start Menu/Programs/Bear.lnk"
    if uninstall_info() is not None or shortcut.exists():
        raise RuntimeError("Use an isolated Windows CI runner with no existing Bear installation")

    with tempfile.TemporaryDirectory() as tmp:
        install_dir = Path(tmp) / "Bear install smoke"
        # NSIS requires the /D value last and unquoted, even when it contains spaces.
        subprocess.run(f'"{installer}" /S /D={install_dir}', check=True, timeout=120)
        try:
            assert {file.name for file in install_dir.iterdir()} == {*hashes, "Uninstall.exe"}
            for filename, expected in hashes.items():
                assert hashlib.sha256((install_dir / filename).read_bytes()).digest() == expected, filename
            assert shortcut.is_file(), "Start Menu shortcut missing"
            assert uninstall_info() == {
                "DisplayName": "Bear",
                "DisplayVersion": version,
                "InstallLocation": str(install_dir),
                "UninstallString": f'"{install_dir / "Uninstall.exe"}"',
            }
            sentinel = install_dir / "unrelated-user-file.txt"
            sentinel.write_text("must survive", encoding="utf-8")
            subprocess.run(f'"{installer}" /S /D={install_dir}', check=True, timeout=120)
            assert sentinel.read_text(encoding="utf-8") == "must survive"
        finally:
            if (install_dir / "Uninstall.exe").exists():
                subprocess.run([install_dir / "Uninstall.exe", "/S"], check=True, timeout=120)
                # NSIS may continue in its temporary uninstaller process.
                deadline = time.monotonic() + 30
                while time.monotonic() < deadline and (
                    any((install_dir / f).exists() for f in (*hashes, "Uninstall.exe"))
                    or shortcut.exists()
                    or uninstall_info() is not None
                ):
                    time.sleep(0.2)

        assert {file.name for file in install_dir.iterdir()} == {sentinel.name}
        assert sentinel.read_text(encoding="utf-8") == "must survive"
        assert not shortcut.exists() and uninstall_info() is None
    print(f"Verified Bear {version} {target} install, reinstall and uninstall")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("target", choices=("x86_64-pc-windows-msvc", "aarch64-pc-windows-msvc"))
    check(parser.parse_args().target)
