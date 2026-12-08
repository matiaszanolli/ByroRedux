# #7846 — PAR-D1-2026-12-07-01: The loose `.mat` graph walk is quadratic in the file's object count

Labels: medium, import-pipeline, performance, game:starfield, bug

**Source**: `docs/audits/AUDIT_PARSERS_2026-12-07.md` · audited at `325a9f05f` · filed against `656a3d804`
**Check at filing**: The files named under Location are unchanged since the audit; the finding was not re-derived at filing.

- **Severity**: MEDIUM
- **Dimension**: Size Discipline
- **Location**: `byroredux/src/asset_provider/material/loose_mat.rs`, `LooseGraph::{roots,chain,references}` and `apply_layer_graph`; reached from the `.mat` arm of `byroredux/src/asset_provider/material/merge.rs`
- **History**: NEW (introduced with the layer-graph read, 0703305f4 / #7421)
- **Trigger Input**: an `Objects` array with N objects that have no `ID` (each counts as a root) whose `Parent` names one object that names itself, or any long `Parent` chain.
- **Description**: `roots()` returns every object without an `ID`, with no limit. `chain()` is bounded by `take(self.objects.len())`, so a cyclic `Parent` walks N steps. `apply_layer_graph` walks the whole chain of every root several times (alpha settings, `OpacitySourceLayer`, `LayerID` references, root texture sets). The cost is N x N. The cycle bound ends the walk but does not bound the work.
- **Evidence**: a probe compiled the unchanged `loose_mat.rs` and called `parse_loose_mat` (release build):

  | objects | file size | time |
  |---|---|---|
  | 1,000 | 15 KB | 73 ms |
  | 4,000 | 60 KB | 1.18 s |
  | 16,000 | 240 KB | 18.6 s |

- **Impact**: a mod's `.mat` of a few hundred KB stalls cell loading for tens of seconds, and about 1 MB for minutes. The merge runs on the loading path and the loose decode is not memoised, so each merge of a shape naming the file pays again. Vanilla ships no loose `.mat`; only crafted or broken input triggers it.
- **Related**: #6243 (a loose-tree hang, MEDIUM), #5396 (the loose decoder).
- **Suggested Fix**: take one root (the database stores one) or cap the object and root counts, and give `chain()` a small fixed depth such as the compiled path's `MAX_PARENT_DEPTH` 64.

## Completeness Checks
- [ ] **SIBLING**: Same pattern checked in related files
- [ ] **TESTS**: A regression test (or the repaired gate) pins this specific fix
