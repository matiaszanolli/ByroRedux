---
description: "Safety audit — unsafe blocks, memory leaks, undefined behavior, Vulkan spec violations"
---

# Safety Audit

Read `_audit-common.md` (layout, methodology, dedup, report format) and `_audit-severity.md` (the unified
scale + Special-Rules table this domain leans on) before starting. Do not restate their content here.

Severity anchors: FFI lifetime violation = **CRITICAL** · BLAS/TLAS wrong geometry/address or SSBO index
mismatch = **CRITICAL** · leak that compounds per frame = **HIGH** · Vulkan spec violation = **HIGH** ·
`unsafe` without a safety comment = **MEDIUM**.

Scope: unsafe / FFI / memory-safety / GPU-lifetime rules. Untrusted-input *parser discipline* (BSA/BA2 size
ceilings, BGSM, CDB, HKX, FaceGen, MenuXml, archive-name slicing) is `/audit-parsers`; the `.pex` / `.psc`
front ends are `/audit-papyrus`. Dimensions run by blast radius; each has `Paths:` and `First step:` — skip
a dimension whose Paths have no commits since the last `AUDIT_SAFETY_*` report.

## Scale of the surface (re-measure; do not trust these figures)

Census recipe: `grep -rwo unsafe <crate>/src | wc -l` for tokens, `grep -rnE 'unsafe[[:space:]]*\{' <crate>/src`
for blocks — **read the hits**: word counts also match prose and source-scan strings (`byroredux` reports 10 tokens and
only 6 real blocks). Re-measured 2026-12-26 at 246300bc3 against the 12-14 census (c9ff6783c): the renderer gained nine blocks and nine
`unsafe fn`, all in the `#[cfg(test)]` cloud-deck harness `vulkan/cloud_noise/metrics.rs`; `unsafe impl` and the other
crates did not move. Earlier per-sync deltas are in this file's git history:

- `crates/renderer/src`: **1100** word tokens — 755 `unsafe {` grep hits (about 750
  blocks once the comment and string-literal hits are dropped), 139 declared `unsafe fn` (`grep -E '^\s*(pub(\([a-z]+\))?\s+)?unsafe fn'`; the loose `grep 'unsafe fn'` reads ~231: prose and source-scan
  strings; the newest are the harness's table fns in `vulkan/cloud_noise/metrics.rs`, after its `measure` / `run`, then the four radiance-cache fns (`dispatch` / `write_header` / `record_telemetry_readback` / `destroy`), `create_blas_storage` and `dispatch_local_fire`, and before them `texture::submit_initial_layouts`, #6146, and the local-grid / linear-capture record fns, and `TerrainPatchPass::record`, and `record_terrain_patch_blas` / `destroy_terrain_patch_blas` / the private `record_patch_blas_frame` in `blas_terrain_patch.rs`), 51 `unsafe impl` (49 `NoUninit`, the
  `buffer.rs` primitive macro and `[T; N]` blanket included, plus the two `AnyBitPattern` of the #7721 read-back, `u32` in `buffer.rs` and `Vertex` in `vertex.rs` (Dim 2); newest `NoUninit`: `BladeFragPush` in `groundcover.rs`, `GpuSkyAperturePlane` in `scene_buffer/gpu_types.rs`, `TerrainPatchPush` in `terrain_patch.rs`, `FarSunProjection` in `composite.rs`; earlier: `NoUninit for ScatterPush` / `BladePush` / `BenchPush`, #6033 02b828fff, then #6270
  dedf6c0d6 added `Push` (shadow filter), `AtrousPush`, `WaterPush`, `PresentationPushConstants` and both skin push structs
  and routed those casts plus the geometry / morph-weight / bind-inverse bulk views through `byte_view`, dropping their
  hand-rolled `from_raw_parts` blocks), ~884 `SAFETY` mentions. Growth since 10-15 is new
  passes — `vulkan/shadow_filter.rs` (10 blocks + `unsafe fn destroy`) and the SKYAL cloud-shadow bake
  `vulkan/sky_cube/cloud_shadow.rs` (7 now, + `unsafe fn record` / `destroy`, c231f5b5f); since 10-31 the world-space combustion local
  grid `vulkan/volumetrics/local_grid.rs` (12 blocks now, #6533 / d3e3acc7b) and the M-LIGHT scene-linear capture
  `vulkan/context/linear_capture.rs` (2 now, 75b4024df); since 11-20 the TSD-4.1 terrain displacement pass `vulkan/terrain_patch.rs` (6 blocks + `unsafe fn record` + `unsafe impl NoUninit for TerrainPatchPush`: pipeline / layout / descriptor-set creation, the record body, and the hand-written `destroy`; +1 block in `context/dispatch_skin_and_cluster.rs` for its recording); since 11-22 the TSD-4.2 patch-BLAS set `vulkan/acceleration/blas_terrain_patch.rs` (7 blocks + 3 `unsafe fn`: the AS size query / create / address reads, the forwarding call, the scratch-address read, the one batched build, and teardown; +2 blocks in `dispatch_skin_and_cluster.rs` for the buffer-address reads and the record call), +5 in `context/helpers.rs`, while `screenshot.rs` / `depth_capture.rs`
  lost four each to a shared readback helper — plus `descriptors::clamp_sampler`
  (`unsafe fn`, #5809 31f4919d5, which first spliced it between `memory_barrier`'s doc and item, leaving the wrong fn
  carrying the `# Safety`; restored by #6064 2a6f8be2b with a doc-splice guard); #5717 (d3225bb2f) removed the last
  `CStr::from_ptr` block (`vulkan/instance.rs` layer check). Net shrinks: #5593 swapped twelve local `try_or_cleanup!` macros and the per-FIF
  param-UBO loops for `vulkan/mod.rs`'s shared `try_or_cleanup!` and `GpuBuffer::create_per_frame_uniforms` (one block
  fewer in each of eleven passes); the
  #4599 poison-policy extraction cut `vulkan/buffer.rs` 40 → 19 blocks; #5273 (74ed66f0a) replaced the five
  `CStr::from_ptr` device/extension-name blocks in `vulkan/device.rs` with ash's bounded `*_as_c_str()` accessors
  (pinned by `device_names_read_through_bounded_accessors`); `vulkan/groundcover.rs` split into
  `vulkan/groundcover/{construct,frame}.rs` (16 + 6 today). Since 11-14 the +25 blocks / +79 tokens are mostly the edition-2024 migration (153f611a7, 607e2e9a1): *unsafe_op_in_unsafe_fn* is warn-by-default in edition 2024 and CI runs clippy with `-D warnings`, so an `unsafe fn` body now wraps its operations in an `unsafe {}` block with a `// SAFETY: this is the whole body of the `unsafe fn`…` comment (`sync.rs` 3 → 7, `geometry_pass.rs` 2 → 7, `skin_compute.rs` 10 → 15, `sky_cube.rs` 6 → 10, `water.rs` 13 → 16), plus `unsafe fn dispatch_far_sun` / `descriptors::destroy_pass_object_sets`; the pass-teardown consolidation (#6371) took blocks back out (`volumetrics/init.rs` 17 → 12, `groundcover_models.rs` 14 → 10, `teardown.rs` 5 → 2). Apart from `terrain_patch.rs` and `blas_terrain_patch.rs` above, no new file with blocks. #6358 (0288f468d) turned `vulkan/gpu_timers.rs`'s 50 per-pass `cmd_<pass>_start/_end` methods into
  `cmd_start` / `cmd_end` over `TimerPass` table rows, taking it from 66 blocks (the old densest file) to 18 — the −48 block drop is that
  consolidation, not removed unsafe surface. Densest files: `vulkan/acceleration/blas_static.rs` (29), `vulkan/context/resize.rs` (28),
  `vulkan/groundcover_bench.rs` (26), `vulkan/composite.rs` (25), `vulkan/presentation.rs` / `context/helpers.rs` / `vulkan/buffer.rs` (21 each), `vulkan/svgf.rs` / `vulkan/bloom.rs` (20 each), `vulkan/texture.rs` (19; svgf fell 22 → 19 when #6371 b7fe116f1 routed its teardown through `descriptors::destroy_pass_objects`). Compare against the previous
  report, not this text.
- Tail: `crates/fsr3-sys` 10 blocks in `src` (one is the test-only `byro_fsr3_abi_layout` probe; Dim 1) plus 20 in the
  `examples/vulkan_context_smoke.rs` harness, `crates/nif` 1
  POD-read site + 4 `unsafe impl AnyBitPattern` (Dim 2), `crates/core` 4 in `ecs/query.rs` (`/audit-ecs` Dim 3)
  + 1 in `string/mod.rs` (`from_utf8_unchecked` after an ASCII-only fold) + 1 test-only, `byroredux` 6 —
  `memory_report/allocator.rs` 2 blocks plus one `unsafe extern "C"` block (glibc `mallinfo2` / `malloc_trim`, Dim 1),
  `cell_loader/unload.rs` 1, the NVML GPU-name probe's
  `get_physical_device_properties` in `app_events.rs` (both commented since b7bc84722/#5120, which also replaced the
  `CStr::from_ptr` block with `device_name_as_c_str`), and two `std::env::set_var` calls in `boot/cli.rs` / `boot/mod.rs` (`unsafe` since edition 2024; each
  commented as main-thread, before the process starts a thread: `init_logging` first thing in `boot::run`, then the `--boot` expansion, both ahead of the worker pool's threads — any `set_var` / `remove_var` reachable after a thread starts is the finding), `tools/byro-launcher/src/preflight.rs` 2 blocks (one is `describe`'s whole-body wrapper) + 1 `unsafe fn` (Vulkan loader probe; its two name reads
  are bounded `*_as_c_str()` since #5717),
  `crates/plugin` 8 blocks (2 production in `src/esm/plugin_file.rs`, Dim 2; 6 test-only env-var edits in
  `src/esm/test_paths.rs`), `crates/cxx-bridge` one `unsafe extern "C++"`,
  **`crates/xwma` 19 blocks** (new, 04c6eef82, #7413: 14 FFI call sites in `src/codec.rs` plus `unsafe impl Send for Codec`, 1 in `src/lib.rs`'s
  test module and 4 in `tests/corpus/process.rs`; Dim 1),
  and **`crates/bink2` 15 blocks, all in `src/simd.rs`** (new since 11-09, 8e11d49a4: AVX2 kernels behind a runtime
  `is_x86_feature_detected!("avx2")` dispatch; Dim 2). `crates/bink2` is outside the renderer's `deny` lint, so
  comment presence is a by-hand check (all 15 carry a `// SAFETY:` since 1de2673b7 added one to the `idct_px` store block).
- No `unsafe` at all (the remaining hits are prose): `crates/{audio,bgsm,binkaudio,boot-request,bsa,debug-protocol,
  debug-server,debug-ui,facegen,game-detect,hkx,menuxml,mod-runtime,native-ui,papyrus,pex,physics,platform,save,scripting,
  sdk,settings-io,sfmaterial,spt,terrain-height,ui,video}` (`binkaudio` and `video` are new since 11-09, `native-ui` since 11-17 (f12ac1b82); `video` decodes Bink 1
  through the safe pure-Rust `mercs2_bink` dependency) (`terrain-height` is new, 5017a64c2) and `tools/{byro-dbg,byro-detect,texture-upscale}`.
  **The absence is now compiler-enforced** (153f611a7): the workspace root declares `[workspace.lints.rust] unsafe_code = "forbid"` and every
  unsafe-free crate in the list above opts in with `[lints] workspace = true` (`crates/sdk` dropped its own crate attribute for it); the ten
  crates that carry `unsafe` — `renderer`, `core`, `nif`, `plugin`, `bink2`, `fsr3-sys`, `cxx-bridge`, `xwma`, `byroredux`, `byro-launcher` — do not
  inherit it (Cargo cannot override an inherited table, so a crate's first `unsafe` forces a visible manifest edit; all but `xwma` carry
  `unsafe_code = "allow"`, and `xwma`'s own `[lints.rust]` table sets only *unsafe_op_in_unsafe_fn* to deny). Audit that a new crate opts in, and that none drops `workspace = true` without an `unsafe` census row.

## Dimensions

### 1. FFI Lifetime Safety (live crossings first) — CRITICAL class
Paths: `crates/fsr3-sys/`, `crates/xwma/`, `third_party/ffmpeg/`, `third_party/ruffle/`, `crates/renderer/src/vulkan/frame_upscaler.rs`, `crates/ui/src/`, `tools/byro-launcher/src/preflight.rs`, `crates/cxx-bridge/`, `byroredux/src/memory_report/allocator.rs`
First step: `grep -nE 'unsafe|# Safety|extern "C' crates/fsr3-sys/src/lib.rs crates/xwma/src/codec.rs`

- **`crates/fsr3-sys` is one of two vendored-native FFI crossings** (`crates/xwma` is the other, next bullet) and sits on the default render path:
  `extern "C"` functions over `*mut RawContext` / `*const RawCreateDesc` (native shim under
  `crates/fsr3-sys/native/`, vendored FidelityFX C++ — trusted, not audited by Rust rules);
  `Context::create` and `Context::dispatch` are `pub unsafe fn` with `# Safety` docs (device / physical
  device / proc-addr outlive the `Context`; dispatch handles belong to the creating device); `Drop`
  calls the native destroy, whose Vulkan-idle requirement is part of `create`'s contract. Every new
  `pub unsafe fn` needs a `# Safety` section; the renderer call site (`frame_upscaler.rs`) must honour
  it, and `destroy_allocations` ordering is `/audit-concurrency` Dim 6.
- **`crates/xwma` (#7413)** is the other crossing: a statically linked FFmpeg `wmav2` decoder that runs on untrusted
  game-archive audio, behind a safe `Decoder` API used by `crates/audio`. `src/codec.rs` sees `AVCodecContext` /
  `AVPacket` / `AVFrame` only as opaque types; fields are touched only in the C shim `src/wmav2.c`, which `build.rs`
  compiles against the headers of the tree it builds the archives from. Check: `Context` / `Packet` / `Frame` each solely
  own one `NonNull` and free it in `Drop`; `byro_xwma_send` rejects a length outside `1..=block_align` and copies into a
  padded packet; `byro_xwma_receive` validates sample format, channels, rate, sample count (`MAX_CODEC_FRAMES`), line size
  and planes before success; `pending` is cleared at every receive / flush, and `copy_pending` clamps to `MAX_CHUNK_FRAMES`
  and slices the output to `frames × channels` before the raw write, so no copy reads an unvalidated frame or overruns the
  buffer. `unsafe impl Send for Codec` is `/audit-concurrency` Dim 7. The crate is outside the renderer's
  `undocumented_unsafe_blocks` deny, so `SAFETY:` presence is by hand. The native decoder carries our own patch
  (`third_party/ffmpeg/wmav2-stream-frames.patch`, one codec frame per receive): that diff is C over untrusted bytes, not
  untouched upstream. `build.rs` checks the downloaded or `XWMA_FFMPEG_TARBALL` tarball's SHA-256;
  `XWMA_FFMPEG_SOURCE` (the relink path) builds a caller-supplied tree that the script neither digests nor patches (it
  must already carry the streaming change).
- **Ruffle / wgpu (`crates/ui`)** is safe Rust end to end. Memory-safety questions: the captured pixel
  slice vs. the engine upload — `update_rgba` / `write_rgba_inplace` now copy into an owned per-handle buffer
  at queue time (`texture_registry/dynamic_rgba.rs`), so the borrow ends at the call; what remains is that
  module's per-FIF staging arena and consume-only-on-submit (`recorded_slot`) — and wgpu device/allocator
  teardown vs. `VulkanContext`. Stride/format/resize
  contract is `/audit-ui`.
- **`tools/byro-launcher/src/preflight.rs`** loads the Vulkan loader and creates an instance
  (`ash::Entry::load`, `enumerate_physical_devices`, `destroy_instance`): check the instance is destroyed on
  every path and no handle escapes `probe`. Device / extension names are read through ash's bounded accessors
  (#5717, d3225bb2f); `device_names_read_through_bounded_accessors` (`vulkan/device.rs`) scans the preflight and
  `vulkan/instance.rs` alongside `device.rs` — a new `CStr::from_ptr` on a fixed `[c_char; N]` is the regression.
- **glibc allocator calls (`byroredux/src/memory_report/allocator.rs`, 0def84e78)**: a hand-declared `unsafe extern "C"`
  for `mallinfo2` / `malloc_trim` and a `#[repr(C)] Mallinfo2` mirror (ten `size_t` fields, in `<malloc.h>` order), all
  compiled only for Linux + glibc. A drifted field, order or width is a wrong-sized by-value return; a call or
  declaration outside that `cfg` does not link elsewhere. The trim itself is opt-in (`BYROREDUX_ALLOC_RETURN=1`,
  b1641f516); `mallinfo2` runs for every `mem:` line.
- **cxx bridge scope guard**: `crates/cxx-bridge/src/lib.rs` exposes one fn, `native_hello() -> String`. No
  raw pointers, borrowed slices or shared ownership cross it today, so there is no lifetime surface yet; the scope guard is that no `*const`, `&[u8]`, `Box<…>` or Rust-reference-taking `unsafe extern "C++"`
  fn appears (then it becomes a live CRITICAL surface).

### 2. Memory Corruption / UB
Paths: `crates/core/src/ecs/query.rs`, `crates/nif/src/{stream,header}.rs`, `crates/bink2/src/simd.rs`, `crates/renderer/src/vulkan/{buffer,scene_buffer/gpu_types,material}.rs`, `crates/renderer/src/mesh/geometry_ssbo.rs`, `crates/scripting/src/{json_util,jcontainers}.rs`, `crates/plugin/src/esm/plugin_file.rs`, `Cargo.toml`
First step: `grep -rnE 'transmute|from_raw_parts|set_len|from_utf8_unchecked|unsafe impl' crates byroredux tools --include='*.rs' | grep -v test`

- **ECS cached-pointer contract** (#35/#1367): audit lives in `/audit-ecs` Dim 3 (four derefs, Miri job); report a
  broken guard there, cross-reference here.
- **`NoUninit` byte views** (`vulkan/buffer.rs`): `unsafe trait NoUninit` (local twin of `bytemuck::NoUninit`)
  gates `write_mapped`, `create_device_local_buffer` and `byte_view`; `GpuMaterial::as_bytes` and the
  dedup hash route through `byte_view` (#4445, #3990). Every `unsafe impl NoUninit for X` must be `#[repr(C)]`
  with no padding — the layout tests in Dim 6 and in `scene_buffer/gpu_instance_layout_tests.rs` are its
  proof; a struct that gains a hole fails at hash/equality, not silently. A new byte-slice cast that
  bypasses `byte_view` is the regression — push-constant blocks included (#6270, dedf6c0d6: every push struct has a
  `NoUninit` impl and a row in the field-for-field GLSL mirror table in `scene_buffer/shader_contract_tests.rs`, whose
  classification walk now also reads `layout(push_constant) uniform` blocks, so a new one must be classified).
- **`#[repr(C)]` GPU structs** (`scene_buffer/gpu_types.rs`, `material.rs`): vec3 is three scalar `f32`, never
  `[f32; 3]` (std430); drift is per-instance corruption (`_audit-severity` repr(C) HIGH row) — pins in Dim 6.
- **NIF bulk POD reads** (`NifStream::read_pod_vec`, `header::read_pod_vec_from_cursor`, single unsafe site
  `read_pod_vec_from` in `stream.rs`): `T: AnyBitPattern` is a sealed `unsafe trait` (impls: primitives, arrays,
  `NiPoint3`-style structs, `BoneWeight`/`Meshlet`/`CullData` in `blocks/bs_geometry.rs`). Since #4594/#4796 the
  site takes the concrete `Cursor<&[u8]>`, never a generic `Read` (whose impls may read the buffer): it
  re-checks `count × size == byte_count`, slices the source with checked bounds, `copy_nonoverlapping`s into
  fresh capacity, then `set_len`; a big-endian compile-error gate protects the LE layout. A regression is any
  path that hands spare `Vec` capacity to a `Read` impl again. A new `unsafe impl AnyBitPattern` needs a padding-free,
  every-bit-pattern-valid proof.
- **Device read-back `AnyBitPattern`** (`vulkan/buffer.rs`, #7721 44973ee6b): the renderer's own twin of the NIF marker,
  `pub(crate) unsafe trait AnyBitPattern: NoUninit` (impls `u32` and `Vertex`, the latter proven by its all-array fields and
  zero padding). It gates `extend_from_bytes`, the one `reserve` → `copy_nonoverlapping` → `set_len` site, which the pool
  rebuild's `read_runs_back` (`mesh/geometry_ssbo.rs`) feeds from `GpuBuffer::read_range_to_host` in chunks through one reused
  host readback. It asserts a whole number of elements and copies bytes, so the source needs no alignment; a regression is a
  new impl for a type with a `bool` / enum / niche field, or a second `set_len` over read-back bytes.
- **Script-host allocation and recursion bounds** (`/audit-scripting` owns the VM; the unsafe-free memory-safety half lives
  here, as these were process aborts): JsonUtil's `set_path` refuses an index at or past `MAX_PATH_INDEX` (`MAX_FILE_BYTES / 5`) before
  it touches the document (#7821, e60926072, `a_path_index_past_the_bound_is_refused_untouched`); JContainers `deep_copy` walks an
  explicit stack, `to_json` declines a graph deeper than `MAX_DEPTH` (128) and `JArray` growth stops at `MAX_ARRAY_ITEMS` (#7822,
  fd99449cf, `a_deep_chain_copies_without_recursing_and_keeps_its_cycles`, `a_graph_nested_past_the_depth_bound_is_not_written`,
  `jarray_add_from_array_stops_at_the_array_bound`); the per-index bound did not stop nested or separate paths each padding
  their own array, so a path write is also refused when its gaps do not fit beside the nulls the document already holds
  (#8054, 5ce18f4cb); a non-finite float result stops the Papyrus script before anything keeps it
  (#7858, 974353266, `a_non_finite_float_stops_the_script_before_it_is_kept`). Same class, other readers: the workbench schematic
  reader shares `MAX_OBSCRIPT_VM_NESTING` (#7823, 8458f4d8c), `fontconfig.txt` is capped at 16 libraries / 1024 map lines /
  a 128 MiB shared inflate budget (#7826, aa8cc32bc), and the loose `.mat` graph walk stops at `MAX_PARENT_DEPTH` with one root
  (#7846, b5f837f55). A new native that sizes a container from a script or file integer needs the same ceiling.
- **Mapped plugin bytes** (`crates/plugin/src/esm/plugin_file.rs`, MRS-IDX-008, 8f082597c): `PluginFile` is a read-only
  `memmap2::Mmap`, so `bytes()` hands out `&[u8]` backed by the file for as long as the parse, preflight or content hash
  holds it. The two blocks are the map and `release`'s `unchecked_advise_range` (`DontNeed`, unix only, rounded down to
  `RELEASE_GRANULE`). The map's `SAFETY` comment rests on two assumptions to check, not to take: the engine never writes a
  loaded plugin, and an outside tool replaces one by rename (an in-place rewrite changes bytes under a live slice; a
  truncation is SIGBUS). Later re-reads of one placement do not use the map (`PluginSource::File`,
  `esm/cell/placed_source.rs`, `read_exact_at`), so a short file is an `Err` there. Record offsets are `/audit-esm`.
- **pex opcode decode** is no longer an unsafe surface: `OpCode::from_u8` is a safe table lookup and the crate inherits
  the workspace `forbid` (13831994c). Decoder correctness is `/audit-papyrus`.
- **Bink 2 SIMD kernels** (`crates/bink2/src/simd.rs`, 15 blocks): each kernel is a safe `#[target_feature(enable = "avx2")]`
  fn in `mod x86`, reached only through the `dispatch!` macro, whose single `unsafe` call is guarded by
  `avx2()` (`is_x86_feature_detected!` AND the `set_simd` switch) — a kernel called outside `dispatch!`, or a new one with
  no scalar twin, is the regression. The inner blocks are unaligned `loadu` / `storeu` over `&[u8; 16]` / `&mut [u8; 16]`
  (stores take `as_chunks_mut::<16>()` since 3c9949ec9) or `ptr.add(8 * r)` row offsets: re-derive that every offset stays
  inside the slice the kernel's caller sized (`add_clamped` needs a length multiple of 16). Every kernel is compared with
  its scalar twin on random input in the module's tests. Audit under `crates/bink2/CLEANROOM.md`: do not open `mercs2_bink`
  or any other Bink decoder's source to compare. Untrusted-container bounds are `/audit-parsers`.
- **LZ4 `safe-decode` pin** (`Cargo.toml`, `byroredux-bsa` the sole dependent, #3392): with the feature on,
  `lz4_flex::decompress` is bounds-checked; **off**, a short hint is a heap overflow no `catch_unwind` can
  catch. The workspace entry is `default-features = false` *with an explicit feature list* that names
  `safe-decode` — that shape is the pin, not a finding. Verify it survives dependency bumps (it held through 0.14,
  20ad630a6); `safe-decode`
  dropped from the list, or a dependent declaring `lz4_flex` outside `workspace = true`, is HIGH.
  The archive size ceilings themselves are `/audit-parsers`.
- Stack-overflow risk: no unbounded recursion in block-walk / scene-graph traversal (ESM GRUP walkers bounded
  per `/audit-esm`; NIF shape resolution #1385; ECS hierarchy via `HierarchyTraversalGuard`).

### 3. Memory & Resource Leaks, Drop Ordering (HIGH when per-frame/per-cell)
Paths: `crates/physics/src/world/`, `byroredux/src/cell_loader/unload.rs`, `crates/renderer/src/{deferred_destroy,mesh}.rs`, `crates/renderer/src/texture_registry/`, `byroredux/src/app_events.rs`
First step: `cargo test -p byroredux rapier_release && grep -rn 'DeferredDestroyQueue<' crates/renderer/src | grep -v deferred_destroy.rs`

- **Rapier bodies on cell unload (#1520)**: `release_victim_rapier_bodies` frees bodies, colliders, joints and
  broad-phase state per unloaded cell; guard `byroredux/src/cell_loader/rapier_release_tests.rs`
  (`release_sweeps_both_ragdoll_and_rapier_handles`) — confirm it still asserts emptiness.
- **Deferred destroy**: `DeferredDestroyQueue<T>` (`deferred_destroy.rs`) has four production instantiations —
  mesh vertex/index buffers and the global geometry pair a pool rebuild swaps out (`mesh.rs`, `mesh/geometry_ssbo.rs`), retired instance SSBOs (`scene_buffer/buffers.rs`), BLAS entries and
  BLAS scratch (`acceleration/mod.rs`). Textures use a different mechanism: per-entry `pending_destroy` drained
  by `TextureRegistry::tick_deferred_destroy` (`texture_registry/release.rs`, backlog published as
  `texture_pending_destroy_count`); M39 promotions, demotions and evictions retire the replaced image through that same
  queue (`texture_registry/upload.rs`, TXS-RES-004; streaming is on by default for BA2 textures since #6629, 7e84795be, `TextureStreamingMode::Auto`, so this path is live in every BA2 game) — an immediate destroy of a replaced mip chain is UAF. All ticks run AFTER the in-flight fence wait
  (`context/sync_and_acquire_frame.rs`) and shutdown drains; a missed drain leaks GPU memory, a too-early
  destroy is UAF (CRITICAL). The global vertex and index buffers are made and published only as a pair (`create_pair`,
  `mesh/geometry_ssbo.rs`; #8103 938e10c0b, `a_pair_is_made_whole_or_released`,
  `the_build_publishes_after_both_buffers_exist`): the RT shutdown on a failed build tests the vertex buffer alone, so a
  half-published pair left scene bindings on destroyed buffers. Skin-compute resources use no shared queue — verify their own path when touched.
- **Texture refs on cell unload**: every component that stores a `resolve_texture` handle must be read by
  `collect_victim_gpu_handles` (`cell_loader/unload.rs`), or the ref is never released and the refcount grows per
  load. `ParticleEmitter.greyscale_lut_index` was the missed one (#6109, 5f7e01fbe;
  `unload_walk_collects_a_particle_emitters_greyscale_lut` in `cell_loader/unload_greyscale_lut_tests.rs`), and a ref
  taken before a spawn path's early exit (fog-volume replacement, unresolvable sprite) must be released at that exit.
  Same class on the CPU side: a registry `clear()` that drops handles without returning them (#6117, 67a055d3d —
  `NifImportRegistry::clear` now returns the clip handles `#[must_use]`).
- **`AllocatorResource` drop order (#1406)**: removed from the ECS `World` BEFORE `VulkanContext::drop()`
  (`remove_resource` / re-insert in `byroredux/src/app_events.rs`); its `Drop` calls the driver, so a
  `World` that outlives the context makes it call a destroyed device (CRITICAL). Check the
  panic-unwind path can't skip the removal.
- **Allocator-lock poison policy** (#4089 → #4599, e94075d75): every free/destroy/`Drop` site routes through
  `allocator::{lock_recovering, into_inner_recovering, free_allocation_recovering}` (a poisoned lock means another
  thread panicked; a second panic in teardown aborts or skips `destroy_device`). Direct `.expect`/`.lock().unwrap()`
  acquires survive only on allocation-side and read-only report paths, pinned per file by
  `allocator_lock_direct_acquires_are_confined_to_allocation_and_reports`; #5209 (c22fc3f2a) extended it past the
  allocator spelling — `VulkanContext::drop` recovers the transfer-fence lock
  (`teardown_path_recovers_poisoned_locks_beyond_the_allocator_family`). Flag a new `.expect` reachable from
  `Drop`/teardown, an allowlist bumped without a reason, or a silent recovery with no rationale comment (#2398); a
  create-path panic is a deliberate choice, not automatically a finding.
- **Deliberate leaks are not findings.** A failed one-time submit follows the #4891 policy — destroy on
  `NotSubmitted`, `std::mem::forget` on `OneTimeCommandError::may_be_in_flight` (`vulkan/texture.rs`), since the GPU may
  still be executing against the handles. Pass constructors and recreate paths apply it too: volumetrics / density-noise
  init (#5947, cf1a234d0; the cloud deck's own noise volumes, `CloudNoiseVolumes::new` in `vulkan/cloud_noise.rs`, share that upload and match on `may_be_in_flight` the same way), the shadow filter's construct and resize layout walk (#6063, 4a6128389,
  `a_failed_layout_submit_leaks_instead_of_destroying`), and since #6146 (4cd4bacbd) the water-caustic / SVGF / caustic / TAA
  init arms and the water-caustic and TAA resize arms through `texture::release_after_failed_submit` (destroy only on
  `NotSubmitted`; the seven `initialize_layouts` walks share `submit_initial_layouts`; pinned by
  `no_initialize_layouts_caller_destroys_without_the_in_flight_check`, which has scanned all six caller files with per-file
  shape counts since #6348, ad04a66b2). The other half — a walk that fails on a pass that must not run on UNDEFINED images
  (G-buffer, bloom, SVGF / TAA / caustic resize) — fails closed with `Err` since #6343 (9be0666fd,
  `a_failed_layout_walk_fails_closed_instead_of_warning_and_continuing`); the failure arms are source-shape pinned only,
  there is no fault-injection hook, so a leak-vs-destroy change there is a needs-validation hypothesis. The init walks outside `initialize_layouts` follow the same rule since #7905 (ed5d88b5f): the radiance cache's `initialize_buffer` goes through `try_or_cleanup_submit!` (`vulkan/mod.rs`; plain `try_or_cleanup!` destroys on every error, so it must not wrap a step that submits), and ReSTIR's `zero_fill`, the exposure resource's clear and both placeholder clears call `release_after_failed_submit` directly; ReSTIR's creation loop also destroys the slots it already made when a later allocation fails instead of dropping them into `GpuBuffer`'s debug leak assert. `no_one_time_submit_init_destroys_without_the_in_flight_check` (`vulkan/texture.rs`) scans the thirteen files that use `try_or_cleanup!` for a wrapped submitting step and pins the guarded arms at those four sites. Constructors push each created resource into the shared
  `try_or_cleanup!` partial before filling it, so a failed `write_mapped` cannot drop a buffer the cleanup never saw
  (`GpuBuffer::Drop`'s debug leak assert fires on it; #5946, 267279ac2, pinned for volumetrics by
  `every_created_resource_is_pushed_before_anything_else_runs`). Flag the reverse — an unconditional `destroy` after a submit
  whose failure class is unknown (UAF) — or an untyped error that reaches `may_be_in_flight` (answers `true`, so it leaks).
- **Capture staging frees** (screenshot, depth capture, linear capture) delegate to the one `destroy_staging_buffer`
  (`context/helpers.rs`); `every_capture_staging_free_delegates_to_the_shared_helper` scans all three owners since #6815
  (4a17c5968), so a re-inlined raw free in `destroy_linear_capture_staging` fails it. Linear capture arms its readback only
  after `queue_submit` succeeds (#6811, 8f95465c4) — a discarded command buffer must not leave stale staging to be averaged
  into the EXR.
- **Multi-pipeline create failure** (#6834, a45fd0669): `vkCreateGraphicsPipelines` can return `Err` together with valid
  handles for the entries that built. Composite's three pipelines (`LocalFireMode::{Sunlit, Sunless, Disabled}`, #6838
  94574cd4a) hand every returned handle to `partial` through `surviving_composite_pipelines` before its null-guarded
  `destroy`, so every pipeline that built is freed (`a_failed_composite_pipeline_create_keeps_every_pipeline_that_built`); `pipeline.rs`'s multi-info batch already destroys its
  partials, and every other pass builds one pipeline, where a failed entry is null. A new multi-info create that matches
  `Err((_, e))` is the regression.
- **Pass teardown helper** (#6371, closed by 96a81f05a; b7fe116f1, then 54e8aeaa8 / 5f3b20d89 / dbed3ebeb / 35ab58d55 / 96a81f05a): the passes
  — SVGF, TAA, SSAO, caustic, bloom, composite, cluster cull (`compute.rs`), exposure meter, shadow filter, skin compute, water,
  volumetrics (+ `local_grid.rs`), ground-cover frame / models, the four sky-cube passes and the terrain-patch pass — destroy their pipeline / layout / pool /
  set-layout handles through `descriptors::destroy_pass_objects` / `destroy_pass_object_sets` (one order, one null-guard policy,
  SAFETY text once; `migrated_passes_destroy_through_the_shared_helper` lists them). `radiance_cache.rs` (65abea8bd) uses the helper but is not in
  `MIGRATED`. The files that still call
  `destroy_descriptor_set_layout` directly (`presentation.rs`, `groundcover_bench.rs`, `scene_buffer/`, `texture_registry/mod.rs`) hand-write
  it, so a new pass should adopt the helper rather than add a third guard policy. `terrain_patch.rs` moved onto the helper and into `MIGRATED` (96a81f05a). Both `TerrainPatchPass::destroy` (before the `Arc::try_unwrap`) and the patch BLAS set's `destroy_terrain_patch_blas` (inside `AccelerationManager::destroy`) own raw handles no `Drop` frees; #7364 (2a0dda10d) pins both calls ahead of the allocator take with `the_terrain_patch_pass_and_blas_set_are_destroyed_before_the_allocator_goes`.
- **egui**: texture free is deferred one frame (`pending_free`) on `draw_frame`'s fence wait — freeing on the
  arriving frame is UAF. Partial deltas are promoted to full uploads from a CPU mirror (#4986), so replacing an
  existing id retires an image too; both retirements rest on the all-slots fence wait (#4988, a rider in
  `frames_in_flight_contract_names_every_dependent_resource`). A `FullOutput` that is never drawn (shutdown, no overlay
  pass, `VulkanContext::drop`) is discarded through `drop_without_applying_deltas` — egui 0.36 debug-asserts on a dropped
  undrained `TexturesDelta` (500fcb8ca). `EguiPass` teardown ordering is `/audit-concurrency` Dim 6.
- **GPU allocation inventory** (BLAS/TLAS + scratch, terrain-patch per-FIF host readbacks and the per-mesh patch BLAS + shared scratch, G-buffer, SVGF/TAA history, caustic accumulators, skin
  slots, MaterialBuffer, volumetric/bloom pyramids, ground-cover and sky-bake buffers, the radiance cache's fixed SSBO
  and its host readback, 8 bytes per frame slot since #7871): each tracked and freed;
  budgets are `docs/engine/memory-budget.md` — do not re-derive.
- **CPU unbounded growth**: `Vec` / `HashMap` keyed by cell or path that never shrinks. Per-id tables are guarded:
  mesh and static-BLAS slots are boxed and sparse-storage index pages are freed at the load boundary (a3dd81d12), and a
  released texture keeps its bindless slot for the same cache key, so reloads do not consume new ones and no other key
  gets it (#7724, 35b314812 — a read overtaken by the release must stay discarded). `MaterialTable` is
  cleared at the top of every frame (`material_table.clear()`, `byroredux/src/render/mod.rs`) and cannot grow;
  `AnimationClipRegistry` stub growth is documented in `/audit-ecs` Dim 7. Physics shapes are shared by content key (`ShapeKey`, `crates/physics/src/world/shape_cache.rs`, MRS-COL-001, 70251a454) and the cache holds them weakly, swept at the top of each `register_newcomers` batch, so the last body to go frees the shape (`a_cached_shape_lives_only_as_long_as_a_body_holds_it`); a strong handle stored in the cache is the leak.

### 4. Unsafe-Block Discipline — are the stated invariants TRUE?
Paths: `crates/renderer/src/vulkan/`, `crates/renderer/src/lib.rs`
First step: `grep -rn undocumented_unsafe_blocks crates` (expect the one `deny` in `crates/renderer/src/lib.rs`, no `allow` escapes), then the census recipe

- **Guard (renderer)**: `crates/renderer/src/lib.rs` carries `#![deny(clippy::undocumented_unsafe_blocks)]` (#1904), so a
  comment-less `unsafe {}` in the renderer fails `cargo clippy` in the CI job `cargo-lint` (*Clippy + feature gates*, split off the test job by 0f2156f7c; the old *Test + Check + Clippy* name is gone); it is inert under
  `cargo build` / `cargo test`. Since #5121 (530c9e7aa) the workspace step runs `--keep-going` and a dedicated step
  (`cargo clippy -p byroredux-renderer --no-deps -- -D clippy::undocumented_unsafe_blocks`) re-lints the renderer on
  its own closure, so an upstream crate's new-toolchain clippy failure can no longer disarm the gate — confirm both survive. Confirm the `deny` is
  present and unescaped. The gate was red at f4dbde87b on the
  radiance-cache blocks and clean again at dbb7d35cf. The lint sees `unsafe {}` blocks only: the 51 renderer `unsafe impl`s need a justification found by reading; `unsafe fn` bodies are covered
  since edition 2024 (*unsafe_op_in_unsafe_fn* forces an inner `unsafe {}`), but the fn's own `# Safety` contract is still by reading. Crates outside the renderer have no such lint — sweep comment-less blocks
  there by hand (re-checked 2026-11-22: every block in `fsr3-sys`, `nif`, `core`, `byro-launcher`, `byroredux` and `bink2` carries a `SAFETY:` comment, `bink2` since 1de2673b7; `xwma`'s 19 checked 2026-11-28, `plugin`'s two mmap blocks 2026-12-14); a
  comment-less block is MEDIUM.
- The audit's value is therefore the *truth* of each invariant, not its presence: for each new or changed block, does the
  stated precondition (device live, handles from this device, not in flight, pointer valid for the call) hold at THIS call
  site? A commented block whose invariant is FALSE is the higher-severity finding.
- Do not hunt a "SAFETY vs `unsafe` count gap" (#2692): raw token counts include `unsafe fn`, `unsafe impl` and prose.
- Heaviest in ash FFI wrappers, the gpu-allocator `Arc<Mutex<…>>` interplay, and `from_raw_parts` / `cast` on mapped
  memory. Prioritise files new or heavily edited since the last report over the nif/core/pex tail.

### 5. Vulkan Spec Compliance (HIGH — flag what `cargo test` can't see)
Paths: `crates/renderer/src/vulkan/`
First step: CI job `vulkan-validation` (lavapipe, `.github/workflows/ci.yml`) fails on any `[Vulkan]` line; locally `BYRO_VALIDATION=1`. Since #4987 (6d5d8fa5f) the lane globs the lavapipe manifest, goes red on "Vulkan init failed", and requires the `Selected GPU:` line (`vulkan_validation_job_resolves_lavapipe_and_fails_on_init_failure`, `vulkan_validation_job_requires_a_selected_device`), and since #5261 (59115f54c) requires an `rt-integrity: … rt_flag=1 … tlas_build=1` line, so a silent RT-off is red (`vulkan_validation_job_requires_live_rt`, #5416). Only `byroredux_renderer::vulkan::device` rides at info (#5263, a88100975), so the messenger stays at the error floor and every `[Vulkan]` line it prints is an ERROR. It boots only the 5-frame default scene — never cite a green run as coverage of a game-data path. The radiance-cache errors that turned it red at f4dbde87b were fixed in dbb7d35cf

Render-pass / barrier / pipeline-state claims invisible to `cargo test` are "needs validation-layer or RenderDoc
verification" (`/audit-concurrency` guardrail); report emitted validation errors verbatim.

- Every `vkCreate*` has a matching `vkDestroy*`; children destroyed before parents, device last.
- **Acceleration structures**: correct geometry flags, valid device addresses, `SHADER_DEVICE_ADDRESS` on buffers;
  TLAS UPDATE count == BUILD count; skin-BLAS refit vertex/geometry count == BUILD (a bone-count change forces a
  rebuild). Wrong AS geometry/address = CRITICAL. The terrain displacement patches (#7152, `vulkan/terrain_patch.rs`) are re-displaced IN PLACE every frame inside reserved ranges of the global vertex pool, and since TSD-4.2 (#7221, ff339f658) each patch mesh has its own refit BLAS (`vulkan/acceleration/blas_terrain_patch.rs`: one batched `cmd_build_acceleration_structures` per frame; an UPDATE only while the mesh shows the same square at the same pool addresses, BUILD otherwise, so an UPDATE / BUILD count never disagrees with the AS's sizing, VUID-03667; an entry's `content` is the planner's only input for that choice, so a record STAGES the prior value (`StagedPatchContent`) and `commit_terrain_patch_blas` / `rollback_terrain_patch_blas` settle it with the skin state after `queue_submit` — a discarded frame must hand it back, or the next frame UPDATE-refits a BLAS that never ran its build, #7360 980530b5e, pinned by `the_patch_blas_content_is_settled_with_the_skin_state_after_submit`; a stage neither hook settled is restored by the next record before it plans, #7373 b8a088440); the BLAS must build from the same frame's compute output (device addresses re-resolved against the registry at record time, never cached) and a patch whose BLAS is not `ready` stays out of the TLAS, or it traces last frame's lattice. The TLAS resize `device_wait_idle` (#1390) is defence behind the
  both-slots fence wait (`/audit-concurrency` Dim 1) — verify one of the two survives.
- **One BLAS geometry and storage path (#7496, 4471e8522)**: static, skinned and terrain-patch builds and refits describe
  geometry through `predicates::triangle_geometry` and create BLAS plus backing buffer through
  `unsafe fn create_blas_storage` (which frees the buffer when AS creation fails; on success the caller owns both and destroys
  the AS before its buffer). The `'static` on the returned geometry is sound only while every union field it fills stays
  value-typed (device addresses, enums) — a host pointer or slice added there is UB with no compiler warning, and the
  fn's doc comment is now the only place that says so. `blas_triangle_geometry_preserves_the_device_layout`
  (`acceleration/tests/blas_static_tests.rs`) pins the layout and the five call sites.
- **Depth-capture format (#3570)**: `depth_capture_record_copy` / `depth_capture_finish_readback` (`context/depth_capture.rs`)
  consult the live depth format; D16 devices refuse rather than misdecode as f32.
- **Radiance cache (RCG, 65abea8bd; `vulkan/radiance_cache.rs`, `shaders/radiance_cache_{update,resolve}.comp`,
  `shaders/include/radiance_cache.glsl`)** records only under `--rt-test-lod-telemetry` and only with this frame's TLAS
  written (`record_radiance_cache`, `context/dispatch_skin_and_cluster.rs`; 925f3ac9e, c1c27b971), so the CI validation
  lane never runs it. The update pass traces real paths (3212c17c1) and the resolve pass folds each sample into a capped running average and
  evicts stale entries, one invocation per entry (35ad5fa2d; CPU reference `radiance_cache::resolve_entry`). One voxel
  owns a slot per frame: the update claims the entry's `pad1` with its key by `atomicCompSwap` and resolve releases it
  (#8100 f38c59782, `the_radiance_cache_update_claims_a_slot_and_resolve_releases_it`). The COMPUTE flags on set 1 are
  checked against the update shader's SPIR-V (#8102 89ebde6cb,
  `scene_layout_is_compute_visible_where_the_cache_update_pass_binds_it`). Guard
  against regression (dbb7d35cf): the buffer is zero-filled and given its header at creation (`initialize_buffer`) and
  `write_header` is recorded before the update dispatch, because every shader masks its slot with `cacheEntryCount` and
  `robust_buffer_access` is off (`the_header_is_written_before_anything_reads_it`); the size covers the 32 B std430 offset
  of `entries[]` (`the_buffer_covers_the_header_and_every_entry`); `TRANSFER_SRC` usage for the telemetry copy; the
  shared set-2 layout is FRAGMENT | COMPUTE visible; both `validate_set_layout` errors go through `try_or_cleanup!`. Both
  tests are source / arithmetic checks. c1c27b971 reports a validation-clean Cornell capture with the flag on; no completed
  GPU-assisted run over the shaders' indexing is recorded. Both shader copies of `RadianceCacheEntry` are the 64 B
  `CACHE_ENTRY_STRIDE` (ea7aee07e, `radiance_cache_entry_glsl_is_the_host_stride`). The
  telemetry readback keeps each slot's 8 bytes apart (`telemetry_slot_offset`, #7871 cd6d248ce,
  `each_frame_slot_reads_back_its_own_telemetry`), so a harvest after its own fence never reads the other slot's in-flight
  copy. Its barriers are `/audit-concurrency` Dim 2.
- `VK_KHR_ray_query` is enabled and feature-gated before any ray-query use.
- **Compute layout hygiene**: images used as storage-write + sampled-read stay in `GENERAL`; `initialize_layouts`
  transitions every mip / FIF slot once; caustic / volumetric-inject CLEAR-before-COMPUTE (a missing clear is
  persistent ghost accumulation); `vol.dispatch()` gated on `VOLUMETRIC_OUTPUT_CONSUMED` (read the const, don't
  assume). **Volumetric far-plane lockstep (#3611)**: `VolumetricsConfig::DEFAULT`, `DEFAULT_GRID_FAR_METERS`
  (derived) and the literal `VOLUME_FAR` (`shader_constants_data.rs`) agree —
  `volume_far_shader_constant_agrees_with_the_volumetrics_config_default` pins it.
- **SPIR-V reflection** (`vulkan/reflect.rs`, `scene_buffer/scene_descriptor_reflection_tests.rs`) is the one
  binding-drift check visible to `cargo test`; prefer it to eyeballing descriptor writes.

### 6. GPU Struct Layout Soundness (`GpuMaterial` and siblings)
Paths: `crates/renderer/src/vulkan/{material.rs,material_tests.rs}`, `crates/renderer/src/vulkan/scene_buffer/`, `crates/renderer/shaders/include/bindings.glsl`
First step: `cargo test -p byroredux-renderer gpu_material gpu_instance gpu_camera`

- **Sizes are pinned by tests named for the size** (`gpu_material_size_is_448_bytes` — `GpuMaterial` is 448 B;
  `gpu_instance_is_160_bytes_std430_compatible`, `gpu_camera_is_384_bytes`, `gpu_light_is_64_bytes`,
  `gpu_terrain_tile_is_240_bytes`, spread across `scene_buffer/`). A test-name-vs-asserted-size
  mismatch or a stale number in prose means the GPU reads wrong bytes. Guards that police the prose:
  `bindings_glsl_states_the_real_struct_size`, `the_pin_test_bindings_glsl_names_actually_exists` and
  `gpu_material_size_claims` (scans `crates`, `byroredux`, `tools`, `docs/engine`, `.claude/commands`, top-level
  docs for stale sizes) in `material_tests.rs` — run them after editing any audit skill that states a size.
- **Per-field offsets**: `gpu_material_field_offsets_match_shader_contract` (#806) — the size pin cannot see a
  within-vec4 reorder. Adding a field without updating it is a regression; the other half is
  `gpu_material_glsl_field_names_pinned`.
- All fields are flat scalar `f32`/`u32`, no `[f32; 3]`, and (since #3909) no explicit padding: `NoUninit` (Dim 2)
  enforces that at the dedup hash. New scalars must be zero in `GpuMaterial::default()` so default materials dedup
  to slot 0.
- **Intern cap (#797)**: `MaterialTable::intern` caps at `MAX_MATERIALS` (`scene_buffer/constants.rs`) and
  returns id `0` with a one-shot warn; `upload_materials` `debug_assert`s and clamps with `.min(MAX_MATERIALS)` —
  keep both in lockstep.
- **Partial UBO uploads must cover every byte the shader reads** (#6836, 41fbddee1): composite's `upload_params` writes only
  `composite_upload_ranges(aperture_count)` — the aperture-array prefix plus the always-written tail from `view_proj` to
  the end of the struct (`precipitation_motion` since #7566, ef47c5c20) — and
  `the_composite_upload_reaches_every_byte_the_shader_reads` applies those ranges to a sentinel-filled struct for every
  count. A field inserted between the aperture array and `view_proj` falls in neither range: stale GPU data, not a
  layout-size failure.
- `GpuInstance.material_id` indexes the SSBO with NO GPU bounds check — the CPU must guarantee in-range (CRITICAL).
- `ui.vert` MaterialBuffer read offsets stay in lockstep with `bindings.glsl`'s `GpuMaterial` / `gpu_instance.glsl`'s `GpuInstance`
  (`triangle.frag` `#include`s it; #785 was a stale-hunk regression). Standing lockstep rule: `GpuInstance` in
  `bindings.glsl` plus its standalone shader copies change together.

### 7. GPU-Fed Data & Shader Loop Bounds
Paths: `crates/renderer/shaders/{triangle.frag,radiance_cache_update.comp,include/bindings.glsl,include/path_walk.glsl}`, `crates/renderer/src/{shader_constants.rs,shader_constants_data.rs}`, `crates/renderer/src/texture_registry/{mod,descriptors}.rs`, `byroredux/src/material_translate/`, `byroredux/src/app_frame.rs`, `crates/core/src/ecs/resources/skin_slot_pool.rs`
First step: `cargo test -p byroredux-renderer shader_constants && cargo test -p byroredux bone_palette_overflow`

- **RT glass loop bound**: the unbounded-recursion guard is `MAX_REFRACT_PASSTHRUS` (`= 2 + 2 * MAX_RAY_QUALITY_TIER`,
  emitted into the generated `shader_constants.glsl`); `triangle.frag`'s passthrough loop is bounded by
  `int(MAX_REFRACT_PASSTHRUS)` and exits early at the adaptive `refractPassthruBudget` (2/4/6/8 by quality tier).
  Pinned by `triangle_frag_scales_glass_interface_depth_with_honest_ray_cost` (`shader_constants.rs`). Frisvad's
  orthonormal basis (`include/math_common.glsl`) replaces the degenerate `cross(N, up)` near vertical (#820).
  `GLASS_RAY_BUDGET` is now the tier-3 ceiling for telemetry, **not** a runaway cap (`glass_ray_limit` stays in
  the GPU ABI for comparison only), so an unenforced budget at a call site is not a hang risk.
- **GI path loop**: the bounded walk is `shaders/include/path_walk.glsl`, shared by `triangle.frag` and the radiance
  cache's update pass, looping to `int(MAX_PATH_SEGMENTS)` (generated from `shader_constants_data.rs`).
- **NaN/Inf reaching the GPU**: `translate_material` seeds `f32::NAN` into `Material.metalness`/`roughness`;
  `Material::resolve_pbr` (`/audit-ecs` Dim 8) is the only place that clamps them. Every renderer-bound `Material`
  producer must run `resolve_pbr()` or build already-finite values. Collision translate
  (`crates/nif/src/import/collision/mod.rs`) half-extents/radii and emitter rate/lifespan/size
  (`extract_emitter_params` → `apply_emitter_params`) must be finite and bounded at the extract boundary.
  Volumetric raw V-buffer history: non-finite guard + finite-fp16 clamp on the injection store since #4782 (17e17de5e)
  and on the integrate store since #5957 (d65fd3bfd; composite / bloom carry no `isnan` guard of their own).
- **Bone palette overflow**: `SkinSlotPool` warns once (`overflow_warned`, count in `overflow_attempt_count`) and
  excess entities fall back to bind pose rather than over-indexing; tests in
  `byroredux/src/render/bone_palette_overflow_tests.rs`.
- **First-sight `bind_inverses` requeue (#3569/#3991)**: `app_frame.rs` rolls back pose commits and requeues
  pending uploads when `!ctx.skin.state_submitted || ctx.skin.bind_inverse_upload_failed` (the 17 skinning and morph fields moved into `SkinningState`, `ctx.skin`, #6697 0ae4da4ee). `skin.state_submitted` is the
  SUBMIT-time latch (set only after `queue_submit` returns `Ok`); reading the record-time `skin.dispatch_ran`
  instead loses palettes on the three tail `Err` sites of `draw_frame`. Verify the check and latch resets survive.
- **Bindless first-level table (#6629, f754eee28)**: `textureFirstLevel[handle]` (set 0 binding 2, a per-FIF host-visible
  `u32[max_textures]`, built and written in `texture_registry/descriptors.rs` since #7916) is read by `residentLod()` (`include/bindings.glsl`) with no GPU bounds
  check, like `material_id`: the CPU keeps `handle < max_textures` (the registration reject) and `write_mapped_at` bounds-checks
  the byte range. The slot's level is written in the same call as its descriptor (immediate and replay paths) so a frame never
  pairs a view with another image's level; the binding has no `UPDATE_AFTER_BIND`, so it is written before a set is first bound
  (`new` and `recreate_descriptor_sets`). The table is pushed into `partial` before use and drained in teardown. Guards:
  `first_level_table_matches_every_set0_bindless_consumer`, `bindless_flags_and_pool_sizes_cover_every_binding`
  (`texture_registry_bindless_tests.rs`).
- **Global-pool offsets read on the GPU (#7562, ce468e9e6)**: a streamed mesh's offset lies past the end of the bound
  global vertex / index buffers until the deferred rebuild. Every reader of a pool offset gates on
  `MeshRegistry::is_geometry_resident` (terrain-patch dispatch and its patch BLAS, ground-cover cells, model tier,
  sampling bench); `every_global_pool_offset_reader_here_gates_on_residency` (`vulkan/terrain_patch.rs`) scans three of
  those sites, so a new offset reader needs its own gate.
- Starfield content is walkable (Cydonia): do not dismiss spawn/animation safety with "no SF content exercises this".

### 8. Sandboxed Mod Runtime — Trust Boundary (`crates/mod-runtime`)
Paths: `crates/mod-runtime/src/`, `crates/sdk/src/{identity,service}.rs`, `byroredux/src/extensions/`, workspace `Cargo.toml` (`wasmtime`)
First step: `cargo tree -p byroredux-mod-runtime | grep -i wasi` (must print nothing) and `grep -c 'require_' crates/mod-runtime/src/runtime/capabilities.rs`

`crates/mod-runtime` (wasmtime component-model host, no `unsafe`) is wired into the engine: `byroredux/src/extensions/`
(~11.7k LOC with tests, `unsafe`-free) is reached from `main.rs` (`load_requested_extensions`, `queue_session_event`) and
`app_events.rs` (`shutdown_extension_host`, `extension_ui_menu_sync`). Audit it as a live path.

- **Absence, not promise**: the crate doc says no WASI is linked; `wasmtime` (declared and locked `51.0.1`, 2c67d2e88) is declared with
  `default-features = false, features = [anyhow, component-model, cranelift, runtime, std]`. A `wasi` feature pulled
  in transitively turns the claim false (the `wasi` / `wasip2` entries in `Cargo.lock` are *mio* / *getrandom*
  wasm-target deps — the First-step `cargo tree -p` is the check, not a lockfile grep).
- **Capability gating**: authority types live in `crates/sdk/src/identity.rs` (`CapabilitySet`, `CapabilityId`;
  `Principal` stays in `crates/mod-runtime/src/identity.rs`); the 28 `*_CAPABILITY` constants are in
  `crates/sdk/src/service.rs`. Gating is centralised in `crates/mod-runtime/src/runtime/capabilities.rs` (`require_*`
  guards) and used from `runtime/host/*.rs`; registration-time checks (`grants.contains(...)` for script functions,
  console, settings, events) live in `byroredux/src/extensions/{install,dispatch}.rs`. **No test enumerates host
  functions against capabilities**, so enumerate the `impl <wit>::Host for HostState` fns and confirm each reaches a
  `require_*` before acting (or is documented capability-free), and that a missing grant is an `Err`, never a no-op
  (a swallowed denial looks like success to the guest and to the log reader).
- Every `*_CAPABILITY` constant has a real call site: `/audit-tooling` (the reverse direction of the check above).
- **Per-instance isolation**: each `ModInstance` has its own principal and store; no `static`, shared `Arc` or global
  buffer lets one instance observe or affect another (matters with several mods hosted side by side).
- **Resource limits**: `SandboxConfig::validate()` (`limits.rs`) rejects absurd limits (`MAX_SANE_LIMIT`,
  `MAX_WASM_STACK_BYTES_CEILING`, `MAX_FUEL_PER_ENTRY`); fuel exhaustion yields a `FaultInfo` / terminal
  `InstanceStatus`, not a hang; guest-controlled buffers are capped (`max_log_entries` / `max_log_message_bytes` /
  `max_log_bytes`, command and console-output budgets) with distinct `FaultKind`s. `SandboxRuntime::new` pins the
  wide-arithmetic and relaxed-SIMD proposals off (wasmtime 49 flipped the first on; the second lowers per CPU), and each
  entry sets `Store::set_hostcall_fuel(config.hostcall_fuel())` so a WIT `String` / list arg cannot make the host lift the
  default 128 MiB before the size checks run (0781077b8, `runtime/sandbox.rs`). Since #5718 (0f2658642) the budget is the
  larger of `MAX_HOSTCALL_LIFT_BYTES` (`limits.rs`, ~2 MiB: `set-result-string-array` at the SDK caps) and
  `max_log_message_bytes + 1024`; the log-cap-only sizing trapped a legitimate mod, pinned by
  `the_store_carries_the_derived_hostcall_budget_not_wasmtimes_default`. Fuel also charges `memory.fill` / `copy` /
  `init` per byte since wasmtime 48, pinned by `memory_fill_is_charged_per_byte_and_quarantines` (9046b5ac5).
- **Deferred queues**: the custom-event and world-write limits are counted per package, and a batch that would overflow
  its own queue is dropped whole while the component stays active (an invalid batch still quarantines; #7633, c09ab0695,
  `one_packages_full_queues_leave_another_package_room`). A setting write needs both the register and the write-own
  grants (#7635, 2873dbf84). One cap is host-wide by design: a save holds at most `MAX_PERSISTED_EXTENSION_ROWS` live
  plus retained rows over all packages, so a batch that adds a row past it is dropped whole, not quarantined
  (`check_saved_row_room`, #7745 dc2d2e757; retained rows also count against the principal's budget). A host-wide cap
  where one package's traffic quarantines another is the regression.
- **Lifecycle**: a fault in one `LifecyclePhase` cannot leave the instance usable; `shutdown` is idempotent; a
  trapping guest is quarantined, not retried in a loop.
- **Untrusted bytes at compile time**: `SandboxRuntime::compile` takes arbitrary bytes bounded by
  `max_component_bytes`; a malformed component is `SandboxError`, never a panic. The extension world is versioned with `wit/host.wit`'s package (`EXTENSION_WORLD_VERSION`, 0.2.0 since #6938, eb99ff9c6, which widened inventory `biped-slots` to all 64 bits instead of dropping Starfield's `BO64` layer); a manifest asking for an older world is refused before its component is compiled, and a WIT edit without a version bump is the regression.
- **Guest entry vs ECS guards / host `Mutex`**: `/audit-concurrency` Dim 3.

## Procedure

1. Census (`Scale of the surface`); note new unsafe files since the last report. The `cargo test -p byroredux …`
   first steps (Dims 3, 7) need rustc ≥ 1.97 (wasmtime 51's MSRV, 2c67d2e88; the repo pins 1.100.0, 3c9949ec9) through the rustup cargo — `docs/contributing.md`
   § Toolchain note.
2. Dims 1–2 first (live FFI, UB); then leaks/drop order (3), unsafe sweep (4), Vulkan spec (5), GPU layout (6), GPU-fed
   data (7), mod-runtime (8).
3. Dedup against open/closed issues (`_audit-common` Deduplication) — most items are regression guards; report an
   intact guard as PASS, not a NEW finding.
4. Save to `docs/audits/AUDIT_SAFETY_<TODAY>.md` (see `_audit-common` Report Finalization).
