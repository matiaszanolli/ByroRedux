#!/usr/bin/env bash
# Cross-game exterior readiness smoke matrix and traversal gate
# (EX-01 / EX-05 / EX-06 / EX-08 / EX-09 / EX-10 / EX-11 / EX-17).
#
# Each installed profile loads a known populated exterior at radius 1, retains
# a deterministic screenshot plus engine/debug telemetry, and applies hard
# gates to scene population, exterior lighting state, image health, and crash
# diagnostics. Missing game data self-skips; artifacts are intentionally kept.
#
# Modes:
#   static    one settled view; population + image-health gates.
#   boundary  one-way `grid-cross`; each of three crossings must settle (EX-06).
#   soak      repeated out-and-back `grid-soak`; every CPU/GPU/runtime owner
#             must return to baseline and none may grow monotonically (EX-08).
#             The reversal is what exercises worker cancellation, partial-apply
#             cancellation, unload hysteresis, and stale-payload rejection — a
#             one-way traversal never reaches those paths. Ownership is sampled
#             engine-side at each return to origin (see `BenchCameraPath::
#             soak_cycle_completed`), so cycles bind to traversal phase rather
#             than to when this script happens to reconnect.
#   cycle     one settled exterior, then in-session sunrise/noon/night samples.
#             Every phase captures a PNG and gates the live clock, environment,
#             pre-tonemap finite counter, and canonical water ownership without
#             restarting the world or resetting its resources.
#   water     fixed real-data waterline poses per profile. Captures one
#             frame above and one below the same authored surface (plus the
#             ungated `water_term` / `water_normal` oracle views and the
#             gated `water_refl` reflection oracle at the surface pose),
#             then gates WATR provenance, canonical volume membership, current provenance,
#             image health, a material above/below visual delta (EX-13/W0),
#             and a live reflection-term floor (#4543).
#
# Usage:
#   docs/smoke-tests/m-exteriors.sh [fnv|fo3|fo3-wasteland|oblivion|skyrim|fo4|all] [static|boundary|soak|cycle|water]
#
# `fo3-wasteland` is a boundary-only profile: FO3's Wasteland from (0,0), the first fixture where FO3 draws
# object and tree LOD (the `fo3` fixture, MegatonWorld, authors neither). `all boundary` runs it too.
#
# Every profile has a frozen `water` fixture (FNV/Skyrim since W0; FO3,
# Oblivion and FO4 since W2).
#
# Useful overrides:
#   BYROREDUX_SMOKE_FRAMES=10
#   BYROREDUX_EXTERIOR_UPSCALER=taa|default|<mode>   (default taa; `default` = the engine's fsr3)
#   BYROREDUX_BOUNDARY_FRAMES=900
#   BYROREDUX_SOAK_FRAMES=1800
#   BYRO_DEBUG_PORT=9987
#   BYRO_CLOUD_SEED=0                    (default)
#   BYROREDUX_EXTERIOR_ARTIFACT_DIR=/tmp/exterior-smoke

set -euo pipefail
# Measure the shipped game, not the installed mods (#8110).
source "$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)/lib/fnv_data.sh"
use_vanilla_fnv

# ── the FO4 known-seam-crack exemption, as a pure decision ───────────
#
# #6458 — the `terrain-seams:` gate exempts the one localized crack stock
# Fallout4.esm ships (#3306): LAND (3,0)/(4,0), three mismatched vertices. Counts
# alone cannot tell that crack from a NEW 3-vertex crack elsewhere (a run where
# the known pair is not resident, or a mod that fixes it), so the exemption also
# requires the machine line's `first_dirty_pair` to be exactly that pair.
#
# Args:  <profile label> <pairs_dirty> <height_mismatch_vertices> <first_dirty_pair>
# Returns 0 when the dirty pair is the known vanilla crack.
fo4_known_seam_crack() {
    [[ "$1" == fo4 && "$2" == 1 && "$3" == 3 && "$4" == "3,0/4,0" ]]
}

# #6500 — the FO3 boundary fixture (MegatonWorld) trips the seam gate on authored data, not on a
# loader defect: 11 of the world's 16 cells carry their own LAND, 8 of them sit up to ~12 000 units
# from the Wasteland's at the same grid (a deliberate drop-off ring), and neighbouring own-LAND cells
# disagree on 28-33 of the 33 shared edge vertices (`inherit_parent_landscapes` lets an own LAND win;
# parent-wins would give 0 of 20 dirty pairs, own-wins 17 of 20). The owner chose to exempt it in the
# gate, as for #3306, and not to change which landscape draws (2026-11-10).
#
# Like #3306 this is not a tolerance (#7569): the exemption is the measured signature and nothing
# else, which is profile fo3, 5 dirty pairs, 160 vertices, and exactly these pairs in the line's
# `dirty_pair_list`. Naming only the first pair let any later pair through with it, and a footprint
# rule could reject nothing, since all 16 MegatonWorld cells are inside the footprint. Any other
# pair set, count or profile hard-fails, including a run that reads fewer dirty pairs.
#
# Args:  <profile label> <pairs_dirty> <height_mismatch_vertices> <dirty_pair_list "ax,ay/bx,by;...">
# Returns 0 when the dirty pairs are MegatonWorld's measured authored seams.
fo3_known_megaton_seams() {
    [[ "$1" == fo3 && "$2" == 5 && "$3" == 160 \
        && "$4" == "0,-8/0,-7;0,-7/0,-6;0,-7/1,-7;0,-6/1,-6;1,-7/1,-6" ]]
}

# ── #7585: which modes launch the engine with `--fly` ──
#
# A `--fly` run resolves to the FlyCam profile and never runs the spawn ground probe, so its `spawn-probe:` line
# is legitimately absent; every other mode loads an ESM exterior and must log it. The launch flags and the
# probe gate both read this, so they cannot disagree.
#
# Args:  <mode>
# Returns 0 when the mode passes `--fly`.
mode_flies() {
    [[ "$1" == boundary || "$1" == soak || "$1" == water ]]
}

# ── #7588: the weather the cycle mode forces, per profile ──
#
# The cycle's sun-response gate needs a weather the sun reads through. Region weather (VLM-REG) gives Skyrim's
# cycle cell its authored region weather, `SkyrimOvercastSnow` (region 0004D7FD), whose overcast sky
# legitimately barely responds to the clock (noon - night 0.007 of the 0.02 floor), so that profile forces
# Skyrim.esm's `SkyrimClear` (0x0000081A). Every other profile keeps its own weather (`none`).
#
# This was a global assigned in `skyrim_run`, so `all cycle` sent Skyrim's FormID to the FO4 session (a
# FormID that names nothing, or something else, in Fallout4.esm), and a value in the caller's environment
# reached every profile. A function of the profile cannot leak.
#
# Args:  <profile label>
# Prints the `weather.force` argument: a FormID, or `none`.
cycle_force_weather() {
    case "$1" in
        skyrim) echo "0x0000081A" ;;
        *)      echo "none" ;;
    esac
}

# ── DLOD-GATE-006: a family the profile's worldspace authors must be resident ──
#
# #6637 — `lod-coverage:` used to fail on overlaps, churn and `held_back`, but not on an absent
# family: a ring that never loaded read `resident=0` and passed. Which families a profile's
# worldspace authors and the engine draws today comes from the PRD `distant-lod-completion` §3.1
# matrix (the `lod_family_census` test pins the counts):
#   oblivion  terrain + placement + tree (no `.bto`; the TREE `.lod` groups draw since #6638)
#   fo3       terrain                    (MegatonWorld authors no `.dtl`; its object blocks are not pinned)
#   fo3-wasteland terrain + object + tree (`blocks\` quads and `.dtl` trees)
#   fnv       terrain + object           (no separate tree family)
#   skyrim    terrain + object + tree
#   fo4       terrain + object           (trees are baked into the `.bto`)
# A family listed here reading 0 is a hard failure; the families pending a later phase are
# reported as a WARN so they flip to required when their phase lands.
#
# Args:  <profile label> <terrain_resident> <object_resident> <placement_resident> <tree_resident>
# Prints the absent required families, space separated (empty when none).
lod_absent_families() {
    local label="$1" terrain="$2" object="$3" placement="$4" tree="$5" absent=""
    case "$label" in
        oblivion) (( terrain > 0 )) || absent+=" terrain"; (( placement > 0 )) || absent+=" placement"
                  (( tree > 0 )) || absent+=" tree" ;;
        fo3)      (( terrain > 0 )) || absent+=" terrain" ;;
        fo3-wasteland)
                  (( terrain > 0 )) || absent+=" terrain"; (( object > 0 )) || absent+=" object"
                  (( tree > 0 )) || absent+=" tree" ;;
        fnv)      (( terrain > 0 )) || absent+=" terrain"; (( object > 0 )) || absent+=" object" ;;
        skyrim)   (( terrain > 0 )) || absent+=" terrain"; (( object > 0 )) || absent+=" object"
                  (( tree > 0 )) || absent+=" tree" ;;
        fo4)      (( terrain > 0 )) || absent+=" terrain"; (( object > 0 )) || absent+=" object" ;;
    esac
    echo "${absent# }"
}

# ── DLOD-GATE-005 / #6639: the resident-boundary moat must be closed where a per-cell lever exists ──
#
# Skyrim and FO4 bake their level-4 object LOD one segment per cell (V6) and Skyrim its trees one file per
# 4x4 quad with per-tree positions, so a quad that straddles the resident boundary draws its non-resident
# cells and the moat reads 0. FO3 and FNV `blocks\` quads are holed per cell by triangle position
# (DLOD-OBJ-005), and since #7582's FO3/FNV follow-up the count skips cells under no authored `blocks\` quad
# (read from the archive index), so their object moat is failed too: FNV's west edge, (-18,0) at radius 3,
# read 43 such cells before and 0 after. The `fo3` fixture (MegatonWorld) authors no object LOD, so FO3's check
# is measured by the `fo3-wasteland` profile (248 object quads resident). Oblivion's tree ring is one unit per `.lod` cell, and a cell
# with no file resolves to a sentinel that covers it, so a nonzero tree moat is a real gap and is failed too
# (the boundary run reads 0 with 209 units resident). FO3's `.dtl` ring retires trees per cell (DLOD-TREE-008)
# and skips cells outside every authored `.dtl` file, so its tree moat is failed too; MegatonWorld authors no
# `.dtl`, so like FO3's object check it is measured on `fo3-wasteland` (12 tree units resident).
#
# Args:  <profile label>
# Prints the families whose moat must read 0 on this profile (empty when it is only reported).
lod_moat_gated_families() {
    case "$1" in
        skyrim)          echo "object tree" ;;
        fo3 | fo3-wasteland) echo "object tree" ;;
        fo4 | fnv)       echo "object" ;;
        oblivion)        echo "tree" ;;
    esac
}

# Args:  <profile label> <object_moat_cells> <tree_moat_cells>
# Prints the gated families whose moat is nonzero (empty when none).
lod_moat_violations() {
    local label="$1" object="$2" tree="$3" bad="" family
    for family in $(lod_moat_gated_families "$label"); do
        case "$family" in
            object) (( object == 0 )) || bad+=" object" ;;
            tree)   (( tree == 0 )) || bad+=" tree" ;;
        esac
    done
    echo "${bad# }"
}

