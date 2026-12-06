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
#   5. A second schematic item upgrades the note to `…Note10` (000C33B6), a third to `…Note20` (000C33B7).
#   6. Each tier's rifle arrives at `Repair / 100` times the tier's bonus: 0.1125, 0.150 and 0.1875 at the
#      new character's Repair 15 (the interim rule of corpus §4 only matters above 100%, #7661).
#   7. Each craft raises `Weapons Created` by one and gives no experience (CRFT-TXN-007).
#   8. A save and load restore the inventory, each rifle's condition, the stat and the learned note, and the
#      workbench still makes the weapon once (CRFT-SAVE-001).
#   9. The other six branches, each from its schematic item: the same four-component exchange, once, and the
#      stat; the repaired weapons arrive at 0.1125 (Repair 15 x the 0.75 base bonus), the Bottlecap Mine and the
#      Nuka Cocktail at full condition in the tier's count (1, 2, 3). The Fallout 3 achievement (40) is awarded by
#      the seventh branch's first weapon and not before (CRFT-TXN-007).
# The independently authored schematic extension (Q2) is an engine test: crafting/tests/plugin_fixtures/schematic_mod.rs.
set -euo pipefail
cd "$(dirname "${BASH_SOURCE[0]}")/../.."
source docs/smoke-tests/lib/crafting.sh

CRAFT_PHASE_LANDED=0
crafting_init crafting-fo3 19903
DATA="${BYROREDUX_FO3_DATA:-/mnt/data/SteamLibrary/steamapps/common/Fallout 3 goty/Data}"
crafting_require_data "$DATA" "Fallout3.esm" "Fallout - Meshes.bsa" "Fallout - Textures.bsa"
crafting_require_phase "Phase 2 (#7657)"

INPUTS=(0001B01F 00022112 00033BC6 00022113)
# `info` for the live-load module: its completion line is what the reload waits on.
CRAFT_RUST_LOG="warn,byroredux::save_io::live_load=info" crafting_boot --game fo3 --cell MegatonCratersideSupply
crafting_player
crafting_goto_bench 000BB001

# One press of the workbench's menu button, then every box it leaves is closed.
press_button() {
    crafting_cmd "script.activate 0x000BB001" "$LOG_DIR/activate-$1.log" || crafting_fail "script.activate unavailable"
    sleep 2
    crafting_cmd "ui.answer $2" "$LOG_DIR/answer-$1.log" || crafting_fail "ui.answer unavailable"
    crafting_expect "$LOG_DIR/answer-$1.log" "ui.answer: answered" "the workbench's menu did not appear"
    sleep 2
    local box
    for box in 1 2 3; do
        crafting_cmd "ui.answer 0" "$LOG_DIR/close-$1-$box.log" || crafting_fail "ui.answer unavailable"
        grep -Fq "ui.answer: answered" "$LOG_DIR/close-$1-$box.log" || break
        sleep 2
    done
}

press_railway() { press_button "$1" 5; }

counts() {
    local form
    for form in "${INPUTS[@]}" 00004348; do
        printf '%s ' "$(crafting_count "$form")"
    done
}

# The condition of each held copy of a form (the Railway Rifle by default), in inventory order.
conditions() {
    crafting_cmd "inventory.status 0x${1:-00004348}" "$LOG_DIR/copies.log" || crafting_fail "inventory.status unavailable"
    { grep -oE 'condition=[0-9.a-z]+' "$LOG_DIR/copies.log" || true; } | cut -d= -f2 | tr '\n' ' '
}

# The reward (corpus §6): the script's `Weapons Created` stat, and no experience.
rewards() {
    crafting_cmd "misc.stat Weapons_Created" "$LOG_DIR/stat.log" || crafting_fail "misc.stat unavailable"
    crafting_cmd "levelup" "$LOG_DIR/levelup.log" || crafting_fail "levelup unavailable"
    printf '%s %s' "$(grep -oE '= -?[0-9]+' "$LOG_DIR/stat.log" | head -1 | tr -dc '0-9-')" \
        "$(grep -oE 'xp=[0-9.]+' "$LOG_DIR/levelup.log" | head -1)"
}

# The whole ledger after a step: "<four inputs> <rifles>", the stat, and each rifle's condition.
expect_state() {
    local label="$1" got
    got="$(counts)"
    [[ "$got" == "$2 " ]] || crafting_fail "$label: inputs and rifles are '$got', expected '$2'"
    got="$(rewards)"
    [[ "$got" == "$3 xp=0" ]] || crafting_fail "$label: stat and experience are '$got', expected '$3 xp=0'"
    got="$(conditions)"
    [[ "$got" == "$4 " ]] || crafting_fail "$label: rifle conditions are '$got', expected '$4'"
}

