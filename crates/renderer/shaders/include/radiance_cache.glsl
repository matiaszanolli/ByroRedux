// World-space hash-grid radiance cache for bounded-path GI termination.
//
// NON-STANDALONE shader fragment. Included by triangle.frag (main pass) and
// by the update/resolve compute passes. It references `RayBudgetBuffer`
// (scene descriptor set 1, binding 11) for `cacheUpdateStride` and declares
// `RadianceCacheBuffer` at binding 12 (provisional; final slot assigned by
// docs/engine/shader-pipeline.md, RCG-CACHE-006).
//
// Clean-room written from Binder et al. (2019) and the published SHaRC
// integration description only; no RTX SDK source consulted (RCG-CACHE-003,
// Q2 decided clean-room GLSL 2026-11-19).
//
// The cache looks up at the FIRST BOUNCE HIT (not the primary surface), so
// the primary surface's own radiance is never read from the cache — that is
// the difference from SHaRC's documented "SHaRC Render" usage, which
// typically excludes the primary hit.
//
// Requirement IDs use the `RCG-` prefix (Radiance Cache and GI Coverage PRD).

#ifndef RADIANCE_CACHE_GLSL
#define RADIANCE_CACHE_GLSL

// Three LOD constants, generated into shader_constants.glsl from
// crates/renderer/src/shader_constants_data.rs (added in the same commit as
// this include; RCG-LOD-004 names them).
//
//   RADIANCE_CACHE_SCENE_SCALE    — voxel edge at level 0, world units: the
//                                   minimum voxel (RCG-LOD-004)
//   RADIANCE_CACHE_LOGARITHM_BASE — ratio of the voxel edges of consecutive
//                                   levels
//   RADIANCE_CACHE_LEVEL_BIAS     — camera distance, world units, from which the
//                                   levels climb: level k starts at
//                                   BIAS * BASE^k, and level 0 also holds
//                                   everything nearer
//
// Level selection uses camera distance alone: no screen derivative, no
// surface angle (RCG-LOD-003), resolution- and FSR-independent (RCG-LOD-005).
#ifndef RADIANCE_CACHE_SCENE_SCALE
#error "RADIANCE_CACHE_SCENE_SCALE must be defined (shader_constants.glsl)"
#endif
#ifndef RADIANCE_CACHE_LOGARITHM_BASE
#error "RADIANCE_CACHE_LOGARITHM_BASE must be defined (shader_constants.glsl)"
#endif
#ifndef RADIANCE_CACHE_LEVEL_BIAS
#error "RADIANCE_CACHE_LEVEL_BIAS must be defined (shader_constants.glsl)"
#endif

// One cache entry: 64 B stride (std430-friendly), key carried so a lookup can
// confirm a match and degrade to a miss — a full table falls back to the
// untraced share, never to wrong radiance (RCG-MEM-002).
struct RadianceCacheEntry {
    vec4  radiance;   // accumulated outgoing radiance (RGB + padding)
    vec4  normalDir;  // oct-encoded normal (xyz) + confidence (w)
    uint  key;        // hashed (level, quantized position); 0 = empty
    uint  age;        // last-resolve frame; stale when frame - age > staleFrames
    uint  pad0;
    uint  pad1;
    uvec4 pad2;       // spare, to the 64 B stride the buffer is sized for
};

// One fixed SSBO, allocated at renderer init and never resized with
// framebuffer size, render scale, FSR quality, or exterior grid radius
// (RCG-MEM-001, RCG-MEM-003, RCG-LOD-005).
//
// Bound at scene renderer's extra descriptor set (set 2, binding 0). Set 0 is
// the bindless textures, set 1 is the scene; no free binding remained in
// set 1 (bindings 0–27 are all taken). The update + resolve compute passes
// bind the same buffer at their own pipeline's set 0 binding 12.
layout(std430, set = 2, binding = 0) coherent buffer RadianceCacheBuffer {
    // Header words
    uint                cacheEntryCount;   // power of two, e.g. 2^20; fixed at init
    uint                cacheFrame;        // monotonically incremented each resolve pass
    uint                cacheLevelCount;   // number of logarithmic levels
    uint                cacheStaleFrames;  // RCG-UPD-002: eviction age limit in frames
    uint                cacheOccupancy;    // entries written this frame (RCG-DBG-003)
    uint                cacheEvictions;    // entries evicted this frame (RCG-DBG-003)
    RadianceCacheEntry  entries[];         // cacheEntryCount entries, 64 B each
} radianceCache;

// ── Quantization ──────────────────────────────────────────────────────
// Quantize a world position to the level's voxel grid. Voxel size grows
// logarithmically with level so the screen-space size of one voxel stays
// within the band Phase 1 publishes (RCG-LOD-001).
ivec3 radianceCacheQuantize(vec3 worldPos, uint level) {
    float voxelSize = float(RADIANCE_CACHE_SCENE_SCALE) *
                      pow(float(RADIANCE_CACHE_LOGARITHM_BASE), float(level));
    return ivec3(floor(worldPos / voxelSize));
}

// ── Hash ──────────────────────────────────────────────────────────────
// Hash (level, quantized position) -> full 32-bit key.
// The slot index is (key & (entryCount - 1)). The entry stores the full key
// so a lookup can confirm a match and degrade to a miss on collision
// (RCG-MEM-002). Slot 0 is valid when the full key hashes to 0.
//
// #8096 — the old combine had a weak multiplier and no final avalanche, so
// distinct voxels often shared a full key (~18 % of a 120×34×120 room's
// surface voxels at three origins). Each component now gets a PCG-style
// shift-xor-multiply avalanche mix, chained so every input bit can flip any
// key bit; the same corpus then shows essentially no duplicates, so a shared
// key is a genuine near-impossibility and the lookup still degrades to a miss.
uint radianceCacheMix(uint v) {
    uint state = v * 747796405u + 2891336453u;
    uint word = (((state >> ((state >> 28u) + 4u)) ^ state) * 277803737u);
    return (word >> 22u) ^ word;
}

