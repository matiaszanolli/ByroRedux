#!/usr/bin/env bash
# VATS phase 4, scenario A6. Run once with fnv and once with fo3.
# Uses each game's installed data and an isolated X11 window. Build the
# engine and byro-dbg first, or supply their paths in BYROREDUX_ENGINE_BIN
# and BYROREDUX_DBG_BIN. Exit 77 means the game data is absent.

set -euo pipefail
# Measure the shipped game, not the installed mods (#8110).
source "$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)/lib/fnv_data.sh"
use_vanilla_fnv

script=$(realpath "$0")
in_xvfb=false
if [[ ${1:-} == --xvfb ]]; then
    in_xvfb=true
    shift
fi
game=${1:-fnv}
case "$game" in
    fnv)
        data=${BYROREDUX_FNV_DATA:-"/mnt/data/SteamLibrary/steamapps/common/Fallout New Vegas/Data"}
        master=FalloutNV.esm
        cell=GSProspectorSaloonInterior
        ;;
    fo3)
        data=${BYROREDUX_FO3_DATA:-"/mnt/data/SteamLibrary/steamapps/common/Fallout 3 goty/Data"}
        master=Fallout3.esm
        cell=MegatonMoriartysSaloon
        ;;
    *) echo "Usage: $script [fnv|fo3]" >&2; exit 2 ;;
esac
for file in "$master" 'Fallout - Misc.bsa' 'Fallout - Meshes.bsa' 'Fallout - Textures.bsa'; do
    if [[ ! -f "$data/$file" ]]; then
        echo "smoke[vats-menu]: SKIP -- missing $data/$file ($game)"
        exit 77
    fi
done
if ! $in_xvfb; then
    exec xvfb-run -a -s '-screen 0 1280x720x24' bash "$script" --xvfb "$game"
fi

root=$(cd "$(dirname "$script")/../.." && pwd)
engine=$(realpath "${BYROREDUX_ENGINE_BIN:-$root/target/release/byroredux}")
debugger=$(realpath "${BYROREDUX_DBG_BIN:-$root/target/release/byro-dbg}")
port=${BYROREDUX_VATS_MENU_PORT:-18867}
out=$(mktemp -d /tmp/byro-vats-menu-XXXXXX)
pid=
fail() { echo "smoke[vats-menu/$game]: FAIL $* (logs in $out)" >&2; exit 1; }
[[ -x "$engine" && -x "$debugger" ]] || fail 'build byroredux and byro-dbg first'
if ss -ltn "sport = :$port" | grep -q LISTEN; then
    fail "port $port is occupied"
fi
cleanup() {
    if [[ -n "$pid" ]]; then
        kill "$pid" 2>/dev/null || true
        wait "$pid" 2>/dev/null || true
    fi
}
trap cleanup EXIT
mkdir "$out/runtime"
ln -s "$root/assets" "$out/assets"
cd "$out"
export BYRO_DEBUG_PORT="$port" BYRO_DEBUG_SERVER=1
export BYROREDUX_SETTINGS_PATH="$out/settings.toml" BYROREDUX_SAVE_DIR="$out/saves"
export XDG_RUNTIME_DIR="$out/runtime" XDG_SESSION_TYPE=x11
chmod 700 "$XDG_RUNTIME_DIR"
unset WAYLAND_DISPLAY
"$engine" --esm "$data/$master" --cell "$cell" --player \
    --bsa "$data/Fallout - Meshes.bsa" --textures-bsa "$data/Fallout - Textures.bsa" \
    --upscaler taa --window-size 960x540 --bench-mode system-live --bench-frames 4 --bench-hold \
    >"$out/engine.log" 2>&1 &
