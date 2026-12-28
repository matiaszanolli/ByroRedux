# #8134 — MODS-2026-12-28-D2-01: Preflight classifies no archive entry, so packed content that has no effect reports as working

Labels: medium,legacy-compat,bug

- **Severity**: MEDIUM
- **Dimension**: Preflight & Catalog Honesty
- **Location**: `byroredux/src/preflight.rs` (the `bsa|ba2` arm; `scan_archive`; the `menus.unread` check in the loose-file arm)
- **Status**: NEW; leaves the #7882 fix covering loose files only
- **Mechanism**: A2 as the mask; U1, U3 and D5 path patterns · **Game**: all
- **Description**: A paired archive is classified once, as a file (A2, D1). `scan_archive` records entry names for the conflict list and never calls `classify_path` on them. Scripts are the exception (`root_scripts` reads archived `.pex`).
- **Evidence**: A root with `Mod.esp` and `Mod.bsa` holding `interface/bookmenu.swf` reports the archive under A2 D1, with no U1 line and no "never read" note. The same file loose is reported "not loaded" with the reason. No coverage gap says archive contents were skipped, so the closing verdict is not withheld.
- **Impact**: Many large mods, UI mods especially, ship packed. The user is not told that packed content will do nothing (LMC-DX-001, LMC-CLS-003).
- **Related**: #7882, #7613, #7603.
- **Suggested Fix**: Run opened archives' entries through `classify_path` and the menu check, or at least record a coverage gap.

Report: `docs/audits/AUDIT_MODS_2026-12-28.md` (audited at f73e48e36). Static finding, not reproduced at runtime.

## Completeness Checks
- [ ] **SIBLING**: Same pattern checked in related files
- [ ] **TESTS**: A regression test pins this specific fix
