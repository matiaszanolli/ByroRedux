//! Ambient faction hostility (#4414): an NPC that sees an actor it would
//! attack starts combat against it, with no script involved.
//!
//! Before this, only `Actor.StartCombat` put an NPC into combat, so a
//! bandit camp stood idle while the player walked through it. This system
//! is the combat-start half. The fight itself is the existing
//! `npc_combat_ai_system`, which this arms by inserting the same
//! [`AiCombatState`] `StartCombat` does.
//!
//! ## The rules, and where each comes from
//!
//! - **Reaction** (how a perceiver treats a target). An override set by
//!   `Faction.SetEnemy` ([`FactionRelations`]) wins, then the load order's
//!   authored `XNAM` relation (the SDK `FactionRelationshipCatalog`), and
//!   finally Neutral: "This is how all factions relate to each other by
//!   default" (CK / GECK Faction). Relations are directed. Fellow members of
//!   one faction are allies only because the data says so: vanilla authors
//!   the self-relation explicitly, and no engine-added implicit rule is
//!   documented.
//! - **Aggression** (CK / GECK "AI Data"). Unaggressive "will not initiate
//!   combat". Aggressive attacks Enemies, Very Aggressive attacks Enemies
//!   and Neutrals, and Frenzied attacks anyone. Friends and Allies are never
//!   attacked except by Frenzied actors. Cowardly actors "NEVER engage in
//!   combat under any circumstances".
//! - **Aggro radius.** With "Aggro Radius Behavior" set, a Neutral or Enemy
//!   inside [`ActorAiData::attack_radius`] is attacked at once, whatever the
//!   actor's aggression. The warn behaviour of the outer radii is not
//!   modelled.
//! - **Detection range.** `fSneakMaxDistance`, times
//!   `fSneakExteriorDistanceMult` outdoors (CK Detection: "Actors within the
//!   detection radius (fSneakMaxDistance)"). Without that GMST there is no
//!   [`DetectionConfig`](crate::detection::DetectionConfig) and no ambient hostility at all. The range is not
//!   invented.
//!
//! ## Engine policy (no source documents the original)
//!
//! - **Several factions per actor.** A perceiver never attacks a target if
//!   any faction pair between them is Friend or Ally. Otherwise any Enemy
//!   pair makes the target an Enemy, and anything else is Neutral. How the
//!   original engine combines conflicting memberships is undocumented.
//! - **Contact goes through [`crate::detection::detects`].** Toward the player
//!   it is the detection tick's level (Seen), which weighs the game's
//!   detection terms (sound, light, sneak skill, view cone; SNK-USE-002);
//!   toward anyone else it is the actor-to-actor sight test, range and line
//!   of sight through solid geometry (#7866).
//! - **Evaluation runs every [`EVALUATION_PERIOD_SECS`]**, not per frame,
//!   and the nearest visible target is chosen.
//! - **A faction rank below zero is not membership.** Bethesda content uses
//!   rank -1 to take an actor out of a faction.
//! - **Ambient combat ends when contact is lost** (#4816). Each evaluation
//!   re-checks every combat this system started against the same range and
//!   contact test that started it; after [`DISENGAGE_GRACE_SECS`] without
//!   contact the combat is dropped and the actor's package resumes. Neither
//!   `Skyrim.esm` nor `FalloutNV.esm` authors a lose-target time (FNV's
//!   `iCombatTargetLostRemoveSearchCount` counts searches, and the search
//!   behaviour itself is not modelled). A script's `StartCombat` is never
//!   dropped this way; `StopCombat` ends it.
//! - **A landed hit starts combat** (#7678, [`provocation_system`]). The
//!   struck actor turns on its attacker whatever the faction standing, as
//!   an ambient engagement, so the retaliation ends on the same lost-contact
//!   rule; a Cowardly one runs instead. Friends and allies, the unconscious,
//!   restrained, ghosts and actors already fighting are left as they are.
//! - **A restrained actor** (`SetRestrained`, #7690) "will not move from
//!   their current position, or enter combat" (GECK, Oblivion / FO3 / FNV):
//!   there it is not a perceiver and its fight is dropped. Skyrim+ (CK) says
//!   only that it will not move and keeps thinking, so it still arms and
//!   strikes what is within reach, but never chases.

use byroredux_core::ecs::components::{ActorVitals, AmbushBehavior, Dead, FactionRanks, GlobalTransform};
use byroredux_core::ecs::sparse_set::SparseSetStorage;
use byroredux_core::ecs::storage::Component;
use byroredux_core::ecs::{EntityId, World};
use byroredux_core::math::Vec3;
use byroredux_plugin::esm::records::{ActorAiData, Aggression, Confidence};
use byroredux_scripting::{AiCombatState, FactionRelations, LoadOrderIdentity};
use byroredux_sdk::identity::FormRef;
use byroredux_sdk::relationships::{CombatReaction, FactionRelationshipCatalog};
use std::collections::{HashMap, HashSet};

/// The translated starting-disposition inputs for one load order. Kept with
/// the load-order resolver, so cancellation restores it with the identity.
#[derive(Clone, Debug)]
pub(crate) struct DispositionData {
    model: byroredux_core::character::DispositionModel,
    personality: u32,
    aggression: u32,
    responsibility: u32,
    races: HashMap<(u32, u32), i32>,
    special_factions: HashSet<u32>,
}

impl DispositionData {
    pub(crate) fn from_index(index: &byroredux_plugin::esm::records::EsmIndex) -> Option<Self> {
        let model = index.character_rules.build_disposition(|name| index.game_setting_float(name))?;
        Some(Self {
            model,
            personality: index.actor_value_form_id("Personality")?,
            aggression: index.actor_value_form_id("Aggression")?,
            responsibility: index.actor_value_form_id("Responsibility")?,
            races: index.races.iter().flat_map(|(&source, race)| {
                race.race_reactions.iter().map(move |&(target, value)| ((source, target), value))
            }).collect(),
            special_factions: index.factions.iter().filter_map(|(&form, faction)|
                (faction.flags & 8 != 0).then_some(form)).collect(),
        })
    }
}

/// Oblivion.exe 0x467920 chooses the strongest positive shared-faction
/// reaction first, otherwise the most negative nonzero directed relation.
fn disposition_faction(
    from: &FactionRanks,
    to: &FactionRanks,
    data: &DispositionData,
    identity: &LoadOrderIdentity,
    catalog: &FactionRelationshipCatalog,
    ledger: Option<&byroredux_scripting::obscript_ledger::ObScriptLedger>,
) -> (i32, i32) {
    let mut shared = None;
    let mut other = None;
    for &(source, source_rank) in &from.0 {
        if source_rank < 0 { continue; }
        for &(target, rank) in &to.0 {
            if rank < 0 || data.special_factions.contains(&target) { continue; }
            let value = ledger.and_then(|l| l.reaction_override(source, target))
                .map(|v| v as i32)
                .or_else(|| {
                    let a = identity.form_ref(source)?;
                    let b = identity.form_ref(target)?;
                    catalog.relationship(a, b).map(|r| r.modifier())
                }).unwrap_or(0);
            if source == target {
                if value > shared.map_or(0, |(v, _)| v) { shared = Some((value, i32::from(rank))); }
            } else if value != 0 && other.is_none_or(|(v, _)| value < v) {
                other = Some((value, i32::from(rank)));
            }
        }
    }
    shared.or(other).unwrap_or((0, -1))
}

fn rated_attack(world: &World, actor: EntityId, target: EntityId) -> Option<bool> {
    if Some(target) != crate::systems::PlayerEntity::get(world) { return None; }
    let resolver = world.try_resource::<crate::cell_loader::load_order::GlobalFormIdResolver>()?;
    let data = resolver.disposition_data()?;
    let catalog = resolver.faction_relationships();
    drop(resolver);
    let identity = world.try_resource::<LoadOrderIdentity>()?.clone();
    let (personality, aggression, responsibility) = {
        let values = world.get::<byroredux_core::ecs::components::ActorValues>(actor)?;
        (values.get(data.personality)?.current(), values.get(data.aggression)?.current(), values.get(data.responsibility)?.current())
    };
    let target_personality = world.get::<byroredux_core::ecs::components::ActorValues>(target)?.get(data.personality)?.current();
    let actor_race = world.get::<byroredux_core::character::Background>(actor).map_or(0, |b| b.race_form_id);
    let target_race = world.get::<byroredux_core::character::Background>(target).map_or(0, |b| b.race_form_id);
    let from = world.get::<FactionRanks>(actor).map(|f| f.clone()).unwrap_or_default();
    let to = world.get::<FactionRanks>(target).map(|f| f.clone()).unwrap_or_default();
    let ledger = world.try_resource::<byroredux_scripting::obscript_ledger::ObScriptLedger>();
    let (faction_reaction, target_faction_rank) = disposition_faction(&from, &to, &data, &identity, &catalog, ledger.as_deref());
    let input = byroredux_core::character::DispositionInput {
        actor_personality: personality,
        target_personality,
        actor_responsibility: responsibility,
        target_fame: ledger.as_ref().map_or(0.0, |l| l.fame),
        target_infamy: ledger.as_ref().map_or(0.0, |l| l.infamy),
        race_reaction: data.races.get(&(actor_race, target_race)).copied().unwrap_or(0),
        faction_reaction,
        target_faction_rank,
    };
    Some(aggression.trunc() > data.model.starting(input) as f32)
}

/// Seconds between hostility evaluations. Engine policy: combat start is a
/// perception decision, and re-deciding it every frame for every NPC buys
/// nothing a player could see.
pub(crate) const EVALUATION_PERIOD_SECS: f32 = 0.5;

/// Engine policy (#4816, see the module doc): seconds a combat this system
/// started may go without its target in range and in sight before it is
/// dropped. Long enough that a pillar or a doorway does not end a fight,
/// short enough that a pursuer gives up long before it crosses a cell.
pub(crate) const DISENGAGE_GRACE_SECS: f32 = 10.0;

/// #4816 — the marker on an `AiCombatState` this system started. Defined in
/// the scripting crate (#5046) so `Effect::StartCombat` can clear it: a
/// scripted fight must never inherit the ambient lost-contact timer.
pub(crate) use byroredux_scripting::AmbientEngagement;

