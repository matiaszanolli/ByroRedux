**HEAD**: 325a9f05f · **Baseline**: docs/audits/AUDIT_NIFAL_2026-11-08.md (HEAD 51ce1c2f9) · **Audited**: 1, 2, 3, 7, 8, 9 · **Unchanged since baseline (skimmed)**: 4, 5, 6 (only tests, mechanical refactors and one pinned fix)

# NIFAL Audit — 2026-12-07

Run solo (no dimension agents) against the frozen worktree. Delta window: 1861 commits since 51ce1c2f9. Scratch notes and probe output are in `/tmp/audit/byro-1207/nifal/`.

**Result: 0 CRITICAL / 1 HIGH / 1 MEDIUM / 1 LOW.** The HIGH is not new code. It is a long-standing arm of the glass classifier that had never been counted on shipped data. The MEDIUM is in the legacy specular-mask pass that landed this week.

## Guards run

| Command | Result |
|---|---|
| `cargo test -p byroredux --bin byroredux` filtered to material_translate, spawner and shared-attach guards, role-list and colour-space guards, CDB blend, animation harnesses, particle overlays, legacy_mask, static_height | 158 passed, 0 failed, 2 ignored |
| `cargo test -p byroredux-nif --lib` filtered to dispatch coverage, light dispatch, walkers, units, tangents, collision, anim, slot_role, types | 245 passed |
| `cargo test --release -p byroredux-nif --test translation_completeness -- --ignored cross_game_translation_completeness` | passed, floors and ceilings held on all 8 games |

No engine run, so neither rendering consequence below was checked on screen. Both are traced from the classifier output to the shader branch.

## Data probe used by findings 01 and 02

`/tmp/audit/byro-1207/nifal/probe/` includes `byroredux/src/helpers.rs` verbatim, so the glass and mirror decision is the production function. It feeds it `import_nif` output with the same arguments `translate_material` passes, then applies the `bind_legacy_mask_maps` gate (route from `classify_pbr_keyword_routed`, no height role, normal-map alpha that varies, decoded with the same `Rgba8::decode_dds`). Counts are per shape per NIF in the base mesh BSA, not per placement.

## Executive summary

| Category | Status |
|---|---|
| Material | one HIGH (glass arm), one MEDIUM (post-boundary mask pass) |
| Geometry / Transform | converged |
| Skinning and Lights | converged (cell-path binding goes through the one translator) |
| Nodes | triaged (parked-field grep empty) |
| Particles | converged |
| Collision | converged |
| Animation | converged (XYZ-Euler, partial-pose and accumulation-root changes reviewed) |
| Shader flags / texture roles | converged |
| Completeness signal | green |

## Per-category tier matrix

| Category (boundary fn) | single-boundary | no-fabrication | no-leak | no-render-time-fallback |
|---|---|---|---|---|
| Material (`translate_material`) | **02** | **01** | pass | pass |
| Geometry (`import/mesh/*`, `coord`, `units`) | pass | pass | pass | pass |
| Skinning / Lights (`attach_nif_skin_binding`, `walk/lights.rs`) | pass | pass | pass | pass |
| Nodes (parked passthroughs) | N-A | N-A | pass | N-A |
| Particles (`apply_emitter_overlays`) | pass | pass | pass | pass |
| Collision (`resolve_shape_inner`) | pass | pass | pass | N-A |
| Animation (`convert_nif_clip` / `convert_hkx_clip`) | pass | pass | pass | N-A |
| Textures / flags (`slot_to_role`, `merge.rs`) | pass | pass | pass | pass |

## Findings

