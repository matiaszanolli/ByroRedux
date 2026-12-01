#!/usr/bin/env bash
# #7631 — a smoke gate stops only what it launched, and never starts on a taken
# debug port. Many gates used to kill whatever listened on that port, which
# could be the user's own engine. CI-safe: no game data, no engine; every
# process this check signals or expects to survive is one it started.

set -euo pipefail

ROOT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
SMOKE_DIR="${SMOKE_DIR:-$ROOT_DIR/docs/smoke-tests}"
TMP="$(mktemp -d /tmp/byro-smoke-lifecycle.XXXXXX)"
STARTED=()
cleanup() {
    local pid
    for pid in "${STARTED[@]}"; do
        pkill -KILL -P "$pid" 2>/dev/null || true
        kill -KILL "$pid" 2>/dev/null || true
    done
    rm -rf "$TMP"
}
trap cleanup EXIT

fail() {
    echo "smoke-engine-lifecycle: FAIL -- $*" >&2
    exit 1
}

# --- static: the rules every gate keeps --------------------------------------

# Naming the process behind a socket is how a gate came to kill a stranger.
if grep -rnE --include='*.sh' '\bss +-[a-zA-Z]*p[a-zA-Z]*\b|\bfuser\b|\blsof\b' "$SMOKE_DIR"; then
    fail "a gate looks up the process behind a port; stop engines with smoke_stop_engine (lib/engine_process.sh)"
fi

mapfile -t STOPPERS < <(grep -rlE --include='*.sh' '^[[:space:]]*smoke_stop_engine "' "$SMOKE_DIR" | sort)
((${#STOPPERS[@]} >= 20)) || fail "expected the gates to stop engines through smoke_stop_engine, found ${#STOPPERS[@]}"
for script in "${STOPPERS[@]}"; do
    grep -qE '^[[:space:]]*smoke_require_free_port "' "$script" \
        || fail "$(basename "$script") never calls smoke_require_free_port"
done

# --- behaviour: the shared helper --------------------------------------------

# shellcheck source=/dev/null
source "$SMOKE_DIR/lib/engine_process.sh"

# A listener no gate launched: stands in for the user's engine.
python3 -c '
import socket, time
s = socket.socket()
s.bind(("127.0.0.1", 0))
s.listen(16)
print(s.getsockname()[1], flush=True)
time.sleep(600)
' >"$TMP/port" &
FOREIGN=$!
STARTED+=("$FOREIGN")
for _ in {1..50}; do
    [[ -s "$TMP/port" ]] && break
    sleep 0.1
done
PORT="$(cat "$TMP/port")"
[[ -n "$PORT" ]] || fail "the dummy listener did not start"
foreign_survived() { smoke_alive "$FOREIGN" || fail "$1 killed a process it did not launch"; }

child_of() { # <pid> <count>: wait for the children, print them
    local _
    for _ in {1..50}; do
        (($(smoke_descendants "$1" | wc -l) >= $2)) && break
        sleep 0.1
    done
    smoke_descendants "$1"
}

status=0
output="$( (smoke_require_free_port "$PORT") 2>&1)" || status=$?
[[ $status == 1 && "$output" == *"refusing to attach"* ]] \
    || fail "a taken port was not refused (status $status): $output"
foreign_survived smoke_require_free_port

smoke_stop_engine ""
foreign_survived "smoke_stop_engine with nothing launched"

# The engine launched directly: `$!` is the engine.
sleep 60 &
direct=$!
STARTED+=("$direct")
smoke_stop_engine "$direct"
smoke_alive "$direct" && fail "a directly launched process was left running"
foreign_survived smoke_stop_engine

# The xvfb-run shape: a wrapper that runs the engine in the foreground beside
# its X server and shuts the server down itself once the engine has exited.
cp "$(command -v bash)" "$TMP/Xvfb"
mkfifo "$TMP/never"
sh -c '"$1/Xvfb" -c "read -r _ <>$1/never" & server=$!
       sleep 60
       echo cleaned >"$1/wrapper-cleaned"; kill $server; wait $server' sh "$TMP" &
wrapper=$!
STARTED+=("$wrapper")
mapfile -t tree < <(child_of "$wrapper" 2)
((${#tree[@]} >= 2)) || fail "the fake wrapper did not start its two children"
STARTED+=("${tree[@]}")
smoke_stop_engine "$wrapper"
for pid in "$wrapper" "${tree[@]}"; do
    smoke_alive "$pid" && fail "pid $pid under the wrapper was left running"
done
[[ -f "$TMP/wrapper-cleaned" ]] || fail "the wrapper was stopped before it could shut its X server down"
foreign_survived smoke_stop_engine

# A process that ignores TERM is killed after the grace period.
sh -c 'trap "" TERM; sleep 60; :' &
stubborn=$!
STARTED+=("$stubborn")
mapfile -t tree < <(child_of "$stubborn" 1)
STARTED+=("${tree[@]}")
SMOKE_STOP_GRACE=1 smoke_stop_engine "$stubborn"
for pid in "$stubborn" "${tree[@]}"; do
    smoke_alive "$pid" && fail "pid $pid ignored TERM and was not killed"
done
foreign_survived smoke_stop_engine

# --- end to end: the reported failure ----------------------------------------

# p5 refuses a taken port before it needs a binary, so empty stand-in data
# files take it that far. It then exits through its cleanup trap, which is
# where it used to kill the port holder it had just refused.
(
    # shellcheck source=/dev/null
    source "$SMOKE_DIR/fixtures/fnv.env"
    for file in "${FIXTURE_REQUIRED_FILES[@]}"; do
        mkdir -p "$(dirname "$TMP/data/$file")"
        : >"$TMP/data/$file"
    done
)
status=0
output="$(BYROREDUX_FNV_DATA="$TMP/data" BYRO_DEBUG_PORT="$PORT" \
    timeout 60 "$SMOKE_DIR/p5-fnv-quest-persistence.sh" fnv 2>&1)" || status=$?
[[ $status == 1 && "$output" == *"refusing to attach"* ]] \
    || fail "p5-fnv-quest-persistence did not refuse the taken port (status $status): $output"
sleep 1
foreign_survived "p5-fnv-quest-persistence after refusing the port"

echo "smoke-engine-lifecycle: PASS -- ${#STOPPERS[@]} files stop only what they launched"
