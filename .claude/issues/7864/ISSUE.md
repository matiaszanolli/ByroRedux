# #7864 — AI-2026-12-07-D4-02: A flight that ends in its starting frame leaves the actor with no behavior

Labels: low, ai, gameplay, bug

**Source**: `docs/audits/AUDIT_AI_2026-12-07.md` · audited at `325a9f05f` · filed against `656a3d804`
**Check at filing**: The files named under Location are unchanged since the audit; the finding was not re-derived at filing.

- **Severity**: LOW
- **Dimension**: 4 (perception, hostility, combat)
- **Location**: `byroredux/src/systems/flee.rs:173` (`begin_flight_as`)
- **Trigger**: `ForceFlee <cell>,<marker>` on an actor already within 64 units of the marker. In the vanilla masters examined, the marker form is used by New Vegas `NellisLindsayRef` (INFO `0010518C`, `0016028B`).
- **Description**: `begin_flight_as` calls `clear_ambient_behavior`, which removes the procedure components but leaves `AmbientPackageRuntime::active_package_form_id` set. `run_flights` can end the flight and remove `AiSuspended` in the same `flee_system` call. The next ambient pass then sees an unchanged winner and installs nothing.
- **Evidence**: `suspend_ambient_behavior_for_combat` (`npc_spawn/ai_package.rs:1014`) is the teardown that resets the runtime, and the flight does not use it. Flights that last past one ambient pass are safe, because that pass sees `AiSuspended` and resets the runtime itself.
- **Impact**: The actor stands idle until a different package wins.
- **Related**: #7704, #7705.
- **Suggested Fix**: Tear down through `suspend_ambient_behavior_for_combat` in `begin_flight_as`.

## Completeness Checks
- [ ] **SIBLING**: Same pattern checked in related files
- [ ] **LOCK_ORDER**: If a RwLock scope changes, TypeId-sorted acquisition is preserved
- [ ] **TESTS**: A regression test (or the repaired gate) pins this specific fix
