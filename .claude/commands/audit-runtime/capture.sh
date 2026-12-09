#!/usr/bin/env bash
# One `(game, cell)` runtime capture, with the teardown and attribution
# assertions the prose version of this procedure could not enforce (#3560).
#
# The defect this exists for: the documented teardown was `kill -INT $PID` on
# the backgrounded `xvfb-run …` job. `xvfb-run` runs its command as a CHILD
# (`DISPLAY=… "$@"`, no `exec` — read /usr/bin/xvfb-run), so that signal kills
# the wrapper, its EXIT trap tears down Xvfb, and the ENGINE keeps running and
# keeps holding port 9876. The next game's capture then connected to the
# previous game's still-live engine and recorded its numbers under the new
# filename — the RT-1/#1619 mis-attribution reached through teardown failure
# rather than through parallelism, so running serially (as the skill instructs)
# does not prevent it. Live repro, 2026-08-30: an FNV run reported Oblivion's
# `Entities: 718` and Oblivion's exact 8-path `tex.missing` list, with `dbg up
# at 1s` for a cell that takes ~40 s to load as the only tell.
#
# Three assertions, in the harness rather than in prose, because prose is what
# failed:
#   1. PRE-FLIGHT   no engine process, port free — refuse to start otherwise.
#   2. REAL PID     resolve the engine's own PID after launch and kill THAT,
#                   then sweep any survivor.
#   3. CROSS-CHECK  `Entities:` from the `byro-dbg` stats stream against
#                   `entities=` on the engine's own `bench:` line. They come
#                   from two different transports; a capture that read the
#                   wrong engine disagrees wildly.
#
# Usage:
#   capture.sh --game <key> --cell <EDID> --out <dir> [--frames N]
#     (always runs `--bench-mode renderer-static`; see BENCH_MODE)
#   capture.sh --gpu-modes {capture,classify,compare} ...  (#7537 performance fixture)
#   capture.sh --self-test
#
# `pgrep -x`, not `pgrep -f`: the `-f` form matches this script's own command
# line (it contains the string `target/release/byroredux`) and so always
# "finds" an engine, which would make the pre-flight assertion vacuous and the
# survivor sweep target the harness.

set -euo pipefail

if [[ "${1:-}" == "--gpu-modes" ]]; then
    shift
    repo_root="$(cd "$(dirname "${BASH_SOURCE[0]}")/../../.." && pwd)"
    exec python3 "${repo_root}/scripts/bench_gpu_modes.py" "$@"
fi

# Process name to look for. A variable so `--self-test` can point the PID
# resolution and sweep at a scratch process instead of a real engine.
ENGINE_PROC="${ENGINE_PROC:-byroredux}"
DEBUG_PORT="${BYRO_DEBUG_PORT:-9876}"

# Same tolerance the skill's baseline diff uses for `entities_scene` and
# `entities_logical` (#7854); this cross-check compares their sum, the total. The
# two numbers are captured at different moments of the same run (the `bench:` line
# at frame N, the `stats` line once `byro-dbg` attaches), so streaming can move
# them slightly; mis-attribution moves them by orders of magnitude.
ENTITIES_TOLERANCE_PCT="${ENTITIES_TOLERANCE_PCT:-2}"

# #4417 — the one bench mode every runtime baseline is captured in. Passed
# explicitly, never inferred: with no `--bench-mode` the engine resolves
# `system-live` (free camera, wall-clock dt), and with `BYROREDUX_FIXED_DT=0`
# set it silently resolves `renderer-static` (authored camera). The two modes
# place the camera differently, so the frustum — and with it the whole draw
# split — differs (Oblivion GildedCarafe: 330/20b/2c raster 22 live vs
# 330/78b/5c raster 132 static, same build). `bench.rs` names
# `renderer-static` the regression-gate mode and `system-live` "never a
# regression gate". Every baseline TSV records this value as `bench_mode`.
BENCH_MODE="renderer-static"

log() { printf 'capture: %s\n' "$*" >&2; }
die() {
    printf 'capture: FATAL %s\n' "$*" >&2
    exit 1
}

# --- pure helpers (self-tested) ---------------------------------------------

