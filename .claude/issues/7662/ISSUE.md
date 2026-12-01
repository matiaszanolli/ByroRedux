# #7662 — Crafting Phase 0 verify: Skyrim zero-cost Blade of Woe tempering and recipes with no created object

State: OPEN
Labels: enhancement, gameplay, game:skyrim

Part of #7655 (crafting Phase 0 verify register, [corpus §7](https://github.com/matiaszanolli/ByroRedux/blob/main/docs/engine/crafting-corpus.md#7-verify-register)); tracking #7654.

**Question.** Two vanilla Skyrim recipes author no ingredients (`CNTO`): `TemperWeaponDBBladeOfWoeReward` and `TemperWeaponDBBladeOfWoeAstrid`, both at the sharpening wheel ([corpus §3](https://github.com/matiaszanolli/ByroRedux/blob/main/docs/engine/crafting-corpus.md#3-skyrim-stations-skill-and-conditions)). `CraftingBook::from_index` drops a recipe with no ingredients, so Redux never offers them. Does the retail sharpening wheel offer a free improvement of the Blade of Woe, and under what conditions?

Related, in the same trace: seven recipes author no created object (`CNAM`), six `TemperArmor…` pieces and `RecipeArmorSteelPlateShield`. Record whether the retail menu lists them.

Settle it from a source of the kind named below: a retail trace, the CK / GECK wikis, UESP, xEdit, or the shipped data. This repository and its issues are not a source for original behavior, and game executables are not decoded to settle it. If no source settles it, say so here and the requirement keeps its interim rule.

## Acceptance Criteria
- [ ] CRFT-TXN-004: a retail trace at a sharpening wheel, holding each Blade of Woe, records whether the improvement is listed and what it costs
- [ ] The same trace records whether any of the seven recipes with no created object appears at the armor table or forge
- [ ] The corpus verify register records the rule, and CRFT-TXN-004's zero-cost case in the [design](https://github.com/matiaszanolli/ByroRedux/blob/main/docs/engine/crafting.md#7-the-transaction) follows it

