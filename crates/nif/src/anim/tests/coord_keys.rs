//! Z-up -> Y-up conversion plus key conversion / sampling
//! (`anim/coord.rs`, `anim/keys.rs`).

use super::super::*;

use crate::blocks::interpolator::{FloatKey, KeyGroup, KeyType, NiTransformData};
use crate::scene::NifScene;

/// #3097 — pinned against nif.xml's `CycleType` enum ordinals
/// (`CYCLE_LOOP` = 0, `CYCLE_REVERSE` = 1, `CYCLE_CLAMP` = 2), not
/// against whatever `from_u32` happens to return — the pre-fix version
/// of this test asserted the implementation's own (wrong) output and
/// so could never have caught the ordinal rotation it shipped with.
#[test]
fn cycle_type_from_u32() {
    assert_eq!(CycleType::from_u32(0), CycleType::Loop);
    assert_eq!(CycleType::from_u32(1), CycleType::Reverse);
    assert_eq!(CycleType::from_u32(2), CycleType::Clamp);
    assert_eq!(CycleType::from_u32(99), CycleType::Clamp);
}

#[test]
fn zup_to_yup_position() {
    // Gamebryo Z-up (1, 2, 3) → Y-up (1, 3, -2)
    let result = zup_to_yup_pos([1.0, 2.0, 3.0]);
    assert_eq!(result, [1.0, 3.0, -2.0]);
}

#[test]
fn zup_to_yup_identity_quat() {
    // Gamebryo identity (w=1, x=0, y=0, z=0) → glam (x=0, y=0, z=0, w=1)
    let result = zup_to_yup_quat([1.0, 0.0, 0.0, 0.0]);
    assert_eq!(result, [0.0, 0.0, 0.0, 1.0]);
}

#[test]
fn empty_scene_produces_no_clips() {
    let scene = NifScene::default();
    let clips = import_kf(&scene);
    assert!(clips.is_empty());
}

// #7768 — XYZ-Euler keys are counter-clockwise, composed Z·Y·X in Z-up. The expected values here are
// written out in Z-up and passed through the axis swap, not read back from the conversion under test:
// the #2434 tests compared it with the placement formula it called, and held while every key inverted.

/// The key a single `(x, y, z)` sample of the three axis groups imports as.
fn euler_key(x: f32, y: f32, z: f32) -> byroredux_core::math::Quat {
    let one_key = |v: f32| KeyGroup {
        key_type: KeyType::Linear,
        keys: vec![FloatKey {
            time: 0.0,
            value: v,
            tangent_forward: 0.0,
            tangent_backward: 0.0,
            tbc: None,
        }],
    };
    let data = NiTransformData {
        rotation_type: Some(KeyType::XyzRotation),
        rotation_keys: Vec::new(),
        xyz_rotations: Some([one_key(x), one_key(y), one_key(z)]),
        translations: KeyGroup {
            key_type: KeyType::Linear,
            keys: Vec::new(),
        },
        scales: KeyGroup {
            key_type: KeyType::Linear,
            keys: Vec::new(),
        },
    };
    let (keys, _) = convert_xyz_euler_keys(&data, &mut crate::anim::BsplineSampling::new());
    assert_eq!(keys.len(), 1);
    keys[0].value
}

/// +90° about X is counter-clockwise: X survives the axis swap, so the sign is the whole story.
#[test]
fn an_x_euler_key_is_counter_clockwise() {
    let got = euler_key(std::f32::consts::FRAC_PI_2, 0.0, 0.0);
    assert!(got.x > 0.5 && got.w > 0.5 && got.y.abs() < 1e-5 && got.z.abs() < 1e-5, "{got:?}");
}

/// Three unequal angles, where a wrong sign and a wrong order each give a different rotation.
#[test]
fn a_multi_axis_euler_key_composes_z_then_y_then_x() {
    use byroredux_core::math::Quat;
    let (x, y, z) = (0.3_f32, 0.5_f32, 0.7_f32);
    let zup = Quat::from_rotation_z(z) * Quat::from_rotation_y(y) * Quat::from_rotation_x(x);
    let expected = Quat::from_array(zup_to_yup_quat([zup.w, zup.x, zup.y, zup.z]));
    let got = euler_key(x, y, z);
    assert!(got.dot(expected).abs() > 1.0 - 1e-5, "got {got:?}, expected {expected:?}");
}

