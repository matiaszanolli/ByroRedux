# AI-2026-12-31-D2-02: Linked Travel reaches a chair and skips seating

[GitHub issue #8200](https://github.com/matiaszanolli/ByroRedux/issues/8200) · medium, ai, gameplay, bug, game:skyrim

The walk resolves an actor's linked target, but the arrival gather checks only the literal target field.

### Trigger
Skyrim-style Travel tree, any active hour, same cell, reachable free chair at a keyword-linked destination, a sit clip installed. No save or stream required.

### Location
`byroredux/src/npc_spawn/ai_package/tree.rs:291–296` (`leaf_behavior`), `byroredux/src/systems/travel.rs:445–452, 508–515, 780–790` (`travel_system_inner`, `seat_arrived_travelers`)

### Evidence
`audit_probe_linked_travel_takes_the_chair` — The linked traveler acquired Traveled and failed the Seated assertion. LinkedReference constructs `target_form_id`=None. The local `target_form_id` resolves through `linked_package_reference` and `resolve_travel_reference` aims at the piece's nearest sit marker. On Traveled the `filter_map` evaluates behavior.`target_form_id`? and drops this actor every tick. `linked_travel_waits_then_walks_to_the_authored_marker` ends before arrival. The positive seating test supplies a literal reference.

### Impact
Traveled can be true without Seated for the same chair that a direct Travel would use.

### Suggested Fix
Carry the resolved furniture identity into arrival, preserving Travel's frozen target semantics. Exercise linked Travel through arrival and a subsequent tick.

### Related
9c4394621, #7818. Independent of the marker height question.

## Audit source
AI-2026-12-31-D2-02 · 2 (procedures) · `docs/audits/AUDIT_AI_2026-12-31.md` at `c8e3042f9` (audited code). The named probes ran in a disposable checkout. They are synthetic fixtures outside the repository test suite.

## Completeness Checks
- [ ] **SIBLING** — Compare literal and keyword-linked Travel through arrival.
- [ ] **LOCK_ORDER** — Preserve TypeId-sorted acquisition if lock scopes change.
- [ ] **TESTS** — Add a regression test for the trigger and expected outcome above.
