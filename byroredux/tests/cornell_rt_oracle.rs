//! Hardware-gated L0-L5 transport and material oracle.
//!
//! Run on an RT-capable integration worker:
//!
//! ```bash
//! cargo test --release -p byroredux --test cornell_rt_oracle -- --ignored --nocapture
//! ```
//!
//! The tests deliberately use raw renderer debug outputs rather than normal
//! presentation. L0-L2 isolate direct surface transport; L3-L4 capture the
//! HDR-linear composite term so the volumetric integral is present while
//! exposure, ACES, bloom, grading and presentation dither remain bypassed.
//! L5 uses the categorical material-lobe view for dielectric, metal, glass,
//! and normal-mapped probe geometry.

use image::RgbImage;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicU32, Ordering};

const FRAMES: &str = "30";
const DIRECT_DEBUG: &str = "0x4000000";
const SHADOW_VISIBILITY_DEBUG: &str = "0x84000000";
const COMPOSITE_DEBUG: &str = "0";
static CAPTURE_SEQUENCE: AtomicU32 = AtomicU32::new(0);

/// Keeps ad-hoc test artifacts temporary while allowing the RT integration
/// runner to retain every capture and process log. The workflow sets
/// `BYROREDUX_RT_ARTIFACT_DIR`; ordinary local runs preserve the old tempdir
/// behaviour.
struct OracleArtifacts {
    path: PathBuf,
    _temporary: Option<tempfile::TempDir>,
}

impl OracleArtifacts {
    fn new(test_name: &str) -> Self {
        if let Some(root) = std::env::var_os("BYROREDUX_RT_ARTIFACT_DIR") {
            let path = PathBuf::from(root).join(test_name);
            std::fs::create_dir_all(&path).unwrap_or_else(|error| {
                panic!(
                    "create persistent Cornell artifact dir {}: {error}",
                    path.display()
                )
            });
            Self {
                path,
                _temporary: None,
            }
        } else {
            let temporary = tempfile::tempdir().expect("create Cornell oracle tempdir");
            let path = temporary.path().to_path_buf();
            Self {
                path,
                _temporary: Some(temporary),
            }
        }
    }

    fn path(&self) -> &Path {
        &self.path
    }
}

#[test]
#[ignore = "requires an RT-capable Vulkan device and a display/Xvfb"]
fn cornell_l0_l2_transport_ladder_matches_analytic_probes() {
    let workdir = OracleArtifacts::new("l0-l2-transport");

    let l0 = capture(
        workdir.path(),
        "l0",
        DIRECT_DEBUG,
        "lights_uploaded=0",
        "tlas_emitted=1",
        &[],
    );
    assert!(
        l0.pixels()
            .all(|pixel| pixel.0.iter().all(|channel| *channel <= 1)),
        "L0 must remain black: zero authored/submitted lights means zero direct transport"
    );

    let l1 = capture(
        workdir.path(),
        "l1",
        DIRECT_DEBUG,
        "lights_uploaded=1",
        "tlas_emitted=1",
        &[],
    );
    // Receiver normal is +Z and the normalized source vector is (1,1,2),
    // hence N.L = 2/sqrt(6). The raw presentation path still writes through
    // an sRGB swapchain, so compare against the analytic linear value encoded
    // with the standard sRGB transfer function.
    let expected_l1 = linear_to_srgb_u8(2.0 / 6.0_f32.sqrt());
    for (x, y) in normalized_probes(&l1, &[(0.35, 0.25), (0.50, 0.50), (0.65, 0.75)]) {
        assert_greyscale_near(&l1, x, y, expected_l1, 2, "L1 analytic Lambert response");
    }

    let l2 = capture(
        workdir.path(),
        "l2",
        SHADOW_VISIBILITY_DEBUG,
        "lights_uploaded=1",
        "tlas_emitted=2",
        &[],
    );
    assert_l2_shadow_transport(&l2);
}

/// Same final geometry and light as L1/L2, reached through a rotated bone.
/// Pins model-space normal response and skinned actor BLAS shadow coverage.
#[test]
#[ignore = "requires an RT-capable Vulkan device and a display/Xvfb"]
fn cornell_skinned_actor_receives_light_and_casts_shadows() {
    let workdir = OracleArtifacts::new("skinned-lighting");
    let lit = capture(
        workdir.path(),
        "l1-skinned",
        DIRECT_DEBUG,
        "lights_uploaded=1",
        "tlas_emitted=1",
        &[],
    );
    let expected = linear_to_srgb_u8(2.0 / 6.0_f32.sqrt());
    for (x, y) in normalized_probes(&lit, &[(0.35, 0.25), (0.50, 0.50), (0.65, 0.75)]) {
        assert_greyscale_near(&lit, x, y, expected, 3, "posed actor Lambert response");
    }
    let shadow = capture(
        workdir.path(),
        "l2-skinned",
        SHADOW_VISIBILITY_DEBUG,
        "lights_uploaded=1",
        "tlas_emitted=2",
        &[],
    );
    assert_l2_shadow_transport(&shadow);
}

