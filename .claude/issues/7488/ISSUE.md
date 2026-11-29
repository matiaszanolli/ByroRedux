# #7488: TD1-2026-11-28-01: `byroredux/src/app_events.rs` is 2047 production lines; about 840 of them are not winit event translation

https://github.com/matiaszanolli/ByroRedux/issues/7488
labels: low, tech-debt, bug

From the tech-debt audit of 2026-11-28 (`docs/audits/AUDIT_TECH_DEBT_2026-11-28.md`, not committed yet). Audited at a8ee65d44; checked again at b6449ff48 before filing.

- **Severity**: LOW
- **Dimension**: 1 - File / Function / Module Complexity
- **Location**: `byroredux/src/app_events.rs:38-107`, `:204-749`, `:751-977` (production ends before `:2003`)
- **Age**: 1994 at 995ed089b. First over at d7fea9bbb (2001, 11-15), back to 1990 at 3ef0a2cb2 (11-16), over for good at ac558feb7 (2003, 11-19). Then dc4754847 2011, c81e6adce 2014, f3c78ac2f 2015, 0ee5a68ac 2045, d3460fa73 2047. 14 commits touched it in the window.
- **Effort**: small to medium (verbatim move; the cost is the source-scan tests)
- **Description**: The module doc (`:1-13`) says the file is the winit translation (`resumed`, `window_event`, `device_event`, `about_to_wait`). It also holds two other jobs:
  - **Harness drivers (about 546 lines, `:204-749`)**: `emit_bench_summary` (`:208`, 217 code lines), `advance_screenshot_request`, `sample_bench_rt_tier`, `advance_mitsuba_export`, `advance_linear_capture`, `advance_frame_sequence_capture`, `report_frame_sequence_capture`.
  - **Telemetry mirroring (about 297 lines, `:38-107` and `:751-977`)**: the `ScratchRow` helpers, `record_about_to_wait_timings`, `refresh_frame_telemetry` (136 code lines).
  The rest is shutdown/quit (`:109-202`), `run_paused_frame`, and the `ApplicationHandler` impl (`:1030-1966`).
- **Evidence**: `prod_loc byroredux/src/app_events.rs` gives 2047. The `impl App` block at `:167-1028` is all harness, telemetry, shutdown and paused-frame code; the trait impl starts at `:1030`. #7065 moved `run_paused_frame` out of `about_to_wait` and the file still grew, because function extraction does not move a file.
- **Impact**: Each new bench token, capture mode or telemetry resource edits the same file as input routing and the frame tick.
- **Suggested Fix**: Split by responsibility into children of `app_events`: `app_events/harness.rs` (`:204-749`) and `app_events/telemetry.rs` (`:38-107`, `:751-977`). The parent drops to about 1200. These scans must move with the code in the same commit:
  - `byroredux/src/main.rs:638-658` (`bench_gpu_tokens`, `cpu_tlas_ms=`) and `byroredux/src/systems/debug.rs:416` (CPU bench tokens) go to harness.
  - `screenshot_timing_tests` (`app_events.rs:2417`) splits on `fn advance_screenshot_request` and on the `about_to_wait` call site, so it needs both sources.
  - `app_scratch_telemetry_coverage_tests` (`:2332`, `tlm.rows.extend([` and `groundcover_collect_scratch_rows`) goes to telemetry.
  - The rest stays on the parent: `scheduler_access_tests.rs:20,1252,1302`, `app_step.rs:2257`, `boot/schedule/mod.rs:705`, `quit_save_wait_tests`, the `atw_bracket` and allocator-teardown tests.
  - Also update the bench-line path cited in `audit-runtime/SKILL.md:96`.
- **Related**: #6143, #7065.

**Checked before filing:** Sizes and line ranges were re-measured at b6449ff48. The proposed split has not been compiled.

## Completeness Checks
- [ ] **SIBLING**: Same pattern checked in related files
- [ ] **TESTS**: A regression test pins this specific fix
