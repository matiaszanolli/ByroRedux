# #7658: Crafting support Phase 3: FO4 components and equipment (wave 3)

**State:** OPEN

Part of #7654. PRD [§9 Phase 3](https://github.com/matiaszanolli/ByroRedux/blob/main/docs/prd/crafting-support.md#9-delivery-sequence). Builds on #7656's transaction.

Add FO4 component costs, authorized material sources and verified instance modification. Today the `COBJ` decoder reads only Skyrim's `CNTO` and `NAM1`, so FO4 recipes carry no components and `CraftingBook::from_index` drops them; `OMOD` keeps only its loose-item link. Settlement placement and automated manufacturing stay out (Q3). Dependencies: M46 plugin assets, M48 menu ownership, [Perk Entry Points](https://github.com/matiaszanolli/ByroRedux/blob/main/docs/prd/perk-entry-points.md), [Hand Equipment](https://github.com/matiaszanolli/ByroRedux/blob/main/docs/engine/hand-equipment.md), [Portable Save References](https://github.com/matiaszanolli/ByroRedux/blob/main/docs/prd/portable-save-references.md).

## Acceptance Criteria
- [ ] CRFT-DATA-005: the FO4 exchange fixture (`co_food_VegetableStarch`) uses the same operation handlers as the Skyrim and FNV fixtures and creates the authored count
- [ ] CRFT-DATA-009: the FO4 station operation kind comes from `FURN` `WBDT` Bench Type, which authors no skill
- [ ] CRFT-NG-001 / CRFT-DATA-004: workshop placement `COBJ` records get an explicit catalog disposition and reason instead of becoming bench output
- [ ] CRFT-TXN-005: a mixed loose-component and junk spend matches the Phase 0 cost and surplus ledger
- [ ] CRFT-GATE-005: a modification qualifies on the selected copy; the fixture uses two copies of one base with different mods
- [ ] CRFT-TXN-006: a weapon mod and an armor mod change only the selected item; the fixture checks equipped stats, appearance where the attachment path supports it, other copies, and authored loose-mod returns
- [ ] CRFT-GATE-002: perk-gated recipes are hidden or blocked as authored, before and after the perk changes
- [ ] CRFT-TXN-007: the FO4 crafting event and reward are emitted once per operation, per the Phase 0 reward table
- [ ] CRFT-SAVE-001 / CRFT-SAVE-002: installed modifications survive save and load, and resolve to the same identities when unrelated plugins are reordered
- [ ] CRFT-DATA-011: preflight's crafting section reports each PRD §6.1 interim rule that applies to a title in the profile
- [ ] Dependency: a condition model for `ModdedItemHasKeyword` (corpus §5)

**Exit (PRD §9):** component spend and returns match the ledger, from a retail trace or a §6.1 rule, and both the weapon and armor scenarios pass with a mod override and across save/reload (PRD §7.2 FO4 row).

