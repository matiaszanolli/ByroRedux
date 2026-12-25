#!/usr/bin/env bash
# VLM-INT-006 live converter coverage, per game, base and DLC (Volumetric Lighting PRD, #6727).
#
# The ratio is converted placed beam references / placed beam references, read from live cells, not from the unit
# tests: a converter no loader path reaches measures 0 / N however well its tests pass (PRD VLM-INT-006, rev 8).
#   denominator  `baked_beam_census --refs`: every REFR whose base model path contains `lightbeam` or `godray`, per
#                plugin. Each plugin is parsed on its own and its raw FormIDs are resolved through its own MAST list,
#                so a DLC placement of a base-master beam model counts, and an override of a master's placement does not.
#   numerator    a held engine on the cell (or the 3x3 exterior grid around it) on the owner plugin's own master chain:
#                `entities FogVolume`, then `mesh.info <volume>`, whose `REFR FormID` (a 24-bit local id and the hi32 of
#                the plugin's UUIDv5) names the placement that produced the volume. A census placement counts as
#                converted when at least one live volume carries its (plugin, local id); a placed beam that emits
#                several volumes counts once, and fog the cell authors itself is not counted.
# A placement is judged only in a boot of its own owner's chain: a base placement in a base-only boot, a DLC placement
# in a boot of the DLC and its masters. A cell both a master and a DLC place beams in is therefore booted twice.
# Initially disabled and enable-parent-gated placements stay in the denominator (the 2026-11-29 fixture table did too)
# and the summary reports them separately.
#
# Usage: docs/smoke-tests/beam-converter-coverage.sh <oblivion|fo3|fnv|skyrim|fo4|starfield|all> [--summary-only]
#   BYRO_BEAM_OUT       results folder (default: a new /tmp/byro-beam-coverage.XXXXXX); reusing one resumes it: a target
#                       whose boot already finished is not run again, and the census is not re-read;
#   BYRO_BEAM_ARMS      base, dlc or both (default both);
#   BYRO_BEAM_ONLY      comma-separated substrings of a target id (`<plugin>/<cell>` or `<plugin>/<worldspace>@x,y`);
#   BYRO_BEAM_LIMIT     stop after this many boots (to try the script);
#   BYRO_BEAM_BIN, BYRO_BEAM_DBG, BYRO_BEAM_CENSUS   the engine, byro-dbg and the `baked_beam_census` example
#                       (default target/release/{byroredux,byro-dbg,examples/baked_beam_census});
#   BYRO_BEAM_PORT      debug port (default 19960; one engine at a time);
#   BYRO_BEAM_GAMES_ROOT  the folder holding each game's install (default /mnt/data/SteamLibrary/steamapps/common);
#   BYRO_BEAM_FNV_ROOT  Fallout: New Vegas needs a vanilla view: the install is Vortex-managed and its loose meshes
#                       replace the archives'. The folder holds `Fallout New Vegas/Data` with symlinks to the official
#                       plugins and archives only; the script refuses an FNV `Data/meshes` folder with files in it.
# Needs xvfb-run (the script never opens a window on a real display), a Vulkan device, python3, and the games' data.
# Exit 0 when the run finished and every target booted, 1 when a target did not boot, 77 (SKIP, never PASS) when a binary
# or every selected game's data is missing.

set -euo pipefail

ROOT="$(cd "$(dirname "$0")/../.." && pwd)"
export BYRO_ROOT="$ROOT"
export BYRO_BIN="${BYRO_BEAM_BIN:-$ROOT/target/release/byroredux}"
export BYRO_DBG="${BYRO_BEAM_DBG:-$ROOT/target/release/byro-dbg}"
export BYRO_CENSUS="${BYRO_BEAM_CENSUS:-$ROOT/target/release/examples/baked_beam_census}"
export BYRO_OUT="${BYRO_BEAM_OUT:-$(mktemp -d /tmp/byro-beam-coverage.XXXXXX)}"
export BYRO_PORT="${BYRO_BEAM_PORT:-19960}"
export BYRO_GAMES_ROOT="${BYRO_BEAM_GAMES_ROOT:-/mnt/data/SteamLibrary/steamapps/common}"
export BYRO_FNV_ROOT="${BYRO_BEAM_FNV_ROOT:-}"
export BYRO_ARMS="${BYRO_BEAM_ARMS:-both}"
export BYRO_ONLY="${BYRO_BEAM_ONLY:-}"
export BYRO_LIMIT="${BYRO_BEAM_LIMIT:-0}"