### NIFAL-2026-12-07-01: A mesh name containing "window", "jar" or "glass" turns solid alpha-tested walls, ceilings and signs into refractive glass
- **Severity**: HIGH
- **Dimension**: Material
- **Tier Violated**: no-fabrication
- **Game Affected**: FO3, FNV (0 cases on Skyrim SE and Oblivion in the same probe; FO4, FO76 and Starfield not probed)
- **Location**: `byroredux/src/helpers.rs:129-130` (`keyword_match`), `:220-244` (the gates after it); `byroredux/src/material_translate.rs` (`translate_material_with_provenance`, passes `source.has_alpha || source.alpha_test` as coverage); `crates/core/src/ecs/components/material.rs:1176-1181` (`is_glass_keyword_path`)
- **Status**: NEW (sibling of the closed #4391, which fixed the same population only for the `window_env_mapping` arm)
- **Description**: The classifier accepts a glass word in the **mesh name** alone, and counts an alpha-test bit as transparent coverage. Bethesda exporters name every shape after its model (`NVGSRmWallGlass:3`, `FacRmWindowAMid:0`), so one word in the file name marks every alpha-tested shape in it, whatever its texture. The words are plain substrings: "jar" matches `StreetSignMDJarndyceWay`, and "window" matches `VRmOverseerOfficeNoWindowR01`. Such a shape gets `material_kind = 100`, roughness 0.10 and the glass IOR.
- **Evidence**: Shapes that are glass through the mesh name only (no glass word in the base texture path, alpha test with no blend), and whose base texture keeps at least 95 % of its texels above the alpha threshold, so nothing is cut out:

  | Game | all glass shapes | name-only, alpha test | of those, at least 95 % solid |
  |---|---|---|---|
  | FNV | 559 | 80 | **53** |
  | FO3 | 411 | 94 | **68** |

  Examples: `offrmwall01.dds` (office window-wall kit, 25 shapes in FO3), `facrmwall01.dds` (facility kit, 18), `nvsaloon_ceiling.dds` on `NVGSRmWallGlass:3`, `vcontrolpanelsr02.dds` and `vpipecapr01.dds` on `VRmOverseerOfficeNoWindowR01`, `streetlight01.dds` on the Jarndyce Way sign (kept = 0.993).
- **Impact**: In `triangle.frag`, `isGlass` replaces albedo with a mip-4 sample, and with RT glass rays enabled the thick-glass branch writes mostly the refracted ray with alpha 1.0 for a non-blended draw (tint weight at most 0.25, Fresnel about 0.04 head-on). A solid wall or ceiling therefore draws as see-through. The alpha-test bit also escalates these meshes from Architecture to Clutter, so they take the object-refraction path rather than the window-portal one. `static_meshes.rs` also forces them single-sided.
- **Trigger Conditions**: Any FO3 / FNV cell that places one of these kit pieces.
- **Related**: #4391, #3359; NIFAL-2026-12-07-02 (these shapes also receive the mask maps).
- **Suggested Fix**: Stop letting the mesh name alone combine with alpha-test coverage: require blended coverage for the name-only arm (as #4391 did for the flag arm), and match the name words on boundaries. Alpha-tested broken panes whose **texture** names glass or window keep working. First check the 27 FNV / 26 FO3 name-only alpha-test shapes that do cut out more than 5 %, which the stricter rule would also drop.

### NIFAL-2026-12-07-02: The legacy specular-mask pass overwrites canonical glass (and would overwrite a forced mirror) with roughness 0.45 to 0.85
- **Severity**: MEDIUM
- **Dimension**: Material
- **Tier Violated**: single-boundary
- **Game Affected**: FO3, FNV
- **Location**: `byroredux/src/legacy_mask.rs:240-258` (`bind_legacy_mask_maps` gate); `byroredux/src/material_dump.rs:33-52` (`material_route`); `byroredux/src/scene/mesh_entity.rs:204` (call site, `mirror_pane_forced` not passed); `crates/renderer/shaders/include/material_pbr.glsl`
- **Status**: NEW
- **Description**: The gate asks `material_route`, which re-runs the keyword classifier over the finished `Material` and never looks at `material_kind` or the mirror provenance. The classifier's words are glass, crystal, ice and gem; the glass classifier also accepts window, bottle, jar, vial, the mesh name and the window environment-mapping bit. A material promoted to glass by any of the latter is still reported `legacy_no_signal`, so the pass binds the derived maps. A bound map replaces the scalar in both the visible shader and traced hits. The sibling pass excludes these on purpose (`normal_alpha_spec_applies` requires `material_kind < 100`), and the #3905 pass is handed `mirror_pane_forced`; this one has neither guard.
- **Evidence**: Probe: **68** FNV and **111** FO3 shapes that translate to glass also pass the mask gate. 14 and 35 of them name glass in the texture path (whiskey bottles, `windowbank04broken`). The derivation's range is 0.45 to 0.85 for every texel, so none keeps glass roughness 0.10. In `triangle.frag`, `glassOpticalRoughness = clamp(roughness * blurFactor, 0.02, 0.95)` reads the mapped value. Mirror panes: the three per game that the probe found are all outside the route, so that half is latent.
- **Impact**: Clear bottles and panes refract as frosted glass and gain up to 0.30 metalness. The PRD's rule that only a material with no signal of its own changes (RLT-IBL-012 / 014) is not met for these, and `--material-dump` reports them as `legacy_mask_map`.
- **Related**: NIFAL-2026-12-07-01 (about half of the counted shapes are that finding's misclassified walls). PERF-2026-12-07-D7-01 covers the same function's main-thread read and is a separate matter.
- **Suggested Fix**: Return early for `material.material_kind >= 100` and for a forced mirror pane, ideally through one shared "post-texture passes may touch this material" predicate, with a test that drives a glass material with a masked normal map.

### NIFAL-2026-12-07-03: The mask-map design text describes a gap that is fixed, and `nifal.md` does not record the pass at all
- **Severity**: LOW
- **Dimension**: Completeness
- **Tier Violated**: harness-gap (documentation)
- **Game Affected**: FO3, FNV
- **Location**: `docs/engine/material-abstraction.md:262-267`; `docs/prd/reference-lighting.md` (RLT-IBL-015, RLT-IBL-018); `docs/engine/nifal.md`
- **Status**: NEW
- **Description**: The design's "Known gap" says `poll_legacy_mask` queues the pair for the first waiting clamp mode only; 0b62670ea fixed that (`bind_waiting` now acquires or uploads per waiting entity). "Its bytes enter the streaming budget only once it is resident" predates 0d1f7f80c (`expect_whole_bytes`). `nifal.md` records the synthetic-height pass as a role written after the boundary but has no entry for the mask pass, which is on by default.
- **Evidence**: `grep -n 'legacy.mask\|DerivedSpecularMask' docs/engine/nifal.md` returns nothing. The PRD revision (7848a8411) is older than both fixes.
- **Impact**: A reader would treat a fixed defect as open, and would not find the second post-boundary writer in the layer's spec.
- **Suggested Fix**: Update the two design paragraphs, add a short "written after the boundary" entry to `nifal.md` beside synthetic height, and raise the PRD status lines at its next revision (owner's document).

## Checked and not reported

- Hair class: set in one place (`translate_material` via `ImportedMaterial::hair_class`); no second setter outside the console command.
- Starfield roughness / metalness merge (`apply_cdb_pbr`): authored database values survive the glass classifier and later passes.
- Cell-skinned placements: weights upload and `SkinnedMesh` are gated by the same `binds()`; node trees are built after the placement-root rule.
- Mask-pass height exclusion: already recorded as not met in the PRD. One addition for whoever closes it: the synthetic-height prototype runs first, so turning `render.static_parallax_depth_m` on also switches the mask maps off on the walls it takes.
- Animation clips built outside `convert_nif_clip` / `convert_hkx_clip` are all test fixtures.
- Skill drift for `/audit-sync`: the Dimension 8 role checklist in the NIFAL skill still lists 25 roles and 29 `values()` entries; `occlusion` makes it 26 and 30.

## Documented-limitation ledger (parked, not leaks)

Node passthroughs (`bs_value_node`, `bs_ordered_node`, `tree_bones`, `range_kind`, `lod_group`, `bs_lod_cutoffs`); FO4+ NP collision blob; phantom volumes; unimported constraint kinds; particle size-over-life curve; ambient and morph animation channels; affected-node light scoping including `NiAmbientLight`; parked Starfield CDB slots, emissive settings and blend modes (#5509 open); MultiLayerParallax inner thickness; hair shaded with the surface lobe (#7773).

Publish with `/audit-publish docs/audits/AUDIT_NIFAL_2026-12-07.md`.
