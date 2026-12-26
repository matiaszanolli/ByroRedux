//! Quest-alias resolution, injection, and diagnostics tests.
//!
//! Extracted from `scene.rs`'s inline `mod tests` (#2408 / TD1-005),
//! following the repo's sibling-test convention. Contents unchanged.

use super::*;

use byroredux_core::ecs::components::{Dead, FactionRanks, GlobalTransform, Inventory};
use byroredux_core::ecs::world::World;
use byroredux_plugin::esm::records::{
    AliasFillType, QuestAlias, QustRecord, ALIAS_FLAG_ALLOW_DEAD, ALIAS_FLAG_ALLOW_RESERVED,
    ALIAS_FLAG_RESERVES,
};

use crate::quest_stages::QuestStageState;

const QUEST: u32 = 0x200;

#[test]
fn loaded_forced_reference_replaces_remote_scene_stub() {
    let mut world = World::new();
    crate::register(&mut world);
    world.insert_resource(QuestStageState::default());
    world
        .resource_mut::<QuestStageState>()
        .start_quest(QuestFormId(QUEST), None);
    let stub = world.spawn();
    let loaded = world.spawn();
    let candidate = SceneAliasCandidate {
        reference_form_id: 0xA1,
        base_form_id: 0xB1,
        linked_refs: Vec::new(),
        location_ref_types: Vec::new(),
    };
    world.insert(stub, candidate.clone());
    world.insert(stub, RemoteSceneActorStub);
    world.insert(loaded, candidate);
    install_scene_quest_aliases(
        &mut world,
        [QustRecord {
            form_id: QUEST,
            aliases: vec![QuestAlias {
                alias_id: 1,
                fill_type: Some(AliasFillType::ForcedReference(0xA1)),
                ..Default::default()
            }],
            ..Default::default()
        }],
    );

    refresh_scene_actor_bindings(&world);

    assert_eq!(
        world
            .resource::<SceneActorBindings>()
            .resolve(QuestFormId(QUEST), 1),
        Some(loaded)
    );
}

#[test]
fn quest_alias_diagnostics_classify_runtime_boundaries_and_dependencies() {
    let mut world = World::new();
    crate::register(&mut world);
    world.insert_resource(QuestStageState::default());
    world
        .resource_mut::<QuestStageState>()
        .start_quest(QuestFormId(QUEST), None);
    install_scene_quest_aliases(
        &mut world,
        [QustRecord {
            form_id: QUEST,
            aliases: vec![
                QuestAlias {
                    alias_id: 1,
                    fill_type: Some(AliasFillType::ForcedReference(0xA1)),
                    force_into_alias: Some(6),
                    ..Default::default()
                },
                QuestAlias {
                    alias_id: 2,
                    fill_type: Some(AliasFillType::CreatedObject {
                        base: 0xB1,
                        target_alias: 1,
                        create_mode: 0,
                        level: 1,
                    }),
                    ..Default::default()
                },
                QuestAlias {
                    alias_id: 3,
                    fill_type: Some(AliasFillType::FromEvent {
                        event_type: *b"ACTV",
                        data: 0,
                    }),
                    ..Default::default()
                },
                QuestAlias {
                    alias_id: 4,
                    fill_type: Some(AliasFillType::ExternalAlias {
                        quest: 0x300,
                        alias_id: 9,
                    }),
                    ..Default::default()
                },
                QuestAlias {
                    alias_id: 5,
                    fill_type: Some(AliasFillType::NearAlias {
                        alias_id: 1,
                        relation: 0,
                    }),
                    ..Default::default()
                },
                QuestAlias {
                    alias_id: 6,
                    ..Default::default()
                },
                QuestAlias {
                    alias_id: 7,
                    is_location: true,
                    ..Default::default()
                },
                QuestAlias {
                    alias_id: 8,
                    is_collection: true,
                    ..Default::default()
                },
            ],
            ..Default::default()
        }],
    );
    refresh_scene_actor_bindings(&world);

    let diagnostics = quest_alias_diagnostics(&world, QuestFormId(QUEST)).unwrap();
    let state = |alias_id| {
        &diagnostics
            .iter()
            .find(|diagnostic| diagnostic.alias.alias_id == alias_id)
            .unwrap()
            .state
    };
    assert_eq!(
        state(1),
        &QuestAliasResolutionState::NoEligibleLoadedCandidate
    );
    assert_eq!(
        state(2),
        &QuestAliasResolutionState::DependencyAliasUnbound(1),
        "a created-At alias waits on its target alias"
    );
    assert_eq!(
        state(3),
        &QuestAliasResolutionState::StoryManagerEventUnavailable
    );
    assert_eq!(
        state(4),
        &QuestAliasResolutionState::ExternalSourceUnbound {
            quest: QuestFormId(0x300),
            alias_id: 9,
        }
    );
    assert_eq!(
        state(5),
        &QuestAliasResolutionState::DependencyAliasUnbound(1)
    );
    assert_eq!(
        state(6),
        &QuestAliasResolutionState::ForceIntoSourcesUnbound(vec![1])
    );
    assert_eq!(state(7), &QuestAliasResolutionState::LocationUnfilled);
    assert_eq!(
        state(8),
        &QuestAliasResolutionState::ReferenceCollectionRuntimeUnavailable
    );

    world
        .resource_mut::<QuestStageState>()
        .stop(QuestFormId(QUEST));
    assert!(quest_alias_diagnostics(&world, QuestFormId(QUEST))
        .unwrap()
        .iter()
        .all(|diagnostic| diagnostic.state == QuestAliasResolutionState::QuestNotRunning));
}

/// Regression for #2661 (SCR-D6-NEW11-04) — an `ALCS` reference-collection
/// alias whose fill mechanism WOULD otherwise match a real candidate
/// (unlike the no-fill-type/no-match-conditions alias 8 in the diagnostics
/// test above, which never had anything to bind to even pre-fix) must
/// still decline entirely: no candidate binds, the diagnostic reports
/// `ReferenceCollectionRuntimeUnavailable` rather than `Bound`, and the
/// candidate that would have matched receives none of the collection's
/// injected overlays. Pre-fix, `refresh_scene_actor_bindings`'s fill loop
/// only excluded `is_location` aliases, so this collection alias fell
/// through to the ordinary single-entity `eligible` path and bound the one
/// matching candidate, which then received the whole collection's
/// injected faction — exactly the "one arbitrary member gets the
/// collection's data, and diagnostics say it filled correctly" failure
/// mode the design doc's Phase 4+ deferral is meant to prevent.
#[test]
fn quest_alias_collection_fill_type_still_declines_not_binds() {
    let mut world = World::new();
    crate::register(&mut world);
    world.insert_resource(QuestStageState::default());
    world
        .resource_mut::<QuestStageState>()
        .start_quest(QuestFormId(QUEST), None);

    let candidate_entity = world.spawn();
    world.insert(
        candidate_entity,
        SceneAliasCandidate {
            reference_form_id: 0xA1,
            base_form_id: 0xB1,
            linked_refs: Vec::new(),
            location_ref_types: Vec::new(),
        },
    );

    const COLLECTION_FACTION: u32 = 0xF00D;
    install_scene_quest_aliases(
        &mut world,
        [QustRecord {
            form_id: QUEST,
            aliases: vec![QuestAlias {
                alias_id: 8,
                is_collection: true,
                // A fill mechanism that WOULD match `candidate_entity` if
                // this alias were treated as an ordinary single-entity
                // alias — this is exactly the shape the audit's "match
                // conditions" case exercises (a fill path that CAN
                // resolve, not one that trivially can't).
                fill_type: Some(AliasFillType::ForcedReference(0xA1)),
                injected: byroredux_plugin::esm::records::AliasInjectedData {
                    factions: vec![COLLECTION_FACTION],
                    ..Default::default()
                },
                ..Default::default()
            }],
            ..Default::default()
        }],
    );

    assert_eq!(
        refresh_scene_actor_bindings(&world),
        0,
        "a collection alias must never bind via the ordinary single-entity fill loop (#2661)"
    );
    let bindings = world.resource::<SceneActorBindings>();
    assert_eq!(
        bindings.resolve(QuestFormId(QUEST), 8),
        None,
        "collection alias must stay unbound even though its fill_type matches a real candidate"
    );
    // `quest_alias_diagnostics` takes `SceneQuestAliasRegistry`; holding the
    // bindings guard across it records the reverse of a production order (#5032).
    drop(bindings);

    let diagnostics = quest_alias_diagnostics(&world, QuestFormId(QUEST)).unwrap();
    assert_eq!(
        diagnostics[0].state,
        QuestAliasResolutionState::ReferenceCollectionRuntimeUnavailable,
        "must decline with the documented diagnostic, not report false success"
    );

    let ranks = world.get::<FactionRanks>(candidate_entity);
    assert!(
        ranks.is_none_or(|ranks| ranks.rank(COLLECTION_FACTION).is_none()),
        "the matching candidate must NOT receive the collection's injected faction (#2661)"
    );
}

