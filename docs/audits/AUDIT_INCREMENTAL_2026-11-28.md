# Incremental Audit: working tree, 2026-11-28 (the #7444 fix)

**HEAD**: fa81d4e37 + working tree · **Baseline**: AUDIT_INCREMENTAL_2026-11-22b.md (different scope) · **Audited**: nif/nifal Dim 7, physics Dim 3, gameplay Dim 5, character Dim 4, save Dim 1, tech-debt (docs, ratchet) · **Unchanged since baseline (skimmed)**: not applicable, delta scope

All findings refer to one snapshot of `git diff HEAD` (`sha256 ad7c90b4…`, 8 files, +428 / -19), taken about 12:07 while the tree was still being edited. Those 8 files were still byte-identical when the checks finished. `docs/engine/index.md` and `docs/prd/speedtree-geometry.md` changed during the audit and are **not** covered.

## Correction (added 2026-11-28, after this report was committed)

The facing comparison merged clips that share an archive file name and a path. FO3 and FNV both call their base archive `Fallout - Meshes`, so for shared paths the FO3 clip overwrote the FNV one. The text below is left as filed; these points replace it. The re-run keys clips by game and compares `fa81d4e37` with `c20472e48`, using the same `Bip01` / `NonAccum` composition.

| Figure | As filed | Corrected |
|---|---|---|
| Clip entries matched / unmatched | 8,227 / 76 | 10,259 / 356 |
| Over 45° off before, not after | 3,091 | 4,008 |
| Newly over 45° off | 63 (32 first-person) | 95 (54 on first-person paths) |
| Over 45° off both times | 534 | 724 |
| Clips with a `NonAccum` channel, none left without rotation | 8,244 | 10,923 (still none) |

- **Wrong claim:** "the FO3/FNV humanoid idle, walk, run and sneak clips measured here are 0° off". It holds for the FO3 forward and sneak clips and idles. For FNV, both idles go from 90° to 0°, the male walk reads 3°, the female walk 6°, and both fast forward walks read 14°, unchanged by the fix.
- **Rows the merge hid:** FNV male and female `mtleft` read newly 88° off, at the pair and at the pelvis. This is not a fault in the fix: at the pelvis, the male clip is then within 10° of FO3's `mtleft` (78° apart before), `mtfastleft` goes from 77° to 14°, and the census pose check now passes the FNV left walk. Facing measured this way is unreliable for strafes, which turn the hips. The hologram `mtleft` clips read the same 88° and were not compared separately.
- **Newly-off clips outside first-person paths:** 41, of which 22 are the character-creation player clips. `chair_rightexit` and the character-creation clips read the same at the pelvis.
- The method note that clips in more than one archive count more than once is wrong for same-named archives.
- **INC-02:** FO3 also ships spinebreaker clips, so its clip count was merged too. For FNV alone, 166 of 172 other clips face more than 45° off only because `devour` played first (filed as 163 of 174), against 0 before the fix. As in the audit, this is the fix without the later runtime reset.
- INC-01, the `devour` test reproduction, the missing-test results and the Oblivion figures do not depend on the merged rows.

Follow-ups filed: #7455 (stored interpolator pose), #7456 (clips with no `NonAccum` channel), #7457 (live checks), #7458 (corpse heading).

## Summary

The fix does its main job. Composing the `Bip01` / `Bip01 NonAccum` pair for every KF clip against its own skeleton, 3,091 clip rows that faced more than 45° off their bind now face correctly, and the FO3/FNV humanoid idle, walk, run and sneak clips measured here are 0° off.

Two gaps remain, both from the new import step that removes an unchanging accumulation-root rotation:

| ID | Severity | Finding |
|---|---|---|
| INC-01 | HIGH | The removal also runs on placed objects, which are never settled: 32 tracks in 12 Skyrim SE meshes are lost |
| INC-02 | HIGH | After a clip that turns the root, nothing turns it back; facing still depends on clip history |

Separately, **no test fails when all three new production call sites are removed** (see Missing tests).

Both are HIGH because `crates/nif/src/anim/sequence.rs` carries a HIGH routing floor. INC-02's reach in vanilla content is narrow.

## Change summary

One theme: the #7444 sideways-facing fix.

- `npc_spawn/resumable/mod.rs`: new `settle_accumulation_roots` moves the root's bind transform to the `NonAccum` child at skeleton spawn.
- `crates/nif/src/anim/sequence.rs`: the `NonAccum` channel takes the interpolator's constant rotation when it keys none; an unchanging root rotation is removed.
- `ragdoll_pose.rs`: new `AccumRootBind` component, composed back into an XRGD root pose.
- Supporting: save allowlist row, `nif` example ratchet (41 → 42 targets), regenerated census report, PRD revision 7.

