//! Extracted from `save_io.rs`'s inline `mod tests` (#2407 / TD1-004).
//! Production code there is ~1030 LOC; the test bulk alone pushed the
//! file past 3000. Split by topic, contents unchanged.

use super::*;
use byroredux_core::ecs::components::{LightFlicker, LightSource, Transform};
use byroredux_core::form_id::FormIdPool;
use byroredux_core::math::Vec3;
use byroredux_core::string::StringPool;
use byroredux_save::{decode, restore_world};
use byroredux_scripting::ScriptTimer;

fn install_fixture_identity(world: &mut World) {
    use byroredux_core::form_id::PluginId;
    use byroredux_plugin::esm::reader::GlobalSlot;
    world.insert_resource(byroredux_scripting::LoadOrderIdentity::new(vec![
        (GlobalSlot::Regular(0), PluginId::from_filename("Fixture.esm")),
    ]));
}

/// Tripwire for the [`MUTABLE_DELTA_COLUMNS`] invariant (SAVE-D1-02 /
/// SAVE-D6-01): the live overlay applies component *values* verbatim
/// onto a reloaded cell without re-installing the saved `StringPool`
/// or remapping value-embedded entity ids, so a delta column may carry
/// only session-stable fields — **no `FixedString`, no `EntityId`, no
/// session-local registry handle**.
///
/// Rust has no field reflection, so this can't auto-scan the structs.
/// Instead it pins the exact set against an audited expectation: adding
/// a column makes this fail, forcing the maintainer to confirm the new
/// type is delta-safe (per the doc comment) and update `AUDITED` here.
/// `Name` (FixedString) and `AnimationPlayer`/`AnimationStack`
/// (EntityId + registry handle) are the registered-but-excluded types
/// this guard exists to keep out.
#[test]
fn delta_columns_carry_only_session_stable_fields() {
    // Each entry was hand-verified free of FixedString / EntityId /
    // session-handle fields (Transform: glam f32s; Inventory: u32 +
    // ItemInstancePool index; EquipmentSlots: Option<u32> array;
    // LightSource/LightFlicker: f32/u32 + [f32;3]; ScriptTimer: u32+f32).
    const AUDITED: &[&str] = &[
        "Transform",
        "Inventory",
        "EquipmentSlots",
        "LightSource",
        "LightFlicker",
        "ScriptTimer",
        // #2291 — bool-only activator state plus ScriptVariables' stable
        // ConditionStringId(u64) → f32 map. No session-local identity.
        "TwoStateActivator",
        "ScriptVariables",
        // #1834 — ActorValues: HashMap<u32 AVIF-FormID, [f32; 4] layers>.
        // The codec stores stable pairs and resolves them for the new load
        // order before the component is overlaid.
        "ActorValues",
        // SAVE-1 — ActorVitals: one AVIF key (u32, resolved through the portable codec).
        // No FixedString / EntityId / session handle.
        "ActorVitals",
        // Perks: Vec<PerkRank { perk_form_id: u32, rank: u8 }>.
        "Perks",
        "CharacterLevel",
        // #6759 — FactionReputation: Vec<FactionStanding { repu_form_id: u32, fame: u16, infamy: u16 }>.
        "FactionReputation",
        // M47.2 — LevelUpPoints: u32 / f32 / u32 / u32 (#5916 pool_picks).
        "LevelUpPoints",
        // #7050 — SkillUseLevel: u16 major increases and [u16; 8] attribute tallies.
        "SkillUseLevel",
        // TimedRestorations: source/AV u32 FormIDs, f32 rate, f64 time.
        "TimedRestorations",
        // #4415 — SpellList: Vec<u32> spell FormIDs, global-space.
        "SpellList",
        // PSC-RDY-004 — ReadiedSpell: one optional spell FormID (u32), global-space.
        "ReadiedSpell",
        // EquippedWeapon: u32 inventory index + u32 base FormID + f32
        // damage. Dead: empty marker. Neither carries session identity.
        "EquippedWeapon",
        // BOW-AMM-002 — EquippedAmmo: one optional AMMO FormID (u32), global-space.
        "EquippedAmmo",
        "Dead",
        // M65 — Sneaking: empty marker, the player's sneak stance.
        "Sneaking",
        // VATS-LIMB-009 - DismemberRecord: u16 body-location bitset + Option<u8> killing-blow location.
        "DismemberRecord",
        // CharacterIdentity: an owned String name, a bool and two u32 FormIDs (race, class).
        "CharacterIdentity",
        // #7695 — ForceGreetDirective: a topic FormID and a radius. Delta-safe.
        "ForceGreetDirective",
        // #2014 — WanderState/PatrolState: home/target Vec3 + WanderPhase
        // enum (Walking, or Paused{remaining: f32}) + pick_count u32.
        // TravelState: destination Vec3. GuardState: anchor Vec3.
        // Traveled/Escorted: empty unit-struct terminal markers. None
        // carry FixedString / EntityId / session handle → delta-safe.
        "WanderState",
        "TravelState",
        "Traveled",
        "GuardState",
        "PatrolState",
        "Escorted",
        // #2292 — ActorControlState: a single bool (`restrained`). No
        // FixedString / EntityId / session handle → delta-safe.
        "ActorControlState",
        // M47.2 — Bleedout: a single Option<f32>. Delta-safe.
        "Bleedout",
        // M47.3 — ScriptPackage: u32 + bool + Option<f32>. Delta-safe.
        "ScriptPackage",
        // M47.3 — unit markers and an effect list of FormIDs, seconds and script locals. Delta-safe.
        "WeaponDrawn",
        "IgnoreCrime",
        "ActiveMagicEffects",
        // #6944 — SpeakingLine: FormIDs, seconds and a bool. Delta-safe.
        "SpeakingLine",
        // #3165 — CharacterController is f32/bool-only. Breath and drowning
        // carry are gameplay state; pose restore clears its three transient
        // movement fields after the overlay.
        "CharacterController",
        // #2382 — RumbleOnActivate: f32/bool property fields +
        // RumbleState enum (Busy carries one f32). No FixedString /
        // EntityId / session handle → delta-safe.
        "RumbleOnActivate",
    ];
    assert_eq!(
        MUTABLE_DELTA_COLUMNS, AUDITED,
        "MUTABLE_DELTA_COLUMNS changed: a delta column must carry no \
         FixedString / EntityId / session-handle field (see the type's \
         doc comment). If the new type is delta-safe, add it to AUDITED.",
    );
}

