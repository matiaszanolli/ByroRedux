//! Realtime radiance cache — Rust mirror of `shaders/include/radiance_cache.glsl`.
//!
//! Pins the GLSL↔Rust contract for the hash-grid radiance cache's level
//! selection, quantization, and hash so the CPU-side unit tests and the
//! shader stay in step (RCG-CACHE-004). Every function here mirrors its GLSL
//! counterpart exactly; the unit tests assert agreement on a fixed corpus of
//! positions and document the properties the GLSL must also satisfy.
//!
//! The three LOD constants live in `shader_constants_data.rs`, from which the
//! generated `shader_constants.glsl` is written; this module re-exports them so
//! the mirror and the shader cannot hold different values (#7926).

pub use crate::shader_constants::{
    RADIANCE_CACHE_HISTORY_CAP, RADIANCE_CACHE_LEVEL_BIAS, RADIANCE_CACHE_LOGARITHM_BASE,
    RADIANCE_CACHE_SCENE_SCALE, RADIANCE_CACHE_STALE_FRAMES,
};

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
// Mirrors `radianceCacheHash` in radiance_cache.glsl. Returns the full 32-bit key.
// The caller masks with (entry_count - 1) to get the slot index. The entry stores
// the full key so a lookup can confirm a match and degrade to a miss on collision
// (RCG-MEM-002). Slot 0 is valid when the full key hashes to 0.
//
// #8096 — each component is run through a PCG-style shift-xor-multiply avalanche
// mix, chained so every input bit can flip any key bit. The old combine had a
// weak multiplier and no final avalanche: distinct voxels often shared a full
// key (~18 % of a 120×34×120 room's surface voxels), so the lookup hit and
// resolve folded unrelated voxels into one running average.
fn radiance_cache_mix(v: u32) -> u32 {
    let state = v.wrapping_mul(747796405u32).wrapping_add(2891336453u32);
    let word = (state >> ((state >> 28u32) + 4u32) ^ state).wrapping_mul(277803737u32);
    (word >> 22u32) ^ word
}

pub fn radiance_cache_hash(level: u32, qpos: [i32; 3]) -> u32 {
    let mut h = radiance_cache_mix(level);
    h = radiance_cache_mix(h ^ radiance_cache_mix(qpos[0] as u32));
    h = radiance_cache_mix(h ^ radiance_cache_mix(qpos[1] as u32));
    h = radiance_cache_mix(h ^ radiance_cache_mix(qpos[2] as u32));
    h  // full 32-bit key
}

// ── Level selection ───────────────────────────────────────────────────
// Mirrors `radianceCacheLevel` in radiance_cache.glsl. Level selection uses
// camera distance alone: no screen derivative, no surface angle (RCG-LOD-003),
// resolution- and FSR-independent (RCG-LOD-005). `level_count` is the runtime
// `cacheLevelCount` and bounds the result. A logarithmic series: level =
// floor(log_BASE(dist / BIAS)), never below 0 (RCG-LOD-001, -004).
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
    let level_f = (dist / RADIANCE_CACHE_LEVEL_BIAS).max(1.0).ln() / RADIANCE_CACHE_LOGARITHM_BASE.ln();
    (level_f.floor() as u32).min(level_count.saturating_sub(1))
}

// ── Level band (RCG-LOD-001) ──────────────────────────────────────────
/// Edge of one voxel at `level`, world units: what `radianceCacheQuantize` divides by.
pub fn radiance_cache_voxel_edge(level: u32) -> f32 {
    RADIANCE_CACHE_SCENE_SCALE * RADIANCE_CACHE_LOGARITHM_BASE.powf(level as f32)
}

/// (smallest, largest) of voxel edge ÷ camera distance over `samples` log-spaced distances in
/// `[near, far]`. At a fixed field of view and resolution a voxel's size on screen is proportional to
/// this ratio, so RCG-LOD-001's "stays within the band across the whole range" is the spread of the
/// two numbers; one level of a logarithmic series spans a factor of the level ratio at most.
pub fn voxel_edge_per_distance_band(near: f32, far: f32, level_count: u32, samples: u32) -> (f32, f32) {
    let mut band = (f32::INFINITY, 0.0f32);
    for i in 0..=samples {
        let t = i as f64 / samples as f64;
        let distance = (near as f64 * (far as f64 / near as f64).powf(t)) as f32;
        let level = radiance_cache_level([distance, 0.0, 0.0], [0.0; 3], level_count);
        let ratio = radiance_cache_voxel_edge(level) / distance;
        band = (band.0.min(ratio), band.1.max(ratio));
    }
    band
}

