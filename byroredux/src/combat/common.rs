//! Shared combat utilities used by both damage and defense systems.

use byroredux_core::animation::AnimationPlayer;
use byroredux_core::character::{CharacterLevel, CharacterRuleset, DerivedOutput, DerivedScope, MeleeDamageConfig, weapon_resistance_factor, ArmorRatingModel, BlockModel, BlockGuard};
use byroredux_core::ecs::components::{
    ActorValues, ActorVitals, CreatureAttack, Dead, EquippedWeapon, EquipmentSlots, Inventory,
};
use byroredux_core::ecs::storage::{Component, EntityId};
use byroredux_core::ecs::{Resource, SparseSetStorage, World};
use byroredux_core::math::{Quat, Vec3};
use byroredux_plugin::esm::records::ItemKind;
use std::collections::HashMap;

use crate::components::AnimationTarget;
use crate::interaction::{camera_ray, ActionState, InputAction};
use crate::systems::{PlayerEntity, PlayerMode};

/// Camera-forward melee reach in Bethesda units — the unarmed / no-weapon
/// baseline where the game has no `fCombatDistance` reach (Starfield) or no
/// load order is installed. Elsewhere the baseline is the load order's
/// `fCombatDistance`, else the profile's default for it ([`melee_reach_baseline`],
/// LMC-SET-002). `EquippedWeapon::reach` is an authored *multiplier* on the
/// baseline (`fCombatDistance * NPCScale * Reach`), not an absolute distance.
pub(crate) const MELEE_REACH_BU: f32 = 180.0;
/// #5160 — the swing's swept corridor radius (BU). A swing resolves through
/// a ball cast along the camera ray, not a zero-width line: authored actor
/// bone colliders are 16-18 BU boxes with real gaps, and a line aimed dead
/// centre on an actor can pass between two bones (the GSSettlerCM repro
/// where 1.6° of pitch decided hit vs miss). 12 BU ≈ an 18 cm blade sweep —
/// wide enough to bridge adjacent bone gaps, narrow enough that a genuinely
/// clear miss stays a miss.
pub(crate) const MELEE_SWING_CORRIDOR_RADIUS_BU: f32 = 12.0;
/// One attack edge per cooldown. Holding Attack never auto-repeats because
/// ActionState contributes only the initial press edge. This is the
/// unarmed / no-weapon baseline; `EquippedWeapon::speed` is an authored
/// cadence multiplier (>1.0 = faster attacks, matching the CS wiki's
/// "numbers greater than one mean a fast weapon") that divides it.
pub(crate) const MELEE_COOLDOWN_SECONDS: f32 = 0.45;
/// Authored player records may start without a weapon. Keep that state
/// playable with one explicit unarmed damage rule instead of inventing an
/// item/equipment record.
pub(crate) const UNARMED_DAMAGE: f32 = 8.0;

/// Why a sweep along the player's aim found no live actor ([`actor_in_reach`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ReachMiss {
    /// Nothing was hit within the reach.
    Nothing,
    /// The body hit has no ECS owner.
    NoOwner,
    /// The first obstruction is not an actor.
    NotAnActor,
    /// The actor is the aggressor itself or already dead.
    InvalidActor,
}

impl ReachMiss {
    /// The melee trace's wording for the miss.
    fn melee_message(self) -> &'static str {
        match self {
            Self::Nothing => "melee swing missed",
            Self::NoOwner => "hit body has no ECS owner",
            Self::NotAnActor => "first obstruction is not an actor",
            Self::InvalidActor => "actor target is invalid or already dead",
        }
    }
}

/// Session-wide melee telemetry: counters and the last resolved
/// attack/hit/death, for `combat.status` and smoke-test evidence.
///
/// #3709 (ECS-P2-06) — `cooldown_remaining`/`blocking` used to live here
/// too, but those are per-combatant facts, not session-global ones; a
/// single `Resource` field can only ever represent one combatant's
/// cooldown/block state at a time, and two combatants would have shared one
/// cooldown clock. Split out to [`MeleeState`], a per-entity component.
///
/// #7801 — `hits_landed`, `kills` and `last` cover every combatant, NPCs
/// included. The `player_*` fields are the player's own share of them
/// (`combat.status player`); `attacks_started` counts only the player.
#[derive(Debug, Clone, PartialEq, Default)]
pub(crate) struct CombatState {
    pub(crate) attacks_started: u64,
    pub(crate) hits_landed: u64,
    pub(crate) kills: u64,
    pub(crate) last: Option<CombatTraceEntry>,
    pub(crate) player_hits: u64,
    pub(crate) player_kills: u64,
    pub(crate) player_last: Option<CombatTraceEntry>,
}

