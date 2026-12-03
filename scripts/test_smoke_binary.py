import unittest
from smoke_binary import REQUIRED, validate


class SmokeValidationTest(unittest.TestCase):
    def good(self):
        return {"ok": True, "version": "v1.2.3", "commit": "a" * 40,
                "os": "windows", "arch": "x86_64", "frames": 4, "checks": sorted(REQUIRED)}

    def test_accepts_complete_report(self):
        validate(self.good(), "v1.2.3", "a" * 40, "windows", "x86_64")

    def test_rejects_wrong_identity_missing_features_and_startup_failure(self):
        for key, value in [("version", "v1.2.2"), ("commit", "b" * 40), ("os", "macos"),
                           ("arch", "aarch64"), ("ok", False), ("frames", 0), ("checks", [])]:
            report = self.good()
            report[key] = value
            with self.subTest(key=key), self.assertRaises(ValueError):
                validate(report, "v1.2.3", "a" * 40, "windows", "x86_64")
