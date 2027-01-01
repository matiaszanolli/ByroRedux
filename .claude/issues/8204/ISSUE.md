# AI-2026-12-31-D3-03: An arrived traveler can still walk to a seat while talking to the player

[GitHub issue #8204](https://github.com/matiaszanolli/ByroRedux/issues/8204) · medium, ai, gameplay, bug, dialogue

The inner loop skips the speaker. The scheduled wrapper then runs a separate seating pass for arrivals, which can take another step or snap to a free marker during the conversation.

### Trigger
FNV-style Travel, same cell, any hour. Start dialogue with a Traveled actor whose chair has a free marker outside snap distance. This can occur when the available marker changes. No reload required.

### Location
`byroredux/src/systems/travel.rs:417–423,759–765,780–812` (`travel_system_inner`, `make_travel_system`, `seat_arrived_travelers`)

### Evidence
`audit_probe_dialogue_holds_travel_seat_approach` — The existing hold test calls the inner test wrapper. The probe calls `make_travel_system` with the speaker at x=0 and the free marker at x=210. After 0.1 seconds the speaker is at x=10.

### Impact
The NPC can walk away while speaking, even though the normal Travel step is paused.

### Suggested Fix
Exclude the current speaker from the arrival pass and test the scheduled wrapper through dialogue close. Verify that the actor can then finish seating.

### Related
#7852. D3-02 concerns a separate door transition. This failure requires no hop or fade.

## Audit source
AI-2026-12-31-D3-03 · 3 (locomotion and dialogue) · `docs/audits/AUDIT_AI_2026-12-31.md` at `c8e3042f9` (audited code). The named probes ran in a disposable checkout. They are synthetic fixtures outside the repository test suite.

## Completeness Checks
- [ ] **SIBLING** — Test speaker holds through the scheduled wrapper and the arrival pass.
- [ ] **LOCK_ORDER** — Preserve TypeId-sorted acquisition if lock scopes change.
- [ ] **TESTS** — Add a regression test for the trigger and expected outcome above.
