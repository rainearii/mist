"""The desktop tests must not open windows on, or type into, somebody's real desktop."""
import os
from pathlib import Path
import subprocess
import sys
import tempfile
import unittest

DESKTOP = Path(__file__).resolve().parents[1] / "desktop"
# This one only runs the command-line client.
WINDOWLESS = {"packages_smoke.py"}


class VirtualScreen(unittest.TestCase):
    def test_every_desktop_test_refuses_the_real_screen(self):
        tests = [path for path in DESKTOP.glob("*smoke.py") if path.name not in WINDOWLESS]
        self.assertGreater(len(tests), 15)
        # Gdk picks its screen when it is imported, so the check has to come before it.
        early = tempfile.TemporaryDirectory()
        self.addCleanup(early.cleanup)
        for name in ("gi", "asyncssh"):
            Path(early.name, name + ".py").write_text("raise SystemExit('loaded before virtual_screen')")
        for path in tests:
            for display in (":0", None):
                env = {name: value for name, value in os.environ.items() if name != "DISPLAY"}
                env["PYTHONPATH"] = early.name
                if display:
                    env["DISPLAY"] = display
                with self.subTest(path.name, display=display):
                    run = subprocess.run([sys.executable, path, "/missing/mist-desktop"], env=env,
                                         capture_output=True, text=True, timeout=30)
                    self.assertEqual(run.returncode, 1)
                    self.assertIn("Run it with xvfb-run", run.stderr)

    def test_the_virtual_screen_is_used_when_wayland_is_there_too(self):
        run = subprocess.run([sys.executable, "-c", "import virtual_screen, os; print(os.environ.get('WAYLAND_DISPLAY'), "
                              "os.environ['GDK_BACKEND'], os.environ['DISPLAY'])"], cwd=DESKTOP, check=True,
                             env={**os.environ, "DISPLAY": ":99", "WAYLAND_DISPLAY": "wayland-0", "GDK_BACKEND": "wayland"},
                             capture_output=True, text=True, timeout=30)
        self.assertEqual(run.stdout.strip(), "None x11 :99")


if __name__ == "__main__":
    unittest.main()
