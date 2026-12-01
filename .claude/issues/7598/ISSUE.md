# #7598: MODS-D1-07: Imports from `plugins.txt` / `loadorder.txt` skip the masters-first placement the cited libloadorder applies on load

Labels: medium, legacy-compat, bug

> Filed from the mod-support audit report `AUDIT_MODS_2026-11-30.md` (audited at `12831ea37`; the report is not committed at filing time, so this issue carries the whole finding).

## Pre-filing check
A second reader tried to disprove this against committed code before filing. Result: **CONFIRMED**.

order_plugins consults Available.master only in the timestamp-without-list branch. Checked upstream libloadorder at c9ea87f9ce: load_unique_plugins inserts via generic_insert_position (masters ahead of non-masters), asterisk/textfile/timestamp loads call hoist_masters, and total_insertion_order keeps the last duplicate (importer keeps the first).

## Finding

- **Severity**: MEDIUM
- **Verification (audit)**: Static reading by one reviewer; the audit did not check it a second time (the pre-filing check above did).
- **Dimension**: Mod profile / load-order import
- **Location**: `crates/plugin/src/load_order_import.rs:613-662, 698-713`
- **Status**: NEW
- **Mechanism**: A3 / T10.outputs
- **Game**: Skyrim SE, Skyrim LE, FO4, Starfield; Oblivion/FO3/FNV when a `loadorder.txt` is used
- **Description**: Only the timestamp-without-list branch partitions masters first. In libloadorder at the cited commit, `load_unique_plugins` inserts each listed plugin through `generic_insert_position` (a master-flagged plugin goes before the first non-master unless a master pulls it earlier). Asterisk and textfile loads then call `hoist_masters`. `has_master_flag` exists but is not consulted on those branches. Activation adds nothing here: it hoists only declared masters (by design for hand profiles). A second difference: `total_insertion_order` keeps the last duplicate entry, while the importer keeps the first.
- **Impact**: For a list not already sorted (hand-edited, or written by a tool that does not sort), an `.esm` or master-flagged plugin listed after an `.esp` loads before it in the game but after it here, so override winners differ with no note. Lists written by libloadorder or MO2 are normally sorted, which limits reach.
- **Suggested Fix**: Apply the stable masters-first partition to the imported sequence for every method and note each move. Verify esplugin's extension rule for `.esm`/`.esl` on SSE/FO4 before relying on the flag alone (not checked here).
- **Test to run**: SSE rules, `plugins.txt` `*Mod.esp\n*Late.esm\n` (Late flagged, no relation); the import yields Mod before Late.

## Completeness Checks
- [ ] **SIBLING**: Same pattern checked in related files, catalog rows and games
- [ ] **TESTS**: A regression test pins this specific fix
