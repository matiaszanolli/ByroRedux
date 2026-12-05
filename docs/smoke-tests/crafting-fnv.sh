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
#   4. Dead Money (a second boot with `DeadMoney.esm`): the vending machine in `NVDLC01Lobby` (ref 010139E6)
#      opens its own category `NVDLC01VendingMachineRecipes` (010103A0). `RecipeNVDLC01VendingWeaponRepairKit`
#      (010103A4) is hidden until the player holds its code note (01011B30, `GetHasNote`), refuses 19 Sierra Madre
#      chips and turns 20 (01011236) into 1 NVRepairKit; its script opens the page (second activation: the first only
#      shows the machine's message).
# Armed by Phase 1 slice 2b (#7656). A mod's own bench is `crafting-mods.sh`'s.
set -euo pipefail
cd "$(dirname "${BASH_SOURCE[0]}")/../.."
source docs/smoke-tests/lib/crafting.sh

CRAFT_PHASE_LANDED=1
crafting_init crafting-fnv 19902
DATA="${BYROREDUX_FNV_DATA:-/mnt/data/SteamLibrary/steamapps/common/Fallout New Vegas/Data}"
crafting_require_data "$DATA" "FalloutNV.esm" "Fallout - Meshes.bsa" "Fallout - Textures.bsa" \
    "DeadMoney.esm" "DeadMoney - Main.bsa"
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
crafting_expect "$LOG_DIR/menus.log" 'surface=menuxml menus\\recipe_menu.xml' "the recipe page fell back from the installed menu document"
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

# 4. Dead Money's vending machine: its own category through the same door and the same transaction.
if grep -Fq 'panicked' "$LOG_DIR/session.stderr"; then
    crafting_fail "the engine panicked at Goodsprings: $(grep -F 'panicked' "$LOG_DIR/session.stderr" | head -1)"
fi
goodsprings_logs="$LOG_DIR"
crafting_stop
CRAFT_RUST_LOG="warn,byroredux::systems::script_requests=info" crafting_boot --game fnv \
    --master "$DATA/FalloutNV.esm" --esm "$DATA/DeadMoney.esm" --bsa "$DATA/DeadMoney - Main.bsa" --cell NVDLC01Lobby
crafting_player
crafting_goto_bench 010139E6
CHIP=01011236
crafting_cmd "inv.add 0x$CHIP 19" "$LOG_DIR/add-chips.log" || crafting_fail "inv.add unavailable"
crafting_cmd "craft at $CRAFT_AT list" "$LOG_DIR/vending-locked.log" || crafting_fail "craft unavailable"
if grep -Eq '^010103A4 ' "$LOG_DIR/vending-locked.log"; then
    crafting_fail "the repair kit is offered without its code"
fi
crafting_cmd "obscript.cmd none 117c r:01011B30" "$LOG_DIR/note.log" || crafting_fail "obscript.cmd unavailable"
crafting_cmd "craft at $CRAFT_AT list" "$LOG_DIR/vending.log" || crafting_fail "craft unavailable"
crafting_expect "$LOG_DIR/vending.log" "010103A4 " "the vending machine does not list its repair kit with the code held"
if grep -Eq '^(00140A67|0017BA3E|001613CD) ' "$LOG_DIR/vending.log"; then
    crafting_fail "the vending machine lists another station's category"
fi
crafting_refuse_expect 010103A4 "a repair kit for 19 chips" "$CHIP" 00140A68
crafting_cmd "inv.add 0x$CHIP 1" "$LOG_DIR/add-chip.log" || crafting_fail "inv.add unavailable"
crafting_make_expect 010103A4 "the vending repair kit" "$CHIP":-20 00140A68:1
# Entering the Sierra Madre owes the player level-ups, and each of those menus pauses scripts: close them
# until the menu list holds none.
dismiss_level_ups() {
    local attempt
    for attempt in {1..20}; do
        crafting_cmd "ui.menus" "$LOG_DIR/menus-level.log" || crafting_fail "ui.menus unavailable"
        grep -Fq "LevelUpMenu" "$LOG_DIR/menus-level.log" || return 0
        crafting_cmd "ui.close LevelUpMenu cancel" "$LOG_DIR/close-level.log" || crafting_fail "ui.close unavailable"
        sleep 2
    done
    crafting_fail "a level-up menu is still open after 20 closes"
}
dismiss_level_ups
crafting_cmd "script.activate 0x010139E6" "$LOG_DIR/activate-first.log" || crafting_fail "script.activate unavailable"
sleep 3
# The first machine used says what it is first (`NVDLC01VendingMachineMsg`) and the script waits for its button
# with `GetButtonPressed`. The engine does not hand a `ShowMessage` record's button to ObScript, so that first use
# goes no further; the next activation takes the script's other branch, straight to the menu.
crafting_cmd "ui.answer 0" "$LOG_DIR/answer-vending.log" || crafting_fail "ui.answer unavailable"
crafting_expect "$LOG_DIR/answer-vending.log" "ui.answer: answered" "the vending machine's first-use message did not appear"
sleep 2
dismiss_level_ups
crafting_cmd "script.activate 0x010139E6" "$LOG_DIR/activate-vending.log" || crafting_fail "script.activate unavailable"
sleep 3
crafting_cmd "ui.menus" "$LOG_DIR/menus-vending.log" || crafting_fail "ui.menus unavailable"
crafting_expect "$LOG_DIR/menus-vending.log" "RecipeMenu code=1077" "activating the vending machine did not open the recipe page"
crafting_expect "$LOG_DIR/menus-vending.log" 'surface=menuxml menus\\recipe_menu.xml' "the vending machine page fell back from the installed menu document"
crafting_expect "$LOG_DIR/session.stderr" "ShowRecipeMenu 010103A0 opens the crafting page" "the machine's script did not ask for its category"

echo "smoke[$GATE]: Goodsprings artifacts: $goodsprings_logs"
crafting_pass "the workbench, reloading bench and campfire each listed their own category, refused without" \
    "skill or materials at no cost, exchanged the exact authored ledger (breakdown outputs included), the workbench's own script opened its page," \
    "and Dead Money's vending machine did the same for its own category behind its code note."