#[test]
fn quest_alias_refresh_resolves_direct_unique_and_distinct_xlrt_roles() {
    use crate::location::install_location_table;
    use crate::location::tests::{whiterun_index, DRAGONSREACH, DRAGONSREACH_CELL};
    use byroredux_core::ecs::components::{CellFormId, CellRoot};
    let mut world = World::new();
    crate::register(&mut world);
    // #6004 — the soldiers are Location Alias References: they are filled
    // "from that location", so the location alias (0) must be bound and the
    // soldiers must stand in it.
    install_location_table(&mut world, &whiterun_index());
    let cell_root = world.spawn();
    world.insert(cell_root, CellFormId(DRAGONSREACH_CELL));
    let forced = world.spawn();
    let unique = world.spawn();
    let soldier_a = world.spawn();
    let soldier_b = world.spawn();
    for (entity, candidate) in [
        (
            forced,
            SceneAliasCandidate {
                reference_form_id: 0xA1,
                base_form_id: 0xB1,
                linked_refs: Vec::new(),
                location_ref_types: Vec::new(),
            },
        ),
        (
            unique,
            SceneAliasCandidate {
                reference_form_id: 0xA2,
                base_form_id: 0xB2,
                linked_refs: Vec::new(),
                location_ref_types: Vec::new(),
            },
        ),
        (
            soldier_a,
            SceneAliasCandidate {
                reference_form_id: 0xA3,
                base_form_id: 0xB3,
                linked_refs: Vec::new(),
                location_ref_types: vec![0xC1],
            },
        ),
        (
            soldier_b,
            SceneAliasCandidate {
                reference_form_id: 0xA4,
                base_form_id: 0xB3,
                linked_refs: Vec::new(),
                location_ref_types: vec![0xC1],
            },
        ),
    ] {
        world.insert(entity, candidate);
    }
    for soldier in [soldier_a, soldier_b] {
        world.insert(soldier, CellRoot(cell_root));
    }
    install_scene_quest_aliases(
        &mut world,
        [QustRecord {
            form_id: QUEST,
            aliases: vec![
                QuestAlias {
                    alias_id: 0,
                    is_location: true,
                    fill_type: Some(AliasFillType::ForcedLocation(DRAGONSREACH)),
                    ..Default::default()
                },
                QuestAlias {
                    alias_id: 1,
                    name: "Forced".to_owned(),
                    fill_type: Some(AliasFillType::ForcedReference(0xA1)),
                    force_into_alias: Some(10),
                    ..Default::default()
                },
                QuestAlias {
                    alias_id: 2,
                    name: "Unique".to_owned(),
                    fill_type: Some(AliasFillType::UniqueActor(0xB2)),
                    ..Default::default()
                },
                QuestAlias {
                    alias_id: 3,
                    name: "SoldierA".to_owned(),
                    fill_type: Some(AliasFillType::LocationAliasReference {
                        alias_id: 0,
                        keyword: None,
                        ref_type: Some(0xC1),
                    }),
                    ..Default::default()
                },
                QuestAlias {
                    alias_id: 4,
                    name: "SoldierB".to_owned(),
                    fill_type: Some(AliasFillType::LocationAliasReference {
                        alias_id: 0,
                        keyword: None,
                        ref_type: Some(0xC1),
                    }),
                    ..Default::default()
                },
            ],
            ..Default::default()
        }],
    );

    assert_eq!(refresh_scene_actor_bindings(&world), 5);
    let bindings = world.resource::<SceneActorBindings>();
    assert_eq!(bindings.resolve(QuestFormId(QUEST), 1), Some(forced));
    assert_eq!(bindings.resolve(QuestFormId(QUEST), 10), Some(forced));
    assert_eq!(bindings.resolve(QuestFormId(QUEST), 2), Some(unique));
    assert_eq!(bindings.resolve(QuestFormId(QUEST), 3), Some(soldier_a));
    assert_eq!(bindings.resolve(QuestFormId(QUEST), 4), Some(soldier_b));
    assert_eq!(refresh_scene_actor_bindings(&world), 0, "clean fast path");
}

/// #6004 — a Location Alias Reference fill is "a loc ref type FROM that
/// location": a candidate of the ref type outside the bound location is passed
/// over even when it sorts first, a candidate the location lists under the ref
/// type binds wherever it is, and an unbound location alias leaves the alias
/// unbound instead of binding any tagged candidate.
#[test]
fn location_alias_reference_fill_is_scoped_to_the_bound_location() {
    use crate::location::install_location_table;
    use crate::location::tests::{whiterun_index, DRAGONSREACH_CELL, WHITERUN_HOLD};
    use byroredux_core::ecs::components::{CellFormId, CellRoot};
    const RT: u32 = 0xC1;

    let mut world = World::new();
    crate::register(&mut world);
    install_location_table(&mut world, &whiterun_index());
    let cell_root = world.spawn();
    world.insert(cell_root, CellFormId(DRAGONSREACH_CELL));
    let tagged = |reference| SceneAliasCandidate {
        reference_form_id: reference,
        base_form_id: 0xB3,
        linked_refs: Vec::new(),
        location_ref_types: vec![RT],
    };
    // Sorts first, tagged, but standing nowhere near the location.
    let far = world.spawn();
    world.insert(far, tagged(0xA1));
    let local = world.spawn();
    world.insert(local, tagged(0xA2));
    world.insert(local, CellRoot(cell_root));
    let reference_alias = |alias_id, location_alias| QuestAlias {
        alias_id,
        fill_type: Some(AliasFillType::LocationAliasReference {
            alias_id: location_alias,
            keyword: None,
            ref_type: Some(RT),
        }),
        ..Default::default()
    };
    install_scene_quest_aliases(
        &mut world,
        [QustRecord {
            form_id: QUEST,
            aliases: vec![
                QuestAlias {
                    alias_id: 0,
                    is_location: true,
                    fill_type: Some(AliasFillType::ForcedLocation(WHITERUN_HOLD)),
                    ..Default::default()
                },
                reference_alias(1, 0),
                // Alias 9 does not exist: nothing is bound there.
                reference_alias(2, 9),
            ],
            ..Default::default()
        }],
    );
    refresh_scene_actor_bindings(&world);
    let bindings = world.resource::<SceneActorBindings>();
    assert_eq!(
        bindings.resolve(QuestFormId(QUEST), 1),
        Some(local),
        "the tagged candidate outside the location must not win"
    );
    assert_eq!(
        bindings.resolve(QuestFormId(QUEST), 2),
        None,
        "an unbound location alias leaves the fill unbound"
    );
}

/// Regression for #2671. Aliases are filled in order into a local map that
/// is committed to `SceneActorBindings` only at the end of the pass, but a
/// match-CTDA naming a *sibling* alias via `RunOn::QuestAlias` resolved
/// against the committed table — so a sibling filled earlier in the SAME
/// refresh was invisible, and the dependent alias saw last refresh's binding
/// (or nothing at all on the first).
///
/// Alias 1 fills unconditionally; alias 2's condition asks "is the actor
/// bound to alias 1 at level 12?". Pre-fix the first refresh bound only
/// alias 1 and alias 2 self-corrected on the next tick. Both must bind in
/// one pass.
#[test]
fn cross_alias_match_conditions_see_siblings_filled_in_the_same_refresh() {
    use byroredux_core::character::CharacterLevel;
    use byroredux_plugin::esm::records::condition::{
        ComparisonOp, Condition, ConditionValue, RunOn,
    };

    let mut world = World::new();
    crate::register(&mut world);
    world.register::<CharacterLevel>();

    let anchor = world.spawn();
    let dependent = world.spawn();
    world.insert(
        anchor,
        SceneAliasCandidate {
            reference_form_id: 0xA1,
            base_form_id: 0xB1,
            linked_refs: Vec::new(),
            location_ref_types: Vec::new(),
        },
    );
    world.insert(
        dependent,
        SceneAliasCandidate {
            reference_form_id: 0xA2,
            base_form_id: 0xB2,
            linked_refs: Vec::new(),
            location_ref_types: Vec::new(),
        },
    );
    // The condition reads the *anchor's* level through alias 1, so only a
    // resolution that sees alias 1's in-pass binding can pass it.
    world.insert(anchor, CharacterLevel { level: 12, xp: 0 });

    install_scene_quest_aliases(
        &mut world,
        [QustRecord {
            form_id: QUEST,
            aliases: vec![
                QuestAlias {
                    alias_id: 1,
                    name: "Anchor".to_owned(),
                    fill_type: Some(AliasFillType::ForcedReference(0xA1)),
                    ..Default::default()
                },
                QuestAlias {
                    alias_id: 2,
                    name: "Dependent".to_owned(),
                    fill_type: Some(AliasFillType::ForcedReference(0xA2)),
                    // GetLevel(alias 1) == 12
                    match_conditions: vec![Condition {
                        function_index: 80,
                        comparator: ComparisonOp::Eq,
                        comparand: ConditionValue::Literal(12.0),
                        run_on: RunOn::QuestAlias,
                        extra_data_id: 1,
                        ..Default::default()
                    }],
                    ..Default::default()
                },
            ],
            ..Default::default()
        }],
    );

    assert_eq!(
        refresh_scene_actor_bindings(&world),
        2,
        "both aliases must bind in ONE refresh — the dependent's condition \
         has to see the anchor filled earlier in this same pass (#2671)"
    );
    let bindings = world.resource::<SceneActorBindings>();
    assert_eq!(bindings.resolve(QuestFormId(QUEST), 1), Some(anchor));
    assert_eq!(
        bindings.resolve(QuestFormId(QUEST), 2),
        Some(dependent),
        "the conditional fill must not lag a refresh behind its dependency"
    );
}

#[test]
fn quest_alias_reservations_block_later_quests_unless_allowed() {
    let mut world = World::new();
    crate::register(&mut world);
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
    install_scene_quest_aliases(
        &mut world,
        [
            QustRecord {
                form_id: 0x100,
                aliases: vec![QuestAlias {
                    alias_id: 1,
                    fill_type: Some(AliasFillType::ForcedReference(0xA1)),
                    flags: byroredux_plugin::esm::records::AliasFlags(ALIAS_FLAG_RESERVES),
                    ..Default::default()
                }],
                ..Default::default()
            },
            QustRecord {
                form_id: 0x200,
                aliases: vec![QuestAlias {
                    alias_id: 1,
                    fill_type: Some(AliasFillType::ForcedReference(0xA1)),
                    ..Default::default()
                }],
                ..Default::default()
            },
            QustRecord {
                form_id: 0x300,
                aliases: vec![QuestAlias {
                    alias_id: 1,
                    fill_type: Some(AliasFillType::ForcedReference(0xA1)),
                    flags: byroredux_plugin::esm::records::AliasFlags(ALIAS_FLAG_ALLOW_RESERVED),
                    ..Default::default()
                }],
                ..Default::default()
            },
        ],
    );

    refresh_scene_actor_bindings(&world);
    let bindings = world.resource::<SceneActorBindings>();
    assert_eq!(bindings.resolve(QuestFormId(0x100), 1), Some(actor));
    assert_eq!(bindings.resolve(QuestFormId(0x200), 1), None);
    assert_eq!(bindings.resolve(QuestFormId(0x300), 1), Some(actor));
}

#[test]
fn quest_alias_closest_to_alias_selects_by_world_distance() {
    use byroredux_core::math::{Quat, Vec3};

    let mut world = World::new();
    crate::register(&mut world);
    world.register::<GlobalTransform>();
    let anchor = world.spawn();
    let far = world.spawn();
    let near = world.spawn();
    for (entity, reference, base, x) in [
        (anchor, 0xA0, 0xB0, 0.0),
        (far, 0xA1, 0xB1, 20.0),
        (near, 0xA2, 0xB1, 2.0),
    ] {
        world.insert(
            entity,
            SceneAliasCandidate {
                reference_form_id: reference,
                base_form_id: base,
                linked_refs: Vec::new(),
                location_ref_types: Vec::new(),
            },
        );
        world.insert(
            entity,
            GlobalTransform::new(Vec3::new(x, 0.0, 0.0), Quat::IDENTITY, 1.0),
        );
    }
    install_scene_quest_aliases(
        &mut world,
        [QustRecord {
            form_id: QUEST,
            aliases: vec![
                QuestAlias {
                    alias_id: 0,
                    fill_type: Some(AliasFillType::ForcedReference(0xA0)),
                    ..Default::default()
                },
                QuestAlias {
                    alias_id: 1,
                    fill_type: Some(AliasFillType::UniqueActor(0xB1)),
                    closest_to_alias: Some(0),
                    ..Default::default()
                },
            ],
            ..Default::default()
        }],
    );

    refresh_scene_actor_bindings(&world);
    assert_eq!(
        world
            .resource::<SceneActorBindings>()
            .resolve(QuestFormId(QUEST), 1),
        Some(near)
    );
}

