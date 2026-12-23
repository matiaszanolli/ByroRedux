//! Data-driven per-game character-rule profiles.
//!
//! The ESM parser has a broad `GameKind` for binary-layout compatibility;
//! FO3 and New Vegas deliberately
//! share one such kind. Character rules are narrower and differ between those
//! games, so the parser translates its header once into this profile and all
//! downstream character consumers read the same table.

use super::gmst::{finite_or, non_negative_or};
use super::{
    fallout3_ruleset_with_gmst, fallout4_ruleset_with_gmst, falloutnv_ruleset_with_gmst, skyrim_ruleset, CharacterRuleset, CrimeModel,
    SkillSet, SpellCastModel, StanceModel, VatsModel, ArmorModel, ArmorRatingModel, BlockModel, BowModel, FallModel,
};

/// A sourced FO3/FNV NPC Health curve (#5238): the record's `DATA` Base
/// Health plus two GMST-driven terms,
/// `base_health + endurance_multiplier·(END + offset) + level_multiplier·(L + level_anchor)`.
///
/// All three coefficients are engine settings, not invented constants: the
/// masters author `fAVDNPCHealthEnduranceMult` = `fAVDNPCHealthLevelMult` =
/// 5.0 (FormIDs 0xAE66A / 0xAE66B, both Fallout3.esm and FalloutNV.esm,
/// measured with `crates/plugin/examples/health_gmst_dump.rs`), and the exe
/// default table carries `fAVDNPCHealthEnduranceOffset` = −1.0 ( Fallout3.exe
/// packed default-GMST table, 0xcf8a9c; neither master authors an override;
/// GECK's settings list corroborates the setting's existence). The GECK
/// *Stats Tab — NPC* note ("Base Health: Health is calculated with Endurance
/// and level. This value is then added to that result") supplies the base
/// term, which each record authors per-NPC.
///
/// #5340 — the level term's −1 is **not** `fAVDNPCHealthEnduranceOffset`:
/// a `strings` sweep of both exes finds no level-offset setting at all
/// (the only NPC Health settings are the three above), and the authored
/// player-side `fAVDHealthEnduranceOffset` is 0.0 while the player
/// formula still anchors the level term at `(Level − 1)` — so the anchor
/// is an engine-hardcoded constant, mirroring the player formula, and no
/// GMST overlays it. Binding it to the Endurance offset was a plausible
/// decomposition, not a citation: a mod retuning
/// `fAVDNPCHealthEnduranceOffset` would have moved every NPC's Health
/// twice. On vanilla data the split is value-identical: with the offset
/// at −1 and the anchor at −1 the curve composes to the −10 constant
/// every sample shows, and the fit `base + 5·(END−1) + 5·(L−1)`
/// reproduces 15/15 fandom infobox `hp` values across both masters
/// (Easy Pete 65, Sunny Smiles 90, Ringo 120, Boone 230, Benny 205,
/// Veronica 235, Cass 210, Raul 280; Three Dog 25, Gob 35, Nova
/// 40, Moira 80, Lucas Simms 60, Charon 240, Clover 240) — pinned by
/// `fo3_fnv_npc_health_curve_reproduces_the_vanilla_samples`. The previous
/// "curve" here was the *player* formula with "sourced" in its doc, which
/// every actual source contradicts (the capture's own Health row said
/// "player formulas (NPCs derive separately)").
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct NpcHealthCurve {
    pub endurance_multiplier: f32,
    pub level_multiplier: f32,
    pub offset: f32,
    /// The level term's anchor — engine-hardcoded `−1.0` (the player
    /// formula's `(Level − 1)`), deliberately outside [`Self::with_gmst`]:
    /// no level-offset GMST exists in either exe (#5340).
    pub level_anchor: f32,
}

impl NpcHealthCurve {
    /// The derived Health value: the record's own Base Health plus the two
    /// GMST-driven terms. `base_health` is the `NPC_` `DATA` field (#5005),
    /// clamped non-negative by the caller — a non-positive Base Health is
    /// the authored starts-dead convention, and the corpse rule owns it.
    #[must_use]
    pub fn evaluate(self, base_health: f32, endurance: f32, level: f32) -> f32 {
        base_health
            + self.endurance_multiplier * (endurance + self.offset)
            + self.level_multiplier * (level + self.level_anchor)
    }

    /// Overlay authored GMST values on the engine-supplied fallback curve.
    /// Missing or non-finite settings retain the measured constants, keeping older masters
    /// and synthetic fixtures deterministic while allowing mods to retune
    /// the parsed curve — the same discipline as
    /// [`super::leveling::LevelingModel::with_gmst`]. The Endurance offset and
    /// both multipliers are authored. [`Self::level_anchor`] is an engine constant (#5340).
    #[must_use]
    pub fn with_gmst(self, gmst: impl Fn(&str) -> Option<f32>) -> Self {
        Self {
            endurance_multiplier: super::gmst::finite_or(
                &gmst,
                "fAVDNPCHealthEnduranceMult",
                self.endurance_multiplier,
            ),
            level_multiplier: super::gmst::finite_or(&gmst, "fAVDNPCHealthLevelMult", self.level_multiplier),
            offset: super::gmst::finite_or(&gmst, "fAVDNPCHealthEnduranceOffset", self.offset),
            level_anchor: self.level_anchor,
        }
    }
}

/// How an ESM-era NPC obtains its initial actor-value set.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum NpcStatModel {
    /// This profile has no wired NPC actor-value population path yet.
    None,
    /// FO3/FNV: class SPECIAL + governed skills + a sourced Health curve.
    ClassAutoCalc { health: NpcHealthCurve },
    /// Skyrim: race resource bases plus signed NPC offsets.
    RaceBaseOffsets,
    /// FO4+: stored `PRPS` actor values plus baked `DNAM` resources.
    Stored,
    /// FO3/FNV `CREA`: SPECIAL and Health authored in the record's own
    /// `DATA`, with no class and no auto-calc (#3390).
    ///
    /// A *creature* model, not a game model — it is reached through
    /// [`CharacterRulesProfile::creature_stat_model`], so consumers still
    /// branch on record kind rather than on game identity.
    CreatureData,
    /// Oblivion's stored or class-calculated NPC stats.
    OblivionNpc,
    /// Oblivion's creature-specific DATA and aggregate skill values.
    OblivionCreature,
}

impl NpcStatModel {
    /// The [`NpcHealthCurve`] when this model class-auto-calculates
    /// (`ClassAutoCalc`), for consumers and tests that need the curve off
    /// the model without matching the variant again.
    #[must_use]
    pub const fn health_curve(self) -> NpcHealthCurve {
        match self {
            Self::ClassAutoCalc { health } => health,
            _ => NpcHealthCurve {
                endurance_multiplier: 0.0,
                level_multiplier: 0.0,
                offset: 0.0,
                level_anchor: 0.0,
            },
        }
    }
}

/// What carrying more than the `CarryWeight` capacity does (#5921).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OverEncumberedRule {
    /// No over-encumbrance rule is wired for the game.
    None,
    /// Movement speed scales by `fMoveEncumEffect` (FO3 / FNV GECK).
    SpeedMult,
    /// The actor cannot sprint (Skyrim).
    NoSprint,
}

/// What a completed sleep in a bed gives back (#7833). Only the games whose own data says so carry a rule;
/// waiting never does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BedSleepRestore {
    /// No rule is sourced: the sleep only runs the clock.
    None,
    /// Health is restored in full and every crippled limb healed. Fallout 3's own loading screen says "Sleeping in any
    /// bed will fully restore your Health and heal any crippled body parts"; its help text says the same of limbs.
    Full,
    /// As [`Self::Full`] outside Hardcore Mode. New Vegas's help text names a bed as one way to heal a crippled limb
    /// and adds "In Hardcore Mode, you may only heal crippled limbs by using Doctor's Bags or by visiting a doctor";
    /// whether Hardcore sleep still restores Health is unsourced, so nothing is restored there.
    FullOutsideHardcore,
}

impl BedSleepRestore {
    /// Whether a completed bed sleep restores, `hardcore` being whether Hardcore Mode is on.
    #[must_use]
    pub const fn restores(self, hardcore: bool) -> bool {
        match self {
            Self::None => false,
            Self::Full => true,
            Self::FullOutsideHardcore => !hardcore,
        }
    }
}

/// Who may take a piece of furniture that carries an owner, when the actor finds it by searching (#6660): what
/// the sleeper's, the sandboxer's and the Find package's search may pick. A piece a package names outright is
/// taken whoever owns it (CS *Sleep Package*: the location "can be as specific as the third bed from the left"),
/// so that case never reaches this rule. What the game's own text says is the whole table; a game with no text is
/// [`Self::Open`] until one is found.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FurnitureOwnership {
    /// Nothing is sourced: owned furniture is open to every actor. Fallout 3 and New Vegas (the GECK *Sleep Package*,
    /// *Sandbox Package* and *Furniture* pages say nothing of ownership; the shipped beds carry owners all the same,
    /// see `docs/engine/npc-spawn-ai-packages.md`), Starfield and Fallout 76.
    Open,
    /// Oblivion. CS *Sleep Package*: an actor sleeps in "any bed in that location that is not owned by another NPC
    /// (unless they have a low responsibility) and is not occupied". Only a bed another *NPC* owns is refused: the
    /// page says nothing of a bed a faction owns, and nothing of a chair. `low_responsibility` is the Responsibility
    /// below which the actor takes it anyway: CS *Responsibility* "Settings below 30 means the actor will commit a
    /// crime".
    BedsOfOtherNpcs { low_responsibility: u8 },
    /// Skyrim and Fallout 4. CK *Find*: the procedure "will skip any owned furniture that the actor does not own";
    /// CK *Sandbox*: an actor "will only use idle markers and furniture if they are not owned, or if they are owned
    /// by the NPC or its faction". Any piece, bed or chair, whose owner is neither the actor's own base nor a
    /// faction it holds is refused.
    HeldOnly,
}

impl FurnitureOwnership {
    /// Whether an actor that does not hold a piece's owner is refused it. `bed` is whether the actor means to sleep in
    /// it; `owner_is_faction` whether the owner is a faction rather than an actor base; `responsibility` the actor's
    /// own, where the game has one.
    #[must_use]
    pub fn refuses(self, bed: bool, owner_is_faction: bool, responsibility: Option<f32>) -> bool {
        match self {
            Self::Open => false,
            Self::HeldOnly => true,
            Self::BedsOfOtherNpcs { low_responsibility } => {
                bed && !owner_is_faction && !responsibility.is_some_and(|r| r < f32::from(low_responsibility))
            }
        }
    }
}

/// The perk entry-point numbering a game's `PERK` records author (#5921):
/// which entry-point index is which hook, and which function ids exist.
/// The value-math decode is wired for these two; every other game's
/// entries are not composed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum PerkEntryPointDialect {
    #[default]
    None,
    /// FO3 / FNV (`wbDefinitionsFO3.pas`, FNV identical for these hooks).
    Fallout3NV,
    /// Skyrim (`wbDefinitionsTES5.pas`).
    Skyrim,
    /// Fallout 4 (`wbDefinitionsFO4.pas`, `wbEntryPointsEnum` 0-157; PERK-DIA-001).
    Fallout4,
}

