# #7822 — SCR-2026-12-07-D7-02: JContainers deep copy and JSON export recurse without a depth bound

Labels: high, scripting, safety, bug

**Source**: `docs/audits/AUDIT_SCRIPTING_2026-12-07.md` · audited at `325a9f05f` · filed against `656a3d804`
**Check at filing**: Cited code spot-checked at filing; the reported condition is still present.

- **Severity**: HIGH
- **Dimension**: 7 — Provider / Extender Layer
- **Location**: `crates/scripting/src/jcontainers.rs:342` (`deep_copy`) and `:502` (`object_json`, behind `to_json`)
- **Untrusted-Input**: Yes
- **Description**: Both walk the object graph by recursion. `__reference|<path>` links let a flat JSON file describe a chain as long as its object count, so the parser's own nesting limit does not apply.
- **Evidence**: A 3,948,870-byte file (under the 4 MiB bound) of 140,000 flat maps chained by references reads successfully (140,001 objects). `JValue.deepCopy` then overflows the stack, and so does `JValue.writeToFile`.
- **Impact**: A mod data file, or a script that nests containers in a loop, aborts the process.
- **Related**: `JArray.addFromArray(a, a)` (`fragment/vm/natives/jcontainers.rs:582`) doubles an array per call with no element cap; not probed.
- **Suggested Fix**: Walk with an explicit stack, or cap the depth and decline past it. Add an element budget to the heap.

## Completeness Checks
- [ ] **SIBLING**: Same pattern checked in related files
- [ ] **LOCK_ORDER**: If a RwLock scope changes, TypeId-sorted acquisition is preserved
- [ ] **TESTS**: A regression test (or the repaired gate) pins this specific fix
