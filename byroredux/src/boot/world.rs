//! `World` construction (#3855, split from `boot.rs`): every
//! `insert_resource` and component-storage registration the engine needs
//! before the first frame.

use byroredux_core::animation::AnimationClipRegistry;
use byroredux_core::ecs::{
    DebugStats, DeltaTime, EngineConfig, MetricsSnapshot, SkinCoverageStats, TotalTime, World,
};
use byroredux_core::string::StringPool;

use crate::components::{
    CellRootIndex, FootstepConfig, ImpactConfig, InputState, NameIndex, SubtreeCache, WaterAudioConfig,
    WaterAudioState,
};
use crate::components::LoadingCoverClock;
use crate::interaction::{
    ActionBindings, ActionState, InjectedKeyHold, InjectedKeyPulse, InteractionCandidateScratch,
    InteractionState, InteractionTrace,
};
use crate::systems::MetricsState;

/// Phase 1 of construction (#1670) — boot/config plumbing: build the
/// `World` and install every engine resource + pre-registered component
/// storage. Extracted verbatim from the former 581-LOC `App::new`.
pub(crate) fn build_world(debug_mode: bool, args: &[String]) -> World {
    let mut world = World::new();

    // Register built-in resources.
    world.insert_resource(DeltaTime(0.0));
    // #5306 — wall-clock advance while the loading cover is up (0.0
    // otherwise), stamped next to DeltaTime and read by the loading-model
    // turntable, whose stage only exists on frames where the scheduler's
    // dt is pinned to 0.0.
    world.insert_resource(LoadingCoverClock(0.0));
    // #6350 — VATS mode state + the wall-clock escape hatch (stamped in
    // app_events beside the cover clock).
    world.insert_resource(crate::components::VatsState::default());
    world.insert_resource(crate::components::VatsClock(0.0));
    // VATS-PLAY-010 — the player's attack animations and the take playback is on.
    world.insert_resource(crate::components::VatsAttackClips::default());
    world.insert_resource(crate::components::VatsCameraModels::default());
    world.insert_resource(crate::components::VatsCameraRig::default());
    world.insert_resource(crate::components::VatsAttackTake::default());
    world.insert_resource(crate::components::ActorTimeOverrides::default());
    // VATS-PERK-002 — the action being played, for `GetVATSValue` (camera-path conditions).
    world.insert_resource(byroredux_scripting::vats_context::VatsActionContext::default());
    world.insert_resource(TotalTime(0.0));
    world.insert_resource(byroredux_core::ecs::resources::HardcoreMode::default());
    world.insert_resource(EngineConfig {
        debug_logging: debug_mode || cfg!(debug_assertions),
        ..Default::default()
    });
    world.insert_resource(DebugStats::default());
    // `engine.quit` flips this; `about_to_wait` performs the same orderly
    // shutdown the window close button uses. Pre-registered (not inserted
    // by the command) because console commands hold `&World` and can only
    // mutate existing resources.
    world.insert_resource(crate::app_events::GracefulExitRequested::default());
    // #3836 — caches the scene-wide EFFECT_SOFT answer so `build_render_data`
    // stops rescanning every Material and ParticleEmitter each frame. Absent
    // resource degrades to the old per-frame scan, so this is an optimisation,
    // not a requirement.
    world.insert_resource(crate::render::SceneEffectSoftCache::default());
    world.insert_resource(crate::fog::ApertureDustFloorApplied::default());
    // #2950 — `pool_regen_tick_system` needs BOTH `PoolRegenConfig`
    // (per-game: FO3/FNV install it with an ActionPoints lane on the first
    // cell load, #6350; Oblivion with its Fatigue/Magicka lanes through
    // `build_tes_pool_regen`, #7010/#7197) and this accumulator.
    // `try_resource_mut` does not default-insert, so leaving the accumulator to
    // the per-game install would have left the tick returning at its second
    // line forever — registered, declared in `sys.accesses`, and silently
    // dead. The accumulator is game-agnostic (`Default` + `Copy`, a single f32)
    // and a no-op while no config exists, so it is armed unconditionally here.
    world.insert_resource(byroredux_core::character::PoolRegenAccumulator::default());
    world.insert_resource(byroredux_core::ecs::ScratchTelemetry::default());
    // EX-08 / #2374 — cross-subsystem ownership accounting. `Telemetry` is the
    // latest sample (refreshed on the throttled stats cadence); `Tracker` holds
    // the soak baseline + per-cycle history and stays empty until an operator
    // runs `world.owners baseline`.
    world.insert_resource(byroredux_core::ecs::ImageHealth::default());
    // EX-10/11 / #2371 — exterior LOD residency coverage audit. Refreshed by
    // every `reconcile_lod_rings` call (`streaming_helpers.rs`); starts
    // `sampled = false` so `lod.coverage` reads PENDING before the first
    // reconcile (e.g. an interior-only session, which never streams LOD).
    world.insert_resource(byroredux_core::ecs::LodCoverageStats::default());
    // EX-10/11 item 7 / #2371 — adjacent-loaded-cell terrain-seam agreement
    // audit. Same refresh cadence and PENDING-before-first-sample posture
    // as `LodCoverageStats` immediately above.
    world.insert_resource(byroredux_core::ecs::TerrainSeamStats::default());
    // #7152 — TSD-4.1 terrain displacement patches: slot assignment, the
    // on/off switch and the last seam check `terrain.patches` prints.
    world.insert_resource(crate::terrain_patches::TerrainPatchState::default());
    world.insert_resource(byroredux_core::ecs::OwnershipTelemetry::default());
    world.insert_resource(byroredux_core::ecs::OwnershipTracker::new());
    world.insert_resource(byroredux_core::ecs::UpscalerTelemetry::default());
    world.insert_resource(byroredux_core::ecs::TextureResidencyTelemetry::default());
    world.insert_resource(byroredux_core::ecs::PendingUpscalerSwitch::default());
    world.insert_resource(SkinCoverageStats::default());
    world.insert_resource(byroredux_core::ecs::RtIntegrityStats::default());
    // RCG-DBG-003 — what `gi.cache` prints.
    world.insert_resource(byroredux_core::ecs::GiCacheStats::default());
    // HAIR-SHD-008 — what `hair.walk` prints.
    world.insert_resource(byroredux_core::ecs::HairWalkStats::default());
    // #3305 — shadow-mask census, published alongside RtIntegrityStats.
    world.insert_resource(byroredux_core::ecs::ShadowMaskCensus::default());
    // REND-#1451 — live attenuation tuning, read into the renderer
    // each frame and mutated by the `light.atten` console command.
    // Seed from the config `[defaults]` so a benched knee persists
    // across runs.
    let light_defaults = crate::game_profiles::load_launch_defaults();
    let mut light_tuning = crate::components::LightTuning::default();
    if let Some(knee) = light_defaults.light_atten_knee {
        light_tuning.knee_frac = knee.clamp(0.05, 1.0);
    }
    if let Some(legacy) = light_defaults.light_atten_legacy {
        light_tuning.legacy = legacy;
    }
    world.insert_resource(light_tuning);
    // VLM-SH-010 — the exterior haze floor (engine default), retuned live by `fog.haze`.
    let haze_floor = match std::env::var("BYRO_HAZE_FLOOR") {
        Ok(value) => crate::fog::ExteriorHazeFloor::from_env_value(&value).unwrap_or_else(|| {
            log::warn!(
                "BYRO_HAZE_FLOOR={value:?} is not `off` or `<base_per_m>[,<gain>]`; using the engine default"
            );
            crate::fog::ExteriorHazeFloor::DEFAULT
        }),
        Err(_) => crate::fog::ExteriorHazeFloor::DEFAULT,
    };
    world.insert_resource(haze_floor);
    // Stage 1 (RENDERING-PLAN.md) — color-pipeline tuning, mutated by the
    // `exposure` / `tonemap` console commands and pushed into the renderer
    // each frame. Defaults only: `App::new` re-seeds the auto/agx fields
    // from the parsed `RendererConfig` so the CLI flags survive the first
    // per-frame push.
    world.insert_resource(crate::components::ExposureTuning::default());
    world.insert_resource(crate::components::RenderDebugControl::default());
    // CPU-side per-frame timings — fence_wait / submit_present /
    // etc. Filled by the binary's RedrawRequested handler after
    // each `draw_frame` from the renderer's `FrameTimings`
    // struct. Surfaces the "GPU stall hidden from per-pass
    // timestamps" diagnostic the debug UI's Metrics panel
    // exposed at Phase 7.
    world.insert_resource(byroredux_core::ecs::CpuFrameTimings::default());
    // Per-system wall-time list (Phase 11). Filled by
    // `Scheduler::run` at the end of each invocation, sorted
    // desc. The egui Metrics panel renders the top entries
    // so the operator can see which ECS system dominates
    // `atw_scheduler_ms`.
    //
    // Deliberately NOT inserted unconditionally: the resource's
    // presence is what arms the scheduler's per-system tracker, so
    // inserting it here made every registered system pay an
    // `Instant::now()` + a shared-`Mutex` push every frame for a
    // consumer that samples at ≤ 2 Hz — defeating the #1647 gate
    // outright (PERF-D1-01 / #2166). `BYRO_PROFILE=1` arms it up
    // front for offline profiling runs; otherwise it is inserted
    // lazily by `App` the first time the F3 debug overlay opens.
    if std::env::var_os("BYRO_PROFILE").is_some() {
        world.insert_resource(byroredux_core::ecs::SchedulerSystemTimings::default());
    }
    // Debug-UI sampler state + the aggregated snapshot. Snapshot is
    // empty until `metrics_sample_system` fires its first tick
    // (~500 ms in), at which point CPU / RAM / VRAM / GPU pass
    // times are filled and refreshed at 2 Hz.
    world.insert_resource(MetricsState::default());
    world.insert_resource(MetricsSnapshot::default());
    // Debug-UI load queue. Always present so the debug-server's
    // `LoadNif` / `LoadInteriorCell` / `LoadExteriorCell`
    // handlers can push into it via `try_resource_mut` without
    // structurally inserting. Drained by `App::step_debug_loads`
    // between frames where `&mut World + &mut VulkanContext` are
    // both held.
    world.insert_resource(byroredux_core::ecs::PendingDebugLoadSlot::default());
    // Phase 5 — game profile registry. Loads
    // `assets/debug_profiles.toml` (engine-shipped defaults)
    // plus `~/.byroredux/profiles.toml` (per-user override).
    // Both files missing = empty registry, never an error.
    world.insert_resource(crate::game_profiles::load_default());
    world.insert_resource(byroredux_core::ecs::SelectedRef::default());
    world.insert_resource(InputState::default());
    world.insert_resource(ActionBindings::default());
    world.insert_resource(ActionState::default());
    world.insert_resource(InjectedKeyPulse::default());
    world.insert_resource(InjectedKeyHold::default());
    world.insert_resource(crate::commands::motion_trace::PlayerMotionTrace::default());
    world.insert_resource(InteractionState::default());
    world.insert_resource(InteractionTrace::default());
    // #3059 — reused per-frame scratch for `collect_candidates`'s
    // FxHashMap instead of reallocating one every frame the crosshair
    // path runs. `collect_candidates` also has a fresh-map fallback for
    // any world that skips this registration (bare test worlds).
    world.insert_resource(InteractionCandidateScratch::default());
    world.insert_resource(crate::combat::CombatState::default());
    // #3709 — per-combatant melee cooldown/blocking, split out of
    // CombatState (a Resource can only ever represent one combatant).
    world.register::<crate::components::Door>();
    world.register::<crate::combat::MeleeState>();
    // M65 (SNK-DET-001) — each detector's awareness of the player, written by the detection tick.
    world.register::<byroredux_core::ecs::components::Awareness>();
    world.insert_resource(crate::combat::PendingDeathReconciliations::default());
    world.insert_resource(crate::encumbrance::PlayerEncumbrance::default());
    // M47.2 — level-up skill points and perks, banked by grant_experience.
    world.register::<byroredux_core::character::LevelUpPoints>();
    world.register::<byroredux_core::character::SkillUseLevel>();
    // Player-spellcasting (PSC-RDY-001): the readied spell and the cast's session state.
    world.register::<byroredux_scripting::player_cast::ReadiedSpell>();
    // Player-archery (BOW-AMM-001): the equipped arrow type.
    world.register::<byroredux_core::ecs::components::EquippedAmmo>();
    world.init_resource::<byroredux_scripting::player_cast::CastState>();
    world.init_resource::<crate::bow::BowState>();
    // #7056 — the player's fall clock (transient).
    world.init_resource::<byroredux_core::character::FallTracker>();
    world.init_resource::<crate::skill_use_emit::StanceTimers>();
    world.init_resource::<crate::skill_use_emit::LevelNotices>();
    world.init_resource::<crate::oblivion_rest::RestSession>();
    // The engine worker pool (PRD worker-pool): the legacy specular-mask derivation is its first kind.
    world.init_resource::<crate::worker_pool::WorkerPool>();
    world.insert_resource(StringPool::new());
    // #1212 / D1-NEW-01 — FormIdPool is the intern table backing
    // `FormIdComponent` and `World::find_by_form_id`. Every
    // cell-loaded REFR's placement form-id interns through this
    // pool at spawn time so console (`prid <fid>`), debug-server,
    // and future Papyrus `ObjectReference` lookups all resolve.
    world.insert_resource(byroredux_core::form_id::FormIdPool::new());
    world.insert_resource(AnimationClipRegistry::new());
    world.insert_resource(crate::components::IdleClipCatalog::default());
    world.insert_resource(NameIndex::new());
    world.insert_resource(SubtreeCache::new());
    world.insert_resource(CellRootIndex::new());
    // #3817 — cinematic entities pending cell re-adoption after their
    // tether ended outside any loaded cell. Empty until a release fires.
    world.insert_resource(crate::components::CinematicReAdoption::default());
    world.insert_resource(byroredux_physics::PhysicsWorld::new());
    // M28.5 follow-up — engine-wide contact / KCC tunables. Owned
    // as a resource so a single edit propagates through every
    // collider spawn path (Path A NIF imports, character kinematic
    // capsule) and the KCC offset stays in lockstep. Defaults match
    // the pre-unification inline values.
    world.insert_resource(byroredux_physics::ContactConfig::default());
    // WATAL Phase 2 — engine-canonical water-physics constants
    // (buoyancy density ratio + submerged damping). Game-invariant: no
    // game's WATR authors physics params (docs/engine/watal.md §5.3), so
    // one default resource serves every game. The buoyancy phase of
    // `physics_sync_system` reads it; absent it falls back to the same
    // default, so this insert is the single source of truth.
    world.insert_resource(byroredux_physics::PhysicsWaterConstants::default());
    world.insert_resource(byroredux_physics::WaterContactScratch::default());
    world.insert_resource(crate::render::WaterDrawIndexScratch::default());
    world.insert_resource(byroredux_core::ecs::components::water::WaterDriftClock::default());
    // M44 Phase 1 — audio world. Init failure (no audio device,
    // CI, headless server) leaves the inner `AudioManager` as
    // `None` and every subsequent audio operation no-ops. Boot
    // never fails on a missing audio device.
    world.insert_resource(byroredux_audio::AudioWorld::new());
    let sound_failures = byroredux_audio::SoundFailures::default();
    world.insert_resource(byroredux_audio::SoundCache::with_failures(
        sound_failures.clone(),
    ));
    // #5148 — per-kind combat one-shot request counts, surfaced by
    // `combat.status` so the P2 smoke gate can tell a combat sound from the
    // footstep `combat.approach` provokes.
    world.insert_resource(crate::systems::CombatSoundRequests::default());
    // #5382 — dialogue voice decodes ride the byte-budgeted LRU, not
    // the process-lifetime `SoundCache`: the voices archive is an
    // open-ended keyspace (105k FNV candidates, ~0.19 MB PCM per voiced
    // second) that would otherwise grow resident memory without bound.
    world.insert_resource(byroredux_audio::VoiceSoundCache::with_budget_and_failures(
        byroredux_audio::VoiceSoundCache::DEFAULT_BUDGET_BYTES,
        sound_failures.clone(),
    ));
    world.insert_resource(sound_failures);
    // M44 Phase 3.5 — footstep config. `default_sound` is None
    // until/unless the cell loader (or a future asset-provider
    // hook) decodes a BSA-archived sound and stores it here.
    // Defaults are safe: `None` makes `footstep_system` no-op.
    world.insert_resource(FootstepConfig::default());
    world.insert_resource(WaterAudioConfig::default());
    // Wave 4 clutter impacts — defaults keep `impact_audio_system` a
    // no-op until content data (IPDS/IPCT decode) fills the map.
    world.insert_resource(ImpactConfig::default());
    world.insert_resource(WaterAudioState::default());
    // M44 Phase 3.5 / #932 — `footstep_system` reuses this Vec<Vec3>
    // scratch across frames instead of allocating a fresh one each
    // tick. Preallocated to capacity 32 to cover typical 5-10 NPC
    // walking case without re-growing.
    world.insert_resource(crate::components::FootstepScratch::default());
    world.insert_resource(crate::components::WaterDisturbanceScratch::default());
    // EX-16 item 5 (#2372) — persistent `--sounds-bsa` handle, shared by
    // FormID-driven REGN ambient dispatch AND the two one-off canonical-
    // path loads immediately below (#3776 — built first and shared rather
    // than each of the three re-parsing `args` on its own, which used to
    // mean the one-off loaders only ever saw the *first* `--sounds-bsa`
    // occurrence despite the flag being documented as repeatable). Empty
    // provider (no flag, or every occurrence failed to open) makes every
    // lookup a clean no-op.
    let sound_archives = crate::asset_provider::build_sound_archive_provider(args);
    // M44 Phase 3.5 — opportunistic footstep BSA load. Decodes the
    // canonical dirt-walk WAV and stashes the `Arc<StaticSoundData>` in
    // `FootstepConfig.default_sound`. Silently no-op when no
    // `--sounds-bsa` archive carries it.
    crate::asset_provider::try_load_default_footstep(&mut world, &sound_archives);
    crate::asset_provider::try_load_default_water_splash(&mut world, &sound_archives);
    world.insert_resource(sound_archives);
    // Game Music — the controller and its translation of the load order (`docs/engine/music.md`).
    crate::music::install(&mut world);
    // Process-lifetime cache of parsed-and-imported NIF scenes.
    // Persists across cell transitions so repeat visits don't re-
    // parse every clutter mesh. See #381.
    world.insert_resource(crate::cell_loader::NifImportRegistry::new());

    // #880 / CELL-PERF-02 — companion cache for the hierarchical
    // scene-import path used by NPC spawn (`load_nif_bytes_with_
    // skeleton`). Pre-fix every NPC re-parsed the same skeleton +
    // body + hand NIFs from BSA bytes (~280 redundant parses /
    // Megaton load). Different output shape from `CachedNifImport`
    // — that one is the flat-import variant for REFR placements;
    // this one carries the hierarchical `ImportedScene` with its
    // `nodes: Vec<ImportedNode>` so the bone hierarchy spawns
    // correctly.
    world.insert_resource(crate::scene_import_cache::SceneImportCache::new());

    // Pre-register component storages that the physics sync system
    // queries on the first frame (before anything has been inserted).
    world.register::<byroredux_physics::RapierHandles>();
    // #2873 — registration reads this to file a live actor's ragdoll-bone
    // colliders under `ACTOR_BONE_GROUP` so ground probes skip them. Must
    // exist before the first `collect_newcomers`, which spawns NPCs' bones
    // in the same frame the cell loads.
    world.register::<byroredux_physics::ActorBoneCollider>();
    world.register::<byroredux_physics::ActorColliderOwner>();
    // #6070 — queried by ragdoll activation / stand-up on every death.
    world.register::<crate::npc_spawn::FallbackActorCollider>();
    world.register::<byroredux_core::ecs::components::ActorVitals>();
    world.register::<byroredux_core::ecs::components::TimedRestorations>();
    world.register::<byroredux_core::ecs::components::EquippedWeapon>();
    // #3762 — a creature's authored `CREA.DATA.Damage`, read by
    // `combat::attack_damage`'s no-weapon arm. Registered beside
    // `EquippedWeapon` because they answer the same question.
    world.register::<byroredux_core::ecs::components::CreatureAttack>();
    // MQ101 scene CTDAs read actor death and authored CELL identity through
    // shared sparse components. Register them before any scene/cell exists so
    // condition evaluation safely sees the default alive/unowned state.
    world.register::<byroredux_core::ecs::components::Dead>();
    // #3159 — `Locked` must exist as a storage even when a session's cells
    // authored no XLOC, or the first scripted `Lock(..)` finds no storage to
    // write into and silently no-ops. The cell loader's insert is
    // conditional; this registration is not.
    world.register::<byroredux_core::ecs::components::Locked>();
    // P3 pickups — `pickup_loot` runs as a `&World` system and inserts the
    // `PickedUp` marker through the `query_mut` write guard, which no-ops
    // (`None`) until the storage exists. Pre-register, mirroring
    // `WaterContact`'s `query_mut::insert` note above.
    world.register::<crate::inventory::PickedUp>();
    // `crime::report_strike` marks an assaulted NPC through a `query_mut` write guard, which no-ops on an unregistered storage.
    world.register::<crate::crime::AssaultedByPlayer>();
    // #4991 — the third render-skip sink. Registered at boot for the same
    // reason as `PickedUp`, and so every world the render passes read has
    // the storage: an unregistered storage makes their `query` return None,
    // which records no lock-order edge into the marker at all.
    world.register::<crate::player_body::HiddenFirstPerson>();
    // #3299 — actor state carried across ordinary stream-tile eviction.
    world.insert_resource(crate::cell_loader::stream_snapshot::StreamStateSnapshots::default());
    world.insert_resource(crate::cell_loader::reference_state::PersistentReferenceStates::default());
    world.insert_resource(crate::cell_loader::leveled_actor::LeveledActorPicks::default());
    world.register::<byroredux_core::ecs::components::CellFormId>();
    // WATAL Phase 2 — pre-register `WaterContact` so the buoyancy phase's
    // `query_mut::<WaterContact>().insert(..)` succeeds the first time a
    // body enters water (mirrors the `RapierHandles` pre-register).
    world.register::<byroredux_core::ecs::components::water::WaterContact>();
    // M41.x ragdoll — pre-register so the `ragdoll` command's
    // `query_mut::insert` and the writeback system's queries return
    // `Some` even before any actor has been ragdolled.
    world.register::<byroredux_physics::Ragdoll>();
    world.register::<crate::ragdoll::RagdollTemplate>();
    world.register::<crate::ragdoll_pose::AuthoredRagdollPose>();
    world.register::<crate::npc_spawn::NpcEquipmentPart>();
    // P3 mid-life gear import — retained spawn bone map + body class, and
    // the equip→import handoff slot the GearImportLoader drains.
    world.register::<crate::npc_spawn::NpcSkeletonBones>();
    // #5095 — pre-baked PNAM head-part fallback markers (player.body count).
    world.register::<crate::npc_spawn::HeadPartRoot>();
    world.register::<crate::npc_spawn::ActorBodyClass>();
    world.register::<crate::npc_spawn::PendingGearImport>();
    world.register::<crate::npc_spawn::PendingGearRelease>();
    // P4 blocker 1 — the activation-driven dialogue topic selection.
    world.register::<crate::systems::npc_dialogue::NpcDialogueTopic>();
    world.insert_resource(crate::systems::npc_dialogue::DialogueSurfaceState::default());
    // #5367 Phase F — force-greet directives (Dialogue-procedure packages).
    world.register::<crate::systems::forcegreet::ForceGreetDirective>();
    world.register::<crate::systems::forcegreet::Greeted>();
    world.register::<crate::npc_spawn::loot_appearance::NpcLootAppearance>();
    world.register::<crate::npc_spawn::loot_appearance::NpcAppearanceHidden>();
    world.register::<crate::ragdoll::RagdollActive>();
    world.register::<crate::ragdoll::RetiredBodyRows>();
    // M44 Phase 3.5: pre-register footstep emitter storage so
    // `footstep_system`'s `query_mut::<FootstepEmitter>` returns
    // `Some` even before the first emitter is inserted (e.g. on
    // startup with no scene loaded).
    world.register::<crate::components::FootstepEmitter>();
    world.register::<crate::components::AnimationTarget>();
    world.register::<byroredux_core::animation::AnimationPlayer>();
    // `apply_playback_for` stores a behavior graph's blended pose (a locomotion
    // blend, a fading transition) as a stack through `query_mut`, which finds no
    // storage that was never registered and would drop the pose silently.
    world.register::<byroredux_core::animation::AnimationStack>();
    world.register::<byroredux_core::animation::RootMotionDelta>();
    world.register::<byroredux_core::animation::RootMotionYaw>();
    world.register::<crate::systems::GraphLocomotion>();
    world.register::<crate::systems::ConsoleWalk>();

    // M42 — pre-register the Sandbox marker storages so
    // `sandbox_seat_system`'s `query_mut::<Seated>().insert(...)` and the
    // `query::<SandboxBehavior>()` skip-scan resolve even before the first
    // actor spawns (the seat guard depends on `Seated` inserts landing).
    world.register::<byroredux_core::ecs::components::SandboxBehavior>();
    world.register::<byroredux_core::ecs::components::Seated>();
    // #5495 — stamped on creatures at spawn; both seat gates read it.
    world.register::<byroredux_core::ecs::components::CreatureActor>();
    // Claimant-owned seat reservations (pruned per cell-reference load) + the
    // per-cell sit clip handle (set at cell load where the archive provider
    // lives).
    world.insert_resource(crate::systems::projectiles::ActiveProjectiles::default());
    world.insert_resource(crate::systems::trap_hits::TrapContacts::default());
    world.insert_resource(crate::systems::archetype_idle::ArchetypeIdleSeen::default());
    world.insert_resource(crate::systems::story_events::StoryLocationMemo::default());
    world.insert_resource(crate::systems::random_conversation::RandomConversationState::default());
    world.insert_resource(crate::systems::dead_body::DeadBodyState::default());
    world.insert_resource(crate::systems::iron_sights::IronSightsState::default());
    world.insert_resource(crate::systems::mines::MineClock::default());
    world.insert_resource(crate::systems::mines::PendingMineHits::default());
    // Per-instance item state (an improved item's quality): saved with the world, and read by equip, the
    // inventory page and the improve action — created here, since nothing else does.
    world.init_resource::<byroredux_core::ecs::resources::ItemInstancePool>();
    world.insert_resource(crate::systems::attraction::AttractionState::default());
    world.insert_resource(byroredux_scripting::jail::JailEscapeWatch::default());
    world.insert_resource(crate::inventory::PendingDroppedItems::default());
    // The movie player's telemetry and its skip request (`video.status` / `video.skip`).
    world.insert_resource(crate::video::VideoStatus::default());
    world.insert_resource(crate::video::VideoControl::default());
    world.insert_resource(crate::crafting::ActiveCrafting::default());
    world.insert_resource(crate::crafting::CraftingRequest::default());
    world.insert_resource(crate::crafting::CraftingSession::default());
    world.insert_resource(crate::asset_provider::PendingActorGraphs::default());
    world.register::<crate::systems::archetype_idle::ArchetypeIdle>();
    world.insert_resource(crate::components::SeatReservations::default());
    // AIP-FLG-001 — the 24-hour blocks of Once Per Day packages.
    world.insert_resource(crate::npc_spawn::package_flags::PackageDayBlocks::default());
    world.insert_resource(crate::components::SandboxSitClip::default());
    world.insert_resource(crate::components::SleepEnterClips::default());
    world.insert_resource(crate::components::SneakReloadClips::default());
    // P3 — the inv.equip command's handoff queue, drained through the
    // native menu's canonical apply_action each frame.
    world.insert_resource(crate::inventory::PendingInventoryActions::default());
    world.init_resource::<crate::book_menu::BookMenu>();

    // M42.10 — pre-register the walk-playback storages + the per-cell
    // Skyrim walk-clip resource (populated at cell load where the archive
    // provider lives), so `npc_walk_animation_system`'s `query_mut::<
    // WalkAnimation>()` writes and the spawn-finalize resource read
    // resolve even before the first walking actor spawns.
    world.register::<crate::components::WalkAnimation>();
    world.register::<crate::components::WalkSpeed>();
    // VATS-LIMB-008: the dismemberment record the combat funnel writes a killing blow into.
    world.register::<byroredux_core::character::DismemberRecord>();
    world.register::<crate::components::WalkStuckTimer>();
    world.insert_resource(crate::components::SkyrimWalkClip::default());

    // M42.3 — pre-register the Wander marker + runtime-state storages so
    // `wander_system`'s `query::<WanderBehavior>()` skip-scan and
    // `query_mut::<WanderState>().insert(...)` resolve even before the
    // first wandering actor spawns.
    world.register::<byroredux_core::ecs::components::WanderBehavior>();
    world.register::<byroredux_core::ecs::components::WanderState>();

    // M42.4 — pre-register the Travel marker + runtime-state + terminal
    // storages so `travel_system`'s `query::<TravelBehavior>()` skip-scan,
    // `query_mut::<TravelState>().insert(...)`, and
    // `query_mut::<Traveled>().insert(...)` resolve even before the first
    // traveling actor spawns.
    world.register::<byroredux_core::ecs::components::TravelBehavior>();
    world.register::<crate::systems::PackageAnchorOverride>();
    world.register::<byroredux_core::ecs::components::TravelState>();
    world.register::<byroredux_core::ecs::components::Traveled>();
    // XCT-ROUTE-001 (#6853) — a traveler's chosen load door toward another
    // space; `travel_system` inserts it through `query_mut`.
    world.register::<crate::cell_loader::relocated::CrossSpaceHop>();
    // XCT-ROUTE-008 — the door fade `door_fade_system` runs. It draws through
    // `AnimatedAlpha` (`query_mut`), as `SetActorAlpha` does: that storage was
    // otherwise created only when an alpha-animated clip first inserted it, so
    // until then a fade ramped nothing (#6923).
    world.register::<crate::cell_loader::relocated::DoorFade>();
    world.register::<byroredux_core::ecs::components::AnimatedAlpha>();
    // The routing graph cache and the Unroutable reasons `actor.where` reads.
    world.init_resource::<crate::cell_loader::relocated::TravelIndex>();
    world.init_resource::<crate::systems::npc_dialogue::FollowUpTopics>();
    world.init_resource::<crate::cell_loader::relocated::TravelReports>();

    // M42.5 — pre-register the Follow marker + runtime-state storages so
    // `follow_system`'s `query::<FollowBehavior>()` skip-scan and
    // `query_mut::<FollowState>().insert(...)` resolve even before the
    // first following actor spawns.
    world.register::<byroredux_core::ecs::components::FollowBehavior>();
    world.register::<byroredux_core::ecs::components::FollowState>();

    // M42.6 — pre-register the Escort marker + runtime-state + terminal
    // storages so `escort_system`'s `query::<EscortBehavior>()` skip-scan,
    // `query_mut::<EscortState>().insert(...)`, and
    // `query_mut::<Escorted>().insert(...)` resolve even before the first
    // escorting actor spawns.
    world.register::<byroredux_core::ecs::components::EscortBehavior>();
    world.register::<byroredux_core::ecs::components::EscortState>();
    world.register::<byroredux_core::ecs::components::Escorted>();

    // M42.7 — pre-register the Guard marker + runtime-state storages so
    // `guard_system`'s `query::<GuardBehavior>()` skip-scan and
    // `query_mut::<GuardState>().insert(...)` resolve even before the
    // first guarding actor spawns.
    world.register::<byroredux_core::ecs::components::GuardBehavior>();
    world.register::<byroredux_core::ecs::components::GuardState>();
    // M42 — FleeNotCombat marker (stateless, so no companion storage).
    world.register::<byroredux_core::ecs::components::FleePackageBehavior>();
    // M42 — Ambush's hostility gate (its wait runs on Guard's storages).
    world.register::<byroredux_core::ecs::components::AmbushBehavior>();
    // M42 — Find: the package and its run's progress.
    world.register::<byroredux_core::ecs::components::FindPackageBehavior>();
    world.register::<byroredux_core::ecs::components::FindProgress>();
    // M42 — UseWeapon marker + its one-shot guard.
    world.register::<byroredux_core::ecs::components::UseWeaponPackageBehavior>();
    world.register::<byroredux_core::ecs::components::UseWeaponPackageStarted>();

    // M42 — pre-register the Eat/Sleep marker + walk-state storages so
    // `eat_sleep_system`'s `query::<EatBehavior>()`/`query::<SleepBehavior>()`
    // skip-scans and `query_mut::<EatSleepState>().insert(...)` resolve
    // even before the first dining/sleeping actor spawns.
    world.register::<byroredux_core::ecs::components::EatBehavior>();
    world.register::<byroredux_core::ecs::components::SleepBehavior>();
    world.register::<byroredux_core::ecs::components::EatSleepState>();
    // #5391 — stamped at NPC spawn; the "near editor location" anchor.
    world.register::<byroredux_core::ecs::components::EditorPlacement>();
    // M42.8 — pre-register the Patrol marker + runtime-state storages so
    // `patrol_system`'s `query::<PatrolBehavior>()` skip-scan and
    // `query_mut::<PatrolState>().insert(...)` resolve even before the
    // first patrolling actor spawns.
    world.register::<byroredux_core::ecs::components::PatrolBehavior>();
    world.register::<byroredux_core::ecs::components::PatrolState>();
    world.register::<crate::components::AmbientPackageRuntime>();
    // #7233 — the leaf a running tree package installed, written by `ambient_ai_package_system`.
    world.register::<crate::npc_spawn::ai_package::TreeLeafRun>();
    world.register::<crate::systems::random_conversation::ConversationHold>();
    world.register::<crate::systems::mines::ArmedMine>();
    world.register::<crate::systems::mines::SpentMine>();
    world.register::<crate::components::IdleResume>();
    world.register::<crate::systems::knockdown::KnockedDown>();
    world.register::<crate::systems::flee::FleeState>();
    world.register::<crate::systems::script_requests::UseWeaponRun>();
    world.register::<byroredux_scripting::AiSuspended>();
    world.init_resource::<crate::systems::script_requests::ScriptAlphaApplied>();
    world.init_resource::<crate::systems::script_requests::ScriptRequestLog>();
    // The character-creation screens scripts open, and the body rebuild a changed sex or race asks for.
    world.init_resource::<crate::chargen::ChargenSession>();
    world.init_resource::<crate::player_body::PlayerBodyRebuildRequest>();
    world.init_resource::<crate::combat::ChargenWatch>();
    world.init_resource::<crate::systems::magic_shader::ShaderTintRestore>();
    // ObScript `GetDetected`: the sight test the hostility pass uses.
    world.insert_resource(byroredux_scripting::SightQuery(crate::detection::detects));
    world.insert_resource(byroredux_scripting::SwimQuery(crate::systems::actor_is_swimming));
    // M47.3 — the other state ObScript commands ask the engine about (sight, camera, menus, the reticle, traps).
    crate::systems::script_queries::install(&mut world);
    // #6573 — `Faction.SendPlayerToJail` hands the player's inventory to the evidence chest through this, loaded
    // or parked, and takes goods only from what it reports as landed.
    world.insert_resource(byroredux_scripting::jail::EvidenceChestDeposit(
        crate::cell_loader::reference_state::deposit_into_reference,
    ));
    // #4816 — `faction_hostility_system` inserts it through a `query_mut`
    // guard, which cannot create a storage.
    world.register::<crate::systems::AmbientEngagement>();

    // #3319 — EX-16 item 3 Phase 3/4: the single-tile NAVM path cache. Every
    // pathed procedure reads it via `query::<NavPath>()` and writes it via
    // `query_mut::<NavPath>().insert(...)`, and BOTH bail to `None` on a
    // storage that was never registered (`World::query`/`query_mut` open with
    // `self.storages.get(&type_id)?`). Without this line the cache is inert in
    // every shipped build — silently, because the write site is an
    // `if let Some(..)` — so all six pathed procedures re-ran a full A* plus a
    // ~10.6k-triangle localize scan every tick instead of once per goal.
    //
    // `NavmeshTile` needs no equivalent line: it is inserted through
    // `&mut World` (`components::spawn_navmesh_tiles`), which creates its
    // storage on first insert. `NavPath` is only ever inserted through a
    // `query_mut` guard, which cannot.
    world.register::<crate::components::NavPath>();

    // Register scripting component storages.
    byroredux_scripting::register(&mut world);
    // #4416 — the IMAD composition's base grade; identity until a cell or
    // an exterior weather publishes one.
    world.insert_resource(byroredux_scripting::ImageSpaceBase::default());

    // M47.0 Phase 2 — the SCPT `editor_id` → spawner map consulted by
    // `attach_scpt_script` (the pre-Skyrim `SCRI` → `SCPT` →
    // `ScriptRegistry` Obscript path) on every cell load.
    //
    // #2191 — boot no longer seeds it with `papyrus_demo::
    // register_spawners`. That hardcoded registration bound exactly one
    // entry, `defaultRumbleOnActivate`, which M47.2 Phase 0 superseded:
    // `translate::recognizers::rumble` now promotes the same script
    // dynamically off its decompiled `.pex` / parsed `.psc`. The static
    // entry was also provably unreachable — the only route into this
    // registry is an `SCRI`-sourced form id, a sub-record Skyrim+
    // records don't carry, and `defaultRumbleOnActivate` is a
    // Skyrim-era Papyrus script that never appears as an `SCPT`
    // editor_id in Oblivion/FO3/FNV content.
    //
    // The resource itself stays: it is the extension point the
    // pre-Skyrim path resolves against (and `attach_scpt_script` logs
    // an error when it is absent), so downstream crates shipping
    // Obscript translations still have somewhere to register. It is
    // simply empty until the M47.2 `SCTX` Obscript recognizer lands.
    let script_registry = byroredux_scripting::ScriptRegistry::new();
    log::info!(
        "ScriptRegistry initialised with {} editor_id mappings",
        script_registry.len()
    );
    world.insert_resource(script_registry);

    // SDK Phase 3 — engine-owned executable-extension host. A missing or
    // rejected runtime disables code extensions without preventing content or
    // the base engine from starting; the slot retains the attributed reason
    // for future debug/UI reporting.
    let extension_host = crate::extensions::ExtensionHostSlot::initialize_default();
    if let Some(error) = extension_host.init_error() {
        log::error!("executable extension host is disabled: {error}");
    }
    world.insert_resource(extension_host);
    world.insert_resource(crate::extensions::SessionEventQueue::default());

    world
}

