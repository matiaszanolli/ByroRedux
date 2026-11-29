# #7425: Volumetric Lighting: verify the CK load-order rule for region weather against Priority and ties (VLM-REG-001)

https://github.com/matiaszanolli/ByroRedux/issues/7425

Labels: enhancement, game:skyrim, esm-plugin

The Skyrim Creation Kit's Region page documents both an Override and
Priority rule and a separate sentence about regions added by later plugins.
The current resolver has no load-order input. The interaction with unequal
Priority, ties, and non-Override sections is open, as is the distinction
between a newly added region and an edit to an existing region. The GECK and
Construction Set region pages give no equivalent load-order rule.

## Acceptance Criteria

- [ ] Record an original-game observation with two plugins, varying Priority
  and Override and recording the save and cell, or record the owner's
  decision in PRD §10.
- [ ] Resolve the verify item in VLM-REG-001 and VLM-REG-012 and update EXAL §3.2.
- [ ] If the order changes, pin it with a resolver test.

## Original-game probe

The Creation Kit's *Region Object* section says that painting a region
also writes the exterior cell's region membership. Keep both regions in
the winning cell's `XCLR` and keep both polygons over the player for each
precedence case. Otherwise a later cell edit can remove the earlier
region before the engine compares the two Weather sections.
[Creation Kit Region Object](https://skyrimck.uesp.net/wiki/Region#Region_Object)

Use one exterior cell in a test worldspace. Place a region with Override
enabled and Priority 50 in the first plugin. Give the second plugin's new
region its own one-row Weather table. Use distinct weather FormIDs and a
100 percent chance in each table. Include an early-plugin-only control and
record the selected weather with Papyrus `Weather.GetCurrentWeather()`
after the transition settles. Record the game version, plugin order,
save, cell, winning `XCLR`, and observed weather for each run.

| Case | Later plugin's region | Weather Override | Priority |
| --- | --- | --- | --- |
| Low | New | On | 40 |
| Equal | New | On | 50 |
| High | New | On | 60 |
| Flag | New | Off | 60 |
| Edit | Override a second region originally introduced by the first plugin | On | 40 |

Give the worldspace climate a third weather to distinguish a tied-tier
fallback. For the edit case, keep the two distinct region FormIDs in the
winning cell's `XCLR` and record which plugin introduced each one.

The isolated Skyrim Special Edition launch on 2026-11-29 exited before
opening a game window. Proton reported `Failed to connect to Steam` and
could not forward the game's Steam launch URI. No save was loaded and
no original-game weather was observed.

## ByroRedux baseline

The 12 region-weather tests passed. The separate coverage census on the
installed `Skyrim.esm` selected region weather in 7,756 of 7,760 covered
exterior cells. In the four remaining Tamriel cells (including
`(-13, 26)`), regions `000C5852` and `000C5858` both had Override
enabled at Priority 50, and ByroRedux selected climate weather.
