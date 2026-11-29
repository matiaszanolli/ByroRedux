#!/usr/bin/env bash
# DT1 gate (#5367) — dialogue greeting and mouth animation on FNV and FO3.
#
#   1. Activate Doc Mitchell in his house or Gob in Moriarty's Saloon.
#   2. Verify the authored greeting, visible cue, and return to neutral.
#   3. On FO3, interrupt a second greeting and verify the mouth resets.
#      On FNV, install the authored Dialogue-procedure PACK
#      0x000613BB (`CitGunnyGreetPlayer`, PKDD topic 0x000000C8) via
#      `dialogue.forcegreet` — the NPC walks to the player and opens
#      the conversation with the package's topic WITHOUT any
#      activation, through the same selection path.
set -euo pipefail
# The shared harness, for its Xvfb wrapper: the engine runs headless and never
# opens a window on the desktop it is started from (closing one ended the gate).
source "$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)/lib/fixture.sh"

PORT="${BYRO_DEBUG_PORT:-19878}"
TIMEOUT="${BYROREDUX_SMOKE_TIMEOUT:-300}"
LOG_DIR="$(mktemp -d /tmp/byro-dt1.XXXXXX)"
engine_pid=""

stop_engine() {
    if [[ -n "$engine_pid" ]]; then
        kill -TERM "$engine_pid" 2>/dev/null || true
        wait "$engine_pid" 2>/dev/null || true
        engine_pid=""
        # The pid is the xvfb-run wrapper; the engine is the port's listener.
        local orphan
        orphan=$(ss -tlnp 2>/dev/null | grep ":$PORT " | grep -oP 'pid=\K[0-9]+' | head -1 || true)
        [[ -z "$orphan" ]] || kill "$orphan" 2>/dev/null || true
        for _ in {1..20}; do
            ss -Hltn "sport = :$PORT" | grep -q LISTEN || break
            sleep 0.25
        done
    fi
}
trap stop_engine EXIT
trap 'exit 130' INT
trap 'exit 143' TERM

fail() {
    echo "smoke[dt1-dialogue-layers]: FAIL -- $*" >&2
    echo "artifacts: $LOG_DIR" >&2
    exit 1
}

# #5429 — Gob's voiced GREETING is the FO3 activation and lip-sync fixture.
GAME="${1:-fnv}"
case "$GAME" in
    fnv)
        DATA="${BYROREDUX_FNV_DATA:-/mnt/data/SteamLibrary/steamapps/common/Fallout New Vegas/Data}"
        MASTER=FalloutNV.esm
        VOICE_ARCHIVE="Fallout - Voices1.bsa"
        CELL=GSDocMitchellHouse
        ACTOR=DocMitchell
        SPEAKER="Doc Mitchell"
        INFO=0x00107222
        ;;
    fo3)
        DATA="${BYROREDUX_FO3_DATA:-/mnt/data/SteamLibrary/steamapps/common/Fallout 3 goty/Data}"
        MASTER=Fallout3.esm
        VOICE_ARCHIVE="Fallout - MenuVoices.bsa"
        CELL=MegatonMoriartysSaloon
        ACTOR=Gob
        SPEAKER=Gob
        INFO=0x0008726D
        ;;
    *)
        echo "smoke[dt1-dialogue-layers]: FAIL -- unknown game '$1' (fnv|fo3)" >&2
        exit 2
        ;;
esac

# #5427 — the SKIP≠PASS contract every per-game gate honours: a runner
# without the game's data measures nothing (exit 77, never a pass),
# before any port or build work.
for f in "$MASTER" "Fallout - Meshes.bsa" "Fallout - Textures.bsa" "$VOICE_ARCHIVE"; do
    if [ ! -f "$DATA/$f" ]; then
        echo "smoke[dt1-dialogue-layers]: SKIP -- missing $DATA/$f"
        exit 77
    fi
done

if ss -ltn "sport = :$PORT" | grep -q LISTEN; then
    fail "port $PORT already occupied; refusing to attach to another session"
fi

cargo build --release --offline --quiet -p byroredux -p byro-dbg \
    || fail "release build failed"

# Boot from the same Data directory the gate checks, using the shipped
# game's archive list without the user's local profile overrides.
python3 - "$GAME" "$DATA" > "$LOG_DIR/profiles.toml" <<'PY'
import json
import sys

print("[roots]")
print(f"{sys.argv[1]} = {json.dumps(sys.argv[2], ensure_ascii=False)}")
PY

