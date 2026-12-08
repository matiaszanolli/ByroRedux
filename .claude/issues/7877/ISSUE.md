# #7877 — EXT-D3-2026-12-07-01: `taa.comp` still describes the removed ground-cover reactive value

Labels: low, terrain-exterior, shaders, documentation, doc-rot

**Source**: `docs/audits/AUDIT_EXTERIOR_2026-12-07.md` · audited at `325a9f05f` · filed against `656a3d804`
**Check at filing**: The files named under Location are unchanged since the audit; the finding was not re-derived at filing.

- **Severity**: LOW (doc rot)
- **Dimension**: Ground-cover pipeline
- **Tier Violated**: n/a
- **Game Affected**: all
- **Location**: `crates/renderer/shaders/taa.comp` (comment above the velocity-adaptive weight: "ground-cover blend transitions write 0.9")
- **Description**: The blend transitions were removed by `af8323881`. Since `0800e7534`, every blade pixel writes `BLADE_TAA_REACTIVE` (0.8) while TAA resolves the frame, and 0 under FSR.
- **Evidence**: `crates/renderer/src/vulkan/groundcover.rs` `blade_temporal_reactive`.
- **Impact**: A reader tuning TAA would look for a transition mask that no longer exists.
- **Suggested Fix**: Name the blade value and its FSR exception in the comment.

## Completeness Checks
- [ ] **SIBLING**: Same stale statement checked in other docs and comments
