#!/usr/bin/env bash
# Memory Residency measurement driver (docs/prd/memory-residency.md §7.2, #7716).
#
# Boots each scene in the PRD's reference configuration, holds it, and records
# peak RSS (VmHWM), RSS after load (VmRSS at bench-hold), swap and process VRAM.
# It measures; it judges no budget.
#
# Usage: docs/smoke-tests/mem-residency.sh [scene ...]
#   scenes: fnv-interior skyrim-interior fo4-interior fnv-exterior oblivion fo3
#           starfield-cydonia starfield-markers
#   (default: all eight)
#
# Environment:
#   BYROREDUX_MEM_RUNS    runs per scene (default 1)
#   BYROREDUX_MEM_OUT     artifact directory (default: a fresh /tmp directory)
#   BYRO_BIN, BYRO_DBG_BIN  prebuilt binaries, for a control build; with neither
#                         set the script builds this checkout in release
#   BYRO_DEBUG_PORT       default 19881
#   BYROREDUX_GAMES_ROOT  the Steam `common` directory (the engine reads it too)
#   BYROREDUX_SMOKE_TIMEOUT  seconds to reach bench-hold (default 900)
#   BYROREDUX_MEM_SCREENSHOT  1: take a `screenshot` at bench-hold and keep it as
#                         <scene>.<run>.png, for A7's image parity (the delta
#                         between two control runs is the noise floor)
#   BYROREDUX_MEM_ARGS    extra engine arguments after the scene's, e.g.
#                         "--radius 4" for a `dhat-heap` exterior (recorded in
#                         results.tsv's header)
#
# A `dhat-heap` binary (MRS-TEL-003/-005) writes `dhat-heap.json` to the working
# directory at bench-hold; it is moved to <scene>.<run>.dhat-heap.json in the
# artifact directory, so scenes do not overwrite one another.
#
# Each scene also writes `collision.tsv` (A6): its `spawn-probe:` line and the
# `phys.shapes` census, to be compared against a control build's.
#
# Exit: 0 every requested scene measured; 1 a scene failed; 77 nothing could run
# (no xvfb-run, no nvidia-smi, or no data for any requested scene).
#
# A row whose `swap_mib` is not 0 was partly paged out: its RSS figures are low
# and must not be published.
set -euo pipefail
# Measure the shipped game, not the installed mods (#8110).
source "$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)/lib/fnv_data.sh"
use_vanilla_fnv

GATE=mem-residency
SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
ROOT_DIR="$(cd "$SCRIPT_DIR/../.." && pwd)"
# shellcheck source=lib/engine_process.sh
source "$SCRIPT_DIR/lib/engine_process.sh"
cd "$ROOT_DIR"

GAMES_ROOT="${BYROREDUX_GAMES_ROOT:-/mnt/data/SteamLibrary/steamapps/common}"
PORT="${BYRO_DEBUG_PORT:-19881}"
TIMEOUT="${BYROREDUX_SMOKE_TIMEOUT:-900}"
RUNS="${BYROREDUX_MEM_RUNS:-1}"
OUT="${BYROREDUX_MEM_OUT:-$(mktemp -d /tmp/byro-mem-residency.XXXXXX)}"
mkdir -p "$OUT"

# The reference configuration (PRD §7.2). Ray quality tier 3 is the top tier,
# pinned so the adaptive budget cannot differ between runs.
REFERENCE_ARGS=(--upscaler fsr3 --window-size 1280x720 --rt-test-ray-quality-tier 3
    --bench-frames 300 --bench-hold)
read -r -a EXTRA_ARGS <<<"${BYROREDUX_MEM_ARGS:-}"

ALL_SCENES=(fnv-interior skyrim-interior fo4-interior fnv-exterior oblivion fo3
    starfield-cydonia starfield-markers)

