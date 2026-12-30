//! Essential and Protected actors, and bleedout (M47.2).
//!
//! The Fallout 4 CK *Actor* page: "Essential actors cannot be killed. When
//! they reach 0 health, they go into a special 'bleedout' state and recover
//! over time. Protected actors are treated as essential to all damage except
//! that delivered by the player. The player is the only one allowed to kill a
//! Protected actor." The CK *Quest Alias Tab* adds that an alias's Essential /
//! Protected flag applies "while in the alias", and the *Kill* console page
//! calls the state "unconscious (in their normal temporary 'bleedout'
//! state)", so a bleeding actor counts as unconscious for every #5017
//! consumer ([`crate::is_unconscious`]).
//!
//! Recovery follows the GECK *fEssentialDeathTime* page: "the time (in
//! seconds) that an NPC marked essential will remain unconscious before
//! getting back up", with `fEssentialHealthPercentReGain` of its health (the
//! CK *Settings* table). [`install_bleedout_rules`] reads both settings from
//! the load order, else the engine defaults.
//!
//! A game whose profile has no death time (Starfield, FO76) times the
//! bleedout from the actor's own records instead. Starfield authors per-race
//! and per-NPC bleedout data (`RaceRecord::bleedout`,
//! `NpcRecord::bleedout_override`: Time Min/Max, Recover Chance, Health Drain
//! Rate) and `fEssentialHostileDeathTimeMult`, and no source says how they
//! combine. **Engine choice, not the game's rule (#6259, owner's call
//! 2026-12-07):** the actor gets back up after the midpoint of Time Min/Max,
//! and the other values are ignored. An actor whose records author no time
//! (FO76, Starfield's zero-time races) stays down until a script
//! `Resurrect`s it, and [`spare_from_death`] warns once.

use byroredux_core::ecs::components::{ActorValues, ActorVitals, Dead};
use byroredux_core::ecs::storage::EntityId;
use byroredux_core::ecs::{Component, Resource, SparseSetStorage, World};
use byroredux_plugin::esm::records::actor::BleedoutData;
use byroredux_plugin::esm::records::{
    EsmIndex, NpcRecord, RaceRecord, ALIAS_FLAG_ESSENTIAL, ALIAS_FLAG_PROTECTED,
};

/// The base record's Essential / Protected flags, resolved through the
/// template's "Use Base Data" and stamped at spawn, with the actor's own
/// recovery time where its records author one. Rebuilt from the load order at
/// every spawn, so not saved.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct ActorProtection {
    pub essential: bool,
    pub protected: bool,
    /// Seconds down on a game with no death-time setting (module doc,
    /// #6259). Stamped whether or not a flag is set: a quest alias or a
    /// script can make any actor essential.
    pub recovery_secs: Option<f32>,
}

impl Component for ActorProtection {
    type Storage = SparseSetStorage<Self>;
}

impl ActorProtection {
    /// The base record's Essential / Protected flags, decoded per game at
    /// the parse boundary (`parse_npc`, #5921), and the recovery time from
    /// its bleedout override, else from `race`. `None` when there is neither
    /// flag nor time, so such actors carry no component.
    pub fn from_record(npc: &NpcRecord, race: Option<&RaceRecord>) -> Option<Self> {
        let protection = Self {
            essential: npc.essential,
            protected: npc.protected,
            recovery_secs: authored_recovery_secs(npc.bleedout_override)
                .or_else(|| authored_recovery_secs(race.and_then(|race| race.bleedout))),
        };
        (protection.essential || protection.protected || protection.recovery_secs.is_some())
            .then_some(protection)
    }
}

/// The midpoint of the authored Time Min / Max (module doc: an engine choice),
/// or `None` when the records author no positive time.
fn authored_recovery_secs(data: Option<BleedoutData>) -> Option<f32> {
    let data = data?;
    let midpoint = (data.time_min + data.time_max) * 0.5;
    (midpoint.is_finite() && midpoint > 0.0).then_some(midpoint)
}

/// Script `ActorBase.SetEssential` / `SetProtected` overrides, by actor
/// base FormID. Each flag is `None` until a script sets it; setting one flag
/// clears the other (CK *SetEssential - ActorBase*: "If the actor is protected
/// and you set the essential flag, the protected flag will be removed").
/// Saved.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
#[cfg_attr(feature = "save", derive(serde::Serialize, serde::Deserialize))]
pub struct ActorBaseProtectionOverrides(
    #[cfg_attr(feature = "save", serde(with = "byroredux_core::stable_form_id::map"))]
    pub std::collections::HashMap<u32, (Option<bool>, Option<bool>)>,
);

impl Resource for ActorBaseProtectionOverrides {}

impl ActorBaseProtectionOverrides {
    /// `SetEssential(value)` (`protected == false`) or `SetProtected(value)`.
    pub fn set(&mut self, base: u32, protected: bool, value: bool) {
        let (essential, protect) = self.0.entry(base).or_default();
        let (flag, other) = if protected {
            (protect, essential)
        } else {
            (essential, protect)
        };
        *flag = Some(value);
        if value {
            *other = Some(false);
        }
    }
}