// ── Resolve ───────────────────────────────────────────────────────────
// Mirrors the per-entry body of `radiance_cache_resolve.comp` (RCG-UPD-002).
//
// `radianceCacheUpdateHit` overwrites `radiance` with the raw sample and sets
// `key` and `age = cacheFrame`, after claiming `pad1` with its key; it writes nothing else. The resolved running
// average therefore lives in the fields the update pass never touches:
// `normal_dir[0..3]` is the average, `normal_dir[3]` the number of samples
// folded into it (at most `RADIANCE_CACHE_HISTORY_CAP`), and `pad0` the key
// the average belongs to.

/// One cache entry as the shaders lay it out (`RadianceCacheEntry`).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct CacheEntry {
    pub radiance: [f32; 4],
    pub normal_dir: [f32; 4],
    pub key: u32,
    pub age: u32,
    pub pad0: u32,
    pub pad1: u32,
    /// Spare, to the 64 B stride; nothing reads or writes it.
    pub pad2: [u32; 4],
}

/// What a resolve left of an entry; the shader counts these into
/// `cacheOccupancy` and `cacheEvictions`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ResolveOutcome {
    /// An empty slot: nothing to fold and nothing to evict.
    Empty,
    /// The entry survives (written this frame, or not stale yet).
    Live,
    /// The entry was cleared.
    Evicted,
}

/// What `radianceCacheUpdateHit` does to a slot: claim it for this frame, then
/// write the raw sample, the key and the frame. Returns false, writing nothing,
/// when another voxel already holds the claim.
pub fn update_hit(entry: &mut CacheEntry, key: u32, radiance: [f32; 4], frame: u32) -> bool {
    if entry.pad1 != 0 && entry.pad1 != key {
        return false;
    }
    entry.pad1 = key;
    entry.radiance = radiance;
    entry.key = key;
    entry.age = frame;
    true
}

fn is_finite_rgb(v: [f32; 4]) -> bool {
    v[..3].iter().all(|c| c.is_finite())
}

