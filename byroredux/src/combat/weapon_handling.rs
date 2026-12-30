//! Weapon handling mechanics behind the FNV weapon-handling perk hooks (#8142):
//!
//! * **Gun spread (hook 34)** — every player gun shot is deflected by the FNV player-spread formula
//!   ([`byroredux_core::character::GunSpreadModel`]) plus the weapon's `Min Spread`, with the crippled-arm term,
//!   movement/aiming terms, the Strength requirement composed through hook 53 (`WeaponHandling`), and the shared
//!   `Calculate Gun Spread` composition (`FastShot`, `TriggerDiscipline`, `NVWeaponSpreadPenalty1`,
//!   `NVSteadyChemPerk`). A deterministic `StoryManagerRng` cone makes the deflection reproducible.
//! * **Reload (hook 37)** — a gun's magazine is its authored `clip_size`; a shot consumes one round and spending the
//!   last enters a reload of the record's `Reload Time` divided by the composed *Reload Speed* (`RapidReload`).
//!   While reloading, fire presses are rejected; when it finishes the magazine refills from the inventory.
//! * **Equip speed (hook 38)** — switching to a different weapon starts an equip delay scaled by the record's
//!   `Animation Multiplier` and the composed *Equip Speed* (`QuickDraw`).
//! * **Aiming movement (hook 54)** — `iron_sights` tracks the aim state; while aiming, movement speed is
//!   multiplied by *Modify Aiming Move Speed* (`RunNGun`) and the FNV spread formula divides its movement term
//!   by the same value (floored at 1).
//!
//! The equip and reload base durations are engine policy: FNV authors `Reload Time` and the animation
//! multiplier, but no equip duration record, so `DEFAULT_EQUIP_SECONDS` is a declared fallback. The spread
//! formula and its settings are documented in `docs/engine/charal-fnv-fo3-ruleset.md`.

use byroredux_core::character::{GunSpreadInputs, GunSpreadModel};
use byroredux_core::ecs::components::{
    ActorValues, Dead, EquippedWeapon, Inventory, Sneaking,
};
use byroredux_core::ecs::storage::EntityId;
use byroredux_core::ecs::World;
use byroredux_core::math::Vec3;
use byroredux_plugin::esm::reader::GameKind;
use byroredux_plugin::esm::records::{EsmIndex, ItemKind};

use crate::interaction::{ActionState, InputAction};
use crate::systems::PlayerEntity;

/// Fallback reload duration when a weapon record authors no `Reload Time` (0 or short FO3 layout).
pub(crate) const DEFAULT_RELOAD_SECONDS: f32 = 2.0;
/// Fallback equip duration, divided by the weapon's `Animation Multiplier` and hook 38. No authored value exists
/// on the record; engine policy, like the melee cooldown.
pub(crate) const DEFAULT_EQUIP_SECONDS: f32 = 0.5;
/// FNV's final spread conversion factor (`(PlayerSpread + WeaponSpread) * 0.0175`).
const FNV_SPREAD_TO_RADIANS: f32 = 0.0175;

/// Why the equipped gun cannot fire this press.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum GunReadiness {
    /// The gun can fire.
    Ready,
    /// The weapon is still being drawn after an equip.
    Equipping,
    /// The magazine is being refilled.
    Reloading,
    /// No matching ammunition is carried.
    Empty,
}

/// The gun record's `Min Spread`, `Animation Multiplier`, `Reload Time`, `Strength Requirement`, `clip_size` and
/// `anim_type`, or `None` for a non-weapon.
#[derive(Debug, Clone, Copy)]
struct GunRecord {
    min_spread: f32,
    animation_mult: f32,
    reload_time: f32,
    strength_req: u32,
    skill_actor_value: Option<u32>,
    clip_size: u16,
    anim_type: u8,
}

