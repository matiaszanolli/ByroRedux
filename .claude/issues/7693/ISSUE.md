# #7693 AI-5-02: A Dialogue (force-greet) package re-greets after every load and after a stream respawn; the restore bypasses the Once Per Day block that #7317 keyed by reference

**Labels**: medium,ai,gameplay,dialogue,save-load,bug

From `docs/audits/AUDIT_AI_2026-12-01.md` (`/audit-ai`, audit HEAD 1a5317489).

- **Severity**: MEDIUM
- **Dimension**: 5 (a finished one-shot lost across respawn/load re-runs its package)
- **Location**: `byroredux/src/npc_spawn/ai_package.rs:807-815` (the Dialogue arm stamps a fresh `ForceGreetDirective` on every install); `:1287-1321` (`install_package_now` does not consult `PackageDayBlocks` or any done state); `byroredux/src/cell_loader/stream_snapshot.rs:407-431` (calls it); `byroredux/src/npc_spawn/package_flags.rs:114-149` (a load restarts the block at the loaded clock); `byroredux/src/systems/forcegreet.rs:60-65` (the NOT_SAVED reason)
- **Status**: NEW (related closed: #5376 gated which Dialogue packages install, #7317 / #7340 the Once Per Day block)
- **Trigger**: FO3 (172 of 386 PACK Dialogue records carry Once Per Day, raw scan), FNV (21 of 332, 178 Must Complete), Skyrim (most of the 118 Once Per Day packages are ForceGreet, `dim1.md` AI-1-03/04). An NPC whose Dialogue package wins its window force-greets the player; the conversation completes (the directive is consumed). Then either (a) the player saves and loads (fresh process or in-process), or (b) the NPC's tile is evicted and respawned (walk 4+ cells away and back, or an interior round trip) while the package still wins.
- **Description**: nothing remembers that the greeting happened. The directive is the only state and it is removed when the conversation opens; continuous play stays quiet only because the same winner is never re-installed. A respawn or load installs the winner afresh and the Dialogue arm stamps the directive again. For (b) with a Once Per Day package, the spawn-time scan is blocked by the reference-keyed block (#7317), but the snapshot row names the package, `install_package_now` installs it directly, and `current` then equals the package, which `once_per_day_blocked` exempts (`package_flags.rs:220-227`): the 24-hour guarantee is bypassed for exactly the actor that was running the package. For (a), blocks are unsaved by design and restart at the load, so the package wins once more. The NOT_SAVED reason ("a save taken mid-approach re-greets after load") justifies re-greeting only when the greeting had not happened yet.
- **Evidence**: `install_package_now` has no `once_per_day_blocked` call; `scan_with_flags` is the only reader of the blocks. The test `a_once_per_day_block_survives_the_actor_respawning` (`package_flags.rs:452`) exercises `scan_with_flags` only, not the snapshot restore. `forcegreet_open` re-selects the INFO through the saved dialogue state, so a Say Once INFO makes the repeat a silent walk-up (a failed open consumes the directive); an INFO without Say Once opens the dialogue again.
- **Impact**: the greeting UI (or an unannounced walk-up) repeats on each quickload of the same day and each respawn of the greeter. Reach is bounded by how many Dialogue packages the installer accepts (fully modelled, player-targeted, Conversation type) and by quest gating that usually ends such packages; I did not census the installed subset.
- **Related**: #7317, #7340, #7350, #5376, AI-1-03 / AI-1-04 (other Once Per Day entry paths), AI-5-04.
- **Suggested Fix**: make `install_package_now` honour `once_per_day_blocked` for the snapshot's package when the block is still live (treat a restored Once Per Day package as running only if its block was already noted), and keep a per-reference "greeted" mark (parked in `ReferenceState` or the saved dialogue state) that the Dialogue arm checks; at minimum correct the NOT_SAVED reason.

## Completeness Checks
- [ ] **SIBLING**: Same pattern checked in the related movers / producers / consumers named above
- [ ] **LOCK_ORDER**: If a query or resource scope changes, TypeId-sorted acquisition and the system's declared `Access` are preserved
- [ ] **SAVE**: If a saved component's shape or a NOT_SAVED reason changes, the registry, `FORMAT_MAJOR` rule and completeness guards are updated
- [ ] **TESTS**: A regression test pins this specific fix
