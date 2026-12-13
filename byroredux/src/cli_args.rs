//! Tiny argv parsers used by `App::new` and `main`. Free functions
//! split out of `main.rs` to stay below the 2000-LOC ceiling
//! (TD9-NEW-01 / #1267).

use std::sync::OnceLock;

use anyhow::{bail, Result};
use byroredux_core::settings::builtin::TEXTURE_ANISOTROPIC_LEVEL_SETTING_ID;
use byroredux_core::settings::{SettingValue, SettingsRegistry};
use byroredux_renderer::{FsrQuality, RendererConfig, TonemapOp, UpscalerMode, VolumetricsConfig};

/// Process-wide effective args list. Phase 20 / 20.1 — main()
/// computes the expanded args (after `--game <key>` expansion)
/// once at startup and seeds this slot via
/// [`set_effective_args`]. Every site that previously called
/// `std::env::args().collect()` now reads through
/// [`effective_args`] so the expansion is universal — without
/// this indirection, scene loading + asset providers re-read
/// the raw argv and lose the synthesized `--esm` / `--bsa` /
/// etc. flags. See the Phase-20.1 commit for the
/// debugging journey.
static EFFECTIVE_ARGS: OnceLock<Vec<String>> = OnceLock::new();

/// Every flag that names an archive for an asset provider: meshes, textures, compiled scripts, sounds, `.bgsm`
/// materials. Each takes one archive path and may repeat.
pub(crate) const ARCHIVE_FLAGS: [&str; 5] = ["--bsa", "--textures-bsa", "--scripts-bsa", "--sounds-bsa", "--materials-ba2"];

/// Store the post-expansion args list. Call exactly once at
/// program start, after `--game` expansion. Re-call panics —
/// the singleton is set-once for the lifetime of the process.
pub fn set_effective_args(args: Vec<String>) {
    EFFECTIVE_ARGS
        .set(args)
        .expect("set_effective_args called more than once");
}

/// Read the effective args list. Falls back to
/// `std::env::args()` when the singleton hasn't been seeded —
/// preserves behaviour for unit tests / dev paths that don't
/// run through `main`.
pub fn effective_args() -> Vec<String> {
    if let Some(args) = EFFECTIVE_ARGS.get() {
        return args.clone();
    }
    std::env::args().collect()
}

/// Read `--flag <value>`. **Only** the space-separated form is accepted; the
/// `--flag=value` spelling is not a synonym here and never has been.
///
/// It used to be *silently* not a synonym, which is the trap this warning
/// exists for: `--camera-pos=14976,-100,42000` matches no `a == flag`, so the
/// override was dropped and the caller fell back to its computed default with
/// no diagnostic anywhere. Two things it actually cost: the W1 water fixture's
/// first two derivation runs (the engine kept spawning at the grid's default
/// pose while the operator read coordinates off a pose that never applied),
/// and `p1-character-traversal.sh`, which used to pass
/// `--camera-pos="$P1_CAMERA_POS"` and exercised an unrelated default door
/// instead of its authored fixture pose. P1 now uses the supported spelling.
///
/// Accepting `=` would silently change the behaviour of every existing caller
/// that has been passing it (P1 included), so this reports instead of
/// guessing. The warning names the working form.
pub fn parse_string_arg(args: &[String], flag: &str) -> Option<String> {
    let matched = args
        .iter()
        .position(|a| a == flag)
        .and_then(|i| args.get(i + 1).cloned());
    if matched.is_none() {
        warn_on_equals_form(args, flag);
    }
    matched
}

/// Every `--flag <value>` occurrence, in argv order — the repeatable-flag
/// counterpart of [`parse_string_arg`] (`--master`, `--extension`, …). A value
/// that is itself a flag (`--master --esm x`) is skipped rather than consumed,
/// and the `--flag=value` trap warns exactly as the single-value reader does
/// when no space-separated occurrence exists. Lifted from
/// `extensions::install::flag_values` so the four hand-rolled `--master`
/// collectors share it (#5598).
pub fn parse_all_string_args(args: &[String], flag: &str) -> Vec<String> {
    let values: Vec<String> = args
        .iter()
        .enumerate()
        .filter(|(_, value)| *value == flag)
        .filter_map(|(index, _)| args.get(index + 1))
        .filter(|value| !value.starts_with("--"))
        .cloned()
        .collect();
    if values.is_empty() {
        warn_on_equals_form(args, flag);
    }
    values
}

