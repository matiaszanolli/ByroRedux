# VATS camera selection: most authored camera paths are unreachable (multiple head siblings, null GetDistance, unmodelled VATS area functions)

Labels: bug, medium, gameplay, combat, game:fnv, game:fo3

VATS camera path selection cannot reach most authored camera paths on FNV, and mis-answers some path conditions on FNV and FO3. On FNV, conditions such as *Is Fatal* therefore have no visible effect. This is VATS-PLAY-004 (`docs/prd/vats.md`); the playback work is #6647. Found at `885151a5f`.

Counts below are from the base `FalloutNV.esm` and `Fallout3.esm` only, with no DLC.

## 1. FNV: the main camera tree is never reached

`FalloutNV.esm` has 27 top-level `CPTH` records, and **three** of them name no previous sibling (`ANAM` previous = 0): `000534AD` PlayerDeath, `0011E670` QuickSimpleKillRight04COPY0000 and `0011E676` QuickSideCamRightCOPY0000.

`ordered()` (`byroredux/src/systems/vats_camera.rs:17`) takes all three as heads and pops them off a stack sorted by form id, so the chains are walked in the order `0011E676`, `0011E670`, `000534AD`.

The fifth path of the first chain, `000A35BC` DefaultFataLeft02, has no conditions (nor does its only child, `000A35BE`). It always passes, so **only the first five top-level paths can ever be picked**. The second stray chain and all 18 paths of the main tree are unreachable, including all 13 paths with an *Is Fatal* condition.

Three nested levels also have two heads each (MeleeActionCamsFromSideKC, MiscDeathsKC, DocuCamSet01KC). `Fallout3.esm` has no level with more than one head.

## 2. FO3 and FNV: `GetDistance` with no reference answers `f32::MAX`

Every camera path that uses `GetDistance` gives it a null parameter (FNV 10 of 10 paths, FO3 6 of 6). `get_distance` (`crates/scripting/src/condition/eval/reference.rs:11`) answers `f32::MAX` when the parameter resolves to nothing, so every "at least" test passes and every "at most" test fails.

In FNV, `00076827` LongShots (distance >= 2048), the first child of DefaultHits, passes at any range. It has no shots of its own, so when none of its children match, the attack gets the first-person fallback with the world frozen.

## 3. FO3 and FNV: the VATS area and visibility functions are unmodelled

`GetVATS{Right,Left,Back,Front}AreaFree` (518-521) and `GetVATS{Right,Left,Back,Front}TargetVisible` (525-528) evaluate to 0 as unknown functions. FNV uses them in 205 conditions on 177 of 418 paths, FO3 in 131 conditions on 113 of 307. A test such as `visible >= N` always fails and `visible < N` always passes, so these paths are picked or skipped regardless of what is around the actors. (`GetScriptVariable`, 53, is also unmodelled and appears once in FNV.)

## What a live run showed (FNV, Prospector Saloon, 10mm)

| Build | Camera picked |
|---|---|
| `885151a5f` | `0011E66B` for every landing: miss, hit and fatal hit alike |
| Temporary: main tree walked first | hits landed on `00076827` or its child `00062D66`, both with no shots |
| Temporary: main tree first, and a null `GetDistance` answering 0 | fatal hit `000290C0` (under DefaultHitFatal), non-fatal hits `000910A7` (under DefaultHitNonFatal) |

The two temporary changes were throwaway probes, **not proposed rules**. They show that these two problems are what hid the *Is Fatal* branch in this scene. They were not committed. Point 3 was still in effect during the third run, so those two picks are not necessarily what the original game would choose.

## Not sourced yet

Each fix needs a rule from a documented source or a vanilla capture:

- **Head order.** The GECK *Camera Paths* page says the hierarchy matters ("the first, deepest path whose conditions are met") and that paths are arranged with Move Up and Move Down. It does not say how several sibling chains with no predecessor merge.
- **Null `GetDistance`.** Distance to the VATS target is a plausible reading, but I found no source for it.
- **Area and visibility functions.** Their local GECK wiki pages are empty stubs, so only the names (xEdit `wbDefinitionsFNV.pas`) are known.

## Completeness checks

- [ ] **SIBLING**: the nested multi-head levels follow the same ordering rule as the top level
- [ ] **TESTS**: a selector test with several heads in one level, and an installed-data test that the *Is Fatal* branch is reachable on FNV and FO3

