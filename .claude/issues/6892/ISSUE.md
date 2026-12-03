# #6892 — XCT verify: how long an unwatched Travel takes in the original

GitHub: https://github.com/matiaszanolli/ByroRedux/issues/6892

Part of #6850, filed by Phase 0 (#6851). PRD [XCT-OFF-001](https://github.com/matiaszanolli/ByroRedux/blob/main/docs/prd/cross-cell-actor-travel.md#53-offscreen-arrival-xct-off).

**Verify, in the original game:** time an actor's Travel to a reference in another space while its cell is not loaded (the player elsewhere). Low-process actors are processed about every 120 seconds ([GECK: GetActorProcessingLevel](https://geck.uesp.net/wiki/GetActorProcessingLevel)). How does that bound the trip? Does it take the walk time, a multiple of the processing interval, or arrive at once?

**Engine default until then (Q1):** route length ÷ walk speed, in game time ([cross-cell-travel.md §4](https://github.com/matiaszanolli/ByroRedux/blob/main/docs/engine/cross-cell-travel.md)).

Needs the original game.
