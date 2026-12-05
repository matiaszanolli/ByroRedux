#!/usr/bin/env bash
# #7631, #7660 — a smoke harness stops only what it launched, never starts on a
# taken debug port, and sends nothing to an engine it did not launch. Many gates
# used to kill whatever listened on their port, and one sent it `engine.quit`;
# either could be the user's own engine. CI-safe: no game data, no engine; every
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

# #7660 — over every harness that launches an engine, shell and Python alike.
python3 -I - "$ROOT_DIR" "$SMOKE_DIR" <<'PY' || fail "a harness breaks a debug-port rule (above)"
import re, sys
from pathlib import Path

root, smoke = Path(sys.argv[1]), Path(sys.argv[2])
files = [*smoke.glob("*.sh"), *smoke.glob("lib/*.sh"), *(root / "scripts").glob("**/*.sh"),
         *(root / "scripts").glob("**/*.py")]
files = sorted(f for f in files if not f.name.startswith("check-"))
# What an engine prints when `--bench-hold` finds its port taken.
refusal = "bench-hold-unavailable: the debug server could not bind 127.0.0.1:1 (x). Exiting instead of holding open."
problems = []


def code(path):
    return "\n".join(l for l in path.read_text().split("\n") if not l.lstrip().startswith("#"))


def with_libs(path, seen):
    if path not in seen:
        seen[path] = code(path)
        for lib in re.findall(r"^\s*(?:source|\.)\s+.*?(lib/[\w.-]+\.sh)", seen[path], re.M):
            if lib not in ("lib/fixture.sh", "lib/engine_process.sh"):
                with_libs(smoke / lib, seen)
    return seen


checked = 0
for path in files:
    text = code(path)
    name = path.relative_to(root) if path.is_relative_to(root) else path.name
    # A readiness test loose enough to accept the refusal.
    for line in text.split("\n"):
        if "bench-hold" in line and re.search(r"grep|\brg\b|wait_|\bin\b.*(read_text|log)", line):
            for pattern in re.findall(r"""["'](\^?bench-hold[^"']*)["']""", line):
                if pattern.lstrip("^") in refusal:
                    problems.append(f"{name}: readiness test accepts the refusal line: {line.strip()}")
    # Python that opts an engine into the debug server checks the port (each
    # launch's own), or reserves a free one.
    if re.search(r"""BYRO_DEBUG_SERVER=["']1["'],""", text):
        checked += 1
        if "port_refusal(" not in text and 'bind(("127.0.0.1", 0))' not in text:
            problems.append(f"{name}: launches an engine from Python without port_refusal or a reserved port")
        continue
    if path.suffix != ".sh":
        continue
    whole = "\n".join(with_libs(path, {}).values())
    talks = re.search(r"byro-dbg|\$\{?DEBUG_BIN|debug_command\b|\$\{?debugger\b", whole)
    if talks and ("--bench-hold" in whole or "BYRO_DEBUG_SERVER=1" in whole):
        checked += 1
        if not re.search(r"""^\s*(smoke_require_free_port "|if ss -ltn "sport = :)""", whole, re.M):
            problems.append(f"{name}: launches an engine and talks to its port without a free-port check")

if checked < 80:
    problems.append(f"only {checked} harnesses recognised; the scan no longer sees them")
# #7587 -- the exterior matrix, the ground-cover reference captures, and the water and day-night gates judge
# an image or a population, so a persisted `render.*` setting on the developer's machine must not reach them.
# Each launches its engine with its own `BYROREDUX_SETTINGS_PATH` (the other harnesses that still read the
# persisted file are not on this list).
for rel in ("docs/smoke-tests/m-exteriors.sh", "docs/smoke-tests/w1-water-traversal.sh",
            "docs/smoke-tests/w2-dynamic-water.sh", "docs/smoke-tests/m34-day-night.sh",
            "scripts/renderer-eval-groundcover.sh"):
    if "BYROREDUX_SETTINGS_PATH" not in code(root / rel):
        problems.append(f"{rel}: launches an engine without its own BYROREDUX_SETTINGS_PATH (reads the persisted settings)")
# The engine lines the harnesses depend on.
for source, needle in (("byroredux/src/app_events.rs", "bench-hold: engine held open"),
                       ("byroredux/src/main.rs", "bench-hold-unavailable: "),
                       ("byroredux/src/main.rs", "Debug server failed to bind")):
    if needle not in (root / source).read_text():
        problems.append(f"{source} no longer prints {needle!r}, which the harnesses depend on")
for problem in problems:
    print(f"smoke-engine-lifecycle: {problem}", file=sys.stderr)
if not problems:
    print(f"smoke-engine-lifecycle: {checked} harnesses hold the debug-port rules")
sys.exit(1 if problems else 0)
PY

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

# --- the Python harnesses (#7660) ---------------------------------------------

python3 -I - "$SMOKE_DIR/lib" "$PORT" <<'PY' || fail "engine_process.py does not refuse a taken port"
import socket, sys
sys.path.insert(0, sys.argv[1])
from engine_process import HELD_NOTICE, port_refusal
assert "refusing to attach" in (port_refusal(int(sys.argv[2]), wait_s=0.2) or ""), "a taken port passed"
with socket.socket() as s:
    s.bind(("127.0.0.1", 0))
    free = s.getsockname()[1]
