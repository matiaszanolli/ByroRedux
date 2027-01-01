# Neural Denoiser (M54) — Design

**Status**: DRAFT (Phase 1 baseline, updated 2026-12-31). Written under #8021; the PRD is
[neural-denoiser.md](../prd/neural-denoiser.md) (prefix `NDN-`), tracking #8023.

This is the design the PRD names as owner of the neural pass, the weights
format, the capture format, the timer bracket and the fallback. The Phase 0
checks assigned to #8021 are recorded here. The Phase 1 timer and R0/feature
capture baseline is implemented. A neural stage remains pending the owner's
Q4 resolution and later work, as listed in [§11](#11-open-items). The
repository's procedural redistributable scene family already lives beside
the Cornell showcase in `byroredux/src/cornell/reference.rs`, exposed through
`--cornell-reference` with rungs including `lambert-box`, `materials`,
`penumbra`, `contact`, `contact-flat`, and `normal-plane`. The current
`denoiser_quality` harness uses the base Cornell showcase on its four camera
paths. It does not yet sweep the full reference-rung family.

## 1. What was checked, and what was not

| Item | State | Where |
|---|---|---|
| Bako 2017: normalised kernel weights, single-frame operation (NDN-NET-010) | Checked from the full text, both claims hold | [§3](#3-the-papers-ndn-net-010) |
| Işık 2021: samples per pixel, Figure 1 timings, temporal parts (NDN-NET-010) | Checked from the author-hosted full text; the PRD's timing resolution and the distinction between the figure and optimized implementation are corrected | [§3](#3-the-papers-ndn-net-010) |
| Fit of a candidate to NDN-G-002 (NDN-MEAS-007) | **KP-16 fits four of the five scenes and misses Dugout Inn.** As five dispatches it takes 0.19–0.23 ms against a 0.120–0.173 ms budget and fits no scene; fused into three, 0.13 ms warm and 0.18 ms cold; as one dispatch, 0.128 warm and 0.140 cold, which fits four scenes in both regimes and is 7 % short warm and 17 % short cold on Dugout Inn. Smaller networks of the same family fit Dugout Inn (two layers with a 3 × 3 output by at least 27 %), with no quality evidence. The choice of candidate, or Q4, is the owner's | [§5](#5-fit-check-ndn-meas-007) |
| Budget in ms and MACs per pixel (NDN-MEAS-011) | Stated | [§6](#6-the-budget-ndn-meas-011) |
| History-age buckets (NDN-DATA-015) | Stated | [§9](#9-history-age-buckets-ndn-data-015) |
| Moving-camera instability frames (NDN-TMP-007) | Chosen | [§10](#10-moving-camera-instability-frames-ndn-tmp-007) |
| Filter-weight test name (NDN-NET-009) | Named | [§4](#4-topology-ndn-net-007) |
| Shader toolchain fixture (NDN-INF-006, #8016) | **Checked: plain `-V` compiles but does not validate; `--target-env vulkan1.1`+ validates; reflection cannot parse the module today** | [§12](#12-shader-toolchain-fixture-ndn-inf-006) |
| Cooperative-matrix layer microbenchmark (NDN-MEAS-010, #8018) | **Checked** (throwaway, not kept): per-layer costs at 853 × 480 and 1280 × 720, 16→16 through 128→128 and mixed shapes | [§13](#13-cooperative-matrix-layer-microbenchmark-ndn-meas-010) |
| Cooperative-matrix shape table (NDN-INF-005, #8017) | **Checked**: RTX 4070 Ti reports 11 shapes including 16×16×16 FP16/F32; RADV Raphael lists no extension; llvmpipe reports 4 8×8×8 shapes | [§14](#14-cooperative-matrix-shape-table-ndn-inf-005) |
| R0 coverage (NDN-DATA-014, #8020) | **Checked:** R0 matches SVGF temporal's input only on plain lit opaque pixels and zero-clear background; alpha-blended, early-return, water and particle-billboard pixels are excluded by the `r0_valid` mask. R0 uses zero projection jitter and a pinhole (no aperture jitter) | [§15](#15-r0-coverage-ndn-data-014) |

## 2. Stage table

This replaces PRD §3.1. Rows marked *checked* were re-read in code on
2026-12-23; the others carry PRD §3.1's statement of 2026-12-12 and were not
re-read.

| # | Stage | M54 role | Location and state |
|---|---|---|---|
| 1 | G-buffer features (normal, motion, mesh id, albedo, demodulated indirect) | Read only | `crates/renderer/src/vulkan/gbuffer.rs` (PRD §3.1) |
| 2 | SVGF temporal | Kept, unchanged | `svgf_temporal.comp`. *Checked*: α is `max(floor, 1/(age+1))`; steady-state floor `SVGF_ALPHA_STEADY_STATE = 0.2`, recovery `SVGF_ALPHA_RECOVERY = 0.5` (`svgf.rs`); progressive (floor 0) only when the camera is parked and no recovery window is open |
| 3 | À-trous | Replaced where the neural stage is supported; fallback and control | `svgf_atrous.comp`. *Checked*: `ATROUS_ITERATIONS = 3` (`svgf.rs`), strides 1, 2, 4 on a 5×5 B3 kernel, so a 14-pixel maximum radius |
| 4 | À-trous toggle | Control | `DBG_DISABLE_ATROUS = 0x4000` (PRD §3.1) |
| 5 | Composite input | Same binding | `SvgfPipeline::indirect_view` (PRD §3.1) |
| 6 | Direct-shadow filter | Out of scope | `shadow_filter.comp`, nested in the SVGF bracket. *Checked*: `record_shadow_filter` runs between `svgf.dispatch` and the `Svgf` bracket's end (`context/post_passes.rs`) |
| 7 | TAA / FSR 3.1 | Unchanged consumers | PRD §3.1 |
| 8 | GPU timing | Gains a bracket ([§8](#8-timer-bracket-ndn-meas-001-ndn-meas-002)) | *Checked*: one `TimerPass::Svgf` bracket covers temporal, the à-trous iterations and the shadow filter; the shadow filter has its own nested `TimerPass::ShadowFilter` (`gpu_timers.rs`) |
| 9 | Device features | Gains an optional extension | PRD §3.1; NDN-INF-004 and NDN-INF-008 apply |
| 10 | Quality harness | Reused | `byroredux/tests/image_metrics/mod.rs`, `byroredux/tests/upscaler_quality.rs` (PRD §3.1) |
| 11 | Ray quality tier | Pinned in every capture | `--rt-test-ray-quality-tier` (PRD §3.1) |
| 12 | Radiance cache | Upstream | PRD §3.1 |
| 13 | Software Vulkan devices | Not selected | PRD §3.1; NDN-INF-003 |

## 3. The papers (NDN-NET-010)

### Bako et al. 2017 — checked

Read from the full text of the Disney Research copy (the PDF saved by the
fetch, extracted with `pdftotext`).

- **Normalised kernel weights: confirmed.** §4.2 defines the final kernel
  weights as a softmax over the network's last layer across the k × k
  neighbourhood, and states that this "enforces that 0 ≤ w ≤ 1" and that they
  sum to one, so "the final color estimate always lies within the convex hull
  of the respective neighbourhood of the input image".
- **Single-frame operation: confirmed.** The conclusion says "we demonstrated
  results for denoising only a single image at a time" and calls handling
  animated sequences "non-trivial" future work.
- Architecture, for the record: nine convolutions (eight hidden layers) of
  100 kernels of 5 × 5, a 21 × 21 output kernel, separate diffuse and
  specular networks, inputs of colour, per-pixel colour variance, normals,
  albedo and depth with their variances, trained at 32 and 128 samples per
  pixel. Its timing is "about 12 seconds" for a 1920 × 1080 image; the
  sentence names no hardware (training ran on a Quadro M6000).

PRD §1 and §3.4 say nothing about Bako that the text contradicts, so neither
section changes.

### Işık et al. 2021 — checked

Checked against the authors' full text, including the author-hosted PDF and
supplemental material. The abstract says the method matches or outperforms
offline denoisers in the 2–8 samples-per-pixel regime and runs at interactive
frame rates at 1080p. The paper's tested low-sample settings are 2, 4 and 8
spp. Figure 1 itself compares an 8-spp input with the proposed result at
1024 × 1024: 97 ms and 27.2 dB PSNR for the proposed method versus 435 ms and
26.6 dB for Munkberg and Hasselgren. Its caption says those timings are
PyTorch on an RTX 2080 Ti. The optimized implementation's Table 1 is a
separate measurement: 4-spp input at 1920 × 1024, 13 × 13 spatial and temporal
kernels, with a 52.74 ms total. That is about 19 fps at that tested extent.
The paper does not report that 52.74 ms as a 1920 × 1080 measurement.

The temporal design has two parts. It uses learned per-pixel recursive
weights to accumulate noisy radiance and intermediate embeddings, then uses
a feature-affinity temporal kernel to blend the current spatial result with
the warped prior denoised output. The learned weight may suppress history
around disocclusions and moving reflections. Those are meaningful temporal
parts dropped by this project's stateless spatial-stage contract. The family
also computes three iteratively applied dilated spatial kernels from learned
feature affinities. It does not directly predict a full per-pixel kernel.

These findings correct PRD §1 and §3.4. Işık's family remains unselected
because its architecture and temporal state do not fit the current budget and
stateless-stage constraints.

## 4. Topology (NDN-NET-007)

**Chosen as the first candidate: kernel prediction, "KP-16".** It is the
PRD's first family (§3.4), and the smallest to try. As five separate
dispatches it fits no scene; fused into three it fits four scenes warm and none
cold; as one dispatch it fits four scenes warm and cold and misses Dugout Inn by
7–17 % ([§5](#5-fit-check-ndn-meas-007)). It stays the reference candidate the
variants of §5 are measured against.

| Family | Decision | Why |
|---|---|---|
| Kernel prediction (Bako 2017, Fan 2021) | **Chosen** | Weights are non-negative and sum to one, so an output cannot leave its neighbourhood's range (NDN-NET-009). Single-frame in Bako; Fan accumulates before the network, which SVGF temporal does here |
| Direct prediction (Chaitanya 2017) | Rejected | Its own Fig. 1 lists about 5 times the à-trous filter's time (PRD §3.4); NDN-G-002 allows 0.7 times. Its recurrent state is also dropped here (NDN-TMP-002) |
| Affinity of features (Işık 2021) | Not chosen | The full paper uses learned features to form three dilated spatial kernels and adds learned recursive radiance / embedding accumulation plus a temporal output kernel. Those temporal parts are outside this stateless stage. The paper's optimized implementation reports 52.74 ms at 1920 × 1024 for 4 spp on an RTX 2080 Ti, far above this stage's budget. |
| σ-prediction feeding the existing à-trous dispatch | Cannot meet NDN-G-002 as stated | The à-trous dispatch would still run three iterations, which is 100 % of the time the budget is 70 % of; it fits only if the network also removes iterations |

**KP-16 layer list** (3 × 3 convolutions, ReLU between, FP16 activations,
NHWC, as timed by #8018):

| Layer | In → out | Role | Parameters |
|---|---|---|---|
| 1 | 16 → 16 | Features | 2 304 |
| 2 | 16 → 16 | Features | 2 304 |
| 3 | 16 → 32 | 25 kernel logits for a 5 × 5 kernel, padded from 25 to 32 | 4 608 |

- **Inputs, 12 of the 16 padded channels:** colour 3, variance 1, history age
  1, normal 3, depth 1, albedo 3. These are the buffers `svgf_atrous.comp`
  reads (NDN-PASS-001); the mesh id is a same-mesh mask only (NDN-PASS-013)
  and is not a channel. The other four channels are zero. No channel is
  added, so NDN-PASS-002's ablation rule does not apply.
- **Output:** softmax over the 25 logits, then a weighted sum of the 5 × 5
  neighbourhood of the input colour; the same weights apply to R, G and B, as
  in Bako.
- **Size:** 9 216 weights plus biases, about 20 KB as FP16, against NDN-NET-001's
  2 MiB ceiling. A network that fits the time budget is a fiftieth to a
  hundredth of the size the ROADMAP row's "~1–2 MB" figure assumes.
- **Dropped from the sources:** every temporal part (NDN-NG-001, NDN-TMP-002).
- **Receptive field:** 7 × 7. The output footprint is 5 × 5, a 2-pixel reach,
  against the à-trous stage's 14-pixel radius. A 7 × 7 output (49 logits,
  padded to 64) costs 0.148 ms for layer 3 alone and breaks the budget
  ([§5](#5-fit-check-ndn-meas-007)). Reusing one predicted 5 × 5 kernel at
  strides 1, 2 and 4 would restore the reach; it is not a published method
  (**Phase 0: verify**) and its three gather passes are unmeasured.
- **Filter-weight test (NDN-NET-009):** `neural_kernel_weights_are_nonnegative_and_sum_to_one`
  in `byroredux-renderer` — a CPU reference of the softmax and gather over
  random logits, plus a readback of the shader's weights on a device that has
  one. It does not exist yet; Phase 3 adds it.

## 5. Fit check (NDN-MEAS-007)

Inputs: per-layer times of #8018 (RTX 4070 Ti, 853 × 480, median of the best
tile variant) and the budget of #8019. Matrix-multiply time only: bias is not
timed and feature packing, the 5 × 5 gather and the copy rules
(NDN-PASS-011, NDN-PASS-012) are not included. This sum was the first
estimate; the timed pass below supersedes it and comes out higher.

| Candidate | Layers | Matmul ms, FP32 / FP16 accumulate | Multiply-accumulates per pixel |
|---|---|---|---|
| KP-16 | 16→16, 16→16, 16→32 | 0.117 / 0.098 | 9 216 |
| KP-32 | 16→32, 32→16, 16→32 | 0.185 / 0.164 | 13 824 |
| 32-wide | 16→32, 32→32, 32→16 | 0.259 / 0.228 | 18 432 |
| 64-wide | 16→64, 64→64, 64→16 | 0.897 / 0.828 | 55 296 |
| Bako's network | 9 × 100 channels | not timed; one 128 → 128 layer is 2.14 ms | — |

Margin against the conservative budget (70 % of the lower bound):

| Scene | Budget ms | KP-16, FP32 | KP-16, FP16 | KP-32, FP16 |
|---|---|---|---|---|
| Cornell | 0.162 | +28 % | +40 % | −1 % |
| FNV Prospector | 0.173 | +32 % | +43 % | +5 % |
| Whiterun | 0.168 | +30 % | +42 % | +2 % |
| MedTek | 0.158 | +26 % | +38 % | −4 % |
| Dugout Inn | 0.120 | **+2 %** | +18 % | −37 % |

**Reading.**

- On this sum KP-16 fits on every scene with FP16 accumulate, and on four of
  five with FP32. On Dugout Inn with FP32 accumulate the 2 % margin
  is inside #8018's own 15 % noise, so it is not a pass.
- Nothing wider than KP-16 fits on every scene. KP-32 with FP16 accumulate
  fits four of the five scenes against the upper-bound budget (0.158–0.215
  ms) and not Dugout Inn.
- #8018 timed 3 × 3 convolutions only. A 1 × 1 layer is a ninth of the
  multiply-accumulates but, at this extent, close to its memory floor
  (0.011 ms for 16→16); it was not timed, so no claim is made for it.
- KP-16 fits only with a 5 × 5 footprint ([§4](#4-topology-ndn-net-007)).

### The complete pass, timed

The matrix-multiply sum above was optimistic, so the whole pass was timed in a
throwaway Vulkan harness (outside the repository, not kept, like #8018's):
RTX 4070 Ti, driver 580.196.07, 853 × 480, `VK_KHR_cooperative_matrix` with
the 16 × 16 × 16 FP16 kernel of #8018 plus a bias loaded as the accumulator's
initial value (its cost is under 0.003 ms).

**Stages**, each a compute dispatch with a barrier between:

1. **Pack**: reads buffers with the byte size of the real attachments per
   pixel (colour RGBA16F 8 B, moments 8 B, normal 4 B, depth 4 B, albedo 4 B),
   decodes the octahedral normal, forms the variance, and writes the 16 FP16
   channels with a one-pixel zero border.
2. **Convolutions**: 3 × 3, ReLU, NHWC, the last layer without ReLU. Tile
   shape swept per layer; rows padded to 896.
3. **Gather**: softmax over the logits with the mesh-id mask (a neighbour on
   another mesh gets −10⁴), the weighted sum of the input colour, and the
   background copy rule (NDN-PASS-012). Every pixel was a valid mesh, the
   worst case.

**Checked first.** The whole pass was compared with a CPU reference on a
61 × 16 extent (padding columns and background pixels included); the largest
error relative to the largest value was 1.4 × 10⁻³ (first layer), 1.8 × 10⁻³
(logits) and 3.6 × 10⁻⁴ (output) with FP16 accumulate.

**Method.** One submission per repetition, 25 repetitions, the first 6
discarded, median reported. *Warm*: the pass 40 times back to back. *Cold*:
a 256 MB write first (more than the 48 MB L2), then the pass with a timestamp
after every stage. The engine's pass sees inputs a previous pass just wrote,
so the truth lies between the two. The SM clock held 2850–2865 MHz in P0
with the memory at 10 501 MHz, and the temperature stayed under 56 °C. Three
full runs agree within 0.005 ms for every figure. The desktop session shared
the GPU (about 1 % utilisation before the runs).

**Results** (ms; FP16 accumulate; FP32 accumulate was within 0.01 ms):

| Variant | 3-conv chain | Full pass, warm | Full pass, cold |
|---|---|---|---|
| 3 layers, 5 × 5 output (KP-16) | 0.152 | 0.193 | 0.226 |
| 2 layers, 5 × 5 output | 0.095 | 0.161 | 0.194 |
| 3 layers, 3 × 3 output | 0.113 | 0.162 | 0.186 |
| 2 layers, 3 × 3 output | 0.050 | 0.125 | 0.150 |

Cold KP-16, by stage: pack 0.067, layer 1 0.034, layer 2 0.032, layer 3 0.059,
gather 0.033. Warm, the pack is 0.023 and the gather 0.019.

Margin against the conservative budget, warm / cold:

| Variant | Cornell 0.162 | Prospector 0.173 | Whiterun 0.168 | MedTek 0.158 | Dugout Inn 0.120 |
|---|---|---|---|---|---|
| KP-16 | −19 % / −40 % | −12 % / −31 % | −15 % / −35 % | −22 % / −43 % | −61 % / −88 % |
| 2 layers, 5 × 5 | +1 % / −20 % | +7 % / −12 % | +4 % / −15 % | −2 % / −23 % | −34 % / −62 % |
| 3 layers, 3 × 3 | 0 % / −15 % | +6 % / −8 % | +4 % / −11 % | −3 % / −18 % | −35 % / −55 % |
| 2 layers, 3 × 3 | +23 % / +7 % | +28 % / +13 % | +26 % / +11 % | +21 % / +5 % | **−4 % / −25 %** |

**Reading.**

- **KP-16 does not fit on any scene, warm or cold.** The sum of #8018's
  isolated layers (0.117 ms) understated the chained convolutions
  (0.152 ms): a chain's buffers (about 70 MB with the 32-channel logits)
  exceed the L2, a repeated single layer's do not.
- **Even the convolutions alone** (0.152 ms) leave no room for the pack and
  the gather, which together cost 0.04 ms warm and 0.10 ms cold. The cold
  pack, 0.067 ms for 13 MB read and 13 MB written, is the largest single
  stage.
- **Only the smallest variant fits, and not on every scene.** Two layers with
  a 3 × 3 output fit four scenes (5–28 %, the cold MedTek margin of 5 % is
  inside noise) and miss Dugout Inn by 4 % warm and 25 % cold. Its output
  reaches one pixel; the à-trous stage reaches 14.
- **The budget is set by Dugout Inn.** At 0.120 ms, the pack and the gather
  alone take 0.04 ms warm.
- **Not measured here, so not claimed:** fewer than 16 channels, which the
  16 × 16 × 16 shape cannot express; 1 × 1 layers; a non-cooperative-matrix
  FP16 path; other GPUs. A fused pass is timed in the next subsection.

### The fused pass, timed

Fusion removes two dispatches and the buffers between them. The same harness,
extent, clocks and method as above, with two kernels in place of the pack, the
first layer, and the gather:

1. **Pack and layer 1.** One workgroup reads the raw attachments for a
   (NSG + 2) × (16·MT + 2) region, builds the 16 FP16 channels in shared
   memory (the halo included, so neighbouring workgroups recompute their
   shared border) and runs the first convolution out of shared memory. No
   packed buffer is written.
2. **Layer 2.** Unchanged.
3. **Last layer and gather.** The logits stay in shared memory; the softmax, the
   mesh-id mask, the weighted sum and the background copy rule run as the
   epilogue. This needs every logit channel in one workgroup, so the last
   layer's tile spans its whole output width.

For KP-16 a fused pass is three dispatches where the first version had five.
Checked against the same CPU reference as before (the logits are never in
memory, so only layer 1 and the output are compared): the largest error
relative to the largest value was 1.2 × 10⁻³ (layer 1) and 3.6 × 10⁻⁴
(output) with FP16 accumulate, 2.9 × 10⁻⁴ and 2.4 × 10⁻⁴ with FP32.

Three full runs; the figure is the median of the three, the spread is the
largest minus the smallest. FP16 accumulate (FP32 was within 0.01 ms).

| Variant | Fused, warm | Fused, cold | Spread warm / cold | Unfused, same runs, warm / cold |
|---|---|---|---|---|
| 3 layers, 5 × 5 output (KP-16) | 0.132 | 0.177 | 0.008 / 0.005 | 0.201–0.203 / 0.223–0.225 |
| 2 layers, 5 × 5 output | 0.096 | 0.143 | 0.005 / 0.002 | 0.167–0.171 / 0.189–0.195 |
| 3 layers, 3 × 3 output | 0.094 | 0.141 | 0.004 / 0.004 | 0.171–0.178 / 0.185–0.187 |
| 2 layers, 3 × 3 output | 0.064 | 0.108 | 0.000 / 0.005 | 0.127–0.132 / 0.150–0.151 |

The rebuilt harness reads the unfused warm figure 0.002–0.016 ms above the
first table (KP-16 0.201–0.203, against 0.193); the cold figures agree within
0.005 ms (KP-16 0.223–0.225, against 0.226). The cause was not found, so the
unfused column here is the comparison for the fused one, and the first table
is left as measured. Cold KP-16 fused, by dispatch: pack and layer 1
0.064–0.068, layer 2 0.034–0.040, last layer and gather 0.071–0.075.

Margin against the conservative budget, warm / cold:

| Variant | Cornell 0.162 | Prospector 0.173 | Whiterun 0.168 | MedTek 0.158 | Dugout Inn 0.120 |
|---|---|---|---|---|---|
| KP-16 | +19 % / −9 % | +24 % / −2 % | +21 % / −5 % | +16 % / −12 % | **−10 % / −48 %** |
| 2 layers, 5 × 5 | +41 % / +12 % | +45 % / +17 % | +43 % / +15 % | +39 % / +9 % | +20 % / −19 % |
| 3 layers, 3 × 3 | +42 % / +13 % | +46 % / +18 % | +44 % / +16 % | +41 % / +11 % | +22 % / −17 % |
| 2 layers, 3 × 3 | +60 % / +33 % | +63 % / +38 % | +62 % / +36 % | +59 % / +32 % | +47 % / +10 % |

**Reading.**

- **Fusion is worth 0.07 ms warm and 0.05 ms cold on KP-16**, a third of the
  warm time (0.202 to 0.132 and 0.224 to 0.177, from the same runs).
- **KP-16 fits Cornell, Prospector, Whiterun and MedTek when the pass runs
  warm** (16–24 %, against a spread of 0.008 ms, 5 % of the smallest budget
  of the four) **and misses Dugout Inn by 10 %.** Cold it fits none: Prospector
  misses by 0.004 ms, less than the run spread of 0.005, so it is not a pass
  either way.
- **Against the 70 %-of-upper-bound budgets** (0.158–0.215 ms, which include
  SVGF temporal and so overstate the à-trous time) fused KP-16 fits all five
  scenes warm (16–39 %) and four cold (11–18 %); Dugout Inn misses cold by 12 %.
  The conservative budget is the one this design uses ([§6](#6-the-budget-ndn-meas-011)).
- **Warm or cold is not settled.** The engine's pass reads attachments that
  earlier passes just wrote, 13 MB of the 48 MB L2, so its regime lies between
  the two columns. Only Phase 1's in-engine bracket
  ([§8](#8-timer-bracket-ndn-meas-001-ndn-meas-002)) can place it.
- **Two layers with a 3 × 3 output fit every scene in both regimes.** The
  weakest margin is Dugout Inn cold, 10 % (7 % on the slowest run), against a
  spread of 0.005 ms, 4 % of that budget. Its output reaches one pixel and its
  receptive field is 5 × 5; the à-trous stage reaches 14. This fit says
  nothing about whether a network that small can reach NDN-G-001's quality.
  It is a probe, not a candidate [§4](#4-topology-ndn-net-007) chose.
- **The other 2- and 3-layer variants fit Dugout Inn warm** (20–22 %) and miss
  it cold (17–19 %).
- **What the numbers do not cover.** The fused kernels are untuned,
  throwaway, and mine; a production kernel could be faster or slower. The
  harness reads buffers where the engine reads images, and every pixel carries a
  valid mesh id, the worst case for the gather. The halo recompute in the first
  dispatch is inside the numbers. Full-chain fusion is timed in the next
  subsection; fewer than 16 channels, 1 × 1 layers, a non-cooperative-matrix
  path and other GPUs were not tried.

### The full-chain pass, timed

The last step of fusion puts the whole pass in one dispatch. Same harness,
extent and method; a new kernel.

**Kernel.**

- A workgroup owns a tile of output pixels, 26 wide for three layers (16 × RT
  − 2 × layers, RT = 2) and TH tall. It packs the raw attachments of the tile
  plus a halo as wide as the layer count (3 pixels for KP-16) into shared
  memory, then runs every convolution from shared memory. Each layer is
  recomputed over the halo: for KP-16 at 26 × 16 that is 1 728 pixels of matrix
  work for 1 248 pixels of output, 1.4 times.
- A layer's output is a flat row-major pixel array of stride 32, so a 3 × 3 tap
  is one constant offset and a 16-pixel matrix tile never needs a gather. Two
  arrays alternate (47 104 of the device's 49 152 bytes of shared memory for
  KP-16 at TH = 16); the logits scratch aliases the array the last layer does
  not read.
- Zero padding at the image edge is real here. A workgroup whose tile or halo
  leaves the image (122 of 990, 12 %) zeroes the out-of-image pixels after
  each layer; the others skip it. The earlier buffers carried non-zero values
  in their padded columns, so the chain is checked against its own CPU
  reference with true zero padding.
- The last layer writes each row's logits to a small per-subgroup scratch, and
  the softmax and gather run on that row, one lane per pixel, with no
  workgroup barrier.
- The convolution weights stay in registers across rows. That won in every
  variant.

**Checked.** Every swept configuration (48 to 66 per variant, the ones that fit
shared memory) was compared with the CPU reference on a 133 × 43 extent with
background pixels and partial tiles: the largest error relative to the largest
value was 5.2 × 10⁻⁴ over 1 344 validated runs, and none failed.

**Swept.** TH 4 to 16 rows, RT 2 and 3, 2, 4 or 8 subgroups, weights in
registers or loaded per tap. The best three were re-measured fresh, because
the sweep minimum is selected optimistically. Six runs of the same kernel: the
three full runs (which also re-time the earlier passes) and three chain-only
runs. While busy the GPU held 2820–2865 MHz in P0 with the memory at
10 501 MHz and stayed at or under 60 °C.

**Results** (ms, median of six runs; FP16 accumulate; the last two columns are
the medians of the three full runs):

| Variant | Chain, warm | Chain, cold | Range over six runs, warm / cold | Chosen tile | 3 dispatches, warm / cold | Unfused, warm / cold |
|---|---|---|---|---|---|---|
| 3 layers, 5 × 5 output (KP-16) | 0.128 | 0.140 | 0.121–0.130 / 0.140–0.141 | 26 × 16, 4 subgroups | 0.130 / 0.175 | 0.207 / 0.225 |
| 2 layers, 5 × 5 output | 0.092 | 0.115 | 0.090–0.098 / 0.115–0.121 | 28 × 16, 4 (once 28 × 10, 2) | 0.102 / 0.142 | 0.172 / 0.191 |
| 3 layers, 3 × 3 output | 0.091 | 0.116 | 0.088–0.095 / 0.115–0.116 | 26 × 16, 4 | 0.095 / 0.139 | 0.173 / 0.186 |
| 2 layers, 3 × 3 output | 0.059 | 0.088 | 0.059 / 0.084–0.092 | 28 × 10 or 28 × 16, 4 | 0.064 / 0.106 | 0.135 / 0.151 |

The unfused warm figure reads 0.207 here, against 0.193 in the first table and
0.201–0.203 above, with the same kernels; its cold figure stays within 0.004 ms
of the first (0.222–0.229 against 0.226). The cause was not found. The chain and
3-dispatch figures did not move (3-dispatch KP-16 warm 0.130 against 0.132).

Margin against the conservative budget, warm / cold:

| Variant | Cornell 0.162 | Prospector 0.173 | Whiterun 0.168 | MedTek 0.158 | Dugout Inn 0.120 |
|---|---|---|---|---|---|
| KP-16 | +21 % / +13 % | +26 % / +19 % | +24 % / +16 % | +19 % / +11 % | **−7 % / −17 %** |
| 2 layers, 5 × 5 | +43 % / +29 % | +47 % / +34 % | +45 % / +32 % | +42 % / +27 % | +23 % / +4 % |
| 3 layers, 3 × 3 | +44 % / +28 % | +47 % / +33 % | +46 % / +31 % | +42 % / +27 % | +24 % / +3 % |
| 2 layers, 3 × 3 | +64 % / +46 % | +66 % / +49 % | +65 % / +48 % | +63 % / +45 % | +51 % / +27 % |

**Reading.**

- **In one dispatch KP-16 fits four scenes warm and cold** (11–26 %, against a
  warm range of 0.009 ms and a cold range of 0.001 ms) **and misses Dugout
  Inn by 7 % warm and 17 % cold.** The best of the six runs (0.121 ms) still
  misses Dugout Inn warm, by 1 %. Against the 70 %-of-upper-bound budgets
  (0.158–0.215 ms) it fits all five scenes in both regimes (warm 19–40 %,
  cold 11–35 %).
- **Against the 3-dispatch pass the gain is cold, not warm.** KP-16 reads
  0.128 against 0.130 warm, inside the 0.013 ms spread of the 3-dispatch
  figure, and 0.140 against 0.175 cold. The three smaller variants gain
  0.004–0.010 warm and 0.018–0.027 cold. Against the unfused pass in the same
  runs, KP-16 takes 38 % less time in both regimes.
- **Where the time goes** (KP-16, in the run that also timed truncated kernels;
  each truncated kernel is timed on its own, so these are marginal costs, not
  an exact split): pack 0.014 warm / 0.045 cold; the first two convolutions
  +0.043 / +0.030; the last convolution, 32 logit channels, +0.050 / +0.039;
  softmax and gather +0.024 / +0.027, out of 0.130 / 0.141. The matrix work
  is 71 % of the warm time, the pack 11 % and the gather 18 %. In the 3 × 3
  variant the last convolution and the gather cost +0.021 and +0.011 warm.
- **Dugout Inn is 0.008 ms short warm and 0.020 ms cold** (budget 0.120,
  chain 0.128 / 0.140). The gather's 25 global-memory taps and the pack's 16
  scalar shared-memory stores per pixel were not reworked in these runs; the
  [next subsection](#the-gather-from-shared-memory-timed) moves the taps to
  shared memory, and it does not close the gap.
- **Smaller networks fit Dugout Inn, two of them barely.** Three layers with a
  3 × 3 output and two layers with a 5 × 5 output fit all five scenes in both
  regimes, but Dugout Inn cold sits at +3 % and +4 % (the 2-layer 5 × 5's
  slowest run reads −1 %): on the line, not clear passes. Two layers with a
  3 × 3 output fit every scene in both regimes by at least 27 %. The quality of
  any of them is unmeasured.
- **Alternative A** (30 % of the à-trous time, 0.051–0.074 ms against the lower
  bounds): only two layers with a 3 × 3 output come near. They fit Cornell,
  Prospector, Whiterun and MedTek warm (+15 %, +20 %, +18 %, +13 %), miss
  Dugout Inn by 15 % and every scene cold. Every other variant misses every
  scene.
- **What the numbers do not cover.** The kernel is untuned, throwaway, and
  mine; a production kernel could be faster or slower. Only the tile, the
  subgroup count and the weight placement were swept. The harness reads
  buffers where the engine reads images, and every pixel carries a valid mesh
  id, the worst case for the gather. The engine's pass is between warm and
  cold. Not tried: the gather from a texture, wider pack stores, fewer than 16
  channels, 1 × 1 layers, a non-cooperative-matrix path, other GPUs. The gather
  from shared memory is the next subsection.

### The gather from shared memory, timed

The full-chain pass leaves the gather's own reads open: 25 taps a pixel, each a
colour and a mesh id, from global memory. This subsection moves them into
shared memory. Same harness, extent and method, and the same kernel with two
switches that can be set apart, so that a saving from one is not credited to
the other:

- **Shared taps.** During the pack, the workgroup also copies the colour (8
  bytes) and mesh id (4 bytes) of its tile plus a 2-pixel border into a shared
  cache, out-of-image pixels clamped, and the gather reads its 25 taps from
  there. The cache is 12 bytes a pixel over (TH + 4) × 32 pixels.
- **Pixel-contiguous logits.** The last layer's logits go to the per-subgroup
  scratch column-major, so the gather's one-lane-per-pixel read has no bank
  conflict. Row-major, that read has a 64-byte stride between lanes, a 16-way
  conflict.

The cache is what the tile pays for. The kernel's two layer arrays and its
other shared data take 47 104 of the device's 49 152 bytes at TH = 16, which
leaves 2 048 bytes: 3.2 bytes a pixel for the 640 pixels of a TH = 16 cache,
against the 12 it needs. For the three-layer variants the cache fits only at
TH = 12 (45 056 bytes); TH = 14 needs 49 920.

**Swept.** Each of the four switch settings over TH 4 to 16 rows and 2, 4 or 8
subgroups, RT = 2, weights in registers; the best two re-measured fresh; the
best also timed with the kernel cut after the pack, and cut before the gather.
Four runs of that. Every swept configuration was compared with the CPU reference as
before: 1 088 validations, largest error 5.2 × 10⁻⁴ relative to the largest
value, none failed. The switches-off kernel reproduces the previous
subsection: KP-16 0.128 warm / 0.141 cold against 0.128 / 0.140, pack only
0.013 / 0.046 against 0.014 / 0.045. (The first attempt at this experiment
rewrote the pack for both paths and slowed the switches-off kernel; it was
reverted so the control is the original pack, and its four runs were set aside.)
While busy, 111 of 114 samples at 50 % utilisation or more read 2800–2865 MHz in
P0, memory at 10 501 MHz, at or under 60 °C and 189 W; the other three read
2385–2655 MHz at 62–76 W, not under load.

**KP-16** (ms, median of four runs, range in brackets; the pack and gather
columns are the medians of the best configuration's cut kernels, so they are
marginal costs):

| Switches | Chain, warm | Chain, cold | Tile | Pack only, warm / cold | Gather, warm / cold |
|---|---|---|---|---|---|
| Neither (the control) | 0.128 (0.127–0.129) | 0.141 (0.141–0.142) | 26 × 16, 4 subgroups | 0.013 / 0.046 | +0.021 / +0.028 |
| Shared taps | 0.137 (0.135–0.138) | 0.150 (0.149–0.150) | 26 × 12, 4 | 0.021 / 0.066 | +0.019 / +0.018 |
| Contiguous logits | 0.128 (0.126–0.132) | 0.144 (0.143–0.144) | 26 × 16, 4 | 0.013 / 0.046 | +0.016 / +0.025 |
| Both | 0.138 (0.134–0.140) | 0.152 (0.152–0.153) | 26 × 12, 4 | 0.021 / 0.065 | +0.010 / +0.015 |

The other variants, chain time warm / cold, median of four runs:

| Variant | Neither | Shared taps | Contiguous logits | Both |
|---|---|---|---|---|
| 2 layers, 5 × 5 output | 0.096 / 0.116 | 0.100 / 0.124 | 0.096 / 0.116 | 0.101 / 0.126 |
| 3 layers, 3 × 3 output | 0.091 / 0.117 | 0.099 / 0.120 | 0.093 / 0.118 | 0.103 / 0.121 |
| 2 layers, 3 × 3 output | 0.059 / 0.088 | 0.064 / 0.088 | 0.062 / 0.094 | 0.065 / 0.094 |

(The 2-layer 5 × 5 control reads 0.096 here against 0.092 in the six-run median
of the previous subsection, whose range is 0.090–0.098.)

Margin of KP-16 against the conservative budget, warm / cold:

| Switches | Cornell 0.162 | Prospector 0.173 | Whiterun 0.168 | MedTek 0.158 | Dugout Inn 0.120 |
|---|---|---|---|---|---|
| Neither | +21 % / +13 % | +26 % / +18 % | +24 % / +16 % | +19 % / +10 % | **−7 % / −18 %** |
| Shared taps | +15 % / +7 % | +21 % / +13 % | +18 % / +11 % | +13 % / +5 % | **−14 % / −25 %** |
| Contiguous logits | +21 % / +11 % | +26 % / +17 % | +24 % / +14 % | +19 % / +9 % | **−7 % / −20 %** |
| Both | +15 % / +6 % | +20 % / +12 % | +18 % / +9 % | +13 % / +3 % | **−15 % / −27 %** |

**Reading.**

- **The shared cache makes KP-16 slower, not faster: +0.009 ms in both
  regimes**, with ranges that do not overlap (0.135–0.138 against 0.127–0.129
  warm, 0.149–0.150 against 0.141–0.142 cold). The gather's own cost does fall
  (cold +0.028 to +0.018), but the pack-only time rises by +0.008 warm and
  +0.020 cold, which is more than the gather gives back, and the tile drops
  from 16 rows to 12. The pack-only figure covers the cache fill and the
  smaller tile together; they are not set apart.
- **Contiguous logits alone move nothing in the total.** KP-16 reads 0.128 warm
  in both, and 0.144 against 0.141 cold (non-overlapping ranges, 0.003 ms).
  The gather's marginal cost falls by 0.005 warm and 0.003 cold, so the total
  gives it back somewhere in the kernel; the cut kernels do not say where.
- **Both together** have the cheapest gather (+0.010 / +0.015) and the slowest
  kernel (0.138 / 0.152).
- **No form of KP-16 fits Dugout Inn.** The best (0.128 warm, the control and
  the contiguous logits) is 0.008 ms short, as before. Against the 70 %-of-
  upper-bound budgets (0.158–0.215 ms), all four forms fit all five scenes in
  both regimes; the thinnest margin is 4 % (both switches, cold, Dugout Inn).
- **The smaller variants lose a little too.** Shared taps cost 0.004–0.008 warm
  and 0–0.008 cold across them; the 2-layer 3 × 3 cold figure alone is
  unchanged (0.088 either way). The two borderline fits of the previous
  subsection fall off the line at Dugout Inn cold with the cache: the 2-layer
  5 × 5 goes from +3 % to −3 % (−5 % with both switches), and the 3-layer 3 × 3
  from +3 % to 0 % (−1 %).

**What it does not cover.** The harness gathers from buffers, and the engine
reads images through the texture cache. A gather from a texture was not tried,
nor was any reduction of the pack's cost to pay for the cache; a cache small
enough to keep TH = 16 is the next subsection. The marginal costs are
differences of separately timed kernels and carry about 0.005 ms of noise.

### The gather from a 3-byte cache, timed

The shared cache above lost because 12 bytes a pixel forced a 12-row tile.
At TH = 16 the device has room for about 3 bytes a pixel, which cannot hold a
colour (8 bytes) and can hold a mesh id. This subsection times that cache: the
mesh-id taps (the same-mesh mask and the background test) come from shared
memory, and the 25 colour taps stay in global memory. Same harness, extent and
method.

**What the cache holds.** The low 24 bits of the mesh id, as a 16-bit plane
and an 8-bit plane, `(TH + 4) × 32` pixels: 1 920 bytes at TH = 16, which puts
the kernel at 49 024 of 49 152 bytes. The cache is filled during the pack by
the thread that owns the pixel, out-of-image pixels clamped.

**What it does not hold.** The engine's id is not a 24-bit value. The stable
id is the entity id plus one, 31 bits, and bit 31 marks an alpha-blended
surface with no history (`mesh_id.glsl`, `stableMeshIdsMatch`). The harness's
ids are 0 to 3, so the truncation is lossless here and the CPU comparison cannot
see it, but a cache that kept the engine's contract would hold more than 24
bits or do extra work in the pack to label the ids. **The time below is
therefore a lower bound for a 3-byte cache, not an estimate of a working
one.**

**Swept.** The same sweep as above with the shared taps replaced by this cache:
four runs, each of the four switch settings (cache or none, contiguous logits
or not) per variant, the best two re-measured fresh, the best also timed cut
after the pack and cut before the gather. 1 232 validations against the CPU
reference, largest error 5.2 × 10⁻⁴, none failed. The control and the 12-byte
cache compile to the same SPIR-V as before this edit (compared for KP-16 at
TH = 16, 4 subgroups). While busy, 203 of
214 samples at 50 % utilisation or more read 2800–2865 MHz in P0 (memory 10 501
MHz, at or under 61 °C and 208 W); the other 11 read 1830–2580 MHz at 41–93 W,
six of them in P5 with the memory at 810 MHz.

The controls read slightly lower than in the previous subsection's four runs
(KP-16 0.1245 warm against 0.128, cold the same at 0.141), so figures are
compared within this set of runs only.

**KP-16** (ms, median of four runs, range in brackets; the middle two of four
are averaged, hence 0.1245; the pack and gather columns are marginal costs):

| Switches | Chain, warm | Chain, cold | Tile, shared | Pack only, warm / cold | Gather, warm / cold |
|---|---|---|---|---|---|
| Neither (the control) | 0.1245 (0.124–0.128) | 0.141 (0.141–0.142) | 26 × 16, 47 104 B | 0.013 / 0.046 | +0.025 / +0.028 |
| 3-byte mesh-id cache | 0.1295 (0.125–0.131) | 0.146 (0.146–0.147) | 26 × 16, 49 024 B | 0.018 / 0.062 | +0.023 / +0.026 |
| Contiguous logits | 0.1245 (0.122–0.133) | 0.143 (0.143–0.143) | 26 × 16, 47 104 B | 0.013 / 0.045 | +0.019 / +0.025 |
| Both | 0.134 (0.128–0.138) | 0.151 (0.150–0.159) | 26 × 16 (once 26 × 14) | 0.018 / 0.061 | +0.021 / +0.025 |

The other variants, chain time warm / cold, median of four runs:

| Variant | Neither | 3-byte cache | Contiguous logits | Both |
|---|---|---|---|---|
| 2 layers, 5 × 5 output | 0.091 / 0.115 | 0.096 / 0.118 | 0.092 / 0.117 | 0.097 / 0.123 |
| 3 layers, 3 × 3 output | 0.088 / 0.115 | 0.091 / 0.116 | 0.090 / 0.117 | 0.093 / 0.118 |
| 2 layers, 3 × 3 output | 0.059 / 0.087 | 0.062 / 0.091 | 0.062 / 0.093 | 0.065 / 0.094 |

Margin of KP-16 against the conservative budget, warm / cold (computed from the
unrounded medians):

| Switches | Cornell 0.162 | Prospector 0.173 | Whiterun 0.168 | MedTek 0.158 | Dugout Inn 0.120 |
|---|---|---|---|---|---|
| Neither | +23 % / +13 % | +28 % / +18 % | +26 % / +16 % | +21 % / +11 % | **−4 % / −17 %** |
| 3-byte cache | +20 % / +10 % | +25 % / +16 % | +23 % / +13 % | +18 % / +8 % | **−8 % / −22 %** |
| Contiguous logits | +23 % / +12 % | +28 % / +17 % | +26 % / +15 % | +21 % / +9 % | **−4 % / −19 %** |
| Both | +17 % / +7 % | +23 % / +13 % | +20 % / +10 % | +15 % / +4 % | **−12 % / −26 %** |

**Reading.**

- **The 3-byte cache keeps the tile and still makes KP-16 slower: +0.005 ms
  warm and +0.005 ms cold.** The cold ranges do not overlap (0.146–0.147
  against 0.141–0.142); the warm ranges overlap (0.125–0.131 against
  0.124–0.128), so the warm cost is the median's word, not a clear separation.
  The shared 12-byte cache cost +0.009 in both regimes, so the smaller cache
  cuts the penalty to about half, and it is still a penalty.
- **The gather barely gets cheaper**, +0.025 to +0.023 warm and +0.028 to
  +0.026 cold. The 25 colour taps, eight bytes each, stay in global memory, and
  moving the mesh-id taps saved little, so the mesh-id reads were a small part
  of the gather's cost. The pack-only time rises by +0.005 warm and +0.016
  cold: one more global read of the mesh id per cache pixel and two small
  shared stores.
- **No form fits Dugout Inn**, as before: the control is 0.0045 ms short warm
  in this set of runs, the cache 0.0095.
- **The smaller variants lose 0.003–0.005 warm and 0.001–0.004 cold.** The two
  borderline fits at Dugout Inn cold go from +4 % to +1 % (2 layers, 5 × 5) and
  from +4 % to +3 % (3 layers, 3 × 3), and to −3 % and +2 % with the contiguous
  logits as well.
- **Against the 70 %-of-upper-bound budgets** (0.158–0.215 ms) KP-16 still fits
  all five scenes in both regimes in every form, on the median; the thinnest
  margin is 4 % (both switches, cold, Dugout Inn), and the slowest single run
  of that form, 0.159 cold, is 0.001 ms over.

**What it does not cover.** A gather from a texture, a cache that is lossless
for the engine's ids, and any cheaper way to fill it were not tried. The colour
taps cannot move into a cache at this size.

**Status of NDN-MEAS-007: KP-16, the design's first candidate, fits four of the
five bench scenes and misses Dugout Inn in every form timed; the best form,
one dispatch, is 7 % short warm and 17 % short cold.** NDN-MEAS-007 says that
if no candidate fits, the owner reopens Q4 before Phase 1's capture
infrastructure starts. Whether a candidate fits depends on two things this
design does not decide:

- **Which topology is the candidate.** The PRD leaves the topology to this
  design (NDN-NET-007), and [§4](#4-topology-ndn-net-007) chose KP-16. Smaller
  networks of the same family fit Dugout Inn: three layers with a 3 × 3 output
  and two layers with a 5 × 5 output by 3–4 % cold, two layers with a 3 × 3
  output by 27 %. None has been through quality, so switching candidate on the
  time check alone is a choice put to the owner here, not taken.
- **Whether one scene decides.** NDN-G-002 says every bench scene, and Dugout
  Inn sets the budget at 0.120 ms. KP-16 meets the target on the other four.

Q4's own alternatives are the choices: a looser reading of the target
(alternative B, a better but slower neural stage, which changes the ROADMAP
promise and keeps à-trous the default in raster mode), or a smaller candidate,
or tuning the kernel for the 0.008 ms (6 %) warm shortfall (the two reworks
timed, the gather from shared memory and from a 3-byte mesh-id cache, both made
KP-16 slower). Alternative A (30 %
of the à-trous time) is stricter and is read in the list above.

## 6. The budget (NDN-MEAS-011)

NDN-G-002: neural spatial-stage time at most 70 % of the à-trous time, same
machine, scene and extent. À-trous time lies between #8019's two bounds; the
conservative budget uses the lower one, and Phase 1's dedicated bracket
replaces both with one measured value.

| Scene | À-trous ms, lower – upper | Budget ms, 70 % of lower | 70 % of upper |
|---|---|---|---|
| Cornell | 0.232 – 0.284 | 0.162 | 0.199 |
| FNV Prospector | 0.247 – 0.307 | 0.173 | 0.215 |
| Whiterun | 0.240 – 0.299 | 0.168 | 0.209 |
| MedTek | 0.226 – 0.283 | 0.158 | 0.198 |
| Dugout Inn | 0.171 – 0.226 | **0.120** | 0.158 |

(RTX 4070 Ti, driver 580.196.07, 853 × 480, release build, `--bench-mode
renderer-static`; #8019.)

**Operations per pixel.** #8018's square layers and its 16- and 32-channel-input layers
ran at 25–33 TMAC/s (51–66 TFLOPS), which at 409 440 pixels is **7 000 to 14 000
multiply-accumulates per pixel** across the five budgets. The time budget binds,
not the count: throughput depends on the layer shape (64→16 reaches 15 TMAC/s
and 16→32 reaches 33), so the same count costs different times. A layer list
is checked against the milliseconds of [§5](#5-fit-check-ndn-meas-007).

## 7. Weights and capture formats

### Weights file (NDN-NET-003, NDN-NET-004, NDN-NET-008)

Little-endian. One file serves every game (NDN-NET-002).

| Offset | Field |
|---|---|
| 0 | Magic `NDNW` |
| 4 | Format version, `u32` |
| 8 | Topology id, `u32` (1 = KP-16, registered here) |
| 12 | Layer count, `u32` |
| 16 | Parameter count, `u32` (weights and biases) |
| 20 | Manifest length in bytes, `u32` |
| 24 | Layer table: per layer `c_in u16, c_out u16, taps u8, activation u8` |
| … | Weights as FP16 in `[tap][c_in][c_out]` order — the layout #8018's kernel loads straight into the B tile — then biases as FP16 |
| … | Provenance manifest, UTF-8 JSON: every training scene with data class, licence, target tier and frame count, training-tool commit, seed, and the pair count per history-age bucket ([§9](#9-history-age-buckets-ndn-data-015)) and per ray quality tier |

The loader rejects, with a log line naming which: a wrong magic, version or
topology id (NDN-NET-003); a length that is not the one the layer table
implies, a parameter count that disagrees with it, or a truncated file; a
non-finite weight (NDN-NET-008). The weights stay FP16 in the file because
the kernel loads them as FP16.

### Capture format (NDN-DATA-001, NDN-DATA-002)

`write_linear_exr(path, width, height, rgb)` in
`crates/renderer/src/vulkan/context/linear_capture.rs` writes one
three-channel 32-bit float image. The same writer accepts named layers for a
denoiser capture, so all features, the spatial output and the paired target
are in one OpenEXR file per frame:

| Layer | Content |
|---|---|
| `color` | Spatial-stage input (SVGF temporal output) |
| `variance`, `age` | From the moments image (μ₂ − μ₁², history age) |
| `normal`, `depth`, `albedo`, `motion`, `meshid` | The feature buffers the stage reads |
| `alpha_blend` | Mesh-ID bit 31 preserved as an exact scoring mask |
| `output` | The spatial stage's output |
| `target` | The target image, with `target_tier` and `target_frames` |
| `r0_valid` | 1 where the pixel is in R0's valid set ([§15](#15-r0-coverage-ndn-data-014)), 0 elsewhere; written with `target=R0` |

The R0 target file carries the `target` and `r0_background` layers. The
`r0_background` layer identifies zero-clear background from depth and mesh ID.
The material half of `r0_valid` comes from a same-pose `gi_eligible` debug
capture, which uses the shader's RCG-VAL-002 predicate.

Metadata rides in the file header (string attributes) and in the
`run-metadata.txt` / `manifest.tsv` pair of
[Renderer Evaluation](renderer-evaluation.md#quick-start): commit, render
extent, bench mode, camera pose, frame index, SVGF history age, ray quality
tier, upscaler, jitter setting, target tier, target frame count, scene
identity. Local-scene captures are written only under a directory the user
names (NDN-DATA-005).

For a same-pose Cornell pair, first write an R0 average and then capture the
one-frame stage input and output against it:

```bash
cargo run --release -- --cornell --bench-frames 260 --bench-mode renderer-static \
  --bench-camera pan --bench-camera-hold-at 30 --rt-test-ray-quality-tier 3 \
  --upscaler taa --rt-test-no-jitter --linear-capture /tmp/denoiser/pan_r0.exr \
  --linear-capture-tap r0-target --linear-capture-frames 16
cargo run --release -- --cornell --bench-frames 260 --bench-mode renderer-static \
  --bench-camera pan --bench-camera-hold-at 30 --rt-test-ray-quality-tier 3 \
  --upscaler taa --rt-test-no-jitter --render-debug-mode gi_eligible \
  --linear-capture /tmp/denoiser/pan_gi_eligible.exr --linear-capture-tap pre-bloom
cargo run --release -- --cornell --bench-frames 260 --bench-mode renderer-static \
  --bench-camera pan --bench-camera-hold-at 30 --rt-test-ray-quality-tier 3 \
  --upscaler taa --rt-test-no-jitter --linear-capture /tmp/denoiser/pan_atrous.exr \
  --linear-capture-tap denoiser --linear-capture-target /tmp/denoiser/pan_r0.exr \
  --linear-capture-target-mask /tmp/denoiser/pan_gi_eligible.exr
```

The capture command also writes `run-metadata.txt` and `manifest.tsv` beside
the EXR. `--linear-capture-discontinuity-at F
--linear-capture-after-discontinuity N` forces a temporal discontinuity at
frame F and captures frame F + N. That pair of options must fit inside the
bench's frame range.

## 8. Timer bracket (NDN-MEAS-001, NDN-MEAS-002)

`SvgfPipeline::dispatch_temporal` and `dispatch_atrous` are separate calls in
`context/post_passes.rs`. `TimerPass::SpatialStage` brackets only the à-trous
dispatch and is nested in `Svgf` beside `ShadowFilter`. Its
`gpu_spatial_stage=` token is included in the bench line's `BENCH_GPU_KEYS`
list. The line identifies the active baseline as `spatial_stage=atrous`.
Neural-stage selection and its condition log are pending the topology and
fallback work in later phases.

## 9. History-age buckets (NDN-DATA-015)

The temporal pass stores the history age per pixel, capped at `1 / floor`
under motion (5 at floor 0.2, 2 during a recovery window at 0.5) and at 255
when parked (`svgf_temporal.comp`). The buckets, on the age recorded in the
capture:

| Bucket | Age | What it is |
|---|---|---|
| B0 | 1 | No history: first frame, disocclusion, the cut frame |
| B1 | 2 – 4 | Recovery window and fresh disocclusions (α ≥ 0.2) |
| B2 | 5 – 15 | Moving camera at its cap, and the first frames after a recovery window |
| B3 | 16 – 63 | Settling, parked |
| B4 | 64 – 255 | Converged |

A parked camera fills B4 almost alone; B0 and B1 need a forced discontinuity
(NDN-DATA-016). The manifest lists the pair count per bucket.

## 10. Moving-camera instability frames (NDN-TMP-007)

`upscaler_quality.rs` runs 60 frames per path (`FRAMES = 60`, frames 0–59).
The `cut` path jumps at frame `ceil(0.8 × 59) = 48`
(`BenchCameraPath::is_cut_frame`, `byroredux/src/bench_camera.rs`) and opens an
8-frame recovery window (`BENCH_CUT_RECOVERY_FRAMES =
SVGF_TAA_STREAMING_RECOVERY_FRAMES = 8`, `byroredux/src/app_step.rs`,
`streaming_helpers.rs`). Before the jump the camera sits at the origin pose;
after it, at the orbit path's far end.

| Path | Pair of consecutive frames | Why |
|---|---|---|
| `pan`, `orbit`, `dolly` | 30 and 31 | Mid-run, camera moving |
| `cut` | 58 and 59 | 10 and 11 frames after the jump, past its recovery window; history young (ages of a few frames, buckets B1–B2) |

No pair straddles frame 48: a pair across the jump compares two different
views and measures the jump, not the stage. The `cut` camera is parked on
both sides of the jump, so its pair measures a parked image that is still
converging, not camera motion; the moving-camera claim rests on `pan`,
`orbit` and `dolly`. Each pair is captured as NDN-TMP-005 captures its pair:
two runs ending on consecutive frames, because a capture of frame N + 1 is
skipped while frame N's is in flight.

## 11. Open items for Phase 1

These owner and implementation questions remain after the Phase 0 checks
recorded under #8021. Q4 is reopened for the owner. Phase 1 measurement and
capture work proceeds while the topology decision is pending because its
baseline captures and spatial-stage timer also serve the existing à-trous path.

1. **Q4, or the choice of candidate, is reopened for the owner** ([§5](#5-fit-check-ndn-meas-007)):
   in one dispatch KP-16 fits four of five scenes in both regimes and misses
   Dugout Inn (7 % warm, 17 % cold). Smaller variants fit it (two layers with a
   3 × 3 output by at least 27 %), with no evidence yet that a network that
   small denoises well enough. The à-trous timer and capture baseline can
   proceed while the owner resolves Q4. Which regime the eventual neural pass
   runs in is not known until a candidate is implemented; it decides Dugout
   Inn only for the smaller variants.
2. **[§4](#4-topology-ndn-net-007) uses 16 × 16 × 16 FP16**, which the RTX
   4070 Ti reports ([§14](#14-cooperative-matrix-shape-table-ndn-inf-005)); the
   RADV Raphael lists no `VK_KHR_cooperative_matrix` extension and llvmpipe
   reports only 8 × 8 × 8 shapes.
3. **The ROADMAP row** says "~1–2 MB" of weights while the budget allows
   about 20 KB ([§4](#4-topology-ndn-net-007)); the row is not edited here.

## 12. Shader toolchain fixture (NDN-INF-006)

Checked 2026-12-12 outside the engine for #8016 (no repository file changed);
recorded here 2026-12-29. The tools are the two versions
`scripts/check-shader-artifacts.sh` pins (`expected_versions`): **glslang
16.4.0** with SPIRV-Tools v2026.3 on the development machine, and **glslang
16.2.0** with SPIRV-Tools v2026.1 in an `ubuntu:26.04` container installed as
the CI `shader-artifacts` job installs it.

The standalone fixture is one 16 × 16 × 16 FP16 cooperative-matrix
multiply-add at subgroup scope, loaded from and stored to storage buffers:

```glsl
#version 450
#pragma use_vulkan_memory_model
#extension GL_KHR_cooperative_matrix : require
#extension GL_KHR_memory_scope_semantics : require
#extension GL_KHR_shader_subgroup_basic : require
#extension GL_EXT_shader_explicit_arithmetic_types_float16 : require

layout(local_size_x = 32, local_size_y = 1, local_size_z = 1) in;

layout(set = 0, binding = 0) buffer ABuf { float16_t a[]; };
layout(set = 0, binding = 1) buffer BBuf { float16_t b[]; };
layout(set = 0, binding = 2) buffer CBuf { float16_t c[]; };

void main() {
    coopmat<float16_t, gl_ScopeSubgroup, 16, 16, gl_MatrixUseA> ma;
    coopmat<float16_t, gl_ScopeSubgroup, 16, 16, gl_MatrixUseB> mb;
    coopmat<float16_t, gl_ScopeSubgroup, 16, 16, gl_MatrixUseAccumulator> mc =
        coopmat<float16_t, gl_ScopeSubgroup, 16, 16, gl_MatrixUseAccumulator>(float16_t(0.0));
    coopMatLoad(ma, a, 0, 16, gl_CooperativeMatrixLayoutRowMajor);
    coopMatLoad(mb, b, 0, 16, gl_CooperativeMatrixLayoutRowMajor);
    mc = coopMatMulAdd(ma, mb, mc);
    coopMatStore(mc, c, 0, 16, gl_CooperativeMatrixLayoutRowMajor);
}
```

**Plain `-V` (the script's invocation) compiles but the module is invalid.**
`glslangValidator -V -I<shader_root>` exits 0 and emits SPIR-V 1.0 declaring
`OpExtension "SPV_KHR_vulkan_memory_model"`, `OpCapability VulkanMemoryModel`
and `OpCapability CooperativeMatrixKHR` on both compiler versions. Removing
the `#pragma` changes nothing: glslang adds the capabilities itself.
`spirv-val` rejects the module with `SPV_KHR_vulkan_memory_model extension
requires SPIR-V version 1.3 or later.` under its default environment and under
`--target-env` vulkan1.0, 1.1, 1.2, 1.3 and spv1.5 on 16.4.0; 16.2.0 gives
the same module and the same error under the default environment.

**A per-shader target environment validates.**

| Invocation | SPIR-V | glslang 16.2.0 `spirv-val` | glslang 16.4.0 `spirv-val` |
|---|---|---|---|
| `-V` (plain) | 1.0 | Rejected (default env) | Rejected (default env and vulkan1.0–1.3 / spv1.5 target env) |
| `--target-env vulkan1.1` | 1.3 | **Passes** (default env) | **Passes** (default env and matching `--target-env vulkan1.1`) |
| `--target-env vulkan1.2` | 1.5 | **Passes** (default env) | **Passes** (default env and matching `--target-env vulkan1.2`) |
| `--target-env vulkan1.3` | 1.6 | **Passes** (default env) | **Passes** (default env and matching `--target-env vulkan1.3`) |

`vulkan1.1` is the lowest target that validates; `vulkan1.2` gives the
SPIR-V 1.5 mapping the extension specifies. For each of the four invocations
(plain, 1.1, 1.2, 1.3), the 16.2.0 and 16.4.0 outputs have the same SHA-256
(the first 16 hex digits were compared), so the script's compiler-parity pin
is not an obstacle to a neural shader built with a target environment.

**Reflection cannot parse the module with the locked `rspirv`.** Running
`reflect_bindings` and `spirv_version` from
`crates/renderer/src/vulkan/reflect.rs` (built against the locked
dependencies) fails on all four modules with `SPIR-V parse failed:
ConsumerError(DetachedInstruction(… TypeCooperativeMatrixKHR …))`. A probe of
the same build parses the committed `taa.comp.spv` and returns its ten
bindings. The cause is the locked `rspirv` 0.12.0+sdk-1.3.268.0: its
hand-written `grammar::reflect::is_type` does not list
`OpTypeCooperativeMatrixKHR`, so its loader refuses the instruction.
`rspirv` 0.13.0+sdk-1.4.341.0 takes `Op::is_type` from the generated `spirv`
0.4 crate, which lists it, and parsed all four modules. `validate_set_layout`
goes through `reflect_bindings`, so a pipeline built from a cooperative-matrix
shader fails at startup until reflection handles it. Not checked: whether
`reflect.rs` compiles unchanged against `rspirv` 0.13, and what else in the
workspace depends on 0.12.

**Consequences for Phase 3 (not changed here).**
- `scripts/check-shader-artifacts.sh` compiles every `.comp` with plain `-V`
  and byte-compares, so a neural shader built with `--target-env` would report
  `DRIFT`; the script needs a per-shader target environment.
- The `reflect.rs` test that requires listed shaders to be SPIR-V 1.0 (#1929)
  lists shaders explicitly, so the neural shader stays out of it unless added.
- Reflection needs either an `rspirv` bump (a locked-dependency change the
  owner may want to approve) or an exemption path for that shader.
- Running the fixture on a device and timing a layer there is NDN-MEAS-010's
  microbenchmark ([§13](#13-cooperative-matrix-layer-microbenchmark-ndn-meas-010)), not
  NDN-INF-006.

## 13. Cooperative-matrix layer microbenchmark (NDN-MEAS-010)

Measured 2026-12-12 outside the engine for #8018; throwaway code, not kept
(nothing in the repository changed). Built with the NDN-INF-006 toolchain
([§12](#12-shader-toolchain-fixture-ndn-inf-006)):
`glslangValidator -V --target-env vulkan1.2`.

**What was timed.** One 3 × 3 convolution plus ReLU on FP16 NHWC activations
with a one-pixel zero border, written as an implicit GEMM on cooperative
matrices (16 × 16 × 16, subgroup scope): the A tile is a 16-pixel ×
16-input-channel slice shifted by the tap, the B tile is a 16 × 16 slice of
the `[tap][C_in][C_out]` weights, and the accumulator is stored back as FP16.
Matrix loads read straight from storage buffers (no shared memory). Each
subgroup computes `16·MT` pixels × `16·NT` output channels; for every layer
shape the sweep tried `MT ∈ {1, 2, 4}` × `NT ∈ {1, 2, 3, 4}` (those that
divide the width) and reports the fastest. Both accumulator types in the
device's shape list were run: FP32 and FP16 accumulate with FP16 inputs. Bias,
skip connections, resampling and input packing are not included.

**Correctness first.** All 156 kernel variants were checked against a CPU
reference on a 64 × 8 extent: maximum error relative to the largest output
3.6 × 10⁻⁴ with FP32 accumulate and 4.6 × 10⁻³ with FP16 accumulate (the FP16
output rounding is about 1 × 10⁻³).

**Host.** About 350 lines of throwaway Rust on `ash`: a Vulkan 1.3 device with
`VK_KHR_cooperative_matrix`, `vulkanMemoryModel`, `shaderFloat16` and
`storageBuffer16BitAccess`, device-local buffers, and one compute pipeline per
variant. It printed the device's `VkCooperativeMatrixPropertiesKHR` list: 11
entries, including M16 N16 K16 with FP16 inputs and either FP16 or FP32
accumulate, which is what the kernel uses. Neither the kernel nor the host is
kept; the full kernel source is in the #8018 measurement comment.

**Method.** RTX 4070 Ti, driver 580.196.07 (Vulkan 1.4.312, subgroup size 32,
timestamp period 1 ns). Per layer shape, 40 dependent dispatches (ping-pong
buffers when in = out, a compute→compute memory barrier after each) between
two timestamp queries; 25 repetitions, the first 6 discarded; the figure is
the per-layer mean of a repetition, and the tables give the median with
min–max over the remaining 19. Weights use He initialisation so activations
stay in range. During the runs the SM clock sampled at a median of 2835 MHz
(minimum 2610), power about 260 W, temperature at most 68 °C, so there was no
throttling. The GPU was not dedicated to the run: the desktop session was
running on it (22 % utilisation in one sample before the runs). Two full
sweeps at 853 × 480 (all shapes except widths 48 and 96, which the first sweep
lacked) agreed to within 14 % per row (for example 32→32 with FP32 accumulate:
median 0.116 ms in one, 0.131 ms in the other, minima 0.110 and 0.111), so
differences under about 15 % are noise.

**Extents.** The default render extent is **853 × 480**: the engine's default
output is 1280 × 720 and the default upscaler is FSR 3.1 Quality, whose render
extent the FSR plan lists as 853 × 480. **1280 × 720** is also given (Native
AA, or a 1920 × 1080 output at Quality). Rows are padded to a multiple of
`16·MT` pixels (853 → 864, or 896 for MT = 4), so the times include up to 5 %
of padding work; TFLOPS use the true pixel count. The copy floor is a plain
buffer copy of the same number of activation bytes, a lower bound for any
layer of that width.

**853 × 480** (milliseconds per layer, median of the best tile variant; min–max
over the 19 timed repetitions in brackets):

| Layer (in→out) | FP32 accumulate | FP16 accumulate | FP32-acc TFLOPS | Copy floor | Tile variants tried |
|---|---|---|---|---|---|
| 16→16 | 0.030 (0.030–0.035) | 0.025 (0.025–0.026) | 62 | 0.011 | 3 |
| 16→32 | 0.057 (0.054–0.071) | 0.048 (0.048–0.070) | 66 | — | 6 |
| 32→16 | 0.071 (0.066–0.083) | 0.068 (0.066–0.078) | 53 | — | 3 |
| 32→32 | 0.131 (0.111–0.135) | 0.112 (0.111–0.115) | 58 | 0.063 | 6 |
| 16→64 | 0.148 (0.147–0.151) | 0.147 (0.146–0.150) | 51 | — | 9 |
| 32→64 | 0.248 (0.245–0.255) | 0.190 (0.189–0.203) | 61 | — | 9 |
| 64→16 | 0.245 (0.241–0.255) | 0.240 (0.237–0.248) | 31 | — | 3 |
| 64→32 | 0.386 (0.364–0.457) | 0.370 (0.366–0.391) | 39 | — | 6 |
| 48→48 | 0.256 (0.238–0.315) | 0.210 (0.208–0.212) | 66 | 0.188 | 6 |
| 64→64 | 0.504 (0.500–0.592) | 0.441 (0.423–0.489) | 60 | 0.263 | 9 |
| 96→96 | 1.465 (1.412–1.531) | 1.287 (1.284–1.298) | 46 | 0.370 | 9 |
| 128→128 | 2.142 (2.042–2.356) | 1.854 (1.818–1.880) | 56 | 0.514 | 9 |

**1280 × 720** (same method):

| Layer (in→out) | FP32 accumulate | FP16 accumulate | FP32-acc TFLOPS | Copy floor | Tile variants tried |
|---|---|---|---|---|---|
| 16→16 | 0.096 (0.094–0.101) | 0.095 (0.094–0.098) | 44 | 0.080 | 3 |
| 16→32 | 0.209 (0.202–0.222) | 0.203 (0.200–0.210) | 41 | — | 6 |
| 32→16 | 0.207 (0.200–0.214) | 0.214 (0.198–0.227) | 41 | — | 3 |
| 32→32 | 0.280 (0.267–0.295) | 0.270 (0.267–0.289) | 61 | 0.274 | 6 |
| 16→64 | 0.340 (0.331–0.345) | 0.354 (0.347–0.377) | 50 | — | 9 |
| 32→64 | 0.551 (0.540–0.579) | 0.420 (0.403–0.431) | 62 | — | 9 |
| 64→16 | 0.566 (0.546–0.580) | 0.553 (0.534–0.581) | 30 | — | 3 |
| 64→32 | 0.777 (0.765–0.794) | 0.862 (0.839–0.896) | 44 | — | 6 |
| 48→48 | 0.502 (0.500–0.512) | 0.449 (0.449–0.465) | 76 | 0.440 | 6 |
| 64→64 | 1.137 (1.049–1.225) | 0.894 (0.893–0.916) | 60 | 0.547 | 9 |
| 96→96 | 2.978 (2.909–3.182) | 2.882 (2.847–2.910) | 51 | 0.820 | 9 |
| 128→128 | 4.087 (3.979–4.667) | 3.909 (3.840–3.949) | 66 | 1.172 | 9 |

**Reading the numbers.**

- At the default extent a square layer costs about 0.11–0.13 ms at 32
  channels, 0.44–0.50 ms at 64 and 1.85–2.14 ms at 128. A first layer from 16
  feature channels costs 0.057 ms into 32 channels and 0.148 ms into 64; a
  last layer to 16 channels costs 0.071 ms from 32 and 0.245 ms from 64.
- Time grows roughly with the square of the width (32→32 to 64→64 is 3.8×,
  64→64 to 128→128 is 4.2×) and with pixel count: 853 × 480 → 1280 × 720 is
  2.25× the pixels and the square layers of 32 to 128 channels grow 1.9–2.3×;
  16→16 grows 3.2× because at 853 × 480 its activations fit in cache.
- Square widths of 16, 32, 48, 64 and 128 reach 56–66 TFLOPS with FP32
  accumulate at 853 × 480 (44–76 at 1280 × 720). 96 and the mixed 64→16 and
  64→32 shapes reach 30–50. At 1280 × 720 the 32→32 layer sits on its copy
  floor, so it is memory-bound, not matrix-bound.
- At 853 × 480 the 16-channel activations (13 MB per buffer) fit in the
  4070 Ti's L2 cache across the chain and the 32-channel ones (26 MB per
  buffer, 53 MB for the pair) are near its limit; wider layers stream from
  memory.
- FP16 accumulate was within the noise of FP32 accumulate on most shapes and
  up to about 25 % faster on 32→64 and 64→64; one row, 64→32 at 1280 × 720,
  was 11 % slower.

**For NDN-MEAS-007 and NDN-MEAS-011.** These are per-layer costs at one
extent. The fit check multiplies them by the layer count of a candidate and
adds the work that is not a matrix multiply (feature packing from the G-buffer
formats, bias and activation if not fused, any resampling, the final weighting
or output stage); the budget they are compared with is 70 % of the à-trous
stage's time ([§6](#6-the-budget-ndn-meas-011)). This section does not state a
verdict on the 70 % budget. The existing `gpu_svgf` timer covers SVGF
temporal, the à-trous stage and the shadow filter together (NDN-MEAS-001), so
the à-trous time alone was not isolated for this microbenchmark; #8019
measured it afterwards.

## 14. Cooperative-matrix shape table (NDN-INF-005)

Probed on the development machine on 2026-12-29. `vulkaninfo --summary`
enumerated the three physical devices; a throwaway C probe of
`vkGetPhysicalDeviceCooperativeMatrixPropertiesKHR` (resolved through
`vkGetInstanceProcAddr`) dumped each device's
`VkCooperativeMatrixPropertiesKHR` array. `vulkaninfo --text` alone prints only
the extension's feature struct and supported stages, not the per-(M, N, K,
component type) property array, so the probe calls the query directly. The raw
rows are checked in at
[`neural-denoiser-device-shapes.tsv`](neural-denoiser-device-shapes.tsv). The
2026-12-12 `vulkaninfo` observation in the PRD (NVIDIA driver 580.196.07) saw
the same extension availability; the dumps below were re-probed after that
driver reported 580.196.11.

| Device class | Device | Driver / Vulkan API | `VK_KHR_cooperative_matrix` | `cooperativeMatrix` | `robustBufferAccess` | Shapes |
|---|---|---|---|---|---|---:|
| Discrete GPU | NVIDIA GeForce RTX 4070 Ti | NVIDIA 580.196.11 / 1.4.312 | revision 2 | `true` | `false` | 11 |
| Integrated GPU | AMD Ryzen 9 7950X 16-Core Processor (RADV RAPHAEL_MENDOCINO) | Mesa 26.2.4-1ubuntu1 / 1.4.354 | **not listed** | — | — | 0 |
| CPU / software | llvmpipe (LLVM 22.1.8, 256 bits) | Mesa 26.2.4-1ubuntu1 / 1.4.354 | revision 2 | `true` | `true` | 4 |

Where the extension is listed, `VkPhysicalDeviceCooperativeMatrixPropertiesKHR`
reports supported stage `COMPUTE` only, and every entry below has
`saturatingAccumulation = false` and `scope = SUBGROUP`.

**Discrete GPU — NVIDIA GeForce RTX 4070 Ti** (11 properties):

| M | N | K | A type | B type | C type | Result type |
|---:|---:|---:|---|---|---|---|
| 16 | 16 | 16 | `FLOAT16` | `FLOAT16` | `FLOAT16` | `FLOAT16` |
| 16 | 8 | 16 | `FLOAT16` | `FLOAT16` | `FLOAT16` | `FLOAT16` |
| 16 | 8 | 8 | `FLOAT16` | `FLOAT16` | `FLOAT16` | `FLOAT16` |
| 16 | 16 | 16 | `FLOAT16` | `FLOAT16` | `FLOAT32` | `FLOAT32` |
| 16 | 8 | 16 | `FLOAT16` | `FLOAT16` | `FLOAT32` | `FLOAT32` |
| 16 | 8 | 8 | `FLOAT16` | `FLOAT16` | `FLOAT32` | `FLOAT32` |
| 16 | 16 | 32 | `UINT8` | `UINT8` | `UINT32` | `UINT32` |
| 16 | 16 | 32 | `SINT8` | `SINT8` | `SINT32` | `SINT32` |
| 16 | 8 | 32 | `UINT8` | `UINT8` | `UINT32` | `UINT32` |
| 16 | 8 | 32 | `SINT8` | `SINT8` | `SINT32` | `SINT32` |
| 16 | 16 | 16 | `BFLOAT16` | `BFLOAT16` | `FLOAT32` | `FLOAT32` |

**Integrated GPU — AMD RADV RAPHAEL_MENDOCINO**: `VK_KHR_cooperative_matrix` is
not listed, so there are no `VkCooperativeMatrixPropertiesKHR` entries. The
neural stage therefore uses the à-trous fallback there (NDN-INF-003).

**CPU / software — llvmpipe** (4 properties):

| M | N | K | A type | B type | C type | Result type |
|---:|---:|---:|---|---|---|---|
| 8 | 8 | 8 | `FLOAT16` | `FLOAT16` | `FLOAT16` | `FLOAT16` |
| 8 | 8 | 8 | `FLOAT16` | `FLOAT16` | `FLOAT32` | `FLOAT32` |
| 8 | 8 | 8 | `UINT8` | `UINT8` | `UINT32` | `UINT32` |
| 8 | 8 | 8 | `SINT8` | `SINT8` | `SINT32` | `SINT32` |

**What the table means for M54.**

- The development RTX 4070 Ti has the 16 × 16 × 16 FP16 shape the first
  topology uses ([§4](#4-topology-ndn-net-007)) with either FP16 or FP32
  accumulator, plus 16 × 8 × 16 and 16 × 8 × 8 at K = 8 or 16.
- No `(M, N, K)` shape is shared between the discrete GPU and llvmpipe:
  NVIDIA's FP16 shapes are M = 16, K = 8/16 and llvmpipe's are 8 × 8 × 8. Both
  expose FP16 inputs with FP16 or FP32 accumulator, but a 16 × 16 × 16 network
  cannot run its cooperative-matrix path on llvmpipe as reported. llvmpipe is
  CPU software and production rejects it (NDN-INF-003), so this is a limit on
  any future opt-in validation lane, not on the production discrete path.
- The RADV Raphael integrated GPU is a supported target without cooperative
  matrices; its neural path is unavailable and the fallback is à-trous.
- These three classes are the devices present on the reference host. No other
  GPU class was available to probe; a new class is added by extending the TSV
  from its own `vulkaninfo`/query dump.

## 15. R0 coverage (NDN-DATA-014)

Checked 2026-12-29 for #8020. R0 reads attachment 0 (`outColor`) in
`--render-debug-mode indirect_only`; SVGF temporal reads attachment 4
(`raw_indirect`) through `currIndirectTex` (`svgf_temporal.comp`, binding 0).
The two carry the same estimator `indirectLight`, but they are written by
different shader branches and different blend states. R0 therefore matches
SVGF temporal's input only on the pixels below. The valid set is a per-pixel
`r0_valid` mask in the capture (§7): every `0` pixel is excluded from the
R0 target (written as zero) and from training and scoring.

### Which pixels R0 uses

| Pixel class | R0 (`outColor`, attachment 0) | SVGF temporal input (`raw_indirect`, attachment 4) | `r0_valid` |
|---|---|---|---|
| Opaque eligible surface that reaches `triangle.frag`'s lit tail (including alpha-tested cut-outs that survive discard) | `viewIndirectOnly` writes `outColor = (indirectLight, 1)`; composite returns it unmodified in `rawDebug` | the normal tail writes `outRawIndirect = (indirectLight, 1)` | **1** when `giMaterialEligible` is true; the separate debug capture writes the same predicate |
| Alpha-blended lit draw reaching the tail | `viewIndirectOnly` sets alpha 1.0, so the HDR blend writes the draw's `indirectLight` unweighted; an additive blend adds it to the receiver instead of covering it | the auxiliary blend (`pipeline.rs` lines 642-654) uses `SRC_ALPHA` / `ONE_MINUS_SRC_ALPHA` with `finalAlpha`, so SVGF sees `a · I_draw + (1 - a) · I_behind`; mesh-id bit 31 also sends the pixel through SVGF's no-history path | **0** |
| Refractive glass (`BlendGBuffer::PreserveOpaque`) and portal windows | the glass early return (`triangle.frag` lines 3002-3019) writes `glassSurface` with `resolvedAlpha` to `outColor`; the portal-window return (lines 2332-2335) writes the transmitted sky/glass | `PreserveOpaque` masks `raw_indirect` and `albedo` `no_write` (`pipeline.rs` lines 733-763), so SVGF keeps the opaque receiver's `raw_indirect`; a portal window's `outRawIndirect` carries its own coverage | **0** |
| Other early returns: `MATERIAL_KIND_EFFECT_SHADER` (effect meshes and particle billboards), `FIRE_REFRACTION`, `DAYLIGHT_BACKDROP`, `MATERIAL_KIND_NO_LIGHTING` | these return before the ordinary eligibility branch and produce emit, distorted scene, outdoor sky or unlit output | their raw-indirect output is zero or preserves the receiver under coverage blending | **0** — each writes black in `gi_eligible` |
| Water | normal rendering coverage-composites water over the receiver | normal water writes `outRawIndirect.a = alpha` with RGB zero | **0** — the dedicated debug path writes an opaque black mask overlay |
| Procedural groundcover blades | the blade shader adds its own colour while leaving receiver raw indirect underneath | it does not write its own raw-indirect estimator | **0** — the non-participant debug path writes black for this view |
| Particles (billboards vs converted volumes) | a billboard particle is an alpha-blended `MATERIAL_KIND_EFFECT_SHADER` quad (`render/particles.rs`) and takes the effect-shader return, so R0 carries its emit. A smoke/fog/thermal emitter converted at the NIF→ECS boundary to a `FogVolume` draws no triangle and writes nothing to either main-pass attachment | a billboard writes `outRawIndirect = 0` with alpha 0, preserving the receiver's `raw_indirect`; a converted volume also leaves `raw_indirect` to the receiver (volumetrics run after SVGF and raw debug returns before them) | billboard **0**; a pixel covered only by a converted volume takes the mask of the underlying surface/background below |
| Background | `rawDebug` returns the HDR clear colour | `raw_indirect` clears to zero and SVGF passes it through when `mesh_id == 0` | **1** where depth and mesh ID identify zero-clear background, stored in `r0_background`; **0** for non-black clear RGB |
| Edge pixels | with zero jitter both halves rasterize pixel centres, so an edge pixel has the same surface owner in both halves; N-frame R0 then averages only the stochastic GI estimator, not geometric coverage. With projection jitter, the N-frame average mixes surfaces across the edge while one frame's feature buffers have one owner | same | **1** under the zero-jitter setting below with a frozen scene clock (`--bench-mode renderer-static`) at the parked pose; **0** if the paired input half is jittered or geometry moves between frames |

The classification is produced by `gi_eligible` from the same material
eligibility predicate used by GI transport, with alpha-blended fragments
excluded from the diagnostic output and filtered again from the captured
mesh-ID history bit. Custom effect, refraction, daylight,
unlit, water and groundcover paths explicitly paint ineligible pixels black.
The R0 target capture contributes only the zero-clear background layer. The
loader unions that layer with the shader eligibility capture and checks their
extent and pose metadata before attaching `r0_valid` to the denoiser EXR.

### Which jitter setting R0 uses

R0 uses **zero projection jitter (pixel centres) and no depth-of-field
aperture jitter (pinhole)**.

- `indirect_only` is a raw-output view (`render_debug_requires_raw_output` is
  true for any mode except `final` and the legacy pass-through modes,
  `shader_constants.rs` lines 61-67). Under TAA, `taa_jitter_gate` returns
  false (`assemble_camera_and_lights.rs` lines 308-319). Under FSR,
  `is_fsr_dispatch_active` is false because raw debug forces the native blit
  (`draw.rs` lines 67-76), the FSR arm takes its zero-jitter branch
  (`assemble_camera_and_lights.rs` lines 323-346), and FSR's projection
  jitter is not uploaded. The temporary `BYRO_TMP_JITTER_IN_DEBUG` override
  is a noise-bisection aid and must not be set for a capture.
- The legacy DOF aperture jitter is not gated by raw-output mode:
  `fsr_gated_dof(dof, self.is_fsr_dispatch_active())` passes the authored
  aperture through when FSR is inactive (`assemble_camera_and_lights.rs`
  lines 390-401). No producer sets `Camera::aperture` non-zero today (the
  default in `crates/core/src/ecs/components/camera.rs` is 0 and the only
  writer is the loading-screen zero), so R0 is pinhole in practice; Phase 1's
  capture mode must force/assert `aperture == 0` on an R0 run so a future DOF
  path cannot introduce lens jitter.
- The paired input half must be captured at the same zero projection jitter.
  Today TAA is the one path that can switch it off while keeping the frame
  path (`--upscaler taa --rt-test-no-jitter`, `cli_args.rs` lines 268-272);
  FSR needs its jitter for reconstruction and has no such flag. Phase 1's
  capture mode must pin projection jitter off for both halves of an R0 pair,
  or reject the pair; an input half captured at FSR's live jitter has no
  valid edge pixels.

### Checks on scenes that have the classes

- **Water:** Fallout: New Vegas `WastelandNV` grid `(19, 13)`, camera
  `84000,2700,-55000`, 1280 × 720, `--upscaler taa --bench-mode
  renderer-static --render-debug-mode indirect_only --linear-capture ...
  --linear-capture-frames 4`: 406,663 of 921,600 pixels are exactly
  `(0.08, 0.08, 0.08)`, the water recede colour, where SVGF temporal's
  `raw_indirect` carries `(1 - alpha) · receiver_indirect`. The bench line
  reports `gpu_taa=0.000` and lists `taa` in `gpu_inactive` despite
  `--upscaler taa`.
- **Alpha-blended draws:** `--game skyrim_se --cornell-glass-dragon` in
  `material_lobe` shows 60,572 glass pixels (patch size 1280 × 720). The
  dragon is on the alpha-blended `PreserveOpaque` glass path, whose
  `raw_indirect` is masked off while R0 writes the glass surface; the general
  tail alpha-blend case follows the `auxiliary_blend_attachment` /
  `viewIndirectOnly` alpha rows above.
- **Particles:** Skyrim SE `WhiterunBanneredMare` at the hearth pose
  `-121,140,520`, forward `0,-0.51,-0.86`, with `BYRO_FIRE_VOLUMES=0` logs
  `alpha-over particle emitter kept on billboard path` for
  `FlamesSmall01-Emitter`, `FlamesSmall03-Emitter` and
  `Firearticles-Emitter`; those quads are the alpha-blended effect-shader
  early return above (by default thermal/smoke emitters are converted to
  `FogVolume` primitives instead).
- **Edge pixels:** the same runs establish the jitter side: even with
  `--upscaler taa` requested, the raw-output view reports `gpu_taa=0.000` and
  `taa` in `gpu_inactive`, so the capture has no sub-pixel jitter. Under that
  setting and a static camera, an edge pixel is rasterized at the same pixel
  centre in R0 and in a zero-jitter input frame (its surface owner comes from
  one triangle in both), and only the GI estimator noise is averaged; a
  jittered input frame flips some edge pixels to the other surface, which is
  why the paired input must stay zero-jitter.

**Decision.** R0 uses zero projection jitter and a pinhole camera, is
restricted to `r0_valid == 1` (shader-eligible opaque surfaces and zero-clear
background), and excludes alpha-blended draws, early-return materials, water
surfaces, groundcover blades and particle billboards. Edge pixels are valid
because both halves are zero-jitter and the scene clock is frozen.
