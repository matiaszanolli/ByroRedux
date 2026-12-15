//! Combat experience: kill XP, level-up, skill progression, chargen catch-up.

use byroredux_core::character::CharacterRuleset;
use byroredux_core::ecs::components::ActorValues;
use byroredux_core::ecs::storage::EntityId;
use byroredux_core::ecs::{Resource, World};
use std::collections::HashMap;

use crate::systems::PlayerEntity;

/// The player's damage dealt to each actor still standing, for the kill
/// experience share. Session state, `NOT_SAVED_BY_DESIGN`.
#[derive(Debug, Default)]
pub(crate) struct PlayerDamageDealt(pub HashMap<EntityId, f32>);

impl Resource for PlayerDamageDealt {}

/// Add the player's `dealt` damage on `target` to its kill-experience share.
pub(crate) fn note_player_damage(world: &World, aggressor: EntityId, target: EntityId, dealt: f32) {
    let is_player = PlayerEntity::get(world) == Some(aggressor);
    if !is_player || dealt <= 0.0 || world.try_resource::<ExperienceRules>().is_none() {
        return;
    }
    if let Some(mut dealt_by_player) = world.try_resource_mut::<PlayerDamageDealt>() {
        *dealt_by_player.0.entry(target).or_default() += dealt;
    }
}

/// Fallout 3 / New Vegas kill experience (M47.2), from the GECK *Experience
/// Settings* page: a kill of an NPC or a creature rewards the player with the
/// `iXPRewardKillNPC*` / `iXPRewardKillOpponent*` of the difficulty band the
/// victim's level falls in (each band's upper level is `iXPLevelKillNPC*` /
/// `iXPLevelKillCreature*`; above the last, "very hard"), but only when the
/// player dealt at least `iXPDeathRewardHealthThreshold` percent of the
/// victim's health. Installed when the load order authors those settings.
///
/// Neither master authors the five `iXPRewardKillNPC*` rewards, so they take
/// the engine defaults [`NPC_KILL_REWARD_DEFAULTS`].
#[derive(Debug, Clone, Default)]
pub(crate) struct ExperienceRules {
    /// `(highest level, reward)` per band, easiest first.
    pub(super) npc_bands: Vec<(f32, f32)>,
    pub(super) creature_bands: Vec<(f32, f32)>,
    /// The share of a victim's health the player must have dealt.
    pub(super) health_share: f32,
    /// Creature base records (`CREA`) — the other bases are NPCs.
    pub(super) creature_bases: std::collections::HashSet<u32>,
}

impl Resource for ExperienceRules {}

impl ExperienceRules {
    fn reward(&self, level: f32, creature: bool) -> f32 {
        let bands = if creature {
            &self.creature_bands
        } else {
            &self.npc_bands
        };
        bands
            .iter()
            .find(|(highest, _)| level <= *highest)
            .or(bands.last())
            .map_or(0.0, |(_, reward)| *reward)
    }
}

/// The engine defaults of `iXPRewardKillNPC{VeryEasy,Easy,Average,Hard,VeryHard}`
/// — 0 / 10 / 20 / 30 / 50 on the GECK *Experience Settings* page and in
/// `Fallout3.exe`'s static setting table (each value precedes a pointer to its
/// name). Read when a load order does not author the setting; FalloutNV.esm
/// and Fallout3.esm author none of the five.
const NPC_KILL_REWARD_DEFAULTS: [(&str, f32); 5] = [
    ("iXPRewardKillNPCVeryEasy", 0.0),
    ("iXPRewardKillNPCEasy", 10.0),
    ("iXPRewardKillNPCAverage", 20.0),
    ("iXPRewardKillNPCHard", 30.0),
    ("iXPRewardKillNPCVeryHard", 50.0),
];

