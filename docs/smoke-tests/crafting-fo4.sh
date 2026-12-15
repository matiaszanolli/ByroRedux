#!/usr/bin/env bash
# Crafting gate — Fallout 4 components and gear (crafting-support PRD §7.2 "FO4 components and gear",
# Phase 3, #7658).
#
# Route (pinned from Fallout4.esm; docs/engine/crafting-corpus.md §5, `crafting-census.py fo4-pins`):
#   RailroadHQ01 places a cooking stove (`WorkbenchCookingStove`, ref 00070038), a weapons workbench
#   (`workbenchWeaponsB`, ref 001AB76D) and an armor workbench (`WorkbenchArmorA`, ref 001A0BE0).
#
# Expected outcomes (the recipes' COBJ data; the modification link is corpus §5):
#   1. Stove: `co_food_VegetableStarch` (000657FD) turns 3 Tato, 3 Corn, 3 Mutfruit and 1 WaterPurified
#      into the authored count (1) of VegetableStarch (000657FE), raises `Food Cooked` once and awards XP:
#      the ingredients are worth 83, which puts the cooking settings' amount at their cap of 10 (corpus §6,
#      #7761; the community table lists this craft at 10 for Intelligence 1), scaled as a script's reward is,
#      by 1 + 0.03 x the player's current Intelligence (fXPModBase, fXPModMult) and rounded. The gate raises
#      Intelligence to 10 first (a factor of 1.3, so 13 XP), since at Intelligence 1 the factor rounds away.
#   2. Weapons workbench, a held 10mm pistol (00004822): `co_mod_10mm_Receiver_MoreDamage1` (0014FC8F, no
#      perk) is offered for the selected copy and spends 6 steel, 4 screws, 3 oil, 3 adhesive, 4 gears.
#      The 10mm is equipped first: the receiver raises its equipped damage by a quarter.
#      Both modifications raise `Weapons Improved` and `Armor Improved` once each and award no XP (corpus §6, #7761).
#   3. Armor workbench, a held leather chest piece (Armor_Leather_Torso 0007B9C6):
#      `co_mod_armor_Leather_Lining_Torso_Lighter` (00194436, no perk) spends 4 cork, 3 adhesive,
#      3 rubber, 4 fiberglass, and the copy weighs two fifths less.
#   Components are given as their loose scrap items (CMPO "Scrap Item": c_Steel_scrap 000731A4 and kin).
#   4. Ledger (interim rule §6.1, #7664): a second 10mm takes the same receiver one steel short; a Tin Can is
#      broken down for it and the surplus steel returns loose.
#   5. Save and load: the installed modifications (`inv.mods`), the equipped damage and the lined copy's
#      weight survive unchanged.
# Armed: Phase 3 landed (#7658).
set -euo pipefail
cd "$(dirname "${BASH_SOURCE[0]}")/../.."
source docs/smoke-tests/lib/crafting.sh

CRAFT_PHASE_LANDED=1
crafting_init crafting-fo4 19904
DATA="${BYROREDUX_FO4_DATA:-/mnt/data/SteamLibrary/steamapps/common/Fallout 4/Data}"
crafting_require_data "$DATA" "Fallout4.esm" "Fallout4 - Meshes.ba2" "Fallout4 - Textures1.ba2"
crafting_require_phase "Phase 3 (#7658)"

# `info` for the live-load module: its completion line is what the reload waits on.
CRAFT_RUST_LOG="warn,byroredux::save_io::live_load=info" crafting_boot --game fo4 --cell RailroadHQ01
crafting_player

give() { crafting_cmd "inv.add 0x$1 $2" "$LOG_DIR/add-$1.log" || crafting_fail "inv.add unavailable"; }

# 1. The stove: the authored output count.
# Intelligence 10 (AVIF 0x2C6) first, so the experience below shows the factor: at the default 1 it rounds away.
crafting_cmd "setav $PLAYER 0x2C6 10" "$LOG_DIR/setav-intelligence.log" || crafting_fail "setav unavailable"
crafting_goto_bench 00070038
give 0009DCC4 3; give 000330F8 3; give 00033102 3; give 000366C0 1
crafting_cmd "craft ${CRAFT_AT:+at $CRAFT_AT }list" "$LOG_DIR/stove.log" || crafting_fail "craft unavailable"
crafting_expect "$LOG_DIR/stove.log" "000657FD " "the stove does not list co_food_VegetableStarch"
crafting_make_expect 000657FD "the vegetable starch" 0009DCC4:-3 000330F8:-3 00033102:-3 000366C0:-1 000657FE:1
crafting_cmd "misc.stat Food_Cooked" "$LOG_DIR/stat-food.log" || crafting_fail "misc.stat unavailable"
crafting_expect "$LOG_DIR/stat-food.log" "Food Cooked = 1" "the stove craft did not raise Food Cooked once"
# The experience reaches the player through the engine's XP queue, so it shows within a frame or two. The amount is
# the stove's 10 scaled by the player's Intelligence (AVIF 0x2C6), read live: the same arithmetic, in the same
# rounding, the engine applies to a script's reward. A result on a half is refused, since the engine rounds in single
# precision and this script does not.
crafting_cmd "cond $PLAYER GetActorValue 0x2C6" "$LOG_DIR/intelligence.log" || crafting_fail "cond unavailable"
INTELLIGENCE="$(sed -nE 's/.* on entity [0-9]+ = (-?[0-9.]+).*/\1/p' "$LOG_DIR/intelligence.log" | head -1)"
[[ -n "$INTELLIGENCE" ]] || crafting_fail "the player's Intelligence was unreadable: $(sed -n '1,6p' "$LOG_DIR/intelligence.log")"
awk -v i="$INTELLIGENCE" 'BEGIN { exit !(i >= 10) }' \
    || crafting_fail "Intelligence reads $INTELLIGENCE after setav raised it to 10: $(sed -n '1,6p' "$LOG_DIR/setav-intelligence.log")"
