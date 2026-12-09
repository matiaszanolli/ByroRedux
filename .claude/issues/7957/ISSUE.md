# #7957 — Comments and docs that contradict the code after the 2026-12-07 fix wave

Labels: low, documentation, doc-rot

**Severity**: LOW. Comments and docs only; no behaviour changes.

Found during the 2026-12-09 `/audit-sync` (f4dbde87b..4d8be3be9). Each item below was checked against HEAD. Line numbers are approximate.

1. **`crates/renderer/shaders/include/clouds.glsl` (~228)** says the WTHR speed "scales cloud drift between 3 m/s and CLOUD_LAYER_MAX_DRIFT_M_PER_S". The calm floor is `CLOUD_DECK_CALM_DRIFT_M_PER_S = 10.0` in `byroredux/src/systems/weather.rs`. This is a comment-only GLSL edit, so the `.spv` does not change.
2. **`byroredux/src/commands/env_health.rs` (~618)** describes the XCCM-over-region choice as "(VLM-REG-013, pending #7426)". #7426 is closed (8a591e363): the vanilla Oblivion, FO3 and FNV stacks have no exterior `XCCM` cell, so the order is moot there.
3. **`byroredux/src/ragdoll_pose.rs` module doc (~95)** says "466 of the 971 posed FO4 human / ghoul corpses" carry a tilted reference. 38e7304a9 posed ten more FO4 corpses (1,035 → 1,045 of 1,053, nine of them human or ghoul), so both counts predate it and need re-counting.
4. **`byroredux/src/limbs.rs` header (line 7)** and the **§5 heading of `docs/engine/vats-limb-captures.md`** still say `VATS-LIMB-005`. The same document's table row says `VATS-LIMB-012` for the same question: where a restored limb stops being crippled (789a8fe5c, #7870).
5. **The `lock-order-check` CI job no longer exists.** Since 0f2156f7c the detector has been a step of the `cargo-test` job (*Test + lock-order detector*). Four places still name the old job:
   - `byroredux/src/commands/view.rs` (~317)
   - `crates/core/src/ecs/lock_tracker.rs` (~350)
   - `crates/save/src/validate.rs` (~207)
   - the CI table row in `docs/contributing.md` (~323)

## Suggested fix
Correct each passage in place.
