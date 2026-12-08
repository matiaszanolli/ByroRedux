//! Quest lifecycle, objective, target, and alias diagnostics.
//!
//! Read-only commands never force a derived alias refresh: `quest.aliases`
//! reports `refresh=pending` when the scheduled resolver has not run yet.
//! Mutating commands deliberately route through the same canonical fragment
//! effect path as Papyrus and refresh aliases afterward.

use super::shared::*;

use std::collections::BTreeSet;

use byroredux_plugin::esm::records::{AliasFillType, QuestObjective};
use byroredux_scripting::quest_stages::{
    QuestDefinitionRegistry, QuestObjectiveState, QuestStageData, QuestStageState,
};
use byroredux_scripting::translate::compose::QuestRef;
use byroredux_scripting::translate::effects::Effect;
use byroredux_scripting::{
    apply_effects, quest_alias_diagnostics, refresh_scene_actor_bindings,
    resolve_quest_objective_targets, resolve_quest_targets, DeferredFragmentEffects,
    QuestAliasDiagnostic, QuestAliasResolutionState, QuestFormId, QuestStatus, SceneActorBindings,
    SceneAliasCandidate, ScenePackagePlayback, ScenePlayer, SceneRegistry,
};

#[derive(Default)]
struct QuestStaticSummary {
    defined: bool,
    editor_id: String,
    full_name: String,
    flags: u16,
    start_up_stage: Option<u16>,
    shut_down_stage: Option<u16>,
    stages: Vec<u16>,
    objectives: Vec<QuestObjective>,
    target_count: usize,
}

fn parse_quest_arg(args: &str, usage: &str) -> Result<QuestFormId, CommandOutput> {
    let mut tokens = args.split_whitespace();
    let Some(raw) = tokens.next() else {
        return Err(CommandOutput::error(format!("usage: {usage}")));
    };
    if tokens.next().is_some() {
        return Err(CommandOutput::error(format!("usage: {usage}")));
    }
    parse_console_form_id(raw)
        .map(QuestFormId)
        .ok_or_else(|| CommandOutput::error(format!("bad quest FormID `{raw}`")))
}

fn static_summary(world: &World, quest: QuestFormId) -> QuestStaticSummary {
    let Some(definitions) = world.try_resource::<QuestDefinitionRegistry>() else {
        return QuestStaticSummary::default();
    };
    if !definitions.contains(quest) {
        return QuestStaticSummary::default();
    }
    QuestStaticSummary {
        defined: true,
        editor_id: definitions.editor_id(quest).unwrap_or_default().to_string(),
        full_name: definitions.full_name(quest).unwrap_or_default().to_string(),
        flags: definitions.flags(quest).unwrap_or_default(),
        start_up_stage: definitions.start_up_stage(quest),
        shut_down_stage: definitions.shut_down_stage(quest),
        stages: definitions.stages(quest).to_vec(),
        objectives: definitions
            .objectives(quest)
            .iter()
            .filter_map(|&index| definitions.objective(quest, index).cloned())
            .collect(),
        target_count: definitions.targets(quest).len(),
    }
}

fn status_name(state: Option<&QuestStageData>) -> &'static str {
    match state.map(|state| state.status) {
        None => "not-started",
        Some(QuestStatus::Running) => "running",
        Some(QuestStatus::Stopped) => "stopped",
        Some(QuestStatus::Completed) => "completed",
        Some(QuestStatus::Failed) => "failed",
    }
}

fn format_stage(stage: Option<u16>) -> String {
    stage.map_or_else(|| "none".to_string(), |stage| stage.to_string())
}

fn one_line_text(text: &str, max_chars: usize) -> String {
    let flattened = text.replace(['\r', '\n'], " ");
    let mut chars = flattened.chars();
    let mut out: String = chars.by_ref().take(max_chars).collect();
    if chars.next().is_some() {
        out.push('…');
    }
    out
}

fn fill_type_name(fill: Option<&AliasFillType>) -> String {
    match fill {
        None => "find-matching".to_string(),
        Some(AliasFillType::ForcedReference(reference)) => {
            format!("forced-reference(0x{reference:08X})")
        }
        Some(AliasFillType::ForcedLocation(location)) => {
            format!("forced-location(0x{location:08X})")
        }
        Some(AliasFillType::UniqueActor(base)) => format!("unique-actor(0x{base:08X})"),
        Some(AliasFillType::CreatedObject {
            base,
            target_alias,
            create_mode,
            level,
        }) => format!(
            "created-object(base=0x{base:08X}, target={target_alias}, mode={create_mode}, level={level})"
        ),
        Some(AliasFillType::ExternalAlias { quest, alias_id }) => {
            format!("external(0x{quest:08X}:{alias_id})")
        }
        Some(AliasFillType::LocationAliasReference {
            alias_id,
            keyword,
            ref_type,
        }) => format!(
            "location-ref(alias={alias_id}, keyword={}, type={})",
            keyword.map_or_else(|| "none".to_string(), |id| format!("0x{id:08X}")),
            ref_type.map_or_else(|| "none".to_string(), |id| format!("0x{id:08X}")),
        ),
        Some(AliasFillType::NearAlias { alias_id, relation }) => {
            format!("near-alias(alias={alias_id}, relation={relation})")
        }
        Some(AliasFillType::FromEvent { event_type, data }) => {
            let event = String::from_utf8_lossy(event_type);
            format!("from-event({event}, data={data})")
        }
    }
}

fn alias_state(world: &World, diagnostic: &QuestAliasDiagnostic) -> String {
    match &diagnostic.state {
        QuestAliasResolutionState::Bound(entity) => {
            if let Some(candidate) = world.get::<SceneAliasCandidate>(*entity) {
                format!(
                    "bound entity={entity} ref=0x{:08X} base=0x{:08X}",
                    candidate.reference_form_id, candidate.base_form_id
                )
            } else {
                format!("bound entity={entity}")
            }
        }
        QuestAliasResolutionState::BoundLocation(location) => {
            format!("bound location=0x{location:08X}")
        }
        QuestAliasResolutionState::QuestNotRunning => {
            "unbound reason=quest-not-running".to_string()
        }
        QuestAliasResolutionState::LocationUnfilled => {
            "unbound reason=location-unfilled".to_string()
        }
        QuestAliasResolutionState::ReferenceCollectionRuntimeUnavailable => {
            "unbound reason=reference-collection-runtime-unavailable".to_string()
        }
        QuestAliasResolutionState::CreatedObjectRuntimeUnavailable => {
            "unbound reason=created-object-runtime-unavailable".to_string()
        }
        QuestAliasResolutionState::CreatedReferenceNotSpawned(form_id) => {
            format!("unbound reason=created-reference-not-spawned ref=0x{form_id:08X}")
        }
        QuestAliasResolutionState::StoryManagerEventUnavailable => {
            "unbound reason=story-manager-event-unavailable".to_string()
        }
        QuestAliasResolutionState::ExternalSourceUnbound { quest, alias_id } => format!(
            "unbound reason=external-source-unbound source=0x{:08X}:{alias_id}",
            quest.0
        ),
        QuestAliasResolutionState::DependencyAliasUnbound(alias_id) => {
            format!("unbound reason=dependency-alias-unbound alias={alias_id}")
        }
        QuestAliasResolutionState::ForceIntoSourcesUnbound(sources) => format!(
            "unbound reason=force-into-sources-unbound sources={}",
            sources
                .iter()
                .map(i32::to_string)
                .collect::<Vec<_>>()
                .join(",")
        ),
        QuestAliasResolutionState::NoEligibleLoadedCandidate => {
            "unbound reason=no-eligible-loaded-candidate".to_string()
        }
        QuestAliasResolutionState::NoFillMechanism => {
            "unbound reason=no-fill-mechanism".to_string()
        }
    }
}

/// An ObScript quest's script variables, `name=value` in local-index order;
/// `None` when the quest runs no ObScript.
fn obscript_quest_variables(world: &World, quest: u32) -> Option<String> {
    use byroredux_scripting::obscript_quests::{ObScriptQuestLocals, QuestScriptTable};
    let table = world.try_resource::<QuestScriptTable>()?;
    let script = table.scripts.get(&quest)?.script.clone();
    drop(table);
    let locals = world.try_resource::<ObScriptQuestLocals>();
    let mut variables: Vec<_> = script.locals.iter().collect();
    variables.sort_by_key(|variable| variable.index);
    Some(
        variables
            .iter()
            .map(|variable| {
                let value = locals.as_ref().map_or(0.0, |locals| locals.get(quest, variable.index as u16));
                format!("{}={value}", variable.name)
            })
            .collect::<Vec<_>>()
            .join(" "),
    )
}

fn quest_is_known(world: &World, quest: QuestFormId) -> bool {
    world
        .try_resource::<QuestDefinitionRegistry>()
        .is_some_and(|definitions| definitions.contains(quest))
}

fn apply_control_effect(
    world: &World,
    quest: QuestFormId,
    effect: Effect,
) -> Result<usize, CommandOutput> {
    if !quest_is_known(world, quest) {
        return Err(CommandOutput::error(format!(
            "unknown quest 0x{:08X}",
            quest.0
        )));
    }
    if world.try_resource::<QuestStageState>().is_none()
        || world.try_resource::<QuestObjectiveState>().is_none()
    {
        return Err(CommandOutput::error("quest runtime resources unavailable"));
    }
    let mut deferred = DeferredFragmentEffects::new(world);
    let advances = {
        let (mut stages, mut objectives) =
            world.resource_2_mut::<QuestStageState, QuestObjectiveState>();
        apply_effects(
            &[effect],
            quest,
            None,
            world,
            &mut stages,
            &mut objectives,
            &mut deferred,
        )
    };
    deferred.apply(world);
    // A control command is an explicit mutation, so make the corresponding
    // derived alias lifetime visible immediately to the next debug request.
    refresh_scene_actor_bindings(world);
    Ok(advances.len())
}

