"""Test the bundled connection picker under xvfb-run with xdotool."""
import json
import os
from pathlib import Path
import signal
import socket
import subprocess
import sys
import tempfile
import time

from loading_smoke import CLOSE


def keyboard(*args):
    subprocess.run(["xdotool", *args], check=True, timeout=30)


def panel(name, tabs=0):
    # The shortcut focuses the tab. Traverse only controls in this panel.
    number = ("connection", "session", "scripts", "map", "replay").index(name) + 1
    keyboard("key", f"ctrl+{number}", *(["Tab"] * tabs))


def wait_for(predicate):
    for _ in range(300):
        if predicate():
            return
        time.sleep(.1)
    save_screen()
    raise RuntimeError("Timed out waiting for launcher")


def save_screen():
    """With MIST_SMOKE_PICTURE set, keep what the screen showed at a timeout."""
    target = os.environ.get("MIST_SMOKE_PICTURE")
    if not target:
        return
    try:
        from PIL import ImageGrab
        ImageGrab.grab(xdisplay=os.environ["DISPLAY"]).save(target)
    except Exception as error:  # The timeout is the failure to report.
        print("No picture of the screen:", error)


def save_opened(root, name, port=4000):
    """Fill in and save a Telnet game that counts as opened before, so that every tab shows."""
    (root / "profiles" / name).mkdir(parents=True)
    keyboard("type", name)
    keyboard("key", "Tab")
    keyboard("type", "127.0.0.1")
    keyboard("key", "Tab", "Tab", "Down", "shift+Tab", "ctrl+a")
    keyboard("type", str(port))
    keyboard("key", "Tab")
    time.sleep(.3)
    keyboard("key", "ctrl+s")
    wait_for((root / "connections.json").exists)
    time.sleep(1)


def check(binary, home, portable=None, finished=None):
    profile = (portable or home / ".mud-client") / "connections.json"
    with socket.socket() as server:
        server.bind(("127.0.0.1", 0))
        server.listen()
        server.settimeout(15)
        port = server.getsockname()[1]
        app = subprocess.Popen(
            [binary], env={**os.environ, "HOME": str(home), "MESA_SHADER_CACHE_DISABLE": "true"},
            start_new_session=True,
        )
        try:
            keyboard("search", "--sync", "--onlyvisible", "--name", "M[*]st", "windowfocus")
            time.sleep(3)
            keyboard("type", "Harbour")
            keyboard("key", "Tab")
            keyboard("type", "127.0.0.1")
            keyboard("key", "Tab", "Tab", "Down", "shift+Tab", "ctrl+a")
            keyboard("type", str(port))
            keyboard("key", "Tab")
            time.sleep(.3)
            keyboard("key", "ctrl+s")
            wait_for(profile.exists)
            saved, = json.loads(profile.read_text())
            assert (saved["name"], saved["host"], saved["port"], saved["transport"]) == ("Harbour", "127.0.0.1", port, "tcp")
            recording = home / "harbour.dat"
            time.sleep(.3)
            # Replay appears once the game has been opened.
            keyboard("key", "ctrl+Return")
            with server.accept()[0] as client:
                client.sendall(b"First visit.\r\n")
                keyboard("search", "--sync", "--onlyvisible", "--name", "^M[*]st$")
                time.sleep(1)
                window = subprocess.check_output(["xdotool", "search", "--onlyvisible", "--name", "M[*]st$"], text=True).split()[0]
                subprocess.run(["/usr/bin/python3", "-c", CLOSE, window], check=True)
                client.settimeout(15)
                while client.recv(4096):
                    pass
            time.sleep(1)
            keyboard("search", "--sync", "--onlyvisible", "--name", "Connections", "windowfocus")
            time.sleep(.5)
            # Replay field, optional picker, Open replay, recording summary.
            panel("replay", 4 if sys.platform == "linux" else 3)
            keyboard("key", "Return", "Tab")
            keyboard("type", str(recording))
            keyboard("key", "ctrl+Return")
            with server.accept()[0] as client:
                client.sendall(b"Welcome to the harbour.\r\n")
                keyboard("search", "--sync", "--onlyvisible", "--name", "^M[*]st$")
            wait_for(lambda: recording.exists() and b"Welcome to the harbour." in recording.read_bytes())
            assert app.poll() is None
            if finished:
                wait_for(finished)
        finally:
            if app.poll() is None:
                os.killpg(app.pid, signal.SIGTERM)
                app.wait(timeout=30)


if __name__ == "__main__":
    with tempfile.TemporaryDirectory() as directory:
        check(Path(sys.argv[1]).resolve(), Path(directory))
    print("Native launcher saved a connection and recorded a game")
