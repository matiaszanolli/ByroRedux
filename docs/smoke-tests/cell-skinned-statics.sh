#!/usr/bin/env bash
# Cell-placed skinned statics, Phase 1 (docs/prd/cell-skinned-statics.md §7.2 items 5 and 9, #7741).
#
# Boots each game's census reference cell (docs/engine/cell-skinned-census.md §3) and requires
# `skin.coverage` to report bound cell placements, no rigid fallback (the census predicts none in
# these cells) and every dispatched skin refit. On the FNV exterior it then moves the camera far
# enough for the reference cell to stream out and requires the bound count to fall and a bone's node
# entity to be gone (item 9).
#
#   docs/smoke-tests/cell-skinned-statics.sh [fnv|fo3|fo4|oblivion|skyrim|all]
#
# Exit 77 when the data for every selected game is missing. Screenshots and logs stay in the
# printed directory; the PASS says nothing about how they look.
set -euo pipefail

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
    stop_engine
    ran=$((ran + 1))
fi
if wanted fo4 && have "$FO4/Fallout4.esm"; then
    boot fo4 --game fo4 --cell ArcjetSystems01
    check fo4
    stop_engine
    ran=$((ran + 1))
fi
if wanted oblivion && have "$OBL/Oblivion.esm"; then
    boot oblivion --game oblivion --cell ArenaMatchCell
    check oblivion
    stop_engine
    ran=$((ran + 1))
fi
if wanted fo3 && have "$FO3/Fallout3.esm" "$FO3/Zeta.esm"; then
    boot fo3 --game fo3 --master Fallout3.esm --esm Zeta.esm --cell DLC05Bridge --bsa "$FO3/Zeta - Main.bsa"
    check fo3
    stop_engine
    ran=$((ran + 1))
fi

(( ran > 0 )) || { echo "smoke[cell-skinned-statics]: SKIP -- no game data"; exit 77; }
echo "smoke[cell-skinned-statics]: PASS ($ran games); artifacts: $LOG_DIR"
