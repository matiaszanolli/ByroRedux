# #7821 — SCR-2026-12-07-D7-01: A JsonUtil path index sizes an array with no bound

Labels: high, scripting, safety, bug

**Source**: `docs/audits/AUDIT_SCRIPTING_2026-12-07.md` · audited at `325a9f05f` · filed against `656a3d804`
**Check at filing**: Cited code spot-checked at filing; the reported condition is still present.

- **Severity**: HIGH
- **Dimension**: 7 — Provider / Extender Layer
- **Location**: `crates/scripting/src/json_util.rs:314` (`set_path`; the index is parsed in `parse_path`, line 137)
- **Untrusted-Input**: Yes
- **Description**: `.a[N]` parses `N` as any `usize`, and `set_path` calls `array.resize(index + 1, Json::Null)`. `MAX_RESIZE` (500) applies only to the list-resize natives. Reached from the `SetPath*Value`, `SetPathArray`, `SetRawPathValue` and `ClearPathIndex` natives.
- **Evidence**: `set_path(".a[2000000000]")` aborts with "memory allocation of 144000000072 bytes failed". `set_path(".a[18446744073709551615]")` panics with "attempt to add with overflow" at line 314.
- **Impact**: One script call with a bad or computed index kills the engine. Smaller large values allocate gigabytes without failing.
- **Related**: D7-02
- **Suggested Fix**: Refuse an index beyond a fixed bound (or more than a bounded step past the current length) and use `checked_add`.

## Completeness Checks
- [ ] **SIBLING**: Same pattern checked in related files
- [ ] **LOCK_ORDER**: If a RwLock scope changes, TypeId-sorted acquisition is preserved
- [ ] **TESTS**: A regression test (or the repaired gate) pins this specific fix
