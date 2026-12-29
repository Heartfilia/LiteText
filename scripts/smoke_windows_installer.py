#!/usr/bin/env python3
"""Exercise both languages and the real user-level installer on a disposable Windows runner."""
import argparse
import hashlib
import json
import os
from pathlib import Path
import shutil
import subprocess
import tempfile
import time
from release_names import installer_name, package_name

SILENT = ("/VERYSILENT", "/SUPPRESSMSGBOXES", "/NORESTART", "/SP-")
EXE = "LiteText.exe"
MARKER = ".litetext-version"


def check(condition, message):
    if not condition:
        raise RuntimeError(message)


def check_tag(path, tag):
    # Do not decode with utf-8-sig or strip spaces: both would mask bad markers.
    check(path.read_bytes().rstrip(b"\r\n") == tag.encode("ascii"), f"Incorrect tag in {path}")


def digest(path):
    with path.open("rb") as stream:
        return hashlib.file_digest(stream, "sha256").digest()


def smoke_updater(work, arch, helper, launcher, logs):
    # Two small binaries make the running version (and a byte-for-byte restore)
    # observable independently of the helper's own status and log messages.
    old, new = "v1.0.0", "v1.1.0-rc.1+Smoke"
    target = {"amd64": "x86_64", "arm64": "aarch64"}[arch] + "-pc-windows-msvc"
    probes = {}
    for version in [old, new]:
        probes[version] = work / f"{version}.exe"
        subprocess.run(["rustc", "--edition", "2024", "--target", target, "windows/update_probe.rs",
                        "-o", probes[version]], env=dict(os.environ, PROBE_VERSION=version), check=True)
    for managed in [False, True]:
        for fail in [False, True]:
            name = ("installed" if managed else "portable") + ("-rollback" if fail else "-update")
            root = work / ("更新 " + name)
            root.mkdir()
            entry = root / EXE
            original = entry
            if managed:
                shutil.copyfile(launcher, entry)
                original = root / "versions" / old / EXE
                original.parent.mkdir(parents=True)
                (original.parent / MARKER).write_bytes(old.encode())
                (root / "current.txt").write_bytes(old.encode())
            shutil.copyfile(probes[old], original)
            profile = root / "profile"
            scratch = profile / ".litetext"
            stage = scratch / ".litetext-stage-Smoke1"
            stage.mkdir(parents=True)
            staged = stage / "litetext.exe"
            shutil.copyfile(probes[new], staged)
            lock = scratch / ".litetext-update.lock"
            lock.touch()
            plan = dict(target=str(original), staged=str(staged), managed=managed, version=new,
                        backup=str(stage / "previous"), lock=str(lock),
                        status=str(root / "startup-result"), runtime_lock=str(root / "runtime_lock"),
                        ack=str(root / "startup-ack"))
            (root / "plan.json").write_text(json.dumps(plan), encoding="utf-8")
            env = os.environ.copy()
            env["USERPROFILE"] = str(profile)
            env.pop("PROBE_FAIL", None)
            if fail:
                env["PROBE_FAIL"] = "1"
            try:
                subprocess.run([original, "handoff", helper], cwd=root, env=env, check=True, timeout=25)
                expected = old if fail else new
                status = root / "startup-result"
                receipt = root / ("reopened" if fail else "confirmed")
                deadline = time.monotonic() + 55
                while time.monotonic() < deadline:
                    if status.exists() and status.stat().st_size and receipt.exists() and receipt.stat().st_size:
                        break
                    time.sleep(0.05)
                else:
                    detail = status.read_text(encoding="utf-8") if status.exists() else "no result"
                    raise RuntimeError(f"{name}: missing update result or restart: {detail}")
                message = status.read_text(encoding="utf-8")
                check(("rolled back" if fail else f"Updated to {new}") in message, f"{name}: {message}")
                shared = scratch / "update-result.txt"
                if fail:
                    check(shared.read_text(encoding="utf-8") == message, "Missing rollback notice")
                else:
                    check(not shared.exists(), "Shared status must not expose the success receipt")
                check_tag(root / "candidate", new)
                check_tag(receipt, expected)
                subprocess.run([entry, "--litetext-print-version", root / "version"], cwd=root, check=True, timeout=15)
                check_tag(root / "version", expected)
                check(stage.exists() == fail, "Unexpected update stage retention")
                if managed:
                    check_tag(root / "current.txt", expected)
                    if fail:
                        check(digest(original) == digest(probes[old]), "Previous editor changed")
                    else:
                        check(not original.parent.exists(), "Previous version still installed")
                else:
                    if fail:
                        check(digest(stage / "previous") == digest(probes[old]), "Invalid portable backup")
                    check(digest(original) == digest(probes[expected]), "Unexpected portable contents")
            finally:
                if (scratch / "update-install.log").exists():
                    shutil.copyfile(scratch / "update-install.log", logs / f"{name}.log")