fn gun_record(index: &EsmIndex, weapon: u32) -> Option<GunRecord> {
    let ItemKind::Weapon {
        min_spread,
        reload_time,
        strength_req,
        skill_actor_value,
        clip_size,
        anim_type,
        attack,
        ..
    } = index.items.get(&weapon).map(|item| &item.kind)?
    else {
        return None;
    };
    Some(GunRecord {
        min_spread: min_spread.max(0.0),
        animation_mult: attack.map_or(1.0, |attack| attack.animation_mult).max(0.01),
        reload_time: if reload_time.is_finite() && *reload_time > 0.0 { *reload_time } else { DEFAULT_RELOAD_SECONDS },
        strength_req: *strength_req,
        skill_actor_value: *skill_actor_value,
        clip_size: (*clip_size).max(1),
        anim_type: *anim_type,
    })
}

/// How many rounds of the ammunition the weapon accepts the player carries (all accepted AMMO / form-list
/// entries; the inventory stays the source of truth).
fn ammo_available(world: &World, index: &EsmIndex, player: EntityId, weapon: u32) -> u32 {
    let Some(ItemKind::Weapon { ammo_form, .. }) = index.items.get(&weapon).map(|item| &item.kind) else {
        return 0;
    };
    let Some(inventory) = world.get::<Inventory>(player) else {
        return 0;
    };
    let forms: &[u32] = match index.form_lists.get(ammo_form) {
        Some(list) => &list.entries,
        None => std::slice::from_ref(ammo_form),
    };
    forms.iter().fold(0u32, |total, &form| total.saturating_add(inventory.count_of(form)))
}

/// The weapon's authored reload time in seconds (or the fallback), divided by the composed *Reload Speed*.
pub(crate) fn reload_seconds(world: &World, player: EntityId, index: &EsmIndex, weapon: u32) -> f32 {
    let base = gun_record(index, weapon).map_or(DEFAULT_RELOAD_SECONDS, |record| record.reload_time);
    let speed = byroredux_scripting::perk_entry_points::compose_reload_speed(world, player, 1.0);
    let speed = if speed.is_finite() && speed > 0.0 { speed } else { 1.0 };
    (base / speed).max(0.0)
}

/// The equip delay for `weapon`: the base duration divided by its `Animation Multiplier` and the composed *Equip
/// Speed*.
pub(crate) fn equip_seconds(world: &World, player: EntityId, index: &EsmIndex, weapon: u32) -> f32 {
    let mult = gun_record(index, weapon).map_or(1.0, |record| record.animation_mult);
    let speed = byroredux_scripting::perk_entry_points::compose_equip_speed(world, player, 1.0);
    let speed = if speed.is_finite() && speed > 0.0 { speed } else { 1.0 };
    let mult = if mult.is_finite() && mult > 0.0 { mult } else { 1.0 };
    (DEFAULT_EQUIP_SECONDS / (mult * speed)).max(0.0)
}

/// Start or continue the weapon's equip/reload clocks for the player. Runs every frame before combat input, so the
/// hooks' effects are observable even on frames with no attack press. A weapon change starts the equip delay;
/// an in-progress reload completes into a full magazine when its timer reaches zero.
pub(crate) fn tick_weapon_handling(world: &World, dt: f32) {
    let Some(player) = PlayerEntity::get(world) else {
        return;
    };
    if world.get::<Dead>(player).is_some() {
        return;
    }
    let Some(index) = world.try_resource::<crate::components::LoadedCellIndex>().map(|index| index.0.clone()) else {
        return;
    };
    let equipped = world.get::<EquippedWeapon>(player).map(|weapon| weapon.base_form_id);
    let (equip_s, ammo) = match equipped {
        Some(weapon) if gun_record(&index, weapon).is_some() => (
            equip_seconds(world, player, &index, weapon),
            ammo_available(world, &index, player, weapon),
        ),
        _ => (0.0, 0),
    };
    let Some(mut melee) = world.query_mut::<crate::combat::MeleeState>() else {
        return;
    };
    if melee.get_mut(player).is_none() {
        melee.insert(player, crate::combat::MeleeState::default());
    }
    let state = melee.get_mut(player).expect("the player's row was just inserted");
    let dt = if dt.is_finite() { dt.max(0.0) } else { 0.0 };
    if state.weapon_form != equipped {
        state.weapon_form = equipped;
        state.rounds_loaded = match equipped {
            Some(weapon) if gun_record(&index, weapon).is_some() => {
                state_rounds(index.items.get(&weapon), ammo)
            }
            _ => 0,
        };
        state.reload_remaining = 0.0;
        // #8142 — drawing a gun starts the equip delay; hook 38 (`QuickDraw`) scales it.
        state.equip_remaining = equip_s;
    }
    state.equip_remaining = (state.equip_remaining - dt).max(0.0);
    if state.reload_remaining > 0.0 {
        state.reload_remaining = (state.reload_remaining - dt).max(0.0);
        if state.reload_remaining <= 0.0
            && let Some(weapon) = equipped
        {
            state.rounds_loaded = state_rounds(index.items.get(&weapon), ammo);
        }
    }
}

