//! Scene-linear and presented-frame quality baseline for the SVGF spatial
//! stage. The ignored test runs the engine on the four shared camera paths,
//! pairs each one-frame denoiser capture with an R0 average, and prints the
//! measured run-to-run spread beside each score.
//!
//! Run on a Vulkan device with
//! `cargo test --release -p byroredux --test denoiser_quality -- --ignored --nocapture`.

mod image_metrics;

use byroredux_renderer::vulkan::context::read_linear_exr_layers;
use image_metrics::{compare_linear, relative_mse_f32};
use std::path::{Path, PathBuf};
use std::process::Command;

const PATHS: [&str; 4] = ["pan", "orbit", "dolly", "cut"];
const UPSCALERS: [(&str, Option<&str>); 2] = [("taa", None), ("fsr3", Some("quality"))];
const FRAMES: u32 = 260;
const HOLD_AT: u32 = 30;
// `BenchCameraPath::Cut` jumps at ceil(0.8 * (frames - 1)). Freeze at that
// frame so the camera performs the cut, then allow 255 frames to rebuild the
// history for NDN-MEAS-009's presented target.
const CUT_FRAMES: u32 = 1280;
const CUT_FREEZE_AT: u32 = 1024;
const R0_FRAMES: u32 = 16;
const RELMSE_EPSILON: f64 = 1.0e-4;

#[derive(Debug)]
struct FloatCapture {
    output: Vec<f32>,
    target: Vec<f32>,
    valid: Vec<bool>,
}

#[test]
fn cut_path_capture_freezes_after_the_cut_with_a_255_frame_tail() {
    let args = base_args("cut", 0, None);
    let value = |flag: &str| {
        let index = args
            .iter()
            .position(|arg| arg == flag)
            .unwrap_or_else(|| panic!("missing {flag}"));
        args[index + 1].as_str()
    };
    let frames = value("--bench-frames").parse::<u32>().unwrap();
    let freeze_at = value("--bench-camera-freeze-at").parse::<u32>().unwrap();
    let cut_frame = (0.8 * (frames - 1) as f32).ceil() as u32;
    assert_eq!(freeze_at, cut_frame);
    assert_eq!(frames - 1 - freeze_at, 255);
    assert!(!args.iter().any(|arg| arg == "--bench-camera-hold-at"));
}

