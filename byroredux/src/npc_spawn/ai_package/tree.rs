//! Skyrim+ ambient package trees (M42, AIP-TREE-001..008): which leaf an actor runs, and what each leaf installs.
//!
//! A Skyrim+ package names its behaviour in a procedure tree (the template's ordered leaves) and carries the
//! values the leaves read as data inputs. The tree's branches (Sequence, Simultaneous, Stacked) stay implicit
//! in the decode (PACKAL §5) but for one fact each leaf keeps of them, [`PackProcedure::lead_in`]: a Sequence
//! goes on to something after it.
//!
//! 1. **Closing leaves, then lead-ins; own conditions** (AIP-TREE-001). The first leaf in [`leaf_order`] whose
//!    own conditions pass and whose behaviour the engine runs is the package's behaviour. A leaf whose
//!    conditions the evaluator does not fully model, or that cannot be answered because there is no actor to
//!    answer them for, is skipped rather than passed (the #5376 rule: a fail-open pass must not arm a
//!    behaviour). 116 of the 1,627 leaves of the vanilla Skyrim packages the driver declined before this
//!    carried conditions.
//!
//!    A lead-in only prepares what the sequence ends on: the `Travel`, `LockDoors` and `Find`-while-`Sandbox` of
//!    the `Sleep` template (`Travel, LockDoors, Simultaneous[Find, Sandbox], Sleep`) get an actor to the bed,
//!    and the engine's Sleep, Eat, Sit and Travel runtimes walk to their target themselves. So the leaves that
//!    close their sequences come first and the lead-ins are the fallback when none of them installs: an actor
//!    whose `Sleep` leaf finds no bed sandboxes there instead of standing.
//!
//!    Within each of those two groups the two leaves PACKAL verified against real data keep their precedence: a
//!    `Sandbox` leaf, else a `Patrol` leaf, before any other leaf is considered (each the first, in tree order,
//!    whose conditions pass). The shared `Travel -> UnlockDoors -> Sandbox` template is a sequence that ends in
//!    the open-ended leaf: taking its `Travel` first would stop 300+ vanilla sandboxers at their first
//!    waypoint. The rest of the leaves are walked in tree order. A tree whose structure is not authored (every
//!    leaf a closing one) keeps exactly that order.
//! 2. **Per leaf**, with the values read from the leaf's data inputs ([`procedure_inputs`]):
//!    `Sandbox` / `Patrol` (PACKAL §4-5), `Travel` (AIP-TREE-002), `Sleep` / `Eat` (-003), `Sit` (-004),
//!    `ForceGreet` (-005), `Follow` / `Escort` / `Guard` / `Flee`, and `Wander` when it is the whole tree (-006).
//! 3. **Anything else** is declined with the reason `no-runtime` and the leaf's name (AIP-TREE-007), in the one
//!    debug line the package's other declines use (AIP-DX-002).
//!
//! Nothing here names a game (AIP-TREE-008): FO4 and Starfield trees run through the same code, and a difference
//! in leaf names or input layout belongs in the `PackRecord` decode.

use super::*;
use byroredux_plugin::esm::records::misc::pack::ForceGreetLine;
use byroredux_plugin::esm::records::{PackDataTargetKind, PackProcedure};
use byroredux_scripting::package::procedure_inputs;

/// Why a leaf installs nothing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum LeafDecline {
    /// The engine has no runtime for this kind of leaf (AIP-TREE-007).
    NoRuntime,
    /// The leaf's own conditions use a function the evaluator does not model, or there was no actor to
    /// evaluate them for.
    UnansweredCondition,
    /// The leaf's conditions evaluated false.
    ConditionsNotMet,
    /// A runtime exists, but the data inputs did not give it something it can run on: Travel's destination is
    /// a quest alias the install cannot resolve, a ForceGreet that does not address the player.
    UnresolvedInput,
    /// Wander installs only as the whole tree (AIP-TREE-006).
    NotRootLeaf,
}

impl LeafDecline {
    pub(super) fn reason(self) -> &'static str {
        match self {
            Self::NoRuntime => "no-runtime",
            Self::UnansweredCondition => "unmodelled-condition",
            Self::ConditionsNotMet => "conditions-not-met",
            Self::UnresolvedInput => "unresolved-input",
            Self::NotRootLeaf => "not-root-leaf",
        }
    }
}

/// The package's behaviour, if any leaf of its tree installs; `actor` is the subject the leaves' own conditions
/// run on (`None` where there is no entity yet: a leaf with conditions is then skipped, not passed). On a decline,
/// every leaf the walk met with the reason it installed nothing (AIP-TREE-007).
pub(super) fn tree_decision(
    package: &PackRecord,
    template: &PackRecord,
    actor_form_id: u32,
    actor: Option<EntityId>,
    world: &World,
) -> Result<AmbientBehavior, Vec<(String, LeafDecline)>> {
    let whole_tree = template.procedures.len() == 1;
    let mut declines: Vec<(String, LeafDecline)> = Vec::new();
    for leaf in leaf_order(&template.procedures) {
        let decided = leaf_conditions(leaf, actor, world)
            .and_then(|()| leaf_behavior(leaf, package, template, actor_form_id, whole_tree, world));
        match decided {
            Ok(behavior) => return Ok(behavior),
            Err(decline) => declines.push((leaf.procedure_type.clone(), decline)),
        }
    }
    Err(declines)
}

/// The order a tree's leaves are tried in: the leaves that close their sequences before the lead-ins
/// ([`PackProcedure::lead_in`]), and in each of those groups Sandbox leaves, then Patrol leaves (PACKAL's
/// verified pair), then the rest, every run in tree order.
fn leaf_order(procedures: &[PackProcedure]) -> Vec<&PackProcedure> {
    let precedence = |leaf: &PackProcedure| match leaf.procedure_type.as_str() {
        "Sandbox" => 0,
        "Patrol" => 1,
        _ => 2,
    };
    let mut ordered: Vec<&PackProcedure> = procedures.iter().collect();
    // A stable sort: leaves of one rank stay in tree order.
    ordered.sort_by_key(|leaf| (leaf.lead_in, precedence(leaf)));
    ordered
}

