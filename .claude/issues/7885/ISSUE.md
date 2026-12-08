# #7885 — NIFAL-2026-12-07-03: The mask-map design text describes a gap that is fixed, and `nifal.md` does not record the pass at all

Labels: low, nifal, game:fo3, game:fnv, documentation, doc-rot

**Source**: `docs/audits/AUDIT_NIFAL_2026-12-07.md` · audited at `325a9f05f` · filed against `656a3d804`
**Check at filing**: The files named under Location are unchanged since the audit; the finding was not re-derived at filing.

- **Severity**: LOW
- **Dimension**: Completeness
- **Tier Violated**: harness-gap (documentation)
- **Game Affected**: FO3, FNV
- **Location**: `docs/engine/material-abstraction.md:262-267`; `docs/prd/reference-lighting.md` (RLT-IBL-015, RLT-IBL-018); `docs/engine/nifal.md`
- **Description**: The design's "Known gap" says `poll_legacy_mask` queues the pair for the first waiting clamp mode only; 0b62670ea fixed that (`bind_waiting` now acquires or uploads per waiting entity). "Its bytes enter the streaming budget only once it is resident" predates 0d1f7f80c (`expect_whole_bytes`). `nifal.md` records the synthetic-height pass as a role written after the boundary but has no entry for the mask pass, which is on by default.
- **Evidence**: `grep -n 'legacy.mask\|DerivedSpecularMask' docs/engine/nifal.md` returns nothing. The PRD revision (7848a8411) is older than both fixes.
- **Impact**: A reader would treat a fixed defect as open, and would not find the second post-boundary writer in the layer's spec.
- **Suggested Fix**: Update the two design paragraphs, add a short "written after the boundary" entry to `nifal.md` beside synthetic height, and raise the PRD status lines at its next revision (owner's document).

## Completeness Checks
- [ ] **SIBLING**: Same stale statement checked in other docs and comments
