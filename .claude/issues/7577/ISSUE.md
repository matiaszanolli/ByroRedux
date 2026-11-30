# #7577 — EXT-D3-2026-11-30-02: The Bezier bend-carry docs still say the blade rises vertically from the root

**Labels**: low,terrain-exterior,shaders,doc-rot,documentation

**Source**: `docs/audits/AUDIT_EXTERIOR_2026-11-30.md` (HEAD `0c93644fd`)

- **Severity**: LOW (doc rot)
- **Dimension**: Ground-cover pipeline
- **Location**: `crates/renderer/src/shader_constants_data.rs:679-688` (`GROUNDCOVER_BEZIER_BEND_CARRY_MIN/MAX`); `docs/engine/exal-groundcover.md:1965-1970` (section 12.15, "Geometry (the spikes)")
- **Tier Violated**: n/a
- **Game Affected**: n/a (all)
- **Status**: NEW
- **Description**: `0392c0d1e` gives the control point the root lean at the chord-midpoint share (`rootLean * (leanScale * (CONTROL_FRACTION - bendCarry))`, `groundcover_blade.vert:379-381`), so an undisturbed blade now leaves the ground 4-38 degrees off the up axis. The constant's doc still says a smaller carry "keeps the blade vertical at the root" and gives the offset at parameter t as `t² · bend` at carry 0. Section 12.15 still says the control point "stays over the root along the up axis ... so the blade rises vertically". The commit added a "Root angles" note in section 12.9 only and corrected neither site.
- **Evidence**: the new shader comment says "The control point sets the direction the blade leaves the ground in. It takes the root lean at the chord midpoint's share" (`groundcover_blade.vert:373-378`).
- **Impact**: Someone retuning the carry range from the constant's doc would expect vertical roots. No runtime effect.
- **Related**: skill Dim 3 "Look" bullet (already correct); EXAL section 12.9.
- **Suggested Fix**: Say the carry applies to droop, wind and trampling only, with the root lean always at the midpoint share; add a "superseded by section 12.9 Root angles" pointer at section 12.15.
- **Verification at publish (2026-11-30)**: CONFIRMED against current code. Both sites still say the blade is vertical at the root, against the control-point comment in `groundcover_blade.vert`.

## Completeness Checks
- [ ] **SIBLING**: Other places carrying the same stale wording are checked
