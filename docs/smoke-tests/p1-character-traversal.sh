#!/usr/bin/env bash
# Playable-slice P1 traversal gate: drive a real CharacterController through
# an interior, both sides of its XTEL door, and an exterior streaming
# boundary. Debug commands are deterministic input frontends only: movement
# still flows through ActionBindings -> ActionState -> Rapier KCC, and
# input.look writes the same yaw/pitch accumulator as mouse look.
#
# Game-parameterised (#3039): cell, camera pose, destination tokens and the
# whole exterior route come from `fixtures/<game>.env`. Pass the game as the
# first argument (or set `BYROREDUX_SMOKE_GAME`); default `skyrim_se`.
#
#   docs/smoke-tests/p1-character-traversal.sh          # Skyrim SE
#   docs/smoke-tests/p1-character-traversal.sh fnv      # Fallout New Vegas
#   docs/smoke-tests/p1-character-traversal.sh fnv --simulated-time  # S7 baseline

set -euo pipefail

source "$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)/lib/fixture.sh"
mode="${2:-}"
if (($# > 2)) || [[ -n "$mode" && "$mode" != --simulated-time ]]; then
    echo 'usage: p1-character-traversal.sh [game [--simulated-time]]' >&2
    exit 2
fi
smoke_load_fixture p1-character-traversal "${1:-}"
smoke_require_fixture_fields \
    P1_CELL P1_CAMERA_POS P1_CAMERA_FORWARD P1_PROMPT P1_WALK_AWAY_FRAMES \
    P1_WALK_BACK_FRAMES P1_OUTBOUND_LOG P1_ARRIVAL_GRID P1_RETURN_LOG \
    P1_RETURN_OUTCOME P1_ENTITY_FLOOR P1_MIN_CROSSINGS

ROOT_DIR="$SMOKE_ROOT_DIR"
ENGINE_BIN="$ROOT_DIR/target/release/byroredux"
DEBUG_BIN="$ROOT_DIR/target/release/byro-dbg"
PORT="${BYRO_DEBUG_PORT:-9876}"
BENCH_FRAMES="${BYROREDUX_SMOKE_FRAMES:-30}"
TIMEOUT="${BYROREDUX_SMOKE_TIMEOUT:-360}"

LOG_DIR="$(mktemp -d /tmp/byro-p1-traversal.XXXXXX)"
engine_pid=""
keep_artifacts=0
fixed_simulation=0
simulated_steps=0
waypoint_count=0
engine_prefix=()
engine_options=()
engine_log="error,byroredux::interaction=info,byroredux::cell_loader::transition=info,byroredux::app_step=info,byroredux::loading_screen=info"
fixed_log=""
cleanup() {
    smoke_stop_engine "$engine_pid"
    if (( keep_artifacts == 0 )); then
        rm -rf "$LOG_DIR"
    fi
}
trap cleanup EXIT
trap 'exit 130' INT
trap 'exit 143' TERM

fail() {
    keep_artifacts=1
    echo "smoke[p1-character-traversal]: FAIL -- $*"
    echo "smoke[p1-character-traversal]: artifacts retained at $LOG_DIR"
    tail -60 "$LOG_DIR/engine.stderr" 2>/dev/null || true
    exit 1
}

smoke_require_data

if [[ "$mode" == --simulated-time ]]; then
    keep_artifacts=1
    engine_prefix=(env BYROREDUX_SETTINGS_PATH="$LOG_DIR/settings.toml" "${SMOKE_HEADLESS[@]}")
    engine_options=(--window-size 960x540)
    if [[ "${BYROREDUX_FIXED_SIMULATION:-}" == 1 ]]; then
        fixed_simulation=1
        engine_log+=",byroredux::app_events=info,byroredux::fixed_simulation=warn"
    fi
    revision="$(git -C "$ROOT_DIR" rev-parse HEAD)"
    smoke_require_fixture_fields P1_SIM_REFERENCE
    printf '%s\n' "${P1_SIM_REFERENCE[@]}" >"$LOG_DIR/reference.txt"
    engine_sources="$(git -C "$ROOT_DIR" status --porcelain -- byroredux crates tools Cargo.toml Cargo.lock rust-toolchain.toml)"
    pinned_cargo="$(rustup which --toolchain 1.100.0 cargo)"
    (cd "$ROOT_DIR" && PATH="$(dirname "$pinned_cargo"):$PATH" "$pinned_cargo" build --release --quiet -p byroredux -p byro-dbg)
elif [[ ! -x "$ENGINE_BIN" || ! -x "$DEBUG_BIN" ]]; then
    echo "smoke[p1-character-traversal]: building release binaries"
    (cd "$ROOT_DIR" && cargo build --release --quiet -p byroredux -p byro-dbg)
fi

engine_stdout="$LOG_DIR/engine.stdout"
engine_stderr="$LOG_DIR/engine.stderr"
status_log="$LOG_DIR/player.status"
command_log="$LOG_DIR/command.log"
interaction_log="$LOG_DIR/interaction.status"

debug_command() {
    local command="$1"
    local output="$2"
    env BYRO_DEBUG_PORT="$PORT" "$DEBUG_BIN" >"$output" 2>&1 <<EOF
$command
.quit
EOF
}

wait_for_debug_pattern() {
    local command="$1"
    local pattern="$2"
    local output="$3"
    local description="$4"
    local deadline=$(( $(date +%s) + TIMEOUT ))
    while true; do
        if debug_command "$command" "$output" && grep -Fq "$pattern" "$output"; then
            echo "smoke[p1-character-traversal]: PASS -- $description"
            return 0
        fi
        if (( $(date +%s) > deadline )); then
            cat "$output" 2>/dev/null || true
            fail "timeout waiting for $description ('$pattern')"
        fi
        kill -0 "$engine_pid" 2>/dev/null || fail "engine exited while waiting for $description"
        sleep 0.25
    done
}

run_simulated_hold() {
    local action="$1" steps="$2" description="$3" id deadline=$((SECONDS + TIMEOUT))
    debug_command "input.hold.sim $action $steps" "$command_log" || fail "could not queue $description"
    id="$(sed -nE 's/.*input\.hold\.sim: queued id=([0-9]+) steps=.*/\1/p' "$command_log")"
    [[ "$id" =~ ^[0-9]+$ ]] || fail "$description did not start a simulated hold"
    while ((SECONDS < deadline)) && kill -0 "$engine_pid" 2>/dev/null; do
        if debug_command 'input.hold.sim' "$command_log"; then
            if grep -Fq "id=$id status=complete consumed=$steps steps=$steps" "$command_log"; then
                simulated_steps=$((simulated_steps + steps))
                printf '%s\t%s\t%s\n' "$action" "$steps" "$description" >>"$LOG_DIR/holds.tsv"
                return 0
            fi
            if grep -Fq "id=$id status=interrupted" "$command_log"; then
                fail "$description simulated hold was interrupted"
            fi
        fi
        sleep 0.05
    done
    fail "$description did not complete its $steps simulation steps"
}

record_waypoint() {
    [[ "$mode" == --simulated-time ]] || return 0
    waypoint_count=$((waypoint_count + 1))
    debug_command 'player.status' "$LOG_DIR/waypoint-$waypoint_count.log" || fail "could not sample $1"
    printf '%s\t%s\t%s\n' "$waypoint_count" "$simulated_steps" "$1" >>"$LOG_DIR/waypoints.tsv"
}

run_hold() {
    local action="$1"
    local frames="$2"
    local description="$3"
    # Re-seed the gameplay look accumulator for every segment. A windowed
    # smoke still receives compositor mouse-motion events; allowing those to
    # accumulate across dozens of chunks turns an intended +X strafe into an
    # arbitrary world direction and can steer the fixture into another door.
    debug_command "input.look 0 0" "$command_log" \
        || fail "could not stabilize look for $description"
    grep -Fq "yaw=0.0° pitch=0.0°" "$command_log" \
        || fail "$description look stabilization was not applied"
    if [[ "$mode" == --simulated-time ]]; then
        run_simulated_hold "$action" "$frames" "$description"
        wait_for_debug_pattern "player.status" "grounded=true" "$status_log" "$description grounded settle"
        return
    fi
    debug_command "input.hold $action $frames" "$command_log" \
        || fail "could not queue $description"
    grep -Fq "for $frames frames" "$command_log" \
        || fail "$description did not enter through input.hold"

    # The debug server acknowledges the queue command before the next Early
    # stage necessarily consumes it. Observe a non-zero countdown first so a
    # stale pre-hold status cannot make this helper declare completion and let
    # the following waypoint overwrite an input that has not started yet.
    local start_deadline=$(( $(date +%s) + 10 ))
    local remaining=""
    while true; do
        debug_command "player.status" "$status_log" || true
        remaining="$(grep -oE 'input_hold_frames_remaining=[0-9]+' "$status_log" \
            | tail -1 | cut -d= -f2 || true)"
        if [[ "$remaining" =~ ^[0-9]+$ ]] && (( remaining > 0 )); then
            break
        fi
        if (( $(date +%s) > start_deadline )); then
            cat "$status_log" 2>/dev/null || true
            fail "$description was acknowledged but its countdown never started"
        fi
        kill -0 "$engine_pid" 2>/dev/null || fail "engine exited before $description started"
        sleep 0.05
    done
    wait_for_debug_pattern \
        "player.status" \
        "input_hold_frames_remaining=0" \
        "$status_log" \
        "$description completed"
    wait_for_debug_pattern \
        "player.status" \
        "grounded=true" \
        "$status_log" \
        "$description grounded settle"
}

body_coordinate() {
    local axis="$1"
    debug_command "player.status" "$status_log" || return 1
    case "$axis" in
        x)
            sed -nE 's/.*body=\(([-0-9.]+),.*/\1/p' "$status_log" | tail -1
            ;;
        z)
            sed -nE 's/.*body=\([-0-9.]+, [-0-9.]+, ([-0-9.]+)\).*/\1/p' \
                "$status_log" | tail -1
            ;;
        *)
            return 1
            ;;
    esac
}

