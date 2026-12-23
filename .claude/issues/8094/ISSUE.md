# #8094: TD9-2026-12-23-04: the Skyrim profile row ships `FurnitureOwnership::Open /* TEMP_AB */`, which fails the test added in the same commit

Labels: low, character, ai, game:skyrim, test-gap, bug, tech-debt

From `docs/audits/AUDIT_TECH_DEBT_2026-12-23.md` (audit HEAD 77087f049; checked again at origin/main 77087f049 before filing: no commit has landed since the audit, so every finding is as audited).

- **Severity**: LOW (the lane is red; the marker is a leftover A/B toggle in a shipped rules table)
- **Dimension**: 9 Test hygiene
- **Location**: `crates/core/src/character/profile.rs:710` (row) and `:1834-1846` (`furniture_ownership_follows_each_games_own_text`, expects `HeldOnly` for `CharacterRulesProfile::SKYRIM`)
- **Age**: 77087f049 (2026-12-23, titled "Refactor cloud shader logic and improve documentation" although 8 of its 16 files are inventory/AI/CHARAL code)
- **Status**: NEW
- **Effort**: trivial
- **Description**: The commit introduced `FurnitureOwnership` (`Open` / `BedsOfOtherNpcs` / `HeldOnly`) and its table test in the same hunk. The test expects Skyrim and Fallout 4 `HeldOnly` (CK *Find*, *Sandbox*); the Skyrim row is `Open /* TEMP_AB */`. `TEMP_AB` appears nowhere else (`git grep TEMP_AB`).
- **Evidence**: run 51421316838 (at 77087f049), job `Clippy + feature gates`, step `cargo test (core without parallel-scheduler)`: `character::profile::tests::furniture_ownership_follows_each_games_own_text` panics at `profile.rs:1846` `assertion left == right failed: Skyrim, left: Open, right: HeldOnly`. The `Test + lock-order detector` job of the same run was still in progress; it runs the same core suite, so it will fail the same way.
- **Impact**: A new red in the default lane, and the enum's own doc says Skyrim is `HeldOnly` while the table row (which `eat_sleep`/`sandbox`/`find_package` read in the same commit) says `Open`. The one-line commit message gives no hint, so a reader of the log cannot find the change.
- **Merge note (orchestrator, run 51421316838 finished after the Dim 9 read)**: the same row also fails six `byroredux` bin tests, all built through `owner_aware_sleeper_under(CharacterRulesProfile::SKYRIM)` (`byroredux/src/systems/eat_sleep.rs:1397`): `eat_sleep::tests::{a_bed_the_package_names_is_taken_whoever_owns_it, a_piece_a_travel_or_find_package_names_is_seated_whoever_owns_it, a_sleeper_takes_the_nearest_bed_it_may_use, a_sleeper_whose_every_bed_belongs_to_another_idles_and_reserves_nothing}`, `find_package::tests::a_furniture_search_skips_a_piece_another_npc_owns` and `sandbox::tests::a_sandboxer_passes_over_a_chair_another_npc_owns` (4852 passed, 6 failed in the `Test + lock-order detector` job). One cause, seven red tests. The shared checkout had uncommitted edits to `crates/core/src/character/profile.rs` when this audit started and 77087f049 may have absorbed them, so check whether the `TEMP_AB` marker is a deliberate A/B experiment before restoring the row.
- **Related**: #6660 (the issue the test cites), `docs/engine/npc-spawn-ai-packages.md`
- **Suggested Fix**: Restore `FurnitureOwnership::HeldOnly` on the Skyrim row (or, if the experiment's result is "Skyrim is open", change the enum doc, the test and `npc-spawn-ai-packages.md` together and delete the marker).

## Completeness Checks
- [ ] **SIBLING**: Same pattern checked in related files
- [ ] **TESTS**: A regression test pins this specific fix
