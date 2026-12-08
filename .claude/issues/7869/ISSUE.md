# #7869 — CHAR-2026-12-07-D1-01: The Fallout barter row is in no capture document

Labels: low, character, game:fo3, game:fnv, documentation, doc-rot

**Source**: `docs/audits/AUDIT_CHARACTER_2026-12-07.md` · audited at `325a9f05f` · filed against `656a3d804`
**Check at filing**: The files named under Location are unchanged since the audit; the finding was not re-derived at filing.

- **Severity**: LOW
- **Dimension**: Ruleset Seam
- **Game**: FO3, FNV
- **Source**: GECK wiki *Barter System Formula* and *Item Condition And Value*
- **Location**: `crates/core/src/character/profile.rs:249-261`; `docs/engine/charal-fnv-fo3-ruleset.md`
- **Description**: `SkillLineBarter::FALLOUT` carries seven coefficients, and the price floor, ceiling and condition formula live in `barter.rs` / `barter/fallout.rs`. The FO3/FNV capture, the stated authority for every constant, has no barter section; Skyrim and FO4 have one.
- **Evidence**: A search of `docs/engine` finds no `fBarterBuyBase` or `fItemConditionValue`. The values themselves are correct (table above).
- **Impact**: The next audit or edit has nothing in the repo to check the numbers against.
- **Suggested Fix**: Add a "Barter prices" section citing the two GECK pages and the `ShowBarterMenu` discount.

## Completeness Checks
- [ ] **SIBLING**: Same stale statement checked in other docs and comments