/// Fold one entry for the frame `frame`, as `radiance_cache_resolve.comp` does
/// per invocation. `stale_frames` is the header's `cacheStaleFrames`.
pub fn resolve_entry(entry: &mut CacheEntry, frame: u32, stale_frames: u32) -> ResolveOutcome {
    if entry.key == 0 {
        return ResolveOutcome::Empty;
    }
    let own_history = entry.pad0 == entry.key && entry.normal_dir[3] >= 1.0;
    let mut live = true;
    entry.pad1 = 0;
    if entry.age == frame {
        let sample = entry.radiance;
        if is_finite_rgb(sample) {
            let mut count = 1u32;
            let mut resolved = [sample[0], sample[1], sample[2]];
            if own_history {
                count = (entry.normal_dir[3] as u32 + 1).min(RADIANCE_CACHE_HISTORY_CAP);
                for c in 0..3 {
                    resolved[c] = entry.normal_dir[c]
                        + (sample[c] - entry.normal_dir[c]) / count as f32;
                }
            }
            entry.radiance = [resolved[0], resolved[1], resolved[2], 1.0];
            entry.normal_dir = [resolved[0], resolved[1], resolved[2], count as f32];
            entry.pad0 = entry.key;
        } else if own_history {
            // Keep what the voxel had; the bad sample is dropped.
            entry.radiance = [
                entry.normal_dir[0],
                entry.normal_dir[1],
                entry.normal_dir[2],
                1.0,
            ];
        } else {
            live = false;
        }
    } else if frame.wrapping_sub(entry.age) > stale_frames {
        live = false;
    }
    if live {
        ResolveOutcome::Live
    } else {
        *entry = CacheEntry::default();
        ResolveOutcome::Evicted
    }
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
                let h1 = radiance_cache_hash(level, qpos);
                let h2 = radiance_cache_hash(level, qpos);
                assert_eq!(
                    h1, h2,
                    "hash must be deterministic for {world_pos:?} at level {level}"
                );
                // Full key can be any u32; slot is (key & (ENTRY_COUNT - 1))
                let slot1 = h1 & (ENTRY_COUNT - 1);
                let slot2 = h2 & (ENTRY_COUNT - 1);
                assert!(
                    slot1 < ENTRY_COUNT && slot2 < ENTRY_COUNT,
                    "slot must be within entry count {ENTRY_COUNT}"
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
        let h0 = radiance_cache_hash(0, q0);
        let h1 = radiance_cache_hash(1, q1);
        assert_ne!(h0, h1, "different levels must hash to different full keys");
        // Also verify different slots after masking
        assert_ne!(h0 & (ENTRY_COUNT - 1), h1 & (ENTRY_COUNT - 1), "different levels must hash to different slots");
    }

    /// #8096 — distinct surface voxels must not share a full 32-bit key: a
    // shared key makes `radianceCacheQuery` hit the wrong entry and resolve
    // folds both voxels into one running average (RCG-MEM-002). Count
    // duplicate full keys over surface-voxel corpora (voxel coordinates, as
    // the audit's re-implementation measured). The old combine gave ~18 % of
    // the 120×34×120 room's surface voxels sharing a key; the avalanche mix
    // leaves essentially none.
    #[test]
    fn no_duplicate_keys_over_surface_voxel_corpus() {
        const LEVEL_COUNT: u32 = 8;
        let corpora = [
            (
                [120i32, 34, 120],
                &[[0i32, 0, 0], [4096, -8192, 12345], [-30000, 777, -5]] as &[[i32; 3]],
            ),
            ([40i32, 17, 40], &[[0i32, 0, 0]] as &[[i32; 3]]),
        ];
        for ([dx, dy, dz], origins) in corpora {
            for origin in origins.iter().copied() {
                for level in 0..LEVEL_COUNT {
                    let mut seen = std::collections::HashSet::new();
                    let mut total = 0u64;
                    let mut dups = 0u64;
                    for x in 0..dx {
                        for y in 0..dy {
                            for z in 0..dz {
                                if x == 0 || x == dx - 1 || y == 0 || y == dy - 1 || z == 0 || z == dz - 1
                                {
                                    let qpos = [origin[0] + x, origin[1] + y, origin[2] + z];
                                    let key = radiance_cache_hash(level, qpos);
                                    if !seen.insert(key) {
                                        dups += 1;
                                    }
                                    total += 1;
                                }
                            }
                        }
                    }
                    let share = dups as f64 / total as f64 * 100.0;
                    assert!(
                        share < 0.05,
                        "[{dx}, {dy}, {dz}] origin {origin:?} level {level}: {dups} duplicate keys \
                         of {total} surface voxels ({share:.3}%)"
                    );
                }
            }
        }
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
    // ── Level band (RCG-LOD-001) ──────────────────────────────────────

    /// RCG-LOD-001, published 2026-12-17: from the bias (350 BU, 5 m) out to the 400,000 BU far plane a
    /// voxel's edge is 0.0125 to 0.05 of its distance from the camera, a band one level ratio wide. The scheme it
    /// replaced held 2.6 to 6,630 over 5 to 400,000 BU (docs/audits/RCG_phase1_cache_measurements_2026-12-17.md).
    /// The far plane sits in level 5 of the eight, so the top-level clamp never decides the band.
    #[test]
    fn the_voxel_to_distance_band_holds_from_the_bias_to_the_far_plane() {
        let (low, high) =
            voxel_edge_per_distance_band(RADIANCE_CACHE_LEVEL_BIAS, 400_000.0, LEVEL_COUNT, 200_000);
        assert!(low >= 0.0125 * 0.999, "smallest edge / distance {low} is under the band");
        assert!(high <= 0.05 * 1.001, "largest edge / distance {high} is over the band");
        assert!(low < 0.01255 && high > 0.04995, "the series uses the whole band: {low} to {high}");
        assert_eq!(radiance_cache_level([400_000.0, 0.0, 0.0], [0.0; 3], LEVEL_COUNT), 5);
    }

    /// RCG-LOD-004: the minimum voxel is stated and bounded. Level 0, the 17.5 BU (25 cm) voxel, holds every point
    /// out to the bias times the level ratio, 1,400 BU, so nearer than the bias the ratio rises above the band:
    /// 3.5 at the 5 BU near plane.
    #[test]
    fn the_minimum_voxel_is_level_zero_inside_the_bias() {
        assert_eq!(radiance_cache_voxel_edge(0), 17.5);
        for d in [0.0, 5.0, 40.0, RADIANCE_CACHE_LEVEL_BIAS, 1390.0] {
            assert_eq!(radiance_cache_level([d, 0.0, 0.0], [0.0; 3], LEVEL_COUNT), 0, "distance {d}");
        }
        assert_eq!(radiance_cache_level([1410.0, 0.0, 0.0], [0.0; 3], LEVEL_COUNT), 1);
        let (_, high) = voxel_edge_per_distance_band(5.0, 5.0, LEVEL_COUNT, 1);
        assert!((high - 3.5).abs() < 1e-4, "edge / distance at the near plane: {high}");
    }

    /// The three constants move together: the band's upper ratio is `scale / bias` and its width is `base`.
    /// Changing one alone would change the published band, so this fails until the band is republished.
    #[test]
    fn the_level_constants_agree_with_the_published_band() {
        assert!((RADIANCE_CACHE_SCENE_SCALE / RADIANCE_CACHE_LEVEL_BIAS - 0.05).abs() < 1e-6);
        assert_eq!(RADIANCE_CACHE_LOGARITHM_BASE, 4.0);
        const { assert!(LEVEL_COUNT >= 6, "the far plane needs level 5, so six levels") };
    }

    // ── Resolve (RCG-UPD-002) ─────────────────────────────────────────

    const KEY: u32 = 0xC0FF_EE01;
    const STALE: u32 = RADIANCE_CACHE_STALE_FRAMES;

    /// One frame as the passes run it: the update pass writes `sample` under
    /// `key` (or nothing), then resolve folds the entry.
    fn frame(
        entry: &mut CacheEntry,
        frame: u32,
        written: Option<(u32, [f32; 3])>,
    ) -> ResolveOutcome {
        if let Some((key, rgb)) = written {
            update_hit(entry, key, [rgb[0], rgb[1], rgb[2], 1.0], frame);
        }
        resolve_entry(entry, frame, STALE)
    }

    fn rgb(entry: &CacheEntry) -> [f32; 3] {
        [entry.radiance[0], entry.radiance[1], entry.radiance[2]]
    }

    /// #8100: one voxel owns a slot per frame, so a colliding voxel cannot pair
    /// its key with the other's radiance; resolve releases the claim.
    #[test]
    fn a_second_voxel_cannot_write_a_claimed_slot_until_resolve() {
        let mut e = CacheEntry::default();
        assert!(update_hit(&mut e, KEY, [1.0; 4], 1));
        assert!(!update_hit(&mut e, KEY ^ 1, [2.0; 4], 1));
        assert_eq!((e.key, e.radiance), (KEY, [1.0; 4]));
        assert!(update_hit(&mut e, KEY, [3.0; 4], 1), "same voxel: last writer still wins");
        assert_eq!(e.radiance, [3.0; 4]);
        resolve_entry(&mut e, 1, STALE);
        assert!(update_hit(&mut e, KEY ^ 1, [2.0; 4], 2));
    }

    #[test]
    fn the_first_sample_becomes_the_resolved_value() {
        let mut e = CacheEntry::default();
        assert_eq!(frame(&mut e, 1, Some((KEY, [0.2, 0.4, 0.8]))), ResolveOutcome::Live);
        assert_eq!(rgb(&e), [0.2, 0.4, 0.8]);
        assert_eq!(e.normal_dir[3], 1.0, "one sample folded");
        assert_eq!(e.pad0, KEY, "the average records the key it belongs to");
    }

    #[test]
    fn below_the_cap_the_average_is_the_arithmetic_mean() {
        let mut e = CacheEntry::default();
        let samples = [1.0f32, 3.0, 2.0, 6.0];
        assert!(samples.len() as u32 <= RADIANCE_CACHE_HISTORY_CAP);
        for (i, s) in samples.iter().enumerate() {
            frame(&mut e, i as u32 + 1, Some((KEY, [*s, *s, *s])));
        }
        let mean = samples.iter().sum::<f32>() / samples.len() as f32;
        assert!((e.radiance[0] - mean).abs() < 1e-5, "{} vs mean {mean}", e.radiance[0]);
        assert_eq!(e.normal_dir[3], samples.len() as f32);
    }

    #[test]
    fn the_history_is_capped_so_a_step_is_followed() {
        // A voxel resolved to `a` for far longer than the cap, then lit to `b`:
        // each frame closes 1/cap of the remaining gap, never less, and the
        // value never overshoots.
        let (a, b) = (1.0f32, 5.0f32);
        let mut e = CacheEntry::default();
        let mut f = 0;
        for _ in 0..RADIANCE_CACHE_HISTORY_CAP * 4 {
            f += 1;
            frame(&mut e, f, Some((KEY, [a, a, a])));
        }
        assert_eq!(e.normal_dir[3], RADIANCE_CACHE_HISTORY_CAP as f32, "count stops at the cap");
        let keep = 1.0 - 1.0 / RADIANCE_CACHE_HISTORY_CAP as f32;
        let mut prev = e.radiance[0];
        for k in 1..=40 {
            f += 1;
            frame(&mut e, f, Some((KEY, [b, b, b])));
            let expect = b - (b - a) * keep.powi(k);
            assert!((e.radiance[0] - expect).abs() < 1e-3, "frame {k}: {} vs {expect}", e.radiance[0]);
            assert!(e.radiance[0] > prev && e.radiance[0] < b, "monotone, no overshoot");
            prev = e.radiance[0];
        }
    }

    #[test]
    fn a_different_key_drops_the_old_average() {
        // Two voxels share a slot: the update pass overwrites the key, so the
        // average of the first must not leak into the second.
        let mut e = CacheEntry::default();
        for f in 1..=5 {
            frame(&mut e, f, Some((KEY, [9.0, 9.0, 9.0])));
        }
        frame(&mut e, 6, Some((KEY ^ 0x10, [1.0, 1.0, 1.0])));
        assert_eq!(rgb(&e), [1.0, 1.0, 1.0]);
        assert_eq!(e.normal_dir[3], 1.0);
        assert_eq!(e.pad0, KEY ^ 0x10);
    }

    #[test]
    fn an_untouched_entry_keeps_its_resolved_value_until_it_is_stale() {
        let mut e = CacheEntry::default();
        frame(&mut e, 10, Some((KEY, [0.5, 0.5, 0.5])));
        let resolved = e.radiance;
        for f in 11..=10 + STALE {
            assert_eq!(frame(&mut e, f, None), ResolveOutcome::Live, "frame {f}");
            assert_eq!(e.radiance, resolved, "an unwritten entry is not disturbed");
        }
        assert_eq!(frame(&mut e, 10 + STALE + 1, None), ResolveOutcome::Evicted);
        assert_eq!(e, CacheEntry::default(), "an evicted slot is empty again");
    }

    #[test]
    fn a_rewrite_before_the_limit_keeps_the_entry_and_its_history() {
        let mut e = CacheEntry::default();
        frame(&mut e, 1, Some((KEY, [2.0, 2.0, 2.0])));
        for f in 2..=STALE {
            frame(&mut e, f, None);
        }
        frame(&mut e, STALE + 1, Some((KEY, [4.0, 4.0, 4.0])));
        assert_eq!(e.normal_dir[3], 2.0, "the second sample joined the first");
        assert!((e.radiance[0] - 3.0).abs() < 1e-6);
    }

    #[test]
    fn a_non_finite_sample_never_enters_the_average() {
        let mut e = CacheEntry::default();
        frame(&mut e, 1, Some((KEY, [2.0, 2.0, 2.0])));
        frame(&mut e, 2, Some((KEY, [f32::NAN, 1.0, 1.0])));
        assert_eq!(rgb(&e), [2.0, 2.0, 2.0], "the average survives a NaN sample");
        assert_eq!(e.normal_dir[3], 1.0, "and the bad sample is not counted");
        frame(&mut e, 3, Some((KEY, [f32::INFINITY, 1.0, 1.0])));
        assert_eq!(rgb(&e), [2.0, 2.0, 2.0]);

        // With nothing to fall back on the claim is dropped, not kept as NaN.
        let mut fresh = CacheEntry::default();
        assert_eq!(
            frame(&mut fresh, 1, Some((KEY, [f32::NAN, 0.0, 0.0]))),
            ResolveOutcome::Evicted
        );
        assert_eq!(fresh, CacheEntry::default());
    }

    #[test]
    fn an_empty_slot_is_left_alone() {
        let mut e = CacheEntry::default();
        assert_eq!(resolve_entry(&mut e, 99, STALE), ResolveOutcome::Empty);
        assert_eq!(e, CacheEntry::default());
    }

    /// The knobs the shader reads are the Rust constants, not copies of them.
    #[test]
    fn the_resolve_shader_reads_the_named_constants() {
        let shader = include_str!("../shaders/radiance_cache_resolve.comp");
        assert!(shader.contains("RADIANCE_CACHE_HISTORY_CAP"));
        assert!(
            shader.contains("radianceCache.cacheStaleFrames"),
            "the stale limit arrives through the header word"
        );
        let header = include_str!("../shaders/include/shader_constants.glsl");
        assert!(header.contains(&format!(
            "#define RADIANCE_CACHE_HISTORY_CAP {RADIANCE_CACHE_HISTORY_CAP}u"
        )));
        assert!(header.contains(&format!(
            "#define RADIANCE_CACHE_STALE_FRAMES {RADIANCE_CACHE_STALE_FRAMES}u"
        )));
        const { assert!(RADIANCE_CACHE_HISTORY_CAP >= 2, "a cap of 1 keeps no history") };
    }
}
