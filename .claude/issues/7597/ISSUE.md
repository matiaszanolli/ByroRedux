# #7597: MODS-D1-06: `--write` into an existing boot request keeps the other game's `[game]` and `[action]`

Labels: medium, legacy-compat, bug

> Filed from the mod-support audit report `AUDIT_MODS_2026-11-30.md` (audited at `12831ea37`; the report is not committed at filing time, so this issue carries the whole finding).

## Pre-filing check
A second reader tried to disprove this against committed code before filing. Result: **CONFIRMED**.

write_request loads an existing request and assigns only request.mods, with no comparison of request.game against the imported game; the 'rest is kept' behaviour is documented but unchecked.

## Finding

- **Severity**: MEDIUM
- **Verification (audit)**: Static reading by one reviewer; the audit did not check it a second time (the pre-filing check above did).
- **Dimension**: Mod profile / load-order import
- **Location**: `byroredux/src/load_order_import.rs:86-99` (`write_request`)
- **Status**: NEW
- **Mechanism**: T10.outputs
- **Game**: all
- **Description**: If the file exists, only `request.mods` is replaced. Nothing compares `request.game` (profile or `data_dir`) with the game the import ran for. The module's own example writes `--game fnv ... --write ~/.byroredux/boot.toml`, the shared launcher path.
- **Impact**: The result is FNV plugins under `--game skyrim_se`. The bare names do not resolve, the session plugin is unreadable and boot is refused. A kept `cell` or `continue` action from the other game also carries over. The command prints "launch with --boot".
- **Suggested Fix**: Refuse, or replace `[game]` and drop `[action]` with a note, when the existing request names another game or install.
- **Test to run**: extend `writing_keeps_the_rest_of_an_existing_request`: existing `for_profile("skyrim_se")`, import run as fnv; the written profile stays `skyrim_se`.

## Completeness Checks
- [ ] **SIBLING**: Same pattern checked in related files, catalog rows and games
- [ ] **TESTS**: A regression test pins this specific fix