fn state_rounds(item: Option<&byroredux_plugin::esm::records::ItemRecord>, ammo: u32) -> u16 {
    let clip = item
        .and_then(|item| match &item.kind {
            ItemKind::Weapon { clip_size, .. } => Some((*clip_size).max(1)),
            _ => None,
        })
        .unwrap_or(1);
    clip.min(u16::try_from(ammo).unwrap_or(u16::MAX))
}

/// Evaluate the fire gate for `weapon` without holding any ECS guard across a perk composition. Starting a reload
/// when the empty magazine is pressed is part of the gate.
pub(crate) fn gun_fire_gate(world: &World, player: EntityId, index: &EsmIndex, weapon: u32) -> GunReadiness {
    let available = ammo_available(world, index, player, weapon);
    let reload_s = reload_seconds(world, player, index, weapon);
    let clip = gun_record(index, weapon).map_or(1, |record| record.clip_size);
    let Some(mut melee) = world.query_mut::<crate::combat::MeleeState>() else {
        return if available > 0 { GunReadiness::Ready } else { GunReadiness::Empty };
    };
    if melee.get_mut(player).is_none() {
        let mut state = crate::combat::MeleeState::default();
        state.weapon_form = Some(weapon);
        state.rounds_loaded = clip.min(u16::try_from(available).unwrap_or(u16::MAX));
        melee.insert(player, state);
        return if available > 0 { GunReadiness::Ready } else { GunReadiness::Empty };
    }
    let state = melee.get_mut(player).expect("row checked above");
    if state.weapon_form != Some(weapon) {
        state.weapon_form = Some(weapon);
        state.rounds_loaded = clip.min(u16::try_from(available).unwrap_or(u16::MAX));
        state.reload_remaining = 0.0;
    }
    if state.equip_remaining > 0.0 {
        return GunReadiness::Equipping;
    }
    if state.reload_remaining > 0.0 {
        return GunReadiness::Reloading;
    }
    if state.rounds_loaded == 0 {
        if available == 0 {
            return GunReadiness::Empty;
        }
        state.reload_remaining = reload_s;
        return GunReadiness::Reloading;
    }
    if available == 0 {
        return GunReadiness::Empty;
    }
    GunReadiness::Ready
}

/// Note one fired shot: decrement the magazine and, on its last round, start the reload if more ammo is carried.
pub(crate) fn note_gun_shot(world: &World, player: EntityId, index: &EsmIndex, weapon: u32) {
    let available = ammo_available(world, index, player, weapon);
    let reload_s = reload_seconds(world, player, index, weapon);
    let Some(mut melee) = world.query_mut::<crate::combat::MeleeState>() else {
        return;
    };
    let Some(state) = melee.get_mut(player) else {
        return;
    };
    state.rounds_loaded = state.rounds_loaded.saturating_sub(1);
    if state.rounds_loaded == 0 && available > 0 {
        state.reload_remaining = reload_s;
    }
}

