# #7813 — PEX-2026-12-07-D3-02: `v = a` / `If v` / `v = b` on a non-Bool variable is folded into `v = a && b`

Labels: high, scripting, bug

**Source**: `docs/audits/AUDIT_PAPYRUS_2026-12-07.md` · audited at `325a9f05f` · filed against `656a3d804`
**Check at filing**: Cited code spot-checked at filing; the reported condition is still present.

- **Severity**: HIGH
- **Dimension**: Decompiler Control Flow & Script Lowering
- **Untrusted-Input**: Yes
- **Location**: `crates/pex/src/decompile/flow.rs:183-224` (`merge_target`, `merge_ahead`), `crates/pex/src/decompile/ops.rs:167-169`
- **Description**: The plain-variable merge test checks the jump pattern only. It does not check that the variable is Bool (the only type an `&&` / `||` result can be stored in without a cast), nor that the writes are the compiler's `cast`. The compiler jumps directly on object variables, so an ordinary authored `if` that advances a reference matches.
- **Evidence**: Hand-built `.pex` for `r = GetLinkedRef()` / `If r: r = r.GetLinkedRef() EndIf` / `r.Activate()`, with `r` declared `ObjectReference` (and again with `Int`):
  ```
  Assign r = (self.GetLinkedRef() And r.GetLinkedRef())
  ExprStmt r.Activate()
  ```
  2,103 vanilla conditional jumps test a non-Bool variable directly, so the jump form is real compiler output.
- **Impact**: A fabricated `&&`. The VM evaluates it to `Value::Bool` and stores that into the reference local, so every later call on `r` has the wrong receiver. For a Bool variable the fold is equivalent to the `if`, so only non-Bool types are wrong.
- **Related**: D3-01.
- **Suggested Fix**: Require the variable's declared type to be Bool before marking it. No vanilla script holds such a fold today, so corpus output should not move.

## Completeness Checks
- [ ] **SIBLING**: Same pattern checked in related files
- [ ] **LOCK_ORDER**: If a RwLock scope changes, TypeId-sorted acquisition is preserved
- [ ] **TESTS**: A regression test (or the repaired gate) pins this specific fix
