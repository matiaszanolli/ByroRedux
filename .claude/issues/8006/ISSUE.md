# #8006: TD8-2026-12-09-06: A set of `pub` accessors in library crates is called only from tests

Labels: low, tech-debt, bug

From `docs/audits/AUDIT_TECH_DEBT_2026-12-09.md` (audit HEAD b83efe25f; checked again at origin/main bb9a258f6 before filing: unchanged files carry over, changed files were re-read).

- **Severity**: LOW
- **Dimension**: 8 Dead code & cruft (test-only `pub fn`, class of #7930)
- **Location**: see the table below
- **Status**: NEW
- **Effort**: small
- **Description**: Each item below has no production caller (checked with `grep -rnw` over `crates byroredux tools`, comment lines
  dropped, interleaved test modules recognised by hand). All are small accessors on workspace-internal public types, so under the
  skill's rule they are "note, do not delete" unless the owner says the API is not wanted. They are listed so the decision is
  made once.

  | Item | Location | Only callers |
  |---|---|---|
  | `World::find_by_form_id` | `crates/core/src/ecs/world.rs:467` | `crates/core/src/ecs/world_tests.rs` |
  | `MeshRegistry::deferred_destroy_count` | `crates/renderer/src/mesh.rs:576` | mesh.rs tests |
  | `FsrTemporalState::sequence_index` | `crates/renderer/src/vulkan/upscaling.rs:403` | upscaling.rs tests |
  | `DismemberRecord::mark_gone` | `crates/core/src/character/components.rs:326` | two test files |
  | `QuestStageState::is_failed` | `crates/scripting/src/quest_stages.rs:285` | quest_stages.rs tests |
  | `ReferenceFlags::no_favor_allowed` | `crates/scripting/src/reference_flags.rs:90` | reference_flags.rs tests |
  | `GameProfileEntry::is_usable` | `crates/core/src/ecs/game_profiles.rs:123` | one game-detect test (`profiles.rs:641`) |
  | `SptScene::frond_entries` | `crates/spt/src/level.rs:194` | level.rs test |
  | `ModInstance::fuel_remaining`, `legacy_mod_event_callback` | `crates/mod-runtime/src/runtime/instance.rs:53, 404` | mod-runtime and extension tests |

- **Evidence**: `is_usable`'s doc says "the UI uses this gate to grey-out load actions against unconfigured profiles"; no UI code
  calls it (the launcher and `debug-ui` do not reference it). That doc claim is wrong, a Dim 3 note for the same fix.
- **Impact**: Small API surface that tests keep alive.
- **Suggested Fix**: Delete the ones the owner does not intend to consume (start with `is_usable`, whose doc names a consumer that
  does not exist), or add the first consumer.

## Completeness Checks
- [ ] **SIBLING**: Same pattern checked in related files
- [ ] **TESTS**: A regression test pins this specific fix
