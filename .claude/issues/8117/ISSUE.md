# #8117 — ECS-2026-12-26-D9-01: A graph installed or driven after seating overwrites the held seat pose

https://github.com/matiaszanolli/ByroRedux/issues/8117
Labels: medium,animation,ecs,game:fo4,bug

Found by the ECS audit of 2026-12-26 at c80175595, by reading the code; not reproduced at runtime.

- **Severity**: MEDIUM
- **Dimension**: Animation runtime
- **Location**: `byroredux/src/asset_provider/actor_graph.rs:184-198`; `crates/scripting/src/animation_graph.rs` (`send`, `pause_graph_for_seat`, `owners_held_by_a_seat`)
- **Status**: NEW
- **Description**: `pause_graph_for_seat` does nothing when no graph exists yet. The later install calls `graph.start()` and `apply_playback_for` without looking at `Seated`, which replaces the parked player, so the hold test (a seated owner with a player that is not playing) no longer matches. `send` also ignores `parked`.
- **Impact**: A Fallout 4 actor stays seated while playing its standing clips. The install case needs seating between the idle player being queued and the graph being installed, most likely at cell load. That window was traced, not observed.
- **Related**: 374607963, 869d93f9f, #6660
- **Suggested Fix**: Install a seated owner's graph already parked, and apply no playback while parked.

## Completeness Checks
- [ ] **SIBLING**: Same pattern checked in related sites
- [ ] **TESTS**: A regression test pins this specific fix
