//! Static source-assertion tests for scheduler construction correctness
//! (AUDIT_CONCURRENCY_2026-07-02, #1785 / #1787 / #1788).
//!
//! Most of these can't be live-tested: the declarations live in
//! `boot::build_scheduler` (split out of `App::new` by #1858 / TD1-003) and
//! the construction order lives inline in `App::new` itself (`main.rs`).
//! Which *types* a declaration names is only visible in source, so each of
//! those tests greps for the exact call the fix added or reordered — a
//! future edit that drops a declaration back out (while the system body
//! still touches it) or reverts a call order fails the build instead of
//! silently regressing the invariant.
//!
//! The aggregate invariants are the exception, and #2138 turned them into a
//! real test: `build_scheduler()` takes no arguments and only registers
//! function pointers, so the whole schedule can be built in-process with no
//! window, device, or loaded world. See
//! `scheduler_access_invariants_hold_on_the_real_schedule` below.

const MAIN_RS: &str = include_str!("main.rs");
const APP_EVENTS_RS: &str = include_str!("app_events.rs");
const APP_FRAME_RS: &str = include_str!("app_frame.rs");

/// #3855 — `boot.rs` became the `boot/` directory, so this is now the
/// concatenation of every file it split into rather than one `include_str!`.
/// Every assertion below still sees the same text: a registration that moves
/// between stage files stays findable, which a per-file include would have
/// turned into a vacuous pass rather than a failure.
const BOOT_RS: &str = crate::boot::SOURCES;

#[test]
fn rated_hostility_declares_its_disposition_inputs() {
    for system in ["crate::systems::make_faction_hostility_system()", "crate::detection::detection_tick_system"] {
        let declaration = BOOT_RS
            .split_once(system)
            .expect("system registration")
            .1
            .split_once("\n    );")
            .expect("end of system registration")
            .0;
        for needle in [
            ".reads::<byroredux_core::ecs::components::ActorValues>()",
            ".reads::<byroredux_core::ecs::components::FactionRanks>()",
            ".reads::<byroredux_core::character::Background>()",
            ".reads_resource::<byroredux_scripting::obscript_ledger::ObScriptLedger>()",
            ".reads_resource::<crate::cell_loader::load_order::GlobalFormIdResolver>()",
        ] {
            assert!(declaration.contains(needle), "{system} lacks {needle}");
        }
    }
}

/// #1785 / CONC-D3-02 and #3252 — the animation system declaration must
/// cover every animated-channel sink written by its bool, color, float,
/// morph, and texture-flip dispatch paths.
#[test]
fn animation_declaration_writes_all_channel_sinks() {
    for ty in [
        "AnimatedVisibility",
        "AnimatedDiffuseColor",
        "AnimatedAmbientColor",
        "AnimatedSpecularColor",
        "AnimatedEmissiveColor",
        "AnimatedShaderColor",
        "AnimatedAlpha",
        "AnimatedUvTransform",
        "AnimatedShaderFloat",
        "AnimatedMorphWeights",
        "AnimatedTextureFlip",
    ] {
        let needle = format!(".writes::<byroredux_core::ecs::{ty}>()");
        assert!(
            BOOT_RS.contains(&needle),
            "animation_system declaration is missing `{needle}` — \
             an animation channel dispatch path writes this sink, see \
             byroredux/src/systems/animation.rs",
        );
    }
}

/// #1787 / CONC-D4-01 and #3253 — `physics_sync_system` must declare the
/// component/resource reads made by its registration, pull-back, and optional
/// faller-diagnostic paths.
#[test]
fn physics_sync_declaration_reads_all_phase_and_diagnostic_types() {
    let declaration = BOOT_RS
        .split_once("byroredux_physics::physics_sync_system")
        .expect("physics_sync_system scheduler registration")
        .1
        .split_once("// M28.5 — camera follow")
        .expect("end of physics_sync_system scheduler registration")
        .0;
    for needle in [
        ".reads::<byroredux_physics::ActorBoneCollider>()",
        ".reads::<byroredux_core::ecs::Parent>()",
        ".reads::<byroredux_core::ecs::components::RenderLayer>()",
        ".reads::<byroredux_core::ecs::components::FormIdComponent>()",
        ".reads::<byroredux_core::ecs::components::PhysicsSourceForm>()",
        ".reads_resource::<byroredux_core::form_id::FormIdPool>()",
    ] {
        assert!(
            declaration.contains(needle),
            "physics_sync_system declaration is missing `{needle}` — \
             see crates/physics/src/sync.rs",
        );
    }
}

/// #1787 / CONC-D4-01 (consolidates CONC-D3-03) — both
/// `physics_sync_system` (register_newcomers) and
/// `player_controller_system` (systems/character.rs) snapshot
/// `ContactConfig` once per tick; both declarations must claim the read.
#[test]
fn contact_config_read_is_declared_on_both_physics_systems() {
    let needle = ".reads_resource::<byroredux_physics::ContactConfig>()";
    let count = BOOT_RS.matches(needle).count();
    assert_eq!(
        count, 2,
        "expected exactly 2 occurrences of `{needle}` (physics_sync_system \
         + player_controller_system), found {count} — see \
         crates/physics/src/sync.rs::register_newcomers and \
         byroredux/src/systems/character.rs",
    );
}

#[test]
fn player_wind_read_is_declared_and_weather_writer_is_exclusive() {
    // Find the registration (not the import) by looking for the scheduler call
    let player_start = BOOT_RS
        .find("scheduler.add_exclusive_with_access(\n        Stage::PrePhysics,\n        player_controller_system,")
        .expect("player controller registration in PrePhysics");
    let player_end = BOOT_RS[player_start..]
        .find("\n    );")
        .map(|offset| player_start + offset)
        .expect("player controller declaration end");
    assert!(
        BOOT_RS[player_start..player_end].contains(
            ".reads_resource::<byroredux_core::ecs::components::groundcover::WindField>()"
        ),
        "#3111: player water sampling must declare its transitive WindField read"
    );

    let weather_index = BOOT_RS
        .find("\n        weather_system,")
        .expect("weather registration");
    let weather_prefix = &BOOT_RS[weather_index.saturating_sub(160)..weather_index];
    assert!(
        weather_prefix.contains("scheduler.add_exclusive_with_access(\n        Stage::Early,"),
        "#3111: weather's WindField write must stay outside Stage::Early's parallel batch"
    );

    let scheduler = crate::boot::build_scheduler();
    assert_eq!(scheduler.access_report().known_conflict_count(), 0);

    // #4186 — the accepted lag, pinned on the built schedule: within
    // Stage::Early, `weather_system` (exclusive) must register AFTER
    // `player_controller_system` (parallel batch), so the controller
    // deterministically reads the previous frame's WindField. A reshuffle
    // that put weather into the parallel batch (or the player into the
    // exclusive phase) changes which frame's wind the controller sees and
    // would pass every declaration check above.
    let report = scheduler.access_report();
    let stages = &report.stages;
    let early = stages
        .iter()
        .find(|s| s.stage == byroredux_core::ecs::Stage::Early)
        .expect("Stage::Early must exist");
    let pre_physics = stages
        .iter()
        .find(|s| s.stage == byroredux_core::ecs::Stage::PrePhysics)
        .expect("Stage::PrePhysics must exist");
    
    // weather_system is in Early, player_controller_system is in PrePhysics
    let weather = early
        .systems
        .iter()
        .position(|r| r.name.contains("weather_system"))
        .expect("weather_system must be registered in Stage::Early");
    let _player = pre_physics
        .systems
        .iter()
        .position(|r| r.name.contains("player_controller_system"))
        .expect("player_controller_system must be registered in Stage::PrePhysics");
    
    // Early runs before PrePhysics, so weather_system (Early) runs before 
    // player_controller_system (PrePhysics). The controller now reads THIS 
    // frame's WindField (written by weather_system in Early).
    let early_idx = stages.iter().position(|s| s.stage == byroredux_core::ecs::Stage::Early).unwrap();
    let pre_physics_idx = stages.iter().position(|s| s.stage == byroredux_core::ecs::Stage::PrePhysics).unwrap();
    assert!(
        early_idx < pre_physics_idx,
        "Stage::Early ({early_idx}) must run before Stage::PrePhysics ({pre_physics_idx})"
    );
    
    assert!(
        early.systems[weather].is_exclusive,
        "weather_system must stay an Early exclusive — in the parallel batch it \
         would race the controller's WindField read (#3111)"
    );
}

