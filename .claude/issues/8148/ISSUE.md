# #8148 — Ammunition case recovery (perk hook 57)

Labels: enhancement, low, gameplay, inventory, game:fnv

A vanilla Fallout perk uses these entry-point hooks, and the engine has no calculation for them to modify. They are catalogued **Blocked** on this issue (PERK-HOOK-014 in `docs/prd/perk-entry-points.md`; split from #6657, criterion A5).

**Hooks**
- 57 *Modify Chance for Ammo Item* (`HandLoader`, `VigilantRecycler`)

**Missing**
Firing spends a round and returns no case; `AMMO`'s casing fields are decoded and unused.

**Done when** the mechanic exists, composes the hooks above, and their catalog rows are Consumed (`crates/scripting/src/perk_entry_points/catalog.rs`). Feature-sized work needs an approved PRD before implementation.
