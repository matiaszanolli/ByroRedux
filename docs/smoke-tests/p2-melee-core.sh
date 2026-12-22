#!/usr/bin/env bash
# Playable-slice P2 core combat gate against a frozen actor fixture.
#
# Setup-only `combat.approach` repositions the real character capsule. Every
# hit still enters through `input.press attack` -> ActionBindings/ActionState
# -> camera ray -> actor-owned bone collider -> HitEvent -> Health/death.
#
# Game-parameterised (#3039): the cell, the frozen reference/base pair, the
# weapon family and the target's Health all come from `fixtures/<game>.env`.
# Pass the game as the first argument (or set `BYROREDUX_SMOKE_GAME`);
# default `skyrim_se`.
#
#   docs/smoke-tests/p2-melee-core.sh                   # Skyrim SE
#   docs/smoke-tests/p2-melee-core.sh fnv               # Fallout New Vegas

set -euo pipefail

source "$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)/lib/fixture.sh"
smoke_load_fixture p2-melee-core "$@"
smoke_require_fixture_fields \
    P2_CELL P2_PROBE_CELL_LINE P2_PROBE_NPC_LINE P2_TARGET_NAME \
    P2_TARGET_REFR_LINE P2_TARGET_HEALTH P2_BENCH_FRAMES P2_RAGDOLL_MAX_DISTANCE

ROOT_DIR="$SMOKE_ROOT_DIR"
ENGINE_BIN="$ROOT_DIR/target/release/byroredux"
DEBUG_BIN="$ROOT_DIR/target/release/byro-dbg"
PORT="${BYRO_DEBUG_PORT:-9876}"
BENCH_FRAMES="${BYROREDUX_SMOKE_FRAMES:-$P2_BENCH_FRAMES}"
TIMEOUT="${BYROREDUX_SMOKE_TIMEOUT:-360}"

LOG_DIR="$(mktemp -d /tmp/byro-p2-melee-core.XXXXXX)"
engine_pid=""
keep_artifacts="${BYROREDUX_SMOKE_KEEP_ARTIFACTS:-0}"
cleanup() {
    if [[ -n "$engine_pid" ]]; then
        kill -TERM "$engine_pid" 2>/dev/null || true
        wait "$engine_pid" 2>/dev/null || true
    fi
    if (( keep_artifacts == 0 )); then
        rm -rf "$LOG_DIR"
    else
        echo "smoke[p2-melee-core]: artifacts retained at $LOG_DIR"
    fi
}
trap cleanup EXIT INT TERM

# stderr of the engine session currently under test. Reassigned by
# `launch_held_engine` so a failure after the gate-5 relaunch (#3009) tails
# the RELOADED session's log rather than the terminated first one.
current_stderr="$LOG_DIR/engine.stderr"
fail() {
    keep_artifacts=1
    if [[ -n "$engine_pid" ]] && kill -0 "$engine_pid" 2>/dev/null; then
        local player_id
        player_id="$(grep -oE 'player=[0-9]+' "$LOG_DIR/player.status" 2>/dev/null | head -1 | cut -d= -f2 || true)"
        timeout 5 env BYRO_DEBUG_PORT="$PORT" "$DEBUG_BIN" \
            >"$LOG_DIR/failure-state.log" 2>&1 <<EOF || true
player.status
combat.status
interaction.status
cond ${player_id:-0} GetDead
.quit
EOF
    fi
    echo "smoke[p2-melee-core]: FAIL -- $*"
    echo "smoke[p2-melee-core]: artifacts retained at $LOG_DIR"
    tail -60 "$current_stderr" 2>/dev/null || true
    exit 1
}

smoke_require_data

if [[ ! -x "$ENGINE_BIN" || ! -x "$DEBUG_BIN" ]]; then
    echo "smoke[p2-melee-core]: building release binaries"
    (cd "$ROOT_DIR" && cargo build --release --quiet -p byroredux -p byro-dbg)
fi

