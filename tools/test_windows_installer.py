"""Test the file lists and refusals of the Windows installer. NSIS is not needed."""
import json
from pathlib import Path
import tempfile
import unittest
import zipfile

import windows_installer as installer


class WindowsInstaller(unittest.TestCase):
    def setUp(self):
        directory = tempfile.TemporaryDirectory()
        self.addCleanup(directory.cleanup)
        self.base = Path(directory.name)

    def archive(self, files, current=7, updates=True):
        path = self.base / "mist.zip"
        with zipfile.ZipFile(path, "w") as bundle:
            bundle.mkdir("mist/data")
            bundle.writestr("mist/active.json", json.dumps({"current": current}))
            for name in [*files, *["updates.json"] * updates]:
                bundle.writestr("mist/" + name, "x")
        return path

    def test_lists_leave_out_versions_data_and_settings(self):
        for name in ["mist.exe", "docs/a/b.md", "versions/7/mist-client.exe", "data/x", "active.json", "updates.json"]:
            (self.base / name).parent.mkdir(parents=True, exist_ok=True)
            (self.base / name).touch()
        install, remove = installer.file_lists(self.base).split("!macro REMOVE_FILES")
        self.assertEqual(install.count("File "), 2)
        self.assertIn('SetOutPath "$INSTDIR\\docs\\a"', install)
        self.assertEqual(remove.split("\n")[1:-2], [
            'Delete "$INSTDIR\\docs\\a\\b.md"', 'Delete "$INSTDIR\\mist.exe"',
            'RMDir "$INSTDIR\\docs\\a"', 'RMDir "$INSTDIR\\docs"'])

    def test_names_that_nsis_would_read_as_code_are_refused(self):
        for name in ['a"b', "a$b", "a`b"]:
            path = self.base / name
            path.touch()
            with self.assertRaisesRegex(ValueError, "unexpected file name"):
                installer.file_lists(self.base)
            path.unlink()

    def test_only_a_clean_release_is_packed(self):
        for archive, reason in [(dict(files=["data/profile"]), "not a clean install"),
                                (dict(files=[], updates=False), "--feed"),
                                (dict(files=[], current=0), "invalid release number"),
                                (dict(files=[], current="7"), "invalid release number")]:
            with self.assertRaisesRegex(ValueError, reason):
                installer.build(self.archive(**archive), self.base / "out", "false")
        self.assertFalse((self.base / "out").exists())

    def test_an_existing_output_is_kept(self):
        with self.assertRaisesRegex(ValueError, "new directory"):
            installer.build(self.archive([]), self.base, "false")

    def test_a_file_that_cannot_be_written_ends_setup(self):
        script = (installer.ROOT / "tools/installer.nsi").read_text()
        self.assertRegex(script, r"(?m)^AllowSkipFiles off\b")


if __name__ == "__main__":
    unittest.main()
