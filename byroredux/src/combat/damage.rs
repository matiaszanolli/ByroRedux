//! Combat damage: HitEvent → Health damage → death transition.

use super::common::*;

use byroredux_core::animation::AnimationPlayer;
use byroredux_core::character::{CharacterLevel, CharacterRuleset, DerivedOutput, DerivedScope, MeleeDamageConfig};
use byroredux_core::ecs::components::{
    ActorValues, ActorVitals, CreatureAttack, Dead, EquippedWeapon,
};
use byroredux_core::ecs::storage::{Component, EntityId};
use byroredux_core::ecs::{Resource, SparseSetStorage, World};
use byroredux_core::math::{Quat, Vec3};
use std::collections::HashMap;

use crate::components::AnimationTarget;
use crate::interaction::{camera_ray, ActionState, InputAction};
use crate::systems::{PlayerEntity, PlayerMode};

/// [`attack_damage`] composed with the aggressor's perk entry points
/// (`Calculate Weapon Damage` / `Mod Attack Damage`, M47.2) for a strike on
/// `target`. The target's defenses (Block, Damage Threshold) are resolved
/// where the hit lands, in [`combat_damage_system`] (#2980). Callers must
/// hold no storage guard: the composition evaluates perk conditions, which
/// lock arbitrary components.
pub(crate) fn attack_damage_against(world: &World, aggressor: EntityId, target: EntityId) -> f32 {
    let base = attack_damage(world, aggressor);
    byroredux_scripting::perk_entry_points::compose_outgoing_damage(world, aggressor, target, base)
        .max(0.0)
}

/// Weapon-scaled swing cooldown. `EquippedWeapon::speed` is a cadence
/// multiplier (>1.0 = faster attacks) on [`MELEE_COOLDOWN_SECONDS`]; `0.0`
/// (unset/undecoded) falls back to the flat baseline.
pub(crate) fn attack_cooldown_seconds(world: &World, aggressor: EntityId) -> f32 {
    world
        .get::<EquippedWeapon>(aggressor)
        .filter(|weapon| weapon.speed > 0.0)
        .map_or(MELEE_COOLDOWN_SECONDS, |weapon| {
            MELEE_COOLDOWN_SECONDS / weapon.speed
        })
}