#[cfg(test)]
mod ai_storage_registration_tests {
    //! #3319 — every AI runtime-state component the package systems write
    //! through a `query_mut::<T>()` guard MUST be pre-registered in
    //! `build_world`.
    //!
    //! `World::query`/`query_mut` both open with
    //! `self.storages.get(&type_id)?`, so an unregistered storage makes the
    //! read return `None` and the write site — always an `if let Some(..)` —
    //! do nothing at all. There is no panic and no log: the feature is just
    //! silently inert. That is exactly how `NavPath` shipped dead, with all
    //! eight of its NavPath registration calls sitting inside
    //! `#[cfg(test)]` blocks where they only ever made the tests pass.
    //!
    //! A component inserted through `&mut World` (like `NavmeshTile`, via
    //! `spawn_navmesh_tiles`) creates its own storage and is deliberately not
    //! on this list.
    //!
    //! Static source check, matching this file's existing `include_str!`
    //! convention: the live boot path wants a Vulkan device and on-disk game
    //! data, which is out of `cargo test` scope.

    const BOOT_SRC: &str = crate::boot::SOURCES;

    /// Components written via `query_mut` by
    /// `systems/{sandbox,wander,travel,follow,escort,guard,patrol,walk_anim}.rs`,
    /// excluding the engine-wide ones (`Transform`, `GlobalTransform`,
    /// `AnimationPlayer`) that other subsystems already register.
    const AI_WRITE_STORAGES: &[&str] = &[
        "Seated",
        "WanderState",
        "WalkAnimation",
        "WalkStuckTimer",
        "TravelState",
        "Traveled",
        "CrossSpaceHop",
        // XCT-ROUTE-008 — `door_fade_system` (`cell_loader/relocated.rs`) and
        // `SetActorAlpha` (`systems/script_requests.rs`) write these (#6923).
        "DoorFade",
        "AnimatedAlpha",
        "FollowState",
        "EscortState",
        "Escorted",
        "GuardState",
        "PatrolState",
        "NavPath",
    ];