if [[ "${1:-}" == "--self-test" ]]; then
    fails=0
    check_moat() {
        local want="$1"
        shift
        local got
        got="$(lod_moat_violations "$@")"
        if [[ "$got" != "$want" ]]; then
            echo "  self-test FAIL: lod_moat_violations($*) = '$got', want '$want'"
            fails=1
        else
            echo "  ok: lod_moat_violations($*) = '$got'"
        fi
    }
    echo "smoke[m-exteriors]: --self-test — DLOD-GATE-005 moat rule"
    check_moat "" skyrim 0 0
    check_moat "object" skyrim 3 0
    check_moat "tree" skyrim 0 2
    check_moat "object tree" skyrim 1 1
    check_moat "" fo4 0 0
    check_moat "object" fo4 5 0
    check_moat "object" fnv 52 0
    check_moat "object" fo3 15 0
    check_moat "tree" fo3 0 7
    check_moat "object tree" fo3-wasteland 2 3
    check_moat "" fnv 0 7
    check_moat "tree" oblivion 4 3
    check_moat "" oblivion 4 0
    check_gated() {
        local want="$1" got
        got="$(lod_moat_gated_families "$2")"
        if [[ "$got" != "$want" ]]; then
            echo "  self-test FAIL: lod_moat_gated_families($2) = '$got', want '$want'"
            fails=1
        else
            echo "  ok: lod_moat_gated_families($2) = '$got'"
        fi
    }
    check_gated "object tree" skyrim
    check_gated "object" fo4
    check_gated "object" fnv
    check_gated "object tree" fo3
    check_gated "object tree" fo3-wasteland
    check_gated "tree" oblivion
    check_families() {
        local want="$1"
        shift
        local got
        got="$(lod_absent_families "$@")"
        if [[ "$got" != "$want" ]]; then
            echo "  self-test FAIL: lod_absent_families($*) = '$got', want '$want'"
            fails=1
        else
            echo "  ok: lod_absent_families($*) = '$got'"
        fi
    }
    echo "smoke[m-exteriors]: --self-test — DLOD-GATE-006 absent-family rule"
    check_families "" skyrim 10 6 0 4
    check_families "tree" skyrim 10 6 0 0
    check_families "" fnv 8 5 0 0
    check_families "object" fnv 8 0 0 0
    check_families "" fo3 8 0 0 0
    check_families "terrain" fo3 0 0 0 0
    check_families "" fo3-wasteland 8 5 0 3
    check_families "object tree" fo3-wasteland 8 0 0 0
    check_families "" oblivion 6 0 3 5
    check_families "placement" oblivion 6 0 0 5
    check_families "tree" oblivion 6 0 3 0
    check_families "terrain object" fo4 0 0 0 0
    check() {
        local want="$1"
        shift
        local got=reject
        if fo4_known_seam_crack "$@"; then got=exempt; fi
        if [[ "$got" != "$want" ]]; then
            echo "  self-test FAIL: fo4_known_seam_crack($*) = $got, want $want"
            fails=1
        else
            echo "  ok: fo4_known_seam_crack($*) = $got"
        fi
    }
    echo "smoke[m-exteriors]: --self-test — FO4 known-seam-crack exemption"
    # The known vanilla crack, exactly.
    check exempt fo4 1 3 "3,0/4,0"
    # Same counts, different pair: a new crack must not hide behind the known one.
    check reject fo4 1 3 "7,2/8,2"
    check reject fo4 1 3 "3,0/3,1"
    check reject fo4 1 3 none
    # The right pair but a different signature, or a different profile.
    check reject fo4 1 4 "3,0/4,0"
    check reject fo4 2 3 "3,0/4,0"
    check reject fnv 1 3 "3,0/4,0"
    check3() {
        local want="$1"
        shift
        local got=reject
        if fo3_known_megaton_seams "$@"; then got=exempt; fi
        if [[ "$got" != "$want" ]]; then
            echo "  self-test FAIL: fo3_known_megaton_seams($*) = $got, want $want"
            fails=1
        else
            echo "  ok: fo3_known_megaton_seams($*) = $got"
        fi
    }
    echo "smoke[m-exteriors]: --self-test — FO3 MegatonWorld authored-seam exemption (#6500)"
    # The measured boundary run, exactly.
    megaton_pairs="0,-8/0,-7;0,-7/0,-6;0,-7/1,-7;0,-6/1,-6;1,-7/1,-6"
    check3 exempt fo3 5 160 "$megaton_pairs"
    # #7569 — a new pair that sorts after the Megaton pairs must not ride along with them.
    check3 reject fo3 6 161 "$megaton_pairs;2,-7/3,-7"
    check3 reject fo3 40 1320 "$megaton_pairs;10,-9/11,-9"
    # Same counts, one pair replaced; or only the first pair named.
    check3 reject fo3 5 160 "0,-8/0,-7;0,-7/0,-6;0,-7/1,-7;0,-6/1,-6;1,-6/2,-6"
    check3 reject fo3 5 160 "0,-8/0,-7"
    check3 reject fo3 5 160 none
    # The right pairs with another signature, fewer pairs, or no dirty pair at all.
    check3 reject fo3 5 161 "$megaton_pairs"
    check3 reject fo3 6 160 "$megaton_pairs"
    check3 reject fo3 4 127 "0,-8/0,-7;0,-7/0,-6;0,-7/1,-7;0,-6/1,-6"
    check3 reject fo3 0 0 none
    # Another profile.
    check3 reject fnv 5 160 "$megaton_pairs"
    check_flies() {
        local want="$1" mode="$2" got=no
        if mode_flies "$mode"; then got=yes; fi
        if [[ "$got" != "$want" ]]; then
            echo "  self-test FAIL: mode_flies($mode) = $got, want $want"
            fails=1
        else
            echo "  ok: mode_flies($mode) = $got"
        fi
    }
    check_weather() {
        local want="$1" label="$2" got
        got="$(cycle_force_weather "$label")"
        if [[ "$got" != "$want" ]]; then
            echo "  self-test FAIL: cycle_force_weather($label) = $got, want $want"
            fails=1
        else
            echo "  ok: cycle_force_weather($label) = $got"
        fi
    }
    echo "smoke[m-exteriors]: --self-test — the forced cycle weather is per profile (#7588)"
    check_weather 0x0000081A skyrim
    # `all cycle` runs FO4 after Skyrim: it must not inherit Skyrim's FormID, nor a caller's environment.
    CYCLE_FORCE_WEATHER=0x0000081A
    check_weather none fo4
    check_weather none fnv
    check_weather none fo3
    check_weather none oblivion
    unset CYCLE_FORCE_WEATHER
    echo "smoke[m-exteriors]: --self-test — which modes may lack a spawn-probe line (#7585)"
    check_flies yes boundary
    check_flies yes soak
    check_flies yes water
    # static and cycle load an ESM without --fly, so they must log the probe.
    check_flies no static
    check_flies no cycle
    if (( fails != 0 )); then
        echo "smoke[m-exteriors]: --self-test FAILED"
        exit 1
    fi
    echo "smoke[m-exteriors]: --self-test PASS"
    exit 0
fi

GAME="${1:-all}"
MODE="${2:-static}"
REPO_ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
ENGINE_BIN="$REPO_ROOT/target/release/byroredux"
DEBUG_BIN="$REPO_ROOT/target/release/byro-dbg"

FNV_DATA="${BYROREDUX_FNV_DATA:-/mnt/data/SteamLibrary/steamapps/common/Fallout New Vegas/Data}"
FO3_DATA="${BYROREDUX_FO3_DATA:-/mnt/data/SteamLibrary/steamapps/common/Fallout 3 goty/Data}"
OBLIVION_DATA="${BYROREDUX_OBLIVION_DATA:-/mnt/data/SteamLibrary/steamapps/common/Oblivion/Data}"
SKYRIM_DATA="${BYROREDUX_SKYRIMSE_DATA:-/mnt/data/SteamLibrary/steamapps/common/Skyrim Special Edition/Data}"
FO4_DATA="${BYROREDUX_FO4_DATA:-/mnt/data/SteamLibrary/steamapps/common/Fallout 4/Data}"

PORT="${BYRO_DEBUG_PORT:-9876}"
# smoke_require_free_port (#7660).
# shellcheck source=/dev/null
source "$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)/lib/engine_process.sh"
case "$MODE" in
    static)   BENCH_FRAMES="${BYROREDUX_SMOKE_FRAMES:-30}" ;;
    cycle)    BENCH_FRAMES="${BYROREDUX_SMOKE_FRAMES:-30}" ;;
    water)    BENCH_FRAMES="${BYROREDUX_SMOKE_FRAMES:-30}" ;;
    boundary) BENCH_FRAMES="${BYROREDUX_BOUNDARY_FRAMES:-900}" ;;
    # Six out-and-back traversals need materially more logical frames than the
    # single one-way pass; the clock also pauses on every boundary.
    soak)     BENCH_FRAMES="${BYROREDUX_SOAK_FRAMES:-1800}" ;;
    *)
        echo "Usage: $0 [fnv|fo3|fo3-wasteland|oblivion|skyrim|fo4|all] [static|boundary|soak|cycle|water]"
        exit 2
        ;;
esac
TIMEOUT_SECONDS="${BYROREDUX_SMOKE_TIMEOUT:-240}"
EXTERIOR_UPSCALER="${BYROREDUX_EXTERIOR_UPSCALER:-taa}"
# #4491 cycle-mode composite_term pixel floors ("sky responds to the sun"
# in pixels). MIN_SUN_DELTA: minimum noon-vs-night pre-tonemap mean luminance
# delta. NOON_MIN_SD: the ~10/255 (0.039) washout line — a noon frame flatter
# than this is the veil class, not a sky. Both are recalibratable via env if
# a fixture legitimately frames low contrast.
CYCLE_MIN_SUN_DELTA="${BYROREDUX_CYCLE_MIN_SUN_DELTA:-0.02}"
CYCLE_NOON_MIN_SD="${BYROREDUX_CYCLE_NOON_MIN_SD:-0.039}"
# Seconds to let sky/fog/exposure settle after each cycle-mode `time.set` before it is sampled (#6842).
CYCLE_SETTLE_SECONDS="${BYROREDUX_CYCLE_SETTLE_SECONDS:-8}"
ARTIFACT_DIR="${BYROREDUX_EXTERIOR_ARTIFACT_DIR:-$(mktemp -d /tmp/byro-exterior-smoke.XXXXXX)}"
export BYRO_CLOUD_SEED="${BYRO_CLOUD_SEED:-0}"
SUMMARY="$ARTIFACT_DIR/summary.tsv"
ACTIVE_PID=""
# #4489 — a data-less run must be distinguishable from a green one by exit
# code (README contract: missing game data is SKIP/77, never a pass).
SKIP_COUNT=0
RAN_COUNT=0

mkdir -p "$ARTIFACT_DIR"
printf '%s\n' "$BYRO_CLOUD_SEED" > "$ARTIFACT_DIR/cloud_seed.txt"
printf 'profile\tresult\tentities\tdraws\timage_mean\timage_stddev\tenv\tmissing_textures\tfailed_nifs\tcrossings\tfull_samples\tfull_max_ms\tfull_superseded\tlod_samples\tlod_max_ms\tlod_superseded\tframe_p50_ms\tframe_p95_ms\tframe_max_ms\townership\tground_probe\n' > "$SUMMARY"

