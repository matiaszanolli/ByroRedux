# #7524: TD7-2026-11-28-01: the `BSLightingShaderType` values the CPU pack and the shader ladder must agree on are bare literals, although named constants exist

https://github.com/matiaszanolli/ByroRedux/issues/7524
labels: low, renderer, shaders, tech-debt, bug

From the tech-debt audit of 2026-11-28 (`docs/audits/AUDIT_TECH_DEBT_2026-11-28.md`, not committed yet). Audited at a8ee65d44; checked again at b6449ff48 before filing.

- **Severity**: LOW
- **Dimension**: 7 (magic numbers; CPU/GPU lockstep)
- **Location**: `byroredux/src/render/static_meshes.rs:601` (`== 5`), `:620` (`== 6`), `:629` (`== 14`), `:645` (`== 11`); `crates/renderer/shaders/triangle.frag:1718` (`== 5u`), `:1725` (`6u`), `:1731` (`14u`), `:3203` (`1u`), `:5239` (`!= 6u`); `byroredux/src/scene/nif_loader.rs:41` (`const MATERIAL_KIND_FACE_TINT: u32 = 4`)
- **Age**: shader ladder `048cfaa44` / `7a7c14599` (2026-04/05); CPU gates `19e7115a4` (2026-04-25), moved by `b5726a18b` and `3e6f6b66a`. Not introduced in this window. The `!= 6u` blend exemption sits in a condition this window extended (SMM-OPA-003).
- **Effort**: small
- **Description**: `crates/nif/src/import/material/slot_role.rs:84-95` has `pub mod bs_lighting { FACE_TINT = 4, SKIN_TINT = 5, HAIR_TINT = 6, MULTI_LAYER_PARALLAX = 11, EYE_ENVMAP = 16 }`, the numbering `canonical_shader_type` normalizes every game to. The renderer exports only 11 and 16 (plus the engine kinds 100 and up) to GLSL. `nif_loader.rs` re-declares FaceTint. `static_meshes.rs` gates three payload packs on raw 5, 6 and 14, and still compares `material_kind == 11`, while `pack_eye_fields` in the same file (`:304`) uses `byroredux_renderer::MATERIAL_KIND_EYE_ENVMAP`. SparkleSnow (14) and Envmap (1) have no name anywhere. The #2770 guard, `material_kind_multi_layer_parallax_has_no_raw_literal_call_sites` (`shader_contract_tests.rs:3715`), scans `triangle.frag`, `predicates.rs` and `frame_params.rs` only, so the raw 11 in `static_meshes.rs` passes it.
- **Evidence**: `let hair_tint_rgb = if material_kind == 6 {` (CPU, zeroes the slot otherwise) against `} else if (mat.materialKind == 6u) { ... albedo *= hairTint;` (GPU).
- **Impact**: the CPU gate decides whether the tint or sparkle payload is packed; the GPU ladder decides whether it is read. If the two disagree for HairTint, the shader multiplies albedo by the zeroed slot and hair renders black, the failure #2602 fixed from the fallback side.
- **Suggested Fix**: add `MATERIAL_KIND_{ENVMAP,SKIN_TINT,HAIR_TINT,SPARKLE_SNOW}` to the `shader_constants_data.rs` table (equal to `bs_lighting` by a const assert or test), use them in `triangle.frag` and `static_meshes.rs`, point `nif_loader.rs` at `bs_lighting::FACE_TINT`, and add `static_meshes.rs` to the #2770 guard.

**Checked before filing:** The central claim was re-checked in the source at b6449ff48.

## Completeness Checks
- [ ] **SIBLING**: Same pattern checked in related files
- [ ] **TESTS**: A regression test pins this specific fix
