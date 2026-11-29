# #7482: ECS-2026-11-28-D7-03: A held torch's light entity is orphaned if its holder is despawned

**Labels**: low,ecs,gameplay,inventory,bug

Audit finding **ECS-D7-03** from `docs/audits/AUDIT_ECS_2026-11-28.md`, audited at `a8ee65d44`.

- **Severity**: LOW (latent)
- **Dimension**: 7
- **Location**: `byroredux/src/held_torch.rs` `held_torch_light_system`
- **Status**: NEW (`d3460fa73`; #7399 is the open feature issue). The Dim 5 and Dim 7 agents found it independently.
- **Description**: the light is a bare `world.spawn()` with no `CellRoot` or `Parent`. Its only link is `HeldTorchLight` on the actor, which despawn removes along with the actor. So the module doc's "or the actor is gone" case cannot happen, and nothing outside this file reads the component.
- **Why latent**: no production path was found that puts a torch in a non-player's hand: `HandEquip::Torch` is built only by the player's inventory actions, and `drain_script_weapon_equips` drops non-player requests. The player is not despawned.
- **Impact**: once NPC torches exist, each eviction leaves a permanent light behind.
- **Suggested Fix**: keep the holder on the light entity (or in a resource) and sweep for dead holders. Add a test that despawns the holder.

The rest of Dim 7 is clean as far as it was traced: the other new components are sparse and die with their entity; the one new `EntityId` set (`AmbientPackageRequestsSeen`) is rewritten every ambient pass; the new `EntityId` queue (`PendingNonArmorEquips`) drains each frame and is cleared on live load; no new transient marker was added; the #7317 fix with #7340, #7341 and #7350, and the #7291 fix, look sound.

## Completeness Checks
- [ ] **SIBLING**: Same pattern checked in related files (other dispatchers, gathers, resources or access rows)
- [ ] **TESTS**: A regression test pins this specific fix