assert port_refusal(free, wait_s=0.2) is None, "a free port was refused"
assert HELD_NOTICE not in "bench-hold-unavailable: the debug server could not bind"
PY
foreign_survived port_refusal

# An engine that, like a real one on a taken port, prints the refusal and exits;
# and a byro-dbg that records whatever it is sent.
cat >"$TMP/engine" <<EOF
#!/bin/sh
echo "\$BYRO_DEBUG_PORT" >>"$TMP/launched"
echo "bench-hold-unavailable: the debug server could not bind 127.0.0.1:\$BYRO_DEBUG_PORT. Exiting instead of holding open."
exit 2
EOF
cat >"$TMP/dbg" <<EOF
#!/bin/sh
{ echo "port \$BYRO_DEBUG_PORT"; cat; } >>"$TMP/sent"
EOF
chmod +x "$TMP/engine" "$TMP/dbg"

# interior-shafts-content gives cell i the port PORT0 + i and used to check only
# PORT0, take the refusal for readiness and always send `engine.quit`. With the
# dummy listener on cell 1's port: nothing may be sent anywhere, and cell 1 is
# refused before anything is launched. --inventory-only otherwise exits 0, so
# the FAIL has to come from the refusal. CI has no numpy or Pillow and the run
# reads no image, so a `python3` that supplies empty stand-ins goes on PATH.
mkdir -p "$TMP/bin" "$TMP/stubs/PIL" "$TMP/interior"
printf 'def __getattr__(name):\n    return lambda *args, **kwargs: None\n' >"$TMP/stubs/numpy.py"
: >"$TMP/stubs/PIL/__init__.py"
: >"$TMP/stubs/PIL/Image.py"
cat >"$TMP/bin/python3" <<EOF
#!/bin/sh
[ "\$1" = -I ] && shift
PYTHONPATH="$TMP/stubs" exec "$(command -v python3)" -B "\$@"
EOF
chmod +x "$TMP/bin/python3"
status=0
PATH="$TMP/bin:$PATH" DISPLAY=:0 BYRO_INTERIOR_PORT=$((PORT - 1)) BYRO_INTERIOR_BIN="$TMP/engine" \
    BYRO_INTERIOR_DBG="$TMP/dbg" BYRO_INTERIOR_OUT="$TMP/interior" \
    timeout 120 "$SMOKE_DIR/interior-shafts-content.sh" fnv --inventory-only >"$TMP/interior.log" 2>&1 || status=$?
[[ ! -e "$TMP/sent" ]] \
    || fail "interior-shafts-content sent commands to a port its engine never held: $(tr '\n' ' ' <"$TMP/sent" | head -c 300)"
grep -qx "$((PORT - 1))" "$TMP/launched" \
    || fail "interior-shafts-content launched no cell: $(tail -5 "$TMP/interior.log")"
grep -qx "$PORT" "$TMP/launched" && fail "interior-shafts-content launched a cell on a taken port"
grep -q "port $PORT already occupied" "$TMP/interior/results.json" \
    || fail "interior-shafts-content did not report the taken port (status $status): $(tail -5 "$TMP/interior.log")"
[[ $status == 1 ]] || fail "interior-shafts-content with a taken port exited $status, not FAIL=1"
foreign_survived interior-shafts-content

# portal_sky: the refusal is not readiness (nothing is sent), and a taken port
# is refused before a launch.
rm -f "$TMP/launched" "$TMP/sent"
timeout 60 python3 -I -B - "$ROOT_DIR/scripts/m-light" "$TMP" "$PORT" <<'PY' || fail "portal_sky breaks a debug-port rule (above)"
import sys, types
from pathlib import Path
sys.path.insert(0, sys.argv[1])
for name in ("numpy", "mitsuba"):
    stub = types.ModuleType(name)
    stub.__getattr__ = lambda attr: lambda *args, **kwargs: None
    sys.modules[name] = stub
import portal_sky
import socket

tmp, foreign = Path(sys.argv[2]), int(sys.argv[3])
with socket.socket() as s:
    s.bind(("127.0.0.1", 0))
    free = s.getsockname()[1]
for port, expected in ((free, "did not reach bench-hold"), (foreign, "refusing to attach")):
    portal_sky.PORT = port
    try:
        portal_sky.measure(tmp / "engine", tmp / "dbg", "fnv", "cell", 1, tmp / "portal", "control")
    except SystemExit as error:
        assert expected in str(error), f"port {port}: {error}"
    else:
        raise AssertionError(f"port {port}: measure() carried on")
    assert not (tmp / "sent").exists(), "commands were sent to a port the engine never held"
launched = (tmp / "launched").read_text().split()
assert launched == [str(free)], f"launched on {launched}"
PY
foreign_survived portal_sky

echo "smoke-engine-lifecycle: PASS -- ${#STOPPERS[@]} files stop only what they launched; no harness reaches an engine it did not launch"
