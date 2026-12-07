#!/usr/bin/env python3
"""Baselines and captures of PRD hair-shading (A6, A7, A8, A14; docs/engine/hair-shading.md).

Run after a release build, under `env -u WAYLAND_DISPLAY -u XDG_SESSION_TYPE xvfb-run -a`
when headless. Each game has one hair close-up: a named actor in a bench-of-record scene and a
camera orbiting the head at three angles. The poses are fixed in POSES, so a run before and a
run after the feature see the same pixels.

  captures <game>   A6: the close-up pairs (final and debug views) and the hair materials.
                    `material_lobe` and `hair_tangent` show the hair class beside each final
                    (HAIR-OBS-005).
  classmask <game>  Checks the engine's hair class against the painted mask the baselines use.
  temporal <game>   A7: per-pixel temporal luminance spread of the hair pixels over a still
                    camera, TAA or FSR; the hair pixels are found by painting the hair
                    materials a colour no scene uses and diffing (the hair class does not
                    exist before the feature).
  pan <game>        HAIR-TMP-004: hair pixels 1 to 16 frames after a 5 degree camera turn against the
                    same view held still.
  cost <game>       A8: `--bench-frames` runs at the pinned pose, ray tier pinned, alternating
                    binaries when --control is given. `--views crowd` is A14: the same method on
                    the game's many-actor scene, with the world frozen (walking NPCs made the
                    runs of one binary differ by several milliseconds).

Needs numpy and Pillow for `temporal`. Output goes under --output (default target/hair-baseline).
"""

import argparse
import json
import math
import os
from pathlib import Path
import re
import statistics
import subprocess
import sys
import tempfile

sys.path.insert(0, str(Path(__file__).resolve().parent))
from byro_debug import Engine  # noqa: E402

REPO = Path(__file__).resolve().parents[1]

# `head` is the middle of the head in the scene; `views` maps a name to the orbit yaw (degrees):
# the camera sits at head + (sin yaw, 0, cos yaw) * distance and looks along -(sin, cos).
# `hair` names the shapes under the actor that are hair (matched case-insensitively, whole).
# `crowd` is the A14 scene: its own cell, with the camera given directly (position and yaw). Chosen
# among interior cells for the most heads visible from one spot, near and far.
POSES = {
    "fnv": {
        "cell": "GSProspectorSaloonInterior",
        "actor": "gssunnysmiles",
        "head": (235.4, 3565.0, 491.7),
        "distance": 70.0,
        "hair": ("nohat", "hat"),
        "views": {"front": 90, "profile": 0, "back": 270},
        "crowd": {"cell": "TOPSCasino", "camera": (2528.6, 8186.0, -1910.0), "yaw": 210},
    },
    "skyrim_se": {
        "cell": "WhiterunBanneredMare",
        "actor": "hulda",
        "head": (289.8, 152.0, 466.8),
        "distance": 60.0,
        "hair": ("hairfemalenord11", "hairlinefemalenord11"),
        "views": {"back": 90, "profile": 0, "front": 270},
        "crowd": {"cell": "Sovngarde01", "camera": (2798.4, -189.5, -572.2), "yaw": 45},
    },
}
DEBUG_VIEWS = ("final", "direct_only", "shadow_visibility", "material_role", "material_lobe",
               "hair_tangent")
# The `fibre` and `fibre-fallback` colours of the lobe view, linear (triangle.frag).
LOBE_FIBRE = (0.10, 0.85, 0.20)
LOBE_FALLBACK = (0.05, 0.85, 0.85)
UPSCALERS = {"taa": ["--upscaler", "taa"],
             "fsr": ["--upscaler", "fsr3", "--fsr-quality", "quality"]}
# Paint colour for the mask pass: emissive green, far brighter than any scene content.
MASK_COLOUR = "0 1 0"
MASK_EMISSIVE = 4
# Largest channel change, 0..1, between the plain and the painted capture. Measured on the New
# Vegas profile view: the area changing by more than 0.4 is 19.1k pixels at emissive 4 and 19.8k
# at emissive 20 with a threshold of 0.8; below 0.2 the painted glow (bloom) and TAA noise add
# pixels that are not hair.
MASK_OVER = 0.4
# The world is held still (no animation, no AI): the hair must be the only thing that changes.
FROZEN = {"BYROREDUX_FIXED_DT": "0"}


