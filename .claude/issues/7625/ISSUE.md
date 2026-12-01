# #7625: MODS-D4-01: Conformance rule 2 passes a mod whose own report lists unsupported and unserved script calls

Labels: medium, legacy-compat, bug

> Filed from the mod-support audit report `AUDIT_MODS_2026-11-30.md` (audited at `12831ea37`; the report is not committed at filing time, so this issue carries the whole finding).

## Pre-filing check
A second reader tried to disprove this against committed code before filing. Result: **CORRECTED**.

HEAD lmc-conformance.py judge_preflight fails only on a missing preflight/root or non-empty 'unclassified'; a synthetic root with an Unsupported D4 call and a served:false catalog_call returned (True,'D4 13'). The runner docstring and PRD LMC-DX-003 both describe rule 2 as classification only.

### Correction (this overrides the finding text below where they differ)

**Missing context.** The weaker behaviour is also what is written elsewhere: the runner's docstring and PRD LMC-DX-003 ("Rule 2 is the same headless run's `--preflight`: every item the mod's root ships must be classified by the catalog") describe rule 2 as classification only. The defect is that this narrower check is recorded as a §7.3 rule 2 `pass`; the fix has to either implement §7.3's rule or reword LMC-DX-003 / the docstring and stop recording a full `pass`.

Re-verified with a synthetic preflight root (an `Unsupported` D4 call plus a `served: false` catalog call gives `(True, 'D4 13')`). The McmRecorder counts (13 calls, 2 unserved catalog calls) come from the audit's own run and were not re-measured.

## Finding

- **Severity**: MEDIUM
- **Verification (audit)**: **Reproduced** by running the runner's `judge_preflight` on a real preflight report.
- **Dimension**: Conformance Corpus & Gates
- **Location**: `scripts/lmc-conformance.py:253-275` (`judge_preflight`)
- **Status**: NEW as a claim defect. The requirement is an unchecked box in #6671, but the PRD's LMC-DX-001 note says the conformance runner now measures rule 2
- **Mechanism**: S4, S5 (LMC-DX-003, §7.3 rule 2)
- **Game**: Skyrim shown; the rule is the same for FNV
- **Description**: §7.3 rule 2 requires that preflight report no unsupported script call, host method or record construct that the catalog does not already list as D5. `judge_preflight` fails only when the root's `unclassified` list is non-empty. It names D5 calls in the pass detail and never looks at a call's `compatibility` or at `catalog_calls[].served`.
- **Evidence**: McmRecorder's real preflight JSON has 13 `calls[]` entries that are `Unsupported` under S5 with disposition D4, and two `catalog_calls` with `served: false` (`Form.SetName`, `Quest.GetQuest`) that do not appear in `calls[]` at all. Calling the runner's own `judge_preflight` on that JSON returns `(True, 'D1 42, D4 263, D5 11; catalogued D5: IsKeyPressed, RegisterForMenu, UnregisterForMenu')`. The runner's self-test covers only a D5 call and an unclassified file.
- **Impact**: a corpus mod can pass rule 2, and so count towards a mechanism going D1, while calls it makes are unsupported.
- **Trigger Conditions**: any mod whose own files are all classified and whose scripts make a call outside what is served.
- **Related**: MODS-D2-01, MODS-D2-02 (the call verdicts rule 2 would have to read are themselves wrong today, so fix those first).
- **Suggested Fix**: fail rule 2 on any unserved or unsupported call whose disposition is not D5, reading the extender catalog's `served` field, with a self-test case for each.

## Completeness Checks
- [ ] **SIBLING**: Same pattern checked in related files, catalog rows and games
- [ ] **TESTS**: A regression test pins this specific fix
