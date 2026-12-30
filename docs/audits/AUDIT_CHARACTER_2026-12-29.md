**HEAD**: e589801ef · **Baseline**: [`AUDIT_CHARACTER_2026-12-07.md`](AUDIT_CHARACTER_2026-12-07.md) (HEAD `325a9f05f`, 2026-12-07 23:10) · **Audited**: Dim 1 (Ruleset Seam), Dim 2 (Derived Formulas), Dim 3 (Progression, Pools, Crime, VATS), Dim 4 (Population Boundary), Dim 5 (Coverage and Doctrine) · **Unchanged since baseline (skimmed)**: none — every dimension had commits in `325a9f05f..HEAD`; the delta was reviewed file-by-file and the dimension First Steps all pass.

# Character / CHARAL Audit, 2026-12-29

`/audit-character` at default scope (delta-first, `--depth deep` on changed code), run solo against the frozen worktree. Nothing in the tree was edited, nothing was filed, and the engine was not launched.

## Executive Summary

**1 finding: 0 CRITICAL, 0 HIGH, 0 MEDIUM, 1 LOW — NEW.** It is doc drift, not a behavior change.

All five prior findings are verified fixed:

| Prior finding | Severity | Fixed by | Check |
|---|---|---|---|
| D4-01 FO3/FNV player skills never follow SPECIAL | HIGH | #7805 `3285a0dc9` | end-to-end chargen test: Barter 15→21 on CHA 5→8, spent points kept |
| D4-02 a race chosen in chargen changes no skills/racial abilities | MEDIUM | #7828 `083200c06` | `change_player_race` moves AV bases by race delta, swaps spells, refreshes pools, re-stamps on load |
| D4-03 FO3 vendor services read the class from the wrong terminal | LOW | #7868 `d35736be3` | `services` reads `npc.stats.class_form_id` (Use Stats) |
| D1-01 the Fallout barter row is in no capture document | LOW | #7869 `309812e9b` | "Barter prices" section now in `charal-fnv-fo3-ruleset.md` |
| D5-01 feature-matrix character rows predate the VATS runtime and Skyrim block | LOW | #7870 `789a8fe5c` | VATS row describes menu/funnel/playback; Skyrim "~ block only" |

No coefficient checked in this run disagrees with its source. The one new finding records that `charal-oblivion-ruleset.md` still describes `OblivionDamageSettings::hand_to_hand` as built/tested while #8049 removed it (it was unit-tested but never consumed by any damage path).

## Tests recorded

Pinned 1.100.0 toolchain, targeted filters only.

| Command | Result |
|---|---|
| `byroredux-core --features inspect`, filters `character:: stealth:: combat::` | 289 passed, 0 failed, 1 ignored (the VATS to-hit placeholder). Identical to the 2026-12-07 baseline's 289 |
| `byroredux-core --features inspect`, filters `character::leveling character::regen character::affliction character::reputation character::vats` | 69 passed, 0 failed, 1 ignored |
| `byroredux-plugin --lib`, `actor_value_derive oblivion_population oblivion_actor_values equip::` | 35 + 6 + 3 + 71 = 115 passed, 5 ignored (baseline: 110 passed, 5 ignored) |
| bin, `resolve_inherited_call_sites chargen barter level_up skill_use_emit oblivion_rest limbs player_cast no_production_source` | 1+10+11+5+23+2+8+7+3 = 70 passed, 6 ignored |

Data probes: none new required — every changed coefficient sits in a capture document this run (FO3/FNV skill base, tag bonus, barter; Oblivion fall/block/armor-rating/weapon-damage settings were verified in earlier runs and their code is untouched).

## Regression checks

The baseline's 5 findings are all fixed (table above). Spot-checked in code: `fMaxArmorRating` held to `0..=100` (#7194), Weakness to Normal Weapons kept (#7195), the `fAVD*` overlay through `finite_or` (#7200), no restated Player FormID literal (#7211), `effective_actor_level` still one copy (#3171/#4095), `build_character_ruleset` still the only production construction site, `barter.rs` holds no game test (#7550), and the `resolve_inherited_*` single-sink guard is green. The known-open register from 2026-12-07 was re-confirmed: VATS #6350/#6644–#6650, `affliction_tick_system` unregistered, FO3/FNV tag-skill per-level formula and NPC AP/Crit/Melee/Unarmed scope (#2937/#6436), FO76/Starfield no ruleset builder, #6940 FO4 Training ranks.

## Constant Verification Table

