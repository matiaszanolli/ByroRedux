# #7670 — Crafting Phase 0 verify: profile the Fallout 3 CRAFT framework

State: OPEN
Labels: enhancement, legacy-compat, game:fo3

Part of #7655 (crafting Phase 0 verify register, [corpus §7](https://github.com/matiaszanolli/ByroRedux/blob/main/docs/engine/crafting-corpus.md#7-verify-register)); tracking #7654.

**Profile of the community CRAFT framework for Fallout 3** (Q2: wave 2 ships without it; it is promoted when its own fixture passes). Phase 0 could only read public Nexus listings ([corpus §8](https://github.com/matiaszanolli/ByroRedux/blob/main/docs/engine/crafting-corpus.md#8-the-craft-framework-q2)): CRAFT is a master file that add-ons load after, add-ons name a minimum CRAFT version, and it has workbench dialogue. The files themselves were not readable by automation (the site serves a bot challenge), so its dialogue, quests and scripts are not inventoried.

What is needed: the dialogue topics and quests CRAFT adds, the scripts that run its workbench, the forms add-ons edit to register a recipe, and which of those the engine's script runtime already hosts.

Settle it from a source of the kind named below: a retail trace, the CK / GECK wikis, UESP, xEdit, or the shipped data. This repository and its issues are not a source for original behavior, and game executables are not decoded to settle it. If no source settles it, say so here and the requirement keeps its interim rule. The CRAFT files, obtained by hand, are the expected source.

## Acceptance Criteria
- [ ] Q2: the CRAFT files are obtained and pinned by version and hash
- [ ] The corpus records CRAFT's dialogue, quests, scripts and the forms an add-on edits, each matched to the engine's host catalog
- [ ] The result says what a CRAFT fixture (an add-on plus CRAFT) needs before it can pass, which is the promotion test Q2 names