#[test]
#[ignore = "requires a Vulkan device and a release build; opt-in via --ignored"]
fn denoiser_quality() {
    let workdir = std::env::var_os("BYROREDUX_DENOISER_QUALITY_OUT")
        .map(PathBuf::from)
        .unwrap_or_else(|| std::env::temp_dir().join("byroredux_denoiser_quality"));
    std::fs::create_dir_all(&workdir).expect("create capture directory");

    println!(
        "\nDenoiser quality baseline — R0 average={R0_FRAMES} frames, held pose={HOLD_AT}, \
         cut freeze={CUT_FREEZE_AT}/{CUT_FRAMES}, history age target=255, \
         relMSE epsilon={RELMSE_EPSILON}"
    );
    println!("scene-linear table (the neural stage is not available in this build)");
    println!(
        "{:<8} {:<8} {:>12} {:>16} {:>12}",
        "path", "stage", "relMSE vs R0", "seed spread", "final-image vs svgoff"
    );

    for path in PATHS {
        let target_path = workdir.join(format!("{path}_r0.exr"));
        let mask_path = workdir.join(format!("{path}_gi_eligible.exr"));
        capture_r0(&target_path, path, 0, &workdir);
        capture_gi_eligible(&mask_path, path, 0, &workdir);
        let mut captures = Vec::new();
        for seed in [0, 1] {
            let output_path = workdir.join(format!("{path}_atrous_seed{seed}.exr"));
            capture_denoiser(&output_path, &target_path, &mask_path, path, seed, &workdir);
            captures.push(read_float_capture(&output_path));
        }
        let first = &captures[0];
        let second = &captures[1];
        let target_score = relative_mse_f32(
            &first.target,
            &first.output,
            Some(&first.valid),
            RELMSE_EPSILON,
        )
        .unwrap_or_else(|error| panic!("{path}/atrous score: {error}"));

        // NDN-MEAS-013: scene-linear final-image relMSE against the float
        // average taken with DBG_DISABLE_SVGF (the target never touches the
        // SVGF history). Both captures are held static at the same pose.
        let svgoff_path = workdir.join(format!("{path}_prebloom_svgoff.exr"));
        let denoised_final_path = workdir.join(format!("{path}_prebloom_denoised.exr"));
        capture_prebloom_svgoff(&svgoff_path, path, 0, &workdir);
        capture_prebloom_denoised(&denoised_final_path, path, 0, &workdir);
        let svgoff_target = read_color_capture(&svgoff_path);
        let denoised_final = read_color_capture(&denoised_final_path);
        let final_score = relative_mse_f32(
            &svgoff_target.color,
            &denoised_final.color,
            Some(&first.valid),
            RELMSE_EPSILON,
        )
        .unwrap_or_else(|error| panic!("{path}/scene-linear final score: {error}"));

        let repeat_spread = relative_mse_f32(
            &first.output,
            &second.output,
            Some(&first.valid),
            RELMSE_EPSILON,
        )
        .unwrap_or_else(|error| panic!("{path}/atrous repeat spread: {error}"));
        println!(
            "{path:<8} {:<8} {target_score:>12.6} {repeat_spread:>16.6} {final_score:>12.6}",
            "atrous"
        );

        let exact_repeat = workdir.join(format!("{path}_atrous_seed0_repeat.exr"));
        capture_denoiser(&exact_repeat, &target_path, &mask_path, path, 0, &workdir);
        let exact_repeat_capture = read_float_capture(&exact_repeat);
        let repeat_tolerance = relative_mse_f32(
            &first.output,
            &exact_repeat_capture.output,
            Some(&first.valid),
            RELMSE_EPSILON,
        )
        .unwrap_or_else(|error| panic!("{path}/atrous same-seed repeat: {error}"));
        println!(
            "{path:<8} {:<8} {:>12} same-seed spread={repeat_tolerance:.6}",
            "atrous", "repeat"
        );
    }

    println!("\npresented-frame table — spatial stage off is the held target");
    println!(
        "{:<8} {:<8} {:<24} {:>16}",
        "path", "upscaler", "compare_linear", "seed tolerance"
    );
    for path in PATHS {
        for (upscaler, quality) in UPSCALERS {
            let target = workdir.join(format!("{path}_{upscaler}_spatial_off.png"));
            let candidate = workdir.join(format!("{path}_{upscaler}_atrous.png"));
            let repeat = workdir.join(format!("{path}_{upscaler}_atrous_seed1.png"));
            capture_presented(&target, path, upscaler, quality, 0, true, &workdir);
            capture_presented(&candidate, path, upscaler, quality, 0, false, &workdir);
            capture_presented(&repeat, path, upscaler, quality, 1, false, &workdir);
            let reference = load_png(&target);
            let rendered = load_png(&candidate);
            let other_seed = load_png(&repeat);
            let score = compare_linear(&reference, &rendered, 0.05)
                .unwrap_or_else(|error| panic!("{path}/{upscaler} presented score: {error}"));
            let seed_tolerance = compare_linear(&rendered, &other_seed, 0.05)
                .unwrap_or_else(|error| panic!("{path}/{upscaler} presented spread: {error}"));
            println!("{path:<8} {upscaler:<8} {score:<24} {seed_tolerance}");
        }
    }
    println!("captures retained in {}", workdir.display());
}

fn capture_r0(path: &Path, camera: &str, seed: u32, workdir: &Path) {
    let frames = R0_FRAMES.to_string();
    let path = path.to_str().expect("capture path is UTF-8");
    let mut args = base_args(camera, seed, None);
    args.extend([
        "--linear-capture".to_owned(),
        path.to_owned(),
        "--linear-capture-tap".to_owned(),
        "r0-target".to_owned(),
        "--linear-capture-frames".to_owned(),
        frames,
    ]);
    run_engine(&args, workdir, None);
}

