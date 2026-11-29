# Oblivion: exterior CELLs without XCLC are skipped with all their references (30 cells, 1,242 placements)

https://github.com/matiaszanolli/ByroRedux/issues/7452

Follow-up to #2909. That fix stopped an XCLC-less nested exterior CELL from overwriting the worldspace persistent CELL by **skipping** it. The skipped cell's contents are lost. #2909 also named the other option, filing such a cell at its implied grid.

## What happens
`parse_wrld_children_inner` (`crates/plugin/src/esm/cell/wrld.rs`, "Skipping nested exterior CELL ... without XCLC") sets `current_cell = None`, so none of the cell's child groups are read into any bucket of the cell index.

## Measured on the installed base masters (2026-11-28, uncommitted scripts over the raw files)
| Master | Skipped exterior CELLs | With placed references | Placed references (REFR / ACHR / ACRE) |
|---|---:|---:|---:|
| Oblivion.esm | 30 | 16 | 1,242 |
| Fallout3.esm, FalloutNV.esm, Skyrim.esm (SE), Fallout4.esm | 0 | 0 | 0 |

Among the 16 with references, the worldspaces include `OblivionMQKvatch`, `MQ14OblivionWorld`, `MS13CheydinhalOblivionWorld`, `DreamWorld`, `DreamWorld02`, `MS37World` and `DABoethiaRealm`. Their names suggest quest content; I have not loaded any of them in the engine. Others are developer test worlds.

The tree part of the loss is reproducible with a checked-in tool: `cargo run -p byroredux-plugin --release --example dump_tree_stats` reports 90 `.spt` references in cells the walker does not keep (`crates/spt/docs/tree-record-census.md`).

## Evidence for the implied grid being (0, 0)
- All 30 cells are nested under exterior block (0, 0), sub-block (0, 0).
- The positions of all 1,242 references fall in grid square (0, 0) (`floor(x / 4096)`, `floor(y / 4096)`).
- In the 16 worldspaces whose skipped cell has references, no other CELL authors `XCLC` (0, 0), so filing it there would collide with nothing.

**Not established:** no external source for how the original engine treats a missing `XCLC` is cited here. The UESP Oblivion CELL format page lists `XCLC` as the grid of exterior cells and, in the line found, says nothing about its absence. Not checked: whether these cells also carry `LAND` or `PGRD`, and DLC plugins.

## Acceptance Criteria
- [ ] The treatment of a nested exterior CELL without `XCLC` is settled, with an external source cited or the in-data evidence above recorded as the basis.
- [ ] If it is filed at (0, 0): a real-data test pins that one named skipped cell (plugin, FormID, EditorID) loads with its references.
- [ ] The #2909 guard still holds: the worldspace persistent CELL keeps its references (the `ICMarketDistrict` `0002C12B` test).
- [ ] An XCLC-less cell can never overwrite a cell that authors the same grid.
