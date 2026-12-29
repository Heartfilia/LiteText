import contextlib
import io
import json
import os
from pathlib import Path
import subprocess
import tempfile
import unittest
from unittest import mock

import benchmark_macos as bench


class BenchmarkTest(unittest.TestCase):
    def test_stress_uses_independent_processes_for_every_size(self):
        with mock.patch.object(bench, "run") as run:
            bench.suite("tests", stress=True)
        self.assertEqual(run.call_count, 5)
        self.assertEqual(run.call_args_list[0].args[1], "perf::resources::benchmark_mixed_tabs")
        self.assertEqual([call.kwargs["paste_mib"] for call in run.call_args_list[1:]],
                         [4, 8, 16, 32])

    def test_profiles_only_select_the_test_executable(self):
        def artifact(test):
            return json.dumps({"target": {"name": "litetext"}, "profile": {"test": test},
                               "executable": "tests" if test else "app"})

        for release in (False, True):
            with mock.patch.object(subprocess, "check_output") as cargo:
                cargo.return_value = artifact(False) + "\n" + artifact(True)
                self.assertEqual(bench.test_binary(release), "tests")
                args = cargo.call_args.args[0]
                self.assertEqual("--release" in args, release)
                self.assertIn("--no-run", args)
                cargo.return_value = artifact(False)
                with self.assertRaises(RuntimeError):
                    bench.test_binary(release)

    def test_run_isolates_user_directories_and_rejects_a_skipped_test(self):
        with tempfile.TemporaryDirectory() as tmp, mock.patch.object(subprocess, "run") as run, \
                mock.patch.dict(os.environ, {"LITETEXT_BENCH_FILE": "other.log"}), \
                contextlib.redirect_stdout(io.StringIO()):
            run.return_value = subprocess.CompletedProcess([], 0, "test result: ok. 0 passed;", "")
            with self.assertRaises(RuntimeError):
                bench.run("tests", "case", Path(tmp))
            env = run.call_args.kwargs["env"]
            for name in ["HOME", "TMPDIR", "USERPROFILE"]:
                self.assertEqual(env[name], tmp)
            self.assertEqual(Path(env["XDG_DATA_HOME"]), Path(tmp) / "data")
            self.assertNotIn("LITETEXT_BENCH_FILE", env)