# `Entities: N` out of a `byro-dbg` stats stream. NOT anchored: the real line
# is one pipe-separated row prefixed by the prompt —
# `byro> FPS: 58.9 (avg 90.4) | Frame: 16.98ms | Entities: 3146 | Meshes: …`
# (an anchored version of this returned empty against a live capture, which
# the cross-check then reported as MISSING).
entities_from_stats() {
    grep --only-matching --max-count=1 -E 'Entities:[[:space:]]*[0-9]+' |
        grep --only-matching -E '[0-9]+' || true
}

# `entities=N` out of the engine log's `bench:` summary line.
entities_from_bench() {
    grep -E '^bench:' | grep --only-matching --max-count=1 -E 'entities=[0-9]+' |
        grep --only-matching -E '[0-9]+' || true
}

# The logical identities (XCT-LOC-005: persistent actors that exist without a
# body) the engine log reports, summed. `entities=` includes them and they reach
# 63% of a cell's total, so they gate apart from the scene's entities (#7854).
logical_identities_from_log() {
    sed -nE 's/.*XCT-LOC-005: ([0-9]+) persistent actor\(s\) given a logical identity.*/\1/p' |
        awk '{ sum += $1 } END { print sum + 0 }'
}

# `frame_max_ms=N` out of the engine log's `bench:` summary line — the
# first-frame cell-load hitch (#3559) lands here.
bench_frame_max_from_log() {
    grep -E '^bench:' | grep --only-matching --max-count=1 -E 'frame_max_ms=[0-9.]+' |
        grep --only-matching -E '[0-9.]+' || true
}

# `mode=NAME` out of the engine log's `bench:` summary line — what the engine
# actually resolved, checked against `BENCH_MODE` after the run.
bench_mode_from_log() {
    grep -E '^bench:' | grep --only-matching --max-count=1 -E 'mode=[a-z-]+' |
        cut -d= -f2 || true
}

# #5125 — the bench camera pose (`camera_pos=x,y,z camera_forward=x,y,z`) out
# of the `bench:` line, recorded in every baseline. A moved pose moves the
# frustum and with it the whole draw split (`b9e961eeb`'s interior spawn ladder
# moved all five baselines' draw rows with no renderer change), so a pose
# change must fail as a pose change, not masquerade as a batching regression.
bench_camera_pos_from_log() {
    grep -E '^bench:' | grep --only-matching --max-count=1 -E ' camera_pos=[-0-9.,]+' |
        cut -d= -f2 || true
}
bench_camera_forward_from_log() {
    grep -E '^bench:' | grep --only-matching --max-count=1 -E ' camera_forward=[-0-9.,]+' |
        cut -d= -f2 || true
}

# Seconds to wait for each readiness gate. The measured cold first-frame
# hitch is 10–12 s (FO3/FNV, #3559) and the pre-hitch cell load adds more,
# so this is sized for the slow tail rather than the median.
READY_DEADLINE_S="${READY_DEADLINE_S:-180}"

# Block until the engine log carries a `bench:` line. Returns 1 on deadline or
# as soon as the engine process `$3` is gone — a crash must not wait out the
# whole budget.
wait_for_bench_line() {
    local log_file="$1" deadline="$2" pid="$3" start="${SECONDS}"
    while ((SECONDS - start < deadline)); do
        grep --quiet -E '^bench:' "${log_file}" 2>/dev/null && return 0
        kill -0 "${pid}" 2>/dev/null || {
            # One last look: the line may have landed just before exit.
            grep --quiet -E '^bench:' "${log_file}" 2>/dev/null && return 0
            return 1
        }
        sleep 1
    done
    return 1
}

# Retry `stats` through `byro-dbg` until it returns an `Entities:` row. A
# `timeout waiting for engine response` is the render thread still being
# blocked, which is "not ready yet", not a failure.
wait_for_stats() {
    local deadline="$1" start="${SECONDS}" out
    while ((SECONDS - start < deadline)); do
        out="$(printf "stats\nquit\n" | timeout 10 "${DBG_BIN}" 2>&1 || true)"
        [[ -n "$(entities_from_stats <<<"${out}")" ]] && return 0
        sleep 1
    done
    return 1
}

