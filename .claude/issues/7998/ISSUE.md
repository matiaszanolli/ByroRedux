# #7998: TD7-2026-12-09-03: The radiance-cache update and resolve passes hard-code their workgroup sizes, slice stride and host dispatch counts

Labels: low, shaders, renderer, tech-debt, bug

From `docs/audits/AUDIT_TECH_DEBT_2026-12-09.md` (audit HEAD b83efe25f; checked again at origin/main bb9a258f6 before filing: unchanged files carry over, changed files were re-read).

- **Severity**: LOW
- **Dimension**: 7 Magic numbers
- **Location**: `crates/renderer/shaders/radiance_cache_update.comp:34`, `crates/renderer/shaders/radiance_cache_resolve.comp:47,50,56,59`, `crates/renderer/src/vulkan/radiance_cache.rs:515-516,547`
- **Status**: NEW
- **Age**: 65abea8bd, 2026-12-07 (the 2026-12-07 report covered only the mirror's LOD constants)
- **Effort**: small
- **Description**: `radiance_cache_update.comp` declares `local_size_x = 16, local_size_y = 16`, and the host dispatches `div_ceil(16)` on both axes. `radiance_cache_resolve.comp` declares `local_size_x = 256`, so the host's `CACHE_ENTRY_COUNT.div_ceil(256)` matches. The same shader also uses `256u` twice for something different: each thread walks a 256-entry slice (`base = gid * 256u`, `i < 256u`). The host's `256` therefore conflates the workgroup size with the slice length. The dispatch launches 2^20 threads, of which only the first 4096 do any work. #5620 (closed) moved every other compute shader onto generated `*_WORKGROUP` / `WORKGROUP_X/Y` constants. These two were added after it, and `grep local_size_x *= *[0-9]` in `shaders/` finds only them.
- **Evidence**: `uint base = gl_GlobalInvocationID.x * 256u;`, `for (uint i = 0u; i < 256u && base + i < entryCount; ++i)`, `let resolve_groups = CACHE_ENTRY_COUNT.div_ceil(256);`.
- **Impact**: Resizing the update workgroup in the shader alone leaves the host dispatching too few groups, so part of the screen never writes cache entries. Resolve is over-dispatched 256x today. It stays correct only by coincidence, because 256 workgroup threads and a 256-entry slice agree.
- **Related**: #5620 (closed), TD7-2026-10-11-09
- **Suggested Fix**: Add `RADIANCE_CACHE_UPDATE_WORKGROUP`, `RADIANCE_CACHE_RESOLVE_WORKGROUP` and `RADIANCE_CACHE_RESOLVE_SLICE` to `shader_constants_data.rs`. Use them in `local_size_*` and the loop, derive the host group counts from them, and size the resolve dispatch as `entries / slice / workgroup`.

## Completeness Checks
- [ ] **SIBLING**: Same pattern checked in related files
- [ ] **DROP**: If Vulkan objects change, the Drop impl is still reverse-order correct
- [ ] **TESTS**: A regression test pins this specific fix
