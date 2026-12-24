# #8024: M54 neural denoiser Phase 1: measurement and capture

Labels: enhancement, renderer, performance

Part of #8023. PRD [§9 Phase 1](https://github.com/matiaszanolli/ByroRedux/blob/main/docs/prd/neural-denoiser.md#9-delivery-sequence). Starts only after #8018 (NDN-MEAS-010) and the fit check NDN-MEAS-007 in #8021 have closed; if no candidate topology fits, the owner reopens Q4 first.

Measure the à-trous stage, build the capture mode and the `denoiser_quality` harness that scores the à-trous stage against R0, the float average of N frames taken outside the SVGF history. Scene-linear scores use the float-average target (NDN-MEAS-013) and do not wait for #8014; the 8-bit presented-frame scores (NDN-MEAS-003, NDN-MEAS-009) do.

The timer bracket, the float capture and the baseline table are worth having even if M54 stops after Phase 0 or 1: they serve any later change to the denoiser and M51's own captures.

## Acceptance Criteria
- [ ] NDN-MEAS-001: a GPU timer bracket isolates spatial-stage time and the `bench:` line prints it as its own `gpu_<key>=` token through `BENCH_GPU_KEYS`
- [ ] NDN-MEAS-002: the bench line or a log line names the active spatial stage
- [ ] NDN-MEAS-005: runtime claims follow ROADMAP's bench methodology
- [ ] NDN-DATA-001: a capture mode writes every feature buffer the neural stage reads, the spatial stage's output and the target as 32-bit float OpenEXR, extending the existing linear capture and its writer
- [ ] NDN-DATA-002: every capture records the commit, render extent, bench mode, camera pose, frame index, SVGF history age, ray quality tier, upscaler, jitter setting, target tier, target frame count and scene identity
- [ ] NDN-DATA-003: captures are deterministic under `--bench-mode renderer-static`
- [ ] NDN-DATA-004: a procedurally generated redistributable scene set exists beside the Cornell scene
- [ ] NDN-DATA-005: captures of local scenes are written only under a user-chosen directory, never into the repository, and never transmitted
- [ ] NDN-DATA-009: the target half of an R0 pair is the float average with its frame count recorded, not read from the SVGF history
- [ ] NDN-DATA-011: every capture pins `--rt-test-ray-quality-tier`
- [ ] NDN-DATA-012: the input half is captured at the target's pose with the recorded SVGF history age
- [ ] NDN-DATA-016: the capture mode can capture a frame a chosen number of frames after a forced temporal discontinuity
- [ ] NDN-MEAS-003: the ignored test `denoiser_quality` scores the stages' presented frames with `compare_linear` on the four `upscaler_quality.rs` camera paths and prints the table
- [ ] NDN-MEAS-008: it reports per-stage relMSE of the floating-point spatial-stage output against the target
- [ ] NDN-MEAS-009: the presented target is the same scene held at that pose, spatial stage off, history age 255
- [ ] NDN-MEAS-012: the run-to-run tolerance is measured on every run and printed beside each score
- [ ] NDN-MEAS-013: scene-linear scores use the float average with `DBG_DISABLE_SVGF` as the target

**Exit (PRD §9):** A4 prints the à-trous baseline table (scene-linear columns from NDN-MEAS-013, presented columns once #8014 is fixed), and the à-trous spatial-stage time is published for every wave-1 bench scene.

