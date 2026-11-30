#!/usr/bin/env bash
# Fallout 4 installed ContainerMenu, including its embedded quantity slider.
set -euo pipefail

script="$(realpath "${BASH_SOURCE[0]}")"
dir="$(dirname "$script")"
bin="$dir/../../target/debug"
data="${BYROREDUX_FO4_DATA:-/mnt/data/SteamLibrary/steamapps/common/Fallout 4/Data}"
for file in Fallout4.esm 'Fallout4 - Interface.ba2' 'Fallout4 - Meshes.ba2' \
    'Fallout4 - MeshesExtra.ba2' 'Fallout4 - Textures1.ba2' 'Fallout4 - Materials.ba2'; do
    if [[ ! -f "$data/$file" ]]; then
        echo "smoke[m48-fo4-loot]: SKIP -- missing $data/$file"
        exit 77
    fi
done
# Only after the data check: a dataless host SKIPs (77) whether or not it has xvfb-run (#7554).
if [[ "${BYRO_SMOKE_FO4_LOOT_X11:-}" != 1 ]]; then
    exec env -u WAYLAND_DISPLAY -u WAYLAND_SOCKET -u XDG_SESSION_TYPE BYRO_SMOKE_FO4_LOOT_X11=1 \
        xvfb-run -a -s '-screen 0 1600x900x24' bash "$script"
fi
data="$(cd "$data" && pwd)"
[[ -x "$bin/byroredux" && -x "$bin/byro-dbg" ]] || { echo "Run cargo build before this smoke test." >&2; exit 1; }

out="$(mktemp -d)"
export BYROREDUX_SETTINGS_PATH="$out/settings.toml" BYROREDUX_SAVE_DIR="$out/saves"
export BYRO_DEBUG_PORT="${BYRO_DEBUG_PORT:-9927}" BYRO_DEBUG_SERVER=1
if ss -ltn "sport = :$BYRO_DEBUG_PORT" | grep -q LISTEN; then
    echo "smoke[m48-fo4-loot]: FAIL -- port $BYRO_DEBUG_PORT already occupied; refusing to attach to another session" >&2
    exit 1
fi
cd "$out"
"$bin/byroredux" --esm "$data/Fallout4.esm" --cell MedTekResearch01 \
    --bsa "$data/Fallout4 - Meshes.ba2" --bsa "$data/Fallout4 - MeshesExtra.ba2" \
    --textures-bsa "$data/Fallout4 - Textures1.ba2" --materials-ba2 "$data/Fallout4 - Materials.ba2" \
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
open_box() {
    local prior
    prior=$(grep -c 'Fallout 4 ContainerMenu initialized its item lists' engine.log || true)
    dbg 'script.activate 0x0022CB96'
    wait_for 'ui.menus' 'input_owner=ContainerMenu.*ContainerMenu code=- surface=movie .*containermenu' container.txt
    for _ in {1..60}; do
        kill -0 "$engine" || return 1
        if (( $(grep -c 'Fallout 4 ContainerMenu initialized its item lists' engine.log || true) > prior )); then
            return 0
        fi
        sleep 0.25
    done
    echo 'ContainerMenu never received the inventory lists' >&2
    return 1
}

for _ in {1..120}; do
    if grep -q 'bench-hold:' engine.log; then break; fi
    kill -0 "$engine"
    sleep 1
done
grep -q 'bench-hold:' engine.log
window="$(xwininfo -root -tree | awk '/1280x720/ && !id {id=$1} END {print id}')"
[[ -n "$window" ]]
wait_for 'inventory.status' 'item_count=2 ' before.txt

open_box
dbg 'screenshot fo4-container.png'
keys Return
dbg 'screenshot fo4-quantity.png'
keys Escape
wait_for 'ui.menus' 'input_owner=ContainerMenu' cancel.txt
wait_for 'inventory.status' 'item_count=2 ' unaltered.txt
keys Return Left Return
# The authored quantity widget repeats Left while held. Check the exact
# amount taken in this run and use it for the quickload assertion.
wait_for 'inventory.status' 'item_count=([3-9]|[12][0-9]|3[0-7]) ' taken.txt
taken=$(sed -nE 's/.*item_count=([0-9]+) .*/\1/p' taken.txt)
keys Tab
wait_for 'ui.menus' 'input_owner=world' world.txt

dbg 'input.press quicksave'
for _ in {1..100}; do
    if [[ -s "$BYROREDUX_SAVE_DIR/save_0.ess" ]]; then break; fi
    sleep 0.2
done
[[ -s "$BYROREDUX_SAVE_DIR/save_0.ess" ]]
open_box
keys r
wait_for 'inventory.status' 'item_count=38 ' emptied.txt
wait_for 'ui.menus' 'input_owner=world' world.txt
dbg 'input.press quickload'
wait_for 'inventory.status' "item_count=$taken " restored.txt
open_box
keys r
wait_for 'inventory.status' 'item_count=38 ' chest-restored.txt
wait_for 'ui.menus' 'input_owner=world' world.txt
echo "PASS: Fallout 4 installed ContainerMenu transferred $((taken - 2)) rounds. Quickload restored $((38 - taken)) rounds to the ammo box."
