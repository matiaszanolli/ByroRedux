# #7574 — EXT-D1-2026-11-30-03: The save-registry reason for `CloudSimState` still says it is seeded at [0,0]

**Labels**: low,save-load,terrain-exterior,doc-rot,documentation

**Source**: `docs/audits/AUDIT_EXTERIOR_2026-11-30.md` (HEAD `0c93644fd`)

- **Severity**: LOW (doc rot)
- **Dimension**: EXAL boundary discipline
- **Location**: `byroredux/src/save_io/registry_completeness_tests.rs:982`; code `byroredux/src/scene/world_setup.rs:39-65`
- **Status**: NEW
- **Tier Violated**: n/a
- **Game Affected**: all
- **Description**: `d9d11dc34` replaced `init_resource::<CloudSimState>()` with `init_cloud_sim`, which seeds `deck_drift_m` from a random per-session seed (or `BYRO_CLOUD_SEED`). The allowlist justification still says "seeded at [0,0] only when absent" and that a fresh session or save/load round trip "resets it to [0,0]". The `scroll` lanes start at zero; the deck drift does not.
- **Evidence**: the allowlist string at `:982` against `cloud_sim_from_seed` (`deck_drift_m: [coordinate(seed), coordinate(seed + 0x9e37...)]`). `docs/engine/skyal.md` (about line 426) does document the seed.
- **Impact**: The recorded reason for not saving the resource describes behaviour that no longer exists. A save load in a fresh process shows a different cloud field; a load within one process keeps the field, since the resource survives.
- **Related**: #3618 (closed: the same justification string was wrong before).
- **Suggested Fix**: Reword the entry: scroll lanes start at zero, the deck drift starts at a per-session seed, and neither is saved.
- **Verification at publish (2026-11-30)**: CONFIRMED against current code. The allowlist string still says "seeded at [0,0]".

## Completeness Checks
- [ ] **SIBLING**: Other places carrying the same stale wording are checked
