"""Run a local Lua mapper script through the client selected by MUD_CLIENT."""

import os
from pathlib import Path
import socket
import subprocess
import tempfile
import unittest

HOST = "127.0.0.1"
TARGET = Path(os.environ.get("CARGO_TARGET_DIR", Path(__file__).resolve().parents[1] / "target"))
EXE = "mist-client.exe" if os.name == "nt" else "mist-client"
CLIENT = Path(os.environ.get("MUD_CLIENT", TARGET / "debug" / EXE)).resolve()


class LuaMapperTest(unittest.TestCase):
    def test_mapper_loads_title_from_separate_socket_and_database(self):
        with tempfile.TemporaryDirectory() as directory, socket.socket() as game, socket.socket() as feed:
            for listener in (game, feed):
                listener.bind((HOST, 0))
                listener.listen()
                listener.settimeout(20)
            script = Path(directory) / "map.lua"
            script.write_text(f"local port = {feed.getsockname()[1]}\n" + r"""
                local u = require("lua-utf8")
                local env = require("luasql.sqlite3").sqlite3()
                local db = assert(env:connect(":memory:"))
                assert(db:execute("CREATE TABLE titles (title TEXT)"))
                registerAnonymousEventHandler("sysMapWindowOpened", function()
                    local source = assert(require("socket").connect("127.0.0.1", port))
                    assert(source:settimeout(5))
                    local line = assert(source:receive())
                    assert(source:getstats() == #line + 2)
                    source:close()
                    local title = u.normalize_nfc(u.clean(line, ""))
                    assert(title == "Mariner's Café 船")
                    assert(db:execute("INSERT INTO titles VALUES (?)", title))
                    local rows = assert(db:execute("SELECT title FROM titles WHERE rowid=?", db:getlastautoid()))
                    assert(rows:getcoltypes()[1]=="TEXT")
                    setMapWindowTitle(rows:fetch())
                    assert(getMapWindowTitle()==title)
                    send("map-ready",false)
                end)
                tempTrigger("open-map", function() assert(openMapWidget("right")) end)
            """, encoding="utf8")
            with subprocess.Popen(
                [CLIENT, HOST, str(game.getsockname()[1]), "--home", directory, "--script", script],
                stdin=subprocess.PIPE, stdout=subprocess.DEVNULL,
            ) as client:
                try:
                    with game.accept()[0] as session:
                        session.sendall(b"open-map\r\n")
                        with feed.accept()[0] as connection:
                            connection.sendall("Mariner's Cafe\u0301 船".encode() + b"\xff\r\n")
                        session.settimeout(10)
                        wire = bytearray()
                        while b"map-ready" not in wire:
                            data = session.recv(4096)
                            self.assertTrue(data)
                            wire.extend(data)
                            self.assertLess(len(wire), 65536)
                        self.assertNotIn(b"Mariner", wire)
                finally:
                    if client.poll() is None:
                        client.terminate()


if __name__ == "__main__":
    unittest.main()
