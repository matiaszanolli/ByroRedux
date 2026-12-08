# #7851 — RT-3: One of three Atomic Wrangler gamblers never reaches its seat

Labels: medium, ai, game:fnv, bug

**Source**: `docs/audits/AUDIT_RUNTIME_2026-12-07.md` · audited at `325a9f05f` · filed against `656a3d804`
**Check at filing**: Observed by running the engine at `325a9f05f`; the gate was not re-run at filing. `d20818e7c` has since changed gait and system-schedule code, so reproduce first.

- **Severity**: MEDIUM
- **Dimension**: Smoke gate (AI)
- **Location**: `byroredux/src/systems/find_package.rs` and the walk it drives
- **Game / Cell**: FNV, `FreesideAtomicWrangler`
- **Baseline / Current**: 3 of 3 seated, "passed twice" (`f5746dd57`, 11-28) / 2 of 3 in 3 runs
- **Description**: Gambler REFR 0011F957 keeps `FindProgress { target: 38, done: false }` and never logs `sat down`.
- **Evidence**: Still true after a 40 s wait in a diagnostic copy. `pack.ambient` shows a navmesh path with 11 cached waypoints, and the actor sits near (2520, 13916, -2765).
- **Impact**: A furniture Find can walk indefinitely.
- **Related**: RT-2. Range `f5746dd57..325a9f05f`, not bisected.
- **Suggested Fix**: Trace the walk of that actor to furniture 38; check for a blocked-without-progress state.

## Completeness Checks
- [ ] **SIBLING**: Same pattern checked in related files
- [ ] **LOCK_ORDER**: If a RwLock scope changes, TypeId-sorted acquisition is preserved
- [ ] **TESTS**: A regression test (or the repaired gate) pins this specific fix

## Related findings from this suite
- RT-2: #7818
