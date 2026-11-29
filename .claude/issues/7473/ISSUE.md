# #7473: ECS-2026-11-28-D1-06: `env.health` holds the sky, lighting and weather resources together, closing three cycles

**Labels**: medium,ecs,concurrency,bug

Audit finding **ECS-D1-06** from `docs/audits/AUDIT_ECS_2026-11-28.md`, audited at `a8ee65d44`.

- **Severity**: MEDIUM (one side is a console command)
- **Dimension**: 1 Lock Ordering
- **Location**: `byroredux/src/commands/env_health.rs` (the `sky` / `lighting` / `weather` bindings).
- **Status**: NEW. The `Sky → Lighting` flip came with `573728a04` (11-26). The two `WeatherDataRes` edges are older.
- **Confirmation**: read.
- **Description**: each pair has a per-frame reverse:
  - `CellLightingRes → SkyParamsRes`: `build_render_data` holds `cell_lit` while it calls `exterior_haze_floor_now` (exterior, no fog override).
  - `WeatherDataRes → CellLightingRes`: `weather_system` holds `wd` across a `CellLightingRes` read.
  - `WeatherDataRes → SkyParamsRes`: `byroredux/src/render/water.rs` holds `weather` while it reads `tod_hours`.

  The new comment says the weather system holds `SkyParamsRes` while it takes `CellLightingRes`. Its production `SkyParamsRes` write block (`systems/weather.rs:1066-1097`) acquires no `CellLightingRes`. A likely source of the `Sky → Lighting` edge is a test body (`systems/weather.rs` or `scene/procedural_fallback_tests.rs`); that is an inference.
- **Impact**: on a live exterior under the detector, a rendered frame followed by `env.health` (used by exterior smoke gates) aborts.
- **Suggested Fix**: never hold two of the three in `env.health`. Compute the haze floor before binding `cell_lit` in `build_render_data`, correct the comment, and make the test bodies drop one guard before taking the next.

_Context: apart from ECS-D1-01, every inverting site checked runs on the main thread (exclusive system, render or console), so none is known to deadlock today; this was not checked for every site's scheduler lane. A lock-order cycle aborts a debug build under `BYRO_LOCK_ORDER_CHECK=1`._

## Completeness Checks
- [ ] **SIBLING**: Same pattern checked in related files (other dispatchers, gathers, resources or access rows)
- [ ] **LOCK_ORDER**: If a RwLock scope changes, TypeId-sorted acquisition and the settled pairs in `docs/engine/ecs.md` are preserved
- [ ] **TESTS**: A regression test pins this specific fix