/// An NPC's `AIDT` combat disposition, stamped at spawn from the resolved
/// "Use AI Data" terminal. Only actors that carry it perceive and start
/// combat.
///
/// Not saved: it is rebuilt from the plugin's `NPC_` record every spawn,
/// the same posture as `WalkSpeed`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct CombatDisposition(pub(crate) ActorAiData);

impl Component for CombatDisposition {
    type Storage = SparseSetStorage<Self>;
}

/// Every living placed actor: the entities stamped with a [`CombatDisposition`] at spawn, less the
/// [`Dead`]. The one roster the systems that ask "which actors are around" share (#6579): crime
/// witnesses and responding guards, the guard rush, corpse discovery, the mine blast. The player is
/// not stamped, so a caller that wants the player adds them. The `CombatDisposition` guard is released
/// before the `Dead` reads.
pub(crate) fn living_actors(world: &World) -> Vec<EntityId> {
    let actors: Vec<EntityId> = world
        .query::<CombatDisposition>()
        .map(|q| q.iter().map(|(entity, _)| entity).collect())
        .unwrap_or_default();
    actors.into_iter().filter(|actor| world.get::<Dead>(*actor).is_none()).collect()
}

/// [`living_actors`] that can perceive and act: less the incapacitated ([`byroredux_scripting::collect_unconscious`]:
/// unconscious, bleeding out, [`AiSuspended`](byroredux_scripting::AiSuspended), `SetActorsAI 0`). The roster for
/// every consumer that asks what an actor *notices or does* (#7691): crime witnesses and responding guards, the
/// guard rush, the detection fold, corpse discovery. An unconscious actor "does not react to what it detects"
/// and cannot yell an alarm (CK *SetUnconscious*). The consumers that act *on* actors keep [`living_actors`]: the
/// mine blast still hits a downed one, and Robotics Expert still sees a suspended robot.
pub(crate) fn acting_actors(world: &World) -> Vec<EntityId> {
    let mut incapacitated = Vec::new();
    byroredux_scripting::collect_unconscious(world, &mut incapacitated);
    let mut actors = living_actors(world);
    actors.retain(|actor| !incapacitated.contains(actor));
    actors
}

/// Whether a movable object (a dynamic body: a crate, a barrel, a dropped weapon) is the first solid thing
/// between `shooter` and `target` (a UseWeapon package's Hold Fire When Blocked, AIP-UW-003). Walls, fixed
/// props and actors do not count; the shooter's and target's own bodies are skipped. `false` without a
/// physics world or when either end is unplaced.
pub(crate) fn movable_object_blocks_fire(world: &World, shooter: EntityId, target: EntityId) -> bool {
    let Some((from, to)) = crate::detection::sight_points(world, shooter, target) else {
        return false;
    };
    let own_bodies = actor_owned_bodies(world, &[shooter, target]);
    world
        .try_resource::<byroredux_physics::PhysicsWorld>()
        .is_some_and(|physics| physics.movable_body_blocks_line(from, to, &own_bodies))
}

/// Every rapier body that belongs to one of `actors`: the actor entity's own body, and every collider
/// entity whose [`ActorColliderOwner`](byroredux_physics::ActorColliderOwner) names it — keyframed bones,
/// the stand-in capsule, and the bodies of an active ragdoll, which activation owner-marks (#6255). A
/// ragdolled actor is many dynamic bodies, none of them on the actor entity, so a lookup of the actor's
/// own handle alone let a knocked-down target block its own shot (#7013). The owner column is read and
/// dropped before the per-collider handle lookups, so no two component guards are held together.
pub(crate) fn actor_owned_bodies(world: &World, actors: &[EntityId]) -> Vec<byroredux_physics::RigidBodyHandle> {
    let mut colliders: Vec<EntityId> = actors.to_vec();
    if let Some(owners) = world.query::<byroredux_physics::ActorColliderOwner>() {
        colliders.extend(owners.iter().filter(|(_, owner)| actors.contains(&owner.0)).map(|(collider, _)| collider));
    }
    colliders.into_iter().filter_map(|collider| world.get::<byroredux_physics::RapierHandles>(collider).map(|h| h.body)).collect()
}

/// Whether `perceiver` would attack `target` as the ambient hostility pass judges it (ObScript
/// `GetShouldAttack`): the perceiver's disposition against how their factions regard each other. `false`
/// for an actor with no combat disposition (the player, a creature without AI data).
pub(crate) fn actor_would_attack(world: &World, perceiver: EntityId, target: EntityId) -> bool {
    let Some(disposition) = world.get::<CombatDisposition>(perceiver).map(|d| d.0) else {
        return false;
    };
    if matches!(disposition.aggression, Aggression::Rated(_)) {
        return rated_attack(world, perceiver, target).unwrap_or(false);
    }
    let (Some(from), Some(to)) = (
        world.get::<GlobalTransform>(perceiver).map(|t| t.translation),
        world.get::<GlobalTransform>(target).map(|t| t.translation),
    ) else {
        return false;
    };
    let Some(standing) = standing_between(world, perceiver, target) else {
        return false;
    };
    attacks(&disposition, standing, from.distance(to))
}

/// Whether the player is a threat to `actor` (#7692): `actor` would attack them by the ambient rules, or its
/// factions hold the player's as enemies. [`actor_would_attack`] answers from the *perceiver's* side, and the
/// player has no `CombatDisposition`, so asked the other way round it is always `false`: this asks it from
/// the actor's. The standing arm covers a Cowardly actor, which never attacks ([`attacks`]) but still has
/// something to run from.
pub(crate) fn player_threatens(world: &World, actor: EntityId, player: EntityId) -> bool {
    actor_would_attack(world, actor, player) || standing_between(world, actor, player) == Some(Standing::Enemy)
}

/// How `perceiver`'s factions regard `target`'s, with the script overrides and the load order's
/// authored relations applied ([`standing`]). `None` without a load-order identity to name the
/// factions by.
fn standing_between(world: &World, perceiver: EntityId, target: EntityId) -> Option<Standing> {
    let identity = world.try_resource::<LoadOrderIdentity>()?;
    let factions = |entity: EntityId| -> Vec<FormRef> {
        world
            .get::<FactionRanks>(entity)
            .map(|ranks| ranks.0.iter().filter(|(_, rank)| *rank >= 0).filter_map(|(faction, _)| identity.form_ref(*faction)).collect())
            .unwrap_or_default()
    };
    let overrides = world.try_resource::<FactionRelations>().map(|relations| relations.clone()).unwrap_or_default();
    let catalog = world
        .try_resource::<crate::cell_loader::load_order::GlobalFormIdResolver>()
        .map(|resolver| resolver.faction_relationships())
        .unwrap_or_default();
    Some(standing(&factions(perceiver), &factions(target), &overrides, &catalog))
}

/// How a perceiver's factions, taken together, treat a target's.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Standing {
    /// Some faction pair is Friend or Ally.
    Friendly,
    Enemy,
    Neutral,
}

/// The engine-policy combination of every directed faction pair (see the
/// module doc). An override set by script wins over the authored relation.
pub(crate) fn standing(
    perceiver: &[FormRef],
    target: &[FormRef],
    overrides: &FactionRelations,
    catalog: &FactionRelationshipCatalog,
) -> Standing {
    match byroredux_scripting::combined_reaction(perceiver, target, overrides, catalog) {
        CombatReaction::Friend | CombatReaction::Ally => Standing::Friendly,
        CombatReaction::Enemy => Standing::Enemy,
        CombatReaction::Neutral => Standing::Neutral,
    }
}

/// Whether an actor with this disposition attacks a target it perceives.
pub(crate) fn attacks(disposition: &ActorAiData, standing: Standing, distance: f32) -> bool {
    if disposition.confidence == Confidence::Cowardly {
        return false;
    }
    if disposition.aggression == Aggression::Frenzied {
        return true;
    }
    if standing == Standing::Friendly {
        return false;
    }
    if disposition
        .attack_radius
        .is_some_and(|radius| distance <= radius)
    {
        return true;
    }
    match disposition.aggression {
        Aggression::Unaggressive => false,
        Aggression::Aggressive => standing == Standing::Enemy,
        Aggression::VeryAggressive | Aggression::Frenzied => true,
        // #6995 — Oblivion attacks whoever it holds a disposition below this score toward (CS *Aggression*).
        // That comparison needs the actor's and the player's live values, so `actor_would_attack` answers
        // it through `rated_attack` before this function is reached; a rated actor without them starts
        // no combat here.
        Aggression::Rated(_) => false,
    }
}

/// What a landed hit does to its victim ([`provoke`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Provocation {
    /// Nothing: the victim cannot or should not react to this attacker.
    Ignored,
    /// The victim turns on its attacker.
    Fights,
    /// A Cowardly victim runs from its attacker.
    Flees,
}

/// #7678 — the actor a hit lands on answers it. The hostility pass only ever started a fight from
/// faction standing and aggression, so an NPC the player struck stood where it was and was struck
/// again until it died; `crime` already rests on the original turning the victim hostile (a hostile
/// victim is self-defence, "not a crime"). Runs each frame over the frame's [`HitEvent`]s, and must
/// run **after** `combat_damage_system`: that system judges whether the strike was a crime *before*
/// the victim is fighting back, so arming it first would turn the first blow into self-defence.
pub(crate) fn provocation_system(world: &World, _dt: f32) {
    let hits: Vec<(EntityId, EntityId)> = world
        .query::<byroredux_scripting::HitEvent>()
        .map(|events| {
            events
                .iter()
                // A hit that deals nothing (a harmless launch) is no attack.
                .filter(|(_, event)| event.damage > 0.0)
                .map(|(victim, event)| (victim, event.aggressor))
                .collect()
        })
        .unwrap_or_default();
    for (victim, aggressor) in hits {
        provoke(world, victim, aggressor);
    }
    // #7803 — once its victim has answered the hit, an assault's fight is over if the victim is not in it.
    crate::crime::settle_assault_marks(world);
}

