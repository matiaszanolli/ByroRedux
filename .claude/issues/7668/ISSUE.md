# #7668 — Crafting Phase 0 verify: script entry points for preflight's crafting section

State: OPEN
Labels: enhancement, legacy-compat, scripting, esm-plugin

Part of #7655 (crafting Phase 0 verify register, [corpus §7](https://github.com/matiaszanolli/ByroRedux/blob/main/docs/engine/crafting-corpus.md#7-verify-register)); tracking #7654.

**Question for CRFT-DATA-008.** Preflight's crafting section lists, per title, each supported authoring form and script entry point with its disposition. That needs the list of candidate script entry points mod authors use to reach crafting, with their author-facing behavior taken from the CK / GECK wikis, and each matched against what the engine's script runtime already hosts.

Starting points: the GECK's `ShowRecipeMenu` (New Vegas, recipe category argument) and its recipe functions; the Papyrus crafting surfaces in the Skyrim and Fallout 4 CK wikis (for example the Fallout 4 `ConstructibleObject` script); Fallout 3's activation scripts ([corpus §4](https://github.com/matiaszanolli/ByroRedux/blob/main/docs/engine/crafting-corpus.md#4-fallout-3-the-workbench-is-a-script)).

Settle it from a source of the kind named below: a retail trace, the CK / GECK wikis, UESP, xEdit, or the shipped data. This repository and its issues are not a source for original behavior, and game executables are not decoded to settle it. If no source settles it, say so here and the requirement keeps its interim rule.

## Acceptance Criteria
- [ ] CRFT-DATA-008: a per-title table of candidate entry points, each with its wiki source and its author-facing behavior
- [ ] Each entry is matched to the engine's host catalog as hosted, partly hosted or not hosted, with the file that hosts it
- [ ] The table is checked in with the corpus, and preflight's crafting section uses its dispositions

