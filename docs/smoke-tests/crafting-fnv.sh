#!/usr/bin/env bash
# Crafting gate — Fallout: New Vegas stations (crafting-support PRD §7.2 "FNV stations", Phase 1, #7656).
#
# Route (pinned from FalloutNV.esm; docs/engine/crafting-corpus.md §5, `crafting-census.py fnv-pins`):
#   WastelandNV, Goodsprings. The workbench (ACTI `WorkBench`, ref 00171B9B) and the reloading bench
#   (ACTI `ReloadingBench`, ref 00171B9A) stand in grid (-17,0) beside the Prospector Saloon; the
#   tutorial campfire (ACTI `VCG03CampfireCrafting03`, ref 000CDB95) is a persistent reference at
#   (-63526, -19884), grid (-16,-5). Each bench's script opens its own category
#   (`player.ShowRecipeMenu WorkbenchRecipes`, `ReloadingBenchRecipes`, `CampfireRecipes`).
#
# Expected outcomes (the recipes' RCPE data):
#   1. Workbench: `RecipeWeaponRepairKit` (00140A67, Repair 50) is listed. With the materials and Repair 10
#      it is refused and spends nothing; with no materials and Repair 50 it is refused and spends nothing;
#      with both it consumes 2 SpareParts, 1 ScrapElectronics, 1 Wrench01, 1 WonderGlue and 1 DuctTape
#      and makes 1 NVRepairKit.
#   2. Reloading bench: `Recipe127mm` (0017BA3E, Repair 60) turns 1 primer, 1 case, 12 powder, 31 lead into
#      one 12.7mm round; `RecipeBreakdown127mm` (0017BA3D) turns it back into all four outputs (1 case,
#      10 powder, 1 primer, 28 lead).
#   3. Campfire: `RecipeGeckoSteak` (001613CD, Survival 25) turns 1 NVGeckoMeat into 1 NVGeckoSteak.
#   The workbench list does not offer the reloading or campfire recipes (each bench has its own category).
#   1b. Activation: `script.activate` on the workbench runs its own script, which calls
#      `player.ShowRecipeMenu WorkbenchRecipes`, and the RecipeMenu (code 1077) page opens, taking input.
# Armed by Phase 1 slice 2b (#7656). Not routed here: the Dead Money vending machine
# (`RecipeNVDLC01VendingWeaponRepairKit`), which needs the Sierra Madre load order, and a mod's own bench.
set -euo pipefail
cd "$(dirname "${BASH_SOURCE[0]}")/../.."
source docs/smoke-tests/lib/crafting.sh

CRAFT_PHASE_LANDED=1
crafting_init crafting-fnv 19902
DATA="${BYROREDUX_FNV_DATA:-/mnt/data/SteamLibrary/steamapps/common/Fallout New Vegas/Data}"
crafting_require_data "$DATA" "FalloutNV.esm" "Fallout - Meshes.bsa" "Fallout - Textures.bsa"
crafting_require_phase "Phase 1 (#7656)"

REPAIR=4B7 SURVIVAL=4BC
CRAFT_RUST_LOG="warn,byroredux::systems::script_requests=info" crafting_boot --game fnv --wrld WastelandNV --grid -17,-2 --radius 3 --camera-pos -68900,8450,-3700
crafting_player

# 1. The workbench: its own category, the skill gate, the material gate, then the exact exchange.
crafting_goto_bench 00171B9B
crafting_cmd "craft ${CRAFT_AT:+at $CRAFT_AT }list" "$LOG_DIR/workbench.log" || crafting_fail "craft unavailable"
crafting_expect "$LOG_DIR/workbench.log" "00140A67 " "the workbench does not list RecipeWeaponRepairKit"
if grep -Eq '^(0017BA3E|001613CD) ' "$LOG_DIR/workbench.log"; then
    crafting_fail "the workbench lists another bench's category: $(sed -n '1,12p' "$LOG_DIR/workbench.log")"
