"""Reads an lcov report and says how much of the code the tests run.

Tests do not count as code: files that only tests use, and the `mod tests` at the
end of a file, are left out. Otherwise writing any test would raise the number.

    python3 .github/coverage.py lcov.info [--min 95] [--badge badge.json] [--missing]
"""

import argparse
import json
import pathlib
import re
import sys

TEST_MODULE = re.compile(r"^#\[cfg\((test|all\(test, .*\))\)\]\s*\n(#\[.*\]\s*\n)*mod \w+ \{", re.MULTILINE)
TEST_FILES = {"fixtures.rs", "tests.rs"}


def first_test_line(source):
    match = TEST_MODULE.search(source)
    return source.count("\n", 0, match.start()) + 1 if match else sys.maxsize


def read(report):
    """The lines of each file, and how often each one ran."""
    files, lines = {}, {}
    for row in report.read_text().splitlines():
        if row.startswith("SF:"):
            lines = files.setdefault(pathlib.Path(row[3:]), {})
        elif row.startswith("DA:"):
            number, count = row[3:].split(",")[:2]
            lines[int(number)] = lines.get(int(number), 0) + int(count)
    return files


def ranges(numbers):
    """[1, 2, 3, 7] as "1-3 7"."""
    found = []
    for number in numbers:
        if found and number == found[-1][1] + 1:
            found[-1][1] = number
        else:
            found.append([number, number])
    return " ".join(str(a) if a == b else f"{a}-{b}" for a, b in found)


def color(percent):
    for least, name in ((95, "brightgreen"), (90, "green"), (80, "yellowgreen"), (70, "yellow")):
        if percent >= least:
            return name
    return "red"


def main():
    args = argparse.ArgumentParser()
    args.add_argument("report", type=pathlib.Path)
    args.add_argument("--min", type=float, default=0)
    args.add_argument("--badge", type=pathlib.Path)
    args.add_argument("--missing", action="store_true")
    args = args.parse_args()

    ran = total = 0
    for path, lines in sorted(read(args.report).items()):
        if path.name in TEST_FILES:
            continue
        end = first_test_line(path.read_text(encoding="utf-8"))
        code = {number: count for number, count in lines.items() if number < end}
        if not code:
            continue
        missed = sorted(number for number, count in code.items() if count == 0)
        ran += len(code) - len(missed)
        total += len(code)
        name = path.as_posix().split("/crates/")[-1]
        print(f"{100 * (1 - len(missed) / len(code)):6.1f}%  {len(missed):4} of {len(code):4} missed  {name}")
        if args.missing and missed:
            print(f"         {ranges(missed)}")

    if not total:
        sys.exit("The report has no lines in it.")
    # Rounded down, so that it never claims more than was measured.
    percent = int(1000 * ran / total) / 10
    print(f"\n{percent}% of {total} lines")
    if args.badge:
        badge = {"schemaVersion": 1, "label": "coverage", "message": f"{percent:g}%", "color": color(percent)}
        args.badge.write_text(json.dumps(badge) + "\n")
    if percent < args.min:
        sys.exit(f"Coverage is below {args.min:g}%.")


main()
