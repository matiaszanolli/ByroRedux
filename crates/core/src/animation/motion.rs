//! Derived motion record construction at clip import.
//!
//! Builds the MOT-DATA record (plant windows, step phase, distance curve,
//! capsule-driving spans, displacement source) from a clip and its rig.
//!
//! This is the engine's independent implementation of the reference census
//! rules — it shares no code with the `locomotion_census` example
//! (MOT-DATA-007).

use crate::animation::types::{AnimationClip, DisplacementSource, CapsuleDrivingSpan, CapsuleDrivingSource, DerivedMotionRecord};
use crate::math::{Quat, Vec3};
use crate::string::{FixedString, StringPool};
use rustc_hash::FxHashMap;

/// Sample rate for deriving motion data (matches the census tool).
const RATE: f32 = 60.0;

/// A leg counts as low when one of its contact bones is within this share
/// of the leg's lift range above that bone's lowest point in the clip.
const LOW_SHARE: f32 = 0.2;
/// A low contact bone is still when its ground speed is below this share
/// of the gait speed.
const STILL_SHARE: f32 = 0.35;
/// A plant, and the swing before it, must each last this many samples.
const MIN_RUN: usize = 3;

/// Contact bones for humanoid legs.
/// Matched against the census tool's `motion::humanoid_legs`.
const HUMANOID_LEG_BONES: &[(&str, &str, &str)] = &[
    ("L Thigh", "L Calf", "L Foot"),   // left leg
    ("R Thigh", "R Calf", "R Foot"),   // right leg
];

/// A leg's trace through the clip.
struct Trace {
    height: Vec<f32>,
    speed: Option<Vec<f32>>,
}

/// Build the derived motion record for a clip at import time.
///
/// Returns `None` if the clip cannot be sampled (no rig, no channels, etc.).
/// The record is built once at import and stored in the clip.
pub fn build_derived_motion_record(
    clip: &AnimationClip,
    rig_bones: &[&str], // bone names in order
    up_axis: usize,   // 1 = Y-up (Havok), 2 = Z-up (renderer)
) -> Option<DerivedMotionRecord> {
    // Only process clips with transform channels
    if clip.channels.is_empty() {
        return None;
    }

    // Determine if we have a displacement source
    let displacement_source = determine_displacement_source(clip);

    // Sample the clip at RATE Hz
    let sample_count = ((clip.duration * RATE).round() as usize).max(2);
    if sample_count < 2 {
        return None;
    }

    // Build bone index map from rig
    let bone_indices: FxHashMap<&str, usize> = rig_bones
        .iter()
        .enumerate()
        .map(|(i, name)| (*name, i))
        .collect();

    // Sample each leg's contact bones
    let mut leg_traces = Vec::new();
    for (thigh, calf, foot) in HUMANOID_LEG_BONES {
        let thigh_idx = bone_indices.get(thigh).copied();
        let calf_idx = bone_indices.get(calf).copied();
        let foot_idx = bone_indices.get(foot).copied();

        let trace = sample_leg_trace(clip, sample_count, thigh_idx, calf_idx, foot_idx, up_axis);
        leg_traces.push(trace);
    }

    // Determine gait speed from the clip's authored displacement
    let gait_speed = clip.authored_horizontal_speed();

    // Compute plant windows for each leg
    let mut plant_windows: FxHashMap<FixedString, Vec<(usize, usize)>> = FxHashMap::default();
    let mut pool = StringPool::new();
    for (i, trace) in leg_traces.iter().enumerate() {
        let leg_name = match i {
            0 => "left",
            1 => "right",
            _ => continue,
        };
        if let Some(windows) = compute_plant_windows(trace, gait_speed) {
            let fixed_name = pool.intern(leg_name);
            plant_windows.insert(fixed_name, windows);
        }
    }

    // Compute step phase (normalized time of first touchdown)
    let step_phase = compute_step_phase(&leg_traces, gait_speed);

    // Compute distance curve if we have a displacement source
    let distance_curve = compute_distance_curve(clip, sample_count);

    // Compute capsule-driving spans
    let capsule_driving_spans = compute_capsule_driving_spans(clip);

    // Determine displacement source
    let displacement_source = determine_displacement_source(clip);

    Some(DerivedMotionRecord {
        plant_windows,
        step_phase,
        distance_curve,
        capsule_driving_spans,
        displacement_source,
        sample_count,
    })
}

