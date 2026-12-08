# #7884 — NIF-D4-2026-12-07-01: NIF documentation contradicts the code in four places

Labels: low, nif-parser, nif, documentation, doc-rot

**Source**: `docs/audits/AUDIT_NIF_2026-12-07.md` · audited at `325a9f05f` · filed against `656a3d804`
**Check at filing**: The files named under Location are unchanged since the audit; the finding was not re-derived at filing.

- **Severity**: LOW
- **Dimension**: Geometry Handoff
- **Location**: `docs/engine/animation.md:256-262`, `docs/engine/coordinate-system.md:20-35,80-81,106-109`, `docs/engine/nif-parser.md:5-10`, `crates/nif/src/blocks/tri_shape/bs_tri_shape.rs:42-48`
- **Game Affected**: none at runtime
- **Description**:
  - `animation.md` says "`parse_kfm` stays a parsed, tested, consumer-less catalog layer". `621f56e3f` deleted `crates/nif/src/kfm.rs`, and the same document's status table says no KFM parser is kept.
  - `coordinate-system.md` presents NIF rotations as clockwise-positive and names `euler_zup_to_quat_yup` as the Euler helper. It does not mention that XYZ-Euler rotation keys are counter-clockwise and go through `euler_key_zup_to_quat_yup` (#7768).
  - The `nif-parser.md` introduction gives 99.93% clean for Oblivion and 99.64% for Starfield. Its own per-game table, and this run, say 100% for both.
  - The `BsTriShapeKind` comment says nothing reads `ImportedMesh::bs_sub_index`. `ImportedMesh::hide_skin_partitions` reads it, and the NPC spawn path calls that.
- **Evidence**: `ls crates/nif/src/kfm.rs` fails; `grep -n 7768 docs/engine/coordinate-system.md` is empty; the gate output above; `byroredux/src/npc_spawn/resumable/mod.rs:327`.
- **Impact**: A reader of the coordinate document could route animation keys back through the placement convention (tests would catch it), or look for a parser that no longer exists.
- **Suggested Fix**: Correct the four passages; in `coordinate-system.md` add one paragraph for rotation keys that points at `euler_key_zup_to_quat_yup`.

## Completeness Checks
- [ ] **SIBLING**: Same stale statement checked in other docs and comments
