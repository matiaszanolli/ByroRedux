# #8069: TD2-2026-12-23-07: three FO4/Skyrim clip installers repeat the "install one-shot, read its duration" tail, and the Draugr installer predates `load_character_clip` and copies its decode chain

Labels: low, animation, bug, tech-debt

From `docs/audits/AUDIT_TECH_DEBT_2026-12-23.md` (audit HEAD 77087f049; checked again at origin/main 77087f049 before filing: no commit has landed since the audit, so every finding is as audited).

- **Severity**: LOW
- **Dimension**: 2 Duplication
- **Location**: `byroredux/src/asset_provider/animation.rs:308`, `:332`, `:359` (the `get(handle).map(|clip| clip.duration)?` tail in `load_skyrim_sit_clip`, `load_fallout4_sit_clip`, the `load_fallout4_sleep_clips` closure); `:455-495` (`populate_draugr_combat_clips`'s `decode_one` closure) vs `:375-410` (`load_character_clip`)
- **Status**: NEW
- **Age**: `load_character_clip` and the sit/sleep installers 374607963 / 869d93f9f (2026-12-22/23); Draugr installer ec3a18d2f (2026-09-21)
- **Effort**: trivial
- **Description**: Three installers call `load_character_clip(..., one_shot = true, None)?` and then look the handle up in `AnimationClipRegistry` for its duration. The Draugr combat installer is the same chain (extract skeleton, `decode_skeleton`, extract and `decode_animation` per take, `convert_hkx_clip(..., true, None)`, `get_or_insert_by_path`) hand-written, including its own already-registered short-circuit, with its own warn strings; it pre-dates the helper, which now owns that sequence. `load_character_clip` re-decodes the rig skeleton per call, which is the one reason to keep the Draugr closure (a shared skeleton), so the fix carries that.
- **Suggested Fix**: add `load_one_shot_clip(world, provider, rig, path, name) -> Option<(u32, f32)>` and use it in the three installers; let `load_character_clip` take an already-decoded skeleton (or a small `CharacterRig` for `skeletonf.hkx`) so the Draugr installer calls it three times and keeps its all-or-nothing install rule.

## Completeness Checks
- [ ] **SIBLING**: Same pattern checked in related files
- [ ] **TESTS**: A regression test pins this specific fix