/// M47.3 — ObScript quest-script observability: the recent side-effect ring
/// (SetStage/Start/StopQuest/Message from compiled legacy scripts) plus
/// per-quest execution counters, so a live session can prove a quest's
/// bytecode is actually driving state. Optional FormID filter.
pub(crate) struct QuestEffectsCommand;

impl ConsoleCommand for QuestEffectsCommand {
    fn name(&self) -> &str {
        "quest.effects"
    }

    fn description(&self) -> &str {
        "Show recent ObScript quest-script effects + tick counters (usage: quest.effects [formid])"
    }

    fn execute(&self, world: &World, args: &str) -> CommandOutput {
        let filter = if args.trim().is_empty() {
            None
        } else {
            match parse_console_form_id(args.trim()) {
                Some(form) => Some(QuestFormId(form)),
                None => {
                    return CommandOutput::error(format!("bad quest FormID `{}`", args.trim()))
                }
            }
        };
        let Some(effects) = world.try_resource::<byroredux_scripting::obscript_quests::ObScriptEffectLog>()
        else {
            return CommandOutput::line("no ObScript quest scripts installed");
        };
        let timers = world.try_resource::<byroredux_scripting::obscript_quests::ObScriptQuestTimers>();
        let mut lines = Vec::new();
        let entries: Vec<_> = effects
            .entries
            .iter()
            .filter(|(quest, _)| filter.is_none_or(|f| quest == &format!("{:08X}", f.0)))
            .collect();
        lines.push(format!("ObScript effects ({} recent):", entries.len()));
        for (quest, effect) in entries.iter().rev().take(24).rev() {
            lines.push(format!("  {quest}: {effect}"));
        }
        if let Some(timers) = timers {
            let mut runs: Vec<_> = timers
                .runs
                .iter()
                .filter(|(quest, _)| {
                    filter.is_none_or(|f| format!("{:08X}", f.0) == format!("{:08X}", *quest))
                })
                .collect();
            runs.sort_unstable_by_key(|(quest, _)| *quest);
            lines.push(format!("script ticks: {} quest(s)", runs.len()));
            for (quest, count) in runs.iter().take(20) {
                let unknown: u32 = timers
                    .unknown_commands
                    .get(quest)
                    .map(|m| m.values().sum())
                    .unwrap_or(0);
                lines.push(format!("  {quest:08X}: {count} GameMode runs, {unknown} unknown-command hits"));
            }
        }
        if entries.is_empty() {
            lines.push("  (no script effects recorded yet — start a scripted quest)".into());
        }
        CommandOutput { lines }
    }
}

/// `obscript.objects [limit]` — the placed references running a legacy ObScript object script:
/// the reference, the script, the blocks it can run, how many times they have run and how many
/// commands the host declined for that reference. The object-script counterpart of
/// `quest.effects`, so a live session can see the `SCRI` scripts driving state.
pub(crate) struct ObScriptObjectsCommand;

impl ConsoleCommand for ObScriptObjectsCommand {
    fn name(&self) -> &str {
        "obscript.objects"
    }

    fn description(&self) -> &str {
        "List placed references running ObScript object scripts, with block runs and declined commands (usage: obscript.objects [limit])"
    }

    fn execute(&self, world: &World, args: &str) -> CommandOutput {
        use byroredux_scripting::obscript_objects::{ObScriptInstance, ObScriptObjectTable};
        let limit: usize = args.trim().parse().unwrap_or(40);
        let Some(table) = world.try_resource::<ObScriptObjectTable>() else {
            return CommandOutput::line("no ObScript object scripts installed");
        };
        let timers = world.try_resource::<byroredux_scripting::obscript_quests::ObScriptQuestTimers>();
        let Some(instances) = world.query::<ObScriptInstance>() else {
            return CommandOutput::line("no placed reference runs an object script");
        };
        let mut rows: Vec<(u32, u32, u32, String, String, u32, String)> = Vec::new();
        for (entity, instance) in instances.iter() {
            let Some(object) = table.scripts.get(&instance.script) else { continue };
            let form = byroredux_scripting::condition::entity_global_form_id(world, entity).unwrap_or(0);
            let blocks = object.blocks.iter().map(|b| format!("{:#x}", b.block_type)).collect::<Vec<_>>().join(",");
            let runs = table.runs.get(&form).copied().unwrap_or(0);
            let declined_by = timers.as_ref().and_then(|t| t.unknown_commands.get(&form));
            let declined: u32 = declined_by.map_or(0, |m| m.values().sum());
            let mut ids: Vec<String> = declined_by.map_or_else(Vec::new, |m| m.iter().map(|(cmd, n)| format!("{cmd:#06x}x{n}")).collect());
            ids.sort();
            let declined_ids = if ids.is_empty() { String::new() } else { format!(" [{}]", ids.join(" ")) };
            let volume = world
                .get::<byroredux_scripting::trigger::TriggerVolume>(entity)
                .map(|v| format!(" volume half={:.0},{:.0},{:.0} inside={:?}", v.half_extents.x, v.half_extents.y, v.half_extents.z, v.occupant_inside))
                .unwrap_or_default();
            rows.push((entity, form, instance.script, format!("{}{volume}", object.record.editor_id), blocks, runs, format!("{declined} declined command(s){declined_ids}")));
        }
        rows.sort_unstable_by_key(|row| (std::cmp::Reverse(row.5), row.1));
        let mut lines = vec![format!("{} placed reference(s) run an object script:", rows.len())];
        for (entity, form, script, name, blocks, runs, declined) in rows.into_iter().take(limit) {
            lines.push(format!(
                "  entity {entity} ref {form:08X} script {script:08X} {name} blocks [{blocks}]: {runs} run(s), {declined}"
            ));
        }
        CommandOutput { lines }
    }
}

pub(crate) struct QuestShowCommand;

impl ConsoleCommand for QuestShowCommand {
    fn name(&self) -> &str {
        "quest.show"
    }

    fn description(&self) -> &str {
        "Show quest definition, lifecycle, stages, objectives, targets, and alias summary"
    }

    fn execute(&self, world: &World, args: &str) -> CommandOutput {
        let quest = match parse_quest_arg(args, "quest.show <formid>") {
            Ok(quest) => quest,
            Err(error) => return error,
        };
        let static_data = static_summary(world, quest);
        let state = world
            .try_resource::<QuestStageState>()
            .and_then(|stages| stages.state(quest).cloned());
        if !static_data.defined && state.is_none() {
            return CommandOutput::error(format!("unknown quest 0x{:08X}", quest.0));
        }

        let label = match (
            static_data.editor_id.as_str(),
            static_data.full_name.as_str(),
        ) {
            ("", "") => String::new(),
            (editor_id, "") => format!(" ({editor_id})"),
            ("", full_name) => format!(" ({})", one_line_text(full_name, 80)),
            (editor_id, full_name) => {
                format!(" ({editor_id} — {})", one_line_text(full_name, 80))
            }
        };
        let mut lines = vec![format!("Quest 0x{:08X}{label}", quest.0)];
        lines.push(format!("  defined: {}", static_data.defined));
        lines.push(format!("  state: {}", status_name(state.as_ref())));
        lines.push(format!(
            "  active: {}",
            state.as_ref().is_some_and(|state| state.active)
        ));
        lines.push(format!(
            "  current-stage: {}",
            state.as_ref().map_or(0, |state| state.current_stage)
        ));
        let mut done_stages: Vec<u16> = state
            .as_ref()
            .map(|state| state.stages_done.iter().copied().collect())
            .unwrap_or_default();
        done_stages.sort_unstable();
        lines.push(format!(
            "  done-stages: {}",
            if done_stages.is_empty() {
                "none".to_string()
            } else {
                done_stages
                    .iter()
                    .map(u16::to_string)
                    .collect::<Vec<_>>()
                    .join(",")
            }
        ));
        if static_data.defined {
            lines.push(format!("  flags: 0x{:04X}", static_data.flags));
            lines.push(format!(
                "  startup/shutdown: {}/{}",
                format_stage(static_data.start_up_stage),
                format_stage(static_data.shut_down_stage)
            ));
            lines.push(format!(
                "  authored-stages: {}",
                static_data
                    .stages
                    .iter()
                    .map(u16::to_string)
                    .collect::<Vec<_>>()
                    .join(",")
            ));
        }

        let touched_objectives: Vec<(i32, _)> = world
            .try_resource::<QuestObjectiveState>()
            .map(|objectives| objectives.iter_quest(quest).collect())
            .unwrap_or_default();
        let mut objective_indices: BTreeSet<i32> = static_data
            .objectives
            .iter()
            .map(|objective| objective.index)
            .collect();
        objective_indices.extend(touched_objectives.iter().map(|(index, _)| *index));
        lines.push(format!("  objectives: {}", objective_indices.len()));
        for index in objective_indices {
            let status = world
                .try_resource::<QuestObjectiveState>()
                .map(|objectives| objectives.get(quest, index))
                .unwrap_or_default();
            let authored = static_data
                .objectives
                .iter()
                .find(|objective| objective.index == index);
            let (resolved, total, text) = authored.map_or((0, 0, ""), |objective| {
                (
                    resolve_quest_objective_targets(world, quest, index).len(),
                    objective.targets.len(),
                    objective.text.as_str(),
                )
            });
            lines.push(format!(
                "    {index}: displayed={} completed={} failed={} targets={resolved}/{total} text=\"{}\"",
                status.displayed,
                status.completed,
                status.failed,
                one_line_text(text, 80)
            ));
        }
        lines.push(format!(
            "  record-targets: {}/{}",
            resolve_quest_targets(world, quest).len(),
            static_data.target_count
        ));

        match quest_alias_diagnostics(world, quest) {
            Some(diagnostics) => {
                let bound = diagnostics
                    .iter()
                    .filter(|diagnostic| {
                        matches!(diagnostic.state, QuestAliasResolutionState::Bound(_))
                    })
                    .count();
                let refresh =
                    world
                        .try_resource::<SceneActorBindings>()
                        .map_or("unavailable", |bindings| {
                            if bindings.is_dirty() {
                                "pending"
                            } else {
                                "current"
                            }
                        });
                lines.push(format!(
                    "  aliases: {bound}/{} bound (refresh={refresh})",
                    diagnostics.len()
                ));
            }
            None => lines.push("  aliases: not-installed".to_string()),
        }
        // ObScript quests (Oblivion / FO3 / FNV): the script's variables by
        // name, so a stalled timer or flag chain can be read off the console.
        if let Some(variables) = obscript_quest_variables(world, quest.0) {
            lines.push(format!("  script-vars: {variables}"));
        }
        CommandOutput::lines(lines)
    }
}

