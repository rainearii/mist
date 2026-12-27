"""Read-only structural review of one proposed M*st Workshop item. No Steam calls."""
import argparse
import hashlib
import io
import json
import os
from pathlib import Path
import re
import stat
import struct
import sys
import unicodedata
import zipfile
import zlib

MANIFEST = "workshop.json"
MAX_ARCHIVE = 48 * 1024 * 1024
MAX_MEMBER = 16 * 1024 * 1024
MAX_TOTAL = 64 * 1024 * 1024
MAX_ENTRIES = 4096
DEVICE = re.compile(r"(?:CON|PRN|AUX|NUL|COM[1-9¹²³]|LPT[1-9¹²³])", re.I)


def linked(info):
    return stat.S_ISLNK(info.st_mode) or getattr(info, "st_file_attributes", 0) & stat.FILE_ATTRIBUTE_REPARSE_POINT


def read_regular(path, limit):
    info = path.lstat()
    if linked(info) or not stat.S_ISREG(info.st_mode) or info.st_nlink != 1 or info.st_size > limit:
        raise ValueError("expected a single regular file within the size limit")
    with path.open("rb") as stream:
        if not os.path.samestat(info, os.fstat(stream.fileno())):
            raise ValueError("file changed during review")
        data = stream.read(limit + 1)
    if len(data) != info.st_size:
        raise ValueError("file size changed during review")
    return data


def unique_keys(pairs):
    result = dict(pairs)
    if len(result) != len(pairs):
        raise ValueError("duplicate metadata key")
    return result


def metadata(raw):
    item = json.loads(raw.decode("utf-8"), object_pairs_hook=unique_keys)
    fields = {"schema", "type", "entry", "title", "author", "license", "min_client_build", "dependencies"}
    if not isinstance(item, dict) or item.keys() != fields:
        raise ValueError("missing or unexpected metadata fields")
    if type(item["schema"]) is not int or item["schema"] != 1 or item["type"] != "mpackage":
        raise ValueError("expected schema 1 and type mpackage")
    if item["dependencies"] != []:
        raise ValueError("only standalone packages are supported")
    if type(item["min_client_build"]) is not int or not 1 <= item["min_client_build"] <= 2**31 - 1:
        raise ValueError("expected a positive minimum client build")
    for key in ("title", "author", "license", "entry"):
        value = item[key]
        if not isinstance(value, str) or not value.strip() or len(value) > 160 or not value.isprintable():
            raise ValueError(f"invalid {key}")
    if not re.fullmatch(r"[a-zA-Z0-9][a-zA-Z0-9_-]{0,99}\.mpackage", item["entry"]):
        raise ValueError("expected a plain .mpackage filename")
    component(item["entry"])
    return item


def component(name):
    if (not name or not name.isprintable() or name.endswith((".", " "))
            or any(c in '<>:"/\\|?*' for c in name)
            or DEVICE.fullmatch(name.partition(".")[0].rstrip())):
        raise ValueError("unsafe package path")
    return unicodedata.normalize("NFC", name).casefold()


def check_extras(extras):
    # Alternate filenames and Unix link payloads can be interpreted
    # differently across readers. Allow only common non-path records.
    pos = 0
    while pos < len(extras):
        if len(extras) - pos < 4:
            raise ValueError("truncated ZIP extra field")
        kind, length = struct.unpack_from("<HH", extras, pos)
        pos += 4 + length
        # Zip64 sizes, NTFS and extended timestamps, Unix UID/GID.
        if pos > len(extras) or kind not in (0x0001, 0x000A, 0x5455, 0x7875):
            raise ValueError("unsupported ZIP extra field")


