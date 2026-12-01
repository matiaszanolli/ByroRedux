# #7643: MODS-D2-21: A7 claims sound and voice work on Starfield, which uses Wwise

Labels: low, legacy-compat, documentation, doc-rot, game:starfield

> Filed from the mod-support audit report `AUDIT_MODS_2026-11-30.md` (audited at `12831ea37`; the report is not committed at filing time, so this issue carries the whole finding).

## Pre-filing check
A second reader tried to disprove this against committed code before filing. Result: **CONFIRMED**.

A7 is D1 with starfield in games; no .wem or bank decoder exists (dialogue_voice.rs:369-371, music/translate.rs:339), and sound/**/*.wem matches no pattern. Because .wem files print unclassified, the false claim is mostly in the catalog and PRD table, hence LOW.

## Finding

- **Severity**: LOW
- **Verification (audit)**: Static reading by one reviewer; the audit did not check it a second time (the pre-filing check above did).
- **Dimension**: Preflight & Catalog Honesty
- **Location**: `mechanisms.toml:237`; `ROADMAP.md:215`; `byroredux/src/systems/dialogue_voice.rs:369-371`; `byroredux/src/music/translate.rs:339`
- **Mechanism**: A7
- **Game**: starfield
- **Status**: NEW (CONFIRMED that no `.wem`/bank decoder exists. Whether any Starfield record path can reach a mod's loose WAV or Ogg is not traced)
- **Description**: Starfield voice is `.wem` and its music is Wwise ("out of scope", MUS-NG-005). Nothing decodes either, yet A7 is D1 with `games` including starfield. `sound/**/*.wem` is also unclassified.
- **Suggested Fix**: Add `per_game = { starfield = "D5" }` and a `.wem`/`.bnk` pattern.

## Completeness Checks
- [ ] **SIBLING**: Same pattern checked in related files, catalog rows and games
