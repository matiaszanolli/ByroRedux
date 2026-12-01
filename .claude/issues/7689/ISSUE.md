# #7689 AI-4-01: Oblivion exteriors have two detection ranges: hostility start and the actor-to-actor sight test stop at 1500, the detection tick (and the stealth row) reaches 3000

**Labels**: medium,ai,gameplay,combat,game:oblivion,bug

From `docs/audits/AUDIT_AI_2026-12-01.md` (`/audit-ai`, audit HEAD 1a5317489).

- **Severity**: MEDIUM
- **Dimension**: 4 (the one awareness question; `faction_hostility_system` range pre-filter; `detection/sight.rs` is the seam)
- **Location**: `byroredux/src/detection/sight.rs:27-39` (`DetectionConfig::from_index` falls back to `exterior_mult = 1.0`), `byroredux/src/systems/faction_hostility.rs:416` and `:543-546` (the range pre-filter and the candidate cut), `byroredux/src/detection/tick.rs:171` (`rules.range(exterior)` for the player-target path), `crates/core/src/stealth/settings.rs:93` (`exterior_distance_mult` default `[2.0 (fo3 col), 2.0 (obl), 2.0 (sky), 1.25, 1.25]`)
- **Status**: NEW (no open or closed issue matches `fSneakExteriorDistanceMult` / `DetectionConfig` exterior)
- **Trigger**: Oblivion, any exterior cell (Cyrodiil worldspace, an Oblivion gate's surroundings aside), by day or night: a hostile actor (bandit, wolf, a rated-aggression NPC) between 1500 and 3000 BU from the player with the player at level Seen. Byte grep of `Oblivion.esm`: `fSneakMaxDistance` is authored, `fSneakExteriorDistanceMult` is not (`sneak-detection.md:665` marks Oblivion's `2` as an executable default, `E`). FO3 / FNV / Skyrim / FO4 masters author both, so they are unaffected.
- **Description**: The player-target path and every other consumer of the level use `StealthRules::range`, which resolves the exterior multiplier through the per-game default table (Oblivion: 2.0). `DetectionConfig` re-reads the same two GMSTs by hand and defaults the missing multiplier to 1.0 ("no scaling"). Hostility start is gated by that smaller range twice: `detection_range(world)` bounds the whole system and `distance > range` drops each candidate before `detects` is asked. So on Oblivion exteriors the detection tick says "Seen" out to 3000 (the indicator shows it, `GetDetected` answers it, witnesses count it), while an NPC hostile to the player does not start combat until the player is inside 1500. The disengage path has no such pre-filter (it goes straight to `detects`), so the start and the lose-contact thresholds disagree too. `sight::sees` (actor-to-actor, flee from a non-player threat, `sees_body`) shares the 1500 cap, against `sneak-detection.md` §5 ("within the row's range").
- **Evidence**: `sight.rs:31-34` `.game_setting_float("fSneakExteriorDistanceMult")...unwrap_or(1.0)`; `settings.rs:93` Oblivion column 2.0; `tick.rs:171` `let range = rules.range(exterior)`; `faction_hostility.rs:544` `if distance > range { continue; }` with `range = detection_range(world)` (`sight.rs:70-73`). `grep -n exterior_mult byroredux/src` shows no other source for the multiplier.
- **Impact**: Oblivion's open-world ambient combat starts at half the range the rest of the stealth model uses; archers and spell casters a creature or bandit would engage at 2000 stand idle until the player walks into 1500. Quiet, not a crash, and the 1500 interior value is correct.
- **Related**: M65 SNK-USE-005 / -007, `docs/engine/sneak-detection.md` §4.1 and §5; `/audit-character` owns the per-game settings table.
- **Suggested Fix**: Build `DetectionConfig` from the resolved `StealthRules` settings (or resolve its two values through `DetectionSettings::resolve` for the same kind) so there is one range source; add a test that the Oblivion exterior ranges of `DetectionConfig` and `StealthRules::range` agree with no authored multiplier.

## Completeness Checks
- [ ] **SIBLING**: Same pattern checked in the related movers / producers / consumers named above
- [ ] **LOCK_ORDER**: If a query or resource scope changes, TypeId-sorted acquisition and the system's declared `Access` are preserved
- [ ] **SAVE**: If a saved component's shape or a NOT_SAVED reason changes, the registry, `FORMAT_MAJOR` rule and completeness guards are updated
- [ ] **TESTS**: A regression test pins this specific fix
