# Enemy Health on the HUD — Product Requirements

**Status**: ACTIVE (2026-12-30). Revision 4 records the owner's approval and the move PROPOSED → ACTIVE; tracking issue #8149 added; Phase 0 verify items remain open.

**Tracking**: #8156 (parent), #8168 (Phase 0), #8167 (Phase 1), #8166 (Phase 2), #8149 (perk hook 47).

**Scope**: When the player targets an actor in Fallout: New Vegas, the HUD may show the targeted actor's current health through entry-point 47 *See Enemy Health* (LivingAnatomy perk); the catalog row for hook 47 moves from Blocked (#8149) to Consumed. Health bars for non-targeted actors, health numbers for the player's own HUD beyond existing meters, and titles other than FO3/FNV are out of scope.

**Related**: this document states the *promise*; the designs below own the *how*. Every mechanism promised here has an owner in this table, or Phase 0 writes the missing design.

| Mechanism | Owning design |
|---|---|
| Targeted-actor health feed to the HUD | [`charal.md`](../engine/charal.md) — Health value source; Phase 0 confirms the dedicated HUD-feed design |
| Hook composition for entry point 47 | [Perk Entry Points](perk-entry-points.md) |
| HUD meters and target selection | [Game UI Integration](game-ui-integration.md), [Sneak and Detection](sneak-and-detection.md) |
| Actor values (Health) | [CHARAL](../engine/charal.md) |

Normative terms **MUST**, **SHOULD** and **MAY** have their RFC 2119 meanings, as in the related designs. Requirement IDs use the `EHH-` prefix.

## 1. Product thesis

This framing is the author's; the owner has not stated one. Whether the LivingAnatomy perk lets the player see a targeted enemy's current health on the HUD, exposed through entry-point 47 *See Enemy Health*, is **Phase 0: verify** — cite UESP / the GECK *LivingAnatomy* page, or the vanilla perk record, to settle it. At HEAD no HUD surface reports a targeted actor's health, so the perk hook has nothing to modify. Players using LivingAnatomy and mod authors building targeting-dependent HUD content should see enemy health reported through the same entry-point mechanism the original game exposes.