/// `entity`'s base flags: its spawn stamp under any script override of its
/// base (`SceneAliasCandidate::base_form_id`).
fn base_protection(world: &World, entity: EntityId) -> ActorProtection {
    let stamp = world
        .get::<ActorProtection>(entity)
        .map(|protection| *protection)
        .unwrap_or_default();
    let Some(base) = world
        .get::<crate::scene::SceneAliasCandidate>(entity)
        .map(|candidate| candidate.base_form_id)
    else {
        return stamp;
    };
    let Some((essential, protected)) = world
        .try_resource::<ActorBaseProtectionOverrides>()
        .and_then(|overrides| overrides.0.get(&base).copied())
    else {
        return stamp;
    };
    ActorProtection {
        essential: essential.unwrap_or(stamp.essential),
        protected: protected.unwrap_or(stamp.protected),
        ..stamp
    }
}

/// An actor in bleedout: down, and back up when `remaining_secs` runs out.
/// Saved, so a save taken mid-bleedout reloads the actor still down.
#[derive(Debug, Clone, Copy, PartialEq)]
#[cfg_attr(feature = "save", derive(serde::Serialize, serde::Deserialize))]
pub struct Bleedout {
    /// `None` when neither the game nor the actor's records give a time: the
    /// actor stays down (#6259, module doc). #5858 — this was
    /// `f32::INFINITY`, which a save writes as JSON `null` and the load then
    /// rejects.
    pub remaining_secs: Option<f32>,
}

impl Component for Bleedout {
    type Storage = SparseSetStorage<Self>;
}

/// `fEssentialDeathTime` and `fEssentialHealthPercentReGain`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BleedoutRules {
    /// `None` on a game with no death-time setting (Starfield, FO76), where
    /// each actor's [`ActorProtection::recovery_secs`] applies.
    pub death_time_secs: Option<f32>,
    pub health_regain: f32,
}

impl Resource for BleedoutRules {}

/// The engine default for `fEssentialHealthPercentReGain`.
const HEALTH_REGAIN_DEFAULT: f32 = 0.3;

/// Install [`BleedoutRules`] for a load order: its authored settings
/// (Skyrim.esm and Fallout4.esm author a 20 s death time), else the engine
/// defaults, read from each executable's setting table (Fallout3.exe,
/// SkyrimSE.exe, Fallout4.exe hold the value before a pointer to the name;
/// Oblivion.exe loads it as a constant beside the name). They agree with the
/// GECK (10 s) and the Skyrim CK *Settings* table (0.3). The per-game death
/// time is the character profile's row (#5921); a profile without one
/// (Starfield's executable carries no `fEssentialDeathTime`) gets none.
pub fn install_bleedout_rules(world: &mut World, index: &EsmIndex) {
    let death_time_secs = index
        .character_rules
        .essential_death_time_secs()
        .map(|default| index.game_setting_float("fEssentialDeathTime").unwrap_or(default));
    world.insert_resource(BleedoutRules {
        death_time_secs,
        health_regain: index
            .game_setting_float("fEssentialHealthPercentReGain")
            .unwrap_or(HEALTH_REGAIN_DEFAULT),
    });
}

/// How long `actor` stays down: the game's death time, else the time its own
/// records author (#6259).
fn recovery_time(world: &World, actor: EntityId) -> Option<f32> {
    let death_time = world
        .try_resource::<BleedoutRules>()
        .and_then(|rules| rules.death_time_secs);
    death_time.or_else(|| {
        world
            .get::<ActorProtection>(actor)
            .and_then(|protection| protection.recovery_secs)
    })
}

/// Whether `entity` is essential: its base record (under any script
/// override), or a running quest's Essential alias holding it.
pub fn is_essential(world: &World, entity: EntityId) -> bool {
    base_protection(world, entity).essential
        || crate::scene::running_alias_flags_of_entity(world, entity, ALIAS_FLAG_ESSENTIAL) != 0
}

/// [`is_essential`] for a caller that holds `QuestStageState`: a fragment guard evaluated under the quest write
/// guards reads quest status from them, not through a second guard (#7802).
pub fn is_essential_with_stages(world: &World, entity: EntityId, stages: &crate::quest_stages::QuestStageState) -> bool {
    base_protection(world, entity).essential
        || crate::scene::running_alias_flags_of_entity_in(world, entity, ALIAS_FLAG_ESSENTIAL, Some(stages)) != 0
}

/// Whether `entity` is protected: its base record, or a running quest's
/// Protected alias holding it.
pub fn is_protected(world: &World, entity: EntityId) -> bool {
    base_protection(world, entity).protected
        || crate::scene::running_alias_flags_of_entity(world, entity, ALIAS_FLAG_PROTECTED) != 0
}

pub fn is_bleeding_out(world: &World, entity: EntityId) -> bool {
    world.get::<Bleedout>(entity).is_some()
}

