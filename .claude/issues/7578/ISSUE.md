# #7578 — EXT-D4-2026-11-30-02: The precipitation cross-fade compounds on its own output, finishing in about 1 s of 8 s and depending on frame rate

**Labels**: low,terrain-exterior,water,bug

**Source**: `docs/audits/AUDIT_EXTERIOR_2026-11-30.md` (HEAD `0c93644fd`)

- **Severity**: LOW. The end value is right and one consumer is affected, only during the fade. It is rated below the "visual artifact" MEDIUM floor for that reason.
- **Dimension**: Sky, weather, sun
- **Location**: `byroredux/src/systems/weather.rs:972-1002`; consumer `byroredux/src/render/water.rs:94-98`
- **Status**: NEW (present since before the baseline: `da21b8de7`, `eb2e2445f`, August; no issue found)
- **Tier Violated**: n/a
- **Game Affected**: all
- **Description**: `weather_precipitation = wd.precipitation + (target - wd.precipitation) * transition_t` is written back into `wd.precipitation` each frame, so the next frame lerps from the previous result, not from the source weather. The remaining gap is the product of `(1 - t_k)` over all frames so far. The sibling fields (`wind_speed`, `grass_dimmer`) are not written back and stay linear.
- **Evidence**:
  ```rust
  wd.precipitation + (tr.target.precipitation - wd.precipitation) * transition_t
  ...
  wd.precipitation = weather_precipitation.clamp(0.0, 1.0);
  ```
  At 60 fps with an 8 s fade, `t_k = k/480`. About half the change is done after 26 frames (0.43 s) and about 98 % after 60 frames (1 s). At 144 fps it is faster in wall time.
- **Impact**: water rain-ripple strength steps in about half a second while the sky, clouds and screen rain ease over 8 s (those read `sky.weather.precipitation`, which is linear).
- **Related**: EXT-D4-2026-11-30-01; the #4481 cross-fade class.
- **Suggested Fix**: do not write the blended value into the source snapshot. Publish it from `SkyParamsRes.weather.precipitation`, or keep a separate live field. Add a mid-fade test (t = 0.5 gives the midpoint at any step count).
- **Verification at publish (2026-11-30)**: CONFIRMED against current code. The write-back into `wd.precipitation` is present in `weather_system`.

## Completeness Checks
- [ ] **SIBLING**: Same pattern checked in related files
- [ ] **LOCK_ORDER**: If a RwLock scope changes, TypeId-sorted acquisition is preserved
- [ ] **TESTS**: A regression test (or gate self-test row) pins this specific fix
