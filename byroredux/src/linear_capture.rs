//! `--linear-capture PATH [--linear-capture-frames N]`: on the bench-exit
//! frame, average the next N frames of composite's scene-linear output and
//! write a 32-bit-float RGB OpenEXR (M-LIGHT RLT-REF-007, M51 PTR-OUT-001).
//!
//! The M-LIGHT gates compare linear radiance, never the 8-bit tone-mapped
//! PNG `--screenshot` writes, and they average a stated number of frames so
//! a capture's noise floor is a property of that count. The renderer side
//! (`VulkanContext::request_linear_capture_at`) copies composite's scene image
//! before bloom; this file holds only the argument contract and the
//! per-tick drive `about_to_wait` calls after `advance_screenshot_request`.
//!
//! `--linear-capture-at F1,F2,…` instead writes one single-frame capture
//! during each listed bench frame, to PATH with `{frame}` replaced by the
//! frame index (M-LIGHT RLT-SHD-002 / -010: the temporal gates sample a
//! motion and the frames after it stops). The request is issued before that
//! frame's draw, so the capture shows the pose the bench path chose for it.
//! A listed frame that arrives while the previous capture is still in flight
//! is reported as skipped.
//!
//! As with `--screenshot`, the engine exits with an error unless every
//! requested EXR is written: skipped, failed, timed out, or never reached
//! because the engine quit first.
//!
//! `--linear-capture-tap post-taa` reads TAA's resolved output instead of
//! composite's (post-bloom, post-reconstruction; `final` view only), the
//! image the temporal gates measure. The default, `pre-bloom`, is the
//! unreconstructed scene-linear image every reference gate compares.
//! Denoiser comparisons pair the R0 target with a `gi_eligible` mask capture
//! and clear-background pixels so scoring follows the renderer's material
//! predicate rather than a depth or mesh-ID approximation.
//!
//! Like `--bench-capture-every`, this is a capture mode: the copy stalls
//! nothing on the GPU, but the per-frame host readback is not free, so take
//! `bench:` timings in a separate run.

use std::path::{Path, PathBuf};

use byroredux_renderer::vulkan::context::{LinearCaptureReport, LinearCaptureTarget};

use crate::cli_args::parse_string_arg;

/// Ticks to wait past the last owed frame before giving up (the same
/// slack `--screenshot` allows).
const DEADLINE_SLACK_FRAMES: u32 = 60;

#[derive(Debug)]
pub(crate) struct LinearCaptureCli {
    pub path: PathBuf,
    pub frames: u32,
    /// `Some(ticks_left)` once the request is issued.
    pub deadline: Option<u32>,
    pub finished: bool,
    /// `--linear-capture-at`: bench frames to capture, ascending. Empty for
    /// the single bench-exit capture.
    pub at: Vec<u32>,
    /// Index into `at` of the next frame to capture.
    pub next: usize,
    /// The frame whose capture is in flight.
    pub in_flight: Option<u32>,
    /// `--linear-capture-tap`: where every capture of this run reads.
    pub tap: byroredux_renderer::vulkan::context::LinearCaptureTap,
    /// R0 target and validity mask attached to a denoiser capture.
    target: Option<LinearCaptureTarget>,
    /// Header fields shared by every capture in this run.
    metadata: Vec<(String, String)>,
    /// Final bench frame for an exit-time capture.
    exit_frame: u32,
    /// Frame on which capture mode explicitly forces a temporal history reset.
    forced_discontinuity_at: Option<u32>,
    forced_discontinuity_signaled: bool,
    /// The files this run still owes: PATH, or one per listed frame. Only a
    /// successful write removes one; what is left at exit fails the run.
    owed: Vec<PathBuf>,
}

/// What the caller does after one tick of [`LinearCaptureCli::advance`].
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum LinearCaptureStep {
    /// Keep rendering frames; the capture is still owed.
    Pending,
    /// Landed, failed or timed out — the bench may exit.
    Done,
}

