"""Run with MUD_CLIENT and TSUNAMI_PACKAGE_DIR pointing to trusted local files."""

import json
import os
from pathlib import Path
import re
import socket
import subprocess
import tempfile
import unittest


def packet(name, value):
    return b"\xff\xfa\xc9" + name.encode() + b" " + json.dumps(value).encode() + b"\xff\xf0"


def receive_until(peer, marker):
    data = bytearray()
    while marker not in data:
        chunk = peer.recv(4096)
        if not chunk or len(data) > 65536:
            raise AssertionError("Missing response from loopback client")
        data.extend(chunk)
    return bytes(data)


@unittest.skipUnless(os.environ.get("TSUNAMI_PACKAGE_DIR"), "requires trusted TsunamiMapper.mpackage")
class TsunamiMapper(unittest.TestCase):
    def test_standalone_sync(self):
        binary = Path(os.environ.get("MUD_CLIENT", "target/debug/mist-client")).resolve()
        package = Path(os.environ["TSUNAMI_PACKAGE_DIR"]).resolve() / "TsunamiMapper.mpackage"
        with tempfile.TemporaryDirectory() as home, socket.socket() as server:
            server.bind(("127.0.0.1", 0))
            server.listen()
            server.settimeout(10)
            args = [binary, "127.0.0.1", str(server.getsockname()[1]), "--home", home, "--package", package]
            with subprocess.Popen(args, cwd=home, stdin=subprocess.PIPE, stdout=subprocess.DEVNULL) as client:
                try:
                    peer, _ = server.accept()
                    with peer:
                        peer.settimeout(5)
                        peer.sendall(b"\xff\xfb\xc9")
                        receive_until(peer, b"\xff\xfd\xc9")
                        client.stdin.write(b"tmap setup\n")
                        client.stdin.flush()
                        setup = receive_until(peer, b"gmcp enable area")
                        self.assertIn(b"gmcp enable room", setup)
                        room = packet("room", dict(id=64, areaid="Town", x=0, y=0, z=0, placed=1, exit_ids={"east":65}))
                        peer.sendall(room)
                        # A second room event must not start a competing sync.
                        response = bytearray()
                        while not (match := re.search(rb"Map.Sync ([^\xff]+)\xff\xf0", response)):
                            response.extend(receive_until(peer, b"\xff\xf0"))
                            self.assertLess(len(response), 65536)
                        key = json.loads(match[1])["map"]
                        self.assertRegex(key, r"^[A-Za-z0-9_-]{8,40}$")
                        rows = [[64, "Town", 0, 0, 0, {"east":65}, {}, []],
                                [65, "Town", 1, 0, 0, {"west":64}, {}, []]]
                        peer.sendall(packet("Map.Begin", dict(map=key, scope="character", full=1, total=2))
                                     + packet("Map.Rooms", dict(map=key, rooms=rows))
                                     + packet("Map.End", dict(map=key, sent=2)) + room
                                     + b"\xff\xfd\x7e")
                        response.extend(receive_until(peer, b"\xff\xfc\x7e"))
                        self.assertEqual(response.count(b"Map.Sync "), 1)
                        self.assertTrue(any(Path(home).rglob("*.dat")))
                finally:
                    client.terminate()


if __name__ == "__main__":
    unittest.main()