def cell_of(game, view):
    return POSES[game]["crowd"]["cell"] if view == "crowd" else POSES[game]["cell"]


def pose(game, view):
    spec = POSES[game]
    if view == "crowd":
        degrees = spec["crowd"]["yaw"]
        yaw = math.radians(degrees)
        return spec["crowd"]["camera"], (-math.sin(yaw), 0.0, -math.cos(yaw)), degrees
    yaw = math.radians(spec["views"][view])
    x, y, z = spec["head"]
    d = spec["distance"]
    position = (x + math.sin(yaw) * d, y, z + math.cos(yaw) * d)
    forward = (-math.sin(yaw), 0.0, -math.cos(yaw))
    return position, forward, spec["views"][view]


def place(engine, game, view, turn=0.0):
    """The view's pose, with the camera turned `turn` degrees about its own position."""
    (x, y, z), _, yaw = pose(game, view)
    engine.eval(f"cam.pos {x:.3f} {y:.3f} {z:.3f}")
    engine.eval(f"input.look {yaw + turn} 0")


def engine_args(game, upscaler="taa"):
    return ["--game", game, "--cell", POSES[game]["cell"], "--fly", *UPSCALERS[upscaler]]


def warm_up(engine, frames):
    """Past the start-up splash (Skyrim shows one for a few seconds), HUD prompt off."""
    engine.settle(frames)
    engine.eval("hud.off")


def hair_entities(engine, game):
    spec = POSES[game]
    actors = engine.request("list_entities", component="EquipmentSlots")["entities"]
    actor = next((a for a in actors if a["name"].lower() == spec["actor"]), None)
    if actor is None:
        raise RuntimeError(f"actor {spec['actor']} not in {spec['cell']}: {actors}")
    nodes = engine.request("walk_entity", entity=actor["id"], max_depth=40)["nodes"]
    found = [n["id"] for n in nodes
             if (n["name"] or "").lower().split(":")[0] in spec["hair"]
             and (n["has_mesh_handle"] or n["has_skinned_mesh"])]
    if not found:
        raise RuntimeError(f"no hair shape under {spec['actor']}")
    return found


# ---------------------------------------------------------------- A6


def captures(args):
    out = Path(args.output) / "captures" / args.game
    with Engine(REPO, engine_args(args.game), out / "engine.log", args.timeout,
                env=FROZEN, binary=args.binary) as engine:
        warm_up(engine, args.warmup)
        hair = hair_entities(engine, args.game)
        dumps = []
        for entity in hair:
            dumps.append(engine.eval(f"mat.dump {entity}"))
        (out / "hair-materials.txt").write_text("\n\n".join(dumps) + "\n")
        # Every final before any debug view: a debug view disturbs the lighting history, and
        # a final taken right after one is still grainy `--settle` frames later.
        final, debug_views = DEBUG_VIEWS[:1], DEBUG_VIEWS[1:]
        for pass_views in (final, debug_views):
            for view in POSES[args.game]["views"]:
                place(engine, args.game, view)
                for debug in pass_views:
                    engine.eval(f"render.debug {debug}")
                    engine.settle(args.settle)
                    engine.screenshot(out / f"{view}-{debug}.png")
        engine.save_transcript(out / "protocol.json")
    print(f"{args.game}: {len(POSES[args.game]['views']) * len(DEBUG_VIEWS)} captures in {out}")


