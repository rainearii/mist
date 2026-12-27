"""Use synthetic archives only. Public Lua stays in the offline guest."""
import hashlib
import io
import json
from pathlib import Path
import tempfile
import unittest
from unittest.mock import patch
import zipfile

from catalogue import MANIFEST, EXAMPLES, inventory_digest
from catalogue_repairs import RECIPES, repair_bytes, write_copy
from catalogue_results import collect


class RepairTests(unittest.TestCase):
    def test_exact_versions_and_separate_probes(self):
        pinned = {i["file"]: i["sha256"] for i in json.loads(MANIFEST.read_text())["items"]}
        for name, (digest, _, probe) in RECIPES.items():
            self.assertEqual(pinned[name], digest)
            self.assertNotIn(name, EXAMPLES)
            self.assertIn("assert(", probe)
            with self.assertRaises(ValueError):
                repair_bytes(name, b"changed")
        with self.assertRaises(ValueError):
            repair_bytes("unknown", b"")

    def test_copy_only_rewrites_target_and_refuses_overwrite(self):
        buf = io.BytesIO()
        with zipfile.ZipFile(buf, "w") as z:
            z.writestr("sample.xml", "source")
            z.writestr("assets/other.xml", b"\xff\x00")
        data = buf.getvalue()
        recipe = (hashlib.sha256(data).hexdigest(), str.upper, "")
        with tempfile.TemporaryDirectory() as tmp, patch.dict(RECIPES, {"sample.mpackage": recipe}):
            src = Path(tmp) / "sample.mpackage"
            src.write_bytes(data)
            output = write_copy(src, Path(tmp) / "out")
            with zipfile.ZipFile(output) as z:
                self.assertEqual(z.read("sample.xml"), b"SOURCE")
                self.assertEqual(z.read("assets/other.xml"), b"\xff\x00")
            with self.assertRaises(FileExistsError):
                write_copy(src, src.parent)
            with self.assertRaises(FileExistsError):
                write_copy(src, output.parent)
            self.assertEqual(src.read_bytes(), data)
            with self.assertRaises(ValueError):
                write_copy(output, Path(tmp) / "again")

    def test_logs_cannot_promote_corrected_copies(self):
        items = [i for i in json.loads(MANIFEST.read_text())["items"] if i["file"] in RECIPES]
        log = f"CATALOGUE {inventory_digest(items)} abc repairs\n"
        for i in range(len(items)):
            log += 'RESULT %d {"package":"pass","module":"pass"}\n' % i
        log += "Regressions 0\nGUEST_EXIT=0\n"
        self.assertEqual(len(collect(items, "abc", [log], repairs=True)), len(RECIPES))
        with self.assertRaises(ValueError):
            collect(items, "abc", [log])
        with self.assertRaises(ValueError):
            collect(items, "abc", [log.replace("pass", "failed", 1)], repairs=True)


class StartupFilesTests(unittest.TestCase):
    def test_separate_replacement_and_map(self):
        from catalogue_startup import prepare
        with tempfile.TemporaryDirectory() as tmp, patch("catalogue_startup.RECIPES", {}):
            root = Path(tmp)
            name = "simple-arithmetic-function.mpackage"
            source = root / name
            source.write_bytes(b"archive")
            manifest = root / "tools/catalogue.json"
            manifest.parent.mkdir()
            (root / "examples").mkdir()
            (root / "examples/arithmetic.xml").write_bytes(b"example")
            manifest.write_text(json.dumps({"items": [
                {"file": name, "sha256": hashlib.sha256(b"archive").hexdigest()}
            ]}))
            dest = root / "prepared"
            with patch("catalogue_startup.MANIFEST", manifest):
                prepare(root, dest)
                self.assertFalse((dest / name).exists())
                self.assertEqual((dest / "arithmetic.xml").read_bytes(), b"example")
                self.assertIn('<room id="1"', (dest / "harbour.xml").read_text())
                with self.assertRaises(FileExistsError):
                    prepare(root, dest)
                source.write_bytes(b"changed")
                with self.assertRaises(ValueError):
                    prepare(root, root / "other")
                self.assertFalse((root / "other").exists())
