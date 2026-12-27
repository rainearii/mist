"""Prepare separate startup files for the four catalogue exceptions without running Lua."""
import argparse
import hashlib
import json
from pathlib import Path

from catalogue import MANIFEST, PROBE_MAP
from catalogue_repairs import RECIPES, repair_bytes


def prepare(source, destination):
    # Validate every input before creating the output directory.
    files = {name: repair_bytes(name, (source / name).read_bytes()) for name in RECIPES}
    name = "simple-arithmetic-function.mpackage"
    pinned = next(i for i in json.loads(MANIFEST.read_text())["items"] if i["file"] == name)
    if hashlib.sha256((source / name).read_bytes()).hexdigest() != pinned["sha256"]:
        raise ValueError("expected the original pinned " + name)
    # No Lua to repair. Keep the independent example under its own name.
    files["arithmetic.xml"] = (MANIFEST.parent.parent / "examples/arithmetic.xml").read_bytes()
    files["harbour.xml"] = PROBE_MAP.encode()
    destination.mkdir(parents=True, exist_ok=False)
    for filename, data in files.items():
        with (destination / filename).open("xb") as output:
            output.write(data)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("archives", type=Path)
    parser.add_argument("destination", type=Path)
    args = parser.parse_args()
    try:
        prepare(args.archives, args.destination)
    except (ValueError, OSError) as error:
        parser.error(str(error))
