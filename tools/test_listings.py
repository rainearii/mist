"""Test how the listed games are put beside a page or an app."""
import json
import tempfile
import unittest
from pathlib import Path

import listings


class Listings(unittest.TestCase):
    def test_every_game_comes_with_its_badge(self):
        with tempfile.TemporaryDirectory() as folder:
            games, output = Path(folder) / "games", Path(folder) / "out"
            output.mkdir()
            for name, title in (("b-game", "älter"), ("a-game", "Zoo"), ("c-game", "apple")):
                (games / name).mkdir(parents=True)
                (games / name / "game.json").write_text(json.dumps({"name": title, "host": name}), encoding="utf-8")
            (games / "README.md").write_text("not a game")
            (games / "a-game/badge.png").write_bytes(b"picture")
            listings.collect(output, games)
            listed = json.loads((output / "listed.json").read_text(encoding="utf-8"))
            self.assertEqual([game["name"] for game in listed], ["apple", "Zoo", "älter"])
            self.assertEqual([game.get("badge") for game in listed], [None, "listed-a-game.png", None])
            self.assertEqual((output / "listed-a-game.png").read_bytes(), b"picture")
            self.assertEqual(len(list(output.iterdir())), 2)


if __name__ == "__main__":
    unittest.main()
