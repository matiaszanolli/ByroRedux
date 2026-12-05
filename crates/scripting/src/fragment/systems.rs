//! ECS systems and registration: activation flush, continuation, and the
//! scene/quest fragment dispatchers.
//!
//! Split out of `fragment.rs` (#3854).

use super::*;

/// Deliver queued fragment activations as `ActivateEvent` markers.
///
/// One queued `(target_entity, native_entity)` activation handoff.
type FragmentActivations = Vec<(EntityId, EntityId)>;

/// Must be scheduled in `Stage::Update` **before** every `ActivateEvent`
/// consumer; see [`PendingFragmentActivations`].
pub fn fragment_activation_flush_system(world: &World, _dt: f32) {
    let (pending, native): (FragmentActivations, FragmentActivations) = {
        let Some(mut queue) = world.try_resource_mut::<PendingFragmentActivations>() else {
            return;
        };
        if queue.is_empty() {
            return;
        }
        (std::mem::take(&mut queue.0), std::mem::take(&mut queue.1))
    };
    let Some(mut events) = world.query_mut::<crate::ActivateEvent>() else {
        log::debug!("fragment Activate skipped: ActivateEvent component never registered");
        return;
    };
    for (target, activator) in pending {
        events.insert(target, crate::ActivateEvent { activator });
    }
    // The default-processing-only ones win over a plain activation of the same
    // target this frame: the marker is what the script delivery looks for.
    drop(events);
    for (target, activator) in native {
        if let Some(mut events) = world.query_mut::<crate::ActivateEvent>() {
            events.insert(target, crate::ActivateEvent { activator });
        }
        if let Some(mut marks) = world.query_mut::<crate::NativeActivation>() {
            marks.insert(target, crate::NativeActivation);
        }
    }
}

