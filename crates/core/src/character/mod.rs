//! CHARAL — the canonical character / progression system.
//!
//! The game-agnostic tier that per-game character rulesets translate into:
//! attributes, skills, perks, level, and derived stats, all resolved so the
//! gameplay runtime reads one representation regardless of source game. See
//! the design doc `docs/engine/charal.md` and the six per-game data captures
//! it indexes: `docs/engine/charal-fo4-ruleset.md`,
//! `charal-fnv-fo3-ruleset.md`, `charal-oblivion-ruleset.md`,
//! `charal-skyrim-ruleset.md`, `charal-fo76-ruleset.md`, and
//! `charal-starfield-ruleset.md`.
//!
//! The numeric substrate is [`crate::ecs::components::ActorValues`] (shipped
//! with #1663). This module adds the *rules* and *structure* layered over it:
//!
//! * [`derived`] — [`DerivedStatFormula`], the fixed-layout bilinear formula
//!   every Bethesda derived stat (Health, AP, Carry Weight, …) reduces to.
//! * [`leveling`] — [`LevelingModel`] (enum) + [`LevelReward`]: all three
//!   shipped shapes — `XpCurve` (Fallout: XP-to-next curve + reward, FO4
//!   SPECIAL-or-perk vs FO3/FNV skill points), `SkillUse` (classic TES —
//!   Oblivion: 10 major-skill-ups → level), and `SkillXp` (Skyrim: per-skill
//!   XP, `25·L+75` to next, +10 pool pick and a perk per level).
//! * [`ruleset`] — [`CharacterRuleset`], the per-game `Resource` bundling the
//!   derived-formula table + leveling model.
//! * [`reputation`] — the reputation family: [`KarmaBand`] (FO3/FNV Karma) +
//!   [`ReputationStanding`] (FNV Fame/Infamy 4×4 grid) classifiers.
//! * [`crime`] — the crime family: [`CrimeModel`], what a crime costs the
//!   criminal (Oblivion's single bounty and Skyrim's per-crime-faction fines;
//!   theft, assault and murder).
//! * [`disposition`] — starting disposition from actor values, reputation,
//!   directed race and faction reactions, and load-order game settings.
//! * [`armor`] — [`ArmorModel`]: Skyrim's armor-rating tuning (the `fArmor*` /
//!   `fMaxArmorRating` GMST family), load-order-driven (#6567).
//! * [`vats`] — [`VatsModel`]: the `fVATS*` GMST tuning family and the
//!   FO3/FNV VATS to-hit chain, load-order-driven (#6350).
//! * [`limb_effects`] — [`LimbEffectModel`]: the crippled-limb effects (crippled-leg speed,
//!   crippled-arm gun spread and melee damage), load-order-driven (VATS-LIMB-006/-010/-011).
//! * [`gun_spread`] — [`GunSpreadModel`]: Fallout: New Vegas's player-spread formula and its
//!   load-order settings (Gun Spread Formula (New Vegas), PERK-HOOK-014 / #8142).
//! * [`resistance`] — the affliction family's resistance half:
//!   [`Affliction`] descriptors (radiation / poison resistance derivation) +
//!   the damage-multiplier model.
//! * [`affliction`] — the affliction family's pool/threshold half:
//!   [`AfflictionTable`] (pool → threshold band → SPECIAL penalty) +
//!   [`AfflictionStatus`] (per-actor active-band memory) +
//!   [`affliction_tick_system`] (the diff-and-reapply driver).
//! * [`regen`] — pool regeneration (Fatigue/Magicka, and the FO3/FNV
//!   ActionPoints lane, #6350), the first CHARAL system needing a **fixed
//!   60 Hz tick** decoupled from the frame rate:
//!   [`PoolRegenAccumulator`] (the fixed-step clock, mirrors
//!   `crates/physics`'s accumulator) + [`PoolRegenConfig`] (per-game resolved
//!   AVIF ids; installed for Oblivion and FO3/FNV) + [`pool_regen_tick_system`] (the
//!   driver).
//! * [`components`] — [`CharacterLevel`] / [`LevelUpPoints`] / [`Perks`] /
//!   [`Background`] / [`FactionReputation`] / [`FactionStanding`] /
//!   [`PerkRank`] / [`CharacterIdentity`] / [`DismemberRecord`] /
//!   [`SkillUseLevel`] / [`PendingLevel`], the structural per-actor ECS components.
//! * [`attribute`] — [`Attribute`] / [`AttributeSet`]: the per-family
//!   attribute roster (`FALLOUT` SPECIAL, `TES_CLASSIC`, and Skyrim's
//!   deliberately empty set) plus its canonical ordering.
//! * [`skill`] — [`SkillDef`] / [`SkillSet`] / [`ResolvedSkill`]: the
//!   per-game skill roster and its governing-attribute map, resolved to
//!   `AVIF` FormIDs at load (resolve-or-skip).
//! * [`skill_use`] — [`SkillUseCosts`] / [`SkillClass`]: classic-TES skill-use
//!   experience (Oblivion): the cost of a rank from the five `fSkillUse*`
//!   settings, the skill's class, and banking with rollover.
//! * [`armor_rating`] — [`ArmorRatingModel`] / [`weapon_resistance_factor`]: Oblivion's armor rating and Resist Normal
//!   Weapons (the share of a weapon hit that gets through; the Skyrim sibling is [`armor`]).
//! * [`block`] — [`BlockModel`] / [`BlockGuard`]: Oblivion and Skyrim block damage (the share of a physical hit a guard stops
//!   at a given Block skill; #7054).
//! * [`fall`] — [`FallModel`] / [`FallTracker`]: Oblivion's fall damage (the `fJumpFall*` rule, and the time a body spends
//!   below its takeoff height; #7056).
//! * [`bow`] — [`BowModel`]: the bow's rules (Oblivion's draw timer and speed formula, Skyrim's draw time, tilt
//!   and range cap, the default trajectory), retuned by the `fArrow*` settings (player-archery PRD, BOW-MOD-001).
//! * [`spell_cast`] — [`SpellCastModel`] / [`EffectCostInput`]: Oblivion's spell-cast rules (effect and
//!   actual cost, the mastery tiers, the primary school, the Fatigue a cast spends), retuned by the
//!   `fMagic*` / `iSkill*Min` / `fFatigueCast*` settings (player-spellcasting PRD, PSC-CST-008).
//! * **Per-game family impls** — where every per-game *number* actually
//!   lives, one module per lineage:
//!   * [`fallout`] — [`fallout3_ruleset`], [`falloutnv_ruleset`],
//!     [`fallout4_ruleset`] + [`MeleeDamageConfig`].
//!   * [`tes`] — [`oblivion_ruleset`] + the classic-TES pool/level helpers.
//!   * [`skyrim`] — [`skyrim_ruleset`] + the per-skill-XP helpers.
//! * [`profile`] — [`CharacterRulesProfile`], the narrow per-game rules key
//!   the parser translates its broad `GameKind` into (FO3 and FNV share one
//!   `GameKind` but not one ruleset), plus [`NpcHealthCurve`] /
//!   [`NpcStatModel`].
//! * [`stance`] — [`StanceModel`], the profile row naming where the sneak
//!   stance's speed comes from (`fMoveSneakMult` or two `MOVT` types), and the
//!   [`SneakMovement`] multipliers it resolves to per load order (M65).
//!
//! Per-game **population** lives at the parser boundary (FO4 `PRPS`/`DNAM`,
//! FNV/FO3 class auto-calc) in `byroredux_plugin`; this crate holds the
//! game-agnostic canonical types those boundaries feed. The rulesets
//! themselves have exactly one construction site —
//! `CharacterRulesProfile::build_ruleset`, reached from
//! `build_character_ruleset` (`byroredux/src/npc_spawn/stamps.rs`) — so "is game X
//! wired?" is answered there, not by whether a `*_ruleset()` builder exists.
//!
//! See also [`crate::combat`] and [`crate::stealth`] — CHARAL-*adjacent*
//! siblings (not submodules of this module) that read `ActorValues` as
//! inputs but evaluate at combat/stealth-resolution time against transient
//! per-hit state that never lives in `ActorValues`. `/audit-character`
//! covers their constants under Dimension 2 (CHAR-D6-05, #2962).

