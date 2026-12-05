//! `GetVATSValue` (FO3 / FNV condition function **408**): the per-action context VATS exposes to camera-path
//! conditions (VATS-PERK-002).
//!
//! GECK *GetVATSValue*: "available for use either when selecting a camera path, or within the Calculate
//! To-Hit Chance entry point. Outside of VATS playback mode or Calculate To-Hit Chance ... the function will not
//! return a meaningful value": without a [`VatsActionContext`] every query answers 0. `param_1` is the query
//! (xEdit `wbVatsValueFunctionEnum`, identical in `wbDefinitionsFO3.pas` and `wbDefinitionsFNV.pas`) and
//! `param_2` its optional parameter, a form for the queries that name one (`wbConditionVATSValueParameters`).
//!
//! The binary writes the resource when a playback attack begins; the evaluator only reads it. Fallout 4's
//! function 407 takes the same queries but its playback is a separate lane (#6650).

use byroredux_core::ecs::resource::Resource;
use byroredux_core::ecs::world::World;

/// The queries `GetVATSValue`'s `param_1` selects (xEdit `wbVatsValueFunctionEnum`).
pub mod query {
    pub const WEAPON_IS: u32 = 0;
    pub const WEAPON_IN_LIST: u32 = 1;
    pub const TARGET_IS: u32 = 2;
    pub const TARGET_IN_LIST: u32 = 3;
    pub const TARGET_DISTANCE: u32 = 4;
    pub const TARGET_PART: u32 = 5;
    pub const VATS_ACTION: u32 = 6;
    pub const IS_SUCCESS: u32 = 7;
    pub const IS_CRITICAL: u32 = 8;
    pub const CRITICAL_EFFECT_IS: u32 = 9;
    pub const CRITICAL_EFFECT_IN_LIST: u32 = 10;
    pub const IS_FATAL: u32 = 11;
    pub const EXPLODE_PART: u32 = 12;
    pub const DISMEMBER_PART: u32 = 13;
    pub const CRIPPLE_PART: u32 = 14;
    pub const WEAPON_TYPE_IS: u32 = 15;
    pub const IS_STRANGER: u32 = 16;
    pub const IS_PARALYZING_PALM: u32 = 17;
}

/// Whether query `query`'s `param_2` is a FormID (xEdit `wbConditionVATSValueParameters`: weapon, weapon list,
/// target, target list, critical effect, critical effect list). The plugin crate's load-order remap mirrors this
/// by raw index (`byroredux_plugin::esm::records::condition::vats_value_param_is_form_id`).
pub fn query_param_is_form_id(query: u32) -> bool {
    matches!(
        query,
        query::WEAPON_IS
            | query::WEAPON_IN_LIST
            | query::TARGET_IS
            | query::TARGET_IN_LIST
            | query::CRITICAL_EFFECT_IS
            | query::CRITICAL_EFFECT_IN_LIST
    )
}

/// One distance per side of the VATS target, in game units, out from its front, left, back and right.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct VatsSides {
    pub front: f32,
    pub left: f32,
    pub back: f32,
    pub right: f32,
}

/// One side's reading of the VATS context (`read` picks it); 0 without a [`VatsActionContext`].
pub fn side_reading(world: &World, read: impl Fn(&VatsActionContext) -> f32) -> f32 {
    world.try_resource::<VatsActionContext>().map_or(0.0, |ctx| read(&ctx))
}

/// The action VATS is playing, as `GetVATSValue` reads it. Written per attack by the VATS playback system.
///
/// Only what the engine decides is carried: there is no critical-hit system yet (VATS-AP-005), so
/// `critical` stays false and the critical-effect queries answer 0; exploding and dismembering are likewise
/// unset until those outcomes exist.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct VatsActionContext {
    /// The weapon's base form (global load-order space).
    pub weapon: u32,
    /// The weapon's animation type (xEdit `wbWeaponAnimTypeEnum`).
    pub weapon_anim_type: u8,
    /// The target's base form, `0` when unknown.
    pub target_base: u32,
    /// The distance to the target, in game units.
    pub target_distance: f32,
    /// The actor-value code of the targeted part's limb condition (`BPND` @7), `None` when the part names none.
    pub targeted_part: Option<u32>,
    /// The VATS action (xEdit `wbConditionVATSValueEnum`: 0 Unarmed Attack ... 3 Fire Pistol ...).
    pub action: u32,
    pub success: bool,
    pub critical: bool,
    pub fatal: bool,
    pub explode: bool,
    pub dismember: bool,
    pub cripple: bool,
    /// How far the camera can move from the target before something solid stops it, out from each side
    /// (`GetVATS{Front,Left,Back,Right}AreaFree`, FO3 / FNV 518-521). Creation Kit wiki *GetVATSFrontAreaFree*
    /// and its siblings: "the distance that the VATS (kill) camera can move before being obstructed by an object
    /// (walls, terrain, etc), starting at the target and moving away from the target's front".
    pub area_free: VatsSides,
    /// How far out from each side a camera still sees the target (`GetVATS{Front,Left,Back,Right}TargetVisible`,
    /// FO3 / FNV 525-528). No source describes them; every authored comparison is against a distance (60-320
    /// units), and the engine's rule is in `docs/engine/vats.md` (#7725).
    pub target_visible: VatsSides,
}

impl Resource for VatsActionContext {}

fn truth(value: bool) -> f32 {
    if value { 1.0 } else { 0.0 }
}

