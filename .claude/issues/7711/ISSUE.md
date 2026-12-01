# #7711 skin.coverage reports PARTIAL whenever an entity is idle: the verdict counts the unchanged-pose skip as missed

## Problem

`skin.coverage` reports `coverage: PARTIAL — N of M visible skinned entities missed this frame` whenever any skinned entity is idle, though nothing was missed.

`SkinCoverageStats::fully_covered()` (`crates/core/src/ecs/resources/mod.rs:1771`) is `refits_succeeded == dispatches_total && slots_failed == 0`. An entity whose pose did not change takes the #1195 skip in `record_skinned_blas_refit` (`crates/renderer/src/vulkan/context/skinned_blas_refit.rs:703`): it increments `dispatches_skipped` and `continue`s past both the dispatch and the refit, so it never reaches `note_refit_succeeded` (`skin_compute.rs:267`). Every idle entity therefore counts as "missed", and the line prints `missed = dispatches_total − refits_succeeded`, which is exactly `dispatches_skipped`.

The unit test that pins the green bar, `skin_coverage_dim7_instr_fields_default_to_zero_and_dont_break_green_bar` (`mod.rs:2112`), models 10 dispatched, 4 skipped, **10** refits succeeded. The live path never produces that state: skipped entities are never refit.

## Evidence

Bone-palette packing Phase 2 A/B (#7675), `renderer-static`, five baselined cells, both builds:

| Cell | Build | dispatches_total | dispatches_skipped | refits_succeeded | Verdict |
|---|---|---:|---:|---:|---|
| FNV FreesideAtomicWrangler | before | 106 | 14 | 92 | PARTIAL — 14 of 106 |
| FNV FreesideAtomicWrangler | after | 106 | 7 | 99 | PARTIAL — 7 of 106 |
| Skyrim SE WhiterunDragonsreach | before | 88 | 43 | 45 | PARTIAL — 43 of 88 |
| Skyrim SE WhiterunDragonsreach | after | 88 | 52 | 36 | PARTIAL — 52 of 88 |
| FO3, Oblivion, FO4 | both | 3 / 10 / 65 | 0 | = total | full |

In all ten runs `refits_succeeded + dispatches_skipped == dispatches_total`: no entity was actually missed.

## Impact

The verdict cannot serve as a gate on any cell with an idle NPC. Bone-palette packing PRD §7.2 item 2 / BPP-COR-003 ("`skin.coverage` reports `coverage: full`") is unmeetable on FNV and Skyrim for this reason alone, and the `debug-cli.md` closure bars (`coverage: full`, lines 432, 923, 1072) read red on healthy scenes.

## Fix direction

Count an elided entity as covered: its output buffer and BLAS are already current, which is the condition the skip checks (`has_populated_output && !is_dirty`). For example, `fully_covered` = `refits_succeeded + dispatches_skipped == dispatches_total && slots_failed == 0`, and the PARTIAL line prints `dispatches_total − refits_succeeded − dispatches_skipped`. Fix the unit test's fixture to the live shape (skipped entities not refit).

## Acceptance Criteria
- [ ] A frame where every visible skinned entity is either refit or skipped by the unchanged-pose gate reports `coverage: full`
- [ ] A frame with an entity neither refit nor skipped still reports PARTIAL with the right count
- [ ] The green-bar unit test uses the live shape (skipped entities have no refit)

