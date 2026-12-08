# #7914 — SF-2026-12-07-D3-01: Starfield status text lags the material-maps work

Labels: low, import-pipeline, legacy-compat, game:starfield, documentation, doc-rot

**Source**: `docs/audits/AUDIT_STARFIELD_2026-12-07.md` · audited at `325a9f05f` · filed against `656a3d804`
**Check at filing**: The files named under Location are unchanged since the audit; the finding was not re-derived at filing.

- **Severity**: LOW (documentation)
- **Dimension**: 3 (CDB)
- **Location**: `docs/feature-matrix.md:375`; `.claude/commands/audit-starfield/SKILL.md` (Dim 3 "Phase-2 state", Dim 4 TXST sentence, Phase 3 summary and remaining-work chain)
- **Description**: The feature matrix still says "Starfield CDB material system ✓ Phase 1" (written 2026-06-02), although Phase 2 (#3398) and the material maps (#7419) have shipped. The skill still says slot 5 `_ao` is parked, `TX17` is unmodelled and occlusion is yet to be implemented. a1c54f0b9 (#7423) shipped all three and updated four other audit skills, not this one.
- **Impact**: the next auditor is told that a live role is parked.
- **Related**: #7421, #7422, #7423; CHAR-2026-12-07-D5-01 covers other stale rows of the same matrix.
- **Suggested Fix**: update the matrix row and the skill's four places.

## Completeness Checks
- [ ] **SIBLING**: Same stale statement checked in other docs and comments

## Related findings from this suite
- CHAR-2026-12-07-D5-01: #7870
