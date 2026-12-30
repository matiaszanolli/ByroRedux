//! Fallout: New Vegas gun spread (PERK-HOOK-014, #8142).
//!
//! The FNV player-spread formula (Gun Spread Formula (New Vegas), GECK wiki / Fallout wiki):
//!
//! ```text
//! PlayerSpread before CGS = max[fMinGunSpreadValue,
//!     SkillBonusMultiplier * (UnaimedPenalty + MovementPenalty / ModifyAimingMoveSpeed
//!         + StandingPenalty + ArmConditionPenalty + StrReqPenalty + SkillReqPenalty)]
//! PlayerSpread = Calculate Gun Spread (PlayerSpread before CGS)
//! FinalSpread = (PlayerSpread + WeaponMinSpread) * 0.0175
//! ```
//!
//! The settings below are FNV's documented defaults; a load order's authored GMSTs override them via
//! [`GunSpreadModel::with_gmst`]. The per-shot movement/aim/arm facts are [`GunSpreadInputs`]. The `Calculate Gun
//! Spread` perk hook (34) is composed by the caller after [`GunSpreadModel::player_spread_before_cgs`], so it can
//! lower the result under `fMinGunSpreadValue` as the source says.

use super::gmst::{finite_or, non_negative_or};

/// `GunSpreadModel` — the FNV spread settings and the degrees-to-radians factor from the final formula.
#[derive(Debug, Clone, Copy, PartialEq)]
#[cfg_attr(feature = "inspect", derive(serde::Serialize, serde::Deserialize))]
pub struct GunSpreadModel {
    /// `fRunningSpreadPenalty` (0.2).
    pub running_penalty: f32,
    /// `fStandingSpreadPenalty` (0.1).
    pub standing_penalty: f32,
    /// `fUnaimedSpreadPenalty` (0.2).
    pub unaimed_penalty: f32,
    /// `fWalkingSpreadPenalty` (0.1).
    pub walking_penalty: f32,
    /// `fCrippledArm1HSpreadPenalty` (0.2).
    pub crippled_arm_1h_penalty: f32,
    /// `fCrippledArm2HSpreadPenalty` (0.4).
    pub crippled_arm_2h_penalty: f32,
    /// `fCrippledArms1HSpreadPenalty` (0.4).
    pub crippled_arms_1h_penalty: f32,
    /// `fCrippledArms2HSpreadPenalty` (0.6).
    pub crippled_arms_2h_penalty: f32,
    /// `fWobbleToSkillConversion` (0.5).
    pub wobble_to_skill: f32,
    /// `fMinGunSpreadValue` (0.01).
    pub min_gun_spread: f32,
    /// `fWeapStrengthReqPenalty` (0.025), per point of Strength under the weapon's requirement.
    pub strength_req_penalty: f32,
    /// `fWeapSkillReqPenalty` (0.01); vanilla's skill-shortfall formula uses `0.1 * fWeapStrengthReqPenalty`
    /// instead, and this field is kept for a modded setting but is not used by the vanilla-shaped formula.
    pub skill_req_penalty: f32,
    /// The source's final conversion factor (`0.0175`, degrees to radians in the FNV formula).
    pub degrees_to_radians: f32,
}

impl GunSpreadModel {
    /// The documented Fallout: New Vegas defaults (`https://fallout.wiki/wiki/Fallout:_New_Vegas_Weapon_Spread`).
    pub const FALLOUT_NEW_VEGAS: Self = Self {
        running_penalty: 0.2,
        standing_penalty: 0.1,
        unaimed_penalty: 0.2,
        walking_penalty: 0.1,
        crippled_arm_1h_penalty: 0.2,
        crippled_arm_2h_penalty: 0.4,
        crippled_arms_1h_penalty: 0.4,
        crippled_arms_2h_penalty: 0.6,
        wobble_to_skill: 0.5,
        min_gun_spread: 0.01,
        strength_req_penalty: 0.025,
        skill_req_penalty: 0.01,
        degrees_to_radians: 0.0175,
    };