impl Resource for CombatState {}

impl CombatState {
    /// Keep the player's entry apart too, so that an NPC's strike does not
    /// replace the only record of the player's swing (#7801).
    pub(crate) fn record(&mut self, by_player: bool, entry: CombatTraceEntry) {
        if by_player {
            self.player_last = Some(entry.clone());
        }
        self.last = Some(entry);
    }
}

/// Per-combatant melee timing: this entity's own attack-cooldown clock and
/// block-held flag. #3709 (ECS-P2-06) — split out of [`CombatState`],
/// which could only ever represent one combatant since it was a
/// `Resource`. `SparseSetStorage` matches the sibling per-actor behavior
/// components in `crate::components` (e.g. `AnimationTarget`) — most
/// entities never fight, so a dense/packed storage would waste space.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub(crate) struct MeleeState {
    pub(crate) cooldown_remaining: f32,
    pub(crate) blocking: bool,
}

impl Component for MeleeState {
    type Storage = SparseSetStorage<Self>;
}

/// A record of one resolved attack for `CombatState` telemetry.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct CombatTraceEntry {
    pub(crate) target: Option<EntityId>,
    /// The hit's damage before the target's defenses (Block, Damage
    /// Threshold) — what the aggressor's weapon and perks produced.
    pub(crate) incoming: f32,
    /// The damage applied.
    pub(crate) damage: f32,
    pub(crate) health_before: Option<f32>,
    pub(crate) health_after: Option<f32>,
    pub(crate) killed: bool,
    pub(crate) outcome: String,
}

/// The actual WEAP damage at the strike. Tempering and perk calculations belong to `HitEvent::damage`.
pub(crate) fn wielded_weapon_base_damage(world: &World, actor: EntityId) -> Option<f32> {
    let form = world.get::<EquippedWeapon>(actor).map(|weapon| weapon.base_form_id);
    let Some(form) = form else { return Some(0.0) };
    let index = world.try_resource::<crate::components::LoadedCellIndex>()?;
    match index.items.get(&form)?.kind {
        byroredux_plugin::esm::records::ItemKind::Weapon { damage, .. } => Some(damage as f32),
        _ => None,
    }
}

/// Resolve the actor root from a collider entity.
pub(crate) fn resolve_actor_root(world: &World, collider_entity: EntityId) -> Option<EntityId> {
    world
        .get::<byroredux_physics::ActorColliderOwner>(collider_entity)
        .map(|owner| owner.0)
        .or_else(|| {
            world
                .get::<ActorVitals>(collider_entity)
                .map(|_| collider_entity)
        })
        .filter(|actor| world.get::<ActorVitals>(*actor).is_some())
}

/// VATS-LIMB-011 - `MeleeArmConditionPenalty` of the GECK *Weapon Damage Formula* for the swing `aggressor` is
/// making: negative when a crippled arm reduces it, `0.0` for a gun, no equipped weapon, healthy arms or a load
/// order with no limb effects. The weapon's animation type (read from the record) tells a melee or hand-to-hand
/// weapon from a gun, and which arms hold it. With no weapon there is no base damage for the term to scale: the
/// masters' `Fists` record authors 0.
pub(crate) fn melee_arm_condition_penalty(anim_type: Option<u8>, world: &World, aggressor: EntityId, base_weapon_damage: f32) -> f32 {
    match anim_type.and_then(crate::limbs::arm_penalty_counts_both_arms) {
        Some(both_arms) => crate::limbs::melee_arm_penalty(world, aggressor, base_weapon_damage.max(0.0), both_arms),
        None => 0.0,
    }
}