/// Install (or remove) [`ExperienceRules`] for a load order.
pub(crate) fn install_experience_rules(
    world: &mut World,
    index: &byroredux_plugin::esm::records::EsmIndex,
) -> bool {
    const DIFFICULTIES: [&str; 5] = ["VeryEasy", "Easy", "Average", "Hard", "VeryHard"];
    // The GECK page documents Fallout 3 / New Vegas. Skyrim.esm authors the
    // same `iXPLevelKill*` / `iXPRewardKillOpponent*` names but levels by
    // skill use and awards no kill experience — the profile's row (#5921).
    if !index.character_rules.awards_kill_experience() {
        world.remove_resource::<ExperienceRules>();
        return false;
    }
    let setting = |name: String| {
        index.game_setting_float(&name).or_else(|| {
            NPC_KILL_REWARD_DEFAULTS
                .iter()
                .find(|(default, _)| *default == name)
                .map(|(_, value)| *value)
        })
    };
    let bands = |reward: &str, level: &str| -> Option<Vec<(f32, f32)>> {
        DIFFICULTIES
            .iter()
            .map(|band| {
                Some((
                    setting(format!("iXPLevelKill{level}{band}"))?,
                    setting(format!("iXPRewardKill{reward}{band}"))?,
                ))
            })
            .collect()
    };
    let rules = (|| {
        Some(ExperienceRules {
            npc_bands: bands("NPC", "NPC")?,
            creature_bands: bands("Opponent", "Creature")?,
            health_share: setting("iXPDeathRewardHealthThreshold".into())? / 100.0,
            creature_bases: index.creatures.keys().copied().collect(),
        })
    })();
    match rules {
        Some(rules) => {
            world.insert_resource(rules);
            world.init_resource::<PlayerDamageDealt>();
            true
        }
        None => {
            world.remove_resource::<ExperienceRules>();
            false
        }
    }
}

/// Award the player the kill experience for `victim` (see
/// [`ExperienceRules`]), composed by the player's `Adjust Experience Points`
/// perks (hook 9 — Swift Learner), and roll over any level it completes.
pub(crate) fn award_kill_experience(world: &World, victim: EntityId, health_avif: u32) {
    use byroredux_core::character::CharacterLevel;
    let Some(rules) = world
        .try_resource::<ExperienceRules>()
        .map(|rules| (*rules).clone())
    else {
        return;
    };
    let dealt = world
        .try_resource_mut::<PlayerDamageDealt>()
        .and_then(|mut dealt| dealt.0.remove(&victim))
        .unwrap_or(0.0);
    let health = world
        .get::<ActorValues>(victim)
        .and_then(|values| values.get(health_avif).map(|value| value.undamaged()))
        .unwrap_or(0.0);
    if health <= 0.0 || dealt < rules.health_share * health {
        return;
    }
    let Some(player) = crate::systems::PlayerEntity::get(world)
    else {
        return;
    };
    let level = world
        .get::<CharacterLevel>(victim)
        .map_or(1.0, |level| f32::from(level.level));
    let creature = world
        .get::<byroredux_scripting::SceneAliasCandidate>(victim)
        .is_some_and(|candidate| rules.creature_bases.contains(&candidate.base_form_id));
    let reward = rules.reward(level, creature);
    if reward <= 0.0 {
        return;
    }
    let xp = byroredux_scripting::perk_entry_points::compose_calculation(
        world,
        player,
        byroredux_scripting::perk_entry_points::PerkCalculation::ExperienceGain,
        reward,
        &[],
    )
    .max(0.0)
    .round() as u32;
    log::info!("Kill experience: +{xp} XP");
    grant_experience(world, player, xp);
}

/// Add `xp` to `player`'s progress, rolling levels by the ruleset's
/// `LevelingModel` up to its cap, and bank what each level grants (M47.2):
/// Whether the character-generation state was on at the last pass, so its end awards the levels the XP
/// earned meanwhile. `NOT_SAVED_BY_DESIGN`: derived from the saved ledger flag.
#[derive(Debug, Default)]
pub(crate) struct ChargenWatch(bool);