cleanup_active () {
    if [[ -n "$ACTIVE_PID" ]] && kill -0 "$ACTIVE_PID" 2>/dev/null; then
        kill -TERM "$ACTIVE_PID" 2>/dev/null || true
        wait "$ACTIVE_PID" 2>/dev/null || true
    fi
    ACTIVE_PID=""
}
trap cleanup_active EXIT INT TERM

# Stale-SPIR-V preflight (#4738): a recompiled .spv does not reliably
# trigger a cargo rebuild, and the landed build.rs rerun-if-changed on
# shaders/** only dirties the crate — it does NOT recompile SPIR-V — so an
# edited-but-not-recompiled shader would silently ship stale artifacts.
# check-shader-artifacts.sh recompiles every first-party shader and fails
# on any byte drift, so no capture below can be judged through a stale
# shader (the #4490 / #4577 composite.frag class).
echo "exterior-smoke: checking shader artifacts are up to date"
"$REPO_ROOT/scripts/check-shader-artifacts.sh"

echo "exterior-smoke: building release engine and debug client"
cargo build --release --quiet -p byroredux -p byro-dbg

if ! command -v magick >/dev/null 2>&1; then
    echo "exterior-smoke: FAIL - ImageMagick 'magick' is required for the blank/white-out gate"
    exit 1
fi

profile_ready () {
    local label="$1"
    shift
    local missing=0
    local path
    for path in "$@"; do
        if [[ ! -f "$path" ]]; then
            echo "exterior-smoke[$label]: missing $path"
            missing=1
        fi
    done
    if (( missing != 0 )); then
        echo "exterior-smoke[$label]: SKIP - required game data is not installed"
        printf '%s\tSKIP\t-\t-\t-\t-\t-\t-\t-\t-\t-\t-\t-\t-\t-\t-\t-\t-\t-\t-\t-\n' "$label" >> "$SUMMARY"
        SKIP_COUNT=$((SKIP_COUNT + 1))
        return 1
    fi
    return 0
}

# Read one image's RGB mean/standard deviation into FRAME_MEAN/FRAME_STDDEV
# without gating. Shared by image_health's blank/white-out gate and the
# cycle-mode composite_term pixel invariant (#4491), which needs the raw
# stats of captures the blank-frame floors do not apply to.
frame_stats () {
    local image="$1"
    local mean_out stddev_out
    if [[ ! -s "$image" ]]; then
        return 1
    fi
    read -r mean_out stddev_out < <(
        magick "$image" -colorspace RGB \
            -format '%[fx:mean] %[fx:standard_deviation]\n' info:
    )
    FRAME_MEAN="$mean_out"
    FRAME_STDDEV="$stddev_out"
}

image_health () {
    local image="$1"
    if ! frame_stats "$image"; then
        return 1
    fi
    IMAGE_MEAN="$FRAME_MEAN"
    IMAGE_STDDEV="$FRAME_STDDEV"

    # Reject effectively black/white and near-solid frames. These thresholds
    # intentionally leave generous headroom for dark interiors accidentally
    # selected by bad WRLD wiring while catching the historical white-out.
    awk -v mean="$IMAGE_MEAN" -v sd="$IMAGE_STDDEV" \
        'BEGIN { exit !(mean > 0.01 && mean < 0.98 && sd > 0.005) }'
}

# Args: label, data_dir, worldspace, grid, entity_floor, draw_floor,
#       missing_tex_baseline, CLI args...
#
# `missing_tex_baseline` is the calibrated steady-state unique-missing-texture
# count for the profile's fixture on a healthy install; the script hard-fails
# at >= 2x it (#4508) because a checkerboard-placeholder × normal-map "chrome"
# frame passes every image/population gate while the texture pipeline is
# broken. Initial values: the legitimate FNV steady state is 1 entry (the
# `<no path, no material>` placeholder, see ROADMAP #chrome) and the
# historical chrome-class failure measured 39 unique on FNV, so the FNV-class
# ceilings land between the two; FO4 carries the largest corpus. Re-measure on
# a clean install before tightening.
run_profile () {
    local label="$1"
    local data_dir="$2"
    local worldspace="$3"
    local grid="$4"
    local entity_floor="$5"
    local draw_floor="$6"
    local missing_tex_baseline="$7"
    shift 7

    RAN_COUNT=$((RAN_COUNT + 1))

    local profile_dir="$ARTIFACT_DIR/$label"
    local stdout_log="$profile_dir/engine.stdout.log"
    local stderr_log="$profile_dir/engine.stderr.log"
    local debug_log="$profile_dir/debug.log"
    local screenshot="$profile_dir/frame.png"
    local command_file="$profile_dir/command.txt"
    local water_surface_pos="" water_submerged_pos="" water_look="" water_under_look=""
    local water_source="" water_requires_flow=0
    if [[ "$MODE" == water ]]; then
        case "$label" in
            fnv)
                # Lake Mead: full-detail WastelandNV CELL water, surface Y=2600.
                # Use the neighbouring open-water tile rather than the
                # crashed-aircraft placement in the fixture's centre.
                water_surface_pos="84000 2700 -55000"
                water_submerged_pos="84000 2450 -55000"
                water_look="45 -12"
                water_source="0x001009CA"
                ;;
            skyrim)
                # White River below Riverwood, authored RiverWaterFlowNE tile at
                # (5,-10), surface Y=-250. The former (3,-11) pose was frozen
                # while the LAND wet mask was mirrored north-south (09432157a);
                # that column is dry rock. Every pose below is chosen with
                # `water_fixture_probe` (plugin example): the whole 3x3 LAND
                # neighbourhood sits at least this far below the surface.
                water_surface_pos="22016 -50 40576"
                # #6843 — 130 units under the surface looking down read a uniform water column (linear stddev 0.014
                # under taa, 0.004 under fsr3, which smooths the noise under image_health's 0.005 floor). 50 under
                # the surface and looking 10 degrees up keeps the waterline in frame: 0.009-0.012 under fsr3, 0.032 taa.
                water_submerged_pos="22016 -300 40576"
                water_look="0 -15"
                water_under_look="0 10"
                water_source="0x000E717C"
                water_requires_flow=1
                ;;
            fo3)
                # Potomac at Wasteland (10,-9): explicit XCLW 10500, WATR
                # inherited from the WRLD (NAM2), open water >= 644 deep.
                water_surface_pos="44416 10700 34432"
                water_submerged_pos="44416 10250 34432"
                water_look="45 -12"
                # Underwater fog far is 700 BU: a downward view is uniformly
                # fogged, so look up through Snell's window instead (steeper
                # than ~41 degrees; shallower rays totally internally reflect
                # the riverbed back).
                water_under_look="45 70"
                water_source="0x00030009"
                ;;
            oblivion)
                # Tamriel (13,7): NAM2-only worldspace, sea level Z=0 by the
                # Oblivion GameVariant, open water >= 1352 deep.
                water_surface_pos="54400 200 -32384"
                water_submerged_pos="54400 -300 -32384"
                water_look="45 -12"
                water_source="0x00000018"
                ;;
            fo4)
                # Commonwealth (-4,11): explicit CELL XCWT ExtLakeWater, surface
                # Y=750, open water >= 590 deep.
                water_surface_pos="-12416 950 -46592"
                # #6843 — the surface is at about y=745 (the 500 pose reads depth 245), so that frame is a flat fogged
                # wash: linear stddev 0.008 on passing runs and 0.004 on one fsr3 run, against image_health's 0.005
                # floor (Skyrim's leg had the same failure). 650 is about 95 under: stddev 0.0105-0.011 under both
                # upscalers, waterline delta unchanged (0.012 fsr3, 0.025 taa, floor 0.01). Shallower poses
                # (700) and flatter looks raise the variance but pull the waterline delta under its floor on fsr3.
                water_submerged_pos="-12416 650 -46592"
                water_look="45 -12"
                # ExtLakeWater authors underwater fog -6400..1700: nearly
                # opaque from the eye outward, so look up through Snell's
                # window at the sky instead.
                water_under_look="45 70"
                water_source="0x000C8633"
                ;;
            *)
                echo "exterior-smoke[$label]: HARD FAIL - no frozen water fixture for this profile"
                return 1
                ;;
        esac
        : "${water_under_look:=$water_look}"
    fi
    # --upscaler taa in every mode (EXT-D7-2026-09-19-06 item 2, MANUAL
    # ACCEPTANCE): the FSR reactive / linear-compression ground-cover masks
    # (#4297) are therefore never exercised against the real upscaler on a
    # live frame here — their only guards are shader-text `contains` scans.
    # The rendered-mask verdict is human-only (EXAL-GC §12.14 upscaler
    # contract).
    #
    # #6642 / DLOD-DEPTH-005 — `BYROREDUX_EXTERIOR_UPSCALER` overrides that: `taa`
    # (the default, as above), `default` to omit the flag and take the engine's
    # own default (fsr3), or any other `--upscaler` value. The reversed-Z flip is
    # gated under both `taa` and `default`, because FSR3's `depth_inverted` flag is
    # one of the converted sites and only the real upscaler exercises it.
    # With a reused artifact directory an earlier run's frame would otherwise
    # pass the image gate (#7571). This gate does not read the held engine's
    # exit status.
    rm -f "$screenshot"
    local bench_args=(--bench-frames "$BENCH_FRAMES" --bench-hold --screenshot "$screenshot")
    if [[ "$EXTERIOR_UPSCALER" != default ]]; then
        bench_args+=(--upscaler "$EXTERIOR_UPSCALER")
    fi
    if [[ "$MODE" == boundary ]]; then
        bench_args+=(--bench-mode renderer-stepped --bench-camera grid-cross)
    elif [[ "$MODE" == soak ]]; then
        bench_args+=(--bench-mode renderer-stepped --bench-camera grid-soak)
    else
        bench_args+=(--bench-mode system-live)
    fi
    if mode_flies "$MODE"; then
        bench_args+=(--fly)
    fi
    mkdir -p "$profile_dir"

    printf 'BYRO_CLOUD_SEED=%q ' "$BYRO_CLOUD_SEED" > "$command_file"
    printf '%q ' "$ENGINE_BIN" "$@" "${bench_args[@]}" >> "$command_file"
    printf '\n' >> "$command_file"

    smoke_require_free_port "$PORT"
    echo "exterior-smoke[$label]: launching $worldspace $grid (artifacts: $profile_dir)"
    # #7587 — never read the developer's persisted settings: a stored `render.*` value would change this
    # profile's image, population and cycle-pixel gates (and `BYROREDUX_EXTERIOR_UPSCALER=default` means the
    # engine's own default only with an empty file). A fresh, absent file per run.
    local settings_file="$profile_dir/settings.toml"
    rm -f "$settings_file"
    (
        cd "$data_dir"
        env BYRO_DEBUG_PORT="$PORT" BYRO_DEBUG_SERVER=1 \
            BYROREDUX_SETTINGS_PATH="$settings_file" \
            RUST_LOG="${BYROREDUX_EXTERIOR_RUST_LOG:-info}" \
            "$ENGINE_BIN" "$@" "${bench_args[@]}"
    ) > "$stdout_log" 2> "$stderr_log" &
    ACTIVE_PID=$!

    local deadline=$(( $(date +%s) + TIMEOUT_SECONDS ))
    while ! grep -q '^bench-hold:' "$stderr_log" 2>/dev/null; do
        if ! kill -0 "$ACTIVE_PID" 2>/dev/null; then
            echo "exterior-smoke[$label]: HARD FAIL - engine exited before bench-hold"
            tail -40 "$stderr_log" || true
            wait "$ACTIVE_PID" 2>/dev/null || true
            ACTIVE_PID=""
            printf '%s\tFAIL\t0\t0\t-\t-\t-\t-\t-\t-\t-\t-\t-\t-\t-\t-\t-\t-\t-\t-\t-\n' "$label" >> "$SUMMARY"
            return 1
        fi
        if (( $(date +%s) > deadline )); then
            echo "exterior-smoke[$label]: HARD FAIL - timed out after ${TIMEOUT_SECONDS}s"
            cleanup_active
            printf '%s\tFAIL\t0\t0\t-\t-\t-\t-\t-\t-\t-\t-\t-\t-\t-\t-\t-\t-\t-\t-\t-\n' "$label" >> "$SUMMARY"
            return 1
        fi
        sleep 0.5
    done

    # 63c0aee3b/#5142: the debug server's `screenshot` command accepts
    # only a bare filename and writes under the engine cwd's screenshots/
    # dir (the game Data dir — the engine runs there by the CWD rule
    # above). Clear this mode's names first so a stale file from a
    # crashed earlier run cannot be collected as fresh; the session
    # heredocs below capture bare names and the collect loop after each
    # moves them into the profile dir the pixel gates read.
    local shot_name shot_dir="$data_dir/screenshots"
    mkdir -p "$shot_dir"
    case "$MODE" in
        cycle)
            for shot_name in sunrise sunrise-composite-term noon \
                noon-composite-term night night-composite-term \
                noon-2-composite-term; do
                rm -f "$shot_dir/$shot_name.png" "$profile_dir/$shot_name.png"
            done
            ;;
        water)
            for shot_name in water-surface water-term water-normal \
                water-refl water-underwater; do
                rm -f "$shot_dir/$shot_name.png" "$profile_dir/$shot_name.png"
            done
            ;;
    esac

    if [[ "$MODE" == cycle ]]; then
        # Per-phase composite_term captures (#4491): the pre-bloom,
        # pre-tonemap, linear view (SKYAL §4) so the pixel invariant below
        # gates sky assembly, not tone mapping or bloom. `render.debug final`
        # restores the ordinary view before the next phase's health sample.
        # #6612 — the cycle's default camera sits close to terrain in several profiles (Skyrim's, FO3's and FNV's
        # frames were a rock face or a wall with a door prompt): noon and night then differ by the dark surface's
        # shading alone, ~0.01 mean luminance, far under the invariant's floor, and the constant HUD pixels keep the
        # spread flat. Look up into the sky before the first capture (pitch is absolute; the water gate uses
        # `input.look` the same way) so the term measures the sky and the sun-lit scene, which is what it is for.
        # (A note out here: a `#` line inside the heredoc would be sent to byro-dbg as a command.)
        # #6842 — settle after every clock change before sampling it. The sky, fog and auto-exposure
        # adapt over wall-clock seconds, and byro-dbg replays its script as fast as the engine answers,
        # so a capture taken right after `time.set` raced the adaptation: Oblivion's second noon read
        # 0.55 against the first noon's 0.34 in one run and 0.34 against 0.34 in the next, and the
        # "noise floor" the gate derives from that pair failed the profile. One session per phase.
        local cycle_weather
        cycle_weather="$(cycle_force_weather "$label")"
        env BYRO_DEBUG_PORT="$PORT" "$DEBUG_BIN" > "$debug_log" 2>&1 <<EOF || true