/// Tick latent fragment continuations and execute every tail whose
/// `Utility.Wait` has elapsed. A resumed tail can encounter another wait and
/// requeue itself through [`apply_effects`].
pub fn fragment_continuation_system(world: &World, dt: f32) {
    // The interpreter's frame budget is already spent (#5763): nothing can
    // start, so let the clocks run in place and leave the queue as it is —
    // taking and re-pushing a backlog every frame costs more than it saves.
    if super::budget::exhausted(world) {
        if let Some(mut queue) = world.try_resource_mut::<FragmentExecutionQueue>() {
            let elapsed = dt.max(0.0);
            for pending in &mut queue.pending {
                pending.remaining_seconds -= elapsed;
            }
        }
        return;
    }
    // #2660 (SCR-D6-NEW11-03) — constructed up front (before the resume-
    // condition loop below, which needs the `SceneActorBindings` snapshot
    // for its own `actors_3d_loaded` check) rather than only once `ready`
    // is known non-empty. This snapshot is also needed on frames where every
    // continuation remains blocked.
    let snapshot = DeferredFragmentEffects::new(world);
    let mut ready = Vec::new();
    let pending = {
        let Some(mut queue) = world.try_resource_mut::<FragmentExecutionQueue>() else {
            return;
        };
        std::mem::take(&mut queue.pending)
    };
    let mut still_pending = Vec::with_capacity(pending.len());
    for mut pending in pending {
        pending.remaining_seconds -= dt.max(0.0);
        if pending.remaining_seconds > 0.0 {
            still_pending.push(pending);
            continue;
        }
        match &mut pending.resume_when {
            FragmentResumeCondition::DelayElapsed => ready.push(pending),
            FragmentResumeCondition::GameTimeReached { hours } => {
                let now = world.try_resource::<super::ScriptUpdates>().and_then(|updates| updates.game_hours());
                if now.is_some_and(|now| now >= *hours) {
                    ready.push(pending);
                } else {
                    still_pending.push(pending);
                }
            }
            FragmentResumeCondition::MovieEnded => {
                if crate::obscript_more::movies_idle(world) {
                    ready.push(pending);
                } else {
                    still_pending.push(pending);
                }
            }
            FragmentResumeCondition::MessageAnswered { ticket } => match crate::messages::take_papyrus_answer(world, *ticket) {
                Some(button) => {
                    // The run's own continuation carries the answer to the statement it replays.
                    if let Some(crate::Effect::Interpret { resume: Some(state), .. }) = pending.effects.first_mut() {
                        state.answer = Some(button);
                    }
                    ready.push(pending);
                }
                None => still_pending.push(pending),
            },
            FragmentResumeCondition::Actors3DLoaded {
                actors,
                poll_seconds,
                elapsed_seconds,
            } => {
                if actors_3d_loaded(
                    pending.vmad.as_ref(),
                    world,
                    pending.context,
                    actors,
                    &snapshot.scene_actor_bindings,
                ) {
                    ready.push(pending);
                } else {
                    *elapsed_seconds += *poll_seconds;
                    // #2288 (SCR-D6-NEW5-02) — give up once the total wait
                    // exceeds the cap instead of re-arming forever. Matches
                    // the crate's "skip, never guess" contract: the tail is
                    // declined outright (dropped, not pushed to either
                    // queue), the same choice `MAX_CASCADE` makes for a
                    // runaway `SetStage` cascade in the same file.
                    if *elapsed_seconds > MAX_ACTORS_3D_LOADED_WAIT_SECONDS {
                        log::warn!(
                            "fragment continuation dropped: WaitForActors3DLoaded exceeded \
                             {MAX_ACTORS_3D_LOADED_WAIT_SECONDS}s with actors still unresolved \
                             (context quest {:?})",
                            pending.context
                        );
                        continue;
                    }
                    pending.remaining_seconds = *poll_seconds;
                    still_pending.push(pending);
                }
            }
        }
    }
    if !still_pending.is_empty() {
        // #5681 — the queue is saved with the world, so an unbounded
        // backlog would persist across sessions; `extend_capped` drops the
        // *newest* tails (same overflow policy as the provider queue).
        if let Some(mut queue) = world.try_resource_mut::<FragmentExecutionQueue>() {
            queue.extend_capped(still_pending);
        }
    }
    if ready.is_empty() {
        return;
    }

    let mut emitted = Vec::new();
    let mut ready = ready.into_iter();
    for pending in ready.by_ref() {
        // The interpreter's frame budget is spent: what is still ready waits
        // for the next frame, untouched and in order, without paying the
        // scheduler snapshot each run costs just to be deferred again.
        // #7289 — each goes back as already due: its wait is over, and a `MessageAnswered` run has
        // taken its answer (now on its continuation), so asking again next frame would read the
        // lost-box default 0 in place of the button the player pressed.
        if super::budget::exhausted(world)
            && let Some(mut queue) = world.try_resource_mut::<FragmentExecutionQueue>() {
                let mut waiting = vec![PendingFragmentExecution {
                    remaining_seconds: 0.0,
                    resume_when: FragmentResumeCondition::DelayElapsed,
                    ..pending
                }];
                waiting.extend(ready.by_ref().map(|rest| PendingFragmentExecution {
                    remaining_seconds: 0.0,
                    resume_when: FragmentResumeCondition::DelayElapsed,
                    ..rest
                }));
                queue.extend_capped(waiting);
                break;
            }
        emitted.extend(apply_fragment_guard_free(
            world,
            &pending.effects,
            pending.context,
            pending.vmad.as_ref(),
        ));
    }

    super::flush_advances(world, emitted);
}

/// Maximum stage-fragment cascade depth in one dispatch pass — a fragment
/// `SetStage`-ing the next stage runs that stage's fragment too. The cap
/// is a backstop against a cyclic SetStage chain (a fragment that sets a
/// stage whose fragment sets it back); real quest chains are short.
pub(crate) const MAX_CASCADE: usize = 64;

