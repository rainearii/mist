"""A web page opened from a portable pack must get the player's own home folder. Run it like the other window checks."""
import os
from pathlib import Path
import signal
import subprocess
import sys
import tempfile
import time

from launcher_smoke import keyboard, save_screen, wait_for
from update_smoke import ready


def run(source, root):
    folder, home, tools, seen = root / "Portable", root / "home", root / "bin", root / "seen"
    pack = Path(__file__).resolve().parents[1] / "tools/portable.py"
    subprocess.run([sys.executable, pack, "pack", "--bin", source, "--sequence", "1", "--output", folder], check=True)
    home.mkdir()
    tools.mkdir()
    # Stands for the browser.
    opener = tools / "xdg-open"
    opener.write_text(f'#!/bin/sh\necho "$1 $HOME ${{XDG_CONFIG_HOME-none}} ${{XDG_CACHE_HOME-none}}" > "{seen}.new"\nmv "{seen}.new" "{seen}"\n')
    opener.chmod(0o755)
    env = {**os.environ, "HOME": str(home), "PATH": f"{tools}:{os.environ['PATH']}", "MESA_SHADER_CACHE_DISABLE": "true"}
    env.pop("XDG_CONFIG_HOME", None)
    app = subprocess.Popen([folder / "mist"], env=env, start_new_session=True)
    try:
        keyboard("search", "--sync", "--onlyvisible", "--name", "Connections", "windowfocus")
        wait_for(ready)
        time.sleep(1)
        # The tab Find games, then the link under its list: "List your game".
        keyboard("mousemove", *FIND, "click", "1")
        time.sleep(1)
        keyboard("mousemove", *LINK, "click", "1")
        wait_for(seen.exists)
        page, *where = seen.read_text().split()
        assert page.startswith("https://github.com/rainearii/mist"), page
        assert where == [str(home), "none", "none"], where
    finally:
        save_screen()
        os.killpg(app.pid, signal.SIGTERM)
        app.wait(timeout=30)


FIND, LINK = ("372", "154"), ("470", "729")

if __name__ == "__main__":
    with tempfile.TemporaryDirectory() as directory:
        run(Path(sys.argv[1]).resolve(), Path(directory))
    print("Opened a web page with the player's own home folder")