WHICH="${1:-all}"
SUMMARY_ONLY=0
[[ "${2:-}" == "--summary-only" || "$WHICH" == "--summary-only" ]] && SUMMARY_ONLY=1
[[ "$WHICH" == "--summary-only" ]] && WHICH=all
export BYRO_WHICH="$WHICH" BYRO_SUMMARY_ONLY="$SUMMARY_ONLY"

if [[ "$SUMMARY_ONLY" == 0 ]]; then
    [[ -x "$BYRO_BIN" ]] || { echo "SKIP: engine binary not found at $BYRO_BIN" >&2; exit 77; }
    [[ -x "$BYRO_DBG" ]] || { echo "SKIP: byro-dbg not found at $BYRO_DBG" >&2; exit 77; }
    [[ -x "$BYRO_CENSUS" || -s "$BYRO_OUT/census/done" ]] \
        || { echo "SKIP: baked_beam_census not found at $BYRO_CENSUS (cargo build --release -p byroredux-plugin --example baked_beam_census)" >&2; exit 77; }
    command -v xvfb-run >/dev/null || { echo "SKIP: no xvfb-run" >&2; exit 77; }
fi
mkdir -p "$BYRO_OUT"

exec python3 -I - <<'PY'
import json, math, os, re, signal, subprocess, sys, time, uuid
from collections import Counter, defaultdict
from pathlib import Path

ROOT = Path(os.environ["BYRO_ROOT"])
sys.path.insert(0, str(ROOT / "docs/smoke-tests/lib"))
from engine_process import HELD_NOTICE, port_refusal

BIN, DBG, CENSUS = os.environ["BYRO_BIN"], os.environ["BYRO_DBG"], os.environ["BYRO_CENSUS"]
OUT = Path(os.environ["BYRO_OUT"])
PORT = int(os.environ["BYRO_PORT"])
GAMES_ROOT = os.environ["BYRO_GAMES_ROOT"]
FNV_ROOT = os.environ["BYRO_FNV_ROOT"]
ARMS = os.environ["BYRO_ARMS"]
ONLY = [s for s in os.environ["BYRO_ONLY"].split(",") if s]
LIMIT = int(os.environ["BYRO_LIMIT"])
WHICH = os.environ["BYRO_WHICH"]
SUMMARY_ONLY = os.environ["BYRO_SUMMARY_ONLY"] == "1"
if ARMS not in ("base", "dlc", "both"):
    sys.exit(f"BYRO_BEAM_ARMS must be base, dlc or both, not {ARMS!r}")

BOOT_TIMEOUT_S = 420
SETTLE_MAX_S = 90
EXTERIOR_RADIUS = 1          # the 3x3 grid around the centre cell
GRID_UNIT = 4096.0           # world units per exterior cell, every title that has a grid
FEW_ENTITIES = 100           # fewer than this after the settle: flag the boot, it may be a loading cover

# game key: (`--game` profile, install folder under the games root, base plugin, official DLC in load order).
# Oblivion's DLC are .esp files. Starfield's other official plugins are not DLC the census covers.
GAMES = {
    "oblivion": ("oblivion", "Oblivion/Data", "Oblivion.esm",
                 ["DLCShiveringIsles.esp", "Knights.esp", "DLCBattlehornCastle.esp", "DLCFrostcrag.esp", "DLCHorseArmor.esp",
                  "DLCMehrunesRazor.esp", "DLCOrrery.esp", "DLCSpellTomes.esp", "DLCThievesDen.esp", "DLCVileLair.esp"]),
    "fo3": ("fo3", "Fallout 3 goty/Data", "Fallout3.esm",
            ["Anchorage.esm", "ThePitt.esm", "BrokenSteel.esm", "PointLookout.esm", "Zeta.esm"]),
    "fnv": ("fnv", "Fallout New Vegas/Data", "FalloutNV.esm",
            ["DeadMoney.esm", "HonestHearts.esm", "OldWorldBlues.esm", "LonesomeRoad.esm", "GunRunnersArsenal.esm",
             "CaravanPack.esm", "ClassicPack.esm", "MercenaryPack.esm", "TribalPack.esm"]),
    "skyrim": ("skyrim_se", "Skyrim Special Edition/Data", "Skyrim.esm",
               ["Update.esm", "Dawnguard.esm", "HearthFires.esm", "Dragonborn.esm"]),
    "fo4": ("fo4", "Fallout 4/Data", "Fallout4.esm",
            ["DLCRobot.esm", "DLCworkshop01.esm", "DLCCoast.esm", "DLCworkshop02.esm", "DLCworkshop03.esm",
             "DLCNukaWorld.esm", "DLCUltraHighResolution.esm"]),
    "starfield": ("starfield", "Starfield/Data", "Starfield.esm", ["ShatteredSpace.esm"]),
}
SELECTED = list(GAMES) if WHICH == "all" else [WHICH]
for g in SELECTED:
    if g not in GAMES:
        sys.exit(f"unknown game {g!r}; one of {', '.join(GAMES)} or all")

