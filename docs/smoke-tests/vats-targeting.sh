#!/usr/bin/env bash
# vats-targeting.sh — VATS first live gate (#6350, Phases 1–3).
#
# Drives the targeting loop on FNV or FO3 through the debug console:
# equip the 10mm, enter VATS (world freezes), price the settler's limb
# table, queue two torso shots with Concentrated Fire (the second shows
# the bonus), confirm (AP charged, playback lands the attacks through the
# combat funnel), leave.
#
# ⚠ PLUMBING SCOPE — what a green run here does and does NOT mean:
# this gate covers the DATA→MODEL→SCAN→QUEUE→EXECUTION plumbing, not
# limb fidelity. It does not verify per-limb damage routing (BPTD part
# damage multipliers → limb-condition actor values — Phase 4), playback
# cinematics (CAMS), the projected-area screen-percentage integration
# (the scan samples a three-ray occlusion fan), or the in-game VATS
# overlay. A green run with part selection entirely ignored would still
# land a hit — the per-part damage assertion lands with Phase 4.
#
# SKIP≠PASS (#5427): no game data on disk measures nothing — exit 77.

set -u
# Measure the shipped game, not the installed mods (#8110).
source "$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)/lib/fnv_data.sh"
use_vanilla_fnv
PORT="${BYROREDUX_VATS_PORT:-9979}"
LOG_DIR="$(mktemp -d /tmp/byro-vats-XXXXXX)"
engine_pid=""
TIMEOUT="${BYROREDUX_VATS_STARTUP_TIMEOUT:-180}"

stop_engine() {
    [ -n "$engine_pid" ] && kill "$engine_pid" 2>/dev/null
    wait "$engine_pid" 2>/dev/null
}
trap stop_engine EXIT
trap 'exit 130' INT
trap 'exit 143' TERM

fail() {
    echo "smoke[vats-targeting]: FAIL -- $*" >&2
    echo "artifacts: $LOG_DIR" >&2
    exit 1
}

game=${1:-fnv}
case "$game" in
    fnv)
        DATA="${BYROREDUX_FNV_DATA:-/mnt/data/SteamLibrary/steamapps/common/Fallout New Vegas/Data}"
        master=FalloutNV.esm
        cell=GSProspectorSaloonInterior
        ;;
    fo3)
        DATA="${BYROREDUX_FO3_DATA:-/mnt/data/SteamLibrary/steamapps/common/Fallout 3 goty/Data}"
        master=Fallout3.esm
        cell=MegatonMoriartysSaloon
        ;;
    *) echo "Usage: $0 [fnv|fo3]" >&2; exit 2 ;;
esac
for f in "$master" "Fallout - Meshes.bsa" "Fallout - Textures.bsa"; do
    if [ ! -f "$DATA/$f" ]; then
        echo "smoke[vats-targeting]: SKIP -- missing $DATA/$f"
        exit 77
    fi
done

if ss -ltn "sport = :$PORT" | grep -q LISTEN; then
    fail "port $PORT already occupied; refusing to attach to another session"
fi

if [[ -z "${BYROREDUX_ENGINE_BIN:-}" || -z "${BYROREDUX_DBG_BIN:-}" ]]; then
    cargo build --release --offline --quiet -p byroredux -p byro-dbg \
        || fail "release build failed"
fi
engine=${BYROREDUX_ENGINE_BIN:-target/release/byroredux}
debugger=${BYROREDUX_DBG_BIN:-target/release/byro-dbg}

debug_command() {
    timeout "$TIMEOUT" env BYRO_DEBUG_PORT="$PORT" "$debugger" \
        >"$2" 2>&1 <<EOF
$1
.quit
EOF
}

wait_log() {
    local file="$1" pattern="$2" deadline=$((SECONDS + TIMEOUT))
    until grep -Fq "$pattern" "$file"; do
        kill -0 "$engine_pid" 2>/dev/null || fail "engine exited waiting for $pattern"
        (( SECONDS < deadline )) || fail "timeout waiting for $pattern"
        sleep 0.25
    done
}

env BYRO_DEBUG_PORT="$PORT" BYRO_DEBUG_SERVER=1 \
    RUST_LOG="warn,byroredux::app_events=info" \
    BYROREDUX_SETTINGS_PATH="$LOG_DIR/settings.toml" BYROREDUX_SAVE_DIR="$LOG_DIR/saves" \
    "$engine" --esm "$DATA/$master" --cell "$cell" \
    --bsa "$DATA/Fallout - Meshes.bsa" --textures-bsa "$DATA/Fallout - Textures.bsa" \
    --player --upscaler taa --window-size 960x540 --bench-mode system-live --bench-frames 4 --bench-hold \
    >"$LOG_DIR/engine.log" 2>&1 &
engine_pid=$!

wait_log "$LOG_DIR/engine.log" "bench-hold:"

# 1 — Baseline: no mode.
debug_command "vats.status" "$LOG_DIR/00-baseline.out"
grep -Fq "mode=none" "$LOG_DIR/00-baseline.out" || fail "baseline is not mode=none"

# 2 — Give + equip the 10mm pistol (FNV 0x0000434F, wiki-pinned AP 17).
debug_command "start.release
inv.add 434F 1
inv.equip 434F" "$LOG_DIR/01-equip.out"
grep -Fq "queued equip toggle" "$LOG_DIR/01-equip.out" || fail "inv.equip queued nothing"

