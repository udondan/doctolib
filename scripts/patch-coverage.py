#!/usr/bin/env python3
"""Checks that tests cover every changed line, like Codecov's patch status.

Usage: patch-coverage.py LCOV [BASE]

Compares the working tree with the merge base of BASE (default: `origin/main`)
and reports every added or changed line under `crates/` that is executable
according to the LCOV report but never ran. As on Codecov, lines missing from the
report, such as comments and declarations, count as covered. The same goes for
files ignored in `codecov.yml`.
"""

import re
import shutil
import subprocess  # nosec B404 - only runs fixed git subcommands, no shell, no external input
import sys
from pathlib import Path

GIT = shutil.which("git") or "git"

# The files listed under `ignore` in codecov.yml.
IGNORED = {"crates/doctolib-core/src/secrets/platform.rs"}


def git(*args):
    # GIT is an absolute path and all arguments are fixed git subcommands. No
    # shell or user input is involved.
    return subprocess.run(  # nosec B603
        [GIT, *args], check=True, capture_output=True, text=True
    ).stdout


def changed_lines(base):
    """Returns the added and changed lines of each Rust file."""
    merge_base = git("merge-base", base, "HEAD").strip()
    # Use fixed prefixes and unquoted names regardless of the user's git
    # config.
    diff = git(
        *("-c", "core.quotePath=false", "diff", "--unified=0", "--no-color"),
        *("--src-prefix=a/", "--dst-prefix=b/", merge_base, "--", "crates/*.rs"),
    )
    lines, path = {}, None
    for line in diff.splitlines():
        if line.startswith("+++ "):
            path = None if line == "+++ /dev/null" else line[len("+++ b/") :]
        elif line.startswith("@@") and path and path not in IGNORED:
            match = re.match(r"@@ -\S+ \+(\d+)(?:,(\d+))? @@", line)
            start, count = int(match[1]), int(match[2] or 1)
            lines.setdefault(path, set()).update(range(start, start + count))
    return lines


def missed_lines(lcov, root):
    """Returns executable lines that never ran, by path relative to `root`."""
    missed, path = {}, None
    for line in Path(lcov).read_text().splitlines():
        if line.startswith("SF:"):
            source = Path(line[3:])
            path = source.relative_to(root).as_posix() if source.is_relative_to(root) else None
        elif line.startswith("DA:") and path:
            number, hits = line[3:].split(",")[:2]
            if int(hits) == 0:
                missed.setdefault(path, set()).add(int(number))
    return missed


def main():
    if len(sys.argv) not in (2, 3):
        sys.exit(__doc__.strip())
    lcov = sys.argv[1]
    base = sys.argv[2] if len(sys.argv) == 3 else "origin/main"
    root = Path(git("rev-parse", "--show-toplevel").strip()).resolve()
    changed = changed_lines(base)
    missed = missed_lines(lcov, root)
    uncovered = 0
    for path in sorted(changed):
        for number in sorted(changed[path] & missed.get(path, set())):
            print(f"{path}:{number}: not covered by tests", file=sys.stderr)
            uncovered += 1
    if uncovered:
        sys.exit(f"{uncovered} changed line(s) are not covered, Codecov needs 100%")
    total = sum(len(lines) for lines in changed.values())
    print(f"all {total} changed lines are covered")


if __name__ == "__main__":
    main()