# Do the two transports agree about how many entities this run had? Prints a
# verdict line; exit 0 agree, 1 diverge, 2 a number is missing.
cross_check_entities() {
    local stats="$1" bench="$2"
    if [[ -z "${stats}" || -z "${bench}" ]]; then
        echo "MISSING stats='${stats}' bench='${bench}'"
        return 2
    fi
    local delta=$((stats - bench))
    [[ "${delta}" -lt 0 ]] && delta=$((-delta))
    # Percent of the bench figure, integer arithmetic, rounding up so a
    # divergence can never be tolerated by truncation.
    local budget=$(((bench * ENTITIES_TOLERANCE_PCT + 99) / 100))
    if [[ "${delta}" -le "${budget}" ]]; then
        echo "OK stats=${stats} bench=${bench} delta=${delta} budget=${budget}"
        return 0
    fi
    echo "DIVERGED stats=${stats} bench=${bench} delta=${delta} budget=${budget}"
    return 1
}

# Is the debug port already bound? Uses `ss` where present and falls back to a
# connect attempt, so this works on a box without iproute2.
port_is_bound() {
    local port="$1"
    if command -v ss >/dev/null 2>&1; then
        ss -lnt "sport = :${port}" 2>/dev/null | grep --quiet LISTEN && return 0
        return 1
    fi
    (timeout 1 bash -c "exec 3<>/dev/tcp/127.0.0.1/${port}") 2>/dev/null
}

# The engine's own PID, or empty. Waits up to `$2` seconds for it to appear —
# `xvfb-run` has to start Xvfb before it execs anything.
resolve_engine_pid() {
    local proc="$1" deadline="${2:-30}" i pid
    for ((i = 0; i < deadline; i++)); do
        pid="$(pgrep -x "${proc}" | head -1 || true)"
        [[ -n "${pid}" ]] && {
            echo "${pid}"
            return 0
        }
        sleep 1
    done
    return 1
}

# Kill everything named `$1` that is still alive, TERM then KILL. Returns 0
# once none remain.
sweep_survivors() {
    local proc="$1" i
    pgrep -x "${proc}" >/dev/null 2>&1 || return 0
    pkill -x -TERM "${proc}" 2>/dev/null || true
    for ((i = 0; i < 10; i++)); do
        pgrep -x "${proc}" >/dev/null 2>&1 || return 0
        sleep 1
    done
    pkill -x -KILL "${proc}" 2>/dev/null || true
    sleep 1
    pgrep -x "${proc}" >/dev/null 2>&1 && return 1
    return 0
}

# Poll until pid `$1` has exited, at most `$2` seconds. 0 = exited in time,
# 1 = still alive. Never kills anything: the caller decides what a straggler
# earns (#6503).
wait_for_exit() {
    local pid="$1" deadline="${2:-5}" i
    for ((i = 0; i < deadline * 5; i++)); do
        kill -0 "${pid}" 2>/dev/null || return 0
        sleep 0.2
    done
    kill -0 "${pid}" 2>/dev/null && return 1
    return 0
}

# Kill every X server started with `-auth $1` (TERM, then KILL). 0 once none
# remain. `xvfb-run` is a dash script whose only cleanup is `trap clean_up
# EXIT`; a TERM that lands while it is reaping its child aborts that trap
# before `kill "$XVFBPID"`, and the Xvfb reparents to `systemd --user` (#6503).
# Each run gives xvfb-run its own `-f` auth file, so this run's server is the
# one whose `-auth` names it. Keyed on the full path, never on `Xvfb` alone — a
# neighbouring run's (or the user's own) server must survive.
sweep_xvfb() {
    local authfile="$1" i
    pgrep -f -- "-auth ${authfile}" >/dev/null 2>&1 || return 0
    pkill -TERM -f -- "-auth ${authfile}" 2>/dev/null || true
    for ((i = 0; i < 10; i++)); do
        pgrep -f -- "-auth ${authfile}" >/dev/null 2>&1 || return 0
        sleep 0.5
    done
    pkill -KILL -f -- "-auth ${authfile}" 2>/dev/null || true
    sleep 0.5
    pgrep -f -- "-auth ${authfile}" >/dev/null 2>&1 && return 1
    return 0
}

# --- self-test ---------------------------------------------------------------

