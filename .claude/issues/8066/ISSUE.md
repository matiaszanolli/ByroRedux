# #8066: TD2-2026-12-23-04: `spt/generate/fronds.rs` is a rename-copy of `leaves.rs`

Labels: low, speedtree, bug, tech-debt

From `docs/audits/AUDIT_TECH_DEBT_2026-12-23.md` (audit HEAD 77087f049; checked again at origin/main 77087f049 before filing: no commit has landed since the audit, so every finding is as audited).

- **Severity**: LOW
- **Dimension**: 2 Duplication
- **Location**: `crates/spt/src/generate/fronds.rs` (`CORNERS`, `TRIANGLES`, `engine_uv`, `Placed`, `carriers`, `push_frond`, `FrondMesh::is_finite`, `Frond`/`FrondMesh`) vs `crates/spt/src/generate/leaves.rs` (`push_card`, `Card`/`LeafMesh`, ...)
- **Status**: NEW
- **Age**: fronds.rs 86e4c7009 (2026-12-14); leaves.rs 0c7bf4dc4 (2026-11-29)
- **Effort**: small
- **Description**: After mapping `frond|card|leaf` to one token, 89 of fronds.rs's 116 significant lines (77 %) occur verbatim in leaves.rs. The two `carriers` functions (16 lines: the "which branches carry the count" filter over `Carriers::{LastLevel, Childless, EveryBranch}`) are identical, as are the two corner tables, the triangle table, the V-flip `engine_uv`, the `Placed` frame struct and the mesh structs (`positions/normals/uvs/indices` + a record list). `fronds.rs` also has no `sanitized`-style input guard that `leaves.rs` carries for its shape (`finite()`), and a dead `let _x = match choices.position {...}`, which is what a copy that is not kept in step looks like.
- **Suggested Fix**: move `CORNERS`, `TRIANGLES`, `engine_uv`, `Placed`, `carriers` and a generic quad-mesh struct into one module (`generate/quads.rs`, or onto `Skeleton` for `carriers`); `leaves.rs` and `fronds.rs` keep only their placement rule. Callers: `generate/mod.rs`, `tests.rs` (held-carrier test at `:1154`).

## Completeness Checks
- [ ] **SIBLING**: Same pattern checked in related files
- [ ] **TESTS**: A regression test pins this specific fix