/// Regression for #2664 (SCR-D7-NEW11-03): a distance-ranked alias whose only
/// candidate is a logical identity stub — a REFR that produced no 3D — must
/// still fill.
///
/// The ranking loop reads `world.get::<GlobalTransform>(entity)?` *inside a
/// `filter_map`*, so a candidate without one is not ranked last, it is dropped
/// from the `min_by` entirely and `chosen` comes back `None`. The alias then
/// stays unfilled with no log line and no error. That is exactly the shape the
/// worldspace persistent-cell loader used to spawn for remote / spawn-less
/// persistent `ACHR`s — the population M47.3 was built around — because it
/// open-coded `stamp_quest_reference` and inserted no transform.
///
/// Both directions are asserted: the transform-bearing stub fills, and the
/// transform-less one silently does not. The second half is what makes the
/// first half meaningful rather than incidentally true.
#[test]
fn quest_alias_closest_fill_needs_a_transform_on_its_only_candidate() {
    use byroredux_core::math::{Quat, Vec3};

    fn resolve_with_stub(stub_has_transform: bool) -> (World, Option<EntityId>) {
        let mut world = World::new();
        crate::register(&mut world);
        world.register::<GlobalTransform>();
        let anchor = world.spawn();
        let stub = world.spawn();
        for (entity, reference, base) in [(anchor, 0xA0, 0xB0), (stub, 0xA1, 0xB1)] {
            world.insert(
                entity,
                SceneAliasCandidate {
                    reference_form_id: reference,
                    base_form_id: base,
                    linked_refs: Vec::new(),
                    location_ref_types: Vec::new(),
                },
            );
        }
        world.insert(
            anchor,
            GlobalTransform::new(Vec3::new(0.0, 0.0, 0.0), Quat::IDENTITY, 1.0),
        );
        if stub_has_transform {
            world.insert(
                stub,
                GlobalTransform::new(Vec3::new(5.0, 0.0, 0.0), Quat::IDENTITY, 1.0),
            );
        }
        install_scene_quest_aliases(
            &mut world,
            [QustRecord {
                form_id: QUEST,
                aliases: vec![
                    QuestAlias {
                        alias_id: 0,
                        fill_type: Some(AliasFillType::ForcedReference(0xA0)),
                        ..Default::default()
                    },
                    QuestAlias {
                        alias_id: 1,
                        fill_type: Some(AliasFillType::UniqueActor(0xB1)),
                        closest_to_alias: Some(0),
                        ..Default::default()
                    },
                ],
                ..Default::default()
            }],
        );
        refresh_scene_actor_bindings(&world);
        let resolved = world
            .resource::<SceneActorBindings>()
            .resolve(QuestFormId(QUEST), 1);
        (world, resolved)
    }

    let (_world, transform_bearing) = resolve_with_stub(true);
    assert!(
        transform_bearing.is_some(),
        "a logical stub carrying a transform must still be rankable, or every \
         distance-anchored alias over 3D-less references is unfillable"
    );

    let (_world, positionless) = resolve_with_stub(false);
    assert_eq!(
        positionless, None,
        "premise check: without a transform the candidate is filtered out of the \
         ranking entirely — this is the silent failure #2664 fixes at the spawn \
         site, not something the resolver can recover from"
    );
}

#[test]
fn quest_alias_near_alias_resolves_linked_ref_child() {
    let mut world = World::new();
    crate::register(&mut world);
    let source = world.spawn();
    let child = world.spawn();
    let unrelated = world.spawn();
    for (entity, candidate) in [
        (
            source,
            SceneAliasCandidate {
                reference_form_id: 0xA0,
                base_form_id: 0xB0,
                linked_refs: vec![(0, 0xA1)],
                location_ref_types: Vec::new(),
            },
        ),
        (
            child,
            SceneAliasCandidate {
                reference_form_id: 0xA1,
                base_form_id: 0xB1,
                linked_refs: Vec::new(),
                location_ref_types: Vec::new(),
            },
        ),
        (
            unrelated,
            SceneAliasCandidate {
                reference_form_id: 0xA2,
                base_form_id: 0xB1,
                linked_refs: Vec::new(),
                location_ref_types: Vec::new(),
            },
        ),
    ] {
        world.insert(entity, candidate);
    }
    install_scene_quest_aliases(
        &mut world,
        [QustRecord {
            form_id: QUEST,
            aliases: vec![
                QuestAlias {
                    alias_id: 0,
                    fill_type: Some(AliasFillType::ForcedReference(0xA0)),
                    ..Default::default()
                },
                QuestAlias {
                    alias_id: 1,
                    fill_type: Some(AliasFillType::NearAlias {
                        alias_id: 0,
                        relation: 0,
                    }),
                    ..Default::default()
                },
            ],
            ..Default::default()
        }],
    );

    refresh_scene_actor_bindings(&world);
    assert_eq!(
        world
            .resource::<SceneActorBindings>()
            .resolve(QuestFormId(QUEST), 1),
        Some(child)
    );
}

/// The other half of the `NearAlias` link test: the candidate links to the
/// source (source → candidate is covered above). The refresh visits only
/// candidates indexed under the fill's fields, so this direction must be
/// reachable through the linked-target index, not just the full scan.
#[test]
fn quest_alias_near_alias_resolves_candidate_linking_to_source() {
    let mut world = World::new();
    crate::register(&mut world);
    let unrelated = world.spawn();
    let source = world.spawn();
    let parent = world.spawn();
    for (entity, candidate) in [
        (
            unrelated,
            SceneAliasCandidate {
                reference_form_id: 0xA2,
                base_form_id: 0xB1,
                linked_refs: vec![(0, 0xA9)],
                location_ref_types: Vec::new(),
            },
        ),
        (
            source,
            SceneAliasCandidate {
                reference_form_id: 0xA0,
                base_form_id: 0xB0,
                linked_refs: Vec::new(),
                location_ref_types: Vec::new(),
            },
        ),
        (
            parent,
            SceneAliasCandidate {
                reference_form_id: 0xA1,
                base_form_id: 0xB1,
                linked_refs: vec![(0, 0xA0)],
                location_ref_types: Vec::new(),
            },
        ),
    ] {
        world.insert(entity, candidate);
    }
    install_scene_quest_aliases(
        &mut world,
        [QustRecord {
            form_id: QUEST,
            aliases: vec![
                QuestAlias {
                    alias_id: 0,
                    fill_type: Some(AliasFillType::ForcedReference(0xA0)),
                    ..Default::default()
                },
                QuestAlias {
                    alias_id: 1,
                    fill_type: Some(AliasFillType::NearAlias {
                        alias_id: 0,
                        relation: 1,
                    }),
                    ..Default::default()
                },
            ],
            ..Default::default()
        }],
    );

    refresh_scene_actor_bindings(&world);
    assert_eq!(
        world
            .resource::<SceneActorBindings>()
            .resolve(QuestFormId(QUEST), 1),
        Some(parent)
    );
}

#[test]
fn quest_aliases_exclude_dead_actors_unless_allowed() {
    let mut world = World::new();
    crate::register(&mut world);
    world.register::<Dead>();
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
    world.insert(actor, Dead);
    install_scene_quest_aliases(
        &mut world,
        [
            QustRecord {
                form_id: 0x100,
                aliases: vec![QuestAlias {
                    alias_id: 1,
                    fill_type: Some(AliasFillType::ForcedReference(0xA1)),
                    ..Default::default()
                }],
                ..Default::default()
            },
            QustRecord {
                form_id: 0x200,
                aliases: vec![QuestAlias {
                    alias_id: 1,
                    fill_type: Some(AliasFillType::ForcedReference(0xA1)),
                    flags: byroredux_plugin::esm::records::AliasFlags(ALIAS_FLAG_ALLOW_DEAD),
                    ..Default::default()
                }],
                ..Default::default()
            },
        ],
    );

    refresh_scene_actor_bindings(&world);
    let bindings = world.resource::<SceneActorBindings>();
    assert_eq!(bindings.resolve(QuestFormId(0x100), 1), None);
    assert_eq!(bindings.resolve(QuestFormId(0x200), 1), Some(actor));
}

#[test]
fn quest_alias_injections_are_idempotent_and_clear_transient_factions() {
    let mut world = World::new();
    crate::register(&mut world);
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
    world.insert(actor, FactionRanks::from_pairs([(0xF1, 3)]));
    let injected_alias = QuestAlias {
        alias_id: 1,
        fill_type: Some(AliasFillType::ForcedReference(0xA1)),
        injected: byroredux_plugin::esm::records::AliasInjectedData {
            factions: vec![0xF1, 0xF2],
            packages: vec![0xD1],
            inventory: vec![(0xC1, 2), (0xC2, 1)],
            ..Default::default()
        },
        ..Default::default()
    };
    install_scene_quest_aliases(
        &mut world,
        [QustRecord {
            form_id: QUEST,
            aliases: vec![injected_alias],
            ..Default::default()
        }],
    );

    refresh_scene_actor_bindings(&world);
    assert_eq!(
        world.get::<FactionRanks>(actor).unwrap().rank(0xF1),
        Some(3)
    );
    assert_eq!(
        world.get::<FactionRanks>(actor).unwrap().rank(0xF2),
        Some(0)
    );
    assert_eq!(world.get::<Inventory>(actor).unwrap().items.len(), 2);
    assert_eq!(
        world
            .get::<QuestAliasInjectedOverlays>(actor)
            .unwrap()
            .0
            .len(),
        1
    );
    assert!(world.has::<crate::EvaluatePackageRequest>(actor));
    world
        .query_mut::<crate::EvaluatePackageRequest>()
        .unwrap()
        .remove(actor);
    assert_eq!(
        world
            .get::<QuestAliasRuntimeOverlays>(actor)
            .unwrap()
            .0
            .len(),
        1
    );

    mark_scene_actor_bindings_dirty(&world);
    refresh_scene_actor_bindings(&world);
    assert!(
        !world.has::<crate::EvaluatePackageRequest>(actor),
        "an unchanged alias package overlay must not restart AI"
    );
    assert_eq!(
        world.get::<Inventory>(actor).unwrap().items.len(),
        2,
        "permanent CNTO grants must not duplicate on a dirty refresh"
    );

    install_scene_quest_aliases(
        &mut world,
        [QustRecord {
            form_id: QUEST,
            aliases: vec![QuestAlias {
                alias_id: 1,
                fill_type: Some(AliasFillType::ForcedReference(0xA1)),
                ..Default::default()
            }],
            ..Default::default()
        }],
    );
    refresh_scene_actor_bindings(&world);
    assert!(
        world.has::<crate::EvaluatePackageRequest>(actor),
        "removing an alias package overlay must restore the base stack"
    );
    assert_eq!(
        world.get::<FactionRanks>(actor).unwrap().rank(0xF1),
        Some(3)
    );
    assert_eq!(world.get::<FactionRanks>(actor).unwrap().rank(0xF2), None);
    assert!(world.get::<QuestAliasInjectedOverlays>(actor).is_none());
    assert!(world.get::<QuestAliasRuntimeOverlays>(actor).is_some());
    assert_eq!(
        world.get::<Inventory>(actor).unwrap().items.len(),
        2,
        "CNTO grants are permanent when an alias clears"
    );
}

