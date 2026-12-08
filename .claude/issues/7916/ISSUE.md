# #7916 — TD1-2026-12-07-02: `texture_registry/mod.rs` crossed 2000 production lines (1939 to 2032)

Labels: low, renderer, bug, tech-debt

**Source**: `docs/audits/AUDIT_TECH_DEBT_2026-12-07.md` · audited at `325a9f05f` · filed against `656a3d804`
**Check at filing**: The files named under Location are unchanged since the audit; the finding was not re-derived at filing.

- **Severity**: LOW
- **Dimension**: 1 Complexity
- **Location**: `crates/renderer/src/texture_registry/mod.rs`
- **Effort**: small
- **Description**: Besides the types and constructor, the module owns the whole bindless descriptor layer: layout and pool builders, pending set writes, the first-level table writes and `recreate_descriptor_sets`.
- **Evidence**: `prod_loc` gives 2032; 1939 at a8ee65d44.
- **Impact**: Descriptor-write changes and registry changes collide.
- **Related**: TD1-01
- **Suggested Fix**: Move the descriptor layer to `texture_registry/descriptors.rs`. The descriptor guard's `texture_registry/mod.rs` exemptions (`vulkan/descriptors.rs`) move with it.

## Completeness Checks
- [ ] **SIBLING**: Same pattern checked in related files
- [ ] **UNSAFE**: If the fix adds `unsafe`, a safety comment states the upheld invariant
- [ ] **DROP**: If Vulkan objects change, the Drop impl is still reverse-order correct
- [ ] **TESTS**: A regression test (or the repaired gate) pins this specific fix