/// CHARAL-derived additive Melee Damage bonus on top of a weapon's own
/// authored damage (#3092) — FO3/FNV `STR × 0.5`, per
/// `docs/engine/charal-fnv-fo3-ruleset.md`'s "an **additive** bonus to Melee
/// Weapon damage". #5240 — the GECK *Stats Tab — NPC* page says
/// "Melee Damage: Not used." for NPCs; if an in-engine check confirms the AV
/// never enters NPC attack math, this bonus and the row's `ActorGeneral`
/// scope both narrow to the player (today the bonus reaches every aggressor
/// with the row, including `npc_combat_ai_system`'s) — until then the
/// status quo stands, per the capture's CONFLICTED row. (matching how `resolve_inherited_stats`/similar CHARAL
/// consumers degrade: a missing piece means zero contribution, never a
/// panic). `0.0` — not an error — whenever any link in the chain is
/// unavailable: no [`MeleeDamageConfig`] (the loaded game authors no
/// `MeleeDamage` AVIF at all — FO4, TES), no live [`CharacterRuleset`], no
/// `ActorValues` on the aggressor (a non-actor swinging, or a test fixture
/// that doesn't need this), or the row simply doesn't resolve for this
/// actor. `DerivedOutput::Multiplier` (FO4's `×(1 + STR/10)`) still has no
/// reader — vanilla FO4 authors no AVIF to key a derived row on at all (see
/// `fallout4_ruleset`'s docstring, #3093), so there is nothing here to route
/// it through yet; that gap stays open and undocumented-as-solved rather
/// than papered over with an invented lookup.
pub(crate) fn melee_damage_charal_bonus(world: &World, aggressor: EntityId) -> f32 {
    // #3473 — scoped, not shadowed. `let config = *config;` copied the value
    // but left the original binding (and therefore the `MeleeDamageConfig`
    // read guard) live to the end of the function, so the guard sat under
    // every acquisition below it. The block ends the borrow at the copy.
    let Some(melee_damage_avif) = world
        .try_resource::<MeleeDamageConfig>()
        .map(|config| config.melee_damage_avif)
    else {
        return 0.0;
    };
    // `CharacterRuleset` -> `ActorValues` is the direction settled by #3441
    // (see `docs/engine/ecs.md`'s canonical order): the resource is the
    // outer lock, and the `GetActorValue` arm in
    // `crates/scripting/src/condition/eval.rs` — the only site that reads the
    // component first — clones and drops before touching the ruleset. Do not
    // invert these two.
    let Some(ruleset) = world.try_resource::<CharacterRuleset>() else {
        return 0.0;
    };
    let Some(avs) = world.get::<ActorValues>(aggressor) else {
        return 0.0;
    };
    let level = world
        .get::<CharacterLevel>(aggressor)
        .map_or(1, |level| level.level);
    // #4452 — DerivedScope's consumer contract, the same both-fields check
    // as `GetActorValue` in `crates/scripting/src/condition/eval.rs`: this
    // helper evaluates the row for an *arbitrary* aggressor, so a `PlayerOnly`
    // row must not leak its
    // player formula onto an NPC, and a `Multiplier` row's raw ratio must
    // not be added to weapon damage (#2933's leak shape). Tautologically
    // false for every shipped MeleeDamage row (FO3/FNV's is
    // ActorGeneral + Absolute) — the check exists so a future row cannot
    // silently violate the contract a copy of this helper would skip.
    let Some(formula) = ruleset.derived_formula(melee_damage_avif) else {
        return 0.0;
    };
    if formula.scope != DerivedScope::ActorGeneral
        || formula.kind != DerivedOutput::Absolute
    {
        return 0.0;
    }
    // #5042 — the composer `GetActorValue` shares: the formula plus the
    // modifier layers a constant ability left (FNV `MotorRunnerBuff` +10),
    // or an authored carried value. The bare `derived_value` dropped the
    // ability, so the two CHARAL consumers disagreed on the same actor.
    ruleset.actor_value(melee_damage_avif, &avs, level)
}

