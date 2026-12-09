# #7961: PERF-2026-12-09-D1-01: the once-a-second ownership sampler walks every physics collider on the frame thread

**Labels**: low,performance,physics,bug
**Report**: docs/audits/AUDIT_PERFORMANCE_2026-12-09.md

From `docs/audits/AUDIT_PERFORMANCE_2026-12-09.md` (audited HEAD `724642b5e`; code re-checked at `05c83883c`).

- **Severity**: LOW
- **Dimension**: Telemetry & Origin Cost
- **Location**: `byroredux/src/ownership_sample.rs:57-61` (call); `crates/physics/src/world/memory.rs:58-78` (`shape_census`); `byroredux/src/app_events/telemetry.rs:109`, `:270-283` (cadence)
- **Status**: NEW
- **Description**: `70251a454` (Refs #7720, MRS-COL-003) fills `collider_bytes` from `physics.shape_census().shape_bytes`.
  - `sample_ecs_owners` runs from `sample_all`, which `about_to_wait` calls once per wall-clock second in every run (`crosses_one_second_boundary`), not only under bench or soak.
  - `shape_census` iterates every collider, probes a fresh `FxHashSet` with each shape pointer, and sizes every distinct shape: trimesh BVH, pseudo-normals, and compound children recursively.
  - Its own doc says "For a report or a console command, not a frame".
  - The sampler's module doc (`ownership_sample.rs:14-15`, "cheap enough") and the comment at `telemetry.rs:270-274` ("a handful of `len()` calls") no longer describe it.
- **Evidence**: `out.collider_bytes = physics.shape_census().shape_bytes as u64;` inside `if let Some(physics) = world.try_resource::<PhysicsWorld>()`. *Recorded*: FO4 Commonwealth 0,0 r1 holds 15,941 bodies (`crates/physics/src/sync.rs` comment).
- **Impact**: O(colliders) work once a second while the `PhysicsWorld` read lock is held, in `about_to_wait`, outside `top_systems_ms`.
  - *Derived*: a few tenths of a millisecond to about 1 ms at 16-30 k colliders.
  - That is a 1 Hz spike no scheduler timer attributes: a likely p99 outlier in any bench.
  - No quantitative guard covers this site.
- **Related**: #7720; D8-01; `memory-budget.md` § Collision Shapes.
- **Suggested Fix**: keep a running `shape_bytes` total in `ShapeCache`, added on `insert` and subtracted when `sweep` drops a dead entry, and have the sampler read it. Leave the full walk to the report and console paths. Correct the two stale comments in the same commit.

## Completeness Checks
- [ ] **SIBLING**: Same pattern checked in related files (the `mem` report's `OtherParts` / `CollisionCensus` walks (PERF-2026-12-09-D8-01), and the other once-a-second samplers in `sample_all`)
- [ ] **TESTS**: A regression test pins this specific fix
- [ ] **LOCK_ORDER**: If `ShapeCache` gains a running total, its update happens under the lock that already guards insert / sweep