impl LinearCaptureCli {
    /// Parse the two flags. `Ok(None)` when `--linear-capture` is absent.
    pub(crate) fn from_args(
        args: &[String],
        bench_frames: Option<u32>,
    ) -> Result<Option<Self>, String> {
        let frames = parse_string_arg(args, "--linear-capture-frames");
        let at = parse_string_arg(args, "--linear-capture-at");
        let tap = parse_string_arg(args, "--linear-capture-tap");
        let target_path = parse_string_arg(args, "--linear-capture-target");
        let target_mask_path = parse_string_arg(args, "--linear-capture-target-mask");
        let target_frames = parse_string_arg(args, "--linear-capture-target-frames");
        let target_tier = parse_string_arg(args, "--linear-capture-target-tier");
        let discontinuity_at = parse_string_arg(args, "--linear-capture-discontinuity-at");
        let after_discontinuity = parse_string_arg(args, "--linear-capture-after-discontinuity");
        let Some(path) = parse_string_arg(args, "--linear-capture") else {
            if frames.is_some()
                || at.is_some()
                || tap.is_some()
                || target_path.is_some()
                || target_mask_path.is_some()
                || target_frames.is_some()
                || target_tier.is_some()
                || discontinuity_at.is_some()
                || after_discontinuity.is_some()
            {
                return Err("linear capture options require --linear-capture PATH".to_owned());
            }
            return Ok(None);
        };
        use byroredux_renderer::vulkan::context::LinearCaptureTap;
        let tap = match tap.as_deref() {
            None | Some("pre-bloom") => LinearCaptureTap::PreBloom,
            Some("post-taa") => LinearCaptureTap::PostTaa,
            Some("denoiser") => LinearCaptureTap::Denoiser,
            Some("r0-target") => LinearCaptureTap::R0Target,
            Some(other) => {
                return Err(format!(
                    "--linear-capture-tap '{other}' is not pre-bloom, post-taa, denoiser or r0-target"
                ));
            }
        };
        let mut at = match at {
            None => Vec::new(),
            Some(list) => {
                if !path.contains("{frame}") {
                    return Err("--linear-capture-at needs a PATH containing {frame}".to_owned());
                }
                let mut frames: Vec<u32> = list
                    .split(',')
                    .map(|f| {
                        f.trim()
                            .parse::<u32>()
                            .map_err(|_| format!("--linear-capture-at: '{f}' is not a frame index"))
                    })
                    .collect::<Result<_, _>>()?;
                frames.sort_unstable();
                frames.dedup();
                frames
            }
        };
        if bench_frames.is_none() {
            return Err("--linear-capture requires --bench-frames N".to_owned());
        }
        let frames = match frames {
            None => 1,
            Some(text) => match text.parse::<u32>() {
                Ok(n) if n > 0 => n,
                _ => {
                    return Err(format!(
                        "--linear-capture-frames '{text}' is not a positive frame count"
                    ));
                }
            },
        };
        let forced_discontinuity_at = match (discontinuity_at, after_discontinuity.as_deref()) {
            (None, None) => None,
            (Some(frame), Some(_)) => Some(frame.parse::<u32>().map_err(|_| {
                format!("--linear-capture-discontinuity-at '{frame}' is not a frame index")
            })?),
            (Some(_), None) => {
                return Err("--linear-capture-discontinuity-at requires --linear-capture-after-discontinuity".to_owned());
            }
            (None, Some(_)) => {
                return Err("--linear-capture-after-discontinuity requires --linear-capture-discontinuity-at".to_owned());
            }
        };
        let frames_after_discontinuity = after_discontinuity
            .as_deref()
            .map(|value| {
                value.parse::<u32>().map_err(|_| {
                    format!("--linear-capture-after-discontinuity '{value}' is not a frame count")
                })
            })
            .transpose()?;
        if let (Some(discontinuity_frame), Some(after)) =
            (forced_discontinuity_at, frames_after_discontinuity)
        {
            let capture_frame = discontinuity_frame
                .checked_add(after)
                .ok_or_else(|| "forced discontinuity capture frame overflows u32".to_owned())?;
            let exit_frame = bench_frames.unwrap_or(1).saturating_sub(1);
            if capture_frame > exit_frame {
                return Err(format!(
                    "capture frame {capture_frame} after forced discontinuity exceeds final bench frame {exit_frame}"
                ));
            }
            at.push(capture_frame);
            at.sort_unstable();
            at.dedup();
        }
        let target = if tap == byroredux_renderer::vulkan::context::LinearCaptureTap::Denoiser {
            if frames != 1 {
                return Err("--linear-capture-tap denoiser captures one input frame; average the R0 target separately".to_owned());
            }
            let target_path = target_path
                .ok_or_else(|| "denoiser capture needs --linear-capture-target PATH".to_owned())?;
            let target_mask_path = target_mask_path.ok_or_else(|| {
                "denoiser capture needs --linear-capture-target-mask PATH from gi_eligible"
                    .to_owned()
            })?;
            if target_tier.as_deref().is_some_and(|tier| tier != "R0") {
                return Err("denoiser Phase 1 captures require an R0 target".to_owned());
            }
            Some(load_r0_target(
                &target_path,
                &target_mask_path,
                target_tier,
                target_frames.as_deref(),
            )?)
        } else {
            if target_path.is_some()
                || target_mask_path.is_some()
                || target_frames.is_some()
                || target_tier.is_some()
            {
                return Err(
                    "--linear-capture-target options require --linear-capture-tap denoiser"
                        .to_owned(),
                );
            }
            None
        };
        if matches!(tap, LinearCaptureTap::Denoiser | LinearCaptureTap::R0Target) {
            if parse_string_arg(args, "--bench-mode").is_none() {
                return Err("denoiser captures require an explicit --bench-mode".to_owned());
            }
            if parse_string_arg(args, "--rt-test-ray-quality-tier").is_none() {
                return Err(
                    "denoiser captures require a pinned --rt-test-ray-quality-tier".to_owned(),
                );
            }
            if parse_string_arg(args, "--upscaler").is_none() {
                return Err("denoiser captures require an explicit --upscaler".to_owned());
            }
            if !args.iter().any(|arg| arg == "--rt-test-no-jitter") {
                return Err("denoiser captures require --rt-test-no-jitter so paired R0 inputs use pixel centres".to_owned());
            }
        }
        if args.iter().any(|arg| arg == "--game" || arg == "--esm") {
            ensure_local_capture_is_external(Path::new(&path))?;
        }
        let metadata = capture_metadata(args);
        let mut capture = Self {
            path: PathBuf::from(path),
            frames,
            deadline: None,
            finished: false,
            at,
            next: 0,
            in_flight: None,
            tap,
            target,
            metadata,
            exit_frame: bench_frames.unwrap_or(1).saturating_sub(1),
            forced_discontinuity_at,
            forced_discontinuity_signaled: false,
            owed: Vec::new(),
        };
        capture.owed = if capture.at.is_empty() {
            vec![capture.path.clone()]
        } else {
            capture
                .at
                .iter()
                .map(|&frame| capture.path_for(frame))
                .collect()
        };
        Ok(Some(capture))
    }

