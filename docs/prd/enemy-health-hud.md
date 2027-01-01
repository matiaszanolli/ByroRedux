# Enemy Health on the HUD — Product Requirements

**Status**: ACTIVE (2027-01-01). Revision 7 records the Phase 0 survey for #8168. Revision 4 records the owner's approval. Fallout 3 remains wave 2.

**Tracking**: #8156 (parent), #8168 (Phase 0), #8167 (Phase 1), #8166 (Phase 2), #8149 (perk hook 47).

**Scope**: When the player targets an actor in Fallout: New Vegas, the HUD may show the targeted actor's current health through entry-point 47 *See Enemy Health* (LivingAnatomy perk); the catalog row for hook 47 moves from Blocked (#8149) to Consumed. Health bars for non-targeted actors, health numbers for the player's own HUD beyond existing meters, and titles other than FO3/FNV are out of scope.

**Related**: this document states the *promise*; the designs below own the *how*. Every mechanism promised here has an owner in this table, or Phase 0 writes the missing design.

| Mechanism | Owning design |
|---|---|
| Targeted-actor health feed to the HUD | [CHARAL §6](../engine/charal.md#6-derived-statistics--computed-not-stored) and [§3 below](#3-core-model) |
| Hook composition for entry point 47 | [Perk Entry Points](perk-entry-points.md) |
| HUD meters and target selection | [Game UI Integration](game-ui-integration.md), [Sneak and Detection](sneak-and-detection.md) |
| Actor values (Health) | [CHARAL](../engine/charal.md) |

Normative terms **MUST**, **SHOULD** and **MAY** have their RFC 2119 meanings, as in the related designs. Requirement IDs use the `EHH-` prefix.

## 1. Product thesis

In `FalloutNV.esm`, LivingAnatomy (00146099) sets *See Enemy Health* to 1.0. The GECK [entry function table](https://geckwiki.com/index.php/GetNthPerkEntryFunction) identifies the hook as 47. The entry provides a flag. The owner chose the presentation and selection rule in §10.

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

The Phase 0 survey (#8168) checked the New Vegas paths at HEAD on 2027-01-01 (`a8891f9ce`). §6 compares the approved choices in §10 with the original HUD.

| # | Item | Class | Today (2027-01-01) |
|---|---|---|---|
| 1 | Player meters | HUD | When the original MenuXml HUD is visible, [`vitals_snapshot`](../../byroredux/src/inventory/catalog.rs) suppresses duplicate native player meters ([GUI-HUD-004](game-ui-integration.md#54-hud-gui-hud)). The target bar has a separate field. |
| 2 | Entry-point 47 *See Enemy Health* | perk hook | [Consumed](../../crates/scripting/src/perk_entry_points/catalog.rs) in [target_health](../../byroredux/src/hud.rs). The player flag starts at zero. LivingAnatomy sets it to one with no additional condition tabs. |
| 3 | Target selection | runtime state | After the perk check, [`camera_ray`](../../byroredux/src/interaction.rs) supplies the active camera's forward direction and an origin adjusted for the camera boom. [`actor_in_reach`](../../byroredux/src/combat/input.rs) excludes the player's body and resolves the first hit to a living actor. An obstruction, dead actor or miss clears the bar. |
| 4 | Health actor value | CHARAL state | [`CharacterRuleset::actor_value`](../../crates/core/src/character/ruleset.rs) composes the target's authored or eligible level-derived base with its modifiers and damage. The maximum is that reading plus damage ([CHARAL §6](../engine/charal.md#6-derived-statistics--computed-not-stored)). Missing Health or a nonpositive or nonfinite reading clears the bar. |
| 5 | Target meter and refresh | HUD | [`hud_only_snapshot`](../../byroredux/src/app_frame/ui_overlay.rs) and [`build_debug_ui_snapshot`](../../byroredux/src/main.rs) each sample `target_health` when building the snapshot. [`draw_hud`](../../crates/native-ui/src/hud.rs) draws the current fraction of undamaged Health near the reticle. The next snapshot replaces or clears it without a timer. |

## 4. Goals and non-goals

### 4.1 Goals

- **EHH-G-001 — Targeted enemy health display.** While the player targets a living actor that satisfies entry-point 47 (*See Enemy Health*, LivingAnatomy), the HUD SHOULD show the actor's current Health, observable as a health value appearing on the HUD while targeted and disappearing when the target is lost (`EHH-HUD-001`).
- **EHH-G-002 — Perk composition.** Entry-point 47 MUST compose over whether the enemy-health feed is shown (and, if authored, its form), moving its catalog row from Blocked (#8149) to Consumed with a `site:` at the HUD feed call site (`EHH-PERK-001`).
- **EHH-G-003 — Health from canonical state.** The displayed value MUST come from CHARAL's composed Health actor value (base + modifiers − damage), not a separate stored copy (`EHH-HUD-002`).

### 4.2 Non-goals

- **EHH-NG-001.** Health bars for all actors, nameplates, or persistent enemy-health tracking: out of scope; the feed appears only while an actor is targeted.
- **EHH-NG-002.** The player's own health/armor HUD meters: already exist; out of scope.
- **EHH-NG-003.** Enemy health on Oblivion, Skyrim, FO4, FO76 or Starfield: out of this wave; the hook and issue are FNV-specific (`game:fnv`).

## 5. Requirements by area

### 5.1 HUD feed (`EHH-HUD`)

- **EHH-HUD-001.** While the player targets a living actor and entry-point 47 resolves true, the HUD SHOULD display the actor's current composed Health; when the target changes or the actor dies, the display clears.
- **EHH-HUD-002.** The displayed Health MUST be the CHARAL-composed value (`ActorValue::current` through `CharacterRuleset::actor_value`), never a separate cached copy.

### 5.2 Perk composition (`EHH-PERK`)

- **EHH-PERK-001.** Entry-point 47 (*See Enemy Health*) MUST gate the enemy-health feed (shown iff the hook resolves true) and MAY compose over the feed's form/precision, and its catalog row MUST move from Blocked (#8149) to Consumed with a `site:` pointing at the HUD feed call site.

## 6. Deliberate deviations and risks

| # | Original behaviour | Redux behaviour | Becomes redundant | Risk and its requirement |
|---|---|---|---|---|
| 1 | GECK [Entry Point](https://geckwiki.com/index.php?title=Entry_Point) describes LivingAnatomy showing Health and Damage Threshold values alongside the bar. | Hook 47 gates the compact bar itself (§10 Q1). | Numeric readouts and original art | Players lose exact values. The bar preserves the fraction remaining (`EHH-PERK-001`, `EHH-HUD-002`). |
| 2 | GECK [OnEnemyHealthTargetChange](https://geckwiki.com/index.php?title=OnEnemyHealthTargetChange) documents a shared real-time and VATS display target that damage and VATS can change. | Current crosshair aim selects the actor (§10 Q2). | Stored combat or interaction history | A hit outside the reticle cannot keep the bar visible (`EHH-HUD-001`). |
| 3 | GECK [SetEnemyHealthTarget](https://geckwiki.com/index.php?title=SetEnemyHealthTarget) describes a display timer that refreshes when a target is set. It gives no frequency for rereading Health while the same actor remains targeted. [#8208](https://github.com/matiaszanolli/ByroRedux/issues/8208) tracks that measurement. | ByroRedux samples each gameplay HUD snapshot (§3). | Exact vanilla timing | Looking away clears the bar on the next snapshot, so a brief aim change can hide it (`EHH-HUD-001`). |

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

1. Run `cargo test -p byroredux --bin byroredux ehh_` for targeting and composed Health, and `cargo test -p byroredux-native-ui ehh_` for the proportional bar. With `FalloutNV.esm` installed, run `BYROREDUX_REQUIRE_GAME_DATA=1 cargo test -p byroredux-scripting --test perk_entry_points_real_data vanilla_living_anatomy_gates_target_health -- --ignored --exact` to verify the gate with and without the perk.
2. Run `docs/smoke-tests/perk-entry-points.sh fnv` with vanilla New Vegas data. Its live `perk.hooks consumed` check requires hook 47 to name the HUD site.
3. Each scenario names its data: an actor with a Health actor value and (for the perk gate) the LivingAnatomy perk record; no mod or game files are checked in.

## 8. Metrics

| Metric | Definition | Granularity |
|---|---|---|
| Enemy-health-feed updates | feed redraws ÷ targeted seconds | per game, per phase |
| Hook-47 composition rate | perk-gated feeds ÷ total targeted actors | per game, per phase |

Numbers live in ROADMAP.md's gameplay metrics table (one home).

## 9. Delivery sequence

**Phase 0 — HUD targeting survey and decisions (#8168).** The inventory in §3 covers aim, meters and CHARAL. §10 records the two owner decisions. Exit: §3 dates the inventory and §6 links each question about HUD form, targeting and refresh timing to a source or a follow-up issue.

**Phase 1 — Targeted-actor Health feed.** Implement resolving the targeted actor's composed Health and displaying it on the HUD while targeted (`EHH-HUD-001`, `EHH-HUD-002`). Exit: an HUD test targets an actor and asserts the displayed Health equals the CHARAL-composed value, clearing when the target changes.

**Phase 2 — Perk composition.** Compose entry-point 47 over the feed and move catalog row 47 to Consumed (`EHH-PERK-001`). Exit: the catalog row reports Consumed and a perk test shows LivingAnatomy gating the feed.

Phase 1 depends on no milestone; Phase 2 depends on Phase 1 and on Perk Entry Points M24.2 being ACTIVE and Game UI Integration being at least ACTIVE.

## 10. Decisions required

1. **Q1 — HUD form of enemy health.** Recommended: a numeric health value (and optionally a percentage bar) near the crosshair/target reticle; alternative: a compact bar only, consequence: less information density but simpler layout. The record grants visibility. The display format is a project choice.
**Decided** (2026-12-30): alternative — a compact bar only near the crosshair/target reticle.
2. **Q2 — What counts as targeted?** The alternatives were current crosshair aim and the last interaction. The latter would keep the feed visible after looking away.
**Decided** (2026-12-30): recommended — the actor under the player's crosshair aim. ByroRedux uses the VATS engagement distance and the melee reach helper with a zero-width ray. The first collision blocks actors behind it, following the ray model described by GECK [ObjectUnderReticle](https://geckwiki.com/index.php/ObjectUnderReticle).

## 11. Document map

| Need | Go to |
|---|---|
| Enemy-health HUD design | [§3 HUD feed](#3-core-model) and [CHARAL §6](../engine/charal.md#6-derived-statistics--computed-not-stored) |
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
| 6 | 2026-12-30 | #8156 recorded the LivingAnatomy flag, per-frame target selection, compact bar and acceptance checks for New Vegas | codex: revise |
| 7 | 2027-01-01 | #8168 surveyed the HUD and aim paths, recorded how #8167 handles derived Health and compared the two owner decisions and update timing with GECK evidence. | codex: revise |
