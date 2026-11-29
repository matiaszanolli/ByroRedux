#!/usr/bin/env bash
# DT2 gate (#5367 Skyrim force-greet) — the procedure-tree PACK dialect,
# live.
#
#   1. Boot the Skyrim SE profile into WhiterunDragonsReach with a
#      player.
#   2. The authored-topic arm: install OrcGuardOutsideForcegreetPackage
#      0x000BBAA4 through `dialogue.forcegreet` — the Skyrim dialect
#      resolves the ForceGreet tree leaf's `Topic` data input
#      (PDTO type 0) and must report topic 000BBA8B.
#   3. The instance arm (#5511): install VigilantofStendarrForcegreet-
#      Daedric 0x000CD613 — a concrete package whose ForceGreet tree
#      lives on its 0x0003C1C4 PKCU template — and must resolve its own
#      PDTO topic 000B30FA through the template's leaf. 334 of the 339
#      Skyrim.esm force-greet packs are this shape.
#   4. The generic arm: install the topic-less ForceGreet package
#      0x0003C1C4 — authored with only the type-1 PDTO constant — and
#      must report the generic greeting.
#   5. Teleport the player beside Irileth (the walk-to-player step is
#      the shared, dt1-gated bridge; Dragonsreach's furniture stalls
#      the KCC walk, so the gate closes the distance directly) and
#      poll `dialogue.status` until the conversation opens on
#      `DialogueGenericHello` — no activation anywhere.
#   6. Irileth's greeting plays its .fuz audio and mouth poses. The head
#      returns to neutral at the end and when the longer reply is interrupted.
set -euo pipefail
source "$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)/lib/fixture.sh"

PORT="${BYRO_DEBUG_PORT:-19879}"
TIMEOUT="${BYROREDUX_SMOKE_TIMEOUT:-300}"
LOG_DIR="$(mktemp -d /tmp/byro-dt2.XXXXXX)"
engine_pid=""

stop_engine() {
    if [[ -n "$engine_pid" ]]; then
        local child
        child=$(pgrep -P "$engine_pid" -x byroredux || true)
        kill -TERM "${child:-$engine_pid}" 2>/dev/null || true
        wait "$engine_pid" 2>/dev/null || true
        engine_pid=""
    fi
}
trap stop_engine EXIT
trap 'exit 130' INT
trap 'exit 143' TERM

fail() {
    echo "smoke[dt2-skyrim-forcegreet]: FAIL -- $*" >&2
    echo "artifacts: $LOG_DIR" >&2
    exit 1
}

# #5427 — the SKIP≠PASS contract every per-game gate honours: a runner
# without the game's data measures nothing (exit 77, never a pass),
# before any port or build work.
DATA="${BYROREDUX_SKYRIMSE_DATA:-/mnt/data/SteamLibrary/steamapps/common/Skyrim Special Edition/Data}"
for f in "Skyrim.esm" "Skyrim - Meshes0.bsa" "Skyrim - Textures0.bsa" "Skyrim - Voices_en0.bsa"; do
    if [ ! -f "$DATA/$f" ]; then
        echo "smoke[dt2-skyrim-forcegreet]: SKIP -- missing $DATA/$f"
        exit 77
    fi
done
if ss -ltn "sport = :$PORT" | grep -q LISTEN; then
    fail "port $PORT already occupied; refusing to attach to another session"
fi

cargo build --release --offline --quiet -p byroredux -p byro-dbg \
    || fail "release build failed"

python3 - "$DATA" > "$LOG_DIR/profiles.toml" <<'PY'
import json
import sys

print("[roots]")
print(f"skyrim_se = {json.dumps(sys.argv[1], ensure_ascii=False)}")
PY

debug_command() {
    timeout "$TIMEOUT" env BYRO_DEBUG_PORT="$PORT" target/release/byro-dbg \
        >"$2" 2>&1 <<EOF
$1
.quit
EOF
}

wait_status() {
    local pattern="$1" deadline=$((SECONDS + TIMEOUT))
    until grep -Fq "$pattern" "$LOG_DIR/status.log" 2>/dev/null; do
        kill -0 "$engine_pid" 2>/dev/null || fail "engine exited waiting for $pattern"
        (( SECONDS < deadline )) || fail "timeout waiting for $pattern"
        sleep 1
        debug_command 'dialogue.status' "$LOG_DIR/status.log" >/dev/null 2>&1 || true
    done
}