    /// Report one finished capture; only a written file stops being owed.
    fn settle(&mut self, outcome: Result<LinearCaptureReport, String>, frame: Option<u32>) {
        let at = frame
            .map(|f| format!(", bench_frame={f}"))
            .unwrap_or_default();
        match outcome {
            Ok(report) => match write_capture_manifest(&report, self.tap) {
                Ok(()) => {
                    self.owed.retain(|path| *path != report.path);
                    println!(
                        "linear-capture: wrote {} ({}x{}, frames={}, nonfinite={}{at})",
                        report.path.display(),
                        report.width,
                        report.height,
                        report.frames,
                        report.nonfinite_samples
                    )
                }
                Err(error) => eprintln!(
                    "linear-capture: EXR was written to {}, but metadata export failed: {error}",
                    report.path.display()
                ),
            },
            Err(e) => eprintln!("linear-capture: failed: {e}"),
        }
    }

    /// The error for the process's exit when an EXR was requested but never
    /// written; `None` once every one is on disk.
    pub(crate) fn unwritten(&self) -> Option<String> {
        if self.owed.is_empty() {
            return None;
        }
        let paths: Vec<_> = self.owed.iter().map(|p| p.display().to_string()).collect();
        Some(format!(
            "--linear-capture {} was requested but not written",
            paths.join(", ")
        ))
    }

    fn path_for(&self, frame: u32) -> PathBuf {
        PathBuf::from(
            self.path
                .to_string_lossy()
                .replace("{frame}", &frame.to_string()),
        )
    }

    /// `--linear-capture-at`: called every frame before its draw with the
    /// bench frame about to be drawn. Collects a landed capture, then
    /// requests this frame's if it is listed; returns whether it did.
    pub(crate) fn advance_sequence(
        &mut self,
        ctx: &mut byroredux_renderer::VulkanContext,
        frame: u32,
        camera_pose: Option<([f32; 3], [f32; 3])>,
    ) -> bool {
        if self.at.is_empty() {
            return false;
        }
        let mut requested = false;
        if self.forced_discontinuity_at == Some(frame) && !self.forced_discontinuity_signaled {
            ctx.signal_temporal_discontinuity(
                crate::streaming_helpers::SVGF_TAA_STREAMING_RECOVERY_FRAMES,
            );
            self.forced_discontinuity_signaled = true;
        }
        if let Some(captured) = self.in_flight
            && let Some(outcome) = ctx.take_linear_capture_outcome()
        {
            self.settle(outcome, Some(captured));
            self.in_flight = None;
        }
        while self.next < self.at.len() && self.at[self.next] <= frame {
            let due = self.at[self.next];
            self.next += 1;
            if due == frame && self.in_flight.is_none() {
                self.request_capture(ctx, self.path_for(frame), 1, frame, camera_pose);
                self.in_flight = Some(frame);
                requested = true;
            } else {
                eprintln!("linear-capture: frame {due} skipped (a capture was in flight)");
            }
        }
        requested
    }

    /// Whether the capture has been requested (or is over), so a gate that holds the first request
    /// knows it is too late to hold.
    pub(crate) fn started(&self) -> bool {
        self.deadline.is_some() || self.finished
    }

    /// One `about_to_wait` tick after the bench target is reached: issue the
    /// request, then poll the renderer for its outcome.
    pub(crate) fn advance(
        &mut self,
        ctx: &mut byroredux_renderer::VulkanContext,
        camera_pose: Option<([f32; 3], [f32; 3])>,
    ) -> LinearCaptureStep {
        if self.finished {
            return LinearCaptureStep::Done;
        }
        if !self.at.is_empty() {
            // The sequence is driven per frame by `advance_sequence`; the
            // bench waits for its last capture, then exits.
            let ticks_left = *self.deadline.get_or_insert(DEADLINE_SLACK_FRAMES);
            if let (Some(captured), Some(outcome)) =
                (self.in_flight, ctx.take_linear_capture_outcome())
            {
                self.settle(outcome, Some(captured));
                self.in_flight = None;
            }
            if (self.next >= self.at.len() && self.in_flight.is_none()) || ticks_left == 0 {
                for frame in &self.at[self.next..] {
                    eprintln!(
                        "linear-capture: frame {frame} never reached (the bench ended first)"
                    );
                }
                self.finished = true;
                return LinearCaptureStep::Done;
            }
            self.deadline = Some(ticks_left - 1);
            return LinearCaptureStep::Pending;
        }
        let Some(ticks_left) = self.deadline else {
            self.request_capture(
                ctx,
                self.path.clone(),
                self.frames,
                self.exit_frame,
                camera_pose,
            );
            self.deadline = Some(self.frames + DEADLINE_SLACK_FRAMES);
            return LinearCaptureStep::Pending;
        };
        if let Some(outcome) = ctx.take_linear_capture_outcome() {
            self.settle(outcome, None);
            self.finished = true;
            return LinearCaptureStep::Done;
        }
        if ticks_left == 0 {
            eprintln!(
                "linear-capture: timed out waiting for {}",
                self.path.display()
            );
            self.finished = true;
            return LinearCaptureStep::Done;
        }
        self.deadline = Some(ticks_left - 1);
        LinearCaptureStep::Pending
    }

