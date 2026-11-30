#!/usr/bin/env bash
# Skyrim SE installed container and inventory movies. Take the Iron Sword
# from the Warden's Chest, equip it through Inventory, save, then change the
# weapon and empty the chest. Reload and check the sword and remaining stock.
set -euo pipefail

script="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)/$(basename "${BASH_SOURCE[0]}")"
dir="$(dirname "$script")"
bin="$dir/../../target/debug"
data="${BYROREDUX_SKYRIMSE_DATA:-/mnt/data/SteamLibrary/steamapps/common/Skyrim Special Edition/Data}"
for file in Skyrim.esm 'Skyrim - Interface.bsa' 'Skyrim - Meshes0.bsa' 'Skyrim - Textures0.bsa'; do
    if [[ ! -f "$data/$file" ]]; then
        echo "smoke[m48-skyrim-loot]: SKIP -- missing $data/$file"
        exit 77
    fi
done
# Only after the data check: a dataless host SKIPs (77) whether or not it has xvfb-run (#7554).
if [[ "${BYRO_SMOKE_SKYRIM_LOOT_X11:-}" != 1 ]]; then
    exec env -u WAYLAND_DISPLAY -u WAYLAND_SOCKET -u XDG_SESSION_TYPE BYRO_SMOKE_SKYRIM_LOOT_X11=1 \
        xvfb-run -a -s '-screen 0 1600x900x24' bash "$script"
fi
data="$(cd "$data" && pwd)"
[[ -x "$bin/byroredux" && -x "$bin/byro-dbg" ]] || { echo "Run cargo build before this smoke test." >&2; exit 1; }

out="$(mktemp -d)"
export BYROREDUX_SETTINGS_PATH="$out/settings.toml" BYROREDUX_SAVE_DIR="$out/saves"
export BYRO_DEBUG_PORT="${BYRO_DEBUG_PORT:-9918}" BYRO_DEBUG_SERVER=1
if ss -ltn "sport = :$BYRO_DEBUG_PORT" | grep -q LISTEN; then
    echo "smoke[m48-skyrim-loot]: FAIL -- port $BYRO_DEBUG_PORT already occupied; refusing to attach to another session" >&2
    exit 1
fi
cd "$out"
"$bin/byroredux" --esm "$data/Skyrim.esm" --cell HelgenKeep01 \
    --bsa "$data/Skyrim - Meshes0.bsa" --textures-bsa "$data/Skyrim - Textures0.bsa" \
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
open_chest() {
    dbg 'script.activate 0x000B622E'
    wait_for 'ui.menus' 'ContainerMenu code=- surface=movie .*containermenu' menus.txt
    # Give the installed timeline time to open the list.
    sleep 2
}

for _ in {1..120}; do
    if grep -q 'bench-hold:' engine.log; then break; fi
    kill -0 "$engine"
    sleep 1
done
grep -q 'bench-hold:' engine.log
window="$(xwininfo -root -tree | awk '/1280x720/ && !id {id=$1} END {print id}')"
[[ -n "$window" ]]
wait_for 'inventory.status' 'item_count=207 .*equipped_weapon=0x00013790' before.txt

open_chest
keys Down Down Down e
wait_for 'inventory.status' 'item_count=208' taken.txt
keys Escape
wait_for 'ui.menus' 'input_owner=world' world.txt
keys Tab
wait_for 'ui.menus' 'InventoryMenu code=- surface=movie .*inventorymenu' inventory.txt
sleep 2
keys Right Down Down e
wait_for 'inventory.status' 'item_count=208 .*equipped_weapon=0x00012eb7' equipped.txt
dbg 'screenshot skyrim-equipped.png'
keys Escape
wait_for 'ui.menus' 'input_owner=world' world.txt
dbg 'input.press quicksave'
for _ in {1..100}; do
    if [[ -s "$BYROREDUX_SAVE_DIR/save_0.ess" ]]; then break; fi
    sleep 0.2
done
[[ -s "$BYROREDUX_SAVE_DIR/save_0.ess" ]]

dbg 'inv.equip 00013790'
open_chest
keys r
wait_for 'ui.menus' 'input_owner=world' world.txt
wait_for 'inventory.status' 'item_count=211 .*equipped_weapon=0x00013790' changed.txt
dbg 'input.press quickload'
wait_for 'inventory.status' 'item_count=208 .*equipped_weapon=0x00012eb7' restored.txt
open_chest
dbg 'screenshot skyrim-restored-chest.png'
keys r
wait_for 'ui.menus' 'input_owner=world' world.txt
wait_for 'inventory.status' 'item_count=211 .*equipped_weapon=0x00012eb7' chest-restored.txt
echo 'PASS: Skyrim SE installed menus took and equipped the Iron Sword. Quickload restored the equipped sword and three remaining chest items.'
