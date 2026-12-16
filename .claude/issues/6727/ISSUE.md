# #6727 Volumetric Lighting Phase 3: interior shaft coverage across titles  [OPEN]

Part of the Volumetric Lighting PRD (https://github.com/matiaszanolli/ByroRedux/blob/main/docs/prd/volumetric-lighting.md, §9 Phase 3). Serves the owner's goal: realistic, procedural god rays in interiors.

## Acceptance Criteria
- [ ] Opening inventory for the A9 cell list (VLM-INT-001)
- [ ] Day and night pair per listed cell (VLM-INT-002); sealed interiors show no shaft (VLM-INT-003); direct boot and door transition (VLM-INT-004) — VLM-INT-002 met on FNV NellisHangar1 only
- [x] `MAX_SKY_APERTURES` overflow logs once per cell and keeps the nearest apertures (VLM-INT-005)
- [ ] Converter coverage published per game (VLM-INT-006) — denominators published for every official master and DLC; live ratio only FO3 / FNV, rest is #6774
- [ ] A9 interior pass count published; A10 still passes


---
## Status check 2026-11-08 (not part of the issue body)
- The body says "rest is #6774": #6774 is CLOSED (2eee69c12, VLM-INT-006 live coverage for every title: FO4 ~100%, Oblivion 92.9%, Skyrim 0/1, Starfield 0/1). That box can be ticked.
- Still open here: VLM-INT-001 (opening inventory for the A9 list), -002 day/night pairs (FNV NellisHangar1 only), -003 sealed interiors, -004 direct boot + door transition, A9 pass count (`docs/smoke-tests/interior-shafts-content.sh` does not exist yet).


---
## Status check 2026-12-16 (not part of the issue body)
- Ticked or closed since the 11-08 note: VLM-INT-006 for every title (#6774), VLM-INT-004 door route, the A9 matrix on clean build `090381767` (pass counts in the ROADMAP M55 row), A10 on the same build.
- **A9 regressed for FNV after that matrix.** `c119c39c8` (12-08) removed the Nellis marked planes. At HEAD the three hangars are invalid / invalid / FAIL on the unmodified script (poses are near-spawn props), and on the 12-08 poses the live repeat noise (8-21 levels) beats the shaft (4-7 levels); frozen (`BYRO_BENCH_HOLD_FREEZE_SIM=1`) Hangar 1 reads 3.5 / 2.5 / 14.8 % on three poses. Record: docs/engine/interior-shaft-openings.md "A9 on the Nellis hangars at HEAD". A10 passes at HEAD (48.4 / 23.7; sky 187.3 / 35.7).
- **Owner decided Q21 on 12-16: option B** (frozen direct run, searched poses, door row inapplicable). Implemented in `interior-shafts-content.sh` (`BACKDROP`, `screen_poses`): NellisHangar1 6.40 %, 1b 1.86 %, 2 99.56 % (its best pose faces the baked sky; the inward pose reads 58.0 %). PRD revision 71 rewords VLM-INT-002 / -004 and A9's freeze rule, awaiting the owner's approval. Not re-run: the full A9 matrix on one clean commit (the PRD asks for one).
- Still open as before: VLM-INT-001's three FO4 cells (DBTechHighSchool01 76 volumes, TrinityTower01 12, zInstituteRotunda 6) and the exterior counterparts in its table (their geometry probes were diagnostic-shader patches kept outside the repo); VLM-INT-006's full base and DLC live ratios.
- Use `Refs #6727`, never `Fix`: criteria remain open.