#[test]
#[ignore = "requires an RT-capable Vulkan device and a display/Xvfb"]
fn cornell_actor_and_object_receive_the_same_local_light() {
    let workdir = OracleArtifacts::new("local-actor-lighting");
    let rigid = capture(
        workdir.path(),
        "l1-point",
        DIRECT_DEBUG,
        "lights_uploaded=1",
        "tlas_emitted=1",
        &[],
    );
    let actor = capture(
        workdir.path(),
        "l1-skinned-point",
        DIRECT_DEBUG,
        "lights_uploaded=1",
        "tlas_emitted=1",
        &[],
    );
    // At the centre, N.L=2/sqrt(6), d²=24, authored radius=8.
    let expected = linear_to_srgb_u8((2.0 / 6.0_f32.sqrt()) / (1.0 + 24.0 / 64.0));
    let centre = normalized_probes(&actor, &[(0.5, 0.5)])[0];
    assert_greyscale_near(
        &actor,
        centre.0,
        centre.1,
        expected,
        3,
        "posed actor point-light attenuation",
    );
    for (x, y) in normalized_probes(&rigid, &[(0.35, 0.25), (0.50, 0.50), (0.65, 0.75)]) {
        assert_greyscale_near(
            &actor,
            x,
            y,
            rigid.get_pixel(x, y).0[0],
            3,
            "actor/object local light parity",
        );
    }
}

/// Two receivers share ONE source mesh through the NPC loader's exact
/// acquire/register flow but keep independent poses (net identity vs net
/// +45° yaw) and independent shadow state (a blocker shadows only the
/// second). If the share leaked pose or visibility, B would reproduce A's
/// analytic value or A's field would darken.
#[test]
#[ignore = "requires an RT-capable Vulkan device and a display/Xvfb"]
fn cornell_shared_source_geometry_poses_light_and_shadow_independently() {
    let workdir = OracleArtifacts::new("shared-actor-lighting");
    let direct = capture(
        workdir.path(),
        "l1-skinned-shared",
        DIRECT_DEBUG,
        "lights_uploaded=1",
        "tlas_emitted=3",
        &[],
    );
    // Receiver A (left half): net-identity pose, N=(0,0,1), N·L = 2/√6 —
    // the same analytic value as the single-actor L1 gate. Unshadowed by
    // construction: the blocker sits on B's light ray only.
    let expected_a = linear_to_srgb_u8(2.0 / 6.0_f32.sqrt());
    for (x, y) in normalized_probes(&direct, &[(0.3125, 0.50), (0.25, 0.35), (0.375, 0.68)]) {
        assert_greyscale_near(&direct, x, y, expected_a, 3, "shared receiver A control field");
    }
    // Receiver B (right half): same source handle, net +45° yaw,
    // N=(sin45°, 0, cos45°), N·L = √3/2 on its unobstructed face. A
    // leaked pose would show A's 2/√6 instead. Probe coordinates are
    // calibrated against the actual projection: B's face plane sits at
    // z≈1.2 (closer to the camera than A's z=0), and the blocker's shadow
    // splits the face into two lit runs — probe the left run's centre.
    let expected_b = linear_to_srgb_u8(3.0_f32.sqrt() / 2.0);
    let lit = normalized_probes(&direct, &[(0.645, 0.50)])[0];
    assert_greyscale_near(
        &direct,
        lit.0,
        lit.1,
        expected_b,
        3,
        "shared receiver B independent pose",
    );
    // B's face centre lies on the blocker's light ray: the shadow band
    // between the two lit runs is black while A's probes above stay at
    // full analytic radiance.
    let shadowed = normalized_probes(&direct, &[(0.7005, 0.50)])[0];
    assert_greyscale_near(
        &direct,
        shadowed.0,
        shadowed.1,
        0,
        3,
        "shared receiver B independent shadow",
    );
}

