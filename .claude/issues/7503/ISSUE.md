# #7503: TD3-2026-11-28-05: `feature-matrix.md` contradicts itself on MCM, CHARAL leveling and regen, native HUD, and AI procedure count

https://github.com/matiaszanolli/ByroRedux/issues/7503
labels: low, tech-debt, documentation, doc-rot

From the tech-debt audit of 2026-11-28 (`docs/audits/AUDIT_TECH_DEBT_2026-11-28.md`, not committed yet). Audited at a8ee65d44; checked again at b6449ff48 before filing.

- **Severity**: LOW (promotion candidate: status floor)
- **Dimension**: 3
- **Location**: `docs/feature-matrix.md:382,422` vs `:220`; `:354-363` vs `:308-309`; `:290` vs `:269`; `:96`
- **Age**: CHARAL prose 801083125 (10-17) and 68f200ec42 (10-26); MCM rows 11-23 (693081ef18, two lines after e01ca71f02 the same day). **Effort**: small
- **Evidence**:
  - MCM: `:382` "the page has no data source yet" and `:422` "the page exists but shows nothing until the model feeds it". `:220` says three front ends are built on one page "fed from `McmHost` by `byroredux/src/mcm_page.rs`"; that file reads `McmHost` at `:25`.
  - Leveling: `:354-355` "Oblivion, FO76 and Starfield still have no live leveling path". `:308` says Oblivion has skill-use leveling; `skill_use_emit::oblivion_level_system` is scheduled at `boot/schedule/late/scripted_combat.rs:95`.
  - Regen: `:359-363` "live for FO3/FNV Action Points only ... the Fatigue/Magicka lanes are inert everywhere". `:309` and the gap table say they are live on Oblivion (#7197); `crates/core/src/character/regen.rs:37` has `build_tes_pool_regen` install them.
  - HUD: `:290` "general HUD bars and quest-objective presentation remain open". `:269` marks P3 closed with "Native HUD bars / crosshair / interaction prompts / notifications / objective text".
  - AI: `:96` "10 of ~17 `PACK` procedures have a runtime", then the same section adds Flee, UseWeapon, UseItemAt, Find, Accompany and Ambush. README says fourteen.
- **Impact**: A reader can quote either answer.
- **Suggested Fix**: Delete the older sentence in each pair; replace the typed procedure count with a pointer to ROADMAP's M42 row.

**Checked before filing:** The quoted stale text was found again at b6449ff48; the contradicting evidence was not all re-read.

## Completeness Checks
- [ ] **SIBLING**: Same pattern checked in related files