/// Same-frame HitEvent → Health damage → death transition.
pub(crate) fn combat_damage_system(world: &World, _dt: f32) {
    let events: Vec<(EntityId, byroredux_scripting::HitEvent)> = world
        .query::<byroredux_scripting::HitEvent>()
        .map(|events| {
            events
                .iter()
                .map(|(entity, event)| (entity, *event))
                .collect()
        })
        .unwrap_or_default();

    for (target, event) in events {
        if world.get::<Dead>(target).is_some() {
            continue;
        }
        let Some(vitals) = world.get::<ActorVitals>(target).map(|vitals| *vitals) else {
            continue;
        };
        // `blocked` is the target's defense, so it is resolved here rather
        // than folded into the producer's `damage` (#2980); so is its
        // Damage Threshold (M47.2).
        // M47.2 — a ghost "cannot be harmed by a weapon or spell in any way"
        // (CS / GECK *SetGhost*): the hit lands for nothing.
        // VATS-LIMB-002/-003 - a VATS volley also carries each landed shot's own damage, already multiplied by the
        // struck part's `BPND` multiplier, so each shot meets the threshold at its own value. Snapshotted so the
        // component guard dies before the defence reads below take theirs.
        let mut strikes = world
            .get::<byroredux_scripting::HitParts>(target)
            .map(|parts| parts.0.clone());
        let damage = if event.blocked || byroredux_scripting::is_ghost(world, target) {
            0.0
        } else {
            // #6440 — DT is a per-shot defence: a folded VATS volley carries its shot
            // count beside the event, and each shot meets the threshold on its own
            // (`max(d − DT, d·m)` per shot, not `max(N·d − DT, N·d·m)` on the sum).
            let mitigated = |per_shot: f32| {
                // Skyrim: the wearer's armor rating takes its share (a no-op where the book is empty).
                crate::armor::mitigate(
                    world,
                    target,
                    apply_damage_threshold(world, event.aggressor, target, per_shot),
                )
            };
            match &mut strikes {
                Some(strikes) if !strikes.is_empty() => {
                    for strike in &mut *strikes {
                        strike.damage = mitigated(strike.damage.max(0.0));
                    }
                    strikes.iter().map(|strike| strike.damage).sum()
                }
                _ => {
                    let shots = world
                        .get::<byroredux_scripting::HitShots>(target)
                        .map_or(1, |shots| shots.0.max(1));
                    shots as f32 * mitigated(event.damage.max(0.0) / shots as f32)
                }
            }
        };
        // #7054 — the target's own guard can stop a share of the hit.
        let guard = if event.blocked { None } else { target_block(world, &event, target) };
        // Oblivion's armor rating and Resist Normal Weapons (the weapon-damage formula's last two terms).
        let defense = weapon_defense(world, &event, target);
        let vats_multiplier = if PlayerEntity::get(world) == Some(target) && crate::systems::vats::vats_active(world) {
            world
                .try_resource::<byroredux_core::character::VatsModel>()
                .map_or(1.0, |model| model.player_damage_mult)
        } else {
            1.0
        };
        let scale_damage = |damage| {
            let damage = guard.map_or(damage, |stopped| damage * (1.0 - stopped));
            defense.map_or(damage, |defense| damage * defense.factor()) * vats_multiplier
        };
        let damage = scale_damage(damage);
        // #7054 — the target's own guard can stop a share of the hit.
        // Oblivion's armor rating and Resist Normal Weapons (the weapon-damage formula's last two terms).
        // Judged before the strike lands: a kill clears the victim's combat state. A kill in a fight the player
        // started is murder although the victim is fighting back (#7803).
        let crime = crate::crime::player_strike_is_crime(world, event.aggressor, target);
        let players_fight = !crime && crate::crime::player_started_fight(world, event.aggressor, target);
        let Some((before, after)) = apply_health_damage(world, target, vitals.health, damage)
        else {
            continue;
        };
        // M47.2 — an essential actor (or a protected one, unless the player
        // struck) goes into bleedout instead of dying.
        let spared =
            after <= 0.0 && byroredux_scripting::spare_from_death(world, target, Some(event.aggressor));
        let killed = after <= 0.0 && !spared;
        let mut outcome = format!("health {:.1} -> {:.1}", before, after);
        if let Some(stopped) = guard {
            outcome.push_str(&format!("; blocked {:.0}%", stopped * 100.0));
        }
        if let Some(defense) = defense {
            if defense.armor_stopped > 0.0 {
                outcome.push_str(&format!("; armor {:.0}%", defense.armor_stopped * 100.0));
            }
            if defense.resisted > 0.0 {
                outcome.push_str(&format!("; resisted {:.0}%", defense.resisted * 100.0));
            }
        }
        if spared {
            outcome.push_str("; bleedout");
        }
        note_player_damage(world, event.aggressor, target, before - after.max(0.0));
        // Oblivion skill-use leveling (#7051): the blow landed on a living target, so it feeds the
        // weapon's skill (the player's blow) or the struck armor piece's (the player's hit).
        let seed = world
            .try_resource::<CombatState>()
            .map_or(0, |state| state.hits_landed)
            ^ (u64::from(target) << 32 | u64::from(event.aggressor));
        // An arrow that dealt nothing (a ghost, a blocked shot, a harmless launch) is no hit (BOW-USE-002).
        let arrow = event.arrow && damage > 0.0;
        crate::skill_use_emit::on_landed_hit(world, event.aggressor, target, event.blocked, arrow, guard.is_some(), seed);

        if killed {
            if let Some(mut dead) = world.query_mut::<Dead>() {
                dead.insert(target, Dead);
            }
            // A folded volley can kill before its last shot. Use the first strike whose
            // cumulative damage after defenses reaches the target's starting health.
            let mut cumulative = 0.0;
            let killing_strike = strikes.as_ref().and_then(|strikes| {
                strikes.iter().find(|strike| {
                    cumulative += strike.damage;
                    before > 0.0 && scale_damage(cumulative) >= before
                })
            });
            if let Some(location) = killing_strike.and_then(|strike| strike.body_location) {
                record_killing_blow(world, target, location);
            }
            // #5366 / #5434 — KILL story event, raised on the slain actor
            // (R1 = victim, R2 = killer; corpus-verified — `WIKill06`
            // fills its `Victim` alias from R1 and `DA08KillFriendNode`'s
            // tutorial-documented killer conditions run on R2). The
            // Story Manager dispatcher consumes it same-frame or next
            // (Pattern B marker); on pre-Creation titles it is a no-op.
            crate::systems::story_events::raise_kill_story_event(
                world,
                target,
                Some(event.aggressor),
            );
            outcome.push_str(&reconcile_new_death(world, target));
            award_kill_experience(world, target, vitals.health);
            add_death_leveled_lists(world, event.aggressor, target);
        }
        if crime || (killed && players_fight) {
            crate::crime::report_strike(world, event.aggressor, target, killed);
        }

        let by_player = PlayerEntity::get(world) == Some(event.aggressor);
        if let Some(mut state) = world.try_resource_mut::<CombatState>() {
            state.hits_landed = state.hits_landed.saturating_add(1);
            if by_player {
                state.player_hits = state.player_hits.saturating_add(1);
            }
            if killed {
                state.kills = state.kills.saturating_add(1);
                if by_player {
                    state.player_kills = state.player_kills.saturating_add(1);
                }
            }
            state.record(
                by_player,
                CombatTraceEntry {
                    target: Some(target),
                    incoming: event.damage,
                    damage,
                    health_before: Some(before),
                    health_after: Some(after),
                    killed,
                    outcome,
                },
            );
        }
    }
}