    fn request_capture(
        &self,
        ctx: &mut byroredux_renderer::VulkanContext,
        path: PathBuf,
        frames: u32,
        frame: u32,
        camera_pose: Option<([f32; 3], [f32; 3])>,
    ) {
        let mut metadata = self.metadata.clone();
        metadata.push(("frame_index".to_owned(), frame.to_string()));
        if let Some((position, forward)) = camera_pose {
            metadata.push((
                "camera_position".to_owned(),
                format!("{:.9},{:.9},{:.9}", position[0], position[1], position[2]),
            ));
            metadata.push((
                "camera_forward".to_owned(),
                format!("{:.9},{:.9},{:.9}", forward[0], forward[1], forward[2]),
            ));
        }
        if self.tap == byroredux_renderer::vulkan::context::LinearCaptureTap::Denoiser {
            let target = self.target.clone().expect("validated denoiser target");
            ctx.request_denoiser_capture_at(path, target, metadata);
        } else {
            ctx.request_linear_capture_at_with_metadata(path, frames, self.tap, metadata);
        }
    }
}

/// Mirror each EXR's header metadata to the renderer-evaluation sidecars.
/// Capture artifacts remain beside the user-selected EXR and this function
/// never chooses a workspace-relative output directory.
fn write_capture_manifest(
    report: &LinearCaptureReport,
    tap: byroredux_renderer::vulkan::context::LinearCaptureTap,
) -> Result<(), String> {
    use std::io::Write;

    let parent = report
        .path
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    std::fs::create_dir_all(parent)
        .map_err(|error| format!("create metadata directory {}: {error}", parent.display()))?;

    let metadata = |key: &str| {
        report
            .metadata
            .iter()
            .find(|(name, _)| name == key)
            .map(|(_, value)| value.as_str())
            .unwrap_or("")
    };
    let clean = |value: &str| value.replace(['\t', '\r', '\n'], " ");
    let manifest_path = parent.join("manifest.tsv");
    let header = "path\twidth\theight\tframes\tnonfinite_samples\ttap\tframe_index\tcommit\tbench_mode\tscene_identity\tcamera_path\tcamera_position\tcamera_forward\tsvgf_history_age_mean\tray_quality_tier\tupscaler\tjitter_setting\ttarget_tier\ttarget_frames\tseed_offset\n";
    if manifest_path.exists() {
        let existing_header = std::fs::read_to_string(&manifest_path)
            .map_err(|error| format!("read {}: {error}", manifest_path.display()))?
            .lines()
            .next()
            .unwrap_or_default()
            .to_owned();
        if existing_header != header.trim_end() {
            return Err(format!(
                "{} already has a different manifest schema",
                manifest_path.display()
            ));
        }
    }
    let mut manifest = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(&manifest_path)
        .map_err(|error| format!("open {}: {error}", manifest_path.display()))?;
    if manifest
        .metadata()
        .map_err(|error| format!("stat {}: {error}", manifest_path.display()))?
        .len()
        == 0
    {
        manifest
            .write_all(header.as_bytes())
            .map_err(|error| format!("write {}: {error}", manifest_path.display()))?;
    }
    let tap = match tap {
        byroredux_renderer::vulkan::context::LinearCaptureTap::PreBloom => "pre-bloom",
        byroredux_renderer::vulkan::context::LinearCaptureTap::PostTaa => "post-taa",
        byroredux_renderer::vulkan::context::LinearCaptureTap::Denoiser => "denoiser",
        byroredux_renderer::vulkan::context::LinearCaptureTap::R0Target => "r0-target",
    };
    let columns = [
        clean(&report.path.display().to_string()),
        report.width.to_string(),
        report.height.to_string(),
        report.frames.to_string(),
        report.nonfinite_samples.to_string(),
        tap.to_owned(),
        clean(metadata("frame_index")),
        clean(metadata("commit")),
        clean(metadata("bench_mode")),
        clean(metadata("scene_identity")),
        clean(metadata("camera_path")),
        clean(metadata("camera_position")),
        clean(metadata("camera_forward")),
        clean(metadata("svgf_history_age_mean")),
        clean(metadata("ray_quality_tier")),
        clean(metadata("upscaler")),
        clean(metadata("jitter_setting")),
        clean(metadata("target_tier")),
        clean(metadata("target_frames")),
        clean(metadata("seed_offset")),
    ];
    writeln!(manifest, "{}", columns.join("\t"))
        .map_err(|error| format!("append {}: {error}", manifest_path.display()))?;

    let run_metadata_path = parent.join("run-metadata.txt");
    let mut run_metadata = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(&run_metadata_path)
        .map_err(|error| format!("open {}: {error}", run_metadata_path.display()))?;
    writeln!(
        run_metadata,
        "[capture {}]",
        clean(&report.path.display().to_string())
    )
    .map_err(|error| format!("append {}: {error}", run_metadata_path.display()))?;
    for (key, value) in &report.metadata {
        writeln!(run_metadata, "{}={}", clean(key), clean(value))
            .map_err(|error| format!("append {}: {error}", run_metadata_path.display()))?;
    }
    Ok(())
}

fn parse_positive_count(value: Option<&str>, flag: &str) -> Result<u32, String> {
    value
        .and_then(|value| value.parse::<u32>().ok())
        .filter(|count| *count > 0)
        .ok_or_else(|| format!("{flag} requires a positive integer"))
}

