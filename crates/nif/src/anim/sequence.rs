//! Per-sequence import (`NiControllerSequence` → `AnimationClip`).
//!
//! Routes each controlled block through the right channel extractor based on
//! its interpolator type.

use super::*;
use crate::blocks::controller::{ControlledBlock, NiControllerSequence};
use crate::blocks::extra_data::{BsAnimNote, BsAnimNotes};
use crate::blocks::interpolator::{NiTextKeyExtraData, NiTransformInterpolator};
use crate::scene::NifScene;
use std::collections::HashMap;
use std::sync::Arc;

pub fn import_sequence(
    scene: &NifScene,
    seq: &NiControllerSequence,
    sampling: &mut super::bspline::BsplineSampling,
) -> AnimationClip {
    let name = seq
        .name
        .as_deref()
        .map(str::to_string)
        .unwrap_or_else(|| "unnamed".to_string());
    // #3437 — pre-10.1.0.106 content has no `stop_time`/`start_time` fields;
    // the parser substitutes nif.xml's own neutral defaults (`FLT_MAX` /
    // `FLT_MIN`), but `FLT_MIN - FLT_MAX` overflows f32 range to `-inf`.
    // Fixing the sibling `cycle_type` default (was wrongly CYCLE_LOOP=0,
    // now CYCLE_CLAMP=2, see `blocks/controller/sequence.rs`) routes this
    // clip into the `Clamp` cycle arm, which would otherwise freeze at
    // `local_time.min(-inf) = -inf` on the first tick. Every cycle arm
    // already treats a non-positive duration as "no wrap", so collapse
    // non-finite (and negative) to `0.0` here, at the origin, rather than
    // relying solely on `byroredux::anim_convert::sanitized_clip_duration`
    // downstream (#3432) to catch it.
    let duration = seq.stop_time - seq.start_time;
    let duration = if duration.is_finite() && duration > 0.0 {
        duration
    } else {
        0.0
    };
    let cycle_type = CycleType::from_u32(seq.cycle_type);
    let frequency = seq.frequency;
    let weight = seq.weight;
    let accum_root_name = seq.accum_root_name.as_deref().map(str::to_string);
    let mut channels = HashMap::new();
    let mut float_channels = Vec::new();
    let mut color_channels = Vec::new();
    let mut bool_channels = Vec::new();
    let mut texture_flip_channels = Vec::new();

    // #5486 — this sequence's span bounds every interpolator it samples:
    // a sequence with stop_time 1.0 must not pay 1e9-second B-spline
    // resampling because a shared interpolator claims it.
    sampling.seq_span = usable_sequence_span(seq.start_time, seq.stop_time);

    for cb in &seq.controlled_blocks {
        let resolved_node_name = resolve_cb_string(scene, cb, CbString::NodeName);
        let resolved_ctrl_type = resolve_cb_string(scene, cb, CbString::ControllerType);
        let Some(node_name) = resolved_node_name else {
            continue;
        };
        let controller_type = resolved_ctrl_type.as_deref().unwrap_or("");

        match controller_type {
            // NiKeyframeController is the pre-Skyrim per-bone transform
            // driver (Oblivion / FO3 / FNV KF files); it parses identically
            // to NiTransformController (blocks/mod.rs alias, #144) and the
            // embedded-animation path already aliases both (entry.rs). Mirror
            // that here so a controlled block whose type string resolves to
            // the classic name isn't silently dropped (LC-D5-03 / #1442).
            "NiTransformController" | "NiKeyframeController" => {
                if let Some(mut channel) = extract_transform_channel(scene, cb, sampling) {
                    channel.priority = cb.priority;
                    if accum_root_name.as_deref().is_some_and(|root| is_non_accum_child(&node_name, root)) {
                        take_posed_rotation(scene, cb, &mut channel);
                    }
                    channels.insert(Arc::clone(&node_name), channel);
                }
            }
            "NiMaterialColorController" => {
                if let Some(ch) = extract_color_channel(scene, cb, sampling) {
                    color_channels.push((Arc::clone(&node_name), ch));
                }
            }
            "NiAlphaController" => {
                if let Some(ch) = extract_float_channel(scene, cb, FloatTarget::Alpha, sampling) {
                    float_channels.push((Arc::clone(&node_name), ch));
                }
            }
            "NiVisController" => {
                if let Some(ch) = extract_bool_channel(scene, cb) {
                    bool_channels.push((Arc::clone(&node_name), ch));
                }
            }
            "NiTextureTransformController" => {
                if let Some(ch) = extract_texture_transform_channel(scene, cb, sampling) {
                    float_channels.push((Arc::clone(&node_name), ch));
                }
            }
            "BSEffectShaderPropertyFloatController" | "BSLightingShaderPropertyFloatController" => {
                let target = cb
                    .controller_ref
                    .index()
                    .and_then(|idx| {
                        scene.get_as::<crate::blocks::controller::BsShaderController>(idx)
                    })
                    .map(|c| float_target_from_shader_controller(c.kind))
                    .unwrap_or(FloatTarget::ShaderFloat);
                if let Some(ch) = extract_float_channel(scene, cb, target, sampling) {
                    float_channels.push((Arc::clone(&node_name), ch));
                }
            }
            // #3327 — unlike the embedded path (`entry.rs`), this KF-sequence
            // dispatch keys on `ControlledBlock.controller_type`, an
            // authored string from the NIF's own string table — it was
            // never subject to the block-dispatch RTTI erasure #3327 fixes,
            // just missing these two arms outright (SIBLING check).
            // `BSFrustumFOVController` intentionally has no arm here either,
            // same reasoning as `entry.rs`'s: no FloatTarget/consumer exists
            // for a camera-FOV animation yet.
            "BSMaterialEmittanceMultController" => {
                if let Some(ch) = extract_float_channel(scene, cb, FloatTarget::EmissiveMultiple, sampling) {
                    float_channels.push((Arc::clone(&node_name), ch));
                }
            }
            "BSRefractionStrengthController" => {
                if let Some(ch) = extract_float_channel(scene, cb, FloatTarget::RefractionStrength, sampling)
                {
                    float_channels.push((Arc::clone(&node_name), ch));
                }
            }
            "BSEffectShaderPropertyColorController" | "BSLightingShaderPropertyColorController" => {
                if let Some(ch) = extract_shader_color_channel(scene, cb, sampling) {
                    color_channels.push((Arc::clone(&node_name), ch));
                }
            }
            "NiGeomMorpherController" => {
                // Each morph target is a separate controlled_block with its
                // own interpolator. cb.controller_id identifies the target
                // by name; resolve it to an index in the NiMorphData array
                // referenced by the controller. See #262.
                let target_idx = resolve_morph_target_index(scene, cb).unwrap_or(0);
                if let Some(ch) =
                    extract_float_channel(scene, cb, FloatTarget::MorphWeight(target_idx), sampling)
                {
                    float_channels.push((Arc::clone(&node_name), ch));
                }
            }
            "NiUVController" => {
                // UV scrolling — maps to UvOffsetU/V float channels.
                // The default UV scroll is offset U (horizontal scroll).
                if let Some(ch) = extract_float_channel(scene, cb, FloatTarget::UvOffsetU, sampling) {
                    float_channels.push((Arc::clone(&node_name), ch));
                }
            }
            "NiFlipController" => {
                // Texture flipbook (#545). The KF path resolves the
                // controller block via `cb.controller_ref` so we can
                // pick up `texture_slot` + the `sources` array; the
                // float keys come from `cb.interpolator_ref`. Skip
                // silently if either ref fails to resolve.
                if let Some(ctrl_idx) = cb.controller_ref.index()
                    && let Some(ctrl) =
                        scene.get_as::<crate::blocks::controller::NiFlipController>(ctrl_idx)
                    {
                        let source_paths = resolve_flip_source_paths(scene, &ctrl.sources);
                        if source_paths.is_empty() {
                            continue;
                        }
                        let keys = extract_float_channel(scene, cb, FloatTarget::ShaderFloat, sampling)
                            .map(|ch| ch.keys)
                            .unwrap_or_default();
                        texture_flip_channels.push((
                            Arc::clone(&node_name),
                            TextureFlipChannel {
                                texture_slot: ctrl.texture_slot,
                                source_paths,
                                keys,
                            },
                        ));
                    }
            }
            _ => {
                log::debug!(
                    "Skipping unsupported controller type: '{}'",
                    controller_type
                );
            }
        }
    }

    // Import text keys from NiTextKeyExtraData if referenced.
    let mut text_keys = seq
        .text_keys_ref
        .index()
        .and_then(|idx| scene.get_as::<NiTextKeyExtraData>(idx))
        .map(|tkd| tkd.text_keys.clone())
        .unwrap_or_default();

    // Import BSAnimNote IK hints (#432). Each `BSAnimNotes` referenced by
    // `seq.anim_note_refs` holds a list of `BSAnimNote` refs; each note
    // has a time + IK kind (grab / look) + conditional payload. Serialize
    // each as a labeled text-key entry so the existing
    // `collect_text_key_events` dispatch feeds them into the ECS text-
    // event channel alongside the gameplay triggers — consumers can
    // filter on the `animnote:` prefix to pick up IK hints specifically.
    let anim_notes_before = text_keys.len();
    for notes_ref in &seq.anim_note_refs {
        let Some(notes_idx) = notes_ref.index() else {
            continue;
        };
        let Some(notes) = scene.get_as::<BsAnimNotes>(notes_idx) else {
            continue;
        };
        for note_ref in &notes.notes {
            let Some(note_idx) = note_ref.index() else {
                continue;
            };
            let Some(note) = scene.get_as::<BsAnimNote>(note_idx) else {
                continue;
            };
            text_keys.push((note.time, format_anim_note_label(note)));
        }
    }

    if !text_keys.is_empty() {
        log::debug!(
            "Imported {} text keys ({} anim-note hints) for sequence '{}'",
            text_keys.len(),
            text_keys.len() - anim_notes_before,
            name
        );
    }

    AnimationClip {
        name,
        duration,
        cycle_type,
        frequency,
        // #3097 SIBLING gap — Phase was parsed onto NiControllerSequence
        // since M21 but never carried past this function.
        phase: seq.phase,
        weight,
        accum_root_name,
        channels,
        float_channels,
        color_channels,
        bool_channels,
        texture_flip_channels,
        text_keys,
    }
}

