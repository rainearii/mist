#!/usr/bin/env python3
"""Build the Android app from compiled clients, without Gradle.

    python3 mobile/android/build.py OUT.apk --version 1 --client arm64-v8a=PATH/mist-client

Needs the Android SDK (ANDROID_HOME) with build-tools and a platform, and JDK 17
(JAVA_HOME). README.md here says how to compile the client. Without --keystore the
app is signed with a test key kept next to OUT.apk. Do not publish such an app:
players could not update from it to one signed with the real key.
"""
import argparse
import json
import os
import re
import shutil
import subprocess
import sys
import tempfile
import zipfile
from pathlib import Path

HERE = Path(__file__).resolve().parent
ROOT = HERE.parent.parent
sys.path.insert(0, str(ROOT / "tools"))
import listings  # noqa: E402
from notices import parts  # noqa: E402

MIN_SDK, TARGET_SDK = 26, 36
# An app that updates itself needs these. The stores want an app without them.
UPDATE_PERMISSIONS = ["ACCESS_NETWORK_STATE", "REQUEST_INSTALL_PACKAGES", "UPDATE_PACKAGES_WITHOUT_USER_ACTION"]
MACHINES = {"arm64-v8a": 183, "x86_64": 62}
PLATFORMS = {"arm64-v8a": "android-aarch64", "x86_64": "android-x86_64"}


def check_client(abi, path):
    """An Android program for this processor, aligned for 16 KiB memory pages."""
    data = path.read_bytes()
    if abi not in MACHINES:
        raise SystemExit(f"unknown processor type {abi}")
    if data[:6] != b"\x7fELF\x02\x01" or int.from_bytes(data[18:20], "little") != MACHINES[abi]:
        raise SystemExit(f"{path} is not a program for {abi}")
    if b"/system/bin/linker64\0" not in data[:4096]:
        raise SystemExit(f"{path} is not a program for Android")
    table = int.from_bytes(data[32:40], "little")
    size, count = (int.from_bytes(data[at : at + 2], "little") for at in (54, 56))
    for at in range(table, table + size * count, size):
        kind, align = data[at : at + 4], int.from_bytes(data[at + 48 : at + 56], "little")
        if kind == b"\x01\0\0\0" and align < 16384:
            raise SystemExit(f"{path} does not run on devices with 16 KiB memory pages")


def licences(abis):
    """What the app shows under Licences: titles and texts."""
    return json.dumps(parts([PLATFORMS[abi] for abi in abis]), ensure_ascii=False)


def newest(folder):
    versions = [p for p in folder.iterdir() if p.is_dir()]
    if not versions:
        raise SystemExit(f"nothing installed in {folder}")
    return max(versions, key=lambda p: [int(n) for n in p.name.split("-")[-1].split(".") if n.isdigit()])


def manifest(updates):
    text = (HERE / "AndroidManifest.xml").read_text(encoding="utf-8")
    mark = "  <!-- updates -->\n"
    if text.count(mark) != 1:
        raise SystemExit("AndroidManifest.xml has lost its place for the permissions of updates")
    receiver = re.compile(r"    <!-- with updates -->\n(.*?)    <!-- end -->\n", re.S)
    if len(receiver.findall(text)) != 1:
        raise SystemExit("AndroidManifest.xml has lost the receiver of updates")
    text = receiver.sub(r"\1" if updates else "", text)
    names = UPDATE_PERMISSIONS if updates else []
    return text.replace(mark, "".join(f'  <uses-permission android:name="android.permission.{name}" />\n' for name in names))


