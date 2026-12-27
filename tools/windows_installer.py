"""Make the Windows installer from a finished release ZIP. This never uploads anything.

    python3 tools/windows_installer.py mist-windows-x86_64-N.zip OUTPUT

It needs NSIS 3 (makensis). OUTPUT is a new directory for the installer and its
checksum. The files come from the ZIP, so both downloads hold the same programs.
"""
import argparse
import hashlib
import json
import os
from pathlib import Path
import re
import shutil
import subprocess
import tempfile
import zipfile

ROOT = Path(__file__).resolve().parents[1]
CHOSEN = {"active.json", "updates.json"}  # installer.nsi decides about these
SAFE = re.compile(r"[A-Za-z0-9._/-]+")


def version():
    return re.search(r'^version = "(\d+\.\d+\.\d+)"$', (ROOT / "Cargo.toml").read_text(), re.M)[1]


def file_lists(pack):
    """NSIS macros that install and remove the files outside versions/ and data/."""
    names = [p.relative_to(pack).as_posix() for p in sorted(pack.rglob("*")) if p.is_file()]
    names = [n for n in names if n.split("/")[0] not in ("versions", "data") and n not in CHOSEN]
    for name in names:
        if not SAFE.fullmatch(name):
            raise ValueError(f"unexpected file name {name!r}")
    install, remove, folders = [], [], set()
    for name in names:
        folder, _, _ = name.rpartition("/")
        there = "$INSTDIR" + ("\\" + folder.replace("/", "\\") if folder else "")
        install += [f'SetOutPath "{there}"', f'File "{pack}/{name}"']
        remove.append(f'Delete "$INSTDIR\\{name}"'.replace("/", "\\"))
        while folder:
            folders.add(folder)
            folder = folder.rpartition("/")[0]
    remove += [f'RMDir "$INSTDIR\\{f}"'.replace("/", "\\") for f in sorted(folders, reverse=True)]
    return "\n".join(["!macro INSTALL_FILES", *install, "!macroend", "!macro REMOVE_FILES", *remove, "!macroend", ""])


def build(archive, output, makensis="makensis"):
    if output.exists() or output.is_symlink():
        raise ValueError("the output needs a new directory")
    output.parent.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory(dir=output.parent) as tmp:
        tmp = Path(tmp)
        with zipfile.ZipFile(archive) as bundle:
            bundle.extractall(tmp / "zip")
        [pack] = (tmp / "zip").iterdir()
        number = json.loads((pack / "active.json").read_bytes())["current"]
        if type(number) is not int or not 0 < number < 65536:
            raise ValueError("invalid release number")
        if not (pack / "updates.json").is_file():
            raise ValueError("the ZIP has no updates.json: pack it with --feed")
        if any((pack / "data").iterdir()):
            raise ValueError("the ZIP is not a clean install")
        lists = tmp / "files.nsh"
        lists.write_text(file_lists(pack), encoding="utf-8")
        stage = tmp / "out"
        stage.mkdir()
        name = f"mist-windows-x86_64-{number}-setup.exe"
        size = sum(p.stat().st_size for p in pack.rglob("*") if p.is_file()) // 1024
        defines = {"PACK": pack, "BUILD": number, "VERSION": version(), "OUTPUT": stage / name,
                   "ICON": ROOT / "brand/icon.ico", "KILOBYTES": size}
        subprocess.run([makensis, "-V2", "-WX", "-NOCD", *(f"-D{k}={v}" for k, v in defines.items()),
                        lists, ROOT / "tools/installer.nsi"], check=True)
        with (stage / name).open("rb") as src:
            digest = hashlib.file_digest(src, "sha256").hexdigest()
        (stage / (name + ".sha256")).write_bytes(f"{digest}  {name}\n".encode())
        stage.rename(output)
    return output / name


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("archive", type=Path, help="ZIP from portable.py archive")
    parser.add_argument("output", type=Path, help="new directory")
    parser.add_argument("--makensis", default=os.environ.get("MAKENSIS") or shutil.which("makensis") or "makensis")
    args = parser.parse_args()
    try:
        print(build(args.archive.resolve(), args.output.resolve(), args.makensis))
    except (OSError, ValueError, KeyError, zipfile.BadZipFile, subprocess.CalledProcessError) as error:
        parser.error(str(error))


if __name__ == "__main__":
    main()
