# Item Wear and Field Repair — Product Requirements

**Status**: ACTIVE (2026-12-30). Revision 6 records the FNV phase evidence for #8157. Fallout 3 remains wave 2.

**Tracking**: #8157 (parent), #8160 (Phase 0), #8159 (Phase 1), #8162 (Phase 2), #8161 (Phase 3), #8147 (perk hooks 48 and 68).

**Scope**: Weapons and armor lose condition with use and damage on Fallout: New Vegas, the player can repair items in the field (without a merchant or workbench) when the Jury Rigging perk (entry-point 48) applies, and entry-point 68 (Modify Item Damage) composes over condition damage. Merchants' repair prices, item destruction at zero condition, and condition on titles other than FO3/FNV are out of scope.

**Related**: this document states the *promise*; the designs below own the *how*. Every mechanism promised here has an owner in this table, or Phase 0 writes the missing design.

| Mechanism | Owning design |
|---|---|
| Item condition model and wear-on-use | [`hand-equipment.md`](../engine/hand-equipment.md) — item instances carry condition deltas; Phase 0 confirms the dedicated condition design |
| Field-repair action and Jury Rigging gate | [`hand-equipment.md`](../engine/hand-equipment.md) — repair is an item/action on instances; Phase 0 confirms the dedicated repair design |
| Hook composition for entry points 48 and 68 | [Perk Entry Points](perk-entry-points.md) |
| Item instances, equipped state and condition deltas | [Hand Equipment](../engine/hand-equipment.md) |
| Condition data on WEAP/ARMO records | [Plugin Loading](../engine/plugin-loading.md) |

Normative terms **MUST**, **SHOULD** and **MAY** have their RFC 2119 meanings, as in the related designs. Requirement IDs use the `IWR-` prefix.

## 1. Product thesis

Fallout 3 and New Vegas author item health on WEAP/ARMO records and degrade it with use: New Vegas loses a flat 0.2 item health per shot (`fDamageToWeaponValue` in `FalloutNV.esm`; fandom *Item condition*), armor degrades when an attack exceeds its Damage Threshold, and condition scales weapon damage and armor DT/DR (GECK *Weapon Damage Formula*). The Jury Rigging perk (*Has Jury Rigging*, entry point 48) accesses the broader repair lists, while *Modify Item Damage* (68) modifies the condition damage an equipped item takes (GECK *Entry Point*; `FalloutNV.esm` `JuryRigging`, `FullMaintenance`, `RegularMaintenance`, `BuiltToDestroy`). Players with Jury Rigging should be able to keep their gear serviceable without returning to a merchant or workbench, and mod authors should be able to add or retune wear and repair behavior through the same perk-entry-point mechanism the original game exposes.

