**HEAD**: 37779e405 · **Baseline**: AUDIT_RENDERER_2026-12-24.md (`54a74f89a`) · **Audited**: 2, 3, 5, 6, 7 (delta) · **Unchanged since baseline (guards only)**: 1, 4, 8, 9, 10, 11, 12

# Renderer Audit, 2026-12-27 (pre-release, delta)

## Executive Summary

0 new findings. Three findings from 2026-12-24 are still open and unchanged in code: #8096, #8097 (both MEDIUM) and #8105 (LOW). The other seven are closed, and the code changes behind them hold on reading (#8101 with one deliberate residual, see Notes).

The delta since the baseline is small: seven renderer fix commits (#8098/#8104, #8099, #8100, #8102, #8103), plus clippy-level edits. None of them introduced a defect that I could find.

## Guards at HEAD

| Run | Result |
|---|---|
| `cargo test -p byroredux-renderer` | 1840 passed, 0 failed, 8 ignored |
| `cargo test -p byroredux --bin byroredux` (toolchain 1.100.0) | 4877 passed, 0 failed, 200 ignored (the 7 failures in the baseline report are gone) |
| `cargo test -p byroredux-fsr3-sys` | 8 passed, 0 failed |
| `scripts/check-shader-artifacts.sh` | 44 shaders and the early-test variant match |

No engine run, validation-layer run or GPU capture was made.

## Verification of the 2026-12-24 findings

| Finding | Issue | State at HEAD | How checked |
|---|---|---|---|
| D2-01 radiance-cache key collisions | #8096 open | Still present: `radianceCacheHash` is unchanged. Gated behind `--rt-test-lod-telemetry` (`record_radiance_cache`) | read |
| D5-01 `read_runs_back` destroys staging while the copy may be pending | #8097 open | Still present: `readback.destroy` is unconditional after the closure (`mesh/geometry_ssbo.rs`) | read |
| D7-02 stale `svgf.rs` comments | #8105 open | Still present: the binding table says `r11f_g11f_b10f` for binding 6, the shader declares `rgba16f` | read |
| D2-02 two writers, one slot | #8100 closed | Holds. The update claims `pad1` with `atomicCompSwap`; resolve releases it for every occupied entry. A claim and its key are written by the same invocation, so a claimed slot is never skipped by the resolve `key != 0` test. Resolve is recorded in the same `dispatch` as update, behind the existing compute-to-compute barrier. The CPU mirror and its test match | read + tests |
| D2-03 stale design doc | #8101 closed | Doc now shows the current hash. See Notes | read |
| D3-01 update pass set 1 stage flags | #8102 closed | Holds: the new test reflects `radiance_cache_update.comp.spv` and requires `COMPUTE` on every used set 1 binding | read + tests |
| D5-02 half-failed geometry build | #8103 closed | Holds: `create_pair` publishes both global buffers or neither, on the first build and the chunked rebuild | read + tests |
| D6-01 dead `XATR` path | #8098 closed | Holds: no reference to the path or to `MAT_FLAG_TEXSET_NO_SPECULAR` remains; SPIR-V is in step | grep + artifact check |
| D6-02 No Specular read the normal map as gloss | #8104 closed | Holds: the branch is removed with D6-01 | read |
| D7-01 SVGF billing | #8099 closed | Holds: `SVGF_BYTES_PER_PIXEL` is 64 and derived from the format constants, the BLAS reservation reads it (`acceleration/predicates.rs`), and the doc table and totals moved by the same amounts | read + tests |

## RT Pipeline Assessment

- **Acceleration structures and SSBO indexing**: no code change in the delta; guards green.
- **Ray queries**: only the radiance-cache write claim changed. The atomic's GPU cost is unmeasured (stated in the #8100 close note).
- **Denoiser**: shader qualifiers and the history format agree; billing now matches.

## GPU-Struct & Memory Assessment

- No GPU struct layout changed. One material flag bit (27) was removed from both the Rust source and the generated header.
- The geometry-buffer pairing fix is sound. The one remaining lifetime issue in that file is #8097.

## Findings

None new.

## Notes

- The stub comment on `radianceCacheResolve` in `include/radiance_cache.glsl` still describes the removed `age++` eviction. #8101 is closed, and commit `9cedb2806` says the include is owner-authored and was left unchanged. No open issue tracks it.

## Prioritized Fix Order

1. #8097 (use-after-free class; reachable only on the read-back rebuild path with a failing wait).
2. #8096, before the radiance cache leaves its telemetry gate (it would be HIGH-class then).
3. #8105 (comments).

## Needs-RenderDoc / runtime

- Radiance-cache barriers and frames-in-flight sharing under `BYRO_VALIDATION=1` with `--rt-test-lod-telemetry`, including the new claim word, and the cost of the atomic.
- Cross-submission visibility of the one-time geometry copies.
- A release smoke of the default FSR Quality path under validation (not run here).

## Not covered

- Dimensions 1, 4, 8, 9, 10, 11 and 12 had no relevant code change since the baseline and were not re-read; only the test suites were run for them.
- Carried over from the baseline and still not traced: `water.frag`, ReSTIR slot logic, light history, camera code, shadow filter, SSAO, caustics, the `fog.rs` daylight-card heuristics, the CPU swell and shore-wave mirror.
- Ground cover, sky and clouds belong to `/audit-exterior`.