/// Base damage from the equipped weapon, or the creature's authored attack, or the flat unarmed baseline.
pub(crate) fn attack_damage(world: &World, aggressor: EntityId) -> f32 {
    // #3762 — a creature's authored `CREA.DATA.Damage`, stamped at spawn as
    // `CreatureAttack`. Checked before the weapon arm only in the sense of
    // the fallback it replaces: a creature carrying an equipped weapon
    // (rare, but authored — brahmin-drovers' pack items aside, a few FNV
    // creatures do equip) still resolves through the weapon arm, because an
    // equipped weapon is the more specific statement about what the actor
    // is swinging. What this arm replaces is the flat `UNARMED_DAMAGE`
    // fallback, which was making every FO3/FNV creature hit for 8.
    //
    // The CHARAL `MeleeDamage` bonus is deliberately NOT added here: the
    // capture document scopes `STR × 0.5` to *Melee Weapon* damage, and a
    // creature's `DATA.Damage` is already its whole authored attack, not a
    // weapon's base to be modified.
    //
    // #3473 — the weapon's damage is snapshotted here, once, so the
    // `EquippedWeapon` read guard dies at the end of this statement.
    // Matching on the `ComponentRef` directly bound it for the whole arm,
    // and the arm calls `melee_damage_charal_bonus`, which nests
    // `MeleeDamageConfig` -> `CharacterRuleset` -> `ActorValues` ->
    // `CharacterLevel` beneath it: a five-deep hold stack established
    // across a helper call, which is exactly what `world.rs`'s "snapshot
    // before you iterate" house rule (#2270) exists to prohibit. It also
    // collapses what used to be two separate `EquippedWeapon` lookups.
    let weapon_damage = world
        .get::<EquippedWeapon>(aggressor)
        .map(|weapon| weapon.damage);
    if weapon_damage.is_none()
        && let Some(attack) = world.get::<CreatureAttack>(aggressor)
            && attack.damage.is_finite() && attack.damage > 0.0 {
                return attack.damage;
            }
    match weapon_damage {
        // The capture document is explicit that Melee Damage is "an
        // additive bonus to Melee Weapon damage" and that "Unarmed has its
        // own stat" (Unarmed Damage, a different AVIF-governed formula) —
        // the two are gated on whether a weapon is actually equipped, not
        // both stacked onto every swing regardless. Wiring Unarmed Damage
        // itself is a separate, deferred gap (#3092's own suggested fix only
        // names Melee Damage); UNARMED_DAMAGE stays the flat engine baseline
        // it always was for the no-weapon case.
        // GAME-2 — GECK *Weapon Damage Formula*: `MeleeDamageActorValue` is a term of Melee Damage
        // only. Gun Damage has none, and Unarmed Damage (hand to hand, animation type 0) takes the
        // Unarmed actor value instead, so a VATS pistol volley gained Strength x 0.5 a shot. The
        // weapon's animation type decides; an unknown one (no record in the index) keeps the bonus.
        Some(damage) => {
            let anim_type = equipped_weapon_anim_type(world, aggressor);
            let melee = anim_type.is_none_or(crate::limbs::is_melee_anim_type);
            let bonus = if melee { melee_damage_charal_bonus(world, aggressor) } else { 0.0 };
            damage.max(0.0) + bonus + melee_arm_condition_penalty(anim_type, world, aggressor, damage)
        }
        None => UNARMED_DAMAGE,
    }
}

/// M65 (SNK-ATK-001 to -004) — whether the player's strike on `target` is a sneak attack, and its damage. It is
/// when the player is in the stance and `target` is unaware of them by the row's bar
/// (`detection::unaware_of_player`; V12). Its damage is the row's (`StealthRules::sneak_attack`): FO3 / FNV a
/// critical times the melee or ranged multiplier; Oblivion the Sneak-mastery ladder for the weapon class; Skyrim
/// the class multiplier through *Mod Sneak Attack Mult* (18), flagged only above 1. A sight-only row keeps the
/// damage and sets the flag. Any other strike is `(damage, false)`.
pub(crate) fn sneak_strike(world: &World, aggressor: EntityId, target: EntityId, damage: f32) -> (f32, bool) {
    if PlayerEntity::get(world) != Some(aggressor)
        || !world.has::<byroredux_core::ecs::components::Sneaking>(aggressor)
        || world.get::<Dead>(target).is_some()
        || !crate::detection::unaware_of_player(world, target)
    {
        return (damage, false);
    }
    let base = world.get::<EquippedWeapon>(aggressor).map(|weapon| weapon.base_form_id);
    let weapon = base.map(|base| {
        world
            .try_resource::<crate::inventory::InventoryCatalog>()
            .and_then(|catalog| catalog.weapon_sneak(base))
            // A weapon the catalog does not describe: no critical data, counted as a one-handed melee weapon
            // (FO3 / FNV and Skyrim animation type 1, Oblivion's `DATA` type 0).
            .unwrap_or(byroredux_core::stealth::SneakWeapon { anim_type: 1, ..Default::default() })
    });
    let rules = world.try_resource::<byroredux_core::stealth::StealthRules>().map(|rules| *rules);
    let sneak_skill = crate::detection::actor_value(world, aggressor, "Sneak");
    // SNK-PERK-005 — Skyrim's *Mod Sneak Attack Mult* over the weapon class's multiplier.
    let mod_sneak_attack_mult =
        |mult| byroredux_scripting::perk_entry_points::compose_sneak_attack_mult(world, aggressor, target, mult);
    rules
        .and_then(|rules| rules.sneak_attack(damage, weapon, sneak_skill, &mod_sneak_attack_mult))
        .unwrap_or((damage, true))
}