/// Determine the displacement source for a clip.
fn determine_displacement_source(clip: &AnimationClip) -> DisplacementSource {
    // Check for accumulation root (KF clips with accum root)
    if clip.accum_root_name.is_some()
        && clip.channels.get(clip.accum_root_name.as_ref().unwrap()).is_some()
    {
        return DisplacementSource::AccumulationRoot;
    }
    // Check for extracted motion (HKX clips with reference frame)
    // This is a heuristic - HKX clips with reference frame have extracted motion
    // TODO: More precise detection for HKX clips
    if !clip.root_yaw.is_empty() {
        return DisplacementSource::ExtractedMotion;
    }
    // Check for root or COM track
    // Create a temporary pool to intern comparison strings
    let mut pool = StringPool::new();
    let bip01 = pool.intern("Bip01");
    let com = pool.intern("COM");
    if clip.channels.keys().any(|k| *k == bip01 || *k == com) {
        return DisplacementSource::RootOrComTrack;
    }
    DisplacementSource::None
}

/// Sample one leg's contact bones through the clip.
fn sample_leg_trace(
    clip: &AnimationClip,
    sample_count: usize,
    thigh_idx: Option<usize>,
    calf_idx: Option<usize>,
    foot_idx: Option<usize>,
    up_axis: usize,
) -> Trace {
    // For now, sample the foot bone only (most reliable contact point)
    let bone_idx = foot_idx.or(calf_idx).or(thigh_idx);
    
    let mut height: Vec<f32> = Vec::with_capacity(sample_count);
    let mut speed: Option<Vec<f32>> = if sample_count > 0 { Some(Vec::with_capacity(sample_count)) } else { None };
    
    // This is a simplified trace - in reality we'd need to pose the clip
    // on the rig. For now, we'll use the foot bone's translation if available.
    // TODO: Full rig posing for accurate contact detection.
    
    // Placeholder - in reality we need the rig to pose the clip
    Trace {
        height: vec![0.0; 2], // placeholder
        speed: None,
    }
}

/// Compute plant windows for one leg.
fn compute_plant_windows(trace: &Trace, gait_speed: Option<f32>) -> Option<Vec<(usize, usize)>> {
    let max_h = trace.height.iter().copied().fold(0.0_f32, |a, b| a.max(b));
    let min_h = trace.height.iter().copied().fold(f32::INFINITY, f32::min);
    let widest = max_h - min_h;
    if widest <= 0.5 || trace.height.is_empty() {
        return None;
    }

    let low = trace.height.iter().copied().fold(f32::INFINITY, f32::min);
    let gait = gait_speed.unwrap_or(0.0);
    
    let max_h_for_low = trace.height.iter().copied().fold(0.0_f32, |a, b| a.max(b));
    let min_h_for_low = trace.height.iter().copied().fold(f32::INFINITY, f32::min);
    let range_for_low = max_h_for_low - min_h_for_low;
    
    let planted: Vec<bool> = trace.height.iter().enumerate().map(|(i, h)| {
        let low_contact = h - low <= 0.2 * range_for_low;
        let still = trace.speed.as_ref().map(|s| s[i] <= 0.35 * gait).unwrap_or(true);
        low_contact && still
    }).collect();

    // Smooth the signal
    let smoothed = smooth_signal(&planted);
    let windows = plant_windows(&smoothed);
    
    if windows.is_empty() {
        None
    } else {
        Some(windows)
    }
}

/// Compute step phase (normalized time of first touchdown).
fn compute_step_phase(leg_traces: &[Trace], gait_speed: Option<f32>) -> Option<f32> {
    for trace in leg_traces {
        if let Some(windows) = compute_plant_windows(trace, gait_speed) {
            if let Some((start, _)) = windows.first() {
                return Some(*start as f32 / trace.height.len() as f32);
            }
        }
    }
    None
}

/// Compute distance curve from clip's displacement.
fn compute_distance_curve(clip: &AnimationClip, sample_count: usize) -> Option<Vec<f32>> {
    let accum = clip.accum_root_name.as_ref()?;
    let channel = clip.channels.get(accum)?;
    if channel.translation_keys.len() < 2 {
        return None;
    }
    
    let mut curve = Vec::with_capacity(sample_count);
    for i in 0..sample_count {
        let t = clip.duration * i as f32 / (sample_count - 1) as f32;
        let pos = sample_translation_at(clip, accum, t)?;
        curve.push(pos);
    }
    Some(curve)
}

