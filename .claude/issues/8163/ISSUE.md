# #8163: Ammunition Case Recovery — Phase 0: Ammo survey and decisions

[GitHub issue](https://github.com/matiaszanolli/ByroRedux/issues/8163) · State at fetch: open · Labels: enhancement, low, game:fnv, character

## Phase 0 — Ammo survey and decisions (no engine code)

Child of parent issue #8158 — [Ammunition Case Recovery PRD](../prd/ammo-case-recovery.md).

Surveys ammo consumption on fire (`byroredux/src/combat/input.rs:129`), the ammo item/stack model, and the Story Manager RNG; decides §10 Q1–Q2; closes the **Phase 0: verify** items (base recovery chance, perk modifiers).

Exit: the §3 inventory table's "Today" column is dated and each verify item cites a source or a filed issue.

## Acceptance Criteria

- Survey ammo consumption on fire and the ammo item/stack model (`AMR-RECOVER-001`)
- Survey the Story Manager RNG (`AMR-RECOVER-002`)
- Decide §10 Q1–Q2 (base case-recovery chance, perk modifier stacking) (`AMR-PERK-001`)
- Each **Phase 0: verify** item cites an external source (UESP / GECK) or is filed as a separate issue (M5, R3)
