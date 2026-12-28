# #7941: Cloud styles Phase 2: cloud types chosen by weather

Labels: enhancement, renderer, game:fnv, game:fo3, game:fo4, game:skyrim, game:oblivion, terrain-exterior, shaders

Part of #7938. PRD §9 Phase 2.

Depends on Phase 1 (#7940), which builds the type axis (PRD §3.1).

## Acceptance Criteria

- [x] CLD-SHAPE-008: an anvil value above zero widens coverage near the top of the layer
- [x] CLD-WX-001: the weather part of the cloud state comes from the §3.3 signals and no others (was already implemented: `env_translate::cloud_type_from_weather`)
- [x] CLD-WX-002: a weather cross-fade interpolates every field with no jump at the end (was already implemented: `lerp_weather_sky()`; added anvil to cross-fade)
- [x] CLD-WX-003: at type 0 the deck's opaque column fraction is within 0.1 of coverage (was already implemented: `opaque_follows_coverage()` test)
- [x] CLD-WX-004: the shadow bake's uniform overcast term is removed or reduced (multiplied by `(1.0 - cloud_type)` so type 0 has no overcast term)
- [x] CLD-WX-005: a weather with thunder resolves to a non-zero anvil (thunder_frequency → anvil)

Exit (PRD §9): CLD-WX-003 passes and the owner accepts the capture sheet of the fair, overcast, rain and thunder skies.

## Fix

Added `anvil` field through the full chain:
- `WeatherSkyState.anvil` (environment.rs) — authored weather's anvil, 0 in fair weather
- `weather_sky_state()` sets `anvil = thunder_frequency` (sky_weather.rs) — CLD-WX-005
- `lerp_weather_sky()` cross-fades anvil (weather.rs) — CLD-WX-002
- `SkyWeatherParams.anvil` (types.rs) — renderer-facing param
- `cloud_state.y = anvil` (frame_params.rs) — packed into shader state
- Shader uses `dome.cloud_state.y` for coverage widening near top of layer (clouds.glsl) — CLD-SHAPE-008
- `cloud_shadow_overcast()` returns `mix(1.0, base, cloud_type)` so type 0 has no overcast dimming (cloud_shadow.comp) — CLD-WX-004

Tests added:
- `anvil_crossfades_and_lands_on_the_target` — CLD-WX-002
- `thunder_weather_resolves_to_non_zero_anvil` — CLD-WX-005
- Updated `overcast_weathers_darken_the_ground_but_pleasant_skies_do_not` — CLD-WX-004
- Updated `cloud_type_crossfades_and_lands_on_the_target` epsilon tolerance
- Added `anvil` to `weather_sky_finite_fields()` and `env_health_tests.rs` floats list

SPIR-V regenerated for `cloud_shadow.comp`, `triangle.frag`, `triangle_early.frag` (include `clouds.glsl`).

Verification: `byroredux` bin: 4891 passed, 0 failed. `byroredux-renderer`: 1842 passed, 0 failed, 0 warnings.
