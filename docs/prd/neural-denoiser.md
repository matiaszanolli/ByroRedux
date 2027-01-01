# Neural Denoiser — Product Requirements

**Status**: ACTIVE (2026-12-29). The revision history is in §12. This
document states the M54 promise: a small learned spatial filter that replaces
the SVGF à-trous stage for indirect lighting, the data it is trained on, how
it runs on Vulkan without a vendor SDK, and how it is measured. The owner's
decisions are recorded in §10; nothing below is built yet. Statements about
how an external specification, paper, library or tool behaves cite external
sources; a claim that could not be verified is marked **Phase 0: verify**
instead of being stated as fact.

**Tracking**: #8023 (parent). Phases: #8015 (0), #8024 (1), #8025 (2),
#8026 (3), #8027 (4). Phase 0's verify items are filed under #8015: #8016
(NDN-INF-006), #8017 (NDN-INF-005), #8018 (NDN-MEAS-010), #8019
(NDN-MEAS-006), #8020 (NDN-DATA-014), #8021 (NDN-NET-010, NDN-MEAS-007,
NDN-MEAS-011) and #8022 (NDN-DATA-010, blocked).

**Scope**: The promise is that, on hardware that supports it, the spatial
half of the indirect-lighting denoiser can be a small neural network (about
1–2 MB of weights, per the
[ROADMAP M54 row](../../ROADMAP.md#tier-8--visual-fidelity-stretch-post-tier-4-horizon))
that matches or beats the current à-trous filter's image quality against a
converged target image (§3.2) at no more than 70 % of its GPU time, runs as an
engine-owned Vulkan compute pass with no proprietary SDK, and falls back to
the à-trous filter everywhere else. In scope: the inference pass, the
weights file and its provenance, the training-data capture, the offline
training tool, the ground-truth target, the evaluation harness and the
interaction with SVGF temporal accumulation, TAA and FSR 3.1. Out of scope:
denoising the direct-shadow signal, replacing SVGF temporal accumulation,
replacing TAA or FSR, any hosted training or telemetry service, and any
per-game network.

**Related**: this document states the *promise*; the designs below own the
*how*. No design owns the neural pass yet; Phase 0 writes it.

| Mechanism | Owning design |
|---|---|
| SVGF temporal + à-trous denoiser it plugs into | [Vulkan Renderer § SVGF](../engine/renderer.md#svgf-temporal-denoiser), [Shader Pipeline](../engine/shader-pipeline.md#per-frame-submission-order) |
| A/B captures, determinism, convergence frames | [Renderer Evaluation](../engine/renderer-evaluation.md) |
| Temporal reconstruction contract, reference laboratory | [Physical Lighting Backbone](../engine/physical-lighting-backbone.md#runtime-contract) |
| TAA clamp and RT seed trade-offs the input noise depends on | [Shadow Pipeline Trade-offs](../engine/shadow-pipeline-tradeoffs.md) |
| FSR 3.1 frame graph and temporal-history rules | [FSR 3.1 Integration Plan](../engine/fsr3-upscaler-integration-plan.md#15-temporal-history-rules) |
| Screen-sized VRAM ledger | [Memory Budget](../engine/memory-budget.md#svgf-indirect-lighting-denoiser) |
| Converged path-traced reference and interactive PT mode (M51) | [Path Tracing Reference Mode — PRD](path-tracing-reference-mode.md) (progressive reference, PTR-OUT-001 to PTR-OUT-003, PTR-RT-003, PTR-VAL-005) |
| GI estimator changes the training depends on (M-LIGHT) | [Reference-Quality Lighting — PRD](reference-lighting.md) (its RLT-NG-004 leaves the spatial filter to M54) |
| Radiance cache, which changes the noise the network is trained on | [Radiance Cache and GI Coverage — PRD](radiance-cache-gi-coverage.md) |
| Neural pass, weights format, capture format, training tool | none yet — Phase 0 writes `docs/engine/neural-denoiser.md` |

Normative terms **MUST**, **SHOULD** and **MAY** have their RFC 2119
meanings, as in the related designs. Requirement IDs use the `NDN-` prefix.

---

## 1. Product thesis

The renderer is RT-first ([ROADMAP keep list](../../ROADMAP.md#the-keep-list--what-not-to-change-despite-temptation)).
Its indirect lighting is one stochastic sample per pixel, made watchable by
SVGF: a temporal accumulation pass and a hand-tuned, edge-stopping à-trous
wavelet filter (Schied et al. 2017). Hand-tuned edge stopping is a known
ceiling. Its kernel was already cut from five levels to three because the
wide kernel spread correlated GI error into wall-sized stains (the
`ATROUS_ITERATIONS` note in `crates/renderer/src/vulkan/svgf.rs`). Learned
reconstruction from the same per-pixel features is the published
alternative: Chaitanya et al. 2017 reconstruct low-sample global
illumination from the noisy image plus auxiliary channels such as depth and
normals, and Işık et al. 2021 report matching or outperforming offline
denoisers in the 2–8 samples-per-pixel range and interactive rates at 1080p.
Their author-hosted full text was checked for NDN-NET-010. Figure 1 reports
97 ms at 1024 × 1024 for their method and 435 ms for the Munkberg and
Hasselgren comparison, while the optimized implementation reports 52.74 ms
for 4 spp at 1920 × 1024 on an RTX 2080 Ti. Kernel-prediction networks (Bako et al.
2017, Fan et al. 2021) predict the weights of a filter instead of the pixel,
which suits a stage that must stay a drop-in replacement (§3.4). §11 has the
sources.

M54 is for two audiences. A player on supported hardware gets cleaner
indirect light for less GPU time in the default raster mode. A user of
M51's interactive PT mode, which feeds the existing SVGF chain
(PTR-RT-003 in [the M51 PRD](path-tracing-reference-mode.md)),
gets a better image for the same samples per frame; at that scale the
network is a quality multiplier, not a speed-up (ROADMAP M54 row). M51's
progressive reference runs no denoiser and is not an M54 consumer; it is
M54's ground truth (§3.2).

The engine will **not** ship a vendor denoiser, will **not** depend on a
proprietary compute runtime, will **not** collect anyone's frames, and will
**not** train or ship one network per game. The corollary that shapes every
requirement below: **the network is a drop-in replacement for one stage,
measured against the stage it replaces.** It takes the inputs the à-trous
filter takes today, writes the image the à-trous filter writes today, is
scored against the same target image in the same run, and the à-trous filter
stays as the fallback and the control.

---

## 2. Terminology

| Term | Meaning |
|---|---|
| **SVGF temporal** | `svgf_temporal.comp`: motion-vector reprojection and accumulation of the 1-spp indirect, plus the luminance moments. Kept by M54. |
| **À-trous stage** | `svgf_atrous.comp`, dispatched `ATROUS_ITERATIONS` times after SVGF temporal; the stage M54 replaces. The code's name; this document does not coin another. |
| **Neural stage** | The M54 compute pass that replaces the à-trous stage: same inputs, same output image. |
| **Spatial stage** | Whichever of the à-trous stage or the neural stage is active on a frame. |
| **Spatial-stage time** | GPU time of the spatial stage alone, excluding SVGF temporal and the nested direct-shadow filter (NDN-MEAS-001). |
| **Feature buffers** | The per-pixel guides the spatial stage reads: the SVGF temporal output and moments, the octahedral normal, depth, mesh id and albedo (the à-trous bindings in `svgf_atrous.comp`). |
| **Weights file** | One binary file holding the network's parameters, a format version, the network topology identifier and a provenance manifest (NDN-NET). |
| **Provenance manifest** | The list, inside or beside the weights file, of every training scene with its source and licence, the training-tool revision and the training seed. |
| **Training pair** | One captured frame of feature buffers plus the matching target image, at the same render extent and camera. |
| **Target image** | What a training pair and an evaluation score against: converged, albedo-demodulated indirect light for the same frame from one tier of §3.2. Deliberately not called "reference image", which the sibling PRD reserves for the progressive reference's output (R1's source). |
| **Progressive reference**, **interactive PT mode**, **spp**, **relMSE** | As defined in [Path Tracing Reference Mode § Terminology](path-tracing-reference-mode.md#2-terminology); used here with those meanings and not redefined. |
| **Raster mode** | The shipped hybrid renderer, as defined in [Reference-Quality Lighting § Terminology](reference-lighting.md#2-terminology). |
| **Ray quality tier** | The adaptive GI / reflection budget tier 0–3 chosen at runtime by `AdaptiveRayBudget` (`crates/renderer/src/vulkan/scene_buffer/ray_budget.rs`), pinned with `--rt-test-ray-quality-tier` (`byroredux/src/cli_args.rs`). It changes the noise the spatial stage receives. |
| **Bench scene** | The Cornell scene plus every wave-1 (§7.1) scene of [ROADMAP's reference bench table](../../ROADMAP.md#how-to-run-a-bench). |
| **Redistributable scene** | A scene whose every input is in this repository and authored for it (the base Cornell box in `byroredux/src/cornell.rs`, procedurally generated scenes). Its captures may be redistributed and may train shipped weights. A Cornell variant that loads a game asset, such as the glass dragon (`byroredux/src/cornell/glass_dragon.rs`), is a local scene. |
| **Local scene** | A scene built from the user's installed game data. Captures of it stay on the user's machine. |
| **Cooperative matrix** | Subgroup-scoped matrix types and multiply-accumulate operations exposed by `VK_KHR_cooperative_matrix` / `SPV_KHR_cooperative_matrix` / `GLSL_KHR_cooperative_matrix` (§11). |

---

## 3. Core model

### 3.1 Pipeline stages and their state

The neural stage touches the stages below. The inventory is the state at
HEAD on 2026-12-12; it goes stale on the first M54 commit and is replaced by
the owning design's stage table once Phase 0 writes it.

| # | Stage | M54 disposition | Today |
|---|---|---|---|
| 1 | G-buffer feature attachments | Read only | `crates/renderer/src/vulkan/gbuffer.rs`: normal `R16G16_SNORM` (octahedral), motion `R16G16_SFLOAT`, mesh id `R32_UINT`, albedo-demodulated raw indirect and albedo `B10G11R11_UFLOAT_PACK32`. |
| 2 | SVGF temporal | Kept, unchanged | `svgf_temporal.comp`: reprojection with mesh-id and normal rejection, α schedule, moments (μ₁, μ₂, history age) in `RGBA16F` (`svgf.rs` module doc); colour history in `R16G16B16A16_SFLOAT` (`INDIRECT_HIST_FORMAT`), `B10G11R11_UFLOAT_PACK32` until commits `3bb9f9f60` and `d5e77e983` of 2026-12-11. Those commits claim to fix the parked-camera darkening ([#8014](https://github.com/matiaszanolli/ByroRedux/issues/8014), still open); nobody has measured the result, `svgf_temporal.comp.spv` was not regenerated (`scripts/check-shader-artifacts.sh` reports drift on `main`), and `svgf_atrous.comp` still declares its output `outColor` as `r11f_g11f_b10f` while the `atrous_color` images behind it use `INDIRECT_HIST_FORMAT`. |
| 3 | À-trous stage | Replaced where supported; stays as fallback and control | `svgf.rs` `ATROUS_ITERATIONS = 3` (strides 1, 2, 4, 5×5 B3 kernel); `svgf_atrous.comp` weights normal, depth, albedo, variance-keyed luminance and mesh-id match (Schied 2017 §4.3). |
| 4 | À-trous A/B toggle | Kept as the control | `DBG_DISABLE_ATROUS = 0x4000` (`crates/renderer/src/shader_constants_data.rs`) turns each iteration into a copy; `r.dbg` (`RenderDebugFlagsCommand`, `byroredux/src/commands/world_info.rs`) sets it live. `DBG_DISABLE_SVGF = 0x20` also turns the stage into a copy (`svgf_atrous.comp`). |
| 5 | Composite input | Unchanged binding | Composite samples `SvgfPipeline::indirect_view`, the final à-trous ping-pong slot (`svgf.rs`). |
| 6 | Direct-shadow filter | Out of scope | `shadow_filter.comp`, its own à-trous chain, dispatched inside the SVGF timer bracket (`record_svgf_pass`, `crates/renderer/src/vulkan/context/post_passes.rs`). |
| 7 | TAA / FSR 3.1 | Unchanged consumers | Default upscaler is FSR 3.1 Quality (`UpscalerMode::default`, `crates/renderer/src/vulkan/upscaling.rs`); SVGF is built at the render extent (`create_svgf_and_restir` call in `crates/renderer/src/vulkan/context/init.rs`). |
| 8 | GPU timing | Gains a bracket | One `Svgf` bracket covers temporal, three à-trous dispatches and the nested shadow filter (`crates/renderer/src/vulkan/gpu_timers.rs`, `record_svgf_pass`); no bracket isolates the à-trous stage. The `bench:` line prints it as `gpu_svgf=` (`BENCH_GPU_KEYS`, `byroredux/src/main.rs`). The shadow filter also has its own nested bracket, printed as `gpu_shadow_filter=` (same array, #5959), so `gpu_svgf − gpu_shadow_filter` is temporal plus à-trous today. |
| 9 | Device features | Gains an optional extension | `shaderFloat16` is enabled when supported (`shader_float16_supported`, `crates/renderer/src/vulkan/device.rs`); no cooperative-matrix extension is requested anywhere in `crates/renderer/src`; the instance targets Vulkan 1.3 (`crates/renderer/src/vulkan/instance.rs`). The pinned `ash` 0.38.0+1.3.281 (`Cargo.lock`) exposes `ash::khr::cooperative_matrix`. `vulkanMemoryModel` is not enabled (no reference in `crates/renderer/src`). |
| 10 | Quality harness | Reused | `byroredux/tests/image_metrics/mod.rs` (`compare`, `compare_linear`: SSIM, max, p95/p99, outlier %); `byroredux/tests/upscaler_quality.rs` scores candidates against a same-run reference on four moving camera paths, Cornell only, game content report-only. Both metrics take 8-bit `RgbImage`s, so they score presented PNGs, not floating-point captures. `--linear-capture` writes composite's scene-linear image as a 32-bit float OpenEXR, optionally averaged over N frames (`byroredux/src/linear_capture.rs`). |
| 11 | Ray quality tier | Pinned in every capture and bench | `AdaptiveRayBudget` (`ray_budget.rs`) moves the tier at runtime from main-lighting GPU time; `--rt-test-ray-quality-tier 0..=3` (`cli_args.rs`) pins it. |
| 12 | Radiance cache | Upstream of the network's input | The GI path queries it (`radianceCacheQuery`, `triangle.frag`); its state and plan are in the [radiance cache PRD](radiance-cache-gi-coverage.md). |
| 13 | Software Vulkan devices | Not selected in production | `is_hardware_render_device` (`device.rs`) rejects `PHYSICAL_DEVICE_TYPE_CPU` devices. The opt-in `BYRO_ALLOW_CPU_VULKAN_DEVICE` (#4596) admits them for the lavapipe boot of the `vulkan-validation` CI job (`.github/workflows/ci.yml`), which runs the engine for five frames; llvmpipe lists `VK_KHR_cooperative_matrix` (NDN-INF-005). |

### 3.2 Reference tiers

The ground truth the network learns and is scored against (the target
image) comes from one of three tiers. Every training pair and every score
names its tier.

| Tier | Name | Source | Use | Reported as |
|---|---|---|---|---|
| **R0** | Same-estimator average | A 32-bit float average of N frames of the indirect light entering SVGF temporal, at a parked pose, taken outside the SVGF history. Today: `--render-debug-mode indirect_only --linear-capture <file>.exr --linear-capture-frames N`. The view writes `indirectLight` through `viewIndirectOnly` at `RGBA16F` and composite returns it unmodified, which matches SVGF temporal's `raw_indirect` input only on the pixels NDN-DATA-014 and [design §15](../engine/neural-denoiser.md#15-r0-coverage-ndn-data-014) call valid: the opaque lit tail and zero-clear background. Alpha-blended draws, early-return glass/effect/no-lighting/fire/window materials, water and particle billboards are excluded by `r0_valid`; R0 uses zero projection jitter (TAA/FSR jitter off) and a pinhole camera (aperture 0). | Bring-up and Phase 1–2 training. It averages the current estimator, so it scores variance removal, not bias. The SVGF history is never a target ([#8014](https://github.com/matiaszanolli/ByroRedux/issues/8014)). | `target=R0` plus N and the §15 `r0_valid` mask |
| **R1** | M51's progressive reference (Phase 2 exit) | The sibling PRD's progressive reference image (PTR-OUT-001: 32-bit float OpenEXR, scene-linear), its indirect split (PTR-VAL-003), demodulated by the reference's first-non-specular-vertex albedo (PTR-OUT-003). Not available at HEAD on 2026-12-12: no path-tracing mode or `render.reference` command exists in `byroredux/src` or `crates/renderer/src`, and the sibling PRD is still PROPOSED. Becomes available at that PRD's Phase 2 exit (trusted reference), on the Cornell scenes first. | Shipped weights and the M54 exit (Q5). | `target=R1` plus the reference manifest's spp and SHA-256 (PTR-OUT-002) |
| **R2** | External baseline | An offline denoiser run on the same capture, e.g. Intel Open Image Denoise (Apache-2.0, §11). | A comparison column only; never a training target. | `baseline=R2:<tool>` |

### 3.3 Data classes

| Class | May be checked in | May train shipped weights | May leave the machine |
|---|---|---|---|
| Redistributable scene capture | Manifest and hashes only (NDN-DATA-007) | Yes, unless scored by A4 (NDN-DATA-013) | Yes |
| Local scene capture | No | No (Q1) | No |
| Locally trained weights | No | — | No |
| Shipped weights | Yes | — | Yes |

### 3.4 Candidate topology families

The cited papers are not all stateless filters, and the stage M54 builds is
stateless (NDN-NG-001, NDN-TMP-002). Each family below lists the temporal
parts of its source that the design drops.

| Family | Source | What the network outputs | Temporal parts of the source (dropped here) | Cost the source reports |
|---|---|---|---|---|
| Direct prediction | Chaitanya 2017, recurrent denoising autoencoder | The filtered pixel | Recurrent connections carry state between frames | 54.9 ms for a 720p frame on an NVIDIA Pascal Titan X (CUDA, cuDNN). Its Fig. 1 lists 10.3 ms at 720p for an à-trous wavelet filter, about 5 times less; the figure names no hardware for that number. |
| Affinity of features | Işık 2021 | Learned feature vectors define pairwise affinities used to form three iteratively applied dilated spatial kernels; the network does not directly output a full kernel | Learned recursive per-pixel accumulation of noisy radiance and intermediate embeddings, then a feature-affinity temporal kernel over the warped prior denoised output. Both temporal parts are outside this stateless stage | Figure 1: 8 spp, 1024 × 1024, 97 ms / 27.2 dB for their method versus 435 ms / 26.6 dB for Munkberg and Hasselgren 2020, PyTorch on RTX 2080 Ti. Optimized Table 1: 4 spp, 1920 × 1024, 13 × 13 spatial and temporal kernels, 52.74 ms total on RTX 2080 Ti. The abstract reports 2–8 spp and interactive rates at 1080p, but Table 1 is not a 1920 × 1080 timing. |
| Kernel prediction | Bako 2017; Fan 2021 | The weights of a filter applied to the noisy image. Bako normalizes predicted neighborhood weights with softmax, making them non-negative and summing to one. Fan predicts one single-channel importance map per kernel; a fixed unfolding turns each pixel's k × k neighbourhood into a softmax-normalised kernel. | Bako demonstrates single-image denoising and describes animation handling as non-trivial future work. Fan's pipeline accumulates temporally before the network, outside it; SVGF temporal does that here. | Fan, Table 3, 1280 × 720 on an NVIDIA RTX 2080 Ti: 6.58 ms (3-layer), 12.89 ms (6-layer), 27.86 ms for the full kernel-prediction baseline it compares against. |

Kernel prediction is the first family to try, for these reasons:

- **No invented values.** With non-negative weights that sum to one, which
  Fan's Eq. 3 gets from a softmax and NDN-NET-009 requires, each output is a
  weighted average of input pixels, so it cannot produce a value outside its
  neighbourhood's range. That answers the inventing half of §6 row 1 for this
  family; erasing detail is still measured (NDN-MEAS-008).
- **Bypass and pass-through come cheap.** A variant that predicts only per-pixel
  or per-iteration edge-stopping parameters (the σ constants) and lets the
  existing à-trous dispatch apply them reuses that stage's copy rules for
  NDN-PASS-011 and NDN-PASS-012. This variant is not published as such
  (**Phase 0: verify** that it is expressive enough). A full kernel-prediction
  pass needs the same rules written for its own shader.
- **Temporal stability.** It is probably steadier than direct pixel prediction
  (**Phase 0: verify**; NDN-TMP-005 and NDN-TMP-007 measure it).
- **Cost.** Fan reports 6.58 ms for its 3-layer network at 1280 × 720 on an
  RTX 2080 Ti, roughly half the denoising time of the kernel-prediction
  networks it compares against at 1 sample per pixel, and 55.00 ms for the
  recurrent autoencoder on a Titan X (Table 3). These are other GPUs and
  other software, so they are background. Whether a network fits NDN-G-002
  on this GPU is what NDN-MEAS-010 measured; the fit check is
  [design §5](../engine/neural-denoiser.md#5-fit-check-ndn-meas-007).

---

## 4. Goals and non-goals

### 4.1 Goals

- **NDN-G-001 — Quality parity.** On every gated acceptance scenario (§7.2
  A4, and A9 once it exists) and every camera path in it, the neural
  stage's output has no higher relMSE against the same target image than
  the à-trous stage's (NDN-MEAS-008; NDN-MEAS-013 for the final image), and
  the presented frame scores at least the à-trous stage's linear SSIM and no
  worse a p99 error against the presented target (NDN-MEAS-003). Each
  comparison allows the tolerance of NDN-MEAS-012, so measurement noise
  cannot decide a pass. Game content (A5) is report-only here; whether it
  gates the default switch is Q6.
- **NDN-G-002 — Runtime.** On the development GPU at the default render
  extent, neural spatial-stage time is at most 70 % of à-trous spatial-stage
  time on every bench scene (§2) (the ROADMAP "30 % runtime" target, as read
  in Q4). NDN-MEAS-011 restates the budget in milliseconds and operations
  per pixel once the à-trous time is published; the 70 % ratio stays the
  headline.
- **NDN-G-003 — No proprietary dependency.** The engine build and runtime
  link no vendor denoiser, ML runtime or compute SDK for M54; the neural
  stage is GLSL compiled with the existing shader toolchain.
- **NDN-G-004 — Clean fallback.** Every device that runs today's renderer
  still renders, with the à-trous stage, when the neural stage is
  unavailable.
- **NDN-G-005 — Shippable weights.** One weights file of at most 2 MiB ships
  with the engine, with a provenance manifest every entry of which is
  redistributable (Q1).
- **NDN-G-006 — Path-tracing multiplier.** With M51's interactive PT mode
  (its Phase 5) at its stated spp per frame, where the neural stage
  replaces à-trous as it does in raster mode (PTR-RT-003), the neural
  stage lowers the mode's relMSE
  against the progressive reference (PTR-VAL-005) below the à-trous stage's
  on the scenes of the sibling PRD's interactive-mode scenario (its A10).

### 4.2 Non-goals

- **NDN-NG-001.** Replacing SVGF temporal accumulation or making the network
  recurrent. The ROADMAP M54 row scopes the network to the SVGF *spatial*
  filter, and the FSR plan keeps SVGF as the sole temporal denoiser of the
  indirect signal ([§1.5](../engine/fsr3-upscaler-integration-plan.md#15-temporal-history-rules)).
- **NDN-NG-002.** Denoising direct shadows. `shadow_filter.comp` stays; the
  M54 row names indirect lighting only.
- **NDN-NG-003.** Replacing TAA or FSR 3.1 with a learned upscaler. DLSS is
  in the ROADMAP parking lot as M37.6; a learned upscaler is not M54.
- **NDN-NG-004.** Using NVIDIA NRD or Intel Open Image Denoise as the
  runtime. NRD is distributed under the NVIDIA RTX SDKs License, which is
  not an open-source licence (§11); the M54 row rules out proprietary SDK
  dependencies. OIDN is Apache-2.0, but its GPU devices are SYCL, CUDA, HIP
  and Metal, with no Vulkan compute device (§11), so it cannot run inside the
  Vulkan frame without a second compute runtime.
- **NDN-NG-005.** Hosted training, frame upload or telemetry. ROADMAP's
  anti-scope excludes hosted services and telemetry
  ([anti-scope](../../ROADMAP.md#what-we-are-not-doing-anti-scope)).
- **NDN-NG-006.** Per-game networks or a game identifier as a network input.
  Per-game behaviour stops at the translation boundary (CLAUDE.md,
  Architecture Invariants; R5).
- **NDN-NG-007.** Training at runtime inside the engine process. Training is
  an offline tool (NDN-DATA-006).

---

## 5. Requirements by area

### 5.1 The pass (`NDN-PASS`)

- **NDN-PASS-001.** The neural stage MUST read only the feature buffers the
  à-trous stage reads today and MUST write the image composite samples
  through `SvgfPipeline::indirect_view`. Today `indirect_view` returns the
  final à-trous ping-pong slot (`svgf.rs`, at HEAD on 2026-12-12).
- **NDN-PASS-002.** The neural stage SHOULD add no G-buffer attachment; a
  feature channel it does add MUST be listed in the owning design with its
  ablation score on the §7.2 A4 scenario.
- **NDN-PASS-003.** The neural stage MUST run at the render extent, in the
  position the à-trous stage occupies: after SVGF temporal, before
  composite, ahead of TAA or FSR (the
  [FSR target frame graph](../engine/fsr3-upscaler-integration-plan.md#12-target-frame-graph)).
- **NDN-PASS-004.** A console command `r.denoiser [atrous|neural]` MUST read
  and switch the spatial stage at runtime, following the `r.shadowfilter`
  pattern (`ShadowFilterCommand`, `byroredux/src/commands/world_info.rs`),
  and MUST report `unavailable` with the reason when the neural stage could
  not be created.
- **NDN-PASS-005.** `DBG_DISABLE_ATROUS` MUST change only the à-trous
  stage (its iterations become copies) and leave neural-stage output
  unchanged; a separate debug bit MAY turn the neural stage into a copy for
  the same A/B.
- **NDN-PASS-006.** The engine MUST log, once at startup, which spatial
  stage is active and, when it is the à-trous stage, which of NDN-INF-003's
  conditions selected it.
- **NDN-PASS-007.** A neural-stage creation or dispatch failure MUST latch
  to the à-trous stage for the rest of the session, as the SVGF and TAA
  failure latches do today (`svgf_failed`, declared in
  `crates/renderer/src/vulkan/context/mod.rs`, set in
  `build_and_upload_instances.rs`); the latched state MUST be what
  `r.denoiser` reports.
- **NDN-PASS-008.** The neural stage's screen-sized images MUST be added to
  the SVGF ledger (`SVGF_BYTES_PER_PIXEL`, `svgf.rs`) and to
  [Memory Budget § SVGF](../engine/memory-budget.md#svgf-indirect-lighting-denoiser)
  in the commit that allocates them.
- **NDN-PASS-009.** On the frame a neural-stage failure latches, composite
  MUST sample an image the à-trous stage wrote that frame, never a stale or
  unwritten neural output (split from NDN-PASS-007, rev 2).
- **NDN-PASS-010.** A launch flag `--denoiser atrous|neural` MUST select the
  spatial stage, so a headless capture or bench run can choose it without the
  console. Today no such flag exists.
- **NDN-PASS-011.** Under `DBG_DISABLE_SVGF` the neural stage MUST copy its
  input, as the à-trous stage does, so the SVGF bypass that
  [RLT-REF-018](reference-lighting.md) requires stays a bypass.
- **NDN-PASS-012.** The neural stage MUST copy every pixel the à-trous stage
  copies: background, and surfaces without stable history
  (`meshIdHasStableHistory`, `svgf_atrous.comp`).

- **NDN-PASS-013.** The neural stage MUST use the mesh id only as a
  same-mesh-as-neighbour mask and for the stable-history test of the centre
  pixel, as `svgf_atrous.comp` does with `stableMeshIdsMatch` and
  `meshIdHasStableHistory`, and MUST NOT feed the raw `R32_UINT` id to the
  network. A feature channel that would is subject to NDN-PASS-002's ablation
  rule.

### 5.2 Inference backend (`NDN-INF`)

- **NDN-INF-001.** The neural stage MUST be GLSL compute compiled by
  `glslangValidator` to committed SPIR-V like every other shader, and MUST
  pass `scripts/check-shader-artifacts.sh`.
- **NDN-INF-002.** On devices that expose `VK_KHR_cooperative_matrix` with
  the feature `cooperativeMatrix` and a supported FP16 (M, N, K) shape the
  network can use, the neural stage MUST use cooperative-matrix operations
  for its matrix multiplies. The supported shapes are enumerated per device
  with `vkGetPhysicalDeviceCooperativeMatrixPropertiesKHR` (§11). Today no
  cooperative-matrix extension is requested (`device.rs`, at HEAD on
  2026-12-12).
- **NDN-INF-003.** The à-trous stage MUST be selected when any of these
  holds: the extension or feature is absent; no supported shape matches the
  network; `shaderFloat16` or `vulkanMemoryModel` is unavailable; the physical
  device type is CPU; the weights file is missing or rejected (NDN-NET-003,
  NDN-NET-008); the user chose `atrous`. The fallback is the à-trous stage
  (Q3). The CPU condition is this revision's default for the opt-in lane of
  §3.1 row 13, where llvmpipe would otherwise select the neural stage. Letting
  that lane run it instead, for example to put the shader under the
  validation layers of the `vulkan-validation` job or to give goldens a
  deterministic software device, is a choice for the owner and would reopen
  this condition; §7.2 says what CI checks either way.
- **NDN-INF-004.** Whether or not `VK_KHR_cooperative_matrix` is present,
  device creation MUST NOT fail on its account and every existing feature
  MUST keep the enabled state it has today; the extension is optional, like the FidelityFX optional set
  (`FFX_OPTIONAL_EXTENSIONS`) in `device.rs`.
- **NDN-INF-005.** **Settled** ([design §14](../engine/neural-denoiser.md#14-cooperative-matrix-shape-table-ndn-inf-005),
  [dump table](../engine/neural-denoiser-device-shapes.tsv)): Phase 0 MUST
  settle the cooperative-matrix shapes with a checked-in table of
  `VkCooperativeMatrixPropertiesKHR` dumps per device class. The checked-in
  dumps (2026-12-29) record 11 shapes on the discrete RTX 4070 Ti (including
  16 × 16 × 16 FP16 with FP16 or FP32 accumulator, and 16 × 8 × 16 / 16 × 8 × 8
  FP16), no `VK_KHR_cooperative_matrix` extension on the integrated AMD RADV
  Raphael, and 4 shapes (all 8 × 8 × 8) on CPU llvmpipe. No `(M, N, K)` shape
  is shared between the discrete GPU and llvmpipe. The 2026-12-12 observation
  saw the same extension availability on driver 580.196.07.
- **NDN-INF-006.** **Settled** ([design §12](../engine/neural-denoiser.md#12-shader-toolchain-fixture-ndn-inf-006)):
  Phase 0 MUST settle the shader toolchain from a standalone fixture compiled
  outside the engine; the `GL_KHR_cooperative_matrix` fixture does not
  validate under the script's plain `-V` invocation (SPIR-V 1.0 declaring
  `SPV_KHR_vulkan_memory_model` is rejected by `spirv-val`), while
  `--target-env vulkan1.1` (SPIR-V 1.3), `vulkan1.2` (1.5) or `vulkan1.3`
  (1.6) validates. The engine's reflection is a stated gap: locked `rspirv`
  0.12 cannot parse `OpTypeCooperativeMatrixKHR`. Both pinned compiler
  versions, 16.2.0 and 16.4.0, give the same result and byte-identical SPIR-V
  per invocation.
- **NDN-INF-007.** For a fixed device, driver, weights file and input, two
  runs of the §7.2 A4 Cornell capture MUST produce neural-stage output that
  is byte-identical or differs by no more than the tolerance the owning
  design states from a measurement; the golden tests MUST use that
  tolerance.
- **NDN-INF-008.** On a device that can run the neural stage, device creation
  MUST enable `vulkanMemoryModel`, which a shader needs before it may declare the
  `VulkanMemoryModel` capability that cooperative matrices require (§11).

### 5.3 Network and weights (`NDN-NET`)

- **NDN-NET-001.** The shipped weights file MUST be at most 2 MiB (ROADMAP
  M54 row: "~1–2 MB weights").
- **NDN-NET-002.** Exactly one shipped weights file MUST serve every game;
  the network MUST take no game identifier or per-game constant as input
  (NDN-NG-006).
- **NDN-NET-003.** The weights file MUST carry a magic, a format version and
  a topology identifier, and the loader MUST reject a file whose version or
  topology does not match the compiled shader, with a log line naming both.
  Covered by new CPU tests `neural_weights_reject_version_mismatch` and
  `neural_weights_reject_topology_mismatch` in `byroredux-renderer`.
- **NDN-NET-004.** The weights file MUST carry a provenance manifest (§2)
  that lists every training scene with its data class (§3.3), its licence,
  the target tier used (§3.2), the training-tool commit and the seed.
- **NDN-NET-005.** A CPU test MUST fail if the shipped weights' provenance
  manifest names a scene whose data class is not "redistributable scene
  capture", or a scene A4 scores
  (NDN-DATA-013).
- **NDN-NET-006.** The engine MUST load a user-supplied weights file from a
  path given on the command line or in settings, validated by NDN-NET-003,
  and MUST report in `r.denoiser` which file is active and its manifest's
  training-scene count.
- **NDN-NET-007.** The network topology MUST be described in the owning
  design with its layer list, parameter count, input channels, family (§3.4),
  the published method it derives from, and which temporal parts of that
  method it drops (NDN-NG-001, NDN-TMP-002). The design scope of Phase 0
  includes the kernel-prediction family, and the design MUST say why each
  §3.4 family is chosen or rejected.
- **NDN-NET-008.** The loader MUST reject a file that is truncated, has the
  wrong length or parameter count for its topology, or holds a non-finite
  weight, with a log line naming which. Covered by new CPU tests
  `neural_weights_reject_malformed_*` in `byroredux-renderer`.

- **NDN-NET-009.** A topology that predicts filter weights MUST make them
  non-negative and sum to one per output pixel (for example with a softmax, as
  Fan 2021 does), so each output is a weighted average of input pixels. The
  owning design MUST name the test that checks it.
- **NDN-NET-010.** **Settled** ([design §3](../engine/neural-denoiser.md#3-the-papers-ndn-net-010)). The design MUST check the full text of Işık 2021 and Bako 2017 and correct §1 and §3.4 to match it. This is complete. Işık's Figure 1 is 1024 × 1024 with 8 spp and reports 97 ms / 27.2 dB versus 435 ms / 26.6 dB for Munkberg and Hasselgren; its optimized Table 1 separately reports 52.74 ms at 1920 × 1024 and 4 spp on an RTX 2080 Ti. Its temporal mechanisms are learned recursive accumulation of radiance and feature embeddings plus a feature-affinity temporal output kernel. Bako's kernel-prediction weights are softmax-normalized, non-negative and sum to one; the paper demonstrates single-image denoising and calls animated sequences non-trivial future work.

### 5.4 Training data and ground truth (`NDN-DATA`)

- **NDN-DATA-001.** The engine MUST provide a capture mode that writes, for
  one frame, every feature buffer the neural stage reads, the spatial
  stage's output and the target image, as linear floating-point files at
  the render extent, in the file format of PTR-OUT-001 (32-bit float
  OpenEXR). It MUST extend the existing linear capture and its writer
  (`crates/renderer/src/vulkan/context/linear_capture.rs`), not add a second
  one. Today `--linear-capture` writes composite's image only and
  `depth.dump` writes view-axis depth as PFM
  (`byroredux/src/commands/depth.rs`); normal, motion, mesh id, albedo,
  moments and the spatial stage's output have no export, at HEAD on
  2026-12-12. OIDN's training toolkit also reads OpenEXR (§11).
- **NDN-DATA-002.** Every capture MUST record the commit, render extent,
  bench mode, camera pose, frame index, SVGF history age, ray quality tier,
  upscaler, jitter setting, target tier, target frame count and scene
  identity, in the shape of
  `run-metadata.txt` and `manifest.tsv` from
  [Renderer Evaluation](../engine/renderer-evaluation.md#quick-start), the
  shape PTR-OUT-002 also extends.
- **NDN-DATA-003.** Captures MUST be deterministic under
  `--bench-mode renderer-static`: two captures of the same case MUST hash
  identically on the same device, or differ within NDN-INF-007's tolerance
  ([determinism contract](../engine/renderer-evaluation.md#determinism-contract)).
- **NDN-DATA-004.** A procedurally generated redistributable scene set
  MUST exist beside the Cornell scene, generated from engine-owned
  primitives and a seed, covering at least: thin geometry, high-contrast
  emitters, coloured inter-reflection, alpha-tested cut-outs and large flat
  walls (the Dugout Inn stain case named in `svgf.rs`). At least one scene
  of the set is held out of training (NDN-DATA-013).
- **NDN-DATA-005.** Captures of local scenes MUST be written only under a
  user-chosen directory and MUST NOT be written into the repository tree;
  engine and tool code MUST NOT transmit them anywhere (NDN-NG-005).
- **NDN-DATA-006.** Training MUST be an offline tool run by the user,
  outside the engine process, that reads captures and writes a weights file
  with its provenance manifest. Its framework is PyTorch, in a tool
  outside the cargo workspace (Q2).
- **NDN-DATA-007.** The training tool MUST reproduce a shipped weights file
  bit-exactly, or within a tolerance on the §7.2 relMSE that the owning
  design states from repeated runs, from captures regenerated from the
  manifest's engine commit, scene list and seed and the tool commit. Only the
  manifest and capture hashes are checked in: a pair is tens of megabytes of
  float channels uncompressed at 1280×720.
- **NDN-DATA-008.** Q1 is decided: shipped weights are not trained on
  captures of an installed Bethesda game. If Q1 is reopened for such captures,
  the owner's reading of each title's end-user licence agreement MUST be
  recorded in Q1 before any local-scene capture trains a weights file that
  ships; this document makes no claim about what that reading is.
- **NDN-DATA-009.** The target half of an R0 training pair MUST be the float
  average of §3.2, with its frame count recorded; it MUST NOT be read from the
  SVGF history.
- **NDN-DATA-010.** **Phase 0: verify** that R1's demodulation (indirect
  split ÷ first-non-specular-vertex albedo, PTR-OUT-003) and the G-buffer
  albedo the spatial stage demodulates by (`ALBEDO_FORMAT`, `gbuffer.rs`)
  are the same quantity on the A4 scene, so an R1 target and a neural-stage
  output are comparable. Settled by a capture of both on Cornell once the
  sibling PRD's Phase 1 lands; a weights file MUST NOT be trained on R1
  before it is settled.
- **NDN-DATA-011.** Every capture MUST be taken with
  `--rt-test-ray-quality-tier` pinned, so the adaptive budget cannot change
  the input noise between the two halves of a pair; the provenance
  manifest (NDN-NET-004) lists the pair count per tier.
- **NDN-DATA-012.** The input half of a training pair MUST be captured at the
  target's pose with the SVGF history age the manifest records
  (NDN-DATA-002), so a pair maps a partially accumulated input to the
  converged value (split from NDN-DATA-009, rev 3).
- **NDN-DATA-013.** A scene that A4 scores MUST NOT contribute a training pair
  to shipped weights. A4 scores the base Cornell box and at least one
  held-out procedural scene; training uses the rest of the set
  (NDN-DATA-004).
- **NDN-DATA-014.** **Settled** ([design §15](../engine/neural-denoiser.md#15-r0-coverage-ndn-data-014)): the R0 capture matches SVGF temporal's input on plain opaque lit pixels reaching `triangle.frag`'s lit tail and on zero-clear background, up to RGBA16F vs B10G11R11 precision. Pixels covered by alpha-blended draws (including tail alpha-blend, refractive glass `PreserveOpaque`, and other early-return materials), water, or particle billboards do not match and are excluded by the per-pixel `r0_valid` mask; pixels covered only by a converted `FogVolume` take their underlying surface's mask. R0 MUST be captured with zero projection jitter (pixel centres; raw-output mode forces TAA/FSR jitter off) and a pinhole camera (aperture 0, no DOF aperture jitter); paired input captures MUST use the same zero jitter and a frozen scene clock so edge pixels are valid, and R0 training and scoring MUST use only `r0_valid = 1` pixels.

- **NDN-DATA-015.** Training pairs MUST be captured at a spread of SVGF
  history ages, including frames right after a forced
  `signal_temporal_discontinuity`, because a parked camera yields mostly
  mature history and the network would learn little about disocclusion (age 0
  to a few frames), where the spatial stage does most of its work. The
  provenance manifest (NDN-NET-004) lists the pair count per age bucket, the
  buckets being stated in the owning design, beside the count per ray quality
  tier (NDN-DATA-011).
- **NDN-DATA-016.** The capture mode MUST be able to capture a frame a chosen
  number of frames after a forced temporal discontinuity. Today the `cut`
  bench camera path forces one at its cut frame (`app_step.rs`,
  `BENCH_CUT_RECOVERY_FRAMES`) and streaming events force others
  (`streaming_helpers.rs`), at HEAD on 2026-12-12; no console command or
  capture option forces one on demand.

### 5.5 Temporal and upscaler interaction (`NDN-TMP`)

- **NDN-TMP-001.** The neural stage MUST NOT feed SVGF temporal history.
  Today the à-trous output is a post-filter and the temporal history
  feedback is untouched (`svgf_atrous.comp` header comment, at HEAD on
  2026-12-12).
- **NDN-TMP-002.** The neural stage MUST be stateless across frames, so a
  camera cut, cell transition, resize or `signal_temporal_discontinuity`
  (`crates/renderer/src/vulkan/context/mod.rs`) needs no reset for it.
- **NDN-TMP-003.** Switching the spatial stage with `r.denoiser` MUST NOT
  call `signal_temporal_discontinuity` or reset SVGF, TAA or FSR history.
- **NDN-TMP-004.** Under the default FSR 3.1 Quality upscaler and under TAA,
  the §7.2 moving-path scenario MUST score no worse with the neural stage
  than with the à-trous stage, measured after the upscaler and within the
  tolerance of NDN-MEAS-012.
- **NDN-TMP-005.** On a parked camera under `renderer-static`, the mean
  absolute scene-linear delta between consecutive captured frames with the
  neural stage MUST NOT exceed the à-trous stage's by more than the
  tolerance of NDN-MEAS-012. The two frames come from two runs ending on
  consecutive frames: `--linear-capture-at 63,64` skips frame 64 because the
  first capture is still in flight (observed 2026-12-10).
- **NDN-TMP-006.** A change to any of these SHOULD re-run the §7.2 scores,
  because each changes the noise the network was trained on: TAA's `γ` or the
  RT seed scheme
  ([Shadow Pipeline Trade-offs](../engine/shadow-pipeline-tradeoffs.md#audit-hook)),
  the GI estimator (for instance the multi-bounce GI the
  [Reference-Quality Lighting PRD](reference-lighting.md) promises), the
  [radiance cache](radiance-cache-gi-coverage.md), `svgf_temporal.comp` or
  its history format, or the ray quality tiers.

- **NDN-TMP-007.** On each of the four camera paths `upscaler_quality.rs` uses,
  the neural stage's moving-camera instability (§8) MUST be no worse than the
  à-trous stage's by more than the tolerance of NDN-MEAS-012. It is computed
  from two scene-linear captures of consecutive frames of one path, taken as
  NDN-TMP-005 takes its pair, and from the motion and mesh-id buffers
  NDN-DATA-001 exports; the owning design chooses frames away from the `cut`
  path's cut frame.

### 5.6 Measurement (`NDN-MEAS`)

- **NDN-MEAS-001.** A GPU timer bracket MUST isolate spatial-stage time, and
  the `bench:` line MUST print it as its own `gpu_<key>=` token through
  `BENCH_GPU_KEYS` (`byroredux/src/main.rs`). Today `gpu_svgf` covers SVGF
  temporal, the à-trous stage and the shadow filter, and the nested
  `gpu_shadow_filter` isolates only the shadow filter, so no token isolates
  the spatial stage (§3.1 row 8, at HEAD on 2026-12-12).
- **NDN-MEAS-002.** The bench line or a log line MUST name the active
  spatial stage, so a bench row cannot be read without knowing which stage
  it timed.
- **NDN-MEAS-003.** A new ignored test `denoiser_quality` in `byroredux/tests/`
  MUST score the à-trous stage's and the neural stage's presented frames
  against the same presented target capture with `compare_linear`
  (`byroredux/tests/image_metrics/mod.rs`) on the four camera paths
  `upscaler_quality.rs` uses, and print the table.
- **NDN-MEAS-004.** `scripts/renderer-eval.sh` MUST add a neural-stage
  capture beside `cornell_f64_no_atrous.png` at the final frame count.
- **NDN-MEAS-005.** Runtime claims MUST follow ROADMAP's bench methodology:
  a same-machine control, a pinned camera (`--camera-pos` /
  `--camera-forward`, or the bench harness's frame-indexed path), an
  isolated `BYROREDUX_SETTINGS_PATH`, a pinned ray quality tier, and the
  same render extent for both stages
  ([How to run a bench](../../ROADMAP.md#how-to-run-a-bench)); a number
  added to the reference bench table MUST use that table's invocation shape.
- **NDN-MEAS-006.** **Settled** ([design §6](../engine/neural-denoiser.md#6-the-budget-ndn-meas-011)):
  the à-trous stage's cost was measured on all five bench scenes before the
  dedicated bracket exists, two ways on one `--bench-hold` run:
  `gpu_svgf − gpu_shadow_filter` (temporal plus à-trous, an upper bound) and
  the `gpu_svgf` difference between `r.dbg -0x4000` and `r.dbg +0x4000`
  (filter cost minus copy cost, a lower bound). Phase 0 MUST publish both as a
  row under [ROADMAP's bench methodology](../../ROADMAP.md#how-to-run-a-bench);
  both are published there (2026-12-12, `b58e9f687`), and the conservative
  70 %-of-lower-bound budgets are 0.162 / 0.173 / 0.168 / 0.158 / 0.120 ms for
  Cornell / Prospector / Whiterun / MedTek / Dugout Inn.
- **NDN-MEAS-007.** **Settled** ([design §5](../engine/neural-denoiser.md#5-fit-check-ndn-meas-007)): the timed KP-16 candidate misses Dugout Inn by 7 % warm and 17 % cold, while fitting the other four scenes. Smaller variants fit but have no quality evidence. Q4 was reopened on 2026-12-31 before Phase 1's capture infrastructure starts. A candidate topology MUST fit NDN-G-002's budget: NDN-MEAS-010's measured time per layer at the layer's width, times the layer count, plus any work that is not a matrix multiply, at the default render extent. Published timings (Chaitanya 2017, Fan 2021; §3.4) are background only, because they were measured with CUDA or on other GPUs. The 70 %-of-upper-bound measurement also misses Dugout Inn by 4 % in its best timed form.
- **NDN-MEAS-008.** `denoiser_quality` MUST also report, per stage, the
  relMSE (sibling PRD §2, with its ε recorded) of the floating-point
  spatial-stage output capture (NDN-DATA-001) against the target image, so
  M54 and M51 publish estimator error in one metric.
- **NDN-MEAS-009.** The presented target of NDN-MEAS-003 for frame F of a
  path MUST be the same scene held at that pose (`--bench-camera-hold-at F`),
  under the same upscaler, with the spatial stage off (`DBG_DISABLE_ATROUS`)
  and the history age at 255. That history is wrong while #8014 is open, so no
  presented score is valid until it is fixed (scene-linear scores use
  NDN-MEAS-013). R1 has no presented form;
  against R1 the metric is relMSE (NDN-MEAS-008).

- **NDN-MEAS-010.** **Settled** ([design §13](../engine/neural-denoiser.md#13-cooperative-matrix-layer-microbenchmark-ndn-meas-010)):
  the cost of cooperative-matrix inference was measured on the development
  GPU with a throwaway microbenchmark of a 3 × 3 convolution at FP16, run at
  the default render extent (853 × 480, and 1280 × 720) and reported in
  milliseconds with the layer's channel counts. It used NDN-INF-006's fixture
  toolchain (`--target-env vulkan1.2`), is not engine code and was not kept.
  It MUST publish its result before the capture mode (NDN-DATA-001) starts;
  the 16→16 through 128→128 and mixed-shape results are recorded in design
  §13 (published 2026-12-12).
- **NDN-MEAS-011.** Once NDN-MEAS-006 has published the à-trous spatial-stage
  time, the owning design MUST state NDN-G-002 in absolute terms as well: a
  time budget in milliseconds per bench scene at the default render extent on
  the development GPU, and an operations-per-pixel budget (multiply-accumulates
  per pixel, from NDN-MEAS-010's measured throughput) that the topology's layer
  list MUST fit inside.
- **NDN-MEAS-012.** The tolerance of NDN-G-001, NDN-TMP-004, NDN-TMP-005 and
  NDN-TMP-007 MUST be the run-to-run spread of the metric: the noise floor
  that [RLT-REF-006](reference-lighting.md) defines (the metric between two
  captures of one stage that differ only in `--rt-test-seed-offset`), measured
  from two seeds per stage and combined for the two stages by root sum square,
  as that PRD's §2 defines. `denoiser_quality` MUST measure it on every run
  and print it beside each score. The owning design MAY raise the seed count
  and MUST NOT lower it.
- **NDN-MEAS-013.** Scene-linear scores of the final image MUST NOT wait for
  #8014. For frame F held with `--bench-camera-hold-at F`, the target is the
  float average of N frames (`--linear-capture-frames N`, N recorded) of the
  same scene with `DBG_DISABLE_SVGF` set, taken at the same tap as the
  candidate's capture (`--linear-capture-tap`: the composite's pre-bloom image
  by default, or `post-taa` when TAA ran); the score is relMSE. `DBG_DISABLE_SVGF` bypasses
  SVGF temporal as well as the spatial stage (`svgf_temporal.comp` copies the
  current frame through when `params.z` is 2; `svgf_atrous.comp` copies it,
  at HEAD on 2026-12-12), so the average never touches the SVGF history.
  It does not cover the 8-bit presented frames of NDN-MEAS-003, because
  `image_metrics` has no float variant of `compare_linear` (it takes
  `RgbImage`s only), nor the FSR path, because the post-TAA tap exists only
  when TAA ran. Those scores stay NDN-MEAS-009's and wait for #8014.

---

## 6. Deliberate deviations and risks

M54 changes no original-engine behaviour the renderer reproduces; its
departures are from the renderer's current à-trous stage.

| # | Today (à-trous stage) | M54 behaviour | Becomes redundant | Risk and its requirement |
|---|---|---|---|---|
| 1 | Hand-tuned edge-stopping constants (`SIGMA_N`, `SIGMA_L`, `SIGMA_A`, `svgf_atrous.comp`) | Learned weights | Re-tuning the σ constants per artefact | Learned filters can invent or erase detail a fixed kernel cannot → scored against a reference, not against SVGF (NDN-G-001, NDN-MEAS-003) |
| 2 | Same image on every device | Neural on devices with cooperative matrices, à-trous elsewhere | — | Two looks across hardware; bug reports become device-dependent → active stage is logged and benched (NDN-PASS-006, NDN-MEAS-002) |
| 3 | No training data | Weights trained on procedural scenes | — | Domain gap: procedural scenes may not cover game content, and a network scored on its training scenes would hide it → held-out scenes (NDN-DATA-013), game-content scores (§7.2 A5, Q6) and local fine-tuning (Q1) |
| 4 | Filter tracks shader edits automatically | Weights trained against one noise distribution | — | A change to the GI estimator, TAA `γ` or seeds silently invalidates the training → NDN-TMP-006, provenance commit (NDN-NET-004) |
| 5 | R0 reference converges the current estimator | R1 needs M51 | — | Training on R0 bakes current bias into the target → R1 required for the exit (Q5, NDN-G-006) |
| 6 | No ML artefact in the repository | A binary weights file ships | — | Provenance and licence of training data → NDN-NET-004, NDN-NET-005, Q1 |
| 7 | Filter adapts to whatever noise arrives | Weights fitted to one GI estimator | — | The [radiance cache](radiance-cache-gi-coverage.md) is still being built and changes the indirect noise → NDN-TMP-006, Q7 |
| 8 | Three cheap 5×5 passes (`ATROUS_ITERATIONS = 3`) | A network | — | The budget may rule out every network that does better than à-trous: in its own Fig. 1 the recurrent autoencoder takes about 5 times as long as the à-trous filter (§3.4) → NDN-MEAS-010, NDN-MEAS-007, NDN-MEAS-011; if nothing fits, Q4 reopens and the owner decides |
| 9 | Stateless filter whose output TAA and FSR inherit | A stateless network | — | It can flicker in motion even where it is steady on a parked camera → NDN-TMP-005, NDN-TMP-007 |

---

## 7. Per-game scope and acceptance

### 7.1 Per-game scope

The neural stage is a renderer pass with no per-game code; every title
reaches it through the same G-buffer. Per-game scope is about where
acceptance is measured. What each title renders today is in
[ROADMAP's compatibility matrix](../../ROADMAP.md#compatibility-matrix) and
[Game Compatibility](../engine/game-compatibility.md#per-game-support-detail).

| Game | In scope | Why / wave |
|---|---|---|
| Oblivion | Yes | Same pass. Report-only score, wave 2. |
| Fallout 3 | Yes | Report-only game-content score, wave 2. |
| Fallout: New Vegas | Yes | `scripts/renderer-eval-fnv.sh` Prospector probe exists; report-only score, wave 1. |
| Skyrim (LE / SE / AE) | Yes | Report-only score (SE), wave 1. |
| Fallout 4 | Yes | Dugout Inn is the stain case the à-trous kernel was cut for (`svgf.rs`); report-only score, wave 1. |
| Fallout 76 | No | Parsed, not a target ([README](../../README.md)). |
| Starfield | Yes | Report-only score, wave 2. |

Wave 1 is the content that already has renderer-eval probes or a named
denoiser artefact; wave 2 follows when those titles have a pinned
bench pose. No title gets a per-game weights file (NDN-NET-002).

### 7.2 Acceptance

Game data is the user's local install; nothing game-derived is written
into the repository (NDN-DATA-005).

| # | Scenario | Command | Data | Pass rule |
|---|---|---|---|---|
| A1 | Weights validation | `cargo test -p byroredux-renderer --lib neural_weights` (new) | None | NDN-NET-003 and NDN-NET-008 rejections and the NDN-NET-005 provenance check pass |
| A2 | Shader contract | `cargo test -p byroredux-renderer --lib name_diverging_glsl_rust_mirrors_stay_in_lockstep` (existing, extended to the neural push block) and `scripts/check-shader-artifacts.sh` | None | Both pass |
| A3 | Fallback selection | `cargo test -p byroredux-renderer --lib spatial_stage_selection` (new): each NDN-INF-003 condition, a CPU device type included, selects à-trous | None | All conditions covered |
| A4 | Engine-scene quality | `cargo test --release -p byroredux --test denoiser_quality -- --ignored --nocapture` (new, NDN-MEAS-003) | None (engine-owned scenes) | NDN-G-001 on all four paths of the Cornell box and every held-out scene (NDN-DATA-013): relMSE per NDN-MEAS-008, presented-frame SSIM / p99 per NDN-MEAS-003, scene-linear final-image relMSE per NDN-MEAS-013), each within NDN-MEAS-012's tolerance, under TAA and FSR Quality (NDN-TMP-004), plus moving-camera instability no worse (NDN-TMP-007) |
| A5 | Game-content quality | Same test with `BYROREDUX_QUALITY_GAME` (the pattern of `fsr_presets_on_game_content_report_only`) | Local FNV, Skyrim SE, FO4 installs | Report-only table; regressions are filed. Q6 decides whether it gates the default switch |
| A6 | Runtime | `FSR_BENCH_EXTRA_ARGS="--denoiser atrous --rt-test-ray-quality-tier 3" scripts/fsr-bench-matrix.sh 3 300`, then the same with `neural`, from one release build (the variable is new; the harness takes no extra arguments today) | Local FNV, Skyrim SE, FO4 installs; Cornell | NDN-G-002 on the new spatial-stage token (NDN-MEAS-001) in the `fsr-quality` rows; the à-trous run is the same-machine control (NDN-MEAS-005) |
| A7 | Live A/B | `BYRO_DEBUG_SERVER=1 cargo run --release -- --cornell --bench-frames 60 --bench-hold`, then `byro-dbg`: `r.denoiser atrous`, `screenshot a.png`, `r.denoiser neural`, `screenshot n.png`, `r.denoiser` | None | Both screenshots exist; the last command names the active file and stage (NDN-PASS-004, NDN-NET-006) |
| A8 | Stability | For `atrous` and `neural` as `S`: `cargo run --release -- --cornell --bench-mode renderer-static --rt-test-ray-quality-tier 3 --denoiser S --bench-frames 63 --linear-capture S_63.exr`, the same with 64, and a repeat of 63 | None | NDN-TMP-005 on the 63 → 64 delta, read against the repeat's delta as the null control |
| A9 | PT multiplier | The sibling PRD's A10 (`scripts/renderer-eval.sh` interactive case), once per `--denoiser` value | RT device; as that scenario names | NDN-G-006: PTR-VAL-005 relMSE lower with the neural stage |

**What CI runs.** A1 and A3 are `cargo test` (the `cargo-test` job, `cargo test
--workspace`) and A2 is the `shader-artifacts` job
(`scripts/check-shader-artifacts.sh`), so all three run there. A4 to A9 need a
GPU: the quality and golden-frame tests are `#[ignore]`, and `rt-correctness.yml`
is manual-only with no registered runner (its header, at HEAD on 2026-12-12).
The `vulkan-validation` job boots the engine on lavapipe for five frames; with
NDN-INF-003's CPU condition it runs the à-trous stage, so A1–A3 are the only
M54 checks CI gives. If the owner lets that lane run the neural stage instead,
the shader runs under the validation layers there, and A4 to A9 still do not
run on CI.

---

## 8. Metrics

The numbers live in ROADMAP. Spatial-stage times are a new column of the
reference bench table
([How to run a bench](../../ROADMAP.md#how-to-run-a-bench)). Every other
metric below goes in one table under the M54 row of
[Tier 8](../../ROADMAP.md#tier-8--visual-fidelity-stretch-post-tier-4-horizon),
created by the first phase that publishes one of them.

| Metric | Definition | Granularity |
|---|---|---|
| Spatial-stage time ratio | neural spatial-stage ms ÷ à-trous spatial-stage ms, same machine, scene, pose, extent | Per bench scene, per device class |
| Estimator error delta | neural relMSE − à-trous relMSE of the spatial-stage output against the same target image (NDN-MEAS-008) | Per scene, per camera path, per target tier |
| Presented quality delta | neural linear SSIM − à-trous linear SSIM of the presented frame against the same presented target; also p99 delta (NDN-MEAS-003) | Per scene, per camera path, per upscaler, per target tier |
| Temporal instability | mean absolute linear delta between consecutive parked-camera frames | Per scene, per stage |
| Moving-camera instability | mean absolute scene-linear difference between a frame and the previous frame reprojected with the motion vectors, over pixels that are not disoccluded (the owning design states the test; `svgf_temporal.comp` uses mesh id and normal); neural no worse than à-trous (NDN-TMP-007) | Per scene, per camera path, per stage |
| Run-to-run tolerance | noise floor of the metric from two seeds per stage, combined by root sum square (NDN-MEAS-012) | Per metric, per scene |
| Neural coverage | device classes on which the neural stage is selected ÷ device classes in the NDN-INF-005 table | Per release |
| Weights size | bytes of the shipped weights file | Per weights release |
| Training corpus | redistributable training pairs in the provenance manifest | Per weights release |

---

## 9. Delivery sequence

M54 depends on M37 (SVGF, shipped) and M51 (path-tracing reference mode,
unbuilt) per its ROADMAP row, and ROADMAP's Tier 8 note has M54 wait
"until there is enough scene data to train on". Phases 1–3 need only M37
and train against R0, the sequencing the owner approved in Q5
(2026-12-12); the ROADMAP lines it changes were edited with the
approval. Phase 4 needs the sibling PRD's Phase 2 exit (a trusted
progressive reference, R1) and, for A9, its Phase 5 exit (the
interactive PT mode). Two other items gate it. First,
[#8014](https://github.com/matiaszanolli/ByroRedux/issues/8014) blocks only
the scores that use the SVGF-history target: the 8-bit presented-frame scores
(NDN-MEAS-003, NDN-MEAS-009) and the FSR path. Scene-linear scores use the
float-average target (NDN-MEAS-013) and do not wait for it. Second, the
weights that ship are trained only after the radiance cache PRD's Phase 3 exit
(Q7).

**Phase 0 — Survey, design and verification (no engine code).** Write
`docs/engine/neural-denoiser.md` (topology, choosing among the §3.4 families
with kernel prediction first; weights format; capture format; bracket;
fallback). Close the **Phase 0: verify** items: device shape table
(NDN-INF-005), shader-toolchain fixture (NDN-INF-006), R0 coverage
(NDN-DATA-014), the papers' full text (NDN-NET-010), à-trous cost bounds
(NDN-MEAS-006), the layer microbenchmark (NDN-MEAS-010) and the fit check
that rests on it (NDN-MEAS-007), then state the budget in absolute terms
(NDN-MEAS-011); NDN-DATA-010 is filed as an issue blocked on the sibling
PRD's Phase 1. Exit: the design is checked in, and the device table, the
cost-bound row and the microbenchmark result are published.

**Phase 1 — Measurement and capture.** The spatial-stage bracket and token
(NDN-MEAS-001, NDN-MEAS-002) under the bench rules (NDN-MEAS-005); the
capture mode (NDN-DATA-001 to NDN-DATA-003, NDN-DATA-005, NDN-DATA-009,
NDN-DATA-011, NDN-DATA-012, NDN-DATA-016), which starts only after
NDN-MEAS-010 and NDN-MEAS-007 have closed; the procedural scene set
(NDN-DATA-004); the `denoiser_quality` harness scoring the à-trous stage
against R0 (NDN-MEAS-003, NDN-MEAS-008, NDN-MEAS-009, NDN-MEAS-012,
NDN-MEAS-013). Exit: A4 prints the à-trous baseline table (scene-linear
columns from NDN-MEAS-013, presented columns once #8014 is fixed), and the
à-trous spatial-stage time is published for every wave-1 bench scene. The
timer bracket, the float capture and the baseline table are worth having even
if M54 stops after Phase 0 or 1: they serve any later change to the denoiser
and M51's own captures.

**Phase 2 — Training tool and first weights.** The offline training tool
(NDN-DATA-006, NDN-DATA-007) and a first weights file, for bring-up and not shipped
(Q7), trained on redistributable R0 pairs from scenes A4 does not score
(NDN-DATA-013) at the history-age spread of NDN-DATA-015, with
its manifest and the check on it (NDN-NET-001, NDN-NET-004, NDN-NET-005,
NDN-NET-007). Exit: the tool reproduces the weights from regenerated captures
within NDN-DATA-007's tolerance, and an offline evaluation on the held-out
scenes has no higher relMSE against R0 than the à-trous stage.

**Phase 3 — Inference pass and fallback.** The neural stage
(NDN-PASS-001 to NDN-PASS-013), the cooperative-matrix path and fallback
(NDN-INF-001 to NDN-INF-004, NDN-INF-007, NDN-INF-008), weights loading
(NDN-NET-002, NDN-NET-003, NDN-NET-006, NDN-NET-008, NDN-NET-009), temporal rules
(NDN-TMP-001 to NDN-TMP-005, NDN-TMP-007), the eval-script capture (NDN-MEAS-004). Default
stays à-trous (Q6). Exit: A1–A4 and A6–A8 pass on the development GPU, and
the spatial-stage ratio is published for every wave-1 scene.

**Phase 4 — Path-tracing reference and default.** Close NDN-DATA-010 and
train the weights that ship on R1 once the sibling PRD's progressive reference
is trusted and the radiance cache PRD's Phase 3 exit has passed (Q5, Q7);
score A9 (NDN-G-006) once its interactive PT mode exists; run A5 on
wave 1 and wave 2; switch the default per Q6. Exit: on A4, NDN-G-001's relMSE
clause holds against R1 and its presented clause holds, NDN-G-002 holds on
every bench scene, A9 passes, and the ROADMAP M54 row carries the published
metrics.

---

## 10. Decisions required

Each needed the project owner. The recommendation was the first option, and
all seven were decided as recommended on 2026-12-12; the alternatives stay as
the record of what was considered.

1. **Q1 — What the shipped weights may be trained on.** **Decided**
   (2026-12-12), as recommended: ship
   only weights trained on redistributable scenes (the procedural set, less
   the scenes A4 scores; NDN-DATA-013), and let a user fine-tune locally on
   captures of their
   own install with weights that never leave the machine (NDN-DATA-005,
   NDN-NET-006). This keeps the keep-list stance "parse data, don't emulate
   engine … no copyright issues"
   ([keep list](../../ROADMAP.md#the-keep-list--what-not-to-change-despite-temptation)).
   Alternative A: ship weights trained on game captures; likely better on
   game content, but it puts a derivative of game assets in the repository,
   which needs the NDN-DATA-008 reading first and changes NDN-NET-005.
   Alternative B: ship no weights, local training only; no licence question,
   but the feature is off for everyone who does not run the training tool.
2. **Q2 — Training framework.** **Decided** (2026-12-12), as recommended: an offline Python tool on
   PyTorch outside the cargo workspace, the shape OIDN's training toolkit
   uses (PyTorch 2.4+, EXR inputs, exported weights; §11), with the engine
   reading only the exported weights file. The repository already runs
   Python tooling (`scripts/*.py`). Alternative A: a Rust training crate in
   the workspace; one language, but a large new dependency tree in the
   lock file and in every workspace-wide build or audit unless it is kept
   out of the workspace members. Alternative B: training in Vulkan
   compute inside the engine; no new toolchain, but NDN-NG-007 is reversed
   and the engine gains an optimiser, a loss and a data loader.
3. **Q3 — Fallback without cooperative matrices.** **Decided** (2026-12-12),
   as recommended: fall back to
   the à-trous stage; one neural shader to maintain, and the fallback is the
   tested control. Alternative: a second neural path on plain FP16
   subgroup arithmetic; neural output on more devices (the RADV iGPU in
   NDN-INF-005), but a second shader to keep in parity, and likely slower
   than the à-trous stage there, which fails NDN-G-002 on those devices.
4. **Q4 — What the "30 % runtime" target binds.** **Decided** (2026-12-31):
   reopen the target question after the NDN-MEAS-007 full-pass timing showed
   KP-16 misses Dugout Inn under the current every-scene target. Keep the
   existing 70 % raster bound as a temporary gate and hold Phase 1 until the
   owner records the final choice. The recommendation is to retain that bound
   and evaluate a smaller candidate against the quality criteria before
   changing the ROADMAP promise. The 2026-12-12 decision was that the bound
   applies in raster mode as NDN-G-002 (spatial-stage time ≤ 70 % of à-trous,
   same machine and extent); in M51's interactive PT mode only quality binds
   (NDN-G-006). Alternative A reads "30 % runtime" as the neural stage costing
   at most 30 % of à-trous time, changing NDN-G-002 to 30 %. Alternative B is
   quality-first everywhere, with a change to the ROADMAP M54 promise and
   à-trous remaining the raster default.
5. **Q5 — Ground truth before M51.** **Decided** (2026-12-12), as recommended:
   train and score on R0 (the
   float average of §3.2) for Phases 1–3 and require R1 for the Phase 4 exit;
   work starts now and the shipped claim is against path-traced truth. This
   changes ROADMAP's sequencing (the M54 row's M51 dependency and the Tier 8
   note that M54 "waits until there is enough scene data to train on"), so
   those lines were edited with the approval (rev 5). It also
   assumes the sibling PRD's
   Q1 keeps the progressive reference; if that PRD ships the interactive mode
   only, R1 does not exist and this PRD needs a revision. Alternative A: wait
   for M51 before any M54 work; ROADMAP stays as written, no throw-away
   weights, no progress until M51 ships. Alternative B: score the Cornell box
   against the external Mitsuba reference of the
   [Reference-Quality Lighting PRD](reference-lighting.md) now; the scene
   exporter and the
   float EXR writer already exist (ROADMAP's M51 row), so it is unbiased
   earlier, but it covers Cornell only, which A4 holds out of training, and
   so adds a score, not training data.
6. **Q6 — Default stage.** **Decided** (2026-12-12), as recommended: à-trous stays the default until
   Phase 4's exit holds and no wave-1 game scene in A5 scores worse than
   à-trous; then the neural stage becomes the default on devices that select
   it, as FSR became the default only after its benchmark phase
   ([FSR plan § Execution phase 7](../engine/fsr3-upscaler-integration-plan.md#execution-phase-7--benchmark-default-switch-and-documentation--complete-2026-07-24)).
   Alternative A: switch on Phase 4's exit alone; game content stays
   report-only, and a network that fails to generalise can become the default.
   Alternative B: opt-in permanently; no default-change risk, and most users
   never see M54.
7. **Q7 — Training relative to the radiance cache.** **Decided** (2026-12-12),
   as recommended: train the
   weights that ship only after the
   [radiance cache PRD](radiance-cache-gi-coverage.md)'s Phase 3 exit; Phase
   2 and 3 weights are for bring-up and are discarded. Alternative A: ship
   from the current estimator and retrain after each change (NDN-TMP-006);
   a neural stage ships sooner, and every estimator change costs a weights
   release. Alternative B: start no M54 work until that exit; no rework, but
   capture and measurement, which do not depend on the cache, wait too.

---

## 11. Document map

| Need | Go to |
|---|---|
| The stage being replaced and its inputs | [Vulkan Renderer § SVGF](../engine/renderer.md#svgf-temporal-denoiser), `crates/renderer/src/vulkan/svgf.rs`, `crates/renderer/shaders/svgf_atrous.comp` |
| Pass order and G-buffer layout | [Shader Pipeline § Per-Frame Submission Order](../engine/shader-pipeline.md#per-frame-submission-order), [§ G-Buffer Layout](../engine/shader-pipeline.md#g-buffer-layout) |
| A/B capture workflow and determinism | [Renderer Evaluation](../engine/renderer-evaluation.md#how-to-evaluate-a-renderer-change) |
| Reference laboratory and temporal reconstruction | [Physical Lighting Backbone](../engine/physical-lighting-backbone.md#validation-gates) |
| Noise sources the network is trained on | [Shadow Pipeline Trade-offs](../engine/shadow-pipeline-tradeoffs.md) |
| TAA and FSR history rules | [FSR 3.1 Integration Plan](../engine/fsr3-upscaler-integration-plan.md#15-temporal-history-rules), [Vulkan Renderer § TAA](../engine/renderer.md#taa-m375) |
| VRAM ledger | [Memory Budget](../engine/memory-budget.md#svgf-indirect-lighting-denoiser) |
| Engine tiers per game | [Game Compatibility](../engine/game-compatibility.md#per-game-support-detail) |
| Bench methodology and published numbers | [ROADMAP § How to run a bench](../../ROADMAP.md#how-to-run-a-bench) |
| Milestone row, dependencies, anti-scope | [ROADMAP Tier 8](../../ROADMAP.md#tier-8--visual-fidelity-stretch-post-tier-4-horizon), [anti-scope](../../ROADMAP.md#what-we-are-not-doing-anti-scope) |
| Live milestone state and published metrics | [ROADMAP.md](../../ROADMAP.md) |
| Ground truth (R1), interactive PT mode, relMSE, capture file format | [Path Tracing Reference Mode — PRD](path-tracing-reference-mode.md) |
| GI estimator changes and the external converged reference | [Reference-Quality Lighting — PRD](reference-lighting.md) |
| Radiance cache state and phases | [Radiance Cache and GI Coverage — PRD](radiance-cache-gi-coverage.md) |
| Existing float capture | `byroredux/src/linear_capture.rs`, `crates/renderer/src/vulkan/context/linear_capture.rs` |
| Ray quality tier | `crates/renderer/src/vulkan/scene_buffer/ray_budget.rs`, `--rt-test-ray-quality-tier` in `byroredux/src/cli_args.rs` |
| SVGF (the filter being replaced) | Schied et al., "Spatiotemporal Variance-Guided Filtering: Real-Time Reconstruction for Path-Traced Global Illumination", HPG 2017, <https://doi.org/10.1145/3105762.3105770> |
| Recurrent learned reconstruction | Chaitanya, Kaplanyan, Schied, Salvi, Lefohn, Nowrouzezahrai, Aila, "Interactive Reconstruction of Monte Carlo Image Sequences using a Recurrent Denoising Autoencoder", ACM TOG 36(4):98, 2017, <https://doi.org/10.1145/3072959.3073601>, <https://research.nvidia.com/publication/2017-07_interactive-reconstruction-monte-carlo-image-sequences-using-recurrent>; full text <https://research.nvidia.com/sites/default/files/publications/dnn_denoise_author.pdf> (Fig. 1 caption: 10.3 ms at 720p for the à-trous wavelet filter and 54.9 ms for the network; the implementation paragraph gives 54.9 ms on an NVIDIA Pascal Titan X; read 2026-12-12) |
| Affinity-based learned kernels | Işık, Mullia, Fisher, Eisenmann, Gharbi, "Interactive Monte Carlo Denoising using Affinity of Neural Features", ACM TOG 40(4):37, 2021, <https://doi.org/10.1145/3450626.3459793>; author-hosted full text <https://www.mustafaisik.net/pdfs/isik2021-anf.pdf> and supplemental <https://www.mustafaisik.net/pdfs/isik2021-anf-supplemental.pdf> checked 2026-12-31 (NDN-NET-010) |
| Kernel prediction | Bako, Vogels, McWilliams, Meyer, Novák, Harvill, Sen, DeRose, Rousselle, "Kernel-Predicting Convolutional Networks for Denoising Monte Carlo Renderings", ACM TOG 36(4), July 2017, <https://doi.org/10.1145/3072959.3073708>; author-hosted full text <https://web.ece.ucsb.edu/~psen/Papers/SIGGRAPH17_KPCN_LoRes.pdf> checked 2026-12-31 (NDN-NET-010) |
| Real-time kernel prediction | Fan, Wang, Huo, Bao, "Real-time Monte Carlo Denoising with Weight Sharing Kernel Prediction Network", Computer Graphics Forum 40(4), 2021, pp. 15–27, <https://arxiv.org/abs/2202.05977>, <https://doi.org/10.1111/cgf.14338> (journal line and DOI from the arXiv abstract page; the publisher page returned HTTP 403, and the EGSR attribution was not confirmed. Softmax-normalised kernels: Eq. 3. Temporal accumulation before the network: §3. Timings: Table 3 of the arXiv PDF, read 2026-12-12) |
| Cooperative matrices | Khronos, `VK_KHR_cooperative_matrix` (extension 507, ratified, revision 2), <https://docs.vulkan.org/refpages/latest/refpages/source/VK_KHR_cooperative_matrix.html>; GLSL extension `GLSL_KHR_cooperative_matrix` (GLSL 4.50+, mapped against SPIR-V 1.5), <https://github.com/KhronosGroup/GLSL/blob/main/extensions/khr/GLSL_KHR_cooperative_matrix.txt>; feature struct `VkPhysicalDeviceCooperativeMatrixFeaturesKHR` (member `cooperativeMatrix`), <https://docs.vulkan.org/refpages/latest/refpages/source/VkPhysicalDeviceCooperativeMatrixFeaturesKHR.html> |
| Vulkan memory model requirement | Khronos, `SPV_KHR_cooperative_matrix` (declaring `CooperativeMatrixKHR` requires `VulkanMemoryModel`), <https://github.khronos.org/SPIRV-Registry/extensions/KHR/SPV_KHR_cooperative_matrix.html>; `vulkanMemoryModel` feature, <https://docs.vulkan.org/refpages/latest/refpages/source/VkPhysicalDeviceVulkanMemoryModelFeatures.html> |
| Intel Open Image Denoise (licence, devices, training toolkit) | <https://github.com/RenderKit/oidn> (Apache-2.0; SYCL, CUDA, HIP, Metal devices; PyTorch training toolkit exporting `.tza` weights) |
| NVIDIA NRD (licence) | <https://github.com/NVIDIA-RTX/NRD>, licence text <https://raw.githubusercontent.com/NVIDIA-RTX/NRD/master/LICENSE.txt> (NVIDIA RTX SDKs License) |

---

## 12. Revision and review log

| Rev | Date | Change | Review |
|---|---|---|---|
| 1 | 2026-11-01 | First draft | — |
| 2 | 2026-11-01 | Review round 1 folded in: ground truth aligned with the M51 PRD (R1 = progressive reference at its Phase 2 exit, NDN-G-006 on the interactive PT mode via PTR-RT-003, relMSE as NDN-MEAS-008, OpenEXR capture format), "reference image" renamed "target image", nested `gpu_shadow_filter` bracket (§3.1 row 8, NDN-MEAS-001, NDN-MEAS-006), ray quality tier pinned (§3.1 row 11, NDN-DATA-011), check-shader-artifacts plain `-V` (NDN-INF-006), R0 pair halves (NDN-DATA-009), R1 demodulation verify (NDN-DATA-010), NDN-PASS-009 split from NDN-PASS-007, RFC 2119 wording (NDN-INF-004, NDN-INF-007, NDN-DATA-005, NDN-TMP-005), Q4 alternative reading, Q5 ROADMAP sequencing and alternative C, sibling PRD links | claude: revise |
| 3 | 2026-12-10 | Review round 2 folded in: R0 redefined as a float average outside the SVGF history (#8014; NDN-DATA-009 rewritten, NDN-DATA-012 split from it, NDN-DATA-014), claims about the code re-measured, scored scenes held out of training (NDN-DATA-013, Q6) and phase exits corrected, launch-time stage selection and runnable A6 / A8 (NDN-PASS-010), bypass and pass-through pixels (NDN-PASS-011, -012), radiance cache (Q7), Q1 wording and Q5 / Q6 options revised, presented target defined (NDN-MEAS-009), Vulkan memory model (NDN-INF-008), malformed weights (NDN-NET-008), captures regenerated rather than checked in, Fallout 76 out of scope | claude: revise |
| 4 | 2026-12-12 | Owner decisions Q1–Q7 recorded, all as recommended; text they settle updated (§3.3, NDN-G-002, NDN-INF-003, NDN-NET-005, NDN-DATA-006, NDN-DATA-008 no longer a Phase 0 item, NDN-MEAS-007, §9 phases 0, 2 and 4: bring-up weights are not shipped, the shipped weights wait on the radiance cache's Phase 3) | — |
| 5 | 2026-12-12 | PROPOSED → APPROVED: Q1–Q7 decided; ROADMAP's Tier 8 note and M54 row edited for Q5 (M54 starts on engine-owned scenes against a float-average target and needs M51 for its exit only) | owner: approved |
| 6 | 2026-12-12 | Review round 3 folded in: runtime budget checked early (NDN-MEAS-010, NDN-MEAS-011, NDN-MEAS-007 rewritten, §6 row 8), kernel prediction added as a candidate family (§3.4, NDN-NET-007, NDN-NET-009), CPU devices and CI (NDN-INF-003, A3, §7.2), history-age spread (NDN-DATA-015, NDN-DATA-016), moving-camera instability (NDN-TMP-007, §8), tolerance on pass rules (NDN-MEAS-012), float-average target that does not wait for #8014 (NDN-MEAS-013, §9), mesh id mask (NDN-PASS-013), Işık and Bako claims marked unread (NDN-NET-010); R1 row, §3.1 row 2 and the Phase 0 text corrected, Status shortened. Numbered 6 because rev 5 is the approval | claude: revise |
| 7 | 2026-12-12 | APPROVED → ACTIVE: tracking #8023, phases #8015 (0), #8024–#8027 (1–4); Phase 0's verify items filed as #8016–#8022; no requirement changed | — |
| 8 | 2026-12-29 | NDN-INF-006 settled from the standalone fixture ([design §12](../engine/neural-denoiser.md#12-shader-toolchain-fixture-ndn-inf-006), #8016): plain `-V` needs `--target-env vulkan1.1` or later to validate, the reflection gap is recorded, and both pinned glslang versions give the same result. No requirement changed | — |
| 9 | 2026-12-29 | NDN-MEAS-006 settled (#8019): both à-trous cost bounds are measured on all five bench scenes and published in ROADMAP § How to run a bench, with the conservative budgets in [design §6](../engine/neural-denoiser.md#6-the-budget-ndn-meas-011). No requirement changed | — |
| 10 | 2026-12-29 | NDN-MEAS-010 settled (#8018): the throwaway cooperative-matrix layer microbenchmark is recorded in [design §13](../engine/neural-denoiser.md#13-cooperative-matrix-layer-microbenchmark-ndn-meas-010), with 853 × 480 and 1280 × 720 per-layer costs and the toolchain. No requirement changed | — |
| 11 | 2026-12-29 | NDN-INF-005 settled (#8017): checked-in [device shape TSV](../engine/neural-denoiser-device-shapes.tsv) and [design §14](../engine/neural-denoiser.md#14-cooperative-matrix-shape-table-ndn-inf-005) record the `VkCooperativeMatrixPropertiesKHR` shapes for the discrete RTX 4070 Ti, integrated RADV Raphael (no extension) and CPU llvmpipe. No requirement changed | — |
| 12 | 2026-12-29 | NDN-DATA-014 settled (#8020): [design §15](../engine/neural-denoiser.md#15-r0-coverage-ndn-data-014) defines the `r0_valid` pixel mask (opaque lit tail plus zero-clear background; alpha-blended, early-return, water and particle-billboard pixels excluded) and pins R0 to zero projection jitter and a pinhole camera, with paired inputs at the same zero jitter. No requirement changed | — |
