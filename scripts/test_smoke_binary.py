import unittest
from smoke_binary import ISOLATION, REQUIRED, validate


class SmokeValidationTest(unittest.TestCase):
    def good(self):
        return {"ok": True, "version": "v1.2.3", "commit": "a" * 40,
                "os": "windows", "arch": "x86_64", "frames": 120, "checks": sorted(REQUIRED),
                "input_mode": "native_eframe_synthetic_egui", "manual_acceptance": False,
                "isolation": dict(ISOLATION), "settings_scroll_inputs": 4,
                "not_covered": ["human_visual_review", "native_folder_picker",
                                "OS_keyboard_and_pointer_delivery", "restart_process"]}

    def test_accepts_complete_report(self):
        validate(self.good(), "v1.2.3", "a" * 40, "windows", "x86_64")

    def test_rejects_wrong_identity_missing_features_and_startup_failure(self):
        for key, value in [("version", "v1.2.2"), ("commit", "b" * 40), ("os", "macos"),
                           ("arch", "aarch64"), ("ok", False), ("frames", 0), ("checks", [])]:
            report = self.good()
            report[key] = value
            with self.subTest(key=key), self.assertRaises(ValueError):
                validate(report, "v1.2.3", "a" * 40, "windows", "x86_64")

    def test_rejects_old_smoke_and_misrepresented_manual_acceptance(self):
        for key, value in [("input_mode", None), ("manual_acceptance", True),
                           ("settings_scroll_inputs", 0), ("settings_scroll_inputs", True),
                           ("not_covered", []), ("isolation", {})]:
            report = self.good()
            report[key] = value
            with self.subTest(key=key), self.assertRaises(ValueError):
                validate(report, "v1.2.3", "a" * 40, "windows", "x86_64")
        report = self.good()
        report["checks"] = [check for check in REQUIRED if not check.startswith("native_settings_")]
        with self.assertRaises(ValueError):
            validate(report, "v1.2.3", "a" * 40, "windows", "x86_64")

    def test_rejects_user_paths_documents_and_global_input(self):
        for key, value in [("temporary_preferences", False), ("temporary_scratch", False),
                           ("fresh_app", False), ("documents_opened", 1), ("global_input", True),
                           ("documents_opened", False)]:
            report = self.good()
            report["isolation"][key] = value
            with self.subTest(key=key), self.assertRaises(ValueError):
                validate(report, "v1.2.3", "a" * 40, "windows", "x86_64")
