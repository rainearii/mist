"""Run with xvfb-run -s '-screen 0 1280x960x24' and the local GTK build."""
import json
import os
from pathlib import Path
import select
import signal
import socket
import subprocess
import sys
import tempfile
import time

from launcher_smoke import keyboard, wait_for
from update_smoke import ready
from profiles_smoke import receive


def windows():
    result = subprocess.run(["xdotool", "search", "--onlyvisible", "--name", "^M.st$"],
                            text=True, capture_output=True, check=False)
    return result.stdout.split()


def place(window):
    text = subprocess.run(["xdotool", "getwindowgeometry", "--shell", window],
                          text=True, capture_output=True, check=True).stdout
    values = dict(line.split("=") for line in text.split())
    return [int(values[key]) for key in ("X", "Y", "WIDTH", "HEIGHT")]


def picture(name):
    """Keeps a look at the window for a person when SPLIT_SHOTS names a folder."""
    if folder := os.environ.get("SPLIT_SHOTS"):
        subprocess.run(["ffmpeg", "-loglevel", "error", "-y", "-f", "x11grab", "-i", os.environ["DISPLAY"],
                        "-frames:v", "1", f"{folder}/{name}.png"], check=False)


def looks(x, y, width, height):
    """The colours of a part of the screen."""
    return subprocess.run(["ffmpeg", "-loglevel", "error", "-f", "x11grab", "-video_size", f"{width}x{height}",
                           "-i", f"{os.environ['DISPLAY']}+{x},{y}", "-frames:v", "1", "-f", "rawvideo", "-"],
                          capture_output=True, check=True).stdout


def click(x, y):
    keyboard("mousemove", str(x), str(y), "click", "1")
    time.sleep(.9)


def enter_draft(window, peer, draft):
    # A native window can appear before WebKit accepts input. Establish that
    # keyboard events reach this connection before testing the draft.
    keyboard("windowfocus", window)
    peer.settimeout(1)
    for _ in range(12):
        keyboard("key", "ctrl+a")
        keyboard("type", "--delay", "55", "ready")
        keyboard("key", "Return")
        try:
            if b"ready\r\n" in peer.recv(1024):
                break
        except TimeoutError:
            pass
    else:
        raise AssertionError("Console never accepted the readiness command")
    time.sleep(.9)
    keyboard("key", "ctrl+a")
    keyboard("type", "--delay", "55", draft)


def smoke(binary, home):
    root = home / ".mud-client"
    root.mkdir()
    with socket.socket() as server:
        server.bind(("127.0.0.1", 0))
        server.listen()
        server.settimeout(20)
        profiles = [dict(name=name, host="127.0.0.1", port=server.getsockname()[1],
                         transport="tcp", user="", subsystem="", reconnect=False,
                         map="", room=None, packages="", assets="", automation="")
                    for name in ("Alice", "Bob")]
        (root / "connections.json").write_text(json.dumps(profiles))
        app = subprocess.Popen([binary], start_new_session=True,
                               env={**os.environ, "HOME": str(home), "WEBKIT_DISABLE_DMABUF_RENDERER": "1"})
        try:
            keyboard("search", "--sync", "--onlyvisible", "--name", "Connections", "windowfocus")
            wait_for(ready)
            click(1015, 808)
            with server.accept()[0] as alice:
                wait_for(lambda: len(windows()) == 1)
                original, = windows()
                time.sleep(2)
                keyboard("windowfocus", original)
                enter_draft(original, alice, "aliceDraft")
                keyboard("search", "--onlyvisible", "--name", "Connections", "windowraise", "windowfocus")
                click(390, 195)  # Bob
                click(1015, 808)
                with server.accept()[0] as bob:
                    time.sleep(3)
                    assert windows() == [original]
                    keyboard("windowfocus", original)
                    picture("tabs")
                    tabs = looks(210, 122, 60, 30)
                    assert len(set(tabs)) > 20, "The tabs are not drawn"
                    click(162, 76)  # The Toolbox menu opens over both tabs.
                    picture("menu")
                    assert looks(210, 122, 60, 30) != tabs, "The menu is not drawn over the tabs"
                    click(155, 139)  # Its entry there, not Alice's tab below it.
                    picture("entry")
                    keyboard("key", "Escape")
                    time.sleep(.6)
                    left, top, width, height = place(original)
                    click(left + width // 4, top + height - 16)  # the command line, left of its emoji button
                    enter_draft(original, bob, "stillBob")
                    keyboard("key", "Return")
                    receive(bob, b"stillBob")
                    click(230, 139)  # Bob's menu
                    # Show beside > Alice, above Detach, Move and Close.
                    keyboard("key", "--delay", "120", "End", "Up", "Up", "Up", "Right", "Return")
                    time.sleep(2)
                    picture("beside")
                    enter_draft(original, bob, "bobDraft")
                    left, top, width, height = place(original)
                    # The left game takes the keyboard on a click, without a tab switch.
                    click(left + width // 4, top + height // 2)
                    enter_draft(original, alice, "aliceDraft")
                    picture("clicked")
                    keyboard("key", "Return")
                    receive(alice, b"aliceDraft")
                    click(left + width * 5 // 8, top + height - 16)  # its command line
                    keyboard("key", "Return")
                    receive(bob, b"bobDraft")
                    # Drag the divider between them to the left, then type in both without a click.
                    before = looks(left + width // 4, top + height // 2, width // 2, 40)
                    keyboard("mousemove", str(left + width // 2), str(top + height // 2), "mousedown", "1")
                    for part in range(1, 11):
                        keyboard("mousemove", str(left + width // 2 - width * part // 50), str(top + height // 2))
                        time.sleep(.05)
                    keyboard("mouseup", "1")
                    time.sleep(1)
                    picture("dragged")
                    assert looks(left + width // 4, top + height // 2, width // 2, 40) != before, "Nothing moved"
                    kept = json.loads((root / "side-by-side.json").read_text())
                    assert abs(kept["2"][1][0] - .3) < .01, kept
                    enter_draft(original, bob, "afterDrag")
                    keyboard("key", "Return")
                    receive(bob, b"afterDrag")
                    # What was Alice's is Bob's now.
                    click(left + width * 2 // 5, top + height // 2)
                    enter_draft(original, bob, "bobIsWide")
                    keyboard("key", "Return")
                    receive(bob, b"bobIsWide")
                    keyboard("mousemove", str(left + width * 3 // 10), str(top + height // 2),
                             "click", "--repeat", "2", "--delay", "80", "1")
                    time.sleep(1)
                    picture("even")
                    assert json.loads((root / "side-by-side.json").read_text())["2"][1] == [], "Not even again"
                    click(left + width * 2 // 5, top + height // 2)
                    enter_draft(original, alice, "aliceIsBack")
                    keyboard("key", "Return")
                    receive(alice, b"aliceIsBack")
                    click(left + width * 5 // 8, top + height - 16)
                    # Keys on the strip must follow the game that was clicked.
                    keyboard("key", "ctrl+Page_Up")
                    time.sleep(1)
                    enter_draft(original, alice, "aliceAgain")
                    keyboard("key", "Return")
                    receive(alice, b"aliceAgain")
                    assert not select.select([server], [], [], .2)[0], "Unexpected reconnect"
        finally:
            if app.poll() is None:
                os.killpg(app.pid, signal.SIGTERM)
                app.wait(timeout=10)


if __name__ == "__main__":
    with tempfile.TemporaryDirectory() as directory:
        smoke(Path(sys.argv[1]).resolve(), Path(directory))
    print("A menu over the tabs, and two games side by side, each typed into after a click,\n"
          "and the divider between them, passed")