STOVE_XP="$(awk -v i="$INTELLIGENCE" 'BEGIN { x = 10 * (1 + 0.03 * i); f = x - int(x); if (f > 0.4999 && f < 0.5001) { print "half"; exit } printf "%d", x + 0.5 }')"
[[ "$STOVE_XP" != half ]] || crafting_fail "Intelligence $INTELLIGENCE puts the modified amount on a half, which this gate cannot round the engine's way"
echo "crafting-fo4: Intelligence $INTELLIGENCE -> the stove craft awards $STOVE_XP XP"
sleep 1
crafting_cmd "levelup" "$LOG_DIR/xp-stove.log" || crafting_fail "levelup unavailable"
crafting_expect "$LOG_DIR/xp-stove.log" " xp=$STOVE_XP " "the stove craft did not award its $STOVE_XP XP (Intelligence $INTELLIGENCE)"

# 2. The weapons workbench: a receiver on the held 10mm.
crafting_goto_bench 001AB76D
give 00004822 1
give 000731A4 6; give 00069081 4; give 001BF732 3; give 001BF72E 3; give 0006907E 4
# The 10mm is in hand before the receiver goes on, so its equipped damage is read before and after
# (CRFT-TXN-006): the receiver authors one Attack Damage MUL+ADD row of 0.25 (corpus §6, #7788).
crafting_cmd "inv.equip 0x00004822" "$LOG_DIR/equip.log" || crafting_fail "inv.equip unavailable"
sleep 2
equipped_damage() {
    crafting_cmd "inventory.status" "$1" || crafting_fail "inventory.status unavailable"
    sed -n 's/.*equipped_weapon=0x00004822 .* damage=\([0-9.]*\) .*/\1/p' "$1" | head -1
}
DAMAGE_BEFORE="$(equipped_damage "$LOG_DIR/damage-before.log")"
[ -n "$DAMAGE_BEFORE" ] || crafting_fail "the 10mm is not the equipped weapon"
crafting_cmd "craft ${CRAFT_AT:+at $CRAFT_AT }list" "$LOG_DIR/weapons.log" || crafting_fail "craft unavailable"
crafting_expect "$LOG_DIR/weapons.log" "0014FC8F " "the weapons workbench does not offer the 10mm receiver"
CRAFT_DONE=Installed crafting_make_expect 0014FC8F "the 10mm receiver" 000731A4:-6 00069081:-4 001BF732:-3 001BF72E:-3 0006907E:-4 00004822:0
crafting_cmd "inv.mods" "$LOG_DIR/mods-weapon.log" || crafting_fail "inv.mods unavailable"
crafting_expect "$LOG_DIR/mods-weapon.log" "00004822 x1 mods" "the 10mm does not carry the installed receiver"
DAMAGE_AFTER="$(equipped_damage "$LOG_DIR/damage-after.log")"
awk -v before="$DAMAGE_BEFORE" -v after="$DAMAGE_AFTER" 'BEGIN { d = after - before * 1.25; exit !(after > before && d < 0.1 && d > -0.1) }' \
    || crafting_fail "the equipped 10mm's damage went from $DAMAGE_BEFORE to ${DAMAGE_AFTER:-nothing}, not up a quarter"
echo "crafting-fo4: equipped 10mm damage $DAMAGE_BEFORE -> $DAMAGE_AFTER"
crafting_cmd "misc.stat Weapons_Improved" "$LOG_DIR/stat-weapons.log" || crafting_fail "misc.stat unavailable"
crafting_expect "$LOG_DIR/stat-weapons.log" "Weapons Improved = 1" "the receiver did not raise Weapons Improved once"

