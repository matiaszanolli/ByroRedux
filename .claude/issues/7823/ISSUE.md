# #7823 — SCR-2026-12-07-D6-01: The schematic workbench reader builds an unbounded tree from `SCDA`

Labels: high, scripting, safety, game:fo3, game:fnv, bug

**Source**: `docs/audits/AUDIT_SCRIPTING_2026-12-07.md` · audited at `325a9f05f` · filed against `656a3d804`
**Check at filing**: Cited code spot-checked at filing; the reported condition is still present.

- **Severity**: HIGH
- **Dimension**: 6 — Legacy ObScript
- **Location**: `crates/scripting/src/obscript_schematics.rs:363` (`Reader::body`), with recursive `Drop` of `Node`/`Expr`, `only_bookkeeping` (line 271) and `conjuncts` (line 280)
- **History**: NEW (`d2fc10dfc`, 2026-12-05)
- **Untrusted-Input**: Yes
- **Description**: The reader tracks open `if`s on a heap stack, so building never overflows, but the result nests as deeply as the bytecode does and is dropped and walked recursively. The other two ObScript readers cap nesting at 32. `recognize` runs on the script of every Fallout 3 / New Vegas activator when the recipe catalog is built, whether or not it is a workbench.
- **Evidence**: Probe calling `recognize`: a `GameMode` block of nested `if 1` / `endif` returns `None` at depth 1,000 and 4,000; at depth 200,000 (2.8 MB of `SCDA`) the process aborts with "has overflowed its stack" (debug build).
- **Impact**: A crafted plugin aborts the engine at load. It needs an `XXXX`-extended `SCDA`, which the editor would not produce, so accidental triggering is unlikely.
- **Related**: —
- **Suggested Fix**: Return `None` past `MAX_OBSCRIPT_VM_NESTING` open `if`s, and bound the expression stack depth the same way.

## Completeness Checks
- [ ] **SIBLING**: Same pattern checked in related files
- [ ] **LOCK_ORDER**: If a RwLock scope changes, TypeId-sorted acquisition is preserved
- [ ] **TESTS**: A regression test (or the repaired gate) pins this specific fix
