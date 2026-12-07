# #6726 Volumetric Lighting Phase 2: exterior light shafts, including the owner-decided haze floor  [OPEN]

Part of the Volumetric Lighting PRD (https://github.com/matiaszanolli/ByroRedux/blob/main/docs/prd/volumetric-lighting.md, §9 Phase 2). Serves the owner's goal: realistic, procedural god rays in exteriors.

## Acceptance Criteria
- [x] Game-data-free exterior shaft lab `--shaft-lab`, open and solid variants (VLM-SH-001)
- [x] `docs/smoke-tests/exterior-shafts.sh`: open contrast beats solid by more than twice the repeat noise (VLM-SH-002)
- [x] `shaft_lab_golden_frame` golden frame (VLM-SH-003)
- [x] Shaft range per Q3 and the cloud-shadow rule (VLM-SH-004, VLM-SH-005) — range measured (usable to 90-110 m of the 128 m grid); cloud-shadow sampling stays on the camera-column value per Q3
- [ ] Noon and low-sun captures with shaft contrast on each exterior fixture (VLM-SH-006); frame sequences for owner review (VLM-SH-007); inject and integrate ms recorded separately (VLM-SH-008) — VLM-SH-008 recorded (PRD revision 14); VLM-SH-006 contrast is #6773; VLM-SH-007 sequences prepared, owner review pending
- [x] Alpha-tested cutouts in the froxel sun trace (VLM-SH-009)
- [x] Exterior haze floor: authored haze never thinned, smooth in sun elevation, zero indoors (VLM-SH-010)
- [x] Haze floor default chosen from floor-off and floor-on captures, adjustable at run time, live value on `env.health` (VLM-SH-011)
- [ ] A7 passes; A8 contrast and ms published against the Phase 0 baseline — A7 passes (VLM-SH-002, -003, -009); A8 contrast waits on #6773


---
## Status check 2026-11-08 (not part of the issue body)
- Remaining boxes: VLM-SH-006 contrast is #6773 (OPEN; progress in 6864b8c19), VLM-SH-007 is owner review, A8 waits on #6773.

## Status 2026-12-05 (parked, issue stays open)

Measured at `77c60ea66`:
- A7 lab (`exterior-shafts.sh`) and `shaft_lab_golden_frame` pass.
- A8 content gate: FNV 0.2346, FO3 0.1351, Skyrim SE 0.2366, FO4 0.1539 pass; **Oblivion 0.0019 fails**.
  Bisected to `50abc1c22` (parent reads 0.1454): the near occluder was the TREE.ICON leaf sheet.
- Doc edits for the above are uncommitted in the main checkout (fog doc, ROADMAP M55, volumetric PRD
  revision 66, `exterior-shafts-content.sh` comment).

Timings against baseline `7f3c747f9`: 90 runs, in `/mnt/data/tmp/fix-6726-target/timing/bench-lines.txt`.
Not yet written into the fog doc. Median inject ms, base -> head (noon / 07:00 / 07:00 alpha off):
- FNV 0.449->0.324 / 0.373->0.428 / 0.255->0.248
- FO3 0.331->0.313 / 0.398->0.400 / 0.210->0.206
- Oblivion 0.386->0.536 / 0.582->0.244 / 0.315->0.245 (content differs between builds)
- Skyrim SE 0.328->0.316 / 0.310->0.328 / 0.198->0.205
- FO4 0.775->1.014 / 0.937->0.814 / 0.458->0.466
- Integrate medians 0.020-0.027 everywhere.
Open before publishing: FO4 noon head reads 0.859-1.061 against 0.771-0.786 (ranges do not overlap;
main render also 74-76 vs 60-69 ms). Re-run that pair on an idle GPU before calling it a regression.
Isolated outliers (2.5-2.8 ms) coincide with 100 % GPU utilisation in the `.gpu` samples.

Remaining: new Oblivion view (Bruma: Cloud Ruler Temple; south: Anvil lighthouse; PRD allows 07:00 or
17:30 only, and both areas are outside the fixture cell, so the owner must name it and approve a PRD
amendment); then timing section, PRD status sentence, commit as `Refs #6726`.
