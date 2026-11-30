# #7573 — EXT-D1-2026-11-30-02: The exterior bootstrap resolves region weather with authored GLOB values even when live globals exist

**Labels**: low,terrain-exterior,bug,game:fnv,game:fo3

**Source**: `docs/audits/AUDIT_EXTERIOR_2026-11-30.md` (HEAD `0c93644fd`)

- **Severity**: LOW
- **Dimension**: EXAL boundary discipline
- **Location**: `byroredux/src/cell_loader/exterior/worldspace.rs:329-347`; compare `byroredux/src/scene/world_setup.rs:908-933` (`apply_cell_weather`); caller `byroredux/src/app_step.rs:1582` (door walk), also `byroredux/src/save_io/live_load.rs:296`
- **Status**: NEW
- **Tier Violated**: n/a (one boundary function, but its two call sites feed it different inputs)
- **Game Affected**: FNV and FO3 vanilla data; any mod using region-row globals
- **Description**: `build_exterior_world_context` calls `resolve_cell_weather` with `record_index.globals` and `None` for the cell's `XCCM`. The comment says "the scripting `Globals` table is not seeded yet at this point". That holds only for the first boot. On an interior to exterior door walk the `Globals` resource already exists with runtime values (`ensure_globals_resource` inserts it once and keeps mutations). The first `step_streaming` then re-resolves with the live table. If a covering row's global differs from its authored value, the two choices differ.
- **Evidence**: A read-only scan of the vanilla masters (throwaway script, not kept; `RDWT` rows with a non-zero global): FalloutNV.esm has 4 of 35 (`VStoryEventHooverDamBattleStarted` authored 0, `VNight` authored 0, `MegatonNormalWeatherChance` 100, `MegatonDestroyedWeatherChance` 0); Fallout3.esm has 2 of 15 (the Megaton pair); Skyrim.esm 0 of 175; Fallout4.esm 0 of 66. ObScript can write globals (`crates/scripting/src/obscript_quests.rs`, `CMD_SET_GLOBAL`). Path: bootstrap installs the authored-global pick (a cross-fade is armed, because a `WeatherDataRes` already exists), then the next `apply_cell_weather` sees a different `next.weather` and calls `apply_environment`. That calls `collapse_weather_transition`, which promotes the unseen authored target at once, and starts a new 8 s fade to the live-global pick.
- **Impact**: By the code path, a door exit in an affected region after the global has changed jumps to the authored weather and then fades back over 8 s. It corrects itself and happens once per exterior session start. Not observed at runtime, and the audit did not check which vanilla scripts write these four globals. The omitted `XCCM` has the same shape (the bootstrap installs the climate or region pick, then fades), but the PRD census found no exterior `XCCM` on Oblivion / FO3 / FNV, so that half is mod-only.
- **Related**: VLM-REG-005, VLM-REG-007; #6725.
- **Suggested Fix**: Resolve the bootstrap weather where the `World` is available (or pass the live `Globals` snapshot into `build_exterior_world_context`), falling back to authored values only when the resource is absent. Pass the centre cell's `climate_override` too, and correct the comment.
- **Verification at publish (2026-11-30)**: CONFIRMED against current code. The bootstrap call still passes authored GLOB values and no `XCCM`. The vanilla row counts come from the audit scan and were not re-run. Not observed at runtime.

## Completeness Checks
- [ ] **SIBLING**: Same pattern checked in related files
- [ ] **LOCK_ORDER**: If a RwLock scope changes, TypeId-sorted acquisition is preserved
- [ ] **TESTS**: A regression test (or gate self-test row) pins this specific fix
