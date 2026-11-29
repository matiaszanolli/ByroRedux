# #7480: ECS-2026-11-28-D5-03: The extension custom-event row declares only `ExtensionHostSlot`

**Labels**: low,ecs,concurrency,bug

Audit finding **ECS-D5-03** from `docs/audits/AUDIT_ECS_2026-11-28.md`, audited at `a8ee65d44`.

- **Severity**: LOW
- **Dimension**: 5
- **Location**: `boot/schedule/late/extension_events.rs`; `byroredux/src/extensions/systems.rs` `extension_custom_event_dispatch_system`.
- **Status**: NEW. The `queue_vm_mod_event` write came with `d3f878293`.
- **Description**: the body also writes `VmModEventInbox` and `PapyrusModEventRuntime`, and `capture_spatial_snapshot` (`extensions/capture.rs`) reads many storages and resources, among them transforms, form identity, names, actor values, equipment, inventory and faction ranks. None is declared, and no scan covers the row.
- **Suggested Fix**: declare them and add a scan that follows those three hops.

## Completeness Checks
- [ ] **SIBLING**: Same pattern checked in related files (other dispatchers, gathers, resources or access rows)
- [ ] **LOCK_ORDER**: If a RwLock scope changes, TypeId-sorted acquisition and the settled pairs in `docs/engine/ecs.md` are preserved
- [ ] **TESTS**: A regression test pins this specific fix