fn load_r0_target(
    target_path: &str,
    target_mask_path: &str,
    target_tier: Option<String>,
    target_frames: Option<&str>,
) -> Result<LinearCaptureTarget, String> {
    if !Path::new(target_path)
        .extension()
        .is_some_and(|extension| extension.eq_ignore_ascii_case("exr"))
    {
        return Err(format!(
            "R0 target must be an OpenEXR file, got '{target_path}'"
        ));
    }
    let (width, height, layers, metadata) =
        byroredux_renderer::vulkan::context::read_linear_exr_layers(Path::new(target_path))?;
    let target = layers
        .iter()
        .find(|layer| layer.name == "target")
        .ok_or_else(|| format!("R0 EXR {target_path} has no 'target' layer"))?;
    let background = layers
        .iter()
        .find(|layer| layer.name == "r0_background")
        .ok_or_else(|| format!("R0 EXR {target_path} has no 'r0_background' layer"))?;
    let (mask_width, mask_height, mask_layers, mask_metadata) =
        byroredux_renderer::vulkan::context::read_linear_exr_layers(Path::new(target_mask_path))?;
    if mask_width != width || mask_height != height {
        return Err(format!(
            "R0 eligibility mask {}x{} does not match target {}x{}",
            mask_width, mask_height, width, height
        ));
    }
    validate_paired_capture_metadata(&metadata, &mask_metadata)?;
    let eligibility = mask_layers
        .iter()
        .find(|layer| layer.name == "color")
        .ok_or_else(|| format!("R0 eligibility EXR {target_mask_path} has no 'color' layer"))?;
    let r0_valid = compose_r0_valid(&background.rgb, &eligibility.rgb)?;
    let metadata_value = |key: &str| {
        metadata
            .iter()
            .find(|(name, _)| name == key)
            .map(|(_, value)| value.as_str())
    };
    let target_frames = match target_frames {
        Some(value) => parse_positive_count(Some(value), "--linear-capture-target-frames")?,
        None => parse_positive_count(metadata_value("target_frames"), "R0 EXR target_frames")?,
    };
    let target_tier = target_tier
        .or_else(|| metadata_value("target_tier").map(str::to_owned))
        .unwrap_or_else(|| "R0".to_owned());
    Ok(LinearCaptureTarget {
        width,
        height,
        target_tier,
        target_frames,
        rgb: target.rgb.clone(),
        r0_valid,
        metadata,
    })
}

fn compose_r0_valid(background: &[f32], eligibility: &[f32]) -> Result<Vec<u8>, String> {
    if background.len() != eligibility.len() || background.len() % 3 != 0 {
        return Err(format!(
            "R0 background and eligibility masks have different sample counts ({} vs {})",
            background.len(),
            eligibility.len()
        ));
    }
    Ok(background
        .chunks_exact(3)
        .zip(eligibility.chunks_exact(3))
        .map(|(background, eligibility)| {
            let is_background = background[0].is_finite() && background[0] >= 0.5;
            let is_eligible = eligibility[0].is_finite() && eligibility[0] >= 0.5;
            u8::from(is_background || is_eligible)
        })
        .collect())
}

fn validate_paired_capture_metadata(
    target: &[(String, String)],
    mask: &[(String, String)],
) -> Result<(), String> {
    for key in [
        "scene_identity",
        "camera_path",
        "camera_hold_at",
        "camera_position",
        "camera_forward",
        "frame_index",
        "forced_discontinuity_frame",
        "frames_after_discontinuity",
        "ray_quality_tier",
        "upscaler",
        "jitter_setting",
        "render_extent",
    ] {
        let target_value = target
            .iter()
            .find(|(name, _)| name == key)
            .map(|(_, value)| value);
        let mask_value = mask
            .iter()
            .find(|(name, _)| name == key)
            .map(|(_, value)| value);
        if target_value.is_none() || target_value != mask_value {
            return Err(format!(
                "R0 eligibility metadata mismatch for {key}: target={target_value:?}, mask={mask_value:?}"
            ));
        }
    }
    Ok(())
}

fn capture_metadata(args: &[String]) -> Vec<(String, String)> {
    let scene = if let Some(index) = args.iter().position(|arg| arg == "--cornell-reference") {
        let rung = args
            .get(index + 1)
            .map(String::as_str)
            .unwrap_or("unspecified");
        format!("cornell-reference:{rung}")
    } else if args.iter().any(|arg| arg == "--cornell") {
        "cornell".to_owned()
    } else if let Some(game) = parse_string_arg(args, "--game") {
        let cell = parse_string_arg(args, "--cell").unwrap_or_else(|| "unspecified".to_owned());
        format!("game:{game}/{cell}")
    } else if let Some(esm) = parse_string_arg(args, "--esm") {
        esm
    } else {
        "default-scene".to_owned()
    };
    let commit = std::process::Command::new("git")
        .arg("rev-parse")
        .arg("HEAD")
        .current_dir(env!("CARGO_MANIFEST_DIR"))
        .output()
        .ok()
        .filter(|output| output.status.success())
        .map(|output| String::from_utf8_lossy(&output.stdout).trim().to_owned())
        .unwrap_or_else(|| "unknown".to_owned());
    [
        ("commit", commit),
        (
            "bench_mode",
            parse_string_arg(args, "--bench-mode").unwrap_or_else(|| "unspecified".to_owned()),
        ),
        ("scene_identity", scene),
        (
            "camera_path",
            parse_string_arg(args, "--bench-camera").unwrap_or_else(|| "authored".to_owned()),
        ),
        (
            "camera_hold_at",
            parse_string_arg(args, "--bench-camera-hold-at")
                .or_else(|| parse_string_arg(args, "--bench-camera-freeze-at"))
                .unwrap_or_else(|| "none".to_owned()),
        ),
        (
            "forced_discontinuity_frame",
            parse_string_arg(args, "--linear-capture-discontinuity-at")
                .unwrap_or_else(|| "none".to_owned()),
        ),
        (
            "frames_after_discontinuity",
            parse_string_arg(args, "--linear-capture-after-discontinuity")
                .unwrap_or_else(|| "none".to_owned()),
        ),
        (
            "ray_quality_tier",
            parse_string_arg(args, "--rt-test-ray-quality-tier")
                .unwrap_or_else(|| "adaptive".to_owned()),
        ),
        (
            "upscaler",
            parse_string_arg(args, "--upscaler").unwrap_or_else(|| "configured".to_owned()),
        ),
        (
            "jitter_setting",
            if args.iter().any(|arg| arg == "--rt-test-no-jitter") {
                "zero".to_owned()
            } else {
                "configured".to_owned()
            },
        ),
        (
            "seed_offset",
            parse_string_arg(args, "--rt-test-seed-offset").unwrap_or_else(|| "0".to_owned()),
        ),
    ]
    .into_iter()
    .map(|(key, value)| (key.to_owned(), value))
    .collect()
}

