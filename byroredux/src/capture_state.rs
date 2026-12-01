//! One-off output and camera-override state carried by [`crate::App`] (#6696).
//!
//! The `--screenshot` request latch and deadline, `--linear-capture`, the
//! Mitsuba and material-dump exports, and the `--camera-pos` /
//! `--camera-forward` overrides. One `capture` field on `App` replaces nine
//! loose ones. Per-frame bench capture (`--bench-capture-every`) stays with
//! [`crate::bench_state::BenchState`]. `Default` is the construction contract:
//! nothing requested, no override.

/// One-off output and camera-override state. See the module docs.
#[derive(Default)]
pub(crate) struct CaptureState {
    /// When set, request a screenshot on the bench-exit frame and
    /// write the PNG to this path before quitting. Requires
    /// `bench.frames_target` to be set (otherwise there is no
    /// deterministic capture frame). See `--screenshot`.
    pub(crate) screenshot_path: Option<String>,
    /// The `--screenshot` path while its PNG is still owed: set at boot and
    /// cleared only by a successful write. The capture path may give up on
    /// `screenshot_path` (bridge claimed, timeout), or the engine may quit
    /// before reaching it; [`Self::outcome`] turns what is left
    /// here into the process's error exit.
    screenshot_owed: Option<String>,
    /// `--linear-capture PATH [--linear-capture-frames N]`: on the
    /// bench-exit frame, average the next N frames of composite's
    /// scene-linear output (before bloom, exposure, grading and tone
    /// mapping) and write a 32-bit-float RGB OpenEXR to PATH (M-LIGHT
    /// RLT-REF-007, M51 PTR-OUT-001). The presented PNG of `--screenshot`
    /// is a separate artefact and unchanged.
    pub(crate) linear_capture: Option<crate::linear_capture::LinearCaptureCli>,
    /// `--export-mitsuba DIR` (M51 PTR-VAL-004): write the Cornell reference
    /// scene to a Mitsuba 3 directory after the first rendered frame.
    pub(crate) export_mitsuba_dir: Option<std::path::PathBuf>,
    /// `--export-mitsuba-frame F`: export after bench frame F is drawn
    /// rather than the first (M-LIGHT RLT-EXP-001: a mid-animation pose).
    pub(crate) export_mitsuba_frame: u32,
    /// `--material-dump PATH` (M-LIGHT A9, RLT-IBL-008): the loaded scene's
    /// material classes, written after the first rendered frame.
    pub(crate) material_dump_path: Option<std::path::PathBuf>,
    /// Optional override for the computed initial camera position —
    /// `--camera-pos x,y,z`. Applied during scene setup before the
    /// first frame. None = use the default auto-frame-scene placement.
    pub(crate) camera_pos_override: Option<(f32, f32, f32)>,
    /// Optional override for the initial camera forward vector —
    /// `--camera-forward x,y,z`. Will be normalized at scene setup.
    /// Requires `camera_pos_override` to have meaning.
    pub(crate) camera_forward_override: Option<(f32, f32, f32)>,
    /// Set once the bench-exit path fires the screenshot request.
    /// Prevents re-requesting on every frame while we pump the
    /// capture / encode pipeline.
    pub(crate) screenshot_requested: bool,
    /// Remaining frames to wait for the PNG result before giving up.
    /// Decremented each AboutToWait pass while the result slot is
    /// empty.
    pub(crate) screenshot_deadline_frames: u32,
}

