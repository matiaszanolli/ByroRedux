#!/bin/bash
# usage: worker-pool-sample.sh <bin> <tag> <radius> <frames> [cold|warm] [load|stream]  (FNV_DATA, WKP_OUT override the paths)
# Runs the FNV exterior grid headless and samples the engine's thread states every 50 ms. `load` (default) holds
# the Goodsprings camera still after the grid load; `stream` flies the m-exteriors grid-cross path from (0,0),
# three cell crossings, with texture streaming and the tree preview on so every FNV service wakes.
BIN=$1 tag=$2 radius=$3 frames=$4 cache=${5:-cold} path=${6:-load}
# Measure the shipped game, not the installed mods (#8110).
source "$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)/../docs/smoke-tests/lib/fnv_data.sh"
[ -n "${FNV_DATA:-}" ] || use_vanilla_fnv
D="${FNV_DATA:-${BYROREDUX_FNV_DATA:-/mnt/data/SteamLibrary/steamapps/common/Fallout New Vegas/Data}}"; O=${WKP_OUT:-/mnt/data/tmp/wkp-p0}; mkdir -p $O
while pgrep -x byroredux >/dev/null; do sleep 15; done
[ "$cache" = cold ] && rm -rf $O/cache_$tag
mkdir -p $O/cache_$tag
rm -f $O/s_$tag.toml
if [ "$path" = stream ]; then
  printf 'version = 1\n\n[settings]\n"render.texture_streaming" = "on"\n"render.tree_geometry_preview" = true\n' > $O/s_$tag.toml
  view=(--grid 0,0 --bench-mode renderer-stepped --bench-camera grid-cross --fly)
else
  view=(--grid -17,0 --camera-pos -67920,8480,-2800 --camera-forward 0,-0.12,-1 --bench-mode renderer-static)
fi
cd "$D" && env -u WAYLAND_DISPLAY -u XDG_SESSION_TYPE -u DISPLAY xvfb-run -a env BYRO_DEBUG_SERVER=0 BYRO_CLOUD_SEED=0 BYRO_HOUR=14 BYRO_CACHE_DIR=$O/cache_$tag BYROREDUX_SETTINGS_PATH=$O/s_$tag.toml RUST_LOG=warn "$BIN" --esm "$D/FalloutNV.esm" --bsa "$D/Fallout - Meshes.bsa" --bsa "$D/Update.bsa" --textures-bsa "$D/Fallout - Textures.bsa" --textures-bsa "$D/Fallout - Textures2.bsa" --textures-bsa "$D/Update.bsa" --radius $radius --wrld WastelandNV --upscaler taa --rt-test-ray-quality-tier 0 "${view[@]}" --bench-frames $frames > $O/grid_$tag.log 2>&1 &
sleep 2
for i in $(seq 1 60); do P=$(pgrep -n -f "^$BIN --esm"); [ -n "$P" ] && break; sleep 0.5; done
echo "pid=$P" > $O/pid_$tag.txt
: > $O/threads_$tag.raw
while kill -0 "$P" 2>/dev/null; do
  echo "T $(date +%s.%N)" >> $O/threads_$tag.raw
  cat /proc/$P/task/*/stat 2>/dev/null >> $O/threads_$tag.raw
  sleep 0.05
done
wait
grep -E '^(bench|streaming):' $O/grid_$tag.log | tail -2 | cut -c1-300
