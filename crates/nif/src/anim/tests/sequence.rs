//! `NiControllerSequence` import and `ControlledBlock` string resolution
//! (`anim/sequence.rs`, `anim/controlled_block.rs`).

use super::super::*;

use crate::anim::sequence::drop_unchanging_root_rotation;
use crate::blocks::interpolator::{
    KeyGroup, KeyType, NiLookAtInterpolator, NiTransformData, NiTransformInterpolator, Vec3Key,
};
use byroredux_core::animation::types::KeyType as CoreKeyType;
use crate::scene::NifScene;
use std::sync::Arc;

use super::dummy_controlled_block;

/// Regression: #402. Oblivion-era `NiControllerSequence` blocks
/// reference their node/controller strings through an
/// `NiStringPalette` + byte offsets rather than the modern header
/// string table. Before the fix, `resolve_cb_string` returned None
/// for palette-backed ControlledBlocks → every `cb.node_name` guard
/// in `import_sequence` short-circuited → zero clips imported on
/// every Oblivion KF. This test builds a minimal scene with a
/// palette-backed transform ControlledBlock and asserts the
/// resolver returns the expected string.
#[test]
fn resolve_cb_string_reads_oblivion_palette() {
    use crate::blocks::properties::NiStringPalette;
    use crate::types::BlockRef;

    let palette = NiStringPalette {
        palette: "Bip01\0NiTransformController\0".to_string(),
    };
    let scene = NifScene {
        blocks: vec![Box::new(palette)],
        ..NifScene::default()
    };
    let mut cb = dummy_controlled_block();
    cb.string_palette_ref = BlockRef(0);
    cb.node_name_offset = 0;
    cb.controller_type_offset = 6;

    let node = resolve_cb_string(&scene, &cb, CbString::NodeName)
        .expect("palette-backed node_name must resolve");
    assert_eq!(&*node, "Bip01");
    let ctrl = resolve_cb_string(&scene, &cb, CbString::ControllerType)
        .expect("palette-backed controller_type must resolve");
    assert_eq!(&*ctrl, "NiTransformController");
}

/// #402 sibling: modern string-table-backed ControlledBlocks (Skyrim+
/// and FNV) still resolve through the inline `Option<Arc<str>>`
/// path. This makes sure the palette fallback doesn't shadow the
/// fast path.
#[test]
fn resolve_cb_string_prefers_inline_when_present() {
    let scene = NifScene::default();
    let mut cb = dummy_controlled_block();
    cb.node_name = Some(Arc::from("Bip01 Head"));
    // Palette offset would point at a completely different string,
    // but the inline field takes precedence.
    cb.node_name_offset = 42;

    let node = resolve_cb_string(&scene, &cb, CbString::NodeName)
        .expect("inline name must win over palette fallback");
    assert_eq!(&*node, "Bip01 Head");
}

/// Regression: LC-D5-03 / #1442. The KF-sequence dispatch must route a
/// controlled block whose controller type resolves to the classic
/// "NiKeyframeController" alias through transform extraction, exactly
/// like "NiTransformController" — not drop it to the `_ =>` arm. The
/// block parser (blocks/mod.rs) and the embedded-animation path
/// (entry.rs) already alias both names; this pins the sequence path to
/// the same behavior.
#[test]
fn import_sequence_dispatches_keyframe_controller_alias() {
    use crate::blocks::controller::NiControllerSequence;
    use crate::types::{BlockRef, NiPoint3, NiQuatTransform};

    // A NiLookAtInterpolator yields a constant-pose transform channel,
    // so any block that reaches extract_transform_channel produces a
    // channel — letting us detect dispatch purely by channel presence.
    let pose = NiQuatTransform {
        translation: NiPoint3 {
            x: 1.0,
            y: 2.0,
            z: 3.0,
        },
        rotation: [1.0, 0.0, 0.0, 0.0],
        scale: 1.0,
    };
    let lookat = NiLookAtInterpolator {
        flags: 0,
        look_at: BlockRef::NULL,
        look_at_name: None,
        transform: pose,
        interp_translation: BlockRef::NULL,
        interp_roll: BlockRef::NULL,
        interp_scale: BlockRef::NULL,
    };
    let scene = NifScene {
        blocks: vec![Box::new(lookat)],
        ..NifScene::default()
    };

    let make_seq = |ctrl_type: &str| {
        let mut cb = dummy_controlled_block();
        cb.interpolator_ref = BlockRef(0);
        cb.node_name = Some(Arc::from("Bip01"));
        cb.controller_type = Some(Arc::from(ctrl_type));
        NiControllerSequence {
            name: Some(Arc::from("seq")),
            controlled_blocks: vec![cb],
            array_grow_by: 0,
            weight: 1.0,
            text_keys_ref: BlockRef::NULL,
            cycle_type: 0,
            frequency: 1.0,
            phase: 0.0,
            start_time: 0.0,
            stop_time: 1.0,
            manager_ref: BlockRef::NULL,
            accum_root_name: None,
            anim_note_refs: Vec::new(),
        }
    };

    // Baseline: the modern controller name resolves to a channel.
    let modern = import_sequence(
        &scene,
        &make_seq("NiTransformController"),
        &mut crate::anim::BsplineSampling::new(),
    );
    assert!(
        modern.channels.contains_key("Bip01"),
        "NiTransformController must produce a transform channel"
    );
    // Fix under test: the classic alias must ALSO dispatch, not drop.
    let classic = import_sequence(
        &scene,
        &make_seq("NiKeyframeController"),
        &mut crate::anim::BsplineSampling::new(),
    );
    assert!(
        classic.channels.contains_key("Bip01"),
        "NiKeyframeController alias must dispatch to transform extraction (#1442)"
    );
}