pub(crate) struct QuestAliasesCommand;

impl ConsoleCommand for QuestAliasesCommand {
    fn name(&self) -> &str {
        "quest.aliases"
    }

    fn description(&self) -> &str {
        "Show authored quest aliases, live bindings, injections, and unbound reasons"
    }

    fn execute(&self, world: &World, args: &str) -> CommandOutput {
        let quest = match parse_quest_arg(args, "quest.aliases <formid>") {
            Ok(quest) => quest,
            Err(error) => return error,
        };
        let Some(diagnostics) = quest_alias_diagnostics(world, quest) else {
            return CommandOutput::error(format!(
                "quest 0x{:08X} has no installed alias definition",
                quest.0
            ));
        };
        let bound = diagnostics
            .iter()
            .filter(|diagnostic| matches!(diagnostic.state, QuestAliasResolutionState::Bound(_)))
            .count();
        let refresh =
            world
                .try_resource::<SceneActorBindings>()
                .map_or("unavailable", |bindings| {
                    if bindings.is_dirty() {
                        "pending"
                    } else {
                        "current"
                    }
                });
        let mut lines = vec![format!(
            "Quest aliases 0x{:08X}: {bound}/{} bound refresh={refresh}",
            quest.0,
            diagnostics.len()
        )];
        for diagnostic in diagnostics {
            let alias = &diagnostic.alias;
            lines.push(format!(
                "  {} '{}' kind={} fill={} flags=0x{:08X} {} injections=factions:{} packages:{} spells:{} keywords:{} inventory:{}",
                alias.alias_id,
                one_line_text(&alias.name, 48),
                if alias.is_collection {
                    "collection"
                } else if alias.is_location {
                    "location"
                } else {
                    "reference"
                },
                fill_type_name(alias.fill_type.as_ref()),
                alias.flags.0,
                alias_state(world, &diagnostic),
                alias.injected.factions.len(),
                alias.injected.packages.len(),
                alias.injected.spells.len(),
                alias.injected.keywords.len(),
                alias.injected.inventory.len(),
            ));
        }
        CommandOutput::lines(lines)
    }
}

pub(crate) struct SceneShowCommand;

impl ConsoleCommand for SceneShowCommand {
    fn name(&self) -> &str {
        "scene.show"
    }

    fn description(&self) -> &str {
        "Show a SCEN definition and its live playback/package state"
    }

    fn execute(&self, world: &World, args: &str) -> CommandOutput {
        let mut tokens = args.split_whitespace();
        let Some(raw) = tokens.next() else {
            return CommandOutput::error("usage: scene.show <formid>");
        };
        if tokens.next().is_some() {
            return CommandOutput::error("usage: scene.show <formid>");
        }
        let Some(form_id) = parse_console_form_id(raw) else {
            return CommandOutput::error(format!("bad scene FormID `{raw}`"));
        };
        // #3650 — snapshot the definition (an `Arc` bump, not a deep copy)
        // and the entity id, then DROP the `SceneRegistry` guard before
        // touching `ScenePlayer`. Holding it across that read recorded
        // `SceneRegistry -> ScenePlayer`, the reverse of the direction
        // `actor_quest_trigger_is_in_sequence` establishes on every frame a
        // trigger volume is entered (`QuestAdvanceOnActivate -> ScenePlayer
        // -> SceneRegistry`, `crates/scripting/src/trigger.rs`). With no
        // overlap this command now records no edge for the pair at all,
        // leaving the trigger scan as the single recorded direction.
        let (definition, entity) = {
            let Some(registry) = world.try_resource::<SceneRegistry>() else {
                return CommandOutput::error("scene runtime unavailable");
            };
            let Some(definition) = registry.definition_arc(form_id) else {
                return CommandOutput::error(format!("unknown scene 0x{form_id:08X}"));
            };
            let Some(entity) = registry.scene_entity(form_id) else {
                return CommandOutput::error(format!(
                    "scene 0x{form_id:08X} has no playback entity"
                ));
            };
            (definition, entity)
        };
        let Some(player) = world.get::<ScenePlayer>(entity) else {
            return CommandOutput::error(format!(
                "scene 0x{form_id:08X} entity {entity} has no ScenePlayer"
            ));
        };

        let mut lines = vec![format!(
            "Scene 0x{form_id:08X} '{}' entity={entity}",
            one_line_text(&definition.editor_id, 80)
        )];
        lines.push(format!(
            "  quest: {} flags=0x{:08X} phases={} actors={} actions={}",
            definition
                .quest_form_id
                .map_or_else(|| "none".to_string(), |quest| format!("0x{quest:08X}")),
            definition.flags,
            definition.phases.len(),
            definition.actors.len(),
            definition.actions.len(),
        ));
        lines.push(format!(
            "  playback: {:?} phase={} active-actions={} completed-actions={}",
            player.state,
            player.current_phase,
            player.active_actions.len(),
            player.completed_actions.len(),
        ));
        if let Some(phase) = definition.phases.get(player.current_phase as usize) {
            lines.push(format!(
                "  current-phase: '{}' start-conditions={} completion-conditions={}",
                one_line_text(&phase.name, 80),
                phase.start_conditions.len(),
                phase.completion_conditions.len(),
            ));
            for condition in &phase.start_conditions {
                lines.push(format!("    start-ctda: {condition:?}"));
            }
            for condition in &phase.completion_conditions {
                lines.push(format!("    completion-ctda: {condition:?}"));
            }
        }
        if let (Some(quest), Some(bindings)) = (
            definition.quest_form_id.map(QuestFormId),
            world.try_resource::<SceneActorBindings>(),
        ) {
            lines.push("  actors:".to_string());
            for actor in &definition.actors {
                lines.push(format!(
                    "    alias {} entity={} flags=0x{:08X} behavior=0x{:08X}",
                    actor.actor_id,
                    bindings
                        .resolve(quest, actor.actor_id as i32)
                        .map_or_else(|| "unbound".to_string(), |entity| entity.to_string()),
                    actor.flags,
                    actor.behavior_flags,
                ));
            }
        }
        lines.push("  authored-current-actions:".to_string());
        for action in definition.actions.iter().filter(|action| {
            action.start_phase <= player.current_phase && action.end_phase >= player.current_phase
        }) {
            lines.push(format!(
                "    action {} type={:?} actor-alias={} range={}..={} topic={} packages={}",
                action.index,
                action.action_type,
                action.actor_id,
                action.start_phase,
                action.end_phase,
                action
                    .topic_form_id
                    .map_or_else(|| "none".to_string(), |topic| format!("0x{topic:08X}")),
                action
                    .packages
                    .iter()
                    .map(|package| format!("0x{package:08X}"))
                    .collect::<Vec<_>>()
                    .join(","),
            ));
        }
        for action in &player.active_actions {
            lines.push(format!(
                "    action {} type={:?} end-phase={} remaining={:?} completed={}",
                action.action_index,
                action.action_type,
                action.end_phase,
                action.remaining_seconds,
                action.completed,
            ));
        }
        let packages = world
            .get::<ScenePackagePlayback>(entity)
            .map(|playback| playback.active_actions.clone())
            .unwrap_or_default();
        lines.push(format!("  package-actions: {}", packages.len()));
        for action in &packages {
            lines.push(format!(
                "    action {} actor={} package=0x{:08X} template=0x{:08X} command={:?}",
                action.action_index,
                action.actor,
                action.package_form_id,
                action.template_form_id,
                action.command,
            ));
        }
        CommandOutput::lines(lines)
    }
}

pub(crate) struct QuestStartCommand;

impl ConsoleCommand for QuestStartCommand {
    fn name(&self) -> &str {
        "quest.start"
    }

    fn description(&self) -> &str {
        "Start or resume an installed quest through its authored startup stage"
    }

    fn execute(&self, world: &World, args: &str) -> CommandOutput {
        let quest = match parse_quest_arg(args, "quest.start <formid>") {
            Ok(quest) => quest,
            Err(error) => return error,
        };
        let before = world
            .try_resource::<QuestStageState>()
            .and_then(|stages| stages.state(quest).cloned());
        if let Err(error) = apply_control_effect(
            world,
            quest,
            Effect::StartQuest {
                quest: QuestRef::SelfRef,
            },
        ) {
            return error;
        }
        let after = world.resource::<QuestStageState>().state(quest).cloned();
        let result = match (before.as_ref().map(|state| state.status), after.as_ref()) {
            (None, Some(state)) if state.status == QuestStatus::Running => "started",
            (Some(QuestStatus::Stopped), Some(state)) if state.status == QuestStatus::Running => {
                "resumed"
            }
            _ => "unchanged",
        };
        CommandOutput::line(format!(
            "Quest 0x{:08X} result: {result} state={} stage={}",
            quest.0,
            status_name(after.as_ref()),
            after.as_ref().map_or(0, |state| state.current_stage)
        ))
    }
}

pub(crate) struct QuestStopCommand;

impl ConsoleCommand for QuestStopCommand {
    fn name(&self) -> &str {
        "quest.stop"
    }

    fn description(&self) -> &str {
        "Stop a running quest through its authored shutdown stage"
    }