/// The current spread in radians for the player's `weapon` (#8142): the FNV player-spread formula, the crippled-arm
/// term, the strength requirement composed through hook 53, the aiming-movement divisor composed through hook 54,
/// and *Calculate Gun Spread* (hook 34) over the result, plus the record's `Min Spread`.
pub(crate) fn gun_spread_radians(world: &World, actor: EntityId, index: &EsmIndex, weapon: u32) -> f32 {
    if index.game != GameKind::Fallout3NV {
        return 0.0;
    }
    let Some(record) = gun_record(index, weapon) else {
        return 0.0;
    };
    let strength_req = byroredux_scripting::perk_entry_points::compose_weapon_strength_req(
        world,
        actor,
        record.strength_req as f32,
    );
    let strength = actor_value(world, index, actor, "Strength").unwrap_or(strength_req);
    let skill = record
        .skill_actor_value
        .and_then(|code| byroredux_scripting::obscript_actor_values::actor_value_form(world, code as f32))
        .and_then(|avif| world.get::<ActorValues>(actor)?.get(avif).map(|value| value.current()))
        .filter(|value| value.is_finite())
        .unwrap_or(100.0);
    let (left_arm_crippled, right_arm_crippled) = crate::limbs::crippled_arms(world, actor);
    let aiming = world
        .try_resource::<crate::systems::iron_sights::IronSightsState>()
        .is_some_and(|state| state.aiming);
    let (moving, running) = world.try_resource::<ActionState>().map_or((false, false), |actions| {
        let moving = actions.is_held(InputAction::MoveForward)
            || actions.is_held(InputAction::MoveBackward)
            || actions.is_held(InputAction::StrafeLeft)
            || actions.is_held(InputAction::StrafeRight);
        (moving, moving && actions.is_held(InputAction::Sprint))
    });
    let sneaking = world.has::<Sneaking>(actor);
    let aiming_move_speed =
        byroredux_scripting::perk_entry_points::compose_aiming_move_speed(world, actor, 1.0);
    let model = GunSpreadModel::FALLOUT_NEW_VEGAS
        .with_gmst(|name| index.game_setting_float(name));
    let before_cgs = model.player_spread_before_cgs(GunSpreadInputs {
        aiming,
        moving,
        running,
        sneaking,
        one_handed: !crate::limbs::is_two_handed_anim_type(record.anim_type),
        left_arm_crippled,
        right_arm_crippled,
        skill,
        strength,
        strength_req,
        skill_req: 0.0,
        aiming_move_speed: if aiming_move_speed.is_finite() { aiming_move_speed.max(1.0) } else { 1.0 },
    });
    let after_cgs = byroredux_scripting::perk_entry_points::compose_gun_spread(world, actor, before_cgs);
    model.final_spread_radians(after_cgs, record.min_spread)
}

fn actor_value(world: &World, index: &EsmIndex, actor: EntityId, name: &str) -> Option<f32> {
    let avif = index.actor_value_form_id(name)?;
    let value = world.get::<ActorValues>(actor)?.get(avif)?.current();
    value.is_finite().then_some(value)
}

/// Deflect `direction` by a deterministic point in the cone of half-angle `spread_radians`, using the session's
/// `StoryManagerRng`; a non-positive spread, zero direction or missing RNG leaves the aim unchanged.
pub(crate) fn spread_direction(world: &World, direction: Vec3, spread_radians: f32) -> Vec3 {
    let direction = direction.normalize_or_zero();
    if direction == Vec3::ZERO || !(spread_radians.is_finite() && spread_radians > 0.0) {
        return direction;
    }
    let Some((u1, u2)) = world.try_resource_mut::<byroredux_scripting::story_manager::StoryManagerRng>().map(|mut rng| {
        (rng.unit_inclusive(), rng.unit_inclusive())
    }) else {
        return direction;
    };
    let radius = spread_radians * u2.sqrt();
    let theta = std::f32::consts::TAU * u1;
    let up = if direction.y.abs() > 0.99 { Vec3::X } else { Vec3::Y };
    let right = direction.cross(up).normalize_or_zero();
    let up = right.cross(direction).normalize_or_zero();
    let offset = (right * theta.cos() + up * theta.sin()) * radius.sin();
    (direction * radius.cos() + offset).normalize_or_zero()
}