/// Regression: #3327. The KF-sequence dispatch (this file) keys on
/// `ControlledBlock.controller_type`, an authored string independent of
/// the block-parser RTTI erasure #3327 fixes elsewhere — this pins that
/// "BSMaterialEmittanceMultController" / "BSRefractionStrengthController"
/// controller-type strings route to `extract_float_channel` with the
/// right `FloatTarget`, not the `_ =>` skip arm.
#[test]
fn import_sequence_dispatches_bs_named_float_controllers() {
    use crate::blocks::controller::NiControllerSequence;
    use crate::blocks::interpolator::{
        FloatKey, KeyGroup, KeyType, NiFloatData, NiFloatInterpolator,
    };
    use crate::types::BlockRef;

    // Scene layout: [0] NiFloatData (one key), [1] NiFloatInterpolator → [0].
    let data = NiFloatData {
        keys: KeyGroup {
            key_type: KeyType::Linear,
            keys: vec![FloatKey {
                time: 0.0,
                value: 3.5,
                tangent_forward: 0.0,
                tangent_backward: 0.0,
                tbc: None,
            }],
        },
    };
    let interp = NiFloatInterpolator {
        value: 0.0,
        data_ref: BlockRef(0),
    };
    let scene = NifScene {
        blocks: vec![Box::new(data), Box::new(interp)],
        ..NifScene::default()
    };

    let make_seq = |ctrl_type: &str| {
        let mut cb = dummy_controlled_block();
        cb.interpolator_ref = BlockRef(1);
        cb.node_name = Some(Arc::from("Prop"));
        cb.controller_type = Some(Arc::from(ctrl_type));
        NiControllerSequence {
            name: Some(Arc::from("seq")),
            controlled_blocks: vec![cb],
            array_grow_by: 0,
            weight: 1.0,
            text_keys_ref: BlockRef::NULL,
            cycle_type: 0,
            frequency: 1.0,
            phase: 0.0,
            start_time: 0.0,
            stop_time: 1.0,
            manager_ref: BlockRef::NULL,
            accum_root_name: None,
            anim_note_refs: Vec::new(),
        }
    };

    for (ctrl_type, expected_target) in [
        (
            "BSMaterialEmittanceMultController",
            FloatTarget::EmissiveMultiple,
        ),
        (
            "BSRefractionStrengthController",
            FloatTarget::RefractionStrength,
        ),
    ] {
        let clip = import_sequence(
            &scene,
            &make_seq(ctrl_type),
            &mut crate::anim::BsplineSampling::new(),
        );
        assert_eq!(
            clip.float_channels.len(),
            1,
            "{ctrl_type}: exactly one float channel expected"
        );
        let (node_name, ch) = &clip.float_channels[0];
        assert_eq!(&**node_name, "Prop", "{ctrl_type}");
        assert_eq!(ch.target, expected_target, "{ctrl_type}");
        assert!((ch.keys[0].value - 3.5).abs() < 1e-6, "{ctrl_type}");
    }
}

