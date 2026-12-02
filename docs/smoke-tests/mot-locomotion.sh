#!/usr/bin/env bash
# MOT pre-tick baseline. Sample the player capsule during a short live route.
# Usage: mot-locomotion.sh [fnv|fo3|oblivion|skyrim_se|fo4] [repetitions] [--pose]
# The route uses the fixtures below. The holds count rendered frames;
# Phase 1 will replace that input surface for the simulated-time S7 check.
set -euo pipefail

source "$(dirname "${BASH_SOURCE[0]}")/lib/fixture.sh"
game="${1:-fnv}"
runs="${2:-5}"
mode="${3:-}"
case "$game" in
    fnv|fo3|oblivion|skyrim_se|skyrim|fo4) ;;
    *) echo "smoke[mot-locomotion]: unknown game '$game'" >&2; exit 2 ;;
esac
if (($# > 3)) || [[ ! "$runs" =~ ^([1-9]|[1-9][0-9])$ ]]; then
    echo "smoke[mot-locomotion]: repetitions must be in 1..99" >&2
    exit 2
fi
if [[ -n "$mode" && "$mode" != --pose ]]; then
    echo "smoke[mot-locomotion]: unknown mode '$mode'" >&2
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
held_frames=24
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

capture_pose() {
    local action="$1" destination="$2" deadline=$((SECONDS + limit))
    debug_command "player.motion.trace pose $action $held_frames" "$destination.arm" || fail "could not arm pose trial $action"
    grep -Fq "queued pose $action" "$destination.arm" || fail "pose trial $action was refused"
    while ((SECONDS < deadline)) && kill -0 "$engine_pid" 2>/dev/null; do
        if debug_command 'player.motion.trace pose' "$destination" \
            && grep -Eq 'status\\?":\\?"(complete|failed)' "$destination"; then
            return 0
        fi
        sleep 0.15
    done
    fail "pose trial $action did not finish"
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
    if [[ "$mode" == --pose ]]; then
        capture_pose idle "$leg/idle.pose"
        capture_pose right "$leg/right.pose"
    else
        for action in right left; do
            debug_command "player.motion.trace $action $held_frames" "$leg/$action.input" || fail "could not inject $action"
            grep -Fq "for $held_frames frames" "$leg/$action.input" || fail "hold $action was refused"
            poll_status "$leg/$action.active" 'input_hold_frames_remaining=[1-9][0-9]*'
            poll_status "$leg/$action.log" 'input_hold_frames_remaining=0'
            debug_command 'player.motion.trace' "$leg/$action.trace" || fail "could not read the $action trace"
        done
    fi
    debug_command 'player.body' "$leg/body.log" || fail 'could not inspect the player body'
    debug_command 'engine.quit' "$leg/quit.log" || true
    smoke_stop_engine "$engine_pid"
    engine_pid=""
done

python3 - "$out" "$revision" "$source_dirty" "$SMOKE_GAME" "$cell" "$runs" "$held_frames" "$mode" <<'PY'
import json
import re
import sys
from math import ceil, dist, isfinite
from pathlib import Path

directory, revision, source_dirty, game, cell, runs, held_frames, mode = sys.argv[1:]
directory = Path(directory)
held_frames = int(held_frames)

def read_trace(path):
    for line in path.read_text().splitlines():
        payload = line.removeprefix("byro> ")
        if payload.startswith('"{'):
            payload = json.loads(payload)
        if payload.startswith("{"):
            return json.loads(payload)
    sys.exit(f"missing trace in {path}")


def write_report(report):
    (directory / "results.json").write_text(json.dumps(report, indent=2) + "\n")
    print(json.dumps(report, separators=(",", ":")))


if mode == "--pose":
    samples = []
    for run in range(1, int(runs) + 1):
        leg = directory / f"run-{run}"
        idle, moving = (read_trace(leg / f"{action}.pose") for action in ("idle", "right"))
        if (idle["action"], moving["action"]) != ("idle", "right"):
            sys.exit(f"wrong pose trials in {leg}")
        unavailable = [trial["error"] for trial in (idle, moving) if trial["status"] == "failed"]
        if unavailable:
            if unavailable == ["no resolved player joints in the raster draw"] * 2:
                samples.append({"run": run, "unavailable": unavailable[0]})
                continue
            sys.exit(f"pose trial failed in {leg}: {unavailable}")
        poses = [trial["poses_bu"] for trial in (idle, moving)]
        if (any(trial["status"] != "complete" for trial in (idle, moving))
                or idle["frame_seconds"] != moving["frame_seconds"]
                or any(len(sequence) != held_frames + 1 for sequence in poses)):
            sys.exit(f"unpaired pose traces in {leg}")
        visible = [set(frame) for sequence in poses for frame in sequence]
        observed = set.union(*visible)
        common = set.intersection(*visible)
        if not common:
            samples.append({"run": run, "unavailable": "no joints present in every frame of both trials",
                            "observed_joint_count": len(observed)})
            continue
        distances = [max(dist(pose_a[joint], pose_b[joint]) for joint in common)
                     for pose_a, pose_b in zip(*poses, strict=True)]
        if not all(isfinite(value) for value in distances) or distances[0] > 0.01:
            sys.exit(f"pose trials disagree at the starting frame in {leg}: {distances[0]:.5f} BU")
        samples.append({"run": run, "joint_count": len(common), "observed_joint_count": len(observed),
                        "frame_seconds": idle["frame_seconds"], "start_delta_bu": distances[0],
                        "max_joint_delta_bu_by_frame": distances[1:]})
    write_report({"revision": revision, "engine_sources_dirty": source_dirty == "true",
                  "game": game, "cell": cell, "clock": "fixed-per-frame-diagnostic",
                  "held_frames_per_leg": held_frames, "samples": samples})
    sys.exit(0)


def capsule_response(path, expected_steps):
    trace = read_trace(path)
    steps = trace["steps"]
    if trace["requested_steps"] != expected_steps or len(steps) != expected_steps:
        sys.exit(f"expected {expected_steps} controller steps in {path}, got {len(steps)}")

    frame_seconds = step_seconds = 0.0
    reached = None
    for index, step in enumerate(steps, 1):
        x, z = step["requested_xz_bu"]
        x0, _, z0 = step["before_bu"]
        x1, _, z1 = step["after_bu"]
        frame_dt, step_dt = step["frame_seconds"], step["step_seconds"]
        values = (x, z, x0, z0, x1, z1, frame_dt, step_dt)
        if not all(isinstance(value, (int, float)) and isfinite(value) for value in values):
            sys.exit(f"non-finite capsule trace at step {index} in {path}")
        request_squared = x * x + z * z
        if request_squared == 0.0 or step["swimming"] or not 0.0 < step_dt <= frame_dt:
            sys.exit(f"no valid dry movement request at step {index} in {path}")
        frame_seconds += frame_dt
        step_seconds += step_dt
        # Project the actual displacement onto the request's direction. Both
        # speeds would use the same controller dt, which cancels in this ratio.
        progress = ((x1 - x0) * x + (z1 - z0) * z) / request_squared
        if reached is None and progress >= 0.9:
            reached = {"steps_to_90_percent": index,
                       "frame_ms_to_90_percent": round(1000 * frame_seconds, 3),
                       "controller_ms_to_90_percent": round(1000 * step_seconds, 3)}
    return reached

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
                    "return_error_bu": round(horizontal("before", "left"), 2),
                    "capsule_response": {action: capsule_response(leg / f"{action}.trace", held_frames)
                                         for action in ("right", "left")}})

hold_responses = [response for sample in samples for response in sample["capsule_response"].values()
                  if response is not None]
response_summary = {"holds": 2 * len(samples), "reached_90_percent": len(hold_responses)}
for field in ("steps_to_90_percent", "frame_ms_to_90_percent", "controller_ms_to_90_percent"):
    measures = sorted(response[field] for response in hold_responses)
    response_summary[field] = (None if not measures else
                               {"p95": measures[ceil(0.95 * len(measures)) - 1], "max": measures[-1]})

report = {"revision": revision, "engine_sources_dirty": source_dirty == "true",
          "game": game, "cell": cell, "clock": "frame-counted-live",
          "held_frames_per_leg": held_frames, "samples": samples,
          "capsule_response_summary": response_summary,
          "unavailable_metrics": [
              "planted-foot slip", "limited-tick share", "switch discontinuity",
              "foot height error", "swing penetration", "stair smoothness",
              "warping error", "pose distortion", "body offset", "facing turn rate",
              "body tilt error", "body penetration", "lean from level", "steepest ground held",
              "anchor error", "presented-pose response", "disposition coverage", "derived-record coverage",
              "pose cost", "determinism",
          ]}
write_report(report)
PY

echo "smoke[mot-locomotion]: recorded $runs ${mode:+paired-pose }run(s); $out/results.json"
