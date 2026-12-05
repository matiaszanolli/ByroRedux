#!/usr/bin/env bash
# Crafting gate — mod wins, live (crafting-support PRD §7.2 "Mod wins and saved identity", #7656).
#
# The engine's own test writes a light plugin over the installed Skyrim.esm
# (`byroredux/src/crafting/tests/plugin_fixtures.rs`, `write_the_live_gate_mod`):
#   - `RecipeLeatherStrips` (000F7F43) overridden whole: 2 leather make 7 strips (vanilla: 1 makes 4);
#   - the wolf hide recipe (00078B54) deleted;
#   - a second recipe (FE000800) that also makes leather strips.
# At Whiterun's tanning rack (REFR 0002056A, the M43 gate's bench) `craft list` must offer the override's
# yield and the addition, must not offer the deleted recipe while the player holds its hide, and `craft make`
# on the override must spend and yield the override's counts.
set -euo pipefail
cd "$(dirname "${BASH_SOURCE[0]}")/../.."
source docs/smoke-tests/lib/crafting.sh

CRAFT_PHASE_LANDED=1
crafting_init crafting-mods 19906
DATA="${BYROREDUX_SKYRIMSE_DATA:-/mnt/data/SteamLibrary/steamapps/common/Skyrim Special Edition/Data}"
crafting_require_data "$DATA" "Skyrim.esm"
crafting_require_phase "Phase 1 (#7656)"

FIXTURE_DIR="$(mktemp -d /tmp/byro-crafting-fixture.XXXXXX)"
BYRO_CRAFT_FIXTURE_DIR="$FIXTURE_DIR" cargo test --offline --quiet -p byroredux --bin byroredux \
    write_the_live_gate_mod -- --ignored >/dev/null || crafting_fail "the fixture plugin was not written"
MOD="$FIXTURE_DIR/ByroCraftingFixture.esp"
[[ -s "$MOD" ]] || crafting_fail "no fixture plugin at $MOD"

CRAFT_RUST_LOG="warn,byroredux::cell_loader::load_order=info" crafting_boot --game skyrim_se \
    --master "$DATA/Skyrim.esm" --esm "$MOD" --wrld WhiterunWorld --grid 4,-2 --radius 1 --camera-pos 20380,-3540,8040
crafting_player
crafting_goto_bench 0002056A

LEATHER=000DB5D2 STRIPS=000800E4 WOLF_PELT=0003AD74
crafting_cmd "inv.add 0x$LEATHER 4" "$LOG_DIR/add-leather.log" || crafting_fail "inv.add unavailable"
crafting_cmd "inv.add 0x$WOLF_PELT 1" "$LOG_DIR/add-pelt.log" || crafting_fail "inv.add unavailable"
crafting_cmd "craft at $CRAFT_AT list" "$LOG_DIR/rack.log" || crafting_fail "craft unavailable"
crafting_expect "$LOG_DIR/rack.log" "000F7F43 " "the rack does not list the overridden strips recipe"
grep -Eq '^000F7F43 .* x7 ' "$LOG_DIR/rack.log" || crafting_fail "the override's yield did not win: $(grep -F 000F7F43 "$LOG_DIR/rack.log")"
crafting_expect "$LOG_DIR/rack.log" "FE000800 " "the rack does not list the mod's added recipe"
if grep -Eq '^00078B54 ' "$LOG_DIR/rack.log"; then
    crafting_fail "the deleted wolf hide recipe is still listed"
fi
crafting_make_expect 000F7F43 "the overridden strips recipe" "$LEATHER:-2" "$STRIPS:7"
crafting_make_expect FE000800 "the added recipe" "$LEATHER:-1" "$STRIPS:1"

if grep -Fq 'panicked' "$LOG_DIR/session.stderr"; then
    crafting_fail "the engine panicked: $(grep -F 'panicked' "$LOG_DIR/session.stderr" | head -1)"
fi
echo "smoke[crafting-mods]: PASS -- the mod's override, deletion and addition reach the rack"
echo "artifacts: $LOG_DIR"
