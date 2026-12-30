# #8147 — Item wear and field repair (perk hooks 48, 68)

Labels: enhancement, low, gameplay, inventory, game:fnv

A vanilla Fallout perk uses these entry-point hooks, and the engine has no calculation for them to modify. They are catalogued **Blocked** on this issue (PERK-HOOK-014 in `docs/prd/perk-entry-points.md`; split from #6657, criterion A5).

**Hooks**
- 48 *Has Jury Rigging* (`JuryRigging`)
- 68 *Modify Item Damage* (`FullMaintenance`, `RegularMaintenance`, `BuiltToDestroy`)

**Missing**
Weapons and armor do not wear with use, and there is no field repair.

**Done when** the mechanic exists, composes the hooks above, and their catalog rows are Consumed (`crates/scripting/src/perk_entry_points/catalog.rs`). Feature-sized work needs an approved PRD before implementation.