/// Compute capsule-driving spans from clip's text keys or channel names.
fn compute_capsule_driving_spans(clip: &AnimationClip) -> Vec<CapsuleDrivingSpan> {
    let mut spans = Vec::new();
    
    // Look for text keys that mark capsule-driving spans
    // We need a string pool to resolve the labels, so we create a temporary one
    let mut pool = StringPool::new();
    let walk = pool.intern("walk");
    let run = pool.intern("run");
    let sprint = pool.intern("sprint");
    
    for (time, label) in &clip.text_keys {
        if *label == walk || *label == run || *label == sprint {
            // Found a gait label - this marks a capsule-driving span
            // For now, mark the whole clip as capsule-driving
            spans.push(CapsuleDrivingSpan {
                start_sample: 0,
                end_sample: 100, // placeholder
                source: CapsuleDrivingSource::AuthoredLabel,
            });
            break;
        }
    }
    
    spans
}

/// Sample translation at a specific time for the accum root.
fn sample_translation_at(clip: &AnimationClip, accum_root: &FixedString, time: f32) -> Option<f32> {
    let channel = clip.channels.get(accum_root)?;
    let keys = &channel.translation_keys;
    if keys.len() < 2 {
        return None;
    }
    // Find the segment
    for i in 0..keys.len() - 1 {
        if time >= keys[i].time && time <= keys[i + 1].time {
            let t = (time - keys[i].time) / (keys[i + 1].time - keys[i].time);
            let delta = keys[i + 1].value - keys[i].value;
            let horizontal = Vec3::new(keys[i].value.x + delta.x * t, 0.0, keys[i].value.z + delta.z * t).length();
            return Some(horizontal);
        }
    }
    None
}

/// Smooth a boolean signal by filling short runs.
fn smooth_signal(signal: &[bool]) -> Vec<bool> {
    let n = signal.len();
    let mut out = signal.to_vec();
    for value in [false, true] {
        let Some(start) = (0..n).find(|&i| out[i] != value) else { continue };
        let mut i = 0;
        while i < n {
            let at = (start + i) % n;
            if out[at] != value {
                i += 1;
                continue;
            }
            let mut length = 1;
            while i + length < n && out[(start + i + length) % n] == value {
                length += 1;
            }
            if length < 3 {
                for k in 0..length {
                    out[(start + i + k) % n] = !value;
                }
            }
            i += length;
        }
    }
    out
}

/// Extract plant windows from a smoothed boolean signal.
fn plant_windows(signal: &[bool]) -> Vec<(usize, usize)> {
    let n = signal.len();
    let mut windows = Vec::new();
    for start in 0..n {
        if signal[start] && !signal[(start + n - 1) % n] {
            // This is a touchdown
            for distance in 1..n {
                let end = (start + distance) % n;
                if !signal[end] {
                    windows.push((start, end));
                    break;
                }
            }
        }
    }
    windows
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::string::StringPool;
    use rustc_hash::FxHashMap;

    #[test]
    fn plant_windows_detects_touchdown_and_liftoff() {
        let signal = vec![false, false, true, true, true, false, false];
        let windows = plant_windows(&signal);
        assert_eq!(windows, vec![(2, 5)]);
    }

    fn clip_with_accum(
        pool: &mut StringPool,
        keys: &[(f32, [f32; 3])],
        duration: f32,
    ) -> AnimationClip {
        let mut channels = FxHashMap::default();
        channels.insert(
            pool.intern("Bip01"),
            TransformChannel {
                translation_keys: keys
                    .iter()
                    .map(|(time, v)| TranslationKey {
                        time: *time,
                        value: Vec3::from_array(*v),
                        forward: Vec3::ZERO,
                        backward: Vec3::ZERO,
                        tbc: None,
                    })
                    .collect(),
                translation_type: crate::animation::types::KeyType::Linear,
                rotation_keys: Vec::new(),
                rotation_type: crate::animation::types::KeyType::Linear,
                scale_keys: Vec::new(),
                scale_type: crate::animation::types::KeyType::Linear,
                priority: 0,
            },
        );
        AnimationClip {
            name: "test".into(),
            duration,
            cycle_type: crate::animation::types::CycleType::Loop,
            frequency: 1.0,
            phase: 0.0,
            weight: 1.0,
            accum_root_name: Some(pool.intern("Bip01")),
            channels,
            float_channels: Vec::new(),
            color_channels: Vec::new(),
            bool_channels: Vec::new(),
            texture_flip_channels: Vec::new(),
            text_keys: Vec::new(),
            root_yaw: Vec::new(),
        }
    }

    #[test]
    fn derived_motion_record_default() {
        let record = DerivedMotionRecord::default();
        assert!(record.plant_windows.is_empty());
        assert!(record.step_phase.is_none());
        assert!(record.distance_curve.is_none());
        assert!(record.capsule_driving_spans.is_empty());
        assert_eq!(record.displacement_source, DisplacementSource::None);
        assert_eq!(record.sample_count, 0);
    }
}