## Routing map

| File | Risk | Owners applied |
|---|---|---|
| `crates/nif/src/anim/sequence.rs`, `anim/tests/sequence.rs` | HIGH | nif, nifal Dim 7 |
| `byroredux/src/ragdoll_pose.rs` | HIGH | physics Dim 3 |
| `byroredux/src/npc_spawn/resumable/mod.rs` | MEDIUM | gameplay Dim 5, character Dim 4, performance Dim 7, concurrency Dim 7 |
| `byroredux/src/save_io/registry_completeness_tests.rs` | MEDIUM | save Dim 1 |
| `byroredux/src/workspace_hygiene_tests.rs` | LOW | tech-debt (test hygiene) |
| `docs/engine/locomotion-census.md`, `docs/prd/character-movement.md` | LOW | tech-debt (doc rot) |
| `.claude/issues/7444/ISSUE.md` (untracked) | LOW | regression (working note, no check applied) |

No path was unrouted.

## Findings

### INC-01: The root-rotation removal also runs on placed-object sequences, which are never settled
- **Severity**: HIGH
- **Dimension**: nifal Dim 7 (animation boundary)
- **Location**: `crates/nif/src/anim/sequence.rs:192-194`, `:293-310` (`drop_unchanging_root_rotation`)
- **Status**: NEW
- **Changed in**: `crates/nif/src/anim/sequence.rs` (working tree)
- **Description**: The removal is justified by the accumulation model: the root starts at identity because its bind moved to a `NonAccum` child. It is applied to every `NiControllerSequence` that names an accumulation root, and checks for neither a `NonAccum` child nor a settled rig. `import_kf` also builds the sequences of placed object NIFs (`byroredux/src/cell_loader/nif_import_registry.rs:404`), and only `spawn_skeleton_unit` settles. On an object, the removed track was the pose.
- **Evidence**: A probe built from HEAD found 32 constant root tracks in Skyrim SE `Meshes0` that differ from their node's bind, in 12 files, and whose root name resolves to a spawned behaviour-graph node entity. The same probe built from the patched tree finds none of the 32.
  - `pondfish01`-`05` and `salmon01`-`02`: `Idle` on `FishControllerRotation`. The clip's turn is 180° from the node bind.
  - `blacksmithforgemarker`, `blacksmithforgemarkerwr`, `blacksmithingskyforgemarker`, `dlc2blacksmithforge01rr`, `dlc2blacksmithforge01rrnop`: 5 sequences each on `BlacksmithForge01`, 100° from bind.
  - None of the 12 has a `NonAccum` node.
  - The fish `Jump` and `Eat` sequences change the same root and are kept, so after one of them the node holds a turn that `Idle` no longer sets.
- **Impact**: These nodes now stay at their bind turn, or at whatever a sibling sequence left, instead of the authored turn. Not checked live, and placements of these models were not counted. The resolution test re-implements the conditions of `graph_nodes::build` and node spawning; it does not call the engine's private function.
  - **Cleared**: 195 Oblivion tracks and 22 Shivering Isles tracks also differ from bind, but none of their root names resolves to an entity through the cell loader, so they have no effect there. No FO3 or FNV object track differs from its bind. FO4, FO76, Starfield (BA2) and Skyrim LE were not scanned.
  - A second unsettled consumer, by code reading only: `--kf` on a loose NIF (`byroredux/src/scene.rs:787`). With FO3 male `mtforward`, the removed identity track used to cancel the bind turn that `NonAccum` now adds to.
- **Related**: #7444; INC-02 (same removal)
- **Suggested Fix**: Apply the rule only to actor KF loads, or only to standalone sequences (`import_kf` path 2, not the `NiControllerManager` path). Gating on a `NonAccum` channel is not enough: the FO3/FNV holster clips that need the removal have none. Moving the rule to the runtime for settled rigs (see INC-02) fixes both findings.

