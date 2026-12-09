#!/usr/bin/env python3
"""M-LIGHT content gate A11 (docs/prd/reference-lighting.md RLT-CNT-001..003).

Compares a scene's linear capture with the anchor captured at the current
phase's entry (scripts/m-light-baselines.sh writes both seeds of it), on a
fixed 32 x 32-pixel tile grid, including partial tiles at the image edge.
Per tile it measures the mean change of linear
luminance relative to the anchor tile's mean, and the 95th percentile of the
per-pixel relative change inside the tile, so a brightening and a darkening
in one region cannot cancel.

The capture is compared with the anchor of its own sampling seed (`--seed`,
the `--rt-test-seed-offset` it ran with; default 0), so a seed difference is
never measured as content change: the floor below already holds it.

A tile passes when both changes are within the scene's tolerance — that
tile's two-capture floor (the other seed's anchor against this one) plus the per-scene
margin from the anchor manifest — or when it lies inside a declared region
(RLT-CNT-002) and changed in the declared direction by no more than the
declared size plus its tolerance. A declared region that did not change is
reported, not failed.

Before comparing, it refuses a capture whose `render.texture_streaming` value
differs from its anchor's (RLT-CNT-005), and reports both values. Each value is
read from the `manifest.txt` beside the file (scripts/m-light/streaming.py; the
baselines runner writes it); a capture or anchor directory that records none is
refused too, since it cannot be checked.

It also refuses a capture whose recorded frame window (the renderer frames it ran)
differs from its anchor's: the sampling seed follows the frame counter, so such a
pair ran other seeds. A side recorded before the window was is compared, and the
summary says its frames were unchecked.

Declaration file (TSV, one entry per line, `#` comments):
    scene  tiles  direction  expected  tolerance  note
where `tiles` is `x0-x1,y0-y1` in tile indices (inclusive), `direction` is
`brighter` or `darker`, and `expected` / `tolerance` are relative luminance
changes (0.05 = 5 %).

    content.py compare --anchors DIR --capture FILE --scene NAME \\
        [--seed 0|1] [--declarations FILE] [--margin 0.01]
"""

from __future__ import annotations

import argparse
import re
import sys
from dataclasses import dataclass
from pathlib import Path

import numpy as np
import mitsuba as mi

sys.path.insert(0, str(Path(__file__).resolve().parent))  # run with -I, which drops the script's dir
import streaming  # noqa: E402

LUMA = np.array([0.2126, 0.7152, 0.0722])
TILE = 32
DARK = 1e-4  # tiles darker than this mean luminance are skipped (sky, voids)


@dataclass
class Declaration:
    scene: str
    x0: int
    x1: int
    y0: int
    y1: int
    direction: str
    expected: float
    tolerance: float
    note: str

    def covers(self, tx: int, ty: int) -> bool:
        return self.x0 <= tx <= self.x1 and self.y0 <= ty <= self.y1


def load_declarations(path: Path | None, scene: str) -> list[Declaration]:
    if path is None:
        return []
    out = []
    for raw in path.read_text().splitlines():
        line = raw.split("#", 1)[0].strip()
        if not line:
            continue
        fields = line.split("\t")
        if len(fields) < 5:
            raise SystemExit(f"content: malformed declaration line: {raw!r}")
        if fields[0] != scene:
            continue
        xs, ys = fields[1].split(",")
        x0, x1 = (int(v) for v in xs.split("-"))
        y0, y1 = (int(v) for v in ys.split("-"))
        if fields[2] not in ("brighter", "darker"):
            raise SystemExit(f"content: direction must be brighter or darker: {raw!r}")
        out.append(Declaration(fields[0], x0, x1, y0, y1, fields[2], float(fields[3]), float(fields[4]),
                               fields[5] if len(fields) > 5 else ""))
    return out


def luminance(path: Path) -> np.ndarray:
    return np.array(mi.Bitmap(str(path)), dtype=np.float64)[..., :3] @ LUMA


def tile_changes(capture: np.ndarray, anchor: np.ndarray):
    """Yield (tx, ty, anchor_mean, mean_change, p95_change) per tile."""
    h, w = anchor.shape
    for ty, y in enumerate(range(0, h, TILE)):
        for tx, x in enumerate(range(0, w, TILE)):
            a = anchor[y:y + TILE, x:x + TILE]
            c = capture[y:y + TILE, x:x + TILE]
            base = float(a.mean())
            if base < DARK:
                continue
            mean_change = (float(c.mean()) - base) / base
            per_pixel = (c - a) / base
            p95 = float(np.percentile(np.abs(per_pixel), 95))
            yield tx, ty, base, mean_change, p95


def streaming_refusal(anchors: Path, capture: Path) -> str | None:
    """Why the capture may not be compared with its anchors (RLT-CNT-005), or None."""
    values = {"anchor": streaming.recorded(anchors), "capture": streaming.recorded(capture.parent)}
    for name, directory in (("anchor", anchors), ("capture", capture.parent)):
        if values[name] is None:
            return (f"the {name} records no {streaming.KEY} ({directory / streaming.MANIFEST}); "
                    f"write the value it was taken with there as `{streaming.KEY}=<value>`")
    if values["anchor"] != values["capture"]:
        return (f"the capture ran with {streaming.KEY}={values['capture']} and its anchor with "
                f"{streaming.KEY}={values['anchor']}")
    return None


