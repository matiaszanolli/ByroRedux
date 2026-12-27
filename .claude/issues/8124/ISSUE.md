# #8124 — SAFE-2026-12-27-01: A failed SSAO AO-image init leaves the pass active on images still in UNDEFINED

https://github.com/matiaszanolli/ByroRedux/issues/8124
Labels: high,safety,renderer,vulkan,bug

Found by the safety audit of 2026-12-27 at 37779e405. Confirmed by reading both call sites and `SsaoPipeline::dispatch`; not reproduced.

- **Severity**: HIGH (the `_audit-severity.md` floor for a Vulkan spec violation; reachable only after a failed one-time submit, so practical likelihood is very low)
- **Dimension**: 5 (Vulkan spec compliance)
- **Location**: `crates/renderer/src/vulkan/context/init_stages.rs:559-566`; `crates/renderer/src/vulkan/context/resize.rs:511-525`; `crates/renderer/src/vulkan/ssao.rs:440-460`
- **Status**: NEW (mentioned as a related note under SAFE-2026-12-07-01; no issue was filed for it, and #7905 did not cover it)
- **Description**: When `initialize_ao_images` returns `Err`, both call sites only log a warning. The pipeline stays `Some`, and its AO views are still written into the scene descriptor sets. `dispatch` then declares `old_layout = SHADER_READ_ONLY_OPTIMAL` for the AO image, on the stated assumption that the init left it there. The main pass also samples the image as shader-read-only.
- **Evidence**: `if let Err(e) = ... { log::warn!("SSAO AO image init failed: {e}"); }` followed by `scene_buffers.write_ao_texture(...)` and `Some(s)`. The `dispatch` comment says "The actual layout coming in is always SHADER_READ_ONLY_OPTIMAL". Read only; not reproduced (there is no fault-injection hook).
- **Impact**: Image layout mismatch (undefined behaviour under the spec) for the sampled binding and the pre-dispatch barrier, after a submit or fence-wait failure at startup or resize. Other passes fail closed here since #6343.
- **Related**: #6343, #7905, #673, #2141 (the creation-failure arm already points binding 7 at the white placeholder).
- **Suggested Fix**: Treat an init failure like a creation failure: retire the SSAO pipeline (leaking if the submit may be in flight, per #4891) and bind the white AO placeholder.

## Completeness Checks
- [ ] **UNSAFE**: If the fix adds `unsafe`, a safety comment states the upheld invariant
- [ ] **SIBLING**: Same pattern checked in related sites
- [ ] **DROP**: If Vulkan objects change, the Drop impl is still reverse-order correct
- [ ] **TESTS**: A regression test pins this specific fix
