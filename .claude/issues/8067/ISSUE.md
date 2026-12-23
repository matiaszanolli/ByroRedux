# #8067: TD2-2026-12-23-05: two non-NIF producers hand-write all 27 fields of `CachedNifImport` beside the one constructor #5795 made

Labels: low, import-pipeline, bug, tech-debt

From `docs/audits/AUDIT_TECH_DEBT_2026-12-23.md` (audit HEAD 77087f049; checked again at origin/main 77087f049 before filing: no commit has landed since the audit, so every finding is as audited).

- **Severity**: LOW
- **Dimension**: 2 Duplication
- **Location**: `byroredux/src/cell_loader/precombined.rs:1110` (`geometry_only_cached`), `byroredux/src/cell_loader/references/import.rs:564` (`spt_cached_import`); home `byroredux/src/cell_loader/nif_import_registry.rs:492` (`CachedNifImport::from_scene`); five more full literals in test fixtures (`attach_points_spawn_tests.rs:22`, `nif_import_registry_tests.rs:20`, `synthesize_trimesh_tests.rs:287,531`, `finish_partial_tests.rs:30`)
- **Status**: NEW
- **Age**: precombined 067adc345 (2026-06-01); spt 2026-12-05 f7e819506 (`generated_tree` arm)
- **Effort**: small
- **Description**: `from_scene`'s doc says it is "the one constructor both NIF cache-fill paths build through, so a satellite extracted from the scene cannot land on only one path again" (#5795). The two non-NIF producers still spell every field, 27 each, with 21 of them identical (`Default::default()`, `Vec::new()`, `None`, `0`). The struct has no `Default`. Each new field (`furniture`, `pre_merge_materials`, `cell_skin`, ...) needed eight edits (`from_scene`, the two producers, five fixtures), and a missed one is a compile error only because there is no `..` base, so the cost is churn, not silent drift; the shape is the one #6372 (`ItemKind::weapon_stub`) fixed for fixtures.
- **Suggested Fix**: add `CachedNifImport::geometry_only(meshes)` (all satellites empty) and have `from_scene`, `spt_cached_import` (`..geometry_only(imported.meshes)` plus its four values), `geometry_only_cached` and the five test literals build on it.

## Completeness Checks
- [ ] **SIBLING**: Same pattern checked in related files
- [ ] **TESTS**: A regression test pins this specific fix