/// `GetVATSValue(query, parameter)` against the live [`VatsActionContext`]; 0 without one.
pub fn get_vats_value(query: u32, parameter: u32, world: &World) -> f32 {
    let Some(ctx) = world.try_resource::<VatsActionContext>() else {
        return 0.0;
    };
    let in_list = |list: u32, form: u32| {
        crate::form_lists::forms_of(world, list, &[]).is_some_and(|forms| forms.contains(&form))
    };
    match query {
        query::WEAPON_IS => truth(ctx.weapon != 0 && ctx.weapon == parameter),
        query::WEAPON_IN_LIST => truth(ctx.weapon != 0 && in_list(parameter, ctx.weapon)),
        query::TARGET_IS => truth(ctx.target_base != 0 && ctx.target_base == parameter),
        query::TARGET_IN_LIST => truth(ctx.target_base != 0 && in_list(parameter, ctx.target_base)),
        query::TARGET_DISTANCE => ctx.target_distance,
        query::TARGET_PART => truth(ctx.targeted_part == Some(parameter)),
        query::VATS_ACTION => truth(ctx.action == parameter),
        query::IS_SUCCESS => truth(ctx.success),
        query::IS_CRITICAL => truth(ctx.critical),
        // A critical effect needs a critical hit; none is modelled, so no effect matches.
        query::CRITICAL_EFFECT_IS | query::CRITICAL_EFFECT_IN_LIST => 0.0,
        query::IS_FATAL => truth(ctx.fatal),
        query::EXPLODE_PART => truth(ctx.explode),
        query::DISMEMBER_PART => truth(ctx.dismember),
        query::CRIPPLE_PART => truth(ctx.cripple),
        query::WEAPON_TYPE_IS => truth(u32::from(ctx.weapon_anim_type) == parameter),
        // FNV's Stranger and Paralyzing Palm perks have no runtime here.
        query::IS_STRANGER | query::IS_PARALYZING_PALM => 0.0,
        _ => 0.0,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn world_with(ctx: VatsActionContext) -> World {
        let mut world = World::new();
        world.insert_resource(ctx);
        world
    }

    #[test]
    fn without_a_context_every_query_answers_zero() {
        let world = World::new();
        for q in 0..=17 {
            assert_eq!(get_vats_value(q, 0, &world), 0.0, "query {q}");
        }
    }

    #[test]
    fn each_query_reads_its_own_field() {
        let world = world_with(VatsActionContext {
            weapon: 0x434F,
            weapon_anim_type: 3,
            target_base: 0x1234,
            target_distance: 512.0,
            targeted_part: Some(29),
            action: 3,
            success: true,
            critical: false,
            fatal: true,
            explode: false,
            dismember: false,
            cripple: true,
            area_free: VatsSides::default(),
            target_visible: VatsSides::default(),
        });
        let ask = |q, p| get_vats_value(q, p, &world);
        assert_eq!(ask(query::WEAPON_IS, 0x434F), 1.0);
        assert_eq!(ask(query::WEAPON_IS, 0x1), 0.0);
        assert_eq!(ask(query::TARGET_IS, 0x1234), 1.0);
        assert_eq!(ask(query::TARGET_DISTANCE, 0), 512.0);
        assert_eq!(ask(query::TARGET_PART, 29), 1.0, "the left leg's limb condition");
        assert_eq!(ask(query::TARGET_PART, 30), 0.0);
        assert_eq!(ask(query::VATS_ACTION, 3), 1.0, "Fire Pistol");
        assert_eq!(ask(query::VATS_ACTION, 0), 0.0);
        assert_eq!(ask(query::IS_SUCCESS, 0), 1.0);
        assert_eq!(ask(query::IS_CRITICAL, 0), 0.0);
        assert_eq!(ask(query::IS_FATAL, 0), 1.0);
        assert_eq!(ask(query::CRIPPLE_PART, 0), 1.0);
        assert_eq!(ask(query::EXPLODE_PART, 0), 0.0);
        assert_eq!(ask(query::WEAPON_TYPE_IS, 3), 1.0);
        assert_eq!(ask(query::WEAPON_TYPE_IS, 5), 0.0);
        assert_eq!(ask(99, 0), 0.0, "an unknown query is 0");
    }

    #[test]
    fn list_queries_test_membership_and_never_match_an_unknown_form() {
        let mut world = world_with(VatsActionContext { weapon: 0x434F, target_base: 0x1234, ..Default::default() });
        let mut index = byroredux_plugin::esm::records::EsmIndex::default();
        for (list, entries) in [(0x900, vec![0x434F, 0x7]), (0x901, vec![0x7])] {
            index.form_lists.insert(list, byroredux_plugin::esm::records::FlstRecord { form_id: list, entries, ..Default::default() });
        }
        crate::form_lists::install_form_lists(&mut world, &index);
        assert_eq!(get_vats_value(query::WEAPON_IN_LIST, 0x900, &world), 1.0);
        assert_eq!(get_vats_value(query::WEAPON_IN_LIST, 0x901, &world), 0.0);
        assert_eq!(get_vats_value(query::TARGET_IN_LIST, 0x900, &world), 0.0);
        assert_eq!(get_vats_value(query::WEAPON_IN_LIST, 0x999, &world), 0.0, "no such list");
    }

    #[test]
    fn only_the_form_queries_carry_a_form_parameter() {
        let forms: Vec<u32> = (0..=17).filter(|&q| query_param_is_form_id(q)).collect();
        assert_eq!(forms, [0, 1, 2, 3, 9, 10]);
    }
}
