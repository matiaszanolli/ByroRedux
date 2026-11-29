# #7507: TD3-2026-11-28-09: README still calls weapon selection and the visible player mesh follow-up work

https://github.com/matiaszanolli/ByroRedux/issues/7507
labels: low, gameplay, tech-debt, documentation, doc-rot

From the tech-debt audit of 2026-11-28 (`docs/audits/AUDIT_TECH_DEBT_2026-11-28.md`, not committed yet). Audited at a8ee65d44; checked again at b6449ff48 before filing.

- **Severity**: LOW
- **Dimension**: 3
- **Location**: `README.md:91-92`
- **Age**: 09682c71b1 (2026-08-15). **Effort**: trivial (README is at its 600-line ceiling; shorten, do not add)
- **Evidence**: "Weapon selection and visible player-mesh attachment remain follow-up work." `crates/native-ui/src/game_menu.rs:716-717` offers "Right hand" and "Left hand" equip actions (`InventoryAction::{ToggleEquip, EquipLeft}`), and `feature-matrix.md:290` records the visible player mesh as shipped.
- **Suggested Fix**: Delete the sentence.

**Checked before filing:** The central claim was re-checked in the source at b6449ff48.

## Completeness Checks
- [ ] **SIBLING**: Same pattern checked in related files
