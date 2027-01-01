"""Run after building mist. All signing keys are temporary."""

import hashlib
import json
import os
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile
import unittest
import zipfile

ROOT = Path(__file__).resolve().parents[1]
TARGET = Path(os.environ.get("CARGO_TARGET_DIR", ROOT / "target"))
SUFFIX = ".exe" if os.name == "nt" else ""
LAUNCHER = "mist" + SUFFIX
PROGRAMS = ["mist-client" + SUFFIX, "mist-desktop" + SUFFIX]


class PortableTest(unittest.TestCase):
    def setUp(self):
        temp = tempfile.TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        work = Path(temp.name)
        self.programs = work / "built binaries"
        self.programs.mkdir()
        self.install = work / "portable copy"
        self.feed = work / "local feed"
        self.key = work / "private.pem"
        self.public = work / "public.pem"
        self.signing = ["--signing-key", self.key]
        self.updates = ["--feed", self.feed, "--public-key", self.public]
        shutil.copyfile(os.environ.get("MUD_PORTABLE", TARGET / "debug" / LAUNCHER), self.programs / LAUNCHER)
        self.mock_programs(1)
        subprocess.run(["openssl", "genpkey", "-algorithm", "ED25519", "-out", self.key], check=True)
        subprocess.run(["openssl", "pkey", "-in", self.key, "-pubout", "-out", self.public], check=True)

    def mock_programs(self, n):
        for name in PROGRAMS:
            (self.programs / name).write_bytes(f"#!/bin/sh\necho {name}-{n}\n".encode())

    def helper(self, command, sequence, *options, success=True):
        output = self.install if command == "pack" else self.feed
        run = subprocess.run([
            sys.executable, ROOT / "tools/portable.py", command, "--bin", self.programs,
            "--output", output, "--sequence", str(sequence), *options,
        ], capture_output=True, text=True, timeout=20)
        self.assertEqual(run.returncode == 0, success, run.stderr)
        self.assertNotIn("Traceback", run.stderr)

    def launch(self, *args):
        run = subprocess.run([self.install / LAUNCHER, *args], capture_output=True, text=True, timeout=20)
        self.assertEqual(run.returncode, 0, run.stderr)
        return run.stdout

    @unittest.skipUnless(os.name == "posix", "POSIX mode bits")
    def test_pack_uses_private_permissions_even_with_permissive_umask(self):
        previous = os.umask(0)
        try:
            self.helper("pack", 1, *self.updates)
        finally:
            os.umask(previous)
        for path in (self.install, self.install / "data", self.install / "versions",
                     self.install / "versions/1", self.install / "updates.json", self.install / "active.json"):
            self.assertEqual(path.stat().st_mode & 0o077, 0, path)

    def test_post_install_configuration(self):
        self.helper("pack", 1)
        key = subprocess.check_output(["openssl", "pkey", "-pubin", "-in", self.public, "-outform", "DER"])[-32:].hex()
        config = self.install / "updates.json"
        self.launch("--configure-updates", self.feed, key)
        initial = json.loads(config.read_bytes())
        self.assertFalse(initial["automatic"])
        self.assertNotEqual(subprocess.run([self.install / LAUNCHER, "--configure-updates", self.install, key],
                                           capture_output=True).returncode, 0)
        self.launch("--enable-auto-update")
        self.assertEqual(json.loads(config.read_bytes()), dict(initial, automatic=True))
        self.launch("--disable-auto-update")
        self.assertEqual(json.loads(config.read_bytes()), initial)
        self.mock_programs(2)
        self.helper("publish", 2, *self.signing)
        self.assertIn("Release 2 available", self.launch("--check-update"))

    @unittest.skipIf(os.name == "nt", "the test executables are shell scripts")
    def test_unavailable_or_corrupt_feed_keeps_running_current_release(self):
        self.helper("pack", 1, *self.updates, "--automatic")
        self.assertEqual(self.launch().strip(), "mist-desktop-1")
        self.mock_programs(2)
        self.helper("publish", 2, *self.signing)
        desktop = self.feed / "2" / PROGRAMS[1]
        original = desktop.read_bytes()
        desktop.write_bytes(original[:-1])
        self.assertEqual(self.launch().strip(), "mist-desktop-1")
        self.assertEqual([p.name for p in (self.install / "versions").iterdir()], ["1"])
        desktop.write_bytes(original)
        # The update is installed beside the running release and opens next time.
        self.assertEqual(self.launch().strip(), "mist-desktop-1")
        self.assertEqual(self.launch().strip(), "mist-desktop-2")
        self.launch("--rollback")
        self.assertEqual(self.launch().strip(), "mist-desktop-1")
        self.assertEqual(self.launch("--terminal").strip(), "mist-client-1")

    def test_signed_release(self):
        self.helper("pack", 1, *self.updates, "--automatic")
        self.assertTrue((self.install / "COPYING").is_file())
        settings = self.install / "data" / "example"
        settings.write_bytes(b"keep me")
        self.mock_programs(2)
        self.helper("publish", 2, *self.signing)
        self.assertEqual((self.feed / "latest.sig").stat().st_size, 64)
        self.assertIn("Release 2 available", self.launch("--check-update"))
        self.assertIn("Release 1", self.launch("--portable-status"))
        if os.name == "nt":
            self.launch("--update")
        else:
            self.assertEqual(self.launch("--terminal").strip(), "mist-client-1")
            self.assertEqual(self.launch().strip(), "mist-desktop-1")
            self.assertEqual(self.launch().strip(), "mist-desktop-2")
            self.assertEqual(self.launch("--terminal").strip(), "mist-client-2")
        state = json.loads((self.install / "active.json").read_bytes())
        self.assertEqual(state, {"current": 2, "previous": 1, "highest": 2})
        for program in PROGRAMS:
            path = self.install / "versions" / "2" / program
            self.assertEqual(path.read_bytes(), (self.programs / program).read_bytes())
        self.assertEqual(settings.read_bytes(), b"keep me")
        self.mock_programs(3)
        self.helper("publish", 3, *self.signing)
        self.launch("--update")
        self.assertIn("Release 3", self.launch("--portable-status"))

    def test_no_partial_bundle_or_profile_replacement(self):
        self.helper("pack", 0, success=False)
        self.helper("pack", 1, "--automatic", success=False)
        self.helper("pack", 1, "--feed", "http://example.org/", "--public-key", self.public, success=False)
        self.helper("pack", 1, "--feed", self.feed, "--public-key", self.key, success=False)
        self.assertFalse(self.install.exists())
        self.install.mkdir()
        self.helper("pack", 1)
        self.assertFalse((self.install / "updates.json").exists())
        self.helper("pack", 2, success=False)
        self.assertIn("Release 1", self.launch("--portable-status"))

    def test_https_feed_and_installation_are_distinct(self):
        for bad in ["relative", "https://example.org/path", "https://name@example.org/",
                    "https://example.org/?query/", "https://example.org/#fragment/"]:
            self.helper("pack", 1, "--feed", bad, "--public-key", self.public, success=False)
        feed = "https://example.org/path/"
        self.helper("pack", 1, "--feed", feed, "--public-key", self.public)
        config = json.loads((self.install / "updates.json").read_bytes())
        self.assertEqual(config["feed"], feed)
        self.assertFalse(config["automatic"])
        self.assertEqual(len(bytes.fromhex(config["public_key"])), 32)
        self.feed = self.install
        self.helper("publish", 2, *self.signing, success=False)
        self.assertFalse((self.install / "latest.json").exists())

    def test_distribution_includes_only_a_fresh_install_and_public_metadata(self):
        (self.programs / "private.pem").write_text("private")
        (self.programs / "data").mkdir()
        (self.programs / "data" / "connections.json").write_text("do not include")
        for kind in ("tar.gz", "zip"):
            self.feed = self.install.parent / ("dist-" + kind)
            self.helper("archive", 7, "--format", kind, *self.updates, "--automatic")
            bundle, = self.feed.glob("*." + kind)
            checksum = hashlib.sha256(bundle.read_bytes()).hexdigest()
            self.assertEqual(Path(str(bundle) + ".sha256").read_bytes(), f"{checksum}  {bundle.name}\n".encode())
            self.helper("archive", 8, "--format", kind, success=False)
            unpacked = self.feed / "unpacked"
            shutil.unpack_archive(bundle, unpacked, **({"filter": "data"} if kind == "tar.gz" and sys.version_info >= (3, 12) else {}))
            root = unpacked / "Portable-7"
            self.assertTrue((root / "data").is_dir())
            self.assertEqual(list((root / "data").iterdir()), [])
            self.assertTrue(json.loads((root / "updates.json").read_bytes())["automatic"])
            self.assertEqual({p.name for p in root.rglob("*") if p.is_file()},
                             {*PROGRAMS, LAUNCHER, "COPYING", "THIRD-PARTY-NOTICES.txt", "SOURCE.txt",
                              "active.json", "updates.json", "PORTABLE.md"})
            if kind == "tar.gz" and os.name == "posix":
                self.assertTrue(os.access(root / LAUNCHER, os.X_OK))

    def test_rejected_publish_preserves_previous_release(self):
        self.helper("publish", 2, *self.signing)
        expected = {p.relative_to(self.feed): p.read_bytes() for p in self.feed.rglob("*") if p.is_file()}
        self.helper("publish", 1, *self.signing, success=False)
        self.helper("publish", 2, *self.signing, success=False)
        (self.programs / PROGRAMS[1]).unlink()
        self.helper("publish", 3, *self.signing, success=False)
        self.mock_programs(3)
        subprocess.run(["openssl", "genpkey", "-algorithm", "ED25519", "-out", self.key], check=True)
        self.helper("publish", 3, *self.signing, success=False)
        actual = {p.relative_to(self.feed): p.read_bytes() for p in self.feed.rglob("*") if p.is_file()}
        self.assertEqual(actual, expected)

    def test_android_app_has_its_own_signed_list(self):
        app = self.programs / "mist-android-7.apk"
        publish = ("publish", 7, "--target", "android", *self.signing)
        self.helper(*publish, success=False)
        app.write_bytes(b"no app")
        self.helper(*publish, success=False)
        for program in ("/home/builder/.cargo/registry/src/a.rs", "program"):
            with zipfile.ZipFile(app, "w", zipfile.ZIP_DEFLATED) as apk:
                apk.writestr("AndroidManifest.xml", "x")
                apk.writestr("lib/arm64-v8a/libmist.so", program)
            if program != "program":
                self.helper(*publish, success=False)
        self.helper(*publish)
        self.assertEqual(json.loads((self.feed / "latest.json").read_bytes()), {
            "sequence": 7, "platform": "android",
            "app": {"bytes": app.stat().st_size, "sha256": hashlib.sha256(app.read_bytes()).hexdigest()},
        })
        der = subprocess.run(["openssl", "pkey", "-in", self.key, "-pubout", "-outform", "DER"], check=True, capture_output=True).stdout
        out = self.feed.parent / "github"
        collect = [sys.executable, ROOT / "tools/github_release.py", "--feed", self.feed, "--output", out, "--public-key", der[-32:].hex()]
        subprocess.run(collect, check=True, capture_output=True)
        self.assertEqual(sorted(p.name for p in out.iterdir()), ["android.json", "android.sig", "mist-android-7.apk"])
        shutil.rmtree(out)
        (self.feed / "7" / app.name).write_bytes(b"swapped")
        self.assertNotEqual(subprocess.run(collect, capture_output=True).returncode, 0)


if __name__ == "__main__":
    unittest.main()
