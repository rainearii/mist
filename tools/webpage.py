#!/usr/bin/env python3
"""Collect the browser version into one folder that any web server can serve."""
import argparse
import gzip
import re
import shutil
from pathlib import Path

import listings
import notices

ROOT = Path(__file__).resolve().parent.parent


def assemble(client: Path, output: Path) -> None:
    """`client` holds mist-client.js and its wasm file."""
    output.mkdir(parents=True, exist_ok=False)
    # The desktop console's own list decides what the page needs.
    source = (ROOT / "crates/mud-client/src/bridge.rs").read_text()
    routes = re.findall(r'"(/[\w.-]*)",\s*"[^"]+",\s*(?:include_str!\("([^"]+)"\)|match)', source)
    if len(routes) < 20:
        raise SystemExit("cannot read the console's file list")
    # page.js sends these to the client. Any it does not name would go to the web server.
    answered = {path for path in re.findall(r'\.route\(\s*"(/[^"]*)"', source)
                if path != "/theme.js" and not path.startswith(("/launch/", "/test-"))}
    named = re.search(r"const local = new Set\((\[.*?\])\)", (ROOT / "web/page.js").read_text(), re.S)
    if not named or answered != set(re.findall(r'"([^"]+)"', named[1])):
        raise SystemExit("web/page.js must name the same addresses as the routes in bridge.rs")
    for path, file in routes:
        if path != "/":
            shutil.copyfile(ROOT / "crates/mud-client/src" / file, output / path[1:])
    dist = ROOT / "ui/dist"
    (output / "theme.js").write_text("const launchTheme = 'auto', themeIsShared = false;" + (dist / "theme.js").read_text())
    page, boot = (dist / "index.html").read_text(), '<script src="/boot.js"></script>'
    if page.count(boot) != 1:
        raise SystemExit("cannot find where the page starts")
    # page.js does what boot.js does for the desktop console.
    page = page.replace(boot, '<script src="/page.js"></script>')
    licence = "version 3 or later.</p>"
    if page.count(licence) != 1:
        raise SystemExit("cannot find where the page names its licence")
    page = page.replace(licence, licence + '<p><a href="/licences.html" target="_blank">Licences and source code</a></p>')
    # Relative, so the folder also works below another site's address.
    (output / "index.html").write_text(re.sub(r'\b(src|href)="/', r'\1="', page))
    (output / "boot.js").unlink()
    for name in ("desktop.html", "desktop.js", "page.js", "passkey.js", "play.css", "play.html", "play.js", "worker.js"):
        shutil.copyfile(ROOT / "web" / name, output / name)
    # Whoever hosts the page names its games, here or with MIST_ONLY_GAME.
    (output / "games.json").write_text("[]\n")
    # Only for hosts who ask for them with MIST_LISTED_GAMES.
    listings.collect(output)
    (output / "licences.html").write_text(notices.page(
        ["web-wasm32"], '<link rel="stylesheet" href="play.css"><body id="licences">'), encoding="utf-8")
    shutil.copyfile(client / "mist-client.js", output / "mist-client.js")
    shutil.copyfile(client / "mist_client.wasm", output / "mist_client.wasm")
    # For servers that send a ready file.gz instead of compressing each time.
    for file in [*output.iterdir()]:
        if file.stat().st_size > 1024:
            Path(f"{file}.gz").write_bytes(gzip.compress(file.read_bytes(), mtime=0))


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("client", type=Path)
    parser.add_argument("output", type=Path)
    arguments = parser.parse_args()
    assemble(arguments.client, arguments.output)