impl PerkEntryPointDialect {
    /// Whether the value function `function` (the `DATA` byte) is value math in this dialect: Set 1, Add 2,
    /// Multiply 3, Add Range 4, Add AV Mult 5, Absolute 6 and Negative Absolute 7 everywhere a dialect exists
    /// (the GECK / CK *Perk Entry Point* function tables), and Set to AV Mult 12, Multiply AV Mult 13 and
    /// Multiply 1 + AV Mult 14 on top in Skyrim and Fallout 4 (the function enums of `wbDefinitionsTES5.pas` and
    /// `wbDefinitionsFO4.pas`, identical; FO3 / FNV's table ends at 9). PERK-DIA-003: the set is a property of
    /// the dialect, not a game test at the decode site.
    pub const fn has_value_function(self, function: u8) -> bool {
        match self {
            Self::None => false,
            Self::Fallout3NV => matches!(function, 1..=7),
            Self::Skyrim | Self::Fallout4 => matches!(function, 1..=7 | 12..=14),
        }
    }

    /// Whether an entry's actor-value operand (Add / Set / Multiply AV Mult) is an `AVIF` FormID rather than the
    /// game's actor-value index. Fallout 4's `EPFT` 8 ("AVIF") and `wbActorValue` carry the record; FO3 / FNV and
    /// Skyrim carry the index their `ActorValue` enum numbers (the vanilla Fallout 4 census reads `avif: 2122` =
    /// `0x84A`, a record, where Skyrim's reads 6 for One-Handed).
    pub const fn actor_value_is_form_id(self) -> bool {
        matches!(self, Self::Fallout4)
    }

    /// Whether entries compose from the highest priority number down (PERK-DIA-004). FO3 / FNV and Skyrim
    /// compose ascending: the Skyrim CK says a higher number "takes precedence", i.e. applies last. The Fallout 4
    /// CK says the opposite ("a perk entry with a lower numbered priority will take precedence"), so its
    /// entries compose descending and the lowest number applies last. This is the CK text applied under the
    /// PRD's §10 Q2; no in-game count of an FO4 hook carrying a Set Value entry beside entries at other
    /// priorities has confirmed it (the census finds such hooks: 4, 11, 35, 36, 58).
    pub const fn composes_descending_priority(self) -> bool {
        matches!(self, Self::Fallout4)
    }
}

/// A game's barter price model (#5921, #7550): which rules price a trade, with the executable defaults
/// the masters' GMSTs override. A consumer takes its price path from this, never from the game.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum BarterModel {
    /// Skyrim and Fallout 4: one price factor over the skill, with merchant factions.
    PriceFactor(PriceFactorBarter),
    /// Fallout 3 and New Vegas: separate buy and sell lines over the skill, values scaled by item
    /// condition, and stock named by the vendor reference's `XMRC`.
    SkillLines(SkillLineBarter),
}

/// The Skyrim / Fallout 4 price factor's defaults, by setting name.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PriceFactorBarter {
    /// The AVIF editor id prices scale with.
    pub skill: &'static str,
    /// The skill value that reaches `barter_min`.
    pub skill_scale: f32,
    /// The skill value past which skill stops mattering.
    pub skill_cap: Option<f32>,
    /// `fBarterMax` / `fBarterMin` defaults.
    pub barter_max: f32,
    pub barter_min: f32,
    /// The setting naming the purchase floor, and its default.
    pub buy_floor_setting: &'static str,
    pub buy_floor: f32,
    /// `fBarterSellMax` default.
    pub sell_ceiling: f32,
    /// The least a purchase costs.
    pub minimum_price: u32,
    /// The (buy, sell) price perk entry points, where the game's perk
    /// entries are decoded.
    pub perk_hooks: Option<(u8, u8)>,
}

/// The Fallout 3 / New Vegas price lines' defaults.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SkillLineBarter {
    /// The AVIF editor id prices scale with, over 0..=100.
    pub skill: &'static str,
    /// `fBarterBuyBase` / `fBarterBuyMult`.
    pub buy_base: f32,
    pub buy_mult: f32,
    /// `fBarterSellBase` / `fBarterSellMult`.
    pub sell_base: f32,
    pub sell_mult: f32,
    /// `fItemConditionValueBase` / `Mult` / `Exp`: an item's value at a condition.
    pub condition_base: f32,
    pub condition_mult: f32,
    pub condition_exponent: f32,
}

impl SkillLineBarter {
    /// Fallout 3 and New Vegas price alike.
    pub const FALLOUT: Self = Self {
        skill: "Barter",
        buy_base: 1.55,
        buy_mult: -0.45,
        sell_base: 0.45,
        sell_mult: 0.45,
        condition_base: 0.0,
        condition_mult: 0.0316,
        condition_exponent: 1.5,
    };
}

impl BarterModel {
    /// The AVIF editor id prices scale with.
    #[must_use]
    pub const fn skill(self) -> &'static str {
        match self {
            Self::PriceFactor(model) => model.skill,
            Self::SkillLines(model) => model.skill,
        }
    }

    /// The row with the load order's game settings over its defaults. A non-finite setting is ignored,
    /// and so is a negative one where only the price lines' slopes and offsets may be negative.
    #[must_use]
    pub fn with_gmst(self, gmst: impl Fn(&str) -> Option<f32>) -> Self {
        match self {
            Self::PriceFactor(model) => Self::PriceFactor(PriceFactorBarter {
                barter_max: non_negative_or(&gmst, "fBarterMax", model.barter_max),
                barter_min: non_negative_or(&gmst, "fBarterMin", model.barter_min),
                buy_floor: non_negative_or(&gmst, model.buy_floor_setting, model.buy_floor),
                sell_ceiling: non_negative_or(&gmst, "fBarterSellMax", model.sell_ceiling),
                ..model
            }),
            Self::SkillLines(model) => Self::SkillLines(SkillLineBarter {
                buy_base: finite_or(&gmst, "fBarterBuyBase", model.buy_base),
                buy_mult: finite_or(&gmst, "fBarterBuyMult", model.buy_mult),
                sell_base: finite_or(&gmst, "fBarterSellBase", model.sell_base),
                sell_mult: finite_or(&gmst, "fBarterSellMult", model.sell_mult),
                condition_base: finite_or(&gmst, "fItemConditionValueBase", model.condition_base),
                condition_mult: non_negative_or(&gmst, "fItemConditionValueMult", model.condition_mult),
                condition_exponent: non_negative_or(&gmst, "fItemConditionValueExp", model.condition_exponent),
                ..model
            }),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum RulesetBuilder {
    /// No runtime ruleset has been captured for this profile.
    None,
    Oblivion,
    Fallout3,
    FalloutNewVegas,
    Fallout4,
    Skyrim,
}

/// One canonical character-policy row selected at the parser boundary.
///
/// This is deliberately data: consumers do not branch on game identity. A
/// profile owns the skill roster, NPC population model, Health coefficients,
/// the body-condition seeding base, and the matching runtime ruleset builder
/// as one coherent unit.
///
/// **Documented exception (#4448)** — the profile doubles as the codebase's
/// only FO3-vs-FNV discriminator (both share the broad
/// `GameKind::Fallout3NV`), and two non-character consumers rely on that
/// duty: `attach.rs::obscript_dialect_for` (script dialect) and
/// `consumables.rs`'s CTDA fn-586 whitelist. The data they branch on is not
/// character-ruleset data, so restructuring this type is a
/// scripting/consumables-visible change — the two consumers are pinned by
/// tests (`obscript_dialect_follows_the_profile_not_the_game_kind`,
/// `fn586_condition_gate_is_profile_scoped_not_game_scoped`) so such a
/// restructure fails loudly instead of drifting silently. Prefer adding a
/// policy row of the consumer's own before adding a third such consumer.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CharacterRulesProfile {
    name: &'static str,
    skills: SkillSet,
    npc_stats: NpcStatModel,
    /// How a `CREA`-family actor obtains its stats, when the game has such
    /// a record class at all. Split from [`Self::npc_stats`] because the
    /// two are genuinely different models within one game: an FO3/FNV
    /// `NPC_` auto-calculates from its CLAS, while a `CREA` reads its own
    /// `DATA` and references no class whatsoever (#3390).
    creature_stats: NpcStatModel,
    /// Base value the game's body-condition actor values are seeded at on
    /// every populated actor, when the game has such a value set at all.
    /// FO3/FNV seed the seven GECK limb-condition AVs at 100 ("GECK Stats
    /// List" — the AV names live in `consumables::BODY_CONDITION_VALUES`);
    /// every other family authors none, so the field is `None` there and
    /// the seeding no-ops. #4447 — this is profile data, not a
    /// consumer-side `game ==` branch.
    body_condition_base: Option<f32>,
    /// #4679 (CHAR-2026-09-21-D1-02) — the game's vital-pool roster as
    /// `(console label, AVIF editor id)` pairs, in draw order. Profile
    /// data, not a consumer-side `GameKind` match (same move #4447 made
    /// for `body_condition_base`): a future family divergence or new game
    /// is a profile-row edit. The editor ids resolve through
    /// `EsmIndex::actor_value_form_id` — a pool the game does not author
    /// drops out per candidate rather than erroring (Oblivion's resolve
    /// through the engine-supplied roster, #7010).
    vital_pools: &'static [(&'static str, &'static str)],
    /// The radiation gauge as `(HUD label, AVIF editor id)`: an accumulating
    /// value drawn against the master's highest radiation sickness stage
    /// (`RADS` threshold), not a depleting pool. FO3 / FNV meter the
    /// player's `RadiationRads` (GECK *Actor Value Codes* 54; *GetRadiationLevel*:
    /// "the current radiation value of an actor use GetAV radiationrads").
    /// `None` on games with no rad meter.
    radiation_gauge: Option<(&'static str, &'static str)>,
    ruleset: RulesetBuilder,
    /// #5921 — what over-encumbrance does.
    over_encumbered: OverEncumberedRule,
    /// #5921 — whether the kill-experience consumer is wired, i.e. a sourced
    /// kill-XP formula exists. The GECK documents FO3 / FNV kill rewards;
    /// Skyrim.esm authors the same `iXPLevelKill*` names but levels by skill
    /// use and awards none. `false` also covers a game that *does* award kill
    /// XP whose formula is uncaptured (FO4: `charal-fo4-ruleset.md`).
    kill_experience: bool,
    /// #7833 — what a completed bed sleep restores, where the game's own data says so.
    bed_sleep_restore: BedSleepRestore,
    /// #6660 — which owned furniture an actor's own search may take, where the game's own text says so.
    furniture_ownership: FurnitureOwnership,
    /// #5921 — the engine's `fEssentialDeathTime` default (seconds an
    /// essential actor stays down), read from each executable's setting
    /// table; `None` where the executable carries no such setting. That is
    /// not "the game has no bleedout recovery" (#6259): Starfield drops the
    /// setting but authors recovery data instead (RACE `DAT2` / `NPC_`
    /// `ONA2` bleedout times, `fEssentialHostileDeathTimeMult`,
    /// `OnRecoverFromBleedout`), and how those combine is unsourced — so a
    /// `None` game keeps its downed essentials down until scripted.
    essential_death_time_secs: Option<f32>,
    /// LMC-SET-002 — the default of `fCombatDistance`, the melee reach a weapon's authored `Reach` multiplies
    /// (`fCombatDistance * NPCScale * Reach`: GECK wiki *Weapons*, UESP *Skyrim Mod:Mod File Format/WEAP*), which the load
    /// order's GMST replaces. Fallout 3 and New Vegas 128 (GECK wiki *FCombatDistance*; geckwiki *Complete List of
    /// GameSettings*, FNV); Skyrim, Fallout 4 and Fallout 76 141, which their masters author (CK wiki *Settings*).
    /// Oblivion's master authors none and no source gives the executable's default: 180, the engine's value before
    /// this row, is kept (**Phase 0: verify**). `None` where the setting is not this reach: Starfield authors 2.0, so the
    /// engine's own reach applies there.
    combat_distance: Option<f32>,
    /// #5921 — the barter price model, where one is sourced.
    barter: Option<BarterModel>,
    /// #5921 — the perk entry-point numbering.
    perk_entry_points: PerkEntryPointDialect,
    /// #6619 — a scripted `AddPerk` on a perk the actor already holds raises
    /// its rank by one, up to `PERK` Num Ranks. `true` only where a source
    /// says so: FO3/FNV (GECK *AddPerk*: "Increments the rank of the specified
    /// perk") and FO4 (FO4 CK *Perk*: "Each time a perk is added to an Actor
    /// the perk's rank will increase"). Skyrim is the open question: CK
    /// *AddPerk - Actor* says nothing about ranks and CK *Perk* marks Num
    /// Ranks "Not applicable" and entry Rank "Not used", so it keeps the rank
    /// until a primary source settles it (`docs/prd/perk-entry-points.md`,
    /// PERK-BODY-001 and PERK-GATE-004). Oblivion has no perks; FO76 and
    /// Starfield have no source.
    add_perk_raises_rank: bool,
    /// #6227 — level-cap raises the executable applies, not a master: each
    /// `(master stem, levels)` adds its levels to the cap (after the
    /// `iMaxCharacterLevel` overlay) when a plugin of that stem is loaded.
    level_cap_raises: &'static [(&'static str, u16)],
    /// What a crime costs the criminal, where one is sourced and wired.
    crime: Option<CrimeModel>,
    /// #6423 — the VATS tuning model (`fVATS*` / `fActionPoints*` defaults
    /// and the FO3-vs-FNV restore-rate dialect), where one is sourced and
    /// wired. A row of its own, so `build_vats_model` never branches on the
    /// game or compares whole profiles.
    vats: Option<VatsModel>,
    /// #6567 — the armor-rating model (`fArmor*` / `fMaxArmorRating` defaults),
    /// where one is sourced and wired (Skyrim). A row of its own so the consumer
    /// (`byroredux/src/armor.rs`) never tests the game: it reads the installed
    /// `ArmorModel` resource, which exists only where this row does.
    armor: Option<ArmorModel>,
    /// Player-spellcasting PRD (PSC-CST-008) — the spell-cast rules (effect cost, mastery tier, school, Fatigue),
    /// where a player cast action is sourced and built (Oblivion). A row of its own so the cast code never tests
    /// the game: it reads the installed `SpellCastModel` resource, which exists only where this row does.
    spell_cast: Option<SpellCastModel>,
    /// Player-archery PRD (BOW-MOD-001) — the bow's rules (draw, speed, range, tilt, default trajectory), where a
    /// player bow shot is sourced and built (Oblivion and Skyrim). A row of its own so the shot code never tests the
    /// game: it reads the installed `BowModel` resource, which exists only where this row does.
    bow: Option<BowModel>,
    /// #7054 — the block rules (what a shield, a weapon or bare hands stops), where Block is a modelled defense
    /// A row of its own so the damage path reads the installed model.
    block: Option<BlockModel>,
    /// #7056 — the fall-damage rules (`fJumpFall*`), where a fall hurts the player (Oblivion). A row of its own so the
    /// controller never tests the game: it reads the installed `FallModel`.
    fall: Option<FallModel>,
    /// Oblivion's armor rating and Resist Normal Weapons (the share of a weapon hit that gets through), where modelled. A row
    /// of its own, beside Skyrim's `armor`: the damage path reads the installed `ArmorRatingModel` and never tests the game.
    armor_rating: Option<ArmorRatingModel>,
    /// M65 (SNK-STN-005) — where the speed in the sneak stance comes from.
    /// Every game has the stance (PRD Q2); a row without a source is
    /// [`StanceModel::NONE`], which leaves the speed unscaled.
    stance: StanceModel,
    /// M65 (SNK-DET-002) — which detection formula the tick runs: FO3 / FNV
    /// (Wave 1), Oblivion and Skyrim (Wave 2), Fallout 4 (#6996) and Starfield
    /// (#7046), the last two transcribed from their executables
    /// (`docs/engine/sneak-detection.md`). Fallout 76 and the unsupported
    /// profile answer from the sight test (`StealthKind::SightOnly`).
    stealth: crate::stealth::StealthKind,
    /// M65 (SNK-HUD-002, -005) — the detection indicator's table, its drawing
    /// and Starfield's skill gate (`crate::stealth::indicator`). Fallout 76 has
    /// no source and shows none.
    indicator: crate::stealth::IndicatorModel,
}