engine_stdout="$LOG_DIR/engine.stdout"
engine_stderr="$LOG_DIR/engine.stderr"
command_log="$LOG_DIR/command.log"
status_log="$LOG_DIR/combat.status"
inventory_log="$LOG_DIR/inventory.entities"
mesh_log="$LOG_DIR/target.mesh"
fixture_log="$LOG_DIR/fixture.preflight"
inventory_status_log="$LOG_DIR/inventory.status"
settings_status_log="$LOG_DIR/settings.status"
player_status_log="$LOG_DIR/player.status"
# Ring slot the gate-5 block below writes. The ring is 10 deep and redirected
# into `$LOG_DIR` above, so this cannot collide with an operator's saves;
# fixtures may still override it.
P2_SAVE_SLOT="${P2_SAVE_SLOT:-9}"
save_log="$LOG_DIR/save.slot"
save_info_log="$LOG_DIR/save.info"
reloaded_stderr="$LOG_DIR/engine.reloaded.stderr"
inventory_reloaded_log="$LOG_DIR/inventory.status.reloaded"

debug_commands() {
    local commands="$1"
    local output="$2"
    env BYRO_DEBUG_PORT="$PORT" "$DEBUG_BIN" >"$output" 2>&1 <<EOF
$commands
.quit
EOF
}

wait_for_pattern() {
    local commands="$1"
    local pattern="$2"
    local output="$3"
    local description="$4"
    local deadline=$(( $(date +%s) + TIMEOUT ))
    while true; do
        if debug_commands "$commands" "$output" && grep -Fq "$pattern" "$output"; then
            echo "smoke[p2-melee-core]: PASS -- $description"
            return 0
        fi
        if (( $(date +%s) > deadline )); then
            cat "$output" 2>/dev/null || true
            fail "timeout waiting for $description ('$pattern')"
        fi
        kill -0 "$engine_pid" 2>/dev/null || fail "engine exited while waiting for $description"
        sleep 0.05
    done
}

echo "================================================================"
echo "  smoke[p2-melee-core]: $FIXTURE_LABEL -- $P2_HEADLINE"
echo "================================================================"

cd "$ROOT_DIR"
cargo run --quiet -p byroredux-plugin --example probe_combat_fixture -- \
    "$SMOKE_DATA/$FIXTURE_ESM" "$P2_CELL" >"$fixture_log" \
    || fail "fixture preflight could not parse $FIXTURE_ESM"
grep -Fq "$P2_PROBE_CELL_LINE" "$fixture_log" \
    || fail "fixture CELL drifted from '$P2_PROBE_CELL_LINE'"
grep -Fq "$P2_PROBE_NPC_LINE" "$fixture_log" \
    || fail "fixture reference/base pair drifted from '$P2_PROBE_NPC_LINE'"
for weapon in "${P2_PROBE_WEAPON_LINES[@]}"; do
    grep -Fq "$weapon" "$fixture_log" \
        || fail "weapon leaf $weapon is absent from the fixture family"
done
echo "smoke[p2-melee-core]: PASS -- frozen CELL/reference/base/weapon family preflight"

# #3009 — the engine runs from the repository root, whose default save root is
# `<cwd>/saves`. Point the ring at the harness log dir so the gate-5 block
# below can save without touching the operator's real quicksaves.
save_dir="$LOG_DIR/saves"
mkdir -p "$save_dir"

