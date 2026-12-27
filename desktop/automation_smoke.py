"""Exercise the Linux automation editor under Xvfb with GTK, xdotool and xclip."""
import json
import os
from pathlib import Path
import signal
import subprocess
import sys
import tempfile
import time

from launcher_smoke import keyboard, panel, wait_for, save_opened
from picker_smoke import read_field
from update_smoke import ready


def tabs(n):
    keyboard("key", *(["Tab"] * n))


def set_clipboard(text):
    subprocess.run(["xclip", "-selection", "clipboard"], input=text.encode(),
                   stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL, check=True, timeout=5)


def replace(text):
    # WebKit can service several queued paste requests after the clipboard
    # has already changed. Send each field's literal keystrokes in order.
    keyboard("key", "ctrl+a")
    keyboard("type", "--clearmodifiers", "--delay", "18", "--", text)


def check(binary, home):
    client = Path(os.environ.get("MUD_CLIENT", binary.with_name("mist-client"))).resolve()
    rules = home / "local rules.json"
    source = 'scoutCount = (scoutCount or 0) + 1'
    env = {**os.environ, "HOME": str(home), "MESA_SHADER_CACHE_DISABLE": "true"}
    app = subprocess.Popen([binary], env=env, start_new_session=True)
    try:
        keyboard("search", "--sync", "--onlyvisible", "--name", "M[*]st", "windowfocus")
        wait_for(ready)
        save_opened(home / ".mud-client", "Harbour")
        panel("scripts", 1)
        replace(str(rules))
        # Pass Browse to reach Edit automation.
        tabs(2)
        keyboard("key", "Return")
        time.sleep(3)
        # Aliases is initially selected. Move past the rule list to New rule.
        tabs(2)
        keyboard("key", "Return")
        time.sleep(.8)
        replace("harbour")
        keyboard("key", "Tab", "Tab", "Tab")
        replace("^scout$")
        # Escape in the source search field focuses its Lua editor.
        keyboard("key", "Tab", "Escape")
        replace(source)
        keyboard("key", "ctrl+s")
        wait_for(rules.exists)
        alias, = json.loads(rules.read_bytes())["aliases"]
        assert alias == dict(name="harbour", enabled=True, parent=None, source=source, data="^scout$"), alias
        time.sleep(.5)
        keyboard("key", "Escape")
        time.sleep(.4)
        keyboard("key", "Return")
        time.sleep(3)
        # Reopen the selected alias and copy its Lua from the text area.
        tabs(5)
        keyboard("key", "ctrl+f", "Escape")
        set_clipboard("unverified")
        assert read_field() == source
    finally:
        if app.poll() is None:
            os.killpg(app.pid, signal.SIGTERM)
            app.wait(timeout=15)

    # Check invalid regex rejection against the revision saved by the GUI.
    edit = [client, "--edit-automation", rules]
    snapshot = json.loads(subprocess.check_output(edit, env=env, timeout=10))
    previous = rules.read_bytes()
    snapshot["data"]["aliases"][0]["data"] = "("
    rejected = subprocess.run([*edit, "--save", snapshot["revision"]], env=env,
                              input=json.dumps(snapshot["data"]).encode(), capture_output=True, timeout=10)
    assert rejected.returncode != 0 and b"regex pattern" in rejected.stderr, rejected
    assert rules.read_bytes() == previous
    # Startup scripts run after restoring automation. Close before any TCP connection.
    script = home / "check.lua"
    script.write_text("""
        assert(scoutCount == nil)
        expandAlias("scouting", false)
        assert(scoutCount == nil)
        expandAlias("scout", false)
        assert(scoutCount == 1)
        print("scout verified")
        closeProfile()
    """)
    result = subprocess.run([client, "127.0.0.1", "1", "--home", home, "--automation", rules,
                             "--script", script], env=env, capture_output=True, timeout=10)
    assert result.returncode == 0 and b"scout verified" in result.stdout, result


if __name__ == "__main__":
    with tempfile.TemporaryDirectory() as directory:
        check(Path(sys.argv[1]).resolve(), Path(directory))
    print("Created, reopened and validated an alias and confirmed exact matching in Lua")
