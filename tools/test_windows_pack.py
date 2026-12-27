"""Test the cross-packaging path with synthetic PE headers and disposable keys."""
import hashlib
import json
import posixpath
import re
from pathlib import Path
import struct
import subprocess
import sys
import tempfile
import unittest
import zipfile

import portable


def pe(machine=0x8664, dll=False):
    header = bytearray(160)
    header[:2] = b"MZ"
    struct.pack_into("<I", header, 60, 128)
    struct.pack_into("<4sH", header, 128, b"PE\0\0", machine)
    struct.pack_into("<HH", header, 150, 0x2002 if dll else 2, 0x20b)
    return header


class WindowsPack(unittest.TestCase):
    def setUp(self):
        directory = tempfile.TemporaryDirectory()
        self.addCleanup(directory.cleanup)
        self.base = Path(directory.name)
        self.bin = self.base / "bin"
        self.bin.mkdir()
        for program in ["mist", "mist-client", "mist-desktop"]:
            (self.bin / (program + ".exe")).write_bytes(pe())
        (self.bin / "mist-client.exe").write_bytes(
            pe() + b"\0Mist source commit " + b"ab" * 20 + b"-modifiedNext text")
        self.desktop = self.bin / "mist-desktop.exe"
        self.desktop.write_bytes(pe() + b"WebView2Loader.dll\0")
        self.loader = self.bin / "WebView2Loader.dll"
        self.loader.write_bytes(pe(dll=True))

    def pack(self, command, *args, ok=True):
        output = self.base / command
        result = subprocess.run([sys.executable, Path(__file__).with_name("portable.py"), command,
                                 "--bin", self.bin, "--target", "windows-x86_64",
                                 "--sequence", "19", "--output", output, *args], capture_output=True)
        self.assertEqual(result.returncode == 0, ok, result.stderr)
        self.assertEqual(output.exists(), ok)
        return output

    def test_windows_archive_is_complete(self):
        folder = self.pack("archive")
        archive = folder / "mist-windows-x86_64-19.zip"
        digest = hashlib.sha256(archive.read_bytes()).hexdigest()
        self.assertEqual((folder / (archive.name + ".sha256")).read_text().split()[0], digest)
        with zipfile.ZipFile(archive) as bundle:
            self.assertIn("Portable-19/mist.exe", bundle.namelist())
            self.assertNotIn("Portable-19/mud-portable.exe", bundle.namelist())
            for name in ("mist-client.exe", "mist-desktop.exe"):
                self.assertIn("Portable-19/versions/19/" + name, bundle.namelist())
            self.assertIn(b"docs/automation-editor.md", bundle.read("Portable-19/START-HERE.txt"))
            pages = {name: bundle.read(name).decode() for name in bundle.namelist()
                     if name.endswith((".md", "START-HERE.txt"))}
            for guide in ("automation-editor", "backup", "buttons", "highlights", "keys", "mushclient-world",
                          "rex", "scripts", "toolbar", "variables"):
                self.assertIn(f"Portable-19/docs/{guide}.md", pages)
            links = 0
            for name, text in pages.items():
                for link in re.findall(r"\]\(([^)\s]+)\)", re.sub(r"```.*?```", "", text, flags=re.S)):
                    if re.match(r"[a-z]+:", link):
                        continue
                    links += 1
                    path, _, heading = link.partition("#")
                    page = posixpath.normpath(posixpath.join(posixpath.dirname(name), path)) if path else name
                    self.assertIn(page, bundle.namelist(), f"{name}: {link}")
                    if heading:
                        slugs = [re.sub(r"[^\w\- ]", "", h.lower()).replace(" ", "-")
                                 for h in re.findall(r"^#+ (.*)", pages[page], re.M)]
                        self.assertIn(heading, slugs, f"{name}: {link}")
            self.assertGreater(links, 20)
            self.assertIn("[debug console](START-HERE.txt)", pages["Portable-19/MCP.md"])
            self.assertIn("(`docs/browser.md` in the source code)", pages["Portable-19/docs/automation-editor.md"])
            source = bundle.read("Portable-19/SOURCE.txt").decode()
            self.assertIn("build 19, source commit " + "ab" * 20 + "-modified.", source)
            plain = self.base / "plain"
            plain.write_bytes(b"Mist source commit unknown")
            self.assertIn("build 19, source commit unknown.", portable.source_note(19, plain))
            for file in ["Start-MCP.ps1", "MCP-Bridge.ps1", "MCP.md", "COPYING", "SOURCE.txt"]:
                self.assertIn("Portable-19/" + file, bundle.namelist())
            self.assertIn(b"mist.exe", bundle.read("Portable-19/Start-MCP.ps1"))
            self.assertIn(b"mist-client.exe", bundle.read("Portable-19/MCP-Bridge.ps1"))
            self.assertEqual(bundle.read("Portable-19/versions/19/WebView2Loader.dll"), self.loader.read_bytes())
            self.assertIn(b"Microsoft WebView2Loader.dll", bundle.read("Portable-19/THIRD-PARTY-NOTICES.txt"))

    def test_reject_wrong_architecture_and_missing_or_invalid_loader(self):
        self.loader.unlink()
        self.pack("archive", ok=False)
        self.loader.write_bytes(pe())
        self.pack("archive", ok=False)
        self.loader.write_bytes(pe(dll=True))
        self.desktop.write_bytes(pe(machine=0x14c))
        self.pack("archive", ok=False)

    def test_builder_home_paths_block_windows_distribution(self):
        for name, path, encoding in [
            ("mist.exe", "/home/Jane/.cargo/registry/src/example/lib.rs", "ascii"),
            ("mist-client.exe", "/Users/Pilot/Projects/client/main.rs", "utf-8"),
            ("mist-desktop.exe", "/home/dev/mud-client/desktop", "ascii"),
            ("mist-desktop.exe", r"D:\Users\Test User\work\mist-desktop.pdb", "utf-16-le"),
            ("WebView2Loader.dll", "c:/users/Zoë/.rustup/toolchains/foo", "utf-16-le"),
        ]:
            with self.subTest(name=name):
                binary = self.bin / name
                original = binary.read_bytes()
                binary.write_bytes(original + b"x" + path.encode(encoding))
                self.pack("archive", ok=False)
                binary.write_bytes(original)

    def test_documentation_and_remapped_paths_are_allowed(self):
        self.desktop.write_bytes(pe() + b'/home/user/Desktop/file.txt\0/src/mist/main.rs\0'
                                  b'https://example.org/users/example/src/app.rs\0')
        self.pack("pack")

    def test_signing_refuses_exposed_build_paths(self):
        key = self.base / "key"
        subprocess.run(["openssl", "genpkey", "-algorithm", "ED25519", "-out", key], check=True)
        self.desktop.write_bytes(pe() + b"/home/Builder/work/src/client.rs")
        result = subprocess.run([sys.executable, Path(__file__).with_name("portable.py"), "publish",
                                 "--bin", self.bin, "--target", "windows-x86_64", "--sequence", "19",
                                 "--signing-key", key, "--output", self.base / "feed"], capture_output=True)
        self.assertNotEqual(result.returncode, 0)
        self.assertIn(b"--remap-path-prefix", result.stderr)
        self.assertNotIn(b"Builder", result.stderr)
        self.assertEqual(list((self.base / "feed").iterdir()), [])

    def test_github_feed_address(self):
        key, public = self.base / "key", self.base / "public"
        subprocess.run(["openssl", "genpkey", "-algorithm", "ED25519", "-out", key], check=True)
        subprocess.run(["openssl", "pkey", "-in", key, "-pubout", "-out", public], check=True)
        for bad in ("https://github.com/owner/mist/", "https://github.com/owner/mist/releases/download/",
                    "https://github.com:8443/owner/mist/releases/"):
            self.pack("pack", "--feed", bad, "--public-key", public, ok=False)
        feed = "https://github.com/owner/mist/releases/"
        config = json.loads((self.pack("pack", "--feed", feed, "--public-key", public) / "updates.json").read_bytes())
        self.assertEqual(config["feed"], feed)
        self.assertFalse(config["automatic"])
        self.assertEqual(set(config), {"public_key", "automatic", "feed"})

    def test_github_release_files(self):
        key = self.base / "key"
        subprocess.run(["openssl", "genpkey", "-algorithm", "ED25519", "-out", key], check=True)
        public = subprocess.check_output(["openssl", "pkey", "-in", key, "-pubout", "-outform", "DER"])[-32:].hex()
        windows = self.pack("publish", "--signing-key", key)
        for name in ("mist-client", "mist-desktop"):
            (self.bin / name).write_bytes(b"linux " + name.encode())

        def linux(sequence):
            feed = self.base / f"linux-{sequence}"
            subprocess.run([sys.executable, Path(__file__).with_name("portable.py"), "publish", "--bin", self.bin,
                            "--sequence", str(sequence), "--output", feed, "--signing-key", key],
                           check=True, capture_output=True)
            return feed

        def stage(name, *feeds, public=public, extra=()):
            result = subprocess.run(
                [sys.executable, Path(__file__).with_name("github_release.py"), "--output", self.base / name,
                 "--public-key", public, *(a for feed in feeds for a in ("--feed", feed)), *extra],
                capture_output=True, text=True)
            self.assertEqual(result.returncode == 0, (self.base / name).exists(), result.stderr)
            return result

        feed = linux(19)
        platform = json.loads((feed / "latest.json").read_bytes())["platform"]
        notes = self.base / "notes.zip"
        notes.write_bytes(b"download")
        result = stage("good", windows, feed, extra=[notes])
        self.assertIn("build-19", result.stdout)
        expected = {
            "notes.zip": notes,
            "windows-x86_64.json": windows / "latest.json", "windows-x86_64.sig": windows / "latest.sig",
            "windows-x86_64-WebView2Loader.dll": self.loader,
            "windows-x86_64-mist-client.exe": self.bin / "mist-client.exe",
            "windows-x86_64-mist-desktop.exe": self.desktop,
            f"{platform}.json": feed / "latest.json", f"{platform}.sig": feed / "latest.sig",
            f"{platform}-mist-client": self.bin / "mist-client",
            f"{platform}-mist-desktop": self.bin / "mist-desktop",
        }
        out = self.base / "good"
        self.assertEqual({p.name for p in out.iterdir()}, set(expected))
        for name, source in expected.items():
            self.assertEqual((out / name).read_bytes(), source.read_bytes(), name)

        self.assertNotEqual(stage("mixed", windows, linux(20)).returncode, 0)
        self.assertNotEqual(stage("twice", windows, windows).returncode, 0)
        self.assertNotEqual(stage("wrong-key", windows, public="00" * 32).returncode, 0)
        clash = self.base / "windows-x86_64.json"
        clash.write_bytes(b"{}")
        self.assertNotEqual(stage("clash", windows, extra=[clash]).returncode, 0)
        (feed / "19/mist-client").write_bytes(b"changed")
        self.assertNotEqual(stage("changed", windows, feed).returncode, 0)

    def test_signed_feed_tracks_loader(self):
        key = self.base / "key"
        subprocess.run(["openssl", "genpkey", "-algorithm", "ED25519", "-out", key], check=True)
        feed = self.pack("publish", "--signing-key", key)
        manifest = json.loads((feed / "latest.json").read_bytes())
        self.assertEqual(manifest["platform"], "windows-x86_64")
        self.assertEqual(manifest["loader"]["sha256"], hashlib.sha256(self.loader.read_bytes()).hexdigest())
        for name in ("mist-client.exe", "mist-desktop.exe"):
            self.assertEqual((feed / "19" / name).read_bytes(), (self.bin / name).read_bytes())
        self.assertEqual((feed / "19/WebView2Loader.dll").read_bytes(), self.loader.read_bytes())


if __name__ == "__main__":
    unittest.main()
