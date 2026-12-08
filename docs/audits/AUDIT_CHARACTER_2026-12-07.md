**HEAD**: 325a9f05f · **Baseline**: [`AUDIT_CHARACTER_2026-11-21.md`](AUDIT_CHARACTER_2026-11-21.md) (HEAD `a06d5f9db`) · **Audited**: Dim 1 (Ruleset Seam), Dim 2 (Derived Formulas), Dim 3 (Progression, Pools, Crime, VATS), Dim 4 (Population Boundary), Dim 5 (Coverage and Doctrine) · **Unchanged since baseline (skimmed)**: none. Every dimension had commits since 2026-11-21.

# Character / CHARAL Audit, 2026-12-07

`/audit-character` at default scope (delta-first, `--depth deep` on changed code), run solo against the frozen worktree. Nothing in the tree was edited, nothing was filed, and the engine was not launched.

## Executive Summary

**5 findings: 0 CRITICAL, 1 HIGH, 1 MEDIUM, 3 LOW.** All are NEW.

The two larger findings are in the same place: character creation writes the player's answer but nothing re-derives what that answer feeds.

- **HIGH (D4-01)**: on Fallout 3 and New Vegas the player's 13 skills are computed once from the Player record's SPECIAL (all 5 in both masters), so every skill stays 15 whatever the player picks.
- **MEDIUM (D4-02)**: on Skyrim and Oblivion a chosen race changes the body and `GetIsRace`, but the skills and racial abilities stay those of the Player record's race.

No coefficient checked in this run disagrees with its source. The rows new since the baseline (Skyrim block, Fallout barter) match their public sources and the masters' GMSTs; the barter row is not in any capture document (D1-01).

## Tests recorded

Pinned 1.100.0 toolchain, targeted filters only.

| Command | Result |
|---|---|
| `byroredux-core --features inspect`, filters `character:: stealth:: combat::` | 289 passed, 0 failed, 1 ignored (the VATS to-hit placeholder). Baseline total for the same three: 274 |
| `byroredux-plugin --lib`, `actor_value_derive oblivion_population oblivion_actor_values equip::` | 110 passed, 5 ignored |
| `byroredux-scripting --lib`, `oblivion_skill_use bleedout perk_entry_points crime_faction jail` | 130 passed, 1 failed: `audit_probe_is_essential_guard_under_quest_guards`. That test is not in the tree (`git status` clean, no such symbol); it is a stale probe from another audit in the shared target directory |
| bin, `resolve_inherited_call_sites profile follows chargen barter level_up skill_use_emit oblivion_rest limbs bow:: player_cast no_production_source_names` | 156 passed, 6 ignored |

Data probes: GMST byte scans of `FalloutNV.esm`, `Fallout3.esm`, `Skyrim.esm`, `Starfield.esm`; two small probes through `parse_esm` + `ResolvedNpc` (vendor class terminals, Skyrim player race). No `--ignored` test was run.

## Regression checks

The baseline's 28 findings (#7193-#7220) are closed. Their pins in the filters above are green. Spot-checked in code: `fMaxArmorRating` held to `0..=100` (#7194), Weakness to Normal Weapons kept (#7195), the `fAVD*` overlay through `finite_or` (#7200), no restated Player FormID literal (#7211). `effective_actor_level` is still one copy, `build_character_ruleset` is still the only production construction site (every other `CharacterRuleset::new` is in a test), and `barter.rs` holds no game test (#7550).

**Doctrine adjudication asked by the skill**: the Skyrim hand model's `index.game` tests (`inventory/catalog.rs`, `npc_spawn/equip.rs`) gate an equipment-slot model, not a character rule, so they are not filed here. `inventory/mod.rs::conditioned_item` is the same kind of case.

## Constant Verification Table

