# #7566 — EXT-D4-2026-11-30-01: The rain overlay multiplies session time by the live wind, so rain runs backwards or races during a weather cross-fade

**Labels**: medium,terrain-exterior,shaders,renderer,bug

**Source**: `docs/audits/AUDIT_EXTERIOR_2026-11-30.md` (HEAD `0c93644fd`)

- **Severity**: MEDIUM (visual artifact)
- **Dimension**: Sky, weather, sun
- **Location**: `crates/renderer/shaders/composite.frag:691-702` (rain), `:720-721` (snow, X only), `:737-738` (lightning, same form); time source `byroredux/src/render/sky.rs:268`
- **Status**: NEW (no open or closed issue found for rain overlay, precipitation + session time; no earlier report in `docs/audits/`)
- **Tier Violated**: n/a
- **Game Affected**: all games with rain weathers
- **Description**: `rain_grid` is offset by `time * (0.42 + wind_speed * 0.8)` vertically and `wind.x * time * (0.11 + wind_speed * 0.23)` horizontally. `time` is `TotalTime`, seconds since the session started. `wind_speed` is lerped every frame through a WTHR cross-fade (`lerp_weather_sky`, `byroredux/src/systems/weather.rs`). The apparent fall speed is therefore `v(speed) + time * 0.8 * dspeed/dt`. This is the #6939 defect (current wind times session time), fixed for the deck but present here. `d9d11dc34` introduced the vertical form: before it, the vertical term went into `rain_y`, which nothing read (`git show d9d11dc34^:crates/renderer/shaders/composite.frag`), and only a horizontal term inside `fract` carried the product. That commit moved the whole grid.
- **Evidence**:
  ```glsl
  float time = params.weather_params.w;
  float wind_speed = params.weather_wind.y;
  vec2 rain_grid = uv * vec2(150.0, 90.0)
      - vec2(wind.x * time * (0.11 + wind_speed * 0.23),
             time * (0.42 + wind_speed * 0.8));
  ```
  Worked case: 8 s fade, normalised wind falling by 0.2, 30 minutes into the session. The extra term is 1800 x 0.8 x (-0.2/8) = -36 cells/s against a steady speed of about 0.6. `fragUV` (0,0) is top-left (`composite.vert`), so the streaks move up the 90-row grid at about 35 cells/s while precipitation is still fading. A rising wind makes them race down at the same rate. For a change of 0.2, any session longer than a few tens of seconds is enough to reverse the direction.
  Lightning: `burst_id = floor(time * burst_rate)` with `burst_rate` from the lerped thunder value sweeps hundreds of burst ids per second during a late-session fade into a storm. Flashes then become per-frame picks instead of timed bursts. How visible that is was not judged.
- **Impact**: while it rains, every cross-fade that changes wind speed (weather or region change, #6725 re-applies with the 8 s fade) shows rain at a speed and direction set by session length. A forced snap only reshuffles one frame.
- **Related**: #6939 (CLOSED, the deck). Separate observation, not part of this finding: the steady speed is only 0.42-1.22 cells/s on a 90-row grid, about 74-214 s to cross the screen. Worth a look when this is fixed; it was not judged on screen.
- **Suggested Fix**: integrate the rain, snow and burst phases on the host (next to `advance_deck_drift`) and pass the accumulated phase to the shader. Add a source pin that rejects `time * (...wind_speed...)` in `weather_precipitation`.
- **Verification at publish (2026-11-30)**: CONFIRMED against current code. The shader expression is as quoted. The speeds are arithmetic on the code. Not seen on screen.

## Completeness Checks
- [ ] **SIBLING**: Same pattern checked in related files
- [ ] **LOCK_ORDER**: If a RwLock scope changes, TypeId-sorted acquisition is preserved
- [ ] **TESTS**: A regression test (or gate self-test row) pins this specific fix
