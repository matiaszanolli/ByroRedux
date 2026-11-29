//! Z-up (Bethesda) → Y-up (engine) position and Euler-angle → quaternion
//! conversion helpers used by REFR placement (#6713: lifted out of
//! `cell_loader` so the loading screen, scripts and light animation can use
//! the math without depending on the cell loader).
//!
//! XCLL directional lighting deliberately does not use these helpers: its
//! two fields are a spherical azimuth/elevation pair, not a REFR Euler triple.

use byroredux_core::math::{Quat, Vec3};

/// Diagnostic switch for the REFR Euler→Y-up quaternion conversion.
///
/// 2026-10-16: ship default restored to mode 0 (CW + XYZ-product,
/// Gamebryo `FromEulerAnglesXYZ`). The 2026-05-26 flip to mode 1 read
/// OpenMW's `osg::Quat` expression as a Hamilton product; OSG
/// multiplies in reverse order, so OpenMW actually agrees with mode 0 —
/// as do the Gamebryo `efd.lib` disassembly and the CK wiki. Mode 1
/// misplaced every multi-axis REFR (~30% of FNV interior REFRs; the
/// `GSProspectorSaloonInterior` window walls). Full citations on
/// [`byroredux_core::math::coord::euler_zup_to_quat_yup`].
///
/// The diagnostic stays in tree as a runtime A/B knob in case any
/// scene disagrees with FNVEdit / in-game — an operator can re-run
/// the four candidates without rewiring the engine.
///
/// `--rotation-mode N` (default 0 = shipping CW+XYZ, Gamebryo):
///   0: CW + XYZ-product  (current ship — `Rx · Ry · Rz` in Z-up)
///   1: CW + ZYX-product  (2026-05-26 → 2026-10-16 ship — `Rz · Ry · Rx` in Z-up; preserved for A/B)
///   2: CCW + ZYX-product (no angle negation, ZYX order)
///   3: CCW + XYZ-product (no angle negation, XYZ order)
///
/// The mode-1/2/3 paths are kept for diagnostic-only triage.
static REFR_ROTATION_MODE: std::sync::atomic::AtomicU8 =
    std::sync::atomic::AtomicU8::new(byroredux_core::math::coord::REFR_ROTATION_MODE_SHIP);

pub fn set_refr_rotation_mode_diag(mode: u8) {
    REFR_ROTATION_MODE.store(mode, std::sync::atomic::Ordering::Relaxed);
}

/// Diagnostic-mode-aware Euler conversion used only on the REFR placement
/// code path.
///
/// The four formulas themselves live in
/// [`byroredux_core::math::coord::euler_zup_to_quat_yup_mode`] — this
/// function is only the atomic-backed mode selection. #2438 / COORD-5:
/// `crates/plugin/examples/cell_rot_sweep.rs` used to hand-copy the
/// match arms, so retuning the dispatcher would silently desync the
/// triage tool that exists to arbitrate exactly these disputes.
pub(crate) fn euler_zup_to_quat_yup_refr(rx: f32, ry: f32, rz: f32) -> Quat {
    use std::sync::atomic::Ordering;
    byroredux_core::math::coord::euler_zup_to_quat_yup_mode(
        REFR_ROTATION_MODE.load(Ordering::Relaxed),
        rx,
        ry,
        rz,
    )
}

/// Convert a Bethesda Z-up world-space position to engine Y-up.
/// Mirrors the convention used at REFR placement in `references.rs`:
/// `(x, z, -y)`. #1617 — delegates to the coord SoT so this stays in
/// lockstep with the canonical swap (bit-identical to the old inline form).
pub(crate) fn position_zup_to_yup(p: [f32; 3]) -> Vec3 {
    Vec3::from_array(byroredux_core::math::coord::zup_to_yup_pos(p))
}