/// #7694 — a load seats the alias package overlays before the saved procedure state is overlaid, and nothing
/// else: the actor's factions and inventory are left for the first Update's refresh, which still runs.
#[test]
fn seating_a_load_stamps_only_the_alias_package_overlays() {
    let mut world = World::new();
    crate::register(&mut world);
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
    world.insert(actor, FactionRanks::from_pairs([(0xF1, 3)]));
    install_scene_quest_aliases(
        &mut world,
        [QustRecord {
            form_id: QUEST,
            aliases: vec![QuestAlias {
                alias_id: 1,
                fill_type: Some(AliasFillType::ForcedReference(0xA1)),
                injected: byroredux_plugin::esm::records::AliasInjectedData {
                    factions: vec![0xF2],
                    packages: vec![0xD1],
                    inventory: vec![(0xC1, 2)],
                    ..Default::default()
                },
                ..Default::default()
            }],
            ..Default::default()
        }],
    );

    seat_alias_package_overlays(&world);
    assert_eq!(world.get::<QuestAliasInjectedOverlays>(actor).unwrap().0.len(), 1, "the overlay is seated");
    assert!(world.has::<crate::EvaluatePackageRequest>(actor), "and the selection is asked to take it");
    assert_eq!(world.get::<FactionRanks>(actor).unwrap().rank(0xF2), None, "no faction injected yet");
    assert!(world.get::<Inventory>(actor).is_none(), "no grant yet");
    assert!(world.resource::<SceneActorBindings>().dirty, "the first Update's refresh still runs");

    refresh_scene_actor_bindings(&world);
    assert_eq!(world.get::<FactionRanks>(actor).unwrap().rank(0xF2), Some(0), "the full refresh then injects");
    assert_eq!(world.get::<Inventory>(actor).unwrap().items.len(), 1, "and grants, once");
}

/// #6286 — an alias that grants a form the actor already holds adds to its
/// plain row (the #5871 fold) rather than appending a duplicate one; two
/// grants of the same form in one alias fold together too.
#[test]
fn an_alias_inventory_grant_folds_into_the_existing_row() {
    use byroredux_core::ecs::components::ItemStack;
    let mut world = World::new();
    crate::register(&mut world);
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
    let mut held = Inventory::new();
    held.push(ItemStack::new(0xC1, 3));
    world.insert(actor, held);
    install_scene_quest_aliases(
        &mut world,
        [QustRecord {
            form_id: QUEST,
            aliases: vec![QuestAlias {
                alias_id: 1,
                fill_type: Some(AliasFillType::ForcedReference(0xA1)),
                injected: byroredux_plugin::esm::records::AliasInjectedData {
                    inventory: vec![(0xC1, 2), (0xC2, 1), (0xC2, 4)],
                    ..Default::default()
                },
                ..Default::default()
            }],
            ..Default::default()
        }],
    );

    refresh_scene_actor_bindings(&world);

    let inventory = world.get::<Inventory>(actor).unwrap();
    let rows: Vec<(u32, u32)> = inventory
        .items
        .iter()
        .map(|row| (row.base_form_id, row.count))
        .collect();
    assert_eq!(rows, [(0xC1, 5), (0xC2, 5)]);
}

#[test]
fn quest_aliases_fill_only_while_the_quest_is_running() {
    let mut world = World::new();
    crate::register(&mut world);
    world.insert_resource(QuestStageState::default());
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
    install_scene_quest_aliases(
        &mut world,
        [QustRecord {
            form_id: QUEST,
            aliases: vec![QuestAlias {
                alias_id: 1,
                fill_type: Some(AliasFillType::ForcedReference(0xA1)),
                ..Default::default()
            }],
            ..Default::default()
        }],
    );

    assert_eq!(refresh_scene_actor_bindings(&world), 0);
    assert_eq!(
        world
            .resource::<SceneActorBindings>()
            .resolve(QuestFormId(QUEST), 1),
        None
    );

    world
        .resource_mut::<QuestStageState>()
        .start_quest(QuestFormId(QUEST), None);
    mark_scene_actor_bindings_dirty(&world);
    assert_eq!(refresh_scene_actor_bindings(&world), 1);
    assert_eq!(
        world
            .resource::<SceneActorBindings>()
            .resolve(QuestFormId(QUEST), 1),
        Some(actor)
    );

    world
        .resource_mut::<QuestStageState>()
        .stop(QuestFormId(QUEST));
    mark_scene_actor_bindings_dirty(&world);
    assert_eq!(refresh_scene_actor_bindings(&world), 0);
    assert_eq!(
        world
            .resource::<SceneActorBindings>()
            .resolve(QuestFormId(QUEST), 1),
        None
    );
    assert!(world.get::<QuestAliasRuntimeOverlays>(actor).is_none());
}

/// `GetIsRace(race) == 1` on the subject — the gate of FO4's condition-only
/// fills such as `defaultProtectron` and `DogmeatCompanion`.
fn is_race(race: u32, or_next: bool) -> byroredux_plugin::esm::records::condition::Condition {
    use byroredux_plugin::esm::records::condition::{ComparisonOp, Condition, ConditionValue};
    Condition {
        function_index: 69,
        comparator: ComparisonOp::Eq,
        comparand: ConditionValue::Literal(1.0),
        param_1: race,
        or_next,
        ..Default::default()
    }
}

/// A function outside the condition catalog (a constant 0.0) compared
/// against `value`.
fn unknown_function_eq(value: f32) -> byroredux_plugin::esm::records::condition::Condition {
    use byroredux_plugin::esm::records::condition::{ComparisonOp, Condition, ConditionValue};
    Condition {
        function_index: 71,
        comparator: ComparisonOp::Eq,
        comparand: ConditionValue::Literal(value),
        ..Default::default()
    }
}

/// A condition-only fill gated on identity tests visits only the candidates
/// carrying one of those identities, and must bind exactly what evaluating
/// every candidate did: the first eligible one in candidate order, or the
/// eligible one nearest its anchor.
#[test]
fn condition_only_identity_fill_binds_what_the_full_scan_would() {
    use byroredux_core::character::Background;
    use byroredux_core::math::{Quat, Vec3};

    let mut world = World::new();
    crate::register(&mut world);
    world.register::<GlobalTransform>();
    world.register::<Background>();
    const OTHER_QUEST: u32 = 0x201;
    let anchor = world.spawn();
    let wrong_race = world.spawn();
    let dead = world.spawn();
    let far = world.spawn();
    let near = world.spawn();
    for (entity, reference, race, x) in [
        (anchor, 0xA0, None, 0.0),
        (wrong_race, 0xA1, Some(0x11), 1.0),
        (dead, 0xA2, Some(0x10), 2.0),
        (far, 0xA3, Some(0x10), 30.0),
        (near, 0xA4, Some(0x12), 5.0),
    ] {
        world.insert(
            entity,
            SceneAliasCandidate {
                reference_form_id: reference,
                base_form_id: 0xB0,
                linked_refs: Vec::new(),
                location_ref_types: Vec::new(),
            },
        );
        world.insert(
            entity,
            GlobalTransform::new(Vec3::new(x, 0.0, 0.0), Quat::IDENTITY, 1.0),
        );
        if let Some(race_form_id) = race {
            world.insert(
                entity,
                Background {
                    race_form_id,
                    class_form_id: 0,
                },
            );
        }
    }
    world.insert(dead, Dead);
    install_scene_quest_aliases(
        &mut world,
        [
            QustRecord {
                form_id: QUEST,
                aliases: vec![QuestAlias {
                    alias_id: 1,
                    match_conditions: vec![is_race(0x10, false)],
                    ..Default::default()
                }],
                ..Default::default()
            },
            QustRecord {
                form_id: OTHER_QUEST,
                aliases: vec![
                    QuestAlias {
                        alias_id: 0,
                        fill_type: Some(AliasFillType::ForcedReference(0xA0)),
                        ..Default::default()
                    },
                    QuestAlias {
                        alias_id: 1,
                        match_conditions: vec![is_race(0x10, true), is_race(0x12, false)],
                        closest_to_alias: Some(0),
                        ..Default::default()
                    },
                ],
                ..Default::default()
            },
        ],
    );

    refresh_scene_actor_bindings(&world);
    let bindings = world.resource::<SceneActorBindings>();
    assert_eq!(
        bindings.resolve(QuestFormId(QUEST), 1),
        Some(far),
        "the first live candidate of the race, in candidate order"
    );
    assert_eq!(
        bindings.resolve(QuestFormId(OTHER_QUEST), 1),
        Some(near),
        "the nearest live candidate of either race"
    );
}

/// A condition-only fill with a block no candidate can pass — here a
/// function outside the catalog, a constant 0.0, tested `== 1`: the shape of
/// FO4's `CommandActor`, `Companion` and `Doctor` fills — stays unbound
/// without evaluating its conditions per candidate, and takes nothing from
/// the aliases after it.
#[test]
fn alias_gated_by_a_block_no_candidate_can_pass_stays_unbound() {
    use byroredux_core::character::Background;

    let mut world = World::new();
    crate::register(&mut world);
    world.register::<Background>();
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
    world.insert(
        actor,
        Background {
            race_form_id: 0x10,
            class_form_id: 0,
        },
    );
    install_scene_quest_aliases(
        &mut world,
        [QustRecord {
            form_id: QUEST,
            aliases: vec![
                QuestAlias {
                    alias_id: 1,
                    match_conditions: vec![unknown_function_eq(1.0)],
                    ..Default::default()
                },
                QuestAlias {
                    alias_id: 3,
                    // `== 0` holds for every candidate, so only the race test
                    // decides.
                    match_conditions: vec![unknown_function_eq(0.0), is_race(0x10, false)],
                    ..Default::default()
                },
            ],
            ..Default::default()
        }],
    );

    assert_eq!(refresh_scene_actor_bindings(&world), 1);
    let bindings = world.resource::<SceneActorBindings>();
    assert_eq!(bindings.resolve(QuestFormId(QUEST), 1), None);
    assert_eq!(bindings.resolve(QuestFormId(QUEST), 3), Some(actor));
}

