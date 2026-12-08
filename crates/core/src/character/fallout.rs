//! Fallout-family [`CharacterRuleset`] builders (CHARAL).
//!
//! Encode the locked per-game derived-stat formulas — the coefficients are
//! engine-supplied constants (`docs/engine/charal-fo4-ruleset.md` +
//! `charal-fnv-fo3-ruleset.md`) — and resolve each stat's input/output AVIF
//! EditorIDs through `resolve`, which the loader backs with
//! `EsmIndex::actor_value_form_id`. A stat whose EditorID doesn't resolve is
//! **skipped** — the same resolve-or-skip contract as the population path, so
//! a game missing an AVIF degrades gracefully rather than panicking.
//!
//! The formula *shape* is code (engine knowledge); the FormIDs are AUTHORED
//! (resolved per load). Health / Action Points are flagged
//! [`player_only`](DerivedStatFormula::player_only) — NPCs ship baked values
//! or derive them differently; Carry Weight / Melee Damage / Critical Chance
//! / Unarmed Damage are actor-general. That justification is sourced for
//! Health (every game) and for FO4/FO76 Action Points (NPCs there read a
//! baked `DNAM` value) — but **not** for FO3/FNV Action Points, which is
//! `player_only` as a conservative, unsourced choice (#2937): the capture
//! document locks the FO3/FNV AP *formula* but never states its scope, and
//! FO4's "NPCs ship baked values" evidence is FO4-specific. See
//! [`fallout3_ruleset`]'s AP row for the reasoning. Critical Chance / Melee
//! Damage / Unarmed Damage were likewise an explicit, UNsourced `ActorGeneral`
//! choice (#4450) — since #5240, the GECK *Stats Tab — NPC* "Reported Stats"
//! page SOURCES crit ("Generally the same as the NPC's luck") and unarmed
//! ("Calculated from the Unarmed skill") as actor-general, is silent on AP
//! (corroborating #2937's conservative `player_only`), and says
//! "**Melee Damage: Not used.**" for NPCs — a conflict the code resolves
//! conservatively toward the status quo (actor-general) until an in-engine
//! check adjudicates it. All of it is pinned by
//! `fo3_fnv_geck_npc_page_scopes_the_shared_derived_rows`.
//!
//! FO3/FNV attach both the [`AttributeSet::FALLOUT`] SPECIAL roster and their
//! distinct [`SkillSet::FALLOUT3`] / [`SkillSet::FALLOUT_NV`] skill roster +
//! governing-SPECIAL map — the single source the population path
//! (`crates/plugin/.../actor_value_derive.rs`) now consumes for auto-calc base
//! values. FO4/FO76 genuinely have no skills, so they keep the empty roster.

use super::gmst::finite_or;
use super::attribute::{Attribute, AttributeSet};
use super::derived::{DerivedInput, DerivedStatFormula};
use super::leveling::LevelingModel;
use super::resistance::Affliction;
use super::ruleset::CharacterRuleset;
use super::skill::SkillSet;
use crate::ecs::resource::Resource;

#[inline]
fn av(form_id: u32) -> DerivedInput {
    DerivedInput::actor_value(form_id)
}

const LEVEL: DerivedInput = DerivedInput::LEVEL;

// The FO3 / FNV skill rule, `2 + 2·governing + ceil(Luck / 2)`: one source for
// the NPC auto-calc and the player's refreshed skills (#7805).
//
// #3173 — GMST authoring: the base is per-skill in vanilla
// (`fAVDSkill<DisplayName>Base`, keyed on the *display* name, all `2.0`) and is
// collapsed into the one constant here. `fAVDSkillPrimaryBonusMult` and
// `fAVDSkillLuckBonusMult` are geckwiki-documented but authored by neither
// `Fallout3.esm` nor `FalloutNV.esm`, so the two multipliers stay constants.
const SKILL_BASE: f32 = 2.0;
const SKILL_ATTR_MULT: f32 = 2.0;
const SKILL_LUCK_MULT: f32 = 0.5;

/// A skill's FO3 / FNV base for a governing SPECIAL and Luck.
pub fn fnv_fo3_base_skill(governing: f32, luck: f32) -> f32 {
    (SKILL_BASE + SKILL_ATTR_MULT * governing + SKILL_LUCK_MULT * luck).ceil()
}