if [[ "${1:-}" == "--self-test" ]]; then
    expect() {
        local what="$1" got="$2" want="$3"
        [[ "${got}" == "${want}" ]] || die "self-test ${what}: got '${got}' want '${want}'"
    }

    # A real captured line, verbatim (fnv, 2026-09-07) — the synthetic
    # fixture this replaced was anchored at line start and passed against a
    # parser that could not read the live format.
    expect "stats parse" \
        "$(entities_from_stats <<<'byro> FPS: 58.9 (avg 90.4) | Frame: 16.98ms | Entities: 3146 | Meshes: 538/535 | Textures: 347/163 | Draws: 928 cmds')" 3146
    expect "stats parse (multi-line)" \
        "$(entities_from_stats <<<$'Connected.\nbyro> FPS: 60 | Entities: 718 | Draws: 12')" 718
    expect "stats parse (absent)" "$(entities_from_stats <<<'nothing here')" ""
    expect "bench parse" \
        "$(entities_from_bench <<<$'noise\nbench: mode=frames wall_fps=41.2 entities=2934 draws=1/2/3')" 2934
    # A `bench-hold:` line also contains `entities=`-adjacent text in some
    # builds; only the `bench:` line counts.
    expect "bench parse (wrong line)" \
        "$(entities_from_bench <<<'bench-hold: holding open, entities=99')" ""

    expect "logical identities (summed)" \
        "$(logical_identities_from_log <<<$'[INFO] XCT-LOC-005: 1100 persistent actor(s) given a logical identity\nnoise\n[INFO] XCT-LOC-005: 6 persistent actor(s) given a logical identity')" 1106
    expect "logical identities (absent)" "$(logical_identities_from_log <<<'nothing here')" 0

    expect "cross-check agree" "$(cross_check_entities 2934 2934)" "OK stats=2934 bench=2934 delta=0 budget=59"
    # Inside the tolerance: streaming moved a handful of entities between the
    # bench line and the attach.
    cross_check_entities 2940 2934 >/dev/null || die "self-test: a 6-entity drift must be tolerated"
    # The live 2026-08-30 mis-attribution: Oblivion's 718 under FNV's filename.
    if cross_check_entities 718 2934 >/dev/null; then
        die "self-test: a 4x divergence must NOT pass the cross-check"
    fi
    if cross_check_entities "" 2934 >/dev/null; then
        die "self-test: a missing number must not read as agreement"
    fi

    expect "frame_max parse" \
        "$(bench_frame_max_from_log <<<$'noise\nbench: mode=frames frame_p95_ms=16.24 frame_max_ms=11736.42 frame_max_over_p95=722.5')" \
        11736.42
    expect "frame_max parse (absent)" "$(bench_frame_max_from_log <<<'bench-hold: holding')" ""

    # #4417 — `mode=` is the first token; `gate=`/`dt=` must not be read as it.
    expect "bench mode parse" \
        "$(bench_mode_from_log <<<$'noise\nbench: mode=renderer-static gate=renderer dt=fixed-0 camera=static')" \
        renderer-static
    expect "bench mode parse (live)" \
        "$(bench_mode_from_log <<<'bench: mode=system-live gate=none dt=wall-clock')" system-live
    expect "bench mode parse (absent)" "$(bench_mode_from_log <<<'bench-hold: mode=x')" ""
    expect "pinned bench mode" "${BENCH_MODE}" renderer-static

    # #5125 — pose parse from a real `bench:` line fragment (fnv,
    # 2026-09-30). `camera=static` earlier on the line must not match.
    pose_line='bench: mode=renderer-static gate=renderer dt=fixed-0 camera=static frames=240 camera_pos=2400.775,13712.000,-1199.975 camera_forward=0.000000,0.000000,-1.000000 sim_time_s=0.000000 entities=6985'
    expect "bench camera pos parse" "$(bench_camera_pos_from_log <<<"${pose_line}")" "2400.775,13712.000,-1199.975"
    expect "bench camera forward parse" \
        "$(bench_camera_forward_from_log <<<"${pose_line}")" "0.000000,0.000000,-1.000000"
    expect "bench camera pos parse (absent)" "$(bench_camera_pos_from_log <<<'bench: mode=x')" ""

    # #4123 readiness gates. The field failure: `pong` at 1 s, then every
    # query timed out against a render thread still blocked on cell load.
    gate_dir="$(mktemp -d)"
    printf 'loading\nbench: mode=frames entities=12\n' >"${gate_dir}/ready.log"
    printf 'loading\n' >"${gate_dir}/loading.log"
    wait_for_bench_line "${gate_dir}/ready.log" 5 "$$" ||
        die "self-test: a present bench: line must satisfy the gate"
    if wait_for_bench_line "${gate_dir}/loading.log" 2 "$$"; then
        die "self-test: a log without a bench: line must not read as ready"
    fi
    true &
    dead_pid=$!
    wait "${dead_pid}"
    gate_start="${SECONDS}"
    if wait_for_bench_line "${gate_dir}/loading.log" 60 "${dead_pid}"; then
        die "self-test: a dead engine must not read as ready"
    fi
    ((SECONDS - gate_start < 5)) ||
        die "self-test: a dead engine must fail the gate at once, not wait out the deadline"

    # A stub `byro-dbg` that times out twice before answering, as the engine
    # did through its first-frame stall.
    cat >"${gate_dir}/dbg" <<EOF