fn ensure_local_capture_is_external(path: &Path) -> Result<(), String> {
    let repository = Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .expect("byroredux manifest is inside the workspace")
        .to_path_buf();
    let absolute = if path.is_absolute() {
        path.to_path_buf()
    } else {
        std::env::current_dir()
            .map_err(|error| format!("resolve capture output directory: {error}"))?
            .join(path)
    };
    let normalized = resolve_capture_path(&absolute)?;
    let repository = std::fs::canonicalize(&repository)
        .map_err(|error| format!("resolve repository root {}: {error}", repository.display()))?;
    if normalized.starts_with(&repository) {
        return Err(format!(
            "local-scene captures must be written outside the repository, got {}",
            path.display()
        ));
    }
    Ok(())
}

fn resolve_capture_path(path: &Path) -> Result<PathBuf, String> {
    let mut ancestor = path.to_path_buf();
    let mut suffix = Vec::new();
    while !ancestor.exists() {
        let name = ancestor.file_name().ok_or_else(|| {
            format!(
                "capture output path has no existing ancestor: {}",
                path.display()
            )
        })?;
        suffix.push(name.to_owned());
        if !ancestor.pop() {
            return Err(format!(
                "capture output path cannot be resolved: {}",
                path.display()
            ));
        }
    }
    let mut resolved = std::fs::canonicalize(&ancestor)
        .map_err(|error| format!("resolve capture output {}: {error}", ancestor.display()))?;
    for component in suffix.iter().rev() {
        resolved.push(component);
    }
    Ok(resolved)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(list: &[&str]) -> Vec<String> {
        list.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn parses_path_and_frame_count() {
        let parsed = LinearCaptureCli::from_args(
            &args(&[
                "--linear-capture",
                "out/a.exr",
                "--linear-capture-frames",
                "16",
            ]),
            Some(64),
        )
        .unwrap()
        .unwrap();
        assert_eq!(parsed.path, PathBuf::from("out/a.exr"));
        assert_eq!(parsed.frames, 16);
    }

    #[test]
    fn frame_count_defaults_to_one() {
        let parsed = LinearCaptureCli::from_args(&args(&["--linear-capture", "a.exr"]), Some(8))
            .unwrap()
            .unwrap();
        assert_eq!(parsed.frames, 1);
    }

    #[test]
    fn rejects_missing_bench_frames_zero_count_and_orphan_count() {
        assert!(LinearCaptureCli::from_args(&args(&["--linear-capture", "a.exr"]), None).is_err());
        assert!(
            LinearCaptureCli::from_args(
                &args(&["--linear-capture", "a.exr", "--linear-capture-frames", "0"]),
                Some(8)
            )
            .is_err()
        );
        assert!(
            LinearCaptureCli::from_args(&args(&["--linear-capture-frames", "4"]), Some(8)).is_err()
        );
        assert!(
            LinearCaptureCli::from_args(
                &args(&["--linear-capture-target-mask", "mask.exr"]),
                Some(8)
            )
            .is_err()
        );
        assert!(
            LinearCaptureCli::from_args(&args(&[]), Some(8))
                .unwrap()
                .is_none()
        );
    }

    #[test]
    fn capture_at_lists_sorted_frames_and_needs_a_frame_placeholder() {
        let parsed = LinearCaptureCli::from_args(
            &args(&[
                "--linear-capture",
                "out/f_{frame}.exr",
                "--linear-capture-at",
                "16, 4,1,4",
            ]),
            Some(64),
        )
        .unwrap()
        .unwrap();
        assert_eq!(parsed.at, vec![1, 4, 16]);
        assert_eq!(parsed.path_for(4), PathBuf::from("out/f_4.exr"));
        assert!(
            LinearCaptureCli::from_args(
                &args(&["--linear-capture", "out/f.exr", "--linear-capture-at", "4"]),
                Some(64)
            )
            .is_err()
        );
        assert!(
            LinearCaptureCli::from_args(
                &args(&[
                    "--linear-capture",
                    "f_{frame}.exr",
                    "--linear-capture-at",
                    "4,x"
                ]),
                Some(64)
            )
            .is_err()
        );
    }

    #[test]
    fn forced_discontinuity_schedules_capture_at_requested_frame() {
        let parsed = LinearCaptureCli::from_args(
            &args(&[
                "--linear-capture",
                "out/capture.exr",
                "--linear-capture-discontinuity-at",
                "8",
                "--linear-capture-after-discontinuity",
                "3",
            ]),
            Some(16),
        )
        .unwrap()
        .unwrap();
        assert_eq!(parsed.at, vec![11]);
        assert_eq!(parsed.forced_discontinuity_at, Some(8));
        assert!(
            LinearCaptureCli::from_args(
                &args(&[
                    "--linear-capture",
                    "out/capture.exr",
                    "--linear-capture-discontinuity-at",
                    "8",
                ]),
                Some(16),
            )
            .is_err()
        );
        assert!(
            LinearCaptureCli::from_args(
                &args(&[
                    "--linear-capture",
                    "out/capture.exr",
                    "--linear-capture-discontinuity-at",
                    "8",
                    "--linear-capture-after-discontinuity",
                    "3",
                ]),
                Some(10),
            )
            .is_err()
        );
    }

    #[test]
    fn scene_metadata_names_the_procedural_reference_rung() {
        let metadata = capture_metadata(&args(&[
            "--cornell-reference",
            "penumbra",
            "--bench-mode",
            "renderer-static",
        ]));
        assert!(metadata.iter().any(|(key, value)| {
            key == "scene_identity" && value == "cornell-reference:penumbra"
        }));
    }

    fn written(path: impl Into<PathBuf>) -> Result<LinearCaptureReport, String> {
        Ok(LinearCaptureReport {
            path: path.into(),
            width: 2,
            height: 2,
            frames: 1,
            nonfinite_samples: 0,
            metadata: vec![("commit".to_owned(), "test".to_owned())],
        })
    }

    #[test]
    fn a_single_capture_is_owed_until_it_is_written() {
        let directory =
            std::env::temp_dir().join(format!("byro-linear-owed-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&directory);
        std::fs::create_dir_all(&directory).unwrap();
        let path = directory.join("a.exr");
        let mut capture = LinearCaptureCli::from_args(
            &args(&["--linear-capture", path.to_str().unwrap()]),
            Some(8),
        )
        .unwrap()
        .unwrap();
        // Nothing has run: an engine that quits here must fail.
        assert!(capture.unwritten().unwrap().contains("a.exr"));
        capture.settle(Err("readback failed".to_owned()), None);
        assert!(
            capture.unwritten().is_some(),
            "a failed capture settles nothing"
        );
        capture.settle(written(path), None);
        assert_eq!(capture.unwritten(), None);
        let _ = std::fs::remove_dir_all(directory);
    }

    /// A skipped, unreached or timed-out frame never reaches `settle`.
    #[test]
    fn a_sequence_fails_while_any_listed_frame_is_missing() {
        let directory =
            std::env::temp_dir().join(format!("byro-linear-sequence-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&directory);
        std::fs::create_dir_all(&directory).unwrap();
        let template = directory.join("f_{frame}.exr");
        let mut capture = LinearCaptureCli::from_args(
            &args(&[
                "--linear-capture",
                template.to_str().unwrap(),
                "--linear-capture-at",
                "4,5,9",
            ]),
            Some(16),
        )
        .unwrap()
        .unwrap();
        let frame_4 = capture.path_for(4);
        let frame_9 = capture.path_for(9);
        capture.settle(written(frame_4), Some(4));
        capture.settle(written(frame_9), Some(9));
        let error = capture.unwritten().unwrap();
        assert!(error.contains("f_5.exr"), "{error}");
        assert!(
            !error.contains("f_4.exr") && !error.contains("f_9.exr"),
            "{error}"
        );
        let frame_5 = capture.path_for(5);
        capture.settle(written(frame_5), Some(5));
        assert_eq!(capture.unwritten(), None);
        let _ = std::fs::remove_dir_all(directory);
    }

    #[test]
    fn sidecars_record_capture_metadata_next_to_the_user_output() {
        let directory = std::env::temp_dir().join(format!(
            "byro-linear-capture-manifest-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&directory);
        std::fs::create_dir_all(&directory).unwrap();
        let report = LinearCaptureReport {
            path: directory.join("capture.exr"),
            width: 1280,
            height: 720,
            frames: 16,
            nonfinite_samples: 0,
            metadata: vec![
                ("commit".to_owned(), "abc123".to_owned()),
                ("bench_mode".to_owned(), "renderer-static".to_owned()),
                ("frame_index".to_owned(), "63".to_owned()),
                ("target_tier".to_owned(), "R0".to_owned()),
                ("target_frames".to_owned(), "16".to_owned()),
            ],
        };
        write_capture_manifest(
            &report,
            byroredux_renderer::vulkan::context::LinearCaptureTap::R0Target,
        )
        .unwrap();
        let manifest = std::fs::read_to_string(directory.join("manifest.tsv")).unwrap();
        assert!(manifest.contains("path\twidth\theight\tframes"));
        assert!(manifest.contains("capture.exr\t1280\t720\t16\t0\tr0-target\t63"));
        let run_metadata = std::fs::read_to_string(directory.join("run-metadata.txt")).unwrap();
        assert!(run_metadata.contains("commit=abc123"));
        assert!(run_metadata.contains("bench_mode=renderer-static"));
        let _ = std::fs::remove_dir_all(&directory);
    }

    #[test]
    fn tap_defaults_to_pre_bloom_and_rejects_unknown_names() {
        use byroredux_renderer::vulkan::context::LinearCaptureTap;
        let parsed = LinearCaptureCli::from_args(&args(&["--linear-capture", "a.exr"]), Some(8))
            .unwrap()
            .unwrap();
        assert_eq!(parsed.tap, LinearCaptureTap::PreBloom);
        let parsed = LinearCaptureCli::from_args(
            &args(&[
                "--linear-capture",
                "a.exr",
                "--linear-capture-tap",
                "post-taa",
            ]),
            Some(8),
        )
        .unwrap()
        .unwrap();
        assert_eq!(parsed.tap, LinearCaptureTap::PostTaa);
        assert!(
            LinearCaptureCli::from_args(
                &args(&["--linear-capture", "a.exr", "--linear-capture-tap", "after"]),
                Some(8)
            )
            .is_err()
        );
    }

    #[test]
    fn denoiser_capture_requires_an_explicit_gi_eligibility_mask() {
        let error = LinearCaptureCli::from_args(
            &args(&[
                "--linear-capture",
                "out.exr",
                "--linear-capture-tap",
                "denoiser",
                "--linear-capture-target",
                "r0.exr",
            ]),
            Some(8),
        )
        .unwrap_err();
        assert!(error.contains("--linear-capture-target-mask PATH from gi_eligible"));
    }

    #[test]
    fn r0_mask_includes_clear_background_and_only_shader_marked_surfaces() {
        let background = [1.0, 1.0, 1.0, 0.0, 0.0, 0.0, f32::NAN, 0.0, 0.0];
        let eligibility = [0.0, 0.0, 0.0, 1.0, 1.0, 1.0, f32::NAN, 1.0, 1.0];
        assert_eq!(
            compose_r0_valid(&background, &eligibility).unwrap(),
            [1, 1, 0]
        );
        assert!(compose_r0_valid(&background, &eligibility[..6]).is_err());
    }

    #[test]
    fn r0_target_loader_pairs_background_with_the_gi_eligibility_exr() {
        let directory =
            std::env::temp_dir().join(format!("byro-linear-target-mask-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&directory);
        std::fs::create_dir_all(&directory).unwrap();
        let target_path = directory.join("target.exr");
        let mask_path = directory.join("mask.exr");
        let mut target_metadata = vec![
            ("scene_identity".to_owned(), "cornell".to_owned()),
            ("camera_path".to_owned(), "pan".to_owned()),
            ("camera_hold_at".to_owned(), "30".to_owned()),
            ("camera_position".to_owned(), "0,0,0".to_owned()),
            ("camera_forward".to_owned(), "0,0,-1".to_owned()),
            ("frame_index".to_owned(), "259".to_owned()),
            ("forced_discontinuity_frame".to_owned(), "none".to_owned()),
            ("frames_after_discontinuity".to_owned(), "none".to_owned()),
            ("ray_quality_tier".to_owned(), "3".to_owned()),
            ("upscaler".to_owned(), "taa".to_owned()),
            ("jitter_setting".to_owned(), "zero".to_owned()),
            ("render_extent".to_owned(), "2x1".to_owned()),
        ];
        target_metadata.push(("target_tier".to_owned(), "R0".to_owned()));
        target_metadata.push(("target_frames".to_owned(), "4".to_owned()));
        byroredux_renderer::vulkan::context::write_linear_exr_layers(
            &target_path,
            2,
            1,
            &[
                byroredux_renderer::vulkan::context::LinearExrLayer::new("target", vec![2.0; 6]),
                byroredux_renderer::vulkan::context::LinearExrLayer::new(
                    "r0_background",
                    vec![1.0, 1.0, 1.0, 0.0, 0.0, 0.0],
                ),
            ],
            &target_metadata,
        )
        .unwrap();
        byroredux_renderer::vulkan::context::write_linear_exr_layers(
            &mask_path,
            2,
            1,
            &[byroredux_renderer::vulkan::context::LinearExrLayer::new(
                "color",
                vec![0.0, 0.0, 0.0, 1.0, 1.0, 1.0],
            )],
            &target_metadata[..12],
        )
        .unwrap();

        let target = load_r0_target(
            target_path.to_str().unwrap(),
            mask_path.to_str().unwrap(),
            None,
            None,
        )
        .unwrap();
        assert_eq!(target.rgb, [2.0; 6]);
        assert_eq!(target.r0_valid, [1, 1]);
        assert_eq!(target.target_frames, 4);
        let _ = std::fs::remove_dir_all(directory);
    }

    #[test]
    fn paired_capture_metadata_records_stop_and_discontinuity_defaults() {
        let metadata = capture_metadata(&args(&[
            "--bench-camera",
            "cut",
            "--bench-camera-freeze-at",
            "1024",
            "--bench-mode",
            "renderer-static",
        ]));
        let value = |name: &str| {
            metadata
                .iter()
                .find(|(key, _)| key == name)
                .map(|(_, value)| value.as_str())
        };
        assert_eq!(value("camera_hold_at"), Some("1024"));
        assert_eq!(value("forced_discontinuity_frame"), Some("none"));
        assert_eq!(value("frames_after_discontinuity"), Some("none"));
    }

    #[test]
    fn local_scene_capture_paths_must_resolve_outside_the_workspace() {
        let inside = Path::new(env!("CARGO_MANIFEST_DIR")).join("../target/local-capture.exr");
        assert!(ensure_local_capture_is_external(&inside).is_err());
        let outside = std::env::temp_dir().join("byro-local-capture.exr");
        assert!(ensure_local_capture_is_external(&outside).is_ok());
    }
}
