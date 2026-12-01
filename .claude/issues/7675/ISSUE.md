# #7675 Bone-palette packing Phase 2: copy bound bones only

Part of #7672. PRD [§9 Phase 2](https://github.com/matiaszanolli/ByroRedux/blob/main/docs/prd/bone-palette-packing.md#9-delivery-sequence). Blocked by #7674, and runs only if Q3 opens it: some baselined cell has a padding fraction ≥ 50 %.

Keep the fixed 144 stride but copy bound bones only. No shader changes. Starting point at HEAD:
- The per-frame staging copy moves the full stride (`upload.rs:385-395`).
- The first-sight bind-inverse upload pads to 144 (`app_frame.rs:1848-1860`).
- The first-sight palette dispatch covers the stride (`dispatch_skin_and_cluster.rs:186-193`).
- Both device buffers are created uninitialised (`buffers.rs:694`, `buffers.rs:773`), so the padding is defined only because those copies write it.

The shaders still clamp to `MAX_BONES_PER_MESH − 1`, so UPL-004 has to keep the padding they can reach defined (PRD §6 row 5).

## Acceptance Criteria
- [ ] BPP-UPL-001: the per-frame `bone_world` staging copy moves each dirty entity's bound bones and no more
- [ ] BPP-UPL-002: the first-sight bind-inverse upload copies bound bones, with no identity padding
- [ ] BPP-UPL-003: the palette dispatch for a first-sight entity covers its span, not a 144-bone stride
- [ ] BPP-UPL-004: before a span is first read, its padding holds identity in `bind_inverses_persistent` and in every frame-in-flight device `bone_world` buffer, written once per span assignment
- [ ] BPP-G-002: in the stepped before/after pair, upload bytes are at or under 64 B × the bound bones of the frame's dirty spans (§7.2 item 5) and fall by the before build's copied-set padding fraction, to within 5 %
- [ ] BPP-COR-003 / BPP-G-005: on the five cells, `skin.coverage` reports `coverage: full` with the baseline's `dispatches_total` (§7.2 item 2), and `skin_pool_overflow_attempts` is no higher than the baseline (item 3)
- [ ] BPP-COR-004: `cargo test -p byroredux-core --features inspect`, `cargo test -p byroredux-renderer` and `cargo test -p byroredux --test skinning_e2e -- --ignored` pass (§7.2 item 6)

**Exit (PRD §9):** acceptance items 1, 2, 3, 5 and 6 pass on the five cells, and in the stepped before/after pair the upload bytes fall by the before build's copied-set padding fraction, to within 5 %.

