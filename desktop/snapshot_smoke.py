"""Restore a snapshot through the GTK launcher, then exercise its live Lua trigger."""
import json
import os
from pathlib import Path
import signal
import socket
import subprocess
import sys
import tempfile
import time

from automation_smoke import replace, tabs
from launcher_smoke import keyboard, panel, wait_for, save_opened
from update_smoke import ready


def check(binary, home):
    snapshot = home / "before changes.json"
    snapshot.write_text(json.dumps({
        "version": 1,
        "config": {"commandSeparator": "~~"},
        "automation": {
            "version": 1, "aliases": [], "timers": [],
            "triggers": [{
                "name": "test", "enabled": True, "parent": None,
                "data": [{"substring": "Harbour"}],
                "source": 'if getCommandSeparator()=="~~" and getMudletVersion("string")=="5.1.0-compat-mud-client" then send("restored") end',
            }],
            "buttons": [{"name": "Bar", "enabled": True, "parent": None, "source": "", "data": {"group": True}}],
        },
    }))
    original = snapshot.read_bytes()
    rules = home / "ordinary.json"
    rules.write_text("invalid automation deliberately skipped")
    with socket.socket() as server:
        server.bind(("127.0.0.1", 0))
        server.listen()
        server.settimeout(25)
        app = subprocess.Popen(
            [binary], env={**os.environ, "HOME": str(home), "MESA_SHADER_CACHE_DISABLE": "true"},
            start_new_session=True,
        )
        try:
            keyboard("search", "--sync", "--onlyvisible", "--name", "M[*]st", "windowfocus")
            wait_for(ready)
            save_opened(home / ".mud-client", "Sailor", server.getsockname()[1])
            panel("scripts", 1)
            replace(str(rules))
            # Pass Browse, Edit automation and Lua startup script.
            tabs(4)
            keyboard("key", "Return", "Tab")
            replace(str(snapshot))
            keyboard("key", "Return")
            time.sleep(2)
            keyboard("key", "Tab", "Return")
            with server.accept()[0] as client:
                client.settimeout(15)
                client.sendall(b"Welcome to the Harbour.\r\n")
                data = bytearray()
                while b"restored" not in data:
                    packet = client.recv(4096)
                    assert packet, data
                    data.extend(packet)
            assert snapshot.read_bytes() == original
            assert rules.read_text() == "invalid automation deliberately skipped"
        finally:
            if app.poll() is None:
                os.killpg(app.pid, signal.SIGTERM)
                app.wait(timeout=30)


if __name__ == "__main__":
    with tempfile.TemporaryDirectory() as directory:
        check(Path(sys.argv[1]).resolve(), Path(directory))
    print("Restored a saved setting and trigger in a native game and preserved both source files")