/// #3097 SIBLING gap — `NiControllerSequence.Phase` was parsed since
/// M21 but `import_sequence` never carried it onto the resulting
/// `AnimationClip`. Not the primary bug in #3097 (that's the
/// embedded-controller path hardcoding `Loop`/`1.0`/`duration 0.0`),
/// but the same "parsed and discarded" shape in the sibling import
/// path the issue asked to check.
#[test]
fn import_sequence_carries_authored_phase() {
    use crate::blocks::controller::NiControllerSequence;
    use crate::types::BlockRef;

    let scene = NifScene::default();
    let seq = NiControllerSequence {
        name: Some(Arc::from("seq")),
        controlled_blocks: Vec::new(),
        array_grow_by: 0,
        weight: 1.0,
        text_keys_ref: BlockRef::NULL,
        cycle_type: 0,
        frequency: 1.0,
        phase: 0.6,
        start_time: 0.0,
        stop_time: 1.0,
        manager_ref: BlockRef::NULL,
        accum_root_name: None,
        anim_note_refs: Vec::new(),
    };

    let clip = import_sequence(&scene, &seq, &mut crate::anim::BsplineSampling::new());
    assert!((clip.phase - 0.6).abs() < 1e-6);
}

/// #3602 — the cell loader called `import_embedded_animations` alone, which
/// by construction never looks at `NiControllerSequence`. Measured over
/// `Oblivion - Meshes.bsa` (8,032 files): 423 files carry 792 sequences,
/// `import_kf` yields clips in 423 of 423, and `import_embedded_animations`
/// yields one in 72 of 8,032. Oblivion's animated statics — gates,
/// machinery, banners — imported perfectly and spawned frozen.
///
/// The cell loader plays `import_kf`'s first sequence on a player of its
/// own beside the standalone-controller clip (#6253: merged, the sequence's
/// envelope and non-transform channels were lost). These pin the two
/// sources staying apart and the sequence order spawn picks the first from.
#[test]
fn standalone_controllers_and_sequences_import_as_separate_clips() {
    use crate::blocks::controller::NiTimeControllerBase;
    use crate::blocks::controller::{NiControllerManager, NiControllerSequence};
    use crate::types::{BlockRef, NiPoint3, NiQuatTransform};

    let pose = NiQuatTransform {
        translation: NiPoint3 {
            x: 1.0,
            y: 2.0,
            z: 3.0,
        },
        rotation: [1.0, 0.0, 0.0, 0.0],
        scale: 1.0,
    };
    let lookat = NiLookAtInterpolator {
        flags: 0,
        look_at: BlockRef::NULL,
        look_at_name: None,
        transform: pose,
        interp_translation: BlockRef::NULL,
        interp_roll: BlockRef::NULL,
        interp_scale: BlockRef::NULL,
    };
    let make_seq = |node: &str| {
        let mut cb = dummy_controlled_block();
        cb.interpolator_ref = BlockRef(0);
        cb.node_name = Some(Arc::from(node));
        cb.controller_type = Some(Arc::from("NiTransformController"));
        NiControllerSequence {
            name: Some(Arc::from(node)),
            controlled_blocks: vec![cb],
            array_grow_by: 0,
            weight: 1.0,
            text_keys_ref: BlockRef::NULL,
            cycle_type: 0,
            frequency: 1.0,
            phase: 0.0,
            start_time: 0.0,
            stop_time: 1.0,
            manager_ref: BlockRef::NULL,
            accum_root_name: None,
            anim_note_refs: Vec::new(),
        }
    };
    let manager = NiControllerManager {
        base: NiTimeControllerBase {
            next_controller_ref: BlockRef::NULL,
            flags: 0,
            frequency: 1.0,
            phase: 0.0,
            start_time: 0.0,
            stop_time: 1.0,
            target_ref: BlockRef::NULL,
        },
        cumulative: false,
        sequence_refs: vec![BlockRef(2), BlockRef(3)],
        object_palette_ref: BlockRef::NULL,
    };
    let scene = NifScene {
        blocks: vec![
            Box::new(lookat),
            Box::new(manager),
            Box::new(make_seq("GateOpen")),
            Box::new(make_seq("GateClose")),
        ],
        ..NifScene::default()
    };

    // The old entry point is blind to sequences — this is the defect.
    assert!(
        import_embedded_animations(&scene).is_none(),
        "import_embedded_animations must remain standalone-controller-only; \
         it is the one the cell loader used to call alone (#3602)"
    );

    let sequences = import_kf(&scene);
    let names: Vec<&str> = sequences.iter().map(|clip| clip.name.as_str()).collect();
    assert_eq!(names, ["GateOpen", "GateClose"], "authored order: spawn plays the first");
    assert!(
        sequences[0].channels.contains_key("GateOpen"),
        "the first sequence's transform channels must reach its clip"
    );

    let bare = NifScene::default();
    assert!(import_embedded_animations(&bare).is_none());
    assert!(import_kf(&bare).is_empty());
}

