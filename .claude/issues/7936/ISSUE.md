# #7936: Oblivion: the DeadKhajiitBandit corpse in vilverin02 hits solver-explosion recovery on load

Loading the Oblivion interior `vilverin02` sends one actor, `DeadKhajiitBandit` (base `0006BFA4`), into the solver-explosion recovery within about a second.

- **Severity**: MEDIUM
- **Location**: ragdoll of `meshes\characters\_male\skeletonbeast.nif` (22 bodies); reported by `crates/physics/src/world/recovery.rs`

## Evidence
One headless debug-build run at `d2a248a7f` (`--esm Oblivion.esm --cell vilverin02` with the vanilla archives). 33 of the 34 recovery lines name this actor (root entity 46); the other names an unlabelled body. 25 are warnings and 9 are errors:

```
parked [actor 46 bone bip01 tail01 | tail03 | tail05 | tail07] after repeated solver-explosion velocities (#5161)
detached [actor 46 bone bip01 tail03]'s articulation after 3 solver-explosion bursts (#5246)
parked [actor 46 bone bip01 r hand | l foot | head | sideweapon] after repeated solver-explosion velocities (#5161)
```

The first clamps are on the tail bones, then the root (`bip01 nonaccum`) and the rest of the body.

It is a directly placed actor, so it is not something #7811 started spawning.

## Impact
The corpse is left parked mid-solve with part of its tail articulation detached. The final pose was not inspected visually.

## Not checked
- Whether other Khajiit or Argonian corpses, or live beast-race actors on death, do the same.
- Whether this reference carries an `XRGD` pose. `parks_authored_pose`'s doc in `byroredux/src/ragdoll_pose.rs` says Oblivion's humanoid rig is not a verified body set, so a posed corpse there falls back to the collapse.
- The cause. The tail chain going first is a lead only.

Related: #5753 (selected the beast skeleton for Argonians and Khajiit).

## Completeness Checks
- [ ] **SIBLING**: Checked the other beast-race corpses
- [ ] **TESTS**: A regression test pins this specific fix