/// Whether the weapon `actor` wields ignores a target's Resist Normal Weapons (Oblivion: a silver, daedric or enchanted
/// weapon, `ItemKind::Weapon::ignores_normal_resistance`). An actor with no weapon, or a game that decodes none, reads
/// `false`: its blows are normal ones.
pub(crate) fn weapon_ignores_resistance(world: &World, actor: EntityId) -> bool {
    let Some(base) = world.get::<EquippedWeapon>(actor).map(|weapon| weapon.base_form_id) else {
        return false;
    };
    world
        .try_resource::<crate::components::LoadedCellIndex>()
        .is_some_and(|index| item_ignores_resistance(index.items.get(&base).map(|item| &item.kind)))
}

/// Whether `weapon` (an item record's kind) is a weapon that ignores Resist Normal Weapons; `false` for anything else.
/// The one reading of the flag for every hit producer: the wielded weapon above, and a script's `UseWeapon` (#7234).
pub(crate) fn item_ignores_resistance(weapon: Option<&byroredux_plugin::esm::records::ItemKind>) -> bool {
    matches!(weapon, Some(byroredux_plugin::esm::records::ItemKind::Weapon { ignores_normal_resistance: true, .. }))
}

/// The `WEAP` animation type of `aggressor`'s equipped weapon, from its record: `None` with no weapon, no
/// loaded index or no record. Tells a melee weapon from a gun and hand to hand (GAME-2, VATS-LIMB-011).
pub(crate) fn equipped_weapon_anim_type(world: &World, aggressor: EntityId) -> Option<u8> {
    let weapon = world.get::<EquippedWeapon>(aggressor).map(|weapon| weapon.base_form_id)?;
    world.try_resource::<crate::components::LoadedCellIndex>().and_then(|index| match &index.items.get(&weapon)?.kind {
        byroredux_plugin::esm::records::ItemKind::Weapon { anim_type, .. } => Some(*anim_type),
        _ => None,
    })
}

/// Record the body location a killing blow struck on `target`'s [`DismemberRecord`] (VATS-LIMB-008), creating the
/// record on first use. A world with no storage for it records nothing.
pub(crate) fn record_killing_blow(world: &World, target: EntityId, location: u8) {
    use byroredux_core::character::DismemberRecord;
    if let Some(mut records) = world.query_mut::<DismemberRecord>() {
        match records.get_mut(target) {
            Some(record) => record.killing_blow = Some(location),
            None => {
                records.insert(target, DismemberRecord { gone: 0, killing_blow: Some(location) });
            }
        }
    }
}

/// What `actor` blocks with. Where the hands are modelled (Skyrim; Hand Equipment HND-READ-004) the left
/// hand answers: a shield, else a torch or weapon in either hand (UESP *Skyrim:Block*: "To block with a
/// shield or torch, equip one to your left hand"), else bare hands. Elsewhere the shield's biped bit and
/// the wielded weapon do (Oblivion).
pub(crate) fn block_guard(
    world: &World,
    model: byroredux_core::character::BlockModel,
    actor: EntityId,
) -> (byroredux_core::character::BlockGuard, Option<u32>) {
    use byroredux_core::character::BlockGuard;
    use byroredux_scripting::hands::{hand_item, Hand, HandCatalog, HandItem};
    if world.try_resource::<HandCatalog>().is_some_and(|catalog| catalog.is_active()) {
        let (left, right) = (hand_item(world, actor, Hand::Left), hand_item(world, actor, Hand::Right));
        return match (left, right) {
            (HandItem::Shield { base, .. }, _) => (BlockGuard::Shield, Some(base)),
            (HandItem::Weapon { .. } | HandItem::Torch { .. }, _) | (_, HandItem::Weapon { .. }) => (BlockGuard::Weapon, None),
            _ => (BlockGuard::Hands, None),
        };
    }
    let shield = model.legacy_shield_bit().is_some_and(|bit| {
        world.get::<byroredux_core::ecs::components::EquipmentSlots>(actor)
            .is_some_and(|slots| slots.occupants[usize::from(bit)].is_some())
    });
    let guard = if shield {
        BlockGuard::Shield
    } else if world.has::<EquippedWeapon>(actor) {
        BlockGuard::Weapon
    } else {
        BlockGuard::Hands
    };
    (guard, None)
}

