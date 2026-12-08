# #7871 — CONC-2026-12-07-D1-01: The radiance cache telemetry readback is not on the all-slots-wait rider list

Labels: low, renderer, sync, bug

**Source**: `docs/audits/AUDIT_CONCURRENCY_2026-12-07.md` · audited at `325a9f05f` · filed against `656a3d804`
**Check at filing**: The files named under Location are unchanged since the audit; the finding was not re-derived at filing.

- **Severity**: LOW
- **Dimension**: Vulkan Queue & AS Sync
- **Location**: `crates/renderer/src/vulkan/radiance_cache.rs` (`telemetry_buffer`, `record_telemetry_readback`, `collect_telemetry`); `crates/renderer/src/vulkan/sync.rs` (rider block and `frames_in_flight_contract_names_every_dependent_resource`)
- **History**: NEW (same class as closed #4852, #4988, #5265)
- **Description**: `RadianceCachePipeline` has one 8-byte host readback buffer for both frame slots, while its pending flag is per slot (`telemetry_pending: [bool; MAX_FRAMES_IN_FLIGHT]`). Each frame records a copy into that buffer, and the CPU reads it at the start of a later frame. This is safe only because the top-of-frame wait covers all slots. Rider 17 names the cache SSBO but not this buffer, and the list is what a person narrowing the wait (#5365) must work through.
- **Evidence**: the field is `telemetry_buffer: Option<GpuBuffer>`, not a per-slot array. `collect_telemetry(frame)` is documented "Harvest the prior use of `frame` after its fence has signalled", but with one buffer it reads whatever the last submitted frame wrote, which is the other slot's frame. A search of `sync.rs` for `telemetry` finds nothing.
- **Trigger Conditions**: none today. Only after the wait is narrowed to `in_flight[frame]`.
- **Impact**: none today. After a narrowing, the `gi.cache` occupancy and eviction counters could be read while the previous frame's copy is writing them. These are debug counters only.
- **Related**: #5365; REN-2026-12-07-D2-02 and PERF-2026-12-07-D5-01 concern the same pass for other reasons.
- **Suggested Fix**: make the readback per slot (two 8-byte buffers, or one 16-byte buffer indexed by `frame`), which matches the pending flags and the doc comment and needs no rider. Otherwise extend rider 17 and the test's resource table to name it.
- **Verification Path**: `cargo test -p byroredux-renderer` for the rider table. No GPU capture is needed for the documentation form of the fix.

## Completeness Checks
- [ ] **SIBLING**: Same pattern checked in related files
- [ ] **UNSAFE**: If the fix adds `unsafe`, a safety comment states the upheld invariant
- [ ] **DROP**: If Vulkan objects change, the Drop impl is still reverse-order correct
- [ ] **TESTS**: A regression test (or the repaired gate) pins this specific fix

## Related findings from this suite
- PERF-2026-12-07-D5-01: #7849
- REN-2026-12-07-D2-02: #7893
