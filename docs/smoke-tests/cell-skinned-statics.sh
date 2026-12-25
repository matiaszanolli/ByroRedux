#!/usr/bin/env bash
# Cell-placed skinned statics (docs/prd/cell-skinned-statics.md §7.2 items 5, 6, 9 and 10;
# #7741 and #7742).
#
# Boots each game's census reference cell (docs/engine/cell-skinned-census.md §3) and requires
# `skin.coverage` to report bound cell placements, no rigid fallback (the census predicts none in
# these cells) and every dispatched skin refit. On the FNV exterior it then moves the camera far
# enough for the reference cell to stream out and requires the bound count to fall and a bone's node
# entity to be gone (item 9).
#
# On each game's sequence reference it then requires a frame pair whose bone palette changes and no
# unresolved channel target that names a bone (item 6). The FO4 reference plays a 1.07 s one-shot
# that is over before a held frame can be queried, so the gate first rewinds that placement's own
# player and slows it over the debug protocol (needs python3). On the FO4 and Skyrim SE graph
# references it requires the pose to hold, sends the graph an event, and requires it to change
# (item 10).
#
#   docs/smoke-tests/cell-skinned-statics.sh [fnv|fo3|fo4|oblivion|skyrim|all]
#
# Exit 77 when the data for every selected game is missing. Screenshots and logs stay in the
# printed directory; the PASS says nothing about how they look.
set -euo pipefail
# Measure the shipped game, not the installed mods (#8110).
source "$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)/lib/fnv_data.sh"
use_vanilla_fnv

PORT="${BYRO_DEBUG_PORT:-19887}"
TIMEOUT="${BYROREDUX_SMOKE_TIMEOUT:-600}"
BIN="${BYRO_ENGINE_BIN:-target/release/byroredux}"
DBG="${BYRO_DBG_BIN:-target/release/byro-dbg}"
LOG_DIR="$(mktemp -d /tmp/byro-cell-skin.XXXXXX)"
engine_pid=""

stop_engine() {
    if [[ -n "$engine_pid" ]]; then
        kill -TERM "$engine_pid" 2>/dev/null || true
        wait "$engine_pid" 2>/dev/null || true
        engine_pid=""
    fi
}
trap stop_engine EXIT
trap 'exit 130' INT
trap 'exit 143' TERM

fail() {
    echo "smoke[cell-skinned-statics]: FAIL -- $*" >&2
    echo "artifacts: $LOG_DIR" >&2
    exit 1
}

if ss -ltn "sport = :$PORT" | grep -q LISTEN; then
    fail "port $PORT already occupied; refusing to attach to another session"
fi
# Called from boot, so a runner without game data skips instead of building.
ensure_binaries() {
    [[ -x "$BIN" && -x "$DBG" ]] && return 0
    cargo build --release --offline --quiet -p byroredux -p byro-dbg || fail "release build failed"
}

debug_command() {
    timeout "$TIMEOUT" env BYRO_DEBUG_PORT="$PORT" "$DBG" >"$2" 2>&1 <<EOF
$1
.quit
EOF
}

# boot <name> <engine args...>
boot() {
    local name="$1"
    shift
    ensure_binaries
    env BYRO_DEBUG_PORT="$PORT" BYRO_DEBUG_SERVER=1 \
        BYROREDUX_SETTINGS_PATH="$LOG_DIR/$name.settings.toml" \
        RUST_LOG="${RUST_LOG:-warn}" \
        "$BIN" "$@" --bench-frames 120 --bench-hold \
        >"$LOG_DIR/$name.stdout" 2>"$LOG_DIR/$name.stderr" &
    engine_pid=$!
    local deadline=$((SECONDS + TIMEOUT))
    until grep -Fq 'bench-hold:' "$LOG_DIR/$name.stderr"; do
        kill -0 "$engine_pid" 2>/dev/null || fail "$name: engine exited before bench-hold ($(tail -5 "$LOG_DIR/$name.stderr"))"
        (( SECONDS < deadline )) || fail "$name: timeout waiting for bench-hold"
        sleep 0.5
    done
    sleep 3
}

# byro-dbg prints a command's output as one quoted string with literal `\n`.
coverage() {
    debug_command "skin.coverage" "$2.raw" || fail "$1: skin.coverage unavailable"
    sed 's/\\n/\n/g' "$2.raw" >"$2"
}

