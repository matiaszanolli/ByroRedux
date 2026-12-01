# #7608: MODS-D2-12: N6 says behaviour-generator output works on Skyrim, where actor behaviour graphs are not executed

Labels: medium, legacy-compat, documentation, doc-rot, game:skyrim, game:fo4

> Filed from the mod-support audit report `AUDIT_MODS_2026-11-30.md` (audited at `12831ea37`; the report is not committed at filing time, so this issue carries the whole finding).

## Pre-filing check
A second reader tried to disprove this against committed code before filing. Result: **CONFIRMED**.

mechanisms.toml N6 is D1 while its reason says the modded-graph runtime is unverified; actor graphs are queued only from RACE SubgraphData (systems/archetype_idle.rs, FO4 SGNM), animation.rs:22-24 says Skyrim's behavior project is not executed, and nothing reads animationdata*singlefile.txt.

## Finding

- **Severity**: MEDIUM
- **Re-rated**: the first pass rated this HIGH. It is a wrong statement in the pre-launch report or catalog; no special rule in `_audit-severity.md` raises that, so the decision tree gives MEDIUM.
- **Verification (audit)**: Static reading by one reviewer; the audit did not check it a second time (the pre-filing check above did).
- **Dimension**: Preflight & Catalog Honesty
- **Location**: `mechanisms.toml:514`; `byroredux/src/asset_provider/animation.rs:22-24`; `asset_provider/actor_graph.rs:1`
- **Mechanism**: N6
- **Game**: skyrim (fo4 unverified)
- **Status**: NEW (CONFIRMED for Skyrim; fo4 PLAUSIBLE. Related: #6674, whose LMC-ANIM-001 box is unchecked)
- **Description**: The entry's own reason says "The modded-graph runtime is unverified", yet it is D1. On Skyrim the engine "deliberately doesn't execute" the behaviour project, and `feature-matrix.md:392` lists general NPC locomotion from behaviour graphs as a gap. Actor graphs are built from FO4 RACE subgraph data. Nothing reads `animationdatasinglefile.txt` or `animationsetdatasinglefile.txt`. `meshes/**/*.hkx` also files every mod animation as N6 D1, while Skyrim installs only selected IDLE clips and a hardcoded walk. For FO4, confirming needs a modded-graph run (#6557 shows gaps even on vanilla graphs).
- **Impact**: FNIS, Nemesis and Pandora output preflights as working and has no effect on Skyrim.
- **Suggested Fix**: Make it D5 for skyrim with target D1, and keep fo4 at D5 until a corpus scenario passes. Split plain clip replacement from generator output.

## Completeness Checks
- [ ] **SIBLING**: Same pattern checked in related files, catalog rows and games
