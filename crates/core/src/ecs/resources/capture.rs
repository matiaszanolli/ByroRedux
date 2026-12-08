//! Frame capture hand-off between the renderer and its consumers: the
//! screenshot bridge and the depth capture bridge.

use crate::ecs::resource::Resource;

/// Bridge for requesting screenshots from the renderer.
/// Atomically claim ownership via [`ScreenshotBridge::try_claim`]; the
/// renderer captures the next frame and places PNG bytes in `result`.
/// [`ScreenshotBridge::take_result_for`] consumes the bytes only when
/// the calling consumer matches the in-flight owner.
///
/// Two consumers exist by design: the CLI `--screenshot path.png`
/// deadline loop and the debug-server `DebugRequest::Screenshot`
/// handler. Pre-#1006 both could fire concurrently and race on the
/// single result slot — last drainer won the PNG, the other reported
/// "timed out" and the user's path argument was silently ignored.
/// The owner-tagged API rejects the second caller with `false` from
/// `try_claim`; the rejected consumer surfaces a "screenshot in
/// progress (claimed by ...)" error to its user.
pub struct ScreenshotBridge {
    pub requested: std::sync::Arc<std::sync::atomic::AtomicBool>,
    pub result: std::sync::Arc<std::sync::Mutex<Option<Vec<u8>>>>,
    /// Atomic owner tag — `SCREENSHOT_OWNER_NONE` / `_CLI` / `_DEBUG_SERVER`.
    /// CAS'd from NONE → owner by `try_claim`, reset to NONE by
    /// successful `take_result_for` or by `cancel`.
    pub owner: std::sync::Arc<std::sync::atomic::AtomicU8>,
    /// Monotonic capture generation, shared with the renderer (#1603).
    ///
    /// `owner` cannot distinguish a *cancelled* in-flight capture from a
    /// fresh claim that reuses the same owner tag, so it can't gate the
    /// renderer's private `screenshot_pending_readback` latch: a copy
    /// recorded under owner X, cancelled mid-flight, then a new claim by
    /// the same owner X, would let the straggler readback publish into
    /// the new claimant's slot. This generation does: the renderer
    /// captures it when it records the copy and only publishes the PNG if
    /// it still matches at readback time. [`cancel`](Self::cancel) bumps
    /// it, invalidating any capture recorded before the cancel.
    pub generation: std::sync::Arc<std::sync::atomic::AtomicU64>,
}

/// Renderer-side depth-capture request/result channel (#3308).
///
/// Sibling of [`ScreenshotBridge`], deliberately thinner: the depth capture
/// has a shared result slot for the `depth.stats` and `depth.sample`
/// console diagnostics. Either command consumes the latest result and arms
/// the next capture. Keep the camera fixed while sampling because a result
/// can belong to an earlier frame. This is separate from the golden-frame
/// comparison `ScreenshotBridge` feeds, where capture ownership matters.
///
/// `samples` are raw `D32_SFLOAT` values; hand them to
/// [`crate::ecs::components::Camera::analyze_depth_field`] rather than
/// interpreting them at the call site.
pub struct DepthCaptureBridge {
    pub requested: std::sync::Arc<std::sync::atomic::AtomicBool>,
    /// The most recent completed capture, or `None` if none has landed since
    /// the last [`take_result`](Self::take_result).
    pub result: std::sync::Arc<std::sync::Mutex<Option<DepthCapture>>>,
    /// `Some(format_name)` when this device cannot be captured at all, naming
    /// the depth format it selected instead. `None` when capture is
    /// supported.
    ///
    /// #4003 — the renderer refuses to capture unless `find_depth_format`
    /// selected `D32_SFLOAT`, because the staging sizing and the
    /// f32-per-sample readback decode both hardcode that layout and a
    /// confidently-wrong capture is worse than none (#3570). Vulkan mandates
    /// `D16_UNORM` depth-attachment support but not `D32_SFLOAT`, so the
    /// refusal is reachable on real hardware. It had no path back to the
    /// caller: [`take_result`](Self::take_result) simply stayed `None`
    /// forever, and `depth.stats` answered every invocation with "armed —
    /// come back in a frame or two". The only trace was a `log::warn!` in
    /// the renderer's log stream, which a `byro-dbg` console session does
    /// not see.
    ///
    /// Filled in at init rather than on refusal, which is what lets the
    /// console report it on the *first* invocation instead of arming a
    /// request that can never complete. The format is a display name rather
    /// than a `vk::Format`, since this crate does not depend on `ash` — and
    /// the renderer owns the "which formats are capturable" rule anyway, so
    /// the decision belongs on its side of the boundary, not this one's.
    pub unsupported_format: Option<String>,
}