def classmask(args):
    """Per view: the pixels the lobe view calls hair against the pixels painting the actor's
    hair changes. Class pixels outside the painted set are other actors' hair or a wrong
    class; painted pixels outside the class are thin fringe (the view cuts blended texels
    under the core threshold) or hair the class misses."""
    import numpy as np

    def linear(rgb):
        return np.where(rgb <= 0.04045, rgb / 12.92, ((rgb + 0.055) / 1.055) ** 2.4)

    out = Path(args.output) / "classmask" / args.game
    out.mkdir(parents=True, exist_ok=True)
    views = list(POSES[args.game]["views"])
    rows = []
    with Engine(REPO, engine_args(args.game), out / "engine.log", args.timeout,
                env=FROZEN, binary=args.binary) as engine:
        warm_up(engine, args.warmup)
        hair = hair_entities(engine, args.game)
        engine.eval("render.debug material_lobe")
        classed = {}
        for view in views:
            place(engine, args.game, view)
            engine.settle(args.settle)
            path = out / f"{view}-lobe.png"
            engine.screenshot(path)
            image = linear(load_rgb(path))
            fibre = np.abs(image - LOBE_FIBRE).max(axis=2) < 0.04
            fallback = np.abs(image - LOBE_FALLBACK).max(axis=2) < 0.04
            classed[view] = (fibre, fallback)
        engine.eval("render.debug final")
        painted = hair_masks(engine, args, hair, views, out, "mask")
    for view in views:
        fibre, fallback = classed[view]
        either = fibre | fallback
        paint = painted[view]
        rows.append({"view": view, "painted": int(paint.sum()), "classed": int(either.sum()),
                     "fallback": int(fallback.sum()),
                     "painted_and_classed": int((paint & either).sum())})
        row = rows[-1]
        print(f"{args.game} {view}: painted {row['painted']}, classed {row['classed']} "
              f"(fallback {row['fallback']}), both {row['painted_and_classed']} "
              f"= {row['painted_and_classed'] / max(row['painted'], 1):.1%} of painted, "
              f"{row['painted_and_classed'] / max(row['classed'], 1):.1%} of classed")
    (out / "classmask.json").write_text(json.dumps(rows, indent=1) + "\n")


# ---------------------------------------------------------------- A7


def load_rgb(path):
    import numpy as np
    from PIL import Image
    return np.asarray(Image.open(path).convert("RGB"), dtype=np.float32) / 255.0


def luminance(rgb):
    return rgb[..., 0] * 0.2126 + rgb[..., 1] * 0.7152 + rgb[..., 2] * 0.0722


def hair_masks(engine, args, hair, views, work, tag, turn=0.0):
    """Boolean hair-pixel mask per view. The hair class does not exist before the feature, so
    the hair shapes are painted a very bright emissive green and the capture diffed with one
    taken just before: painting changes no geometry, so no shadow or GI moves (hiding the
    hair does, over most of the head). Leaves the hair painted: call after every unpainted
    capture."""
    import numpy as np

    def grab(view, name):
        place(engine, args.game, view, turn)
        engine.settle(args.settle)
        path = work / f"{tag}-{view}-{name}.png"
        engine.screenshot(path)
        rgb = load_rgb(path)
        path.unlink()
        return rgb

    plain = {view: grab(view, "plain") for view in views}
    for entity in hair:
        for field in ("color", "diffuse_color", "emissive_color"):
            engine.eval(f"mat.set {entity} {field} {MASK_COLOUR}")
        engine.eval(f"mat.set {entity} emissive_mult {MASK_EMISSIVE}")
    return {view: np.abs(plain[view] - grab(view, "painted")).max(axis=2) > MASK_OVER
            for view in views}


