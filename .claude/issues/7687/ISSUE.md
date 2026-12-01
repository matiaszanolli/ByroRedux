# #7687 AI-3-02: A second relocation of an already-ledgered actor into the same loaded cell evicts its body and nothing respawns it

**Labels**: medium,ai,gameplay,scripting,bug

From `docs/audits/AUDIT_AI_2026-12-01.md` (`/audit-ai`, audit HEAD 1a5317489).

- **Severity**: MEDIUM
- **Dimension**: 3 (relocation step)
- **Location**: `byroredux/src/app_step.rs:1100-1125`; `crates/scripting/src/created_references.rs:361-373` (`digest`); `crates/scripting/src/fragment/effects/placement.rs:85-90`; `byroredux/src/cell_loader/relocated.rs:601-621`
- **Status**: NEW
- **Trigger**: Skyrim/FO4 (Papyrus `Actor.MoveToPackageLocation()`), any loaded cell. A quest script calls it twice for the same actor, both package locations lying in the cell the actor is standing in (first call ledgers it in the cell; the second moves it to another package location in that cell). ObScript/Papyrus `MoveTo` whose target has no live body in the same cell reaches the same path.
- **Description**: `ActorMoveRequest::ToPackageLocation` is queued unconditionally (no "both ends have bodies" shortcut, unlike `ToReference`). The step records `ledger.relocate(actor, placement)` and, when a live body exists, `evict_actor` (`app_step.rs:1103-1107`). The respawn is gated by `relocation_step_key`, built from `ActorRelocations::digest()` and the loaded-cell key (`app_step.rs:1121-1125`). `digest()` hashes only `(actor, placement.cell)` and the journeys, "not their poses" (`created_references.rs:361-373`). A repeat relocation into the same cell leaves the digest and the loaded-cell key unchanged, so `self.relocation_step_key == Some(key)` returns before `relocated_in` / `spawn_relocated` run, and `reconcile_logical_identities` (after the return) does not run either. The first-ever relocation works only because it adds the actor to the ledger and so changes the digest.
- **Evidence**: only `step_save_loads` resets the key (`app_step.rs:877`, pinned by `a_save_load_forgets_the_respawn_step_keys`). The same shape was already fixed once for loads (SAVE-1: "left every key equal, so the item or NPC stayed missing"); it remains for in-session repeat moves.
- **Impact**: the actor disappears from the loaded cell (no body, no logical stub) until the loaded-cell set changes or a load resets the key; scripts and aliases bound to it see no entity.
- **Related**: #6924 (the idle gate that introduced the key); XCT-LOC-004/006.
- **Suggested Fix**: bump `relocation_step_key = None` (or fold a per-move counter / the poses into the digest) whenever the `moving` branch evicts a live body.

## Completeness Checks
- [ ] **SIBLING**: Same pattern checked in the related movers / producers / consumers named above
- [ ] **LOCK_ORDER**: If a query or resource scope changes, TypeId-sorted acquisition and the system's declared `Access` are preserved
- [ ] **SAVE**: If a saved component's shape or a NOT_SAVED reason changes, the registry, `FORMAT_MAJOR` rule and completeness guards are updated
- [ ] **TESTS**: A regression test pins this specific fix