/// [`fnv_fo3_base_skill`] as a derived row over the two actor values.
fn skill_formula(governing: u32, luck: u32) -> DerivedStatFormula {
    DerivedStatFormula::bilinear(
        av(governing),
        SKILL_ATTR_MULT,
        av(luck),
        SKILL_LUCK_MULT,
        0.0,
        SKILL_BASE,
    )
    .ceiled()
}

/// FO3/FNV player Health: `100 + fAVDHealthEnduranceMult·END +
/// fAVDHealthLevelMult·(Level − 1)`, folded into one bilinear row whose bias is
/// `100 − levelMult` (90 FO3 / 95 FNV). #6756 — both multipliers are authored
/// GMSTs (`level_mult` is the per-game vanilla fallback, 10 FO3 / 5 FNV); the
/// `100` is engine-supplied, no master authors it.
fn player_health<G: Fn(&str) -> Option<f32>>(
    endurance: DerivedInput,
    gmst: &G,
    vanilla_level_mult: f32,
) -> DerivedStatFormula {
    let level_mult = finite_or(gmst, "fAVDHealthLevelMult", vanilla_level_mult);
    DerivedStatFormula::bilinear(
        endurance,
        finite_or(gmst, "fAVDHealthEnduranceMult", 20.0),
        LEVEL,
        level_mult,
        0.0,
        100.0 - level_mult,
    )
    .player_only()
}

/// The six derived stats shared verbatim by FO3 and FNV. Carry Weight and
/// the two resistances are actor-general per the capture document; Critical
/// Chance, Melee Damage and Unarmed Damage ship `ActorGeneral` as an
/// explicit but UNsourced choice — no capture line states their scope
/// (#4450), the mirror of #2937's documented conservative `player_only` for
/// Action Points. Flipping any of the three is a reviewed edit: cite the
/// per-stat source in `charal-fnv-fo3-ruleset.md` and update the pinning
/// test.
fn add_fnv_fo3_shared<F: Fn(&str) -> Option<u32>, G: Fn(&str) -> Option<f32>>(
    rs: &mut CharacterRuleset,
    resolve: &F,
    gmst: &G,
) {
    // The player's skills follow SPECIAL (#7805). NPC skills are written once,
    // by the population path, from the same rule.
    if let Some(luck) = resolve(Attribute::Luck.editor_id()) {
        for skill in rs.skills.skills() {
            let Some(governing) = skill.governing else {
                continue;
            };
            if let (Some(out), Some(governing)) =
                (resolve(skill.editor_id), resolve(governing.editor_id()))
            {
                rs.push_player_skill(out, skill_formula(governing, luck));
            }
        }
    }
    let strength = resolve("Strength");
    // Carry Weight = fAVDCarryWeightsBase + fAVDCarryWeightMult·STR (150 + 10·STR).
    // #6756 — the masters spell the base `fAVDCarryWeightsBase` (with an `s`);
    // the FO4 setting is `fAVDCarryWeightBase`.
    if let (Some(out), Some(s)) = (resolve("CarryWeight"), strength) {
        rs.push_derived(
            out,
            DerivedStatFormula::affine(
                av(s),
                finite_or(gmst, "fAVDCarryWeightMult", 10.0),
                finite_or(gmst, "fAVDCarryWeightsBase", 150.0),
            ),
        );
    }
    // Melee Damage = fAVDMeleeDamageStrengthMult·STR (0.5·STR, additive bonus).
    if let (Some(out), Some(s)) = (resolve("MeleeDamage"), strength) {
        rs.push_derived(
            out,
            DerivedStatFormula::affine(
                av(s),
                finite_or(gmst, "fAVDMeleeDamageStrengthMult", 0.5),
                0.0,
            ),
        );
    }
    // Critical Chance = Luck·1 %, capped at 10 %. #2936 — on the 0–100
    // percentage scale, not the 0.0–1.0 fraction the source's "×1%" phrasing
    // could also read as. The Affliction resistances below use the same
    // 0–100 scale (`damage_multiplier`'s `/100.0` fixes it as CHARAL's one
    // percentage convention, see `derived.rs`'s module docs) — Critical
    // Chance used to be the one row transcribed as a fraction instead
    // (`0.01·Luck` capped `0.10`), silently 100x off any percentage-scale
    // reader with no way to tell from the table which convention applied.
    if let (Some(out), Some(l)) = (resolve("CritChance"), resolve("Luck")) {
        rs.push_derived(
            out,
            DerivedStatFormula::affine(av(l), 1.0, 0.0).capped(10.0),
        );
    }
    // Unarmed Damage = ceil(fAVDUnarmedDamageBase + fAVDUnarmedDamageMult·Unarmed)
    // = ceil((10 + Unarmed)/20) = ceil(0.5 + 0.05·Unarmed).
    if let (Some(out), Some(u)) = (resolve("UnarmedDamage"), resolve("Unarmed")) {
        rs.push_derived(
            out,
            DerivedStatFormula::affine(
                av(u),
                finite_or(gmst, "fAVDUnarmedDamageMult", 0.05),
                finite_or(gmst, "fAVDUnarmedDamageBase", 0.5),
            )
            .ceiled(),
        );
    }
    // Affliction-family resistances — FO3/FNV derived percentages
    // `(governing − 1)·k` (Radiation k=2 cap 85 %, Poison k=5 uncapped). The
    // coefficients live in the `Affliction` descriptors (single source); armor
    // / chems / perks layer on via the AV mods, not the base formula.
    for aff in Affliction::ALL {
        if let (Some(out), Some(gov)) = (
            resolve(aff.resist_editor_id),
            resolve(aff.governing_editor_id),
        ) {
            rs.push_derived(out, aff.fo3_fnv_resistance_formula(gov));
        }
    }
}