    /// Resolve the model's settings against a load order's GMST lookup; missing or non-finite values keep the
    /// compiled default and negative penalties are refused.
    #[must_use]
    pub fn with_gmst(self, gmst: impl Fn(&str) -> Option<f32>) -> Self {
        Self {
            running_penalty: non_negative_or(&gmst, "fRunningSpreadPenalty", self.running_penalty),
            standing_penalty: non_negative_or(&gmst, "fStandingSpreadPenalty", self.standing_penalty),
            unaimed_penalty: non_negative_or(&gmst, "fUnaimedSpreadPenalty", self.unaimed_penalty),
            walking_penalty: non_negative_or(&gmst, "fWalkingSpreadPenalty", self.walking_penalty),
            crippled_arm_1h_penalty: non_negative_or(&gmst, "fCrippledArm1HSpreadPenalty", self.crippled_arm_1h_penalty),
            crippled_arm_2h_penalty: non_negative_or(&gmst, "fCrippledArm2HSpreadPenalty", self.crippled_arm_2h_penalty),
            crippled_arms_1h_penalty: non_negative_or(&gmst, "fCrippledArms1HSpreadPenalty", self.crippled_arms_1h_penalty),
            crippled_arms_2h_penalty: non_negative_or(&gmst, "fCrippledArms2HSpreadPenalty", self.crippled_arms_2h_penalty),
            wobble_to_skill: non_negative_or(&gmst, "fWobbleToSkillConversion", self.wobble_to_skill),
            min_gun_spread: non_negative_or(&gmst, "fMinGunSpreadValue", self.min_gun_spread),
            strength_req_penalty: non_negative_or(&gmst, "fWeapStrengthReqPenalty", self.strength_req_penalty),
            skill_req_penalty: non_negative_or(&gmst, "fWeapSkillReqPenalty", self.skill_req_penalty),
            degrees_to_radians: finite_or(&gmst, "fGunSpreadDegreesToRadians", self.degrees_to_radians),
        }
    }

    /// The `PlayerSpread before CGS` value: the FNV formula's `max(fMinGunSpreadValue, SkillBonusMultiplier *
    /// (UnaimedPenalty + MovementPenalty / max(1, ModifyAimingMoveSpeed) + StandingPenalty + ArmPenalty +
    /// StrengthRequirementPenalty))`.
    ///
    /// `strength_req` is the weapon's requirement *after* hook 53; `strength` is the actor's current Strength
    /// (capped at 10 for the shortfall, as the source states). `skill` is the weapon's associated skill (capped at
    /// 100). When the actor lacks the Strength/skill value the caller passes `strength_req`/`100` so no invented
    /// penalty applies.
    #[must_use]
    pub fn player_spread_before_cgs(&self, input: GunSpreadInputs) -> f32 {
        let unaimed = if input.aiming { 0.0 } else { self.unaimed_penalty };
        let movement_penalty = if input.moving {
            if input.running { self.running_penalty } else { self.walking_penalty }
        } else {
            0.0
        };
        let aiming_divisor = if input.aiming_move_speed.is_finite() {
            input.aiming_move_speed.max(1.0)
        } else {
            1.0
        };
        let movement = movement_penalty / aiming_divisor;
        let standing = if input.sneaking { 0.0 } else { self.standing_penalty };
        let arm = if input.one_handed {
            if input.left_arm_crippled && input.right_arm_crippled {
                self.crippled_arms_1h_penalty
            } else if input.right_arm_crippled {
                self.crippled_arm_1h_penalty
            } else {
                0.0
            }
        } else if input.left_arm_crippled && input.right_arm_crippled {
            self.crippled_arms_2h_penalty
        } else if input.left_arm_crippled || input.right_arm_crippled {
            self.crippled_arm_2h_penalty
        } else {
            0.0
        };
        let strength_shortfall = (input.strength_req - input.strength.clamp(0.0, 10.0)).max(0.0);
        let strength_penalty = strength_shortfall * self.strength_req_penalty;
        let skill_shortfall = (input.skill_req - input.skill.clamp(0.0, 100.0)).max(0.0);
        // The FNV source records the vanilla bug: the skill shortfall uses 0.1 * fWeapStrengthReqPenalty.
        let skill_penalty = skill_shortfall * 0.1 * self.strength_req_penalty;
        let skill_factor = 1.0 - self.wobble_to_skill * input.skill.clamp(0.0, 100.0) / 100.0;
        let player_spread = skill_factor
            * (unaimed + movement + standing + arm + strength_penalty + skill_penalty);
        if player_spread.is_finite() {
            player_spread.max(self.min_gun_spread)
        } else {
            self.min_gun_spread
        }
    }

    /// The final per-shot spread in radians: `(PlayerSpread + WeaponMinSpread) * 0.0175`, with the weapon's
    /// authored minimum spread in its own degrees-like units (the source uses the same factor for both terms).
    #[must_use]
    pub fn final_spread_radians(&self, player_spread: f32, weapon_min_spread: f32) -> f32 {
        let player = if player_spread.is_finite() { player_spread.max(0.0) } else { 0.0 };
        let weapon = if weapon_min_spread.is_finite() { weapon_min_spread.max(0.0) } else { 0.0 };
        ((player + weapon) * self.degrees_to_radians).max(0.0)
    }
}