/// What the target's worn armor and Resist Normal Weapons stop of a weapon hit, as shares (0 to 1).
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct WeaponDefense {
    pub(crate) armor_stopped: f32,
    pub(crate) resisted: f32,
}

impl WeaponDefense {
    /// The share of the hit that gets through both.
    pub(crate) fn factor(self) -> f32 {
        (1.0 - self.armor_stopped) * (1.0 - self.resisted)
    }
}

/// Oblivion's armor rating and Resist Normal Weapons against an actor's weapon hit (UESP *Oblivion:The Complete Damage
/// Formula*; `ArmorRatingModel`), or `None` where the game has no such rule or the hit is not an actor's (a trap or a script's).
/// The combined rating is the sum of the pieces the target wears, each worth its `ARMO` rating at the wearer's Light or Heavy
/// Armor (a piece covering several slots counts once), capped; a Master Sneak attack ignores it. A blow from an aggressor
/// that wields no weapon and is not the player's arrow is outside the resistance when it is a creature's natural attack or
/// a fist at Journeyman Hand to Hand (#7195, `ArmorRatingModel::unarmed_ignores_resistance`); a negative resistance is a
/// weakness and raises the hit. The test rests on `EquippedWeapon` and `arrow` alone (#7234): every shot and script strike
/// lands through the `TrapHit` flush with `projectile: 0`, so the projectile id tells nothing apart. A shooter firing a
/// weapon it does not wield (a script's `UseWeapon`) would read as unarmed; no Oblivion path produces one (no UseWeapon
/// procedure, NPC archery or scripted fire), and a producer that adds one must carry the weapon.
/// Not modelled: armor condition (read as full) and Shield-like boosting effects.
pub(crate) fn weapon_defense(world: &World, event: &byroredux_scripting::HitEvent, target: EntityId) -> Option<WeaponDefense> {
    let model = *world.try_resource::<ArmorRatingModel>()?;
    world.get::<ActorVitals>(event.aggressor)?;
    let skill = |name: &str| crate::detection::actor_value(world, target, name);
    let (light, heavy) = (skill("LightArmor"), skill("HeavyArmor"));
    let mut combined = 0.0;
    if let (Some(slots), Some(inventory), Some(index)) = (
        world.get::<EquipmentSlots>(target).map(|slots| (*slots).clone()),
        world.get::<Inventory>(target).map(|inventory| (*inventory).clone()),
        world.try_resource::<crate::components::LoadedCellIndex>().map(|index| index.0.clone()),
    ) {
        let mut seen = Vec::new();
        for row in slots.occupants.iter().flatten() {
            if seen.contains(&row.0) {
                continue;
            }
            seen.push(row.0);
            let Some(stack) = inventory.items.get(row.0 as usize) else { continue };
            if let Some(ItemKind::Armor { armor_rating_x100, armor_type, .. }) = index.items.get(&stack.base_form_id).map(|item| &item.kind) {
                combined += model.piece_rating(*armor_rating_x100, if *armor_type == Some(1) { heavy } else { light });
            }
        }
    }
    let master_sneak = event.sneak_attack && model.is_master_sneak(crate::detection::actor_value(world, event.aggressor, "Sneak"));
    let through_armor = model.armor_factor(combined, master_sneak);
    let unarmed = !event.arrow && world.get::<EquippedWeapon>(event.aggressor).is_none();
    let ignores_resistance = event.ignores_resistance
        || (unarmed
            && model.unarmed_ignores_resistance(
                world.get::<byroredux_core::ecs::components::CreatureActor>(event.aggressor).is_some(),
                crate::detection::actor_value(world, event.aggressor, "HandToHand"),
            ));
    let through_resistance = weapon_resistance_factor(skill("ResistNormalWeapons"), ignores_resistance);
    Some(WeaponDefense { armor_stopped: 1.0 - through_armor, resisted: 1.0 - through_resistance })
}

/// Install (or, for a game without armor-rating rules, remove) the
/// [`ArmorRatingModel`](byroredux_core::character::ArmorRatingModel) for a freshly loaded index, retuned by `fMaxArmorRating`.
pub(crate) fn install_armor_rating_model(world: &mut World, index: &byroredux_plugin::esm::records::EsmIndex) {
    match index.character_rules.armor_rating() {
        Some(model) => {
            world.insert_resource(model.with_gmst(|name| index.game_setting_float(name)));
        }
        None => {
            world.remove_resource::<ArmorRatingModel>();
        }
    }
}