Rows from the baseline whose files changed only to fix its findings or to move onto `character/gmst.rs` (#7484, same accept/reject policy) carry over as PASS.

| Formula | Code | Source | Verdict |
|---|---|---|---|
| Skyrim shield block `0.45 + 0.2 x rating/100 x (1 + 0.015 x Block)` | `SkyrimBlockModel::reduction` | `charal-skyrim-ruleset.md` "Block damage reduction"; UESP *Skyrim:Block*; `Skyrim.esm` GMSTs | PASS |
| Skyrim weapon/torch block, base 0.30, scale 0.2 | same | same | PASS |
| Power-attack 0.66, then cap 85% | same | same | PASS |
| Fallout buy `1.55 - 0.45 x Barter/100`, floor 1.0 | `SkillLineBarter::FALLOUT`, `FalloutTrade::prices` | GECK *Barter System Formula*; both masters | PASS (not captured, D1-01) |
| Fallout sell `0.45 + 0.45 x Barter/100`, ceiling 1.0 | same | same | PASS (not captured, D1-01) |
| Item value at condition `base + (1-base) x 0.0316 x (10h)^1.5` | `barter/fallout.rs::ConditionValue` | GECK *Item Condition And Value*; masters author base and mult, not the exponent | PASS (not captured, D1-01) |
| `ShowBarterMenu` discount: buy x (1-d), sell x (1+d) | `FalloutTrade::prices` | GECK *ShowBarterMenu* example | PASS |
| `fAVD*` Health, AP, Carry Weight, Melee, Unarmed defaults | `fallout.rs` | FO3/FNV master GMSTs | PASS |
| Skill base `2 + 2 x governing + ceil(Luck/2)` | `base_skill` | `charal-fnv-fo3-ruleset.md` Skills; masters `fAVDSkill*Base` = 2 | PASS (value); player application FAIL (D4-01) |
| Tag bonus 15 | `tag_bonus` (`fAVDTagSkillBonus`) | both masters | PASS |
| Hand-to-hand weapons take the arm penalty, both arms | `limbs::arm_penalty_counts_both_arms` | `charal-fnv-fo3-ruleset.md` Crippled-limb effects (fan source, declared) | PASS |
| Starfield recovery = midpoint of Time Min/Max | `bleedout.rs::authored_recovery_secs` | module doc: declared engine choice (#6259) | Declared, not a finding |

## Coverage Matrix

| Family | Ruleset built and wired | Derived stats | Leveling | Regen wired | Affliction wired |
|---|---|---|---|---|---|
| Oblivion | yes | yes (6 rows) | skill use, 16 of 21 fed | Fatigue, Magicka | no |
| FO3 | yes | yes (skills seeded once, D4-01) | XP curve, menu spend | Action Points | no |
| FNV | yes | yes (skills seeded once, D4-01) | XP curve, menu spend | Action Points | no |
| Skyrim | yes | yes | skill XP, command spend | no | no |
| FO4 | yes | yes | XP curve, command spend | no | no |
| FO76 | no | no | no | no | no |
| Starfield | no | no | no | no | no |

Other rows: VATS runtime FO3/FNV (menu, playback, camera, per-part damage; limb condition is still never lowered by a hit); `block` Oblivion and Skyrim; `bow` Oblivion and Skyrim; `spell_cast` / `fall` / `armor_rating` Oblivion; `armor` Skyrim; barter FO3/FNV/Skyrim/FO4; crime Oblivion/Skyrim; detection FO3/FNV/Oblivion/Skyrim/FO4/Starfield.

## Findings

### CHAR-2026-12-07-D4-01: Fallout 3 and New Vegas player skills never follow SPECIAL
- **Severity**: HIGH
- **Dimension**: Population Boundary
- **Game**: FO3, FNV
- **Source**: `docs/engine/charal-fnv-fo3-ruleset.md:63` ("Base (chargen): `2 + 2·governing + ceil(Luck/2)` from SPECIAL")
- **Location**: `byroredux/src/chargen.rs:338-353`; `byroredux/src/inventory/catalog.rs:405`; `crates/plugin/src/esm/records/actor_value_derive.rs:665`
- **Status**: NEW
- **Description**: `base_skill` has one production caller, `derive_autocalc_actor_values`. For the player it runs once, when `build_player_character_template` derives from the Player `NPC_` record, and writes each skill as an authored base. Chargen then calls `set_base` on SPECIAL codes 5..=11 only. `player_derived_stats_system` refreshes `PlayerOnly` derived rows, and no ruleset row produces a skill.
- **Evidence**: The Player record in both `FalloutNV.esm` and `Fallout3.esm` has auto-calc clear and `DATA` SPECIAL `[5,5,5,5,5,5,5]`, so every skill is seeded at 2 + 10 + 3 = 15. After the Vit-o-matic raises Charisma to 8, Barter and Speech still read 15 instead of 21. `CharacterRuleset::actor_value` returns the authored base, so conditions see the stale value. The `fnv-new-game.sh` gate answers the SPECIAL screen with the values it was shown, so it cannot see this.
- **Impact**: Every FO3/FNV new game that moves a SPECIAL point has wrong skills: dialogue and quest skill checks, barter prices, the VATS skill term and detection. The same holds for any later SPECIAL change (an ability, a chem, `modav`). The Health and AP rows do follow, which hides it. There is no in-game workaround.
- **Related**: #1663 (NPC auto-calc population); `level_up::increase_skill` writes spent points into the same `base`.
- **Suggested Fix**: Treat the SPECIAL term of a player skill as a refreshed base, as the player pools are, and move level-up spends out of `base` (the saved `stored` layer already exists) so a refresh cannot erase them. Add a test that changes SPECIAL through `chargen::apply` and reads a skill.

### CHAR-2026-12-07-D4-02: A race chosen in character creation changes no skills or racial abilities
- **Severity**: MEDIUM
- **Dimension**: Population Boundary
- **Game**: Skyrim, Oblivion
- **Source**: the chosen race's `RACE` record (skill bonuses and `SPLO` list), which the engine already applies to NPCs
- **Location**: `byroredux/src/chargen.rs:330-337`; `byroredux/src/systems/character.rs` (`player_identity_sync_system`); `byroredux/src/inventory/catalog.rs:397-405`
- **Status**: NEW
- **Description**: `ChargenChoice::RaceSex` writes `CharacterIdentity`, syncs `Background.race_form_id` and rebuilds the body. `ActorValues`, `SpellList`, `RaceSpells` and the constant-spell modifiers were stamped by `attach_to_player` from the Player record's race and are not touched.
- **Evidence**: A probe through `ResolvedNpc` + `derive_resolved_actor_values` on `Skyrim.esm`: the Player record is `NordRace` (Illusion 15, Destruction 15, racial spells `000AA020`, `000E40C3`); the same record as `HighElfRace` gives Illusion 25, Destruction 20 and spells `000E40C8`, `00105F16`. A player who picks High Elf keeps the Nord column. `Game.ShowRaceMenu()` opens this page (GUI-PAGE-002); the PRD does not declare race stats out of scope. `AddRaceSpells` / `RemoveRaceSpells` also keep acting on the Nord list.
- **Impact**: Skyrim and Oblivion characters have the wrong starting skills and abilities for any race but the record's. Conditions on `GetIsRace` and actor values disagree about who the player is. FO3/FNV races carry no such stats.
- **Related**: D4-01; #5413 (`RaceSpells` stamp).
- **Suggested Fix**: On a race change, remove the old racial abilities and their modifiers, apply the new race's, and re-seed the race terms of the pools and skills; replay it after a load from the saved identity. If this is meant to wait for a later phase, state it in the chargen module doc and the PRD.

### CHAR-2026-12-07-D4-03: Fallout vendor services read the class from the Use-Traits terminal
- **Severity**: LOW
- **Dimension**: Population Boundary
- **Game**: FO3, FNV
- **Location**: `byroredux/src/barter/fallout.rs:11-15`
- **Status**: NEW
- **Description**: `services` takes the auto-calc class from `npc.r#traits.class_form_id`. Class rides "Use Stats" (`ResolvedNpc::stats`: "SPECIAL / class / level"), which every other class reader uses. The `resolve_inherited_call_sites_are_enumerated_and_pinned` guard counts calls, so a wrong-terminal field read passes it.
- **Evidence**: Through `ResolvedNpc` the two terminals name different classes on 203 FNV and 207 FO3 actors. None of those has the auto-calc service bit, so no vanilla vendor is affected today.
- **Impact**: A modded vendor that inherits traits and stats from different templates sells the wrong item categories.
- **Suggested Fix**: Read `npc.stats.class_form_id`, with a test whose two templates disagree.

### CHAR-2026-12-07-D1-01: The Fallout barter row is in no capture document
- **Severity**: LOW
- **Dimension**: Ruleset Seam
- **Game**: FO3, FNV
- **Source**: GECK wiki *Barter System Formula* and *Item Condition And Value*
- **Location**: `crates/core/src/character/profile.rs:249-261`; `docs/engine/charal-fnv-fo3-ruleset.md`
- **Status**: NEW
- **Description**: `SkillLineBarter::FALLOUT` carries seven coefficients, and the price floor, ceiling and condition formula live in `barter.rs` / `barter/fallout.rs`. The FO3/FNV capture, the stated authority for every constant, has no barter section; Skyrim and FO4 have one.
- **Evidence**: A search of `docs/engine` finds no `fBarterBuyBase` or `fItemConditionValue`. The values themselves are correct (table above).
- **Impact**: The next audit or edit has nothing in the repo to check the numbers against.
- **Suggested Fix**: Add a "Barter prices" section citing the two GECK pages and the `ShowBarterMenu` discount.

### CHAR-2026-12-07-D5-01: Feature-matrix character rows predate the VATS runtime and Skyrim block
- **Severity**: LOW
- **Dimension**: Coverage and Doctrine
- **Game**: FO3, FNV, Skyrim
- **Location**: `docs/feature-matrix.md:297`, `docs/feature-matrix.md:299`; `docs/engine/vats-limb-captures.md:10`
- **Status**: NEW (#6769 fixed an earlier wording of the VATS row)
- **Description**: The VATS row says "console-driven ... no menu, per-limb damage, playback or camera". The menu (#6648), per-part damage (`83e9c6c92`), playback and camera (#6647) have shipped; ROADMAP's #6350 row says so. The rule-row line marks `block` unsupported on Skyrim, which has had it since `1ec097d90`. Separately, the limb capture list still labels the un-cripple threshold VATS-LIMB-005, which the PRD moved to VATS-LIMB-012.
- **Impact**: The status floor under-reports two shipped systems.
- **Suggested Fix**: Rewrite the two rows (limb condition lowering is still absent) and relabel the capture entry.

## Known-Open Register

Confirmed still true and not re-filed:

- VATS: #6350 and #6644-#6650. `mark_gone` still has no caller; limb condition is never lowered; the to-hit order is reconstructed and its ground-truth test is ignored with empty capture lists.
- `affliction_tick_system` has no scheduler registration.
- FO3/FNV tag-skill per-level formula and the AP / Crit / Melee / Unarmed NPC scope (#2937) remain documented gaps.
- FO76 and Starfield have no ruleset builder.
- #6940 (FO4 Training ranks cycle under `levelup perk`).

Next step: `/audit-publish docs/audits/AUDIT_CHARACTER_2026-12-07.md` (domain label `character`).
