"""Transfer a saved server through the native launcher under Xvfb."""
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
    preset = home / "test.mud.json"
    source = dict(name="Alice", host="game.example", port=443, transport="tls",
                  user="", subsystem="", reconnect=True, character="Captain",
                  map="", room=None, packages="", assets="", automation="",
                  history=str(root / "history.json"), encoding="")
    path.write_text(json.dumps([source]))
    app = subprocess.Popen([binary], start_new_session=True,
                           env={**os.environ, "HOME": str(home), "MESA_SHADER_CACHE_DISABLE": "true"})
    try:
        keyboard("search", "--sync", "--onlyvisible", "--name", "Connections", "windowfocus")
        time.sleep(3)
        panel("connection")
        # More lists Transcripts, Import, MUSHclient world, then Export.
        keyboard("key", *["shift+Tab"] * 4, "Return", *["Tab"] * 4, "Return")
        time.sleep(.3)
        keyboard("type", str(preset))
        keyboard("key", "Return")
        wait_for(preset.exists)
        endpoint = dict(version=1, host="game.example", port=443, transport="tls")
        assert json.loads(preset.read_text()) == endpoint
        time.sleep(.3)
        panel("connection")
        keyboard("key", *["shift+Tab"] * 4, "Return", "Tab", "Tab", "Return")
        time.sleep(.3)
        keyboard("type", str(preset))
        keyboard("key", "Return")
        time.sleep(1.5)
        assert json.loads(path.read_text()) == [source]
        preset.write_text(json.dumps(dict(endpoint, host="changed.example")))
        keyboard("type", "--delay", "90", "bob")
        keyboard("key", "Return")
        wait_for(lambda: len(json.loads(path.read_text())) == 2)
        original, copied = json.loads(path.read_text())
        assert original == source
        assert copied == dict(source, name="bob", character="", history="", reconnect=False), copied
        assert not (root / "profiles" / "bob").exists()
    finally:
        if app.poll() is None:
            os.killpg(app.pid, signal.SIGTERM)
            app.wait(timeout=10)


if __name__ == "__main__":
    with tempfile.TemporaryDirectory() as directory:
        check(Path(sys.argv[1]).resolve(), Path(directory))
    print("Exported server details and imported the reviewed endpoint despite a file change")