#[test]
fn running_quests_binding_entity_reports_only_running_bound_quests() {
    let mut world = World::new();
    crate::register(&mut world);
    world.insert_resource(QuestStageState::default());
    world
        .resource_mut::<QuestStageState>()
        .start_quest(QuestFormId(QUEST), None);

    let bound = world.spawn();
    let other = world.spawn();
    let candidate = |reference: u32| SceneAliasCandidate {
        reference_form_id: reference,
        base_form_id: 0xB00 + reference,
        linked_refs: Vec::new(),
        location_ref_types: Vec::new(),
    };
    world.insert(bound, candidate(0xA1));
    world.insert(other, candidate(0xA2));
    install_scene_quest_aliases(
        &mut world,
        [
            QustRecord {
                form_id: QUEST,
                aliases: vec![QuestAlias {
                    alias_id: 1,
                    fill_type: Some(AliasFillType::ForcedReference(0xA1)),
                    ..Default::default()
                }],
                ..Default::default()
            },
            QustRecord {
                form_id: QUEST + 1,
                // Installed but never started: its binding must not count.
                aliases: vec![QuestAlias {
                    alias_id: 1,
                    fill_type: Some(AliasFillType::ForcedReference(0xA1)),
                    ..Default::default()
                }],
                ..Default::default()
            },
        ],
    );
    refresh_scene_actor_bindings(&world);

    assert_eq!(
        running_quests_binding_entity(&world, bound),
        vec![QuestFormId(QUEST)],
        "the running quest bound to the actor is reported, the stopped one is not"
    );
    assert!(
        running_quests_binding_entity(&world, other).is_empty(),
        "an actor no alias binds owns nothing"
    );
    let untracked = world.spawn();
    assert!(
        running_quests_binding_entity(&world, untracked).is_empty(),
        "an untracked entity owns nothing"
    );
}

#[test]
fn running_quest_bound_entities_is_the_bulk_inverse_of_the_scalar_helper() {
    // #5109 — the per-frame Talk arm consumes the bulk form; this pins
    // that it agrees with the scalar helper the activation path keeps.
    let mut world = World::new();
    crate::register(&mut world);
    world.insert_resource(QuestStageState::default());
    world
        .resource_mut::<QuestStageState>()
        .start_quest(QuestFormId(QUEST), None);

    let bound = world.spawn();
    let other = world.spawn();
    let candidate = |reference: u32| SceneAliasCandidate {
        reference_form_id: reference,
        base_form_id: 0xB00 + reference,
        linked_refs: Vec::new(),
        location_ref_types: Vec::new(),
    };
    world.insert(bound, candidate(0xA1));
    world.insert(other, candidate(0xA2));
    install_scene_quest_aliases(
        &mut world,
        [
            QustRecord {
                form_id: QUEST,
                aliases: vec![QuestAlias {
                    alias_id: 1,
                    fill_type: Some(AliasFillType::ForcedReference(0xA1)),
                    ..Default::default()
                }],
                ..Default::default()
            },
            QustRecord {
                form_id: QUEST + 1,
                // Installed but never started: its binding must not count.
                aliases: vec![QuestAlias {
                    alias_id: 1,
                    fill_type: Some(AliasFillType::ForcedReference(0xA1)),
                    ..Default::default()
                }],
                ..Default::default()
            },
        ],
    );
    refresh_scene_actor_bindings(&world);

    let bulk = running_quest_bound_entities(&world);
    assert!(
        bulk.contains(&bound),
        "the actor a running quest binds is in the bulk set"
    );
    assert!(
        !bulk.contains(&other),
        "an actor no alias binds is not in the bulk set"
    );
    let untracked = world.spawn();
    assert!(
        !bulk.contains(&untracked),
        "an untracked entity is not in the bulk set"
    );
    assert_eq!(
        bulk.iter().copied().collect::<Vec<_>>(),
        vec![bound],
        "only the actor the running quest binds is in the bulk set"
    );
}

/// #5293 — the per-frame Talk arm's bound set is memoized on the two
/// change generations that fully determine it (the binding table's and
/// the quest lifecycle's). This is the perf guard the site never had: the
/// rebuild materializes the whole alias-definition table — one Vec per
/// alias-bearing quest in the load order (FO4: 1,336) — plus a running
/// set over the same keys, and `populate_candidates` calls it every frame
/// on the Update exclusive head.
#[test]
fn running_quest_bound_cache_serves_hits_and_invalidates_on_both_generations() {
    let mut world = World::new();
    crate::register(&mut world);
    world.insert_resource(QuestStageState::default());
    world
        .resource_mut::<QuestStageState>()
        .start_quest(QuestFormId(QUEST), None);
    let bound = world.spawn();
    world.insert(
        bound,
        SceneAliasCandidate {
            reference_form_id: 0xA1,
            base_form_id: 0xB1,
            linked_refs: Vec::new(),
            location_ref_types: Vec::new(),
        },
    );
    install_scene_quest_aliases(
        &mut world,
        [QustRecord {
            form_id: QUEST,
            aliases: vec![QuestAlias {
                alias_id: 1,
                fill_type: Some(AliasFillType::ForcedReference(0xA1)),
                ..Default::default()
            }],
            ..Default::default()
        }],
    );
    refresh_scene_actor_bindings(&world);

    // Miss → one rebuild; unchanged generations → served from cache.
    let first = running_quest_bound_entities_cached(&world);
    assert!(first.contains(&bound));
    assert_eq!(world.resource::<RunningQuestBoundCache>().rebuilds, 1);
    let second = running_quest_bound_entities_cached(&world);
    assert_eq!(second, first);
    assert_eq!(
        world.resource::<RunningQuestBoundCache>().rebuilds,
        1,
        "no binding or lifecycle change: the set must come from the cache"
    );

    // Quest-lifecycle half of the key: stopping the quest empties the set…
    world.resource_mut::<QuestStageState>().stop(QuestFormId(QUEST));
    let stopped = running_quest_bound_entities_cached(&world);
    assert!(stopped.is_empty(), "a stopped quest binds nobody");
    assert_eq!(world.resource::<RunningQuestBoundCache>().rebuilds, 2);
    // …and the cached empty is itself a hit — an empty result must be
    // cached, not treated as a miss that rebuilds every frame.
    assert!(running_quest_bound_entities_cached(&world).is_empty());
    assert_eq!(world.resource::<RunningQuestBoundCache>().rebuilds, 2);

    // Restarting the quest repopulates the set (lifecycle half again).
    world
        .resource_mut::<QuestStageState>()
        .start_quest(QuestFormId(QUEST), None);
    assert!(running_quest_bound_entities_cached(&world).contains(&bound));
    assert_eq!(world.resource::<RunningQuestBoundCache>().rebuilds, 3);

    // Binding half of the key: a direct bind invalidates without any
    // lifecycle change. Alias 2 is not an installed definition, so the
    // set's content is unchanged — the rebuild count is what proves the
    // invalidation fired.
    world
        .resource_mut::<SceneActorBindings>()
        .bind(QuestFormId(QUEST), 2, bound);
    let rebound = running_quest_bound_entities_cached(&world);
    assert!(rebound.contains(&bound));
    assert_eq!(
        world.resource::<RunningQuestBoundCache>().rebuilds,
        4,
        "a binding-table change must invalidate the memo even when the \
         derived set happens to be equal"
    );
}

/// #5366 Phase 2 — a `FromEvent` alias fills from the event slots the
/// dispatcher recorded at quest start (R-tag), an L-tag stays unbound,
/// and the fill survives later refreshes because it is re-derived from
/// the recorded event each pass, not written once.
#[test]
fn from_event_alias_fills_from_the_recorded_story_event() {
    let mut world = World::new();
    crate::register(&mut world);
    world.insert_resource(QuestStageState::default());
    world
        .resource_mut::<QuestStageState>()
        .start_quest(QuestFormId(QUEST), None);
    let victim = world.spawn();
    let killer = world.spawn();
    // #5419 — event references are live world actors; the refresh's
    // FromEvent arm probes liveness, so the fixture models them with a
    // transform like every placed actor.
    world.insert(victim, GlobalTransform::default());
    world.insert(killer, GlobalTransform::default());
    install_scene_quest_aliases(
        &mut world,
        [QustRecord {
            form_id: QUEST,
            aliases: vec![
                QuestAlias {
                    alias_id: 1,
                    fill_type: Some(AliasFillType::FromEvent {
                        event_type: *b"KILL",
                        // ALFD stores the same ASCII tag as a CTDA tail:
                        // 0x3152 = "R1" (the victim slot).
                        data: 0x3152,
                    }),
                    ..Default::default()
                },
                QuestAlias {
                    alias_id: 2,
                    fill_type: Some(AliasFillType::FromEvent {
                        event_type: *b"KILL",
                        // 0x3252 = "R2" (the killer slot).
                        data: 0x3252,
                    }),
                    ..Default::default()
                },
                QuestAlias {
                    alias_id: 3,
                    fill_type: Some(AliasFillType::FromEvent {
                        event_type: *b"CLOC",
                        // 0x324C = "L2" (CLOC's new location) — a
                        // location slot, no fill until a location-alias
                        // runtime exists.
                        data: 0x324C,
                    }),
                    ..Default::default()
                },
            ],
            ..Default::default()
        }],
    );
    world.insert_resource(crate::story_manager::StoryEventAliasFill(
        [(
            QuestFormId(QUEST),
            crate::story_manager::StoryEventFill {
                slots: crate::condition::EventDataSlots {
                    reference_1: Some(victim),
                    reference_2: Some(killer),
                    location_1: None,
                    location_2: Some(0x18A56),
                    ..Default::default()
                },
                reference_forms: [None, None],
            },
        )]
        .into_iter()
        .collect(),
    ));

    refresh_scene_actor_bindings(&world);
    {
        let bindings = world.resource::<SceneActorBindings>();
        assert_eq!(
            bindings.resolve(QuestFormId(QUEST), 1),
            Some(victim),
            "R1-tagged FromEvent alias fills with the event's first reference"
        );
        assert_eq!(
            bindings.resolve(QuestFormId(QUEST), 2),
            Some(killer),
            "R2-tagged FromEvent alias fills with the event's second reference"
        );
        assert_eq!(
            bindings.resolve(QuestFormId(QUEST), 3),
            None,
            "L-tagged FromEvent alias stays unbound (no location-alias runtime)"
        );
    }

    // A later refresh (any dirty-mark) re-derives the same fills from the
    // recorded event rather than losing them to the candidate rebuild.
    world
        .resource_mut::<SceneActorBindings>()
        .request_refresh();
    refresh_scene_actor_bindings(&world);
    assert_eq!(
        world
            .resource::<SceneActorBindings>()
            .resolve(QuestFormId(QUEST), 1),
        Some(victim)
    );
}