pub mod affliction;
pub mod armor;
pub mod attribute;
pub mod components;
pub mod crime;
pub mod vats;
pub mod armor_rating;
pub mod block;
pub mod bow;
pub mod derived;
pub mod fall;
pub mod disposition;
pub mod fallout;
pub(crate) mod gmst;
pub mod leveling;
pub mod limb_effects;
pub mod gun_spread;
pub mod profile;
pub mod regen;
pub mod reputation;
pub mod resistance;
pub mod ruleset;
pub mod skill;
pub mod skill_use;
pub mod skyrim;
pub mod spell_cast;
pub mod stance;
pub mod tes;

pub use affliction::{
    affliction_tick_system, reevaluate_affliction, ActiveAffliction, AfflictionBand,
    AfflictionStatus, AfflictionTable, AvPenalty,
};
pub use attribute::{Attribute, AttributeSet};
pub use components::{
    Background, CharacterIdentity, CharacterLevel, DismemberRecord, FactionReputation, FactionStanding, LevelUpPoints, PendingLevel, PerkRank, SkillUseLevel,
    Perks, MAX_BODY_LOCATION,
};
pub use armor::ArmorModel;
pub use crime::{BountyScope, CrimeKind, CrimeModel};
pub use disposition::{DispositionInput, DispositionModel};
pub use limb_effects::{arm_condition, LimbEffectModel};
pub use gun_spread::{GunSpreadInputs, GunSpreadModel};
pub use vats::{VatsHitInput, VatsModel};
pub use derived::{DerivedInput, DerivedOutput, DerivedScope, DerivedStatFormula, RoundMode};
pub use fallout::{
    fnv_fo3_base_skill,
    fallout3_ruleset, fallout3_ruleset_with_gmst, fallout4_ruleset, fallout4_ruleset_with_gmst,
    falloutnv_ruleset, falloutnv_ruleset_with_gmst, melee_damage_config, MeleeDamageConfig,
};
pub use leveling::{LevelReward, LevelingModel};
pub use profile::{
    BarterModel, BedSleepRestore, CharacterRulesProfile, FurnitureOwnership, NpcHealthCurve, NpcStatModel, OverEncumberedRule,
    PerkEntryPointDialect, PriceFactorBarter, SkillLineBarter,
};
pub use regen::{
    magicka_regen_per_sec, pool_regen_tick_system, PoolRegenAccumulator, PoolRegenConfig,
    FATIGUE_REGEN_PER_SEC, MAGICKA_REGEN_BASE, MAGICKA_REGEN_WILLPOWER_COEFF, POOL_REGEN_DT,
};
pub use reputation::{
    affinity_band, affinity_passive_gain, affinity_reaction_delta, clamp_affinity, clamp_karma,
    karma_band, reputation_bump_points, AffinityBand, AffinityReaction, AffinityReactionSize,
    FactionRepThresholds, KarmaBand, ReputationSentiment, ReputationStanding,
    REPUTATION_BUMP_POINTS,
};
pub use resistance::{damage_multiplier, Affliction};
pub use ruleset::{CharacterRuleset, PlayerBaseWrite};
pub use fall::{FallModel, FallTracker};
pub use armor_rating::{weapon_resistance_factor, ArmorRatingModel};
pub use block::{BlockGuard, BlockModel};
pub use bow::{ArrowTrajectory, BowModel, DamageRule, DrawRule, ShotTraits, SpeedRule, WeaponClass};
pub use spell_cast::{EffectCostInput, EffectRange, SpellCastModel, Tier as SpellTier};
pub use stance::{SneakMovement, SneakSpeed, SneakSpeedSource, StanceModel};
pub use skill::{ResolvedSkill, SkillDef, SkillSet};
pub use skill_use::{
    skill_use_amount, ArmorHitSlot, SkillBank, SkillClass, SkillUseCosts, ARMOR_HIT_ATTEMPTS, OBLIVION_SKILL_AV_FIRST,
    OBLIVION_SKILL_AV_LAST, OBLIVION_SKILL_USE_VALUES, SKILL_USE_CAP,
};
pub use skyrim::{
    skyrim_ruleset, skyrim_skill_xp_between, skyrim_skill_xp_to_next, SKYRIM_POOL_BASE,
    SKYRIM_SKILL_USE_CURVE,
};
pub use tes::{
    oblivion_attribute_bonus, oblivion_fatigue_formulas, oblivion_health_formula,
    apply_oblivion_level_up_health, oblivion_health_gain_per_level, oblivion_magicka_formula, oblivion_ruleset,
};

