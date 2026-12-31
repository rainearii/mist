"""Put the games of games/ beside a page or an app that offers them."""
import json
import shutil
from pathlib import Path

GAMES = Path(__file__).resolve().parent.parent / "games"


def collect(output, games=GAMES):
    """Writes listed.json, sorted by name, and a listed-NAME.png for each badge."""
    listed = []
    for file in sorted(games.glob("*/game.json")):
        game, badge = json.loads(file.read_text(encoding="utf-8")), file.with_name("badge.png")
        if badge.is_file():
            game["badge"] = f"listed-{file.parent.name}.png"
            shutil.copyfile(badge, output / game["badge"])
        listed.append(game)
    listed.sort(key=lambda game: game["name"].casefold())
    (output / "listed.json").write_text(json.dumps(listed, ensure_ascii=False, indent=1) + "\n", encoding="utf-8")
