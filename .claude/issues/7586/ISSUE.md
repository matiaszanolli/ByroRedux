# #7586 — EXT-D7-2026-11-30-05: The smoke README's `m-exteriors.sh` row contradicts the script

**Labels**: low,terrain-exterior,doc-rot,documentation

**Source**: `docs/audits/AUDIT_EXTERIOR_2026-11-30.md` (HEAD `0c93644fd`)

- **Severity**: LOW
- **Dimension**: Acceptance gates and harness
- **Location**: `docs/smoke-tests/README.md:418` against `docs/smoke-tests/m-exteriors.sh` (`water` fixtures around :405-480, `all)` arm :1431-1437, seam exemptions :53-90)
- **Status**: NEW (the water sentences predate the baseline, b15b05270; the exemption sentence went stale with 2225fb19a)
- **Description**: The row says (a) `water` mode freezes "W0's two real-data profiles" and "`all water` intentionally runs only those two"; the script has frozen water fixtures for all five games and `all` runs all five (its header says so). (b) The Skyrim water fixture is described as `(2,-10)` RiverWater; the script uses grid `4,-11` and WATR `0x000E717C` at the (5,-10) RiverWaterFlowNE tile. (c) "The one exemption is FO4's known stock crack ... zero tolerance by design"; the FO3 MegatonWorld exemption (#6500) is missing. (d) The row omits the `water_refl` reflection floor (#4543) and the boundary mode's absent-family and moat failures.
- **Evidence**: the cited lines.
- **Impact**: an operator reading the one smoke index expects a two-profile water run and a gate with one exemption.
- **Related**: EXT-D7-2026-11-30-01.
- **Suggested Fix**: rewrite the row's water and seam sentences from the script.
- **Tier Violated**: n/a
- **Game Affected**: FO3, FO4, Oblivion, Skyrim SE
- **Verification at publish (2026-11-30)**: CONFIRMED against current code. The README row still describes two water profiles, the old Skyrim fixture and a single seam exemption, while the script differs.

## Completeness Checks
- [ ] **SIBLING**: Other places carrying the same stale wording are checked
