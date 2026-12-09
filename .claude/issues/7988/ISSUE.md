# #7988: TD3-2026-12-09-10: The engine index and design-doc status headers lag the code in four places

Labels: low, tech-debt, documentation, doc-rot

From `docs/audits/AUDIT_TECH_DEBT_2026-12-09.md` (audit HEAD b83efe25f; checked again at origin/main bb9a258f6 before filing: unchanged files carry over, changed files were re-read).

- **Severity**: LOW
- **Dimension**: 3 Stale docs
- **Location**: `docs/engine/index.md` (no rows for `radiance-cache.md`, `locomotion-baseline.md`, `xwma-phase0-findings.md`;
  `:73` worker-pool row); `docs/engine/stream-boundary-state-continuity.md:3`; `docs/engine/worker-pool.md:3`
- **Status**: NEW (the status guard `engine_index_agrees_with_design_status_headers` covers six pages only)
- **Age**: radiance-cache.md 2026-12-07, locomotion-baseline.md 2026-12-02, xwma-phase0-findings.md 2026-11-24
- **Effort**: trivial
- **Description**:
  - Three `docs/engine/*.md` files have no index row (`for f in docs/engine/*.md` against `index.md`). Other docs link all three.
  - `stream-boundary-state-continuity.md` is "PROPOSED (2026-08-23). No code lands from this document by itself". The
    design is built: `byroredux/src/cell_loader/stream_snapshot.rs` (1 389 lines, "Design authority" is this doc) and a dozen
    `Fix #` commits through #7857 (2026-12-09) edit it. The index row also says PROPOSED.
  - `worker-pool.md` header is "DRAFT (2026-12-07); Phases 1 to 4 built"; `index.md:73` says "DRAFT (2026-12-06)", and the PRD and ROADMAP say SHIPPED 2026-12-07.
- **Evidence**: see above; `git log -6 -- docs/engine/stream-boundary-state-continuity.md`.
- **Impact**: An auditor reading the index treats a built subsystem as unbuilt, and cannot find the cache design from it.
- **Suggested Fix**: Add the three rows; set the stream-boundary status to what is built; align the worker-pool row with its header.

## Completeness Checks
- [ ] **SIBLING**: Same pattern checked in related files
- [ ] **TESTS**: If a guard can see this class, extend it in the same commit