PLUGIN_NS = uuid.UUID(bytes=bytes([0x67, 0x61, 0x6d, 0x65, 0x62, 0x79, 0x72, 0x6f, 0x2d, 0x72, 0x65, 0x64, 0x75, 0x78, 0x21, 0x00]))

def hi32(plugin):
    """The hi32 of a plugin's `PluginId` (`byroredux_core::form_id`: UUIDv5 over the lowercased basename)."""
    return uuid.uuid5(PLUGIN_NS, plugin.lower()).int >> 96

def games_root(game):
    return FNV_ROOT if game == "fnv" and FNV_ROOT else GAMES_ROOT

def data_dir(game):
    return Path(games_root(game)) / GAMES[game][1]

def refuse_unvanilla_fnv():
    meshes = data_dir("fnv") / "meshes"
    loose = [p for p in meshes.rglob("*") if p.is_file()][:1] if meshes.is_dir() else []
    if loose:
        sys.exit(f"{data_dir('fnv')} has loose meshes ({loose[0]}): the FNV install is Vortex-managed and its loose "
                 "files replace the archives'. Point BYRO_BEAM_FNV_ROOT at a vanilla view (symlinks to the official "
                 "plugins and archives only).")

# --- the census -----------------------------------------------------------------------------------------------

def read_census(game):
    """The census rows of `game` and each plugin's MAST list."""
    cdir = OUT / "census"
    cdir.mkdir(exist_ok=True)
    tsv = cdir / f"{game}.tsv"
    plugins = [GAMES[game][2]] + GAMES[game][3]
    if not tsv.exists() or tsv.stat().st_size == 0:
        with tsv.open("w") as fh:
            subprocess.run([CENSUS, "--refs", "--data", str(data_dir(game)), *plugins], stdout=fh,
                           stderr=(cdir / f"{game}.err").open("w"), check=True, cwd=ROOT)
    rows, masters = [], {}
    for line in tsv.read_text(encoding="utf-8").splitlines():
        if line.startswith("# plugin "):
            m = re.match(r"# plugin (\S+) masters (\[.*?\]) own beam bases (\d+)", line)
            masters[m.group(1)] = json.loads(m.group(2))
            continue
        c = line.split("\t")
        if c[0] != "REF":
            continue
        x, y = float(c[13]), float(c[14])
        kind = c[2]
        if kind == "interior":
            area = ("i", c[4])
        elif kind == "exterior":
            area = ("e", c[3], int(c[5]), int(c[6]))
        else:  # a worldspace's persistent cell: the placement streams in where it stands
            area = ("e", c[3], math.floor(x / GRID_UNIT), math.floor(y / GRID_UNIT))
        rows.append({"plugin": c[1], "kind": kind, "worldspace": c[3], "cell": c[4], "refr": int(c[7], 16),
                     "base": f"{c[8]}:{c[9]}", "model": c[10], "disabled": c[11] == "1", "xesp": c[12] != "-",
                     "key": f"{c[1].lower()}:{int(c[7], 16):06X}", "area": area})
    return rows, masters

def chain_of(plugin, masters):
    """`plugin`'s transitive masters in load order, then the plugin."""
    out = []
    def visit(name):
        for m in masters.get(name, []):
            visit(m)
        if name not in out:
            out.append(name)
    visit(plugin)
    return out

# --- targets ----------------------------------------------------------------------------------------------------

def cover(points):
    """Centres whose 3x3 grids hold every point: greedy, the centre covering the most uncovered points first."""
    left, centres = set(points), []
    while left:
        cand = Counter()
        for (x, y) in left:
            for dx in range(-EXTERIOR_RADIUS, EXTERIOR_RADIUS + 1):
                for dy in range(-EXTERIOR_RADIUS, EXTERIOR_RADIUS + 1):
                    cand[(x + dx, y + dy)] += 1
        best = max(sorted(cand), key=lambda c: cand[c])
        centres.append(best)
        left = {p for p in left if max(abs(p[0] - best[0]), abs(p[1] - best[1])) > EXTERIOR_RADIUS}
    return centres

