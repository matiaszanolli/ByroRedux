# #7479: ECS-2026-11-28-D5-02: The combat AI and combat input rows omit types their cross-file hops acquire

**Labels**: low,ecs,concurrency,combat,bug

Audit finding **ECS-D5-02** from `docs/audits/AUDIT_ECS_2026-11-28.md`, audited at `a8ee65d44`.

- **Severity**: LOW
- **Dimension**: 5
- **Location**: `boot/schedule/update/combat/{npc_combat_ai,combat_input}.rs`
- **Status**: NEW (class of #6546, #7319, #7362)
- **Description**: both reach `LimbEffects` (`attack_damage_against` → … → `limbs::melee_arm_penalty`) and neither declares it. `npc_combat_ai` also lacks `AiSuspended` (through `collect_unconscious`) and `LoadedCellIndex` (through the melee reach and weapon damage helpers). Neither scan lists the `limbs.rs` hop.
- **Suggested Fix**: declare the types and add the `combat.rs`, `limbs.rs` and `player_control.rs` hops to the two guards.

## Completeness Checks
- [ ] **SIBLING**: Same pattern checked in related files (other dispatchers, gathers, resources or access rows)
- [ ] **LOCK_ORDER**: If a RwLock scope changes, TypeId-sorted acquisition and the settled pairs in `docs/engine/ecs.md` are preserved
- [ ] **TESTS**: A regression test pins this specific fix
