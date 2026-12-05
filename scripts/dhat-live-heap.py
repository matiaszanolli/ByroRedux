#!/usr/bin/env python3
"""Live heap by engine call site from a `dhat-heap.json` (Memory Residency MRS-TEL-003).

A `dhat-heap` build writes its profile at bench-hold (MRS-TEL-005), so each
program point's `eb` (bytes live when the profile was written) is the loaded
scene's live heap at that site. This charges every site to the innermost frame
in this repository's sources, the engine code that asked for the memory however
deep the allocation sits in std or a dependency, and prints the totals by source
file and by function. A site with no such frame is charged to its innermost
non-allocator frame and marked `(external)`.

dhat keeps only the last three components of a frame's path
(`esm/cell/walkers.rs`), so a frame counts as the repository's when that suffix
is the suffix of a `.rs` file under the repository root and of nothing in std.

Usage: scripts/dhat-live-heap.py <dhat-heap.json> [--top N] [--match REGEX]
                                 [--root DIR]

--match keeps only rows whose file or function matches. The build needs line
tables (`CARGO_PROFILE_RELEASE_DEBUG=line-tables-only`) or frames have no files.
"""

import argparse
import json
import os
import re
import sys
from collections import defaultdict

# "0x55d…: fn (a/b/c.rs:12:5)"
FRAME = re.compile(r"^(?:0x[0-9a-f]+: )?(?P<fn>.*) \((?P<file>[^()]*?):(?P<line>\d+):\d+\)$")
# The allocator itself: dhat, the `#[global_allocator]` shim and std's entry points.
ALLOCATOR_FN = re.compile(r"^(__rust_|__rg_|alloc$|alloc_zeroed|realloc|dealloc)")
# std's own sources (`alloc/src/…`, `core/src/…`, and alloc's `src/vec/…` once trimmed).
STD_PREFIX = re.compile(r"^(alloc|core|std)/src/|^src/(raw_vec|vec|collections|alloc|boxed|string|slice|sync|rc)\b")


def repo_suffixes(root):
    """Last-three-component suffix of every `.rs` under `root`, to its repo path."""
    suffixes = {}
    for top in ("byroredux", "crates", "tools"):
        for dirpath, dirnames, filenames in os.walk(os.path.join(root, top)):
            dirnames[:] = [d for d in dirnames if d not in ("target", ".git")]
            for name in filenames:
                if name.endswith(".rs"):
                    rel = os.path.relpath(os.path.join(dirpath, name), root)
                    suffix = "/".join(rel.split(os.sep)[-3:])
                    suffixes.setdefault(suffix, rel)
    return suffixes


def parse_frame(text):
    match = FRAME.match(text)
    if not match:
        return text, None, 0
    return match.group("fn"), match.group("file"), int(match.group("line"))


def charge(frames, suffixes):
    """(repo file, line, function, inside) a program point is charged to."""
    fallback = None
    for text in frames:
        fn, file, line = parse_frame(text)
        if fn == "[root]" or ALLOCATOR_FN.match(fn) or file is None:
            continue
        if not STD_PREFIX.match(file) and file in suffixes:
            return suffixes[file], line, fn, True
        if fallback is None and not STD_PREFIX.match(file) and not file.startswith("dhat-"):
            fallback = (file, line, fn, False)
    return fallback or ("[std]", 0, "[std]", False)


def mib(n):
    return n / (1 << 20)


def main():
    parser = argparse.ArgumentParser(description="Live heap by engine call site from a dhat-heap.json")
    parser.add_argument("profile")
    parser.add_argument("--top", type=int, default=40)
    parser.add_argument("--match")
    parser.add_argument("--root", default=os.path.dirname(os.path.dirname(os.path.abspath(__file__))))
    args = parser.parse_args()

    with open(args.profile, encoding="utf-8") as f:
        data = json.load(f)
    ftbl = data["ftbl"]
    suffixes = repo_suffixes(args.root)
    pattern = re.compile(args.match) if args.match else None

    total = 0
    external = 0
    sites = 0
    by_file = defaultdict(int)
    by_fn = defaultdict(lambda: {"eb": 0, "ebk": 0, "line": 0})
    for pp in data["pps"]:
        eb = pp.get("eb", 0)
        if not eb:
            continue
        sites += 1
        total += eb
        file, line, fn, inside = charge([ftbl[i] for i in pp["fs"]], suffixes)
        if not inside:
            external += eb
            file += " (external)"
        by_file[file] += eb
        row = by_fn[(file, fn)]
        row["eb"] += eb
        row["ebk"] += pp.get("ebk", 0)
        row["line"] = row["line"] or line

    def wanted(*names):
        return pattern is None or any(pattern.search(n) for n in names)

    print(f"live heap at profile write: {mib(total):.1f} MiB in {sites} sites"
          f" ({mib(external):.1f} MiB with no repository frame)")
    print("\nby file:")
    for file, eb in sorted(by_file.items(), key=lambda kv: kv[1], reverse=True)[: args.top]:
        if wanted(file):
            print(f"{mib(eb):10.1f} MiB  {eb / total:6.1%}  {file}")
    print("\nby function:")
    rows = sorted(by_fn.items(), key=lambda kv: kv[1]["eb"], reverse=True)[: args.top]
    for (file, fn), row in rows:
        if wanted(file, fn):
            print(f"{mib(row['eb']):10.1f} MiB  {row['ebk']:9d} blocks  {fn}  [{file}:{row['line']}]")
    return 0


if __name__ == "__main__":
    sys.exit(main())