/// FO4's non-shadow spotlight translates through the game boundary. Both
/// receivers must obey the same cone and the posed blocker must still cast
/// a material-aware RT shadow despite the source format's "NonShadow" name.
#[test]
#[ignore = "requires an RT-capable Vulkan device and a display/Xvfb"]
fn cornell_spot_cone_lights_actors_and_objects_and_casts_actor_shadows() {
    let workdir = OracleArtifacts::new("spot-actor-lighting");
    let rigid = capture(
        workdir.path(),
        "l1-spot",
        DIRECT_DEBUG,
        "lights_uploaded=1",
        "tlas_emitted=1",
        &[],
    );
    let actor = capture(
        workdir.path(),
        "l1-skinned-spot",
        DIRECT_DEBUG,
        "lights_uploaded=1",
        "tlas_emitted=1",
        &[],
    );
    let blocked = capture(
        workdir.path(),
        "l2-skinned-spot",
        DIRECT_DEBUG,
        "lights_uploaded=1",
        "tlas_emitted=2",
        &[],
    );

    // The cone axis passes through the receiver centre. Angular weight=1;
    // its Lambert/distance term must match the point-light analytic oracle.
    let expected = linear_to_srgb_u8((2.0 / 6.0_f32.sqrt()) / (1.0 + 24.0 / 64.0));
    for image in [&rigid, &actor] {
        let centre = normalized_probes(image, &[(0.5, 0.5)])[0];
        assert_greyscale_near(image, centre.0, centre.1, expected, 3, "spot axis radiance");
        // These are visible receiver points outside the 20-degree half cone,
        // not sky/background. A mistaken Point translation lights both.
        for (x, y) in normalized_probes(image, &[(0.30, 0.30), (0.70, 0.70)]) {
            assert_greyscale_near(image, x, y, 0, 2, "outside authored spot cone");
        }
    }
    for (x, y) in normalized_probes(&rigid, &[(0.48, 0.45), (0.50, 0.50), (0.52, 0.55)]) {
        assert_greyscale_near(
            &actor,
            x,
            y,
            rigid.get_pixel(x, y).0[0],
            3,
            "actor/object spot-light parity",
        );
    }
    // Visible receiver below the blocker, inside the spot cone. Matched
    // open/blocked direct light prevents a cone miss from faking a shadow.
    let shadow = normalized_probes(&actor, &[(0.484_375, 0.638_889)])[0];
    assert!(
        actor
            .get_pixel(shadow.0, shadow.1)
            .0
            .iter()
            .all(|v| *v > 64),
        "spot shadow control must be illuminated"
    );
    assert_greyscale_near(
        &blocked,
        shadow.0,
        shadow.1,
        0,
        2,
        "posed actor casts spot shadow",
    );
}

/// L3 is an unobstructed point-lit local medium. L4 changes exactly one thing:
/// a thin opaque partition separates its left half from the light. Besides
/// testing ray-query visibility, the narrow edge band catches any later XY
/// blur or trilinear froxel upscale that mixes the lit column across the wall.
#[test]
#[ignore = "requires an RT-capable Vulkan device and a display/Xvfb"]
fn cornell_l3_l4_volumetric_partition_does_not_leak() {
    let workdir = OracleArtifacts::new("l3-l4-volumetrics");
    let l3 = capture(
        workdir.path(),
        "l3",
        COMPOSITE_DEBUG,
        "lights_uploaded=1",
        "tlas_emitted=1",
        &[],
    );
    let l3_mirrored = capture(
        workdir.path(),
        "l3-mirrored",
        COMPOSITE_DEBUG,
        "lights_uploaded=1",
        "tlas_emitted=1",
        &[],
    );
    let l4 = capture(
        workdir.path(),
        "l4",
        COMPOSITE_DEBUG,
        "lights_uploaded=1",
        // Receiver plus the opaque partition; fog/light are not TLAS meshes.
        "tlas_emitted=2",
        &[],
    );
    let l4_mirrored = capture(
        workdir.path(),
        "l4-mirrored",
        COMPOSITE_DEBUG,
        "lights_uploaded=1",
        "tlas_emitted=2",
        &[],
    );

    // Neither equal left/right brightness nor exact reflection is physical
    // here: the source is off-centre, HG scattering is directional, and the
    // canonical "Homogeneous" profile includes spatial density noise. Hold
    // each source/medium fixed and add only the partition. Repeat from the
    // other side to guard against a hard-coded dark half or one-sided blocker.
    // The original partition/leakage thresholds remain unchanged.
    for (open, blocked, mirrored) in [(&l3, &l4, false), (&l3_mirrored, &l4_mirrored, true)] {
        let region = |r: [f32; 4]| {
            if mirrored {
                [1.0 - r[2], r[1], 1.0 - r[0], r[3]]
            } else {
                r
            }
        };
        let shadow = region([0.30, 0.25, 0.43, 0.75]);
        let lit = region([0.575, 0.25, 0.70, 0.75]);
        let edge = region([0.490_625, 0.25, 0.493_75, 0.75]);
        let open_shadow = mean_linear_luma(open, shadow);
        let open_lit = mean_linear_luma(open, lit);
        let blocked_shadow = mean_linear_luma(blocked, shadow);
        let blocked_lit = mean_linear_luma(blocked, lit);
        let blocked_edge = mean_linear_luma(blocked, edge);
        assert!(
            open_shadow > 0.01 && open_lit > 0.01,
            "L3 controls must exceed the comparison tolerance: shadow={open_shadow:.6}, lit={open_lit:.6}, mirrored={mirrored}"
        );
        assert!(
            (blocked_lit - open_lit).abs() <= 0.01,
            "L4 lit control changed when only the partition was added: L3={open_lit:.6}, L4={blocked_lit:.6}, mirrored={mirrored}"
        );
        assert!(
            blocked_shadow <= open_shadow * 0.08,
            "L4 broad shadow leaked: shadow={blocked_shadow:.6}, open={open_shadow:.6}, mirrored={mirrored}"
        );
        assert!(
            blocked_edge <= blocked_lit * 0.18,
            "L4 wall-adjacent froxel leaked: edge={blocked_edge:.6}, lit={blocked_lit:.6}, mirrored={mirrored}"
        );
    }
}