/// Answer one landed hit by `aggressor` on `victim`.
///
/// The victim answers only if it is an actor that can enter combat (one with AI data), is not
/// already fighting (a fight is not retargeted, so a victim struck from two sides does not flicker
/// between them), and is neither dead, a ghost ("will not enter combat", CS / GECK *SetGhost*), nor
/// incapacitated. An unconscious actor "does not turn hostile when attacked, but does once conscious
/// again" (CK *SetUnconscious*); a restrained one is held out of combat the same way. The aggressor
/// must be a living actor, so a mine, a trap or a dead shooter's last arrow provokes nothing.
///
/// A victim whose factions are Friend or Ally to the aggressor is left alone: the original's
/// tolerance for friendly hits is not documented here, and without one a companion caught in the
/// player's splash would turn on them.
///
/// Then: Cowardly victims "NEVER engage in combat under any circumstances" (CK / GECK "AI Data"),
/// and run from the attacker (engine policy for what they do instead); everyone else fights, as
/// an *ambient* engagement, so the fight ends once the victim has lost sight of its attacker for the
/// grace period and its package resumes (`disengage_lost_contact`), rather than chasing forever.
pub(crate) fn provoke(world: &World, victim: EntityId, aggressor: EntityId) -> Provocation {
    if victim == aggressor {
        return Provocation::Ignored;
    }
    let Some(disposition) = world.get::<CombatDisposition>(victim).map(|d| d.0) else {
        return Provocation::Ignored;
    };
    if world.has::<Dead>(victim)
        || world.has::<AiCombatState>(victim)
        || byroredux_scripting::is_ghost(world, victim)
        || byroredux_scripting::is_incapacitated(world, victim)
        || super::flee::is_restrained(world, victim)
    {
        return Provocation::Ignored;
    }
    let player = crate::systems::PlayerEntity::get(world);
    let living_actor = (player == Some(aggressor) || world.has::<ActorVitals>(aggressor)) && !world.has::<Dead>(aggressor);
    if !living_actor || standing_between(world, victim, aggressor) == Some(Standing::Friendly) {
        return Provocation::Ignored;
    }
    if disposition.confidence == Confidence::Cowardly {
        super::flee::begin_flight(world, victim, aggressor);
        return Provocation::Flees;
    }
    if let Some(mut states) = world.query_mut::<AiCombatState>() {
        states.insert(victim, AiCombatState { target: aggressor, attack_cooldown_remaining: 0.0 });
    }
    // The marker `disengage_lost_contact` ages (#4816), in its own scope: no two guards overlap.
    if let Some(mut engagements) = world.query_mut::<AmbientEngagement>() {
        engagements.insert(victim, AmbientEngagement { target: aggressor, out_of_contact_secs: 0.0 });
    }
    Provocation::Fights
}

/// One actor as the evaluation sees it.
struct ActorSnapshot {
    entity: EntityId,
    /// The point sight rays start and end at.
    sight_point: Vec3,
    disposition: Option<ActorAiData>,
    /// Range into [`HostilityScratch::factions`].
    factions: std::ops::Range<usize>,
}

/// Closure-persistent scratch, so a steady evaluation stops allocating.
#[derive(Default)]
struct HostilityScratch {
    clock: crate::systems::PassClock,
    actors: Vec<ActorSnapshot>,
    faction_ids: Vec<u32>,
    factions: Vec<FormRef>,
    candidates: Vec<(f32, usize)>,
    starts: Vec<(EntityId, EntityId)>,
}

/// Engine default for `fAmbushOverRideRadiusforPlayerDetection`: the radius
/// around its wait location inside which an ambusher that is aggressive
/// toward the player may aggro on it even outside the ambush location. The
/// GECK *Ambush Package* page gives 1000; the GMST is not authored in
/// `FalloutNV.esm` or `Fallout3.esm`, so it is read first and this applies
/// when it is absent.
const AMBUSH_PLAYER_OVERRIDE_RADIUS: f32 = 1000.0;

/// What an ambusher (an actor with an [`AmbushBehavior`]) will aggro on
/// (GECK *Ambush Package*): an enemy inside the ambush location, matching
/// the optional ambush target; the player also inside the override radius of
/// where the ambusher waits.
#[derive(Debug, Clone, Copy, PartialEq)]
struct AmbushGate {
    centre: Vec3,
    radius: f32,
    wait_at: Vec3,
    target: Option<EntityId>,
    player_override: f32,
}

impl AmbushGate {
    fn admits(&self, entity: EntityId, at: Vec3, is_player: bool) -> bool {
        if self.target.is_some_and(|target| target != entity) {
            return false;
        }
        at.distance(self.centre) <= self.radius
            || (is_player && at.distance(self.wait_at) <= self.player_override)
    }
}

/// Every ambusher's gate. An ambusher gets none — and so is judged by the
/// ordinary hostility rules, as before the procedure ran — when its zone has
/// no positive radius, cannot be resolved yet, or names a target that is not
/// loaded: the gate narrows when an ambusher fights, it never makes up a
/// reason not to.
fn ambush_gates(world: &World) -> std::collections::HashMap<EntityId, AmbushGate> {
    let Some(ambushers) = world.query::<AmbushBehavior>() else {
        return Default::default();
    };
    let player_override = world
        .try_resource::<crate::components::LoadedCellIndex>()
        .and_then(|index| index.0.game_setting_float("fAmbushOverRideRadiusforPlayerDetection"))
        .filter(|radius| radius.is_finite() && *radius > 0.0)
        .unwrap_or(AMBUSH_PLAYER_OVERRIDE_RADIUS);
    let mut gates = std::collections::HashMap::new();
    for (actor, behavior) in ambushers.iter() {
        if behavior.zone_radius <= 0.0 {
            continue;
        }
        let Some(wait_at) = world.get::<GlobalTransform>(actor).map(|t| t.translation) else {
            continue;
        };
        let Some(centre) = super::eat_sleep::resolve_anchor(world, actor, Some(wait_at), behavior.zone) else {
            continue;
        };
        let target = match behavior.target_form_id {
            Some(form_id) => match byroredux_scripting::condition::resolve_entity_by_global_form_id(world, form_id) {
                Some(target) => Some(target),
                None => continue,
            },
            None => None,
        };
        gates.insert(
            actor,
            AmbushGate { centre, radius: behavior.zone_radius, wait_at, target, player_override },
        );
    }
    gates
}

fn faction_hostility_system_inner(world: &World, dt: f32, scratch: &mut HostilityScratch) {
    let Some(period) = scratch.clock.due(dt, EVALUATION_PERIOD_SECS) else {
        return;
    };

    // No detection config (the game authors no `fSneakMaxDistance`): no ambient hostility.
    let Some(range) = crate::detection::detection_range(world) else {
        return;
    };

    let HostilityScratch {
        actors,
        faction_ids,
        factions,
        candidates,
        starts,
        ..
    } = scratch;
    actors.clear();
    faction_ids.clear();
    factions.clear();
    starts.clear();

    // Snapshot every actor one storage at a time — no two guards overlap.
    let dispositions: Vec<(EntityId, ActorAiData)> = world
        .query::<CombatDisposition>()
        .map(|q| q.iter().map(|(entity, d)| (entity, d.0)).collect())
        .unwrap_or_default();
    if dispositions.is_empty() {
        return;
    }
    let player = crate::systems::PlayerEntity::get(world);
    let actor_centre = Vec3::Y * crate::npc_spawn::FALLBACK_ACTOR_CAPSULE_CENTRE_HEIGHT;
    let everyone = dispositions
        .iter()
        .map(|&(entity, disposition)| (entity, Some(disposition)))
        .chain(player.map(|player| (player, None)));
    for (entity, disposition) in everyone {
        if world.get::<Dead>(entity).is_some() {
            continue;
        }
        let Some(position) = world.get::<GlobalTransform>(entity).map(|t| t.translation) else {
            continue;
        };
        // The player body's transform is already its capsule centre; an NPC
        // placement root stands at its feet.
        let sight_point = if disposition.is_some() {
            position + actor_centre
        } else {
            position
        };
        let start = faction_ids.len();
        if let Some(ranks) = world.get::<FactionRanks>(entity) {
            faction_ids.extend(
                ranks
                    .0
                    .iter()
                    .filter(|(_, rank)| *rank >= 0)
                    .map(|(faction, _)| *faction),
            );
        }
        actors.push(ActorSnapshot {
            entity,
            sight_point,
            disposition,
            factions: start..faction_ids.len(),
        });
    }

    // Faction ids → portable identity, the key both relation tables use. A
    // faction whose plugin is not in the load order resolves to nothing and
    // drops out of the pair scan, so its ranges are rebuilt over the kept ids.
    {
        let Some(identity) = world.try_resource::<LoadOrderIdentity>() else {
            return;
        };
        for actor in actors.iter_mut() {
            let start = factions.len();
            factions.extend(
                faction_ids[actor.factions.clone()]
                    .iter()
                    .filter_map(|&faction| identity.form_ref(faction)),
            );
            actor.factions = start..factions.len();
        }
    }
    let overrides = world
        .try_resource::<FactionRelations>()
        .map(|relations| relations.clone())
        .unwrap_or_default();
    let catalog = world
        .try_resource::<crate::cell_loader::load_order::GlobalFormIdResolver>()
        .map(|resolver| resolver.faction_relationships())
        .unwrap_or_default();
    // M65 (SNK-USE-005, Q7) — contact with the player is the detector's level toward the player (Seen);
    // every other pair is the actor-to-actor sight test. Both live in the detection module, the only
    // caller of the physics line test; each is asked with no storage guard held here (#3580).
    let contact = |observer: EntityId, target: EntityId| crate::detection::detects(world, observer, target);

    disengage_lost_contact(world, actors, period, &contact);

    let fighting: Vec<EntityId> = world
        .query::<AiCombatState>()
        .map(|q| q.iter().map(|(entity, _)| entity).collect())
        .unwrap_or_default();
    // #5017 — an unconscious actor detects but cannot react, so it never
    // starts combat. It stays a valid target, and once awake this pass arms
    // it like any other perceiver.
    let mut unconscious = Vec::new();
    byroredux_scripting::collect_unconscious(world, &mut unconscious);
    // M47.2 — a ghost "will not enter combat" (CS / GECK *SetGhost*).
    let mut ghosts = Vec::new();
    byroredux_scripting::collect_ghosts(world, &mut ghosts);
    // #7690 — "will not move from their current position, or enter combat" (GECK *SetRestrained*): on the
    // GECK games a restrained actor arms no fight. Skyrim+ names no combat rule, so it arms and fights from
    // where it stands (`npc_combat_ai_system` holds its legs).
    let mut restrained = Vec::new();
    if !byroredux_scripting::restrained_actors_may_fight(world) {
        byroredux_scripting::collect_restrained(world, &mut restrained);
    }

    let ambush_gates = ambush_gates(world);
    for (perceiver_index, perceiver) in actors.iter().enumerate() {
        let Some(disposition) = perceiver.disposition else {
            continue;
        };
        if disposition.confidence == Confidence::Cowardly
            || fighting.contains(&perceiver.entity)
            || unconscious.contains(&perceiver.entity)
            || ghosts.contains(&perceiver.entity)
            || restrained.contains(&perceiver.entity)
        {
            continue;
        }
        candidates.clear();
        // `IgnoreCrime 1`: "prevents an NPC from attacking ... a player for crime" (GECK).
        let ignores_crime = world.has::<byroredux_scripting::obscript_state::IgnoreCrime>(perceiver.entity);
        for (target_index, target) in actors.iter().enumerate() {
            if target_index == perceiver_index || (ignores_crime && Some(target.entity) == player) {
                continue;
            }
            let distance = perceiver.sight_point.distance(target.sight_point);
            if distance > range {
                continue;
            }
            // An ambusher holds its fire until the enemy is in the ambush location.
            if let Some(gate) = ambush_gates.get(&perceiver.entity)
                && !gate.admits(target.entity, target.sight_point, Some(target.entity) == player) {
                    continue;
                }
            let standing = standing(
                &factions[perceiver.factions.clone()],
                &factions[target.factions.clone()],
                &overrides,
                &catalog,
            );
            let hostile = if matches!(disposition.aggression, Aggression::Rated(_)) {
                rated_attack(world, perceiver.entity, target.entity).unwrap_or(false)
            } else {
                attacks(&disposition, standing, distance)
            };
            if hostile {
                candidates.push((distance, target_index));
            }
        }
        if candidates.is_empty() {
            continue;
        }
        candidates.sort_by(|a, b| a.0.total_cmp(&b.0));
        // Nearest target in sight.
        let target = candidates.iter().find_map(|&(_, target_index)| {
            let target = &actors[target_index];
            contact(perceiver.entity, target.entity).then_some(target.entity)
        });
        if let Some(target) = target {
            starts.push((perceiver.entity, target));
        }
    }

    if starts.is_empty() {
        return;
    }
    if let Some(mut states) = world.query_mut::<AiCombatState>() {
        starts.retain(|&(attacker, target)| {
            if states.get(attacker).is_some() {
                return false;
            }
            states.insert(
                attacker,
                AiCombatState {
                    target,
                    attack_cooldown_remaining: 0.0,
                },
            );
            true
        });
    }
    // #4816 — remember which combats this system started, in its own scope
    // (no two storage guards overlap).
    if let Some(mut engagements) = world.query_mut::<AmbientEngagement>() {
        for &(attacker, target) in starts.iter() {
            engagements.insert(
                attacker,
                AmbientEngagement {
                    target,
                    out_of_contact_secs: 0.0,
                },
            );
        }
    }
}