/// Skyrim's *Mod Buy Prices* / *Mod Sell Prices* entry points
/// (`wbEntryPointsEnum`, xEdit `wbDefinitionsTES5`).
const SKYRIM_MOD_BUY_PRICES: u8 = 8;
const SKYRIM_MOD_SELL_PRICES: u8 = 60;

impl CharacterRulesProfile {
    pub const NONE: Self = Self {
        name: "unsupported",
        skills: SkillSet::NONE,
        npc_stats: NpcStatModel::None,
        creature_stats: NpcStatModel::None,
        body_condition_base: None,
        vital_pools: &[],
        radiation_gauge: None,
        ruleset: RulesetBuilder::None,
        over_encumbered: OverEncumberedRule::None,
        kill_experience: false,
        bed_sleep_restore: BedSleepRestore::None,
        furniture_ownership: FurnitureOwnership::Open,
        essential_death_time_secs: None,
        combat_distance: None,
        barter: None,
        perk_entry_points: PerkEntryPointDialect::None,
        add_perk_raises_rank: false,
        level_cap_raises: &[],
        crime: None,
        vats: None,
        armor: None,
        spell_cast: None,
        bow: None,
        block: None,
        fall: None,
        armor_rating: None,
        stance: StanceModel::NONE,
        stealth: crate::stealth::StealthKind::SightOnly,
        indicator: crate::stealth::IndicatorModel::NONE,
    };

    pub const OBLIVION: Self = Self {
        name: "Oblivion",
        skills: SkillSet::OBLIVION,
        npc_stats: NpcStatModel::OblivionNpc,
        creature_stats: NpcStatModel::OblivionCreature,
        body_condition_base: None,
        // The loader supplies Oblivion's executable-defined actor values.
        vital_pools: &[("Health", "Health"), ("Magicka", "Magicka"), ("Fatigue", "Fatigue")],
        radiation_gauge: None,
        ruleset: RulesetBuilder::Oblivion,
        over_encumbered: OverEncumberedRule::None,
        kill_experience: false,
        bed_sleep_restore: BedSleepRestore::None,
        furniture_ownership: FurnitureOwnership::BedsOfOtherNpcs { low_responsibility: 30 },
        // Oblivion.exe loads it as a constant beside the name.
        essential_death_time_secs: Some(10.0),
        combat_distance: Some(180.0),
        barter: None,
        perk_entry_points: PerkEntryPointDialect::None,
        add_perk_raises_rank: false,
        level_cap_raises: &[],
        crime: Some(CrimeModel::OBLIVION),
        vats: None,
        armor: None,
        spell_cast: Some(SpellCastModel::OBLIVION),
        bow: Some(BowModel::OBLIVION),
        block: Some(BlockModel::OBLIVION),
        fall: Some(FallModel::OBLIVION),
        armor_rating: Some(ArmorRatingModel::OBLIVION),
        stance: StanceModel::OBLIVION,
        stealth: crate::stealth::StealthKind::Oblivion,
        indicator: crate::stealth::IndicatorModel::OBLIVION,
    };

    pub const FALLOUT3: Self = Self {
        name: "Fallout 3",
        skills: SkillSet::FALLOUT3,
        // #5238 — the authored NPC pair (fAVDNPCHealth{Endurance,Level}Mult =
        // 5.0/5.0) plus the exe-default fAVDNPCHealthEnduranceOffset = −1.0;
        // see NpcHealthCurve for the full sourcing. The old row here was the
        // player curve (bias 90 = 100 − the level mult), which no source
        // applies to NPCs.
        npc_stats: NpcStatModel::ClassAutoCalc {
            health: NpcHealthCurve {
                endurance_multiplier: 5.0,
                level_multiplier: 5.0,
                offset: -1.0,
                level_anchor: -1.0,
            },
        },
        creature_stats: NpcStatModel::CreatureData,
        body_condition_base: Some(100.0),
        vital_pools: &[("HP", "Health"), ("AP", "ActionPoints")],
        radiation_gauge: Some(("RAD", "RadiationRads")),
        ruleset: RulesetBuilder::Fallout3,
        over_encumbered: OverEncumberedRule::SpeedMult,
        kill_experience: true,
        bed_sleep_restore: BedSleepRestore::Full,
        furniture_ownership: FurnitureOwnership::Open,
        // Fallout3.exe's setting table; the GECK says 10 s.
        essential_death_time_secs: Some(10.0),
        combat_distance: Some(128.0),
        barter: Some(BarterModel::SkillLines(SkillLineBarter::FALLOUT)),
        perk_entry_points: PerkEntryPointDialect::Fallout3NV,
        add_perk_raises_rank: true,
        level_cap_raises: &[],
        crime: None,
        vats: Some(VatsModel::FALLOUT3),
        armor: None,
        spell_cast: None,
        bow: None,
        block: None,
        fall: None,
        armor_rating: None,
        stance: StanceModel::FALLOUT,
        stealth: crate::stealth::StealthKind::Fallout3,
        indicator: crate::stealth::IndicatorModel::FALLOUT,
    };

    pub const FALLOUT_NEW_VEGAS: Self = Self {
        name: "Fallout: New Vegas",
        skills: SkillSet::FALLOUT_NV,
        // #5238 — same sourced NPC pair as FO3; the two masters author the
        // identical fAVDNPCHealth{Endurance,Level}Mult = 5.0/5.0 (their
        // *player* level mults differ: 10 vs 5).
        npc_stats: NpcStatModel::ClassAutoCalc {
            health: NpcHealthCurve {
                endurance_multiplier: 5.0,
                level_multiplier: 5.0,
                offset: -1.0,
                level_anchor: -1.0,
            },
        },
        creature_stats: NpcStatModel::CreatureData,
        body_condition_base: Some(100.0),
        vital_pools: &[("HP", "Health"), ("AP", "ActionPoints")],
        radiation_gauge: Some(("RAD", "RadiationRads")),
        ruleset: RulesetBuilder::FalloutNewVegas,
        over_encumbered: OverEncumberedRule::SpeedMult,
        kill_experience: true,
        bed_sleep_restore: BedSleepRestore::FullOutsideHardcore,
        furniture_ownership: FurnitureOwnership::Open,
        // FalloutNV.exe is encrypted on disk; New Vegas runs the Fallout 3
        // engine and the GECK page documents both.
        essential_death_time_secs: Some(10.0),
        combat_distance: Some(128.0),
        barter: Some(BarterModel::SkillLines(SkillLineBarter::FALLOUT)),
        perk_entry_points: PerkEntryPointDialect::Fallout3NV,
        add_perk_raises_rank: true,
        // #6227 — each story add-on raises the cap by 5 (Fallout wiki *Level*:
        // "each of the four add-ons raises the level cap by 5 levels"; Dead
        // Money's / Honest Hearts' load MESGs: "Your level cap has been
        // raised by 5"). No master authors it: `iMaxCharacterLevel` is in
        // FalloutNV.esm alone. FalloutNV.exe carries exactly these four
        // stems as a string table beside its master-file loading strings.
        level_cap_raises: &[("DeadMoney", 5), ("HonestHearts", 5), ("OldWorldBlues", 5), ("LonesomeRoad", 5)],
        crime: None,
        vats: Some(VatsModel::FALLOUT_NV),
        armor: None,
        spell_cast: None,
        bow: None,
        block: None,
        fall: None,
        armor_rating: None,
        stance: StanceModel::FALLOUT,
        stealth: crate::stealth::StealthKind::FalloutNv,
        indicator: crate::stealth::IndicatorModel::FALLOUT,
    };

