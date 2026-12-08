# #7812 — PEX-2026-12-07-D3-01: A merge variable marked at the end of an `else` block is never unmarked, so later assignments to it vanish

Labels: high, scripting, bug

**Source**: `docs/audits/AUDIT_PAPYRUS_2026-12-07.md` · audited at `325a9f05f` · filed against `656a3d804`
**Check at filing**: Cited code spot-checked at filing; the reported condition is still present.

- **Severity**: HIGH
- **Dimension**: Decompiler Control Flow & Script Lowering
- **Untrusted-Input**: Yes
- **Location**: `crates/pex/src/decompile/ops.rs:165-181` (`define`), `crates/pex/src/decompile/flow.rs:218-224` (`merge_ahead`), `flow.rs:292-293` (the only removal)
- **Description**: `define` marks a plain variable as `forced` (temporary-like) when `merge_ahead` sees a merge starting at `ip + 1`. `merge_ahead` looks up to the end of the **function** (`self.n`), while `short_circuit` only folds up to the end of the current **block** (`hi`). When the write is the last instruction of an `else` block (which has no closing `jmp`), the block ends before the jump. The pending value is flushed as a bare expression, the outer block lowers the jump as an ordinary `if`, and the name stays in `forced`. Every later write to it in that function is then held as a "temporary" and emitted without its target.
- **Evidence**: Hand-built `.pex` run through `parse` and `decompile_script`. Source shape: `If c: DoA() Else: b = x EndIf` / `If b: b = Other() EndIf` / `b = c`.
  ```
  If c
    ExprStmt self.DoA()
  Else
    ExprStmt x            <- was `b = x`
  If b
    ExprStmt self.Other() <- was `b = Other()`
  ExprStmt c              <- was `b = c`, unrelated and later
  ```
  The same happens when the variable is a script variable (`::isOpen_var`). The compiler does emit the first half of this shape: 6,670 of 13,337 vanilla `else` blocks end without a `jmp`, and 11 end by writing a variable that the next instruction tests (for example `startstopscenetriggerscript.OnTriggerEnter`, `bDoWork`). It only becomes the bug when the following `if` body does nothing but recompute that variable.
- **Impact**: Silent loss of state writes. The VM treats a bare expression statement as a no-op (`call_statement` in `crates/scripting/src/fragment/vm/interp.rs`), and its checker accepts one, so the script runs and does the wrong thing.
- **Related**: D3-02; R8; #5638.
- **Suggested Fix**: Give `define` the current block end and mark the variable only when the jump at `ip + 1` and its target are inside it. Add the probe shape above as an R8 test.

## Completeness Checks
- [ ] **SIBLING**: Same pattern checked in related files
- [ ] **LOCK_ORDER**: If a RwLock scope changes, TypeId-sorted acquisition is preserved
- [ ] **TESTS**: A regression test (or the repaired gate) pins this specific fix