/// Per-game resolved AVIF id for the AVIF-backed additive Melee Damage row
/// (`STR × 0.5` on FO3/FNV) — a `Resource`, mirroring
/// [`super::regen::PoolRegenConfig`]'s "pre-resolve once at load, consume by
/// id at use-time" shape. `CharacterRuleset` only stores `(output_avif,
/// formula)` pairs post-construction (editor-id strings are deliberately
/// discarded — Dimension 1's "output keys are AVIF FormIDs in global space"
/// invariant), so a combat-time consumer needs its own copy of the id to
/// look the row back up with [`CharacterRuleset::derived_value`].
///
/// #3092 — the combat consumer of this (`byroredux/src/combat.rs`'s
/// `attack_damage`) adds the resolved value as a bonus on top of weapon/
/// unarmed damage, matching the capture document's "additive bonus to Melee
/// Weapon damage" wording — it does not replace the flat baseline the way a
/// literal reading of "route through CharacterRuleset, falling back to
/// UNARMED_DAMAGE" might suggest; the source is explicit that this is an
/// addition, not a substitution.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MeleeDamageConfig {
    pub melee_damage_avif: u32,
}

impl Resource for MeleeDamageConfig {}

/// Resolve [`MeleeDamageConfig`] — `None` is not an error, just "this game
/// authors no `MeleeDamage` AVIF" (FO4, TES; see [`fallout4_ruleset`]'s
/// docstring for why FO4 has none), the same resolve-or-skip contract every
/// `push_derived` call in this module already uses. Deliberately has no
/// per-game branch: whether this resolves is entirely a function of what the
/// loaded master authors, not of which game it is (CHARAL doctrine — the
/// per-game seam is data, not a branch in a consumer).
#[must_use]
pub fn melee_damage_config<F: Fn(&str) -> Option<u32>>(resolve: F) -> Option<MeleeDamageConfig> {
    resolve("MeleeDamage").map(|melee_damage_avif| MeleeDamageConfig { melee_damage_avif })
}

/// FO4 — SPECIAL-only (no skills). Health/AP player-only (NPCs ship baked
/// `DNAM`); Carry Weight actor-general. The Strength melee multiplier is a
/// combat-use formula rather than an AVIF-backed derived row: vanilla FO4
/// authors no `MeleeDamage` AVIF to key such a row.
pub fn fallout4_ruleset<F: Fn(&str) -> Option<u32>>(resolve: F) -> CharacterRuleset {
    fallout4_ruleset_with_gmst(resolve, |_| None)
}

