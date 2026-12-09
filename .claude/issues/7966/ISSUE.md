# #7966: PERF-2026-12-09-D8-02: `mem.other: handle_slot_tables_mib` prints `0.0`, not `?`, before the first ownership sample or without a renderer

**Labels**: low,performance,bug
**Report**: docs/audits/AUDIT_PERFORMANCE_2026-12-09.md

From `docs/audits/AUDIT_PERFORMANCE_2026-12-09.md` (audited HEAD `724642b5e`; code re-checked at `05c83883c`).

- **Severity**: LOW
- **Dimension**: Telemetry & Origin Cost
- **Location**: `byroredux/src/memory_report/other.rs:50-52` (read), `:67-82` (`line`)
- **Status**: NEW
- **Description**: the field is read with `map_or(0, |t| t.current.handle_slot_table_bytes)` from `OwnershipTelemetry`, whose default `current` is all zeros until the first once-a-second sample.
  - A report in the first second, or from a run with no renderer (where `sample_all` skips `sample_gpu_owners`), prints `handle_slot_tables_mib=0.0` and sums the zero into `Owner::Other`.
  - The report's contract is that an unmeasured value prints `?`. `line()` wraps every part in `Some`, so it has no way to print `?`.
- **Impact**: a wrong-looking value in the first second and in renderer-less runs. A telemetry accuracy defect with no cost on the frame.
- **Suggested Fix**: make `handle_slot_tables` an `Option<u64>` that stays `None` until a sample with a renderer has run. Print `?` for `None` and count it as 0 in `total()`. That keeps the key set stable for the soak's column parser (`the_cache_lines_print_every_key_with_no_resources`).

## Completeness Checks
- [ ] **SIBLING**: Same pattern checked in related files (the other `mem.other:` / `mem.caches:` fields read from a sample that may not have run yet)
- [ ] **TESTS**: A regression test pins this specific fix
