"""Six-seed A7-style sweep: mean and std of the tier-2 energy deficit per region, cache on and/or off.

The A7 gate runs two seeds, and the radiance cache's seed-to-seed spread is as large as its value, so a
comparison between cache configurations needs more (RCG phase 1, docs/audits/RCG_phase1_voxel_scale_experiment_2026-12-17.md).
Run it with the Mitsuba interpreter under a display, against a release build and a warm reference cache:

    env -u WAYLAND_DISPLAY -u XDG_SESSION_TYPE xvfb-run -a $BYROREDUX_MITSUBA_PYTHON -I -B \\
        scripts/m-light/a7_seed_sweep.py REPO OUTDIR REFERENCE_CACHE cache,control 6

usage: a7_seed_sweep.py WORKTREE OUTDIR REFCACHE SIDES(cache,control) SEEDS"""
import os, sys, json
from pathlib import Path
import numpy as np
wt, out, cache, sides, nseeds = Path(sys.argv[1]), Path(sys.argv[2]), Path(sys.argv[3]), sys.argv[4].split(","), int(sys.argv[5])
sys.path.insert(0, str(wt / "scripts" / "m-light"))
import gates as g
out.mkdir(parents=True, exist_ok=True)
binary = wt / "target" / "release" / "byroredux"
engine = g.Engine(binary, out, dict(os.environ), 20, 64)
store = g.ReferenceStore(cache, g.pick_variant())
export = out / "scenes" / "lambert-box"
if not (export / "scene.xml").exists():
    engine.capture("sweep_export", "lambert-box", "final", 0, 2, export_dir=export)
total = [store.render(export, "total", 1024, s) for s in (0, 1)]
direct = [store.render(export, "direct", 1024, s) for s in (0, 1)]
ref = [total[i][0] - direct[i][0] for i in (0, 1)]
masks, albedo = g.region_masks(export), g.shape_reflectance(export)
result = {}
for side in sides:
    extra = ["--rt-test-lod-telemetry"] if side == "cache" else []
    per = {r: [] for r in g.L4_REGIONS}
    for seed in range(nseeds):
        img = g.load_exr(engine.capture(f"sweep_{side}", "lambert-box", "indirect_only", seed, 2, extra=extra))
        for r in g.L4_REGIONS:
            e = img * albedo[r]
            per[r].append(1.0 - g.region_mean(e, masks[r]) / g.region_mean(ref[0], masks[r]))
    result[side] = {r: (float(np.mean(v)), float(np.std(v)), [round(x, 3) for x in v]) for r, v in per.items()}
print(json.dumps(result))
for side, regs in result.items():
    for r, (m, s, v) in regs.items():
        print(f"SWEEP {side:8s} {r:12s} mean_deficit={m:+.3f} std={s:.3f} seeds={v}")