#[test]
#[ignore = "requires an RT-capable Vulkan device and a display/Xvfb"]
fn cornell_l5_exposes_canonical_material_lobes() {
    let workdir = OracleArtifacts::new("l5-materials");
    let l5 = capture(
        workdir.path(),
        "l5",
        COMPOSITE_DEBUG,
        "lights_uploaded=1",
        // One receiver plus the four canonical material-role probes.
        "tlas_emitted=5",
        &[],
    );

    // The debug view writes stable categorical colours before glass can take
    // an early return. Require meaningful populations for legacy dielectric
    // grey, Disney/PBR gold, and glass blue rather than pinning camera pixels.
    for (name, expected) in [
        ("dielectric", [0.45, 0.45, 0.45]),
        ("metal", [1.00, 0.65, 0.05]),
        ("glass", [0.10, 0.35, 1.00]),
    ] {
        let expected = expected.map(linear_to_srgb_u8);
        let matches = l5
            .pixels()
            .filter(|pixel| {
                pixel
                    .0
                    .iter()
                    .zip(expected)
                    .all(|(actual, target)| actual.abs_diff(target) <= 4)
            })
            .count();
        assert!(matches >= 64, "L5 has no stable {name} lobe population");
    }
}

/// Force the static-BLAS budget below even this tiny scene's live set. The
/// bounded admission policy must keep the process healthy and report the
/// rigid caster it cannot admit instead of claiming a complete TLAS.
#[test]
#[ignore = "requires an RT-capable Vulkan device and a display/Xvfb"]
fn cornell_forced_low_blas_budget_reports_missing_rigid_tlas_entry() {
    let workdir = OracleArtifacts::new("forced-blas-overbudget");
    let _l2 = capture_with_verdict(
        workdir.path(),
        "l2",
        SHADOW_VISIBILITY_DEBUG,
        "lights_uploaded=1",
        "tlas_eligible=2 tlas_emitted=1 missing_skinned=0 missing_rigid=1",
        "FAIL",
        &["--rt-test-blas-budget-bytes", "1"],
    );
}

/// A viable active set must recover from a budget occupied by unused cache.
/// Unlike the one-byte exhaustion case, this exercises actual LRU eviction
/// while retaining enough space for both active casters. Neither the budget
/// guard nor the analytic visibility thresholds are bypassed.
#[test]
#[ignore = "requires an RT-capable Vulkan device and a display/Xvfb"]
fn cornell_cache_pressure_recovers_visible_shadows() {
    let workdir = OracleArtifacts::new("cache-blas-pressure");
    let l2 = capture(
        workdir.path(),
        "l2-cache-pressure",
        SHADOW_VISIBILITY_DEBUG,
        "lights_uploaded=1",
        "tlas_emitted=2",
        &["--rt-test-blas-budget-bytes", "4096"],
    );
    assert_l2_shadow_transport(&l2);
}

#[test]
#[ignore = "requires an RT-capable Vulkan device and a display/Xvfb"]
fn cornell_large_unused_cache_does_not_starve_small_shadow_casters() {
    let workdir = OracleArtifacts::new("mixed-cache-blas-pressure");
    let l2 = capture(
        workdir.path(),
        "l2-cache-pressure-large",
        SHADOW_VISIBILITY_DEBUG,
        "lights_uploaded=1",
        "tlas_emitted=2",
        &[],
    );
    assert_l2_shadow_transport(&l2);
}

/// Repeat the binary visibility oracle and then translate the complete scene
/// one million units in X/Z. The normalized receiver image and fixed probes
/// must stay stable under camera-relative rendering; detailed selected-ray
/// record equality is exercised by the paired live `render.debug probe`
/// acceptance run documented in the RT recovery plan.
#[test]
#[ignore = "requires an RT-capable Vulkan device and a display/Xvfb"]
fn cornell_l2_visibility_is_repeatable_and_large_coordinate_stable() {
    let workdir = OracleArtifacts::new("l2-repeat-and-large-coordinate");
    let mut captures = Vec::new();
    for _ in 0..3 {
        captures.push(capture(
            workdir.path(),
            "l2",
            SHADOW_VISIBILITY_DEBUG,
            "lights_uploaded=1",
            "tlas_emitted=2",
            &[],
        ));
    }
    for repeat in &captures[1..] {
        assert_visibility_images_stable(&captures[0], repeat, 0.0, "repeated origin run");
    }

    let translated = capture(
        workdir.path(),
        "l2",
        SHADOW_VISIBILITY_DEBUG,
        "lights_uploaded=1",
        "tlas_emitted=2",
        &["--cornell-oracle-world-offset", "1000000,0,-1000000"],
    );
    assert_l2_shadow_transport(&translated);
    assert_visibility_images_stable(
        &captures[0],
        &translated,
        0.005,
        "one-million-unit translated run",
    );
}