/// Register the fragment-dispatch resources. Both are empty
/// default-constructible runtime stores (unlike `PapyrusPlayerEntity` /
/// `QuestStageState`, which carry per-app-instance state and stay
/// caller-inserted), so initialising them at world-init is safe and
/// keeps [`quest_fragment_dispatch_system`] panic-free out of the box.
pub fn register(world: &mut World) {
    world.register::<Inventory>();
    world.register::<EquipmentSlots>();
    world.insert_resource(QuestStageFragments::default());
    world.insert_resource(SceneFragments::default());
    // #5152 — the TIF_ topic-info fragment table, populated at cell load
    // beside its quest/scene siblings and dispatched from the dialogue
    // selection path.
    world.insert_resource(DialogueInfoFragments::default());
    world.insert_resource(FragmentExecutionQueue::default());
    world.insert_resource(PendingFragmentActivations::default());
    world.insert_resource(ReferenceEnableState::default());
    // #4136 — sibling ledger for scripted lock/unlock, same lifetime.
    world.insert_resource(crate::ReferenceLockState::default());
    // #6237 — sibling ledger for scripted motion types, same lifetime.
    world.insert_resource(crate::ReferenceMotionTypeState::default());
    // #4334 — sibling ledger for once-only scripts that parked in a
    // terminal GotoState, same lifetime (outlives cell unload).
    world.insert_resource(crate::ReferenceScriptState::default());
    world.insert_resource(QuestObjectiveState::default());
    world.insert_resource(PlayerMoveRequest::default());
    world.insert_resource(ReferenceActivationBlocks::default());
    world.register::<PapyrusReferenceScripts>();
    world.insert_resource(ScriptUpdates::default());
    world.insert_resource(UpdateHandlerChecks::default());
    world.insert_resource(DistanceWatches::default());
    world.insert_resource(EventRegistrations::default());
    world.insert_resource(PackageFragments::default());
    world.insert_resource(PendingPackageTransitions::default());
    world.insert_resource(PendingPackageEnds::default());
    world.insert_resource(TerminalFragments::default());
    world.insert_resource(PerkFragments::default());
    world.insert_resource(PendingPerkEntries::default());
    world.insert_resource(PendingTerminalSelections::default());
    world.insert_resource(ActivePackages::default());
    // #6706 — the fragment submodules own their resources.
    alias_scripts::install_alias_scripts(world);
    reference::install_reference(world);
    anim_events::install_anim_events(world);
    hits::install_hits(world);
    menu_events::install_menu_events(world);
    input_events::install_input_events(world);
    mod_events::install_mod_events(world);
    budget::install_budget(world);
}

/// Execute the lowered Papyrus fragments emitted by scene playback this
/// frame. Quest advances enter the canonical journal immediately, allowing
/// the later quest-fragment dispatcher to cascade the corresponding QUST
/// fragment in the same update.
pub fn scene_fragment_dispatch_system(world: &World, _dt: f32) {
    let invocations: Vec<crate::scene::SceneFragmentInvocation> = world
        .query::<crate::scene::SceneFragmentInvocationBatch>()
        .map(|query| {
            query
                .iter()
                .flat_map(|(_, batch)| batch.0.iter().cloned())
                .collect()
        })
        .unwrap_or_default();
    if invocations.is_empty() {
        return;
    }
    let fragments = world.resource::<SceneFragments>().clone();
    if fragments.is_empty() {
        return;
    }

    let mut advances = Vec::new();
    for invocation in invocations {
        let Some(fragment) = fragments.get(invocation.scene_form_id, invocation.event) else {
            continue;
        };
        advances.extend(apply_fragment_guard_free(
            world,
            &fragment.effects,
            fragment.context,
            fragment.vmad.as_ref(),
        ));
    }
    // #3580's lock-order rule lives with the epilogue (`dispatch::flush_advances`).
    super::flush_advances(world, advances);
}

/// Execute one spoken `INFO` line's fragment from the dialogue path — the
/// INFO twin of the scene dispatcher's per-fragment unit: guard-free apply,
/// with the caller handing the returned advances to the shared player sink.
/// Exposed for `byroredux`'s npc_dialogue system; production fragment
/// execution itself stays inside this crate.
///
/// #5297 — deliberately does **not** poll the fragment journal, unlike the
/// callers inside the subscriber's own dispatch window
/// ([`quest_fragment_dispatch_system`]'s head and cascade loop). The spoken
/// path runs in `Stage::Late`, after this frame's
/// [`quest_fragment_dispatch_system`] and just before `event_cleanup_system`
/// drains `QuestStageAdvancedBatch`: polling there claimed the journal
/// cursor and re-emitted into a batch with no remaining reader, so the
/// spoken line's own `SetStage` — and any other transition still pending on
/// the cursor — never ran its stage fragment. The journal entry now stays
/// unclaimed for the next frame's dispatcher; the direct advances ride the
/// player sink exactly like [`fragment_continuation_system`]'s (whose batch
/// mirror the dispatcher deduplicates against the journal when both
/// survive, i.e. on the UI selection paths that run outside the scheduler).
///
/// `speaker` is the actor saying the line: what the fragment's `akSpeaker` /
/// `akSpeakerRef` resolves to (`ActorRef::Speaker`, M47.2).
pub fn apply_spoken_info_fragment(
    world: &World,
    effects: &[Effect],
    context: QuestFormId,
    vmad: Option<&ScriptInstanceData>,
    speaker: Option<EntityId>,
) -> Vec<QuestStageAdvanced> {
    apply_fragment_guard_free_as(world, effects, context, vmad, speaker)
}