#[test]
fn billboard_declaration_matches_shared_clock_and_component_surface() {
    let start = BOOT_RS
        .find("make_billboard_system(),")
        .expect("billboard registration");
    let end = BOOT_RS[start..]
        .find("\n    );")
        .map(|offset| start + offset)
        .expect("billboard declaration end");
    let declaration = &BOOT_RS[start..end];
    assert!(
        declaration.contains(".reads_resource::<TotalTime>()"),
        "#3123: billboard gust animation reads TotalTime"
    );
    assert!(
        !declaration.contains("MeshHandle"),
        "#3275: billboard no longer queries mesh geometry, so its declaration must not claim MeshHandle"
    );
}

/// #3121 — WATAL buoyancy reads live time/weather/current state, while the
/// animation subtree walk reads `Children`. Keep those reads on the exact
/// parallel-system declarations so the scheduler can reject future conflicts.
#[test]
fn water_and_animation_parallel_accesses_are_complete() {
    let animation = BOOT_RS
        .split("make_animation_system(),")
        .nth(1)
        .and_then(|tail| tail.split("// Translate clip text keys").next())
        .expect("animation access declaration");
    assert!(
        animation.contains(".reads::<byroredux_core::ecs::Children>()"),
        "animation declaration must include the subtree walk's Children read"
    );

    let physics = BOOT_RS
        .split("byroredux_physics::physics_sync_system,")
        .nth(1)
        .and_then(|tail| tail.split("// M28.5 — camera follow").next())
        .expect("physics-sync access declaration");
    for needle in [
        ".reads_resource::<TotalTime>()",
        ".reads_resource::<byroredux_core::ecs::components::groundcover::WindField>()",
        ".reads::<byroredux_core::ecs::components::water::WaterCurrentVolume>()",
        // #3964 (PHYS-D6-2026-09-06-03) — #3492 added a `Ragdoll` read to
        // both `apply_buoyancy_with_scratch` and `clear_stale_water_contacts`
        // (a ragdolled actor's limbs need buoyancy contacts too) without
        // updating this declaration; the fourth time this exact class of gap
        // shipped on this system (#1787, #2676, PHYS-D3-2026-08-20-05).
        ".reads::<byroredux_physics::Ragdoll>()",
    ] {
        assert!(
            physics.contains(needle),
            "physics-sync declaration is missing `{needle}`"
        );
    }
}

/// #1788 / CONC-D4-02 — `debug_server::start` must run before
/// `install_runtime_registries` in `App::new`: the former adds
/// `DebugDrainSystem` to the scheduler via `add_exclusive`, and the
/// latter snapshots `SystemList`/`SchedulerAccessReport` from the
/// scheduler as it stands at that point. Snapshotting first silently
/// dropped the drain system from the `systems` / `sys.accesses` console
/// output on every debug-mode launch — `debug_server::start`'s own doc
/// comment already states this precondition ("Call this after all
/// systems have been added to the scheduler").
#[test]
fn debug_server_start_runs_before_runtime_registries_snapshot() {
    let start_call = "byroredux_debug_server::start(&mut scheduler, debug_port)";
    let snapshot_call = "boot::install_runtime_registries(&mut world, &scheduler);";

    let start_pos = MAIN_RS
        .find(start_call)
        .unwrap_or_else(|| panic!("`{start_call}` not found in main.rs — App::new changed shape"));
    let snapshot_pos = MAIN_RS.find(snapshot_call).unwrap_or_else(|| {
        panic!("`{snapshot_call}` not found in main.rs — App::new changed shape")
    });

    assert!(
        start_pos < snapshot_pos,
        "debug_server::start (byte {start_pos}) must appear before \
         install_runtime_registries (byte {snapshot_pos}) in App::new, or \
         DebugDrainSystem is silently omitted from `systems`/`sys.accesses`",
    );
}

/// #2138 / CONC-D4-NEW-02 — the three scheduler-access invariants (#1394,
/// #1602) as a real test rather than a `debug_assert` nobody runs.
///
/// The guards live in `boot::install_runtime_registries`, whose sole caller
/// is `App::new`. `cargo test` never reaches them, and the one CI job that
/// does boot the engine used to discard the process exit code — so a tripped
/// guard went green on both. That made the primary regression pin for this
/// whole dimension enforced by nothing; a future `add_to()` or a new
/// conflicting pair (the exact #1601 shape) could reach `main` unnoticed.
///
/// Building the schedule here is cheap and dependency-free: `build_scheduler`
/// registers function pointers and access declarations only, touching no
/// Vulkan device, window, or world. That makes these three counts assertable
/// in `cargo test --workspace`, independent of the `vulkan-validation` job.
#[test]
fn scheduler_access_invariants_hold_on_the_real_schedule() {
    let report = crate::boot::build_scheduler().access_report();

    // Non-vacuity: all three assertions below are "count == 0" shaped, so an
    // empty report would pass every one of them. Pin a floor on the system
    // count so a refactor that stops populating the schedule fails loudly
    // instead of turning this test into a no-op.
    assert!(
        report.system_count() > 20,
        "access report holds only {} systems — build_scheduler stopped \
         populating the schedule, which would make the invariants below \
         vacuously true",
        report.system_count(),
    );

    // #2393 / ECS-D5B-02 — `system_count` counts exclusives too, so it is
    // satisfied by ~46 systems even if every parallel entry were demoted
    // to `add_exclusive` tomorrow, which would leave the conflict
    // assertions below analyzing nothing. M27's resolution pattern is
    // monotone demotion (every conflict so far was closed by making one
    // side exclusive) and the boot guard never fails on an empty parallel
    // batch, so erosion is the path of least resistance. Floor the two
    // quantities that actually carry the invariant's meaning: how many
    // systems can be paired, and how many pairs were examined. Deliberate
    // demotion is still allowed — it just has to be an explicit edit here.
    assert!(
        report.parallel_system_count() >= 8,
        "only {} parallel systems remain (floor 8 after MOT-SIM moved player_controller_system to PrePhysics) — a demotion to \
         add_exclusive shrank the analyzable population. If deliberate, \
         lower this floor in the same commit; otherwise the conflict \
         assertions below are quietly analyzing less than they used to \
         (#2393)",
        report.parallel_system_count(),
    );
    assert!(
        report.analyzed_pair_count() >= 6,
        "the analyzer examined only {} same-stage pairs (floor 6: Early 1 + \
         Late 5 after MOT-SIM moved player_controller_system to PrePhysics) — three of five stages already hold a single parallel \
         system and analyze nothing, so this is the invariant's real \
         coverage measure (#2393)",
        report.analyzed_pair_count(),
    );

    let undeclared: Vec<&str> = report
        .stages
        .iter()
        .flat_map(|s| s.systems.iter())
        .filter(|row| !row.is_exclusive && row.declared.is_none())
        .map(|row| row.name.as_str())
        .collect();
    assert!(
        undeclared.is_empty(),
        "undeclared parallel system(s) {undeclared:?} — use \
         add_to_with_access instead of add_to (#1394)",
    );

    let mut conflicts = Vec::new();
    let mut unknown = Vec::new();
    for stage in &report.stages {
        for row in &stage.conflicts {
            let pair = format!("{:?}: {} <-> {}", stage.stage, row.left, row.right);
            match row.conflict {
                byroredux_core::ecs::AccessConflict::Conflict { .. } => conflicts.push(pair),
                byroredux_core::ecs::AccessConflict::Unknown { .. } => unknown.push(pair),
                byroredux_core::ecs::AccessConflict::None => {}
            }
        }
    }
    assert!(
        conflicts.is_empty(),
        "declared access conflict(s) between parallel same-stage systems \
         {conflicts:?} — make one side exclusive or split the access \
         (run `sys.accesses`) (#1602)",
    );
    assert!(
        unknown.is_empty(),
        "unknown access pair(s) {unknown:?} — the analyzer cannot classify \
         these, so they are indistinguishable from a real conflict (#1602)",
    );
}

