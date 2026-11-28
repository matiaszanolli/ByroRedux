# #7455: KF import drops a NiTransformInterpolator's stored pose for components its data does not key

https://github.com/matiaszanolli/ByroRedux/issues/7455
Labels: animation, bug, game:fnv, game:fo3, game:oblivion, medium, nif, nifal

Follow-up to #7444. HEAD `c20472e48`.

## Description
`extract_transform_channel_at` (`crates/nif/src/anim/transform.rs`) falls back to a `NiTransformInterpolator`'s stored transform only when the interpolator has no `NiTransformData` at all (#3316). When the data exists but keys no rotation, translation or scale, that component comes out empty and the bone keeps whatever it held before: the bind pose on a fresh rig, or an earlier clip's value afterwards.

#7444 handled one case: `take_posed_rotation` gives the `NonAccum` child its stored rotation.

## Evidence
- Gamebryo 2.3 `NiTransformInterpolator` starts from its stored transform and overwrites only the components its data has keys for (`Update`); `GetChannelPosed` reports a component without keys as posed when the stored value is valid.
- Measured on `.kf` files in the FNV and FO3 base and DLC mesh archives and the Oblivion base and Shivering Isles mesh archives. HEAD's `import_kf` was compared with a scratch variant that fills each unkeyed rotation or translation from the stored transform. "Differ" compares the added value with that node's bind pose in the nearest `skeleton.nif` (more than 5 degrees, or more than 1 unit). Counts are channels, with each file counted once per game.

| Component | Game | Differ from bind | Files |
|---|---|---|---|
| rotation | FNV | 477 | 154 |
| rotation | FO3 | 230 | 100 |
| rotation | Oblivion | 165 | 24 |
| translation | FNV | 426 | 219 |
| translation | FO3 | 225 | 148 |
| translation | Oblivion | 322 | 59 |

- Rotation examples: spine, neck and clavicle bones in FO3/FNV; finger and `weapon` nodes in humanoid clips (`2hrattack7.kf`, about 90 degrees); finger bones in Oblivion's `mehrunesdagon` clips (102 degrees).
- Translation examples: pauldron and `weapon` nodes in FO3/FNV; `Bip01` in Oblivion's `landdreugh` clips.

## Limits of the measurement
- Bind pose is only a stand-in for what the bone holds today.
- First keys only. Scale and B-spline interpolators were not measured. `NonAccum` nodes and first-person paths were excluded. Channels whose node matched no skeleton are not counted.
- No live check: which of these differences are visible is not established.

## Suggested Fix
Apply the per-component fallback in `extract_transform_channel_at`, reusing `constant_transform_channel` (it already skips invalid values), and fold `take_posed_rotation` into it. The same function serves embedded animations and sequences built into placed models, so measure those too. Check the accumulation root separately: a newly filled root rotation or translation meets `drop_unchanging_root_rotation` and the runtime's root-motion split.

## Completeness Checks
- [ ] **SIBLING**: Scale, B-spline, embedded and placed-model paths checked
- [ ] **CANONICAL-BOUNDARY**: The rule stays at the NIF import boundary
- [ ] **TESTS**: A regression test covers data that keys only some components
- [ ] The #7444 facing results still hold
- [ ] Live check of at least one affected clip per game