coordinate_reached() {
    local value="$1"
    local comparison="$2"
    local target="$3"
    case "$comparison" in
        le) awk -v value="$value" -v target="$target" 'BEGIN { exit !(value <= target) }' ;;
        ge) awk -v value="$value" -v target="$target" 'BEGIN { exit !(value >= target) }' ;;
        *) return 1 ;;
    esac
}

# Reach a world-space waypoint through bounded gameplay holds. The waypoint
# decides when to finish the leg in either clock mode.
move_until() {
    local action="$1"
    local axis="$2"
    local comparison="$3"
    local target="$4"
    local description="$5"
    local chunk_frames="${6:-100}"
    local attempts="${7:-20}"
    local attempt current
    for attempt in $(seq 1 "$attempts"); do
        current="$(body_coordinate "$axis")"
        [[ "$current" =~ ^-?[0-9]+([.][0-9]+)?$ ]] \
            || fail "$description could not parse player $axis coordinate"
        if coordinate_reached "$current" "$comparison" "$target"; then
            # A KCC support edge can report one transient airborne sample even
            # after the hold completed. Require it to settle at the waypoint
            # rather than treating that single sample as a traversal failure.
            wait_for_debug_pattern \
                "player.status" \
                "grounded=true" \
                "$status_log" \
                "$description grounded settle"
            echo "smoke[p1-character-traversal]: PASS -- $description ($axis=$current)"
            return 0
        fi
        run_hold "$action" "$chunk_frames" "$description segment $attempt"
    done
    fail "$description did not reach $axis $comparison $target (last $axis=$current)"
}