/// #5369 — the parked-frame penumbra-variance gate this bug lacked.
///
/// A soft penumbra under stochastic shadow rays must CONVERGE over parked
/// frames, not park at a standing grain. The plain `--cornell` box's
/// penumbra on the back wall behind the tall box is the repro. The
/// candidate is the cheapest budget (`--rt-test-ray-quality-tier 0`: ONE
/// shadow ray per pixel per frame) after 1500 parked frames; the reference
/// is the richest (tier 3: eight rays) after 3000. Both read the DIRECT-only
/// debug view, so GI/SVGF noise cannot mask or fake the signal.
///
/// Measured on the dev 4070 Ti (RMSE over the region, 8-bit luma):
/// the pre-#5369-tail build (cap 256 / floor 0.008, white-hash samples) sat
/// at ~8.1-8.9 and never improved past frame 400 (a standing grain); the
/// deep parked tail (cap 1024 / floor 0.002) reaches ~4.4 at 1500 frames and
/// the dithered R2 sampler ~3.4. The limit sits between the old build and
/// the new ones so a regression to the shallow tail (or a broken history
/// path) fails while hardware/driver spread passes; the sampler itself is
/// pinned by `shadow_ray_disk_samples_are_dithered_low_discrepancy`.
#[test]
#[ignore = "requires an RT-capable Vulkan device and a display/Xvfb"]
fn cornell_parked_penumbra_converges_at_one_shadow_ray() {
    const PENUMBRA_REGION: [f32; 4] = [0.3008, 0.4306, 0.3555, 0.6528];
    const RMSE_LIMIT: f64 = 5.0;
    let workdir = OracleArtifacts::new("parked-penumbra-convergence");
    let reference = capture_cornell_box(workdir.path(), "reference", "3000", "3");
    let candidate = capture_cornell_box(workdir.path(), "candidate", "1500", "0");
    assert_eq!(reference.dimensions(), candidate.dimensions());

    let region = |image: &RgbImage| -> Vec<f64> {
        let (width, height) = image.dimensions();
        let (x0, y0) = (
            (PENUMBRA_REGION[0] * width as f32) as u32,
            (PENUMBRA_REGION[1] * height as f32) as u32,
        );
        let (x1, y1) = (
            (PENUMBRA_REGION[2] * width as f32) as u32,
            (PENUMBRA_REGION[3] * height as f32) as u32,
        );
        let mut luma = Vec::new();
        for y in y0..y1 {
            for x in x0..x1 {
                let p = image.get_pixel(x, y).0;
                luma.push(
                    0.299 * f64::from(p[0]) + 0.587 * f64::from(p[1]) + 0.114 * f64::from(p[2]),
                );
            }
        }
        luma
    };
    let (reference_luma, candidate_luma) = (region(&reference), region(&candidate));
    let n = reference_luma.len() as f64;
    let mean = |v: &[f64]| v.iter().sum::<f64>() / n;
    // A darkened or broken frame must not "converge" by being flat.
    let (mean_ref, mean_candidate) = (mean(&reference_luma), mean(&candidate_luma));
    assert!(
        mean_ref > 40.0 && (mean_ref - mean_candidate).abs() < 4.0,
        "penumbra region mean luma diverged: reference {mean_ref:.1}, candidate {mean_candidate:.1}"
    );
    let rmse = (reference_luma
        .iter()
        .zip(&candidate_luma)
        .map(|(a, b)| (a - b) * (a - b))
        .sum::<f64>()
        / n)
        .sqrt();
    eprintln!("parked penumbra RMSE vs the 8-ray reference: {rmse:.2} (limit {RMSE_LIMIT})");
    assert!(
        rmse <= RMSE_LIMIT,
        "parked penumbra at one shadow ray/pixel did not converge: RMSE {rmse:.2} vs the \
         8-ray reference, limit {RMSE_LIMIT} (standing EMA grain; #5369)"
    );
}

