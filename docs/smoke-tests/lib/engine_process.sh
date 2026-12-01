#!/usr/bin/env bash
# Engine process lifecycle for the smoke gates (#7631).
#
# A gate's `$!` is usually the `xvfb-run` wrapper, not the engine, and TERM to
# the wrapper alone leaves the engine running. The engine is still the
# wrapper's child, so it is found by ancestry, and the list is taken before
# anything is signalled: once the wrapper dies its children are reparented and
# can no longer be told apart from anyone else's. Never pick the engine by who
# listens on the debug port: that may be the user's engine, or another run's.
#
# Safe to source from any gate: it only defines functions.

# Every process below $1, one pid per line.
smoke_descendants() {
    local child
    for child in $(pgrep -P "$1" 2>/dev/null); do
        echo "$child"
        smoke_descendants "$child"
    done
}

# A zombie has exited; it only waits to be reaped.
smoke_alive() {
    local state
    state="$(ps -o stat= -p "$1" 2>/dev/null)" || return 1
    [[ -n "$state" && "$state" != Z* ]]
}

# Wait up to $1 seconds for every pid in $2… to exit; non-zero on timeout.
smoke_wait_gone() {
    local deadline=$((SECONDS + $1)) pid
    shift
    for pid in "$@"; do
        while smoke_alive "$pid"; do
            ((SECONDS < deadline)) || return 1
            sleep 0.1
        done
    done
}

# TERM the pids, then KILL what is still there after $1 seconds.
smoke_terminate() {
    local grace="$1"
    shift
    (($#)) || return 0
    kill -TERM "$@" 2>/dev/null || true
    if ! smoke_wait_gone "$grace" "$@"; then
        kill -KILL "$@" 2>/dev/null || true
        smoke_wait_gone 5 "$@" || true
    fi
}

# Stop what a gate launched as $1 (its `$!`) and everything under it, waiting
# for it to exit. Nothing outside that process tree is signalled. An empty $1
# means nothing was launched, and nothing happens. SMOKE_STOP_GRACE is the
# seconds the engine gets after TERM before KILL.
smoke_stop_engine() {
    local root="${1:-}" grace="${SMOKE_STOP_GRACE:-30}" pid
    [[ -n "$root" ]] || return 0
    local -a below=() inner=() left=()
    mapfile -t below < <(smoke_descendants "$root")

    # Under xvfb-run, stop what it runs and leave its X server: the wrapper
    # then shuts the server down and exits by itself.
    for pid in "${below[@]}"; do
        [[ "$(ps -o comm= -p "$pid" 2>/dev/null)" == Xvfb ]] || inner+=("$pid")
    done
    if ((${#inner[@]})); then
        smoke_terminate "$grace" "${inner[@]}"
        smoke_wait_gone 5 "$root" || true
    fi

    # Whatever is left: $1 itself when it is the engine, or a wrapper that did
    # not exit. A still-running root is listed again, so that a child it
    # started after the first listing is not orphaned.
    if smoke_alive "$root"; then
        mapfile -t -O "${#below[@]}" below < <(smoke_descendants "$root")
    fi
    for pid in "$root" "${below[@]}"; do
        if smoke_alive "$pid"; then left+=("$pid"); fi
    done
    smoke_terminate "$grace" "${left[@]}"
    wait "$root" 2>/dev/null || true
}

smoke_port_listening() {
    [[ -n "$(ss -Hltn "sport = :$1" 2>/dev/null)" ]]
}

# Call before every launch: fails at once, naming the cause, when the port is
# taken. An engine launched with --bench-hold would exit by itself after its bind
# retries; one launched without it runs on with no debug server, and byro-dbg then
# reaches whoever holds the port. A port still closing gets 5 seconds.
smoke_require_free_port() {
    local port="$1" gate="${SMOKE_GATE:-${GATE:-$(basename "$0" .sh)}}" attempt
    if ! command -v ss >/dev/null; then
        echo "smoke[$gate]: FAIL -- ss not found; cannot check debug port $port" >&2
        exit 1
    fi
    for ((attempt = 0; attempt < 50; attempt++)); do
        smoke_port_listening "$port" || return 0
        sleep 0.1
    done
    echo "smoke[$gate]: FAIL -- port $port already occupied; refusing to attach to another session" \
        "(stop it, or set BYRO_DEBUG_PORT to a free port)" >&2
    exit 1
}
