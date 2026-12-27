"""Keep the published startup matrix consistent with the pinned regression suite."""
import json
import unittest

from catalogue import MANIFEST
from catalogue_results import MODES, STATES


class CatalogueReport(unittest.TestCase):
    def test_published_rows_and_totals(self):
        items = json.loads(MANIFEST.read_text())["items"]
        report = MANIFEST.parent.parent / "docs" / "catalogue-results.md"
        summary, tables = report.read_text().split("## Public catalogue\n")
        public, wiki = tables.split("## Wiki supplement\n")
        totals = [0] * (len(MODES) + 2)
        for title, section, supplement in [("Public catalogue", public, False),
                                           ("Wiki supplement", wiki, True)]:
            expected = [item for item in items if ("wiki" in item) == supplement]
            rows = [line.strip("| ").split(" | ") for line in section.splitlines()
                    if line.startswith("| ")][2:]  # Column names and divider
            self.assertEqual(len(rows), len(expected), title)
            counts = [len(expected)] + [0] * (len(MODES) + 1)
            for item, cells in zip(expected, rows, strict=True):
                name = item["file"]
                with self.subTest(package=name):
                    label = f'[{name}]({item["wiki"]})' if supplement else name
                    self.assertEqual(cells[0], label)
                    self.assertEqual(cells[1], item["version"] or "—")
                    passing = set()
                    for col, mode in enumerate(MODES, 2):
                        self.assertIn(cells[col], STATES[mode])
                        if cells[col] == "pass":
                            passing.add(mode)
                            counts[col - 1] += 1
                    self.assertEqual(passing, set(item["required"]))
                    counts[-1] += len(passing) == len(MODES)
            self.assertIn(self.total_row(title, counts), summary.splitlines())
            totals = [a + b for a, b in zip(totals, counts, strict=True)]
        self.assertIn(self.total_row("Total", totals), summary.splitlines())

    @staticmethod
    def total_row(title, counts):
        return "| " + " | ".join([title, *map(str, counts)]) + " |"
