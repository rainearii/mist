"""Package a native portable installation or publish a signed local update feed."""

import argparse
import hashlib
import json
import mmap
import os
from pathlib import Path
import platform
import re
import shutil
import struct
import subprocess
import sys
import tarfile
import zipfile
import tempfile
from urllib.parse import urlsplit

from notices import SOURCE_URL, notices

ROOT = Path(__file__).resolve().parents[1]
MAX_PROGRAM = 512 * 1024 * 1024
MAX_META = 16384
PROGRAMS = {"client": "mist-client", "desktop": "mist-desktop"}


def program_names(target, sequence):
    """What a signed list names, and the file of each."""
    if target == "android":
        return {"app": f"mist-android-{sequence}.apk"}
    return {field: executable(name, target) for field, name in PROGRAMS.items()}


def check_android(path):
    # Android itself checks the signature of the app. This only catches a wrong file.
    if not zipfile.is_zipfile(path) or "AndroidManifest.xml" not in zipfile.ZipFile(path).namelist():
        raise ValueError(f"expected an Android app at {path}")
    # The app is compressed, so the check of the file itself sees nothing of its programs.
    with zipfile.ZipFile(path) as app, tempfile.TemporaryDirectory() as tmp:
        for name in app.namelist():
            if name.endswith(".so"):
                program = Path(tmp) / Path(name).name
                program.write_bytes(app.read(name))
                check_builder_paths(program)


def native_platform():
    # Rust std::env::consts::{OS, ARCH}, used by mist.
    system = {"darwin": "macos", "win32": "windows"}.get(sys.platform, sys.platform)
    machine = platform.machine().lower()
    arch = {
        "amd64": "x86_64", "arm64": "aarch64", "i386": "x86",
        "i686": "x86", "armv7l": "arm", "ppc64le": "powerpc64",
    }.get(machine, machine)
    return f"{system}-{arch}"


def executable(name, target=None):
    return name + (".exe" if (target or native_platform()).startswith("windows") else "")


def openssl(*args):
    return subprocess.run(["openssl", *args], check=True, stdout=subprocess.PIPE).stdout


def public_key(path, *, private=False):
    # OpenSSL 3.5 reads a private key as a public one, so -pubin no longer catches a mixed-up file.
    if not private and b"PRIVATE KEY" in Path(path).read_bytes():
        raise ValueError("expected a public key, not a private one")
    # OpenSSL SubjectPublicKeyInfo: Ed25519 OID, absent parameters, 32 raw bytes.
    der = openssl("pkey", *([] if private else ["-pubin"]), "-in", path, "-pubout", "-outform", "DER")
    prefix = bytes.fromhex("302a300506032b6570032100")
    if len(der) != len(prefix) + 32 or not der.startswith(prefix):
        raise ValueError("expected an Ed25519 key")
    return der


def update_config(args):
    if args.feed is None and args.public_key is None and not args.automatic:
        return None
    if not args.feed or not args.public_key:
        raise ValueError("updates require both --feed and --public-key")
    if not Path(args.feed).is_absolute():
        url = urlsplit(args.feed)
        if (url.scheme != "https" or not url.hostname or not url.path.endswith("/")
                or url.username is not None or any(c in args.feed for c in "?#\\")
                or any(c.isspace() for c in args.feed) or url.port == 0):
            raise ValueError("use an absolute feed directory or an HTTPS base URL ending in /")
        if url.hostname == "github.com" and (
                url.port or not re.fullmatch(r"/[\w.-]+/[\w.-]+/releases/", url.path, re.A)):
            raise ValueError("a GitHub feed must be https://github.com/OWNER/REPO/releases/")
    return {"feed": args.feed, "public_key": public_key(args.public_key)[-32:].hex(), "automatic": args.automatic}


def write_json(path, value):
    data = (json.dumps(value, indent=2) + "\n").encode()
    if len(data) > MAX_META:
        raise ValueError(f"{path.name} is too large")
    path.write_bytes(data)


