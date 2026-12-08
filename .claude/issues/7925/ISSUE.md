# #7925 — TD3-2026-12-07-02: `VATS_SIDE_INDICES` was inserted under `OBLIVION_DIALECT`'s doc block

Labels: low, scripting, documentation, doc-rot, tech-debt

**Source**: `docs/audits/AUDIT_TECH_DEBT_2026-12-07.md` · audited at `325a9f05f` · filed against `656a3d804`
**Check at filing**: The files named under Location are unchanged since the audit; the finding was not re-derived at filing.

- **Severity**: LOW
- **Dimension**: 3 Stale docs
- **Location**: `crates/scripting/src/condition/catalog.rs` (`VATS_SIDE_INDICES`, `OBLIVION_DIALECT`)
- **Age**: d46924740, 2026-12-04
- **Effort**: trivial
- **Description**: The Oblivion dialect documentation now heads the FO3 / FNV VATS index array, and `OBLIVION_DIALECT`, which several doc links point at, has none.
- **Evidence**: `scripts/check-rust-doc-owners.py a8ee65d44 HEAD` reports "`VATS_SIDE_INDICES` picked up documentation from `OBLIVION_DIALECT`". CI checks only each push's own range, so a later green run does not revisit it. The same local run also reports `mesh.rs` (already REN-2026-12-07-D5-01), `limbs.rs` (a false positive: the text is on the function it describes) and a group heading in `records/items.rs` that names only 4 of the 11 `WEAP_DNAM_*` offsets below it.
- **Impact**: The dialect's rule is read as the VATS array's.
- **Suggested Fix**: Move the first block down to `OBLIVION_DIALECT`.

## Completeness Checks
- [ ] **SIBLING**: Same stale statement checked in other docs and comments

## Related findings from this suite
- REN-2026-12-07-D5-01: #7894