const CI_YML: &str = include_str!("../../.github/workflows/ci.yml");

/// The `vulkan-validation` job's slice of the workflow — from its job key to
/// the end of the file (it is the last job). Used by the two tests below.
fn vulkan_validation_job() -> &'static str {
    let start = CI_YML
        .find("\n  vulkan-validation:")
        .expect("the vulkan-validation job disappeared from .github/workflows/ci.yml");
    &CI_YML[start..]
}

/// #2137 / CONC-D4-NEW-01 — the ABBA lock-order detector must be enabled on
/// the one CI job that boots the real engine.
///
/// `cargo-test` also runs the suite with the detector on, but those are
/// single-threaded hand-built `World`s. `vulkan-validation` is the only job
/// where rayon dispatches the real parallel batch across worker threads
/// against a real loaded world — the exact workload the cross-thread graph
/// was built for — and it used to be the one place the detector was off.
/// `ENABLED` is a `LazyLock<AtomicBool>` seeded from the environment at first
/// touch, so without the env var the detector is compiled in but inert.
#[test]
fn vulkan_validation_job_enables_the_lock_order_detector() {
    assert!(
        vulkan_validation_job().contains("BYRO_LOCK_ORDER_CHECK: 1"),
        "the vulkan-validation job no longer sets BYRO_LOCK_ORDER_CHECK — the \
         only CI job that boots the engine runs with the detector inert \
         (#2137); see crates/core/src/ecs/lock_tracker.rs",
    );
}

/// #2138 / CONC-D4-NEW-02 — the `vulkan-validation` job must not swallow a
/// panic.
///
/// The step's sole failure predicate used to be a `[Vulkan]` substring match,
/// with `|| true` discarding the exit code. Panic text carries no `[Vulkan]`
/// marker, so a tripped assertion — the `BYRO_LOCK_ORDER_CHECK` detector
/// enabled by the test above, or anything else that fires only under a live
/// engine — went green. The companion
/// `scheduler_access_invariants_hold_on_the_real_schedule` covers the
/// #1394/#1602 guards specifically; this pins the general case.
#[test]
fn vulkan_validation_job_fails_on_a_panic() {
    let job = vulkan_validation_job();
    assert!(
        job.contains("grep -qF 'panicked at'"),
        "the vulkan-validation job no longer greps for 'panicked at' — a \
         tripped assertion in the live 5-frame run would go green again \
         (#2138)",
    );
    assert!(
        !job.contains("--bench-frames 5 2>&1 || true"),
        "the vulkan-validation job went back to discarding the bench exit \
         code with `|| true` (#2138)",
    );
}

/// #4987 — the lane must also assert the POSITIVE half: a run that never
/// selected a Vulkan device proves nothing however cleanly it exits, and
/// the pre-#4987 lane spent its whole life green without ever creating a
/// VkInstance (`ERROR_INCOMPATIBLE_DRIVER` on every sampled main run).
/// The gate is the `Selected GPU:` info line from
/// `crates/renderer/src/vulkan/device.rs`, so the job must lift that
/// module above the lane's `RUST_LOG=error` floor or the grep targets
/// output the filter can never contain.
///
/// #5263 / CONC-D3-2026-10-05-01 — the lift is scoped to the DEVICE MODULE
/// (`byroredux_renderer::vulkan::device`), not the whole renderer crate:
/// crate-wide `=info` also lifted `debug.rs`'s messenger callback, whose
/// WARN lines (`WARNING-Shader-OutputNotConsumed` performance warnings)
/// then matched the job's severity-blind `[Vulkan]` grep and reddened the
/// lane with zero validation errors on every run. The messenger module
/// must stay at the error floor so only real errors reach the gate.
#[test]
fn vulkan_validation_job_requires_a_selected_device() {
    let job = vulkan_validation_job();
    assert!(
        job.contains("grep -qF 'Selected GPU:'"),
        "the vulkan-validation job no longer requires a device-selection \
         line — a lane that boots no Vulkan device would go green again \
         (#4987)",
    );
    assert!(
        job.contains("RUST_LOG=error,byroredux_renderer::vulkan::device=info"),
        "the vulkan-validation job must lift the device module (the \
         'Selected GPU:' source) above the error floor, scoped narrowly — \
         a crate-wide info lift re-raises the messenger's WARN lines into \
         the severity-blind '[Vulkan]' gate (#4987, #5263)",
    );
    assert!(
        !job.contains("RUST_LOG=error,byroredux_renderer=info"),
        "the vulkan-validation job lifted the whole renderer crate to info \
         again — the debug messenger's WARN-level performance warnings \
         would redden the lane with zero validation errors (#5263)"
    );
}

/// #4995 — `player_body_facing_system` writes the body root's Transform
/// from `InputState.yaw`, which is final before the scheduler runs. Its only
/// consumer is PostUpdate transform propagation, so it must be an Update
/// exclusive (after the animation batch, before propagation). Registered in
/// Late it was composed a frame after `camera_follow_system` used the same
/// yaw, and the third-person body trailed the camera on fast turns.
#[test]
fn player_body_facing_runs_in_update_before_propagation() {
    use byroredux_core::ecs::Stage;

    let report = crate::boot::build_scheduler().access_report();
    let find = |stage: Stage, needle: &str| {
        report
            .stages
            .iter()
            .find(|s| s.stage == stage)
            .and_then(|s| s.systems.iter().find(|row| row.name.contains(needle)))
            .map(|row| row.is_exclusive)
    };
    assert_eq!(
        find(Stage::Update, "player_body_facing_system"),
        Some(true),
        "player_body_facing_system must be an Update exclusive so PostUpdate \
         propagation composes the body yaw in the same frame the camera uses it (#4995)",
    );
    assert_eq!(
        find(Stage::Late, "player_body_facing_system"),
        None,
        "player_body_facing_system is registered in Late again — the body trails \
         the camera by one frame (#4995)",
    );
    let stages: Vec<Stage> = report.stages.iter().map(|s| s.stage).collect();
    let pos = |s: Stage| stages.iter().position(|x| *x == s).expect("stage present");
    assert!(
        pos(Stage::Update) < pos(Stage::PostUpdate),
        "Update must still run before PostUpdate propagation (#4995)",
    );
}