weather.force $cycle_weather lock
time.pause
input.look 0 40
time.set 06:00
EOF
        sleep "$CYCLE_SETTLE_SECONDS"
        env BYRO_DEBUG_PORT="$PORT" "$DEBUG_BIN" >> "$debug_log" 2>&1 <<EOF || true
time.show
env.health
water.dump
r.health
screenshot sunrise.png
render.debug composite_term
screenshot sunrise-composite-term.png
render.debug final
time.set 12:00
EOF
        sleep "$CYCLE_SETTLE_SECONDS"
        env BYRO_DEBUG_PORT="$PORT" "$DEBUG_BIN" >> "$debug_log" 2>&1 <<EOF || true
time.show
env.health
water.dump
r.health
screenshot noon.png
render.debug composite_term
screenshot noon-composite-term.png
render.debug final
time.set 23:00
EOF
        sleep "$CYCLE_SETTLE_SECONDS"
        env BYRO_DEBUG_PORT="$PORT" "$DEBUG_BIN" >> "$debug_log" 2>&1 <<EOF || true
time.show
env.health
water.dump
r.health
screenshot night.png
render.debug composite_term
screenshot night-composite-term.png
render.debug final
r.health
stats
light.dump
water.contacts
tex.missing
mesh.cache
mesh.cache failed
ctx.scratch
cam.where
lod.coverage
terrain.seams
world.owners
world.owners report
time.set 12:00
EOF
        sleep "$CYCLE_SETTLE_SECONDS"
        env BYRO_DEBUG_PORT="$PORT" "$DEBUG_BIN" >> "$debug_log" 2>&1 <<EOF || true
time.show
render.debug composite_term
screenshot noon-2-composite-term.png
render.debug final
.quit
EOF
    for shot_name in sunrise sunrise-composite-term noon noon-composite-term \
        night night-composite-term noon-2-composite-term; do
        [[ -s "$shot_dir/$shot_name.png" ]] &&
            mv -f "$shot_dir/$shot_name.png" "$profile_dir/$shot_name.png"
    done
    elif [[ "$MODE" == water ]]; then
        env BYRO_DEBUG_PORT="$PORT" "$DEBUG_BIN" > "$debug_log" 2>&1 <<EOF || true
time.pause
time.set 12:00
cam.pos $water_surface_pos
input.look $water_look
water.dump
r.health
screenshot water-surface.png
render.debug water_term
screenshot water-term.png
render.debug water_normal
screenshot water-normal.png
render.debug water_refl
screenshot water-refl.png
render.debug final
cam.pos $water_submerged_pos
input.look $water_under_look
water.dump
r.health
screenshot water-underwater.png
stats
light.dump
env.health
water.contacts
tex.missing
mesh.cache
mesh.cache failed
ctx.scratch
cam.where
lod.coverage
terrain.seams
world.owners
world.owners report
.quit
EOF
    for shot_name in water-surface water-term water-normal water-refl \
        water-underwater; do
        [[ -s "$shot_dir/$shot_name.png" ]] &&
            mv -f "$shot_dir/$shot_name.png" "$profile_dir/$shot_name.png"
    done
    else
        env BYRO_DEBUG_PORT="$PORT" "$DEBUG_BIN" > "$debug_log" 2>&1 <<'EOF' || true
