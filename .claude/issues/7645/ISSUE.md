# #7645: MODS-D2-25: The preflight can skip things silently

Labels: low, legacy-compat, bug

> Filed from the mod-support audit report `AUDIT_MODS_2026-11-30.md` (audited at `12831ea37`; the report is not committed at filing time, so this issue carries the whole finding).

## Pre-filing check
A second reader tried to disprove this against committed code before filing. Result: **CONFIRMED**.

preflight.rs:192, 317, 325-327, 345 and 367 skip silently; scan_game_dir uses Data.parent() while plugin_activation sets the unmanaged root to '.' for a bare --esm; N1.binary lacks fose_*.dll and skse_*.dll; walk follows directory links with only MAX_DEPTH, unlike the LooseDir bounds (#6243/#6483).

## Finding

- **Severity**: LOW
- **Verification (audit)**: Static reading by one reviewer; the audit did not check it a second time (the pre-filing check above did).
- **Dimension**: Preflight & Catalog Honesty
- **Location**: `byroredux/src/preflight.rs:190-210,247-253,317,325-327,343-345,367,429-453`
- **Mechanism**: N1.binary, N5 and script mechanisms
- **Game**: all
- **Status**: NEW (CONFIRMED from code)
- **Description**:
  - A failed read of a loose `.pex`, a plugin-named INI (`unwrap_or_default`, so zero keys), an SCPT-scan plugin, or a directory leaves no note and no unclassified item.
  - A source-less SCPT with no dialect `continue`s silently.
  - `scan_game_dir` takes `Data.parent()`. For a bare `--esm` run from `Data` the unmanaged path is `.`, whose parent is empty, so `read_dir` fails and no game-directory item appears (the class #7112 fixed for strings).
  - N1.binary's `game_dir_paths` omit FOSE (`fose_*.dll`) and Skyrim LE `skse_*.dll`.
  - Mods installed into `Data` get no script scan. The note mentions only loose files, and the run can still end "every item is classified".
  - `walk` follows directory links with only a depth cap of 32 and no cycle or entry budget. `LooseDir` needed both (#6243, #6483), so two self-links would make the walk exponential.
  - Nothing a mod ships is executed.
- **Suggested Fix**: Turn every skip into a note that blocks the clean verdict, and reuse the loose-index walk bounds.

## Completeness Checks
- [ ] **SIBLING**: Same pattern checked in related files, catalog rows and games
- [ ] **TESTS**: A regression test pins this specific fix