/// Whether `node` is the accumulation root's `NonAccum` child, the node that carries what the
/// root does not accumulate.
fn is_non_accum_child(node: &str, root: &str) -> bool {
    node.eq_ignore_ascii_case(&format!("{root} NonAccum"))
}

/// A `NiTransformInterpolator` whose data keys no rotation holds its own constant rotation.
/// FO3/FNV's male walk keys only translation on both accumulation nodes and keeps the body's
/// quarter turn here. Without it the child keeps whatever turn the previous clip left, and in a
/// blend gets none at all (#7444). Taken for the `NonAccum` child only: doing the same for
/// every node is a wider change.
fn take_posed_rotation(scene: &NifScene, cb: &ControlledBlock, channel: &mut TransformChannel) {
    if !channel.rotation_keys.is_empty() {
        return;
    }
    let Some(interp) = cb
        .interpolator_ref
        .index()
        .and_then(|i| scene.get_as::<NiTransformInterpolator>(i))
    else {
        return;
    };
    channel.rotation_keys = constant_transform_channel(&interp.transform).rotation_keys;
}

/// Rotation keys this close together, in radians, are one turn: B-spline resampling of a still
/// rotation is not bit-exact.
const SAME_TURN: f32 = 1.0e-2;

/// The accumulation root's transform is what a clip accumulates, and that starts at identity:
/// Gamebryo moves the node's bind transform to its `NonAccum` child so that "the initial
/// transform on the accumulation root is identity" (Gamebryo 3.2 SDK, `NiControllerManager`).
/// A root rotation that never changes therefore accumulates nothing. FO3/FNV holster clips
/// restate the skeleton's quarter turn there; written over a settled rig it would turn the body
/// twice (#7444). A rotation that does change is kept as authored.
///
/// For standalone `.kf` sequences only. One built into a model plays on nodes whose root nothing
/// settles, so there the constant rotation is the node's pose.
pub(super) fn drop_unchanging_root_rotation(channels: &mut HashMap<Arc<str>, TransformChannel>, root: &str) {
    let Some(name) = channels.keys().find(|k| k.eq_ignore_ascii_case(root)).cloned() else {
        return;
    };
    let Some(channel) = channels.get_mut(&name) else {
        return;
    };
    let Some(first) = channel.rotation_keys.first().map(|k| k.value) else {
        return;
    };
    if channel.rotation_keys.iter().any(|k| k.value.angle_between(first) > SAME_TURN) {
        return;
    }
    channel.rotation_keys.clear();
    if channel.translation_keys.is_empty() && channel.scale_keys.is_empty() {
        channels.remove(&name);
    }
}

/// #5575 — the sequence span that may clamp B-spline sampling, or `None`
/// to leave the interpolator span alone. Only a finite, forward span
/// clamps: the pre-10.1.0.106 neutral defaults (`f32::MAX` / `f32::MIN`)
/// are each finite but differ by infinity, and an authored `stop <= start`
/// would trim every interpolator in the sequence to a point.
pub(crate) fn usable_sequence_span(start: f32, stop: f32) -> Option<(f32, f32)> {
    ((stop - start).is_finite() && stop > start).then_some((start, stop))
}
