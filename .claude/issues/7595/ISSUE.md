# #7595: MODS-D1-04: Vortex root ordering tests whether a staged mod carries a path with a case-sensitive probe

Labels: medium, legacy-compat, bug

> Filed from the mod-support audit report `AUDIT_MODS_2026-11-30.md` (audited at `12831ea37`; the report is not committed at filing time, so this issue carries the whole finding).

## Pre-filing check
A second reader tried to disprove this against committed code before filing. Result: **CONFIRMED**.

import_vortex's `carries` closure is staging.join(name).join(rel).is_file() with the winner's relPath spelling, and order_by_winners adds an edge only when it returns true; ties stay in sorted-name order, and the loose tier folds case over Data. The only Vortex test uses identical case.

## Finding

- **Severity**: MEDIUM
- **Verification (audit)**: Static reading by one reviewer; the audit did not check it a second time (the pre-filing check above did).
- **Dimension**: Mod profile / load-order import
- **Location**: `crates/plugin/src/load_order_import.rs:538-539` (`carries`), `:285-328`
- **Status**: NEW
- **Mechanism**: T10.outputs, A1
- **Game**: all (Vortex under Wine/Proton on Linux)
- **Description**: `staging.join(name).join(rel).is_file()` uses the winner's spelling of `relPath`. Another mod shipping `textures/x.dds` against a winner's `Textures\X.dds` is not seen as a loser. No edge is added and ties keep name order, so a later-named loser outranks the deployed winner. The roots are layered over `Data`, and the loose index folds case, so the loser's file replaces what Vortex actually deployed.
- **Impact**: Silent wrong asset or script wins, with no note. Folder-case differences between mods are normal because their authors worked on case-insensitive filesystems. Breaks LMC-ID-009 and the T10.outputs D1 claim "ordered so each deployed file's mod wins". `a_vortex_deployment_gives_its_staged_mods_as_roots_in_winning_order` uses identical case.
- **Suggested Fix**: Index each staged mod's files once under a folded key and look `relPath` up in it. This also removes the files x mods `stat` loop.
- **Test to run**: that test with ModA at `Textures/Shared.dds`, ModB at `textures/shared.dds`, `relPath` `Textures\\Shared.dds`, source ModA. Expected defect: roots `["ModA","ModB"]`, so ModB wins.

## Completeness Checks
- [ ] **SIBLING**: Same pattern checked in related files, catalog rows and games
- [ ] **TESTS**: A regression test pins this specific fix
