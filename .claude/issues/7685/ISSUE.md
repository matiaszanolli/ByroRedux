# #7685 AI-2-05: Follow resolves its target once and never retries, so a follower spawned before its leader's REFR stands still for the package's life (#5724 fixed Travel / Guard / Escort-lead only)

**Labels**: medium,ai,gameplay,bug

From `docs/audits/AUDIT_AI_2026-12-01.md` (`/audit-ai`, audit HEAD 1a5317489).

- **Severity**: MEDIUM (raised from LOW at merge: AI-3-04 and AI-5-06 traced the same frozen target to Escort's collect phase and to a leader evicted and respawned by streaming, which makes the trigger ordinary rather than a first-tick race.)
- **Dimension**: 2 (movers; delayed-reference retry)
- **Location**: `byroredux/src/systems/follow.rs:190-201` (resolves on first sight, writes `FollowState { target_entity: resolved }` even when `None`), `:203-216` (a `None` target stands still); `byroredux/src/systems/escort.rs:273-276, 310-314` (an unresolved collect target is treated as "nothing to collect")
- **Status**: NEW (a pinned test, `follow.rs:392`, asserts "persist a resolved-to-None state on first tick, not retry every frame"; a clocked retry is compatible with it)
- **Trigger**: FNV / FO3, a Follow or Accompany package whose PTDT is a specific non-player reference (FNV: 39 Follow + 14 Accompany packages; 52 Follow packages target the player and are unaffected), on an actor whose package installs at spawn while the budgeted cell load has not yet spawned that REFR (the leader sorts after the follower, or sits in a not-yet-loaded cell).
- **Description**: `travel.rs:75-141` documents why: "the scheduler can run between budgeted cell-load slices". a02522d1b gave Travel, Escort (destination) and Guard a `defer_unresolved_reference` retry; Follow's target and Escort's collect target kept the resolve-once discipline. A `None` follower never recovers until a package handover reinstalls it; an Escort with an unresolved collect target skips the collect phase and leads to its destination alone.
- **Evidence**: `follow.rs:193-199` `let resolved = resolve_follow_target(world, behavior); (resolved, Some(FollowState { target_entity: resolved }))`.
- **Impact**: A follower does not follow, an escort does not collect: narrow reach (non-player targets), no workaround short of a re-evaluation.
- **Related**: #5724, #5500.
- **Suggested Fix**: Do not persist a `None` target; retry through `defer_unresolved_reference` on `ANCHOR_RETRY_SECS` for Follow and the Escort collect phase, then keep the current stand-still / skip behaviour as the fallback.
- **Also traced as**: AI-3-04 (Dim 3), kept verbatim under "Merged duplicates".
- **Also traced as**: AI-5-06 (Dim 5), kept verbatim under "Merged duplicates".

## Also traced as AI-3-04

Independently traced by another dimension of the same audit:

- **Severity**: MEDIUM
- **Dimension**: 3 (target resolution)
- **Location**: `byroredux/src/systems/follow.rs:30-38 (doc), 62-66, 173-205`; `byroredux/src/systems/escort.rs:270-292, 275`; compare `byroredux/src/systems/travel.rs:111-141` (`defer_unresolved_reference`)
- **Status**: NEW (sibling of closed #5724, which fixed Travel, Escort-lead and Guard only)
- **Trigger**: FNV/FO3/Oblivion budgeted cell load where a Follow/Escort actor spawns before the NPC its PTDT names (the census #5724 measured for Travel: 61 same-cell target-after-actor pairs; the Follow/Escort figure was not run), or any time the followed NPC is evicted and respawned under a new `EntityId` while the follower stays resident (leader moved by a scripted `MoveTo` ledger relocation, a stream eviction of the leader's cell). Following the player is unaffected (always resolvable).
- **Description**: `FollowState.target_entity` is resolved on the first tick and inserted even when it is `None`; "Resolution is not retried" and a despawned target means "the actor stands still from that point on" (`follow.rs` module doc). Escort's collect phase treats an unresolved target as "nothing to collect" and goes straight to the lead phase, so an escort whose escortee had not spawned yet delivers nobody and ends `Escorted`. The skill text states "Follow / Escort-collect re-read the target per tick": only the position is re-read; the entity is frozen.
- **Impact**: a permanently idle follower, or an escort that completes without its charge, for the life of the package; save/load does not heal it (`FollowState` is not saved, but a reload re-runs the same first-tick race).
- **Related**: #5724, #5500/#5527 (Eat/Sleep), `ANCHOR_RETRY_SECS`.
- **Suggested Fix**: do not insert `FollowState` while the FormID is unresolved (retry on `ANCHOR_RETRY_SECS`), and re-resolve by FormID when the stored `EntityId` no longer has a `GlobalTransform`; give Escort-collect the same retry before it skips to lead.

## Also traced as AI-5-06

Independently traced by another dimension of the same audit:

- **Severity**: LOW
- **Dimension**: 5 (state keyed by `EntityId` lost on respawn)
- **Location**: `byroredux/src/systems/follow.rs:190-216`; `byroredux/src/systems/escort.rs:273-316`; `crates/core/src/ecs/components/follow.rs:59-61`, `crates/core/src/ecs/components/escort.rs:87-90`
- **Status**: NEW (extends AI-2-05, which covers a leader not yet spawned)
- **Trigger**: FNV / FO3, a Follow or Accompany package whose PTDT is a specific non-player reference (39 + 14 FNV packages), or an Escort whose collect target is an NPC. The leader's spawn tile is evicted while the follower's is not (ownership is by spawn tile, not live position, `stream-boundary-state-continuity.md` §2), then the leader's tile streams back in.
- **Description**: `FollowState.target_entity` is resolved once ("`target_entity` itself never changes", `follow.rs:28-30`) and the leader respawns under a new id, so `world.get::<GlobalTransform>(dead)` is `None` and the follower stands still "this tick" for the rest of the package. An Escort in its collect phase reads a dead target as "nothing to collect" (`escort.rs:310-314`) and leads to its destination alone. Neither state is carried because it holds an `EntityId`; no FormID re-resolve exists.
- **Evidence**: the module doc itself says "or later despawns, Follow does not re-resolve — the actor stands still from that point on" (`follow.rs:50-51`). The skill's Dim 3 line "Follow / Escort-collect re-read the target per tick" is true of its position only.
- **Impact**: narrow (non-player leaders); the follower resumes only on a package change.
- **Related**: AI-2-05, #5724.
- **Suggested Fix**: keep the leader as a FormID (`behavior.target_form_id` already holds it) and re-resolve when `GlobalTransform` is missing, on the shared `ANCHOR_RETRY_SECS` clock.

## Completeness Checks
- [ ] **SIBLING**: Same pattern checked in the related movers / producers / consumers named above
- [ ] **LOCK_ORDER**: If a query or resource scope changes, TypeId-sorted acquisition and the system's declared `Access` are preserved
- [ ] **SAVE**: If a saved component's shape or a NOT_SAVED reason changes, the registry, `FORMAT_MAJOR` rule and completeness guards are updated
- [ ] **TESTS**: A regression test pins this specific fix
