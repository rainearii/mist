"""Exercise guest command selection without launching third-party Lua."""
from pathlib import Path
import unittest
from unittest.mock import patch

import catalogue


@patch("catalogue.os.chown")
@patch("catalogue.launch")
class ProfileProbes(unittest.TestCase):
    def test_xml_inspection_is_distinct_from_package_install(self, launch, _chown):
        xml = Path("/archives/mudlet-mapper.xml")
        launch.side_effect = lambda command, home, uid, **kw: command
        self.assertEqual(catalogue.exercise("client", xml, "inspect", 123),
                         ["client", "--inspect-module", xml])
        self.assertIn("--package", catalogue.exercise("client", xml, "package", 123))

    def test_xml_dependency_precedes_the_verified_target_only_for_examples(self, launch, _chown):
        archive = Path("/archives/Achaean System.mpackage")
        launch.side_effect = lambda command, home, uid, **kw: (command, (home / "probe.lua").read_text())
        for mode, getter in (("package", "getPackages"), ("module", "getModules")):
            plain, _ = catalogue.exercise("client", archive, mode, 123)
            self.assertNotIn("--preload-module", plain)
            example = catalogue.EXAMPLES[archive.name]
            command, script = catalogue.exercise("client", archive, mode, 123, example)
            i = command.index("--preload-module")
            self.assertEqual(command[i:i+4], ["--preload-module", archive.parent / "mudlet-mapper.xml",
                                             "--" + mode, archive])
            self.assertIn(f'table.contains({getter}(), "Achaean System")', script)

    def test_database_setup_requires_positive_completion_and_never_loads_target(self, launch, _chown):
        target = Path("/archives/cofudlet.mpackage")
        example = catalogue.EXAMPLES[target.name]
        launch.return_value = (0, b"", b"")
        status, _, _ = catalogue.exercise("client", target, "module", 123, example)
        self.assertNotEqual(status, 0)
        launch.assert_called_once()
        self.assertNotIn(target, launch.call_args.args[0])
        launch.reset_mock()
        launch.side_effect = [(0, b"PROFILE_READY\n", b""), (0, b"loaded", b"")]
        self.assertEqual(catalogue.exercise("client", target, "package", 123, example)[1], b"loaded")
        first, second = launch.call_args_list
        self.assertEqual(first.args[1:], second.args[1:])
        self.assertNotIn(target, first.args[0])
        self.assertIn(target, second.args[0])
        launch.reset_mock(side_effect=True)
        catalogue.exercise("client", target, "package", 123)
        launch.assert_called_once()
        self.assertIn(target, launch.call_args.args[0])
