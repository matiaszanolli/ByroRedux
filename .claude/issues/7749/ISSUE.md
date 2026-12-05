# #7749 TOOL-D2-01: `debug-cli.md` field lists and command grammar no longer match the code

Labels: low,tech-debt,doc-rot,documentation

From the tooling audit of 2026-12-05 (`docs/audits/AUDIT_TOOLING_2026-12-05.md`), audited at 456c9647a. Found by reading the code; not reproduced at run time.

- **Severity**: LOW
- **Dimension**: Protocol & Registry
- **Exposure**: developer only
- **Location**: `docs/engine/debug-cli.md`; `crates/debug-server/src/registration.rs` (`LightSource` registration)
- **Status**: NEW
- **Description**: The two doc guards check names only, so field lists and sub-verbs have drifted.
- **Evidence**:
  - `LightSource` is documented (and registered) as `radius, color, flags`; the struct holds `emitter, flags, dimmer, intensity, …, shadow_flags`. The `142.LightSource` example prints the old fields.
  - `PatrolState` is documented as `route, target, phase`; the struct is `home, target, phase, pick_count`.
  - Missing from the doc: `craft at <ref> …`, `craft bench [samples]`, `terrain.patches afine <px2>`, `levelup attr`, `levelup pool`, and the `skin.coverage` lines `cell_bound_placements` / `cell_rigid_fallbacks`.
- **Impact**: Following the doc gives a missing-field error, and several sub-verbs cannot be discovered from the console reference.
- **Suggested Fix**: Correct the rows, example and command lines; optionally have the component guard compare each row with the serialized keys of a default value.

## Completeness Checks
- [ ] **SIBLING**: Same pattern checked in related files
- [ ] **TESTS**: A regression test pins this specific fix
