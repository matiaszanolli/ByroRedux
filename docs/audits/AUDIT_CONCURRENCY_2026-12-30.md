# Concurrency and synchronization audit — 2026-12-30

**HEAD**: 286d4574f · **Baseline**: [AUDIT_CONCURRENCY_2026-12-07.md](AUDIT_CONCURRENCY_2026-12-07.md) (325a9f05f, 618 commits) · **Audited**: Dimensions 1–7 · **Unchanged since baseline (skimmed)**: none

**Two confirmed findings.** One HIGH lock inversion accounts for ten failures with the detector enabled. One LOW test gap leaves the second parallel physics operation unchecked. The current newcomer registration code releases its guards before both parallel operations. A separate GPU hypothesis needs a capture and is excluded from the count.

Engine paths in the findings are relative to `byroredux/src/` unless prefixed by a workspace directory.

## Confirmed findings

### CONC-2026-12-30-D3-01: Equipment wear takes Inventory and ItemInstancePool in reverse save/load order

- **Severity**: HIGH
- **Dimension**: ECS Lock Ordering
- **Location**: `byroredux/src/item_condition.rs:54-82`, `byroredux/src/save_io/live_load.rs:1338-1354`
- **Status**: NEW
- **Description**: The stack split added in `770f3c99a` takes an inventory write guard at line 55 and holds a mutable stack reference while taking the item pool write guard at line 61. Load capture holds the pool while querying inventories at line 1342. The process-wide detector rejects whichever order it sees second.
- **Trigger Conditions**: In a single detector-enabled process, wear a held weapon and capture resident item instances. The call order may be reversed. The tests can run serially.
- **Evidence**: `fire_player_gun` (`combat/input.rs:142`) → `wear_equipped_weapon` → `change_row_condition` → `set_row_condition` (`item_condition.rs:134,95,61`). Each test below passed alone. Together the load test panicked at `crates/core/src/ecs/lock_tracker.rs:516` through `save_io/live_load.rs:1342`. Pairing the wear test instead with `unload_captures_do_not_invert_production_lock_orders`, which records pool first at `cell_loader/reference_state.rs:2031-2032`, moved the panic to `item_condition.rs:61`. See `d3-isolate-{39,78,118}.log` and `d3-iwr_firing_a_weapon_wears_its_condition.log`.
- **Impact**: This breaks the detector lane. Field repair and armor wear also use this setter. No live hang was observed. Combat input runs exclusively (`boot/schedule/update/combat/combat_input.rs:13-15`) and reload requires `&mut World` (`save_io/live_load.rs:688-691`), so the reproduced paths do not demonstrate simultaneous blocking.
- **Related**: #8157 introduced the split. #7817 covers the load path. #6561 fixed the same order in a different caller. `crafting.rs:874-887` still copies rows before reading the pool.
- **Suggested Fix**: Take the pool guard before the inventory guard for the entire split so the copy and the instance stay consistent. Pin both operations in a single detector test.
- **Confidence**: High for the inversion and test failures.

```sh
BYRO_LOCK_ORDER_CHECK=1 RUST_BACKTRACE=1 cargo test -p byroredux --bin byroredux -- \
  --test-threads=1 iwr_firing_a_weapon_wears_its_condition \
  an_actor_with_no_saved_inventory_row_keeps_a_live_instance_after_the_pool_swap
```

### CONC-2026-12-30-D5-01: The newcomer lock test skips the parallel shape build