# Drive one fixture-declared route leg. See the P1_ROUTE comment in
# `fixtures/skyrim_se.env` for the two leg forms. An until leg may append
# a fixed-simulation target and chunk after its grid token.
run_route_leg() {
    local leg="$1"
    local IFS='|'
    # shellcheck disable=SC2206
    local field=($leg)
    unset IFS
    case "${field[0]}" in
        hold)
            run_hold "${field[1]}" "${field[2]}" "${field[3]}"
            if [[ -n "${field[4]:-}" ]]; then
                grep -Fq "${field[4]}" "$status_log" \
                    || fail "${field[3]} did not leave the player at ${field[4]}"
                echo "smoke[p1-character-traversal]: PASS -- ${field[3]} reached ${field[4]}"
            fi
            record_waypoint "${field[3]}"
            ;;
        until)
            local target="${field[4]}" chunk="${field[5]}" attempts=20
            if ((fixed_simulation)) && [[ -n "${field[8]:-}" ]]; then
                local timed_chunk="${field[9]:-}"
                [[ "$timed_chunk" =~ ^[1-9][0-9]*$ ]] || fail "invalid simulated chunk for ${field[6]}"
                target="${field[8]}"
                attempts=$((attempts * chunk / timed_chunk))
                chunk="$timed_chunk"
            fi
            move_until "${field[1]}" "${field[2]}" "${field[3]}" "$target" \
                "${field[6]}" "$chunk" "$attempts"
            if [[ -n "${field[7]:-}" ]]; then
                grep -Fq "${field[7]}" "$status_log" \
                    || fail "${field[6]} did not leave the player at ${field[7]}"
                echo "smoke[p1-character-traversal]: PASS -- ${field[6]} reached ${field[7]}"
            fi
            record_waypoint "${field[6]}"
            ;;
        *)
            fail "unknown P1_ROUTE leg form '${field[0]}' in $SMOKE_GAME.env"
            ;;
    esac
}