# Rust panic locations and native debug records can survive stripping. Scan
# both byte strings and unaligned Windows wide strings. Require build evidence:
# the embedded Lua manual also contains ordinary examples like /home/user/Desktop.
HOME_PREFIX = re.compile(rb"""
    [/\\](?:home|users|root)[/\\]
  | [/\\]\0(?:h\0o\0m\0e|u\0s\0e\0r\0s|r\0o\0o\0t)\0[/\\]\0
""", re.IGNORECASE | re.VERBOSE)
BUILD_TRACE = re.compile(
    r"/(?:\.cargo|\.rustup|target|src|build|crates|registry)/"
    r"|/(?:mud-client|mist)/desktop"  # Tauri embeds its manifest directory.
    r"|\.(?:rs|c|h|cpp|hpp|cc|pdb|obj|rlib|rc|cmake|toml)\b", re.IGNORECASE)


def check_builder_paths(path):
    with path.open("rb") as src, mmap.mmap(src.fileno(), 0, access=mmap.ACCESS_READ) as data:
        for match in HOME_PREFIX.finditer(data):
            encoding = "utf-16-le" if match[0][1] == 0 else "utf-8"
            # A web address can contain /users/NAME/src/ too.
            start = max(match.start() - 512, match.start() % 2 if encoding == "utf-16-le" else 0)
            before = data[start:match.start()].decode(encoding, errors="replace")
            if re.search(r'https?://[^\s\x00"<>]*$', before, re.I):
                continue
            text = data[match.start():match.start() + 4096].decode(encoding, errors="replace")
            candidate = re.split(r'[\x00-\x1f"<>|?*]', text, maxsplit=1)[0].replace("\\", "/")
            if re.match(r"/(?:root/|(?:home|users)/[\w. -]+/)", candidate, re.I) and BUILD_TRACE.search(candidate):
                raise ValueError(f"{path.name} contains a builder home path. Rebuild with --remap-path-prefix.")


def check_windows_x64(path, *, dll=False):
    # Cross-packaging must never label a host executable as a Windows build.
    with path.open("rb") as src:
        header = src.read(64)
        if len(header) == 64 and header[:2] == b"MZ":
            offset = struct.unpack_from("<I", header, 60)[0]
            src.seek(offset)
            pe = src.read(26)
            if (len(pe) == 26 and pe[:6] == b"PE\0\0\x64\x86" and pe[24:] == b"\x0b\x02"
                    and struct.unpack_from("<H", pe, 22)[0] & 0x2002 == (0x2002 if dll else 2)):
                return
    raise ValueError(f"expected a Windows x64 executable at {path}")


def copy_program(source, dest, filename, target):
    src = source / filename
    if not src.is_file() or not 1 <= src.stat().st_size <= MAX_PROGRAM:
        raise ValueError(f"expected a nonempty program up to 512 MiB at {src}")
    out = dest / filename
    shutil.copyfile(src, out)
    if (target or native_platform()) == "windows-x86_64":
        check_windows_x64(out)
        check_builder_paths(out)
    elif target == "android":
        check_android(out)
    out.chmod(0o755)
    return out


def include_loader(args, directory):
    desktop = directory / "mist-desktop.exe"
    if (args.target or native_platform()) != "windows-x86_64" or not desktop.exists():
        if args.webview_loader:
            raise ValueError("WebView2 loader requires a Windows x64 build")
        return None
    if not args.webview_loader and b"webview2loader.dll\0" not in desktop.read_bytes().lower():
        return None
    source = args.webview_loader or args.bin / "WebView2Loader.dll"
    check_windows_x64(source, dll=True)
    destination = directory / "WebView2Loader.dll"
    shutil.copyfile(source, destination)
    check_builder_paths(destination)
    return destination


# A link, or code to leave alone.
LINK = re.compile(r"```.*?```|`[^`\n]*`|\[([^\]]*)\]\(([^)\s]+)\)", re.S)


