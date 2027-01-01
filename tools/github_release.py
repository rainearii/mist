"""Collect the checked files of one release for GitHub. This never uploads anything.

The updater reads https://github.com/OWNER/REPO/releases/ and expects the tag
build-N, one PLATFORM.json with its PLATFORM.sig for each platform, and the
programs as PLATFORM-NAME, except mist-android-N.apk. Every feed comes from "portable.py publish".
"""
import argparse
import json
from pathlib import Path
import shutil
import subprocess
import tempfile

from portable import verified

CONFIG = json.loads(Path(__file__).with_name("updates.json").read_bytes())


def collect(feeds, extra, output, key):
    if output.exists() or output.is_symlink():
        raise ValueError("the output needs a new directory")
    files, numbers = {}, set()

    def add(name, path):
        if name in files:
            raise ValueError(f"two files are named {name}")
        files[name] = path

    for feed in feeds:
        meta, checked = verified(feed, key)
        numbers.add(meta["sequence"])
        for path in checked:
            # Players also download the app by hand, so it has one name for both.
            if path.suffix == ".apk":
                add(path.name, path)
                continue
            add(meta["platform"] + (path.suffix if path.stem == "latest" else f"-{path.name}"), path)
    if len(numbers) != 1:
        raise ValueError("all platforms need the same release number")
    for path in extra:
        if path.is_symlink() or not path.is_file():
            raise ValueError(f"expected a regular file at {path}")
        add(path.name, path)
    output.parent.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory(dir=output.parent) as tmp:
        stage = Path(tmp) / "files"
        stage.mkdir()
        for name, path in files.items():
            shutil.copyfile(path, stage / name)
        stage.rename(output)
    return numbers.pop(), sorted(files)


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("--feed", action="append", required=True, type=Path, help="signed feed of one platform")
    parser.add_argument("--output", required=True, type=Path, help="new directory for the files")
    parser.add_argument("--public-key", default=CONFIG["public_key"], help="hex Ed25519 key that players have")
    parser.add_argument("extra", nargs="*", type=Path, help="archives and checksums that players download by hand")
    args = parser.parse_args()
    try:
        number, names = collect(args.feed, args.extra, args.output, args.public_key)
    except (OSError, ValueError, subprocess.CalledProcessError) as error:
        parser.error(str(error))
    print(f"Attach these {len(names)} files to a release with the tag build-{number}:")
    print("\n".join(names))


if __name__ == "__main__":
    main()
