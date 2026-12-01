# #7699 AI-1-06: `PackRecord`'s `active_package` is a second, production-dead package selector whose doc still says it is "the only package selector"

**Labels**: low,ai,esm-plugin,tech-debt,test-gap,bug

From `docs/audits/AUDIT_AI_2026-12-01.md` (`/audit-ai`, audit HEAD 1a5317489).

- **Severity**: LOW
- **Dimension**: 1 (tech debt in the selection path)
- **Location**: `crates/plugin/src/esm/records/misc/pack.rs:1003-1040` (`active_package`), tests at `:1628-1650`, `:2456-2470`, `:2717-3290`; production selector `byroredux/src/npc_spawn/package_flags.rs:232-248` (`scan_with_flags`)
- **Status**: NEW
- **Trigger**: n/a (maintenance).
- **Description**: `active_package` is `pub` and re-exported (`records/mod.rs:101`) but has no non-test caller; the ambient driver selects through `select_active_package` → `scan_with_flags`. The doc on `active_package` ("This is the *only* package selector (#3042)") has been false since the flag scan landed. About thirty `active_package_is_*` tests pin the dead copy's priority/schedule/condition behaviour, so a change to the real selector is not covered by them, and a reader looking for "the selector" (the skill text names `active_package` too) lands on the wrong one. This is the duplicated-logic shape the repo's own rule warns against.
- **Evidence**: `grep -rn "active_package(" byroredux crates` → only `pack.rs` tests and `ai_package.rs` `select_active_package` (different fn).
- **Impact**: none at runtime; test-confidence and reader-trap risk.
- **Related**: #3042 (deleted the dead wrappers, left this).
- **Suggested Fix**: either delete `active_package` and move its priority/schedule/condition tests onto `scan_with_flags`, or make `scan_with_flags` call a shared schedule predicate; fix the doc either way.

---

## Completeness Checks
- [ ] **SIBLING**: Same pattern checked in the related movers / producers / consumers named above
- [ ] **LOCK_ORDER**: If a query or resource scope changes, TypeId-sorted acquisition and the system's declared `Access` are preserved
- [ ] **SAVE**: If a saved component's shape or a NOT_SAVED reason changes, the registry, `FORMAT_MAJOR` rule and completeness guards are updated
- [ ] **TESTS**: A regression test pins this specific fix