# Sets SCENE_DATA (a file whose absence skips the scene), SCENE_ARGS and
# SCENE_STREAMING. Camera poses are pinned here: a measurement must not move
# when a gate's fixture does. Texture streaming is off in the reference
# configuration, except A10 (PRD §7.2).
scene_args() {
    SCENE_STREAMING=off
    case "$1" in
        fnv-interior)
            SCENE_DATA="Fallout New Vegas/Data/FalloutNV.esm"
            SCENE_ARGS=(--game fnv --cell GSProspectorSaloonInterior
                --camera-pos 45,3576,741 --camera-forward 0.133,0,0.991) ;;
        skyrim-interior)
            SCENE_DATA="Skyrim Special Edition/Data/Skyrim.esm"
            SCENE_ARGS=(--game skyrim_se --cell WhiterunBanneredMare
                --camera-pos -116,226,982 --camera-forward 0,-0.29,0.96) ;;
        fo4-interior)
            SCENE_DATA="Fallout 4/Data/Fallout4.esm"
            SCENE_ARGS=(--game fo4 --cell MedTekResearch01
                --camera-pos -1578,120,-860 --camera-forward 0.513,0,0.859) ;;
        fnv-exterior)
            SCENE_DATA="Fallout New Vegas/Data/FalloutNV.esm"
            SCENE_ARGS=(--game fnv --wrld WastelandNV --grid 0,0
                --camera-pos 2048,8327.279,-1848 --camera-forward 0,-0.447214,-0.894427) ;;
        oblivion)
            SCENE_DATA="Oblivion/Data/Oblivion.esm"
            SCENE_ARGS=(--game oblivion --cell AnvilHeinrichOakenHallsHouse
                --camera-pos -515.197,118.145,-252.764 --camera-forward 0,0,1) ;;
        fo3)
            SCENE_DATA="Fallout 3 goty/Data/Fallout3.esm"
            SCENE_ARGS=(--game fo3 --cell MegatonPlayerHouse
                --camera-pos 2686.907,7539.991,-1904.447 --camera-forward 1,0,0) ;;
        starfield-cydonia)
            SCENE_DATA="Starfield/Data/Starfield.esm"
            SCENE_STREAMING=on
            SCENE_ARGS=(--game starfield --cell citycydoniamainlevel
                --camera-pos -2553,-1485,1443 --camera-forward 0.703,-0.105,0.703) ;;
        starfield-markers)
            SCENE_DATA="Starfield/Data/Starfield.esm"
            SCENE_ARGS=(--game starfield --cell aaaMarkers
                --camera-pos 208.6,1684.2,-1898.9 --camera-forward 1,0,0) ;;
        *) return 1 ;;
    esac
}

skip() {
    echo "smoke[$GATE]: SKIP -- $*" >&2
    exit 77
}
command -v xvfb-run >/dev/null || skip "xvfb-run not found"
command -v nvidia-smi >/dev/null || skip "nvidia-smi not found (process VRAM)"

