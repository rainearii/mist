"""Exercise the native launcher against a disposable loopback SSH gateway.

Requires asyncssh, Xvfb and xdotool. Pass the path to mist-desktop and set
MUD_CLIENT to the absolute path of the matching mist-client executable.
"""
import asyncio
import json
import os
from pathlib import Path
import signal
import subprocess
import sys
import tempfile
import time

import virtual_screen
import asyncssh

from launcher_smoke import keyboard, wait_for


def exercise(binary, home, port, connected):
    root = home / ".mud-client"
    root.mkdir()
    key = home / "test key"
    profile = dict(name="Gateway", host="127.0.0.1", port=port, transport="ssh",
                   user="pilot", subsystem="game", reconnect=False, map="", room=None,
                   packages="", assets="", automation="")
    (root / "connections.json").write_text(json.dumps([profile]))
    app = subprocess.Popen(
        [binary], env={**os.environ, "HOME": str(home), "MIST_SSH_CONFIG_DIR": str(home / "config"), "MESA_SHADER_CACHE_DISABLE": "true"},
        start_new_session=True,
    )
    try:
        keyboard("search", "--sync", "--onlyvisible", "--name", "M[*]st", "windowfocus")
        time.sleep(3)
        # Host → port → transport → authentication. Select private key.
        keyboard("key", "Tab", "Tab", "Tab", "End", "Tab")
        time.sleep(.5)
        # User → subsystem → key → browse → generate.
        keyboard("key", "Tab", "Tab", "Tab", "Tab", "Return")
        time.sleep(.5)
        keyboard("type", str(key))
        keyboard("key", "Tab", "Tab")
        keyboard("type", "disposable test passphrase")
        keyboard("key", "Tab")
        keyboard("type", "disposable test passphrase")
        keyboard("key", "Return")
        wait_for((home / "test key.pub").exists)
        time.sleep(.5)
        keyboard("key", "Escape")
        time.sleep(.3)
        keyboard("key", "ctrl+s")
        wait_for((root / "ssh-identities.json").exists)
        saved, = json.loads((root / "ssh-identities.json").read_text())
        assert saved["identity"] == str(key)
        assert "passphrase" not in str(saved)
        keyboard("key", "ctrl+Return")
        time.sleep(4)
        # The untrusted host dialog focuses Cancel first.
        keyboard("key", "Tab", "Return")
        wait_for((home / "config" / "mist" / "ssh" / "known_hosts").exists)
        time.sleep(3)
        keyboard("type", "disposable test passphrase")
        keyboard("key", "Return")
        wait_for(connected.is_set)
        keyboard("search", "--sync", "--onlyvisible", "--name", "^M[*]st$")
        print("Native key generation, profile save, host trust, key unlock and SSH subsystem passed")
    finally:
        os.killpg(app.pid, signal.SIGTERM)
        app.wait(timeout=10)


async def check(binary, home):
    connected = asyncio.Event()

    class Gateway(asyncssh.SSHServer):
        def begin_auth(self, username):
            return True

        def public_key_auth_supported(self):
            return True

        def validate_public_key(self, username, key):
            return username == "pilot" and key == asyncssh.read_public_key(str(home / "test key.pub"))

    async def serve(process):
        if process.subsystem == "game":
            connected.set()
            process.stdout.write("Welcome to the harbour.\r\n")
            await process.stdin.read()

    async with asyncssh.create_server(
        Gateway, "127.0.0.1", 0, server_host_keys=[asyncssh.generate_private_key("ssh-ed25519")],
        process_factory=serve,
    ) as server:
        await asyncio.to_thread(exercise, binary, home, server.get_port(), connected)


if __name__ == "__main__":
    with tempfile.TemporaryDirectory() as directory:
        asyncio.run(check(sys.argv[1], Path(directory)))
