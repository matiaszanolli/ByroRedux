# #8116 — ECS-2026-12-26-D1-02: The loading screen holds `CharacterLevel` across `CharacterRuleset`

https://github.com/matiaszanolli/ByroRedux/issues/8116
Labels: high,ecs,concurrency,ui,bug

Found by the ECS audit of 2026-12-26 at c80175595, by reading the code; not reproduced at runtime.

- **Severity**: HIGH (same rule; main thread only)
- **Dimension**: Lock ordering
- **Location**: `byroredux/src/scaleform_loading.rs:17-29`
- **Status**: NEW (11f7b42106, before the baseline)
- **Description**: The `ComponentRef` from `world.get::<CharacterLevel>` lives for the whole of `player_info`, including `try_resource::<CharacterRuleset>()`. `get_xp_for_next_level` (`crates/scripting/src/condition/eval/actor.rs`) holds the ruleset and then reads `CharacterLevel`, and `combat/common.rs` does the same. `docs/engine/ecs.md` says `CharacterLevel` is read snapshot-first.
- **Impact**: A detector abort on a loading screen in a session that also ran a reverse site.
- **Suggested Fix**: Copy `level` and `xp` out before reading the ruleset.

## Completeness Checks
- [ ] **SIBLING**: Same pattern checked in related sites
- [ ] **LOCK_ORDER**: If a RwLock scope changes, the documented acquisition order is preserved
- [ ] **TESTS**: A regression test pins this specific fix
