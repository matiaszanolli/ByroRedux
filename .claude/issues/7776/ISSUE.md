# Hair shading Phase 2: edges and shadows (Wave 1)

Part of #7773. PRD [§9 Phase 2](https://github.com/matiaszanolli/ByroRedux/blob/main/docs/prd/hair-shading.md#9-delivery-sequence).

Builds on the ray half of #7767.

## Acceptance Criteria
- [ ] HAIR-EDGE-001: Every hair-class draw MUST draw its core as solid geometry that writes depth and keeps a stable surface identity, whatever the authored alpha test and blend state (P9, P10).
- [ ] HAIR-EDGE-002: Every hair-class draw MUST draw its fringe blended by its coverage, depth-tested against the core, writing no depth.
- [ ] HAIR-EDGE-003: The core threshold MUST come from one documented rule over the authored alpha state, set in Phase 0 from the census, and `mat.dump` MUST print the value with whether it was authored or an engine constant.
- [ ] HAIR-EDGE-004: Hair coverage in raster MUST NOT depend on a random value or the frame index.
- [ ] HAIR-EDGE-005: The design MUST name which G-buffer attachments the fringe writes, and a pipeline-state test MUST pin that choice (P11).
- [ ] HAIR-EDGE-006: Fringe order MUST stay what the renderer does today: draws sorted back to front, triangles inside a draw in index order, no order-independent transparency.
- [ ] HAIR-EDGE-007: A hair draw whose material alpha is below 1 (a fade or cloak effect) MUST NOT be drawn with a solid core; it keeps today's blended path, so a faded actor's hair fades with it.
- [ ] HAIR-SHD-003: The visibility through a stack of `n` hair cards of coverage `αᵢ` MUST equal `Π(1 − αᵢ)` within the tolerance the Cornell rung (HAIR-OBS-002) declares, for `n` up to `MAX_ALPHA_SKIP_LAYERS`.
- [ ] HAIR-SHD-004: When the walk exhausts `MAX_ALPHA_SKIP_LAYERS` inside hair, the segment MUST NOT be reported fully lit by default; the design MUST choose the exhaustion value (for example, the transmittance accumulated so far).
- [ ] HAIR-SHD-005: Hair MUST stay in its render layer's opaque visibility bucket (`VISIBILITY_LAYER_DYNAMIC_ACTOR` for actor draws, P6); the feature MUST NOT add a visibility bit.
- [ ] HAIR-SHD-007: The shadow cost of HAIR-SHD-009 SHOULD be bounded by the existing `AdaptiveRayBudget` tiers, without a new budget class.
- [ ] HAIR-SHD-008: A debug command MUST report the per-frame count of shadow rays that exhaust `MAX_ALPHA_SKIP_LAYERS` inside hair (HAIR-SHD-004), the numerator of the shadow walk exhaustion metric (§8).
- [ ] HAIR-SHD-009: A shadow ray that crosses a hair-class surface MUST keep `1 − coverage` of its light at that hit, with no random accept or reject, whether the card is authored alpha-tested or blended.
- [ ] HAIR-SHD-010: A hair card at the smallest card-to-head gap Phase 0 measures MUST cast a shadow on the skin below it, shown by a Cornell rung.
- [ ] HAIR-TMP-002: Hair-class fringe fragments MUST write `min(coverage, 0.9)` to the FSR reactive mask, as blended fragments do today (P8); a test MUST pin it for the hair class.
- [ ] HAIR-TMP-003: On a still camera over the Wave 1 close-ups, the frame-to-frame luminance variance of hair pixels (selected by the hair class, not by colour) under `--upscaler taa` and under FSR SHOULD NOT exceed the Phase 0 baseline by more than the tolerance Phase 0 sets from two baseline runs.
- [ ] HAIR-TMP-004: After a pinned camera pan over a Wave 1 close-up, hair edge pixels SHOULD match a still capture at the same pose within the tolerance Phase 0 sets, so the fringe leaves no trail.
- [ ] HAIR-OBS-002: The Cornell oracle MUST gain a hair rung: a hair-card probe with a known coverage stack, a front light and a back light, with analytic expectations for HAIR-SHD-003 and HAIR-SHD-006 and finite, non-zero R, TT and TRT terms (`cornell_hair_card_stack_matches_analytic_visibility`, `cornell_hair_fibre_lobes_are_finite_and_present`, new, in `byroredux/tests/cornell_rt_oracle.rs`). (shadow half)
- [ ] A12 passes and the shadow half of A4 passes
- [ ] The shadow walk exhaustion metric is published
- [ ] A7 is within tolerance under TAA and FSR on both Wave 1 games

**Exit (PRD §9):** A12 passes; the shadow half of A4 passes; the walk exhaustion metric is published; A7 is within tolerance under TAA and FSR on both Wave 1 games.

