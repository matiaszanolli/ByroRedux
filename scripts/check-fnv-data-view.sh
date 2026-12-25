#!/usr/bin/env bash
# Self-check of docs/smoke-tests/lib/fnv_data.sh on a fake install (#8110). Needs no game data.
set -euo pipefail

repo="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
# shellcheck source=../docs/smoke-tests/lib/fnv_data.sh
source "$repo/docs/smoke-tests/lib/fnv_data.sh"

work="$(mktemp -d)"
trap 'find "$work" -depth -delete' EXIT
data="$work/games/Fallout New Vegas/Data"
mkdir -p "$data/Music/added" "$work/games/Oblivion/Data"
touch "$data/FalloutNV.esm" "$data/Fallout - Meshes.bsa" "$data/Update.bsa" \
    "$data/SomeMod.esp" "$data/SomeMod - Main.bsa" "$data/Music/shipped.mp3" \
    "$data/Music/added/mod.mp3" "$work/games/Fallout New Vegas/Fallout_default.ini"
printf '{"files":[{"relPath":"music\\\\added\\\\mod.mp3","source":"x"}]}\n' >"$data/vortex.deployment.json"

fail() { echo "check-fnv-data-view: FAIL -- $*" >&2; exit 1; }

unset BYROREDUX_FNV_DATA BYROREDUX_GAMES_ROOT BYROREDUX_GAMES_DIR
export BYRO_FNV_VIEW_DIR="$work/view"

use_vanilla_fnv "$work/games"
[[ -z "${BYROREDUX_FNV_DATA:-}" ]] || fail "an install without loose meshes or textures got a view"

mkdir -p "$data/Textures"
touch "$data/Textures/mod.dds"
BYROREDUX_FNV_DATA=/chosen use_vanilla_fnv "$work/games"
[[ ! -e "$work/view" ]] || fail "a chosen BYROREDUX_FNV_DATA still built a view"

# Twice: the second build replaces the first one's links.
for _ in 1 2; do
    unset BYROREDUX_FNV_DATA BYROREDUX_GAMES_ROOT BYROREDUX_GAMES_DIR
    use_vanilla_fnv "$work/games" 2>/dev/null
done
[[ "$BYROREDUX_GAMES_ROOT" == "$work/view" ]] || fail "games root is '$BYROREDUX_GAMES_ROOT'"
[[ -d "$work/view/Oblivion/Data" ]] || fail "another game is not reachable through the view"

got="$(cd "$work/view/Fallout New Vegas" && find . -type l | sort)"
want="./Data/Fallout - Meshes.bsa
./Data/FalloutNV.esm
./Data/Music/shipped.mp3
./Data/Update.bsa
./Fallout_default.ini"
[[ "$got" == "$want" ]] || fail "view holds:
$got"
echo "check-fnv-data-view: OK"
