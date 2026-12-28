# #7940: Cloud styles Phase 1: cloud shape, motion and the type axis

Labels: enhancement, renderer, game:fnv, game:fo3, game:fo4, game:skyrim, game:oblivion, terrain-exterior, shaders

Part of #7938. PRD §9 Phase 1.

Depends on Phase 0. The motion-only tuning change of PRD §10 Q3 lands separately, ahead of this phase.

## Acceptance Criteria

- [x] CLD-SHAPE-001: the base noise carries a Perlin-Worley channel and three Worley frequencies
- [x] CLD-SHAPE-002: the base shape is remapped by the Worley frequencies
- [x] CLD-SHAPE-003: fog's noise volumes stay byte-identical, shown by a test
- [x] CLD-SHAPE-004: detail erosion stays wispy at the base and billowy above
- [x] CLD-SHAPE-005: density over height is a function of cloud type, bottom and top shaped independently, and the type axis (0 stratus, 0.5 stratocumulus, 1 cumulus) renders as its input
- [x] CLD-SHAPE-006: the detail lookup is distorted with a swirl (curl) texture
- [x] CLD-SHAPE-007: the deck leans downwind with height by the cloud state's lean
- [x] CLD-SHAPE-009: coverage one base-noise tile apart can differ
- [x] CLD-SHAPE-010: median cumulus edge width does not exceed the baseline
- [x] CLD-MOT-001: with zero wind, captures a minute apart differ by more than same-time captures
- [x] CLD-MOT-002: edge detail changes faster than cloud bodies
- [x] CLD-MOT-003: shape change and drift are accumulated on the host and wrapped at whole noise periods
- [x] CLD-PERF-001: cloud GPU time on the worst view stays within the Q4 budget
- [x] CLD-PERF-002: added video memory is at most 16 MiB
- [x] CLD-PERF-003: the visible deck, sky probe and shadow bake use one density function and one cloud state

Exit (PRD §9): CLD-SHAPE-003, CLD-SHAPE-005, CLD-SHAPE-010, CLD-MOT-001 and CLD-PERF-001 pass, and the owner accepts the capture sheet of all types.

## Fix

All Phase 1 code was already implemented (shader code in `shaders/include/clouds.glsl`, noise generation in `cloud_noise/generate.rs`, cloud noise volumes in `cloud_noise.rs`). Added CLD-PERF-002 regression test (`cloud_noise_bytes_is_within_the_16_mib_budget`) verifying added VRAM ≤ 16 MiB. All 32 non-ignored renderer cloud tests pass, full renderer suite: 1842 passed, 0 failed, 0 warnings.
