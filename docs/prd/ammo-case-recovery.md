# Ammunition Case Recovery — Product Requirements

**Status**: ACTIVE (2026-12-30). Revision 6 updates §3 with the implementation evidence from #8148 and §7.2 with deterministic firing tests for #8158. Revision 4 records the owner's approval and the Phase 0 verification against the GECK and `FalloutNV.esm`.

**Tracking**: #8158 (parent), #8163 (Phase 0), #8165 (Phase 1), #8164 (Phase 2), #8148 (perk hook 57).

**Scope**: When the player fires a weapon in Fallout: New Vegas, a spent casing may be recovered as an ammo item with a base chance, modified by entry-point 57 (Modify Chance for Ammo Item) through the HandLoader and VigilantRecycler perks; the catalog row for hook 57 moves from Blocked (#8148) to Consumed. Ammo manufacture/reloading, case types beyond the authored ammo item, and titles other than FO3/FNV are out of scope.

**Related**: this document states the *promise*; the designs below own the *how*. Every mechanism promised here has an owner in this table, or Phase 0 writes the missing design.

| Mechanism | Owning design |
|---|---|
| Ammo consumption on fire and case-recovery roll | [Ammunition case recovery](../engine/charal-fnv-fo3-ruleset.md#ammunition-case-recovery--built-8148) |
| Hook composition for entry point 57 | [Perk Entry Points](perk-entry-points.md) |
| Ammo item records and instance stacks | [Plugin Loading](../engine/plugin-loading.md), [Hand Equipment](../engine/hand-equipment.md) |

Normative terms **MUST**, **SHOULD** and **MAY** have their RFC 2119 meanings, as in the related designs. Requirement IDs use the `AMR-` prefix.

## 1. Product thesis

Fallout: New Vegas `AMMO` records author a recoverable casing form and a *Consumed Percentage* (GECK *Ammo*: "the object type, and the percentage odds, that will be randomly created in the user's inventory every time the weapon is fired"; `FalloutNV.esm` gives `Ammo9mm` casing `0x00140ADD` at 25% and `Ammo308` casing `0x00140AA5` at 40%). Hand Loader and Vigilant Recycler each author a Multiply-2.0 entry on entry point 57 *Modify Chance for Ammo Item*, conditioned on the weapon's skill type (Guns 41 and Energy Weapons 34), so the chance is per-ammo and perk-composed (GECK *Entry Point*; `FalloutNV.esm` `HandLoader`, `VigilantRecycler`). Players running ammo-scarce builds and mod authors adding recovery-tuned perks should see the casing-recovery mechanic behave as the original game exposes it through the entry-point hook.

One recovery path serves vanilla, DLC and supported mod content: firing consumes one ammo, a recovery roll decides whether a casing returns as an ammo item, and entry-point 57 composes over the recovery chance. The perk catalog row for hook 57 moves from Blocked (#8148) to Consumed.

The engine will **not** model separate case types, reloading benches, or ammo manufacture, and will not apply case recovery to titles without an ammo-casing concept unless a later wave adds them.

## 2. Terminology

| Term | Meaning |
|---|---|
| **Spent casing** | The ammo item returned to the player's inventory when a recovery roll succeeds after a shot. |
| **Case-recovery chance** | The probability that firing a weapon returns its ammo as a recoverable item; base chance authored per weapon/ammo, modified by entry-point 57. |
| **HandLoader / VigilantRecycler** | Fallout: New Vegas perks that modify the ammo-case-recovery chance, exposed through entry-point 57 *Modify Chance for Ammo Item*. |
| **Ammo consumption** | The removal of one round of ammo from the player's inventory on each shot (`remove_items(world, player, ammo, 1, None)` at HEAD). |

## 3. Core model

The Today column records the state at HEAD on 2026-12-30, verified against #8148 and the [GECK and FalloutNV.esm survey](../engine/charal-fnv-fo3-ruleset.md#ammunition-case-recovery--built-8148).

| # | Item | Class | Today |
|---|---|---|---|
| 1 | Ammo consumption on fire | mechanic | [`fire_player_gun`](../../byroredux/src/combat/input.rs) spends one round and calls `recover_spent_casing` only after `player_shot` succeeds. |
| 2 | Case-recovery roll | mechanic | [`recover_spent_casing`](../../byroredux/src/ammo_recovery.rs) rolls the composed percentage with [`StoryManagerRng::unit_inclusive`](../../crates/scripting/src/story_manager.rs). A win adds one casing through `fragment::add_items`. |
| 3 | Entry-point 57 *Modify Chance for Ammo Item* | perk hook | [Catalog row 57](../../crates/scripting/src/perk_entry_points/catalog.rs) reports Consumed at `byroredux/src/ammo_recovery.rs::recover_spent_casing`. [HandLoader and VigilantRecycler](../../crates/scripting/tests/perk_entry_points_real_data.rs) multiply the chance by 2 for Guns (41) and Energy Weapons (34) respectively, using weapon tab 1. |
| 4 | Ammo item records / stacks | authored data | [`parse_ammo`](../../crates/plugin/src/esm/records/items.rs) reads the casing form and percentage from `AMMO.DAT2` (GECK *Ammo*, `FalloutNV.esm` Ammo9mm → `0x00140ADD` at 25%, Ammo308 → `0x00140AA5` at 40%). [`Inventory::count_of`](../../crates/core/src/ecs/components/inventory.rs) counts rounds and casings separately. |

## 4. Goals and non-goals

### 4.1 Goals

- **AMR-G-001 — Case recovery on fire.** When the player fires a weapon, a recovery roll MAY return the spent ammo as a casing item to the player's inventory, observable as an ammo stack appearing after a shot (`AMR-RECOVER-001`).
- **AMR-G-002 — Perk composition.** Entry-point 57 (*Modify Chance for Ammo Item*) MUST compose over the base recovery chance through the HandLoader/VigilantRecycler perks, moving its catalog row from Blocked (#8148) to Consumed with a `site:` at the recovery call site (`AMR-PERK-001`).
- **AMR-G-003 — Deterministic, seedable recovery.** The recovery roll MUST use the session's deterministic RNG so replays and byro-dbg scripts are reproducible (`AMR-RECOVER-002`).

### 4.2 Non-goals

- **AMR-NG-001.** Ammo manufacture, reloading benches, and case-type distinctions: out of scope; one casing = one ammo item.
- **AMR-NG-002.** Case recovery for NPCs/companions: out of scope; the roll applies to the player's shots only.
- **AMR-NG-003.** Case recovery on Oblivion, Skyrim, FO4, FO76 or Starfield: out of this wave; the hook and issue are FNV-specific (`game:fnv`).

## 5. Requirements by area

### 5.1 Ammo recovery (`AMR-RECOVER`)

- **AMR-RECOVER-001.** When the player fires a weapon that consumes ammo, the engine SHOULD roll the ammo's authored `DAT2` consumed percentage (0–100; the load order's per-ammo chance, e.g. 25% for `Ammo9mm`) and, on success, add the ammo's authored `DAT2` casing form to the player's inventory when both are non-zero.
- **AMR-RECOVER-002.** The roll MUST be drawn from the session's deterministic RNG (`byroredux_scripting::story_manager::StoryManagerRng`), so the same seed reproduces the same recoveries.

### 5.2 Perk composition (`AMR-PERK`)

- **AMR-PERK-001.** Entry-point 57 (*Modify Chance for Ammo Item*) MUST compose over the base recovery percentage for HandLoader/VigilantRecycler perks through the standard perk-entry function math (clamped to 0–100, with the weapon on tab 1), and its catalog row MUST move from Blocked (#8148) to Consumed with a `site:` pointing at the recovery call site.

## 6. Deliberate deviations and risks

| # | Original behaviour | Redux behaviour | Becomes redundant | Risk and its requirement |
|---|---|---|---|---|
| 1 | Case recovery is a per-shot probability with perk-modified chance (UESP / GECK, cited) | Per-ammo authored chance + entry-point 57 composition | None (new mechanic) | The base chance or perk modifiers could differ from the original, making ammo too scarce or too abundant — mitigated by the verified `DAT2` consumed percentage and clamping the composed chance to [0, 100]. |

## 7. Per-game scope and acceptance

### 7.1 Per-game scope

| Game | In scope | Why / wave |
|---|---|---|
| Oblivion | no | Oblivion has no ammo-casing concept; out of scope. |
| Fallout 3 | yes (wave 2) | FO3 shares the ammo model but the hook/issue are FNV-specific; delivered after wave 1. |
| Fallout: New Vegas | yes (wave 1) | The perk hook (57) and the issue (#8148) are FNV-specific; `game:fnv`. |
| Skyrim (LE / SE / AE) | no | Skyrim has no ammo-casing recovery concept. |
| Fallout 4 | no | FO4 uses a different ammo economy; out of this wave. |
| Fallout 76 | n/a | No official mod support, no corpus; out of scope. |
| Starfield | n/a | No ammo-casing recovery concept in scope; out of scope. |

### 7.2 Acceptance

A scenario passes when:

1. `cargo test -p byroredux` filters `amr_` (or the ammo-recovery test module names) pass: firing a weapon with a recovery chance configured returns a casing on some shots and never on others, bounded by the composed chance.
2. A `--bench-hold` + `byro-dbg` script confirms firing with Hook 57 composed shows the catalog row Consumed with a recovery call site.
3. Each scenario names its data: an ammo record and (for perks) the HandLoader/VigilantRecycler perk records; no mod or game files are checked in.

**Automated evidence (#8158).** Run `cargo test -p byroredux --bin byroredux amr_`. In [`amr_fired_shots_recover_only_on_winning_rolls_with_matching_weapon_perks`](../../byroredux/src/ammo_recovery.rs), both weapon skills use the same synthetic 25% ammo and seed `0x5EED`. Each 64-shot run checks rounds spent and casings returned after every shot against a separate seeded RNG. The matching perk raises the threshold to 50%. The opposite perk preserves the base sequence.

## 8. Metrics

| Metric | Definition | Granularity |
|---|---|---|
| Case-recovery rate | recovered casings ÷ shots fired | per game, per phase |
| Perk-composed chance delta | composed chance − base chance | per perk, per phase |

Numbers live in ROADMAP.md's gameplay metrics table (one home).

## 9. Delivery sequence

**Phase 0 — Ammo survey and decisions (no engine code).** Survey ammo consumption on fire (`byroredux/src/combat/input.rs::fire_player_gun`), the ammo item/stack model, and the Story Manager RNG; decide §10 Q1–Q2; close the **Phase 0: verify** items (base recovery chance, perk modifiers). Exit: the §3 inventory table's "Today" column is dated and each verify item cites a source or a filed issue.

**Phase 1 — Base case-recovery roll.** Implement the per-shot recovery roll returning one ammo item on success (`AMR-RECOVER-001`, `AMR-RECOVER-002`). Exit: a recovery test fires shots and asserts casings return only when the roll succeeds, using the deterministic RNG.

**Phase 2 — Perk composition.** Compose entry-point 57 over the recovery chance and move catalog row 57 to Consumed (`AMR-PERK-001`). Exit: the catalog row reports Consumed and a perk test shows HandLoader/VigilantRecycler shifting the observed recovery rate.

Phase 1 depends on no milestone; Phase 2 depends on Phase 1 and on Perk Entry Points M24.2 being ACTIVE.

## 10. Decisions required

1. **Q1 — Base case-recovery chance.** Recommended: a small per-game base chance (e.g. 25%) applied to all ammo-consuming weapons; alternative: per-weapon/per-ammo authored chances where the record supports them, else a default, consequence: more authorial fidelity but more data to source. Verified: `FalloutNV.esm` `AMMO.DAT2` authors each ammo's consumed percentage (e.g. 25% for `Ammo9mm`, 40% for `Ammo308`), and GECK *Ammo* defines it as the casing odds every time the weapon is fired.
**Decided** (2026-12-30): alternative — per-weapon/per-ammo authored chances where the record supports them, else a default. More authorial fidelity, more data to source; the verify item is closed by the `DAT2` decode.
2. **Q2 — Perk modifier stacking.** Recommended: Hook 57 composes additively over the base chance (percentage points); alternative: multiplicative, consequence: different high-skill recovery curves. The vanilla entries use multiplication.
**Decided** (2026-12-30): recommended — Hook 57 composes through the standard perk-entry function math over the base percentage chance, stacking in composition order (an Add entry contributes percentage points; the vanilla Hand Loader and Vigilant Recycler entries are Multiply 2.0).

## 11. Document map

| Need | Go to |
|---|---|
| Ammo-recovery design | [Ammunition case recovery](../engine/charal-fnv-fo3-ruleset.md#ammunition-case-recovery--built-8148) |
| Hook composition and catalog states | [Perk Entry Points](perk-entry-points.md) |
| Live milestone state and published metrics | [ROADMAP.md](../../ROADMAP.md) |

## 12. Revision and review log

| Rev | Date | Change | Review |
|---|---|---|---|
| 1 | 2026-12-29 | First draft | — |
| 2 | 2026-12-30 | Review round 1 folded in: cite/verify original-engine casing-recovery claim in §1 (M5); frame Q1 as the owner's decision (M12) | codex: revise |
| 3 | 2026-12-30 | Owner's §10 decisions recorded: Q1 alternative (per-weapon/per-ammo authored chances, else default), Q2 recommended (additive perk stacking) | codex: revise |
| 4 | 2026-12-30 | Owner approved the PRD; Phase 0 verified the authored casing chance (`AMMO.DAT2` consumed percentage) and the vanilla Multiply-2.0 perk entries against the GECK and `FalloutNV.esm`; added tracking #8148 and moved PROPOSED → ACTIVE | owner: approved |
| 5 | 2026-12-30 | Tracking line lists the parent and phase issues (#8158 parent, #8163/#8165/#8164 phases) | codex: revise |
| 6 | 2026-12-30 | #8158 refreshed §3 against #8148 and added seeded firing evidence for both weapon skills in §7.2 | codex: revise |