#[cfg(test)]
mod tests {
    /// Regression for CHAR-D6-01 / #2958. The docstring above is the entry
    /// point every CHARAL contributor reads first, and it had drifted to
    /// covering 8 of 14 sub-modules — the five it omitted were the entire
    /// attribute/skill roster half *and* all three per-game family impls, so
    /// a reader working only from it would conclude the crate had no ruleset
    /// builders at all. Counting `pub mod` declarations against the
    /// docstring's own bullets (the `DBG_BITS` catalog-parity pattern, one
    /// crate over) makes that specific drift impossible to reintroduce: a
    /// new sub-module must be indexed, not merely declared.
    #[test]
    fn mod_docstring_indexes_every_sub_module() {
        let src = include_str!("mod.rs");
        let docstring: String = src
            .lines()
            .take_while(|line| line.starts_with("//!"))
            .collect::<Vec<_>>()
            .join("\n");
        let declared: Vec<&str> = src
            .lines()
            .filter_map(|line| line.strip_prefix("pub mod "))
            .filter_map(|rest| rest.strip_suffix(';'))
            .collect();
        assert_eq!(
            declared.len(),
            27,
            "sub-module count changed — {declared:?}"
        );
        for module in declared {
            assert!(
                docstring.contains(&format!("[`{module}`]")),
                "character::mod's docstring never mentions the `{module}` \
                 sub-module. Every `pub mod` needs an index entry: this \
                 docstring is the layer's entry point, and #2958 was five \
                 modules — including every ruleset builder — invisible from \
                 it while re-exported eleven lines below."
            );
        }
    }

