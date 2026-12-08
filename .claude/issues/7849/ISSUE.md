# #7849 — PERF-2026-12-07-D5-01: the radiance cache scaffold runs every frame and cannot produce a hit after session frame 5

Labels: medium, performance, renderer, shaders, bug

**Source**: `docs/audits/AUDIT_PERFORMANCE_2026-12-07.md` · audited at `325a9f05f` · filed against `656a3d804`
**Check at filing**: The files named under Location are unchanged since the audit; the finding was not re-derived at filing.

- **Severity**: MEDIUM
- **Dimension**: GPU Pipeline
- **Location**: `crates/renderer/src/vulkan/context/draw.rs:205-221` (unconditional `rc.dispatch`), `crates/renderer/shaders/radiance_cache_update.comp`, `crates/renderer/shaders/radiance_cache_resolve.comp`, `crates/renderer/shaders/triangle.frag:5156-5165`, `crates/renderer/src/vulkan/radiance_cache.rs` (`stale_frames: u32 = 4` in `write_header`)
- **Description**: The update pass runs one invocation per render pixel and writes a test pattern with `age = 0`. The resolve pass then reads all 2^20 entries. A written entry gets `age = 1`, and as soon as `cacheFrame - 1 > 4` it is evicted in the same frame, before the main pass reads it. From then on every `radianceCacheQuery` misses. Interiors, exteriors and ray tier 0 all pay the two dispatches. Pixels that trace GI also pay the lookup and an `atomicAdd` on the host-visible ray budget buffer that is not gated on the telemetry flag.
- **Evidence**: update shader `radianceCache.entries[slot].age = 0;`; resolve shader `uint newAge = e.age + 1u; ... if (radianceCache.cacheFrame - newAge > radianceCache.cacheStaleFrames) { radianceCache.entries[base + i].key = 0u;`. No gate surrounds the call in `draw.rs`.
- **Impact**: Fixed GPU work and memory traffic on every frame with no benefit, growing with render resolution (0.9 M invocations at 1280x720, 3.7 M at 2560x1440). Cost **unmeasured**: `cache_update_ms` and `cache_resolve_ms` exist, and one bench line would settle it. It is a candidate contributor to any HEAD delta taken after `65abea8bd`; the live record predates it.
- **Related**: #7069 / #7072. The renderer audit running in this suite records the same scaffold's correctness defects (its D2-02) and the stale `memory-budget.md` row; publish should merge the two.
- **Suggested Fix**: Skip both dispatches and the fragment lookup until the traced update pass lands, behind one flag. Gate the two counters on `rtLodTelemetryEnabled`.

## Completeness Checks
- [ ] **SIBLING**: Same pattern checked in related files
- [ ] **UNSAFE**: If the fix adds `unsafe`, a safety comment states the upheld invariant
- [ ] **DROP**: If Vulkan objects change, the Drop impl is still reverse-order correct
- [ ] **TESTS**: A regression test (or the repaired gate) pins this specific fix