    fn execute(&self, world: &World, args: &str) -> CommandOutput {
        let quest = match parse_quest_arg(args, "quest.stop <formid>") {
            Ok(quest) => quest,
            Err(error) => return error,
        };
        let before = world
            .try_resource::<QuestStageState>()
            .and_then(|stages| stages.state(quest).cloned());
        if let Err(error) = apply_control_effect(
            world,
            quest,
            Effect::StopQuest {
                quest: QuestRef::SelfRef,
            },
        ) {
            return error;
        }
        let after = world.resource::<QuestStageState>().state(quest).cloned();
        let changed =
            before.as_ref().map(|state| state.status) != after.as_ref().map(|state| state.status);
        CommandOutput::line(format!(
            "Quest 0x{:08X} result: {} state={} stage={}",
            quest.0,
            if changed { "stopped" } else { "unchanged" },
            status_name(after.as_ref()),
            after.as_ref().map_or(0, |state| state.current_stage)
        ))
    }
}

/// `quest.reset <formid>` — Papyrus `Quest.Reset()` / ObScript `ResetQuest`: the quest's stages
/// and objectives go back to never started, so a following `quest.start` runs its startup stage
/// again (M48 #6667: MQ101's stage 0 reads `MQQuickstart` only then).
pub(crate) struct QuestResetCommand;

impl ConsoleCommand for QuestResetCommand {
    fn name(&self) -> &str {
        "quest.reset"
    }

    fn description(&self) -> &str {
        "Reset an installed quest to never started, as Quest.Reset() does"
    }

    fn execute(&self, world: &World, args: &str) -> CommandOutput {
        let quest = match parse_quest_arg(args, "quest.reset <formid>") {
            Ok(quest) => quest,
            Err(error) => return error,
        };
        let before = world
            .try_resource::<QuestStageState>()
            .and_then(|stages| stages.state(quest).cloned());
        if let Err(error) = apply_control_effect(world, quest, Effect::ResetQuest { quest: QuestRef::SelfRef }) {
            return error;
        }
        CommandOutput::line(format!(
            "Quest 0x{:08X} result: {} state=not-started previous={}",
            quest.0,
            if before.is_some() { "reset" } else { "unchanged" },
            status_name(before.as_ref())
        ))
    }
}

pub(crate) struct QuestSetStageCommand;

impl ConsoleCommand for QuestSetStageCommand {
    fn name(&self) -> &str {
        "quest.setstage"
    }

    fn description(&self) -> &str {
        "Set an installed quest stage through the canonical fragment-effect path"
    }

    fn execute(&self, world: &World, args: &str) -> CommandOutput {
        let mut tokens = args.split_whitespace();
        let (Some(raw_quest), Some(raw_stage)) = (tokens.next(), tokens.next()) else {
            return CommandOutput::error("usage: quest.setstage <formid> <stage>");
        };
        if tokens.next().is_some() {
            return CommandOutput::error("usage: quest.setstage <formid> <stage>");
        }
        let Some(quest) = parse_console_form_id(raw_quest).map(QuestFormId) else {
            return CommandOutput::error(format!("bad quest FormID `{raw_quest}`"));
        };
        let Some(stage) = parse_console_u32(raw_stage).and_then(|stage| u16::try_from(stage).ok())
        else {
            return CommandOutput::error(format!("bad quest stage `{raw_stage}`"));
        };
        let before = world
            .try_resource::<QuestStageState>()
            .and_then(|stages| stages.state(quest).cloned());
        let advances = match apply_control_effect(
            world,
            quest,
            Effect::SetStage {
                quest: QuestRef::SelfRef,
                stage,
            },
        ) {
            Ok(advances) => advances,
            Err(error) => return error,
        };
        let after = world.resource::<QuestStageState>().state(quest).cloned();
        let result = if advances == 0 { "unchanged" } else { "set" };
        CommandOutput::line(format!(
            "Quest 0x{:08X} result: {result} stage={} previous={} state={}",
            quest.0,
            after.as_ref().map_or(0, |state| state.current_stage),
            before.as_ref().map_or(0, |state| state.current_stage),
            status_name(after.as_ref())
        ))
    }
}

/// `terminal.select <reference formid> <menu item id>` — pick a menu item on a
/// terminal reference, running the item's `Fragment_Terminal_NN` (M47.2). The
/// engine has no terminal screen, so this is the selection source until one
/// exists.
pub(crate) struct TerminalSelectCommand;

impl ConsoleCommand for TerminalSelectCommand {
    fn name(&self) -> &str {
        "terminal.select"
    }

    fn description(&self) -> &str {
        "Pick a terminal menu item by reference and item id, running its fragment"
    }

    fn execute(&self, world: &World, args: &str) -> CommandOutput {
        const USAGE: &str = "usage: terminal.select <terminal reference formid> <menu item id>";
        let mut tokens = args.split_whitespace();
        let (Some(raw_reference), Some(raw_item)) = (tokens.next(), tokens.next()) else {
            return CommandOutput::error(USAGE);
        };
        if tokens.next().is_some() {
            return CommandOutput::error(USAGE);
        }
        let Some(reference) = parse_console_form_id(raw_reference) else {
            return CommandOutput::error(format!("bad reference FormID `{raw_reference}`"));
        };
        let Some(item) = parse_console_u32(raw_item) else {
            return CommandOutput::error(format!("bad menu item id `{raw_item}`"));
        };
        let Some(entity) = byroredux_scripting::condition::resolve_entity_by_global_form_id(world, reference) else {
            return CommandOutput::error(format!("no loaded reference {reference:08X}"));
        };
        let Some(base) = byroredux_scripting::relationships::actor_base(world, entity) else {
            return CommandOutput::error(format!("reference {reference:08X} has no base record"));
        };
        let installed = world
            .try_resource::<byroredux_scripting::TerminalFragments>()
            .and_then(|fragments| fragments.get(base).map(|set| set.fragments.iter().filter(|(on, _, _)| on.0 == item).count()))
            .unwrap_or(0);
        byroredux_scripting::report_terminal_selection(world, reference, base, item);
        CommandOutput::line(format!(
            "Terminal {reference:08X} (base {base:08X}) item {item}: {installed} fragment(s) queued"
        ))
    }
}

/// `perk.run <perk formid> <entry id> [target reference formid]` — run a perk
/// entry on the player, running the entry's `Fragment_Entry_NN` (M47.2). The
/// engine has neither the activation popup nor a per-frame entry evaluation that
/// could run a perk fragment, so this is the entry source until they exist.
pub(crate) struct PerkRunCommand;

impl ConsoleCommand for PerkRunCommand {
    fn name(&self) -> &str {
        "perk.run"
    }

    fn description(&self) -> &str {
        "Run a perk entry's fragment on the player: perk.run <perk> <entry id> [target ref]"
    }

    fn execute(&self, world: &World, args: &str) -> CommandOutput {
        const USAGE: &str = "usage: perk.run <perk formid> <entry id> [target reference formid]";
        let mut tokens = args.split_whitespace();
        let (Some(raw_perk), Some(raw_entry)) = (tokens.next(), tokens.next()) else {
            return CommandOutput::error(USAGE);
        };
        let raw_target = tokens.next();
        if tokens.next().is_some() {
            return CommandOutput::error(USAGE);
        }
        let (Some(perk), Some(entry)) = (parse_console_form_id(raw_perk), parse_console_u32(raw_entry)) else {
            return CommandOutput::error(USAGE);
        };
        let target = match raw_target {
            Some(raw) => match parse_console_form_id(raw) {
                Some(target) => Some(target),
                None => return CommandOutput::error(format!("bad target FormID `{raw}`")),
            },
            None => None,
        };
        let installed = world
            .try_resource::<byroredux_scripting::PerkFragments>()
            .and_then(|fragments| fragments.get(perk).map(|set| set.fragments.iter().filter(|(on, _, _)| on.0 == entry).count()))
            .unwrap_or(0);
        byroredux_scripting::report_perk_entry(
            world,
            byroredux_scripting::PerkEntryRun { perk, entry, owner: 0x14, target },
        );
        CommandOutput::line(format!("Perk {perk:08X} entry {entry}: {installed} fragment(s) queued"))
    }
}

/// `dialogue.status` — P4 observability for the activation-driven topic
/// selection: every NPC currently carrying an `NpcDialogueTopic`. Read-only.
pub(crate) struct DialogueStatusCommand;

impl ConsoleCommand for DialogueStatusCommand {
    fn name(&self) -> &str {
        "dialogue.status"
    }

    fn description(&self) -> &str {
        "Show the activation-selected dialogue topics carried by NPCs"
    }

    fn execute(&self, world: &World, _args: &str) -> CommandOutput {
        let Some(topics) = world.query::<crate::systems::npc_dialogue::NpcDialogueTopic>() else {
            return CommandOutput::line("dialogue: no topic selections (system idle)");
        };
        let mut lines: Vec<String> = Vec::new();
        let mut count = 0;
        for (npc, topic) in topics.iter() {
            count += 1;
            lines.push(format!(
                "npc {npc}: topic {:#08X} '{}' info {:#08X} quest {} lines={}",
                topic.topic_form_id,
                topic.topic_editor_id,
                topic.info_form_id,
                topic
                    .owning_quest
                    .map(|quest| format!("{quest:#08X}"))
                    .unwrap_or_else(|| "none".to_string()),
                topic.speaker_text.replace('\n', " / "),
            ));
            // The menu the line leaves the player: what `dialogue.select`
            // (or a click on the page) can pick next.
            for entry in &topic.topics {
                lines.push(format!(
                    "  offers topic {:#08X} '{}' (info {:#08X})",
                    entry.topic_form_id, entry.name, entry.info_form_id
                ));
            }
        }
        drop(topics);
        // M43 — what the page shows for the open line: the speaking cue, voice, replies-vs-topics mode and the
        // said-markers (the snapshot the native page is drawn from).
        if let Some(page) = crate::systems::npc_dialogue::dialogue_snapshot(world) {
            lines.push(format!(
                "page: speaker '{}' speaking={} voiced={} list={} said=[{}]",
                page.speaker_name,
                page.speaking,
                page.voiced,
                if page.choices { "replies" } else { "topics" },
                page.topics.iter().filter(|entry| entry.said).map(|entry| entry.name.as_str()).collect::<Vec<_>>().join(", "),
            ));
        }
        if count == 0 {
            return CommandOutput::line(
                "dialogue: no NPC carries a selected topic — activate an \
                 alias-bound NPC of a running quest",
            );
        }
        CommandOutput::lines(lines)
    }
}

