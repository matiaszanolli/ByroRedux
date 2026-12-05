#!/usr/bin/env bash
# WATAL real-data gate — dynamic bodies in shipped water.
#
# The physics half of WATAL is covered by real-solver unit tests on synthetic
# worlds (`crates/physics/src/water.rs`: rise, settle, sleep, wake on waves,
# downstream drift). This is the missing gate on SHIPPED content: a dynamic
# body that the game's own cell data puts in or over water must reach the
# canonical `WaterContact` sink, float to the buoyancy equilibrium, stay
# there, and — "water must never pin the exterior physics world awake"
# (docs/engine/watal.md §7) — the only bodies awake are the floats themselves.
# On calm water the floats settle and sleep; on wind-driven water the surface
# carries a swell (WaterSwell), the floats ride it and stay awake, so the
# invariant is that the awake dynamic count never exceeds the wet floats, not
# that it reaches zero.
#
# No spawning and no teleport: the bodies are authored references (FNV's Lake
# Mead cells drop two clutter bodies into the lake as they load; they fall,
# rise, float at a submerged fraction of ~0.6, sleep, and wake for waves).
# The gate watches `water.contacts` and `phys.stats` over real time.
#
# Game-parameterised like the other slice gates: every coordinate comes from
# `fixtures/<game>.env` (the `W2_*` block). A fixture without one SKIPs (77).
#
#   docs/smoke-tests/w2-dynamic-water.sh fnv
#   docs/smoke-tests/w2-dynamic-water.sh --self-test   # hold decision only, no engine or game data

set -euo pipefail

# ── the float and hold decisions, over one sample ────────────────────────
# SAMPLE_BODIES holds one `entity depth fraction` row per wet body.
numeric() { [[ "$1" =~ ^-?[0-9]+([.][0-9]+)?$ ]]; }

# Every listed body sits in the band. It says nothing about which bodies are
# listed: an empty sample passes.
in_band() {
    local entity depth fraction ok=1
    while read -r entity depth fraction; do
        [[ -n "$entity" ]] || continue
        numeric "$depth" && numeric "$fraction" || return 1
        awk -v f="$fraction" -v d="$depth" -v lo="$W2_FRACTION_MIN" -v hi="$W2_FRACTION_MAX" -v md="$W2_MAX_SURFACE_DEPTH" \
            'BEGIN { exit !(f >= lo && f <= hi && d >= 0 && d <= md) }' || ok=0
    done <<<"$SAMPLE_BODIES"
    (( ok == 1 ))
}

# The observe loop's verdict on one sample, given the entity ids that passed
# the float check: prints why the hold broke, or nothing. A body that leaves
# the water reads `material=none` (and a despawned one has no row), so it
# drops out of the sample: each settled id must still be listed (#7570).
hold_violation() {
    local id missing=""
    if [[ -z "$1" ]]; then
        echo "no settled float was recorded to hold"
        return 0
    fi
    for id in $1; do
        awk -v id="$id" '$1 == id { found = 1 } END { exit !found }' <<<"$SAMPLE_BODIES" \
            || missing+=" $id"
    done
    if [[ -n "$missing" ]]; then
        echo "settled float(s)$missing no longer in the fixture water while observed"
    elif ! in_band; then
        echo "a floating body left the equilibrium band while observed"
    fi
}

if [[ "${1:-}" == "--self-test" ]]; then
    W2_FRACTION_MIN=0.35 W2_FRACTION_MAX=0.85 W2_MAX_SURFACE_DEPTH=40
    fails=0
    check() {
        local want="$1" name="$2" settled="$3" got=held
        SAMPLE_BODIES="$4"
        [[ -z "$(hold_violation "$settled")" ]] || got=broken
        if [[ "$got" != "$want" ]]; then
            echo "  self-test FAIL: $name = $got, want $want"
            fails=1
        else
            echo "  ok: $name = $got"
        fi
    }
    a="11 12.5 0.600" b="12 9.0 0.550"
    check held "both-floats" $'11\n12' "$a"$'\n'"$b"
    check held "late-arrival-in-band" $'11\n12' "$a"$'\n'"$b"$'\n13 10.0 0.600'
    check broken "empty-sample" $'11\n12' ""
    check broken "one-float-gone" $'11\n12' "$a"
    check broken "float-replaced" $'11\n12' "$a"$'\n13 10.0 0.600'
    check broken "id-prefix-is-not-the-id" $'1\n12' "$a"$'\n'"$b"
    check broken "float-too-deep" $'11\n12' "$a"$'\n12 90.0 0.550'
    check broken "fraction-out-of-band" $'11\n12' "$a"$'\n12 9.0 0.950'
    check broken "nothing-settled" "" "$a"
    if (( fails != 0 )); then
        echo "smoke[w2-dynamic-water]: --self-test FAILED"
        exit 1
    fi
    echo "smoke[w2-dynamic-water]: --self-test PASS"
    exit 0
