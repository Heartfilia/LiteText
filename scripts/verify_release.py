#!/usr/bin/env python3
"""Fail closed before publishing the complete, same-version/same-commit release."""
import argparse
import hashlib
import json
import pathlib


EXPECTED_PLATFORMS = {
    ("macos", "arm64"): ("aarch64-apple-darwin", "dmg"),
    ("macos", "x64"): ("x86_64-apple-darwin", "dmg"),
    ("linux", "x64"): ("x86_64-unknown-linux-gnu", "zip"),
    ("windows", "x64"): ("x86_64-pc-windows-msvc", "exe"),
    ("windows", "arm64"): ("aarch64-pc-windows-msvc", "exe"),
}


def verify_release(directory, version, commit):
    """Validate release inputs without changing files; return artifact paths."""
    directory = pathlib.Path(directory)
    artifacts = []
    expected_metadata = set()
    for (os_name, arch), (target, extension) in EXPECTED_PLATFORMS.items():
        metadata_path = directory / f"build-info-{os_name}-{arch}.json"
        expected_metadata.add(metadata_path.name)
        if not metadata_path.is_file():
            raise ValueError(f"Missing platform metadata: {metadata_path.name}")
        metadata = json.loads(metadata_path.read_text(encoding="utf-8"))
        name = f"LiteText-{os_name}-{arch}.{extension}"
        expected = {
            "version": version, "tag": version, "commit": commit,
            "os": os_name, "arch": arch, "target": target, "artifact": name,
        }
        for key, value in expected.items():
            if metadata.get(key) != value:
                raise ValueError(f"{metadata_path.name}: {key} mismatch")
        packages = [(name, "sha256")]
        if os_name == "windows":
            installer = f"LiteText-Setup-{arch}.exe"
            if metadata.get("installer") != installer:
                raise ValueError(f"{metadata_path.name}: installer mismatch")
            packages.append((installer, "installer_sha256"))
        for filename, digest_key in packages:
            artifact = directory / filename
            if not artifact.is_file():
                raise ValueError(f"Missing platform artifact: {filename}")
            if hashlib.sha256(artifact.read_bytes()).hexdigest() != metadata.get(digest_key):
                raise ValueError(f"{filename}: sha256 mismatch")
            artifacts.append(artifact)
    actual_metadata = {path.name for path in directory.glob("build-info-*.json")}
    if actual_metadata != expected_metadata:
        raise ValueError("Unexpected platform metadata")
    actual_artifacts = {path.name for path in directory.iterdir() if path.suffix in {".dmg", ".zip", ".exe"}}
    if actual_artifacts != {path.name for path in artifacts}:
        raise ValueError("Unexpected release artifacts")
    return artifacts


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--dist", default="dist")
    parser.add_argument("--version", required=True)
    parser.add_argument("--commit", required=True)
    args = parser.parse_args()
    try:
        verified = verify_release(args.dist, args.version, args.commit)
    except (ValueError, OSError) as error:
        parser.exit(1, f"Release verification failed: {error}\n")
    print(f"Verified {len(verified)} release artifacts for {args.version} ({args.commit})")
