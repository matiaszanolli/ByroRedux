# #7430: M48 verify: what the original draws for a HUD under a modal, and menu flags and codes with no source

State: OPEN

Part of #6641. Filed from [PRD §9.1 "Open at the Phase 0 exit"](https://github.com/matiaszanolli/ByroRedux/blob/main/docs/prd/game-ui-integration.md#91-phase-0-results-2026-11-08-6643-corrected-2026-11-27), as re-checked on 2026-11-27. Both items were owned by Phase 1 (#6653), which is closed, and no open issue took them over.

## Questions

**1. What does the original draw for a HUD under a modal menu? (GUI-REG-003)**
Phase 0 settled that Skyrim and Fallout 4 *report* the HUD open. What is *drawn* is not settled by the public sources read. Fallout 4's definitions show a mechanism (`passesTopMenuTest && menuCanBeVisible`, `kRendersUnderPauseMenu`), Skyrim's is not named, and FO3 / FNV drive the HUD from a state machine (`HUDMainMenu::HUDStates`). Until measured, the registry keeps the HUD open and nothing hides it (PRD §6 row 11).

**2. Menu flags and menu codes with no source (GUI-REG-004 / -006)**
No source read documents a pause, menu-mode or save flag for any Oblivion, FO3 or FNV menu, and some Skyrim and Fallout 4 menus have no sourced flags either. These menus get a stated engine default (`docs/data/game-ui/menu-flags-*.tsv`). The menu codes that no source names are listed in the PRD §9.1 "code 1004" row.

## What would settle them
A capture of the original game, or a documented external source (PRD standard, rule R3). Decoding the original executables is not a route: the owner ruled it out for rules on 2026-11-20.

## Acceptance Criteria
- [ ] GUI-REG-003: for each in-scope game, what the original draws for a HUD under a modal is recorded with its source, or recorded as still undocumented; where a source differs from the registry default, the engine and PRD §6 row 11 are updated, or a follow-up issue is filed
- [ ] GUI-REG-004: every `undocumented` entry in `menu-flags-*.tsv` either gains a cited source or stays marked with its engine default and the reason
- [ ] GUI-REG-006: each unnamed menu code gains a cited source or stays recorded as unknown
- [ ] The results are recorded in PRD §9.1