stats
light.dump
env.health
water.dump
water.contacts
tex.missing
mesh.cache
mesh.cache failed
ctx.scratch
cam.where
r.health
lod.coverage
terrain.seams
world.owners
world.owners report
.quit
EOF
    fi

    cleanup_active

    local bench_line streaming_line entities draws missing_textures failed_nifs
    bench_line="$(grep '^bench:' "$stdout_log" | tail -1 || true)"
    streaming_line="$(grep '^streaming:' "$stdout_log" | tail -1 || true)"
    entities="$(grep -oE 'entities=[0-9]+' <<< "$bench_line" | head -1 | cut -d= -f2 || true)"
    draws="$(grep -oE 'draws=[0-9]+' <<< "$bench_line" | head -1 | cut -d= -f2 || true)"
    missing_textures="$(grep -oE '[0-9]+ unique missing textures' "$debug_log" | head -1 | grep -oE '^[0-9]+' || true)"
    failed_nifs="$(grep -oE '[0-9]+ failed' "$debug_log" | head -1 | grep -oE '^[0-9]+' || true)"
    : "${entities:=0}"
    : "${draws:=0}"
    if grep -Fq 'No missing textures' "$debug_log"; then
        missing_textures=0
    fi
    : "${missing_textures:=unknown}"
    : "${failed_nifs:=unknown}"

    local crossings full_samples full_max_ms full_superseded
    local lod_samples lod_max_ms lod_superseded frame_p50_ms frame_p95_ms frame_max_ms
    crossings="$(grep -oE 'crossings=[0-9]+' <<< "$streaming_line" | cut -d= -f2 || true)"
    full_samples="$(grep -oE 'full_samples=[0-9]+' <<< "$streaming_line" | cut -d= -f2 || true)"
    full_max_ms="$(grep -oE 'full_max_ms=[0-9]+([.][0-9]+)?' <<< "$streaming_line" | cut -d= -f2 || true)"
    full_superseded="$(grep -oE 'full_superseded=[0-9]+' <<< "$streaming_line" | cut -d= -f2 || true)"
    lod_samples="$(grep -oE 'lod_samples=[0-9]+' <<< "$streaming_line" | cut -d= -f2 || true)"
    lod_max_ms="$(grep -oE 'lod_max_ms=[0-9]+([.][0-9]+)?' <<< "$streaming_line" | cut -d= -f2 || true)"
    lod_superseded="$(grep -oE 'lod_superseded=[0-9]+' <<< "$streaming_line" | cut -d= -f2 || true)"
    frame_p50_ms="$(grep -oE 'frame_p50_ms=[0-9]+([.][0-9]+)?' <<< "$bench_line" | cut -d= -f2 || true)"
    frame_p95_ms="$(grep -oE 'frame_p95_ms=[0-9]+([.][0-9]+)?' <<< "$bench_line" | cut -d= -f2 || true)"
    frame_max_ms="$(grep -oE 'frame_max_ms=[0-9]+([.][0-9]+)?' <<< "$bench_line" | cut -d= -f2 || true)"
    : "${crossings:=-}" "${full_samples:=-}" "${full_max_ms:=-}" "${full_superseded:=-}"
    : "${lod_samples:=-}" "${lod_max_ms:=-}" "${lod_superseded:=-}"
    : "${frame_p50_ms:=-}" "${frame_p95_ms:=-}" "${frame_max_ms:=-}"
    IMAGE_MEAN="-"
    IMAGE_STDDEV="-"
    local ownership="-"
    local probe_result="-"
    local env_result="-"

    local hard_fail=0
    if [[ -z "$bench_line" ]]; then
        echo "exterior-smoke[$label]: HARD FAIL - bench summary missing"
        hard_fail=1
    elif [[ "$MODE" == static ]] && (( entities < entity_floor || draws < draw_floor )); then
        echo "exterior-smoke[$label]: HARD FAIL - scene population entities=$entities/$entity_floor draws=$draws/$draw_floor"
        hard_fail=1
    elif [[ "$MODE" == boundary || "$MODE" == soak ]] && (( entities < 10 || draws < 1 )); then
        echo "exterior-smoke[$label]: HARD FAIL - traversal endpoint has no renderable exterior (entities=$entities draws=$draws)"
        hard_fail=1
    else
        echo "exterior-smoke[$label]: PASS population entities=$entities draws=$draws"
    fi

    # WRLD EDIDs are normalized by the record index, so the runtime may log
    # `megatonworld` for the user-facing `MegatonWorld` override.
    if ! grep -Fiq "Exterior world context built: worldspace '$worldspace'" "$stderr_log"; then
        echo "exterior-smoke[$label]: HARD FAIL - requested worldspace '$worldspace' was not confirmed"
        hard_fail=1
    fi
    if ! grep -Eq 'is_interior[[:space:]]*=[[:space:]]*false' "$debug_log"; then
        echo "exterior-smoke[$label]: HARD FAIL - light.dump did not report exterior state"
        hard_fail=1
    fi
    if ! grep -Fq 'Water dump: planes=' "$debug_log"; then
        echo "exterior-smoke[$label]: HARD FAIL - water.dump did not report canonical water state"
        hard_fail=1
    elif grep -Fq 'volume=missing' "$debug_log"; then
        echo "exterior-smoke[$label]: HARD FAIL - one or more water planes have no canonical WaterVolume"
        hard_fail=1
    elif grep -Eq '3402823[0-9]+|(^|[^0-9])[-]?2147483648([.]0)?([^0-9]|$)' "$debug_log"; then
        echo "exterior-smoke[$label]: HARD FAIL - water.dump exposed an unfiltered no-water sentinel"
        hard_fail=1
    fi
    if grep -Eiq 'panicked at|VUID-|validation error|ERROR.*Vulkan|Vulkan.*ERROR' "$stdout_log" "$stderr_log"; then
        echo "exterior-smoke[$label]: HARD FAIL - panic or Vulkan validation error in engine logs"
        hard_fail=1
    fi
    if image_health "$screenshot"; then
        echo "exterior-smoke[$label]: PASS image mean=$IMAGE_MEAN stddev=$IMAGE_STDDEV"
    else
        echo "exterior-smoke[$label]: HARD FAIL - screenshot missing, blank, white-out, or near-solid"
        hard_fail=1
    fi

    if [[ "$MODE" == cycle ]]; then
        # MANUAL ACCEPTANCE (EXT-D7-2026-09-19-06 item 3): cloud march
        # rendering (coverage → density, WTHR layer mips) has no pixel
        # invariant in this mode — the gates below see image health and CPU
        # environment state only, never cloud shape. Unit tests pin the
        # source inputs; the rendered cloudscape verdict is human-only
        # (SKYAL §2.3).
        local phase phase_image
        for phase in sunrise noon night; do
            phase_image="$profile_dir/$phase.png"
            if image_health "$phase_image"; then
                echo "exterior-smoke[$label]: PASS $phase image mean=$IMAGE_MEAN stddev=$IMAGE_STDDEV"
            else
                echo "exterior-smoke[$label]: HARD FAIL - $phase screenshot missing, blank, white-out, or near-solid"
                hard_fail=1
            fi
        done

        if ! grep -Fq 'clock=06:00 phase=sunrise' "$debug_log" \
                || ! grep -Fq 'clock=12:00 phase=day' "$debug_log" \
                || ! grep -Fq 'clock=23:00 phase=night' "$debug_log"; then
            echo "exterior-smoke[$label]: HARD FAIL - deterministic sunrise/noon/night clock phases were not all observed"
            hard_fail=1
        elif ! grep -Fq 'sun: intensity=4.000' "$debug_log" \
                || ! grep -Fq 'sun: intensity=0.000' "$debug_log"; then
            echo "exterior-smoke[$label]: HARD FAIL - day/night sun intensity endpoints were not observed"
            hard_fail=1
        else
            echo "exterior-smoke[$label]: PASS in-session sunrise/noon/night endpoints"
        fi

        # #4491 — "sky responds to the sun" checked in pixels, not in the
        # SkyParamsRes struct the sun-intensity greps above read. The
        # per-phase composite_term captures (pre-bloom, pre-tonemap, linear
        # — SKYAL §4) must show a noon-vs-night mean luminance delta above
        # CYCLE_MIN_SUN_DELTA and above twice the run-to-run noise floor
        # measured by capturing noon twice (SKYAL §4's two-capture rule), and
        # the noon frame must keep scene contrast above the ~10/255 washout
        # line. A sky that ignores the sun, or a repeat of the SKYAL §1.1
        # bloom-gain wash, fails here even with a perfect CPU-side sun value.
        local term_phase term_image
        local noon1_mean="" noon1_sd="" noon2_mean="" night_mean=""
        local term_captures_complete=1
        for term_phase in sunrise noon night; do
            term_image="$profile_dir/$term_phase-composite-term.png"
            if frame_stats "$term_image"; then
                case "$term_phase" in
                    noon)  noon1_mean="$FRAME_MEAN" noon1_sd="$FRAME_STDDEV" ;;
                    night) night_mean="$FRAME_MEAN" ;;
                esac
            else
                echo "exterior-smoke[$label]: HARD FAIL - $term_phase composite_term capture missing or unreadable"
                hard_fail=1
                term_captures_complete=0
            fi
        done
        if frame_stats "$profile_dir/noon-2-composite-term.png"; then
            noon2_mean="$FRAME_MEAN"
        else
            echo "exterior-smoke[$label]: HARD FAIL - noon noise-floor composite_term capture missing or unreadable"
            hard_fail=1
            term_captures_complete=0
        fi
        if (( term_captures_complete != 0 )); then
            if awk -v noon="$noon1_mean" -v night="$night_mean" \
                    -v repeat="$noon2_mean" -v sd="$noon1_sd" \
                    -v min_delta="$CYCLE_MIN_SUN_DELTA" -v min_sd="$CYCLE_NOON_MIN_SD" \
                    'BEGIN {
                        signal = noon - night;
                        noise = repeat - noon; if (noise < 0) noise = -noise;
                        floor = min_delta; if (2 * noise > floor) floor = 2 * noise;
                        exit !(signal > floor && sd > min_sd)
                    }'; then
                echo "exterior-smoke[$label]: PASS sky responds to the sun in pixels (composite_term noon=$noon1_mean night=$night_mean noon-repeat=$noon2_mean sd=$noon1_sd)"
            else
                echo "exterior-smoke[$label]: HARD FAIL - composite_term pixels contradict the sun cycle (noon=$noon1_mean night=$night_mean noon-repeat=$noon2_mean sd=$noon1_sd; need noon-night delta > $CYCLE_MIN_SUN_DELTA and > 2x repeat noise, noon sd > $CYCLE_NOON_MIN_SD)"
                hard_fail=1
            fi
        fi

        local cycle_water_samples
        cycle_water_samples="$(grep -c 'Water dump: planes=[0-9]*' "$debug_log" || true)"
        if (( cycle_water_samples != 3 )); then
            echo "exterior-smoke[$label]: HARD FAIL - canonical water was not sampled at all three clock phases ($cycle_water_samples/3)"
            hard_fail=1
        elif grep -Eq 'Water dump: planes=0([^0-9]|$)' "$debug_log"; then
            echo "exterior-smoke[$label]: HARD FAIL - cycle profile is not water-adjacent (zero canonical planes)"
            hard_fail=1
        else
            echo "exterior-smoke[$label]: PASS canonical water remains resident across all clock phases"
        fi

        local cycle_health_samples cycle_bad_health
        cycle_health_samples="$(sed 's/\\n/\n/g' "$debug_log" \
            | grep -cE 'since startup: *rgb=[0-9]+ alpha=[0-9]+' || true)"
        cycle_bad_health="$(sed 's/\\n/\n/g' "$debug_log" \
            | grep -E 'since startup: *rgb=[0-9]+ alpha=[0-9]+' \
            | grep -Evc 'rgb=0 alpha=0' || true)"
        if (( cycle_health_samples < 4 )); then
            echo "exterior-smoke[$label]: HARD FAIL - incomplete per-phase pre-tonemap health telemetry ($cycle_health_samples/4)"
            hard_fail=1
        elif (( cycle_bad_health != 0 )); then
            echo "exterior-smoke[$label]: HARD FAIL - non-finite pre-tonemap pixels occurred during the clock cycle"
            hard_fail=1
        else
            echo "exterior-smoke[$label]: PASS pre-tonemap output stayed finite across the clock cycle"
        fi
    fi

    if [[ "$MODE" == water ]]; then
        local water_log="$profile_dir/water-transition.log"
        local surface_image="$profile_dir/water-surface.png"
        local submerged_image="$profile_dir/water-underwater.png"
        sed 's/\\n/\n/g' "$debug_log" > "$water_log"

        if ! grep -Eq 'camera=[0-9]+ pos=\[[^]]+\] submerged=false depth=0[.]00 material=none' "$water_log"; then
            echo "exterior-smoke[$label]: HARD FAIL - above-surface pose did not report dry camera state"
            hard_fail=1
        elif ! grep -Eq "camera=[0-9]+ pos=\\[[^]]+\\] submerged=true depth=[1-9][0-9.]* material=$water_source" "$water_log"; then
            echo "exterior-smoke[$label]: HARD FAIL - below-surface pose did not enter WATR $water_source"
            hard_fail=1
        elif ! grep -E "plane=[0-9]+ camera_inside=true .*source=$water_source" "$water_log" >/dev/null; then
            echo "exterior-smoke[$label]: HARD FAIL - WATR $water_source has no camera-containing canonical volume"
            hard_fail=1
        elif (( water_requires_flow != 0 )) \
                && grep -E "plane=[0-9]+ camera_inside=true .*source=$water_source" "$water_log" \
                    | grep -Fq 'flow=none'; then
            echo "exterior-smoke[$label]: HARD FAIL - authored river WATR $water_source lost its canonical flow"
            hard_fail=1
        else
            echo "exterior-smoke[$label]: PASS waterline transition and WATR $water_source provenance"
        fi

        local water_health_samples
        water_health_samples="$(grep -cE 'since startup: *rgb=0 alpha=0' "$water_log" || true)"
        if (( water_health_samples < 2 )); then
            echo "exterior-smoke[$label]: HARD FAIL - waterline captures did not both report finite pre-tonemap output"
            hard_fail=1
        fi

        if image_health "$surface_image"; then
            echo "exterior-smoke[$label]: PASS water surface image mean=$IMAGE_MEAN stddev=$IMAGE_STDDEV"
        else
            echo "exterior-smoke[$label]: HARD FAIL - water surface screenshot is unhealthy"
            hard_fail=1
        fi
        if image_health "$submerged_image"; then
            echo "exterior-smoke[$label]: PASS underwater image mean=$IMAGE_MEAN stddev=$IMAGE_STDDEV"
        else
            echo "exterior-smoke[$label]: HARD FAIL - underwater screenshot is unhealthy"
            hard_fail=1
        fi

        # MANUAL ACCEPTANCE (EXT-D7-2026-09-19-06 item 5): this oracle is
        # near-vacuous by construction — a >0.01 full-frame mean difference
        # between captures 250-450 units apart with different look angles
        # clears on almost any scene change, so it proves the two captures
        # differ, not that the above/below MATERIAL transition is correct.
        # Material-fidelity acceptance beyond this stays human-only
        # (WATAL §8).
        local waterline_delta
        waterline_delta="$(magick "$surface_image" "$submerged_image" \
            -compose difference -composite -colorspace RGB \
            -format '%[fx:mean]' info: 2>/dev/null || true)"
        if [[ -z "$waterline_delta" ]] \
                || ! awk -v delta="$waterline_delta" 'BEGIN { exit !(delta > 0.01) }'; then
            echo "exterior-smoke[$label]: HARD FAIL - above/below captures have no material visual transition (delta=${waterline_delta:-missing})"
            hard_fail=1
        else
            echo "exterior-smoke[$label]: PASS waterline visual delta=$waterline_delta"
        fi

        # #4543 — the reflection oracle gate. `water_refl` paints every
        # non-water surface flat 0.08 grey, so the capture mean directly
        # measures the water's reflection term: a dead mirror collapses
        # back toward the grey floor (the pre-fix stack of four serial
        # authored multipliers capped the mirror at ~1% of sky radiance —
        # matte water at every viewing angle). Floor is env-overridable for
        # calibration, not for acceptance.
        local refl_image="$profile_dir/water-refl.png"
        local refl_min="${BYROREDUX_WATER_REFL_MIN:-0.12}"
        local refl_mean
        refl_mean="$(magick "$refl_image" -colorspace RGB \
            -format '%[fx:mean]' info: 2>/dev/null || true)"
        if [[ -z "$refl_mean" ]] \
                || ! awk -v m="$refl_mean" -v floor="$refl_min" \
                    'BEGIN { exit !(m >= floor) }'; then
            echo "exterior-smoke[$label]: HARD FAIL - water reflection oracle mean=${refl_mean:-missing} below floor $refl_min (#4543 dead mirror)"
            hard_fail=1
        else
            echo "exterior-smoke[$label]: PASS water reflection oracle mean=$refl_mean (floor $refl_min)"
        fi
    fi

    if [[ "$MODE" == boundary ]]; then
        local unsettled_full unsettled_lod
        unsettled_full="$(grep -oE 'unsettled_full=[01]' <<< "$streaming_line" | cut -d= -f2 || true)"
        unsettled_lod="$(grep -oE 'unsettled_lod=[01]' <<< "$streaming_line" | cut -d= -f2 || true)"
        if [[ -z "$streaming_line" ]]; then
            echo "exterior-smoke[$label]: HARD FAIL - streaming summary missing"
            hard_fail=1
        elif [[ ! "$crossings" =~ ^[0-9]+$ || ! "$full_samples" =~ ^[0-9]+$ \
                || ! "$full_superseded" =~ ^[0-9]+$ || ! "$lod_samples" =~ ^[0-9]+$ \
                || ! "$lod_superseded" =~ ^[0-9]+$ || ! "$unsettled_full" =~ ^[01]$ \
                || ! "$unsettled_lod" =~ ^[01]$ ]]; then
            echo "exterior-smoke[$label]: HARD FAIL - incomplete streaming summary"
            hard_fail=1
        elif (( crossings < 3 )); then
            echo "exterior-smoke[$label]: HARD FAIL - grid-cross reported only $crossings/3 boundaries"
            hard_fail=1
        elif (( full_samples != crossings || lod_samples != crossings \
                || full_superseded != 0 || lod_superseded != 0 \
                || unsettled_full != 0 || unsettled_lod != 0 )); then
            echo "exterior-smoke[$label]: HARD FAIL - streaming did not settle each crossing: $streaming_line"
            hard_fail=1
        else
            echo "exterior-smoke[$label]: PASS traversal: $streaming_line"
        fi

        # EX-10/11 / #2371 — live LOD residency coverage: no two resident
        # quads (or a quad and a still-resident full-detail cell, or a quad
        # and a resident VisibleWhenDistant REFR — the EXAL §5.2 culling
        # rule) claim the same ground, and no quad key flapped in and out of
        # residency across the three-crossing traversal. `lod.coverage`'s
        # single-line `machine_line()` has no embedded `\n`, so (unlike
        # `env.health` below) it needs no unescape pass — grep the quoted
        # line directly.
        local coverage_line
        coverage_line="$(grep -oE 'lod-coverage: [^"]*' "$debug_log" | head -1 || true)"
        if [[ -z "$coverage_line" ]]; then
            # #7585 — every profile is an exterior and this script builds the engine it runs, so an absent
            # line is a dropped debug session or a renamed telemetry line, never an old binary. The nested
            # absent-family and moat rules below only run on a line, so skipping it must not read as a pass.
            echo "exterior-smoke[$label]: HARD FAIL - lod.coverage reported nothing (dropped debug session or a renamed lod-coverage line)"
            hard_fail=1
        else
            local cov_sampled cov_overlaps cov_full_overlaps cov_vwd_overlaps cov_terrain_churn cov_object_churn cov_held_back
            local cov_tree_churn cov_terrain_res cov_object_res cov_tree_res cov_placement_res cov_object_moat cov_tree_moat
            cov_sampled="$(grep -oE 'sampled=[01]' <<< "$coverage_line" | cut -d= -f2 || true)"
            cov_overlaps="$(grep -oE 'overlaps=[0-9]+' <<< "$coverage_line" | head -1 | cut -d= -f2 || true)"
            cov_full_overlaps="$(grep -oE 'full_detail_overlaps=[0-9]+' <<< "$coverage_line" | cut -d= -f2 || true)"
            # EX-10/11 VWD follow-up — the EXAL §5.2 culling rule checked
            # live: a resident VisibleWhenDistant REFR must never fall
            # inside a resident object-LOD quad's footprint.
            cov_vwd_overlaps="$(grep -oE 'vwd_full_model_overlaps=[0-9]+' <<< "$coverage_line" | cut -d= -f2 || true)"
            cov_terrain_churn="$(grep -oE 'terrain_churn=[0-9]+' <<< "$coverage_line" | cut -d= -f2 || true)"
            cov_object_churn="$(grep -oE 'object_churn=[0-9]+' <<< "$coverage_line" | cut -d= -f2 || true)"
            # #6093 — quads the LOD rings held back at a closed geometry pool
            # (#6092). The ring reads as complete (nothing left to try), so
            # `settled` alone cannot tell a horizon that lost quads from one
            # that filled in.
            cov_held_back="$(grep -oE 'held_back=[0-9]+' <<< "$coverage_line" | cut -d= -f2 || true)"
            # #6637 — the tree, placement and moat fields (DLOD-GATE-001..005).
            cov_tree_churn="$(grep -oE 'tree_churn=[0-9]+' <<< "$coverage_line" | cut -d= -f2 || true)"
            cov_terrain_res="$(grep -oE 'terrain_resident=[0-9]+' <<< "$coverage_line" | cut -d= -f2 || true)"
            cov_object_res="$(grep -oE 'object_resident=[0-9]+' <<< "$coverage_line" | cut -d= -f2 || true)"
            cov_tree_res="$(grep -oE 'tree_resident=[0-9]+' <<< "$coverage_line" | cut -d= -f2 || true)"
            cov_placement_res="$(grep -oE 'placement_resident=[0-9]+' <<< "$coverage_line" | cut -d= -f2 || true)"
            cov_object_moat="$(grep -oE 'object_moat_cells=[0-9]+' <<< "$coverage_line" | cut -d= -f2 || true)"
            cov_tree_moat="$(grep -oE 'tree_moat_cells=[0-9]+' <<< "$coverage_line" | cut -d= -f2 || true)"
            if [[ "$cov_sampled" != "1" ]]; then
                echo "exterior-smoke[$label]: HARD FAIL - lod.coverage never sampled (no LOD reconcile ran this traversal): $coverage_line"
                hard_fail=1
            elif [[ ! "$cov_overlaps" =~ ^[0-9]+$ || ! "$cov_full_overlaps" =~ ^[0-9]+$ \
                    || ! "$cov_vwd_overlaps" =~ ^[0-9]+$ \
                    || ! "$cov_terrain_churn" =~ ^[0-9]+$ || ! "$cov_object_churn" =~ ^[0-9]+$ \
                    || ! "$cov_held_back" =~ ^[0-9]+$ || ! "$cov_tree_churn" =~ ^[0-9]+$ \
                    || ! "$cov_terrain_res" =~ ^[0-9]+$ || ! "$cov_object_res" =~ ^[0-9]+$ \
                    || ! "$cov_tree_res" =~ ^[0-9]+$ || ! "$cov_placement_res" =~ ^[0-9]+$ \
                    || ! "$cov_object_moat" =~ ^[0-9]+$ || ! "$cov_tree_moat" =~ ^[0-9]+$ ]]; then
                echo "exterior-smoke[$label]: HARD FAIL - incomplete lod.coverage line: $coverage_line"
                hard_fail=1
            elif (( cov_overlaps != 0 || cov_full_overlaps != 0 || cov_vwd_overlaps != 0 \
                    || cov_terrain_churn != 0 || cov_object_churn != 0 || cov_tree_churn != 0 \
                    || cov_held_back != 0 )); then
                echo "exterior-smoke[$label]: HARD FAIL - LOD coverage violation: $coverage_line"
                hard_fail=1
            else
                # DLOD-GATE-006 — a family the profile's worldspace authors that never loaded.
                local absent_families
                absent_families="$(lod_absent_families "$label" "$cov_terrain_res" "$cov_object_res" \
                    "$cov_placement_res" "$cov_tree_res")"
                if [[ -n "$absent_families" ]]; then
                    echo "exterior-smoke[$label]: HARD FAIL - authored LOD family never became resident ($absent_families): $coverage_line"
                    hard_fail=1
                else
                    echo "exterior-smoke[$label]: PASS lod coverage: $coverage_line"
                fi
                # DLOD-GATE-005 — failing where a per-cell lever exists (Skyrim, FO4), reported elsewhere.
                local moat_bad moat_gated
                moat_bad="$(lod_moat_violations "$label" "$cov_object_moat" "$cov_tree_moat")"
                moat_gated="$(lod_moat_gated_families "$label")"
                if [[ -n "$moat_bad" ]]; then
                    echo "exterior-smoke[$label]: HARD FAIL - resident-boundary LOD moat ($moat_bad): object_moat_cells=$cov_object_moat tree_moat_cells=$cov_tree_moat"
                    hard_fail=1
                elif [[ -n "$moat_gated" ]]; then
                    echo "exterior-smoke[$label]: PASS LOD moat (gated: $moat_gated): object_moat_cells=$cov_object_moat tree_moat_cells=$cov_tree_moat"
                else
                    echo "exterior-smoke[$label]: INFO LOD moat (reported, not gated): object_moat_cells=$cov_object_moat tree_moat_cells=$cov_tree_moat"
                fi
            fi
        fi

        # EX-10/11 item 7 / #2371 — adjacent-loaded-cell LAND shared-edge
        # agreement. Authored terrain shares byte-identical heightmap/normal
        # payloads at a seam, so `pairs_dirty > 0` is always a real
        # authoring/merge defect, never a magnitude judgement call (zero
        # tolerance by design — see `TerrainSeamStats`'s doc). Same
        # single-line `machine_line()` shape as `lod.coverage` above, so the
        # same direct-grep parse applies.
        local seam_line
        seam_line="$(grep -oE 'terrain-seams: [^"]*' "$debug_log" | head -1 || true)"
        if [[ -z "$seam_line" ]]; then
            echo "exterior-smoke[$label]: HARD FAIL - terrain.seams reported nothing (dropped debug session or a renamed terrain-seams line)"
            hard_fail=1
        else
            local seam_sampled seam_checked seam_dirty seam_height_mismatch seam_normal_mismatch seam_first_pair seam_pair_list
            seam_sampled="$(grep -oE 'sampled=[01]' <<< "$seam_line" | cut -d= -f2 || true)"
            seam_checked="$(grep -oE 'pairs_checked=[0-9]+' <<< "$seam_line" | cut -d= -f2 || true)"
            seam_dirty="$(grep -oE 'pairs_dirty=[0-9]+' <<< "$seam_line" | cut -d= -f2 || true)"
            seam_height_mismatch="$(grep -oE 'height_mismatch_vertices=[0-9]+' <<< "$seam_line" | cut -d= -f2 || true)"
            seam_normal_mismatch="$(grep -oE 'normal_mismatch_pairs=[0-9]+' <<< "$seam_line" | cut -d= -f2 || true)"
            seam_first_pair="$(grep -oE 'first_dirty_pair=[^ ]+' <<< "$seam_line" | cut -d= -f2 || true)"
            seam_pair_list="$(grep -oE 'dirty_pair_list=[^ ]+' <<< "$seam_line" | cut -d= -f2 || true)"
            if [[ "$seam_sampled" != "1" ]]; then
                echo "exterior-smoke[$label]: HARD FAIL - terrain.seams never sampled (no adjacent resident-cell pair with LAND on both sides this traversal): $seam_line"
                hard_fail=1
            elif [[ ! "$seam_checked" =~ ^[0-9]+$ || ! "$seam_dirty" =~ ^[0-9]+$ \
                    || ! "$seam_height_mismatch" =~ ^[0-9]+$ || ! "$seam_normal_mismatch" =~ ^[0-9]+$ ]]; then
                echo "exterior-smoke[$label]: HARD FAIL - incomplete terrain.seams line: $seam_line"
                hard_fail=1
            elif fo4_known_seam_crack "$label" "$seam_dirty" "$seam_height_mismatch" "$seam_first_pair"; then
                # #3306 — stock Fallout4.esm ships exactly one localized crack:
                # LAND (3,0)/(4,0), rows 5/6/7 of the shared column differ by
                # 8/16/16 units, the other 30 vertices bit-identical (decoded
                # from vanilla VHGT; `vanilla_fo4_commonwealth_seam_tests` pins
                # the vertices). Its signature is one dirty pair with three
                # mismatched vertices, and (#6458) that pair is named by the
                # line's `first_dirty_pair`. That is NOT a tolerance: any other
                # count, any other pair — a second pair, a fourth vertex, a
                # 3-vertex crack elsewhere, a different profile — still
                # hard-fails below, so a new defect cannot hide behind the
                # known one (`--self-test` exercises the decision).
                echo "exterior-smoke[$label]: PASS terrain seams (known vanilla Fallout4.esm crack, #3306): $seam_line"
            elif fo3_known_megaton_seams "$label" "$seam_dirty" "$seam_height_mismatch" "$seam_pair_list"; then
                # #6500 — MegatonWorld's own LAND is inconsistent with its neighbours' and with the
                # Wasteland's: authored data (see `fo3_known_megaton_seams`), exempted by owner decision.
                echo "exterior-smoke[$label]: PASS terrain seams (MegatonWorld's authored own-LAND seams, #6500): $seam_line"
            elif (( seam_dirty != 0 )); then
                echo "exterior-smoke[$label]: HARD FAIL - terrain seam disagreement: $seam_line"
                hard_fail=1
            else
                echo "exterior-smoke[$label]: PASS terrain seams: $seam_line"
            fi
        fi
    fi

    # EX-04 / #2375 — the spawn ground probe. A content-backed cell can still
    # have nothing under the spawn column, and a capsule placed there falls
    # indefinitely. Character mode is now gated on this, so the interesting
    # signals are: did the probe run, and did it find walkable ground.
    local probe_line probe_result
    probe_line="$(grep -oE 'spawn-probe: result=[a-z-]+ colliders=[0-9]+[^"]*' "$stderr_log" \
        | head -1 || true)"
    if [[ -z "$probe_line" ]]; then
        if mode_flies "$MODE"; then
            # --fly profiles never probe.
            echo "exterior-smoke[$label]: INFO - no spawn ground probe (FlyCam profile)"
            probe_result="n/a"
        else
            # #7585 — static and cycle pass no --fly and load an ESM, so `plan_character_spawn` ran and logged
            # the line (`scene.rs`); its absence would otherwise switch the EX-04 ground gate off. A
            # `BYROREDUX_EXTERIOR_RUST_LOG` below info also hides it.
            echo "exterior-smoke[$label]: HARD FAIL - no spawn-probe line on a non-fly run (renamed message, or BYROREDUX_EXTERIOR_RUST_LOG below info)"
            probe_result="absent"
            hard_fail=1
        fi
    else
        probe_result="$(grep -oE 'result=[a-z-]+' <<< "$probe_line" | cut -d= -f2)"
        local probe_colliders
        probe_colliders="$(grep -oE 'colliders=[0-9]+' <<< "$probe_line" | cut -d= -f2)"
        if [[ "$probe_result" == grounded ]]; then
            echo "exterior-smoke[$label]: PASS ground probe (colliders=$probe_colliders)"
        else
            echo "exterior-smoke[$label]: HARD FAIL - spawn ground probe found no walkable surface: $probe_line"
            hard_fail=1
        fi
    fi

    # EX-05 / #2736 — non-finite pixels in the pre-tonemap HDR scene. The PNG
    # statistics above cannot see these: everything after ACES is clamped to
    # [0,1], so a NaN either reads as white or vanishes. Gate on the running
    # total rather than the last frame, because a NaN is typically transient.
    local health_total
    health_total="$(sed 's/\\n/\n/g' "$debug_log" \
        | grep -oE 'since startup: *rgb=[0-9]+ alpha=[0-9]+' | head -1 || true)"
    if [[ -z "$health_total" ]]; then
        echo "exterior-smoke[$label]: HARD FAIL - r.health reported nothing (#7585: a truncated debug session must not pass the image-health gate)"
        hard_fail=1
    else
        local hrgb halpha
        hrgb="$(grep -oE 'rgb=[0-9]+' <<< "$health_total" | cut -d= -f2)"
        halpha="$(grep -oE 'alpha=[0-9]+' <<< "$health_total" | cut -d= -f2)"
        if (( hrgb != 0 || halpha != 0 )); then
            echo "exterior-smoke[$label]: HARD FAIL - non-finite pre-tonemap pixels (rgb=$hrgb alpha=$halpha)"
            hard_fail=1
        else
            echo "exterior-smoke[$label]: PASS image health (no non-finite pre-tonemap pixels)"
        fi
    fi

    # EX-05 / #2368 — the same question one step upstream: are the environment
    # *inputs* usable? `r.health` above counts pixels, which a NaN only reaches
    # when something multiplies it into the frame; a NaN sun colour behind a
    # zero-intensity sun leaves the image clean and the resource broken. The
    # rules and their justification live in `commands/env_health.rs`; the
    # script only reads the verdict.
    local env_report
    env_report="$profile_dir/env-health.log"
    # `byro-dbg` wraps each command result as one JSON string, so the first
    # and last lines of a multi-line reply carry the `byro> "` prompt and the
    # closing quote. Strip both before anchoring, or the verdict's own header
    # line never matches.
    sed 's/\\n/\n/g' "$debug_log" \
        | sed -e 's/^byro> "//' -e 's/"$//' \
        | grep '^env:' > "$env_report" || true
    if [[ ! -s "$env_report" ]]; then
        echo "exterior-smoke[$label]: HARD FAIL - env.health reported nothing (#7585: a truncated debug session must not pass the environment gate)"
        env_result=absent
        hard_fail=1
    elif ! grep -Fq 'lighting=present sky=present' "$env_report"; then
        echo "exterior-smoke[$label]: HARD FAIL - environment resources missing after load:"
        sed 's/^/    /' "$env_report"
        env_result=no-resources
        hard_fail=1
    elif grep -q '^env: FAIL' "$env_report"; then
        local env_fail_count
        env_fail_count="$(grep -c '^env: FAIL' "$env_report")"
        echo "exterior-smoke[$label]: HARD FAIL - $env_fail_count unusable environment value(s):"
        grep '^env: FAIL' "$env_report" | sed 's/^/    /'
        env_result="bad=$env_fail_count"
        hard_fail=1
    else
        echo "exterior-smoke[$label]: PASS environment values"
        env_result=ok
    fi

    if [[ "$MODE" == soak ]]; then
        # `byro-dbg` renders a multi-line command result as a single
        # JSON-escaped line, so `^ownership:` never anchors in the raw log.
        # Unescape into a sibling file and gate on that; it also leaves the
        # ownership table readable in the retained artifacts.
        local owners_log="$profile_dir/ownership.log"
        sed 's/\\n/\n/g' "$debug_log" > "$owners_log"

        local owner_cycles owner_fail_count
        owner_cycles="$(grep -oE 'ownership: [0-9]+ cycle\(s\) recorded' "$owners_log" \
            | grep -oE '[0-9]+' | head -1 || true)"
        owner_fail_count="$(grep -c '^ownership: FAIL' "$owners_log" || true)"
        : "${owner_cycles:=0}" "${owner_fail_count:=0}"

        if ! grep -q '^ownership:' "$owners_log"; then
            echo "exterior-smoke[$label]: HARD FAIL - world.owners produced no report"
            ownership=missing
            hard_fail=1
        elif grep -Fq 'no baseline recorded' "$owners_log"; then
            # The baseline is taken engine-side at the first return to origin.
            # Its absence means the traversal never completed one cycle, so the
            # run proves nothing about reclamation and must not read as a pass.
            echo "exterior-smoke[$label]: HARD FAIL - soak never completed a baseline traversal"
            ownership=no-baseline
            hard_fail=1
        elif (( owner_cycles < 4 )); then
            echo "exterior-smoke[$label]: HARD FAIL - only $owner_cycles ownership cycles recorded (need 4 for a growth verdict)"
            ownership="cycles=$owner_cycles"
            hard_fail=1
        elif (( owner_fail_count > 0 )); then
            echo "exterior-smoke[$label]: HARD FAIL - $owner_fail_count leaked/growing owner class(es):"
            grep '^ownership: FAIL' "$owners_log" | sed 's/^/    /'
            ownership="leaks=$owner_fail_count"
            hard_fail=1
        else
            echo "exterior-smoke[$label]: PASS ownership reclaimed over $owner_cycles cycles"
            ownership="ok/$owner_cycles"
        fi
    fi

    # #7585 — `tex.missing` is issued in every mode; no reply leaves the #4508 gate below with nothing to read.
    if [[ "$missing_textures" == "unknown" ]]; then
        echo "exterior-smoke[$label]: HARD FAIL - tex.missing reported nothing (the #4508 missing-texture gate could not run)"
        hard_fail=1
    fi
    if [[ "$missing_textures" != "unknown" && "$missing_textures" != "0" ]]; then
        echo "exterior-smoke[$label]: WARN - $missing_textures unique missing textures"
    fi
    if [[ "$failed_nifs" != "unknown" && "$failed_nifs" != "0" ]]; then
        echo "exterior-smoke[$label]: WARN - $failed_nifs failed NIF cache entries"
    fi
    # #4508 — the WARN above is deliberate for content drift, but a texture
    # pipeline this broken produces a "chrome" frame (checker placeholder ×
    # valid normal map) whose sd clears every image gate. At 2x the profile's
    # calibrated baseline it stops being drift and fails the run.
    if [[ "$missing_textures" =~ ^[0-9]+$ ]] \
            && (( missing_textures >= missing_tex_baseline * 2 )); then
        echo "exterior-smoke[$label]: HARD FAIL - $missing_textures unique missing textures reached 2x the calibrated baseline ($missing_tex_baseline)"
        hard_fail=1
    fi

    local result=PASS
    if (( hard_fail != 0 )); then
        result=FAIL
    fi
    printf '%s\t%s\t%s\t%s\t%s\t%s\t%s\t%s\t%s\t%s\t%s\t%s\t%s\t%s\t%s\t%s\t%s\t%s\t%s\t%s\t%s\n' \
        "$label" "$result" "$entities" "$draws" "$IMAGE_MEAN" \
        "$IMAGE_STDDEV" "$env_result" "$missing_textures" "$failed_nifs" "$crossings" \
        "$full_samples" "$full_max_ms" "$full_superseded" "$lod_samples" \
        "$lod_max_ms" "$lod_superseded" "$frame_p50_ms" "$frame_p95_ms" \
        "$frame_max_ms" "$ownership" "$probe_result" >> "$SUMMARY"
    return "$hard_fail"
}

