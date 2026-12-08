# Regression Verification Audit — 2026-12-07

**HEAD**: 325a9f05f · **Baseline**: `docs/audits/AUDIT_REGRESSION_2026-10-31.md` (churn base `9dadde306`) · **Audited**: the skill's default 40 churn-ranked closed issues, the Step 4 fragile-area guards, all closed-HIGH real-data pins, CI state, and the baseline's findings · **Unchanged since baseline (skimmed)**: n/a (this audit has no dimensions to skip)

Part of the 2026-12-07 comprehensive run. Read-only, in the frozen worktree; no engine or smoke script was launched. Scratch logs are in `/tmp/audit/byro-1207/regression/`.

## Summary

**New findings: 0 CRITICAL, 0 HIGH, 0 MEDIUM, 0 LOW.** No FAIL among the 40 issues.

| Result | Count |
|---|---|
| PASS | **27** |
| PARTIAL (fix present, no guard) | **13** |
| FAIL / UNVERIFIABLE | **0** |
| Step 4 fragile-area guards | **all green** |
| Closed-HIGH real-data pins | **73 pass, 1 fail, 0 not run** (of 74) |
| CI on `325a9f05f` | **all 10 jobs green** |

The one red pin is `fo3_dialogue_declined_by_unmodeled_conditions` (1009 against a pinned 1152). It is already reported in this run as **FO3-D2-001** (Regression of #7357), so it is not repeated here.

### Scope limit

The skill's selection draws fix commits from before the baseline. About 970 issues were cited as fixed between the baseline and HEAD (closing keywords in commit messages), and this sweep did not verify them one by one. Their only coverage here is the Step 4 guards, the real-data pins and CI. The top of the churn ranking is also dominated by large batch commits, so only one of the 40 rows (#4784) was filed above LOW; the rest are LOW or feature items. Regressions of newer fixes were found by other audits in this run and are not repeated (for example AI-2026-12-07-D4-01 from the #7678 fix, MODS-2026-12-07-D1-01 from the #7638 fix, FO3-D2-001).

### Outside the snapshot: `main` is red after the audit commit

This is not a finding against `325a9f05f`, but it needs attention. CI run 47971121773 on `656a3d804` (the merge of `d20818e7c`, pushed after the snapshot) failed in five jobs, and no later run existed when this report was written.

- `byroredux-core` and the `byroredux` binary do not compile: missing field `derived_motion` in `AnimationClip` initializers, `LocomotionSet` is not a `Component`, `Sneaking` is not a `Resource`, among others. This takes down the test, lock-order, clippy, Miri and Vulkan-validation jobs.
- The PRD gate fails with E06: `docs/engine/npc-spawn-ai-packages.md` uses the `DRT-` prefix that `docs/prd/door-runtime.md` already owns.

The errors look like a commit that took only part of some work in progress. That is an inference from the error shape; the working checkout was not read.

## Step 4 — fragile-area guards

| Area | Result |
|---|---|
| GPU struct sizes (`-p byroredux-renderer gpu_`) | 84 pass, 1 ignored |
| NIFAL single boundary (`resolve_pbr`; `both_spawn_paths_attach_through_the_shared_step`) | 7 pass; 1 pass |
| Typed particle emitters (`apply_emitter_params`) | 3 pass |
| Collision coverage (`-p byroredux-nif collision`) | 195 pass |
| ReSTIR `resRadiance` stays retired | only the two retirement comments |
| Scheduler access (`system_access_declaration_tests`) | 27 pass |
| Save shape (`serde_default_guard_tests`) | 16 pass |
| Real-data pin list names real tests | 1 pass |
| `scripts/run-real-data-pins.sh` | 73 pass, 1 fail (FO3-D2-001) |

## Baseline follow-ups

All four 2026-10-31 findings are green at HEAD by the gate that reported them: REG-01 (lock-order cycle, CI lock-order step), REG-02 (blocking clippy), REG-03 (ROADMAP line ceiling, `cargo test`), REG-04 (smoke gate contracts). The two then-open issues it re-confirmed, #6506 (lavapipe teardown) and #6492 (`--all-targets` clippy), are green in CI too.

## Hardening gaps (PARTIAL, not for publishing)

Eleven of the 13 PARTIAL rows are deletions or doc fixes (#5852, #5853, #4374, #4380 to #4386, #4388) with no behaviour to guard; the removed items are still absent. Two could use a guard if their areas are touched again:

- **#5813**: the player-read hygiene scan covers only the binary's `PlayerEntity`; nothing stops a hand-spelled `PapyrusPlayerEntity` read returning in `crates/scripting`.
- **#4117**: the test covers the printed line, not that telemetry fills the field from `TextureRegistry::pending_destroy_count`.

## Per-issue entries

## #4413: Ground cover Phase C: authored-model tier
- **Status**: PASS
- **Closed**: 2026-09-24
- **Fix commit**: aabd99a05
- **Fix site**: `crates/renderer/src/vulkan/groundcover_models.rs`, `byroredux/src/cell_loader/spawn.rs` (authored-model templates)
- **Fix present**: Yes
- **Guard test**: `groundcover` test set, bin and renderer: passes
- **Notes**: Feature phase, not a bug fix; it ranks first on churn only.

## #6362: Player-entity read accessor in the binary
- **Status**: PASS
- **Closed**: 2026-10-27
- **Fix commit**: 67722b6e4
- **Fix site**: `byroredux/src/components/player.rs` (`PlayerEntity::get`)
- **Fix present**: Yes
- **Guard test**: `no_source_hand_spells_the_player_entity_read` (`byroredux/src/workspace_hygiene_tests.rs`): passes
- **Notes**: #6958 widened the guard since.

## #5470: Embedded space runs in string literals
- **Status**: PASS
- **Closed**: 2026-10-15
- **Fix commit**: 3efd17e5b
- **Fix site**: `byroredux/src/workspace_hygiene_tests.rs`
- **Fix present**: Yes
- **Guard test**: space-run hygiene scan in the same file: passes
- **Notes**: none

## #4055: Ground cover Phase 2: blades and wind
- **Status**: PASS
- **Closed**: 2026-09-07
- **Fix commit**: 637b65264
- **Fix site**: `crates/renderer/shaders/groundcover_blade.vert`
- **Fix present**: Yes
- **Guard test**: `groundcover` test set: passes
- **Notes**: Feature phase, not a bug fix.

## #4054: Ground cover Phase 1: scatter and density
- **Status**: PASS
- **Closed**: 2026-09-07
- **Fix commit**: 637b65264
- **Fix site**: `byroredux/src/app_frame.rs`, ground-cover scatter
- **Fix present**: Yes
- **Guard test**: `groundcover` test set: passes
- **Notes**: Feature phase, not a bug fix.

## #5813: `PapyrusPlayerEntity::get` accessor
- **Status**: PARTIAL
- **Closed**: 2026-10-15
- **Fix commit**: 106f636be
- **Fix site**: `crates/scripting/src/papyrus_demo/mod.rs` (`PapyrusPlayerEntity::get`)
- **Fix present**: Yes
- **Guard test**: none
- **Notes**: No hand-spelled `try_resource::<PapyrusPlayerEntity>` is left, but nothing stops one coming back: the #6362 scan walks only the binary and excludes this type by design.

## #5853: `import_nif` doc named the wrong consumer
- **Status**: PARTIAL
- **Closed**: 2026-10-15
- **Fix commit**: 251d491ef
- **Fix site**: `crates/nif/src/import/mod.rs` (`import_nif` doc)
- **Fix present**: Yes
- **Guard test**: none
- **Notes**: Doc-only fix. Still true: every caller of `import_nif` is a test or an example.

## #5852: Orphaned grass frame-serial plumbing
- **Status**: PARTIAL
- **Closed**: 2026-10-15
- **Fix commit**: 251d491ef
- **Fix site**: `crates/renderer/src/vulkan/groundcover.rs`
- **Fix present**: Yes
- **Guard test**: none
- **Notes**: Deletion. `GC_FRAME_SERIAL` has no occurrence in Rust or GLSL.

## #5851: machete blind to dev-dependencies
- **Status**: PASS
- **Closed**: 2026-10-15
- **Fix commit**: 251d491ef
- **Fix site**: `.github/workflows/ci.yml` (`cargo machete --with-metadata`)
- **Fix present**: Yes
- **Guard test**: CI job `Unused dependencies` on `325a9f05f`: green
- **Notes**: none

## #5850: `--all-targets` lints
- **Status**: PASS
- **Closed**: 2026-10-15
- **Fix commit**: 251d491ef
- **Fix site**: test and example targets
- **Fix present**: Yes
- **Guard test**: CI step `clippy --all-targets` on `325a9f05f`: green (log checked, no red annotation)
- **Notes**: The step is `continue-on-error`, so its green tick alone proves nothing.

## #5849: Blocking clippy gate red
- **Status**: PASS
- **Closed**: 2026-10-15
- **Fix commit**: 251d491ef
- **Fix site**: workspace
- **Fix present**: Yes
- **Guard test**: CI step `cargo clippy` on `325a9f05f`: green
- **Notes**: See the note on `656a3d804` above.

## #5055: `GpuLight.history_id` in the GPU struct
- **Status**: PASS
- **Closed**: 2026-10-03
- **Fix commit**: c705c310d
- **Fix site**: `byroredux/src/render/lights.rs` (CPU-side identities)
- **Fix present**: Yes
- **Guard test**: `gpu_light_is_64_bytes`, `light_history_identity_survives_animated_priority_reordering`: pass
- **Notes**: #5212 guard also passes.

## #4784: Transport ran on empty froxels
- **Status**: PASS
- **Closed**: 2026-10-03
- **Fix commit**: c705c310d
- **Fix site**: `crates/renderer/shaders/include/combustion_transport.glsl` (occupancy gate)
- **Fix present**: Yes
- **Guard test**: `transport_occupancy_gate_is_wired_into_the_inject_pass`, `transported_sources_seed_the_occupancy_mask` (`vulkan/volumetrics.rs`): pass
- **Notes**: Chain #5215/#5216 guards pass.

## #5469: Inline source-scan cuts
- **Status**: PASS
- **Closed**: 2026-10-15
- **Fix commit**: 334458b3f
- **Fix site**: `crates/core/src/source_scan.rs`
- **Fix present**: Yes
- **Guard test**: `no_source_scan_cuts_with_the_weak_cfg_test_needle`: passes
- **Notes**: none

## #4980: Timer slot collision hazard
- **Status**: PASS
- **Closed**: 2026-09-28
- **Fix commit**: b978bb5a1
- **Fix site**: `crates/renderer/src/vulkan/gpu_timers.rs`
- **Fix present**: Yes
- **Guard test**: `every_timer_slot_and_active_bit_is_unique_and_in_range`: passes
- **Notes**: Reads the constants from source, so new brackets are covered.

## #4979: Water and grass leaked into debug views
- **Status**: PASS
- **Closed**: 2026-09-28
- **Fix commit**: b978bb5a1
- **Fix site**: `water.frag`, `groundcover_blade.frag`, `include/render_debug_view.glsl`
- **Fix present**: Yes
- **Guard test**: `main_pass_fragment_shaders_honour_structured_debug_views`: passes
- **Notes**: Walks the shader directory.

## #4978: Probe named the wrong entity
- **Status**: PASS
- **Closed**: 2026-09-28
- **Fix commit**: b978bb5a1
- **Fix site**: `crates/renderer/src/vulkan/render_debug.rs`
- **Fix present**: Yes
- **Guard test**: `probe_hit_entity_resolves_against_the_armed_frames_map`: passes
- **Notes**: none

## #4977: GPU pass sum double-counted
- **Status**: PASS
- **Closed**: 2026-09-28
- **Fix commit**: b978bb5a1
- **Fix site**: `crates/debug-ui/src/panels/studio.rs` (`NESTED_GPU_BRACKETS`)
- **Fix present**: Yes
- **Guard test**: `gpu_pass_sum_excludes_nested_child_brackets`: passes
- **Notes**: The brackets added since (far sun, cache, terrain patch) were traced to their record sites; none sits inside another listed bracket.

## #4976: Native blit hard-coded the source layout
- **Status**: PASS
- **Closed**: 2026-09-28
- **Fix commit**: b978bb5a1
- **Fix site**: `crates/renderer/src/vulkan/frame_upscaler.rs`
- **Fix present**: Yes
- **Guard test**: `every_native_blit_sources_from_the_scene_images_actual_layout`: passes
- **Notes**: none

## #4975: Settings and live upscaler diverged
- **Status**: PASS
- **Closed**: 2026-09-28
- **Fix commit**: b978bb5a1
- **Fix site**: `byroredux/src/main.rs` (`record_active_upscaler`)
- **Fix present**: Yes
- **Guard test**: `active_upscaler_setting_tests` (3): pass
- **Notes**: #5030 extends the same writer.

## #4974: CLI upscaler flag was persisted
- **Status**: PASS
- **Closed**: 2026-09-28
- **Fix commit**: b978bb5a1
- **Fix site**: `byroredux/src/main.rs`, `crates/settings-io/src/lib.rs`
- **Fix present**: Yes
- **Guard test**: `pinned_launch_override_is_not_persisted_by_an_unrelated_save` and the above: pass
- **Notes**: Chain #5162, #6204.

## #4973: IOR floor allowed mirror F0
- **Status**: PASS
- **Closed**: 2026-09-28
- **Fix commit**: b978bb5a1
- **Fix site**: `crates/renderer/shaders/include/pbr.glsl` (`dielectricF0FromIor`)
- **Fix present**: Yes
- **Guard test**: `dielectric_ior_floor_is_vacuum_everywhere`: passes
- **Notes**: none

## #4972: NiLight flags fabricated
- **Status**: PASS
- **Closed**: 2026-09-28
- **Fix commit**: b978bb5a1
- **Fix site**: `byroredux/src/cell_loader/spawn.rs`, `crates/core/src/lighting.rs`
- **Fix present**: Yes
- **Guard test**: `default_emitter_uses_the_shared_local_light_visibility`, `nif_light_spawn_gate_tests`: pass
- **Notes**: none

## #4971: Froxel light budget order
- **Status**: PASS
- **Closed**: 2026-09-28
- **Fix commit**: b978bb5a1
- **Fix site**: `crates/renderer/shaders/volumetrics_inject.comp`
- **Fix present**: Yes
- **Guard test**: `froxel_light_budget_charges_only_contributing_local_lights`: passes
- **Notes**: none

## #4388: `MergeOutcome` dead-code allow
- **Status**: PARTIAL
- **Closed**: 2026-09-15
- **Fix commit**: e3131f5ef
- **Fix site**: `byroredux/src/asset_provider/material/merge.rs`
- **Fix present**: Yes
- **Guard test**: none
- **Notes**: `impl MergeOutcome` is still `#[cfg(test)]`.

## #4386: `_`-prefixed leftover parameters
- **Status**: PARTIAL
- **Closed**: 2026-09-15
- **Fix commit**: e3131f5ef
- **Fix site**: `material/provider.rs`, `blocks/shader/lighting.rs`, `frame_upscaler.rs`
- **Fix present**: Yes
- **Guard test**: none
- **Notes**: All three unused parameters are still gone.

## #4385: Duplicate `NiNode` accessors
- **Status**: PARTIAL
- **Closed**: 2026-09-15
- **Fix commit**: e3131f5ef
- **Fix site**: `crates/nif/src/blocks/node.rs`
- **Fix present**: Yes
- **Guard test**: none
- **Notes**: `impl NiNode` holds only `parse`.

## #4384: Consumer-less legacy plugin module
- **Status**: PARTIAL
- **Closed**: 2026-09-15
- **Fix commit**: e3131f5ef
- **Fix site**: `crates/plugin/src/legacy/`
- **Fix present**: Yes
- **Guard test**: none
- **Notes**: Directory absent, no `LegacyFormId`.

## #4383: Ground-cover dead code
- **Status**: PARTIAL
- **Closed**: 2026-09-15
- **Fix commit**: e3131f5ef
- **Fix site**: `byroredux/src/groundcover_translate.rs`
- **Fix present**: Yes
- **Guard test**: none
- **Notes**: `layer_affinities` gone. The two species helpers now have a production caller.

## #4382: Six dead `pub fn`s
- **Status**: PARTIAL
- **Closed**: 2026-09-15
- **Fix commit**: e3131f5ef
- **Fix site**: renderer, scripting, core
- **Fix present**: Yes
- **Guard test**: none
- **Notes**: All six functions still absent (`TaaPipeline::output_image` is a different method).

## #4381: Uncalled `populate_*` entry points
- **Status**: PARTIAL
- **Closed**: 2026-09-15
- **Fix commit**: e3131f5ef
- **Fix site**: `crates/scripting/src/fragment/populate.rs`
- **Fix present**: Yes
- **Guard test**: none
- **Notes**: The five entry points are still absent.

## #4380: Dead `set_json` accessor
- **Status**: PARTIAL
- **Closed**: 2026-09-15
- **Fix commit**: e3131f5ef
- **Fix site**: `crates/debug-server/src/registration.rs`
- **Fix present**: Yes
- **Guard test**: none
- **Notes**: No `SetJsonFn` / `set_json`.

## #4374: `ListLoadedAssets` always errored
- **Status**: PARTIAL
- **Closed**: 2026-09-15
- **Fix commit**: e3131f5ef
- **Fix site**: `crates/debug-protocol/src/lib.rs`
- **Fix present**: Yes
- **Guard test**: none
- **Notes**: No `ListLoadedAssets` / `AssetKind`.

## #4117: Texture deferred-destroy backlog unreported
- **Status**: PARTIAL
- **Closed**: 2026-09-15
- **Fix commit**: e3131f5ef
- **Fix site**: `crates/renderer/src/vulkan/context/telemetry.rs`
- **Fix present**: Yes
- **Guard test**: format-only test in `crates/core/src/ecs/resources/mod.rs`: passes
- **Notes**: The line that reads `pending_destroy_count()` is present; no test covers that wiring.

## #4090: Clippy red
- **Status**: PASS
- **Closed**: 2026-09-11
- **Fix commit**: da3d5f227
- **Fix site**: workspace
- **Fix present**: Yes
- **Guard test**: CI step `cargo clippy` on `325a9f05f`: green
- **Notes**: none

## #779: Early fragment tests
- **Status**: PASS
- **Closed**: 2026-08-22
- **Fix commit**: 186234944
- **Fix site**: `crates/renderer/shaders/triangle.frag` (`BYRO_OPAQUE_EARLY_TESTS`)
- **Fix present**: Yes
- **Guard test**: `early_fragment_kinds_have_no_discard_or_depth_write_path`, `opaque_early_test_module_preserves_outputs_and_selects_execution_mode`: pass
- **Notes**: The issue closed with the global change declined; the opaque-only variant landed later. The "never global" rule holds.

## #6193: `--all-targets` lints re-accrued
- **Status**: PASS
- **Closed**: 2026-10-22
- **Fix commit**: bbda0c975
- **Fix site**: test and example targets
- **Fix present**: Yes
- **Guard test**: CI step `clippy --all-targets` on `325a9f05f`: green
- **Notes**: none

## #5622: `allow(clippy)` without reasons
- **Status**: PASS
- **Closed**: 2026-10-27
- **Fix commit**: c4975b1ab
- **Fix site**: `byroredux/src/workspace_hygiene_tests.rs`
- **Fix present**: Yes
- **Guard test**: clippy-allow reason scan: passes
- **Notes**: none

## #5594: Twelve copies of `try_or_cleanup!`
- **Status**: PASS
- **Closed**: 2026-10-14
- **Fix commit**: c6d36b4e7
- **Fix site**: `crates/renderer/src/vulkan/mod.rs` (`try_or_cleanup!`)
- **Fix present**: Yes
- **Guard test**: `passes_build_layouts_writes_and_teardown_through_the_shared_helpers`: passes
- **Notes**: One definition of the macro.

## #5593: Hand-written layout bindings
- **Status**: PASS
- **Closed**: 2026-10-14
- **Fix commit**: c6d36b4e7
- **Fix site**: `crates/renderer/src/vulkan/descriptors.rs`
- **Fix present**: Yes
- **Guard test**: same test: passes
- **Notes**: none

## Summary table

| Issue | Title | Status | Fix Present | Guard |
|-------|-------|--------|-------------|-------|
| #4413 | Ground cover Phase C: authored-model tier | PASS | Yes | test |
| #6362 | Player-entity read accessor in the binary | PASS | Yes | test |
| #5470 | Embedded space runs in string literals | PASS | Yes | test |
| #4055 | Ground cover Phase 2: blades and wind | PASS | Yes | test |
| #4054 | Ground cover Phase 1: scatter and density | PASS | Yes | test |
| #5813 | `PapyrusPlayerEntity::get` accessor | PARTIAL | Yes | none |
| #5853 | `import_nif` doc named the wrong consumer | PARTIAL | Yes | none |
| #5852 | Orphaned grass frame-serial plumbing | PARTIAL | Yes | none |
| #5851 | machete blind to dev-dependencies | PASS | Yes | CI gate |
| #5850 | `--all-targets` lints | PASS | Yes | CI gate |
| #5849 | Blocking clippy gate red | PASS | Yes | CI gate |
| #5055 | `GpuLight.history_id` in the GPU struct | PASS | Yes | test |
| #4784 | Transport ran on empty froxels | PASS | Yes | test |
| #5469 | Inline source-scan cuts | PASS | Yes | test |
| #4980 | Timer slot collision hazard | PASS | Yes | test |
| #4979 | Water and grass leaked into debug views | PASS | Yes | test |
| #4978 | Probe named the wrong entity | PASS | Yes | test |
| #4977 | GPU pass sum double-counted | PASS | Yes | test |
| #4976 | Native blit hard-coded the source layout | PASS | Yes | test |
| #4975 | Settings and live upscaler diverged | PASS | Yes | test |
| #4974 | CLI upscaler flag was persisted | PASS | Yes | test |
| #4973 | IOR floor allowed mirror F0 | PASS | Yes | test |
| #4972 | NiLight flags fabricated | PASS | Yes | test |
| #4971 | Froxel light budget order | PASS | Yes | test |
| #4388 | `MergeOutcome` dead-code allow | PARTIAL | Yes | none |
| #4386 | `_`-prefixed leftover parameters | PARTIAL | Yes | none |
| #4385 | Duplicate `NiNode` accessors | PARTIAL | Yes | none |
| #4384 | Consumer-less legacy plugin module | PARTIAL | Yes | none |
| #4383 | Ground-cover dead code | PARTIAL | Yes | none |
| #4382 | Six dead `pub fn`s | PARTIAL | Yes | none |
| #4381 | Uncalled `populate_*` entry points | PARTIAL | Yes | none |
| #4380 | Dead `set_json` accessor | PARTIAL | Yes | none |
| #4374 | `ListLoadedAssets` always errored | PARTIAL | Yes | none |
| #4117 | Texture deferred-destroy backlog unreported | PARTIAL | Yes | format only |
| #4090 | Clippy red | PASS | Yes | CI gate |
| #779 | Early fragment tests | PASS | Yes | test |
| #6193 | `--all-targets` lints re-accrued | PASS | Yes | CI gate |
| #5622 | `allow(clippy)` without reasons | PASS | Yes | test |
| #5594 | Twelve copies of `try_or_cleanup!` | PASS | Yes | test |
| #5593 | Hand-written layout bindings | PASS | Yes | test |