/// #5394 (GAME-D7-2026-10-08-01) — after a fresh-process load the fill
/// carries no session ids, only the reference FormIds recorded at
/// dispatch. The refresh must re-resolve them among the resident
/// candidates (and PlayerRef to the player) instead of leaving the
/// restored SM quest's event aliases unbound. A session id that now
/// names a different reference re-resolves too.
#[test]
fn from_event_alias_re_resolves_recorded_reference_forms_after_a_load() {
    let mut world = World::new();
    crate::register(&mut world);
    world.insert_resource(QuestStageState::default());
    world
        .resource_mut::<QuestStageState>()
        .start_quest(QuestFormId(QUEST), None);
    let victim = world.spawn();
    world.insert(victim, GlobalTransform::default());
    world.insert(
        victim,
        SceneAliasCandidate {
            reference_form_id: 0x0005_0001,
            base_form_id: 0x0005_0002,
            linked_refs: Vec::new(),
            location_ref_types: Vec::new(),
        },
    );
    let impostor = world.spawn();
    world.insert(impostor, GlobalTransform::default());
    world.insert(
        impostor,
        SceneAliasCandidate {
            reference_form_id: 0x0005_0099,
            base_form_id: 0x0005_0002,
            linked_refs: Vec::new(),
            location_ref_types: Vec::new(),
        },
    );
    let player = world.spawn();
    world.insert(player, GlobalTransform::default());
    world.insert_resource(crate::papyrus_demo::PapyrusPlayerEntity(player));
    install_scene_quest_aliases(
        &mut world,
        [QustRecord {
            form_id: QUEST,
            aliases: vec![
                QuestAlias {
                    alias_id: 1,
                    fill_type: Some(AliasFillType::FromEvent {
                        event_type: *b"KILL",
                        data: 0x3152, // R1 — the victim
                    }),
                    ..Default::default()
                },
                QuestAlias {
                    alias_id: 2,
                    fill_type: Some(AliasFillType::FromEvent {
                        event_type: *b"KILL",
                        data: 0x3252, // R2 — the killer (the player)
                    }),
                    ..Default::default()
                },
            ],
            ..Default::default()
        }],
    );
    // The state a load leaves: slots dropped (not saved), FormIds kept.
    world.insert_resource(crate::story_manager::StoryEventAliasFill(
        [(
            QuestFormId(QUEST),
            crate::story_manager::StoryEventFill {
                slots: crate::condition::EventDataSlots::default(),
                reference_forms: [Some(0x0005_0001), Some(0x14)],
            },
        )]
        .into_iter()
        .collect(),
    ));
    refresh_scene_actor_bindings(&world);
    {
        let bindings = world.resource::<SceneActorBindings>();
        assert_eq!(bindings.resolve(QuestFormId(QUEST), 1), Some(victim));
        assert_eq!(bindings.resolve(QuestFormId(QUEST), 2), Some(player));
    }

    // A session id now naming a different reference does not win.
    world
        .resource_mut::<crate::story_manager::StoryEventAliasFill>()
        .0
        .get_mut(&QuestFormId(QUEST))
        .unwrap()
        .slots
        .reference_1 = Some(impostor);
    world
        .resource_mut::<SceneActorBindings>()
        .request_refresh();
    refresh_scene_actor_bindings(&world);
    assert_eq!(
        world
            .resource::<SceneActorBindings>()
            .resolve(QuestFormId(QUEST), 1),
        Some(victim)
    );
}

/// #5419 — the fill's reference slots are session `EntityId`s. A slot
/// entity whose cell unloaded (despawned) or a Dead actor (unless the
/// alias allows dead) must NOT bind: the pre-fix refresh re-inserted the
/// stale id, reporting the alias as filled while it pointed at nothing
/// — the opposite of the fill map's old "reload-stable" doc claim, now
/// corrected to session-scoped.
#[test]
fn from_event_alias_skips_stale_and_dead_slot_entities() {
    let mut world = World::new();
    crate::register(&mut world);
    world.insert_resource(QuestStageState::default());
    world
        .resource_mut::<QuestStageState>()
        .start_quest(QuestFormId(QUEST), None);

    let despawned = world.spawn();
    world.insert(despawned, GlobalTransform::default());
    let dead = world.spawn();
    world.insert(dead, GlobalTransform::default());
    world.insert(dead, byroredux_core::ecs::components::Dead);
    install_scene_quest_aliases(
        &mut world,
        [QustRecord {
            form_id: QUEST,
            aliases: vec![
                QuestAlias {
                    alias_id: 1,
                    fill_type: Some(AliasFillType::FromEvent {
                        event_type: *b"KILL",
                        data: 0x3152, // "R1"
                    }),
                    ..Default::default()
                },
                QuestAlias {
                    alias_id: 2,
                    fill_type: Some(AliasFillType::FromEvent {
                        event_type: *b"KILL",
                        data: 0x3252, // "R2"
                    }),
                    ..Default::default()
                },
                QuestAlias {
                    alias_id: 3,
                    // ALLOW_DEAD: a Dead reference may still fill.
                    flags: byroredux_plugin::esm::records::AliasFlags(ALIAS_FLAG_ALLOW_DEAD),
                    fill_type: Some(AliasFillType::FromEvent {
                        event_type: *b"KILL",
                        data: 0x3252, // "R2" again
                    }),
                    ..Default::default()
                },
            ],
            ..Default::default()
        }],
    );
    world.insert_resource(crate::story_manager::StoryEventAliasFill(
        [(
            QuestFormId(QUEST),
            crate::story_manager::StoryEventFill {
                slots: crate::condition::EventDataSlots {
                    reference_1: Some(despawned),
                    reference_2: Some(dead),
                    location_1: None,
                    location_2: None,
                    ..Default::default()
                },
                reference_forms: [None, None],
            },
        )]
        .into_iter()
        .collect(),
    ));

    // The R1 actor's cell unloaded between the event and the refresh.
    world.despawn(despawned);

    refresh_scene_actor_bindings(&world);
    let bindings = world.resource::<SceneActorBindings>();
    assert_eq!(
        bindings.resolve(QuestFormId(QUEST), 1),
        None,
        "a despawned slot entity must not bind — the alias stays unbound \
         (StoryManagerEventUnavailable) until a re-fired event re-fills"
    );
    assert_eq!(
        bindings.resolve(QuestFormId(QUEST), 2),
        None,
        "a Dead slot entity must not bind without ALLOW_DEAD"
    );

    // ALLOW_DEAD parity with candidate fills: alias 3 reads the same R2
    // slot as alias 2 and DOES bind the Dead actor.
    assert_eq!(
        bindings.resolve(QuestFormId(QUEST), 3),
        Some(dead),
        "ALLOW_DEAD + FromEvent binds a Dead reference — candidate parity"
    );
}

/// #6006 — a `FromEvent` alias obeys the Reserves / Allow Reserved rule like a
/// candidate fill: an event slot naming a reference another quest's alias
/// reserved stays unbound, unless the alias is Allow Reserved.
#[test]
fn from_event_alias_honours_reserved_references() {
    use byroredux_plugin::esm::records::{AliasFlags, ALIAS_FLAG_ALLOW_RESERVED};
    let mut world = World::new();
    crate::register(&mut world);
    let actor = world.spawn();
    world.insert(actor, GlobalTransform::default());
    world.insert(
        actor,
        SceneAliasCandidate {
            reference_form_id: 0xA1,
            base_form_id: 0xB1,
            linked_refs: Vec::new(),
            location_ref_types: Vec::new(),
        },
    );
    let from_event = |flags: u32| QuestAlias {
        alias_id: 1,
        flags: AliasFlags(flags),
        fill_type: Some(AliasFillType::FromEvent {
            event_type: *b"KILL",
            data: 0x3152, // "R1"
        }),
        ..Default::default()
    };
    install_scene_quest_aliases(
        &mut world,
        [
            QustRecord {
                form_id: 0x100,
                aliases: vec![QuestAlias {
                    alias_id: 1,
                    fill_type: Some(AliasFillType::ForcedReference(0xA1)),
                    flags: AliasFlags(ALIAS_FLAG_RESERVES),
                    ..Default::default()
                }],
                ..Default::default()
            },
            QustRecord {
                form_id: 0x200,
                aliases: vec![from_event(0)],
                ..Default::default()
            },
            QustRecord {
                form_id: 0x300,
                aliases: vec![from_event(ALIAS_FLAG_ALLOW_RESERVED)],
                ..Default::default()
            },
        ],
    );
    let fill = || crate::story_manager::StoryEventFill {
        slots: crate::condition::EventDataSlots {
            reference_1: Some(actor),
            ..Default::default()
        },
        reference_forms: [None, None],
    };
    world.insert_resource(crate::story_manager::StoryEventAliasFill(
        [(QuestFormId(0x200), fill()), (QuestFormId(0x300), fill())]
            .into_iter()
            .collect(),
    ));

    refresh_scene_actor_bindings(&world);
    let bindings = world.resource::<SceneActorBindings>();
    assert_eq!(bindings.resolve(QuestFormId(0x100), 1), Some(actor));
    assert_eq!(
        bindings.resolve(QuestFormId(0x200), 1),
        None,
        "an event slot naming a reserved reference must not double-book it"
    );
    assert_eq!(
        bindings.resolve(QuestFormId(0x300), 1),
        Some(actor),
        "Allow Reserved still binds it"
    );
}

/// Without a recorded event (the quest started by script/console, or no
/// Story Manager at all), a `FromEvent` alias simply stays unbound —
/// never a crash, never a world-candidate fill.
#[test]
fn from_event_alias_without_recorded_event_stays_unbound() {
    let mut world = World::new();
    crate::register(&mut world);
    world.insert_resource(QuestStageState::default());
    world
        .resource_mut::<QuestStageState>()
        .start_quest(QuestFormId(QUEST), None);
    let bystander = world.spawn();
    world.insert(
        bystander,
        SceneAliasCandidate {
            reference_form_id: 0xA1,
            base_form_id: 0xB1,
            linked_refs: Vec::new(),
            location_ref_types: Vec::new(),
        },
    );
    install_scene_quest_aliases(
        &mut world,
        [QustRecord {
            form_id: QUEST,
            aliases: vec![QuestAlias {
                alias_id: 1,
                fill_type: Some(AliasFillType::FromEvent {
                    event_type: *b"KILL",
                    data: 0x3152,
                }),
                ..Default::default()
            }],
            ..Default::default()
        }],
    );

    refresh_scene_actor_bindings(&world);

    assert_eq!(
        world
            .resource::<SceneActorBindings>()
            .resolve(QuestFormId(QUEST), 1),
        None,
        "no recorded event — the alias declines rather than scanning candidates"
    );
}