    pub const SKYRIM: Self = Self {
        name: "Skyrim",
        skills: SkillSet::SKYRIM,
        // `RaceBaseOffsets` seeds the pools from race base + signed ACBS offset;
        // for an auto-calc NPC `derive_skyrim_actor_values` adds the class/level
        // term (#5914: `10·(level−1)` points spread over Health/Magicka/Stamina by
        // the class weights, plus `5·(level−1)` Health).
        npc_stats: NpcStatModel::RaceBaseOffsets,
        creature_stats: NpcStatModel::None,
        // #3170 / #3848 — Skyrim was the first family wired to
        // `LevelingModel::with_gmst` (`SkillXp`); the Fallout `XpCurve` arm
        // followed in #5915; Oblivion uses its skill-use model.
        body_condition_base: None,
        vital_pools: &[("Health", "Health"), ("Magicka", "Magicka"), ("Stamina", "Stamina")],
        radiation_gauge: None,
        ruleset: RulesetBuilder::Skyrim,
        over_encumbered: OverEncumberedRule::NoSprint,
        kill_experience: false,
        bed_sleep_restore: BedSleepRestore::None,
        furniture_ownership: FurnitureOwnership::Open /* TEMP_AB */,
        // SkyrimSE.exe's setting table.
        essential_death_time_secs: Some(30.0),
        combat_distance: Some(141.0),
        barter: Some(BarterModel::PriceFactor(PriceFactorBarter {
            skill: "Speechcraft",
            skill_scale: 100.0,
            // "skill levels over 100 have no effect".
            skill_cap: Some(100.0),
            // SkyrimSE.exe setting table (`fBarterMax` / `fBarterMin`), the
            // no-overlay fallback — Skyrim.esm authors 3.3 / 2.0 (#6442).
            barter_max: 2.4,
            barter_min: 1.4,
            buy_floor_setting: "fBarterBuyMin",
            buy_floor: 1.05,
            sell_ceiling: 0.95,
            minimum_price: 1,
            perk_hooks: Some((SKYRIM_MOD_BUY_PRICES, SKYRIM_MOD_SELL_PRICES)),
        })),
        perk_entry_points: PerkEntryPointDialect::Skyrim,
        add_perk_raises_rank: false,
        level_cap_raises: &[],
        crime: Some(CrimeModel::SKYRIM),
        vats: None,
        armor: Some(ArmorModel::SKYRIM),
        spell_cast: None,
        bow: Some(BowModel::SKYRIM),
        block: Some(BlockModel::SKYRIM),
        fall: None,
        armor_rating: None,
        stance: StanceModel::SKYRIM,
        stealth: crate::stealth::StealthKind::Skyrim,
        indicator: crate::stealth::IndicatorModel::SKYRIM,
    };

    pub const FALLOUT4: Self = Self {
        name: "Fallout 4",
        skills: SkillSet::NONE,
        npc_stats: NpcStatModel::Stored,
        creature_stats: NpcStatModel::None,
        body_condition_base: None,
        vital_pools: &[("HP", "Health"), ("AP", "ActionPoints")],
        // FO4 / FO76 radiation lowers max HP instead of filling a meter.
        radiation_gauge: None,
        ruleset: RulesetBuilder::Fallout4,
        // No sourced FO4 over-encumbrance effect or kill-XP formula is wired:
        // both rules are uncaptured (`charal-fo4-ruleset.md`, "Bleedout,
        // encumbrance, kill XP, barter defaults"), not absent from the game.
        over_encumbered: OverEncumberedRule::None,
        kill_experience: false,
        bed_sleep_restore: BedSleepRestore::None,
        furniture_ownership: FurnitureOwnership::HeldOnly,
        // Fallout4.exe's setting table.
        essential_death_time_secs: Some(30.0),
        combat_distance: Some(141.0),
        barter: Some(BarterModel::PriceFactor(PriceFactorBarter {
            skill: "Charisma",
            skill_scale: 10.0,
            skill_cap: None,
            // Fallout4.exe setting table (`fBarterMax` / `fBarterMin`), the
            // no-overlay fallback — Fallout4.esm authors 3.5 / 2.0 (#6442).
            barter_max: 2.5,
            barter_min: 1.5,
            buy_floor_setting: "fBarterBuyMax",
            buy_floor: 1.05,
            sell_ceiling: 0.95,
            // FO4's `wbEntryPointsEnum` carries Mod Buy Prices (8) and Mod Sell Prices (60) like Skyrim's;
            // barter does not compose them for FO4 yet.
            minimum_price: 0,
            perk_hooks: None,
        })),
        perk_entry_points: PerkEntryPointDialect::Fallout4,
        add_perk_raises_rank: true,
        level_cap_raises: &[],
        crime: None,
        vats: None,
        armor: None,
        spell_cast: None,
        bow: None,
        block: None,
        fall: None,
        armor_rating: None,
        stance: StanceModel::FALLOUT4,
        // `Fallout4.exe`'s detection (#6996).
        stealth: crate::stealth::StealthKind::Fallout4,
        indicator: crate::stealth::IndicatorModel::FALLOUT4,
    };

    pub const FALLOUT76: Self = Self {
        name: "Fallout 76",
        skills: SkillSet::NONE,
        // #4453 — blocked, not forgotten: no capture line says FO76's
        // NPC_ records carry FO4's `Stored` PRPS/DNAM wire layout (FO76's
        // record formats restructure FO4's; the FO76 capture's NPC-stat
        // storage row reads "not researched"). Reading `Stored` here let
        // a FO76 master route NPCs through `derive_stored_actor_values`
        // on a presumption inherited from FO4's sourced row. `None` until
        // a source lands (xEdit wbDefinitionsFO76.pas NPC_ properties
        // layout).
        npc_stats: NpcStatModel::None,
        creature_stats: NpcStatModel::None,
        body_condition_base: None,
        vital_pools: &[("HP", "Health"), ("AP", "ActionPoints")],
        // FO4 / FO76 radiation lowers max HP instead of filling a meter.
        radiation_gauge: None,
        ruleset: RulesetBuilder::None,
        over_encumbered: OverEncumberedRule::None,
        kill_experience: false,
        bed_sleep_restore: BedSleepRestore::None,
        furniture_ownership: FurnitureOwnership::Open,
        // No executable capture for FO76.
        essential_death_time_secs: None,
        combat_distance: Some(141.0),
        barter: None,
        perk_entry_points: PerkEntryPointDialect::None,
        add_perk_raises_rank: false,
        level_cap_raises: &[],
        crime: None,
        vats: None,
        armor: None,
        spell_cast: None,
        bow: None,
        block: None,
        fall: None,
        armor_rating: None,
        stance: StanceModel::NONE,
        stealth: crate::stealth::StealthKind::SightOnly,
        indicator: crate::stealth::IndicatorModel::NONE,
    };

    pub const STARFIELD: Self = Self {
        name: "Starfield",
        skills: SkillSet::NONE,
        // #4453 — same shape as FO76 above: the Starfield capture makes no
        // NPC-stat-storage claim at all, and Starfield's record formats
        // diverge from FO4's further than FO76's do. `None` until an
        // authoritative source for the NPC_ stat layout lands.
        npc_stats: NpcStatModel::None,
        creature_stats: NpcStatModel::None,
        body_condition_base: None,
        // #5044 — `Oxygen`, not `O2`: the AVIF EDID scan of `Starfield.esm`
        // (1,107 records, see `charal-starfield-ruleset.md`) gives
        // `Health` = 0x2D4 and `Oxygen` = 0x2D5 and no `O2` EDID at all —
        // the old row resolved nothing, so the O2 bar would have silently
        // dropped out of every candidate (`actor_value_form_id` drops
        // unknown editor ids rather than erroring).
        vital_pools: &[("HP", "Health"), ("O2", "Oxygen")],
        radiation_gauge: None,
        ruleset: RulesetBuilder::None,
        over_encumbered: OverEncumberedRule::None,
        kill_experience: false,
        bed_sleep_restore: BedSleepRestore::None,
        furniture_ownership: FurnitureOwnership::Open,
        // Starfield's executable carries no `fEssentialDeathTime`; its
        // recovery is data-driven (RACE `DAT2` / NPC `ONA2` bleedout data).
        // With no row here, bleedout takes the actor's authored time, an
        // engine choice (#6259, `byroredux_scripting::bleedout`).
        essential_death_time_secs: None,
        combat_distance: None,
        barter: None,
        perk_entry_points: PerkEntryPointDialect::None,
        add_perk_raises_rank: false,
        level_cap_raises: &[],
        crime: None,
        vats: None,
        armor: None,
        spell_cast: None,
        bow: None,
        block: None,
        fall: None,
        armor_rating: None,
        stance: StanceModel::NONE,
        stealth: crate::stealth::StealthKind::Starfield,
        indicator: crate::stealth::IndicatorModel::STARFIELD,
    };