def build(out, version, clients, keystore=None, password=None, updates=None):
    sdk, jdk = (Path(os.environ[name]) for name in ("ANDROID_HOME", "JAVA_HOME"))
    tools, platform = newest(sdk / "build-tools"), sdk / f"platforms/android-{TARGET_SDK}/android.jar"
    env = {**os.environ, "PATH": f"{jdk / 'bin'}{os.pathsep}{os.environ['PATH']}"}

    def run(*command, **options):
        subprocess.run([str(part) for part in command], check=True, env=env, **options)

    for abi, client in clients.items():
        check_client(abi, client)
    with tempfile.TemporaryDirectory() as temporary:
        work = Path(temporary)
        resources = work / "res"
        shutil.copytree(HERE / "res", resources)
        (resources / "drawable-nodpi").mkdir()
        shutil.copy(ROOT / "brand/icon.png", resources / "drawable-nodpi/logo.png")
        assets = work / "assets"
        assets.mkdir()
        (assets / "licences.json").write_text(licences(clients), encoding="utf-8")
        listings.collect(assets)
        if updates:
            (assets / "updates.json").write_text(json.dumps(updates), encoding="utf-8")
        (work / "AndroidManifest.xml").write_text(manifest(updates), encoding="utf-8")
        run(tools / "aapt2", "compile", "--dir", resources, "-o", work / "res.zip")
        run(
            tools / "aapt2", "link", "-o", work / "app.apk", "-I", platform, "--java", work / "gen",
            "--manifest", work / "AndroidManifest.xml", "-A", assets,
            "--min-sdk-version", MIN_SDK, "--target-sdk-version", TARGET_SDK,
            "--version-code", version, "--version-name", version, work / "res.zip",
        )  # fmt: skip
        sources = sorted([*(HERE / "java").rglob("*.java"), *(work / "gen").rglob("*.java")])
        run("javac", "-Xlint:all,-options", "-Werror", "--release", 17, "-cp", platform, "-d", work / "classes", *sources)
        classes = sorted((work / "classes").rglob("*.class"))
        run(tools / "d8", "--release", "--min-api", MIN_SDK, "--lib", platform, "--output", work, *classes)
        with zipfile.ZipFile(work / "app.apk", "a", zipfile.ZIP_DEFLATED) as apk:
            apk.write(work / "classes.dex", "classes.dex")
            for abi, client in clients.items():
                apk.write(client, f"lib/{abi}/libmist.so")
        run(tools / "zipalign", "-P", 16, 4, work / "app.apk", work / "aligned.apk")
        if keystore is None:
            keystore, password = out.parent / "test-only.keystore", "test-only"
            if not keystore.exists():
                run(
                    "keytool", "-genkeypair", "-keystore", keystore, "-storepass", password, "-alias", "test",
                    "-keyalg", "RSA", "-keysize", 3072, "-validity", 10000, "-dname", "CN=Test only",
                    stderr=subprocess.DEVNULL,
                )  # fmt: skip
        run(
            tools / "apksigner", "sign", "--ks", keystore, "--ks-pass", "stdin",
            "--out", work / "signed.apk", work / "aligned.apk",
            input=password.encode() + b"\n",
        )  # fmt: skip
        run(tools / "apksigner", "verify", "--min-sdk-version", MIN_SDK, work / "signed.apk")
        shutil.copy(work / "signed.apk", out)


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("out", type=Path)
    parser.add_argument("--version", type=int, required=True)
    parser.add_argument("--client", action="append", required=True, metavar="ABI=FILE")
    parser.add_argument("--keystore", type=Path, help="the release key; its password is read from standard input")
    parser.add_argument(
        "--updates", type=Path, metavar="FILE", help="let the app update itself from the feed in FILE, such as tools/updates.json"
    )
    options = parser.parse_args()
    updates = json.loads(options.updates.read_bytes()) if options.updates else None
    updates = updates and {name: updates[name] for name in ("feed", "public_key")}
    clients = {abi: Path(path) for abi, _, path in (item.partition("=") for item in options.client)}
    password = sys.stdin.readline().rstrip("\n") if options.keystore else None
    build(options.out.resolve(), options.version, clients, options.keystore, password, updates)


if __name__ == "__main__":
    main()