/// Convert a Bethesda Z-up Euler rotation triple to an engine Y-up
/// quaternion. Wrapper over [`euler_zup_to_quat_yup_refr`] —
/// same convention REFR placements use, so the camera's orientation
/// matches what the destination REFR would render at.
///
/// #2435 / COORD-2 — this used to call the plain (non-dispatcher)
/// `euler_zup_to_quat_yup`, contradicting this doc comment. Zero
/// effect at the shipping default (`--rotation-mode 0`, CW + XYZ ≡ the
/// plain helper's formula), but under `--rotation-mode 1/2/3` the player
/// would land at a door with an orientation from a DIFFERENT
/// convention than the surrounding geometry — exactly the scenario
/// the diagnostic flag exists to triage, and XTEL was the one REFR-
/// family site that couldn't be triaged with it.
pub(crate) fn rotation_zup_to_yup_quat(rot: [f32; 3]) -> Quat {
    euler_zup_to_quat_yup_refr(rot[0], rot[1], rot[2])
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Mirror of the Z-up → Y-up convention REFR placements use
    /// (`cell_loader/references/mod.rs`, via `zup_to_yup_pos`): `(x, y, z)_zup → (x, z, -y)_yup`.
    /// Pin the helper against three canonical orientations.
    #[test]
    fn position_zup_to_yup_matches_refr_convention() {
        // Forward (Bethesda +Y axis) → engine -Z.
        assert_eq!(
            position_zup_to_yup([0.0, 100.0, 0.0]),
            Vec3::new(0.0, 0.0, -100.0)
        );
        // Up (Bethesda +Z axis) → engine +Y.
        assert_eq!(
            position_zup_to_yup([0.0, 0.0, 50.0]),
            Vec3::new(0.0, 50.0, 0.0)
        );
        // Right (Bethesda +X axis) stays +X.
        assert_eq!(
            position_zup_to_yup([25.0, 0.0, 0.0]),
            Vec3::new(25.0, 0.0, 0.0)
        );
        // Mixed.
        assert_eq!(
            position_zup_to_yup([10.0, 20.0, 30.0]),
            Vec3::new(10.0, 30.0, -20.0)
        );
    }

    /// #2435 / COORD-2 regression — `rotation_zup_to_yup_quat` follows `--rotation-mode` like every
    /// other REFR-family site; it once called the plain `euler_zup_to_quat_yup`, which equals mode 0
    /// only. The mode is a process-wide atomic that REFR placement tests read concurrently, so the
    /// other modes are set in a child process running this one test.
    #[test]
    fn rotation_zup_to_yup_quat_follows_the_rotation_mode() {
        use byroredux_core::math::coord::euler_zup_to_quat_yup_mode;
        const CHILD: &str = "BYRO_ZUP_ROTATION_MODE_CHILD";

        if std::env::var_os(CHILD).is_some() {
            let rot = [0.3, 0.7, 1.1];
            let shipping = euler_zup_to_quat_yup_mode(0, rot[0], rot[1], rot[2]);
            for mode in 1..=3 {
                let expected = euler_zup_to_quat_yup_mode(mode, rot[0], rot[1], rot[2]);
                assert!(!expected.abs_diff_eq(shipping, 1e-3), "mode {mode} must differ from mode 0 here");
                set_refr_rotation_mode_diag(mode);
                assert_eq!(rotation_zup_to_yup_quat(rot), expected, "--rotation-mode {mode}");
            }
            return;
        }

        let (_, module) = module_path!().split_once("::").expect("a crate-qualified path");
        let name = format!("{module}::rotation_zup_to_yup_quat_follows_the_rotation_mode");
        let child = std::process::Command::new(std::env::current_exe().expect("the test binary"))
            .args(["--exact", &name])
            .env(CHILD, "1")
            .output()
            .expect("the child test run starts");
        let stdout = String::from_utf8_lossy(&child.stdout);
        // A filter that matches nothing also exits 0, so the pass count is checked too.
        assert!(
            child.status.success() && stdout.contains("1 passed"),
            "child run failed:\n{stdout}\n{}",
            String::from_utf8_lossy(&child.stderr)
        );
    }
}
