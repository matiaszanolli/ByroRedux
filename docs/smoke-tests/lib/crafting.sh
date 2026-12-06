#!/usr/bin/env bash
# Shared harness for the per-title crafting gates (crafting-support PRD §7.2, CRFT-UI-007, #7655).
#
# Each gate boots a pinned cell with `--bench-hold`, walks the player to a pinned bench reference
# through `craft benches` + `cam.pos`, and drives `craft list` / `craft make` over byro-dbg, as the
# M43 gate (`m43-crafting.sh`) does. The pins are derived from the masters, not guessed:
# `python3 scripts/crafting-census.py <title>-pins` and docs/engine/crafting-corpus.md §5.
#
# A gate whose phase has not landed exits 77 (SKIP) after its data check and before building, naming
# the phase issue; the phase arms it by setting CRAFT_PHASE_LANDED=1 in the gate. Once armed, a bench
# that is missing from `craft benches` is a FAIL, not a SKIP. BYRO_SMOKE_CRAFT_FORCE=1 runs an unarmed
# gate anyway, for the phase's own development.
#
# Usage from a gate:
#   source "$(dirname "${BASH_SOURCE[0]}")/lib/crafting.sh"
#   crafting_init crafting-fnv 19902
#   crafting_require_data "$DATA" FalloutNV.esm …      # SKIP 77 on missing data
#   crafting_require_phase "Phase 1 (#7656)"            # SKIP 77 until CRAFT_PHASE_LANDED=1
#   crafting_boot --game fnv …                           # build, free-port check, launch, wait for hold
#   crafting_goto_bench 00171B9B                         # walk to the pinned bench reference
#   crafting_cmd "craft ${CRAFT_AT:+at $CRAFT_AT }list" "$LOG_DIR/list.log"   # `craft at <ref>` names the pinned bench

# SMOKE_HEADLESS and smoke_stop_engine / smoke_require_free_port (#7631).
# shellcheck source=fixture.sh
source "$(dirname "${BASH_SOURCE[0]}")/fixture.sh"

crafting_init() {
    GATE="$1"
    PORT="${BYRO_DEBUG_PORT:-$2}"
    TIMEOUT="${BYROREDUX_SMOKE_TIMEOUT:-300}"
    LOG_DIR=""
    engine_pid=""
    trap crafting_stop EXIT
    trap 'exit 130' INT
    trap 'exit 143' TERM
}

crafting_stop() {
    smoke_stop_engine "$engine_pid"
    engine_pid=""
}

crafting_fail() {
    echo "smoke[$GATE]: FAIL -- $*" >&2
    [[ -z "$LOG_DIR" ]] || echo "artifacts: $LOG_DIR" >&2
    exit 1
}

crafting_skip() {
    echo "smoke[$GATE]: SKIP -- $*"
    exit 77
}

# SKIP != PASS (#5427): a runner without the game's data measures nothing.
crafting_require_data() {
    local dir="$1" file
    shift
    for file in "$@"; do
        [[ -f "$dir/$file" ]] || crafting_skip "missing $dir/$file"
    done
}

crafting_require_phase() {
    if [[ "${CRAFT_PHASE_LANDED:-0}" != 1 && "${BYRO_SMOKE_CRAFT_FORCE:-0}" != 1 ]]; then
        crafting_skip "$1 has not landed; the gate is armed when it sets CRAFT_PHASE_LANDED=1"
    fi
}

crafting_wait_log() {
    local file="$1" pattern="$2" deadline=$((SECONDS + TIMEOUT))
    until grep -Eq "$pattern" "$file"; do
        kill -0 "$engine_pid" 2>/dev/null || crafting_fail "engine exited waiting for $pattern"
        ((SECONDS < deadline)) || crafting_fail "timeout waiting for $pattern"
        sleep 0.5
    done
}

# The engine arguments; the gate adds `--player --bench-frames 30 --bench-hold`.
crafting_boot() {
    smoke_require_free_port "$PORT"
    LOG_DIR="$(mktemp -d "/tmp/byro-$GATE.XXXXXX")"
    cargo build --release --offline --quiet -p byroredux -p byro-dbg || crafting_fail "release build failed"
    env BYRO_DEBUG_PORT="$PORT" BYRO_DEBUG_SERVER=1 \
        BYROREDUX_SETTINGS_PATH="$LOG_DIR/settings.toml" \
        BYROREDUX_SAVE_DIR="$LOG_DIR/saves" \
        RUST_LOG="${CRAFT_RUST_LOG:-warn}" \
        "${SMOKE_HEADLESS[@]}" target/release/byroredux "$@" \
        --player --bench-frames 30 --bench-hold \
        >"$LOG_DIR/session.stdout" 2>"$LOG_DIR/session.stderr" &
    engine_pid=$!
    crafting_wait_log "$LOG_DIR/session.stderr" 'bench-hold: engine held open'
    sleep "${CRAFT_SETTLE_SECONDS:-10}"
}

