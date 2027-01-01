"""Test the checks of the Android build. They need no Android SDK."""
import json
from pathlib import Path
import tempfile
import unittest
from unittest import mock
from xml.etree import ElementTree

import build
from notices import page as build_page


def program(machine=183, linker=b"/system/bin/linker64\0", align=16384):
    """The parts of an ELF file that check_client reads."""
    head = bytearray(64)
    head[:6] = b"\x7fELF\x02\x01"
    head[18:20] = machine.to_bytes(2, "little")
    head[32:40] = (64).to_bytes(8, "little")
    head[54:56] = (56).to_bytes(2, "little")
    head[56:58] = (1).to_bytes(2, "little")
    load = b"\x01\0\0\0" + bytes(44) + align.to_bytes(8, "little")
    return bytes(head) + load + linker


class Build(unittest.TestCase):
    def check(self, data, abi="arm64-v8a"):
        with tempfile.TemporaryDirectory() as folder:
            path = Path(folder) / "mist-client"
            path.write_bytes(data)
            build.check_client(abi, path)

    def test_only_a_matching_android_program_is_packed(self):
        self.check(program())
        self.check(program(machine=62), "x86_64")
        for data, abi, reason in [
            (program(), "mips", "unknown processor type"),
            (program(machine=62), "arm64-v8a", "not a program for arm64-v8a"),
            (b"MZ" + bytes(100), "arm64-v8a", "not a program for arm64-v8a"),
            (program(linker=b"/lib/ld-linux-aarch64.so.1\0"), "arm64-v8a", "not a program for Android"),
            (program(align=4096), "arm64-v8a", "16 KiB"),
        ]:
            with self.subTest(reason=reason), self.assertRaisesRegex(SystemExit, reason):
                self.check(data, abi)

    def test_the_newest_tools_are_used(self):
        with tempfile.TemporaryDirectory() as folder:
            with self.assertRaisesRegex(SystemExit, "nothing installed"):
                build.newest(Path(folder))
            for name in ("9.0.0", "36.1.0", "35.0.1"):
                (Path(folder) / name).mkdir()
            self.assertEqual(build.newest(Path(folder)).name, "36.1.0")

    def test_only_an_app_with_updates_may_install_apps(self):
        plain, updating = build.manifest(None), build.manifest(Path("updates.json"))
        for name in ("REQUEST_INSTALL_PACKAGES", "UPDATE_PACKAGES_WITHOUT_USER_ACTION"):
            self.assertNotIn(name, plain)
            self.assertIn(f'<uses-permission android:name="android.permission.{name}" />', updating)
        self.assertNotIn("<receiver", plain)
        self.assertIn("<receiver", updating)
        ElementTree.fromstring(plain)
        ElementTree.fromstring(updating)

    def test_licences_name_every_part_and_stay_text(self):
        with mock.patch("notices.notices", return_value="A <b>notice</b>\n" + "\n".join(["", "=" * 78, "part <1>", "=" * 78, "", "Its text"])) as notices:
            (first, gpl), (_, contents), *others = json.loads(build.licences(["arm64-v8a", "x86_64"]))
            page = build_page(["web-wasm32"], "")
        self.assertEqual(notices.call_args_list[0], mock.call(["android-aarch64", "android-x86_64"]))
        self.assertIn("GNU General Public License", first)
        self.assertIn("GNU GENERAL PUBLIC LICENSE", gpl)
        self.assertIn("\n\nSource code of this version: https://github.com/", gpl)
        self.assertIn("A <b>notice</b>", contents)
        self.assertEqual(others, [["part <1>", "Its text"]])
        # The browser version has the same texts as a page.
        self.assertIn("GNU GENERAL PUBLIC LICENSE", page)
        self.assertIn("\n\nSource code of this version: https://github.com/", page)
        self.assertIn("A &lt;b&gt;notice&lt;/b&gt;", page)
        self.assertIn("<details><summary>part &lt;1&gt;</summary><pre>Its text</pre></details>", page)


if __name__ == "__main__":
    unittest.main()
