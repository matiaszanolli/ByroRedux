# #7835 — FO4-2026-12-07-D5-01: Streamed cloud layers and water maps are never promoted, so FO4 draws them at their floor level

Labels: medium, renderer, terrain-exterior, water, legacy-compat, game:fo4, bug

**Source**: `docs/audits/AUDIT_FO4_2026-12-07.md` · audited at `325a9f05f` · filed against `656a3d804`
**Check at filing**: The files named under Location are unchanged since the audit; the finding was not re-derived at filing.

- **Severity**: MEDIUM
- **Dimension**: Archives / real data (BA2 DX10 streaming). The mechanism is the renderer's texture streamer; it is filed here because the reach is BA2 DX10 titles.
- **Location**: `byroredux/src/texture_streamer.rs:388-473` (`compute_wanted`); `crates/renderer/src/texture_registry/upload.rs:773-790` (`apply_wanted`); producers `byroredux/src/scene/world_setup.rs:199` (cloud layers) and `byroredux/src/cell_loader/water.rs:722-749` (`resolve_water_textures`)
- **History**: NEW. Default-on since 7e84795be (#6629, 2026-12-07); before that it needed the setting turned on.
- **Description**: With `render.texture_streaming` at its default `Auto`, a 2D texture read through `resolve_texture*` from a multi-chunk BA2 DX10 record uploads only its last chunk. The wanted-mip pass then raises textures that a `DrawCommand` or a terrain tile names. `apply_wanted` gives every other stream source `WantedCase::Neither` at `floor_first`.

  Two consumers sample bindless textures that no `DrawCommand` carries:
  - the sky's cloud layers (`cloud_texture_index`, `_1`..`_3`);
  - the water pipeline's normal and noise maps (`WaterMaterial.normal_map_index` / `noise_map_indices`, passed in `WaterDrawCommand`). The plane's own `DrawCommand` does not carry them: water entities have `NormalMapHandle` / `WaterNoiseMapHandles`, which nothing under `byroredux/src/render/` or the streamer reads.
- **Evidence**: Call path: `resolve_texture` / `resolve_linear_texture` → `streams_floors` → `extract_for_resolve(path, true)` → `extract_texture_floor_or_warn` (`extract_dx10_mips` on the last chunk). The mode is set before the first cell loads (`byroredux/src/app_events.rs:414`).

  Probe over the installed data (`Fallout4.esm` WTHR and WATR paths against the base `Textures*.ba2` DX10 layouts):

  | Set | Referenced | In DX10 records | Floored below full size |
  |---|---:|---:|---:|
  | Cloud textures | 18 | 17 | 15 |
  | Water maps | 3 | 3 | 3 |

  Examples: `sky\cloudslowerlight01_d.dds` 4096 → 512 px, `sky\cloudshorizon02_d.dds` 2048 → 256 px, `water\defaultwater.dds` 512 → 256 px.
- **Impact**: Blurred clouds and flattened water ripple detail on FO4 exteriors, for the whole session. A water map that some drawn mesh also uses would be raised by that mesh. Starfield also reads BA2 DX10 records and was not measured. The PRD's FO4 acceptance scene (`MedTekResearch01`) is an interior, so no gate looks at a sky. Workaround: set `render.texture_streaming` to `off`.
- **Related**: #6629. The pass also omits `DrawCommand::greyscale_lut_index`; that has no vanilla effect (0 of the 64 palette textures named by FO4 materials would be floored).
- **Suggested Fix**: Feed the sky's four cloud handles and each `WaterDrawCommand`'s map handles into `compute_wanted` at level 0, or resolve those two consumers without floors. Add a test that every handle outside `DrawCommand` that a pass samples is either wanted or loaded whole.

## Completeness Checks
- [ ] **SIBLING**: Same pattern checked in related files
- [ ] **UNSAFE**: If the fix adds `unsafe`, a safety comment states the upheld invariant
- [ ] **DROP**: If Vulkan objects change, the Drop impl is still reverse-order correct
- [ ] **TESTS**: A regression test (or the repaired gate) pins this specific fix
