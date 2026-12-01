# #7674 Bone-palette packing Phase 1: padding and upload telemetry, Q3 gate

Part of #7672. PRD [§9 Phase 1](https://github.com/matiaszanolli/ByroRedux/blob/main/docs/prd/bone-palette-packing.md#9-delivery-sequence). Blocked by #7673's exit.

Add the telemetry that shows the padding, then apply the Q3 gate to the numbers it produces. Starting point at HEAD:
- `bench:` and `DebugStats` report live and maximum slot counts only (`debug.rs:274`).
- A spill has one cause, slot capacity (`skin_slot_pool.rs:174-186`).
- `bone_input_upload_bytes` is the end of the flush range, not the bytes copied (`upload.rs:434`).

Measure with both captures of PRD §7.2 on the five baselined cells (`ICMarketDistrictTheGildedCarafe`, `MegatonPlayerHouse`, `FreesideAtomicWrangler`, `WhiterunDragonsreach`, `InstituteBioScience`):
- **Static:** the runtime audit's `capture.sh`, `renderer-static`. It runs at dt = 0, so it is no good for uploads.
- **Stepped:** `renderer-stepped` with the `static` camera.

## Acceptance Criteria
- [ ] BPP-TEL-001: `bench:` and `DebugStats` report Σ bound and Σ reserved bones over live skinned entities and over the frame's dirty spans
- [ ] BPP-TEL-002: a spill is reported with its cause, either bone budget exhausted or no free span of the needed length while the budget has room
- [ ] BPP-TEL-003: `bench:` reports the bytes the `bone_world` staging copy moved in the measured frame, as the sum of the copy regions
- [ ] BPP-TEL-004: the TEL-001 and TEL-003 figures are rows in `REQUIRED_METRICS` (`byroredux/src/bench.rs`) and in the checked-in runtime baselines
- [ ] BPP-G-001: the live and copied-set padding fractions, upload bytes and spills for the five cells are published in ROADMAP § Known Issues › Performance and measurement (PRD §8)
- [ ] Q3: the gate is applied and recorded on #7672. Phase 2 goes if any cell's padding fraction is ≥ 50 %, and Phase 3 if any cell spills; otherwise the PRD is withdrawn with the Phase 1 telemetry kept

**Exit (PRD §9):** the live and copied-set padding fractions, upload bytes and spills for the five baselined cells are published per §8 from both captures of §7.2, and Q3 is applied to them.