/// #4816 — end ambient combats whose target has been out of range or out of
/// sight for [`DISENGAGE_GRACE_SECS`]. `period` is the time since the last
/// evaluation. Contact is the same test that starts combat: both actors
/// alive with a transform (so present in `actors`), within `range`, and in
/// sight. Only combats carrying a current [`AmbientEngagement`] are touched.
fn disengage_lost_contact(
    world: &World,
    actors: &[ActorSnapshot],
    period: f32,
    contact: &dyn Fn(EntityId, EntityId) -> bool,
) {
    let engagements: Vec<(EntityId, AmbientEngagement)> = world
        .query::<AmbientEngagement>()
        .map(|q| q.iter().map(|(entity, e)| (entity, *e)).collect())
        .unwrap_or_default();
    if engagements.is_empty() {
        return;
    }
    let current_targets: Vec<Option<EntityId>> = world
        .query::<AiCombatState>()
        .map(|q| {
            engagements
                .iter()
                .map(|(entity, _)| q.get(*entity).map(|state| state.target))
                .collect()
        })
        .unwrap_or_else(|| vec![None; engagements.len()]);
    let sight_point = |entity: EntityId| {
        actors
            .iter()
            .find(|actor| actor.entity == entity)
            .map(|actor| actor.sight_point)
    };

    // `None` drops the marker; `Some(secs)` keeps it with the new timer.
    let mut updates: Vec<(EntityId, Option<f32>)> = Vec::with_capacity(engagements.len());
    let mut disengage: Vec<EntityId> = Vec::new();
    for ((entity, engagement), current) in engagements.into_iter().zip(current_targets) {
        if current != Some(engagement.target) {
            updates.push((entity, None));
            continue;
        }
        let contact = sight_point(entity).is_some() && sight_point(engagement.target).is_some()
            && contact(entity, engagement.target);
        let lost = if contact {
            0.0
        } else {
            engagement.out_of_contact_secs + period
        };
        if lost >= DISENGAGE_GRACE_SECS {
            disengage.push(entity);
            updates.push((entity, None));
        } else {
            updates.push((entity, Some(lost)));
        }
    }
    if !disengage.is_empty()
        && let Some(mut states) = world.query_mut::<AiCombatState>() {
            for entity in &disengage {
                states.remove(*entity);
            }
        }
    if let Some(mut markers) = world.query_mut::<AmbientEngagement>() {
        for (entity, lost) in updates {
            match lost {
                Some(secs) => {
                    if let Some(marker) = markers.get_mut(entity) {
                        marker.out_of_contact_secs = secs;
                    }
                }
                None => {
                    markers.remove(entity);
                }
            }
        }
    }
}

