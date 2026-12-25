#!/usr/bin/env bash
# M48.5 Fallout: New Vegas HUD smoke on a DLC launch (#4718) — the FNV twin
# of m48-5-fo3-hud.sh. `--hud` used to pick FO3 vs FNV from the `--esm` file
# name, so the documented DLC/mod shape (`--master FalloutNV.esm --esm
# HonestHearts.esm`) got the FO3 profile: `Fallout - Textures.bsa`, which
# holds none of FNV's HUD art or fonts, and a fully transparent HUD while
# `hud: loaded` still logged success. This script launches exactly that
# shape and gates on the resolved profile as well as on pixels.
#
# It verifies the game-agnostic MenuXml HUD resolves the FNV profile from the
# load order, opens `Fallout - Textures.bsa` plus its `Textures2` sibling,
# assembles the meters + compass, and responds to console control.
#
# Workflow (same `--bench-hold` + byro-dbg pattern as m48-4-oblivion-hud.sh):
#   1. Spawn the engine on an FNV interior (Doc Mitchell's house) with
#      `--master FalloutNV.esm --esm HonestHearts.esm --hud`.
#   2. Gate on the `hud: loaded` boot line naming the New Vegas profile, and
#      on the absence of the compass-strip-unavailable warning.
#   3. byro-dbg: `hud.status`, pin the two bars (`hud.values <hp> <ap>` — the
#      Fallout profiles drive 2 bars, not Oblivion's 3), capture screenshots.
#   4. Verify the HP tick-meter band carries HUD-coloured tick ink at full
#      and measurably less after a 30% pin, and that the compass strip
#      band is inked.
#
# Pre-conditions: Fallout: New Vegas with the Honest Hearts DLC installed
# (BYROREDUX_FNV_DATA or the default Steam path), Vulkan device, Xvfb.
#
# Usage: docs/smoke-tests/m48-5-fnv-hud.sh
#
# Exit: 0 PASS, 77 SKIP (game data absent), non-zero FAIL.

set -euo pipefail
# Measure the shipped game, not the installed mods (#8110).
source "$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)/lib/fnv_data.sh"
use_vanilla_fnv

DATA="${BYROREDUX_FNV_DATA:-/mnt/data/SteamLibrary/steamapps/common/Fallout New Vegas/Data}"
PORT="${BYRO_DEBUG_PORT:-9914}"
BENCH_FRAMES="${BYROREDUX_SMOKE_FRAMES:-30}"
OUT_DIR="$(mktemp -d)"
# BYRO_SMOKE_KEEP=1 keeps $OUT_DIR after the run for offline analysis.
# shellcheck source=/dev/null
source "$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)/lib/engine_process.sh"
ENGINE=""
# Every exit stops the engine: a leftover one would hold the port against the next run.
cleanup() {
    smoke_stop_engine "$ENGINE"
    [ "${BYRO_SMOKE_KEEP:-0}" = "1" ] || rm -rf "$OUT_DIR"
}
trap cleanup EXIT
# Resolve repo-relative binaries before `cd "$DATA"` below.
SCRIPT_DIR="$(cd "$(dirname "$0")" && pwd)"
BIN_DIR="$SCRIPT_DIR/../../target/debug"

# #5276 — the SKIP != PASS contract every other HUD smoke honours (#4724):
# a dataless runner measures nothing rather than FAILing, which is what
# kept the HUD smokes out of CI in the first place.
for f in "FalloutNV.esm" "HonestHearts.esm" "Fallout - Meshes.bsa" \
    "Fallout - Textures.bsa" "Fallout - Textures2.bsa" "Fallout - Misc.bsa"; do
    if [ ! -f "$DATA/$f" ]; then
        echo "smoke[m48-5-fnv-hud]: SKIP -- missing $DATA/$f"
        exit 77
    fi
done
[ -x "$BIN_DIR/byroredux" ] || { echo "FAIL: $BIN_DIR/byroredux not built"; exit 1; }

smoke_require_free_port "$PORT"
export BYRO_DEBUG_PORT=$PORT
export BYRO_DEBUG_SERVER=1  # release debug-server opt-in (63c0aee3b)
cd "$DATA"
xvfb-run -a "$BIN_DIR/byroredux" \
    --master "FalloutNV.esm" --esm "HonestHearts.esm" --cell GSDocMitchellHouse \
    --bsa "Fallout - Meshes.bsa" --textures-bsa "Fallout - Textures.bsa" \
    --hud --bench-frames "$BENCH_FRAMES" --bench-hold \
    > "$OUT_DIR/engine.log" 2>&1 &
