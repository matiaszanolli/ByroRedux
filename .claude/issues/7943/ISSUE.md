# FO3/FNV: the human ragdoll's neck is spun past the angular velocity cap for one step on a flat-floor drop

Issue #7943 — labels: low, physics, bug, game:fo3, game:fnv

**Severity**: low
**Location**: `crates/physics/src/ragdoll.rs` (`build_ragdoll`), `crates/physics/src/world/recovery.rs` (`clamp_explosive_velocities`)

## Description
Dropping the FO3 or FNV human ragdoll (`meshes\characters\_male\skeleton.nif`, 18 bodies) on a flat floor can drive `Bip01 Neck1` past the 100 rad/s angular sanity cap, so the engine clamps it.

## Evidence
Measured headless at `dff233820`, both games, 16 headings 22.5° apart, 600 physics steps each. Bind pose; static cuboid floor with half extents (1000, 10, 1000) centred 70 BU below the actor origin.

| | FO3 | FNV |
|---|---|---|
| Headings that clamp | 1 of 16 (heading 0) | 1 of 16 (heading 0) |
| Body | `Bip01 Neck1` | `Bip01 Neck1` |
| When | step 49, one step only | step 49, one step only |
| `velocity_clamps_total` | 1 | 1 |
| Recovery events / parked / detaches | 0 / 0 / 0 | 0 / 0 / 0 |
| Joints live at the end | 17/17 | 17/17 |
| Max angular speed at the end | 0.0 | 0.0 |

The thin-body inertia rule from #7936 makes no difference: the same result with it disabled.

An earlier probe, which composed a corpse's authored rotation with the heading, saw 2 of 16, so the rate depends on the starting orientation. That run did not record bone names.

## Impact
In these drops, none visible in the numbers: the rig stays joined and comes to rest. From reading `clamp_explosive_velocities` (not observed here): offences are counted for the life of the body, so a second spike on the same neck, for example when the corpse is pushed later, would park it, and a third would detach the articulation.

The existing FO3 bind-pose gates (`byroredux/src/ragdoll_installed_tests.rs`) assert finite and bounded poses only, so they cannot see a clamp.

## Not established
- The cause. Nobody has looked at which contact or joint limit produces the spike at step 49.
- Whether it happens in a running engine or from an authored `XRGD` pose.

## Suggested Fix
Find what acts on the neck at step 49 before changing any constant. To reproduce, adapt `oblivion_beast_ragdoll_lands_without_spinning_its_thin_bodies` to the Fallout skeleton with 16 headings, and assert `velocity_clamps_total() == 0`.

## Completeness Checks
- [ ] **SIBLING**: Check the neck on other humanoid rigs (Skyrim, FO4, creatures)
- [ ] **TESTS**: A regression test pins this specific fix
