"""Disposable local Workshop preflight fixtures, never opened by the client."""
import hashlib
import json
import os
from pathlib import Path
import stat
import subprocess
import sys
import tempfile
import unittest
from unittest.mock import patch
import zipfile

if __package__:
    from . import workshop_preflight as review
else:
    import workshop_preflight as review


class WorkshopPreflight(unittest.TestCase):
    def setUp(self):
        temp = tempfile.TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        self.folder = Path(temp.name) / "item"
        self.folder.mkdir()
        self.meta = self.folder / "workshop.json"
        self.package = self.folder / "Harbour.mpackage"
        self.item = dict(schema=1, type="mpackage", title="The harbour ⚓", author="Test",
                         entry=self.package.name, license="MIT", min_client_build=91, dependencies=[])
        self.meta.write_text(json.dumps(self.item))
        self.bundle("config.lua", "icons/", "icons/map.png")

    def bundle(self, *entries, root="main.xml"):
        with zipfile.ZipFile(self.package, "w", compression=zipfile.ZIP_DEFLATED) as archive:
            archive.writestr(root, b"<MudletPackage/>")
            for entry in entries:
                archive.writestr(entry, b"" if str(entry).endswith("/") else b"example")

    def reject(self):
        with self.assertRaises((ValueError, zipfile.BadZipFile)):
            review.review(self.folder)

    def test_cli_lists_members_and_hashes_without_writing(self):
        def check():
            return subprocess.run([sys.executable, review.__file__, self.folder], capture_output=True)
        before = {p.name: p.read_bytes() for p in self.folder.iterdir()}
        result = check()
        self.assertEqual(result.returncode, 0, result.stderr)
        report = json.loads(result.stdout)
        self.assertEqual(report["metadata"], self.item)
        self.assertEqual(report["package_sha256"], hashlib.sha256(before[self.package.name]).hexdigest())
        self.assertEqual(report["manifest_sha256"], hashlib.sha256(before[self.meta.name]).hexdigest())
        self.assertEqual([f["name"] for f in report["files"]], ["main.xml", "config.lua", "icons/map.png"])
        self.assertEqual({p.name: p.read_bytes() for p in self.folder.iterdir()}, before)
        self.package.write_bytes(b"not a zip")
        failed = check()
        self.assertEqual(failed.returncode, 1)
        self.assertFalse(failed.stdout)
        self.assertNotIn(b"Traceback", failed.stderr)

    def test_schema_is_strict(self):
        for change in [dict(schema=True), dict(schema=2), dict(author=""), dict(title="x\n"),
                       dict(type="script"), dict(dependencies=["other"]), dict(entry="../Harbour.mpackage"),
                       dict(extra="unknown"), dict(min_client_build=False)]:
            with self.subTest(change=change):
                self.meta.write_text(json.dumps({**self.item, **change}))
                self.reject()
        self.meta.write_text('{"schema":1,' + json.dumps(self.item)[1:])
        self.reject()
        self.meta.write_bytes(b" " * 16385)
        self.reject()

    def test_unlisted_content(self):
        extra = self.folder / ".env"
        extra.touch()
        self.reject()
        extra.unlink()
        (self.folder / "profiles").mkdir()
        self.reject()

    @unittest.skipIf(os.name == "nt", "symlink creation may require Windows developer mode")
    def test_filesystem_links(self):
        for target in [self.meta, self.package, self.folder]:
            moved = target.rename(self.folder.parent / "outside")
            target.symlink_to(moved, target_is_directory=moved.is_dir())
            self.reject()
            target.unlink()
            moved.rename(target)
        (self.folder.parent / "alias").hardlink_to(self.package)
        self.reject()

    def test_archive_paths_and_collisions(self):
        for names in [("../a",), ("/a",), ("a//b",), ("C:/x",), ("a:b",), ("a/./b",),
                      ("aux.txt",), ("a. ",), ("trailing.",), ("a\\b",), ("main.XML",),
                      ("nested.mpackage",), ("second.xml",), ("icons", "icons/map.png"),
                      ("icons/one", "ICONS"), ("é", "e\u0301")]:
            with self.subTest(names=names):
                self.bundle(*names)
                self.reject()
        self.bundle(root="sub/main.xml")
        self.reject()

    def test_archive_links_and_devices(self):
        for mode in (stat.S_IFLNK, stat.S_IFIFO, stat.S_IFCHR):
            entry = zipfile.ZipInfo("asset")
            entry.create_system = 3
            entry.external_attr = (mode | 0o600) << 16
            self.bundle(entry)
            self.reject()

    def test_ambiguous_path_metadata_and_encryption(self):
        entry = zipfile.ZipInfo("art.png")
        entry.extra = b"\x75\x70\x04\x00test"
        self.bundle(entry)
        self.reject()
        self.bundle()
        payload = bytearray(self.package.read_bytes())
        index = payload.index(b"PK\x01\x02")
        payload[6] |= 1
        payload[index + 8] |= 1
        self.package.write_bytes(payload)
        self.reject()

    def test_bad_stream_and_limits(self):
        for name, limit in [("MAX_ARCHIVE", 12), ("MAX_MEMBER", 8), ("MAX_TOTAL", 18), ("MAX_ENTRIES", 3)]:
            with self.subTest(name=name), patch.object(review, name, limit):
                self.reject()
        self.package.write_bytes(self.package.read_bytes()[:-10])
        self.reject()

    def test_understated_deflate_size(self):
        self.bundle()
        payload = bytearray(self.package.read_bytes())
        index = payload.index(b"PK\x01\x02")
        # Claim zero bytes and an empty CRC in both headers. The actual
        # deflate stream still contains data.
        for offset in (14, 22, index + 16, index + 24):
            payload[offset:offset+4] = bytes(4)
        self.package.write_bytes(payload)
        with self.assertRaisesRegex(ValueError, "oversized compressed member"):
            review.review(self.folder)


if __name__ == "__main__":
    unittest.main()
