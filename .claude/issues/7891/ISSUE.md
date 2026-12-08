# #7891 — PERF-2026-12-07-D1-01: the detection tick rebuilds the player's inputs every frame, ahead of knowing whether any detector is due

Labels: low, performance, gameplay, bug

**Source**: `docs/audits/AUDIT_PERFORMANCE_2026-12-07.md` · audited at `325a9f05f` · filed against `656a3d804`
**Check at filing**: The files named under Location are unchanged since the audit; the finding was not re-derived at filing.

- **Severity**: LOW
- **Dimension**: CPU Hot Paths
- **Location**: `byroredux/src/detection/tick.rs:172` (`player_inputs`), `byroredux/src/detection/light.rs:42-50` (`light_level_at`)
- **Description**: Detectors re-evaluate on their own timers (about 0.3 s on FNV, 1-2 s on FO4), but `player_inputs` runs every frame, even with no actor in range. It calls `light_level_at`, which copies every `LightSource` and its position into a fresh `Vec` and then walks it, and it also allocates for the two equipped-weight sums and runs a perk composition.
- **Evidence**: `let target = player_inputs(world, player, player_at);` sits above the detector loop; `light_level_at` does `let lights: Vec<(LightSource, Vec3)> = ... .collect();` and consumes it immediately.
- **Impact**: Small. Per-frame heap churn proportional to the light count. No quantitative guard exists for this site.
- **Related**: M65.
- **Suggested Fix**: Build the inputs lazily on the first detector that is due (the other per-frame consumer needs only `target_sneaking`), and accumulate the light level inside the query loop instead of collecting first.

## Completeness Checks
- [ ] **SIBLING**: Same pattern checked in related files
- [ ] **LOCK_ORDER**: If a RwLock scope changes, TypeId-sorted acquisition is preserved
- [ ] **TESTS**: A regression test (or the repaired gate) pins this specific fix
