# #7148 M-LIGHT: exterior reference rungs carry the weather fog medium and the haze floor (RLT-REF-009)

Found while building M-LIGHT Phase 4's sky apparatus (#6604, PRD `docs/prd/reference-lighting.md`).

**What happens.** RLT-REF-009 says a reference rung carries no fog and no medium, and `setup_reference_scene` / `insert_reference_sun` set `fog_medium: FogMedium::DISABLED`. On an **exterior** rung that does not hold, for two reasons:
- `weather_system` rewrites the exterior cell's `fog_medium` every frame from the weather table, and the procedural fallback weather fits a medium from its fog ramp (`FB_FOG_NEAR` / `FB_FOG_FAR`, `env_translate/fallback.rs`);
- the exterior haze floor (VLM-SH-010, `render/mod.rs` `with_exterior_haze_floor`) adds an engine medium on every exterior.

**Measured.** The new `sky-env` rung, looking straight down, read a uniform [0.341, 0.401, 0.541] (fully fogged) instead of the decoded lower colour [0.023, 0.019, 0.014]. Pushing fog out with `BYRO_FOG_NEAR` / `BYRO_FOG_FAR` = 1e9 / 2e9 restores it. The sky rungs now clear both: `ExteriorHazeFloor::OFF` and a weather table with disabled fog media (in `insert_reference_sky`).

**Still affected:** the exterior rungs `cal-sun`, `penumbra-sun` and `far-sun`. Their gates pass, because the camera sits 2–3 m away and the medium is thin over that distance. Their direct-light captures and references nonetheless differ by the medium's in-scatter and extinction, which the threshold table froze. Moving them onto the same no-medium set-up is a re-freeze under RLT-REF-006, so it is not folded into the Phase 4 apparatus.

## Acceptance Criteria
- Every exterior reference rung runs with no medium (RLT-REF-009): the weather table's fog media are disabled and the haze floor is off, shared with `insert_reference_sky`.
- A15 `cal-sun`, A2/A4 on `penumbra-sun` and the CON-004 gate are re-run, and any frozen row they move is re-frozen with a PRD revision row (RLT-REF-006).

