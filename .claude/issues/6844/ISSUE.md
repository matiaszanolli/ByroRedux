# #6844: FO4 shallow creeks read as dry gravel beds although the water pass draws them (alpha 0.54-0.85); cause not the shore fade

User report 2026-11-10: rivers in FO4 have no water.

**What is and is not broken (measured at 5a0898a83, fo4, Commonwealth, fly camera, `render.debug water_term`):**
- Wide FO4 water renders: `ExtRiverCharlesUpper` (-10,-17) and the wide `ExtCreekSanctuaryWater` cell (-16,22) show a full, reflective surface from above.
- The data is present and the engine builds the planes. Sanctuary's creek is WATR `ExtCreekSanctuaryWater` (00034519) at XCLW 7250 on 20+ cells; `water.dump` around Sanctuary lists nine `River` planes with that source. `river_census` shows FO4's placed 'water-mesh' references are decoration (MarshScum, WaterDebris, foam circles), not a second water mechanism, so cell water is the only source.
- The creek's bed is shallow and narrow: `water_fixture_probe` puts cell (-21,22) at 16 open vertices, deepest 50 BU below the surface; its neighbours -21/-22,19-22 read 22-70 open vertices, deepest 26-114 BU.
- At that creek the water pass DOES draw the channel: the `water_term` view shows a continuous blue ribbon along the bed (artifacts: scratchpad frames fo4G_r1_0_water_term.png / fo4G_r1_1_water_term.png), while the normal frame at the same pose shows the same pixels as plain dry gravel (fo4G_r1_0.png, fo4G_r1_1.png). So the water is rendered and then not visible.

**Cause (in the shader, not in data):** `water.frag` multiplies the final alpha by `smoothstep(0, WATER_SHORE_FADE_DEPTH_BU, vShore.x)` and, when the refraction hit is traced, by `smoothstep(0, WATER_SHORE_FADE_DEPTH_BU, refrDist)` (`shader_constants.glsl`: 20.0 BU, about 29 cm). Over a bed at most 50 BU down, most of the surface is inside that fade, so the two products leave it nearly transparent, and FO4's own authored opacity is low on top (the translated Sanctuary creek reports `opacity=0.141`, `reflect=0.149`, `fresnel=0.08`). Lakes and wide rivers are deep enough that the fade only trims the shore.

**Not changed.** The fix is a render-rule decision that touches every game's shoreline, and the shore fade exists on purpose (it keeps the water from ending in an opaque cut at the bank). Options for the owner: (a) fade by the *authored* shore width (so a creek that is shallow everywhere keeps its surface), (b) a floor on alpha for narrow/shallow `River`-kind planes from the WATR's own shallow alpha, (c) lower `WATER_SHORE_FADE_DEPTH_BU` globally (re-measure FNV, Skyrim, FO4 shores). Needs a reference look: how Sanctuary's creek reads in the original game at the same pose.

Related: WATAL notes list "one render plane per cell" and "rivers spanning cells still need authored continuity" as documented gaps; this is a separate cause.

## Comment (2026-11-10)

Correction after implementing option (a) and measuring it. The shore fade was NOT the cause, and the change was reverted (nothing shipped).

What I built: a per-vertex bank slope (bed gradient length, in the unused `inSplat0.x`) so `water.frag` faded over `clamp(shoreline_width * slope, 2, 20)` of depth instead of a fixed 20 BU, with the border vertices carrying one neutral slope so shared cell edges agree. Unit tests, shader recompile and `check-shader-artifacts` were clean.

What the measurement showed (Sanctuary creek, fo4, Commonwealth, same two poses before and after, `render.debug water_term` blue = alpha): mean alpha over the water pixels 0.542 -> 0.543 (about 14 700 px) and 0.852 -> 0.852 (about 58 400 px). The final frames differ by 0.05 inside those pixels, which is run-to-run variation. The creek is already drawn with alpha 0.54-0.85 before the change, so the 20 BU fade was never what hid it.

What is true instead: `ExtCreekSanctuaryWater` authors a FO4 alpha ramp of shallow 0.0 -> deep 1.0 over about 1-2 BU (so the surface is near-opaque a couple of units down) and colours that are almost clear at its depth: the water passes the refraction of the gravel bed through, with reflectivity 0.149 and fresnel 0.08 from above. The pass draws it; it simply reads like the bed. Whether the original game shows the same creek more visibly (stronger tint, specular sheen, flow ripples, foam) is exactly what I cannot tell without a reference frame, so no further render change is justified yet. Needs: a reference capture of Sanctuary's creek from the original game at the same pose, or the user's own frame of what 'no water' looks like in Redux.
