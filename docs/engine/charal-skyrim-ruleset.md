# CHARAL — Skyrim character ruleset (data capture)

Living capture of the **Skyrim** `CharacterRuleset` (CHARAL §5) gameplay-system
formulas that sit just downstream of what's already built (`AttributeSet::SKYRIM`,
`SkillSet::SKYRIM`, `LevelingModel::SKYRIM` — see `crates/core/src/character/
skyrim.rs`). Rows are **LOCKED** (sourced) or **PENDING**. No guessing
([[feedback_no_guessing]]). Parent: [charal.md](charal.md).

## Pickpocket chance — LOCKED, but a gameplay-system input, not a CHARAL derived stat

Source: UESP *Skyrim:Pickpocket*, 2026-07-04. Named game settings (GMSTs) — the
strongest possible sourcing, same tier as the FO4 `fAVD*` constants:

```
fPickPocketActorSkillBase  = 20      fPickPocketTargetSkillBase = 20
fPickPocketActorSkillMult  = 1       fPickPocketTargetSkillMult = -0.25
fPickPocketAmountMult      = -0.1    fPickPocketWeightMult      = -4
fPickPocketMaxChance       = 90      fPickPocketMinChance       = 0
fPickPocketDetected        = 25
```

```
BaseChance = 15 + PlayerSkill − TargetSkill/4
           (= (20+PlayerSkill)·1 + (20+TargetSkill)·(−0.25), the two Base/Mult GMSTs folded in)

Chance = BaseChance − GoldOrItemValue/10 − 4·ItemWeight + SneakBonus
                     + LightFingers + NightThief + (Cutpurse if stealing gold)
                     + EffectsBonus
         clamped [0, 90]
```

`Detected = 25` is a **separate** penalty applied only on a repeat attempt against
a target that has already caught you once — not part of the base formula (an
earlier misreading would fold it in; the page explicitly separates it out).
Perk terms: `LightFingers` = `20 × rank` (rank 0–5, so 0–100 — this is the
dominant term at high skill); `NightThief` = flat `+25` if the target is asleep;
`Cutpurse` = flat `+50`, gold-only. `EffectsBonus` is Fortify Pickpocket
potions/apparel (additive post-patch; multiplicative pre-patch — the page notes
this changed with an official patch, a genuine version-dependent behavior
difference worth remembering if compat targets a specific patch level).
`SneakBonus` is referenced but not decomposed further on this page — PENDING if
ever needed at that precision.

**Governed by the Pickpocket *skill*, not Sneak** — this is the interesting
cross-game divergence: FO3/FNV's pickpocket formula (`charal-fnv-fo3-ruleset.md`)
is Sneak-skill-governed (Fallout has no separate Pickpocket skill), while
Skyrim split Pickpocket into its own of 18 skills (`SkillSet::SKYRIM`) and
governs pickpocketing with it directly instead. Same family of formula
(skill-chained percent chance, item-value/weight penalty, hard-capped), same
"gameplay-system input, not a CHARAL derived stat" routing as the Fallout
version and as FO4/FO76's own chance formulas — CHARAL produces the Pickpocket
skill AV; this formula consumes it downstream, same boundary as every other
member of this family so far.

**Maximum chance is hard-capped at 90%,** unraisable by any means (explicit
wiki note — unlike FO3/FNV's cap, which is a "practical" 85% from the formula's
own arithmetic, Skyrim's 90% is an unconditional engine ceiling regardless of
build).

## Speech — Persuade / Intimidate / Bribe — LOCKED, gameplay-system input

Source: UESP *Skyrim:Speech*, 2026-07-04. Three distinct dialogue-check
formulas, all consuming the Speech skill AV plus other actor state — same
"CHARAL produces the AV, this formula is downstream" boundary as Pickpocket.

**Persuade** — flat skill-threshold check, no formula at all: Very Easy/Easy/
Average/Hard/Very Hard require Speech 10/25/50/75/100 respectively. The
Persuasion perk (50 Speech) drops all but Very Easy by 30%: 10/18/35/53/70.
The lowest attainable Speech is 15, so Very Easy is unfailable by construction.

**Intimidate:**
```
Player's Scariness = PlayerLevel × (1 + max(−1, (PlayerSpeech − NpcSpeech)/100)) ^ fIntimidateSpeechcraftCurve
NPC's Scariness     = NpcLevel × fIntimidateConfidenceMult_<NpcConfidenceLevel>
```
Success requires Player's Scariness > NPC's Scariness. One GMST per NPC
confidence tier (Cowardly/Cautious/Average/Brave/Foolhardy). Player's
Scariness is further modifiable by perks with the "Mod Player Intimidation"
entry point (same entry-point-table pattern as [`perk-entry-points.md`](../prd/perk-entry-points.md)).

