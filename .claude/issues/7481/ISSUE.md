# #7481: ECS-2026-11-28-D5-04: Dialogue-before-gear-reconcile is unpinned, and the Papyrus provider runs before that producer

**Labels**: low,ecs,scripting,test-gap,bug

Audit finding **ECS-D5-04** from `docs/audits/AUDIT_ECS_2026-11-28.md`, audited at `a8ee65d44`.

- **Severity**: LOW
- **Dimension**: 5
- **Location**: `byroredux/src/boot/schedule/late.rs`; `boot/schedule/late/script_hosts.rs`; `crates/scripting/src/papyrus_provider/execute.rs`.
- **Status**: NEW
- **Description**:
  - (a) `npc_dialogue` before `equipment_appearance` rests on call order only. If they were swapped, a spoken line's `EquipmentEventBatch` would be cleared at end of frame before the reconcile saw it, and the gear mesh would stay wrong with no error.
  - (b) `register_script_host_systems`, which holds `papyrus_provider_system`, runs earlier in `late.rs` than dialogue. The provider reads `EquipmentEventBatch`, so equips made by a dialogue result script are cleared without the provider seeing them.
- **Impact**: (a) is a regression hazard. (b) is a miss limited to provider `OnObjectEquipped` handlers; it was not checked whether any shipped adapter depends on it.
- **Suggested Fix**: pin both consumers after dialogue with `run_after` or a `schedule_order` guard. Before moving the provider, check the order chain in `extension_event_adapters_run_before_transient_cleanup`.

## Completeness Checks
- [ ] **SIBLING**: Same pattern checked in related files (other dispatchers, gathers, resources or access rows)
- [ ] **TESTS**: A regression test pins this specific fix