impl CaptureState {
    /// Parse-time rule for `--screenshot`: the PNG is taken on the bench-exit
    /// frame, so without `--bench-frames` it could never be written.
    pub(crate) fn check_screenshot_args(
        path: Option<&str>,
        bench_frames: Option<u32>,
    ) -> Result<(), &'static str> {
        match (path, bench_frames) {
            (Some(_), None) => Err("--screenshot requires --bench-frames N"),
            _ => Ok(()),
        }
    }

    /// Record the boot request.
    pub(crate) fn request_screenshot(&mut self, path: Option<String>) {
        self.screenshot_owed = path.clone();
        self.screenshot_path = path;
    }

    /// Write the captured PNG. Only success settles the request.
    pub(crate) fn store_screenshot(&mut self, path: &str, png: &[u8]) {
        match std::fs::write(path, png) {
            Ok(()) => {
                self.screenshot_owed = None;
                println!("screenshot: wrote {} bytes to {}", png.len(), path)
            }
            Err(e) => eprintln!("screenshot: failed to write {}: {e}", path),
        }
    }

    /// Asked once, after the event loop ends: an error here is the engine's
    /// exit status, so a harness cannot read a failed `--screenshot` or
    /// `--linear-capture` as success. Names every output still missing.
    pub(crate) fn outcome(&self) -> Result<(), String> {
        let screenshot = self
            .screenshot_owed
            .as_ref()
            .map(|path| format!("--screenshot {path} was requested but not written"));
        let linear = self.linear_capture.as_ref().and_then(|capture| capture.unwritten());
        let missing: Vec<String> = screenshot.into_iter().chain(linear).collect();
        if missing.is_empty() {
            Ok(())
        } else {
            Err(missing.join("; "))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::CaptureState;

    fn scratch_png(name: &str) -> std::path::PathBuf {
        std::env::temp_dir().join(format!("byro-capture-state-{}-{name}.png", std::process::id()))
    }

    #[test]
    fn a_screenshot_needs_a_bench_frame_to_be_taken_on() {
        assert!(CaptureState::check_screenshot_args(Some("a.png"), None).is_err());
        assert!(CaptureState::check_screenshot_args(Some("a.png"), Some(1)).is_ok());
        assert!(CaptureState::check_screenshot_args(None, None).is_ok());
    }

    #[test]
    fn a_run_that_asked_for_no_screenshot_succeeds() {
        let mut capture = CaptureState::default();
        capture.request_screenshot(None);
        assert_eq!(capture.outcome(), Ok(()));
    }

    /// Covers every path that never reaches the write: a claimed bridge (which
    /// drops `screenshot_path`), a timeout, and an engine that quits first.
    #[test]
    fn a_requested_screenshot_that_is_never_written_fails_the_run() {
        let mut capture = CaptureState::default();
        capture.request_screenshot(Some("never.png".to_owned()));
        capture.screenshot_path = None;
        let error = capture.outcome().unwrap_err();
        assert!(error.contains("never.png"), "{error}");
    }

    #[test]
    fn one_failure_report_names_both_missing_outputs() {
        let args = ["--linear-capture".to_owned(), "never.exr".to_owned()];
        let mut capture = CaptureState {
            linear_capture: crate::linear_capture::LinearCaptureCli::from_args(&args, Some(1))
                .unwrap(),
            ..CaptureState::default()
        };
        assert!(capture.outcome().unwrap_err().contains("never.exr"));
        capture.request_screenshot(Some("never.png".to_owned()));
        let error = capture.outcome().unwrap_err();
        assert!(error.contains("never.png") && error.contains("never.exr"), "{error}");
    }

    #[test]
    fn a_failed_write_fails_the_run() {
        let path = scratch_png("no-such-dir").join("frame.png");
        let path = path.to_str().unwrap();
        let mut capture = CaptureState::default();
        capture.request_screenshot(Some(path.to_owned()));
        capture.store_screenshot(path, b"png");
        assert!(capture.outcome().is_err());
    }

    #[test]
    fn a_written_screenshot_settles_the_request() {
        let file = scratch_png("written");
        let path = file.to_str().unwrap();
        let mut capture = CaptureState::default();
        capture.request_screenshot(Some(path.to_owned()));
        capture.store_screenshot(path, b"png");
        let written = std::fs::read(&file);
        std::fs::remove_file(&file).ok();
        assert_eq!(written.unwrap(), b"png");
        assert_eq!(capture.outcome(), Ok(()));
    }
}
