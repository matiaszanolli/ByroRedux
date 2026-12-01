# #7697 AI-1-04: Spawn notes the Once Per Day block for a deferred (conditional-leaf tree) package it then declines to install, so the first tick rejects the package for 24 game hours

**Labels**: low,ai,gameplay,game:skyrim,bug

From `docs/audits/AUDIT_AI_2026-12-01.md` (`/audit-ai`, audit HEAD 1a5317489).

- **Severity**: LOW
- **Dimension**: 1 (Selection at spawn)
- **Location**: `byroredux/src/npc_spawn/ai_package.rs:1235-1237` (`note_selected` on the spawn winner) before `:1246` (`active.filter(|p| !tree::needs_an_actor(..))`)
- **Status**: NEW
- **Trigger**: Skyrim (or FO4/SF), an actor whose spawn-time winner P is a Once Per Day (`PKDT` 0x400) tree package whose template has a leaf with its own conditions, and whose window is open at spawn. Vanilla Skyrim.esm: 7 non-ForceGreet packages by raw scan (`SolitudeTempleMinisterGreet6x18`, `WEDL04GroupMovement`, `WE27/28ScoutGroupMovement`, `PatrolAndHunt`, `dunBlindCliffOpenPassagePKG`, `DefaultPredatorPackage`); the 60 ForceGreet ones also match but their leaf usually declines anyway (AI-1 "Not filed"). Mods add more.
- **Description**: INC7-1 (aee4fab7a) defers such a tree to the first tick, but the order in `apply_ai_package_behavior` is `select_active_package` → `note_selected(P)` → filter. The block is therefore written at spawn for a package the actor never started. On the first tick `current` is `None` (the runtime was stamped `active_package_form_id: None`), P is a Once Per Day package, its block is under 24 h old, so `once_per_day_blocked` rejects it and the scan picks a lower package. (`adopt_entity_day_blocks` has by then moved the block onto the placed reference, so a respawn in the same day is blocked too.) The deferral that was meant to let the first tick install P is defeated for exactly the Once Per Day packages.
- **Evidence**: `ai_package.rs:1224-1247` ordering; `package_flags.rs:220-227`; `apply_ai_package_behavior_defers_a_tree_whose_leaf_has_conditions` (`npc_spawn/tests.rs:2917`) uses a package with no flags. Census of the 118 vanilla Skyrim Once Per Day packages: 67 reach a conditional leaf (raw scan; upper bound).
- **Impact**: P does not run at that spawn, and not until its block lapses (24 game hours, ~48 real minutes at the default scale) if the window is still open then. If the window opens later while the cell stays loaded, P is unaffected (no block yet). Small reach.
- **Related**: AI-1-03 (same mechanism, other entry), #7340, INC7-1.
- **Suggested Fix**: call `note_selected` only for the package the spawn actually installs (after the `needs_an_actor` filter); the first tick notes it when it selects it.

## Completeness Checks
- [ ] **SIBLING**: Same pattern checked in the related movers / producers / consumers named above
- [ ] **LOCK_ORDER**: If a query or resource scope changes, TypeId-sorted acquisition and the system's declared `Access` are preserved
- [ ] **SAVE**: If a saved component's shape or a NOT_SAVED reason changes, the registry, `FORMAT_MAJOR` rule and completeness guards are updated
- [ ] **TESTS**: A regression test pins this specific fix
