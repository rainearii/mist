"""Safe host checks of the catalogue harness. Never executes downloaded content."""
import hashlib
import io
import json
from pathlib import Path
import tempfile
import unittest
from unittest.mock import patch
import zipfile

import catalogue
from catalogue_results import collect, compare
from fetch_catalogue import prepare


class CatalogueTests(unittest.TestCase):
    def test_baseline(self):
        data = json.loads(catalogue.MANIFEST.read_text())
        self.assertRegex(data["revision"], r"^[a-f0-9]{40}$")
        names = set()
        for item in data["items"]:
            with self.subTest(name=item["file"]):
                self.assertEqual(Path(item["file"]).name, item["file"])
                self.assertNotIn(item["file"], names)
                names.add(item["file"])
                self.assertRegex(item["sha256"], r"^[a-f0-9]{64}$")
                self.assertTrue(set(item["required"]) <= {"inspect", "package", "module"})
        self.assertGreaterEqual(len(names), 263)
        self.assertTrue(catalogue.EXAMPLES.keys() <= names)
        self.assertTrue(catalogue.COMPANIONS.keys() <= catalogue.EXAMPLES.keys())
        self.assertTrue(set(catalogue.COMPANIONS.values()) <= names)
        self.assertTrue(catalogue.SAVED_PROFILES.keys() <= catalogue.EXAMPLES.keys())
        configured = catalogue.COMPANIONS.keys() | catalogue.MAP_EXAMPLES.keys() | catalogue.SAVED_PROFILES.keys()
        self.assertTrue(catalogue.DATABASE_PROFILES.keys() <= catalogue.EXAMPLES.keys())
        standalone = catalogue.EXAMPLES.keys() - configured - catalogue.DATABASE_PROFILES.keys()
        for item in data["items"]:
            if item["file"] in standalone:
                self.assertEqual(set(item["required"]), {"inspect", "package", "module"})

    @patch("catalogue.os.chown")
    @patch("catalogue.launch")
    def test_saved_profiles_only_seed_the_selected_example(self, launch, chown):
        def capture(command, home, uid, *, timeout):
            return {
                filename: (home / filename).read_text()
                for filename, _ in catalogue.SAVED_PROFILES.values() if (home / filename).exists()
            }

        launch.side_effect = capture
        for name, (filename, contents) in catalogue.SAVED_PROFILES.items():
            self.assertEqual(Path(filename).name, filename)
            target = Path("/archives") / name
            for mode in ("package", "module"):
                self.assertEqual(catalogue.exercise("client", target, mode, 123), {})
                result = catalogue.exercise("client", target, mode, 123, catalogue.EXAMPLES[name])
                self.assertEqual(result, {filename: contents})
                path, uid, gid = chown.call_args.args
                self.assertEqual((path.name, uid, gid), (filename, 123, 123))

    @patch("catalogue.os.chown")
    @patch("catalogue.launch")
    def test_delayed_example_keeps_the_standard_replay_unchanged(self, launch, _chown):
        target = Path("/archives/arkadia.mpackage")
        launch.side_effect = lambda command, home, uid, **kw: (
            (home / "test.dat").read_bytes(), (home / "probe.lua").read_text()
        )
        fresh, probe = catalogue.exercise("client", target, "package", 123)
        timed, script = catalogue.exercise("client", target, "package", 123, catalogue.EXAMPLES[target.name])
        self.assertEqual(fresh[:4], bytes(4))
        self.assertEqual(int.from_bytes(timed[:4], "big"), 1200)
        self.assertEqual(timed[4:], fresh[4:])
        self.assertNotIn("tempTimer", probe)
        self.assertIn("tempTimer(0.8", script)
        self.assertIn("assert(ready and scripts_loaded", script)

    @patch("catalogue.os.chown")
    @patch("catalogue.launch")
    def test_map_is_only_supplied_for_map_examples(self, launch, _chown):
        def capture(command, home, uid, *, timeout):
            self.assertEqual(timeout, 60 if "--map" in command else 20)
            self.assertEqual(("--map" in command), (home / "harbour.xml").exists())
            if "--map" in command:
                pos = command.index("--map")
                self.assertEqual(command[pos + 1].read_text(), catalogue.PROBE_MAP)
                self.assertEqual(command[pos + 2:pos + 4], ["--room", "1"])
            return command

        launch.side_effect = capture
        for name, example in catalogue.MAP_EXAMPLES.items():
            target = Path("/archives") / name
            for mode in ("package", "module"):
                self.assertNotIn("--map", catalogue.exercise("client", target, mode, 123))
                self.assertIn("--map", catalogue.exercise("client", target, mode, 123, example))

    @patch("catalogue.os.chown")
    @patch("catalogue.launch")
    def test_companion_is_exclusive_to_examples_and_checks_the_target(self, launch, _chown):
        target = Path("/archives/car-animation.mpackage")
        library = target.parent / catalogue.COMPANIONS[target.name]
        example = catalogue.EXAMPLES[target.name]
        launch.side_effect = lambda command, home, uid, **kw: (command, (home / "probe.lua").read_text())
        for mode, getter in [("package", "getPackages"), ("module", "getModules")]:
            command, _ = catalogue.exercise("client", target, mode, 123)
            self.assertNotIn(library, command)
            command, script = catalogue.exercise("client", target, mode, 123, example)
            offset = command.index(library)
            self.assertEqual(command[offset - 1:offset + 3], ["--package", library, "--" + mode, target])
            self.assertIn(f'table.contains({getter}(), "car-animation")', script)

    def test_merge_requires_complete_consistent_runs_and_preserves_expectations(self):
        items = [{"file": name, "sha256": "0" * 64, "required": ["package"]}
                 for name in ("a", "b")]
        header = "CATALOGUE " + catalogue.inventory_digest(items) + " binary startup"
        row = json.dumps(dict(inspect="pass", package="pass", module="failed"))
        logs = [f"{header}\nRESULT {i} {row}\nRegressions 0\nGUEST_EXIT=0\n" for i in [1, 0]]
        results = collect(items, "binary", logs)
        self.assertEqual(compare(items, results), [("a", "inspect"), ("b", "inspect")])
        for bad in [logs[:1], logs * 2, [logs[0], logs[1].replace("binary", "other")],
                    [logs[0], logs[1].replace("EXIT=0", "EXIT=1")]]:
            with self.assertRaises(ValueError):
                collect(items, "binary", bad)
        for before, after in [("startup", "examples"), ("Regressions 0", "Regressions 1"),
                              ("failed", "partial"), (catalogue.inventory_digest(items), "wrong")]:
            with self.subTest(before=before), self.assertRaises(ValueError):
                collect(items, "binary", [logs[0], logs[1].replace(before, after)])
        results[0]["package"] = "failed"
        with self.assertRaises(ValueError):
            compare(items, results)

    def test_download_selects_only_pinned_file_and_rejects_replacement(self):
        payload = b"example"
        data = {"revision": "abc", "items": [
            {"file": "demo.zip", "sha256": hashlib.sha256(payload).hexdigest()}
        ]}
        output = io.BytesIO()
        with zipfile.ZipFile(output, "w") as archive:
            archive.writestr("mudlet-package-repository-abc/packages/demo.zip", payload)
            archive.writestr("../unrelated", b"ignored")
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            prepare(data, root, lambda _: output.getvalue())
            self.assertEqual([x.name for x in root.iterdir()], ["demo.zip"])
            (root / "demo.zip").write_bytes(b"changed")
            with self.assertRaises(ValueError):
                prepare(data, root, lambda _: self.fail("must not overwrite"))

    @patch("catalogue.exercise")
    def test_probe_needs_exit_marker_and_no_lua_errors(self, exercise):
        ok = b"CATALOGUE_PROBE_OK\n"
        exercise.side_effect = [(0, b"Skipped: unsupported\n", b""), (0, ok, b"Lua: failure"), (0, b"", b"")]
        result = catalogue.test_item(None, None, 0)
        self.assertEqual(result["inspect"], "partial")
        self.assertEqual(result["package"], "failed")
        self.assertEqual(result["module"], "incomplete")
        exercise.side_effect = [(0, b"", b""), (0, ok, b""), (124, ok, b"")]
        result = catalogue.test_item(None, None, 0)
        self.assertEqual(result["package"], "pass")
        self.assertEqual(result["module"], "timeout")
