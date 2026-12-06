# Dependencies

The workspace root [`Cargo.toml`](../../Cargo.toml) holds shared dependency
versions. Individual manifests declare the dependencies each crate uses and
carry any crate-specific version requirements. CI builds with the toolchain
pinned in [`rust-toolchain.toml`](../../rust-toolchain.toml).

## External Dependencies

Versions are the requirements in the workspace or crate manifests. "Used by"
lists direct consumers, with build-script and test-only dependencies marked
as `(build)` and `(dev)`.

| Crate              | Version  | Used by                                       | Purpose                                                       |
|--------------------|----------|-----------------------------------------------|---------------------------------------------------------------|
| **Vulkan / GPU**   |          |                                               |                                                               |
| ash                | 0.38     | renderer, fsr3-sys (dev), byro-launcher, byroredux (dev) | Raw Vulkan bindings |
| ash-window         | 0.13     | renderer                                      | Surface creation from window handles                          |
| gpu-allocator      | 0.28 (`vulkan`) | renderer                               | Vulkan memory allocation (shared `SharedAllocator`)           |
| rspirv             | 0.12     | renderer                                      | SPIR-V reflection — cross-check descriptor layouts vs shader declarations (#427) |
| **Windowing**      |          |                                               |                                                               |
| winit              | 0.30     | platform, debug-ui, byro-launcher, byroredux  | Cross-platform windowing |
| eframe             | 0.36 (`glow`) | byro-launcher                                 | OpenGL-backed launcher UI |
| rfd                | 0.17.1   | byro-launcher                                 | Launcher file and folder pickers |
| raw-window-handle  | 0.6      | platform, renderer                            | Platform-agnostic window handle traits                        |
| **Math**           |          |                                               |                                                               |
| glam               | 0.33 (`mint`) | core, save (dev), physics, audio              | Linear algebra (Vec, Mat, Quat) — the same glam rapier and kira use, so their `Vec3`/`Quat` are ours |
| nalgebra           | 0.35     | nif                                           | SVD for degenerate NIF rotation repair (rapier pulls the same copy) |
| **Physics**        |          |                                               |                                                               |
| rapier3d           | 0.36     | physics                                       | Rigid-body / collision sim — BVH broad phase, multibody ragdolls, kinematic character controller (M28.5) |
| **Sandboxed mods** |          |                                               |                                                               |
| wasmtime           | 49.0.2 (minimal Component Model + Cranelift features) | mod-runtime | Isolated WebAssembly Component compilation, linking, resource limits, and fuel interruption |
| wat                | 1        | mod-runtime (dev), byroredux (dev)            | Assemble readable Component Model test fixtures |
| **Audio**          |          |                                               |                                                               |
| kira               | 0.12 (defaults off) | audio                                         | 3D spatial audio — SpatialScene, reverb, streaming (M44) |
| symphonia          | 0.6 (defaults off) | audio                                         | Streaming audio decoder API |
| **Video**          |          |                                               |                                                               |
| mercs2_bink        | =0.1.0   | video                                         | In-process Bink 1 video and audio decoding |
| **Parallelism**    |          |                                               |                                                               |
| rayon              | 1        | core (parallel-scheduler), physics, xwma (dev), byroredux | Parallel system dispatch (M27) + draw-command sort |
| **Strings**        |          |                                               |                                                               |
| string-interner    | 0.20     | core                                          | O(1) string equality via interning                           |
| **Identity**       |          |                                               |                                                               |
| uuid               | 1 (`v5`, `serde`) | core, plugin                         | Plugin identity (`v5` content hashing)                       |
| semver             | 1 (`serde`) | plugin, sdk, mod-runtime, byroredux (dev)     | Plugin version constraints |
| **Serialization**  |          |                                               |                                                               |
| serde              | 1 (`derive`) | core (inspect), boot-request, game-detect, plugin, sdk, settings-io, save, physics, scripting (save), terrain-height, debug-protocol, debug-server, byro-texture-upscale, byroredux | Save data, manifests, debug wire, and profile serialization |
| serde_json         | 1        | core (inspect), plugin, sdk (dev), save, scripting, debug-protocol, debug-server, byro-dbg, byro-texture-upscale, byroredux | Save payloads, JSON protocol, and upscale provenance reports |
| toml               | 0.9      | boot-request, game-detect, plugin, settings-io, byro-texture-upscale | Plugin, game-profile, and texture-set manifests |
| toml_edit          | 0.25     | game-detect                                   | Format-preserving edits of user profile files |
| clap               | 4.6 (`derive`) | byro-texture-upscale                    | Offline texture-workbench CLI                                 |
| crc32fast          | 1        | save                                          | Save-container payload checksum                               |
| **Compression**    |          |                                               |                                                               |
| flate2             | 1        | bsa, plugin (dev), ui                         | Zlib decompression for BSA + BA2 + ESM records |
| lz4_flex           | 0.14     | bsa                                           | LZ4 frame (BSA v105) + LZ4 block (BA2 v3 / Starfield) decompression |
| **Image**          |          |                                               |                                                               |
| image              | 0.25     | spt (dev), renderer, terrain-height (dev), byro-texture-upscale, byroredux (dev) | Image I/O plus BC1/BC2/BC3 DDS decode for the upscale workbench; the renderer adds the `exr` feature for the one OpenEXR writer (`write_linear_exr`, M51 PTR-OUT-001: 32-bit-float RGB, deterministic, bit-exact round trip — M51 V5) |
| half               | 2        | renderer                                      | IEEE binary16 decode of the RGBA16F linear-capture readback (M-LIGHT RLT-REF-007); already in the graph through `image`'s `exr` feature |
| tempfile           | 3        | boot-request (dev), game-detect (dev), plugin (dev), settings-io (dev), video (dev), byro-launcher (dev), byro-texture-upscale, byroredux (dev) | Isolated external-upscaler files and profile-loader fixtures |
| walkdir            | 2.5      | byro-texture-upscale                          | Recursive loose-texture source indexing                       |
| rustc-hash         | 2        | core, physics, renderer, scripting, byroredux | Fast non-cryptographic maps and sets on hot paths |
| rustfft            | 6        | terrain-height                                | 2D FFT for Frankot–Chellappa normal-map integration (#6195); already in the lock via Ruffle's `realfft` |
| twox-hash          | 2 (`xxhash64` only) | byroredux                          | Content hash keying the on-disk terrain height-map cache (#6195); already in the lock via `lz4_flex` |
| **Profiling**      |          |                                               |                                                               |
| tracing            | 0.1      | byroredux                                     | Wall-clock span ladder for the cell-load critical path (#886) |
| tracing-subscriber | 0.3      | byroredux (tracing-tracy)                     | `fmt` + `env-filter` span output |
| tracing-tracy      | 0.12     | byroredux (`tracing-tracy` feature, opt-in)   | Pipe spans into a Tracy capture session                       |
| dhat               | 0.3      | nif (dhat-heap), byroredux (dhat-heap)        | Heap-allocation regression gate for NIF-PERF / #408 pins (#1247) |
| sysinfo            | 0.39 (defaults off) | byroredux, byro-texture-upscale                | Host CPU/RAM sampling plus offline texture-workbench disk-space preflight |
| nvml-wrapper       | 0.13     | byroredux                                     | NVIDIA GPU telemetry |
| **Debug UI**       |          |                                               |                                                               |
| egui               | 0.36     | renderer, debug-ui, native-ui, byro-launcher  | CPU-side immediate-mode UI for the embedded overlay (Phase 4) and the launcher |
| egui-winit         | 0.36     | debug-ui                                      | winit event → egui input bridge                               |
| egui-ash-renderer  | 0.13 (`gpu-allocator`) | renderer                          | GPU pipeline for tessellated egui primitives; shares `SharedAllocator` |
| ratatui            | 0.30     | byro-dbg                                       | Terminal UI for `byro-dbg --tui` (Phase 3)                    |
| crossterm          | 0.29     | byro-dbg                                       | Terminal backend for ratatui                                  |
| **C++ interop**    |          |                                               |                                                               |
| cxx                | 1        | cxx-bridge                                     | Type-safe C++ FFI                                            |
| cxx-build          | 1        | cxx-bridge (build)                            | C++ compilation for the cxx bridge                            |
| cc                 | 1        | fsr3-sys (build), xwma (build)                | FidelityFX SDK and xWMA bridge compilation |
| sha2               | 0.10     | xwma (build, dev)                             | FFmpeg source digest verification |
| libc               | 0.2      | xwma (dev)                                    | Native types for xWMA tests |
| **Parsing**        |          |                                               |                                                               |
| logos              | 0.16     | papyrus                                        | Lexer derive for the Papyrus tokenizer (M30)                  |
| bitflags           | 2        | papyrus                                        | Bitflag types in the Papyrus AST                              |
| async-channel      | 2        | ui                                             | Host/player coordination around the Ruffle render worker       |
| url                | 2        | ui                                             | URL handling for Ruffle content                               |
| quick-xml          | 0.41     | byroredux                                     | XML parsing |
| syn                | 2 (`full`, `visit`) | byroredux (dev)                               | Syntax-tree checks for schedule access declarations |
| **Logging**        |          |                                               |                                                               |
| log                | 0.4      | core, game-detect, bsa, plugin, nif, hkx, menuxml, settings-io, save, physics, renderer, platform, scripting, sfmaterial, ui, audio, video, debug-server, byro-launcher, byroredux | Logging facade |
| env_logger         | 0.11     | bsa (dev), plugin (dev), nif (dev), menuxml (dev), byro-launcher, byroredux | Stderr log output |
| **Errors**         |          |                                               |                                                               |
| anyhow             | 1        | plugin, renderer, platform, ui, byro-texture-upscale, byroredux | Context-rich error handling |
| thiserror          | 2        | core, boot-request, game-detect, plugin, sdk, hkx, menuxml, save, renderer, pex, mod-runtime, bgsm, sfmaterial, facegen, video, byroredux | Error type derives |

### Ruffle and its render host

`byroredux-ui` declares the Ruffle packages `ruffle_core`, `ruffle_render_wgpu`,
`ruffle_video_software`, and `swf` at git revision `2edfd97d…` (nightly-2026-10-10).
The workspace patches `ruffle_core`, `ruffle_common`, and `ruffle_macros` to
the vendored copies in `third_party/ruffle`.
The UI crate also declares `wgpu` 30 and uses `futures` 0.3 to drive device
creation. Ruffle's `flash-lso` pins exact versions of `thiserror`, `enumset`, and
`nom`.

### Notable version notes (carried from the root `Cargo.toml` comments)

- **glam stays at 0.33**, not 0.34: 0.33 is what rapier 0.36 (via glamx
  0.3) and kira 0.12 are built on, which is what lets their math types be
  the engine's own. Move it together with them.
- **rapier3d 0.36** replaced the multi-SAP broad phase whose `sap_axis.rs`
  panic killed exploding-ragdoll sessions (#5488) with a BVH broad phase
  that also serves scene queries. See [Physics](physics.md).
- **kira defaults off**: since 0.12 the format features are Symphonia's 1:1
  (a container needs its codec feature too), and 0.12.2's defaults add
  `cpal-realtime-dbus`, which links libdbus on Linux. The explicit set is
  kira 0.10's default set.
- **sysinfo defaults off** with per-consumer features (0.31 moved each API
  area behind a feature).
- **egui 0.36** debug-asserts that a `TexturesDelta` is drained before it
  drops, so every path that discards an unrendered egui frame clears it
  explicitly (egui pass, `submit_egui_frame`, renderer teardown, the pause
  menu's mid-frame quit).
- **gpu-allocator 0.28** is the version `egui-ash-renderer` 0.13 pins, so the
  graph holds one allocator copy.

## Internal Crate Dependencies

These are direct dependencies on workspace packages. Each column follows the
corresponding manifest section, including target-specific entries. `(optional)`
marks dependencies declared with `optional = true`. A dash denotes an empty
section.

| Crate | Runtime | Build | Development |
|---|---|---|---|
| byroredux-core | — | — | — |
| byroredux-bsa | — | — | — |
| byroredux-bgsm | — | — | byroredux-bsa |
| byroredux-sfmaterial | — | — | byroredux-bsa |
| byroredux-facegen | — | — | byroredux-bsa |
| byroredux-menuxml | — | — | byroredux-bsa |
| byroredux-terrain-height | — | — | byroredux-bsa, byroredux-menuxml |
| byroredux-hkx | — | — | byroredux-bsa, byroredux-plugin |
| byroredux-papyrus | — | — | — |
| byroredux-bink2 | — | — | — |
| byroredux-binkaudio | — | — | byroredux-bink2 |
| byroredux-xwma | — | — | byroredux-bsa |
| byroredux-cxx-bridge | — | — | — |
| byroredux-debug-protocol | — | — | — |
| byroredux-platform | — | — | — |
| byroredux-fsr3-sys | — | — | — |
| byroredux-save | byroredux-core | — | — |
| byroredux-sdk | byroredux-core | — | — |
| byroredux-boot-request | byroredux-core | — | — |
| byroredux-settings-io | byroredux-core | — | — |
| byroredux-nif | byroredux-core, byroredux-hkx | — | byroredux-bsa |
| byroredux-spt | byroredux-core, byroredux-nif | — | byroredux-bsa, byroredux-menuxml, byroredux-plugin |
| byroredux-plugin | byroredux-bsa, byroredux-core, byroredux-sdk | — | byroredux-spt |
| byroredux-game-detect | byroredux-bsa, byroredux-core, byroredux-plugin | — | — |
| byroredux-physics | byroredux-core | — | — |
| byroredux-audio | byroredux-core, byroredux-xwma | — | byroredux-bsa, byroredux-plugin |
| byroredux-video | byroredux-bink2, byroredux-binkaudio, byroredux-core | — | — |
| byroredux-pex | byroredux-papyrus | — | byroredux-bsa |
| byroredux-mod-runtime | byroredux-sdk | — | — |
| byroredux-scripting | byroredux-core, byroredux-hkx, byroredux-papyrus, byroredux-pex, byroredux-plugin, byroredux-save (optional), byroredux-sdk | — | byroredux-bsa |
| byroredux-ui | byroredux-bsa | — | byroredux-plugin |
| byroredux-renderer | byroredux-core, byroredux-fsr3-sys | byroredux-core | — |
| byroredux-debug-server | byroredux-core, byroredux-debug-protocol, byroredux-papyrus, byroredux-scripting | — | — |
| byroredux-debug-ui | byroredux-core, byroredux-native-ui, byroredux-sdk | — | — |
| byroredux-native-ui | byroredux-core | — | — |
| byroredux | byro-texture-upscale, byroredux-audio, byroredux-bgsm, byroredux-boot-request, byroredux-bsa, byroredux-core, byroredux-cxx-bridge, byroredux-debug-server (optional), byroredux-debug-ui, byroredux-facegen, byroredux-game-detect, byroredux-hkx, byroredux-menuxml, byroredux-mod-runtime, byroredux-native-ui, byroredux-nif, byroredux-pex, byroredux-physics, byroredux-platform, byroredux-plugin, byroredux-renderer, byroredux-save, byroredux-scripting, byroredux-sdk, byroredux-settings-io, byroredux-sfmaterial, byroredux-spt, byroredux-terrain-height, byroredux-ui, byroredux-video | — | byroredux-papyrus, byroredux-scripting, byroredux-sfmaterial, byroredux-spt |
| byro-dbg | byroredux-debug-protocol | — | — |
| byro-launcher | byroredux-boot-request, byroredux-core, byroredux-game-detect, byroredux-settings-io | — | — |
| byro-detect | byroredux-game-detect | — | — |
| byro-texture-upscale | byroredux-bsa, byroredux-core | — | — |

`byroredux-spt` (SpeedTree) depends on `byroredux-nif` so its importer emits
the same `Imported*` scene types the cell loader spawns through one canonical
path. `byroredux-scripting` depends on `byroredux-plugin` for the
`Condition` / `ConditionList` types (M47.1), and on `byroredux-pex` plus
`byroredux-papyrus` for compiled-script recognition and lowering — no cycle,
since plugin parses ESM bytes and knows nothing about runtime state.

The integration tests in `crates/nif/tests/parse_real_nifs.rs` (and the
shared helper `crates/nif/tests/common/mod.rs`) add a **dev**-dependency on
`byroredux-bsa` so a single test binary can walk both BSA and BA2 archives
through a unified `MeshArchive` enum (`MeshArchive::Bsa` / `MeshArchive::Ba2`,
defined in `common/mod.rs`) without introducing a runtime dependency. Several
leaf parser crates (`bgsm`, `sfmaterial`, `facegen`, `spt`) do the same for
their corpus-parse regression tests.

## Dependency Philosophy

- **Minimal.** No frameworks. Single-purpose focused crates.
- **Workspace-managed.** Versions live in one place; no per-crate version
  drift. Adding a new crate means one entry in the root `Cargo.toml` and
  one `{ workspace = true }` reference. Some dependencies carry a version
  requirement in the consuming manifest, including Ruffle in `ui` and
  `mercs2_bink` in `video`.
- **Mostly no duplicates.** Each capability is generally covered by exactly
  one crate (one math library, one log facade, one allocator, one `image`
  series). Since rapier 0.32 moved to glam, nalgebra is only the NIF SVD
  helper's (and rapier's own internal SIMD/multibody code's) — one copy.
- **Leaf crates first.** `byroredux-core`, `byroredux-bsa`, `byroredux-bgsm`,
  `byroredux-sfmaterial`, `byroredux-facegen`, `byroredux-hkx`,
  `byroredux-papyrus`, `byroredux-cxx-bridge`, `byroredux-fsr3-sys`,
  `byroredux-platform`, and `byroredux-debug-protocol` have no runtime engine
  dependencies. They're testable in isolation and would be the first
  candidates for extracting into separate workspaces if the project ever
  splits.
- **Parallelism is opt-in and structured.** `rayon` powers the M27 stage-based
  parallel system scheduler (`core`'s default `parallel-scheduler` feature)
  and the parallel draw-command sort, not free-floating `std::thread` fan-out.
- **Don't pull in async runtimes.** No `tokio` or `async-std`. The one
  `futures` dependency is confined to `byroredux-ui` (wgpu device creation
  for Ruffle); engine concurrency is rayon + Vulkan command-buffer
  parallelism + per-frame double-buffering, not an async runtime.

## Build-time deps

Beyond `cxx-build`, the renderer carries a `build.rs` that does two things:

1. **Shader↔Rust constant codegen** (#1038 / TD4-003…020) — generates the
   GLSL header `shaders/include/shader_constants.glsl` from the single source
   of truth `src/shader_constants_data.rs` (Rust → GLSL; the `.glsl` file is
   the only output written) so the `struct GpuInstance` / flag / material-kind
   values can't silently drift between GLSL and Rust.
2. The renderer's GLSL shaders are still pre-compiled to SPIR-V with
   `glslangValidator` and embedded with `include_bytes!`. The build script
   does **not** run `glslangValidator` automatically — recompiling shaders is
   a manual step (see [README](../../README.md) for the command). This keeps
   the build dependency surface small and avoids requiring the Vulkan SDK on
   `PATH` for crate consumers. SPIR-V reflection (`rspirv`) cross-checks the
   compiled shaders' descriptor layouts against the Rust declarations at
   runtime (#427).

## Build profile tuning

The root `Cargo.toml` overrides the default debug profile (Bevy / Macroquad
pattern, Phases 12 + 16):

```toml
[profile.dev]
opt-level = 1                      # whole-workspace inlining in debug

[profile.dev.package.rapier3d]   opt-level = 3
[profile.dev.package.parry3d]    opt-level = 3   # rapier transitive
[profile.dev.package.nalgebra]   opt-level = 3
[profile.dev.package.glam]       opt-level = 3
```

Diagnosis (debug-UI Metrics panel, Sleeping Giant Inn, 3211 ECS entities):
`physics_sync_system` measured **414 ms/frame** with the math crates at
`opt-level = 0`, and `build_render_data`'s pre-draw phase was pinned at a
deterministic ~47.4 ms. Lifting the math crates (and `glam`, which sits on
the hot transform path) to `opt-level = 3` while keeping the rest of the
workspace at `1` retains full debug symbols without regressing physics.
`--release` builds are unaffected.