env BYRO_DEBUG_PORT="$PORT" BYRO_DEBUG_SERVER=1 BYRO_PROFILES="$LOG_DIR/profiles.toml" \
    BYROREDUX_SETTINGS_PATH="$LOG_DIR/settings.toml" \
    RUST_LOG="warn,byroredux=info,byroredux::systems::dialogue_face=debug" \
    "${SMOKE_HEADLESS[@]}" target/release/byroredux \
    --game skyrim_se --cell WhiterunDragonsReach \
    --sounds-bsa "$DATA/Skyrim - Voices_en0.bsa" \
    --player --bench-frames 30 --bench-hold \
    >"$LOG_DIR/session.stdout" 2>"$LOG_DIR/session.stderr" &
engine_pid=$!
wait_log() {
    local file="$1" pattern="$2" after="${3:-0}" limit="${4:-$TIMEOUT}"
    local deadline=$((SECONDS + limit))
    until awk -v after="$after" -v pattern="$pattern" \
        'NR > after && index($0, pattern) { found = 1 } END { exit !found }' "$file"; do
        kill -0 "$engine_pid" 2>/dev/null || fail "engine exited waiting for $pattern"
        (( SECONDS < deadline )) || fail "timeout waiting for $pattern"
        sleep 0.25
    done
}
engine_log="$LOG_DIR/session.stderr"
wait_log "$engine_log" 'bench-hold:'
if grep -Fq 'AudioManager init failed' "$engine_log"; then
    echo "smoke[dt2-skyrim-forcegreet]: SKIP -- no working audio device; artifacts: $LOG_DIR"
    exit 77
fi
sleep 2

# Irileth — the deterministic Dragonsreach ACHR the gate drives.
debug_command 'find("Irileth")' "$LOG_DIR/find.log" || fail 'find unavailable'
entity="$(grep -oE 'Entity [0-9]+' "$LOG_DIR/find.log" | head -1 | cut -d' ' -f2 || true)"
[[ -n "$entity" ]] || fail "Irileth entity not found in the loaded cell"
echo "smoke[dt2-skyrim-forcegreet]: Irileth entity=$entity"

# ── The authored-topic arm ─────────────────────────────────────────
debug_command "dialogue.forcegreet $entity 0x000BBAA4" "$LOG_DIR/author.log" \
    || fail 'author-topic install unavailable'
grep -Fq 'topic 000BBA8B' "$LOG_DIR/author.log" \
    || fail "the ForceGreet leaf's Topic input must resolve 000BBA8B: $(sed -n '1,5p' "$LOG_DIR/author.log")"
echo "smoke[dt2-skyrim-forcegreet]: authored-topic arm PASS — PDTO topic resolved"

# ── The template-instance arm (#5511) ──────────────────────────────
# A concrete package: no tree of its own, PKCU 0x0003C1C4 carrying the
# ForceGreet leaf, and its own PDTO topic at the leaf's input index.
debug_command "dialogue.forcegreet $entity 0x000CD613" "$LOG_DIR/instance.log" \
    || fail 'instance install unavailable'
grep -Fq 'topic 000B30FA' "$LOG_DIR/instance.log" \
    || fail "the instance's own PDTO topic must resolve through the template leaf (000B30FA): $(sed -n '1,5p' "$LOG_DIR/instance.log")"
echo "smoke[dt2-skyrim-forcegreet]: instance arm PASS — template leaf + own PDTO resolved"

# ── The generic arm + the open ─────────────────────────────────────
# Irileth does not own the Orc-guard topic's lines (its INFO conditions
# are authored for the guard), so the open leg installs the topic-less
# package: its line is the master's generic hello, the same authored
# remainder shape as FNV's PKDD-less packages.
debug_command "dialogue.forcegreet $entity 0x0003C1C4" "$LOG_DIR/generic.log" \
    || fail 'generic install unavailable'
grep -Fq 'topic generic greeting' "$LOG_DIR/generic.log" \
    || fail "the topic-less ForceGreet package must greet generically: $(sed -n '1,5p' "$LOG_DIR/generic.log")"
echo "smoke[dt2-skyrim-forcegreet]: generic arm PASS — topic-less package resolves the greeting"