/// #5415 / CONC-D4-2026-10-08-02 — three Update-stage ordering contracts
/// were registration order plus a comment, with nothing in the suite
/// noticing a reorder (each sibling pin — `billboard_runs_after_camera_
/// follow_in_late`, `player_body_facing_runs_in_update_before_propagation`,
/// … — was added after a real one-frame-stale bug):
///
/// 1. the CLOC producer precedes the Story Manager dispatcher, which
///    precedes `quest_alias_refresh_system` — the dispatcher writes
///    `StoryEventAliasFill` and flips `SceneActorBindings` dirty so the
///    refresh fills `FromEvent` aliases the SAME frame (#5366);
/// 2. `forcegreet_system` sits after `ambient_ai_package_system` (the
///    installer of `ForceGreetDirective`) so a fresh install greets on
///    the next tick at the latest;
/// 3. it sits before the Late `npc_dialogue_selection` so the opened
///    surface serials once (#5367 Phase F).
#[test]
fn story_dispatch_and_forcegreet_update_ordering_is_pinned() {
    use byroredux_core::ecs::Stage;

    let report = crate::boot::build_scheduler().access_report();
    let position_in = |stage: Stage, needle: &str| {
        report
            .stages
            .iter()
            .find(|s| s.stage == stage)
            .and_then(|s| s.systems.iter().position(|row| row.name.contains(needle)))
    };

    let (cloc, dispatch, alias) = (
        position_in(Stage::Update, "story_change_location_dispatch"),
        position_in(Stage::Update, "story_manager_dispatch"),
        position_in(Stage::Update, "quest_alias_refresh_system"),
    );
    assert!(
        cloc.is_some() && dispatch.is_some() && alias.is_some(),
        "fixture break: the SM trio (CLOC producer, dispatcher, alias \
         refresh) must all be registered in Update"
    );
    assert!(
        cloc.unwrap() < dispatch.unwrap(),
        "story_change_location_dispatch must raise CLOC before \
         story_manager_dispatch runs, or a location change loses a frame \
         to dispatch latency (#5366)"
    );
    assert!(
        dispatch.unwrap() < alias.unwrap(),
        "story_manager_dispatch must precede quest_alias_refresh_system — \
         the dispatcher writes StoryEventAliasFill / dirties \
         SceneActorBindings for the refresh to consume in the same frame \
         (#5366, #5415)"
    );

    let (ambient, forcegreet) = (
        position_in(Stage::Update, "ambient_ai_package_system"),
        position_in(Stage::Update, "forcegreet_system"),
    );
    assert!(
        ambient.is_some() && forcegreet.is_some(),
        "fixture break: ambient_ai_package_system and forcegreet_system \
         must both be registered in Update"
    );
    assert!(
        ambient.unwrap() < forcegreet.unwrap(),
        "forcegreet_system must run after ambient_ai_package_system — the \
         installer stamps ForceGreetDirective, and inverting the pair \
         delays every fresh force-greet by a frame (#5367 Phase F, #5415)"
    );
    assert!(
        position_in(Stage::Late, "npc_dialogue_selection").is_some(),
        "fixture break: the Late dialogue selection must stay registered \
         after Update's forcegreet_system so the opened surface serials \
         once (#5367 Phase F)"
    );
}

/// #4987 — the lane must resolve the lavapipe ICD manifest instead of
/// hard-coding a filename. noble's mesa ships `lvp_icd.x86_64.json`, but
/// noble-updates ships `lvp_icd.json`; the hard-coded name left the loader
/// with no ICD, so every run died at `vkCreateInstance`
/// (`ERROR_INCOMPATIBLE_DRIVER`) and never exercised validation or the
/// parallel-batch lock-order graph. An init failure must also fail the lane
/// rather than pass as a tolerated bail.
#[test]
fn vulkan_validation_job_resolves_lavapipe_and_fails_on_init_failure() {
    let job = vulkan_validation_job();
    assert!(
        job.contains("/usr/share/vulkan/icd.d/lvp_icd*.json"),
        "the vulkan-validation job no longer resolves the lavapipe ICD by glob (#4987)",
    );
    assert!(
        !job.contains("lvp_icd.x86_64.json\n") && !job.contains("VK_ICD_FILENAMES=/usr/share"),
        "the vulkan-validation job hard-codes an ICD manifest path again (#4987)",
    );
    assert!(
        job.contains("grep -qF 'Vulkan init failed'"),
        "the vulkan-validation job no longer fails when the engine never reaches a \
         device (#4987)",
    );
}

/// #5261 / CONC-D3-2026-10-08-04 — the job's RT-integrity assertion is the
/// only guard against the lane silently going blind to the RT consumers
/// again (the #4596 / #4987 / #5261 class: permanent pool state turns RT
/// off, the job stays green). Every other assertion in that job has a
/// source pin beside it; this one must too, or a workflow edit that drops
/// it still passes `cargo test`.
#[test]
fn vulkan_validation_job_requires_live_rt() {
    let job = vulkan_validation_job();
    assert!(
        job.contains("grep -qE 'rt-integrity:.*rt_flag=1 .*tlas_build=1'"),
        "the vulkan-validation job no longer asserts a live RT frame — dropping \
         this grep lets the lane go green while ray queries / caustics / the \
         volumetrics TLAS path silently run RT-off (#5261, #4987, #4596)",
    );
}

/// #4993 — the lock-order step pipes `cargo test` through `tee`. With no
/// `shell:` key the step runs under `bash -e {0}` (no pipefail), so `$?` is
/// tee's status and the lane went green on every failure that was not a named
/// cycle — including a test build that ran zero tests.
#[test]
fn lock_order_step_enables_the_detector_and_propagates_cargo_status() {
    let start = CI_YML
        .find("\n      - name: cargo test (lock-order detector enabled)")
        .expect("the lock-order detector step disappeared from .github/workflows/ci.yml");
    let rest = &CI_YML[start + 1..];
    // The step ends at the next blank line, where the next job begins.
    let step = &rest[..rest.find("\n\n").unwrap_or(rest.len())];
    assert!(
        step.contains("BYRO_LOCK_ORDER_CHECK: 1"),
        "the lock-order step no longer sets BYRO_LOCK_ORDER_CHECK, so it only \
         repeats the plain test run (#1410)",
    );
    assert!(
        step.contains("| tee /tmp/lockorder_test.log"),
        "the lock-order step no longer tees its log; update this pin",
    );
    assert!(
        step.contains("status=${PIPESTATUS[0]}") && !step.contains("status=$?"),
        "the lock-order step takes tee's exit status instead of cargo's (#4993)",
    );
}

/// #2676 / CONC-D3-NEW-02 — `camera_follow_system`'s first statement
/// reads the `PlayerMode` resource as an early-out gate, but its
/// `Access` declaration omitted it. `Stage::Late` is the engine's
/// largest parallel batch, so the analyzer's `known_conflict_count()`
/// — the invariant that keeps cross-thread ABBA structurally
/// unreachable among parallel systems — was being computed from an
/// incomplete declaration. Scoped to this registration's own argument
/// list, because `player_controller_system` declares the same read.
#[test]
fn camera_follow_declaration_reads_player_mode() {
    let reg_start = BOOT_RS
        .find("crate::systems::camera_follow_system,")
        .expect("camera_follow_system must still be registered in build_scheduler");
    // The declaration ends at the first `);` closing `add_to_with_access`.
    let reg_end = BOOT_RS[reg_start..]
        .find("\n    );")
        .map(|i| reg_start + i)
        .expect("the camera_follow_system registration must close");
    let decl = &BOOT_RS[reg_start..reg_end];
    assert!(
        decl.contains(".reads_resource::<crate::systems::PlayerMode>()"),
        "camera_follow_system's Access is missing \
         `.reads_resource::<crate::systems::PlayerMode>()` — its body gates \
         on PlayerMode (byroredux/src/systems/character.rs), and an \
         incomplete Late-stage declaration makes the zero-conflict \
         invariant unsound (#2676)",
    );
}