/// The `--esm <path>` archive-discovery root every `--hud` probe starts from:
/// the plugin path and the directory that holds it (where the interface and
/// menu archives sit). The two HUD routes (`hud_archive_args`,
/// `hud_scaleform_args`) used to carry this prologue verbatim (#5598).
pub fn esm_discovery_root(args: &[String]) -> Result<(String, std::path::PathBuf), String> {
    let esm = parse_string_arg(args, "--esm")
        .filter(|value| !value.starts_with("--"))
        .ok_or_else(|| "--hud requires --esm <path> (archive discovery root)".to_string())?;
    let esm_dir = std::path::PathBuf::from(&esm)
        .parent()
        .map(|dir| dir.to_path_buf())
        .ok_or_else(|| "--hud: cannot resolve the --esm directory".to_string())?;
    Ok((esm, esm_dir))
}

/// Parse `--window-size <width>x<height>` for deterministic capture runs.
///
/// The window remains 1280×720 unless this explicit CLI override is present.
/// Keeping resolution in argv rather than compositor state makes visual
/// baselines reproducible on both Wayland and headless runners.
pub fn parse_window_size(args: &[String]) -> Result<Option<(u32, u32)>> {
    let Some(spec) = parse_string_arg(args, "--window-size") else {
        return Ok(None);
    };
    let Some((width, height)) = spec.split_once('x') else {
        bail!("--window-size must be WIDTHxHEIGHT, got '{spec}'");
    };
    let width = width.parse::<u32>().map_err(|_| {
        anyhow::anyhow!("--window-size width must be a positive integer, got '{width}'")
    })?;
    let height = height.parse::<u32>().map_err(|_| {
        anyhow::anyhow!("--window-size height must be a positive integer, got '{height}'")
    })?;
    if width == 0 || height == 0 {
        bail!("--window-size dimensions must be positive, got '{spec}'");
    }
    Ok(Some((width, height)))
}

/// Emit the one diagnostic that would have made the trap above self-evident.
/// Split out so it can be tested without a live arg vector, and kept pure:
/// it returns the message rather than deciding to log it.
pub(crate) fn equals_form_diagnostic(args: &[String], flag: &str) -> Option<String> {
    let prefix = format!("{flag}=");
    args.iter().find(|a| a.starts_with(&prefix)).map(|found| {
        let value = &found[prefix.len()..];
        format!(
            "`{found}` was ignored — this CLI takes `{flag} {value}` (space-separated); the `{flag}=value` form is not recognised"
        )
    })
}

fn warn_on_equals_form(args: &[String], flag: &str) {
    if let Some(message) = equals_form_diagnostic(args, flag) {
        log::warn!("{message}");
    }
}