def copy_docs(root, docs):
    """Copy {repository path: package path}. Links to pages that are not packed become plain text."""
    for source, packed in docs.items():
        def link(match):
            text, address = match.groups()
            if not address or address.startswith("#") or re.match(r"[a-z]+:", address):
                return match[0]
            path, _, heading = address.partition("#")
            page = os.path.normpath(os.path.join(os.path.dirname(source), path)).replace(os.sep, "/")
            if page not in docs:
                return f"{text} (`{page}` in the source code)"
            there = os.path.relpath(docs[page], os.path.dirname(packed) or ".").replace(os.sep, "/")
            # Headings are not places in a text file.
            return f"[{text}]({there}{'#' + heading if heading and there.endswith('.md') else ''})"

        out = root / packed
        out.parent.mkdir(exist_ok=True)
        out.write_text(LINK.sub(link, (ROOT / source).read_text(encoding="utf-8")), encoding="utf-8", newline="\n")


def source_note(sequence, client):
    """Name the build and its commit, which is unknown unless SOURCE_COMMIT was set for cargo."""
    commit = re.search(rb"Mist source commit ([0-9a-f]{40}(?:-modified)?)", client.read_bytes())
    made = f"build {sequence}, source commit {commit[1].decode() if commit else 'unknown'}"
    return (f"Source code of Mist: {SOURCE_URL}\n"
            f"This folder was made with {made}.\n"
            "A build from the releases page has its source under the tag of that release.\n"
            "Its commit is one of the development repository and is not on GitHub.\n"
            "After an update, `mist --portable-status` prints the build in use and\n"
            "`mist --terminal --version` its source commit.\n")


def pack(args):
    config = update_config(args)
    target = args.output
    if target.is_symlink() or (target.exists() and (not target.is_dir() or any(target.iterdir()))):
        raise ValueError("pack needs a new or empty directory to protect existing profiles")
    target.parent.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory(dir=target.parent) as tmp:
        root = Path(tmp) / "portable"
        release = root / "versions" / str(args.sequence)
        release.mkdir(parents=True)
        (root / "data").mkdir()
        copy_program(args.bin, root, executable("mist", args.target), args.target)
        for name in PROGRAMS.values():
            copy_program(args.bin, release, executable(name, args.target), args.target)
        include_loader(args, release)
        docs = {"docs/portable.md": "PORTABLE.md"}
        if (args.target or native_platform()) == "windows-x86_64":
            for script in ("Start-MCP.ps1", "MCP-Bridge.ps1"):
                text = (ROOT / "tools" / script).read_text(encoding="ascii")
                (root / script).write_bytes(text.replace("\n", "\r\n").encode("ascii"))
            docs |= {"docs/mcp.md": "MCP.md", "docs/windows.md": "START-HERE.txt",
                     "docs/windows-terminal.md": "windows-terminal.md"}
            for guide in ("automation-editor", "backup", "buttons", "highlights", "keys", "mushclient-world",
                          "rex", "scripts", "toolbar", "variables"):
                docs[f"docs/{guide}.md"] = f"docs/{guide}.md"
            tests = root / "tools"
            tests.mkdir()
            shutil.copyfile(ROOT / "tools/check_windows_terminal.py", tests / "check_windows_terminal.py")
        shutil.copyfile(ROOT / "COPYING", root / "COPYING")
        (root / "THIRD-PARTY-NOTICES.txt").write_text(
            notices([args.target or native_platform()]), encoding="utf-8", newline="\n")
        client = executable("mist-client", args.target)
        (root / "SOURCE.txt").write_text(source_note(args.sequence, release / client), encoding="utf-8")
        write_json(root / "active.json", {
            "current": args.sequence, "previous": None, "highest": args.sequence,
        })
        copy_docs(root, docs)
        if config:
            write_json(root / "updates.json", config)
        if os.name == "posix":
            # Shared mounts can ignore the process umask when creating files.
            # Set the permissions explicitly before exposing the installation.
            for folder in (root, root / "data", release.parent, release):
                folder.chmod(0o700)
            for name in ("COPYING", "THIRD-PARTY-NOTICES.txt", "SOURCE.txt", "PORTABLE.md", "active.json", "updates.json"):
                path = root / name
                if path.exists():
                    path.chmod(0o600)
        if os.name == "nt" and target.exists():
            target.rmdir()  # Windows rename needs a nonexistent destination.
        root.rename(target)


