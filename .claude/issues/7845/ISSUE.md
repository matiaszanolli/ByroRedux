# #7845 — PEX-2026-12-07-D2-02: Decompile cost is quadratic: the symbol map is rebuilt from every script variable for every function

Labels: medium, scripting, performance, bug

**Source**: `docs/audits/AUDIT_PAPYRUS_2026-12-07.md` · audited at `325a9f05f` · filed against `656a3d804`
**Check at filing**: The files named under Location are unchanged since the audit; the finding was not re-derived at filing.

- **Severity**: MEDIUM
- **Dimension**: Decompiler Index & Expressions
- **Untrusted-Input**: Yes
- **Location**: `crates/pex/src/decompile/function.rs:97-133` (`FnCx::new`); second path `crates/pex/src/decompile/flow.rs:166-177` + `:245-247` (`uses`)
- **Description**: `FnCx::new` inserts all `object.variables` into a fresh `HashMap`, cloning and lower-casing each, once per function body. Variables and functions are independent counts. Separately, `short_circuit` scans every operand of the temporary's next mention, so many merges that all point at one long var-arg call are also quadratic.
- **Evidence**: Release build, through `parse` + `decompile_script` (parse stays under 4 ms):
  ```
  variables = functions = 2,000 -> 0.38 s;  8,000 -> 6.3 s;  16,000 (698 KB file) -> 26.5 s
  merges / var-arg padding 5,000/200,000 -> 0.32 s;  20,000/800,000 (1.7 MB file) -> 6.0 s
  ```
- **Impact**: A mod script stalls the thread that attaches scripts for a cell. Vanilla scripts are far too small to notice.
- **Related**: R4; #5878, #5683, #3938 (closed instances of the same class). `r4_large_functions_cost_near_linear_time` uses single large functions and cannot see it.
- **Suggested Fix**: Build the lower-cased variable index once per object and look up params and locals in a per-function overlay. For `uses`, record read positions in the `mentions` index instead of rescanning the operand list.

## Completeness Checks
- [ ] **SIBLING**: Same pattern checked in related files
- [ ] **LOCK_ORDER**: If a RwLock scope changes, TypeId-sorted acquisition is preserved
- [ ] **TESTS**: A regression test (or the repaired gate) pins this specific fix
