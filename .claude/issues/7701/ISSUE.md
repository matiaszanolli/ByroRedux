# #7701 AI-3-07: `forcegreet_system` and `conversation_hold_system` write `Transform` themselves, outside the shared write-back, and no guard pins them

**Labels**: low,ai,tech-debt,test-gap,bug

From `docs/audits/AUDIT_AI_2026-12-01.md` (`/audit-ai`, audit HEAD 1a5317489).

- **Severity**: LOW
- **Dimension**: 3 (one walk write-back)
- **Location**: `byroredux/src/systems/forcegreet.rs:279-290`; `byroredux/src/systems/random_conversation.rs:679-691`; guards `walk_movers_share_one_pass_two_write_back` / `cacheless_walk_movers_share_apply_walk_step` (`byroredux/src/systems/navmesh_path.rs:1030-1095`) list six and four files respectively
- **Status**: NEW
- **Trigger**: none (code shape; behavior identical today).
- **Description**: both consume `cached_walk_step` (which itself writes `NavPath`, `navmesh_path.rs:737-747`) and then open their own `query_mut::<Transform>()` loop instead of `apply_walk_step`. They are the two single-actor movers the #6364 guard (`apply_walk_step` for the cacheless four) forgot, so a future change to the shared step (rotation handling, Y policy) will miss them.
- **Impact**: drift risk only.
- **Suggested Fix**: route both through `apply_walk_step` and add them to `cacheless_walk_movers_share_apply_walk_step`.

## Completeness Checks
- [ ] **SIBLING**: Same pattern checked in the related movers / producers / consumers named above
- [ ] **LOCK_ORDER**: If a query or resource scope changes, TypeId-sorted acquisition and the system's declared `Access` are preserved
- [ ] **SAVE**: If a saved component's shape or a NOT_SAVED reason changes, the registry, `FORMAT_MAJOR` rule and completeness guards are updated
- [ ] **TESTS**: A regression test pins this specific fix