fnv_run () {
    local esm="$FNV_DATA/FalloutNV.esm"
    local meshes="$FNV_DATA/Fallout - Meshes.bsa"
    local textures="$FNV_DATA/Fallout - Textures.bsa"
    # #5257 — the patch archive mounts LAST in both pools, mirroring the
    # `--game fnv` profile (last-listed wins, #3637/#3896). None of its
    # NIFs lie on the Goodsprings/Lake Mead routes, so the gate's
    # population assertions are unchanged.
    local update="$FNV_DATA/Update.bsa"
    profile_ready fnv "$esm" "$meshes" "$textures" "$update" || return 0
    local grid="0,0"
    if [[ "$MODE" == water ]]; then
        # Lake Mead: contiguous full-detail CELL water around grid (19,13).
        grid="19,13"
    fi
    run_profile fnv "$FNV_DATA" WastelandNV "$grid" 2500 700 12 \
        --esm "$esm" --grid "$grid" --radius 1 --wrld WastelandNV \
        --bsa "$meshes" --bsa "$update" --textures-bsa "$textures" \
        --textures-bsa "$update"
}

fo3_run () {
    local esm="$FO3_DATA/Fallout3.esm"
    local meshes="$FO3_DATA/Fallout - Meshes.bsa"
    local textures="$FO3_DATA/Fallout - Textures.bsa"
    profile_ready fo3 "$esm" "$meshes" "$textures" || return 0
    # MegatonWorld (0,0) is a valid empty dummy CELL. (-1,-7) is the
    # populated MegatonPlaza foreground and is intentionally the smoke gate.
    local world="MegatonWorld" grid="-1,-7"
    if [[ "$MODE" == water ]]; then
        world="Wasteland"
        grid="10,-9"
    fi
    run_profile fo3 "$FO3_DATA" "$world" "$grid" 2000 700 12 \
        --esm "$esm" --grid "$grid" --radius 1 --wrld "$world" \
        --bsa "$meshes" --textures-bsa "$textures"
}

