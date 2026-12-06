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
#   1. Without a Railway Rifle note the branch is locked: `craft list` does not offer it.
#   2. Picking up `SchematicsRailwayRifleItem` (000BAFFE) runs its OnAdd: the item is removed and
#      `SchematicsRailwayRifleNote` (00033BCA) is added. `craft list` then offers it, blocked.
#   3. The workbench is made through its own menu (activate it, answer button 5). Without the
#      components the script reports them and nothing changes.
#   4. With them, the crafting transaction removes exactly those four and adds one `WeapRailwayRifle`
#      (00004348), once: the script's own RemoveItem / AddItem do not run for the branch (CRFT-DATA-007).
#      `craft make` refuses a schematic.
#   5. A second schematic item upgrades the note to `…Note10` (000C33B6).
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

# One press of the workbench's menu button for the Railway Rifle, then every box it leaves is closed.
press_railway() {
    crafting_cmd "script.activate 0x000BB001" "$LOG_DIR/activate-$1.log" || crafting_fail "script.activate unavailable"
    sleep 2
    crafting_cmd "ui.answer 5" "$LOG_DIR/answer-$1.log" || crafting_fail "ui.answer unavailable"
    crafting_expect "$LOG_DIR/answer-$1.log" "ui.answer: answered" "the workbench's menu did not appear"
    sleep 2
    local box
    for box in 1 2 3; do
        crafting_cmd "ui.answer 0" "$LOG_DIR/close-$1-$box.log" || crafting_fail "ui.answer unavailable"
        grep -Fq "ui.answer: answered" "$LOG_DIR/close-$1-$box.log" || break
        sleep 2
    done
}

counts() {
    local form
    for form in "${INPUTS[@]}" 00004348; do
        printf '%s ' "$(crafting_count "$form")"
    done
}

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
crafting_cmd "craft ${CRAFT_AT:+at $CRAFT_AT }list" "$LOG_DIR/list.log" || crafting_fail "craft unavailable"
crafting_expect "$LOG_DIR/list.log" "0001B01E:5" "the learned Railway Rifle is not listed"

# 3. Without the components the script reports them, and nothing changes.
before="$(counts)"
press_railway short
[[ "$(counts)" == "$before" ]] || crafting_fail "a short press changed the inventory: $before -> $(counts)"

# 4. With them: exact inputs, one rifle, once.
for form in "${INPUTS[@]}"; do
    crafting_cmd "inv.add 0x$form 2" "$LOG_DIR/add-$form.log" || crafting_fail "inv.add unavailable"
done
crafting_cmd "craft ${CRAFT_AT:+at $CRAFT_AT }make 0001B01E:5" "$LOG_DIR/make.log" || crafting_fail "craft unavailable"
crafting_expect "$LOG_DIR/make.log" "workbench's own menu" "craft make did not refuse a schematic"
read -r -a had <<<"$(counts)"
press_railway make
read -r -a has <<<"$(counts)"
for at in 0 1 2 3; do
    [[ "${has[$at]}" -eq $((had[at] - 1)) ]] || crafting_fail "input ${INPUTS[$at]}: ${had[$at]} -> ${has[$at]}, expected one spent"
done
[[ "${has[4]}" -eq $((had[4] + 1)) ]] || crafting_fail "Railway Rifles ${had[4]} -> ${has[4]}, expected one more"

# 5. A second schematic upgrades the note tier.
crafting_cmd "inv.add 0x000BAFFE 1" "$LOG_DIR/add-schematic-2.log" || crafting_fail "inv.add unavailable"
sleep 2
crafting_cmd "cond $PLAYER GetHasNote 0x000C33B6" "$LOG_DIR/note10.log" || crafting_fail "cond unavailable"
crafting_expect "$LOG_DIR/note10.log" "= 1" "a second schematic did not upgrade to SchematicsRailwayRifleNote10"

crafting_pass "the schematic taught and upgraded its note, and the workbench's own menu spent its four" \
    "components once and made one rifle through the crafting transaction."