/// Plain `--cornell` box, DIRECT-only view, static renderer bench, pinned
/// ray-quality tier (shadow samples per frame = 1 / 2 / 4 / 8 for tiers
/// 0..=3).
fn capture_cornell_box(workdir: &Path, label: &str, frames: &str, tier: &str) -> RgbImage {
    let output_path = workdir.join(format!("cornell-box-{label}.png"));
    let output_string = output_path
        .to_str()
        .unwrap_or_else(|| panic!("non-UTF-8 output path: {output_path:?}"));
    let mut command = if std::env::var_os("DISPLAY").is_none() {
        let mut command = Command::new("xvfb-run");
        command.args([
            "-a",
            "env",
            "-u",
            "WAYLAND_DISPLAY",
            "-u",
            "XDG_SESSION_TYPE",
            env!("CARGO"),
        ]);
        command
    } else {
        Command::new(env!("CARGO"))
    };
    let output = command
        .env("RUST_LOG", "warn")
        .env("BYROREDUX_RENDER_DEBUG", DIRECT_DEBUG)
        .args([
            "run",
            "--release",
            "-p",
            "byroredux",
            "--bin",
            "byroredux",
            "--",
            "--cornell",
            "--upscaler",
            "taa",
            "--bench-frames",
            frames,
            "--bench-mode",
            "renderer-static",
            "--rt-test-ray-quality-tier",
            tier,
            "--screenshot",
            output_string,
        ])
        .output()
        .unwrap_or_else(|error| panic!("launch Cornell box {label}: {error}"));
    std::fs::write(output_path.with_extension("stdout.log"), &output.stdout)
        .expect("write Cornell box stdout artifact");
    std::fs::write(output_path.with_extension("stderr.log"), &output.stderr)
        .expect("write Cornell box stderr artifact");
    assert!(
        output.status.success(),
        "Cornell box {label} exited with {}\nstderr:\n{}",
        output.status,
        String::from_utf8_lossy(&output.stderr)
    );
    image::open(&output_path)
        .unwrap_or_else(|error| {
            panic!("load Cornell box {label} capture {}: {error}", output_path.display())
        })
        .to_rgb8()
}

fn assert_l2_shadow_transport(l2: &RgbImage) {
    // These normalized points are owned by the fixed oracle camera/manifest:
    // the first lies inside the blocker-cast horizontal shadow arm and the
    // second is the receiver's unobstructed upper-right control.
    let probes = normalized_probes(l2, &[(0.484_375, 0.638_889), (0.669_531, 0.198_611)]);
    assert_greyscale_near(l2, probes[0].0, probes[0].1, 0, 2, "L2 blocked visibility");
    assert_greyscale_near(
        l2,
        probes[1].0,
        probes[1].1,
        255,
        2,
        "L2 unobstructed visibility",
    );

    // Magenta means no reservoir candidate/ray, not an occluder. One global
    // directional must be selectable over the whole receiver, so accepting a
    // magenta interior would make the black shadow assertion ambiguous.
    let (width, height) = l2.dimensions();
    let magenta = l2
        .enumerate_pixels()
        .filter(|(x, y, _)| {
            *x > width / 4 && *x < width * 3 / 4 && *y > height / 20 && *y < height * 19 / 20
        })
        .filter(|(_, _, pixel)| pixel[0] > 240 && pixel[1] < 15 && pixel[2] > 240)
        .count();
    assert_eq!(magenta, 0, "L2 receiver contains no-sample magenta pixels");
}

fn assert_visibility_images_stable(
    reference: &RgbImage,
    candidate: &RgbImage,
    max_changed_fraction: f64,
    label: &str,
) {
    assert_eq!(reference.dimensions(), candidate.dimensions());
    let changed = reference
        .pixels()
        .zip(candidate.pixels())
        .filter(|(left, right)| {
            left.0
                .iter()
                .zip(right.0.iter())
                .any(|(a, b)| a.abs_diff(*b) > 2)
        })
        .count();
    let fraction = changed as f64 / (reference.width() as f64 * reference.height() as f64);
    assert!(
        fraction <= max_changed_fraction,
        "{label} changed {changed} pixels ({:.4}%), limit {:.4}%",
        fraction * 100.0,
        max_changed_fraction * 100.0,
    );
}

fn capture(
    workdir: &Path,
    rung: &str,
    debug_flags: &str,
    expected_lights: &str,
    expected_tlas: &str,
    extra_args: &[&str],
) -> RgbImage {
    capture_with_verdict(
        workdir,
        rung,
        debug_flags,
        expected_lights,
        expected_tlas,
        "PASS",
        extra_args,
    )
}