# Launch the engine into its held interactive state and block until byro-dbg
# can attach. Extracted (#3009) so the gate-5 block can relaunch the SAME
# invocation with `--load`; the only difference between the two launches must
# be the extra arguments, or the continuity comparison is not comparing the
# same session.
launch_held_engine() {
    local stderr_log="$1"
    shift
    current_stderr="$stderr_log"
    smoke_require_free_port "$PORT"
    env BYRO_DEBUG_PORT="$PORT" BYRO_DEBUG_SERVER=1 RUST_LOG="${BYROREDUX_SMOKE_LOG:-error},byroredux::save_io=info" \
        BYROREDUX_SAVE_DIR="$save_dir" \
        "$ENGINE_BIN" \
        "${SMOKE_ENGINE_ARGS[@]}" \
        --cell "$P2_CELL" \
        --player \
        --radius 1 \
        --bench-frames "$BENCH_FRAMES" \
        --bench-hold \
        "$@" \
        >"$engine_stdout" 2>"$stderr_log" &
    engine_pid=$!

    local deadline=$(( $(date +%s) + TIMEOUT ))
    while ! grep -Fq "bench-hold:" "$stderr_log" 2>/dev/null; do
        if (( $(date +%s) > deadline )); then
            fail "timeout waiting for held engine"
        fi
        kill -0 "$engine_pid" 2>/dev/null || fail "engine exited before bench-hold"
        sleep 0.25
    done
}

launch_held_engine "$engine_stderr"
echo "smoke[p2-melee-core]: PASS -- engine reached held interactive state"
debug_commands "phys.stats" "$LOG_DIR/physics.initial" || fail "initial physics diagnostics unavailable"

debug_commands "entities Inventory" "$inventory_log" \
    || fail "could not list NPC inventory roots"
mapfile -t candidates < <(
    sed -nE "s/^ *Entity ([0-9]+) \"$P2_TARGET_NAME\".*/\1/p" "$inventory_log"
)
target=""
for candidate in "${candidates[@]}"; do
    debug_commands "mesh.info $candidate" "$mesh_log" || continue
    if grep -Fq "$P2_TARGET_REFR_LINE" "$mesh_log"; then
        target="$candidate"
        break
    fi
done
[[ -n "$target" ]] || fail "frozen reference '$P2_TARGET_REFR_LINE' was not found"
echo "smoke[p2-melee-core]: PASS -- frozen reference resolved to entity $target"

wait_for_pattern "player.status" "mode=Character" "$command_log" "Character mode is active"
# A boot-time force-greet (FNV: Sunny Smiles) holds the dialogue page, which
# releases injected input every frame (#6052); a tutorial box pauses the world.
debug_command() { debug_commands "$@"; }
smoke_end_boot_conversation "$command_log"
smoke_answer_message_boxes "$command_log"
wait_for_pattern "combat.status player" "attacks=0 hits=0 kills=0" "$status_log" "combat state starts clean"

# #7801 — NPCs strike too (the FO4 ghoul pack fights back), and the session-wide
# `combat.status` counters and last result cover every combatant. Every read
# of the player's swings below uses `combat.status player`, which carries only
# the player's own hits, kills and last result. The pack must also not kill the
# player mid-sequence, so a fixture that declares P2_PLAYER_HEALTH_AV raises
# the player's Health first.
if [[ -n "${P2_PLAYER_HEALTH_AV:-}" ]]; then
    debug_commands "player.status" "$player_status_log" || fail "could not read the player entity"
    player_entity="$(sed -nE 's/.*mode=Character player=([0-9]+).*/\1/p' "$player_status_log" | tail -1)"
    [[ "$player_entity" =~ ^[0-9]+$ ]] || fail "player.status did not name the player entity"
    debug_commands "setav $player_entity 0x$P2_PLAYER_HEALTH_AV ${P2_PLAYER_HEALTH:-100000}" "$command_log" \
        || fail "could not raise the player's Health"
    echo "smoke[p2-melee-core]: PASS -- player Health raised so NPC strikes cannot end the run"
fi