def targets_for(game, rows, masters):
    profile, _, base, dlc = GAMES[game]
    out = []
    for plugin in [base] + dlc:
        arm = "base" if plugin == base else "dlc"
        if ARMS not in ("both", arm):
            continue
        mine = [r for r in rows if r["plugin"] == plugin]
        if not mine:
            continue
        chain = chain_of(plugin, masters)
        plugin_args = [] if plugin == base else [a for m in chain[:-1] for a in ("--master", m)] + ["--esm", plugin]
        by_cell = defaultdict(list)
        for r in mine:
            if r["area"][0] == "i":
                by_cell[r["area"][1]].append(r)
        for cell in sorted(by_cell):
            out.append({"id": f"{plugin}/{cell}", "game": game, "plugin": plugin, "arm": arm, "kind": "interior",
                        "chain": chain, "args": ["--game", profile, *plugin_args, "--cell", cell], "rows": by_cell[cell]})
        by_ws = defaultdict(set)
        for r in mine:
            if r["area"][0] == "e":
                by_ws[r["area"][1]].add((r["area"][2], r["area"][3]))
        for ws in sorted(by_ws):
            for (cx, cy) in sorted(cover(by_ws[ws])):
                inside = [r for r in mine if r["area"][0] == "e" and r["area"][1] == ws
                          and max(abs(r["area"][2] - cx), abs(r["area"][3] - cy)) <= EXTERIOR_RADIUS]
                out.append({"id": f"{plugin}/{ws}@{cx},{cy}", "game": game, "plugin": plugin, "arm": arm,
                            "kind": "exterior", "chain": chain,
                            "args": ["--game", profile, *plugin_args, "--wrld", ws, "--grid", f"{cx},{cy}",
                                     "--radius", str(EXTERIOR_RADIUS)], "rows": inside})
    return out

# --- one engine ---------------------------------------------------------------------------------------------------

def dbg(port, *cmds, timeout=180):
    env = dict(os.environ, BYRO_DEBUG_PORT=str(port))
    r = subprocess.run([DBG], input="\n".join(cmds) + "\nquit\n", capture_output=True, text=True,
                       cwd=ROOT, timeout=timeout, env=env)
    return r.stdout.replace("\\n", "\n")  # some replies arrive as one quoted line with literal \n

def entity_count(port):
    m = re.search(r"Entities: (\d+)", dbg(port, "stats", timeout=60))
    return int(m.group(1)) if m else -1

def volume_ids(port):
    return [int(m) for m in re.findall(r"Entity (\d+)", dbg(port, "entities FogVolume", timeout=60))]

def refr_of_volumes(port, ids):
    """volume id -> (plugin hi32, local id) of the REFR above it, or None for fog no placement made."""
    found = {}
    for k in range(0, len(ids), 40):
        out = dbg(port, *[f"mesh.info {i}" for i in ids[k:k + 40]])
        heads = list(re.finditer(r"Entity (\d+)[ :(]", out))
        for n, h in enumerate(heads):
            blk = out[h.start(): heads[n + 1].start() if n + 1 < len(heads) else len(out)]
            m = re.search(r"REFR FormID:\s+0x([0-9A-Fa-f]+)\s+\(plugin uuid hi32 = 0x([0-9A-Fa-f]+)\)", blk)
            found[int(h.group(1))] = (int(m.group(2), 16), int(m.group(1), 16)) if m else None
    return found

def settle(port):
    """Streaming can outlast the first frames: wait until the entity and fog-volume counts stop changing."""
    last, same, t0 = None, 0, time.time()
    while time.time() - t0 < SETTLE_MAX_S:
        now = (entity_count(port), len(volume_ids(port)))
        same = same + 1 if now == last else 0
        if same >= 2:
            return now
        last = now
        time.sleep(1.5)
    return last

