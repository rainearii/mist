"""Fetch pinned inputs for the offline compatibility VM without executing them."""
import argparse
import hashlib
import io
import json
from pathlib import Path
import urllib.request
import zipfile

from catalogue import MANIFEST

LIMIT = 256 * 1024 * 1024


def download(url):
    if not url.startswith("https://"):
        raise ValueError("expected HTTPS URL")
    request = urllib.request.Request(url, headers={"User-Agent": "mist-catalogue-tests/1.0"})
    with urllib.request.urlopen(request, timeout=120) as response:
        data = response.read(LIMIT + 1)
    if len(data) > LIMIT:
        raise ValueError("oversized download")
    return data


def prepare(manifest, destination, fetch=download):
    revision = manifest["revision"]
    prefix = f"mudlet-package-repository-{revision}/packages/"
    destination.mkdir(exist_ok=True, parents=True)
    archive = None
    for item in manifest["items"]:
        name = item["file"]
        if not name or name in (".", "..") or Path(name).name != name or "\\" in name:
            raise ValueError(f"invalid filename {name!r}")
        path = destination / name
        if path.exists():
            if path.is_symlink() or not path.is_file() or path.stat().st_size > LIMIT:
                raise ValueError(f"invalid local file {name}")
            data = path.read_bytes()
        elif "url" in item:
            data = fetch(item["url"])
        else:
            if archive is None:
                url = "https://codeload.github.com/Mudlet/mudlet-package-repository/zip/" + revision
                archive = zipfile.ZipFile(io.BytesIO(fetch(url)))
            with archive.open(prefix + name) as source:
                data = source.read(LIMIT + 1)
        if len(data) > LIMIT or hashlib.sha256(data).hexdigest() != item["sha256"]:
            raise ValueError(f"unexpected digest for {name}")
        if not path.exists():
            with path.open("xb") as target:
                target.write(data)
    print("Verified", len(manifest["items"]), "archives")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("destination", type=Path)
    prepare(json.loads(MANIFEST.read_text()), parser.parse_args().destination)