/// M47.2 — a Created Object alias created *In* another alias grants one of
/// its base item to the target's inventory, once (the grant ledger keys it by
/// the created alias). A base outside the inventory item forms (a leveled
/// list here) and an "At" creation are not modeled and grant nothing; the
/// created alias itself stays unbound.
#[test]
fn created_object_in_alias_grants_its_item_once() {
    let mut world = World::new();
    crate::register(&mut world);
    let boss = world.spawn();
    world.insert(
        boss,
        SceneAliasCandidate {
            reference_form_id: 0xA1,
            base_form_id: 0xB1,
            linked_refs: Vec::new(),
            location_ref_types: Vec::new(),
        },
    );
    world.insert_resource(crate::InventoryItemForms([0xC9, 0xCA].into_iter().collect()));
    let created = |alias_id, base, create_mode| QuestAlias {
        alias_id,
        fill_type: Some(AliasFillType::CreatedObject {
            base,
            target_alias: 1,
            create_mode,
            level: 0,
        }),
        ..Default::default()
    };
    install_scene_quest_aliases(
        &mut world,
        [QustRecord {
            form_id: QUEST,
            aliases: vec![
                // A Quest Object reference alias whose own CNTO item is no quest object.
                QuestAlias {
                    alias_id: 1,
                    fill_type: Some(AliasFillType::ForcedReference(0xA1)),
                    flags: byroredux_plugin::esm::records::AliasFlags(byroredux_plugin::esm::records::ALIAS_FLAG_QUEST_OBJECT),
                    injected: byroredux_plugin::esm::records::AliasInjectedData {
                        inventory: vec![(0xCB, 1)],
                        ..Default::default()
                    },
                    ..Default::default()
                },
                QuestAlias {
                    flags: byroredux_plugin::esm::records::AliasFlags(byroredux_plugin::esm::records::ALIAS_FLAG_QUEST_OBJECT),
                    ..created(2, 0xC9, 0x8000) // the boss's key: In
                },
                created(3, 0xCA, 0x0000),      // At: a spawn, not modeled
                created(4, 0xDEAD_BEEF, 0x8000), // a leveled list: not an item form
            ],
            ..Default::default()
        }],
    );
    refresh_scene_actor_bindings(&world);
    mark_scene_actor_bindings_dirty(&world);
    refresh_scene_actor_bindings(&world);

    let items: Vec<(u32, u32)> = world
        .get::<Inventory>(boss)
        .expect("the created item made an inventory")
        .items
        .iter()
        .map(|stack| (stack.base_form_id, stack.count))
        .collect();
    assert_eq!(items, vec![(0xC9, 1), (0xCB, 1)], "granted once, In only, item forms only");
    // #7664 — the created key is a quest object wherever it ends up; the alias's CNTO item is not.
    assert_eq!(crate::quest_object_items(&world), HashMap::from([(0xC9, 1)]));
    let bindings = world.resource::<SceneActorBindings>();
    assert_eq!(
        bindings.resolve(crate::QuestFormId(QUEST), 2),
        None,
        "the created alias stays unbound"
    );
}

/// M47.2 — location aliases fill in list order: a specific location, a
/// reference alias's current location (optionally its keyword-selected
/// parent), another quest's location alias, an event's location slot, and a
/// condition-matched location; each holds until its quest stops.
#[test]
fn location_aliases_fill_by_each_authored_mechanism_and_hold_until_stop() {
    use crate::location::tests::{
        whiterun_index, DRAGONSREACH, DRAGONSREACH_CELL, LOC_TYPE_CITY, LOC_TYPE_HOLD, TAMRIEL,
        WHITERUN, WHITERUN_HOLD,
    };
    use crate::location::{install_location_table, LocationAliasBindings};
    use crate::story_manager::{StoryEventAliasFill, StoryEventFill};
    use byroredux_core::ecs::components::{CellFormId, CellRoot};
    use byroredux_plugin::esm::records::condition::{
        ComparisonOp, Condition, ConditionValue, RunOn,
    };
    const SOURCE: u32 = 0x300;

    let mut world = World::new();
    crate::register(&mut world);
    install_location_table(&mut world, &whiterun_index());
    world.insert_resource(QuestStageState::default());
    for quest in [QUEST, SOURCE] {
        world
            .resource_mut::<QuestStageState>()
            .start_quest(QuestFormId(quest), None);
    }
    let cell_root = world.spawn();
    world.insert(cell_root, CellFormId(DRAGONSREACH_CELL));
    let jarl = world.spawn();
    world.insert(jarl, CellRoot(cell_root));
    world.insert(
        jarl,
        SceneAliasCandidate {
            reference_form_id: 0xA1,
            base_form_id: 0xB1,
            linked_refs: Vec::new(),
            location_ref_types: Vec::new(),
        },
    );
    world.insert(jarl, GlobalTransform::IDENTITY);
    world.insert_resource(StoryEventAliasFill(HashMap::from([(
        QuestFormId(QUEST),
        StoryEventFill {
            slots: crate::condition::EventDataSlots {
                location_2: Some(WHITERUN),
                ..Default::default()
            },
            reference_forms: [None, None],
        },
    )])));
    let is_city = Condition {
        function_index: 562,
        comparator: ComparisonOp::Eq,
        comparand: ConditionValue::Literal(1.0),
        param_1: LOC_TYPE_CITY,
        run_on: RunOn::Subject,
        ..Default::default()
    };
    let location = |alias_id, fill_type| QuestAlias {
        alias_id,
        is_location: true,
        fill_type,
        ..Default::default()
    };
    let l2 = i32::from_le_bytes(*b"L2\0\0");
    install_scene_quest_aliases(
        &mut world,
        [
            QustRecord {
                form_id: SOURCE,
                aliases: vec![location(0, Some(AliasFillType::ForcedLocation(TAMRIEL)))],
                ..Default::default()
            },
            QustRecord {
                form_id: QUEST,
                aliases: vec![
                    QuestAlias {
                        alias_id: 0,
                        fill_type: Some(AliasFillType::ForcedReference(0xA1)),
                        ..Default::default()
                    },
                    location(1, Some(AliasFillType::ForcedLocation(DRAGONSREACH))),
                    location(
                        2,
                        Some(AliasFillType::LocationAliasReference {
                            alias_id: 0,
                            keyword: None,
                            ref_type: None,
                        }),
                    ),
                    location(
                        3,
                        Some(AliasFillType::LocationAliasReference {
                            alias_id: 0,
                            keyword: Some(LOC_TYPE_HOLD),
                            ref_type: None,
                        }),
                    ),
                    location(
                        4,
                        Some(AliasFillType::ExternalAlias {
                            quest: SOURCE,
                            alias_id: 0,
                        }),
                    ),
                    QuestAlias {
                        match_conditions: vec![is_city],
                        ..location(
                            5,
                            Some(AliasFillType::FromEvent {
                                event_type: *b"CLOC",
                                data: l2,
                            }),
                        )
                    },
                    QuestAlias {
                        match_conditions: vec![is_city],
                        ..location(6, None)
                    },
                    location(7, None),
                    QuestAlias {
                        match_conditions: vec![is_city],
                        flags: byroredux_plugin::esm::records::AliasFlags(
                            byroredux_plugin::esm::records::ALIAS_FLAG_ALLOW_REUSE,
                        ),
                        ..location(8, None)
                    },
                ],
                ..Default::default()
            },
        ],
    );
    refresh_scene_actor_bindings(&world);

    let bound = |world: &World, alias_id| {
        world
            .resource::<LocationAliasBindings>()
            .resolve(QuestFormId(QUEST), alias_id)
    };
    assert_eq!(bound(&world, 1), Some(DRAGONSREACH), "specific location");
    assert_eq!(
        bound(&world, 2),
        Some(DRAGONSREACH),
        "reference alias location"
    );
    assert_eq!(
        bound(&world, 3),
        Some(WHITERUN_HOLD),
        "keyword-selected parent"
    );
    // The source quest (0x300) fills after this one (FormID order); the
    // external alias is retried in the pass's fixed point (#6002), so it
    // binds in this very refresh rather than lagging one behind.
    assert_eq!(bound(&world, 4), Some(TAMRIEL), "external alias, same refresh");
    assert_eq!(
        bound(&world, 5),
        Some(WHITERUN),
        "event location passing its conditions"
    );
    assert_eq!(bound(&world, 6), None, "the one city is already in alias 5");
    assert_eq!(bound(&world, 7), None, "no fill mechanism");
    assert_eq!(bound(&world, 8), Some(WHITERUN), "Allow Reuse in Quest");

    world.resource_mut::<SceneActorBindings>().dirty = true;
    refresh_scene_actor_bindings(&world);
    assert_eq!(bound(&world, 4), Some(TAMRIEL), "external alias");
    let diagnostics = quest_alias_diagnostics(&world, QuestFormId(QUEST)).unwrap();
    assert_eq!(
        diagnostics[1].state,
        QuestAliasResolutionState::BoundLocation(DRAGONSREACH)
    );

    world
        .resource_mut::<QuestStageState>()
        .stop(QuestFormId(QUEST));
    world.resource_mut::<SceneActorBindings>().dirty = true;
    refresh_scene_actor_bindings(&world);
    assert_eq!(
        bound(&world, 1),
        None,
        "a stopped quest's location aliases clear"
    );
}

/// #6002 — a reference alias whose match conditions read a location alias of
/// its own quest (`GetInCurrentLocAlias`) sees the location bound earlier in the
/// SAME refresh. Before the fix the candidate scan evaluated against the
/// committed (on the quest-start refresh: empty) `LocationAliasBindings`, so the
/// alias stayed unbound until something unrelated re-dirtied the bindings.
#[test]
fn reference_alias_gated_on_a_location_alias_fills_in_the_same_refresh() {
    use crate::location::tests::{
        whiterun_index, DRAGONSREACH_CELL, WHITERUN_HOLD,
    };
    use crate::location::{install_location_table, LocationAliasBindings};
    use byroredux_core::ecs::components::{CellFormId, CellRoot};
    use byroredux_plugin::esm::records::condition::{
        ComparisonOp, Condition, ConditionValue, RunOn,
    };

    let mut world = World::new();
    crate::register(&mut world);
    install_location_table(&mut world, &whiterun_index());
    world.insert_resource(QuestStageState::default());
    world
        .resource_mut::<QuestStageState>()
        .start_quest(QuestFormId(QUEST), None);
    let cell_root = world.spawn();
    world.insert(cell_root, CellFormId(DRAGONSREACH_CELL));
    let jarl = world.spawn();
    world.insert(jarl, CellRoot(cell_root));
    world.insert(
        jarl,
        SceneAliasCandidate {
            reference_form_id: 0xA1,
            base_form_id: 0xB1,
            linked_refs: Vec::new(),
            location_ref_types: Vec::new(),
        },
    );
    world.insert(jarl, GlobalTransform::IDENTITY);
    // "In the current location of alias 1" (condition 360).
    let in_loc_alias_1 = Condition {
        function_index: 360,
        comparator: ComparisonOp::Eq,
        comparand: ConditionValue::Literal(1.0),
        param_1: 1,
        run_on: RunOn::Subject,
        ..Default::default()
    };
    install_scene_quest_aliases(
        &mut world,
        [QustRecord {
            form_id: QUEST,
            aliases: vec![
                QuestAlias {
                    alias_id: 1,
                    is_location: true,
                    fill_type: Some(AliasFillType::ForcedLocation(WHITERUN_HOLD)),
                    ..Default::default()
                },
                QuestAlias {
                    alias_id: 2,
                    match_conditions: vec![in_loc_alias_1],
                    ..Default::default()
                },
            ],
            ..Default::default()
        }],
    );
    refresh_scene_actor_bindings(&world);
    assert_eq!(
        world
            .resource::<LocationAliasBindings>()
            .resolve(QuestFormId(QUEST), 1),
        Some(WHITERUN_HOLD)
    );
    assert_eq!(
        world
            .resource::<SceneActorBindings>()
            .resolve(QuestFormId(QUEST), 2),
        Some(jarl),
        "the reference alias must see the location alias filled earlier in this pass"
    );
}