def temporal_run(args, upscaler, run, work):
    import numpy as np
    views = list(POSES[args.game]["views"])
    stills = {}
    with Engine(REPO, engine_args(args.game, upscaler), work / f"engine-{upscaler}-{run}.log",
                args.timeout, env=FROZEN, binary=args.binary) as engine:
        warm_up(engine, args.warmup)
        hair = hair_entities(engine, args.game)
        for view in views:
            place(engine, args.game, view)
            engine.settle(args.settle)
            frames = []
            for index in range(args.frames):
                path = work / f"{upscaler}-{run}-{view}-{index:02d}.png"
                engine.screenshot(path)
                frames.append(luminance(load_rgb(path)))
                path.unlink()
            stills[view] = np.stack(frames)
        masks = hair_masks(engine, args, hair, views, work, f"{upscaler}-{run}")
    rows = []
    for view in views:
        stack, mask = stills[view], masks[view]
        spread = stack.std(axis=0)
        step = np.abs(np.diff(stack, axis=0)).mean(axis=0)
        outside = ~mask
        rows.append({
            "game": args.game, "upscaler": upscaler, "run": run, "view": view,
            "frames": args.frames, "hair_pixels": int(mask.sum()),
            "hair_std_mean": float(spread[mask].mean()) if mask.any() else None,
            "hair_std_p95": float(np.percentile(spread[mask], 95)) if mask.any() else None,
            "hair_step_mean": float(step[mask].mean()) if mask.any() else None,
            "scene_std_mean": float(spread[outside].mean()),
            "scene_step_mean": float(step[outside].mean()),
        })
    return rows


PAN_DEGREES = 5.0
PAN_FRAMES = (1, 2, 4, 8, 16)


def pan_run(args, upscaler, run, work):
    """HAIR-TMP-004: turn the camera PAN_DEGREES in place and compare the hair pixels, about
    1, 2, 4, 8 and 16 frames later, with the same view held still. `floor` is the same
    comparison between two stills, the capture's own noise."""
    import numpy as np
    views = list(POSES[args.game]["views"])
    shots = {}
    with Engine(REPO, engine_args(args.game, upscaler), work / f"engine-pan-{upscaler}-{run}.log",
                args.timeout, env=FROZEN, binary=args.binary) as engine:
        warm_up(engine, args.warmup)
        hair = hair_entities(engine, args.game)

        def grab(name):
            path = work / f"pan-{name}.png"
            engine.screenshot(path)
            lum = luminance(load_rgb(path))
            path.unlink()
            return lum

        for view in views:
            place(engine, args.game, view)
            engine.settle(args.settle)
            place(engine, args.game, view, PAN_DEGREES)
            after, last = {}, 0
            for k in PAN_FRAMES:
                engine.settle(k - last - 1)
                after[k], last = grab(f"{view}-{k}"), k
            engine.settle(args.settle)
            shots[view] = (after, grab(f"{view}-still-a"), grab(f"{view}-still-b"))
        masks = hair_masks(engine, args, hair, views, work, f"pan-{upscaler}-{run}", PAN_DEGREES)
    rows = []
    for view in views:
        after, still, again = shots[view]
        mask = masks[view]
        row = {"game": args.game, "upscaler": upscaler, "run": run, "view": view,
               "hair_pixels": int(mask.sum()),
               "floor": float(np.abs(still - again)[mask].mean()) if mask.any() else None}
        for k in PAN_FRAMES:
            row[f"after_{k}"] = float(np.abs(after[k] - still)[mask].mean()) if mask.any() else None
        rows.append(row)
    return rows


def pan(args):
    work = Path(args.output) / "pan" / args.game
    work.mkdir(parents=True, exist_ok=True)
    rows = []
    for upscaler in args.upscalers:
        for run in range(1, args.runs + 1):
            rows += pan_run(args, upscaler, run, work)
    (work / "pan.json").write_text(json.dumps(rows, indent=1) + "\n")
    keys = ["upscaler", "run", "view", "hair_pixels", "floor"] + [f"after_{k}" for k in PAN_FRAMES]
    print("\t".join(keys))
    for row in rows:
        print("\t".join(f"{row[k]:.5f}" if isinstance(row[k], float) else str(row[k]) for k in keys))


def temporal(args):
    work = Path(args.output) / "temporal" / args.game
    work.mkdir(parents=True, exist_ok=True)
    rows = []
    for upscaler in args.upscalers:
        for run in range(1, args.runs + 1):
            rows += temporal_run(args, upscaler, run, work)
    (work / "temporal.json").write_text(json.dumps(rows, indent=1) + "\n")
    keys = ["upscaler", "run", "view", "hair_pixels", "hair_std_mean", "hair_std_p95",
            "hair_step_mean", "scene_std_mean", "scene_step_mean"]
    print("\t".join(keys))
    for row in rows:
        print("\t".join(f"{row[k]:.5f}" if isinstance(row[k], float) else str(row[k]) for k in keys))


