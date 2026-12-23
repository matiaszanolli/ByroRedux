# #8089: TD8-2026-12-23-03: Ten `adapt_papyrus_game_*_virtual` functions in `byroredux-sdk` are called by nothing (eight not even by a test)

Labels: low, legacy-compat, scripting, bug, tech-debt

From `docs/audits/AUDIT_TECH_DEBT_2026-12-23.md` (audit HEAD 77087f049; checked again at origin/main 77087f049 before filing: no commit has landed since the audit, so every finding is as audited).

- **Severity**: LOW
- **Dimension**: 8 Dead code & cruft (zero-caller `pub fn` in a library crate)
- **Location**: `crates/sdk/src/virtual_legacy_index.rs:415-540` (`adapt_papyrus_game_get_mod_by_name_virtual`, `_get_mod_name_virtual`, `_get_form_from_file_virtual`, `_get_mod_count_virtual`, `_is_plugin_installed_virtual`, `_get_light_mod_count_virtual`, `_get_light_mod_by_name_virtual`, `_get_light_mod_name_virtual`, `_get_light_mod_dependency_count_virtual`, `_get_nth_light_mod_dependency_virtual`) and `VirtualLegacyIndex::get_source` (`:324`)
- **Status**: NEW
- **Age**: `e7ae0d915` (2026-12-16, "Implement Virtual Legacy Index ... (LMC-ID-005)"); clippy touch-up `148a890f1`
- **Effort**: small
- **Description**: The live `Game.GetModByName` / `GetModCount` / `GetModName` ... natives call the catalog-based family `byroredux_sdk::compatibility::adapt_papyrus_game_*` (`crates/scripting/src/fragment/vm/natives/game_utility.rs:255-266`). Only the ObScript path uses the virtual index (`adapt_virtual_legacy_obscript_load_order`, `crates/scripting/src/obscript_more/extras.rs:422`). The ten `_virtual` Papyrus adapters are a parallel, unrouted copy: `git grep -nw` of eight of them returns the definition alone; `get_mod_by_name_virtual` and `get_mod_name_virtual` are called only from `virtual_legacy_index.rs` tests (`:659-686`). `get_source` has no caller at all.
- **Evidence**: `git grep -nE "adapt_papyrus_game|virtual_legacy" -- crates/scripting docs` shows the scripting side calling only the non-`_virtual` names.
- **Impact**: Roughly 130 lines of `pub` surface that an `/audit-scripting` or SDK reader will take for the Papyrus-over-254-plugins answer when the VM does not route through it. If the owner intends the VM to switch to the virtual index when the catalog exceeds the 8-bit limit, that is a wiring gap for #6670 / `docs/engine/plugin-loading.md:203`, not a deletion.
- **Related**: #6670 (LMC Phase 1), LMC-ID-005.
- **Suggested Fix**: Ask the owner which family is canonical. If the catalog path, delete the ten adapters, their two tests and `get_source`; if the virtual path, route `game_utility.rs:255-266` through them and delete the catalog twins.
- **Merge note**: `VirtualLegacyIndex::get_source` (`:324`), which Dim 6 found with zero references, is part of this finding. The sdk test that fails in CI (TD9-2026-12-23-01) belongs to the same family.

## Completeness Checks
- [ ] **SIBLING**: Same pattern checked in related files
- [ ] **TESTS**: A regression test pins this specific fix
