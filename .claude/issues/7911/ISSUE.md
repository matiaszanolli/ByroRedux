# #7911 — SPT-2026-12-07-D3-04: The audit-speedtree skill has a first step that runs no tests and a stale panic-guard statement

Labels: low, speedtree, documentation, doc-rot, tech-debt

**Source**: `docs/audits/AUDIT_SPEEDTREE_2026-12-07.md` · audited at `325a9f05f` · filed against `656a3d804`
**Check at filing**: The files named under Location are unchanged since the audit; the finding was not re-derived at filing.

- **Severity**: LOW
- **Dimension**: TREE→Billboard Wiring (audit infrastructure)
- **Location**: `.claude/commands/audit-speedtree/SKILL.md:237` and `:294`
- **Description**: Dim 3's first step is `cargo test -p byroredux vanilla_tree -- --ignored`. The two gates are not `#[ignore]`, so it runs 0 tests and reports success. Line 294 says "the inline and loose routes have no such guard"; since `cb7775da3` `grow_waiting` goes through `grow_jobs`, so every route has the `catch_unwind` guard (`exal-trees.md` §4.4 says so).
- **Evidence**: With `--ignored`: `0 passed; 4873 filtered out`. Without it: 3 passed.
- **Impact**: An audit following the skill can report the corpus resolvers green without running them.
- **Related**: #7799
- **Suggested Fix**: Drop `-- --ignored` and update the guard sentence.

## Completeness Checks
- [ ] **SIBLING**: Same stale statement checked in other docs and comments