def smoke(work, arch, tag):
    import winreg

    setup = Path("dist", installer_name(tag, arch)).resolve(strict=True)
    portable = Path("dist", package_name(tag, "windows", arch)).resolve(strict=True)
    logs = Path("smoke-results").resolve()
    logs.mkdir(exist_ok=True)
    menu = r"Software\Classes\*\shell\LiteText\command"
    root = work / "LiteText 安装 test"
    root.mkdir()
    launcher = root / EXE
    pointer = root / "current.txt"
    versions = root / "versions"
    original = versions / tag

    def install(name, language="english", reject=False):
        result = subprocess.run([setup, *SILENT, f"/DIR={root}", f"/LANG={language}",
                                 "/TASKS=desktopicon,contextmenu", f"/LOG={logs / (name + '.log')}"], timeout=90)
        if reject:
            check(result.returncode != 0, f"Installer accepted {name}")
        else:
            result.check_returncode()
            check_tag(pointer, tag)
            check_tag(original / MARKER, tag)
            check(digest(original / EXE) == digest(portable), "Installed editor differs from portable")
            check(digest(launcher) != digest(portable), "Missing stable launcher")
            with winreg.OpenKey(winreg.HKEY_CURRENT_USER, menu) as key:
                command = winreg.QueryValueEx(key, "")[0]
                check(command == f'"{launcher}" "%1"', f"Incorrect context menu: {command}")

    def launch(step):
        output = work / f"{step} 版本.txt"
        subprocess.run([launcher, "--litetext-print-version", output], check=True, timeout=20)
        check_tag(output, tag)

    # Reject an unrelated folder even when /DIR bypasses the interactive wizard.
    launcher.write_bytes(b"user file")
    install("foreign", reject=True)
    check(launcher.read_bytes() == b"user file" and list(root.iterdir()) == [launcher], "Modified foreign folder")
    launcher.rename(work / "user file")
    install("install", "chinesesimplified")
    launch("initial")
    smoke_updater(work, arch, portable, launcher, logs)

    # Simulate the in-app updater. Hide the old editor to prove the launcher
    # really follows current.txt rather than launching a hard-coded version.
    updated = versions / ("v99.0.0-rc.1+Test" if tag != "v99.0.0-rc.1+Test" else "v99.0.1")
    updated.mkdir()
    shutil.copyfile(portable, updated / EXE)
    (updated / MARKER).write_bytes(updated.name.encode() + b"\r\n")
    temp = root / "new-pointer"
    temp.write_bytes(updated.name.encode() + b"\n")
    temp.replace(pointer)
    previous = work / "previous.exe"
    (original / EXE).rename(previous)
    launch("updated")
    previous.rename(original / EXE)
    install("upgrade")
    launch("reinstalled")

    # Uninstall must not treat every child of versions as a managed release.
    (updated / "notes.txt").write_bytes(b"keep")
    foreign = versions / "v98.0.0-foreign"
    foreign.mkdir()
    (foreign / MARKER).write_bytes(b"v1.0.0")
    (foreign / EXE).write_bytes(b"unrelated")
    (root / "settings.json").write_bytes(b"keep")
    outside = work / "outside"
    outside.mkdir()
    (outside / MARKER).write_bytes(b"v97.0.0-linked")
    (outside / EXE).write_bytes(b"external")
    subprocess.run(["cmd.exe", "/d", "/c", "mklink", "/J", versions / "v97.0.0-linked", outside], check=True)
    uninstall, = root.glob("unins*.exe")
    subprocess.run([uninstall, *SILENT, f"/LOG={logs / 'uninstall.log'}"], check=True, timeout=60)
    for path in [launcher, pointer, original / EXE, original / MARKER, updated / EXE, updated / MARKER]:
        check(not path.exists(), f"Uninstall left {path}")
    check((updated / "notes.txt").read_bytes() == b"keep", "Deleted notes")
    check((root / "settings.json").read_bytes() == b"keep", "Deleted settings")
    check((foreign / EXE).read_bytes() == b"unrelated" and (foreign / MARKER).is_file(), "Deleted unowned version")
    check((outside / EXE).read_bytes() == b"external" and (outside / MARKER).is_file(), "Followed junction")
    try:
        winreg.OpenKey(winreg.HKEY_CURRENT_USER, menu).Close()
    except FileNotFoundError:
        pass
    else:
        raise RuntimeError("Context menu not removed")


def cleanup_workdir(work):
    # Inno's uninstaller can still be locked briefly after subprocess.run returns.
    # Retry only cleanup, never the installation, uninstallation or assertions.
    deadline = time.monotonic() + 20
    warned = False
    while True:
        try:
            work.cleanup()
            return
        except OSError as error:
            remaining = deadline - time.monotonic()
            if getattr(error, "winerror", None) not in (5, 32, 33) or remaining <= 0:
                raise
            if not warned:
                print(f"Waiting for Windows to release installer test files: {error}", flush=True)
                warned = True
            time.sleep(min(0.5, remaining))


def run_smoke(arch, tag):
    work = tempfile.TemporaryDirectory(prefix="litetext-setup-")
    try:
        smoke(Path(work.name), arch, tag)
    finally:
        cleanup_workdir(work)
    print(f"Windows installer smoke passed: {arch} {tag}")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--arch", choices=["amd64", "arm64"], required=True)
    args = parser.parse_args()
    if os.name != "nt" or os.getenv("GITHUB_ACTIONS") != "true":
        parser.error("Only run in a disposable Windows Actions user profile")
    run_smoke(args.arch, os.environ["LITETEXT_VERSION"])