#!/usr/bin/env bash
n=\$(cat "${gate_dir}/calls" 2>/dev/null || echo 0)
echo \$((n + 1)) >"${gate_dir}/calls"
if [[ "\${n}" -lt 2 ]]; then
    echo "Error: timeout waiting for engine response"
    exit 1
fi
echo "byro> FPS: 60 | Entities: 718 | Draws: 12"
EOF
    chmod +x "${gate_dir}/dbg"
    DBG_BIN="${gate_dir}/dbg" wait_for_stats 15 ||
        die "self-test: stats must be retried through response timeouts"
    expect "stats retry count" "$(cat "${gate_dir}/calls")" 3
    printf '#!/usr/bin/env bash\necho "Error: timeout waiting for engine response"\n' >"${gate_dir}/dbg"
    if DBG_BIN="${gate_dir}/dbg" wait_for_stats 2; then
        die "self-test: a never-answering engine must fail the stats gate"
    fi
    rm -rf "${gate_dir}"

    # PID resolution and the survivor sweep, against a scratch process rather
    # than a real engine. This is the half that actually failed in the field:
    # the wrapper died, the child did not.
    scratch="$(mktemp -d)"
    # A renamed copy of `bash`, not of `sleep`: on this box `/usr/bin/sleep`
    # is a symlink into a uutils multi-call binary that dispatches on argv[0],
    # so a renamed copy exits 0 immediately instead of sleeping. The copy
    # blocks on a fifo open, which is a builtin — no child process to leak
    # when the sweep kills it, and `comm` is the scratch name, which is what
    # `pgrep -x` matches on.
    cp "$(command -v bash)" "${scratch}/bxselftest"
    mkfifo "${scratch}/block"
    # stdio to /dev/null, and swept on ANY exit path. Inheriting this
    # script's stdout would keep the write end of a caller's pipe open after
    # a failed assertion, so `capture.sh --self-test | tail` would hang
    # instead of reporting the failure — found by fault-injecting these very
    # assertions.
    "${scratch}/bxselftest" -c "read -r _ < '${scratch}/block'" \
        >/dev/null 2>&1 </dev/null &
    scratch_wrapper=$!
    trap 'pkill -x bxselftest 2>/dev/null || true; rm -rf "${scratch}"' EXIT
    found="$(resolve_engine_pid bxselftest 10 || true)"
    [[ -n "${found}" ]] || die "self-test: resolve_engine_pid found no scratch process"
    sweep_survivors bxselftest || die "self-test: sweep left a survivor"
    pgrep -x bxselftest >/dev/null 2>&1 && die "self-test: scratch process survived the sweep"
    wait "${scratch_wrapper}" 2>/dev/null || true
    trap - EXIT
    rm -rf "${scratch}"

    # #6503 — `wait_for_exit` is bounded and non-destructive: a process that
    # exits inside the window reads 0, a long-lived one reads 1 and is left
    # alone (the caller TERMs it only then, never pre-emptively).
    ( sleep 1 ) &
    quick=$!
    wait_for_exit "${quick}" 5 || die "self-test: a 1 s process must be seen to exit within 5 s"
    wait "${quick}" 2>/dev/null || true
    sleep 30 &
    slow=$!
    if wait_for_exit "${slow}" 1; then
        kill "${slow}" 2>/dev/null || true
        die "self-test: a 30 s process must not read as exited after 1 s"
    fi
    kill -0 "${slow}" 2>/dev/null || die "self-test: wait_for_exit must not kill the process it waits on"
    kill "${slow}" 2>/dev/null || true
    wait "${slow}" 2>/dev/null || true

    # #6503 — the orphan-Xvfb case: a server whose command line carries this
    # run's `-auth` file is swept; one carrying another run's file survives.
    xscratch="$(mktemp -d)"
    cp "$(command -v bash)" "${xscratch}/bxselfxvfb"
    mkfifo "${xscratch}/block"
    ours="${xscratch}/ours.Xauthority"
    theirs="${xscratch}/theirs.Xauthority"
    "${xscratch}/bxselfxvfb" -c "read -r _ < '${xscratch}/block'" -auth "${ours}" \
        >/dev/null 2>&1 </dev/null &
    our_x=$!
    "${xscratch}/bxselfxvfb" -c "read -r _ < '${xscratch}/block'" -auth "${theirs}" \
        >/dev/null 2>&1 </dev/null &
    their_x=$!
    trap 'kill "${our_x}" "${their_x}" 2>/dev/null || true; rm -rf "${xscratch}"' EXIT
    for _ in $(seq 1 25); do
        pgrep -f -- "-auth ${theirs}" >/dev/null 2>&1 &&
            pgrep -f -- "-auth ${ours}" >/dev/null 2>&1 && break
        sleep 0.2
    done
    sweep_xvfb "${ours}" || die "self-test: sweep_xvfb left this run's server alive"
    pgrep -f -- "-auth ${ours}" >/dev/null 2>&1 && die "self-test: this run's Xvfb survived the sweep"
    kill -0 "${their_x}" 2>/dev/null || die "self-test: sweep_xvfb killed another run's server"
    sweep_xvfb "${theirs}" || die "self-test: second sweep failed"
    wait "${our_x}" "${their_x}" 2>/dev/null || true
    trap - EXIT
    rm -rf "${xscratch}"

    # The engine launch's env prefix (BYRO_DEBUG_SERVER=1 above all) must run straight
    # into `xvfb-run`: a comment or statement between them turns the assignments into
    # plain shell variables and the engine boots with its debug server disabled.
    if ! awk '/^BYRO_DEBUG_SERVER=1 BYRO_DEBUG_PORT=.*\\$/ { getline nxt; found = (nxt ~ /^xvfb-run /) }
              END { exit !found }' "${BASH_SOURCE[0]}"; then
        die "self-test: the BYRO_DEBUG_SERVER env prefix no longer continues straight into xvfb-run"
    fi

    # `pgrep -f` self-match: the trap the issue names. This script's own
    # command line carries the engine path, so the `-f` form reports a hit
    # with no engine running at all.
    if pgrep -f 'target/release/byroredux' >/dev/null 2>&1 &&
        ! pgrep -x byroredux >/dev/null 2>&1; then
        log "self-test: confirmed pgrep -f self-matches where -x does not"
    fi

    echo "capture: self-test passed"
    exit 0