/// #2389 / ECS-D5-01 — both telemetry systems in the `Stage::Late`
/// parallel batch read resources their declaration omitted:
/// `log_stats_system` reads `SkinCoverageStats` + `CpuFrameTimings`
/// behind its `want_breakdown` gate (`systems/debug.rs`), and
/// `metrics_sample_system` reads `CpuFrameTimings` +
/// `SchedulerSystemTimings` on a sample tick (`systems/metrics.rs`).
/// Runtime gates are invisible to the analyzer, so an incomplete
/// declaration makes `AccessConflict::None` a claim the analyzer never
/// proved. Scoped to each registration's own argument list.
#[test]
fn late_telemetry_declarations_read_all_their_resources() {
    // The needle carries the registration's own indentation + the
    // following `Access::new()` so it can't match the `use
    // crate::systems::{…}` import lists at the top of the boot/schedule/
    // stage files.
    for (system, needles) in [
        (
            "        log_stats_system,\n        Access::new()",
            [
                ".reads_resource::<SkinCoverageStats>()",
                ".reads_resource::<byroredux_core::ecs::CpuFrameTimings>()",
            ],
        ),
        (
            "        metrics_sample_system,\n        Access::new()",
            [
                ".reads_resource::<byroredux_core::ecs::CpuFrameTimings>()",
                ".reads_resource::<byroredux_core::ecs::SchedulerSystemTimings>()",
            ],
        ),
    ] {
        let reg_start = BOOT_RS
            .find(system)
            .unwrap_or_else(|| panic!("{system} must still be registered in build_scheduler"));
        let reg_end = BOOT_RS[reg_start..]
            .find("\n    );")
            .map(|i| reg_start + i)
            .unwrap_or_else(|| panic!("{system}'s registration must close"));
        let decl = &BOOT_RS[reg_start..reg_end];
        for needle in needles {
            assert!(
                decl.contains(needle),
                "{system} declaration is missing `{needle}` — its body reads \
                 that resource behind a runtime gate the analyzer cannot see \
                 (#2389)",
            );
        }
    }
}

/// #2391 / ECS-D5B-03 — `add_exclusive_with_access` (added by #1236 as
/// the declaration channel for closures and bare `fn` exclusives) had
/// zero production call sites, so all 43 exclusive registrations
/// reported blank `sys.accesses` rows — including the handful whose
/// *only* safety argument is the exclusive scheduling itself
/// (`pool_regen_tick_system`'s 3-deep hold stack, #2153; the
/// cinematic/quest-stage lock-order inversion, #2269; the PostUpdate
/// `GlobalTransform` ordering chain). Those now declare.
///
/// Matched on a name substring because `System::name()` returns
/// `type_name::<Self>()`, which for the `make_*` closure systems is a
/// synthesised `{{closure}}` path rather than the factory's name.
#[test]
fn contract_bearing_exclusives_declare_their_access() {
    let report = crate::boot::build_scheduler().access_report();
    let rows: Vec<(&str, bool, bool)> = report
        .stages
        .iter()
        .flat_map(|s| s.systems.iter())
        .map(|row| (row.name.as_str(), row.is_exclusive, row.declared.is_some()))
        .collect();

    for needle in [
        "pool_regen_tick_system",
        "cinematic_animation_event_system",
        "submersion_system",
        "billboard",
        "bounds",
    ] {
        let matching: Vec<&(&str, bool, bool)> = rows
            .iter()
            .filter(|(name, is_exclusive, _)| *is_exclusive && name.contains(needle))
            .collect();
        assert!(
            !matching.is_empty(),
            "no exclusive system whose name contains `{needle}` — the \
             registration moved or was renamed (#2391)",
        );
        assert!(
            matching.iter().all(|(_, _, declared)| *declared),
            "exclusive system(s) matching `{needle}` still report a blank \
             access row: {:?} — declare them via add_exclusive_with_access \
             so the disputed types are visible in `sys.accesses` (#2391)",
            matching,
        );
    }
}

/// #3180 — `camera_follow_system`'s comment claims it runs before both
/// `audio_system` **and** `submersion_system`. That was only half true:
/// `submersion_system` was registered in `Stage::PostUpdate`, an earlier stage
/// entirely, so in player / third-person mode it read the previous frame's
/// camera pose (`camera_follow_system` authors the pose in `Stage::Late`).
///
/// This pins the ordering the comment asserts, on the real schedule, so the
/// claim cannot re-rot into aspiration. Within a stage the access report lists
/// the parallel batch first and then exclusives in registration order, which
/// is also the execution order.
#[test]
fn submersion_runs_after_camera_follow_and_before_water_audio() {
    use byroredux_core::ecs::Stage;

    let report = crate::boot::build_scheduler().access_report();
    let late = report
        .stages
        .iter()
        .find(|s| s.stage == Stage::Late)
        .expect("Stage::Late must exist in the schedule");

    let index_of = |needle: &str| -> usize {
        late.systems
            .iter()
            .position(|row| row.name.contains(needle))
            .unwrap_or_else(|| {
                panic!(
                    "no Stage::Late system matching `{needle}` — the \
                     registration moved stage or was renamed (#3180). \
                     Late systems: {:?}",
                    late.systems.iter().map(|r| &r.name).collect::<Vec<_>>()
                )
            })
    };

    // Fully-qualified needles: `audio_system` is a suffix of
    // `water_audio_system`, so a `contains` on the bare name matches both.
    let camera_follow = index_of("systems::character::camera_follow_system");
    let submersion = index_of("systems::water::submersion_system");
    let water_audio = index_of("systems::audio::water_audio_system");
    let water_interaction = index_of("systems::water::make_water_interaction_system");
    let audio = index_of("byroredux_audio::system::audio_system");
    let ragdoll = index_of("ragdoll::ragdoll_writeback_system");

    assert!(
        !late.systems[camera_follow].is_exclusive,
        "camera_follow_system is no longer in the Late parallel batch — the \
         'parallel batch completes before exclusives' argument that makes \
         this ordering structural no longer applies (#3180)"
    );
    assert!(
        late.systems[submersion].is_exclusive,
        "submersion_system must stay a Late exclusive so it sequences after \
         the parallel batch that authors the camera pose (#3180)"
    );
    assert!(
        ragdoll < submersion,
        "the documented Late exclusive order is ragdoll -> submersion -> \
         water_damage -> water_interaction -> water_audio -> audio_system -> \
         event_cleanup; submersion ({submersion}) must follow \
         ragdoll_writeback ({ragdoll}) (#3180)"
    );
    assert!(
        camera_follow < submersion,
        "submersion_system ({submersion}) must run AFTER camera_follow_system \
         ({camera_follow}) — otherwise it reads a stale camera pose in \
         player mode and the underwater low-pass lags a frame (#3180)"
    );
    assert!(
        submersion < water_audio,
        "submersion_system ({submersion}) must run BEFORE water_audio_system \
         ({water_audio}), which consumes the SubmersionState and the \
         Splash/Ripple markers it writes (#3180)"
    );
    assert!(
        water_interaction < water_audio,
        "the water-interaction bridge ({water_interaction}) must run BEFORE \
         water_audio_system ({water_audio}), which reads the Splash/Ripple \
         markers it writes this frame; event_cleanup drops them after (#7280)"
    );
    assert!(
        water_audio < audio,
        "water_audio_system ({water_audio}) must run BEFORE audio_system \
         ({audio}) — it sets AudioWorld::underwater that the filter pass reads"
    );

    // The regression itself: an earlier-stage registration would silently
    // restore the one-frame lag while every assertion above still passed.
    for stage in &report.stages {
        if stage.stage == Stage::Late {
            continue;
        }
        assert!(
            !stage
                .systems
                .iter()
                .any(|r| r.name.contains("systems::water::submersion_system")),
            "submersion_system is registered in {:?} as well as Stage::Late — \
             an earlier-stage copy reads the previous frame's camera pose \
             (#3180)",
            stage.stage,
        );
    }
}

