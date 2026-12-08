# #7888 — PEX-2026-12-07-D3-04: Two references to decompiler files the rewrite removed

Labels: low, scripting, documentation, doc-rot

**Source**: `docs/audits/AUDIT_PAPYRUS_2026-12-07.md` · audited at `325a9f05f` · filed against `656a3d804`
**Check at filing**: The files named under Location are unchanged since the audit; the finding was not re-derived at filing.

- **Severity**: LOW
- **Dimension**: Decompiler Control Flow & Script Lowering
- **Untrusted-Input**: No
- **Location**: `crates/papyrus/src/ast.rs:275`; `byroredux/src/workspace_hygiene_tests.rs:877`
- **Description**: The `Expr::Is` doc cites `lift.rs` and `lower.rs`. The weak-source-cut guard still allowlists `crates/pex/src/decompile/boolean.rs`.
- **Evidence**: `ls crates/pex/src/decompile` shows `events, flow, function, mod, ops, script, tests, types`.
- **Impact**: Doc rot, and an allowlist entry that would silently exempt a new file of that name.
- **Suggested Fix**: Point the doc at `ops.rs` and drop the allowlist entry.

## Completeness Checks
- [ ] **SIBLING**: Same stale statement checked in other docs and comments