uint radianceCacheHash(uint level, ivec3 qpos) {
    uint h = radianceCacheMix(uint(level));
    h = radianceCacheMix(h ^ radianceCacheMix(uint(qpos.x)));
    h = radianceCacheMix(h ^ radianceCacheMix(uint(qpos.y)));
    h = radianceCacheMix(h ^ radianceCacheMix(uint(qpos.z)));
    return h;                                   // full 32-bit key
}

// ── Level selection ───────────────────────────────────────────────────
// Select the cache level for a surface point from camera distance alone.
// Signature: (position, camera position, level parameters) — no derivative,
// no angle, so a grazing wall and a face-on surface at the same distance map
// to the same level (RCG-LOD-003). Independent of render resolution and FSR
// (RCG-LOD-005).
//
// A logarithmic series (RCG-LOD-001): level = floor(log_BASE(dist / BIAS)),
// never below 0. Level k's voxel edge is SCENE_SCALE * BASE^k, so from BIAS
// outward the ratio of voxel edge to distance stays in
// (SCENE_SCALE / (BIAS * BASE), SCENE_SCALE / BIAS], a band one BASE wide
// (0.0125 to 0.05 with 17.5, 4 and 350). Nearer than BIAS the minimum voxel
// holds and the ratio rises above the band (RCG-LOD-004).
uint radianceCacheLevel(vec3 worldPos, vec3 cameraPos) {
    float dist = distance(worldPos, cameraPos);
    float levelF = log(max(dist / float(RADIANCE_CACHE_LEVEL_BIAS), 1.0)) /
                   log(float(RADIANCE_CACHE_LOGARITHM_BASE));
    return min(uint(floor(levelF)), radianceCache.cacheLevelCount - 1u);
}

// ── Query ─────────────────────────────────────────────────────────────
// Called by the main pass at the first bounce hit (not at the primary
// surface). Returns true if a resolved entry matches this point (hit),
// false on miss; outRadiance is only meaningful on a hit (RCG-CACHE-001).
bool radianceCacheQuery(vec3 worldPos, vec3 cameraPos, out vec4 outRadiance) {
    uint level = radianceCacheLevel(worldPos, cameraPos);
    ivec3 qpos = radianceCacheQuantize(worldPos, level);
    uint fullKey = radianceCacheHash(level, qpos);
    uint slot = fullKey & (radianceCache.cacheEntryCount - 1u);
    RadianceCacheEntry entry = radianceCache.entries[slot];
    if (entry.key == fullKey && entry.key != 0u) {
        outRadiance = entry.radiance;
        return true;
    }
    return false;
}

// ── Update entry points ───────────────────────────────────────────────
// Called by the update pass after tracing an update path from a sparse
// surface point. `radiance` is pathHitRadiance at the hit including emission
// (RCG-CACHE-002); the contract test pins that the update shader calls
// pathHitRadiance with the same arguments the main pass's path walk passes.
void radianceCacheUpdateHit(vec3 worldPos, vec3 cameraPos, vec4 radiance) {
    uint level = radianceCacheLevel(worldPos, cameraPos);
    ivec3 qpos = radianceCacheQuantize(worldPos, level);
    uint fullKey = radianceCacheHash(level, qpos);
    uint slot = fullKey & (radianceCache.cacheEntryCount - 1u);
    // One voxel owns a slot per frame (pad1, reset by resolve): a second voxel
    // hashing here would leave its key beside the other's radiance (#8100).
    uint owner = atomicCompSwap(radianceCache.entries[slot].pad1, 0u, fullKey);
    if (owner != 0u && owner != fullKey) return;
    radianceCache.entries[slot].radiance = radiance;
    radianceCache.entries[slot].key = fullKey;
    radianceCache.entries[slot].age = radianceCache.cacheFrame;
}

void radianceCacheUpdateMiss(vec3 worldPos, vec3 cameraPos) {
    // Miss: keep any existing entry, refresh its age so a recently-touched
    // voxel is not evicted while the update fraction is sparse (RCG-UPD-002).
    uint level = radianceCacheLevel(worldPos, cameraPos);
    ivec3 qpos = radianceCacheQuantize(worldPos, level);
    uint fullKey = radianceCacheHash(level, qpos);
    uint slot = fullKey & (radianceCache.cacheEntryCount - 1u);
    if (radianceCache.entries[slot].key == fullKey) {
        radianceCache.entries[slot].age = radianceCache.cacheFrame;
    }
}

// ── Resolve ───────────────────────────────────────────────────────────
// Called once per frame by the resolve compute pass, after the update pass
// and before the main pass samples resolved radiance. Iterates the whole
// table: accumulate this frame's writes (capped history), age untouched
// entries, evict entries whose age exceeds cacheStaleFrames, and recompute
// occupancy/evictions (RCG-UPD-002). Implemented as a compute dispatch, not
// inline here, so this is a reserved entry-point name.
void radianceCacheResolve() {
    // Resolve is a full-table compute pass; see docs/engine/radiance-cache.md
    // §8 for the accumulate/evict contract:
    //   if entry written this frame: accumulate (capped history), age = cacheFrame
    //   else: age++
    //   if cacheFrame - age > cacheStaleFrames: evict (key = 0)
}

#endif // RADIANCE_CACHE_GLSL
