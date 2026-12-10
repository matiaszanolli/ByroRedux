//! Classic Oblivion combat-damage formulas and their load-order settings.
//!
//! [`crate::character::BowModel`] uses [`OblivionDamageSettings`] to derive
//! arrow damage from Agility, Marksman, Luck, and Fatigue. The spell-cast
//! model shares the default Luck coefficients. Melee attack resolution in
//! `byroredux/src/combat.rs` uses equipped-weapon or creature damage and a flat
//! unarmed fallback. The Hand-to-Hand formula is covered by tests.
//!
//! Source: UESP *Oblivion:The Complete Damage Formula*, *Oblivion:Blade*,
//! and *Oblivion:Blunt* (`docs/engine/charal-oblivion-ruleset.md`).

use crate::character::gmst::finite_or;

/// #7199 — the settings of Oblivion's weapon and Hand-to-Hand damage, each the load order's `GMST` over its
/// documented default (UESP *Oblivion:The Complete Damage Formula*, "Modifiable Settings"; the Luck pair is the CS
/// wiki's *Effective Skill Level*, `fActorLuckSkillMult` / `iActorLuckSkillBase`; the Fatigue pair the CS wiki's
/// *Fatigue Game Settings*, `fFatigueBase` / `fFatigueMult`). `Oblivion.esm` authors most of them, so a rebalance
/// mod retunes them; [`Self::with_gmst`] reads them all, and the spell-cast row takes its Luck defaults from here,
/// so the effective skill has one home.
///
/// ```text
/// ModifiedSkill = Skill + fActorLuckSkillMult * Luck + iActorLuckSkillBase              (0.4, -20: Skill + 0.4 (Luck - 50))
/// WeaponDamage  = Base * fDamageWeaponMult * (fDamageStrengthBase + Attribute / 100 * fDamageStrengthMult)
///                      * (fDamageSkillBase + ModifiedSkill / 100 * fDamageSkillMult)
///                      * (fDamageWeaponConditionBase + Health / BaseHealth * fDamageWeaponConditionMult)
/// FatigueFactor = fFatigueBase - fFatigueMult * (1 - Fatigue / MaxFatigue)                (1, 0.5: (Fatigue / Max + 1) / 2)
/// HandHealth    = fHandHealthMin + (fHandHealthMax - fHandHealthMin)
///                 * (fHandDamageStrengthBase + Strength / 100 * fHandDamageStrengthMult)
///                 * (fHandDamageSkillBase + ModifiedSkill / 100 * fHandDamageSkillMult)
/// HandFatigue   = fHandFatigueDamageBase + HandHealth * fHandFatigueDamageMult
/// ```
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct OblivionDamageSettings {
    /// `fActorLuckSkillMult` (0.4).
    pub luck_skill_mult: f32,
    /// `iActorLuckSkillBase` (-20).
    pub luck_skill_base: f32,
    /// `fDamageWeaponMult` (0.5).
    pub weapon_mult: f32,
    /// `fDamageStrengthBase` (0.75).
    pub strength_base: f32,
    /// `fDamageStrengthMult` (0.5, per 100 points).
    pub strength_mult: f32,
    /// `fDamageSkillBase` (0.2).
    pub skill_base: f32,
    /// `fDamageSkillMult` (1.5, per 100 points).
    pub skill_mult: f32,
    /// `fDamageWeaponConditionBase` (0.5).
    pub condition_base: f32,
    /// `fDamageWeaponConditionMult` (0.5).
    pub condition_mult: f32,
    /// `fFatigueBase` (1.0).
    pub fatigue_base: f32,
    /// `fFatigueMult` (0.5).
    pub fatigue_mult: f32,
    /// `fHandHealthMin` (1).
    pub hand_health_min: f32,
    /// `fHandHealthMax` (15).
    pub hand_health_max: f32,
    /// `fHandDamageStrengthBase` (0).
    pub hand_strength_base: f32,
    /// `fHandDamageStrengthMult` (0.75, per 100 points).
    pub hand_strength_mult: f32,
    /// `fHandDamageSkillBase` (0).
    pub hand_skill_base: f32,
    /// `fHandDamageSkillMult` (1, per 100 points).
    pub hand_skill_mult: f32,
    /// `fHandFatigueDamageBase` (1).
    pub hand_fatigue_base: f32,
    /// `fHandFatigueDamageMult` (0.5).
    pub hand_fatigue_mult: f32,
}