/// `dialogue.end` — end the open conversation and ask the app to close the
/// dialogue page, through the same teardown the page's Close button and a
/// spoken Goodbye reach (`end_open_conversation`, then the page-close cue).
/// A boot-time force-greet (Sunny Smiles in the Prospector Saloon) holds the
/// modal page, and while it is open the frame loop releases injected gameplay
/// input every frame, so the live gates need a drivable way to dismiss it
/// (#6052). A no-op that says so when nothing is open.
pub(crate) struct DialogueEndCommand;

impl ConsoleCommand for DialogueEndCommand {
    fn name(&self) -> &str {
        "dialogue.end"
    }

    fn description(&self) -> &str {
        "End the open conversation and close the dialogue page"
    }

    fn execute(&self, world: &World, _args: &str) -> CommandOutput {
        use byroredux_scripting::DialogueSurfaceState;
        let Some(npc) = world
            .try_resource::<DialogueSurfaceState>()
            .and_then(|surface| surface.npc)
        else {
            return CommandOutput::line("dialogue.end: no open conversation");
        };
        crate::systems::npc_dialogue::end_open_conversation(world);
        if let Some(mut surface) = world.try_resource_mut::<DialogueSurfaceState>() {
            surface.close_requested = true;
        }
        CommandOutput::line(format!("dialogue.end: ended the conversation with npc {npc}"))
    }
}

/// `dialogue.select <topic_formid>` — pick a topic on the open conversation,
/// through the same selection the dialogue page's topic click lowers to
/// (`select_topic_by_form_id`): the canonical boundary, so a route gate can
/// follow an authored conversation (a greeting's linked topics, then theirs)
/// without the page's mouse input.
pub(crate) struct DialogueSelectCommand;

impl ConsoleCommand for DialogueSelectCommand {
    fn name(&self) -> &str {
        "dialogue.select"
    }

    fn description(&self) -> &str {
        "Select a topic in the open conversation (as a click on the dialogue page)"
    }

    fn execute(&self, world: &World, args: &str) -> CommandOutput {
        use byroredux_scripting::DialogueSurfaceState;
        let Some(topic) = args.split_whitespace().next().and_then(parse_console_u32) else {
            return CommandOutput::error("usage: dialogue.select <topic_formid>");
        };
        let Some(npc) = world
            .try_resource::<DialogueSurfaceState>()
            .and_then(|surface| surface.npc)
        else {
            return CommandOutput::error("dialogue.select: no open conversation");
        };
        match crate::systems::npc_dialogue::select_topic_by_form_id(world, npc, topic) {
            Ok(message) => CommandOutput::line(format!("dialogue.select: npc {npc} {message}")),
            Err(error) => CommandOutput::error(format!("dialogue.select: {error}")),
        }
    }
}

/// `ui.answer [button]` — answer the front message box (`ShowMessage`,
/// `MessageBox`) with `button` (default 0, the first) through the same
/// `answer_message_box` the message-box page's buttons reach. A box pauses
/// the simulation until answered — the vanilla tutorials (FNV's first-rads
/// "Radiation" box) open them on their own — so a route gate needs a
/// drivable answer. The page closes once no box is left.
pub(crate) struct UiAnswerCommand;

impl ConsoleCommand for UiAnswerCommand {
    fn name(&self) -> &str {
        "ui.answer"
    }

    fn description(&self) -> &str {
        "Answer the front message box: ui.answer [button index, default 0]"
    }

    fn execute(&self, world: &World, args: &str) -> CommandOutput {
        let button = match args.split_whitespace().next() {
            None => 0,
            Some(token) => match token.parse::<usize>() {
                Ok(button) => button,
                Err(_) => return CommandOutput::error("usage: ui.answer [button index]"),
            },
        };
        let Some(front) = crate::notifications::front_message_box(world) else {
            return CommandOutput::line("ui.answer: no message box is waiting");
        };
        let more = crate::notifications::answer_message_box(world, Some(button));
        CommandOutput::line(format!(
            "ui.answer: answered '{}' with button {button}; {}",
            front.title,
            if more { "another box waits" } else { "no box left" }
        ))
    }
}

/// `dialogue.forcegreet <entity|.> <pack_formid>` — #5367 Phase F's
/// install door for a force-greet: stamps the [`ForceGreetDirective`]
/// bridge from an authored Dialogue-procedure (`PKDT` 15) PACK. The
/// procedure validates the package (procedure + decoded `PKDD` topic)
/// and the system does the walking + opening. Vanilla FO3/FNV install
/// these packages from quest scripts, which the engine does not run —
/// this door is the drivable equivalent for gates and fixtures until
/// the quest-installer path carries them.
pub(crate) struct DialogueForceGreetCommand;

impl ConsoleCommand for DialogueForceGreetCommand {
    fn name(&self) -> &str {
        "dialogue.forcegreet"
    }

    fn description(&self) -> &str {
        "Install a force-greet onto an NPC (Dialogue-procedure or ForceGreet-tree PACK)"
    }

    fn execute(&self, world: &World, args: &str) -> CommandOutput {
        let mut tokens = args.split_whitespace();
        let (Some(entity_tok), Some(pack_tok)) = (tokens.next(), tokens.next()) else {
            return CommandOutput::error(
                "usage: dialogue.forcegreet <entity|.> <pack_formid>",
            );
        };
        let entity = match resolve_console_entity(world, entity_tok) {
            Ok(entity) => entity,
            Err(error) => return CommandOutput::error(error),
        };
        let Some(pack_id) = parse_console_form_id(pack_tok) else {
            return CommandOutput::error(format!("bad PACK FormID `{pack_tok}`"));
        };
        let Some(index) = world.try_resource::<crate::cell_loader::LoadedCellIndex>() else {
            return CommandOutput::error("no loaded plugin index");
        };
        let Some(pack) = index.0.packages.get(&pack_id) else {
            return CommandOutput::error(format!("no PACK {pack_id:08X} in the loaded plugins"));
        };
        // Both authored dialects install the same bridge: FO3/FNV's
        // `PKDT` procedure 15 (`PKDD` topic) and Skyrim+'s `ForceGreet`
        // procedure-tree leaf (its `Topic` data input). #5511: a Skyrim
        // concrete package keeps its tree on the `PKCU` template, so the
        // template is resolved through the loaded index — the same
        // `from_package` convention — before classifying.
        use byroredux_plugin::esm::records::misc::ForceGreetLine;
        let template = pack
            .package_template_form_id
            .and_then(|form_id| index.0.packages.get(&form_id))
            .unwrap_or(pack);
        let line = pack.force_greet(template);
        if matches!(line, ForceGreetLine::NotAForceGreet) {
            return CommandOutput::error(format!(
                "PACK {pack_id:08X} ('{}') carries no force-greet \
                 (FO3/FNV: Dialogue procedure 15; Skyrim+: a ForceGreet \
                 procedure leaf)",
                pack.editor_id
            ));
        }
        let directive = crate::systems::forcegreet::ForceGreetDirective {
            interrupts_package: true,
            topic: match line {
                ForceGreetLine::Topic(topic) => Some(topic),
                _ => None,
            },
            radius: 128.0,
            trigger: None,
        };
        let Some(mut directives) = world.query_mut::<crate::systems::forcegreet::ForceGreetDirective>()
        else {
            return CommandOutput::error("force-greet storage unavailable");
        };
        directives.insert(entity, directive);
        CommandOutput::line(format!(
            "force-greet installed on entity {entity} from PACK {} ('{}') — topic {}",
            pack_id,
            pack.editor_id,
            match line {
                ForceGreetLine::Topic(topic) => format!("{topic:08X}"),
                _ => "generic greeting".to_string(),
            },
        ))
    }
}

pub(crate) struct SmEventCommand;

/// #5366 Phase 2 — raise a Story Manager event by hand for live gating.
///
/// The marker is the real [`StoryEvent`] the engine producers raise, so
/// dispatch, node conditions (including `RunOn::EventData` tags), quest
/// starts, and `FromEvent` alias fills all run exactly as for an
/// engine-raised event — only the producer is synthetic, the same
/// posture as Papyrus `SendStoryEvent` lowering onto this marker.
impl ConsoleCommand for SmEventCommand {
    fn name(&self) -> &str {
        "sm.event"
    }

    fn description(&self) -> &str {
        "Raise a Story Manager event (sm.event KILL r1=<formid|player> [r2=…] [l1=…] [l2=…] [kw=<keyword> v1=… v2=…])"
    }