- **Severity**: LOW
- **Dimension**: RwLock Patterns (Resource↔Storage, Physics)
- **Location**: `crates/physics/src/sync.rs:1042-1075,3037-3077`
- **Status**: Regression of #4997 (partial test coverage)
- **Description**: At the baseline, the single Rayon map converted shapes. After `70251a454` the first map computes keys and the second builds missing shapes. The test `register_newcomers_parallel_section_holds_no_world_guard` still locates only the first iterator, collect and physics write.
- **Evidence**: Replaying the guard's bounds on production text gives lines 1043–1048 and the write at 1051. The guard checks neither the closure at 1069–1071 nor whether the lookup guard ends before it. See `d5-boundaries.log`. The test passes in both physics runs.
- **Trigger Conditions**: On a batch with a cache miss, a future ECS acquisition in the shape builder or a longer-lived cache lookup guard could cross the second parallel operation without failing this test.
- **Impact**: A regression in coverage only. The lookup scope closes at line 1060. The insertion guard is acquired at 1073, after the second collect. No ECS guard spans either map today.
- **Related**: #7720, #4997
- **Suggested Fix**: Check both parallel sections and the end of the intervening write scope. Keep a guard against adding a third unchecked section.
- **Confidence**: High. The source ranges are disjoint.

## GPU hypothesis outside the finding count

| ID | Dimension | Status | Potential severity |
|---|---|---|---|
| CONC-2026-12-30-D2-H1 | Compute → AS → Fragment Chains | HYPOTHESIS — needs validation-layer or RenderDoc confirmation | HIGH if confirmed |

**Same-voxel samples can pass the same slot claim.** With a valid TLAS, GI enabled, nonzero stride and ray budget, two update invocations from different screen blocks can trace paths that end in the same voxel (`crates/renderer/shaders/radiance_cache_update.comp:71-112`). The timing window is a single dispatch before resolve resets the claim. The question is whether two writes with different RGB values can overlap in the same payload.

**Evidence**: In `crates/renderer/shaders/include/radiance_cache.glsl:158-169`, `atomicCompSwap` changes the slot's claim from zero to the voxel key. The first writer sees zero. A second writer for that key sees the key. Both pass `if (owner != 0u && owner != fullKey) return;`. Disassembly of the checked-in update shader shows the atomic, two comparisons, a logical AND and three plain stores to radiance, key and age (`d2-update-claim.spvasm:5-31`). The later barrier orders resolve after update. It provides no ordering between these invocations within the update. See the [Khronos Vulkan memory model](https://docs.vulkan.org/spec/latest/appendices/memorymodel.html).