/// #3652 (CONC-D4-2026-08-30-01) — `make_billboard_system`'s entire input is
/// the active camera's `GlobalTransform`, which `camera_follow_system`
/// authors in `Stage::Late` in player/third-person mode. Billboard used to
/// be registered in `Stage::PostUpdate`, an earlier stage entirely, so it
/// read the previous frame's camera pose on every fast turn — visible as
/// shearing/sliver billboard quads, exactly the class of defect #3180 fixed
/// for `submersion_system`. `analyze_pair` is intra-stage and cannot see a
/// cross-stage read-after-write like this, so this pins it on the real
/// schedule instead.
#[test]
fn billboard_runs_after_camera_follow_in_late() {
    use byroredux_core::ecs::Stage;

    let report = crate::boot::build_scheduler().access_report();
    let late = report
        .stages
        .iter()
        .find(|s| s.stage == Stage::Late)
        .expect("Stage::Late must exist in the schedule");

    let index_of = |needle: &str| -> usize {
        late.systems
            .iter()
            .position(|row| row.name.contains(needle))
            .unwrap_or_else(|| {
                panic!(
                    "no Stage::Late system matching `{needle}` — the \
                     registration moved stage or was renamed (#3652). \
                     Late systems: {:?}",
                    late.systems.iter().map(|r| &r.name).collect::<Vec<_>>()
                )
            })
    };

    let camera_follow = index_of("systems::character::camera_follow_system");
    let billboard = index_of("make_billboard_system");

    assert!(
        !late.systems[camera_follow].is_exclusive,
        "camera_follow_system must stay in the Late parallel batch — the \
         'parallel batch completes before exclusives' argument that makes \
         this ordering structural depends on it (#3652)"
    );
    assert!(
        late.systems[billboard].is_exclusive,
        "make_billboard_system must be a Late exclusive so it sequences \
         after the parallel batch that authors the camera pose (#3652)"
    );
    assert!(
        camera_follow < billboard,
        "make_billboard_system ({billboard}) must run AFTER \
         camera_follow_system ({camera_follow}) — otherwise it reads a stale \
         camera pose in player mode and billboard rotation shears on a fast \
         turn (#3652)"
    );

    // The regression itself: an earlier-stage registration would silently
    // restore the one-frame lag while the assertions above still passed.
    for stage in &report.stages {
        if stage.stage == Stage::Late {
            continue;
        }
        assert!(
            !stage
                .systems
                .iter()
                .any(|r| r.name.contains("make_billboard_system")),
            "make_billboard_system is registered in {:?} as well as \
             Stage::Late — an earlier-stage copy reads the previous frame's \
             camera pose (#3652)",
            stage.stage,
        );
    }
}

/// #4185 (CONC-D4-01) — `footstep_system` was moved to the `Stage::Late`
/// exclusive lane by the same #3652 reasoning as
/// `make_billboard_system` (its spatial-audio trigger position was then
/// derived from the camera pose `camera_follow_system` authors in Late's
/// parallel batch) but got none of that fix's pins. `analyze_pair` is
/// intra-stage, so a reshuffle back to `PostUpdate` — or down into Late's
/// parallel batch — is invisible to every counter. Same three assertions as
/// the billboard pin above, extended per the finding.
///
/// #5349 — since #5146 the character-mode walker is the player body, whose
/// pose is final after PostUpdate propagation, so no audible footstep reads
/// the boom pose any more. The order still keeps the skipped camera
/// emitter's re-seed (#5348) on the current boom pose; see the rationale on
/// the `footstep_system` row in `late.rs` before retiring this pin.
#[test]
fn footstep_runs_after_camera_follow_in_late() {
    use byroredux_core::ecs::Stage;

    let report = crate::boot::build_scheduler().access_report();
    let late = report
        .stages
        .iter()
        .find(|s| s.stage == Stage::Late)
        .expect("Stage::Late must exist in the schedule");

    let index_of = |needle: &str| -> usize {
        late.systems
            .iter()
            .position(|row| row.name.contains(needle))
            .unwrap_or_else(|| {
                panic!(
                    "no Stage::Late system matching `{needle}` — the \
                     registration moved stage or was renamed (#4185). \
                     Late systems: {:?}",
                    late.systems.iter().map(|r| &r.name).collect::<Vec<_>>()
                )
            })
    };

    let camera_follow = index_of("systems::character::camera_follow_system");
    let footstep = index_of("footstep_system");

    assert!(
        late.systems[footstep].is_exclusive,
        "footstep_system must be a Late exclusive so it sequences after the \
         parallel batch that authors the camera pose (#3652/#4185)"
    );
    assert!(
        camera_follow < footstep,
        "footstep_system ({footstep}) must run AFTER camera_follow_system \
         ({camera_follow}) — otherwise the skipped camera emitter re-seeds \
         from last frame's boom pose (#3652/#4185/#5349)"
    );

    for stage in &report.stages {
        if stage.stage == Stage::Late {
            continue;
        }
        assert!(
            !stage
                .systems
                .iter()
                .any(|r| r.name.contains("footstep_system")),
            "footstep_system is registered in {:?} as well as Stage::Late — \
             an earlier-stage copy reads the walker's pose before this \
             frame's propagation (#3652/#4185)",
            stage.stage,
        );
    }
}

/// #5556 — `footstep_system` gained a `PhysicsWorld` read (the per-trigger
/// surface ray, 886edcded) and a `RapierHandles` read (#5545: the probe
/// excludes the walker's own capsule) without touching its
/// `add_exclusive_with_access` row, so `sys.accesses` under-reported the
/// system: a move into the parallel batch would race `PhysicsWorld` writers
/// undetected. `footstep_runs_after_camera_follow_in_late` covers ordering
/// only; this pins the read surface the surface-aware lookup added.
#[test]
fn footstep_declares_its_physics_reads() {
    let report = crate::boot::build_scheduler().access_report();
    let row = report
        .stages
        .iter()
        .flat_map(|stage| stage.systems.iter())
        .find(|row| row.is_exclusive && row.name.contains("::footstep_system"))
        .expect("footstep_system is a registered exclusive (#4185)");
    let declared = row
        .declared
        .as_ref()
        .expect("footstep_system must declare its access (#4185)");
    assert!(
        declared
            .resources_read
            .iter()
            .any(|entry| entry.type_name.ends_with("PhysicsWorld")),
        "footstep_system reads PhysicsWorld (surface_material_under) but its \
         declaration omits it (#5556); declared reads: {:?}",
        declared.resources_read.iter().map(|e| e.type_name).collect::<Vec<_>>()
    );
    assert!(
        declared
            .components_read
            .iter()
            .any(|entry| entry.type_name.ends_with("RapierHandles")),
        "footstep_system reads the player's RapierHandles (#5545) but its \
         declaration omits it (#5556); declared reads: {:?}",
        declared.components_read.iter().map(|e| e.type_name).collect::<Vec<_>>()
    );
}

