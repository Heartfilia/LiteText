"""Measure isolated debug or release test processes on macOS; see docs/PERFORMANCE.md."""

import argparse
import json
import os
from pathlib import Path
import re
import subprocess
import sys
import tempfile


ROOT = Path(__file__).resolve().parents[1]
MIB = 1024 * 1024


def test_binary(release=False):
    # Do not count Cargo, compilation or the linker towards the peak RSS.
    output = subprocess.check_output(
        [
            "cargo", "+1.100.0", "test", "--locked", "--bin", "litetext", "--no-run",
            *(["--release"] if release else []),
            "--message-format=json-render-diagnostics",
        ],
        cwd=ROOT,
        text=True,
    )
    for line in output.splitlines():
        item = json.loads(line)
        if (item.get("executable") and item["target"]["name"] == "litetext"
                and item["profile"]["test"]):
            return item["executable"]
    raise RuntimeError("No LiteText test executable reported by Cargo")


def run(binary, test, folder, log=None, paste_mib=None):
    env = dict(os.environ, HOME=str(folder), USERPROFILE=str(folder), TMPDIR=str(folder),
               XDG_DATA_HOME=str(folder / "data"), LC_ALL="C")
    env.pop("LITETEXT_TIMINGS", None)
    env.pop("LITETEXT_BENCH_FILE", None)
    env.pop("LT_PASTE_MIB", None)
    if paste_mib is not None:
        env["LT_PASTE_MIB"] = str(paste_mib)
    if log:
        env["LITETEXT_BENCH_FILE"] = str(log)
    print(f"\n{test}" + (f" {log.name}" if log else ""), flush=True)
    result = subprocess.run(
        [
            "/usr/bin/time", "-l", binary, "--exact", test, "--ignored", "--nocapture",
            "--test-threads=1",
        ],
        cwd=folder,
        env=env,
        text=True,
        capture_output=True,
    )
    if result.returncode or "test result: ok. 1 passed;" not in result.stdout:
        raise RuntimeError(result.stdout + result.stderr)
    peak = re.search(r"^\s*(\d+)\s+maximum resident set size", result.stderr, re.M)
    if not peak:
        raise RuntimeError(result.stderr)
    for line in result.stderr.splitlines():
        if " real " in line:
            break
        if not line.startswith("open:"):  # Test-only open path, not the real loader.
            print(line)
    print(f"peak RSS: {int(peak[1]) / MIB:.2f} MiB", flush=True)


def suite(binary, stress=False):
    row = "2026-01-01 00:00:00 INFO 中文🙂 ".encode().ljust(254, b"x") + b"\r\n"
    block = row * (MIB // 256)
    with tempfile.TemporaryDirectory(prefix="litetext-perf-") as tmp:
        folder = Path(tmp).resolve()
        if stress:
            run(binary, "perf::resources::benchmark_mixed_tabs", folder)
            for size in (4, 8, 16, 32):
                run(binary, "perf::resources::benchmark_paste_frame", folder, paste_mib=size)
            return
        run(binary, "perf::resources::benchmark_empty_workspace", folder)
        run(binary, "perf::resources::benchmark_tab_release", folder)
        run(binary, "perf::resources::benchmark_tab_switches", folder)
        for size in (3, 32, 128):
            log = folder / f"{size}MiB.log"
            with log.open("xb") as output:
                for _ in range(size):
                    output.write(block)
            run(binary, "perf::tests::benchmark_large_file_load", folder, log)
            if size == 3:
                run(binary, "tests::benchmark_user_log_editor", folder, log)
        run(binary, "large_editor::tests::benchmark_large_incremental_edits", folder)
        run(binary, "perf::tests::benchmark_session_restore", folder)
        run(binary, "perf::tests::benchmark_middle_input", folder)
        run(binary, "perf::tests::benchmark_middle_paste", folder)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--release", action="store_true", help="build the test executable with the release profile")
    parser.add_argument("--stress", action="store_true", help="run mixed-tab and 4–32 MiB paste frame tests only")
    parser.add_argument("--runs", type=int, default=1, help="number of independent runs")
    args = parser.parse_args()
    if args.runs < 1:
        parser.error("--runs must be positive")
    if sys.platform != "darwin":
        sys.exit("macOS only: requires BSD time -l with RSS in bytes")
    binary = test_binary(args.release)
    print("Profile:", "release" if args.release else "test", flush=True)
    for n in range(args.runs):
        print(f"Run {n + 1}/{args.runs}", flush=True)
        suite(binary, args.stress)


if __name__ == "__main__":
    main()
