#!/usr/bin/env bash
# A9 — interior day / night pair on real cells (VLM-INT-001, -002, -003; #6727).
#
# For each listed cell the script boots it held open on the free camera (`--fly`: no physics body, so the view
# does not move between captures), waits until the cell's entities are in, inventories every fog volume and sky
# aperture the engine built for it (VLM-INT-001), then runs the day / night procedure of VLM-INT-002 from a few
# poses, with the game clock paused and the exposure fixed so only the lighting changes. Per pose: `time.set 12`,
# a screenshot, `time.set 0`, a screenshot, `time.set 12` and a third. The two noon frames bracket the midnight
# one, so their difference is the noise of everything that changes over that interval except the lighting
# (light flicker, animated props, temporal accumulation). It is not small: fixture lights flicker, so a pose with
# a flickering light in view needs a correspondingly larger day / night difference to count.
#
# A `shaft` cell passes when, at its best pose, the pixels where the mean noon frame is brighter than midnight by
# more than max(3 levels, 2 x p99 |noon - noon repeat|) cover at least MIN_REGION_FRAC of the frame; a `sealed`
# control passes when no pose does (VLM-INT-003). A `gap` cell is a known open gap (an authored sun with no medium
# to carry it): it is measured and reported as GAP-OPEN or GAP-CLOSED and never fails the run. The poses are
# `cam.tp` onto the cell's volumes: marked sky apertures first, then light-shaft volumes, then any (a `sealed`
# control with no volume at all uses the entities nearest its spawn). A pose whose
# three frames are identical and not empty is a frozen frame (a held menu), not a measurement: the cell is
# reported `invalid`, never as a pass. The cell must also show a loaded world (a stable, large entity count).
# Camera position, yaw and pitch must be readable and unchanged across all three captures.
#
# The frames are the froxel in-scatter radiance view (`render.debug volumetric_radiance`), not the finished
# frame: a window or roof hole shows the sky, which differs between noon and midnight whether or not a shaft
# exists, and a lit surface differs too. The in-scatter view holds only the medium, so only a shaft can count.
#
# MIN_REGION_FRAC keeps a handful of hot pixels from passing: 0.1 % of a 1280x720 frame is 921 pixels.
#
# Prototype (#6727), opt-in: `BYRO_INTERIOR_GATE=blob` judges the largest coherent blob of that mask instead of its
# pixel count. Every pose records `blob_frac` either way: the mask opened with a 3x3 square, its largest 8-connected
# component, as a share of the frame (lib/coherent_blob.py). Speckle from a noisy fire volume can put a few hundred
# scattered pixels over the threshold on some runs, which the pixel count cannot tell from a shaft; a shaft is one
# region. A cell passes the blob gate at MIN_BLOB_FRAC (0.05 % of the frame, 460 pixels). The default stays the
# pixel count, and that threshold is one matrix's evidence (docs/audits/M55_LIGHTING_GATES_2026-11-15.md, "A9
# interior matrix on one commit since Q21"): the Volumetric Lighting PRD, VLM-INT-002, still states the pixel count.
#
# A shaft cell that fails the initial four poses is also measured at its remaining shaft or aperture volumes.
# Reading a FAIL means no sampled pose showed a sun-driven change in the medium. For a cell whose volumes
# are all fixture-beam cones beside local lights (the inventory
# line shows only `Homogeneous` volumes, Show Sky off) that is the authored content, not an engine fault: those
# beams have no sun path to follow (docs/engine/interior-shaft-openings.md). A shaft cell with no volume at all
# (the Nellis hangars, whose sun comes through modeled openings: BACKDROP) is measured on the direct route with the
# world frozen, from the poses `screen_poses` finds, and its door row is inapplicable (PRD Q21, decided 2026-12-16):
# live, the drift of the local lights is larger than the shaft's change.
#
# VLM-INT-004 (the same pass reached through an exterior-to-interior door) is `BYRO_INTERIOR_ROUTE=door`: after the
# direct boot the run takes the cell's own exit door out (`door.teleport`, the console frontend of the E-key
# interaction path) and then, from the exterior arrival, the partner door back in, so the cell the day / night pass
# measures was reached by a real exterior-to-interior transition (the exterior's streaming torn down and the
# interior loaded over it), not by `--cell`. The free camera spawns on the door it came through and arrives on the
# partner door; `door.list` names the loaded doors with the cell each leads to, so the way back in is the nearest door
# whose destination is the cell under test (not whichever one the camera ray hits: two hangars' doors can stand
# side by side), with no walking. The exit is picked by exterior destination across the loaded interior.
# Two Oblivion controls are direct-only (Volumetric Lighting PRD Q17). Any other missing door is `no-route`.
#
# The cell list is the sun-path census's (see CELLS); Starfield has no sun-capable or passive volume in any of its
# 11,985 interiors, so it has no entry.
#
# Usage: docs/smoke-tests/interior-shafts-content.sh [fnv|fo3|obl|sky|fo4|all] [--inventory-only]
#   BYRO_INTERIOR_ROUTE direct (default: `--cell` boot) or door (out through the exit door and back, VLM-INT-004);
#   BYRO_INTERIOR_BIN   engine binary (default target/release/byroredux); BYRO_INTERIOR_OUT keeps captures;
#   BYRO_INTERIOR_PORT  first debug port (default 19900; each cell takes the next one);
#   BYRO_INTERIOR_ONLY  comma-separated cell ids to run instead of the whole list.
#   BYRO_INTERIOR_LOG   optional RUST_LOG filter; retain app_step=info for door transitions.
#   BYRO_CLOUD_SEED     repeatable outdoor cloud field (default 0).
#   BYRO_INTERIOR_GATE  region (default: the VLM-INT-002 pixel count) or blob (the coherent-blob prototype above);
#   BYRO_INTERIOR_BLOB_MIN  the blob gate's floor as a fraction of the frame (default 0.0005), to try another one.
#   BYRO_BENCH_HOLD_FREEZE_SIM=1 pauses world systems during direct-route captures. The script sets it itself for
#   every direct-route `sealed` control and every BACKDROP cell (the controls are the negative control, a passing
#   BACKDROP cell the positive one); a hand-set value applies to all cells. Door routes require live world systems.
# Needs xvfb-run or a display, a Vulkan device, python3 with numpy and Pillow, and the games' data.
# Exit 0 when the selected applicable rows pass, 1 when a row fails, or 77 when no applicable cell boots.

