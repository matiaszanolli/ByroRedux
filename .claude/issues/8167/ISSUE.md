# Enemy Health on the HUD — Phase 1: Targeted-actor Health feed

[GitHub issue #8167](https://github.com/matiaszanolli/ByroRedux/issues/8167) · enhancement, low, game:fnv, character

## Phase 1 — Targeted-actor Health feed

Child of parent issue #8156 — [Enemy Health on the HUD PRD](../prd/enemy-health-hud.md).

Implements resolving the targeted actor's composed Health and displaying it on the HUD while targeted.

Exit: an HUD test targets an actor and asserts the displayed Health equals the CHARAL-composed value, clearing when the target changes.

## Acceptance Criteria

- While the player targets a living actor and entry-point 47 resolves true, the HUD displays the actor's current composed Health (`EHH-HUD-001`)
- When the target changes or the actor dies, the display clears (`EHH-HUD-001`)
- The displayed Health is the CHARAL-composed value (`ActorValue::current` through `CharacterRuleset::actor_value`), never a separate cached copy (`EHH-HUD-002`)