# #2976 — a swing thrown while holding Block must land (counted, traced) but
# deal zero damage; the pre-fix HitEvent producer hardcoded blocked=false,
# making combat_damage_system's zero-damage arm unreachable from any live
# path. This runs before the real kill sequence below specifically because it
# must NOT change the frozen target's Health — the loop after it still starts
# its expected_hits math from a clean P2_TARGET_HEALTH.
#
# The approach runs in its OWN connection (#5160): it teleports the capsule
# between frames, and the swing is a camera ray — a swing queued in the same
# drain fires from the still-unfollowed pre-teleport camera pose and cannot
# land. A real player turns and steps for many frames before swinging; one
# debug round-trip is the automation equivalent. The hold and the swing stay
# batched in one connection so the hold can't lapse between commands while a
# new debug process spins up. The hold is 120 frames (~1 s at the engine's
# uncapped refresh) so the status poll's own debug round-trip still catches
# the blocking=true window before it lapses.
debug_commands "combat.approach $target" "$command_log" \
    || fail "could not place the character at the melee approach pose"
debug_commands "input.hold block 120
input.press attack" "$command_log" || fail "could not queue the blocked swing"
grep -Fq "input.hold: queued Block through the X binding for 120 frames" "$command_log" \
    || fail "Block hold did not enter through the normal Block binding"
grep -Fq "input.press: queued action=Attack binding=R" "$command_log" \
    || fail "blocked swing did not enter through the normal Attack binding"
wait_for_pattern "combat.status player" "blocking=true attacks=1 hits=1 kills=0" "$status_log" \
    "swing thrown while blocking still lands as a hit"
# #3039 — pin *which* actor the swing landed on. `combat.approach` only
# places the capsule; the swing itself is a camera ray, so in a densely
# populated cell it can land on a bystander standing between the player and
# the approached reference. Without this the Health assertions below fail
# with a misleading "Health changed" message when the real fault is that a
# different actor was hit.
grep -Fq "last_target=$target " "$status_log" \
    || fail "the swing did not land on the fixture's target (entity $target); $(grep -oE 'last_target=[0-9]+' "$status_log" | tail -1)"
grep -Fq "damage=0.0" "$status_log" \
    || fail "a blocked hit must deal zero damage"
grep -Fq "health_before=$P2_TARGET_HEALTH health_after=$P2_TARGET_HEALTH" "$status_log" \
    || fail "a blocked hit must not change the target's Health"
wait_for_pattern "combat.status player" "cooldown_ready=true" "$status_log" "blocked swing cooldown elapsed"
# There is no console command to release a hold early — wait for the 120-frame
# budget to lapse on its own so the real damage sequence below swings
# unblocked. Without this, a still-active hold silently blocks swing 1 too
# (exactly the failure mode this section exists to catch, just relocated).
wait_for_pattern "combat.status player" "blocking=false" "$status_log" \
    "Block hold expired before the real damage sequence"
echo "smoke[p2-melee-core]: PASS -- swing thrown while holding Block landed for zero damage"

debug_commands "inventory.status" "$inventory_status_log" \
    || fail "could not inspect the player's combat loadout"
grep -Fq "Inventory status:" "$inventory_status_log" \
    || fail "inventory.status did not expose the player inventory"
grep -Eq 'player=[0-9]+ stack_rows=[0-9]+ item_count=[0-9]+ occupied_slots=[0-9]+' \
    "$inventory_status_log" \
    || fail "inventory.status did not expose numeric stack/item/equipment state"
loadout_damage="$(sed -nE \
    's/.*equipped_weapon=.* damage=([0-9]+([.][0-9]+)?) source=.*/\1/p' \
    "$inventory_status_log" | tail -1)"
[[ "$loadout_damage" =~ ^[0-9]+([.][0-9]+)?$ ]] \
    || fail "inventory.status did not expose a numeric resolved attack damage"
awk -v damage="$loadout_damage" 'BEGIN { exit !(damage > 0.0) }' \
    || fail "resolved attack damage must be positive (got $loadout_damage)"
echo "smoke[p2-melee-core]: PASS -- combat damage tracks inventory.status ($loadout_damage)"

debug_commands "settings.status" "$settings_status_log" \
    || fail "could not inspect persistent settings state"
grep -Eq 'entries=[1-9][0-9]* persistence_path=.+$' "$settings_status_log" \
    || fail "settings.status did not expose a populated registry and persistence path"