def run_target(t):
    log_path = OUT / "logs" / (re.sub(r"[^A-Za-z0-9_.@,-]", "_", t["id"]) + ".log")
    rec = {"id": t["id"], "game": t["game"], "plugin": t["plugin"], "arm": t["arm"], "kind": t["kind"],
           "rows": [r["key"] for r in t["rows"]]}
    why = port_refusal(PORT, 30.0)
    if why:
        rec.update(status="port-refused", why=why)
        return rec
    env = dict(os.environ, BYRO_DEBUG_SERVER="1", BYRO_DEBUG_PORT=str(PORT), RUST_LOG="warn",
               BYROREDUX_GAMES_ROOT=games_root(t["game"]),
               BYROREDUX_SETTINGS_PATH=str(OUT / "logs" / "settings.toml"))
    for v in ("DISPLAY", "WAYLAND_DISPLAY", "XDG_SESSION_TYPE"):
        env.pop(v, None)
    log = log_path.open("w")
    cmd = ["xvfb-run", "-a", "--server-args=-screen 0 640x360x24", BIN, *t["args"], "--bench-frames", "30",
           "--bench-hold", "--fly", "--window-size", "640x360"]
    t0 = time.time()
    proc = subprocess.Popen(cmd, cwd=ROOT, env=env, stdout=log, stderr=subprocess.STDOUT, start_new_session=True)
    held = False
    try:
        while HELD_NOTICE not in log_path.read_text(errors="replace"):
            if proc.poll() is not None:
                rec["status"] = "boot-failed"
                rec["why"] = " | ".join(l for l in log_path.read_text(errors="replace").splitlines()[-3:])[:300]
                return rec
            if time.time() - t0 > BOOT_TIMEOUT_S:
                rec["status"] = "boot-timeout"
                return rec
            time.sleep(0.5)
        held = True
        rec["boot_s"] = round(time.time() - t0, 1)
        entities, n_volumes = settle(PORT)
        ids = volume_ids(PORT)
        refs = refr_of_volumes(PORT, ids)
        want = {hi32(p): p.lower() for p in t["chain"]}
        keys = {r["key"] for r in t["rows"]}
        hits, other, loose = set(), 0, 0
        for vid, ref in refs.items():
            if ref is None:
                loose += 1
                continue
            plugin = want.get(ref[0])
            key = f"{plugin}:{ref[1]:06X}" if plugin else None
            if key in keys:
                hits.add(key)
            else:
                other += 1
        rec.update(status="ok", entities=entities, volumes=len(ids), other_refr_volumes=other, cell_fog_volumes=loose,
                   hits=sorted(hits), total_s=round(time.time() - t0, 1))
        if entities < FEW_ENTITIES:
            rec["flag"] = f"only {entities} entities after the settle"
        return rec
    except subprocess.TimeoutExpired:
        rec["status"] = "dbg-timeout"
        return rec
    finally:
        # engine.quit reaches whoever holds the port. Only this run's engine gets it: one
        # that said it holds the port, and is still alive.
        if held and proc.poll() is None:
            try:
                dbg(PORT, "engine.quit", timeout=30)
            except Exception:
                pass
            time.sleep(2)
        # xvfb-run and the engine belong to this private session.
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
        port_refusal(PORT, 30.0)  # the engine can outlive xvfb-run by a moment; the next boot checks the port again

# --- the summary ----------------------------------------------------------------------------------------------------