aim_interior_door() {
    if [[ "$mode" == --simulated-time && -n "${P1_SIM_INTERIOR_DOOR_LOOK:-}" ]]; then
        debug_command "input.look $P1_SIM_INTERIOR_DOOR_LOOK" "$command_log" || fail 'could not aim at the interior door'
        grep -Fq 'input.look: yaw=' "$command_log" || fail 'interior door look was refused'
    fi
}

wait_for_engine_log() {
    local pattern="$1"
    local description="$2"
    local deadline=$(( $(date +%s) + TIMEOUT ))
    while ! grep -Fq "$pattern" "$engine_stderr" 2>/dev/null; do
        if (( $(date +%s) > deadline )); then
            fail "timeout waiting for $description ('$pattern')"
        fi
        kill -0 "$engine_pid" 2>/dev/null || fail "engine exited while waiting for $description"
        sleep 0.25
    done
    echo "smoke[p1-character-traversal]: PASS -- $description"
}

echo "================================================================"
echo "  smoke[p1-character-traversal]: $FIXTURE_LABEL -- $P1_HEADLINE"
echo "================================================================"

smoke_require_free_port "$PORT"
cd "$ROOT_DIR"
env BYRO_DEBUG_PORT="$PORT" BYRO_DEBUG_SERVER=1 \
    RUST_LOG="$engine_log" \
    "${engine_prefix[@]}" "$ENGINE_BIN" \
    "${SMOKE_ENGINE_ARGS[@]}" "${engine_options[@]}" \
    --cell "$P1_CELL" \
    --player \
    --camera-pos "$P1_CAMERA_POS" \
    --camera-forward "$P1_CAMERA_FORWARD" \
    --radius 1 \
    --bench-frames "$BENCH_FRAMES" \
    --bench-hold \
    >"$engine_stdout" 2>"$engine_stderr" &
engine_pid=$!

wait_for_engine_log "bench-hold:" "engine reached the held interactive state"
if ((fixed_simulation)); then
    wait_for_engine_log 'fixed simulation: active at 60 Hz' 'fixed simulation clock is active'
fi
# A boot-time force-greet (Sunny Smiles) holds the dialogue page and clears
# injected input every frame; end it before any input.hold (#6052).
smoke_end_boot_conversation "$command_log"
wait_for_debug_pattern "player.status" "mode=Character" "$status_log" "Character mode is active"
wait_for_debug_pattern "player.status" "grounded=true" "$status_log" "interior spawn settled on the floor"
wait_for_debug_pattern "interaction.status" "$P1_PROMPT" "$interaction_log" "interior XTEL prompt is reachable"
record_waypoint 'interior start'

# Prove free walking and a collision-stable return to the threshold before
# using the door. The extra return frames account for the capsule nudge.
walk_away="$P1_WALK_AWAY_FRAMES"
walk_back="$P1_WALK_BACK_FRAMES"
if [[ "$mode" == --simulated-time ]]; then
    walk_away="${P1_SIM_WALK_AWAY_STEPS:-$walk_away}"
    walk_back="${P1_SIM_WALK_BACK_STEPS:-$walk_back}"