| Formula | Code | Source | Verdict |
|---|---|---|---|
| Skill base `2 + 2·governing + ceil(Luck/2)` — one rule for NPC auto-calc *and* refreshed player skills | `fnv_fo3_base_skill` (`character/fallout.rs`), `actor_value_derive::base_skill` delegates (#2934 closed) | `charal-fnv-fo3-ruleset.md` "Skills — BUILT (auto-calc)"; geckwiki Derived Skill Settings (`fAVDSkillBase=2`, `PrimaryBonusMult=2`, `LuckBonusMult=0.5`, none authored → shared constants) | PASS; player application now FIXED (D4-01) |
| Tag bonus +15 (`fAVDTagSkillBonus` GMST, default 0) in `permanent_mod` | `tag_bonus` → `mod_permanent` (`obscript_more/tail.rs`) | same doc, "Skill progression (PLAYER)" | PASS |
| Level-up points in saved `stored` layer, base follows SPECIAL | `level_up::increase_skill` → `add_stored`; `player_base_write::ReadBack` | same doc | PASS |
| FO3 Health `90 + 20·END + 10·L`; FNV `95 + 20·END + 5·(L−1)`; player-only | `fallout3_ruleset`/`falloutnv_ruleset` Health rows | same doc "Derived statistics" | PASS |
| NPC Health `base + 5·(END−1) + 5·(L−1)`, anchor engine-hardcoded −1 | `NpcHealthCurve` | same doc; 15/15 infobox samples pinned | PASS |
| Action Points `65 + 2·AGI` cap 85 (FO3) / `65 + 3·AGI` cap 95 (FNV); player-only | `VatsModel` | same doc "VATS tuning" | PASS |
| Carry Weight `150 + 10·STR` | `fallout.rs` (`fAVDCarryWeightsBase`/`fAVDCarryWeightMult`) | same doc | PASS |
| Barter buy `1.55 − 0.45·Barter/100` (floor 1.0), sell `0.45 + 0.45·Barter/100` (ceiling 1.0); condition `0.0316·10^1.5·hp^1.5` | `SkillLineBarter::FALLOUT` (`character/profile.rs`), `barter/fallout.rs` | `charal-fnv-fo3-ruleset.md` "Barter prices" (#7869) | PASS (was D1-01) |
| Oblivion fall `80·t·(1.25 − Acrobatics/10000)`, min 0.2 s, never negative | `FallModel::OBLIVION` (`character/fall.rs`) | `charal-oblivion-ruleset.md` "Fall damage — BUILT (#7056)" | PASS |
| Oblivion block shield `min(0.75, 0.01·min(Block,100))`, weapon `0.005·`, hands `0.0025·` vs unarmed only | `BlockModel::OBLIVION` (`character/block.rs`) | same doc "Block — BUILT (#7054)" | PASS |
| Oblivion armor rating `0.35 + 0.0065·skill` per piece, cap `fMaxArmorRating` (85; negative→default; >100→heal guard) | `ArmorRatingModel::OBLIVION` (`character/armor_rating.rs`) | same doc "Complete Damage Formula" (#7195) | PASS |
| Oblivion weapon-damage settings — all 19 read from their own GMST name, non-finite → default | `OblivionDamageSettings::with_gmst` (`core/combat.rs`) | same doc GMST table (#7199); pins restored by #8049 | PASS |
| Skyrim shield block `0.45 + 0.2·rating/100·(1 + 0.015·Block)`, ×0.66 power attack, cap 85% | `SkyrimBlockModel::reduction` (`character/armor.rs`) | `charal-skyrim-ruleset.md` "Block damage reduction" (#6567) | PASS |
| Skyrim carry weight `250 + 0.5·base Stamina` (base-only read; Fortify Stamina does not move it) | `skyrim.rs` CARRY_WEIGHT row (`a_from_base`) | same doc "Carry Weight" | PASS |

## Coverage Matrix (Dim 5, re-derived from `profile.rs` arms)

| Family | Ruleset built & wired | Derived stats | Leveling | Regen wired | Affliction wired |
|---|---|---|---|---|---|
| Oblivion | yes (#7010) | yes (6 pool rows) | skill use, 16 of 21 fed (#7050–#7056) | Fatigue, Magicka (#7197) | no |
| FO3 | yes | yes (skills follow SPECIAL, #7805) | XP curve, menu spend | Action Points (#6350) | no |
| FNV | yes | yes | XP curve, menu spend | Action Points (#6350) | no |
| Skyrim | yes | yes (Light Armor multiplier, Carry Weight) | skill XP, command spend | no | no |
| FO4 | yes | yes | XP curve, command spend | no | no |
| FO76 | no | no | no | no | no |
| Starfield | no | no | no (curve/category thresholds pending) | no | no |

Other rows: VATS runtime FO3/FNV (menu, playback, camera, per-part damage; no limb-condition lowering — known open); `block` Oblivion+Skyrim; `bow` Oblivion+Skyrim; `spell_cast`/`fall`/`armor_rating` Oblivion; `armor` Skyrim; barter FO3/FNV (+Skyrim/FO4 curve rows); crime Oblivion/Skyrim (FO3/FNV faction-based, unmodelled); detection FO3/FNV/Oblivion/Skyrim/FO4/Starfield (M65).

## Findings

### CHAR-2026-12-29-D2-01 / D5-01: Oblivion Hand-to-Hand damage documented as built, code has no consumer

- **Severity**: LOW
- **Dimension**: Derived-Stat Formulas (code) / Coverage and Doctrine (doc)
- **Game**: Oblivion
- **Source**: `docs/engine/charal-oblivion-ruleset.md`, "The Complete Damage Formula", item 2 — "`OblivionDamageSettings::hand_to_hand(strength, skill, luck)` returns `(health, fatigue)`. Tests cover zero and maximum skill and Strength" — no longer true at HEAD.
- **Location**: `docs/engine/charal-oblivion-ruleset.md` (unchanged since baseline); `crates/core/src/combat.rs` (module doc: "The Hand-to-Hand settings are overlaid here, but no damage function reads them yet"; `hand_to_hand`/`condition_factor` removed by #8049 `1b13d208c`).
- **Status**: NEW
- **Description**: The capture asserts the Hand-to-Hand formula (`1 + 10.5 × (Strength/100) × (ModifiedSkill/100)`, fatigue `1 + 0.5·health`) is built and tested in `OblivionDamageSettings::hand_to_hand`. #8049 removed that method and `condition_factor` because no damage function read them — they were unit-tested but uncalled, i.e. dead code — and replaced the coverage with the all-nineteen GMST-read pins. The runtime unarmed path remains the documented flat `UNARMED_DAMAGE` baseline (`attack_damage`, `byroredux/src/combat/common.rs`), so nothing behaviorally changed; the method was never wired. But the capture's "BUILT" claim no longer matches the code, and the nineteen hand-to-hand settings are still overlaid from the load order into fields nothing reads.
- **Impact**: None at runtime (the formula was never consumed; unarmed damage is a documented deferred gap, #3092, and the capture's melee-path note already discloses the flat fallback). Doc-stale risk: a reader assumes Oblivion unarmed damage scales with Strength × Unarmed skill.
- **Related**: #3092 (wiring Unarmed Damage / Hand-to-Hand into the damage consumer — deferred and documented); charal-oblivion-ruleset.md § "Complete Damage Formula" item 2.
- **Suggested Fix**: Rewrite the capture's Hand-to-Hand paragraph to record "derived and unit-tested, not wired to any damage consumer (deferred, #3092)", or wire the consumer. Keep the GMST-read pin; consider dropping the unconsumed overlay reads.

## Known-Open Register

Confirmed still true, not re-filed:

- VATS: #6350 and phases #6644–#6650. `mark_gone` still has no caller; limb condition is never lowered by a hit; the to-hit order is reconstructed and its ground-truth test is ignored with empty capture lists (#6644, #6645).
- `affliction_tick_system` has no scheduler registration (`AfflictionStatus` forward-latent).
- FO3/FNV tag-skill per-level growth formula undocumented (deferred at #1663); AP/Crit/Melee/Unarmed NPC scope unsourced, stays `player_only` (#6436).
- FO76 and Starfield: `RulesetBuilder::None`, captures only.
- #6940: FO4 Training ranks cycle under `levelup perk`.
- Oblivion pool rows (Health/Magicka/Fatigue) are `player_only` by analogy only — unsourced (#6431).
- Hand-to-Hand/Unarmed damage wiring deferred (#3092) — see the finding above for the doc drift it left.

Cross-audit routing (no issues created from this audit): component shape → `/audit-ecs`; AVIF/CLAS/NPC_ parsing → `/audit-esm` Dim 4; CTDA evaluation → `/audit-scripting`; scheduler access → `/audit-concurrency` Dim 4; gameplay writers → `/audit-gameplay`; ActorValues save schema → `/audit-save`.

Next step: `/audit-publish docs/audits/AUDIT_CHARACTER_2026-12-29.md` (domain label `character`; add the matching `game:*` labels — findings are title-specific).
