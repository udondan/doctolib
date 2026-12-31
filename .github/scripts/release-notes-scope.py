"""Limits release note entries whose scope is a crate to that crate's notes.

Release Please lists a commit in the notes of every crate it touches and only
adds the scope as a prefix, e.g. "* **doctolib-core:** add a filter". This script
removes such entries from the notes of all other crates, strips the prefix from
the remaining one and deletes headings that no longer have any entries. Entries
without a scope, or with one that isn't a crate (e.g. "deps"), don't change.

    release-notes-scope.py body < body.md > filtered.md
        Filters the body of the release pull request, which has one <details>
        section per crate.
    release-notes-scope.py changelog <component> <CHANGELOG.md>
        Filters one crate's changelog in place.

Crate names come from the components in release-please-config.json.
"""

import json
import re
import sys
from pathlib import Path

CONFIG = Path(__file__).resolve().parents[2] / "release-please-config.json"
ENTRY = re.compile(r"^\* \*\*([A-Za-z0-9_.-]+):\*\* (.*)$")
SECTION = re.compile(r"(<details><summary>([A-Za-z0-9_.-]+): [^<]*</summary>)")


def components():
    packages = json.loads(CONFIG.read_text())["packages"].values()
    return {p["component"] for p in packages}


def filter_entries(lines, component, crates):
    """Removes or unprefixes scoped entries in one crate's notes."""
    out = []
    dropping = False
    for line in lines:
        if dropping and line.startswith((" ", "\t")) and line.strip():
            continue  # continuation line of a removed entry
        dropping = False
        match = ENTRY.match(line)
        if match and match.group(1) in crates:
            if match.group(1) != component:
                dropping = True
                continue
            line = f"* {match.group(2)}"
        out.append(line)
    return drop_empty_headings(out)


def drop_empty_headings(lines):
    """Removes "### Heading" lines that no longer have any entries."""
    out = []
    i = 0
    while i < len(lines):
        if lines[i].startswith("### "):
            j = i + 1
            while j < len(lines) and not lines[j].strip():
                j += 1
            end = j >= len(lines) or lines[j].startswith(("#", "</details>"))
            if end:
                i = j
                continue
        out.append(lines[i])
        i += 1
    return out


def filter_body(text, crates):
    parts = SECTION.split(text)
    out = [parts[0]]
    for i in range(1, len(parts), 3):
        summary, component, rest = parts[i : i + 3]
        lines = filter_entries(rest.split("\n"), component, crates)
        out.append(summary + "\n".join(lines))
    return "".join(out)


def main():
    crates = components()
    if sys.argv[1:2] == ["body"]:
        sys.stdout.write(filter_body(sys.stdin.read(), crates))
    elif sys.argv[1:2] == ["changelog"] and len(sys.argv) == 4:
        path = Path(sys.argv[3])
        lines = filter_entries(path.read_text().split("\n"), sys.argv[2], crates)
        path.write_text("\n".join(lines))
    else:
        sys.exit(__doc__)


if __name__ == "__main__":
    main()
