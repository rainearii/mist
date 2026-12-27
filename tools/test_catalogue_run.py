"""Exercise suite orchestration without starting a VM."""
import os
from pathlib import Path
from subprocess import CalledProcessError
import tempfile
from threading import Barrier
import unittest
from unittest.mock import patch

from check_catalogue import check


class SuiteTests(unittest.TestCase):
    def test_resume_only_completed_guests_and_always_compare(self):
        with tempfile.TemporaryDirectory() as tmp, patch("check_catalogue.subprocess.run") as run:
            logs = Path(tmp) / "logs"
            args = ("client", "archives", "kernel", logs)
            run.side_effect = [None, CalledProcessError(1, "guest")]
            with self.assertRaises(CalledProcessError):
                check(*args, resume=False)
            self.assertTrue((logs / "result-0").is_file())
            self.assertFalse((logs / "result-1").exists())
            with self.assertRaises(FileExistsError):
                check(*args, resume=False)
            run.reset_mock()
            run.side_effect = None
            with patch.dict(os.environ, CATALOGUE_EXAMPLES="1", CATALOGUE_REPAIRS="1"):
                check(*args, resume=True)
            calls = run.call_args_list
            self.assertEqual(len(calls), 5)
            self.assertEqual(calls[0].args[0][-2:], ["1", "3"])
            for call, expected in zip(calls[:-1], [[], [], ["EXAMPLES"], ["REPAIRS"]], strict=True):
                self.assertEqual([k for k in ("EXAMPLES", "REPAIRS")
                                  if "CATALOGUE_" + k in call.kwargs["env"]], expected)
            compare = calls[-1].args[0]
            self.assertIn(logs / "result-0", compare)
            self.assertIn("--repairs-log", compare)
            self.assertIn("--examples-log", compare)
            self.assertTrue(calls[-1].kwargs["check"])

    def test_resume_rejects_changed_or_missing_probe_version(self):
        with tempfile.TemporaryDirectory() as tmp, patch("check_catalogue.subprocess.run") as run:
            logs = Path(tmp) / "logs"
            args = ("client", "archives", "kernel", logs)
            check(*args, resume=False)
            run.reset_mock()
            marker = logs / "suite.sha256"
            marker.write_text("stale")
            with self.assertRaisesRegex(ValueError, "changed catalogue tests"):
                check(*args, resume=True)
            marker.unlink()
            with self.assertRaisesRegex(ValueError, "changed catalogue tests"):
                check(*args, resume=True)
            run.assert_not_called()

    def test_changed_probes_prevent_comparison(self):
        with tempfile.TemporaryDirectory() as tmp, patch("check_catalogue.subprocess.run") as run:
            with patch("check_catalogue.suite_digest", side_effect=["before", "after"]):
                with self.assertRaisesRegex(ValueError, "changed during"):
                    check("client", "archives", "kernel", Path(tmp) / "logs", resume=False)
            self.assertEqual(run.call_count, 5)

    def test_parallel_guests_keep_separate_logs_and_compare_after_completion(self):
        first_pair = Barrier(2, timeout=5)
        with tempfile.TemporaryDirectory() as tmp, patch("check_catalogue.subprocess.run") as run:
            logs = Path(tmp) / "logs"

            def fake(command, **kwargs):
                if command[0] != "bash":
                    self.assertEqual(len(list(logs.iterdir())), 6)
                    return
                name = Path(kwargs["stdout"].name).name.split(".")[0]
                if name in ("result-0", "result-1"):
                    first_pair.wait()
                kwargs["stdout"].write(name.encode())

            run.side_effect = fake
            check("client", "archives", "kernel", logs, resume=False, jobs=2)
            self.assertEqual(run.call_count, 6)
            for name in ("result-0", "result-1", "result-2", "examples", "repairs"):
                self.assertEqual((logs / name).read_text(), name)

    def test_three_guests_can_start_all_startup_shards_together(self):
        ready = Barrier(3, timeout=5)
        with tempfile.TemporaryDirectory() as tmp, patch("check_catalogue.subprocess.run") as run:
            logs = Path(tmp) / "logs"

            def fake(command, **kwargs):
                if command[0] == "bash" and command[-1] == "3":
                    ready.wait()

            run.side_effect = fake
            with self.assertRaises(ValueError):
                check("client", "archives", "kernel", logs, resume=False, jobs=4)
            check("client", "archives", "kernel", logs, resume=False, jobs=3)
            self.assertEqual(run.call_count, 6)

    def test_parallel_failure_never_promotes_failed_logs(self):
        with tempfile.TemporaryDirectory() as tmp, patch("check_catalogue.subprocess.run") as run:
            logs = Path(tmp) / "logs"

            def fake(command, **kwargs):
                self.assertEqual(command[0], "bash")
                if command[-2:] == ["0", "3"]:
                    raise CalledProcessError(1, "guest")

            run.side_effect = fake
            with self.assertRaises(CalledProcessError):
                check("client", "archives", "kernel", logs, resume=False, jobs=2)
            self.assertFalse((logs / "result-0").exists())
