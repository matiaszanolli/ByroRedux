# #7870 — CHAR-2026-12-07-D5-01: Feature-matrix character rows predate the VATS runtime and Skyrim block

Labels: low, character, game:fo3, game:fnv, game:skyrim, documentation, doc-rot

**Source**: `docs/audits/AUDIT_CHARACTER_2026-12-07.md` · audited at `325a9f05f` · filed against `656a3d804`
**Check at filing**: The files named under Location are unchanged since the audit; the finding was not re-derived at filing.

- **Severity**: LOW
- **Dimension**: Coverage and Doctrine
- **Game**: FO3, FNV, Skyrim
- **Location**: `docs/feature-matrix.md:297`, `docs/feature-matrix.md:299`; `docs/engine/vats-limb-captures.md:10`
- **History**: NEW (#6769 fixed an earlier wording of the VATS row)
- **Description**: The VATS row says "console-driven ... no menu, per-limb damage, playback or camera". The menu (#6648), per-part damage (`83e9c6c92`), playback and camera (#6647) have shipped; ROADMAP's #6350 row says so. The rule-row line marks `block` unsupported on Skyrim, which has had it since `1ec097d90`. Separately, the limb capture list still labels the un-cripple threshold VATS-LIMB-005, which the PRD moved to VATS-LIMB-012.
- **Impact**: The status floor under-reports two shipped systems.
- **Suggested Fix**: Rewrite the two rows (limb condition lowering is still absent) and relabel the capture entry.

## Completeness Checks
- [ ] **SIBLING**: Same stale statement checked in other docs and comments
