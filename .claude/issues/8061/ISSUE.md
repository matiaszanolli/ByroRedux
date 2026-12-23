# #8061: TD2-2026-12-23-02: the HUD tint reads `Fallout_default.ini` by hand beside the one default-INI reader, and skips its fixes

Labels: medium, ui, game:fnv, game:fo3, bug, tech-debt

From `docs/audits/AUDIT_TECH_DEBT_2026-12-23.md` (audit HEAD 77087f049; checked again at origin/main 77087f049 before filing: no commit has landed since the audit, so every finding is as audited).

- **Severity**: MEDIUM (divergent bug-fix history: #6929's finite-number rule exists in `game_ini::ini_f32` only)
- **Dimension**: 2 Duplication
- **Location**: `byroredux/src/hud.rs:45-95` (`parse_hud_color_ini`, called at `:715`); home `byroredux/src/game_ini.rs` (`read_default_ini`, `ini_value`, `ini_f32`) over `byroredux_core::ini::ini_entries`
- **Status**: NEW
- **Age**: ad26897d3 (2026-12-13), 14 days after #7498 consolidated the INI walkers
- **Effort**: trivial
- **Description**: `parse_hud_color_ini` does its own `std::fs::read`, its own `[section]` line walk (`line.starts_with('[') && line.ends_with(']')`) and its own `key => value.parse::<f32>().clamp(0, 255)`. Against the home it differs in three ways. (1) It joins `Fallout_default.ini` onto the BSA's own directory (`misc_path.parent()`, i.e. `Data/`), whereas `read_default_ini` looks one level up (`data.parent()`, "beside the executable", with `find_entry_ci`), so on an install laid out the way every other caller assumes it never finds the file and silently returns the same hard-coded default it would have parsed (26, 255, 128). (2) Keys and the section are matched case-sensitively in the key arms; `ini_value` is case-insensitive. (3) `f32::from_str` accepts `nan`/`inf`, and `NaN.clamp(0.0, 255.0)` stays NaN, which is the hazard #6929 closed for `ini_f32`; the HUD tint would be fed into `set_override` uncleaned. No test names the function (`grep parse_hud_color_ini` finds only its definition and one call). Point (1) is from reading the path logic, not from running the loader.
- **Evidence**:
  ```rust
  // hud.rs:46   let ini_path = data_dir.join("Fallout_default.ini");   // data_dir = misc_path.parent()
  // game_ini.rs:27  find_entry_ci(data.parent()?, default_ini_name(game)?, Path::is_file)
  ```
- **Suggested Fix**: replace the body with `read_default_ini(&crate::cli_args::effective_args(), GameKind::Fallout3NV)` plus three `ini_f32(text, "Interface", "iSystemColorHUDMain{Red,Green,Blue}")` reads with the existing defaults; delete the walker. Add one test over a text fixture.

## Completeness Checks
- [ ] **SIBLING**: Same pattern checked in related files
- [ ] **TESTS**: A regression test pins this specific fix
