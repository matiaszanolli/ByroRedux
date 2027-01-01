# Door Runtime PRD §3 overstates built door state coverage

Source: https://github.com/matiaszanolli/ByroRedux/issues/8186
State: open
Label: documentation

The §3 inventory says every in-cell door receives `TwoStateActivator` at spawn. At HEAD, `attach_door` returns before inserting the component unless the model has both authored `Open` and `Close` sequences, and `DoorMotion` only has the `Sequence` variant. The no-motion snap remains pending in Phase 1 (#7059), so the current-state sentence overstates coverage.

## Acceptance criteria

- [ ] Update the §3 inventory to describe the sequence-backed subset accurately at HEAD.
- [ ] Link the implementation status to the Door Runtime design's Phase 1 status and avoid presenting pending snap support as built.
- [ ] Run `python3 scripts/check-prd-conformance.py docs/prd/door-runtime.md --strict` and retain a passing gate.

Related: #7057, #7059.
