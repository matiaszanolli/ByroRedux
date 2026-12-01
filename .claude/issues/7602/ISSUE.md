# #7602: MODS-D2-03: Only SCPT records are scanned, so embedded result scripts are never examined

Labels: medium, legacy-compat, bug, game:oblivion, game:fo3, game:fnv

> Filed from the mod-support audit report `AUDIT_MODS_2026-11-30.md` (audited at `12831ea37`; the report is not committed at filing time, so this issue carries the whole finding).

## Pre-filing check
A second reader tried to disprove this against committed code before filing. Result: **CONFIRMED**.

preflight.rs:351 iterates only index.scripts (filled only by the SCPT arm); quest stage result_script, INFO result_script_begin/end and perk-entry embedded scripts are separate ScriptRecords (embedded_script_at in quest.rs, dialogue.rs, magic.rs) never scanned. #6671's unchecked LMC-SCR-005 box does not mention embedded scripts; PRD DX-001 note does scope the built slice to SCPT.

## Finding

- **Severity**: MEDIUM
- **Verification (audit)**: Static reading by one reviewer; the audit did not check it a second time (the pre-filing check above did).
- **Dimension**: Preflight & Catalog Honesty
- **Location**: `byroredux/src/preflight.rs:337-372`; `crates/plugin/src/esm/records/misc/quest.rs:86`, `misc/dialogue.rs:390`
- **Mechanism**: S4.uncovered, S3
- **Game**: oblivion, fo3, fnv
- **Status**: NEW (CONFIRMED)
- **Description**: The scan walks `index.scripts`, which only the `SCPT` arm fills. Quest stage `result_script` and INFO `result_script_begin`/`end` are separate `ScriptRecord`s that the engine runs (`obscript_results.rs`, `systems/npc_dialogue.rs:603`). LMC-SCR-005 says "every script in the profile". The report prints an ObScript count and "every item is classified" without saying these are excluded. The PRD's DX-001 note scopes the built slice to SCPT; the report does not. I did not check whether terminal, package and perk embedded scripts are decoded.
- **Impact**: Extender calls in dialogue and quest results, which are common in quest mods, are invisible.
- **Suggested Fix**: Walk the embedded script records of the plugin's index too.

## Completeness Checks
- [ ] **SIBLING**: Same pattern checked in related files, catalog rows and games
- [ ] **TESTS**: A regression test pins this specific fix