### INC-02: After a clip that turns the accumulation root, nothing turns it back
- **Severity**: HIGH (routing floor; vanilla reach is narrow)
- **Dimension**: nifal Dim 7 / gameplay Dim 5
- **Location**: `crates/nif/src/anim/sequence.rs:293-310`; `byroredux/src/systems/animation.rs:731-733`, `:760-764`
- **Status**: NEW
- **Changed in**: `crates/nif/src/anim/sequence.rs` (working tree); the runtime file is unchanged
- **Description**: `animation_system` writes a bone rotation only when the clip keys one. For an unkeyed root it zeroes translation and deliberately keeps rotation. On HEAD, the many constant identity root tracks reset the root whenever such a clip played. The patch removes all of them and keeps only changing tracks, so a rotation left by a changing track now persists. Production actors use `AnimationPlayer`; every `AnimationStack` construction found is in a test module, so the blend path's identity fallback does not repair it.
- **Evidence**:
  - A temporary test in an isolated copy, through the real `animation_system`, played idle → a clip shaped like `smspinebreaker` `devour` (root turns about 90°, `NonAccum` identity) → idle. The body was **0°, 0°, then 90°** off its bind.
  - A composition of the shipped rotations (first root key, `NonAccum` first key) for Dead Money's `nvdlc01specialidle_devour.kf`: played first, **163 of the creature's 174 other clips** then face more than 45° off with the patch, against 0 attributable to `devour` on HEAD. On HEAD a walk repairs the root. HEAD's idle was already wrong for a separate reason (the original #7444 bug).
  - Across the 15 FO3, FNV and Oblivion archives scanned, the only KF clips with a changing root are this one and the radscorpion/roboscorpion knockdown and tail-hit idles, which end 1.8° from identity (negligible).
- **Impact**: An FNV spinebreaker sent `PlayIdle` with `devour` (reachable through `populate_kf_idle_clips`) would stay sideways until respawn. Any modded KF with a changing root does the same on any KF actor. This leaves #7444's criterion "A KF rig's facing does not depend on which clips it played before" unmet. The new test covers only clips whose root never changes.
- **Related**: #7444; INC-01
- **Suggested Fix**: For settled rigs only, have `animation_system` reset the accumulation root's rotation to identity when the active clip keys none, next to the existing translation reset. It needs a marker so unsettled object rigs keep their rotation. Add the changing-root case to the order test.

## Missing tests

1. **The wiring is unguarded.** In the isolated copy I removed, together, the `settle_accumulation_roots` call in `spawn_skeleton_unit`, the `authored_root_rotation` composition in `pose_skeleton`, and the `drop_unchanging_root_rotation` call in `import_sequence`. All 1,457 `byroredux-nif` library tests and 4,239 `byroredux` binary tests still passed. The new tests call the helpers directly.
2. **Corpse composition**: nothing runs `pose_skeleton` on a skeleton carrying `AccumRootBind`. The installed-data harness in `ragdoll_installed_tests.rs` builds skeletons without settling them, so running those ignored tests would not exercise the new path.
3. **Import wiring**: no `import_sequence` test has a constant, non-empty root rotation, so removal of that call goes unnoticed.
4. INC-01 and INC-02 each need a test: an object sequence with no `NonAccum`, and a changing root followed by another clip.

## Checked, no finding

- **Tests on the unmodified snapshot**: 1,457 nif library and 4,239 binary tests pass, 0 failures (ignored tests not run). This includes the hygiene ratchet, save completeness, canonical animation harness and scheduler access-declaration tests.
- **Skeleton safety**: in the base FNV, FO3 and Oblivion mesh archives, 111 skeleton root pairs were found, and none of those roots has a child besides `NonAccum`. DLC skeletons were not checked for this.
- **Corpse math**: `at_placement` marks only entry 0. `bind * authored` under an identity parent gives the same world rotation as before, by reading.
- **Sanitizer**: `take_posed_rotation` goes through `constant_transform_channel`, so the single rotation sanitizer still applies. No `NonAccum` channel is left without rotation across 8,244 clip rows.
- **Newly off-bind clips (63 rows)**: not established as defects.
  - 32 have first-person names, which the probe compared with the third-person skeleton, so their result is unmeasured.
  - The other 31 take their result from their own `NonAccum` value over a root that is now identity, which is what the cited Gamebryo model would play. Worth one live look: Oblivion `chair_rightexit` (10° → 100°) and the FO3/FNV chargen player-camera idles on the `--new-game` route.
- **Save**: `AccumRootBind` is not serialized; its allowlist reason matches the code. No format change.
- **Performance / concurrency**: the added work is per spawn, not per frame, and no thread bound changed.
- **Census report**: `locomotion_census --check` reports it current for the snapshot. The PRD does not cite the Oblivion crouch rows that also changed.

## Notes for closing #7444

- "Oblivion humanoids are unchanged" will not hold for every clip. On a fresh rig, the composed facing of `handtohandforward` moves from 78° to 12° off bind, `chair_leftenter` from 83° to 7°, and `sneakforward` from 58° to 36°. These are improvements by this measure. The issue's live Oblivion reading was taken on a different history, so word the criterion against a live check.
- No live check was run in this audit.

## Method limits

The probes compare first rotation keys only, so mid-clip motion is not measured. Clip rows are counted per archive, so clips shipped in more than one archive count more than once (8,227 rows matched a skeleton, 76 did not). All builds, probes, temporary tests and source removals ran on `git archive` copies outside the working tree.