fn capture_with_verdict(
    workdir: &Path,
    rung: &str,
    debug_flags: &str,
    expected_lights: &str,
    expected_tlas: &str,
    expected_verdict: &str,
    extra_args: &[&str],
) -> RgbImage {
    let capture_sequence = CAPTURE_SEQUENCE.fetch_add(1, Ordering::Relaxed);
    let output_path = workdir.join(format!("{capture_sequence:03}-cornell-{rung}.png"));
    let output_string = output_path
        .to_str()
        .unwrap_or_else(|| panic!("non-UTF-8 output path: {output_path:?}"));

    let mut command = if std::env::var_os("DISPLAY").is_none() {
        let mut command = Command::new("xvfb-run");
        // Winit prefers a stale inherited Wayland session hint over X11 on
        // some headless workers. Clear both hints inside xvfb-run so the
        // generated DISPLAY is the only available presentation backend.
        command.args([
            "-a",
            "env",
            "-u",
            "WAYLAND_DISPLAY",
            "-u",
            "XDG_SESSION_TYPE",
            env!("CARGO"),
        ]);
        command
    } else {
        Command::new(env!("CARGO"))
    };
    command
        .env("RUST_LOG", if rung.starts_with("l2-cache-pressure") {
            "warn,byroredux_renderer::vulkan::acceleration=info,byroredux_renderer::vulkan::context::resources=debug"
        } else {
            "warn"
        })
        .env("BYROREDUX_RENDER_DEBUG", debug_flags)
        .args([
            "run",
            "--release",
            "-p",
            "byroredux",
            "--bin",
            "byroredux",
            "--",
            "--cornell-oracle",
            rung,
            "--upscaler",
            "taa",
            "--bench-frames",
            FRAMES,
            "--bench-mode",
            "renderer-static",
            "--screenshot",
            output_string,
        ])
        .args(extra_args);
    let output = command
        .output()
        .unwrap_or_else(|error| panic!("launch Cornell {rung}: {error}"));

    // The integration workflow uploads this directory with `if: always()`.
    // Retaining process logs next to the image makes a failed analytic probe
    // diagnosable without reproducing the runner's GPU/driver state.
    std::fs::write(output_path.with_extension("stdout.log"), &output.stdout)
        .expect("write Cornell oracle stdout artifact");
    std::fs::write(output_path.with_extension("stderr.log"), &output.stderr)
        .expect("write Cornell oracle stderr artifact");

    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    if rung == "l2-cache-pressure" {
        assert!(
            stderr.contains("Static BLAS batch declined"),
            "pressure fixture never exhausted admission:\n{stderr}"
        );
        assert!(
            stderr.contains("BLAS eviction: freed"),
            "pressure fixture never evicted unused entries:\n{stderr}"
        );
        assert!(
            stderr.contains("Restored "),
            "pressure fixture never exercised missing-BLAS recovery:\n{stderr}"
        );
    }
    if rung == "l2-cache-pressure-large" {
        assert!(
            stderr.contains("RT TEST mixed-cache recovery:"),
            "missing measured cache fixture: {stderr}"
        );
        assert!(
            stderr.contains("Restored 2/2") || stderr.contains("Restored 1/"),
            "small caster recovery never made progress: {stderr}"
        );
        assert!(
            !stderr.contains("BLAS eviction: freed"),
            "unused cache should remain below budget: eviction would mask the mean-size regression: {stderr}"
        );
    }
    assert!(
        output.status.success(),
        "Cornell {rung} exited with {}\nstdout:\n{stdout}\nstderr:\n{stderr}",
        output.status
    );
    for expected in ["rt-integrity:", expected_lights, expected_tlas] {
        assert!(
            stdout.contains(expected),
            "Cornell {rung} output is missing `{expected}`\nstdout:\n{stdout}"
        );
    }
    let verdict = format!("verdict={expected_verdict}");
    assert!(
        stdout.contains(&verdict),
        "Cornell {rung} output is missing `{verdict}`\nstdout:\n{stdout}"
    );
    if let Some(index) = extra_args
        .iter()
        .position(|arg| *arg == "--rt-test-blas-budget-bytes")
    {
        let bytes = extra_args
            .get(index + 1)
            .expect("test BLAS budget flag must carry a value");
        let marker = format!("RT TEST BLAS memory budget override active: {bytes} bytes");
        assert!(
            stderr.contains(&marker),
            "Cornell {rung} did not activate the requested pressure override `{marker}`\nstderr:\n{stderr}"
        );
    }

    image::open(&output_path)
        .unwrap_or_else(|error| {
            panic!(
                "load Cornell {rung} capture {}: {error}",
                output_path.display()
            )
        })
        .to_rgb8()
}

fn normalized_probes(image: &RgbImage, probes: &[(f32, f32)]) -> Vec<(u32, u32)> {
    let (width, height) = image.dimensions();
    probes
        .iter()
        .map(|&(x, y)| {
            (
                (x * width as f32).round().clamp(0.0, (width - 1) as f32) as u32,
                (y * height as f32).round().clamp(0.0, (height - 1) as f32) as u32,
            )
        })
        .collect()
}