impl Resource for ChargenWatch {}

/// When `SetInChargen 0` ends the state, award the levels the accumulated XP is worth ("when the player
/// leaves this state, the appropriate number of levels will be immediately awarded" — GECK).
pub(crate) fn chargen_catch_up_system(world: &World, _dt: f32) {
    let now = byroredux_scripting::obscript_more::in_chargen(world);
    let was = match world.try_resource_mut::<ChargenWatch>() {
        Some(mut watch) => std::mem::replace(&mut watch.0, now),
        None => return,
    };
    if was && !now
        && let Some(player) = PlayerEntity::get(world) {
            grant_experience(world, player, 0);
        }
}

/// FO3 / FNV skill points (`base + int_mult·INT`, composed by the Adjust
/// Gained Skill Points hook 10 — `Educated`) and a perk on the cadence.
/// Callers hold no storage guard.
pub(crate) fn grant_experience(world: &World, player: EntityId, xp: u32) {
    use byroredux_core::character::{CharacterLevel, LevelUpPoints};
    // #5874 — progression reaches the player as notices, not only the log.
    if xp > 0 {
        // GUI-PAGE-005 — the game's word for experience points (`sStatsXP`).
        let xp_word = world.try_resource::<byroredux_core::ui_labels::UiLabels>().map_or_else(|| "XP".into(), |labels| labels.shared("XP"));
        crate::notifications::push(world, format!("+{xp} {xp_word}"));
    }
    let leveling = world
        .try_resource::<CharacterRuleset>()
        .map(|ruleset| ruleset.leveling);
    let mut reached = Vec::new();
    {
        let Some(mut levels) = world.query_mut::<CharacterLevel>() else {
            return;
        };
        let Some(progress) = levels.get_mut(player) else {
            return;
        };
        progress.xp = progress.xp.saturating_add(xp);
        // `SetInChargen 1`: XP accumulates and the levels wait for the state to end
        // ([`chargen_catch_up_system`] awards them then).
        if let Some(leveling) = leveling.filter(|_| !byroredux_scripting::obscript_more::in_chargen(world)) {
            // #5918 — the bounded roll lives on the model.
            reached = leveling.roll_levels(progress);
        }
    }
    if !reached.is_empty() {
        // MUS-STG-002 — one level-up sting however many levels the award reached; the path
        // `levelup xp <n>` takes too (MUS-RPT-004).
        crate::music::raise_sting(world, crate::music::Sting::LevelUp);
    }
    for level in &reached {
        log::info!("Player reached level {level}");
        crate::notifications::push(world, format!("Level up! You reached level {level}"));
        // M43 — the Story Manager's `LEVL` (Increase Level) event.
        crate::systems::story_events::raise_level_story_event(world, player, u32::from(*level));
    }
    let Some(leveling) = leveling else {
        return;
    };
    if reached.is_empty() {
        return;
    }
    // #5917 — Skill Rate reads only the *base* INT at level-up: temporary INT
    // (apparel, chems) and damage do not change it (`charal-fnv-fo3-ruleset.md`
    // :78). `Base` is the AV's own base plus its set-override layer; the
    // permanent-modifier layer is left out because it also carries equipped
    // gear and cannot be told apart from implant-style bonuses.
    let intelligence = player_intelligence(world, player, byroredux_scripting::condition::ActorValueView::Base);
    let mut granted = (0.0f32, 0u32);
    let mut pool_picks = 0u32;
    for level in reached {
        let Some((points, perk)) = leveling.skill_point_reward(level, intelligence) else {
            // Skyrim's `SkillXp` model has no skill points (#5916): each level
            // grants a perk and one Health / Magicka / Stamina pick instead.
            // Dropping them here lost them for good — the level is saved, so
            // a later spend UI could not recover them.
            granted.1 += u32::from(leveling.grants_perk_at(level));
            pool_picks += u32::from(leveling.pool_pick_gain().is_some());
            continue;
        };
        // Hook 10 is Adjust Gained Skill Points on FO3 / FNV only; FO4's
        // level grants no skill points to adjust.
        if points > 0.0 {
            granted.0 += byroredux_scripting::perk_entry_points::compose_calculation(
                world,
                player,
                byroredux_scripting::perk_entry_points::PerkCalculation::GainedSkillPoints,
                points,
                &[],
            )
            .max(0.0);
        }
        granted.1 += u32::from(perk);
    }
    let Some(mut rewards) = world.query_mut::<LevelUpPoints>() else {
        return;
    };
    if rewards.get(player).is_none() {
        rewards.insert(player, LevelUpPoints::default());
    }
    let rewards = rewards.get_mut(player).expect("present or inserted");
    rewards.grant_skill_points(granted.0);
    rewards.perk_points = rewards.perk_points.saturating_add(granted.1);
    rewards.pool_picks = rewards.pool_picks.saturating_add(pool_picks);
    log::info!(
        "Level-up rewards: +{:.1} skill points, +{} perks, +{} pool picks (unspent {} / {} / {})",
        granted.0,
        granted.1,
        pool_picks,
        rewards.skill_points,
        rewards.perk_points,
        rewards.pool_picks
    );
    // Report what is banked. The Fallout menu reads these same rewards once
    // gameplay can hand over input.
    let (skill_points, perk_points, pool_total) =
        (rewards.skill_points, rewards.perk_points, rewards.pool_picks);
    if granted.0 > 0.0 {
        crate::notifications::push(world, format!("+{:.0} skill points ({skill_points} unspent)", granted.0));
    }
    if granted.1 > 0 {
        crate::notifications::push(world, format!("+{} perk point(s) ({perk_points} unspent)", granted.1));
    }
    if pool_picks > 0 {
        crate::notifications::push(
            world,
            format!("+{pool_picks} Health/Magicka/Stamina pick(s) ({pool_total} unspent)"),
        );
    }
}