/// [`tree_decision`] as the installer uses it: the behaviour, or `None` with the one debug line.
pub(super) fn behavior_from_tree(
    package: &PackRecord,
    template: &PackRecord,
    actor_form_id: u32,
    actor: Option<EntityId>,
    world: &World,
) -> Option<AmbientBehavior> {
    match tree_decision(package, template, actor_form_id, actor, world) {
        Ok(behavior) => Some(behavior),
        Err(declines) => {
            if !declines.is_empty() {
                log::debug!(
                    "package decline: {:08X} {} tree leaves: {}",
                    package.form_id,
                    package.editor_id,
                    decline_text(&declines)
                );
            }
            None
        }
    }
}

/// `Sit no-runtime, Wait no-runtime`: the leaves of a declined tree with their reasons.
pub(super) fn decline_text(declines: &[(String, LeafDecline)]) -> String {
    declines.iter().map(|(leaf, decline)| format!("{leaf} {}", decline.reason())).collect::<Vec<_>>().join(", ")
}

/// Whether choosing this tree's leaf needs the actor: some leaf carries conditions of its own, which
/// [`leaf_conditions`] can only answer against an entity. Spawn defers such a package to the first
/// tick rather than skip those leaves actor-less and stamp the result as running (INC7-1).
pub(super) fn needs_an_actor(template: &PackRecord) -> bool {
    template.procedures.iter().any(|leaf| !leaf.conditions.is_empty())
}

/// AIP-TREE-001: the leaf's own conditions, fail-closed.
fn leaf_conditions(leaf: &PackProcedure, actor: Option<EntityId>, world: &World) -> Result<(), LeafDecline> {
    if leaf.conditions.is_empty() {
        return Ok(());
    }
    if !package_conditions_fully_modeled(&leaf.conditions, world) {
        return Err(LeafDecline::UnansweredCondition);
    }
    let Some(actor) = actor else {
        return Err(LeafDecline::UnansweredCondition);
    };
    if package_conditions_pass(&leaf.conditions, world, &ConditionContext::for_subject(actor)) {
        Ok(())
    } else {
        Err(LeafDecline::ConditionsNotMet)
    }
}

/// The first `Location` input of a leaf.
fn location_input(inputs: &[&byroredux_plugin::esm::records::PackDataInput]) -> Option<PackLocation> {
    inputs.iter().find_map(|input| match input.value {
        PackDataValue::Location(location) => Some(location),
        _ => None,
    })
}

/// The first `Target` input of a leaf.
fn target_input(
    inputs: &[&byroredux_plugin::esm::records::PackDataInput],
) -> Option<byroredux_plugin::esm::records::PackDataTarget> {
    inputs.iter().find_map(|input| match input.value {
        PackDataValue::Target(target) => Some(target),
        _ => None,
    })
}

fn radius_of(location: PackLocation) -> Option<f32> {
    Some(location.radius as f32).filter(|radius| *radius > 0.0)
}

fn reference_of(location: PackLocation) -> Option<u32> {
    match location.target {
        PackLocationTarget::NearReference(form_id) => Some(form_id),
        _ => None,
    }
}

/// A target input's reference, when it names one outright (an alias, a keyword link or a self target is resolved
/// at run time, not here).
fn target_reference(target: byroredux_plugin::esm::records::PackDataTarget) -> Option<u32> {
    match target.target {
        PackDataTargetKind::SpecificReference(form_id) => Some(form_id),
        _ => None,
    }
}

fn target_distance(target: byroredux_plugin::esm::records::PackDataTarget) -> Option<f32> {
    Some(target.count_or_distance as f32).filter(|distance| *distance > 0.0)
}

/// Where a Sleep or Eat leaf looks for what it acts on. The leaf names no place of its own: its inputs are an
/// `ObjectList` (the beds or chairs a Find leaf put there) or a `TargetSelector` (the kind of food or bed a Find
/// leaf looks for), and the Find leaf is the one that takes a Location to search (CK, *Package Templates*,
/// "Package Data": the object list "is used by the find procedure to remember any chairs that were found", and a
/// sit procedure uses it "as the piece of furniture to sit in"). So the leaf searches where the first Find leaf
/// sharing one of those inputs does: the whole cell for the vanilla `Sleep` template's `In Cell` location, not
/// the default radius around the actor.
fn found_by_location(leaf: &PackProcedure, package: &PackRecord, template: &PackRecord) -> Option<PackLocation> {
    let finds = |index: u8| {
        package
            .data_inputs
            .iter()
            .chain(&template.data_inputs)
            .find(|input| input.index == index)
            .is_some_and(|input| matches!(input.value_type.as_str(), "ObjectList" | "TargetSelector"))
    };
    let shared: Vec<u8> = leaf.data_input_indexes.iter().copied().filter(|&index| index != u8::MAX && finds(index)).collect();
    template
        .procedures
        .iter()
        .filter(|find| find.procedure_type == "Find" && find.data_input_indexes.iter().any(|index| shared.contains(index)))
        .find_map(|find| {
            location_input(&procedure_inputs(find, package)).or_else(|| location_input(&procedure_inputs(find, template)))
        })
}

/// The sixth Sandbox procedure input controls chair use. Vanilla templates name
/// it AllowSitting or AllowFurniture. Resolve its sparse index before dropping
/// missing inputs, and use the template value when the instance omits it.
fn sandbox_allows_sitting(leaf: &PackProcedure, package: &PackRecord, template: &PackRecord) -> bool {
    let Some(&index) = leaf.data_input_indexes.get(5).filter(|&&index| index != u8::MAX) else { return true };
    package.data_inputs.iter().chain(&template.data_inputs)
        .find(|input| input.index == index)
        .is_none_or(|input| input.value != PackDataValue::Bool(false))
}

