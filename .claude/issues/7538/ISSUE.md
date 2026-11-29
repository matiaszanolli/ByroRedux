# #7538: FO4-2026-11-29-D1-01: The fog-token converter matches the `SteamT` interior kit, so thousands of alpha-blended wall and dirt overlays in baked precombines become FogVolume boxes or disappear

Labels: medium,renderer,import-pipeline,legacy-compat,game:fo4,bug

From the Fallout 4 audit of 2026-11-29 (`docs/audits/AUDIT_FO4_2026-11-29.md`, not committed yet). Audited at 042bdf374.

- **Severity**: MEDIUM. This is a visual defect. The "silently removes visible game content" escalation to HIGH is arguable; no capture was taken.
- **Dimension**: M49 Precombined Geometry (spawn). The classifier is shared (`fog.rs`, exterior/renderer owner); the measured reach here is FO4 data.
- **Location**: `byroredux/src/fog.rs:937-955` (`fog_volume_from_mesh`) and `has_fog_token` in the same file; called from `byroredux/src/cell_loader/spawn/mesh_instance.rs:789` (`prepare_fog_mesh_instance`).
- **Status**: NEW. #5102 (closed) recorded the converter as a declared "fog/smoke quads" boundary, not this over-match. No issue matches `has_fog_token`.
- **Description**: The gate is `has_alpha && dst_blend_mode == 7`, plus a fog token found as a **raw substring** (`fog|smoke|mist|steam|vapor|cloud`) in the model path, base-colour path or node name. It does not check `is_decal`, material kind, or shape. `interiors/steamt/bricksteamt02_d.dds` contains `steam`, and so does every texture under `interiors/steamt/`.

  On the precombine path the blend restore keeps the NIF shape's `has_alpha`, and these shapes author blend (6, 7). Every matching object therefore skips upload and spawns a homogeneous `FogVolume` box instead of its geometry.
- **Evidence**: Corpus probe results:
  - 2,179 placed objects (4,415 instances) pass all three material and token gates.
  - 2,178 of them (4,414 instances) are `interiors/steamt/*` textures: `bricksteamt02_d` 2,086 objects / 4,236 instances, `mudground02_d` 62 / 137, `mudground03flatalpha_d` 22 / 27, `rockwallroughcut01_d` 8 / 14.
  - The remaining one is `textures\effects\misttilelight_d.dds`.

  The dominant material, `bricksteamt02calcify01alpha.bgsm`, is an authored **decal**: `decal=true` on both the NIF and the BGSM, blend (6, 7), `mat_alpha` 1.5, per-object average vertex alpha 0.02-0.78, extents up to 512 units. It is not a fog card. `mudground03alphadirt.bgsm` is also `decal=true`.

  The matches span 68 distinct bake cell ids in the base-game `bricksteamt` / `steam*` material set. The largest are InstituteTunnel01 (536 instances), LongneckLukowskis01 (495), PickmanGallery01 (360), FensStreetSewer01 (329), CovenantHQ01 (320), FederalRationStockpile01 (258), ConcordCivicAccess01 (245) and TheBigDig01 (227). All eight are interiors (EDIDs read from `Fallout4.esm`).
- **Impact**: In those cells the authored calcification and dirt overlays are never drawn. Large `extinction_per_meter` boxes, computed from the decal's vertex alpha and an extruded thickness, are placed against walls and floors, up to hundreds per cell.

  Since #6116 only each object's representative becomes a box; its aliases are neither drawn nor converted (D1-02), so 813 multi-instance objects lose 2,236 further instances.

  Not measured: the on-screen look (engine not launched), and the same over-match on the per-REFR and loose-mesh population under other paths containing these substrings.
- **Related**: #5102, D1-02.
- **Suggested Fix**: Refuse decal materials (`is_decal`), and match tokens on path components or words, not raw substrings, reusing the component rule `dust` already has but over the file stem so real `...smoke01` cards still match. Pin `interiors/steamt/bricksteamt02_d.dds` as a negative and run a census of every converter hit before and after.

**Checked before filing (042bdf374):** Code premise confirmed: `has_fog_token` is a raw substring match and `fog_volume_from_mesh` has no decal check. The object counts were not re-measured.

## Completeness Checks
- [ ] **SIBLING**: Same pattern checked in related files
- [ ] **TESTS**: A regression test pins this specific fix
