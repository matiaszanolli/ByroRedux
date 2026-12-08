# #7810 — NIFAL-2026-12-07-01: A mesh name containing "window", "jar" or "glass" turns solid alpha-tested walls, ceilings and signs into refractive glass

Labels: high, nifal, renderer, game:fo3, game:fnv, bug

**Source**: `docs/audits/AUDIT_NIFAL_2026-12-07.md` · audited at `325a9f05f` · filed against `656a3d804`
**Check at filing**: Cited code spot-checked at filing; the reported condition is still present.

- **Severity**: HIGH
- **Dimension**: Material
- **Tier Violated**: no-fabrication
- **Game Affected**: FO3, FNV (0 cases on Skyrim SE and Oblivion in the same probe; FO4, FO76 and Starfield not probed)
- **Location**: `byroredux/src/helpers.rs:129-130` (`keyword_match`), `:220-244` (the gates after it); `byroredux/src/material_translate.rs` (`translate_material_with_provenance`, passes `source.has_alpha || source.alpha_test` as coverage); `crates/core/src/ecs/components/material.rs:1176-1181` (`is_glass_keyword_path`)
- **History**: NEW (sibling of the closed #4391, which fixed the same population only for the `window_env_mapping` arm)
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

## Completeness Checks
- [ ] **SIBLING**: Same pattern checked in related files
- [ ] **UNSAFE**: If the fix adds `unsafe`, a safety comment states the upheld invariant
- [ ] **DROP**: If Vulkan objects change, the Drop impl is still reverse-order correct
- [ ] **CANONICAL-BOUNDARY**: Per-game logic stays at the NIFAL parser to `Material` boundary, never in shaders or re-derived at render time (see `/audit-nifal`)
- [ ] **TESTS**: A regression test (or the repaired gate) pins this specific fix