/// M47.2 — a Created Object "At" alias records its reference once the target
/// alias binds, binds to the spawned reference, and its record is dropped
/// when the quest stops.
#[test]
fn created_at_alias_records_binds_and_drops_with_its_quest() {
    use crate::created_references::{CreatedReferences, CREATED_FORM_ID_BASE};
    let mut world = World::new();
    crate::register(&mut world);
    world.insert_resource(QuestStageState::default());
    world
        .resource_mut::<QuestStageState>()
        .start_quest(QuestFormId(QUEST), None);
    let marker = world.spawn();
    world.insert(
        marker,
        SceneAliasCandidate {
            reference_form_id: 0xA1,
            base_form_id: 0x32,
            linked_refs: Vec::new(),
            location_ref_types: Vec::new(),
        },
    );
    install_scene_quest_aliases(
        &mut world,
        [QustRecord {
            form_id: QUEST,
            aliases: vec![
                QuestAlias {
                    alias_id: 0,
                    fill_type: Some(AliasFillType::ForcedReference(0xA1)),
                    ..Default::default()
                },
                QuestAlias {
                    alias_id: 1,
                    fill_type: Some(AliasFillType::CreatedObject {
                        base: 0xB1,
                        target_alias: 0,
                        create_mode: 0,
                        level: 1,
                    }),
                    ..Default::default()
                },
            ],
            ..Default::default()
        }],
    );
    refresh_scene_actor_bindings(&world);
    let record = world
        .resource::<CreatedReferences>()
        .get(QuestFormId(QUEST), 1)
        .cloned()
        .expect("created once the target bound");
    assert_eq!(record.form_id, CREATED_FORM_ID_BASE);
    assert_eq!((record.base, record.level, record.at_reference), (0xB1, 1, 0xA1));
    assert_eq!(
        quest_alias_diagnostics(&world, QuestFormId(QUEST)).unwrap()[1].state,
        QuestAliasResolutionState::CreatedReferenceNotSpawned(record.form_id)
    );

    // The engine spawns it as an ordinary reference candidate.
    let spawned = world.spawn();
    world.insert(
        spawned,
        SceneAliasCandidate {
            reference_form_id: record.form_id,
            base_form_id: 0xB1,
            linked_refs: Vec::new(),
            location_ref_types: Vec::new(),
        },
    );
    world.resource_mut::<SceneActorBindings>().dirty = true;
    refresh_scene_actor_bindings(&world);
    let bindings = world.resource::<SceneActorBindings>();
    assert_eq!(bindings.resolve(QuestFormId(QUEST), 1), Some(spawned));
    drop(bindings);
    assert_eq!(
        world
            .resource::<CreatedReferences>()
            .get(QuestFormId(QUEST), 1)
            .map(|record| record.form_id),
        Some(record.form_id),
        "a bound creation is not created again"
    );

    world
        .resource_mut::<QuestStageState>()
        .stop(QuestFormId(QUEST));
    world.resource_mut::<SceneActorBindings>().dirty = true;
    refresh_scene_actor_bindings(&world);
    assert!(world
        .resource::<CreatedReferences>()
        .get(QuestFormId(QUEST), 1)
        .is_none());
}

/// M47.2 — a scripted `ForceRefTo` binds its reference over the authored
/// fill, `Clear` unbinds, and both drop when the quest stops.
#[test]
fn scripted_alias_overrides_apply_in_the_refresh() {
    use crate::alias_overrides::{AliasOverride, AliasOverrides};
    let mut world = World::new();
    crate::register(&mut world);
    world.insert_resource(QuestStageState::default());
    world
        .resource_mut::<QuestStageState>()
        .start_quest(QuestFormId(QUEST), None);
    let candidate = |reference_form_id| SceneAliasCandidate {
        reference_form_id,
        base_form_id: 0xB1,
        linked_refs: Vec::new(),
        location_ref_types: Vec::new(),
    };
    let authored = world.spawn();
    world.insert(authored, candidate(0xA1));
    let forced = world.spawn();
    world.insert(forced, candidate(0xA2));
    install_scene_quest_aliases(
        &mut world,
        [QustRecord {
            form_id: QUEST,
            aliases: vec![QuestAlias {
                alias_id: 0,
                fill_type: Some(AliasFillType::ForcedReference(0xA1)),
                ..Default::default()
            }],
            ..Default::default()
        }],
    );
    let bound = |world: &World| {
        world
            .resource::<SceneActorBindings>()
            .resolve(QuestFormId(QUEST), 0)
    };
    refresh_scene_actor_bindings(&world);
    assert_eq!(bound(&world), Some(authored));

    world
        .resource_mut::<AliasOverrides>()
        .set(QuestFormId(QUEST), 0, AliasOverride::Forced(0xA2));
    world.resource_mut::<SceneActorBindings>().dirty = true;
    refresh_scene_actor_bindings(&world);
    assert_eq!(bound(&world), Some(forced), "ForceRefTo wins over the fill");

    world
        .resource_mut::<AliasOverrides>()
        .set(QuestFormId(QUEST), 0, AliasOverride::Cleared);
    world.resource_mut::<SceneActorBindings>().dirty = true;
    refresh_scene_actor_bindings(&world);
    assert_eq!(bound(&world), None, "Clear empties the alias");

    world
        .resource_mut::<QuestStageState>()
        .stop(QuestFormId(QUEST));
    world.resource_mut::<SceneActorBindings>().dirty = true;
    refresh_scene_actor_bindings(&world);
    assert_eq!(
        world.resource::<AliasOverrides>().get(QuestFormId(QUEST), 0),
        None,
        "a stopped quest's overrides drop"
    );
}

/// M47.2 — `ForceLocationTo` makes the location alias hold the location in the
/// alias's place in the fill order, over whatever its fill would pick.
#[test]
fn force_location_to_overrides_a_location_alias_fill() {
    use crate::location::tests::{whiterun_index, DRAGONSREACH, WHITERUN};
    use crate::location::{install_location_table, LocationAliasBindings};
    use crate::{AliasOverride, AliasOverrides};

    let mut world = World::new();
    crate::register(&mut world);
    install_location_table(&mut world, &whiterun_index());
    world.insert_resource(QuestStageState::default());
    install_scene_quest_aliases(
        &mut world,
        [QustRecord {
            form_id: QUEST,
            aliases: vec![QuestAlias {
                alias_id: 0,
                is_location: true,
                fill_type: Some(AliasFillType::ForcedLocation(WHITERUN)),
                ..Default::default()
            }],
            ..Default::default()
        }],
    );
    world.resource_mut::<QuestStageState>().start_quest(QuestFormId(QUEST), None);
    let bound = |world: &World| world.resource::<LocationAliasBindings>().resolve(QuestFormId(QUEST), 0);
    mark_scene_actor_bindings_dirty(&world);
    refresh_scene_actor_bindings(&world);
    assert_eq!(bound(&world), Some(WHITERUN));
    world
        .resource_mut::<AliasOverrides>()
        .set(QuestFormId(QUEST), 0, AliasOverride::ForcedLocation(DRAGONSREACH));
    mark_scene_actor_bindings_dirty(&world);
    refresh_scene_actor_bindings(&world);
    assert_eq!(bound(&world), Some(DRAGONSREACH));
}

/// M47.2 — CK *Quest Alias Tab*, Allow Cleared: a condition-matched location
/// alias never takes a cleared location unless flagged, and a flagged one
/// still prefers an uncleared match.
#[test]
fn location_aliases_skip_cleared_locations_unless_allowed() {
    use crate::location::tests::{whiterun_index, DRAGONSREACH, LOC_TYPE_HOLD, TAMRIEL, WHITERUN};
    use crate::location::{install_location_table, LocationAliasBindings, LocationClearState};
    use byroredux_plugin::esm::records::condition::{
        ComparisonOp, Condition, ConditionValue, RunOn,
    };
    use byroredux_plugin::esm::records::{AliasFlags, ALIAS_FLAG_ALLOW_CLEARED, ALIAS_FLAG_ALLOW_REUSE};
    const LATER: u32 = 0x300;

    let mut world = World::new();
    crate::register(&mut world);
    install_location_table(&mut world, &whiterun_index());
    world.insert_resource(QuestStageState::default());
    // Not a hold: Tamriel, Whiterun and Dragonsreach match.
    let not_a_hold = Condition {
        function_index: 562,
        comparator: ComparisonOp::Ne,
        comparand: ConditionValue::Literal(1.0),
        param_1: LOC_TYPE_HOLD,
        run_on: RunOn::Subject,
        ..Default::default()
    };
    let alias = |alias_id, flags| QuestAlias {
        alias_id,
        is_location: true,
        match_conditions: vec![not_a_hold],
        flags: AliasFlags(ALIAS_FLAG_ALLOW_REUSE | flags),
        ..Default::default()
    };
    let quest = |form_id| QustRecord {
        form_id,
        aliases: vec![alias(0, 0), alias(1, ALIAS_FLAG_ALLOW_CLEARED)],
        ..Default::default()
    };
    install_scene_quest_aliases(&mut world, [quest(QUEST), quest(LATER)]);
    let bound = |world: &World, quest, alias_id| {
        world
            .resource::<LocationAliasBindings>()
            .resolve(QuestFormId(quest), alias_id)
    };
    let start = |world: &World, quest| {
        world
            .resource_mut::<QuestStageState>()
            .start_quest(QuestFormId(quest), None);
        mark_scene_actor_bindings_dirty(world);
        refresh_scene_actor_bindings(world);
    };

    for location in [TAMRIEL, WHITERUN] {
        world.resource_mut::<LocationClearState>().set_cleared(location, true);
    }
    start(&world, QUEST);
    assert_eq!(bound(&world, QUEST, 0), Some(DRAGONSREACH), "the one uncleared match");
    assert_eq!(bound(&world, QUEST, 1), Some(DRAGONSREACH), "uncleared preferred");

    world.resource_mut::<LocationClearState>().set_cleared(DRAGONSREACH, true);
    start(&world, LATER);
    assert_eq!(bound(&world, LATER, 0), None, "every match is cleared");
    assert!(
        bound(&world, LATER, 1).is_some_and(|location| [TAMRIEL, WHITERUN, DRAGONSREACH]
            .contains(&location)),
        "Allow Cleared takes a cleared match"
    );
}
