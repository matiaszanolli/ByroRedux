# #7456: A KF clip with no NonAccum channel keeps the previous clip's turn under a reset root

https://github.com/matiaszanolli/ByroRedux/issues/7456
Labels: animation, bug, game:fnv, game:fo3, low

Follow-up to #7444. HEAD `c20472e48`.

## Description
#7444 rests a settled accumulation root at identity when no playing clip keys a turn for it. The body's quarter turn lives on `Bip01 NonAccum`, which has no such rule: a clip with no `NonAccum` channel leaves that bone as the previous clip had it. If the previous clip left it far from its rest turn, the partial clip plays with that turn. The root is reset to identity, so nothing makes up the difference.

## Evidence
- FO3/FNV humanoid `.kf` clips under `_male` with an accumulation root and no `NonAccum` channel (first-person paths excluded): 11 of 2086 files in FNV and 5 of 1664 in FO3, counting base and DLC archives. They include `2haholster`, `2hhholster`, `pa2haholster`, and in FNV `2hrreloadz` and `2hrattackleftisup`.
- In the same set, 202 FNV and 172 FO3 files have a first `NonAccum` key more than 45 degrees from the settled rest. Only first keys were compared, and many of these are probably intended turned stances, so this is not a count of bad pairs.
- The behaviour follows from `animation_system` writing only the channels a clip has. This sequence has not been reproduced in a test or live.

## Impact
Latent as far as checked: `holster_weapon` (`byroredux/src/combat.rs`) only clears a marker and plays no clip, and a search of `byroredux/src` and `crates/scripting/src` found nothing else that names these clips. They could be played by the `--kf` viewer, by a script's `PlayIdle` if an IDLE record points at one (not checked), or by future weapon animation.

## Not established
How the original supplies `NonAccum` while one of these clips plays. If they are meant to be layered over a base sequence, the fix belongs in layering, not in a `NonAccum` reset. Check that first.

## Suggested Fix
Establish how the original layers these clips, then either play them over a base clip or give `NonAccum` a rest value on settled rigs.

## Completeness Checks
- [ ] The original layering behaviour is established from a cited source
- [ ] **SIBLING**: Other bones a partial clip leaves unset are considered
- [ ] **TESTS**: A test plays a clip that turns `NonAccum` away from rest, then a partial clip