# FO3's Wasteland, boundary mode only. The `fo3` fixture (MegatonWorld) authors no object LOD and no `.dtl`,
# so its LOD checks have nothing to measure; from Wasteland (0,0), the PRD's A5 pose, the grid-cross traversal
# runs with `blocks\` object quads and `.dtl` trees resident, and the moat gate (DLOD-GATE-005) bites on both.
# `--radius 1` keeps the 10-cell `.dtl` reach outside the full-detail radius (DLOD-BAND-007).
# The traversal flies at its start height, and the spawn height at (0,0) (y 10988) is ~80 units over the ground:
# the land rises eastward and by (3,0) the camera sat inside the hill, a white frame the image gate failed. The
# pose is pinned 3500 units higher, facing east (the traversal's direction) 15 degrees down; the LOD checks key
# on the player's cell, which the height does not change.
fo3_wasteland_run () {
    local esm="$FO3_DATA/Fallout3.esm"
    local meshes="$FO3_DATA/Fallout - Meshes.bsa"
    local textures="$FO3_DATA/Fallout - Textures.bsa"
    profile_ready fo3-wasteland "$esm" "$meshes" "$textures" || return 0
    local grid="0,0"
    run_profile fo3-wasteland "$FO3_DATA" Wasteland "$grid" 2000 700 12 \
        --esm "$esm" --grid "$grid" --radius 1 --wrld Wasteland \
        --camera-pos 2048,14500,-1848 --camera-forward 0.966,-0.259,0 \
        --bsa "$meshes" --textures-bsa "$textures"
}

