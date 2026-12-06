#!/usr/bin/env python3
"""Phase 0 measurement for HAIR-SHD-004 (#7774): how many alpha-sensitive layers a shadow ray
walks through inside hair on the Wave 1 close-ups, against MAX_ALPHA_SKIP_LAYERS (8).

    python3 scripts/hair-layer-depth.py capture fnv --binary <instrumented engine>
    python3 scripts/hair-layer-depth.py report fnv skyrim_se

The engine needs the throwaway probe `docs/data/hair-baseline/hair-layer-depth-probe.patch`
(apply it to `crates/renderer/shaders/triangle.frag`, rebuild both SPIR-V files as
`scripts/check-shader-artifacts.sh` does). It is a measurement tool and is never committed to the
shader: with it, the `shadow_visibility` debug view writes, for every hair pixel (the painted
emissive mask of `hair-baseline.py`):

    red   = covered hair cards crossed on the ray to the ReSTIR-selected light (255: no light)
    green = every alpha-sensitive hit on that ray, covered or a cutout hole: the quantity the
            8-layer budget limits
    blue  = 16 + the same total for a cosine-hemisphere ray of 0.25 m, scaled by 4/255

Each value is a linear count scaled to 0..1 and then sRGB-encoded by the swapchain, so the reader
decodes it back and drops any pixel whose decoded value is not an integer (TAA edge blends).
The ray direction and the selected light change every frame, so many captures sample the
distribution; the camera and the world are held still.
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

BUDGET = 8  # MAX_ALPHA_SKIP_LAYERS
DATA = REPO / "docs" / "data" / "hair-baseline"
MAX_COUNT = 31
INTEGER_TOLERANCE = 0.15


def decode(channel, scale):
    """sRGB-encoded 8-bit channel -> (count, is_integer)."""
    c = channel.astype(np.float32) / 255.0
    linear = np.where(c <= 0.04045, c / 12.92, ((c + 0.055) / 1.055) ** 2.4)
    value = linear * 255.0 / scale
    return np.rint(value).astype(np.int32), np.abs(value - np.rint(value)) < INTEGER_TOLERANCE


def read(path):
    rgb = np.asarray(Image.open(path).convert("RGB"))
    light_covered, ok_r = decode(rgb[..., 0], 8.0)
    light_steps, ok_g = decode(rgb[..., 1], 8.0)
    hemi_raw, ok_b = decode(rgb[..., 2], 4.0)
    hemi_steps = hemi_raw - 16
    no_light = rgb[..., 0] == 255
    hair = (rgb[..., 2] > 0) & ok_b & (hemi_steps >= 0) & (hemi_steps <= MAX_COUNT)
    light_ok = hair & ~no_light & ok_r & ok_g
    return hair, light_ok, light_covered, light_steps, hemi_steps, no_light


def histogram(values):
    counts = np.bincount(np.clip(values, 0, MAX_COUNT), minlength=MAX_COUNT + 1)
    return counts.tolist()


def capture(args):
    out = Path(args.output) / "layer-depth" / args.game
    out.mkdir(parents=True, exist_ok=True)
    result = {"game": args.game, "samples": args.samples, "views": {}}
    with Engine(REPO, hb.engine_args(args.game), out / "engine.log", args.timeout,
                env=hb.FROZEN, binary=args.binary) as engine:
        hb.warm_up(engine, args.warmup)
        hair = hb.hair_entities(engine, args.game)
        for entity in hair:
            for field in ("color", "diffuse_color", "emissive_color"):
                engine.eval(f"mat.set {entity} {field} {hb.MASK_COLOUR}")
            engine.eval(f"mat.set {entity} emissive_mult {hb.MASK_EMISSIVE}")
        engine.eval("render.debug shadow_visibility")
        for view in hb.POSES[args.game]["views"]:
            hb.place(engine, args.game, view)
            engine.settle(args.settle)
            hemi, light_steps, light_cov = [], [], []
            hemi_max = light_max = seen = None
            no_light_pixels = valid = 0
            for sample in range(args.samples):
                engine.settle(2)
                path = out / f"{view}.png"
                engine.screenshot(path)
                mask, light_ok, covered, steps, hsteps, no_light = read(path)
                if hemi_max is None:
                    hemi_max = np.zeros(mask.shape, np.int32)
                    light_max = np.zeros(mask.shape, np.int32)
                    seen = np.zeros(mask.shape, bool)
                hemi.append(hsteps[mask])
                light_steps.append(steps[light_ok])
                light_cov.append(covered[light_ok])
                hemi_max = np.where(mask, np.maximum(hemi_max, hsteps), hemi_max)
                light_max = np.where(light_ok, np.maximum(light_max, steps), light_max)
                seen |= mask
                valid += int(mask.sum())
                no_light_pixels += int((mask & no_light).sum())
            hemi = np.concatenate(hemi)
            light_steps = np.concatenate(light_steps)
            light_cov = np.concatenate(light_cov)
            result["views"][view] = {
                "hair_pixels": int(seen.sum()),
                "pixel_samples": valid,
                "no_light_samples": no_light_pixels,
                "hemisphere_steps": histogram(hemi),
                "light_steps": histogram(light_steps),
                "light_covered": histogram(light_cov),
                "worst_pixel_hemisphere": histogram(hemi_max[seen]),
                "worst_pixel_light": histogram(light_max[seen]),
            }
            (out / f"{view}.png").unlink()
            print(f"{args.game} {view}: {int(seen.sum())} hair pixels, {valid} samples")
    (DATA / args.game).mkdir(parents=True, exist_ok=True)
    (DATA / args.game / "layer-depth.json").write_text(json.dumps(result, indent=1) + "\n")


def share(hist, lo):
    total = sum(hist)
    return 100.0 * sum(hist[lo:]) / total if total else float("nan")


def quantile(hist, q):
    total = sum(hist)
    if not total:
        return float("nan")
    target, seen = q * total, 0
    for value, count in enumerate(hist):
        seen += count
        if seen >= target:
            return value
    return len(hist) - 1


def top(hist):
    return max((i for i, c in enumerate(hist) if c), default=0)


def report(args):
    print(f"{'game':10} {'view':8} {'ray':10} {'px':>6} {'samples':>9} {'mean':>5} {'p50':>3} {'p99':>3} "
          f"{'max':>3} {'>=4 %':>6} {'>=8 %':>6}  worst-pixel max / px >= 8")
    for game in args.games:
        data = json.loads((DATA / game / "layer-depth.json").read_text())
        for view, v in data["views"].items():
            rows = (("light", "light_steps", "worst_pixel_light"),
                    ("hemisphere", "hemisphere_steps", "worst_pixel_hemisphere"),
                    ("covered", "light_covered", None))
            for name, key, worst in rows:
                h = v[key]
                n = sum(h)
                mean = sum(i * c for i, c in enumerate(h)) / n if n else float("nan")
                tail = f"{top(v[worst])} / {sum(v[worst][BUDGET:])}" if worst else ""
                print(f"{game:10} {view:8} {name:10} {v['hair_pixels']:6d} {n:9d} {mean:5.2f} "
                      f"{quantile(h, .5):3.0f} {quantile(h, .99):3.0f} {top(h):3d} {share(h, 4):6.2f} "
                      f"{share(h, BUDGET):6.2f}  {tail}")


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    sub = parser.add_subparsers(dest="command", required=True)
    cap = sub.add_parser("capture")
    cap.add_argument("game", choices=sorted(hb.POSES))
    cap.add_argument("--binary", type=Path, required=True, help="engine built with the probe patch")
    cap.add_argument("--output", default=str(REPO / "target/hair-baseline"))
    cap.add_argument("--timeout", type=int, default=900)
    cap.add_argument("--samples", type=int, default=48)
    cap.add_argument("--settle", type=int, default=60)
    cap.add_argument("--warmup", type=int, default=400)
    rep = sub.add_parser("report")
    rep.add_argument("games", nargs="+", choices=sorted(hb.POSES))
    args = parser.parse_args()
    {"capture": capture, "report": report}[args.command](args)


if __name__ == "__main__":
    main()
