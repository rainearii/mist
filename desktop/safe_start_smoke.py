"""Open a game that its launcher cannot start normally in safe start, then normally again."""
import json
import os
from pathlib import Path
import signal
import socket
import subprocess
import sys
import tempfile
import time

from automation_smoke import tabs
from launcher_smoke import keyboard, wait_for
from loading_smoke import CLOSE
from update_smoke import ready


def heard(client, wait):
    client.settimeout(wait)
    data = b""
    try:
        while packet := client.recv(4096):
            data += packet
    except TimeoutError:
        pass
    return data


def check(binary, home):
    root = home / ".mud-client"
    folder = root / "profiles" / "Harbour"
    folder.mkdir(parents=True)
    rules = folder / "mist-automation.json"
    rules.write_text(json.dumps({
        "version": 1, "aliases": [], "timers": [],
        "triggers": [{"name": "stuck", "enabled": True, "parent": None,
                      "data": [{"substring": "Harbour"}], "source": 'send("rule-ran")'}],
    }))
    original = rules.read_bytes()
    with socket.socket() as server:
        server.bind(("127.0.0.1", 0))
        server.listen()
        server.settimeout(25)
        saved = root / "connections.json"
        profile = dict(name="Harbour", host="127.0.0.1", port=server.getsockname()[1],
                       transport="tcp", user="", subsystem="", reconnect=False, map="", room=None,
                       packages="", assets="", automation="")
        saved.write_text(json.dumps([profile]))
        # The startup script is gone, so a normal start is refused.
        startup = root / "lua-compatibility.json"
        startup.write_text(json.dumps([{**profile, "script": {"path": str(home / "gone.lua"), "revision": "0" * 64}}]))
        settings = [saved.read_bytes(), startup.read_bytes()]
        app = subprocess.Popen(
            [binary], env={**os.environ, "HOME": str(home), "MESA_SHADER_CACHE_DISABLE": "true"},
            start_new_session=True,
        )
        try:
            keyboard("search", "--sync", "--onlyvisible", "--name", "Connections", "windowfocus")
            wait_for(ready)
            time.sleep(1)
            # Address, port, transport, sign in, advanced, screen reader mode, safe start.
            tabs(6)
            keyboard("key", "space")
            time.sleep(.3)
            keyboard("key", "ctrl+Return")
            with server.accept()[0] as client:
                client.sendall(b"Welcome to the Harbour.\r\n")
                assert b"rule-ran" not in heard(client, 5)
                window = subprocess.check_output(["xdotool", "search", "--onlyvisible", "--name", "M[*]st$"], text=True).split()[0]
                subprocess.run(["/usr/bin/python3", "-c", CLOSE, window], check=True)
                heard(client, 15)
            assert rules.read_bytes() == original
            assert [saved.read_bytes(), startup.read_bytes()] == settings
            # The choice was for one start: the next one asks for the script again.
            time.sleep(1)
            keyboard("search", "--sync", "--onlyvisible", "--name", "Connections", "windowfocus")
            time.sleep(.5)
            keyboard("key", "ctrl+Return")
            server.settimeout(4)
            try:
                server.accept()[0].close()
                raise AssertionError("The next start was a safe one too")
            except TimeoutError:
                pass
            assert app.poll() is None
        finally:
            if app.poll() is None:
                os.killpg(app.pid, signal.SIGTERM)
                app.wait(timeout=30)


if __name__ == "__main__":
    with tempfile.TemporaryDirectory() as directory:
        check(Path(sys.argv[1]).resolve(), Path(directory))
    print("Opened a game in safe start once, with its rules unchanged and its missing script skipped")
