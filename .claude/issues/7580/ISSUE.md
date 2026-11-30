# #7580 — EXT-D4-2026-11-30-04: Comments say the deck drifts along the dome's `weather_wind.xz`; for weathers with no authored direction it does not

**Labels**: low,terrain-exterior,shaders,doc-rot,documentation

**Source**: `docs/audits/AUDIT_EXTERIOR_2026-11-30.md` (HEAD `0c93644fd`)

- **Severity**: LOW (doc rot)
- **Dimension**: Sky, weather, sun
- **Location**: `byroredux/src/systems/weather.rs:1107`; `crates/renderer/shaders/include/clouds.glsl:190-193`
- **Status**: NEW
- **Tier Violated**: n/a
- **Game Affected**: Oblivion, FO3, FNV, and any weather with `wind_direction_authored == false`
- **Description**: `d9d11dc34` changed `advance_deck_drift` to take the resolved `wind_direction` (the `WindField` worldspace fallback when unauthored, `weather.rs:1008-1017`). `sky.weather = WeatherSkyState { sunlight_color, ..weather }` (`:1046-1049`) still carries the raw direction, which is `[cos 0, sin 0]` for a zero byte (`env_translate/sky_weather.rs`). So "along the same wind the dome is handed" and "each frame adds the wind direction (`weather_wind.xz`)" are false for those weathers. The only shader reader of `weather_wind.xz` is the rain and snow overlay (`composite.frag:693`), which is screen-space, so no separate visual defect is claimed. `skyal.md` section 2.4 already says it correctly.
- **Evidence**: the lines above.
- **Impact**: misleads the next change to wind packing or to the overlay.
- **Related**: #4729, #6939, EXT-D4-2026-11-30-01.
- **Suggested Fix**: correct both comments (a comment-only GLSL edit still needs the SPIR-V gate), or write the resolved direction into `sky.weather` so all of them agree.
- **Verification at publish (2026-11-30)**: CONFIRMED against current code. `advance_deck_drift` receives the resolved `wind_direction`, while `sky.weather` keeps the raw one.

## Completeness Checks
- [ ] **SIBLING**: Other places carrying the same stale wording are checked
