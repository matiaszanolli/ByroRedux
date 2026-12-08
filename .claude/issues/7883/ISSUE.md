# #7883 — NIF-D1-2026-12-07-01: Two new NIF consumers do not report a partial scene

Labels: low, nif-parser, nif, game:fo3, game:fnv, bug

**Source**: `docs/audits/AUDIT_NIF_2026-12-07.md` · audited at `325a9f05f` · filed against `656a3d804`
**Check at filing**: The files named under Location are unchanged since the audit; the finding was not re-derived at filing.

- **Severity**: LOW
- **Dimension**: Stream Position
- **Location**: `byroredux/src/systems/vats_view.rs:52-62`, `byroredux/src/menuxml_loading/spinner.rs:135`
- **Game Affected**: FO3 / FNV (bsver 34) VATS camera and loading wheel; only modded or damaged files, since all 139 vanilla camera meshes import
- **Description**: Both parse a NIF and keep the import without calling `note_scene_health`. `load_camera_model` stores the result in `VatsCameraModels` for the rest of the session, and drops the parse error with `.ok()`, so a file that fails to parse is logged as "no camera in '{path}'". The guard `every_scene_consumer_reports_partial_scenes` (`byroredux/src/parsed_nif_cache.rs`) scans only four `cell_loader` files, so it cannot see either site.
- **Evidence**: `extract(&path).and_then(|bytes| byroredux_nif::parse_nif(&bytes).ok()).and_then(|scene| byroredux_nif::anim::import_camera_path(&scene))`. Both sites arrived after the baseline (`5d7ca28e0`, `11f7b4210`).
- **Impact**: A truncated or recovered file is used with no path-named warning and is not counted in `partial_nifs=`. `parse_nif` still logs its own warning, but without the file name.
- **Related**: #6115, #6300. The two `.kf` loaders (`npc_spawn/anim_clips.rs`, `scene.rs`) are older and have the same shape.
- **Suggested Fix**: Call `note_scene_health` at both sites, log the parse error in `load_camera_model`, and add the two files to the guard's list.

## Completeness Checks
- [ ] **SIBLING**: Same pattern checked in related files
- [ ] **TESTS**: A regression test (or the repaired gate) pins this specific fix
