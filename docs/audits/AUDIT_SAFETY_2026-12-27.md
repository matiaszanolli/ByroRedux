# Safety Audit — 2026-12-27

**HEAD**: 37779e405 · **Baseline**: AUDIT_SAFETY_2026-12-07.md (325a9f05f) · **Audited**: Dimensions 1-8 (delta, 588 commits; depth varies, see Not covered) · **Unchanged since baseline (skimmed)**: `crates/fsr3-sys`, `crates/xwma`, `crates/bink2`, `crates/nif` POD reads, `crates/core` query, `crates/mod-runtime`, launcher preflight, cxx bridge

## Summary

| Severity | Count (NEW) |
|----------|-------------|
| CRITICAL | 0 |
| HIGH | 1 |
| MEDIUM | 0 |
| LOW | 0 |

One already-open issue (#8097) was re-confirmed and is not counted.

## `unsafe` census

`crates/renderer/src`: 1100 word tokens, 755 `unsafe {` grep hits, 139 `unsafe fn`, 51 `unsafe impl`. This matches the figures in the audit skill (taken 2026-12-26). The new blocks since the baseline are mostly in the `#[cfg(test)]` harness `vulkan/cloud_noise/metrics.rs`, plus a move into `texture_registry/descriptors.rs`, `extend_from_bytes` in `vulkan/buffer.rs`, and the two mmap blocks in `plugin_file.rs`. The renderer still carries `deny(clippy::undocumented_unsafe_blocks)` and CI still has its dedicated step. Clippy itself was not run here.

## Findings

### SAFE-2026-12-27-01: A failed SSAO AO-image init leaves the pass active on images still in UNDEFINED
- **Severity**: HIGH (the `_audit-severity.md` floor for a Vulkan spec violation; reachable only after a failed one-time submit, so practical likelihood is very low)
- **Dimension**: 5 (Vulkan spec compliance)
- **Location**: `crates/renderer/src/vulkan/context/init_stages.rs:559-566`; `crates/renderer/src/vulkan/context/resize.rs:511-525`; `crates/renderer/src/vulkan/ssao.rs:440-460`
- **Status**: NEW (mentioned as a related note under SAFE-2026-12-07-01; no issue was filed for it, and #7905 did not cover it)
- **Description**: When `initialize_ao_images` returns `Err`, both call sites only log a warning. The pipeline stays `Some`, and its AO views are still written into the scene descriptor sets. `dispatch` then declares `old_layout = SHADER_READ_ONLY_OPTIMAL` for the AO image, on the stated assumption that the init left it there. The main pass also samples the image as shader-read-only.
- **Evidence**: `if let Err(e) = ... { log::warn!("SSAO AO image init failed: {e}"); }` followed by `scene_buffers.write_ao_texture(...)` and `Some(s)`. The `dispatch` comment says "The actual layout coming in is always SHADER_READ_ONLY_OPTIMAL". Read only; not reproduced (there is no fault-injection hook).
- **Impact**: Image layout mismatch (undefined behaviour under the spec) for the sampled binding and the pre-dispatch barrier, after a submit or fence-wait failure at startup or resize. Other passes fail closed here since #6343.
- **Related**: #6343, #7905, #673, #2141 (the creation-failure arm already points binding 7 at the white placeholder).
- **Suggested Fix**: Treat an init failure like a creation failure: retire the SSAO pipeline (leaking if the submit may be in flight, per #4891) and bind the white AO placeholder.

## Re-confirmed existing issue

- **#8097** (REN-2026-12-24-D5-01): `read_runs_back` (`crates/renderer/src/mesh/geometry_ssbo.rs`) calls `readback.destroy` after any error from `read_range_to_host`, including a failed fence wait. This breaks the #4891 rule. Read, still present at HEAD.

## Baseline finding

SAFE-2026-12-07-01 (#7905, closed) is fixed: `radiance_cache.rs` uses `try_or_cleanup_submit!`, and `restir.rs` and `placeholder.rs` call `release_after_failed_submit`. The guard test `no_one_time_submit_init_destroys_without_the_in_flight_check` ran green under the test filter below.

## Dimension results

1. **FFI lifetimes — PASS.** fsr3-sys, xwma, FFmpeg, the launcher preflight and the cxx bridge have no changes. The new Ruffle patch (`register_global_font_classes`) and `crates/ui` font changes are safe Rust.
2. **Memory corruption / UB — PASS.** `extend_from_bytes` reserves before the copy and asserts a whole number of elements; its two `AnyBitPattern` impls (`u32`, `Vertex`) hold. `PluginFile`'s mmap and `MADV_DONTNEED` release stay in bounds and page-aligned; its soundness rests on the stated assumption that no other process rewrites a loaded plugin in place. JContainers `deep_copy` / `to_json` and the JsonUtil padding bounds (#7821, #7822, #8054) are in place. `VirtualLegacyIndex` reverse tables are bounded and bounds-checked.
3. **Leaks / drop order — PASS apart from #8097.** The geometry rebuild (device copy, read-back fallback, pair creation, shutdown of an in-flight job) frees or defers every buffer on the paths read. `ShapeCache` holds weak references and sweeps them. Radiance-cache teardown covers both pass-object sets.
4. **Unsafe invariants — PASS on the blocks read** (`buffer.rs` copies and `extend_from_bytes`, `radiance_cache.rs` record / destroy, `try_or_cleanup_submit!`, the mmap blocks). A crude sweep outside the renderer flagged only blocks that do carry a comment nearby (inside the block, or on the enclosing `unsafe impl`).
5. **Vulkan spec — one finding (SAFE-2026-12-27-01).** The radiance cache records only under `--rt-test-lod-telemetry` with this frame's TLAS written, and the resolve shader guards its slot index.
6. **GPU struct layouts — PASS** (tests run).
7. **GPU-fed data — PASS.** The path walk is bounded by `MAX_PATH_SEGMENTS`, the glass loop by `MAX_REFRACT_PASSTHRUS`, and the bind-inverse rollback check is unchanged.
8. **Mod runtime — PASS (unchanged).** `cargo tree -p byroredux-mod-runtime` shows no WASI.

## Verification run

- `cargo test -p byroredux-renderer --lib` with filters for GPU struct sizes, shader constants and contracts, one-time-submit guards, bindless table, radiance cache and pair creation: 317 passed, 0 failed, 1 ignored.
- `cargo test -p byroredux --bin byroredux -- rapier_release bone_palette_overflow greyscale_lut` (toolchain 1.100.0): 25 passed, 0 failed.

## Not covered

- No engine launch, validation-layer run or RenderDoc capture.
- `cargo clippy` renderer gate not run.
- Not read line by line: the texture streaming and bindless split (spot-checked as a move), `vulkan/cloud_noise*` and `volumetrics/noise.rs` changes, `sky_cube` / `sky_apertures`, `mesh.rs` residency and sharing changes, physics `recovery.rs`, the `app_frame` split, `memory_report/`, `byroredux/src/extensions/` beyond the diff lines, and the font-loading code in `crates/ui` (parser side belongs to `/audit-ui` / `/audit-parsers`).
- Needs runtime validation: the chunked geometry rebuild copies from the global vertex buffer while earlier frames' terrain-patch compute may still write it, with no barrier read in that path. The patch data is rewritten each frame, so no visible effect is expected; synchronization validation would settle it (belongs to `/audit-concurrency`).
- The coverage gap noted on 2026-12-07 (10-31 to 11-09, non-volumetric Dimensions 3-7) is still not revisited.
