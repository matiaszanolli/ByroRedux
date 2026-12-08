# #6772: Volumetric Lighting Phase 0 leftover: non-override region rule and region-replaces-climate need an original-engine observation or an owner decision (VLM-REG-002)

Labels: enhancement, game:fnv, game:fo4, game:oblivion, esm-plugin

Left open by Phase 0 (#6724); part of the Volumetric Lighting PRD (https://github.com/matiaszanolli/ByroRedux/blob/main/docs/prd/volumetric-lighting.md, VLM-REG-002 and §5.1). Blocks the tie rules of Phase 1 (#6725). Needs an observation of the original engine (not available to the census) or an owner decision.

## What the census settled (`region_weather_census`, 2026-11-07; EXAL §3.2)
Exterior cells whose `XCLR` names two or more weather regions, none overriding, with differing weather tables: Oblivion 527 (every one with equal Priority, so Priority cannot decide), FNV 8 and FO4 11 (all with different Priorities), FO3 and Skyrim 0. So the rule is not moot on Oblivion, FNV or FO4.

## What is not known
1. Which non-override region wins when several overlap, per game (no wiki page states it).
2. Whether a region's Weather section replaces the climate's weather list or adds to it (§5.1).

## Acceptance Criteria
- [ ] An in-game observation per game with its save and cell (the Oblivion case first: 527 cells), or an owner decision recorded in PRD §10 as an engine choice under VLM-HF-008 with the censused cases as the evidence
- [ ] VLM-REG-002 and the replace-versus-add question rewritten from `Phase 0: verify` to settled