/// What one leaf installs.
fn leaf_behavior(
    leaf: &PackProcedure,
    package: &PackRecord,
    template: &PackRecord,
    actor_form_id: u32,
    whole_tree: bool,
    world: &World,
) -> Result<AmbientBehavior, LeafDecline> {
    let inputs = procedure_inputs(leaf, package);
    let location = location_input(&inputs);
    match leaf.procedure_type.as_str() {
        // PACKAL §4: a search radius from the Location input.
        "Sandbox" => Ok(AmbientBehavior::Sandbox {
            search_radius: location.and_then(radius_of),
            allow_sitting: sandbox_allows_sitting(leaf, package, template),
            // #7262 — Near Editor Location centres on the editor placement, as the flat Sandbox's does.
            location: location_anchor(location),
        }),
        // PACKAL §5: the radius is the only resolved Float, never wrapped in a Location.
        "Patrol" => Ok(AmbientBehavior::Patrol {
            patrol_radius: inputs
                .iter()
                .find_map(|input| match input.value {
                    PackDataValue::Float(radius) => Some(radius),
                    _ => None,
                })
                .filter(|radius| *radius > 0.0),
            actor_form_id,
        }),
        // AIP-TREE-002: a destination that is a reference, the actor's own place, or its link under the
        // location's keyword (the flat Travel's cases). The link is resolved each tick against the actor's own
        // XLKR edge, so it needs no reference at install; a quest alias has none and is declined.
        "Travel" => {
            let location = location.ok_or(LeafDecline::UnresolvedInput)?;
            match location.target {
                PackLocationTarget::NearReference(form_id) => Ok(AmbientBehavior::Travel {
                    radius: radius_of(location),
                    target_form_id: Some(form_id),
                    actor_form_id,
                    location: EatSleepLocation::NearReference(form_id),
                }),
                PackLocationTarget::Other(_) if matches!(location.location_type, 2 | 3) => Ok(AmbientBehavior::Travel {
                    radius: radius_of(location),
                    target_form_id: None,
                    actor_form_id,
                    // Type 3 is Near Editor Location (#7225), type 2 Near Current Location.
                    location: location_anchor(Some(location)),
                }),
                PackLocationTarget::LinkedReference(_) => Ok(AmbientBehavior::Travel {
                    radius: radius_of(location),
                    target_form_id: None,
                    actor_form_id,
                    location: location_anchor(Some(location)),
                }),
                _ => Err(LeafDecline::UnresolvedInput),
            }
        }
        // AIP-TREE-003: the location from the leaf's Location input, or where the Find leaf it takes its bed or
        // food from searches ([`found_by_location`]).
        "Sleep" => {
            let location = location.or_else(|| found_by_location(leaf, package, template));
            Ok(AmbientBehavior::Sleep {
                radius: location.and_then(radius_of),
                location: location_anchor(location),
                actor_form_id,
            })
        }
        "Eat" => {
            let location = location.or_else(|| found_by_location(leaf, package, template));
            Ok(AmbientBehavior::Eat {
                radius: location.and_then(radius_of),
                location: location_anchor(location),
                actor_form_id,
            })
        }
        // AIP-TREE-005: the #5376 rule - every condition of the package and the leaf modelled - and a target
        // that is the player or absent (a force-greet that addresses another reference speaks to it, not to
        // the player).
        "ForceGreet" => {
            let addresses_player = target_input(&inputs).is_none_or(|target| {
                matches!(target.target, PackDataTargetKind::SpecificReference(byroredux_scripting::PLAYER_REFERENCE))
            });
            if !addresses_player
                || !package_conditions_fully_modeled(&package.conditions, world)
                || !package_conditions_fully_modeled(&template.conditions, world)
                || !package_conditions_fully_modeled(&leaf.conditions, world)
            {
                return Err(LeafDecline::UnresolvedInput);
            }
            match package.force_greet(template) {
                ForceGreetLine::Topic(topic) => Ok(AmbientBehavior::Dialogue { topic: Some(topic), trigger: None }),
                ForceGreetLine::GenericGreeting => Ok(AmbientBehavior::Dialogue { topic: None, trigger: None }),
                ForceGreetLine::NotAForceGreet => Err(LeafDecline::NoRuntime),
            }
        }
        // AIP-TREE-006 (SHOULD): the FO3/FNV counterparts' components.
        "Follow" => {
            let target = target_input(&inputs).ok_or(LeafDecline::UnresolvedInput)?;
            Ok(AmbientBehavior::Follow {
                target_form_id: Some(target_reference(target).ok_or(LeafDecline::UnresolvedInput)?),
                follow_distance: target_distance(target),
            })
        }
        "Escort" => {
            let target = target_input(&inputs).ok_or(LeafDecline::UnresolvedInput)?;
            Ok(AmbientBehavior::Escort {
                target_form_id: Some(target_reference(target).ok_or(LeafDecline::UnresolvedInput)?),
                destination_form_id: location.and_then(reference_of),
                destination_radius: location.and_then(radius_of),
                location: location_anchor(location),
                collect_distance: target_distance(target),
                actor_form_id,
            })
        }
        "Guard" => {
            let location = location.ok_or(LeafDecline::UnresolvedInput)?;
            Ok(AmbientBehavior::Guard {
                anchor_form_id: reference_of(location),
                radius: radius_of(location),
                actor_form_id,
                // #7254 — Near Editor Location anchors on the editor placement, as the flat Guard's does.
                location: location_anchor(Some(location)),
            })
        }
        // Flee takes the actor over like the flat FleeNotCombat: only from conditions decided on modelled
        // terms (#6468).
        "Flee" => {
            if !package_conditions_fully_modeled(&package.conditions, world) {
                return Err(LeafDecline::UnansweredCondition);
            }
            let target = target_input(&inputs).ok_or(LeafDecline::UnresolvedInput)?;
            Ok(AmbientBehavior::Flee {
                threat_form_id: Some(target_reference(target).ok_or(LeafDecline::UnresolvedInput)?),
                min_distance: target_distance(target),
                refuge_form_id: location.and_then(reference_of),
            })
        }
        // PACKAL §5: every vanilla Wander is nested inside another template as a narrow fallback; it is the
        // package's behaviour only when it is the whole tree.
        "Wander" if whole_tree => Ok(AmbientBehavior::Wander {
            wander_radius: location.and_then(radius_of),
            actor_form_id,
            location: location_anchor(location),
        }),
        "Wander" => Err(LeafDecline::NotRootLeaf),
        // AIP-TREE-004: sit on the furniture the leaf's Target names. The Eat runtime is the seat runtime: it
        // walks to the reference and takes its sit marker (the Travel-to-furniture rule, applied to a leaf whose
        // only job is the seat), so no second walk-then-seat system exists. The target is a placed reference, or
        // the actor's own link under a keyword, which the runtime resolves each tick like a Near Linked Reference
        // location (the link may not be resident at install); an alias, an object type or the actor itself has no
        // reference to walk to, so the leaf is declined for that. Vanilla Sit targets author a distance of 0 on
        // every game; an authored one bounds the seat search.
        "Sit" | "UseIdleMarker" => {
            let target = target_input(&inputs).ok_or(LeafDecline::UnresolvedInput)?;
            let location = match target.target {
                PackDataTargetKind::SpecificReference(form_id) => EatSleepLocation::NearReference(form_id),
                PackDataTargetKind::LinkedReference(keyword) => EatSleepLocation::NearLinkedReference(keyword),
                _ => return Err(LeafDecline::UnresolvedInput),
            };
            Ok(AmbientBehavior::Sit { radius: target_distance(target), location, actor_form_id })
        }
        // #8197 — UseMagic also falls through here until a runtime can resolve the
        // spell independently of the recipient and execute the cast (AIP-CAST-003).
        _ => Err(LeafDecline::NoRuntime),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use byroredux_plugin::esm::records::condition::{ComparisonOp, Condition, ConditionValue};
    use byroredux_plugin::esm::records::{PackDataInput, PackDataTarget};

    fn leaf(name: &str, inputs: &[u8], conditions: Vec<Condition>) -> PackProcedure {
        PackProcedure {
            procedure_type: name.to_owned(),
            data_input_indexes: inputs.to_vec(),
            conditions,
            ..Default::default()
        }
    }

    /// The leaf as a step the tree's sequence finishes before going on ([`PackProcedure::lead_in`]).
    fn lead_in(mut leaf: PackProcedure) -> PackProcedure {
        leaf.lead_in = true;
        leaf
    }

    fn names(leaves: &[&PackProcedure]) -> Vec<String> {
        leaves.iter().map(|leaf| format!("{}{}", leaf.procedure_type, if leaf.lead_in { "+" } else { "" })).collect()
    }

    fn location(index: u8, location_type: u32, target: PackLocationTarget, radius: i32) -> PackDataInput {
        PackDataInput {
            index,
            value_type: "Location".into(),
            value: PackDataValue::Location(PackLocation { location_type, target, radius }),
        }
    }

    fn target(index: u8, kind: PackDataTargetKind, distance: i32) -> PackDataInput {
        PackDataInput {
            index,
            value_type: "Target".into(),
            value: PackDataValue::Target(PackDataTarget { target_type: 0, target: kind, count_or_distance: distance }),
        }
    }

    /// A template of `leaves` and an instance carrying `inputs`.
    fn tree(leaves: Vec<PackProcedure>, inputs: Vec<PackDataInput>) -> (PackRecord, PackRecord) {
        let template = PackRecord { form_id: 0x10, procedures: leaves, ..Default::default() };
        let package = PackRecord {
            form_id: 0x11,
            package_template_form_id: Some(0x10),
            data_inputs: inputs,
            ..Default::default()
        };
        (package, template)
    }

    fn decide(package: &PackRecord, template: &PackRecord, actor: Option<EntityId>, world: &World) -> Result<AmbientBehavior, Vec<(String, LeafDecline)>> {
        tree_decision(package, template, 0xAA, actor, world)
    }

    fn world() -> World {
        let mut world = World::new();
        byroredux_scripting::register(&mut world);
        world.insert_resource(byroredux_scripting::ScriptGame(byroredux_plugin::esm::reader::GameKind::Skyrim));
        world
    }

    fn near_ref(form_id: u32) -> PackLocationTarget {
        PackLocationTarget::NearReference(form_id)
    }

    #[test]
    fn sandbox_chair_permission_uses_the_sparse_slot_and_template_default() {
        let mut world = world();
        world.register::<SandboxBehavior>();
        let actor = world.spawn();
        let seat = |allow| PackDataInput { index: 42, value_type: "Bool".into(), value: PackDataValue::Bool(allow) };
        let (mut package, mut template) = tree(vec![leaf("Sandbox", &[0, 255, 255, 255, 255, 42], vec![])], vec![]);
        template.data_inputs.push(seat(false));
        // #7736 — `pack.ambient` says so, not `installs`.
        byroredux_scripting::install_package_records(&mut world, [template.clone(), package.clone()]);
        let answer = |package: &PackRecord, world: &World| {
            install_result(world, package, &world.resource::<PackageRegistry>(), 0xAA, None)
        };
        assert_eq!(answer(&package, &world), "declines: tree leaves: Sandbox no-runtime (sitting not allowed)");
        decide(&package, &template, None, &world).unwrap().insert_at_spawn(&mut world, actor);
        assert!(!world.has::<SandboxBehavior>(actor));
        package.data_inputs.push(seat(true));
        assert_eq!(answer(&package, &world), "installs");
        decide(&package, &template, None, &world).unwrap().insert_at_spawn(&mut world, actor);
        assert!(world.has::<SandboxBehavior>(actor));
    }

    /// AIP-TREE-002 -- a Travel leaf installs `TravelBehavior`: a reference destination names it, the actor's own
    /// place (types 2, 3) leaves it open, and a destination the install cannot name declines the leaf.
    #[test]
    fn a_travel_leaf_resolves_its_destination() {
        let world = world();
        let (package, template) = tree(vec![leaf("Travel", &[0], vec![])], vec![location(0, 0, near_ref(0x1234), 300)]);
        assert_eq!(
            decide(&package, &template, None, &world),
            Ok(AmbientBehavior::Travel { radius: Some(300.0), target_form_id: Some(0x1234), actor_form_id: 0xAA, location: EatSleepLocation::NearReference(0x1234) })
        );
        let (package, template) = tree(vec![leaf("Travel", &[0], vec![])], vec![location(0, 3, PackLocationTarget::Other(0), 0)]);
        assert_eq!(
            decide(&package, &template, None, &world),
            Ok(AmbientBehavior::Travel { radius: None, target_form_id: None, actor_form_id: 0xAA, location: EatSleepLocation::NearEditorLocation }),
            "#7225: type 3 is Near Editor Location"
        );
        let (package, template) = tree(vec![leaf("Travel", &[0], vec![])], vec![location(0, 6, PackLocationTarget::LinkedReference(0x5D5FF), 1024)]);
        assert_eq!(
            decide(&package, &template, None, &world),
            Ok(AmbientBehavior::Travel {
                radius: Some(1024.0),
                target_form_id: None,
                actor_form_id: 0xAA,
                location: EatSleepLocation::NearLinkedReference(0x5D5FF)
            }),
            "type 6: the actor's link under the location's keyword, resolved at run time"
        );
        for (location_type, target) in [(1, PackLocationTarget::InCell(0x40)), (12, PackLocationTarget::Other(0))] {
            let (package, template) = tree(vec![leaf("Travel", &[0], vec![])], vec![location(0, location_type, target, 0)]);
            assert_eq!(
                decide(&package, &template, None, &world),
                Err(vec![("Travel".to_owned(), LeafDecline::UnresolvedInput)]),
                "location type {location_type}"
            );
        }
        let (package, template) = tree(vec![leaf("Travel", &[], vec![])], vec![]);
        assert!(decide(&package, &template, None, &world).is_err(), "no Location input");
    }

    /// PACKAL's verified pair keeps its precedence: the shared `Travel -> Sandbox` template sandboxes, and a
    /// Patrol outranks the rest; without either, the leaves are walked in tree order.
    #[test]
    fn sandbox_and_patrol_keep_their_precedence_and_the_rest_run_in_tree_order() {
        let world = world();
        let inputs = vec![location(0, 0, near_ref(0x1234), 256)];
        let (package, template) = tree(vec![leaf("Travel", &[0], vec![]), leaf("Sandbox", &[0], vec![])], inputs.clone());
        assert_eq!(decide(&package, &template, None, &world), Ok(AmbientBehavior::Sandbox { search_radius: Some(256.0), allow_sitting: true, location: EatSleepLocation::NearReference(0x1234) }));
        let (package, template) = tree(vec![leaf("Travel", &[0], vec![]), leaf("Sleep", &[0], vec![])], inputs.clone());
        assert!(matches!(decide(&package, &template, None, &world), Ok(AmbientBehavior::Travel { .. })), "tree order");
        let (package, template) = tree(vec![leaf("Sleep", &[0], vec![]), leaf("Travel", &[0], vec![])], inputs);
        assert!(matches!(decide(&package, &template, None, &world), Ok(AmbientBehavior::Sleep { .. })), "tree order");
    }

    /// AIP-TREE-001 -- the leaves that close their sequences are tried before the lead-ins, and each group keeps
    /// the Sandbox, Patrol, rest order inside it.
    #[test]
    fn closing_leaves_are_tried_before_lead_ins() {
        let leaves = vec![
            lead_in(leaf("Travel", &[], vec![])),
            lead_in(leaf("Sandbox", &[], vec![])),
            leaf("Sleep", &[], vec![]),
            leaf("Patrol", &[], vec![]),
            leaf("Sandbox", &[], vec![]),
            lead_in(leaf("Find", &[], vec![])),
            leaf("Eat", &[], vec![]),
        ];
        assert_eq!(
            names(&leaf_order(&leaves)),
            ["Sandbox", "Patrol", "Sleep", "Eat", "Sandbox+", "Travel+", "Find+"],
        );
        // A tree with no authored structure has no lead-ins: the order the engine used before it read them.
        let flat = vec![leaf("Travel", &[], vec![]), leaf("Patrol", &[], vec![]), leaf("Sandbox", &[], vec![])];
        assert_eq!(names(&leaf_order(&flat)), ["Sandbox", "Patrol", "Travel"]);
    }

    /// The `Sleep` template (Fallout 4 `0x2F75`, Skyrim `0x19717`, Starfield `Sleep`): `Travel, LockDoors,
    /// Simultaneous[Find, Sandbox], Sleep`. Its Sandbox leaf only fills the time the Find takes, so the actor
    /// sleeps; where the Sleep leaf's own conditions fail the Sandbox is what is left.
    #[test]
    fn a_sleep_template_sleeps_and_sandboxes_only_when_the_sleep_leaf_declines() {
        let mut world = world();
        let actor = world.spawn();
        let dead = |expected: f32| Condition {
            function_index: 46, // GetDead
            comparator: ComparisonOp::Eq,
            comparand: ConditionValue::Literal(expected),
            ..Default::default()
        };
        let inputs = vec![location(0, 0, near_ref(0x1234), 256)];
        let template = |sleep_conditions: Vec<Condition>| {
            vec![
                lead_in(leaf("Travel", &[0], vec![])),
                lead_in(leaf("LockDoors", &[0], vec![])),
                lead_in(leaf("Find", &[0], vec![])),
                lead_in(leaf("Sandbox", &[0], vec![])),
                leaf("Sleep", &[0], sleep_conditions),
            ]
        };
        let (package, tree_template) = tree(template(vec![]), inputs.clone());
        assert_eq!(
            decide(&package, &tree_template, None, &world),
            Ok(AmbientBehavior::Sleep { radius: Some(256.0), location: EatSleepLocation::NearReference(0x1234), actor_form_id: 0xAA }),
        );
        let (package, tree_template) = tree(template(vec![dead(1.0)]), inputs);
        assert_eq!(
            decide(&package, &tree_template, Some(actor), &world),
            Ok(AmbientBehavior::Sandbox { search_radius: Some(256.0), allow_sitting: true, location: EatSleepLocation::NearReference(0x1234) }),
            "the Sleep leaf's own condition fails: the lead-in Sandbox is the fallback",
        );
    }

    /// The Sleep leaf takes a bed from an ObjectList and names no place, so it searches where the Find leaf that
    /// fills the list does: Fallout 4's `Sleep` template with a cell-wide `In Cell` location (`CabotHouse01`'s
    /// sleepers) otherwise searched the default radius around wherever the actor stood.
    #[test]
    fn a_sleep_leaf_searches_where_the_find_leaf_that_fills_its_list_does() {
        let world = world();
        let typed = |index: u8, value_type: &str| PackDataInput {
            index,
            value_type: value_type.into(),
            value: PackDataValue::Raw { sub_type: *b"CNAM", data: vec![0; 4] },
        };
        let in_cell = location(0, 1, PackLocationTarget::InCell(0x3A317), 0);
        let inputs = vec![in_cell.clone(), typed(3, "TargetSelector"), typed(15, "ObjectList")];
        let template = |find_list: u8| {
            vec![
                lead_in(leaf("Travel", &[0], vec![])),
                lead_in(leaf("Find", &[0, 3, find_list], vec![])),
                lead_in(leaf("Sandbox", &[0], vec![])),
                leaf("Sleep", &[15], vec![]),
            ]
        };
        let (package, tree_template) = tree(template(15), inputs.clone());
        assert_eq!(
            decide(&package, &tree_template, None, &world),
            Ok(AmbientBehavior::Sleep { radius: None, location: EatSleepLocation::InCell(0x3A317), actor_form_id: 0xAA }),
        );
        // A Find that fills another list leaves the Sleep leaf without a place.
        let (package, tree_template) = tree(template(16), inputs.clone());
        assert_eq!(
            decide(&package, &tree_template, None, &world),
            Ok(AmbientBehavior::Sleep { radius: None, location: EatSleepLocation::NearCurrentLocation, actor_form_id: 0xAA }),
        );
        // A Location input of the leaf's own wins over the Find's.
        let own = vec![
            in_cell,
            location(1, 0, near_ref(0x77), 128),
            typed(3, "TargetSelector"),
            typed(15, "ObjectList"),
        ];
        let (package, mut tree_template) = tree(template(15), own);
        tree_template.procedures[3].data_input_indexes = vec![1, 15];
        assert_eq!(
            decide(&package, &tree_template, None, &world),
            Ok(AmbientBehavior::Sleep { radius: Some(128.0), location: EatSleepLocation::NearReference(0x77), actor_form_id: 0xAA }),
        );
    }

    /// The Skyrim `Eat` template ends in `Simultaneous[Eat, Sit]` after a Sandbox it sandboxes through while it
    /// looks for the table: the Eat leaf is the behaviour. A `Sequence` that ends in the Sandbox keeps it.
    #[test]
    fn an_eat_template_eats_and_a_travel_template_that_ends_in_sandbox_still_sandboxes() {
        let world = world();
        let inputs = vec![location(0, 0, near_ref(0x1234), 256)];
        let eat = vec![
            lead_in(leaf("Travel", &[0], vec![])),
            lead_in(leaf("UnlockDoors", &[0], vec![])),
            lead_in(leaf("Find", &[0], vec![])),
            lead_in(leaf("Sandbox", &[0], vec![])),
            lead_in(leaf("Sit", &[], vec![])),
            leaf("Eat", &[0], vec![]),
            leaf("Sit", &[], vec![]),
        ];
        let (package, template) = tree(eat, inputs.clone());
        assert!(matches!(decide(&package, &template, None, &world), Ok(AmbientBehavior::Eat { .. })));
        let sandboxer = vec![
            lead_in(leaf("Travel", &[0], vec![])),
            lead_in(leaf("UnlockDoors", &[0], vec![])),
            leaf("Sandbox", &[0], vec![]),
        ];
        let (package, template) = tree(sandboxer, inputs);
        assert!(matches!(decide(&package, &template, None, &world), Ok(AmbientBehavior::Sandbox { .. })));
    }

    /// AIP-TREE-001 -- a leaf's own conditions decide it, and an unanswerable condition skips the leaf.
    #[test]
    fn a_leaf_runs_only_when_its_own_conditions_pass() {
        let mut world = world();
        let actor = world.spawn();
        let dead = |expected: f32| Condition {
            function_index: 46, // GetDead
            comparator: ComparisonOp::Eq,
            comparand: ConditionValue::Literal(expected),
            ..Default::default()
        };
        let uncatalogued = Condition {
            function_index: 79, // GetQuestVariable: not modelled on Skyrim
            comparator: ComparisonOp::Eq,
            comparand: ConditionValue::Literal(0.0),
            ..Default::default()
        };
        let inputs = vec![location(0, 0, near_ref(0x1234), 0)];
        let leaves = |first: Vec<Condition>| vec![leaf("Travel", &[0], first), leaf("Sleep", &[0], vec![])];

        let (package, template) = tree(leaves(vec![dead(0.0)]), inputs.clone());
        assert!(matches!(decide(&package, &template, Some(actor), &world), Ok(AmbientBehavior::Travel { .. })), "alive: GetDead == 0");
        let (package, template) = tree(leaves(vec![dead(1.0)]), inputs.clone());
        assert!(matches!(decide(&package, &template, Some(actor), &world), Ok(AmbientBehavior::Sleep { .. })), "GetDead == 1 fails");
        assert!(matches!(decide(&package, &template, None, &world), Ok(AmbientBehavior::Sleep { .. })), "no actor to answer it");
        let (package, template) = tree(leaves(vec![uncatalogued]), inputs);
        assert!(matches!(decide(&package, &template, Some(actor), &world), Ok(AmbientBehavior::Sleep { .. })), "unmodelled: skipped, not passed");
    }

    /// AIP-TREE-003 / -006 -- Sleep and Eat read their Location input; Wander installs only as the whole tree;
    /// Follow and Guard read their Target and Location inputs.
    #[test]
    fn sleep_eat_wander_follow_and_guard_read_their_inputs() {
        let world = world();
        let loc = vec![location(0, 0, near_ref(0x77), 128)];
        let (package, template) = tree(vec![leaf("Sleep", &[0], vec![])], loc.clone());
        assert_eq!(
            decide(&package, &template, None, &world),
            Ok(AmbientBehavior::Sleep { radius: Some(128.0), location: EatSleepLocation::NearReference(0x77), actor_form_id: 0xAA })
        );
        let (package, template) = tree(vec![leaf("Eat", &[0], vec![])], vec![location(0, 6, PackLocationTarget::LinkedReference(0), 0)]);
        assert_eq!(
            decide(&package, &template, None, &world),
            Ok(AmbientBehavior::Eat { radius: None, location: EatSleepLocation::NearLinkedReference(0), actor_form_id: 0xAA })
        );
        let (package, template) = tree(vec![leaf("Sleep", &[0], vec![])], vec![location(0, 6, PackLocationTarget::LinkedReference(0x5D5E7), 96)]);
        assert_eq!(
            decide(&package, &template, None, &world),
            Ok(AmbientBehavior::Sleep { radius: Some(96.0), location: EatSleepLocation::NearLinkedReference(0x5D5E7), actor_form_id: 0xAA }),
            "Skyrim and later: the PLDT union is the link's keyword"
        );
        let (package, template) = tree(vec![leaf("Wander", &[0], vec![])], loc.clone());
        assert_eq!(
            decide(&package, &template, None, &world),
            Ok(AmbientBehavior::Wander { wander_radius: Some(128.0), actor_form_id: 0xAA, location: EatSleepLocation::NearReference(0x77) })
        );
        let (package, template) = tree(vec![leaf("Find", &[], vec![]), leaf("Wander", &[0], vec![])], loc.clone());
        assert_eq!(
            decide(&package, &template, None, &world),
            Err(vec![("Find".to_owned(), LeafDecline::NoRuntime), ("Wander".to_owned(), LeafDecline::NotRootLeaf)]),
            "a nested Wander is a fallback, not the package's behaviour"
        );
        let (package, template) = tree(vec![leaf("Follow", &[1], vec![])], vec![target(1, PackDataTargetKind::SpecificReference(0x55), 200)]);
        assert_eq!(
            decide(&package, &template, None, &world),
            Ok(AmbientBehavior::Follow { target_form_id: Some(0x55), follow_distance: Some(200.0) })
        );
        let (package, template) = tree(vec![leaf("Follow", &[1], vec![])], vec![target(1, PackDataTargetKind::ReferenceAlias(3), 0)]);
        assert_eq!(decide(&package, &template, None, &world), Err(vec![("Follow".to_owned(), LeafDecline::UnresolvedInput)]));
        let (package, template) = tree(vec![leaf("Guard", &[0], vec![])], loc);
        assert_eq!(
            decide(&package, &template, None, &world),
            Ok(AmbientBehavior::Guard { anchor_form_id: Some(0x77), radius: Some(128.0), actor_form_id: 0xAA, location: EatSleepLocation::NearReference(0x77) })
        );
    }

    /// AIP-TREE-004 -- a Sit leaf seats the actor on the furniture its Target names, through the Eat runtime: a
    /// placed reference, or the actor's link under a keyword. A target with no reference to walk to (an alias, an
    /// object type, the actor) or an absent one declines the leaf as unresolved input, not as missing runtime, and
    /// the `Wait` after it is never reached.
    #[test]
    fn a_sit_leaf_seats_the_actor_on_its_target_furniture() {
        let world = world();
        let sit_wait = || vec![leaf("Sit", &[0], vec![]), leaf("Wait", &[1], vec![])];
        let (package, template) = tree(sit_wait(), vec![target(0, PackDataTargetKind::SpecificReference(0x4321), 0)]);
        assert_eq!(
            decide(&package, &template, None, &world),
            Ok(AmbientBehavior::Sit { radius: None, location: EatSleepLocation::NearReference(0x4321), actor_form_id: 0xAA })
        );
        let (package, template) = tree(sit_wait(), vec![target(0, PackDataTargetKind::SpecificReference(0x4321), 96)]);
        assert_eq!(
            decide(&package, &template, None, &world),
            Ok(AmbientBehavior::Sit { radius: Some(96.0), location: EatSleepLocation::NearReference(0x4321), actor_form_id: 0xAA }),
            "an authored distance bounds the seat search"
        );
        let (package, template) = tree(sit_wait(), vec![target(0, PackDataTargetKind::LinkedReference(0x66510), 0)]);
        assert_eq!(
            decide(&package, &template, None, &world),
            Ok(AmbientBehavior::Sit { radius: None, location: EatSleepLocation::NearLinkedReference(0x66510), actor_form_id: 0xAA }),
            "the Encounter Manager's sleep link: resolved against the actor's own XLKR edge each tick"
        );
        for kind in [
            PackDataTargetKind::ReferenceAlias(2),
            PackDataTargetKind::ObjectType(4),
            PackDataTargetKind::SelfTarget,
        ] {
            let (package, template) = tree(sit_wait(), vec![target(0, kind, 0)]);
            assert_eq!(
                decide(&package, &template, None, &world),
                Err(vec![("Sit".to_owned(), LeafDecline::UnresolvedInput), ("Wait".to_owned(), LeafDecline::NoRuntime)]),
                "{kind:?}"
            );
        }
        let (package, template) = tree(sit_wait(), vec![]);
        assert_eq!(decide(&package, &template, None, &world).unwrap_err()[0], ("Sit".to_owned(), LeafDecline::UnresolvedInput), "no Target input");
    }

    /// #8199 — the target can load late, then be occupied. Neither case
    /// lets the actor sit on a closer chair until a general Eat takes over.
    #[test]
    fn directed_seats_wait_for_their_piece_while_an_eat_location_allows_other_chairs() {
        use crate::components::SandboxSitClip;
        use byroredux_core::ecs::components::{
            FormIdComponent, Furniture, FurnitureMarker, FurnitureMarkerKind, GlobalTransform, Transform,
        };
        use byroredux_core::form_id::{FormIdPair, FormIdPool, LocalFormId, PluginId};
        use byroredux_core::math::Vec3;

        for (name, kind) in [
            ("Sit", PackDataTargetKind::SpecificReference(0xABC)),
            ("Sit", PackDataTargetKind::LinkedReference(7)),
            ("UseIdleMarker", PackDataTargetKind::SpecificReference(0xABC)),
        ] {
            let mut world = world();
            world.register::<EatSleepState>();
            world.register::<Seated>();
            world.register::<AnimationPlayer>();
            world.insert_resource(SandboxSitClip(Some((7, 0.5))));
            world.insert_resource(SeatReservations::default());
            let mut pool = FormIdPool::default();
            let actor = world.spawn();
            let chair = world.spawn();
            let other = world.spawn();
            for (entity, form, x) in [(actor, 0xAA, 0.0), (chair, 0xABC, 20.0), (other, 0xDEF, 10.0)] {
                let fid = pool.intern(FormIdPair { plugin: PluginId::from_filename("Skyrim.esm"), local: LocalFormId(form) });
                world.insert(entity, FormIdComponent(fid));
                world.insert(entity, GlobalTransform { translation: Vec3::X * x, ..Default::default() });
            }
            world.insert_resource(pool);
            world.insert(actor, Transform::default());
            world.insert(actor, byroredux_scripting::SceneAliasCandidate {
                reference_form_id: 0xAA, linked_refs: vec![(0, 0xDEF), (7, 0xABC)], ..Default::default()
            });
            let seat = || Furniture {
                markers: vec![FurnitureMarker {
                    local_offset: [0.0; 3], heading_z_radians: None, animation_type: 1, kind: FurnitureMarkerKind::Sit,
                }],
            };
            world.insert(other, seat());
            let (package, template) = tree(vec![leaf(name, &[0], vec![])], vec![target(0, kind, 0)]);
            let behavior = decide(&package, &template, None, &world).unwrap();
            behavior.insert_at_spawn(&mut world, actor);
            let mut tick = crate::systems::make_eat_sleep_system();
            tick(&world, 0.1);
            assert!(!world.has::<Seated>(actor), "target has no markers yet");

            world.insert(chair, seat());
            let occupant = world.spawn();
            world.resource_mut::<SeatReservations>().0.insert((chair, 0), occupant);
            tick(&world, 2.1);
            assert!(!world.has::<Seated>(actor), "target occupied");
            world.resource_mut::<SeatReservations>().0.remove(&(chair, 0));
            tick(&world, 2.1);
            assert_eq!(world.get::<Seated>(actor).unwrap().furniture, chair);
            assert_eq!(world.resource::<SeatReservations>().0.get(&(chair, 0)), Some(&actor));

            clear_ambient_behavior(&world, actor);
            let (eat, template) = tree(vec![leaf("Eat", &[0], vec![])], vec![location(0, 0, near_ref(0xABC), 0)]);
            decide(&eat, &template, None, &world).unwrap().insert_at_runtime(&world, actor);
            world.insert(actor, GlobalTransform::default());
            tick(&world, 0.1);
            assert_eq!(world.get::<Seated>(actor).unwrap().furniture, other);
        }
    }

    /// AIP-TREE-005 -- a ForceGreet leaf installs the Dialogue behaviour only when every condition is modelled
    /// and the target is the player; AIP-TREE-007 -- any other leaf is declined by name.
    #[test]
    fn force_greet_needs_modelled_conditions_and_the_player_and_other_leaves_are_named() {
        let world = world();
        let (package, template) = tree(vec![leaf("ForceGreet", &[], vec![])], vec![]);
        assert_eq!(decide(&package, &template, None, &world), Ok(AmbientBehavior::Dialogue { topic: None, trigger: None }));
        let (package, template) = tree(
            vec![leaf("ForceGreet", &[2], vec![])],
            vec![target(2, PackDataTargetKind::SpecificReference(0x99), 0)],
        );
        assert_eq!(
            decide(&package, &template, None, &world),
            Err(vec![("ForceGreet".to_owned(), LeafDecline::UnresolvedInput)]),
            "it greets another reference, not the player"
        );
        let uncatalogued = Condition {
            function_index: 79,
            comparator: ComparisonOp::Eq,
            comparand: ConditionValue::Literal(0.0),
            ..Default::default()
        };
        let (mut package, template) = tree(vec![leaf("ForceGreet", &[], vec![])], vec![]);
        package.conditions = vec![uncatalogued];
        assert!(decide(&package, &template, None, &world).is_err(), "a fail-open pass must not arm a takeover");

        let (package, template) = tree(vec![leaf("Wait", &[], vec![])], vec![]);
        let declined = decide(&package, &template, None, &world).unwrap_err();
        assert_eq!(decline_text(&declined), "Wait no-runtime");
    }

    #[test]
    fn use_idle_marker_targets_the_named_reference() {
        let (package, template) = tree(
            vec![leaf("UseIdleMarker", &[0], vec![])],
            vec![target(0, PackDataTargetKind::SpecificReference(0x1234), 0)],
        );
        assert!(matches!(
            decide(&package, &template, None, &world()),
            Ok(AmbientBehavior::Sit { location: EatSleepLocation::NearReference(0x1234), .. })
        ));
    }

    /// #8197 — even a resolvable recipient gives UseMagic neither a spell nor a runtime.
    #[test]
    fn use_magic_alone_reports_no_runtime() {
        let mut world = world();
        let (package, template) = tree(
            vec![leaf("UseMagic", &[0], vec![])],
            vec![target(0, PackDataTargetKind::SpecificReference(0x4321), 0)],
        );
        byroredux_scripting::install_package_records(&mut world, [template, package.clone()]);
        assert_eq!(
            install_result(&world, &package, &world.resource::<PackageRegistry>(), 0xAA, None),
            "declines: tree leaves: UseMagic no-runtime"
        );
    }

    #[test]
    fn use_magic_leaves_the_next_travel_leaf_runnable_in_both_tree_forms() {
        let world = world();
        let (mut package, template) = tree(
            vec![leaf("UseMagic", &[0], vec![]), leaf("Travel", &[1], vec![])],
            vec![
                target(0, PackDataTargetKind::SpecificReference(0x4321), 0),
                location(1, 0, near_ref(0x1234), 0),
            ],
        );
        let expected = Ok(AmbientBehavior::Travel {
            radius: None,
            target_form_id: Some(0x1234),
            actor_form_id: 0xAA,
            location: EatSleepLocation::NearReference(0x1234),
        });
        assert_eq!(decide(&package, &template, None, &world), expected);
        package.package_template_form_id = None;
        package.procedures = template.procedures;
        assert_eq!(decide(&package, &package, None, &world), expected);
    }
}
