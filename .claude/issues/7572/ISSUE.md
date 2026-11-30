# #7572 — EXT-D1-2026-11-30-01: Releasing a forced weather indoors leaves `weather.source=forced weather=none`

**Labels**: low,terrain-exterior,bug

**Source**: `docs/audits/AUDIT_EXTERIOR_2026-11-30.md` (HEAD `0c93644fd`)

- **Severity**: LOW
- **Dimension**: EXAL boundary discipline
- **Location**: `byroredux/src/scene/world_setup.rs:315-330` (`install_environment`), `:459-497` (`apply_forced_weather_in_interior`); `byroredux/src/commands/env_health.rs:516-519` (`weather_source_line`)
- **Status**: NEW
- **Tier Violated**: n/a (diagnostic record only; nothing canonical or rendered is wrong)
- **Game Affected**: all
- **Description**: `install_environment` overwrites the recorded source with class `Forced` while a force is in effect. The non-Show-Sky interior re-apply passes `installed.source` back in as the record chain's source. When the force is later released, `forced_in_effect` is false, so the funnel stores that passed-in value, which is still the `Forced` record written by the earlier forced install. The original class, region, priority and override bit are lost.
- **Evidence**: Sequence in an interior. (1) Force: `source = if forced_in_effect { class: Forced, .. } else { source }` stores `Forced`. (2) Release: `:459` reads `installed`, `:492` passes `installed.source` (class `Forced`); `forced_in_effect` is false, so `Forced` is stored with `forced_weather: None`. (3) `weather_source_line` selects `Class::Forced => installed.forced_weather`, so it prints `env: weather.source=forced weather=none ...` while the installed weather is `installed.default_weather`. The same happens when the force began outdoors and is released after walking in, and on the Show-Sky fallback when `apply_show_sky_interior_climate` returns false. The exterior path is correct because it takes `AppliedWeather.source`, which is never overwritten with `Forced`. The only other writer of `.source` is the exterior diagnostic branch (`:953-958`). `weather_source_line_names_the_deciding_record` builds records by hand and never runs the release sequence.
- **Impact**: VLM-REG-011 (`env.health` names the weather in effect) is broken until the next exterior or region-pick install. A capture or an A3/A4-style gate reading the line would report a force that no longer holds.
- **Related**: #6309, #6406 (closed; the interior re-apply path), #6725.
- **Suggested Fix**: Keep the record chain's own `WeatherSource` in `InstalledOutdoorEnvironment` and derive the `Forced` class at print time from `forced_weather` (when it resolves). Add a force-then-release interior test of the recorded source.
- **Verification at publish (2026-11-30)**: CONFIRMED against current code. Read `install_environment`, `apply_forced_weather_in_interior` and `weather_source_line`: the re-apply passes the stored `Forced` record back in. Not reproduced at runtime.

## Completeness Checks
- [ ] **SIBLING**: Same pattern checked in related files
- [ ] **LOCK_ORDER**: If a RwLock scope changes, TypeId-sorted acquisition is preserved
- [ ] **TESTS**: A regression test (or gate self-test row) pins this specific fix