def archive(args):
    """Distribute a fresh pack. Never walk a directory used by a player."""
    target = args.output
    if target.exists() or target.is_symlink():
        raise ValueError("archive needs a new output directory")
    target.parent.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory(dir=target.parent) as tmp:
        folder = Path(tmp) / f"Portable-{args.sequence}"
        pack(argparse.Namespace(**{**vars(args), "output": folder}))
        ready = Path(tmp) / "dist"
        ready.mkdir()
        name = f"mist-{args.target or native_platform()}-{args.sequence}.{args.format}"
        output = ready / name
        if args.format == "zip":
            with zipfile.ZipFile(output, "x", compression=zipfile.ZIP_DEFLATED) as bundle:
                for path in [folder, *sorted(folder.rglob("*"))]:
                    bundle.write(path, path.relative_to(tmp).as_posix())
        else:
            def anonymous(member):
                member.uid = member.gid = 0
                member.uname = member.gname = ""
                return member

            with tarfile.open(output, "x:gz") as bundle:
                bundle.add(folder, arcname=folder.name, filter=anonymous)
        checksum = hashlib.sha256()
        with output.open("rb") as src:
            for data in iter(lambda: src.read(1024 * 1024), b""):
                checksum.update(data)
        (ready / (name + ".sha256")).write_bytes(f"{checksum.hexdigest()}  {name}\n".encode())
        ready.rename(target)


def verified(feed, key):
    """Check a staged feed against the raw public key. Return its manifest and its files with their SHA-256."""
    manifest, sig = feed / "latest.json", feed / "latest.sig"
    if manifest.stat().st_size > MAX_META or sig.stat().st_size != 64:
        raise ValueError("invalid metadata size")
    with tempfile.TemporaryDirectory() as directory:
        public = Path(directory) / "public.der"
        public.write_bytes(bytes.fromhex("302a300506032b6570032100" + key))
        openssl("pkeyutl", "-verify", "-rawin", "-pubin", "-keyform", "DER",
                "-inkey", public, "-in", manifest, "-sigfile", sig)
    meta = json.loads(manifest.read_bytes())
    n, windows = meta["sequence"], meta["platform"] == "windows-x86_64"
    if type(n) is not int or not 0 < n < 2**63:
        raise ValueError("invalid release number")
    names = program_names(meta["platform"], n)
    if "loader" in meta:
        names["loader"] = "WebView2Loader.dll"
    for path in [manifest, sig, *(feed / str(n) / name for name in names.values())]:
        if path.is_symlink() or not path.is_file():
            raise ValueError("regular files required")
    files = {}
    for path in (manifest, sig):
        files[path] = hashlib.sha256(path.read_bytes()).hexdigest()
    for field, name in names.items():
        path = feed / str(n) / name
        if windows:
            check_windows_x64(path, dll=field == "loader")
        elif field == "app":
            check_android(path)
        check_builder_paths(path)
        with path.open("rb") as src:
            files[path] = hashlib.file_digest(src, "sha256").hexdigest()
        if meta[field] != {"bytes": path.stat().st_size, "sha256": files[path]}:
            raise ValueError(f"{name} does not match signed manifest")
    return meta, files


