# #7604: MODS-D2-07: Whether an archive opens is judged wrongly for listed archives and same-named archives

Labels: medium, legacy-compat, bug

> Filed from the mod-support audit report `AUDIT_MODS_2026-11-30.md` (audited at `12831ea37`; the report is not committed at filing time, so this issue carries the whole finding).

## Pre-filing check
A second reader tried to disprove this against committed code before filing. Result: **CONFIRMED**.

plugin_activation.rs pair_archives seeds `taken` with listed_archives(args), so listed archives never enter report.paired; preflight.rs:229-236,306-313 builds the open set only from report.paired keyed by lowercased file name, so listed archives read as not opening and same-named archives in two roots both read as open.

## Finding

- **Severity**: MEDIUM
- **Verification (audit)**: Static reading by one reviewer; the audit did not check it a second time (the pre-filing check above did).
- **Dimension**: Preflight & Catalog Honesty
- **Location**: `byroredux/src/preflight.rs:229-236,306-314`; `byroredux/src/plugin_activation.rs` (`listed_archives`, `pair_archives`)
- **Mechanism**: A2, A3, S1
- **Game**: all
- **Status**: NEW (CONFIRMED)
- **Description**:
  - `report.paired` excludes archives the args already name (`taken = listed.clone()`). A mod archive given by `--bsa` or a boot request therefore opens at runtime, but preflight prints "no enabled plugin pairs with it, so it does not open". Its `.pex` files are never scanned and its assets are missing from the conflict list.
  - Separately, `paired_position` is keyed by lowercased file name only. A same-named archive in a second root is treated as open, scanned and ranked with the other archive's order, even though only one of them was paired.
- **Impact**: There are false "does not open" notes with missed extender calls, and false conflict winners.
- **Suggested Fix**: Key the open set by canonical path and include listed archives in it.

## Completeness Checks
- [ ] **SIBLING**: Same pattern checked in related files, catalog rows and games
- [ ] **TESTS**: A regression test pins this specific fix
