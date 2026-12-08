# #7906 — SAVE-2026-12-07-D5-03: The removed-mod item sweep does not reach parked inventories

Labels: low, save-load, inventory, bug

**Source**: `docs/audits/AUDIT_SAVE_2026-12-07.md` · audited at `325a9f05f` · filed against `656a3d804`
**Check at filing**: The files named under Location are unchanged since the audit; the finding was not re-derived at filing.

- **Severity**: LOW
- **Dimension**: 5 - Live load-apply
- **Location**: `byroredux/src/save_io/live_load.rs:1263-1291` (`sweep_absent_inventory_stacks`); `byroredux/src/cell_loader/reference_state.rs::load_parked`
- **Data-Loss Class**: reference-break
- **Description**: The sweep walks live `Inventory` components only. A parked row (`PersistentReferenceStates`, or one built by `park_unresolved_snapshot_rows`) for a non-resident actor or container keeps its `StoredStack`s with `base_form_id` 0 and `count > 0`.
- **Evidence**: `StoredStack.base_form_id` goes through the stable-FormID adapter, so a removed plugin's item decodes as 0. The sweep queries `world.query_mut::<Inventory>()` and nothing else. Resident rows are covered because `restore_resident` runs before the sweep; a row consumed by a later respawn is not.
- **Impact**: When that cell loads, the container or actor gets nameless stacks with base form 0, and they are saved again. LMC-SAV-002 says absent items are removed and listed.
- **Related**: #6676
- **Suggested Fix**: Drop base-form-0 stacks (releasing their instances) from parked rows in the same load step, and count them in the report.

## Completeness Checks
- [ ] **SIBLING**: Same pattern checked in related files
- [ ] **LOCK_ORDER**: If a RwLock scope changes, TypeId-sorted acquisition is preserved
- [ ] **TESTS**: A regression test (or the repaired gate) pins this specific fix
