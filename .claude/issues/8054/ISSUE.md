# #8054: TOOL-2026-12-14-D4-01: The JsonUtil index bound is per segment, so nested indices still allocate without limit

Labels: high, scripting, safety, bug

From the tooling audit of 2026-12-14 (`docs/audits/AUDIT_TOOLING_2026-12-14.md`), finding TOOL-2026-12-14-D4-01, audited at 3b37cac28. Run against `ValueDoc::set_path` in a throwaway worktree. The worst case at the 4 KiB string limit is arithmetic and was not run.

- **Severity**: HIGH (same impact as #7821, filed HIGH; reaching it now takes a deliberately built path)
- **Dimension**: Boot Handoff & Persistence
- **Exposure**: modder (any loaded mod script calling a `JsonUtil.SetPath*` function)
- **Location**: `crates/scripting/src/json_util.rs:298-335` (`ValueDoc::set_path`)
- **Origin**: residual of closed #7821
- **Description**: `set_path` refuses a path if any single index is `>= MAX_PATH_INDEX` (838,860). Nothing bounds the total across one path or one document. Each `[838859]` segment below the first creates a fresh array and resizes it to 838,860 elements. The `SetPath` natives pass the script's path through unchecked.
- **Evidence**:
  ```rust
  if segments.iter().any(|segment| matches!(segment, Segment::Index(index) if *index >= MAX_PATH_INDEX)) {
      return false;
  }
  // ... then, once per index segment:
  if array.len() <= index {
      array.resize(index + 1, Json::Null);
  }
  ```
  Probe: the 26-character path `.a[838859][838859][838859]` returned `true` and created 2,516,580 elements of 32 bytes (about 80 MB). By arithmetic, a path at the 4 KiB script-string limit holds about 511 such segments, about 13 GB from one call. That size was not run.
- **Impact**: One script call can exhaust memory and get the engine killed. Separate calls on different members (`.k0[838859]`, `.k1[838859]`, …) accumulate the same way. The 4 MiB check in `save` runs after the memory is allocated.
- **Related**: #7821. `a_path_index_past_the_bound_is_refused_untouched` only tries single indices.
- **Suggested Fix**: Bound the total padding (for example, refuse when the sum of `index + 1` over the path exceeds `MAX_PATH_INDEX`) and consider a per-document element budget. Add a nested-index case.

## Completeness Checks
- [ ] **SIBLING**: `SetRawPathValue` and `SetPathArray` reach the same `set_path`; check the other path operations too
- [ ] **TESTS**: A regression test pins this specific fix
