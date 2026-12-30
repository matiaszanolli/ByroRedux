# #8140 — Unarmed special moves (perk hooks 29, 61, 62, 64, 65, 66)

Labels: enhancement, low, gameplay, combat, game:fnv, game:fo3

A vanilla Fallout perk uses these entry-point hooks, and the engine has no calculation for them to modify. They are catalogued **Blocked** on this issue (PERK-HOOK-014 in `docs/prd/perk-entry-points.md`; split from #6657, criterion A5).

**Hooks**
- 29 *Has Paralyzing Palm* (`ParalyzingPalm`)
- 61 *Forward Power Attack* (`LegionAssault`)
- 62 *Back Power Attack* (`RangerTakedown`)
- 64 *Counter Attack* (`ScribeCounter`)
- 65 / 66 *Left / Right Power Attack* (`KhanTrick`)

**Missing**
The player has no special or directional unarmed attacks; nothing sets `HitEvent::power_attack` for the player.

**Done when** the mechanic exists, composes the hooks above, and their catalog rows are Consumed (`crates/scripting/src/perk_entry_points/catalog.rs`). Feature-sized work needs an approved PRD before implementation.
