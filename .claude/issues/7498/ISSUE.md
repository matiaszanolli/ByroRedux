# #7498: TD2-2026-11-28-07: four INI section walkers, and only one strips a UTF-8 BOM

https://github.com/matiaszanolli/ByroRedux/issues/7498
labels: low, esm-plugin, scripting, tech-debt, bug

From the tech-debt audit of 2026-11-28 (`docs/audits/AUDIT_TECH_DEBT_2026-11-28.md`, not committed yet). Audited at a8ee65d44; checked again at b6449ff48 before filing.

- **Severity**: LOW
- **Dimension**: 2
- **Location**: `crates/scripting/src/mcm/helper/settings.rs:131-151` (`parse_ini`), `crates/plugin/src/mod_catalog.rs:224-242` (`ini_keys`), `crates/plugin/src/load_order_import.rs:205-216` (inside `mo2_directories`), `byroredux/src/game_ini.rs:41-60` (`ini_value`)
- **Description**: each re-does trim, `[section]` strip and `split_once('=')`. Their rules differ: `parse_ini` skips `;` and `#` and strips a BOM; `ini_keys` skips both comment marks; `ini_value` skips only `;`; `mo2_directories` skips neither explicitly and matches `[Settings]` case-sensitively.
- **Evidence**: U+FEFF is not Unicode `White_Space`, so `str::trim` keeps it. In a BOM-prefixed plugin-named INI (read at `byroredux/src/preflight.rs:317-318`), the first header fails `strip_prefix('[')` and its keys are reported as `/key` instead of `section/key`. The MCM Helper parser handles that input (test at `settings.rs:321`).
- **Divergent history**: the number guard (#6929) and BOM handling exist in one copy each.
- **Impact**: preflight misclassifies the first section of a BOM'd mod INI. Shipped default INIs and `ModOrganizer.ini` were not checked for a BOM.
- **Suggested Fix**: one `ini_entries(text) -> impl Iterator<Item = (section, key, value)>` in `byroredux-core` (BOM, both comment marks); the four callers keep their own filtering and case rules.
- **Age**: `load_order_import.rs` 7a1eb8c64 (2026-11-23); the others vary. **Effort**: small.

**Checked before filing:** All four walkers were found at b6449ff48; `parse_ini` strips the BOM from the raw bytes.

## Completeness Checks
- [ ] **SIBLING**: Same pattern checked in related files
- [ ] **TESTS**: A regression test pins this specific fix