ENGINE=$!

for _ in $(seq 1 60); do
    grep -q "bench-hold:" "$OUT_DIR/engine.log" && break
    kill -0 $ENGINE 2>/dev/null || { echo "FAIL: engine died"; tail -5 "$OUT_DIR/engine.log"; exit 1; }
    sleep 2
done

# Gate 1 — HUD booted from the FNV archives *as* New Vegas. The profile is
# the #4718 regression: the FO3 profile also logs `hud: loaded`, so the line
# alone proves nothing. Its texture pool must also have taken the Textures2
# sibling, and the compass strip (FNV art, Textures2 only) must have resolved.
grep -q "hud: loaded menus" "$OUT_DIR/engine.log" || { echo "FAIL: no 'hud: loaded' line"; exit 1; }
grep -q "hud: loaded .* profile='Fallout: New Vegas'" "$OUT_DIR/engine.log" \
    || { echo "FAIL: the DLC launch did not resolve the New Vegas profile (#4718)"; grep "hud: loaded" "$OUT_DIR/engine.log"; exit 1; }
grep -q "Opened HUD textures archive: '.*Fallout - Textures2.bsa'" "$OUT_DIR/engine.log" \
    || { echo "FAIL: the HUD texture pool did not include Textures2"; exit 1; }
if grep -q "hud: compass strip .* unavailable" "$OUT_DIR/engine.log"; then
    echo "FAIL: the compass strip did not resolve"; exit 1
fi
echo "PASS: hud loaded as New Vegas"

sleep 10
# Each pin gets its own byro-dbg session with a settle delay before the
# capture (the HUD render is change-driven and 33 ms rate-limited — a
# pin+capture pair piped back-to-back can race the throttle and
# photograph the PREVIOUS state; same note as m48-4). Sessions retry
# once: the FNV fixture cell keeps streaming content well after
# bench-hold, and a session landing on a busy frame can outrun the
# server's 5 s drain timeout.
dbg_session() {
    local cmds="$1"
    for _ in 1 2; do
        if "$BIN_DIR/byro-dbg" <<CMDS
$cmds
CMDS
        then
            return 0
        fi
        sleep 3
    done
    return 1
}
# 63c0aee3b/#5142: the debug server's `screenshot` accepts only a bare
# filename and writes under the engine cwd's screenshots/ dir (the game
# $DATA dir) — capture by bare name, then move the file into $OUT_DIR.
# #6609 — the ObScript / Papyrus quest runtimes (M47) now open the vanilla start-up message boxes (Oblivion's
# "You dream of long days…", FNV's "Happy Trails Expedition"), and a modal dims the HUD strip the pixel gates
# measure. Answer whatever is waiting before each capture, as every other live gate that meets them does
# (`ui.answer`, the `smoke_answer_message_boxes` pattern in lib/fixture.sh): it is a no-op when none is up.
answer_message_boxes() {
    local out attempt
    for attempt in 1 2 3 4 5 6; do
        out="$(dbg_session "ui.answer" 2>&1 || true)"
        if grep -Fq 'no message box is waiting' <<<"$out"; then
            return 0
        fi
        if grep -Fq 'ui.answer: answered' <<<"$out"; then
            echo "answered a message box: $(grep -o "answered '[^']*'" <<<"$out" | head -1)"
        fi
        sleep 0.5
    done
    return 0
}
pin_and_shoot() {
    answer_message_boxes
    dbg_session "$1" || { echo "FAIL: byro-dbg session timed out twice"; exit 1; }
    sleep 1
    local shot="$DATA/screenshots/$2" attempt
    rm -f "$shot"
    dbg_session "screenshot $2" || { echo "FAIL: screenshot session timed out twice"; exit 1; }
    for attempt in 1 2 3 4 5; do
        [[ -s "$shot" ]] && break
        sleep 2
    done
    [[ -s "$shot" ]] || { echo "FAIL: screenshot $2 never landed in $DATA/screenshots/"; exit 1; }
    mv "$shot" "$OUT_DIR/$2"
}
pin_and_shoot "hud.values 1.0 1.0" "full.png"
pin_and_shoot "hud.values 0.3 0.9
hud.heading 90" "pinned.png"
"$BIN_DIR/byro-dbg" <<CMDS | tee "$OUT_DIR/dbg.out"
hud.status
CMDS

