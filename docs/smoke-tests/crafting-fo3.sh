#!/usr/bin/env bash
# Crafting gate — Fallout 3 schematics (crafting-support PRD §7.2 "FO3 schematics", Phase 2, #7657).
#
# Route (pinned from Fallout3.esm GOTY; docs/engine/crafting-corpus.md §4, `crafting-census.py fo3-pins`):
#   MegatonCratersideSupply (Moira's shop, the FO3 fixture's town) places the schematic workbench, base
#   `WorkBench` (script `SchematicsWorkbenchScript` 0001B01E), ref 000BB001 at (833, 337, -48).
#   The Railway Rifle branch (button 5) gates on any of its three notes and counts Crutch 0001B01F,
#   SteamGaugeAssembly 00022112, FissionBattery 00033BC6 and PressureCooker 00022113, one each.
#
# Expected outcomes (the script text, corpus §4):
#   1. Without a Railway Rifle note the branch is not offered (the script shows the generic failure).
#   2. Picking up `SchematicsRailwayRifleItem` (000BAFFE) runs its OnAdd: the item is removed and
#      `SchematicsRailwayRifleNote` (00033BCA) is added.
#   3. With the note and the four components, the translated branch removes exactly those four and adds one
#      `WeapRailwayRifle` (00004348) at `Repair / 100` condition (clamped to 100%, design §6, #7661), once:
#      the script's own RemoveItem / AddItem do not run a second time for the branch.
#   4. A second schematic item upgrades the note to `…Note10` (000C33B6), bonus 1.
# Phase 2 also routes the save/reload of the learned note and the created weapon's condition, and the
# independently authored schematic extension (Q2); those steps join this gate with that phase.
set -euo pipefail
cd "$(dirname "${BASH_SOURCE[0]}")/../.."
source docs/smoke-tests/lib/crafting.sh

CRAFT_PHASE_LANDED=0
crafting_init crafting-fo3 19903
DATA="${BYROREDUX_FO3_DATA:-/mnt/data/SteamLibrary/steamapps/common/Fallout 3 goty/Data}"
crafting_require_data "$DATA" "Fallout3.esm" "Fallout - Meshes.bsa" "Fallout - Textures.bsa"
crafting_require_phase "Phase 2 (#7657)"

INPUTS=(0001B01F 00022112 00033BC6 00022113)
crafting_boot --game fo3 --cell MegatonCratersideSupply
crafting_player
crafting_goto_bench 000BB001

# 1. No note: nothing for the Railway Rifle.
crafting_cmd "craft ${CRAFT_AT:+at $CRAFT_AT }list" "$LOG_DIR/no-note.log" || crafting_fail "craft unavailable"
if grep -Fq "Railway Rifle" "$LOG_DIR/no-note.log"; then
    crafting_fail "the Railway Rifle is offered without its note: $(sed -n '1,12p' "$LOG_DIR/no-note.log")"
fi

# 2. Acquisition: the schematic item becomes the base note.
crafting_cmd "inv.add 0x000BAFFE 1" "$LOG_DIR/add-schematic.log" || crafting_fail "inv.add unavailable"
sleep 2
[[ "$(crafting_count 000BAFFE)" -eq 0 ]] || crafting_fail "the schematic item stayed in the inventory"
crafting_cmd "cond $PLAYER GetHasNote 0x00033BCA" "$LOG_DIR/note.log" || crafting_fail "cond unavailable"
crafting_expect "$LOG_DIR/note.log" "= 1" "picking up the schematic did not teach SchematicsRailwayRifleNote"

# 3. The branch as a recipe: exact inputs, one rifle.
crafting_cmd "craft ${CRAFT_AT:+at $CRAFT_AT }list" "$LOG_DIR/list.log" || crafting_fail "craft unavailable"
RECIPE="$(crafting_recipe_id "$LOG_DIR/list.log" "Railway Rifle")"
crafting_refuse_expect "$RECIPE" "the Railway Rifle without components" "${INPUTS[@]}" 00004348
for form in "${INPUTS[@]}"; do
    crafting_cmd "inv.add 0x$form 1" "$LOG_DIR/add-$form.log" || crafting_fail "inv.add unavailable"
done
crafting_make_expect "$RECIPE" "the Railway Rifle" 0001B01F:-1 00022112:-1 00033BC6:-1 00022113:-1 00004348:1

# 4. A second schematic upgrades the note tier.
crafting_cmd "inv.add 0x000BAFFE 1" "$LOG_DIR/add-schematic-2.log" || crafting_fail "inv.add unavailable"
sleep 2
crafting_cmd "cond $PLAYER GetHasNote 0x000C33B6" "$LOG_DIR/note10.log" || crafting_fail "cond unavailable"
crafting_expect "$LOG_DIR/note10.log" "= 1" "a second schematic did not upgrade to SchematicsRailwayRifleNote10"

crafting_pass "the schematic taught and upgraded its note, and the Railway Rifle branch spent its four" \
    "components once and made one rifle through the crafting transaction."