/// One captured depth attachment, as raw `D32_SFLOAT` samples.
///
/// Lives here rather than in the renderer so the renderer's result slot and
/// this resource can be the *same* `Arc` — a translation step between two
/// shapes would be one more place for the extent and the sample buffer to
/// disagree, which is exactly the class of bug the capture exists to detect.
#[derive(Debug, Clone)]
pub struct DepthCapture {
    pub width: u32,
    pub height: u32,
    /// Row-major, `width * height` encoded depth values in `[0, 1]`.
    pub samples: Vec<f32>,
}

impl Resource for DepthCaptureBridge {}

impl DepthCaptureBridge {
    /// Ask the renderer to copy the next frame's depth attachment. The
    /// result lands one frame later, once the fence proves the GPU is done.
    pub fn request(&self) {
        self.requested
            .store(true, std::sync::atomic::Ordering::Release);
    }

    /// Take the most recent capture, leaving the slot empty.
    pub fn take_result(&self) -> Option<DepthCapture> {
        self.result.lock().unwrap_or_else(|e| e.into_inner()).take()
    }

    /// The depth format this device selected, when it is one the capture
    /// path cannot decode. `None` means capture is supported — see
    /// [`unsupported_format`](Self::unsupported_format).
    ///
    /// Callers should consult this **before** [`request`](Self::request):
    /// arming a request the renderer will refuse produces no result and no
    /// console-visible reason (#4003).
    pub fn unsupported_reason(&self) -> Option<&str> {
        self.unsupported_format.as_deref()
    }
}

/// `ScreenshotBridge` is idle — neither CLI nor debug-server holds it.
pub const SCREENSHOT_OWNER_NONE: u8 = 0;
/// CLI `--screenshot` deadline loop owns the in-flight request.
pub const SCREENSHOT_OWNER_CLI: u8 = 1;
/// Debug-server `DebugRequest::Screenshot` owns the in-flight request.
pub const SCREENSHOT_OWNER_DEBUG_SERVER: u8 = 2;

impl ScreenshotBridge {
    /// Set `requested = true` without owner-gating. Kept for
    /// renderer-internal use (the staging-copy poll loop on the
    /// device side which doesn't care about consumer identity).
    /// **New CLI / debug-server code should use [`try_claim`]
    /// instead** so the two consumers can't collide. See #1006.
    pub fn request(&self) {
        self.requested
            .store(true, std::sync::atomic::Ordering::Release);
    }

    /// Atomically claim the bridge for `owner` and set `requested = true`.
    /// Returns `true` on successful claim, `false` when another owner
    /// (or the same owner re-claiming a still-in-flight request)
    /// already holds the bridge.
    ///
    /// `owner` must be `SCREENSHOT_OWNER_CLI` or
    /// `SCREENSHOT_OWNER_DEBUG_SERVER` — passing `_NONE` is a logic
    /// error.
    pub fn try_claim(&self, owner: u8) -> bool {
        debug_assert!(
            owner == SCREENSHOT_OWNER_CLI || owner == SCREENSHOT_OWNER_DEBUG_SERVER,
            "ScreenshotBridge::try_claim must be called with CLI or DEBUG_SERVER, not NONE"
        );
        if self
            .owner
            .compare_exchange(
                SCREENSHOT_OWNER_NONE,
                owner,
                std::sync::atomic::Ordering::AcqRel,
                std::sync::atomic::Ordering::Acquire,
            )
            .is_err()
        {
            return false;
        }
        self.requested
            .store(true, std::sync::atomic::Ordering::Release);
        true
    }