fi

# --- arguments ---------------------------------------------------------------

GAME="" CELL="" OUT="" FRAMES=240
while [[ "$#" -gt 0 ]]; do
    case "$1" in
    --game)
        GAME="$2"
        shift 2
        ;;
    --cell)
        CELL="$2"
        shift 2
        ;;
    --out)
        OUT="$2"
        shift 2
        ;;
    --frames)
        FRAMES="$2"
        shift 2
        ;;
    *) die "unknown argument '$1'" ;;
    esac
done
[[ -n "${GAME}" && -n "${OUT}" ]] || die "usage: $0 --game <key> --cell <EDID> --out <dir> [--frames N]"

ENGINE_BIN="./target/release/byroredux"
DBG_BIN="./target/release/byro-dbg"
[[ -x "${ENGINE_BIN}" ]] || die "${ENGINE_BIN} not built"
[[ -x "${DBG_BIN}" ]] || die "${DBG_BIN} not built"
mkdir -p "${OUT}"
# The engine rejects `--bench-mode` alongside this variable; fail here with the
# reason instead of in the engine log.
[[ -z "${BYROREDUX_FIXED_DT+set}" ]] ||
    die "unset BYROREDUX_FIXED_DT — the harness pins --bench-mode ${BENCH_MODE}, which owns dt (#4417)"