    #[must_use]
    pub const fn name(self) -> &'static str {
        self.name
    }

    /// #4679 — the vital-pool roster: `(console label, AVIF editor id)`
    /// pairs in draw order. Empty for profiles with no pool model.
    #[must_use]
    pub const fn vital_pools(self) -> &'static [(&'static str, &'static str)] {
        self.vital_pools
    }

    /// See the field doc: `(HUD label, AVIF editor id)` of the rad meter.
    #[must_use]
    pub const fn radiation_gauge(self) -> Option<(&'static str, &'static str)> {
        self.radiation_gauge
    }

    #[must_use]
    pub const fn skills(self) -> SkillSet {
        self.skills
    }

    #[must_use]
    pub const fn npc_stat_model(self) -> NpcStatModel {
        self.npc_stats
    }

    /// How a `CREA`-family actor obtains its stats under this profile.
    ///
    /// [`NpcStatModel::None`] on every game that has no separate creature
    /// record class (Skyrim onward folded creatures into `NPC_`). FO3/FNV read
    /// `CREA` `DATA` through [`NpcStatModel::CreatureData`]; Oblivion's
    /// different `CREA` `DATA` through [`NpcStatModel::OblivionCreature`]
    /// (#7010, `oblivion_population`).
    #[must_use]
    pub const fn creature_stat_model(self) -> NpcStatModel {
        self.creature_stats
    }

    /// Base value body-condition actor values are seeded at on every
    /// populated actor (FO3/FNV: 100, per the GECK Stats List), or `None`
    /// on families that author no such value set — in which case the
    /// seeding no-ops entirely.
    #[must_use]
    pub const fn body_condition_base(self) -> Option<f32> {
        self.body_condition_base
    }

    /// #5921 — what over-encumbrance does under this profile.
    #[must_use]
    pub const fn over_encumbered(self) -> OverEncumberedRule {
        self.over_encumbered
    }

    /// #5921 — whether the kill-experience consumer is wired (see the field doc).
    #[must_use]
    pub const fn awards_kill_experience(self) -> bool {
        self.kill_experience
    }

    /// #7833 — what a completed bed sleep restores (see [`BedSleepRestore`]).
    #[must_use]
    pub const fn bed_sleep_restore(self) -> BedSleepRestore {
        self.bed_sleep_restore
    }

    /// #6660 — which owned furniture an actor's search may take (see [`FurnitureOwnership`]).
    #[must_use]
    pub const fn furniture_ownership(self) -> FurnitureOwnership {
        self.furniture_ownership
    }

    /// #5921 — the engine's `fEssentialDeathTime` default, `None` where the
    /// executable carries no such setting. Not "no bleedout recovery": see the
    /// field doc (#6259, Starfield authors its recovery data instead).
    #[must_use]
    pub const fn essential_death_time_secs(self) -> Option<f32> {
        self.essential_death_time_secs
    }

    /// LMC-SET-002 — the default of `fCombatDistance`, the melee reach baseline; `None` where the setting means
    /// something else (see the field doc).
    #[must_use]
    pub const fn combat_distance(self) -> Option<f32> {
        self.combat_distance
    }

    /// #5921 — the barter price model, `None` where none is sourced.
    #[must_use]
    pub const fn barter(self) -> Option<BarterModel> {
        self.barter
    }

    /// What a crime costs the criminal, `None` where no crime model is
    /// sourced and wired. Oblivion and Skyrim carry one (`CrimeModel::OBLIVION`,
    /// `CrimeModel::SKYRIM`); FO3/FNV crime is faction-based and unmodelled.
    #[must_use]
    pub const fn crime(self) -> Option<CrimeModel> {
        self.crime
    }

    /// #6423 — the VATS tuning model's compiled-in defaults, `None` where
    /// the game has no sourced and wired VATS (everything but FO3/FNV).
    #[must_use]
    pub const fn vats(self) -> Option<VatsModel> {
        self.vats
    }

    /// #6567 — Skyrim's armor-rating model's compiled-in defaults, `None` on
    /// every other game (Fallout uses Damage Threshold / Resistance; Oblivion's
    /// armor rating is its own [`Self::armor_rating`] row, a different model).
    #[must_use]
    pub const fn armor(self) -> Option<ArmorModel> {
        self.armor
    }

    /// The spell-cast rules' compiled-in defaults, `None` where no player cast action is sourced and built
    /// (everything but Oblivion; PRD player-spellcasting Q1).
    #[must_use]
    pub const fn spell_cast(self) -> Option<SpellCastModel> {
        self.spell_cast
    }

    /// The bow's compiled-in defaults, `None` where no player bow shot is sourced and built (everything but
    /// Oblivion and Skyrim; PRD player-archery Q1).
    #[must_use]
    pub const fn bow(self) -> Option<BowModel> {
        self.bow
    }

    /// The block rules' compiled-in defaults, `None` where Block is not a modelled defense (everything but Oblivion).
    #[must_use]
    pub const fn block(self) -> Option<BlockModel> {
        self.block
    }

    /// The fall-damage rules' compiled-in defaults, `None` where the engine models no fall damage (everything but
    /// Oblivion).
    #[must_use]
    pub const fn fall(self) -> Option<FallModel> {
        self.fall
    }

    /// Oblivion's armor-rating rules' compiled-in defaults, `None` everywhere else (Skyrim's is [`Self::armor`]).
    #[must_use]
    pub const fn armor_rating(self) -> Option<ArmorRatingModel> {
        self.armor_rating
    }

    /// M65 (SNK-STN-005) — the sneak-stance speed source.
    #[must_use]
    pub const fn stance(self) -> StanceModel {
        self.stance
    }

    /// M65 (SNK-DET-002) — the detection formula the tick runs.
    #[must_use]
    pub const fn stealth(self) -> crate::stealth::StealthKind {
        self.stealth
    }

    /// M65 (SNK-HUD-002) — the detection indicator row.
    #[must_use]
    pub const fn indicator(self) -> crate::stealth::IndicatorModel {
        self.indicator
    }

    /// #5921 — the perk entry-point numbering the game's `PERK`s author.
    #[must_use]
    pub const fn perk_entry_points(self) -> PerkEntryPointDialect {
        self.perk_entry_points
    }

    /// #6619 — whether a scripted `AddPerk` on a held perk raises its rank.
    #[must_use]
    pub const fn add_perk_raises_rank(self) -> bool {
        self.add_perk_raises_rank
    }

    /// #6227 — the levels the executable adds to the cap for the loaded
    /// plugins (file names, any case, with or without extension).
    #[must_use]
    pub fn level_cap_raise(self, plugin_files: &[String]) -> u16 {
        self.level_cap_raises
            .iter()
            .filter(|(stem, _)| {
                plugin_files.iter().any(|file| {
                    let file = file.rsplit(['/', '\\']).next().unwrap_or(file);
                    let loaded = file.rsplit_once('.').map_or(file, |(stem, _)| stem);
                    loaded.eq_ignore_ascii_case(stem)
                })
            })
            .fold(0u16, |raise, (_, levels)| raise.saturating_add(*levels))
    }

    /// Build the canonical runtime ruleset with authored AVIF FormIDs, the
    /// authored GMSTs, and the loaded plugins' executable-applied cap raises.
    pub fn build_ruleset<F, G>(self, resolve: F, gmst: G, plugin_files: &[String]) -> Option<CharacterRuleset>
    where
        F: Fn(&str) -> Option<u32>,
        G: Fn(&str) -> Option<f32>,
    {
        let mut ruleset = match self.ruleset {
            RulesetBuilder::Fallout3 => fallout3_ruleset_with_gmst(resolve, &gmst),
            RulesetBuilder::FalloutNewVegas => falloutnv_ruleset_with_gmst(resolve, &gmst),
            RulesetBuilder::Fallout4 => fallout4_ruleset_with_gmst(resolve, &gmst),
            RulesetBuilder::Skyrim => skyrim_ruleset(resolve),
            // The original zeroes the `Player` record's stored pools when it loads (`Oblivion.exe` `0x5240b2`), so
            // the player's Health (`End x fPCBaseHealthMult`), Magicka (`Int x (1 + fPCBaseMagickaMult)`) and
            // Fatigue (`Str + End + Agi + Wil`) are their formulas (#7037, #7041). The original's level-up adds
            // a per-level Health gain to the stored term (`0x66c3e0`). The level-up is wired (#7052,
            // `oblivion_skill_use.rs`): the gain lands in `ActorValue::stored` (#7044), apart from this
            // refreshed base, so the refresh does not erase it.
            RulesetBuilder::Oblivion => super::tes::oblivion_ruleset_with_gmst(resolve, &gmst),
            RulesetBuilder::None => return None,
        };
        ruleset.leveling = ruleset
            .leveling
            .with_gmst(gmst)
            .raise_cap(self.level_cap_raise(plugin_files));
        Some(ruleset)
    }

    /// Resolve this profile's TES pool-regeneration lanes from its records.
    ///
    /// #7197 — the lanes' rates are the load order's `fFatigueReturnBase` / `fFatigueReturnMult` /
    /// `fMagickaReturnBase` / `fMagickaReturnMult` over the documented defaults
    /// ([`TesPoolRegen::with_gmst`](super::regen::TesPoolRegen::with_gmst)), and the Fatigue term reads Endurance.
    pub fn build_tes_pool_regen(
        self,
        resolve: impl Fn(&str) -> Option<u32>,
        gmst: impl Fn(&str) -> Option<f32>,
    ) -> Option<super::regen::PoolRegenConfig> {
        if self.npc_stats != NpcStatModel::OblivionNpc { return None; }
        Some(super::regen::PoolRegenConfig {
            fatigue_avif: resolve("Fatigue"),
            magicka_avif: resolve("Magicka"),
            willpower_avif: resolve("Willpower"),
            stunted_magicka_avif: resolve("StuntedMagicka"),
            action_points: None,
            tes_rates: Some(super::regen::TesPoolRegen {
                endurance_avif: resolve("Endurance"),
                ..super::regen::TesPoolRegen::OBLIVION.with_gmst(gmst)
            }),
        })
    }

    /// The starting-disposition policy selected at the character boundary.
    pub fn build_disposition(self, gmst: impl Fn(&str) -> Option<f32>) -> Option<super::DispositionModel> {
        match self.ruleset {
            RulesetBuilder::Oblivion => Some(super::DispositionModel::OBLIVION.with_gmst(gmst)),
            _ => None,
        }
    }
}

