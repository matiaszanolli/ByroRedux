# #7543: FO4-2026-11-29-D4-01: the FO4 Story Manager real-data pin has failed since the RNAM 1/24 fix

Labels: low,esm-plugin,legacy-compat,game:fo4,test-gap,bug

From the Fallout 4 audit of 2026-11-29 (`docs/audits/AUDIT_FO4_2026-11-29.md`, not committed yet). Audited at 042bdf374.

- **Severity**: LOW
- **Dimension**: 4 (FO4 ESM real-data pin; the decoder is shared, owner `/audit-esm` or `/audit-scripting`)
- **Location**: `crates/plugin/tests/parse_real_esm.rs:6674` (`story_manager_fo4_dialect_floor`, doc comment near line 6600); `docs/engine/story-manager.md:710`
- **Status**: NEW. No open issue; #5386 and #5366 are closed and neither covers the test. It predates this window (a621d5352, 2026-10-09), so the 2026-11-10 audit missed it too.
- **Description**: a621d5352 (#5386) made the decoder divide `SMQN.RNAM` by 24, following xEdit's `wbFloat(RNAM, 'Hours until reset', cpNormal, False, 1/24)`. That commit changed the parser and `story-manager.md`, not this `#[ignore]`d test, which still counts pool entries with `reset_hours == 4320.0` (the raw stored value). The doc still says "first `RNAM` 4320.0h" and names this test as the floor.
- **Evidence**: run by name, it panics at the final assertion with `left: 0, right: 1`. A raw read of `Fallout4.esm` `SMQN 00249E50` (`MinutemenRecruitmentPostMin02`) gives 14 `NNAM` and one `RNAM` with raw float 4320.0, which the current decoder reads as 180.0 hours. All earlier assertions in the test pass.
- **Impact**: no runtime defect. The FO4 dialect floor is red, and because it is ignored no gate shows it. It cannot flag a later regression in this tail while it already fails.
- **Related**: #5386, #5366.
- **Suggested Fix**: assert `reset_hours == 180.0`, and correct the "4320.0h" / "180-day window" wording in the test comments and `story-manager.md` (4320 raw is 180 hours).

**Checked before filing (042bdf374):** The test still compares against raw 4320.0, and `docs/engine/story-manager.md` confirms the stored float is hours x 24. The failing run was made during the audit and not repeated.

## Completeness Checks
- [ ] **SIBLING**: Same pattern checked in related files
- [ ] **TESTS**: A regression test pins this specific fix
