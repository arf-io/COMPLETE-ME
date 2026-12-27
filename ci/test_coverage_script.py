"""Which kept figures ci/coverage compares with, seen through stand-ins for the programs it calls."""
from pathlib import Path
import subprocess
import tempfile
import unittest

SCRIPT = Path(__file__).with_name("coverage")
STUBS = {
    "uname": 'echo "$SYSTEM"',
    "cargo": "exit 0",
    # The base commit holds every file it is asked for.
    "git": 'case "$1" in ls-tree) echo "$4" ;; show) echo "$2" >> "$SEEN" ;; esac',
    "python3": 'echo "$*" >> "$SEEN"',
}


class KeptFigures(unittest.TestCase):
    def compared(self, system):
        with tempfile.TemporaryDirectory() as directory:
            for name, body in STUBS.items():
                stub = Path(directory) / name
                stub.write_text(f"#!/bin/sh\n{body}\n")
                stub.chmod(0o755)
            seen = Path(directory) / "seen"
            environment = {"PATH": f"{directory}:/usr/bin:/bin", "SYSTEM": system, "SEEN": str(seen),
                           "HOME": directory, "TMPDIR": directory}
            subprocess.run(["bash", str(SCRIPT), "BASE"], check=True, env=environment, capture_output=True)
            return seen.read_text()

    def test_each_system_is_held_to_its_own_figures(self):
        for system, mine, other in (("Darwin", "ci/coverage-best.json", "ci/coverage-best-linux.json"),
                                    ("Linux", "ci/coverage-best-linux.json", "ci/coverage-best.json")):
            with self.subTest(system):
                seen = self.compared(system)
                self.assertIn(f"BASE:{mine}\n", seen)
                self.assertRegex(seen, rf"coverage_ratchet\.py \S+/measured\.json {mine} \S+/base\.json")
                self.assertNotIn(other, seen)


if __name__ == "__main__":
    unittest.main()
