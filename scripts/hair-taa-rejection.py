#!/usr/bin/env python3
"""Phase 0 measurement for HAIR-TMP-003 (#7774): how often TAA discards its history on hair, and why.

    python3 scripts/hair-taa-rejection.py capture fnv --binary <probe engine>
    python3 scripts/hair-taa-rejection.py report fnv skyrim_se

The engine needs the throwaway probe `docs/data/hair-baseline/hair-taa-rejection-probe.patch` (apply it
to `crates/renderer/shaders/taa.comp` in a scratch worktree, rebuild `taa.comp.spv` with
`glslangValidator -V -I crates/renderer/shaders`) and starts with `--rt-test-taa-gamma 7`, which the probe
reads as "write the decision, not the colour". The decision, per pixel, is the code of `taa.comp`'s own
branches, written as three colour bits (red = 1, green = 2, blue = 4):

    1 history used, the reprojected pixel is the same surface
    2 history used, found only in the 3x3 neighbourhood of the reprojected pixel
    3 rejected: no pixel of that neighbourhood carries this mesh ID (the mesh-ID rejection)
    4 rejected: the current fragment is alpha-blended (mesh-ID bit 31, "no history")
    5 rejected: reactive mask at 1, off-screen, or sky
    6 rejected: the previous frame's pixel is a blended fragment (its mesh ID carries bit 31)
    7 rejected: the mesh ID matched but the normals differ by more than 0.85

Only hair pixels are written (painted emissive green, found in the TAA input as green excess
`g - (r + b) / 2 > 0.2`, which selects 18,824 pixels on the New Vegas profile view where the baselines'
diff mask has 19,000); the rest is black. A frame's `1..7` pixels are the hair set of that frame. Pixels
the plain (unpainted) run already shows are interface and are dropped.
"""

import argparse
import importlib.util
import json
import sys
from pathlib import Path

import numpy as np
from PIL import Image

REPO = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(REPO / "scripts"))
from byro_debug import Engine  # noqa: E402

spec = importlib.util.spec_from_file_location("hair_baseline", REPO / "scripts" / "hair-baseline.py")
hb = importlib.util.module_from_spec(spec)
spec.loader.exec_module(hb)

DATA = REPO / "docs" / "data" / "hair-baseline"
PROBE_GAMMA = "7"
BIT_ON = 128
NAMES = {
    1: "history used",
    2: "history used (3x3 rescue)",
    3: "rejected: mesh ID",
    4: "rejected: blended now",
    5: "rejected: reactive/edge/sky",
    6: "rejected: blended before",
    7: "rejected: normal",
}


def decode(path):
    rgb = np.asarray(Image.open(path).convert("RGB"))
    return ((rgb[..., 0] > BIT_ON).astype(np.int8)
            | ((rgb[..., 1] > BIT_ON).astype(np.int8) << 1)
            | ((rgb[..., 2] > BIT_ON).astype(np.int8) << 2))


def edge_of(hair):
    """Hair pixels with a 4-neighbour that is not hair."""
    pad = np.pad(hair, 1, constant_values=False)
    inner = pad[:-2, 1:-1] & pad[2:, 1:-1] & pad[1:-1, :-2] & pad[1:-1, 2:]
    return hair & ~inner


def capture(args):
    out = Path(args.output) / "taa-rejection" / args.game
    out.mkdir(parents=True, exist_ok=True)
    result = {"game": args.game, "frames": args.frames, "views": {}}
    with Engine(REPO, hb.engine_args(args.game) + ["--rt-test-taa-gamma", PROBE_GAMMA],
                out / "engine.log", args.timeout, env=hb.FROZEN, binary=args.binary) as engine:
        hb.warm_up(engine, args.warmup)
        hair = hb.hair_entities(engine, args.game)
        stray = {}
        for view in hb.POSES[args.game]["views"]:
            hb.place(engine, args.game, view)
            engine.settle(args.settle)
            engine.screenshot(out / f"{view}-plain.png")
            stray[view] = decode(out / f"{view}-plain.png") > 0
            (out / f"{view}-plain.png").unlink()
        for entity in hair:
            for field in ("color", "diffuse_color", "emissive_color"):
                engine.eval(f"mat.set {entity} {field} {hb.MASK_COLOUR}")
            engine.eval(f"mat.set {entity} emissive_mult {hb.MASK_EMISSIVE}")
        for view in hb.POSES[args.game]["views"]:
            hb.place(engine, args.game, view)
            engine.settle(args.settle)
            totals = {"all": np.zeros(8, np.int64), "edge": np.zeros(8, np.int64),
                      "interior": np.zeros(8, np.int64)}
            pixels = []
            for _ in range(args.frames):
                engine.settle(1)
                path = out / f"{view}.png"
                engine.screenshot(path)
                code = decode(path)
                code[stray[view]] = 0
                is_hair = code > 0
                edge = edge_of(is_hair)
                for name, selection in (("all", is_hair), ("edge", edge), ("interior", is_hair & ~edge)):
                    totals[name] += np.bincount(code[selection], minlength=8)
                pixels.append(int(is_hair.sum()))
            (out / f"{view}.png").unlink()
            result["views"][view] = {
                "stray_pixels": int(stray[view].sum()),
                "hair_pixels_mean": float(np.mean(pixels)),
                "codes": {name: counts.tolist() for name, counts in totals.items()},
            }
            print(f"{args.game} {view}: {np.mean(pixels):.0f} hair pixels a frame over {args.frames} frames")
    (DATA / args.game).mkdir(parents=True, exist_ok=True)
    (DATA / args.game / "taa-rejection.json").write_text(json.dumps(result, indent=1) + "\n")


def report(args):
    header = "".join(f"{code:>7}" for code in NAMES)
    print("share of hair pixel-frames by TAA decision (%); codes: "
          + "; ".join(f"{c} {n}" for c, n in NAMES.items()))
    print(f"{'game':10} {'view':8} {'set':9} {'px/frame':>9}{header}   history used %")
    for game in args.games:
        data = json.loads((DATA / game / "taa-rejection.json").read_text())
        for view, v in data["views"].items():
            for name in ("all", "edge", "interior"):
                counts = v["codes"][name]
                total = sum(counts)
                if not total:
                    continue
                cells = "".join(f"{100.0 * counts[c] / total:7.2f}" for c in NAMES)
                used = 100.0 * (counts[1] + counts[2]) / total
                print(f"{game:10} {view:8} {name:9} {total / data['frames']:9.0f}{cells}   {used:6.2f}")


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    sub = parser.add_subparsers(dest="command", required=True)
    cap = sub.add_parser("capture")
    cap.add_argument("game", choices=sorted(hb.POSES))
    cap.add_argument("--binary", type=Path, required=True, help="engine built with the probe patch")
    cap.add_argument("--output", default=str(REPO / "target/hair-baseline"))
    cap.add_argument("--timeout", type=int, default=900)
    cap.add_argument("--frames", type=int, default=48)
    cap.add_argument("--settle", type=int, default=60)
    cap.add_argument("--warmup", type=int, default=400)
    rep = sub.add_parser("report")
    rep.add_argument("games", nargs="+", choices=sorted(hb.POSES))
    args = parser.parse_args()
    {"capture": capture, "report": report}[args.command](args)


if __name__ == "__main__":
    main()