debug_command() {
    timeout "$TIMEOUT" env BYRO_DEBUG_PORT="$PORT" target/release/byro-dbg \
        >"$2" 2>&1 <<EOF
$1
.quit
EOF
}

wait_log() {
    local file="$1" pattern="$2" limit="${3:-$TIMEOUT}"
    local deadline=$((SECONDS + limit))
    until grep -Fq -- "$pattern" "$file"; do
        kill -0 "$engine_pid" 2>/dev/null || fail "engine exited waiting for $pattern"
        (( SECONDS < deadline )) || fail "timeout waiting for $pattern"
        sleep 0.25
    done
}

start_engine() {
    local label="$1"
    env BYRO_DEBUG_PORT="$PORT" BYRO_DEBUG_SERVER=1 BYRO_PROFILES="$LOG_DIR/profiles.toml" \
        BYROREDUX_SETTINGS_PATH="$LOG_DIR/settings.toml" \
        RUST_LOG="warn,byroredux::asset_provider=info,byroredux::systems::dialogue_voice=info,byroredux::systems::dialogue_face=debug" \
        "${SMOKE_HEADLESS[@]}" target/release/byroredux \
        --game "$GAME" --cell "$CELL" \
        --player --bench-frames 30 --bench-hold \
        >"$LOG_DIR/$label.stdout" 2>"$LOG_DIR/$label.stderr" &
    engine_pid=$!
    wait_log "$LOG_DIR/$label.stderr" 'bench-hold:'
    # Let Start Game Enabled quests install and conditions settle.
    sleep 2
}

activate_speaker() {
    local label="$1"
    debug_command "find(\"$ACTOR\")" "$LOG_DIR/$label.find.log" || fail 'find unavailable'
    entity="$(grep -oE 'Entity [0-9]+' "$LOG_DIR/$label.find.log" | head -1 | cut -d' ' -f2 || true)"
    [[ -n "$entity" ]] || fail "$ACTOR entity not found in the loaded cell"
    echo "smoke[dt1-dialogue-layers]: $ACTOR entity=$entity"
    debug_command "script.activate $entity" "$LOG_DIR/$label.activate.log" || fail 'activation unavailable'
}

start_engine session

# ── Phase G: the quest-less activation greets ─────────────────────
activate_speaker session
# Doc Mitchell's authored `onActivate` ObScript consumes the activation
# and re-queues a native one for the dialogue consumer, so the greeting
# lands a few frames after `script.activate` returns (#6055). A
# `dialogue.status` read in the same debug drain races it; poll instead.
deadline=$((SECONDS + TIMEOUT))
: > "$LOG_DIR/greet.log"
until grep -Fq "topic 0x0000C8" "$LOG_DIR/greet.log" 2>/dev/null; do
    (( SECONDS < deadline )) || break
    kill -0 "$engine_pid" 2>/dev/null || fail "engine exited during activation"
    sleep 0.5
    debug_command 'dialogue.status' "$LOG_DIR/greet.log" >/dev/null 2>&1 || true
done
grep -Fq "topic 0x0000C8" "$LOG_DIR/greet.log" \
    || fail "Phase G: activation did not open the generic GREETING topic: $(sed -n '1,8p' "$LOG_DIR/greet.log")"
grep -Fq 'npc '"$entity" "$LOG_DIR/greet.log" \
    || fail "Phase G: no selection stamped on $ACTOR"
echo "smoke[dt1-dialogue-layers]: Phase G PASS — quest-less activation greets"

# ── Phase V: the greeted line carries its authored voice ──────────
# Pinned INFOs bring their Ogg and same-stem LIP from the voice archive.
wait_log "$LOG_DIR/session.stderr" "voice line info $INFO "
wait_log "$LOG_DIR/session.stderr" "dialogue face: speaker $entity applied phoneme weights"
echo "smoke[dt1-dialogue-layers]: Phase V PASS — greeting voice and FaceGen phoneme weights applied"

