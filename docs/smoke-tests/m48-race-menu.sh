#!/usr/bin/env bash
# M48 Phase 5 A9 (#6667) — interactive race and sex selection menu (the RaceSex page).
#
#   Skyrim SE:  a new game in Tamriel (the profile's `new_game_*` target); MQ101 "Unbound" is set to
#               the stage whose fragment calls Game.ShowRaceMenu() (75; normal flow reaches it later)
#   Fallout NV: a new game in Doc Mitchell's house; VCG01 is set to its first ShowRaceMenu call (36)
#
# The gate verifies:
#   1. quest.setstage reports the stage set, and the race menu opens on the native CharGen page and
#      owns input with the world paused (ui.menus: "RaceSex Menu" with no menu code on Skyrim,
#      "RaceSexMenu" code=1036 on FNV)
#   2. `ui.close <menu> accept` queues the close, the engine logs the accepted close, and the
#      registry drops the menu
#   3. the quest follows: MQ101 keeps running with stage 75 done; VCG01's `Begin MenuMode 1036` block
#      moves it from 36 to 40 or beyond
#
# The menu is named as the registry names it, unquoted: the console keeps a quote in the name, so a
# quoted name is "not open"; a name with a space takes the result as its last word.
#
# The engine is launched the way fnv-new-game.sh launches it, from the data folder with the fixture's
# explicit arguments, not through `--game`: that flag reads assets/debug_profiles.toml from the
# working directory, which is the data folder here.
#
# Pre-conditions: game data installed, Vulkan device, Xvfb, release build.
#
# Usage: docs/smoke-tests/m48-race-menu.sh [skyrim_se|fnv]
#        (default: skyrim_se)
#
# Exit: 0 PASS, 77 SKIP (game data absent), non-zero FAIL.

set -euo pipefail

GAME="${1:-skyrim_se}"

source "$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)/lib/fixture.sh"
smoke_load_fixture m48-race-menu "$GAME"
smoke_require_data

ROOT_DIR="$SMOKE_ROOT_DIR"
ENGINE_BIN="$ROOT_DIR/target/release/byroredux"
DEBUG_BIN="$ROOT_DIR/target/release/byro-dbg"
PORT="${BYRO_DEBUG_PORT:-9876}"
BENCH_FRAMES="${BYROREDUX_SMOKE_FRAMES:-30}"
TIMEOUT="${BYROREDUX_SMOKE_TIMEOUT:-300}"

LOG_DIR="$(mktemp -d /tmp/byro-m48-race-menu.XXXXXX)"
engine_pid=""
keep_artifacts="${BYROREDUX_KEEP_ARTIFACTS:-0}"

cleanup() {
    smoke_stop_engine "$engine_pid"
    engine_pid=""
    (( keep_artifacts == 0 )) && rm -rf "$LOG_DIR"
    return 0
}
trap cleanup EXIT INT TERM

fail() {
    keep_artifacts=1
    echo "smoke[m48-race-menu]: FAIL -- $*"
    echo "smoke[m48-race-menu]: artifacts retained at $LOG_DIR"
    tail -30 "$LOG_DIR/engine.stderr" 2>/dev/null || true
    exit 1
}
pass() { echo "smoke[m48-race-menu]: PASS -- $*"; }

if [[ ! -x "$ENGINE_BIN" || ! -x "$DEBUG_BIN" ]]; then
    echo "smoke[m48-race-menu]: building release binaries"
    (cd "$ROOT_DIR" && cargo build --release --quiet -p byroredux -p byro-dbg)
fi

debug_command() {
    local commands="$1" out="${2:-/dev/stdout}"
    { printf '%s\n' "$commands"; echo .quit; } | env BYRO_DEBUG_PORT="$PORT" "$DEBUG_BIN" >"$out" 2>&1
}

require() {
    local file="$1" needle="$2" description="$3"
    grep -Fq -- "$needle" "$file" || fail "$description (missing '$needle')"
    pass "$description"
}

# `wait_for <seconds> <description> <command...>`: run the command once a second until it succeeds.
wait_for() {
    local seconds="$1" description="$2" deadline
    shift 2
    deadline=$((SECONDS + seconds))
    until "$@"; do
        kill -0 "$engine_pid" 2>/dev/null || fail "engine exited while waiting: $description"
        (( SECONDS < deadline )) || fail "timeout waiting: $description"
        sleep 1
    done
}

smoke_require_free_port "$PORT"

