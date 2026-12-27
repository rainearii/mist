"""Duplicate a saved connection through the native launcher under Xvfb."""
import json
import os
from pathlib import Path
import signal
import subprocess
import sys
import tempfile
import time

from launcher_smoke import keyboard, panel, wait_for


def check(binary, home):
    root = home / ".mud-client"
    root.mkdir()
    path = root / "connections.json"
    source = dict(name="Alice", host="game.example", port=443, transport="tls",
                  user="", subsystem="", reconnect=True, character="Captain",
                  map=str(root / "map.dat"), room=42, packages=str(root / "UI.mpackage"),
                  assets=str(root / "assets"), automation=str(root / "alice.json"),
                  history=str(root / "history.json"), encoding="")
    path.write_text(json.dumps([source]))
    app = subprocess.Popen([binary], start_new_session=True,
                           env={**os.environ, "HOME": str(home), "MESA_SHADER_CACHE_DISABLE": "true"})
    try:
        keyboard("search", "--sync", "--onlyvisible", "--name", "Connections", "windowfocus")
        time.sleep(3)
        panel("connection")
        keyboard("key", *["shift+Tab"] * 3, "Return")
        time.sleep(.4)
        keyboard("type", "Cancelled")
        keyboard("key", "Tab", "space", "Escape")
        time.sleep(.4)
        assert json.loads(path.read_text()) == [source]
        keyboard("key", "Return")
        time.sleep(.4)
        keyboard("type", "Bob")
        keyboard("key", "Tab", "space", "Tab", "Tab", "Return")
        wait_for(lambda: len(json.loads(path.read_text())) == 2)
        original, copied = json.loads(path.read_text())
        assert original == source
        assert copied == dict(source, name="Bob", character="", packages="", assets="", automation="", history="")
        assert not (root / "profiles" / "Bob").exists()
    finally:
        if app.poll() is None:
            os.killpg(app.pid, signal.SIGTERM)
            app.wait(timeout=10)


if __name__ == "__main__":
    with tempfile.TemporaryDirectory() as directory:
        check(Path(sys.argv[1]).resolve(), Path(directory))
    print("Cancelled a copy and duplicated a connection with only a shared map")
