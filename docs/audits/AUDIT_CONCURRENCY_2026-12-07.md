# Concurrency Audit — 2026-12-07

**HEAD**: 325a9f05f · **Baseline**: `AUDIT_CONCURRENCY_2026-11-23.md` (876874834, 908 commits) · **Audited**: Dimensions 1-7 · **Unchanged since baseline (skimmed)**: none

## Summary

| Severity | Count |
|---|---|
| CRITICAL | 0 |
| HIGH | 0 |
| MEDIUM | 0 |
| LOW | 1 |

These counts cover this report only. The ECS audit of the same run found
three lock defects that also fall under Dimension 3, and they are not
repeated here:

- **ECS-D1-01** (CRITICAL): re-entrant `QuestStageState` lock in the `IsEssential()` fragment guard.
- **ECS-D1-02** (HIGH): `SpeechTarget::bind` takes `Children` against the settled order.
- **ECS-D1-03** (LOW): the Skyrim item menu takes `ActorValueNames` before `ActorValues`.

Beyond those, this pass found no lock-order cycle, no deadlock path in the
new engine worker pool, no parallel system with an under-declared access, and
no Vulkan synchronization defect visible from source.

The seven findings of the baseline report (#7360-#7366) each have a fix
commit in the range.

## What was run

| Check | Result |
|---|---|
| Lock-order lane, `byroredux-core --features inspect` (run by the ECS audit, `BYRO_LOCK_ORDER_CHECK=1`; read from its log) | 1078 passed, 0 failed |
| Lock-order lane, `byroredux-scripting` (same source) | 1616 passed, 0 failed |
| Lock-order lane, `byroredux` bin, includes the scheduler declaration tests (same source) | 4688 passed, 0 failed, 185 ignored |
| `BYRO_LOCK_ORDER_CHECK=1 cargo test -p byroredux-physics --lib -- sync water` (this audit) | 89 passed, 0 failed |

Green lanes do not reach the paths behind ECS-D1-01..03, so they are not
evidence that those orders are safe.

**Limit on Dimensions 1, 2 and 6**: these are source reads. The engine was not
run, so there is no `BYRO_VALIDATION` capture behind any statement about GPU
synchronization.

## Findings

### CONC-2026-12-07-D1-01: The radiance cache telemetry readback is not on the all-slots-wait rider list

- **Severity**: LOW
- **Dimension**: Vulkan Queue & AS Sync
- **Location**: `crates/renderer/src/vulkan/radiance_cache.rs` (`telemetry_buffer`, `record_telemetry_readback`, `collect_telemetry`); `crates/renderer/src/vulkan/sync.rs` (rider block and `frames_in_flight_contract_names_every_dependent_resource`)
- **Status**: NEW (same class as closed #4852, #4988, #5265)
- **Description**: `RadianceCachePipeline` has one 8-byte host readback buffer for both frame slots, while its pending flag is per slot (`telemetry_pending: [bool; MAX_FRAMES_IN_FLIGHT]`). Each frame records a copy into that buffer, and the CPU reads it at the start of a later frame. This is safe only because the top-of-frame wait covers all slots. Rider 17 names the cache SSBO but not this buffer, and the list is what a person narrowing the wait (#5365) must work through.
- **Evidence**: the field is `telemetry_buffer: Option<GpuBuffer>`, not a per-slot array. `collect_telemetry(frame)` is documented "Harvest the prior use of `frame` after its fence has signalled", but with one buffer it reads whatever the last submitted frame wrote, which is the other slot's frame. A search of `sync.rs` for `telemetry` finds nothing.
- **Trigger Conditions**: none today. Only after the wait is narrowed to `in_flight[frame]`.
- **Impact**: none today. After a narrowing, the `gi.cache` occupancy and eviction counters could be read while the previous frame's copy is writing them. These are debug counters only.
- **Related**: #5365; REN-2026-12-07-D2-02 and PERF-2026-12-07-D5-01 concern the same pass for other reasons.
- **Suggested Fix**: make the readback per slot (two 8-byte buffers, or one 16-byte buffer indexed by `frame`), which matches the pending flags and the doc comment and needs no rider. Otherwise extend rider 17 and the test's resource table to name it.
- **Verification Path**: `cargo test -p byroredux-renderer` for the rider table. No GPU capture is needed for the documentation form of the fix.

## Dimension coverage

| Dim | Subject | Result |
|---|---|---|
| 1 | Vulkan queue and AS sync | CONC-2026-12-07-D1-01 |
| 2 | Compute → AS → fragment chains | No finding (source read) |
| 3 | ECS lock ordering | No finding beyond ECS-D1-01..03 |
| 4 | Scheduler access declarations | No finding |
| 5 | RwLock patterns | No finding |
| 6 | Resource lifecycle | No finding (source read) |
| 7 | Worker threads | No finding |

### Checked and found sound

- **Terrain patch**: the BLAS and tile-copy latches from #7360, #7361 and #7373 settle only after submit.
- **Bone palette (#7675)**: the bound-bone copy regions are disjoint, and the world-copy latch is promoted or discarded after the submit outcome is known.
- **Radiance cache barriers**: header update, update pass, resolve pass and readback are each separated, `draw.rs` adds the compute to fragment edge after the dispatch, and teardown destroys the pipeline.
- **Texture slot reuse (#7724)**: a request refused while a stale read is still held is cleared when that read lands, and descriptor writes keep the #2715 fence-confirmed-idle gate.
- **Extension host**: the slot guard is dropped before the host mutex is taken, and the death-commit path does not re-enter the host mutex.
- **Physics**: unload and diagnostic reads (#7474) no longer overlap other guards.
- **Engine worker pool**: job callbacks run with no pool lock held, panics are caught, queued closures are dropped outside the lock before the join, and no kind has a cap of zero.
- **Pool users**: texture prefetch, NIF pre-parse, CDB indexing, tree growth, texture streaming, legacy mask and terrain height were read for lock order and for waits on jobs that cannot run. None found. Each per-frame apply site is reached.
- **Render collection**: both `rayon::join` branches only read the world.
- **Memory report**: takes one lock at a time.
- **Thread spawns**: no production spawn site outside the list the skill gives.

### Considered, not filed

- **`bind_inverses_persistent`** is also a single buffer that the rider list does not name (rider 12 names only its staging buffer). A frame can copy into it while an earlier frame's `skin_palette.comp` reads it only if the wait is narrowed, and by reading, that write-after-read would still get an execution dependency from the radiance cache's compute to transfer entry barrier in the earlier frame. Worth adding to the list when #5365 is taken up.
- **`ActorTimeOverrides`**: the Early parallel player controller sees the value one frame late, the same shape as the pinned `VatsState` lag.
- **Worker pool `State::pick`**: starvation of a job larger than its class budget is possible on paper. It was not traced to a producer that submits one.
- **Abandoned stream coordinator**: its jobs stay queued in the shared pool until they run. They hold no lock.

## Next step

`/audit-publish docs/audits/AUDIT_CONCURRENCY_2026-12-07.md` (label `sync` for the GPU finding).
