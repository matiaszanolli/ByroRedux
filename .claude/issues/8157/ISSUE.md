# #8157: Item Wear and Field Repair

State: open
Labels: enhancement, low, game:fnv, character

## Parent issue — Item Wear and Field Repair

Tracks the [Item Wear and Field Repair PRD](../prd/item-wear-field-repair.md) (ACTIVE). Implements wear-on-use and field repair for Fallout: New Vegas, composing perk entry points 48 (*Has Jury Rigging*) and 68 (*Modify Item Damage*).

Phases:
- Phase 0 — Condition survey and decisions (no engine code)
- Phase 1 — Item condition model
- Phase 2 — Wear on use
- Phase 3 — Field repair and perk composition

Requirement IDs: IWR-COND-001/002, IWR-WEAR-001/002, IWR-REPAIR-001/002, IWR-PERK-001.
Perk catalog rows 48 and 68 move from Blocked (#8147) to Consumed.

## Acceptance Criteria

- The §3 inventory table's "Today" column is dated and each verify item cites a source or a filed issue (IWR-COND-001, IWR-COND-002)
- A wear test fires a shot and takes a hit, asserting condition decreases by the authored amounts (IWR-WEAR-001, IWR-WEAR-002)
- The catalog rows for hooks 48 and 68 report Consumed with a wear/repair call site; a repair test restores condition while consuming a similar donor item (IWR-REPAIR-001, IWR-REPAIR-002, IWR-PERK-001)