fi

source "$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)/lib/fixture.sh"
smoke_load_fixture w2-dynamic-water "$@"

if [[ -z "${W2_WATER_SOURCE:-}" ]]; then
    echo "smoke[w2-dynamic-water]: SKIP -- missing W2 fixture for $SMOKE_GAME"
    echo "  $SMOKE_GAME.env declares no W2_* route: no authored dynamic body has been"
    echo "  measured in its water."
    exit 77
fi

smoke_require_fixture_fields \
    W2_HEADLINE W2_WORLDSPACE W2_GRID W2_CAMERA_POS W2_CAMERA_FORWARD \
    W2_WATER_SOURCE W2_MIN_BODIES W2_FRACTION_MIN W2_FRACTION_MAX \
    W2_MAX_SURFACE_DEPTH W2_SETTLE_SECONDS W2_OBSERVE_SECONDS

ROOT_DIR="$SMOKE_ROOT_DIR"
ENGINE_BIN="$ROOT_DIR/target/release/byroredux"
DEBUG_BIN="$ROOT_DIR/target/release/byro-dbg"
PORT="${BYRO_DEBUG_PORT:-9876}"
BENCH_FRAMES="${BYROREDUX_SMOKE_FRAMES:-30}"
TIMEOUT="${BYROREDUX_SMOKE_TIMEOUT:-360}"
RADIUS="${W2_RADIUS:-1}"

LOG_DIR="$(mktemp -d /tmp/byro-w2-water.XXXXXX)"
engine_pid=""
keep_artifacts=0
cleanup() {
    if [[ -n "$engine_pid" ]]; then
        kill -TERM "$engine_pid" 2>/dev/null || true
        wait "$engine_pid" 2>/dev/null || true
    fi
    if (( keep_artifacts == 0 )); then
        rm -rf "$LOG_DIR"
    fi
}
trap cleanup EXIT INT TERM

pass() { echo "smoke[w2-dynamic-water]: PASS -- $*"; }

fail() {
    keep_artifacts=1
    echo "smoke[w2-dynamic-water]: FAIL -- $*"
    echo "smoke[w2-dynamic-water]: artifacts retained at $LOG_DIR"
    tail -40 "$LOG_DIR/engine.stderr" 2>/dev/null || true
    exit 1
}

smoke_require_data

echo "smoke[w2-dynamic-water]: checking shader artifacts are up to date"
"$ROOT_DIR/scripts/check-shader-artifacts.sh"
echo "smoke[w2-dynamic-water]: building release binaries"
(cd "$ROOT_DIR" && cargo build --release --quiet -p byroredux -p byro-dbg)

engine_stdout="$LOG_DIR/engine.stdout"
engine_stderr="$LOG_DIR/engine.stderr"
samples_log="$LOG_DIR/samples.log"

debug_command() {
    local command="$1" output="$2"
    env BYRO_DEBUG_PORT="$PORT" "$DEBUG_BIN" >"$output" 2>&1 <<EOF
$command
.quit
EOF
}

# One sample of the physics sink: the wet non-player contacts of the
# fixture's water, one `entity depth fraction` per line, plus the awake
# dynamic body count. Everything is appended to the retained artifact.
sample() {
    local contacts="$LOG_DIR/contacts.tmp" stats="$LOG_DIR/stats.tmp"
    debug_command "water.contacts" "$contacts" || return 1
    debug_command "phys.stats" "$stats" || return 1
    {
        echo "── t=$(( $(date +%s) - started_at ))s ──"
        sed 's/\\n/\n/g' "$contacts"
        sed 's/\\n/\n/g' "$stats"
    } >>"$samples_log"
    SAMPLE_BODIES="$(sed 's/\\n/\n/g' "$contacts" \
        | sed -nE "s/.*entity=([0-9]+) depth=([-0-9.]+) fraction=([-0-9.]+) .*material=${W2_WATER_SOURCE}.*/\1 \2 \3/p")"
    SAMPLE_AWAKE="$(sed 's/\\n/\n/g' "$stats" | sed -nE 's/.*awake dynamic=([0-9]+).*/\1/p' | head -1)"
}

cd "$ROOT_DIR"
echo "================================================================"
echo "  smoke[w2-dynamic-water]: $FIXTURE_LABEL -- $W2_HEADLINE"
echo "================================================================"