/// Parse the renderer selection once at application startup. Renderer code
/// receives the typed result and never re-reads process arguments.
pub fn parse_renderer_config(args: &[String]) -> Result<RendererConfig> {
    let option = |flag: &str| -> Result<Option<&str>> {
        let Some(index) = args.iter().position(|arg| arg == flag) else {
            // #7185 — `--upscaler=taa` used to fall through to the default (FSR ran) with no
            // word; this reader is strict about a missing value, so it is strict about this too.
            if let Some(message) = equals_form_diagnostic(args, flag) {
                bail!("{message}");
            }
            return Ok(None);
        };
        let Some(value) = args.get(index + 1) else {
            bail!("{flag} requires a value");
        };
        Ok(Some(value.as_str()))
    };

    let quality = option("--fsr-quality")?
        .map(str::parse::<FsrQuality>)
        .transpose()?;
    // FSR 3.1 Quality is the default as of execution phase 7 of the FSR plan,
    // on the phase-7 benchmark: +40% to +68% net frame recovery across every
    // measured game scene, at SSIM 0.955 (Cornell) / 0.990 (FO4 Dugout)
    // against the native TAA render. `--upscaler taa` remains the supported
    // fallback and is still what runs on a device where FSR context creation
    // fails.
    let upscaler = match option("--upscaler")?.unwrap_or("fsr3") {
        "taa" => {
            if let Some(inactive) = quality {
                log::warn!(
                    "--fsr-quality {inactive} is inactive because --upscaler taa is selected"
                );
            }
            UpscalerMode::Taa
        }
        "fsr3" => UpscalerMode::Fsr3(quality.unwrap_or(FsrQuality::Quality)),
        value => bail!(
            "{}",
            byroredux_renderer::vulkan::upscaling::ParseRendererOptionError::Upscaler(
                value.to_owned()
            )
        ),
    };
    let parse_u32 = |flag: &str, default: u32| -> Result<u32> {
        let Some(value) = option(flag)? else {
            return Ok(default);
        };
        value
            .parse::<u32>()
            .map_err(|_| anyhow::anyhow!("{flag} requires an unsigned integer, got '{value}'"))
    };
    let defaults = VolumetricsConfig::default();
    let volumetrics = VolumetricsConfig {
        froxel_xy_divisor: parse_u32("--froxel-xy-divisor", defaults.froxel_xy_divisor)?,
        froxel_z_slices: parse_u32("--froxel-z-slices", defaults.froxel_z_slices)?,
        grid_far_meters: parse_u32("--fog-grid-far-m", defaults.grid_far_meters)?,
    }
    .validate()?;
    let rt_test_blas_budget_bytes = option("--rt-test-blas-budget-bytes")?
        .map(|value| {
            let bytes = value.parse::<u64>().map_err(|_| {
                anyhow::anyhow!(
                    "--rt-test-blas-budget-bytes requires a positive integer, got '{value}'"
                )
            })?;
            if bytes == 0 {
                bail!("--rt-test-blas-budget-bytes must be greater than zero");
            }
            Ok(bytes)
        })
        .transpose()?;
    let rt_test_lod_scale_bits = option("--rt-test-lod-scale")?
        .map(|value| {
            let scale = value.parse::<f32>().map_err(|_| {
                anyhow::anyhow!(
                    "--rt-test-lod-scale requires a finite number in 0.000001..=64, got '{value}'"
                )
            })?;
            if !scale.is_finite() || !(0.000_001..=64.0).contains(&scale) {
                bail!(
                    "--rt-test-lod-scale requires a finite number in 0.000001..=64, got '{value}'"
                );
            }
            Ok(scale.to_bits())
        })
        .transpose()?;
    let rt_test_lod_telemetry = args.iter().any(|arg| arg == "--rt-test-lod-telemetry");
    let rt_test_ray_quality_tier = option("--rt-test-ray-quality-tier")?
        .map(|value| {
            let tier = value.parse::<u32>().map_err(|_| {
                anyhow::anyhow!(
                    "--rt-test-ray-quality-tier requires an integer in 0..=3, got '{value}'"
                )
            })?;
            if tier > 3 {
                bail!("--rt-test-ray-quality-tier requires an integer in 0..=3, got '{value}'");
            }
            Ok(tier)
        })
        .transpose()?;
    // M-LIGHT RLT-REF-013 — shift every RT sampler's seed so two captures of
    // one binary differ only in sampling (noise-floor measurement).
    let rt_test_seed_offset = option("--rt-test-seed-offset")?
        .map(|value| {
            value.parse::<u32>().map_err(|_| {
                anyhow::anyhow!("--rt-test-seed-offset requires a non-negative integer, got '{value}'")
            })
        })
        .transpose()?
        .unwrap_or(0);
    // M-LIGHT RLT-REF-020 — no sub-pixel jitter on any view. Only the TAA
    // path honours it: FSR's reconstruction needs its jitter sequence.
    let rt_test_no_jitter = args.iter().any(|arg| arg == "--rt-test-no-jitter");
    if rt_test_no_jitter && upscaler != UpscalerMode::Taa {
        bail!("--rt-test-no-jitter requires --upscaler taa");
    }
    // M-LIGHT RLT-REF-009 — no renderer-side interior dust medium.
    let rt_test_no_dust_floor = args.iter().any(|arg| arg == "--rt-test-no-dust-floor");
    // M-LIGHT RLT-GI-006 — the bounded path's luminance clamp off.
    let rt_test_no_gi_clamp = args.iter().any(|arg| arg == "--rt-test-no-gi-clamp");
    // M-LIGHT RLT-SHD-005 — ReSTIR's reservoir weight cap off.
    let rt_test_no_reservoir_clamp = args.iter().any(|arg| arg == "--rt-test-no-reservoir-clamp");
    // M-LIGHT RLT-SHD-006 — TAA's variance-clip width.
    let rt_test_taa_gamma_bits = match option("--rt-test-taa-gamma")? {
        None => None,
        Some(text) => match text.parse::<f32>() {
            Ok(g) if g.is_finite() && g > 0.0 => Some(g.to_bits()),
            _ => bail!("--rt-test-taa-gamma requires a positive number, got '{text}'"),
        },
    };
    // Stage 1 (RENDERING-PLAN.md) — display transform + auto-exposure boot
    // state; both stay live-tunable via the `tonemap` / `exposure` console
    // commands afterwards.
    let tonemap = match option("--tonemap")?.unwrap_or("aces") {
        "aces" => TonemapOp::Aces,
        "agx" => TonemapOp::Agx,
        value => bail!("--tonemap requires 'aces' or 'agx', got '{value}'"),
    };
    // 2026-09-28 — auto metering is the DEFAULT operating point. The stage-1
    // increment shipped it opt-in behind `--auto-exposure`, and the default
    // path stayed at the historical fixed 0.85 × ACES; a live A/B at the
    // Bannered Mare threshold measured the default frame at median luminance
    // 21/255 against 87/255 metered (user report: "overdriving darkness").
    // `--no-auto-exposure` restores the fixed constant (the `exposure fixed`
    // console command remains the runtime switch either way).
    let auto_exposure = !args.iter().any(|arg| arg == "--no-auto-exposure");
    Ok(RendererConfig {
        upscaler,
        volumetrics,
        tonemap,
        auto_exposure,
        rt_test_blas_budget_bytes,
        rt_test_lod_scale_bits,
        rt_test_lod_telemetry,
        rt_test_ray_quality_tier,
        rt_test_seed_offset,
        rt_test_no_jitter,
        rt_test_no_dust_floor,
        rt_test_no_gi_clamp,
        rt_test_no_reservoir_clamp,
        rt_test_taa_gamma_bits,
        // Not a flag: `apply_anisotropy_setting` lays the stored setting over it.
        anisotropic_level: RendererConfig::default().anisotropic_level,
    })
}