#[cfg(test)]
mod tests {
    use super::*;
    use byroredux_core::character::{CharacterRulesProfile, Perks};
    use byroredux_core::ecs::components::{EquipmentSlots, InventoryIndex, ItemStack};
    use byroredux_core::ecs::resources::ItemInstancePool;
    use byroredux_plugin::esm::reader::GameKind;
    use byroredux_plugin::esm::records::common::CommonItemFields;
    use byroredux_plugin::esm::records::{
        AvifRecord, EsmIndex, ItemRecord, PerkEntry, PerkEntryBody, PerkFunctionData, PerkRecord, ProjRecord,
    };
    use byroredux_scripting::perk_entry_points::install_perk_entry_points;
    use byroredux_scripting::story_manager::StoryManagerRng;
    use byroredux_scripting::ActorValueNames;
    use std::sync::Arc;

    const GUN: u32 = 0x400;
    const GUN_B: u32 = 0x401;
    const AMMO: u32 = 0x402;
    const PROJECTILE: u32 = 0x403;
    const STRENGTH: u32 = 0x3E8;
    const SMALL_GUNS: u32 = 0x4B9;
    const FAST_SHOT: u32 = 0x500;
    const STEADY_CHEM: u32 = 0x501;
    const WEAPON_HANDLING: u32 = 0x502;
    const RAPID_RELOAD: u32 = 0x503;
    const QUICK_DRAW: u32 = 0x504;

    fn perk(form_id: u32, hook: u8, function: u8, value: f32) -> PerkRecord {
        PerkRecord {
            form_id,
            entries: vec![PerkEntry {
                rank: 0,
                priority: 0,
                body: PerkEntryBody::EntryPoint {
                    entry_point_index: hook,
                    function,
                    tab_count: 1,
                    param_type: 1,
                    function_data: PerkFunctionData::Float(value),
                    formatter: Vec::new(),
                    extra_flags: Vec::new(),
                    details: Default::default(),
                },
                condition_tabs: Vec::new(),
            }],
            ..Default::default()
        }
    }

    fn gun(form_id: u32, clip_size: u16, reload_time: f32) -> ItemRecord {
        let mut kind = ItemKind::weapon_stub(10, clip_size)
            .with_weapon_skill(41)
            .with_weapon_reload_time(reload_time)
            .with_weapon_strength_req(8);
        if let ItemKind::Weapon { ammo_form, anim_type, min_spread, projectile_form, .. } = &mut kind {
            *ammo_form = AMMO;
            *anim_type = 3;
            *min_spread = 0.5;
            *projectile_form = PROJECTILE;
        }
        ItemRecord { form_id, common: CommonItemFields { editor_id: format!("Gun{form_id:X}"), ..Default::default() }, kind }
    }

