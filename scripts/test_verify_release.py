import hashlib
import json
import pathlib
import tempfile
import unittest

from release_names import installer_name, package_name
from verify_release import EXPECTED_PLATFORMS, prepare_publication, verify_release


class VerifyReleaseTest(unittest.TestCase):
    version = "v1.2.3-beta.1"
    commit = "a" * 40

    def setUp(self):
        self.temporary = tempfile.TemporaryDirectory()
        self.addCleanup(self.temporary.cleanup)
        self.directory = pathlib.Path(self.temporary.name)
        for (os_name, arch), target in EXPECTED_PLATFORMS.items():
            artifact = self.directory / package_name(self.version, os_name, arch)
            artifact.write_bytes(target.encode())
            metadata = {
                "version": self.version, "tag": self.version, "commit": self.commit,
                "os": os_name, "arch": arch, "target": target, "artifact": artifact.name,
                "sha256": hashlib.sha256(artifact.read_bytes()).hexdigest(),
            }
            if os_name == "windows":
                installer = self.directory / installer_name(self.version, arch)
                installer.write_bytes(f"fake setup {arch}".encode())
                metadata["installer"] = installer.name
                metadata["installer_sha256"] = hashlib.sha256(installer.read_bytes()).hexdigest()
            (self.directory / f"build-info-{os_name}-{arch}.json").write_text(json.dumps(metadata), encoding="utf-8")

    def verify(self):
        return verify_release(self.directory, self.version, self.commit)

    def test_matching_release_passes(self):
        self.assertEqual({p.name for p in self.verify()}, {
            "LiteText-v1.2.3-beta.1-macos-arm64.dmg", "LiteText-v1.2.3-beta.1-macos-amd64.dmg",
            "LiteText-v1.2.3-beta.1-linux-amd64.zip",
            "LiteText-v1.2.3-beta.1-windows-amd64-portable.exe", "LiteText-v1.2.3-beta.1-windows-arm64-portable.exe",
            "LiteText-v1.2.3-beta.1-windows-amd64-setup.exe", "LiteText-v1.2.3-beta.1-windows-arm64-setup.exe",
        })

    def test_publication_includes_only_updater_aliases_and_exact_hashes(self):
        originals = {p.name for p in self.verify()}
        files = prepare_publication(self.directory, self.version, self.commit)
        aliases = {
            "LiteText-macos-arm64.dmg": "macos-arm64.dmg",
            "LiteText-macos-x64.dmg": "macos-amd64.dmg",
            "LiteText-linux-x64.zip": "linux-amd64.zip",
            "LiteText-windows-x64.exe": "windows-amd64-portable.exe",
            "LiteText-windows-arm64.exe": "windows-arm64-portable.exe",
        }
        self.assertEqual({p.name for p in files}, originals | aliases.keys())
        lines = (self.directory / "SHA256SUMS").read_text(encoding="ascii").splitlines()
        self.assertEqual(lines, sorted(
            (f"{hashlib.sha256(p.read_bytes()).hexdigest()}  {p.name}" for p in files),
            key=lambda line: line.split()[1]))
        for alias, suffix in aliases.items():
            self.assertEqual((self.directory / alias).read_bytes(),
                             (self.directory / f"LiteText-{self.version}-{suffix}").read_bytes())

    def test_unverified_legacy_assets_block_publication(self):
        (self.directory / "LiteText-windows-x64.exe").write_bytes(b"stale")
        with self.assertRaisesRegex(ValueError, "Unexpected release artifacts"):
            prepare_publication(self.directory, self.version, self.commit)
        self.assertFalse((self.directory / "SHA256SUMS").exists())

    def test_intel_mac_metadata_cannot_use_apple_silicon_target(self):
        info = self.directory / "build-info-macos-amd64.json"
        metadata = json.loads(info.read_text(encoding="utf-8"))
        self.assertEqual(metadata["target"], "x86_64-apple-darwin")
        metadata["target"] = "aarch64-apple-darwin"
        info.write_text(json.dumps(metadata), encoding="utf-8")
        with self.assertRaisesRegex(ValueError, "build-info-macos-amd64.json: target mismatch"):
            self.verify()

    def test_installer_hash_mismatch_rejected(self):
        (self.directory / installer_name(self.version, "arm64")).write_bytes(b"different setup")
        with self.assertRaisesRegex(ValueError, "arm64-setup.exe: sha256 mismatch"):
            self.verify()

    def test_missing_installer_rejected(self):
        installer = self.directory / installer_name(self.version, "amd64")
        self.assertEqual(installer.parent, pathlib.Path(self.temporary.name))
        installer.unlink()
        with self.assertRaisesRegex(ValueError, "Missing platform artifact: .*windows-amd64-setup.exe"):
            self.verify()

    def test_renamed_installer_rejected(self):
        info = self.directory / "build-info-windows-arm64.json"
        metadata = json.loads(info.read_text(encoding="utf-8"))
        metadata["installer"] = installer_name(self.version, "amd64")
        info.write_text(json.dumps(metadata), encoding="utf-8")
        with self.assertRaisesRegex(ValueError, "installer mismatch"):
            self.verify()

    def test_extra_installer_rejected(self):
        (self.directory / "unexpected.exe").write_bytes(b"extra")
        with self.assertRaisesRegex(ValueError, "Unexpected release artifacts"):
            self.verify()

    def test_version_mismatch_rejected(self):
        with self.assertRaisesRegex(ValueError, "version mismatch"):
            verify_release(self.directory, "v9.9.9", self.commit)

    def test_commit_mismatch_rejected(self):
        with self.assertRaisesRegex(ValueError, "commit mismatch"):
            verify_release(self.directory, self.version, "b" * 40)

    def test_hash_mismatch_rejected(self):
        (self.directory / package_name(self.version, "linux", "amd64")).write_bytes(b"changed binary")
        with self.assertRaisesRegex(ValueError, "sha256 mismatch"):
            self.verify()

    def test_missing_platform_rejected(self):
        # Explicit, fixed temporary path owned by this test.
        metadata = self.directory / "build-info-linux-amd64.json"
        self.assertEqual(metadata.parent, pathlib.Path(self.temporary.name))
        metadata.unlink()
        with self.assertRaisesRegex(ValueError, "Missing platform metadata"):
            self.verify()

    def test_missing_artifact_rejected(self):
        artifact = self.directory / package_name(self.version, "linux", "amd64")
        self.assertEqual(artifact.parent, pathlib.Path(self.temporary.name))
        artifact.unlink()
        with self.assertRaisesRegex(ValueError, "Missing platform artifact"):
            self.verify()


if __name__ == "__main__":
    unittest.main()