impl Default for CharacterRulesProfile {
    fn default() -> Self {
        Self::NONE
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::character::LevelingModel;

    /// #7203 — the player rule rows and the M65 stealth rows, pinned per profile. Each is an exhaustive struct literal,
    /// so a profile cannot compile without stating them; this pin keeps the stated values from moving (a `block` row
    /// moved onto the Skyrim profile, say, breaks here and nowhere else).
    #[test]
    fn player_and_stealth_rule_rows_are_stated_on_every_profile() {
        use crate::stealth::{IndicatorModel, StealthKind};
        let p = CharacterRulesProfile::OBLIVION;
        assert_eq!(
            (p.spell_cast(), p.bow(), p.block(), p.fall(), p.armor_rating()),
            (
                Some(SpellCastModel::OBLIVION),
                Some(BowModel::OBLIVION),
                Some(BlockModel::OBLIVION),
                Some(FallModel::OBLIVION),
                Some(ArmorRatingModel::OBLIVION)
            )
        );
        assert_eq!((p.stance(), p.stealth(), p.indicator()), (StanceModel::OBLIVION, StealthKind::Oblivion, IndicatorModel::OBLIVION));
        let s = CharacterRulesProfile::SKYRIM;
        assert_eq!((s.spell_cast(), s.bow(), s.block(), s.fall(), s.armor_rating()), (None, Some(BowModel::SKYRIM), Some(BlockModel::SKYRIM), None, None));
        assert_eq!((s.stance(), s.stealth(), s.indicator()), (StanceModel::SKYRIM, StealthKind::Skyrim, IndicatorModel::SKYRIM));
        let rest = [
            (CharacterRulesProfile::NONE, StanceModel::NONE, StealthKind::SightOnly, IndicatorModel::NONE),
            (CharacterRulesProfile::FALLOUT3, StanceModel::FALLOUT, StealthKind::Fallout3, IndicatorModel::FALLOUT),
            (CharacterRulesProfile::FALLOUT_NEW_VEGAS, StanceModel::FALLOUT, StealthKind::FalloutNv, IndicatorModel::FALLOUT),
            (CharacterRulesProfile::FALLOUT4, StanceModel::FALLOUT4, StealthKind::Fallout4, IndicatorModel::FALLOUT4),
            (CharacterRulesProfile::FALLOUT76, StanceModel::NONE, StealthKind::SightOnly, IndicatorModel::NONE),
            (CharacterRulesProfile::STARFIELD, StanceModel::NONE, StealthKind::Starfield, IndicatorModel::STARFIELD),
        ];
        for (profile, stance, stealth, indicator) in rest {
            assert_eq!(
                (profile.spell_cast(), profile.bow(), profile.block(), profile.fall(), profile.armor_rating()),
                (None, None, None, None, None),
                "{}",
                profile.name()
            );
            assert_eq!((profile.stance(), profile.stealth(), profile.indicator()), (stance, stealth, indicator), "{}", profile.name());
        }
    }

    /// #5921 — the per-game rule rows that used to be consumer-side
    /// `GameKind` matches (encumbrance, kill XP, bleedout defaults, barter,
    /// perk entry points), pinned per profile. Each row is an exhaustive
    /// struct literal, so a new profile cannot compile without stating every
    /// one; this pin keeps the stated values from drifting.
    #[test]
    fn per_game_rule_rows_are_stated_on_every_profile() {
        use OverEncumberedRule as E;
        use PerkEntryPointDialect as P;
        let rows = [
            (CharacterRulesProfile::NONE, E::None, false, None, None, P::None),
            (CharacterRulesProfile::OBLIVION, E::None, false, Some(10.0), None, P::None),
            (CharacterRulesProfile::FALLOUT3, E::SpeedMult, true, Some(10.0), Some("Barter"), P::Fallout3NV),
            (
                CharacterRulesProfile::FALLOUT_NEW_VEGAS,
                E::SpeedMult,
                true,
                Some(10.0),
                Some("Barter"),
                P::Fallout3NV,
            ),
            (
                CharacterRulesProfile::SKYRIM,
                E::NoSprint,
                false,
                Some(30.0),
                Some("Speechcraft"),
                P::Skyrim,
            ),
            (CharacterRulesProfile::FALLOUT4, E::None, false, Some(30.0), Some("Charisma"), P::Fallout4),
            (CharacterRulesProfile::FALLOUT76, E::None, false, None, None, P::None),
            (CharacterRulesProfile::STARFIELD, E::None, false, None, None, P::None),
        ];
        for (profile, encumbered, kill_xp, death_time, barter_skill, perks) in rows {
            let name = profile.name();
            assert_eq!(profile.over_encumbered(), encumbered, "{name}");
            assert_eq!(profile.awards_kill_experience(), kill_xp, "{name}");
            let expected = match name {
                "Fallout 3" => BedSleepRestore::Full,
                "Fallout: New Vegas" => BedSleepRestore::FullOutsideHardcore,
                _ => BedSleepRestore::None,
            };
            assert_eq!(profile.bed_sleep_restore(), expected, "{name}");
            assert_eq!(profile.essential_death_time_secs(), death_time, "{name}");
            assert_eq!(profile.barter().map(BarterModel::skill), barter_skill, "{name}");
            assert_eq!(profile.perk_entry_points(), perks, "{name}");
        }
        // The price perk hooks exist only where the perk entries decode.
        let price_factor = |profile: CharacterRulesProfile| match profile.barter() {
            Some(BarterModel::PriceFactor(model)) => model,
            other => panic!("{}: expected the price-factor model, got {other:?}", profile.name()),
        };
        let skyrim = price_factor(CharacterRulesProfile::SKYRIM);
        assert_eq!((skyrim.perk_hooks, skyrim.minimum_price), (Some((8, 60)), 1));
        let fallout4 = price_factor(CharacterRulesProfile::FALLOUT4);
        assert_eq!((fallout4.perk_hooks, fallout4.minimum_price), (None, 0));
        for profile in [CharacterRulesProfile::FALLOUT3, CharacterRulesProfile::FALLOUT_NEW_VEGAS] {
            assert_eq!(profile.barter(), Some(BarterModel::SkillLines(SkillLineBarter::FALLOUT)));
        }
    }

    /// #7550 — barter settings go through the shared GMST filters: a non-finite value, or a negative
    /// one outside the price lines' slopes and offsets, leaves the row's default.
    #[test]
    fn barter_settings_ignore_values_the_prices_cannot_use() {
        let lines = BarterModel::SkillLines(SkillLineBarter::FALLOUT);
        for bad in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
            assert_eq!(lines.with_gmst(|_| Some(bad)), lines);
            let skyrim = CharacterRulesProfile::SKYRIM.barter().unwrap();
            assert_eq!(skyrim.with_gmst(|_| Some(bad)), skyrim);
        }
        // A negative slope is authored data; a negative curve multiplier or exponent is not usable.
        let Some(BarterModel::SkillLines(overlaid)) = Some(lines.with_gmst(|_| Some(-2.0))) else { panic!() };
        assert_eq!((overlaid.buy_mult, overlaid.sell_mult), (-2.0, -2.0));
        assert_eq!(
            (overlaid.condition_mult, overlaid.condition_exponent),
            (SkillLineBarter::FALLOUT.condition_mult, SkillLineBarter::FALLOUT.condition_exponent)
        );
        let skyrim = CharacterRulesProfile::SKYRIM.barter().unwrap();
        assert_eq!(skyrim.with_gmst(|_| Some(-1.0)), skyrim);
        let Some(BarterModel::PriceFactor(authored)) = Some(skyrim.with_gmst(|name| (name == "fBarterMax").then_some(3.3))) else { panic!() };
        assert_eq!((authored.barter_max, authored.barter_min), (3.3, 1.4));
    }

    /// #6619 — only the games whose sources say so raise a held perk's rank on
    /// a scripted `AddPerk`; Skyrim is an open question, not a `false` finding.
    #[test]
    fn add_perk_rank_row_is_stated_on_every_profile() {
        let rows = [
            (CharacterRulesProfile::NONE, false),
            (CharacterRulesProfile::OBLIVION, false),
            (CharacterRulesProfile::FALLOUT3, true),
            (CharacterRulesProfile::FALLOUT_NEW_VEGAS, true),
            (CharacterRulesProfile::SKYRIM, false),
            (CharacterRulesProfile::FALLOUT4, true),
            (CharacterRulesProfile::FALLOUT76, false),
            (CharacterRulesProfile::STARFIELD, false),
        ];
        for (profile, raises) in rows {
            assert_eq!(profile.add_perk_raises_rank(), raises, "{}", profile.name());
        }
    }

    /// #6567 — the `armor` row: only Skyrim carries an armor-rating model.
    /// Compile-time exhaustiveness covers stating a row, not which value.
    #[test]
    fn the_armor_row_is_stated_on_every_profile() {
        assert_eq!(CharacterRulesProfile::SKYRIM.armor(), Some(ArmorModel::SKYRIM));
        for profile in [
            CharacterRulesProfile::NONE,
            CharacterRulesProfile::OBLIVION,
            CharacterRulesProfile::FALLOUT3,
            CharacterRulesProfile::FALLOUT_NEW_VEGAS,
            CharacterRulesProfile::FALLOUT4,
            CharacterRulesProfile::FALLOUT76,
            CharacterRulesProfile::STARFIELD,
        ] {
            assert_eq!(profile.armor(), None, "{}", profile.name());
        }
    }

    /// #6426 — the `crime` and `radiation_gauge` rows: only Oblivion and
    /// Skyrim carry a crime model (the two fine dialects, told apart by the
    /// row), and exactly FO3/FNV carry the RAD gauge. Compile-time
    /// exhaustiveness covers *stating* a row, not *which* value; swapping
    /// the Oblivion and Skyrim rows would otherwise pass every test.
    #[test]
    fn crime_and_radiation_gauge_rows_are_stated_on_every_profile() {
        let crime = |profile: CharacterRulesProfile| profile.crime();
        assert_eq!(crime(CharacterRulesProfile::OBLIVION), Some(CrimeModel::OBLIVION));
        assert_eq!(crime(CharacterRulesProfile::SKYRIM), Some(CrimeModel::SKYRIM));
        for profile in [
            CharacterRulesProfile::NONE,
            CharacterRulesProfile::FALLOUT3,
            CharacterRulesProfile::FALLOUT_NEW_VEGAS,
            CharacterRulesProfile::FALLOUT4,
            CharacterRulesProfile::FALLOUT76,
            CharacterRulesProfile::STARFIELD,
        ] {
            assert_eq!(profile.crime(), None, "{}", profile.name());
        }
        let rad = Some(("RAD", "RadiationRads"));
        assert_eq!(CharacterRulesProfile::FALLOUT3.radiation_gauge(), rad);
        assert_eq!(CharacterRulesProfile::FALLOUT_NEW_VEGAS.radiation_gauge(), rad);
        for profile in [
            CharacterRulesProfile::NONE,
            CharacterRulesProfile::OBLIVION,
            CharacterRulesProfile::SKYRIM,
            CharacterRulesProfile::FALLOUT4,
            CharacterRulesProfile::FALLOUT76,
            CharacterRulesProfile::STARFIELD,
        ] {
            assert_eq!(profile.radiation_gauge(), None, "{}", profile.name());
        }
    }

    /// #6423 — the VATS model is a profile row: only FO3 and FNV carry one,
    /// and the two dialects are told apart by the row, not by the game.
    #[test]
    fn vats_row_is_stated_on_every_profile() {
        for profile in [
            CharacterRulesProfile::NONE,
            CharacterRulesProfile::OBLIVION,
            CharacterRulesProfile::SKYRIM,
            CharacterRulesProfile::FALLOUT4,
            CharacterRulesProfile::FALLOUT76,
            CharacterRulesProfile::STARFIELD,
        ] {
            assert_eq!(profile.vats(), None, "{}", profile.name());
        }
        let fo3 = CharacterRulesProfile::FALLOUT3.vats().expect("FO3 has VATS");
        let fnv = CharacterRulesProfile::FALLOUT_NEW_VEGAS.vats().expect("FNV has VATS");
        assert_eq!(fo3, VatsModel::FALLOUT3);
        assert_eq!(fnv, VatsModel::FALLOUT_NV);
        assert!((fo3.ap_regen_per_second() - 4.0).abs() < 1e-4, "FO3: 4 AP/s");
        assert!((fnv.ap_regen_per_second() - 3.6).abs() < 1e-4, "FNV: 0.06 x 60 Hz");
    }

    #[test]
    fn fallout_profiles_keep_roster_health_and_ruleset_in_lockstep() {
        let fo3 = CharacterRulesProfile::FALLOUT3;
        let fnv = CharacterRulesProfile::FALLOUT_NEW_VEGAS;
        assert_eq!(fo3.skills(), SkillSet::FALLOUT3);
        assert_eq!(fnv.skills(), SkillSet::FALLOUT_NV);

        let NpcStatModel::ClassAutoCalc { health: fo3_health } = fo3.npc_stat_model() else {
            panic!("FO3 must class-auto-calculate NPC stats");
        };
        let NpcStatModel::ClassAutoCalc { health: fnv_health } = fnv.npc_stat_model() else {
            panic!("FNV must class-auto-calculate NPC stats");
        };
        assert_eq!(
            fo3_health, fnv_health,
            "both masters author the identical fAVDNPCHealth{{Endurance,Level}}Mult pair"
        );
        // #4453 — FO4 is the only sourced `Stored` profile; FO76 and
        // Starfield are `None` until their NPC_ stat wire layouts are
        // captured (pinned separately by
        // `fo76_and_starfield_claim_no_npc_stat_model_until_captured`).
        assert_eq!(
            CharacterRulesProfile::FALLOUT4.npc_stat_model(),
            NpcStatModel::Stored
        );
    }

    /// #5238 — the sourced curve reproduces the vanilla NPC Health table:
    /// `base + 5·(END−1) + 5·(L−1)` against the issue's 15 fandom infobox
    /// `hp` samples, five per representative slice (base/END/level from the
    /// records, measured with the probe).
    #[test]
    fn fo3_fnv_npc_health_curve_reproduces_the_vanilla_samples() {
        let curve = CharacterRulesProfile::FALLOUT_NEW_VEGAS
            .npc_stat_model()
            .health_curve();
        // (base, END, level, wiki hp) — FNV: Easy Pete, Sunny Smiles, Ringo,
        // Boone, Benny, Veronica, Cass, Raul (levels 1–14 span the curve's
        // reach). #5342 — the full 15 the doc claims: base/END are the
        // records' own DATA bytes (dump_record_subs over FalloutNV.esm);
        // levels are the fandom infobox values the hp column comes from.
        for &(base, end, level, hp) in &[
            (50.0, 4.0, 1.0, 65.0),
            (70.0, 4.0, 2.0, 90.0),
            (75.0, 6.0, 5.0, 120.0),
            (190.0, 5.0, 5.0, 230.0),
            (150.0, 5.0, 8.0, 205.0),
            (190.0, 6.0, 5.0, 235.0),
            (175.0, 4.0, 5.0, 210.0),
            (200.0, 4.0, 14.0, 280.0),
        ] {
            assert_eq!(
                curve.evaluate(base, end, level),
                hp,
                "FNV sample (base {base}, END {end}, L {level})"
            );
        }
        // FO3: Three Dog (base 10), Gob, Nova, Moira, Lucas Simms (base 10,
        // END 6, L 6), Charon, Clover — same coefficients, FO3's differing
        // *player* level mult does not touch the NPC curve.
        let fo3 = CharacterRulesProfile::FALLOUT3.npc_stat_model().health_curve();
        for &(base, end, level, hp) in &[
            (10.0, 4.0, 1.0, 25.0),
            (10.0, 4.0, 3.0, 35.0),
            (10.0, 4.0, 4.0, 40.0),
            (50.0, 4.0, 4.0, 80.0),
            (10.0, 6.0, 6.0, 60.0),
            (200.0, 5.0, 5.0, 240.0),
            (225.0, 4.0, 1.0, 240.0),
        ] {
            assert_eq!(
                fo3.evaluate(base, end, level),
                hp,
                "FO3 sample (base {base}, END {end}, L {level})"
            );
        }
    }

