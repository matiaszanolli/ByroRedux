# #7709 AI-5-07: `DeadBodyState` is keyed by `EntityId`, so a stream round trip makes a found corpse discoverable (and its `DEAD` event fire) again

**Labels**: low,ai,gameplay,quests,bug

From `docs/audits/AUDIT_AI_2026-12-01.md` (`/audit-ai`, audit HEAD 1a5317489).

- **Severity**: LOW
- **Dimension**: 5 (state keyed by `EntityId` lost on respawn; the NOT_SAVED reason covers loads only)
- **Location**: `byroredux/src/systems/dead_body.rs:34-40, 58-62, 96-111`; `byroredux/src/save_io/registry_completeness_tests.rs:616`
- **Status**: NEW
- **Trigger**: Skyrim / FO4 (a `DEAD` Story Manager root present), a corpse an NPC has already discovered, then an interior round trip or a walk away and back that evicts and respawns the corpse and a seeing NPC (a hostile discoverer is turned Alert by `alert_on_discovery`).
- **Description**: `discovered` retains only live ids (`:62`); a respawned corpse has a new `Entity` with `Dead` restored from the parked row, so it is "fresh" again and the nearest seeing actor raises `DEAD` and, if hostile, alerts. The doc says "once per body" and bounds repeats with the node's reset window, but that window was designed for loads, where the reason says the same.
- **Evidence**: `discovered: HashSet<EntityId>`; no FormID key; the reload path resets the set (`live_load.rs:526`), the stream path does not.
- **Impact**: repeated `DEAD` events and Alert transitions near a known corpse after every interior visit; the SM node's reset window bounds quest starts.
- **Related**: AI-2-04 (the producer's other defect).
- **Suggested Fix**: key `discovered` by the corpse's FormID (the `FormIdComponent`, as `PackageDayBlocks` does).

## Completeness Checks
- [ ] **SIBLING**: Same pattern checked in the related movers / producers / consumers named above
- [ ] **LOCK_ORDER**: If a query or resource scope changes, TypeId-sorted acquisition and the system's declared `Access` are preserved
- [ ] **SAVE**: If a saved component's shape or a NOT_SAVED reason changes, the registry, `FORMAT_MAJOR` rule and completeness guards are updated
- [ ] **TESTS**: A regression test pins this specific fix
