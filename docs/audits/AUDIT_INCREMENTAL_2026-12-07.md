# Incremental audit — 2026-12-07 (uncommitted work)

**HEAD**: b3d6da871 · **Baseline**: `AUDIT_INCREMENTAL_2026-12-05.md` · **Audited**: working tree only (delta) · **Unchanged since baseline (skimmed)**: not applicable

## 1. Change summary

Scope is the default, the working tree of the main checkout: 9 modified files and 1 new file. All of it is uncommitted and in progress, so some points may already be on its author's list.

Two themes:

- **AI packages Phase 0 (#6655):** a package census test, a Skyrim LE data path, a walk animation line in `pack.ambient`, and a design for package-driven door passage.
- **SpeedTree generator (#7448, #7460):** leftover children are now shared by parent heading, so they no longer gather on one side.

The diff was read at 17:44. A redundant `.as_ref()` was removed from `pack_ambient.rs` at 17:45; the results below are from the later file. HEAD moved from 1f96602b5 to b3d6da871 during the audit (one audit-skill line, outside this scope).

**Verdict:** the code compiles, lints and passes its tests. The problems are in what the new census test and the new documents report. Eight findings: 4 HIGH, 3 MEDIUM, 1 LOW.

The four HIGH ratings come from the routing rule, which sets HIGH as the floor for anything under the ESM parser's paths. All four are in test and census code. None affects the running engine.

### What was run

| Check | Result |
|---|---|
| `cargo test -p byroredux-spt` | 97 passed, 3 ignored |
| `cargo clippy -p byroredux-spt -p byroredux-core -p byroredux-plugin -p byroredux --all-targets -- -D warnings` | clean |
| `pack_ambient` tests, `test_paths` tests, `workspace_hygiene` tests | 4, 4 and 41 passed |

Not run: the `#[ignore]`d census tests (known memory spikes), the SpeedTree reference comparison (it rewrites checked-in documents), and the lock-order detector. Findings INC-02 to INC-04 therefore rest on reading the code, not on census output.

## 2. Routing map

| File | Risk floor | Owners applied |
|---|---|---|
| `crates/plugin/src/esm/test_paths.rs` | HIGH | esm, per-game |
| `crates/plugin/tests/ai_package_census.rs` (new) | HIGH | esm, per-game |
| `byroredux/src/commands/pack_ambient.rs` | MEDIUM | ai, ecs, tooling, scripting Dim 5 |
| `crates/core/src/animation/registry.rs` | MEDIUM | ecs Dim 9, nif, nifal |
| `crates/spt/src/generate/{skeleton,readings,leaves,tests}.rs` | MEDIUM | speedtree (generator rules in its scope section; see INC-08) |
| `docs/engine/exal-trees.md`, `docs/engine/npc-spawn-ai-packages.md` | LOW | tech-debt (doc rot) |

No unrouted paths.

## 3. Findings

### INC-01: The Skyrim LE data path points at a directory that does not exist
- **Severity**: HIGH (routing floor; test-only)
- **Dimension**: esm
- **Location**: `crates/plugin/src/esm/test_paths.rs:91-92`
- **Status**: NEW
- **Changed in**: `test_paths.rs` (working tree)
- **Description**: `SKYRIM_LE_DEFAULT` is `/mnt/data/SteamLibrary/steamapps/common/Skyrim/Data`. LE is installed in a Wine prefix: `/home/matias/Games/skyrim-original/drive_c/Program Files (x86)/The Elder Scrolls V Skyrim/Data`.
- **Evidence**: the first path does not exist on this machine and the second does. `crates/hkx/src/animation.rs`, `crates/bsa/tests/bsa_real.rs` and `scripts/crafting-census.py` already default to the Wine prefix under the same variable.
- **Impact**: `census_skyrim_le` reports `ok` without reading anything, or fails under `BYROREDUX_REQUIRE_GAME_DATA=1`. The PRD's open item "LE and SE author the same `PACK` records" depends on that run.
- **Related**: #6517 (closed), the same silent-skip pattern in a BSA test.
- **Suggested Fix**: use the Wine prefix default.

### INC-02: The census names object types wrongly, and applies one game's names to another
- **Severity**: HIGH (routing floor; wrong census output)
- **Dimension**: esm / per-game
- **Location**: `crates/plugin/tests/ai_package_census.rs:119-144`
- **Status**: NEW
- **Changed in**: new file (working tree)
- **Description**: a hand-written name table is used for FO3, FNV and Oblivion. It is wrong for FO3/FNV, and Oblivion numbers the enum differently.
- **Evidence**: `PackObjectClass::from_object_type` (`crates/plugin/src/esm/records/misc/pack.rs`) reads FO3/FNV 7 as Ingredient, 9 as Misc and 10 as Flora; the table says Lights, Furniture and "Flora (alt)". For Oblivion it reads 6 as Container and 4 as Book; the table prints Doors and Clothing. The PRD (AIP-DOOR-006) gives Oblivion's Doors as 7, which the table prints as Lights.
- **Impact**: the §5.1 counts would be copied into the PRD under the wrong names.
- **Suggested Fix**: take names from `PackObjectClass::from_object_type` per game, and print the bare number where it returns `None`.

### INC-03: The census claims to reproduce every table, but several are placeholders
- **Severity**: HIGH (routing floor; coverage claim)
- **Dimension**: esm
- **Location**: `crates/plugin/tests/ai_package_census.rs:3`, `:170-216`
- **Status**: NEW
- **Changed in**: new file (working tree)
- **Description**: the module comment says it "Reproduces ALL census tables". It does not.
- **Evidence**:
  - `census_furniture_markers` counts packages, not furniture marker animation types, and matches FO3 procedure numbers against Skyrim and FO4 packages, which are types 18 and 19.
  - `census_furn_snam_markers` counts every `FURN` record; its own comment says `SNAM` is not decoded.
  - AIP-DX-003 requires each procedure's §3 class per master. None is printed.
  - `census_schedules` repeats `crates/plugin/tests/package_schedule_census.rs`.
  - The header lists Fallout 76; there is no Fallout 76 test.
- **Impact**: #6655 could be closed, and the PRD's **Phase 0: confirm** figures treated as confirmed, on counts that were never taken.
- **Suggested Fix**: state in the header what is and is not counted, drop the two placeholders until they count the real thing, and extend the existing schedule census instead of repeating it.

### INC-04: The two procedure-leaf tables carry each other's labels
- **Severity**: HIGH (routing floor; wrong census output)
- **Dimension**: esm
- **Location**: `crates/plugin/tests/ai_package_census.rs:87-116`
- **Status**: NEW
- **Changed in**: new file (working tree)
- **Description**: the table printed as "Instance leaves (what actors actually run)" counts each package's own tree. The table printed as "Template leaves (unique leaves in templates)" follows each instance to its template and counts once per instance.
- **Evidence**: `PackRecord` documents that `procedures` is decoded from type-19 template trees and that concrete type-18 packages inherit through `package_template_form_id`.
- **Impact**: the §3.2 inventory would be read backwards.
- **Suggested Fix**: swap the labels, and drop "unique".

### INC-05: `pack.ambient` calls a Skyrim HKX walk a "KF walk clip"
- **Severity**: MEDIUM
- **Dimension**: ai / tooling
- **Location**: `byroredux/src/commands/pack_ambient.rs` (`walk_line`, from line 78)
- **Status**: NEW
- **Changed in**: `pack_ambient.rs` (working tree)
- **Description**: any actor with `WalkAnimation` is reported as a KF walk clip, and the comment says the component is for FO3, FNV and Oblivion.
- **Evidence**: the component's own documentation says it also holds "a decoded HKX walk on Skyrim", and `npc_spawn/resumable/prebaked.rs` attaches the `SkyrimWalkClip` handle (`1hm_walkforward.hkx`).
- **Impact**: the diagnostic added for AIP-DX-005 names the wrong source on Skyrim.
- **Suggested Fix**: print `walk clip: <path>`; the extension already says which kind it is.

### INC-06: The new sharing rule leaves the SpeedTree evidence stale
- **Severity**: MEDIUM
- **Dimension**: speedtree
- **Location**: `crates/spt/src/generate/skeleton.rs:231`, `docs/engine/exal-trees.md` §8.7, `crates/spt/docs/readings.md`
- **Status**: NEW
- **Changed in**: `skeleton.rs`, `exal-trees.md` (working tree)
- **Description**: `apportion` changes which parents get branches and leaf cards under the default count reading. The generated documents that justify the defaults are not part of the change.
- **Evidence**: `readings.md` is generated ("do not edit") and was last written by f4dbde87b. §8.7 still says twigs lean to one side (0.23 to 0.30) and that no rival sharing rule has been tried, while the §8.6 table now cites §8.7 for the new rule.
- **Impact**: the §8.7 figures (and probably `comparison.md`) describe the previous generator, and `Choices::default()` has not been shown to still be where the search ends.
- **Suggested Fix**: before committing, re-run `spt_compare --readings` and the comparison, and rewrite the "leans to one side" paragraph to describe the new rule.

### INC-07: The door design says its acceptance scenarios are implemented
- **Severity**: MEDIUM
- **Dimension**: tech-debt (doc rot)
- **Location**: `docs/engine/npc-spawn-ai-packages.md:752`, `:781`, `:829`
- **Status**: NEW
- **Changed in**: `npc-spawn-ai-packages.md` (working tree)
- **Description**: line 829 says both door scenarios "are implemented in `docs/smoke-tests/m42-oblivion-packages.sh` extensions". Neither is. Rated above the LOW floor because it reads as AIP-DOOR-002 and -003 being delivered.
- **Evidence**: the script's header says "no actor opens an in-cell door yet" and has only a partial container Find case.
- **Also in this section**:
  - The census table's last column was renamed from "with a `PGRD`" to "with `PGRD`/`NAVM`", so "0 (navmesh)" now reads as no cell having either.
  - The ≈128-unit reach is not in a cited source and is not marked as a choice.
- **Suggested Fix**: say the scenarios are to be added, restore the PRD's column name, and label the reach as a choice.

### INC-08: No SpeedTree audit dimension covers the generator
- **Severity**: LOW
- **Dimension**: tech-debt (audit tooling)
- **Location**: `.claude/commands/audit-speedtree/SKILL.md`
- **Status**: NEW
- **Changed in**: not changed by this diff
- **Description**: none of the six `Paths:` lines includes `crates/spt/src/generate/`, so the "run only intersecting dimensions" rule selects nothing for a generator change.
- **Impact**: generator changes can pass a delta audit unexamined. This audit applied the scope section's generator rules by hand.
- **Suggested Fix**: add a generator dimension with those rules as its checklist.

## 4. Missing tests

- `walk_line`: only the routing text is tested (`walk_source_reports_the_cached_waypoints`). The clip, graph and no-animation branches are not.
- `AnimationClipRegistry::get_path_by_handle` (`registry.rs:245`): no test for a registered path, a released handle or a clip added without a path.

## 5. Checked with no finding

- **`apportion`:** all callers are updated; totals add up; each share is its exact share rounded up or down; zero lengths and huge counts are handled; vertical or non-finite headings become zero. It draws no random numbers, so the rule that randomness is keyed by branch path still holds.
- **`get_path_by_handle`:** `release` removes the path entry, so a released handle returns `None`.
- **Lock order in `walk_line`:** it holds the `WalkAnimation` read guard while taking `AnimationClipRegistry`. No reverse order was found in `walk_anim.rs` or the spawn path; the lock-order detector was not run.
- **GPU structs, save shapes, Vulkan, `unsafe`:** the diff touches none.