    fn fixture(owned: &[(u32, u8)]) -> (World, EntityId, Arc<EsmIndex>) {
        let mut index = EsmIndex {
            game: GameKind::Fallout3NV,
            character_rules: CharacterRulesProfile::FALLOUT_NEW_VEGAS,
            ..Default::default()
        };
        index.actor_values.insert(STRENGTH, AvifRecord { form_id: STRENGTH, editor_id: "AVStrength".into(), ..Default::default() });
        index.actor_values.insert(SMALL_GUNS, AvifRecord { form_id: SMALL_GUNS, editor_id: "AVSmallGuns".into(), ..Default::default() });
        index.items.insert(GUN, gun(GUN, 2, 2.0));
        index.items.insert(GUN_B, gun(GUN_B, 2, 2.0));
        index.items.insert(AMMO, ItemRecord {
            form_id: AMMO,
            common: CommonItemFields { editor_id: "AmmoTest".into(), ..Default::default() },
            kind: ItemKind::Ammo {
                damage: 1.0,
                dt_mult: 1.0,
                spread: 0.0,
                projectile_form: PROJECTILE,
                casing_form: 0,
                casing_chance: 0.0,
                health: 0,
                clip_rounds: 1,
                speed: 0.0,
                flags: 0,
            },
        });
        index.projectiles.insert(PROJECTILE, ProjRecord { form_id: PROJECTILE, muzzle_speed: 100.0, range: 1000.0, ..Default::default() });
        for perk in [
            perk(FAST_SHOT, 34, 3, 1.2),
            perk(STEADY_CHEM, 34, 1, 0.0),
            perk(WEAPON_HANDLING, 53, 1, 2.0),
            perk(RAPID_RELOAD, 37, 3, 1.25),
            perk(QUICK_DRAW, 38, 3, 1.5),
        ] {
            index.perks.insert(perk.form_id, perk);
        }
        let index = Arc::new(index);
        let mut world = World::new();
        byroredux_scripting::register(&mut world);
        world.register::<Inventory>();
        world.register::<EquipmentSlots>();
        world.register::<EquippedWeapon>();
        world.register::<ActorValues>();
        world.register::<Perks>();
        world.register::<crate::combat::MeleeState>();
        world.register::<Dead>();
        world.register::<Sneaking>();
        world.insert_resource(crate::components::LoadedCellIndex::from_arc(index.clone()));
        world.insert_resource(ItemInstancePool::default());
        world.insert_resource(StoryManagerRng { state: 0x5EED });
        world.insert_resource(ActionState::default());
        world.insert_resource(crate::systems::iron_sights::IronSightsState::default());
        world.insert_resource(crate::systems::projectiles::ActiveProjectiles::default());
        world.insert_resource(ActorValueNames::from_index(&index));
        world.insert_resource(byroredux_scripting::ScriptGame(GameKind::Fallout3NV));
        install_perk_entry_points(&mut world, &index);
        let player = world.spawn();
        let mut inventory = Inventory::new();
        inventory.push(ItemStack::new(GUN, 1));
        inventory.push(ItemStack::new(AMMO, 5));
        world.insert(player, inventory);
        world.insert(player, EquipmentSlots::default());
        world.insert(player, ActorValues::from_pairs([(STRENGTH, 4.0), (SMALL_GUNS, 50.0)]));
        world.insert(player, Perks::default());
        world.insert(
            player,
            EquippedWeapon { inventory_index: InventoryIndex(0), base_form_id: GUN, damage: 10.0, reach: 0.0, speed: 0.0 },
        );
        if !owned.is_empty() {
            let mut perks = Perks::default();
            for &(form, rank) in owned {
                perks.set_rank(form, rank);
            }
            world.insert(player, perks);
        }
        world.insert_resource(PlayerEntity(Some(player)));
        (world, player, index)
    }

    fn melee_state(world: &World, player: EntityId) -> crate::combat::MeleeState {
        world.query::<crate::combat::MeleeState>().unwrap().get(player).copied().unwrap_or_default()
    }

    #[test]
    fn the_equip_and_reload_defaults_are_the_declared_engine_policy() {
        assert_eq!(DEFAULT_RELOAD_SECONDS, 2.0);
        assert_eq!(DEFAULT_EQUIP_SECONDS, 0.5);
        assert!((FNV_SPREAD_TO_RADIANS - 0.0175).abs() < 1e-7);
    }

    #[test]
    fn gun_spread_composes_calculate_gun_spread_and_the_strength_requirement() {
        let (world, player, index) = fixture(&[]);
        let base = gun_spread_radians(&world, player, &index, GUN);
        assert!(base > 0.0);
        // Clipboard: `Fast Shot` multiplies; the Set-0 `NVSteadyChemPerk` zeroes the player part, leaving only
        // the record's Min Spread (0.5 * 0.0175).
        let (world, player, index) = fixture(&[(FAST_SHOT, 1)]);
        assert!(gun_spread_radians(&world, player, &index, GUN) > base);
        let (world, player, index) = fixture(&[(STEADY_CHEM, 1)]);
        let zeroed = gun_spread_radians(&world, player, &index, GUN);
        assert!((zeroed - 0.5 * 0.0175).abs() < 1e-5, "{zeroed}");
        // Weapon Handling lowers the requirement by 2, lowering the Strength-shortfall term.
        let (world, player, index) = fixture(&[(WEAPON_HANDLING, 1)]);
        assert!(gun_spread_radians(&world, player, &index, GUN) < base);
    }