/// [`fallout4_ruleset`] with the load order's authored `fAVD*` GMSTs overlaid
/// on the vanilla coefficients (#6756). Health has no authored setting on the
/// FO4 pages, so it stays compiled in.
pub fn fallout4_ruleset_with_gmst<F, G>(resolve: F, gmst: G) -> CharacterRuleset
where
    F: Fn(&str) -> Option<u32>,
    G: Fn(&str) -> Option<f32>,
{
    let mut rs = CharacterRuleset::new(LevelingModel::FO4).with_attributes(AttributeSet::FALLOUT);
    let strength = resolve("Strength");
    // Health = floor(77.5 + 4.5·END + 2.5·L + 0.5·L·END). The floor is the
    // Endurance (FO4) page's `TotalHP = floor(…)`; the Health page's worked
    // example (93.5, shown as 93) leaves open whether the stored value is the
    // float — a 0.5 HP difference where END and L are both even, unadjudicated (#6432).
    if let (Some(out), Some(e)) = (resolve("Health"), resolve("Endurance")) {
        rs.push_derived(
            out,
            DerivedStatFormula::bilinear(av(e), 4.5, LEVEL, 2.5, 0.5, 77.5)
                .floored()
                .player_only(),
        );
    }
    // Action Points = fAVDActionPointsBase + fAVDActionPointsMult·AGI (60 + 10·AGI).
    if let (Some(out), Some(a)) = (resolve("ActionPoints"), resolve("Agility")) {
        rs.push_derived(
            out,
            DerivedStatFormula::affine(
                av(a),
                finite_or(&gmst, "fAVDActionPointsMult", 10.0),
                finite_or(&gmst, "fAVDActionPointsBase", 60.0),
            )
            .player_only(),
        );
    }
    // Carry Weight = fAVDCarryWeightBase + fAVDCarryWeightMult·STR (200 + 10·STR).
    if let (Some(out), Some(s)) = (resolve("CarryWeight"), strength) {
        rs.push_derived(
            out,
            DerivedStatFormula::affine(
                av(s),
                finite_or(&gmst, "fAVDCarryWeightMult", 10.0),
                finite_or(&gmst, "fAVDCarryWeightBase", 200.0),
            ),
        );
    }
    rs
}

/// FO3 — Health `90 + 20·END + 10·L` (player, sourced), AP `65 + 2·AGI` cap
/// 85 (player — **scope unsourced**, see the `player_only()` call site),
/// + the shared skill-based stats.
pub fn fallout3_ruleset<F: Fn(&str) -> Option<u32>>(resolve: F) -> CharacterRuleset {
    fallout3_ruleset_with_gmst(resolve, |_| None)
}

/// [`fallout3_ruleset`] with the load order's authored `fAVD*` GMSTs overlaid
/// on the vanilla coefficients (#6756).
pub fn fallout3_ruleset_with_gmst<F, G>(resolve: F, gmst: G) -> CharacterRuleset
where
    F: Fn(&str) -> Option<u32>,
    G: Fn(&str) -> Option<f32>,
{
    let mut rs = CharacterRuleset::new(LevelingModel::FO3)
        .with_attributes(AttributeSet::FALLOUT)
        .with_skills(SkillSet::FALLOUT3);
    if let (Some(out), Some(e)) = (resolve("Health"), resolve("Endurance")) {
        rs.push_derived(
            out,
            player_health(av(e), &gmst, 10.0),
        );
    }
    if let (Some(out), Some(a)) = (resolve("ActionPoints"), resolve("Agility")) {
        rs.push_derived(
            out,
            DerivedStatFormula::affine(
                av(a),
                finite_or(&gmst, "fAVDActionPointsMult", 2.0),
                finite_or(&gmst, "fAVDActionPointsBase", 65.0),
            )
                .capped(85.0)
                // #2937 — `player_only()` here is UNSOURCED, unlike Health's
                // above. `charal-fnv-fo3-ruleset.md`'s derived-stat table
                // annotates scope on its locked rows (Health "(player)"
                // (#5342) and Health (NPC) separately, Carry Weight
                // "(actor-general)") but gives
                // Action Points none; its prose only ties the formula to the
                // `fAVDActionPoints{Base,Mult}` GMST family FO3/FNV share
                // with FO4/FO76, never states NPC scope. FO4's own
                // `player_only()` above IS sourced (NPCs there read a baked
                // `DNAM` AP value) — that evidence is FO4-specific and does
                // not carry over. Kept player_only as the conservative
                // choice (an absent AV reads 0.0, so this never
                // over-computes an NPC's AP) rather than guessing
                // ActorGeneral off the `fAVD`-prefix heuristic with no
                // citation backing it for these two games specifically.
                // #6436 — one weak lead exists: GECK *fAVDActionPointsBase*
                // ("base amount of action points available to an actor") and
                // *fAVDActionPointsMult* ("how many additional action points
                // an actor has") word the formula per actor, while *Stats Tab
                // — NPC* lists no AP (#5240). Not conclusive, so the scope
                // stays player_only pending an engine-side check; the AP regen
                // lane does not contradict it (NPCs carry no AP AV).
                .player_only(),
        );
    }
    add_fnv_fo3_shared(&mut rs, &resolve, &gmst);
    rs
}