impl OblivionDamageSettings {
    /// The documented defaults (UESP *Oblivion:The Complete Damage Formula*; CS wiki).
    pub const OBLIVION: Self = Self {
        luck_skill_mult: 0.4,
        luck_skill_base: -20.0,
        weapon_mult: 0.5,
        strength_base: 0.75,
        strength_mult: 0.5,
        skill_base: 0.2,
        skill_mult: 1.5,
        condition_base: 0.5,
        condition_mult: 0.5,
        fatigue_base: 1.0,
        fatigue_mult: 0.5,
        hand_health_min: 1.0,
        hand_health_max: 15.0,
        hand_strength_base: 0.0,
        hand_strength_mult: 0.75,
        hand_skill_base: 0.0,
        hand_skill_mult: 1.0,
        hand_fatigue_base: 1.0,
        hand_fatigue_mult: 0.5,
    };

    /// The settings with each one the load order authors replacing its default. A non-finite value is ignored.
    #[must_use]
    pub fn with_gmst(self, gmst: impl Fn(&str) -> Option<f32>) -> Self {
        Self {
            luck_skill_mult: finite_or(&gmst, "fActorLuckSkillMult", self.luck_skill_mult),
            luck_skill_base: finite_or(&gmst, "iActorLuckSkillBase", self.luck_skill_base),
            weapon_mult: finite_or(&gmst, "fDamageWeaponMult", self.weapon_mult),
            strength_base: finite_or(&gmst, "fDamageStrengthBase", self.strength_base),
            strength_mult: finite_or(&gmst, "fDamageStrengthMult", self.strength_mult),
            skill_base: finite_or(&gmst, "fDamageSkillBase", self.skill_base),
            skill_mult: finite_or(&gmst, "fDamageSkillMult", self.skill_mult),
            condition_base: finite_or(&gmst, "fDamageWeaponConditionBase", self.condition_base),
            condition_mult: finite_or(&gmst, "fDamageWeaponConditionMult", self.condition_mult),
            fatigue_base: finite_or(&gmst, "fFatigueBase", self.fatigue_base),
            fatigue_mult: finite_or(&gmst, "fFatigueMult", self.fatigue_mult),
            hand_health_min: finite_or(&gmst, "fHandHealthMin", self.hand_health_min),
            hand_health_max: finite_or(&gmst, "fHandHealthMax", self.hand_health_max),
            hand_strength_base: finite_or(&gmst, "fHandDamageStrengthBase", self.hand_strength_base),
            hand_strength_mult: finite_or(&gmst, "fHandDamageStrengthMult", self.hand_strength_mult),
            hand_skill_base: finite_or(&gmst, "fHandDamageSkillBase", self.hand_skill_base),
            hand_skill_mult: finite_or(&gmst, "fHandDamageSkillMult", self.hand_skill_mult),
            hand_fatigue_base: finite_or(&gmst, "fHandFatigueDamageBase", self.hand_fatigue_base),
            hand_fatigue_mult: finite_or(&gmst, "fHandFatigueDamageMult", self.hand_fatigue_mult),
        }
    }

    /// Oblivion's combat-time **Luck-chained effective skill**: `Skill + fActorLuckSkillMult × Luck +
    /// iActorLuckSkillBase` (`Skill + 0.4 × (Luck − 50)` at the defaults). The weapon and Hand-to-Hand methods
    /// share this calculation. Each caller applies its own clamp where the formula specifies one.
    #[must_use]
    pub fn modified_skill(&self, skill: f32, luck: f32) -> f32 {
        skill + self.luck_skill_mult * luck + self.luck_skill_base
    }

