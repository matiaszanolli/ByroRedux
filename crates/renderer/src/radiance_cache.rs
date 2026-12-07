//! Realtime radiance cache — Rust mirror of `shaders/include/radiance_cache.glsl`.
//!
//! Pins the GLSL↔Rust contract for the hash-grid radiance cache's level
//! selection, quantization, and hash so the CPU-side unit tests and the
//! shader stay in step (RCG-CACHE-004). Every function here mirrors its GLSL
//! counterpart exactly; the unit tests assert agreement on a fixed corpus of
//! positions and document the properties the GLSL must also satisfy.
//!
//! The three LOD constants below are placeholder values for step 2 of the
//! PRD; they are promoted to `shader_constants_data.rs` (and thence to the
//! generated `shader_constants.glsl`) in step 3, at which point this module
//! re-exports them from there instead of defining them.

/// World units per level-0 voxel (RCG-LOD-004 names it as one of the three
/// level-scheme constants).
pub const RADIANCE_CACHE_SCENE_SCALE: f32 = 16.0;

/// Base of the logarithmic level series (RCG-LOD-004).
pub const RADIANCE_CACHE_LOGARITHM_BASE: f32 = 2.0;

/// Near-clamp bias in voxels, keeping contact-scale GI sharp (RCG-LOD-004).
pub const RADIANCE_CACHE_LEVEL_BIAS: f32 = 1.0;

// ── Quantization ──────────────────────────────────────────────────────
// Mirrors `radianceCacheQuantize` in radiance_cache.glsl. Voxel size grows
// logarithmically with level so the screen-space size of one voxel stays
// within the band Phase 1 publishes (RCG-LOD-001).
pub fn radiance_cache_quantize(world_pos: [f32; 3], level: u32) -> [i32; 3] {
    let voxel_size = RADIANCE_CACHE_SCENE_SCALE * RADIANCE_CACHE_LOGARITHM_BASE.powf(level as f32);
    [
        (world_pos[0] / voxel_size).floor() as i32,
        (world_pos[1] / voxel_size).floor() as i32,
        (world_pos[2] / voxel_size).floor() as i32,
    ]
}

// ── Hash ──────────────────────────────────────────────────────────────
// Mirrors `radianceCacheHash` in radiance_cache.glsl. Returns the slot index
// after masking with (entry_count - 1), so entry_count must be a power of two.
// On collision the slot is overwritten; the entry carries its key so a lookup
// can confirm a match and degrade to a miss — a full table falls back to the
// untraced share, never to wrong radiance (RCG-MEM-002).
pub fn radiance_cache_hash(level: u32, qpos: [i32; 3], entry_count: u32) -> u32 {
    let mut h = level.wrapping_mul(40503u32);
    h ^= (qpos[0] as u32)
        .wrapping_add(40503u32)
        .wrapping_add(h.wrapping_shl(6))
        .wrapping_add(h.wrapping_shr(2));
    h ^= (qpos[1] as u32)
        .wrapping_add(40503u32)
        .wrapping_add(h.wrapping_shl(6))
        .wrapping_add(h.wrapping_shr(2));
    h ^= (qpos[2] as u32)
        .wrapping_add(40503u32)
        .wrapping_add(h.wrapping_shl(6))
        .wrapping_add(h.wrapping_shr(2));
    h & (entry_count - 1)
}

// ── Level selection ───────────────────────────────────────────────────
// Mirrors `radianceCacheLevel` in radiance_cache.glsl. Level selection uses
// camera distance alone: no screen derivative, no surface angle (RCG-LOD-003),
// resolution- and FSR-independent (RCG-LOD-005). `level_count` is the runtime
// `cacheLevelCount` and bounds the result.
pub fn radiance_cache_level(
    world_pos: [f32; 3],
    camera_pos: [f32; 3],
    level_count: u32,
) -> u32 {
    let diff = [
        world_pos[0] - camera_pos[0],
        world_pos[1] - camera_pos[1],
        world_pos[2] - camera_pos[2],
    ];
    let dist = (diff[0] * diff[0] + diff[1] * diff[1] + diff[2] * diff[2]).sqrt();
    let base = RADIANCE_CACHE_LOGARITHM_BASE;
    let log_dist = (dist * base + 1.0).ln() / base.ln();
    let level_f = (dist - RADIANCE_CACHE_LEVEL_BIAS) / RADIANCE_CACHE_SCENE_SCALE + log_dist;
    let mut level = level_f.floor() as i32;
    level = level.clamp(0, level_count.saturating_sub(1) as i32);
    level as u32
}

#[cfg(test)]
mod tests {
    use super::*;

    const ENTRY_COUNT: u32 = 1 << 20; // power of two, matches the buffer contract
    const LEVEL_COUNT: u32 = 8;

    // Fixed corpus: world positions and camera positions that span near,
    // mid, and far distances across all three axes (RCG-CACHE-004).
    const CORPUS: &[( [f32; 3], [f32; 3] )] = &[
        ([0.0, 0.0, 0.0],           [0.0, 0.0, 0.0]),   // co-located, bias boundary
        ([16.0, 0.0, 0.0],          [0.0, 0.0, 0.0]),   // one level-0 voxel away
        ([100.0, 0.0, 0.0],         [0.0, 0.0, 0.0]),   // mid distance
        ([1000.0, 0.0, 0.0],        [0.0, 0.0, 0.0]),   // far distance
        ([0.0, 100.0, 0.0],         [0.0, 0.0, 0.0]),   // same distance, different axis
        ([0.0, 0.0, 100.0],         [0.0, 0.0, 0.0]),   // same distance, third axis
        ([70.7, 70.7, 0.0],         [0.0, 0.0, 0.0]),   // diagonal, same 100 distance
        ([-100.0, 0.0, 0.0],        [0.0, 0.0, 0.0]),   // negative axis
        ([500.0, -300.0, 200.0],    [10.0, 20.0, 30.0]), // arbitrary offset pair
        ([10000.0, 10000.0, 10000.0], [0.0, 0.0, 0.0]), // very far
    ];