set -euo pipefail

ROOT="$(cd "$(dirname "$0")/../.." && pwd)"
export BYRO_ROOT="$ROOT"
export BYRO_BIN="${BYRO_INTERIOR_BIN:-$ROOT/target/release/byroredux}"
export BYRO_DBG="${BYRO_INTERIOR_DBG:-$ROOT/target/release/byro-dbg}"
export BYRO_OUT="${BYRO_INTERIOR_OUT:-$(mktemp -d /tmp/byro-interior-shafts.XXXXXX)}"
export BYRO_PORT0="${BYRO_INTERIOR_PORT:-19900}"
export BYRO_CLOUD_SEED="${BYRO_CLOUD_SEED:-0}"

WHICH="${1:-all}"
INVENTORY_ONLY=0
[[ "${2:-}" == "--inventory-only" || "$WHICH" == "--inventory-only" ]] && INVENTORY_ONLY=1
[[ "$WHICH" == "--inventory-only" ]] && WHICH=all
export BYRO_WHICH="$WHICH" BYRO_INVENTORY_ONLY="$INVENTORY_ONLY"

[[ -x "$BYRO_BIN" ]] || { echo "SKIP: engine binary not found at $BYRO_BIN" >&2; exit 77; }
[[ -x "$BYRO_DBG" ]] || { echo "SKIP: byro-dbg not found at $BYRO_DBG" >&2; exit 77; }
mkdir -p "$BYRO_OUT"
printf '%s\n' "$BYRO_CLOUD_SEED" > "$BYRO_OUT/cloud_seed.txt"
if [[ -z "${DISPLAY:-}" ]]; then
    command -v xvfb-run >/dev/null || { echo "SKIP: no X display or xvfb-run" >&2; exit 77; }
    export BYRO_RUNNER=xvfb
else
    export BYRO_RUNNER=none
fi
if ss -ltn "sport = :$BYRO_PORT0" 2>/dev/null | grep -q LISTEN; then
    echo "FAIL: port $BYRO_PORT0 already occupied; refusing to attach to another session" >&2
    exit 1
fi

exec python3 -I - <<'PY'
import json, os, re, shutil, signal, subprocess, sys, time, uuid
from pathlib import Path

import numpy as np
from PIL import Image

ROOT = Path(os.environ["BYRO_ROOT"])
sys.path.insert(0, str(ROOT / "docs/smoke-tests/lib"))
from coherent_blob import largest_blob_frac
from engine_process import HELD_NOTICE, port_refusal
BIN, DBG, OUT = os.environ["BYRO_BIN"], os.environ["BYRO_DBG"], Path(os.environ["BYRO_OUT"])
PORT0 = int(os.environ["BYRO_PORT0"])
WHICH = os.environ["BYRO_WHICH"]
INVENTORY_ONLY = os.environ["BYRO_INVENTORY_ONLY"] == "1"
ROUTE = os.environ.get("BYRO_INTERIOR_ROUTE", "direct")
if ROUTE not in ("direct", "door"):
    sys.exit(f"BYRO_INTERIOR_ROUTE must be direct or door, not {ROUTE!r}")
if ROUTE == "door" and os.environ.get("BYRO_BENCH_HOLD_FREEZE_SIM") == "1":
    sys.exit("door route requires live world systems; unset BYRO_BENCH_HOLD_FREEZE_SIM")

MIN_REGION_FRAC = 0.001      # 0.1 % of the frame
MIN_BLOB_FRAC = float(os.environ.get("BYRO_INTERIOR_BLOB_MIN", "0.0005"))  # 0.05 % of the frame: the blob gate's floor (prototype)
GATE = os.environ.get("BYRO_INTERIOR_GATE", "region")
if GATE not in ("region", "blob"):
    sys.exit(f"BYRO_INTERIOR_GATE must be region or blob, not {GATE!r}")
