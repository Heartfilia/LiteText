import unittest
from unittest.mock import Mock, patch

from smoke_windows_installer import cleanup_workdir, run_smoke


def locked(code=5):
    error = PermissionError("unins000.exe")
    error.winerror = code
    return error


class InstallerCleanupTest(unittest.TestCase):
    def test_retry_only_cleanup_before_reporting_success(self):
        with (patch("smoke_windows_installer.tempfile.TemporaryDirectory") as directory,
              patch("smoke_windows_installer.smoke") as smoke,
              patch("smoke_windows_installer.time.sleep") as sleep,
              patch("builtins.print") as output):
            work = directory.return_value
            work.name = "test-directory"

            def cleanup():
                self.assertNotIn("smoke passed", str(output.call_args_list))
                if work.cleanup.call_count <= 3:
                    raise locked((5, 32, 33)[work.cleanup.call_count - 1])

            work.cleanup.side_effect = cleanup
            run_smoke("arm64", "v1.0.0")
            smoke.assert_called_once()
            self.assertEqual(work.cleanup.call_count, 4)
            self.assertEqual(sleep.call_count, 3)
            output.assert_called_with("Windows installer smoke passed: arm64 v1.0.0")

    def test_persistent_lock_fails_without_reporting_success(self):
        with (patch("smoke_windows_installer.tempfile.TemporaryDirectory") as directory,
              patch("smoke_windows_installer.smoke"),
              patch("smoke_windows_installer.time.monotonic", side_effect=[0, 0, 20]),
              patch("smoke_windows_installer.time.sleep") as sleep,
              patch("builtins.print") as output):
            work = directory.return_value
            work.name = "test-directory"
            work.cleanup.side_effect = locked()
            with self.assertRaisesRegex(PermissionError, "unins000"):
                run_smoke("arm64", "v1.0.0")
            sleep.assert_called_once()
            self.assertNotIn("smoke passed", str(output.call_args_list))

    def test_other_errors_are_not_retried(self):
        work = Mock()
        work.cleanup.side_effect = OSError("unexpected cleanup error")
        with self.assertRaisesRegex(OSError, "unexpected cleanup error"):
            cleanup_workdir(work)
        work.cleanup.assert_called_once()

    def test_smoke_failure_still_cleans_up_and_propagates(self):
        with (patch("smoke_windows_installer.tempfile.TemporaryDirectory") as directory,
              patch("smoke_windows_installer.smoke", side_effect=RuntimeError("Deleted notes")),
              patch("builtins.print") as output):
            directory.return_value.name = "test-directory"
            with self.assertRaisesRegex(RuntimeError, "Deleted notes"):
                run_smoke("amd64", "v1.0.0")
            directory.return_value.cleanup.assert_called_once()
            output.assert_not_called()
