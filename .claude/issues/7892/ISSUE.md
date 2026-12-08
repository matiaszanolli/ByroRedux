# #7892 — PHYS-2026-12-07-03: `phys.shapes` counts the actor stand-in capsule as authored collision

Labels: low, physics, bug

**Source**: `docs/audits/AUDIT_PHYSICS_2026-12-07.md` · audited at `325a9f05f` · filed against `656a3d804`
**Check at filing**: The files named under Location are unchanged since the audit; the finding was not re-derived at filing.

- **Severity**: LOW
- **Dimension**: Queries & Diagnostics
- **Location**: `byroredux/src/npc_spawn/fallback_physics.rs:108-140` (`install_fallback_actor_collider`); `byroredux/src/memory_report/collision.rs:33`, `:71`
- **Description**: The census prints `authored = CollisionShape rows - SynthesizedCollider rows`. Only the two fallback spawners in `cell_loader/spawn.rs` add the marker. The stand-in capsule given to an actor with no bone collision is also an engine fallback (`FallbackActorCollider`) and is counted as authored. MRS-TEL-004 asks for "authored versus fallback colliders".
- **Evidence**: `install_fallback_actor_collider` inserts `CollisionShape`, `RigidBodyData`, `ActorBoneCollider`, `ActorColliderOwner` and `FallbackActorCollider`, and no `SynthesizedCollider`.
- **Trigger Conditions**: a cell with actors whose skeleton authors no bodies (FO4 and similar).
- **Impact**: The diagnostic overstates authored collision by one per such actor. No runtime effect.
- **Related**: 0def84e78
- **Suggested Fix**: Insert the marker in `install_fallback_actor_collider` and widen the marker's doc, which says "from render geometry".

## Completeness Checks
- [ ] **SIBLING**: Same pattern checked in related files
- [ ] **LOCK_ORDER**: If a RwLock scope changes, TypeId-sorted acquisition is preserved
- [ ] **TESTS**: A regression test (or the repaired gate) pins this specific fix