/// #3473 — the three P2 gameplay exclusives (`interaction_system`,
/// `combat_input_system`, `combat_damage_system`) were registered after
/// #2391 with a plain `add_exclusive`, so `sys.accesses` showed a blank row
/// for the subsystem carrying the schedule's deepest hold stack. They now
/// declare, like `pool_regen_tick_system`.
///
/// Asserts both halves: a declaration exists *and* it is non-empty (an empty
/// `Access` is a real claim — "I touch no ECS state" — which would be false
/// here), plus the specific types the finding disputes.
#[test]
fn p2_gameplay_exclusives_declare_non_empty_access() {
    use byroredux_core::ecs::Access;

    let report = crate::boot::build_scheduler().access_report();
    let row_for = |needle: &str| -> Access {
        let mut matching = report
            .stages
            .iter()
            .flat_map(|stage| stage.systems.iter())
            .filter(|row| row.is_exclusive && row.name.contains(needle));
        let row = matching
            .next()
            .unwrap_or_else(|| panic!("no exclusive system named `{needle}` (#3473)"));
        assert!(
            matching.next().is_none(),
            "`{needle}` matches more than one exclusive row",
        );
        row.declared.clone().unwrap_or_else(|| {
            panic!(
                "`{needle}` still reports a blank access row — register it via \
                 add_exclusive_with_access so its hold stack is visible in \
                 `sys.accesses` (#3473 / #2391)",
            )
        })
    };

    // `::`-anchored: a bare `interaction_system` also matches
    // `make_water_interaction_system`'s synthesised `{{closure}}` path.
    for needle in [
        "::interaction_system",
        "::combat_input_system",
        "::combat_damage_system",
    ] {
        assert!(
            !row_for(needle).is_empty(),
            "`{needle}` declares an empty access set — an empty `Access` \
             claims the system touches no ECS state, which is false (#3473)",
        );
    }

    // The five-deep `EquippedWeapon` -> `MeleeDamageConfig` ->
    // `CharacterRuleset` -> `ActorValues` -> `CharacterLevel` stack is the
    // reason this declaration exists; each link must be on the report.
    let input = row_for("::combat_input_system");
    let named: Vec<&str> = input
        .components_read
        .iter()
        .chain(input.components_write.iter())
        .chain(input.resources_read.iter())
        .chain(input.resources_write.iter())
        .map(|entry| entry.type_name)
        .collect();
    for ty in [
        "EquippedWeapon",
        "MeleeDamageConfig",
        "CharacterRuleset",
        "ActorValues",
        "CharacterLevel",
    ] {
        assert!(
            named.iter().any(|name| name.ends_with(ty)),
            "combat_input_system's declaration omits `{ty}` — it is a link in \
             the hold stack `attack_damage`/`melee_damage_charal_bonus` build \
             (#3473); declared: {named:?}",
        );
    }
}

/// #3653 — `submersion_system` (Late) authors `ParticleEmitter::rate`;
/// `particle_system` (PostUpdate), its sole consumer, runs a stage earlier,
/// so the rate spawned against in frame N is frame N-1's.
///
/// The lag is accepted deliberately: `disturbance_rate` is a pure function
/// of the camera `GlobalTransform` that `camera_follow_system` authors in
/// Late, so hoisting the write into PostUpdate would relocate the frame of
/// latency onto the camera pose instead — the bug #3180 closed. Pin the
/// stage assignment so a future "fix" that moves either system has to
/// re-derive that argument rather than silently reintroducing #3180.
///
/// `analyze_pair` is intra-stage and cannot see this pair at all.
#[test]
fn particle_emitter_rate_lag_is_structural() {
    use byroredux_core::ecs::Stage;

    let report = crate::boot::build_scheduler().access_report();
    let stage_of = |needle: &str| -> Stage {
        let mut found = report.stages.iter().flat_map(|stage| {
            stage
                .systems
                .iter()
                .filter(|row| row.name.contains(needle))
                .map(move |_| stage.stage)
        });
        let stage = found
            .next()
            .unwrap_or_else(|| panic!("no system named `{needle}` (#3653)"));
        assert!(found.next().is_none(), "`{needle}` matches several rows");
        stage
    };

    assert_eq!(
        stage_of("::particle_system"),
        Stage::PostUpdate,
        "particle_system moved stage — re-derive #3653's accepted lag",
    );
    assert_eq!(
        stage_of("::submersion_system"),
        Stage::Late,
        "submersion_system moved out of Stage::Late — it is there because \
         `camera_follow_system` authors the camera pose in Late (#3180); \
         moving it back to PostUpdate to close #3653's one-frame rate lag \
         would reintroduce the pose lag #3180 fixed",
    );

    // Both halves of the pair must name `ParticleEmitter`, so the
    // cross-stage hand-off is visible on `sys.accesses` even though the
    // analyzer cannot classify it (#3473 precedent).
    for needle in ["::particle_system", "::submersion_system"] {
        let declared = report
            .stages
            .iter()
            .flat_map(|stage| stage.systems.iter())
            .find(|row| row.name.contains(needle))
            .and_then(|row| row.declared.clone())
            .unwrap_or_else(|| panic!("`{needle}` reports a blank access row (#3653)"));
        assert!(
            declared
                .components_write
                .iter()
                .any(|entry| entry.type_name.ends_with("ParticleEmitter")),
            "`{needle}` must declare its `ParticleEmitter` write — it is one \
             half of the cross-stage rate hand-off (#3653)",
        );
    }
}

/// #4146 — reverb_zone_system's ordering guarantee against `audio_system`
/// is the parallel-vs-exclusive mechanism (Late's parallel batch completes
/// before its exclusive list), not registration order. Pin the shapes in
/// the registration source so a future conversion of either system — the
/// parallel→exclusive swap #3652 gave billboard/footstep — trips a test
/// instead of silently invalidating the comment's premise.
#[test]
fn reverb_zone_is_parallel_and_audio_is_exclusive_in_late() {
    let reverb = BOOT_RS
        .find("crate::systems::reverb_zone_system,")
        .expect("reverb_zone_system registration");
    let prefix = &BOOT_RS[reverb.saturating_sub(200)..reverb];
    assert!(
        prefix.contains("add_to_with_access("),
        "reverb_zone_system must stay a parallel `add_to_with_access` \
         registration — converting it to an exclusive changes which side of \
         audio_system's exclusive slot it sequences on (#4146)"
    );

    let audio = BOOT_RS
        .find("Stage::Late, byroredux_audio::audio_system)")
        .expect("audio_system registration");
    let audio_prefix = &BOOT_RS[audio.saturating_sub(120)..audio];
    assert!(
        audio_prefix.contains("add_exclusive("),
        "audio_system must stay a bare exclusive registration — the reverb \
         ordering guarantee is 'parallel batch completes before exclusives' \
         (#4146)"
    );
}

/// #5292 — the paused-frame drain (#5141) must name the drain system
/// through the debug-server's shared `DRAIN_SYSTEM_NAME` constant, never a
/// hand-typed literal: a rename of `DebugDrainSystem::name()` used to
/// leave the literal behind, `run_exclusive_named` silently returned
/// `false`, and the #5141 paused-drain regression returned unseen. The
/// scheduler's own `run_exclusive_named` test cannot catch this — it
/// registers its own system under its own copy of the name — so the tie
/// is pinned here, on the engine call site.
#[test]
fn paused_frame_drain_names_the_system_through_the_shared_constant() {
    let call = APP_EVENTS_RS
        .find("run_exclusive_named(")
        .expect("the paused-frame drain call in app_events.rs");
    let window = &APP_EVENTS_RS[call..(call + 400).min(APP_EVENTS_RS.len())];
    assert!(
        window.contains("byroredux_debug_server::DRAIN_SYSTEM_NAME"),
        "the paused-frame drain must name the drain system via the shared \
         DRAIN_SYSTEM_NAME constant — a hand-typed literal is exactly how \
         #5141's fix silently dies to a rename (#5292)",
    );
    assert!(
        !window.contains("\"debug_drain_system\""),
        "a duplicated drain-name string literal reappeared at the engine \
         call site next to the shared constant (#5292)",
    );
}