has_note() {
    crafting_cmd "cond $PLAYER GetHasNote 0x$1" "$LOG_DIR/note-$1.log" || crafting_fail "cond unavailable"
    crafting_expect "$LOG_DIR/note-$1.log" "= 1" "$2"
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
    crafting_cmd "inv.add 0x$form 4" "$LOG_DIR/add-$form.log" || crafting_fail "inv.add unavailable"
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

# 5-7. A second and a third schematic upgrade the note, and each tier's rifle is better. Repair is
# actor value 39; the conditions below are pinned to it.
crafting_cmd "cond $PLAYER GetActorValue 39" "$LOG_DIR/repair.log" || crafting_fail "cond unavailable"
crafting_expect "$LOG_DIR/repair.log" "= 15" "the new character's Repair is not the 15 the conditions assume"
expect_state "the first craft" "3 3 3 3 1" 1 "0.113"

crafting_cmd "inv.add 0x000BAFFE 1" "$LOG_DIR/add-schematic-2.log" || crafting_fail "inv.add unavailable"
sleep 2
has_note 000C33B6 "a second schematic did not upgrade to SchematicsRailwayRifleNote10"
press_railway tier2
expect_state "the Note10 craft" "2 2 2 2 2" 2 "0.113 0.150"

crafting_cmd "inv.add 0x000BAFFE 1" "$LOG_DIR/add-schematic-3.log" || crafting_fail "inv.add unavailable"
sleep 2
has_note 000C33B7 "a third schematic did not upgrade to SchematicsRailwayRifleNote20"
press_railway tier3
expect_state "the Note20 craft" "1 1 1 1 3" 3 "0.113 0.150 0.188"

# 8. Save, craft once more, load: the later craft is undone and nothing else.
crafting_cmd "save 1" "$LOG_DIR/save.log" || crafting_fail "save unavailable"
crafting_expect "$LOG_DIR/save.log" "saved slot 1" "the save failed"
press_railway after-save
expect_state "the craft after the save" "0 0 0 0 4" 4 "0.113 0.150 0.188 0.188"

crafting_cmd "load 1" "$LOG_DIR/load.log" || crafting_fail "load unavailable"
crafting_expect "$LOG_DIR/load.log" "queued load of slot 1" "the load was refused"
crafting_wait_log "$LOG_DIR/session.stderr" 'save load: load complete'
sleep "${CRAFT_SETTLE_SECONDS:-10}"
crafting_player
expect_state "after the load" "1 1 1 1 3" 3 "0.113 0.150 0.188"
has_note 000C33B7 "the load lost SchematicsRailwayRifleNote20"
crafting_cmd "craft ${CRAFT_AT:+at $CRAFT_AT }list" "$LOG_DIR/list-loaded.log" || crafting_fail "craft unavailable"
crafting_expect "$LOG_DIR/list-loaded.log" "0001B01E:5" "the learned Railway Rifle is not listed after the load"
press_railway after-load
expect_state "the craft after the load" "0 0 0 0 4" 4 "0.113 0.150 0.188 0.188"

# 9. The other six branches. A schematic item teaches its note, the branch is listed, and a press with
# exactly one set of components makes the output once.
achievement() {
    crafting_cmd "achievement.has 40" "$LOG_DIR/achievement.log" || crafting_fail "achievement.has unavailable"
    grep -oE '= [01]' "$LOG_DIR/achievement.log" | head -1 | tr -dc '01'
}

learn() { # name button item note
    crafting_cmd "inv.add 0x$3 1" "$LOG_DIR/add-$1-item.log" || crafting_fail "inv.add unavailable"
    sleep 2
    has_note "$4" "the $1 schematic did not teach its note"
    crafting_cmd "craft ${CRAFT_AT:+at $CRAFT_AT }list" "$LOG_DIR/list-$1.log" || crafting_fail "craft unavailable"
    crafting_expect "$LOG_DIR/list-$1.log" "0001B01E:$2" "the learned $1 is not listed"
}

craft() { # name button output added conditions tag form:count...
    local name="$1" button="$2" output="$3" added="$4" want="$5" tag="$6" pair form cost got
    shift 6
    local -A had=()
    for pair in "$@"; do
        crafting_cmd "inv.add 0x${pair%%:*} ${pair#*:}" "$LOG_DIR/add-$tag-${pair%%:*}.log" || crafting_fail "inv.add unavailable"
        had["${pair%%:*}"]="$(crafting_count "${pair%%:*}")"
    done
    local made stat
    made="$(crafting_count "$output")"
    stat="$(rewards)"
    press_button "$tag" "$button"
    for pair in "$@"; do
        form="${pair%%:*}"
        cost="${pair#*:}"
        got="$(crafting_count "$form")"
        [[ "$got" -eq $((had[$form] - cost)) ]] || crafting_fail "$name ($tag): $form ${had[$form]} -> $got, expected $cost spent"
    done
    got="$(crafting_count "$output")"
    [[ "$got" -eq $((made + added)) ]] || crafting_fail "$name ($tag): $output $made -> $got, expected $added more"
    got="$(rewards)"
    [[ "$got" == "$((${stat%% *} + 1)) xp=0" ]] || crafting_fail "$name ($tag): stat and experience '$stat' -> '$got', expected one step and no experience"
    got="$(conditions "$output")"
    [[ "$got" == "$want " ]] || crafting_fail "$name ($tag): conditions are '$got', expected '$want'"
}

[[ "$(achievement)" == 0 ]] || crafting_fail "the achievement is awarded before any other weapon is made"
learn dart 2 000BAFFA 00033BC7
craft dart 2 0000432A 1 "0.113" dart 0002210E:1 0002210F:1 00022110:1 00022111:1
learn deathclaw 3 000BAFFC 00033BC8
craft deathclaw 3 0000432B 1 "0.113" deathclaw 0002210A:1 0002210B:1 0002210C:1 0002210D:1
learn rockit 6 000BAFFF 00033BCB
craft rockit 6 0000434B 1 "0.113" rockit 000220FF:1 00022100:1 00022101:1 00022102:1
learn shishkebab 7 000BB000 00033BCC
craft shishkebab 7 0000434E 1 "0.113" shishkebab 000220FB:1 000220FC:1 00025E03:1 000220FE:1

# The Bottlecap Mine and the Nuka Cocktail are always at full condition (a stack with no copy data is full),
# and the note's tier is the count.
learn mine 1 000BAFFB 00033BCE
craft mine 1 0000433A 1 "none" mine1 00022107:1 00022108:1 00022109:1 0000000F:10
crafting_cmd "inv.add 0x000BAFFB 1" "$LOG_DIR/add-mine-item-2.log" || crafting_fail "inv.add unavailable"
sleep 2
has_note 000C33AE "a second mine schematic did not upgrade its note"
craft mine 1 0000433A 2 "none" mine2 00022107:1 00022108:1 00022109:1 0000000F:10
crafting_cmd "inv.add 0x000BAFFB 1" "$LOG_DIR/add-mine-item-3.log" || crafting_fail "inv.add unavailable"
sleep 2
has_note 000C33AF "a third mine schematic did not upgrade its note"
craft mine 1 0000433A 3 "none" mine3 00022107:1 00022108:1 00022109:1 0000000F:10
[[ "$(achievement)" == 0 ]] || crafting_fail "the achievement is awarded with the Nuka Cocktail not yet made"

learn nuka 4 000BAFFD 00033BC9
craft nuka 4 00004342 1 "none" nuka1 000284F9:1 00022104:1 00022105:1 00022106:1
[[ "$(achievement)" == 1 ]] || crafting_fail "the seventh weapon did not award achievement 40"
crafting_cmd "inv.add 0x000BAFFD 1" "$LOG_DIR/add-nuka-item-2.log" || crafting_fail "inv.add unavailable"
sleep 2
has_note 000C33B4 "a second Nuka schematic did not upgrade its note"
craft nuka 4 00004342 2 "none" nuka2 000284F9:1 00022104:1 00022105:1 00022106:1
crafting_cmd "inv.add 0x000BAFFD 1" "$LOG_DIR/add-nuka-item-3.log" || crafting_fail "inv.add unavailable"
sleep 2
has_note 000C33B5 "a third Nuka schematic did not upgrade its note"
craft nuka 4 00004342 3 "none" nuka3 000284F9:1 00022104:1 00022105:1 00022106:1
[[ "$(rewards)" == "14 xp=0" ]] || crafting_fail "fourteen presses should make 14 stat steps: $(rewards)"

crafting_pass "the Railway Rifle's three tiers, a save and a load, then the other six schematics, each spent its" \
    "four components once for its weapon at the right condition and count, one stat step a press, achievement 40 with the seventh."