fn capture_gi_eligible(path: &Path, camera: &str, seed: u32, workdir: &Path) {
    let path = path.to_str().expect("capture path is UTF-8");
    let mut args = base_args(camera, seed, None);
    args.extend([
        "--render-debug-mode".to_owned(),
        "gi_eligible".to_owned(),
        "--linear-capture".to_owned(),
        path.to_owned(),
        "--linear-capture-tap".to_owned(),
        "pre-bloom".to_owned(),
    ]);
    run_engine(&args, workdir, None);
}

fn capture_denoiser(
    path: &Path,
    target: &Path,
    target_mask: &Path,
    camera: &str,
    seed: u32,
    workdir: &Path,
) {
    let path = path.to_str().expect("capture path is UTF-8");
    let target = target.to_str().expect("target path is UTF-8");
    let target_mask = target_mask.to_str().expect("target mask path is UTF-8");
    let mut args = base_args(camera, seed, None);
    args.extend([
        "--linear-capture".to_owned(),
        path.to_owned(),
        "--linear-capture-tap".to_owned(),
        "denoiser".to_owned(),
        "--linear-capture-target".to_owned(),
        target.to_owned(),
        "--linear-capture-target-mask".to_owned(),
        target_mask.to_owned(),
    ]);
    run_engine(&args, workdir, None);
}

/// NDN-MEAS-013 target: the pre-bloom scene-linear final image averaged over
/// N frames with `DBG_DISABLE_SVGF` set, so SVGF temporal and the spatial
/// stage are both bypassed and the average never touches the SVGF history.
/// Held static at the candidate's pose so it is a clean scene-linear reference.
fn capture_prebloom_svgoff(path: &Path, camera: &str, seed: u32, workdir: &Path) {
    let path = path.to_str().expect("capture path is UTF-8");
    let frames = R0_FRAMES.to_string();
    let mut args = base_args(camera, seed, None);
    args.extend([
        "--linear-capture".to_owned(),
        path.to_owned(),
        "--linear-capture-tap".to_owned(),
        "pre-bloom".to_owned(),
        "--linear-capture-frames".to_owned(),
        frames,
    ]);
    run_engine(&args, workdir, Some("0x20"));
}

/// NDN-MEAS-013 candidate: the pre-bloom scene-linear final image with the
/// spatial (à-trous) stage enabled, a single frame held at the same pose.
fn capture_prebloom_denoised(path: &Path, camera: &str, seed: u32, workdir: &Path) {
    let path = path.to_str().expect("capture path is UTF-8");
    let mut args = base_args(camera, seed, None);
    args.extend([
        "--linear-capture".to_owned(),
        path.to_owned(),
        "--linear-capture-tap".to_owned(),
        "pre-bloom".to_owned(),
    ]);
    run_engine(&args, workdir, None);
}

fn capture_presented(
    path: &Path,
    camera: &str,
    upscaler: &str,
    quality: Option<&str>,
    seed: u32,
    disable_spatial: bool,
    workdir: &Path,
) {
    let path = path.to_str().expect("screenshot path is UTF-8");
    let mut args = base_args(camera, seed, None);
    // Pin jitter off (`--rt-test-no-jitter` survives from `base_args`) so the
    // presented target and candidate use identical, deterministic sampling;
    // only the upscaler/preset is swapped between them. The engine only allows
    // `--rt-test-no-jitter` with TAA, so drop it for FSR runs.
    args.retain(|arg| arg != "--upscaler" && arg != "taa");
    if upscaler != "taa" {
        args.retain(|arg| arg != "--rt-test-no-jitter");
    }
    args.extend([
        "--upscaler".to_owned(),
        upscaler.to_owned(),
        "--screenshot".to_owned(),
        path.to_owned(),
    ]);
    if let Some(quality) = quality {
        args.extend(["--fsr-quality".to_owned(), quality.to_owned()]);
    }
    run_engine(&args, workdir, disable_spatial.then_some("0x4000"));
}