# ── Phase P: the page's presentation of the open line (M43) ───────
# `dialogue.status` ends with the snapshot the native page is drawn from: the speaker, the speaking cue
# (on while the line is presented — the voice duration, else the subtitle estimate), whether real voice
# plays, whether the list is the line's replies or the topic menu, and the topics already said.
read_page() {  # byro-dbg prints a multi-line reply as one quoted string with literal \n
    debug_command 'dialogue.status' "$LOG_DIR/page.log" >/dev/null 2>&1 || return 1
    sed -i 's/\\n/\n/g' "$LOG_DIR/page.log"
}
read_page || fail 'dialogue.status unavailable'
page="$(grep -E '^page: ' "$LOG_DIR/page.log" | head -1 || true)"
[[ -n "$page" ]] || fail "Phase P: no page snapshot in dialogue.status: $(sed -n '1,8p' "$LOG_DIR/page.log")"
grep -Fq "speaker '$SPEAKER'" <<<"$page" || fail "Phase P: the page does not name the speaker: $page"
grep -Eq 'list=(replies|topics)' <<<"$page" || fail "Phase P: no list mode: $page"
grep -Fq 'speaking=true' <<<"$page" || fail "Phase P: the speaking cue is off right after the greeting: $page"
grep -Fq 'voiced=true' <<<"$page" || fail "Phase P: the greeting is missing its voice: $page"
# M48 GUI-PAGE-004 (#6666) — Q1: the conversation runs on the game's dialogue document (S2).
debug_command 'ui.menus' "$LOG_DIR/menus.log" >/dev/null 2>&1 || fail 'ui.menus unavailable'
grep -Eq 'DialogMenu code=1009 surface=menuxml menus.+dialog.+dialog_menu\.xml' "$LOG_DIR/menus.log" \
    || fail "Phase P: the conversation is not on the dialogue document: $(sed -n '1,8p' "$LOG_DIR/menus.log")"
deadline=$((SECONDS + 90))
# A Goodbye line closes the page. A line that keeps the conversation open turns off the speaking cue.
cue_ended() { grep -Fq 'speaking=false' "$LOG_DIR/page.log" || ! grep -Eq '^page: ' "$LOG_DIR/page.log"; }
until cue_ended; do
    (( SECONDS < deadline )) || fail "Phase P: the speaking cue never ended: $(grep -E '^page: ' "$LOG_DIR/page.log" | head -1)"
    sleep 2
    read_page || true
done
wait_log "$LOG_DIR/session.stderr" "dialogue face: speaker $entity returned to neutral"
echo "smoke[dt1-dialogue-layers]: Phase P PASS — $page, on menus\\dialog\\dialog_menu.xml; the cue ended with the line"

if [[ "$GAME" == fo3 ]]; then
    # Gob's follow-up greeting is under a second long. Reboot to cut the
    # same six-second authored greeting before it reaches natural completion.
    stop_engine
    start_engine interrupt
    activate_speaker interrupt
    wait_log "$LOG_DIR/interrupt.stderr" "voice line info $INFO "
    wait_log "$LOG_DIR/interrupt.stderr" "dialogue face: speaker $entity applied phoneme weights"
    read_page || fail 'dialogue.status unavailable before interruption'
    grep -Fq 'speaking=true' "$LOG_DIR/page.log" || fail 'greeting ended before the interruption'
    debug_command 'dialogue.end' "$LOG_DIR/interrupt.log" || fail 'dialogue.end unavailable'
    grep -Fq "ended the conversation with npc $entity" "$LOG_DIR/interrupt.log" \
        || fail 'dialogue was not open for interruption'
    wait_log "$LOG_DIR/interrupt.stderr" "dialogue face: speaker $entity returned to neutral" 3
    echo "smoke[dt1-dialogue-layers]: FO3 PASS — Gob's mouth reset on completion and interruption"
    stop_engine
    echo "artifacts: $LOG_DIR"
    exit 0
fi

# ── Phase F: the force-greet package opens without activation ─────
# Let the greeting settle before installing the force-greet package.
sleep 2
debug_command "dialogue.forcegreet $entity 0x000613BB" "$LOG_DIR/install.log" \
    || fail 'force-greet install unavailable'
grep -Fq 'force-greet installed' "$LOG_DIR/install.log" \
    || fail "force-greet install rejected: $(cat "$LOG_DIR/install.log")"

# The NPC walks to the player (KCC-stepped, walk speed) and the
# conversation opens with the package's topic. Poll for it.
deadline=$((SECONDS + TIMEOUT))
until grep -Fq "topic 0x0000C8" "$LOG_DIR/fg.status" 2>/dev/null; do
    (( SECONDS < deadline )) || fail "Phase F: the force-greet never opened the conversation"
    kill -0 "$engine_pid" 2>/dev/null || fail "engine exited during force-greet"
    sleep 1
    debug_command 'dialogue.status' "$LOG_DIR/fg.status" >/dev/null 2>&1 || true
done
echo "smoke[dt1-dialogue-layers]: Phase F PASS — PACK-driven conversation opened without activation"

stop_engine
echo "smoke[dt1-dialogue-layers]: PASS — G + F live; artifacts: $LOG_DIR"
