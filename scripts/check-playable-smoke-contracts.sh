#!/usr/bin/env bash
# CI-safe contract checks for the real-data playable-slice smoke gates.

set -euo pipefail

ROOT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
MISSING_DATA="$(mktemp -d /tmp/byro-missing-skyrim-data.XXXXXX)"
trap 'rm -rf "$MISSING_DATA"' EXIT

fail() {
    echo "playable-smoke-contracts: FAIL -- $*" >&2
    exit 1
}

# #3039 — the three playable-slice gates are game-parameterised. Every
# shipped fixture must honour the SKIP != PASS contract, not just the
# default game, or a title could be "covered" by a gate that silently
# no-ops on the runner.
mapfile -t GAMES < <(cd "$ROOT_DIR/docs/smoke-tests/fixtures" && ls ./*.env | sed 's|^\./||; s|\.env$||')
(( ${#GAMES[@]} >= 2 )) \
    || fail "expected at least the skyrim_se and fnv fixtures, found ${#GAMES[@]}"
echo "playable-smoke-contracts: fixtures = ${GAMES[*]}"

# #5118 — neutralise every fixture's data source, not a hand-kept list. The
# old list named four of the five variables and missed BYROREDUX_OBLIVION_DATA:
# on a machine with Oblivion at the default path, the p0[oblivion]
# missing-data probe launched the real engine (exit 0), failed the SKIP=77
# contract, and `set -e` aborted every contract after it. Each fixture
# declares the variable its gate resolves (FIXTURE_DATA_ENV, consumed by
# docs/smoke-tests/lib/fixture.sh) — derive the neutralisation list from
# those declarations so a new fixture cannot reintroduce the gap.
declare -a DATA_NEUTRALISE=()
declare -A NEUTRALISED_VARS=()
for fixture in "$ROOT_DIR"/docs/smoke-tests/fixtures/*.env; do
    fixture_env="$(grep -E '^FIXTURE_DATA_ENV=' "$fixture" | head -1 | cut -d= -f2)"
    [[ -n "$fixture_env" ]] \
        || fail "$(basename "$fixture") declares no FIXTURE_DATA_ENV — the contract loop cannot neutralise its data source"
    [[ "$fixture_env" =~ ^[A-Za-z_][A-Za-z0-9_]*$ ]] \
        || fail "$(basename "$fixture") declares a malformed FIXTURE_DATA_ENV '$fixture_env'"
    NEUTRALISED_VARS["$fixture_env"]=1
    DATA_NEUTRALISE+=("$fixture_env=$MISSING_DATA")
done

# #5118 — self-check for the list above: every data variable referenced
# anywhere in the smoke harness (fixture-declared or hardcoded in a gate
# script) must be one this loop neutralises. A new variable the fixtures
# name, or a gate script reading one directly, otherwise reruns the exact
# defect this script had with the Oblivion fixture: real data, real engine,
# red contract. (BYROREDUX_REQUIRE_GAME_DATA is a Rust-test gate, not a path.)
mapfile -t REFERENCED_DATA_VARS < <(
    grep -rhoE 'BYROREDUX_[A-Z0-9_]+_DATA' \
        "$ROOT_DIR/docs/smoke-tests" "$ROOT_DIR/scripts/check-playable-smoke-contracts.sh" \
        | grep -v '^BYROREDUX_REQUIRE_GAME_DATA$' | sort -u
)
(( ${#REFERENCED_DATA_VARS[@]} >= 1 )) \
    || fail "the smoke harness references no *_DATA variable — did the data-resolution mechanism change?"
for var in "${REFERENCED_DATA_VARS[@]}"; do
    [[ -n "${NEUTRALISED_VARS[$var]:-}" ]] \
        || fail "$var is referenced by the smoke harness but not neutralised by this contract loop — declare it in its fixture's FIXTURE_DATA_ENV"
done
echo "playable-smoke-contracts: PASS -- data neutralisation covers every harness data variable (${REFERENCED_DATA_VARS[*]})"

# #6547 — the three FNV P5 hardening gates (door transition, F5/F9 quicksave, soak) load the shared fixture
# and call smoke_require_data like p5-save-restart, so they run through this loop too.
for name in p0-door-interaction p1-character-traversal p2-melee-core p5-save-restart w1-water-traversal w2-dynamic-water \
    p5-door-transition p5-door-round-trip p5-f5-f9-quicksave p5-soak m48-race-menu; do
    smoke="$ROOT_DIR/docs/smoke-tests/$name.sh"
    for game in "${GAMES[@]}"; do
        unset FIXTURE_GATES
        source "$ROOT_DIR/docs/smoke-tests/fixtures/$game.env"
        supported=1
        if declare -p FIXTURE_GATES &>/dev/null; then
            supported=0
            for gate in "${FIXTURE_GATES[@]}"; do
                [[ "$gate" == "$name" ]] && supported=1
            done
        fi
        set +e
        output="$(env "${DATA_NEUTRALISE[@]}" "$smoke" "$game" 2>&1)"
        status=$?
        set -e
        if (( supported == 0 )); then
            [[ $status -eq 2 ]] \
                || fail "$name[$game] unmeasured route exited $status instead of configuration error=2"
            grep -Fq 'has no measured route for this gate' <<<"$output" \
                || fail "$name[$game] did not explain its unmeasured route"
            echo "playable-smoke-contracts: PASS -- $name[$game] rejects unmeasured routes explicitly"
            continue
        fi
        [[ $status -eq 77 ]] \
            || fail "$name[$game] missing-data path exited $status instead of SKIP=77"
        grep -Fq "smoke[$name]: SKIP -- missing" <<<"$output" \
            || fail "$name[$game] did not emit an explicit SKIP diagnostic"
        echo "playable-smoke-contracts: PASS -- $name[$game] distinguishes SKIP from PASS"
    done
done

# #4724 — the four per-game HUD smokes honour the same SKIP != PASS
# contract as m48-menu-load, so a dataless runner measures nothing rather
# than failing (which is what kept them out of CI entirely).
# #5276 — m48-5-fnv-hud joined the family in 3536794c3 with the old
# FAIL-on-missing pattern; the loop could not catch the omission it was
# not listing.
for name in m48-menu-load m48-4-oblivion-hud m48-5-fo3-hud m48-5-fnv-hud m48-6-skyrim-hud m48-7-fo4-hud; do
    smoke="$ROOT_DIR/docs/smoke-tests/$name.sh"
    set +e
    output="$(env "${DATA_NEUTRALISE[@]}" "$smoke" 2>&1)"
    status=$?
    set -e
    [[ $status -eq 77 ]] \
        || fail "$name missing-data path exited $status instead of SKIP=77"
    grep -Fq "smoke[$name]: SKIP -- missing" <<<"$output" \
        || fail "$name did not emit an explicit SKIP diagnostic"
    echo "playable-smoke-contracts: PASS -- $name distinguishes SKIP from PASS"
done

# #5427 — the dialogue / Story Manager / M42 live gates added in the
# #5366/#5367 window (and the M47.3 FNV gate, #6057) honour the same
# SKIP != PASS contract, so a dataless runner measures nothing instead
# of reporting them red (the reason #4724 kept gates out of CI). The FNV
# second-route P4 / P5-quest gates (2026-10-22) joined the same list.
# #6461 — m42-package-procedures, vats-targeting and w2-dynamic-water each added an FNV gate that
# exits 77 on missing data and never joined these lists (the third recurrence of the class);
# w2-dynamic-water is game-parameterised, so it is in the fixture loop above.
# #6589 — the nine M43 live gates of 2026-10-30/31 (armor through tempering) are the fourth.
# The Session 111/112 gates (Bink, FNV routes, music, perk entry points, cross-cell travel) are the fifth.
# The Session 113 M65 gates (m65-stealth-detection, m65-robotics-expert) are the sixth.
# The Session 114 gates (the M48 HUD gates, oblivion-actor-values, oblivion-live-load-plugin-set) are the seventh.
# #7064 — the Session 115 gates (m42-oblivion-packages, m42-skyrim-ambient, oblivion-level-up) are the eighth.
# #7055 — the player-archery gates (oblivion-archery, skyrim-archery) join them.
# #6604 — the M-LIGHT portal-sky report (m-light-portal-sky) is the ninth: it checks its Fallout 4 data before
# its control binary.
# The Session 122 gates fnv-ghost-town-gunfight (1ffe8a959) and the M48 loot gates m48-fo4-loot (21171d5f2),
# m48-oblivion-loot (8f625c39c) and m48-skyrim-loot (c94298a83) join them.
# The installed VATS menu gate vats-menu (84ad689ac) joins them; with no argument it checks its FNV data.
# #6647 — the VATS playback gate (vats-playback) joins them.
# #7655 — the per-title crafting gates (crafting-fnv/fo3/fo4/starfield/mods) check their data before the
# phase-armed SKIP, so a dataless runner reports missing data, not an unlanded phase.
# #7741 — the cell-placed skinned mesh gate (cell-skinned-statics) joins them.
# #8129 — the water caustic energy gate (water-caustics) joins them.
for name in dt1-dialogue-layers m42-eat-sleep sm1-story-manager dt2-skyrim-forcegreet m47-3-obscript fo4-ragdoll m41-ragdoll \
    p4-fnv-quest-route p5-fnv-quest-persistence m42-package-procedures vats-targeting m43-adia-conversations m43-item-drop m43-crafting \
    m43-armor m43-attraction m43-attraction-reaction m43-fo4-actions m43-hello m43-mines m43-node-window \
    m43-skyrim-actions m43-tempering \
    bik-flags bik-start-sequence fnv-new-game fnv-vcg02-route music-fnv music-fo3 music-oblivion perk-entry-points \
    xct-census xct-scripted-move m65-stealth-detection m65-robotics-expert \
    m48-fo4-hud-compass m48-fo4-hud-meters m48-skyrim-hud-meters m48-menu-stack \
    oblivion-actor-values oblivion-live-load-plugin-set \
    m42-oblivion-packages m42-skyrim-ambient oblivion-level-up oblivion-spellcasting oblivion-archery skyrim-archery oblivion-block oblivion-fall oblivion-armor oblivion-ghost lmc-activation lmc-fold-conformance lmc-profile-change-save \
    skyrim-block skyrim-oil-pool xwma-effects xwma-music m-light-portal-sky fnv-ghost-town-gunfight \
    m48-fo4-loot m48-oblivion-loot m48-skyrim-loot vats-menu vats-playback mot-locomotion \
    crafting-fnv crafting-fo3 crafting-fo4 crafting-starfield crafting-mods cell-skinned-statics water-caustics; do
    smoke="$ROOT_DIR/docs/smoke-tests/$name.sh"
    set +e
    output="$(env "${DATA_NEUTRALISE[@]}" "$smoke" 2>&1)"
    status=$?
    set -e
    [[ $status -eq 77 ]] \
        || fail "$name missing-data path exited $status instead of SKIP=77"
    grep -Fq "smoke[$name]: SKIP -- missing" <<<"$output" \
        || fail "$name did not emit an explicit SKIP diagnostic"
    echo "playable-smoke-contracts: PASS -- $name distinguishes SKIP from PASS"
done

# M66: every door-runtime leg skips before it can build or launch the engine.
for game in oblivion fnv skyrim_se fo4; do
    set +e
    output="$(env "${DATA_NEUTRALISE[@]}" "$ROOT_DIR/docs/smoke-tests/door-runtime.sh" "$game" 2>&1)"
    status=$?
    set -e
    [[ $status -eq 77 ]] && grep -Fq 'smoke[door-runtime]: SKIP -- missing' <<<"$output" \
        || fail "door-runtime[$game] missing data must report SKIP=77: $output"
    echo "playable-smoke-contracts: PASS -- door-runtime[$game] distinguishes SKIP from PASS"
done

# An unknown game must be a loud configuration error, never a SKIP that a CI
# lane would read as "data absent, nothing to do".
set +e
output="$("$ROOT_DIR/docs/smoke-tests/p0-door-interaction.sh" no-such-game 2>&1)"
status=$?
set -e
[[ $status -eq 2 ]] || fail "an unknown game exited $status instead of 2"
grep -Fq "no fixture for game 'no-such-game'" <<<"$output" \
    || fail "an unknown game did not name the missing fixture"
echo "playable-smoke-contracts: PASS -- an unknown game fails loudly, not as SKIP"

grep -Fq 'input.press: queued action=Activate binding=E' \
    "$ROOT_DIR/docs/smoke-tests/p0-door-interaction.sh" \
    || fail "P0 no longer asserts the stable Activate/binding token"
grep -Fq 'input.press: queued action=Activate binding=E' \
    "$ROOT_DIR/docs/smoke-tests/p1-character-traversal.sh" \
    || fail "P1 no longer asserts the stable Activate/binding token"
# The CLI deliberately accepts space-separated values only. An equals sign
# silently exercises default startup placement instead of the fixture pose
# when the smoke's log filter hides the parser warning.
grep -Fq -- '--camera-pos "$P1_CAMERA_POS"' \
    "$ROOT_DIR/docs/smoke-tests/p1-character-traversal.sh" \
    || fail "P1 no longer passes its camera position using supported CLI syntax"
grep -Fq -- '--camera-forward "$P1_CAMERA_FORWARD"' \
    "$ROOT_DIR/docs/smoke-tests/p1-character-traversal.sh" \
    || fail "P1 no longer passes its camera direction using supported CLI syntax"
grep -Fq 'input.press: queued action=Attack binding=R' \
    "$ROOT_DIR/docs/smoke-tests/p2-melee-core.sh" \
    || fail "P2 no longer asserts the stable Attack/binding token"
grep -Fq '"grounded=true"' "$ROOT_DIR/docs/smoke-tests/p2-melee-core.sh" \
    || fail "P2 no longer gates floor support"
grep -Fq 'inventory.status' "$ROOT_DIR/docs/smoke-tests/p2-melee-core.sh" \
    || fail "P2 no longer derives damage from the live loadout"
grep -Fq 'save load: restored player pose' "$ROOT_DIR/docs/smoke-tests/p2-melee-core.sh" \
    || fail "P2 no longer waits for a completed save restore"
grep -Fq 'cond $restored_target GetDead' "$ROOT_DIR/docs/smoke-tests/p2-melee-core.sh" \
    || fail "P2 no longer checks death persistence on the remapped reference"
grep -Fq '"cooldown_ready=true"' "$ROOT_DIR/docs/smoke-tests/p2-melee-core.sh" \
    || fail "P2 no longer waits for exact cooldown readiness"
grep -Fq 'ragdoll.status $restored_target' "$ROOT_DIR/docs/smoke-tests/p2-melee-core.sh" \
    || fail "P2 no longer samples restored corpse physics"
grep -Fq 'live ragdoll has missing bodies or non-finite physics before saving' \
    "$ROOT_DIR/docs/smoke-tests/p2-melee-core.sh" \
    || fail "P2 no longer distinguishes live corpse corruption from restore corruption"
grep -Fq 'complete=true finite=true' "$ROOT_DIR/docs/smoke-tests/p2-melee-core.sh" \
    || fail "P2 no longer rejects incomplete or non-finite corpse physics"

# WATAL W1 — the water gate's whole value is the four transitions it pins. A
# gate that only proved "the player got wet" would pass on the pre-W1 engine,
# where a dive stalled at the buoyancy spring's neutral point, an upward swim
# could launch the capsule out of the lake, and the exit frame inherited the
# spring as terrestrial momentum.
W1_GATE="$ROOT_DIR/docs/smoke-tests/w1-water-traversal.sh"
grep -Fq 'a swimmer must not report ground contact' "$W1_GATE" \
    || fail "W1 no longer gates the swimming/grounded exclusion"
grep -Fq 'the kinematic player did not reach the canonical WaterContact sink' "$W1_GATE" \
    || fail "W1 no longer gates the player's canonical WaterContact publish"
grep -Fq 'the swimmer left the water by swimming upward (surface clamp lost)' "$W1_GATE" \
    || fail "W1 no longer gates the surface clamp"
grep -Fq 'buoyancy spring leaked into gravity' "$W1_GATE" \
    || fail "W1 no longer gates the water-exit velocity reset"
w1_profiles=0
for fixture in "$ROOT_DIR"/docs/smoke-tests/fixtures/*.env; do
    game="$(basename "$fixture" .env)"
    # A title without a measured W1 route declares none and the gate SKIPs it
    # (77) — that is the SKIP != PASS contract applied to fixtures. A fixture
    # that *does* declare one must pin the authored WATR form it traverses,
    # and must state explicitly whether its water can submerge a head rather
    # than leaving the script to infer it.
    if ! grep -q '^W1_WATER_SOURCE=' "$fixture"; then
        echo "playable-smoke-contracts: PASS -- $game declares no W1 route (not counted as coverage)"
        continue
    fi
    w1_profiles=$(( w1_profiles + 1 ))
    grep -Eq '^W1_WATER_SOURCE="0x[0-9A-F]{8}"$' "$fixture" \
        || fail "fixture $game does not pin a W1 WATR source form"
    grep -Eq '^W1_HEAD_SUBMERSION=[01]$' "$fixture" \
        || grep -Fq 'W1_DIVE_DEPTH' "$fixture" \
        || fail "fixture $game declares neither head submersion nor a dive depth"
    grep -Eq '^W1_BOUNDARY_PHASE=(after-exit|before-exit)$' "$fixture" \
        || grep -Fvq 'W1_BOUNDARY_ACTION' "$fixture" \
        || fail "fixture $game declares a W1 boundary leg without its phase"
done
(( w1_profiles >= 1 )) \
    || fail "no fixture declares a W1 water route — the traversal gate would never run"
# Post-#3039 these live in the Skyrim fixture rather than inline in P2.
SKYRIM_FIXTURE="$ROOT_DIR/docs/smoke-tests/fixtures/skyrim_se.env"
grep -Fq 'NPC ref=000383F7 base=000E9895' "$SKYRIM_FIXTURE" \
    || fail "the Skyrim fixture no longer pins the grounded reference/base pair"
grep -Fq '0002C672:DraugrWarAxe:damage=9' "$SKYRIM_FIXTURE" \
    || fail "the Skyrim fixture no longer pins the reachable Draugr War Axe leaf"
grep -Fq '000236A5:DraugrGreatsword:damage=17' "$SKYRIM_FIXTURE" \
    || fail "the Skyrim fixture no longer pins the Draugr Greatsword leaf"

# #3039 FNV — the reference title must keep a gate of its own. A fixture
# that quietly drops back to Skyrim's cell would re-open the exact gap
# FNV-2026-08-16-D8-01 reported.
FNV_FIXTURE="$ROOT_DIR/docs/smoke-tests/fixtures/fnv.env"
grep -Fq 'FIXTURE_ESM="FalloutNV.esm"' "$FNV_FIXTURE" \
    || fail "the FNV fixture no longer targets FalloutNV.esm"
grep -Fq 'NPC ref=00104F08 base=00104F09' "$FNV_FIXTURE" \
    || fail "the FNV fixture no longer pins its frozen reference/base pair"

# #3273 — M48's gate is only meaningful while it asserts the route's positive
# observable. A gate that merely checks "no error was logged" passes on a run
# where the `--menu` route never executed at all, which is the exact ambiguity
# this smoke test exists to remove.
grep -Fq 'ui.menu: loaded' "$ROOT_DIR/docs/smoke-tests/m48-menu-load.sh" \
    || fail "M48 no longer asserts the menu-loaded success token"
grep -Fq 'Failed to register UI texture' "$ROOT_DIR/docs/smoke-tests/m48-menu-load.sh" \
    || fail "M48 no longer checks the final (texture registration) failure arm"

# #3160 — M47's recognition gate was SOFT, so deleting `attach_vmad_scripts`
# outright left the domain's only engine-side gate on real game data green.
# It is now HARD on the pinned default cell with the script archive
# resolved. Run the harness's own decision-table self-test (no engine, no
# game data) so the promotion cannot be silently reverted, and so this
# check does not merely assert that some text is present.
M47_SMOKE="$ROOT_DIR/docs/smoke-tests/m47-triggers.sh"
bash "$M47_SMOKE" --self-test > /dev/null \
    || fail "m47-triggers.sh --self-test failed (recognition gate decision table)"
# The self-test must keep covering the regression case itself — a decision
# table that dropped the FAIL row would pass while proving nothing.
grep -Fq 'check FAIL 0 1 1' "$M47_SMOKE" \
    || fail "m47-triggers.sh --self-test no longer covers the zero-recognized HARD-fail case"
grep -Fq 'hard_fail=1' "$M47_SMOKE" \
    || fail "m47-triggers.sh no longer has a HARD failure path for zero recognized REFRs"

# #6553 — the `terrain-seams:` gate exempts FO4's one vanilla crack (#6458)
# through `fo4_known_seam_crack`; an edit to it (or to the `first_dirty_pair`
# match) could widen or break the exemption with no signal short of an FO4
# boundary run on a machine with game data. Run its decision-table self-test.
EXTERIORS_SMOKE="$ROOT_DIR/docs/smoke-tests/m-exteriors.sh"
bash "$EXTERIORS_SMOKE" --self-test > /dev/null \
    || fail "m-exteriors.sh --self-test failed (FO4 known-seam-crack exemption)"
# Same counts on a different pair is the case the exemption exists to reject.
grep -Fq 'check reject fo4 1 3 "7,2/8,2"' "$EXTERIORS_SMOKE" \
    || fail "m-exteriors.sh --self-test no longer covers a new crack with the known counts"
# #7569 — FO3's twin: a new pair listed after MegatonWorld's must not pass with them.
grep -Fq 'check3 reject fo3 6 161 "$megaton_pairs;2,-7/3,-7"' "$EXTERIORS_SMOKE" \
    || fail "m-exteriors.sh --self-test no longer covers a new pair beside MegatonWorld's"

# #7570 — the W2 hold phase passed when a settled float left the water, since its
# row then drops out of the sample. Run the gate's hold-decision self-test.
W2_SMOKE="$ROOT_DIR/docs/smoke-tests/w2-dynamic-water.sh"
bash "$W2_SMOKE" --self-test > /dev/null \
    || fail "w2-dynamic-water.sh --self-test failed (hold decision)"
grep -Fq 'check broken "one-float-gone"' "$W2_SMOKE" \
    || fail "w2-dynamic-water.sh --self-test no longer covers a float that left the sample"

# EXT-D7-2026-09-21-01 / #4730 — every gate the workflow dispatches must
# resolve to a real script. The m-exteriors arm passed `m-exteriors.sh`
# into run_gate, which appends `.sh` itself, so CI executed
# `docs/smoke-tests/m-exteriors.sh.sh` (status 127) and the whole exterior
# matrix measured nothing. Guard both the literal run_gate call sites and
# the workflow's declared `gate` options that route through the dynamic
# `*` arm. Comment text is stripped first so prose mentioning run_gate
# cannot satisfy — or break — the scan.
#
# #4937 — the gate token runs to the next whitespace or quote, not the
# next non-identifier character. Stopping at `.` turned the exact #4730
# regression line into `m-exteriors`, which resolved and passed. Quoted
# arguments (`run_gate "$gate"`) are dynamic and deliberately unmatched.
WORKFLOW="$ROOT_DIR/.github/workflows/playable-smoke.yml"
literal_gates() {
    sed 's/#.*//' \
        | grep -oE 'run_(declared_)?gate [^[:space:]"]+' \
        | sed -E 's/run_(declared_)?gate //' | sort -u
}
gate_resolves() {
    [[ "$1" != *.sh && -f "$ROOT_DIR/docs/smoke-tests/$1.sh" ]]
}
# Self-test the scan on the #4730 line itself, and on its corrected form,
# so the extraction cannot silently regress to a guard that always passes.
selftest_gate="$(literal_gates <<<'              run_gate m-exteriors.sh "$ext_game" static')"
[[ "$selftest_gate" == "m-exteriors.sh" ]] \
    || fail "literal run_gate scan truncated the #4730 regression token to '$selftest_gate'"
! gate_resolves "$selftest_gate" \
    || fail "literal run_gate check accepts the #4730 regression (run_gate m-exteriors.sh)"
gate_resolves "$(literal_gates <<<'              run_gate m-exteriors "$ext_game" static')" \
    || fail "literal run_gate check rejects the corrected m-exteriors call"
mapfile -t LITERAL_GATES < <(literal_gates < "$WORKFLOW")
(( ${#LITERAL_GATES[@]} >= 1 )) \
    || fail "playable-smoke.yml declares no literal run_gate calls — did the dispatch shape change?"
for gate in "${LITERAL_GATES[@]}"; do
    gate_resolves "$gate" \
        || fail "playable-smoke.yml calls run_gate $gate but docs/smoke-tests/$gate.sh does not exist (run_gate appends .sh itself)"
done
echo "playable-smoke-contracts: PASS -- literal run_gate calls resolve to scripts (${LITERAL_GATES[*]})"

mapfile -t GATE_OPTIONS < <(
    sed -n '/^      gate:/,/^jobs:/p' "$WORKFLOW" \
        | grep -E '^[[:space:]]+- ' | sed 's/^[[:space:]]*- //'
)
(( ${#GATE_OPTIONS[@]} >= 1 )) \
    || fail "playable-smoke.yml declares no gate options — did the input shape change?"
for gate in "${GATE_OPTIONS[@]}"; do
    case "$gate" in
        # `all` is the fixture-declared bundle; the other two are dedicated
        # arms that never hand a script name to run_gate.
        all|m-exteriors-static|groundcover-eval) continue ;;
    esac
    [[ -f "$ROOT_DIR/docs/smoke-tests/$gate.sh" ]] \
        || fail "playable-smoke.yml offers gate option $gate but docs/smoke-tests/$gate.sh does not exist"
done
echo "playable-smoke-contracts: PASS -- workflow gate options resolve to scripts"

echo "playable-smoke-contracts: PASS"

# #6726 — exterior-shafts.sh reads no game data, so its SKIP != PASS contract is about the host it
# needs instead (an engine binary, a display, Python with numpy and Pillow): each missing piece must
# exit 77, never fall through to a pass.
for needed in 'engine binary not found' 'python3 with numpy and Pillow' 'no X display or xvfb-run'; do
    grep -Fq -- "$needed" "$ROOT_DIR/docs/smoke-tests/exterior-shafts.sh" \
        || fail "exterior-shafts.sh lost its SKIP guard for: $needed"
done
(( $(grep -c 'exit 77' "$ROOT_DIR/docs/smoke-tests/exterior-shafts.sh") >= 3 )) \
    || fail "exterior-shafts.sh must exit 77 for each missing host dependency"
echo "playable-smoke-contracts: PASS -- exterior-shafts.sh skips (77) on a missing host dependency"

# #7579 — exterior and ground-cover captures must pin the cloud field and record the chosen seed.
for capture in docs/smoke-tests/m-exteriors.sh scripts/renderer-eval-groundcover.sh; do
    grep -Fq 'export BYRO_CLOUD_SEED="${BYRO_CLOUD_SEED:-0}"' "$ROOT_DIR/$capture" \
        || fail "$capture must default the cloud seed to 0 and preserve an explicit override"
done
grep -Fq 'cloud_seed.txt' "$ROOT_DIR/docs/smoke-tests/m-exteriors.sh" \
    || fail "m-exteriors.sh must record the cloud seed beside its captures"
grep -Fq "printf 'cloud_seed=%s\n'" "$ROOT_DIR/scripts/renderer-eval-groundcover.sh" \
    || fail "renderer-eval-groundcover.sh must record the seed for each capture"
echo "playable-smoke-contracts: PASS -- exterior and ground-cover captures record a pinned cloud seed"

# The two capture-and-compare scripts check their engine binary and display first, so on a CI runner (no
# release build) the loops above would only ever exercise that guard. Hand them a stub binary and a display
# name, with no game data: each must SKIP (77), never compare zero captures and report a pass, which is
# what both did until the Session 112 close (fog-grid-seam printed "0.00 levels" and exited 0).
for name in fog-grid-seam exterior-shafts-content; do
    set +e
    output="$(env "${DATA_NEUTRALISE[@]}" BYROREDUX_GAMES_DIR="$MISSING_DATA" DISPLAY=:0 \
        BYRO_SEAM_BIN=/bin/true BYRO_CONTENT_BIN=/bin/true \
        BYRO_SEAM_OUT="$MISSING_DATA/out" BYRO_CONTENT_OUT="$MISSING_DATA/out" \
        "$ROOT_DIR/docs/smoke-tests/$name.sh" 2>&1)"
    status=$?
    set -e
    [[ $status -eq 77 ]] \
        || fail "$name with no game data exited $status instead of SKIP=77"
    grep -Fq "smoke[$name]: SKIP -- missing" <<<"$output" \
        || fail "$name did not emit an explicit SKIP diagnostic"
    echo "playable-smoke-contracts: PASS -- $name distinguishes SKIP from PASS"
done

# #7646 — lmc-fold-conformance names each game and official plugin it leaves out, and a game whose order holds only
# its base master has nothing to compare: it is skipped, so one installed base master cannot end in a PASS.
mkdir -p "$MISSING_DATA/fold/Data"
python3 -I -c "import struct, sys; open(sys.argv[1], 'wb').write(b'TES4' + struct.pack('<IIII', 0, 0, 0, 0) + bytes(4))" \
    "$MISSING_DATA/fold/Data/FalloutNV.esm"
set +e
output="$(env "${DATA_NEUTRALISE[@]}" BYROREDUX_FO3_DATA="$MISSING_DATA/fold/none" BYROREDUX_FNV_DATA="$MISSING_DATA/fold/Data" \
    BYROREDUX_SKYRIMSE_DATA="$MISSING_DATA/fold/none" BYROREDUX_FO4_DATA="$MISSING_DATA/fold/none" \
    BYRO_FOLD_PROFILES= "$ROOT_DIR/docs/smoke-tests/lmc-fold-conformance.sh" 2>&1)"
status=$?
set -e
[[ $status -eq 77 ]] \
    || fail "lmc-fold-conformance over a lone base master exited $status instead of SKIP=77"
for expected in "fo3: SKIP -- base master Fallout3.esm not found" \
    "fnv: DeadMoney.esm is not installed and is left out of the order" \
    "fnv: SKIP -- only FalloutNV.esm is installed"; do
    grep -Fq "smoke[lmc-fold-conformance]: $expected" <<<"$output" \
        || fail "lmc-fold-conformance did not report: $expected"
done
echo "playable-smoke-contracts: PASS -- lmc-fold-conformance names what it skips and never passes on a lone base master"

# #7571 — a harness must not take the engine's exit status as proof of a new frame. Run fog-grid-seam
# against a stand-in engine that exits 0 without writing one, over an output directory holding an earlier
# run's frames: it must fail, both with no new frame at all and with only the `far` frame missing.
mkdir -p "$MISSING_DATA/fnv-data" "$MISSING_DATA/seam-out"
: > "$MISSING_DATA/fnv-data/FalloutNV.esm"
cat > "$MISSING_DATA/failed-screenshot-engine" <<'STUB'
#!/usr/bin/env bash
while (( $# > 1 )); do
    if [[ "$1" == --screenshot && "$2" != *_far.png && "${STUB_WRITES_NEAR:-0}" == 1 ]]; then
        echo frame > "$2"
    fi
    shift
done
STUB
chmod +x "$MISSING_DATA/failed-screenshot-engine"
for case_spec in "0:fnv a" "1:fnv far"; do
    for tag in a b far; do echo earlier > "$MISSING_DATA/seam-out/fnv_$tag.png"; done
    set +e
    output="$(env "${DATA_NEUTRALISE[@]}" BYROREDUX_FNV_DATA="$MISSING_DATA/fnv-data" DISPLAY=:0 \
        STUB_WRITES_NEAR="${case_spec%%:*}" BYRO_SEAM_BIN="$MISSING_DATA/failed-screenshot-engine" \
        BYRO_SEAM_OUT="$MISSING_DATA/seam-out" "$ROOT_DIR/docs/smoke-tests/fog-grid-seam.sh" fnv 2>&1)"
    status=$?
    set -e
    [[ $status -eq 1 ]] && grep -Fq "FAIL: ${case_spec#*:} wrote no screenshot" <<<"$output" \
        || fail "fog-grid-seam with no new ${case_spec#*:} frame exited $status without naming it"
done
echo "playable-smoke-contracts: PASS -- fog-grid-seam fails on a screenshot the engine did not write"

# Every harness that passes --screenshot must remove that target on an earlier line, so no earlier run's
# image can stand in for a capture that failed.
screenshot_harnesses=0
for script in "$ROOT_DIR"/scripts/*.sh "$ROOT_DIR"/docs/smoke-tests/*.sh; do
    [[ "$(basename "$script")" == check-playable-smoke-contracts.sh ]] && continue
    uses="$(grep -nE -- '--screenshot "' "$script" | grep -vE '^[0-9]+:[[:space:]]*#' || true)"
    [[ -n "$uses" ]] || continue
    screenshot_harnesses=$(( screenshot_harnesses + 1 ))
    while IFS= read -r use; do
        target="$(sed -E 's/.*--screenshot "([^"]+)".*/\1/' <<<"$use")"
        before="$(head -n "${use%%:*}" "$script" | grep -E '^[[:space:]]*rm -f ' || true)"
        grep -Fq -- "$target" <<<"$before" \
            || fail "${script#"$ROOT_DIR"/}:${use%%:*} passes --screenshot \"$target\" without an earlier rm -f of it"
    done <<<"$uses"
done
(( screenshot_harnesses >= 10 )) \
    || fail "found only $screenshot_harnesses --screenshot harnesses: did the argument's spelling change?"
echo "playable-smoke-contracts: PASS -- $screenshot_harnesses --screenshot harnesses remove the target first"

# The M-LIGHT baseline runner reads EXRs and dumps back from a reusable --out. Its tests drive
# Engine.run with a stand-in engine (no GPU, game data, NumPy or Mitsuba).
python3 -I -B "$ROOT_DIR/scripts/m-light/test_baselines.py" > "$MISSING_DATA/baselines-test.log" 2>&1 \
    || { cat "$MISSING_DATA/baselines-test.log" >&2; fail "scripts/m-light/test_baselines.py failed"; }
echo "playable-smoke-contracts: PASS -- m-light baselines read back only files the run wrote"
# RLT-CNT-004 / -005: every content run pins texture streaming, records it, and A11 refuses a
# capture taken with another value than its anchor's.
python3 -I -B "$ROOT_DIR/scripts/m-light/test_streaming.py" > "$MISSING_DATA/streaming-test.log" 2>&1 \
    || { cat "$MISSING_DATA/streaming-test.log" >&2; fail "scripts/m-light/test_streaming.py failed"; }
echo "playable-smoke-contracts: PASS -- m-light content runs pin and record texture streaming"

# #7631 — a gate stops only what it launched and never starts on a taken debug port.
"$ROOT_DIR/scripts/check-smoke-engine-lifecycle.sh" || fail "the smoke-engine lifecycle contract failed"

# #7716 — mem-residency resolves its data from the Steam root rather than a
# fixture variable. Prebuilt-binary paths that do not exist keep it from building
# here; with no data it must still skip, not fail.
mem_binary="$MISSING_DATA/no-binary"
set +e
output="$(env BYROREDUX_GAMES_ROOT="$MISSING_DATA" BYRO_BIN="$mem_binary" BYRO_DBG_BIN="$mem_binary" \
    BYROREDUX_MEM_OUT="$MISSING_DATA/mem-residency" "$ROOT_DIR/docs/smoke-tests/mem-residency.sh" 2>&1)"
status=$?
set -e
[[ $status -eq 77 ]] \
    || fail "mem-residency missing-data path exited $status instead of SKIP=77"
grep -Fq "smoke[mem-residency]: SKIP -- " <<<"$output" \
    || fail "mem-residency did not emit an explicit SKIP diagnostic"
echo "playable-smoke-contracts: PASS -- mem-residency distinguishes SKIP from PASS"

# VLM-INT-006 — beam-converter-coverage skips, never passes, with no engine binary and with no game data. The stand-in
# binaries exist and exit 0, so the second run reaches the data check and would fail the contract by launching nothing.
set +e
output="$(env BYRO_BEAM_GAMES_ROOT="$MISSING_DATA" BYRO_BEAM_BIN="$MISSING_DATA/no-binary" BYRO_BEAM_DBG="$MISSING_DATA/no-binary" \
    BYRO_BEAM_CENSUS="$MISSING_DATA/no-binary" BYRO_BEAM_OUT="$MISSING_DATA/beam-coverage" \
    "$ROOT_DIR/docs/smoke-tests/beam-converter-coverage.sh" fo3 2>&1)"
status=$?
set -e
[[ $status -eq 77 ]] \
    || fail "beam-converter-coverage with no engine binary exited $status instead of SKIP=77"
grep -Fq "SKIP: engine binary not found" <<<"$output" \
    || fail "beam-converter-coverage did not emit an explicit SKIP diagnostic for a missing binary"
set +e
output="$(env BYRO_BEAM_GAMES_ROOT="$MISSING_DATA" BYRO_BEAM_BIN=/bin/true BYRO_BEAM_DBG=/bin/true \
    BYRO_BEAM_CENSUS=/bin/true BYRO_BEAM_OUT="$MISSING_DATA/beam-coverage-data" \
    "$ROOT_DIR/docs/smoke-tests/beam-converter-coverage.sh" fo3 2>&1)"
status=$?
set -e
if grep -Fq "SKIP: no xvfb-run" <<<"$output"; then
    [[ $status -eq 77 ]] || fail "beam-converter-coverage without xvfb-run exited $status instead of SKIP=77"
else
    [[ $status -eq 77 ]] \
        || fail "beam-converter-coverage with no game data exited $status instead of SKIP=77"
    grep -Fq "SKIP: fo3 data not found" <<<"$output" \
        || fail "beam-converter-coverage did not emit an explicit SKIP diagnostic for missing game data"
fi
echo "playable-smoke-contracts: PASS -- beam-converter-coverage distinguishes SKIP from PASS"

# #6461 — a gate script that is in neither the loops above nor this list has an unenforced
# SKIP != PASS contract: the class recurred three times (#5427, #6057, #6461) because the loops
# were hand-kept. A new docs/smoke-tests/*.sh must join a loop (it exits 77 on missing data) or,
# for a gate that cannot honour that, be listed here with the reason. This list only shrinks:
# each entry below is a gate whose missing-data behaviour has not been verified yet.
UNCHECKED_SMOKE_GATES=(
    interior-godrays interior-shafts-content m-trees m34-day-night m41-equip m43-quest-runtime m47-2-bleedout
    p3-hud p3-player-body p4-quest-route p5-quest-persistence
    p6-loading-model r6a_stale_15_bench tsd1-height-census
)
# The checker's own text above this block (a pipe into `grep -q` would die of SIGPIPE under pipefail).
checker_above="$(sed '/^# #6461 — a gate script that is in neither/,$d' "$ROOT_DIR/scripts/check-playable-smoke-contracts.sh")"
for script in "$ROOT_DIR"/docs/smoke-tests/*.sh; do
    gate="$(basename "$script" .sh)"
    # Listed by name anywhere before this check counts as covered (a loop entry or a dedicated
    # block); the self-reference below is excluded by searching only the text above it.
    if grep -Fq -- "$gate" <<<"$checker_above"; then
        continue
    fi
    listed=0
    for unchecked in "${UNCHECKED_SMOKE_GATES[@]}"; do
        [[ "$unchecked" == "$gate" ]] && listed=1
    done
    (( listed == 1 )) \
        || fail "docs/smoke-tests/$gate.sh is in no contract loop and not in UNCHECKED_SMOKE_GATES — add it to a loop (SKIP=77 on missing data) or list it with a reason"
    grep -Fq "$gate.sh" "$ROOT_DIR/docs/smoke-tests/README.md" \
        || fail "docs/smoke-tests/$gate.sh is not indexed in docs/smoke-tests/README.md"
done
# The README row must also exist for the gates the loops cover.
for script in "$ROOT_DIR"/docs/smoke-tests/*.sh; do
    gate="$(basename "$script")"
    grep -Fq "$gate" "$ROOT_DIR/docs/smoke-tests/README.md" \
        || fail "docs/smoke-tests/$gate is not indexed in docs/smoke-tests/README.md"
done
echo "playable-smoke-contracts: PASS -- every smoke gate is in a contract loop, the unchecked list, and the README index"
