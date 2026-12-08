#!/usr/bin/env bash
# Ghost Town Gunfight (VMS16), through victory and a quickload.
# Boot the shipped saloon and reproduce the tutorial handoff's Enable and
# Unlock effects. Use MoveTo for the trigger crossing and the walk to the gas
# station. The shipped trigger and dialogue scripts drive quest progress.
# At the gunfight, deliver actor deaths with ObScript Kill so this gate tests
# the authored death handlers and victory state without replaying combat input.
set -euo pipefail

source "$(dirname "${BASH_SOURCE[0]}")/lib/fixture.sh"
smoke_load_fixture fnv-ghost-town-gunfight fnv
smoke_require_data

engine="${BYRO_GTG_ENGINE_BIN:-$SMOKE_ROOT_DIR/target/release/byroredux}"
debugger="${BYRO_GTG_DEBUG_BIN:-$SMOKE_ROOT_DIR/target/release/byro-dbg}"
export BYRO_DEBUG_PORT="${BYRO_DEBUG_PORT:-9876}"
if ss -ltn "sport = :$BYRO_DEBUG_PORT" | grep -q LISTEN; then
    echo "smoke[$SMOKE_GATE]: FAIL -- port $BYRO_DEBUG_PORT already occupied; refusing to attach to another session" >&2
    exit 1
fi
if [[ ! -x "$engine" || ! -x "$debugger" ]]; then
    (cd "$SMOKE_ROOT_DIR" && cargo build --release -p byroredux -p byro-dbg)
fi

logs=$(mktemp -d /tmp/byro-fnv-ghost-town-gunfight.XXXXXX)
engine_pid=""
cleanup() {
    local result=$?
    if [[ -n "$engine_pid" ]]; then
        kill -TERM "$engine_pid" 2>/dev/null || true
        wait "$engine_pid" 2>/dev/null || true
    fi
    if (( result != 0 || ${BYROREDUX_KEEP_ARTIFACTS:-0} )); then
        echo "smoke[$SMOKE_GATE]: logs at $logs"
    else
        rm -rf "$logs"
    fi
}
trap cleanup EXIT
trap 'exit 130' INT
trap 'exit 143' TERM

fail() { echo "smoke[$SMOKE_GATE]: FAIL -- $*" >&2; exit 1; }
ask() {
    { printf '%s\n' "$@" .quit; } | timeout 15 "$debugger" >"$logs/debug.last" 2>&1
    sed 's/\\n/\n/g' "$logs/debug.last"
}
wait_for() {
    local pattern=$1 command=$2 output deadline=$((SECONDS + 60))
    until output=$(ask "$command") && grep -Eq -- "$pattern" <<< "$output"; do
        kill -0 "$engine_pid" 2>/dev/null || fail "engine exited while waiting for $command"
        (( SECONDS < deadline )) || fail "waiting for $pattern from $command"
        sleep 0.5
    done
    printf '%s\n' "$output"
}
wait_for_log() {
    local pattern=$1 from_line=${2:-1} deadline=$((SECONDS + 120))
    until tail -n +"$from_line" "$logs/engine.log" | grep -F -- "$pattern" >/dev/null; do
        kill -0 "$engine_pid" 2>/dev/null || fail "engine exited while waiting for $pattern"
        (( SECONDS < deadline )) || fail "waiting for $pattern"
        sleep 0.5
    done
}
reply() {
    local topic=$1 output
    wait_for 'speaking=false' dialogue.status >/dev/null
    output=$(ask "dialogue.select 0x$topic")
    [[ $output == *'→ info '* ]] || fail "dialogue topic $topic was unavailable ($output)"
}
activate() {
    local output
    output=$(ask "script.activate $1")
    [[ $output == *'ActivateEvent emitted'* ]] || fail "could not activate $1 ($output)"
}
enter() {
    local from_line
    from_line=$(( $(wc -l < "$logs/engine.log") + 1 ))
    activate "$1"
    wait_for_log "Cell transition applied: → $2" "$from_line"
}
approach_door() {
    local form=$1 destination=$2 doors
    ask "obscript.cmd $player 109e r:$form" >/dev/null
    doors=$(wait_for "door +[0-9]+ +-> $destination" door.list)
    awk -v destination="$destination" '$2 == "door" && $5 == destination { print $3; exit }' <<< "$doors"
}

cd "$SMOKE_DATA"
env BYRO_DEBUG_SERVER=1 BYROREDUX_SETTINGS_PATH="$logs/settings.toml" BYROREDUX_SAVE_DIR="$logs/saves" \
    RUST_LOG="warn,byroredux::app_step=info,byroredux::loading_screen=info,byroredux::save_io::live_load=info" \
    timeout --kill-after=5s 300s "${SMOKE_HEADLESS[@]}" "$engine" "${SMOKE_ENGINE_ARGS[@]}" \
    --cell "$P0_CELL" --player --radius 3 --window-size 640x360 --upscaler taa \
    --bench-mode system-live --bench-frames 4 --bench-hold >"$logs/engine.log" 2>&1 &
engine_pid=$!
wait_for_log 'bench-hold:'
wait_for "speaker 'Sunny Smiles'" dialogue.status >/dev/null
ask dialogue.end start.release >/dev/null