bound_count() { sed -nE 's/.*cell_bound_placements += ([0-9]+).*/\1/p' "$1" | head -1; }
fallback_count() { sed -nE 's/.*cell_rigid_fallbacks += ([0-9]+).*/\1/p' "$1" | head -1; }
slots_active() { sed -nE 's/.*slots_active += ([0-9]+).*/\1/p' "$1" | head -1; }

# check <name>
check() {
    local name="$1" log="$LOG_DIR/$1.coverage" bound fallbacks
    coverage "$name" "$log"
    bound="$(bound_count "$log")"
    fallbacks="$(fallback_count "$log")"
    [[ -n "$bound" ]] || fail "$name: skin.coverage has no cell_bound_placements line"
    (( bound > 0 )) || fail "$name: no bound cell placement"
    [[ "$fallbacks" == 0 ]] || fail "$name: $fallbacks rigid fallbacks, the census predicts none"
    grep -q 'coverage: full' "$log" || fail "$name: not every skin refit ($(grep -i coverage "$log" | tail -1))"
    grep -E 'slots_active|cell_bound|cell_rigid|coverage:' "$log" | sed "s/^/smoke[cell-skinned-statics] $name:/"
    debug_command "screenshot cell-skin-$name.png" "$LOG_DIR/$name.shot" || true
}

# lines <out> <commands>: byro-dbg's replies with their line breaks restored.
lines() {
    debug_command "$2" "$1.raw" || fail "byro-dbg failed: $2"
    sed 's/\\n/\n/g' "$1.raw" >"$1"
}

# mesh_ids <name> <mesh-name regex>: skinned mesh entities from skin.list.
mesh_ids() { awk -v re="$2" '$1 ~ /^[0-9]+$/ && tolower($4) ~ re { print $1 }' "$LOG_DIR/$1.list"; }

# dump <out> <mesh ids...>
dump() {
    local out="$1" id commands=""
    shift
    for id in "$@"; do commands+="skin.dump $id"$'\n'; done
    lines "$out" "${commands%$'\n'}"
}

# poses <dump a> <dump b> <regex every bone of a mesh must match>
# Over the cell-bound meshes: how many changed a palette row, the channels their placements play, and
# any unresolved target that is one of their bones. Prints `moved meshes channels lost roots`.
poses() {
    python3 -I - "$@" <<'PY'
import re, sys

def parse(path):
    meshes, mesh = {}, None
    for line in open(path, errors="replace"):
        if m := re.search(r"SkinnedMesh dump for entity (\d+)", line):
            mesh = meshes[m[1]] = {"bones": {}, "palette": [], "placement": None}
        elif mesh is None:
            continue
        elif m := re.search(r"cell placement: entity (\d+), (\d+) transform channels playing, unresolved \d+(?:: (.*?))?\"?\s*$", line):
            mesh["placement"] = (m[1], int(m[2]), [n.strip().lower() for n in (m[3] or "").split(",") if n.strip()])
        elif m := re.match(r"\s+(\d+)\s+\d+\s+(.+?)\s+\(", line):
            mesh["bones"][m[1]] = m[2].strip().lower()
        elif line.lstrip().startswith("palette:"):
            mesh["palette"].append(line.strip().rstrip('"'))
    return meshes

a, b, pattern = parse(sys.argv[1]), parse(sys.argv[2]), re.compile(sys.argv[3], re.I)
chosen = [e for e, m in a.items() if m["placement"] and m["bones"] and all(pattern.search(n) for n in m["bones"].values())]
moved = sum(a[e]["palette"] != b.get(e, {}).get("palette") for e in chosen)
placements = {a[e]["placement"][0]: a[e]["placement"] for e in chosen}
channels = sum(p[1] for p in placements.values())
# Per placement: a node one model variant skins to need not exist on another.
lost = sorted({n for e in chosen for n in a[e]["bones"].values() if n in a[e]["placement"][2]})
print(moved, len(chosen), channels, ",".join(lost).replace(" ", "_") or "-", ",".join(placements) or "-")
PY
}