GATE_FIELD, GATE_MIN = ("blob_frac", MIN_BLOB_FRAC) if GATE == "blob" else ("region_frac", MIN_REGION_FRAC)
MIN_THRESHOLD = 3.0          # luma levels
NOISE_FACTOR = 2.0           # VLM-INT-002: "more than twice the noise of a repeated noon capture"
TIME_SETTLE_S = 12           # the time-of-day change blends in over seconds
POSE_SETTLE_S = 2            # the free camera does not fall; this lets streaming and temporal passes settle
READY_TIMEOUT_S = 300        # the cell must be loaded (not a loading cover) before anything is measured
MIN_ENTITIES = 150           # a cell with fewer entities than this is not a loaded interior
MAX_POSES = 4
SCREEN_ENTITIES = 48        # daylight-backdrop cells: entities tried as in-room camera positions for the pose search
SCREEN_POSITIONS = 16       # distinct positions kept (at least SCREEN_SEPARATION apart)
SCREEN_SEPARATION = 300     # world units
SCREEN_YAWS_DEG = (0, 90, 180, 270)
SCREEN_PITCH_DEG = 10       # slightly up, toward the roof and upper walls where a hangar's windows sit
TRANSITION_TIMEOUT_S = 300   # a door's destination (an exterior grid, then the interior again) must load in this time
DOOR_WAIT_S = 300            # how long the exterior streaming has to load the door that leads back in (about 1 fps for FO4 under xvfb)
DOOR_SETTLE_S = 30           # let the exterior's loading cover lift and its streaming settle before the second door

# (game key, `--game` profile, cell, role, short name). The list comes from the sun-path census
# (`interior_sun_path_census`, docs/engine/interior-shaft-openings.md). A `shaft` cell is one the census predicts
# can show a sun-driven shaft: it has a marked SkyAperture plane, LightShaft volumes in a Show Sky cell (an
# opening the sun can cross), or a daylight-backdrop shell, whose openings are the room's own geometry (no
# volume to aim at, so the poses are searched: BACKDROP). A `sealed` control has no such path: passive fixture beams, no medium, or LightShaft
# volumes with Show Sky off and no marked aperture, which measured as sun-independent. A `gap` cell has an
# authored sun and no volume to carry it. FO3, Skyrim and Starfield have no `shaft` cell in the census.
CELLS = [
    ("fnv", "fnv", "NellisHangar1", "shaft", "Nellis hangar: modeled openings, daylight backdrop"),
    ("fnv", "fnv", "NellisHangar1b", "shaft", "Nellis hangar (b): modeled openings, daylight backdrop"),
    ("fnv", "fnv", "NellisHangar2", "shaft", "Nellis mess hall and munitions: modeled openings, daylight backdrop"),
    ("fo4", "fo4", "ConcordMuseum01", "shaft", "Museum of Freedom: 10 LightShaft, Show Sky"),
    ("fo4", "fo4", "DBTechHighSchool01", "shaft", "DB Technical High School: 76 LightShaft, Show Sky"),
    ("fo4", "fo4", "TrinityTower01", "shaft", "Trinity Tower: 12 LightShaft, Show Sky"),
    ("fo4", "fo4", "zInstituteRotunda", "shaft", "Institute rotunda: 6 LightShaft, Show Sky"),
    ("fo4", "fo4", "CambridgePD01", "shaft", "Cambridge police station: 6 LightShaft, Show Sky"),
    ("fo4", "fo4", "UniversityPoint01", "shaft", "University Point: 4 LightShaft, Show Sky"),
    ("sky", "skyrim_se", "AbandonedShackInterior", "gap", "Abandoned Shack: Show Sky, 4 sunlight LIGH, no sun-capable medium"),
]
SEALED = [
    # Controls: no sun path in the census.
    ("fnv", "fnv", "RocketLabTop", "sealed", "REPCONN research labs: 60 LightShaft, Show Sky off, no aperture"),
    ("fnv", "fnv", "NCRPrisonBlockB", "sealed", "NCR prison block B: 30 LightShaft, Show Sky off, no aperture"),
    ("fnv", "fnv", "2EOVault21GiftShop", "sealed", "Vault 21 gift shop: 25 LightShaft, Show Sky off, no aperture"),
    ("obl", "oblivion", "AnvilCastleSmugglersCave", "sealed", "Smuggler's cave: 2 LightShaft, Show Sky off"),
    ("obl", "oblivion", "TestCave01", "sealed", "Caverns (test cell): 7 LightShaft, Show Sky off"),
    ("fnv", "fnv", "HELIOSOneDeck", "sealed", "HELIOS One observation level: passive cones only"),
    ("fnv", "fnv", "HiddenValleyBunker1", "sealed", "Hidden Valley bunker: no medium"),
    ("fo3", "fo3", "Tenpenny01", "sealed", "Tenpenny Tower lobby: passive cones only"),
    ("sky", "skyrim_se", "HillgrundsTomb01", "sealed", "Hillgrund's Tomb"),
    ("obl", "oblivion", "WarehouseCaveGeneric", "sealed", "Warehouse cave: passive cones only"),
    ("obl", "oblivion", "ImperialSewers03", "sealed", "Imperial sewers"),
    ("fo4", "fo4", "Vault111Cryo", "sealed", "Vault 111"),
]
CELLS += SEALED
# Daylight-backdrop cells (PRD Q21, decided 2026-12-16): the sun reaches their air through the shell's own window
# cut-outs, so there is no volume or aperture to aim at, and the local lights' drift in the live radiance view (8 to
# 21 levels) is larger than the shaft's change (4 to 7). They run on the direct route with the world frozen, from poses
# `screen_poses` finds, and their door row is inapplicable (a door transition needs live systems). The frozen sealed
# controls are the negative control for the same setting; a passing cell here is its positive control.
BACKDROP = {"NellisHangar1", "NellisHangar1b", "NellisHangar2"}
DIRECT_ONLY = {
    "TestCave01": "its only linked door leads to TestCave02, with no path from an exterior",
    "WarehouseCaveGeneric": "no authored cross-cell teleport door",
    **{cell: "daylight-backdrop cell: measured frozen on the direct route (PRD Q21); a door transition needs live systems"
       for cell in BACKDROP},
}

