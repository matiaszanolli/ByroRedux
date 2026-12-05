# #7768: XYZ-Euler animation keys are imported inverted (regression from #2434)

**State**: OPEN
**Labels**: bug, animation, high, legacy-compat, nif, game:fnv, game:fo3, game:fo4, game:skyrim, game:oblivion

## Problem
`convert_xyz_euler_keys` (`crates/nif/src/anim/keys.rs`) imports XYZ-Euler rotation keys (`NiTransformData`, rotation type 4) as the **inverse** of the rotation the file authors. Every animation that uses this key type, in every game, can turn bones the wrong way. Introduced by #2434.

## Evidence
`clutter\banners\genericbannerred01.nif` (Skyrim SE): a cloth bone's node matrix is exactly a counter-clockwise `Rz(-178.99°)`, and its XYZ key is z = -3.12398 rad (-178.99°). The importer negates it.

Across each mesh archive, for every channel whose node rest rotation is 10–170° (so a rotation can be told from its inverse), the first imported key against the node's rest rotation:

| Archive | Quaternion keys: equals rest / inverse | XYZ-Euler keys: equals inverse / rest |
|---|---|---|
| Skyrim SE `Meshes0` | 557 / 0 | 3107 / 122 |
| Fallout: New Vegas | 220 / 0 | 6523 / 103 |
| Oblivion | 109 / 0 | 420 / 68 |
| Fallout 4 | 1312 / 0 | 2574 / 0 |

The remainder match neither, as clips that do not start at rest should. Multi-axis poses invert exactly as often (FNV 3941 of 4102), so the composition order is fixed too: the file means `Rz(z)·Ry(y)·Rx(x)`, counter-clockwise, in Z-up.

## Cause
#2434 reasoned from Gamebryo's clockwise matrix helpers and routed Euler keys through `euler_zup_to_quat_yup`, the REFR placement convention. Its tests compare against that same helper, and the asset check the issue asked for was not run. REFR and XCLL angles are a different input and are not affected.

## Completeness checks
- [ ] Sign- and order-discriminating unit test
- [ ] A real-asset pin (first key equals node rest), listed in `.github/real-data-pins.txt`
- [ ] REFR / XCLL conversion unchanged

