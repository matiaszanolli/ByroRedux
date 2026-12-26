#!/usr/bin/env bash
# Crafting gate — Starfield workbench and research (crafting-support PRD §7.2 "Starfield workbench and
# research", Phase 4, #7659).
#
# Route (pinned from Starfield.esm; docs/engine/crafting-corpus.md §5, `crafting-census.py starfield-pins`):
#   POI064RedDevilHq01 (cell 0028DC4A) loads with the current bring-up (`--game starfield --cell`, 143 709
#   entities, 2026-12-01). It places a research bench (`WorkbenchResearch`, ref 000E2243), an industrial
#   workbench (`WorkbenchIndustrial`, ref 00084D79) and an armor workbench (`WorkbenchArmor`, ref 00094957).
#   The walkable Cydonia cell places none of them.
#
# Expected outcomes (the recipes' COBJ / RSPJ data):
#   1. Industrial workbench: `co_mfg_Tier01_AdaptiveFrame` (002457C1) turns 1 ResInorgCommonIron (000057C7)
#      and 1 ResInorgCommonAluminum (000057D6) into 1 Mfg_Tier01_AdaptiveFrame (00246B6A); a batch of N
#      spends N times the cost (`craft make <recipe> count N`).
#   2. Research bench: `Ammunition 1` (RSPJ 002C0D72) takes a partial contribution, completes and leaves
#      the list; its follow-on stops waiting for it.
#   3. Armor workbench: before `Equipment_Research_Backpack_01` (RSPJ 000C11A5) completes,
#      `co_mod_Backpack_Slot02_Medic` (001CB593) is not offered; `0007D4E9` installs on one held
#      `Spacesuit_Miner_Backpack` (002EDF1F).
# Not yet covered: completing that project (it needs a perk rank no console command grants) and the
# modification surviving a save/load.
set -euo pipefail
cd "$(dirname "${BASH_SOURCE[0]}")/../.."
source docs/smoke-tests/lib/crafting.sh

CRAFT_PHASE_LANDED=0
crafting_init crafting-starfield 19905
DATA="${BYROREDUX_STARFIELD_DATA:-/mnt/data/SteamLibrary/steamapps/common/Starfield/Data}"
crafting_require_data "$DATA" "Starfield.esm" "Starfield - Meshes01.ba2" "Starfield - Textures01.ba2"
crafting_require_phase "Phase 4 (#7659)"

crafting_boot --game starfield --cell POI064RedDevilHq01
crafting_player

# 1. The industrial workbench: the validated cost.
crafting_goto_bench 00084D79
crafting_cmd "inv.add 0x000057C7 1" "$LOG_DIR/add-iron.log" || crafting_fail "inv.add unavailable"
crafting_cmd "inv.add 0x000057D6 1" "$LOG_DIR/add-aluminum.log" || crafting_fail "inv.add unavailable"
crafting_cmd "craft ${CRAFT_AT:+at $CRAFT_AT }list" "$LOG_DIR/industrial.log" || crafting_fail "craft unavailable"
crafting_expect "$LOG_DIR/industrial.log" "002457C1 " "the industrial workbench does not list co_mfg_Tier01_AdaptiveFrame"
crafting_make_expect 002457C1 "the adaptive frame" 000057C7:-1 000057D6:-1 00246B6A:1
crafting_cmd "inv.add 0x000057C7 3" "$LOG_DIR/add-iron-batch.log" || crafting_fail "inv.add unavailable"
crafting_cmd "inv.add 0x000057D6 3" "$LOG_DIR/add-aluminum-batch.log" || crafting_fail "inv.add unavailable"
crafting_make_expect "002457C1 count 3" "a batch of three frames" 000057C7:-3 000057D6:-3 00246B6A:3

# 2. Research: a partial contribution, then completion, which opens the follow-on project. Ammunition 1
#    (RSPJ 002C0D72) needs no perk; it asks for 7 of 000057CF, 7 of 000057C1 and 5 of 002BC040.
crafting_goto_bench 000E2243
crafting_add() {
    crafting_cmd "inv.add 0x$1 $2" "$LOG_DIR/add-$1.log" || crafting_fail "inv.add unavailable"
}
crafting_add 000057CF 3
crafting_add 000057C1 7
crafting_add 002BC040 5
CRAFT_DONE="Contributed to" crafting_make_expect 002C0D72 "a partial contribution" 000057CF:-3 000057C1:-7 002BC040:-5
crafting_add 000057CF 6
CRAFT_DONE="Completed research" crafting_make_expect 002C0D72 "the completing contribution" 000057CF:-4
crafting_cmd "craft ${CRAFT_AT:+at $CRAFT_AT }list" "$LOG_DIR/research.log" || crafting_fail "craft unavailable"
if grep -Eq '002C0D72 |requires Ammunition 1 first' "$LOG_DIR/research.log"; then
    crafting_fail "Ammunition 1 is still listed, or its follow-on still waits for it"
fi

# 3. Armor workbench: modifications for the held backpack. The research-gated one is not offered; another
#    installs on one of the two copies and spends its material.
crafting_add 002EDF1F 2
crafting_goto_bench 00094957
crafting_cmd "craft ${CRAFT_AT:+at $CRAFT_AT }list" "$LOG_DIR/armor.log" || crafting_fail "craft unavailable"
crafting_expect "$LOG_DIR/armor.log" "0007D4E9 " "the armor workbench does not offer a modification for the backpack"
if grep -Eq '^001CB593 ' "$LOG_DIR/armor.log"; then
    crafting_fail "co_mod_Backpack_Slot02_Medic is offered before its research: $(sed -n '1,12p' "$LOG_DIR/armor.log")"
fi
crafting_add 000057D6 1
crafting_add 0007782D 1
CRAFT_DONE="Installed" crafting_make_expect 0007D4E9 "a backpack modification" 000057D6:-1 0007782D:-1 002EDF1F:0

crafting_pass "the industrial workbench spent the validated cost, research completed and opened its" \
    "follow-on, and a backpack took a modification while the research-gated one stayed locked."
