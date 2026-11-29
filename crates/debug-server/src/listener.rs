//! TCP listener — accepts debug CLI connections on a background thread.
//!
//! The listener runs non-blocking on a dedicated thread. Each accepted
//! client gets a reader thread that decodes requests and pushes them
//! into a shared command queue. The drain system (Late-stage exclusive)
//! processes the queue each frame and sends responses back.

use crate::system::DebugDrainSystem;
use byroredux_debug_protocol::{wire, COMMAND_RESPONSE_TIMEOUT, DebugRequest, DebugResponse};
use std::io::BufWriter;
use std::net::{Shutdown, SocketAddr, TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc;
use std::sync::{Arc, Mutex, Weak};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

/// A pending command: the request and a channel to send the response back.
pub(crate) struct PendingCommand {
    pub request: DebugRequest,
    pub response_tx: mpsc::Sender<DebugResponse>,
    /// Per-client thread sets this on its own `recv_timeout` to signal
    /// it has abandoned the wait. Cross-frame consumers (the
    /// `DebugDrainSystem` screenshot path) check the flag each frame
    /// and cancel any pending GPU work + cleanup the bridge state when
    /// it's set. Avoids the pre-#1007 leak where a short client response
    /// timeout outraced the engine's 10-frame ceiling on a
    /// paused / GPU-stalled engine, producing stale PNG bytes that
    /// the *next* request would mistakenly claim. See #1007.
    pub cancel: Arc<AtomicBool>,
}

/// Shared command queue between listener threads and the drain system.
pub(crate) type CommandQueue = Arc<Mutex<Vec<PendingCommand>>>;

/// Maximum number of in-flight commands across all clients before the
/// per-client `handle_client` thread synchronously rejects new commands
/// with `DebugResponse::error("server overloaded ...")`. Per-client
/// backpressure is naturally 1-in-flight (each thread blocks on
/// `recv_timeout` after pushing), so this only fires under N clients ×
/// commands-between-drains. Debug server is loopback-only (#857), so
/// the real attack surface is operator-controlled. Cap exists to bound
/// memory under a CLI-bug-driven tight-loop flood. See #1010.
pub(crate) const MAX_QUEUED_COMMANDS: usize = 64;

/// Maximum concurrently-connected debug clients before `listener_loop`
/// refuses (closes without spawning a thread) any further accepted
/// connection. Pre-#3449 there was no cap at all: every accepted
/// connection got its own named OS thread
/// (`thread::Builder::new().spawn(...)`) unconditionally, and
/// `debug-server` is a `default` cargo feature (`byroredux/Cargo.toml`),
/// so an ordinary release build listens. Debug server is loopback-only
/// (#857), so the real attack surface is operator-controlled — same
/// framing as [`MAX_QUEUED_COMMANDS`] — but a local process opening
/// connections in a tight loop could still exhaust the thread budget and
/// wedge the engine. 8 concurrent clients comfortably covers a real
/// debugging session (one interactive `byro-dbg` shell plus a couple of
/// scripted probes); see #3449.
pub(crate) const MAX_CONCURRENT_CLIENTS: usize = 8;

/// Per-connection `TcpStream` registry shared between the listener and
/// `DebugServerHandle`. The listener pushes a `Weak` reference for
/// every accepted stream; per-client threads own the strong `Arc`. On
/// shutdown the handle walks the registry and calls
/// `shutdown(Shutdown::Both)` on every live stream — unblocks any
/// per-client thread parked in `read_timeout` (300 s default) so
/// process teardown doesn't have to wait for the natural timeout.
/// See #1009.
///
/// `Weak` (not `Arc`) so naturally-terminated per-client threads
/// (TCP EOF, normal disconnect) drop their stream and free the FD
/// without listener coordination. The listener prunes dead `Weak`
/// entries opportunistically (on each accept) so the registry doesn't
/// accumulate stale entries across a long-running session.
pub(crate) type StreamRegistry = Arc<Mutex<Vec<Weak<TcpStream>>>>;

/// Try to enqueue a debug command into the shared `CommandQueue`,
/// returning `(response_receiver, cancel_flag)` on success or `None`
/// when the queue is at capacity. Lock held only across the
/// check+push pair so concurrent per-client threads can't both slip
/// past the cap. The caller (per-client thread) retains a clone of
/// the `cancel_flag` to signal abandonment on its own `recv_timeout`
/// (#1007). See #1010 for the cap rationale.
pub(crate) fn try_enqueue_command(
    queue: &CommandQueue,
    request: DebugRequest,
) -> Option<(mpsc::Receiver<DebugResponse>, Arc<AtomicBool>)> {
    let (tx, rx) = mpsc::channel();
    let cancel = Arc::new(AtomicBool::new(false));
    let cancel_for_queue = Arc::clone(&cancel);
    let mut q = queue.lock().unwrap();
    if q.len() >= MAX_QUEUED_COMMANDS {
        return None;
    }
    q.push(PendingCommand {
        request,
        response_tx: tx,
        cancel: cancel_for_queue,
    });
    Some((rx, cancel))
}

/// Handle returned by [`spawn`] / [`crate::start`]. Owning the handle keeps
/// the listener thread alive; dropping it signals shutdown and joins the
/// listener cleanly. Per-client threads stay detached (they observe the
/// same shutdown flag and self-terminate when their next read returns),
/// since their natural termination on TCP EOF / 300 s read timeout / process
/// exit was already the accepted contract — see #855 / C6-NEW-02.
pub struct DebugServerHandle {
    listener: Option<JoinHandle<()>>,
    shutdown: Arc<AtomicBool>,
    local_addr: SocketAddr,
    /// Registry of accepted client streams (`Weak` so naturally-
    /// disconnected clients are pruned by reference-count alone).
    /// On `shutdown_and_join` the handle iterates this list AFTER the
    /// listener thread joins and calls `shutdown(Shutdown::Both)` on
    /// every live stream so per-client threads parked in
    /// `read_timeout` (300 s) exit promptly instead of waiting for the
    /// timeout to fire. See #1009.
    active_streams: StreamRegistry,
}

impl DebugServerHandle {
    /// Confirmed address of the bound listener. Construction cannot succeed
    /// until bind + non-blocking setup have both completed.
    pub fn local_addr(&self) -> SocketAddr {
        self.local_addr
    }

    /// Signal shutdown to the listener and (best-effort) join its thread.
    /// Idempotent; subsequent calls are no-ops. Per-client threads stay
    /// detached but will observe the same flag on their next read.
    pub fn shutdown_and_join(&mut self) {
        self.shutdown.store(true, Ordering::Release);
        // #1009 — shut down every live client socket so per-client
        // threads parked in `read_timeout` (300 s) exit immediately
        // instead of waiting for the timeout to fire. Runs BEFORE the
        // listener join so the listener doesn't accept a new client
        // mid-teardown. Each `shutdown(Both)` is best-effort —
        // already-closed sockets return `NotConnected` which is fine.
        {
            let mut active = self.active_streams.lock().unwrap();
            for weak in active.drain(..) {
                if let Some(stream) = weak.upgrade() {
                    let _ = stream.shutdown(Shutdown::Both);
                }
            }
        }
        if let Some(handle) = self.listener.take()
            && let Err(panic_payload) = handle.join() {
                log::warn!(
                    "Debug server listener thread panicked during shutdown: {:?}",
                    panic_payload
                );
            }
    }
}

impl Drop for DebugServerHandle {
    fn drop(&mut self) {
        self.shutdown_and_join();
    }
}

/// How long a busy port is retried before the bind fails: an engine that was just told to exit
/// (the previous run of a back-to-back smoke batch) can hold the port for a few seconds while it
/// tears down Vulkan and its threads.
pub const BIND_RETRY_WINDOW: Duration = Duration::from_secs(5);

/// Spawn the TCP listener thread and return the drain system + the
/// shutdown-aware handle. Holding the handle keeps the listener thread
/// alive; dropping it signals shutdown and joins cleanly.
pub fn spawn(port: u16) -> std::io::Result<(DebugDrainSystem, DebugServerHandle)> {
    spawn_with_bind_retry(port, BIND_RETRY_WINDOW)
}

/// Bind `127.0.0.1:port`, retrying an occupied port every 100 ms for up to `window`.
fn bind_with_retry(port: u16, window: Duration) -> std::io::Result<TcpListener> {
    let deadline = Instant::now() + window;
    let mut logged = false;
    loop {
        match TcpListener::bind(("127.0.0.1", port)) {
            Err(error) if error.kind() == std::io::ErrorKind::AddrInUse && Instant::now() < deadline => {
                if !logged {
                    log::warn!("debug server: 127.0.0.1:{port} is in use; retrying for up to {window:?}");
                    logged = true;
                }
                thread::sleep(Duration::from_millis(100));
            }
            result => return result,
        }
    }
}

/// [`spawn`] with an explicit retry window for an occupied port.
fn spawn_with_bind_retry(port: u16, window: Duration) -> std::io::Result<(DebugDrainSystem, DebugServerHandle)> {
    // Bind synchronously so callers cannot announce readiness while the
    // background thread is still racing (or has already failed) to claim the
    // port. Port 0 remains useful for collision-free tests.
    let listener = bind_with_retry(port, window)?;
    listener.set_nonblocking(true)?;
    let local_addr = listener.local_addr()?;

    let queue: CommandQueue = Arc::new(Mutex::new(Vec::new()));
    let system = DebugDrainSystem::new(queue.clone());
    let shutdown = Arc::new(AtomicBool::new(false));
    let shutdown_listener = Arc::clone(&shutdown);
    let active_streams: StreamRegistry = Arc::new(Mutex::new(Vec::new()));
    let active_streams_listener = Arc::clone(&active_streams);

    let handle = thread::Builder::new()
        .name("byro-debug-listener".to_string())
        .spawn(move || {
            listener_loop(listener, queue, shutdown_listener, active_streams_listener)
        })?;

    Ok((
        system,
        DebugServerHandle {
            listener: Some(handle),
            shutdown,
            local_addr,
            active_streams,
        },
    ))
}

fn listener_loop(
    listener: TcpListener,
    queue: CommandQueue,
    shutdown: Arc<AtomicBool>,
    active_streams: StreamRegistry,
) {
    loop {
        if shutdown.load(Ordering::Acquire) {
            log::info!("Debug listener received shutdown signal — exiting cleanly");
            return;
        }
        match listener.accept() {
            Ok((stream, addr)) => {
                log::info!("Debug client connected from {}", addr);
                // #1009 — wrap the stream in `Arc` so the listener can
                // hold a `Weak` reference for shutdown-side-channel
                // teardown. Per-client thread owns the strong Arc;
                // when it exits, the stream is freed and our Weak
                // upgrades to `None`. Opportunistically prune dead
                // Weak entries before pushing the new one so the
                // registry doesn't grow unbounded across the session.
                let stream_arc = Arc::new(stream);
                // #1172 — fold the post-accept shutdown check into the
                // critical section that pushes onto `active_streams`.
                // Pre-fix the check fired at the top of the Ok arm,
                // leaving a window between push and spawn where a
                // shutdown signal would still result in a per-client
                // thread being spawned. Doing it under the lock here
                // makes the check + push + spawn decision atomic.
                let refused = {
                    let mut active = active_streams.lock().unwrap();
                    if shutdown.load(Ordering::Acquire) {
                        // Drop the strong Arc → closes the socket; the
                        // Weak we never pushed won't survive either.
                        drop(stream_arc);
                        return;
                    }
                    active.retain(|w| w.upgrade().is_some());
                    // #3449 — check+push stays under the one lock this
                    // critical section already holds (no second lock, no
                    // separate atomic counter to keep in sync): `active`
                    // is already the live-connection count after the
                    // prune above, so the cap reuses that instead of
                    // duplicating it.
                    if active.len() >= MAX_CONCURRENT_CLIENTS {
                        true
                    } else {
                        active.push(Arc::downgrade(&stream_arc));
                        false
                    }
                };
                if refused {
                    log::warn!(
                        "Debug client {} refused — {} concurrent connections already active \
                         (#3449)",
                        addr,
                        MAX_CONCURRENT_CLIENTS
                    );
                    // Drop the strong Arc → closes the socket. No Weak was
                    // pushed for this connection, so there's nothing to
                    // prune later either.
                    drop(stream_arc);
                    continue;
                }
                let q = queue.clone();
                let s = Arc::clone(&shutdown);
                thread::Builder::new()
                    .name(format!("byro-debug-client-{}", addr))
                    .spawn(move || handle_client(stream_arc, q, s))
                    .ok();
            }
            Err(ref e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                // No pending connection — sleep briefly to avoid
                // busy-spin. #1173 — 50 ms was inflating shutdown
                // latency to ~50 ms worst-case (the listener can't
                // observe the shutdown flag while parked here, and
                // `set_nonblocking(true)` above means there's no
                // kernel-level way to interrupt the sleep). Dropping
                // to 5 ms keeps CPU negligible (~200 wakeups/s of a
                // load-bearing-zero loop) and cuts the shutdown
                // worst-case to ~5 ms — paired with the streaming
                // shutdown's 1 s timeout, total process-exit
                // latency drops from ~1.05 s to ~1.005 s.
                thread::sleep(Duration::from_millis(5));
            }
            Err(e) => {
                log::error!("Debug listener accept error: {}", e);
                thread::sleep(Duration::from_millis(100));
            }
        }
    }
}

fn handle_client(stream: Arc<TcpStream>, queue: CommandQueue, shutdown: Arc<AtomicBool>) {
    // Set blocking mode for the client stream (reader blocks on decode).
    // #1008 — pre-fix this site used `.expect()`, panicking the
    // per-client thread on FD exhaustion / socket-level kernel errors
    // without any `log::error!` to surface the cause. Listener kept
    // running and other clients were unaffected, but the failure mode
    // was invisible until process exit (default panic hook prints to
    // stderr). Mirror `cell_pre_parse_worker`'s log+return recovery.
    if let Err(e) = stream.set_nonblocking(false) {
        log::warn!(
            "debug-server: client setup failed (set_nonblocking): {} — closing connection",
            e
        );
        return;
    }
    stream.set_read_timeout(Some(Duration::from_secs(300))).ok();

    // #1009 — read and write through the same Arc<TcpStream> via
    // `&*stream`. `&TcpStream` impls both `Read` and `Write`, so no
    // `try_clone` (and its extra FD) is needed. The shutdown side-
    // channel (listener-held Weak) calls `shutdown(Both)` on this
    // same socket to unblock reads on teardown.
    let stream_ref: &TcpStream = &stream;
    let mut reader: &TcpStream = stream_ref;
    let mut writer = BufWriter::new(stream_ref);

    loop {
        // Server-wide shutdown check between requests so a flag flipped
        // after the previous response was sent terminates this thread
        // before it blocks on the next read (#855 / C6-NEW-02). Still
        // best-effort — a flag flipped *during* a long-idle read is only
        // observed when the read returns (EOF / next message / 300 s
        // timeout). Tighter responsiveness would require either a
        // shorter read timeout (which would disconnect idle CLI users)
        // or shutting down the socket from the listener side.
        if shutdown.load(Ordering::Acquire) {
            return;
        }
        // Read one request from the client.
        let request = match wire::decode_request(&mut reader) {
            Ok(req) => req,
            Err(e) => {
                if e.kind() == std::io::ErrorKind::UnexpectedEof {
                    log::info!("Debug client disconnected");
                } else {
                    log::warn!("Debug client read error: {}", e);
                }
                return;
            }
        };

        // #1010 — atomic check-and-push: if the queue is at capacity,
        // synchronously reject with an overload error without ever
        // enqueueing. Lock is held briefly across both ops so two
        // concurrent clients can't both slip past the cap.
        let Some((rx, cancel)) = try_enqueue_command(&queue, request) else {
            let response = DebugResponse::error(format!(
                "debug-server overloaded ({} commands in flight) — drop and retry",
                MAX_QUEUED_COMMANDS
            ));
            if let Err(e) = wire::send(&mut writer, &response) {
                log::warn!("Debug client write error during overload reject: {}", e);
                return;
            }
            continue;
        };

        // Wait for the drain system to process it (next frame).
        match rx.recv_timeout(COMMAND_RESPONSE_TIMEOUT) {
            Ok(response) => {
                let send_result = match wire::send(&mut writer, &response) {
                    Err(error) if error.kind() == std::io::ErrorKind::InvalidData => {
                        let fallback = DebugResponse::error(format!(
                            "response exceeded the {} byte debug-protocol limit",
                            byroredux_debug_protocol::wire::MAX_MESSAGE_SIZE
                        ));
                        wire::send(&mut writer, &fallback)
                    }
                    result => result,
                };
                if let Err(e) = send_result {
                    log::warn!("Debug client write error: {}", e);
                    return;
                }
            }
            Err(_) => {
                // Timeout — engine might be paused or very slow frame.
                // #1007 — signal abandonment to the drain system BEFORE
                // sending the error to the client. Cross-frame consumers
                // (currently only the screenshot path) check this flag
                // each frame; if set, they cancel any in-flight GPU
                // work and drop the bridge state instead of writing a
                // straggler PNG nobody is waiting for.
                cancel.store(true, Ordering::Release);
                let timeout_resp = DebugResponse::error("timeout waiting for engine response");
                if wire::send(&mut writer, &timeout_resp).is_err() {
                    return;
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Read;
    use std::time::Instant;

    /// #5149 — the whole trust model rests on the bind literal: no
    /// authentication, and the path confinement assumes a local caller. A
    /// change to `0.0.0.0` ("to reach it from a VM") would pass every
    /// existing guard and silently expose world mutation to the network —
    /// the severity table floors that at HIGH. This pins the listener to
    /// loopback at the socket level, whatever the bind line says.
    #[test]
    fn the_listener_binds_loopback_only() {
        let (_drain, handle) = spawn(0).expect("spawn on port 0");
        let addr = handle.local_addr();
        assert!(
            addr.ip().is_loopback(),
            "the debug server must stay loopback-bound, got {addr} — a non-loopback \
             bind exposes unauthenticated world mutation"
        );
    }

    /// Regression for #855 / C6-NEW-02. Dropping a [`DebugServerHandle`]
    /// signals shutdown to the listener thread and joins it cleanly
    /// within the listener's 50 ms `WouldBlock` poll cadence. Pre-fix
    /// the listener was detached and would only exit on process exit.
    ///
    /// Uses port 0 so the OS picks a free port — the test only verifies
    /// the lifecycle, not that we can connect to a known port (and
    /// running multiple cargo-test invocations in parallel would fight
    /// over a hardcoded port).
    #[test]
    fn dropping_handle_joins_listener_thread() {
        let (drain, handle) = spawn(0).unwrap();
        assert_ne!(handle.local_addr().port(), 0);
        // Drain system is held just to mirror the production flow where
        // it's moved into the scheduler. Dropping the handle is what
        // exercises the bug.
        drop(drain);

        let t0 = Instant::now();
        drop(handle);
        let elapsed = t0.elapsed();

        // Listener polls shutdown every 50 ms; allow a generous 2 s
        // ceiling so this test is robust on contended CI runners. The
        // pre-fix behaviour was an *infinite* hang on join, so any
        // bounded elapsed time below this ceiling proves the fix.
        assert!(
            elapsed < Duration::from_secs(2),
            "DebugServerHandle Drop took {:?} — listener join did not honour shutdown",
            elapsed,
        );
    }

    #[test]
    fn occupied_port_is_reported_before_a_handle_is_returned() {
        let occupied = TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let port = occupied.local_addr().unwrap().port();

        let error = match spawn_with_bind_retry(port, Duration::ZERO) {
            Ok(_) => panic!("debug listener unexpectedly bound occupied port {port}"),
            Err(error) => error,
        };
        assert_eq!(error.kind(), std::io::ErrorKind::AddrInUse);
    }

    /// A port freed within the retry window is bound: the previous engine of a back-to-back run
    /// releasing it while this one starts.
    #[test]
    fn a_port_freed_within_the_retry_window_is_bound() {
        let occupied = TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let port = occupied.local_addr().unwrap().port();
        let releaser = thread::spawn(move || {
            thread::sleep(Duration::from_millis(300));
            drop(occupied);
        });
        let (_drain, handle) = spawn_with_bind_retry(port, Duration::from_secs(5)).expect("bound once the port was freed");
        assert_eq!(handle.local_addr().port(), port);
        releaser.join().unwrap();
    }

    fn empty_queue() -> CommandQueue {
        Arc::new(Mutex::new(Vec::new()))
    }

    fn ping_request() -> DebugRequest {
        DebugRequest::Stats
    }

    /// #1010 — `try_enqueue_command` admits commands when the queue is
    /// below `MAX_QUEUED_COMMANDS`.
    #[test]
    fn try_enqueue_accepts_when_queue_has_capacity() {
        let queue = empty_queue();
        let rx = try_enqueue_command(&queue, ping_request());
        assert!(rx.is_some(), "enqueue must succeed on empty queue");
        assert_eq!(queue.lock().unwrap().len(), 1, "command landed");
    }

    /// #1010 — `try_enqueue_command` rejects when the queue is at
    /// capacity. Drains the receiver to prove the rejection is
    /// synchronous (no enqueue happened).
    #[test]
    fn try_enqueue_rejects_when_queue_is_full() {
        let queue = empty_queue();
        for _ in 0..MAX_QUEUED_COMMANDS {
            let rx = try_enqueue_command(&queue, ping_request());
            assert!(rx.is_some());
        }
        // Cap reached — next enqueue returns None.
        let rx = try_enqueue_command(&queue, ping_request());
        assert!(rx.is_none(), "enqueue at cap must reject");
        assert_eq!(
            queue.lock().unwrap().len(),
            MAX_QUEUED_COMMANDS,
            "no overflow push slipped through"
        );
    }

    /// #1010 — after draining, capacity returns and subsequent enqueues
    /// succeed.
    #[test]
    fn try_enqueue_accepts_again_after_drain() {
        let queue = empty_queue();
        for _ in 0..MAX_QUEUED_COMMANDS {
            try_enqueue_command(&queue, ping_request());
        }
        // Drain (simulating DebugDrainSystem).
        let _ = std::mem::take(&mut *queue.lock().unwrap());
        // Fresh capacity.
        let rx = try_enqueue_command(&queue, ping_request());
        assert!(rx.is_some(), "post-drain enqueue must succeed");
    }

    /// #1007 — `try_enqueue_command` produces a cancel flag shared
    /// with the enqueued `PendingCommand`. Per-client thread sets it
    /// on `recv_timeout`; drain-side consumers observe the same bit.
    #[test]
    fn try_enqueue_cancel_flag_is_shared_with_pending_command() {
        let queue = empty_queue();
        let (_rx, cancel) =
            try_enqueue_command(&queue, ping_request()).expect("empty queue must accept");

        // Per-client side flips the flag.
        cancel.store(true, Ordering::Release);

        // Drain side reads the same bit through the PendingCommand.
        let q = queue.lock().unwrap();
        assert_eq!(q.len(), 1);
        assert!(
            q[0].cancel.load(Ordering::Acquire),
            "PendingCommand.cancel must observe the per-client thread's signal"
        );
    }

    /// CWE-502 — the server reads with the request limit, not the 16 MB
    /// response limit: a header declaring one byte too many closes the
    /// socket without waiting for (or allocating around) a payload.
    #[test]
    fn an_oversized_request_header_closes_the_connection() {
        use std::io::Write;

        let (_drain, handle) = spawn(0).unwrap();
        let mut client = TcpStream::connect(handle.local_addr()).unwrap();
        client.set_read_timeout(Some(Duration::from_secs(2))).unwrap();
        let declared = byroredux_debug_protocol::wire::MAX_REQUEST_SIZE as u32 + 1;
        client.write_all(&declared.to_be_bytes()).unwrap();

        let n = client
            .read(&mut [0u8; 1])
            .expect("the server must close rather than wait for the payload");
        assert_eq!(n, 0);
    }

    /// #3449 — connections beyond `MAX_CONCURRENT_CLIENTS` are refused
    /// (socket closed immediately, no per-client thread spawned) rather
    /// than accepted unconditionally forever.
    #[test]
    fn connections_past_the_cap_are_refused() {
        let (_drain, handle) = spawn(0).unwrap();
        let addr = handle.local_addr();

        // Open MAX_CONCURRENT_CLIENTS real connections and keep every
        // socket alive — dropping one would let the listener's
        // opportunistic prune (`active.retain(...)`) free the slot
        // before the cap is actually exercised.
        let mut kept: Vec<TcpStream> = Vec::new();
        for _ in 0..MAX_CONCURRENT_CLIENTS {
            kept.push(TcpStream::connect(addr).expect("connection under the cap must succeed"));
        }
        // Let the listener thread's accept loop (polls every 5 ms, see
        // its own WouldBlock arm above) catch up and register each
        // connection in `active_streams` before probing the cap.
        thread::sleep(Duration::from_millis(200));

        // One more, past the cap: TCP `connect()` itself still succeeds
        // (the kernel completes the handshake before `accept()` even
        // runs), but the listener must close it immediately without
        // ever spawning `handle_client` — so a read observes a clean
        // EOF instead of blocking or receiving a response.
        let mut refused = TcpStream::connect(addr)
            .expect("connect() succeeds regardless — refusal happens after accept()");
        refused
            .set_read_timeout(Some(Duration::from_secs(2)))
            .unwrap();
        let mut buf = [0u8; 1];
        let n = refused
            .read(&mut buf)
            .expect("a refused connection must be closed cleanly (EOF), not hang or error");
        assert_eq!(
            n, 0,
            "connection past MAX_CONCURRENT_CLIENTS must be closed by the listener, not accepted"
        );

        drop(kept);
        drop(handle);
    }
}