# ---------------------------------------------------------------- A8


def gpu_state():
    try:
        out = subprocess.run(["nvidia-smi", "--query-gpu=utilization.gpu,memory.used",
                              "--format=csv,noheader"], capture_output=True, text=True,
                             timeout=20).stdout.strip()
        other = subprocess.run(["nvidia-smi", "--query-compute-apps=name", "--format=csv,noheader"],
                               capture_output=True, text=True, timeout=20).stdout
        return out, sum("byroredux" in line for line in other.splitlines())
    except (OSError, subprocess.SubprocessError):
        return "unavailable", 0


def bench_once(binary, game, view, upscaler, tier, frames, timeout):
    (x, y, z), (fx, fy, fz), _ = pose(game, view)
    command = [str(binary), *engine_args(game, upscaler)[:2], "--cell", cell_of(game, view),
               *UPSCALERS[upscaler], "--camera-pos", f"{x:.3f},{y:.3f},{z:.3f}",
               "--camera-forward", f"{fx:.4f},{fy:.4f},{fz:.4f}", "--bench-frames", str(frames),
               "--rt-test-ray-quality-tier", str(tier)]
    with tempfile.TemporaryDirectory() as settings:
        env = dict(os.environ, RUST_LOG="warn", BYROREDUX_SETTINGS_PATH=f"{settings}/settings.toml")
        env.pop("WAYLAND_DISPLAY", None)
        env.pop("XDG_SESSION_TYPE", None)
        if view == "crowd":
            env.update(FROZEN)
        result = subprocess.run(command, cwd=REPO, env=env, capture_output=True, text=True,
                                timeout=timeout)
    line = next((l for l in (result.stdout + result.stderr).splitlines() if l.startswith("bench:")), None)
    if result.returncode != 0 or line is None:
        raise RuntimeError(f"bench failed ({result.returncode}): {(result.stderr or result.stdout)[-400:]}")
    return line


def bench_fields(line):
    fields = dict(re.findall(r"(\w+)=(\S+)", line))
    fields["gpu"] = {k: float(v) for k, v in re.findall(r"\bgpu_(\w+?)=([0-9.]+)", line)}
    return fields


def cost(args):
    binaries = [("head", args.binary or REPO / "target/release/byroredux")]
    if args.control:
        binaries.append(("control", args.control))
    out = Path(args.output) / "cost"
    out.mkdir(parents=True, exist_ok=True)
    rows = []
    for view in args.views or POSES[args.game]["views"]:
        for upscaler in args.upscalers:
            for run in range(1, args.runs + 1):
                for label, binary in binaries:
                    state, rivals = gpu_state()
                    line = bench_once(binary, args.game, view, upscaler, args.tier, args.frames,
                                      args.timeout)
                    fields = bench_fields(line)
                    rows.append({"game": args.game, "view": view, "upscaler": upscaler, "run": run,
                                 "binary": label, "gpu_before": state, "other_engines": rivals,
                                 "wall_ms": float(fields["wall_ms"]),
                                 "frame_p50_ms": float(fields["frame_p50_ms"]),
                                 "frame_p95_ms": float(fields["frame_p95_ms"]),
                                 "entities": int(fields["entities"]),
                                 "rt_tier_hist": fields.get("rt_tier_hist"),
                                 "render_extent": fields.get("render_extent"),
                                 "gpu_main_ms": fields["gpu"].get("main_render"),
                                 "gpu": fields["gpu"], "line": line})
                    print(f"{args.game} {view} {upscaler} run{run} {label}: wall {rows[-1]['wall_ms']:.2f} ms "
                          f"p50 {rows[-1]['frame_p50_ms']:.2f} gpu_main {rows[-1]['gpu_main_ms']} (gpu {state}, "
                          f"{rivals} engines on gpu)", flush=True)
    (out / f"cost-{args.game}-{'+'.join(args.upscalers)}.json").write_text(json.dumps(rows, indent=1) + "\n")
    for key in ("wall_ms", "frame_p50_ms", "gpu_main_ms"):
        by = {}
        for row in rows:
            by.setdefault((row["view"], row["upscaler"], row["binary"]), []).append(row[key])
        for k, v in sorted(by.items()):
            print(f"{key} {k}: median {statistics.median(v):.2f} range {min(v):.2f}-{max(v):.2f} n={len(v)}")


