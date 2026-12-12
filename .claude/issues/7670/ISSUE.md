# #7670: CRAFT framework promotion (Q2)

State: OPEN
Labels: documentation, enhancement, gameplay, scripting, Q2

Part of #7654. PRD [§9 Phase 0](https://github.com/matiaszanolli/ByroRedux/blob/main/docs/prd/crafting-support.md#9-delivery-sequence).

## Problem Statement
The CRAFT (Community Crafting Framework) is a community-created overhaul that adds new recipes, stations, and crafting mechanics beyond the vanilla game's scope. The framework needs to be profiled, recording the dialogue and script paths it needs, and then promoted to Q2 status in the PRD roadmap.

## Evidence Gaps
- No documented profile of the CRAFT framework's script paths, dialogue, and record requirements
- No assessment of which vanilla recipes the framework overrides or complements
- No verification of the framework's compatibility with the engine's crafting transaction
- Q2 promotion requires: a profiled framework, measured baseline, and compatibility confirmation

## Acceptance Criteria
- [ ] Framework profile: record all script entry points, dialogue paths, and record modifications needed by the CRAFT framework
- [ ] Compatibility confirmation: verify the framework works with the engine's crafting transaction (no conflicts with atomic apply, preview, commit)
- [ ] Baseline measurement: record current crafting work and latency before framework integration
- [ ] Q2 promotion: move the CRAFT framework from Q1 to Q2 in the PRD roadmap, with measured gates

## Related
- #7654 (parent — Crafting Support)
- #7655 (Phase 0 — design and census)
- #7656 (Phase 1 — UI and transaction)
- #7657 (Phase 2 — Fallout 3 schematics)
- #7658 (Phase 3 — Fallout 4 modifications)
- #7671 (later promotion — Q3, feature stretch)

## Notes
The CRAFT framework is a community overhaul that builds on the engine's crafting support. It adds new mod-authoring mechanisms, recipe translation, and station workflows. The framework's script paths and dialogue need to be recorded before Q2 promotion, and compatibility with the engine's atomic transaction must be confirmed.

## Reference Data Locations
- `/mnt/data/src/reference/uesp-wiki/` — UESP wiki (framework mod documentation)
- `/mnt/data/src/reference/geck-esp-wiki/` — GECK wiki (script entry points)
- `/mnt/data/src/reference/crates/plugin/src/` — Plugin record parsing (GRUP walk, FormID remap)
- `/mnt/data/src/reference/crates/scripting/src/` — Papyrus obscript schema (script patterns)
