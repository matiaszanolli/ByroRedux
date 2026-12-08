# #7924 — TD3-2026-12-07-01: Status docs still advertise the deleted KFM parser and Gamebryo 2.3 reference

Labels: low, animation, documentation, doc-rot, tech-debt

**Source**: `docs/audits/AUDIT_TECH_DEBT_2026-12-07.md` · audited at `325a9f05f` · filed against `656a3d804`
**Check at filing**: The files named under Location are unchanged since the audit; the finding was not re-derived at filing.

- **Severity**: LOW
- **Dimension**: 3 Stale docs
- **Location**: `ROADMAP.md` (Animation and actors: "KFM binary parser"), `docs/COMPATIBILITY.md` (row "`.kf` / `.kfm` animation containers", marked done), `README.md` ("docs/legacy/ — Gamebryo 2.3 architecture reference, …")
- **History**: NEW (the `animation.md` copy of the KFM claim is NIF-D4-2026-12-07-01)
- **Age**: 621f56e3f
- **Effort**: trivial
- **Description**: 621f56e3f deleted `crates/nif/src/kfm.rs` and the SDK-derived documents. `docs/legacy/` now holds only `nif.xml`, its licence, the Papyrus API reference and the Creation Engine UI note.
- **Evidence**: `ls docs/legacy`; no `parse_kfm` in any `.rs` file.
- **Impact**: The public compatibility table claims a format the engine does not read.
- **Suggested Fix**: Drop `.kfm` from the two status rows and the Gamebryo 2.3 entry from README.

## Completeness Checks
- [ ] **SIBLING**: Same stale statement checked in other docs and comments

## Related findings from this suite
- NIF-D4-2026-12-07-01: #7884
