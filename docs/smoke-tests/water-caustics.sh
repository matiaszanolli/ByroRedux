#!/usr/bin/env bash
# Water caustics are a redistribution, not added light (#8129). Captures the
# `water_caustic` debug view at two Fallout 4 water poses; in that view each
# water pixel whose refracted bed is sunlit holds (bed luminance without
# caustics, with caustics, 1), both from the same frame, so no second run or
# noise floor is needed. Per pose it requires:
#   * enough caustic pixels for the pose to measure anything,
#   * mean(with) / mean(without) within 1 +- 0.05 (energy neutral),
#   * mean |with - without| / mean(without) of at least 0.03 (not switched off).
#
# Usage: docs/smoke-tests/water-caustics.sh   (from anywhere)
# Needs a Fallout 4 install (BYROREDUX_FO4_DATA), a Vulkan device, xvfb-run and
# python3 with numpy and Pillow. Builds target/release/byroredux unless
# BYRO_CAUSTIC_BIN names a binary. BYRO_CAUSTIC_OUT keeps the captures there.

set -euo pipefail

# SKIP != PASS (#6461): a runner without the Fallout 4 data measures nothing.
DATA="${BYROREDUX_FO4_DATA:-/mnt/data/SteamLibrary/steamapps/common/Fallout 4/Data}"
if [ ! -f "$DATA/Fallout4.esm" ]; then
    echo "smoke[water-caustics]: SKIP -- missing $DATA/Fallout4.esm"
    exit 77
fi
if ! command -v xvfb-run >/dev/null; then
    echo "smoke[water-caustics]: SKIP -- missing xvfb-run"
    exit 77
fi
if ! python3 -c 'import numpy, PIL' 2>/dev/null; then
    echo "smoke[water-caustics]: SKIP -- missing python3 with numpy and Pillow"
    exit 77
fi

ROOT="$(cd "$(dirname "$0")/../.." && pwd)"
cd "$ROOT"
BIN="${BYRO_CAUSTIC_BIN:-}"
if [ -z "$BIN" ]; then
    cargo build --release --quiet -p byroredux
    BIN="$ROOT/target/release/byroredux"
fi
OUT="${BYRO_CAUSTIC_OUT:-$(mktemp -d /tmp/byro-water-caustics.XXXXXX)}"
mkdir -p "$OUT"

args=(--esm "$DATA/Fallout4.esm" --radius 2 --wrld Commonwealth)
args+=(--bsa "$DATA/Fallout4 - Meshes.ba2" --bsa "$DATA/Fallout4 - MeshesExtra.ba2")
for i in 1 2 3 4 5 6 7 8 9; do
    args+=(--textures-bsa "$DATA/Fallout4 - Textures$i.ba2")
done
args+=(--textures-bsa "$DATA/Fallout4 - TexturesPatch.ba2")
args+=(--materials-ba2 "$DATA/Fallout4 - Materials.ba2")

rc=0
pose () {
    local name="$1" grid="$2" pos="$3" shot="$OUT/$1.png"
    rm -f "$shot"
    if ! env -u WAYLAND_DISPLAY XDG_SESSION_TYPE=x11 BYRO_HOUR=12 BYRO_CLOUD_SEED=0 \
        BYROREDUX_SETTINGS_PATH="$OUT/settings.toml" RUST_LOG=warn \
        xvfb-run -a timeout 900 "$BIN" "${args[@]}" --grid "$grid" \
        --camera-pos "$pos" --camera-forward 0,-0.5,-0.866 --fly --window-size 1280x720 \
        --upscaler taa --bench-mode renderer-stepped --bench-camera static --bench-frames 60 \
        --render-debug-mode water_caustic --screenshot "$shot" >"$OUT/$name.log" 2>&1 \
        || [ ! -s "$shot" ]; then
        echo "smoke[water-caustics]: FAIL -- $name: no capture (see $OUT/$name.log)"
        rc=1
        return
    fi
    python3 -I - "$name" "$shot" <<'PY' || rc=1
import sys
import numpy as np
from PIL import Image

name, path = sys.argv[1], sys.argv[2]
img = np.asarray(Image.open(path).convert("RGB"), dtype=np.float64)
r, g, b = img[..., 0], img[..., 1], img[..., 2]
tagged = b == 255
# A clipped value would bias the ratio, so it is left out and its share bounded.
mask = tagged & (r < 250) & (g < 250)


def linear(v):
    v = v / 255.0
    return np.where(v <= 0.04045, v / 12.92, ((v + 0.055) / 1.055) ** 2.4)


def fail(reason):
    print(f"smoke[water-caustics]: FAIL -- {name}: {reason}")
    sys.exit(1)


pixels = int(mask.sum())
if pixels < 20000:
    fail(f"only {pixels} caustic pixels (need 20000)")
clipped = 1.0 - pixels / int(tagged.sum())
if clipped > 0.01:
    fail(f"{clipped:.1%} of the caustic pixels are clipped")
off, on = linear(r[mask]), linear(g[mask])
ratio = on.mean() / off.mean()
swing = np.abs(on - off).mean() / off.mean()
print(f"smoke[water-caustics]: {name}: pixels={pixels} mean_with/mean_without={ratio:.4f} mean_swing={swing:.4f}")
if abs(ratio - 1.0) > 0.05:
    fail(f"caustics change the mean bed light by {ratio - 1.0:+.1%} (limit 5%)")
if swing < 0.03:
    fail(f"caustics move the bed light by only {swing:.1%} (need 3%)")
PY
}

pose fo4_shore_a -21,22 -84864,7550,-89868
pose fo4_shore_b -21,19 -83328,7550,-79500

if [ "$rc" -eq 0 ]; then
    echo "smoke[water-caustics]: PASS -- captures in $OUT"
fi
exit "$rc"
