#!/usr/bin/env bash
# vats-playback.sh — VATS playback live gate (#6647; PRD `vats` §7.2 scenario 5, A5).
#
# FNV: equip the 10mm, queue torso shots on a patron, confirm, and watch the
# sequence through `vats.status`:
#   - `mode=playback`, with the active camera shot's Global multiplier as the
#     published world time scale (0.00 only under the first-person fallback);
#   - the player's body naming the weapon's attack clip (`attack_anim=`,
#     VATS-PLAY-010);
#   - an authored shot camera drawing the view (`view=<camera mesh> eye=(...)`,
#     VATS-PLAY-003);
#   - `mode=none` after the last attack, the world at 1.00 and `view=player`.
# ActionPoints is read from the player's `ActorValues` (byro-dbg component
# query): it drops once, by the reservation, and never again during playback.
#
# Usage: vats-playback.sh            (needs a Vulkan device, xvfb-run and FNV)
# SKIP≠PASS (#5427): no game data on disk measures nothing — exit 77.

set -u
# SMOKE_HEADLESS, smoke_require_free_port, smoke_stop_engine.
# shellcheck source=lib/fixture.sh
source "$(dirname "${BASH_SOURCE[0]}")/lib/fixture.sh"
use_vanilla_fnv
set +e
cd "$SMOKE_ROOT_DIR" || exit 1

PORT="${BYROREDUX_VATS_PLAYBACK_PORT:-9981}"
TIMEOUT="${BYROREDUX_VATS_STARTUP_TIMEOUT:-180}"
SHOTS=3
DATA="${BYROREDUX_FNV_DATA:-/mnt/data/SteamLibrary/steamapps/common/Fallout New Vegas/Data}"
for f in FalloutNV.esm "Fallout - Meshes.bsa" "Fallout - Textures.bsa"; do
    if [ ! -f "$DATA/$f" ]; then
        echo "smoke[vats-playback]: SKIP -- missing $DATA/$f"
        exit 77
    fi
done

LOG_DIR="$(mktemp -d /tmp/byro-vats-playback-XXXXXX)"
engine_pid=""
fail() {
    echo "smoke[vats-playback]: FAIL -- $*" >&2
    echo "artifacts: $LOG_DIR" >&2
    exit 1
}
stop() { [ -n "$engine_pid" ] && smoke_stop_engine "$engine_pid" "$PORT"; engine_pid=""; }
trap stop EXIT
trap 'exit 130' INT
trap 'exit 143' TERM

smoke_require_free_port "$PORT" || fail "port $PORT already occupied"
if [[ -z "${BYROREDUX_ENGINE_BIN:-}" || -z "${BYROREDUX_DBG_BIN:-}" ]]; then
    cargo build --release --offline --quiet -p byroredux -p byro-dbg || fail "release build failed"
fi
engine=${BYROREDUX_ENGINE_BIN:-target/release/byroredux}
debugger=${BYROREDUX_DBG_BIN:-target/release/byro-dbg}

debug_command() {
    timeout "$TIMEOUT" env BYRO_DEBUG_PORT="$PORT" "$debugger" >"$2" 2>&1 <<CMDS
$1
.quit
CMDS
    sed -i 's/\\n/\n/g' "$2"
}

"${SMOKE_HEADLESS[@]}" env BYRO_DEBUG_PORT="$PORT" BYRO_DEBUG_SERVER=1 \
    RUST_LOG="warn,byroredux::app_events=info,byroredux::systems::vats_anim=info,byroredux::npc_spawn=info" \
    BYROREDUX_SETTINGS_PATH="$LOG_DIR/settings.toml" BYROREDUX_SAVE_DIR="$LOG_DIR/saves" \
    "$engine" --esm "$DATA/FalloutNV.esm" --cell GSProspectorSaloonInterior \
    --bsa "$DATA/Fallout - Meshes.bsa" --textures-bsa "$DATA/Fallout - Textures.bsa" \
    --player --upscaler taa --window-size 960x540 --bench-mode system-live --bench-frames 4 --bench-hold \
    >"$LOG_DIR/engine.log" 2>&1 &
