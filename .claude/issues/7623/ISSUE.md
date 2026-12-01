# #7623: MODS-D3-08: Activation reach is a hard-coded 192 BU; a mod's `iActivatePickLength` is ignored

Labels: medium, legacy-compat, bug, game:oblivion, game:fo3, game:fnv

> Filed from the mod-support audit report `AUDIT_MODS_2026-11-30.md` (audited at `12831ea37`; the report is not committed at filing time, so this issue carries the whole finding).

## Pre-filing check
A second reader tried to disprove this against committed code before filing. Result: **CONFIRMED**.

INTERACTION_REACH_BU = 192.0 is the only reach used at interaction.rs:186/349/544 for every game; only SpellCastModel::with_gmst reads iActivatePickLength. The local GECK settings list gives 150 and the Oblivion ruleset records stock 150; none of the five checked vanilla masters authors the GMST, so a mod's GMST is the override that is ignored.

## Finding

- **Severity**: MEDIUM
- **Verification (audit)**: Static reading by one reviewer; the audit did not check it a second time (the pre-filing check above did).
- **Dimension**: Handoffs (GMST overrides, LMC-SET-002)
- **Location**: `byroredux/src/interaction.rs:25-29,186,349,544`
- **Status**: NEW (#5124 closed is about the ray origin)
- **Mechanism**: R10
- **Game**: Oblivion, FO3, FNV (setting name documented). Skyrim/FO4 name not verified here.
- **Confidence**: CONFIRMED the constant is never overridden; PLAUSIBLE as to which setting each game's original reads for activation
- **Description**: GECK wiki *IActivatePickLength*: "The distance the player can activate, pick up and grab objects from", default 150. The engine uses `INTERACTION_REACH_BU = 192.0` for every game, justified only as "the familiar Creation-era default". The same setting is already read from the merged index for the Oblivion Touch ray (`crates/core/src/character/spell_cast.rs:178`).
- **Evidence**: no reader of the setting in `interaction.rs`. LMC-SET-002's measurement "finds only hard-codes whose code names the setting", and this one does not.
- **Impact**: activation-distance tweak mods do nothing, silently; unmodded FNV/FO3/Oblivion reach is also 192 against a documented 150.
- **Related**: #6567 class; `/audit-gameplay`.
- **Suggested Fix**: read the setting from the merged index with the documented per-game default.

## Completeness Checks
- [ ] **SIBLING**: Same pattern checked in related files, catalog rows and games
- [ ] **LOCK_ORDER**: If a RwLock scope changes, TypeId-sorted acquisition is preserved
- [ ] **TESTS**: A regression test pins this specific fix