crafting_cmd() {
    timeout 60 env BYRO_DEBUG_PORT="$PORT" target/release/byro-dbg >"$2" 2>&1 <<EOF2
$1
.quit
EOF2
    sed -i 's/\\n/\n/g' "$2"
}

# Fails with the first lines of the log when it lacks the fixed string.
crafting_expect() {
    grep -Fq -- "$2" "$1" || crafting_fail "$3: $(sed -n '1,12p' "$1")"
}

# Walk the player onto a pinned bench reference (8 hex digits) read from `craft benches`.
crafting_goto_bench() {
    local log="$LOG_DIR/benches-$1.log" line
    crafting_cmd "craft benches" "$log" || crafting_fail "craft unavailable"
    line="$(grep -E "^bench [0-9]+ ref $1 base " "$log" | head -1 || true)"
    [[ -n "$line" ]] || crafting_fail "bench reference $1 is not a loaded crafting bench: $(sed -n '1,8p' "$log")"
    [[ "$line" != *disabled* ]] || crafting_fail "bench reference $1 is loaded disabled: $line"
    crafting_cmd "cam.pos $(sed -E 's/.* at \(([-0-9.]+), ([-0-9.]+), ([-0-9.]+)\).*/\1 \2 \3/' <<<"$line")" \
        "$LOG_DIR/move-$1.log" || crafting_fail "cam.pos unavailable"
    sleep 3
    # Every later `craft` names this reference (`craft at <ref> …`): a bench 240 units away may be nearer.
    CRAFT_AT="$1"
}

crafting_player() {
    crafting_cmd "inventory.status" "$LOG_DIR/player.log" || crafting_fail "inventory.status unavailable"
    PLAYER="$(grep -oE 'player=[0-9]+' "$LOG_DIR/player.log" | head -1 | cut -d= -f2)"
    [[ -n "$PLAYER" ]] || crafting_fail "inventory.status named no player"
}

# The player's count of one form (`cond <player> GetItemCount`).
crafting_count() {
    local log="$LOG_DIR/count-$1.log"
    crafting_cmd "cond $PLAYER GetItemCount 0x$1" "$log" || crafting_fail "cond unavailable"
    grep -oE '= -?[0-9]+' "$log" | head -1 | tr -dc '0-9-'
}

# The id `craft make` takes for the listed recipe whose line contains $2 (the first field).
crafting_recipe_id() {
    local line
    line="$(grep -F -- "$2" "$1" | grep -E '^[0-9A-F]{8} ' | head -1 || true)"
    [[ -n "$line" ]] || crafting_fail "no recipe matching '$2' is listed: $(sed -n '1,12p' "$1")"
    cut -d' ' -f1 <<<"$line"
}

# Craft and check the exact ledger: each "form:delta" is the change in the player's count.
crafting_make_expect() {
    local recipe="$1" label="$2" pair form delta
    shift 2
    declare -A before=()
    for pair in "$@"; do
        before["${pair%%:*}"]="$(crafting_count "${pair%%:*}")"
    done
    crafting_cmd "craft ${CRAFT_AT:+at $CRAFT_AT }make $recipe" "$LOG_DIR/make-$recipe.log" || crafting_fail "craft unavailable"
    crafting_expect "$LOG_DIR/make-$recipe.log" "${CRAFT_DONE:-Crafted}" "$label was refused"
    for pair in "$@"; do
        form="${pair%%:*}"
        delta="${pair#*:}"
        [[ "$(crafting_count "$form")" -eq $((before[$form] + delta)) ]] \
            || crafting_fail "$label: $form should change by $delta from ${before[$form]}"
    done
}

# A refusal spends nothing: every listed form keeps its count.
crafting_refuse_expect() {
    local recipe="$1" label="$2" form
    shift 2
    declare -A before=()
    for form in "$@"; do
        before["$form"]="$(crafting_count "$form")"
    done
    crafting_cmd "craft ${CRAFT_AT:+at $CRAFT_AT }make $recipe" "$LOG_DIR/refuse-$recipe.log" || crafting_fail "craft unavailable"
    if grep -Fq "Crafted" "$LOG_DIR/refuse-$recipe.log"; then
        crafting_fail "$label should be refused: $(sed -n '1,4p' "$LOG_DIR/refuse-$recipe.log")"
    fi
    for form in "$@"; do
        [[ "$(crafting_count "$form")" -eq "${before[$form]}" ]] \
            || crafting_fail "$label spent $form on a refusal"
    done
}

crafting_pass() {
    if grep -Fq 'panicked' "$LOG_DIR/session.stderr"; then
        crafting_fail "the engine panicked: $(grep -F 'panicked' "$LOG_DIR/session.stderr" | head -1)"
    fi
    crafting_stop
    echo "smoke[$GATE]: PASS -- $*"
    echo "artifacts: $LOG_DIR"
}