oblivion_run () {
    local esm="$OBLIVION_DATA/Oblivion.esm"
    local meshes="$OBLIVION_DATA/Oblivion - Meshes.bsa"
    local textures="$OBLIVION_DATA/Oblivion - Textures - Compressed.bsa"
    profile_ready oblivion "$esm" "$meshes" "$textures" || return 0
    local grid="0,0"
    if [[ "$MODE" == water ]]; then
        grid="13,7"
    fi
    run_profile oblivion "$OBLIVION_DATA" Tamriel "$grid" 3500 1300 12 \
        --esm "$esm" --grid "$grid" --radius 1 --wrld Tamriel \
        --bsa "$meshes" --textures-bsa "$textures"
}

skyrim_run () {
    local esm="$SKYRIM_DATA/Skyrim.esm"
    local required=(
        "$esm"
        "$SKYRIM_DATA/Skyrim - Meshes0.bsa"
        "$SKYRIM_DATA/Skyrim - Meshes1.bsa"
    )
    local archive
    for archive in "$SKYRIM_DATA"/Skyrim\ -\ Textures{0..8}.bsa; do
        required+=("$archive")
    done
    profile_ready skyrim "${required[@]}" || return 0

    local grid="2,-4"
    local cycle_pose=()
    if [[ "$MODE" == cycle ]]; then
        # The phase forces Skyrim.esm's `SkyrimClear` (`cycle_force_weather`).
        # BleakfallsBarrowPath: the established WATAL water-adjacent streaming
        # fixture. Static/population baselines retain their historical grid.
        grid="2,-10"
        # #6842 — the spawn pose here faces a dark rock wall, so the boot frame's linear stddev (0.008 under
        # taa) sits next to image_health's 0.005 floor and falls under it with `--upscaler fsr3` (0.001-0.003).
        # Pin the engine's own spawn position and pitch it up 40 degrees (forward = yaw 0, i.e. -Z), the same
        # look as the term captures' `input.look 0 40` (#6612), so the frame carries sky as well as rock.
        cycle_pose=(--camera-pos 10240,3313.85,39112 --camera-forward 0,0.643,-0.766)
    elif [[ "$MODE" == water ]]; then
        # Riverwood / White River, shared with the W1 traversal fixture.
        grid="4,-11"
    fi
    local args=(--esm "$esm" --grid "$grid" --radius 1 --wrld Tamriel "${cycle_pose[@]}")
    args+=(--bsa "$SKYRIM_DATA/Skyrim - Meshes0.bsa")
    args+=(--bsa "$SKYRIM_DATA/Skyrim - Meshes1.bsa")
    for archive in "$SKYRIM_DATA"/Skyrim\ -\ Textures{0..8}.bsa; do
        args+=(--textures-bsa "$archive")
    done
    run_profile skyrim "$SKYRIM_DATA" Tamriel "$grid" 3500 500 12 "${args[@]}"
}

fo4_run () {
    local esm="$FO4_DATA/Fallout4.esm"
    local required=(
        "$esm"
        "$FO4_DATA/Fallout4 - Meshes.ba2"
        "$FO4_DATA/Fallout4 - MeshesExtra.ba2"
        "$FO4_DATA/Fallout4 - TexturesPatch.ba2"
        "$FO4_DATA/Fallout4 - Materials.ba2"
    )
    local archive
    for archive in "$FO4_DATA"/Fallout4\ -\ Textures{1..9}.ba2; do
        required+=("$archive")
    done
    profile_ready fo4 "${required[@]}" || return 0

    local grid="0,0"
    if [[ "$MODE" == water ]]; then
        grid="-4,11"
    fi
    local args=(--esm "$esm" --grid "$grid" --radius 1 --wrld Commonwealth)
    args+=(--bsa "$FO4_DATA/Fallout4 - Meshes.ba2")
    args+=(--bsa "$FO4_DATA/Fallout4 - MeshesExtra.ba2")
    for archive in "$FO4_DATA"/Fallout4\ -\ Textures{1..9}.ba2; do
        args+=(--textures-bsa "$archive")
    done
    args+=(--textures-bsa "$FO4_DATA/Fallout4 - TexturesPatch.ba2")
    args+=(--materials-ba2 "$FO4_DATA/Fallout4 - Materials.ba2")
    run_profile fo4 "$FO4_DATA" Commonwealth "$grid" 30000 12000 24 "${args[@]}"
}

total_rc=0
run_selected () {
    "$1" || total_rc=$(( total_rc | $? ))
}

case "$GAME" in
    fnv)       run_selected fnv_run ;;
    fo3)       run_selected fo3_run ;;
    fo3-wasteland)
        if [[ "$MODE" != boundary ]]; then
            echo "exterior-smoke[fo3-wasteland]: the fo3-wasteland profile runs in boundary mode only (got: $MODE)"
            exit 2
        fi
        run_selected fo3_wasteland_run
        ;;
    oblivion)  run_selected oblivion_run ;;
    skyrim)    run_selected skyrim_run ;;
    fo4)       run_selected fo4_run ;;
    # #4507 — named-but-unsupported profiles: the exterior matrix is the
    # acceptance harness the audit's Dim 1-6 verdicts lean on, so FO76 and
    # Starfield must be VISIBLE policy skips, not silent absences. FO76's
    # baked .bto object LOD is wired (#4488) but full exterior support —
    # terrain streaming, WATAL traversal, a frozen fixture — is open scope
    # (docs/engine/watal.md; env_translate terrain layout "none").
    fo76)
        echo "exterior-smoke[fo76]: SKIP (77) - FO76 exterior support is open scope: object .bto wired (#4488), terrain/water/fixtures not"
        exit 77
        ;;
    starfield)
        echo "exterior-smoke[starfield]: SKIP (77) - Starfield exterior support is open scope (zero baked LOD verified, #4488)"
        exit 77
        ;;
    all)
        run_selected fnv_run
        run_selected fo3_run
        if [[ "$MODE" == boundary ]]; then
            run_selected fo3_wasteland_run
        fi
        run_selected oblivion_run
        run_selected skyrim_run
        run_selected fo4_run
        ;;
    *)
        echo "Usage: $0 [fnv|fo3|fo3-wasteland|oblivion|skyrim|fo4|all] [static|boundary|soak|cycle|water]"
        echo "       fo76/starfield are named policy skips until exterior support lands (#4507)"
        exit 2
        ;;
esac

echo
column -t -s $'\t' "$SUMMARY" 2>/dev/null || cat "$SUMMARY"
echo "exterior-smoke: artifacts retained at $ARTIFACT_DIR"

if (( total_rc != 0 )); then
    echo "exterior-smoke: FAIL - one or more installed profiles hit a hard gate"
    exit "$total_rc"
fi
# #4489 — README contract (lines 7-8): missing game data is an explicit SKIP
# with exit code 77, never a pass. When nothing actually ran, the SKIP rows
# above stay visible but the exit code says "not a green run", the same
# contract w1-water-traversal.sh honours and playable-smoke.yml promotes to a
# CI error.
if (( RAN_COUNT == 0 )); then
    echo "exterior-smoke: SKIP - no selected profile ran (${SKIP_COUNT} skipped: missing game data)"
    exit 77
fi
echo "exterior-smoke: PASS - every installed selected profile passed"