grep -Fq 'controls.bind.attack=key_r restart_required=false' "$settings_status_log" \
    || fail "settings.status did not expose the live Attack binding"
echo "smoke[p2-melee-core]: PASS -- persistent settings registry is observable"

previous_health="$P2_TARGET_HEALTH"
# The #2976 blocked swing above already landed one hit (zero damage) before
# this loop starts, so CombatState's cumulative attacks/hits counters are
# offset by one from here on. Health is unaffected, so previous_health still
# correctly starts clean at P2_TARGET_HEALTH.
blocked_swing_count=1
# M47.2 — the target's Damage Threshold (New Vegas) resolves where the hit
# lands: every swing must *arrive* with the inventory.status damage
# (`incoming=`) and apply one consistent amount (`damage=`) that Health then
# loses. The swing count follows from the applied damage, so it is counted
# to the kill (bounded by the undefended count) rather than precomputed.
max_hits="$(awk -v health="$P2_TARGET_HEALTH" -v damage="$loadout_damage" \
    'BEGIN { print int((health + damage - 0.0001) / (damage * 0.2)) }')"
applied_damage=""
expected_hits=0
for hit in $(seq 1 "$max_hits"); do
    debug_commands "combat.approach $target
input.press attack" "$command_log" || fail "could not queue swing $hit"
    grep -Fq "physics_synced=true" "$command_log" \
        || fail "swing $hit did not position the real character body"
    grep -Fq "input.press: queued action=Attack binding=R" "$command_log" \
        || fail "swing $hit did not enter through the normal Attack binding"
    wait_for_pattern \
        "player.status" \
        "grounded=true" \
        "$player_status_log" \
        "swing $hit retained authored floor support"
    wait_for_pattern \
        "combat.status player" \
        "hits=$((hit + blocked_swing_count))" \
        "$status_log" \
        "swing $hit emitted one HitEvent and applied damage"
    grep -Fq "incoming=$loadout_damage" "$status_log" \
        || fail "swing $hit did not arrive with inventory.status damage $loadout_damage"
    swing_damage="$(sed -nE 's/.* damage=([0-9]+([.][0-9]+)?) health_before=.*/\1/p' \
        "$status_log" | tail -1)"
    [[ "$swing_damage" =~ ^[0-9]+([.][0-9]+)?$ ]] \
        || fail "swing $hit did not report its applied damage"
    awk -v applied="$swing_damage" -v incoming="$loadout_damage" \
        'BEGIN { exit !(applied > 0.0 && applied <= incoming) }' \
        || fail "swing $hit applied $swing_damage of $loadout_damage incoming"
    if [[ -z "$applied_damage" ]]; then
        applied_damage="$swing_damage"
    elif [[ "$swing_damage" != "$applied_damage" ]]; then
        fail "swing $hit applied $swing_damage, not the $applied_damage of the swings before"
    fi
    expected_after="$(awk -v before="$previous_health" -v damage="$swing_damage" \
        'BEGIN { printf "%.1f", before - damage }')"
    grep -Fq "health_before=$previous_health" "$status_log" \
        || fail "swing $hit began from the wrong Health value"
    grep -Fq "health_after=$expected_after" "$status_log" \
        || fail "swing $hit produced the wrong Health result"
    previous_health="$expected_after"
    expected_hits="$hit"
    if grep -Fq "killed=true" "$status_log"; then
        break
    fi
    wait_for_pattern "combat.status player" "cooldown_ready=true" "$status_log" "swing $hit cooldown elapsed"
done
echo "smoke[p2-melee-core]: PASS -- $expected_hits swings of $applied_damage applied ($loadout_damage incoming)"

total_hits=$((expected_hits + blocked_swing_count))
grep -Fq "attacks=$total_hits hits=$total_hits kills=1" "$status_log" \
    || fail "final counters are not exactly $total_hits attacks / $total_hits hits / 1 kill"
