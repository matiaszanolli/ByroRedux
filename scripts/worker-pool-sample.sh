#!/bin/bash
# usage: worker-pool-sample.sh <bin> <tag> <radius> <frames> [cold|warm]  (FNV_DATA, WKP_OUT override the paths)
# Runs the FNV exterior grid load headless and samples the engine's thread states every 50 ms.
BIN=$1 tag=$2 radius=$3 frames=$4 cache=${5:-cold}
D="${FNV_DATA:-/mnt/data/SteamLibrary/steamapps/common/Fallout New Vegas/Data}"; O=${WKP_OUT:-/mnt/data/tmp/wkp-p0}; mkdir -p $O
while pgrep -x byroredux >/dev/null; do sleep 15; done
[ "$cache" = cold ] && rm -rf $O/cache_$tag
mkdir -p $O/cache_$tag
cd "$D" && env -u WAYLAND_DISPLAY -u XDG_SESSION_TYPE -u DISPLAY xvfb-run -a env BYRO_DEBUG_SERVER=0 BYRO_CLOUD_SEED=0 BYRO_HOUR=14 BYRO_CACHE_DIR=$O/cache_$tag BYROREDUX_SETTINGS_PATH=$O/s_$tag.toml RUST_LOG=warn "$BIN" --esm "$D/FalloutNV.esm" --bsa "$D/Fallout - Meshes.bsa" --bsa "$D/Update.bsa" --textures-bsa "$D/Fallout - Textures.bsa" --textures-bsa "$D/Fallout - Textures2.bsa" --textures-bsa "$D/Update.bsa" --grid -17,0 --radius $radius --wrld WastelandNV --upscaler taa --rt-test-ray-quality-tier 0 --camera-pos -67920,8480,-2800 --camera-forward 0,-0.12,-1 --bench-frames $frames --bench-mode renderer-static > $O/grid_$tag.log 2>&1 &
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
grep -E 'bench:' $O/grid_$tag.log | tail -2 | cut -c1-300