fi
run_hold forward "$walk_away" "interior walk-away"
record_waypoint 'interior walk-away'
aim_interior_door
debug_command "interaction.status" "$interaction_log"
grep -Fq "target=none prompt=none" "$interaction_log" \
    || fail "interior walk-away did not leave the door's interaction volume"
run_hold backward "$walk_back" "interior threshold return"
aim_interior_door
wait_for_debug_pattern "interaction.status" "$P1_PROMPT" "$interaction_log" "door prompt recovered after walking"
record_waypoint 'interior threshold return'

debug_command "input.press activate" "$command_log" || fail "could not activate the interior door"
grep -Fq "input.press: queued action=Activate binding=E" "$command_log" \
    || fail "interior door activation bypassed the action binding"
wait_for_engine_log "$P1_OUTBOUND_LOG" "interior-to-exterior transition completed"
wait_for_debug_pattern "player.status" "$P1_ARRIVAL_GRID" "$status_log" "exterior arrival grid is correct"
wait_for_debug_pattern "player.status" "grounded=true" "$status_log" "exterior arrival settled after loading"
record_waypoint 'exterior arrival'

# Freeze yaw through the same InputState accumulator mouse look owns, then
# traverse authored collision. Every leg is a normal KCC step through held
# gameplay input; no capsule teleport participates in the route.
debug_command "input.look 0 0" "$command_log" || fail "could not seed traversal yaw"
grep -Fq "yaw=0.0° pitch=0.0°" "$command_log" || fail "traversal yaw was not applied"
for leg in "${P1_ROUTE[@]}"; do
    run_route_leg "$leg"
done
wait_for_debug_pattern "interaction.status" "$P1_PROMPT" "$interaction_log" "reverse exterior door prompt is reachable"

debug_command "input.press activate" "$command_log" || fail "could not activate the reverse door"
grep -Fq "input.press: queued action=Activate binding=E" "$command_log" \
    || fail "reverse door activation bypassed the action binding"
wait_for_engine_log "$P1_RETURN_LOG" "exterior-to-interior transition completed"
wait_for_debug_pattern "player.status" "mode=Character" "$status_log" "character control survived the round trip"
wait_for_debug_pattern "player.status" "grounded=true" "$status_log" "round-trip interior arrival settled on the floor"
record_waypoint 'interior arrival'
wait_for_debug_pattern "interaction.status" "activations=2" "$interaction_log" "exactly two door activations were consumed"
grep -Fq "$P1_RETURN_OUTCOME" "$interaction_log" \
    || fail "reverse-door outcome was not retained"

crossings="$(grep -Fc "Player crossed cell boundary" "$engine_stderr" || true)"
(( crossings >= P1_MIN_CROSSINGS )) \
    || fail "streaming telemetry reported only $crossings boundary crossings"
echo "smoke[p1-character-traversal]: PASS -- streaming observed $crossings boundary crossings"

if [[ "${P1_EXPECT_LOADING_SCREEN:-0}" == 1 ]]; then
    # Every door must present original artwork before its apply and dismiss
    # after a coherent destination frame; normal boundary walks add no cover.
    awk '
        /loading.screen: begin/ { if (state != 0) exit 1; state=1; count++ }
        /loading.screen: presented before scene teardown/ { if (state != 1) exit 1; state=2 }
        /Cell transition applied:/ { if (state != 2) exit 1; state=3 }
        /loading.screen: dismissed after destination frame/ { if (state != 3) exit 1; state=0 }
        END { if (state != 0 || count != 2) exit 1 }
    ' "$engine_stderr" || fail "original loading-screen lifecycle did not bracket both doors"
    echo "smoke[p1-character-traversal]: PASS -- both original loading screens presented and dismissed"
fi

bench_line="$(grep '^bench:' "$engine_stdout" | tail -1 || true)"
[[ -n "$bench_line" ]] || fail "bench summary missing"
entities="$(grep -oE 'entities=[0-9]+' <<<"$bench_line" | head -1 | cut -d= -f2)"
: "${entities:=0}"
(( entities >= P1_ENTITY_FLOOR )) || fail "source cell populated only $entities entities"
if grep -Eiq 'panicked at|VUID-|validation error|ERROR.*Vulkan|Vulkan.*ERROR' \
    "$engine_stdout" "$engine_stderr"; then
    fail "panic or Vulkan validation error appeared in engine logs"
