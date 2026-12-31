"""Write THIRD-PARTY-NOTICES.txt for the shipped programs.

Covers the normal and build dependencies of mist-client, mist and
mist-desktop (on Android and the web only mist-client), Rust's standard library,
the C runtime that a compiler adds, and the bundled content that is not a crate.
A crate without a licence text stops the run. For a crate that ships none, put the text from its
own repository in tools/licences/<name>-<version>.txt, with "Source: <URL>"
as the first line.
"""

import argparse
import html
import json
import os
from pathlib import Path
import re
import subprocess
import sys
import zipfile

ROOT = Path(__file__).resolve().parents[1]
SOURCE_URL = "https://github.com/rainearii/mist"
STORED = ROOT / "tools/licences"
SHIPPED = [("Cargo.toml", {"mud-client", "mud-portable"}), ("desktop/Cargo.toml", {"mud-desktop"})]
CLIENT_ONLY = [("Cargo.toml", {"mud-client"})]  # Android and the web.
LICENCE = re.compile(r"(?i)^(?!\.).*(licen[sc]e|copying|copyright|notice)")
SHORTEST = 500  # Shorter files only name a licence; 0BSD and ISC are longer.
# Bundled copies that this build does not compile or embed.
UNUSED = {"libdbus-sys": ("vendor/",), "luajit-src": ("luajit2/",), "spellbook": ("vendor/", "tests/")}
# What the compiler links in: title, file in tools/licences. Update them with the compiler.
RUNTIMES = {
    "windows": [("MinGW-w64 runtime", "mingw-w64-13.0.0"), ("winpthreads, part of MinGW-w64", "winpthreads-13.0.0")],
    "web": [("Emscripten", "emscripten-7.0.5"), ("musl, part of Emscripten", "emscripten-musl-7.0.5"),
            ("LLVM's compiler-rt, libc++, libc++abi and libunwind, part of Emscripten", "emscripten-llvm-7.0.5")],
}
# Licences that the standard library's own notices only name.
RUST_LICENCES = ["Apache-2.0", "MIT", "BSD-2-Clause", "LLVM-exception", "Unicode-3.0"]
RUST_UNUSED = {"fortanix-sgx-abi"}  # MPL-2.0, only in programs for Intel SGX.
COMMENT = r"/\*.*?\*/"
# C code whose notice is only in its source: crate, title, file, notice.
C_CODE = [
    ("lua-src", "Lua 5.1.5", "lua-5.1.5/lua.h", r"/\*{9,}\n\* Copyright.*?\*/"),
    ("libsqlite3-sys", "SQLite (public domain)", "sqlite3/sqlite3.h", r"/\*.*?give\."),
    ("pcre2-sys", "PCRE2", "upstream/src/pcre2_compile.c", r"/\* PCRE is.*?\*/"),
    ("pcre2-sys", "sljit, part of PCRE2", "upstream/deps/sljit/sljit_src/sljitLir.h", COMMENT),
]
LUA = "crates/mud-lua/vendor/mudlet-lua/lua/"
LUA_CODE = [
    ("inspect.lua", LUA + "3rdparty/Inspect.lua", r"MIT LICENSE.*?(?=\]\])"),
    ("utf8_filenames.lua", LUA + "utf8_filenames.lua", r"MIT License\n.*?(?=\]\])"),
    ("inspect.lua, sorting in TableUtils.lua (text as for inspect.lua)", LUA + "TableUtils.lua",
     r"-- MIT License\n-- Copyright[^\n]*"),
]


def cargo_targets(platform):
    """Rust targets of a portable.py platform name such as linux-x86_64."""
    system, arch = platform.split("-")
    ends = {"linux": ["unknown-linux-gnu"], "windows": ["pc-windows-gnu", "pc-windows-msvc"], "macos": ["apple-darwin"],
            "android": ["linux-android"], "web": ["unknown-emscripten"]}
    if system not in ends:
        raise ValueError(f"no Rust target known for {platform}")
    return [f"{arch}-{end}" for end in ends[system]]


def crates(platforms):
    """The shipped programs' dependencies, without those used only by tests."""
    found = {}
    for target in (t for platform in platforms for t in cargo_targets(platform)):
        for manifest, programs in CLIENT_ONLY if target.endswith(("-android", "-emscripten")) else SHIPPED:
            run = subprocess.run(
                [os.environ.get("CARGO", "cargo"), "metadata", "--offline", "--locked", "--format-version", "1",
                 "--filter-platform", target, "--manifest-path", ROOT / manifest],
                capture_output=True, text=True, encoding="utf-8")
            if run.returncode:
                raise ValueError(f"cargo metadata failed for {manifest}, {target}: {run.stderr.strip()}")
            data = json.loads(run.stdout)
            packages = {p["id"]: p for p in data["packages"]}
            nodes = {n["id"]: n for n in data["resolve"]["nodes"]}
            queue = [i for i in data["workspace_members"] if packages[i]["name"] in programs]
            if len(queue) != len(programs):
                raise ValueError(f"{manifest} does not contain all of {sorted(programs)}")
            seen = set()
            while queue:
                current = queue.pop()
                if current not in seen:
                    seen.add(current)
                    queue += [d["pkg"] for d in nodes[current]["deps"] if any(k["kind"] != "dev" for k in d["dep_kinds"])]
            found.update((i, packages[i]) for i in seen if packages[i]["source"])
    return sorted(found.values(), key=lambda p: (p["name"], p["version"]))