/// Put the `render.anisotropic_level` setting into the config. The samplers are
/// built with the Vulkan context, so this has to run before it.
pub(crate) fn apply_anisotropy_setting(settings: &SettingsRegistry, config: &mut RendererConfig) {
    let Some(SettingValue::Choice(level)) = settings
        .get(TEXTURE_ANISOTROPIC_LEVEL_SETTING_ID)
        .map(|entry| &entry.value)
    else {
        return;
    };
    // The registry only holds the registered choices, which are all numbers.
    if let Ok(level) = level.parse() {
        config.anisotropic_level = level;
    }
}

/// Parse an upscaler spec — the same grammar the CLI accepts, minus the flag
/// names: `taa`, `fsr3`, or `fsr3 <quality>`.
///
/// Shared by `--upscaler`/`--fsr-quality` and by the runtime switch (the
/// `r.upscaler` console command and the settings panel), so there is exactly
/// one place that decides what a valid selection looks like.
///
/// `/` separates as well as whitespace, which makes `UpscalerMode`'s own
/// `Display` output (`fsr3/quality`) a valid input. The settings registry
/// stores that canonical spelling, so a mode round-trips through the panel
/// without a second name mapping to drift out of sync.
pub fn parse_upscaler_spec(spec: &str) -> Result<UpscalerMode> {
    let mut parts = spec
        .split(|c: char| c.is_whitespace() || c == '/')
        .filter(|part| !part.is_empty());
    let Some(name) = parts.next() else {
        bail!("expected an upscaler name: taa or fsr3");
    };
    let quality = parts.next().map(str::parse::<FsrQuality>).transpose()?;
    if parts.next().is_some() {
        bail!("expected at most 'fsr3/<quality>', got '{spec}'");
    }
    match name {
        "taa" => {
            if let Some(inactive) = quality {
                log::warn!("upscaler quality {inactive} is inactive because taa is selected");
            }
            Ok(UpscalerMode::Taa)
        }
        "fsr3" => Ok(UpscalerMode::Fsr3(quality.unwrap_or(FsrQuality::Quality))),
        value => bail!(
            "{}",
            byroredux_renderer::vulkan::upscaling::ParseRendererOptionError::Upscaler(
                value.to_owned()
            )
        ),
    }
}

