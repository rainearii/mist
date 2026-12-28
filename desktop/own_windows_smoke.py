"""Run with xvfb-run -s '-screen 0 1280x960x24' and the local GTK build."""
import hashlib
import json
import os
from pathlib import Path
import re
import signal
import socket
import subprocess
import sys
import tempfile
import time

from launcher_smoke import keyboard
from loading_smoke import CLOSE, wait_for
from split_smoke import looks
from tabs_smoke import click
from update_smoke import ready

SCRIPT = """
registerAnonymousEventHandler("sysUserWindowResizeEvent",function(_,w,h,name)
  send("size "..name.." "..w.."x"..h,false)
end)
openUserWindow("log")
setUserWindowTitle("log","Harbour log")
enableCommandLine("log")
setCmdLineAction("log",function(s) send("said "..s,false) end)
createLabel("log","go",0,0,120,60,1)
setLabelClickCallback("go",function() send("clicked",false) end)
tempExactMatchTrigger("Retitle",function() setUserWindowTitle("log","Pier") end)
tempExactMatchTrigger("Hide",function() hideWindow("log") end)
tempExactMatchTrigger("Show",function() showWindow("log") end)
"""


def windows(name):
    found = subprocess.run(["xdotool", "search", "--onlyvisible", "--name", name], capture_output=True, text=True)
    return found.stdout.split()


def own():
    return windows("^.+ - M[*]st$")


def place(window):
    text = subprocess.run(["xwininfo", "-id", window], capture_output=True, text=True, check=True).stdout
    return [int(re.search(name + r":\s+(-?\d+)", text)[1])
            for name in ("Absolute upper-left X", "Absolute upper-left Y", "Width", "Height")]


def environment(home):
    return {**os.environ, "HOME": str(home), "WEBKIT_DISABLE_DMABUF_RENDERER": "1"}


def close(window):
    subprocess.run(["/usr/bin/python3", "-c", CLOSE, window], check=True)


def check(binary, home):
    saved = home / "own-windows.json"
    script = home / "own.lua"
    script.write_text(SCRIPT)
    # Remembered on a monitor that is gone.
    saved.write_text(json.dumps({"windows": {"log": [5000, -3000, 320, 240]}, "views": {}}))
    received = bytearray()

    def remembered():
        return json.loads(saved.read_text())["windows"].get("log") if saved.exists() else None

    with socket.socket() as listener:
        listener.bind(("127.0.0.1", 0))
        listener.listen()
        listener.settimeout(40)
        args = [binary, "127.0.0.1", str(listener.getsockname()[1]), "--home", home, "--script", script]

        def start():
            app = subprocess.Popen(args, stdin=subprocess.DEVNULL, stderr=subprocess.DEVNULL,
                                   start_new_session=True, env=environment(home))
            peer = listener.accept()[0]
            peer.setblocking(False)
            return app, peer

        def got(text):
            def ready():
                try:
                    received.extend(peer.recv(4096))
                except BlockingIOError:
                    pass
                return text in received
            wait_for(ready, text.decode())

        app, peer = start()
        try:
            window, = wait_for(own, "the remembered window")
            assert windows("^Harbour log - M[*]st$") == [window]
            main, = windows("^M[*]st$")
            time.sleep(2)
            x, y, width, height = place(window)
            assert 0 <= x <= 1280 - width and 0 <= y <= 960 - height, (x, y, width, height)
            assert (width, height) == (320, 240), (width, height)

            keyboard("windowmove", window, "700", "500")
            wait_for(lambda: remembered()[:2] == [700, 500], "the new place")
            received.clear()
            keyboard("windowsize", window, "500", "400")
            got(b"size log 500x")
            wait_for(lambda: remembered() == [700, 500, 500, 400], "the new size")

            keyboard("mousemove", "760", "560", "click", "1")
            got(b"clicked")
            keyboard("windowfocus", window, "mousemove", "900", "888", "click", "1")
            time.sleep(.5)
            keyboard("type", "--delay", "60", "hello")
            keyboard("key", "Return")
            got(b"said hello")

            # The browser's menu opens only where text can be edited, in both windows.
            left, top, wide, high = place(main)
            for target, inside, field in ((window, (900, 700), (900, 888)),
                                          (main, (left + 300, top + 300), (left + 300, top + high - 15))):
                keyboard("windowraise", target, "windowfocus", target)
                time.sleep(.5)
                before = windows("")
                keyboard("mousemove", *map(str, inside), "click", "3")
                time.sleep(1.5)
                assert windows("") == before, "a browser menu outside a text field"
                keyboard("mousemove", *map(str, field), "click", "3")
                wait_for(lambda: len(windows("")) > len(before), "the menu of a text field")
                if folder := os.environ.get("MENU_SHOTS"):  # For a person to look at.
                    time.sleep(.5)
                    subprocess.run(["ffmpeg", "-loglevel", "error", "-y", "-f", "x11grab", "-i", os.environ["DISPLAY"],
                                    "-frames:v", "1", f"{folder}/{target}.png"], check=False)
                keyboard("key", "Escape")
                wait_for(lambda: windows("") == before, "the menu to close")
            keyboard("windowraise", window, "windowfocus", window)
            peer.sendall(b"Retitle\r\n")
            wait_for(lambda: windows("^Pier - M[*]st$") == [window], "the new title")

            # A script that hides it closes the window but the place stays.
            peer.sendall(b"Hide\r\n")
            wait_for(lambda: not own(), "the hidden window to close")
            peer.sendall(b"Show\r\n")
            wait_for(own, "the window to return", 30)
            time.sleep(1)
            assert place(own()[0]) == [700, 500, 500, 400]

            # Closing the game closes everything, and it is remembered.
            close(main)
            app.wait(timeout=15)
            assert not own()
            assert remembered() == [700, 500, 500, 400]
            peer.close()

            app, peer = start()
            window, = wait_for(own, "the window after a restart")
            time.sleep(2)
            assert place(window) == [700, 500, 500, 400]
            # Closing the window itself brings its contents back into the game.
            received.clear()
            close(window)
            wait_for(lambda: not own(), "the window to close")
            got(b"size log ")
            wait_for(lambda: not remembered(), "the window to be forgotten")
            assert app.poll() is None
            assert windows("^M[*]st$")
        finally:
            if app.poll() is None:
                os.killpg(app.pid, signal.SIGTERM)  # The game client too.
                app.wait(timeout=10)