/// The effects of a stage's fragments whose log-entry gate passes, in VMAD order. A binding with no
/// entry, or one the quest definitions do not carry (so its conditions cannot be read), runs.
fn gated_stage_effects(world: &World, quest: QuestFormId, stage: u16, chain: &[StageFragment]) -> Vec<Effect> {
    let definitions = world.try_resource::<crate::QuestDefinitionRegistry>();
    let player = crate::papyrus_demo::PapyrusPlayerEntity::get(world);
    let mut effects = Vec::new();
    for fragment in chain {
        let entry = fragment.log_entry.and_then(|index| {
            definitions.as_ref()?.stage_log_entries(quest, stage).get(index as usize)
        });
        if let Some(entry) = entry
            && !crate::quest_stages::stage_log_entry_passes(world, quest, entry, player)
        {
            log::debug!(
                "quest {:08X} stage {stage}: log entry {} fragment held back by its conditions",
                quest.0,
                fragment.log_entry.unwrap_or_default()
            );
            continue;
        }
        effects.extend(fragment.effects.iter().cloned());
    }
    effects
}

/// Consume [`QuestStageAdvanced`] markers and run the matching
/// `(quest, stage)` fragments, cascading any `SetStage`s they perform
/// (bounded by [`MAX_CASCADE`]). Runs after `quest_advance_system` (which
/// emits the initial markers) and before end-of-frame cleanup.
///
/// Effect resolution passes the quest's own registered VMAD (see
/// [`QuestStageFragments::insert_vmad`]), when one was registered, so
/// `Self`/owning-quest-targeted effects always apply and a cross-quest
/// `Property`-targeted effect resolves too, as long as the named property
/// is an `Object`-typed binding on the quest's own VMAD. Object, scene,
/// player-control, package, and cinematic effects apply directly against the
/// live ECS world; latent tails are handed to [`FragmentExecutionQueue`].
/// Unrecognized operations still decline the whole fragment at lowering. The
/// table is empty (and this a no-op) on loads without `--scripts-bsa` or on
/// pre-Papyrus games.
pub fn quest_fragment_dispatch_system(world: &World) {
    // Snapshot compatibility ingress before taking resource locks. The
    // sequenced journal below is authoritative; batches remain accepted for
    // direct tests/tools and are deduplicated against journal entries.
    let mut legacy_events = Vec::new();
    if let Some(markers) = world.query::<QuestStageAdvancedBatch>() {
        for (_entity, batch) in markers.iter() {
            legacy_events.extend(batch.0.iter().copied());
        }
    }

    // Static fragment data is cloned before taking mutable quest resources.
    // This avoids a read→write nested resource-lock order and lets the paired
    // mutable resources use the ECS's TypeId-sorted deadlock-safe API.
    let frags = world.resource::<QuestStageFragments>().clone();
    // Do not claim the destructive quest-event journal when there is no
    // fragment table to consume it. The next install/population pass must
    // still be able to dispatch these transitions (#3012).
    if frags.is_empty() {
        return;
    }

    let mut chained: Vec<QuestStageAdvanced> = Vec::new();
    let mut cascade_steps = 0usize;
    // The boolean distinguishes authored ingress from a SetStage emitted
    // by a fragment. The cascade cap must constrain only the latter: a
    // Skyrim bootstrap can legitimately deliver hundreds of independent
    // Start Game Enabled quest events in one tick.
    let mut queue: VecDeque<(QuestFormId, u16, bool)> = VecDeque::new();
    // Compatibility batches mirror journal events but carry no sequence.
    // Count mirrors as a multiset: all sequenced journal commits remain in
    // order, including two legitimate identical transitions, and only the
    // corresponding unsequenced copies are suppressed.
    let mut journal_mirrors: HashMap<(QuestFormId, u16, u16), usize> = HashMap::new();
    {
        let mut stages = world.resource_mut::<QuestStageState>();
        let journal_read = stages.poll_quest_events(FRAGMENT_QUEST_EVENT_SUBSCRIBER);
        if journal_read.missed_events > 0 {
            log::error!(
                target: "scripting::quest_fragments",
                "fragment subscriber missed {} retained quest transition(s); \
                 canonical quest state remains valid but skipped fragment effects cannot be reconstructed",
                journal_read.missed_events
            );
        }
        // M47.2 — a quest started without a Start Up Stage sets no stage, so
        // no stage fragment runs for its start (`QuestStageAdvanced::stage_set`).
        for sequenced in journal_read.events {
            let event = sequenced.event;
            *journal_mirrors
                .entry((event.quest, event.previous_stage, event.new_stage))
                .or_default() += 1;
            if event.stage_set {
                queue.push_back((event.quest, event.new_stage, false));
            }
        }
        for event in legacy_events {
            let key = (event.quest, event.previous_stage, event.new_stage);
            if let Some(mirrors) = journal_mirrors.get_mut(&key)
                && *mirrors > 0 {
                    *mirrors -= 1;
                    continue;
                }
            if event.stage_set {
                queue.push_back((event.quest, event.new_stage, false));
            }
        }
    }

    // CK *OnInit* — a quest started since the last pass resets its scripts before its startup stage.
    super::reference::reset_started_quests(world);
    if queue.is_empty() {
        return;
    }

    // Every stage set, whether or not a fragment runs for it: the quests'
    // `OnStageSet` remote event is raised for each.
    let mut stage_sets: Vec<(QuestFormId, u16)> = Vec::new();
    while let Some((quest, stage, is_cascade)) = queue.pop_front() {
        // A quest a fragment of this pass started resets before its own startup stage.
        super::reference::reset_started_quests(world);
        if is_cascade {
            cascade_steps += 1;
        }
        if cascade_steps > MAX_CASCADE {
            log::warn!(
                "quest fragment cascade exceeded {MAX_CASCADE} steps at quest {:?} stage {stage}; \
                     stopping (possible cyclic SetStage)",
                quest
            );
            break;
        }
        stage_sets.push((quest, stage));
        let Some(chain) = frags.get(quest, stage) else {
            continue;
        };
        // #7714 — a fragment bound to a stage log entry runs only when that entry's conditions hold.
        let effects = gated_stage_effects(world, quest, stage, chain);
        if effects.is_empty() {
            continue;
        }
        log::debug!(
            "quest {:08X} stage {stage}: running its fragment ({} effect(s){})",
            quest.0,
            effects.len(),
            if is_cascade { ", cascaded" } else { "" }
        );
        let direct = apply_fragment_guard_free(world, &effects, quest, frags.vmad(quest));
        let advances = poll_fragment_generated_advances(world, direct);
        for adv in advances {
            // Only cascade genuine transitions (skip a no-op re-set of
            // the same stage to avoid trivial self-loops). #2124 — this
            // must compare `adv`'s own previous/new stage, not the
            // *currently-dispatching* fragment's `(quest, stage)` pair:
            // comparing against `stage` alone let a different quest's
            // genuine transition collide (false negative, silently
            // dropped) or a same-fragment double-`SetStage` re-queue
            // (false positive, duplicate effect application) whenever
            // `adv.new_stage` happened to numerically equal `stage`.
            if adv.previous_stage != adv.new_stage {
                queue.push_back((adv.quest, adv.new_stage, true));
            }
            chained.push(adv);
        }
    }

    // FO4 `OnStageSet(auiStageID, auiItemID)`: "Event called when the quest's
    // stage is set", to the scripts registered for the quest's remote event.
    // The log entry index is not tracked, so the item is 0.
    for (quest, stage) in stage_sets {
        super::events::relay_remote(
            world,
            quest.0,
            "OnStageSet",
            &[
                crate::translate::effects::VmStored::Int(i32::from(stage)),
                crate::translate::effects::VmStored::Int(0),
            ],
        );
    }

    // Emit markers for the chained advances so other consumers (journal
    // UI, further-frame dispatch) observe them. Co-opts the same
    // player-entity sink quest_advance_system uses.
    //
    // #1864 / SCR-D7-NEW-01 — insert the whole batch ONCE. A single
    // `apply_effects` call (let alone the whole cascade) can produce >1
    // chained advance; looping `insert()` onto this one shared sink entity
    // would silently collapse every advance but the last.
    if chained.is_empty() {
        return;
    }
    let player_entity = world
        .resource::<crate::papyrus_demo::PapyrusPlayerEntity>()
        .0;
    // #3277 — was a bare `insert()`, the one non-defensive writer of the six.
    // Harmless only while this system was the last same-frame producer in the
    // schedule; `quest_alias_readiness_stage_system` and
    // `scene_fragment_dispatch_system` now run immediately before it.
    crate::quest_stages::push_quest_stage_advances(world, player_entity, chained);
}