label="${GAME}${CELL:+-${CELL}}"
engine_log="${OUT}/${label}.engine.log"
telem="${OUT}/${label}.telem.txt"

# --- 1. pre-flight ------------------------------------------------------------

if pgrep -x "${ENGINE_PROC}" >/dev/null 2>&1; then
    die "an engine is already running (pids: $(pgrep -x "${ENGINE_PROC}" | tr '\n' ' ')) \
— a capture started now would read ITS telemetry, not this game's (#3560)"
fi
if port_is_bound "${DEBUG_PORT}"; then
    die "port ${DEBUG_PORT} is already bound — the debug server does not rebind or retry, \
so this capture would attach to whatever owns it (#3560)"
fi

# --- 2. launch, and resolve the ENGINE's pid ---------------------------------

log "launching ${label}"
# #4947 — a fresh, absent settings file, so the user's persisted menu settings
# (`render.upscaler` above all) cannot replace the no-flag defaults the
# baselines were captured with.
settings_file="${OUT}/${label}.settings.toml"
rm -f -- "${settings_file}"
# #6503 — `-f` pins the auth file, so the Xvfb this run starts is identifiable
# by its `-auth` argument and teardown can sweep it if xvfb-run's own cleanup is
# pre-empted. Set up BEFORE the env-assignment prefix below: any line between
# that prefix and `xvfb-run` detaches it (the engine then logs "Debug server
# disabled" and every capture dies), which `--self-test` pins.
xvfb_auth="${OUT}/${label}.Xauthority"
rm -f -- "${xvfb_auth}"
BYROREDUX_SETTINGS_PATH="${settings_file}" \
BYRO_DEBUG_SERVER=1 BYRO_DEBUG_PORT="${DEBUG_PORT}" \
xvfb-run -a -f "${xvfb_auth}" --server-args="-screen 0 1280x720x24" \
    "${ENGINE_BIN}" --game "${GAME}" ${CELL:+--cell "${CELL}"} \
    --bench-frames "${FRAMES}" --bench-mode "${BENCH_MODE}" --bench-hold \
    >"${engine_log}" 2>&1 &
wrapper_pid=$!

engine_pid="$(resolve_engine_pid "${ENGINE_PROC}" 30 || true)"
if [[ -z "${engine_pid}" ]]; then
    kill -TERM "${wrapper_pid}" 2>/dev/null || true
    die "engine process never appeared — see ${engine_log}"
fi
log "wrapper=${wrapper_pid} engine=${engine_pid}"

teardown() {
    # Kill the ENGINE first and the wrapper second. The other order leaves the
    # engine orphaned and holding the port, which is the whole defect.
    kill -TERM "${engine_pid}" 2>/dev/null || true
    sleep 2
    kill -KILL "${engine_pid}" 2>/dev/null || true
    # #6503 — let xvfb-run reap the engine and run its own cleanup (`kill
    # $XVFBPID`) before it is signalled: a TERM that lands mid-reap aborts that
    # trap and orphans the X server. It normally exits on its own within a
    # moment of the engine dying; TERM it only if it is still alive after.
    if ! wait_for_exit "${wrapper_pid}" 5; then
        kill -TERM "${wrapper_pid}" 2>/dev/null || true
    fi
    wait "${wrapper_pid}" 2>/dev/null || true
    sweep_xvfb "${xvfb_auth}" ||
        log "WARNING: an Xvfb server survived the sweep (${xvfb_auth}) — kill it by PID"
    rm -f -- "${xvfb_auth}"
    sweep_survivors "${ENGINE_PROC}" ||
        log "WARNING: an engine process survived the sweep — do NOT start another capture"
}
trap teardown EXIT

# --- 3. wait for the debug server, then capture ------------------------------