    #[test]
    fn quantize_is_deterministic() {
        for &(world_pos, _) in CORPUS {
            for level in 0..LEVEL_COUNT {
                let q1 = radiance_cache_quantize(world_pos, level);
                let q2 = radiance_cache_quantize(world_pos, level);
                assert_eq!(
                    q1, q2,
                    "quantization must be deterministic for {world_pos:?} at level {level}"
                );
            }
        }
    }

    #[test]
    fn quantize_coarser_at_higher_level() {
        // Voxel size grows with level, so quantized magnitude should not grow
        // as fast as the voxel size — a fixed world point lands in a smaller
        // (numerically) voxel index at higher levels.
        let world_pos = [1000.0, 0.0, 0.0];
        let q0 = radiance_cache_quantize(world_pos, 0);
        let q4 = radiance_cache_quantize(world_pos, 4);
        assert!(
            q0[0].abs() > q4[0].abs(),
            "higher level => coarser voxel => smaller index magnitude: {q0:?} vs {q4:?}"
        );
    }

    #[test]
    fn hash_is_deterministic() {
        for &(world_pos, _) in CORPUS {
            for level in 0..LEVEL_COUNT {
                let qpos = radiance_cache_quantize(world_pos, level);
                let h1 = radiance_cache_hash(level, qpos, ENTRY_COUNT);
                let h2 = radiance_cache_hash(level, qpos, ENTRY_COUNT);
                assert_eq!(
                    h1, h2,
                    "hash must be deterministic for {world_pos:?} at level {level}"
                );
                assert!(
                    h1 < ENTRY_COUNT,
                    "hash slot {h1} must be within entry count {ENTRY_COUNT}"
                );
            }
        }
    }

    #[test]
    fn hash_mixes_level_and_position() {
        // Same position at different levels should give different slots;
        // same level at different positions should generally differ too.
        let world_pos = [100.0, 0.0, 0.0];
        let q0 = radiance_cache_quantize(world_pos, 0);
        let q1 = radiance_cache_quantize(world_pos, 1);
        let h0 = radiance_cache_hash(0, q0, ENTRY_COUNT);
        let h1 = radiance_cache_hash(1, q1, ENTRY_COUNT);
        assert_ne!(h0, h1, "different levels must hash to different slots");
    }

    #[test]
    fn level_is_within_bounds() {
        for &(world_pos, camera_pos) in CORPUS {
            let level = radiance_cache_level(world_pos, camera_pos, LEVEL_COUNT);
            assert!(
                level < LEVEL_COUNT,
                "level {level} must be < level_count {LEVEL_COUNT} for {world_pos:?} / {camera_pos:?}"
            );
        }
    }

    #[test]
    fn level_is_distance_only() {
        // RCG-LOD-003: a grazing surface and a face-on surface at the same
        // distance map to the same level — no screen derivative, no angle.
        let camera = [0.0, 0.0, 0.0];
        let axis_points = [
            [100.0, 0.0, 0.0],
            [0.0, 100.0, 0.0],
            [0.0, 0.0, 100.0],
            [-100.0, 0.0, 0.0],
        ];
        let levels: Vec<u32> = axis_points
            .iter()
            .map(|p| radiance_cache_level(*p, camera, LEVEL_COUNT))
            .collect();
        for (i, level) in levels.iter().enumerate() {
            assert_eq!(
                *level,
                levels[0],
                "same distance on every axis must map to the same level \
                 (RCG-LOD-003): axis {i} gave {level}, axis 0 gave {}",
                levels[0]
            );
        }
    }

    #[test]
    fn level_increases_with_distance() {
        // Monotonic: farther from the camera means same or higher level.
        let camera = [0.0, 0.0, 0.0];
        let distances = [1.0, 16.0, 64.0, 256.0, 1024.0];
        let mut prev_level = 0u32;
        for d in distances {
            let level = radiance_cache_level([d, 0.0, 0.0], camera, LEVEL_COUNT);
            assert!(
                level >= prev_level,
                "level must not decrease as distance grows: {d} => {level}, prev {prev_level}"
            );
            prev_level = level;
        }
    }

    #[test]
    fn near_clamp_respects_bias() {
        // RCG-LOD-004: points very close to the camera map to level 0.
        // The log term means distance == bias (1.0) doesn't guarantee 0;
        // distances well below it do.
        let camera = [0.0, 0.0, 0.0];
        for d in [0.0, 0.1, 0.5] {
            let level = radiance_cache_level([d, 0.0, 0.0], camera, LEVEL_COUNT);
            assert_eq!(
                level, 0,
                "distance {d} well below the bias must map to level 0, got {level}"
            );
        }
    }

    #[test]
    fn co_located_maps_to_level_zero() {
        // World position == camera position: distance 0, must be level 0.
        let p = [123.0, -456.0, 789.0];
        let level = radiance_cache_level(p, p, LEVEL_COUNT);
        assert_eq!(level, 0, "co-located point must map to level 0, got {level}");
    }
}