grep -Fq "killed=true" "$status_log" || fail "zero Health did not mark the kill"
if [[ "$SMOKE_GAME" == "skyrim_se" ]]; then
    oneshots_requested="$(sed -nE 's/.*oneshots_requested=([0-9]+).*/\1/p' "$status_log" | tail -1)"
    [[ "$oneshots_requested" =~ ^[0-9]+$ ]] \
        || fail "combat.status did not expose oneshots_requested"
    (( oneshots_requested > 0 )) \
        || fail "Skyrim combat completed without requesting any audio one-shots"
    # #5148 — the total above counts every producer (footsteps included:
    # `combat.approach` repositions the capsule far past one stride before
    # each swing), so it passes with a silent combat-sound path. The
    # per-kind counters count only combat feedback one-shots that were
    # actually requested: the killing run must have produced the Draugr
    # impact and the death voice (the kill).
    combat_sound() {
        sed -nE "s/.*combat_sound_$1=([0-9]+).*/\1/p" "$status_log" | tail -1
    }
    impact_sounds="$(combat_sound impact)"
    death_voice_sounds="$(combat_sound death_voice)"
    [[ "$impact_sounds" =~ ^[0-9]+$ && "$death_voice_sounds" =~ ^[0-9]+$ ]] \
        || fail "combat.status did not expose the per-kind combat_sound_* counters"
    (( impact_sounds >= 1 )) \
        || fail "$total_hits landed hits requested no impact one-shot"
    (( death_voice_sounds >= 1 )) \
        || fail "the kill requested no death-voice one-shot"
    echo "smoke[p2-melee-core]: PASS -- audio dispatch requested $oneshots_requested one-shots in total, $impact_sounds combat impact + $death_voice_sounds death-voice (headless-safe)"
fi
if [[ -n "${P2_RAGDOLL_BODIES:-}" ]]; then
    grep -Fq "ragdoll activated ($P2_RAGDOLL_BODIES bodies)" "$status_log" \
        || fail "death did not activate the frozen target's $P2_RAGDOLL_BODIES-body ragdoll"
else
    # The fixture has no measured body count yet. Still gate that a ragdoll
    # activated at all — a missing count must not silently drop the check.
    grep -Fq "ragdoll activated (" "$status_log" \
        || fail "death did not activate the frozen target's ragdoll"
    echo "smoke[p2-melee-core]: NOTE -- $SMOKE_GAME.env pins no ragdoll body count yet"
fi

echo "smoke[p2-melee-core]: PASS -- $P2_TARGET_HEALTH Health -> $expected_hits bound attacks at $loadout_damage damage -> Dead -> ragdoll"

# Distinguish an already-invalid live corpse from a restore-only regression.
# The full post-restart sampling below remains mandatory as well.
debug_commands "ragdoll.status $target" "$LOG_DIR/corpse.before-save" \
    || fail "could not inspect corpse physics before saving"
grep -Fq 'complete=true finite=true' "$LOG_DIR/corpse.before-save" \
    || fail "live ragdoll has missing bodies or non-finite physics before saving"
debug_commands "phys.stats
phys.census" "$LOG_DIR/physics.before-save" || fail "pre-save physics diagnostics unavailable"

# ── Gate 5 (#3009) — inventory/equipment survives save -> exit -> reload ────
#
# `playable-vertical-slice.md` gate 5 requires inventory/equipment state to
# survive save -> PROCESS EXIT -> reload, so this does exactly that: save a
# slot in the live session, terminate the engine, relaunch the identical
# invocation with `--load`, and require the loadout to come back.
#
# The comparison is on the id-FREE half of `inventory.status` only. The reload
# re-runs the cell load in a fresh process, and `EntityId`s are monotonic and
# never recycled (#372), so `player=<id>` legitimately differs across the round
# trip; pinning it would fail on a working engine.
loadout_before="$(sed -nE 's/.*(stack_rows=[0-9]+ item_count=[0-9]+ occupied_slots=[0-9]+).*/\1/p' \
    "$inventory_status_log" | tail -1)"