**Impact and confidence**: A mixed sample could affect indirect lighting. The equal-key branch is confirmed in source and SPIR-V. Concurrent hits and a damaged payload remain unobserved. The [cache design](../engine/radiance-cache.md) (lines 231–235) allows multiple same-voxel samples. The sequential CPU test at `crates/renderer/src/radiance_cache.rs:469-477` verifies last-writer behavior. The [earlier ordering experiment](RCG_phase1_order_experiment_2026-12-17.md#ruled-out-or-not-needed) does not establish a torn write. The different-key exclusion from #8100 (`f38c59782`) is intact.

**Verification Path**: Capture the cache update before resolve. Look for a validation write-after-write signal for that slot or two invocation traces reaching the same slot with distinct values and a readback inconsistent with either complete sample. Neither the tests nor the validation runs below produced that evidence. Defer a change pending confirmation.

## Scope and verification

All dimensions ran serially. I used graph results to follow callers, checked the working source and diffs, and examined paths outside the listed scopes when a call crossed them. The first numeric column counts path-limited commits from `git log --since=2026-12-07`, which includes the baseline day. The second uses the exact baseline commit range. Paths overlap across rows. Guard totals below refer to individual runs and also overlap.

| Dimension | Since date | After baseline | Net files | Checks and disposition |
|---|---:|---:|---:|---|
| D1 Queue and acceleration structures | 12 | 12 | 8 | 203 passed. No new finding. |
| D2 Compute and fragment dependencies | 37 | 36 | 17 | 217 passed. The one ignored sky-filter test passed separately on the GPU. D2-H1 remains unconfirmed. |
| D3 ECS lock order | 85 | 81 | 51 | Ten detector failures share D3-01. Scripting passed 1,664 with 58 ignored. |
| D4 Scheduler access | 40 | 38 | 18 | 60 passed. No conflicting declared pair. |
| D5 Resource and physics guards | 27 | 27 | 10 | 44 sync tests passed. All 298 physics tests passed under the detector, including the incomplete D5-01 test. |
| D6 GPU lifetime | 26 | 25 | 13 | 64 passed. No additional lifetime finding. |
| D7 Worker threads | 32 | 28 | 18 | 203 passed under the detector, 18 ignored. No new finding. |

### Detector and controls

Rust 1.100.0, repository `target/`, two build jobs and four test threads except the serial reproducer. The initial sandbox runs also hit local socket bind denials. After allowing loopback for the fixtures, the following results remained with `BYRO_LOCK_ORDER_CHECK=1`.

| Command | Passed | Failed | Ignored |
|---|---:|---:|---:|
| `cargo test -p byroredux` | 4,914 | 10 | 201 |
| `cargo test --workspace --no-fail-fast` | 14,844 | 13 | 633 |

The binary failures comprised three reference-state, five crafting and two save/load tests. All ten reported the same cycle at `d3-workspace-host.log:5316-5361`. Running the pair above without the detector passed both tests. The workspace also reported a stale documentation link to the former material merge file in `crates/sfmaterial/src/lib.rs:130` and two AVM2 assertions in `crates/ui/src/avm2_host/path_helpers.rs:794,819`. No lock failure was reported for those three.

### Runtime observations

Runs were serialized on the suite GPU lock under Xvfb on a GeForce RTX 4070 Ti. The game runs used the suite data lock and vanilla New Vegas assets. The three release runs used the existing `target/release/byroredux`, `BYRO_VALIDATION=1` and `--rt-test-lod-telemetry`. The logs confirm synchronization validation and device selection. The release executable's exact source revision was not independently verified.

| Log in `/tmp/audit/concurrency/` | Scene and bench frames | TLAS emitted / eligible | Observed |
|---|---|---:|---|
| `d1-validation.log` | Default, 5 | 4 / 4 | RT integrity passed |
| `d1-saloon.log` | GSProspectorSaloonInterior, 12 | 803 / 803 | RT integrity passed, skinning and BLAS refit active |
| `d2-exterior.log` | WastelandNV grid 0,0 radius 1, 12 | 1,272 / 1,272 | RT integrity passed, cache update and resolve, terrain patch BLAS, groundcover, sky and TAA active |
| `d3-saloon.log` | Same interior, debug, 5 | 803 / 803 | RT integrity passed, detector enabled, no lock cycle observed |

The isolated sky-filter test used the same renderer test executable as the D2 run, invoked directly under the GPU lock after Cargo waited for the shared build directory (`d2-device-direct.log`). It verifies filter output.

No `SYNC-HAZARD` or `VUID-` messages appeared in those logs. The exterior run reported invalid physics solves and recovered 18 then 31 bodies. The log supplies no link to lock ordering. The runs did not cover active local-grid simulation, BA2 promotions, a live resize or submission failures. No RenderDoc capture, GPU-assisted validation or exhaustive interleaving test was performed.

### Guard review by dimension

Renderer paths below are relative to `crates/renderer/src/vulkan/`. Engine paths are relative to `byroredux/src/`.

1. **Queue and AS.** `context/init.rs:149-155` aliases the queue mutex for matching families. `context/draw.rs:472-565,650-658` holds queue guards through submission and present, signals the acquired image's semaphore and handles a failed submit. `context/sync_and_acquire_frame.rs:83-114,172` still waits for all slots before cache and screenshot harvest. This is a dependency of the current readbacks (#5365). The static and skinned builds serialize scratch reuse. `context/skinned_blas_refit.rs:813-818` and `acceleration/tlas.rs:248-255` cover input reads. The one-time submit and readback paths retain potentially live allocations on uncertain completion.
2. **Compute and fragment dependencies.** `context/dispatch_skin_and_cluster.rs:275-278,335-337,431-435` carries the skin and TLAS dependencies to their consumers. `radiance_cache.rs:459-553,604-642` orders the header, update, resolve, slot copy and later reads. A draw error exits at `app_frame.rs:891-894`, limiting the retry concern about counters advancing at record time. Checked the shadow filter and post-processing sequence at `context/post_passes.rs:406-470,540-549`, including bloom, exposure and TAA. The renderer audit owns the separate ReSTIR flag defect (REN-2026-12-30-D2-01).
3. **ECS lock order.** The detector led beyond the path list to the equipment setter. Before `770f3c99a` it copied the row and ended the inventory read before touching the pool. `save_io/live_load.rs:841` still captures instances before replacing the pool. A second firing fixture also reaches the setter at `combat/weapon_handling.rs:518` (`d3-reload.log`). Gait, transitions, reservations and memory-report collection release or copy inputs before the next phase. The catalog sync at `extensions/systems.rs:325-362` holds a resolver read into publication in a Late exclusive system. No reverse writer was traced.
4. **Scheduler.** `boot/registries.rs:27-49` retains the three hard assertions. The eight parallel registrations in `boot/schedule/mod.rs:1235-1267` leave six pairs to check in Late. Camera, reverb and metrics write separate types and the logger reads. Physics has no parallel peer. Checked the PrePhysics sequence through the second propagation and the VATS hit handoff. The combat source table at `boot/schedule/mod.rs:999-1009` omits the weapon-handling helper. Exclusive declarations and source scans alone cannot establish nested guard order.
5. **Physics.** `crates/physics/src/sync.rs:1247-1263,1285-1346,1431-1432` separates registration from handle writes and gathers owned kinematic targets before locking physics. `cell_loader/unload.rs:334,642-660,1022-1052` handles pending registrations and copies victims before removing bodies, then despawns. The unload test failure belongs to D3-01.
6. **GPU lifetime.** `context/teardown.rs:275-385,466-467` waits for idle, takes egui and destroys upscaler device objects before the allocator cleanup. Skin slots precede compute destruction (88, 161), upscaler allocations follow device objects (216), and exposure precedes allocator unwrap (210). `acceleration/mod.rs:544` includes terrain BLAS cleanup. The resize layout and failed-submit guards passed, including the SSAO retirement arm at `context/resize.rs:519-550`. These source checks cannot verify fallback contents. REN-2026-12-30-D4-01, REN-2026-12-30-D5-01 and REN-2026-12-30-D12-01 in the [renderer report](AUDIT_RENDERER_2026-12-30.md) cover AO fallback, cleanup lint and hair telemetry respectively.
7. **Workers.** The new `archetype_idle` kind runs one build at a time on an archive snapshot. `asset_provider/archetype_idle.rs:253-308` and `app_step.rs:1323-1334,1646` apply completed jobs on the owner before submitting more. The pool releases its lock before callbacks and queued closure drops (`worker_pool/mod.rs:691-707,743-758`). `streaming/mod.rs:884-899` cancels before sender drop and timed join. `cell_loader/load_order.rs:1018-1048,1270-1314` releases references before sharing the index and folds joined walks in input order. The render joins use read guards. The added water work reads cells and the noise fill splits disjoint mutable chunks. Archive concurrency, cache publication, texture generations, movie shutdown, decode failure and command drain guards passed. Main-thread Kira calls do hold the audio resource (`crates/audio/src/system.rs:43-54,498-513`). I found no ECS guard crossing into stream decoders. Windows reads and the ignored real-data and scale fixtures remain unverified.

## Reconciliation

Checked the shared 208-issue snapshot, prior reports, closed GitHub issues and suite IDs. SAVE-2026-12-30-D5-01 on parked-item restoration concerns instance ownership. D3-01 reproduces through wear and resident capture without restoring a parked item. The reference-state, crafting and save/load failures count as one inversion. The physics test gap is independent.

Per-dimension notes, first steps, exact path histories, tests, controls and bench logs remain in `/tmp/audit/concurrency/`. No issues were created. The optional publication command for the two confirmed CPU findings is `/audit-publish docs/audits/AUDIT_CONCURRENCY_2026-12-30.md` with domain `concurrency`. Exclude D2-H1.
