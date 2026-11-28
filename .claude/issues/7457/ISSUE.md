# #7457: Live-check the clips #7444 changed but never showed: chair_rightexit, character-creation player clips, spinebreaker devour

https://github.com/matiaszanolli/ByroRedux/issues/7457
Labels: animation, bug, game:fnv, game:fo3, game:oblivion, low, test-gap

Follow-up to #7444. HEAD `c20472e48`. These cases were never looked at in the running engine. None is a confirmed fault.

## Cases
1. **Oblivion `characters\_male\idleanims\chair_rightexit.kf`.** In an offline composition of first rotation keys against the skeleton, a fresh rig faced about 10 degrees off its bind before the #7444 fix and about 100 degrees after it, both at `NonAccum` and at the pelvis. The clip keys about 10 degrees on `NonAccum` and no root rotation. `chair_leftenter` went the other way, from 83 to 7 degrees off.
2. **FO3/FNV character-creation player clips** under `characters\_male\idleanims\`: `cg00playersection00` to `05` and `cg04playerwaking` (in both the FO3 and FNV archives; FO3 is where to look); `specialidle_nvcg01player*` and `specialidle_nvopen_player*` (FNV). Same comparison: 0 degrees off before, 90 after, both at `NonAccum` and at the pelvis. These clips key identity on `NonAccum` themselves, so the new result is what the Gamebryo accumulation model should play. They are player-camera clips; check them on the `--new-game` route.
3. **Dead Money spinebreaker `nvdlc01specialidle_devour.kf`.** It turns the root as it plays. The runtime reset added in `b081d3c02` is covered by a test with a clip of that shape, but the real creature has not been seen playing `devour` and then idling or walking.

These figures were re-run with clips keyed by game, comparing `fa81d4e37` with `c20472e48`. `docs/audits/AUDIT_INCREMENTAL_2026-11-28.md` first reported these cases, but some of its totals merged same-named FO3 and FNV clips.

## How to check
Read bone transforms with `byro-dbg` (`skin <mesh>`, `inspect <bone entity>`) and compare the hip or shoulder axis with the actor's facing, as in #7444. How to make each clip play on demand has not been worked out. The `--kf` viewer applies the skeleton setup since `b081d3c02`.

## Acceptance Criteria
- [ ] `chair_rightexit` seen live: either correct, or a fault filed with the reading
- [ ] The character-creation clips the engine actually plays are seen live
- [ ] The spinebreaker faces correctly when idling and walking after `devour`
- [ ] Any clip that cannot be made to play is recorded as such, with the reason
