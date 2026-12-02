# #7061: M66 Phase 3: Fallout 4 graph doors and a Starfield census

https://github.com/matiaszanolli/ByroRedux/issues/7061

State: open
Labels: enhancement, gameplay, game:fo4

Part of #7057. PRD [§9 Phase 3](https://github.com/matiaszanolli/ByroRedux/blob/main/docs/prd/door-runtime.md#9-delivery-sequence), wave 3. Depends on Phase 2 (#7060); Fallout 4's doors move through the Phase 1 sequence class (decision Q3).

## Acceptance Criteria
- [ ] The Fallout 4 `DOOR` record, its flags and sounds decode onto the door component, and a Fallout 4 sequence door opens on activation (the census finds 161 of 164 door bases author `Open` / `Close` sequences).
- [ ] A Starfield census row in the Phase 0 tool's output (census only, no runtime).
- [ ] Exit: a Fallout 4 live leg of `door-runtime.sh` opens a sequence door, or the phase is withdrawn with the census figure that shows why.
