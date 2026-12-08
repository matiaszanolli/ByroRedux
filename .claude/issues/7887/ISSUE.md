# #7887 — PEX-2026-12-07-D3-03: The decompiler's behavioural reference outputs are gone, so the acceptance gate cannot run

Labels: low, scripting, bug, test-gap

**Source**: `docs/audits/AUDIT_PAPYRUS_2026-12-07.md` · audited at `325a9f05f` · filed against `656a3d804`
**Check at filing**: The files named under Location are unchanged since the audit; the finding was not re-derived at filing.

- **Severity**: LOW
- **Dimension**: Decompiler Control Flow & Script Lowering
- **Untrusted-Input**: No
- **Location**: `docs/clean-room-pex.md` §Acceptance; `crates/pex/examples/pex_golden.rs`
- **Description**: The brief calls the recorded outputs "the behavioural specification" and keeps them, with `sources.txt`, under `/mnt/data/tmp/pex-golden/`. That directory does not exist. The unit tests and the smoke gate do not compare output, so a decompiler change (including a fix for the findings above) has no corpus-wide fidelity check.
- **Evidence**: `ls /mnt/data/tmp/pex-golden` reports no such directory.
- **Impact**: Behaviour drift in any of 52,128 recorded scripts would go unnoticed.
- **Related**: D3-01, D3-02.
- **Suggested Fix**: Before touching `decompile/`, re-record with `pex_golden record` from this HEAD (no `parse` or `decompile` change since the accepted `982d74dc0`) into a durable, uncommitted location, and write the source list next to it.

## Completeness Checks
- [ ] **SIBLING**: Same pattern checked in related files
- [ ] **TESTS**: A regression test (or the repaired gate) pins this specific fix