/// The per-shot facts the FNV player-spread formula reads. All angles/penalties are in the formula's units
/// (the source's pre-conversion degrees-like values).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct GunSpreadInputs {
    /// Aiming down the sights (right mouse held with a firearm).
    pub aiming: bool,
    /// Any horizontal movement input held.
    pub moving: bool,
    /// Sprinting while moving.
    pub running: bool,
    /// Sneak stance held (`!isSneaking` adds the standing penalty).
    pub sneaking: bool,
    /// One-handed weapon (the FNV formula's 1H arm rules).
    pub one_handed: bool,
    pub left_arm_crippled: bool,
    pub right_arm_crippled: bool,
    /// The actor's weapon skill, capped at 100 by the formula.
    pub skill: f32,
    /// The actor's Strength, capped at 10 by the formula.
    pub strength: f32,
    /// The weapon's Strength requirement after hook 53.
    pub strength_req: f32,
    /// The weapon's skill requirement (0 when the record author no requirement).
    pub skill_req: f32,
    /// The composed `Modify Aiming Move Speed` value (hook 54), floored at 1 for the movement penalty divisor.
    pub aiming_move_speed: f32,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn base() -> GunSpreadInputs {
        GunSpreadInputs {
            aiming: true,
            moving: false,
            running: false,
            sneaking: false,
            one_handed: true,
            left_arm_crippled: false,
            right_arm_crippled: false,
            skill: 100.0,
            strength: 10.0,
            strength_req: 10.0,
            skill_req: 0.0,
            aiming_move_speed: 1.0,
        }
    }

    #[test]
    fn the_fnv_formula_composes_the_spread_terms() {
        let model = GunSpreadModel::FALLOUT_NEW_VEGAS;
        let aimed = model.player_spread_before_cgs(base());
        // Aimed, standing, healthy arms, skill 100, no requirement shortfall: only StandingPenalty remains,
        // weighted by the skill factor 1 - 0.5 * 100 / 100 = 0.5.
        assert!((aimed - 0.05).abs() < 1e-6, "aimed standing = {aimed}");
        let unaimed = model.player_spread_before_cgs(GunSpreadInputs { aiming: false, ..base() });
        assert!((unaimed - 0.15).abs() < 1e-6, "unaimed adds 0.2, skill factor 0.5: {unaimed}");
        let walking = model.player_spread_before_cgs(GunSpreadInputs { moving: true, ..base() });
        assert!((walking - 0.1).abs() < 1e-6, "walking adds 0.1 * 0.5: {walking}");
        let running = model.player_spread_before_cgs(GunSpreadInputs { moving: true, running: true, ..base() });
        assert!((running - 0.15).abs() < 1e-6, "running adds 0.2 * 0.5: {running}");
        let reduced = model.player_spread_before_cgs(GunSpreadInputs { aiming_move_speed: 2.0, moving: true, ..base() });
        assert!((reduced - 0.075).abs() < 1e-6, "hook 54 divides the movement penalty: {reduced}");
    }

    #[test]
    fn crippled_arms_strength_requirements_and_the_minimum_spread_follow_the_source() {
        let model = GunSpreadModel::FALLOUT_NEW_VEGAS;
        let crippled = model.player_spread_before_cgs(GunSpreadInputs { right_arm_crippled: true, ..base() });
        assert!((crippled - 0.15).abs() < 1e-6, "one-handed right arm adds 0.2 * 0.5: {crippled}");
        let two_handed = model.player_spread_before_cgs(GunSpreadInputs {
            one_handed: false,
            left_arm_crippled: true,
            ..base()
        });
        assert!((two_handed - 0.25).abs() < 1e-6, "two-handed one arm adds 0.4 * 0.5: {two_handed}");
        let weak = model.player_spread_before_cgs(GunSpreadInputs { strength: 4.0, strength_req: 8.0, ..base() });
        assert!((weak - 0.1).abs() < 1e-6, "4 missing Strength * 0.025 = 0.1; plus standing 0.1, * 0.5 = 0.1: {weak}");
        let floor = model.with_gmst(|name| (name == "fMinGunSpreadValue").then_some(0.5))
            .player_spread_before_cgs(GunSpreadInputs { skill: 100.0, sneaking: true, ..base() });
        assert!((floor - 0.5).abs() < 1e-6, "fMinGunSpreadValue floors the pre-CGS value: {floor}");
        assert!((model.final_spread_radians(0.1, 0.5) - 0.6 * 0.0175).abs() < 1e-6);
    }

    #[test]
    fn authored_gmst_values_override_and_negatives_are_refused() {
        let tuned = GunSpreadModel::FALLOUT_NEW_VEGAS.with_gmst(|name| match name {
            "fRunningSpreadPenalty" => Some(0.4),
            "fMinGunSpreadValue" => Some(0.02),
            "fStandingSpreadPenalty" => Some(-1.0),
            _ => None,
        });
        assert_eq!(tuned.running_penalty, 0.4);
        assert_eq!(tuned.min_gun_spread, 0.02);
        assert_eq!(tuned.standing_penalty, 0.1, "negative penalty refused");
    }
}