/// M47.2 — script `Game.RewardPlayerXP`'s XP modifier (FO4): `fXPModBase +
/// fXPModMult · INT` (Fallout4.esm authors 1.0 / 0.03 — 3% per point, the
/// Fallout wiki's measured Intelligence rule). Installed where both settings
/// are authored.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct XpModifierRules {
    base: f32,
    per_intelligence: f32,
}

impl Resource for XpModifierRules {}

pub(crate) fn install_xp_modifier_rules(
    world: &mut World,
    index: &byroredux_plugin::esm::records::EsmIndex,
) -> bool {
    match (
        index.game_setting_float("fXPModBase"),
        index.game_setting_float("fXPModMult"),
    ) {
        (Some(base), Some(per_intelligence)) => {
            world.insert_resource(XpModifierRules {
                base,
                per_intelligence,
            });
            true
        }
        _ => {
            world.remove_resource::<XpModifierRules>();
            false
        }
    }
}

/// The player's Intelligence in `view`, through the ruleset's composition.
fn player_intelligence(
    world: &World,
    player: EntityId,
    view: byroredux_scripting::condition::ActorValueView,
) -> f32 {
    world
        .try_resource::<byroredux_scripting::ActorValueNames>()
        .and_then(|names| names.resolve("Intelligence"))
        .map_or(0.0, |intelligence| {
            byroredux_scripting::condition::actor_value_view(world, player, intelligence, view)
        })
}

