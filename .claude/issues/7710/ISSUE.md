# #7710 AI-5-08: The snapshot store's "cleared on drain" bound is a no-op (clear, then the drain's own batch unload refills it); the design and the skill both say otherwise

**Labels**: low,ai,save-load,bug

From `docs/audits/AUDIT_AI_2026-12-01.md` (`/audit-ai`, audit HEAD 1a5317489).

- **Severity**: LOW
- **Dimension**: 5 (doc/code drift with a behaviour consequence)
- **Location**: `byroredux/src/streaming_helpers.rs:785-790` (`snapshots.clear()`) before `:846` (`cell_loader::unload_cells`) which runs `prepare_cell_eviction` -> `capture_actor_snapshots` (`byroredux/src/cell_loader/unload.rs:457`); `byroredux/src/cell_loader/stream_snapshot.rs:147-155, 190`; `docs/engine/stream-boundary-state-continuity.md` §5; `byroredux/src/save_io/registry_completeness_tests.rs:519`
- **Status**: NEW
- **Trigger**: any `drain_streaming_state`: an exterior to interior door, an exterior to exterior transition, a debug load. (Save loads remove the store first, `reference_state.rs:300-322`, so they are unaffected.)
- **Description**: the drain empties the store and then unloads every resident cell and the persistent root in one batch, and each unload captures a row for every actor with package state. After the drain the store holds the whole drained population, and nothing clears it until the next drain (which clears, then refills). The documented bound ("a drain is precisely the moment that stops being true") never applies; "survives neither a drain nor a save" (skill Dim 5 Method) is false for the drain.
- **Evidence**: the order within `drain_streaming_state` (clear at `:787`, `roots` unload at `:846`); `drain_cell_victims` has no snapshot opt-out.
- **Impact**: low and two-edged. Rows outlive the worldspace session (bounded: one per actor), so a return after days of game time restores old positions and Seated state (`install_package_now` then reselects at the first tick). On the other side the leak is what keeps persistent-root actors (companions, quest NPCs, freed from radius streaming but drained at every worldspace crossing) from losing their Travel/Escort progress on each door round trip; a naive fix that makes the clear effective would regress them.
- **Related**: AI-5-01 (a longer-lived store makes stale rows likelier), #3299.
- **Suggested Fix**: decide the intended lifetime. If rows should survive a drain (persistent actors), update §5, the skill and the NOT_SAVED reason and bound the store by game time; if not, clear after `unload_cells` and carry persistent actors through the ledger instead.

## Completeness Checks
- [ ] **SIBLING**: Same pattern checked in the related movers / producers / consumers named above
- [ ] **LOCK_ORDER**: If a query or resource scope changes, TypeId-sorted acquisition and the system's declared `Access` are preserved
- [ ] **SAVE**: If a saved component's shape or a NOT_SAVED reason changes, the registry, `FORMAT_MAJOR` rule and completeness guards are updated
- [ ] **TESTS**: A regression test pins this specific fix
