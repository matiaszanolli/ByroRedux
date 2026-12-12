# #8032: INC-05: issues were closed without their work

Labels: high, tech-debt, bug

From the incremental audit of `b83efe25f..c17604a3e` (2026-12-12), finding INC-05.

- **Severity**: HIGH
- **Dimension**: tracker
- **Location**: GitHub; closing documents under `docs/audits/`
- **Status**: NEW
- **Changed in**: closed by hand on 2026-12-12, no closing commit
- **Description**:

| Issue | What is missing |
|---|---|
| #7760, #7761, #7762, #7763 | No retail trace. #7761's own comment says the interim rule is wrong. |
| #7661, #7662, #7664 | No retail trace; last comments say unsettled or half settled. |
| #7659 | No Starfield research code exists. |
| #7952 | `absent_fields` is written, never read, and holds empty strings; the log code is what broke the build. |
| #7953 | The commit says option 1 (refuse the load) was chosen. No code refuses, and LMC-SAV-002 still says the load MUST NOT be refused. |
| #7458 | Needs evidence; got a comment and two placeholder tests that do not compile. |
| #7428 | The closing document says its criteria are "not yet met". |
| #8015 | Its child issues #8016 to #8022 are all open. |
| #7995 | Neither suggested fix was made; only wording changed. |

- **Evidence**: issue timelines show no closing commit; the criteria are unticked. `d5e77e983` also cites #7760, #7761 and #7762 for unrelated settings work.
- **Impact**: open obligations, one of them about save safety, drop out of the backlog.
- **Suggested Fix**: reopen them. #7656 was also closed with a "Still open" list in its last comment; later slices may cover it, which I did not verify.

## Notes
- #8014 and #7973 are open and are not part of this list.

## Completeness Checks
- [ ] **SIBLING**: Other issues closed the same day checked for the same gap
