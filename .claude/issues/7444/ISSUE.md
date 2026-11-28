FO3 and FNV characters can stand about 90 degrees sideways from the way they face. Which way a body stands depends on which animation clips it has played before. Found while checking pose handling for the movement PRD (#7436).

## Observed (live, HEAD `fa81d4e37`, 2026-11-28)

Release engine, hidden display, bone transforms read with `byro-dbg` (`skin <mesh>`, `inspect <bone entity>`). "Facing off by" compares the body's hip or shoulder axis with the actor's placement forward (local -Z), read back to back.

| Game, cell | Actor | `Bip01` local turn | Facing off by |
|---|---|---|---|
| FNV, `GSProspectorSaloonInterior` | settler, idle | 90 (bind pose) | about 90 |
| FNV, same | player third-person body, never sneak-walked | 90 | about 90 |
| FNV, same | Sunny Smiles, after walking | identity | 0 to 2 |
| FNV, same | player after one sneak-walk, idle | identity | 1 (stays fixed) |
| FO3, `MegatonMoriartysSaloon` | player body, never walked | 90 | about 90 |
| FO3, same | player body after one walk | identity | 1 |
| FO3, same | Gob, Colin Moriarty, Nova | identity | 1 to 2 |
| Oblivion, `BravilCastlePrivateQuartersNorthWing` | six NPCs and the player | identity | 8 to 9 (30 for one guard in another clip, not investigated) |

On FNV the male player body also walked sideways. Third-person screenshots of the FNV player, idle on the same clip before and after one sneak-walk, show the body in profile and then from behind. A male FNV NPC walking was not measured.

Height was correct in every reading: `Bip01` translation was at the origin.

## Reproduce (FNV)
1. Boot the Prospector Saloon with `--player`, then `player.view third`: the camera sees the player's side.
2. `input.press sneak`, `input.hold forward 400`, wait, `input.press sneak`: the camera now sees the player's back.

## Why (reading of the clips and the runtime)

The `Bip01` / `Bip01 NonAccum` pair must carry exactly one quarter turn. The skeleton's bind pose has it on `Bip01`. The runtime writes only the channels a clip has (`byroredux/src/systems/animation.rs`), so a bone a clip does not key keeps what an earlier clip left.

Root tracks of the clips the engine plays, as `import_kf` returns them:

| Clip | `Bip01` | `Bip01 NonAccum` |
|---|---|---|
| FO3 / FNV `mtidle.kf` | no channel | rotation 90 |
| FO3 `male/mtforward.kf`, both `female/mtforward.kf`, `sneakmtforward.kf` | rotation identity | rotation 90 |
| FNV `male/mtforward.kf` | translation only | translation only |
| FO3 / FNV `sneakmtidle.kf` | no channel | rotation 90 |
| Oblivion `idle.kf` | rotation identity | rotation about 81 |

So idle on a fresh FO3 or FNV rig applies the bind turn and the clip's turn. What left `Bip01`'s translation at the origin on never-walked actors has not been traced. Whether the missing `Bip01` channel on `mtidle.kf` is authored or lost at import (compare #3316) is still to be checked.

## Acceptance Criteria
- [ ] The cause is established from the clip bytes: whether `mtidle.kf` authors anything for `Bip01` that import drops
- [ ] A KF rig's facing does not depend on which clips it played before, pinned by a test that plays clips in more than one order
- [ ] A fresh FO3 and a fresh FNV actor idling faces its placement forward (live check)
- [ ] An FNV male walking faces its direction of travel (live check, NPC and player body)
- [ ] Oblivion humanoids are unchanged (live check)
- [ ] Root height is unchanged: no floating or sunk actors, including crouch and seated poses

The movement baseline of #7436 should be taken after this is fixed.