def read(path):
    return path.read_text(encoding="utf-8-sig", errors="replace").replace("\r\n", "\n").strip("\n")


def stored(name):
    source, text = read(STORED / f"{name}.txt").split("\n", 1)
    if not source.startswith("Source: https://"):
        raise ValueError(f"tools/licences/{name}.txt needs its source URL in the first line")
    return text.strip("\n")


def licence_texts(package):
    name, folder = package["name"], Path(package["manifest_path"]).parent
    texts = []
    for path in sorted(folder.rglob("*")):
        inside = path.relative_to(folder).as_posix()
        if (LICENCE.match(path.name) and path.suffix != ".rs" and path.is_file()
                and not inside.startswith(UNUSED.get(name, ()))):
            texts.append(read(path))
    own = f"{name}-{package['version']}"
    if (STORED / f"{own}.txt").is_file():
        texts.append(stored(own))
    if not any(len(text) >= SHORTEST for text in texts):
        raise ValueError(f"no licence text for crate {name} {package['version']} ({package['license']}): "
                         f"add tools/licences/{own}.txt from {package['repository'] or 'its repository'}")
    return texts


def excerpt(path, pattern):
    match = re.search(pattern, read(path), re.S)
    if not match:
        raise ValueError(f"no licence notice found in {path}")
    return match.group()


def standard_library(folder=None):
    """(title, text) of Rust's standard library, from the notices that come with the compiler."""
    if folder is None:
        run = subprocess.run([os.environ.get("RUSTC", "rustc"), "--print", "sysroot"], cwd=ROOT,
                             capture_output=True, text=True, encoding="utf-8")
        if run.returncode:
            raise ValueError(f"rustc --print sysroot failed: {run.stderr.strip()}")
        folder = Path(run.stdout.strip()) / "share/doc/rust"
    path = folder / "COPYRIGHT-library.html"
    if not path.is_file():
        raise ValueError(f"no notices for Rust's standard library: {path} is missing, "
                         "install Rust with rustup or add its documentation")

    def plain(markup):
        lines = html.unescape(re.sub(r"<[^>]+>", "", markup)).split("\n")
        return re.sub(r"\n{3,}", "\n\n", "\n".join(line.rstrip() for line in lines)).strip("\n")

    # After the headings and the table of contents.
    text = read(path).partition('<h2 id="short-version">')[2].partition("</h2>")[2]
    own, _, others = text.partition('<h2 id="out-of-tree-dependencies">')
    entries, users = others.split("<h3>")[1:], {}
    if not entries:
        raise ValueError(f"cannot read {path}, update tools/notices.py")
    lines = ["It contains these crates:", ""]
    for entry in entries:
        name = re.match(r"\W*([\w.+-]+)</h3>", entry)
        licence = re.search(r"<b>License:</b> ([^<]+)</p>", entry)
        if not name or not licence:
            raise ValueError(f"cannot read a crate in {path}, update tools/notices.py")
        name, licence = name.group(1), plain(licence.group(1))
        if re.sub(r"-\d.*", "", name) in RUST_UNUSED:
            continue
        if (line := f"  {name}: {licence}") not in lines:
            lines.append(line)
        texts = [plain(text) for text in re.findall(r"<pre>(.*?)</pre>", entry, re.S)]
        if not texts and not set(re.findall(r"[\w.-]+", licence)) & set(RUST_LICENCES):
            raise ValueError(f"no licence text for {name} ({licence}) in Rust's standard library")
        for text in texts:
            names = users.setdefault(text, [])
            if name not in names:
                names.append(name)
    yield "Rust standard library", re.sub(r"\n[ \t]+", "\n", plain(own)) + "\n\n" + "\n".join(lines)
    for name in RUST_LICENCES:
        users.setdefault(read(folder / f"licenses/{name}.txt"), []).append(name)
    for text, names in users.items():
        yield "Rust standard library: " + ", ".join(names), text