/// Install (or, for a game without fall damage, remove) the [`FallModel`](byroredux_core::character::FallModel) for a freshly
/// loaded index, retuned by the load order's `fJumpFall*` settings (#7056).
pub(crate) fn install_fall_model(world: &mut World, index: &byroredux_plugin::esm::records::EsmIndex) {
    match index.character_rules.fall() {
        Some(model) => {
            world.insert_resource(model.with_gmst(|name| index.game_setting_float(name)));
        }
        None => {
            world.remove_resource::<byroredux_core::character::FallModel>();
        }
    }
}

/// Install (or, for a game without block rules, remove) the [`BlockModel`](byroredux_core::character::BlockModel) for a
/// freshly loaded index.
pub(crate) fn install_block_model(world: &mut World, index: &byroredux_plugin::esm::records::EsmIndex) {
    match index.character_rules.block() {
        Some(model) => {
            world.insert_resource(model.with_gmst(|name| index.game_setting_float(name)));
        }
        None => {
            world.remove_resource::<byroredux_core::character::BlockModel>();
        }
    }
}

/// New Vegas Damage Threshold (M47.2): the flat damage an actor's DT absorbs
/// from each hit. Installed when the load order authors both the
/// `AVDamageThreshold` actor value (the GECK *Stats List*: "the actor's base
/// Damage Threshold level") and `fMinDamMultiplier` — New Vegas; Fallout 3
/// authors neither.
#[derive(Debug, Clone, Default)]
pub(crate) struct DamageThresholdRules {
    /// The `AVDamageThreshold` AVIF FormID.
    pub actor_value: u32,
    /// `fMinDamMultiplier` — "the proportion of damage an actor takes from a
    /// shot that would be negated by their Damage Threshold" (GECK, 0.2).
    pub min_damage_mult: f32,
    /// Each armor's `DNAM` DT, for the armors that author one.
    pub armor_dt: HashMap<u32, f32>,
}
impl Resource for DamageThresholdRules {}

/// `target`'s Damage Threshold: its `DamageThreshold` actor value plus the DT
/// of every armor it has equipped. Each guard is released before the next is
/// taken (#3580's order-independence).
pub(crate) fn damage_threshold(world: &World, rules: &DamageThresholdRules, target: EntityId) -> f32 {
    use byroredux_core::ecs::components::{ActorValues, EquipmentSlots, Inventory};
    let base = world
        .get::<ActorValues>(target)
        .map_or(0.0, |values| values.current(rules.actor_value));
    let Some(equipped) = world
        .get::<EquipmentSlots>(target)
        .map(|slots| slots.equipped_indices().collect::<Vec<_>>())
    else {
        return base;
    };
    let worn: Vec<u32> = world
        .get::<Inventory>(target)
        .map(|inventory| {
            equipped
                .iter()
                .filter_map(|index| inventory.items.get(index.0 as usize))
                .map(|stack| stack.base_form_id)
                .collect()
        })
        .unwrap_or_default();
    let mut seen = std::collections::HashSet::new();
    base + worn
        .into_iter()
        .filter(|form_id| seen.insert(*form_id))
        .filter_map(|form_id| rules.armor_dt.get(&form_id))
        .sum::<f32>()
}

/// `damage` after the target's Damage Threshold, perk-composed
/// (`compose_damage_threshold`): `max(damage − DT, damage ·
/// fMinDamMultiplier)`, the GECK's floor on what DT can negate. Unchanged
/// where the load order has no DT.
pub(crate) fn apply_damage_threshold(world: &World, aggressor: EntityId, target: EntityId, damage: f32) -> f32 {
    let Some(rules) = world
        .try_resource::<DamageThresholdRules>()
        .map(|rules| (*rules).clone())
    else {
        return damage;
    };
    let base = damage_threshold(world, &rules, target);
    let threshold = byroredux_scripting::perk_entry_points::compose_damage_threshold(
        world, aggressor, target, base,
    )
    .max(0.0);
    (damage - threshold).max(damage * rules.min_damage_mult)
}