    fn execute(&self, world: &World, args: &str) -> CommandOutput {
        let mut tokens = args.split_whitespace();
        let Some(mnemonic_tok) = tokens.next() else {
            return CommandOutput::error("usage: sm.event <MNEMONIC> r1=<formid|player> [r2=…] [l1=…] [l2=…]");
        };
        let mnemonic_str = mnemonic_tok.to_ascii_uppercase();
        if mnemonic_str.len() < 3 || mnemonic_str.len() > 4 || !mnemonic_str.is_ascii() {
            return CommandOutput::error(format!(
                "bad event mnemonic `{mnemonic_tok}` (3–4 ASCII letters, e.g. KILL)"
            ));
        }
        let mut mnemonic = [0u8; 4];
        mnemonic[..mnemonic_str.len()].copy_from_slice(mnemonic_str.as_bytes());

        let mut reference_1 = None;
        let mut reference_2 = None;
        let mut location_1 = None;
        let mut location_2 = None;
        // M43 — a script event's payload (`Keyword.SendStoryEvent(akLoc, akRef1, akRef2, aiValue1, aiValue2)`).
        let mut keyword: Option<u32> = None;
        let mut values = [0i32; 2];
        for token in tokens {
            let Some((slot, value)) = token.split_once('=') else {
                return CommandOutput::error(format!("bad slot `{token}` (expected r1=/r2=/l1=/l2=)"));
            };
            match slot {
                "kw" => {
                    let Some(form) = parse_console_form_id(value) else {
                        return CommandOutput::error(format!("bad keyword FormID `{value}`"));
                    };
                    keyword = Some(form);
                }
                "v1" | "v2" => {
                    let Ok(number) = value.parse::<i32>() else {
                        return CommandOutput::error(format!("bad value `{value}`"));
                    };
                    values[usize::from(slot == "v2")] = number;
                }
                "l1" | "l2" => {
                    let Some(form) = parse_console_form_id(value) else {
                        return CommandOutput::error(format!("bad LCTN FormID `{value}`"));
                    };
                    if slot == "l1" {
                        location_1 = Some(form);
                    } else {
                        location_2 = Some(form);
                    }
                }
                "r1" | "r2" => {
                    let entity = if value.eq_ignore_ascii_case("player") {
                        match crate::systems::PlayerEntity::get(world)
                        {
                            Some(entity) => entity,
                            None => {
                                return CommandOutput::error(
                                    "no player entity in this session (--player)",
                                );
                            }
                        }
                    } else {
                        let Some(form) = parse_console_form_id(value) else {
                            return CommandOutput::error(format!("bad FormID `{value}`"));
                        };
                        match byroredux_scripting::condition::resolve_entity_by_global_form_id(world, form) {
                            Some(entity) => entity,
                            None => {
                                return CommandOutput::error(format!(
                                    "no loaded entity for FormID {form:08X}"
                                ));
                            }
                        }
                    };
                    if slot == "r1" {
                        reference_1 = Some(entity);
                    } else {
                        reference_2 = Some(entity);
                    }
                }
                _ => {
                    return CommandOutput::error(format!(
                        "unknown slot `{slot}` (r1/r2/l1/l2 only)"
                    ));
                }
            }
        }
        let Some(reference_1) = reference_1 else {
            return CommandOutput::error("r1 is required (the event's first reference)");
        };
        let event = byroredux_scripting::story_manager::StoryEvent {
            mnemonic,
            reference_1,
            reference_2,
            location_1,
            location_2,
            scripted: keyword.map(|keyword| byroredux_scripting::story_manager::ScriptedStoryEvent {
                keyword,
                values,
                has_reference_1: true,
            }),
        };
        let Some(mut events) = world.query_mut::<byroredux_scripting::story_manager::StoryEvent>()
        else {
            return CommandOutput::error("StoryEvent storage unavailable");
        };
        // Attach to the doer when the event names one (KILL killer),
        // else the first reference — the marker's owner is bookkeeping
        // for the drain, never read by dispatch itself.
        let owner = event.reference_2.unwrap_or(event.reference_1);
        events.insert(owner, event);
        CommandOutput::line(format!(
            "raised '{}' (r1={} r2={} l1={} l2={}) — dispatch runs on the next Update",
            mnemonic_str,
            event.reference_1,
            event
                .reference_2
                .map(|entity| entity.to_string())
                .unwrap_or_else(|| "-".into()),
            event
                .location_1
                .map(|form| format!("{form:08X}"))
                .unwrap_or_else(|| "-".into()),
            event
                .location_2
                .map(|form| format!("{form:08X}"))
                .unwrap_or_else(|| "-".into()),
        ))
    }
}

/// `weather.force <WTHR formid | none> [lock]` — what ObScript `ForceWeather` / `SetWeather` /
/// `ReleaseWeatherOverride` do, from the console: record the forced weather (saved), which the exterior
/// streaming step then installs as the sky; `none` releases it. `weather.force` alone reports it.
pub(crate) struct WeatherForceCommand;

impl ConsoleCommand for WeatherForceCommand {
    fn name(&self) -> &str {
        "weather.force"
    }

    fn description(&self) -> &str {
        "Force the exterior weather like ObScript ForceWeather: weather.force <WTHR formid|none> [lock]"
    }

    fn execute(&self, world: &World, args: &str) -> CommandOutput {
        use byroredux_scripting::obscript_state::ForcedWeather;
        let mut tokens = args.split_whitespace();
        let Some(mut forced) = world.try_resource_mut::<ForcedWeather>() else {
            return CommandOutput::error("weather.force: no scripting state installed");
        };
        let Some(which) = tokens.next() else {
            return CommandOutput::line(format!("forced weather: {:?}", *forced));
        };
        if which.eq_ignore_ascii_case("none") {
            *forced = ForcedWeather::default();
            return CommandOutput::line("weather override released");
        }
        // #7333 — a FormID argument is hex, bare or `0x`-prefixed (#5817's rule).
        let Some(form) = parse_console_form_id(which) else {
            return CommandOutput::error(format!("weather.force: bad WTHR FormID `{which}`"));
        };
        let known = world
            .try_resource::<byroredux_scripting::weather_state::WeatherClassifications>()
            .is_some_and(|known| known.knows(form));
        if !known {
            return CommandOutput::error(format!("weather.force: {form:08X} is not a WTHR in the load order"));
        }
        let locked = tokens.next().is_some_and(|flag| flag != "0");
        *forced = ForcedWeather { weather: Some(form), locked };
        CommandOutput::line(format!("forcing weather {form:08X} (locked: {locked})"))
    }
}

/// `obscript.cmd <entity|.|none> <command id hex|actor-value command> [arg ...]` — run one ObScript command through the real
/// host, as a script statement would, and print what it answered. The caller is the reference the command
/// is called on (`none` for a command with no calling reference); an argument is a number, or `r:<hex>` for
/// a form / reference (`player` is `r:14`), or `t:<text>` for a string. The ids are the ones `obscript_tools names <ESM>` prints
/// (`0x1000` + the condition function index for getters). A debugging door onto the whole command surface.
pub(crate) struct ObScriptCmdCommand;

impl ConsoleCommand for ObScriptCmdCommand {
    fn name(&self) -> &str {
        "obscript.cmd"
    }

    fn description(&self) -> &str {
        "Run an ObScript command: obscript.cmd <caller entity|.|none> <command id or GetAV/GetBaseAV/SetAV/ModAV/ForceAV/DamageAV/RestoreAV/AdvancePCSkill/ModPCSkill> [arguments]"
    }

    fn execute(&self, world: &World, args: &str) -> CommandOutput {
        use byroredux_scripting::obscript_vm::ObScriptValue;
        const USAGE: &str = "usage: obscript.cmd <caller entity|.|none> <command id hex|GetAV|GetBaseAV|SetAV|ModAV|ForceAV|DamageAV|RestoreAV> [arguments]";
        let mut parts = args.split_whitespace();
        let (Some(caller_token), Some(cmd_token)) = (parts.next(), parts.next()) else {
            return CommandOutput::error(USAGE);
        };
        let named_command = match cmd_token.to_ascii_lowercase().as_str() {
            "getav" | "getactorvalue" => Some(0x100e),
            "getbaseav" | "getbaseactorvalue" => Some(0x1115),
            "setav" | "setactorvalue" => Some(0x100f),
            "modav" | "modactorvalue" => Some(0x1010),
            "forceav" | "forceactorvalue" => Some(0x110e),
            "damageav" | "damageactorvalue" => Some(0x1181),
            "restoreav" | "restoreactorvalue" => Some(0x1182),
            // Oblivion's skill raises (the same handler in the executable, `0x50d020`).
            "advancepcskill" => Some(0x10d4),
            "modpcskill" => Some(0x110f),
            _ => None,
        };
        let Some(cmd) = named_command.or_else(|| u16::from_str_radix(cmd_token.trim_start_matches("0x"), 16).ok()) else {
            return CommandOutput::error(format!("bad command id `{cmd_token}`\n{USAGE}"));
        };
        let caller = if caller_token.eq_ignore_ascii_case("none") {
            None
        } else {
            match super::shared::resolve_console_entity(world, caller_token) {
                Ok(entity) => match byroredux_scripting::obscript_state::reference_form(world, entity) {
                    Some(form) => Some(form),
                    None => return CommandOutput::error(format!("entity {entity} is not a placed reference")),
                },
                Err(message) => return CommandOutput::error(format!("obscript.cmd: {message}")),
            }
        };
        let mut values = Vec::new();
        let mut texts: Vec<String> = Vec::new();
        for token in parts {
            // `t:<text>` is a string argument (`%20` stands for a space): the strings of `SwapTexture`,
            // `EssentialDeathReload`.
            if let Some(text) = token.strip_prefix("t:") {
                texts.push(text.replace("%20", " "));
                continue;
            }
            let value = match token.strip_prefix("r:") {
                Some(hex) => match u32::from_str_radix(hex.trim_start_matches("0x"), 16) {
                    Ok(form) => ObScriptValue::Ref(form),
                    Err(_) => return CommandOutput::error(format!("bad form `{token}`")),
                },
                // Finite only: these arguments are written to actor values and globals (#7748).
                None => match super::story_actions::parse_finite(token) {
                    Some(number) => ObScriptValue::Num(number),
                    None if values.is_empty() && matches!(cmd, 0x100e | 0x1115 | 0x100f | 0x1010 | 0x110e | 0x1181 | 0x1182 | 0x10d4 | 0x110f) => {
                        match byroredux_scripting::obscript_actor_values::actor_value_code(world, token) {
                            Some(code) => ObScriptValue::Num(code as f32),
                            None => return CommandOutput::error(format!("unknown actor value `{token}`")),
                        }
                    }
                    None => return CommandOutput::error(format!("bad argument `{token}`\n{USAGE}")),
                },
            };
            values.push(value);
        }
        // A string-form command (`PlayBink`, …) gets its text's value first, as a script's does.
        let first_text = texts.first().cloned();
        if !texts.is_empty()
            && let Some(mut stored) = world.try_resource_mut::<byroredux_scripting::obscript_more::TextArguments>() {
                stored.0 = texts;
            }
        let (answer, declined) = byroredux_scripting::obscript_quests::run_console_command_with_text(
            world,
            caller,
            cmd,
            first_text.as_deref(),
            &values,
        );
        let answer = match answer {
            Some(ObScriptValue::Num(n)) => format!("{n}"),
            Some(ObScriptValue::Ref(form)) => format!("ref {form:08X}"),
            None => "(no answer)".to_owned(),
        };
        CommandOutput::line(format!("{cmd:#06x} -> {answer}{}", if declined > 0 { format!("  [declined: {declined}]") } else { String::new() }))
    }
}

