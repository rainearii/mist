"""Apply and roll back a signed local update in the real launcher under Xvfb."""
import json
import os
from pathlib import Path
import shutil
import signal
import subprocess
import sys
import tempfile
import time

import virtual_screen
import gi
gi.require_version("Gdk", "3.0")
from gi.repository import Gdk
from launcher_smoke import keyboard, panel, wait_for


def ready():
    # GTK may expose a window long before WebKit paints the focused form.
    root = Gdk.get_default_root_window()
    image = Gdk.pixbuf_get_from_window(root, 0, 0, root.get_width(), root.get_height())
    if image is None:
        return False
    pixels = image.get_pixels()
    # The Auto theme follows GTK. Match either launcher focus outline.
    return any(bytes.fromhex(color) in pixels for color in ("004d91", "fbd895"))



def run(source, root):
    package = Path(__file__).resolve().parents[1] / "tools" / "portable.py"
    key, public = root / "private.pem", root / "public.pem"
    feed, folder = root / "Feed", root / "Portable Client"
    subprocess.run(["openssl", "genpkey", "-algorithm", "ED25519", "-out", key], check=True)
    subprocess.run(["openssl", "pkey", "-in", key, "-pubout", "-out", public], check=True)
    subprocess.run([sys.executable, package, "pack", "--bin", source, "--sequence", "5",
                    "--output", folder, "--feed", feed, "--public-key", public], check=True)
    subprocess.run([sys.executable, package, "publish", "--bin", source, "--sequence", "6",
                    "--output", feed, "--signing-key", key], check=True)

    for n in range(1, 5):
        shutil.copytree(folder / "versions" / "5", folder / "versions" / str(n))

    def state():
        return json.loads((folder / "active.json").read_text())

    def current():
        return state()["current"]

    app = subprocess.Popen([folder / "mist"], start_new_session=True,
                           env={**os.environ, "MESA_SHADER_CACHE_DISABLE": "true"})
    try:
        keyboard("search", "--sync", "--onlyvisible", "--name", "M[*]st", "windowfocus")
        wait_for(ready)
        # Once the window has opened, three earlier releases are left and the newest is the way back.
        wait_for(lambda: not (folder / "versions" / "1").exists())
        assert all((folder / "versions" / str(n)).is_dir() for n in range(2, 6))
        assert state()["previous"] == 4
        # Updates, then Web links, are the last sidebar controls before the active tab.
        panel("connection")
        keyboard("key", "shift+Tab", "shift+Tab", "Return")
        time.sleep(.7)
        def automatic():
            return json.loads((folder / "updates.json").read_text())["automatic"]

        keyboard("key", "Tab", "Tab", "Tab", "Tab", "Return")
        wait_for(automatic)
        time.sleep(.5)
        keyboard("key", "shift+Tab", "Tab", "Return")
        wait_for(lambda: not automatic())
        time.sleep(.5)
        keyboard("key", "shift+Tab", "shift+Tab", "Return")
        wait_for(lambda: current() == 6)
        time.sleep(.8)
        assert app.poll() is None
        # Open rollback. The safe default is Cancel.
        keyboard("key", "Tab", "Return", "Return")
        time.sleep(.5)
        assert current() == 6
        keyboard("key", "Return", "Tab", "Return")
        wait_for(lambda: current() == 5)
        wait_for(lambda: state()["previous"] == 4)
        assert (folder / "versions" / "6").is_dir()
        assert app.poll() is None
    finally:
        if app.poll() is None:
            os.killpg(app.pid, signal.SIGTERM)
            app.wait(timeout=30)


if __name__ == "__main__":
    with tempfile.TemporaryDirectory() as directory:
        run(Path(sys.argv[1]).resolve(), Path(directory))
    print("Portable launcher removed an old release, toggled automatic updates, installed and rolled back a signed release without restarting")