def bundled(packages):
    """(title, text) of everything shipped that is not a crate."""
    folders = {p["name"]: Path(p["manifest_path"]).parent for p in packages}
    for crate, title, path, pattern in C_CODE:
        if crate not in folders:
            raise ValueError(f"{title}: crate {crate} is no longer used, update tools/notices.py")
        yield title, excerpt(folders[crate] / path, pattern)
    if "webview2-com-sys" in folders:
        loader = (folders["webview2-com-sys"] / "x64/WebView2Loader.dll").read_bytes()
        version = re.search(rb"P\0r\0o\0d\0u\0c\0t\0V\0e\0r\0s\0i\0o\0n\0\0\0(?:\0\0)*((?:[\d.]\0)+)", loader)
        name = "WebView2Loader-" + (version.group(1).decode("utf-16-le") if version else "unknown")
        if not (STORED / f"{name}.txt").is_file():
            raise ValueError(f"no licence text for WebView2Loader.dll: add tools/licences/{name}.txt")
        yield f"Microsoft {name.replace('-', '.dll ')}", stored(name)
    yield "three.js (3D map)", read(ROOT / "ui/vendor/three/LICENSE")
    with zipfile.ZipFile(ROOT / "crates/mud-client/fonts/Hack.zip") as font:
        yield "Hack font", font.read("LICENSE.md").decode("utf-8").replace("\r\n", "\n").strip("\n")
    yield ("Mudlet and its Lua library",
           "Mist is ported from Mudlet and includes Mudlet's Lua library, both at commit e78d575 of\n"
           "https://github.com/Mudlet/Mudlet, licensed GPL-2.0-or-later. Mist uses them under version 3\n"
           "of the GNU General Public License, which is in the file COPYING.")
    for title, path, pattern in LUA_CODE:
        yield title + " (in Mudlet's Lua library)", excerpt(ROOT / path, pattern)


# Not shipped: the desktop program and the Android app load it when the player opens "Find games". The credit is MUIndex's own wording.
MUINDEX = """\
The games marked MUIndex under "Find games" come from
MUIndex (https://github.com/SharpMUSH/MUIndex), https://mu-index.com,
licensed under Creative Commons Attribution 4.0 International (CC BY 4.0),
https://creativecommons.org/licenses/by/4.0/
Mist shows a selection of the games and of the details about each.
MUIndex does not endorse Mist."""


# The author's own terms for the icon (24-DEC-2026). README.md and brand/README.md say the same.
ARTWORK = """\
The M*st icon is not covered by the GNU General Public License.
You may copy and share it unchanged as part of Mist, or to refer to it.
A changed version of Mist must use its own icon."""


def notices(platforms):
    packages = crates(platforms)
    users = {}
    lines = ["THIRD-PARTY NOTICES FOR MIST", "", "Platforms: " + ", ".join(platforms), "",
             ARTWORK, "", *([] if all(p.startswith("web-") for p in platforms) else [MUINDEX, ""]),
             "Rust crates (build tools included). Their licence texts are at the end.", ""]
    for p in packages:
        lines.append(f"  {p['name']} {p['version']}: {p['license']}")
        for text in licence_texts(p):
            users.setdefault(text, []).append(f"{p['name']} {p['version']}")
    lines += ["", "Source code of the crates under the Mozilla Public License 2.0, used unchanged:", ""]
    for p in packages:
        if "MPL-2.0" in (p["license"] or ""):
            if p["source"] != "registry+https://github.com/rust-lang/crates.io-index":
                raise ValueError(f"no source address known for MPL-2.0 crate {p['name']} from {p['source']}")
            lines.append(f"  https://static.crates.io/crates/{p['name']}/{p['name']}-{p['version']}.crate")
    runtimes = [part for system, parts in RUNTIMES.items()
                if any(platform.startswith(system + "-") for platform in platforms) for part in parts]
    sections = [*bundled(packages), *((title, stored(name)) for title, name in runtimes), *standard_library(), *((", ".join(names), text) for text, names in users.items())]
    for title, text in sections:
        lines += ["", "=" * 78, title, "=" * 78, "", text]
    return "\n".join(lines) + "\n"


def parts(platforms):
    """The notices as titles and texts, with Mist's own licence first."""
    first, *rest = re.split(r"\n={78}\n(.+)\n={78}\n", notices(platforms))
    mist = ("Mist is free software under version 3 of the GNU General Public License, which follows. "
            f"The other notices come after it.\n\nSource code of this version: {SOURCE_URL}\n\n{read(ROOT / 'COPYING')}")
    return [("Mist: GNU General Public License", mist), ("What Mist contains", first),
            *((title, text.strip("\n")) for title, text in zip(rest[::2], rest[1::2]))]


def page(platforms, head):
    """The notices as a web page."""
    (_, mist), (_, contents), *others = parts(platforms)
    # One block of all the text freezes TalkBack, so each part opens on its own.
    body = f"<h1>Licences</h1><pre>{html.escape(mist)}\n\n{html.escape(contents)}</pre>" + "".join(
        f"<details><summary>{html.escape(title)}</summary><pre>{html.escape(text)}</pre></details>"
        for title, text in others)
    return ('<!DOCTYPE html><html lang="en"><meta charset="utf-8"><title>Licences</title>'
            f'<meta name="viewport" content="width=device-width">{head}{body}</html>\n')


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("output", type=Path, nargs="?", default=Path("THIRD-PARTY-NOTICES.txt"))
    parser.add_argument("--platform", action="append", help="default: linux-x86_64 and windows-x86_64")
    args = parser.parse_args()
    try:
        text = notices(args.platform or ["linux-x86_64", "windows-x86_64"])
    except (OSError, ValueError) as error:
        sys.exit(f"notices.py: {error}")
    args.output.write_text(text, encoding="utf-8", newline="\n")


if __name__ == "__main__":
    main()