def games():
    return sorted({c[0] for c in CELLS})

if WHICH != "all":
    CELLS = [c for c in CELLS if c[0] == WHICH]
if os.environ.get("BYRO_INTERIOR_ONLY"):  # comma-separated cell ids, for iterating on one cell
    only = set(os.environ["BYRO_INTERIOR_ONLY"].split(","))
    CELLS = [c for c in CELLS if c[2] in only]

def runner():
    return ["xvfb-run", "-a", "--server-args=-screen 0 1280x720x24"] if os.environ["BYRO_RUNNER"] == "xvfb" else []

def dbg(port, *cmds, timeout=180):
    env = dict(os.environ, BYRO_DEBUG_PORT=str(port))
    r = subprocess.run([DBG], input="\n".join(cmds) + "\nquit\n", capture_output=True, text=True,
                       cwd=ROOT, timeout=timeout, env=env)
    return r.stdout.replace("\\n", "\n")  # some replies arrive as one quoted line with literal \n

def luma(path):
    a = np.asarray(Image.open(path).convert("RGB")).astype(float)
    if a.shape != (720, 1280, 3):
        raise RuntimeError(f"{path} has shape {a.shape}, expected 720x1280 RGB")
    return a @ np.array([0.2126, 0.7152, 0.0722])

def shot(port, name):
    # A failed earlier run may have left its screenshot in the engine cwd.
    # Use a fresh source name so that file can never be mistaken for this shot.
    source_name = f"shaft_{uuid.uuid4().hex}_{name}"
    dbg(port, f"screenshot {source_name}")
    src = ROOT / "screenshots" / source_name
    for _ in range(80):
        if src.exists():
            break
        time.sleep(0.25)
    else:
        raise RuntimeError(f"screenshot {name} never appeared")
    time.sleep(0.3)
    dst = OUT / name
    shutil.move(str(src), str(dst))
    return dst

def inventory(port):
    """VLM-INT-001's per-cell facts, from the running engine."""
    listing = dbg(port, "entities FogVolume")
    ids = [int(m) for m in re.findall(r"Entity (\d+) ", listing)]
    rows = []
    for chunk in range(0, len(ids), 40):
        out = dbg(port, *[f"inspect {i}" for i in ids[chunk:chunk + 40]])
        for block in re.split(r'(?=Entity \d+ ")', out):
            m = re.match(r'Entity (\d+) "([^"]*)"', block)
            if not m:
                continue
            prof = re.search(r'"profile":\s*"([^"]+)"', block)
            src = re.search(r'"source":\s*"([^"]+)"', block)
            ext = re.search(r'"extinction_per_meter":\s*([-\d.eE]+)', block)
            ctr = re.search(r'"center":\s*\[\s*([-\d.eE]+),\s*([-\d.eE]+),\s*([-\d.eE]+)', block)
            rows.append({"id": int(m.group(1)), "name": m.group(2),
                         "profile": prof.group(1) if prof else "?", "source": src.group(1) if src else "?",
                         "extinction": float(ext.group(1)) if ext else 0.0,
                         "center": [float(v) for v in ctr.groups()] if ctr else None})
    sky = dbg(port, "sky.dump")
    portal = re.search(r"portal sun dir=\[[^\]]*\] radiance=\[([-\d., ]+)\] show_sky=(\w+)", sky)
    return {"volumes": rows, "show_sky": portal.group(2) == "true" if portal else None,
            "portal_radiance": [float(v) for v in portal.group(1).split(",")] if portal else None}

def pick_targets(inv, max_poses=MAX_POSES):
    vols = inv["volumes"]
    # Aim at what can follow the sun first: marked apertures, then light-shaft volumes, then anything.
    apertures = [v for v in vols if v["profile"] == "SkyAperture"]
    shafts = [v for v in vols if v["profile"] == "LightShaft"]
    pool = apertures or shafts or vols
    if not pool:
        return []
    n = min(max_poses, len(pool))
    return [pool[round(i * (len(pool) - 1) / max(n - 1, 1))]["id"] for i in range(n)]

def aim(port, target):
    if isinstance(target, dict):  # a heading at a fixed position, not an entity
        dbg(port, f"cam.pos {target['x']} {target['y']} {target['z']}", f"input.look {target['yaw']} {target['pitch']}")
    else:
        dbg(port, f"cam.tp {target}")
    time.sleep(POSE_SETTLE_S)

