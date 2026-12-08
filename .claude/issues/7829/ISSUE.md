# #7829 — ESM-2026-12-07-D5-01: A load door into the second of two interiors that share an editor ID loads the first

Labels: medium, esm-plugin, bug

**Source**: `docs/audits/AUDIT_ESM_2026-12-07.md` · audited at `325a9f05f` · filed against `656a3d804`
**Check at filing**: The files named under Location are unchanged since the audit; the finding was not re-derived at filing.

- **Severity**: MEDIUM
- **Dimension**: CELL/WRLD Walkers
- **Record / Sub-record**: `CELL` / `EDID`, `REFR` / `XTEL`
- **Location**: `crates/plugin/src/esm/cell/index.rs:1199-1202` (`locate_refr`); consumers `byroredux/src/cell_loader/transition.rs:324`, `byroredux/src/cell_loader/load.rs:451-456` (`find_interior_cell`), `crates/plugin/src/esm/cell/spaces.rs:36-41`
- **History**: NEW (introduced with LMC-REC-011, d3b8acb4a / ea92b885d)
- **Description**: LMC-REC-011 keeps both cells by giving the second one the map key `cell_<formid>`. `locate_refr` finds the correct cell by that key, then returns `CellRef::Interior { editor_id: &cell.editor_id }` and drops the key. The transition turns this into `TransitionDestination::Interior { editor_id }`, and `find_interior_cell` looks the lower-cased name up in the cell map, which holds the first cell. The doc on `interior_cell_key` (index.rs:358-364) says "every FormID lookup (doors, XTEL, `cell_by_form_id`) reaches both", which is not true for doors. `space_of_refr` also keys by name, so `SpaceGraph` merges the two cells into one space. `cell_loader/created.rs:34` and `cell_loader/relocated.rs:211` record the same name for created and moved references.
- **Evidence**: synthetic two-cell plugin through the real parse and lookup (values hexadecimal):
  ```
  cell map: [("cell_00000200", 200), ("playerhome", 100)]
  refr 00002000 is in CELL 00000200; locate_refr says 'PlayerHome', which loads CELL 00000100
  space_of_refr: Some(Interior("playerhome")) vs Some(Interior("playerhome"))
  ```
- **Impact**: with two mods (or one mod and the base game) naming an interior alike, the door of the second puts the player in the first cell, at coordinates taken from the second. Official load orders only duplicate test cells with no incoming doors (FO4 `testtony`, `testcory01`; FO3 `testphil`; none on FNV, Skyrim, Oblivion), so only mod content is affected. `--cell cell_<formid>` still reaches the second cell.
- **Related**: ESM-2026-12-07-D5-02
- **Suggested Fix**: carry the cell-map key in `CellRef::Interior` (`interior_cell_key_of_refr` already returns it) and use it for loading, `SpaceKey` and the created/relocated records. Add a door test beside the existing shared-name tests.

## Completeness Checks
- [ ] **SIBLING**: Same pattern checked in related files
- [ ] **TESTS**: A regression test (or the repaired gate) pins this specific fix

## Related findings from this suite
- ESM-2026-12-07-D5-02: #7875
