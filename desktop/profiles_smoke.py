"""Drive two game processes via one real Tauri connection manager under Xvfb."""
import json
import os
from pathlib import Path
import signal
import socket
import subprocess
import sys
import tempfile
import time
from zipfile import ZipFile

from launcher_smoke import keyboard, panel

SCRIPT = r"""
if getProfileName()=="Alice" then
    registerAnonymousEventHandler("sysConnectionEvent",function()
        assert(loadProfile("Bob"))
        send("review",false)
    end)
    registerAnonymousEventHandler("Party",function(_,text,num,flag,empty,sender)
        assert(text=="a\000b" and num==2.5 and flag and empty==nil and sender=="Bob")
        assert(getProfiles().Bob.loaded and setActiveProfile("Bob"))
        assert(raiseGlobalEvent("Reply","welcome"))
        send("received",false)
    end)
else
    registerAnonymousEventHandler("sysConnectionEvent",function()
        assert(raiseGlobalEvent("Party","a\000b",2.5,true,nil))
    end)
    registerAnonymousEventHandler("Reply",function(_,message,sender)
        assert(sender=="Alice" and message=="welcome")
        send("confirmed",false)
    end)
end
"""


def receive(peer, expected):
    peer.settimeout(30)
    text = b""
    while not text.endswith(expected + b"\r\n"):
        block = peer.recv(1024)
        assert block and len(text) < 65536, text
        text += block


def check(binary, home):
    root = home / ".mud-client"
    root.mkdir()
    package = root / "Peer.mpackage"
    with ZipFile(package, "w") as archive:
        archive.writestr("config.lua", "mpackage = 'Peer'")
        archive.writestr("Peer.xml", '<MudletPackage><ScriptPackage><Script isActive="yes">'
                         '<name>test</name><script>' + SCRIPT +
                         '</script></Script></ScriptPackage></MudletPackage>')
    with socket.socket() as server:
        server.bind(("127.0.0.1", 0))
        server.listen()
        server.settimeout(30)
        profiles = [dict(name=name, host="127.0.0.1", port=server.getsockname()[1],
                         transport="tcp", user="", subsystem="", reconnect=False,
                         map="", room=None, packages=str(package), assets="", automation="")
                    for name in ("Alice", "Bob")]
        (root / "connections.json").write_text(json.dumps(profiles))
        app = subprocess.Popen([binary], start_new_session=True,
                               env={**os.environ, "HOME": str(home), "MESA_SHADER_CACHE_DISABLE": "true"})
        try:
            keyboard("search", "--sync", "--onlyvisible", "--name", "Connections", "windowfocus")
            time.sleep(4)
            keyboard("key", "ctrl+Return")
            with server.accept()[0] as alice:
                receive(alice, b"review")
                # The launcher asks for local approval instead of acting on a script alone.
                time.sleep(4)
                keyboard("search", "--onlyvisible", "--name", "Connections", "windowfocus")
                panel("connection")
                keyboard("key", *["shift+Tab"] * 3, "Return")
                time.sleep(1)
                keyboard("key", "ctrl+Return")
                with server.accept()[0] as bob:
                    receive(alice, b"received")
                    receive(bob, b"confirmed")
        finally:
            if app.poll() is None:
                os.killpg(app.pid, signal.SIGTERM)
                app.wait(timeout=10)


if __name__ == "__main__":
    with tempfile.TemporaryDirectory() as directory:
        check(Path(sys.argv[1]).resolve(), Path(directory))
    print("Two desktop profiles exchanged typed events through the launcher")