def pose_label(target):
    if isinstance(target, dict):
        return f"cam.pos {target['x']:.1f} {target['y']:.1f} {target['z']:.1f}; input.look {target['yaw']} {target['pitch']}"
    return f"cam.tp {target}"

def cam_where(port):
    report = dbg(port, "cam.where")
    position = re.search(r"position: \(([-\d.]+), ([-\d.]+), ([-\d.]+)\)", report)
    yaw = re.search(r"yaw:\s*([-\d.]+) rad", report)
    pitch = re.search(r"pitch:\s*([-\d.]+) rad", report)
    if not (position and yaw and pitch):
        return None
    return tuple(float(v) for v in (*position.groups(), yaw.group(1), pitch.group(1)))

def measure(port, tag, targets):
    """Per pose, camera unmoved: noon, midnight, noon again. One metrics dict per pose."""
    res = []
    dbg(port, "time.set 12"); time.sleep(TIME_SETTLE_S)
    for k, target in enumerate(targets):
        aim(port, target)
        here = cam_where(port)
        a = luma(shot(port, f"{tag}_p{k}_noon.png"))
        dbg(port, "time.set 0"); time.sleep(TIME_SETTLE_S)
        mid = luma(shot(port, f"{tag}_p{k}_mid.png"))
        middle_camera = cam_where(port)
        dbg(port, "time.set 12"); time.sleep(TIME_SETTLE_S)
        c = luma(shot(port, f"{tag}_p{k}_noon2.png"))
        final_camera = cam_where(port)
        moved = here is None or middle_camera != here or final_camera != here
        noise = float(np.percentile(np.abs(a - c), 99))
        thr = max(MIN_THRESHOLD, NOISE_FACTOR * noise)
        d = (a + c) / 2 - mid
        region = d > thr
        frozen = bool(np.array_equal(a, mid) and np.array_equal(a, c) and a.mean() > 1.0)
        res.append({"pose": pose_label(target), "noise_p99": round(noise, 2), "threshold": round(thr, 2),
                    "region_frac": float(region.mean()), "blob_frac": float(largest_blob_frac(region)),
                    "region_mean_delta": float(d[region].mean()) if region.any() else 0.0,
                    "max_delta": float(d.max()), "noon_mean": float(a.mean()), "mid_mean": float(mid.mean()),
                    "camera_moved": moved, "frozen": frozen})
    return res

def wait_ready(port):
    """Block until the cell's entities are in: a large, stable `entities` total (a loading cover has none)."""
    last, same = -1, 0
    t0 = time.time()
    while time.time() - t0 < READY_TIMEOUT_S:
        n = len(re.findall(r"Entity \d+ ", dbg(port, "entities")))
        same = same + 1 if (n == last and n >= MIN_ENTITIES) else 0
        if same >= 2:
            return n
        last = n
        time.sleep(3)
    return None

def wait_stable(port):
    """Streaming can outlast the first rendered frames: wait for the fog-volume count to stop changing."""
    last, same = -1, 0
    for _ in range(40):
        n = len(re.findall(r"Entity \d+ ", dbg(port, "entities FogVolume")))
        same = same + 1 if n == last else 0
        if same >= 2:
            return
        last = n
        time.sleep(3)

def nearby_targets(port, exclude):
    ids = [int(m) for m in re.findall(r"^\s*[\d.]+\s+(\d+)\s", dbg(port, "near 1500"), re.M)]
    ids = [i for i in ids if i not in exclude]
    if len(ids) < 3:
        return ids
    n = min(MAX_POSES, len(ids))
    return [ids[round(i * (len(ids) - 1) / (n - 1))] for i in range(n)]