    #[test]
    fn every_ai_query_mut_storage_is_pre_registered_in_build_world() {
        // Only look at `build_world`'s body, so a `register::<T>()` inside
        // some test module elsewhere in this file cannot satisfy the check.
        // `split` hands back everything after build_world's opening line —
        // including this very test module further down the file. Truncate at
        // the first `#[cfg(test)]` so a `register::<T>()` written in a test
        // (or quoted in a doc comment) cannot satisfy the check; that is the
        // precise mistake #3319 was about in the first place.
        let after_fn = BOOT_SRC
            .split("pub(crate) fn build_world")
            .nth(1)
            .expect("build_world must exist in boot/world.rs");
        let build_world = byroredux_core::source_scan::production_text_or_whole(after_fn);

        // Collect the *actual* `register::<Path::To::T>()` calls and reduce
        // each to its final path segment. Substring matching is not good
        // enough here: this module's own doc comment mentions
        // `query_mut::<NavPath>()`, which a naive `::NavPath>()` search
        // would happily accept as proof of registration.
        let registered: Vec<&str> = build_world
            .match_indices("register::<")
            .filter_map(|(i, _)| {
                let rest = &build_world[i + "register::<".len()..];
                let end = rest.find(">()")?;
                Some(rest[..end].rsplit("::").next().unwrap_or(""))
            })
            .collect();

        for component in AI_WRITE_STORAGES {
            assert!(
                registered.contains(component),
                "build_world does not pre-register `{component}`, but an AI system \
                 writes it through `query_mut::<{component}>()`. An unregistered \
                 storage makes that write silently do nothing — see #3319, where \
                 NavPath shipped inert for exactly this reason."
            );
        }
    }
}
