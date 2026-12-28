# #8120 — ECS-2026-12-26-D5-02: The stage-order test does not register `PrePhysics`

https://github.com/matiaszanolli/ByroRedux/issues/8120
Labels: low,ecs,test-gap,bug

Found by the ECS audit of 2026-12-26 at c80175595, by reading the code; not reproduced at runtime.

- **Severity**: LOW (test gap)
- **Dimension**: Scheduler wiring
- **Location**: `crates/core/src/ecs/scheduler.rs:1183-1224`
- **Status**: NEW
- **Description**: `all_five_stages_run_in_order` registers the five older stages only. The binary pins `Early` before `PrePhysics`; no test was found that pins `PrePhysics` between `PostUpdate` and `Physics`.
- **Suggested Fix**: Register all six stages and rename the test.

## Completeness Checks
- [ ] **TESTS**: A regression test pins this specific fix