**Bribe:**
```
NpcMorality = NpcMoralityAV × fBribeMoralityMult + 1.0
v11 = (NpcLevel × fBribeNPCLevelMult + PlayerLevel) − ((PlayerSpeech − NpcSpeech) − 100) × fBribeSpeechCraftMult
bribeValue = v11 ^ fBribeCostCurve × fBribeScale × NpcMorality
```
Bribe success is just "player has ≥ bribeValue gold" — no roll.
The Morality AV comes from the NPC's Skyrim `AIDT` Responsibility byte
(`wbResponsibilityEnum`): 0 Any Crime, 1 Violence Against Enemies,
2 Property Crime Only, 3 No Crime. The NPC's resolved "Use AI Data" template
source supplies this value. Source: [UESP Skyrim:Followers]
(https://en.uesp.net/wiki/Skyrim:Followers) and xEdit `wbAIDT`.

None of these three are CHARAL derived stats; they're gameplay-system
consumers of the Speech AV, same routing as Pickpocket above.

## Barter prices — LOCKED, gameplay-system input

Source: UESP *Skyrim:Speech* "Prices" section, 2026-07-04. Named GMSTs
`fBarterMax=3.3`, `fBarterMin=2.0`:

```
basePriceFactor = fBarterMax − (fBarterMax − fBarterMin) × min(Speech,100)/100
                = 3.3 − 0.013 × min(Speech,100)

sellPriceModifier = HagglingS × AllureS × (1 + FortifyBarterPotion) × (1 + Σ FortifyBarterEquip/Blessing)
buyPriceModifier  = HagglingB × AllureB × (1 − FortifyBarterPotion) × (1 − Σ FortifyBarterEquip/Blessing)

sellPrice = round(itemValue × sellPriceModifier / basePriceFactor)
buyPrice  = round(itemValue × buyPriceModifier  × basePriceFactor)

Trade price cap: sellPrice ≤ itemValue × 0.95,  buyPrice ≥ itemValue × 1.05
```
The sell ceiling is the executable default `fBarterSellMax=0.95`; the buy
floor is `fBarterBuyMin=1.05`. Skyrim.esm does not author either setting.
The curve's own ends also have executable defaults, `fBarterMax=2.4` and
`fBarterMin=1.4` (against the master's 3.3 / 2.0). The compiled-in `BarterModel`
carries 2.4 / 1.4, so a code-vs-capture comparison that sees 2.4 against 3.3 is
looking at the no-overlay fallback, not a wrong value; moving the literals toward
the master values would silently change it (#6442). Read method: `SkyrimSE.exe`'s
static setting-default table (the 2026-10-27 audit's `exe_ini_default_tables` read).
`HagglingS` = 1.10/1.15/1.20/1.25/1.30 at ranks 1–5; `AllureS` = 1.10.
`HagglingB` is the **reciprocal of `HagglingS`, rounded to 2 decimal places**
(0.91/0.87/0.83/0.80/0.77) — the wiki explicitly warns not to use the
untruncated reciprocal. This is the same "buy = 1/sell reciprocal shape" the
FO4 Barter Prices formula already showed (`charal-fo4-ruleset.md`), now
confirmed as a cross-game pattern rather than an FO4 coincidence, with Skyrim
additionally rounding the reciprocal to a fixed 2-decimal table instead of
computing it live.

Same routing as the checks above: Speech AV is a CHARAL output, this pricing
formula is a downstream gameplay-system consumer, not a derived stat itself.

## Lockpicking — LOCKED (community-derived, not named GMSTs), gameplay-system input

Source: UESP *Skyrim:Lockpicking*, 2026-07-04. Weaker sourcing tier than
Pickpocket/Speech above — the page labels this "as it is currently understood"
(community reverse-engineering, no named GMSTs cited), so treat the constants
as good-but-unofficial.

```
SweetSpotDeg     = 60 × 2^(−LockDifficulty) × (0.82 + 0.6·Level/100) × MatchingPerk × (1 + Enchantment + Potion)
PartialPickDeg   = (26 − 4·LockDifficulty) × (0.775 + 1.5·Level/100)     [one zone each side of the sweet spot]

LockDifficulty = 1(Novice)..5(Master)
MatchingPerk   = 1.75 + 0.25·LockDifficulty   if the tier-matching perk is unlocked, else 1
Enchantment    = sum of equipped Fortify Lockpicking magnitude (0.5 = +50%)
Potion         = active Fortify Lockpicking potion magnitude
```

Lockpick durability decays only while "struggling" (pick held outside both the
sweet spot and partial-pick zones); time-to-break is skill- and
difficulty-gated:
```
BaseBreakTime(DifficultyTier) = 2.00s Novice / 1.00s Apprentice / 0.75s Adept / 0.50s Expert / 0.25s Master
BreakTime = BaseBreakTime × (1 + 0.5·Level/100)      [level 100 → 1.5× base]
```
Same "skill AV in, minigame-timing formula out" shape as the sneak-detection
and pickpocket formulas — Lockpicking AV is a CHARAL output, this minigame
tuning is a downstream consumer, not a derived stat itself.

## Sneak Detection (Skyrim) — LOCKED, BUILT as `StealthKind::Skyrim` (M65, #6914) — out of CHARAL scope

Source: UESP *Skyrim:Sneak*, 2026-07-04. A **second engine's** full stealth
detection formula — same "real, sourced, one layer downstream of CHARAL"
bucket as the FNV formula already built in `crates/core/src/stealth.rs`
(see `charal-fnv-fo3-ruleset.md`), not a candidate for the `derived` table.

```
DetectionValue = fSneakBaseValue
               + (SoundFactor + VisualFactor + NoticerSkillFactor) × DistanceAttenuation
               + (NoticerSkillFactor − SneakerSkillFactor)
```
The wiki's own formula has `NoticerSkillFactor` appearing twice (once inside
the attenuated sum, once again unattenuated against `SneakerSkillFactor`) —
transcribed as given, flagged as a possible source-page redundancy rather than
silently "fixed," since neither `VisualFactor` nor either `SkillFactor` term is
decomposed numerically on this page (see PENDING below).

**Fully locked** (named GMSTs):
```
fSneakBaseValue = −15
DistanceAttenuation = (1 − distance/fSneakMaxDistance)^fSneakDistanceAttenuationExponent
                    = (1 − distance/2500)^2                        [fSneakMaxDistance=2500, exponent=2]

SoundFactor = (Movement + Action) × (1 if Sneaker has LoS to Noticer else fSneakSoundLosMult=0.3)
  Movement = (fSneakEquippedWeightBase + fSneakEquippedWeightMult·ArmorWeight) × (fSneakRunningMult if running) × Muffle
           = (12 + 0.5·ArmorWeight) × (2 if running) × Muffle      [Base=12, WeightMult=0.5, RunningMult=2]
  Action   = ActionSound × fSneakActionMult = ActionSound × 2
```
`Muffle` = 1 − magic-effect magnitude (Muffled Movement perk = 0.5 muffle i.e.
50% noise reduction; Silence perk = 0.0 muffle i.e. silent). **Sneak skill
itself does NOT reduce Sound or Visual factor — the wiki is explicit that it
only reduces the Noticer's skill factor term**, the inverse framing from FNV
(where `TargetSkill` reads the *sneaking* actor's own Sneak AV directly). Worth
remembering as a real per-engine formula-shape difference, not just different
constants.

**PENDING** — `VisualFactor` (light-level/LOS-cone dependent, described
qualitatively only: brighter light increases it, equipped-spell glow adds to
it, enchantment aura does not) and both `NoticerSkillFactor`/
`SneakerSkillFactor` (not decomposed to a formula on this page) have no
citable numeric form yet — no guessing, [[feedback_no_guessing]].

Sneak attacks: flat, perk-gated damage multipliers by weapon type (Unarmed/Bow
×2, Two-handed ×2, Sword/Mace/Axe ×3 → ×6 with Backstab, Dagger ×3 → ×6 with
Backstab → ×15 with Assassin's Blade, doubled again by 4 specific Dark
Brotherhood gloves) — a perk-effect table, not a derived-stat formula, same
bucket as every other perk-damage-multiplier table already captured.

**Built (M65, #6914):** `crate::stealth::skyrim` (`crates/core/src/stealth/skyrim.rs`) runs this formula as a
second, parallel row (`StealthKind::Skyrim`, the profile's `stealth` row), with the stealth points, sneak attacks
and the Skyrim sneak hooks; the Visual and skill halves follow the CK *Category:Detection* page, the settings the
load order's (`docs/engine/sneak-detection.md` §4.2).

## Light Armor Rating Bonus — LOCKED, BUILT (player only)

Source: UESP *Skyrim:Light Armor*, 2026-07-04.
```
ArmorRatingMultiplier = 1 + 0.004 × LightArmorSkill    (player)
ArmorRatingMultiplier = 1 + 0.015 × LightArmorSkill    (NPC — distinct, higher, constant)
```
Structurally different from every other Skyrim finding so far: it's a clean
affine **multiplier** output driven by a **skill** AV, not an attribute (Skyrim
has none) — the shape `DerivedStatFormula` already supports (`DerivedInput`
takes any AVIF FormID, not just attributes). **Built 2026-07-04** in
`skyrim_ruleset()` (`crates/core/src/character/skyrim.rs`,
`LIGHT_ARMOR_RATING_COEFF`) — the first entry in Skyrim's previously-empty
derived table, and the first skill-derived (not attribute-derived) entry
anywhere in CHARAL. Marked `player_only` (`DerivedScope::PlayerOnly`) because
NPCs use the distinct `0.015` constant, not modelled — same "NPCs derive
differently" pattern `fallout.rs` already applies to Health/Action Points; a
future NPC-scoped variant would need its own formula entry, not a scope flip.
Resolves against `"DamageResist"` (the CK/AVIF editor ID for the Armor Rating
AV) and `"LightArmor"` (confirmed against `SkillSet::SKYRIM` in `skill.rs`) —
`"DamageResist"` is standard Bethesda-modding knowledge, not independently
re-verified against a parsed AVIF set this session; the resolve-or-skip
contract means a wrong EditorID just skips the entry rather than breaking
anything. 2 new tests (`light_armor_rating_bonus_matches_uesp`,
`_skipped_when_unresolved`), core 508 green, workspace green, 0 new clippy
warnings.

Heavy Armor's presumed-symmetric constant is still unsourced — if it turns up
later it lands as its own entry, not a blocker for this one anymore.

## Armor Rating / Damage Reduction — full formula LOCKED, confirms the built coefficient, most of it out of scope

Source: UESP *Skyrim:Armor*, 2026-07-04. Gives the **complete** per-item armor
formula that the Light Armor coefficient above is only one term of —
independently confirms both constants built above exactly, and closes the
Heavy Armor symmetry question along the way:

```
ItemArmorRating = CEILING[ (BaseRating + ItemQuality) × (1 + 0.4×(Skill+SkillEffect)/100) ]
                 × (1 + UnisonPerk) × (1 + MatchingSet) × (1 + ArmorPerk)

DisplayedArmorRating = Σ ItemArmorRating (worn pieces) + ArmorEffects

DamageReduction% = DisplayedArmorRating × 0.12 + 3.00 × PiecesWorn   [hidden +3%/piece, incl. shield]
                    capped at 80%

PhysicalDurabilityMultiplier = 100 / (100 − DamageReduction%)        [×5 at the 80% cap]
```
`UnisonPerk` = Custom Fit (light) / Well Fitted (heavy); `ArmorPerk` = Agile
Defender (light) / Juggernaut (heavy) — the same perk-pair-per-armor-type
shape already seen in `charal-skyrim-ruleset.md`'s Light Armor perk tree.
**For NPCs the skill coefficient is `1.5` instead of `0.4`, and Custom Fit is
`1.25² = 1.5625` instead of `1.25`** — the `0.4/100 = 0.004` and `1.5/100 =
0.015` here are the **exact same constants** already built into
`LIGHT_ARMOR_RATING_COEFF` (skyrim.rs) and its documented NPC counterpart
above, independently confirmed by a second source. **Heavy Armor uses the
identical `0.4`/`1.5` coefficients** — the formula is generic over armor type,
so there's no separate "Heavy Armor constant" to wait for; the presumed
symmetry above is now confirmed, not just presumed.

**Why the rest stays out of `DerivedStatFormula` / uncoded:** `ItemArmorRating`
sums over **individually-tempered worn items** (Smithing's `ItemQuality` is a
per-item state, not a character AV) with a `CEILING` and three multiplicative
perk gates, then `DamageReduction%` additionally needs the **count of pieces
worn** — none of this is expressible as a function of a fixed 1-2 actor-value
inputs the way `DerivedStatFormula` models Health/Carry Weight/this coefficient.
It's a genuine equipment/combat-system calculation (iterate worn items, sum,
convert to a capped percentage), same "real formula, wrong layer for CHARAL's
per-AV derived table" bucket as the full Alchemy potion-strength formula.
`LIGHT_ARMOR_RATING_COEFF` in `skyrim.rs` remains a correct, useful, but
**partial** piece of this larger picture — the per-item skill-scaling term
only, confirmed correct by this page, not a complete Armor Rating pipeline.
A `DamageReduction%`/durability-multiplier calculator would be a standalone
function (worn-item iteration + the capped percentage formula above), same
shape as `stealth.rs` — real and buildable, but belongs in a combat/equipment
module, not `character/`.

**Since built (M43): `byroredux/src/armor.rs`** is that module — per-piece
rating (both Light and Heavy, `CEILING`, the smithing quality bonus), the
displayed rating, and the capped damage reduction, for the player (`0.4/100`)
and for NPCs (`1.5/100`). The numbers are the `ArmorModel` row of the Skyrim
`CharacterRulesProfile` (`crates/core/src/character/armor.rs`, #6567): `fArmorScalingFactor`
0.12, `fArmorBaseFactor` 0.03, `fMaxArmorRating` 80 and the PC / NPC rating
multipliers (`fArmorRatingPCBase` / `PCMax`, `fArmorRatingBase` / `Max`), each
overlaid with the load order's own GMST so an armor-rebalance mod retunes them.
Six of the seven are master-authored (byte-scanned in Skyrim.esm SE and LE, the
DLC and Creation Club masters); `fArmorRatingPCBase` is a CK *Settings* page
default (1.0) that no master authors, kept as an overlay for mods that add it,
installed as a resource by `install_armor_book` (the consumer tests no game).
The model builds its two skill multipliers from the two coefficients here
(`LIGHT_ARMOR_RATING_COEFF` and `ARMOR_SKILL_RATING_COEFF_NPC` in `skyrim.rs`)
instead of restating them (#6568), so the constants have one home. It does not
read the `DamageResist` derived row built above, and nothing writes the
displayed rating into `DamageResist`. The row has no reader either: it is a
`PlayerOnly` `Multiplier` row, and `CharacterRuleset::actor_value` composes
only `ActorGeneral` `Absolute` rows, so a `GetActorValue DamageResist` returns
the carried entry, never `1 + 0.004 · LightArmor` (#6763). The armor model is
the whole Skyrim armor story; the row is a tested coefficient carrier with no
runtime effect.

Also on this page, not skill-derived (equipped-weight-derived, applies
regardless of armor skill): **movement speed penalty** = `min(15%, TotalEquippedWeight × 3/23)` —
a universal encumbrance mechanic, not part of the Light Armor governance
graph, noted here only because it appeared on the same page.

## Block damage reduction

The Skyrim character profile installs its `BlockModel`. The damage pass reads the held guard from
canonical hands and the defender's Block actor value. An ordinary shield block scales with the
shield's authored `ARMO` rating. A weapon or left-hand torch scales with the incoming weapon's
authored `WEAP` damage. An unarmed attacker contributes zero base weapon damage. Bare hands offer
no damage reduction in an ordinary Skyrim block. [Published in-game measurements](https://www.gamesas.com/did-some-experiments-blocking-and-here-are-the-results-t302871.html) and [Bethesda's manual, Block](https://assets.ctfassets.net/rporu91m20dc/1IuJHrbXY8GqSQQM0GuuUM/2a3c85e2d7772c2eb45f996443f320f4/manual_skyrim-le_ps3_en-us.pdf).

```text
rating_factor = 1 + 0.015 × Block
shield = fShieldBaseFactor + fShieldScalingFactor × shield_base_armor × rating_factor / 100
weapon = fBlockWeaponBase + fBlockWeaponScaling × attacker_base_weapon_damage × rating_factor / 100
stopped = min(fPlayerMaxResistance / 100, reduction × power_attack_multiplier)
```

`Skyrim.esm` authors the shield base and scale as `0.45` and `0.2`, the weapon base and scale as
`0.30` and `0.2`, and `fBlockPowerAttackMult` as `0.66`. The default resistance cap is 85%.
`fCombatHitConeAngle` defaults to 35° off the forward axis. For a player the guard follows the view
yaw. A projectile carries its incoming direction and the weapon's base damage through the hit
queue. Armor and the guard multiply their damage factors. [Block angle experiments](https://forums.uesp.net/viewtopic.php?p=1297223).

The [Skyrim block smoke](../smoke-tests/skyrim-block.sh) checks ordinary frontal hits with a shield,
sword, torch and bare hands. Shield Wall, Fortify Block and perk-specific arrow or spell defenses
remain separate mechanics.

## Alchemy potion/poison strength — LOCKED, crafting-system output (not an actor stat)

Source: UESP *Skyrim:Alchemy* "Formula" section, 2026-07-04. Named GMSTs
`fAlchemyIngredientInitMult=4`, `fAlchemySkillFactor=1.5`:
```
Result = fAlchemyIngredientInitMult × BaseMag × SkillMult
        × AlchemistPerk[1.0–2.0] × BenefactorPerk[1.25] × PhysicianPerk[1.25]
        × PoisonerPerk[1.25] × SumOfEnchantments[≥1.0] × SeekerOfShadows[1.1]

SkillMult = 1 + (fAlchemySkillFactor − 1) × Skill/100 = 1 + 0.005·Skill

If Result < BaseMag, Result = BaseMag (magnitude floor).
```
Same "clean affine SkillMult term" shape as Light Armor's `1+0.004·Skill`
Armor Rating bonus above — second confirmation that Skyrim's
skill-drives-a-multiplier pattern is a real recurring shape, not a one-off.
**Routed further out of CHARAL scope than every other finding so far**: the
output isn't even an actor stat modifier (like Pickpocket chance or Barter
price) — it's the potency of a **crafted item** (a potion/poison), which then
separately affects whoever consumes it. Firmly a crafting-system formula, not
a derived stat or even a gameplay-system consumer of an actor's own stats.

## Enchanting effect strength — LOCKED, crafting-system output, genuinely different formula shape

Source: UESP *Skyrim:Enchanting Effects*, 2026-07-04. Third crafting-system
skill-multiplier found this session (after Alchemy, Light/Heavy Armor), but
this one **breaks the affine pattern**:
```
NetMagnitude = BaseMagnitude × SoulMultiplier × SkillMultiplier
             × (1+PotionEffect) × (1+EnchanterPerk) × (1+SpecificPerkMod) × (1+SeekerOfSorcery)
             , floored

SkillMultiplier = 1 + (Skill/100) × (Skill/100 − 0.14) / 3.4     ← QUADRATIC in Skill, not affine
```
At Skill=100: `1 + 1×0.86/3.4 = 1.2529` — matches the source's own worked
claim ("100 skill points grants ~25.29%"). This is the **first quadratic
skill-derived term found in CHARAL research** — every other skill-multiplier
this session (Alchemy `1+0.005·Skill`, Armor `1+0.004·Skill`) was a clean
affine line; Enchanting's curve accelerates at high skill instead. Worth
remembering if a future audit assumes "skill multipliers are always affine" —
they aren't, universally.

`SoulMultiplier` is a discrete table (Grand ×1, Greater ×2/3, Common ×1/3,
Lesser ×1/6, Petty ×1/12) keyed by soul-gem size, not a continuous formula.
Weapon enchantments additionally have a **Charges Per Use** formula
(`3×(BaseCost×Magnitude/MaxMagnitude)^1.1×(1−√(Skill/200))`) governing uses
before recharge — another skill term, this one under a square root, a third
distinct shape. Soul charge capacities are a matching discrete table (Grand
3000 → Petty 250).

Same routing as Alchemy: output lands on a **crafted item** (an enchanted
weapon/armor piece), not an actor stat — firmly a crafting-system formula, not
a CHARAL derived stat or even a gameplay-system consumer of the actor's own
stats. Documented for the formula-shape diversity, not as a build candidate.

**`BaseCost` closed** (source: UESP *Skyrim Mod:Mod File Format/INGR*,
2026-07-04 — a binary record-format spec, not a gameplay page, fetched to
resolve the dangling "calculated according to the formula listed here"
reference above):
```
effect_base_cost = auto-calc'd from the MGEF's own EFIT struct via:
  effect_cost = effect_base_cost_constant × (Magnitude × Duration / 10)^1.1
  (Magnitude < 1 treated as 1; Duration = 0 treated as 10)
```
Record-format detail, not a new gameplay formula — closes the reference, does
not add a new derived stat. `INGR` (and the shared `MagicItem` struct this
formula lives on) is already parsed in `crates/plugin/src/esm/records/items.rs`,
so this doesn't surface a parser gap either.

## Disease — a genuinely different mechanism from the Fallout affliction family

Source: UESP *Skyrim:Disease*, 2026-07-04. Skyrim disease is the natural place
to expect the affliction-family pattern (`crates/core/src/character/
affliction.rs`, built for FO3/FNV/FO4/FO76 Radiation/Poison/Disease
Resistance) to reapply — **it doesn't**. Noted explicitly in `resistance.rs`'s
module doc so nobody reuses `AfflictionTable` here without redesigning it:

- **No pool, no threshold bands.** Each disease (Ataxia, Bone Break Fever,
  Rockjoint, …) is a discrete **binary** status — caught or not — carrying a
  **fixed** flat percentage penalty (e.g. Ataxia: "picking locks and
  pickpocketing 25% harder"). There's no accumulating damage value crossing
  escalating thresholds the way Rads/poison do in Fallout.
- **Survival Mode's escalation is a 3-rung state machine, not a continuous
  pool.** Untreated diseases progress Normal → Severe → Crippling after a
  fixed 24 real/game hours, each rung a **fixed** percentage (typically
  25%/50%/75%) — discrete state transitions gated by elapsed time, not
  `reevaluate_affliction`'s continuous-value diff.
- **Resistance is flat immunity, not Endurance-derived.** Argonian/Bosmer
  have a constant 50% Resist Disease; werewolves/vampires get 100% (and are
  mutually exclusive as a result — a werewolf can never become a vampire).
  No attribute feeds a resistance formula the way FO3/FNV's `(END−1)·k` does.
- **No numeric infection-chance formula given** on this page — contact with a
  disease-carrying creature/trap presumably rolls a chance, but no percentage
  or formula is stated.

If Skyrim disease is ever modelled, it needs its **own** mechanism (a
discrete status-effect marker + fixed-penalty table, optionally a 3-state
escalation timer for Survival Mode) — not a reuse of the pool/threshold
`AfflictionStatus`/`AfflictionTable` pair. Not built — no consumer system
(status effects / potions) exists yet to wire it into, same reasoning as
every other "real mechanism, no consumer yet" item this session.

## Vampirism stage progression — a DIFFERENT shape again, closer to the affliction family than Disease was

Source: UESP *Skyrim:Vampirism*, 2026-07-04. Unlike Disease immediately
above, Vampirism's 4-stage progression is **quantitatively clean** and
worth full capture:

```
Stage advances +1 per 24 real/game hours without feeding on a sleeping NPC.
Feeding always resets to Stage 1.  Stage ∈ {1,2,3,4} (no Stage 5+ — caps at 4).

Weakness to Sunlight (Health/Magicka/Stamina penalty while outside 5am–7pm):
  Penalty = −15 × Stage        (Stage 1→−15, 2→−30, 3→−45, 4→−60 — clean affine)

Resist Frost / Weakness to Fire, vanilla:    25 × Stage %        (25/50/75/100)
Resist Frost / Weakness to Fire, Dawnguard:  10 + 10 × Stage %   (20/30/40/50)
Resist Disease / Resist Poison:              flat 100% at every stage (not stage-scaled)

Vampiric Drain (Destruction power):
  HealthDrain/sec = Stage + 1        (2/3/4/5 — clean affine)
  MagickaCost/sec = 6/10/13/17       (NOT affine — deltas 4,3,4, a near-linear table)
```

**This is structurally much closer to the affliction family's shape than
Disease was**: a monotonic "time since last reset" value (hours since
feeding) crossing fixed thresholds (24/48/72/96h) that gate escalating flat
penalties, reset to zero on a trigger event (feeding) — that's exactly
`AfflictionTable`'s `{pool + bands + reset}` shape, just with the pool being
**elapsed time**, not accumulated damage. `AvPenalty{avif, delta}` already
models "−15×Stage to Health/Magicka/Stamina" as one `AvPenalty` entry per
pool AV per band. The one repurposing this would need: `ActorValue::damage`
is normally populated by `apply_damage()` from combat hits, not a periodic
time-tick — using it for "hours since feeding" would need a new system that
increments it once per game-hour (via the existing `TotalTime`/`DeltaTime`
resources) rather than reusing combat's damage-application path. Not
contradicting the Disease finding above — they're genuinely different
Skyrim status mechanisms (Disease: fixed binary status; Vampirism: a
monotonic timer crossing bands), and this one plausibly **does** fit
`affliction.rs`'s existing mechanism with a time-tick adapter, unlike Disease.
Not built — flagging as a stronger build candidate than Disease specifically
*because* the mechanism shape matches, but still no consumer system (a
feed/reset trigger, a day/night cycle check for the sunlight penalty) exists
yet to justify it.

**Cross-game confirmed 2026-07-04**: Oblivion's Vampirism (`charal-oblivion-
ruleset.md`) uses the exact same 24h-per-tier, feed-resets mechanism shape,
independently — this is now a two-game pattern, not a Skyrim one-off.

## Weapon skill → damage — RESOLVED: it's a perk-rank step table, not a smooth multiplier

Sources checked 2026-07-04: UESP *Skyrim:Combat*, *Skyrim:Damage*,
*Skyrim:Two-handed*, *Skyrim:One-handed*, and now *Skyrim:Archery* — the
fifth confirms the mechanism directly and closes the thread. *Skyrim:Archery*
states plainly: "the trajectory and speed of arrows are independent of a
character's skill level in Archery; only damage increases with skill level."
That sounded at first like the smooth multiplier the first four pages
couldn't locate — but the Skill Perks section reveals the actual mechanism:

```
Overdraw (5 ranks, unlocked at Archery 0/20/40/60/80):
  Rank 1 (Archery ≥0):  Archery damage ×1.2
  Rank 2 (Archery ≥20): Archery damage ×1.4
  Rank 3 (Archery ≥40): Archery damage ×1.6
  Rank 4 (Archery ≥60): Archery damage ×1.8
  Rank 5 (Archery ≥80): Archery damage ×2.0
```
This is a **discrete 5-step table keyed to skill thresholds**, structurally
identical to the Vampire Lord/Werewolf **level**-bracket tables already
documented above — just bracketed by **skill** instead of **level**. It
confirms, rather than contradicts, the conclusion from the previous four
pages: there is **no intrinsic smooth `×(1+k·Skill)` term** for weapon
damage (unlike Armor Rating/Alchemy/Enchanting) — "damage increases with
skill level" in Archery's case means *exactly* "you unlock Overdraw's next
rank," a perk-gated step function, not a continuous curve. One-Handed's
`Armsman` and Two-Handed's `Barbarian` are presumably the same shape
(5-rank, matching thresholds, matching multipliers — not independently
re-verified here, but named in earlier pages as direct parallels to
Overdraw). **A sixth confirmed instance of the bracketed-step-table shape**
this session (alongside Vampire Lord Damage/Resist, Werewolf Claws Damage/
Armor) — just the first one bracketed by skill rather than level. Not built
— `DerivedStatFormula` doesn't model step tables, same reasoning as the
Vampire Lord/Werewolf tables above, and this is squarely a perk-effect table
rather than a CHARAL derived stat regardless.

## Vampire Lord — LOCKED, a fourth distinct "stats scale with level" shape

Source: UESP *Skyrim:Vampire Lord*, 2026-07-04. The Dawnguard transformation
form built on top of ordinary Vampirism (above). Its Health/Magicka/Stamina/
Damage/Resist bonuses scale with **player level**, but as a **9-bracket step
table**, not a continuous formula — a genuinely different shape from
everything else level-derived found so far (FO4's continuous
`bias+coeff·Level` Health formula, Skyrim's own `+10/level` pool-pick,
Vampirism's `24h-tier` timer):

```
Level bracket:  1–10 / 11–15 / 16–20 / 21–25 / 26–30 / 31–35 / 36–40 / 41–45 / 46+
Damage bonus:    +0  /  +5   / +10   / +15   / +20   / +25   / +30   / +35   / +40
Health bonus:   +50  / +75   /+100   /+125   /+150   /+175   /+200   /+225   /+250
Magicka bonus:  +40  / +60   / +80   /+100   /+120   /+150   /+160   /+180   /+200
Stamina bonus:   +0  / +10   / +20   / +30   / +40   / +50   / +60   / +80   /+100
Resist Damage:  100  /125    /150    /175    /200    /225    /250    /275    /300
```
Note the bracket widths aren't uniform (the first spans levels 1–10, the rest
span 5 each) — this **cannot** be expressed as `DerivedStatFormula`'s
continuous affine/bilinear shape; it would need a lookup-table deriver, a
structurally different mechanism (same family as the FO4 companion
level-list HP snapshots noted in `charal.md` §7.1, not the smooth-formula
family). Vampiric Drain's health-drain-per-second and Raise Dead's reanimate
duration follow the same level-bracket table, not shown in full here.

**Perk-cost progression is a clean arithmetic sequence, unlike the stat
table**: the Vampire Lord skill tree's kill-count-to-unlock-next-perk starts
at 5 and increases by 2 each time (`5, 7, 9, 11, …`), i.e.
`KillsToUnlock(n) = 2n + 3` for the nth perk (1-indexed) — an affine formula,
just over "perk index" rather than a character AV.

Not built — this is a Dawnguard-DLC transformation-form mechanic with no
consumer system (no transformation/form-swap mechanic exists in the engine),
same reasoning as every other "real data, no consumer" item this session.

## Lycanthropy (Werewolf) — same level-bracket table shape, confirms the perk-cost formula cross-mechanism

Source: UESP *Skyrim:Lycanthropy*, 2026-07-04. Skyrim's other monstrous
transformation, structurally parallel to Vampire Lord but with real
differences worth keeping straight:

```
Werewolf Claws (Beast Form), 9-bracket step table — SAME bracket edges as Vampire Lord:
Level bracket:  1–10 / 11–15 / 16–20 / 21–25 / 26–30 / 31–35 / 36–40 / 41–45 / 46+
Damage bonus:    +0  /  +5   / +15   / +25   / +30   / +35   / +40   / +50   / +60   ← irregular deltas (5,10,10,5,5,5,10,10), NOT clean
Armor Rating:     0  /  50   / 100   / 150   / 200   / 250   / 300   / 350   / 400   ← clean +50/bracket (DG only)
```
Unlike Vampire Lord's Damage column (clean `+5/bracket`), Werewolf's Damage
deltas are irregular (5,10,10,5,5,5,10,10) — genuinely hand-tuned, not a
formula, so don't force-fit it. Armor Rating **is** clean (`50×bracket`),
same step-table shape as Vampire Lord's Resist Damage (`100+25×bracket`) —
different base/slope, same mechanism, now confirmed used for **two**
transformation forms, not a Vampire-Lord one-off.

**Base Beast Form bonuses are flat, not level-scaled** (contrast the
level-bracketed Claws table above): Health +50, Stamina +100 (+150/+200 with
Ring of the Hunt), stamina regen 5%→20% of total, Carry Weight +2000, base
unarmed damage 4→20, reach 96→150 — all flat constants regardless of level.

**No time/feeding-based stage-escalation system, unlike Vampirism.** This is
the clearest mechanism-shape divergence between Skyrim's two monstrous
transformations: Vampirism/Vampire Lord penalizes you more the longer you go
*without* feeding (a real timer crossing thresholds); Werewolf/Beast Form has
no equivalent — transformation is simply time-limited per use (once/day, or
unlimited with the Ring of Hircine) with no in-form escalating penalty. Feeds
only reset the *skill tree progress* counter, not a stage/hunger state.
Becoming a werewolf cures all diseases including any vampirism stage on
first transformation — mutually exclusive with vampirism, confirmed from
both the vampire pages and here (third independent confirmation).

**Perk-cost formula is IDENTICAL to Vampire Lord's, confirmed exactly**: "the
first perk requires five feedings; after that, each new perk requires two
more feedings than the last" — the same `KillsToUnlock(n) = 2n+3` sequence
(5,7,9,...) as Vampire Lord's kill-count formula, now a **confirmed
cross-mechanism pattern**, not independently reinvented per form. The page's
own total — "165 feedings to complete the entire tree" (11 perks) — is an
exact match: `Σ(n=1..11) (2n+3) = 132+33 = 165`. Strong validation of the
formula via an independently-stated total.

Not built — same DLC/no-consumer-system reasoning as Vampire Lord.

## Unarmed Combat — confirms no Hand-to-Hand skill exists, cross-validates two level-bracket tables

Source: UESP *Skyrim:Unarmed Combat*, 2026-07-04. Explicit confirmation:
"Unarmed Combat does not have its own skill tree and cannot be developed
like other skills" — Skyrim genuinely dropped Hand-to-Hand as a skill
(matches `SkillSet::SKYRIM`'s 18-skill roster, no Hand-to-Hand entry). Base
unarmed damage is a flat per-race constant (4 for Men/Mer, 10 for Khajiit/
Argonian) that **does not scale with level or any skill at all** — not the
same "weapon skill has no formula" question from the previous section (there
weapon skills exist but no smooth term was found; here there's no skill AV to
begin with), but the same practical shape: another flat/perk-only Skyrim
combat stat with zero smooth-scaling term.

**Independently cross-validates two already-documented level-bracket
tables** via numeric restatement: "Vampire Claws increase unarmed damage by 5
for every five levels [starting at 11]... maximum of 40 points at level 46"
matches the Vampire Lord Damage column exactly (`+0..+40` in `+5`
increments); "[werewolf] bonuses... from 0 at level 10 or less to 60 at level
46" matches the Werewolf Claws Damage column's endpoints exactly (`+0` →
`+60`). Both transcriptions confirmed correct by an independent source page.

Also notes `Bestial Strength` (Werewolf perk, up to 4 ranks) as a flat
`×1.25/1.5/1.75/2.0` damage multiplier depending on rank taken — a clean
perk-rank arithmetic sequence (`1 + 0.25×rank`), not skill-derived, same
"perk table, not a formula" bucket as everything else perk-gated this
session. No CHARAL/build action — purely confirmatory + minor flavor data.

## Magicka — confirms the built pool model, surfaces two new items

Source: UESP *Skyrim:Magicka*, 2026-07-04. **Directly confirms the already-
built model**: "each time you level up your character, you may add ten
points of magicka" — matches `SKYRIM_POOL_BASE=100` + `LevelingModel::SKYRIM
.pool_pick_gain()=10` (`skyrim.rs`) exactly. Also confirms High Elves get
+50 Magicka over other playable races — a flat race bonus **not currently
modelled** (Skyrim's `AttributeSet` is empty by design; this would need a
per-race bonus table, not an attribute-derived formula — same shape as
Oblivion's per-race skill starting bonuses already captured elsewhere).

**New PENDING item**: "the cost of a spell goes down as you improve the
skill corresponding to its school" — a genuine skill-derived formula (spell
Magicka cost as a function of the relevant Magic school skill), but this
page only gives two worked *endpoints* (a 1426-cost spell → 424 at skill 100
+ perk; a dual-cast 2344-cost spell → 696 at skill 100 + perk) without the
intermediate curve. The actual formula lives on the page this one links to,
*Skyrim:Magic Overview* § Spell Cost — not fetched this session. Worth
checking: this is the Magic-school analog of the weapon-damage question
just resolved, and could turn out either smooth (contra weapon damage) or
perk-stepped (like Overdraw) — genuinely unknown until that page is read.

**NPC Magicka is a 3-part composition, a new shape**: `race base (0-200,
players start 50) + per-NPC fixed adjustment (-50 to 20000, mostly 0) +
0-10/level from class` (**implemented, #5914**: `skyrim_class_pool_points` — `10·(L−1)` split by the `CLAS DATA` 0x20-0x22 attribute weights, Health also `+5·(L−1)`, equal weights in reverse AV order; reproduces the baked `DNAM` pools of all 935 vanilla auto-calc NPCs) — structurally closer to the FO4 companion
level-list HP snapshots (`charal.md` §7.1, a per-entity table) than to any
clean formula; not pursued further as a build target, just recorded so an
eventual NPC Magicka deriver doesn't get modelled as a clean attribute
formula when it's actually race+override+class composition.

## Relationship Rank (Disposition) — a fifth reputation-family instance, explicitly SPEECH-DECOUPLED

Source: UESP *Skyrim:Disposition*, 2026-07-04. A genuine architectural break
from earlier games worth flagging explicitly: "the Disposition stat is no
longer visible to the player **and cannot be affected by performing
speechcraft**." Skyrim replaced whatever continuous, SPECIAL/Speech-driven
Disposition score older TES games used with a **discrete 9-value
Relationship Rank**, changed **only** by quest/favor completion — not by any
skill, attribute, or dialogue check:

```
Rank:  -4         -3      -2   -1     0             1        2          3      4
Name:  Archnemesis Enemy   Foe  Rival  Acquaintance  Friend   Confidant  Ally   Lover
Theft threshold (max item value takeable, not counted as theft):
                                              —        25       50        100    500
```
Same `{ score + band classifier → gameplay effect }` shape as the reputation
family (Karma / FNV Reputation / FO4 Affinity / Starfield Affinity), making
this a **fifth instance** — but the coarsest one by far: a 9-value discrete
scale (not a wide continuous range), changed by direct quest-scripted
rank-sets (`=1`, `0→1`, `min 1`, `=-1` — explicit target/floor/ceiling
operations, not additive deltas like FO4's `±15/±35` Affinity reactions), and
**zero skill/attribute influence of any kind** — the first reputation-family
instance that's entirely disconnected from CHARAL's AV substrate. This
matters for scope: Skyrim's already-documented Persuade/Intimidate/Bribe
checks (above) do **not** feed into this rank at all — they're one-off
dialogue-success gates with no accumulating reputation consequence, fully
decoupled from Relationship Rank. Combat allegiance (Ally/Friend vs. hostile)
is also gated off this same rank via NPC faction, not a separate stat.

Not built — no per-NPC relationship storage or quest-scripting-trigger system
exists yet; same "real family member, no consumer" reasoning as the rest of
the reputation family before their own components got built.

## Carry Weight — LOCKED, clean formula, but exposes a real `DerivedStatFormula` reading-model gap

Source: UESP *Skyrim:Carry Weight*, 2026-07-04. Base Carry Weight is 300
(150 in Survival Mode); each level-up pick into Stamina adds **both** +10 to
the Stamina pool **and** +5 to Carry Weight simultaneously (the two pool
picks — Health/Magicka/Stamina — aren't independent of Carry Weight the way
they looked from `skyrim.rs` alone). Since every Stamina pick contributes
`+10` Stamina and `+5` Carry Weight together, Carry Weight is a clean linear
function of the Stamina pool:
```
CarryWeight = 250 + 0.5 × BaseStamina
  (derived from: CarryWeight = 300 + 5n, BaseStamina = 100 + 10n  ⟹  n = (BaseStamina−100)/10)
```
Verified against the page's own numbers: 0 picks → BaseStamina 100 →
250+0.5×100 = 300 ✓; 1 pick → BaseStamina 110 → 250+0.5×110 = 305 = 300+5 ✓.

**This is a real, clean, buildable absolute derived stat — the first
candidate for Skyrim's `derived` table that isn't a multiplier — but it
exposes a genuine gap in `DerivedStatFormula`'s reading model.** The source
is explicit: "Carry Weight is only controlled by your base Stamina, and
therefore **temporary changes to Stamina, such as Fortify Stamina, do not
have any effect** on Carry Weight." `DerivedInput::read()` (`derived.rs`)
unconditionally calls `ActorValues::current(avif)`, which folds
`base + permanent_mod + temporary_mod − damage` — there is **no way today**
to derive off an AV's `base` component alone. Building this naively with the
existing `DerivedStatFormula::affine` would let a Fortify Stamina potion
incorrectly inflate Carry Weight, directly contradicting the sourced
behavior. `ActorValue.base` is a public field (`ecs/components/
actor_values.rs`) and `ActorValues::get(avif)` already exposes the raw
layered entry, so the data is reachable — `DerivedInput` just has no variant
that reads it instead of `current()`.

**Audited the existing formulas before touching the struct** (per
[[feedback_audit_findings]] — verify before extending shared code). Checked
`charal-fo4-ruleset.md`/`charal-fnv-fo3-ruleset.md` for any source-text
statement on whether temporary attribute buffs (e.g. Fortify Endurance)
affect each already-built stat:
- **FO4 Health is explicitly confirmed correct as-is**: its own doc quotes
  the source directly — "health rescales **dynamically** with any Endurance
  / level change — there is no permanent/temporary split for player HP." So
  `current()` is the *right* read for FO4 Health, not a bug.
- **Everything else is genuinely unaudited, not confirmed either way**: FO3/
  FNV Health/AP, and every game's Carry Weight/Melee Damage/Critical Chance/
  Unarmed Damage/Radiation/Poison Resistance, have no source-text statement
  on this question recorded in either doc. Not claiming these are wrong —
  no citation says so — but `DerivedInput::read()`'s "always read `current()`"
  behavior was verified for exactly one formula and simply assumed for the
  rest. Recorded as a standing open item, not a proven defect.

Given only Skyrim Carry Weight has a **positive, sourced** requirement for
base-only reading, and nothing else is confirmed to need it, the safe move
was additive: `DerivedStatFormula` gained a chainable `.a_from_base()`
method (packed into the struct's `base_reads: u8` bitfield —
`size_of::<DerivedStatFormula>()` is **36 bytes**, enforced by
`formula_is_thirty_six_bytes_and_copy`, having grown from 32 B when
`clamped_below`'s `floor: f32` landed under #2939), with **zero behavior
change** to any of the 9+ already-built formulas (they
never call the new methods, so `base_reads` defaults to 0 = `current()`,
unchanged). **Built 2026-07-04**: `derived.rs` (the reading-mode plumbing +
`a_from_base_ignores_temporary_mods` test) and `skyrim_ruleset()`
(`CARRY_WEIGHT_BIAS=250.0`, `CARRY_WEIGHT_STAMINA_COEFF=0.5`, resolves
`"CarryWeight"`/`"Stamina"`). 4 new tests total (2 in `derived.rs`, 2 in
`skyrim.rs`, one of which proves a Fortify Stamina `temporary_mod` does NOT
move Carry Weight); core suite 511 green (up from 508), workspace green,
0 new clippy warnings. Skyrim's `derived` table now has 2 entries: Light
Armor Rating (multiplier, player-only) and Carry Weight (absolute,
actor-general, base-Stamina-derived).

## Skyrim NPC derivation (CLAS) — LOCKED

For auto-calculated NPCs, the `CLAS` record supplies the skill and attribute
weights and `NPC_.ACBS` supplies the effective level. The level is
`max(calc_min, 1)` when the PC-Level-Mult flag is set, otherwise
`max(record_level, 0)`. The three attributes start with the race's RACE.DATA
Health, Magicka, and Stamina values; NPC ACBS offsets are then added to the
matching starting values. The master-backed level-growth rule gives Health
`+5 × (level − 1)` and distributes `10 × (level − 1)` points across Health,
Magicka and Stamina using their three `CLAS DATA` attribute weights (Health's
`+5` is on top of its weighted share).

The 18 skills start at **15**. The class skill weights allocate
`8 × max(level − 1, 0)` points: complete weighted rounds first, then remaining
points in descending weight order, breaking ties by **higher actor-value index
first**. Skyrim.esm's baked `DNAM` values settle the UESP *CLAS* page's
conflicting prose and example; the oracle comparison agrees with this order for
916 of 929 sampled auto-calc NPCs. Positive race skill bonuses are added after
class allocation, and final skills are clamped to 0–100. The UESP page does not
specify how overflow is redistributed when a skill reaches 100; the capture
records the observed master result and does not infer redistribution.

For auto-calc-off NPCs, `DNAM` skill values are the oracle and are used as
authored. The race bonus and class allocator are not applied to those stored
values. A missing/non-finite/non-positive derived attribute is omitted by the
current importer rather than synthesized. Sources: [UESP Skyrim:Classes]
(https://en.uesp.net/wiki/Skyrim:Classes), Skyrim.esm NPC `DNAM` values, and
the xEdit record definitions.

## XP / level curve — LOCKED

Skyrim's character XP curve is authored by the GMST settings
`fXPLevelUpBase` and `fXPLevelUpMult`, whose vanilla values are 75 and 25:
XP to the next level is `25 × level + 75`. A skill raised to rank `R` awards
`R` character XP; that coefficient is an engine rule, not a
`fXPPerSkillRank` GMST. Each level also grants a 10-point
Health/Magicka/Stamina pool pick and a perk. Source: [UESP Skyrim:
Leveling](https://en.uesp.net/wiki/Skyrim:Leveling). Mods may override the two
authored curve GMSTs; the parser supplies those values when present and falls
back to the vanilla defaults above.

## Skill-XP cost curve — LOCKED (previously cited only in code comments, not captured here)

Distinct from the character XP curve above: this is the *skill-internal* cost
to raise one skill by one point, which then feeds the character XP curve via
the `R` character XP per skill rank noted above. The formula is

```
cost(current_level) = SkillImproveMult · current_level^fSkillUseCurve + SkillImproveOffset
```

`fSkillUseCurve` is a single global GMST, default **1.95**.
`SkillImproveMult` / `SkillImproveOffset` are AUTHORED per skill (e.g.
Lockpicking: `0.25` / `300`). Worked example: raising Lockpicking from 15 to
16 costs `0.25 × 15^1.95 + 300 ≈ 349.13`. Cumulative cost between two levels
is the sum of the per-step costs, not a closed form. Source: [UESP Skyrim:
Leveling](https://en.uesp.net/wiki/Skyrim:Leveling). Implemented as
`skyrim_skill_xp_to_next` / `skyrim_skill_xp_between` /
`SKYRIM_SKILL_USE_CURVE` (`crates/core/src/character/skyrim.rs`), pinned by
`skill_xp_cost_matches_uesp_lockpicking`. The curve `Game.AdvanceSkill` uses is
the load order's `fSkillUseCurve`, with `SKYRIM_SKILL_USE_CURVE` as the default
(`SkillScaling::use_curve`, LMC-SET-002), pinned by
`the_load_orders_skill_use_curve_sets_the_cost`.

## Bleedout, encumbrance, barter defaults — LOCKED (#6284)

The executable defaults `CharacterRulesProfile::SKYRIM` carries (#5921), captured
here so the row can be checked against a document.

- **Essential bleedout.** `fEssentialDeathTime` defaults to **30 s** in
  SkyrimSE.exe's setting table; Skyrim.esm authors **20 s**, which overrides it.
  `fEssentialHealthPercentReGain` defaults to **0.3** (`scripting.md`, "Essential
  and Protected actors, bleedout").
- **Over-encumbrance — no sprint.** UESP *Skyrim:Carry Weight*: "If you try to
  carry a combined weight that is greater than your Carry Weight, you will be
  limited to walking, unable to run or sprint." The capacity is the Carry Weight
  formula above; the rule is `OverEncumberedRule::NoSprint`.
- **Barter.** The executable defaults `fBarterSellMax=0.95` and
  `fBarterBuyMin=1.05` are captured in "Barter prices" above.

## Perk rows — `add_perk_raises_rank` and the entry-point dialect (#6770)

- **`add_perk_raises_rank` = false — an OPEN QUESTION, not a finding.** No primary
  source settles whether a scripted `AddPerk` on a held Skyrim perk raises its rank:
  CK *AddPerk - Actor* says nothing about ranks, CK *Perk* marks Num Ranks "Not
  applicable" and entry Rank "Not used". Fallout 3 / New Vegas and Fallout 4 do raise
  it (their captures cite GECK *AddPerk* and FO4 CK *Perk*); Skyrim is **unverified**,
  so the row keeps the rank until a source says otherwise (`docs/prd/perk-entry-points.md`,
  PERK-BODY-001 and PERK-GATE-004).
- **`perk_entry_points` = `Skyrim`.** The `PERK` entry-point numbering decoded by
  `wbDefinitionsTES5.pas`, which the value-math composition and the barter price
  hooks read.

## Archery (bow) — BUILT (#7055)

`BowModel::SKYRIM` (`crates/core/src/character/bow.rs`, the profile's `bow` row), read from the load order by
`BowModel::with_gmst`. UESP *Skyrim:Archery*:

```text
draw complete = 0.4 s (nock) + 1.66 s / (weapon speed * (1 + Quick Shot)) + 0.6 s     (2.66 s at speed 1, no perk)
arrow speed   = the arrow's PROJ speed, at a full draw only
damage        = (bow + arrow) * (1 + 0.005 * Archery)                                   ("+0.5% per skill point")
```

The arrow tilts up 2 degrees first-person and 2.5 third-person (`f1PArrowTiltUpAngle`, `f3PArrowTiltUpAngle`) and
stops doing damage past `fVisibleNavmeshMoveDist` 4096 ("phase through targets"). **Declared gaps:** a partial draw's
damage and speed (no documented formula, Q4: an early release fires nothing) and the Quick Shot perk (no perk yet, 1).

## Crime — fines per crime faction (built), guards and jail (not built)

Sources: CK *Crime*, *Faction* (Crime Tab), *Creating a Custom Crime Faction*,
*GetCrimeGold*; UESP *Skyrim:Crime*; xEdit `wbDefinitionsTES5` (`FACT`).
Built as `CrimeModel::SKYRIM` (`BountyScope::CrimeFaction`) on the Skyrim rules
profile, `FactionCrime` parsed from the `FACT` Crime tab
(`parse_fact_crime`, Skyrim and FO4), and `crime.rs::charge_crime_factions`.

- **Where the bounty goes.** "Crimes are reported to an Actor's Crime Faction":
  every witness's own crime faction (the base `NPC_`'s `CRIF`, or a script's
  `SetCrimeFaction`) gets the fine, once, into the existing
  `FactionCrimeGold` (non-violent: theft, trespass, pickpocket; violent:
  assault, murder). Animals witness too (`creatures_witness`). The CK's note
  that a witness reports to the *victim's* crime faction when the victim has
  one, and the "Ignore crimes against non-members" flag, are not modelled.
- **What a faction fines.** `Track Crime` (DATA bit 6) is required; the
  `Ignore Crimes: Murder / Assault / Stealing / Trespass / Pickpocket` bits
  drop a kind; `Crime Gold - Use Defaults` (bit 12) uses the model's defaults
  (theft half the item value **rounded down**, trespass 5, pickpocket 25,
  assault 40, murder 1000: UESP *Skyrim:Crime*), otherwise the `CRVA` values
  (theft is the item value times the faction's own steal multiplier). In
  Skyrim.esm 58 factions track crime: 10 use the defaults and 48 author their
  own values, many of them zero (a hold's crime faction fines nothing for a
  kind it authors as 0).
- **Conditions.** `GetCrimeGold` (459), `GetCrimeGoldViolent` (375),
  `GetCrimeGoldNonviolent` (376) and `CanPayCrimeGold` (497) read that bounty;
  the faction is the parameter or, with none, the calling actor's crime
  faction. 459 is `GetActorCrimePlayerEnemy` on FO3 / FNV and stays unmodeled
  there. `GetIsCrimeFaction` (152) has no documented meaning and is not built.
- **Jail sentence.** `bounty / iCrimeDaysInPrisonMod` days (divisor default
  100, Oblivion's; Skyrim.esm authors no `iCrimeDaysInPrisonMod`), capped at
  **seven days**: UESP *Skyrim:Crime* (`Crime.wiki:103`) "The maximum sentence
  is seven days ... You will serve the maximum sentence for any bounty 700 or
  higher." `CrimeModel::max_sentence_days` (#6757), `Some(7.0)` on Skyrim and
  `None` on Oblivion (uncapped); read by `SendPlayerToJail`'s `JailSentence`.
- **Jail, built.** `Faction.SendPlayerToJail` (#6569, #6573) sends the player
  to the faction's `JAIL` exterior marker, moves the held goods, each with its
  improvement quality and condition, into its `PLCN`
  container, raises the Story Manager's arrest event and starts a
  `JailSentence`; `serve_sentence` advances the clock (`crates/scripting/src/jail.rs`).
- **Not built.** Skyrim's guards (the `IsGuardFaction` arrest / kill AI and
  `GuardDialogueFaction` dialogue), the Papyrus `PayCrimeGold` native's engine
  side, bounty collectors, trespass warnings, and removing a bounty
  when the last witness dies.