case "$GAME" in
    skyrim_se)
        # MQ101 Fragment_13 at stage 75 calls Game.ShowRaceMenu(). The location is the profile's
        # new_game_worldspace / new_game_grid / new_game_radius (assets/debug_profiles.toml).
        QUEST=0x3372B
        QUEST_STAGE=75
        RACE_MENU_NAME="RaceSex Menu"
        RACE_MENU_CODE="-" # a Skyrim menu carries no numeric code
        LAUNCH_ARGS=(--wrld Tamriel --grid 5,-24 --radius 1 --new-game)
        ;;
    fnv)
        # VCG01 stage 36 calls ShowRaceMenu; the quest is running from the new game's first frame.
        smoke_require_fixture_fields NG_CELL
        QUEST=0x104C1C
        QUEST_STAGE=36
        RACE_MENU_NAME="RaceSexMenu"
        RACE_MENU_CODE=1036
        LAUNCH_ARGS=(--cell "$NG_CELL" --new-game)
        ;;
    *)
        fail "unknown game '$GAME' (expected skyrim_se or fnv)"
        ;;
esac

cd "$SMOKE_DATA"
env BYRO_DEBUG_PORT="$PORT" BYRO_DEBUG_SERVER=1 \
    BYROREDUX_SETTINGS_PATH="$LOG_DIR/settings.toml" \
    BYROREDUX_SAVE_DIR="$LOG_DIR/saves" \
    RUST_LOG="warn,byroredux::app_step=info,byroredux::menu_stack=info,byroredux::systems::script_requests=info,byroredux::chargen=info" \
    "${SMOKE_HEADLESS[@]}" "$ENGINE_BIN" "${SMOKE_ENGINE_ARGS[@]}" \
    "${LAUNCH_ARGS[@]}" --bench-frames "$BENCH_FRAMES" --bench-hold \
    >"$LOG_DIR/engine.stdout" 2>"$LOG_DIR/engine.stderr" &
engine_pid=$!

wait_for "$TIMEOUT" "the engine to hold open" grep -q 'bench-hold:' "$LOG_DIR/engine.stderr"
pass "engine reached bench-hold"

# ── 1 — the quest stage that calls ShowRaceMenu opens the menu ───────────────────────────────────
quest_stage_set() {
    debug_command "quest.setstage $QUEST $QUEST_STAGE" "$LOG_DIR/setstage.log"
    grep -Fq "result: set stage=$QUEST_STAGE" "$LOG_DIR/setstage.log"
}
wait_for 30 "quest $QUEST to take stage $QUEST_STAGE (setstage.log)" quest_stage_set
pass "quest $QUEST set to stage $QUEST_STAGE, which calls ShowRaceMenu"

menu_line="] $RACE_MENU_NAME code=$RACE_MENU_CODE surface=native CharGen"
race_menu_open() {
    debug_command ui.menus "$LOG_DIR/menus.log"
    grep -Fq -- "$menu_line" "$LOG_DIR/menus.log"
}
wait_for 60 "'$RACE_MENU_NAME' on the native CharGen page (menus.log)" race_menu_open
pass "$RACE_MENU_NAME is open on the native CharGen page with code $RACE_MENU_CODE"
require "$LOG_DIR/menus.log" "input_owner=$RACE_MENU_NAME paused=yes" "the menu owns input and pauses the world"

# ── 2 — ui.close accept ──────────────────────────────────────────────────────────────────────────
debug_command "ui.close $RACE_MENU_NAME accept" "$LOG_DIR/close.log"
require "$LOG_DIR/close.log" "ui.close: $RACE_MENU_NAME queued" "ui.close accepted the open menu"

menu_gone() {
    debug_command ui.menus "$LOG_DIR/menus_after.log"
    ! grep -Fq -- "] $RACE_MENU_NAME " "$LOG_DIR/menus_after.log"
}
wait_for 30 "$RACE_MENU_NAME to leave the registry" menu_gone
pass "$RACE_MENU_NAME closed and left the registry"
wait_for 30 "the engine's accepted-close log line" \
    grep -Fq "ui.close: $RACE_MENU_NAME closed result=accept" "$LOG_DIR/engine.stderr"
pass "the engine logged the accepted close"

# ── 3 — the quest follows ────────────────────────────────────────────────────────────────────────
quest_followed() {
    debug_command "quest.show $QUEST" "$LOG_DIR/quest.log"
    case "$GAME" in
        # MQ101's fragment only calls ShowRaceMenu: stage 75 stays done and the quest keeps running.
        skyrim_se)
            grep -Fq 'state: running' "$LOG_DIR/quest.log" &&
                grep -Eq 'done-stages: ([0-9]+,)*75([^0-9]|$)' "$LOG_DIR/quest.log"
            ;;
        # VCG01's `Begin MenuMode 1036` block sets stage 40 while the menu is open.
        fnv)
            local stage
            stage="$(grep -Eo 'current-stage: [0-9]+' "$LOG_DIR/quest.log" | head -1 | grep -Eo '[0-9]+' || true)"
            [[ -n "$stage" ]] && (( stage >= 40 ))
            ;;
    esac
}
wait_for 30 "quest $QUEST to follow the menu (quest.log)" quest_followed
pass "quest $QUEST followed the menu"

echo "smoke[m48-race-menu]: PASS -- $GAME interactive race menu works"