fi
KIT_INPUTS=(00031944 0013B2B1 0005B6D0 0002210A 0013B2B2)
crafting_cmd "setav $PLAYER 0x$REPAIR 50" "$LOG_DIR/repair50.log"
crafting_refuse_expect 00140A67 "a repair kit without materials" "${KIT_INPUTS[@]}" 00140A68
for form in 00031944 00031944 0013B2B1 0005B6D0 0002210A 0013B2B2; do
    crafting_cmd "inv.add 0x$form 1" "$LOG_DIR/add-$form.log" || crafting_fail "inv.add unavailable"
done
crafting_cmd "setav $PLAYER 0x$REPAIR 10" "$LOG_DIR/repair10.log"
crafting_refuse_expect 00140A67 "a repair kit at Repair 10" "${KIT_INPUTS[@]}" 00140A68
crafting_cmd "setav $PLAYER 0x$REPAIR 60" "$LOG_DIR/repair60.log"
crafting_make_expect 00140A67 "the repair kit" 00031944:-2 0013B2B1:-1 0005B6D0:-1 0002210A:-1 0013B2B2:-1 00140A68:1

# 1b. The bench's own script opens the category page (before the player leaves Goodsprings: the grid follows the camera).
crafting_cmd "script.activate 0x00171B9B" "$LOG_DIR/activate.log" || crafting_fail "script.activate unavailable"
sleep 3
crafting_cmd "ui.menus" "$LOG_DIR/menus.log" || crafting_fail "ui.menus unavailable"
crafting_expect "$LOG_DIR/menus.log" "RecipeMenu code=1077" "activating the workbench did not open the recipe page"
crafting_expect "$LOG_DIR/session.stderr" "ShowRecipeMenu 0013B2C1 opens the crafting page" "the workbench's script did not ask for its category"

# 2. The reloading bench: make a round, then break it down into all four outputs.
crafting_goto_bench 00171B9A
crafting_cmd "craft ${CRAFT_AT:+at $CRAFT_AT }list" "$LOG_DIR/reloading.log" || crafting_fail "craft unavailable"
crafting_expect "$LOG_DIR/reloading.log" "0017BA3E " "the reloading bench does not list Recipe127mm"
crafting_expect "$LOG_DIR/reloading.log" "0017BA3D " "the reloading bench does not list RecipeBreakdown127mm"
crafting_cmd "inv.add 0x00140AAA 1" "$LOG_DIR/add-primer.log"
crafting_cmd "inv.add 0x001429D3 1" "$LOG_DIR/add-case.log"
crafting_cmd "inv.add 0x00140AB2 12" "$LOG_DIR/add-powder.log"
crafting_cmd "inv.add 0x00140C2F 31" "$LOG_DIR/add-lead.log"
crafting_make_expect 0017BA3E "the 12.7mm round" 00140AAA:-1 001429D3:-1 00140AB2:-12 00140C2F:-31 001429CF:1
crafting_make_expect 0017BA3D "the 12.7mm breakdown" 001429CF:-1 001429D3:1 00140AB2:10 00140AAA:1 00140C2F:28

# 3. The campfire, gated on Survival.
crafting_goto_bench 000CDB95
crafting_cmd "craft ${CRAFT_AT:+at $CRAFT_AT }list" "$LOG_DIR/campfire.log" || crafting_fail "craft unavailable"
crafting_expect "$LOG_DIR/campfire.log" "001613CD " "the campfire does not list RecipeGeckoSteak"
crafting_cmd "inv.add 0x0011B9AE 1" "$LOG_DIR/add-meat.log"
crafting_cmd "setav $PLAYER 0x$SURVIVAL 25" "$LOG_DIR/survival.log"
crafting_make_expect 001613CD "the gecko steak" 0011B9AE:-1 000E2F65:1

crafting_pass "the workbench, reloading bench and campfire each listed their own category, refused without" \
    "skill or materials at no cost, exchanged the exact authored ledger (breakdown outputs included), and the workbench's own script opened its page."