    /// #5238 — the GMST overlay retunes all three coefficients by editor id
    /// and leaves authored values in place when a setting is missing (the
    /// LevelingModel::with_gmst discipline; both masters author the mults,
    /// neither authors the offset).
    #[test]
    fn npc_health_curve_overlays_authored_gmsts() {
        let curve = CharacterRulesProfile::FALLOUT3
            .npc_stat_model()
            .health_curve();
        let gmst = |name: &str| match name {
            "fAVDNPCHealthEnduranceMult" => Some(6.0),
            "fAVDNPCHealthEnduranceOffset" => Some(-2.0),
            _ => None,
        };
        let tuned = curve.with_gmst(gmst);
        assert_eq!(tuned.endurance_multiplier, 6.0);
        assert_eq!(tuned.offset, -2.0);
        assert_eq!(
            tuned.level_multiplier, curve.level_multiplier,
            "a missing setting must retain the sourced constant"
        );
        // #5340 — retuning the Endurance offset moves ONLY the Endurance
        // term. Pre-split it dragged the level term by the same Δ, so a mod
        // overlaying fAVDNPCHealthEnduranceOffset shifted Health by
        // level_multiplier·Δ twice instead of once.
        let (endurance, level) = (5.0_f32, 10.0_f32);
        assert_eq!(
            tuned.evaluate(0.0, endurance, level) - curve.evaluate(0.0, endurance, level),
            tuned.endurance_multiplier * (endurance + tuned.offset)
                - curve.endurance_multiplier * (endurance + curve.offset),
            "the level term must be identical before and after the overlay"
        );
        // The vanilla authored pair resolves to the same curve the profile
        // carries, so a real master's overlay is a no-op.
        let from_master = curve.with_gmst(|name| match name {
            "fAVDNPCHealthEnduranceMult" | "fAVDNPCHealthLevelMult" => Some(5.0),
            _ => None,
        });
        assert_eq!(from_master, curve);
    }

    #[test]
    fn npc_health_keeps_defaults_for_non_finite_authored_coefficients() {
        for profile in [CharacterRulesProfile::FALLOUT3, CharacterRulesProfile::FALLOUT_NEW_VEGAS] {
            let curve = profile.npc_stat_model().health_curve();
            let tuned = curve.with_gmst(|name| match name {
                "fAVDNPCHealthEnduranceMult" => Some(f32::INFINITY),
                "fAVDNPCHealthLevelMult" => Some(f32::NEG_INFINITY),
                "fAVDNPCHealthEnduranceOffset" => Some(f32::NAN),
                _ => None,
            });
            assert_eq!(tuned, curve);
            assert_eq!(tuned.evaluate(100.0, 5.0, 10.0), curve.evaluate(100.0, 5.0, 10.0));
        }
    }

    /// #5340 — no GMST can overlay the level term's anchor: a `strings`
    /// sweep of both exes finds no level-offset setting at all, so
    /// `with_gmst` must leave `level_anchor` at its engine-hardcoded −1.0
    /// (the player formula's `(Level − 1)`) no matter what it answers.
    #[test]
    fn the_level_anchor_is_engine_hardcoded_and_never_overlaid() {
        let curve = CharacterRulesProfile::FALLOUT_NEW_VEGAS
            .npc_stat_model()
            .health_curve();
        assert_eq!(curve.level_anchor, -1.0);
        let hostile = curve.with_gmst(|name| match name {
            "fAVDNPCHealthEnduranceOffset" => Some(9.0),
            "fAVDNPCHealthLevelMult" => Some(9.0),
            _ => None,
        });
        assert_eq!(
            hostile.level_anchor, -1.0,
            "no GMST name the overlay answers can move the level anchor"
        );
        // And the anchor is its own term: with the offset driven to +9 the
        // level half still reads 9·(L−1).
        assert_eq!(
            hostile.evaluate(0.0, 5.0, 6.0),
            5.0 * (5.0 + 9.0) + 9.0 * (6.0 - 1.0)
        );
    }

    /// #2941 — `esm_header_selects_one_canonical_character_profile`
    /// (`crates/plugin/src/esm/records/tests.rs`) already pins that a real
    /// FO3 HEDR resolves to `FALLOUT3`, not `FALLOUT_NEW_VEGAS`; this pins
    /// the other half — that the profile's `build_ruleset` actually routes
    /// to `fallout3_ruleset` (not `falloutnv_ruleset`) and so carries FO3's
    /// own `LevelingModel`, not FNV's. `fallout3_ruleset`/`LevelingModel::FO3`
    /// had no production call site before the profile-centralization
    /// refactor that fixed this (`b434e4c0`); this is the regression test
    /// the finding asked for so a future edit can't quietly re-collapse the
    /// two onto one leveling model without a test noticing.
    #[test]
    fn fo3_and_fnv_profiles_build_their_own_distinct_leveling_model() {
        let no_resolve = |_: &str| None;
        let no_gmst = |_: &str| None;

        let fo3 = CharacterRulesProfile::FALLOUT3
            .build_ruleset(no_resolve, no_gmst, &[])
            .expect("FO3 has a ruleset builder");
        let fnv = CharacterRulesProfile::FALLOUT_NEW_VEGAS
            .build_ruleset(no_resolve, no_gmst, &[])
            .expect("FNV has a ruleset builder");

        assert_eq!(
            fo3.leveling,
            LevelingModel::FO3,
            "FO3 must build fallout3_ruleset's LevelingModel::FO3, not FNV's"
        );
        assert_eq!(fnv.leveling, LevelingModel::FNV);
        assert_ne!(
            fo3.leveling, fnv.leveling,
            "the two capture-documented leveling models (level_cap 20/1.0/1 \
             vs 30/0.5/2) must not collapse onto one"
        );

        // The specific divergent constants the capture document locks:
        // level cap (20 vs 30) and perk cadence (every level vs every other).
        assert_eq!(fo3.leveling.level_cap(), 20);
        assert_eq!(fnv.leveling.level_cap(), 30);
        assert!(fo3.leveling.grants_perk_at(3), "FO3: every level");
        assert!(!fnv.leveling.grants_perk_at(3), "FNV: every other level");
        assert!(fnv.leveling.grants_perk_at(2));
    }

    /// #3170 / #3848 — before this fix, `CharacterRulesProfile::SKYRIM`
    /// carried `RulesetBuilder::None`, so `build_ruleset` returned `None`
    /// before ever reaching `LevelingModel::with_gmst`.
    /// `LevelingModel::SkillXp` (Skyrim's own variant, and the only one
    /// `with_gmst` overlays) was therefore never constructed on a real
    /// wired game — `with_gmst` executed only inside `leveling.rs`'s own
    /// isolated unit test.
    ///
    /// This pins actual production reach: `SKYRIM.build_ruleset` must both
    /// succeed AND actually invoke the `gmst` closure for the curve
    /// settings, not merely return a ruleset that happens to carry
    /// `LevelingModel::SkillXp`. Asserting the variant alone would pass on
    /// a build that skipped the GMST overlay entirely, which is the half
    /// #2942's seam exists for.
    #[test]
    fn skyrim_profile_builds_a_ruleset_and_actually_calls_gmst() {
        let no_resolve = |_: &str| None;
        let requested = std::cell::RefCell::new(Vec::new());
        let gmst = |name: &str| {
            requested.borrow_mut().push(name.to_owned());
            None
        };

        let skyrim = CharacterRulesProfile::SKYRIM
            .build_ruleset(no_resolve, gmst, &[])
            .expect("Skyrim must have a ruleset builder now that #3848 wires one");

        assert!(
            matches!(skyrim.leveling, LevelingModel::SkillXp { .. }),
            "Skyrim's ruleset must carry its own SkillXp leveling model"
        );
        let requested = requested.into_inner();
        assert!(
            requested.contains(&"fXPLevelUpBase".to_string()),
            "gmst must actually be invoked for the level-up base curve setting, \
             got {requested:?}"
        );
        assert!(
            requested.contains(&"fXPLevelUpMult".to_string()),
            "gmst must actually be invoked for the level-up mult curve setting, \
             got {requested:?}"
        );
    }

    /// #6227 — New Vegas's story add-ons each raise the cap by 5 on top of
    /// the authored `iMaxCharacterLevel`, keyed on the loaded file's stem in
    /// any case; the gear packs and other games raise nothing.
    #[test]
    fn new_vegas_add_ons_raise_the_level_cap_and_nothing_else_does() {
        let cap = |profile: CharacterRulesProfile, files: &[&str]| {
            let files: Vec<String> = files.iter().map(|file| (*file).to_owned()).collect();
            let gmst = |name: &str| (name == "iMaxCharacterLevel").then_some(30.0);
            profile.build_ruleset(|_| None, gmst, &files).unwrap().leveling.level_cap()
        };
        let fnv = CharacterRulesProfile::FALLOUT_NEW_VEGAS;
        assert_eq!(cap(fnv, &["falloutnv.esm"]), 30);
        assert_eq!(cap(fnv, &["falloutnv.esm", "deadmoney.esm", "GunRunnersArsenal.esm"]), 35);
        let all = ["FalloutNV.esm", "DeadMoney.esm", "HonestHearts.esm", "OldWorldBlues.esm", "LonesomeRoad.esm"];
        assert_eq!(cap(fnv, &all), 50);
        assert_eq!(cap(CharacterRulesProfile::FALLOUT3, &all), 30, "FO3's cap is the GMST alone");
    }

    /// #4447 — body-condition seeding is profile data, not a consumer-side
    /// game-kind compare. FO3/FNV seed the seven GECK limb-condition AVs at
    /// 100; every other family authors none. Before this, the gate lived as
    /// a raw `GameKind::Fallout3NV` branch in `derive_npc_actor_values`,
    /// invisible to this table and unexercisable by the plugin crate's unit
    /// fixtures.
    #[test]
    fn body_condition_seeding_is_owned_by_the_fo3_fnv_profiles() {
        assert_eq!(
            CharacterRulesProfile::FALLOUT3.body_condition_base(),
            Some(100.0)
        );
        assert_eq!(
            CharacterRulesProfile::FALLOUT_NEW_VEGAS.body_condition_base(),
            Some(100.0)
        );
        for profile in [
            CharacterRulesProfile::NONE,
            CharacterRulesProfile::OBLIVION,
            CharacterRulesProfile::SKYRIM,
            CharacterRulesProfile::FALLOUT4,
            CharacterRulesProfile::FALLOUT76,
            CharacterRulesProfile::STARFIELD,
        ] {
            assert_eq!(
                profile.body_condition_base(),
                None,
                "{} authors no body-condition value set",
                profile.name()
            );
        }
    }

