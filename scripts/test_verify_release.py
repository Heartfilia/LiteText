import hashlib
import json
import pathlib
import tempfile
import unittest

from verify_release import EXPECTED_PLATFORMS, verify_release


class VerifyReleaseTest(unittest.TestCase):
    version = "v1.2.3-beta.1"
    commit = "a" * 40

    def setUp(self):
        self.temporary = tempfile.TemporaryDirectory()
        self.addCleanup(self.temporary.cleanup)
        self.directory = pathlib.Path(self.temporary.name)
        for (os_name, arch), (target, extension) in EXPECTED_PLATFORMS.items():
            artifact = self.directory / f"LiteText-{os_name}-{arch}.{extension}"
            artifact.write_bytes(b"fake binary package")
            metadata = {
                "version": self.version, "tag": self.version, "commit": self.commit,
                "os": os_name, "arch": arch, "target": target, "artifact": artifact.name,
                "sha256": hashlib.sha256(artifact.read_bytes()).hexdigest(),
            }
            (self.directory / f"build-info-{os_name}-{arch}.json").write_text(json.dumps(metadata), encoding="utf-8")

    def verify(self):
        return verify_release(self.directory, self.version, self.commit)

    def test_matching_release_passes(self):
        self.assertEqual(len(self.verify()), 3)

    def test_version_mismatch_rejected(self):
        with self.assertRaisesRegex(ValueError, "version mismatch"):
            verify_release(self.directory, "v9.9.9", self.commit)

    def test_commit_mismatch_rejected(self):
        with self.assertRaisesRegex(ValueError, "commit mismatch"):
            verify_release(self.directory, self.version, "b" * 40)

    def test_hash_mismatch_rejected(self):
        (self.directory / "LiteText-linux-x64.zip").write_bytes(b"changed binary")
        with self.assertRaisesRegex(ValueError, "sha256 mismatch"):
            self.verify()

    def test_missing_platform_rejected(self):
        # Explicit, fixed temporary path owned by this test.
        metadata = self.directory / "build-info-linux-x64.json"
        self.assertEqual(metadata.parent, pathlib.Path(self.temporary.name))
        metadata.unlink()
        with self.assertRaisesRegex(ValueError, "Missing platform metadata"):
            self.verify()

    def test_missing_artifact_rejected(self):
        artifact = self.directory / "LiteText-linux-x64.zip"
        self.assertEqual(artifact.parent, pathlib.Path(self.temporary.name))
        artifact.unlink()
        with self.assertRaisesRegex(ValueError, "Missing platform artifact"):
            self.verify()


if __name__ == "__main__":
    unittest.main()