One feed path serves vanilla, DLC and supported mod content: targeting an actor resolves its Health actor value, the HUD displays it while the actor remains targeted, and entry-point 47 composes over whether/how the health is shown. The perk catalog row for hook 47 moves from Blocked (#8149) to Consumed.

The engine will **not** add health bars for all actors, persistent enemy-health tracking, or health display for titles where the perk doesn't exist unless a later wave adds them.

## 2. Terminology

| Term | Meaning |
|---|---|
| **Targeted actor** | The actor currently under the player's crosshair/aim, resolved by the existing targeting/raycast path. |
| **Enemy-health feed** | The HUD surface reporting a targeted actor's current Health actor value while targeted. |
| **LivingAnatomy** | The Fallout: New Vegas perk that reveals an enemy's health, exposed through entry-point 47 *See Enemy Health*. |
| **Health actor value** | The actor's Health `ActorValue`, resolved through CHARAL's `ActorValues` composition (`crates/core/src/ecs/components/actor_values.rs`). |

## 3. Core model

The inventory below is the state at HEAD on 2026-12-29.

| # | Item | Class | Today |
|---|---|---|---|
| 1 | Targeted-actor health HUD feed | mechanic | Absent: no HUD surface reports a targeted actor's Health. |
| 2 | Entry-point 47 *See Enemy Health* | perk hook | Blocked, system "enemy health on the HUD", owner #8149 (`crates/scripting/src/perk_entry_points/catalog.rs:144`). |
| 3 | Health actor value | CHARAL state | `ActorValues` carries Health with base + modifier layers, resolved by `CharacterRuleset::actor_value` (`crates/core/src/character/ruleset.rs`). |
| 4 | Target selection | runtime state | The player's aim/target is resolved by the existing targeting path (crosshair raycast, VATS target, etc.). |

## 4. Goals and non-goals

### 4.1 Goals

- **EHH-G-001 — Targeted enemy health display.** While the player targets a living actor that satisfies entry-point 47 (*See Enemy Health*, LivingAnatomy), the HUD SHOULD show the actor's current Health, observable as a health value appearing on the HUD while targeted and disappearing when the target is lost (`EHH-HUD-001`). Today: no such feed exists.
- **EHH-G-002 — Perk composition.** Entry-point 47 MUST compose over whether the enemy-health feed is shown (and, if authored, its form), moving its catalog row from Blocked (#8149) to Consumed with a `site:` at the HUD feed call site (`EHH-PERK-001`). Today: Blocked (#8149).
- **EHH-G-003 — Health from canonical state.** The displayed value MUST come from CHARAL's composed Health actor value (base + modifiers − damage), not a separate stored copy (`EHH-HUD-002`). Today: no feed exists.

### 4.2 Non-goals

- **EHH-NG-001.** Health bars for all actors, nameplates, or persistent enemy-health tracking: out of scope; the feed appears only while an actor is targeted.
- **EHH-NG-002.** The player's own health/armor HUD meters: already exist; out of scope.
- **EHH-NG-003.** Enemy health on Oblivion, Skyrim, FO4, FO76 or Starfield: out of this wave; the hook and issue are FNV-specific (`game:fnv`).

## 5. Requirements by area

### 5.1 HUD feed (`EHH-HUD`)

- **EHH-HUD-001.** While the player targets a living actor and entry-point 47 resolves true, the HUD SHOULD display the actor's current composed Health; when the target changes or the actor dies, the display clears. Today: no targeted-actor health feed exists.
- **EHH-HUD-002.** The displayed Health MUST be the CHARAL-composed value (`ActorValue::current` through `CharacterRuleset::actor_value`), never a separate cached copy. Today: no feed exists.

### 5.2 Perk composition (`EHH-PERK`)

- **EHH-PERK-001.** Entry-point 47 (*See Enemy Health*) MUST gate the enemy-health feed (shown iff the hook resolves true) and MAY compose over the feed's form/precision, and its catalog row MUST move from Blocked (#8149) to Consumed with a `site:` pointing at the HUD feed call site. Today: Blocked (`crates/scripting/src/perk_entry_points/catalog.rs:144`).

## 6. Deliberate deviations and risks

| # | Original behaviour | Redux behaviour | Becomes redundant | Risk and its requirement |
|---|---|---|---|---|
| 1 | LivingAnatomy shows enemy health on the HUD when targeted (UESP / GECK, cited) | Targeted-actor Health shown on the HUD, gated by entry-point 47 | None (new surface) | The HUD surface, update rate, or what counts as "targeted" differs from the original — mitigated by **Phase 0: verify** on the HUD form and by tying "targeted" to the existing aim path. |

## 7. Per-game scope and acceptance

### 7.1 Per-game scope

| Game | In scope | Why / wave |
|---|---|---|
| Oblivion | no | Oblivion has no LivingAnatomy-perk equivalent in scope; out of scope. |
| Fallout 3 | yes (wave 2) | FO3 may have related mechanics but the hook/issue are FNV-specific; delivered after wave 1. |
| Fallout: New Vegas | yes (wave 1) | The perk hook (47) and the issue (#8149) are FNV-specific; `game:fnv`. |
| Skyrim (LE / SE / AE) | no | Skyrim has no LivingAnatomy perk; out of scope. |
| Fallout 4 | no | FO4 has no LivingAnatomy perk; out of scope. |
| Fallout 76 | n/a | No official mod support, no corpus; out of scope. |
| Starfield | n/a | No LivingAnatomy concept in scope; out of scope. |

### 7.2 Acceptance

A scenario passes when:

1. `cargo test -p byroredux` filters `ehh_` (or the enemy-health-hud test module names) pass: targeting a LivingAnatomy-gated actor shows composed Health on the HUD, and losing the target clears it.
2. A `--bench-hold` + `byro-dbg` script confirms the catalog row for hook 47 reports Consumed with an HUD-feed call site.
3. Each scenario names its data: an actor with a Health actor value and (for the perk gate) the LivingAnatomy perk record; no mod or game files are checked in.

## 8. Metrics

| Metric | Definition | Granularity |
|---|---|---|
| Enemy-health-feed updates | feed redraws ÷ targeted seconds | per game, per phase |
| Hook-47 composition rate | perk-gated feeds ÷ total targeted actors | per game, per phase |

Numbers live in ROADMAP.md's gameplay metrics table (one home).

## 9. Delivery sequence

**Phase 0 — HUD targeting survey and decisions (no engine code).** Survey the player aim/target path, the existing HUD meter surfaces (Game UI Integration), and CHARAL's Health actor value; decide §10 Q1–Q2; close the **Phase 0: verify** items (HUD form, what "targeted" means, update rate). Exit: the §3 inventory table's "Today" column is dated and each verify item cites a source or a filed issue.

**Phase 1 — Targeted-actor Health feed.** Implement resolving the targeted actor's composed Health and displaying it on the HUD while targeted (`EHH-HUD-001`, `EHH-HUD-002`). Exit: an HUD test targets an actor and asserts the displayed Health equals the CHARAL-composed value, clearing when the target changes.

**Phase 2 — Perk composition.** Compose entry-point 47 over the feed and move catalog row 47 to Consumed (`EHH-PERK-001`). Exit: the catalog row reports Consumed and a perk test shows LivingAnatomy gating the feed.

Phase 1 depends on no milestone; Phase 2 depends on Phase 1 and on Perk Entry Points M24.2 being ACTIVE and Game UI Integration being at least ACTIVE.

## 10. Decisions required

1. **Q1 — HUD form of enemy health.** Recommended: a numeric health value (and optionally a percentage bar) near the crosshair/target reticle; alternative: a compact bar only, consequence: less information density but simpler layout. Not verified — **Phase 0: verify** against UESP / GECK *LivingAnatomy*. This is the owner's to decide.
**Decided** (2026-12-30): alternative — a compact bar only near the crosshair/target reticle.
2. **Q2 — What counts as "targeted."** Recommended: the actor under the player's crosshair aim (the same raycast used for VATS targeting and melee reach); alternative: the last actor the player interacted with, consequence: feed lingers after looking away. This is the owner's to decide; the PRD records the recommendation only.
**Decided** (2026-12-30): recommended — the actor under the player's crosshair aim (the same raycast used for VATS targeting and melee reach).

## 11. Document map

| Need | Go to |
|---|---|
| Enemy-health HUD design | [`charal.md`](../engine/charal.md) — Phase 0 confirms the dedicated HUD-feed design |
| Hook composition and catalog states | [Perk Entry Points](perk-entry-points.md) |
| HUD meters and target selection | [Game UI Integration](game-ui-integration.md) |
| Health actor value | [CHARAL](../engine/charal.md) |
| Live milestone state and published metrics | [ROADMAP.md](../../ROADMAP.md) |

## 12. Revision and review log

| Rev | Date | Change | Review |
|---|---|---|---|
| 1 | 2026-12-29 | First draft | — |
| 2 | 2026-12-30 | Review round 1 folded in: cite/verify original-engine LivingAnatomy claim in §1 (M5); frame Q1 as the owner's decision (M12) | codex: revise |
| 3 | 2026-12-30 | Owner's §10 decisions recorded: Q1 alternative (compact bar only), Q2 recommended (targeted = crosshair aim) | codex: revise |
| 4 | 2026-12-30 | Owner flipped PROPOSED → ACTIVE; tracking issue #8149 added; Phase 0 verify items remain open | owner: approved |
| 5 | 2026-12-30 | Tracking line lists the parent and phase issues (#8156 parent, #8168/#8167/#8166 phases) | codex: revise |
