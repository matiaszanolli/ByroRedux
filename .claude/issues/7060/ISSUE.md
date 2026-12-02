# #7060: M66 Phase 2: Skyrim door flags, sounds and live leg

https://github.com/matiaszanolli/ByroRedux/issues/7060

State: open
Labels: enhancement, gameplay, game:skyrim

Part of #7057. PRD [§9 Phase 2](https://github.com/matiaszanolli/ByroRedux/blob/main/docs/prd/door-runtime.md#9-delivery-sequence), wave 2: Skyrim (LE / SE / AE). Depends on Phase 1 (#7059); the graph runtime it uses is M47.2's `ObjectAnimationGraph`.

## Acceptance Criteria
- [ ] Skyrim doors move through the Phase 1 sequence class (the census finds 92 of 99 in-cell door bases author `Open` / `Close` sequences and no door a behaviour graph); a test over a Skyrim door model.
- [ ] The Skyrim `DOOR` flags (`Automatic`, `Hidden`, `Minimal Use`, `Sliding`, `Do Not Open in Combat Search`) and the `SNDR` open / close / loop sounds decode onto the door component (DRT-REC-001, -002).
- [ ] DRT-DX-001: `door.state [<entity>]` prints, for the entity or for every in-cell door in the cell, its base form, state, default state, lock, flags, motion class with its sequence, event or swing parameters, and its sounds; a command test per motion class.
- [ ] Exit: `door-runtime.sh skyrim_se` opens a sequence door and a locked door stays shut.