def screen_poses(port, tag, entity_ids):
    """Find views that see a sun-driven change when the cell has no volume to aim at (a daylight-backdrop shell).

    Candidate positions are where the cell's own entities stand (props and fixtures are in the room), sampled evenly
    through the entity list and thinned to SCREEN_SEPARATION apart; each is viewed at four headings. The world is
    frozen, so one noon pass and one midnight pass over all candidates, camera moving between them, is a fair
    comparison. Pixels more than MIN_THRESHOLD levels brighter at noon than at midnight score a candidate. This only
    chooses poses: the verdict is the usual unmoved noon / midnight / noon cycle at the best MAX_POSES of them.
    Returns (poses best first, [(region_frac, pose label)] for the record)."""
    spots = []
    step = max(1, len(entity_ids) // SCREEN_ENTITIES)
    for ent in entity_ids[::step][:SCREEN_ENTITIES]:
        dbg(port, f"cam.tp {ent}")
        here = cam_where(port)
        if here is None:
            continue
        x, y, z = here[:3]
        if all((x - sx) ** 2 + (z - sz) ** 2 >= SCREEN_SEPARATION ** 2 for sx, _, sz in spots):
            spots.append((x, y, z))
        if len(spots) >= SCREEN_POSITIONS:
            break
    poses = [{"x": x, "y": y, "z": z, "yaw": yaw, "pitch": SCREEN_PITCH_DEG}
             for x, y, z in spots for yaw in SCREEN_YAWS_DEG]
    frames = {}
    for hour, label in ((12, "noon"), (0, "mid")):
        dbg(port, f"time.set {hour}"); time.sleep(TIME_SETTLE_S)
        for k, pose in enumerate(poses):
            aim(port, pose)
            frames[(label, k)] = luma(shot(port, f"{tag}_screen_{label}_{k}.png"))
    scored = sorted(((float(((frames[("noon", k)] - frames[("mid", k)]) > MIN_THRESHOLD).mean()), k)
                     for k in range(len(poses))), reverse=True)
    record = [(round(frac, 5), pose_label(poses[k])) for frac, k in scored[:8]]
    for name in [f"{tag}_screen_{label}_{k}.png" for label in ("noon", "mid") for k in range(len(poses))]:
        (OUT / name).unlink(missing_ok=True)  # 128 frames per cell; the best poses are re-shot by the verdict cycle
    return [poses[k] for _, k in scored[:MAX_POSES]], record

def applied(logfile):
    return logfile.read_text(errors="replace").count("Cell transition applied")

DOOR_RE = re.compile(r"^\s*([\d.]+)\s+door\s+(\d+)\s+->\s+[0-9A-Fa-f]+\s+(.*)$", re.M)

def doors(port, radius=4000):
    """Every loaded teleport door near the camera as (distance, entity, destination label), nearest first
    (`door.list`, read-only). Chosen by destination rather than by the camera ray: two doors can stand side by
    side (the Nellis hangars' exterior doors are 112 units from each other) and the ray takes whichever it hits."""
    # byro-dbg prints a reply inside quotes, so the closing one lands on the last row's label.
    return [(float(d), int(e), lab.strip().rstrip('"')) for d, e, lab in DOOR_RE.findall(dbg(port, f"door.list {radius}"))]

def through_door(port, logfile, want=None):
    """Take the nearest door to an exterior, or the nearest door back into the interior `want`.
    Returns (destination, why): the destination label the console
    resolved, or None and the reason."""
    # An exterior streams its doors in after the transition lands, so the one asked for is polled for.
    deadline = time.time() + (DOOR_WAIT_S if want else 0)
    while True:
        if want is None:
            # The exit may be on the other side of the loaded interior. `door.teleport` takes
            # the loaded entity directly, so use the entire cell when choosing the exit.
            found = [d for d in doors(port, radius=1_000_000) if d[2].startswith("exterior ")]
        else:
            found = [d for d in doors(port) if d[2].lower() == f"interior '{want.lower()}'"]
        if found or time.time() >= deadline:
            break
        time.sleep(5)
    if not found:
        if not want:
            return None, "no loaded door leads to an exterior"
        seen = ", ".join(sorted({d[2] for d in doors(port)})) or "none"
        return None, f"no door in reach leads to {want} (doors loaded: {seen})"
    door = found[0][1]
    before = applied(logfile)
    out = dbg(port, f"door.teleport {door}")
    dest = re.search(r"destination cell: ([^\n]*)", out)
    if "queued" not in out or not dest:
        return None, f"door {door} did not queue a transition: {out.strip()[:160]}"
    t0 = time.time()
    while applied(logfile) <= before:
        if time.time() - t0 > TRANSITION_TIMEOUT_S:
            return None, f"transition through door {door} to {dest.group(1)} never applied"
        time.sleep(1)
    return dest.group(1).strip(), None

def door_round_trip(port, logfile, cell):
    """VLM-INT-004: out through the interior's exit door, then back in through the partner door on the exterior
    side. Returns (record fields, None) when the interior was reached by an exterior-to-interior transition."""
    out_dest, why = through_door(port, logfile)
    if out_dest is None:
        # Preserve the absence of a loaded exit as a route result. A transition that never landed is invalid.
        return None, ("no-route" if why == "no loaded door leads to an exterior" else "invalid", why)
    if not out_dest.startswith("exterior"):
        return None, ("no-route", f"the exit door leads to {out_dest}, not an exterior")
    # The transition is already confirmed applied; an exterior is not asked for a stable entity count (streaming,
    # ground cover and actors keep it moving, so `wait_ready` never settles there), only given time to load.
    time.sleep(DOOR_SETTLE_S)
    back_dest, why = through_door(port, logfile, want=cell)
    if back_dest is None:
        # The exterior's loaded doors were searched for one that leads to this cell: none does within reach.
        return None, ("no-route", f"no way back in: {why}")
    if cell.lower() not in back_dest.lower():
        return None, ("invalid", f"the way back led to {back_dest}, not {cell}")
    time.sleep(DOOR_SETTLE_S)
    return {"out_via": out_dest, "back_via": back_dest}, None

def run_cell(i, game, profile, cell, role, note):
    port = PORT0 + i
    tag = f"{game}_{cell}" + ("_door" if ROUTE == "door" else "")
    rec = {"game": game, "cell": cell, "role": role, "note": note, "route": ROUTE}
    # Each cell has its own port, so each one is checked.
    why = port_refusal(port)
    if why:
        rec["status"], rec["why"], rec["port_refused"] = "error", why, True
        return rec
    log = open(OUT / f"{tag}.engine.log", "w")
    # Freeze simulation for sealed cells on direct route to avoid moving geometry confounds (RT-16 / #7903)
    extra_env = {}
    if ROUTE == "direct" and (role == "sealed" or cell in BACKDROP):
        extra_env["BYRO_BENCH_HOLD_FREEZE_SIM"] = "1"
        rec["frozen_sim"] = True
    env = dict(os.environ, BYRO_DEBUG_SERVER="1", BYRO_DEBUG_PORT=str(port),
               BYROREDUX_SETTINGS_PATH=str(OUT / f"{tag}.settings.toml"),
               RUST_LOG=os.environ.get("BYRO_INTERIOR_LOG", "warn,byroredux::cell_loader::transition=info,byroredux::app_step=info"),
               **extra_env)  # app_step logs "Cell transition applied"
    for v in ("WAYLAND_DISPLAY", "XDG_SESSION_TYPE"):
        env.pop(v, None)
    proc = subprocess.Popen(runner() + [BIN, "--game", profile, "--cell", cell, "--bench-frames", "60",
                                        "--bench-hold", "--fly", "--window-size", "1280x720"],
                            cwd=ROOT, env=env, stdout=log, stderr=subprocess.STDOUT, start_new_session=True)
    held = False
    try:
        t0 = time.time()
        while HELD_NOTICE not in (OUT / f"{tag}.engine.log").read_text(errors="replace"):
            if proc.poll() is not None:
                rec["status"] = "boot-failed"; return rec
            if time.time() - t0 > 420:
                rec["status"] = "boot-timeout"; return rec
            time.sleep(1)
        held = True
        direct_count = wait_ready(port)
        if direct_count is None:
            rec["status"] = "invalid"; rec["why"] = "the world never rendered (loading cover or stalled boot)"; return rec
        rec["direct_entity_count"] = direct_count
        rec["measured_entity_count"] = direct_count
        if ROUTE == "door":
            fields, bad = door_round_trip(port, OUT / f"{tag}.engine.log", cell)
            if bad:
                rec["status"], rec["why"] = bad
                return rec
            rec.update(fields)
            returned_count = wait_ready(port)
            if returned_count is None:
                rec["status"] = "invalid"; rec["why"] = "the interior never rendered after the door transition"; return rec
            rec["measured_entity_count"] = returned_count
        # Hold everything but the lighting still: a running game clock moves the sun and sky during a capture
        # pair, and auto-exposure re-adapts after every change; both would read as noise or as a false shaft.
        dbg(port, "time.pause", "exposure fixed 1.0")
        wait_stable(port)
        entity_snapshot = OUT / f"{tag}.entities.txt"
        entity_snapshot.write_text(dbg(port, "entities"))
        rec["entity_snapshot"] = entity_snapshot.name
        inv = inventory(port)
        # Measure the in-scatter view, not the finished frame: a window or roof hole shows the sky, and the sky
        # changes between noon and midnight whether or not any shaft exists. The radiance view holds only the
        # froxel in-scatter (no opacity floor), so a lit surface or a visible sky can never count as a shaft.
        dbg(port, "render.debug volumetric_radiance")
        by_profile = {}
        for v in inv["volumes"]:
            by_profile[v["profile"]] = by_profile.get(v["profile"], 0) + 1
        rec["inventory"] = {"volumes": len(inv["volumes"]), "by_profile": by_profile,
                            "show_sky": inv["show_sky"], "portal_radiance": inv["portal_radiance"],
                            "sources": sorted({v["source"] for v in inv["volumes"]}),
                            "extinction_max": max([v["extinction"] for v in inv["volumes"]] or [0.0])}
        # Keep the individual names and centres so direct and door inventories
        # can identify which volumes vanished, not just that their counts differ.
        rec["volume_details"] = inv["volumes"]
        if INVENTORY_ONLY:
            rec["status"] = "inventory"; return rec
        if role in ("shaft", "gap"):
            targets = pick_targets(inv)
            if not targets and role == "shaft" and cell in BACKDROP:
                entity_ids = [int(m) for m in re.findall(r"Entity (\d+) ", entity_snapshot.read_text())]
                targets, rec["screen_top"] = screen_poses(port, tag, entity_ids)
            elif not targets and role == "shaft":
                targets = nearby_targets(port, set())
            if not targets:
                rec["status"] = "GAP-OPEN" if role == "gap" else "FAIL"
                rec["why"] = "no fog volume or sky aperture in the cell"; return rec
        else:
            # A control with media is aimed at its own media (a claim that they do not follow the sun has to
            # look at them); one with none is aimed at the entities nearest its spawn.
            targets = pick_targets(inv) or nearby_targets(port, set())
            if not targets:
                rec["status"] = "invalid"; rec["why"] = "no entity near the spawn to aim at"; return rec
        poses = targets
        res = measure(port, tag, poses)
        rec["poses"] = res
        rec["gate"] = GATE
        best = max(res, key=lambda r: r[GATE_FIELD])
        if role == "shaft" and best[GATE_FIELD] < GATE_MIN:
            remaining = [target for target in pick_targets(inv, len(inv["volumes"])) if target not in targets]
            if remaining:
                res.extend(measure(port, f"{tag}_additional", remaining))
                best = max(res, key=lambda r: r[GATE_FIELD])
        rec["best"] = best
        if any(r["frozen"] for r in res) or any(r["camera_moved"] for r in res):
            rec["status"] = "invalid"
            rec["why"] = "frozen frame" if any(r["frozen"] for r in res) else "the camera moved between captures"
            return rec
        if role in ("shaft", "gap"):
            ok = best[GATE_FIELD] >= GATE_MIN
        else:
            ok = all(r[GATE_FIELD] < GATE_MIN for r in res)
        if role == "gap":
            # A known gap: reported, never failing the run. It closes when the engine gives the sun a medium.
            rec["status"] = "GAP-CLOSED" if ok else "GAP-OPEN"
        else:
            rec["status"] = "PASS" if ok else "FAIL"
        return rec
    finally:
        # engine.quit reaches whoever holds the port. Only this run's engine gets it: one
        # that said it holds the port, and is still alive.
        if held and proc.poll() is None:
            try:
                dbg(port, "engine.quit", timeout=30)
            except Exception:
                pass
            time.sleep(3)
        # xvfb-run and the engine belong to this private session. Never kill
        # unrelated Xvfb servers belonging to another run or desktop.
        try:
            os.killpg(proc.pid, signal.SIGTERM)
        except ProcessLookupError:
            pass
        try:
            proc.wait(timeout=15)
        except subprocess.TimeoutExpired:
            try:
                os.killpg(proc.pid, signal.SIGKILL)
            except ProcessLookupError:
                pass
            proc.wait()
        log.close()

records = []
for i, (game, profile, cell, role, note) in enumerate(CELLS):
    print(f"[{game}] {cell} ({role}) ...", flush=True)
    if ROUTE == "door" and cell in DIRECT_ONLY:
        rec = {"game": game, "cell": cell, "role": role, "note": note, "route": ROUTE,
               "status": "N/A", "why": DIRECT_ONLY[cell]}
    else:
        try:
            rec = run_cell(i, game, profile, cell, role, note)
        except Exception as e:  # a cell that cannot be driven is a result, not a crash
            rec = {"game": game, "cell": cell, "role": role, "note": note, "route": ROUTE,
                   "status": "error", "why": repr(e)}
    records.append(rec)
    (OUT / "results.json").write_text(json.dumps(records, indent=1))
    print("   ", rec.get("status"), json.dumps(rec.get("best", rec.get("inventory", rec.get("why", "")))), flush=True)

print()
print("VLM-INT-001 inventory (volumes by profile; Show Sky; portal sun radiance)")
for r in records:
    inv = r.get("inventory")
    if inv:
        print(f"  {r['game']:4s} {r['cell']:26s} volumes={inv['volumes']:3d} {inv['by_profile']} show_sky={inv['show_sky']} "
              f"portal={inv['portal_radiance']} ext_max={inv['extinction_max']:.4f}")
if not INVENTORY_ONLY:
    print()
    print("VLM-INT-002 / -003 day-night (noon minus midnight, pixels above max(3, 2 x repeat p99)); "
          + ("verdict by the coherent-blob prototype (BYRO_INTERIOR_GATE=blob)" if GATE == "blob" else "verdict by the pixel count"))
    for r in records:
        b = r.get("best")
        if b:
            print(f"  {r['status']:4s} {r['game']:4s} {r['cell']:26s} {r['role']:6s} region {100*b['region_frac']:.2f}% "
                  f"blob {100*b['blob_frac']:.3f}% mean dL {b['region_mean_delta']:.1f} max dL {b['max_delta']:.1f} noise p99 {b['noise_p99']:.2f}  [{b['pose']}]")
        else:
            print(f"  {r.get('status','?'):4s} {r['game']:4s} {r['cell']:26s} {r['role']:6s} {r.get('why','')}")
    print()
    if ROUTE == "door":
        print("VLM-INT-004 (door transition): measured cells were reached through their exterior entry door. "
              "`N/A` marks an owner-approved direct-only control. `no-route` is an incomplete route.")
    else:
        print("VLM-INT-004 (door transition): not exercised on this route; run with BYRO_INTERIOR_ROUTE=door.")
    print("Pass count per game:")
    for g in games():
        run = [r for r in records if r["game"] == g]
        if run:
            counted = [r for r in run if r["role"] != "gap" and r["status"] != "N/A"]
            gaps = [r for r in run if r["role"] == "gap"]
            extra = f"  (+{len(gaps)} known gap: {', '.join(r['cell'] + ' ' + r['status'] for r in gaps)})" if gaps else ""
            if counted or gaps:
                print(f"  {g:4s} {sum(r.get('status')=='PASS' for r in counted)} / {len(counted)}{extra}")
print(f"Captures, logs and results.json: {OUT}")
if any(r.get("port_refused") for r in records):
    sys.exit(1)  # a taken port is a FAIL in either mode
if INVENTORY_ONLY:
    sys.exit(0)
applicable = [r for r in records if r["status"] != "N/A"]
if not any(r["status"] not in ("boot-failed", "boot-timeout") for r in applicable):
    sys.exit(77)
sys.exit(0 if all(r["status"] in ("GAP-OPEN", "GAP-CLOSED") if r["role"] == "gap"
                  else r["status"] == "PASS" for r in applicable) else 1)
PY