def frame_check(anchors: Path, capture: Path, anchor_name: str) -> tuple[str | None, str]:
    """(refusal or None, note) for the capture's frame window against its anchor's.

    The sampling seed is the renderer's frame counter, so a capture that ran
    over other frames ran other seeds, and its difference from the anchor is not
    content change. A side that records no window (taken before the record) is
    reported unchecked, not refused.
    """
    anchor_window = streaming.recorded(anchors, streaming.frames_key(Path(anchor_name)))
    capture_window = streaming.recorded(capture.parent, streaming.frames_key(capture))
    if anchor_window is None or capture_window is None:
        missing = " and ".join(name for name, w in (("anchor", anchor_window), ("capture", capture_window))
                               if w is None)
        return None, f"frames unchecked ({missing} records none)"
    if anchor_window != capture_window:
        return (f"the capture ran renderer frames {capture_window} and its anchor {anchor_window}, so they "
                f"used other seeds; rerun the capture so both settle on the same frames"), ""
    return None, f"frames {capture_window}"


SEEDS = (0, 1)


def seed_refusal(capture: Path, seed: int) -> str | None:
    """Why `capture` may not stand for seed `seed`, or None. A file named like an
    anchor (`<scene>_s<n>.exr`) says its own seed; any other name says nothing."""
    named = re.search(r"_s(\d+)\.exr$", capture.name)
    if named and int(named.group(1)) != seed:
        return (f"{capture.name} is a seed {named.group(1)} capture; pass --seed {named.group(1)} "
                f"so it is compared with the anchor of the same seed")
    return None


def compare(args: argparse.Namespace) -> int:
    why = streaming_refusal(args.anchors, args.capture)
    if why:
        print(f"content: {args.scene}: refused: {why} (RLT-CNT-005)")
        return 2
    seed = getattr(args, "seed", 0)
    if seed not in SEEDS:
        raise SystemExit(f"content: --seed must be one of {SEEDS}, not {seed}")
    why = seed_refusal(args.capture, seed)
    if why:
        print(f"content: {args.scene}: refused: {why}")
        return 2
    why, frames_note = frame_check(args.anchors, args.capture, f"{args.scene}_s{seed}.exr")
    if why:
        print(f"content: {args.scene}: refused: {why}")
        return 2
    # The anchor of the capture's own seed; the other seed's anchor sets the floor.
    anchor = luminance(args.anchors / f"{args.scene}_s{seed}.exr")
    anchor_b = luminance(args.anchors / f"{args.scene}_s{1 - seed}.exr")
    capture = luminance(args.capture)
    if anchor_b.shape != anchor.shape:
        raise SystemExit(f"content: anchor resolutions differ: {anchor.shape} and {anchor_b.shape}")
    if capture.shape != anchor.shape:
        raise SystemExit(f"content: capture {capture.shape} and anchor {anchor.shape} differ in size")
    floors = {(tx, ty): (abs(m), p) for tx, ty, _, m, p in tile_changes(anchor_b, anchor)}
    declarations = load_declarations(args.declarations, args.scene)
    seen_declared = {id(d): False for d in declarations}
    failures = []
    tiles = 0
    for tx, ty, _, mean_change, p95 in tile_changes(capture, anchor):
        tiles += 1
        floor_mean, floor_p95 = floors.get((tx, ty), (0.0, 0.0))
        tol_mean = floor_mean + args.margin
        tol_p95 = floor_p95 + args.margin
        if abs(mean_change) <= tol_mean and p95 <= tol_p95:
            continue
        covering = [d for d in declarations if d.covers(tx, ty)]
        ok = False
        for d in covering:
            sign = 1.0 if d.direction == "brighter" else -1.0
            allowance = d.expected + d.tolerance
            if (sign * mean_change > 0 and abs(mean_change) <= allowance + tol_mean
                    and p95 <= allowance + tol_p95):
                ok = True
                seen_declared[id(d)] = True
        if not ok:
            failures.append((tx, ty, mean_change, p95, tol_mean, tol_p95))
    print(f"content: {args.scene}: {tiles} tiles, {len(failures)} outside tolerance and declarations "
          f"(seed {seed}, margin {args.margin}, tile {TILE}, "
          f"{streaming.KEY} {streaming.recorded(args.anchors)}, {frames_note})")
    for tx, ty, m, p, tm, tp in failures[:40]:
        print(f"  FAIL tile ({tx},{ty}): mean {m:+.4f} (tol {tm:.4f}), p95 {p:.4f} (tol {tp:.4f})")
    for d in declarations:
        if not seen_declared[id(d)]:
            print(f"  REPORT declared {d.direction} {d.expected:+.3f} on tiles "
                  f"{d.x0}-{d.x1},{d.y0}-{d.y1} did not appear ({d.note})")
    return 1 if failures else 0


def main() -> int:
    parser = argparse.ArgumentParser(description=(__doc__ or "").split("\n\n")[0])
    sub = parser.add_subparsers(dest="command", required=True)
    cmp = sub.add_parser("compare")
    cmp.add_argument("--anchors", type=Path, required=True)
    cmp.add_argument("--capture", type=Path, required=True)
    cmp.add_argument("--scene", required=True)
    cmp.add_argument("--seed", type=int, default=0,
                     help="the capture's --rt-test-seed-offset; it is compared with that seed's anchor")
    cmp.add_argument("--declarations", type=Path)
    cmp.add_argument("--margin", type=float, default=0.01,
                     help="per-scene margin over the two-capture floor (RLT-CNT-001)")
    args = parser.parse_args()
    mi.set_variant("scalar_rgb")
    return compare(args)


if __name__ == "__main__":
    sys.exit(main())
