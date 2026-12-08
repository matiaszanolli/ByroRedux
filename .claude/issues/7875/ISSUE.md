# #7875 — ESM-2026-12-07-D5-02: Which of two same-named interiors from one plugin keeps the name is random per run

Labels: low, esm-plugin, bug

**Source**: `docs/audits/AUDIT_ESM_2026-12-07.md` · audited at `325a9f05f` · filed against `656a3d804`
**Check at filing**: The files named under Location are unchanged since the audit; the finding was not re-derived at filing.

- **Severity**: LOW
- **Dimension**: CELL/WRLD Walkers
- **Record / Sub-record**: `CELL` / `EDID`
- **Location**: `crates/plugin/src/esm/cell/index.rs:1045-1065` (`EsmCellIndex::merge_from`)
- **Description**: `merge_from` iterates the incoming `cells` `HashMap` and recomputes each key with `interior_cell_key`, ignoring the order the walker saw them in. The engine folds even the first plugin through `merge_from`, so whichever cell the hash iteration yields first takes the bare name. The doc says "The first holder keeps the name".
- **Evidence**: 200 parse-and-merge runs of a two-cell plugin: the bare name went to CELL `0x100` 107 times and to `0x200` 93 times.
- **Impact**: `--cell`, `coc` and a save reload by name can open a different cell from one launch to the next. No vanilla master has two same-named interiors in one file.
- **Related**: ESM-2026-12-07-D5-01
- **Suggested Fix**: merge in a defined order, for example sorted by (key is not the bare name, FormID), so the walker's holder keeps the name.

## Completeness Checks
- [ ] **SIBLING**: Same pattern checked in related files
- [ ] **TESTS**: A regression test (or the repaired gate) pins this specific fix

## Related findings from this suite
- ESM-2026-12-07-D5-01: #7829
