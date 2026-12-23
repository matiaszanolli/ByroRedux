# #8080: TD4-2026-12-23-03: Two audit skills cite symbols the code deleted; one of them describes an invariant with no code left to guard

Labels: low, documentation, doc-rot, tech-debt

From `docs/audits/AUDIT_TECH_DEBT_2026-12-23.md` (audit HEAD 77087f049; checked again at origin/main 77087f049 before filing: no commit has landed since the audit, so every finding is as audited).

- **Severity**: LOW
- **Dimension**: 4
- **Location**: `.claude/commands/audit-save/SKILL.md:296` (`FnvHasher`); `.claude/commands/audit-character/SKILL.md:161` (`condition_factor`, `hand_to_hand`)
- **Status**: NEW (gate FAIL, both)
- **Description**:
  - `FnvHasher` (save): #7973 (3ea9526fb, 2026-12-21) deleted save's own wrapper; the fingerprint now uses `byroredux_core::hash::Fnv1a64` (`crates/core/src/hash.rs:51`, used at `crates/save/src/registry.rs:512`).
    Rewrite the bullet to `Fnv1a64` ("canonical FNV-1a 64 constants, hashes names/order/policy only").
  - `condition_factor` / `hand_to_hand` (character): 5044fd74c (2026-12-10) deleted both `OblivionDamageSettings` methods as dead; 1b13d208c restored the settings test without them.
    The skill still lists them as methods and states "The condition factor is `fDamageWeaponConditionBase + ratio·fDamageWeaponConditionMult` ... a restated literal beside any of those settings is the regression".
    `condition_base` / `condition_mult` are still parsed (`with_gmst`) but have **no remaining damage reader** in `crates/core/src/combat.rs` or `byroredux/src/combat/`
    (the only other `condition_base` is the unrelated barter field, `byroredux/src/barter.rs:136`), and `hand_health_*` are likewise read by nothing. Drop the two method names and either delete the
    condition-factor sentence or turn it into an open question for the owner (Oblivion weapon-condition scaling is not applied by any code path).
- **Evidence**: `git grep -nw condition_factor FnvHasher -- '*.rs'` -> empty; `git log -S` -> 5044fd74c, 3ea9526fb.
- **Suggested Fix**: as above. Effort: trivial.

## Completeness Checks
- [ ] **SIBLING**: Same pattern checked in related files
