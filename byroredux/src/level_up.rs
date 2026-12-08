//! Shared level-up mutations for the gameplay console and the Fallout menu.

use byroredux_core::character::{LevelUpPoints, Perks};
use byroredux_core::ecs::components::ActorValues;
use byroredux_core::ecs::{EntityId, World};
use byroredux_plugin::esm::records::condition::Condition;
use byroredux_scripting::condition::{ConditionFunction, evaluate_function};
use byroredux_scripting::perk_entry_points::{PerkTake, plan_take_perk_with_skill_increases};

pub(crate) fn skill_value(world: &World, player: EntityId, avif: u32) -> f32 {
    evaluate_function(
        ConditionFunction::GetActorValue,
        &Condition {
            param_1: avif,
            ..Default::default()
        },
        player,
        world,
    )
}

pub(crate) fn skill_room(current: f32) -> u32 {
    (100.0 - current).max(0.0).floor() as u32
}

/// Spent points go to the `stored` layer: the base of a Fallout skill is
/// re-derived from SPECIAL and would drop them (#7805).
pub(crate) fn increase_skill(values: &mut ActorValues, avif: u32, spend: u32) {
    values.add_stored(avif, spend as f32);
}

pub(crate) fn apply_perk(owned: &mut Perks, take: PerkTake) -> Result<(), String> {
    if !owned.try_set_rank(take.perk, take.rank, take.max_rank) {
        return Err(format!(
            "perk {:08X} rejected rank {} (maximum {})",
            take.perk, take.rank, take.max_rank
        ));
    }
    if let Some(previous) = take.replaces {
        owned.remove(previous);
    }
    Ok(())
}

/// Commit the whole draft at the post-scheduler frame boundary. Build and
/// validate the replacement components before replacing any live value.
pub(crate) fn confirm_fallout(
    world: &mut World,
    player: EntityId,
    skills: &[(u32, u32)],
    perk: Option<u32>,
) -> Result<(), String> {
    let mut rewards = world
        .get::<LevelUpPoints>(player)
        .map(|rewards| *rewards)
        .ok_or("no level-up rewards remain")?;
    let mut values = world
        .get::<ActorValues>(player)
        .map(|values| (*values).clone())
        .ok_or("the player has no actor values")?;
    for (index, &(avif, spend)) in skills.iter().enumerate() {
        if spend > rewards.skill_points
            || spend > skill_room(skill_value(world, player, avif))
            || skills[..index].iter().any(|(skill, _)| *skill == avif)
        {
            return Err("the available skill points or skill values changed".into());
        }
        increase_skill(&mut values, avif, spend);
        rewards.skill_points -= spend;
    }

    if let Some(perk) = perk {
        rewards.perk_points = rewards
            .perk_points
            .checked_sub(1)
            .ok_or("no perk points remain")?;
        let increases: Vec<_> = skills
            .iter()
            .map(|&(avif, spend)| (avif, spend as f32))
            .collect();
        let take = plan_take_perk_with_skill_increases(world, player, perk, &increases)
            .map_err(|reason| reason.to_string())?;
        let mut owned = world
            .get::<Perks>(player)
            .map(|owned| (*owned).clone())
            .unwrap_or_default();
        apply_perk(&mut owned, take)?;
        world.insert(player, owned);
    }
    if !skills.is_empty() {
        world.insert(player, values);
    }
    world.insert(player, rewards);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use byroredux_core::character::CharacterLevel;
    use byroredux_plugin::esm::reader::GameKind;
    use byroredux_plugin::esm::records::condition::{ComparisonOp, ConditionValue, RunOn};
    use byroredux_plugin::esm::records::{AvifRecord, EsmIndex, PerkRecord};

    #[test]
    fn fallout_confirmation_validates_the_whole_draft_before_spending() {
        const SKILL: u32 = 0x2DB;
        const PERK: u32 = 0x1234;
        let mut world = World::new();
        world.insert_resource(byroredux_scripting::ScriptGame(GameKind::Fallout3NV));
        let mut index = EsmIndex {
            game: GameKind::Fallout3NV,
            ..Default::default()
        };
        index.actor_values.insert(
            SKILL,
            AvifRecord {
                form_id: SKILL,
                editor_id: "AVScience".into(),
                ..Default::default()
            },
        );
        index.perks.insert(
            PERK,
            PerkRecord {
                form_id: PERK,
                playable: true,
                num_ranks: 1,
                conditions: vec![Condition {
                    function_index: 495,
                    comparator: ComparisonOp::Ge,
                    comparand: ConditionValue::Literal(100.0),
                    run_on: RunOn::Subject,
                    param_1: SKILL,
                    ..Default::default()
                }],
                ..Default::default()
            },
        );
        byroredux_scripting::install_actor_value_names(&mut world, &index);
        byroredux_scripting::perk_entry_points::install_perk_entry_points(&mut world, &index);
        let player = world.spawn();
        world.insert(player, CharacterLevel { level: 2, xp: 0 });
        world.insert(player, ActorValues::from_pairs([(SKILL, 98.0)]));
        let before = LevelUpPoints {
            skill_points: 3,
            perk_points: 1,
            ..Default::default()
        };
        world.insert(player, before);

        assert!(confirm_fallout(&mut world, player, &[(SKILL, 1)], Some(PERK)).is_err());
        assert!(confirm_fallout(&mut world, player, &[(SKILL, 3)], Some(PERK)).is_err());
        assert_eq!(skill_value(&world, player, SKILL), 98.0);
        assert_eq!(*world.get::<LevelUpPoints>(player).unwrap(), before);
        assert!(world.get::<Perks>(player).is_none());

        confirm_fallout(&mut world, player, &[(SKILL, 2)], Some(PERK)).unwrap();
        assert_eq!(skill_value(&world, player, SKILL), 100.0);
        assert_eq!(world.get::<Perks>(player).unwrap().rank(PERK), 1);
        let rewards = world.get::<LevelUpPoints>(player).unwrap();
        assert_eq!((rewards.skill_points, rewards.perk_points), (1, 0));
    }
}