engine_pid=$!
deadline=$((SECONDS + TIMEOUT))
until grep -Fq 'bench-hold:' "$LOG_DIR/engine.log"; do
    kill -0 "$engine_pid" 2>/dev/null || fail "engine exited before bench-hold"
    (( SECONDS < deadline )) || fail "timeout waiting for bench-hold"
    sleep 0.25
done

# 1 — Equip the 10mm (FNV 0x0000434F) and find a patron to shoot.
debug_command "start.release
inv.add 434F 1
inv.equip 434F" "$LOG_DIR/01-equip.out"
grep -Fq "queued equip toggle" "$LOG_DIR/01-equip.out" || fail "inv.equip queued nothing"
smoke_end_boot_conversation "$LOG_DIR/01b-dialogue.out" restored
debug_command "vats.enter
vats.status" "$LOG_DIR/02-enter.out"
grep -Fq "mode=target-select" "$LOG_DIR/02-enter.out" || fail "vats.enter did not reach target-select"
TARGET=$(grep -oE "entity=[0-9]+" "$LOG_DIR/02-enter.out" | head -1 | cut -d= -f2)
[ -n "$TARGET" ] || fail "scan listed no targets"
debug_command "cam.fly on
cam.tp $TARGET" "$LOG_DIR/02b-camera.out"
xyz=$(sed -nE 's/.*look at entity [0-9]+ at \(([-.0-9]+), ([-.0-9]+), ([-.0-9]+)\).*/\1 \2 \3/p' "$LOG_DIR/02b-camera.out")
[ -n "$xyz" ] || fail "could not locate target $TARGET"
read -r x y z <<< "$xyz"
visible=0
while read -r position; do
    debug_command "cam.pos $position
vats.scan
vats.status" "$LOG_DIR/02c-rescan.out"
    if grep -Eq "entity=$TARGET part=Torso hit=[1-9][0-9]*%" "$LOG_DIR/02c-rescan.out"; then
        visible=1
        break
    fi
done < <(awk -v x="$x" -v y="$y" -v z="$z" 'BEGIN { print x, y+64, z+64; print x, y+64, z-64; print x+64, y+64, z; print x-64, y+64, z }')
(( visible )) || fail "could not price a visible Torso on entity $TARGET"

debug_command "player.status" "$LOG_DIR/02d-player.out"
PLAYER=$(grep -oE "player=[0-9]+" "$LOG_DIR/02d-player.out" | head -1 | cut -d= -f2)
[ -n "$PLAYER" ] || fail "player.status named no player"
# The action points spent, from the player's `ActorValues` component: the `damage` of FNV's ActionPoints entry
# (actor value form 1100).
spent() { awk '/"1100": \{/ { in_ap = 1 } in_ap && /"damage":/ { gsub(/[^0-9.]/, "", $2); print $2; exit }' "$1"; }

# 2 — Queue, record the pool, confirm.
queue=""
for ((i = 0; i < SHOTS; i++)); do queue+="vats.queue Torso"$'\n'; done
debug_command "${queue}vats.status
($PLAYER).ActorValues" "$LOG_DIR/03-queued.out"
RESERVED=$(sed -nE 's/.*ap_reserved=([0-9]+).*/\1/p' "$LOG_DIR/03-queued.out" | head -1)
BEFORE=$(spent "$LOG_DIR/03-queued.out")
[ -n "$RESERVED" ] && [ "$RESERVED" -gt 0 ] || fail "nothing was reserved by the queue"
[ -n "$BEFORE" ] || fail "the player's ActorValues carried no ActionPoints entry"

debug_command "vats.confirm
vats.status
($PLAYER).ActorValues" "$LOG_DIR/04-confirm.out"
grep -Fq "playback started for $SHOTS queued attack(s)" "$LOG_DIR/04-confirm.out" || fail "vats.confirm did not start playback"

