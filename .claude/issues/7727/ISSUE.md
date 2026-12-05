# #7727: VATS playback keeps firing at a target that died earlier in the sequence

Labels: bug, medium, gameplay, combat, game:fnv, game:fo3

When a target dies partway through a VATS sequence, the attacks still queued on it keep playing: the player fires at the corpse. This is VATS playback, `docs/prd/vats.md` §5 (VATS-PLAY-001/002); the playback work is #6647. Found at `acba5f6a4` while checking #7725 live.

## What happens

`vats_playback_system` (`byroredux/src/systems/vats.rs`) lands every queued attack whatever has become of its target:

- Each attack still rolls to hit (`:1241`), plays the weapon's attack animation and takes its full slot of playback time.
- `apply_attack` then refuses the damage ("A target the sequence already killed ... takes no further shot", `:1046`), so the corpse takes no hit.
- The camera path is still picked for the attack. The context says *Is Success* for a rolled hit and *Is Fatal* false, so a rolled hit on a corpse plays a "non-fatal hit" camera.
- The AP for every queued attack was charged at confirm (`vats_confirm`, `:940`) and is not given back.

## Live (FNV, Prospector Saloon, 10mm, headless)

24 torso shots queued on one dog. It died on attack 21; attacks 22-24 then played at the corpse. In one run they picked `MissLeftNormal`, then `DefaultHitLeftReverse` (under `DefaultHitNonFatal`, from a rolled hit that did no damage), then `MissLeftNormal`.

## Not sourced

What the original game does is not established. No local GECK, Creation Kit or UESP page consulted describes it. The options are to drop the remaining attacks on a dead target, end the sequence early, move on to the next living target, and to refund or keep their AP. Each needs a documented source or a vanilla capture, for example: in FNV, queue more shots on a weak target than it takes to kill it, and record what plays after the kill and what AP remains.

The `Player Kill AP Reward` perk hook (GECK *Entry Point*: "Run when VATS finishes if the player killed at least one enemy") is unaffected: it runs when the sequence ends.

## Completeness Checks
- [ ] **SIBLING**: a target that leaves the world mid-sequence (cell change, disable) follows the same rule as a dead one
- [ ] **TESTS**: a playback test where the target dies before the last queued attack, pinning the chosen rule (attacks played, camera, AP)
