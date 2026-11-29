#!/usr/bin/env python3
"""Detect Rust doc comments transferred to an inserted item in a Git range."""

import argparse
from collections import defaultdict
from dataclasses import dataclass
import re
import subprocess


DECLARATION = re.compile(
    r"^([ \t]*)(?:pub(?:\([^)]*\))?\s+)?"
    r"(?:(?:async|const|default|unsafe)\s+)*(?:extern\s+(?:\"[^\"]+\"\s+)?)?"
    r"(?:fn|struct|enum|const|static|mod|type|trait|union)\s+(?:mut\s+)?([A-Za-z_]\w*)\b"
)


@dataclass(frozen=True)
class Item:
    indent: str
    line: int
    doc: tuple[str, ...]


def items(source: str) -> dict[str, list[Item]]:
    """Collect line-start item declarations and their leading `///` comments."""
    found = defaultdict(list)
    doc = []
    attribute_depth = 0
    for line_number, line in enumerate(source.splitlines(), 1):
        trimmed = line.lstrip()
        if trimmed.startswith("///") and not trimmed.startswith("////"):
            doc.append(trimmed[3:].strip())
            continue
        if attribute_depth or trimmed.startswith("#["):
            attribute_depth = max(0, attribute_depth + line.count("[") - line.count("]"))
            continue
        if declaration := DECLARATION.match(line):
            indent, name = declaration.groups()
            found[name].append(Item(indent, line_number, tuple(filter(None, doc))))
        doc.clear()
    return found


def transfers(before: str, after: str) -> list[tuple[int, str, str]]:
    old, new = items(before), items(after)
    # Require an unambiguous old owner and doc heading. A still-documented
    # item can lose its original block while gaining a new summary.
    owners = defaultdict(list)
    for name, declarations in old.items():
        if len(declarations) == 1 and declarations[0].doc:
            item = declarations[0]
            owners[item.indent, item.doc[0]].append(name)

    found = []
    for recipient in new.keys() - old.keys():
        declarations = new[recipient]
        if len(declarations) != 1 or not declarations[0].doc:
            continue
        item = declarations[0]
        prior_owners = owners[item.indent, item.doc[0]]
        if len(prior_owners) != 1:
            continue
        owner = prior_owners[0]
        remaining = new.get(owner, [])
        if len(remaining) == 1 and remaining[0].indent == item.indent:
            if item.doc[0] not in remaining[0].doc:
                found.append((item.line, owner, recipient))
    return sorted(found)


def git(*args: str) -> str:
    return subprocess.check_output(["git", *args], encoding="utf-8")


def check(base: str, head: str) -> int:
    base, head = (
        git("rev-parse", "--verify", "--end-of-options", f"{rev}^{{commit}}").strip()
        for rev in (base, head)
    )
    paths = git(
        "diff", "--name-only", "-z", "--diff-filter=M", base, head, "--",
        "*.rs", ":(exclude)third_party/",
    ).split("\0")
    failures = 0
    for path in filter(None, paths):
        before = git("show", f"{base}:{path}")
        after = git("show", f"{head}:{path}")
        for line, owner, recipient in transfers(before, after):
            print(f"{path}:{line}: `{recipient}` picked up documentation from `{owner}`")
            failures += 1
    return int(failures > 0)


def self_test() -> None:
    heading = "/// Read the active profile.\n"
    attribute = "#[cfg(all(\n    test,\n    unix,\n))]\n"
    owner = "fn active_profile() {}\n"
    inserted = "const PROFILE_CAP: usize = 8;\n"
    before = heading + attribute + owner
    assert transfers(before, heading + inserted + attribute + owner) == [(2, "active_profile", "PROFILE_CAP")]
    assert transfers(before, heading + inserted + "/// New summary.\n" + owner)
    assert not transfers(before, inserted + before)
    assert not transfers(before, heading + inserted)  # Owner removed.
    assert not transfers(before, heading + inserted + before)  # Owner keeps the block.
    assert not transfers(before + heading + "fn another_profile() {}\n", heading + inserted + owner)


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("base", nargs="?")
    parser.add_argument("head", nargs="?", default="HEAD")
    parser.add_argument("--self-test", action="store_true")
    args = parser.parse_args()
    if args.self_test:
        self_test()
        return 0
    if args.base is None:
        parser.error("a base revision is required")
    return check(args.base, args.head)


if __name__ == "__main__":
    raise SystemExit(main())