/// A `MUTABLE_DELTA_COLUMNS` type's disposition once the scan below finds a
/// production removal site for it (SAVE-D1-2026-08-30-02 / #3793).
enum RemovalDisposition {
    /// A reconciler in `execute_pending_save_loads`' tail rebuilds the
    /// removal after `apply_deltas` — must be called from `save_io.rs`.
    Reconciler(&'static str),
    /// Explicitly audited as needing no reconciler, with the reason
    /// stated here instead of the column silently not appearing in
    /// `RECONCILED` at all (which is indistinguishable, to a reader,
    /// from "nobody checked").
    NoReconcilerNeeded(&'static str),
}

/// #3488 — the additive-only overlay cannot express a removal, so any
/// `MUTABLE_DELTA_COLUMNS` type that a *production* path removes at runtime
/// needs a reconciler in `execute_pending_save_loads`' tail, exactly as
/// `Dead` has `reconcile_dead_actor_runtime_state` (#3022) — UNLESS the
/// removal is on an entity that never outlives a cell reload, in which case
/// [`RemovalDisposition::NoReconcilerNeeded`] states why. Otherwise the
/// removal silently fails to survive a live load on any entity that
/// outlives the cell reload — which the process-lifetime player body
/// always does.
///
/// SAVE-D1-2026-08-30-02 (#3793) — this used to claim it "scans the tree"
/// but only grepped two fixed strings for one hardcoded column
/// (`EquippedWeapon`), so a removal through any other spelling — notably
/// the local `remove_component::<T>` helper duplicated in
/// `npc_spawn/ai_package.rs` and `combat.rs` — was invisible to it. It now
/// does what the doc always claimed: walks the same scan roots
/// [`super::registry_completeness_tests::discover_scan_roots`] finds,
/// strips test code, and matches BOTH `remove::<T>(` (covers
/// `world.remove::<T>(`) and `remove_component::<T>(` (the helper) against
/// every `MUTABLE_DELTA_COLUMNS` name. Adding a new removal site — under
/// either spelling — now makes this fail until `RECONCILED` states its
/// disposition.
#[test]
fn delta_columns_removed_at_runtime_have_a_load_reconciler() {
    use super::registry_completeness_tests::{collect_rs_files, discover_scan_roots};

    /// Every `MUTABLE_DELTA_COLUMNS` type with a production (non-test)
    /// removal site, paired with its audited disposition.
    const RECONCILED: &[(&str, RemovalDisposition)] = &[
        // inventory/actions.rs' `reconcile_equipped_weapon` else-arm, reached from
        // the pause menu's unequip action (main.rs' `inventory_actions`).
        (
            "EquippedWeapon",
            RemovalDisposition::Reconciler("reconcile_player_equipped_weapon"),
        ),
        // npc_spawn/ai_package.rs' `clear_all_ai_behavior_state` removes
        // these six via the local `remove_component::<T>` helper when an
        // actor's package re-evaluates to a different procedure. Audited
        // by the AUDIT_SAVE_2026-08-30 report (SAVE-D1-2026-08-30-02) as
        // needing no reconciler: every carrier is an NPC actor, which the
        // cell reload destroys and rebuilds from scratch (fresh package
        // evaluation re-derives whichever of these it needs) — unlike
        // `EquippedWeapon`/`Dead`, no entity that outlives a reload
        // (the process-lifetime player body) ever carries them.
        (
            "WanderState",
            RemovalDisposition::NoReconcilerNeeded(
                "NPC-only carrier; destroyed and rebuilt by the cell reload",
            ),
        ),
        (
            "TravelState",
            RemovalDisposition::NoReconcilerNeeded(
                "NPC-only carrier; destroyed and rebuilt by the cell reload",
            ),
        ),
        (
            "Traveled",
            RemovalDisposition::NoReconcilerNeeded(
                "NPC-only carrier; destroyed and rebuilt by the cell reload",
            ),
        ),
        (
            "GuardState",
            RemovalDisposition::NoReconcilerNeeded(
                "NPC-only carrier; destroyed and rebuilt by the cell reload",
            ),
        ),
        (
            "PatrolState",
            RemovalDisposition::NoReconcilerNeeded(
                "NPC-only carrier; destroyed and rebuilt by the cell reload",
            ),
        ),
        (
            "Escorted",
            RemovalDisposition::NoReconcilerNeeded(
                "NPC-only carrier; destroyed and rebuilt by the cell reload",
            ),
        ),
    ];

    // #5585 — the reconciler call sites ride `execute_pending_save_loads`,
    // which moved from `save_io.rs` to `save_io/live_load.rs`.
    let save_io = include_str!("live_load.rs");
    for (column, disposition) in RECONCILED {
        assert!(
            MUTABLE_DELTA_COLUMNS.contains(column),
            "{column} is listed as reconciled but is no longer a delta column"
        );
        match disposition {
            RemovalDisposition::Reconciler(reconciler) => {
                assert!(
                    save_io.contains(reconciler),
                    "{column} is removed at runtime but `{reconciler}` is not called from \
                     save_io/live_load.rs — the additive-only overlay would leave the live \
                     component standing after a load (#3488)"
                );
            }
            RemovalDisposition::NoReconcilerNeeded(reason) => {
                assert!(
                    !reason.is_empty(),
                    "{column}'s NoReconcilerNeeded exemption must state a reason, not be silent"
                );
            }
        }
    }

    // The scan itself (#3793): find every production removal site for a
    // MUTABLE_DELTA_COLUMNS type, matching both `remove::<T>(` (the
    // `world.remove::<T>(` idiom) and `remove_component::<T>(` (the local
    // helper duplicated in ai_package.rs/combat.rs — its own body is
    // `query.remove(actor)`, which carries no type name, so only the
    // *call site* spelling is greppable).
    let manifest = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
    let mut files = Vec::new();
    for root in discover_scan_roots(manifest) {
        collect_rs_files(&root, &mut files);
    }

    let mut removed_columns = std::collections::BTreeSet::new();
    for path in &files {
        let src = std::fs::read_to_string(path)
            .unwrap_or_else(|e| panic!("SAVE-D1-2026-08-30-02 guard can't read {}: {e}", path.display()));
        // Same test-code stripping as the SAVE-D1-12 guard: repository
        // convention keeps cfg(test) modules at file tails; standalone
        // *_tests.rs files are all-test.
        if path
            .file_stem()
            .and_then(|stem| stem.to_str())
            .is_some_and(|stem| stem == "tests" || stem.ends_with("_tests"))
            || path.components().any(|part| part.as_os_str() == "tests")
        {
            continue;
        }
        // Every test module stripped (not just the first cut): files with
        // interleaved test modules must not hide the production code that
        // follows one (#5469).
        let production_src = byroredux_core::source_scan::strip_test_modules(&src);
        for column in MUTABLE_DELTA_COLUMNS {
            let direct = format!("remove::<{column}>(");
            let via_helper = format!("remove_component::<{column}>(");
            // #6361 — ai_package.rs lists its removers as a table of fn
            // pointers (`remove_component::<T>,`), not call expressions.
            let via_table = format!("remove_component::<{column}>,");
            if production_src.contains(&direct)
                || production_src.contains(&via_helper)
                || production_src.contains(&via_table)
            {
                removed_columns.insert(*column);
            }
        }
    }

    let reconciled_columns: std::collections::BTreeSet<&str> =
        RECONCILED.iter().map(|(name, _)| *name).collect();

    let undocumented: Vec<&str> = removed_columns
        .difference(&reconciled_columns)
        .copied()
        .collect();
    assert!(
        undocumented.is_empty(),
        "found a production removal site for MUTABLE_DELTA_COLUMNS type(s) \
         {undocumented:?} with no entry in RECONCILED — the additive-only \
         overlay cannot express a removal (#3488). Add an entry: either \
         `RemovalDisposition::Reconciler(\"fn_name\")` if the removal needs \
         one, or `RemovalDisposition::NoReconcilerNeeded(\"reason\")` if the \
         carrier entity never outlives a cell reload.",
    );

    let stale: Vec<&str> = reconciled_columns
        .difference(&removed_columns.iter().copied().collect())
        .copied()
        .collect();
    assert!(
        stale.is_empty(),
        "RECONCILED lists {stale:?} but the scan found no production removal \
         site for it any more — the removal this entry documents moved or \
         was deleted; re-verify and update RECONCILED (#3793)",
    );
}

/// The binary's curated registry must round-trip its full type set —
/// including the cross-crate `ScriptTimer`, a stable form id, and
/// (SAVE-D2-04 / #2021) `LightSource`/`LightFlicker` — through
/// encode → decode → restore into a fresh World.
///
/// SIBLING sweep (#2021): the other registered types with an
/// audit-confirmed flat shape (no `FixedString`/`EntityId`) —
/// `Inventory`/`EquipmentSlots` (round-tripped by
/// `crates/save/tests/round_trip.rs`'s `build_source_world`),
/// `ActorValues` (`actor_values_survive_save_load_round_trip`), and
/// `ScriptTimer` (this test) — already have dedicated round-trip
/// coverage. `FollowState`/`EscortState`/`Seated` are excluded from
/// this sweep: per the `MUTABLE_DELTA_COLUMNS` doc comment above they
/// carry `EntityId` fields, so they're not flat and a gap there would
/// be a different (higher-risk) finding, not this one.
#[test]
fn binary_registry_round_trips_including_scripttimer() {
    let reg = build_save_registry();

    let mut src = World::new();
    src.insert_resource(StringPool::new());
    src.insert_resource(FormIdPool::new());
    let e = src.spawn();
    let other = src.spawn();
    src.insert(e, Transform::from_translation(Vec3::new(4.0, 5.0, 6.0)));
    src.insert(
        e,
        ScriptTimer {
            id: 42,
            remaining: 3.5,
        },
    );
    src.insert(
        other,
        ScriptTimer {
            id: 7,
            remaining: 0.25,
        },
    );
    let mut saved_light = LightSource::from_legacy_world_units(
        512.0,
        [0.9, 0.6, 0.2],
        0x0000_0008, // LIGHT_FLAG_FLICKER
        2.0,
        byroredux_core::ecs::EmitterKind::Point,
        [0.0; 3],
        0.0,
        0,
    );
    saved_light.dimmer = 0.75;
    saved_light.intensity = 1.25;
    src.insert(e, saved_light);
    src.insert(
        e,
        LightFlicker {
            animation_flags: byroredux_core::ecs::LIGHT_FLAG_FLICKER,
            period_secs: 0.5,
            intensity_amplitude: 0.25,
            movement_amplitude: 1.5,
            base_translation: [10.0, 20.0, 30.0],
            phase_offset_secs: 0.125,
        },
    );

    let snap = save_world(&src, &reg).unwrap();
    let bytes = encode(&snap, reg.schema_fingerprint()).unwrap();
    let decoded = decode(&bytes, reg.schema_fingerprint()).unwrap();

    let mut dst = World::new();
    dst.insert_resource(FormIdPool::new());
    restore_world(&mut dst, &reg, &decoded).unwrap();

    assert_eq!(dst.next_entity_id(), 2);
    let q = dst.query::<ScriptTimer>().unwrap();
    let timers: std::collections::HashMap<u32, (u32, f32)> =
        q.iter().map(|(en, t)| (en, (t.id, t.remaining))).collect();
    assert_eq!(timers[&0], (42, 3.5));
    assert_eq!(timers[&1], (7, 0.25));

    let qt = dst.query::<Transform>().unwrap();
    assert_eq!(
        qt.iter().next().unwrap().1.translation,
        Vec3::new(4.0, 5.0, 6.0)
    );

    let light = dst.query::<LightSource>().unwrap().get(0).copied().unwrap();
    assert_eq!(light.emitter.range.to_bethesda_units(), 512.0);
    assert_eq!(light.emitter.radiant_intensity.get(), [0.9, 0.6, 0.2]);
    assert_eq!(light.flags, 0x0000_0008);
    assert_eq!(light.dimmer, 0.75);
    assert_eq!(light.intensity, 1.25);
    assert_eq!(light.emitter.falloff_exponent, 2.0);

    let flicker = dst
        .query::<LightFlicker>()
        .unwrap()
        .get(0)
        .copied()
        .unwrap();
    assert_eq!(flicker.period_secs, 0.5);
    assert_eq!(flicker.intensity_amplitude, 0.25);
    assert_eq!(flicker.movement_amplitude, 1.5);
    assert_eq!(flicker.base_translation, [10.0, 20.0, 30.0]);
    assert_eq!(flicker.phase_offset_secs, 0.125);
}

/// #1834 — an actor's layered `ActorValues` (class-auto-calc base plus any
/// `setav`/`modav` console edit) must survive a save → load round-trip.
/// Pre-fix the component was neither registered nor serialised, so a
/// reload dropped every permanent/temporary/damage layer and re-derived
/// only the spawn base.
#[test]
fn actor_values_survive_save_load_round_trip() {
    use byroredux_core::ecs::components::ActorValues;
    const AV_HEALTH: u32 = 0x0000_02C9;
    let reg = build_save_registry();

    let mut src = World::new();
    install_fixture_identity(&mut src);
    src.insert_resource(StringPool::new());
    src.insert_resource(FormIdPool::new());
    let e = src.spawn();
    let mut av = ActorValues::new();
    av.set_base(AV_HEALTH, 100.0); // class auto-calc base
    av.mod_permanent(AV_HEALTH, 25.0); // e.g. a `modav` edit
    av.apply_damage(AV_HEALTH, 40.0);
    src.insert(e, av);

    let snap = save_world(&src, &reg).unwrap();
    let bytes = encode(&snap, reg.schema_fingerprint()).unwrap();
    let decoded = decode(&bytes, reg.schema_fingerprint()).unwrap();

    let mut dst = World::new();
    install_fixture_identity(&mut dst);
    dst.insert_resource(FormIdPool::new());
    restore_world(&mut dst, &reg, &decoded).unwrap();

    let q = dst.query::<ActorValues>().unwrap();
    let (_, restored) = q.iter().next().expect("ActorValues must round-trip");
    // All four layers survive (pre-#1834 the whole component was dropped).
    assert_eq!(restored.current(AV_HEALTH), 85.0, "100 + 25 − 40");
    let layer = restored.get(AV_HEALTH).expect("entry present after reload");
    assert_eq!(layer.base, 100.0);
    assert_eq!(layer.permanent_mod, 25.0);
    assert_eq!(layer.damage, 40.0);
}

#[test]
fn actor_value_save_survives_a_changed_engine_slot() {
    use byroredux_core::ecs::components::{ActorValueAlias, ActorValues, ActorVitals, TimedRestoration, TimedRestorations};
    use byroredux_core::form_id::{PluginId, ENGINE_PLUGIN_ID};
    use byroredux_plugin::esm::reader::GlobalSlot;
    use byroredux_scripting::magic_effects::{ActiveEffect, ActiveMagicEffects, ValueEffect};
    let registry = build_save_registry();
    let identity = |slot| {
        let mut entries = vec![(GlobalSlot::Regular(0), PluginId::from_filename("Oblivion.esm"))];
        if slot == 2 {
            entries.push((GlobalSlot::Regular(1), PluginId::from_filename("added.esp")));
        }
        entries.push((GlobalSlot::Regular(slot), ENGINE_PLUGIN_ID));
        byroredux_scripting::LoadOrderIdentity::new(entries)
    };
    let mut source = World::new();
    source.insert_resource(identity(1));
    source.insert_resource(byroredux_scripting::skills::SkillProgress(std::collections::BTreeMap::from([(0x0100_0020, 12.5)])));
    let actor = source.spawn();
    let old_key = 0x0100_0020;
    let old_health = 0x0100_0009;
    // Exercise the entire executable roster, including the two values that
    // vanilla commands cannot resolve. Compare every layer by durable identity.
    let mut values = ActorValues::from_pairs((1..=72).map(|local| (0x0100_0000 | local, local as f32)));
    values.set_base(old_key, 50.0);
    values.mod_permanent(old_key, 5.0);
    values.apply_damage(old_key, 7.0);
    values.set_base(old_health, 100.0);
    values.apply_damage(old_health, 10.0);
    values.set_base(0x0100_001b, 70.0);
    assert!(values.set_alias(0x0100_001d, ActorValueAlias { current: old_key, base: 0x0100_001b }));
    let expected: Vec<_> = (1..=72).map(|local| {
        let key = 0x0100_0000 | local;
        (local, *values.get(key).unwrap(), *values.get_base(key).unwrap())
    }).collect();
    source.insert(actor, values);
    source.insert(actor, ActorVitals { health: old_health });
    source.insert(actor, TimedRestorations { effects: vec![TimedRestoration { source_form_id: 8, actor_value: old_health, per_second: 2.0, remaining: 3.0 }] });
    let active = ActiveEffect {
        source: 1, mgef: 2, caster: 3, script: 4, duration: 5.0, indefinite: false,
        elapsed: 1.0, started: true, ending: false,
        value: Some(ValueEffect { actor_value: old_key, amount: 5.0, recover: true }),
        ticks: 2, locals: vec![(3, 4.5)], ref_locals: vec![(7, 8)], suspended: false, effect_index: 0,
    };
    let unrelated = ActiveEffect { source: 9, value: None, indefinite: true, ..active.clone() };
    source.insert(actor, ActiveMagicEffects(vec![active.clone(), unrelated.clone()]));
    let mut expected_active = active;
    expected_active.value.as_mut().unwrap().actor_value = 0x0200_0020;
    let snapshot = save_world(&source, &registry).unwrap();
    let bytes = encode(&snapshot, registry.schema_fingerprint()).unwrap();
    let decoded = decode(&bytes, registry.schema_fingerprint()).unwrap();
    let mut destination = World::new();
    destination.insert_resource(identity(2));
    destination.insert_resource(FormIdPool::new());
    restore_world(&mut destination, &registry, &decoded).unwrap();
    let new_key = 0x0200_0020;
    let new_health = 0x0200_0009;
    {
        let restored = destination.get::<ActorValues>(actor).unwrap();
        for (local, current, base) in &expected {
            let key = 0x0200_0000 | local;
            assert_eq!(restored.get(key), Some(current), "current layers for local {local}");
            assert_eq!(restored.get_base(key), Some(base), "base layers for local {local}");
        }
    }
    assert_eq!(destination.get::<ActorValues>(actor).unwrap().current(new_key), 48.0);
    assert_eq!(destination.get::<ActorValues>(actor).unwrap().current(0x0200_001d), 48.0);
    assert_eq!(destination.get::<ActorValues>(actor).unwrap().get_base(0x0200_001d).unwrap().base, 70.0);
    assert_eq!(destination.get::<ActorVitals>(actor).unwrap().health, new_health);
    assert_eq!(destination.get::<TimedRestorations>(actor).unwrap().effects[0].actor_value, new_health);
    assert_eq!(destination.get::<ActiveMagicEffects>(actor).unwrap().0, vec![expected_active.clone(), unrelated.clone()]);
    assert_eq!(destination.resource::<byroredux_scripting::skills::SkillProgress>().0.get(&new_key), Some(&12.5));
    assert_eq!(destination.get::<ActorValues>(actor).unwrap().current(old_key), 0.0);

    // The live-load path remaps the entity separately from the nested keys.
    let mut live = World::new();
    live.insert_resource(identity(2));
    live.spawn();
    let live_actor = live.spawn();
    // SAVE-1: the process-lifetime player keeps the key it was stamped with under the OLD slot; the overlay
    // must replace it with the key resolved against the new identity.
    live.insert(live_actor, ActorVitals { health: old_health });
    let remap = std::collections::HashMap::from([(actor, live_actor)]);
    byroredux_save::apply_deltas(&mut live, &registry, &decoded, &remap,
        &["ActorValues", "ActorVitals", "TimedRestorations", "ActiveMagicEffects"]).unwrap();
    assert_eq!(live.get::<ActorVitals>(live_actor).unwrap().health, new_health, "a live load must re-key the player's vitals");
    assert!(MUTABLE_DELTA_COLUMNS.contains(&"ActorVitals"), "the live overlay must carry ActorVitals");
    {
        let restored = live.get::<ActorValues>(live_actor).unwrap();
        for (local, current, base) in &expected {
            let key = 0x0200_0000 | local;
            assert_eq!(restored.get(key), Some(current), "live current layers for local {local}");
            assert_eq!(restored.get_base(key), Some(base), "live base layers for local {local}");
        }
    }
    assert_eq!(live.get::<ActorValues>(live_actor).unwrap().current(new_key), 48.0);
    assert_eq!(live.get::<ActorValues>(live_actor).unwrap().get_base(0x0200_001d).unwrap().base, 70.0);
    assert_eq!(live.get::<TimedRestorations>(live_actor).unwrap().effects[0].actor_value, new_health);
    assert_eq!(live.get::<ActiveMagicEffects>(live_actor).unwrap().0, vec![expected_active, unrelated]);
}

#[test]
fn actor_value_save_drops_a_missing_plugin_without_reassigning_its_slot() {
    use byroredux_core::ecs::components::ActorValues;
    use byroredux_core::form_id::{PluginId, ENGINE_PLUGIN_ID};
    use byroredux_plugin::esm::reader::GlobalSlot;
    use byroredux_scripting::LoadOrderIdentity;
    let registry = build_save_registry();
    let missing = PluginId::from_filename("removed.esp");
    let mut source = World::new();
    source.insert_resource(LoadOrderIdentity::new(vec![
        (GlobalSlot::Regular(0), PluginId::from_filename("Oblivion.esm")),
        (GlobalSlot::Regular(1), missing),
        (GlobalSlot::Regular(2), ENGINE_PLUGIN_ID),
    ]));
    let actor = source.spawn();
    source.insert(actor, ActorValues::from_pairs([(0x0200_0001, 12.0), (0x0100_0001, 99.0)]));
    let snapshot = save_world(&source, &registry).unwrap();
    let bytes = encode(&snapshot, registry.schema_fingerprint()).unwrap();
    let decoded = decode(&bytes, registry.schema_fingerprint()).unwrap();
    let mut destination = World::new();
    destination.insert_resource(LoadOrderIdentity::new(vec![
        (GlobalSlot::Regular(0), PluginId::from_filename("Oblivion.esm")),
        (GlobalSlot::Regular(1), ENGINE_PLUGIN_ID),
    ]));
    destination.insert_resource(FormIdPool::new());
    restore_world(&mut destination, &registry, &decoded).unwrap();
    let values = destination.get::<ActorValues>(actor).unwrap();
    assert_eq!(values.len(), 1);
    assert_eq!(values.current(0x0100_0001), 12.0, "the removed plugin's value must not claim the engine slot");
}

#[test]
fn actor_value_save_preserves_and_removes_a_constant_ability_after_slot_change() {
    use byroredux_core::ecs::components::ActorValues;
    use byroredux_core::form_id::{PluginId, ENGINE_PLUGIN_ID};
    use byroredux_plugin::esm::{reader::{GameKind, GlobalSlot, SubRecord}, records::{ActorValueRef, EsmIndex, MagicEffectItem, SpelRecord, SpellType, MGEF_FLAG_RECOVER}};
    use byroredux_scripting::{magic::{remove_spell, SpellCatalog}, LoadOrderIdentity, SpellList};

    let master = PluginId::from_filename("Oblivion.esm");
    let added = PluginId::from_filename("added.esp");
    let registry = build_save_registry();
    let mut source = World::new();
    source.insert_resource(LoadOrderIdentity::new(vec![(GlobalSlot::Regular(0), master), (GlobalSlot::Regular(1), ENGINE_PLUGIN_ID)]));
    let actor = source.spawn();
    let mut values = ActorValues::from_pairs([(0x0100_0020, 25.0)]);
    values.mod_permanent(0x0100_0020, 12.0);
    source.insert(actor, values);
    source.insert(actor, SpellList(vec![0x20]));
    let bytes = encode(&save_world(&source, &registry).unwrap(), registry.schema_fingerprint()).unwrap();
    let snapshot = decode(&bytes, registry.schema_fingerprint()).unwrap();

    let mut index = EsmIndex { game: GameKind::Oblivion, ..Default::default() };
    index.install_oblivion_actor_values(GlobalSlot::Regular(2)).unwrap();
    let mut effect_data = vec![0; 36];
    effect_data[..4].copy_from_slice(&(MGEF_FLAG_RECOVER | (1 << 19)).to_le_bytes());
    let effect = byroredux_plugin::esm::records::parse_mgef_for_game(0x10, &[SubRecord { sub_type: *b"DATA", data: effect_data }], GameKind::Oblivion, &None);
    index.magic_effects.insert(0x10, effect);
    index.magic_effects_by_code.insert(*b"FOSK", 0x10);
    index.spells.insert(0x20, SpelRecord { form_id: 0x20, spell_type: SpellType::Ability,
        effects: vec![MagicEffectItem { effect_form_id: u32::from_le_bytes(*b"FOSK"), actor_value: Some(ActorValueRef::Index(31)), magnitude: 12.0, ..Default::default() }],
        ..Default::default() });
    let mut destination = World::new();
    destination.insert_resource(LoadOrderIdentity::new(vec![(GlobalSlot::Regular(0), master), (GlobalSlot::Regular(1), added), (GlobalSlot::Regular(2), ENGINE_PLUGIN_ID)]));
    destination.insert_resource(FormIdPool::new());
    destination.insert_resource(SpellCatalog::from_index(&index));
    restore_world(&mut destination, &registry, &snapshot).unwrap();
    let sneak = 0x0200_0020;
    assert_eq!(destination.get::<ActorValues>(actor).unwrap().current(sneak), 37.0);
    assert!(remove_spell(&destination, actor, 0x20));
    assert_eq!(destination.get::<ActorValues>(actor).unwrap().current(sneak), 25.0);
    assert!(!remove_spell(&destination, actor, 0x20));
}

/// #2014 / SAVE-D1-NEW-01 — the seven M42 AI-procedure runtime-state
/// components must survive a save → load round-trip. Pre-fix, none were
/// registered, so a reload silently dropped them — the sharpest edge
/// being a terminal one-shot marker like `Traveled`: an NPC that had
/// already finished its Travel behavior would come back unfinished and
/// silently redo it. Covers one delta-safe state type (`WanderState`),
/// one terminal marker (`Traveled`), and one `EntityId`-carrying type
/// (`Seated`) — the three distinct save shapes this fix introduces.
#[test]
fn ai_procedure_state_and_terminal_markers_survive_save_load_round_trip() {
    use byroredux_core::ecs::components::{Seated, Traveled, WanderPhase, WanderState};
    let reg = build_save_registry();

    let mut src = World::new();
    src.insert_resource(StringPool::new());
    src.insert_resource(FormIdPool::new());

    let wanderer = src.spawn();
    src.insert(
        wanderer,
        WanderState {
            home: Vec3::new(1.0, 2.0, 3.0),
            target: Vec3::new(4.0, 5.0, 6.0),
            phase: WanderPhase::Paused { remaining: 2.5 },
            pick_count: 7,
        },
    );

    let arrived = src.spawn();
    src.insert(arrived, Traveled);

    let furniture = src.spawn();
    let sitter = src.spawn();
    src.insert(
        sitter,
        Seated {
            furniture,
            animation_restore: Default::default(),
        },
    );

    let snap = save_world(&src, &reg).unwrap();
    let bytes = encode(&snap, reg.schema_fingerprint()).unwrap();
    let decoded = decode(&bytes, reg.schema_fingerprint()).unwrap();

    let mut dst = World::new();
    dst.insert_resource(FormIdPool::new());
    restore_world(&mut dst, &reg, &decoded).unwrap();

    let wq = dst.query::<WanderState>().unwrap();
    let (_, restored_wander) = wq.iter().next().expect("WanderState must round-trip");
    assert_eq!(restored_wander.home, Vec3::new(1.0, 2.0, 3.0));
    assert_eq!(restored_wander.target, Vec3::new(4.0, 5.0, 6.0));
    assert_eq!(
        restored_wander.phase,
        WanderPhase::Paused { remaining: 2.5 }
    );
    assert_eq!(restored_wander.pick_count, 7);
    // #4984 — one query guard at a time: an overlapping test guard records
    // an edge production never takes and reddens BYRO_LOCK_ORDER_CHECK.
    drop(wq);

    let tq = dst.query::<Traveled>().unwrap();
    assert_eq!(
        tq.iter().count(),
        1,
        "Traveled must round-trip — losing it makes an already-arrived NPC redo its Travel"
    );
    drop(tq);

    let sq = dst.query::<Seated>().unwrap();
    let (_, restored_seated) = sq.iter().next().expect("Seated must round-trip");
    // restore_world preserves entity ids verbatim, so the furniture
    // reference survives even though it wasn't a MUTABLE_DELTA_COLUMN.
    assert_eq!(restored_seated.furniture, furniture);
}

/// #2291 — recognized default2StateActivator instances carry live state
/// in two components. Dropping either one reverts the object's behavior
/// or makes GetVMScriptVariable observe stale values after reload.
#[test]
fn two_state_activator_and_script_variables_survive_save_load_round_trip() {
    use byroredux_scripting::{ScriptVariables, TwoStateActivator};

    let reg = build_save_registry();
    let mut src = World::new();
    src.insert_resource(StringPool::new());
    src.insert_resource(FormIdPool::new());

    let activator = src.spawn();
    src.insert(
        activator,
        TwoStateActivator {
            is_open: true,
            is_animating: false,
            do_once: true,
            activated_once: true,
        },
    );
    let mut variables = ScriptVariables::default();
    variables.set_by_name("::isOpen_var", 1.0);
    variables.set_by_name("::isAnimating_var", 0.0);
    src.insert(activator, variables);

    let snapshot = save_world(&src, &reg).unwrap();
    let bytes = encode(&snapshot, reg.schema_fingerprint()).unwrap();
    let decoded = decode(&bytes, reg.schema_fingerprint()).unwrap();

    let mut dst = World::new();
    dst.insert_resource(FormIdPool::new());
    restore_world(&mut dst, &reg, &decoded).unwrap();

    let restored = dst
        .get::<TwoStateActivator>(activator)
        .expect("TwoStateActivator must round-trip");
    assert_eq!(
        *restored,
        TwoStateActivator {
            is_open: true,
            is_animating: false,
            do_once: true,
            activated_once: true,
        }
    );

    let restored_variables = dst
        .get::<ScriptVariables>(activator)
        .expect("ScriptVariables must round-trip");
    assert_eq!(restored_variables.get_by_name("::isOpen_var"), Some(1.0));
    assert_eq!(
        restored_variables.get_by_name("::isAnimating_var"),
        Some(0.0)
    );
}

/// Regression: #2292 (SAVE-D1-09) — `Game.DisablePlayerControls`/
/// `Actor.SetRestrained` lock state must survive a save/load round
/// trip. Pre-fix, neither `PlayerControlState` (a `Resource`) nor
/// `ActorControlState` (a per-actor component) was in
/// `build_save_registry`, so a save taken mid-scripted-sequence
/// silently reset both to their all-enabled / unrestrained defaults
/// on reload.
#[test]
fn player_and_actor_control_state_survive_save_load_round_trip() {
    use byroredux_scripting::{ActorControlState, PlayerControlState};

    let reg = build_save_registry();
    let mut src = World::new();
    src.insert_resource(StringPool::new());
    src.insert_resource(FormIdPool::new());
    src.insert_resource(PlayerControlState {
        movement_enabled: false,
        fighting_enabled: false,
        camera_switching_enabled: true,
        looking_enabled: true,
        sneaking_enabled: false,
        menu_enabled: true,
        activation_enabled: false,
        journal_tabs_enabled: true,
        disabled_pov_type: 1,
        ai_driven: true,
        hud_cart_mode: true,
    });

    let npc = src.spawn();
    src.insert(npc, ActorControlState { restrained: true, ..Default::default() });

    let snapshot = save_world(&src, &reg).unwrap();
    let bytes = encode(&snapshot, reg.schema_fingerprint()).unwrap();
    let decoded = decode(&bytes, reg.schema_fingerprint()).unwrap();

    let mut dst = World::new();
    dst.insert_resource(FormIdPool::new());
    restore_world(&mut dst, &reg, &decoded).unwrap();

    let restored_controls = dst
        .try_resource::<PlayerControlState>()
        .expect("PlayerControlState must round-trip");
    assert!(!restored_controls.movement_enabled);
    assert!(!restored_controls.fighting_enabled);
    assert!(restored_controls.camera_switching_enabled);
    assert!(!restored_controls.sneaking_enabled);
    assert!(!restored_controls.activation_enabled);
    assert_eq!(restored_controls.disabled_pov_type, 1);
    assert!(restored_controls.ai_driven);
    assert!(restored_controls.hud_cart_mode);
    drop(restored_controls);

    let restored_actor = dst
        .get::<ActorControlState>(npc)
        .expect("ActorControlState must round-trip");
    assert!(restored_actor.restrained);
}

/// Regression: #5858 — a bleedout with no recovery time (a game with no
/// `BleedoutRules`) was `f32::INFINITY`, which serde_json writes as `null`,
/// so every later save failed its load-time type check. Both a timed and a
/// timer-less bleedout must decode and restore.
#[test]
fn bleedout_with_and_without_a_recovery_time_survives_save_load_round_trip() {
    use byroredux_scripting::Bleedout;

    let reg = build_save_registry();
    let mut src = World::new();
    src.insert_resource(StringPool::new());
    src.insert_resource(FormIdPool::new());
    let timed = src.spawn();
    src.insert(timed, Bleedout { remaining_secs: Some(12.5) });
    let untimed = src.spawn();
    src.insert(untimed, Bleedout { remaining_secs: None });

    let snapshot = save_world(&src, &reg).unwrap();
    let bytes = encode(&snapshot, reg.schema_fingerprint()).unwrap();
    let decoded = decode(&bytes, reg.schema_fingerprint()).unwrap();

    // `restore_world` runs the load-time type check that rejected `null`.
    let mut dst = World::new();
    dst.insert_resource(FormIdPool::new());
    restore_world(&mut dst, &reg, &decoded).unwrap();
    assert_eq!(
        dst.get::<Bleedout>(timed).map(|state| state.remaining_secs),
        Some(Some(12.5))
    );
    assert_eq!(
        dst.get::<Bleedout>(untimed).map(|state| state.remaining_secs),
        Some(None)
    );
}

/// M47.3 — the ObScript runtime's saved state survives a save and a load: the effects running on an
/// actor (with a script's locals), its drawn-weapon and ignore-crime flags, the player's notes, who
/// killed whom, a forced weather and when each cell was last entered.
#[test]
fn the_obscript_runtime_state_survives_save_load_round_trip() {
    use byroredux_scripting::magic_effects::{ActiveEffect, ActiveMagicEffects, ValueEffect};
    use byroredux_scripting::obscript_state::{CellVisits, ForcedWeather, IgnoreCrime, KillRecords, PipBoyNotes, WeaponDrawn};

    let reg = build_save_registry();
    let mut src = World::new();
    install_fixture_identity(&mut src);
    src.insert_resource(StringPool::new());
    src.insert_resource(FormIdPool::new());
    let actor = src.spawn();
    let effects = ActiveMagicEffects(vec![ActiveEffect {
        source: 0x500,
        mgef: 0x77,
        caster: 0x14,
        script: 0x900,
        duration: 30.0,
        indefinite: false,
        elapsed: 4.5,
        started: true,
        ending: false,
        value: Some(ValueEffect { actor_value: 0x450, amount: -5.0, recover: false }),
        ticks: 4,
        locals: vec![(1, 3.0)],
        ref_locals: vec![(2, 0x0100_0004)],
        suspended: false, effect_index: 0,
    }]);
    src.insert(actor, effects.clone());
    src.insert(actor, WeaponDrawn);
    src.insert(actor, IgnoreCrime);
    let mut research = byroredux_scripting::research::ResearchState::default();
    research.contribute(0x000C_11A5, 0x0000_57C7, 3);
    research.complete(0x000C_11A6);
    src.insert_resource(research.clone());
    let mut notes = PipBoyNotes::default();
    notes.add(0x10);
    notes.add(0x11);
    src.insert_resource(notes.clone());
    let mut kills = KillRecords::default();
    kills.record(0x100, 0x7, Some(0x14));
    src.insert_resource(kills.clone());
    let forced = ForcedWeather { weather: Some(0xE0001), locked: true };
    src.insert_resource(forced);
    let mut visits = CellVisits::default();
    visits.enter(0x40001, 120.5, 72.0);
    src.insert_resource(visits.clone());

    let snapshot = save_world(&src, &reg).unwrap();
    let bytes = encode(&snapshot, reg.schema_fingerprint()).unwrap();
    let decoded = decode(&bytes, reg.schema_fingerprint()).unwrap();

    let mut dst = World::new();
    install_fixture_identity(&mut dst);
    dst.insert_resource(FormIdPool::new());
    dst.insert_resource(byroredux_scripting::research::ResearchState::default());
    dst.insert_resource(PipBoyNotes::default());
    dst.insert_resource(KillRecords::default());
    dst.insert_resource(ForcedWeather::default());
    dst.insert_resource(CellVisits::default());
    restore_world(&mut dst, &reg, &decoded).unwrap();
    assert_eq!(dst.get::<ActiveMagicEffects>(actor).map(|e| e.clone()), Some(effects));
    assert!(dst.has::<WeaponDrawn>(actor) && dst.has::<IgnoreCrime>(actor));
    assert_eq!(*dst.resource::<PipBoyNotes>(), notes);
    assert_eq!(*dst.resource::<byroredux_scripting::research::ResearchState>(), research);
    assert_eq!(*dst.resource::<KillRecords>(), kills);
    assert_eq!(*dst.resource::<ForcedWeather>(), forced);
    assert_eq!(*dst.resource::<CellVisits>(), visits);
}

/// M47.3 — an actor a quest script sent on a package (`AddScriptPackage`)
/// reloads still on it, with the running clock it had.
#[test]
fn a_script_package_survives_save_load_round_trip() {
    use byroredux_scripting::script_packages::ScriptPackage;

    let reg = build_save_registry();
    let mut src = World::new();
    src.insert_resource(StringPool::new());
    src.insert_resource(FormIdPool::new());
    let sent = src.spawn();
    let package = ScriptPackage { package: 0x77, constrained: true, running_secs: Some(3.5) };
    src.insert(sent, package);

    let snapshot = save_world(&src, &reg).unwrap();
    let bytes = encode(&snapshot, reg.schema_fingerprint()).unwrap();
    let decoded = decode(&bytes, reg.schema_fingerprint()).unwrap();

    let mut dst = World::new();
    dst.insert_resource(FormIdPool::new());
    restore_world(&mut dst, &reg, &decoded).unwrap();
    assert_eq!(dst.get::<ScriptPackage>(sent).map(|slot| *slot), Some(package));
}

/// Regression: #6237 (and #2379 before it) — a scripted `.SetMotionType()`
/// must survive a save/load. #2379 saved the `RigidBodyData` column, but its
/// carriers are collision entities stamped with `PhysicsSourceForm`, never
/// `FormIdComponent`, so the live load could never overlay a row onto one
/// (only `restore_world` round-tripped). The change now lives in the
/// FormID-keyed `ReferenceMotionTypeState` ledger, restored before the reload
/// and applied by `cell_loader::spawn` to every collider of the placement.
#[test]
fn reference_motion_type_state_survives_save_load_round_trip() {
    use byroredux_core::ecs::components::MotionType;
    use byroredux_scripting::ReferenceMotionTypeState;

    let reg = build_save_registry();
    let mut src = World::new();
    src.insert_resource(StringPool::new());
    src.insert_resource(FormIdPool::new());
    let mut ledger = ReferenceMotionTypeState::default();
    ledger.set(0x0001_0BF2, MotionType::Dynamic);
    ledger.set(0x0001_0BF3, MotionType::Keyframed);
    src.insert_resource(ledger);

    let snapshot = save_world(&src, &reg).unwrap();
    let bytes = encode(&snapshot, reg.schema_fingerprint()).unwrap();
    let decoded = decode(&bytes, reg.schema_fingerprint()).unwrap();

    let mut dst = World::new();
    dst.insert_resource(FormIdPool::new());
    restore_world(&mut dst, &reg, &decoded).unwrap();
    let restored = dst.resource::<ReferenceMotionTypeState>();
    assert_eq!(restored.override_for(0x0001_0BF2), Some(MotionType::Dynamic));
    assert_eq!(restored.override_for(0x0001_0BF3), Some(MotionType::Keyframed));
    assert_eq!(restored.override_for(0x0001_0BF4), None);
    assert!(
        super::live_load::PRE_RELOAD_RESOURCES.contains(&"ReferenceMotionTypeState"),
        "the spawn path reads the ledger while the reload builds the cell"
    );
    assert!(
        !MUTABLE_DELTA_COLUMNS.contains(&"RigidBodyData"),
        "collider bodies are rebuilt from the NIF; a delta row could never resolve to one"
    );
}

/// Regression: #5688 — `DialogueSpokenInfoForms` was registered at v33
/// (#5367) and reshaped to the `(speaker, INFO)` pair key at v38 (#5300)
/// with no round-trip test: nothing pinned that a Say-Once pair survives
/// the shipped encode/decode as a tuple-keyed set. The say-once
/// *selection* semantics (spoken for A, still available to B) live in
/// the scripting crate's `select_info` tests; this pins the save half —
/// the restored set must keep exactly the spoken pairs, so A stays
/// disqualified and B stays eligible after an F5/F9 cycle.
#[test]
fn dialogue_spoken_info_forms_survive_save_load() {
    use byroredux_scripting::DialogueSpokenInfoForms;
    use std::collections::HashSet;

    let reg = build_save_registry();
    let mut src = World::new();
    src.insert_resource(StringPool::new());
    src.insert_resource(FormIdPool::new());
    src.insert_resource(DialogueSpokenInfoForms(HashSet::from([
        (0x0509_1AAA, 0x0509_1401), // speaker A × INFO 0x401
        (0x0509_1BBB, 0x0509_1402), // speaker B × INFO 0x402
    ])));
    let snapshot = save_world(&src, &reg).unwrap();
    let bytes = encode(&snapshot, reg.schema_fingerprint()).unwrap();
    let decoded = decode(&bytes, reg.schema_fingerprint()).unwrap();

    let mut dst = World::new();
    dst.insert_resource(FormIdPool::new());
    restore_world(&mut dst, &reg, &decoded).unwrap();

    let restored = &*dst.resource::<DialogueSpokenInfoForms>();
    assert_eq!(
        restored.0,
        HashSet::from([(0x0509_1AAA, 0x0509_1401), (0x0509_1BBB, 0x0509_1402)]),
        "both (speaker, INFO) pairs survive verbatim"
    );
    // The say-once predicate `select_info` consults: A's line stays
    // disqualified for A, and B is untouched by A's line.
    assert!(restored.0.contains(&(0x0509_1AAA, 0x0509_1401)));
    assert!(!restored.0.contains(&(0x0509_1BBB, 0x0509_1401)));
}

/// Regression: #2382 (SAVE-D1-17) — a `defaultRumbleOnActivate` lever
/// mid-wait (or already one-shot-fired) must survive a save/load round
/// trip instead of silently resetting to `Active`.
#[test]
fn rumble_on_activate_survives_save_load_round_trip() {
    use byroredux_scripting::papyrus_demo::{RumbleOnActivate, RumbleState};

    let reg = build_save_registry();
    let mut src = World::new();
    src.insert_resource(StringPool::new());
    src.insert_resource(FormIdPool::new());

    let lever = src.spawn();
    src.insert(
        lever,
        RumbleOnActivate {
            camera_intensity: 0.5,
            duration: 1.5,
            repeatable: false,
            shake_left: 0.75,
            shake_right: 0.75,
            state: RumbleState::Busy {
                wait_remaining_secs: 0.9,
            },
        },
    );

    let snapshot = save_world(&src, &reg).unwrap();
    let bytes = encode(&snapshot, reg.schema_fingerprint()).unwrap();
    let decoded = decode(&bytes, reg.schema_fingerprint()).unwrap();

    let mut dst = World::new();
    dst.insert_resource(FormIdPool::new());
    restore_world(&mut dst, &reg, &decoded).unwrap();

    let restored = dst
        .get::<RumbleOnActivate>(lever)
        .expect("RumbleOnActivate must round-trip");
    assert_eq!(restored.camera_intensity, 0.5);
    assert_eq!(restored.duration, 1.5);
    assert!(!restored.repeatable);
    assert_eq!(restored.shake_left, 0.75);
    assert_eq!(restored.shake_right, 0.75);
    assert_eq!(
        restored.state,
        RumbleState::Busy {
            wait_remaining_secs: 0.9
        }
    );
}

/// Regression: #2378 (SAVE-D1-13) — a live `mat.set`-edited `Material`
/// must survive a save/load round trip. Pre-fix, `Material` was absent
/// from `build_save_registry`, so a debug-console material edit
/// silently reverted to whatever the NIF importer produced on reload.
#[test]
fn material_survives_save_load_round_trip() {
    use byroredux_core::ecs::components::material::Material;

    let reg = build_save_registry();
    let mut src = World::new();
    src.insert_resource(StringPool::new());
    src.insert_resource(FormIdPool::new());

    let mesh = src.spawn();
    src.insert(
        mesh,
        Material {
            metalness: 0.9,
            roughness: 0.15,
            alpha: 0.5,
            material_kind: 100, // MATERIAL_KIND_GLASS
            diffuse_color: [0.2, 0.4, 0.6],
            texture_path: Some("textures/edited_by_mat_set.dds".to_owned()),
            ..Material::default()
        },
    );

    let snapshot = save_world(&src, &reg).unwrap();
    let bytes = encode(&snapshot, reg.schema_fingerprint()).unwrap();
    let decoded = decode(&bytes, reg.schema_fingerprint()).unwrap();

    let mut dst = World::new();
    dst.insert_resource(FormIdPool::new());
    restore_world(&mut dst, &reg, &decoded).unwrap();

    let restored = dst.get::<Material>(mesh).expect("Material must round-trip");
    assert_eq!(restored.metalness, 0.9);
    assert_eq!(restored.roughness, 0.15);
    assert_eq!(restored.alpha, 0.5);
    assert_eq!(restored.material_kind, 100);
    assert_eq!(restored.diffuse_color, [0.2, 0.4, 0.6]);
    assert_eq!(
        restored.texture_path.as_deref(),
        Some("textures/edited_by_mat_set.dds")
    );
}

/// Regression: #2381 (SAVE-D1-16) — a fragment suspended mid-
/// `Utility.Wait` must survive a save/load round trip and still fire
/// its queued tail afterward. Pre-fix, `FragmentExecutionQueue` was
/// absent from `build_save_registry`, so a save taken mid-wait
/// silently dropped the pending `SetHudCartMode` the wait was gating.
#[test]
fn fragment_execution_queue_survives_save_load_round_trip_and_resumes() {
    use std::sync::{Arc, Mutex};

    use byroredux_scripting::papyrus_demo::PapyrusPlayerEntity;
    use byroredux_scripting::quest_stages::{QuestStageAdvancedBatch, QuestStageState};
    use byroredux_scripting::translate::effects::{Effect, FragmentProviderCall};
    use byroredux_scripting::{
        fragment_continuation_system, quest_fragment_dispatch_system, FragmentExecutionQueue,
        PapyrusProviderCallback, PapyrusProviderCatalog, PapyrusProviderRuntime,
        PlayerControlState, QuestFormId, QuestStageFragments,
    };
    use byroredux_sdk::identity::PrincipalId;
    use byroredux_sdk::script_function::ScriptValue;

    const Q: QuestFormId = QuestFormId(0x0001_2345);
    let principal = PrincipalId::new("legacy.scripts.saved-fragment").unwrap();

    let reg = build_save_registry();
    let mut src = World::new();
    src.insert_resource(StringPool::new());
    src.insert_resource(FormIdPool::new());
    byroredux_scripting::register(&mut src);
    let player = src.spawn();
    src.insert_resource(PapyrusPlayerEntity(player));
    src.insert_resource(QuestStageState::default());

    {
        let mut frags = src.resource_mut::<QuestStageFragments>();
        frags.insert(
            Q,
            10,
            vec![
                Effect::Wait { seconds: 5.0 },
                Effect::ProviderCall(FragmentProviderCall {
                    route: byroredux_sdk::compatibility::PAPYRUS_GAME_GET_MOD_COUNT_ROUTE
                        .to_owned(),
                    arguments: Vec::new(),
                    principal: Some(principal.clone()),
                }),
                Effect::SetHudCartMode { cart_mode: true },
            ],
        );
    }
    src.resource_mut::<QuestStageState>().set_stage(Q, 10);
    {
        let mut q = src.query_mut::<QuestStageAdvancedBatch>().unwrap();
        q.insert(
            player,
            QuestStageAdvancedBatch(vec![
                byroredux_scripting::quest_stages::QuestStageAdvanced {
                    quest: Q,
                    previous_stage: 0,
                    new_stage: 10,
                    stage_set: true,
                },
            ]),
        );
    }
    quest_fragment_dispatch_system(&src);
    assert_eq!(
        src.resource::<FragmentExecutionQueue>().len(),
        1,
        "Utility.Wait must suspend into FragmentExecutionQueue"
    );
    assert!(!src.resource::<PlayerControlState>().hud_cart_mode);

    let snapshot = save_world(&src, &reg).unwrap();
    let bytes = encode(&snapshot, reg.schema_fingerprint()).unwrap();
    let decoded = decode(&bytes, reg.schema_fingerprint()).unwrap();

    let mut dst = World::new();
    dst.insert_resource(FormIdPool::new());
    restore_world(&mut dst, &reg, &decoded).unwrap();
    dst.insert_resource(PapyrusProviderRuntime::default());
    let calls = Arc::new(Mutex::new(Vec::new()));
    let calls_for_callback = Arc::clone(&calls);
    let callback = Arc::new(
        move |principal: Option<&PrincipalId>, route: &str, _arguments: &[ScriptValue]| {
            calls_for_callback
                .lock()
                .unwrap()
                .push((principal.map(ToString::to_string), route.to_owned()));
            Ok(ScriptValue::Integer(1))
        },
    ) as Arc<PapyrusProviderCallback>;
    byroredux_scripting::set_papyrus_provider_runtime(
        &dst,
        Arc::new(PapyrusProviderCatalog::engine_compatibility()),
        Some(callback),
    );

    assert_eq!(
        dst.resource::<FragmentExecutionQueue>().len(),
        1,
        "FragmentExecutionQueue must round-trip"
    );

    // Resuming after the restored wait still fires the queued tail —
    // proof the round-trip preserved real, resumable effect data, not
    // just an opaque blob.
    fragment_continuation_system(&dst, 5.0);
    assert!(
        dst.resource::<PlayerControlState>().hud_cart_mode,
        "the queued SetHudCartMode effect must still fire after restore"
    );
    assert_eq!(
        *calls.lock().unwrap(),
        vec![(
            Some(principal.to_string()),
            byroredux_sdk::compatibility::PAPYRUS_GAME_GET_MOD_COUNT_ROUTE.to_owned(),
        )],
        "the restored fragment provider call must retain its script owner"
    );
}

/// Regression: #4142 (SAVE-D2-2026-09-11-03) — the `FORMAT_MAJOR` bump
/// that added `Effect::SetLocked` / `Effect::SetLockLevel` (#3159) had no
/// round-trip coverage for either variant. The one existing
/// `FragmentExecutionQueue` round trip queues `Wait` / `ProviderCall` /
/// `SetHudCartMode`, so the exact shape change `FORMAT_MAJOR` exists to
/// protect was never carried across a save boundary by any test.
///
/// Asserted behaviourally rather than by reading the queue back:
/// `PendingFragmentExecution.pending` is `pub(crate)` to
/// `byroredux-scripting`, and running the restored tail proves more than
/// field equality would anyway — it shows the payload values (`level: 99`,
/// `locked: false`) and the VMAD snapshot that resolves their targets all
/// survived intact and still drive real component mutation.
///
/// Two doors on purpose: with one, `SetLocked(false)` removes the `Locked`
/// component and erases the evidence that `SetLockLevel` ran at all.
#[test]
fn lock_effects_survive_save_load_round_trip_and_still_apply() {
    use byroredux_core::ecs::components::{FormIdComponent, Locked};
    use byroredux_core::form_id::{FormIdPair, LocalFormId, PluginId};
    use byroredux_plugin::esm::records::script_instance::{
        PropertyValue, ScriptInstance, ScriptInstanceData, ScriptProperty,
    };
    use byroredux_scripting::papyrus_demo::PapyrusPlayerEntity;
    use byroredux_scripting::quest_stages::{
        QuestStageAdvanced, QuestStageAdvancedBatch, QuestStageState,
    };
    use byroredux_scripting::translate::compose::ObjectRef;
    use byroredux_scripting::translate::effects::Effect;
    use byroredux_scripting::{
        fragment_continuation_system, quest_fragment_dispatch_system, FragmentExecutionQueue,
        QuestFormId, QuestStageFragments,
    };

    const Q: QuestFormId = QuestFormId(0x0001_5159);
    const DOOR_LEVEL: u32 = 0x0000_D001;
    const DOOR_LOCK: u32 = 0x0000_D002;

    let pair = |local: u32| FormIdPair {
        plugin: PluginId::from_filename("LockFixture.esm"),
        local: LocalFormId(local),
    };
    let reg = build_save_registry();

    let mut src = World::new();
    src.insert_resource(StringPool::new());
    src.insert_resource(FormIdPool::new());
    byroredux_scripting::register(&mut src);
    src.register::<Locked>();
    let player = src.spawn();
    src.insert_resource(PapyrusPlayerEntity(player));
    src.insert_resource(QuestStageState::default());

    // Interning order fixes the handle values, so `dst` can reproduce the
    // same pool and resolve the restored `FormIdComponent`s.
    let level_door = src.spawn();
    let fid = src.resource_mut::<FormIdPool>().intern(pair(DOOR_LEVEL));
    src.insert(level_door, FormIdComponent(fid));
    let lock_door = src.spawn();
    let fid = src.resource_mut::<FormIdPool>().intern(pair(DOOR_LOCK));
    src.insert(lock_door, FormIdComponent(fid));

    let stamp = |world: &mut World, e: byroredux_core::ecs::storage::EntityId| {
        world.insert(
            e,
            Locked {
                lock_level: 75,
                key_form_id: Some(0x1234),
            },
        );
    };
    stamp(&mut src, level_door);
    stamp(&mut src, lock_door);

    let property = |name: &str, form_id: u32| ScriptProperty {
        name: name.into(),
        status: 1,
        value: PropertyValue::Object { form_id, alias: -1 },
    };
    let vmad = ScriptInstanceData {
        scripts: vec![ScriptInstance {
            name: "QF_LOCK".into(),
            status: 0,
            properties: vec![
                property("LevelDoor", DOOR_LEVEL),
                property("LockDoor", DOOR_LOCK),
            ],
        }],
        ..Default::default()
    };

    {
        let mut frags = src.resource_mut::<QuestStageFragments>();
        frags.insert_vmad(Q, vmad);
        frags.insert(
            Q,
            10,
            vec![
                // The `Wait` is what suspends the tail into the queue, so
                // the two lock effects are still pending at save time.
                Effect::Wait { seconds: 5.0 },
                Effect::SetLockLevel {
                    target: ObjectRef::Property("::LevelDoor_var".into()),
                    level: 99,
                },
                Effect::SetLocked {
                    target: ObjectRef::Property("::LockDoor_var".into()),
                    locked: false,
                },
            ],
        );
    }
    src.resource_mut::<QuestStageState>().set_stage(Q, 10);
    {
        let mut q = src.query_mut::<QuestStageAdvancedBatch>().unwrap();
        q.insert(
            player,
            QuestStageAdvancedBatch(vec![QuestStageAdvanced {
                quest: Q,
                previous_stage: 0,
                new_stage: 10,
                stage_set: true,
            }]),
        );
    }
    quest_fragment_dispatch_system(&src);
    assert_eq!(
        src.resource::<FragmentExecutionQueue>().len(),
        1,
        "Utility.Wait must suspend the lock effects into FragmentExecutionQueue"
    );
    assert_eq!(
        src.get::<Locked>(level_door).unwrap().lock_level,
        75,
        "the suspended SetLockLevel must not have applied yet"
    );
    assert!(src.get::<Locked>(lock_door).is_some());

    let snapshot = save_world(&src, &reg).unwrap();
    let bytes = encode(&snapshot, reg.schema_fingerprint()).unwrap();
    let decoded = decode(&bytes, reg.schema_fingerprint()).unwrap();

    let mut dst = World::new();
    dst.insert_resource(FormIdPool::new());
    dst.resource_mut::<FormIdPool>().intern(pair(DOOR_LEVEL));
    dst.resource_mut::<FormIdPool>().intern(pair(DOOR_LOCK));
    byroredux_scripting::register(&mut dst);
    dst.register::<Locked>();
    restore_world(&mut dst, &reg, &decoded).unwrap();

    assert_eq!(
        dst.resource::<FragmentExecutionQueue>().len(),
        1,
        "FragmentExecutionQueue must round-trip with the lock effects"
    );

    // `Locked` is not a saved component — the cell loader re-stamps it
    // from XLOC on every load — so re-apply it the way the reload does,
    // then let the restored tail run against it.
    let find = |form_id: u32| {
        byroredux_scripting::condition::resolve_entity_by_global_form_id(&dst, form_id)
            .unwrap_or_else(|| panic!("door 0x{form_id:04X} must survive the round trip"))
    };
    let restored_level_door = find(DOOR_LEVEL);
    let restored_lock_door = find(DOOR_LOCK);
    stamp(&mut dst, restored_level_door);
    stamp(&mut dst, restored_lock_door);

    fragment_continuation_system(&dst, 5.0);

    assert_eq!(
        dst.get::<Locked>(restored_level_door).unwrap().lock_level,
        99,
        "the restored SetLockLevel must carry its authored difficulty (99), \
         not a default or the pre-save 75"
    );
    assert!(
        dst.get::<Locked>(restored_lock_door).is_none(),
        "the restored SetLocked{{ locked: false }} must unlock its door — \
         `Locked`'s absence IS the unlocked state"
    );
    assert!(
        dst.resource::<FragmentExecutionQueue>().is_empty(),
        "the resumed tail must leave the queue"
    );
}

/// Regression: #4136 (SAVE-D1-2026-09-11-02) — a scripted lock/unlock must
/// survive a save/load.
///
/// The other half of #4136 (surviving an in-session cell revisit) is
/// covered by `cell_loader::scripted_lock_gate_tests`; this pins the
/// persistence half, which is what registering the ledger buys.
#[test]
fn reference_lock_state_survives_save_load_round_trip() {
    use byroredux_scripting::{LockOverride, ReferenceLockState};

    const UNLOCKED_DOOR: u32 = 0x0001_0A0A;
    const RELOCKED_DOOR: u32 = 0x0001_0B0B;
    const UNTOUCHED: u32 = 0x0001_0C0C;
    const BROKEN_DOOR: u32 = 0x0001_0D0D;
    const LOCKED_OUT_TERMINAL: u32 = 0x0001_0E0E;

    let reg = build_save_registry();
    let mut src = World::new();
    src.insert_resource(StringPool::new());
    src.insert_resource(FormIdPool::new());
    byroredux_scripting::register(&mut src);

    {
        let mut state = src.resource_mut::<ReferenceLockState>();
        state.set_unlocked(UNLOCKED_DOOR);
        state.set_locked(RELOCKED_DOOR, 90, Some(0xDEAD));
        // #8144 — a broken lock whose Infiltrator retry was spent, and a locked-out
        // terminal still holding its Computer Whiz retry.
        state.set_broken(BROKEN_DOOR, 50, Some(0xBEEF));
        state.spend_retry(BROKEN_DOOR);
        state.set_locked_out(LOCKED_OUT_TERMINAL, 25, None);
    }

    let snapshot = save_world(&src, &reg).unwrap();
    let bytes = encode(&snapshot, reg.schema_fingerprint()).unwrap();
    let decoded = decode(&bytes, reg.schema_fingerprint()).unwrap();

    let mut dst = World::new();
    dst.insert_resource(FormIdPool::new());
    byroredux_scripting::register(&mut dst);
    // A fresh register seeds the empty ledger, so a restore that silently
    // did nothing would be indistinguishable from one that worked — except
    // for these entries.
    assert!(dst.resource::<ReferenceLockState>().is_empty());
    restore_world(&mut dst, &reg, &decoded).unwrap();

    let restored = dst.resource::<ReferenceLockState>();
    assert_eq!(
        restored.override_for(UNLOCKED_DOOR),
        Some(LockOverride::Unlocked),
        "a picked lock must still be open after a save/load — re-stamping the \
         authored XLOC can strand a player behind a door a quest opened"
    );
    assert_eq!(
        restored.override_for(RELOCKED_DOOR),
        Some(LockOverride::Locked {
            lock_level: 90,
            key_form_id: Some(0xDEAD)
        }),
        "a scripted lock must carry its level and key across the boundary"
    );
    assert_eq!(
        restored.override_for(UNTOUCHED),
        None,
        "a reference no script touched must stay absent, so the cell loader \
         still applies its authored XLOC"
    );
    assert_eq!(
        restored.override_for(BROKEN_DOOR),
        Some(LockOverride::Broken {
            lock_level: 50,
            key_form_id: Some(0xBEEF),
            retried: true,
        }),
        "a broken lock and its spent Infiltrator retry must survive a save/load"
    );
    assert_eq!(
        restored.override_for(LOCKED_OUT_TERMINAL),
        Some(LockOverride::LockedOut {
            lock_level: 25,
            key_form_id: None,
            retried: false,
        }),
        "a locked-out terminal and its unspent Computer Whiz retry must survive a save/load"
    );
}

/// Regression: #4143 (SAVE-D2-2026-09-11-04) — `ReferenceEnableState` is
/// registered and drives `cell_loader::spawn::placement_is_disabled`
/// (#3789/#3278), but nothing carried a populated one across an actual
/// serialize/deserialize cycle. The only existing coverage is
/// `live_reload_tests.rs`'s source-order text scan, which checks *when*
/// the resource is restored, never *what* survives.
///
/// The issue describes this as "a `FormId`-keyed map". It is not — the
/// backing field is a private `HashSet<u32>` of raw local form IDs with
/// no `FormId` handle anywhere, so there is no pool-resolution hazard to
/// probe here; the shape risk is simply that a private-field set with no
/// public iterator is easy to leave untested.
#[test]
fn reference_enable_state_survives_save_load_round_trip() {
    use byroredux_scripting::ReferenceEnableState;

    const DISABLED_A: u32 = 0x0001_0A0A;
    const DISABLED_B: u32 = 0x0001_0B0B;
    const LEFT_ENABLED: u32 = 0x0001_0C0C;
    const NEVER_MENTIONED: u32 = 0x0001_0D0D;

    let reg = build_save_registry();
    let mut src = World::new();
    src.insert_resource(StringPool::new());
    src.insert_resource(FormIdPool::new());
    byroredux_scripting::register(&mut src);

    {
        let mut state = src.resource_mut::<ReferenceEnableState>();
        state.set_enabled(DISABLED_A, false);
        state.set_enabled(DISABLED_B, false);
        // Toggled off and back on: must round-trip as enabled, proving the
        // saved value is the live set and not an append-only log.
        state.set_enabled(LEFT_ENABLED, false);
        state.set_enabled(LEFT_ENABLED, true);
    }

    let snapshot = save_world(&src, &reg).unwrap();
    let bytes = encode(&snapshot, reg.schema_fingerprint()).unwrap();
    let decoded = decode(&bytes, reg.schema_fingerprint()).unwrap();

    let mut dst = World::new();
    dst.insert_resource(FormIdPool::new());
    byroredux_scripting::register(&mut dst);
    // A fresh `register` seeds the default (everything enabled), so a
    // restore that silently did nothing would look identical to a restore
    // that worked — except for these two form IDs.
    assert!(dst
        .resource::<ReferenceEnableState>()
        .is_enabled(DISABLED_A));
    restore_world(&mut dst, &reg, &decoded).unwrap();

    let restored = dst.resource::<ReferenceEnableState>();
    assert!(
        !restored.is_enabled(DISABLED_A),
        "a Papyrus Disable() must still be disabled after a save/load cycle"
    );
    assert!(!restored.is_enabled(DISABLED_B));
    assert!(
        restored.is_enabled(LEFT_ENABLED),
        "a reference disabled and then re-enabled before the save must \
         restore as enabled"
    );
    assert!(
        restored.is_enabled(NEVER_MENTIONED),
        "a form ID the ledger never saw must default to enabled"
    );
}

#[test]
fn provider_continuation_queue_survives_save_load_and_resumes() {
    use std::sync::{Arc, Mutex};

    use byroredux_papyrus::parse_script;
    use byroredux_scripting::{
        attach_owned_papyrus_provider_program, lower_provider_program, papyrus_provider_system,
        set_papyrus_provider_form_resolver, set_papyrus_provider_mod_event_publisher,
        set_papyrus_provider_runtime, OnCellLoadEvent, PapyrusProviderCallback,
        PapyrusProviderCatalog, PapyrusProviderContinuationQueue,
    };
    use byroredux_sdk::{
        identity::{FormRef, PrincipalId},
        script_function::ScriptValue,
    };

    let reg = build_save_registry();
    let (script, errors) = parse_script(
        "ScriptName SaveFixture extends Quest\n\
         Event OnLoad()\n\
           String pluginName = \"Update.esm\"\n\
           Game.GetModCount()\n\
           Utility.Wait(5.0)\n\
           Game.IsPluginInstalled(pluginName)\n\
           SendModEvent(\"SaveReady\", \"resumed\", 5.0)\n\
         EndEvent\n",
    )
    .unwrap();
    assert!(errors.is_empty(), "{errors:?}");
    let catalog = Arc::new(PapyrusProviderCatalog::engine_compatibility());
    let program = lower_provider_program(&script, catalog.as_ref())
        .unwrap()
        .unwrap();

    let mut src = World::new();
    src.insert_resource(StringPool::new());
    let mut form_ids = FormIdPool::new();
    let owner_id = form_ids.intern(byroredux_core::form_id::FormIdPair {
        plugin: byroredux_core::form_id::PluginId::from_filename("Fixture.esm"),
        local: byroredux_core::form_id::LocalFormId(0x1234),
    });
    src.insert_resource(form_ids);
    byroredux_scripting::register(&mut src);
    let callback = Arc::new(
        |_principal: Option<&byroredux_sdk::identity::PrincipalId>,
         _route: &str,
         _arguments: &[ScriptValue]| Ok(ScriptValue::None),
    ) as Arc<PapyrusProviderCallback>;
    set_papyrus_provider_runtime(&src, Arc::clone(&catalog), Some(callback));
    let expected_sender = FormRef::new([5; 16], 0x1234);
    set_papyrus_provider_form_resolver(&src, Some(Arc::new(move |_form_id| Ok(expected_sender))));
    let entity = src.spawn();
    src.insert(
        entity,
        byroredux_core::ecs::components::FormIdComponent(owner_id),
    );
    let principal = PrincipalId::new("legacy.scripts.save-fixture").unwrap();
    attach_owned_papyrus_provider_program(&mut src, entity, program, principal.clone());
    src.insert(entity, OnCellLoadEvent);
    papyrus_provider_system(&src, 0.0);
    assert_eq!(src.resource::<PapyrusProviderContinuationQueue>().len(), 1);

    let snapshot = save_world(&src, &reg).unwrap();
    let bytes = encode(&snapshot, reg.schema_fingerprint()).unwrap();
    let decoded = decode(&bytes, reg.schema_fingerprint()).unwrap();

    let mut dst = World::new();
    dst.insert_resource(FormIdPool::new());
    byroredux_scripting::register(&mut dst);
    restore_world(&mut dst, &reg, &decoded).unwrap();
    assert_eq!(dst.resource::<PapyrusProviderContinuationQueue>().len(), 1);

    let resumed_calls = Arc::new(Mutex::new(Vec::new()));
    let resumed_calls_for_callback = Arc::clone(&resumed_calls);
    let callback = Arc::new(
        move |principal: Option<&byroredux_sdk::identity::PrincipalId>,
              route: &str,
              arguments: &[ScriptValue]| {
            resumed_calls_for_callback.lock().unwrap().push((
                principal.map(ToString::to_string),
                route.to_owned(),
                arguments.to_vec(),
            ));
            Ok(ScriptValue::None)
        },
    ) as Arc<PapyrusProviderCallback>;
    set_papyrus_provider_runtime(&dst, catalog, Some(callback));
    let resumed_events = Arc::new(Mutex::new(Vec::new()));
    let resumed_events_for_callback = Arc::clone(&resumed_events);
    set_papyrus_provider_mod_event_publisher(
        &dst,
        Some(Arc::new(move |principal, command| {
            resumed_events_for_callback
                .lock()
                .unwrap()
                .push((principal.clone(), command));
            Ok(())
        })),
    );
    papyrus_provider_system(&dst, 5.0);

    assert!(dst
        .resource::<PapyrusProviderContinuationQueue>()
        .is_empty());
    assert_eq!(
        resumed_calls.lock().unwrap().as_slice(),
        &[(
            Some(principal.to_string()),
            byroredux_sdk::compatibility::PAPYRUS_GAME_IS_PLUGIN_INSTALLED_ROUTE.to_owned(),
            vec![ScriptValue::String("Update.esm".to_owned())],
        )]
    );
    let resumed_events = resumed_events.lock().unwrap();
    assert_eq!(resumed_events.len(), 1);
    assert_eq!(resumed_events[0].0, principal);
    let payload =
        byroredux_sdk::event::LegacySkseModEventPayload::decode(&resumed_events[0].1.payload)
            .unwrap();
    assert_eq!(payload.string_arg, "resumed");
    assert_eq!(payload.number_arg(), 5.0);
    assert_eq!(payload.sender, Some(expected_sender));
}

/// Regression: #2380 (SAVE-D1-15) — the MQ101 cinematic fragment-effect
/// state must survive a save/load round trip. Pre-fix,
/// `ActorCinematicState`/`HorseTetherState`/`CinematicPresentationState`
/// were absent from `build_save_registry`, so a save taken mid-cinematic
/// (riding a tethered cart, mid-`PlayIdle`, non-default sitting rotation)
/// silently reverted to default state on reload.
#[test]
fn cinematic_trio_survives_save_load_round_trip() {
    use byroredux_scripting::{ActorCinematicState, CinematicPresentationState, HorseTetherState};

    let reg = build_save_registry();
    let mut src = World::new();
    src.insert_resource(StringPool::new());
    src.insert_resource(FormIdPool::new());

    let vehicle = src.spawn();
    let actor = src.spawn();
    src.insert(
        actor,
        ActorCinematicState {
            vehicle: Some(vehicle),
            vehicle_local_translation: Some(Vec3::new(1.0, 2.0, 3.0)),
            requested_idle_form_id: Some(0xDEAD_BEEF),
            idle_request_serial: 7,
            ..Default::default()
        },
    );

    let horse = src.spawn();
    let cart = src.spawn();
    src.insert(
        cart,
        HorseTetherState {
            horse,
            horse_local_translation: Vec3::new(4.0, 5.0, 6.0),
            horse_local_rotation: byroredux_core::math::Quat::IDENTITY,
            route_target_form_id: Some(0xBEEF),
        },
    );

    let mut presentation = CinematicPresentationState::default();
    presentation.sitting_rotation_degrees = 42.0;
    src.insert_resource(presentation);

    let snapshot = save_world(&src, &reg).unwrap();
    let bytes = encode(&snapshot, reg.schema_fingerprint()).unwrap();
    let decoded = decode(&bytes, reg.schema_fingerprint()).unwrap();

    let mut dst = World::new();
    dst.insert_resource(FormIdPool::new());
    restore_world(&mut dst, &reg, &decoded).unwrap();

    let restored_actor = dst
        .get::<ActorCinematicState>(actor)
        .expect("ActorCinematicState must round-trip");
    // restore_world preserves entity ids verbatim, so the EntityId
    // reference resolves to the same numeric id it had at save time.
    assert_eq!(restored_actor.vehicle, Some(vehicle));
    assert_eq!(
        restored_actor.vehicle_local_translation,
        Some(Vec3::new(1.0, 2.0, 3.0))
    );
    assert_eq!(restored_actor.requested_idle_form_id, Some(0xDEAD_BEEF));
    assert_eq!(restored_actor.idle_request_serial, 7);
    // Release the component guard before the next acquisition — holding it
    // across another storage's lock records the reverse of a production
    // order (#5032).
    drop(restored_actor);

    let restored_tether = dst
        .get::<HorseTetherState>(cart)
        .expect("HorseTetherState must round-trip");
    assert_eq!(restored_tether.horse, horse);
    assert_eq!(
        restored_tether.horse_local_translation,
        Vec3::new(4.0, 5.0, 6.0)
    );
    drop(restored_tether);

    let restored_presentation = dst
        .try_resource::<CinematicPresentationState>()
        .expect("CinematicPresentationState must round-trip");
    assert_eq!(restored_presentation.sitting_rotation_degrees, 42.0);
}

/// #1835 — every gameplay-state component `NpcSpawnJob` stamps on an
/// NPC placement root must be a deliberate save decision: registered in
/// [`build_save_registry`] (persisted + restored) XOR listed as
/// re-derived-from-static-ESM-at-respawn (write-once, no runtime mutator,
/// so not saving it is a correct no-op). A new spawn-stamp that is neither
/// — or one wrongly in both — trips this test. This is the structural
/// guard the `ActorValues` (#1834) gap lacked, so the pattern can't
/// silently repeat a third time.
///
/// Manually maintained — Rust has no reflection over `world.insert` sites,
/// same tripwire philosophy as `delta_columns_carry_only_session_stable_fields`.
/// When a runtime mutator lands for a re-derived type (leveling XP,
/// `AddPerk`, a faction-rank command), register it AND drop it from the
/// allowlist in the SAME commit (per #1835).
#[test]
fn npc_spawn_stamped_components_are_saved_or_intentionally_rederived() {
    // Persistent gameplay-state components stamped on the placement root by
    // `NpcSpawnJob::advance` + its `stamp_*` helpers (`npc_spawn/resumable/`). Pure
    // placement scaffolding (Parent/Children), GPU handles, and transient
    // markers are out of scope — this guards actor state, the #1834 class.
    const NPC_SPAWN_STAMPED: &[&str] = &[
        "Transform",
        "Name",
        "Inventory",
        "EquipmentSlots",
        "ActorValues",
        // #3027 — registered (not re-derived), so it satisfies the XOR
        // below via `saved`, not `REDERIVED_NOT_SAVED`. It is a delta
        // column since SAVE-1 (see the registration-site comment in
        // `registry.rs`).
        "ActorVitals",
        // #3762 — CREA.DATA.Damage, stamped by `stamp_creature_attack`.
        "CreatureAttack",
        "FactionRanks",
        "CharacterLevel",
        "Background",
        "Perks",
        "AmbientPackageRuntime",
        // #4823 — the two #4414/#4415 stamps this list missed.
        // `CombatDisposition` is armed at finalize (#4817), `SpellList` by
        // `stamp_spell_list`, now even when empty (#4822).
        "CombatDisposition",
        "SpellList",
    ];
    // Re-derived from static ESM `NPC_` data. Most entries are write-once;
    // AmbientPackageRuntime is the deliberate exception: a save load
    // re-seats the winner from PKID plus restored clock/CTDA state before
    // the saved procedure state is overlaid (#4815), so persisting its
    // cached winner is unnecessary.
    //
    // #2947 — CharacterLevel was exempt here only while no leveling runtime
    // existed. M47.2's Fallout kill experience accumulates `xp` and rolls
    // levels, so it is registered now (a replacing column beside Perks), and
    // the `validate_progression_state` guard for the unregistered case retired.
    //
    // Perks is now persisted, including authoritative absence on live reload.
    // Its ranks select conditional consumable effects and must not come from
    // the outgoing session when loading an earlier player state.
    const REDERIVED_NOT_SAVED: &[&str] = &[
        "CreatureAttack",
        "FactionRanks",
        "Background",
        // M42.9 — rebuilt from NPC_.PKID plus the restored clock/CTDA
        // state: on a save load by `reseat_ambient_packages_after_restore`
        // before the procedure-state overlay (#4815), otherwise on the first
        // ambient-package tick after a cell reload.
        "AmbientPackageRuntime",
        // #4414 — AIDT, immutable authored data re-read through the Use AI
        // Data terminal on every spawn. (`SpellList` is NOT here: AddSpell/
        // RemoveSpell mutate it, so it is registered — #4415.)
        "CombatDisposition",
    ];

    let registered: std::collections::HashSet<&str> =
        build_save_registry().component_names().collect();

    for name in NPC_SPAWN_STAMPED {
        let saved = registered.contains(name);
        let rederived = REDERIVED_NOT_SAVED.contains(name);
        assert!(
            saved ^ rederived,
            "NPC-spawn-stamped {name:?}: must be EITHER registered in \
             build_save_registry (saved={saved}) OR in REDERIVED_NOT_SAVED \
             (rederived={rederived}) — never both/neither. If it gained a \
             runtime mutator without deterministic reload re-derivation, \
             register it (#1834); otherwise document that re-derivation \
             here (#1835).",
        );
    }
}

#[test]
fn character_controller_breath_state_survives_live_delta_overlay() {
    use byroredux_core::ecs::components::FormIdComponent;
    use byroredux_core::form_id::{FormIdPair, LocalFormId, PluginId};
    use byroredux_physics::CharacterController;

    let pair = FormIdPair {
        plugin: PluginId::from_filename("Player.esm"),
        local: LocalFormId(0x14),
    };
    let registry = build_save_registry();
    let mut saved = World::new();
    saved.insert_resource(StringPool::new());
    saved.insert_resource(FormIdPool::new());
    let old = saved.spawn();
    let fid = saved.resource_mut::<FormIdPool>().intern(pair);
    saved.insert(old, FormIdComponent(fid));
    let mut controller = CharacterController::HUMAN;
    controller.breath_remaining = 12.25;
    controller.drowning_damage_accumulator = 0.625;
    saved.insert(old, controller);
    let snapshot = save_world(&saved, &registry).unwrap();

    let mut live = World::new();
    live.insert_resource(FormIdPool::new());
    let current = live.spawn();
    let fid = live.resource_mut::<FormIdPool>().intern(pair);
    live.insert(current, FormIdComponent(fid));
    let mut stale = CharacterController::HUMAN;
    stale.breath_remaining = 0.2;
    stale.drowning_damage_accumulator = 9.0;
    live.insert(current, stale);

    let remap = byroredux_save::build_form_id_remap(&live, &registry, &snapshot);
    byroredux_save::apply_deltas(
        &mut live,
        &registry,
        &snapshot,
        &remap,
        MUTABLE_DELTA_COLUMNS,
    )
    .unwrap();
    let query = live.query::<CharacterController>().unwrap();
    let restored = query.get(current).unwrap();
    assert_eq!(restored.breath_remaining, 12.25);
    assert_eq!(restored.drowning_damage_accumulator, 0.625);
}

/// Regression: #5027 / #5052 — the player entity outlives the load's cell
/// reload, so a `Dead` marker or a lazily inserted `ActorControlState`
/// from the pre-load session must be cleared when the loaded save carries
/// no row for the player. Both columns are replacing registrations, so an
/// encoded snapshot keeps them as `[]` and the overlay treats the missing
/// row as authoritative. A saved `Dead` row on a matched NPC still applies.
#[test]
fn dead_and_restraint_cleared_on_live_player_by_saved_absence() {
    use byroredux_core::ecs::components::{Dead, FormIdComponent};
    use byroredux_core::form_id::{FormIdPair, LocalFormId, PluginId};
    use byroredux_scripting::ActorControlState;

    fn placement(world: &mut World, local: u32) -> byroredux_core::ecs::EntityId {
        let entity = world.spawn();
        let fid = world.resource_mut::<FormIdPool>().intern(FormIdPair {
            plugin: PluginId::from_filename("Player.esm"),
            local: LocalFormId(local),
        });
        world.insert(entity, FormIdComponent(fid));
        entity
    }

    let registry = build_save_registry();
    let mut saved = World::new();
    saved.insert_resource(StringPool::new());
    saved.insert_resource(FormIdPool::new());
    let _player = placement(&mut saved, 0x14);
    let corpse = placement(&mut saved, 0x200);
    saved.insert(corpse, Dead);
    let snapshot = save_world(&saved, &registry).unwrap();
    let bytes = encode(&snapshot, registry.schema_fingerprint()).unwrap();
    let decoded = decode(&bytes, registry.schema_fingerprint()).unwrap();
    assert!(
        decoded.components.contains_key("ActorControlState"),
        "a replacing column must survive encode as [] to express absence"
    );

    let mut live = World::new();
    live.insert_resource(FormIdPool::new());
    live.spawn(); // No saved entity may match by numeric EntityId.
    let new_corpse = placement(&mut live, 0x200);
    let new_player = placement(&mut live, 0x14);
    live.insert(new_player, Dead);
    live.insert(new_player, ActorControlState { restrained: true, ..Default::default() });

    let remap = byroredux_save::build_form_id_remap(&live, &registry, &decoded);
    byroredux_save::apply_deltas(&mut live, &registry, &decoded, &remap, MUTABLE_DELTA_COLUMNS)
        .unwrap();

    assert!(
        live.get::<Dead>(new_player).is_none(),
        "a save where the player was alive must clear the live Dead marker"
    );
    assert!(
        live.get::<ActorControlState>(new_player).is_none(),
        "a save with no restraint row must clear the live restraint"
    );
    assert!(
        live.get::<Dead>(new_corpse).is_some(),
        "a saved Dead row on a matched NPC must still apply"
    );
}

/// Exercise the shipped serializer and live overlay, not just cloning the
/// post-loot components. Entity IDs and interned FormIds deliberately differ
/// between the saved and respawned worlds.
#[test]
fn container_and_corpse_loot_survive_encoded_live_overlay() {
    use byroredux_core::ecs::components::{
        Dead, EquipmentSlots, EquippedWeapon, FormIdComponent, Inventory, InventoryIndex, ItemStack,
    };
    use byroredux_core::ecs::resources::{ItemInstance, ItemInstancePool};
    use byroredux_core::form_id::{FormIdPair, LocalFormId, PluginId};
    use byroredux_plugin::esm::records::{container::parse_cont, EsmIndex};
    use byroredux_scripting::{ActivateEvent, SceneAliasCandidate};

    fn placement(world: &mut World, local: u32) -> byroredux_core::ecs::EntityId {
        let entity = world.spawn();
        let fid = world.resource_mut::<FormIdPool>().intern(FormIdPair {
            plugin: PluginId::from_filename("LootFixture.esm"),
            local: LocalFormId(local),
        });
        world.insert(entity, FormIdComponent(fid));
        entity
    }
    fn seed(
        world: &mut World,
        player: byroredux_core::ecs::EntityId,
        chest: byroredux_core::ecs::EntityId,
        corpse: byroredux_core::ecs::EntityId,
        stacks: &[ItemStack],
    ) {
        world.insert_resource(crate::systems::PlayerEntity(Some(player)));
        world.insert(
            player,
            Inventory {
                items: vec![ItemStack::new(0x1111, 1)],
            },
        );
        let mut player_slots = EquipmentSlots::new();
        player_slots.equip(1 << 12, InventoryIndex(0));
        world.insert(player, player_slots);
        world.insert(
            chest,
            Inventory {
                items: vec![ItemStack::new(0x2222, 10)],
            },
        );
        world.insert(
            chest,
            SceneAliasCandidate {
                base_form_id: 0xCAFE,
                ..Default::default()
            },
        );
        world.insert(
            corpse,
            Inventory {
                items: stacks.to_vec(),
            },
        );
        let mut equipment = EquipmentSlots::new();
        equipment.equip(0b110, InventoryIndex(0));
        equipment.equip_weapon(InventoryIndex(1));
        world.insert(corpse, equipment);
        world.insert(
            corpse,
            EquippedWeapon {
                inventory_index: InventoryIndex(1),
                base_form_id: 0x4444,
                damage: 12.0,
                reach: 1.0,
                speed: 1.0,
            },
        );
    }
    let registry = build_save_registry();
    let mut index = EsmIndex::default();
    index
        .containers
        .insert(0xCAFE, parse_cont(0xCAFE, &[], &None));
    let mut saved = World::new();
    saved.insert_resource(StringPool::new());
    saved.insert_resource(FormIdPool::new());
    let mut pool = ItemInstancePool::new();
    let armor = pool.allocate(ItemInstance::default());
    let weapon = pool.allocate(ItemInstance::default());
    saved.insert_resource(pool);
    byroredux_scripting::register(&mut saved);
    crate::inventory::install_catalog(&mut saved, &index);
    let player = placement(&mut saved, 0x14);
    let chest = placement(&mut saved, 0x100);
    let corpse = placement(&mut saved, 0x200);
    let corpse_stacks = [
        ItemStack {
            base_form_id: 0x3333,
            count: 1,
            instance: Some(armor),
        },
        ItemStack {
            base_form_id: 0x4444,
            count: 1,
            instance: Some(weapon),
        },
    ];
    seed(&mut saved, player, chest, corpse, &corpse_stacks);
    saved.insert(corpse, Dead);
    let before = save_world(&saved, &registry).unwrap();
    for target in [chest, corpse] {
        saved.insert(target, ActivateEvent { activator: player });
    }
    crate::inventory::container_loot_system(&saved, 0.0);
    let expected = saved.get::<Inventory>(player).unwrap().items.clone();
    assert_eq!(expected.len(), 4);
    let after = save_world(&saved, &registry).unwrap();

    for (looted, snapshot) in [(false, before), (true, after)] {
        let bytes = encode(&snapshot, registry.schema_fingerprint()).unwrap();
        let decoded = decode(&bytes, registry.schema_fingerprint()).unwrap();
        let mut live = World::new();
        live.insert_resource(StringPool::new());
        live.insert_resource(FormIdPool::new());
        live.spawn(); // No saved entity may match by numeric EntityId.
        live.spawn();
        live.spawn();
        let new_corpse = placement(&mut live, 0x200);
        let new_chest = placement(&mut live, 0x100);
        let new_player = placement(&mut live, 0x14);
        byroredux_scripting::register(&mut live);
        crate::inventory::install_catalog(&mut live, &index);
        seed(&mut live, new_player, new_chest, new_corpse, &corpse_stacks);
        byroredux_save::restore_resources(&mut live, &registry, &decoded).unwrap();
        let remap = byroredux_save::build_form_id_remap(&live, &registry, &decoded);
        assert_eq!(remap.get(&player), Some(&new_player));
        assert_eq!(remap.get(&corpse), Some(&new_corpse));
        byroredux_save::apply_deltas(
            &mut live,
            &registry,
            &decoded,
            &remap,
            MUTABLE_DELTA_COLUMNS,
        )
        .unwrap();
        assert_eq!(crate::combat::reconcile_dead_actor_runtime_state(&live), 1);
        assert_eq!(live.get::<Inventory>(new_chest).unwrap().is_empty(), looted);
        assert_eq!(
            live.get::<Inventory>(new_corpse).unwrap().is_empty(),
            looted
        );
        assert_eq!(live.get::<EquippedWeapon>(new_corpse).is_none(), looted);
        assert_eq!(
            live.get::<EquipmentSlots>(new_corpse)
                .unwrap()
                .weapon
                .is_none(),
            looted
        );
        assert_eq!(
            live.get::<EquipmentSlots>(new_player).unwrap().at(12),
            Some(InventoryIndex(0))
        );
        assert!(live.resource::<ItemInstancePool>().get(armor).is_some());
        assert!(live.resource::<ItemInstancePool>().get(weapon).is_some());
        assert!(
            live.get::<ActivateEvent>(new_corpse).is_none(),
            "transient activations must not be saved"
        );
        for target in [new_chest, new_corpse] {
            live.insert(
                target,
                ActivateEvent {
                    activator: new_player,
                },
            );
        }
        crate::inventory::container_loot_system(&live, 0.0);
        let mut actual = live.get::<Inventory>(new_player).unwrap().items.clone();
        let mut expected = expected.clone();
        // Sparse-set iteration order is not a saved inventory-order promise.
        actual.sort_by_key(|stack| stack.base_form_id);
        expected.sort_by_key(|stack| stack.base_form_id);
        assert_eq!(
            actual, expected,
            "reloaded loot must neither duplicate nor disappear"
        );
    }
}

/// Regression: #5255 — the post-load player cleanup must drop BOTH gear
/// handoff queues. #5034 covered the import half; the release sibling
/// (#5028) survived on the process-lifetime body, and the gear loader
/// drains releases AFTER `step_save_loads` in the frame — so a release
/// queued before the load despawned a gear root the reload's
/// `reconcile_worn_gear` just revealed for the loaded slots, and nothing
/// re-imported it. Both queues are runtime scratch; the restored
/// Inventory is the authority and the next genuine event re-queues.
#[test]
fn load_clears_both_player_gear_handoff_queues() {
    let mut world = World::new();
    world.register::<crate::npc_spawn::PendingGearImport>();
    world.register::<crate::npc_spawn::PendingGearRelease>();
    let player = world.spawn();
    world.insert(
        player,
        crate::npc_spawn::PendingGearImport {
            form_id: 0xAAA,
            paths: vec![r"meshes\armor\pre_load.nif".to_string()],
        },
    );
    world.insert(
        player,
        crate::npc_spawn::PendingGearRelease {
            form_ids: vec![0xBBB],
        },
    );

    clear_player_gear_handoff_scratch(&mut world, player);

    assert!(
        world
            .get::<crate::npc_spawn::PendingGearImport>(player)
            .is_none(),
        "the #5034 import queue must still be dropped at load"
    );
    assert!(
        world
            .get::<crate::npc_spawn::PendingGearRelease>(player)
            .is_none(),
        "the #5028 release queue must be dropped beside it (#5255) — a \
         surviving release would despawn restored gear when the gear \
         loader steps later in the frame"
    );
}

/// #5394 (GAME-D7-2026-10-08-01) — the Story Manager's per-quest event
/// fill survives a save/load as reference FormIds (the session slots are
/// not saved): a restored SM quest's `FromEvent` aliases can re-resolve
/// their victim/killer instead of staying unbound for the rest of the save.
#[test]
fn story_event_alias_fill_survives_save_load_as_reference_forms() {
    use byroredux_scripting::{QuestFormId, StoryEventAliasFill, StoryEventFill};

    let reg = build_save_registry();
    let mut src = World::new();
    src.insert_resource(FormIdPool::new());
    byroredux_scripting::register(&mut src);
    let victim = src.spawn();
    src.insert_resource(StoryEventAliasFill(
        [(
            QuestFormId(0x0004_0001),
            StoryEventFill {
                slots: byroredux_scripting::condition::EventDataSlots {
                    reference_1: Some(victim),
                    reference_2: None,
                    location_1: None,
                    location_2: Some(0x0001_8A56),
                    ..Default::default()
                },
                reference_forms: [Some(0x0005_0001), Some(0x14)],
            },
        )]
        .into_iter()
        .collect(),
    ));
    let snapshot = save_world(&src, &reg).unwrap();
    let bytes = encode(&snapshot, reg.schema_fingerprint()).unwrap();
    let decoded = decode(&bytes, reg.schema_fingerprint()).unwrap();

    let mut dst = World::new();
    dst.insert_resource(FormIdPool::new());
    byroredux_scripting::register(&mut dst);
    restore_world(&mut dst, &reg, &decoded).unwrap();

    let fills = dst.try_resource::<StoryEventAliasFill>().expect("restored");
    let fill = fills.0.get(&QuestFormId(0x0004_0001)).expect("the quest's fill restored");
    assert_eq!(fill.reference_forms, [Some(0x0005_0001), Some(0x14)]);
    assert_eq!(
        fill.slots,
        byroredux_scripting::condition::EventDataSlots::default(),
        "session EntityIds are not carried across a save"
    );
}

/// M47.2 — quest-script property writes survive a save/load; the authored
/// VMAD defaults do not travel in the save (they are re-derived from the
/// load order), so a restored world that re-installs them reads both.
#[test]
fn quest_script_variable_writes_survive_save_load() {
    use byroredux_plugin::esm::records::script_instance::{
        PropertyValue, ScriptInstance, ScriptInstanceData, ScriptProperty,
    };
    use byroredux_scripting::{QuestFormId, QuestScriptVariables};

    let quest = QuestFormId(0x0004_4B4B);
    let authored = ScriptInstanceData {
        version: 5,
        object_format: 2,
        scripts: vec![ScriptInstance {
            name: "MS11QuestScript".into(),
            status: 0,
            properties: vec![ScriptProperty {
                name: "FriendsKilled".into(),
                status: 1,
                value: PropertyValue::Int32(2),
            }],
        }],
    };
    let reg = build_save_registry();
    let mut src = World::new();
    src.insert_resource(FormIdPool::new());
    byroredux_scripting::register(&mut src);
    byroredux_scripting::install_quest_script_variables(&mut src, [(quest.0, &authored)]);
    src.resource_mut::<QuestScriptVariables>().set(
        quest,
        QuestScriptVariables::property_key("GetInHjerimTovaPointer"),
        1.0,
    );
    let snapshot = save_world(&src, &reg).unwrap();
    let bytes = encode(&snapshot, reg.schema_fingerprint()).unwrap();
    let decoded = decode(&bytes, reg.schema_fingerprint()).unwrap();

    let mut dst = World::new();
    dst.insert_resource(FormIdPool::new());
    byroredux_scripting::register(&mut dst);
    restore_world(&mut dst, &reg, &decoded).unwrap();
    {
        let restored = dst.resource::<QuestScriptVariables>();
        assert_eq!(
            restored.get(quest, QuestScriptVariables::property_key("GetInHjerimTovaPointer")),
            Some(1.0)
        );
        assert_eq!(
            restored.get(quest, QuestScriptVariables::property_key("FriendsKilled")),
            None,
            "authored defaults are not serialized"
        );
    }
    byroredux_scripting::install_quest_script_variables(&mut dst, [(quest.0, &authored)]);
    let read = |name| {
        byroredux_scripting::quest_variable(&dst, quest, QuestScriptVariables::property_key(name))
    };
    assert_eq!(read("FriendsKilled"), Some(2.0), "the reinstalled authored default");
    assert_eq!(read("GetInHjerimTovaPointer"), Some(1.0), "a reinstall keeps the restored writes");
}

/// #5366 Phase 3 — Story Manager node-policy state survives save/load,
/// and the restored state still gates: a pool entry inside its RNAM
/// window at save time stays blocked after the load (the quickload
/// cannot resurrect a fired radiant).
#[test]
fn story_manager_node_state_survives_save_load_and_still_gates() {
    use byroredux_plugin::esm::records::{SmNodeKind, SmNodePolicies, SmNodeRecord, SmQuestLink};
    use byroredux_scripting::{
        install_story_manager, story_manager_dispatch_system, StoryClock, StoryEvent,
        StoryManagerNodeState, StoryManagerRng,
    };
    use byroredux_scripting::quest_stages::QuestStageState;
    use std::collections::HashMap;

    let reg = build_save_registry();
    let mut src = World::new();
    src.insert_resource(FormIdPool::new());
    byroredux_scripting::register(&mut src);

    // One KILL node, pool of two, the first carrying a 48h reset window.
    let node = SmNodeRecord {
        form_id: 30,
        parent: 10,
        previous_sibling: 0,
        kind: SmNodeKind::Quest,
        quests: vec![
            SmQuestLink {
                form_id: 0x111,
                reset_hours: 48.0,
                ..Default::default()
            },
            SmQuestLink {
                form_id: 0x222,
                reset_hours: 0.0,
                ..Default::default()
            },
        ],
        policies: SmNodePolicies {
            shares_event: true,
            ..Default::default()
        },
        ..Default::default()
    };
    let root = SmNodeRecord {
        form_id: 10,
        parent: 0,
        kind: SmNodeKind::Event,
        event_mnemonic: Some(*b"KILL"),
        ..Default::default()
    };
    let records: HashMap<u32, SmNodeRecord> =
        [(30u32, node), (10u32, root)].into_iter().collect();
    install_story_manager(&mut src, &records);
    src.insert_resource(QuestStageState::default());
    src.insert_resource(StoryClock { hours: 100.0 });

    let fire = |world: &mut World| {
        let actor = world.spawn();
        if let Some(mut events) = world.query_mut::<StoryEvent>() {
            events.insert(
                actor,
                StoryEvent {
                    mnemonic: *b"KILL",
                    reference_1: actor,
                    reference_2: None,
                    location_1: None,
                    location_2: None,
                    scripted: None,
                },
            );
        }
        story_manager_dispatch_system(world);
    };
    fire(&mut src);
    {
        let mut stages = src.try_resource_mut::<QuestStageState>().unwrap();
        stages.stop(byroredux_scripting::QuestFormId(0x111));
    }
    // F5: save at hour 110, then advance past the encode/decode dance.
    src.insert_resource(StoryClock { hours: 110.0 });
    let snapshot = save_world(&src, &reg).unwrap();
    let bytes = encode(&snapshot, reg.schema_fingerprint()).unwrap();
    let decoded = decode(&bytes, reg.schema_fingerprint()).unwrap();

    let mut dst = World::new();
    dst.insert_resource(FormIdPool::new());
    byroredux_scripting::register(&mut dst);
    install_story_manager(&mut dst, &records);
    dst.insert_resource(StoryClock { hours: 111.0 });
    restore_world(&mut dst, &reg, &decoded).unwrap();

    // The restored marks carried: entry 0 fired at hour 100.
    {
        let state = dst.try_resource::<StoryManagerNodeState>().unwrap();
        let runtime = state.nodes.get(&30).expect("node state restored");
        assert_eq!(runtime.fired, vec![true]);
        assert_eq!(runtime.last_fire_hours, vec![100.0]);
    }
    // And they still gate: at hour 111 the 48h window (fired at 100)
    // blocks entry 0, so a re-fire starts the windowless entry 1.
    fire(&mut dst);
    let stages = dst.try_resource_mut::<QuestStageState>().unwrap();
    assert!(stages.is_running(byroredux_scripting::QuestFormId(0x222)));
    drop(stages);
    {
        let stages = dst.try_resource::<QuestStageState>().unwrap();
        assert!(
            !stages.is_running(byroredux_scripting::QuestFormId(0x111)),
            "the restored reset window must block the pre-save fire's \
             entry — the quickload cannot resurrect it"
        );
    }
    let _ = StoryManagerRng::default();
}

/// PERK-BODY-002 -- a perk-granted ability spell is in the reloaded `SpellList` exactly once, and its value
/// change is counted once in the reloaded `ActorValues`: both columns are saved, so the reconcile that runs
/// after the load finds the spell already applied and adds nothing (docs/prd/perk-entry-points.md §10 Q7).
#[test]
fn a_perk_granted_ability_survives_save_load_with_one_spell_and_one_value_change() {
    use byroredux_core::character::Perks;
    use byroredux_core::ecs::components::ActorValues;
    use byroredux_plugin::esm::reader::GameKind;
    use byroredux_plugin::esm::records::{
        ActorValueRef, AvifRecord, EsmIndex, MagicArchetype, MagicEffectItem, MgefRecord, PerkEntry,
        PerkEntryBody, PerkRecord, SpelRecord, SpellType, MGEF_FLAG_RECOVER,
    };
    use byroredux_scripting::{perk_entry_points, SpellCatalog, SpellList};

    const HEALTH: u32 = 0x0000_02C9;
    const PERK: u32 = 0x0001_0000;
    const SPELL: u32 = 0x0000_0020;
    const FORTIFY: u32 = 0x0000_0010;

    let mut index = EsmIndex { game: GameKind::Fallout3NV, ..Default::default() };
    index.character_rules = byroredux_core::character::CharacterRulesProfile::FALLOUT_NEW_VEGAS;
    index.actor_values.insert(HEALTH, AvifRecord { form_id: HEALTH, ..Default::default() });
    index.magic_effects.insert(
        FORTIFY,
        MgefRecord {
            form_id: FORTIFY,
            effect_flags: MGEF_FLAG_RECOVER,
            archetype: Some(MagicArchetype::ValueModifier),
            primary_actor_value: Some(ActorValueRef::Form(HEALTH)),
            ..Default::default()
        },
    );
    index.spells.insert(
        SPELL,
        SpelRecord {
            form_id: SPELL,
            spell_type: SpellType::Ability,
            effects: vec![MagicEffectItem { effect_form_id: FORTIFY, magnitude: 25.0, area: 0, duration: 0, actor_value: None, script_form_id: 0, range: None, script_school: None, conditions: Vec::new() }],
            ..Default::default()
        },
    );
    index.perks.insert(
        PERK,
        PerkRecord {
            form_id: PERK,
            entries: vec![PerkEntry {
                rank: 0,
                priority: 0,
                body: PerkEntryBody::Ability { spell_form_id: SPELL },
                condition_tabs: Vec::new(),
            }],
            ..Default::default()
        },
    );
    let boot = |world: &mut World| {
        install_fixture_identity(world);
        byroredux_scripting::register(world);
        world.register::<Perks>();
        world.register::<ActorValues>();
        perk_entry_points::install_perk_entry_points(world, &index);
        world.insert_resource(SpellCatalog::from_index(&index));
    };

    let reg = build_save_registry();
    let mut src = World::new();
    src.insert_resource(StringPool::new());
    src.insert_resource(FormIdPool::new());
    boot(&mut src);
    let actor = src.spawn();
    let mut values = ActorValues::new();
    values.set_base(HEALTH, 100.0);
    src.insert(actor, values);
    src.insert(actor, SpellList::default());
    let mut perks = Perks::default();
    perks.set_rank(PERK, 1);
    src.insert(actor, perks);
    perk_entry_points::reconcile_perk_bodies(&src);
    assert_eq!(src.get::<ActorValues>(actor).unwrap().current(HEALTH), 125.0, "the live game applied it once");

    let snap = save_world(&src, &reg).unwrap();
    let bytes = encode(&snap, reg.schema_fingerprint()).unwrap();
    let decoded = decode(&bytes, reg.schema_fingerprint()).unwrap();

    let mut dst = World::new();
    dst.insert_resource(FormIdPool::new());
    boot(&mut dst);
    restore_world(&mut dst, &reg, &decoded).unwrap();
    // The reconcile a save load triggers (the scheduled system, run twice: nothing is applied again).
    perk_entry_points::reconcile_perk_bodies(&dst);
    perk_entry_points::reconcile_perk_bodies(&dst);

    let restored = dst.query::<SpellList>().unwrap().iter().next().map(|(entity, list)| (entity, list.0.clone())).unwrap();
    assert_eq!(restored.1, vec![SPELL], "the ability is listed exactly once");
    assert_eq!(dst.get::<ActorValues>(restored.0).unwrap().current(HEALTH), 125.0, "its +25 is counted once");
}

/// #6944 — the line an actor is saying survives a save and a load, so a save taken mid-line still
/// finishes it and runs its End result script.
#[test]
fn a_line_in_flight_survives_save_load_round_trip() {
    use byroredux_scripting::obscript_speech::SpeakingLine;

    let reg = build_save_registry();
    let mut src = World::new();
    src.insert_resource(StringPool::new());
    src.insert_resource(FormIdPool::new());
    src.register::<SpeakingLine>();
    let actor = src.spawn();
    let line = SpeakingLine { topic_form_id: 0x0010_4C20, info_form_id: Some(0x0010_4BEE), remaining: 2.75, started: true };
    src.insert(actor, line.clone());

    let snapshot = save_world(&src, &reg).unwrap();
    let bytes = encode(&snapshot, reg.schema_fingerprint()).unwrap();
    let decoded = decode(&bytes, reg.schema_fingerprint()).unwrap();

    let mut dst = World::new();
    dst.insert_resource(FormIdPool::new());
    restore_world(&mut dst, &reg, &decoded).unwrap();
    assert_eq!(dst.get::<SpeakingLine>(actor).map(|l| l.clone()), Some(line));
}

/// #7695 — a greeting a script, the alarm or the rush sent an actor to open survives a save and a load; a
/// package's own directive does not (the reinstalled package stamps it again).
#[test]
fn an_unowned_force_greet_directive_survives_save_load_round_trip() {
    use crate::systems::forcegreet::ForceGreetDirective;
    use byroredux_core::ecs::components::EatSleepLocation;

    let reg = build_save_registry();
    let mut src = World::new();
    src.insert_resource(StringPool::new());
    src.insert_resource(FormIdPool::new());
    src.register::<ForceGreetDirective>();
    let (scripted, package) = (src.spawn(), src.spawn());
    src.insert(scripted, ForceGreetDirective { interrupts_package: true, topic: Some(0x0010_4C20), radius: 150.0, trigger: None });
    src.insert(package, ForceGreetDirective {
        interrupts_package: false,
        topic: None,
        radius: 120.0,
        trigger: Some((EatSleepLocation::NearEditorLocation, 512.0)),
    });

    let snapshot = save_world(&src, &reg).unwrap();
    let bytes = encode(&snapshot, reg.schema_fingerprint()).unwrap();
    let decoded = decode(&bytes, reg.schema_fingerprint()).unwrap();

    let mut dst = World::new();
    dst.insert_resource(FormIdPool::new());
    dst.register::<ForceGreetDirective>();
    restore_world(&mut dst, &reg, &decoded).unwrap();
    let restored = dst.get::<ForceGreetDirective>(scripted).map(|d| *d).expect("the script's greeting is kept");
    assert!(restored.interrupts_package && restored.trigger.is_none());
    assert_eq!((restored.topic, restored.radius), (Some(0x0010_4C20), 150.0));
    assert!(!dst.has::<ForceGreetDirective>(package), "a package-owned directive is re-stamped by its package");
}

/// BOW-AMM-002 (#7055, `equipped_ammo_round_trips`): the player's equipped arrow type survives a save and a load, and
/// a loaded save that names an arrow no longer carried reads as none without an error; clearing writes `None`.
#[test]
fn equipped_ammo_round_trips() {
    use byroredux_core::ecs::components::{EquippedAmmo, Inventory, ItemStack};

    let reg = build_save_registry();
    let mut src = World::new();
    src.insert_resource(StringPool::new());
    src.insert_resource(FormIdPool::new());
    src.register::<EquippedAmmo>();
    src.register::<Inventory>();
    let player = src.spawn();
    src.insert(player, EquippedAmmo(Some(0x0001_7829)));
    let mut inventory = Inventory::new();
    inventory.add(ItemStack::new(0x0001_7829, 10));
    src.insert(player, inventory);

    let snapshot = save_world(&src, &reg).unwrap();
    let bytes = encode(&snapshot, reg.schema_fingerprint()).unwrap();
    let decoded = decode(&bytes, reg.schema_fingerprint()).unwrap();

    let mut dst = World::new();
    dst.insert_resource(FormIdPool::new());
    restore_world(&mut dst, &reg, &decoded).unwrap();
    assert_eq!(dst.get::<EquippedAmmo>(player).map(|slot| *slot), Some(EquippedAmmo(Some(0x0001_7829))));
    assert_eq!(crate::bow::equipped_ammo(&dst, player), Some(0x0001_7829));
    let again = save_world(&dst, &reg).unwrap();
    assert_eq!(again.components.get("EquippedAmmo"), decoded.components.get("EquippedAmmo"));

    // A load whose inventory no longer holds the arrow (a removed mod) reads as none, and the sweep writes `None`.
    dst.query_mut::<Inventory>().unwrap().get_mut(player).unwrap().items[0].count = 0;
    assert_eq!(crate::bow::equipped_ammo(&dst, player), None);
    crate::bow::reconcile_equipped_ammo(&dst, player);
    assert_eq!(dst.get::<EquippedAmmo>(player).map(|slot| *slot), Some(EquippedAmmo(None)));
}

/// #7348 — the class a script's `SetClass` gave the player survives a save and a load: it is saved in the
/// `CharacterIdentity` (a replacing delta column), overlaid onto the process-lifetime player, and
/// `player_identity_sync_system` writes it onto `Background`, which is not saved.
#[test]
fn a_script_set_player_class_survives_save_load() {
    use byroredux_core::character::{Background, CharacterIdentity};
    use byroredux_core::ecs::components::FormIdComponent;
    use byroredux_core::form_id::{FormIdPair, LocalFormId, PluginId};

    fn player_in(world: &mut World) -> byroredux_core::ecs::EntityId {
        let entity = world.spawn();
        let fid = world.resource_mut::<FormIdPool>().intern(FormIdPair {
            plugin: PluginId::from_filename("Oblivion.esm"),
            local: LocalFormId(0x14),
        });
        world.insert(entity, FormIdComponent(fid));
        entity
    }

    let registry = build_save_registry();
    let mut saved = World::new();
    saved.insert_resource(StringPool::new());
    saved.insert_resource(FormIdPool::new());
    saved.register::<CharacterIdentity>();
    let player = player_in(&mut saved);
    saved.insert(player, CharacterIdentity { name: "A".into(), female: true, race_form_id: 0x42, class_form_id: 0x55 });
    let snapshot = save_world(&saved, &registry).unwrap();
    let bytes = encode(&snapshot, registry.schema_fingerprint()).unwrap();
    let decoded = decode(&bytes, registry.schema_fingerprint()).unwrap();

    // The loaded session: its player's Background was re-created from the record (class 0x11), and carries nothing saved.
    let mut live = World::new();
    live.insert_resource(FormIdPool::new());
    live.register::<CharacterIdentity>();
    live.register::<Background>();
    live.spawn(); // No saved entity may match by numeric EntityId.
    let live_player = player_in(&mut live);
    live.insert_resource(crate::components::PlayerEntity(Some(live_player)));
    live.insert(live_player, Background { race_form_id: 0x19, class_form_id: 0x11 });

    let remap = byroredux_save::build_form_id_remap(&live, &registry, &decoded);
    byroredux_save::apply_deltas(&mut live, &registry, &decoded, &remap, MUTABLE_DELTA_COLUMNS).unwrap();
    assert_eq!(live.get::<CharacterIdentity>(live_player).map(|identity| identity.class_form_id), Some(0x55), "the class is saved");
    crate::systems::player_identity_sync_system(&live, 0.0);
    let background = live.get::<Background>(live_player).map(|b| (b.race_form_id, b.class_form_id));
    assert_eq!(background, Some((0x42, 0x55)), "and read back onto Background");
}

/// #7228 — the arrow slot is created by the first arrow equip, so a save from before it has no `EquippedAmmo` row for the
/// player. The live player (which outlives the load's cell reload) loses the outgoing session's arrow choice on a load
/// of that save, and a saved choice still applies.
#[test]
fn a_saved_absence_clears_the_live_equipped_ammo() {
    use byroredux_core::ecs::components::{EquippedAmmo, FormIdComponent};
    use byroredux_core::form_id::{FormIdPair, LocalFormId, PluginId};

    fn placement(world: &mut World, local: u32) -> byroredux_core::ecs::EntityId {
        let entity = world.spawn();
        let fid = world.resource_mut::<FormIdPool>().intern(FormIdPair {
            plugin: PluginId::from_filename("Oblivion.esm"),
            local: LocalFormId(local),
        });
        world.insert(entity, FormIdComponent(fid));
        entity
    }

    let registry = build_save_registry();
    let mut saved = World::new();
    saved.insert_resource(StringPool::new());
    saved.insert_resource(FormIdPool::new());
    saved.register::<EquippedAmmo>();
    let _player = placement(&mut saved, 0x14);
    let archer = placement(&mut saved, 0x300);
    saved.insert(archer, EquippedAmmo(Some(0x0001_7829)));
    let snapshot = save_world(&saved, &registry).unwrap();
    let bytes = encode(&snapshot, registry.schema_fingerprint()).unwrap();
    let decoded = decode(&bytes, registry.schema_fingerprint()).unwrap();

    let mut live = World::new();
    live.insert_resource(FormIdPool::new());
    live.register::<EquippedAmmo>();
    live.spawn(); // No saved entity may match by numeric EntityId.
    let new_archer = placement(&mut live, 0x300);
    let new_player = placement(&mut live, 0x14);
    live.insert(new_player, EquippedAmmo(Some(0x0001_782A)));

    let remap = byroredux_save::build_form_id_remap(&live, &registry, &decoded);
    byroredux_save::apply_deltas(&mut live, &registry, &decoded, &remap, MUTABLE_DELTA_COLUMNS).unwrap();

    assert_eq!(live.get::<EquippedAmmo>(new_player).and_then(|slot| slot.0), None, "the loaded game never chose an arrow");
    assert_eq!(live.get::<EquippedAmmo>(new_archer).map(|slot| *slot), Some(EquippedAmmo(Some(0x0001_7829))));
}

/// PSC-RDY-004 (#7079): the player's readied spell survives a save and a load, and a loaded save that names a spell the
/// player no longer knows clears it without an error (PSC-RDY-001).
#[test]
fn the_readied_spell_survives_save_load_round_trip_and_clears_when_the_spell_is_gone() {
    use byroredux_scripting::magic::SpellList;
    use byroredux_scripting::player_cast::{readied, ReadiedSpell};

    let reg = build_save_registry();
    let mut src = World::new();
    src.insert_resource(StringPool::new());
    src.insert_resource(FormIdPool::new());
    src.register::<ReadiedSpell>();
    src.register::<SpellList>();
    let player = src.spawn();
    src.insert(player, ReadiedSpell(Some(0x000A_97DF)));
    src.insert(player, SpellList(vec![0x000A_97DF, 0x000A_9806]));

    let snapshot = save_world(&src, &reg).unwrap();
    let bytes = encode(&snapshot, reg.schema_fingerprint()).unwrap();
    let decoded = decode(&bytes, reg.schema_fingerprint()).unwrap();

    let mut dst = World::new();
    dst.insert_resource(FormIdPool::new());
    restore_world(&mut dst, &reg, &decoded).unwrap();
    assert_eq!(dst.get::<ReadiedSpell>(player).map(|spell| *spell), Some(ReadiedSpell(Some(0x000A_97DF))));
    assert_eq!(readied(&dst, player), Some(0x000A_97DF));
    // A re-captured snapshot of the loaded state decodes equal to the one loaded.
    let again = save_world(&dst, &reg).unwrap();
    assert_eq!(again.components.get("ReadiedSpell"), decoded.components.get("ReadiedSpell"));

    // A load whose spell list no longer holds the readied spell (a removed mod) clears it, without an error.
    dst.query_mut::<SpellList>().unwrap().get_mut(player).unwrap().0.retain(|spell| *spell != 0x000A_97DF);
    assert_eq!(readied(&dst, player), None);
    assert_eq!(dst.get::<ReadiedSpell>(player).map(|spell| *spell), Some(ReadiedSpell(None)));
}

/// #7050 / #7052 (OSL-SAVE-001 / OSL-SAVE-003) — a save taken mid-level resumes it: the player's major-increase count,
/// each attribute's tally, and every pending level with its frozen tallies and picks read back identical.
#[test]
fn the_skill_use_level_tallies_survive_save_load_round_trip() {
    use byroredux_core::character::{PendingLevel, SkillUseLevel};

    let reg = build_save_registry();
    let mut src = World::new();
    src.insert_resource(StringPool::new());
    src.insert_resource(FormIdPool::new());
    src.register::<SkillUseLevel>();
    let player = src.spawn();
    let level = SkillUseLevel {
        major_increases: 17,
        attribute_tallies: [3, 0, 1, 2, 0, 4, 0, 5],
        pending: vec![
            PendingLevel { tallies: [10, 0, 0, 2, 0, 3, 0, 1], picks: vec![0, 5] },
            PendingLevel { tallies: [0, 0, 0, 0, 0, 10, 0, 0], picks: Vec::new() },
        ],
    };
    src.insert(player, level.clone());

    let snapshot = save_world(&src, &reg).unwrap();
    let bytes = encode(&snapshot, reg.schema_fingerprint()).unwrap();
    let decoded = decode(&bytes, reg.schema_fingerprint()).unwrap();

    let mut dst = World::new();
    dst.insert_resource(FormIdPool::new());
    restore_world(&mut dst, &reg, &decoded).unwrap();
    assert_eq!(dst.get::<SkillUseLevel>(player).map(|l| l.clone()), Some(level));
    // A re-captured snapshot of the loaded state decodes equal to the one loaded.
    let again = save_world(&dst, &reg).unwrap();
    assert_eq!(again.components.get("SkillUseLevel"), decoded.components.get("SkillUseLevel"));
}

/// #7348 + LMC-SAV-002..004 — the player's saved identity holds two FormIDs, its race and the class a script gave it,
/// and both are written as stable identities: a class from `ModB.esp` follows the plugin when the load order moves it
/// to another slot, one from a plugin that is gone reads as no class (0, the record's own stands), and a game form is
/// unchanged. (The class was the one FormID of the identity left as a session-global number.)
#[test]
fn a_character_identitys_race_and_class_follow_their_plugin_across_a_changed_load_order() {
    use byroredux_core::character::CharacterIdentity;
    use byroredux_core::form_id::PluginId;
    use byroredux_plugin::esm::reader::GlobalSlot;
    use byroredux_scripting::LoadOrderIdentity;
    let registry = build_save_registry();
    let (game, mod_a, mod_b) =
        (PluginId::from_filename("Oblivion.esm"), PluginId::from_filename("ModA.esp"), PluginId::from_filename("ModB.esp"));
    let identity = |race_form_id, class_form_id| CharacterIdentity { name: "A".into(), female: false, race_form_id, class_form_id };
    let mut source = World::new();
    source.insert_resource(LoadOrderIdentity::new(vec![
        (GlobalSlot::Regular(0), game),
        (GlobalSlot::Regular(1), mod_a),
        (GlobalSlot::Regular(2), mod_b),
    ]));
    let (moved, gone, plain) = (source.spawn(), source.spawn(), source.spawn());
    source.insert(moved, identity(0x0000_0019, 0x0200_0900)); // a game race, a ModB class
    source.insert(gone, identity(0x0000_0019, 0x0100_0901)); // a ModA class
    source.insert(plain, identity(0x0000_0019, 0)); // no class
    let (snapshot, saved) = translated(session_translator(&source), || save_world(&source, &registry));
    let snapshot = snapshot.unwrap();
    assert_eq!(saved.translated, 5, "three races and two classes (a 0 is no form and stays a number)");
    let bytes = encode(&snapshot, registry.schema_fingerprint()).unwrap();
    let decoded = decode(&bytes, registry.schema_fingerprint()).unwrap();

    // ModA is gone and ModB moved from slot 2 to slot 1.
    let mut destination = World::new();
    destination.insert_resource(LoadOrderIdentity::new(vec![(GlobalSlot::Regular(0), game), (GlobalSlot::Regular(1), mod_b)]));
    destination.insert_resource(FormIdPool::new());
    let (restored, loaded) =
        translated(session_translator(&destination), || restore_world(&mut destination, &registry, &decoded));
    restored.unwrap();
    assert_eq!(loaded.absent.get(&mod_a), Some(&1), "ModA's class");
    let read = |world: &World, entity| world.get::<CharacterIdentity>(entity).map(|identity| (identity.race_form_id, identity.class_form_id));
    assert_eq!(read(&destination, moved), Some((0x0000_0019, 0x0100_0900)), "the class follows ModB to slot 1");
    assert_eq!(read(&destination, gone), Some((0x0000_0019, 0)), "a class from an absent plugin is no class");
    assert_eq!(read(&destination, plain), Some((0x0000_0019, 0)));
}

/// LMC-SAV-002..004 (#6676) — the slice-1 FormID columns save as stable identities: a save made with `ModA.esp` at
/// slot 1 and `ModB.esp` at slot 2 restores into a load order where `ModA.esp` is gone and `ModB.esp` sits at slot
/// one. ModB's item, perk, spell, equipped arrow and readied spell follow it; ModA's item and perk read as absent (the
/// inventory keeps a null stack for the load report's sweep, a list drops the entry); the game's forms are unchanged.
#[test]
fn slice_one_form_ids_follow_their_plugin_across_a_changed_load_order() {
    use byroredux_core::character::Perks;
    use byroredux_core::ecs::components::{EquippedAmmo, Inventory, ItemStack};
    use byroredux_core::form_id::PluginId;
    use byroredux_plugin::esm::reader::GlobalSlot;
    use byroredux_scripting::player_cast::ReadiedSpell;
    use byroredux_scripting::{LoadOrderIdentity, SpellList};
    let registry = build_save_registry();
    let (game, mod_a, mod_b) =
        (PluginId::from_filename("Skyrim.esm"), PluginId::from_filename("ModA.esp"), PluginId::from_filename("ModB.esp"));
    let mut source = World::new();
    source.insert_resource(LoadOrderIdentity::new(vec![
        (GlobalSlot::Regular(0), game),
        (GlobalSlot::Regular(1), mod_a),
        (GlobalSlot::Regular(2), mod_b),
    ]));
    let actor = source.spawn();
    let mut inventory = Inventory::new();
    inventory.add(ItemStack::new(0x0000_0f00, 3));
    inventory.add(ItemStack::new(0x0100_0800, 1));
    inventory.add(ItemStack::new(0x0200_0801, 20));
    source.insert(actor, inventory);
    let mut perks = Perks::default();
    perks.set_rank(0x0100_0810, 1);
    perks.set_rank(0x0200_0811, 2);
    source.insert(actor, perks);
    source.insert(actor, SpellList(vec![0x0000_0012, 0x0200_0820]));
    source.insert(actor, ReadiedSpell(Some(0x0200_0820)));
    source.insert(actor, EquippedAmmo(Some(0x0200_0801)));
    let (snapshot, saved) = translated(session_translator(&source), || save_world(&source, &registry));
    let snapshot = snapshot.unwrap();
    assert_eq!(saved.translated, 9, "every marked FormID was written as a stable identity");
    let bytes = encode(&snapshot, registry.schema_fingerprint()).unwrap();
    let decoded = decode(&bytes, registry.schema_fingerprint()).unwrap();

    let mut destination = World::new();
    destination.insert_resource(LoadOrderIdentity::new(vec![(GlobalSlot::Regular(0), game), (GlobalSlot::Regular(1), mod_b)]));
    destination.insert_resource(FormIdPool::new());
    let (restored, loaded) =
        translated(session_translator(&destination), || restore_world(&mut destination, &registry, &decoded));
    restored.unwrap();
    assert_eq!(loaded.absent.get(&mod_a), Some(&2), "ModA's item and perk");

    let inventory = destination.get::<Inventory>(actor).unwrap();
    let bases: Vec<u32> = inventory.items.iter().map(|stack| stack.base_form_id).collect();
    assert_eq!(bases, vec![0x0000_0f00, 0, 0x0100_0801], "ModB's arrows follow it to slot 1; ModA's item is the null form");
    drop(inventory);
    let perks = destination.get::<Perks>(actor).unwrap();
    assert_eq!((perks.rank(0x0100_0811), perks.rank(0x0100_0810)), (2, 0));
    drop(perks);
    assert_eq!(destination.get::<SpellList>(actor).unwrap().0, vec![0x0000_0012, 0x0100_0820]);
    assert_eq!(destination.get::<ReadiedSpell>(actor).map(|r| r.0), Some(Some(0x0100_0820)));
    assert_eq!(destination.get::<EquippedAmmo>(actor).map(|a| a.0), Some(Some(0x0100_0801)));
}
