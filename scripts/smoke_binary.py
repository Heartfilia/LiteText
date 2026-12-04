#!/usr/bin/env python3
"""Launch the actual binary with bounded timeout and validate the report.
The child uses the explicit CI entry point, never normal persistence paths.
"""
import argparse
import json
import pathlib
import subprocess

REQUIRED = {"format_sql", "markdown_export", "language_groups", "command_palette", "multi_caret", "editor_and_multiline_tabs_render"}


def validate(report, version, commit, os_name, arch):
    if report.get("ok") is not True:
        raise ValueError(f"Smoke failed: {report}")
    for key, expected in {"version": version, "commit": commit, "os": os_name, "arch": arch}.items():
        if report.get(key) != expected:
            raise ValueError(f"Build identity mismatch: {key}: {report.get(key)!r} != {expected!r}")
    if report.get("frames", 0) < 4:
        raise ValueError("Native window did not render four frames")
    if not REQUIRED.issubset(set(report.get("checks", []))):
        raise ValueError("Required feature checks missing")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--binary", required=True)
    parser.add_argument("--output", required=True)
    parser.add_argument("--version", required=True)
    parser.add_argument("--commit", required=True)
    parser.add_argument("--os", required=True)
    parser.add_argument("--arch", required=True)
    args = parser.parse_args()
    output = pathlib.Path(args.output).resolve()
    output.mkdir(parents=True, exist_ok=True)
    report = output / "report.json"
    # Every invocation uses a fresh report path; reject stale evidence.
    if report.exists():
        raise SystemExit("Report already exists; use a new output directory")
    try:
        with (output / "stdout.log").open("wb") as stdout, (output / "stderr.log").open("wb") as stderr:
            subprocess.run([str(pathlib.Path(args.binary).resolve()), "--litetext-ci-smoke", str(report)],
                           stdout=stdout, stderr=stderr, timeout=90, check=True)
    except (subprocess.CalledProcessError, subprocess.TimeoutExpired):
        for name in ("stderr.log", "stdout.log", "report.json"):
            path = output / name
            if path.is_file():
                print(f"--- {name} ---", flush=True)
                print(path.read_text(encoding="utf-8", errors="replace")[-24000:], flush=True)
        raise
    validate(json.loads(report.read_text(encoding="utf-8")), args.version, args.commit, args.os, args.arch)
    print(f"Native smoke passed: {args.os}/{args.arch} {args.version} {args.commit}")


if __name__ == "__main__":
    main()
