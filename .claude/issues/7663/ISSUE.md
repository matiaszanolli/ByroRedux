# #7663 — Crafting Phase 0: measure Fallout 4 and Starfield recipe condition coverage in the engine catalog

State: OPEN
Labels: enhancement, scripting, game:fo4, game:starfield

Part of #7655 (crafting Phase 0 verify register, [corpus §7](https://github.com/matiaszanolli/ByroRedux/blob/main/docs/engine/crafting-corpus.md#7-verify-register)); tracking #7654.

**Measurement.** The condition functions Fallout 4 and Starfield recipes use ([corpus §5](https://github.com/matiaszanolli/ByroRedux/blob/main/docs/engine/crafting-corpus.md#5-fallout-4-starfield-and-fallout-76)), and whether the engine's condition catalog models each for that game, the way the corpus already records for Skyrim (one uncatalogued function, `GetQuestCompleted`, gating eight recipes).

| Title | Functions in recipe conditions (index: uses) |
|---|---|
| Fallout 4 | `HasPerk` 448: 1 204, `ModdedItemHasKeyword` 749: 204, `GetGlobalValue` 74: 44, `LocationHasKeyword` 562: 42, `GetStageDone` 59: 37, `GetInWorldspace` 310: 5, `GetInFaction` 71: 4, `GetWorkshopObjectCount` 691: 3 |
| Starfield | `IsResearchComplete` 874: 987, `HasKeyword` 560: 810, `GetLevel` 80: 481, `GetGlobalValue` 74: 192, `GetPerkRank` 507: 19, `GetQuestCompleted` 543: 14, `GetStageDone` 59: 12, `HasPerk` 448: 10 |

This is a code measurement against `crates/scripting/src/condition/` (`is_modeled`, the catalog rows and the per-game foreign-index table), not an original-engine question.

## Acceptance Criteria
- [ ] CRFT-GATE-003: for each function above, the corpus records whether `is_modeled` answers it in that game, and how many recipes each unmodeled one would block under CRFT-GATE-003
- [ ] `scripts/crafting-census.py` reports the full function list (not only the top 8) so the measurement can be repeated