smoke_require_free_port "$PORT"
# #7587 — a fresh settings file, never the developer's persisted one.
rm -f "$LOG_DIR/settings.toml"
env BYRO_DEBUG_PORT="$PORT" BYRO_DEBUG_SERVER=1 \
    BYROREDUX_SETTINGS_PATH="$LOG_DIR/settings.toml" \
    RUST_LOG="error" \
    "$ENGINE_BIN" \
    "${SMOKE_ENGINE_ARGS[@]}" \
    --grid "$W2_GRID" \
    --wrld "$W2_WORLDSPACE" \
    --radius "$RADIUS" \
    --fly \
    --camera-pos "$W2_CAMERA_POS" \
    --camera-forward "$W2_CAMERA_FORWARD" \
    --bench-frames "$BENCH_FRAMES" \
    --bench-hold \
    >"$engine_stdout" 2>"$engine_stderr" &
engine_pid=$!

deadline=$(( $(date +%s) + TIMEOUT ))
until grep -Fq "bench-hold:" "$engine_stderr" 2>/dev/null; do
    (( $(date +%s) < deadline )) || fail "timeout waiting for the engine to reach the held state"
    kill -0 "$engine_pid" 2>/dev/null || fail "engine exited before reaching the held state"
    sleep 0.5
done
pass "engine reached the held interactive state"
started_at="$(date +%s)"

# ── contact: the authored bodies reach the canonical sink ────────────────
deadline=$(( $(date +%s) + W2_SETTLE_SECONDS ))
while true; do
    sample || fail "the physics sink could not be read"
    count="$(printf '%s\n' "$SAMPLE_BODIES" | grep -c . || true)"
    (( count >= W2_MIN_BODIES )) && break
    (( $(date +%s) < deadline )) \
        || fail "only $count dynamic bodies reached water $W2_WATER_SOURCE in ${W2_SETTLE_SECONDS}s (need $W2_MIN_BODIES)"
    kill -0 "$engine_pid" 2>/dev/null || fail "engine exited while waiting for the water contacts"
    sleep 1
done
pass "$count authored dynamic bodies are in water $W2_WATER_SOURCE (WaterContact published)"

# ── float: every body reaches the buoyancy equilibrium band ──────────────
deadline=$(( $(date +%s) + W2_SETTLE_SECONDS ))
until sample && (( $(printf '%s\n' "$SAMPLE_BODIES" | grep -c .) >= W2_MIN_BODIES )) && in_band; do
    (( $(date +%s) < deadline )) || {
        printf '%s\n' "$SAMPLE_BODIES"
        fail "the bodies did not settle into submerged fraction [$W2_FRACTION_MIN, $W2_FRACTION_MAX] within depth $W2_MAX_SURFACE_DEPTH in ${W2_SETTLE_SECONDS}s"
    }
    kill -0 "$engine_pid" 2>/dev/null || fail "engine exited while the bodies were settling"
    sleep 1
done
settled_ids="$(awk 'NF { print $1 }' <<<"$SAMPLE_BODIES")"
pass "every body floats at the equilibrium (fraction in [$W2_FRACTION_MIN, $W2_FRACTION_MAX], depth <= $W2_MAX_SURFACE_DEPTH)"

# ── stay: no sinking, no launch, no pinned-awake world ───────────────────
observe_until=$(( $(date +%s) + W2_OBSERVE_SECONDS ))
samples=0
max_awake=0
while (( $(date +%s) < observe_until )); do
    sample || fail "the physics sink could not be read while observing"
    violation="$(hold_violation "$settled_ids")"
    [[ -z "$violation" ]] || {
        printf '%s\n' "$SAMPLE_BODIES"
        fail "$violation"
    }
    numeric "$SAMPLE_AWAKE" || fail "phys.stats did not report an awake dynamic count"
    wet="$(printf '%s\n' "$SAMPLE_BODIES" | grep -c . || true)"
    (( SAMPLE_AWAKE <= wet )) || fail \
        "$SAMPLE_AWAKE dynamic bodies awake with only $wet wet floats: water is pinning other bodies awake"
    (( SAMPLE_AWAKE > max_awake )) && max_awake=$SAMPLE_AWAKE
    samples=$(( samples + 1 ))
    kill -0 "$engine_pid" 2>/dev/null || fail "engine exited while observing"
    sleep 2
done
pass "the bodies held the equilibrium across $samples samples over ${W2_OBSERVE_SECONDS}s"
pass "water kept only its own floats awake (at most $max_awake awake dynamic across the samples)"

[[ -s "$engine_stderr" ]] && grep -qiE 'panic|device lost' "$engine_stderr" \
    && fail "the engine logged a panic or a device loss"
pass "authored dynamic bodies in water: contact -> float -> hold, nothing else pinned awake"
