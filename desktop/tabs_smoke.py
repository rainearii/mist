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
from split_smoke import looks, picture


def windows():
    result = subprocess.run(["xdotool", "search", "--onlyvisible", "--name", "^M.st$"],
                            text=True, capture_output=True, check=False)
    return result.stdout.split()


def click(x, y):
    keyboard("mousemove", str(x), str(y), "click", "1")
    time.sleep(.9)


def strip():
    """Whether the tab strip shows. Its lower edge, or nothing at all, lies right of the tabs."""
    area = looks(600, 124, 60, 36)
    return len({area[i:i + 4] for i in range(0, len(area), 4)}) > 1


def open_bob():
    click(105, 76)  # Games
    picture("games")
    click(155, 151)  # Connections…, which comes to the front
    keyboard("search", "--onlyvisible", "--name", "Connections", "windowfocus")
    click(390, 195)  # Bob
    click(1015, 808)


def client(app, profile):
    """The process of one game."""
    children = subprocess.run(["pgrep", "-P", str(app.pid)], text=True, capture_output=True, check=True).stdout.split()
    found = [int(pid) for pid in children
             if profile.encode() in Path(f"/proc/{pid}/cmdline").read_bytes()]
    assert len(found) == 1, f"{profile}: {found}"
    return found[0]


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
        picture("deaf")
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
                picture("alone")
                assert not strip(), "One tab needs no strip"
                open_bob()
                with server.accept()[0] as bob:
                    time.sleep(3)
                    assert windows() == [original]
                    assert strip(), "Two tabs need the strip"
                    keyboard("windowfocus", original)
                    alice.sendall(b"Background activity\r\n")
                    time.sleep(1)
                    enter_draft(original, bob, "bobDraft")
                    click(89, 141)  # Alice
                    click(230, 139)  # Bob's menu
                    keyboard("key", "--delay", "120", "End", "Up", "Up", "Return")  # Detach, above Move and Close
                    wait_for(lambda: len(windows()) == 2)
                    other, = set(windows()) - {original}
                    keyboard("windowfocus", other)
                    time.sleep(4)  # Wait for the detached WebKit view and window list.
                    assert not strip(), "The detached tab is alone"
                    click(330, 76)  # Window
                    picture("window")
                    click(425, 190)  # Move to another window…
                    picture("move")
                    keyboard("key", "--delay", "120", "Down", "Return")  # To the window of Alice
                    wait_for(lambda: windows() == [original])
                    time.sleep(.6)  # Let the window manager finish destroying the source.
                    keyboard("windowfocus", original)
                    time.sleep(1)
                    picture("rejoined")
                    assert strip(), "Two tabs again"
                    keyboard("key", "Return")
                    receive(bob, b"bobDraft")
                    keyboard("key", "ctrl+Page_Up")
                    time.sleep(1)
                    keyboard("key", "Return")
                    receive(alice, b"aliceDraft")
                    for keys, peer, text in (("ctrl+Tab", bob, "tabOn"), ("ctrl+shift+Tab", alice, "tabBack"),
                                             ("ctrl+shift+Tab", bob, "tabAround"), ("ctrl+Tab", alice, "tabHome")):
                        keyboard("key", keys)
                        time.sleep(1)
                        keyboard("type", "--delay", "55", text)
                        keyboard("key", "Return")
                        picture(text)
                        receive(peer, text.encode())
                    assert not select.select([server], [], [], .2)[0], "Unexpected reconnect"
                    # The other game ends by itself. The one on screen keeps the keyboard.
                    os.kill(client(app, "Bob"), signal.SIGTERM)
                    time.sleep(4)
                    assert not strip(), "The last tab needs no strip"
                    picture("left")
                    keyboard("type", "--delay", "55", "aliceAlone")
                    keyboard("key", "Return")
                    receive(alice, b"aliceAlone")
                    open_bob()
                with server.accept()[0] as bob:
                    time.sleep(3)
                    assert windows() == [original] and strip()
                    click(1196, 140)
                    click(1189, 137)
                    wait_for(lambda: not windows())
                    for peer in (alice, bob):
                        peer.settimeout(5)
                        assert not peer.recv(1), "Expected a closed session"
            # Bob's preferences ask for a window of its own.
            display = root / "profiles" / "Bob" / "display.json"
            settings = json.loads(display.read_text()) if display.exists() else {
                "font": 14, "timestamps": False, "scrollbar": True,
                "map": dict(grid=False, ids=False, round=False, borders=True, perspective=False,
                            size=10, exits=1.0, stroke=1.0)}
            settings.setdefault("interface", {})["openInTab"] = False
            display.write_text(json.dumps(settings))
            opened = []
            for x, count in ((280, 1), (390, 2)):  # Alice, then Bob
                keyboard("search", "--onlyvisible", "--name", "Connections", "windowraise", "windowfocus")
                time.sleep(1)
                click(x, 195)
                click(1015, 808)
                opened.append(server.accept()[0])
                wait_for(lambda: len(windows()) == count)
            for peer in opened:
                peer.close()
        finally:
            if app.poll() is None:
                os.killpg(app.pid, signal.SIGTERM)
                app.wait(timeout=10)


if __name__ == "__main__":
    with tempfile.TemporaryDirectory() as directory:
        smoke(Path(sys.argv[1]).resolve(), Path(directory))
    print("A strip for two tabs only, tab detach, rejoin, keyboard switching, draft isolation, confirmed close and own window passed")