    /// #4459 — the docstring once said Skyrim's builder was "not yet
    /// reachable" months after #3848 wired it, because the claim was
    /// test-invisible. Ban the stale phrasing outright: reachability
    /// claims now name the blocking issue ("deliberately blocked on …,
    /// #NNNN"), so the phrase reappearing means someone reintroduced an
    /// unversioned assertion of unreachability.
    #[test]
    fn mod_docstring_makes_no_unversioned_unreachable_claims() {
        let src = include_str!("mod.rs");
        let docstring: String = src
            .lines()
            .take_while(|line| line.starts_with("//!"))
            .collect::<Vec<_>>()
            .join("\n");
        assert!(
            !docstring.contains("not yet reachable"),
            "an unversioned 'not yet reachable' claim crept back into the \
             entry docstring — name the blocker and its issue instead"
        );
    }

    /// Regression for CHAR-D6-05 / #2962. `combat.rs` and `stealth.rs` held
    /// CHARAL-sourced constants outside every audit skill's declared scope —
    /// this docstring's "see also" pointer is one of the fixes that closed
    /// that blind spot. Source-inspection check (same pattern as
    /// `character::regen`'s doc-drift regressions) so a future edit can't
    /// silently drop the pointer.
    #[test]
    fn mod_docstring_points_at_the_charal_adjacent_siblings() {
        let src = include_str!("mod.rs");
        assert!(
            src.contains("crate::combat") && src.contains("crate::stealth"),
            "character::mod's docstring must keep pointing at crate::combat \
             and crate::stealth as CHARAL-adjacent siblings (#2962) — without \
             it neither module is discoverable from the layer's own entry \
             point"
        );
    }
}
