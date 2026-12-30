# #8143 Thrown weapons and the player's explosions (perk hooks 59, 72)

State: OPEN
Labels: enhancement, low, gameplay, combat, game:fnv

A vanilla Fallout perk uses these entry-point hooks, and the engine has no calculation for them to modify. They are catalogued **Blocked** on this issue (PERK-HOOK-014 in `docs/prd/perk-entry-points.md`; split from #6657, criterion A5).

**Hooks**
- 59 *Modify Throwing Velocity* (`HeaveHo`, `LooseCannon`)
- 72 *Adjust Explosion Radius* (`SplashDamage`)

**Missing**
The player cannot throw a weapon, and a projectile's explosion is not modelled (`systems/projectiles.rs`); only mines placed in world data explode.

**Done when** the mechanic exists, composes the hooks above, and their catalog rows are Consumed (`crates/scripting/src/perk_entry_points/catalog.rs`). Feature-sized work needs an approved PRD before implementation.