def check_tabs(binary, home):
    """Moving a tab keeps its separate window. Closing its profile closes the window."""
    root = home / ".mud-client"
    bob_home = root / "profiles" / "Bob"
    bob_home.mkdir(parents=True)
    (bob_home / "own-windows.json").write_text(json.dumps({"windows": {"log": [700, 600, 320, 240]}, "views": {}}))
    script = home / "own.lua"
    script.write_text(SCRIPT)
    with socket.socket() as listener:
        listener.bind(("127.0.0.1", 0))
        listener.listen()
        listener.settimeout(30)
        profiles = [dict(name=name, host="127.0.0.1", port=listener.getsockname()[1], transport="tcp", user="",
                         subsystem="", reconnect=False, map="", room=None, packages="", assets="", automation="")
                    for name in ("Alice", "Bob")]
        (root / "connections.json").write_text(json.dumps(profiles))
        revision = hashlib.sha256(SCRIPT.encode()).hexdigest()
        (root / "lua-compatibility.json").write_text(json.dumps(
            [{**profiles[1], "script": {"path": str(script), "revision": revision}}]))
        app = subprocess.Popen([binary], start_new_session=True, stderr=subprocess.DEVNULL, env=environment(home))

        def games():
            return windows("^M[*]st$")

        try:
            keyboard("search", "--sync", "--onlyvisible", "--name", "Connections", "windowfocus")
            wait_for(ready, "the launcher")
            click(1015, 808)
            with listener.accept()[0]:
                original, = wait_for(games, "the first game")
                time.sleep(2)
                keyboard("search", "--onlyvisible", "--name", "Connections", "windowraise", "windowfocus")
                click(390, 195)  # Bob
                click(1015, 808)
                with listener.accept()[0] as bob:
                    window, = wait_for(own, "the separate window of a tab")
                    time.sleep(2)
                    keyboard("windowfocus", original)
                    click(89, 141)  # Alice
                    assert own() == [window], "switching tabs"
                    bob.sendall(b"Retitle\r\n")
                    wait_for(lambda: windows("^Pier - M[*]st$") == [window], "a title from a tab in the background")
                    # The number comes after the title and moves the menu button.
                    wait_for(lambda: looks(222, 133, 1, 1)[:3] == b"\x58\x68\x00", "Bob's unread number")
                    click(256, 139)  # Bob's menu, right of the unread number
                    keyboard("key", "--delay", "120", "End", "Up", "Up", "Return")  # Detach, above Move and Close
                    wait_for(lambda: len(games()) == 2, "the detached tab")
                    other, = set(games()) - {original}
                    time.sleep(4)
                    assert own() == [window], "detaching the tab"
                    bob.sendall(b"Hide\r\n")
                    wait_for(lambda: not own(), "a hidden window")
                    time.sleep(11)  # A script cannot make windows flicker.
                    bob.sendall(b"Show\r\n")
                    wait_for(own, "a window opened from a detached tab")
                    close(other)  # Its only tab, so without a question.
                    wait_for(lambda: not own() and games() == [original], "the closed profile")
        finally:
            if app.poll() is None:
                os.killpg(app.pid, signal.SIGTERM)
                app.wait(timeout=10)


if __name__ == "__main__":
    for run in (check, check_tabs):
        with tempfile.TemporaryDirectory() as directory:
            run(Path(sys.argv[1]).resolve(), Path(directory))
    print("Separate window restored on screen, moved, resized, clicked, typed in, hidden, remembered and closed")
