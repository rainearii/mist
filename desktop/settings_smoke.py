"""Exercise saved session settings and MXP in a real Linux launcher under Xvfb."""
import json
import os
from pathlib import Path
import signal
import socket
import subprocess
import sys
import tempfile
import time

from launcher_smoke import keyboard, panel, wait_for, save_opened
from update_smoke import ready


def check(binary, home):
    script = home / "trusted.lua"
    script.write_text('tempTimer(0.2,function() send("startup-script-ok",false) end)')
    root = home / ".mud-client"
    settings = root / "session-settings.json"
    logs = root / "profiles" / "Harbour" / "logs"
    with socket.socket() as server:
        server.bind(("127.0.0.1", 0))
        server.listen()
        server.settimeout(20)
        app = subprocess.Popen([binary], env={**os.environ, "HOME": str(home)}, start_new_session=True)
        try:
            keyboard("search", "--sync", "--onlyvisible", "--name", "M[*]st", "windowfocus")
            wait_for(ready)
            save_opened(root, "Harbour", server.getsockname()[1])
            # Picture, colour, character, encoding, history, Browse, reconnect, open at start, automatic logs.
            panel("session", 9)
            keyboard("key", "Return", "Tab", "Down", "Down", "Tab", "space")
            # Automation, Browse, Edit automation, Lua startup script.
            panel("scripts", 4)
            keyboard("key", "Return", "Tab")
            keyboard("type", str(script))
            keyboard("key", "Return")
            time.sleep(1)
            keyboard("key", "Tab", "Return")
            time.sleep(.5)
            keyboard("key", "ctrl+s")
            wait_for(lambda: settings.exists() and b"html" in settings.read_bytes())
            record, = json.loads(settings.read_text())
            assert record["name"] == "Harbour"
            assert record["transcript"] == "html" and record["timestamps"] and "wrap_width" not in record
            wait_for((root / "connections.json").exists)
            compat, = json.loads((root / "lua-compatibility.json").read_text())
            assert compat["name"] == "Harbour"
            assert compat["script"]["path"] == str(script)
            assert "lua_compat" not in record
            legacy, = json.loads((root / "connections.json").read_text())
            assert not {"transcript", "timestamps", "wrap_width", "lua_compat"}.intersection(legacy)
            time.sleep(.5)
            keyboard("key", "ctrl+Return")
            with server.accept()[0] as client:
                client.settimeout(10)
                data = bytearray()
                while b"startup-script-ok" not in data:
                    packet = client.recv(4096)
                    assert packet
                    data.extend(packet)
                client.sendall(b"\xff\xfb\x5b<B>Light across the sea</B>\r\nsoftly.\r\n")
                wait_for(lambda: any("softly." in p.read_text() for p in logs.glob("*.html")))
                log, = logs.glob("*.html")
                text = log.read_text()
                assert "font-weight: bold" in text and "rgb(200,150,0)" in text
                assert "Light across the sea" in text and "&lt;B&gt;" not in text
                assert text.index("Light across") < text.index("softly.")
        finally:
            if app.poll() is None:
                os.killpg(app.pid, signal.SIGTERM)
                app.wait(timeout=30)


if __name__ == "__main__":
    with tempfile.TemporaryDirectory() as directory:
        check(Path(sys.argv[1]).resolve(), Path(directory))
    print("Saved transcript settings and logged styled MXP prose through the native launcher")