/// M47.2 — script `Game.RewardPlayerXP` grants (`PendingPlayerXp`): a
/// non-direct grant takes the XP modifier and the player's perks' experience
/// entries ([`modified_experience`]), then the shared level roll. A
/// Fallout 4 chemistry or cooking craft queues its experience the same way
/// (`crafting::transaction::award_experience`, #7761).
pub(crate) fn scripted_experience_system(world: &World, _dt: f32) {
    let grants = world
        .try_resource_mut::<byroredux_scripting::story_manager::PendingPlayerXp>()
        .map(|mut pending| std::mem::take(&mut pending.0))
        .unwrap_or_default();
    if grants.is_empty() {
        return;
    }
    let Some(player) = crate::systems::PlayerEntity::get(world)
    else {
        return;
    };
    let modifier = world.try_resource::<XpModifierRules>().map(|rules| *rules);
    for (amount, direct) in grants {
        // `abDirect` "will bypass any XP modifiers applied to the player" (FO4 CK *RewardPlayerXP*): neither the
        // Intelligence factor nor the perks' experience entries touch it.
        let xp = if direct { amount } else { modified_experience(world, player, amount, modifier) };
        log::info!("Script experience: +{xp} XP");
        grant_experience(world, player, xp);
    }
}

/// What a non-direct experience grant is worth to `player`: `amount` scaled by the Intelligence factor where the
/// load order authors one ([`XpModifierRules`]), composed through the perks' experience entries
/// ([`PerkCalculation::ExperienceGain`]: FO3 / FNV *Adjust Experience Points*, FO4 *Mod Exp*), then rounded once.
///
/// The order of the factor against the perk entries and the single rounding are not sourced: every vanilla entry
/// multiplies (`Fallout4.esm`: 40 *Multiply Value* entries on *Mod Exp*), so the two commute and only the rounding
/// is a choice. A world with no perk table, or a dialect with no hook, composes to the scaled amount unchanged.
fn modified_experience(world: &World, player: EntityId, amount: u32, modifier: Option<XpModifierRules>) -> u32 {
    let scaled = match modifier {
        Some(rules) => {
            amount as f32
                * (rules.base
                    + rules.per_intelligence
                        * player_intelligence(world, player, byroredux_scripting::condition::ActorValueView::Current))
        }
        None => amount as f32,
    };
    byroredux_scripting::perk_entry_points::compose_calculation(
        world,
        player,
        byroredux_scripting::perk_entry_points::PerkCalculation::ExperienceGain,
        scaled,
        &[],
    )
    .round()
    .max(0.0) as u32
}

/// M47.2 — script `Game.AdvanceSkill` calls (`PendingSkillAdvances`): the
/// usage XP banks against the player's skill, and each skill rank it reaches
/// feeds character XP (`LevelingModel::xp_from_skill_rank`) through the shared
/// level roll. Skyrim's skill-XP model only: another ruleset's player has no
/// skill-use leveling, so the call changes nothing there.
pub(crate) fn scripted_skill_system(world: &World, _dt: f32) {
    let advances = world
        .try_resource_mut::<byroredux_scripting::PendingSkillAdvances>()
        .map(|mut pending| std::mem::take(&mut pending.0))
        .unwrap_or_default();
    if advances.is_empty() {
        return;
    }
    let Some(player) = crate::systems::PlayerEntity::get(world)
    else {
        return;
    };
    let leveling = world
        .try_resource::<CharacterRuleset>()
        .map(|ruleset| ruleset.leveling);
    for (skill, magnitude) in advances {
        let reached = byroredux_scripting::advance_skill(world, player, &skill, magnitude);
        for level in reached {
            log::info!("Script skill advance: {skill} reached {level}");
            if let Some(xp) = leveling.and_then(|leveling| leveling.xp_from_skill_rank(level)) {
                grant_experience(world, player, xp.round().max(0.0) as u32);
            }
        }
    }
}

/// Oblivion skill-use leveling (OSL-XP-007): the one system that drains `PendingSkillUse`, the skill uses
/// the combat, magic, movement and detection systems queued, into the experience entry point for the
/// player. A ruleset that does not level by skill use drops them unapplied.
pub(crate) fn skill_use_system(world: &World, _dt: f32) {
    byroredux_scripting::oblivion_skill_use::skill_use_system(world, crate::systems::PlayerEntity::get(world));
}