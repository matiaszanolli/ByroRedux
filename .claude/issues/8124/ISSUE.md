# #8124 — SAFE-2026-12-27-01: A failed SSAO AO-image init leaves the pass active on images still in UNDEFINED

https://github.com/matiaszanolli/ByroRedux/issues/8124
Labels: high,safety,renderer,vulkan,bug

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
- [x] **UNSAFE**: No new unsafe blocks added
- [x] **SIBLING**: Same pattern checked in related sites — `SsaoPipeline::new` failure arm already handles this correctly; the bug was only in the `initialize_ao_images` failure arm within the `Ok(s)` branch, now fixed consistently in both `init_stages.rs` and `resize.rs`
- [x] **DROP**: No Vulkan object lifecycle changes — `destroy` properly cleans up, `release_after_failed_submit` ensures correct teardown ordering
- [x] **TESTS**: Added regression test `ssao_init_failure_retires_pipeline_and_binds_placeholder` in `crates/renderer/src/vulkan/context/resize.rs` that source-scans both `init_stages.rs` and `resize.rs`

## Fix (commit)
**Files changed (2):**
1. `crates/renderer/src/vulkan/context/init_stages.rs` — In `create_ssao`, when `initialize_ao_images` fails: route through `release_after_failed_submit` (leak if in-flight, destroy otherwise), bind white AO placeholder, return `None`.
2. `crates/renderer/src/vulkan/context/resize.rs` — In `recreate_texture_ssao_bindings`, same fix for the resize path. Old pipeline already destroyed above; on new `initialize_ao_images` failure: retire new pipeline, bind placeholder, return `Ok(())` (ssao stays `None`).

**Tests:** Added `ssao_init_failure_retires_pipeline_and_binds_placeholder` source-scan test verifying both call sites route failures through `release_after_failed_submit`, destroy the pipeline, bind the placeholder, and return the correct `None`/`Ok(())`.

byroredux bin: 4891 passed, 0 failed.
byroredux-renderer: 1843 passed, 0 failed, 0 warnings.
