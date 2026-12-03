# #6891 — XCT verify: which load door the original routes Sunny through (VCG02 stage 10)

GitHub: https://github.com/matiaszanolli/ByroRedux/issues/6891

Part of #6850, filed by Phase 0 (#6851). PRD [XCT-ROUTE-001](https://github.com/matiaszanolli/ByroRedux/blob/main/docs/prd/cross-cell-actor-travel.md#52-routing-through-load-doors-xct-route).

**Verify, in the original game:** when VCG02 reaches stage 10 (Sunny's "Sunny goes outside" line, `SunnyREF.evp` → `VCG02SunnyTravelOutside`), which door of `GSProspectorSaloonInterior` does `SunnyRef` (0x00104E85) leave through? When several load doors of a space lead toward a destination, is the original's choice the door nearest the actor, the shortest walk, or something else?

**Engine default until then:** the fewest doors, and at each hop the door nearest where the actor stands ([cross-cell-travel.md §2](https://github.com/matiaszanolli/ByroRedux/blob/main/docs/engine/cross-cell-travel.md)). Change `SpaceGraph::route` if the observation differs.

Needs the original game; not settled from documentation.
