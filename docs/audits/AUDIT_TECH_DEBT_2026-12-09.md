# Tech-Debt Audit — 2026-12-09

**HEAD**: b83efe25f · **Baseline**: `docs/audits/AUDIT_TECH_DEBT_2026-12-07.md` (HEAD 325a9f05f; 213 commits since) · **Audited**: all 9 dimensions, delta-first, `--depth deep` · **Unchanged since baseline (skimmed)**: none (every dimension's paths have commits; Dim 5 came out clean)

Run against a frozen worktree at b83efe25f. No Cargo, engine or smoke script was run: the CPU and GPU were reserved for other runs. The Clippy, unused-dependency and test state comes from CI run 48397546657, which built f60c80b8a (seven commits before the audit commit) and failed. Every failing site was re-read at b83efe25f.

## Executive Summary

**46 findings: 0 CRITICAL, 0 HIGH, 1 MEDIUM, 45 LOW.** TD7-05 is a regression of #6188. The rest are new.

| Dimension | MEDIUM | LOW |
|---|---:|---:|
| 1 Complexity | 0 | 3 |
| 2 Duplication | 0 | 9 |
| 3 Stale docs and comments | 1 | 10 |
| 4 Audit-finding rot | 0 | 2 |
| 5 Stale markers | 0 | 0 |
| 6 Stubs and placeholders | 0 | 3 |
| 7 Magic numbers | 0 | 5 |
| 8 Dead code and cruft | 0 | 9 |
| 9 Test hygiene | 0 | 4 |

- **CI for `main` is red, and three findings are the reason.**
  - **TD8-01:** the blocking Clippy gate fails on `collapsible_if` in `crates/physics/src/water.rs` (from the #7850 fix) and `too_many_arguments` in `crates/plugin/src/equip.rs` (from the #7830 fix). Six crates, the `byroredux` bin among them, are never linted while it is red.
  - **TD9-01:** `byroredux/tests/load_order_cli.rs` still sets up its boot request the way the #7881 fix now refuses. It runs in the default `cargo test` lane.
  - **TD9-02:** a test added by the #7837 fix holds `Inventory` guards while reading `EquipmentSlots`, so the lock-order detector aborts it. The fault is in the test, not a production deadlock.

  All three are trivial. They stay LOW under the severity table, but they belong at the top of the queue. Both Clippy sites are unchanged at 385fafc1d.
- **Size is down.** The four splits #7915-#7918 took the over-2000 list from five files to two. `combat.rs` is the only file that crossed the line in this window (TD1-01).
- **The duplication is in small utilities.** SplitMix64 has nine copies and FNV-1a about eight, in a scattering of crates with no shared home, and four test scanners carry their own comment-and-literal blanker. The one with a divergent fix is the leveled-list chance-none rule (TD2-07). It stays LOW because no installed master reaches the unfixed walks.
- **One MEDIUM:** `docs/engine/memory-budget.md`'s rough-budget row bills the ReSTIR reservoirs at 44 B/px. The same page's formula and the code say 48 (TD3-01).
- **Three uncompiled movement files** (`systems/gait.rs`, `systems/transition.rs`, `boot/schedule/pre_physics.rs`) were found by Dims 3, 6 and 8 and are merged as TD8-02. They name types that exist nowhere, so they cannot build as committed. The shared checkout has uncommitted edits to `pre_physics.rs` and its neighbours, so that work may be in progress (see Deferred).

## Baseline Snapshot

| Count | 2026-12-07 (325a9f05f) | 2026-12-09 (b83efe25f) |
|---|---:|---:|
| markers (TODO/FIXME/HACK/XXX/TBD/WIP/KLUDGE), all false positives | 43 | 43 |
| `allow(dead_code)` | 52 | 52 |
| `unimplemented!` / `todo!()` | 0 | 0 |
| `#[ignore]` tests | 569 | 591 |
| files over 2000 production lines | 5 | 2 |
| files over 2000 total lines | 102 | 100 |
| functions over 200 code lines (all / excluding examples) | 105 / 85 | 105 / 85 |
| functions over 300 code lines | 22 | 20 |
| functions over 500 code lines | 0 | 0 |
| functions nested deeper than 5 (all / excluding examples) | 174 / 128 | 174 / 128 |
| `match` expressions with more than 50 arms | 9 | 9 |

The function rows come from this run's own scanner, run on both revisions. They are not comparable with the 2026-12-07 report's function figures (112 / 93 over 200). No production function newly crossed 200 code lines. Two pins have almost no margin: `render_one_frame` is 492 of 494 and `advance_actor_synth` 151 of 151.

- **Over 2000 production lines:** `shader_constants_data.rs` (3832) is a data table and is not filed. `combat.rs` (2044) is TD1-01.
- **Watch list, within 5 % of the line:**
  - `asset_provider/material/merge.rs` 1982
  - `app_step.rs` 1968
  - `systems/character.rs` 1953
  - `vulkan/buffer.rs` 1929, of which +139 came in one commit (44973ee6b)
  - `context/build_and_upload_instances.rs` 1926
  - `records/items.rs` 1914
- **Split directories:** no child of an earlier split has grown back over the line.
- **Marker count:** no marker was added or removed since 325a9f05f.
- **`#[ignore]` growth:** Dim 9 triaged every ignore whose reason is not a data or hardware gate (52 sites) and found no debt. Every new ignore that guards a closed HIGH fix (#7804, #7947, #7811) has a row in `.github/real-data-pins.txt`.

## Top 10 Quick Wins

1. **TD8-01** (trivial): clear the two Clippy lints so the blocking gate is green and lints the six crates it skips.
2. **TD9-01** (trivial): update `load_order_cli.rs` for the #7881 profile rule.
3. **TD9-02 + TD4-02** (trivial): drop or scope the `Inventory` guards before the `EquipmentSlots` read, then re-measure or drop the lane's "clean" figures in `audit-concurrency`.
4. **TD3-01** (trivial, MEDIUM): bill the ReSTIR reservoirs at 48 B/px in `memory-budget.md` and fix the totals that row feeds.
5. **TD7-03** (small): put the radiance-cache workgroup and slice sizes in `shader_constants_data.rs`. The resolve dispatch launches 256 times the threads it uses.
6. **TD3-04** (trivial): move `reassert_session_plugins`'s doc block back above its own function.
7. **TD1-02** (trivial): add `cloud_noise/metrics.rs` to `prod_loc`'s test-only list.
8. **TD7-05** (trivial): decode SOUN `SDSC` with `read_u32_sub`, the #6188 rule.
9. **TD8-03 + TD8-04 + TD8-07 + TD8-08** (trivial): delete a dead parameter, two unused `output_view` accessors, an unused re-export alias and a `// removed` breadcrumb.
10. **TD2-05 + TD2-09** (trivial): route half-float decode through the `half` crate and scalar `lerp` through `helpers.rs`.

## Top 5 Medium Investments

1. **TD1-01:** split `combat.rs` into a `combat/` directory along its six responsibilities: attack input, damage, defense, death, experience, plus a state-and-constants hub. Six text readers of the file must move with it.
2. **TD2-01 + TD2-02:** one `byroredux_core::hash` module for SplitMix64 and FNV-1a, replacing the nine SplitMix64 copies and the eight or so FNV-1a copies plus two `Hasher` twins.
3. **TD2-03:** one comment-and-literal blanker in `crates/core/src/source_scan.rs` for the four guard scanners that disagree on raw strings.
4. **TD2-07:** one chance-none rule on `LeveledList`, so the #7830 fix reaches all three leveled-list walks.
5. **TD6-03:** decode IPDS and IPCT and fill the surface footstep and impact sound maps, or stop `impact_audio_system` draining contact events while its config is empty. ROADMAP's "implemented in full" should say "mechanism only".

## Findings: MEDIUM

### Dimension 3: Stale docs and comments

### TD3-2026-12-09-01: VRAM rough-budget row still bills the ReSTIR reservoirs at 44 B/px; the page's own formula and the code say 48 B/px
- **Severity**: MEDIUM (stale GPU size claim in prose that `gpu_material_size_claims` cannot see; the row feeds the
  published ~2.37 GB / ~5.35 GB totals)
- **Dimension**: 3 Stale docs
- **Location**: `docs/engine/memory-budget.md:2130` (row "ReSTIR reservoirs + claim + unshadowed tails (44 B/px, 2 FIF, #6035)", "~182 MB (1080p)" / "~730 MB (4K)")
- **Status**: NEW
- **Age**: 9762d9fa2 (#6035, 2026-10-20) wrote 44 B/px when the record was 32 B (32 + 4 + 8). #6250 grew `RESERVOIR_STRIDE`
  to 36 and only the formula section (`:911-922`) was updated.
- **Effort**: trivial
- **Description**: `crates/renderer/src/vulkan/restir.rs` computes `RESERVOIR_BYTES_PER_PIXEL_PER_SLOT = RESERVOIR_STRIDE (36) +
  CLAIM_STRIDE (4) + UNSHADOWED_STRIDE (8) = 48`, and `memory-budget.md:911-922` states **48 B/px**, 199.1 MB at 1080p and
  796.3 MB at 4K (2 FIF). The summary table row at `:2130` still says 44 B/px, ~182 / ~730 MB.
- **Evidence**: `grep -n "44 B/px" docs/engine/memory-budget.md` gives `:2130`; `restir.rs:44,47,58,65-66`;
  2 073 600 px x 48 x 2 = 199.1 MB, x 44 x 2 = 182.5 MB.
- **Impact**: The "Estimated total" row is low by ~17 MB (1080p) / ~66 MB (4K). The doc contradicts itself, and audits are
  told to treat it as authoritative.
- **Suggested Fix**: Change the row to 48 B/px, ~199 MB / ~796 MB and re-sum the total row.

## Findings: LOW

### Dimension 1: Complexity

### TD1-2026-12-09-01: `byroredux/src/combat.rs` crossed 2000 production lines (1969 to 2044); it is six responsibilities in one file

- **Severity**: LOW
- **Dimension**: 1 Complexity
- **Location**: `byroredux/src/combat.rs:1-2043` (production; tests follow at `:2044-4656`)
- **Status**: NEW (searched open and closed issues for `combat`, `split`, `2000`; the only hit near it is #7509, a closed doc finding)
- **Age**: 1969 at 325a9f05f, 2044 now (+75 in five commits over 2026-12-08/09): ed8e66a66 (#7809 death item), 0462d9532 (#7943), 5e2842103 (#7853), 4d8be3be9 (#7803 murder rule), 152513b7f (#7830 LVLG chance-none). 112 commits since 2026-09-01.
- **Effort**: medium
- **Description**: The file holds, in this order: (a) the player attack frontend (`combat_input_system` `:190`, ready/holster, `actor_in_reach`, `fire_player_gun`, `record_miss` `:2024`); (b) the armor, block and fall rules and their installers (`:538-763`); (c) the HitEvent consumer and the damage formula (`combat_damage_system` `:766`, `attack_damage` `:1435`, charal bonus, reach and cooldown, `sneak_strike`, `apply_health_damage`, the Damage Threshold rules `:1338-1433`); (d) death consequences (`PendingDeathReconciliations` `:121-187`, `reconcile_new_death` / `reconcile_dead_actor` `:1698-1833`, `PendingDeathItem`, `add_to_corpse`, `add_death_leveled_lists`, `scripted_kill_system`, `reconcile_pending_dead_actors_system`); (e) experience and skill progression (`ExperienceRules`, `award_kill_experience` `:1147`, `grant_experience` `:1219`, `ChargenWatch`, `XpModifierRules`, `scripted_experience_system`, `scripted_skill_system`, `skill_use_system`); (f) the shared state types (`CombatState`, `MeleeState`, constants, `:1-118`). Group (e) has nothing to do with combat input, and the recent growth landed in (c) and (d).
- **Evidence**: `prod_loc` gives 2044 (1969 at base): 1405 code lines, 533 comment lines, 105 blank. The call graph inside the production region runs one way: input calls the damage formula (`attack_damage` `:961`, `sneak_strike` `:330`, `note_attack_noise` `:279`); `combat_damage_system` calls defense (`:806`, `:825`, `:827`), `note_player_damage` `:868`, `record_killing_blow` `:893`, `reconcile_new_death` `:906`, `award_kill_experience` `:907` and `add_death_leveled_lists` `:908`; experience calls only `grant_experience`; death calls `take_death_item` `:1702`. No edge points back up, so a split needs no cycle-breaking. The test half is 2612 lines (70 tests in `mod tests` plus three small modules) and sorts by the same six groups.
- **Impact**: A change to the XP rules, the death teardown or the block model shares a 4656-line file and a merge conflict surface with the attack input. The file drew 112 commits in 100 days.
- **Suggested Fix**: split on responsibility, in a `combat/` directory (precedent: #7489 `interaction.rs` to `input_actions.rs`, #6357 `npc_spawn/`):
  - `combat/mod.rs` hub (about 120 lines): module doc, the constants, `CombatTraceEntry`, `CombatState`, `MeleeState`, the `mod` lines and `pub(crate) use <child>::*` globs (not item lists, so the hub stays under the 20 `pub use` limit).
  - `combat/input.rs` (about 370): `combat_input_system`, `toggle_ready_weapon`, `holster_weapon`, `draw_weapon`, `ReachMiss`, `actor_in_reach`, `fire_player_gun`, `record_miss`, and the `attack_edge_fixture` tests.
  - `combat/damage.rs` (about 460): `combat_damage_system`, `resolve_actor_root`, `attack_damage*`, the melee helpers, `sneak_strike`, `note_attack_noise`, `attack_cooldown_seconds`, `apply_health_damage`, `record_killing_blow`.
  - `combat/defense.rs` (about 330): `WeaponDefense`, `weapon_defense`, the block functions, the three `install_*_model` functions, `DamageThresholdRules` and its functions.
  - `combat/death.rs` (about 400): the reconciliation queue, `reconcile_*`, `PendingDeathItem`, `add_to_corpse`, `add_death_leveled_lists`, `scripted_kill_system`.
  - `combat/experience.rs` (about 450): `ExperienceRules`, `PlayerDamageDealt`, `award_kill_experience`, `grant_experience`, `ChargenWatch`, `XpModifierRules`, the scripted XP and skill systems.
  - Hazards (all text readers of `combat.rs`; the file-split memory applies): `include_str!("combat.rs")` at `combat.rs:2048` (reads `reconcile_dead_actor`, so it moves to `death.rs`), `:4612` (installer docs, so `defense.rs` plus `experience.rs`) and `:4649` (the producer guard, so `input.rs`); `byroredux/src/ragdoll_pose_tests.rs:334` (`reconcile_dead_actor`, so `death.rs`); `byroredux/src/boot/schedule/mod.rs:908` `COMBAT_SRC`, followed for nine names at `:1097-1369` (needs a `concat!` of the children or one constant per child); `crates/scripting/src/perk_entry_points/tests.rs:1251` (lists `combat.rs` for the dialect-hook scan, needs every child); the perk catalog `site:` strings `crates/scripting/src/perk_entry_points/catalog.rs:88,101,102,113,148,150` (`every_consumed_hook_names_a_function_that_calls_a_composer` at `tests.rs:1032` reads those paths as files, so each moves to its child path), and the string assertion at `byroredux/src/commands/perk.rs:184`. About 35 other files name `crate::combat::`; the glob re-exports keep those unchanged. `boot/mod.rs:791` names `crate::combat::scripted_experience_system` and works through the re-export.
- **Related**: #7489 (precedent), #7517 (the `prod_loc` helper), #7803, #7809, #7830, #7853 (the growth).

### TD1-2026-12-09-02: `prod_loc` counts `cloud_noise/metrics.rs` (608 lines, test-only) as production

- **Severity**: LOW
- **Dimension**: 1 Complexity (measurement tool)
- **Location**: `.claude/commands/audit-tech-debt/prod_loc.sh:40-46` (the pure-test file list) and its self-test (`:243-250`); the file is `crates/renderer/src/vulkan/cloud_noise/metrics.rs`
- **Status**: NEW (a recurrence of the #7517 class: "a new test-only file under another name is counted as production until it is listed")
- **Age**: 3592dd30c, 2026-12-08 (Cloud Styles Phase 0/1)
- **Effort**: trivial
- **Description**: `crates/renderer/src/vulkan/cloud_noise.rs:328-329` declares `#[cfg(test)] mod metrics;`. The whole file is the `#[ignore]`d `cloud_deck_metrics` Vulkan measurement test plus its helpers, but it has no `#[cfg(test)]` inside it and its name is not `tests.rs` / `*_tests.rs`, so `prod_loc` reports 608.
- **Evidence**: `prod_loc crates/renderer/src/vulkan/cloud_noise/metrics.rs` prints 608. A sweep of every `#[cfg(test)] mod x;` declaration in `crates/`, `byroredux/` and `tools/`, followed to its file, found exactly this one file and `crates/plugin/src/esm/test_paths.rs` with a non-zero count; `test_paths` is deliberately compiled unconditionally (`crates/plugin/src/esm/mod.rs:22-28` says why), so it is correct. Its unpinned `unsafe fn measure` (235 code lines) shows up in any function-size scan for the same reason.
- **Impact**: Today none (608 is far from 2000), but the watch list, the per-directory sizes and the function scan all count 608 test lines as production, and a test fixture that grows past 2000 would be filed as a split candidate.
- **Suggested Fix**: add `*crates/renderer/src/vulkan/cloud_noise/metrics.rs` to the second `case` arm group and a `_prod_loc_expect_listed crates/renderer/src/vulkan/cloud_noise/metrics.rs crates/renderer/src/vulkan/cloud_noise.rs metrics` line to the self-test.
- **Related**: #7517.

### TD1-2026-12-09-03: `transfer_loot` reached block nesting 6 when the non-playable-row rule landed

- **Severity**: LOW
- **Dimension**: 1 Complexity (nesting depth over 5)
- **Location**: `byroredux/src/inventory/loot.rs:259-420` (`transfer_loot`), the `LootSelection::All` arm
- **Status**: NEW
- **Age**: 86e8a2f8b, 2026-12-09 (Fix #7837)
- **Effort**: trivial
- **Description**: The function was 132 code lines at nesting 4 at 325a9f05f and is 156 at nesting 6 now. The #7837 branch sits inside `{ guard block { match selection { All => { if any { for row { if ... } } } } } }`, so the innermost `if` is six blocks below the function body. The same arm then does the whole-stack move, the destination add and the form-id snapshot.
- **Evidence**: `loot.rs:301-320` (the `All` arm; the `if stacks.iter().any(...)` block at `:303` holds the `for` loop at `:308` and its inner `if`). 156 code lines is under the 200 limit, so only the nesting rule fires.
- **Impact**: The take-all path is the one the activation system and the console smoke share, and the `emptied_rows` / `source_form_ids` / `changed_stack` out-parameters make each added rule deepen it again.
- **Suggested Fix**: extract the non-playable branch into `fn take_playable_rows(items: &mut Vec<ItemStack>, non_playable: &dyn Fn(u32) -> bool) -> (Vec<ItemStack>, Vec<(InventoryIndex, u32)>)` and call it from the `All` arm; the arm drops to nesting 4.
- **Related**: #7837, #7231.

### Dimension 2: Duplication

### TD2-2026-12-09-01: SplitMix64 is hand-copied nine times across four crates, and no core home exists
- **Severity**: LOW
- **Dimension**: 2 Duplication
- **Location**: `crates/scripting/src/story_manager.rs:324-330`, `crates/scripting/src/dialogue.rs:66-77`, `crates/scripting/src/animation_modifiers.rs:356-361`, `crates/spt/src/generate/random.rs:34-39`, `crates/spt/src/generate/prepared.rs:131-138`, `byroredux/src/skill_use_emit.rs:62-68`, `byroredux/src/scene/world_setup.rs:52-56`, `byroredux/src/systems/wander.rs:103-108`, `byroredux/src/npc_spawn/anim_clips.rs:421-430`
- **Status**: NEW
- **Age**: the `wander.rs` doc already says "same core as `idle_desync`"; the newest copy, `skill_use_emit::splitmix64`, is already reused by `cell_loader/leveled_actor.rs:95` (7811, 2026-12-08), so the pull toward a shared function is visible.
- **Effort**: small
- **Description**: The SplitMix64 finaliser (`^ >> 30`, `* 0xBF58476D1CE4E5B9`, `^ >> 27`, `* 0x94D049BB133111EB`, `^ >> 31`) is written out in nine places. Each caller adds its own seed step (golden-ratio increment or not, `| 1`, form-id multiply) and its own `u64 -> f32` mapping, so the copies are not interchangeable as written, but the finaliser inside each is the same five lines. `dialogue.rs` and `story_manager.rs` also carry a separate `xorshift64` and a third RNG state struct each, and cite each other in comments ("for the same reason the dialogue selector rolls its own").
- **Evidence**:
  ```rust
  // crates/scripting/src/story_manager.rs:326
  z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
  z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
  z ^ (z >> 31)
  // byroredux/src/skill_use_emit.rs:65  (pub(crate) fn splitmix64)
  z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
  z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
  z ^ (z >> 31)
  // byroredux/src/scene/world_setup.rs:53  (inner fn mix, lower-case hex)
  x = (x ^ (x >> 30)).wrapping_mul(0xbf58476d1ce4e5b9);
  x = (x ^ (x >> 27)).wrapping_mul(0x94d049bb133111eb);
  x ^ (x >> 31)
  ```
  `wander.rs:105`, `anim_clips.rs:427`, `random.rs:35`, `prepared.rs:135`, `dialogue.rs:74` and `animation_modifiers.rs:358` repeat the same two lines.
- **Impact**: A change to the mixing (or a fix to a seed-step bug) has to find nine sites. The hex constants are spelled four ways (`0xBF58_476D…`, `0xbf58476d…`, with and without underscores), so a grep for one spelling misses others; `grep -i` with the underscores stripped is what finds them all.
- **Related**: TD2-02 (same shape, FNV-1a); #5100 / #5469 (the same "one home in core" pattern for source scans).
- **Suggested Fix**: add `byroredux_core::hash` (new file `crates/core/src/hash.rs`) with `pub fn splitmix64_finalize(z: u64) -> u64` and `pub fn splitmix64(state: u64) -> u64` (the increment-then-finalise form `skill_use_emit` has). Callers: all nine sites above; `skill_use_emit::splitmix64` becomes a re-export or is deleted in favour of the core one, and `leveled_actor.rs:95` follows. `spt` and `scripting` already depend on `byroredux-core`. Keep each caller's seed step and float mapping local.

### TD2-2026-12-09-02: FNV-1a 64 has about eight production copies and two `Hasher` twins, again with no core home
- **Severity**: LOW
- **Dimension**: 2 Duplication
- **Location**: `crates/scripting/src/compatibility.rs:384` (`legacy_script_fingerprint`), `crates/scripting/src/translate/mod.rs:263` (`pex_fingerprint`), `crates/save/src/registry.rs:608-627` (`FnvHasher`), `byroredux/src/bench.rs:422-440` (`StableStateHasher`), `crates/plugin/src/esm/records/condition.rs:259-266` (`ConditionStringId::from_text`), `byroredux/src/asset_provider/script.rs:692`, `crates/spt/src/review.rs:21-60` (`Fnv1a`, whose doc says "The one definition"), `byroredux/src/cornell/mitsuba_export.rs:1073` (`fnv1a64`); also `byroredux/examples/hair_input_census.rs:85` and a test copy in `crates/renderer/src/vulkan/volumetrics/noise.rs:533`
- **Status**: NEW
- **Effort**: small
- **Description**: Byte-at-a-time FNV-1a 64 (offset `0xcbf29ce484222325`, prime `0x100000001b3`) is written in each place. Two of them sit in one crate and are byte-for-byte the same function under two names. Two more (`FnvHasher`, `StableStateHasher`) are the same `Hasher` wrapper built twice, each with a comment explaining why `DefaultHasher` is not used. The per-word FNV-style folds in `render/skinned.rs` (`pose_hash`, `mix_morph_weights`), `vulkan/caustic.rs` (`fold_caustic_key_*`) and `cell_loader/created.rs::mix_key` are a different hash (word-wise, `mix_key` rotates) and are not counted.
- **Evidence**:
  ```rust
  // crates/scripting/src/compatibility.rs:385
  pub fn legacy_script_fingerprint(bytes: &[u8]) -> u64 {
      let mut hash = 0xcbf2_9ce4_8422_2325u64;
      for byte in bytes { hash ^= u64::from(*byte); hash = hash.wrapping_mul(0x0000_0100_0000_01b3); }
      hash
  }
  // crates/scripting/src/translate/mod.rs:263  (same crate, same bytes -> same result)
  pub(crate) fn pex_fingerprint(bytes: &[u8]) -> u64 {
      const OFFSET: u64 = 0xcbf2_9ce4_8422_2325;  const PRIME: u64 = 0x0000_0100_0000_01b3;
      bytes.iter().fold(OFFSET, |hash, byte| (hash ^ u64::from(*byte)).wrapping_mul(PRIME))
  }
  // crates/save/src/registry.rs:608 vs byroredux/src/bench.rs:422: two `impl Hasher` FNV wrappers
  ```
- **Impact**: Two of these values reach disk or a stable key (`FnvHasher` is the save schema fingerprint, `legacy_script_fingerprint` is preserved evidence), so "stable across toolchains" is a property each copy asserts for itself. A shared type would carry one set of published test vectors (`spt::recon::split` already tests them for its own copy).
- **Related**: TD2-01.
- **Suggested Fix**: move `spt::review::Fnv1a` (it already has `field`, `u32`, `u64`, `f32`, `bytes`) into `byroredux_core::hash` with `impl std::hash::Hasher` and a `fnv1a_64(bytes: &[u8]) -> u64` free function, plus the published-vector test from `spt/src/recon/split.rs:167`. Callers: the eight production sites above (`ConditionStringId` and `script.rs` fold the case first and then call it). `spt::review` re-exports it. `save`, `plugin`, `renderer`, `scripting` and the bin all depend on core.

### TD2-2026-12-09-03: Four test scanners hand-write the "blank comments and literals" pass, and they already disagree on raw strings and nested comments
- **Severity**: LOW
- **Dimension**: 2 Duplication
- **Location**: `crates/nif/src/version_literal_tests.rs:116` (`strip_comments_and_strings`) and `:65` (`blank_test_gated_mods`), `byroredux/src/material_translate.rs:2899` (`strip_comments_and_literals`), `byroredux/src/cell_loader/water.rs:1415` (`strip_comments_and_strings`), `byroredux/src/save_io/registry_completeness_tests.rs:274` (`strip_test_gated_items` with its own `skip_literal_or_comment`); consolidation site `crates/core/src/source_scan.rs`
- **Status**: NEW (adjacent to closed #5469, which moved the cuts and two brace strippers into `source_scan`; this is the other contract, "blank, keep offsets")
- **Age**: water.rs copy bad7a630e (2026-09-20, #4500); material_translate copy 9d6fc4801 (2026-09-22, #4411); nif copy 72769b95a (2026-10-01, #5119)
- **Effort**: medium
- **Description**: `source_scan::strip_comments` removes comments and keeps literals whole. Three scanners need the opposite (blank comments and literal contents but keep every other byte, so an offset or line number still points at the source) and each wrote its own state machine. The registry guard wrote a fourth literal skipper for its item stripper. They differ in behaviour:
  - nif copy: handles raw strings with a hash count, nested block comments (`Block(usize)`).
  - material_translate copy: handles raw strings; a block comment ends at the first `*/` (not nested); a char literal is "a closing quote within 10 bytes".
  - water.rs copy: no raw strings, a block comment ends at the first `*/`, a char literal is told from a lifetime by two lookahead characters.
- **Evidence**:
  ```rust
  // crates/nif/src/version_literal_tests.rs:116
  enum State { Code, Line, Block(usize), Str, Char, Raw(usize) }   // nested + raw
  // byroredux/src/cell_loader/water.rs:1415
  enum St { Code, LineComment, BlockComment, Str, Char }           // neither
  // byroredux/src/material_translate.rs:2927  (block comment, not nested)
  while j + 1 < text.len() && !(bytes[j] == b'*' && bytes[j + 1] == b'/') { j += 1; }
  ```
- **Impact**: Each is a guard's front end. A raw string holding a `//` or a quote (the guards' own needle strings are the usual case) can desynchronise the water.rs copy and blank the rest of a function body, which turns a negative scan into a vacuous pass. #4411 and #7178 are both "a guard matched prose" stories; this is the same surface.
- **Suggested Fix**: add `source_scan::blank_comments_and_literals(src) -> String` (same length, newlines kept) built on the nif copy's state machine, and `source_scan::skip_literal_or_comment(bytes, i) -> Option<usize>` for the item stripper. Callers: the four sites above; `strip_comments` and `strip_test_modules` already contain the same skipping and can share it. `nif` depends on core; one unit-test pair in `source_scan.rs` (a raw string holding `//`, a nested comment) pins the contract.

### TD2-2026-12-09-04: Two DXGI block-geometry tables in `crates/bsa`; each was fixed for header-controlled overflow separately
- **Severity**: LOW
- **Dimension**: 2 Duplication
- **Location**: `crates/bsa/src/archive/extract.rs:367-390` (`fourcc_block`, `dxgi_block`) and `:308-364` (`dds_floor`); `crates/bsa/src/ba2.rs:1347-1410` (`pitch_or_linear_size_for`)
- **Status**: NEW
- **Age**: `dds_floor` dd50745c1 (2026-12-08), overflow fix ec5747bd0 (2026-12-09, #7955); `pitch_or_linear_size_for` overflow fix is #4656
- **Effort**: small
- **Description**: The BA2 DX10 reader synthesises a DDS header from a DXGI format and needs bytes per block; the BSA floor read parses a DDS header and needs bytes per block. Each wrote its own table, and the tables cover different formats.
- **Evidence**:
  ```rust
  // ba2.rs:1355  (block size only, no typeless)
  71 | 72 => Some(8), 74 | 75 => Some(16), 77 | 78 => Some(16), 80 | 81 => Some(8),
  83 | 84 => Some(16), 95 | 96 => Some(16), 98 | 99 => Some(16), _ => None
  // ba2.rs:1396  (bpp) 28|29|87|88|91 => 4, 56 => 2, 61 => 1, 10|11 => 8, 31 => 4
  // extract.rs:379  (edge, bytes)
  70..=72 | 79..=81 => (4, 8), 73..=78 | 82..=84 | 94..=99 => (4, 16),
  27..=29 | 87 | 88 | 90..=93 => (1, 4)        // no 56, 61, 10, 11, 31
  ```
  Both needed the same fix, a file-controlled size that overflows: #4656 widened the multiply in `pitch_or_linear_size_for`; #7955 added `checked_mul` to `dds_floor`. The renderer's `map_dxgi_format` (`vulkan/dds.rs:1097`) is a third table, but it also yields a Vulkan format and lives in another crate, so it is left out.
- **Impact**: A new DXGI format (a Starfield or Fallout 4 mod texture) has to be added to two tables, and the floor read silently reads such a file whole when only the BA2 table knows it, or the reverse for a header synthesis. The next overflow bug has two places to hide.
- **Suggested Fix**: one `dxgi_block_geometry(format: u32) -> Option<(u32 edge, u32 bytes)>` in a new `crates/bsa/src/dds_format.rs` covering the union (typeless included, plus 56/61/10/11/31 as `(1, n)`), used by `dds_floor` and `pitch_or_linear_size_for`; keep `fourcc_block` beside it. Both existing overflow tests keep passing against the shared table.

### TD2-2026-12-09-05: Half-float decode is written four ways; two copies skip Inf/NaN
- **Severity**: LOW
- **Dimension**: 2 Duplication
- **Location**: `crates/nif/src/import/mesh/decode.rs:7` (`half_to_f32`) wrapped by `crates/nif/src/blocks/tri_shape/mod.rs:100`; `crates/renderer/src/vulkan/cloud_noise/metrics.rs:207` (`half`); `crates/renderer/src/vulkan/sky_cube/filter/tests.rs:301-310` (closure); against `crates/renderer/src/vulkan/context/linear_capture.rs:440` (`half::f16::from_bits(bits).to_f32()`)
- **Status**: NEW
- **Effort**: trivial
- **Description**: The `half` crate is a workspace dependency (`Cargo.toml:223`) and `renderer` already uses it. `nif` hand-writes a 25-line binary16 decoder, and its doc comment says it is "re-declared so `import/mesh.rs` doesn't depend on a `pub(crate)` export", while `tri_shape` re-wraps it with a doc that says the opposite way round (#945). Two renderer test and metrics paths hand-roll a shorter decoder.
- **Evidence**:
  ```rust
  // renderer/src/vulkan/cloud_noise/metrics.rs:207  and  sky_cube/filter/tests.rs:301
  let exponent = i32::from((bits >> 10) & 31);  let mantissa = f32::from(bits & 1023);
  if exponent == 0 { mantissa * 2.0f32.powi(-24) } else { (1.0 + mantissa / 1024.0) * 2.0f32.powi(exponent - 15) }
  // exponent == 31 (Inf/NaN) is read as 2^16 * (1 + m/1024), a finite number
  // renderer/src/vulkan/context/linear_capture.rs:440
  let value = half::f16::from_bits(bits).to_f32();
  ```
- **Impact**: The two renderer copies turn an Inf or NaN texel into a large finite number, which a metrics or filter test would then average as data. The nif pair carries two doc comments that describe each other as the canonical one.
- **Suggested Fix**: replace the two renderer copies with `half::f16::from_bits(bits).to_f32()` (no new dependency). In `nif`, either do the same (add `half` to `crates/nif/Cargo.toml`) or keep `import::mesh::half_to_f32` as the one function and delete the `tri_shape` wrapper by pointing `bs_geometry.rs:34` and `collision/shape_mesh.rs:214` at it.

### TD2-2026-12-09-06: The cloud deck's noise repeats the fog noise's Perlin recipe and its own thread-per-core loop
- **Severity**: LOW
- **Dimension**: 2 Duplication
- **Location**: `crates/renderer/src/vulkan/cloud_noise/generate.rs:36-52` (`base_texel`), `:74-91` (`volume`); `crates/renderer/src/vulkan/volumetrics/noise.rs:143-170` (`generate_density_noise`)
- **Status**: NEW
- **Age**: 3592dd30c (2026-12-08)
- **Effort**: small
- **Description**: Two things. (a) The three-octave Perlin sum and the Worley "billow" seed are character-for-character the same in both generators: periods 4, 8, 16, seeds `0x243f_6a88`, `0x85a3_08d3`, `0x1319_8a2e`, weights `0.571_428_6 / 0.285_714_3 / 0.142_857_1`, billow seed `0xa409_3822`. The new module's doc says it is "built from that module's primitives", but only the primitives are shared, not the recipe. (b) `generate.rs::volume` is a second volume-filling loop: fog's `generate_density_noise` is the single-threaded triple loop, cloud's is `std::thread::scope` with `available_parallelism()` chunks. The fog volumes are the 10^7-hash boot stall the #2231 memo comment describes, and they would take the cloud loop.
- **Evidence**:
  ```rust
  // volumetrics/noise.rs:158  (fog base density)
  let perlin = tileable_perlin(uvw, 4, 0x243f_6a88) * 0.571_428_6
      + tileable_perlin(uvw, 8, 0x85a3_08d3) * 0.285_714_3
      + tileable_perlin(uvw, 16, 0x1319_8a2e) * 0.142_857_1;
  let billow = 1.0 - tileable_worley(uvw, 4, 0xa409_3822);
  // cloud_noise/generate.rs:37  (cloud base, R and the Perlin half of Perlin-Worley)
  let perlin = tileable_perlin(uvw, 4, 0x243f_6a88) * 0.571_428_6
      + tileable_perlin(uvw, 8, 0x85a3_08d3) * 0.285_714_3
      + tileable_perlin(uvw, 16, 0x1319_8a2e) * 0.142_857_1;
  let billows = billow_fbm(uvw, 4, 0xa409_3822);
  ```
  Secondary: `scenario_6_nothing_else_builds_a_pool_or_a_background_thread` (`byroredux/src/worker_pool/tests.rs:464`) looks for `ThreadPoolBuilder`, `thread::Builder` and `thread::spawn`; `thread::scope` plus `scope.spawn` is outside those needles, and the loop sizes itself by all cores where the pool's rule is "half the available parallelism". It blocks and joins in place, so it is not a leaked background thread, but the guard's stated property ("background CPU work has one home") is not what it checks.
- **Impact**: The fog volume bytes are pinned (`the_fog_volumes_are_byte_identical_to_the_pinned_ones`), so the shared octave sum cannot drift in fog alone, but nothing stops the cloud copy from being retuned and the two recipes parting silently. The fog generator stays serial.
- **Suggested Fix**: `pub(crate) fn perlin_fbm3(uvw) -> f32` (the exact weights above) in `volumetrics/noise.rs`, called from both; and move `volume()` there as `fill_volume(size, texel)` so `generate_density_noise` can use it (its output is pinned, so the byte test proves the move). If the thread use is meant to stay, add `thread::scope` to the guard's needle list with `cloud_noise/generate.rs` as the one stated exception.

### TD2-2026-12-09-07: Three leveled-list walks each decide "chance none" their own way; the #7830 fix reached one
- **Severity**: LOW
- **Dimension**: 2 Duplication
- **Location**: `crates/plugin/src/equip.rs:1136` (`pick_leveled_actor`), `:1420` (`walk_leveled_items`), `:1210-1290` (`expand_leveled_list`); `crates/plugin/src/esm/records/container.rs:99` (`LeveledList::effective_chance_none`)
- **Status**: NEW
- **Age**: `pick_leveled_actor` 97de2b987 (2026-12-08); the LVLG fix 152513b7f (2026-12-09)
- **Effort**: small
- **Description**: `LeveledList` is one struct for LVLI, LVLN, LVLC and LVSP, and #7830 made `effective_chance_none(globals)` the way to read its chance, because a `LVLG` GLOB replaces `LVLD`. The commit changed the loot walker (`walk_leveled_items`) only. The creature picker, added a day earlier, still reads the raw field. `expand_leveled_list` ignores it on purpose (documented, for stable gear). That makes three walks with three answers, two of which share a type with an LVLG field.
- **Evidence**:
  ```rust
  // equip.rs:1136  pick_leveled_actor (placed LVLC / LVLN)
  if list.chance_none > 0 && roll() % 100 < u64::from(list.chance_none) { return None; }
  // equip.rs:1420  walk_leveled_items (LVLI loot)
  if list.effective_chance_none(globals) >= 100 || ...
  ```
  Measured on the installed masters (raw record walk, LVLG sub-records per record type): FalloutNV.esm LVLC 0 of 343, LVLN 0 of 365, LVLI 37 of 2738; Fallout3.esm LVLC 0 of 60, LVLN 0 of 89, LVLI 30 of 972.
- **Impact**: Latent. No vanilla LVLC or LVLN names an LVLG, so today nothing differs on screen. A mod or a future DLC that authors one on a creature list gets its LVLD read instead, and the placed-creature path (which has a `World`) never sees the Scrounger-style override. Not promoted to MEDIUM: the divergent-fix pattern is present (one walk fixed, one not) but there is no data that reaches it.
- **Suggested Fix**: give `LeveledList` one `rolls_nothing(&self, globals: &dyn Fn(u32) -> Option<f32>, roll: &mut impl FnMut() -> u64) -> bool` beside `effective_chance_none`; `pick_leveled_actor` takes a `globals` argument (its caller `leveled_actor::actor_spawn` has the `World` and can pass `scripting::globals::live_value`), `walk_leveled_items` keeps its deterministic `>= 100` test through `effective_chance_none`. Leave `expand_leveled_list` as is and state in its doc that it does not roll.

### TD2-2026-12-09-08: Three SpeedTree examples each rebuild "does this texture exist" and "read this tree's `.spt`" over a game's archives
- **Severity**: LOW
- **Dimension**: 2 Duplication
- **Location**: `crates/spt/examples/spt_review.rs:47-69` (`Source`), `crates/spt/examples/spt_compare.rs:90-130` (`Source`), `crates/spt/examples/spt_census.rs:75-90` (closure); consolidation site `crates/spt/examples/common/corpus.rs`
- **Status**: NEW
- **Age**: spt_review b598694ad (2026-12-09)
- **Effort**: trivial
- **Description**: `common/corpus.rs` already holds `open_all`, `extract_from`, `speedtree_records`, `tree_record`, `billboard_path`. The three examples each add the same two accessors next to it.
- **Evidence**:
  ```rust
  // spt_review.rs:61 and spt_compare.rs:120
  fn definition(&self, model: &str) -> Vec<u8> { extract_from(&self.meshes, &format!("trees\\{model}.spt")) }
  // spt_review.rs:65, spt_compare.rs:101, spt_census.rs:77
  let path = format!("textures\\{}", path.to_ascii_lowercase());
  self.textures.iter().any(|a| a.contains(&path))
  ```
- **Impact**: Small. Three example files, so no production effect; the rule "a path a record names is lowered and looked up under `textures\`" is spelled three times in code that decides the owner's review verdicts.
- **Suggested Fix**: in `common/corpus.rs` add `pub fn definition(meshes: &[BsaArchive], model: &str) -> Vec<u8>` and `pub fn texture_exists(textures: &[BsaArchive], path: &str) -> bool`; the three call sites become one-liners. `spt_billboard_census.rs:396` has the same `trees\{stem}.spt` format and can take the first.

### TD2-2026-12-09-09: A scalar `lerp` is written twice in the bin (`fog.rs`, `systems/weather.rs`) next to the helper that was made to end this
- **Severity**: LOW
- **Dimension**: 2 Duplication
- **Location**: `byroredux/src/fog.rs:331` (`lerp`), `byroredux/src/systems/weather.rs:89` (`lerp1`); home `byroredux/src/helpers.rs:21` (`lerp_f32x3`)
- **Status**: NEW
- **Age**: weather.rs 2bdbc365f (2026-05-12), fog.rs 94ded998b (2026-07-28)
- **Effort**: trivial
- **Description**: `helpers.rs` explains why the bin has its own `a + (b - a) * t` (glam 0.33.11's `FloatExt::lerp` is `a * (1 - t) + b * t`, not bitwise-identical, and golden-frame captures depend on it) and says it replaced "the three per-file copies". The scalar form was left in two files, under two names. Renderer `volumetrics/noise.rs:62` has a third, in another crate and for a different formula use, which is left alone.
- **Evidence**:
  ```rust
  // byroredux/src/fog.rs:331
  fn lerp(a: f32, b: f32, t: f32) -> f32 { a + (b - a) * t }
  // byroredux/src/systems/weather.rs:89
  #[inline] fn lerp1(a: f32, b: f32, t: f32) -> f32 { a + (b - a) * t }
  ```
- **Impact**: The golden-frame reason for one formula applies to scalars too; a future change to either file's formula is invisible to the other.
- **Suggested Fix**: add `pub(crate) fn lerp_f32(a, b, t)` beside `lerp_f32x3` (and let `lerp_f32x3` call it), replace both private fns.

---

### Dimension 3: Stale docs and comments

### TD3-2026-12-09-02: Comments in five files still name the REFR XATO / XTXR producers that #7944 deleted, and three deleted symbols
- **Severity**: LOW
- **Dimension**: 3 Stale docs
- **Location**: `byroredux/src/cell_loader/spawn/mesh_instance.rs:329,378-379,510-518,535,2001-2020,2237`;
  `byroredux/src/cell_loader/refr.rs:83,101`; `crates/nif/src/import/material/mod.rs:473`;
  `crates/nif/src/import/types/material.rs:713-718`; `crates/plugin/src/esm/records/mswp.rs:43`;
  `crates/plugin/src/esm/cell/base_objects.rs:119-125`
- **Status**: NEW for the comments. The dead overlay fields and their `pick` routing are Existing: #7954 (OPEN), which does
  not mention comments or the nif/plugin files.
- **Age**: 49df86404 (#7944), 2026-12-09
- **Effort**: small (comment-only, one file per commit)
- **Description**: #7944 removed the XATO / XTXR walker reads, `apply_slot_swap`, `merge_from_texture_set`, and
  `TXST_FLAG_MODEL_SPACE_NORMALS`. The comments above still describe them as the live source of overlay slots:
  - `mesh_instance.rs:515-518,2003,2020` calls `apply_slot_swap` "always lands slot 5 in `env_mask`", and `:510` names
    `merge_from_texture_set`. Neither function exists.
  - `base_objects.rs:123` (`DecalData` doc) says the DNAM sibling "IS consumed (`TXST_FLAG_MODEL_SPACE_NORMALS` in
    `byroredux/src/cell_loader/refr.rs`)". The const is gone and no production reader of the REFR-side flag remains.
  - `nif/import/material/mod.rs:473` and `types/material.rs:713-718` say the overlay resolves an `XTXR` slot through
    `shader_type`. No XTXR is parsed.
  - `mswp.rs:43` names an "XATO MNAM-only TXST case" that no longer reaches the loader.
  - `mesh_instance.rs:378-379,535` and `refr.rs:83,101` say the wire-slot picks are "the TXST/XTXR path".
- **Evidence**: `git show 49df86404 --stat`; `grep -rnw "apply_slot_swap\|merge_from_texture_set\|TXST_FLAG_MODEL_SPACE_NORMALS" crates byroredux --include=*.rs` returns only comments.
- **Impact**: A reader looking for who fills `env_mask` or the wrinkle pick follows a producer that was deleted.
- **Suggested Fix**: Fold the comment edits into the #7954 cleanup for `refr.rs` / `mesh_instance.rs`; rewrite the
  nif, plugin and `base_objects.rs` ones now (the `DecalData` paragraph can lose its "asymmetry" sentence).

### TD3-2026-12-09-03: `populate_archetype_idles` is named as the live idle-clip builder in two places after #7720 made clips lazy
- **Severity**: LOW
- **Dimension**: 3 Stale docs
- **Location**: `docs/engine/scripting.md:1651-1652`; `byroredux/src/systems/archetype_idle.rs:3` (module doc)
- **Status**: NEW
- **Age**: 3c9951abe (#7720, 2026-12-09) deleted the function and updated `memory-budget.md` and the PRD only
- **Effort**: trivial
- **Description**: Both say `populate_archetype_idles` resolves every third-person `MT` entry once per world into
  `ArchetypeIdleClips` ("50 of the 556 entries"). `memory-budget.md:745-752` records the replacement: `prepare_archetype_idles`
  only readies the resource and `archetype_idle_system` plus the frame's actor-graph step build one entry on first need.
  No `fn populate_archetype_idles` exists.
- **Evidence**: `grep -rn "fn populate_archetype_idles" crates byroredux` is empty.
- **Impact**: The scripting doc describes an eager once-per-world build the engine no longer does.
- **Suggested Fix**: Point both at `asset_provider::prepare_archetype_idles` and the on-first-need build; keep the
  "50 of 556 resolve" figure only if it is still true of the lazy path.

### TD3-2026-12-09-04: `session_plugin_list` was inserted under `reassert_session_plugins`'s doc block
- **Severity**: LOW
- **Dimension**: 3 Stale docs
- **Location**: `byroredux/src/save_io/live_load.rs:1277-1297` (`reassert_session_plugins`, `session_plugin_list`)
- **Status**: NEW (the CI range check covers only each push; this one is found by `python3 scripts/check-rust-doc-owners.py 325a9f05f HEAD`)
- **Age**: e439f8f9a (#7856), 2026-12-09
- **Effort**: trivial
- **Description**: The block "The plugins the running session loaded ... `None` before any cell or worldspace loaded"
  describes `session_plugin_list` (the fn that returns `Option<(Vec<String>, String)>`), yet it sits above
  `reassert_session_plugins`, whose own doc ("The restore put the save's own cell context back ...") follows it. The
  fn at `:1293` has no doc.
- **Evidence**: the script's one line: "`reassert_session_plugins` picked up documentation from `session_plugin_list`".
  It reports nothing else over the range.
- **Impact**: Two contracts concatenated on the wrong fn; the one that matters for the load path is on the reader-facing helper.
- **Suggested Fix**: Move the first paragraph down to `session_plugin_list`.

### TD3-2026-12-09-05: `game-loop.md` and `pipeline-overview.md` still describe the pre-`boot/` file layout
- **Severity**: LOW
- **Dimension**: 3 Stale docs
- **Location**: `docs/engine/game-loop.md:3,16,21` (intro, "Currency note", "CLI entry points"); `docs/engine/pipeline-overview.md:133-136`
- **Status**: NEW
- **Age**: game-loop.md currency note dated 2026-08-25; the layout moved with the `boot/` split
- **Effort**: small
- **Description**:
  - `game-loop.md` says the loop "lives in `byroredux/src/main.rs`", that CLI args are "parsed inline in `main.rs` (scanning
    `effective_args()`)", and that its names were "checked against `main.rs`". `main.rs` has zero `effective_args` references;
    `fn main` (`main.rs:214`) forwards to `boot::run()`, and the parsing is `boot/cli.rs` and `boot/mod.rs`. `pipeline-overview.md:176`
    already admits the doc "is due a refresh".
  - `pipeline-overview.md:133-136` lists the per-stage files as `early.rs`, `update.rs`, `post_update.rs`, `physics.rs`, `late.rs`.
    `update.rs` does not exist (`boot/schedule/update/mod.rs` plus a directory); `pre_physics.rs` is not listed.
- **Evidence**: `ls byroredux/src/boot/schedule`; `grep -c effective_args byroredux/src/main.rs` is 0.
- **Impact**: The schedule table the guard polices is right; the prose around it sends a reader to the wrong files.
- **Suggested Fix**: Re-point the three `main.rs` claims at `boot/cli.rs` / `boot/mod.rs`, refresh the currency date,
  and correct the stage-file list.

### TD3-2026-12-09-06: `animation.md` intro still lists "the KFM-driven state machine" as part of the runtime
- **Severity**: LOW
- **Dimension**: 3 Stale docs
- **Location**: `docs/engine/animation.md:7`
- **Status**: NEW (#7884 fixed only `:256-262`; #7924 closed the status docs)
- **Age**: 621f56e3f deleted `crates/nif/src/kfm.rs` and `AnimationController` (#3886)
- **Effort**: trivial
- **Description**: The intro lists "players, blending, interpolation, the KFM-driven state machine" under
  `byroredux-core::animation`. The same file's status table (`:27`) says the state machine is **None**, and `:256-262` says no
  KFM parser or controller is kept.
- **Evidence**: `sed -n 7p docs/engine/animation.md` vs `:27`.
- **Impact**: The first paragraph contradicts the table a few lines below.
- **Suggested Fix**: Drop the clause.

### TD3-2026-12-09-07: Two docs name `GpuRayBudget` through a stale anchor and non-GLSL word names
- **Severity**: LOW
- **Dimension**: 3 Stale docs
- **Location**: `docs/engine/radiance-cache.md:35`; `docs/engine/shader-pipeline.md:932` (descriptor-set table, binding 1/11)
- **Status**: NEW
- **Age**: radiance-cache.md written 2026-12-07 (fe132e7cd)
- **Effort**: trivial
- **Description**:
  - `radiance-cache.md:35` links "Shader Pipeline § GpuRayBudget" to `shader-pipeline.md#gpumaterial--444-bytes-ssbo-set-1-binding-13`.
    That anchor is the `GpuMaterial` heading, which is now "448 bytes" (`shader-pipeline.md:696`), so the link is dead and
    it never pointed at `GpuRayBudget`. A stale struct size inside an anchor that the size guard (which scans prose) does not see.
  - `shader-pipeline.md:932` lists the RT-LOD telemetry words as `lodFragments`, `lodBin0..3`, `reflectionTraced`,
    `reflectionLodCulled`, `giTraced`, `giLodCulled`, `cacheResolved`, `cacheMisses`. The shader block
    (`include/bindings.glsl:411-433`) names them `rtLodFragments`, `rtLodBin0..3`, `rtReflectionTraced`, `rtReflectionLodCulled`,
    `rtGiTraced`, `rtGiLodCulled`, `rtCacheResolved`, `rtCacheMisses` (the first nine words use the GLSL names, the last eleven the Rust field names).
  - The count (20 u32, 80 B) and the word order are right.
- **Evidence**: `grep -n "444-bytes" docs/engine/*.md`; `bindings.glsl:421-432`; `ray_budget.rs:41-71`.
- **Impact**: Anyone searching the shader for the documented word names finds nothing.
- **Suggested Fix**: Add a `### GpuRayBudget` heading (or link the table row) and use the `rt`-prefixed names in the row.

### TD3-2026-12-09-08: `sneak-detection.md` §7 "Today" column names three deleted sight tests as current, in a BUILT doc
- **Severity**: LOW
- **Dimension**: 3 Stale docs
- **Location**: `docs/engine/sneak-detection.md:376-382,405-425` (§5 "replaces ... at HEAD", §7 table column "Today (HEAD `00472c4a1`)")
- **Status**: NEW
- **Age**: PRD SHIPPED 2026-11-19; the table is the Phase 0 plan
- **Effort**: trivial
- **Description**: `actor_detects`, `actor_sees_corpse`, `in_sight`, `actor_has_line_of_sight` and `crime.rs:72` exist nowhere
  (`detection::detects`, `detection::sees` and `crime::witnesses` do). The section opens "Built in Phase 2: ... the count still on a sight
  test of its own is zero", then the table reads as the current state.
- **Evidence**: `grep -rn "fn actor_detects\|fn actor_sees_corpse\|fn in_sight" byroredux` is empty.
- **Impact**: The doc cites functions an auditor will not find; the "Today" column reads as a bug list.
- **Suggested Fix**: Retitle the column "At Phase 0 (HEAD `00472c4a1`)" and italicise the retired names, or drop the column.

### TD3-2026-12-09-10: The engine index and design-doc status headers lag the code in four places
- **Severity**: LOW
- **Dimension**: 3 Stale docs
- **Location**: `docs/engine/index.md` (no rows for `radiance-cache.md`, `locomotion-baseline.md`, `xwma-phase0-findings.md`;
  `:73` worker-pool row); `docs/engine/stream-boundary-state-continuity.md:3`; `docs/engine/worker-pool.md:3`
- **Status**: NEW (the status guard `engine_index_agrees_with_design_status_headers` covers six pages only)
- **Age**: radiance-cache.md 2026-12-07, locomotion-baseline.md 2026-12-02, xwma-phase0-findings.md 2026-11-24
- **Effort**: trivial
- **Description**:
  - Three `docs/engine/*.md` files have no index row (`for f in docs/engine/*.md` against `index.md`). Other docs link all three.
  - `stream-boundary-state-continuity.md` is "PROPOSED (2026-08-23). No code lands from this document by itself". The
    design is built: `byroredux/src/cell_loader/stream_snapshot.rs` (1 389 lines, "Design authority" is this doc) and a dozen
    `Fix #` commits through #7857 (2026-12-09) edit it. The index row also says PROPOSED.
  - `worker-pool.md` header is "DRAFT (2026-12-07); Phases 1 to 4 built"; `index.md:73` says "DRAFT (2026-12-06)", and the PRD and ROADMAP say SHIPPED 2026-12-07.
- **Evidence**: see above; `git log -6 -- docs/engine/stream-boundary-state-continuity.md`.
- **Impact**: An auditor reading the index treats a built subsystem as unbuilt, and cannot find the cache design from it.
- **Suggested Fix**: Add the three rows; set the stream-boundary status to what is built; align the worker-pool row with its header.

### TD3-2026-12-09-11: Repository docs cite user-global memory notes as if they were repo files
- **Severity**: LOW
- **Dimension**: 3 Stale docs
- **Location**: `docs/engine/{nifal,watal,exal,physal,nif-engine-translation-layer}.md` (`format_abstraction.md`), `docs/engine/material-abstraction.md:40`
  (`feedback_format_translation.md`), `docs/engine/lighting-from-cells.md:564` (`cell_record_structure.md`), `docs/engine/scripting.md:3505`
  (`papyrus_reference.md`, `papyrus_events_catalog.md`, `scripting_as_ecs.md`), `docs/engine/packal.md:119,200` (`ai_packages_procedures.md`),
  `docs/engine/charal-skyrim-ruleset.md:79` (`perk_entry_points.md`)
- **Status**: NEW
- **Effort**: small
- **Description**: These are `~/.claude` memory files; they are not in the tree (the gate lists each as an unresolved basename).
  A contributor or CI reader cannot open them, and the design rules they carry (GameVariant pattern, no per-game shader branches)
  are not stated where the docs cite them.
- **Evidence**: gate "ADVISORY (deleted-file refs)" output; `git ls-files | grep format_abstraction` is empty.
- **Impact**: Dangling references; some are the only citation of a rule the architecture relies on.
- **Suggested Fix**: Replace each with the in-repo owner (`docs/engine/architecture.md`, the PRD or `CLAUDE.md`), or italicise as "(private note)".

### TD3-2026-12-09-12: History-narrating comments (#6719 rule) concentrate in four more files
- **Severity**: LOW
- **Dimension**: 3 Stale docs
- **Location**: `crates/plugin/src/esm/records/misc/water.rs` (40 lines), `crates/nif/src/blocks/dispatch.rs` (37),
  `crates/plugin/src/esm/records/weather.rs` (29), `crates/renderer/src/mesh/geometry_ssbo.rs` (11; touched by 44973ee6b, 2026-12-09)
- **Status**: NEW (the 11-15 batch #6974 and 11-28 batch #7511 named other files; none of these four)
- **Age**: older than the window except `geometry_ssbo.rs`
- **Effort**: small per file, comment-only diffs
- **Description**: A narrow match ("Pre-fix", "Pre-#N", "used to", "previously", "formerly", "the first fix") over comment lines
  gives the counts above. Examples: `water.rs:11` "Pre-fix every XCWT reference dangled at cell load", `:632` "These fields were
  previously discarded"; `dispatch.rs:55` "Previously aliased to plain NiNode, dropping...", `:205` "Pre-#838 BSLODTriShape was routed
  through...", `:296` "Pre-#717 these were in the PPLighting arm", `:441` "Pre-fix 625 vanilla instances"; `weather.rs:22`
  "Pre-fix the constants below were ...", `:841` "used to require touching ten ...";
  `geometry_ssbo.rs:254,405,598,1368,1458,1692` ("used to be inseparable", "the pre-#3372 behaviour", "Pre-fix this re-copied both").
  Also in the window: `crates/core/src/ecs/resources/telemetry.rs:285,913,1266` ("This doc previously ...", "used to surface only as a warn").
- **Evidence**: `grep -nE "Pre-fix|Pre-#[0-9]+|used to |previously" <file>`; counts at b83efe25f.
- **Impact**: Comments carry issue history `git log` already holds; the live rule is harder to find.
- **Suggested Fix**: Per file, rewrite to the current rule plus the issue number after searching for tests that pin comment text. Not a bulk sweep.

### Dimension 4: Audit-finding rot

### TD4-2026-12-09-01: Two audit skills backtick runtime file names that no repo file carries (`boot.toml`, `launcher-boot.toml`)
- **Severity**: LOW
- **Dimension**: 4 Audit-finding rot
- **Location**: `.claude/commands/audit-mods/SKILL.md:74`; `.claude/commands/audit-tooling/SKILL.md:83` (twice `boot.toml`, once `launcher-boot.toml`)
- **Status**: NEW (handed over by Dim 3 from `_audit-validate.sh`'s deleted-basename advisory; no issue found by searching "boot.toml skill italic")
- **Age**: lines added by the 12-07 and 12-09 re-syncs (#7746 `3c2f86a63`, #7881 `ae38f67d2` prose); not a regression of an earlier finding
- **Effort**: trivial
- **Description**: `boot.toml` and `launcher-boot.toml` are files the launcher and `byroredux --import-load-order --write` create at run time, in the
  user's install. `git ls-files | grep -c boot.toml` is 0, so a backticked name asserts "a file exists in the tree right now" (Path-Reference Convention in
  `_audit-common.md`) and the gate lists all four as unresolved basenames. The same skills already italicise the same names elsewhere
  (`audit-mods/SKILL.md:74` has *launcher-boot.toml* in italics; `audit-mods/SKILL.md:69` and `audit-tooling/SKILL.md:88` use the bare name in plain text).
- **Evidence**: `_audit-validate.sh` output, `/tmp/audit/tech-debt/d3_validate_full.txt` lines 9-12; `grep -n 'boot\.toml' .claude/commands/*/SKILL.md`.
- **Impact**: Advisory noise on every validator run, which hides a real deleted-file reference when one appears (the gate prints 56 such refs across `docs/`).
- **Related**: Dim 3 `TD3-2026-12-09-11` (the same advisory class in `docs/engine`)
- **Suggested Fix**: Put the four names in italics (`*boot.toml*`, `*launcher-boot.toml*`), or write `` `<data dir>/boot.toml` `` if a path form is wanted.

### TD4-2026-12-09-02: `audit-concurrency` records the lock-order lane as clean from a 2026-11-23 measurement; CI shows it red since #7837, and the counts have moved
- **Severity**: LOW (the sentence carries a date, and the skill's own First step would catch the red; it has not yet misled a run)
- **Dimension**: 4 Audit-finding rot
- **Location**: `.claude/commands/audit-concurrency/SKILL.md:249` ("Measured 2026-11-23 at 901d899e7 ... `-p byroredux-scripting --lib` is green (1492 passed, 11 ignored) and `-p byroredux --bin byroredux` is green (4136 passed, 132 ignored), so the lane is clean on both. The last red states were ...")
- **Status**: NEW for the skill text. The red test itself is not in this finding: CI run 48397546657 (`ci_failed.log`) fails
  `inventory::tests::a_non_playable_item_is_not_listed_and_stays_on_its_source` on an `Inventory` -> `EquipmentSlots` -> `Inventory` cycle
  (`crates/core/src/ecs/lock_tracker.rs:516`); the test came in with 86e8a2f8b (Fix #7837, closed, merged before the re-sync base 4d8be3be9). No open or closed issue
  names that cycle (searched "lock order Inventory EquipmentSlots", "detector"); #7468 is the earlier `worn_form` direction of the same pair. Whoever owns the CI red should file it; Dim 9/CI owns it, not this dimension.
- **Age**: sentence 2026-11-23; the cycle landed with 86e8a2f8b, 2026-12-09
- **Effort**: trivial (a measured sentence), once the cycle itself is fixed
- **Description**: The skill's "last red states" list ends at #7063 and #7093 and concludes "the lane is clean on both". Two parts of that no longer hold:
  1. The detector step is red at the audit's own commit lineage (a new third `Inventory` / `EquipmentSlots` direction), so "clean" is wrong for the current tree.
  2. The figures are off: CI's plain run of `byroredux` has **4755 passed, 191 ignored** against the skill's 4136 / 132 (+15% passed, +45% ignored); the scripting lib has 1635 / 11 against 1492 / 11 (+10%).
- **Evidence**: `/tmp/audit/tech-debt/ci_failed.log` (`test result: FAILED. 4754 passed; 1 failed; 191 ignored` for the detector run; the plain run 4755 / 191); skill line 249.
- **Impact**: An auditor who trusts "clean on both" treats a detector failure as noise or as their own change; the 2026-11-14 to 2026-11-23 red lane (98aa53db9 to 4c1d54cc0) is the case the skill's own text says to take seriously.
- **Related**: TD9-2026-12-09-02 (the test itself), #7468 (CLOSED, same lock pair, other direction), #7837 (CLOSED, source of the test)
- **Suggested Fix**: Drop the green figures (the skill already says "re-run the First step") or re-measure them once the cycle is fixed, and add the new `Inventory` / `EquipmentSlots` cycle to the "last red states" list with its issue number.

### Dimension 6: Stubs and placeholders

### TD6-2026-12-09-01: `AnimationClip::derived_motion` and its four `MOT-DATA` types are never written, and the doc names a builder that does not exist
- **Severity**: LOW
- **Dimension**: 6 Stubs and placeholders
- **Location**: `crates/core/src/animation/types.rs:260-335` (`DerivedMotionRecord`, `DisplacementSource`, `CapsuleDrivingSpan`, `CapsuleDrivingSource`, the `Default` impl), `crates/core/src/animation/types.rs:404-407` (the `derived_motion` field); 54 `derived_motion: None` literals (24 outside test files and `animation/mod.rs`, whose 26 are in its test module) in `byroredux/src/{anim_convert,player_body,scene/nif_loader,asset_provider/{animation,actor_graph},systems/{cinematic,door,animation,vats_anim},debug_load,npc_spawn/resumable/mod,cell_loader/spawn}.rs`, `crates/core/src/animation/{mod,registry}.rs`, `crates/scripting/src/obscript_anim.rs`, `crates/save/src/validate.rs`
- **Status**: NEW (related open tracking issue: #7435, the natural-movement PRD; the uncompiled consumers are TD8-2026-12-09-02)
- **Age**: d20818e7c (2026-12-07), made to compile again by acb2ded87 / 9f0da8c35 (2026-12-08)
- **Effort**: small
- **Description**: The field doc says "Computed once at import by `build_derived_motion_record`". `grep -rn build_derived_motion_record` finds only that doc line; the function does not exist. No production code builds a `DerivedMotionRecord` (the only constructor is `Default`, which nothing calls) or sets `derived_motion` to anything but `None`. The one reader is `byroredux/src/systems/transition.rs:162-163` (`from_clip.derived_motion`, `to_clip.derived_motion`), and that file is not in any `mod` tree (TD8-2026-12-09-02). So the field costs an `Option<DerivedMotionRecord>` slot and a `derived_motion: None` line in every `AnimationClip` literal, and the 2026-12-08 CI break (`missing derived_motion field in several AnimationClip initializers`) came from exactly that. The whole `MOT-DATA` data model sits in compiled core code with zero producers and zero live readers.
- **Evidence**: `grep -rnw "DerivedMotionRecord" crates byroredux --include=*.rs` returns the definition, its `Default` impl, one re-export (`crates/core/src/animation/mod.rs:39`) and nothing else. `grep -rn "derived_motion" ... | grep -v "derived_motion: None"` returns the field definition and the two reads in the uncompiled `transition.rs`.
- **Impact**: A public core API (the field is `pub`, the types are re-exported) that looks populated and is not. Anyone adding a consumer will read `None` for every clip. Each new `AnimationClip` literal must carry the dead field (54 sites).
- **Related**: TD8-2026-12-09-02, TD8-2026-12-09-02 (uncompiled `systems/gait.rs`, `systems/transition.rs`, empty `register_pre_physics_systems`), #7435, `docs/prd/character-movement.md` §5.3 (`MOT-DATA`)
- **Suggested Fix**: Either land the producer (`build_derived_motion_record` at clip import, with the movement work) or take the field and the four types out until it lands, and rename the doc line to say "not yet built". If the movement phases are close, at least change the doc so it does not name a function that is not there.

### TD6-2026-12-09-02: `ScriptRegistry` has no production registration, so the third leg of `attach_scpt_script` can never fire, and three docs still describe a registered spawner
- **Severity**: LOW
- **Dimension**: 6 Stubs and placeholders
- **Location**: `crates/scripting/src/registry.rs:60-110` (`ScriptRegistry::register`, `ScriptSpawnFn`), `byroredux/src/cell_loader/references/attach.rs:100-125, 446-475` (lookup and spawn leg), `byroredux/src/boot/world.rs:595-620` (empty resource), `docs/engine/scripting.md:2297-2299`
- **Status**: NEW (the demo registration was retired by closed #2191; the leftover empty path and the stale docs were not followed up)
- **Age**: #2191 retired the one entry; the empty registry is unchanged since
- **Effort**: small
- **Description**: `boot/world.rs` builds `ScriptRegistry::new()` and inserts it empty (the #2191 comment: "boot no longer seeds it"). `grep -rn "\.register(\"" crates byroredux` finds only `registry.rs`'s own unit tests; `papyrus_demo::register_spawners` no longer exists (`grep` finds comments only). So `registry.lookup(&script.editor_id)` in `attach.rs:458` always returns `None`, the `spawn_fn(world, entity)` call at `attach.rs:468` is never reached, and the `log::trace!` at 460 fires for every `SCPT` on every cell load. The M47.3 bytecode runtime and `attach_legacy_obscript_program` (the `translated` value) carry the whole load. The prose has not caught up: `docs/engine/scripting.md:2297` says "Today exactly **one** hand-written spawner is registered: `defaultRumbleOnActivate` (`register_spawners` in `papyrus_demo/mod.rs`)", the `attach.rs` doc at 106-113 says "~1 256 / 1 257 vanilla FO3 scripts unregistered ... ~5 R5-prototype scripts", and the `boot/world.rs:614` comment says the registry stays empty "until the M47.2 `SCTX` Obscript recognizer lands" (M47.2 and M47.3 have shipped).
- **Evidence**: `boot/world.rs:615-620` `let script_registry = ScriptRegistry::new(); ... insert_resource(script_registry);` with no `.register` between; `registry.rs:77 pub fn register` has only test callers.
- **Impact**: A resource, a lookup per script attach and a documented extension point that nothing uses; the docs tell a reader a spawner exists. Low risk: the miss path is correct and quiet.
- **Related**: #2191 (closed), TD3 (doc rot half of this finding), `byroredux/src/cell_loader/references/synth_child.rs:1045` (second comment that routes through the registry)
- **Suggested Fix**: Decide whether the editor-id spawner path is an extension point worth keeping (the mod-override story in `scripting.md:2294`). If yes, keep it and fix the three prose passages to say it ships empty. If no, delete `ScriptRegistry`, `ScriptSpawnFn`, the lookup leg in `attach_scpt_script` and the resource insert.

### TD6-2026-12-09-03: The Wave-4 surface footstep and impact sounds are a shipped mechanism whose two sound maps are never filled; IPDS / IPCT are stub parsers
- **Severity**: LOW
- **Dimension**: 6 Stubs and placeholders
- **Location**: `byroredux/src/components/audio.rs:85-172` (`FootstepConfig.surface_sounds`, `ImpactConfig`), `byroredux/src/systems/audio.rs:300-340, 369-475` (`footstep_system` surface lookup, `impact_audio_system`), `byroredux/src/boot/world.rs:270-280`, `crates/plugin/src/esm/records/misc/effects.rs:598-660` (`IpctRecord`, `IpdsRecord`, `parse_ipct`, `parse_ipds`)
- **Status**: NEW as a tech-debt finding. Documented, not tracked by an open issue: `docs/feature-matrix.md:150-157` (rows marked partial) and `ROADMAP.md:395` ("production stays a no-op until content data exists"). The earlier issues (#5711, #5829, #809) are closed.
- **Age**: 886edcded / 441d90c2f / 1291f370a (2026-10-10)
- **Effort**: medium
- **Description**: `FootstepConfig.surface_sounds` and `ImpactConfig.{default_sound, surface_sounds}` are only ever built with `Default` (`boot/world.rs:274-278`); no production code inserts into them (`grep -rn surface_sounds byroredux crates` shows the definitions, `systems/audio.rs` readers, and tests). `footstep_system` therefore always takes the default sound (`select_footstep_sound` never finds a material), and `impact_audio_system` returns at `if default.is_none() && surface_sounds.is_empty()` on every call, so it drains the contact-force events, looks up two colliders per event and then plays nothing. The content that would fill the maps is parsed as a stub: `IpdsRecord` keeps only `material_pair_count` (`(sub.data.len() / 8)`), `IpctRecord` keeps `EDID` and `MODL`; the 12 `(material, IPCT)` pairs and the IPCT sound are dropped. The ROADMAP line calls the track "implemented in full", which reads stronger than the code.
- **Evidence**: `effects.rs:608-645` ("Stub captures EDID + the count of material-IPCT pairs"); `components/audio.rs:140-145` ("The map ships empty until IPDS/IPCT decode lands"); `grep -rn "ImpactConfig" byroredux/src` shows no writer outside tests.
- **Impact**: A whole system (`impact_audio_system`, `PhysicsWorld::take_contact_force_events` consumer, contact-force event collection armed in rapier) runs every frame to produce nothing. The user-visible gap (no per-surface footsteps, no clutter impact sounds) is the documented ◐ row.
- **Related**: #6048 (terrain colliders carry material 0, which would make most exterior surfaces fall back anyway), `docs/engine/esm-records.md:508-522`
- **Suggested Fix**: Either decode IPDS (12 material to IPCT pairs) and IPCT's sound refs and fill both maps at cell load, or open an issue for it and have `impact_audio_system` skip its physics drain while `ImpactConfig` is empty. The ROADMAP wording ("implemented in full") should say "mechanism only".

### Dimension 7: Magic numbers

### TD7-2026-12-09-01: The far-sun shadow pass keeps its whole tuning set as bare literals in two shaders, and the doc restates two of them
- **Severity**: LOW
- **Dimension**: 7 Magic numbers
- **Location**: `crates/renderer/shaders/far_sun_shadow.comp:30,31,42,59-65` and `crates/renderer/shaders/triangle.frag:3807`
- **Status**: NEW
- **Age**: ea979a6f7, 2026-11-18 (the pass); not in any earlier Dim 7 sweep
- **Effort**: small
- **Description**: `far_sun_shadow.comp` is the RLT-CON-004 screen-space sun occlusion pass. It has no named tunables:
  - search reach `8000.0` and eye-plane clamp `-0.95 / ray.w`
  - tap range `tap = 2; tap <= 48` and the end-of-search fade `smoothstep(40.0, 48.0, float(tap))`, where the 48 is typed twice
  - self-hit bias `clamp(0.0015 * rayDepth, 4.0, 80.0)`
  - slab thickness `clamp(0.025 * rayDepth, 60.0, 420.0)`
  - screen-edge fade `smoothstep(0.0, 6.0, …)`

  The other half of the same contract is in `triangle.frag:3807`: `smoothstep(SHADOW_FADE_END, SHADOW_FADE_END + 600.0, worldDist)`. That `600.0` is the width over which the screen term is ramped in. `docs/engine/shadow-pipeline-tradeoffs.md` (§ Far-field sun shadows) repeats "up to 47 pixel positions" and "over 600 world units" as prose. Neighbouring passes (`shadow_filter.comp`, the ReSTIR shadow fade) take every tunable from `shader_constants_data.rs`.
- **Evidence**: `float reach = 8000.0;`, `for (int tap = 2; tap <= 48; ++tap)`, `hit *= 1.0 - smoothstep(40.0, 48.0, float(tap));`. `SHADOW_FADE_START` is also `8_000.0`, so the reach may be meant to equal it, and nothing says either way.
- **Impact**: Changing the tap bound without the fade edges (40/48), or the ramp width without the shader that consumes it, silently changes where the correction cuts off or doubles up. No test or generated header connects the two shaders or the doc. Nothing is wrong today.
- **Related**: #4378 and #6734 (the same class for the ground-cover blade shaders, both closed)
- **Suggested Fix**: Add `FAR_SUN_REACH`, `FAR_SUN_MAX_TAPS` (derive the fade edges from it), `FAR_SUN_RAMP_WIDTH` and the bias/thickness fractions and clamps to `shader_constants_data.rs`. Use them in both shaders and note the 8000 / `SHADOW_FADE_START` relation.

### TD7-2026-12-09-02: The Worley-fBm weights 0.625 / 0.25 / 0.125 are the host's noise recipe and are re-typed at three shader sites with no shared constant
- **Severity**: LOW
- **Dimension**: 7 Magic numbers
- **Location**: `crates/renderer/src/vulkan/cloud_noise/generate.rs:31-35` (`billow_fbm`), `crates/renderer/shaders/include/clouds.glsl:356,373,425`
- **Status**: NEW
- **Age**: 3592dd30c, 2026-12-08
- **Effort**: small
- **Description**: The host bakes `billow_fbm = billow(cells)*0.625 + billow(2*cells)*0.25 + billow(4*cells)*0.125` into the detail volume's R channel. The base volume stores the three Worley frequencies (8/16/32 cells) unweighted in G/B/A. `cloud_base_shape` (l.356, the web) and `cloud_density` (l.425, the crease) recombine G/B/A with `dot(…, vec3(0.625, 0.25, 0.125))`. l.373 does the same for the sheet mass. The shader's weights are the host's weights applied to the cell counts the host chose. The sheet cell scale and `CLOUD_LUMP_FREQUENCY`'s "cells of about 260, 130 and 65 m" also depend on those counts. None of it is in `shader_constants_data.rs`. The same commit promoted about 25 other cloud tunables there, so these are the stragglers.
- **Evidence**: `generate.rs:32` `billow(uvw, cells, seed) * 0.625`; `clouds.glsl:356` `float web = 1.0 - dot(low.gba, vec3(0.625, 0.25, 0.125));`. A grep for `0.625` finds no test pinning the two.
- **Impact**: Retuning the host weights, or the 8/16/32 cell counts, leaves the shader's recombination on the old recipe. The cloud shape shifts with no failure. This is a lockstep risk, and the shader weights are not mere appearance knobs.
- **Related**: TD7-2026-12-07-01 (same shape of problem, now fixed)
- **Suggested Fix**: Add `CLOUD_WORLEY_FBM_WEIGHTS` (a `Vec3` define) to `shader_constants_data.rs`. Have `billow_fbm` use its components, and use the define at the three shader sites.

### TD7-2026-12-09-03: The radiance-cache update and resolve passes hard-code their workgroup sizes, slice stride and host dispatch counts
- **Severity**: LOW
- **Dimension**: 7 Magic numbers
- **Location**: `crates/renderer/shaders/radiance_cache_update.comp:34`, `crates/renderer/shaders/radiance_cache_resolve.comp:47,50,56,59`, `crates/renderer/src/vulkan/radiance_cache.rs:515-516,547`
- **Status**: NEW
- **Age**: 65abea8bd, 2026-12-07 (the 2026-12-07 report covered only the mirror's LOD constants)
- **Effort**: small
- **Description**: `radiance_cache_update.comp` declares `local_size_x = 16, local_size_y = 16`, and the host dispatches `div_ceil(16)` on both axes. `radiance_cache_resolve.comp` declares `local_size_x = 256`, so the host's `CACHE_ENTRY_COUNT.div_ceil(256)` matches. The same shader also uses `256u` twice for something different: each thread walks a 256-entry slice (`base = gid * 256u`, `i < 256u`). The host's `256` therefore conflates the workgroup size with the slice length. The dispatch launches 2^20 threads, of which only the first 4096 do any work. #5620 (closed) moved every other compute shader onto generated `*_WORKGROUP` / `WORKGROUP_X/Y` constants. These two were added after it, and `grep local_size_x *= *[0-9]` in `shaders/` finds only them.
- **Evidence**: `uint base = gl_GlobalInvocationID.x * 256u;`, `for (uint i = 0u; i < 256u && base + i < entryCount; ++i)`, `let resolve_groups = CACHE_ENTRY_COUNT.div_ceil(256);`.
- **Impact**: Resizing the update workgroup in the shader alone leaves the host dispatching too few groups, so part of the screen never writes cache entries. Resolve is over-dispatched 256x today. It stays correct only by coincidence, because 256 workgroup threads and a 256-entry slice agree.
- **Related**: #5620 (closed), TD7-2026-10-11-09
- **Suggested Fix**: Add `RADIANCE_CACHE_UPDATE_WORKGROUP`, `RADIANCE_CACHE_RESOLVE_WORKGROUP` and `RADIANCE_CACHE_RESOLVE_SLICE` to `shader_constants_data.rs`. Use them in `local_size_*` and the loop, derive the host group counts from them, and size the resolve dispatch as `entries / slice / workgroup`.

### TD7-2026-12-09-04: The window-pane through-ray reach is "four times" `WINDOW_CARD_PANE_DEPTH_BU`, written as a bare `4.0`
- **Severity**: LOW
- **Dimension**: 7 Magic numbers
- **Location**: `crates/renderer/shaders/triangle.frag:1972`, `crates/renderer/src/shader_constants_data.rs:2429-2434`
- **Status**: NEW
- **Age**: 93c214510, 2026-12-08 (#7948)
- **Effort**: trivial
- **Description**: `WINDOW_CARD_PANE_DEPTH_BU` is the new shared pane-to-card distance (64 units). Its doc comment says the spawn-time card match (`byroredux/src/fog.rs:1448`) and "the pane's through-ray in `triangle.frag` (four times this, for oblique views)" both read it. The shader does the multiply with a bare `4.0`, so the ray reach exists only as prose in the constants file. The CPU match tolerance cannot follow it.
- **Evidence**: `-V, 4.0 * WINDOW_CARD_PANE_DEPTH_BU, fragInstanceIndex, behind);`
- **Impact**: If the oblique factor is retuned or the CPU tolerance widened, the two reaches drift apart: a card matched at spawn can fall outside the pane's ray. No test connects them.
- **Suggested Fix**: Add `WINDOW_CARD_RAY_REACH_BU = 4.0 * WINDOW_CARD_PANE_DEPTH_BU` as a shared define and use it in the shader.

### TD7-2026-12-09-05: SOUN `SDSC` is decoded with a hand-indexed `from_le_bytes`, beside an existing `read_u32_sub`
- **Severity**: LOW
- **Dimension**: 7 Magic numbers (also Dim 2)
- **Location**: `crates/plugin/src/esm/records/soun.rs:160-168`
- **Status**: Regression of #6188 (the class: a `get(..4)` gate paired with `from_le_bytes([bytes[0], …, bytes[3]])` instead of `SubReader` / `core::bytes::le_*_at`)
- **Age**: cfc00afae, 2026-12-09 (#7804)
- **Effort**: trivial
- **Description**: The new `descriptor` field finds the sub-record with `.iter().find(…)`. It then slices `data.get(..4)` and rebuilds the `u32` by hand. `common::read_u32_sub(subs, b"SDSC")` (`records/common.rs:336`) does exactly this through `le_u32_at`, and `tree.rs:216` already uses it for `PFIG`.
- **Evidence**: `.and_then(|s| s.data.get(..4)).map(|bytes| u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]))`
- **Impact**: The gate length and the four indexes must be edited together. A fifth copy of the pattern lands in a file whose neighbours already use the helper.
- **Suggested Fix**: `descriptor: read_u32_sub(subs, b"SDSC").filter(|&form| form != 0).map(|form| remap_fid(form, remap))`

### Dimension 8: Dead code and cruft

### TD8-2026-12-09-01: The blocking clippy gate is red: `collapsible_if` in `byroredux-physics` and `too_many_arguments` in `byroredux-plugin`, six crates unlinted
- **Severity**: LOW
- **Dimension**: 8 Dead code & cruft (clippy gate)
- **Location**: `crates/physics/src/water.rs:799`; `crates/plugin/src/equip.rs:1403`
- **Status**: NEW (the earlier gate-red issues #5849, #6222, #6582, #6985, #7530 are all closed; this is a new recurrence)
- **Age**: `e44b77b43` (Fix #7850, 2026-12-09) wrote the water.rs nest; `152513b7f` (Fix #7830, 2026-12-09) added the `globals`
  parameter that took `walk` from 7 to 8 arguments.
- **Effort**: trivial
- **Description**: CI run 48397546657 (f60c80b8a), step `cargo clippy --workspace --keep-going -- -D warnings`, fails with two
  errors. Both sites are unchanged at b83efe25f and at current `main` (385fafc1d): `git log b83efe25f..main` touches neither file.
  1. `clippy::collapsible_if`, `crates/physics/src/water.rs:799`: `if !restore.is_empty() { if let Some(mut pw) = world.try_resource_mut::<PhysicsWorld>() { for ... } }`.
     Clippy's suggestion is `if !restore.is_empty() && let Some(mut pw) = ...`.
  2. `clippy::too_many_arguments` (8/7), `crates/plugin/src/equip.rs:1403`: the nested `fn walk(form_id, count, level, lists, condition, globals, out, path)`
     inside `walk_leveled_items`. The house style is a reason-carrying `#[allow(clippy::too_many_arguments)]` (enforced by
     `every_clippy_allow_carries_a_reason`), or folding the shared read-only arguments into a context struct.
- **Evidence**: Both lib targets fail to check (`could not compile byroredux-plugin (lib) due to 1 previous error`, same for
  `byroredux-physics`). Crates the log never reached: `byroredux-game-detect`, `byroredux-scripting` (depend on plugin),
  `byroredux` bin (depends on plugin and physics), `byroredux-debug-server`, `byro-detect`, `byro-launcher`. Every other
  workspace crate shows `Checking` in the log. So the bin, scripting and the launcher tools have had no clippy run since the
  commit that went red, and any lint they carry is hidden.
- **Impact**: The blocking gate stays red and masks later lints in six crates, the same hidden-lints pattern as #5849 / #7530.
- **Related**: #7830, #7850 (the authoring commits).
- **Suggested Fix**: Collapse the `if` with a let-chain; add the reasoned `#[allow]` on `walk` (or a small `LeveledWalk<'_>`
  struct for `lists`/`globals`/`out`). Re-run the gate locally and read the crates the first run hid (bin, scripting).

### TD8-2026-12-09-02: Three schedule modules are committed but compiled nowhere, and two of them name types that do not exist
- **Severity**: LOW
- **Dimension**: 8 Dead code & cruft (also a Dim 6 stub)
- **Location**: `byroredux/src/systems/gait.rs` (132 lines), `byroredux/src/systems/transition.rs` (183 lines), `byroredux/src/boot/schedule/pre_physics.rs` (12 lines)
- **Status**: NEW (also found by Dim 3 as TD3-2026-12-09-09 and by Dim 6; merged here. The movement phase is Existing: #7438 OPEN, which does not track the files)
- **Age**: `3a55822de` (2026-12-08, stubs), `7d3f5d179` (2026-12-08, full text of gait and transition restored from a snapshot store), `2d7c13c83` (2026-12-08, pre_physics put back to a stub)
- **Effort**: small (delete) or medium (finish the wiring, which is the movement PRD's job)
- **Description**: No `mod gait;` or `mod transition;` exists in `byroredux/src/systems.rs` or anywhere else (the
  `mod transition;` at `byroredux/src/cell_loader.rs:92` is a different file). `pre_physics.rs` has no `mod` line either (`boot/mod.rs:127`
  only `include_str!`s it for a source scan); its only function, `register_pre_physics_systems`, is an empty body marked "stub for in-progress feature" and has no
  caller. The doc comments of `gait.rs` and `transition.rs` say "Runs in Stage::PrePhysics"; `Stage` has no such variant
  (`crates/core/src/ecs/scheduler.rs:27-38`), and `docs/engine/` does not mention the files. The commit message of 7d3f5d179 says it: "Nothing on main builds them yet ... The wiring is still uncommitted work."
- **Evidence**: `grep -rn "LocomotionSet\|TransitionConfig\|TransitionState\|GaitClip\|GaitType" byroredux crates` finds the
  types only inside `gait.rs` and `transition.rs`; no `struct` or `enum` defines any of them. Both files `use crate::components::{LocomotionSet, TransitionConfig, TransitionState}`
  and `crate::components::WalkAnimation`. So the 315 lines would not compile if a `mod` line were added. Nothing outside the two
  files calls `make_gait_selection_system`, `make_transition_system`, `resolve_locomotion_set`, or `extract_clip_velocity`
  (the last is a private fn with no caller even inside its file). `resolve_locomotion_set` also carries `_skeleton_root: EntityId`
  that its body never reads, and `gait_selection_system` carries `_dt`. The bin is not clippy-linted in CI (TD8-01), and
  rustc only warns on files it parses, so nothing flags these.
- **Impact**: 315 lines of never-compiled code that reads like shipped movement systems (module docs cite MOT-GAIT / MOT-TRN
  requirement IDs). They rot with every rename of `WalkAnimation`, `AnimationStack` and `AnimationClipRegistry`, and a later
  `mod` line will fail to build rather than wire. `pre_physics.rs` is read by the boot source-scan list (`boot/mod.rs:127`).
- **Related**: PRD `docs/prd/character-movement.md`, tracking #7435. The main checkout's working tree carries uncommitted edits to
  `pre_physics.rs`, the scheduler and `components/ai_anim.rs`, so the owner may be mid-wiring; if so, close this by landing the
  wiring, not by deleting.
- **Suggested Fix**: Either land the components and the `mod` lines together with the wiring, or remove `gait.rs` and `transition.rs`
  (they stay in the commit history and the snapshot) and keep only the stub until the stage is wired.
- **Also**: `make_gait_selection_system` and `make_transition_system` are the only 2 of 221 `*_system` functions with no non-test reference (Dim 6). TD6-2026-12-09-01 is the compiled half of the same unfinished work.

### TD8-2026-12-09-03: `TextureRegistry::recreate_descriptor_sets` still takes the dead `_new_swapchain_image_count`
- **Severity**: LOW
- **Dimension**: 8 Dead code & cruft (`_`-prefixed param that survived a refactor)
- **Location**: `crates/renderer/src/texture_registry/descriptors.rs:437-442`; sole caller `crates/renderer/src/vulkan/context/resize.rs:464-468`
- **Status**: NEW (sibling of closed #6396, which removed five such parameters and did not list this one)
- **Age**: introduced as `_new_swapchain_image_count` in 4d5569fac (2026-04-09), moved by f3cc4499c (Fix #7916, 2026-12-08)
- **Effort**: trivial
- **Description**: The body never reads the parameter: pool sizes come from `bindless_pool_sizes(self.max_textures)`, and the set
  count is `MAX_FRAMES_IN_FLIGHT`-derived. The caller computes `self.swapchain.state.images.len() as u32` for it, and its comment
  still says "new swapchain image count".
- **Evidence**: `grep -rn "recreate_descriptor_sets(" crates byroredux`: the definition, the one caller, and a source-scan test
  (`texture_registry_tests.rs:817`) that searches for the text `pub fn recreate_descriptor_sets(` only, not the parameter list.
- **Impact**: A caller reads the signature as "the registry resizes with the swapchain". It does not.
- **Suggested Fix**: Delete the parameter and the caller's argument, and fix the caller's comment.

### TD8-2026-12-09-04: `TaaPipeline::output_view` and `BloomPipeline::output_view` have no caller
- **Severity**: LOW
- **Dimension**: 8 Dead code & cruft (zero-caller `pub fn` in a library crate)
- **Location**: `crates/renderer/src/vulkan/taa.rs:507`, `crates/renderer/src/vulkan/bloom.rs:762`
- **Status**: NEW
- **Age**: bloom's since 33f48b56e (2026-05-09); taa's doc was rewritten for the presentation tap in 33d6a18ec (2026-07-23)
- **Effort**: trivial
- **Description**: Both return one frame's output `vk::ImageView`. Consumers use the plural `output_views()` (resize.rs:1112,
  1371) and, for TAA, `output_image(frame)`. rustc does not report unused `pub` items in a library, so they stay.
- **Evidence**: `grep -rnw output_view crates byroredux tools --include='*.rs'` returns the two definitions and one doc line
  (`bloom.rs:555`) only. No test calls either.
- **Impact**: Two dead accessors, one with a doc that argues for a consumer ("the upscale/presentation tap") that now uses a
  different call.
- **Suggested Fix**: Delete both; reword `bloom.rs:555` to name `output_views()`.

### TD8-2026-12-09-05: `OblivionDamageSettings::condition_factor` and `hand_to_hand` have no production caller
- **Severity**: LOW
- **Dimension**: 8 Dead code & cruft (CHARAL formulas built ahead of a consumer)
- **Location**: `crates/core/src/combat.rs:153` (`condition_factor`), `:173` (`hand_to_hand`)
- **Status**: NEW (the closed #6762 set `condition_factor`'s doc; no issue covers the missing consumer)
- **Age**: `12189f685` (Fix #7199, 2026-11-22) made the settings load-order driven; the methods are older
- **Effort**: small (delete) or medium (wire a melee consumer)
- **Description**: The only production consumer of `OblivionDamageSettings` is the bow (`crates/core/src/character/bow.rs:233,237`:
  `weapon_multiplier` and `fatigue_factor`). `condition_factor` (documented as "the caller multiplies ... by `condition_factor`",
  #6762) and `hand_to_hand` are called only from this file's own tests. So the Oblivion melee and unarmed damage path the docs
  describe has no caller; nothing in `byroredux/src` calls `weapon_multiplier` at all.
- **Evidence**: `grep -rnw "condition_factor\|hand_to_hand" crates byroredux --include='*.rs'`: combat.rs definitions and tests,
  plus unrelated `hand_to_hand` skill-name parameters in `armor_rating.rs` and `byroredux/src/combat.rs` tests.
- **Impact**: Doc and tests give the impression the melee formula is live. If melee damage in Oblivion should use these, that is a
  correctness gap for `/audit-gameplay` or `/audit-character`; if it is a deliberate later phase, it is the skill's "note, do not
  delete" class.
- **Related**: #6762, #7199.
- **Suggested Fix**: Confirm with the owner whether Oblivion melee is planned; if so file the wiring against the combat PRD and
  keep these; if not, delete both with their tests.

### TD8-2026-12-09-06: A set of `pub` accessors in library crates is called only from tests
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

### TD8-2026-12-09-07: `byroredux_native_ui::directinput_scancode` is a re-export alias nothing uses
- **Severity**: LOW
- **Dimension**: 8 Dead code & cruft (re-export with no consumer)
- **Location**: `crates/native-ui/src/lib.rs:24` (`pub use mcm::{..., scancode as directinput_scancode, ...}`)
- **Status**: NEW
- **Age**: e843fb09f (2026-11-23, MCM host slice 3)
- **Effort**: trivial
- **Description**: `mcm::scancode` is used inside `mcm.rs` (`pressed_scancode`, its own test). The crate-root alias
  `directinput_scancode` appears nowhere else in the repository.
- **Evidence**: `grep -rn directinput_scancode .` returns only `lib.rs:24`.
- **Impact**: Public surface for a consumer that never arrived. `byroredux/src/mcm_page.rs` and `input_actions.rs` carry their own
  DIK tables.
- **Suggested Fix**: Drop the alias from the `pub use` (and make `mcm::scancode` private if only `mcm.rs` calls it).

### TD8-2026-12-09-08: A `// removed by #4402` breadcrumb sits where the deleted test used to be
- **Severity**: LOW
- **Dimension**: 8 Dead code & cruft (`// removed:` breadcrumb)
- **Location**: `byroredux/src/asset_provider/tests/bgsm_merge.rs:2897-2902`
- **Status**: NEW
- **Effort**: trivial
- **Description**: A six-line comment records that #4286's `bgsm_winning_the_slot_does_not_clear_a_nif_enabled_remap` pin "was
  removed by #4402" and points at the two tests that now cover the case. It documents a test that no longer exists.
- **Evidence**: `grep -rn bgsm_winning_the_slot_does_not_clear_a_nif_enabled_remap byroredux` finds only this comment.
- **Impact**: Noise in a 2900-line test file; the surviving tests already carry the rule and #4402 in their own docs.
- **Suggested Fix**: Delete the block. (Other "#N removed the X" sentences in production docs are history in explanatory prose,
  Dim 3 territory, and are not filed here.)

### TD8-2026-12-09-09: Two crates build an example named `inspect`, and cargo warns it will become a hard error
- **Severity**: LOW
- **Dimension**: 8 Dead code & cruft (build hygiene; closest fit, route if another dimension owns it)
- **Location**: `crates/hkx/examples/inspect.rs`, `crates/plugin/examples/inspect.rs`
- **Status**: NEW
- **Age**: b997ea133 (Fix #5856, 2026-10-15) folded the one-liner examples into one `inspect.rs` per crate
- **Effort**: trivial
- **Description**: The CI test job (`cargo test --workspace --no-fail-fast`) prints "warning: output filename collision at
  .../target/debug/examples/inspect" and the same for `inspect.dwp`: both packages' `inspect` example write to the same file,
  and cargo says "this may become a hard error in the future" (rust-lang/cargo#6313). The collision also means the two binaries
  can overwrite each other in `target/`.
- **Evidence**: `/tmp/audit/tech-debt/ci_failed.log`, first lines of the `Test + lock-order detector` job. No `[[example]]`
  rename exists in either `Cargo.toml`.
- **Impact**: Today a warning; one cargo release from a workspace-wide build error.
- **Suggested Fix**: Name them `hkx_inspect` and `plugin_inspect` (via `[[example]] name`/`path` or by renaming the files) and
  update the `cargo run --example plugin_inspect` and `cargo run --example hkx_inspect` mentions in docs.

### Dimension 9: Test hygiene

### TD9-2026-12-09-01: `relative_mo2_sources_import_and_persist_the_same_absolute_roots` still seeds the boot request the way #7881 now refuses, so the default test lane is red
- **Severity**: LOW (tech-debt default; the failure is in the default `cargo test` lane, so the orchestrator may raise it)
- **Dimension**: 9 Test hygiene
- **Location**: `byroredux/tests/load_order_cli.rs:21-58`; rule in `byroredux/src/load_order_import.rs:117-135`
- **Age**: rule landed in ae38f67d2 (2026-12-09, Fix #7881); the test last changed in ce4492fc2 (2026-12-03)
- **Status**: NEW (owned by the #7881 follow-up, not by the CI lane; no open issue names the test)
- **Effort**: trivial
- **Description**: #7881 made `--import-load-order --write` with no `--game` keep an existing profile-style request only when the profile's
  Data directory (resolved through the profile registry) is the Data directory the import ran for. The test writes
  `BootRequest::for_profile("fnv")` into `boot.toml`, then runs the CLI four times with `--esm <tmp>/Data/FalloutNV.esm` and no `--game`.
  `fnv` resolves to the registry's install, not the tempdir, so the first run bails: "the existing boot request is for profile 'fnv', whose Data directory is not .../Data". The commit touched only `load_order_import.rs`; this test was not updated.
- **Evidence**: CI run 48397546657 (f60c80b8a, after ae38f67d2): `tests/load_order_cli.rs:57` panics with the message above (`/tmp/audit/tech-debt/ci_failed.log` line 5171). `git log -- byroredux/tests/load_order_cli.rs` has nothing after 12-03. The error text names the fix ("Give --game <key> for this game, write to another path, or delete the file").
- **Impact**: This is a real behaviour change, not a flaky or vacuous test, so the failure is correct and the fixture is stale. It keeps `Test + lock-order detector` red on both of its steps' first half, so a later red test hides behind it. The suite the project's own instructions prescribe for a `byroredux/src/` change (`cargo test -p byroredux --bin byroredux`, CLAUDE.md) does not build `byroredux/tests/*.rs`, which is how the change landed green locally.
- **Related**: #7881 (closed), #7753, #7746; TD9-2026-12-09-02 (same "bin-only verification" gap)
- **Suggested Fix**: Pass `--game fnv` in the test (and make the seeded Data directory resolve, e.g. via `--games-root`), or seed the request so `is_self_contained()` holds; add a case for the refusal itself. Add `cargo test -p byroredux --tests` to the `docs/contributing.md` §Tests recipe for `byroredux/src/` changes.

### TD9-2026-12-09-02: `a_non_playable_item_is_not_listed_and_stays_on_its_source` holds an `Inventory` guard while reading `EquipmentSlots`, which the lock-order detector aborts
- **Severity**: LOW
- **Dimension**: 9 Test hygiene
- **Location**: `byroredux/src/inventory/tests.rs:911-916`
- **Age**: 86e8a2f8b (2026-12-09, Fix #7837)
- **Status**: NEW (the detector abort is the test's own guard order; the failure is test-side, not a production deadlock)
- **Effort**: trivial
- **Description**: The test binds `carried = world.get::<Inventory>(player)` (line 911) and `source = world.get::<Inventory>(corpse)` (line 914) and keeps both alive to the end of the function. Line 916 then calls `world.get::<EquipmentSlots>(corpse)`, an `Inventory` -> `EquipmentSlots` acquisition. The process-wide graph under `BYRO_LOCK_ORDER_CHECK=1` already holds the reverse edge (`EquipmentSlots` -> `Inventory`, taken by the loot and action paths), so the detector panics at `crates/core/src/ecs/lock_tracker.rs:516`.
- **Evidence**: CI log lines 21206-21241: "attempted acquisition of `EquipmentSlots` while holding `Inventory` ... `EquipmentSlots` -> `Inventory` -> `EquipmentSlots`", backtrace frame 9 `tests.rs:916:19`. The same test passes in the first `cargo test` step. Single-threaded, a read guard cannot deadlock here, so this is the detector working as designed on a test that does not follow invariant #4.
- **Impact**: The `Test + lock-order detector` second step is red, and the CI wrapper reports "a real lock-order cycle" for what is a test-ordering slip, which trains readers to dismiss the message (#4603 made it distinguishable on purpose). It also masks any real cycle in later crates of that run.
- **Related**: TD4-2026-12-09-02 (the audit skill that still calls the lane clean), #7837 (closed), #4603, #4982 (the class: a hoisted guard inverting a settled order)
- **Suggested Fix**: End the `carried` and `source` guards before the `EquipmentSlots` read (read `source.items` into a local clone, `drop(source)`, or scope each in a block), as the neighbouring tests do. Run `BYRO_LOCK_ORDER_CHECK=1 cargo test -p byroredux --bin byroredux inventory::` before pushing a test that holds two ECS guards.

### TD9-2026-12-09-03: new assertion-free census probes sit in the test tree: `ai_package_census.rs` (seven tests) and `window_daylight_card_census`
- **Severity**: LOW
- **Dimension**: 9 Test hygiene
- **Location**: `crates/plugin/tests/ai_package_census.rs:221-259` (seven `census_*` tests) and `:195-206` (`census_furn_snam_markers`); `byroredux/src/cell_loader/nif_import_registry_tests.rs:1233-1286`
- **Age**: d20818e7c (2026-12-07) and 93c214510 (2026-12-08, Fix #7948)
- **Status**: NEW (same class as closed #6402 and #5857)
- **Effort**: small
- **Description**: `ai_package_census.rs` is a report generator: its only assertion is `assert_eq!(index.game, game)`; every table is `println!`. Its doc says it "reproduces ALL census tables" of the PRD. One of the tables is a placeholder: `census_furn_snam_markers` counts every `FURN` record as "with SNAM" and says so in a comment ("This is a placeholder - the actual count requires decoding"), then prints that as the FO4/Starfield "FURN SNAM marker" count. `window_daylight_card_census` documents "Asserts nothing" and prints `card|`/`placed|` lines. Both are `#[ignore]`d and in no pin or corpus lane (plugin and the bin are not in the parsers loop), so they run only by hand.
- **Evidence**: `grep -n assert crates/plugin/tests/ai_package_census.rs` shows one hit (line 34). The #6402 fix (fc43d2ad8) moved this shape to a pinned measured fact or out of the test tree; the skill lists "tests that `println!` without an assert" as a finding.
- **Impact**: Seven ignored tests look like coverage in `--ignored` counts and in the 591 total; the FURN number is wrong by construction and could be quoted into a PRD table. They cannot fail on a parser regression.
- **Related**: #6402, #5857 (VM timing census got a ceiling), the `examples/` ceilings in `example_targets_hold_their_per_crate_ceilings`
- **Suggested Fix**: Move both to `examples/` (plugin example ceiling re-measured in the same commit), or pin each measured figure with an `assert_eq!` against the PRD table; delete or really decode the FURN placeholder.

### TD9-2026-12-09-04: 35 source-scan tests added since the 2026-11-28 classification passes have no row in the #6686/#6687/#6688/#6689 records, and 14 carry no stated reason a runtime test cannot do the job
- **Severity**: LOW
- **Dimension**: 9 Test hygiene
- **Location**: `byroredux/src` (about 22 tests), `crates/renderer/src` (about 10), `crates/physics/src/water.rs:1674`, `crates/scripting/src/fragment/vm/tests.rs:7237`. The 14 without a reason: `asset_provider/script.rs:1407`, `cell_loader/references/attach_tests.rs:177`, `notifications.rs:289`, `scene/world_setup.rs:2484`, `cell_loader/tree_lod_legacy_tests.rs:421`, `cell_loader/stream_snapshot.rs:1261`, `render/groundcover.rs:2276`, `terrain_patches.rs:947`, `streaming_tests.rs:904` and `:998`, `systems/navmesh_path.rs:1115`, `crates/renderer/src/vulkan/radiance_cache.rs:828`, `crates/renderer/src/vulkan/descriptors.rs:1191`, `crates/renderer/src/vulkan/acceleration/tests/blas_static_tests.rs:39`
- **Age**: 2026-11-28 to 2026-12-09 (`#6686` record's last edit is 0f4254eb6, 11-28; #6687/#6688/#6689 closed by 11-15)
- **Status**: NEW (#6686 and the others are closed; the standing instruction is to add to the record, not open a new issue; precedent #6991 / dc775c530 did exactly this for four scans)
- **Effort**: small (add a pass-8 table to `.claude/issues/6686/CLASSIFICATION.md`, one doc sentence each; replace any that has a runtime form)
- **Description**: A test that includes or reads a `.rs` file and searches its text, matched over test fns present at HEAD and absent at 0f4254eb6, matched 40 tests; 35 remain after dropping five that guard guards or the workspace rather than a behaviour (`sources_cover_every_file_in_the_directory`, `the_real_data_tests_fixed_for_7532_do_not_skip_silently`, `production_file_replacement_uses_the_shared_atomic_writer`, `no_production_source_redeclares_the_player_reference_or_currency_form`, `scenario_6_nothing_else_builds_a_pool_or_a_background_thread`). Seven state why (needs a device, a window or a movie stack, e.g. `a_movie_canvas_takes_its_released_slot_back`, `a_timed_out_movie_hands_its_menu_to_the_fallback`). Three are size pins (`reference_scene_dispatch_stays_within_its_line_budget`, `actor_native_dispatch_stays_within_its_line_budget`, `event_translation_stays_within_its_size_budget`), which the record already classes "syntax, size pin". The 14 listed carry a doc that states the rule the scan pins and nothing about why it is a scan; several look reachable at runtime without a device (`the_install_funnel_never_records_the_forced_class` asserts `!production.contains("WeatherSourceClass::Forced")`; `a_script_the_vm_declines_is_reported` slices `script.rs` for `report_vm_decline(` positions).
- **Evidence**: Test name set diff `git show 0f4254eb6:<file>` vs HEAD for every changed `.rs` file; every one of the 35 names is absent from the tree at 0f4254eb6 (`git grep "fn <name>" 0f4254eb6`). The record's last pass (seventh, 2026-11-28) lists no one of them. `workspace_hygiene_tests` has no guard that counts scans against the record.
- **Impact**: The "no scan classed replaceable is left" standing statement of #6686 was true on 11-28 and is false of the tree now by construction; the next triage pass starts with 35 unread rows. Scans that assert statement order or token absence pass when the code is rewritten in an equivalent shape and fail on a rename.
- **Related**: #6686, #6687, #6688, #6689, #6991, #6685 (the `syn` walk precedent)
- **Suggested Fix**: Run an eighth pass: class each row, write the "why no runtime form" sentence on the 14, and replace those with a runtime form (the Forced-class and VM-decline ones first).

## Deferred

- **TD8-02 and TD6-01** are halves of the unfinished movement work: the natural-movement PRD (#7435) and its open phase (#7438). The shared checkout carries uncommitted edits to `boot/schedule/pre_physics.rs`, `components/ai_anim.rs` and the scheduler. If that wiring lands, it closes both; otherwise remove the uncompiled files.
- **TD8-05:** whether Oblivion melee and hand-to-hand damage get a consumer or the two formulas are deleted is the owner's call (CHARAL).
- **TD9-04:** add the rows to the #6686 classification record as an eighth pass, as #6991 did, instead of opening a new issue.

## Already tracked (evidence only, not filed)

- **#6631** (open, M39 Phase 4): `BsaArchive::extract_texture_floor` has no non-test caller. A BSA texture falls through to a whole-file read, and `ROADMAP.md` and TXS-SRC-002 overstate it until #6631 wires it. No user path is affected today, because Auto streaming covers BA2 only.
- **#7954** (open): the `RefrTextureOverlay` fields left with no writer by #7944. TD3-02 covers only the comments.
- **#6644 / #6645** (open): the VATS to-hit placeholder test.
- **Worker pool:** its five `allow(dead_code)` items are the cancel, `wanted` and `pending` API the shipped PRD requires. Unchanged, not filed.

## Not verified

- No local Clippy, machete or test run. The gate state is CI's at f60c80b8a, with each failing site re-read at b83efe25f. `cargo machete --with-metadata` ran clean.
- Dead code: the zero-caller search was by name. About 150 test-only constructors in `plugin`, `scripting` and `spt` were not triaged one by one, and private dead items in the bin are unverified because no lint run reached it (TD8-01).
- Docs: the renderer prose rows of `docs/feature-matrix.md` and most of `memory-budget.md`'s byte arithmetic were not re-measured. Per-game record counts need game data.
- Audit rot: 13 CRITICAL/HIGH findings in pre-2026-06-07 reports have no GitHub trace. That predates `/audit-publish`, so it is not evidence of open bugs. Two were checked against code: one is fixed, and the other now only warns. The `audit-safety` unsafe census was not recomputed.
- Tests: `load_order_cli` was not tried with `--game fnv`. Real-data tests that cite no issue number were outside the closed-issue match.
- Dim 1's function, nesting and match figures come from a scratch scanner, not `function_line_count`. The pin tests were not run.

Suggest: `/audit-publish docs/audits/AUDIT_TECH_DEBT_2026-12-09.md`
