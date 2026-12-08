# Safety Audit — 2026-12-07

**HEAD**: 325a9f05f · **Baseline**: AUDIT_SAFETY_2026-11-09.md (dbc815c26) · **Audited**: Dimensions 1-8 · **Unchanged since baseline (skimmed)**: none

## Summary

| Severity | Count |
|----------|-------|
| CRITICAL | 0 |
| HIGH | 0 |
| MEDIUM | 0 |
| LOW | 1 |

1830 commits separate the baseline from HEAD, and every dimension has commits in its paths
(Dim 1: 37, Dim 2: 22, Dim 3: 83, Dim 4-5: 146, Dim 6: 66, Dim 7: 115, Dim 8: 42).

**Coverage gap to carry forward**: the 11-09 baseline covered volumetrics only. Non-volumetric
changes in Dimensions 3-7 from 670f81917..dbc815c26 (10-31 to 11-09) never had a safety pass,
and a delta from dbc815c26 does not revisit them.

## `unsafe` census

| Location | Count at HEAD |
|----------|---------------|
| `crates/renderer` | 742 blocks, 128 `unsafe fn`, 49 `unsafe impl` (1062 tokens) |
| `crates/core` | 6 blocks |
| `crates/bink2` | 15 |
| `crates/xwma/src` | 15 blocks, 1 impl |
| `crates/fsr3-sys` | 10 blocks, 2 fns |
| `crates/nif` | 1 block, 4 impls |
| `tools/byro-launcher` | 2 blocks, 1 fn |
| `byroredux` | 6 |
| `crates/plugin` | 6 (test environment) |

Hits in other crates are prose. The renderer's `unsafe impl` count is one above the skill text's
48: the addition is `BladeFragPush` (0800e7534), which is sound (4 bytes at offset 64; the range
ends at 68, within 128).

## Findings

### SAFE-2026-12-07-01: One-time-submit init walks outside `initialize_layouts` destroy on any failure, ignoring the in-flight class
- **Severity**: LOW
- **Dimension**: 3 (resource lifetime)
- **Location**: `crates/renderer/src/vulkan/radiance_cache.rs:140`; `crates/renderer/src/vulkan/restir.rs:108`; `crates/renderer/src/vulkan/exposure.rs:163-164`; `crates/renderer/src/vulkan/placeholder.rs:102` and `:154`
- **Status**: NEW
- **Description**: The #4891 rule is that after a failed one-time submit, resources are destroyed only on `OneTimeCommandError::NotSubmitted`; if the commands may be in flight they are forgotten (`texture::release_after_failed_submit`). These init walks submit through `with_one_time_commands` and then destroy on every error.
- **Evidence**:
  - `radiance_cache.rs`: `initialize_buffer` (a one-time submit) is wrapped in `try_or_cleanup!`, which calls `$partial.destroy` unconditionally. The macro's SAFETY comment (`vulkan/mod.rs:10`) says nothing has been bound to an in-flight command buffer, which does not hold for a failed fence wait.
  - `restir.rs` `new()`: `Self::zero_fill(...)?` drops the local `buffers`. They go through `GpuBuffer::Drop`, which destroys them and also hits `debug_assert!(false, "GpuBuffer leaked into Drop...")`. (`recreate_on_resize` at line 291 keeps its buffers in `self` and is not affected.)
  - `exposure.rs`: `if let Err(error) = resource.initialize(..) { resource.destroy(); ... }`.
  - `placeholder.rs`: `p.destroy` after `clear_and_transition` fails. The SAFETY comments state that the submit "either failed to record or waited on its own fence" and "never reached the GPU". A `maybe_in_flight` return satisfies neither.
  - The guard `no_initialize_layouts_caller_destroys_without_the_in_flight_check` (`vulkan/texture.rs:2139`) scans only `.initialize_layouts(` call sites, so it cannot see any of these.
