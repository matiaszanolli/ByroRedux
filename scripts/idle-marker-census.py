#!/usr/bin/env python3
"""List the IDLE clips each GetFurnitureMarkerID value selects (FO3 / FNV masters).

Evidence for AIP-SEAT-002 and AIP-SEAT-005 in
docs/prd/ai-packages-completion.md. Reads plugin records only.

An IDLE's marker test is the GetFurnitureMarkerID conditions on it and on its
ANAM parents. Each output line is that test followed by the clips under it
(a path with no .kf is a folder node of the idle tree). Every plugin is read on
its own, so a DLC idle parented to a base-master idle shows its own tests only.

    python3 scripts/idle-marker-census.py [--full] <plugin.esm>...
"""
import argparse
import struct
import zlib
from collections import defaultdict

GET_FURNITURE_MARKER_ID = 160
COMPRESSED = 0x00040000
OPERATORS = ["==", "!=", ">", ">=", "<", "<="]
HUMAN_IDLES = "characters\\_male\\idleanims\\"
SHOWN = 5


def idle_records(data, header):
    """Yield (form_id, body) for every IDLE record, walking into GRUPs."""
    pos = 0
    while pos + header <= len(data):
        kind = data[pos : pos + 4]
        size = struct.unpack_from("<I", data, pos + 4)[0]
        if kind == b"GRUP":
            pos += header
            continue
        flags, form_id = struct.unpack_from("<II", data, pos + 8)
        body = data[pos + header : pos + header + size]
        pos += header + size
        if kind != b"IDLE":
            continue
        if flags & COMPRESSED:
            body = zlib.decompress(body[4:])
        yield form_id, body


def subrecords(body):
    pos = 0
    while pos + 6 <= len(body):
        kind = body[pos : pos + 4]
        size = struct.unpack_from("<H", body, pos + 4)[0]
        yield kind, body[pos + 6 : pos + 6 + size]
        pos += 6 + size


def read_idles(path):
    with open(path, "rb") as plugin:
        data = plugin.read()
    if data[24:28] != b"HEDR":
        raise SystemExit(f"{path}: not a 24-byte-header (FO3 / FNV) plugin")
    idles = {}
    for form_id, body in idle_records(data, 24):
        idle = {"model": "", "tests": [], "parent": 0}
        for kind, value in subrecords(body):
            if kind == b"MODL":
                idle["model"] = value.rstrip(b"\0").decode("latin-1").lower()
            elif kind == b"CTDA":
                flags = value[0]
                compare = struct.unpack_from("<f", value, 4)[0]
                if struct.unpack_from("<H", value, 8)[0] == GET_FURNITURE_MARKER_ID:
                    joined = " or" if flags & 1 else ""
                    idle["tests"].append(f"{OPERATORS[flags >> 5]}{int(compare)}{joined}")
            elif kind == b"ANAM":
                idle["parent"] = struct.unpack_from("<I", value, 0)[0]
        idles[form_id] = idle
    return idles


def marker_test(idles, form_id):
    """The marker conditions of an idle and its parents, outermost first."""
    chain = []
    while form_id in idles and form_id not in chain:
        chain.append(form_id)
        form_id = idles[form_id]["parent"]
    return " ".join(test for node in reversed(chain) for test in idles[node]["tests"])


def main():
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument("--full", action="store_true", help="list every clip")
    parser.add_argument("plugins", nargs="+")
    args = parser.parse_args()

    for path in args.plugins:
        idles = read_idles(path)
        clips_by_test = defaultdict(set)
        for form_id, idle in idles.items():
            test = marker_test(idles, form_id)
            if idle["model"] and test:
                clips_by_test[test].add(idle["model"].removeprefix(HUMAN_IDLES))
        print(f"{path.rsplit('/', 1)[-1]}: {len(idles)} IDLE records")
        for test in sorted(clips_by_test):
            clips = sorted(clips_by_test[test])
            shown = clips if args.full else clips[:SHOWN]
            more = f" (+{len(clips) - len(shown)})" if len(clips) > len(shown) else ""
            print(f"  [{test}] {', '.join(shown)}{more}")


if __name__ == "__main__":
    main()