def summarize(games_rows, results):
    done = {}
    for rec in results:
        done[rec["id"]] = rec          # the last run of a target wins
    lines, out_json = [], {}
    for game in SELECTED:
        rows, targets = games_rows[game]
        measured_keys, hit_keys = set(), set()
        for t in targets:
            rec = done.get(t["id"])
            if rec and rec["status"] == "ok":
                measured_keys.update(r["key"] for r in t["rows"])
                hit_keys.update(rec["hits"])
        base = GAMES[game][2]
        lines.append(f"\n### {game}\n")
        lines.append("| Arm | Where | Placed | In a booted target | Converted | Ratio | Of booted |")
        lines.append("|---|---|---:|---:|---:|---:|---:|")
        out_json[game] = {}
        for arm, pick in (("base", lambda r: r["plugin"] == base), ("dlc", lambda r: r["plugin"] != base),
                          ("both", lambda r: True)):
            for where, wpick in (("interior", lambda r: r["kind"] == "interior"),
                                 ("exterior", lambda r: r["kind"] != "interior"), ("all", lambda r: True)):
                sel = {r["key"]: r for r in rows if pick(r) and wpick(r)}
                if not sel:
                    continue
                placed, booted = len(sel), sum(1 for k in sel if k in measured_keys)
                conv = sum(1 for k in sel if k in hit_keys)
                out_json[game][f"{arm}/{where}"] = {"placed": placed, "booted": booted, "converted": conv}
                lines.append(f"| {arm} | {where} | {placed} | {booted} | {conv} | {100 * conv / placed:.1f} % "
                             f"| {(f'{100 * conv / booted:.1f} %' if booted else 'n/a')} |")
        lines.append("")
        lines.append("Per plugin (placed / converted):")
        per = defaultdict(lambda: [0, 0, 0])
        for r in rows:
            p = per[r["plugin"]]
            p[0] += 1
            p[1] += r["key"] in measured_keys
            p[2] += r["key"] in hit_keys
        lines.append("  " + "; ".join(f"{k} {v[2]} / {v[0]}" + (f" ({v[1]} booted)" if v[1] != v[0] else "")
                                     for k, v in per.items()))
        gated = [r for r in rows if r["disabled"] or r["xesp"]]
        lines.append(f"\nInitially disabled or enable-parent-gated placements: {len(gated)}, converted "
                     f"{sum(1 for r in gated if r['key'] in hit_keys)}; the rest: {len(rows) - len(gated)}, converted "
                     f"{sum(1 for r in rows if not (r['disabled'] or r['xesp']) and r['key'] in hit_keys)}.")
        by_model = defaultdict(lambda: [0, 0])
        for r in rows:
            by_model[r["model"]][0] += 1
            by_model[r["model"]][1] += r["key"] in hit_keys
        short = sorted(((v[0] - v[1], m, v) for m, v in by_model.items() if v[0] > v[1]), reverse=True)[:12]
        if short:
            lines.append("\nModels with unconverted placements (unconverted, model, converted / placed):")
            lines += [f"  {n:5d}  {m}  {v[1]} / {v[0]}" for n, m, v in short]
        bad = [rec for rec in done.values() if rec["game"] == game and rec["status"] != "ok"]
        if bad:
            lines.append(f"\nTargets that did not boot ({len(bad)}):")
            lines += [f"  {rec['id']}: {rec['status']} {rec.get('why', '')[:120]}" for rec in bad[:40]]
        flagged = [rec for rec in done.values() if rec["game"] == game and rec.get("flag")]
        if flagged:
            lines.append(f"\nFlagged boots ({len(flagged)}): " + "; ".join(f"{r['id']} ({r['flag']})" for r in flagged[:20]))
    text = "\n".join(lines)
    (OUT / "summary.md").write_text(text + "\n")
    (OUT / "summary.json").write_text(json.dumps(out_json, indent=1))
    return text

# --- run --------------------------------------------------------------------------------------------------------------

missing = [g for g in SELECTED if not data_dir(g).is_dir()]
for g in missing:
    print(f"SKIP: {g} data not found at {data_dir(g)}", file=sys.stderr)
SELECTED = [g for g in SELECTED if g not in missing]
if not SELECTED:
    sys.exit(77)
if "fnv" in SELECTED:
    refuse_unvanilla_fnv()
(OUT / "logs").mkdir(exist_ok=True)
results_path = OUT / "results.jsonl"
results = [json.loads(l) for l in results_path.read_text().splitlines()] if results_path.exists() else []

games_rows = {}
for game in SELECTED:
    rows, masters = read_census(game)
    games_rows[game] = (rows, targets_for(game, rows, masters))
(OUT / "census" / "done").write_text("ok\n")
total = sum(len(t) for _, t in games_rows.values())
print(f"census: " + ", ".join(f"{g} {len(r)} placements in {len(t)} targets" for g, (r, t) in games_rows.items())
      + f" ({total} boots)", flush=True)

failed = 0
if not SUMMARY_ONLY:
    finished = {rec["id"] for rec in results if rec["status"] == "ok"}
    ran = 0
    for game in SELECTED:
        for t in games_rows[game][1]:
            if t["id"] in finished or (ONLY and not any(s.lower() in t["id"].lower() for s in ONLY)):
                continue
            if LIMIT and ran >= LIMIT:
                break
            ran += 1
            rec = run_target(t)
            with results_path.open("a") as fh:
                fh.write(json.dumps(rec) + "\n")
            results.append(rec)
            failed += rec["status"] != "ok"
            print(f"[{game}] {t['id']} {rec['status']}"
                  + (f": {len(rec['hits'])} / {len(t['rows'])} converted, {rec['volumes']} volumes, {rec['boot_s']} s boot"
                     if rec["status"] == "ok" else f" {rec.get('why', '')[:100]}")
                  + (f" [{rec['flag']}]" if rec.get("flag") else ""), flush=True)

print(summarize(games_rows, results))
print(f"\nresults.jsonl, summary.md, census/ and logs/ are in {OUT}")
sys.exit(1 if failed else 0)
PY
