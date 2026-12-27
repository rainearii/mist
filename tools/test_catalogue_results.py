"""Merging example runs must never turn a configured profile into a standalone pass."""
import unittest

from catalogue import inventory_digest
from catalogue_results import collect, coverage


class ExampleResults(unittest.TestCase):
    def test_coverage_separates_originals_and_never_double_counts(self):
        items = [{"file": name} for name in "abcd"]
        both = {"inspect": "pass", "package": "pass", "module": "pass"}
        rows = [both, dict(both, package="failed"), dict(both, module="timeout"),
                dict(both, inspect="partial")]
        self.assertEqual(coverage(items, rows, (), ()), (1, 1, 1))
        self.assertEqual(coverage(items, rows, {"a", "b"}, {"a", "c"}), (1, 2, 3))

    def test_examples_require_exact_subset_and_both_modes(self):
        items = [{"file": name, "sha256": name * 64} for name in "abc"]
        header = f"CATALOGUE {inventory_digest(items)} binary examples"
        row = '{"package": "pass", "module": "pass"}'
        logs = [f"{header}\nRESULT {index} {row}\nRegressions 0\nGUEST_EXIT=0" for index in (2, 0)]

        def check(shards):
            return collect(items, "binary", shards, examples={"a", "c"})

        self.assertEqual(len(check(logs)), 2)
        for before, after in [("pass", "failed"), ("examples", "startup"), ("binary", "other"),
                              ("RESULT 2", "RESULT 1"), ("RESULT 2", "RESULT 0"), ("module", "inspect")]:
            with self.subTest(before=before, after=after), self.assertRaises(ValueError):
                check([logs[0].replace(before, after), logs[1]])
        with self.assertRaises(ValueError):
            check(logs[:1])
        with self.assertRaises(ValueError):
            collect(items, "binary", logs, examples={"a", "c", "d"})
