# Neural Denoiser (M54) — Design

**Status**: DRAFT (Phase 0, 2026-12-23). Written under #8021; the PRD is
[neural-denoiser.md](../prd/neural-denoiser.md) (prefix `NDN-`), tracking #8023.

This is the design the PRD names as owner of the neural pass, the weights
format, the capture format, the timer bracket and the fallback. It is not
finished: [§11](#11-open-items) lists what is still open, and #8021 stays open
until those are closed.

## 1. What was checked, and what was not

| Item | State | Where |
|---|---|---|
| Bako 2017: normalised kernel weights, single-frame operation (NDN-NET-010) | Checked from the full text, both claims hold | [§3](#3-the-papers-ndn-net-010) |
| Işık 2021: samples per pixel, Figure 1 timings, temporal parts (NDN-NET-010) | **Not read.** The publisher page refuses automated access and no open copy was obtained | [§3](#3-the-papers-ndn-net-010) |
| Fit of a candidate to NDN-G-002 (NDN-MEAS-007) | Fits on matrix-multiply time only, for one small candidate; the rest of the pass is unmeasured | [§5](#5-fit-check-ndn-meas-007) |
| Budget in ms and MACs per pixel (NDN-MEAS-011) | Stated | [§6](#6-the-budget-ndn-meas-011) |
| History-age buckets (NDN-DATA-015) | Stated | [§9](#9-history-age-buckets-ndn-data-015) |
| Moving-camera instability frames (NDN-TMP-007) | Chosen | [§10](#10-moving-camera-instability-frames-ndn-tmp-007) |
| Filter-weight test name (NDN-NET-009) | Named | [§4](#4-topology-ndn-net-007) |
| Device shape table (NDN-INF-005, #8017), R0 coverage (NDN-DATA-014, #8020) | Not done; this document does not depend on their results yet | [§11](#11-open-items) |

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

### Işık et al. 2021 — not checked

The three claims (2–8 samples per pixel at interactive rates at 1080p; the
97 ms against 435 ms reading of its Figure 1; a learned running average and a
temporal kernel) stay marked **Phase 0: verify** in the PRD. They need the
paper's text from someone who can open it. Nothing in this design rests on
them: Işık's family (affinity of features) is not chosen ([§4](#4-topology-ndn-net-007)).

## 4. Topology (NDN-NET-007)

**Chosen as the first candidate: kernel prediction, "KP-16".** It is the
PRD's first family (§3.4), and it is the only one that fits a budget measured
in a hundredth of a frame ([§5](#5-fit-check-ndn-meas-007)).

| Family | Decision | Why |
|---|---|---|
| Kernel prediction (Bako 2017, Fan 2021) | **Chosen** | Weights are non-negative and sum to one, so an output cannot leave its neighbourhood's range (NDN-NET-009). Single-frame in Bako; Fan accumulates before the network, which SVGF temporal does here |
| Direct prediction (Chaitanya 2017) | Rejected | Its own Fig. 1 lists about 5 times the à-trous filter's time (PRD §3.4); NDN-G-002 allows 0.7 times. Its recurrent state is also dropped here (NDN-TMP-002) |
| Affinity of features (Işık 2021) | Not chosen, not rejected on evidence | The paper is unread ([§3](#3-the-papers-ndn-net-010)) |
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
(NDN-PASS-011, NDN-PASS-012) are not included.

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

- KP-16 fits on matrix-multiply time on every scene with FP16 accumulate, and
  on four of five with FP32. On Dugout Inn with FP32 accumulate the 2 % margin
  is inside #8018's own 15 % noise, so it is not a pass.
- Nothing wider than KP-16 fits on every scene. KP-32 with FP16 accumulate
  fits four of the five scenes against the upper-bound budget (0.158–0.215
  ms) and not Dugout Inn.
- #8018 timed 3 × 3 convolutions only. A 1 × 1 layer is a ninth of the
  multiply-accumulates but, at this extent, close to its memory floor
  (0.011 ms for 16→16); it was not timed, so no claim is made for it.
- KP-16 fits only with a 5 × 5 footprint ([§4](#4-topology-ndn-net-007)).

**Status of NDN-MEAS-007: shown for the matrix-multiply part only.** The PRD
asks for the owner to reopen Q4 if *no* candidate fits; one does, on the
measured part, so this design does not reopen it. The check is not closed
until a throwaway measurement times a complete KP-16 pass (feature packing,
three layers, softmax, 5 × 5 gather, copy rules) at the same extent and
against the same scenes. If that pass does not fit, Q4 is reopened before
Phase 1's capture work, as NDN-MEAS-007 says. Whether a network this small
beats the à-trous stage on quality is unknown until Phase 2 trains one.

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
three-channel 32-bit float image. The capture mode extends that writer to
several named layers in one OpenEXR file per frame, not a second writer:

| Layer | Content |
|---|---|
| `color` | Spatial-stage input (SVGF temporal output) |
| `variance`, `age` | From the moments image (μ₂ − μ₁², history age) |
| `normal`, `depth`, `albedo`, `motion`, `meshid` | The feature buffers the stage reads |
| `output` | The spatial stage's output |
| `target` | The target image, with `target_tier` and `target_frames` |

Metadata rides in the file header (string attributes) and in the
`run-metadata.txt` / `manifest.tsv` pair of
[Renderer Evaluation](renderer-evaluation.md#quick-start): commit, render
extent, bench mode, camera pose, frame index, SVGF history age, ray quality
tier, upscaler, jitter setting, target tier, target frame count, scene
identity. Local-scene captures are written only under a directory the user
names (NDN-DATA-005).

## 8. Timer bracket (NDN-MEAS-001, NDN-MEAS-002)

Today `svgf.dispatch` records temporal and the three à-trous iterations in one
call inside the `Svgf` bracket (`context/post_passes.rs`). To isolate the
spatial stage:

1. Split `SvgfPipeline::dispatch` into a temporal part and a spatial part, and
   open a new `TimerPass::SpatialStage` bracket around the spatial part only,
   nested inside `Svgf` as `ShadowFilter` already is. It reads
   `gpu_spatial=` on the bench line.
2. Append the key in `BENCH_GPU_KEYS` and `bench_gpu_samples`
   (`byroredux/src/main.rs`), the one list the bench line is built from, and
   add the telemetry fields beside `gpu_shadow_filter_ms` / `_active`
   (`crates/core/src/ecs/resources/telemetry.rs`,
   `crates/renderer/src/vulkan/context/telemetry.rs`,
   `byroredux/src/systems/metrics.rs`, `byroredux/src/systems/debug.rs`, the
   bracket rows in `crates/debug-ui/src/panels/studio.rs`).
3. NDN-MEAS-002: the active stage is printed as `spatial_stage=atrous|neural`
   on the same line, and logged once at startup with the NDN-INF-003 condition
   that selected it (NDN-PASS-006).

That touches about nine files; it is Phase 1 work (#8024).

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

## 11. Open items

Closing these closes #8021:

1. **Işık 2021** is unread ([§3](#3-the-papers-ndn-net-010)). The PRD's
   statements about it stay marked verify until someone supplies the text.
2. **The complete KP-16 pass is untimed** ([§5](#5-fit-check-ndn-meas-007)):
   packing, softmax, the 5 × 5 gather and the copy rules. NDN-MEAS-007 closes
   on that number or reopens Q4.
3. **#8017** (cooperative-matrix shape table per device class, NDN-INF-005)
   and **#8020** (R0 coverage, NDN-DATA-014) are open. [§4](#4-topology-ndn-net-007)
   uses 16 × 16 × 16 FP16, which #8018 found on the 4070 Ti; no other device
   class has been checked.
4. **Q4's wording and the ROADMAP row** say "~1–2 MB" of weights while the
   budget allows about 20 KB ([§4](#4-topology-ndn-net-007)); the row is not
   edited here.
