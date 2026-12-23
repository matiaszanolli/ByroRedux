# #8085: TD7-2026-12-23-02: The radiance-cache buffer header is a positional six-word array with a bare `src_offset(16)`, and no test ties it to the two shader declarations

Labels: low, renderer, shaders, test-gap, bug, tech-debt

From `docs/audits/AUDIT_TECH_DEBT_2026-12-23.md` (audit HEAD 77087f049; checked again at origin/main 77087f049 before filing: no commit has landed since the audit, so every finding is as audited).

- **Severity**: LOW
- **Dimension**: 7 Magic numbers
- **Location**: `crates/renderer/src/vulkan/radiance_cache.rs:46-49,562-569,611`; header blocks at `crates/renderer/shaders/include/radiance_cache.glsl:69-77` and `crates/renderer/shaders/radiance_cache_resolve.comp:24-33`
- **Status**: NEW
- **Age**: `src_offset(16)` from 2894e6b34 (2026-12-07); the header layout from the cache's introduction
- **Effort**: small
- **Description**: Two shader files each declare `RadianceCacheBuffer` as six `uint` header words (`cacheEntryCount, cacheFrame, cacheLevelCount, cacheStaleFrames, cacheOccupancy, cacheEvictions`) followed by `entries[]`. The host mirrors that three ways: `CACHE_HEADER_WORDS = 6` with `write_header`'s positional `[u32; 6]` (field order only in a comment), `CACHE_ENTRIES_OFFSET = (6 * 4).next_multiple_of(16)` (host-only `assert_eq!(…, 32)`), and the telemetry readback `.src_offset(16) // cacheOccupancy at word 4` with `TELEMETRY_SLOT_BYTES = 8`. #7893's `radiance_cache_entry_glsl_is_the_host_stride` (`shader_contract_tests.rs:8757`) parses and pins `struct RadianceCacheEntry` in both shaders, but nothing parses the header block.
- **Evidence**: `grep -rn "RadianceCacheBuffer\|CACHE_HEADER_WORDS" crates/renderer/src` finds no test that reads the header fields. `src_offset(16)` is the only place `4 * 4` is spelled.
- **Impact**: Adding or reordering one header word in a shader (a new counter is the likely edit, the telemetry fields were added this way) shifts `entries[]` and the occupancy/eviction offsets. The host then writes the header and reads telemetry from the old offsets, and the entry array starts at the wrong place for one of the three passes. There is no failing test, and no validation error, since set 2 is not reflected (the #7893 doc says so).
- **Suggested Fix**: Extend the #7893 test: parse the scalar fields of `RadianceCacheBuffer` before `entries[]` in both shader copies, assert the count equals `CACHE_HEADER_WORDS`, the names match the order in `write_header`'s doc, and `cacheOccupancy` is word 4. Replace `src_offset(16)` with a named `CACHE_OCCUPANCY_OFFSET` (`4 * 4`) that the test also checks.

## Completeness Checks
- [ ] **SIBLING**: Same pattern checked in related files
- [ ] **TESTS**: A regression test pins this specific fix
