# #7929 — TD7-2026-12-07-04: Menu canvas sizes are chosen by comparing the profile's log label

Labels: low, ui, bug, tech-debt

**Source**: `docs/audits/AUDIT_TECH_DEBT_2026-12-07.md` · audited at `325a9f05f` · filed against `656a3d804`
**Check at filing**: The files named under Location are unchanged since the audit; the finding was not re-derived at filing.

- **Severity**: LOW
- **Dimension**: 7 Magic numbers
- **Location**: `byroredux/src/menuxml_document.rs` (`MenuDocument::open`)
- **Effort**: small
- **Description**: Three match guards compare `assets.profile.menu.label` with `"Oblivion"`, `"Fallout 3"` and `"Fallout: New Vegas"`. `MenuProfile::label` is documented as "Human label for logs".
- **Evidence**: `if assets.profile.menu.label != "Oblivion" =>`.
- **Impact**: Renaming a log label silently changes menu canvas sizes, and any other label takes the Fallout branch for level-up.
- **Suggested Fix**: Give `MenuProfile` a family enum, or per-menu canvas fields, and match on that.

## Completeness Checks
- [ ] **SIBLING**: Same pattern checked in related files
- [ ] **TESTS**: A regression test (or the repaired gate) pins this specific fix