# 3. The armor workbench: a lining on the held leather chest piece.
crafting_goto_bench 001A0BE0
give 0007B9C6 1
give 000AEC60 4; give 001BF72E 3; give 00106D98 3; give 000AEC61 4
# The lining authors one armor Weight MUL+ADD row of -0.40, so the copy's weight is read before and after.
copy_weight() {
    crafting_cmd "inventory.status 0x0007B9C6" "$1" || crafting_fail "inventory.status unavailable"
    sed -n 's/.*copy form=0007B9C6 .* weight=\([0-9.]*\).*/\1/p' "$1" | head -1
}
WEIGHT_BEFORE="$(copy_weight "$LOG_DIR/weight-before.log")"
[ -n "$WEIGHT_BEFORE" ] || crafting_fail "the leather chest piece has no weight line"
crafting_cmd "craft ${CRAFT_AT:+at $CRAFT_AT }list" "$LOG_DIR/armor.log" || crafting_fail "craft unavailable"
crafting_expect "$LOG_DIR/armor.log" "00194436 " "the armor workbench does not offer the leather lining"
CRAFT_DONE=Installed crafting_make_expect 00194436 "the leather lining" 000AEC60:-4 001BF72E:-3 00106D98:-3 000AEC61:-4 0007B9C6:0
crafting_cmd "inv.mods" "$LOG_DIR/mods-armor.log" || crafting_fail "inv.mods unavailable"
crafting_expect "$LOG_DIR/mods-armor.log" "0007B9C6 x1 mods" "the leather chest piece does not carry the installed lining"
WEIGHT_AFTER="$(copy_weight "$LOG_DIR/weight-after.log")"
awk -v before="$WEIGHT_BEFORE" -v after="$WEIGHT_AFTER" 'BEGIN { d = after - before * 0.6; exit !(before > 0 && after < before && d < 0.05 && d > -0.05) }' \
    || crafting_fail "the leather chest piece's weight went from $WEIGHT_BEFORE to ${WEIGHT_AFTER:-nothing}, not down two fifths"
echo "crafting-fo4: leather chest piece weight $WEIGHT_BEFORE -> $WEIGHT_AFTER"
crafting_cmd "misc.stat Armor_Improved" "$LOG_DIR/stat-armor.log" || crafting_fail "misc.stat unavailable"
crafting_expect "$LOG_DIR/stat-armor.log" "Armor Improved = 1" "the lining did not raise Armor Improved once"

# The two modifications of steps 2 and 3 award no experience: the stove's $STOVE_XP stands.
crafting_cmd "levelup" "$LOG_DIR/xp-mods.log" || crafting_fail "levelup unavailable"
crafting_expect "$LOG_DIR/xp-mods.log" " xp=$STOVE_XP " "a modification changed the player's experience"

# 4. The ledger (CRFT-TXN-005, interim rule §6.1): a second plain 10mm takes the same receiver with one steel
# short; a Tin Can (two steel when broken down, 0001F90A) covers it, and the steel it gives beyond the need
# returns loose: five steel are paid, one comes back (net -4), the can is gone.
crafting_goto_bench 001AB76D
give 00004822 1; give 0001F90A 1
give 000731A4 5; give 00069081 4; give 001BF732 3; give 001BF72E 3; give 0006907E 4
CRAFT_DONE=Installed crafting_make_expect 0014FC8F "the second 10mm's receiver" 000731A4:-4 0001F90A:-1 00069081:-4 001BF732:-3 001BF72E:-3 0006907E:-4

# 5. A save and a load keep each copy's installed modification.
crafting_cmd "inv.mods" "$LOG_DIR/mods-before.log" || crafting_fail "inv.mods unavailable"
crafting_cmd "save 1" "$LOG_DIR/save.log" || crafting_fail "save unavailable"
crafting_expect "$LOG_DIR/save.log" "saved slot 1" "the save failed"
crafting_cmd "load 1" "$LOG_DIR/load.log" || crafting_fail "load unavailable"
crafting_expect "$LOG_DIR/load.log" "queued load of slot 1" "the load was refused"
crafting_wait_log "$LOG_DIR/session.stderr" 'save load: load complete'
sleep "${CRAFT_SETTLE_SECONDS:-10}"
crafting_player
crafting_cmd "inv.mods" "$LOG_DIR/mods-after.log" || crafting_fail "inv.mods unavailable"
crafting_expect "$LOG_DIR/mods-after.log" "00004822 x1 mods" "the load lost the 10mm's receiver"
crafting_expect "$LOG_DIR/mods-after.log" "0007B9C6 x1 mods" "the load lost the leather chest piece's lining"
diff <(grep "mods \[" "$LOG_DIR/mods-before.log") <(grep "mods \[" "$LOG_DIR/mods-after.log") > /dev/null \
    || crafting_fail "the installed modifications changed across the save and load"
DAMAGE_LOADED="$(equipped_damage "$LOG_DIR/damage-loaded.log")"
[ "$DAMAGE_LOADED" = "$DAMAGE_AFTER" ] \
    || crafting_fail "the equipped 10mm's damage is ${DAMAGE_LOADED:-missing} after the load, $DAMAGE_AFTER before it"
WEIGHT_LOADED="$(copy_weight "$LOG_DIR/weight-loaded.log")"
[ "$WEIGHT_LOADED" = "$WEIGHT_AFTER" ] \
    || crafting_fail "the leather chest piece weighs ${WEIGHT_LOADED:-nothing} after the load, $WEIGHT_AFTER before it"

crafting_pass "the stove made its authored count, the selected 10mm and leather chest piece took their" \
    "modifications for the exact component cost, a junk shortfall was broken down with its surplus" \
    "returned, and a save and load kept them."