# ---------------------------------------------------------------- report


TOLERANCE_SPREADS = 2.0    # tolerance = this many run-to-run spreads ...
TOLERANCE_FLOOR = 0.10     # ... or this share of the baseline, whichever is larger


def report(args):
    """The A7 tolerance of HAIR-TMP-003 and the pan figures of HAIR-TMP-004, from the runs."""
    base = Path(args.output)
    temporal_rows = json.loads((base / "temporal" / args.game / "temporal.json").read_text())
    print("temporal (hair_std_mean): upscaler view baseline spread tolerance")
    groups = {}
    for row in temporal_rows:
        groups.setdefault((row["upscaler"], row["view"]), []).append(row["hair_std_mean"])
    for (upscaler, view), values in sorted(groups.items()):
        mean, spread = statistics.mean(values), max(values) - min(values)
        tolerance = max(TOLERANCE_SPREADS * spread, TOLERANCE_FLOOR * mean)
        print(f"  {upscaler} {view}: {mean:.5f} spread {spread:.5f} tolerance {tolerance:.5f} "
              f"(limit {mean + tolerance:.5f}) runs {len(values)}")
    pan_rows = json.loads((base / "pan" / args.game / "pan.json").read_text())
    keys = ["floor"] + [f"after_{k}" for k in PAN_FRAMES]
    print("pan (mean |difference| on hair pixels): upscaler view " + " ".join(keys))
    groups = {}
    for row in pan_rows:
        groups.setdefault((row["upscaler"], row["view"]), []).append(row)
    for (upscaler, view), rows in sorted(groups.items()):
        print(f"  {upscaler} {view}: " + " ".join(f"{statistics.mean(r[k] for r in rows):.5f}" for k in keys))


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawTextHelpFormatter)
    parser.add_argument("--output", default=str(REPO / "target/hair-baseline"))
    parser.add_argument("--binary", type=Path, help="engine binary (default target/release/byroredux)")
    parser.add_argument("--timeout", type=int, default=900)
    commands = parser.add_subparsers(dest="command", required=True)
    for name, handler in (("captures", captures), ("classmask", classmask), ("temporal", temporal), ("pan", pan),
                          ("cost", cost), ("report", report)):
        sub = commands.add_parser(name)
        sub.add_argument("game", choices=sorted(POSES))
        sub.set_defaults(handler=handler)
        if name in ("captures", "classmask", "temporal", "pan"):
            sub.add_argument("--settle", type=int, default=60, help="frames before each capture")
            sub.add_argument("--warmup", type=int, default=400, help="frames after load")
        if name in ("temporal", "pan"):
            sub.add_argument("--runs", type=int, default=2)
            sub.add_argument("--upscalers", nargs="+", default=["taa", "fsr"], choices=sorted(UPSCALERS))
        if name == "temporal":
            sub.add_argument("--frames", type=int, default=64)
        if name == "cost":
            sub.add_argument("--frames", type=int, default=300)
            sub.add_argument("--runs", type=int, default=3)
            sub.add_argument("--tier", type=int, default=2, help="pinned ray quality tier 0..3")
            sub.add_argument("--upscalers", nargs="+", default=["taa"], choices=sorted(UPSCALERS))
            sub.add_argument("--views", nargs="+", choices=["front", "profile", "back", "crowd"])
            sub.add_argument("--control", type=Path, help="a second binary, alternated with the first")
    args = parser.parse_args()
    args.handler(args)


if __name__ == "__main__":
    main()
