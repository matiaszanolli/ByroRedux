#!/usr/bin/env bash
# MOT Phase 0. Sample the current player's capsule during a short live route.
# Usage: mot-locomotion.sh [fnv|fo3|oblivion|skyrim_se|fo4] [repetitions]
# The route uses the fixtures below. The holds count rendered frames;
# Phase 1 will replace that input surface for the simulated-time S7 check.
set -euo pipefail

source "$(dirname "${BASH_SOURCE[0]}")/lib/fixture.sh"
game="${1:-fnv}"
runs="${2:-5}"
case "$game" in
    fnv|fo3|oblivion|skyrim_se|skyrim|fo4) ;;
    *) echo "smoke[mot-locomotion]: unknown game '$game'" >&2; exit 2 ;;
esac
if (($# > 2)) || [[ ! "$runs" =~ ^([1-9]|[1-9][0-9])$ ]]; then
    echo "smoke[mot-locomotion]: repetitions must be in 1..99" >&2
    exit 2
fi

# Reuse the cross-game door fixture's archives and most of its start poses.
smoke_load_fixture p0-door-interaction "$game"
SMOKE_GATE=mot-locomotion
smoke_require_data
if [[ "$SMOKE_GAME" == oblivion ]]; then
    # The AbandonedMine door observation starts over a gap in the collision
    # floor. This cell has a grounded player start selected by the loader.
    cell=TempleMothCatacombs02
    spawn_args=()
    start_commands='player.view third'
else
    smoke_require_fixture_fields P0_CELL P0_CAMERA_POS P0_CAMERA_FORWARD
    cell="$P0_CELL"
    spawn_args=(--camera-pos "$P0_CAMERA_POS" --camera-forward "$P0_CAMERA_FORWARD")
    start_commands=$'start.release\nplayer.view third'
fi

root="$SMOKE_ROOT_DIR"
port="${BYRO_DEBUG_PORT:-19793}"
limit="${BYROREDUX_SMOKE_TIMEOUT:-180}"
if [[ ! "$limit" =~ ^[1-9][0-9]*$ ]]; then
    echo 'smoke[mot-locomotion]: timeout must be a positive number of seconds' >&2
    exit 2
fi
out="$(mktemp -d /tmp/byro-mot-locomotion.XXXXXX)"
engine_pid=""
trap 'smoke_stop_engine "$engine_pid"' EXIT
trap 'exit 130' INT
trap 'exit 143' TERM

fail() {
    echo "smoke[mot-locomotion]: FAIL -- $* (artifacts: $out)" >&2
    exit 1
}

debug_command() {
    local command="$1" destination="$2"
    timeout "$limit" env BYRO_DEBUG_PORT="$port" "$root/target/release/byro-dbg" >"$destination" 2>&1 <<EOF
$command
.quit
EOF
}

poll_status() {
    local destination="$1" pattern="$2" deadline=$((SECONDS + limit))
    while ((SECONDS < deadline)) && kill -0 "$engine_pid" 2>/dev/null; do
        if debug_command 'player.status' "$destination" && grep -Eq "$pattern" "$destination"; then
            return 0
        fi
        sleep 0.15
    done
    fail "no matching player status in $destination"
}

cd "$root"
revision="$(git rev-parse HEAD)"
source_status="$(git status --porcelain -- byroredux crates tools Cargo.toml Cargo.lock rust-toolchain.toml)"
source_dirty=false
[[ -z "$source_status" ]] || source_dirty=true
pinned_cargo="$(rustup which --toolchain 1.100.0 cargo)"
PATH="$(dirname "$pinned_cargo"):$PATH" "$pinned_cargo" build --release --quiet -p byroredux -p byro-dbg \
    >"$out/build.log" 2>&1 || fail 'release build failed'
echo "smoke[mot-locomotion]: artifacts: $out"
export BYRO_DEBUG_SERVER=1

for ((run = 1; run <= runs; run++)); do
    leg="$out/run-$run"
    mkdir -p "$leg"
    smoke_require_free_port "$port"
    env BYRO_DEBUG_PORT="$port" BYROREDUX_SETTINGS_PATH="$leg/settings.toml" RUST_LOG=info \
        "${SMOKE_HEADLESS[@]}" "$root/target/release/byroredux" "${SMOKE_ENGINE_ARGS[@]}" \
        --cell "$cell" "${spawn_args[@]}" \
        --player --window-size 960x540 --upscaler taa --bench-frames 30 --bench-hold \
        >"$leg/engine.stdout" 2>"$leg/engine.stderr" &
    engine_pid=$!
    deadline=$((SECONDS + limit))
    until grep -Fq 'bench-hold:' "$leg/engine.stderr"; do
        if ! kill -0 "$engine_pid" 2>/dev/null || ((SECONDS >= deadline)); then
            fail "engine did not reach bench-hold for run $run"
        fi
        sleep 0.2
    done
    smoke_end_boot_conversation "$leg/dialogue.log"
    smoke_answer_message_boxes "$leg/message.log"
    debug_command "$start_commands" "$leg/start.log" || fail 'could not set the start state'
    grep -Fq 'player.view: ThirdPerson' "$leg/start.log" || fail 'could not switch to third person'
    poll_status "$leg/before.log" 'grounded=true'
    for action in right left; do
        debug_command "input.hold $action 24" "$leg/$action.input" || fail "could not inject $action"
        grep -Fq 'for 24 frames' "$leg/$action.input" || fail "hold $action was refused"
        poll_status "$leg/$action.active" 'input_hold_frames_remaining=[1-9][0-9]*'
        poll_status "$leg/$action.log" 'input_hold_frames_remaining=0'
    done
    debug_command 'player.body' "$leg/body.log" || fail 'could not inspect the player body'
    debug_command 'engine.quit' "$leg/quit.log" || true
    smoke_stop_engine "$engine_pid"
    engine_pid=""
done

python3 - "$out" "$revision" "$source_dirty" "$SMOKE_GAME" "$cell" "$runs" <<'PY'
import json
import re
import sys
from math import dist, isfinite
from pathlib import Path

directory, revision, source_dirty, game, cell, runs = sys.argv[1:]
directory = Path(directory)
samples = []
for run in range(1, int(runs) + 1):
    leg = directory / f"run-{run}"
    poses = {}
    for phase in ("before", "right", "left"):
        status = (leg / f"{phase}.log").read_text()
        match = re.search(r"body=\(([^)]+)\).* grounded=(true|false)", status)
        if "mode=Character" not in status or not match:
            sys.exit(f"no measured character capsule in {leg / phase}")
        position = list(map(float, match[1].split(",")))
        if len(position) != 3 or not all(map(isfinite, position)):
            sys.exit(f"non-finite or incomplete capsule pose in {leg / phase}")
        poses[phase] = {"position_bu": position, "grounded": match[2] == "true"}

    def horizontal(a, b):
        return dist(poses[a]["position_bu"][::2], poses[b]["position_bu"][::2])

    samples.append({"run": run, "poses": poses,
                    "right_bu": round(horizontal("before", "right"), 2),
                    "left_bu": round(horizontal("right", "left"), 2),
                    "return_error_bu": round(horizontal("before", "left"), 2)})

report = {"revision": revision, "engine_sources_dirty": source_dirty == "true",
          "game": game, "cell": cell, "clock": "frame-counted-live",
          "held_frames_per_leg": 24, "samples": samples,
          "unavailable_metrics": [
              "planted-foot slip", "limited-tick share", "switch discontinuity",
              "foot height error", "swing penetration", "stair smoothness",
              "warping error", "pose distortion", "body offset", "facing turn rate",
              "body tilt error", "body penetration", "lean from level", "steepest ground held",
              "anchor error", "input response", "disposition coverage", "derived-record coverage",
              "pose cost", "determinism",
          ]}
(directory / "results.json").write_text(json.dumps(report, indent=2) + "\n")
print(json.dumps(report, separators=(",", ":")))
PY

echo "smoke[mot-locomotion]: measured $runs frame-counted run(s); $out/results.json"
