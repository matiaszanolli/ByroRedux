#!/usr/bin/env bash
# Open Oblivion's installed inventory, container and quantity documents in Xvfb.
# The Summitmist Manor cupboard has two Ale and eight Mead in Oblivion.esm.
set -euo pipefail

script="$(realpath "${BASH_SOURCE[0]}")"
dir="$(dirname "$script")"
bin="$dir/../../target/debug"
data="${BYROREDUX_OBLIVION_DATA:-/mnt/data/SteamLibrary/steamapps/common/Oblivion/Data}"
for file in Oblivion.esm 'Oblivion - Misc.bsa' 'Oblivion - Meshes.bsa' 'Oblivion - Textures - Compressed.bsa'; do
    if [[ ! -f "$data/$file" ]]; then
        echo "smoke[m48-oblivion-loot]: SKIP -- missing $data/$file"
        exit 77
    fi
done
# Only after the data check: a dataless host SKIPs (77) whether or not it has xvfb-run (#7554).
if [[ "${BYRO_SMOKE_OBLIVION_LOOT_X11:-}" != 1 ]]; then
    exec env -u WAYLAND_DISPLAY -u WAYLAND_SOCKET -u XDG_SESSION_TYPE BYRO_SMOKE_OBLIVION_LOOT_X11=1 \
        xvfb-run -a -s '-screen 0 1600x900x24' bash "$script"
fi
data="$(cd "$data" && pwd)"
[[ -x "$bin/byroredux" && -x "$bin/byro-dbg" ]] || { echo "Run cargo build before this smoke test." >&2; exit 1; }

out="$(mktemp -d)"
export BYROREDUX_SETTINGS_PATH="$out/settings.toml" BYROREDUX_SAVE_DIR="$out/saves"
export BYRO_DEBUG_PORT="${BYRO_DEBUG_PORT:-9926}" BYRO_DEBUG_SERVER=1
if ss -ltn "sport = :$BYRO_DEBUG_PORT" | grep -q LISTEN; then
    echo "smoke[m48-oblivion-loot]: FAIL -- port $BYRO_DEBUG_PORT already occupied; refusing to attach to another session" >&2
    exit 1
fi
cd "$out"
"$bin/byroredux" --esm "$data/Oblivion.esm" --cell SkingradSummitmistManorBasement \
    --bsa "$data/Oblivion - Meshes.bsa" --textures-bsa "$data/Oblivion - Textures - Compressed.bsa" \
    --player --hud --bench-frames 3 --bench-hold > engine.log 2>&1 &
engine=$!
cleanup() {
    local result=$?
    kill "$engine" 2>/dev/null || true
    wait "$engine" 2>/dev/null || true
    if (( result != 0 )) || [[ "${BYRO_SMOKE_KEEP:-0}" == 1 ]]; then
        echo "Artifacts in $out"
    else
        rm -rf "$out"
    fi
}
trap cleanup EXIT

dbg() { timeout 15 "$bin/byro-dbg" <<< "$1"; }
wait_for() {
    local command=$1 pattern=$2 output=$3
    for _ in {1..60}; do
        kill -0 "$engine" || return 1
        dbg "$command" > "$output" 2>&1 || true
        if grep -Eqi "$pattern" "$output"; then return 0; fi
        sleep 0.25
    done
    cat "$output" >&2
    echo "Missing $pattern" >&2
    return 1
}
keys() { python3 "$dir/lib/x11_keys.py" "$window" "$@"; }
open_cupboard() {
    dbg 'script.activate 0x00028DAA'
    wait_for 'ui.menus' 'input_owner=ContainerMenu.*ContainerMenu code=1008 surface=menuxml' container.txt
}

for _ in {1..120}; do
    if grep -q 'bench-hold:' engine.log; then break; fi
    kill -0 "$engine"
    sleep 1
done
grep -q 'bench-hold:' engine.log
window="$(xwininfo -root -tree | awk '/1280x720/ && !id {id=$1} END {print id}')"
[[ -n "$window" ]]
wait_for 'inventory.status' 'item_count=4 .*equipped_weapon=none' before.txt

dbg 'inv.add 00000C0C'
keys Tab
wait_for 'ui.menus' 'input_owner=InventoryMenu.*InventoryMenu code=1002 surface=menuxml' inventory.txt
keys Right Return
wait_for 'inventory.status' 'item_count=5 .*equipped_weapon=0x00000c0c' equipped.txt
dbg 'screenshot oblivion-inventory.png'
keys Escape
wait_for 'ui.menus' 'input_owner=world' world.txt

open_cupboard
dbg 'screenshot oblivion-container.png'
keys Return
wait_for 'ui.menus' 'input_owner=QuantityMenu.*QuantityMenu code=1016 surface=menuxml' quantity.txt
dbg 'screenshot oblivion-quantity.png'
keys Escape
wait_for 'ui.menus' 'input_owner=ContainerMenu' cancel.txt
wait_for 'inventory.status' 'item_count=5 ' unaltered.txt
keys Return
wait_for 'ui.menus' 'input_owner=QuantityMenu' quantity.txt
keys Left Return
wait_for 'inventory.status' 'item_count=6 .*equipped_weapon=0x00000c0c' taken.txt
keys Escape
wait_for 'ui.menus' 'input_owner=world' world.txt

dbg 'input.press quicksave'
for _ in {1..100}; do
    if [[ -s "$BYROREDUX_SAVE_DIR/save_0.ess" ]]; then break; fi
    sleep 0.2
done
[[ -s "$BYROREDUX_SAVE_DIR/save_0.ess" ]]
dbg 'inv.equip 00000C0C'
open_cupboard
keys r
wait_for 'inventory.status' 'item_count=15 .*equipped_weapon=none' emptied.txt
dbg 'input.press quickload'
wait_for 'inventory.status' 'item_count=6 .*equipped_weapon=0x00000c0c' restored.txt
open_cupboard
keys r
wait_for 'inventory.status' 'item_count=15 .*equipped_weapon=0x00000c0c' chest-restored.txt
echo 'PASS: Oblivion installed documents equipped the Iron Longsword and took one of two Ale. Quickload restored the sword and the nine cupboard items.'