weapon_before="$(grep -F '  equipped_weapon=' "$inventory_status_log" | tail -1)"
[[ -n "$loadout_before" && -n "$weapon_before" ]] \
    || fail "could not capture the pre-save loadout from inventory.status"

debug_commands "save $P2_SAVE_SLOT" "$save_log" \
    || fail "could not queue a save to slot $P2_SAVE_SLOT"
grep -Fq "saved slot $P2_SAVE_SLOT" "$save_log" \
    || fail "save $P2_SAVE_SLOT did not write a slot (validation gate rejected the world?)"
debug_commands "save.info $P2_SAVE_SLOT" "$save_info_log" \
    || fail "could not verify slot $P2_SAVE_SLOT"
grep -Fq "slot $P2_SAVE_SLOT: VALID" "$save_info_log" \
    || fail "slot $P2_SAVE_SLOT did not decode as a valid container"
# #3552 (RT-6) — no `^` anchor: `byro-dbg` prints `DebugResponse::Value`
# via `serde_json::to_string_pretty` (`tools/byro-dbg/src/display.rs`),
# which renders the whole multi-line save.info dump as ONE JSON-escaped
# line (`\n` stays a literal two-char escape). An anchored match can never
# find "  Inventory: N rows" mid-line, so this gate was permanently red on
# a healthy build. Every other assertion in this script already avoids the
# anchor by using `grep -F`.
grep -Eq '  Inventory: [0-9]+ rows' "$save_info_log" \
    || fail "slot $P2_SAVE_SLOT carries no Inventory column — gate 5 is unassertable"
echo "smoke[p2-melee-core]: PASS -- slot $P2_SAVE_SLOT written and verified with an Inventory column"

# Process exit. `wait` before relaunching so the debug port is free and the
# next `engine_pid` assignment cannot orphan this one past the cleanup trap.
kill -TERM "$engine_pid" 2>/dev/null || true
wait "$engine_pid" 2>/dev/null || true
engine_pid=""

launch_held_engine "$reloaded_stderr" --load "$P2_SAVE_SLOT"
# A default starting inventory can match the snapshot without any restore.
# Require the drain to finish before resolving fresh entity ids or comparing
# state; the saved death marker below must also survive, not just defaults.
deadline=$(( $(date +%s) + TIMEOUT ))
until grep -Fq 'save load: restored player pose' "$reloaded_stderr"; do
    kill -0 "$engine_pid" 2>/dev/null || fail "engine exited during save restore"
    (( $(date +%s) < deadline )) || fail "save restore did not complete"
    sleep 0.25
done
grep -Fq "startup --load" "$reloaded_stderr" \
    || echo "smoke[p2-melee-core]: NOTE -- startup --load produced no log line at RUST_LOG=${BYROREDUX_SMOKE_LOG:-error}"
echo "smoke[p2-melee-core]: PASS -- engine relaunched from slot $P2_SAVE_SLOT"
debug_commands "phys.stats
phys.census" "$LOG_DIR/physics.restored" || fail "restored physics diagnostics unavailable"

# The startup load is queued and applied between frames, so poll rather than
# sampling once.
wait_for_pattern "inventory.status" "$loadout_before" "$inventory_reloaded_log" \
    "inventory stacks/equipment survived save -> exit -> reload"
grep -Fq "$weapon_before" "$inventory_reloaded_log" \
    || fail "the equipped weapon did not survive save -> exit -> reload (was '$weapon_before')"
echo "smoke[p2-melee-core]: PASS -- gate 5: $loadout_before + equipped weapon restored in a fresh process"

debug_commands "entities Inventory" "$inventory_log" || fail "could not resolve restored actors"
mapfile -t candidates < <(
    sed -nE "s/^ *Entity ([0-9]+) \"$P2_TARGET_NAME\".*/\1/p" "$inventory_log"
)
restored_target=""
for candidate in "${candidates[@]}"; do
    debug_commands "mesh.info $candidate" "$mesh_log" || continue
    if grep -Fq "$P2_TARGET_REFR_LINE" "$mesh_log"; then
        restored_target="$candidate"
        break
    fi
