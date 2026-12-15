# #7713 — Natural movement: verify remaining original-game and animation-format gaps

Labels: animation
State: OPEN

Phase 0 of Natural Character Movement (#7436) records the evidence available in the checked-in census. This issue tracks the original-game and format checks that remain before the dependent phases can make compatibility claims. Use shipped asset data, published format documentation, or documented original-game observation. Record any result that remains a declared gap.

## Behaviour graphs and animation data

- [ ] V6, V7, V9 — trace graph variants for stairs/slopes, Fallout 4 vault state entry, and Fallout 4 backing/strafe selection.

- [ ] V8 — compare climbing-idle hand/root paths across different obstacle anchors.

- [ ] V10 — verify Oblivion KF transition units and the original games' missing-key behaviour. Fallout GECK text keys specify 30 units per second and first-step markers.

- [ ] V16 — resolve remaining creature leg chains using the shipped skeletons, or identify the unresolved families and reasons.

- [ ] V17 — compare flagged Fallout 4 rotation jumps against the source spline control points.

- [ ] V19 — identify which KF spans can drive the capsule and record explicit engine choices where needed.

## Original-game observations

- [ ] V12, V13, V14, V15 — verify ground-adjusted feet, ledge behaviour (including first person), acceleration/braking, and non-lethal hit reactions by title.

- [ ] V21, V22, V24 — verify which poses play during a switch, turning rates, and the source of movement along a route.

- [ ] V23 — verify original walkable horse slope and tilt. The [controlled treadmill study](https://doi.org/10.1111/j.2042-3306.2010.00222.x) measured a 10% grade and leaves the maximum open.

Phase consumers are #7437 through #7443. V20 is tracked with the PHYSAL active-ragdoll work.