/// #7444 — the unchanging-root rule belongs to standalone `.kf` clips, which play on a skeleton
/// whose accumulation root spawn has settled. A sequence built into a model plays on nodes nothing
/// settles, so the same constant rotation is that node's pose (Skyrim's fish and forge markers).
#[test]
fn only_a_standalone_sequence_loses_its_unchanging_root_rotation() {
    use crate::blocks::controller::{NiControllerManager, NiTimeControllerBase};
    use crate::types::{BlockRef, NiPoint3, NiQuatTransform};

    let half = std::f32::consts::FRAC_1_SQRT_2;
    let turned_root = || {
        Box::new(NiTransformInterpolator {
            transform: NiQuatTransform {
                translation: NiPoint3 { x: 0.0, y: 0.0, z: 0.0 },
                rotation: [half, 0.0, 0.0, half],
                scale: 1.0,
            },
            data_ref: BlockRef::NULL,
        }) as Box<dyn crate::blocks::NiObject>
    };
    // Both controlled blocks read interpolator 0; only the node names differ.
    let sequence = || {
        let mut seq = accum_sequence(["Bip01", "Other"]);
        seq.controlled_blocks[1].interpolator_ref = BlockRef(0);
        Box::new(seq) as Box<dyn crate::blocks::NiObject>
    };
    let root_keys = |scene: &NifScene| {
        let clips = import_kf(scene);
        assert_eq!(clips.len(), 1);
        clips[0].channels.get("Bip01").map_or(0, |c| c.rotation_keys.len())
    };

    let standalone = NifScene { blocks: vec![turned_root(), sequence()], ..NifScene::default() };
    assert_eq!(root_keys(&standalone), 0, "a .kf clip's constant root turn accumulates nothing");

    let manager = NiControllerManager {
        base: NiTimeControllerBase {
            next_controller_ref: BlockRef::NULL,
            flags: 0,
            frequency: 1.0,
            phase: 0.0,
            start_time: 0.0,
            stop_time: 1.0,
            target_ref: BlockRef::NULL,
        },
        cumulative: false,
        sequence_refs: vec![BlockRef(2)],
        object_palette_ref: BlockRef::NULL,
    };
    let embedded = NifScene {
        blocks: vec![turned_root(), Box::new(manager), sequence()],
        ..NifScene::default()
    };
    assert_eq!(root_keys(&embedded), 1, "a model's own sequence keeps the pose it authored");
}

/// #5575 — only a finite, forward sequence span may clamp B-spline
/// sampling. The FLT_MAX/FLT_MIN neutral defaults (versions without the
/// sequence span fields) are each finite but differ by infinity; an
/// inverted or zero-length span would collapse every interpolator.
#[test]
fn only_a_finite_forward_sequence_span_clamps_bspline_sampling() {
    assert_eq!(usable_sequence_span(0.0, 1.5), Some((0.0, 1.5)));
    assert_eq!(usable_sequence_span(-2.0, 2.0), Some((-2.0, 2.0)));
    assert_eq!(
        usable_sequence_span(f32::MAX, f32::MIN),
        None,
        "pre-10.1.0.106 neutral defaults must leave the interpolator span alone"
    );
    assert_eq!(usable_sequence_span(1.0, 1.0), None, "zero-length span");
    assert_eq!(usable_sequence_span(2.0, 1.0), None, "inverted span");
    assert_eq!(usable_sequence_span(0.0, f32::INFINITY), None);
    assert_eq!(usable_sequence_span(f32::NAN, 1.0), None);
}

