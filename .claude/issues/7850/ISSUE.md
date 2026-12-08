# #7850 — PHYS-2026-12-07-02: A ragdoll bone's `WaterContact` stays wet for good after the actor stands up

Labels: medium, physics, water, bug

**Source**: `docs/audits/AUDIT_PHYSICS_2026-12-07.md` · audited at `325a9f05f` · filed against `656a3d804`
**Check at filing**: The files named under Location are unchanged since the audit; the finding was not re-derived at filing.

- **Severity**: MEDIUM
- **Dimension**: Water / Buoyancy
- **Location**: `byroredux/src/systems/revive.rs:59` (`stand_up`); `crates/physics/src/water.rs:703` (`clear_stale_water_contacts`) and the target collection in `apply_buoyancy_with_scratch`; consumer `byroredux/src/systems/water.rs:427` (`make_water_interaction_system`)
- **Description**: The buoyancy scan writes `WaterContact` only for Dynamic rows and for bones listed in a `Ragdoll`. `stand_up` removes the `Ragdoll` and restores keyframed rows, so the bones leave both sets with their last contact in place. Nothing else writes or removes it. A scripted `SetMotionType` from Dynamic to Keyframed or Static on a wet body leaves the same state.
- **Evidence**: Probe with the real `build_ragdoll`, `physics_sync_system` and `remove_ragdoll`: contact `submerged_fraction = 0.495`, waterline `(0,0,0)` while down in water; the same values 10 s after standing up and moving 2000 BU out of the water. The interaction system emits a `RippleEvent` for every contact with a fraction above 0 and below 0.98.
- **Trigger Conditions**: an actor that is knocked down (`PushActorAway`), revived or recovers from essential bleedout in water.
- **Impact**: A ripple event every frame on that water plane, so `water_audio_system` replays the ripple sound on its cooldown at the spot where the actor fell, until the cell unloads. Ripples are chosen strongest-first per surface, so it can also mask a real one. `water.contacts` reports the bone as wet.
- **Related**: #3492, #1531, #7279
- **Suggested Fix**: Reset the contacts of the freed bones in `stand_up` (and on a motion-type change away from Dynamic), or have the scan clear any wet contact whose entity is no longer a target and is not the player.

## Completeness Checks
- [ ] **SIBLING**: Same pattern checked in related files
- [ ] **LOCK_ORDER**: If a RwLock scope changes, TypeId-sorted acquisition is preserved
- [ ] **TESTS**: A regression test (or the repaired gate) pins this specific fix
