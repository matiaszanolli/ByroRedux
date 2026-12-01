"""Debug-port rules for the Python harnesses that launch an engine (#7660).

The Python side of `engine_process.sh`. A harness may send anything to its debug
port, `engine.quit` included, only once its own engine has said it is held there:
`byro-dbg` reaches whoever holds the port.
"""
from __future__ import annotations

import errno
import socket
import time

# The one line that means this run's engine is up and has the debug server. An
# engine that cannot take the port prints `bench-hold-unavailable: ...`, so a test
# for the substring "bench-hold" takes that refusal for readiness.
HELD_NOTICE = "bench-hold: engine held open"


def port_taken(port: int) -> bool:
    """Whether the engine's bind of 127.0.0.1:`port` would fail as in use."""
    with socket.socket(socket.AF_INET, socket.SOCK_STREAM) as probe:
        # As the engine's listener does: a port left in TIME_WAIT is free.
        probe.setsockopt(socket.SOL_SOCKET, socket.SO_REUSEADDR, 1)
        try:
            probe.bind(("127.0.0.1", port))
        except OSError as error:
            if error.errno == errno.EADDRINUSE:
                return True
            raise
    return False


def port_refusal(port: int, wait_s: float = 5.0) -> str | None:
    """Call before every launch: why `port` cannot be used, or None when it is
    free. A port still closing gets `wait_s` seconds."""
    deadline = time.monotonic() + wait_s
    while port_taken(port):
        if time.monotonic() >= deadline:
            return (f"port {port} already occupied; refusing to attach to another session "
                    "(stop it, or choose a free port)")
        time.sleep(0.1)
    return None