pid=$!
ask() {
    { printf '%s\n' "$@" .quit; } | timeout 8 "$debugger" 2>>"$out/debug.log" | sed 's/\\n/\n/g'
}
poll() {
    local pattern=$1 command=$2 output deadline=$((SECONDS + 25))
    until output=$(ask "$command") && grep -Eq "$pattern" <<<"$output"; do
        kill -0 "$pid" 2>/dev/null || fail "engine exited waiting for $pattern"
        (( SECONDS < deadline )) || { printf '%s\n' "$output" >&2; fail "timed out waiting for $pattern"; }
        sleep .2
    done
    printf '%s\n' "$output"
}
deadline=$((SECONDS + ${BYROREDUX_VATS_MENU_STARTUP_TIMEOUT:-180}))
until grep -q 'bench-hold:' "$out/engine.log"; do
    kill -0 "$pid" 2>/dev/null || fail 'engine exited on startup'
    (( SECONDS < deadline )) || fail 'engine never reached bench-hold'
    sleep .25
done
window=$(xwininfo -root -tree | awk '/"ByroRedux/{print $1; exit}')
[[ -n "$window" ]] || fail 'engine window missing'
keys() { python3 "$root/docs/smoke-tests/lib/x11_keys.py" "$window" "$@"; }
ap() { sed -nE 's/.*ap_current=([0-9.]+).*/\1/p'; }
compare_rows() {
    local file=$1 runtime=$2 displayed=$3
    sed -nE -e 's/"$//' -e "s/^  $runtime(\[[^]]+\].*)/\1/p" "$file" > "$out/runtime-rows"
    sed -nE -e 's/"$//' -e "s/^  $displayed(\[[^]]+\].*)/\1/p" "$file" > "$out/displayed-rows"
    [[ -s "$out/displayed-rows" ]] && diff -u "$out/runtime-rows" "$out/displayed-rows" \
        || fail "$displayed rows differ from the targeting state"
}

ask start.release 'inv.add 434F 1' 'inv.equip 434F' > "$out/equip.log"
grep -q 'queued equip toggle' "$out/equip.log" || fail '10mm pistol was not equipped'
before=$(poll 'mode=none.*ap_current=[1-9]' vats.status | ap)
ask 'ui.open VATSMenu' > "$out/open.log"
poll 'input_owner=VATSMenu paused=no' ui.menus > "$out/menus.log"
grep -Eq 'VATSMenu code=1056 surface=menuxml .*vats_menu.xml' "$out/menus.log" \
    || fail 'the installed menu document did not own input'
poll 'menu_part\[0\].*ap=17' vats.status > "$out/parts.log"
grep -q 'world_time_scale=0.00' "$out/parts.log" || fail 'VATS did not freeze world time'
grep -Eq '^  menu target=[0-9]+' "$out/parts.log" || fail 'no scanned target for this fixture'
compare_rows "$out/parts.log" selected menu_part
keys Down space
poll 'menu_queue\[0\].*ap=17' vats.status > "$out/queue.log"
compare_rows "$out/queue.log" queued menu_queue
if command -v import >/dev/null; then
    import -window "$window" "$out/vats-menu.png"
fi
[[ $(ap < "$out/queue.log") == "$before" ]] || fail 'queuing spent AP before confirmation'

ask 'ui.close VATSMenu cancel' > "$out/cancel.log"
poll 'input_owner=world paused=no' ui.menus > "$out/resumed.log"
poll 'mode=none.*world_time_scale=1.00.*queue=0' vats.status > "$out/canceled-status.log"
after=$(ap < "$out/canceled-status.log")
[[ "$after" == "$before" ]] || fail 'cancel changed AP'

# Check the ordinary action binding and keyboard confirmation as well.
ask dialogue.end > "$out/dialogue.log"
poll 'input_owner=world paused=no' ui.menus > "$out/key-ready.log"
keys v
poll 'input_owner=VATSMenu paused=no' ui.menus > "$out/key-open.log"
keys Down space
poll 'menu_queue\[0\]' vats.status > "$out/key-queue.log"
keys Return
poll 'input_owner=world paused=no' ui.menus > "$out/confirmed.log"
poll 'mode=none.*world_time_scale=1.00' vats.status > "$out/confirmed-status.log"
after=$(ap < "$out/confirmed-status.log")
awk -v after="$after" -v before="$before" 'BEGIN { exit !(after != "" && after < before) }' \
    || fail 'confirmation did not charge AP'
echo "smoke[vats-menu/$game]: PASS (logs in $out)"