# rewind <name> <placement roots, comma separated>: play those placements' players again at a tenth
# of the speed.
rewind() {
    local ids
    lines "$LOG_DIR/$1.players" "entities(AnimationPlayer)"
    ids="$(grep -oE 'Entity [0-9]+' "$LOG_DIR/$1.players" | awk '{ print "inspect " $2 }')"
    lines "$LOG_DIR/$1.inspect" "$ids"
    python3 -I - "$PORT" "$LOG_DIR/$1.inspect" "$2" <<'PY' || fail "$1: could not rewind the players"
import json, re, socket, struct, sys

port, path, roots = int(sys.argv[1]), sys.argv[2], {int(r) for r in sys.argv[3].split(",")}
players = [int(m[1]) for m in re.finditer(r"Entity (\d+):\s*AnimationPlayer:\s*(\{.*?\})", open(path).read(), re.S)
           if json.loads(m[2])["root_entity"] in roots]
assert players, "no AnimationPlayer on those placements"
with socket.create_connection(("127.0.0.1", port), timeout=30) as engine:
    reply = engine.makefile("rb")
    for player in players:
        for field, value in (("speed", 0.1), ("local_time", 0.0)):
            body = json.dumps({"cmd": "set_field", "entity": player, "component": "AnimationPlayer",
                               "path": field, "value": value}).encode()
            engine.sendall(struct.pack(">I", len(body)) + body)
            answer = reply.read(struct.unpack(">I", reply.read(4))[0]).decode()
            assert "error" not in answer.lower(), answer
PY
}

