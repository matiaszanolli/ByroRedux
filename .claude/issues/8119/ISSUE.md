# #8119 — ECS-2026-12-26-D5-01: The death-item rows do not declare the `Globals` read

https://github.com/matiaszanolli/ByroRedux/issues/8119
Labels: low,ecs,concurrency,bug

Found by the ECS audit of 2026-12-26 at c80175595, by reading the code; not reproduced at runtime.

- **Severity**: LOW
- **Dimension**: Declared access
- **Location**: `byroredux/src/combat/death.rs:103-116`; rows in `boot/schedule/late/scripted_combat.rs` and `boot/schedule/update/player_animation/combat_damage.rs`
- **Status**: NEW
- **Description**: `add_to_corpse` reaches `try_resource::<Globals>` through `globals::live_value`, inside a closure. Neither row names `Globals`, and the scans cannot see the hop.
- **Impact**: `sys.accesses` under-reports. Both rows are exclusive, so there is no runtime hazard.
- **Suggested Fix**: Add the read to both rows and a scan hop for `live_value`.

## Completeness Checks
- [ ] **SIBLING**: Same pattern checked in related sites
- [ ] **TESTS**: A regression test pins this specific fix
