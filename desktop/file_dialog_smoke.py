"""Run with xvfb-run and xdotool. Uses only a temporary profile and loopback."""
import os
from pathlib import Path
import signal
import socket
import subprocess
import sys
import tempfile
import time

from loading_smoke import close


def keyboard(*args):
    subprocess.run(["xdotool", *args], check=True, timeout=45)


def focus(title):
    # xdotool exits with BadWindow when another window closes during its search.
    deadline = time.monotonic() + 45
    while True:
        try:
            keyboard("search", "--sync", "--onlyvisible", "--name", title, "windowfocus")
            break
        except subprocess.CalledProcessError:
            if time.monotonic() > deadline:
                raise
            time.sleep(.1)
    time.sleep(.4)


def check(binary, home):
    selection = home / "local choice.txt"
    selection.write_text("test")
    script = home / "choose.lua"
    script.write_text("""
        local path = assert(invokeFileDialog(true, "Select test", "/missing/folder"))
        assert(path == getMudletHomeDir() .. "/local choice.txt")
        assert(invokeFileDialog(false, "Cancel test") == "")
        tempTimer(.2, function() send("dialog-ok", false) end)
    """)
    with socket.socket() as listener:
        listener.bind(("127.0.0.1", 0))
        listener.listen()
        listener.settimeout(45)
        args = [binary, "127.0.0.1", str(listener.getsockname()[1]),
                "--home", home, "--script", script]
        app = subprocess.Popen(args, stdin=subprocess.DEVNULL, start_new_session=True,
            env={**os.environ, "HOME": str(home), "MESA_SHADER_CACHE_DISABLE": "true"})
        try:
            focus("Select test")
            keyboard("key", "ctrl+l")
            keyboard("type", str(selection))
            keyboard("key", "Return")
            focus("Cancel test")
            keyboard("key", "Escape")
            with listener.accept()[0] as peer:
                peer.settimeout(45)
                with peer.makefile("rb") as stream:
                    assert stream.readline(128) == b"dialog-ok\r\n"
            close()
            assert app.wait(timeout=45) == 0
        finally:
            if app.poll() is None:
                os.killpg(app.pid, signal.SIGTERM)
                app.wait(timeout=10)


if __name__ == "__main__":
    with tempfile.TemporaryDirectory() as directory:
        check(Path(sys.argv[1]).resolve(), Path(directory))
    print("Native file selection and folder cancellation passed")