/// Parse `x,y,z` into a `(f32, f32, f32)` tuple — stored as a plain
/// triple here to avoid leaking the renderer's `Vec3` into main.rs.
pub fn parse_vec3_arg(args: &[String], flag: &str) -> Option<(f32, f32, f32)> {
    let s = parse_string_arg(args, flag)?;
    let parts: Vec<f32> = s.split(',').filter_map(|p| p.trim().parse().ok()).collect();
    match parts.as_slice() {
        [x, y, z] => Some((*x, *y, *z)),
        _ => {
            log::warn!("`{flag} {s}` could not be parsed as x,y,z floats; ignoring");
            None
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(values: &[&str]) -> Vec<String> {
        values.iter().map(|value| (*value).to_owned()).collect()
    }

    /// #7185 — a renderer option spelled `--flag=value` is refused naming the space-separated form,
    /// as a missing value is, instead of silently running the default.
    #[test]
    fn a_renderer_option_in_the_equals_form_is_refused() {
        let args = |list: &[&str]| list.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        let err = parse_renderer_config(&args(&["byroredux", "--upscaler=taa"])).expect_err("the equals form");
        assert!(err.to_string().contains("`--upscaler taa`"), "{err}");
        let err = parse_renderer_config(&args(&["byroredux", "--fsr-quality=balanced"])).expect_err("the equals form");
        assert!(err.to_string().contains("space-separated"), "{err}");
        assert!(parse_renderer_config(&args(&["byroredux", "--upscaler", "taa"])).is_ok());
    }

    /// The `--flag=value` form is not accepted, and must not be dropped in
    /// silence: that silence is what let `p1-character-traversal.sh` pass an
    /// inert `--camera-pos=` for months and cost the W1 fixture two
    /// derivation runs against a pose the engine never applied.
    #[test]
    fn the_equals_form_is_reported_rather_than_silently_dropped() {
        let argv = args(&["byroredux", "--camera-pos=14976,-100,42000", "--player"]);
        assert_eq!(
            parse_string_arg(&argv, "--camera-pos"),
            None,
            "the equals form is still not a synonym — accepting it would \
             silently change every caller that passes it"
        );
        let message = equals_form_diagnostic(&argv, "--camera-pos")
            .expect("the ignored equals form must produce a diagnostic");
        assert!(
            message.contains("--camera-pos 14976,-100,42000"),
            "the diagnostic must name the working form: {message}"
        );

        // The working form stays silent and keeps working.
        let argv = args(&["byroredux", "--camera-pos", "1,2,3"]);
        assert_eq!(
            parse_string_arg(&argv, "--camera-pos"),
            Some("1,2,3".to_owned())
        );
        assert_eq!(equals_form_diagnostic(&argv, "--camera-pos"), None);

        // A flag that simply is not present must not invent a diagnostic.
        assert_eq!(equals_form_diagnostic(&argv, "--grid"), None);
    }

    /// #7752 — the warnings above are `log::warn!`, and a record raised before a logger is installed is
    /// discarded, so the logger has to be up before the first argv reader runs. The test above checks the
    /// message; this one checks that anything is listening. Source-shaped, because `run` needs a window.
    #[test]
    fn the_logger_is_installed_before_the_first_argument_is_read() {
        let run = include_str!("boot/mod.rs");
        let body = &run[run.find("pub(crate) fn run()").expect("run")..];
        let logger = body.find("init_logging(std::env::args()").expect("run installs the logger");
        for first_reader in [
            "expand_boot_request(",
            "expand_game_profile_args(",
            "activate_plugin_args(",
            "parse_string_arg(&args,",
            "parse_vec3_arg(&args,",
        ] {
            let at = body.find(first_reader).unwrap_or_else(|| panic!("run no longer calls {first_reader}"));
            assert!(logger < at, "`{first_reader}` runs before the logger exists, so its warnings are dropped");
        }
    }

    /// #5598 — the repeatable reader keeps every occurrence in argv order,
    /// skips a value that is itself a flag, and reports the `=` spelling.
    #[test]
    fn parse_all_string_args_collects_repeats_and_skips_flag_values() {
        let argv = args(&[
            "byroredux", "--master", "Skyrim.esm", "--master", "--esm", "x.esm", "--master",
            "Update.esm",
        ]);
        assert_eq!(
            parse_all_string_args(&argv, "--master"),
            vec!["Skyrim.esm".to_owned(), "Update.esm".to_owned()]
        );
        assert!(parse_all_string_args(&argv, "--extension").is_empty());
        // The equals form is not a synonym here either, and is diagnosable.
        let argv = args(&["byroredux", "--master=Skyrim.esm"]);
        assert!(parse_all_string_args(&argv, "--master").is_empty());
        assert!(equals_form_diagnostic(&argv, "--master").is_some());
    }

    #[test]
    fn esm_discovery_root_returns_the_plugin_and_its_directory() {
        let argv = args(&["byroredux", "--hud", "--esm", "/games/fnv/Data/FalloutNV.esm"]);
        let (esm, dir) = esm_discovery_root(&argv).unwrap();
        assert_eq!(esm, "/games/fnv/Data/FalloutNV.esm");
        assert_eq!(dir, std::path::PathBuf::from("/games/fnv/Data"));
        // Absent, valueless, or value-is-a-flag all report the same error.
        for bad in [
            args(&["byroredux", "--hud"]),
            args(&["byroredux", "--hud", "--esm"]),
            args(&["byroredux", "--hud", "--esm", "--cell"]),
        ] {
            assert!(esm_discovery_root(&bad).unwrap_err().contains("--esm"));
        }
    }

    #[test]
    fn window_size_is_explicit_and_validated() {
        assert_eq!(
            parse_window_size(&args(&["byroredux", "--window-size", "3840x2160"])).unwrap(),
            Some((3840, 2160))
        );
        assert_eq!(parse_window_size(&args(&["byroredux"])).unwrap(), None);
        for invalid in ["3840", "3840X2160", "0x720", "1280x0", "wide x720"] {
            assert!(parse_window_size(&args(&["byroredux", "--window-size", invalid])).is_err());
        }
    }

    /// Every mode must survive `Display` -> `parse_upscaler_spec`. The
    /// settings registry stores the `Display` spelling and the main loop
    /// parses it back, so a divergence would silently reject the panel's own
    /// values — and the seed at startup would log a warning on every boot.
    #[test]
    fn every_upscaler_mode_round_trips_through_its_display_form() {
        let modes = [
            UpscalerMode::Taa,
            UpscalerMode::Fsr3(FsrQuality::NativeAa),
            UpscalerMode::Fsr3(FsrQuality::Quality),
            UpscalerMode::Fsr3(FsrQuality::Balanced),
            UpscalerMode::Fsr3(FsrQuality::Performance),
        ];
        for mode in modes {
            let spec = mode.to_string();
            assert_eq!(
                parse_upscaler_spec(&spec).unwrap(),
                mode,
                "'{spec}' did not parse back to {mode}"
            );
        }
    }

    /// The console command accepts the space-separated form operators are
    /// likely to type; bare `fsr3` keeps the CLI's Quality default.
    #[test]
    fn upscaler_spec_accepts_space_separated_and_bare_forms() {
        assert_eq!(
            parse_upscaler_spec("fsr3 balanced").unwrap(),
            UpscalerMode::Fsr3(FsrQuality::Balanced)
        );
        assert_eq!(
            parse_upscaler_spec("fsr3").unwrap(),
            UpscalerMode::Fsr3(FsrQuality::Quality)
        );
        assert_eq!(parse_upscaler_spec("taa").unwrap(), UpscalerMode::Taa);
        assert!(parse_upscaler_spec("dlss").is_err());
        assert!(parse_upscaler_spec("fsr3/ultra").is_err());
        assert!(parse_upscaler_spec("").is_err());
        assert!(parse_upscaler_spec("fsr3 quality extra").is_err());
    }

    /// No `--upscaler` means FSR 3.1 Quality (phase 7). Pinned against the
    /// literal rather than `RendererConfig::default()` alone, so that a change
    /// to the type default cannot silently move the CLI default with it —
    /// the two agreeing is asserted separately in `upscaling.rs`.
    #[test]
    fn renderer_config_defaults_to_fsr_quality() {
        let parsed = parse_renderer_config(&args(&["byroredux"])).unwrap();
        assert_eq!(parsed.upscaler, UpscalerMode::Fsr3(FsrQuality::Quality));
        assert_eq!(parsed, RendererConfig::default());
    }

    /// The `render.anisotropic_level` setting was registered and persisted but
    /// read by nothing, so choosing a level changed no sampler.
    #[test]
    fn stored_anisotropy_level_reaches_the_renderer_config() {
        let mut registry = SettingsRegistry::default();
        byroredux_core::settings::builtin::register_builtin_settings(&mut registry).unwrap();
        let mut config = RendererConfig::default();
        apply_anisotropy_setting(&registry, &mut config);
        assert_eq!(config, RendererConfig::default());

        registry
            .set(TEXTURE_ANISOTROPIC_LEVEL_SETTING_ID, SettingValue::Choice("4".into()))
            .unwrap();
        apply_anisotropy_setting(&registry, &mut config);
        assert_eq!(config.anisotropic_level, 4);
    }

    /// #7029 — on every launch without `--upscaler`, `install_universal_settings`
    /// takes the settings registry's value over `RendererConfig::default()`.
    /// `core` cannot depend on `renderer`, so the registry's default is a
    /// hand-copied literal; nothing else ties it to `UpscalerMode::default()`
    /// (`renderer_config_defaults_to_fsr_quality` covers only the bare CLI
    /// path). Three-way agreement: registry default, type default, CLI default.
    #[test]
    fn settings_registry_upscaler_default_matches_the_engine_default() {
        let mut registry = byroredux_core::settings::SettingsRegistry::default();
        byroredux_debug_ui::register_builtin_settings(&mut registry)
            .expect("built-in settings must register");
        let entry = registry
            .get(byroredux_debug_ui::UPSCALER_SETTING_ID)
            .expect("the upscaler setting is registered");
        let byroredux_core::settings::SettingValue::Choice(spec) = &entry.default else {
            panic!("the upscaler setting default must be a choice, got {:?}", entry.default);
        };
        let from_registry = parse_upscaler_spec(spec).expect("the registry default must parse");
        assert_eq!(from_registry, UpscalerMode::default(), "registry default `{spec}` drifted");
        assert_eq!(
            from_registry,
            parse_renderer_config(&args(&["byroredux"])).unwrap().upscaler,
            "registry default `{spec}` disagrees with the no-flag CLI default"
        );
    }

    /// `--fsr-quality` composes with the implicit default, so selecting a
    /// preset does not also require spelling out `--upscaler fsr3`.
    #[test]
    fn fsr_quality_alone_selects_that_preset() {
        assert_eq!(
            parse_renderer_config(&args(&["byroredux", "--fsr-quality", "performance"]))
                .unwrap()
                .upscaler,
            UpscalerMode::Fsr3(FsrQuality::Performance)
        );
    }

    #[test]
    fn renderer_config_parses_every_fsr_preset() {
        for (name, quality) in [
            ("native-aa", FsrQuality::NativeAa),
            ("quality", FsrQuality::Quality),
            ("balanced", FsrQuality::Balanced),
            ("performance", FsrQuality::Performance),
        ] {
            let parsed = parse_renderer_config(&args(&[
                "byroredux",
                "--upscaler",
                "fsr3",
                "--fsr-quality",
                name,
            ]))
            .unwrap();
            assert_eq!(parsed.upscaler, UpscalerMode::Fsr3(quality));
        }
    }

    #[test]
    fn renderer_config_exposes_validated_froxel_knobs() {
        let parsed = parse_renderer_config(&args(&[
            "byroredux",
            "--froxel-xy-divisor",
            "16",
            "--froxel-z-slices",
            "128",
            "--fog-grid-far-m",
            "96",
        ]))
        .unwrap();
        assert_eq!(parsed.volumetrics.froxel_xy_divisor, 16);
        assert_eq!(parsed.volumetrics.froxel_z_slices, 128);
        assert_eq!(parsed.volumetrics.grid_far_meters, 96);

        assert!(parse_renderer_config(&args(&["byroredux", "--froxel-z-slices", "8"])).is_err());
        assert!(
            parse_renderer_config(&args(&["byroredux", "--fog-grid-far-m", "not-a-number"]))
                .is_err()
        );
    }

    #[test]
    fn renderer_config_parses_explicit_rt_test_blas_budget() {
        let parsed = parse_renderer_config(&args(&[
            "byroredux",
            "--rt-test-blas-budget-bytes",
            "1048576",
        ]))
        .unwrap();
        assert_eq!(parsed.rt_test_blas_budget_bytes, Some(1_048_576));

        assert!(
            parse_renderer_config(&args(&["byroredux", "--rt-test-blas-budget-bytes", "0",]))
                .is_err()
        );
        assert!(parse_renderer_config(&args(&[
            "byroredux",
            "--rt-test-blas-budget-bytes",
            "tiny",
        ]))
        .is_err());
        assert!(
            parse_renderer_config(&args(&["byroredux", "--rt-test-blas-budget-bytes",])).is_err()
        );
    }

    #[test]
    fn renderer_config_parses_bounded_rt_lod_diagnostics_independently() {
        let parsed = parse_renderer_config(&args(&[
            "byroredux",
            "--rt-test-lod-scale",
            "8.5",
            "--rt-test-lod-telemetry",
            "--rt-test-ray-quality-tier",
            "3",
        ]))
        .unwrap();
        assert_eq!(parsed.rt_test_lod_scale_bits.map(f32::from_bits), Some(8.5));
        assert!(parsed.rt_test_lod_telemetry);
        assert_eq!(parsed.rt_test_ray_quality_tier, Some(3));

        let timing_only =
            parse_renderer_config(&args(&["byroredux", "--rt-test-lod-scale", "4"])).unwrap();
        assert!(!timing_only.rt_test_lod_telemetry);
        for invalid in ["0", "-1", "65", "NaN", "infinite"] {
            assert!(
                parse_renderer_config(&args(&["byroredux", "--rt-test-lod-scale", invalid,]))
                    .is_err()
            );
        }
        assert!(parse_renderer_config(&args(&["byroredux", "--rt-test-lod-scale"])).is_err());
        for invalid in ["4", "-1", "high"] {
            assert!(parse_renderer_config(&args(&[
                "byroredux",
                "--rt-test-ray-quality-tier",
                invalid,
            ]))
            .is_err());
        }
    }

    #[test]
    fn renderer_config_rejects_unknown_or_missing_values() {
        assert!(parse_renderer_config(&args(&["byroredux", "--upscaler", "dlss"])).is_err());
        assert!(parse_renderer_config(&args(&["byroredux", "--upscaler"])).is_err());
        assert!(parse_renderer_config(&args(&[
            "byroredux",
            "--upscaler",
            "fsr3",
            "--fsr-quality",
            "ultra"
        ]))
        .is_err());
    }

    /// 2026-09-28 — auto metering is the default operating point (see the
    /// comment at the parse site for the measurement behind the flip).
    /// `--auto-exposure` stays accepted as the explicit opt-in it was before;
    /// `--no-auto-exposure` restores the fixed constant.
    #[test]
    fn auto_exposure_is_the_default_and_no_auto_exposure_opts_out() {
        assert!(
            parse_renderer_config(&args(&["byroredux"]))
                .unwrap()
                .auto_exposure
        );
        assert!(parse_renderer_config(&args(&["byroredux", "--auto-exposure"]))
            .unwrap()
            .auto_exposure);
        assert!(!parse_renderer_config(&args(&[
            "byroredux",
            "--no-auto-exposure"
        ]))
        .unwrap()
        .auto_exposure);
    }
}
