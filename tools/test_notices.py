"""Test the third-party notices against the crates of this checkout."""
from pathlib import Path
import shutil
import subprocess
import tempfile
import unittest
from unittest import mock

import notices


class Notices(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls.packages = notices.crates(["linux-x86_64", "windows-x86_64"])
        cls.text = notices.notices(["linux-x86_64", "windows-x86_64"])

    def crate(self, name):
        return next(p for p in self.packages if p["name"] == name)

    def test_every_crate_and_bundled_part_is_listed(self):
        for p in self.packages:
            line = f"\n  {p['name']} {p['version']}: {p['license']}\n"
            self.assertTrue(line in self.text, line)
        for part in [
            "MUIndex (https://github.com/SharpMUSH/MUIndex)",
            "https://creativecommons.org/licenses/by/4.0/",
            "icon is not covered by the GNU General Public License",
            "Copyright (C) 1994-2012 Lua.org, PUC-Rio.",
            "The author disclaims copyright to this source code.",
            "Copyright (c) 1997-2012 University of Cambridge",
            "Zoltan Herczeg",
            "AWS-LC is a fork of BoringSSL",
            "Copyright (c) 2015-2020 the fiat-crypto authors (see",
            "Copyright (C) Microsoft Corporation. All rights reserved.",
            "three.js authors",
            "Source Foundry Authors",
            "Enrique García Cota",
            "Egor Skriptunoff",
            "commit e78d575",
            "dual-licensed under Apache 2.0 and MIT terms",
            "Copyright: 2019 The Crossbeam Project Developers",
            "Copyright (c) 2016 Amanieu d'Antras",
            "UNICODE LICENSE V3",
            "LLVM Exceptions to the Apache 2.0 License",
            "linked against the MinGW-w64 runtime",
            "Parts of this library are derived by:",
        ]:
            self.assertTrue(part in self.text, part)

    def test_mpl_crates_point_to_their_source(self):
        mpl = [p for p in self.packages if "MPL-2.0" in p["license"]]
        self.assertIn("spellbook", [p["name"] for p in mpl])
        for p in mpl:
            self.assertTrue(f"/{p['name']}-{p['version']}.crate\n" in self.text, p["name"])

    def test_platforms_and_dev_dependencies(self):
        linux = {p["name"] for p in notices.crates(["linux-x86_64"])}
        self.assertNotIn("webview2-com-sys", linux)
        self.assertIn("webview2-com-sys", {p["name"] for p in self.packages})
        self.assertIn("cc", linux)  # Build dependency.
        self.assertNotIn("rcgen", {p["name"] for p in self.packages})  # Only for tests.
        android = {p["name"] for p in notices.crates(["android-aarch64", "android-x86_64"])}
        self.assertIn("mlua", android)
        self.assertNotIn("tauri", android)  # The app has no desktop window.

    def test_each_platform_names_the_runtime_that_it_contains(self):
        web = notices.notices(["web-wasm32"])
        for part in ["\nEmscripten\n", "musl as a whole is licensed under", "The LLVM Project is under the Apache License"]:
            self.assertTrue(part in web, part)
            self.assertFalse(part in self.text, part)
        self.assertFalse("MinGW" in web)
        self.assertFalse("tauri 2" in web)  # The page has no desktop window.
        self.assertFalse("MinGW" in notices.notices(["linux-x86_64"]))

    def test_programs_that_load_muindex_credit_it(self):
        for platform, loads in [("windows-x86_64", True), ("android-aarch64", True), ("web-wasm32", False)]:
            self.assertEqual(notices.MUINDEX in notices.notices([platform]), loads, platform)

    def test_standard_library_notices_must_be_complete(self):
        source = Path(subprocess.run(["rustc", "--print", "sysroot"], capture_output=True, text=True, check=True)
                      .stdout.strip()) / "share/doc/rust"
        with tempfile.TemporaryDirectory() as directory:
            copy = Path(directory)
            with self.assertRaisesRegex(ValueError, "COPYRIGHT-library.html is missing"):
                list(notices.standard_library(copy))
            shutil.copytree(source / "licenses", copy / "licenses")
            page = (source / "COPYRIGHT-library.html").read_text(encoding="utf-8")
            changed = copy / "COPYRIGHT-library.html"
            changed.write_text(page.replace('id="out-of-tree-dependencies"', ""), encoding="utf-8")
            with self.assertRaisesRegex(ValueError, "cannot read .*COPYRIGHT-library.html"):
                list(notices.standard_library(copy))
            changed.write_text(page.replace("fortanix-sgx-abi", "another"), encoding="utf-8")
            with self.assertRaisesRegex(ValueError, "no licence text for another-.*MPL-2.0"):
                list(notices.standard_library(copy))
            changed.write_text(page, encoding="utf-8")
            (copy / "licenses/MIT.txt").unlink()
            with self.assertRaises(OSError):
                list(notices.standard_library(copy))

    def test_crate_without_licence_text_is_named(self):
        with tempfile.TemporaryDirectory() as directory:
            source = Path(self.crate("adler2")["manifest_path"]).parent
            copy = Path(directory) / "adler2"
            shutil.copytree(source, copy, ignore=shutil.ignore_patterns("LICENSE*"))
            hidden = {**self.crate("adler2"), "manifest_path": str(copy / "Cargo.toml")}
            with mock.patch.object(notices, "crates", return_value=[hidden]):
                with self.assertRaisesRegex(ValueError, "no licence text for crate adler2 "):
                    notices.notices(["linux-x86_64"])
            # A file that only names the licence is not its text.
            (copy / "LICENSE").write_text("MIT OR Apache-2.0")
            with self.assertRaisesRegex(ValueError, "adler2"):
                notices.licence_texts(hidden)

    def test_missing_stored_text_is_named(self):
        with tempfile.TemporaryDirectory() as directory, mock.patch.object(notices, "STORED", Path(directory)):
            with self.assertRaisesRegex(ValueError, "no licence text for crate russh "):
                notices.licence_texts(self.crate("russh"))
            with self.assertRaisesRegex(ValueError, "WebView2Loader.dll"):
                list(notices.bundled(self.packages))

    def test_stored_texts_are_used_and_have_a_source(self):
        used = [*self.packages, *notices.crates(["android-aarch64", "android-x86_64", "web-wasm32"])]
        names = {f"{p['name']}-{p['version']}" for p in used}
        names |= {name for parts in notices.RUNTIMES.values() for _, name in parts}
        for path in notices.STORED.glob("*.txt"):
            self.assertTrue(notices.stored(path.stem))
            self.assertTrue(path.stem in names or path.stem.startswith("WebView2Loader-"), path.name)


if __name__ == "__main__":
    unittest.main()
