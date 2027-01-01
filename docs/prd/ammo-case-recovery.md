# Ammunition Case Recovery — Product Requirements

**Status**: ACTIVE (2027-01-01). Revision 7 completes the Phase 0 survey in §3 and links the evidence for the owner's §10 decisions.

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

In Fallout: New Vegas, the ammo a player fires determines which casing or drained item they can recover and how often it returns. Hand Loader and Vigilant Recycler double that chance for their respective weapon skills. Players and mod authors should see the odds set by the loaded ammo and perk records (§3, §10).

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

The Today column records the Phase 0 survey (#8163) at HEAD on 2027-01-01 (`cd3e610d1`). The [ruleset](../engine/charal-fnv-fo3-ruleset.md#ammunition-case-recovery--built-8148) describes the implementation. §10 links the GECK sources for both decisions.

| # | Item | Class | Today |
|---|---|---|---|
| 1 | Ammo consumption on fire | mechanic | After `player_shot` succeeds, [`fire_player_gun`](../../byroredux/src/combat/input.rs) removes one round of the selected ammo via `fragment::remove_items` and calls `recover_spent_casing` once. A rejected shot does neither. |
| 2 | Case-recovery roll | mechanic | [`recover_spent_casing`](../../byroredux/src/ammo_recovery.rs) draws once from the session's [`StoryManagerRng`](../../crates/scripting/src/story_manager.rs) for a positive composed chance. It awards a casing if `unit_inclusive() * 100 < chance` or the chance is 100%. The same seed and draw order reproduce the sequence (§7.2). |
| 3 | Entry-point 57 *Modify Chance for Ammo Item* | perk hook | [Catalog row 57](../../crates/scripting/src/perk_entry_points/catalog.rs) reports Consumed at `byroredux/src/ammo_recovery.rs::recover_spent_casing`. [HandLoader and VigilantRecycler](../../crates/scripting/tests/perk_entry_points_real_data.rs) multiply the chance by 2 for Guns (41) and Energy Weapons (34) respectively, using weapon tab 1. |
| 4 | Ammo records | authored data | [`parse_ammo`](../../crates/plugin/src/esm/records/items.rs) remaps the `AMMO.DAT2` casing FormID and reads its trailing percentage. In `FalloutNV.esm`, `Ammo9mm` returns `0x00140ADD` at 25% and `Ammo308` returns `0x00140AA5` at 40%. |
| 5 | Item stacks | inventory | On success [`fragment::add_items`](../../crates/scripting/src/fragment/effects/inventory.rs) adds one casing. [`Inventory::add`](../../crates/core/src/ecs/components/inventory.rs) merges plain stacks by base FormID or creates a new stack. `count_of` sums counts for that form, keeping spent casings separate from live rounds. |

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
| 1 | Case recovery is a per-shot probability with perk-modified chance (GECK sources in §10) | Per-ammo authored chance + entry-point 57 composition | None (new mechanic) | The base chance or perk modifiers could differ from the original, making ammo too scarce or too abundant — mitigated by the verified `DAT2` consumed percentage and clamping the composed chance to [0, 100]. |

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

**Shipped perk records (#8163).** With `FalloutNV.esm` installed, run the following check to verify that each perk doubles the chance only for a matching weapon. The environment flag makes missing game data a test failure.

```bash
BYROREDUX_REQUIRE_GAME_DATA=1 cargo test -p byroredux-scripting --test perk_entry_points_real_data \
  vanilla_hand_loader_and_vigilant_recycler_double_case_chance -- --ignored --exact
```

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

1. **Q1 — Base case-recovery chance.** The original recommendation of one chance per game would make every round equally recoverable. The alternative reads the selected ammo record so that each ammo type can set its own odds.
   **Decided** (2026-12-30): use the authored chance. [GECK Ammo](https://geckwiki.com/index.php/Ammo) defines *Ammo Consumed (Percentage)* as the item and its per-shot odds. The two `FalloutNV.esm` records in §3 confirm that the percentages differ. A missing percentage defaults to 0%. A missing casing, non-finite percentage or nonpositive percentage skips recovery before the RNG draw.
2. **Q2 — Perk modifier stacking.** The original recommendation used additive percentage points. The multiplicative alternative scales with the ammo's base chance.
   **Decided** (2026-12-30): apply each matching [entry-point function](../../crates/scripting/src/perk_entry_points.rs) in composition order. Add contributes percentage points and Multiply scales the running value. Clamp the final percentage to 0–100. [GECK Entry Point](https://geckwiki.com/index.php/Entry_Point) defines *Modify Chance for Ammo Item* for casings and drained ammo. In `FalloutNV.esm`, both perks in §3 use Multiply 2.0. Their mutually exclusive weapon conditions mean that even a player holding both gets at most one doubling per shot.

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
| 7 | 2027-01-01 | #8163 verified firing, stack merging and RNG draws in §3 and tied both decisions to GECK and the shipped records in §10 | codex: revise |