debug_command 'cam.pos -250 40 -2840' "$LOG_DIR/tp.log" >/dev/null 2>&1 || true
wait_status 'DialogueGenericHello'
echo "smoke[dt2-skyrim-forcegreet]: open PASS — conversation opened with no activation"

# Skyrim can choose among several authored generic greetings. Pin the INFO
# selected for Irileth this session and let its single segment play out.
grep -Fq "npc $entity:" "$LOG_DIR/status.log" || fail 'the greeting belongs to a different speaker'
greeting_info=$(grep -oE 'info 0x[0-9A-Fa-f]+' "$LOG_DIR/status.log" | head -1 | cut -d' ' -f2 || true)
[[ -n "$greeting_info" ]] || fail 'the greeting has no authored INFO'
printf -v greeting_info '0x%08X' "$greeting_info"
applied="dialogue face: speaker $entity applied phoneme weights"
neutral="dialogue face: speaker $entity returned to neutral"
wait_log "$engine_log" "voice line info $greeting_info -> 1 segment(s)"
wait_log "$engine_log" "$applied"
wait_log "$engine_log" "$neutral"
echo "smoke[dt2-skyrim-forcegreet]: greeting PASS — embedded LIP $greeting_info played and the mouth returned to neutral"

# ── Phase P (M48 GUI-PAGE-004, #6666): the conversation on the game's own movie ──
# Q1: Skyrim's dialogue menu runs on `interface\dialoguemenu.swf` (S1) once its host calls are
# served; the registry shows the menu open on that movie, and the presented line is the one the
# native page would show — the speaker named, the list mode, the speaking cue (dt1's Phase P).
debug_command 'ui.menus' "$LOG_DIR/menus.log" >/dev/null 2>&1 || fail 'ui.menus unavailable'
grep -Eq 'Dialogue Menu code=- surface=movie interface.+dialoguemenu\.swf' "$LOG_DIR/menus.log" \
    || fail "Phase P: the conversation is not on the dialogue movie: $(sed -n '1,6p' "$LOG_DIR/menus.log")"
# Select "What does a Housecarl do?" for the interruption leg.
topic=0x093122
grep -Fq "offers topic $topic " "$LOG_DIR/status.log" || fail 'Phase P: the greeting omits the Housecarl topic'
before_reply=$(wc -l < "$engine_log")
debug_command "dialogue.select $topic" "$LOG_DIR/select.log" >/dev/null 2>&1 || fail 'dialogue.select unavailable'
wait_log "$engine_log" 'voice line info 0x00093129 -> 3 segment(s)' "$before_reply"
wait_log "$engine_log" "$applied" "$before_reply"
debug_command 'dialogue.status' "$LOG_DIR/page.log" >/dev/null 2>&1 || fail 'dialogue.status unavailable'
sed -i 's/\\n/\n/g' "$LOG_DIR/page.log"
page="$(grep -E '^page: ' "$LOG_DIR/page.log" | head -1 || true)"
[[ -n "$page" ]] || fail "Phase P: no page snapshot in dialogue.status: $(sed -n '1,8p' "$LOG_DIR/page.log")"
grep -Fq "speaker 'Irileth'" <<<"$page" || fail "Phase P: the movie's speaker is not named: $page"
grep -Eq 'list=(replies|topics)' <<<"$page" || fail "Phase P: no list mode: $page"
grep -Fq 'speaking=true' <<<"$page" || fail "Phase P: the speaking cue is off right after the topic's answer started: $page"
grep -Fq 'voiced=true' <<<"$page" || fail "Phase P: the topic's answer is missing its voice: $page"
grep -Fq 'Dialogue Menu opened as movie' "$LOG_DIR/session.stderr" \
    || fail "Phase P: no dialogue movie open line in the log"
echo "smoke[dt2-skyrim-forcegreet]: Phase P PASS — $page, on interface\dialoguemenu.swf"

before_end=$(wc -l < "$engine_log")
debug_command 'dialogue.end' "$LOG_DIR/end.log" || fail 'dialogue.end unavailable'
grep -Fq "ended the conversation with npc $entity" "$LOG_DIR/end.log" \
    || fail 'the reply was not open for interruption'
wait_log "$engine_log" "$neutral" "$before_end" 3
echo "smoke[dt2-skyrim-forcegreet]: PASS — Skyrim force-greet and lip-sync live; artifacts: $LOG_DIR"
