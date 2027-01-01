# Split compound Door Runtime PRD requirements into single observables

Source: https://github.com/matiaszanolli/ByroRedux/issues/8187
State: open
Label: documentation

Several requirement IDs combine independent behaviors, contrary to PRD rule R1. Examples:
- DRT-STATE-003 combines same-session default-state restoration with saved-state restoration.
- DRT-ACT-001 combines activation toggling with the policy for input during a transition.
- DRT-MOVE-001 combines authored sequences with graph-event motion.

## Acceptance criteria

- [ ] Split these independent behaviors into separately identified requirements, or narrow the existing IDs and add IDs for the remaining behavior.
- [ ] Give each requirement one observable acceptance check.
- [ ] Keep the phase and cross-document references aligned with the revised IDs.
- [ ] Run `python3 scripts/check-prd-conformance.py docs/prd/door-runtime.md --strict` and retain a passing gate.

Related: #7057, #7059.
