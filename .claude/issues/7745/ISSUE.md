# #7745 TOOL-D3-02: Retaining departed rows lets a package pass its row cap in play, after which every save is refused

Labels: medium,tech-debt,save-load,bug

From the tooling audit of 2026-12-05 (`docs/audits/AUDIT_TOOLING_2026-12-05.md`), audited at 456c9647a. Found by reading the code; not reproduced at run time.

- **Severity**: MEDIUM (no further saves; the trigger needs a very large footprint)
- **Dimension**: SDK Contract
- **Exposure**: modder (and the player of that mod)
- **Location**: `crates/sdk/src/component.rs` (`apply_batch`, row budget); `byroredux/src/extensions/persist.rs` (`retain_departed_rows`, `validate_saved_state`, `capture_saved_state`)
- **Status**: NEW (the in-session path arrives with e97f7640a, the #7593 fix)
- **Description**: `max_rows_per_principal` (65,536) is enforced twice with different counts. `apply_batch` counts live rows only. `retain_departed_rows` moves a departed reference's rows into `retained_rows`, which frees that budget and has no bound of its own. Save capture merges retained and live rows and validates the total against the same cap.
- **Evidence**: `existing_rows = self.rows.keys().filter(owner == principal).count()` (live only), against `*principal_rows > limits().max_rows_per_principal → Err(RowBudgetExceeded)` over every saved row. The save command reports "extension-state snapshot failed".
- **Impact**: Once live plus retained rows exceed the cap, every write has been accepted but every save fails for the rest of the session. A guest has no command that removes a row. Loading an older save recovers. Whether a real package reaches 65,536 (schema, reference) pairs is unmeasured.
- **Related**: #7593, #7652
- **Suggested Fix**: Count retained rows toward the principal's budget at write time, or give them a documented cap of their own that does not fail the capture.

## Completeness Checks
- [ ] **SIBLING**: Same pattern checked in related files
- [ ] **TESTS**: A regression test pins this specific fix