up_at=""
for i in $(seq 1 90); do
    # #5142 — an engine that logs `bench-hold-unavailable` / a disabled
    # debug server will never bind the port; fail at once with the reason
    # instead of dying at the 90 s deadline with no hint. This harness
    # sets BYRO_DEBUG_SERVER=1 above, so hitting this means the opt-in
    # was lost or the condition changed again.
    if grep --quiet -E 'bench-hold-unavailable|Debug server disabled' "${engine_log}" 2>/dev/null; then
        reason="$(grep -E 'bench-hold-unavailable|Debug server disabled' "${engine_log}" | head -1)"
        die "engine never bound the debug port — its log says: ${reason} (see ${engine_log})"
    fi
    if echo "ping" | timeout 2 "${DBG_BIN}" 2>/dev/null | grep --quiet -i pong; then
        up_at="${i}"
        break
    fi
    sleep 1
done
[[ -n "${up_at}" ]] || die "debug server never came up — see ${engine_log}"
log "dbg up at ${up_at}s"

# #4123 — `pong` only proves the listener is bound, which happens long before
# the cell finishes loading: cell load runs on the render thread (#3559), so a
# cold FNV/FO3 launch answered `ping` at 1–6 s and then stalled 10–12 s on its
# first frame, and a fixed settle fired every query into that stall. Gate on
# the engine's own `bench:` line instead — it is printed only after
# `--bench-frames` frames have actually rendered — then retry `stats` until it
# answers, so a late hitch reads as "not ready yet" rather than a FATAL abort.
if ! wait_for_bench_line "${engine_log}" "${READY_DEADLINE_S}" "${engine_pid}"; then
    die "no bench: line within ${READY_DEADLINE_S}s of launch (engine alive: \
$(kill -0 "${engine_pid}" 2>/dev/null && echo yes || echo no)) — see ${engine_log}"
fi
log "bench line present"
if ! wait_for_stats "${READY_DEADLINE_S}"; then
    die "stats never answered within ${READY_DEADLINE_S}s of the bench line — see ${engine_log}"
fi
log "stats answering"

printf "stats\ntex.missing\nmesh.cache failed\nlight.dump\nquit\n" |
    "${DBG_BIN}" >"${telem}" 2>&1
# Record the hitch alongside the telemetry, so a future re-widening of the
# first-frame stall is visible in the capture without re-deriving it by hand.
frame_max="$(bench_frame_max_from_log <"${engine_log}")"
log "bench frame_max_ms=${frame_max:-unreported}"
printf 'capture: bench_frame_max_ms=%s\n' "${frame_max:-unreported}" >>"${telem}"
# #5125 — the pose the draw split was measured from; a baseline row, diffed
# before any draw row.
camera_pos="$(bench_camera_pos_from_log <"${engine_log}")"
camera_forward="$(bench_camera_forward_from_log <"${engine_log}")"
[[ -n "${camera_pos}" && -n "${camera_forward}" ]] ||
    die "no camera_pos= / camera_forward= on the bench: line in ${engine_log} — the draw \
split cannot be attributed to a pose (#5125)"
log "bench camera pos=${camera_pos} forward=${camera_forward}"
printf 'capture: bench_camera_pos=%s\ncapture: bench_camera_forward=%s\n' \
    "${camera_pos}" "${camera_forward}" >>"${telem}"

# --- 4. cross-check the attribution ------------------------------------------

stats_entities="$(entities_from_stats <"${telem}")"
bench_entities="$(entities_from_bench <"${engine_log}")"
verdict="$(cross_check_entities "${stats_entities}" "${bench_entities}")" && status=0 || status=$?
log "entities cross-check: ${verdict}"
if [[ "${status}" -ne 0 ]]; then
    die "the byro-dbg stream and the engine's own bench line disagree about this \
run's entity count — discard this capture, it is reading a different engine \
than the one just launched (#3560). Report: ${verdict}"
fi

entities_logical="$(logical_identities_from_log <"${engine_log}")"
entities_scene=$((bench_entities - entities_logical))
log "entities scene=${entities_scene} logical=${entities_logical}"
printf 'capture: entities_scene=%s\ncapture: entities_logical=%s\n' \
    "${entities_scene}" "${entities_logical}" >>"${telem}"

ran_mode="$(bench_mode_from_log <"${engine_log}")"
[[ "${ran_mode}" == "${BENCH_MODE}" ]] ||
    die "engine ran bench mode '${ran_mode}', not '${BENCH_MODE}' — its draw split is not comparable to the baselines (#4417)"

log "captured ${label}: ${telem}"