/// `jail.serve` — the player rests out their jail sentence: the clock runs the sentence's days and the
/// player is sent to the jail's exit. The same call as resting in the cell bed (`crime::jail_bed_system`), without the walk.
pub(crate) struct JailServeCommand;

impl ConsoleCommand for JailServeCommand {
    fn name(&self) -> &str {
        "jail.serve"
    }

    fn description(&self) -> &str {
        "Serve the current jail sentence (the same as resting in the cell bed): runs the clock and releases at the exit"
    }

    fn execute(&self, world: &World, _args: &str) -> CommandOutput {
        if byroredux_scripting::jail::serve_sentence(world) {
            CommandOutput::line("sentence served: the clock runs its days and the player leaves by the exit")
        } else {
            CommandOutput::error("the player is not serving a sentence (GoToJail starts one)")
        }
    }
}

/// `misc.stat <name> [delta]` — read a misc stat the ObScript commands keep (`GetPCMiscStat`), or add to it
/// (`ModPCMiscStat`). `_` or `%20` stands for a space in the name (`Caravan_Games_Won`).
pub(crate) struct MiscStatCommand;

impl ConsoleCommand for MiscStatCommand {
    fn name(&self) -> &str {
        "misc.stat"
    }

    fn description(&self) -> &str {
        "Read or change a misc stat: misc.stat <name with _ for spaces> [delta]"
    }

    fn execute(&self, world: &World, args: &str) -> CommandOutput {
        let mut parts = args.split_whitespace();
        let Some(name) = parts.next() else {
            return CommandOutput::error("usage: misc.stat <name with _ for spaces> [delta]");
        };
        let name = name.replace("%20", " ").replace('_', " ");
        if let Some(delta) = parts.next() {
            let Ok(delta) = delta.parse::<i32>() else {
                return CommandOutput::error(format!("bad delta `{delta}`"));
            };
            byroredux_scripting::obscript_more::mod_misc_stat(world, &name, delta);
        }
        CommandOutput::line(format!("{name} = {}", byroredux_scripting::obscript_more::misc_stat(world, &name)))
    }
}

/// `achievement.has <id>` — whether a script awarded achievement `id` (`AddAchievement`).
pub(crate) struct AchievementHasCommand;

impl ConsoleCommand for AchievementHasCommand {
    fn name(&self) -> &str {
        "achievement.has"
    }

    fn description(&self) -> &str {
        "Whether a script awarded an achievement: achievement.has <id>"
    }

    fn execute(&self, world: &World, args: &str) -> CommandOutput {
        let Ok(id) = args.trim().parse::<i32>() else {
            return CommandOutput::error("usage: achievement.has <id>");
        };
        let awarded = world
            .try_resource::<byroredux_scripting::Achievements>()
            .is_some_and(|achievements| achievements.has(id));
        CommandOutput::line(format!("achievement {id} = {}", u8::from(awarded)))
    }
}

/// `challenge.status [form]` — the New Vegas challenges the engine tracks: enabled, progress and
/// completions of one (by CHAL form id) or of every one that has progress or has completed.
pub(crate) struct ChallengeStatusCommand;

impl ConsoleCommand for ChallengeStatusCommand {
    fn name(&self) -> &str {
        "challenge.status"
    }

    fn description(&self) -> &str {
        "Show challenge progress: challenge.status [CHAL form id hex]"
    }

    fn execute(&self, world: &World, args: &str) -> CommandOutput {
        let wanted = args.split_whitespace().next().and_then(|token| u32::from_str_radix(token.trim_start_matches("0x"), 16).ok());
        CommandOutput::lines(byroredux_scripting::challenges::status_lines(world, wanted))
    }
}

/// `script.requests` — the screens and videos ObScript commands asked for that the engine has no UI to
/// show, most recent last.
pub(crate) struct ScriptRequestsCommand;

impl ConsoleCommand for ScriptRequestsCommand {
    fn name(&self) -> &str {
        "script.requests"
    }

    fn description(&self) -> &str {
        "List the menus and videos ObScript commands asked for (no UI shows them yet)"
    }

    fn execute(&self, world: &World, _args: &str) -> CommandOutput {
        let Some(log) = world.try_resource::<crate::systems::script_requests::ScriptRequestLog>() else {
            return CommandOutput::error("script.requests: the request log is not installed");
        };
        if log.0.is_empty() {
            return CommandOutput::line("no menu or video requests");
        }
        CommandOutput::lines(log.0.iter().cloned().collect())
    }
}

/// `chargen [answer]` — show the open character-creation screen, or answer it as its page would
/// (GUI-OPS-005's console control, for the screens New Vegas's opening raises): `keep`,
/// `name <text>`, `race <male|female> <race hex>`, `special <seven values>`, `tags <codes…>`,
/// `traits [perk hex…]`. The answer applies on the app's next frame and closes the page.
pub(crate) struct ChargenCommand;

impl ConsoleCommand for ChargenCommand {
    fn name(&self) -> &str {
        "chargen"
    }

    fn description(&self) -> &str {
        "Show or answer the open character-creation screen: chargen [keep | name <text> | race <male|female> <race hex> | special <7 values> | tags <codes> | traits [perk hex...]]"
    }

