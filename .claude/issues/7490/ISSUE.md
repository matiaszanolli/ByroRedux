# #7490: TD1-2026-11-28-03: `execute_pending_save_loads` grew from 195 to 279 code lines and has no size pin

https://github.com/matiaszanolli/ByroRedux/issues/7490
labels: low, save-load, tech-debt, bug

From the tech-debt audit of 2026-11-28 (`docs/audits/AUDIT_TECH_DEBT_2026-11-28.md`, not committed yet). Audited at a8ee65d44; checked again at b6449ff48 before filing.

- **Severity**: LOW
- **Dimension**: 1 - File / Function / Module Complexity (fn >200)
- **Location**: `byroredux/src/save_io/live_load.rs:684-1161`
- **Age**: 195 at 995ed089b. `git log -L:execute_pending_save_loads:byroredux/src/save_io/live_load.rs 995ed089b..HEAD` lists 14 commits, mostly 11-22/23 (LMC profile and stable FormID: d3b208048, 49f58723c, 070e124d2, c50456a03, dfd9bfd5a; fixes #7252, #7341, #7347, #7349, #7350, #7367).
- **Effort**: medium (order-critical; extraction only)
- **Description**: One function runs the whole load in sequence: typed preflight (`:699-724`), live-ledger capture and pre-reload restore (`:782-815`), reload dispatch (`:817-859`), discard of outgoing-session state (`:861-887`), extension restore and post-reload resource restore (`:889-929`), parked-row restore, ScriptPackage pre-seat, re-seat and overlay (`:930-1025`), post-overlay reconciles (`:1027-1098`), validation, pose and session event (`:1100-1160`). A `discard_outgoing_session_requests` helper already exists (`:500`), yet about eight more discard/reset calls stay inline at `:861-887`.
- **Evidence**: scanner 279 code lines (195 at base). No `function_line_count` pin names it.
- **Impact**: This path has a dense ordering-bug history (#3789, #4135, #6081, #6087, #7252, #7341, #7349, #7350, #7367), and each new LMC step lands inline.
- **Suggested Fix**: Keep a driver that shows the order and extract the phases as private functions in `live_load.rs`: first the inline session discards (into or beside the existing helper), then the overlay-and-reconcile arm and the pre-reload restore. Add a pin. Hazard: `save_io/live_reload_tests.rs` pins the order by slicing the source from `pub fn execute_pending_save_loads(` (`:554,610,914,990,1012,1057,1215,1383,1406,1441`; one slice stops at the first `\n}\n`), and `:1415-1425` counts `notify_player` calls. Re-target those scans in the same commit; do not reorder.
- **Related**: #5585, #6239.

**Checked before filing:** Sizes and line ranges were re-measured at b6449ff48. The proposed split has not been compiled.

## Completeness Checks
- [ ] **SIBLING**: Same pattern checked in related files
- [ ] **TESTS**: A regression test pins this specific fix