sleep 2
smoke_stop_engine "$ENGINE"
ENGINE=""

# Gate 2 — the console reports a launched HUD with the Fallout bar labels.
grep -q 'hud: launched visible=true hp=' "$OUT_DIR/dbg.out" || { echo "FAIL: hud.status did not report the Fallout bars"; exit 1; }
echo "PASS: hud.status"

# Gate 3 — pixel gates over the composited captures.
#
# The Fallout meters are tick rows (repeated 8x20 `hud_tick_mark.dds`, tinted
# with the HUD colour, #8107), anchored bottom-left/bottom-right by the driver
# at 1280x720: HP band x 30..330, y 620..646; compass strip x 20..365,
# y 65..129. The classifier counts TINTED columns: a bright channel well above
# the weakest one, so a black strip (the colour written on a 0..1 scale) and
# untinted white art both count nothing. Any constant bright background appears
# in both captures and cancels in the ratio.
#
# The PNG decode implements all five scanline filters (see m48-4's note:
# reading filtered bytes as pixels once passed gates on artifacts).
python3 - "$OUT_DIR" <<'PY'
import sys, zlib, struct

def rgba(png):
    d = open(png, "rb").read()
    pos, idat = 8, b""
    w = h = 0
    while pos < len(d):
        ln = int.from_bytes(d[pos:pos+4], "big"); tag = d[pos+4:pos+8]
        if tag == b"IHDR":
            w, h, depth, ctype = struct.unpack(">IIBB", d[pos+8:pos+18])
            assert (depth, ctype) == (8, 6), f"expected 8-bit RGBA, got {depth}/{ctype}"
        if tag == b"IDAT":
            idat += d[pos+8:pos+8+ln]
        pos += 12 + ln
    raw = zlib.decompress(idat)
    stride = w * 4
    out = bytearray(h * stride)
    prev = bytearray(stride)
    def paeth(a, b, c):
        p = a + b - c
        pa, pb, pc = abs(p-a), abs(p-b), abs(p-c)
        return a if pa <= pb and pa <= pc else (b if pb <= pc else c)
    for y in range(h):
        f = raw[y*(stride+1)]
        row = bytearray(raw[y*(stride+1)+1:(y+1)*(stride+1)])
        if f == 1:
            for i in range(4, stride): row[i] = (row[i] + row[i-4]) & 0xff
        elif f == 2:
            for i in range(stride): row[i] = (row[i] + prev[i]) & 0xff
        elif f == 3:
            for i in range(stride):
                a = row[i-4] if i >= 4 else 0
                row[i] = (row[i] + ((a + prev[i]) >> 1)) & 0xff
        elif f == 4:
            for i in range(stride):
                a = row[i-4] if i >= 4 else 0
                c = prev[i-4] if i >= 4 else 0
                row[i] = (row[i] + paeth(a, prev[i], c)) & 0xff
        out[y*stride:(y+1)*stride] = row
        prev = row
    return out, w, h

def tinted_cols(buf, w, x0, x1, y0, y1):
    """Columns in [x0,x1) with a bright, saturated pixel in the row band."""
    n = 0
    for x in range(x0, x1):
        for y in range(y0, y1):
            i = (y*w + x) * 4
            rgb = buf[i:i+3]
            if max(rgb) > 180 and max(rgb) - min(rgb) > 100:
                n += 1
                break
    return n

full, W, H = rgba(f"{sys.argv[1]}/full.png")
pinned, _, _ = rgba(f"{sys.argv[1]}/pinned.png")

# HP tick meter band (driver layout: x=30, y=h-100, width 300, height 24).
hp_full = tinted_cols(full, W, 30, 330, 620, 646)
hp_pinned = tinted_cols(pinned, W, 30, 330, 620, 646)
assert hp_full > 150, f"FAIL: full HP tick band missing ({hp_full} tinted cols)"
assert hp_pinned < hp_full * 0.6, \
    f"FAIL: 30% pin did not shrink the HP meter ({hp_pinned} vs {hp_full})"

# Compass strip band (template-authored x20 y65, 345x64 window).
compass = tinted_cols(full, W, 20, 365, 65, 129)
assert compass > 50, f"FAIL: compass strip band empty ({compass} tinted cols)"

print(f"PASS: HP tick cols {hp_full} -> {hp_pinned} after 30% pin; "
      f"compass {compass} cols")
PY

echo "M48.5 Fallout: New Vegas HUD smoke (DLC launch): PASS"