/// FNV — Health `95 + 20·END + 5·L` (player, sourced), AP `65 + 3·AGI` cap
/// 95 (player — **scope unsourced**, see [`fallout3_ruleset`]'s AP row for
/// why), + the shared skill-based stats.
pub fn falloutnv_ruleset<F: Fn(&str) -> Option<u32>>(resolve: F) -> CharacterRuleset {
    falloutnv_ruleset_with_gmst(resolve, |_| None)
}

/// [`falloutnv_ruleset`] with the load order's authored `fAVD*` GMSTs overlaid
/// on the vanilla coefficients (#6756).
pub fn falloutnv_ruleset_with_gmst<F, G>(resolve: F, gmst: G) -> CharacterRuleset
where
    F: Fn(&str) -> Option<u32>,
    G: Fn(&str) -> Option<f32>,
{
    let mut rs = CharacterRuleset::new(LevelingModel::FNV)
        .with_attributes(AttributeSet::FALLOUT)
        .with_skills(SkillSet::FALLOUT_NV);
    if let (Some(out), Some(e)) = (resolve("Health"), resolve("Endurance")) {
        rs.push_derived(out, player_health(av(e), &gmst, 5.0));
    }
    if let (Some(out), Some(a)) = (resolve("ActionPoints"), resolve("Agility")) {
        rs.push_derived(
            out,
            DerivedStatFormula::affine(
                av(a),
                finite_or(&gmst, "fAVDActionPointsMult", 3.0),
                finite_or(&gmst, "fAVDActionPointsBase", 65.0),
            )
                .capped(95.0)
                // #2937 — see fallout3_ruleset's AP row: scope unsourced,
                // chosen conservatively.
                .player_only(),
        );
    }
    add_fnv_fo3_shared(&mut rs, &resolve, &gmst);
    rs
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::character::DerivedScope;
    use crate::ecs::components::ActorValues;

    /// Stand-in EditorID → FormID resolver covering every AV the builders ask
    /// for (what the loader gets from the parsed AVIF set).
    fn full(id: &str) -> Option<u32> {
        Some(match id {
            "Strength" => 0x05,
            "Endurance" => 0x07,
            "Agility" => 0x0A,
            "Luck" => 0x0B,
            "Unarmed" => 0x2C,
            "Health" => 0x2C9,
            "ActionPoints" => 0x2D0,
            "CarryWeight" => 0x2D1,
            "MeleeDamage" => 0x2D2,
            "CritChance" => 0x2D3,
            "UnarmedDamage" => 0x2D4,
            "RadResist" => 0x2D5,
            "PoisonResist" => 0x2D6,
            _ => return None,
        })
    }

    /// FO4's authored AVIF set is the shared fixture minus `MeleeDamage`.
    fn fo4_full(id: &str) -> Option<u32> {
        (id != "MeleeDamage").then(|| full(id)).flatten()
    }

    /// Regression for #3092. `MeleeDamageConfig` must resolve on FO3/FNV's
    /// AVIF set (they author `MeleeDamage`) and must NOT resolve on FO4's
    /// (it doesn't) — deliberately checked via the same `resolve` closures
    /// the rulesets themselves use, with no game-identity branch in
    /// `melee_damage_config` itself.
    #[test]
    fn melee_damage_config_resolves_only_where_the_avif_is_authored() {
        assert_eq!(
            melee_damage_config(full),
            Some(MeleeDamageConfig {
                melee_damage_avif: 0x2D2
            })
        );
        assert_eq!(
            melee_damage_config(fo4_full),
            None,
            "vanilla FO4 authors no MeleeDamage AVIF (#3093)"
        );
    }

    #[test]
    fn fo4_ruleset_evaluates_and_scopes() {
        let rs = fallout4_ruleset(fo4_full);
        assert_eq!(
            rs.derived_row_len(),
            3,
            "Health, AP, CarryWeight; FO4 authors no MeleeDamage AVIF"
        );
        let avs = ActorValues::from_pairs([(0x05, 7.0), (0x07, 5.0), (0x0A, 6.0)]);
        assert_eq!(rs.derived_value(0x2C9, &avs, 1), Some(105.0)); // Health floor(105)
        assert_eq!(rs.derived_value(0x2D0, &avs, 1), Some(120.0)); // AP 60 + 10·6
        assert_eq!(rs.derived_value(0x2D1, &avs, 1), Some(270.0)); // CW 200 + 10·7
                                                                   // Scopes: Health player-only; Carry Weight actor-general.
        assert_eq!(
            rs.derived_formula(0x2C9).unwrap().scope,
            DerivedScope::PlayerOnly
        );
        assert_eq!(
            rs.derived_formula(0x2D1).unwrap().scope,
            DerivedScope::ActorGeneral
        );
    }

    /// #7200 — a NaN or infinite authored `fAVD*` setting is ignored, so every
    /// derived row keeps its vanilla coefficient instead of reading 0 or infinity.
    #[test]
    fn a_non_finite_favd_setting_keeps_its_vanilla_coefficient() {
        // STR 6, END 5, AGI 4, Unarmed 50, level 3.
        let avs = ActorValues::from_pairs([(0x05, 6.0), (0x07, 5.0), (0x0A, 4.0), (0x2C, 50.0)]);
        let vanilla = falloutnv_ruleset_with_gmst(full, |_| None);
        for bad in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
            let corrupt = falloutnv_ruleset_with_gmst(full, move |name: &str| name.starts_with("fAVD").then_some(bad));
            for output in [0x2C9, 0x2D0, 0x2D1, 0x2D2, 0x2D4] {
                assert_eq!(corrupt.derived_value(output, &avs, 3), vanilla.derived_value(output, &avs, 3), "{bad} on {output:#x}");
            }
        }
    }

    /// #6756 — every authored `fAVD*` coefficient reaches its derived row, and
    /// a load order that authors none (or a synthetic fixture) keeps vanilla.
    #[test]
    fn retuned_favd_gmsts_reach_the_derived_rows() {
        let retuned = |name: &str| -> Option<f32> {
            Some(match name {
                "fAVDCarryWeightsBase" => 300.0,
                "fAVDCarryWeightBase" => 400.0,
                "fAVDCarryWeightMult" => 20.0,
                "fAVDActionPointsBase" => 80.0,
                "fAVDActionPointsMult" => 5.0,
                "fAVDHealthEnduranceMult" => 30.0,
                "fAVDHealthLevelMult" => 8.0,
                "fAVDMeleeDamageStrengthMult" => 1.0,
                "fAVDUnarmedDamageBase" => 2.0,
                "fAVDUnarmedDamageMult" => 0.1,
                _ => return None,
            })
        };
        // STR 6, END 5, AGI 4, Unarmed 50, level 3.
        let avs = ActorValues::from_pairs([
            (0x05, 6.0),
            (0x07, 5.0),
            (0x0A, 4.0),
            (0x2C, 50.0),
        ]);
        let fnv = falloutnv_ruleset_with_gmst(full, retuned);
        // Health = (100 - 8) + 30·5 + 8·3 = 92 + 150 + 24.
        assert_eq!(fnv.derived_value(0x2C9, &avs, 3), Some(266.0));
        assert_eq!(fnv.derived_value(0x2D0, &avs, 3), Some(95.0)); // AP 80 + 5·4 = 100, FNV cap 95
        assert_eq!(fnv.derived_value(0x2D1, &avs, 3), Some(420.0)); // CW 300 + 20·6
        assert_eq!(fnv.derived_value(0x2D2, &avs, 3), Some(6.0)); // Melee 1.0·6
        assert_eq!(fnv.derived_value(0x2D4, &avs, 3), Some(7.0)); // ceil(2 + 0.1·50)

        let fo3 = fallout3_ruleset_with_gmst(full, retuned);
        assert_eq!(fo3.derived_value(0x2D1, &avs, 3), Some(420.0));

        // FO4 reads the singular `fAVDCarryWeightBase` spelling.
        let fo4 = fallout4_ruleset_with_gmst(fo4_full, retuned);
        assert_eq!(fo4.derived_value(0x2D1, &avs, 1), Some(520.0)); // 400 + 20·6
        assert_eq!(fo4.derived_value(0x2D0, &avs, 1), Some(100.0)); // 80 + 5·4

        // No authored settings → today's vanilla numbers, row for row.
        let none = |_: &str| -> Option<f32> { None };
        for (with, plain) in [
            (falloutnv_ruleset_with_gmst(full, none), falloutnv_ruleset(full)),
            (fallout3_ruleset_with_gmst(full, none), fallout3_ruleset(full)),
            (fallout4_ruleset_with_gmst(fo4_full, none), fallout4_ruleset(fo4_full)),
        ] {
            for out in 0x2C9..=0x2D6 {
                assert_eq!(
                    with.derived_value(out, &avs, 4),
                    plain.derived_value(out, &avs, 4)
                );
            }
        }
    }

    /// #2937 — FO3/FNV Action Points is `player_only` as a deliberate but
    /// UNsourced conservative choice (see `fallout3_ruleset`'s AP row and
    /// the module docs), unlike Health's player-only scope, which the
    /// capture document's `Health (player)` row states (#5342 restored
    /// it). Pin the current, chosen behavior so a
    /// future edit that silently flips it to `ActorGeneral` (or the reverse
    /// on FO4/FO76) is a deliberate, reviewed change, not an accident.
    #[test]
    fn fo3_fnv_action_points_scope_is_player_only_pending_a_source() {
        let fo3 = fallout3_ruleset(full);
        let fnv = falloutnv_ruleset(full);
        assert_eq!(
            fo3.derived_formula(0x2D0).unwrap().scope,
            DerivedScope::PlayerOnly
        );
        assert_eq!(
            fnv.derived_formula(0x2D0).unwrap().scope,
            DerivedScope::PlayerOnly
        );
    }

    /// #4450 → #5240 — the shared derived rows' scopes, now cited per stat
    /// from the GECK *Stats Tab — NPC* "Reported Stats" page: crit
    /// ("Generally the same as the NPC's luck") and unarmed ("Calculated
    /// from the Unarmed skill") are SOURCED `ActorGeneral`; Melee Damage's
    /// "**Not used.**" line is an unadjudicated conflict — one reading makes
    /// the AV player-only, the other takes it as the dialog field being
    /// inert — so the code keeps `ActorGeneral` until an xNVSE
    /// `ActorValueOwner` check or an in-game NPC melee measurement settles
    /// it. Pin the chosen behavior so a silent flip — in either direction —
    /// is a deliberate, reviewed change accompanied by a per-stat citation
    /// in `charal-fnv-fo3-ruleset.md`.
    #[test]
    fn fo3_fnv_geck_npc_page_scopes_the_shared_derived_rows() {
        for rs in [fallout3_ruleset(full), falloutnv_ruleset(full)] {
            for out in [0x2D2, 0x2D3, 0x2D4] {
                assert_eq!(
                    rs.derived_formula(out).unwrap().scope,
                    DerivedScope::ActorGeneral,
                    "{out:#06X}'s ActorGeneral scope is cited for crit/unarmed (#5240) \
                     and deliberately retained under an unadjudicated conflict for \
                     melee damage; flipping any of them is a reviewed edit"
                );
            }
        }
    }

    #[test]
    fn fnv_and_fo3_share_skill_stats_but_differ_on_health_ap() {
        let fnv = falloutnv_ruleset(full);
        let fo3 = fallout3_ruleset(full);
        // Six shared stats, Health, AP and the one skill the fixture resolves.
        assert_eq!(fnv.derived_row_len(), 9);
        assert_eq!(fo3.derived_row_len(), 9);
        let avs = ActorValues::from_pairs([
            (0x07, 5.0),  // END
            (0x0A, 5.0),  // AGI
            (0x05, 5.0),  // STR
            (0x0B, 5.0),  // Luck
            (0x2C, 90.0), // Unarmed skill
        ]);
        // Radiation Resistance = (END−1)·2 → (5−1)·2 = 8 %, identical FO3==FNV.
        assert_eq!(fo3.derived_value(0x2D5, &avs, 1), Some(8.0));
        assert_eq!(fnv.derived_value(0x2D5, &avs, 1), Some(8.0));
        // The 85 % cap clamps at high Endurance: (50−1)·2 = 98 → 85.
        let high_end = ActorValues::from_pairs([(0x07, 50.0)]);
        assert_eq!(fnv.derived_value(0x2D5, &high_end, 1), Some(85.0));
        // Poison Resistance = (END−1)·5 → (5−1)·5 = 20 %, the RadResist twin
        // (uncapped — no documented FO3/FNV cap, so it keeps scaling).
        assert_eq!(fo3.derived_value(0x2D6, &avs, 1), Some(20.0));
        assert_eq!(fnv.derived_value(0x2D6, &high_end, 1), Some(245.0)); // (50−1)·5
                                                                         // Health: FO3 90+100+10 = 200; FNV 95+100+5 = 200 (different formulas, same here).
        assert_eq!(fo3.derived_value(0x2C9, &avs, 1), Some(200.0));
        assert_eq!(fnv.derived_value(0x2C9, &avs, 1), Some(200.0));
        // AP differs: FO3 65+2·5 = 75; FNV 65+3·5 = 80.
        assert_eq!(fo3.derived_value(0x2D0, &avs, 1), Some(75.0));
        assert_eq!(fnv.derived_value(0x2D0, &avs, 1), Some(80.0));
        // Shared stats identical: Unarmed Damage ceil(0.5+4.5)=5; Crit 5%
        // (#2936 — 0–100 scale, matching RadResist/PoisonResist above, not
        // the 0.0–1.0 fraction this used to evaluate to).
        assert_eq!(fnv.derived_value(0x2D4, &avs, 1), Some(5.0));
        assert_eq!(fo3.derived_value(0x2D4, &avs, 1), Some(5.0));
        assert!((fo3.derived_value(0x2D3, &avs, 1).unwrap() - 5.0).abs() < 1e-6);
        assert!((fnv.derived_value(0x2D3, &avs, 1).unwrap() - 5.0).abs() < 1e-6);
        // The 10% cap, on the same scale as RadResist's 85% cap above.
        let high_luck = ActorValues::from_pairs([(0x0B, 50.0)]);
        assert!((fo3.derived_value(0x2D3, &high_luck, 1).unwrap() - 10.0).abs() < 1e-6);
    }

    /// #2936 — Critical Chance and the Affliction resistances (both
    /// percentage-valued stats in the same ruleset) must land on the same
    /// 0–100 scale, not silently disagree by a factor of 100. Regression:
    /// before this fix, Critical Chance evaluated to `0.05` (a fraction)
    /// at Luck 5, a hundredfold off Radiation Resistance's `8.0` (a 0–100
    /// percentage) at a comparable END 5 — with nothing in the table able
    /// to tell a reader which convention applied to which output id.
    #[test]
    fn critical_chance_and_resistances_share_the_same_percentage_scale() {
        let fo3 = fallout3_ruleset(full);
        let avs = ActorValues::from_pairs([(0x0B, 5.0), (0x07, 5.0)]); // Luck 5, END 5
        let crit = fo3.derived_value(0x2D3, &avs, 1).unwrap(); // CritChance
        let rad = fo3.derived_value(0x2D5, &avs, 1).unwrap(); // RadResist

        // Both single-digit percentages on the same 0–100 scale, not
        // `0.05` vs `8.0` two orders of magnitude apart.
        assert_eq!(crit, 5.0);
        assert_eq!(rad, 8.0);
    }

    #[test]
    fn skill_and_attribute_rosters_travel_with_the_ruleset() {
        use crate::character::{AttributeSet, SkillSet};
        let fnv = falloutnv_ruleset(full);
        assert_eq!(fnv.attributes, AttributeSet::FALLOUT);
        assert_eq!(fnv.skills, SkillSet::FALLOUT_NV);
        let fo3 = fallout3_ruleset(full);
        assert_eq!(fo3.attributes, AttributeSet::FALLOUT);
        assert_eq!(fo3.skills, SkillSet::FALLOUT3);
        // FO4 has SPECIAL but no skills (perks replace them).
        let fo4 = fallout4_ruleset(fo4_full);
        assert_eq!(fo4.attributes, AttributeSet::FALLOUT);
        assert!(fo4.skills.is_empty());
    }

    #[test]
    fn unresolved_editor_ids_are_skipped() {
        // A resolver missing Strength → Carry Weight skipped.
        let partial = |id: &str| match id {
            "Strength" => None,
            other => fo4_full(other),
        };
        let rs = fallout4_ruleset(partial);
        assert_eq!(rs.derived_row_len(), 2, "only Health + AP resolved");
    }
}
