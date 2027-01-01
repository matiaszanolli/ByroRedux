# REN-2026-12-31-D12-01: [working tree] The new timer key stops the binary tests from compiling

[GitHub issue #8195](https://github.com/matiaszanolli/ByroRedux/issues/8195) · medium, renderer, bug

**Scope** Local snapshot based on `b0debaa2a`, modified file only, blob `408d470c2`. This change is absent from that commit.

Production gained a 31st key and sample. The independent reader table, active-value fixture and expected count still cover 30.

**Location** `byroredux/src/main.rs` (`BENCH_GPU_KEYS`, `every_bench_gpu_bracket_reaches_the_overlay_rows_and_the_hitch_line`, `bench_gpu_keys_match_the_reported_bracket_order`)

## Evidence

Two filtered binary test builds failed with E0277 comparing the 30-element result of `READERS.map` with the 31 keys. The fixture ends at terrain patch BLAS. The order test separately asserts 30. The 38 selected tests pass at HEAD.

## Impact

All binary tests are blocked before execution in that snapshot. The normal executable built and emitted the new timer.

## Suggested fix

Add the spatial alias and a distinct active measurement to the fixture, update the expected count and rerun all three benchmark guards.

**Related** #8024 owns the spatial measurement. #7386 and #6337 introduced the reader and order guards.

## Completeness Checks
- [ ] **SIBLING** Compare the benchmark keys, overlay labels, hitch tokens and active samples.
- [ ] **TESTS** Run the benchmark order, printed-key and reader mapping tests.

Source audit `docs/audits/AUDIT_RENDERER_2026-12-31.md` · REN-2026-12-31-D12-01 · Debug/Telemetry