fn base_args(camera: &str, seed: u32, denoiser_scene: Option<u32>) -> Vec<String> {
    let (frames, camera_stop_flag, camera_stop_frame) = if camera == "cut" {
        (CUT_FRAMES, "--bench-camera-freeze-at", CUT_FREEZE_AT)
    } else {
        (FRAMES, "--bench-camera-hold-at", HOLD_AT)
    };
    let mut args = vec![
        "run".to_owned(),
        "--release".to_owned(),
        "-p".to_owned(),
        "byroredux".to_owned(),
        "--bin".to_owned(),
        "byroredux".to_owned(),
        "--".to_owned(),
    ];
    if let Some(scene_seed) = denoiser_scene {
        args.extend(["--denoiser-scene".to_owned(), scene_seed.to_string()]);
    } else {
        args.push("--cornell".to_owned());
    }
    args.extend([
        "--bench-frames".to_owned(),
        frames.to_string(),
        "--bench-mode".to_owned(),
        "renderer-stepped".to_owned(),
        "--bench-camera".to_owned(),
        camera.to_owned(),
        camera_stop_flag.to_owned(),
        camera_stop_frame.to_string(),
        "--rt-test-ray-quality-tier".to_owned(),
        "3".to_owned(),
        "--rt-test-seed-offset".to_owned(),
        seed.to_string(),
        "--upscaler".to_owned(),
        "taa".to_owned(),
        "--rt-test-no-jitter".to_owned(),
    ]);
    args
}

fn run_engine(args: &[String], workdir: &Path, render_debug: Option<&str>) {
    let mut command = Command::new(env!("CARGO"));
    command
        .env("RUST_LOG", "warn")
        .env("BYROREDUX_SETTINGS_PATH", workdir.join("settings.json"))
        .env_remove("BYROREDUX_RENDER_DEBUG");
    if let Some(flags) = render_debug {
        command.env("BYROREDUX_RENDER_DEBUG", flags);
    }
    let status = command.args(args).status().expect("spawning cargo run");
    assert!(status.success(), "engine capture failed with {status}");
}

fn read_float_capture(path: &Path) -> FloatCapture {
    let (_, _, layers, _) = read_linear_exr_layers(path)
        .unwrap_or_else(|error| panic!("read {}: {error}", path.display()));
    let layer = |name: &str| {
        layers
            .iter()
            .find(|layer| layer.name == name)
            .unwrap_or_else(|| panic!("{} has no {name} layer", path.display()))
    };
    let output = layer("output").rgb.clone();
    let target = layer("target").rgb.clone();
    let valid = layer("r0_valid")
        .rgb
        .chunks_exact(3)
        .map(|pixel| pixel[0] >= 0.5)
        .collect();
    FloatCapture {
        output,
        target,
        valid,
    }
}

/// A pre-bloom scene-linear capture: the `color` mean layer. Pre-bloom
/// captures carry only the `color` mean layer; the scoring mask comes from
/// the paired denoiser/R0 capture (`r0_valid`).
#[derive(Debug)]
struct ColorCapture {
    color: Vec<f32>,
}

fn read_color_capture(path: &Path) -> ColorCapture {
    let (_, _, layers, _) = read_linear_exr_layers(path)
        .unwrap_or_else(|error| panic!("read {}: {error}", path.display()));
    let layer = |name: &str| {
        layers
            .iter()
            .find(|layer| layer.name == name)
            .unwrap_or_else(|| panic!("{} has no {name} layer", path.display()))
    };
    let color = layer("color").rgb.clone();
    ColorCapture { color }
}

fn load_png(path: &Path) -> image::RgbImage {
    image::open(path)
        .unwrap_or_else(|error| panic!("decode {}: {error}", path.display()))
        .to_rgb8()
}