One repair path serves vanilla, DLC and supported mod content: a condition model that degrades on use, a field-repair action gated by the Jury Rigging flag hook, and a Modify Item Damage hook that composes over condition damage. The perk catalog rows for hooks 48 and 68 move from Blocked (#8147) to Consumed.

The engine will **not** add merchant repair prices, will not destroy items at zero condition, and will not apply wear to titles that dropped condition (Skyrim) or use a different condition model (FO4) unless a later wave adds them.

## 2. Terminology

| Term | Meaning |
|---|---|
| **Item condition** | The 0–100% durability of a weapon or armor instance, authored as `health` on the WEAP/ARMO record and carried as a per-instance delta. |
| **Wear** | The reduction of an item's condition caused by player use (firing/swinging a weapon) or by taking damage (armor). |
| **Field repair** | Restoring an item's condition outside a merchant or workbench, gated by the Jury Rigging perk and consuming a similar donor item. |
| **Jury Rigging** | The Fallout: New Vegas perk that permits repairing an item with a similar (same-form-family) item, exposed through entry-point 48 *Has Jury Rigging*. |
| **Similar item** | A donor item the original game treats as interchangeable for repair of a given item (same base form or editor-kin); defined per item in Phase 0. |
| **Condition delta** | The per-instance modification of an item's authored condition, stored with the item instance. |

## 3. Core model

The Phase 0 survey predates #8147. “Today” in §§4–5 refers to that 2026-12-29 baseline.

| # | Item | Class | Today (2026-12-29) |
|---|---|---|---|
| 1 | Item condition on WEAP/ARMO records | authored value | `health: u32` parsed on WEAP/ARMO records (`crates/plugin/src/esm/records/items.rs:226`, "Health / condition durability (FO3/FNV/FO4; Skyrim dropped it)"). |
| 2 | Per-instance condition delta | runtime state | `ItemInstance.condition` holds authored Fallout equipment condition (`crates/core/src/ecs/resources/mod.rs:101`); `ItemStack.instance` points into `ItemInstancePool` (`inventory.rs:73`). |
| 3 | Wear on use | mechanic | Absent: firing consumes one ammo (`byroredux/src/combat/input.rs:129`, `remove_items(world, player, ammo, 1, None)`) but no condition wear is applied; taking damage applies no armor wear. |
| 4 | Field repair | mechanic | Absent: no repair action exists outside merchants/workbenches; no Jury Rigging gate. |
| 5 | Entry-point 48 *Has Jury Rigging* | perk hook | Blocked, system "field repair", owner #8147 (`crates/scripting/src/perk_entry_points/catalog.rs:145`). |
| 6 | Entry-point 68 *Modify Item Damage* | perk hook | Blocked, system "item wear", owner #8147 (`crates/scripting/src/perk_entry_points/catalog.rs:165`). |

### 3.1 Phase evidence for #8157 (2026-12-30)

The [Fallout ruleset](../engine/charal-fnv-fo3-ruleset.md#item-wear-and-field-repair--built-8147)
records the Phase 0 sources. `FalloutNV.esm` sets weapon wear to 0.2 health per shot.
Armor uses a separate 0.2 default per damaging hit (§10 Q1). GECK *Item Repair Formula*
and the three repair settings determine the gain. GECK *Entry Point* describes broader
repair lists for Jury Rigging. The same-class and shared-slot rules approximate those
lists (§10 Q2).

Run `cargo test -p byroredux --bin byroredux iwr_` against the synthetic FNV records in
[`item_condition.rs`](../../byroredux/src/item_condition.rs).

| Phase | Evidence |
|---|---|
| 1 | The condition reader defaults to full. Writes clamp at both bounds and isolate one copy without moving its equipped row. |
| 2 | A shot costs one round and 0.2/80 condition on the pistol. With weapon wear set to 0.8, a damaging hit still costs each 100-health armor piece 0.2/100 before hook 68. A blocked hit costs nothing. |
| 3 | The catalog test checks Consumed sites for 48 and 68. With Jury Rigging and Repair 50, a 20% pistol reaches 93.5% using an 80% class-matched donor. The direct `inv.repair <target> <donor>` path also accepts separate rows of the same form and consumes one spare. |

## 4. Goals and non-goals

### 4.1 Goals

- **IWR-G-001 — Weapon wear.** A weapon the player fires loses condition per shot, observable as a reduced instance condition after a shot (`IWR-WEAR-001`). Today: no wear is applied.
- **IWR-G-002 — Armor wear.** Armor the player wears loses condition when the player takes damage, observable as reduced instance condition after a hit (`IWR-WEAR-002`). Today: no wear is applied.
- **IWR-G-003 — Field repair.** A player with Jury Rigging can repair an item with a similar item anywhere, observable as restored instance condition after a repair action (`IWR-REPAIR-001`). Today: no field-repair action exists.
- **IWR-G-004 — Perk composition.** Entry-point 48 (*Has Jury Rigging*) gates field repair and entry-point 68 (*Modify Item Damage*) composes over condition damage, observable as the catalog rows moving to Consumed (`IWR-PERK-001`). Today: both are Blocked (#8147).

### 4.2 Non-goals

- **IWR-NG-001.** Merchant repair prices and repair-dialogue UI: out of scope; the field-repair action is direct and menu-free.
- **IWR-NG-002.** Item destruction at zero condition: deliberately not modeled; a worn item keeps functioning at reduced condition until a later wave decides otherwise.
- **IWR-NG-003.** Wear and repair on Oblivion, Skyrim, FO4, FO76 or Starfield: out of this wave; Skyrim dropped condition, FO4 uses a different condition model, and the other titles are not covered by this contract.

## 5. Requirements by area

### 5.1 Item condition model (`IWR-COND`)

- **IWR-COND-001.** Each WEAP/ARMO instance MUST carry a condition value derived from its authored record `health` plus its per-instance condition, reported through the item instance's condition reader. Today: authored `health` is parsed on ARMO and WEAP (`crates/plugin/src/esm/records/items.rs`), `ItemInstance.condition` stores the fraction (`crates/core/src/ecs/resources/mod.rs:101`), and `ItemStack.instance` (`inventory.rs:73`) points at the instance.
- **IWR-COND-002.** Condition MUST be clamped to [0, 100] after any wear or repair mutation. Today: no wear/repair path mutates condition, so the clamp is unexercised.

### 5.2 Wear on use (`IWR-WEAR`)

- **IWR-WEAR-001.** When the player fires a weapon, that weapon's condition MUST decrease by the load order's `fDamageToWeaponValue` (0.2 item health in `FalloutNV.esm`) divided by the weapon's authored health, composed through entry point 68. Today: firing consumes one ammo (`byroredux/src/combat/input.rs:129`) but applies no wear; verified against `FalloutNV.esm` `fDamageToWeaponValue = 0.2` and fandom *Item condition*.
- **IWR-WEAR-002.** When the player takes a damaging hit, each worn armor piece's condition MUST decrease by 0.2 item health divided by its authored health, composed through entry point 68. Today: taking damage applies no armor wear; fandom *Item condition* verifies armor degrades when an attack exceeds its DT, but no source pins an armor-specific per-hit amount, so 0.2 item health is the declared engine default (same as the weapon setting).

### 5.3 Field repair (`IWR-REPAIR`)

- **IWR-REPAIR-001.** A player who satisfies entry-point 48 (*Has Jury Rigging*) MAY repair an item with a similar item (same base form or editor-kin family: same weapon animation class or a shared armor biped slot), restoring the target's condition by the GECK *Item Repair Formula* — `((max(TIC, SIC) + fRepairMin + (fRepairMax − fRepairMin) × Repair skill / 100 + min(TIC, SIC) × fRepairScavengeMult) − TIC) × 10` with `TIC`/`SIC` on a 0–10 scale and the load order's `fRepairMin = 0.5`, `fRepairMax = 2.0`, `fRepairScavengeMult = 0.05` — capped at 100%, consuming the donor. Today: no repair action exists; verified against GECK *Item Repair Formula* and `FalloutNV.esm`'s three repair settings.
- **IWR-REPAIR-002.** Field repair SHOULD be available without opening a merchant or workbench menu, as a direct inventory action. Today: no such action exists.

### 5.4 Perk composition (`IWR-PERK`)

- **IWR-PERK-001.** Entry-point 48 (*Has Jury Rigging*) MUST gate field repair (the action is available iff the hook resolves true) and entry-point 68 (*Modify Item Damage*) MUST compose over the condition-damage amount, each moving its catalog row from Blocked (#8147) to Consumed with a `site:` pointing at the wear/repair call site. Today: both are Blocked (`crates/scripting/src/perk_entry_points/catalog.rs:145,165`).

## 6. Deliberate deviations and risks

| # | Original behaviour | Redux behaviour | Becomes redundant | Risk and its requirement |
|---|---|---|---|---|
| 1 | Wear and repair are part of a broader economy with merchant prices and item breaking at zero (UESP / GECK, cited) | Wear-on-use and field repair only; no merchant prices; items never break at zero | Merchant repair UI, item destruction | Wear rate or repair loss differs from the original, making gear degrade too fast or never — mitigated by `IWR-COND-002` clamping and the documented amounts; zero-condition behavior deferred to a later wave (IWR-NG-002). |

## 7. Per-game scope and acceptance

### 7.1 Per-game scope

| Game | In scope | Why / wave |
|---|---|---|
| Oblivion | no | Oblivion armor/weapons use condition but the issue and perk hooks are FO3/FNV; out of this wave. |
| Fallout 3 | yes (wave 2) | FO3 shares the condition system and Jury Rigging-equivalent repair; delivered after FNV wave 1. |
| Fallout: New Vegas | yes (wave 1) | The perk hooks (48, 68) and the issue (#8147) are FNV-specific; `game:fnv`. |
| Skyrim (LE / SE / AE) | no | Skyrim dropped condition/durability (`crates/plugin/src/esm/records/items.rs:571`). |
| Fallout 4 | no | FO4 uses a different condition model (weapon/armor health is not the FNV wear model); out of this wave. |
| Fallout 76 | n/a | No official mod support, no corpus; out of scope. |
| Starfield | n/a | No item-wear condition system in scope; out of scope. |

### 7.2 Acceptance

A scenario passes when:

1. `cargo test -p byroredux` filters `iwr_` (or the wear/repair test module names) pass: firing a weapon reduces its instance condition, taking damage reduces worn armor condition, and a Jury-Rigged player repairs with a similar item.
2. A `--bench-hold` + `byro-dbg` script (or `cargo test`) confirms the catalog rows for hooks 48 and 68 report Consumed with a wear/repair call site.
3. Each scenario names its data: a weapon/armor record with authored `health`, and (for wave 2 FO3) the Jury Rigging perk record; no mod or game files are checked in.

## 8. Metrics

| Metric | Definition | Granularity |
|---|---|---|
| Condition-wear events per play hour | wear mutations ÷ play hours | per game, per phase |
| Field-repair success rate | successful repairs ÷ repair attempts | per game, per phase |

Numbers live in ROADMAP.md's gameplay metrics table (one home).

## 9. Delivery sequence

**Phase 0 — Condition survey and decisions (no engine code).** Survey the parsed WEAP/ARMO `health` and `ItemInstance` delta model, catalog the wear/repair call sites, decide §10 Q1–Q3, and close the **Phase 0: verify** items (wear amounts, repair-loss, similarity rule). Exit: the §3 inventory table's "Today" column is dated and each verify item cites a source or a filed issue.

**Phase 1 — Item condition model.** Implement the clamped condition reader/writer over authored `health` + instance delta (`IWR-COND-001`, `IWR-COND-002`). Exit: `cargo test -p byroredux` condition-reader tests pass and condition is clamped to [0,100].

**Phase 2 — Wear on use.** Implement weapon per-shot wear and armor per-hit wear, gated so only the player's gear wears (`IWR-WEAR-001`, `IWR-WEAR-002`). Exit: a wear test fires a shot and takes a hit, asserting condition decreases by the authored amounts.

**Phase 3 — Field repair and perk composition.** Implement the field-repair action gated by entry-point 48 and compose entry-point 68 over condition damage; move catalog rows 48/68 to Consumed (`IWR-REPAIR-001`, `IWR-REPAIR-002`, `IWR-PERK-001`). Exit: the catalog rows report Consumed and a repair test restores condition while consuming a similar donor item.

Phase 1 depends on no milestone; Phase 2 depends on Phase 1; Phase 3 depends on Phase 2 and on Perk Entry Points M24.2 being ACTIVE.

## 10. Decisions required

1. **Q1 — Per-shot and per-hit wear amounts.** Recommended: author them from the WEAP/ARMO record where present, else a small per-game default; alternative: a single flat wear value for all items, consequence: less authorial fidelity but simpler to tune. Verified: `FalloutNV.esm` authors no per-shot field; its GMST `fDamageToWeaponValue` is 0.2 item health per shot.
**Decided** (2026-12-30): recommended — author from the WEAP/ARMO record where present, else a small per-game default; the verified New Vegas values are 0.2 item health per shot from `fDamageToWeaponValue` and 0.2 item health per damaging hit for armor.
2. **Q2 — Similar-item rule for Jury Rigging repair.** Recommended: donor shares the target's base form (same editor-kin family); alternative: donor matches by keyword or by the same `mod` lineage, consequence: broader or narrower donor pools. Verified: vanilla Jury Rigging groups roughly similar weapons and armors rather than requiring a copy.
**Decided** (2026-12-30): recommended — donor shares the target's base form (same editor-kin family); the engine treats same weapon animation class or a shared armor biped slot as the editor-kin family.
3. **Q3 — Whether zero-condition items become unusable.** Recommended: no (condition degrades but function continues), matching IWR-NG-002; alternative: yes (item breaks at 0), consequence: adds destruction/replacement economy and quest-impact risk.
**Decided** (2026-12-30): recommended — no (condition degrades but function continues, matching IWR-NG-002).

## 11. Document map

| Need | Go to |
|---|---|
| Item-condition design | [`hand-equipment.md`](../engine/hand-equipment.md) — Phase 0 confirms the dedicated condition design |
| Field-repair design | [`hand-equipment.md`](../engine/hand-equipment.md) — Phase 0 confirms the dedicated repair design |
| Hook composition and catalog states | [Perk Entry Points](perk-entry-points.md) |
| Live milestone state and published metrics | [ROADMAP.md](../../ROADMAP.md) |

## 12. Revision and review log

| Rev | Date | Change | Review |
|---|---|---|---|
| 1 | 2026-12-29 | First draft | — |
| 2 | 2026-12-30 | Review round 1 folded in: cite/verify original-engine wear-and-repair claim in §1 (M5); correct `ItemInstance` HEAD locations to `resources/mod.rs:101` / `inventory.rs:73` (M6); frame Q1 and Q2 as the owner's decisions (M12) | codex: revise |
| 3 | 2026-12-30 | Owner's §10 decisions recorded: Q1 recommended (author from WEAP/ARMO record), Q2 recommended (donor shares base form), Q3 recommended (no break at zero) | codex: revise |
| 4 | 2026-12-30 | Owner approved the PRD; Phase 0 verified wear, repair and similarity against the GECK and `FalloutNV.esm`; added tracking #8147 and moved PROPOSED → ACTIVE | owner: approved |
| 5 | 2026-12-30 | Tracking line lists the parent and phase issues (#8157 parent, #8160/#8159/#8162/#8161 phases) | codex: revise |
| 6 | 2026-12-30 | #8157 FNV phase evidence, per-copy condition, armor wear independent of weapon settings and same-form repair | codex: revise |
