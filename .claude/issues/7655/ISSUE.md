# #7655 — Crafting support Phase 0: evidence, design and budgets (no engine code)

State: OPEN
Labels: documentation, enhancement, gameplay, game:fnv, game:fo3, game:fo4, game:fo76, game:skyrim, game:starfield

Part of #7654. PRD [§9 Phase 0](https://github.com/matiaszanolli/ByroRedux/blob/main/docs/prd/crafting-support.md#9-delivery-sequence).

Settle what the later phases depend on, write the crafting design, and set the budgets. No engine code changes in this phase. Its outputs are the catalog, the corpus, the verify list, the design, the per-title smoke scripts and the per-title reward table, with Q1–Q4 applied.

Each "verify" item needs the kind of source its requirement names: the GECK or CK wikis, UESP, xEdit, or a retail trace. This repository and its issues are not a source for how the original games behave. An item with no source is filed as an issue. Do not decode game executables to settle one.

Already measured in PRD review (2026-11-30, installed masters), so these can be pinned rather than rediscovered:
- Skyrim `FURN` `WBDT`: the smelter, tanning rack and cook pot author Uses Skill -1; the forge, sharpening wheel and armor table credit Smithing (10).
- Starfield: all 82 `RSPJ` records carry `BNAM` `WorkbenchResearchKeyword`, and both Bench Type Research furniture records carry that keyword.
- FNV: `RecipeGeckoSteak` is in `CampfireRecipes`, `RecipeWeaponRepairKit` in `WorkbenchRecipes`, `Recipe127mm` and `RecipeBreakdown127mm` in `ReloadingBenchRecipes` (the breakdown has 4 outputs). `DeadMoney.esm` has 6 recipes with a NULL category.

## Acceptance Criteria
- [ ] PRD §7.2 setup: master versions and the owned mod fixtures are pinned; each playable §7.2 row has a versioned fixture, a reachable route and expected outcomes, or a named blocking issue
- [ ] CRFT-UI-007: a per-title smoke script under `docs/smoke-tests/` holds the engine with `--bench-hold` and drives `craft list` / `craft make` through `byro-dbg`, as the M43 gate does; a script whose phase has not landed records itself as skipped
- [ ] CRFT-DATA-004 / CRFT-NG-001: a per-title catalog lists recipe dialects, station links, visibility and gate coverage, and executable operations versus placement
- [ ] CRFT-GATE-003: conditions and run-on contexts on shipping recipes are measured, including how many Skyrim recipes today's permissive branch lets through
- [ ] CRFT-DATA-007: the FO3 script patterns that qualify for the crafting transaction, and those that keep their ObScript route, are recorded
- [ ] CRFT-DATA-008: the author-facing behavior of the candidate script hooks is verified against the original game and the existing runtime host catalog, or filed
- [ ] CRFT-TXN-004: how each authoring format represents a valid zero-cost recipe and a default result quantity is verified or filed
- [ ] CRFT-TXN-005: FO4 material-source precedence, exclusions, attribution and surplus are verified with a retail trace, or filed
- [ ] CRFT-TXN-006: the FO4 modification family and its swap and removal behavior are verified against retail data, or filed
- [ ] CRFT-TXN-007 / CRFT-DATA-009: the per-title reward table (crafting event and reward rule per operation, credited skill from the station) is checked in with the design; per-title payloads, batch reward rules, FNV quantity handling, whether FO4 crafting awards experience, and Starfield perks are verified or filed
- [ ] PRD §6 row 1 / §7.1 FO3: the vanilla FO3 workbench flow (scripted message menu versus recipe menu), schematic acquisition, upgrade and item condition are verified against `SchematicsWorkbenchScript` in the GOTY `Fallout3.esm` and a retail trace, or filed
- [ ] PRD §7.1 Skyrim: whether LE and SE `COBJ` and `FURN` data differ is verified; with no difference, LE runs the SE fixtures
- [ ] PRD §7.2 Starfield: a reachable workbench is pinned and the dependent equipment recipe of `Equipment_Research_Backpack_01` is confirmed
- [ ] Q2: the community CRAFT framework is profiled, recording the dialogue and script paths it needs
- [ ] PRD §8: the reference machine and release build are named, the baseline is collected, and the measurement protocol is recorded
- [ ] The crafting design (recipe translation, station lookup, material resolution, atomic commit, the equipment-modification contract, content authoring and save boundaries) is written and registered in `docs/engine/index.md`
- [ ] A crafting row is open in ROADMAP's Active Roadmap

**Exit (PRD §9):** each playable row in §7 has a versioned fixture, reachable route, expected outcomes, and a measurable baseline or a named blocking issue; the crafting design is registered in the engine index; the per-title reward table is checked in with it; the crafting row is open in ROADMAP.

