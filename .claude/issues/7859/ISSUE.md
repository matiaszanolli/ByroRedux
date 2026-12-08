# #7859 — SPT-2026-12-07-D3-01: The stream coordinator grows the same tree variant again for every cell of a dispatch

Labels: medium, speedtree, terrain-exterior, performance, bug

**Source**: `docs/audits/AUDIT_SPEEDTREE_2026-12-07.md` · audited at `325a9f05f` · filed against `656a3d804`
**Check at filing**: The files named under Location are unchanged since the audit; the finding was not re-derived at filing.

- **Severity**: MEDIUM
- **Dimension**: TREE→Billboard Wiring (generated route)
- **Location**: `byroredux/src/cell_loader/references/tree_geometry.rs:272-288` (`grow_cell_variants`), `byroredux/src/streaming/pre_parse.rs:915-925`
- **Description**: `grow_cell_variants` skips a variant only if its key is in the request's `cached_keys` snapshot. That snapshot is frozen when the request is queued, and `stream_initial_radius` queues the whole radius with one snapshot. Models avoid repeating work across a dispatch through the `batch_keys` memo (#3670); tree variants are never checked against it or added to it. So each cell reads, parses and grows every record and seed it places, even when an earlier cell of the same batch already did.
- **Evidence**:
  ```rust
  let jobs = variant_jobs(preview, index, references, archives, &|key| {
      cached_keys.contains(key)   // no batch_keys
  });
  ```
  Measured with the real parser, `placement_seed` and `grow_variant` on Oblivion `tamriel`, centre −8,6, radius 12 (the TREE-GEN-032 fixture, default radius):

  | | Once per variant | As dispatched |
  |---|---:|---:|
  | Variants grown | 160 | 7,724 |
  | Parse and growth CPU time | 78 ms | 4,070 ms |
  | Mesh bytes (32 B per vertex, 4 B per index) | 47 MiB | 2,566 MiB |

  The coordinator waits for each cell's `tree_growth` job, one job per cell and serial inside it, before it sends the payload. The main thread caches the first copy and drops each later one when the next payload replaces `GrownTreeVariants`.
- **Impact**: Preview on only. About 4 s of serial generation is added to an initial exterior load, against a PRD §8.1 limit of 500 ms (TREE-GEN-026; the CPU figure is not a live load-time measurement). The payload channel is unbounded (`streaming/mod.rs`), so duplicate geometry queues in host memory whenever the coordinator outruns the budgeted apply. 2,566 MiB is the ceiling if nothing is applied first; the live peak was not measured.
- **Related**: #3670, #862, #7448, #7450 (Phase 4, forests)
- **Suggested Fix**: Give `variant_jobs` the batch memo: skip a key the memo holds and record each key it grows. A cache miss caused by a dropped payload already has a fallback (`grow_waiting`).

## Completeness Checks
- [ ] **SIBLING**: Same pattern checked in related files
- [ ] **TESTS**: A regression test (or the repaired gate) pins this specific fix
