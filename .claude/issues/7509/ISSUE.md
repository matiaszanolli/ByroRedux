# #7509: TD3-2026-11-28-11: The Oblivion damage capture and `combat.rs` module doc describe deleted functions and a closed question

https://github.com/matiaszanolli/ByroRedux/issues/7509
labels: low, character, combat, tech-debt, documentation, doc-rot, game:oblivion

From the tech-debt audit of 2026-11-28 (`docs/audits/AUDIT_TECH_DEBT_2026-11-28.md`, not committed yet). Audited at a8ee65d44; checked again at b6449ff48 before filing.

- **Severity**: LOW
- **Dimension**: 3
- **Location**: `docs/engine/charal-oblivion-ruleset.md:483-492,532,550`; `crates/core/src/combat.rs:17-28`
- **Age**: functions removed by 12189f685 (2026-11-22, #7199). **Effort**: trivial
- **Evidence**: The capture says "BUILT ... as `oblivion_weapon_damage_multiplier`", "`combat::oblivion_hand_to_hand_damage(strength, skill, luck)`", "`combat::modified_skill(skill, luck)`" and "no attack-resolution system exists yet to wire it into". Code now has methods on `OblivionDamageSettings` (`combat.rs:152,165,197`), and `byroredux/src/combat.rs` resolves attacks. The module doc calls "the open design question tracked by #2962" unresolved and "zero-caller state"; #2962 is closed.
- **Suggested Fix**: Name the `OblivionDamageSettings` methods; reduce the module doc to who calls what today.

**Checked before filing:** The quoted stale text was found again at b6449ff48; the contradicting evidence was not all re-read.

## Completeness Checks
- [ ] **SIBLING**: Same pattern checked in related files
