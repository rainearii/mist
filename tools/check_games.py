"""Check the game listings in games/. games/README.md describes the files.

    python3 tools/check_games.py

Reads files only. It does not connect to the games.
"""
import json
from pathlib import Path
import re
import struct
import sys
from urllib.parse import urlsplit

GAMES = Path(__file__).resolve().parents[1] / "games"
TEXT = {"name": 40, "host": 253, "website": 200, "about": 200, "language": 60}
FIELDS = {*TEXT, "port", "tls"}
OPTIONAL = {"mssp"}
BADGE_SIZE = (240, 60)
BADGE_BYTES = 50_000
# Names that stay inside a network.
INSIDE = "localhost|local|internal|lan"
LABEL = r"[a-z0-9]([a-z0-9-]{0,61}[a-z0-9])?"
# The last part has a letter and is no 0x7f, so an IP address does not match.
DOMAIN = re.compile(rf"({LABEL}\.)+(?=[a-z0-9-]*[a-z])(?!0x)(?!({INSIDE})$){LABEL}")
# M*st saves a game under its name, as a folder.
NOT_A_FOLDER = re.compile(r'.*[/\\:<>"|?*].*|--.*|.*\.|(con|prn|aux|nul|conin\$|conout\$|com[0-9¹²³]|lpt[0-9¹²³])( *\..*)?', re.I)


def once(pairs):
    """Refuse a field that is written twice; JSON would keep only the last."""
    if len(dict(pairs)) != len(pairs):
        raise ValueError("a field is there twice")
    return dict(pairs)


def game_problems(data):
    try:
        game = json.loads(data.decode("utf-8"), object_pairs_hook=once)
    except (ValueError, RecursionError) as error:
        return None, [f"game.json cannot be read: {error}"]
    if not isinstance(game, dict):
        return None, ["game.json must be one object in { }"]
    found = [f"{field} is missing" for field in sorted(FIELDS - game.keys())]
    found += [f"{field!r} is not a known field" for field in sorted(game.keys() - FIELDS - OPTIONAL)]
    for field, limit in TEXT.items():
        value = game.get(field)
        if field not in game:
            continue
        if not isinstance(value, str) or not value.strip():
            found.append(f"{field} must be text")
        elif len(value) > limit:
            found.append(f"{field} is longer than {limit} characters")
        elif value != value.strip() or not value.isprintable():
            found.append(f"{field} has line breaks, hidden characters or spaces around it")
        elif field == "name" and NOT_A_FOLDER.fullmatch(value):
            found.append('name must work as a folder name: without / \\ : < > " | ? *, a dot at the end or -- at the start')
        elif field == "host" and not DOMAIN.fullmatch(value):
            found.append("host must be a domain name in lower case, without a port")
        elif field == "website" and not website(value):
            found.append("website must be a full http:// or https:// address")
    port = game.get("port")
    if "port" in game and (type(port) is not int or not 1 <= port <= 65535):
        found.append("port must be a number from 1 to 65535, without quotes")
    if "tls" in game and type(game["tls"]) is not bool:
        found.append("tls must be true or false, without quotes")
    if "mssp" in game and not address(game["mssp"]):
        found.append("mssp must be a domain name in lower case and a port, such as game.example:4000")
    return game, found


def address(value):
    host, _, port = value.rpartition(":") if isinstance(value, str) else ("", "", "")
    return len(host) <= 253 and bool(DOMAIN.fullmatch(host) and re.fullmatch("[1-9][0-9]{0,4}", port)) and int(port) <= 65535


def website(value):
    try:
        url = urlsplit(value)
        return (url.scheme in ("http", "https") and " " not in value and "@" not in url.netloc
                and bool(DOMAIN.fullmatch(url.hostname or "")) and url.port != 0)
    except ValueError:
        return False


def badge_problems(data):
    found = []
    if len(data) > BADGE_BYTES:
        found.append(f"badge.png is larger than {BADGE_BYTES // 1000} KB")
    if data[:8] != b"\x89PNG\r\n\x1a\n" or data[12:16] != b"IHDR" or len(data) < 33:
        return found + ["badge.png is not a PNG file"]
    size = struct.unpack(">II", data[16:24])
    if size != BADGE_SIZE:
        found.append("badge.png is {}x{} pixels, not {}x{}".format(*size, *BADGE_SIZE))
    at, kinds = 8, []
    while at + 12 <= len(data):
        length, kind = struct.unpack(">I4s", data[at:at + 8])
        kinds.append(kind)
        at += length + 12
    if at != len(data) or kinds[-1] != b"IEND" or b"IDAT" not in kinds:
        found.append("badge.png is damaged or has extra data")
    if b"acTL" in kinds:
        found.append("badge.png is animated")
    return found


def problems(root):
    found, taken = [], {}
    for folder in sorted(root.iterdir()):
        if folder.name == "README.md":
            continue
        here = []
        if folder.is_symlink() or not folder.is_dir():
            found.append(f"games/{folder.name}: only game folders belong here")
            continue
        if not re.fullmatch(r"[a-z0-9]+(-[a-z0-9]+)*", folder.name):
            here.append("the folder name may only have lower-case letters, digits and single hyphens")
        files = {}
        for path in sorted(folder.iterdir()):
            if path.name not in ("game.json", "badge.png") or path.is_symlink() or not path.is_file():
                here.append(f"{path.name} does not belong here")
            else:
                files[path.name] = path.read_bytes()
        if "game.json" in files:
            game, wrong = game_problems(files["game.json"])
            here += wrong
            if game and not wrong:
                for key in (("name", game["name"].casefold()), ("address", game["host"], game["port"])):
                    if key in taken:
                        here.append(f"same {key[0]} as games/{taken[key]}")
                    taken.setdefault(key, folder.name)
        else:
            here.append("game.json is missing")
        if "badge.png" in files:
            here += badge_problems(files["badge.png"])
        found += [f"games/{folder.name}: {text}" for text in here]
    return found


if __name__ == "__main__":
    found = problems(GAMES)
    print("\n".join(found) if found else "No problems found in games/.")
    sys.exit(bool(found))
