"""Check what the game listing check accepts and refuses."""
import json
from pathlib import Path
import re
import struct
import tempfile
import unittest
import zlib

import check_games

GOOD = {"name": "My Game", "host": "game.example", "port": 4000, "tls": True,
        "website": "https://www.game.example", "about": "A flooded city.", "language": "English"}


def chunk(kind, data=b""):
    return struct.pack(">I", len(data)) + kind + data + struct.pack(">I", zlib.crc32(kind + data))


def png(width=240, height=60, extra=b""):
    rows = zlib.compress((b"\0" * (width + 1)) * height)
    return (b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", struct.pack(">IIBBBBB", width, height, 8, 0, 0, 0, 0))
            + extra + chunk(b"IDAT", rows) + chunk(b"IEND"))


class CheckGames(unittest.TestCase):
    def check(self, folders):
        with tempfile.TemporaryDirectory() as root:
            for name, files in folders.items():
                (Path(root) / name).mkdir()
                for file, data in files.items():
                    (Path(root) / name / file).write_bytes(data)
            return check_games.problems(Path(root))

    def one(self, badge=None, **change):
        game = {k: v for k, v in {**GOOD, **change}.items() if v is not None}
        files = {"game.json": json.dumps(game).encode()}
        if badge is not None:
            files["badge.png"] = badge
        return self.check({"my-game": files})

    def test_accepts_a_good_listing(self):
        self.assertEqual(self.one(), [])
        self.assertEqual(self.one(badge=png()), [])
        self.assertEqual(self.one(name="Conan v1.5 (local) - It's", host="local.internal-game.example"), [])
        self.assertEqual(self.one(mssp="status.game.example:65535"), [])
        self.assertEqual(self.one(host="mud.xn--p1ai", language="Українська"), [])

    def test_the_listings_and_the_guide_example(self):
        self.assertEqual(check_games.problems(check_games.GAMES), [])
        guide = (check_games.GAMES / "README.md").read_text(encoding="utf-8")
        example = re.search(r"^    \{.*?^    \}", guide, re.M | re.S)[0]
        self.assertEqual(check_games.game_problems(example.encode())[1], [])

    def test_refuses_bad_fields(self):
        for field, value in [
            ("name", None), ("name", " "), ("name", "x" * 41), ("name", "a\nb"), ("name", "a\u202eb"),
            ("name", "Star: Wars"), ("name", "a/b"), ("name", "a\\b"), ("name", "What?"), ("name", "M*U*D"), ("name", "a."), ("name", "--x"),
            ("name", "Con"), ("name", "lpt1.x"), ("host", "game.localhost"), ("host", "game.local"), ("host", "db.internal"),
            ("host", "nas.lan"), ("host", "0x7f.0x1"), ("host", "game.0xa"), ("name", "CONIN$"), ("name", "conout$.x"), ("mssp", "db.internal:4000"),
            ("host", "192.0.2.1"), ("host", "localhost"), ("host", "Game.example"), ("host", "game.example:4000"),
            ("host", "a..example"), ("port", "4000"), ("port", 0), ("port", 65536), ("port", True),
            ("tls", "true"), ("website", "game.example"), ("website", "javascript:alert(1)"),
            ("website", "https://user@game.example"), ("website", "https://game.example/a b"),
            ("about", "x" * 201), ("language", ["English"]), ("script", "x"),
            ("mssp", True), ("mssp", ""), ("mssp", "game.example"), ("mssp", "192.0.2.1:4000"), ("mssp", "game.example:0"),
            ("mssp", "game.example:65536"), ("mssp", "https://game.example:4000"), ("mssp", "game.example:4000\n"),
        ]:
            with self.subTest(field=field, value=value):
                self.assertEqual(len(self.one(**{field: value})), 1)

    def test_refuses_bad_files(self):
        good = json.dumps(GOOD).encode()
        for files in ({}, {"game.json": b"[]"}, {"game.json": b"\xff"}, {"game.json": b"{"},
                      {"game.json": good[:-1] + b', "port": 1}'}, {"game.json": good, "run.sh": b""}):
            with self.subTest(files=files):
                self.assertEqual(len(self.check({"my-game": files})), 1)
        self.assertEqual(len(self.check({"My Game": {"game.json": good}})), 1)
        with tempfile.TemporaryDirectory() as root:
            (Path(root) / "game.json").write_bytes(good)
            self.assertEqual(len(check_games.problems(Path(root))), 1)

    def test_refuses_bad_badges(self):
        for badge in (b"GIF89a", png(120, 30), png(extra=chunk(b"acTL", b"\0" * 8)), png() + b"more",
                      png()[:-12], png(extra=chunk(b"tEXt", b"x" * 50_000))):
            with self.subTest(size=len(badge)):
                self.assertEqual(len(self.one(badge=badge)), 1)

    def test_refuses_the_same_game_twice(self):
        other = json.dumps({**GOOD, "name": "Other"}).encode()
        same_name = json.dumps({**GOOD, "name": "MY GAME", "port": 4001}).encode()
        good = json.dumps(GOOD).encode()
        self.assertEqual(len(self.check({"a": {"game.json": good}, "b": {"game.json": other}})), 1)
        self.assertEqual(len(self.check({"a": {"game.json": good}, "b": {"game.json": same_name}})), 1)


if __name__ == "__main__":
    unittest.main()