#[test]
fn sample_float_key_group_linear() {
    let group = KeyGroup {
        key_type: KeyType::Linear,
        keys: vec![
            FloatKey {
                time: 0.0,
                value: 0.0,
                tangent_forward: 0.0,
                tangent_backward: 0.0,
                tbc: None,
            },
            FloatKey {
                time: 1.0,
                value: 1.0,
                tangent_forward: 0.0,
                tangent_backward: 0.0,
                tbc: None,
            },
        ],
    };
    assert!((sample_float_key_group(&group, 0.5) - 0.5).abs() < 1e-5);
    assert!((sample_float_key_group(&group, 0.0) - 0.0).abs() < 1e-5);
    assert!((sample_float_key_group(&group, 1.0) - 1.0).abs() < 1e-5);
}

#[test]
fn sample_float_key_group_empty() {
    let group = KeyGroup {
        key_type: KeyType::Linear,
        keys: vec![],
    };
    assert_eq!(sample_float_key_group(&group, 0.5), 0.0);
}

#[test]
fn sample_float_key_group_single() {
    let group = KeyGroup {
        key_type: KeyType::Linear,
        keys: vec![FloatKey {
            time: 0.5,
            value: 42.0,
            tangent_forward: 0.0,
            tangent_backward: 0.0,
            tbc: None,
        }],
    };
    assert_eq!(sample_float_key_group(&group, 0.0), 42.0);
    assert_eq!(sample_float_key_group(&group, 1.0), 42.0);
}

#[test]
fn convert_xyz_euler_keys_produces_rotation_keys() {
    use std::f32::consts::FRAC_PI_2;
    // Create NiTransformData with XYZ euler rotation keys:
    // At t=0: all angles 0 (identity)
    // At t=1: 90° around X
    let x_keys = KeyGroup {
        key_type: KeyType::Linear,
        keys: vec![
            FloatKey {
                time: 0.0,
                value: 0.0,
                tangent_forward: 0.0,
                tangent_backward: 0.0,
                tbc: None,
            },
            FloatKey {
                time: 1.0,
                value: FRAC_PI_2,
                tangent_forward: 0.0,
                tangent_backward: 0.0,
                tbc: None,
            },
        ],
    };
    let empty_keys = KeyGroup {
        key_type: KeyType::Linear,
        keys: vec![
            FloatKey {
                time: 0.0,
                value: 0.0,
                tangent_forward: 0.0,
                tangent_backward: 0.0,
                tbc: None,
            },
            FloatKey {
                time: 1.0,
                value: 0.0,
                tangent_forward: 0.0,
                tangent_backward: 0.0,
                tbc: None,
            },
        ],
    };

    let data = NiTransformData {
        rotation_type: Some(KeyType::XyzRotation),
        rotation_keys: Vec::new(),
        xyz_rotations: Some([x_keys, empty_keys.clone(), empty_keys]),
        translations: KeyGroup {
            key_type: KeyType::Linear,
            keys: Vec::new(),
        },
        scales: KeyGroup {
            key_type: KeyType::Linear,
            keys: Vec::new(),
        },
    };

    let (keys, key_type) = convert_xyz_euler_keys(&data, &mut crate::anim::BsplineSampling::new());
    assert_eq!(key_type, byroredux_core::animation::types::KeyType::Linear);
    assert_eq!(
        keys.len(),
        2,
        "should have 2 rotation keys (one per unique timestamp)"
    );

    // First key (t=0): identity → after Z-up to Y-up, glam format (x, y, z, w)
    let k0 = &keys[0];
    assert!((k0.time).abs() < 1e-5);
    // Identity quat in glam: (0, 0, 0, 1)
    assert!(
        (k0.value.w - 1.0).abs() < 1e-4,
        "w should be ~1 for identity: {:?}",
        k0.value
    );

    // Second key (t=1): 90° around X in Z-up, then converted to Y-up
    let k1 = &keys[1];
    assert!((k1.time - 1.0).abs() < 1e-5);
    // Should be a unit quaternion
    let v = k1.value;
    let len_sq = v.x * v.x + v.y * v.y + v.z * v.z + v.w * v.w;
    assert!(
        (len_sq - 1.0).abs() < 1e-4,
        "quaternion should be unit: {:?}",
        k1.value
    );
}

