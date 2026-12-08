# #7946: Oblivion: the beast-race ragdoll comes apart on falls of about 4 m or more

Labels: medium, physics, game:oblivion, bug

- **Severity**: MEDIUM
- **Location**: `crates/physics/src/ragdoll.rs` (`build_ragdoll`, thin-body inertia floor); `crates/physics/src/world/recovery.rs` (articulation detach)
- **Asset**: `meshes\characters\_male\skeletonbeast.nif` (22 bodies, 21 joints), the Khajiit / Argonian rig
- **Measured at**: `52211ce66`

## Description
Dropped onto a flat floor from more than a short height, the Oblivion beast ragdoll hits the angular velocity cap and then loses its articulation: all 21 joints are removed, leaving loose bodies.

#7936 fixed the short drop only. #7943 (authored inertia) does not change this: the authored Havok tensor of the thin tail bodies is as small as the shape-derived one.

## Evidence
Bind pose, 16 headings per height, 600 physics steps. "Floor depth" is how far below the actor's origin the floor is placed, in game units (about 70 per metre).

| Floor depth | Runs that hit the velocity clamp | Runs that lost every joint |
|---|---|---|
| 70 | 0 / 16 | 0 / 16 |
| 150 | 16 / 16 | 0 / 16 |
| 300 | 16 / 16 | 5 / 16 |
| 600 | 16 / 16 | 16 / 16 |
| 1200 | 16 / 16 | 15 / 16 |

In the runs that came apart, the first bodies to reach the cap were tail segments only (`Bip01 Tail01`, `03`, `05`, `07`).

**Reproduce**: in `byroredux/src/ragdoll_installed_tests.rs`, run the `drop_on_floor` helper on this skeleton at the depths above, step 600 times, and count the joints still present in `multibody_joints`. The existing `oblivion_beast_ragdoll_lands_without_spinning_its_thin_bodies` test covers depth 70 only.

## Impact
A dead Khajiit or Argonian that falls about 4 m or more can come apart. This is from the GPU-free harness; it has not been seen in a running engine.

## Suggested Fix
Not known yet. Start with the tail chain at impact: capsule radius, joint limits, and whether the thin-body floor (`THIN_BODY_*`) is enough at higher impact speeds.

## Completeness Checks
- [ ] **SIBLING**: Other tailed or thin-chain rigs checked at the same depths
- [ ] **TESTS**: The installed-data beast test covers the higher drops, including the joint count