# sequence <name> <mesh-name regex> <bone regex> [rewind]: PRD §7.2 item 6.
sequence() {
    local name="$1" out="$LOG_DIR/$1.seq" ids moved meshes channels lost roots
    lines "$LOG_DIR/$name.list" "skin.list"
    mapfile -t ids < <(mesh_ids "$name" "$2")
    (( ${#ids[@]} > 0 )) || fail "$name: skin.list has no reference mesh matching $2"
    if [[ "${4:-}" == rewind ]]; then
        dump "$out.a" "${ids[@]}"
        read -r _ _ _ _ roots < <(poses "$out.a" "$out.a" "$3")
        rewind "$name" "$roots"
    fi
    dump "$out.a" "${ids[@]}"
    sleep 1
    dump "$out.b" "${ids[@]}"
    read -r moved meshes channels lost roots < <(poses "$out.a" "$out.b" "$3")
    echo "smoke[cell-skinned-statics] $name: sequence reference: $moved of $meshes meshes moved, $channels channels, unresolved bone channels: $lost"
    (( channels > 0 )) || fail "$name: nothing plays on the reference placement"
    [[ "$lost" == - ]] || fail "$name: unresolved bone channels: $lost"
    (( moved > 0 )) || fail "$name: no bone moved between the two frames"
}

# graph <name> <mesh-name regex> <event>: PRD §7.2 item 10.
graph() {
    local name="$1" out="$LOG_DIR/$1.graph" id root moved=0 meshes sample
    lines "$LOG_DIR/$name.list" "skin.list"
    id="$(mesh_ids "$name" "$2" | head -1)"
    [[ -n "$id" ]] || fail "$name: skin.list has no graph reference mesh matching $2"
    root="$(awk -v id="$id" '$1 == id { print $3 }' "$LOG_DIR/$name.list")"
    local ids
    mapfile -t ids < <(awk -v root="$root" '$1 ~ /^[0-9]+$/ && $3 == root { print $1 }' "$LOG_DIR/$name.list")
    dump "$out.rest" "${ids[@]}"
    sleep 1
    dump "$out.still" "${ids[@]}"
    read -r moved meshes _ < <(poses "$out.rest" "$out.still" .)
    (( meshes > 0 && moved == 0 )) || fail "$name: the graph reference is not at rest before $3 ($moved of $meshes moving)"
    lines "$out.event" "anim.event $root $3"
    grep -q accepted "$out.event" || fail "$name: the graph did not accept $3"
    for sample in {1..20}; do
        dump "$out.after" "${ids[@]}"
        read -r moved meshes _ < <(poses "$out.rest" "$out.after" .)
        (( moved > 0 )) && break
        sleep 0.25
    done
    echo "smoke[cell-skinned-statics] $name: graph reference: $moved of $meshes meshes left rest after $3"
    (( moved > 0 )) || fail "$name: no bone moved after $3"
}

ran=0
selected="${1:-all}"
wanted() { [[ "$selected" == all || "$selected" == "$1" ]]; }
have() { local f; for f in "$@"; do [[ -f "$f" ]] || { echo "smoke[cell-skinned-statics]: SKIP -- missing $f"; return 1; }; done; }

STEAM="${BYRO_STEAM_COMMON:-/mnt/data/SteamLibrary/steamapps/common}"
FNV="${BYROREDUX_FNV_DATA:-$STEAM/Fallout New Vegas/Data}"
FO3="${BYROREDUX_FO3_DATA:-$STEAM/Fallout 3 goty/Data}"
FO4="${BYROREDUX_FO4_DATA:-$STEAM/Fallout 4/Data}"
OBL="${BYROREDUX_OBLIVION_DATA:-$STEAM/Oblivion/Data}"
SSE="${BYROREDUX_SKYRIMSE_DATA:-$STEAM/Skyrim Special Edition/Data}"

if wanted fnv && have "$FNV/FalloutNV.esm"; then
    boot fnv --game fnv --wrld TheStripWorldNew --grid 0,-2 --radius 1
    check fnv
    sequence fnv '^nv_ncrflag' .
    before="$(bound_count "$LOG_DIR/fnv.coverage")"
    # A bone node of the flag (CSS-NODE-003): it must go with its cell.
    debug_command 'find("TTail1")' "$LOG_DIR/fnv.find" || fail "fnv: find failed"
    node="$(sed -nE 's/.*Entity ([0-9]+) .*TTail1.*/\1/p' "$LOG_DIR/fnv.find" | head -1)"
    [[ -n "$node" ]] || fail "fnv: the flag has no TTail1 node entity"
    slots_before="$(slots_active "$LOG_DIR/fnv.coverage")"
    # Twelve cells east: the reference grid is outside the load radius.
    debug_command "cam.pos 49152 4096 6000" "$LOG_DIR/fnv.move" || fail "fnv: cam.pos failed"
    sleep 30
    coverage fnv "$LOG_DIR/fnv.after"
    after="$(bound_count "$LOG_DIR/fnv.after")"
    slots_after="$(slots_active "$LOG_DIR/fnv.after")"
    echo "smoke[cell-skinned-statics] fnv: after streaming out, bound $before -> $after, slots $slots_before -> $slots_after"
    (( after < before )) || fail "fnv: bound placements did not fall after the cell streamed out"
    debug_command "inspect($node)" "$LOG_DIR/fnv.node" || fail "fnv: inspect failed"
    grep -q 'no registered components' "$LOG_DIR/fnv.node" || fail "fnv: node entity $node outlived its cell"
    echo "smoke[cell-skinned-statics] fnv: node entity $node despawned with its cell"
    stop_engine
    ran=$((ran + 1))
fi
if wanted skyrim && have "$SSE/Skyrim.esm"; then
    boot skyrim --game skyrim_se --cell AbandonedPrison01
    check skyrim
    sequence skyrim '^banner1_banner' .
    stop_engine
    if have "$SSE/Dragonborn.esm"; then
        boot skyrim-graph --game skyrim_se --master Skyrim.esm --master Update.esm --esm Dragonborn.esm \
            --wrld DLC2ApocryphaWorld --grid 10,4 --radius 1
        check skyrim-graph
        graph skyrim-graph '^tentacle01' Trigger01
        stop_engine
    fi
    ran=$((ran + 1))
fi
if wanted fo4 && have "$FO4/Fallout4.esm"; then
    boot fo4 --game fo4 --cell ArcjetSystems01
    check fo4
    # Two other models here share these bone names; their players are parked, so only the duffel bag's
    # can move them.
    sequence fo4 '^skinnedmesh' '^tracker_00[12]$' rewind
    graph fo4 '^workstationarmor' furnitureIdleFlavor1Slave
    stop_engine
    ran=$((ran + 1))
fi
if wanted oblivion && have "$OBL/Oblivion.esm"; then
    boot oblivion --game oblivion --cell ArenaMatchCell
    check oblivion
    sequence oblivion '^(upperbody|lowerbody|hand)' .
    stop_engine
    ran=$((ran + 1))
fi
if wanted fo3 && have "$FO3/Fallout3.esm" "$FO3/Zeta.esm"; then
    boot fo3 --game fo3 --master Fallout3.esm --esm Zeta.esm --cell DLC05Bridge --bsa "$FO3/Zeta - Main.bsa"
    check fo3
    sequence fo3 '^spinnerlightrays' '^lightbone'
    stop_engine
    ran=$((ran + 1))
fi

(( ran > 0 )) || { echo "smoke[cell-skinned-statics]: SKIP -- no game data"; exit 77; }
echo "smoke[cell-skinned-statics]: PASS ($ran games); artifacts: $LOG_DIR"
