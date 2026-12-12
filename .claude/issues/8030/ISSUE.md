# #8030: INC-03: anisotropic filtering is off for all material textures (regression of #136)

Labels: high, renderer, bug

From the incremental audit of `b83efe25f..c17604a3e` (2026-12-12), finding INC-03.

- **Severity**: HIGH
- **Dimension**: renderer
- **Location**: `byroredux/src/cli_args.rs:320`, `crates/renderer/src/vulkan/context/init.rs:386`, `crates/renderer/src/texture_registry/mod.rs:596`
- **Status**: NEW
- **Changed in**: d5e77e983
- **Description**: the texture registry used to receive the device maximum (capped at 16). It now receives `renderer_config.anisotropic_level`, hardcoded to 1.0, and the sampler enables anisotropy only above 1.0.
- **Evidence**: nothing reads `render.anisotropic_level`. `render.shader_cache`, `BYROREDUX_SHADER_CACHE` and `shader_cache_enabled` have no consumer, and no shader cache exists.
- **Impact**: every game's ground and walls blur at grazing angles; two settings in the UI do nothing. Wiring the setting through as written would also skip the device's feature and limit.
- **Suggested Fix**: default to the device maximum, clamp the setting against `device_caps`, and remove the shader-cache setting until a cache exists.

## Notes
- Regression of #136 (no anisotropic filtering on the shared texture sampler).
- Precision on the second setting: `BYROREDUX_SHADER_CACHE` is read into a config field and into an uncalled function in `memory_report/allocator.rs`; nothing acts on either.

## Completeness Checks
- [ ] **SIBLING**: Same pattern checked in related files
- [ ] **DROP**: If Vulkan objects change, the Drop impl is still reverse-order correct
- [ ] **TESTS**: A regression test pins this specific fix
