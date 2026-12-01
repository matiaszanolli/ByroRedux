# #7617: MODS-D3-02: Loose SpeedTree `trees\*.spt` and Oblivion `DistantLOD\*.lod` overrides never reach the mesh provider

Labels: medium, legacy-compat, bug, game:oblivion, game:fo3, game:fnv

> Filed from the mod-support audit report `AUDIT_MODS_2026-11-30.md` (audited at `12831ea37`; the report is not committed at filing time, so this issue carries the whole finding).

## Pre-filing check
A second reader tried to disprove this against committed code before filing. Result: **CORRECTED**.

LOOSE_ASSET_ROOTS has no `trees` or `distantlod`; resolve_spt_model_path and spawn_placement_lod_cell probe has_mesh_exact over the mesh pool only, and the miss warning names no mod. spt/import/mod.rs confirms the billboard-only route that MODS-D2-18(b) describes.

### Correction (this overrides the finding text below where they differ)

The "also reported as MODS-D2-18" part is only partly the same defect. Its item (a) (no `trees` loose root) is this defect. Its item (b) is separate: drawing a billboard placeholder even when the `.spt` comes from an archive is the declared current state (`crates/spt/src/import/mod.rs` module doc; geometry is tracked by #7445-#7451) and adding loose roots will not change it. What (b) leaves open is only whether catalog row A8 should say D1 in the meantime (its stated reason is "crates/spt reads them and imports billboards"); treat that as a wording question, not as part of this fix.

## Finding

- **Severity**: MEDIUM
- **Verification (audit)**: Checked in code: the 12-entry loose root list has neither folder, and the tree consumer asks `has_mesh_exact`. No engine run.
- **Dimension**: Handoffs (mod roots -> asset providers)
- **Location**: `byroredux/src/asset_provider/archive.rs:70-73,171-183`; consumers `byroredux/src/cell_loader/references/synth_child.rs:667` (`has_mesh_exact`), `byroredux/src/cell_loader/placement_lod.rs:215,476-478`
- **Status**: NEW
- **Mechanism**: A8 (D1, catalog `paths = ["trees/**/*.spt"]`), A1 (D1, "loose files outrank every archive")
- **Game**: Oblivion, FO3, FNV (.spt); Oblivion (DistantLOD)
- **Confidence**: CONFIRMED from code
- **Description**: both consumers ask the mesh pool for an exact top-level key (`trees\...`, `distantlod\...`). The pool's loose tier never indexes either folder.
- **Evidence**: `LOOSE_ASSET_ROOTS` has neither entry; `placement_lod_cell_path` returns `distantlod\<w>_<x>_<y>.lod`; `resolve_spt_model_path` probes `has_mesh_exact`. #3735 fixed the archive key shape and #6330 added `geometries` for this same class of omission; neither touched these two.
- **Impact**: a loose replacement tree is ignored and the vanilla `.spt` loads. A new tree shipped only loose does not spawn, and the warning ("resolves in no loaded mesh archive") names no mod. A loose DistantLOD replacement is ignored while preflight reports A8 as D1 "works".
- **Related**: MODS-D3-01; #6200, #6330, #3735.
- **Suggested Fix**: add `trees` and `distantlod` to `LOOSE_ASSET_ROOTS`, and add a guard that every top-level prefix a provider consumer builds is in the list.
- **To confirm**: `build_texture_provider(["--loose-root", tmp])` with `tmp/trees/x.spt`; `has_mesh_exact("trees\\x.spt")` is expected to be false.

#### Same defect, also reported as MODS-D2-18: A8 `.spt` replacements cannot take effect as claimed

- **Dimension**: Preflight & Catalog Honesty
- **Location**: `byroredux/src/asset_provider/archive.rs:70-73,170-182`; `crates/spt/src/import/mod.rs:14-52`
- **Mechanism**: A8
- **Game**: oblivion, fo3, fnv
- **Status**: NEW (CONFIRMED; the geometry build is #7445-#7451)
- **Description**:
  - (a) `LOOSE_ASSET_ROOTS` has no `trees`. A loose `trees/x.spt`, which is the only layout A8's pattern `trees/**/*.spt` matches, is never indexed, so the vanilla archive copy is used. Preflight prints A8 D1 and can name the loose file as winning an asset conflict.
  - (b) Even when read from an archive, what is drawn is a billboard. Its texture comes from `textures\trees\billboards\<stem>.dds`, then TREE `ICON`, and only then a leaf tag in the `.spt`. "The engine route to [the generated tree] is not built". A replacement's definition therefore has at most a fallback texture effect, with no diagnostic.
- **Suggested Fix**: Add `trees` to the loose roots (with a test), and make A8 D5 (target D1) until geometry is routed.

## Completeness Checks
- [ ] **SIBLING**: Same pattern checked in related files, catalog rows and games
- [ ] **LOCK_ORDER**: If a RwLock scope changes, TypeId-sorted acquisition is preserved
- [ ] **TESTS**: A regression test pins this specific fix