fi

echo "$bench_line"
if [[ "$mode" == --simulated-time ]]; then
    if ((fixed_simulation)); then
        debug_command 'engine.quit' "$command_log" || fail 'could not request the fixed simulation totals'
        wait_for_engine_log 'fixed simulation: completed_ticks=' 'fixed simulation totals were reported'
        fixed_log="$(grep -F 'fixed simulation: completed_ticks=' "$engine_stderr" | tail -n 1)"
    fi
    python3 - "$LOG_DIR" "$revision" "$engine_sources" "$SMOKE_GAME" "$P1_CELL" "$crossings" "$P1_OUTBOUND_LOG" "$P1_RETURN_LOG" "$fixed_log" <<'PY'
import json
from math import dist, isfinite
import re
import sys
from pathlib import Path

directory, revision, engine_sources, game, cell, crossings, outbound, inbound, fixed_log = sys.argv[1:]
directory = Path(directory)
holds = []
for line in (directory / "holds.tsv").read_text().splitlines():
    action, steps, description = line.split("\t")
    holds.append({"action": action, "steps": int(steps), "name": description})
waypoints = []
for line in (directory / "waypoints.tsv").read_text().splitlines():
    waypoint, steps, name = line.split("\t")
    status = (directory / f"waypoint-{waypoint}.log").read_text()
    pose = re.search(r"body=\(([^)]+)\) grid=\((-?\d+),(-?\d+)\) grounded=(true|false)", status)
    if not pose or pose[4] != "true":
        sys.exit(f"no grounded capsule sample for {name} in {directory}")
    position = list(map(float, pose[1].split(",")))
    if len(position) != 3 or not all(map(isfinite, position)):
        sys.exit(f"invalid capsule sample for {name} in {directory}")
    waypoints.append({"name": name, "held_steps": int(steps),
                      "capsule_bu": position,
                      "grid": [int(pose[2]), int(pose[3])], "grounded": True})
report = {"revision": revision, "engine_sources_dirty": bool(engine_sources),
          "game": game, "cell": cell, "clock": "simulated-holds-60hz", "step_seconds": 1 / 60,
          "door_transitions": [outbound, inbound], "streaming_crossings": int(crossings),
          "holds": holds, "waypoints": waypoints}
if fixed_log:
    counts = re.search(r"completed_ticks=(\d+) total_dropped_ticks=(\d+)", fixed_log)
    if not counts or int(counts[1]) < sum(hold["steps"] for hold in holds):
        sys.exit(f"missing or incomplete fixed simulation totals in {directory}")
    report.update(clock="fixed-simulation-60hz", completed_ticks=int(counts[1]), dropped_ticks=int(counts[2]))
(directory / "results.json").write_text(json.dumps(report, indent=2) + "\n")
print(f"smoke[p1-character-traversal]: simulated-time report {directory / 'results.json'}")

reference = directory / "reference.txt"
targets = [line.split("|") for line in reference.read_text().splitlines()]
if len(targets) != len(waypoints):
    sys.exit(f"incomplete simulated-time reference in {directory}")
largest = 0.0
for waypoint, (name, position, grid, radius) in zip(waypoints, targets, strict=True):
    if name != waypoint["name"] or list(map(int, grid.split(","))) != waypoint["grid"]:
        sys.exit(f"simulated-time route diverged at {waypoint['name']} in {directory}")
    center = list(map(float, position.split(",")))
    tolerance = float(radius)
    if len(center) != 3 or not all(map(isfinite, [*center, tolerance])) or tolerance <= 0:
        sys.exit(f"invalid simulated-time reference for {name}")
    delta = dist(waypoint["capsule_bu"], center)
    if delta > tolerance:
        sys.exit(f"{name} missed its reference by {delta:.2f} BU (limit {tolerance:g} BU)")
    largest = max(largest, delta)
print(f"smoke[p1-character-traversal]: maximum error inside waypoint bounds {largest:.2f} BU")
PY
fi
echo "smoke[p1-character-traversal]: PASS -- walk -> door -> boundary -> return -> door"