    #[test]
    fn reload_and_equip_use_the_record_clip_and_compose_hooks_37_and_38() {
        let (world, player, index) = fixture(&[]);
        assert!((reload_seconds(&world, player, &index, GUN) - 2.0).abs() < 1e-5);
        assert!((equip_seconds(&world, player, &index, GUN) - 0.5).abs() < 1e-5);
        {
            let (world, player, index) = fixture(&[(RAPID_RELOAD, 1), (QUICK_DRAW, 1)]);
            assert!((reload_seconds(&world, player, &index, GUN) - 1.6).abs() < 1e-5, "Rapid Reload ×1.25");
            assert!((equip_seconds(&world, player, &index, GUN) - 0.5 / 1.5).abs() < 1e-5, "QuickDraw ×1.5");
        }
        let (world, player, _index) = fixture(&[]);

        // Two rounds fire, the last starts the reload; the third press is refused while it runs.
        let origin = Vec3::ZERO;
        let direction = Vec3::NEG_Z;
        tick_weapon_handling(&world, 0.0);
        assert!((melee_state(&world, player).equip_remaining - 0.5).abs() < 1e-5, "drawing the gun starts the equip delay");
        tick_weapon_handling(&world, 1.0);
        assert!(crate::combat::fire_player_gun(&world, player, origin, direction));
        assert!(crate::combat::fire_player_gun(&world, player, origin, direction));
        assert_eq!(world.resource::<crate::systems::projectiles::ActiveProjectiles>().0.len(), 2);
        let state = melee_state(&world, player);
        assert_eq!(state.rounds_loaded, 0);
        assert!(state.reload_remaining > 0.0);
        assert!(crate::combat::fire_player_gun(&world, player, origin, direction));
        assert_eq!(world.resource::<crate::systems::projectiles::ActiveProjectiles>().0.len(), 2);
        tick_weapon_handling(&world, 1.0);
        assert!(melee_state(&world, player).reload_remaining > 0.0);
        tick_weapon_handling(&world, 1.0);
        assert_eq!(melee_state(&world, player).rounds_loaded, 2);
        assert!(crate::combat::fire_player_gun(&world, player, origin, direction));
        assert_eq!(world.resource::<crate::systems::projectiles::ActiveProjectiles>().0.len(), 3);

        // Switching weapons starts the equip delay; a QuickDraw world switches faster.
        let (mut world, player, _) = fixture(&[]);
        tick_weapon_handling(&world, 0.0);
        world.get_mut::<EquippedWeapon>(player).unwrap().base_form_id = GUN_B;
        tick_weapon_handling(&world, 0.0);
        let slow = melee_state(&world, player).equip_remaining;
        assert!((slow - 0.5).abs() < 1e-5, "base equip delay {slow}");
        let (mut world, player, _) = fixture(&[(QUICK_DRAW, 1)]);
        tick_weapon_handling(&world, 0.0);
        world.get_mut::<EquippedWeapon>(player).unwrap().base_form_id = GUN_B;
        tick_weapon_handling(&world, 0.0);
        let fast = melee_state(&world, player).equip_remaining;
        assert!(fast < slow && fast > 0.0, "QuickDraw shortens the equip delay {fast} < {slow}");
    }

    #[test]
    fn spread_direction_is_deterministic_and_bounded_by_the_cone() {
        let mut world = World::new();
        world.insert_resource(StoryManagerRng { state: 0x5EED });
        let forward = Vec3::NEG_Z;
        let a = spread_direction(&world, forward, 0.05);
        let angle = forward.dot(a).clamp(-1.0, 1.0).acos();
        assert!(angle <= 0.05 + 1e-5, "deflection {angle} rad");
        assert!((a.length() - 1.0).abs() < 1e-4);
        let mut seeded = World::new();
        seeded.insert_resource(StoryManagerRng { state: 0x5EED });
        let b = spread_direction(&seeded, forward, 0.05);
        assert_eq!(a, b, "the same seed reproduces the shot direction");
        assert_eq!(spread_direction(&seeded, forward, 0.0), forward.normalize_or_zero());
    }
}