    #[test]
    fn oblivion_builds_its_runtime_ruleset() {
        assert!(
            CharacterRulesProfile::OBLIVION
                .build_ruleset(|_| None, |_| None, &[])
                .is_some(),
        );
        // #7198 — the profile hands the load order's settings to the player's pool rows.
        let resolve = |name: &str| match name {
            "Magicka" => Some(0x91),
            "Intelligence" => Some(0x09),
            _ => None,
        };
        let tuned = CharacterRulesProfile::OBLIVION
            .build_ruleset(resolve, |name| (name == "fPCBaseMagickaMult").then_some(2.0), &[])
            .unwrap();
        let avs = crate::ecs::components::ActorValues::from_pairs([(0x09, 40.0)]);
        assert_eq!(tuned.derived_value(0x91, &avs, 1), Some(120.0), "40 x (1 + 2)");
    }

    /// #7037, #7041 — the player's Health, Magicka and Fatigue are their formulas (`Oblivion.exe` `0x5e2210`;
    /// the original zeroes the record's stored pools at `0x5240b2`), so the record's authored values are
    /// replaced and nothing is retained.
    #[test]
    fn oblivion_profile_refreshes_all_three_player_pools() {
        use crate::ecs::components::ActorValues;
        let resolve = |name: &str| match name {
            "Health" => Some(1), "Magicka" => Some(2), "Fatigue" => Some(3), "Intelligence" => Some(4),
            "Endurance" => Some(5), "Strength" => Some(6), "Willpower" => Some(7), "Agility" => Some(8),
            _ => None,
        };
        let rules = CharacterRulesProfile::OBLIVION.build_ruleset(resolve, |_| None, &[]).unwrap();
        let mut values = ActorValues::from_pairs([
            (1, 45.0), (2, 0.0), (3, 999.0), (4, 50.0), (5, 40.0), (6, 50.0), (7, 30.0), (8, 30.0),
        ]);
        assert_eq!(rules.player_only_output_avifs(), vec![1, 2, 3]);
        assert!((1..=3).all(|pool| rules.player_base_write(pool) == crate::character::PlayerBaseWrite::OnTop));
        assert!(rules.refresh_player_only_bases(&mut values, 5));
        assert_eq!(values.current(1), 80.0, "Health = 2 x Endurance replaces the authored 45");
        assert_eq!(values.current(2), 100.0, "Magicka = 2 x Intelligence");
        assert_eq!(values.current(3), 150.0, "Fatigue = Str + End + Agi + Wil replaces the authored 999");
        // Fatigue and Health are drained and regenerated pools like Fallout's Action Points: the refresh moves
        // the maximum (the base) and leaves the damage layer, which regeneration restores.
        values.apply_damage(3, 50.0);
        values.set_base(5, 50.0);
        assert!(rules.refresh_player_only_bases(&mut values, 5));
        assert_eq!((values.get(3).unwrap().undamaged(), values.current(3)), (160.0, 110.0), "End 50: maximum 160, 50 damage kept");
        assert_eq!(values.current(1), 100.0, "Health follows Endurance");
        values.restore(3, 50.0);
        assert_eq!(values.current(3), 160.0);
        values.set_base(5, 40.0);
        values.set_base(4, 50.0);
        assert!(rules.refresh_player_only_bases(&mut values, 5));
        // It follows the input: a Fortify Intelligence ability reaches Magicka on the next refresh.
        values.set_base(4, 60.0);
        assert!(rules.refresh_player_only_bases(&mut values, 5));
        assert_eq!(values.current(2), 120.0);
    }

    /// #7044 — the per-level Health gain is its own layer: it survives the per-frame refresh, and a Fortify Health
    /// ability added and removed leaves it intact.
    #[test]
    fn oblivion_level_up_health_gains_survive_the_refresh_and_an_ability_coming_and_going() {
        use crate::character::apply_oblivion_level_up_health;
        use crate::ecs::components::ActorValues;
        let resolve = |name: &str| match name {
            "Health" => Some(1), "Magicka" => Some(2), "Fatigue" => Some(3), "Intelligence" => Some(4),
            "Endurance" => Some(5), "Strength" => Some(6), "Willpower" => Some(7), "Agility" => Some(8),
            _ => None,
        };
        let rules = CharacterRulesProfile::OBLIVION.build_ruleset(resolve, |_| None, &[]).unwrap();
        let mut values = ActorValues::from_pairs([
            (1, 0.0), (2, 0.0), (3, 0.0), (4, 50.0), (5, 40.0), (6, 50.0), (7, 30.0), (8, 30.0),
        ]);
        assert!(rules.refresh_player_only_bases(&mut values, 5));
        assert_eq!(values.current(1), 80.0, "level 1: 2 x Endurance 40");
        // Three levels, Endurance raised by +5 each time: gains of floor(4.5), floor(4.5 + 0.5), floor(5.0).
        let mut gains = 0.0;
        for endurance in [45.0, 50.0, 55.0] {
            values.set_base(5, endurance);
            gains += apply_oblivion_level_up_health(&mut values, 1, endurance as u16, crate::character::tes::OBLIVION_HEALTH_PER_ENDURANCE);
            assert!(rules.refresh_player_only_bases(&mut values, 5), "the per-frame refresh runs every tick");
            assert_eq!(values.current(1), 2.0 * endurance + gains, "base 2 x Endurance plus the accumulated gains");
        }
        assert_eq!(gains, 4.0 + 5.0 + 5.0);
        // A Fortify Health ability adds and removes its share without touching the gains.
        values.mod_permanent(1, 30.0);
        assert_eq!(values.current(1), 110.0 + 14.0 + 30.0);
        values.mod_permanent(1, -30.0);
        rules.refresh_player_only_bases(&mut values, 5); // nothing to rewrite: the inputs did not move
        assert_eq!((values.current(1), values.stored(1)), (110.0 + 14.0, 14.0), "the gains stay after the ability goes");
        // Damage is separate from all of it.
        values.apply_damage(1, 20.0);
        rules.refresh_player_only_bases(&mut values, 5);
        assert_eq!(values.get(1).unwrap().undamaged(), 124.0);
    }

    #[test]
    fn oblivion_profile_resolves_pool_regeneration_inputs() {
        let resolve = |name: &str| match name {
            "Fatigue" => Some(1), "Magicka" => Some(2), "Willpower" => Some(3),
            "StuntedMagicka" => Some(4), _ => None,
        };
        let config = CharacterRulesProfile::OBLIVION.build_tes_pool_regen(resolve, |_| None).unwrap();
        assert_eq!((config.fatigue_avif, config.magicka_avif, config.willpower_avif, config.stunted_magicka_avif), (Some(1), Some(2), Some(3), Some(4)));
        assert!(config.action_points.is_none());
        assert!(CharacterRulesProfile::FALLOUT3.build_tes_pool_regen(resolve, |_| None).is_none());
        // #7197 — unauthored settings keep the documented rates; authored ones replace them.
        assert_eq!(config.tes_rates.map(|rates| rates.fatigue_base), Some(10.0));
        let retuned = CharacterRulesProfile::OBLIVION
            .build_tes_pool_regen(resolve, |name| match name {
                "fFatigueReturnBase" => Some(4.0),
                "fFatigueReturnMult" => Some(0.1),
                "fMagickaReturnBase" => Some(1.0),
                "fMagickaReturnMult" => Some(0.05),
                _ => None,
            })
            .and_then(|config| config.tes_rates)
            .unwrap();
        assert_eq!(
            (retuned.fatigue_base, retuned.fatigue_endurance_mult, retuned.magicka_base, retuned.magicka_willpower_mult),
            (4.0, 0.1, 1.0, 0.05)
        );
    }

    /// #4453 — FO76 and Starfield claim no NPC stat model until a capture
    /// sources their `NPC_` stat-storage wire layout. `Stored` here was a
    /// presumption inherited from FO4's sourced row: it silently routed
    /// FO76/Starfield masters through the FO4 `PRPS`/`DNAM` decoder with
    /// no capture line saying their records carry that layout.
    #[test]
    fn fo76_and_starfield_claim_no_npc_stat_model_until_captured() {
        for profile in [CharacterRulesProfile::FALLOUT76, CharacterRulesProfile::STARFIELD] {
            assert_eq!(
                profile.npc_stat_model(),
                NpcStatModel::None,
                "{} NPC stat storage is uncaptured (#4453); wire it from a source, \
                 not by inheriting FO4's Stored row",
                profile.name()
            );
        }
    }

    /// #5044 — Starfield's oxygen pool must name the AVIF editor id the
    /// game actually authors. The `Starfield.esm` AVIF EDID scan (1,107
    /// records, `charal-starfield-ruleset.md`) gives `Oxygen` = 0x2D5 and
    /// no `O2` EDID, so the old `("O2", "O2")` row resolved nothing and
    /// `actor_value_form_id` would have silently dropped the bar.
    #[test]
    fn starfield_oxygen_pool_names_the_real_avif_editor_id() {
        assert_eq!(
            CharacterRulesProfile::STARFIELD.vital_pools(),
            &[("HP", "Health"), ("O2", "Oxygen")],
            "Starfield vital pools must resolve against the AVIF scan \
             (Health = 0x2D4, Oxygen = 0x2D5, no O2 EDID)"
        );
    }

    /// #6660 — the furniture-ownership table is each game's own text and nothing more: Skyrim and Fallout 4 refuse
    /// any piece the actor does not hold (CK *Find*, *Sandbox*); Oblivion refuses only a *bed* another *NPC* owns, unless
    /// the sleeper's Responsibility is below 30 (CS *Sleep Package*, *Responsibility*); the rest are open until a
    /// source is found.
    #[test]
    fn furniture_ownership_follows_each_games_own_text() {
        use FurnitureOwnership::{BedsOfOtherNpcs, HeldOnly, Open};
        for (profile, rule) in [
            (CharacterRulesProfile::OBLIVION, BedsOfOtherNpcs { low_responsibility: 30 }),
            (CharacterRulesProfile::FALLOUT3, Open),
            (CharacterRulesProfile::FALLOUT_NEW_VEGAS, Open),
            (CharacterRulesProfile::SKYRIM, HeldOnly),
            (CharacterRulesProfile::FALLOUT4, HeldOnly),
            (CharacterRulesProfile::FALLOUT76, Open),
            (CharacterRulesProfile::STARFIELD, Open),
            (CharacterRulesProfile::NONE, Open),
        ] {
            assert_eq!(profile.furniture_ownership(), rule, "{}", profile.name());
        }
        // (bed, owner is a faction, responsibility) -> refused, for each rule.
        let cases = [(true, false, Some(50.0)), (true, true, Some(50.0)), (false, false, Some(50.0)), (true, false, Some(10.0)), (true, false, None)];
        let held_only = cases.map(|(bed, faction, resp)| HeldOnly.refuses(bed, faction, resp));
        assert_eq!(held_only, [true; 5], "held-only refuses any piece an actor does not hold, whoever owns it");
        let open = cases.map(|(bed, faction, resp)| Open.refuses(bed, faction, resp));
        assert_eq!(open, [false; 5]);
        let oblivion = cases.map(|(bed, faction, resp)| BedsOfOtherNpcs { low_responsibility: 30 }.refuses(bed, faction, resp));
        assert_eq!(
            oblivion,
            [
                true,  // another NPC's bed, responsible
                false, // a faction's bed: the page says nothing of one
                false, // a chair: the page is about beds
                false, // another NPC's bed, Responsibility 10 < 30: "unless they have a low responsibility"
                true,  // another NPC's bed, no Responsibility known: not exempt
            ]
        );
        // The bar is "below 30": 30 itself is responsible.
        assert!(BedsOfOtherNpcs { low_responsibility: 30 }.refuses(true, false, Some(30.0)));
        assert!(!BedsOfOtherNpcs { low_responsibility: 30 }.refuses(true, false, Some(29.0)));
    }
}