    /// Read the current in-flight owner (CLI / DebugServer / None).
    /// Useful for surfacing a precise rejection message when
    /// `try_claim` fails.
    pub fn current_owner(&self) -> u8 {
        self.owner.load(std::sync::atomic::Ordering::Acquire)
    }

    pub fn take_result(&self) -> Option<Vec<u8>> {
        // #1174 — recover from poison. The state inside the mutex
        // (`Option<Vec<u8>>`) is a plain value with no invariants that
        // a panicking writer could have left half-formed; treating a
        // poisoned bridge as "PNG-encode failed → result empty" is the
        // correct contract.
        self.result.lock().unwrap_or_else(|e| e.into_inner()).take()
    }

    /// Owner-gated result drain. Returns `Some(bytes)` only when the
    /// in-flight owner matches `owner` AND a result is available.
    /// On a successful take, atomically resets the owner to
    /// `SCREENSHOT_OWNER_NONE` so the next request can claim a fresh
    /// bridge. Mismatched owners get `None` even if bytes exist —
    /// the bytes stay queued for their rightful claimant. See #1006.
    pub fn take_result_for(&self, owner: u8) -> Option<Vec<u8>> {
        if self.owner.load(std::sync::atomic::Ordering::Acquire) != owner {
            return None;
        }
        // #1174 — see `take_result` for poison-recovery rationale.
        let bytes = self
            .result
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .take()?;
        // Release the bridge for the next consumer.
        self.owner
            .store(SCREENSHOT_OWNER_NONE, std::sync::atomic::Ordering::Release);
        Some(bytes)
    }

    /// Cancel a pending request and discard any straggler result bytes.
    ///
    /// Pre-#1011, a `DebugDrainSystem` timeout cleared
    /// `pending_screenshot = None` but left `requested = true` if the
    /// renderer hadn't yet observed it (renderer paused, swapchain
    /// recreate). The renderer would later drain the request and write
    /// a result that nobody was waiting for — the bytes sat in
    /// `result.lock()` until the *next* screenshot request claimed
    /// them, leaking a stale PNG into the wrong response.
    ///
    /// Returns `true` when state was actually mutated (request was in
    /// flight or result was buffered). The boolean is informational —
    /// callers don't need to branch on it.
    pub fn cancel(&self) -> bool {
        let had_request = self
            .requested
            .swap(false, std::sync::atomic::Ordering::AcqRel);
        // #1174 — see `take_result` for poison-recovery rationale.
        let had_result = self
            .result
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .take()
            .is_some();
        // #1006 — release ownership so the next consumer can claim.
        self.owner
            .store(SCREENSHOT_OWNER_NONE, std::sync::atomic::Ordering::Release);
        // #1603 — bump the capture generation so a copy already recorded
        // into the renderer's staging buffer (but not yet read back) is
        // rejected when its delayed readback completes, instead of
        // publishing a stale PNG into the next claimant's result slot.
        self.generation
            .fetch_add(1, std::sync::atomic::Ordering::AcqRel);
        had_request || had_result
    }

    /// Current capture generation (#1603). The renderer captures this
    /// when it records a screenshot copy and passes it back to
    /// [`readback_is_current`](Self::readback_is_current) before
    /// publishing the encoded PNG.
    pub fn generation(&self) -> u64 {
        self.generation.load(std::sync::atomic::Ordering::Acquire)
    }

    /// Whether a readback captured at `captured_generation` is still the
    /// live capture — i.e. no [`cancel`](Self::cancel) has intervened
    /// since the copy was recorded. The renderer gates its
    /// `screenshot_result` write on this so a cancelled-then-resumed
    /// straggler is discarded rather than served to a later claimant.
    /// #1603.
    pub fn readback_is_current(&self, captured_generation: u64) -> bool {
        self.generation() == captured_generation
    }
}

impl Resource for ScreenshotBridge {}