/// A one-key constant transform block for `node`, posed `quarter_turns` about Gamebryo's Z.
fn posed_pair(rotations: [[f32; 4]; 2]) -> NifScene {
    use crate::types::{NiPoint3, NiQuatTransform};
    let blocks = rotations
        .into_iter()
        .map(|rotation| {
            Box::new(NiTransformInterpolator {
                transform: NiQuatTransform {
                    translation: NiPoint3 { x: 0.0, y: 0.0, z: 0.0 },
                    rotation,
                    scale: 1.0,
                },
                data_ref: crate::types::BlockRef(2),
            }) as Box<dyn crate::blocks::NiObject>
        })
        .collect::<Vec<_>>();
    // Block 2: data that keys translation only, as FNV's male walk does on both nodes.
    let data = NiTransformData {
        rotation_type: None,
        rotation_keys: Vec::new(),
        xyz_rotations: None,
        translations: KeyGroup {
            key_type: KeyType::Linear,
            keys: vec![Vec3Key {
                time: 0.0,
                value: [0.0, 1.0, 0.0],
                tangent_forward: [0.0; 3],
                tangent_backward: [0.0; 3],
                tbc: None,
            }],
        },
        scales: KeyGroup { key_type: KeyType::Linear, keys: Vec::new() },
    };
    let mut blocks = blocks;
    blocks.push(Box::new(data));
    NifScene { blocks, ..NifScene::default() }
}

fn accum_sequence(nodes: [&str; 2]) -> crate::blocks::controller::NiControllerSequence {
    use crate::types::BlockRef;
    let controlled_blocks = nodes
        .into_iter()
        .enumerate()
        .map(|(index, node)| {
            let mut cb = dummy_controlled_block();
            cb.interpolator_ref = BlockRef(index as u32);
            cb.node_name = Some(Arc::from(node));
            cb.controller_type = Some(Arc::from("NiTransformController"));
            cb
        })
        .collect();
    crate::blocks::controller::NiControllerSequence {
        name: Some(Arc::from("walk")),
        controlled_blocks,
        array_grow_by: 0,
        weight: 1.0,
        text_keys_ref: BlockRef::NULL,
        cycle_type: 0,
        frequency: 1.0,
        phase: 0.0,
        start_time: 0.0,
        stop_time: 1.0,
        manager_ref: BlockRef::NULL,
        accum_root_name: Some(Arc::from("Bip01")),
        anim_note_refs: Vec::new(),
    }
}

/// #7444 — FNV's male walk keys only translation on both accumulation nodes; the child's
/// quarter turn is the interpolator's constant rotation and must reach the clip. The root takes
/// none: its rotation is accumulation, which starts at identity.
#[test]
fn the_non_accum_child_takes_its_constant_rotation_and_the_root_does_not() {
    let half = std::f32::consts::FRAC_1_SQRT_2;
    let mut scene = posed_pair([[half, 0.0, 0.0, half]; 2]);
    scene.blocks.push(Box::new(accum_sequence(["Bip01", "Bip01 NonAccum"])));
    let clips = import_kf(&scene);
    let clip = &clips[0];
    let root = &clip.channels["Bip01"];
    assert!(root.rotation_keys.is_empty(), "the root keys no turn");
    assert!(!root.translation_keys.is_empty(), "its travel is kept");
    let child = &clip.channels["Bip01 NonAccum"];
    assert_eq!(child.rotation_keys.len(), 1);
    assert_eq!(child.scale_keys[0].value, 1.0);
    let turn = child.rotation_keys[0].value.angle_between(byroredux_core::math::Quat::IDENTITY);
    assert!((turn - std::f32::consts::FRAC_PI_2).abs() < 1.0e-4, "{turn}");
}

/// #7444 — a root rotation that never changes accumulates nothing and is dropped (FO3/FNV
/// holster clips restate the skeleton's quarter turn there); one that changes is kept.
#[test]
fn only_an_unchanging_accumulation_root_rotation_is_dropped() {
    use byroredux_core::math::Quat;
    let key = |time: f32, angle: f32| RotationKey { time, value: Quat::from_rotation_y(angle), tbc: None };
    let rotation_only = |keys: Vec<RotationKey>| TransformChannel {
        translation_keys: Vec::new(),
        translation_type: CoreKeyType::Linear,
        rotation_keys: keys,
        rotation_type: CoreKeyType::Linear,
        scale_keys: Vec::new(),
        scale_type: CoreKeyType::Linear,
        priority: 0,
    };
    let quarter = std::f32::consts::FRAC_PI_2;
    let mut channels = std::collections::HashMap::new();
    channels.insert(Arc::<str>::from("Bip01"), rotation_only(vec![key(0.0, quarter), key(1.0, quarter)]));
    drop_unchanging_root_rotation(&mut channels, "Bip01");
    assert!(channels.is_empty(), "nothing is left of a channel that held only the turn");

    channels.insert(Arc::<str>::from("Bip01"), rotation_only(vec![key(0.0, 0.0), key(1.0, 0.4)]));
    drop_unchanging_root_rotation(&mut channels, "bip01");
    assert_eq!(channels["Bip01"].rotation_keys.len(), 2);
}