if (($#)); then SCENES=("$@"); else SCENES=("${ALL_SCENES[@]}"); fi
for scene in "${SCENES[@]}"; do
    scene_args "$scene" || { echo "smoke[$GATE]: FAIL -- unknown scene '$scene'" >&2; exit 1; }
done

if [[ -z "${BYRO_BIN:-}" && -z "${BYRO_DBG_BIN:-}" ]]; then
    cargo build --release --quiet -p byroredux -p byro-dbg
fi
BIN="${BYRO_BIN:-$ROOT_DIR/target/release/byroredux}"
DBG="${BYRO_DBG_BIN:-$ROOT_DIR/target/release/byro-dbg}"

engine_wrapper=""
stop_engine() {
    smoke_stop_engine "$engine_wrapper"
    engine_wrapper=""
}
trap stop_engine EXIT
trap 'exit 130' INT
trap 'exit 143' TERM

status_kib() { # <pid> <field>
    awk -v field="$2:" '$1 == field { print $2 }' "/proc/$1/status" 2>/dev/null || true
}
# Both read their input to the end: a reader that stops early SIGPIPEs the
# writer, which pipefail and set -e turn into the script's exit (141).
process_vram_mib() { # <pid>
    nvidia-smi -q -d PIDS | awk -v pid="$1" '
        /Process ID/ { found = ($NF == pid) }
        found && !done && /Used GPU Memory/ { print $(NF - 1); done = 1 }'
}
bench_field() { # <log> <key>
    grep -m1 '^bench:' "$1" | tr ' ' '\n' | awk -v key="$2=" '!done && index($0, key) == 1 {
        print substr($0, length(key) + 1); done = 1 }'
}

RESULTS="$OUT/results.tsv"
COLLISION="$OUT/collision.tsv"
printf 'scene\trun\tspawn_probe\tphys_shapes\n' >"$COLLISION"
{
    # The checkout, which is not the build a BYRO_BIN run measures.
    echo "# checkout=$(git rev-parse --short HEAD) dirty=$(git status --porcelain --untracked-files=no | wc -l)"
    echo "# binary=$BIN"
    echo "# extra_args=${EXTRA_ARGS[*]}"
    echo "# host_mem_available_mib=$(awk '/^MemAvailable:/ { print int($2 / 1024) }' /proc/meminfo)" \
        "host_swap_used_mib=$(awk '/^SwapTotal:/ { t = $2 } /^SwapFree:/ { f = $2 } END { print int((t - f) / 1024) }' /proc/meminfo)"
    printf 'scene\trun\tpeak_rss_mib\tload_rss_mib\tswap_mib\tvram_mib\tload_s\tentities\ttextures\tcamera_pos\tcamera_forward\n'
} >"$RESULTS"

failed=0
measured=0
for scene in "${SCENES[@]}"; do
    scene_args "$scene"
    if [[ ! -f "$GAMES_ROOT/$SCENE_DATA" ]]; then
        echo "smoke[$GATE]: skip $scene -- no $GAMES_ROOT/$SCENE_DATA" >&2
        continue
    fi
    for ((run = 1; run <= RUNS; run++)); do
        log="$OUT/$scene.$run.log"
        smoke_require_free_port "$PORT"
        started=$SECONDS
        # The reference configuration runs with texture streaming off (PRD
        # §7.2), except A10; the engine default is Auto, which streams FO4's
        # archives and Starfield's BA2 DX10 textures.
        printf 'version = 1\n[settings]\n"render.texture_streaming" = "%s"\n' \
            "$SCENE_STREAMING" >"$OUT/$scene.$run.settings.toml"
        # No Wayland: the window must open on xvfb, never on the desktop.
        env -u WAYLAND_DISPLAY -u XDG_SESSION_TYPE \
            BYRO_DEBUG_PORT="$PORT" BYRO_DEBUG_SERVER=1 \
            BYROREDUX_SETTINGS_PATH="$OUT/$scene.$run.settings.toml" \
            BYROREDUX_SAVE_DIR="$OUT/$scene.$run.saves" \
            xvfb-run -a "$BIN" "${SCENE_ARGS[@]}" "${REFERENCE_ARGS[@]}" "${EXTRA_ARGS[@]}" >"$log" 2>&1 &
        engine_wrapper=$!

        pid=""
        swap_peak=0
        reached=0
        while smoke_alive "$engine_wrapper"; do
            if [[ -z "$pid" ]]; then
                for child in $(smoke_descendants "$engine_wrapper"); do
                    [[ "$(ps -o comm= -p "$child" 2>/dev/null)" == byroredux ]] && pid="$child"
                done
            else
                swap="$(status_kib "$pid" VmSwap)"
                ((${swap:-0} > swap_peak)) && swap_peak="$swap"
            fi
            if grep -q '^bench-hold: ' "$log"; then reached=1; break; fi
            ((SECONDS - started < TIMEOUT)) || break
            sleep 0.25
        done

        if ((!reached)) || [[ -z "$pid" ]]; then
            echo "smoke[$GATE]: FAIL -- $scene run $run did not reach bench-hold (log: $log)" >&2
            failed=1
            stop_engine
            continue
        fi
        load_s=$((SECONDS - started))
        sleep 3
        load_rss="$(status_kib "$pid" VmRSS)"
        peak_rss="$(status_kib "$pid" VmHWM)"
        swap="$(status_kib "$pid" VmSwap)"
        ((${swap:-0} > swap_peak)) && swap_peak="$swap"
        vram="$(process_vram_mib "$pid")"
        printf 'tex.missing\n.quit\n' | BYRO_DEBUG_PORT="$PORT" timeout 60 "$DBG" \
            >"$OUT/$scene.$run.tex-missing.log" 2>&1 || true
        # A6 (MRS-COL-004, -005, MRS-G-003): the collision census and the spawn probe.
        printf 'phys.shapes\n.quit\n' | BYRO_DEBUG_PORT="$PORT" timeout 60 "$DBG" \
            >"$OUT/$scene.$run.phys-shapes.log" 2>&1 || true
        printf '%s\t%d\t%s\t%s\n' "$scene" "$run" \
            "$(grep -m1 -o 'spawn-probe: .*' "$log" || echo 'spawn-probe: absent')" \
            "$(grep -m1 -o 'phys.shapes: .*' "$OUT/$scene.$run.phys-shapes.log" || echo 'phys.shapes: absent')" \
            >>"$COLLISION"
        if [[ "${BYROREDUX_MEM_SCREENSHOT:-0}" == 1 ]]; then
            # The engine writes under its working directory's screenshots/.
            shot="mem-residency-$$-$scene-$run.png"
            printf 'screenshot %s\n.quit\n' "$shot" | BYRO_DEBUG_PORT="$PORT" timeout 60 "$DBG" \
                >"$OUT/$scene.$run.screenshot.log" 2>&1 || true
            mv "$ROOT_DIR/screenshots/$shot" "$OUT/$scene.$run.png" 2>/dev/null \
                || echo "smoke[$GATE]: no screenshot for $scene run $run (log: $OUT/$scene.$run.screenshot.log)" >&2
        fi
        stop_engine
        if grep -q '^bench: dhat heap profile written' "$log"; then
            mv "$ROOT_DIR/dhat-heap.json" "$OUT/$scene.$run.dhat-heap.json"
        fi

        printf '%s\t%d\t%d\t%d\t%d\t%s\t%d\t%s\t%s\t%s\t%s\n' "$scene" "$run" \
            "$((peak_rss / 1024))" "$((load_rss / 1024))" "$((swap_peak / 1024))" "${vram:-?}" "$load_s" \
            "$(bench_field "$log" entities)" "$(bench_field "$log" textures)" \
            "$(bench_field "$log" camera_pos)" "$(bench_field "$log" camera_forward)" | tee -a "$RESULTS"
        measured=$((measured + 1))
    done
done

echo "smoke[$GATE]: results in $RESULTS"
((failed)) && exit 1
((measured)) || skip "no data for any requested scene"
exit 0