# 3 — Enter and scan before switching the camera to free placement.
# Sample from inside the fixture room, close enough to see the target
# even when the default 200-unit cam.tp offset is outside its walls.
debug_command "vats.enter
vats.status" "$LOG_DIR/02-enter.out"
grep -Fq "mode=target-select" "$LOG_DIR/02-enter.out" || fail "vats.enter did not reach target-select"
grep -Fq "world_time_scale=0.00" "$LOG_DIR/02-enter.out" || fail "VATS did not publish the freeze scale"
TARGET_ENTITY=$(grep -oE "entity=[0-9]+" "$LOG_DIR/02-enter.out" | head -1 | cut -d= -f2)
[ -n "$TARGET_ENTITY" ] || fail "scan listed no target entities"
debug_command "cam.fly on
cam.tp $TARGET_ENTITY" "$LOG_DIR/02b-camera.out"
target_xyz=$(sed -nE 's/.*look at entity [0-9]+ at \(([-.0-9]+), ([-.0-9]+), ([-.0-9]+)\).*/\1 \2 \3/p' "$LOG_DIR/02b-camera.out")
[[ -n "$target_xyz" ]] || fail "could not locate target $TARGET_ENTITY"
read -r x y z <<< "$target_xyz"
visible=0
while read -r position; do
    debug_command "cam.pos $position
vats.scan
vats.status" "$LOG_DIR/02b-rescan.out"
    if grep -Eq "entity=$TARGET_ENTITY part=Torso hit=[1-9][0-9]*%" "$LOG_DIR/02b-rescan.out"; then
        visible=1
        break
    fi
done < <(awk -v x="$x" -v y="$y" -v z="$z" 'BEGIN {
    print x, y+64, z+64;
    print x, y+64, z-64;
    print x+64, y+64, z;
    print x-64, y+64, z;
}')
(( visible )) || fail "could not price a visible Torso on entity $TARGET_ENTITY"
grep -Fq "world_time_scale=0.00" "$LOG_DIR/02b-rescan.out" || fail "re-scan lost the freeze"
grep -Fq "ap=17" "$LOG_DIR/02b-rescan.out" \
    || fail "parts not priced at the 10mm's authored AP (17)"

# 3b — The shot is priced at the shooter's own skill, the one the weapon's DNAM names: the 10mm's
# code 41 is AVSmallGuns (0x4B9, FNV's "Guns"). A price that ignores it would not move here.
torso_hit() { sed -nE "s/.*entity=$TARGET_ENTITY part=Torso hit=([0-9]+)%.*/\1/p" "$1" | head -1; }
debug_command "player.status" "$LOG_DIR/02c-player.out"
PLAYER_ENTITY=$(grep -oE "player=[0-9]+" "$LOG_DIR/02c-player.out" | head -1 | cut -d= -f2)
[ -n "$PLAYER_ENTITY" ] || fail "player.status named no player"
BOOT_HIT=$(torso_hit "$LOG_DIR/02b-rescan.out")
debug_command "setav $PLAYER_ENTITY 0x4B9 5
vats.scan
vats.status" "$LOG_DIR/02d-green.out"
GREEN_HIT=$(torso_hit "$LOG_DIR/02d-green.out")
debug_command "setav $PLAYER_ENTITY 0x4B9 100
vats.scan
vats.status" "$LOG_DIR/02e-expert.out"
EXPERT_HIT=$(torso_hit "$LOG_DIR/02e-expert.out")
[ -n "$BOOT_HIT" ] && [ -n "$GREEN_HIT" ] && [ -n "$EXPERT_HIT" ] || fail "no Torso price for entity $TARGET_ENTITY"
echo "smoke[vats-targeting]: Torso hit: boot ${BOOT_HIT}%, Guns 5 ${GREEN_HIT}%, Guns 100 ${EXPERT_HIT}%"
(( EXPERT_HIT > GREEN_HIT )) || fail "Guns 100 (${EXPERT_HIT}%) does not beat Guns 5 (${GREEN_HIT}%): the skill is not pricing the shot"

# 4 — Concentrated Fire (PERK-HOOK-003, A7): with the perk (ConcentratedFire, 0x44CAF in both masters),
# the second shot queued at one limb is priced above the first. Guns 5 again, so the first is far from
# the fVATSMaxChance cap that would hide the bonus. Then confirm: AP charged, attacks executed.
debug_command "perk.add 44CAF
setav $PLAYER_ENTITY 0x4B9 5
vats.scan
vats.queue Torso
vats.queue Torso
vats.confirm" "$LOG_DIR/03-confirm.out"
grep -Fq "perk.add: 00044CAF rank 1" "$LOG_DIR/03-confirm.out" || fail "perk.add did not give Concentrated Fire"
mapfile -t shots < <(sed -nE 's/.*queued Torso \(hit ([0-9]+)%.*/\1/p' "$LOG_DIR/03-confirm.out")
(( ${#shots[@]} == 2 )) || fail "expected two queued Torso shots, got ${#shots[@]}"
echo "smoke[vats-targeting]: queued Torso shots: ${shots[0]}% then ${shots[1]}%"
(( shots[1] > shots[0] )) || fail "the second shot at the torso (${shots[1]}%) shows no Concentrated Fire bonus over the first (${shots[0]}%)"
grep -Fq "playback started for 2 queued attack(s)" "$LOG_DIR/03-confirm.out" || fail "vats.confirm did not start playback"

# 5 — Back to the running world once the attack has played (vats-playback.sh checks the playback itself).
deadline=$((SECONDS + TIMEOUT))
until debug_command "vats.status" "$LOG_DIR/04-after.out" && grep -Fq "mode=none" "$LOG_DIR/04-after.out"; do
    (( SECONDS < deadline )) || break
    sleep 0.5
done
grep -Fq "mode=none" "$LOG_DIR/04-after.out" || fail "mode did not return to none after confirm"
grep -Fq "world_time_scale=1.00" "$LOG_DIR/04-after.out" || fail "world time scale did not restore"

echo "smoke[vats-targeting/$game]: PASS"
exit 0
