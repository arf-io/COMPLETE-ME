import json
from pathlib import Path
import subprocess
import sys
import tempfile
import unittest

SCRIPT = Path(__file__).with_name("coverage_ratchet.py")


def figures(lines, branches):
    return {"lines": {"covered": lines, "count": 100}, "branches": {"covered": branches, "count": 100}}


class Ratchet(unittest.TestCase):
    def check(self, measured, *kept):
        with tempfile.TemporaryDirectory() as directory:
            paths = []
            for number, document in enumerate((measured, *kept)):
                path = Path(directory) / f"{number}.json"
                path.write_text(json.dumps(document))
                paths.append(str(path))
            return subprocess.run([sys.executable, "-B", str(SCRIPT), *paths],
                                  capture_output=True).returncode

    def test_equal_or_higher_passes(self):
        self.assertEqual(self.check(figures(80, 60), figures(80, 60)), 0)
        self.assertEqual(self.check(figures(81, 61), figures(80, 60)), 0)

    def test_a_fall_is_refused(self):
        self.assertNotEqual(self.check(figures(79, 60), figures(80, 60)), 0)
        self.assertNotEqual(self.check(figures(80, 59), figures(80, 60)), 0)

    def test_lowering_the_pull_figure_does_not_pass(self):
        self.assertNotEqual(self.check(figures(50, 40), figures(50, 40), figures(80, 60)), 0)

    def test_an_llvm_export_is_read(self):
        export = {"data": [{"totals": figures(79, 60)}]}
        self.assertNotEqual(self.check(export, figures(80, 60)), 0)
        self.assertEqual(self.check(export, figures(79, 60)), 0)

    def test_an_empty_measurement_is_refused(self):
        empty = {metric: {"covered": 0, "count": 0} for metric in ("lines", "branches")}
        self.assertNotEqual(self.check(empty, figures(80, 60)), 0)


if __name__ == "__main__":
    unittest.main()
