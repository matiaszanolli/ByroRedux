# CHARAL — FNV / FO3 character ruleset (data capture)

Living capture of the **Fallout: New Vegas** and **Fallout 3** `CharacterRuleset`
(CHARAL §5) — the **skill-based** Fallout family (SPECIAL + skills + XP), as opposed
to FO4's perk-only model ([charal-fo4-ruleset.md](charal-fo4-ruleset.md)). FO3 and FNV
share ~90 %; per-game deltas are called out. Rows are **BUILT** (already implemented),
**LOCKED** (sourced), or **PENDING**. No guessing ([[feedback_no_guessing]]). Parent:
[charal.md](charal.md).

The SPECIAL→skills auto-calc population already shipped here (#1663,
`actor_value_derive.rs`) — see [[actor_value_population]]. This doc records the full
ruleset around it.

## Attributes — LOCKED

7 SPECIAL, AV codes 5–11 (identical to FO4), EditorIDs `Strength`…`Luck`. Chargen:
each starts at **5**, 40 total (vs FO4's 1+21). Range 1–10.

## Skills — BUILT (auto-calc) + LOCKED (governing table)

13 skills each. **FNV display names:** Barter, Energy Weapons, Explosives, Guns,
Lockpick, Medicine, Melee Weapons, Repair, Science, Sneak, Speech, Survival, Unarmed.
**FO3:** same minus {Guns, Survival}, plus {Small Guns, Big Guns}.

The record identities do not follow both New Vegas display-name changes:
`AVSmallGuns` displays as **Guns**, `AVThrowing` displays as **Survival**, and the
still-authored `AVBigGuns` displays as **Big Guns - OBSOLETE**. CHARAL therefore
uses separate 13-entry rosters: FO3 includes `SmallGuns` + `BigGuns`; FNV includes
`SmallGuns` + `Throwing` and deliberately excludes obsolete `BigGuns`. The parser
boundary normalizes the lineage-wide `AV` prefix, so these table keys remain the
record-identity suffixes rather than wire-format spellings.

Governing SPECIAL (per `actor_value_derive.rs::SKILLS`, geckwiki *SPECIAL*):

| Skill | Gov | | Skill | Gov |
|---|---|---|---|---|
| Barter | Charisma | | Repair | Intelligence |
| Energy Weapons | Perception | | Science | Intelligence |
| Explosives | Perception | | Sneak | Agility |
| Guns *(FNV)* | Agility | | Speech | Charisma |
| Lockpick | Perception | | Survival *(FNV)* | Endurance |
| Medicine | Intelligence | | Unarmed | Endurance |
| Melee Weapons | Strength | | Small Guns *(FO3)* | Agility |
| | | | Big Guns *(FO3)* | Endurance |

**Skill base (auto-calc), BUILT:** `skill = 2 + 2·governing + ceil(Luck/2)`
(geckwiki *Derived Skill Settings*; `fAVDSkillBase=2`, `…PrimaryBonusMult=2`,
`…LuckBonusMult=0.5`). Worked: END 5 + Luck 5 → Unarmed 15. Re-confirmed by the
*Speech (FNV)* page (CHA 5 + Luck 5 → Speech 15), same formula.

**Skill *checks* are consumer-side, not ruleset data** — FNV changed them from FO3's
probabilistic "% chance" to a **deterministic threshold**: a dialogue option unlocks iff
`skill ≥ required` (100% success, can't save-scum). That is exactly a `GetActorValue
(skill) ≥ N` condition on the dialogue/quest record — the **already-wired** GetActorValue
path ([[condition_system]], #1663), no new CHARAL machinery. The per-check thresholds
(15/20/25/… on each NPC) are quest data, not ruleset. So CHARAL produces the skill AV;
the scripting/condition layer consumes it — same boundary as Karma/Reputation effects.

## Skill progression (PLAYER) — LOCKED

Three components stack into a player skill value:

**1. Base (chargen)** — `2 + 2·governing + ceil(Luck/2)` from SPECIAL (BUILT, above).
It follows SPECIAL for as long as the character lives (#7805): the FO3/FNV rulesets
carry each skill as a player-only derived row, refreshed like Health and AP. Level-up
points sit in the saved `stored` layer, apart from that base. A `SetActorValue` on a
player skill reads back the value written and still moves with later SPECIAL changes
(an engine choice).

**2. Tag skills** — pick **3**; each gets a flat **+15** (FO3 *and* FNV — the Skill
Rate page: FO3 "no longer increase twice as fast, instead a 15 point increase"; FNV
"function the same as before"). The classic +20 % / 2×-growth model is **FO1/2 only**;
in FO3/FNV a tag is purely +15.

**3. Skill Rate** — points allocated **per level-up** (a.k.a. "Skill Rate", a derived
stat governed by Intelligence):

| Game | Skill Rate / level | Educated perk | Notes |
|---|---|---|---|
| **FO3** | `10 + Intelligence` | **+3**/level | INT 10 → 20 (23 w/ Educated) |
| **FNV** | `10 + Intelligence/2` | **+2**/level (L4+) | odd-INT 0.5 **carries** (INT 9 → 14,15,…); max 17/level |

Sources: fandom *Skill point* + *Skill Rate* (2026-06-29, cross-confirmed). Temporary
INT (apparel/chems) does **not** change Skill Rate — only the base INT at level-up.
This is the skill-based analog of FO4's "SPECIAL-or-perk" point; together with the
base + tag it's the **complete player skill model** for FO3/FNV.

> **NPC auto-calc growth** is a *separate* mechanism (the engine distributes points by
> class skill weights, not free player allocation) and the per-level distribution rule
> is still uncited — but the **+15 tag bonus is now confirmed** and `10+INT`-style is
> the sourced pool-size candidate. Standing [[actor_value_population]] deferral, now
> narrowed to just the NPC distribution rule.

## Derived statistics

| Stat | Gov | FO3 formula | FNV formula | Status |
|---|---|---|---|---|
| Health (player) | END + level | `90 + 20·END + 10·Level` | `100 + 20·END + 5·(Level−1)` | **BUILT** — `fallout3_ruleset`/`falloutnv_ruleset` encode exactly these, `.player_only()` scope. Sourced from the authored player GMSTs (`fAVDHealthEnduranceMult` = 20, `fAVDHealthLevelMult` = 10 FO3 / 5 FNV, `fAVDHealthEnduranceOffset` = 0.0 in both masters) and the fandom *Hit Points* page; #5342 restored this row after #5238 replaced it — the two scopes are different rows, not one |
| Health (NPC) | END + level | `base + 5·(END−1) + 5·(Level−1)` | same | **BUILT** (#5238 — authored `fAVDNPCHealth{Endurance,Level}Mult` = 5/5, exe-default `fAVDNPCHealthEnduranceOffset` = −1 on the END term, engine-hardcoded level anchor −1 (#5340); 15/15 synthetic pin whose inputs are the masters' own `DATA` bytes + 3 end-to-end real-master asserts) |
| Action Points | AGI | `65 + 2·AGI` (cap 85) | `65 + 3·AGI` (cap 95) | **BUILT** (formula sourced; the GECK *Stats Tab — NPC* "Reported Stats" list has **no AP entry** (#5240), corroborating #2937's conservative player-only choice) |
| Carry Weight | STR | `150 + 10·STR` | `150 + 10·STR` | **BUILT** (actor-general) |
| Critical Chance | Luck | `Luck × 1%` (cap 10%) | `Luck × 1%` (Luck>10 inert) | **BUILT** (formula LOCKED, `critchance` AV; **scope SOURCED actor-general** — GECK *Stats Tab — NPC*: "Generally the same as the NPC's luck" (#5240); pinned by `fo3_fnv_geck_npc_page_scopes_the_shared_derived_rows`) |
| Melee Damage | STR | `STR × 0.5` | `STR × 0.5` | **BUILT, scope CONFLICTED** (#5240) — the GECK *Stats Tab — NPC* page says "**Melee Damage: Not used.**" for NPCs, but whether that means the AV never enters NPC attack math (→ player-only) or only that the dialog field is inert is unadjudicated; code keeps the actor-general `0.5·STR` bonus (`melee_damage_charal_bonus`) until xNVSE `ActorValueOwner` usage or an in-game NPC melee measurement settles it. Pinned by `fo3_fnv_geck_npc_page_scopes_the_shared_derived_rows` |
| Unarmed Damage | **Unarmed skill** | `ceil((10 + Unarmed)/20)` | same | **BUILT** (formula LOCKED, skill-governed; **scope SOURCED actor-general** — GECK *Stats Tab — NPC*: "Calculated from the Unarmed skill" (#5240); same pin) |
| Radiation Resistance | END | `(END−1)·2` (cap 85%) | `(END−1)·2` (cap 85%) | **BUILT** (actor-general, `RadResist` AV; GECK *Stats Tab — NPC*: "Derived from the NPC's Endurance" — #5240) |
| Poison Resistance | END | `(END−1)·5` (uncapped) | `(END−1)·5` (uncapped) | **BUILT** (actor-general, hidden, `PoisonResist` AV; GECK *Stats Tab — NPC*: "Derived from the NPC's Endurance" — #5240) |
| Pickpocket chance | **Sneak skill** | `floor(40+0.6·Sneak−ceil(V/2)−0.6·TargetSneak)`, clamped [5,85]% | same (FNV shares FO3's engine) | **LOCKED** (§below, gameplay input) |

Body-condition AVs (7) — base **100**, GECK *Stats List*. FO3/FNV seed the seven
limb-condition actor values at 100: `PerceptionCondition`, `EnduranceCondition`,
`LeftAttackCondition`, `RightAttackCondition`, `LeftMobilityCondition`,
`RightMobilityCondition`, `BrainCondition` (the AV-name list lives in
`crates/plugin/src/consumables.rs::BODY_CONDITION_VALUES`). Consumed by the
CHARAL profile as `body_condition_base: Some(100.0)` on the `FALLOUT3` and
`FALLOUT_NEW_VEGAS` rows (`crates/core/src/character/profile.rs`, #4447 —
Oblivion/Skyrim+ profiles leave it `None`).

Health (NPCs, #5238): `base + fAVDNPCHealthEnduranceMult·(END + fAVDNPCHealthEnduranceOffset)
+ fAVDNPCHealthLevelMult·(Level + level_anchor)` — both masters author the
mult pair at **5.0 / 5.0** (FormIDs 0xAE66A / 0xAE66B, measured with
`crates/plugin/examples/health_gmst_dump.rs`), the offset is an **exe default of −1.0**
(Fallout3.exe packed default-GMST table; neither master authors an override; GECK settings
list corroborates the setting), and `base` is each record's own `DATA` Base Health (GECK
*Stats Tab — NPC*: "Health is calculated with Endurance and level. This value is then added
to that result."). #5340 — the level anchor is an **engine-hardcoded −1.0**, not the
Endurance offset: no level-offset GMST exists in either exe (`strings` sweep), and the
authored player-side `fAVDHealthEnduranceOffset` is 0.0 while the player formula still
reads `(Level − 1)`. On vanilla data the split is value-identical to the old per-term
binding (END −1, Level −1 → the −10 constant). The 15 vanilla infobox `hp` samples are
pinned by `fo3_fnv_npc_health_curve_reproduces_the_vanilla_samples` (8 FNV + 7 FO3, inputs
from the masters' `DATA` bytes) plus 3 end-to-end real-master asserts in
`fo3_fnv_named_npc_health_matches_the_authored_curve`. The player formulas
(`fAVDHealthEnduranceMult` = 20, `fAVDHealthLevelMult` = 10 FO3 / 5 FNV; both overlaid from the load order, #6756 — the `100` in `100 + …` is engine-supplied and no master authors it) are the separate
`Health (player)` row above — NPCs never read them.

Carry Weight: `fAVDCarryWeightsBase` = 150 (the masters' own spelling, with an `s`) and `fAVDCarryWeightMult` = 10, read from the load order's merged GMSTs with those as fallbacks (#6756) — actor-general (NPCs/companions
too), same GMST family as FO4 (`Base=200, Mult=10`) and FO76 (`Base=150, Mult=5` —
full formula `150 + 5·STR`, confirmed directly on re-fetch 2026-07-03, not just the
mult); FO4 only raised the base, FO76 only lowered the mult. Source: fandom *Carry
Weight*.

Critical Chance: base `Luck × 1%` is the `critchance` AV; the per-hit crit is
`base × weapon Critical Multiplier` plus FNV's `fVATSCriticalChanceBonus` in VATS — the weapon multiplier is a
combat-layer factor, not part of the derived AV, and the full built formula is under *Critical hits and on-hit
knockdown* below. FO4's Luck instead drives crit-meter *recharge* (table-based) — different mechanic, same
governing stat. Source: fandom *Critical Chance*.

Unarmed Damage: `ceil((10 + Unarmed)/20)` — governed by the **Unarmed *skill***, not
STR (the page is explicit: STR drives Melee Damage only). Added to unarmed weapon /
bare-fist damage; VATS doesn't double the bonus. Source: fandom *Unarmed Damage*.

> **Design signal for `DerivedStatFormula` (new):** an FO3/FNV derived stat can be
> governed by a **skill** AV, not just a SPECIAL attribute — so derivation **chains**
> (Unarmed Damage ← Unarmed skill ← `2+2·END+ceil(Luck/2)` ← SPECIAL). The formula's
> *input* must be any AVIF id (attribute **or** skill), and a deriver must resolve the
> skill layer before the stats that depend on it. Adds to the FO4-derived
> kind {Absolute, Multiplier} + scope {player, actor-general} refinements.

Pickpocket chance (source: fandom *Sneak (Fallout 3)*, 2026-07-03):

```
SuccessChance = floor(40 + 0.6·PlayerSneak − ceil(ItemValue/2) − 0.6·TargetSneak)
              clamped [5%, 85%]
```

A **third confirmed skill-chained derivation** alongside Unarmed Damage (← Unarmed
skill) and the auto-calc base itself — this one takes **two** Sneak-skill inputs
(attacker's and the target NPC's) plus a per-transaction `ItemValue` that isn't an
actor value at all (the item's condition-adjusted price). That third input is why this
doesn't fit `DerivedStatFormula`'s two-input shape even before the `ceil` sub-term —
it routes as a gameplay-system input (the pickpocketing subsystem), same bucket as
FO4's persuasion/barter (`charal-fo4-ruleset.md`), not the `derived` table. Sourced
from a GECK-wiki-cited community breakdown, not a wiki-editorialized approximation —
cap floor/ceiling (5%/85%) explicitly stated, independent of Stealth Boy or any other
modifier (those apply to Sneak itself upstream, not this formula). **Confirmed
identical in FNV** (source: fandom *Sneak (Fallout: New Vegas)*, 2026-07-03, same
citation) — FNV explicitly inherits FO3's pickpocket math unchanged.

**`ItemValue` itself resolved** (source: fandom *Equipment condition*, 2026-07-03):
`DisplayedValue = floor(BaseValue × Condition^1.5)`, where `Condition = CurrentHP /
MaxHP ∈ [0,1]`. This is the exact quantity the pickpocket formula's `ItemValue` term
reads — a condition-scaled item price, not the item's flat base value (explaining the
wiki's own worked example: a 225-cap pistol at 50% HP displays as 79 caps, not 112).
This formula, and the rest of that page (weapon-damage/armor-DR degradation curves,
per-shot condition decay rates), is **equipment/item-system data, not a character
stat** — same "confirmed real, deliberately not CHARAL's" treatment as Sneak
Detection above, recorded only to close out what `ItemValue` means.

### Lockpick skill (FNV) — deterministic threshold gate + skill-XP reward, force-lock chance PENDING

Source: fandom *Lockpick (Fallout: New Vegas)* + *Lock (Fallout: New Vegas)*, 2026-07-04.
Auto-calc base reconfirms the standard formula (`2 + 2·Perception + ceil(Luck/2)`, worked
PER 5 + Luck 5 → 15) and Skill Rate (`10 + INT/2`, `+2` Educated) — no new numbers there,
just a second cross-confirmation. Two genuinely new items:

**Lock difficulty is a 5-tier deterministic gate**, same "skill ≥ required, no roll"
shape already established for dialogue checks (§ above), keyed off Lockpick specifically:

| Difficulty | Required Lockpick | XP reward |
|---|---|---|
| Very Easy | 0 | 20 |
| Easy | 25 | 30 |
| Average | 50 | 40 |
| Hard | 75 | 50 |
| Very Hard | 100 | 60 |

The **XP reward column is new**: a second confirmed instance of the "XP-award trigger"
gap already flagged in `charal.md` §7.1 (there: companion-assisted kills need the player
to deal ≥30% of the damage) — this one grants flat XP on a **successful skill-gated
action** (opening the lock), not a kill at all. `LevelingModel` still has no home for
either shape; recording this here so the eventual XP-award-trigger design has two real
data points instead of one.

**Force-lock chance is explicitly gated by Lockpick + difficulty but the closed formula
is NOT given** on either page ("the probability of success for this action depends on
the Lockpick skill and the difficulty of the lock" — no numbers). Per [[feedback_no_guessing]],
left as **PENDING**, not derived from the pick-difficulty table by inference — a genuine
open item, distinct from the picking-minigame path (which is skill-gated access only, no
roll once the gate passes) and from Skyrim/FO3's *Sneak Detection* "real formula, wrong
layer" cases (this one has no formula captured at all yet, wrong-layer doesn't apply).

**Engine policy (2026-12-29, #8144).** The engine has no minigame, so its instantaneous
pick is the force attempt over the deterministic gate above: it opens when the player's
Lockpick clears the lock level and **breaks the lock** otherwise. Terminal hacking has the
same five tiers on Science from the Fallout Wiki *Hacking (Fallout: New Vegas)* table
(0/25/50/75/100); a terminal's tier is its `TERM` `DNAM` base hacking difficulty, and a
failed hack locks it out. Infiltrator's *Ignore Broken Lock* (hook 32) and Computer Whiz's
*Ignore Locked Terminal* (hook 20) each grant one extra attempt, spent on the next failure
(PERK-HOOK-014). The force-lock *chance* stays PENDING and unused: the engine's gate is
deterministic.

### Chem addiction — the GECK Addiction Formula and UMON (FO3 / FNV)

Sources: GECK wiki *Addiction Formula*, *UMON*, *GetSpellUsageNum*, *Ingestible*,
*Actor Effect*; xEdit `wbDefinitionsFNV.pas` `ALCH.ENIT`; the vanilla masters'
`fAddictionUsageMonitorThreshold` (70.0) and the ingested withdrawal `SPEL`s.

An ingestible can addict only when both its *Addiction Chance* and its *Withdrawal Effect*
(the `ENIT` FormID, a `SPEL` of type *Addiction*) are non-zero. The withdrawal is the
actor effect the player carries while addicted: `WithdrawalJet` and kin are `SpellType::Addiction` constant spells —
their `MGEF` value modifiers (Recover, Detrimental) are the withdrawal penalties and last
until the spell is removed (the GECK's "duration is ignored").

- **No UMON effect** in the ingestible's effects: the base chance is the authored
  *Addiction Chance* (a fraction, 0.1 = 10%), modified by the *Modify Addiction Chance*
  perk entry point (hook 23; ChemResistant multiplies it by 0.5).
- **With UMON** (the hard-coded `UMON` Base Effect, EFID `0x0000014F`, which has no `MGEF`
  record): each use adds the effect's magnitude (Jet's 30) for its estimated duration
  (30 h); `GetSpellUsageNum` is the number of active uses times that magnitude. Below
  `fAddictionUsageMonitorThreshold` (70) no addiction is applied; from there the chance is
  `(usage - threshold) / 100`, then modified by hook 23. The authored *Addiction Chance*
  is ignored on this branch.
- The roll is made on every use while the actor does not already carry the withdrawal
  spell; a hit adds it to `SpellList` (applying its constant modifiers) and counts the
  `Times Addicted` misc stat. The GECK adds that a withdrawal's effects are suspended
  while the actor is under the ingestible that caused it; the engine does not model that
  suspension, nor the `Cure Addiction` effect archetype (vanilla leaves it unused).

### Survival skill — consumable effect multiplier (FNV) — LOCKED, fourth skill-chained formula

Source: fandom *Survival (Fallout: New Vegas)*, 2026-07-04. Survival's base value
already matches the general auto-calc formula (`2 + 2·END + ceil(Luck/2)`, worked
END 5 + Luck 5 → 15) — confirming the skill row above. The new capture is Survival's
*consumer-side effect*, which is itself a formula, not just a governed AV:

```
|Effect| = floor(|Base| × (1 + Survival/50))
```

Applies at **consumption time** (not craft time) to every stat delta a food/drink item
carries — HP/stat gain *and* the Hardcore-mode Dehydration/Starvation/Sleep deltas —
up to a **3×** multiplier at Survival 100. It does **not** touch a food's Radiation. This
is a **fourth** confirmed skill-chained derivation alongside Unarmed Damage (← Unarmed),
Pickpocket chance (← Sneak), and Rad-X potency (← Medicine, noted above) — same shape:
`DerivedStatFormula`-style scaling gated behind a skill AV, but applied to a *per-item*
base rather than a fixed stat, so it's a gameplay-system (consumables) input, not a
`derived`-table row — same boundary reasoning as Pickpocket chance.

**Why this matters for CHARAL beyond a skill footnote**: Dehydration, Starvation, and
Sleep (the three Hardcore-mode meters) are **undocumented in CHARAL until now** and are
exactly the shape of **§4.6's affliction family** ([[charal_character_layer]],
`crates/core/src/character/affliction.rs`) — a monotonic pool AV with threshold-gated
penalty bands (Rads/poison's sibling, not a new mechanism). Hardcore mode is therefore
**three more `AfflictionTable` instances** on the existing mechanism, gated behind a
single game-mode flag (Hardcore on/off), rather than new machinery — mechanism-built,
thresholds/bands still PENDING (no *Dehydration*/*Starvation*/*Resting* page pulled
yet). The Survival multiplier above is the **input-scaling layer** that feeds pool
deltas before they hit those bands, same relationship Rad-X's Medicine-scaled potency
has to the Radiation pool.

### Sneak Detection (FNV) — LOCKED, but an AI/stealth subsystem, not a CHARAL stat

Source: fandom *Sneak (Fallout: New Vegas)*, 2026-07-03. Unlike FO4/FO76 (both wikis
say the detection formula is "unknown"), the shared FO3/NV GECK engine's detection
math has been fully reverse-engineered:

```
Detection = Attenuation·(Sound + Visual + DetectorSkill/2) − TargetSkill/2 − 35
TargetSkill = SneakSkill + 5·(TargetLevel − DetectorLevel)
                + max(50 − 10·TargetLevel, 0) − Armor        # 0 if not sneaking
DetectorSkill = (10 + 8·Perception) × DetectorState           # 0.8 / 1.2 / 1 by AI state
Attenuation = ((MaxDist − distance) / MaxDist)²                # MaxDist 2500 in / 5000 out
```

`DetectorState` (same source page, same `<math>` block as the Sound/Visual
sub-expressions above): `0.8` if the detector is asleep or already fighting the
target being checked (less alert about a threat it's already engaged with),
`1.2` if the detector is alert, has lost a target, or is fighting someone
*other* than the target being checked (on edge), else `1.0`. Implemented as
`DetectorState::{SleepingOrFightingThisTarget, AlertLostOrFightingOther,
Normal}` (`crates/core/src/stealth.rs`). **Superseded (M65, #6911):** `Fallout3.exe`'s
formula (`0x57e300`) computes the factor as `1 + alert·fSneakAlertMod +
sleeping·fSneakSleepBonus + notCombatTarget·fSneakCombatMod`, so `stealth.rs` now
reads every coefficient from the load order's settings, and this grouping is kept
only as the capture's record (`docs/engine/sneak-detection.md` §4.2).

`Detection < −20` = undetected, `−20..0` = suspicious, `> 0` = detected.
`TargetSkill` is FNV's addition over FO3 — it's the first confirmed instance of a
Bethesda formula reading **both actors' levels**, not just the subject's
SPECIAL/skills.

**Sound and Visual sub-expressions** — captured 2026-08-30 (#3482). Until this pass
the section said only that `Sound` and `Visual` "fold in movement/weapon-noise level,
light level + night-eye, and armor class", which left the ~dozen coefficients
`crates/core/src/stealth.rs` transcribes with **no line in this document to be checked
against**. They are all on the same source page, in the same `<math>` block as the
four expressions above:

```
SoundMultiplier   = 1.6   if Detector has LOS to Target
                    0.16  otherwise
Sound             = SoundMultiplier × (MovementSound + 2 × ActionSound)
MovementMultiplier= 0     if Target is stationary or has Silent Running
                    1.5   if Target is running
                    1     otherwise
MovementSound     = (12 + EquippedWeight/2) × MovementMultiplier

Visual            = 0                             if Detector has no LOS,
                                                  or Target is Invisible/Chameleon
                    Light × (1 + VisualMovement)  otherwise
nighteye          = 3     if Detector has Night Eye, else 1
Light             = 1.4 × min(100, LightLevel × nighteye)
VisualMovement    = 0     if Target is not moving
                    0.01  if Target is moving but not running
                    0.21  if Target is running
```

| ActionSound | value |
|---|---|
| Loud | 100 |
| Normal | 50 |
| Silent | 10 |
| No action performed | 0 |

| Armor | penalty |
|---|---|
| Heavy | 20 |
| Medium | 10 |
| Otherwise (light) | 0 |

Notes carried over verbatim from the source page, because both are easy to get wrong
from the formula alone:

* *Action Sound* is the **Weapon Sound Detection Level** — the sound a weapon makes
  when fired / swung / thrown / detonated, not an ambient property of the actor.
  FNV's silent weapons are "undetectable in terms of their action sound".
* The **Armor penalty is for armor, not for helmets**.
* Light levels "are not well-understood" and are documented on the page only "to give
  a sense of how stealth works" — the `1.4` / `min(100, …)` shape is sourced, the
  *units* of `LightLevel` are not.

**One modelling choice this document owns, not the source** (disclosed rather than
guessed, per [[feedback_no_guessing]]): the source treats Silent Running as a special
case of the **sound** branch only (`MovementMultiplier = 0` for "stationary **or** has
Silent Running") and never mentions it in `VisualMovement`, which discriminates on
motion alone. `stealth.rs`'s `MovementState` enum collapses "movement state" and "has
the Silent Running perk" into one value, so it has to pick a `VisualMovement` for
`SilentRunning`; it picks `0.01` ("moving but not running"). A target sprinting with
the perk is arguably `0.21` under the source's own wording. Resolving it needs the
perk split out of the movement enum, which needs the perk/AI layer that does not
exist yet — recorded here so the choice is visible instead of looking sourced.

**Why this stays out of CHARAL**: it's governed by the Sneak **skill** (which CHARAL
already produces), but consumes ~10 non-AV, non-CHARAL inputs (distance, indoor/
outdoor, per-weapon noise rating, light level, movement state, AI alert state, the
*other* actor's level) that belong to the perception/AI subsystem, not character
progression. Recording it here only so "Sneak detection formula" isn't re-queried
later expecting a CHARAL-shaped answer — it's real and sourced, just one layer
downstream of what CHARAL owns (same boundary as V.A.T.S. accuracy / persuasion /
barter, just with far more non-CHARAL inputs).

**Verification status (corrected 2026-08-30, #3482)**: every coefficient above was
re-read against the source page on 2026-08-30 and matches `crates/core/src/stealth.rs`
exactly. Before that pass the file's "verified" status was an **attribution chain with
nothing at the end of it** — the 2026-08-20 and 2026-08-24 audit reports both deferred
to "the 2026-08-16 sweep verified it", and the 2026-08-16 report mentions `stealth.rs`
only as an ownership reference, verifying nothing in it; the 2026-08-15 report says in
so many words that its 26 verified Dimension-2 constants "are not these". The gap was
never in the transcription (it is correct) but in this document: it recorded the four
top-level expressions and *prose* for the rest, so the sub-coefficients were
unfalsifiable from the repository. `stealth.rs`'s tests now pin each captured constant
to an exact value (`*_matches_the_source_table` / `*_matches_the_captured_*`), on top
of the original monotonicity checks.

**Math BUILT 2026-07-03** (`crates/core/src/stealth.rs`, new top-level `stealth`
module — deliberately a sibling of `character`, not inside it, per the boundary
above): `DetectionInputs` + `detection_score()` is a direct, tested transcription of
the formula (structural/monotonicity checks plus the #3482 exact-coefficient pins,
since the source gives no worked numeric example for the *full* formula, unlike most
CHARAL rows). **Math only, no ECS wiring.** As of #3878 (2026-09-06), the module's
own deferral note is corrected: `PACK` parsing (#446) is CLOSED and an AI-package
evaluator (`package_conditions_pass`, `ambient_ai_package_system`) already runs
unconditionally as a `Stage::Update` exclusive, and M42 has delivered seven
procedure runtimes. The genuinely missing pieces are narrower —
line-of-sight/vision, alert state, and a sneak/crouch flag still don't exist —
so the stub is *unscheduled*, not *blocked*. Mirrors how the CHARAL affliction
mechanism (`crates/core/src/character/affliction.rs`) was built ahead of its
threshold data: the reusable, correct piece lands now; ECS wiring waits for
those three components.

Melee Damage: `STR × 0.5` — an **additive** bonus to Melee Weapon damage (VATS doubles
base before STR is added; Unarmed has its own stat above). Cross-game arc: FO1/2
`STR − 5` → FO3/FNV `STR × 0.5` (both additive) → FO4 `1 + STR/10` (multiplier). Source:
fandom *Melee Damage*.

Radiation Resistance: `(Endurance − 1)·2 = 2·END − 2`, **identical FO3==FNV**, capped at
**85 %** (both). Worked: END 5 → 8 %. A `RadResist` derived AV expressed as a percentage
(0–85) — actor-general (governed purely by END, no player-only flag). Armor / Rad-X /
perks add on top via the AV mod layers, *not* the base formula: the **Rad Resistance
perk** = +25 % (FNV, 1 rank) → `permanent_mod`; **Rad-X (FNV)** = `(25 + Medicine/2) %`
(→ 75 % at Medicine 100) → `temporary_mod`, and note its magnitude is itself a small
derived formula **chaining off the Medicine *skill*** (same skill-chain shape as Unarmed
Damage). FO1/2 used `END·2` (out of scope). This is the **resistance half** of the
radiation *affliction family* — the `Rads` pool AV + the poisoning threshold→SPECIAL-
penalty band are the other half. **The mechanism for that other half is now BUILT**
(`crates/core/src/character/affliction.rs`, 2026-07-03: `AfflictionTable` +
`AfflictionStatus` + `reevaluate_affliction`/`affliction_tick_system` — see
`charal.md` §4.6); the actual FO3/FNV Rads pool→penalty threshold *numbers* are still
pending the *Radiation poisoning* page — no shipped table exists yet, mechanism-only. (The HUD's RAD gauge is documented under *VATS tuning, Action Points regen and the radiation gauge* below.)
Source: fandom *Radiation Resistance*.

Poison Resistance: `(Endurance − 1)·5 = 5·END − 5`, **identical FO3==FNV**, the
**Radiation-Resistance twin** — same `(END−1)·k` shape, coefficient **5** instead of 2.
Worked: END 5 → 20 %. **No documented FO3/FNV cap** (so the formula is left uncapped —
don't invent one; FO1/2's 75/95 % caps are out of scope). A **hidden** `PoisonResist`
derived AV (FO3/FNV don't surface it on the Pip-Boy), actor-general. Boosters (Snakeater
/ Tribal Wisdom / gecko-backed armor / antivenoms) layer via the AV mods, not the base
formula. The *poison affliction* mirror of radiation: poison damage also applies a
**temporary SPECIAL debuff** (explicit on the FO4 page), so the same `{pool damage +
resistance AV + SPECIAL-penalty via temporary_mod}` affliction shape covers both — two
members now, confirming it's a reusable family, not a radiation one-off. Source: fandom
*Poison Resistance*.

Action Points: `65 + 2·AGI` (FO3, cap 85) / `65 + 3·AGI` (FNV, cap 95) — same
`fAVDActionPoints{Base,Mult}` GMST family as FO4 (`60 + 10·AGI`) and FO76
(`105 + 10·AGI`); base 65, AGI mult 2→3→10 across the line. Source: fandom *Action
Points*.
>
> **#2937 — NPC scope not sourced here.** This page confirms the FO3/FNV *formula*
> only. (#5240 update: the GECK *Stats Tab — NPC* "Reported Stats" list — which
> covers crit, unarmed and both resists as NPC-derived — has **no Action Points
> entry at all**, consistent with the conservative `player_only` choice below;
> absence of evidence is still not a scope citation, so the row stays
> conservative pending an engine-side check.) **A scope lead, recorded under #6436:**
> the GECK pages for the formula's two GMSTs word it per *actor* — *fAVDActionPointsBase*:
> "the base amount of action points available to **an actor** regardless of their
> agility value"; *fAVDActionPointsMult*: "how many additional action points **an
> actor** has for each point of agility" (`geck-uesp-wiki/(main)/FAVDActionPointsBase.wiki`
> and `…Mult.wiki`; masters author FNV `65`/`3`, FO3 `65`/`2`). That is weak wording —
> it does not say NPCs derive AP this way, and *Stats Tab — NPC* still has no AP entry
> — so it does not move the scope off `player_only`. It also does not contradict it:
> FO3/FNV NPCs carry no AP actor value, so the live AP lane runs for the player only
> regardless. Keep `player_only` until an engine-side check settles it. Unlike Carry Weight above ("actor-general (NPCs/companions too)"), nothing
> cited for Action Points states whether FO3/FNV NPCs derive AP the same way the
> player does, derive it differently, or ship a baked value (the way FO4 NPCs read
> `DNAM`, which *is* sourced — but that evidence is FO4-specific). `fallout.rs`
> currently flags FO3/FNV AP `player_only` as the conservative choice (an absent AV
> reads `0.0`, never an over-computed NPC stat), not as a captured fact. Resolve by
> finding a citation either way, or by re-deriving the `fAVD`-prefix-means-any-actor
> argument from Carry Weight's own citation with actual NPC AP evidence, then update
> both this row and the code together.

✅ **The FNV / FO3 derived table is complete** — all six stats locked (Health, Action
Points, Carry Weight, Critical Chance, Melee Damage, Unarmed Damage). Together with the
locked SPECIAL, skills + governing, auto-calc base, tag + Skill Rate, XP curve and level
caps, **the FNV / FO3 ruleset is fully spec'd** — the second complete Fallout ruleset
alongside FO4.

### Boundary — defensive stats (DT / DR) are equipment AVs, *not* derived

Damage Threshold (FNV) and Damage Resistance (FO3/FNV/FO4) are "derived statistics" in
the wiki sense but are **governed by armor**, base value **0** — they carry **no
SPECIAL/skill formula**, so they are **not** `derived`-table entries. In CHARAL they are
plain actor values: base `0`, value supplied by equipped armor + perks through the
[`ActorValues`] `permanent_mod` layer. The damage-reduction maths (DR % first, then DT
subtraction, floored at 20 % of incoming; FO4 adds per-damage-type reduction curves for
poison / rad / explosive / power-attack / VATS-crit) is a downstream **combat** system
that *consumes* the AV — not part of the character ruleset. The boundary is clean:
**SPECIAL/skill-governed → `DerivedStatFormula`; equipment/perk-modified →
`permanent_mod`.** The DR infobox makes it explicit — **"governed by: None", base 0**
across FO1/2/FO3/FNV/FO4. Sources: fandom *Damage Threshold* + *Damage Resistance*.

[`ActorValues`]: ../../crates/core/src/ecs/components/actor_values.rs

## XP / level curve — LOCKED

```
XP_to_next(L) = 150·L + 50          # 200 at L1, +150/level (both FO3 & FNV)
```

Source: fandom *Level*. Steeper than FO4's `75·L+125`, fitting the hard caps. Same
`a·L+b` shape → `LevelingModel::XpCurve { a:150, b:50 }`.

**Level cap:** FO3 **20** (30 with *Broken Steel*); FNV **30** (50 with the four
add-ons, +5 each). The cap and the XP curve are overlaid from the authored `iMaxCharacterLevel` / `iXPBumpBase` / `iXPBase` GMSTs (`LevelingModel::with_gmst`, #5915; `BrokenSteel.esm` authors 30), the constants above being the fallback. FNV's add-on raises are authored by no master (`iMaxCharacterLevel` is in `FalloutNV.esm` alone; the executable applies them), so they are profile data: `CharacterRulesProfile::level_cap_raise` adds 5 per loaded `DeadMoney` / `HonestHearts` / `OldWorldBlues` / `LonesomeRoad` plugin after the overlay (#6227). **Perk cadence:** FO3 = 1 perk **every level**; FNV = 1 perk
**every other level**. These cadences are also represented in the games'
`LevelingModel` data; they are not inferred from the shared skill-point GMSTs.

**Level-up reward:** modify **skills** (the Skill Rate points above) + gain a perk on
the cadence — and crucially **SPECIAL is *fixed* after chargen**: FO3/FNV grant **no**
SPECIAL point at level-up (only the Intense Training perk raises one). This is the key
`LevelReward` contrast with FO4, where a level grants **+1 SPECIAL *or* a perk**. Source:
fandom *Level* ("Level up": *"modify skills but not primary statistics … also gain
special perks"*). So `LevelReward` for FO3/FNV = `SkillPoints { base: 10, int_mult: 1.0
(FO3) / 0.5 (FNV), perk_cadence: 1 (FO3) / 2 (FNV) }`, SPECIAL immutable; FO4 =
`SpecialOrPerk`.

## Level-up rewards and kill experience — LOCKED

The authored `iLevelUpSkillPointsBase=11` and
`iLevelUpSkillPointsInterval=1` values are identical in Fallout3.esm and
FalloutNV.esm. They do not distinguish the games and do not derive either
runtime award formula. The engine rules are FO3 `10 + INT` skill points and
FNV `10 + INT/2`, carrying a half point between level-ups; perk cadence is one
per level in FO3 and every other level in FNV. Neither game grants a SPECIAL
point on level-up. Sources: Fallout 3 and New Vegas leveling references and the
per-game `LevelingModel` rows.

For NPC kills, the difficulty-band GMSTs select rewards of **0 / 10 / 20 / 30 /
50 XP** (Very Easy through Very Hard) when no plugin authors an
`iXPRewardKillNPC*` override. Each band includes victims whose level is at or
below its `iXPLevelKill*` upper bound; levels above the final bound use Very
Hard. The player must have dealt at least **40%** of the victim's health to
earn kill XP. The award then passes through hook 9 (`Adjust Experience Points`)
and the game's XP curve and cap. Source: [GECK Experience Settings]
(https://geckwiki.com/index.php?title=Experience_Settings) and the Fallout 3 /
New Vegas master and executable settings tables.

## Bleedout and encumbrance defaults — LOCKED

Fallout 3 and New Vegas use a **10-second** essential-actor bleedout timer and
recover **30%** of undamaged health (`fEssentialDeathTime` and
`fEssentialHealthPercentReGain`). Authored settings override those defaults.
The Fallout movement penalty when over-encumbered is a **0.4** speed multiplier
(`fMoveEncumEffect`), also overridable by authored game settings. Sources:
GECK / Creation Kit settings and the Fallout 3 executable defaults, as
captured by the engine settings tables.

## Barter prices — LOCKED, gameplay-system input

Source: GECK wiki *Barter System Formula* and *Item Condition And Value*
(local dump `geckwiki`, read 2026-12-09), *ShowBarterMenu* for the discount.
Fallout 3 and New Vegas price alike. Built as `SkillLineBarter::FALLOUT`
(`crates/core/src/character/profile.rs`), with the load order's GMSTs over
these defaults; the price path is `FalloutTrade::prices` and
`fallout::ConditionValue::apply` (`byroredux/src/barter.rs`,
`byroredux/src/barter/fallout.rs`).

```
Buying price  = Item Value × max(1, fBarterBuyBase  + Skill × fBarterBuyMult  / 100)
Selling price = Item Value × min(1, fBarterSellBase + Skill × fBarterSellMult / 100)

fBarterBuyBase  = 1.55    fBarterBuyMult  = −0.45
fBarterSellBase = 0.45    fBarterSellMult =  0.45
```

`Skill` is the player's Barter skill; the vendor's skill has no effect. The
page states the clamps: the buying price is never below the item's value and
the selling price never above it.

An item with a condition is valued first:

```
ValueMult = fItemConditionValueBase
          + fItemConditionValueMult × 10^fItemConditionValueExp × (1 − fItemConditionValueBase) × healthPercent^fItemConditionValueExp

fItemConditionValueBase = 0.0    fItemConditionValueMult = 0.0316    fItemConditionValueExp = 1.5
```

with `healthPercent` in 0..=1, so a full-health item is worth 0.0316 × 10^1.5 ≈
0.999 of its base value. The engine computes `(10 × healthPercent)^Exp`, the
same product.

`ShowBarterMenu <discount>` takes −100..=100: the vendor sells at `discount`%
less and buys at `discount`% more (`ShowBarterMenu 50` sells at 50% and buys at
150%); 100 opens the inventory like a container, with no prices. The engine
applies it after the clamps above.

## Perk rows — `add_perk_raises_rank` and the entry-point dialect (#6770)

Two `CharacterRulesProfile::FALLOUT3` / `FALLOUT_NEW_VEGAS` rows, captured here so
they can be checked against a document.

- **`add_perk_raises_rank` = true.** GECK *AddPerk*: "Increments the rank of the
  specified perk on an Actor. If the specified Actor doesn't already have the perk,
  then it will be added with rank 1." (`geck-uesp-wiki/(main)/AddPerk.wiki`). A
  scripted `AddPerk` on a held perk raises its rank by one, up to `PERK` Num Ranks.
- **`perk_entry_points` = `Fallout3NV`.** The `PERK` entry-point numbering decoded
  by `wbDefinitionsFO3.pas` (FNV identical for the wired hooks), the dialect the
  value-math composition reads (`docs/prd/perk-entry-points.md`).

## Ammunition case recovery — BUILT (#8148)

Sources: GECK *Ammo* ("Ammo Consumed (Percentage)": the casing object and percentage odds created in the user's
inventory every time the weapon is fired), GECK *Entry Point* (57 *Modify Chance for Ammo Item*: "Modifies the
chance of receiving casings or drained ammunition. Each ammo type has its own chance"), and the shipped records:
`FalloutNV.esm` `AMMO.DAT2` carries the casing form and consumed percentage (`Ammo9mm` casing `0x00140ADD` at
25%, `Ammo308` casing `0x00140AA5` at 40%); `HandLoader` (`0x0016581B`) and `VigilantRecycler` (`0x00165816`)
each author one Multiply-2.0 entry on hook 57, conditioned on `GetWeaponSkillType == 41` (Guns) and `34` (Energy
Weapons) in tab 1.

`parse_ammo` stores the `DAT2` percentage as `ItemKind::Ammo::casing_chance` (0–100); a successful player shot
calls `ammo_recovery::recover_spent_casing`, composes the chance through `compose_ammo_case_chance` / hook 57
with the equipped weapon on tab 1 (`with_attacker_weapon`), clamps it to 0–100, rolls `StoryManagerRng`'s
`unit_inclusive() * 100`, and on success adds one casing item through `fragment::add_items` (with its transfer
events). The authored `AMMO` casing item is the only case modelled: separate case categories, reloading and
manufacture are not. NPC shots and non-Fallout-3/New-Vegas titles do not recover casings.

## Item wear and field repair — BUILT (#8147)

Sources: GECK *Weapon Damage Formula* (condition scales weapon damage; FNV hard-codes the gun/melee curves),
GECK *Item Repair Formula* (`Repair Percent = ((max(TIC,SIC) + fRepairMin + (fRepairMax − fRepairMin) × Repair
Skill / 100 + min(TIC,SIC) × fRepairScavengeMult) − TIC) × 10`, with `TIC`/`SIC` on a 0–10 condition scale),
GECK *Entry Point* (48 *Has Jury Rigging* "alternate and predefined - but far more inclusive - repair lists";
68 *Modify Item Damage* "Modifies the damage dealt to an equipped item's health"), and the shipped records:
`FalloutNV.esm` GMST `fDamageToWeaponValue = 0.2` (item health per shot), `fRepairMin = 0.5`, `fRepairMax =
2.0`, `fRepairScavengeMult = 0.05`; `JuryRigging` (`0x00165815`) authors one Set-1.0 entry on hook 48,
`BuiltToDestroy` ×1.15 / `FullMaintenance` ×0.25 / `RegularMaintenance` ×0.5 on hook 68; `WEAP.DATA` authors
`health` right after value (`Weap10mmPistol` 80, `WeapHuntingRifle` 300).

`ItemInstance.condition` is a fraction in `[0, 1]` (`ItemInstance::condition_fraction` /
`set_condition_fraction` clamp every read and write; `None` is full). Firing the player's gun removes its
round and applies `fDamageToWeaponValue` divided by the weapon's authored health, composed through hook 68; a
damaging hit on the player applies the same 0.2 health default to every worn biped armor piece, also through
hook 68. Armor per-hit wear has no sourced per-piece amount, so 0.2 is a declared engine default; another title
is unchanged. Condition is shown through `ItemInstance` and its existing save/COED value path; the original's
condition damage/DT/DR penalties, jamming, reload speed and break-at-zero behavior are not modelled (items clamp
at zero and remain functional, PRD IWR-NG-002).

Field repair (`byroredux/src/item_condition.rs::field_repair`, `inv.repair <target> <donor>`) is available only
when *Has Jury Rigging* (hook 48) composes non-zero. The donor must be the same base form or an editor-kin record
(same weapon animation class or shared armor biped slot), and a repair consumes one donor copy; the target rises
by the GECK formula with the player's `AVRepair` skill, capped at 100%, and refuses at full condition. Field
repair is direct (console/module action), with no merchant or workbench UI.

## Skill books — BUILT (#8146)

Sources: GECK *Book* ("Books do not have text that can be read by the player. Activating the book 'teaches' an actor
value"), GECK *Entry Point* (11 *Adjust Book Skill Points*: "Run when the player reads a book … Modifies the skill
points gained", Comprehension), GECK *ActorValue* ("Permanent Pool … skill books"), and the vanilla records:
`BookSkillGuns` `0x0003403E` in both `Fallout3.esm` and `FalloutNV.esm` has `DATA [flags=0, skill=9, value=50,
weight=2.0]` — byte 1 is the skill index (0 Barter … 13 Unarmed, `0xFF` none), whose AVIF is `0x4B0 + index`
(`0x4B9` `AVSmallGuns`); `BookSkillSurvival` `0x00160227` in FNV carries index 12 (`0x4BC` `AVThrowing`, the
Survival skill); `Comprehension` `0x00031DE1` in both masters carries one Add-1.0 entry on hook 11.

`parse_book` maps a FO3 / FNV skill index to the AVIF and records the one-point base (`ItemKind::Book`'s
`teaches_skill` / `skill_bonus`); the Skyrim 16-byte `DATA` keeps its direct `teaches_skill` FormID. Using a skill
book through the inventory action (and its Use button, which the snapshot exposes as consumable) requires the player
to carry a finite value for the skill, composes its one point through `compose_book_skill_points` / hook 11 (2
points with Comprehension, clamped to the 100 skill cap), adds the result to `ActorValues`'s permanent layer, and
consumes one copy. The original shows no book text for FO3 / FNV (the GECK *Book* page says so); Skyrim's readable
text path is unchanged and does not read hook 11.

## Unarmed special moves — BUILT (#8140)

Sources: GECK *Entry Point* (the *Has Unarmed … Power Attack* / *Has Paralyzing Palm* rows), GECK *Base Effect*
(archetype 24, Paralysis), GECK *Default Form* #5 (`Paralyzing Palm`, `0x0006B20B`), GECK *VATS Settings*
(`fVATSParalyzePalmChance` 0.3), xEdit `wbPERKEntryPoints` (`wbDefinitionsFNV.pas`: hooks 29, 61, 62, 64, 65,
66; hooks 62 and 64 carry `epcWeaponTarget`), and the vanilla records in `Fallout3.esm` and `FalloutNV.esm`:
`ParalyzingPalm` `0x00044CAA` (one Set-to-1.0 entry on 29, in both masters), `LegionAssault` `0x0015B8E9` (61),
`RangerTakedown` `0x0015B8E8` (62), `ScribeCounter` `0x0015B8EA` (64) and `KhanTrick` `0x0015B8E7` (65 and 66) —
all hidden perks whose value-math entries set the flag to 1.0; `PerkParalyzingPalm` `0x0006B20B` is a
30-second spell whose `MGEF` `0x0006B20C` is Paralysis archetype 24 (primary AV index 47, `Paralysis`; Recover and
Detrimental flags) and whose effect condition function 438 (`GetIsCreatureType` 6, robot) equals 0.

**Out of V.A.T.S. (#8140).** An unarmed attack is one with no equipped weapon or a `WEAP` `anim_type` 0
(hand-to-hand). The Attack edge snapshots the held movement keys: forward, back, left and right select the
matching directional move, and a standard attack inside the Scribe Counter window selects the counter. Each is a
flag hook composed from 0 by `compose_unarmed_special_move`; hooks 62 (back) and 64 (counter) receive the
attacker's weapon (`Fists` `0x1F4` when bare-handed) and the struck target as their condition subjects. A move
whose flag is true marks the swing's `HitEvent::power_attack` (all four directional moves; the counter is a
standard attack out of a block) and names the move in `CombatState`'s trace outcome. Ranger Takedown (back)
queues the existing `PushActorAway` knockdown (`PushActorRequest`, force 100); the original's Legion Assault
knockback and Khan Trick ground-dust stun are not modelled beyond the power-attack flag. The Scribe Counter window
is an engine rule: 1.0 s after a successful block of a melee/unarmed hit (`COUNTER_WINDOW_SECONDS`); no source
gives the original's window.

**Paralyzing Palm in V.A.T.S. (#8140).** On a landed unarmed V.A.T.S. attack, hook 29 is composed from 0; when
true, `fVATSParalyzePalmChance` (a fraction, 0.3 in both masters) is rolled on the session's deterministic VATS
die. A hit rolls successfully by casting the default spell `0x0006B20B` on the target (its own robot condition
keeps it off robots): the Paralysis archetype sets the target's `Paralysis` actor value to 1 for 30 s and restores
it at the end. `GetVATSValue Is Paralyzing Palm` reads true for that strike, and `is_paralyzed` (the `Paralysis`
value above zero) joins `is_incapacitated` / `collect_unconscious` so the target stops acting while paralyzed.
The engine's V.A.T.S. scan still requires an equipped weapon record, so bare-handed V.A.T.S. is not reachable yet;
a hand-to-hand weapon is unarmed for this hook.

## V.A.T.S. helpers and Meltdown — BUILT (#8141)

Sources: GECK *Entry Point* (28 *Mysterious Stranger*, 41 *Miss Fortune*, 46 *Has Meltdown*, 67 *VATS HelperChance*),
GECK *VATS Settings* (`fVATSStrangerOdds` 0.1, `iVATSStrangerMaxHP` 150), xEdit (FNV / FO3 `wbPERKEntryPoints` and
`wbMiscStatEnum`), and the vanilla records in `Fallout3.esm` / `FalloutNV.esm`:
`MysteriousStranger` `0x00031DBC` (28 Set 1.0, both masters; the only one of the four in FO3),
`MissFortunePerk` `0x00137800` (41 Set 1.0), `Meltdown` `0x0014609A` (46 Set 1.0), `VATSHelperChallengePerk`
`0x0015EAE3` (67 Multiply 2.0, "Friendly Help"), helper weapons `MysteriousStranger44Magnum` `0x00050F92`
(damage 9000) and `WeapNVMissFortuneGun` `0x0013568B` (damage 10), and `DOBJ` `DATA` slot 24
`MinePlasmaExplosion` `0x0007078C` (damage 150, inner and outer radius 192; decoded into
`EsmIndex::default_meltdown_explosion`).

**Helpers.** At the end of a V.A.T.S. sequence (`vats_sequence_end_system`), the last struck target is offered to
`roll_vats_helper` if it is alive and its current Health is at or below `iVATSStrangerMaxHP`. Hook 28 gates the
Mysterious Stranger and hook 41 gates Miss Fortune; both flags are composed from 0. The chance is
`fVATSStrangerOdds` composed through hook 67 and clamped to a fraction; one roll on the session's deterministic
VATS die is shared when both flags are true (a second die chooses between them, Mysterious Stranger below 0.5),
so taking both does not increase the chance. On success the chosen helper's authored weapon damage is queued as a
`TrapHit` against the target through `PendingTrapHits`, and the Pip-Boy misc stat (`Mysterious Stranger Visits` or
`Miss Fortunate Occurrences`) is incremented. Limits: the helper NPC is not spawned and has no arrival scene,
weapon animation or dialogue; the shot ignores cover, range (`fVATSStrangerDistance` is unread) and hit chance;
Miss Fortune's scripted cripple / knockdown effects are not modelled; the original's separate `fVATSFortuneOdds`
is not read (both helpers use `fVATSStrangerOdds`), and `GetVATSValue Is Stranger` still answers 0.

**Meltdown.** When the player kills an actor with an Energy Weapon (`WEAP` `DNAM` skill actor value 34) and
`compose_has_meltdown` / hook 46 is non-zero, `trigger_meltdown` detonates the load order's `DOBJ` slot 24
explosion (`MinePlasmaExplosion` on FNV) at the victim's position. Every living actor within the outer radius
takes the explosion's damage inside the inner radius and linear falloff between the two (the same
`mines::blast_damage` rule as placed mines); the player and bystanders are included and the dead victim is not.
The blast hits queue through `PendingTrapHits` so they land through the combat funnel next frame, and another
kill they cause triggers Meltdown again (the chain reaction). Limits: explosion visuals, sound, force, ragdoll
impulse and the `Meltdown` explosion's own projectile / conditions are not modelled; the weapon check reads the
player's equipped weapon at the kill, not the killing hit's source.

## Weapon handling — BUILT (#8142)

Sources: GECK *Entry Point* (34 *Calculate Gun Spread*, 37 *Reload Speed*, 38 *Equip Speed*, 53 *Modify Weapon
Strength Req*, 54 *Modify Aiming Move Speed*), the GECK / Fallout wiki *Gun Spread Formula (New Vegas)* and
*Fallout: New Vegas Weapon Spread* setting table, xEdit / fopdoc `WEAP` `DNAM` (offset 92 Reload Time, offset 168
Strength Requirement; `NAM6`/offset 16 Min Spread; offset 4 Animation Multiplier), and the FNV vanilla records:
`FastShot` `0x00135EC7` (hook 34 ×1.2), `TriggerDiscipline` `0x00135EC8` (34 ×0.8), `NVWeaponSpreadPenalty1`
`0x000A9016` (34 Add 1), `NVSteadyChemPerk` `0x000CED89` (34 Set 0), `RapidReload` `0x001377FD` (37 ×1.25),
`QuickDraw` `0x001377FE` (38 ×1.5), `WeaponHandling` `0x00146097` (53 subtract 2) and `RunNGun` `0x0014609D` (54
×2, owner condition `GetWeaponAnimType == 4`). All five hooks are New Vegas records; FO3 authors none of them.

**Gun spread (34, 53, 54).** `GunSpreadModel::FALLOUT_NEW_VEGAS` (`crates/core/src/character/gun_spread.rs`)
holds FNV's spread settings (`fRunningSpreadPenalty` 0.2, `fStandingSpreadPenalty` 0.1,
`fUnaimedSpreadPenalty` 0.2, `fWalkingSpreadPenalty` 0.1, the four `fCrippledArm*SpreadPenalty` 0.2/0.4/0.4/0.6,
`fWobbleToSkillConversion` 0.5, `fMinGunSpreadValue` 0.01, `fWeapStrengthReqPenalty` 0.025,
`fWeapSkillReqPenalty` 0.01), each overridden by its load-order GMST. For a player gun shot the runtime feeds it
the aim state (`IronSightsState`), movement/sneak state, the weapon's one-/two-handed class and crippled-arm
condition, the weapon's skill value, Strength, the Strength requirement after hook 53, and the hook-54 aiming
movement multiplier; the result is floored at `fMinGunSpreadValue`, composed through hook 34 with the weapon on
tab 1, and added to the record's `Min Spread` before the source's `* 0.0175` conversion to radians. Each shot
takes a deterministic cone direction from `StoryManagerRng`. The player's movement speed is multiplied by hook 54
while aiming; the movement term in the spread formula divides by that multiplier, never below 1. The skill
requirement term is not decoded (no `DNAM` skill-requirement field is parsed), so it contributes 0. `GetWeaponAnimType`
(CTDA 108) is modeled from `WeaponAnimTypes` so `RunNGun`'s condition evaluates. Limits: NPC shots remain straight
(only the player's `fire_player_gun` applies the spread); the spread is applied to regular shots, not VATS (which
uses its own hit-chance model); weapon/ammo spread modifiers and Split Beam modifiers are not modeled.

**Reload and equip (37, 38).** A gun's magazine is its authored `clip_size`; each fired shot spends one inventory
round and decrements the magazine, and the last round starts a reload of the record's `DNAM@92` Reload Time
(fallback 2.0 s) divided by hook 37 (`RapidReload` ×1.25). While reloading, fire presses are rejected; completion
refills the magazine from the inventory's rounds. Switching the equipped weapon starts an equip delay of the
engine-policy 0.5 s divided by the weapon's Animation Multiplier and hook 38 (`QuickDraw` ×1.5), during which a gun
cannot fire. Limits: there is no manual reload key (reload is automatic on the last round), no separate clip
storage beyond the magazine counter, no reload/equip animation, and the 0.5 s base equip duration is an engine
choice because no record authors one.

## Critical hits and on-hit knockdown — BUILT (#8139)

Sources: GECK *Critical Hit Chance Formula*, *Weapon Damage Formula*, *Weapons* ("Crit % Mult ... If set to
zero, the weapon will not cause any critical hits, even for sneak attacks"; "Crit Dmg ... The added damage the
weapon will do on a critical hit"), *Entry Point* (1 *Calculate My Critical Hit Chance*, 36 *Modify Enemy
Critical Hit Chance*, 52 *Knockdown Chance*), GECK *IsWeaponInList* (399) and *GetWeaponAnimType* (108), the
FNV vanilla perks `SetLasersForFunPerk` `0x0015EADD` (+2 / +4 Energy Weapons), `LaserCommander` `0x00165789`
(+10 on `LaserCommanderWeaponsList`), `Ninja` `0x00031DCC` (×1.15 melee/unarmed), `BetterCriticals` `0x00031DBB`
(×1.5 critical damage), `MS03DreamCrusherPerk` `0x00030FEB` (×0.5 enemy critical chance) and `SuperSlam`
`0x0014609E` (Set 0.15 / 0.30 under `IsWeaponInList` and `GetWeaponAnimType` tab-0 conditions), and the
`fWeaponConditionCriticalChanceMult` / `fVATSCriticalChanceBonus` / `fCombatUnarmedCritDamageMult` settings.
`Fallout3.esm` authors hook 36 (`MS03DreamCrusherPerk`) but none of the other FNV hook entries.

**Critical chance (hooks 1, 36).** `critical_hit_chance` (`byroredux/src/combat/critical.rs`) computes
`fWeaponConditionCriticalChanceMult × (10 × condition fraction) × CritChance × WeaponMultiplier`. `CritChance` is
the derived actor value (`fAVDCritLuckBase + fAVDCritLuckMult × Luck`, capped at 10 by the ruleset row, plus
modifier layers such as Finesse's +5); the weapon's `CRDT` Crit % Mult is divided by Attack Shots/Sec when the
weapon is automatic; a weapon whose Crit % Mult is 0 returns 0. The value in percent is composed through hook 1
with the attacker's weapon on tab 1 and the target on tab 2 (`Fast Shot`-style or `SetLasersForFunPerk` additions,
`LaserCommander` +10, `Ninja` ×1.15), then `fVATSCriticalChanceBonus` (`VatsModel::critical_chance_bonus`: FNV 5,
FO3 default 15) is added on a V.A.T.S. attack, then hook 36 composes on the target with the attacker's weapon on
tab 1 and the attacker on tab 2 (`Dream Crusher` ×0.5). The source's formula places the VATS bonus after the
attacker's hook 1 and does not place hook 36, so that order is this engine's reading. The separated bonus after
hook 1 also means `SetLasersForFunPerk` additions are multiplied by `Ninja` only if on a melee/unarmed entry; the
vanilla entries condition on distinct weapon skills. Every normal/automatic/projectile/NPC melee/V.A.T.S. hit
rolls the chance on the session `StoryManagerRng` (`unit_inclusive() * 100 < chance`; a 100 % chance or a sneak
attack succeeds without a draw). A sneak attack already carries its guaranteed critical from `sneak_strike` and is
not doubled.

**Critical damage.** A critical hit adds the weapon's `CRDT` Critical Damage, or for unarmed
`damage × fCombatUnarmedCritDamageMult` (1.0 in both masters), composed through hook 2 with the weapon and target
tabs (`BetterCriticals` ×1.5, `HeavyHanded` ×0.4 on unarmed/melee, `TheProfessional` on its weapon list, etc.) and
added before the damage funnel's defenses. `HitEvent` carries the resulting damage; `GetVATSValue Is Critical`
reports whether the landed V.A.T.S. attack had a critical round. Limits: the `CRDT` Critical Effect spell /
actor effect is not applied, the critical bonus's separate Damage Resistance bypass is not modelled, and
explosions/traps/scripted `ProcessTrapHit` do not crit.

**Knockdown (hook 52).** `roll_knockdown` composes *Knockdown Chance* from base 0 with the weapon on tab 1, so
`SuperSlam` sets 0.15 (one-handed/unarmed: `GetWeaponAnimType < 3`) or 0.30 (two-handed: `== 3`) only when its
`IsWeaponInList` conditions pass (`WeaponListMeleeALL` required, `WeaponsAutomaticMeleeLIST` excluded). CTDA 399
`IsWeaponInList` (the Run-On actor's equipped weapon, or the `Fists` record, against a FormList) is now catalogued
and evaluated as condition function 399 on FO3/FNV; 399 is foreign in the other games where it is not that
function. A successful `StoryManagerRng` roll (`unit_inclusive() < chance`) queues the existing
`PushActorRequest` knockdown on a living, non-player target with engine-policy force 100 BU/s (no source gives a
perk knockdown's force; the ragdoll path caps at `fKnockbackForceMax`, 512 in the masters). Every weapon hit path
that calls the roll (player melee, projectiles, NPC melee AI, V.A.T.S.) can trigger it, so shotgun knockdown perks
on the same hook work; the player is never a target because the knockdown ragdoll has no player get-up. Limits:
explosion knockdown's `Explosion Knockdown Formula` settings and `fKnockdownBaseHealthThreshold` /
`fKnockdownCurrentHealthThreshold` are separate and not modelled; a blocked hit still rolls, as the perk's note
says it can trigger through a guard.

## Thrown weapons and projectile explosions — BUILT (#8143)

Sources: GECK *Entry Point* (59 *Modify Throwing Velocity*, 72 *Adjust Explosion Radius*), xEdit / fopdoc `WEAP`
`DNAM` (animation type at offset 0; the `PROJ` at offset 36), `PROJ` `DATA` (flags, gravity, muzzle speed, range,
explosion at offset 36, alternate-trigger timer at 32), `EXPL` `DATA` (damage and radius), and the FNV vanilla
records: `HeaveHo` `0x0014609C` (hook 59 ×1.5), `LooseCannon` `0x00164ED1` (59 ×0.75, conditioned by `IsInList`
on `PerkLooseCannonWeapons` `0x0016B00E`), `SplashDamage` `0x00165AF0` (72 ×1.25), and the throwable weapons with
`WEAP` animation type 10 (Grenade Throw: frag/plasma/pulse/stun/incendiary/gas grenades, dynamite, a baseball) or
13 (Thrown: throwing knife, spear, hatchet). The projectile records name the `PROJ` speed: frag grenade
`GrenadeFragProjectile` `0x000043F9` (1200 u/s, flags `0x0006` *Explosion* + *Alt. Trigger*, timer 2.5 s,
explosion `GrenadeFragExplosion` `0x000179DA`, 125 damage, radius 900); throwing knife/spear/hatchet carry the
`0x0144`/`0x0B44` flags without *Explosion* and are not explosive even though two name a stale dynamite explosion
link. FO3 authors none of these five hooks; only FNV does.

**Throwing (59).** A thrown weapon is an ammo-less `WEAP` (`ammo_form == 0`) in Fallout 3 / New Vegas whose raw
`DNAM` animation type is 10 or 13. On the player's Attack edge with one equipped, the runtime takes the record's
`DNAM` projectile form, starts its `PROJ` at the camera's aim with velocity `PROJ` muzzle speed composed through
hook 59 with the weapon on tab 1 (`HeaveHo` ×1.5; `LooseCannon` ×0.75 when the `IsInList` condition passes for
`PerkLooseCannonWeapons`), spends one carried copy through the inventory removal path (so the last copy unequips
and `OnObjectRemoved` fires), and pushes the shot onto the shared projectile flight. The throw uses the attack
cooldown and the `PROJ` range/collision radius. Limits: flight is straight-line because the `PROJ` gravity unit is
unspecified, so there is no arc or bounce; there is no throw animation, trajectory preview, or NPC throwing path;
mine placement (`anim_type` 11/12) is not a throw and still has no player placement path. A thrown non-explosive
weapon (knife, spear, hatchet, baseball) hits on the shared projectile damage path.

**Projectile explosions (72).** A projectile whose `PROJ` `DATA` carries the *Explosion* flag (bit 1) and names an
`EXPL` detonates instead of doing a direct hit: on the first impact or when its lifetime/fuse expires (the
`alt_trigger_timer` serves as the fuse for an exploding projectile with no `lifetime`). Every living actor within
the explosion's radius — the player included — takes `blast_damage(damage, inner, outer, distance)` queued through
`PendingTrapHits` (the same funnel as Meltdown and scripts), which lands as a normal `HitEvent`; a death can start a
Meltdown. When the shooter is the player the radius is composed through hook 72 with the launching weapon on tab 1
(`SplashDamage` ×1.25), scaling the inner and outer radii together; the weapon form rides the projectile because a
thrown last copy leaves the equipment slot before the blast. Explosion visuals, sound, force, ragdoll impulse, the
`PROJ` impact force, non-explosion gravity, bouncing and placed-mine/Meltdown radius scaling are not modelled.

## VATS tuning, Action Points regen and the radiation gauge — BUILT (#6350)

`VatsModel` (`crates/core/src/character/vats.rs`) is the FO3/FNV VATS tuning
family, a `CharacterRulesProfile::vats()` row (`VatsModel::FALLOUT3` /
`VatsModel::FALLOUT_NV`). Every number resolves as *load-order-merged GMST →
compiled-in default*; `build_vats_model` (`byroredux/src/npc_spawn/`) applies
the load order's settings and installs the model beside a `PoolRegenConfig`
whose `action_points` lane restores the player's `ActionPoints`.

**Sources.** The compiled-in defaults are the GECK wiki *VATS Settings* and
*FVATSScreenPercentFactor* pages. Both masters were also read with
`crates/plugin/examples/probe_gmst_vats` (a GMST dump of one ESM), so a value
below is either "authored by the master" or "wiki only".

**`fActionPoints*` standards** (identical in both masters unless noted):
pistol 20, rifle 25, one-hand melee 15, two-hand melee 30, unarmed 22, grenade
35, mine 10, launcher 40, handle 20, reload 10, heal 10, power attack ×1.5, VATS
melee ×1. A weapon's GECK Override-tab AP replaces the standard.

**`fVATS*` — the settings FalloutNV.esm re-tunes** (probe, #6424). New Vegas is
*not* "FO3 plus the restore-rate dialect":

| Setting | Fallout3.esm | FalloutNV.esm |
|---|---|---|
| `fVATSPlayerDamageMult` | 0.1 | 0.75 |
| `fVATSDamageToWeaponMult` | 5 | 1 |
| `fVATSSpreadMult` | 0.5 | 1.1 |
| `fVATSRangeSpreadMax` | 3 | 100 |
| `fVATSRangeSpreadUncertainty` | 0.7 | 0.01 |
| `fVATSCriticalChanceBonus` | not authored (wiki default 15) | 5 |
| `fVATSFortuneOdds` | not authored | 0.1 (not modelled) |

**Authored identically by both masters** (probe, #6766; the GECK *VATS Settings*
page lists the same values): `fVATSDistanceFactor` 2, `fVATSScreenPercentFactor` 1,
`fVATSShotLongBurstTime` 1.75, `fVATSMeleeWarpDistanceMult` 0.32,
`fVATSH2HWarpDistanceMult` 0.27, `fVATSParalyzePalmChance` 0.3,
`fVATSPlaybackDelay` 0.17, `fVATSStrangerOdds` 0.1, `iVATSStrangerMaxHP` 150,
`fVATSStrangerDistance` 164.

**Wiki-only defaults** (neither master authors these eleven, and only these): `fVATSHitChanceMult` 1,
`fVATSMaxChance` 95, `fVATSMaxEngageDistance` 5000, `fVATSMeleeMaxDistance` 300,
`fVATSMeleeReachMult` 2, `fVATSStealthMult` 0.5, `fVATSAutomaticMeleeDamageMult` 2,
`fVATSDestructibleMult` 1.25, `fVATSShotBurstTime` 0.43, `fVATSSkillFactor` 1,
`iVATSConcentratedFireBonus` 5 (the *perk's* accuracy per extra shot: "+
[bonus/100]×[current shot − 1]"; plumbed since #6422: `vats_queue_part` prices each repeat shot at the same part when the player holds the perk).

**Restore rate — value sourced, unit NOT.** `fActionPointsRestoreRate` is **4**
in Fallout3.esm and **0.06** in FalloutNV.esm. The engine treats FO3's as per
second and FNV's as per frame on a 60 Hz clock (0.06 × 60 = 3.6 AP/s). The
masters give the numbers; **no source in this repo or the local wikis states the
unit** (the only wiki mention is a `SetGameSetting fActionPointsRestoreRate 6`
example). Treat the per-frame reading as *unverified*: if it is wrong, FNV AP
regen is off by a large factor and no test can tell.

**The to-hit chain is reconstructed.** The wiki documents each factor's role and
the 95 % cap but not the operation order; `VatsModel::to_hit_chance` marks every
reconstructed step, and its ground-truth test is a placeholder until in-game
percentages are captured (#6644, with the numbers in #6645).

**AP scope.** FO3/FNV AP is a player-only derived row (see the Action Points
note above), so only the player carries an `ActionPoints` value and the regen
lane runs for the player alone.

**Radiation gauge.** `CharacterRulesProfile::radiation_gauge` is
`("RAD", "RadiationRads")` on FO3/FNV (GECK *Actor Value Codes* 54,
*GetRadiationLevel*: "the current radiation value of an actor use GetAV
radiationrads"). The HUD draws the composed `RadiationRads` value against the
master's highest radiation-sickness stage threshold (`RADS` records). It is a
HUD-only reading: nothing accumulates rads yet and the affliction tick is not
registered, so the gauge reads 0 outside script/console edits.

## Crippled-limb effects — BUILT (VATS-LIMB-006 / -010 / -011)

`LimbEffectModel::FALLOUT` (`crates/core/src/character/limb_effects.rs`), load-order settings over these defaults. A
limb is crippled when its condition actor value falls to 0 or below (GECK *GetVATSValue* / *Cripple Part*).

| Effect | Formula | Settings (default) | Source |
|---|---|---|---|
| Movement | one crippled leg × `fMoveOneCrippledLegSpeedMult`, two × `fMoveTwoCrippledLegsSpeedMult` | 0.85, 0.75 | GECK *Movement Settings*; both masters author them |
| Gun spread (FO3 / legacy GECK formula; FNV's own settings are under *Weapon handling* below) | `ArmPenalty = fGunSpreadArmBase + fGunSpreadArmMult × ArmCondition`, added to the spread | 0.5, −0.5 | GECK *Gun Spread Formula*; both masters author them |
| Melee damage | `BaseWeaponDamage × (fDamageArmConditionBase − 1 + fDamageArmConditionMult × ArmCondition) / 2`, added | 0.2, 0.8 | GECK *Weapon Damage Formula*; neither master authors them |

`ArmCondition` is 1 with a healthy right arm and 0 with it crippled for a one-handed weapon; for a two-handed weapon,
1, 0.5 or 0 by the number of healthy arms. The GECK page's prose says the melee term costs "(up to) 10%" of base
damage, but its own formula and these defaults give `(0.2 − 1) / 2 = −0.4`: the formula is implemented as written and
the prose disagreement is open until a capture (#6646). The engine has no gun-spread computation, so that term has no
consumer yet.

The melee term applies to hand-to-hand weapons as well (the formula's *Unarmed Damage* line), counting both arms
as a two-handed weapon does (#6943). The GECK page names no arm for them; the source is The Fallout Wiki,
*Crippled Limbs (Fallout: New Vegas)*: "If wielding a two-handed weapon (or unarmed), one crippled arm reduces base
damage done by 5%". It is a fan page with no citation, its percentages follow the GECK prose and not the formula,
and its Fallout 3 text says nothing about unarmed; Fallout 3 follows New Vegas here. Bare fists take no penalty:
the `Fists` weapon authors 0 damage in both masters, and the term scales with it.

## NPC stat storage — NOTE (distinct from FO4)

FO3/FNV predate FO4's `PRPS` `(AVIF, value)` array. The `NPC_ DATA` block carries base
Health (`i32`) and seven authored SPECIAL bytes. When ACBS auto-calc bit 4 is clear,
CHARAL uses those authored SPECIAL values; when it is set, it uses the class base
attributes. If an auto-calc-OFF template terminal has no `DATA`, derivation falls back
to the class attributes. Skills are still derived from SPECIAL with the GECK formula:
the separate `DNAM` skill half is not parsed. This is the FO3/FNV analog of FO4's
"read PRPS / read DNAM Calculated Health" — different wire formats, with an authored
SPECIAL path and derived skills. The `NPC_ DATA` layout is `i32 health` followed by
`7 × u8 SPECIAL` (11 bytes; some records carry a 25-byte form with a trailing field).

## Karma — LOCKED (new category: signed, clamped, event-driven reputation AV)

Source: fandom *Karma (Fallout 3)* + *Karma (Fallout: New Vegas)*. **Karma is a stored
ActorValue**, not derived — both pages confirm `player.getav karma`, so it occupies an
AVIF FormID like any SPECIAL or skill. It is the first CHARAL stat that is **signed**,
**clamped at both ends**, and **mutated by world events** (quests/actions) rather than by
a formula. No `END`-style input; the engine just adds/subtracts and re-clamps.

```
karma   : signed int, starts 0, clamped to [-1000, +1000]   (FO3 == FNV, identical)
```

**FO3 and FNV are mechanically IDENTICAL here** — same 2000-point linear scale, same 0
start, **bit-for-bit identical band cut points**. The *only* delta is the title strings
(cosmetic, below). So the Karma band table is a **single shared canonical constant**
across the Fallout family, not a per-game one.

**Five bands (threshold table), shared FO3 == FNV cut points:**

| Band       | Range            |
|------------|------------------|
| Very Good  | +750 … +1000     |
| Good       | +250 … +749      |
| Neutral    | −249 … +249      |
| Evil       | −250 … −749      |
| Very Evil  | −1000 … −750     |

The bands are the gameplay-load-bearing part: condition functions (`GetIsKarmaType` /
the `[Karma]`-tagged speech checks, companion-recruitment gates — Clover/Jericho need
Evil, Cross/Fawkes need Good, RL-3/Butch neutral) test **which band** the value falls
in, not the raw number. So CHARAL needs a `karma_band(value) -> KarmaBand` classifier
backed by an ordered `[(lower_bound, band)]` table — a *reputation* analog of the
derived-stat table, but a pure lookup (no SPECIAL inputs).

**Karma titles** (the 30-row × {Good/Neutral/Bad} string grid — FO3 "Vault Guardian" …
"Messiah", FNV "Samaritan" … "Messiah") are **UI cosmetic only**: title-row = a
character-level bracket, column = the band above. They drive no gameplay (HUD/Pip-Boy
display string), so CHARAL records them as presentation data, not ruleset logic. The
grids differ per-game (different strings, FNV caps rows at "30+", FO3 needs *Broken
Steel* past row 20) — but since they're cosmetic, that per-game difference is a string
table, not ruleset logic.

**FNV companion gating is softer than FO3** — FNV recruits no companion *by* Karma band
(FO3 hard-gated Clover/Jericho=Evil, Cross/Fawkes=Good). The one FNV case (Cass leaving
at Karma ≤ −250 after warnings at −100/−150) is **scripted dialogue keyed off raw Karma
thresholds**, i.e. condition/quest data — reinforcing that band→effect lives in the
scripting layer, not CHARAL.

**Point grants are game-data, not engine rules** — every "+50 quest good act / −100 kill
non-evil / ±1000 Megaton" entry is authored on the quest/script/perk record (a Reward or
script `RewardKarma`), so it flows through the *scripting* runtime, **not** a
`DerivedStatFormula`. CHARAL owns only: the AV slot, the clamp bounds (`fKarmaMod*` /
`iKarma*` GMSTs — to be GMST-sourced), and the band classifier.

**Design impact:** Karma generalises CHARAL beyond "stat = base+mods or derived". It adds
a **reputation family** = `{ clamped signed AV + ordered band table }`. Clamp/band bounds
are AUTHORED (GMST), the band→effect wiring is condition/quest data.

**FNV Reputation is a DISTINCT sub-shape — correction to an earlier assumption.** The FNV
page states Fame and Infamy "cannot be lost (which can lead to a 'Mixed' reputation)",
whereas Karma moves both ways. So FNV per-faction Reputation is **NOT** a single signed
clamped AV like Karma — it is **two independent accumulators, neither lowered by earning
the other, per faction** (Fame AV + Infamy AV), and the faction standing band is a **2-D
classification of the (Fame, Infamy) pair** (Mixed = both high). That is a *second*
reputation sub-family:

- **Karma** = 1 signed clamped AV → 1-D band lookup.
- **FNV Reputation** = (Fame, Infamy) independent pair per faction → 2-D band lookup;
  "Mixed" is the diagonal cell that Karma's single axis cannot express.

Both still belong to the reputation *family* (an AV + a band classifier, effects in the
scripting layer), but the classifier arity differs. Full spec below.

## FNV Reputation — LOCKED (the 2-axis reputation variant)

Source: fandom *Fallout: New Vegas reputations*. Confirms the 2-axis model and
gives every constant.

**Two AVs per faction, accrued independently:** Fame (console **1**) + Infamy
(console **0**). `player.addreputation <factionFormID> <0|1> <editorInt>` adds points;
earning one pool never lowers the other (it only out-weighs it). **Scripts can take points
back** (#7878): GECK *RemoveReputation* removes a 1–5 bump of one pool, by the same table
as the add, and *RemoveReputationExact* an exact amount; the GECK says vanilla uses them
only to grant forgiveness. FalloutNV's scripts call `RemoveReputation` 11 times, all in
dialogue results on `RepNVFreeside` (ten `0 5`, one `1 1`), and `SetReputation`, which
overwrites a pool, 255 times. Resets (NCR/Legion/Freeside story beats, faction-armor
*temporary* disguise) are scripted too. `RemoveReputationExact` is not hosted: no shipped
script calls it, and its opcode is unconfirmed. **Each axis caps at 100** in normal play
(`addreputation` "maxes out at … 100" — *Gamebryo console commands*; = the steepest
vanilla Range-3, Caesar's Legion). Captured as `REPUTATION_AXIS_MAX = 100`;
`add_fame`/`add_infamy` clamp to it.

**Condition functions — WIRED** (CTDA indices verified against TES5Edit
`wbDefinitionsFNV.pas`): `GetReputation` (**573**) = raw pool value; `GetReputationPct`
(**574**); **`GetReputationThreshold`** (**575**) = the Range 0–3 band. All take
`param_1` = the `REPU` FormID (`ptReputation` — reputation is its own REPU record, not the
FACT faction) and `param_2` = axis (1=Fame, 0=Infamy). Gameplay/dialogue reads the
**threshold**, not the raw value (the wiki documents a vanilla bug where Mick/Ralph's
discount script wrongly used `GetReputation` instead of `GetReputationThreshold`). 573 +
575 are now wired in `crates/scripting/src/condition.rs` against the `FactionReputation` component
(574 deferred). **Karma has NO dedicated condition function** — there is no
`GetIsKarmaType`; karma is read through plain `GetActorValue` on the `karma` AV (consistent
with `getav karma`), so the band classifier is for UI/companion-gate logic, not a CTDA fn.

**Bump-magnitude lookup — ENGINE-SUPPLIED shared constant.** The editor stores a 1–5
"bump type"; the engine maps it to points via a fixed non-linear table:

| Editor int | 1 | 2 | 3 | 4 | 5 |
|------------|---|---|---|---|---|
| Points     | 1 | 2 | 4 | 7 | 12 |

(Very Minor → Very Major.) `addreputation … 5` adds 12. This `[_,1,2,4,7,12]` table is a
single shared constant, not per-faction.

**Per-faction threshold arrays — AUTHORED.** Each axis (Fame *and* Infamy, independently)
crosses Range 0→1→2→3 at these per-faction minimums (one array, applied to both axes):

The **REPU FormID** column is the fallback table's key. All thirteen were confirmed
against `FalloutNV.esm` record headers on **2026-08-15** (#2951): every one resolves to a
`REPU` record, which is the record type `GetReputation`'s `param_1` carries — *not* the
`FACT` faction record. Rows are listed in `BY_FORM_ID` order so the table and the code
can be diffed line-for-line.

| Faction / Settlement | REPU FormID | R0 | R1 | R2 | R3 |
|----------------------|-------------|----|----|----|----|
| Boomers              | `000FFAE8`  | 0  | 8  | 25 | 50 |
| Brotherhood of Steel | `0011E662`  | 0  | 3  | 10 | 20 |
| Caesar's Legion      | `000F43DD`  | 0  | 15 | 50 | 100|
| Followers of the Apocalypse | `00124AD1` | 0 | 8 | 25 | 50 |
| Great Khans          | `0011989B`  | 0  | 5  | 15 | 30 |
| Powder Gangers       | `001558E6`  | 0  | 5  | 15 | 50 |
| NCR                  | `000F43DE`  | 0  | 12 | 40 | 80 |
| White Glove Society  | `00116F16`  | 0  | 2  | 5  | 10 |
| Freeside             | `00129A7A`  | 0  | 11 | 35 | 70 |
| Goodsprings          | `00104C22`  | 0  | 3  | 8  | 15 |
| Novac                | `00129A79`  | 0  | 3  | 10 | 20 |
| Primm                | `000F2406`  | 0  | 5  | 15 | 30 |
| The Strip            | `00118F61`  | 0  | 6  | 20 | 40 |

These are per-faction AUTHORED data (live on the reputation record in the ESM; hardcode
only as a fallback, GMST/record-source them like the rest of CHARAL). The fallback table
is keyed by the FormIDs above — `reputation::fnv_faction_thresholds::{BY_FORM_ID,
thresholds_for(form_id)}` — so the reference thresholds resolve by canonical identity
until the live record path lands.

**Note on the key's record type.** These are `REPU` FormIDs. `crates/plugin` already
parses `REPU` as its own record type, and `FactionRanks.faction_form_id`
(`crates/core/src/ecs/components/faction_ranks.rs`) holds genuine `FACT` FormIDs from
`NPC_.SNAM` — a different FormID space. Passing a FACT id to `thresholds_for` yields
`None` → Range 0 → Neutral, which is a plausible-looking wrong answer rather than an
error, so the two must not be conflated (#2952).

**Title = a 4×4 canonical grid** of (Fame range × Infamy range) → 16 standing titles
(shared across all factions; positive=green, mixed=black, negative=red):

| Infamy ↓ \ Fame → | 0 | 1 | 2 | 3 |
|-------------------|---|---|---|---|
| **0** | Neutral | Accepted | Liked | Idolized |
| **1** | Shunned | Mixed | Smiling Troublemaker | Good-Natured Rascal |
| **2** | Hated | Sneering Punk | Unpredictable | Dark Hero |
| **3** | Vilified | Merciful Thug | Soft-Hearted Devil | Wild Child |

"Mixed" is the (1,1) diagonal cell — the standing a single signed axis (Karma) cannot
express, which is exactly why Reputation needs two axes.

**CHARAL model for the reputation family (now fully general):**

| Instance        | Scope          | Axes | Classifier       | Decrement? |
|-----------------|----------------|------|------------------|------------|
| Karma           | global         | 1 (signed) | 1-D band     | yes (clamped ±1000) |
| FNV Reputation  | per-faction    | 2 (Fame,Infamy) | 4×4 grid | scripted only (`RemoveReputation`) |
| FO4 affinity    | per-companion  | 1 (signed) | threshold→perk | yes |

All three reduce to `{ one-or-two AVs + a band/grid classifier }`, with point grants and
band→effect wiring in the scripting/quest layer. CHARAL owns the AV slot(s), the
threshold/grid data (AUTHORED per-faction, shared grid), and the classifier — never the
effects. The `[_,1,2,4,7,12]` bump table is the one engine-supplied numeric constant.