    /// The shared Blade/Blunt/Marksman weapon-damage multiplier: `fDamageWeaponMult × (fDamageStrengthBase +
    /// Attribute/100 × fDamageStrengthMult) × (fDamageSkillBase + ModifiedSkill/100 × fDamageSkillMult)` —
    /// `0.5 × (0.75 + 0.005·Attribute) × (0.2 + 0.015·ModifiedSkill)` at the defaults.
    ///
    /// `Attribute` is Strength for Blade/Blunt, Agility for Marksman; `weapon_skill` is the governing weapon-type skill.
    /// Both `Attribute` and the Luck-chained [`Self::modified_skill`] are clamped to `[0, 100]` before use — UESP
    /// states this explicitly ("Attribute and ModifiedSkill are constrained between 0 and 100"). The caller multiplies
    /// this by `BaseWeaponDamage` and by [`Self::condition_factor`], **not** by the raw condition ratio (#6762).
    #[must_use]
    pub fn weapon_multiplier(&self, attribute: f32, weapon_skill: f32, luck: f32) -> f32 {
        let attribute = attribute.clamp(0.0, 100.0);
        let skill = self.modified_skill(weapon_skill, luck).clamp(0.0, 100.0);
        self.weapon_mult
            * (self.strength_base + attribute / 100.0 * self.strength_mult)
            * (self.skill_base + skill / 100.0 * self.skill_mult)
    }

    /// The attacker's Fatigue factor: `fFatigueBase − fFatigueMult × (1 − Fatigue / MaxFatigue)` —
    /// `(fraction + 1) / 2` at the defaults. `fraction` is passed as the caller reads it.
    #[must_use]
    pub fn fatigue_factor(&self, fraction: f32) -> f32 {
        self.fatigue_base - self.fatigue_mult * (1.0 - fraction)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const DEFAULT: OblivionDamageSettings = OblivionDamageSettings::OBLIVION;

    #[test]
    fn modified_skill_is_skill_at_luck_fifty() {
        // Luck 50 is the formula's neutral point — no adjustment either way.
        assert_eq!(DEFAULT.modified_skill(40.0, 50.0), 40.0);
        // Luck 100 → +20; Luck 0 → −20.
        assert_eq!(DEFAULT.modified_skill(40.0, 100.0), 60.0);
        assert_eq!(DEFAULT.modified_skill(40.0, 0.0), 20.0);
    }

    #[test]
    fn weapon_damage_multiplier_matches_hand_derivation() {
        // STR 0, Skill 0, Luck 50 → 0.5×0.75×0.2 = 0.075 (the bias term
        // recorded in charal-oblivion-ruleset.md's bilinear expansion).
        assert!((DEFAULT.weapon_multiplier(0.0, 0.0, 50.0) - 0.075).abs() < 1e-6);
        // STR 100, Skill 100, Luck 50 → 0.5×1.25×1.7 = 1.0625.
        assert!((DEFAULT.weapon_multiplier(100.0, 100.0, 50.0) - 1.0625).abs() < 1e-6);
        // The Fatigue factor at its end: (fraction + 1) / 2.
        assert_eq!((DEFAULT.fatigue_factor(0.0), DEFAULT.fatigue_factor(1.0)), (0.5, 1.0));
    }

    #[test]
    fn weapon_damage_multiplier_luck_chains_into_skill() {
        // Skill 50 with Luck 100 (ModifiedSkill 70) must out-damage the same
        // Skill 50 at Luck 50 (ModifiedSkill 50) — Luck strictly helps here.
        let low_luck = DEFAULT.weapon_multiplier(50.0, 50.0, 50.0);
        let high_luck = DEFAULT.weapon_multiplier(50.0, 50.0, 100.0);
        assert!(high_luck > low_luck);
    }

    #[test]
    fn weapon_damage_multiplier_clamps_inputs_past_100() {
        // Attribute/ModifiedSkill are stated to be constrained to [0,100];
        // pushing either past 100 must not out-scale the capped value.
        let capped = DEFAULT.weapon_multiplier(100.0, 100.0, 100.0);
        let overdriven = DEFAULT.weapon_multiplier(200.0, 200.0, 100.0);
        assert_eq!(capped, overdriven);
    }
}