/// The share of a physical attack stopped by the target's guard and Block skill.
pub(crate) fn target_block(world: &World, event: &byroredux_scripting::HitEvent, target: EntityId) -> Option<f32> {
    use byroredux_core::character::BlockModel;
    let model = *world.try_resource::<BlockModel>()?;
    if !world.query::<MeleeState>()?.get(target)?.blocking {
        return None;
    }
    world.get::<ActorVitals>(event.aggressor)?;
    let skill = crate::detection::actor_value(world, target, "Block");
    let (guard, shield_form) = block_guard(world, model, target);
    match model {
        BlockModel::Oblivion => byroredux_core::character::block::oblivion_block_reduction(
            skill, guard, world.has::<EquippedWeapon>(event.aggressor),
        ),
        BlockModel::Skyrim(model) => {
            let hit = event.physical?;
            if !incoming_within_guard(world, target, event.aggressor, hit.toward_source, model.half_angle_degrees) {
                return None;
            }
            let base_rating = match shield_form {
                Some(form) => shield_base_armor(world, form)?,
                None => hit.weapon_base_damage,
            };
            model.reduction(skill, guard, base_rating, event.power_attack)
        }
    }
}

fn incoming_within_guard(
    world: &World,
    defender: EntityId,
    attacker: EntityId,
    toward_source: Option<byroredux_core::math::Vec3>,
    half_angle_degrees: f32,
) -> bool {
    use byroredux_core::ecs::components::GlobalTransform;
    use byroredux_core::math::{Quat, Vec3};

    let position = |actor| world.get::<GlobalTransform>(actor).map(|pose| pose.translation);
    let toward_source = toward_source.or_else(|| {
        position(attacker).zip(position(defender)).map(|(source, target)| source - target)
    });
    let rotation = if Some(defender) == PlayerEntity::get(world) {
        // The character capsule keeps its own rotation. Block follows the camera's current yaw.
        world.try_resource::<crate::components::InputState>().map(|input| Quat::from_rotation_y(input.yaw))
    } else {
        world.get::<GlobalTransform>(defender).map(|pose| pose.rotation)
    };
    let Some(rotation) = rotation else { return false };
    let forward = rotation * Vec3::NEG_Z;
    let horizontal = |v: Vec3| Vec3::new(v.x, 0.0, v.z).try_normalize();
    horizontal(forward).zip(toward_source.and_then(horizontal)).is_some_and(|(forward, toward)| {
        forward.dot(toward) >= half_angle_degrees.to_radians().cos()
    })
}

fn shield_base_armor(world: &World, form: u32) -> Option<f32> {
    let index = world.try_resource::<crate::components::LoadedCellIndex>()?;
    match index.items.get(&form)?.kind {
        byroredux_plugin::esm::records::ItemKind::Armor { armor_rating_x100, .. } => Some(armor_rating_x100 as f32 / 100.0),
        _ => None,
    }
}

/// Apply `damage` to `target`'s health. Returns `(before, after)` or `None` if `target` lacks `ActorValues`.
pub(crate) fn apply_health_damage(
    world: &World,
    target: EntityId,
    health_form_id: u32,
    damage: f32,
) -> Option<(f32, f32)> {
    let mut values = world.query_mut::<ActorValues>()?;
    let values = values.get_mut(target)?;
    let before = values.current(health_form_id);
    values.apply_damage(health_form_id, damage.max(0.0));
    Some((before, values.current(health_form_id)))
}

/// Register all combat systems in the scheduler.
///
/// This combines:
/// - Input systems (attack/block/ready weapon edges)
/// - Damage systems (hit resolution, damage pass, VATS camera, faction hostility)
/// - Feedback systems (combat sounds, death takes, stagger animations)
///
/// The registration order follows the producer-before-consumer contract:
/// 1. Input systems produce HitEvent
/// 2. Damage systems consume HitEvent and produce health changes
/// 3. Feedback systems consume damage/death events for animations/sounds
pub(crate) fn register_combat(scheduler: &mut byroredux_core::ecs::Scheduler) {
    // Input systems: Attack/Block/ReadyWeapon edges, melee/gun resolution
    crate::boot::schedule::update::combat::combat_input::register_combat_input_systems(scheduler);
    // Damage systems: HitEvent resolution, damage pass, VATS camera, faction hostility
    crate::boot::schedule::update::player_animation::combat_damage::register_combat_damage_systems(scheduler);
    // Feedback systems: combat sounds, death animations, stagger
    crate::boot::schedule::post_update::combat_feedback::register_combat_feedback_systems(scheduler);
}