# #7485: TD2-2026-11-28-03: "yaw an actor's front toward (dx, dz)" is spelled twice under opposite front-axis conventions; fc766e09f fixed the walker copy and the furniture-seat copy still says the front is +Z

https://github.com/matiaszanolli/ByroRedux/issues/7485
labels: medium, ai, gameplay, tech-debt, bug, game:oblivion, game:fo3, game:fnv

From the tech-debt audit of 2026-11-28 (`docs/audits/AUDIT_TECH_DEBT_2026-11-28.md`, not committed yet). Audited at a8ee65d44; checked again at b6449ff48 before filing.

- **Severity**: MEDIUM (PLAUSIBLE for the on-screen effect; the code contradiction is verified)
- **Dimension**: 2
- **Location**: home `byroredux/src/systems/script_requests.rs:34-37` (`facing`, "an actor's forward (-Z)"); copy `byroredux/src/systems/sandbox.rs:101-121` (`seat_world_transform`, legacy no-heading arm); tests `sandbox.rs:797-826` assert `rotation * Vec3::Z`
- **Description**: the seat code computes `Quat::from_rotation_y((-seat_local.x).atan2(-seat_local.z))`, which is exactly `facing(seat_local.x, seat_local.z)`: it puts local -Z along the marker's offset, pointing away from the furniture centre. Its doc says the actor "faces from the marker toward the furniture centre" because "the model's forward is `+Z`". fc766e09f states and tests the opposite ("An actor's front is its local -Z ... Turning +Z to the target walks everyone backwards"), moved `step_toward_detailed` onto `facing`, and removed the player body's compensating half turn. `sight.rs:153`, `combat.rs:662` and `head_look.rs:32` also use -Z. The result is written straight to the actor root (`sandbox.rs:216`, `t.rotation = seat.rotation`).
- **Divergent history**: fc766e09f (2026-11-27) fixed one +Z copy; the seat copy and its tests were not touched.
- **Impact**: by the convention now pinned for walkers, Oblivion/FO3/FNV sitters on geometrically derived seats face away from the table. **Not verified live**: the held sit-enter pose may carry its own root yaw that offsets this, and I did not inspect those clips. The heading arm (`from_rotation_y(h)`, Skyrim/FO4) passes the authored angle through and should be checked in the same pass. Route the behaviour check to `/audit-gameplay`.
- **Suggested Fix**: take a live capture of one legacy seat first. Then call `facing(-seat_local.x, -seat_local.z)` if the actor should face the centre (moving `facing` to a neutral home such as `systems/locomotion.rs`), and assert the tests against `Vec3::NEG_Z`. If the sit clip does compensate, say so in the doc and keep a named helper for that case. Separately, `commands/shared.rs:55` repeats `scene::yaw_pitch_from_forward` (`scene.rs:181-184`) for the camera and can call it.
- **Age**: seat expression c5dcad970 (2026-07-12); `facing` 07bd22a6b (2026-10-18). **Effort**: small.

**Checked before filing:** The seat expression and `facing` were re-read at b6449ff48. **Not checked on screen.** Capture a live seat before changing code; the behaviour check belongs to `/audit-gameplay`.

## Completeness Checks
- [ ] **SIBLING**: Same pattern checked in related files
- [ ] **TESTS**: A regression test pins this specific fix