- **Impact**: Very small in practice. The path needs `queue_submit` or the init fence wait to fail (device loss or OOM). Destroying after device loss is legal, and a submit that failed with OOM does not execute; the remaining case is an OOM from `vkWaitForFences` with the work still pending. This is hardening, plus SAFETY comments that claim more than the code guarantees. The ReSTIR path can also turn the original error into a debug-build panic.
- **Related**: #4891, #5270, #6063, #5947, #5201, #6146, #6348 (same class, all closed; none covers these sites). A neighbouring, different weakness: SSAO `initialize_ao_images` failure only warns and continues (`context/init_stages.rs:556`, `context/resize.rs:514`), leaving AO images bound while still `UNDEFINED`.
- **Suggested Fix**: Route these sites through `release_after_failed_submit`, or add a `try_or_cleanup!` variant that checks `OneTimeCommandError::may_be_in_flight`. Extend the guard to every `with_one_time_commands` caller that destroys on error. `restir.rs:388` has a text-scan test on the `zero_fill(...)?;` line that must change in the same commit.

## Dimension results

1. **FFI boundaries — PASS.** `crates/xwma` (new FFmpeg wmav2 shim): the local stream-frames patch is memory-safe, the source tarball SHA-256 is checked, the build uses `--disable-asm`, and static decode in `crates/audio` is capped by `MAX_PCM_BYTES`. The upstream `last_superframe_len += bits` quirk is bounds-checked and not introduced here. `Mallinfo2` field order matches and the code is cfg-gated. `fsr3-sys`, the launcher preflight and the cxx bridge showed no new problem.
2. **Unsafe invariants — PASS.** `bink2/src/simd.rs` loads and stores go through bounds-checked slices or fixed arrays; the `read_unaligned` sites in `scene_buffer/descriptors.rs` are bounded; `lz4_flex` keeps its safe-decode pin. Every unsafe block outside the renderer lint was swept by hand and is documented.
3. **Memory leaks and lifetime — PASS apart from SAFE-2026-12-07-01.** `AllocatorResource` is removed before the renderer on both shutdown paths; deferred-destroy ticks run after the fence wait; terrain-height and legacy-mask texture references are released; texture slot reuse preserves `pending_destroy`.
4. **Vulkan spec — PASS (static only).** `spirv-val --target-env vulkan1.3` passes on every `.spv`; each declared SPIR-V capability is covered by an enabled feature; vertex-shader storage buffers are all `readonly`. The radiance cache set 2 is bound once, and the pipelines with other layouts draw only after all triangle draws.
5. **RT correctness — PASS.** SAFE-2026-11-09-01 (irradiance width limit) is fixed by #6827. The new terrain patch BLAS path is sound. Geometry SSBO compaction publishes new offsets at swap-in.
6. **Thread/lifecycle safety — PASS** on the targeted guards. Lock ordering is left to the ECS and concurrency audits of this run (ECS-D1-01, ECS-D1-02).
7. **Bounds and state — PASS.** Submit-time requeue is intact (`app_frame.rs:932`), the refraction pass-through loop is bounded by `MAX_REFRACT_PASSTHRUS`, and materials are clamped to `MAX_MATERIALS`.
8. **Mod sandbox — PASS.** Every host function checks grants (or is introspection or a result setter), there are no statics, fuel, hostcall fuel and the resource limiter are in place, wide-arithmetic and relaxed SIMD are off, and the dependency tree has no WASI.

## Candidates checked and rejected

- `legacy_mask` `footprint` u64 multiply: dimensions are capped at 8192 by the registry parse.
- Legacy-mask reference leak on a half-completed upload: needs bindless slot exhaustion.
- Radiance cache not destroyed when `create_triangle_pipeline` fails: init failure is fatal and this matches the rest of init.

## Verification run

- Renderer guard tests (targeted filters): 215 passed, 0 failed, 1 ignored.
- `byroredux` bin tests (`rapier_release`, `bone_palette_overflow`, `unload_`, `legacy_mask`, `allocator_resource`): 51 passed, 0 failed, 2 ignored.
- `byroredux-mod-runtime --lib`: 82 passed.
- `cargo clippy -p byroredux-renderer --no-deps -- -D clippy::undocumented_unsafe_blocks`: clean. The crate-level deny has no `allow` escapes and CI keeps both steps.
- `spirv-val` over every `.spv`: pass.

## Not verified

- No GPU or validation-layer run, so Dimensions 4 and 5 are static results.
- Not every changed renderer unsafe block since the baseline was re-read (for example shadow filter, cloud shadow, linear capture, egui, sky cube). Coverage was new unsafe surfaces plus the guard tests and the lint.
- The shader artifact freshness script was not run.

Next step: `/audit-publish docs/audits/AUDIT_SAFETY_2026-12-07.md`
