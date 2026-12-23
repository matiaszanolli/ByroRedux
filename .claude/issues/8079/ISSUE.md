# #8079: TD4-2026-12-23-02: audit-tech-debt's own "Measured 2026-12-09" block misstates the file-size and dead-code baselines

Labels: low, documentation, doc-rot, tech-debt

From `docs/audits/AUDIT_TECH_DEBT_2026-12-23.md` (audit HEAD 77087f049; checked again at origin/main 77087f049 before filing: no commit has landed since the audit, so every finding is as audited).

- **Severity**: LOW (promote to MEDIUM if the next audit follows it: "production >2000: 2" and a combat.rs "live finding" send Dim 1 to a file that is gone)
- **Dimension**: 4
- **Location**: `.claude/commands/audit-tech-debt/SKILL.md:101-109` (baseline bullets), `:120-121`, `:11-12`
- **Status**: NEW
- **Description**: re-measured at 77087f049 (`baseline.txt`, `dim1_big.txt`, `prod_loc`):
  - `allow(dead_code)` "52 (52, the same files and counts)" is **64** now (+23%, over the 20% bar). The 12 new are not in the "Not debt" list:
    `byroredux/src/systems/gait.rs` 4, `systems/transition.rs` 4, `components/ai_anim.rs` 4, the allows landed in a462e3314 (2026-12-12) on files that 3a55822de (12-08, "stub modules for
    in-progress movement/animation features") added; they sit on items the schedule registers (`gait_selection_system`, `transition_system`), so the allows may
    be redundant now - a Dim 2/8 call, not decided here.
  - "production >2000 LOC: **2**" and the whole `byroredux/src/combat.rs` 2044 "newly crossed ... a live finding" bullet are false: the count is **1**
    (`shader_constants_data.rs` 3925, the skill says 3832, +2%). `byroredux/src/combat/` has no prod file over 527 lines (largest `common.rs` 527, `experience.rs` 460);
    `combat/tests.rs` 2473 is the test bucket. This is the skill's own stated premise, so it is a finding in the skill under audit, not only a ref.
  - "total-LOC >2000 bucket: 100 (102), the two above included" is **102** now and no longer includes `combat.rs`.
  - "#[ignore] 588" is 610 (+3.8%, fine); markers 43 and `unimplemented!/todo!` 0 are exact, and the 21 `XXXX` / 18 `HACK` / 4 other composition still holds.
  - `:11-12` "16 of 35 crate dirs unnamed ... on 2026-11-30" is a dated figure, but the same recipe against the current last report (2026-12-09) leaves **23 of 35** unnamed
    (audio bgsm bink2 binkaudio boot-request cxx-bridge debug-protocol debug-server debug-ui facegen fsr3-sys game-detect menuxml papyrus pex platform sdk settings-io sfmaterial terrain-height ui video xwma);
    `hkx` and `save` (named in its list) are now named. "No crate has been added since that report" still holds (`git log --diff-filter=A --since=2026-11-30 -- crates/*/Cargo.toml` empty).
- **Evidence**: see Measurements. Watch-list LOCs (merge.rs 1982->1983, app_step 1968, character.rs 1953->1952, buffer.rs 1929->1933, items.rs 1914->1943, physics `world/mod.rs` 1865->1906,
  volumetrics 1892, composite 1829->1833) are all within 3% - the stale facts are the counts and the combat bullet, not the watch list.
- **Suggested Fix**: re-run Phase 1 step 6 and rewrite the block (drop the combat.rs bullet, add the three new `allow(dead_code)` files to either the "Not debt" list or Dim 8, restate 1 / 102 / 64 / 610,
  and either re-date the crate-dir figure or compute it). Effort: small.

## Completeness Checks
- [ ] **SIBLING**: Same pattern checked in related files
