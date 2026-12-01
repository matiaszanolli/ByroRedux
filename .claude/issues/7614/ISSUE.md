# #7614: MODS-D2-20: A9 accepts `.egt` texture morphs that nothing composites

Labels: medium, legacy-compat, documentation, doc-rot, game:oblivion, game:fo3, game:fnv

> Filed from the mod-support audit report `AUDIT_MODS_2026-11-30.md` (audited at `12831ea37`; the report is not committed at filing time, so this issue carries the whole finding).

## Pre-filing check
A second reader tried to disprove this against committed code before filing. Result: **CONFIRMED**.

mechanisms.toml A9 lists meshes/**/*.egt as D1; facegen/src/lib.rs says there is no EGT compositor, no code outside the crate parses .egt, and runtime.rs requests only tri and egm. The only facemods hit is a material test string (the facemods half stays plausible only). Closed #3544 was about the unconsumed parser, not the catalog row.

## Finding

- **Severity**: MEDIUM
- **Verification (audit)**: Static reading by one reviewer; the audit did not check it a second time (the pre-filing check above did).
- **Dimension**: Preflight & Catalog Honesty
- **Location**: `mechanisms.toml:287`; `crates/facegen/src/lib.rs:13-17`
- **Mechanism**: A9 (and A5 for facemods)
- **Game**: oblivion, fo3, fnv
- **Status**: NEW (`.egt` CONFIRMED; facemods PLAUSIBLE)
- **Description**: `meshes/**/*.egt` is A9 D1, "M41 FaceGen reads the data". The crate says "There is no EGT texture-morph compositor today". Runtime spawn requests only `tri` and `egm` sidecars (`npc_spawn/resumable/runtime.rs:1188-1200`). Related: a per-NPC `textures/characters/facemods/<plugin>/…dds` classifies A5 D1 (replica). `rg facemods` finds only a material test string, so I found no code that builds that path. To confirm, check that no NIF or record route reaches it in an FNV NPC-overhaul run. A9's `verify` note ("override of FaceGen data by loose path") is still open.
- **Suggested Fix**: Split `.egt` and per-NPC face textures into a D5 entry.

## Completeness Checks
- [ ] **SIBLING**: Same pattern checked in related files, catalog rows and games