quest='quest.show 0x00104eae'
objects=$(ask 'obscript.objects 2000')
trigger=$(awk '$1 == "entity" && $4 == "0010521E" { print $2; exit }' <<< "$objects")
trudy=$(awk '$1 == "entity" && $4 == "00104C6D" { print $2; exit }' <<< "$objects")
cobb=$(awk '$1 == "entity" && $4 == "00104C68" { print $2; exit }' <<< "$objects")
player=$(ask player.status | sed -n 's/.*mode=Character player=\([0-9]*\).*/\1/p')
[[ -n "$trigger" && -n "$trudy" && -n "$cobb" && -n "$player" ]] || fail "missing saloon references"
trigger_row=$(awk '$1 == "entity" && $4 == "0010521E" { print; exit }' <<< "$objects")
[[ $trigger_row != *'volume half='* ]] || fail "disabled trigger already had a volume"
ask "obscript.cmd $trigger 1021" "obscript.cmd $trudy 1021" "obscript.cmd $cobb 1021" >/dev/null
wait_for "entity $trigger ref 0010521E.*volume half=.*inside=Some\(false\)" 'obscript.objects 2000' >/dev/null
ask "obscript.cmd $player 109e r:0010521e" >/dev/null
wait_for 'bMetJoeCobb=1' "$quest" >"$logs/trigger-quest.log"

activate 0x00104c6d
reply 00104c37
reply 00104c35
wait_for 'current-stage: 5' "$quest" >"$logs/trudy-quest.log"
ask dialogue.end >/dev/null
saloon_exterior="exterior 'wastelandnv' (-17,0)"
saloon_interior="interior 'GSProspectorSaloonInterior'"
gas_exterior="exterior 'wastelandnv' (-19,0)"
gas_interior="interior 'GSGasStation'"
enter 0x0010618e "$saloon_exterior"
gas_door=$(approach_door 00109040 0010903F)
ask "obscript.cmd $gas_door 1073" >/dev/null
enter "$gas_door" "$gas_interior"

activate 0x00104c7d
reply 0015ebe7
reply 00104de6
reply 00104e66
reply 00104e64
reply 00104e63
wait_for '10: displayed=true completed=false' "$quest" >"$logs/ringo-quest.log"

enter 0x0010903f "$gas_exterior"
saloon_door=$(approach_door 0010636f 0010618E)
enter "$saloon_door" "$saloon_interior"
activate 0x00104e85
reply 00104e60
wait_for '50: displayed=true completed=false' "$quest" >"$logs/sunny-quest.log"
ask dialogue.end >/dev/null
enter 0x0010618e "$saloon_exterior"
gas_door=$(approach_door 00109040 0010903F)
enter "$gas_door" "$gas_interior"
activate 0x00104c7d
reply 00104e59
reply 00105cbe
wait_for '65: displayed=true completed=false' "$quest" >"$logs/rally-quest.log"
wait_for 'offers topic 0x105CFF' dialogue.status >"$logs/sunny-force-greet.log"
reply 00105cff
wait_for 'bGunFightStart=1' "$quest" >"$logs/fight-quest.log"
grep -Fq '70: displayed=true completed=false' "$logs/fight-quest.log" || fail "the gunfight objective is missing"

fight_from_line=$(( $(wc -l < "$logs/engine.log") + 1 ))
enter 0x0010903f "$gas_exterior"
wait_for 'actor 00104C68: in Exterior' 'actor.where 0x00104c68' >/dev/null
objects=$(ask 'obscript.objects 2000')
for reference in 00104C70 00104C72 00104C73 00104C75 00104C77 00104C68; do
    entity=$(awk -v reference="$reference" '$1 == "entity" && $4 == reference { print $2; exit }' <<< "$objects")
    [[ -n "$entity" ]] || fail "enemy reference $reference is missing"
    output=$(ask "obscript.cmd $entity 108b r:00000014")
    [[ $output == *'0x108b -> (no answer)'* && $output != *declined* ]] || fail "Kill on $reference failed ($output)"
done
wait_for 'QuestComplete=1' "$quest" >"$logs/victory-quest.log"
grep -Fq 'state: completed' "$logs/victory-quest.log" || fail "the quest stayed running"
grep -Fq '70: displayed=true completed=true' "$logs/victory-quest.log" || fail "the gunfight objective stayed open"

# A quicksave is refused while the exit door's loading screen is up. "Exterior full
# detail settled" is no signal for that: only a walked cell boundary logs it.
wait_for_log 'loading.screen: dismissed after destination frame' "$fight_from_line"
ask 'input.press quicksave' >/dev/null
save_deadline=$((SECONDS + 60))
until [[ -s "$logs/saves/save_0.ess" ]]; do
    (( SECONDS < save_deadline )) || fail "quicksave was not written"
    sleep 0.5
done
ask 'input.press quickload' >/dev/null
wait_for_log 'save load: restored player pose'
wait_for 'QuestComplete=1' "$quest" >"$logs/restored-quest.log"
grep -Fq 'current-stage: 100' "$logs/restored-quest.log" || fail "stage 100 did not survive quickload"
echo "smoke[$SMOKE_GATE]: PASS -- Cobb's trigger, recruitment, gunfight start, scripted deaths, and stage 100 after quickload"