/// Called by every death producer when `victim`'s health reaches zero,
/// before it marks the actor [`Dead`]: an essential victim, or a protected
/// one not killed by the player, goes into (or stays in) bleedout instead,
/// and the producer skips the death. The player is never spared.
pub fn spare_from_death(world: &World, victim: EntityId, killer: Option<EntityId>) -> bool {
    let player = crate::papyrus_demo::PapyrusPlayerEntity::get(world);
    if Some(victim) == player {
        return false;
    }
    let spared = is_essential(world, victim)
        || (killer.is_none_or(|killer| Some(killer) != player) && is_protected(world, victim));
    if !spared {
        if let Some(mut bleedouts) = world.query_mut::<Bleedout>() {
            bleedouts.remove(victim);
        }
        return false;
    }
    if is_bleeding_out(world, victim) {
        return true;
    }
    let remaining_secs = recovery_time(world, victim);
    let Some(mut bleedouts) = world.query_mut::<Bleedout>() else {
        return true;
    };
    bleedouts.insert(victim, Bleedout { remaining_secs });
    match remaining_secs {
        Some(secs) => log::info!("Actor {victim} enters bleedout for {secs} s"),
        None => {
            log::info!("Actor {victim} enters bleedout with no recovery time");
            warn_no_recovery_time_once();
        }
    }
    true
}

/// #6259 — say once per run that an actor with no recovery time is this
/// engine's gap, not the game's rule.
fn warn_no_recovery_time_once() {
    static WARNED: std::sync::Once = std::sync::Once::new();
    WARNED.call_once(|| {
        log::warn!(
            "bleedout: neither this game nor this actor's records give a recovery time \
             (#6259); it stays down until a script Resurrects it"
        );
    });
}

/// Count every bleedout down and get the actor back up when it runs out,
/// with `fEssentialHealthPercentReGain` of its undamaged health.
pub fn bleedout_system(world: &World, dt: f32) {
    let Some(rules) = world.try_resource::<BleedoutRules>().map(|rules| *rules) else {
        return;
    };
    // #6259 — a bleedout with no timer (a save made before its game had one)
    // picks one up. Looked up with no `Bleedout` guard held.
    let untimed: Vec<EntityId> = world
        .query::<Bleedout>()
        .map(|bleedouts| {
            bleedouts
                .iter()
                .filter(|(_, state)| state.remaining_secs.is_none())
                .map(|(entity, _)| entity)
                .collect()
        })
        .unwrap_or_default();
    let timers: Vec<(EntityId, f32)> = untimed
        .into_iter()
        .filter_map(|entity| recovery_time(world, entity).map(|secs| (entity, secs)))
        .collect();
    let mut recovered = Vec::new();
    if let Some(mut bleedouts) = world.query_mut::<Bleedout>() {
        for (entity, secs) in timers {
            if let Some(state) = bleedouts.get_mut(entity) {
                state.remaining_secs = Some(secs);
            }
        }
        for (entity, state) in bleedouts.iter_mut() {
            let Some(remaining_secs) = state.remaining_secs.as_mut() else {
                continue;
            };
            *remaining_secs -= dt;
            if *remaining_secs <= 0.0 {
                recovered.push(entity);
            }
        }
        for &entity in &recovered {
            bleedouts.remove(entity);
        }
    }
    for entity in recovered {
        if world.get::<Dead>(entity).is_some() {
            continue;
        }
        let Some(health) = world.get::<ActorVitals>(entity).map(|vitals| vitals.health) else {
            continue;
        };
        let Some(mut values) = world.query_mut::<ActorValues>() else {
            continue;
        };
        let Some(values) = values.get_mut(entity) else {
            continue;
        };
        let Some(undamaged) = values.get(health).map(|value| value.undamaged()) else {
            continue;
        };
        let target = rules.health_regain * undamaged;
        let current = values.current(health);
        if current < target {
            values.restore(health, target - current);
        }
        log::info!("Actor {entity} recovers from bleedout at {target:.1} health");
    }
}

pub fn register(world: &mut World) {
    world.register::<ActorProtection>();
    world.register::<Bleedout>();
    world.init_resource::<ActorBaseProtectionOverrides>();
}

/// #6705 — this subsystem's saved column(s). Called by the binary's `build_save_registry` in its
/// row order (the schema fingerprint is order-sensitive).
#[cfg(feature = "save")]
pub fn register_saved(registry: &mut byroredux_save::SaveRegistry) {
    // M47.2 — an essential actor saved mid-bleedout reloads still down.
    registry.register_replacing_component::<Bleedout>("Bleedout");
}

/// #6705 — this subsystem's saved column(s). Called by the binary's `build_save_registry` in its
/// row order (the schema fingerprint is order-sensitive).
#[cfg(feature = "save")]
pub fn register_saved_actor_base_protection_overrides(registry: &mut byroredux_save::SaveRegistry) {
    // M47.2 — script ActorBase.SetEssential / SetProtected.
    registry.register_resource::<ActorBaseProtectionOverrides>("ActorBaseProtectionOverrides");
}

#[cfg(test)]
mod tests;