done
[[ -n "$restored_target" ]] || fail "killed reference absent after restore"
wait_for_pattern "cond $restored_target GetDead" "on entity $restored_target = 1" \
    "$LOG_DIR/death.restored" "the same killed FormID remains dead after process restart"

# A death marker alone previously passed while the restored bones flew to
# millions of units. Sample every physical body, not an un-driven root bone,
# over ten seconds. Fail on any bad sample; never retry until it looks healthy.
for sample in $(seq 1 20); do
    corpse_log="$LOG_DIR/corpse.restored.$sample"
    debug_commands "ragdoll.status $restored_target" "$corpse_log" \
        || fail "could not inspect restored corpse physics"
    grep -Fq 'complete=true finite=true' "$corpse_log" \
        || fail "restored ragdoll has missing bodies or non-finite physics"
    if [[ -n "${P2_RAGDOLL_BODIES:-}" ]]; then
        grep -Fq "bodies=$P2_RAGDOLL_BODIES live=$P2_RAGDOLL_BODIES " "$corpse_log" \
            || fail "restored ragdoll body count changed"
    fi
    # #4772 — the restore's first solve must not explode: with the fixture's
    # authored joint count declared, the articulation stays whole and the
    # invalid-solve recovery never fires (it used to mask a ~1e12 BU jump).
    if [[ -n "${P2_RAGDOLL_JOINTS:-}" ]]; then
        grep -Fq " joints=$P2_RAGDOLL_JOINTS live_joints=$P2_RAGDOLL_JOINTS " "$corpse_log" \
            || fail "restored ragdoll lost joints (want $P2_RAGDOLL_JOINTS live)"
    fi
    distance="$(sed -nE 's/.*max_distance=([0-9]+[.][0-9]+).*/\1/p' "$corpse_log")"
    [[ -n "$distance" ]] || fail "corpse distance metric absent"
    awk -v distance="$distance" -v bound="$P2_RAGDOLL_MAX_DISTANCE" \
        'BEGIN { exit !(distance >= 0 && distance <= bound) }' \
        || fail "restored corpse exceeded fixture distance bound ($distance > $P2_RAGDOLL_MAX_DISTANCE)"
    sleep 0.5
done
echo "smoke[p2-melee-core]: PASS -- restored corpse bodies stayed finite and within $P2_RAGDOLL_MAX_DISTANCE units over 20 samples"
if [[ -n "${P2_RAGDOLL_JOINTS:-}" ]]; then
    # #4772 — the restore's first solve must not explode. The physics
    # recovery counters (`recoveries_total`, `phys.stats`) are world-wide, and
    # a cell can hold a corpse that explodes by itself: Med-Tek's
    # `Loot_CorpseFeralGhoul01` (REFR 00106A72) carries a tilted placement
    # that the XRGD pose does not compose yet (#6677), and it throws itself
    # ~2,700 units in every session, before and after the reload. So read the
    # recovery evidence for THIS corpse: every invalid-solve, solver-explosion
    # and detach line the physics layer logs names its body as
    # `[actor <entity> bone <name>]`. A detached articulation also shows as
    # live_joints < joints in the samples above.
    if grep -F "byroredux_physics" "$reloaded_stderr" | grep -Fq "[actor $restored_target bone"; then
        fail "the restore's first solve exploded the killed corpse's articulation (#4772): $(grep -F 'byroredux_physics' "$reloaded_stderr" | grep -F "[actor $restored_target bone" | head -1 | cut -c1-300)"
    fi
    echo "smoke[p2-melee-core]: PASS -- restore solved clean: no recovery names the corpse, $P2_RAGDOLL_JOINTS/$P2_RAGDOLL_JOINTS joints live"
fi

echo "smoke[p2-melee-core]: PASS"