fn mean_linear_luma(image: &RgbImage, region: [f32; 4]) -> f32 {
    let (width, height) = image.dimensions();
    let x0 = (region[0] * width as f32)
        .floor()
        .clamp(0.0, width as f32 - 1.0) as u32;
    let y0 = (region[1] * height as f32)
        .floor()
        .clamp(0.0, height as f32 - 1.0) as u32;
    let x1 = (region[2] * width as f32)
        .ceil()
        .clamp((x0 + 1) as f32, width as f32) as u32;
    let y1 = (region[3] * height as f32)
        .ceil()
        .clamp((y0 + 1) as f32, height as f32) as u32;

    let mut sum = 0.0;
    let mut count = 0_u32;
    for y in y0..y1 {
        for x in x0..x1 {
            let pixel = image.get_pixel(x, y);
            let linear = pixel.0.map(srgb_u8_to_linear);
            sum += linear[0] * 0.2126 + linear[1] * 0.7152 + linear[2] * 0.0722;
            count += 1;
        }
    }
    sum / count as f32
}

fn assert_greyscale_near(
    image: &RgbImage,
    x: u32,
    y: u32,
    expected: u8,
    tolerance: u8,
    label: &str,
) {
    let pixel = image.get_pixel(x, y);
    for channel in pixel.0 {
        assert!(
            channel.abs_diff(expected) <= tolerance,
            "{label} at ({x},{y}) was {:?}, expected {expected} +/- {tolerance}",
            pixel.0
        );
    }
}

fn linear_to_srgb_u8(linear: f32) -> u8 {
    let encoded = if linear <= 0.003_130_8 {
        12.92 * linear
    } else {
        1.055 * linear.powf(1.0 / 2.4) - 0.055
    };
    (encoded.clamp(0.0, 1.0) * 255.0).round() as u8
}

fn srgb_u8_to_linear(encoded: u8) -> f32 {
    let encoded = encoded as f32 / 255.0;
    if encoded <= 0.040_45 {
        encoded / 12.92
    } else {
        ((encoded + 0.055) / 1.055).powf(2.4)
    }
}

#[test]
fn analytic_l1_encoding_is_pinned() {
    assert_eq!(linear_to_srgb_u8(2.0 / 6.0_f32.sqrt()), 233);
    assert!((srgb_u8_to_linear(233) - 2.0 / 6.0_f32.sqrt()).abs() < 0.005);
}

/// HAIR-SHD-003 / -009 / -010: shadow visibility under stacks of 1, 2, 4 and
/// 8 hair cards is `Π(1 − αᵢ)` of their stored alphas, within
/// `HAIR_TOLERANCE` in linear light, and a card 0.03 units above the surface
/// shades it. The alphas and probes repeat `src/cornell/hair_stack.rs`.
///
/// Both hold near the render origin only. A ray origin moves by
/// 1/32768 of the point's largest coordinate (`include/ray_origin.glsl`), so
/// past about 980 units the 0.03 gap is stepped over, and past about 4,000
/// cards 0.1 apart are too. The second capture sits at 900 units, inside both.
#[test]
#[ignore = "requires an RT-capable Vulkan device and a display/Xvfb"]
fn cornell_hair_card_stack_matches_analytic_visibility() {
    const HAIR_TOLERANCE: f32 = 0.01;
    const ALPHAS: [u8; 8] = [64, 128, 32, 96, 48, 80, 16, 112];
    let visibility = |alphas: &[u8]| -> f32 {
        alphas.iter().map(|&a| 1.0 - f32::from(a) / 255.0).product()
    };
    let workdir = OracleArtifacts::new("hair-stack");

    for (label, extra) in [
        ("origin", &[][..]),
        ("900-units", &["--cornell-oracle-world-offset", "900,0,0"][..]),
    ] {
        let image = capture(
            workdir.path(),
            "l2-hair-stack",
            SHADOW_VISIBILITY_DEBUG,
            "lights_uploaded=1",
            "tlas_emitted=17",
            extra,
        );
        for (probe, expected, what) in [
            ((0.296_094, 0.379_167), visibility(&ALPHAS[..1]), "1 card"),
            ((0.432_031, 0.379_167), visibility(&ALPHAS[..2]), "2 alpha-tested cards"),
            ((0.567_969, 0.379_167), visibility(&ALPHAS[..4]), "4 cards"),
            ((0.703_906, 0.379_167), visibility(&ALPHAS[..8]), "8 cards"),
            ((0.432_031, 0.681_250), visibility(&[128]), "card 0.03 above the surface"),
            ((0.567_969, 0.681_250), 1.0, "no card"),
        ] {
            let (x, y) = normalized_probes(&image, &[probe])[0];
            let measured = srgb_u8_to_linear(image.get_pixel(x, y).0[0]);
            assert!(
                (measured - expected).abs() <= HAIR_TOLERANCE,
                "{label}, {what}: visibility {measured:.3}, expected {expected:.3}"
            );
        }
    }
}
