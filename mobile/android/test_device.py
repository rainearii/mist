"""Test what needs Android's own parsers, on the device or emulator named by ANDROID_SERIAL.

Needs the tools of build.py. Nothing is installed on the device.
"""
import os
from pathlib import Path
import subprocess
import tempfile
import unittest

import build


@unittest.skipUnless(os.environ.get("ANDROID_SERIAL"), "ANDROID_SERIAL names no device")
class Device(unittest.TestCase):
    def test_damaged_files_and_answers_are_refused(self):
        sdk, jdk = (Path(os.environ[name]) for name in ("ANDROID_HOME", "JAVA_HOME"))
        platform, adb = sdk / f"platforms/android-{build.TARGET_SDK}/android.jar", sdk / "platform-tools/adb"
        env = {**os.environ, "PATH": f"{jdk / 'bin'}{os.pathsep}{os.environ['PATH']}"}

        def run(*command):
            return subprocess.run([str(part) for part in command], check=True, env=env, capture_output=True, text=True).stdout

        sources = [build.HERE / "java/me/qeepto/mist" / name for name in ("World.java", "Game.java", "MuIndex.java", "Listing.java")]
        with tempfile.TemporaryDirectory() as folder:
            work, there = Path(folder), "/data/local/tmp/mist-check.jar"
            run("javac", "--release", 17, "-cp", platform, "-sourcepath", build.HERE / "java", "-d", work / "classes",
                *sources, *(build.HERE / "test").rglob("*.java"))  # fmt: skip
            run(build.newest(sdk / "build-tools") / "d8", "--min-api", build.MIN_SDK, "--lib", platform, "--output", work / "check.jar",
                *(work / "classes").rglob("*.class"))  # fmt: skip
            run(adb, "push", work / "check.jar", there)
            try:
                said = run(adb, "shell", f"CLASSPATH={there} app_process / me.qeepto.mist.Check")
            finally:
                run(adb, "shell", "rm", there)
        self.assertEqual(said.splitlines()[-1:], ["done"], said)
        self.assertNotIn("WRONG", said)


if __name__ == "__main__":
    unittest.main()