/// System factory with persistent scratch (#4613's pattern).
pub(crate) fn make_faction_hostility_system() -> impl FnMut(&World, f32) + Send + Sync {
    let mut scratch = HostilityScratch::default();
    move |world: &World, dt: f32| faction_hostility_system_inner(world, dt, &mut scratch)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::detection::DetectionConfig;
    use byroredux_core::ecs::components::Transform;
    use byroredux_core::form_id::PluginId;
    use byroredux_plugin::esm::reader::GlobalSlot;
    use byroredux_sdk::relationships::FactionRelationship;

    const BANDITS: u32 = 0x0001_BCC0;
    const GUARDS: u32 = 0x0002_8848;
    const PLAYER_FACTION: u32 = 0x0000_0DB1;

    fn identity() -> LoadOrderIdentity {
        LoadOrderIdentity::new(vec![(
            GlobalSlot::Regular(0),
            PluginId::from_filename("Skyrim.esm"),
        )])
    }

    fn form(faction: u32) -> FormRef {
        identity().form_ref(faction).unwrap()
    }

    fn disposition(aggression: Aggression) -> ActorAiData {
        ActorAiData {
            aggression,
            confidence: Confidence::Average,
            responsibility: None,
            attack_radius: None,
        }
    }

    /// #6579 — the shared roster: every stamped actor that is not dead; an unstamped entity (the
    /// player) is not in it.
    #[test]
    fn living_actors_are_the_stamped_actors_that_are_not_dead() {
        let mut world = World::new();
        world.register::<CombatDisposition>();
        world.register::<Dead>();
        let alive = world.spawn();
        let corpse = world.spawn();
        let unstamped = world.spawn();
        for actor in [alive, corpse] {
            world.insert(actor, CombatDisposition(disposition(Aggression::Unaggressive)));
        }
        world.insert(corpse, Dead);
        world.insert(unstamped, Dead);
        assert_eq!(living_actors(&world), vec![alive]);
    }

    /// A rated actor remains in the shared living-actor roster. The generic
    /// ordinal-aggression helper does not invent a rated disposition.
    #[test]
    fn a_rated_oblivion_actor_lives_but_starts_no_combat() {
        let mut world = World::new();
        world.register::<CombatDisposition>();
        world.register::<Dead>();
        let bandit = world.spawn();
        let rated = ActorAiData { aggression: Aggression::Rated(100), confidence: Confidence::Rated(100), ..disposition(Aggression::Unaggressive) };
        world.insert(bandit, CombatDisposition(rated));
        assert_eq!(living_actors(&world), vec![bandit]);
        for standing in [Standing::Enemy, Standing::Neutral, Standing::Friendly] {
            assert!(!attacks(&rated, standing, 100.0), "{standing:?}");
        }
    }

    #[test]
    fn rated_hostility_reads_live_values_reputation_and_faction_override() {
        use byroredux_core::ecs::components::ActorValues;
        use byroredux_plugin::esm::{reader::GameKind, records::{EsmIndex, RaceRecord}};
        let mut index = EsmIndex { game: GameKind::Oblivion, character_rules: byroredux_core::character::CharacterRulesProfile::OBLIVION, ..Default::default() };
        index.install_oblivion_actor_values(GlobalSlot::Regular(1)).unwrap();
        index.races.insert(0x300, RaceRecord { race_reactions: vec![(0x301, -5)], ..Default::default() });
        let av = |name| index.actor_value_form_id(name).unwrap();
        let (personality, aggression, responsibility) = (av("Personality"), av("Aggression"), av("Responsibility"));
        let order = crate::cell_loader::load_order::LoadOrder::all_regular(vec!["Oblivion.esm".into()]);
        let resolver = crate::cell_loader::load_order::GlobalFormIdResolver::from_load_order(&order).with_disposition(&index);
        let mut world = fixture();
        world.register::<ActorValues>();
        world.register::<byroredux_core::character::Background>();
        world.insert_resource(resolver);
        world.insert_resource(byroredux_scripting::obscript_ledger::ObScriptLedger::default());
        let actor = spawn_actor(&mut world, Vec3::ZERO, GUARDS, Some(ActorAiData {
            aggression: Aggression::Rated(50), confidence: Confidence::Rated(50), ..disposition(Aggression::Unaggressive)
        }));
        let player = spawn_actor(&mut world, Vec3::X, PLAYER_FACTION, None);
        world.insert_resource(crate::systems::PlayerEntity(Some(player)));
        world.insert(actor, ActorValues::from_pairs([(personality, 40.0), (aggression, 50.0), (responsibility, 100.0)]));
        world.insert(player, ActorValues::from_pairs([(personality, 40.0)]));
        world.insert(actor, byroredux_core::character::Background { race_form_id: 0x300, ..Default::default() });
        world.insert(player, byroredux_core::character::Background { race_form_id: 0x301, ..Default::default() });
        assert!(actor_would_attack(&world, actor, player));
        world.resource_mut::<byroredux_scripting::obscript_ledger::ObScriptLedger>().fame = 100.0;
        assert!(!actor_would_attack(&world, actor, player));
        world.resource_mut::<byroredux_scripting::obscript_ledger::ObScriptLedger>().set_reaction(GUARDS, PLAYER_FACTION, -20.0);
        assert!(actor_would_attack(&world, actor, player));
        world.get_mut::<ActorValues>(actor).unwrap().set_base(aggression, 35.0);
        assert!(!actor_would_attack(&world, actor, player), "equal aggression does not exceed disposition");
        world.get_mut::<ActorValues>(actor).unwrap().set_base(aggression, 50.0);
        run_once(&world);
        assert_eq!(world.get::<AiCombatState>(actor).map(|state| state.target), Some(player));
    }

    #[test]
    fn disposition_uses_directed_relations_and_the_target_rank() {
        let data = DispositionData {
            model: byroredux_core::character::DispositionModel::OBLIVION,
            personality: 1, aggression: 2, responsibility: 3,
            races: HashMap::new(), special_factions: HashSet::new(),
        };
        let catalog = FactionRelationshipCatalog::new([
            FactionRelationship::new(form(GUARDS), form(PLAYER_FACTION), -20, 0).unwrap(),
            FactionRelationship::new(form(BANDITS), form(BANDITS), 5, 0).unwrap(),
            FactionRelationship::new(form(PLAYER_FACTION), form(GUARDS), 99, 0).unwrap(),
        ], false).unwrap();
        let actor = FactionRanks::from_pairs([(GUARDS, 0), (BANDITS, 1)]);
        let player = FactionRanks::from_pairs([(PLAYER_FACTION, 3)]);
        assert_eq!(disposition_faction(&actor, &player, &data, &identity(), &catalog, None), (-20, 3));
        let shared = FactionRanks::from_pairs([(PLAYER_FACTION, 3), (BANDITS, 2)]);
        assert_eq!(disposition_faction(&actor, &shared, &data, &identity(), &catalog, None), (5, 2));
        let mut ledger = byroredux_scripting::obscript_ledger::ObScriptLedger::default();
        ledger.set_reaction(BANDITS, BANDITS, 0.0);
        assert_eq!(disposition_faction(&actor, &shared, &data, &identity(), &catalog, Some(&ledger)), (-20, 3));
    }

    #[test]
    fn aggression_rules_follow_the_ai_data_definitions() {
        let aggressive = disposition(Aggression::Aggressive);
        let very = disposition(Aggression::VeryAggressive);
        let frenzied = disposition(Aggression::Frenzied);
        let calm = disposition(Aggression::Unaggressive);
        assert!(attacks(&aggressive, Standing::Enemy, 100.0));
        assert!(!attacks(&aggressive, Standing::Neutral, 100.0));
        assert!(attacks(&very, Standing::Neutral, 100.0));
        assert!(!attacks(&very, Standing::Friendly, 100.0));
        assert!(attacks(&frenzied, Standing::Friendly, 100.0));
        assert!(!attacks(&calm, Standing::Enemy, 100.0));
        // Aggro radius: a Neutral inside it is attacked even by an
        // Unaggressive actor; Friends never are.
        let guard = ActorAiData {
            attack_radius: Some(512.0),
            ..calm
        };
        assert!(attacks(&guard, Standing::Neutral, 500.0));
        assert!(!attacks(&guard, Standing::Neutral, 600.0));
        assert!(!attacks(&guard, Standing::Friendly, 100.0));
        // Cowardly never fights, not even when Frenzied.
        let coward = ActorAiData {
            confidence: Confidence::Cowardly,
            ..frenzied
        };
        assert!(!attacks(&coward, Standing::Enemy, 1.0));
    }

    #[test]
    fn standing_prefers_script_overrides_and_any_friendly_pair() {
        let catalog = FactionRelationshipCatalog::new(
            [
                FactionRelationship::new(form(BANDITS), form(BANDITS), 0, 2).unwrap(),
                FactionRelationship::new(form(GUARDS), form(BANDITS), 0, 1).unwrap(),
            ],
            false,
        )
        .unwrap();
        let none = FactionRelations::default();
        assert_eq!(
            standing(&[form(BANDITS)], &[form(BANDITS)], &none, &catalog),
            Standing::Friendly
        );
        assert_eq!(
            standing(&[form(GUARDS)], &[form(BANDITS)], &none, &catalog),
            Standing::Enemy
        );
        // Directed: the bandits authored nothing toward the guards.
        assert_eq!(
            standing(&[form(BANDITS)], &[form(GUARDS)], &none, &catalog),
            Standing::Neutral
        );
        // Guards authored no self-relation here, so the extra pair is
        // Neutral and the Enemy pair decides...
        assert_eq!(
            standing(
                &[form(GUARDS)],
                &[form(BANDITS), form(GUARDS)],
                &none,
                &catalog
            ),
            Standing::Enemy
        );
        // ...while one friendly pair outweighs everything else.
        assert_eq!(
            standing(
                &[form(BANDITS)],
                &[form(GUARDS), form(BANDITS)],
                &none,
                &catalog
            ),
            Standing::Friendly
        );
        // A scripted SetEnemy overrides the authored reaction.
        let mut overrides = FactionRelations::default();
        overrides.set_enemy(form(GUARDS), form(BANDITS), true, false);
        assert_eq!(
            standing(&[form(GUARDS)], &[form(BANDITS)], &overrides, &catalog),
            Standing::Neutral
        );
    }

    fn spawn_actor(world: &mut World, at: Vec3, faction: u32, ai: Option<ActorAiData>) -> EntityId {
        let entity = world.spawn();
        world.insert(entity, Transform::new(at, Default::default(), 1.0));
        world.insert(entity, GlobalTransform::new(at, Default::default(), 1.0));
        world.insert(entity, FactionRanks::from_pairs([(faction, 0)]));
        if let Some(ai) = ai {
            world.insert(entity, CombatDisposition(ai));
        }
        entity
    }

    fn fixture() -> World {
        let mut world = World::new();
        world.register::<AiCombatState>();
        world.register::<AmbientEngagement>();
        world.register::<CombatDisposition>();
        world.insert_resource(identity());
        world.insert_resource(FactionRelations::default());
        world.insert_resource(DetectionConfig {
            max_distance: 2500.0,
            exterior_mult: 2.1,
        });
        world
    }

    /// End to end: a Very Aggressive bandit starts combat against the
    /// in-range player (Neutral) but not against a fellow bandit (the
    /// authored self-Ally is not in this catalog, so the bandits are only
    /// spared here by the scripted override) or an out-of-range villager.
    #[test]
    fn a_very_aggressive_actor_attacks_the_nearest_neutral_in_range() {
        let mut world = fixture();
        let very = disposition(Aggression::VeryAggressive);
        let bandit = spawn_actor(&mut world, Vec3::ZERO, BANDITS, Some(very));
        let other_bandit = spawn_actor(&mut world, Vec3::new(50.0, 0.0, 0.0), BANDITS, Some(very));
        world.resource_mut::<FactionRelations>().set_reaction(
            form(BANDITS),
            form(BANDITS),
            CombatReaction::Ally,
        );
        let player = spawn_actor(&mut world, Vec3::new(0.0, 0.0, 800.0), PLAYER_FACTION, None);
        world.insert_resource(crate::systems::PlayerEntity(Some(player)));
        let far = spawn_actor(
            &mut world,
            Vec3::new(0.0, 0.0, 9000.0),
            GUARDS,
            Some(disposition(Aggression::Unaggressive)),
        );

        let mut system = make_faction_hostility_system();
        system(&world, EVALUATION_PERIOD_SECS * 0.5);
        assert!(
            world.get::<AiCombatState>(bandit).is_none(),
            "throttled: nothing is evaluated before the period elapses"
        );
        system(&world, EVALUATION_PERIOD_SECS);
        for attacker in [bandit, other_bandit] {
            assert_eq!(
                world.get::<AiCombatState>(attacker).map(|s| s.target),
                Some(player)
            );
        }
        assert!(world.get::<AiCombatState>(far).is_none());
        assert!(world.get::<AiCombatState>(player).is_none());
    }

    /// `IgnoreCrime 1` — the actor does not start combat with the player, though a plain neighbour does.
    #[test]
    fn an_actor_that_ignores_crime_does_not_attack_the_player() {
        let mut world = fixture();
        world.register::<byroredux_scripting::obscript_state::IgnoreCrime>();
        let very = disposition(Aggression::VeryAggressive);
        let calm = spawn_actor(&mut world, Vec3::ZERO, BANDITS, Some(very));
        let other = spawn_actor(&mut world, Vec3::new(40.0, 0.0, 0.0), BANDITS, Some(very));
        let player = spawn_actor(&mut world, Vec3::new(0.0, 0.0, 800.0), PLAYER_FACTION, None);
        world.insert_resource(crate::systems::PlayerEntity(Some(player)));
        world.insert(calm, byroredux_scripting::obscript_state::IgnoreCrime);
        world.resource_mut::<FactionRelations>().set_reaction(form(BANDITS), form(BANDITS), CombatReaction::Ally);
        run_once(&world);
        assert!(world.get::<AiCombatState>(calm).is_none(), "ignores the player");
        assert_eq!(world.get::<AiCombatState>(other).map(|s| s.target), Some(player));
    }

    /// `GetDetected`: in range and in the open is detected; out of range, or a dead observer, is not.
    #[test]
    fn detection_follows_range_and_life() {
        let mut world = fixture();
        world.register::<Dead>();
        let watcher = spawn_actor(&mut world, Vec3::ZERO, GUARDS, Some(disposition(Aggression::Unaggressive)));
        let near = spawn_actor(&mut world, Vec3::new(0.0, 0.0, 500.0), PLAYER_FACTION, None);
        let far = spawn_actor(&mut world, Vec3::new(0.0, 0.0, 9000.0), PLAYER_FACTION, None);
        assert!(crate::detection::sees(&world, watcher, near));
        assert!(!crate::detection::sees(&world, watcher, far), "past fSneakMaxDistance");
        world.insert(near, Dead);
        assert!(!crate::detection::sees(&world, watcher, near), "a corpse is not detected");
    }

    fn run_once(world: &World) {
        make_faction_hostility_system()(world, EVALUATION_PERIOD_SECS);
    }

    /// GECK *Ambush Package*: the ambusher waits until an enemy is inside the
    /// ambush location - or, for the player, within the override radius of
    /// where it waits - and an unrelated actor is judged by the ordinary rules.
    #[test]
    fn an_ambusher_fights_only_what_enters_its_zone() {
        use byroredux_core::ecs::components::EatSleepLocation;
        let ambush = |radius: f32, target_form_id| AmbushBehavior {
            zone: EatSleepLocation::NearCurrentLocation,
            zone_radius: radius,
            target_form_id,
        };
        let very = disposition(Aggression::VeryAggressive);
        let setup = |player_at: Vec3| {
            let mut world = fixture();
            world.register::<AmbushBehavior>();
            let ambusher = spawn_actor(&mut world, Vec3::ZERO, BANDITS, Some(very));
            let player = spawn_actor(&mut world, player_at, PLAYER_FACTION, None);
            world.insert_resource(crate::systems::PlayerEntity(Some(player)));
            world.insert(ambusher, ambush(300.0, None));
            (world, ambusher, player)
        };

        // In the zone: springs.
        let (world, ambusher, player) = setup(Vec3::new(0.0, 0.0, 250.0));
        run_once(&world);
        assert_eq!(world.get::<AiCombatState>(ambusher).map(|s| s.target), Some(player));

        // Past the zone but inside the player override radius (1000): still springs.
        let (world, ambusher, player) = setup(Vec3::new(0.0, 0.0, 800.0));
        run_once(&world);
        assert_eq!(world.get::<AiCombatState>(ambusher).map(|s| s.target), Some(player));

        // Beyond both, though well inside detection range: it keeps waiting...
        let (world, ambusher, _) = setup(Vec3::new(0.0, 0.0, 1500.0));
        run_once(&world);
        assert!(world.get::<AiCombatState>(ambusher).is_none(), "the ambush is not sprung early");

        // ... and the same actor with no gate (an unresolved zone) attacks on sight.
        let (mut world, ambusher, player) = setup(Vec3::new(0.0, 0.0, 1500.0));
        world.insert(ambusher, ambush(0.0, None));
        run_once(&world);
        assert_eq!(world.get::<AiCombatState>(ambusher).map(|s| s.target), Some(player), "no radius, no gate");
    }

    /// A named ambush target is the only one that springs the gate.
    #[test]
    fn an_ambush_gate_with_a_target_admits_only_that_target() {
        let gate = AmbushGate {
            centre: Vec3::ZERO,
            radius: 300.0,
            wait_at: Vec3::ZERO,
            target: Some(7),
            player_override: 1000.0,
        };
        assert!(gate.admits(7, Vec3::new(0.0, 0.0, 100.0), false));
        assert!(!gate.admits(8, Vec3::new(0.0, 0.0, 100.0), false), "another enemy in the zone does not spring it");
        assert!(!gate.admits(8, Vec3::new(0.0, 0.0, 100.0), true), "nor does the player when it is not the target");
        assert!(!gate.admits(7, Vec3::new(0.0, 0.0, 500.0), false), "the target outside the zone does not");
        assert!(gate.admits(7, Vec3::new(0.0, 0.0, 500.0), true), "the player target inside the override radius does");
    }

    /// The override radius belongs to the player alone.
    #[test]
    fn an_ambusher_s_override_radius_is_the_players_alone() {
        use byroredux_core::ecs::components::EatSleepLocation;
        let very = disposition(Aggression::VeryAggressive);
        let mut world = fixture();
        world.register::<AmbushBehavior>();
        let ambusher = spawn_actor(&mut world, Vec3::ZERO, BANDITS, Some(very));
        world.insert(
            ambusher,
            AmbushBehavior { zone: EatSleepLocation::NearCurrentLocation, zone_radius: 300.0, target_form_id: None },
        );
        // A guard (an enemy of the bandits) 800 away: outside the zone, and the
        // override is the player's, so the ambusher holds.
        world.resource_mut::<FactionRelations>().set_reaction(form(BANDITS), form(GUARDS), CombatReaction::Enemy);
        let guard = spawn_actor(&mut world, Vec3::new(0.0, 0.0, 800.0), GUARDS, Some(disposition(Aggression::Unaggressive)));
        run_once(&world);
        assert!(world.get::<AiCombatState>(ambusher).is_none(), "the override radius is for the player");
        // Closer, inside the zone: it springs on the guard.
        world.insert(guard, Transform::new(Vec3::new(0.0, 0.0, 200.0), Default::default(), 1.0));
        world.insert(guard, GlobalTransform::new(Vec3::new(0.0, 0.0, 200.0), Default::default(), 1.0));
        run_once(&world);
        assert_eq!(world.get::<AiCombatState>(ambusher).map(|s| s.target), Some(guard));
    }

    /// #7692 — `ForceFlee` finds the player as a threat. The player has no `CombatDisposition`, so the search
    /// asked "would the player attack this actor?" and never got a yes: an NPC told to run from a hostile
    /// player stood still. It now asks from the actor's side, which also covers a Cowardly actor.
    #[test]
    fn force_flee_runs_from_a_hostile_player_and_only_a_hostile_one() {
        use byroredux_scripting::obscript_more::FleeRequest;
        let build = |faction: u32, ai: ActorAiData| {
            let mut world = fixture();
            byroredux_scripting::register(&mut world);
            world.register::<ActorVitals>();
            world.register::<GlobalTransform>();
            world.register::<super::super::flee::FleeState>();
            let actor = spawn_actor(&mut world, Vec3::ZERO, faction, Some(ai));
            let player = spawn_actor(&mut world, Vec3::new(0.0, 0.0, 400.0), PLAYER_FACTION, None);
            world.insert(actor, ActorVitals { health: 100 });
            world.insert_resource(crate::systems::PlayerEntity(Some(player)));
            world.resource_mut::<FactionRelations>().set_reaction(form(GUARDS), form(PLAYER_FACTION), CombatReaction::Enemy);
            world.insert(actor, FleeRequest::default());
            (world, actor, player)
        };
        let run = |world: &World| super::super::flee::flee_system(world, 0.0);

        // Hostile faction, an Aggressive actor: the player is its enemy, so it runs from them.
        let (world, actor, player) = build(GUARDS, disposition(Aggression::Aggressive));
        run(&world);
        assert_eq!(world.get::<super::super::flee::FleeState>(actor).and_then(|s| s.threat()), Some(player));

        // A Cowardly actor never attacks, but the player is still its enemy.
        let coward = ActorAiData { confidence: Confidence::Cowardly, ..disposition(Aggression::Aggressive) };
        let (world, actor, player) = build(GUARDS, coward);
        run(&world);
        assert_eq!(world.get::<super::super::flee::FleeState>(actor).and_then(|s| s.threat()), Some(player));

        // A friendly player is nothing to run from: the request finds no threat and the actor stays.
        let (world, actor, _) = build(BANDITS, disposition(Aggression::Aggressive));
        run(&world);
        assert!(!world.has::<super::super::flee::FleeState>(actor));
    }

    /// #5017 — a dormant "Starts Unconscious" sentry detects but cannot
    /// react: it arms no combat while unconscious, though an awake hostile
    /// still attacks it. Once woken, it attacks like any other perceiver.
    #[test]
    fn an_unconscious_perceiver_starts_no_combat_until_woken() {
        let mut world = fixture();
        world.register::<byroredux_scripting::ActorControlState>();
        let very = disposition(Aggression::VeryAggressive);
        let turret = spawn_actor(&mut world, Vec3::ZERO, BANDITS, Some(very));
        let player = spawn_actor(&mut world, Vec3::new(0.0, 0.0, 800.0), PLAYER_FACTION, None);
        world.insert_resource(crate::systems::PlayerEntity(Some(player)));
        let guard = spawn_actor(&mut world, Vec3::new(60.0, 0.0, 0.0), GUARDS, Some(very));
        byroredux_scripting::update_actor_control(&world, turret, |state| {
            state.set_unconscious(true)
        });

        run_once(&world);
        assert!(
            world.get::<AiCombatState>(turret).is_none(),
            "unconscious: no reaction"
        );
        assert_eq!(
            world.get::<AiCombatState>(guard).map(|s| s.target),
            Some(turret),
            "still a target"
        );

        byroredux_scripting::update_actor_control(&world, turret, |state| {
            state.set_unconscious(false)
        });
        run_once(&world);
        assert!(
            world.get::<AiCombatState>(turret).is_some(),
            "awake: it fights"
        );
    }

    /// #7690 — `SetRestrained`: "will not move from their current position, or enter combat" (GECK, Oblivion /
    /// FO3 / FNV). A restrained captive arms no fight though a hostile stands beside it; the hostile still
    /// attacks it, and once released it fights. Skyrim+ (CK) names no combat rule, so there it arms.
    #[test]
    fn a_restrained_perceiver_arms_no_combat_on_the_geck_games_only() {
        use byroredux_plugin::esm::reader::GameKind;
        let very = disposition(Aggression::VeryAggressive);
        let build = |game: Option<GameKind>| {
            let mut world = fixture();
            world.register::<byroredux_scripting::ActorControlState>();
            if let Some(game) = game {
                world.insert_resource(byroredux_scripting::ScriptGame(game));
            }
            let captive = spawn_actor(&mut world, Vec3::ZERO, BANDITS, Some(very));
            let player = spawn_actor(&mut world, Vec3::new(0.0, 0.0, 800.0), PLAYER_FACTION, None);
            world.insert_resource(crate::systems::PlayerEntity(Some(player)));
            let guard = spawn_actor(&mut world, Vec3::new(60.0, 0.0, 0.0), GUARDS, Some(very));
            byroredux_scripting::update_actor_control(&world, captive, |state| state.set_restrained(true));
            (world, captive, guard)
        };

        for game in [None, Some(GameKind::Oblivion), Some(GameKind::Fallout3NV)] {
            let (world, captive, guard) = build(game);
            run_once(&world);
            assert!(world.get::<AiCombatState>(captive).is_none(), "{game:?}: a restrained actor enters no combat");
            assert_eq!(world.get::<AiCombatState>(guard).map(|s| s.target), Some(captive), "{game:?}: still a target");
            byroredux_scripting::update_actor_control(&world, captive, |state| state.set_restrained(false));
            run_once(&world);
            assert!(world.get::<AiCombatState>(captive).is_some(), "{game:?}: released, it fights");
        }
        for game in [GameKind::Skyrim, GameKind::Fallout4] {
            let (world, captive, _) = build(Some(game));
            run_once(&world);
            assert!(world.get::<AiCombatState>(captive).is_some(), "{game:?}: the CK page names no combat rule");
        }
    }

    fn move_to(world: &World, entity: EntityId, at: Vec3) {
        world
            .query_mut::<GlobalTransform>()
            .unwrap()
            .get_mut(entity)
            .unwrap()
            .translation = at;
    }

    /// #4816 — an ambient combat whose target leaves range ends after
    /// `DISENGAGE_GRACE_SECS` without contact, not before; a contact regained
    /// inside the grace window resets the clock.
    #[test]
    fn ambient_combat_disengages_after_the_grace_period_out_of_contact() {
        let mut world = fixture();
        let hunter = spawn_actor(
            &mut world,
            Vec3::ZERO,
            BANDITS,
            Some(disposition(Aggression::Frenzied)),
        );
        let prey = spawn_actor(
            &mut world,
            Vec3::X * 50.0,
            GUARDS,
            Some(disposition(Aggression::Unaggressive)),
        );
        let mut system = make_faction_hostility_system();
        system(&world, EVALUATION_PERIOD_SECS);
        assert_eq!(world.get::<AiCombatState>(hunter).map(|s| s.target), Some(prey));
        assert_eq!(
            world.get::<AmbientEngagement>(hunter).map(|e| e.target),
            Some(prey)
        );

        let far = Vec3::X * 1.0e6;
        let evaluations = (DISENGAGE_GRACE_SECS / EVALUATION_PERIOD_SECS) as usize;
        // Out of range for most of the window, then back: the clock resets.
        move_to(&world, prey, far);
        for _ in 0..evaluations - 1 {
            system(&world, EVALUATION_PERIOD_SECS);
        }
        assert!(world.get::<AiCombatState>(hunter).is_some(), "inside the grace window");
        move_to(&world, prey, Vec3::X * 50.0);
        system(&world, EVALUATION_PERIOD_SECS);
        assert_eq!(
            world.get::<AmbientEngagement>(hunter).map(|e| e.out_of_contact_secs),
            Some(0.0),
            "regained contact resets the clock"
        );

        move_to(&world, prey, far);
        for _ in 0..evaluations - 1 {
            system(&world, EVALUATION_PERIOD_SECS);
        }
        assert!(world.get::<AiCombatState>(hunter).is_some());
        system(&world, EVALUATION_PERIOD_SECS);
        assert!(
            world.get::<AiCombatState>(hunter).is_none(),
            "a full grace period out of contact ends ambient combat"
        );
        assert!(world.get::<AmbientEngagement>(hunter).is_none());
    }

    /// #4816 — only combats this system started disengage. A scripted
    /// `StartCombat` (no marker), or one a script re-targeted, is left alone
    /// however long its target stays away.
    #[test]
    fn scripted_combat_never_disengages_on_lost_contact() {
        let mut world = fixture();
        let calm = Some(disposition(Aggression::Unaggressive));
        let scripted = spawn_actor(&mut world, Vec3::ZERO, BANDITS, calm);
        let target = spawn_actor(&mut world, Vec3::X * 1.0e6, GUARDS, calm);
        let retargeted = spawn_actor(&mut world, Vec3::Z * 10.0, BANDITS, calm);
        world.insert(
            scripted,
            AiCombatState {
                target,
                attack_cooldown_remaining: 0.0,
            },
        );
        world.insert(
            retargeted,
            AiCombatState {
                target,
                attack_cooldown_remaining: 0.0,
            },
        );
        // A stale marker from an ambient combat against someone else.
        world.insert(
            retargeted,
            AmbientEngagement {
                target: scripted,
                out_of_contact_secs: DISENGAGE_GRACE_SECS,
            },
        );
        let mut system = make_faction_hostility_system();
        system(&world, DISENGAGE_GRACE_SECS * 2.0);
        for actor in [scripted, retargeted] {
            assert_eq!(world.get::<AiCombatState>(actor).map(|s| s.target), Some(target));
        }
        assert!(
            world.get::<AmbientEngagement>(retargeted).is_none(),
            "the stale marker is dropped, not acted on"
        );
    }

    /// #4826 — a corpse neither perceives nor is perceived. Every dead actor
    /// here is the nearest candidate, so a regression that drops the `Dead`
    /// skip shows up as a wrong target as well as a missing one.
    #[test]
    fn dead_actors_are_neither_perceivers_nor_targets() {
        let frenzied = disposition(Aggression::Frenzied);
        let calm = disposition(Aggression::Unaggressive);

        // Dead perceiver and dead nearest target in one fixture. The only
        // live target is farther from `hunter` than the corpse is.
        let mut world = fixture();
        let prey = spawn_actor(&mut world, Vec3::ZERO, GUARDS, Some(calm));
        let corpse = spawn_actor(&mut world, Vec3::X * 20.0, BANDITS, Some(frenzied));
        world.insert(corpse, Dead);
        let hunter = spawn_actor(&mut world, Vec3::X * 100.0, BANDITS, Some(frenzied));
        run_once(&world);
        assert_eq!(
            world.get::<AiCombatState>(hunter).map(|s| s.target),
            Some(prey),
            "the corpse is nearer, but it is not a target"
        );
        assert!(
            world.get::<AiCombatState>(corpse).is_none(),
            "a dead perceiver starts no combat"
        );
        assert!(world.get::<AiCombatState>(prey).is_none());

        // A dead player is not a target; a living one is (the control).
        let player_target = |dead: bool| {
            let mut world = fixture();
            let hunter = spawn_actor(&mut world, Vec3::ZERO, BANDITS, Some(frenzied));
            let player = spawn_actor(&mut world, Vec3::X * 50.0, PLAYER_FACTION, None);
            if dead {
                world.insert(player, Dead);
            }
            world.insert_resource(crate::systems::PlayerEntity(Some(player)));
            run_once(&world);
            (world.get::<AiCombatState>(hunter).map(|s| s.target), player)
        };
        let (target, player) = player_target(false);
        assert_eq!(target, Some(player), "control: the live player is attacked");
        assert_eq!(player_target(true).0, None, "a dead player is not");
    }

    /// #4826 — combat a script already started is never retargeted, even by
    /// a nearer actor the perceiver would attack, and its strike cooldown is
    /// not reset. The free hunter shows that nearer actor is attackable.
    #[test]
    fn a_scripted_combat_target_is_kept() {
        let frenzied = disposition(Aggression::Frenzied);
        let calm = disposition(Aggression::Unaggressive);
        let mut world = fixture();
        let scripted_target = spawn_actor(&mut world, Vec3::X * 400.0, GUARDS, Some(calm));
        let prey = spawn_actor(&mut world, Vec3::X * 50.0, GUARDS, Some(calm));
        let scripted = spawn_actor(&mut world, Vec3::ZERO, BANDITS, Some(frenzied));
        let state = AiCombatState {
            target: scripted_target,
            attack_cooldown_remaining: 0.3,
        };
        world.insert(scripted, state);
        let free = spawn_actor(&mut world, Vec3::X * 80.0, BANDITS, Some(frenzied));

        run_once(&world);
        assert_eq!(
            world.get::<AiCombatState>(scripted).map(|s| *s),
            Some(state)
        );
        assert_eq!(
            world.get::<AiCombatState>(free).map(|s| s.target),
            Some(prey),
            "control: the nearer actor is a valid target for an unarmed hunter"
        );
    }

    /// #4826 — sight is blocked by a wall but not by the player's own
    /// kinematic capsule, which a ray aimed at the player always ends inside.
    /// Both hunters are allied, so the player is the only thing either sees;
    /// the wall stands between the second hunter and the player only.
    #[test]
    fn sight_ignores_the_player_capsule_but_not_a_wall() {
        use byroredux_core::ecs::components::collision::{
            CollisionShape, MotionType, RigidBodyData,
        };
        let centre = crate::npc_spawn::FALLBACK_ACTOR_CAPSULE_CENTRE_HEIGHT;
        let mut world = fixture();
        world.register::<byroredux_physics::RapierHandles>();
        world.insert_resource(byroredux_physics::PhysicsWorld::new());
        let very = disposition(Aggression::VeryAggressive);
        let clear = spawn_actor(&mut world, Vec3::ZERO, BANDITS, Some(very));
        let walled = spawn_actor(
            &mut world,
            Vec3::new(1000.0, 0.0, 800.0),
            BANDITS,
            Some(very),
        );
        world.resource_mut::<FactionRelations>().set_reaction(
            form(BANDITS),
            form(BANDITS),
            CombatReaction::Ally,
        );
        let player_at = Vec3::new(0.0, centre, 800.0);
        let player = spawn_actor(&mut world, player_at, PLAYER_FACTION, None);
        world.insert(
            player,
            CollisionShape::Capsule {
                half_height: 46.0,
                radius: 18.0,
            },
        );
        world.insert(
            player,
            RigidBodyData {
                motion_type: MotionType::CharacterKinematic,
                ..RigidBodyData::static_body()
            },
        );
        world.insert_resource(crate::systems::PlayerEntity(Some(player)));
        let wall_at = Vec3::new(500.0, centre, 800.0);
        let wall = world.spawn();
        world.insert(wall, Transform::new(wall_at, Default::default(), 1.0));
        world.insert(wall, GlobalTransform::new(wall_at, Default::default(), 1.0));
        world.insert(
            wall,
            CollisionShape::Cuboid {
                half_extents: Vec3::new(10.0, 300.0, 300.0),
            },
        );
        world.insert(wall, RigidBodyData::static_body());
        assert_eq!(
            byroredux_physics::register_newcomers_and_refresh_queries(&world),
            2,
            "the wall and the player capsule are both in the physics world"
        );

        run_once(&world);
        assert_eq!(
            world.get::<AiCombatState>(clear).map(|s| s.target),
            Some(player),
            "the player's own capsule must not occlude the ray aimed at it"
        );
        assert!(
            world.get::<AiCombatState>(walled).is_none(),
            "a wall between the hunter and the player blocks sight"
        );
    }

    // The mid-spawn window (#4817: a root is a valid perceiver before its
    // saved `Dead` and body land) is not pinned here. The fix decides where
    // the guard lives (a completion stamp or a marker this system reads), so
    // its test ships with that fix.

    #[test]
    fn no_detection_config_means_no_ambient_hostility() {
        let mut world = fixture();
        world.remove_resource::<DetectionConfig>();
        let frenzied = disposition(Aggression::Frenzied);
        let a = spawn_actor(&mut world, Vec3::ZERO, BANDITS, Some(frenzied));
        spawn_actor(&mut world, Vec3::X * 10.0, GUARDS, Some(frenzied));
        let mut system = make_faction_hostility_system();
        system(&world, EVALUATION_PERIOD_SECS);
        assert!(world.get::<AiCombatState>(a).is_none());
    }

    /// A victim and an attacker standing 50 apart. Neither is hostile to the other by the ambient
    /// rules (both unaggressive, no relation), so any fight is the hit's doing. The attacker is a
    /// living actor (it has vitals), as an NPC striker is.
    fn bystanders(victim_ai: ActorAiData) -> (World, EntityId, EntityId) {
        let mut world = fixture();
        world.register::<Dead>();
        world.register::<ActorVitals>();
        world.register::<byroredux_scripting::ActorControlState>();
        world.register::<byroredux_scripting::AiSuspended>();
        world.register::<super::super::flee::FleeState>();
        let calm = disposition(Aggression::Unaggressive);
        let victim = spawn_actor(&mut world, Vec3::ZERO, GUARDS, Some(victim_ai));
        let attacker = spawn_actor(&mut world, Vec3::X * 50.0, BANDITS, Some(calm));
        world.insert(attacker, ActorVitals { health: 100 });
        (world, victim, attacker)
    }

    fn hit(aggressor: EntityId, damage: f32) -> byroredux_scripting::HitEvent {
        byroredux_scripting::HitEvent {
            aggressor,
            source: aggressor,
            projectile: 0,
            damage,
            physical: None,
            power_attack: false,
            sneak_attack: false,
            bash_attack: false,
            blocked: false,
            arrow: false,
            ignores_resistance: false,
        }
    }

    /// #7678 — an actor struck by someone the ambient rules do not make it fight turns on them, as an
    /// ambient engagement, so the fight ends once it has lost sight of its attacker for the grace
    /// period (and its package resumes) rather than chasing for ever.
    #[test]
    fn a_struck_bystander_turns_on_its_attacker_and_gives_up_when_it_loses_sight() {
        let (world, victim, attacker) = bystanders(disposition(Aggression::Unaggressive));
        assert!(!actor_would_attack(&world, victim, attacker), "the premise: no ambient hostility");
        run_once(&world);
        assert!(world.get::<AiCombatState>(victim).is_none(), "and the hostility pass starts nothing");

        assert_eq!(provoke(&world, victim, attacker), Provocation::Fights);
        assert_eq!(world.get::<AiCombatState>(victim).map(|s| s.target), Some(attacker));
        assert_eq!(world.get::<AmbientEngagement>(victim).map(|e| e.target), Some(attacker));

        move_to(&world, attacker, Vec3::X * 1.0e6);
        let evaluations = (DISENGAGE_GRACE_SECS / EVALUATION_PERIOD_SECS) as usize;
        let mut system = make_faction_hostility_system();
        for _ in 0..evaluations {
            system(&world, EVALUATION_PERIOD_SECS);
        }
        assert!(world.get::<AiCombatState>(victim).is_none(), "a grace period out of sight ends the retaliation");
    }

    /// #7678 — a Cowardly victim "NEVER engages in combat" (CK / GECK AI Data): it runs from its attacker.
    #[test]
    fn a_struck_coward_runs_instead_of_fighting() {
        let coward = ActorAiData { confidence: Confidence::Cowardly, ..disposition(Aggression::Unaggressive) };
        let (world, victim, attacker) = bystanders(coward);
        assert_eq!(provoke(&world, victim, attacker), Provocation::Flees);
        assert!(world.get::<AiCombatState>(victim).is_none(), "a coward never engages");
        assert_eq!(world.get::<super::super::flee::FleeState>(victim).and_then(|s| s.threat()), Some(attacker));
        assert!(world.has::<byroredux_scripting::AiSuspended>(victim), "the flight owns the actor");
        // And a second hit while it runs changes nothing: it is held out of the AI.
        assert_eq!(provoke(&world, victim, attacker), Provocation::Ignored);
    }

    /// #7678 — the cases a hit must not provoke: the reaction needs a victim that can fight, not one
    /// that already is, and an attacker that is a living actor it is not allied with.
    #[test]
    fn a_hit_provokes_nothing_it_should_not() {
        let calm = disposition(Aggression::Unaggressive);
        let none_armed = |world: &World, victim: EntityId| {
            assert!(world.get::<AiCombatState>(victim).is_none(), "nothing may start a fight");
            assert!(world.get::<AmbientEngagement>(victim).is_none());
        };

        // A hit on oneself.
        let (world, victim, _) = bystanders(calm);
        assert_eq!(provoke(&world, victim, victim), Provocation::Ignored);
        none_armed(&world, victim);

        // A victim with no AI data (the player, a creature without any) cannot enter combat.
        let (mut world, _, attacker) = bystanders(calm);
        let unstamped = spawn_actor(&mut world, Vec3::Y * 50.0, PLAYER_FACTION, None);
        assert_eq!(provoke(&world, unstamped, attacker), Provocation::Ignored);
        none_armed(&world, unstamped);

        // A corpse, a ghost ("will not enter combat"), an unconscious or a restrained actor.
        for state in ["dead", "ghost", "unconscious", "restrained"] {
            let (world, victim, attacker) = bystanders(calm);
            match state {
                "dead" => {
                    world.query_mut::<Dead>().unwrap().insert(victim, Dead);
                }
                "ghost" => {
                    byroredux_scripting::update_actor_control(&world, victim, |s| s.ghost = true);
                }
                "unconscious" => {
                    byroredux_scripting::update_actor_control(&world, victim, |s| s.set_unconscious(true));
                }
                _ => {
                    byroredux_scripting::update_actor_control(&world, victim, |s| s.set_restrained(true));
                }
            }
            assert_eq!(provoke(&world, victim, attacker), Provocation::Ignored, "{state} victim");
            none_armed(&world, victim);
        }

        // Already fighting: not retargeted, so a victim struck from two sides does not flicker.
        let (mut world, victim, attacker) = bystanders(calm);
        let busy_with = world.spawn();
        world
            .query_mut::<AiCombatState>()
            .unwrap()
            .insert(victim, AiCombatState { target: busy_with, attack_cooldown_remaining: 0.0 });
        assert_eq!(provoke(&world, victim, attacker), Provocation::Ignored);
        assert_eq!(world.get::<AiCombatState>(victim).map(|s| s.target), Some(busy_with));

        // An attacker that is not a living actor (a mine, a trap), or is dead (its last arrow).
        let (mut world, victim, _) = bystanders(calm);
        let mine = world.spawn();
        assert_eq!(provoke(&world, victim, mine), Provocation::Ignored, "a mine is not an actor");
        none_armed(&world, victim);
        let (world, victim, attacker) = bystanders(calm);
        world.query_mut::<Dead>().unwrap().insert(attacker, Dead);
        assert_eq!(provoke(&world, victim, attacker), Provocation::Ignored, "a dead shooter");
        none_armed(&world, victim);
    }

    /// #7678 — friends and allies are not provoked: a companion caught in the player's splash must not
    /// turn on them.
    #[test]
    fn a_struck_ally_is_left_alone() {
        let (world, victim, attacker) = bystanders(disposition(Aggression::Unaggressive));
        world.resource_mut::<FactionRelations>().set_reaction(form(GUARDS), form(BANDITS), CombatReaction::Friend);
        assert_eq!(provoke(&world, victim, attacker), Provocation::Ignored);
        assert!(world.get::<AiCombatState>(victim).is_none());
        // The same pair as enemies is provoked.
        world.resource_mut::<FactionRelations>().set_reaction(form(GUARDS), form(BANDITS), CombatReaction::Enemy);
        assert_eq!(provoke(&world, victim, attacker), Provocation::Fights);
    }

    /// #7678 — the system reads the frame's hits; a hit that deals nothing (a harmless launch) is no
    /// attack.
    #[test]
    fn the_system_answers_a_hit_that_deals_damage_and_not_one_that_does_not() {
        let (mut world, victim, attacker) = bystanders(disposition(Aggression::Unaggressive));
        world.register::<byroredux_scripting::HitEvent>();
        world.query_mut::<byroredux_scripting::HitEvent>().unwrap().insert(victim, hit(attacker, 0.0));
        provocation_system(&world, 0.0);
        assert!(world.get::<AiCombatState>(victim).is_none(), "a zero-damage hit provokes nothing");
        world.query_mut::<byroredux_scripting::HitEvent>().unwrap().insert(victim, hit(attacker, 7.0));
        provocation_system(&world, 0.0);
        assert_eq!(world.get::<AiCombatState>(victim).map(|s| s.target), Some(attacker));
    }
}