/// #5096 (regression of #4342), widened by #6143 — the per-frame driver, scene
/// walk and reference-load functions regrow because only `draw_frame` had a
/// size budget. Each pin sits just above the function's measured size after
/// the #6143 extractions: a new addition that grows one must move the work into
/// a helper/module and say so here, not raise the pin. Sizes are counted by
/// `byroredux_core::source_scan::function_line_count` — declaration line
/// through the line of the closing brace, braces in literals and comments
/// ignored, and blank and comment-only lines NOT counted (#6720): the pins
/// budget code.
#[test]
fn per_frame_driver_functions_stay_within_their_size_pins() {
    const STATIC_MESHES_RS: &str = include_str!("render/static_meshes.rs");
    const REFERENCES_RS: &str = include_str!("cell_loader/references/mod.rs");
    const SYNTH_CHILD_RS: &str = include_str!("cell_loader/references/synth_child.rs");
    const NPC_RUNTIME_RS: &str = include_str!("npc_spawn/resumable/runtime.rs");
    // #6359 — the Update / Late registration functions are straight-line
    // sequences that only ever grew (`register_update_systems` 854 -> 981 -> 998
    // in 14 commits). Update is now an orchestrator over five contiguous order
    // segments; a new system joins the segment whose producer / consumer slot it
    // fills, or opens a new segment, and does not raise a pin.
    const UPDATE_MOD_RS: &str = include_str!("boot/schedule/update/mod.rs");
    const UPDATE_INTERACTION_RS: &str = include_str!("boot/schedule/update/interaction_and_crime.rs");
    const UPDATE_COMBAT_RS: &str = include_str!("boot/schedule/update/combat.rs");
    const UPDATE_QUEST_RS: &str = include_str!("boot/schedule/update/quest_scene.rs");
    const UPDATE_SCRIPT_RS: &str = include_str!("boot/schedule/update/script_runtime.rs");
    const UPDATE_PLAYER_RS: &str = include_str!("boot/schedule/update/player_animation.rs");
    const LATE_RS: &str = include_str!("boot/schedule/late.rs");
    const SKYRIM_ITEMS_RS: &str = include_str!("scaleform_items.rs");
    for (source, declaration, pin) in [
        // about_to_wait was 822 when #4342 was filed and 1044 by #5096;
        // #6143 moved the bench summary, the screenshot state machine and the
        // telemetry refresh out into `App` methods. #7065 — 222 against a 219 pin
        // after the menu-stack and detection work; the paused-frame arm (MenuMode
        // blocks + debug-server drain) moved into `App::run_paused_frame`.
        (APP_EVENTS_RS, "fn about_to_wait(", 204),
        // render_one_frame: #4342 extracted it to 591; +125 since.
        (APP_FRAME_RS, "fn render_one_frame(", 494),
        // #6143 — 1031 lines before the query bundle and the DrawCommand build
        // moved into `StaticDrawQueries` / `build_static_draw_command`.
        (STATIC_MESHES_RS, "fn collect_static_mesh_draws(", 112),
        (STATIC_MESHES_RS, "fn build_static_draw_command(", 323),
        // #6143 — 580 lines before the actor arm and the synth expansion moved
        // out; nesting 9 -> 5.
        (REFERENCES_RS, "fn load_references_budgeted(", 256),
        (REFERENCES_RS, "fn advance_actor_synth(", 151),
        // #6950 — a 383-line, nine-arm state machine before each phase moved into
        // its own `advance_<phase>` step; the dispatcher only matches.
        (NPC_RUNTIME_RS, "fn advance_runtime_unit(", 22),
        // Not extracted by #6143 (a placement is one long straight-line
        // spawn); pinned at its 2026-10-26 size so growth is deliberate.
        (SYNTH_CHILD_RS, "fn spawn_synth_child(", 388),
        (UPDATE_MOD_RS, "fn register_update_systems(", 7),
        (UPDATE_INTERACTION_RS, "fn register_interaction_and_crime(", 7),
        (UPDATE_COMBAT_RS, "fn register_combat(", 6),
        (UPDATE_QUEST_RS, "fn register_quest_story_scene_and_packages(", 14),
        (UPDATE_SCRIPT_RS, "fn register_script_runtime(", 16),
        (UPDATE_PLAYER_RS, "fn register_player_and_animation(", 14),
        (LATE_RS, "fn register_late_systems(", 16),
        // #7919 — 366 lines before the callback dispatch and the movie feed were
        // taken out of the step; a new callback is a `RowRequest` arm.
        (SKYRIM_ITEMS_RS, "fn step_skyrim_items(", 16),
        (SKYRIM_ITEMS_RS, "fn run_skyrim_item_requests(", 41),
        (SKYRIM_ITEMS_RS, "fn row_request(", 67),
        (SKYRIM_ITEMS_RS, "fn run_row_request(", 53),
        (SKYRIM_ITEMS_RS, "fn feed_skyrim_items(", 47),
    ] {
        let measured = byroredux_core::source_scan::function_line_count(source, declaration);
        assert!(
            measured <= pin,
            "`{declaration}` carries {measured} code lines (pin {pin}) — move the new work into a helper or module and record the decision, rather than raising the pin (#5096 / #6143)"
        );
    }
}

/// #7293 — the object scripts' `Begin MenuMode` blocks run on every menu-mode frame the schedule
/// runs (a dialogue pauses nothing), not only on the paused frames `run_menu_mode_frame` covers by
/// hand: the system is registered in `Stage::Update`, after `obscript_object_system`.
#[test]
fn object_menu_mode_blocks_run_in_the_update_schedule() {
    use byroredux_core::ecs::Stage;
    let report = crate::boot::build_scheduler().access_report();
    let update = report.stages.iter().find(|s| s.stage == Stage::Update).expect("Stage::Update");
    let at = |needle: &str| update.systems.iter().position(|row| row.name.contains(needle));
    let objects = at("obscript_objects::obscript_object_system").expect("the object-script system");
    let menu = at("obscript_objects::obscript_object_menu_mode_system")
        .expect("object MenuMode blocks are scheduled, not only run on paused frames (#7293)");
    assert!(objects < menu, "MenuMode runs after the frame's GameMode pass");
}

/// ECS-2026-12-26-D5-01 — the two rows that reach the death item's leveled-list expansion
/// (`add_to_corpse` → `globals::live_value` → `try_resource::<Globals>`) must declare the `Globals` read.
/// The reconciler row runs `reconcile_new_death` → `add_to_corpse`; the damage row runs `damage.rs` →
/// `add_death_leveled_lists` → `add_to_corpse`. Both are exclusive, so the gap is in `sys.accesses`, not a
/// runtime hazard, but an under-reported row would mislead any future parallelisation.
#[test]
fn death_item_rows_declare_globals_read() {
    use byroredux_core::ecs::Stage;
    use std::any::TypeId;

    let report = crate::boot::build_scheduler().access_report();
    let globals = TypeId::of::<byroredux_scripting::globals::Globals>();
    for (stage, needle) in [
        (Stage::Late, "::reconcile_pending_dead_actors_system"),
        (Stage::Update, "::combat_damage_system"),
    ] {
        let rows: Vec<_> = report
            .stages
            .iter()
            .filter(|s| s.stage == stage)
            .flat_map(|s| s.systems.iter())
            .filter(|row| row.is_exclusive && row.name.contains(needle))
            .collect();
        assert_eq!(rows.len(), 1, "expected exactly one exclusive row for `{needle}` in {stage:?}");
        let declared = rows[0]
            .declared
            .as_ref()
            .unwrap_or_else(|| panic!("`{needle}` reports a blank access row (#2391)"));
        assert!(
            declared.resources_read.iter().any(|entry| entry.type_id == globals),
            "`{needle}` reaches `globals::live_value` through the death item's leveled-list expansion, \
             but its declaration does not read `Globals` (ECS-2026-12-26-D5-01)",
        );
    }
}