// ── B-spline evaluator tests (issue #155) ──────────────────────────

/// An XYZ-Euler rotation about X only, with `values` (radians) one second apart.
fn x_spin(values: &[f32]) -> NiTransformData {
    let axis = |keys: Vec<FloatKey>| KeyGroup { key_type: KeyType::Linear, keys };
    let x = values
        .iter()
        .enumerate()
        .map(|(i, &value)| FloatKey { time: i as f32, value, tangent_forward: 0.0, tangent_backward: 0.0, tbc: None })
        .collect();
    NiTransformData {
        rotation_type: Some(KeyType::XyzRotation),
        rotation_keys: Vec::new(),
        xyz_rotations: Some([axis(x), axis(Vec::new()), axis(Vec::new())]),
        translations: KeyGroup { key_type: KeyType::Linear, keys: Vec::new() },
        scales: KeyGroup { key_type: KeyType::Linear, keys: Vec::new() },
    }
}

/// An unwrapped turn gets intermediate samples, so no step between keys reaches a half turn.
#[test]
fn an_unwrapped_euler_turn_is_densified_below_a_half_turn_per_step() {
    let two_turns = x_spin(&[0.0, 4.0 * std::f32::consts::PI]);
    let (keys, _) = convert_xyz_euler_keys(&two_turns, &mut crate::anim::BsplineSampling::new());
    // 4π of travel at a quarter turn per segment: 8 segments, so 7 samples between the 2 authored keys.
    assert_eq!(keys.len(), 9);
    for pair in keys.windows(2) {
        let dot = pair[0].value.dot(pair[1].value).abs().min(1.0);
        assert!(2.0 * dot.acos() < std::f32::consts::PI - 1e-3, "{pair:?}");
    }
}

/// #7555 — the added samples are capped per channel and charged to one budget per import, so channels
/// sharing one high-travel block cannot each add the maximum without end.
#[test]
fn euler_densification_is_capped_per_channel_and_per_import() {
    use crate::anim::bspline::{BsplineSampling, BSPLINE_IMPORT_KEY_BUDGET, EULER_MAX_ADDED_KEYS_PER_CHANNEL};
    // 99 spans of 1000 radians each want 63 samples: far past the per-channel cap.
    let values: Vec<f32> = (0..100).map(|i| if i % 2 == 0 { 0.0 } else { 1000.0 }).collect();
    let authored = values.len();
    let data = x_spin(&values);

    let mut sampling = BsplineSampling::new();
    let (first, _) = convert_xyz_euler_keys(&data, &mut sampling);
    assert_eq!(first.len(), authored + EULER_MAX_ADDED_KEYS_PER_CHANNEL);
    assert_eq!(sampling.thinned(), 0, "the per-channel cap is not the budget running out");

    let channels = BSPLINE_IMPORT_KEY_BUDGET / EULER_MAX_ADDED_KEYS_PER_CHANNEL + 4;
    let mut added = first.len() - authored;
    let mut last = 0;
    for _ in 1..channels {
        last = convert_xyz_euler_keys(&data, &mut sampling).0.len();
        added += last - authored;
    }
    assert_eq!(added, BSPLINE_IMPORT_KEY_BUDGET, "every channel's additions come out of one budget");
    assert_eq!(last, authored, "once it is spent a channel keeps its authored keys");
    assert!(sampling.thinned() > 0);
    assert!(sampling.reserve(0.0, 1.0, 3).is_none(), "B-spline resampling shares the same budget");
}
