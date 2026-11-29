# #7532: TD9-2026-11-28-02: Seven new real-data tests pass without data even under `BYROREDUX_REQUIRE_GAME_DATA=1`

https://github.com/matiaszanolli/ByroRedux/issues/7532
labels: low, test-gap, tech-debt, bug

From the tech-debt audit of 2026-11-28 (`docs/audits/AUDIT_TECH_DEBT_2026-11-28.md`, not committed yet). Audited at a8ee65d44; checked again at b6449ff48 before filing.

- **Severity**: LOW
- **Dimension**: 9 (ignore triage / vacuous pass)
- **Location**:
  - `byroredux/src/asset_provider/tests/archive_precedence.rs:375` (`an_esm_brings_its_paired_archives_to_every_provider`)
  - same file `:393` (`a_paired_archive_outranks_the_listed_archives`)
  - `byroredux/src/asset_provider/tests/loose_override.rs:445`
  - `byroredux/src/hud.rs:1167` and `:1178` (`the_{oblivion,fnv}_hud_hides_and_restores_a_bar`)
  - `byroredux/src/hud.rs:1538` (`a_mod_roots_loose_menu_files_layer_over_the_vanilla_archives`)
  - `crates/scripting/tests/oblivion_ability_real_data.rs:30`
- **Age**: 8a99c52d4 and 28e591a26 (2026-11-17), 1623b64f4 (11-22), 943e6fbd2 (11-23)
- **Effort**: trivial
- **Description**: each returns early on missing data without calling `test_paths::require_or_skip` or panicking. The strict switch that `scripts/run-real-data-pins.sh` and the real-data workflow set has no effect on them.
  - The first three and `hud.rs:1538` use a bare `if !path.is_file() { return; }` with no message.
  - `:393` has a second silent `return` when no differing `_oc.nif` collision is found. That passes with data present and nothing asserted.
  - The two bar tests print "skip:" when `hidden_bar_frames` returns `None`. `HudAssets::open_in` uses `.ok()?`, so an archive that exists but fails to open also reads as a skip. The sibling sneak tests (`:1197`, `:1216`) call `require_or_skip` correctly.
  - `oblivion_index()` (`:20-28`) uses `parse_esm(&bytes).ok()?`, so a parser failure on `Oblivion.esm` prints "SKIP: Oblivion.esm not found" and passes.
- **Evidence**: `if !data.join("DeadMoney.esm").is_file() { return; }`; `let Some(frames) = hidden_bar_frames(..) else { eprintln!("skip: FNV HUD archives not found"); return; };`
- **Impact**: a hand run on a partial install, or with a wrong default path, reports these as passed.
- **Related**: `player_cast_real_data.rs` calls `common::require_or_skip` but has the same `.ok()?` around `parse_esm`, so outside strict mode a parse failure is also green there.
- **Suggested Fix**: call `require_or_skip` on every missing-input arm, turn the "no collision found" arm into an `expect`, and `expect` the `parse_esm` / archive-open results once the file exists. For the scripting test, reuse `common::require_or_skip`.

**Checked before filing:** The central claim was re-checked in the source at b6449ff48.

## Completeness Checks
- [ ] **SIBLING**: Same pattern checked in related files
- [ ] **TESTS**: A regression test pins this specific fix
