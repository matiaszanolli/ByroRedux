# #7669 — Crafting Phase 0 verify: Fallout 76 COBJ sub-record meanings

State: OPEN
Labels: enhancement, game:fo76, esm-plugin

Part of #7655 (crafting Phase 0 verify register, [corpus §7](https://github.com/matiaszanolli/ByroRedux/blob/main/docs/engine/crafting-corpus.md#7-verify-register)); tracking #7654.

**Question for the Fallout 76 corpus** (PRD §7.2, Phase 4). `SeventySix.esm`'s 14 797 `COBJ` records carry sub-records Fallout 4's do not (`REPM`, `LRNM`, `DESC`, `DNAM`, `RECF` in all but 2, plus `GNAM`, `ZNAM`, `YNAM` in some) ([corpus §5](https://github.com/matiaszanolli/ByroRedux/blob/main/docs/engine/crafting-corpus.md#5-fallout-4-starfield-and-fallout-76)). The corpus does not claim what they mean, because no xEdit Fallout 76 definition is pinned.

Settle it from a source of the kind named below: a retail trace, the CK / GECK wikis, UESP, xEdit, or the shipped data. This repository and its issues are not a source for original behavior, and game executables are not decoded to settle it. If no source settles it, say so here and the requirement keeps its interim rule. xEdit's Fallout 76 definitions are the expected source.

## Acceptance Criteria
- [ ] The xEdit Fallout 76 `COBJ` (and `CMPO`) definitions are pinned to a commit and cited
- [ ] The corpus records each sub-record's meaning, and which carries plan or learn requirements
- [ ] `scripts/crafting-census.py fo76` decodes the learn-method and plan fields, so Phase 4's preflight corpus can give each record a disposition (CRFT-DATA-004, CRFT-NG-003)

