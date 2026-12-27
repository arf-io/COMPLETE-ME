"""Refuse line or branch coverage below any kept figure.

Usage: coverage_ratchet.py MEASURED.json KEPT.json...

The floor is 70% for lines and for branches. A figure that starts below it may
only rise, so the best figure kept is always the bar to meet.
"""
from fractions import Fraction
import json
from pathlib import Path
import sys

METRICS = ("lines", "branches")


def ratios(path):
    document = json.loads(Path(path).read_text())
    if "data" in document:  # an LLVM export, as `cargo llvm-cov --json` writes it
        document = document["data"][0]["totals"]
    return {metric: Fraction(document[metric]["covered"], document[metric]["count"])
            for metric in METRICS}


def main(measured_path, *kept_paths):
    measured = ratios(measured_path)
    failures = []
    for metric in METRICS:
        best = max(ratios(path)[metric] for path in kept_paths)
        print(f"{metric}: {float(measured[metric]):.2%} ({measured[metric]}), kept {float(best):.2%}")
        if measured[metric] < best:
            failures.append(f"{metric} coverage fell below the kept figure")
    if failures:
        sys.exit("; ".join(failures))


if __name__ == "__main__":
    if len(sys.argv) < 3:
        sys.exit(__doc__)
    main(*sys.argv[1:])
