"""Drive one owned engine process through the local debug protocol.

Shared by the capture scripts (`lighting-game-matrix.py`, `hair-baseline.py`).
The engine is started with the debug server opted in (a release build needs
`BYRO_DEBUG_SERVER=1`), its window kept off the desktop by the caller's
`xvfb-run`, and stopped when the context exits. Only that process is touched.
"""

import json
import os
from pathlib import Path
import shutil
import socket
import struct
import subprocess
import time

MAX_RESPONSE = 64 * 1024 * 1024


def receive_exact(connection, size):
    data = bytearray()
    while len(data) < size:
        chunk = connection.recv(size - len(data))
        if not chunk:
            raise RuntimeError("engine closed the debug connection")
        data.extend(chunk)
    return data


class Engine:
    """`with Engine(repo, args, log) as engine:` then `engine.request(...)`."""

    def __init__(self, repo, args, log_path, timeout=600, env=None, binary=None):
        self.repo = Path(repo)
        self.timeout = timeout
        self.log_path = Path(log_path)
        self.transcript = []
        self.connection = None
        self.process = None
        with socket.socket() as reservation:
            reservation.bind(("127.0.0.1", 0))
            self.port = reservation.getsockname()[1]
        self.env = dict(os.environ, BYRO_DEBUG_PORT=str(self.port), BYRO_DEBUG_SERVER="1",
                        RUST_LOG="warn,byroredux::app_events=info", **(env or {}))
        self.env.pop("WAYLAND_DISPLAY", None)
        self.env.pop("XDG_SESSION_TYPE", None)
        self.command = [str(binary or self.repo / "target/release/byroredux"), *args]

    def __enter__(self):
        self.log_path.parent.mkdir(parents=True, exist_ok=True)
        self.log = self.log_path.open("w")
        self.process = subprocess.Popen(self.command, cwd=self.repo, env=self.env,
                                        stdout=self.log, stderr=self.log)
        try:
            deadline = time.monotonic() + self.timeout
            while time.monotonic() < deadline:
                if self.process.poll() is not None:
                    raise RuntimeError(f"engine exited during loading: {self.process.returncode}")
                try:
                    self.connection = socket.create_connection(("127.0.0.1", self.port), timeout=1)
                    self.connection.settimeout(self.timeout)
                    return self
                except OSError:
                    time.sleep(0.25)
            raise TimeoutError("engine debug server did not become ready")
        except BaseException:
            self.__exit__(None, None, None)
            raise

    def __exit__(self, *_):
        if self.connection is not None:
            self.connection.close()
        if self.process is not None and self.process.poll() is None:
            self.process.terminate()
            try:
                self.process.wait(timeout=20)
            except subprocess.TimeoutExpired:
                self.process.kill()
                self.process.wait()
        self.log.close()

    def request(self, cmd, **fields):
        payload = dict(cmd=cmd, **fields)
        encoded = json.dumps(payload).encode()
        response_deadline = time.monotonic() + self.timeout
        while True:
            self.connection.sendall(struct.pack(">I", len(encoded)) + encoded)
            length = struct.unpack(">I", receive_exact(self.connection, 4))[0]
            if length > MAX_RESPONSE:
                raise RuntimeError(f"oversized debug response: {length}")
            response = json.loads(receive_exact(self.connection, length))
            self.transcript.append({"request": payload, "response": response})
            if response.get("kind") != "error":
                return response
            message = response.get("message", response)
            # Cold pipeline compilation can exceed the server's five second command
            # timeout. Callers send read-only or idempotent commands; screenshots are
            # cancelled by the server.
            if message == "timeout waiting for engine response" and time.monotonic() < response_deadline:
                continue
            raise RuntimeError(message)

    def eval(self, expr):
        return self.request("eval", expr=expr)["data"]

    def settle(self, frames=30):
        for _ in range(frames):
            self.request("stats")

    def screenshot(self, destination):
        """The server writes a bare file name under the engine cwd's screenshots/
        (#5142); move it to `destination`."""
        destination = Path(destination)
        destination.parent.mkdir(parents=True, exist_ok=True)
        staged = f"byro-debug-{self.port}-{destination.name}"
        self.request("screenshot", path=staged)
        shutil.move(self.repo / "screenshots" / staged, destination)

    def save_transcript(self, path):
        Path(path).write_text(json.dumps(self.transcript, indent=2) + "\n")