def publish(args):
    target = args.output
    if (target / "active.json").exists() or (target / "data").exists():
        raise ValueError("keep the public feed separate from installed profiles")
    if target.is_symlink() or target.resolve() in args.signing_key.resolve().parents:
        raise ValueError("use a dedicated feed directory with the signing key stored elsewhere")
    target.mkdir(parents=True, exist_ok=True)
    release = target / str(args.sequence)
    latest = target / "latest.json"
    signature = target / "latest.sig"
    if release.exists() or release.is_symlink():
        raise ValueError(f"release {args.sequence} already exists")
    if latest.is_symlink() or signature.is_symlink() or latest.exists() != signature.exists():
        raise ValueError("incomplete or linked feed metadata")
    platform_name = args.target or native_platform()
    manifest = {"sequence": args.sequence, "platform": platform_name}
    if latest.exists():
        if (not latest.is_file() or not signature.is_file()
                or latest.stat().st_size > MAX_META or signature.stat().st_size != 64):
            raise ValueError("invalid feed metadata")
        previous = json.loads(latest.read_bytes())
        if (not isinstance(previous, dict) or previous.get("platform") != manifest["platform"]
                or not isinstance(previous.get("sequence"), int) or previous["sequence"] >= args.sequence):
            raise ValueError("publish a higher sequence for the same platform")
    verification_key = public_key(args.signing_key, private=True)
    with tempfile.TemporaryDirectory(dir=target) as tmp:
        stage = Path(tmp)
        if latest.exists():
            # Publishing under the wrong key would strand installed clients.
            public = stage / "public.der"
            public.write_bytes(verification_key)
            openssl("pkeyutl", "-verify", "-rawin", "-pubin", "-keyform", "DER",
                    "-inkey", public, "-in", latest, "-sigfile", signature)
        programs = stage / "programs"
        programs.mkdir()
        for field, name in program_names(platform_name, args.sequence).items():
            path = copy_program(args.bin, programs, name, args.target)
            digest = hashlib.sha256()
            with path.open("rb") as binary:
                for chunk in iter(lambda: binary.read(1024 * 1024), b""):
                    digest.update(chunk)
            manifest[field] = {"bytes": path.stat().st_size, "sha256": digest.hexdigest()}
        if loader := include_loader(args, programs):
            manifest["loader"] = {"bytes": loader.stat().st_size, "sha256": hashlib.sha256(loader.read_bytes()).hexdigest()}
        meta = stage / latest.name
        write_json(meta, manifest)
        signed = openssl("pkeyutl", "-sign", "-rawin", "-inkey", args.signing_key, "-in", meta)
        if len(signed) != 64:
            raise ValueError("expected a raw Ed25519 signature")
        (stage / signature.name).write_bytes(signed)
        # Readers reject mismatched metadata during the two final renames.
        programs.rename(release)
        (stage / signature.name).replace(signature)
        meta.replace(latest)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    shared = argparse.ArgumentParser(add_help=False)
    shared.add_argument("--webview-loader", type=Path, help="x64 WebView2Loader.dll for a dynamically linked desktop")
    shared.add_argument("--bin", required=True, type=Path, help="directory of built native programs")
    shared.add_argument("--output", required=True, type=Path, help="destination directory")
    shared.add_argument("--sequence", required=True, type=int, help="positive release number")
    commands = parser.add_subparsers(required=True)
    options = argparse.ArgumentParser(add_help=False, parents=[shared])
    options.add_argument("--target", choices=["windows-x86_64"], help="cross-package verified x64 Windows executables")
    options.add_argument("--feed", help="absolute directory or HTTPS base URL ending in /")
    options.add_argument("--public-key", type=Path, help="Ed25519 public PEM for verifying updates")
    options.add_argument("--automatic", action="store_true", help="update on desktop startup")
    bundle = commands.add_parser("pack", parents=[options], help="create a new portable directory")
    bundle.set_defaults(action=pack)
    dist = commands.add_parser("archive", parents=[options], help="package a clean install and checksum")
    dist.add_argument("--format", choices=["zip", "tar.gz"], default=None)
    dist.set_defaults(action=archive)
    feed = commands.add_parser("publish", parents=[shared], help="stage a signed release for this platform")
    feed.add_argument("--target", choices=["windows-x86_64", "android"], help="verified x64 Windows executables, or mist-android-SEQUENCE.apk")
    feed.add_argument("--signing-key", required=True, type=Path, help="Ed25519 private PEM outside the feed")
    feed.set_defaults(action=publish)
    args = parser.parse_args()
    if args.action == archive and not args.format:
        args.format = "zip" if args.target or os.name == "nt" else "tar.gz"
    if not 1 <= args.sequence < 2**64:
        parser.error("--sequence must be a positive 64-bit unsigned integer")
    try:
        args.action(args)
    except (OSError, ValueError, subprocess.CalledProcessError) as error:
        parser.error(str(error))
    print(f"Release {args.sequence} written to {args.output}")


if __name__ == "__main__":
    main()