def verify_member(archive, entry, data):
    # Opening validates local names and overlap. ZipExtFile reads stop at
    # the declared size, so check the full compressed extent independently.
    with archive.open(entry):
        flags, method, n, extra = struct.unpack_from("<HH16xHH", data, entry.header_offset + 6)
        if flags != entry.flag_bits or method != entry.compress_type:
            raise ValueError("inconsistent ZIP member header")
        start = entry.header_offset + 30 + n + extra
        check_extras(entry.extra)
        check_extras(data[start - extra:start])
        content = memoryview(data)[start:start + entry.compress_size]
        if method == zipfile.ZIP_DEFLATED:
            decoder = zlib.decompressobj(-zlib.MAX_WBITS)
            content = decoder.decompress(content, entry.file_size + 1)
            if not decoder.eof or decoder.unused_data:
                raise ValueError("invalid or oversized compressed member")
        if len(content) != entry.file_size or zlib.crc32(content) != entry.CRC:
            raise ValueError("incorrect member size or checksum")


def inspect_zip(data):
    # Bound ZipInfo allocation before zipfile builds its in-memory directory.
    if not data.startswith(b"PK\x03\x04") or data.count(b"PK\x01\x02") > MAX_ENTRIES:
        raise ValueError("invalid ZIP or too many entries")
    names, files, folders = set(), set(), set()
    total = roots = 0
    inventory = []
    with zipfile.ZipFile(io.BytesIO(data)) as archive:
        for entry in archive.infolist():
            name = entry.orig_filename
            if name != entry.filename or len(name) > 512 or name.count("/") > 64:
                raise ValueError("unsafe package path")
            if not name.isascii() and not entry.flag_bits & 0x800:
                raise ValueError("non-ASCII member names must use UTF-8")
            directory = entry.is_dir()
            kind = stat.S_IFMT(entry.external_attr >> 16)
            if kind not in (0, stat.S_IFDIR if directory else stat.S_IFREG) or entry.external_attr & 0x400:
                raise ValueError("links and special ZIP entries are unsupported")
            parts = tuple(map(component, name.removesuffix("/").split("/")))
            if parts in names or (not directory and parts in folders):
                raise ValueError("duplicate or conflicting package path")
            names.add(parts)
            for i in range(1, len(parts)):
                if parts[:i] in files:
                    raise ValueError("file used as directory")
                folders.add(parts[:i])
            if not directory:
                files.add(parts)
                if len(parts) == 1 and name.endswith(".xml"):
                    roots += 1
                if parts[-1].endswith((".zip", ".mpackage")):
                    raise ValueError("nested packages are unsupported")
            if entry.compress_type not in (zipfile.ZIP_STORED, zipfile.ZIP_DEFLATED) or entry.flag_bits & 1:
                raise ValueError("encrypted or unsupported ZIP compression")
            total += entry.file_size
            if entry.file_size > MAX_MEMBER or total > MAX_TOTAL or (directory and entry.file_size):
                raise ValueError("expanded size limit exceeded")
            verify_member(archive, entry, data)
            if not directory:
                inventory.append({"name": name, "bytes": entry.file_size})
    if roots != 1:
        raise ValueError("expected exactly one root .xml file")
    return inventory


def review(folder):
    info = folder.lstat()
    if linked(info) or not stat.S_ISDIR(info.st_mode):
        raise ValueError("expected a local directory, not a link")
    raw = read_regular(folder / MANIFEST, 16 * 1024)
    item = metadata(raw)
    expected = {MANIFEST, item["entry"]}
    for path in folder.iterdir():
        if path.name not in expected:
            raise ValueError("unlisted content in item directory")
        expected.remove(path.name)
    if expected:
        raise ValueError("missing item file")
    data = read_regular(folder / item["entry"], MAX_ARCHIVE)
    return {"metadata": item, "manifest_sha256": hashlib.sha256(raw).hexdigest(),
            "package_sha256": hashlib.sha256(data).hexdigest(), "files": inspect_zip(data)}


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("folder", type=Path)
    try:
        report = review(parser.parse_args().folder)
    except (OSError, ValueError, RuntimeError, zipfile.BadZipFile, zlib.error, EOFError, struct.error) as exc:
        print(f"Preflight failed: {ascii(str(exc))}", file=sys.stderr)
        return 1
    print(json.dumps(report, indent=2))
    print("Structure checked only. Review all code and rights before use.", file=sys.stderr)
    return 0


if __name__ == "__main__":
    sys.exit(main())
