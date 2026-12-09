# #7429: VLM-SH-012: re-measure the Oblivion shaft view once real tree geometry replaces the SpeedTree billboard

State: OPEN

Part of the [Volumetric Lighting PRD](https://github.com/matiaszanolli/ByroRedux/blob/8966acb7aef6c7ac033a850ab82e707684c7fa20/docs/prd/volumetric-lighting.md). VLM-SH-012 names the Oblivion shaft view as temporary and says it MUST be measured again when real tree geometry replaces the SpeedTree placeholder billboard. VLM-SH-012 is marked met, and #6773 is closed, so this issue tracks the re-measure that is still owed.

## Blocked
Oblivion trees still draw as the placeholder billboard (`crates/spt/src/import/mod.rs`). #3808 found that `.spt` files are procedural tree definitions with no stored geometry. It left the direction open: generate trees from the parameters, keep billboards, or get geometry elsewhere ([exal-trees.md](https://github.com/matiaszanolli/ByroRedux/blob/8966acb7aef6c7ac033a850ab82e707684c7fa20/docs/engine/exal-trees.md), re-scoping note in §3). As of filing, no direction has been picked there, and a search found no open issue for that work. If billboards are kept for good, this re-measure never triggers, and the temporary status of the view needs a new decision.

## Current view and baseline
- Occluder: `TreeSugarMapleForestSU` (REFR `0006276B`) and neighbouring trees
- Camera position `2048,3380,-1848`, forward `-0.80671,0.57358,0.14224` (the fixture's default spawn position, turned toward the shaft)
- Sample region: columns 432–531, rows 149–180 of the 1280x720 capture; low-sun hour 17:30

| At this view, with the billboard | Haze floor at default | Haze floor off |
|---|---|---|
| Shaft contrast at 17:30 | 0.1454 (repeat 0.1454) | 0.1560 (repeat 0.1560) |
| Shaft contrast at noon (not judged) | 0.0000 | 0.0001 |
| Finished-frame pixels the sun shadow changes by more than 4 of 255, at 17:30 | 0.0 % | 0.0 % |

At noon, going from floor off to default changes the finished-frame mean by +0.13 % (114.93 to 115.08). That change was accepted for VLM-SH-011 on 2026-11-27. Records: [shadow on and off with the default floor](https://github.com/matiaszanolli/ByroRedux/blob/8966acb7aef6c7ac033a850ab82e707684c7fa20/docs/engine/procedural-volumetric-fog.md#content-shaft-contrast-from-the-checked-in-script-vlm-sh-006--012-2026-11-27), [floor off](https://github.com/matiaszanolli/ByroRedux/blob/8966acb7aef6c7ac033a850ab82e707684c7fa20/docs/engine/procedural-volumetric-fog.md#haze-floor-off-at-the-content-views-vlm-sh-011-2026-11-27).

## Acceptance criteria
- [ ] With Oblivion trees drawn as real geometry, run `docs/smoke-tests/exterior-shafts-content.sh obl` with the view and sample region unchanged. Record the low-sun contrast, repeat, noon value and finished-frame share in the fog design.
- [ ] Check that the sample region still lies on a shaft from a distant surface (view depth at least 128 m), and record whether the shaft now shows in the finished frame.
- [ ] If the view fails the content contrast rule (PRD §2, §10 Q15), or the region no longer lies on the shaft, scout a replacement. Do not re-select the region from the captures being measured. The project owner names the new view and occluder (VLM-SH-012).
- [ ] Update the `TEMPORARY` comment in the script and the VLM-SH-012 note in the PRD (new revision row).

**Suggested, beyond VLM-SH-012's wording:** also run with `BYRO_HAZE_FLOOR=off` and report the noon change. VLM-SH-011's Oblivion evidence was taken with the billboard too.

