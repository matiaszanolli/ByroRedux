# #7815 — PHYS-2026-12-07-01: NPC shields keep their Dynamic `bhk` body, so the shield is left behind where the actor first stood

Labels: high, physics, game:skyrim, game:oblivion, bug

**Source**: `docs/audits/AUDIT_PHYSICS_2026-12-07.md` · audited at `325a9f05f` · filed against `656a3d804`
**Check at filing**: `d20818e7c` touched a cited file. The cited code was re-checked and the reported condition is still present; line numbers may have shifted.

- **Severity**: HIGH
- **Dimension**: Character & NPC Controller (actor collision)
- **Location**: `byroredux/src/npc_spawn/resumable/mod.rs:503`, `:656-674` (`parent_equipment_part` / `parent_part`); `byroredux/src/npc_spawn/loot_appearance.rs:963`, `:1269-1276`; `byroredux/src/scene/nif_loader.rs:1448-1458`
- **Description**: A shield's worn model is also a world object and carries a Dynamic `bhkRigidBody` on its NIF root node. The NPC equipment load inserts `CollisionShape` + `RigidBodyData` on that node, which is the part root, and parents it to the actor. Nothing removes or keyframes it: `keyframe_live_ragdoll_bones` walks the skeleton map only. The player's two attach paths do strip it (`player_body.rs:396-397`, `loot_appearance.rs:1270-1275`). The next physics tick registers a free Dynamic body, and `pull_dynamic` then rewrites the part root's local `Transform` every frame so that its world pose equals the body's. The body does not follow the actor.
- **Evidence**:
  - Through `import_nif_scene`, root-node Dynamic bodies appear on **23** Skyrim SE `ARMA` models (Iron, Steel, Hide, Imperial, Stormcloak, Daedric, Ebony and other shields, plus one creature prop) and **29** Oblivion `ARMO` worn models (shields), mass 2 to 85. All 23 Skyrim meshes are unskinned children of that node.
  - FNV has one (`dlc04confederatehatgo.nif`); FO3 has none.
  - Skyrim.esm: 426 `NPC_` records have a default outfit that can resolve to a shield (leveled lists included), and 449 carry one in inventory. These are record counts, not equipped actors.
  - Probe: the imported `iron\shield.nif` and `imperialshield.nif` bodies, attached to an actor as `parent_equipment_part` does and driven by the real `physics_sync_system`. The actor walked 500 BU in 5 s; the shield stayed at `(0, 0, 0)`.
- **Trigger Conditions**: Oblivion or Skyrim, any cell with an NPC wearing a shield (guards, soldiers, bandits). Mid-life equips and appearance restores take the same path.
- **Impact**: The shield mesh stays at the actor's first position while the actor walks away. A loose body of up to 85 mass sits there, collides with the player and props, falls once something wakes it, and is a buoyancy target.
- **Related**: #2866 (parent-relative write-back, which is why the part is held at its world pose), #7398 (hand equipment). Separate gap for `/audit-nifal` or `/audit-gameplay`: these meshes author a `Prn` attach bone, and no code reads it, so with the body removed the shield would sit at the actor root instead of on the arm.
- **Suggested Fix**: Strip `CollisionShape` / `RigidBodyData` from every equipment and body-part subtree in one shared helper used by all attach paths, replacing the two player-only copies. The skeleton attach must stay exempt. Pin it with a test that attaches a part carrying a Dynamic body to a non-player actor.

## Completeness Checks
- [ ] **SIBLING**: Same pattern checked in related files
- [ ] **LOCK_ORDER**: If a RwLock scope changes, TypeId-sorted acquisition is preserved
- [ ] **TESTS**: A regression test (or the repaired gate) pins this specific fix
