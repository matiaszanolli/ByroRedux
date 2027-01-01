**HEAD**: 286d4574f · **Baseline**: [AUDIT_SAFETY_2026-12-27.md](AUDIT_SAFETY_2026-12-27.md) (`37779e405`) · **Audited**: 1–7 · **Unchanged since baseline (skimmed)**: 8

# Safety audit — 2026-12-30

**Two new findings** · 0 critical · 0 high · 1 medium · 1 low. The launcher misses a new Vulkan requirement. One geometry cleanup test accepts a premature destroy when the existing error handler is retained. The renderer report owns the higher-impact SSAO and ReSTIR findings and the two failing Clippy sites.

The revision range contains 86 commits. I compared each dimension’s date-filtered log with the exact range, including the mesh, app events and app frame subdirectories. The exact range included UI commit `efdaed51b`, which the date filter missed. I checked the suite’s 208 open issues, closed GitHub matches, earlier reports and the shared ID list. Evidence, including the queries and all eight dimension notes, is retained in `/tmp/audit/safety/`.

## New findings

### SAFE-2026-12-30-D5-01: The launcher accepts adapters missing the renderer’s new pixel interlock requirement

- **Severity**: MEDIUM
- **Dimension**: 5, Vulkan device selection and launcher preflight
- **Location**: `crates/renderer/src/vulkan/device.rs:239–243,518–529,602–610,652–684`, `tools/byro-launcher/src/preflight.rs:60–69,113–134,206,242–256`, `tools/byro-launcher/src/app.rs:226–239,260–265`
- **Status**: NEW
- **Description**: Since `e8b5212f8`, the renderer requires both `VK_EXT_fragment_shader_interlock` and [`fragmentShaderPixelInterlock`](https://docs.vulkan.org/refpages/latest/refpages/source/VkPhysicalDeviceFragmentShaderInterlockFeaturesEXT.html). The launcher checks neither. The renderer silently skips an adapter missing the extension and omits it from the final list of requirements.
- **Evidence**: Consider a hardware adapter with Vulkan 1.3, ray query and acceleration structure support, otherwise suitable except for pixel interlock. The launcher’s `describe` records only those two extensions. Its `verdict` returns `Ok(())`, `probe` ranks it as usable and the library shows no blocker. The renderer returns `Ok(None)` for an absent extension or a false feature bit. Both committed triangle variants declare `FragmentShaderPixelInterlockEXT` and `PixelInterlockOrderedEXT`.
- **Impact**: On a single such adapter, the launcher offers a preset before the engine rejects the device. With multiple adapters, it can recommend a preset for a device the engine skips. The renderer’s own check prevents unsupported pipeline creation.
- **Confidence**: High for the decision mismatch by inspection. No incompatible physical adapter was tested.
- **Related**: #7958 introduced the requirement. The shader claim initialization in REN-2026-12-30-D2-01 is separate.
- **Suggested Fix**: Check the extension and feature bit in preflight before ranking adapters. Name the missing requirement in the rejection message and test extension-absent and feature-disabled cases against both decisions.

### SAFE-2026-12-30-D3-01: The readback cleanup test misses an unconditional destroy before the error check

- **Severity**: LOW
- **Dimension**: 3, resource lifetime regression coverage
- **Location**: `crates/renderer/src/mesh/geometry_ssbo.rs:1374–1391,1521–1539`, `crates/renderer/src/vulkan/buffer.rs:1511`
- **Status**: NEW
- **Description**: The test searches for `})\n    readback.destroy(`. The closure at the baseline ends in `})();`, so the negative assertion passes even on the old unconditional cleanup. The positive assertion catches removal of the helper.
- **Evidence**: I replayed both string checks on the production prefix in memory. The baseline fails only the positive check. HEAD passes both. Inserting the baseline destroy line immediately after the closure in the current text leaves both checks green. The extra call borrows `&mut self`, so it does not consume the buffer before the match. See `/tmp/audit/safety/d3-guard-replay.txt`.
- **Impact**: This guard would miss premature cleanup if the helper remained in the error arm. Current production routes errors through the helper and destroys directly only on success.
- **Confidence**: High for the predicate results. The replay modified only strings and did not run a GPU failure.
- **Related**: #8097, #4891 and REN-2026-12-24-D5-01. The December 30 renderer report notes the weaker negative check in its coverage notes.
- **Suggested Fix**: Require that the production slice between the closure invocation and the result match contains no direct destroy, then check each arm separately. Include the previous spelling as a negative fixture.

## Findings already recorded by the renderer audit

These IDs belong to [the December 30 renderer report](AUDIT_RENDERER_2026-12-30.md) and are excluded from the new counts.

- **REN-2026-12-30-D4-01 (HIGH)**. After #8124 a failed AO layout initialization now retires the pass. Placeholder creation can also fail (`vulkan/context/init_stages.rs:410–423`). Startup then returns without setting binding 7 (`init_stages.rs:568–576`), or resize destroys the old view and returns success without replacing it (`context/resize.rs:472–482,526–547`). The shader samples it at `triangle.frag:5108`. [Vulkan’s partially bound rule](https://docs.vulkan.org/spec/latest/chapters/descriptorsets.html#descriptorsets-setlayout) still requires a dynamically used descriptor to be valid at [draw time, VUID 08114](https://docs.vulkan.org/refpages/latest/refpages/source/vkCmdDrawIndexed.html#VUID-vkCmdDrawIndexed-None-08114). The passing test at `resize.rs:2460–2509` checks cleanup and broad return strings without asserting a write on the continuing path. High confidence in control flow. No double failure injected.
- **REN-2026-12-30-D5-01 (MEDIUM)**. The dedicated renderer Clippy gate exited 101 with exactly two missing safety comments, `init_stages.rs:568` and `resize.rs:526`. Both callbacks own a fresh pipeline and use its creating device and allocator. `texture.rs:1059–1060,1147–1153` permits the destroy callback only for `NotSubmitted`. The diagnostics establish a lint failure. I found no premature destroy in these branches.
- **REN-2026-12-30-D2-01 (HIGH)**. Both disassembled triangle modules declare a private `g_rs_claimValid` without an initializer and contain only a true store. In `triangle.frag:198,3983,4733–4749,5471–5487`, a blended surface can skip the only assignment and still reach the interlocked read. [GLSL’s initialization rules](https://docs.vulkan.org/glsl/latest/chapters/variables.html#storage-qualifiers) leave the value undefined. Confirmed source and binary shape. No incorrect GPU write observed.
- **REN-2026-12-30-D12-01 (MEDIUM)**. The hair counter read follows the fence wait at `context/sync_and_acquire_frame.rs:83–110`, including the first use of a slot. `context/telemetry.rs:640–643` checks the frame count globally. The offset is correct, but a prior submission to that slot is not established.

## Delta and guard checks

| Dimension | Evidence and outcome |
|---|---|
| 1 · FFI | UI changes build owned AVM2 data and add a Skyrim host method. `texture_registry/dynamic_rgba.rs:99–111,350` still copies pixels and consumes only the submitted slot. FSR3 create/dispatch and teardown order, xWMA owner drops and frame checks, preflight instance cleanup, the GNU allocator declaration and C++ bridge were unchanged and spot-checked. |
| 2 · Memory | `vulkan/buffer.rs:87–105` reserves before the whole-element copy and length change. Readback types are still `u32` and `Vertex`. No new casts. The NIF cursor copy, runtime AVX2 check, script array bounds and LZ4 `safe-decode` pin remain. Mapped plugin bytes still assume no concurrent in-place file edits. |
| 3 · Lifetimes | `c33876380` corrects #8097’s production cleanup. The pinned gpu-allocator 0.28.0 requires coherent memory for `GpuToCpu` even on fallback, so I excluded a suspected post-wait invalidation leak. All four deferred queues remain. Fence wait precedes retirement ticks at `sync_and_acquire_frame.rs:83,264–268`. The Rapier test checks three bodies become zero and all ragdoll joints disappear. See D3-01. |
| 4 · Unsafe | The only two added blocks are the SSAO callbacks. The safety comment at `device.rs:661–663` still says four structures after a fifth was chained. All five live through the call. The blend cache uses the same expanded key for creation and lookup and drains on teardown. |
| 5 · Vulkan | See D5-01 and renderer overlaps. SVGF uses RGBA32F for temporal history at creation and resize (`svgf.rs:567,1342`, `svgf_temporal.comp:47`), RGBA16F for the à-trous pair. The cache gate requires telemetry and a current TLAS (`dispatch_skin_and_cluster.rs:720–726`). The six-word header keeps occupancy at byte 16, entries at 32 and a 64-byte entry stride. No production acceleration structure change. |
| 6 · GPU layouts | Material, instance, camera, light and terrain tile pins passed at 448, 160, 384, 64 and 240 bytes. Material overflow returns slot zero and upload asserts and clamps at 16,384. The ray budget’s 21 words occupy 84 bytes of a 256-byte slot. All five committed modules declaring `RayBudgetBuffer` place member 20 at byte 80. Descriptor range, mapped upload and counter read agree (`scene_buffer/buffers.rs:1028–1030`, `descriptors.rs:254–265,304–311`). |
| 7 · GPU inputs | Glass allows eight passthroughs plus a terminal iteration (`triangle.frag:2636–2637,2694`). GI stays at most six segments and shadow walks eight layers. Hair bit 27 matches the generated header. `material_translate/core.rs:327` still resolves PBR. Alternate-texture semantics are tracked by ECS-2026-12-30-D8-01. `draw.rs:98–104,526–588` resets the skin latch before recording and promotes it only after a successful submit. `app_frame.rs:819–822` handles rollback and requeue. Bindless, residency and palette overflow guards passed. |
| 8 · Runtime | Unchanged. The locked host tree has wasmtime 51.0.1 and no WASI match. The capability file has 22 lines matching `require_`. WIT and host version agree at 0.2.0. The per-package queue test passed. No fresh host-method inventory. |

## Verification and limits

- The renderer census went from 1,100 to 1,102 `unsafe` tokens and from 755 to 757 block-pattern hits, including prose. Declared unsafe functions and impls stayed at 139 and 51. No new unsafe file or manifest change. Thirty crates inherit the workspace prohibition and ten opt out. I checked changed sites and spot-checked older justifications.
- Rust 1.100.0, shared repository `target/`, two build jobs. **500 distinct tests passed** across filtered runs after deduplicating names by package (467 renderer, 25 engine, 8 launcher). The launcher’s driver probe was ignored. The dedicated command `cargo clippy -p byroredux-renderer --locked --no-deps -- -D clippy::undocumented_unsafe_blocks` failed as recorded above. All nine changed SPIR-V binaries passed `spirv-val --target-env vulkan1.3`. Source parity requires a separate check. See REN-2026-12-30-D10-01 for the sky artifacts.
- A current debug build ran five frames under Xvfb, lavapipe Mesa 26.2.4 and Khronos validation with the suite GPU lock, lock-order check and CI log level. Exit 0, selected llvmpipe, `rt_flag=1 tlas_build=1 tlas_eligible=4 tlas_emitted=4`, no `[Vulkan]` lines or panic. The local default FNV profile did not resolve from scratch, so this covers only the fallback scene.
- A separate Cornell hair and cache run never launched because the shared GPU lock remained busy during the attempts, including waits of 90 and 25 seconds. No game-data, resize-failure, submit-failure, GPU-assisted validation, RenderDoc or Miri coverage. This delta does not revisit earlier reports’ historical coverage gaps.