    fn execute(&self, world: &World, args: &str) -> CommandOutput {
        let Some(screen) = world.try_resource::<crate::chargen::ChargenSession>().and_then(|session| session.open()) else {
            return CommandOutput::line("chargen: no character-creation screen is open");
        };
        if args.trim().is_empty() {
            let mut lines = vec![format!("chargen: {screen:?} (menu {}) is open", screen.menu_code())];
            if let Some(snapshot) = crate::chargen::snapshot(world) {
                lines.push(format!("  name={:?} female={} race={:08X}", snapshot.name, snapshot.female, snapshot.race));
                lines.push(format!("  races: {}", snapshot.races.iter().map(|race| format!("{:08X} {}", race.id, race.name)).collect::<Vec<_>>().join(", ")));
                lines.push(format!("  special: {}", snapshot.attributes.iter().map(|(attribute, value)| format!("{}={value}", attribute.name)).collect::<Vec<_>>().join(" ")));
                lines.push(format!("  skills: {}", snapshot.skills.iter().map(|(skill, value)| format!("{}:{}={value}", skill.id, skill.name)).collect::<Vec<_>>().join(" ")));
                lines.push(format!("  traits: {}", snapshot.traits.iter().map(|perk| format!("{:08X} {}", perk.id, perk.name)).collect::<Vec<_>>().join(", ")));
            }
            return CommandOutput::lines(lines);
        }
        match crate::chargen::parse_answer(screen, args) {
            Ok(choice) => {
                let summary = format!("{choice:?}");
                if let Some(mut session) = world.try_resource_mut::<crate::chargen::ChargenSession>() {
                    session.answer(choice);
                }
                CommandOutput::line(format!("chargen: answered {screen:?} with {summary}"))
            }
            Err(error) => CommandOutput::error(format!("chargen: {error}")),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// #7333 — the `quest.*` commands share `parse_quest_arg`, which reads a bare
    /// FormID as hex like every console FormID: `18B4B` used to be refused and `10`
    /// to address form 10.
    #[test]
    fn quest_commands_read_a_bare_form_id_as_hex() {
        let usage = "quest.show <formid>";
        for (arg, form) in [("18B4B", 0x18B4B), ("0x00018B4B", 0x18B4B), ("10", 0x10)] {
            match parse_quest_arg(arg, usage) {
                Ok(quest) => assert_eq!(quest, QuestFormId(form), "{arg}"),
                Err(out) => panic!("{arg}: {:?}", out.lines),
            }
        }
        assert!(parse_quest_arg("MS01", usage).is_err());
    }

    /// #7333 — `weather.force` reads its WTHR FormID as hex, bare or `0x`-prefixed, like
    /// every other console FormID: a bare `0010E1F2` used to be refused as a bad FormID,
    /// and a bare `10` read as form 10 decimal. With no weather in the load order the
    /// command reaches the lookup and names the form it parsed.
    #[test]
    fn weather_force_reads_a_bare_form_id_as_hex() {
        let mut world = World::new();
        world.insert_resource(byroredux_scripting::obscript_state::ForcedWeather::default());
        for (arg, form) in [("0010E1F2", "0010E1F2"), ("0x0010E1F2", "0010E1F2"), ("10", "00000010")] {
            let out = WeatherForceCommand.execute(&world, &format!("{arg} lock")).lines.join("\n");
            assert!(out.contains(&format!("{form} is not a WTHR in the load order")), "{arg}: {out}");
        }
        let out = WeatherForceCommand.execute(&world, "clear").lines.join("\n");
        assert!(out.contains("bad WTHR FormID"), "{out}");
    }
    use byroredux_plugin::esm::records::{
        AliasInjectedData, QuestAlias, QuestObjective, QuestStage, QustRecord, ScenRecord,
    };
    use byroredux_scripting::{
        install_scene_quest_aliases, install_scene_records, install_start_game_quests,
    };

    const QUEST: u32 = 0x1234;

    #[test]
    fn obscript_console_accepts_actor_value_names_and_preserves_numeric_commands() {
        use byroredux_core::ecs::components::{ActorValues, FormIdComponent};
        use byroredux_core::form_id::{FormIdPair, FormIdPool, LocalFormId, PluginId};
        use byroredux_plugin::esm::{reader::{GameKind, GlobalSlot}, records::EsmIndex};
        let mut world = World::new();
        byroredux_scripting::register(&mut world);
        world.insert_resource(QuestStageState::default());
        world.register::<ActorValues>();
        let mut pool = FormIdPool::new();
        let form = pool.intern(FormIdPair { plugin: PluginId::from_filename("Oblivion.esm"), local: LocalFormId(0x1234) });
        let actor = world.spawn();
        world.insert(actor, FormIdComponent(form));
        let mut values = ActorValues::new();
        values.set_base(0x0100_0020, 37.0);
        world.insert(actor, values);
        world.insert_resource(pool);
        let mut index = EsmIndex { game: GameKind::Oblivion, ..Default::default() };
        index.install_oblivion_actor_values(GlobalSlot::Regular(1)).unwrap();
        byroredux_scripting::install_actor_value_names(&mut world, &index);
        let named = ObScriptCmdCommand.execute(&world, &format!("{actor} GetAV Sneak")).lines.join("\n");
        let numeric = ObScriptCmdCommand.execute(&world, &format!("{actor} 100e 31")).lines.join("\n");
        assert_eq!(named, numeric);
        assert!(named.contains("37"), "{named}");
        let reserved = ObScriptCmdCommand.execute(&world, &format!("{actor} GetAV Fame")).lines.join("\n");
        assert!(reserved.contains("unknown actor value"), "{reserved}");
    }

    /// OAV-RES-005 (#7009) — the four value commands take the actor value by the name the Construction Set uses.
    #[test]
    fn obscript_console_sets_mods_and_forces_an_oblivion_actor_value_by_name() {
        use byroredux_core::ecs::components::{ActorValues, FormIdComponent};
        use byroredux_core::form_id::{FormIdPair, FormIdPool, LocalFormId, PluginId};
        use byroredux_plugin::esm::{reader::{GameKind, GlobalSlot}, records::EsmIndex};
        let mut world = World::new();
        byroredux_scripting::register(&mut world);
        world.insert_resource(QuestStageState::default());
        let mut pool = FormIdPool::new();
        let form = pool.intern(FormIdPair { plugin: PluginId::from_filename("Oblivion.esm"), local: LocalFormId(0x1234) });
        let actor = world.spawn();
        world.insert(actor, FormIdComponent(form));
        world.insert(actor, ActorValues::new());
        world.insert_resource(pool);
        let mut index = EsmIndex { game: GameKind::Oblivion, ..Default::default() };
        index.install_oblivion_actor_values(GlobalSlot::Regular(1)).unwrap();
        byroredux_scripting::install_actor_value_names(&mut world, &index);
        let sneak = index.actor_value_form_id("Sneak").unwrap();
        let run = |text: &str| ObScriptCmdCommand.execute(&world, &format!("{actor} {text}")).lines.join("\n");
        let current = |world: &World| world.get::<ActorValues>(actor).unwrap().current(sneak);
        assert!(!run("SetAV Sneak 25").contains("Error:"));
        assert_eq!(current(&world), 25.0);
        assert!(!run("ModAV Sneak 5").contains("Error:"));
        assert_eq!(current(&world), 30.0);
        assert!(!run("ForceAV Sneak 40").contains("Error:"));
        assert_eq!(current(&world), 40.0);
        assert!(run("GetAV Sneak").contains("40"));
        assert!(run("SetAV Fame 5").contains("unknown actor value"), "the reserved values are not vanilla names");
    }

    #[test]
    fn obscript_console_damages_the_player_by_named_actor_value() {
        use byroredux_core::ecs::components::{ActorValues, FormIdComponent};
        use byroredux_core::form_id::{FormIdPool, PLAYER_FORM_ID_PAIR};
        use byroredux_plugin::esm::{reader::{GameKind, GlobalSlot}, records::EsmIndex};
        let mut world = World::new();
        byroredux_scripting::register(&mut world);
        world.insert_resource(QuestStageState::default());
        let mut pool = FormIdPool::new();
        let form = pool.intern(PLAYER_FORM_ID_PAIR);
        world.insert_resource(pool);
        let mut index = EsmIndex { game: GameKind::Oblivion, ..Default::default() };
        index.install_oblivion_actor_values(GlobalSlot::Regular(1)).unwrap();
        byroredux_scripting::install_actor_value_names(&mut world, &index);
        let player = world.spawn();
        world.insert(player, FormIdComponent(form));
        world.insert(player, ActorValues::from_pairs([(index.actor_value_form_id("Health").unwrap(), 100.0)]));
        world.insert_resource(byroredux_scripting::papyrus_demo::PapyrusPlayerEntity(player));
        let result = ObScriptCmdCommand.execute(&world, "0x14 DamageAV Health 10").lines.join("\n");
        assert!(!result.contains("declined") && !result.contains("Error:"), "{result}");
        assert_eq!(world.get::<ActorValues>(player).unwrap().current(index.actor_value_form_id("Health").unwrap()), 90.0);
    }

    fn fixture() -> (World, EntityId) {
        let mut world = World::new();
        byroredux_scripting::register(&mut world);
        world.insert_resource(QuestStageState::default());
        let record = QustRecord {
            form_id: QUEST,
            editor_id: "DebugQuest".to_string(),
            full_name: "A Diagnostic Quest".to_string(),
            start_up_stage: Some(5),
            shut_down_stage: Some(90),
            stages: vec![
                QuestStage {
                    index: 5,
                    ..Default::default()
                },
                QuestStage {
                    index: 10,
                    ..Default::default()
                },
                QuestStage {
                    index: 90,
                    ..Default::default()
                },
            ],
            objectives: vec![QuestObjective {
                index: 10,
                text: "Inspect the quest runtime".to_string(),
                ..Default::default()
            }],
            aliases: vec![QuestAlias {
                alias_id: 1,
                name: "Target".to_string(),
                fill_type: Some(AliasFillType::ForcedReference(0xA1)),
                injected: AliasInjectedData {
                    inventory: vec![(0xC1, 1)],
                    ..Default::default()
                },
                ..Default::default()
            }],
            ..Default::default()
        };
        install_start_game_quests(&mut world, [record.clone()]);
        install_scene_quest_aliases(&mut world, [record]);
        let actor = world.spawn();
        world.insert(
            actor,
            SceneAliasCandidate {
                reference_form_id: 0xA1,
                base_form_id: 0xB1,
                linked_refs: Vec::new(),
                location_ref_types: Vec::new(),
            },
        );
        (world, actor)
    }

    #[test]
    fn show_reports_static_and_not_started_state_without_refreshing_aliases() {
        let (world, _) = fixture();
        let output = QuestShowCommand.execute(&world, "0x1234").lines.join("\n");
        assert!(output.contains("Quest 0x00001234 (DebugQuest — A Diagnostic Quest)"));
        assert!(output.contains("state: not-started"));
        assert!(output.contains("startup/shutdown: 5/90"));
        assert!(output.contains("10: displayed=false completed=false failed=false"));
        assert!(output.contains("aliases: 0/1 bound (refresh=pending)"));
    }

    #[test]
    fn controls_share_lifecycle_semantics_and_refresh_aliases() {
        let (world, actor) = fixture();

        let started = QuestStartCommand.execute(&world, "0x1234").lines.join("\n");
        assert!(
            started.contains("result: started state=running stage=5"),
            "unexpected start output: {started}"
        );

        let aliases = QuestAliasesCommand
            .execute(&world, "0x1234")
            .lines
            .join("\n");
        assert!(aliases.contains("1/1 bound refresh=current"));
        assert!(aliases.contains(&format!("bound entity={actor}")));
        assert!(aliases.contains("inventory:1"));

        let set = QuestSetStageCommand
            .execute(&world, "0x1234 10")
            .lines
            .join("\n");
        assert!(set.contains("result: set stage=10 previous=5 state=running"));

        let stopped = QuestStopCommand.execute(&world, "0x1234").lines.join("\n");
        assert!(stopped.contains("result: stopped state=stopped stage=90"));
        let aliases = QuestAliasesCommand
            .execute(&world, "0x1234")
            .lines
            .join("\n");
        assert!(aliases.contains("0/1 bound refresh=current"));
        assert!(aliases.contains("reason=quest-not-running"));

        // M48 #6667 — a reset quest starts over through its startup stage; a stopped one only resumes.
        let reset = QuestResetCommand.execute(&world, "0x1234").lines.join("\n");
        assert!(reset.contains("result: reset state=not-started previous=stopped"), "{reset}");
        let again = QuestResetCommand.execute(&world, "0x1234").lines.join("\n");
        assert!(again.contains("result: unchanged"), "{again}");
        let started = QuestStartCommand.execute(&world, "0x1234").lines.join("\n");
        assert!(started.contains("result: started state=running stage=5"), "{started}");
    }

    #[test]
    fn controls_reject_unknown_quests_and_bad_arguments() {
        let (world, _) = fixture();
        assert!(QuestStartCommand.execute(&world, "nope").lines[0].contains("bad quest FormID"));
        assert!(QuestStartCommand.execute(&world, "0xDEAD").lines[0].contains("unknown quest"));
        assert!(
            QuestSetStageCommand.execute(&world, "0x1234 70000").lines[0]
                .contains("bad quest stage")
        );
    }

    #[test]
    fn scene_show_reports_live_playback_state() {
        let (mut world, _) = fixture();
        install_scene_records(
            &mut world,
            [ScenRecord {
                form_id: 0x5678,
                editor_id: "DebugScene".to_string(),
                quest_form_id: Some(QUEST),
                ..Default::default()
            }],
        );

        let output = SceneShowCommand.execute(&world, "0x5678").lines.join("\n");
        assert!(output.contains("Scene 0x00005678 'DebugScene'"));
        assert!(output.contains("quest: 0x00001234"));
        assert!(output.contains("playback: Dormant phase=0"));
        assert!(output.contains("package-actions: 0"));
    }
}