AFTER=$(spent "$LOG_DIR/04-confirm.out")
[ -n "$AFTER" ] || fail "no ActionPoints entry after confirm"
# Regeneration may already have returned a little by the time of the read.
awk -v b="$BEFORE" -v a="$AFTER" -v r="$RESERVED" 'BEGIN { d = (b + r) - a; exit !(d >= -0.01 && d <= 1.0) }' \
    || fail "ActionPoints did not drop by the reservation: spent $BEFORE -> $AFTER, reserved $RESERVED"

# 3 — Watch playback to its end. The pool must never be charged again.
: >"$LOG_DIR/05-playback.out"
deadline=$((SECONDS + TIMEOUT))
last=$AFTER
while :; do
    debug_command "vats.status
($PLAYER).ActorValues" "$LOG_DIR/05-poll.out"
    cat "$LOG_DIR/05-poll.out" >>"$LOG_DIR/05-playback.out"
    now=$(spent "$LOG_DIR/05-poll.out")
    awk -v l="$last" -v n="$now" 'BEGIN { exit !(n != "" && n <= l + 0.01) }' \
        || fail "ActionPoints dropped a second time during playback: spent $last -> $now"
    last=$now
    grep -Fq "mode=none" "$LOG_DIR/05-poll.out" && break
    (( SECONDS < deadline )) || fail "playback never returned to mode=none"
    timeout 0.1 tail -f /dev/null
done
grep -Fq "mode=playback" "$LOG_DIR/05-playback.out" || fail "mode=playback was never observed"
grep -Eq "attack_anim=1hpattack[a-z0-9_]+" "$LOG_DIR/05-playback.out" \
    || fail "the player's body never named the 10mm's attack clip"
SCALES=$(grep -oE "mode=playback world_time_scale=[0-9.]+" "$LOG_DIR/05-playback.out" | cut -d= -f3 | sort -u | tr '\n' ' ')
PATHS=$(grep -oE "camera_path=[0-9A-F]+|camera_path=none" "$LOG_DIR/05-playback.out" | cut -d= -f2 | sort -u | tr '\n' ' ')
ANIMS=$(grep -oE "attack_anim=[a-z0-9_]+" "$LOG_DIR/05-playback.out" | cut -d= -f2 | sort -u | tr '\n' ' ')
VIEWS=$(grep -oE "view=[a-z0-9_-]+ eye=" "$LOG_DIR/05-playback.out" | cut -d= -f2 | awk '{print $1}' | sort -u | tr '\n' ' ')
echo "smoke[vats-playback]: world scales ${SCALES}| camera paths ${PATHS}| attack clips ${ANIMS}| views ${VIEWS}"
[ -n "$VIEWS" ] || fail "no shot camera was ever staged"
# The published scale is the active shot's Global multiplier, and 0.00 only under the first-person fallback.
if grep -Fq "camera_path=none" "$LOG_DIR/05-playback.out"; then
    grep -Eq "mode=playback world_time_scale=0\.00" "$LOG_DIR/05-playback.out" || fail "the first-person fallback did not freeze the world"
else
    grep -Eq "shot=[1-9][0-9]*/[1-9]" "$LOG_DIR/05-playback.out" || fail "a camera path was picked but no shot was active"
fi

# 4 — The world resumes.
grep -Fq "world_time_scale=1.00" "$LOG_DIR/05-poll.out" || fail "world time scale did not restore"
# The shot is cleared by the app loop after the scheduler, which is where the console command runs: read again.
debug_command "vats.status" "$LOG_DIR/06-after.out"
grep -Fq "view=player" "$LOG_DIR/06-after.out" || fail "the player's view did not return"
echo "smoke[vats-playback]: PASS -- $SHOTS attacks, ActionPoints spent $BEFORE -> $AFTER (reserved $RESERVED); logs in $LOG_DIR"
