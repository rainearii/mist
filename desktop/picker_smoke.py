"""Run under Xvfb with GTK, xdotool and xclip. Never starts a game."""
import os
from pathlib import Path
import signal
import subprocess
import sys
import tempfile
import time

from launcher_smoke import keyboard, panel, save_opened


def focus(name):
    keyboard("search", "--sync", "--onlyvisible", "--name", name, "windowfocus")
    time.sleep(.5)


def read_field():
    keyboard("key", "ctrl+a", "ctrl+c")
    time.sleep(.3)
    return subprocess.check_output(["xclip", "-selection", "clipboard", "-o"], timeout=5).decode()


def check(binary, home):
    app = subprocess.Popen([binary], start_new_session=True, env={**os.environ, "HOME": str(home)})
    try:
        focus("Connections")
        time.sleep(2)
        save_opened(home / ".mud-client", "Harbour")
        panel("replay", 4)
        keyboard("key", "Return", "Tab", "Tab", "Return")
        focus("New recording")
        target = home / "test recording.dat"
        keyboard("key", "ctrl+l", "ctrl+a")
        keyboard("type", str(target))
        keyboard("key", "Return")
        time.sleep(1)
        focus("Connections")
        assert read_field() == str(target)
        assert not target.exists()
        target.write_text("untouched")
        panel("replay", 2)
        keyboard("key", "Return")
        focus("Choose offline replay")
        keyboard("key", "ctrl+l")
        keyboard("type", str(target))
        keyboard("key", "Return")
        time.sleep(1)
        focus("Connections")
        assert read_field() == str(target)
        keyboard("key", "Tab", "Return")
        focus("Choose offline replay")
        keyboard("key", "Escape")
        time.sleep(1)
        focus("Connections")
        assert read_field() == str(target)
        assert target.read_text() == "untouched"
    finally:
        if app.poll() is None:
            os.killpg(app.pid, signal.SIGTERM)
            app.wait(timeout=30)


if __name__ == "__main__":
    with tempfile.TemporaryDirectory() as directory:
        check(Path(sys.argv[1]).resolve(), Path(directory))
    print("Selected a recording destination and a replay file, then cancelled without changing the path")
