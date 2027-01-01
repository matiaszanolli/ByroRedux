//! Ambient AI-package selection and behavior installation (M42.1–M42.9).
//!
//! Spawn still installs the first behavior immediately, but the actor also
//! retains its PKID candidate list in [`AmbientPackageRuntime`]. The runtime
//! system reuses the same selector at game-minute boundaries and on Papyrus
//! [`EvaluatePackageRequest`], replacing behavior state only when the winning
//! PACK FormID actually changes.

use super::package_flags;

mod tree;
use super::EsmIndex;
use crate::components::{AmbientPackageRuntime, GameTimeRes, NavPath, SeatReservations};
use byroredux_core::animation::AnimationPlayer;
use byroredux_core::ecs::components::{
    AmbushBehavior, Dead, FindActorClass, FindItemKind, FindPackageBehavior, FindProgress, FindTarget, EatBehavior, EatSleepLocation, EatSleepState, EscortBehavior, EscortState, Escorted,
    FollowBehavior,
    FleePackageBehavior, FollowState, GuardBehavior, GuardState, PatrolBehavior, PatrolState, SandboxBehavior, Seated,
    SleepBehavior, TravelBehavior, TravelState, Traveled, UseWeaponPackageBehavior,
    UseWeaponPackageStarted, WanderBehavior, WanderState,
};
use byroredux_core::ecs::storage::EntityId;
use byroredux_core::ecs::{Component, World};
use byroredux_plugin::esm::records::misc::pack::{
    PROCEDURE_AMBUSH, PROCEDURE_DIALOGUE, PROCEDURE_EAT, PROCEDURE_FLEE_NOT_COMBAT, PROCEDURE_SLEEP,
    PROCEDURE_USE_WEAPON,
};
use byroredux_plugin::esm::records::{
    PackDataValue, PackLocation, PackLocationTarget, PackObjectClass, PackRecord, PackTargetKind,
};
use byroredux_scripting::condition::ConditionContext;
use byroredux_scripting::package::ReleasePackageHold;
use byroredux_scripting::{
    AiCombatState, EvaluatePackageRequest, PackageRegistry, QuestAliasInjectedOverlays,
};

/// Whether an AI package's CTDA conditions permit it to be selected for this
/// actor (M42.2), evaluated through the M47.1 condition evaluator.
///
/// A condition function the evaluator cannot read keeps the established
/// fail-open policy: that one term counts as satisfied. The readable terms
/// still decide: a package whose list a readable term refutes is not selected
/// however many unreadable terms sit beside it (`evaluate_unless_refuted`). The
/// old rule passed the whole package for one unreadable term, which sent
/// Oblivion's Baurus to the Cloud Ruler Temple during the prison sequence
/// (`BaurusGuardMartinCloudRulerGreatHall`: `GetStage MQ05 >= 90` is false, an
/// uncatalogued function 230 sits beside it).
fn package_conditions_pass(
    conditions: &byroredux_plugin::esm::records::condition::ConditionList,
    world: &World,
    ctx: &ConditionContext,
) -> bool {
    byroredux_scripting::condition::evaluate_unless_refuted(conditions, world, ctx)
}

/// #5376 — whether a package's whole condition list could be evaluated
/// (no uncatalogued function anywhere). Distinct from
/// [`package_conditions_pass`]'s fail-open: that is the *selection*
/// answer ("may this package run?"), this is the *confidence* answer
/// ("was the selection decided on modeled terms?"). An intrusive
/// procedure — one that takes control of the actor toward the player —
/// must not install from a pass that fail-open manufactured: 56 of the
/// 60 FNV NPC bases whose first eligible package is a Dialogue package
/// pass only because a condition (fn 79 GetQuestVariable, 59
/// occurrences) is uncatalogued, so vanilla's quest-gated force-greets
/// fired on first contact regardless of quest state, and again after
/// every load and every combat.
fn package_conditions_fully_modeled(
    conditions: &byroredux_plugin::esm::records::condition::ConditionList,
    world: &World,
) -> bool {
    conditions
        .iter()
        .all(|condition| byroredux_scripting::condition::is_modeled(world, condition))
}

/// Whether a flat Dialogue package can install its ambient player-facing
/// conversation bridge. Keep this gate shared by package selection and
/// installation so a declined package cannot starve lower scheduled work.
fn dialogue_installs_ambient(package: &PackRecord, world: &World) -> bool {
    let targets_player = match package.target.map(|target| target.target) {
        None => true,
        Some(PackTargetKind::SpecificReference(byroredux_scripting::PLAYER_REFERENCE)) => true,
        Some(_) => false,
    };

    package_conditions_fully_modeled(&package.conditions, world)
        && targets_player
        && package.dialogue_type == 0
}

/// What a UseWeapon package installs, or `None` when it must not install:
///
/// - A package whose conditions could not all be evaluated (the same
///   fail-open hazard as Dialogue, #5376): its gates decide *when* the actor
///   opens fire, so a fail-open pass would have the Hoover Dam snipers
///   shooting the player on cell entry.
/// - A package with no specific weapon (`PTDT` type 1) or no specific
///   target reference (`PTD2` type 0): weapon classes are not decoded (the
///   object-type enum's numbering contradicts the vanilla data), and a
///   target-less package fires into the air.
fn use_weapon_behavior(package: &PackRecord, world: &World) -> Option<UseWeaponPackageBehavior> {
    use_weapon_decision(package, world).ok()
}

/// Why a UseWeapon package does not install (AIP-DX-002, AIP-UW-009).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum UseWeaponDecline {
    UnmodelledCondition,
    /// No `PKW3` fire data.
    NoFireData,
    /// No `PTDT` weapon, or a target kind that is neither a weapon base nor a weapon class.
    NoWeapon,
    /// A weapon class whose label is unsettled: 21 and 23 (the fopdoc names contradict the packages that author
    /// them) stay declined until sourced (AIP-UW-009). 22 (Melee) runs, by decision Q1.
    UnsourcedSemantics(u32),
    /// An object type outside the weapon classes.
    UnsupportedObjectType(u32),
    /// A `PTD2` that names no specific reference (an object type). A package with no `PTD2` at all fires
    /// along the actor's facing (AIP-UW-007) and installs.
    NoTarget,
}

impl UseWeaponDecline {
    fn reason(self) -> String {
        match self {
            Self::UnmodelledCondition => "unmodelled-condition".into(),
            Self::NoFireData => "no-fire-data".into(),
            Self::NoWeapon => "no-weapon".into(),
            Self::UnsourcedSemantics(class) => format!("unsourced-semantics (weapon class {class})"),
            Self::UnsupportedObjectType(raw) => format!("unsupported-object-type {raw}"),
            Self::NoTarget => "no-target-reference".into(),
        }
    }
}

/// The weapon of a UseWeapon `PTDT`: one weapon base, or object type 12 (Weapons: Any) — the actor's own
/// weapon (AIP-UW-008); type 22 (Weapons: Melee) the actor's own melee weapon (AIP-UW-009, decision Q1). Types 21
/// and 23 are declined as unsourced.
fn use_weapon_weapon(target: PackTargetKind, target_type: u32) -> Result<u32, UseWeaponDecline> {
    match target {
        PackTargetKind::ObjectId(weapon_form_id) => Ok(weapon_form_id),
        PackTargetKind::Other(12) if target_type == 2 => Ok(byroredux_core::ecs::components::USE_ACTORS_OWN_WEAPON),
        // Decision Q1: 22 (Weapons: Melee) fits its packages and runs; 21 and 23 stay declined until sourced.
        PackTargetKind::Other(22) if target_type == 2 => Ok(byroredux_core::ecs::components::USE_ACTORS_OWN_MELEE_WEAPON),
        PackTargetKind::Other(class @ (21 | 23)) if target_type == 2 => Err(UseWeaponDecline::UnsourcedSemantics(class)),
        PackTargetKind::Other(raw) if target_type == 2 => Err(UseWeaponDecline::UnsupportedObjectType(raw)),
        _ => Err(UseWeaponDecline::NoWeapon),
    }
}

fn use_weapon_decision(package: &PackRecord, world: &World) -> Result<UseWeaponPackageBehavior, UseWeaponDecline> {
    if !package_conditions_fully_modeled(&package.conditions, world) {
        return Err(UseWeaponDecline::UnmodelledCondition);
    }
    let fire = package.use_weapon.ok_or(UseWeaponDecline::NoFireData)?;
    let weapon = package.target.ok_or(UseWeaponDecline::NoWeapon)?;
    let weapon_form_id = use_weapon_weapon(weapon.target, weapon.target_type)?;
    let target_form_id = match package.target2.map(|target| target.target) {
        Some(PackTargetKind::SpecificReference(target_form_id)) => target_form_id,
        // AIP-UW-007: "fire weapon in the air in the direction they are facing" (GECK).
        None => byroredux_core::ecs::components::USE_FACING_DIRECTION,
        Some(_) => return Err(UseWeaponDecline::NoTarget),
    };
    Ok(UseWeaponPackageBehavior {
        weapon_form_id,
        target_form_id,
        bursts: (!fire.repeat_fire).then(|| u32::from(fire.bursts).max(1)),
        // Volley fire picks a size in [min, max] each time; the midpoint is
        // the deterministic stand-in. Auto fire is `0`: a burst is a clip.
        volley_shots: if fire.volley_fire {
            (u32::from(fire.volley_min) + u32::from(fire.volley_max)).div_ceil(2).max(1)
        } else {
            0
        },
        harmless: fire.does_no_damage(),
        // AIP-UW-001: a package that authors a PLDT location is fired from inside it.
        place: package.location.map(|area| (location_anchor(package.location), area.radius.max(0) as f32)),
        // AIP-UW-002: a package that authors a PLD2 location holds fire until the target is inside it.
        target_place: package.location2.map(|area| (location_anchor(package.location2), area.radius.max(0) as f32)),
        always_hit: fire.flags & byroredux_plugin::esm::records::misc::pack::PackUseWeapon::ALWAYS_HIT != 0,
        hold_fire_when_blocked: fire.flags & byroredux_plugin::esm::records::misc::pack::PackUseWeapon::HOLD_FIRE_WHEN_BLOCKED != 0,
        // AIP-UW-006: the pause between volleys holds the actor's crouched reload pose.
        crouch_to_reload: fire.flags & byroredux_plugin::esm::records::misc::pack::PackUseWeapon::CROUCH_TO_RELOAD != 0,
        // AIP-UW-005: the game picks a pause in [min, max] each time; the midpoint is the deterministic
        // stand-in (PRD §6 row 5). A non-finite or negative authored value reads as no pause.
        pause_secs: {
            let pause = (fire.pause_min + fire.pause_max) * 0.5;
            if pause.is_finite() && pause > 0.0 { pause } else { 0.0 }
        },
    })
}

/// Why a Find package does not install (AIP-DX-002): one `debug` line per decline names the package, its
/// procedure and this reason.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum FindDecline {
    /// A condition the evaluator cannot model: a fail-open pass (#5376) would send the actor off on content
    /// the quest has not reached.
    UnmodelledCondition,
    /// A package with no `PTDT`.
    NoTarget,
    /// The object type is one the engine does not search for (AIP-FIND-005); carries the raw number.
    UnsupportedObjectType(u32),
    /// A target kind a Find cannot take.
    UnsupportedTarget,
}

impl FindDecline {
    fn reason(self) -> String {
        match self {
            Self::UnmodelledCondition => "unmodelled-condition".into(),
            Self::NoTarget => "no-target".into(),
            Self::UnsupportedObjectType(raw) => format!("unsupported-object-type {raw}"),
            Self::UnsupportedTarget => "unsupported-target".into(),
        }
    }
}

/// The search a canonical object class installs (AIP-FIND-006): the plugin decode has already translated the
/// game's own object-type number, so nothing here reads the game.
fn find_target_for(class: PackObjectClass) -> FindTarget {
    match class {
        PackObjectClass::Apparatus => FindTarget::Kind(FindItemKind::Apparatus),
        PackObjectClass::Armor => FindTarget::Kind(FindItemKind::Armor),
        PackObjectClass::Book => FindTarget::Kind(FindItemKind::Book),
        PackObjectClass::Container => FindTarget::Kind(FindItemKind::Container),
        PackObjectClass::Ingredient => FindTarget::Kind(FindItemKind::Ingredient),
        PackObjectClass::Misc => FindTarget::Kind(FindItemKind::Misc),
        PackObjectClass::Flora => FindTarget::Kind(FindItemKind::Flora),
        PackObjectClass::Furniture => FindTarget::Kind(FindItemKind::Furniture),
        PackObjectClass::Weapon => FindTarget::Kind(FindItemKind::Weapon),
        PackObjectClass::Ammo => FindTarget::Kind(FindItemKind::Ammo),
        PackObjectClass::Key => FindTarget::Kind(FindItemKind::Key),
        PackObjectClass::Alchemy => FindTarget::Kind(FindItemKind::Alchemy),
        PackObjectClass::Food => FindTarget::Kind(FindItemKind::Food),
        PackObjectClass::Npcs => FindTarget::Actors(FindActorClass::Npcs),
        PackObjectClass::Creatures => FindTarget::Actors(FindActorClass::Creatures),
        PackObjectClass::ActorsAny => FindTarget::Actors(FindActorClass::Any),
    }
}

/// What a Find package installs, or why it must not.
fn find_decision(package: &PackRecord, world: &World) -> Result<FindPackageBehavior, FindDecline> {
    if !package_conditions_fully_modeled(&package.conditions, world) {
        return Err(FindDecline::UnmodelledCondition);
    }
    let target = package.target.ok_or(FindDecline::NoTarget)?;
    let (target_kind, count) = match target.target {
        PackTargetKind::SpecificReference(form_id) => (FindTarget::Reference(form_id), 1),
        PackTargetKind::ObjectId(base) => (FindTarget::Base(base), target.count_or_distance.max(1) as u32),
        PackTargetKind::Other(object_type) if target.target_type == 2 => {
            let class = package.object_class.ok_or(FindDecline::UnsupportedObjectType(object_type))?;
            (find_target_for(class), target.count_or_distance.max(1) as u32)
        }
        PackTargetKind::Other(_) => return Err(FindDecline::UnsupportedTarget),
    };
    Ok(FindPackageBehavior {
        target: target_kind,
        count,
        area: location_anchor(package.location),
        area_radius: package.location.map_or(0.0, |area| area.radius.max(0) as f32),
    })
}

/// [`find_decision`] as the installer and the selection scan use it: the behavior, or `None` with the decline
/// logged (AIP-DX-002).
fn find_behavior(package: &PackRecord, world: &World) -> Option<FindPackageBehavior> {
    match find_decision(package, world) {
        Ok(behavior) => Some(behavior),
        Err(decline) => {
            log::debug!(
                "package decline: {:08X} {} procedure Find ({}): {}",
                package.form_id,
                package.editor_id,
                package.procedure_type,
                decline.reason()
            );
            None
        }
    }
}

/// Whether selection may pick `package`: a Dialogue-procedure package must be
/// one the installer would take (#5499 / #5722), and so must a UseWeapon one,
/// and a FleeNotCombat or Ambush one (their conditions fully modelled, #6468);
/// every other procedure passes. Shared by the schedule scan and the
/// script-package slot so a scripted Say-To / off-target Dialogue package
/// cannot win and then install nothing (#6051).
fn selectable_by_installer(package: &PackRecord, world: &World) -> bool {
    // Find first, and by `is_find`: procedure 0 is also every Skyrim+ package's
    // unset byte, which `is_find` tells apart by shape.
    if package.is_find() {
        return find_behavior(package, world).is_some();
    }
    match package.procedure_type {
        PROCEDURE_DIALOGUE => dialogue_installs_ambient(package, world),
        PROCEDURE_USE_WEAPON => use_weapon_behavior(package, world).is_some(),
        PROCEDURE_FLEE_NOT_COMBAT | PROCEDURE_AMBUSH => package_conditions_fully_modeled(&package.conditions, world),
        _ => true,
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum AmbientBehavior {
    Sandbox {
        search_radius: Option<f32>,
        allow_sitting: bool,
        location: EatSleepLocation,
    },
    Wander {
        wander_radius: Option<f32>,
        actor_form_id: u32,
        location: EatSleepLocation,
    },
    Travel {
        radius: Option<f32>,
        target_form_id: Option<u32>,
        actor_form_id: u32,
        location: EatSleepLocation,
    },
    Follow {
        target_form_id: Option<u32>,
        follow_distance: Option<f32>,
    },
    Escort {
        target_form_id: Option<u32>,
        destination_form_id: Option<u32>,
        destination_radius: Option<f32>,
        location: EatSleepLocation,
        /// #3332 — authored collect range, `PKE2` first then
        /// `PTDT.count_or_distance`.
        collect_distance: Option<f32>,
        actor_form_id: u32,
    },
    Guard {
        anchor_form_id: Option<u32>,
        radius: Option<f32>,
        actor_form_id: u32,
        location: EatSleepLocation,
    },
    Patrol {
        patrol_radius: Option<f32>,
        actor_form_id: u32,
    },
    /// M42 — Eat (procedure 3): walk to the PLDT dining location, then
    /// sit at the nearest furniture marker.
    Eat {
        radius: Option<f32>,
        location: EatSleepLocation,
        actor_form_id: u32,
    },
    /// #8199 — Sit and UseIdleMarker share the Eat mover but require their target piece.
    Sit {
        radius: Option<f32>,
        location: EatSleepLocation,
        actor_form_id: u32,
    },
    /// M42 — Sleep (procedure 4): walk to the PLDT bedroom location,
    /// then occupy the nearest sleep marker (sit-pose v0).
    Sleep {
        radius: Option<f32>,
        location: EatSleepLocation,
        actor_form_id: u32,
    },
    /// M42 — FleeNotCombat (procedure 10): keep `min_distance` from the
    /// `PTDT` target, or hold at the `PLDT` refuge; `flee_package_system`.
    Flee {
        threat_form_id: Option<u32>,
        min_distance: Option<f32>,
        refuge_form_id: Option<u32>,
    },
    /// M42 — Ambush (procedure 9): wait at the `PLDT` location on Guard's
    /// runtime, and fight only an enemy inside the `PLD2` ambush location
    /// (the hostility pass reads `ambush`).
    Ambush {
        wait_form_id: Option<u32>,
        wait_radius: Option<f32>,
        ambush: AmbushBehavior,
        actor_form_id: u32,
        location: EatSleepLocation,
    },
    /// M42 — Find (procedure 0): `find_package_system` hunts the target.
    Find(FindPackageBehavior),
    /// M42 — UseWeapon (procedure 16): `use_weapon_package_system` raises
    /// the `UseWeaponRequest` for it once.
    UseWeapon(UseWeaponPackageBehavior),
    /// M42 + #5367 — Dialogue (procedure 15): the active package
    /// installs the force-greet bridge; `forcegreet_system` does the
    /// approach + open. Consumed on the first greet — re-installed only
    /// when a different package wins and this one wins back.
    Dialogue {
        topic: Option<u32>,
        /// The package's Trigger Location (`PLD2`) and its radius.
        trigger: Option<(EatSleepLocation, f32)>,
    },
}

/// #5391 — an Eat/Sleep package's `PLDT` as the anchor the runtime walks
/// to and searches around. Types with no resolvable anchor here stay
/// where the actor stands (the old fallback hash-picked a random point
/// around the actor's *current* position for every non-reference type,
/// so "near editor location" followed wherever an earlier package had
/// walked it and re-rolled after every load).
fn eat_sleep_location(package: &PackRecord) -> EatSleepLocation {
    location_anchor(package.location)
}

/// A `PLDT`/`PLD2` as the anchor a runtime resolves (see [`eat_sleep_location`]).
fn location_anchor(location: Option<PackLocation>) -> EatSleepLocation {
    match location {
        Some(location) => match location.target {
            PackLocationTarget::NearReference(form_id) => EatSleepLocation::NearReference(form_id),
            PackLocationTarget::InCell(form_id) => EatSleepLocation::InCell(form_id),
            PackLocationTarget::Other(_) if location.location_type == 3 => {
                EatSleepLocation::NearEditorLocation
            }
            // #5500 — type 6 (Linked Ref) is resolvable: the actor's own
            // XLKR edge under the location's keyword (0 on FO3/FNV).
            PackLocationTarget::LinkedReference(keyword) => EatSleepLocation::NearLinkedReference(keyword),
            _ => EatSleepLocation::NearCurrentLocation,
        },
        None => EatSleepLocation::NearCurrentLocation,
    }
}

impl AmbientBehavior {
    /// `template` is `package.package_template_form_id` chased through the
    /// packages catalog, falling back to `package` itself when there's no
    /// template ref — the exact convention `crates/scripting::package`'s
    /// Scene driver already uses (`resolve_command`'s `template` argument).
    /// FO3/FNV flat packages never set `package_template_form_id`, so for
    /// them `template` and `package` are always the same record and every
    /// existing branch below is unaffected. See `docs/engine/packal.md`.
    fn from_package(
        package: &PackRecord,
        template: &PackRecord,
        actor_form_id: u32,
        actor: Option<EntityId>,
        world: &World,
    ) -> Option<Self> {
        let location_radius = package
            .location
            .map(|location| location.radius as f32)
            .filter(|radius| *radius > 0.0);
        let location_reference = package.location.and_then(|location| match location.target {
            PackLocationTarget::NearReference(form_id) => Some(form_id),
            _ => None,
        });
        let target_reference = package.target.and_then(|target| match target.target {
            PackTargetKind::SpecificReference(form_id) | PackTargetKind::ObjectId(form_id) => {
                Some(form_id)
            }
            PackTargetKind::Other(_) => None,
        });
        let target_distance = package
            .target
            .map(|target| target.count_or_distance as f32)
            .filter(|distance| *distance > 0.0);

        if package.is_sandbox() {
            Some(Self::Sandbox {
                search_radius: location_radius,
                allow_sitting: true,
                location: location_anchor(package.location),
            })
        } else if package.is_wander() {
            Some(Self::Wander {
                wander_radius: location_radius,
                actor_form_id,
                location: location_anchor(package.location),
            })
        } else if package.is_travel() {
            // GECK *Travel Package*: "NPCs stop at the edge of the destination
            // radius". A destination Near Current Location is where the actor
            // already stands, so it has arrived: a zero radius around its own
            // position, not the hash-picked point around it that an
            // unresolvable location falls back to (which walked VCG02's Sunny
            // out of the shooting-range trigger she is told to stay in).
            //
            // Near Editor Location with no radius is a walk back to exactly the
            // editor placement: a zero radius around it. Oblivion's
            // `CGBladesWaitToMove` (the Emperor's party, waiting on the prison stair
            // for the sequence to start) is one; the hash-picked point walked them
            // off the stair's edge, and with no gravity under an NPC they hovered
            // over the void for the rest of the sequence. The point is centred on
            // the actor's `EditorPlacement`, not where it stands (#7225): a
            // `HorseGoHome` / `SE45zReturnHome` actor an earlier package walked away
            // has to come back, as Eat/Sleep's anchor does (#5391).
            let anchor = location_anchor(package.location);
            let radius = match anchor {
                EatSleepLocation::NearCurrentLocation if location_reference.is_none() => Some(0.0),
                EatSleepLocation::NearEditorLocation if location_radius.is_none() => Some(0.0),
                _ => location_radius,
            };
            Some(Self::Travel {
                radius,
                target_form_id: location_reference,
                actor_form_id,
                location: anchor,
            })
        } else if package.is_follow() || package.is_accompany() {
            // Accompany authors Follow's data (PTDT reference + distance) and
            // the GECK calls it "similar to a Follow"; it differs by pathing
            // to the target's destination rather than trailing it. That
            // lead is not modelled, so it runs as the Follow it resembles.
            Some(Self::Follow {
                target_form_id: target_reference,
                follow_distance: target_distance,
            })
        } else if package.is_escort() {
            Some(Self::Escort {
                target_form_id: target_reference,
                destination_form_id: location_reference,
                destination_radius: location_radius,
                location: location_anchor(package.location),
                // #3332 — `PKE2` is the field xEdit names "Escort Distance",
                // and it is authored on all 12 vanilla FNV Escort packages.
                // `PTDT.count_or_distance` is the fallback: it is the same
                // scalar Follow already consumes as a stand-off distance and
                // is non-zero on 5 of those 12, so it still beats the engine
                // constant when a mod omits PKE2. Both were being discarded.
                collect_distance: package
                    .escort_distance
                    .map(|d| d as f32)
                    .or(target_distance),
                actor_form_id,
            })
        } else if package.is_guard() {
            // GECK *Guard Package*: the location is "where the actor stands while running the guard package".
            // Near Editor Location is the actor's editor placement, not where an earlier package left it (#7254:
            // 67 FalloutNV.esm Guard packages, `DefaultGuardLinkedRef…StayAtEdLoc…` among them).
            Some(Self::Guard {
                anchor_form_id: location_reference,
                radius: location_radius,
                actor_form_id,
                location: location_anchor(package.location),
            })
        } else if package.is_flee_not_combat() {
            // Flee and Ambush take the actor over, so like Find / UseWeapon / Dialogue they install
            // only from a condition pass decided on modelled terms (#5376 rule; #6468): a quest-gated
            // flee with an uncatalogued gate would otherwise fire on first contact.
            package_conditions_fully_modeled(&package.conditions, world).then_some(Self::Flee {
                threat_form_id: target_reference,
                min_distance: target_distance,
                refuge_form_id: location_reference,
            })
        } else if package.is_ambush() {
            package_conditions_fully_modeled(&package.conditions, world).then(|| Self::Ambush {
                wait_form_id: location_reference,
                wait_radius: location_radius,
                ambush: AmbushBehavior {
                    zone: location_anchor(package.location2),
                    zone_radius: package
                        .location2
                        .map_or(0.0, |zone| zone.radius.max(0) as f32),
                    target_form_id: target_reference,
                },
                actor_form_id,
                location: location_anchor(package.location),
            })
        } else if package.is_find() {
            find_behavior(package, world).map(Self::Find)
        } else if package.is_use_weapon() {
            use_weapon_behavior(package, world).map(Self::UseWeapon)
        } else if package.is_patrol() {
            // #7262 — no Near Editor Location here: the GECK *Patrol Package* page offers only Linked Ref and
            // Near Reference as a Patrol's Starting Location, so the type-3 PLDT on 61 FNV / 3 FO3 Patrol
            // packages is a value the editor never exposes for this procedure, and is not read as an anchor.
            Some(Self::Patrol {
                patrol_radius: location_radius,
                actor_form_id,
            })
        } else if package.procedure_type == PROCEDURE_EAT || package.is_use_item_at() {
            // UseItemAt's vanilla use is sitting: go to the PLDT location and
            // sit at the nearest seat marker, which is what Eat does. The
            // PTDT item is not read - an item that is not furniture (an
            // inventory item's animation) leaves the actor standing at the
            // location, the GECK's "animation (if available)" with none.
            Some(Self::Eat {
                radius: location_radius,
                location: eat_sleep_location(package),
                actor_form_id,
            })
        } else if package.procedure_type == PROCEDURE_SLEEP {
            Some(Self::Sleep {
                radius: location_radius,
                location: eat_sleep_location(package),
                actor_form_id,
            })
        } else if package.procedure_type == PROCEDURE_DIALOGUE {
            // #5367 Phase F's bridge, now driven by ambient selection —
            // but only from a fully-modeled, player-targeted
            // Conversation (#5376). The ambient selector fails
            // condition lists open (any uncatalogued function passes
            // the package), which used to arm a player-control
            // takeover from terms the evaluator never ran: 60 FNV NPC
            // bases force-greeted on first contact whatever the quest
            // state, again after every load and every combat. Three
            // gates now, all cheap and all corpus-shaped:
            //   - fully modeled: the fail-open pass does not install;
            //   - PTDT targets the player (or no target at all —
            //     4 of 141 FNV refs name a non-player reference, and
            //     FO3 is far worse at 179 of 365; those greets speak
            //     to their authored reference, not to the player);
            //   - PKDD Dialogue Type is Conversation (Say To is one
            //     spoken line with no menu).
            // The `dialogue.forcegreet` console door keeps installing
            // any Dialogue package unconditionally — it is the
            // drivable installer for gates and fixtures, not an
            // ambient behavior (#5367 Phase F's design).
            // The Skyrim tree dialect is NOT wired here — #5511's
            // census: 41 ForceGreet-tree packages sit on NPC_ `PKID`
            // default lists (87 NPC_ edges — VigilantofStendarr's
            // Daedric greeting ×39, the cart drivers ×6, Paarthurnax,
            // the Whiterun housecarls …), so unlike the FO3/FNV arm
            // there IS a default-list population to serve. Installing
            // them is deferred until the instance's condition lists
            // are modeled — the same #5376 fail-open gate this arm
            // already applies (an uncatalogued condition function
            // must not arm a player-control takeover).
            // The player reference is the literal 0x00000014 (never
            // plugin-local — Bethesda's special player REFR), so the
            // static check is exact: a PTDT that names anything else
            // (or names an object/other kind) greets its authored
            // reference, not the player.
            if dialogue_installs_ambient(package, world) {
                Some(Self::Dialogue {
                    topic: package.dialogue_topic,
                    // GECK *Dialogue Package*: with a Trigger Location the actor
                    // waits "until the target enters the Trigger Location" before
                    // it moves to greet. `PLD2` is the package's second location,
                    // as on Ambush; a zero radius names no zone.
                    trigger: package
                        .location2
                        .filter(|location| location.radius > 0)
                        .map(|location| (location_anchor(Some(location)), location.radius as f32)),
                })
            } else {
                log::debug!(
                    "#5376: Dialogue package {} ('{}') declined ambient install \
                     (modeled={}, targets_player={}, dialogue_type={})",
                    package.form_id,
                    package.editor_id,
                    package_conditions_fully_modeled(&package.conditions, world),
                    matches!(
                        package.target.map(|target| target.target),
                        None | Some(PackTargetKind::SpecificReference(byroredux_scripting::PLAYER_REFERENCE))
                    ),
                    package.dialogue_type,
                );
                None
            }
        } else {
            tree::behavior_from_tree(package, template, actor_form_id, actor, world)
        }
    }

    /// Why [`Self::install`] would add nothing for this behavior, or `None` when
    /// it adds a component. A Sandbox that forbids sitting is the one case: the
    /// seat step is the only Sandbox activity with a runtime (AIP-NG-007), so it
    /// reports as a decline, not an install (#7736).
    fn installs_nothing(&self) -> Option<&'static str> {
        match self {
            Self::Sandbox { allow_sitting: false, .. } => {
                Some("tree leaves: Sandbox no-runtime (sitting not allowed)")
            }
            _ => None,
        }
    }

    /// Install this behavior's component(s) on `actor` through `sink`. The one
    /// variant match: a new procedure edits this arm and the remover list below
    /// (#6361).
    fn install(self, sink: &mut impl ComponentSink, actor: EntityId) {
        use crate::systems::PackageAnchorOverride;
        let anchor_override = match self {
            // The Eat mover uses this override to distinguish a target from a search area.
            Self::Sit { location, .. } => Some(location),
            Self::Sandbox { location, allow_sitting: true, .. } | Self::Wander { location, .. }
            | Self::Travel { location, .. } | Self::Guard { location, .. } | Self::Ambush { location, .. }
                if matches!(location, EatSleepLocation::NearLinkedReference(_)) => Some(location),
            Self::Escort { location, .. }
                if matches!(location, EatSleepLocation::NearEditorLocation | EatSleepLocation::NearLinkedReference(_)) => Some(location),
            _ => None,
        };
        if let Some(location) = anchor_override {
            sink.put(actor, PackageAnchorOverride(location));
        }
        match self {
            Self::Sandbox { search_radius, location, allow_sitting } => {
                if allow_sitting {
                    sink.put(actor, SandboxBehavior { search_radius, near_editor_location: location == EatSleepLocation::NearEditorLocation });
                }
            }
            Self::Wander {
                wander_radius,
                actor_form_id,
                location,
            } => {
                sink.put(actor,
                    WanderBehavior {
                        wander_radius,
                        form_id: actor_form_id,
                        near_editor_location: location == EatSleepLocation::NearEditorLocation,
                    },
                );
            }
            Self::Travel {
                radius,
                target_form_id,
                actor_form_id,
                location,
            } => {
                sink.put(actor,
                    TravelBehavior {
                        radius,
                        target_form_id,
                        form_id: actor_form_id,
                        near_editor_location: location == EatSleepLocation::NearEditorLocation,
                    },
                );
            }
            Self::Follow {
                target_form_id,
                follow_distance,
            } => {
                sink.put(actor,
                    FollowBehavior {
                        target_form_id,
                        follow_distance,
                    },
                );
            }
            Self::Escort {
                target_form_id,
                destination_form_id,
                destination_radius,
                collect_distance,
                actor_form_id,
                ..
            } => {
                sink.put(actor,
                    EscortBehavior {
                        target_form_id,
                        destination_form_id,
                        destination_radius,
                        collect_distance,
                        form_id: actor_form_id,
                    },
                );
            }
            Self::Guard {
                anchor_form_id,
                radius,
                actor_form_id,
                location,
            } => {
                sink.put(actor,
                    GuardBehavior {
                        anchor_form_id,
                        radius,
                        form_id: actor_form_id,
                        near_editor_location: location == EatSleepLocation::NearEditorLocation,
                    },
                );
            }
            Self::Ambush {
                wait_form_id,
                wait_radius,
                ambush,
                actor_form_id,
                location,
            } => {
                sink.put(actor,
                    GuardBehavior {
                        anchor_form_id: wait_form_id,
                        radius: wait_radius,
                        form_id: actor_form_id,
                        near_editor_location: location == EatSleepLocation::NearEditorLocation,
                    },
                );
                sink.put(actor, ambush);
            }
            Self::Find(behavior) => {
                sink.put(actor, behavior);
            }
            Self::UseWeapon(behavior) => {
                sink.put(actor, behavior);
            }
            Self::Flee {
                threat_form_id,
                min_distance,
                refuge_form_id,
            } => {
                sink.put(actor,
                    FleePackageBehavior {
                        threat_form_id,
                        min_distance,
                        refuge_form_id,
                    },
                );
            }
            Self::Patrol {
                patrol_radius,
                actor_form_id,
            } => {
                sink.put(actor,
                    PatrolBehavior {
                        patrol_radius,
                        form_id: actor_form_id,
                    },
                );
            }
            Self::Eat { radius, location, actor_form_id }
            | Self::Sit { radius, location, actor_form_id } => {
                sink.put(actor,
                    EatBehavior {
                        radius,
                        location,
                        form_id: actor_form_id,
                    },
                );
            }
            Self::Sleep {
                radius,
                location,
                actor_form_id,
            } => {
                sink.put(actor,
                    SleepBehavior {
                        radius,
                        location,
                        form_id: actor_form_id,
                    },
                );
            }
            Self::Dialogue { topic, trigger } => {
                sink.put(actor,
                    crate::systems::forcegreet::ForceGreetDirective {
                        interrupts_package: false,
                        topic,
                        radius: crate::systems::forcegreet::FORCE_GREET_RADIUS,
                        trigger,
                    },
                );
            }
        }
    }

    /// Spawn path: the caller owns the world exclusively.
    fn insert_at_spawn(self, world: &mut World, actor: EntityId) {
        self.install(&mut SpawnSink(world), actor);
    }

    /// Runtime path: a system holding `&World` swaps the behavior in place.
    fn insert_at_runtime(self, world: &World, actor: EntityId) {
        self.install(&mut RuntimeSink(world), actor);
    }
}

/// Where an [`AmbientBehavior`] lands. The spawn path holds `&mut World` and
/// inserts structurally; the runtime path holds `&World` and goes through the
/// storage lock. Both used to carry their own copy of the ~160-line variant
/// match (#6361).
trait ComponentSink {
    fn put<T: Component>(&mut self, actor: EntityId, component: T);
}

struct SpawnSink<'a>(&'a mut World);

impl ComponentSink for SpawnSink<'_> {
    fn put<T: Component>(&mut self, actor: EntityId, component: T) {
        self.0.insert(actor, component);
    }
}

struct RuntimeSink<'a>(&'a World);

impl ComponentSink for RuntimeSink<'_> {
    fn put<T: Component>(&mut self, actor: EntityId, component: T) {
        insert_component(self.0, actor, component);
    }
}

fn insert_component<T: Component>(world: &World, actor: EntityId, component: T) {
    world
        .query_mut::<T>()
        .expect("ambient AI component storage must be registered at boot")
        .insert(actor, component);
}

fn remove_component<T: Component>(world: &World, actor: EntityId) {
    if let Some(mut query) = world.query_mut::<T>() {
        query.remove(actor);
    }
}

pub(crate) fn clear_ambient_behavior(world: &World, actor: EntityId) {
    if let Some(mut reservations) = world.try_resource_mut::<SeatReservations>() {
        reservations.0.retain(|_, claimant| *claimant != actor);
    }

    // #3333 — un-seating must undo the animation park, not just drop the
    // marker. `sandbox_seat_system` pins the actor on the sit-enter clip's
    // final frame with `playing = false` (the enter clip's Reverse cycle would
    // otherwise ping-pong it back to standing), and nothing else in the engine
    // ever writes `AnimationPlayer` for an NPC after spawn. Before M42.9 that
    // was unreachable — `SandboxBehavior` was attached once and never removed
    // — but `ambient_ai_package_system` now swaps behaviors on a schedule
    // handover, so a saloon patron whose daytime Sandbox package gives way to
    // an evening Travel package used to walk off in a frozen chair pose and
    // never animate again for the rest of the session.
    //
    // The snapshot rides on `Seated` itself, so this is a component read with
    // no archive access and no idle-clip re-resolution. Restored BEFORE the
    // marker is removed, for the same reason `SeatReservations` is retained
    // above it: this function is the only place that knows the actor was
    // seated at all.
    if let Some(seated) = world.get::<Seated>(actor).map(|s| *s)
        && let Some(mut players) = world.query_mut::<AnimationPlayer>()
    {
        let restore = seated.animation_restore;
        if restore.player_was_inserted() {
            // AIP-SIT-002 — the seat inserted this player (a Skyrim ambient actor has none until
            // something plays on it): there is no clip to go back to, so it goes.
            players.remove(actor);
        } else if let Some(player) = players.get_mut(actor) {
            player.clip_handle = restore.clip_handle;
            player.local_time = restore.local_time;
            player.prev_time = restore.prev_time;
            player.playing = restore.playing;
            player.speed = restore.speed;
        }
    }

    // Declared in this body, not at module level, so the scheduler's source scan
    // (`acquired_in`) still sees every removal as a write acquisition.
    /// Every per-actor component an ambient package installs or leaves behind, one
    /// remover each. A new procedure adds its `Behavior` / `State` rows here and its
    /// arm to `AmbientBehavior::install` (#6361); a forgotten row is the bug #3255
    /// had to fix by hand for `NavPath`.
    const AMBIENT_COMPONENT_REMOVERS: &[fn(&World, EntityId)] = &[
        remove_component::<SandboxBehavior>,
        remove_component::<crate::systems::PackageAnchorOverride>,
        remove_component::<Seated>,
        remove_component::<WanderBehavior>,
        remove_component::<WanderState>,
        remove_component::<TravelBehavior>,
        remove_component::<TravelState>,
        remove_component::<Traveled>,
        // XCT-ROUTE-001 — the load door a cross-space Travel chose: it belongs to that package's
        // route, and a handover must not leave it for the next Travel to walk to and pass.
        remove_component::<crate::cell_loader::relocated::CrossSpaceHop>,
        remove_component::<FollowBehavior>,
        remove_component::<FollowState>,
        remove_component::<EscortBehavior>,
        remove_component::<EscortState>,
        remove_component::<Escorted>,
        remove_component::<GuardBehavior>,
        remove_component::<GuardState>,
        remove_component::<FleePackageBehavior>,
        remove_component::<AmbushBehavior>,
        remove_component::<FindPackageBehavior>,
        remove_component::<FindProgress>,
        remove_component::<UseWeaponPackageBehavior>,
        remove_component::<UseWeaponPackageStarted>,
        remove_component::<PatrolBehavior>,
        remove_component::<PatrolState>,
        remove_component::<EatBehavior>,
        remove_component::<SleepBehavior>,
        remove_component::<EatSleepState>,
        // The Dialogue procedure's bridge self-consumes on the open, but a
        // package handover mid-approach must not leave the actor walking at
        // the player under its next procedure.
        remove_component::<crate::systems::forcegreet::ForceGreetDirective>,
        // #7693 — the greeting belongs to the package's run: a handover (another winner, a
        // combat suspend) starts the next run unmarked.
        remove_component::<crate::systems::forcegreet::Greeted>,
        // M42.10 — the oscillating walkers' blocked-timer scratch belongs to
        // the behavior runtime, not the actor: a package handover must not
        // carry a half-accumulated stuck timer into the next procedure.
        remove_component::<crate::components::WalkStuckTimer>,
        // #3255 — six of the seven M42 procedures (wander/travel/follow/
        // escort/guard/patrol) write NavPath as their shared per-actor pathing
        // cache. This list must cover every per-actor pathing/runtime
        // component, not just the Behavior/State pairs above it — a stale
        // NavPath survives a package-switch handover and can be reused by a
        // live-goal caller (FOLLOW_REPATH_THRESHOLD / ESCORT_COLLECT_REPATH_
        // THRESHOLD = 64.0) whose new target happens to land within that
        // threshold of the previous procedure's cached waypoints.
        remove_component::<NavPath>,
    ];

    // A UseWeapon package's volleys stop with it. The run is only the
    // package's when the package started it: a scripted `UseWeapon` volley
    // must survive an unrelated handover. Decided before the marker below goes.
    if world.has::<UseWeaponPackageStarted>(actor) {
        // #8109 — ending the run, not removing it, stands a reloading actor back up.
        crate::systems::script_requests::end_run(world, actor);
    }
    for remove in AMBIENT_COMPONENT_REMOVERS {
        remove(world, actor);
    }
}

/// #4703 — combat pre-empts the ambient package. `StartCombat` arms
/// `AiCombatState` and `npc_combat_ai_system` moves the actor, but the
/// ambient movers never read it, so the package's own mover kept driving
/// the same actor every frame, and a seated actor slid toward its target
/// still in its sit pose. Called by the combat system for each live
/// attacker: tear the behavior down (unseating it, releasing its seat
/// claim, restoring its pre-seat animation) and forget the winner, so
/// [`ambient_ai_package_system`] — which skips actors in combat —
/// re-selects and reinstalls it on the first tick after combat ends. A
/// no-op once suspended, so the per-frame cost is two lookups.
///
/// #5017 — also the unconscious suspension: `ambient_ai_package_system`
/// calls it for every unconscious actor.
pub(crate) fn suspend_ambient_behavior_for_combat(world: &World, actor: EntityId) {
    let active = world
        .get::<AmbientPackageRuntime>(actor)
        .is_some_and(|runtime| runtime.active_package_form_id.is_some());
    if !active && world.get::<Seated>(actor).is_none() {
        return;
    }
    let previous = world
        .get::<AmbientPackageRuntime>(actor)
        .and_then(|runtime| runtime.active_package_form_id);
    byroredux_scripting::report_package_transition(world, actor, previous, None);
    clear_ambient_behavior(world, actor);
    if let Some(mut runtimes) = world.query_mut::<AmbientPackageRuntime>()
        && let Some(runtime) = runtimes.get_mut(actor) {
            runtime.active_package_form_id = None;
            runtime.last_evaluated_game_minute = None;
            // #7696 — what was running is the one to resume past its own Once Per Day block. Kept when the
            // actor is already suspended (`previous` is `None` then, e.g. an unseating pass).
            runtime.suspended_package = previous.or(runtime.suspended_package);
        }
}

fn select_active_package<'a>(
    world: &World,
    actor: EntityId,
    game_hour: f32,
    current: Option<u32>,
    resumed: Option<u32>,
    release_hold: bool,
    packages: impl IntoIterator<Item = &'a PackRecord>,
) -> Option<&'a PackRecord> {
    // #2671 — `ConditionContext` gained a `pending_alias_bindings` slot for
    // the quest-alias fill loop; every other consumer, including this one,
    // reads the committed `SceneActorBindings` table exactly as before.
    let context = ConditionContext::for_subject(actor);
    // #6079 / #6257 — PSDT's Day-of-Week and date are tested against the
    // game calendar where the game's enum and calendar are established;
    // `None` leaves the constraint unevaluated.
    let day = world.try_resource::<GameTimeRes>().map(|time| time.day);
    let clock = byroredux_plugin::esm::records::PackClock {
        hour: game_hour,
        weekday: day.and_then(|day| byroredux_scripting::globals::package_weekday(world, day)),
        day_of_month: day
            .and_then(|day| byroredux_scripting::globals::package_day_of_month(world, day)),
        // AIP-SCHED-002: no calendar the engine runs yet exposes the month of the year, and no vanilla master
        // authors a month constraint, so one stays unevaluated (the day-constraint behaviour before #6079).
        month: None,
    };
    // AIP-FLG: Once Per Day, Must Complete and Continue If PC Near bend the schedule scan; see `package_flags`.
    package_flags::scan_with_flags(world, actor, clock, current, resumed, release_hold, packages, |package| {
        package_conditions_pass(&package.conditions, world, &context)
            // #5499 / #5722 — skip any Dialogue package the installer
            // would decline: fail-open conditions, non-player targets, or
            // Say-To type. This leaves the scan free to choose the next
            // runnable package below it. The fail-open policy is unchanged
            // for every other procedure.
            && selectable_by_installer(package, world)
    })
}

/// The installer's answer for `package`: `installs`, or `declines: <reason>` (AIP-DX-001 / -002).
/// FO3/FNV procedure 11 has no sourced semantics (AIP-CAST-004): it stays without a runtime and says so.
/// `actor` is the subject a tree leaf's own conditions run on; `None` answers them as spawn would
/// (skipped), which only the tests want (INC7-1: the explanation and the tick have the actor).
fn install_result(world: &World, package: &PackRecord, registry: &PackageRegistry, actor_form_id: u32, actor: Option<EntityId>) -> String {
    // AIP-SCHED-003: a window no hour satisfies is never selected, so the installer never runs for it; say why,
    // with the reason the parser logs when it reads the record.
    if package.schedule.is_some_and(|schedule| schedule.is_unsatisfiable()) {
        return format!("declines: {}", byroredux_plugin::esm::records::ZERO_DURATION_DECLINE);
    }
    match package.procedure_type {
        _ if package.is_find() => match find_decision(package, world) {
            Ok(_) => "installs".to_string(),
            Err(decline) => format!("declines: {}", decline.reason()),
        },
        PROCEDURE_USE_WEAPON => match use_weapon_decision(package, world) {
            Ok(_) => "installs".into(),
            Err(decline) => format!("declines: {}", decline.reason()),
        },
        PROCEDURE_DIALOGUE if !dialogue_installs_ambient(package, world) => {
            "declines: dialogue-not-ambient (unmodelled condition, non-player target or Say-To)".to_string()
        }
        PROCEDURE_CAST_MAGIC_UNSOURCED => "declines: unsourced-semantics".to_string(),
        _ => {
            let template = package
                .package_template_form_id
                .and_then(|form_id| registry.package(form_id))
                .unwrap_or(package);
            match AmbientBehavior::from_package(package, template, actor_form_id, actor, world) {
                Some(behavior) => match behavior.installs_nothing() {
                    Some(reason) => format!("declines: {reason}"),
                    None => "installs".into(),
                },
                // AIP-TREE-007: a Skyrim+ tree names the leaves it walked and why none installed.
                None if !template.procedures.is_empty() => {
                    match tree::tree_decision(package, template, actor_form_id, actor, world) {
                        Err(declines) if !declines.is_empty() => {
                            format!("declines: tree leaves: {}", tree::decline_text(&declines))
                        }
                        _ => "declines: no runtime for this procedure".to_string(),
                    }
                }
                None => "declines: no runtime for this procedure".to_string(),
            }
        }
    }
}

/// FO3/FNV `PKDT` procedure 11: the GECK / fopdoc name it but no source says what an actor does under it
/// (AIP-CAST-004, §5.3); a package that uses it is declined with this reason.
const PROCEDURE_CAST_MAGIC_UNSOURCED: u32 = 11;

/// One row of `pack.ambient <entity>` (AIP-DX-001): a package in the actor's priority list and what the
/// selection and the installer make of it.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct PackageExplanation {
    pub(crate) form_id: u32,
    pub(crate) editor_id: String,
    /// The `PKDT` procedure type, named.
    pub(crate) procedure: String,
    /// Whether the package's own schedule is open now. A window a flag holds open past its close is `kept`.
    pub(crate) schedule_open: bool,
    /// The flag holding the running package's closed window open: Must Complete unmet, or Continue If PC Near
    /// (#7698). Only the running package can be kept.
    pub(crate) kept: Option<package_flags::KeptBy>,
    /// Game hours left of the Once Per Day block turning this package away, when it is blocked (#7698).
    pub(crate) blocked_hours: Option<f64>,
    pub(crate) conditions_pass: bool,
    pub(crate) conditions_modelled: bool,
    /// The installer's answer: `installs` or `declines: <reason>`.
    pub(crate) result: String,
    /// The package currently winning.
    pub(crate) winner: bool,
}

fn procedure_name(package: &PackRecord) -> String {
    use byroredux_plugin::esm::records::misc::pack::*;
    if package.is_find() {
        return "Find".into();
    }
    match package.procedure_type {
        PROCEDURE_FOLLOW => "Follow",
        PROCEDURE_ESCORT => "Escort",
        PROCEDURE_EAT => "Eat",
        PROCEDURE_SLEEP => "Sleep",
        PROCEDURE_WANDER => "Wander",
        PROCEDURE_TRAVEL => "Travel",
        PROCEDURE_ACCOMPANY => "Accompany",
        PROCEDURE_USE_ITEM_AT => "UseItemAt",
        PROCEDURE_AMBUSH => "Ambush",
        PROCEDURE_FLEE_NOT_COMBAT => "FleeNotCombat",
        PROCEDURE_SANDBOX => "Sandbox",
        PROCEDURE_PATROL => "Patrol",
        PROCEDURE_GUARD => "Guard",
        PROCEDURE_DIALOGUE => "Dialogue",
        PROCEDURE_USE_WEAPON => "UseWeapon",
        other => return format!("procedure {other}"),
    }
    .into()
}

/// The actor's ambient package list, in priority order, with each package's schedule, condition and
/// install result (AIP-DX-001). `None` when the actor has no [`AmbientPackageRuntime`] or no package
/// catalog is installed.
pub(crate) fn explain_ambient_packages(world: &World, actor: EntityId) -> Option<Vec<PackageExplanation>> {
    let runtime = world.get::<AmbientPackageRuntime>(actor).map(|runtime| runtime.clone())?;
    // #7471 — a snapshot (the table is behind an `Arc`), as in the ambient pass: conditions are evaluated below.
    let registry = world.try_resource::<PackageRegistry>().map(|registry| PackageRegistry::clone(&registry))?;
    let game_hour = world.try_resource::<GameTimeRes>().map(|time| time.hour).unwrap_or(10.0);
    let day = world.try_resource::<GameTimeRes>().map(|time| time.day);
    let clock = byroredux_plugin::esm::records::PackClock {
        hour: game_hour,
        weekday: day.and_then(|day| byroredux_scripting::globals::package_weekday(world, day)),
        day_of_month: day.and_then(|day| byroredux_scripting::globals::package_day_of_month(world, day)),
        month: None,
    };
    let context = ConditionContext::for_subject(actor);
    let mut candidates: Vec<u32> = Vec::new();
    if let Some(overlays) = world.get::<QuestAliasInjectedOverlays>(actor) {
        let mut sources: Vec<_> = overlays.0.iter().collect();
        sources.sort_by_key(|((quest, alias), _)| (quest.0, *alias));
        candidates.extend(sources.into_iter().flat_map(|(_, injected)| injected.packages.iter().copied()));
    }
    for &form_id in &runtime.package_candidates {
        if !candidates.contains(&form_id) {
            candidates.push(form_id);
        }
    }
    Some(
        candidates
            .iter()
            .filter_map(|&form_id| registry.package(form_id))
            .map(|package| {
                let result = install_result(world, package, &registry, runtime.actor_form_id, Some(actor));
                let (kept, blocked_hours) = package_flags::explain_flags(world, actor, runtime.active_package_form_id, package);
                PackageExplanation {
                    form_id: package.form_id,
                    editor_id: package.editor_id.clone(),
                    procedure: procedure_name(package),
                    schedule_open: package.scheduled_active_at(clock),
                    kept,
                    blocked_hours,
                    conditions_pass: package_conditions_pass(&package.conditions, world, &context),
                    conditions_modelled: package_conditions_fully_modeled(&package.conditions, world),
                    result,
                    winner: runtime.active_package_form_id == Some(package.form_id),
                }
            })
            .collect(),
    )
}

/// `BYRO_M42_DEBUG` diagnostics switch, read from the environment once. The
/// `[m42-tick]` probe runs every frame, and `std::env::var_os` is a global
/// environ read lock plus a linear scan (#5448).
fn m42_debug_enabled() -> bool {
    static ENABLED: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ENABLED.get_or_init(|| std::env::var_os("BYRO_M42_DEBUG").is_some())
}

fn game_minute(game_hour: f32) -> u16 {
    if !game_hour.is_finite() {
        return 0;
    }
    (game_hour.rem_euclid(24.0) * 60.0).floor() as u16
}

/// Attach the spawn-time winner and retain enough stable identity to select a
/// different ambient package later. Shared by both NPC spawn pipelines.
pub(super) fn apply_ai_package_behavior(
    world: &mut World,
    placement_root: EntityId,
    resolved: &byroredux_plugin::equip::ResolvedNpc<'_>,
    index: &EsmIndex,
) {
    // #4093 (D5-02) / #4457 — the "Use AI Packages" terminal arrives
    // through the resolved record, so this consumer cannot read the
    // shell's own (possibly empty or stale) `PKID` list by accident.
    // `npc.form_id` stays the shell's own identity throughout (this
    // actor's placement, not the template's) — only the package *list*
    // comes from the resolved terminal.
    // #4137 — the `PKID` stack plus the `DPLT` default list beneath it.
    let package_candidates = resolved.package_candidates(index);
    // #4704 — an empty PKID stack still gets the runtime: it is the only
    // thing `ambient_ai_package_system` visits, and it is where a quest
    // alias's injected packages (ALPC) are merged. Returning early here left
    // every actor whose only package source is an alias (44 forced-ref
    // aliases on `Skyrim.esm`, e.g. `dunUstengravQST`'s warlocks) standing
    // idle for good. With no candidates the selection below is `None` and
    // nothing is installed until an overlay lands.
    if world.get::<Dead>(placement_root).is_some() {
        return;
    }

    let game_hour = world
        .try_resource::<GameTimeRes>()
        .map(|time| time.hour)
        .unwrap_or(10.0);
    let active = select_active_package(
        world,
        placement_root,
        game_hour,
        None,
        None,
        false,
        package_candidates
            .iter()
            .filter_map(|form_id| index.packages.get(form_id)),
    );
    fn template_of<'a>(index: &'a EsmIndex, package: &'a PackRecord) -> &'a PackRecord {
        package.package_template_form_id.and_then(|form_id| index.packages.get(&form_id)).unwrap_or(package)
    }
    // INC7-1 — a procedure tree whose leaves carry conditions picks its leaf against the actor, which
    // spawn has no answer for yet (the overlays and restored clock come after). Installing it here
    // would skip those leaves and stamp the package running, so the first tick (which sees no change)
    // would never install the right leaf. Leave it unselected: the first tick installs it against the
    // actor, as a reselect and `install_package_now` do.
    let active = active.filter(|package| !tree::needs_an_actor(template_of(index, package)));
    // #7697 — a Once Per Day block starts with the package the spawn actually installs. Noted before the
    // deferral above, it dated a block for a package the actor never started, and the first tick (which
    // notes the package it selects itself) then turned that package away for 24 game hours.
    if let Some(package) = active {
        package_flags::note_selected(world, placement_root, package.package_flags, package.form_id);
    }
    let active_package_form_id = active.map(|package| package.form_id);
    let behavior = active.and_then(|package| {
        AmbientBehavior::from_package(package, template_of(index, package), resolved.shell.form_id, None, world)
    });

    // M47.2 / #5864 — the spawn-time winner is NOT reported here. It is chosen
    // before the quest-alias overlays (stamped after spawn) and, on a save
    // load, the restored clock exist, so the first-tick confirmation may pick
    // a different package; reporting `None -> A` now would run A's
    // Begin/Change for a package the actor never ran. The first tick
    // (`last_evaluated_game_minute: None`) reports the confirmed winner. The
    // `(None, None)` call keeps the actor's `ActivePackages` row absent: entity
    // ids are never recycled (`World::spawn`, #372) and an unload retires its
    // rows through `retire_active_packages` (#5870), so a fresh actor finds
    // none unless a `restore_world` rewind of `next_entity` (save driver,
    // tests only) reissued an id.
    byroredux_scripting::report_package_transition(world, placement_root, None, None);
    world.insert(
        placement_root,
        AmbientPackageRuntime {
            package_candidates,
            active_package_form_id,
            actor_form_id: resolved.shell.form_id,
            // Force a first-tick confirmation after the cell loader installs
            // PACK, quest, and restored game-time resources.
            last_evaluated_game_minute: None,
            suspended_package: None,
        },
    );
    if let Some(behavior) = behavior {
        behavior.insert_at_spawn(world, placement_root);
    }
}

/// #6074 — make `package_form_id` `actor`'s running package now: the handover
/// `ambient_ai_package_system` performs on a change (clear the old procedure,
/// install the new one, record its id). Used by the stream-snapshot restore,
/// whose package — an alias overlay's or a script package's — is not what
/// spawn selected from the actor's own stack. `false`, with nothing touched,
/// when the package catalog does not hold the package (yet), the installer
/// would decline it, or the actor has no ambient runtime.
pub(crate) fn install_package_now(world: &World, actor: EntityId, package_form_id: u32) -> bool {
    let Some(actor_form_id) = world
        .get::<AmbientPackageRuntime>(actor)
        .map(|runtime| runtime.actor_form_id)
    else {
        return false;
    };
    let behavior = {
        // #7471 — a snapshot, as in the ambient pass: the installer reads world state below.
        let Some(registry) = world.try_resource::<PackageRegistry>().map(|registry| PackageRegistry::clone(&registry))
        else {
            return false;
        };
        let Some(package) = registry.package(package_form_id) else {
            return false;
        };
        if !selectable_by_installer(package, world) {
            return false;
        }
        let template = package
            .package_template_form_id
            .and_then(|form_id| registry.package(form_id))
            .unwrap_or(package);
        AmbientBehavior::from_package(package, template, actor_form_id, Some(actor), world)
    };
    clear_ambient_behavior(world, actor);
    if let Some(behavior) = behavior {
        behavior.insert_at_runtime(world, actor);
    }
    if let Some(mut query) = world.query_mut::<AmbientPackageRuntime>()
        && let Some(runtime) = query.get_mut(actor) {
            runtime.active_package_form_id = Some(package_form_id);
        }
    true
}

/// #4815 — re-seat every ambient package against the *restored* clock and
/// quest state, before a save load overlays the saved procedure columns.
///
/// The reload spawns NPCs while the outgoing session's `GameTimeRes` and
/// quest state are still live, so `apply_ai_package_behavior` picks each
/// winner against the wrong clock. Left alone, the first Update tick
/// re-selects against the restored clock, sees a different winner, and
/// `clear_ambient_behavior` deletes the `WanderState`/`TravelState`/
/// `Traveled`/`GuardState`/`PatrolState`/`Escorted` the delta overlay just
/// restored. Running the selection here instead installs the saved winner's
/// behavior first, so the overlay lands on it and the first tick finds no
/// change. It also stamps the evaluation minute, so that tick is gated out.
pub(crate) fn reseat_ambient_packages_after_restore(world: &World) {
    ambient_ai_package_system(world, 0.0);
}

/// Fallout's opening scripts give the player a PACK to play an authored idle.
/// The player capsule has its own mover and is outside the ambient NPC stack.
fn play_player_script_package_idle(world: &World) {
    use byroredux_scripting::papyrus_demo::PapyrusPlayerEntity;
    use byroredux_scripting::script_packages::{mark_running, script_package_of};
    use byroredux_scripting::{reported_package, report_package_transition, ActorCinematicState};

    let Some(player) = PapyrusPlayerEntity::get(world) else { return };
    let slot = script_package_of(world, player);
    let previous_id = reported_package(world, player).flatten();
    if slot.is_none() && previous_id.is_none() {
        return;
    }
    let Some(registry) = world.try_resource::<PackageRegistry>() else { return };
    let with_idle = |id| registry.package(id).filter(|package| {
        package.event_idles.begin.is_some() || package.event_idles.change.is_some()
    });
    let previous = previous_id.and_then(with_idle);
    let next = slot.and_then(|slot| with_idle(slot.package));
    let from = previous.map(|package| package.form_id);
    let to = next.map(|package| package.form_id);
    let starting = to.is_some() && slot.is_some_and(|slot| slot.running_secs.is_none());
    // VCG01 adds the same package twice to fire its OnChange idle. On a
    // handover the incoming OnBegin wins if both packages name a clip.
    let idle = if starting && from == to {
        next.and_then(|package| package.event_idles.change)
    } else if starting || to.is_none() {
        next.and_then(|package| package.event_idles.begin)
            .or_else(|| previous.and_then(|package| package.event_idles.change))
    } else {
        None
    };
    drop(registry);

    if let Some(idle) = idle
        && let Some(mut states) = world.query_mut::<ActorCinematicState>()
    {
        if let Some(state) = states.get_mut(player) {
            state.request_idle(idle);
        } else {
            let mut state = ActorCinematicState::default();
            state.request_idle(idle);
            states.insert(player, state);
        }
        log::debug!("player package idle: {from:08X?} -> {to:08X?}, IDLE {idle:08X}");
    }
    if from != to {
        // A running slot adopted after load or travel has already begun.
        let reported_from = if from.is_none() && !starting { to } else { from };
        report_package_transition(world, player, reported_from, to);
    }
    if starting {
        mark_running(world, player);
    }
}

/// M42.9 / #2652 — reevaluate ambient NPC package stacks.
///
/// Scheduled immediately before `scene_package_system`: this system observes
/// `EvaluatePackageRequest` but deliberately does not remove it, allowing the
/// SCEN runtime to consume the same request afterward. Schedule-only checks are
/// bounded to one evaluation per in-game minute per actor.
pub(crate) fn ambient_ai_package_system(world: &World, dt: f32) {
    // M47.3 — script packages (`AddScriptPackage`) lapse on their own clock and
    // end when a Travel completes. Both queue a re-evaluation for the actor, so
    // they reach `requested` below. Nearly always a no-op: the component is rare.
    byroredux_scripting::script_packages::tick_script_packages(world, dt);
    play_player_script_package_idle(world);
    for actor in byroredux_scripting::script_packages::running_script_package_actors(world) {
        if world.has::<Traveled>(actor) {
            byroredux_scripting::script_packages::finish_script_package(world, actor);
        }
    }
    // #5017 — an unconscious actor cannot move or pick packages. Tear down an
    // installed procedure (a no-op once suspended; the list is nearly always
    // empty) before the minute gate, so a knock-out takes effect this frame.
    // Waking leaves the reset evaluation clock, so selection resumes on the
    // next tick.
    let mut unconscious = Vec::new();
    byroredux_scripting::collect_unconscious(world, &mut unconscious);
    // A restrained actor (`SetRestrained`) cannot move either: it walks no package, as the unconscious
    // do, though unlike them it still talks, and on Skyrim+ fights where it stands (#7690).
    let mut restrained = Vec::new();
    byroredux_scripting::collect_restrained(world, &mut restrained);
    unconscious.extend(restrained);
    for &actor in &unconscious {
        suspend_ambient_behavior_for_combat(world, actor);
    }
    // #7852 — the actor the player is talking to picks no package until the conversation ends: a line's
    // script may drop the one it holds (a force-greet's `RemoveScriptPackage`), and the next must not walk it
    // out of the conversation. Nothing is torn down; its evaluation clock is left reset, so it picks again at
    // once when the conversation closes.
    let speaker = crate::systems::npc_dialogue::open_conversation_partner(world);
    if let Some(speaker) = speaker
        && let Some(mut runtimes) = world.query_mut::<AmbientPackageRuntime>()
        && let Some(runtime) = runtimes.get_mut(speaker)
    {
        runtime.last_evaluated_game_minute = None;
    }
    let game_hour = world
        .try_resource::<GameTimeRes>()
        .map(|time| time.hour)
        .unwrap_or(10.0);
    let minute = game_minute(game_hour);
    // #3353 — the minute gate below is the whole point of this system's cost
    // model ("one evaluation per in-game minute per actor"), so nothing
    // per-actor may be paid before it. Pass 1 reads only `Copy` fields under
    // the query — no `package_candidates` clone, and no per-entity
    // `Dead` / `EvaluatePackageRequest` lock. At the default `time_scale`
    // an in-game minute is 2 real seconds, so ~119 of every 120 frames must
    // fall straight through this pass.
    //
    // The explicit-request marker is one query pass instead of one
    // `world.has` per actor per frame. It is transient and rare, so the
    // collected set is nearly always empty; it is read first (and its
    // guard dropped) so the runtime scan below can build `due` directly —
    // no per-frame O(NPCs) intermediate Vec. The two query scopes never
    // overlap, preserving the TypeId-sorted lock-order invariant.
    let mut requested: Vec<EntityId> = world
        .query::<EvaluatePackageRequest>()
        .map(|query| query.iter().map(|(actor, _)| actor).collect())
        .unwrap_or_default();
    // #7291 — tell `scene_package_system`, which drains the request later in the frame, which
    // requests this pass read; one raised after it waits for the next pass instead of being lost.
    if let Some(mut seen) = world.try_resource_mut::<byroredux_scripting::package::AmbientPackageRequestsSeen>() {
        seen.0 = Some(requested.iter().copied().collect());
    }
    // #7243 — an explicit `EvaluatePackage` also ends the running package's Must Complete hold.
    // #8198 — the scene pass can drain the shared request while dialogue defers selection.
    // Keep the ambient-only release due until selection actually runs. An actor with no running
    // package has no hold to release, so discard its marker before any early return.
    let release_hold: Vec<EntityId> = world
        .query::<ReleasePackageHold>()
        .map(|query| query.iter().map(|(actor, _)| actor).collect())
        .unwrap_or_default();
    for &actor in &release_hold {
        let running = world.get::<AmbientPackageRuntime>(actor).is_some_and(|r| r.active_package_form_id.is_some());
        if !running || world.has::<Dead>(actor) {
            if let Some(mut releases) = world.query_mut::<ReleasePackageHold>() {
                releases.remove(actor);
            }
        } else if !requested.contains(&actor) {
            requested.push(actor);
        }
    }

    // Pass 2 — the gate. Only the survivors (usually none) go on to pay for a
    // `package_candidates` clone and a `Dead` lookup.
    let mut any_runtime = false;
    let mut due: Vec<EntityId> = Vec::new();
    if let Some(query) = world.query::<AmbientPackageRuntime>() {
        for (actor, runtime) in query.iter() {
            any_runtime = true;
            if requested.contains(&actor) || runtime.last_evaluated_game_minute != Some(minute) {
                due.push(actor);
            }
        }
    }
    if !any_runtime {
        return;
    }
    if m42_debug_enabled() {
        log::warn!("[m42-tick] minute={minute} due={}", due.len());
    }
    if due.is_empty() {
        return;
    }

    // Reject suspended actors before cloning their candidate stacks. Keep
    // the last evaluation minute untouched: combat clears it so ambient AI
    // resumes immediately when combat ends, even within the same minute.
    // Separate query scopes preserve the component lock-order invariant.
    if let Some(dead) = world.query::<Dead>() {
        due.retain(|&actor| dead.get(actor).is_none());
    }
    if let Some(combat) = world.query::<AiCombatState>() {
        due.retain(|&actor| combat.get(actor).is_none());
    }
    if let Some(greetings) = world.query::<crate::systems::forcegreet::ForceGreetDirective>() {
        due.retain(|&actor| !greetings.get(actor).is_some_and(|directive| directive.interrupts_package));
    }
    due.retain(|actor| !unconscious.contains(actor) && speaker != Some(*actor));
    // M43 — an actor in a random conversation is taken over by `conversation_hold_system` until it ends.
    if let Some(held) = world.query::<crate::systems::random_conversation::ConversationHold>() {
        due.retain(|&actor| held.get(actor).is_none());
    }
    if due.is_empty() {
        return;
    }

    // Pass 3 — clone the candidate stacks, for the due subset only. Done in
    // one query pass rather than a `world.get` per actor, and outside the
    // `Dead` / overlay lookups below so no two component locks are ever held
    // at once (the TypeId-sorted-acquisition invariant).
    let runtimes: Vec<(EntityId, AmbientPackageRuntime)> = world
        .query::<AmbientPackageRuntime>()
        .map(|query| {
            due.iter()
                .filter_map(|&actor| query.get(actor).map(|r| (actor, r.clone())))
                .collect()
        })
        .unwrap_or_default();

    // #7471 — a snapshot (the table is behind an `Arc`), so no registry guard is held while conditions are
    // evaluated: they read `QuestStageState`, and the VM native `GetTemplate` reads this registry while the quest
    // write guards are held.
    let Some(registry) = world.try_resource::<PackageRegistry>().map(|registry| PackageRegistry::clone(&registry))
    else {
        return;
    };
    let mut updates = Vec::new();
    // AIP-FLG-001: the Once Per Day packages that just won, noted after the selection loop.
    let mut newly_selected: Vec<(EntityId, u32, u32)> = Vec::new();
    for (actor, runtime) in runtimes {
        // QUST ALPC packages override the actor base's PKID stack for as
        // long as the alias remains filled. Stable source ordering avoids
        // depending on HashMap iteration when several quests overlay one
        // actor; authored order within each alias remains intact.
        let alias_overlays = world.get::<QuestAliasInjectedOverlays>(actor);
        let mut package_candidates = alias_overlays
            .map(|overlays| {
                let mut sources: Vec<_> = overlays.0.iter().collect();
                sources.sort_by_key(|((quest, alias), _)| (quest.0, *alias));
                sources
                    .into_iter()
                    .flat_map(|(_, injected)| injected.packages.iter().copied())
                    .collect::<Vec<_>>()
            })
            .unwrap_or_default();
        for &form_id in &runtime.package_candidates {
            if !package_candidates.contains(&form_id) {
                package_candidates.push(form_id);
            }
        }
        let packages: Vec<&PackRecord> = package_candidates
            .iter()
            .filter_map(|form_id| registry.package(*form_id))
            .collect();
        // Cell spawn can precede `populate_scene_runtime`. Do not erase the
        // valid spawn-time winner merely because the catalog is not ready yet.
        if packages.is_empty() && !package_candidates.is_empty() {
            continue;
        }
        let release = release_hold.contains(&actor)
            && world.query_mut::<ReleasePackageHold>().is_some_and(|mut releases| releases.remove(actor).is_some());
        // A script package "takes precedence over all other packages until it
        // is done" (GECK *AddScriptPackage*), so it skips the schedule and
        // condition scan. One the registry no longer holds falls back to the
        // actor's own stack, and so does a Dialogue package the installer
        // declines (Say-To, off-target, fail-open conditions): it would win,
        // install nothing and strip the actor's behaviour, and a Must-complete
        // one never lapses (#6051). The slot stays for the script to remove.
        let scripted = byroredux_scripting::script_packages::script_package_of(world, actor)
            .and_then(|slot| registry.package(slot.package))
            .filter(|package| selectable_by_installer(package, world));
        let active =
            scripted.or_else(|| {
                select_active_package(
                    world,
                    actor,
                    game_hour,
                    runtime.active_package_form_id,
                    runtime.suspended_package,
                    release,
                    packages.iter().copied(),
                )
            });
        let active_package_form_id = active.map(|package| package.form_id);
        if let Some(package) = active.filter(|package| Some(package.form_id) != runtime.active_package_form_id) {
            newly_selected.push((actor, package.package_flags, package.form_id));
        }
        let template = active.map(|package| {
            package
                .package_template_form_id
                .and_then(|form_id| registry.package(form_id))
                .unwrap_or(package)
        });
        let behavior = active
            .zip(template)
            .and_then(|(package, template)| AmbientBehavior::from_package(package, template, runtime.actor_form_id, Some(actor), world));
        // #7233 — a Skyrim+ package whose template carries a procedure tree.
        let tree = template.is_some_and(|template| !template.procedures.is_empty());
        // AIP-DX-002: the winner that installs nothing says why, once per (re)selection.
        let installs_nothing = behavior.is_none_or(|behavior| behavior.installs_nothing().is_some());
        if let Some(package) = active.filter(|package| installs_nothing && !package.is_find()) {
            log::debug!(
                "package decline: {:08X} {} procedure {} ({}): {}",
                package.form_id,
                package.editor_id,
                procedure_name(package),
                package.procedure_type,
                install_result(world, package, &registry, runtime.actor_form_id, Some(actor))
                    .trim_start_matches("declines: ")
            );
        }
        if m42_debug_enabled() {
            log::warn!(
                "[m42-eval] actor {actor} -> {:?}",
                active_package_form_id.map(|id| format!("{id:08X}"))
            );
        }
        updates.push((
            actor,
            active_package_form_id,
            behavior,
            active_package_form_id != runtime.active_package_form_id,
            tree,
        ));
    }
    for (actor, flags, package) in newly_selected {
        package_flags::note_selected(world, actor, flags, package);
    }

    for &(actor, active_id, behavior, changed, tree) in &updates {
        // M47.2 — the package fragments: the old package changed, the new
        // one began. #5864 — `from` is what was last REPORTED running, so the
        // first tick after spawn (nothing reported yet) reports `None -> A`
        // even when the winner is the one spawn stamped, and a package that
        // never began is never "changed". An unchanged, already-reported
        // winner is a no-op.
        let runtime_active = world
            .get::<AmbientPackageRuntime>(actor)
            .and_then(|runtime| runtime.active_package_form_id);
        let previous = byroredux_scripting::reported_package(world, actor).unwrap_or(runtime_active);
        byroredux_scripting::report_package_transition(world, actor, previous, active_id);
        if !changed {
            if tree {
                rerun_tree_leaf(world, actor, behavior);
            }
            // Already the running package: start the script package's clock.
            if byroredux_scripting::script_packages::script_package_of(world, actor)
                .is_some_and(|slot| Some(slot.package) == active_id)
            {
                byroredux_scripting::script_packages::mark_running(world, actor);
            }
            continue;
        }
        log::info!(
            "[m42-reselect] actor {actor} -> pack {:?}",
            active_id.map(|id| format!("{id:08X}"))
        );
        clear_ambient_behavior(world, actor);
        if let Some(behavior) = behavior {
            behavior.insert_at_runtime(world, actor);
        }
        record_tree_leaf(world, actor, tree.then_some(behavior));
        // Installed after the handover cleared the old procedure's markers, so a
        // stale `Traveled` cannot read as this package completing.
        if byroredux_scripting::script_packages::script_package_of(world, actor)
            .is_some_and(|slot| Some(slot.package) == active_id)
        {
            byroredux_scripting::script_packages::mark_running(world, actor);
        }
    }

    if let Some(mut query) = world.query_mut::<AmbientPackageRuntime>() {
        for (actor, active_package_form_id, _, _, _) in updates {
            if let Some(runtime) = query.get_mut(actor) {
                runtime.active_package_form_id = active_package_form_id;
                runtime.last_evaluated_game_minute = Some(minute);
                // #7696 — the reselect has happened: the resume allowance was for this one pass.
                runtime.suspended_package = None;
            }
        }
    }
}

/// #7233 — the leaf a running tree package installed (`None`: no leaf was valid when the tree ran). The CK runs a tree's
/// branch once and the whole package again when it completes (*Package Templates*, Branches: a Stacked branch "picks the
/// first valid branch or procedure ... After that, the stacked branch is considered complete"; "The package runs again
/// as long as it remains the top-most package"), so the leaf is kept while its procedure runs and the tree is walked
/// again only when that procedure reports done or nothing was installed. Session state on the actor, re-derived by the
/// first pass after a spawn; not saved.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct TreeLeafRun(Option<AmbientBehavior>);

impl Component for TreeLeafRun {
    type Storage = byroredux_core::ecs::SparseSetStorage<Self>;
}

/// Note what a (re)selected package installed: `Some(leaf)` for a tree package, `None` to forget a tree run when the
/// new winner is a flat package.
fn record_tree_leaf(world: &World, actor: EntityId, leaf: Option<Option<AmbientBehavior>>) {
    if let Some(mut runs) = world.query_mut::<TreeLeafRun>() {
        match leaf {
            Some(leaf) => {
                runs.insert(actor, TreeLeafRun(leaf));
            }
            None => {
                runs.remove(actor);
            }
        }
    }
}

/// Whether `leaf`'s procedure has reported done on `actor`: Travel arrived, Find's count met, UseWeapon's bursts fired.
/// The other procedures have no Done state.
fn tree_leaf_done(world: &World, actor: EntityId, leaf: AmbientBehavior) -> bool {
    match leaf {
        AmbientBehavior::Travel { .. } => world.has::<Traveled>(actor),
        AmbientBehavior::Find(_) => world.get::<FindProgress>(actor).is_some_and(|progress| progress.done),
        AmbientBehavior::UseWeapon(_) => {
            world.has::<byroredux_core::ecs::components::UseWeaponPackageStarted>(actor)
                && !world.has::<crate::systems::script_requests::UseWeaponRun>(actor)
        }
        _ => false,
    }
}

/// #7233 — the running tree package, still the winner, runs its tree again when its leaf is done or none was valid:
/// `chosen` is this pass's walk. A different leaf replaces the installed one; the same leaf stays as it is (a finished
/// Travel keeps standing at its destination rather than re-arriving every minute). A run spawn installed with no record
/// yet is adopted as it stands.
fn rerun_tree_leaf(world: &World, actor: EntityId, chosen: Option<AmbientBehavior>) {
    let installed = world.get::<TreeLeafRun>(actor).map(|run| run.0);
    let rerun = match installed {
        None => {
            record_tree_leaf(world, actor, Some(chosen));
            return;
        }
        Some(None) => chosen.is_some(),
        Some(Some(leaf)) => tree_leaf_done(world, actor, leaf) && chosen != Some(leaf),
    };
    if !rerun {
        return;
    }
    clear_ambient_behavior(world, actor);
    if let Some(leaf) = chosen {
        leaf.insert_at_runtime(world, actor);
    }
    record_tree_leaf(world, actor, Some(chosen));
}

#[cfg(test)]
mod tests {
    use super::*;
    use byroredux_plugin::equip::ResolvedNpc;
    use byroredux_plugin::esm::records::NpcRecord;
    use byroredux_core::ecs::components::wander::WanderPhase;
    use byroredux_core::math::Vec3;
    use byroredux_plugin::esm::records::condition::{
        ComparisonOp, Condition, ConditionValue, RunOn,
    };
    use byroredux_plugin::esm::records::misc::pack::{
        PackDataInput, PackLocation, PackProcedure, PackSchedule, PROCEDURE_DIALOGUE,
        PROCEDURE_EAT, PROCEDURE_GUARD, PROCEDURE_SANDBOX, PROCEDURE_SLEEP, PROCEDURE_TRAVEL,
        PROCEDURE_WANDER,
    };
    use byroredux_plugin::esm::records::{AliasInjectedData, SceneActionType};
    use byroredux_scripting::quest_stages::QuestStageState;
    use byroredux_scripting::{
        install_package_records, scene_package_system, QuestFormId, SceneEvent, SceneEventBatch,
        ScenePackageEvent, ScenePackageEventBatch, ScenePlayer,
    };

    fn register_runtime(world: &mut World, hour: f32) {
        byroredux_scripting::register(world);
        world.register::<AmbientPackageRuntime>();
        world.register::<TreeLeafRun>();
        world.register::<Dead>();
        world.register::<SandboxBehavior>();
        world.register::<Seated>();
        world.register::<WanderBehavior>();
        world.register::<WanderState>();
        world.register::<TravelBehavior>();
        world.register::<TravelState>();
        world.register::<Traveled>();
        world.register::<FollowBehavior>();
        world.register::<FollowState>();
        world.register::<EscortBehavior>();
        world.register::<EscortState>();
        world.register::<Escorted>();
        world.register::<GuardBehavior>();
        world.register::<GuardState>();
        world.register::<FleePackageBehavior>();
        world.register::<UseWeaponPackageBehavior>();
        world.register::<AmbushBehavior>();
        world.register::<FindPackageBehavior>();
        world.register::<FindProgress>();
        world.register::<UseWeaponPackageStarted>();
        world.register::<PatrolBehavior>();
        world.register::<PatrolState>();
        world.register::<EatBehavior>();
        world.register::<SleepBehavior>();
        world.register::<EatSleepState>();
        world.register::<crate::systems::forcegreet::ForceGreetDirective>();
        world.register::<NavPath>();
        world.insert_resource(QuestStageState::default());
        world.insert_resource(GameTimeRes::frozen_at(hour));
        world.insert_resource(SeatReservations::default());
    }

    fn pack(form_id: u32, procedure_type: u32, schedule: Option<PackSchedule>) -> PackRecord {
        PackRecord {
            form_id,
            procedure_type,
            schedule,
            ..Default::default()
        }
    }

    /// AIP-SCHED-003 — a zero-duration window stays unselectable and `pack.ambient` names why, whatever the
    /// procedure would otherwise have done.
    #[test]
    fn a_zero_duration_window_is_declined_as_unsourced() {
        let zero = PackSchedule { start_hour: Some(8), duration_minutes: 0, ..Default::default() };
        let window = PackSchedule { start_hour: Some(8), duration_minutes: 60, ..Default::default() };
        let mut world = World::new();
        world.init_resource::<PackageRegistry>();
        let registry = world.resource::<PackageRegistry>().clone();
        for procedure in [PROCEDURE_SANDBOX, PROCEDURE_TRAVEL, PROCEDURE_USE_WEAPON] {
            let declined = install_result(&world, &pack(0x1, procedure, Some(zero)), &registry, 0, None);
            assert!(declined.starts_with("declines: unsourced-semantics"), "{declined}");
            assert_ne!(
                install_result(&world, &pack(0x2, procedure, Some(window)), &registry, 0, None),
                declined,
                "an ordinary window is not declined for its schedule"
            );
        }
        // Any-time with no duration is a legitimate window (no start hour), not a zero-length one.
        let any_time = PackSchedule { start_hour: None, duration_minutes: 0, ..Default::default() };
        let result = install_result(&world, &pack(0x3, PROCEDURE_SANDBOX, Some(any_time)), &registry, 0, None);
        assert!(!result.contains("unsourced"), "{result}");
    }

    /// #6079 — the Primm Prospector Den patrol ships as MWF / TT / SS variants
    /// of one package that all pass the hour test; the first listed used to
    /// win every day. The game calendar's weekday now picks the variant.
    #[test]
    fn day_of_week_variants_select_by_the_game_calendar() {
        use byroredux_plugin::esm::reader::GameKind;
        use byroredux_plugin::esm::records::PackDays;

        let variant = |form_id: u32, days: PackDays| {
            pack(
                form_id,
                PROCEDURE_SANDBOX,
                Some(PackSchedule {
                    start_hour: Some(8),
                    duration_minutes: 4 * 60,
                    days,
                    ..Default::default()
                }),
            )
        };
        let packages = [
            variant(0x1, PackDays::MonWedFri),
            variant(0x2, PackDays::TueThu),
            variant(0x3, PackDays::Weekends),
        ];
        let mut world = World::new();
        // The weekday origin is whatever the loader put on the calendar (AIP-SCHED-004); the selection never
        // asks which game it is. `origin` resolves it from the master's facts the way the loader does.
        let origin = |world: &mut World, game, hedr, date| {
            let index = byroredux_plugin::esm::EsmIndex {
                weekday_origin: byroredux_plugin::esm::records::calendar::weekday_origin(game, hedr, date),
                ..Default::default()
            };
            byroredux_scripting::globals::install_calendar_origin(world, &index);
        };
        let actor = world.spawn();
        let winner = |world: &mut World, day: u64| {
            let mut time = GameTimeRes::frozen_at(9.0);
            time.day = day;
            world.insert_resource(time);
            select_active_package(world, actor, 9.0, None, None, false, packages.iter()).map(|p| p.form_id)
        };
        // No start date authored: day 0 falls on a Sunday.
        origin(&mut world, GameKind::Fallout3NV, 1.34, None);
        let week: Vec<_> = (0..7).map(|day| winner(&mut world, day)).collect();
        assert_eq!(
            week,
            [Some(3), Some(1), Some(2), Some(1), Some(2), Some(1), Some(3)],
            "Sun SS, Mon MWF, Tue TT, Wed MWF, Thu TT, Fri MWF, Sat SS"
        );
        assert_eq!(winner(&mut world, 7), Some(3), "the week repeats");

        // #6257 — Oblivion shares the enum; its calendar starts on Morndas,
        // so day 0 picks the MWF variant and day 6 (Sundas) the weekend one.
        origin(&mut world, GameKind::Oblivion, 0.8, None);
        let week: Vec<_> = (0..7).map(|day| winner(&mut world, day)).collect();
        assert_eq!(
            week,
            [Some(1), Some(2), Some(1), Some(2), Some(1), Some(3), Some(3)],
            "Mor MWF, Tir TT, Mid MWF, Tur TT, Fre MWF, Log SS, Sun SS"
        );

        // AIP-SCHED-001 (decision Q2) — Skyrim's day constraints are evaluated too: the launch master (HEDR
        // 0.94) starts on a Morndas like Oblivion, SE (1.71) on a Sundas like the Fallout default.
        origin(&mut world, GameKind::Skyrim, 0.94, None);
        let week: Vec<_> = (0..7).map(|day| winner(&mut world, day)).collect();
        assert_eq!(week, [Some(1), Some(2), Some(1), Some(2), Some(1), Some(3), Some(3)], "Skyrim LE");
        origin(&mut world, GameKind::Skyrim, 1.71, None);
        let week: Vec<_> = (0..7).map(|day| winner(&mut world, day)).collect();
        assert_eq!(week, [Some(3), Some(1), Some(2), Some(1), Some(2), Some(1), Some(3)], "Skyrim SE");

        // Fallout 4 / Starfield take the Gregorian weekday of the authored start date (2287-10-23, a Sunday).
        origin(&mut world, GameKind::Fallout4, 0.95, Some((2287.0, 9.0, 23.0)));
        assert_eq!(winner(&mut world, 1), Some(1), "Fallout 4: Monday");

        // A master that establishes no origin leaves the constraint unevaluated: the first listed package
        // wins every day.
        origin(&mut world, GameKind::Fallout76, 0.96, None);
        assert_eq!(winner(&mut world, 2), Some(1));
    }

    /// #6257 — an Oblivion package dated the Nth of the month (the
    /// `ImpExRequest02`..`27` family) runs on that day only, counted from the
    /// authored start date (27 Last Seed); off it the next package wins.
    #[test]
    fn dated_packages_select_by_the_oblivion_day_of_the_month() {
        use byroredux_plugin::esm::reader::GameKind;

        let dated = |form_id: u32, date: u8| {
            pack(
                form_id,
                PROCEDURE_SANDBOX,
                Some(PackSchedule {
                    start_hour: Some(12),
                    duration_minutes: 5 * 60,
                    date,
                    ..Default::default()
                }),
            )
        };
        let packages = [dated(0x2, 2), dated(0x1B, 27), dated(0xFF, 0)];
        let mut world = World::new();
        world.insert_resource(byroredux_scripting::ScriptGame(GameKind::Oblivion));
        world.insert_resource(byroredux_scripting::globals::GameClockGlobals {
            start_date: Some((433.0, 7.0, 27.0)),
            ..Default::default()
        });
        let actor = world.spawn();
        let winner = |world: &mut World, day: u64| {
            let mut time = GameTimeRes::frozen_at(13.0);
            time.day = day;
            world.insert_resource(time);
            select_active_package(world, actor, 13.0, None, None, false, packages.iter()).map(|p| p.form_id)
        };
        assert_eq!(winner(&mut world, 0), Some(0x1B), "27 Last Seed");
        assert_eq!(winner(&mut world, 1), Some(0xFF), "the 28th");
        assert_eq!(winner(&mut world, 6), Some(0x2), "2 Hearthfire (Last Seed has 31 days)");
        assert_eq!(winner(&mut world, 6 + 25), Some(0x1B), "27 Hearthfire");

        // Fallout authors no dates and has no established month table.
        world.insert_resource(byroredux_scripting::ScriptGame(GameKind::Fallout3NV));
        assert_eq!(winner(&mut world, 1), Some(0x2));
    }

    /// Real-data-shaped Skyrim+ type-19 template: a `Travel`-then-`Sandbox`
    /// tree, mirroring `Skyrim.esm`'s own `Sandbox` template (verified
    /// before this test was written; see `docs/engine/packal.md` §3). The
    /// `Sandbox` leaf's `data_input_indexes` name slot 0 (the shared
    /// Location every leaf in the tree travels to / sandboxes around).
    fn skyrim_sandbox_template(form_id: u32) -> PackRecord {
        PackRecord {
            form_id,
            procedures: vec![
                PackProcedure {
                    procedure_type: "Travel".to_owned(),
                    data_input_indexes: vec![0],
                    ..Default::default()
                },
                PackProcedure {
                    procedure_type: "Sandbox".to_owned(),
                    data_input_indexes: vec![0],
                    ..Default::default()
                },
            ],
            ..Default::default()
        }
    }

    /// A template *instance* — what an NPC's PKID list actually names.
    /// Carries no procedures of its own, just the template ref + concrete
    /// data-input values (slot 0 = the Location the template's leaves
    /// reference), mirroring `DefaultSandboxEditorLocation512`.
    fn skyrim_sandbox_instance(form_id: u32, template_form_id: u32, radius: i32) -> PackRecord {
        PackRecord {
            form_id,
            package_template_form_id: Some(template_form_id),
            data_inputs: vec![PackDataInput {
                index: 0,
                value_type: "Location".to_owned(),
                value: PackDataValue::Location(PackLocation {
                    location_type: 3,
                    target: PackLocationTarget::Other(0),
                    radius,
                }),
            }],
            ..Default::default()
        }
    }

    /// A single-leaf Skyrim+ Patrol template, mirroring the real master
    /// `Patrol` template (form 0x017723): one `"Patrol"` procedure with a
    /// `SingleRef` target input at slot 0 and a `Float` radius at slot 1
    /// (real per-NPC instances resolve slot 1 to 50.0–150.0; slot 0 is a
    /// route-anchor reference this v0 driver doesn't resolve).
    fn skyrim_patrol_template(form_id: u32) -> PackRecord {
        PackRecord {
            form_id,
            procedures: vec![PackProcedure {
                procedure_type: "Patrol".to_owned(),
                data_input_indexes: vec![1],
                ..Default::default()
            }],
            ..Default::default()
        }
    }

    /// A template *instance* — what an NPC's PKID list actually names.
    /// Slot 1 = the `Float` radius the template's `"Patrol"` leaf
    /// references, mirroring a real per-NPC Patrol package.
    fn skyrim_patrol_instance(form_id: u32, template_form_id: u32, radius: f32) -> PackRecord {
        PackRecord {
            form_id,
            package_template_form_id: Some(template_form_id),
            data_inputs: vec![PackDataInput {
                index: 1,
                value_type: "Float".to_owned(),
                value: PackDataValue::Float(radius),
            }],
            ..Default::default()
        }
    }

    /// #7233 — a running tree package keeps its leaf while the leaf's procedure runs, and walks the tree again when it
    /// reports done (the CK: the package "runs again as long as it remains the top-most package") or when no leaf was
    /// valid at install. A different leaf replaces the installed one; the same finished leaf is left standing.
    #[test]
    fn a_running_tree_package_reruns_its_tree_when_the_leaf_is_done() {
        let travel = AmbientBehavior::Travel { radius: Some(0.0), target_form_id: None, actor_form_id: 0xAA, location: EatSleepLocation::NearCurrentLocation };
        let wander = AmbientBehavior::Wander { wander_radius: Some(256.0), actor_form_id: 0xAA, location: EatSleepLocation::NearCurrentLocation };
        let mut world = World::new();
        register_runtime(&mut world, 12.0);
        let actor = world.spawn();
        travel.insert_at_runtime(&world, actor);
        record_tree_leaf(&world, actor, Some(Some(travel)));

        rerun_tree_leaf(&world, actor, Some(wander));
        assert!(world.has::<TravelBehavior>(actor), "the Travel leaf is still running: kept, whatever this walk picks");

        world.query_mut::<Traveled>().unwrap().insert(actor, Traveled);
        rerun_tree_leaf(&world, actor, Some(travel));
        assert!(world.has::<Traveled>(actor), "done, and the walk picks the same leaf: it stays standing, not re-arriving");

        rerun_tree_leaf(&world, actor, Some(wander));
        assert!(!world.has::<TravelBehavior>(actor) && !world.has::<Traveled>(actor), "done: the finished leaf goes");
        assert!(world.has::<WanderBehavior>(actor), "and the leaf this walk picked runs");
        assert_eq!(world.get::<TreeLeafRun>(actor).map(|run| *run), Some(TreeLeafRun(Some(wander))));

        // No leaf was valid at install: the next walk that finds one installs it.
        let idle = world.spawn();
        record_tree_leaf(&world, idle, Some(None));
        rerun_tree_leaf(&world, idle, None);
        assert!(!world.has::<WanderBehavior>(idle));
        rerun_tree_leaf(&world, idle, Some(wander));
        assert!(world.has::<WanderBehavior>(idle), "a leaf whose conditions now pass is installed");
    }

    fn setup_actor(hour: f32, packages: Vec<PackRecord>) -> (World, EntityId) {
        setup_actor_with_catalog(hour, packages, Vec::new())
    }

    /// Like [`setup_actor`], but `catalog_only` packages land in the package
    /// catalog (so `package_template_form_id` chasing can find them) without
    /// being listed on the actor's own PKID candidates — mirroring how a
    /// real Skyrim+ NPC's PKID list names a concrete template *instance* but
    /// never the type-19 template its procedure tree actually lives on.
    fn setup_actor_with_catalog(
        hour: f32,
        ai_packages: Vec<PackRecord>,
        catalog_only: Vec<PackRecord>,
    ) -> (World, EntityId) {
        let mut world = World::new();
        register_runtime(&mut world, hour);
        let actor = world.spawn();
        let candidates: Vec<u32> = ai_packages.iter().map(|package| package.form_id).collect();
        let npc = NpcRecord {
            form_id: 0xAA,
            ai_packages: candidates,
            ..Default::default()
        };
        let mut all_packages = ai_packages;
        all_packages.extend(catalog_only);
        let mut index = EsmIndex::default();
        for package in all_packages.iter().cloned() {
            index.packages.insert(package.form_id, package);
        }
        apply_ai_package_behavior(&mut world, actor, &ResolvedNpc::resolve(&npc, &index), &index);
        install_package_records(&mut world, all_packages);
        ambient_ai_package_system(&world, 0.0);
        (world, actor)
    }

    /// #5376 — the three decline gates on the ambient Dialogue arm:
    /// a fail-open conditions pass, a non-player PTDT reference, and a
    /// Say-To dialogue type must each leave the bridge uninstalled
    /// (the console door keeps installing unconditionally — it is the
    /// drivable installer, not an ambient behavior).
    #[test]
    fn dialogue_ambient_install_declines_unmodeled_offtarget_sayto() {
        use byroredux_plugin::esm::records::condition::{
            ComparisonOp, Condition, ConditionValue,
        };
        use byroredux_plugin::esm::records::misc::pack::PackTarget;

        // Fn 79 (GetQuestVariable — the corpus's dominant blocker, 59 of the
        // 60 FNV bases) is modeled only on the pre-Papyrus games; this world
        // names no game, so it passes as fail-open: the fail-open SELECTS the
        // package (it is the first eligible) but the bridge must not install.
        let mut unmodeled = pack(0x600, PROCEDURE_DIALOGUE, None);
        unmodeled.conditions = vec![Condition {
            function_index: 79,
            comparator: ComparisonOp::Eq,
            comparand: ConditionValue::Literal(0.0),
            ..Default::default()
        }];
        let (world, actor) = setup_actor(12.0, vec![unmodeled]);
        assert!(
            !world.has::<crate::systems::forcegreet::ForceGreetDirective>(actor),
            "a fail-open conditions pass must not arm the player-facing bridge"
        );

        // A PTDT naming a non-player reference (the FO3 shape: 179 of
        // 365 Dialogue refs target another reference).
        let mut offtarget = pack(0x601, PROCEDURE_DIALOGUE, None);
        offtarget.target = Some(PackTarget {
            target_type: 0,
            target: PackTargetKind::SpecificReference(0x000E_27FC),
            count_or_distance: 0,
        });
        let (world, actor) =
            setup_actor(12.0, vec![offtarget, pack(0x604, PROCEDURE_SANDBOX, None)]);
        assert!(
            !world.has::<crate::systems::forcegreet::ForceGreetDirective>(actor),
            "a package targeting another reference must not force a player conversation"
        );
        assert!(
            world.has::<byroredux_core::ecs::components::SandboxBehavior>(actor),
            "selection skips the fully-modeled off-target Dialogue package"
        );

        // Say-To (dialogue_type 1): one spoken line, no menu.
        let mut say_to = pack(0x602, PROCEDURE_DIALOGUE, None);
        say_to.dialogue_type = 1;
        let (world, actor) = setup_actor(12.0, vec![say_to, pack(0x605, PROCEDURE_SANDBOX, None)]);
        assert!(
            !world.has::<crate::systems::forcegreet::ForceGreetDirective>(actor),
            "a Say-To package is a spoken line, not a player conversation"
        );
        assert!(
            world.has::<byroredux_core::ecs::components::SandboxBehavior>(actor),
            "selection skips the fully-modeled Say-To Dialogue package"
        );

        // #5499 — the decline is now a *selection* decision: a fail-open
        // Dialogue package above a runnable package no longer starves the
        // whole stack. The dominant corpus shape (fn 79 GetQuestVariable
        // heads over a Sandbox/Eat/Sleep fallback) ran nothing at all.
        let mut starving = pack(0x610, PROCEDURE_DIALOGUE, None);
        starving.conditions = vec![Condition {
            function_index: 79,
            comparator: ComparisonOp::Eq,
            comparand: ConditionValue::Literal(0.0),
            ..Default::default()
        }];
        let fallback = pack(0x611, PROCEDURE_SANDBOX, None);
        let (world, actor) = setup_actor(12.0, vec![starving, fallback]);
        assert!(
            world.has::<byroredux_core::ecs::components::SandboxBehavior>(actor),
            "the scan must continue past a fail-open Dialogue decline to the \
             scheduled Sandbox below it (#5499)"
        );
        assert!(
            !world.has::<crate::systems::forcegreet::ForceGreetDirective>(actor),
            "the declined Dialogue still installs nothing"
        );

        // The player reference (0x14) still installs.
        let mut player_targeted = pack(0x603, PROCEDURE_DIALOGUE, None);
        player_targeted.target = Some(PackTarget {
            target_type: 0,
            target: PackTargetKind::SpecificReference(0x0000_0014),
            count_or_distance: 0,
        });
        let (world, actor) = setup_actor(12.0, vec![player_targeted]);
        assert!(
            world.has::<crate::systems::forcegreet::ForceGreetDirective>(actor),
            "a player-targeted modeled Conversation still installs"
        );
    }

    /// M42 — the three newly wired procedures install their runtimes
    /// from ambient selection: Eat/Sleep their walk-then-seat behaviors,
    /// Dialogue the #5367 force-greet bridge carrying the package's
    /// authored `PKDD` topic (generic greeting when none). A schedule
    /// handover away from a Dialogue package must consume the bridge so
    /// the actor does not keep approaching the player under its next
    /// procedure.
    #[test]
    fn eat_sleep_dialogue_procedures_install_and_hand_over() {
        let (world, actor) = setup_actor(12.0, vec![pack(0x300, PROCEDURE_EAT, None)]);
        assert!(
            world.has::<EatBehavior>(actor),
            "an active Eat package installs the walk-then-seat behavior"
        );
        let (world, actor) = setup_actor(23.0, vec![pack(0x400, PROCEDURE_SLEEP, None)]);
        assert!(world.has::<SleepBehavior>(actor));

        let mut dialogue = pack(0x500, PROCEDURE_DIALOGUE, None);
        dialogue.dialogue_topic = Some(0xC8);
        let (world, actor) = setup_actor(12.0, vec![dialogue]);
        assert_eq!(
            world
                .get::<crate::systems::forcegreet::ForceGreetDirective>(actor)
                .map(|directive| directive.topic),
            Some(Some(0xC8)),
            "an active Dialogue package installs the force-greet bridge \
             with the package's PKDD topic"
        );

        // Handover: the Dialogue window (8-10) gives way to a Sandbox
        // package (10-12) at the minute boundary — the bridge is
        // consumed, the next behavior installs.
        let mut dialogue_scheduled = pack(
            0x500,
            PROCEDURE_DIALOGUE,
            Some(PackSchedule {
                start_hour: Some(8),
                duration_minutes: 2 * 60,
                ..Default::default()
            }),
        );
        dialogue_scheduled.dialogue_topic = Some(0xC8);
        let sandbox = pack(
            0x100,
            PROCEDURE_SANDBOX,
            Some(PackSchedule {
                start_hour: Some(10),
                duration_minutes: 2 * 60,
                ..Default::default()
            }),
        );
        let (mut world, actor) = setup_actor(9.0, vec![dialogue_scheduled, sandbox]);
        assert!(world.has::<crate::systems::forcegreet::ForceGreetDirective>(actor));
        world.insert_resource(GameTimeRes::frozen_at(11.0));
        // Clear the minute stamp so the minute gate re-runs this actor
        // (the game-minute boundary does this naturally).
        {
            let mut runtimes = world.query_mut::<AmbientPackageRuntime>().unwrap();
            runtimes.get_mut(actor).unwrap().last_evaluated_game_minute = None;
        }
        ambient_ai_package_system(&world, 0.0);
        assert!(
            !world.has::<crate::systems::forcegreet::ForceGreetDirective>(actor),
            "the package handover consumes the force-greet bridge"
        );
        assert!(world.has::<SandboxBehavior>(actor));
    }

    /// #6087 — a script package present at the re-seat is confirmed as
    /// the winner directly (a first-tick confirmation), so the markers
    /// the save overlay restores afterwards survive the next minute and
    /// no scheduled→script transition fires for an actor that was
    /// already running the script package. Pre-fix the drain ran the
    /// re-seat before the ScriptPackage column landed, and the next
    /// minute's tick treated the overlaid package as a *change*:
    /// `clear_ambient_behavior` deleted the freshly restored
    /// `TravelState`/`Traveled` (both ride the same clear) and a
    /// spurious fragment fired. Pinned together with the drain-order
    /// source scan (`post_reload_drain_steps_keep_their_order`).
    #[test]
    fn script_package_at_the_reseat_keeps_the_restored_markers() {
        use byroredux_core::math::Vec3;
        use byroredux_scripting::script_packages::ScriptPackage;

        let sandbox = pack(0x100, PROCEDURE_SANDBOX, None);
        let script_travel = pack(0x77, PROCEDURE_TRAVEL, None);
        let (mut world, actor) = setup_actor(10.0, vec![sandbox, script_travel]);
        assert!(
            world.has::<SandboxBehavior>(actor),
            "the scheduled winner installs at spawn"
        );

        // The #6087 drain order: the ScriptPackage pre-seat runs BEFORE
        // the re-seat, so the re-seat's confirmation selects it.
        world.insert(
            actor,
            ScriptPackage { package: 0x77, constrained: false, running_secs: None },
        );
        {
            let mut runtimes = world.query_mut::<AmbientPackageRuntime>().unwrap();
            runtimes.get_mut(actor).unwrap().last_evaluated_game_minute = None;
        }
        ambient_ai_package_system(&world, 0.0);
        assert_eq!(
            byroredux_scripting::reported_package(&world, actor),
            Some(Some(0x77)),
            "the confirmation names the script package, not the schedule"
        );

        // The overlay then lands its restored procedure state on the
        // confirmed winner.
        world.insert(actor, TravelState { destination: Vec3::ZERO });

        // The next in-game minute: still the script package — no change,
        // no clear, the restored marker survives.
        world.resource_mut::<GameTimeRes>().set_hour(10.1);
        {
            let mut runtimes = world.query_mut::<AmbientPackageRuntime>().unwrap();
            runtimes.get_mut(actor).unwrap().last_evaluated_game_minute = None;
        }
        ambient_ai_package_system(&world, 0.0);
        assert!(
            world.has::<TravelState>(actor),
            "the overlay's restored marker survives the next minute"
        );
        assert_eq!(
            byroredux_scripting::reported_package(&world, actor),
            Some(Some(0x77)),
            "no scheduled->script transition fired for the running package"
        );
    }

    #[test]
    fn schedule_boundary_replaces_behavior_and_releases_seat_claim() {
        let sandbox = pack(
            0x100,
            PROCEDURE_SANDBOX,
            Some(PackSchedule {
                start_hour: Some(8),
                duration_minutes: 12 * 60,
                ..Default::default()
            }),
        );
        let travel = pack(
            0x200,
            PROCEDURE_TRAVEL,
            Some(PackSchedule {
                start_hour: Some(20),
                duration_minutes: 2 * 60,
                ..Default::default()
            }),
        );
        let (world, actor) = setup_actor(10.0, vec![sandbox, travel]);
        assert!(world.has::<SandboxBehavior>(actor));

        let furniture = 700;
        world.query_mut::<Seated>().unwrap().insert(
            actor,
            Seated {
                furniture,
                animation_restore: Default::default(),
            },
        );
        world
            .resource_mut::<SeatReservations>()
            .0
            .insert((furniture, 0), actor);
        world.resource_mut::<GameTimeRes>().set_hour(21.0);

        ambient_ai_package_system(&world, 0.0);

        assert!(!world.has::<SandboxBehavior>(actor));
        assert!(!world.has::<Seated>(actor));
        assert!(world.has::<TravelBehavior>(actor));
        assert!(world.resource::<SeatReservations>().0.is_empty());
        assert_eq!(
            world
                .get::<AmbientPackageRuntime>(actor)
                .unwrap()
                .active_package_form_id,
            Some(0x200)
        );
    }

    /// #4815 — the audit probe `audit_probe_saved_travel_progress_depends_
    /// on_live_clock`, kept as the regression. A save load spawns at the
    /// live hour, restores the saved hour, then overlays the saved procedure
    /// state. With the re-seat between the restore and the overlay, the
    /// saved `Traveled` survives the first tick; without it (the control
    /// arm) the first tick sees a package change and clears it.
    #[test]
    fn save_load_reseat_keeps_overlaid_procedure_state_across_clocks() {
        let packages = || {
            vec![
                pack(
                    0x100,
                    PROCEDURE_SANDBOX,
                    Some(PackSchedule {
                        start_hour: Some(8),
                        duration_minutes: 12 * 60,
                        ..Default::default()
                    }),
                ),
                pack(
                    0x200,
                    PROCEDURE_TRAVEL,
                    Some(PackSchedule {
                        start_hour: Some(20),
                        duration_minutes: 2 * 60,
                        ..Default::default()
                    }),
                ),
            ]
        };
        for reseat in [true, false] {
            // Spawned against the live session's 10:00 clock.
            let (world, actor) = setup_actor(10.0, packages());
            assert!(world.has::<SandboxBehavior>(actor));
            // restore_resources installs the saved 21:00 clock.
            world.resource_mut::<GameTimeRes>().set_hour(21.0);
            if reseat {
                reseat_ambient_packages_after_restore(&world);
            }
            // apply_deltas overlays the saved procedure state.
            world.query_mut::<Traveled>().unwrap().insert(actor, Traveled);
            // First Update tick.
            ambient_ai_package_system(&world, 0.0);
            assert_eq!(
                world.has::<Traveled>(actor),
                reseat,
                "reseat={reseat}: the saved Traveled must survive only with the re-seat"
            );
            if reseat {
                assert!(world.has::<TravelBehavior>(actor));
            }
        }
    }

    /// Find (procedure 0): a reference, a base object or a classifiable object
    /// type, searched for in the `PLDT` area; anything else, and a fail-open
    /// condition list, is declined.
    #[test]
    fn a_find_package_installs_only_what_the_runtime_can_hunt() {
        use byroredux_core::ecs::components::{EatSleepLocation, FindActorClass, FindItemKind, FindTarget};
        use byroredux_plugin::esm::records::condition::{ComparisonOp, Condition, ConditionValue};
        use byroredux_plugin::esm::records::misc::pack::PROCEDURE_FIND;
        use byroredux_plugin::esm::records::PackTarget;

        let finding = |form_id, target_type, kind, count| {
            let mut package = pack(form_id, PROCEDURE_FIND, None);
            package.target = Some(PackTarget { target_type, target: kind, count_or_distance: count });
            package.location = Some(PackLocation {
                location_type: 2,
                target: PackLocationTarget::Other(0),
                radius: 1000,
            });
            package
        };
        let installed_in = |game, mut package: PackRecord| {
            // The plugin decode translates the object type through the game's own enum (AIP-FIND-006); this
            // fixture builds the record by hand, so it does what the decode does.
            if let Some(PackTarget { target_type: 2, target: PackTargetKind::Other(raw), .. }) = package.target {
                package.object_class = PackObjectClass::from_object_type(game, raw);
            }
            let (mut world, actor) = setup_actor(10.0, vec![package]);
            world.insert_resource(crate::cell_loader::LoadedCellIndex(std::sync::Arc::new(EsmIndex {
                game,
                ..Default::default()
            })));
            // The behavior is chosen at spawn and again at each re-evaluation;
            // the index is in place by the time the second one runs.
            world.query_mut::<EvaluatePackageRequest>().unwrap().insert(actor, EvaluatePackageRequest);
            ambient_ai_package_system(&world, 0.0);
            world.get::<FindPackageBehavior>(actor).map(|behavior| *behavior)
        };
        let installed = |package: PackRecord| installed_in(byroredux_plugin::esm::reader::GameKind::Fallout3NV, package);

        // FNV `FFER08FindFoodDog`: a base object, count 1, a 1000 area.
        assert_eq!(
            installed(finding(0x100, 1, PackTargetKind::ObjectId(0x5001), 1)),
            Some(FindPackageBehavior {
                target: FindTarget::Base(0x5001),
                count: 1,
                area: EatSleepLocation::NearCurrentLocation,
                area_radius: 1000.0,
            })
        );
        // FNV `VCrGeckoFindFood`: object type 18, count 2.
        let food = installed(finding(0x101, 2, PackTargetKind::Other(18), 2)).expect("food installs");
        assert_eq!((food.target, food.count), (FindTarget::Kind(FindItemKind::Food), 2));
        // FNV `DefaultFindPlayerPackage`: the player.
        let player = installed(finding(0x102, 0, PackTargetKind::SpecificReference(0x14), 0)).expect("the player");
        assert_eq!((player.target, player.count), (FindTarget::Reference(0x14), 1));

        // AIP-FIND-006: Oblivion numbers the object types differently (18 is Keys there, not Food), and its
        // own table installs through the same driver: no game check lives in `find_decision`.
        let oblivion = byroredux_plugin::esm::reader::GameKind::Oblivion;
        for (object_type, expected) in [
            (2, FindTarget::Kind(FindItemKind::Apparatus)),
            (4, FindTarget::Kind(FindItemKind::Book)),
            (6, FindTarget::Kind(FindItemKind::Container)),
            (8, FindTarget::Kind(FindItemKind::Ingredient)),
            (10, FindTarget::Kind(FindItemKind::Misc)),
            (11, FindTarget::Kind(FindItemKind::Flora)),
            (12, FindTarget::Kind(FindItemKind::Furniture)),
            (13, FindTarget::Kind(FindItemKind::Weapon)),
            (14, FindTarget::Kind(FindItemKind::Ammo)),
            (15, FindTarget::Actors(FindActorClass::Npcs)),
            (16, FindTarget::Actors(FindActorClass::Creatures)),
            (18, FindTarget::Kind(FindItemKind::Key)),
            (19, FindTarget::Kind(FindItemKind::Alchemy)),
            (20, FindTarget::Kind(FindItemKind::Food)),
        ] {
            let behavior = installed_in(oblivion, finding(0x10A, 2, PackTargetKind::Other(object_type), 2))
                .unwrap_or_else(|| panic!("Oblivion object type {object_type} installs"));
            assert_eq!((behavior.target, behavior.count), (expected, 2), "Oblivion object type {object_type}");
        }
        // The Oblivion types with no classifier decline: Armor / Clothing share one item kind, Soul Gems are no
        // item record, Activators / Doors / Lights are not searched, and the weapon and spell classes wait.
        for unsupported in [0, 1, 3, 5, 7, 9, 17, 21, 22, 23, 24, 25, 26, 35, 99] {
            assert_eq!(
                installed_in(oblivion, finding(0x10B, 2, PackTargetKind::Other(unsupported), 1)),
                None,
                "Oblivion object type {unsupported} is not searched for"
            );
        }
        // A game with no object-type table declines the same way, by the raw number.
        assert_eq!(
            installed_in(
                byroredux_plugin::esm::reader::GameKind::Skyrim,
                finding(0x10C, 2, PackTargetKind::Other(18), 1)
            ),
            None
        );
        // AIP-FIND-001..004: flora, furniture, the actor classes and the item classes install.
        for (object_type, expected) in [
            (10, FindTarget::Kind(FindItemKind::Flora)),
            (11, FindTarget::Kind(FindItemKind::Furniture)),
            (12, FindTarget::Kind(FindItemKind::Weapon)),
            (14, FindTarget::Actors(FindActorClass::Npcs)),
            (15, FindTarget::Actors(FindActorClass::Creatures)),
            (28, FindTarget::Actors(FindActorClass::Any)),
            (29, FindTarget::Actors(FindActorClass::Any)),
            (16, FindTarget::Kind(FindItemKind::Key)),
        ] {
            let behavior = installed(finding(0x103, 2, PackTargetKind::Other(object_type), 1))
                .unwrap_or_else(|| panic!("object type {object_type} installs"));
            assert_eq!(behavior.target, expected, "object type {object_type}");
        }
        // AIP-FIND-005: the types with no runtime (None, Activators, Containers, Doors, Lights, the weapon
        // sub-classes whose labels are unsettled, Actor Effects, and a number outside the enum) decline.
        for unsupported in [0, 1, 5, 6, 8, 21, 22, 23, 24, 27, 77] {
            assert_eq!(
                installed(finding(0x106, 2, PackTargetKind::Other(unsupported), 1)),
                None,
                "object type {unsupported} is not searched for"
            );
        }
        // A fail-open conditions pass must not send the actor hunting, nor shadow the next package.
        let mut unmodeled = finding(0x104, 1, PackTargetKind::ObjectId(0x5001), 1);
        unmodeled.conditions = vec![Condition {
            function_index: 79,
            comparator: ComparisonOp::Eq,
            comparand: ConditionValue::Literal(0.0),
            ..Default::default()
        }];
        assert_eq!(installed(unmodeled.clone()), None);
        let (world, actor) = setup_actor(10.0, vec![unmodeled, pack(0x105, PROCEDURE_GUARD, None)]);
        assert!(world.has::<GuardBehavior>(actor), "the lower package still wins");
    }

    /// AIP-FIND-005 / AIP-DX-002 -- a declined Find names the reason, with the raw object-type number.
    #[test]
    fn a_declined_find_names_its_reason() {
        use byroredux_plugin::esm::records::misc::pack::PROCEDURE_FIND;
        use byroredux_plugin::esm::records::PackTarget;

        let mut package = pack(0x110, PROCEDURE_FIND, None);
        package.target = Some(PackTarget { target_type: 2, target: PackTargetKind::Other(8), count_or_distance: 1 });
        let mut world = World::new();
        world.insert_resource(crate::cell_loader::LoadedCellIndex(std::sync::Arc::new(EsmIndex {
            game: byroredux_plugin::esm::reader::GameKind::Fallout3NV,
            ..Default::default()
        })));
        assert_eq!(find_decision(&package, &world), Err(FindDecline::UnsupportedObjectType(8)));
        assert_eq!(FindDecline::UnsupportedObjectType(8).reason(), "unsupported-object-type 8");
        package.target = None;
        assert_eq!(find_decision(&package, &world), Err(FindDecline::NoTarget));
        // The decode's translation, not the driver's, tells the games apart (AIP-FIND-006).
        use byroredux_plugin::esm::reader::GameKind::{Fallout3NV, Oblivion};
        assert_eq!(PackObjectClass::from_object_type(Fallout3NV, 18), Some(PackObjectClass::Food));
        assert_eq!(PackObjectClass::from_object_type(Oblivion, 18), Some(PackObjectClass::Key));
        assert_eq!(PackObjectClass::from_object_type(Fallout3NV, 4), None, "Clothing has no classifier yet");
    }

    /// AIP-DX-001 -- the explanation lists the actor's packages in priority order with the schedule, the
    /// conditions and the installer's answer, and flags the winner.
    #[test]
    fn the_package_explanation_lists_each_package_with_its_install_result() {
        use byroredux_plugin::esm::records::misc::pack::PROCEDURE_FIND;
        use byroredux_plugin::esm::records::PackTarget;

        let mut declined = pack(0x201, PROCEDURE_FIND, None);
        declined.target = Some(PackTarget { target_type: 2, target: PackTargetKind::Other(8), count_or_distance: 1 });
        let (mut world, actor) = setup_actor(10.0, vec![declined, pack(0x202, PROCEDURE_GUARD, None)]);
        world.insert_resource(crate::cell_loader::LoadedCellIndex(std::sync::Arc::new(EsmIndex {
            game: byroredux_plugin::esm::reader::GameKind::Fallout3NV,
            ..Default::default()
        })));
        let rows = explain_ambient_packages(&world, actor).expect("an ambient actor");
        assert_eq!(rows.iter().map(|r| r.form_id).collect::<Vec<_>>(), vec![0x201, 0x202]);
        assert_eq!(rows[0].procedure, "Find");
        assert_eq!(rows[0].result, "declines: unsupported-object-type 8");
        assert!(rows[0].schedule_open && rows[0].conditions_pass && rows[0].conditions_modelled);
        assert!(rows[0].kept.is_none() && rows[0].blocked_hours.is_none(), "an unflagged package shows neither");
        assert!(!rows[0].winner, "the declined Find did not win");
        assert!(rows[1].winner, "the Guard package behind it did: {rows:?}");
        assert_eq!(rows[1].result, "installs");
    }

    /// AIP-CAST-004 -- FO3/FNV procedure 11 has no runtime and says why.
    #[test]
    fn procedure_11_declines_as_unsourced() {
        let (mut world, actor) = setup_actor(10.0, vec![pack(0x301, 11, None)]);
        world.insert_resource(crate::cell_loader::LoadedCellIndex(std::sync::Arc::new(EsmIndex::default())));
        let rows = explain_ambient_packages(&world, actor).expect("an ambient actor");
        assert_eq!(rows[0].result, "declines: unsourced-semantics");
        assert!(world.get::<GuardBehavior>(actor).is_none());
    }

    /// UseItemAt (procedure 8) is furniture use in the vanilla data: it takes
    /// Eat's walk-and-sit runtime at its `PLDT` location.
    #[test]
    fn a_use_item_at_package_walks_to_its_location_and_sits() {
        use byroredux_core::ecs::components::{EatBehavior, EatSleepLocation};
        use byroredux_plugin::esm::records::misc::pack::PROCEDURE_USE_ITEM_AT;

        // FNV `PrimmNashStool`: near a reference, radius 0.
        let mut sit = pack(0x100, PROCEDURE_USE_ITEM_AT, None);
        sit.location = Some(PackLocation {
            location_type: 0,
            target: PackLocationTarget::NearReference(0x000A_23CF),
            radius: 0,
        });
        let (world, actor) = setup_actor(10.0, vec![sit]);
        assert_eq!(
            world.get::<EatBehavior>(actor).map(|behavior| (behavior.location, behavior.radius)),
            Some((EatSleepLocation::NearReference(0x000A_23CF), None))
        );
    }

    /// A Travel package to Near Current Location (`PLDT` type 2) has arrived
    /// where the actor stands — FNV `SunnySmilesStayAtCurrentLocation` — so it
    /// installs a zero radius, not the hash-picked point around the actor
    /// that walked Sunny out of her trigger; a reference destination keeps
    /// its authored radius.
    #[test]
    fn a_travel_to_the_current_or_editor_location_stays_where_it_is() {
        use byroredux_plugin::esm::records::misc::pack::PROCEDURE_TRAVEL;
        let mut stay = pack(0x100, PROCEDURE_TRAVEL, None);
        stay.location = Some(PackLocation { location_type: 2, target: PackLocationTarget::Other(0), radius: 0 });
        let (world, actor) = setup_actor(10.0, vec![stay]);
        let behavior = world.get::<TravelBehavior>(actor).map(|behavior| *behavior).expect("Travel installs");
        assert_eq!((behavior.radius, behavior.target_form_id), (Some(0.0), None));
        assert!(!behavior.near_editor_location, "Near Current Location centres on the actor");

        // Near Editor Location with no radius (Oblivion `CGBladesWaitToMove`) stays too; one
        // with a radius keeps it, as the walk's v0 pick area.
        let mut wait = pack(0x300, PROCEDURE_TRAVEL, None);
        wait.location = Some(PackLocation { location_type: 3, target: PackLocationTarget::Other(0), radius: 0 });
        let (world, actor) = setup_actor(10.0, vec![wait]);
        let behavior = world.get::<TravelBehavior>(actor).map(|behavior| *behavior).expect("Travel installs");
        assert_eq!((behavior.radius, behavior.target_form_id), (Some(0.0), None));
        assert!(behavior.near_editor_location, "#7225: the stay is at the editor placement, not where the actor stands");
        let mut near = pack(0x400, PROCEDURE_TRAVEL, None);
        near.location = Some(PackLocation { location_type: 3, target: PackLocationTarget::Other(0), radius: 256 });
        let (world, actor) = setup_actor(10.0, vec![near]);
        let behavior = world.get::<TravelBehavior>(actor).map(|behavior| *behavior).expect("Travel installs");
        assert_eq!(behavior.radius, Some(256.0));
        assert!(behavior.near_editor_location, "#7225: Oblivion `HorseGoHome`'s shape");
        // A Near Editor Location Wander homes on the placement as well (#7225).
        let mut roam = pack(0x500, byroredux_plugin::esm::records::misc::pack::PROCEDURE_WANDER, None);
        roam.location = Some(PackLocation { location_type: 3, target: PackLocationTarget::Other(0), radius: 512 });
        let (world, actor) = setup_actor(10.0, vec![roam]);
        let wander = world.get::<WanderBehavior>(actor).map(|behavior| *behavior).expect("Wander installs");
        assert!(wander.near_editor_location);

        let mut go = pack(0x200, PROCEDURE_TRAVEL, None);
        go.location = Some(PackLocation { location_type: 0, target: PackLocationTarget::NearReference(0x10_A201), radius: 128 });
        let (world, actor) = setup_actor(10.0, vec![go]);
        let behavior = world.get::<TravelBehavior>(actor).map(|behavior| *behavior).expect("Travel installs");
        assert_eq!((behavior.radius, behavior.target_form_id), (Some(128.0), Some(0x10_A201)));
        assert!(!behavior.near_editor_location);
    }

    /// #7254 — a Guard or Ambush package whose `PLDT` is Near Editor Location carries the flag that makes
    /// `guard_system` anchor on the actor's `EditorPlacement` (67 FalloutNV.esm Guard and 15 Ambush packages);
    /// Near Current Location and a reference do not.
    #[test]
    fn a_near_editor_location_guard_or_ambush_anchors_on_the_editor_placement() {
        use byroredux_plugin::esm::records::misc::pack::{PROCEDURE_AMBUSH, PROCEDURE_GUARD};
        let flag = |procedure: u32, location: PackLocation| {
            let mut package = pack(0x100, procedure, None);
            package.location = Some(location);
            let (world, actor) = setup_actor(10.0, vec![package]);
            world.get::<GuardBehavior>(actor).expect("Guard's runtime installs").near_editor_location
        };
        let editor = PackLocation { location_type: 3, target: PackLocationTarget::Other(0), radius: 400 };
        let current = PackLocation { location_type: 2, target: PackLocationTarget::Other(0), radius: 400 };
        let reference = PackLocation { location_type: 0, target: PackLocationTarget::NearReference(0x10_A201), radius: 128 };
        assert!(flag(PROCEDURE_GUARD, editor), "Guard at the editor location");
        assert!(!flag(PROCEDURE_GUARD, current));
        assert!(!flag(PROCEDURE_GUARD, reference));
        assert!(flag(PROCEDURE_AMBUSH, editor), "Ambush waits on Guard's runtime");
    }

    /// #7262 — a Near Editor Location Sandbox carries the flag its seat search centres by.
    #[test]
    fn a_near_editor_location_sandbox_carries_the_flag() {
        use byroredux_plugin::esm::records::misc::pack::PROCEDURE_SANDBOX;
        let install = |procedure: u32, location: PackLocation| {
            let mut package = pack(0x100, procedure, None);
            package.location = Some(location);
            setup_actor(10.0, vec![package])
        };
        let editor = PackLocation { location_type: 3, target: PackLocationTarget::Other(0), radius: 400 };
        let current = PackLocation { location_type: 2, target: PackLocationTarget::Other(0), radius: 400 };
        let sandbox = |location| {
            let (world, actor) = install(PROCEDURE_SANDBOX, location);
            *world.get::<SandboxBehavior>(actor).expect("Sandbox installs")
        };
        assert_eq!(sandbox(editor), SandboxBehavior { search_radius: Some(400.0), near_editor_location: true });
        assert!(!sandbox(current).near_editor_location);
    }

    /// Ambush (procedure 9): wait on Guard's runtime at `PLDT`, gate the
    /// fight on `PLD2`; a handover to another package removes the gate.
    #[test]
    fn an_ambush_package_installs_a_guard_wait_and_a_zone_gate() {
        use byroredux_core::ecs::components::EatSleepLocation;
        use byroredux_plugin::esm::records::misc::pack::PROCEDURE_AMBUSH;

        // FNV `DefaultAmbushPackage1024Hide`: wait near the editor location
        // (256), the ambush location a 1024 radius around the linked ref.
        let mut ambush = pack(0x100, PROCEDURE_AMBUSH, None);
        ambush.location = Some(PackLocation { location_type: 3, target: PackLocationTarget::Other(0), radius: 256 });
        ambush.location2 = Some(PackLocation { location_type: 6, target: PackLocationTarget::LinkedReference(0), radius: 1024 });
        let (world, actor) = setup_actor(10.0, vec![ambush]);
        assert_eq!(
            world.get::<AmbushBehavior>(actor).map(|behavior| *behavior),
            Some(AmbushBehavior {
                zone: EatSleepLocation::NearLinkedReference(0),
                zone_radius: 1024.0,
                target_form_id: None,
            })
        );
        let guard = world.get::<GuardBehavior>(actor).map(|behavior| *behavior).expect("the wait runs on Guard");
        assert_eq!((guard.anchor_form_id, guard.radius), (None, Some(256.0)));

        // A named wait reference and target (FNV `BMRoadBlock1AmbushPackage`).
        let mut named = pack(0x200, PROCEDURE_AMBUSH, None);
        named.location = Some(PackLocation { location_type: 0, target: PackLocationTarget::NearReference(0xE_79CE), radius: 800 });
        named.location2 = Some(PackLocation { location_type: 0, target: PackLocationTarget::NearReference(0xE_84B9), radius: 0 });
        named.target = Some(byroredux_plugin::esm::records::PackTarget {
            target_type: 0,
            target: PackTargetKind::SpecificReference(0xE_686E),
            count_or_distance: 0,
        });
        let (world, actor) = setup_actor(10.0, vec![named]);
        let gate = world.get::<AmbushBehavior>(actor).map(|behavior| *behavior).unwrap();
        assert_eq!(gate.zone, EatSleepLocation::NearReference(0xE_84B9));
        assert_eq!((gate.zone_radius, gate.target_form_id), (0.0, Some(0xE_686E)), "radius 0 gates nothing");
        assert_eq!(world.get::<GuardBehavior>(actor).map(|b| b.anchor_form_id), Some(Some(0xE_79CE)));

        // Handover: a conditioned Ambush gives way and takes both parts with it.
        let mut gated = pack(0x300, PROCEDURE_AMBUSH, None);
        gated.location2 = Some(PackLocation { location_type: 3, target: PackLocationTarget::Other(0), radius: 512 });
        gated.conditions.push(Condition {
            function_index: 58,
            comparator: ComparisonOp::Eq,
            comparand: ConditionValue::Literal(10.0),
            param_1: 0x900,
            run_on: RunOn::Subject,
            ..Default::default()
        });
        let wander = pack(0x400, PROCEDURE_WANDER, None);
        let (world, actor) = setup_actor(10.0, vec![gated, wander]);
        assert!(world.has::<WanderBehavior>(actor) && !world.has::<AmbushBehavior>(actor));
        world.resource_mut::<QuestStageState>().set_stage(QuestFormId(0x900), 10);
        world.query_mut::<EvaluatePackageRequest>().unwrap().insert(actor, EvaluatePackageRequest);
        ambient_ai_package_system(&world, 0.0);
        assert!(world.has::<AmbushBehavior>(actor) && world.has::<GuardBehavior>(actor));
        assert!(!world.has::<WanderBehavior>(actor));
    }

    /// Accompany (procedure 7) authors Follow's data - a `PTDT` reference and
    /// a distance - and runs on the Follow runtime.
    #[test]
    fn an_accompany_package_runs_as_a_follow() {
        use byroredux_plugin::esm::records::misc::pack::{PackTarget, PROCEDURE_ACCOMPANY};

        // FNV `VFSKingsPatrol01FollowerPackage`: a specific reference, 50 units.
        let mut accompany = pack(0x100, PROCEDURE_ACCOMPANY, None);
        accompany.target = Some(PackTarget {
            target_type: 0,
            target: PackTargetKind::SpecificReference(0x000E_73A0),
            count_or_distance: 50,
        });
        let (world, actor) = setup_actor(10.0, vec![accompany]);
        assert_eq!(
            world.get::<FollowBehavior>(actor).map(|behavior| *behavior),
            Some(FollowBehavior {
                target_form_id: Some(0x000E_73A0),
                follow_distance: Some(50.0),
            })
        );
    }

    /// UseWeapon (procedure 16): `PTDT` is the weapon, `PTD2` the target and
    /// `PKW3` the fire pattern; a package the runtime cannot honour is not
    /// installed and does not get selected over a lower one.
    #[test]
    fn a_use_weapon_package_installs_only_what_the_runtime_can_honour() {
        use byroredux_plugin::esm::records::condition::{ComparisonOp, Condition, ConditionValue};
        use byroredux_plugin::esm::records::misc::pack::{PackTarget, PackUseWeapon, PROCEDURE_USE_WEAPON};

        let target = |target_type, target| PackTarget { target_type, target, count_or_distance: 0 };
        let shooting = |form_id| {
            let mut package = pack(form_id, PROCEDURE_USE_WEAPON, None);
            package.target = Some(target(1, PackTargetKind::ObjectId(0x0017_24F2)));
            package.target2 = Some(target(0, PackTargetKind::SpecificReference(0x14)));
            package.use_weapon = Some(PackUseWeapon {
                flags: PackUseWeapon::DO_NO_DAMAGE,
                volley_fire: true,
                repeat_fire: false,
                bursts: 3,
                volley_min: 3,
                volley_max: 8,
                ..Default::default()
            });
            package
        };
        let installed = |package: PackRecord| {
            let (world, actor) = setup_actor(10.0, vec![package]);
            world.get::<UseWeaponPackageBehavior>(actor).map(|behavior| *behavior)
        };

        // Volley range 3..=8 -> 6 shots (the midpoint, rounded up).
        assert_eq!(
            installed(shooting(0x100)),
            Some(UseWeaponPackageBehavior {
                weapon_form_id: 0x0017_24F2,
                target_form_id: 0x14,
                bursts: Some(3),
                volley_shots: 6,
                harmless: true,
                place: None,
                target_place: None,
                always_hit: false,
                hold_fire_when_blocked: false,
                crouch_to_reload: false,
                pause_secs: 0.0,
            })
        );

        let mut repeat = shooting(0x101);
        repeat.use_weapon = Some(PackUseWeapon { repeat_fire: true, ..repeat.use_weapon.unwrap() });
        let repeat = installed(repeat).expect("repeat fire installs");
        assert_eq!(repeat.bursts, None, "repeat fire never finishes");

        // A weapon class (PTDT type 2), a target-less package and a fail-open
        // condition list are all declined.
        let mut by_class = shooting(0x102);
        by_class.target = Some(target(2, PackTargetKind::Other(0x16)));
        assert!(installed(by_class).is_some(), "class 22 (Weapons: Melee) installs as the actor's own melee weapon");
        let mut into_the_air = shooting(0x103);
        into_the_air.target2 = None;
        // (AIP-UW-007: a package with no PTD2 installs and fires along the actor's facing; see
        // `a_use_weapon_package_authors_its_options` for the data.)
        assert!(installed(into_the_air).is_some(), "no target: fires along the facing");
        let mut unmodeled = shooting(0x104);
        unmodeled.conditions = vec![Condition {
            function_index: 79,
            comparator: ComparisonOp::Eq,
            comparand: ConditionValue::Literal(0.0),
            ..Default::default()
        }];
        assert_eq!(installed(unmodeled.clone()), None, "a fail-open pass must not arm the shooter");

        // ... and a declined UseWeapon package does not shadow the next one.
        let (world, actor) = setup_actor(10.0, vec![unmodeled, pack(0x105, PROCEDURE_GUARD, None)]);
        assert!(world.has::<GuardBehavior>(actor), "the lower package still wins");
    }

    /// AIP-UW-002..005 / -007 -- the package's own options reach the behavior: the `PLD2` target location,
    /// Always Hit, Hold Fire When Blocked, the midpoint of the `PKW3` pause, and a missing `PTD2` as a shot along
    /// the actor's facing.
    #[test]
    fn a_use_weapon_package_authors_its_options() {
        use byroredux_plugin::esm::records::misc::pack::{PackTarget, PackUseWeapon, PROCEDURE_USE_WEAPON};
        let world = World::new();
        let package = |flags: u32, pause: (f32, f32), target2: bool, location2: bool| {
            let mut package = pack(0x300, PROCEDURE_USE_WEAPON, None);
            package.target = Some(PackTarget {
                target_type: 1,
                target: PackTargetKind::ObjectId(0x0017_24F2),
                count_or_distance: 0,
            });
            if target2 {
                package.target2 = Some(PackTarget {
                    target_type: 0,
                    target: PackTargetKind::SpecificReference(0x14),
                    count_or_distance: 0,
                });
            }
            if location2 {
                package.location2 = Some(PackLocation {
                    location_type: 0,
                    target: PackLocationTarget::NearReference(0x0004_0000),
                    radius: 300,
                });
            }
            package.use_weapon = Some(PackUseWeapon {
                flags,
                volley_fire: true,
                bursts: 2,
                volley_min: 2,
                volley_max: 4,
                pause_min: pause.0,
                pause_max: pause.1,
                ..Default::default()
            });
            package
        };

        let full = use_weapon_decision(
            &package(
                PackUseWeapon::ALWAYS_HIT | PackUseWeapon::HOLD_FIRE_WHEN_BLOCKED | PackUseWeapon::CROUCH_TO_RELOAD,
                (2.0, 6.0),
                true,
                true,
            ),
            &world,
        )
        .expect("installs");
        assert!(full.always_hit && full.hold_fire_when_blocked && full.crouch_to_reload);
        assert_eq!(full.pause_secs, 4.0, "the midpoint of 2..6");
        assert_eq!(
            full.target_place,
            Some((byroredux_core::ecs::components::EatSleepLocation::NearReference(0x0004_0000), 300.0))
        );

        let plain = use_weapon_decision(&package(0, (2.0, 6.0), true, false), &world).expect("installs");
        assert!(
            !plain.always_hit && !plain.hold_fire_when_blocked && !plain.crouch_to_reload,
            "flags off when unauthored"
        );
        assert_eq!(plain.target_place, None);

        // AIP-UW-007: no PTD2 at all fires along the facing; a PTD2 that is not a reference still declines.
        let facing = use_weapon_decision(&package(0, (2.0, 6.0), false, false), &world).expect("installs");
        assert_eq!(facing.target_form_id, byroredux_core::ecs::components::USE_FACING_DIRECTION);
        let mut by_type = package(0, (2.0, 6.0), true, false);
        by_type.target2 = Some(PackTarget { target_type: 1, target: PackTargetKind::Other(5), count_or_distance: 0 });
        assert_eq!(use_weapon_decision(&by_type, &world), Err(UseWeaponDecline::NoTarget));

        // A garbage authored pause reads as no pause, never as a negative or non-finite wait.
        let bad = use_weapon_decision(&package(0, (f32::NAN, 1.0), true, false), &world).expect("installs");
        assert_eq!(bad.pause_secs, 0.0);
    }

    /// AIP-UW-008 / -009 -- object type 12 installs as the actor's own weapon; 21-23 decline as unsourced and
    /// other object types as unsupported.
    #[test]
    fn a_use_weapon_class_installs_or_declines_with_its_reason() {
        use byroredux_plugin::esm::records::misc::pack::{PackTarget, PackUseWeapon, PROCEDURE_USE_WEAPON};
        let shooting = |object_type| {
            let mut package = pack(0x120, PROCEDURE_USE_WEAPON, None);
            package.target = Some(PackTarget { target_type: 2, target: PackTargetKind::Other(object_type), count_or_distance: 1 });
            package.target2 = Some(PackTarget {
                target_type: 0,
                target: PackTargetKind::SpecificReference(0x14),
                count_or_distance: 0,
            });
            package.use_weapon = Some(PackUseWeapon { bursts: 1, ..Default::default() });
            package
        };
        let world = World::new();
        let own = use_weapon_decision(&shooting(12), &world).expect("type 12 installs");
        assert_eq!(own.weapon_form_id, byroredux_core::ecs::components::USE_ACTORS_OWN_WEAPON);
        let melee = use_weapon_decision(&shooting(22), &world).expect("type 22 installs (decision Q1)");
        assert_eq!(melee.weapon_form_id, byroredux_core::ecs::components::USE_ACTORS_OWN_MELEE_WEAPON);
        for class in [21, 23] {
            let decline = use_weapon_decision(&shooting(class), &world).unwrap_err();
            assert_eq!(decline, UseWeaponDecline::UnsourcedSemantics(class));
            assert!(decline.reason().starts_with("unsourced-semantics"));
        }
        assert_eq!(use_weapon_decision(&shooting(5), &world), Err(UseWeaponDecline::UnsupportedObjectType(5)));
    }

    /// FleeNotCombat (procedure 10): `PTDT` becomes the threat and its
    /// distance the minimum to keep, `PLDT` a `NearReference` the refuge; a
    /// later package handover removes the marker.
    #[test]
    fn a_flee_not_combat_package_installs_its_threat_distance_and_refuge() {
        use byroredux_plugin::esm::records::misc::pack::PROCEDURE_FLEE_NOT_COMBAT;
        use byroredux_plugin::esm::records::{PackLocation, PackTarget};

        // FNV `VFSFreesideThugFleeFromPlayerPackage`: the player, 1500 units.
        let mut from_player = pack(0x100, PROCEDURE_FLEE_NOT_COMBAT, None);
        from_player.target = Some(PackTarget {
            target_type: 0,
            target: PackTargetKind::SpecificReference(0x14),
            count_or_distance: 1500,
        });
        // FNV `JacobstownNightkinFlee`: flee to a reference.
        let mut to_refuge = pack(0x200, PROCEDURE_FLEE_NOT_COMBAT, None);
        to_refuge.location = Some(PackLocation {
            location_type: 0,
            target: PackLocationTarget::NearReference(0x0013_F711),
            radius: 512,
        });
        let flee = |package: PackRecord| {
            let (world, actor) = setup_actor(10.0, vec![package]);
            world.get::<FleePackageBehavior>(actor).map(|behavior| *behavior)
        };
        assert_eq!(
            flee(from_player),
            Some(FleePackageBehavior {
                threat_form_id: Some(0x14),
                min_distance: Some(1500.0),
                refuge_form_id: None,
            })
        );
        assert_eq!(
            flee(to_refuge),
            Some(FleePackageBehavior {
                threat_form_id: None,
                min_distance: None,
                refuge_form_id: Some(0x0013_F711),
            })
        );

        // A gated Flee loses to the next package, and the marker goes.
        let mut gated = pack(0x300, PROCEDURE_FLEE_NOT_COMBAT, None);
        gated.conditions.push(Condition {
            function_index: 58,
            comparator: ComparisonOp::Eq,
            comparand: ConditionValue::Literal(10.0),
            param_1: 0x900,
            run_on: RunOn::Subject,
            ..Default::default()
        });
        let wander = pack(0x400, PROCEDURE_WANDER, None);
        let (world, actor) = setup_actor(10.0, vec![gated, wander]);
        assert!(world.has::<WanderBehavior>(actor) && !world.has::<FleePackageBehavior>(actor));
        world.resource_mut::<QuestStageState>().set_stage(QuestFormId(0x900), 10);
        world.query_mut::<EvaluatePackageRequest>().unwrap().insert(actor, EvaluatePackageRequest);
        ambient_ai_package_system(&world, 0.0);
        assert!(world.has::<FleePackageBehavior>(actor), "the gate opened, Flee wins");
        assert!(!world.has::<WanderBehavior>(actor));
    }

    /// #6468 — FleeNotCombat and Ambush take the actor over, so a condition list the evaluator
    /// cannot fully model (FNV fn 79 `GetQuestVariable`, the #5376 example) declines the package
    /// instead of passing fail-open; the next package still wins.
    #[test]
    fn flee_and_ambush_are_declined_on_a_fail_open_condition_pass() {
        use byroredux_core::ecs::components::AmbushBehavior;
        use byroredux_plugin::esm::records::misc::pack::{PROCEDURE_AMBUSH, PROCEDURE_FLEE_NOT_COMBAT};

        for procedure in [PROCEDURE_FLEE_NOT_COMBAT, PROCEDURE_AMBUSH] {
            let mut unmodeled = pack(0x100, procedure, None);
            unmodeled.conditions = vec![Condition {
                function_index: 79,
                comparator: ComparisonOp::Eq,
                comparand: ConditionValue::Literal(0.0),
                ..Default::default()
            }];
            let (world, actor) = setup_actor(10.0, vec![unmodeled.clone(), pack(0x200, PROCEDURE_GUARD, None)]);
            assert!(
                !world.has::<FleePackageBehavior>(actor) && !world.has::<AmbushBehavior>(actor),
                "procedure {procedure}: an unmodelled gate must not install"
            );
            assert!(world.has::<GuardBehavior>(actor), "procedure {procedure}: the lower package still wins");
            // Selection agrees with the installer, so a declined package cannot win and install nothing.
            assert!(!selectable_by_installer(&unmodeled, &world), "procedure {procedure}: not selectable");
            assert!(selectable_by_installer(&pack(0x300, procedure, None), &world), "procedure {procedure}: modelled is");
        }
    }

    #[test]
    fn evaluate_package_reselects_after_quest_stage_change() {
        const QUEST: u32 = 0x900;
        let mut gated_wander = pack(0x100, PROCEDURE_WANDER, None);
        gated_wander.conditions.push(Condition {
            function_index: 58,
            comparator: ComparisonOp::Eq,
            comparand: ConditionValue::Literal(10.0),
            param_1: QUEST,
            run_on: RunOn::Subject,
            ..Default::default()
        });
        let guard = pack(0x200, PROCEDURE_GUARD, None);
        let (world, actor) = setup_actor(10.0, vec![gated_wander, guard]);
        assert!(world.has::<GuardBehavior>(actor));

        world
            .resource_mut::<QuestStageState>()
            .set_stage(QuestFormId(QUEST), 10);
        world
            .query_mut::<EvaluatePackageRequest>()
            .unwrap()
            .insert(actor, EvaluatePackageRequest);
        // #7471 — the VM native `GetTemplate` reads the registry while the quest write guards are held. Recording
        // that order makes the lock-order detector fail a pass that evaluates conditions under a registry guard.
        {
            let _stages = world.resource_mut::<QuestStageState>();
            let _registry = world.resource::<PackageRegistry>();
        }

        ambient_ai_package_system(&world, 0.0);
        assert!(explain_ambient_packages(&world, actor).is_some_and(|rows| rows[0].conditions_pass));

        assert!(world.has::<WanderBehavior>(actor));
        assert!(!world.has::<GuardBehavior>(actor));
        assert!(
            world.has::<EvaluatePackageRequest>(actor),
            "ambient evaluation must leave the request for the SCEN consumer"
        );
    }

    /// Fallout 4's Encounter Manager sleep package (`EMSystemLinkToSleepPackage`) is gated on `HasLinkedRef(0x66510) ==
    /// 1`. Unreadable, that term passed for every actor, so a raider with no sleep link won a package the tree
    /// declines and stood idle instead of running the package behind it. Readable, the package is refuted for the
    /// unlinked actor, which falls through, and still selected for the actor the placement linked.
    #[test]
    fn a_package_gated_on_a_linked_ref_wins_only_for_the_linked_actor() {
        use byroredux_core::ecs::components::FormIdComponent;
        use byroredux_core::form_id::{FormIdPair, FormIdPool, LocalFormId, PluginId};

        const SLEEP_LINK: u32 = 0x0006_6510;
        const ACTOR_REF: u32 = 0x0007_5337;
        const BED: u32 = 0x0001_9A01;
        let mut gated = pack(0x100, PROCEDURE_GUARD, None);
        gated.conditions.push(Condition {
            function_index: 362,
            comparator: ComparisonOp::Eq,
            comparand: ConditionValue::Literal(1.0),
            param_1: SLEEP_LINK,
            run_on: RunOn::Subject,
            ..Default::default()
        });
        let (mut world, actor) = setup_actor(10.0, vec![gated, pack(0x200, PROCEDURE_WANDER, None)]);
        world.insert_resource(byroredux_scripting::ScriptGame(byroredux_plugin::esm::reader::GameKind::Fallout4));
        assert!(world.has::<WanderBehavior>(actor), "no link: the gated package is refuted");
        assert!(!world.has::<GuardBehavior>(actor));

        let mut pool = FormIdPool::new();
        let id = pool.intern(FormIdPair { plugin: PluginId::from_filename("Fallout4.esm"), local: LocalFormId(ACTOR_REF) });
        world.insert_resource(pool);
        world.insert(actor, FormIdComponent(id));
        world.insert(
            actor,
            byroredux_scripting::SceneAliasCandidate {
                reference_form_id: ACTOR_REF,
                linked_refs: vec![(SLEEP_LINK, BED)],
                ..Default::default()
            },
        );
        world.query_mut::<EvaluatePackageRequest>().unwrap().insert(actor, EvaluatePackageRequest);
        ambient_ai_package_system(&world, 0.0);
        assert!(world.has::<GuardBehavior>(actor), "linked: the gated package wins");
        assert!(!world.has::<WanderBehavior>(actor));
    }

    /// #5448 — the `BYRO_M42_DEBUG` probe sits ahead of the due-set early-out,
    /// so it runs every frame; an environ scan per frame is the cost. The
    /// variable may be read from exactly one place — the `OnceLock` helper.
    #[test]
    fn m42_debug_env_is_read_once_not_per_frame() {
        let prod = byroredux_core::source_scan::production_text(include_str!("ai_package.rs"));
        assert_eq!(
            prod.matches("var_os(\"BYRO_M42_DEBUG\")").count(),
            1,
            "the env var must be read only inside `m42_debug_enabled` (#5448)"
        );
        let helper = prod
            .split("fn m42_debug_enabled")
            .nth(1)
            .and_then(|rest| rest.split("\nfn ").next())
            .expect("m42_debug_enabled helper");
        assert!(helper.contains("OnceLock"), "the read must be cached");
    }

    /// #3353 — the minute gate must be reached before any per-actor work.
    /// `setup_actor` already ran one evaluation, stamping
    /// `last_evaluated_game_minute`; a second call at the same game hour must
    /// therefore short-circuit even when a re-evaluation *would* pick a new
    /// winner. Pre-fix every actor's candidate `Vec` was heap-cloned, and its
    /// `Dead` / `EvaluatePackageRequest` locks taken, before this point — on
    /// ~119 of every 120 frames at the default `time_scale`.
    #[test]
    fn second_evaluation_in_the_same_game_minute_is_gated_out() {
        let (mut world, actor) = setup_actor(10.0, vec![pack(0x100, PROCEDURE_WANDER, None)]);
        assert!(world.has::<WanderBehavior>(actor));
        let stamped = world
            .get::<AmbientPackageRuntime>(actor)
            .unwrap()
            .last_evaluated_game_minute;
        assert!(stamped.is_some(), "setup must have stamped the minute");

        // Overlay a package that would win outright on a fresh evaluation.
        install_package_records(&mut world, [pack(0x200, PROCEDURE_TRAVEL, None)]);
        let mut injected = AliasInjectedData::default();
        injected.packages.push(0x200);
        world.insert(
            actor,
            QuestAliasInjectedOverlays([((QuestFormId(0x900), 1), injected)].into_iter().collect()),
        );

        ambient_ai_package_system(&world, 0.0);

        assert!(
            world.has::<WanderBehavior>(actor),
            "the minute gate must suppress re-selection (#3353)"
        );
        assert!(!world.has::<TravelBehavior>(actor));
        assert_eq!(
            world
                .get::<AmbientPackageRuntime>(actor)
                .unwrap()
                .active_package_form_id,
            Some(0x100)
        );

        // …and an explicit request still gets through the same gate.
        world
            .query_mut::<EvaluatePackageRequest>()
            .unwrap()
            .insert(actor, EvaluatePackageRequest);
        ambient_ai_package_system(&world, 0.0);
        assert!(
            world.has::<TravelBehavior>(actor),
            "EvaluatePackageRequest must bypass the minute gate (#3353)"
        );
        assert!(!world.has::<WanderBehavior>(actor));
    }

    /// #7243 — an explicit `EvaluatePackage` ends a Must Complete package with no Done state that is holding
    /// past its window (GECK *EvaluatePackage*: "EVP will still drop that package and force a reevaluation of
    /// the package list"). A re-evaluation the actor's own package state queues keeps the hold (#7224).
    #[test]
    fn an_explicit_evaluate_package_ends_a_must_complete_hold() {
        use crate::npc_spawn::package_flags::PKDT_MUST_COMPLETE;
        use byroredux_scripting::package::request_package_evaluation;
        let morning = PackSchedule { start_hour: Some(8), duration_minutes: 4 * 60, ..Default::default() };
        let sleep = PackRecord { package_flags: PKDT_MUST_COMPLETE, ..pack(0x100, PROCEDURE_SLEEP, Some(morning)) };
        let (world, actor) = setup_actor(9.0, vec![sleep, pack(0x200, PROCEDURE_WANDER, None)]);
        let running = |world: &World| world.get::<AmbientPackageRuntime>(actor).unwrap().active_package_form_id;
        assert_eq!(running(&world), Some(0x100), "the sleep wins inside its window");

        // 14:00: the window has closed, and the hold keeps the sleep, on the minute tick and on a queued
        // (non-EVP) re-evaluation alike.
        world.resource_mut::<GameTimeRes>().hour = 14.0;
        ambient_ai_package_system(&world, 0.0);
        assert_eq!(running(&world), Some(0x100), "held past its window");
        // What `queue_package_evaluation` raises for a script package added, removed or lapsed: the request alone.
        world.query_mut::<EvaluatePackageRequest>().unwrap().insert(actor, EvaluatePackageRequest);
        ambient_ai_package_system(&world, 0.0);
        assert_eq!(running(&world), Some(0x100), "a queued re-evaluation keeps the hold");

        assert!(request_package_evaluation(&world, actor));
        ambient_ai_package_system(&world, 0.0);
        assert_eq!(running(&world), Some(0x200), "EVP drops the held package");
        assert!(world.has::<WanderBehavior>(actor));
        assert!(!world.has::<ReleasePackageHold>(actor), "the release marker is taken by the pass that read it");
    }

    /// #8198 — scene cleanup and the speaker's next ambient selection can be several frames apart.
    #[test]
    fn evaluate_package_releases_the_speakers_hold_when_dialogue_ends() {
        use crate::npc_spawn::package_flags::PKDT_MUST_COMPLETE;
        use crate::systems::random_conversation::{ConversationHold, HoldPhase};
        use byroredux_scripting::package::{request_package_evaluation, AmbientPackageRequestsSeen};
        use byroredux_scripting::DialogueSurfaceState;

        let morning = PackSchedule { start_hour: Some(8), duration_minutes: 4 * 60, ..Default::default() };
        let guard = PackRecord { package_flags: PKDT_MUST_COMPLETE, ..pack(0x100, PROCEDURE_GUARD, Some(morning)) };
        let (mut world, actor) = setup_actor(9.0, vec![guard, pack(0x200, PROCEDURE_WANDER, None)]);
        world.init_resource::<AmbientPackageRequestsSeen>();
        world.resource_mut::<GameTimeRes>().hour = 14.0;
        ambient_ai_package_system(&world, 0.0);
        assert_eq!(active_package(&world, actor), Some(0x100), "held past its window");

        world.insert_resource(DialogueSurfaceState { npc: Some(actor), ..Default::default() });
        assert!(request_package_evaluation(&world, actor));
        for _ in 0..2 {
            ambient_ai_package_system(&world, 0.0);
            byroredux_scripting::scene_package_system(&world, 0.0);
            assert_eq!(active_package(&world, actor), Some(0x100), "no mid-dialogue handover");
            assert!(!world.has::<EvaluatePackageRequest>(actor), "the scene consumed its request");
            assert!(world.has::<ReleasePackageHold>(actor), "the speaker still needs the release");
        }

        world.resource_mut::<DialogueSurfaceState>().npc = None;
        // A second hold after dialogue can still delay that first selection.
        let partner = world.spawn();
        world.insert(actor, ConversationHold { partner, initiator: false, phase: HoldPhase::Waiting(0.0) });
        ambient_ai_package_system(&world, 0.0);
        assert!(world.has::<ReleasePackageHold>(actor));
        assert_eq!(active_package(&world, actor), Some(0x100));
        world.remove::<ConversationHold>(actor);
        ambient_ai_package_system(&world, 0.0);
        assert_eq!(active_package(&world, actor), Some(0x200), "released in the same game minute");
        assert!(!world.has::<ReleasePackageHold>(actor), "the release is one-shot");
    }

    #[test]
    fn evaluate_package_does_not_leave_a_release_for_an_actor_without_a_runtime() {
        let (mut world, _) = setup_actor(9.0, vec![pack(0x100, PROCEDURE_WANDER, None)]);
        let actor = world.spawn();
        assert!(byroredux_scripting::package::request_package_evaluation(&world, actor));
        ambient_ai_package_system(&world, 0.0);
        assert!(!world.has::<ReleasePackageHold>(actor));
    }

    /// #7291 — an `EvaluatePackage` raised after the ambient pass in a frame (by a PF_/PRKF_/TERM_
    /// fragment or an ObScript script, which run between it and `scene_package_system`) still reaches
    /// the ambient AI: the scene system takes only the requests the ambient pass read, so this one
    /// survives to the next pass, which ends the Must Complete hold, and the scene system takes it
    /// then.
    #[test]
    fn an_evaluate_package_raised_after_the_ambient_pass_reaches_the_next_one() {
        use crate::npc_spawn::package_flags::PKDT_MUST_COMPLETE;
        use byroredux_scripting::package::{request_package_evaluation, AmbientPackageRequestsSeen};
        let morning = PackSchedule { start_hour: Some(8), duration_minutes: 4 * 60, ..Default::default() };
        let sleep = PackRecord { package_flags: PKDT_MUST_COMPLETE, ..pack(0x100, PROCEDURE_SLEEP, Some(morning)) };
        let (mut world, actor) = setup_actor(9.0, vec![sleep, pack(0x200, PROCEDURE_WANDER, None)]);
        world.init_resource::<AmbientPackageRequestsSeen>();
        let running = |world: &World| world.get::<AmbientPackageRuntime>(actor).unwrap().active_package_form_id;
        world.resource_mut::<GameTimeRes>().hour = 14.0;

        // Frame N: the ambient pass runs with no request and holds the sleep past its window; a fragment
        // after it raises EvaluatePackage; the scene system runs last.
        ambient_ai_package_system(&world, 0.0);
        assert_eq!(running(&world), Some(0x100), "held past its window");
        assert!(request_package_evaluation(&world, actor));
        byroredux_scripting::scene_package_system(&world, 0.0);
        assert!(
            world.has::<EvaluatePackageRequest>(actor),
            "the scene system leaves a request the ambient pass has not read"
        );

        // Frame N+1: the ambient pass reads it and drops the held package; the scene system takes it.
        ambient_ai_package_system(&world, 0.0);
        assert_eq!(running(&world), Some(0x200), "the late EVP still ends the hold");
        byroredux_scripting::scene_package_system(&world, 0.0);
        assert!(!world.has::<EvaluatePackageRequest>(actor), "taken once the ambient pass has read it");
    }

    /// #6074 — an actor whose running package came from a quest-alias overlay
    /// comes back from a stream round trip running that package, not the
    /// spawn winner. Respawn selects over the actor's own stack (the overlay is
    /// stamped later), so the snapshot's package has to be installed, not just
    /// recorded: a recorded id made the first tick see "no change" and leave
    /// the spawn winner's behavior in place.
    #[test]
    fn a_respawned_alias_package_is_installed_not_just_recorded() {
        use crate::cell_loader::stream_snapshot::{
            restore_actor_snapshot, ActorStreamSnapshot, StreamStateSnapshots,
        };
        use byroredux_core::math::Quat;
        const ACTOR: u32 = 0x0001_6074;
        let destination = Vec3::new(4000.0, 0.0, 0.0);
        let snapshot = ActorStreamSnapshot {
            position: Vec3::ZERO,
            rotation: Quat::IDENTITY,
            active_package_form_id: Some(0x200),
            travel_destination: Some(destination),
            traveled: false,
            escorted: false,
            greeted: false,
            scripted_greet: None,
            find_progress: None,
            seated_furniture_form_id: None,
            seated_animation_restore: None,
            seated_marker_idx: None,
        };
        let respawn = |catalog: Vec<PackRecord>| {
            let (mut world, actor) =
                setup_actor_with_catalog(10.0, vec![pack(0x100, PROCEDURE_WANDER, None)], catalog);
            assert!(world.has::<WanderBehavior>(actor), "spawn installs its own winner");
            let mut store = StreamStateSnapshots::default();
            store.insert(ACTOR, snapshot);
            world.insert_resource(store);
            restore_actor_snapshot(&mut world, actor, ACTOR, Vec3::ZERO, Quat::IDENTITY);
            (world, actor)
        };

        let (world, actor) = respawn(vec![pack(0x200, PROCEDURE_TRAVEL, None)]);
        assert!(world.has::<TravelBehavior>(actor));
        assert!(!world.has::<WanderBehavior>(actor));
        // The overlay lands on the next Update and the tick confirms it.
        let mut injected = AliasInjectedData::default();
        injected.packages.push(0x200);
        world.query_mut::<QuestAliasInjectedOverlays>().unwrap().insert(
            actor,
            QuestAliasInjectedOverlays([((QuestFormId(0x900), 1), injected)].into_iter().collect()),
        );
        world
            .query_mut::<EvaluatePackageRequest>()
            .unwrap()
            .insert(actor, EvaluatePackageRequest);
        ambient_ai_package_system(&world, 0.0);
        assert!(world.has::<TravelBehavior>(actor), "the alias package keeps running");
        assert_eq!(
            world.get::<TravelState>(actor).map(|state| state.destination),
            Some(destination),
            "Travel progress resumes on top of the installed package"
        );

        // A package the catalog does not hold cannot be installed: the spawn
        // winner stays, unrecorded as anything else, and the snapshot's Travel
        // markers are not laid over it.
        let (world, actor) = respawn(Vec::new());
        assert!(world.has::<WanderBehavior>(actor));
        assert_eq!(
            world
                .get::<AmbientPackageRuntime>(actor)
                .unwrap()
                .active_package_form_id,
            Some(0x100)
        );
        assert!(!world.has::<TravelState>(actor));
    }

    /// #3333 — un-seating must undo the animation park, not just drop the
    /// marker. `sandbox_seat_system` pins a seated actor on the sit-enter
    /// clip's final frame with `playing = false` (its Reverse cycle would
    /// otherwise ping-pong back to standing) and nothing else writes an NPC's
    /// `AnimationPlayer` after spawn. Before M42.9 that was unreachable —
    /// `SandboxBehavior` was attached once and never removed — but
    /// `ambient_ai_package_system` now swaps behaviors on a schedule
    /// handover, so the actor walked its next package in a frozen chair pose
    /// and never animated again for the rest of the session.
    #[test]
    fn unseating_restores_the_pre_seat_animation_player() {
        use byroredux_core::animation::AnimationPlayer;
        use byroredux_core::ecs::components::SeatedAnimationRestore;

        let mut world = World::new();
        world.register::<AnimationPlayer>();
        world.register::<Seated>();
        world.register::<SandboxBehavior>();
        let actor = world.spawn();

        // The actor's real idle, as spawn left it.
        let idle = AnimationPlayer {
            clip_handle: 7,
            local_time: 0.4,
            prev_time: 0.3,
            playing: true,
            speed: 1.05,
            reverse_direction: false,
            root_entity: None,
            last_delta: 0.0,
        };
        let (idle_clip, idle_local, idle_prev, idle_speed) = (
            idle.clip_handle,
            idle.local_time,
            idle.prev_time,
            idle.speed,
        );
        world.insert(actor, idle);
        let furniture = world.spawn();
        world.insert(
            actor,
            Seated {
                furniture,
                animation_restore: SeatedAnimationRestore {
                    clip_handle: idle_clip,
                    local_time: idle_local,
                    prev_time: idle_prev,
                    playing: true,
                    speed: idle_speed,
                },
            },
        );
        // …then the seat park, verbatim as `sandbox_seat_system` writes it.
        {
            let mut pq = world.query_mut::<AnimationPlayer>().unwrap();
            let p = pq.get_mut(actor).unwrap();
            p.clip_handle = 42;
            p.local_time = 2.5;
            p.prev_time = 2.5;
            p.playing = false;
            p.speed = 1.0;
        }

        clear_ambient_behavior(&world, actor);

        let restored = world.get::<AnimationPlayer>(actor).unwrap();
        assert_eq!(restored.clip_handle, 7, "idle clip must come back");
        assert!(restored.playing, "a walking actor must not stay frozen");
        assert_eq!(restored.local_time, 0.4);
        assert_eq!(restored.prev_time, 0.3);
        assert_eq!(restored.speed, 1.05);
        drop(restored);
        assert!(!world.has::<Seated>(actor));
    }

    /// AIP-SIT-002 — a player the seat itself inserted (Skyrim ambient actors have none) has no clip to go
    /// back to: un-seating removes it, so the actor does not stand up frozen on the seated pose.
    #[test]
    fn unseating_removes_a_player_the_seat_inserted() {
        use byroredux_core::animation::AnimationPlayer;
        use byroredux_core::ecs::components::SeatedAnimationRestore;

        let mut world = World::new();
        world.insert_resource(SeatReservations::default());
        world.register::<AnimationPlayer>();
        world.register::<Seated>();
        world.register::<SandboxBehavior>();
        let actor = world.spawn();
        let furniture = world.spawn();
        let mut parked = AnimationPlayer::new(42);
        parked.local_time = 1.77;
        parked.playing = false;
        world.insert(actor, parked);
        world.insert(actor, Seated { furniture, animation_restore: SeatedAnimationRestore::inserted_player() });

        clear_ambient_behavior(&world, actor);

        assert!(!world.has::<AnimationPlayer>(actor), "the seat's own player must go");
        assert!(!world.has::<Seated>(actor));
    }

    /// The restore must be scoped to actors that were actually seated —
    /// `clear_ambient_behavior` runs on every package handover, including for
    /// the six locomotion procedures that never touch `AnimationPlayer`.
    #[test]
    fn unseating_does_not_touch_an_actor_that_was_never_seated() {
        use byroredux_core::animation::AnimationPlayer;

        let mut world = World::new();
        world.register::<AnimationPlayer>();
        world.register::<Seated>();
        world.register::<WanderBehavior>();
        let actor = world.spawn();
        let mid_clip = AnimationPlayer {
            clip_handle: 3,
            local_time: 1.25,
            prev_time: 1.2,
            playing: true,
            speed: 0.97,
            reverse_direction: true,
            root_entity: None,
            last_delta: 0.0,
        };
        world.insert(actor, mid_clip);

        clear_ambient_behavior(&world, actor);

        let after = world.get::<AnimationPlayer>(actor).unwrap();
        // No `Seated` means nothing to restore — the player must be untouched.
        assert_eq!(after.clip_handle, 3);
        assert_eq!(after.local_time, 1.25);
        assert_eq!(after.prev_time, 1.2);
        assert!(after.playing);
        assert_eq!(after.speed, 0.97);
        assert!(after.reverse_direction);
    }

    /// #3255 — `NavPath` is the shared per-actor pathing cache six of the
    /// seven M42 procedures write; a stale one surviving a package-switch
    /// handover can be reused by a live-goal caller whose new target lands
    /// within its repath threshold of the previous procedure's cached
    /// waypoints. `clear_ambient_behavior`'s teardown list must cover it
    /// alongside every Behavior/State pair.
    #[test]
    fn clear_ambient_behavior_removes_nav_path() {
        let mut world = World::new();
        world.register::<NavPath>();
        let actor = world.spawn();
        world.insert(
            actor,
            NavPath {
                goal: Vec3::new(10.0, 0.0, 0.0),
                residency_generation: 1,
                waypoints: std::collections::VecDeque::from(vec![Vec3::new(10.0, 0.0, 0.0)]),
                grid: Default::default(),
            },
        );
        assert!(world.has::<NavPath>(actor));

        clear_ambient_behavior(&world, actor);

        assert!(
            !world.has::<NavPath>(actor),
            "a stale NavPath must not survive a package-switch handover"
        );
    }

    /// #7693 — the greeting belongs to the package's run: a handover starts the next run unmarked,
    /// so the same Dialogue package winning on another day greets again.
    #[test]
    fn clear_ambient_behavior_removes_the_greeted_marker() {
        use crate::systems::forcegreet::Greeted;
        let mut world = World::new();
        world.register::<Greeted>();
        let actor = world.spawn();
        world.insert(actor, Greeted);
        clear_ambient_behavior(&world, actor);
        assert!(!world.has::<Greeted>(actor));
    }

    #[test]
    fn clear_ambient_behavior_removes_cross_space_hop() {
        use crate::cell_loader::relocated::CrossSpaceHop;
        let mut world = World::new();
        world.register::<CrossSpaceHop>();
        let actor = world.spawn();
        let door = world.spawn();
        world.insert(
            actor,
            CrossSpaceHop {
                door,
                placement: byroredux_scripting::CreatedPlacement {
                    cell: byroredux_scripting::CreatedCell::Interior { editor_id: "TestCell".to_string() },
                    position_zup: [0.0; 3],
                    rotation_zup: [0.0; 3],
                },
                target: 0x10A201,
            },
        );

        clear_ambient_behavior(&world, actor);

        assert!(
            !world.has::<CrossSpaceHop>(actor),
            "a load door chosen for one Travel must not steer, or relocate, the next package"
        );
    }

    #[test]
    fn same_winner_preserves_runtime_state() {
        let (world, actor) = setup_actor(10.0, vec![pack(0x100, PROCEDURE_WANDER, None)]);
        let state = WanderState {
            home: Vec3::new(1.0, 2.0, 3.0),
            target: Vec3::new(4.0, 5.0, 6.0),
            phase: WanderPhase::Paused { remaining: 2.5 },
            pick_count: 7,
        };
        world
            .query_mut::<WanderState>()
            .unwrap()
            .insert(actor, state);
        world
            .query_mut::<EvaluatePackageRequest>()
            .unwrap()
            .insert(actor, EvaluatePackageRequest);

        ambient_ai_package_system(&world, 0.0);

        assert_eq!(*world.get::<WanderState>(actor).unwrap(), state);
    }

    /// Regression for #4093 (D5-02). A templated `NPC_` shell — `Use AI
    /// Packages` set, no `PKID` list of its own — must run the template's
    /// package, not stand idle. Before this fix, `apply_ai_package_behavior`
    /// read `npc.ai_packages` directly and early-returned on the shell's
    /// empty list.
    #[test]
    fn templated_npc_runs_the_use_ai_packages_templates_behavior() {
        use byroredux_plugin::equip::TEMPLATE_FLAG_USE_AI_PACKAGES;

        let mut world = World::new();
        register_runtime(&mut world, 10.0);
        let actor = world.spawn();

        const TEMPLATE: u32 = 0x0040_0001;
        const SHELL: u32 = 0x0040_0002;
        let wander = pack(0x100, PROCEDURE_WANDER, None);

        let template_npc = NpcRecord {
            form_id: TEMPLATE,
            ai_packages: vec![wander.form_id],
            ..Default::default()
        };
        let shell_npc = NpcRecord {
            form_id: SHELL,
            template_flags: TEMPLATE_FLAG_USE_AI_PACKAGES,
            template_form_id: TEMPLATE,
            ai_packages: Vec::new(), // the shell authors no PKID list of its own
            ..Default::default()
        };

        let mut index = EsmIndex::default();
        index.npcs.insert(TEMPLATE, template_npc);
        index.packages.insert(wander.form_id, wander.clone());

        apply_ai_package_behavior(
            &mut world,
            actor,
            &ResolvedNpc::resolve(&shell_npc, &index),
            &index,
        );
        install_package_records(&mut world, vec![wander]);
        ambient_ai_package_system(&world, 0.0);

        assert!(
            world.has::<WanderBehavior>(actor),
            "a templated shell with Use AI Packages set must run the \
             template's package instead of standing idle"
        );
    }

    /// Regression for #4137. A Skyrim `NPC_` with a `DPLT` default package list
    /// and no `PKID` of its own (1,979 of 5,118 in Skyrim.esm) runs the list's
    /// package instead of standing where it spawned; the `PKID` stack still
    /// sits above the list, and a templated shell takes the list from its
    /// template only under `Use Def Pack List` (0x0400).
    #[test]
    fn dplt_default_package_list_supplies_the_ambient_packages() {
        use byroredux_plugin::esm::records::FlstRecord;
        use byroredux_plugin::equip::TEMPLATE_FLAG_USE_DEF_PACK_LIST;

        const LIST: u32 = 0x0040_0100;
        const NPC: u32 = 0x0040_0001;
        const TEMPLATE: u32 = 0x0040_0002;
        const SHELL: u32 = 0x0040_0003;
        let wander = pack(0x100, PROCEDURE_WANDER, None);
        let own = pack(0x101, PROCEDURE_SANDBOX, None);

        let mut index = EsmIndex::default();
        index.packages.insert(wander.form_id, wander.clone());
        index.packages.insert(own.form_id, own.clone());
        index.form_lists.insert(
            LIST,
            FlstRecord { form_id: LIST, entries: vec![u32::MAX, wander.form_id, own.form_id], ..Default::default() },
        );
        index.npcs.insert(
            NPC,
            NpcRecord { form_id: NPC, default_package_list: Some(LIST), ..Default::default() },
        );
        index.npcs.insert(
            TEMPLATE,
            NpcRecord { form_id: TEMPLATE, default_package_list: Some(LIST), ..Default::default() },
        );

        // The list alone: the null slot is dropped and the order is kept.
        let mut world = World::new();
        register_runtime(&mut world, 10.0);
        let actor = world.spawn();
        let npc = &index.npcs[&NPC];
        apply_ai_package_behavior(&mut world, actor, &ResolvedNpc::resolve(npc, &index), &index);
        install_package_records(&mut world, vec![wander.clone(), own.clone()]);
        assert_eq!(
            world.get::<AmbientPackageRuntime>(actor).unwrap().package_candidates,
            vec![wander.form_id, own.form_id]
        );
        ambient_ai_package_system(&world, 0.0);
        assert!(world.has::<WanderBehavior>(actor), "the DPLT package must run, not leave the actor idle");

        // PKID wins over the list, and a package named by both is listed once.
        let shell = NpcRecord {
            form_id: SHELL,
            ai_packages: vec![own.form_id],
            template_form_id: TEMPLATE,
            ..Default::default()
        };
        assert_eq!(ResolvedNpc::resolve(&shell, &index).package_candidates(&index), vec![own.form_id]);
        let shell = NpcRecord { default_package_list: Some(LIST), ..shell };
        assert_eq!(
            ResolvedNpc::resolve(&shell, &index).package_candidates(&index),
            vec![own.form_id, wander.form_id]
        );

        // Template inheritance is gated on 0x0400: without it the shell's own (absent) list counts.
        let shell = NpcRecord { ai_packages: Vec::new(), default_package_list: None, ..shell };
        assert!(ResolvedNpc::resolve(&shell, &index).package_candidates(&index).is_empty());
        let shell = NpcRecord { template_flags: TEMPLATE_FLAG_USE_DEF_PACK_LIST, ..shell };
        assert_eq!(
            ResolvedNpc::resolve(&shell, &index).package_candidates(&index),
            vec![wander.form_id, own.form_id]
        );
    }

    /// An actor on a scheduled Sandbox with two script-package candidates in the
    /// catalog: `0x300` unconstrained and `0x400` flagged *Must complete*.
    fn script_package_actor() -> (World, EntityId) {
        let sandbox = pack(
            0x100,
            PROCEDURE_SANDBOX,
            Some(PackSchedule {
                start_hour: Some(8),
                duration_minutes: 12 * 60,
                ..Default::default()
            }),
        );
        let unconstrained = pack(0x300, PROCEDURE_TRAVEL, None);
        let mut must_complete = pack(0x400, PROCEDURE_TRAVEL, None);
        must_complete.package_flags = 0x4;
        let (world, actor) = setup_actor_with_catalog(10.0, vec![sandbox], vec![unconstrained, must_complete]);
        assert!(world.has::<SandboxBehavior>(actor));
        (world, actor)
    }

    fn active_package(world: &World, actor: EntityId) -> Option<u32> {
        world.get::<AmbientPackageRuntime>(actor).unwrap().active_package_form_id
    }

    #[test]
    fn fallout_player_package_plays_begin_and_restarts_with_change() {
        use byroredux_plugin::esm::records::misc::pack::PackEventIdles;
        use byroredux_scripting::papyrus_demo::PapyrusPlayerEntity;
        use byroredux_scripting::script_packages::{add_script_package, script_package_of};
        use byroredux_scripting::ActorCinematicState;

        let mut world = World::new();
        register_runtime(&mut world, 10.0);
        let player = world.spawn();
        world.insert_resource(PapyrusPlayerEntity(player));
        let mut package = pack(0x100, PROCEDURE_TRAVEL, None);
        package.event_idles = PackEventIdles { begin: Some(0x200), change: Some(0x201), end: None };
        install_package_records(&mut world, vec![package]);
        let idle = || world.get::<ActorCinematicState>(player).map(|state| {
            (state.requested_idle_form_id, state.idle_request_serial)
        });

        assert!(add_script_package(&world, player, 0x100));
        ambient_ai_package_system(&world, 0.0);
        assert_eq!(idle(), Some((Some(0x200), 1)));
        assert_eq!(script_package_of(&world, player).unwrap().running_secs, Some(0.0));
        ambient_ai_package_system(&world, 0.0);
        assert_eq!(idle(), Some((Some(0x200), 1)));

        assert!(add_script_package(&world, player, 0x100));
        ambient_ai_package_system(&world, 0.0);
        assert_eq!(idle(), Some((Some(0x201), 2)));
        assert!(!world.has::<TravelBehavior>(player));
    }

    /// M47.3 — `AddScriptPackage` "takes precedence over all other packages":
    /// the scheduled Sandbox gives way at once (the add queues its own
    /// re-evaluation), and the package's clock starts when it is installed.
    #[test]
    fn a_script_package_preempts_the_scheduled_package() {
        use byroredux_scripting::script_packages::{add_script_package, script_package_of};
        let (world, actor) = script_package_actor();
        assert!(add_script_package(&world, actor, 0x300));
        assert_eq!(script_package_of(&world, actor).unwrap().running_secs, None, "pending until installed");
        ambient_ai_package_system(&world, 0.0);
        assert!(world.has::<TravelBehavior>(actor));
        assert!(!world.has::<SandboxBehavior>(actor));
        assert_eq!(active_package(&world, actor), Some(0x300));
        assert_eq!(script_package_of(&world, actor).unwrap().running_secs, Some(0.0));
    }

    /// #6051 — `AddScriptPackage` of a Dialogue package the installer declines
    /// (here a Say-To, the `ArcadeHooverDamDialoguePackage` shape: Must complete)
    /// must not win selection, or the actor loses its schedule to a package that
    /// installs nothing and never ends. It keeps its own stack; a Conversation
    /// the installer takes still preempts like any other script package.
    #[test]
    fn a_declined_dialogue_script_package_leaves_the_actor_on_its_schedule() {
        use byroredux_scripting::script_packages::{add_script_package, script_package_of};
        let sandbox = pack(
            0x100,
            PROCEDURE_SANDBOX,
            Some(PackSchedule {
                start_hour: Some(8),
                duration_minutes: 12 * 60,
                ..Default::default()
            }),
        );
        let mut say_to = pack(0x500, PROCEDURE_DIALOGUE, None);
        say_to.dialogue_type = 1;
        say_to.package_flags = 0x4;
        let conversation = pack(0x501, PROCEDURE_DIALOGUE, None);
        let (world, actor) = setup_actor_with_catalog(10.0, vec![sandbox], vec![say_to, conversation]);
        assert!(world.has::<SandboxBehavior>(actor));

        assert!(add_script_package(&world, actor, 0x500));
        ambient_ai_package_system(&world, 0.0);
        assert_eq!(active_package(&world, actor), Some(0x100), "the Say-To must not win");
        assert!(world.has::<SandboxBehavior>(actor), "the schedule's behavior stays installed");
        assert_eq!(
            script_package_of(&world, actor).unwrap().running_secs,
            None,
            "a package that never ran has no clock"
        );

        // A Conversation the installer takes still preempts, as before.
        assert!(add_script_package(&world, actor, 0x501));
        ambient_ai_package_system(&world, 0.0);
        assert_eq!(active_package(&world, actor), Some(0x501));
    }

    /// An unconstrained script package lapses at the next re-evaluation after
    /// it has run (10 s), and the actor goes back to its own stack.
    #[test]
    fn an_unconstrained_script_package_lapses_back_to_the_scheduled_package() {
        use byroredux_scripting::script_packages::{add_script_package, script_package_of};
        let (world, actor) = script_package_actor();
        add_script_package(&world, actor, 0x300);
        ambient_ai_package_system(&world, 0.0);
        ambient_ai_package_system(&world, 5.0);
        assert_eq!(active_package(&world, actor), Some(0x300), "still inside the interval");
        ambient_ai_package_system(&world, 5.0);
        assert_eq!(script_package_of(&world, actor), None);
        assert_eq!(active_package(&world, actor), Some(0x100));
        assert!(world.has::<SandboxBehavior>(actor));
        assert!(!world.has::<TravelBehavior>(actor));
    }

    /// A *Must complete* package stays until removed.
    #[test]
    fn a_constrained_script_package_stays_until_removed() {
        use byroredux_scripting::script_packages::{add_script_package, remove_script_package};
        let (world, actor) = script_package_actor();
        add_script_package(&world, actor, 0x400);
        ambient_ai_package_system(&world, 0.0);
        ambient_ai_package_system(&world, 600.0);
        assert_eq!(active_package(&world, actor), Some(0x400));
        assert!(remove_script_package(&world, actor));
        ambient_ai_package_system(&world, 0.0);
        assert_eq!(active_package(&world, actor), Some(0x100));
        assert!(world.has::<SandboxBehavior>(actor));
    }

    /// A finished Travel ends its script package; the arrival marker the travel
    /// system stamps is what the ambient system reads.
    #[test]
    fn a_script_travel_package_ends_when_the_actor_arrives() {
        use byroredux_scripting::script_packages::{add_script_package, script_package_of};
        let (mut world, actor) = script_package_actor();
        add_script_package(&world, actor, 0x400);
        ambient_ai_package_system(&world, 0.0);
        assert!(script_package_of(&world, actor).is_some(), "the install itself is not a completion");
        world.insert(actor, Traveled);
        ambient_ai_package_system(&world, 0.0);
        assert_eq!(script_package_of(&world, actor), None);
        assert_eq!(active_package(&world, actor), Some(0x100));
        assert!(!world.has::<Traveled>(actor), "the handover clears the arrival marker");
    }

    /// `EVP` after `AddScriptPackage` starts the package; a later `EVP` ends it,
    /// even a *Must complete* one (GECK *EvaluatePackage*).
    #[test]
    fn evaluate_package_starts_a_pending_script_package_and_ends_a_running_one() {
        use byroredux_scripting::script_packages::{add_script_package, script_package_of};
        let (world, actor) = script_package_actor();
        add_script_package(&world, actor, 0x400);
        byroredux_scripting::package::request_package_evaluation(&world, actor);
        ambient_ai_package_system(&world, 0.0);
        assert_eq!(active_package(&world, actor), Some(0x400), "the first EVP selects it");
        byroredux_scripting::package::request_package_evaluation(&world, actor);
        ambient_ai_package_system(&world, 0.0);
        assert_eq!(script_package_of(&world, actor), None);
        assert_eq!(active_package(&world, actor), Some(0x100));
    }

    /// #7852 — the New Vegas shape: a force-greet's line removes the script package that opened it. The actor
    /// picks nothing else while the player is still talking to it, and picks at once when they stop.
    #[test]
    fn the_actor_in_conversation_with_the_player_picks_no_package_until_it_ends() {
        use byroredux_scripting::script_packages::{add_script_package, remove_script_package};
        use byroredux_scripting::DialogueSurfaceState;
        let (mut world, actor) = script_package_actor();
        add_script_package(&world, actor, 0x400);
        ambient_ai_package_system(&world, 0.0);
        assert_eq!(active_package(&world, actor), Some(0x400));

        world.insert_resource(DialogueSurfaceState { npc: Some(actor), ..Default::default() });
        remove_script_package(&world, actor);
        ambient_ai_package_system(&world, 0.0);
        assert_eq!(active_package(&world, actor), Some(0x400), "nothing replaces it mid-conversation");

        world.resource_mut::<DialogueSurfaceState>().npc = None;
        ambient_ai_package_system(&world, 0.0);
        assert_eq!(active_package(&world, actor), Some(0x100), "its own schedule once the talk ends");
    }

    #[test]
    fn dead_actor_never_reinstalls_ambient_behavior() {
        let (mut world, actor) = setup_actor(10.0, vec![pack(0x100, PROCEDURE_WANDER, None)]);
        clear_ambient_behavior(&world, actor);
        world.insert(actor, Dead);
        world
            .query_mut::<AmbientPackageRuntime>()
            .unwrap()
            .get_mut(actor)
            .unwrap()
            .active_package_form_id = None;

        ambient_ai_package_system(&world, 0.0);

        assert!(!world.has::<WanderBehavior>(actor));
    }

    /// #4824: behavior tests alone cannot detect a wasted candidate clone.
    #[test]
    fn suspended_actors_are_filtered_before_candidate_stacks_are_cloned() {
        let source = byroredux_core::source_scan::production_text(include_str!("ai_package.rs"));
        let system = source
            .split("fn ambient_ai_package_system(")
            .nth(1)
            .unwrap();
        let clone = system
            .find("query.get(actor).map(|r| (actor, r.clone()))")
            .unwrap();
        for filter in [
            "due.retain(|&actor| dead.get(actor).is_none())",
            "due.retain(|&actor| combat.get(actor).is_none())",
        ] {
            assert!(
                system
                    .find(filter)
                    .expect("suspended actors must be filtered")
                    < clone
            );
        }
    }

    /// #7696 — a Once Per Day package that was running when combat suspended it resumes once the fight is
    /// over, within its window: the suspension forgets the running package, and its own 24-hour block must not
    /// then turn it away. A package the suspension did not take is still held to its block, and the allowance
    /// is for the one reselect.
    #[test]
    fn a_once_per_day_package_resumes_after_a_suspension_in_its_window() {
        use byroredux_plugin::esm::records::PackSchedule;
        let window = PackSchedule { start_hour: Some(8), duration_minutes: 4 * 60, ..Default::default() };
        let mut daily = pack(0x100, PROCEDURE_WANDER, Some(window));
        daily.package_flags = package_flags::PKDT_ONCE_PER_DAY;
        let (mut world, actor) = setup_actor(10.0, vec![daily.clone()]);
        assert!(world.has::<WanderBehavior>(actor));
        world.insert_resource(package_flags::PackageDayBlocks::default());
        package_flags::note_selected(&world, actor, daily.package_flags, daily.form_id);

        let target = world.spawn();
        world.insert(actor, byroredux_core::ecs::components::Transform::from_translation(Vec3::ZERO));
        world.insert(target, byroredux_core::ecs::components::Transform::from_translation(Vec3::new(1000.0, 0.0, 0.0)));
        world.insert(actor, AiCombatState { target, attack_cooldown_remaining: 0.0 });
        crate::systems::npc_combat_ai_system(&world, 0.1);
        assert!(!world.has::<WanderBehavior>(actor), "combat owns the actor");
        assert_eq!(world.get::<AmbientPackageRuntime>(actor).unwrap().suspended_package, Some(0x100));

        world.remove::<AiCombatState>(actor);
        ambient_ai_package_system(&world, 0.0);
        assert!(world.has::<WanderBehavior>(actor), "the interrupted daily package carries on");
        let runtime = world.get::<AmbientPackageRuntime>(actor).unwrap().clone();
        assert_eq!(runtime.active_package_form_id, Some(0x100));
        assert_eq!(runtime.suspended_package, None, "the allowance was for the one reselect");

        // Nothing resumes by being forgotten some other way: with no suspension the block rejects it.
        world.query_mut::<AmbientPackageRuntime>().unwrap().get_mut(actor).unwrap().active_package_form_id = None;
        world.query_mut::<AmbientPackageRuntime>().unwrap().get_mut(actor).unwrap().last_evaluated_game_minute = None;
        clear_ambient_behavior(&world, actor);
        ambient_ai_package_system(&world, 0.0);
        assert!(!world.has::<WanderBehavior>(actor), "a package that is not the running one stays blocked");
    }

    /// #4703 — `StartCombat` on a Wander-active actor: the combat tick
    /// suspends the package (no ambient mover left to fight the chase),
    /// the package system leaves it alone while combat lasts, and it is
    /// re-selected the tick after combat ends.
    #[test]
    fn combat_suspends_the_ambient_package_until_it_ends() {
        let (mut world, actor) = setup_actor(10.0, vec![pack(0x100, PROCEDURE_WANDER, None)]);
        assert!(world.has::<WanderBehavior>(actor));
        let target = world.spawn();
        world.insert(
            actor,
            byroredux_core::ecs::components::Transform::from_translation(Vec3::ZERO),
        );
        world.insert(
            target,
            byroredux_core::ecs::components::Transform::from_translation(Vec3::new(
                1000.0, 0.0, 0.0,
            )),
        );
        world.insert(
            actor,
            AiCombatState {
                target,
                attack_cooldown_remaining: 0.0,
            },
        );

        crate::systems::npc_combat_ai_system(&world, 0.1);
        assert!(!world.has::<WanderBehavior>(actor), "combat owns the actor");
        assert_eq!(
            world
                .get::<AmbientPackageRuntime>(actor)
                .unwrap()
                .active_package_form_id,
            None
        );
        ambient_ai_package_system(&world, 0.0);
        assert!(
            !world.has::<WanderBehavior>(actor),
            "no re-selection while in combat"
        );

        world.remove::<AiCombatState>(actor);
        ambient_ai_package_system(&world, 0.0);
        assert!(world.has::<WanderBehavior>(actor), "restored after combat");
        assert_eq!(
            world
                .get::<AmbientPackageRuntime>(actor)
                .unwrap()
                .active_package_form_id,
            Some(0x100)
        );
    }

    /// #5017 — an unconscious actor "cannot move or think": its installed
    /// Wander procedure is torn down on the next tick, no package is
    /// re-selected while it stays unconscious, and waking restores it.
    #[test]
    fn unconsciousness_suspends_the_ambient_package_until_woken() {
        let (mut world, actor) = setup_actor(10.0, vec![pack(0x100, PROCEDURE_WANDER, None)]);
        world.register::<byroredux_scripting::ActorControlState>();
        assert!(world.has::<WanderBehavior>(actor));
        byroredux_scripting::update_actor_control(&world, actor, |state| {
            state.set_unconscious(true)
        });

        ambient_ai_package_system(&world, 0.0);
        assert!(!world.has::<WanderBehavior>(actor), "knocked out this tick");
        ambient_ai_package_system(&world, 0.0);
        assert!(!world.has::<WanderBehavior>(actor), "no re-selection");

        byroredux_scripting::update_actor_control(&world, actor, |state| {
            state.set_unconscious(false)
        });
        ambient_ai_package_system(&world, 0.0);
        assert!(world.has::<WanderBehavior>(actor), "restored on waking");
    }

    /// `SetRestrained`: a restrained actor cannot move, so it walks no package either; releasing it
    /// restores the package.
    #[test]
    fn restraint_suspends_the_ambient_package_until_released() {
        let (mut world, actor) = setup_actor(10.0, vec![pack(0x100, PROCEDURE_WANDER, None)]);
        world.register::<byroredux_scripting::ActorControlState>();
        assert!(world.has::<WanderBehavior>(actor));
        byroredux_scripting::update_actor_control(&world, actor, |state| state.set_restrained(true));
        ambient_ai_package_system(&world, 0.0);
        assert!(!world.has::<WanderBehavior>(actor), "restrained this tick");
        ambient_ai_package_system(&world, 0.0);
        assert!(!world.has::<WanderBehavior>(actor), "no re-selection");
        byroredux_scripting::update_actor_control(&world, actor, |state| state.set_restrained(false));
        ambient_ai_package_system(&world, 0.0);
        assert!(world.has::<WanderBehavior>(actor), "restored on release");
    }

    /// #4703 — a seated Sandbox actor put into combat stands up: `Seated`
    /// and its seat claim go, instead of sliding toward the target in its
    /// sit pose.
    #[test]
    fn combat_unseats_a_seated_actor() {
        let (mut world, actor) = setup_actor(10.0, vec![pack(0x100, PROCEDURE_SANDBOX, None)]);
        let furniture = 700;
        world.query_mut::<Seated>().unwrap().insert(
            actor,
            Seated {
                furniture,
                animation_restore: Default::default(),
            },
        );
        world
            .resource_mut::<SeatReservations>()
            .0
            .insert((furniture, 0), actor);
        let target = world.spawn();
        world.insert(
            actor,
            byroredux_core::ecs::components::Transform::from_translation(Vec3::ZERO),
        );
        world.insert(
            target,
            byroredux_core::ecs::components::Transform::from_translation(Vec3::new(
                1000.0, 0.0, 0.0,
            )),
        );
        world.insert(
            actor,
            AiCombatState {
                target,
                attack_cooldown_remaining: 0.0,
            },
        );

        crate::systems::npc_combat_ai_system(&world, 0.1);

        assert!(!world.has::<Seated>(actor));
        assert!(!world.has::<SandboxBehavior>(actor));
        assert!(world.resource::<SeatReservations>().0.is_empty());
    }

    /// #4704 — an actor with an empty PKID stack still gets the runtime,
    /// so a quest alias's injected package is evaluated and applied.
    #[test]
    fn alias_package_runs_on_an_actor_with_no_base_packages() {
        let (mut world, actor) = setup_actor(10.0, Vec::new());
        assert_eq!(
            world
                .get::<AmbientPackageRuntime>(actor)
                .map(|runtime| runtime.active_package_form_id),
            Some(None),
            "the runtime exists with nothing selected"
        );
        install_package_records(&mut world, [pack(0x200, PROCEDURE_WANDER, None)]);
        let mut injected = AliasInjectedData::default();
        injected.packages.push(0x200);
        world.insert(
            actor,
            QuestAliasInjectedOverlays([((QuestFormId(0x900), 1), injected)].into_iter().collect()),
        );
        world
            .query_mut::<EvaluatePackageRequest>()
            .unwrap()
            .insert(actor, EvaluatePackageRequest);

        ambient_ai_package_system(&world, 0.0);

        assert!(world.has::<WanderBehavior>(actor));
        assert_eq!(
            world
                .get::<AmbientPackageRuntime>(actor)
                .unwrap()
                .active_package_form_id,
            Some(0x200)
        );
    }

    #[test]
    fn quest_alias_package_overrides_actor_base_package_stack() {
        let wander = pack(0x100, PROCEDURE_WANDER, None);
        let travel = pack(0x200, PROCEDURE_TRAVEL, None);
        let (mut world, actor) = setup_actor(10.0, vec![wander]);
        install_package_records(&mut world, [travel]);
        let mut injected = AliasInjectedData::default();
        injected.packages.push(0x200);
        world.insert(
            actor,
            QuestAliasInjectedOverlays([((QuestFormId(0x900), 1), injected)].into_iter().collect()),
        );
        world
            .query_mut::<EvaluatePackageRequest>()
            .unwrap()
            .insert(actor, EvaluatePackageRequest);

        ambient_ai_package_system(&world, 0.0);

        assert!(world.has::<TravelBehavior>(actor));
        assert!(!world.has::<WanderBehavior>(actor));
        assert_eq!(
            world
                .get::<AmbientPackageRuntime>(actor)
                .unwrap()
                .active_package_form_id,
            Some(0x200)
        );
    }

    #[test]
    fn unknown_condition_function_remains_fail_open() {
        let mut unknown = pack(0x100, PROCEDURE_SANDBOX, None);
        unknown.conditions.push(Condition {
            function_index: 65_000,
            comparator: ComparisonOp::Eq,
            comparand: ConditionValue::Literal(1.0),
            ..Default::default()
        });
        let fallback = pack(0x200, PROCEDURE_TRAVEL, None);

        let (world, actor) = setup_actor(10.0, vec![unknown, fallback]);

        assert!(world.has::<SandboxBehavior>(actor));
        assert!(!world.has::<TravelBehavior>(actor));
    }

    #[test]
    fn ambient_and_scene_runtimes_observe_the_same_evaluate_request() {
        const QUEST: u32 = 0x900;
        let mut gated_wander = pack(0x100, PROCEDURE_WANDER, None);
        gated_wander.conditions.push(Condition {
            function_index: 58,
            comparator: ComparisonOp::Eq,
            comparand: ConditionValue::Literal(10.0),
            param_1: QUEST,
            ..Default::default()
        });
        let guard = pack(0x200, PROCEDURE_GUARD, None);
        let (mut world, actor) = setup_actor(10.0, vec![gated_wander, guard]);
        let scene_package = PackRecord {
            form_id: 0x500,
            ..Default::default()
        };
        install_package_records(&mut world, [scene_package]);
        let scene = world.spawn();
        world.insert(scene, ScenePlayer::new(0x700));
        world.insert(
            scene,
            SceneEventBatch(vec![SceneEvent::ActionStarted {
                action_index: 3,
                action_type: SceneActionType::Package,
                actor_alias: 1,
                actor_entity: Some(actor),
                topic_form_id: None,
                packages: vec![0x500],
            }]),
        );
        scene_package_system(&world, 0.0);

        world
            .resource_mut::<QuestStageState>()
            .set_stage(QuestFormId(QUEST), 10);
        world
            .query_mut::<EvaluatePackageRequest>()
            .unwrap()
            .insert(actor, EvaluatePackageRequest);

        ambient_ai_package_system(&world, 0.0);
        assert!(world.has::<WanderBehavior>(actor));
        assert!(world.has::<EvaluatePackageRequest>(actor));

        scene_package_system(&world, 0.0);
        assert!(!world.has::<EvaluatePackageRequest>(actor));
        assert!(world
            .get::<ScenePackageEventBatch>(scene)
            .is_some_and(|batch| {
                batch.0.iter().any(|event| {
                    matches!(
                        event,
                        ScenePackageEvent::Reevaluated(action) if action.actor == actor
                    )
                })
            }));
    }

    /// PACKAL first slice (`docs/engine/packal.md` §4). The actor's PKID
    /// list names only the concrete instance — real Skyrim data never puts
    /// a template FormID on an NPC's own package list.
    #[test]
    fn skyrim_shaped_sandbox_resolves_search_radius_via_template() {
        let template = skyrim_sandbox_template(0x300);
        let instance = skyrim_sandbox_instance(0x301, 0x300, 512);
        let (world, actor) = setup_actor_with_catalog(10.0, vec![instance], vec![template]);

        assert!(world.has::<SandboxBehavior>(actor));
        assert_eq!(
            world.get::<SandboxBehavior>(actor).unwrap().search_radius,
            Some(512.0)
        );
    }

    /// A Skyrim+ package whose template has no recognized leaf type (only
    /// procedures this driver doesn't dispatch yet) installs no ambient
    /// behavior at all — silent no-op, not a wrong guess. Mirrors the
    /// FO3/FNV branch's existing behavior for procedure types this driver
    /// doesn't handle (Find/Eat/Sleep/…).
    #[test]
    fn skyrim_shaped_package_with_no_recognized_leaf_installs_nothing() {
        let template = PackRecord {
            form_id: 0x300,
            procedures: vec![PackProcedure {
                procedure_type: "UnlockDoors".to_owned(),
                ..Default::default()
            }],
            ..Default::default()
        };
        let instance = PackRecord {
            form_id: 0x301,
            package_template_form_id: Some(0x300),
            ..Default::default()
        };
        let (world, actor) = setup_actor_with_catalog(10.0, vec![instance], vec![template]);

        assert!(!world.has::<SandboxBehavior>(actor));
    }

    /// A Skyrim+ Sandbox leaf whose referenced data-input slot resolves to
    /// nothing `Location`-typed (or the template ref is absent entirely —
    /// covered by the flat-shape tests already) still installs
    /// `SandboxBehavior`; `search_radius: None` is a legitimate value that
    /// `sandbox_seat_system` already treats as "use the default radius",
    /// same as the FO3/FNV no-PLDT case.
    #[test]
    fn skyrim_shaped_sandbox_with_no_location_input_installs_default_radius() {
        let template = skyrim_sandbox_template(0x300);
        let instance = PackRecord {
            form_id: 0x301,
            package_template_form_id: Some(0x300),
            ..Default::default()
        };
        let (world, actor) = setup_actor_with_catalog(10.0, vec![instance], vec![template]);

        assert!(world.has::<SandboxBehavior>(actor));
        assert_eq!(
            world.get::<SandboxBehavior>(actor).unwrap().search_radius,
            None
        );
    }

    /// A package with no `package_template_form_id` at all (neither
    /// FO3/FNV-flat nor Skyrim+-templated — an unusual but possible
    /// one-off custom procedure tree per `ai_packages_procedures.md`)
    /// still resolves through its own `procedures`, matching
    /// `resolve_command`'s identical `template = package_template_form_id
    /// .and_then(...).unwrap_or(package)` fallback in the Scene driver.
    #[test]
    fn skyrim_shaped_one_off_package_with_no_template_ref_resolves_its_own_procedures() {
        let one_off = PackRecord {
            form_id: 0x301,
            procedures: vec![PackProcedure {
                procedure_type: "Sandbox".to_owned(),
                data_input_indexes: vec![0],
                ..Default::default()
            }],
            data_inputs: vec![PackDataInput {
                index: 0,
                value_type: "Location".to_owned(),
                value: PackDataValue::Location(PackLocation {
                    location_type: 3,
                    target: PackLocationTarget::Other(0),
                    radius: 256,
                }),
            }],
            ..Default::default()
        };
        let (world, actor) = setup_actor(10.0, vec![one_off]);

        assert!(world.has::<SandboxBehavior>(actor));
        assert_eq!(
            world.get::<SandboxBehavior>(actor).unwrap().search_radius,
            Some(256.0)
        );
    }

    /// PACKAL second slice (`docs/engine/packal.md` §5) — a Skyrim+
    /// Patrol leaf resolves its radius from the first `Float` input,
    /// unlike Sandbox's `Location`-wrapped radius.
    #[test]
    fn skyrim_shaped_patrol_resolves_radius_via_template() {
        let template = skyrim_patrol_template(0x400);
        let instance = skyrim_patrol_instance(0x401, 0x400, 150.0);
        let (world, actor) = setup_actor_with_catalog(10.0, vec![instance], vec![template]);

        assert!(world.has::<PatrolBehavior>(actor));
        assert_eq!(
            world.get::<PatrolBehavior>(actor).unwrap().patrol_radius,
            Some(150.0)
        );
        assert_eq!(world.get::<PatrolBehavior>(actor).unwrap().form_id, 0xAA);
    }

    /// A Skyrim+ Patrol leaf with no resolvable `Float` input still
    /// installs `PatrolBehavior`; `patrol_radius: None` is a legitimate
    /// value `patrol_system` already treats as "use the default radius",
    /// same as Sandbox's no-Location case.
    #[test]
    fn skyrim_shaped_patrol_with_no_float_input_installs_default_radius() {
        let template = skyrim_patrol_template(0x400);
        let instance = PackRecord {
            form_id: 0x401,
            package_template_form_id: Some(0x400),
            ..Default::default()
        };
        let (world, actor) = setup_actor_with_catalog(10.0, vec![instance], vec![template]);

        assert!(world.has::<PatrolBehavior>(actor));
        assert_eq!(
            world.get::<PatrolBehavior>(actor).unwrap().patrol_radius,
            None
        );
    }

    /// Known limitation, pinned deliberately (`packal.md` §5): a template
    /// whose tree contains *both* a `"Sandbox"` and a `"Patrol"` leaf (a
    /// real shape — `DefaultMasterPackageAllowWander` has 2×Sandbox +
    /// 4×Patrol in one 10-entry tree) resolves Sandbox, matching the
    /// priority order `from_package`'s FO3/FNV `is_*` chain already uses.
    /// Neither leaf's `conditions` are evaluated — this is a `.find()`,
    /// not a condition-gated tree walk.
    #[test]
    fn skyrim_shaped_template_with_both_sandbox_and_patrol_prefers_sandbox() {
        let template = PackRecord {
            form_id: 0x400,
            procedures: vec![
                PackProcedure {
                    procedure_type: "Patrol".to_owned(),
                    data_input_indexes: vec![1],
                    ..Default::default()
                },
                PackProcedure {
                    procedure_type: "Sandbox".to_owned(),
                    data_input_indexes: vec![0],
                    ..Default::default()
                },
            ],
            ..Default::default()
        };
        let instance = PackRecord {
            form_id: 0x401,
            package_template_form_id: Some(0x400),
            data_inputs: vec![
                PackDataInput {
                    index: 0,
                    value_type: "Location".to_owned(),
                    value: PackDataValue::Location(PackLocation {
                        location_type: 3,
                        target: PackLocationTarget::Other(0),
                        radius: 200,
                    }),
                },
                PackDataInput {
                    index: 1,
                    value_type: "Float".to_owned(),
                    value: PackDataValue::Float(150.0),
                },
            ],
            ..Default::default()
        };
        let (world, actor) = setup_actor_with_catalog(10.0, vec![instance], vec![template]);

        assert!(world.has::<SandboxBehavior>(actor));
        assert!(!world.has::<PatrolBehavior>(actor));
        assert_eq!(
            world.get::<SandboxBehavior>(actor).unwrap().search_radius,
            Some(200.0)
        );
    }

    /// PACKAL first slice (`docs/engine/packal.md`), verified against the
    /// actual production code path (`apply_ai_package_behavior`), not a
    /// re-implementation. Opt-in — needs a real Skyrim SE install — mirrors
    /// `cell_loader::load_order`'s `real_skyrim_load_order_...` test's
    /// skip-if-unavailable convention. Run with `cargo test -- --ignored`.
    #[test]
    #[ignore = "needs Skyrim SE game data on disk"]
    fn real_skyrim_esm_ambient_packages_now_resolve_for_previously_blind_npcs() {
        let data = std::env::var(byroredux_plugin::esm::test_paths::SKYRIM_SE_ENV)
            .map(std::path::PathBuf::from)
            .unwrap_or_else(|_| {
                std::path::PathBuf::from(
                    "/mnt/data/SteamLibrary/steamapps/common/Skyrim Special Edition/Data",
                )
            });
        if !data.is_dir() {
            eprintln!("[PACKAL Skyrim ambient] skipping: game data unavailable");
            return;
        }
        let master = data.join("Skyrim.esm");
        let bytes = std::fs::read(&master).expect("read Skyrim.esm");
        let index = byroredux_plugin::esm::parse_esm(&bytes).expect("parse Skyrim.esm");

        let mut world = World::new();
        register_runtime(&mut world, 10.0);

        let mut with_packages = 0usize;
        let mut resolved_any_behavior = 0usize;
        let mut resolved_sandbox_with_radius = 0usize;
        let mut resolved_patrol_with_radius = 0usize;
        for npc in index.npcs.values() {
            if npc.ai_packages.is_empty() {
                continue;
            }
            with_packages += 1;
            let actor = world.spawn();
            apply_ai_package_behavior(&mut world, actor, &ResolvedNpc::resolve(npc, &index), &index);
            if world.has::<SandboxBehavior>(actor) {
                resolved_any_behavior += 1;
                if world
                    .get::<SandboxBehavior>(actor)
                    .is_some_and(|behavior| behavior.search_radius.is_some())
                {
                    resolved_sandbox_with_radius += 1;
                }
            } else if world.has::<PatrolBehavior>(actor) {
                resolved_any_behavior += 1;
                if world
                    .get::<PatrolBehavior>(actor)
                    .is_some_and(|behavior| behavior.patrol_radius.is_some())
                {
                    resolved_patrol_with_radius += 1;
                }
            } else if world.has::<WanderBehavior>(actor)
                || world.has::<TravelBehavior>(actor)
                || world.has::<FollowBehavior>(actor)
                || world.has::<EscortBehavior>(actor)
                || world.has::<GuardBehavior>(actor)
                || world.has::<FleePackageBehavior>(actor)
                || world.has::<UseWeaponPackageBehavior>(actor)
                || world.has::<AmbushBehavior>(actor)
                || world.has::<FindPackageBehavior>(actor)
            {
                resolved_any_behavior += 1;
            }
        }

        println!(
            "[PACKAL Skyrim ambient] {with_packages} NPCs carry a PKID list; \
             {resolved_any_behavior} now resolve some ambient behavior \
             ({resolved_sandbox_with_radius} a Sandbox with a real radius, \
             {resolved_patrol_with_radius} a Patrol with a real radius)"
        );
        // `pack_ambient_shape_survey` measured ~2052 package-carrying NPCs
        // and Sandbox-family templates alone covering 300+ each on real
        // Skyrim.esm (§3, docs/engine/packal.md) — 500 is a safe floor well
        // below the measured population, not a tight bound on it.
        assert!(
            resolved_sandbox_with_radius > 500,
            "expected the large majority of real Skyrim.esm's package-carrying \
             NPCs to resolve a Skyrim+ Sandbox leaf with a real radius — got \
             {resolved_sandbox_with_radius} of {with_packages}"
        );
        // The real `Patrol` master template (form 0x017723) alone covers
        // 701 ambient PKID edges (§5, docs/engine/packal.md) — floor sits
        // well below that to absorb NPCs whose Patrol package resolves no
        // Float input, not a tight bound.
        assert!(
            resolved_patrol_with_radius > 200,
            "expected a real chunk of Skyrim.esm's package-carrying NPCs to \
             resolve a Skyrim+ Patrol leaf with a real radius — got {resolved_patrol_with_radius} \
             of {with_packages}"
        );
    }

    /// AIP-DX-004 — install and decline counts of every package a vanilla master's actors reference through
    /// `PKID`, by procedure and decline reason, through the production `install_result` (the same answer
    /// `pack.ambient` prints). Opt-in: needs the game's master on disk, and a missing install FAILS when
    /// `BYROREDUX_REQUIRE_GAME_DATA` is set, so a skipped run is never reported as a pass.
    fn report_real_master_package_install_counts(label: &str, game: byroredux_plugin::esm::reader::GameKind, master: std::path::PathBuf) {
        use std::collections::{BTreeMap, HashSet};
        if !master.is_file() {
            byroredux_plugin::esm::test_paths::require_or_skip(&format!("{label} master {}", master.display()));
            return;
        }
        let bytes = std::fs::read(&master).expect("read master");
        let index = byroredux_plugin::esm::parse_esm(&bytes).expect("parse master");

        // Every distinct package some actor lists in its PKID.
        let referenced: HashSet<u32> = index.npcs.values().flat_map(|npc| npc.ai_packages.iter().copied()).collect();
        let mut packages: Vec<PackRecord> = referenced.iter().filter_map(|form_id| index.packages.get(form_id).cloned()).collect();
        packages.sort_by_key(|package| package.form_id);

        let mut world = World::new();
        register_runtime(&mut world, 10.0);
        world.insert_resource(byroredux_scripting::ScriptGame(game));
        install_package_records(&mut world, index.packages.values().cloned());
        assert_eq!(index.game, game, "{label}: the master parsed as another game");
        world.insert_resource(crate::components::LoadedCellIndex(std::sync::Arc::new(index)));
        let registry = world.resource::<PackageRegistry>();

        let mut installed = 0usize;
        // procedure -> decline reason -> count
        let mut declines: BTreeMap<String, BTreeMap<String, usize>> = BTreeMap::new();
        let mut per_procedure: BTreeMap<String, (usize, usize)> = BTreeMap::new();
        for package in &packages {
            let result = install_result(&world, package, &registry, 0, None);
            let entry = per_procedure.entry(procedure_name(package)).or_default();
            if result == "installs" {
                installed += 1;
                entry.0 += 1;
            } else {
                entry.1 += 1;
                *declines.entry(procedure_name(package)).or_default().entry(result).or_default() += 1;
            }
        }

        println!("[AIP-DX-004 {label}] {} referenced packages: {installed} install, {} decline", packages.len(), packages.len() - installed);
        for (procedure, (ok, no)) in &per_procedure {
            println!("[AIP-DX-004 {label}]   {procedure:<14} {ok:>5} install {no:>5} decline");
        }
        for (procedure, reasons) in &declines {
            for (reason, count) in reasons {
                println!("[AIP-DX-004 {label}]   decline {procedure}: {reason} x{count}");
            }
        }

        assert!(!packages.is_empty(), "{label}: no PKID-referenced package resolved - the census read nothing");
        assert!(installed > 0, "{label}: nothing installed");
        // Every decline names a reason; a bare or empty one cannot be read by anyone.
        for reasons in declines.values() {
            for reason in reasons.keys() {
                assert!(reason.starts_with("declines: ") && reason.len() > "declines: ".len(), "{label}: unreadable decline {reason:?}");
            }
        }
    }

    #[test]
    #[ignore = "needs FalloutNV.esm on disk; parses the whole master"]
    fn real_fnv_esm_package_install_counts() {
        report_real_master_package_install_counts(
            "FNV",
            byroredux_plugin::esm::reader::GameKind::Fallout3NV,
            byroredux_plugin::esm::test_paths::fnv_esm(),
        );
    }

    #[test]
    #[ignore = "needs Fallout3.esm on disk; parses the whole master"]
    fn real_fo3_esm_package_install_counts() {
        report_real_master_package_install_counts(
            "FO3",
            byroredux_plugin::esm::reader::GameKind::Fallout3NV,
            byroredux_plugin::esm::test_paths::fo3_esm(),
        );
    }

    #[test]
    #[ignore = "needs Starfield.esm on disk; parses ~4 GB - run alone"]
    fn real_starfield_esm_package_install_counts() {
        report_real_master_package_install_counts(
            "Starfield",
            byroredux_plugin::esm::reader::GameKind::Starfield,
            byroredux_plugin::esm::test_paths::starfield_esm(),
        );
    }

    #[test]
    #[ignore = "needs Fallout4.esm on disk; parses the whole master"]
    fn real_fo4_esm_package_install_counts() {
        report_real_master_package_install_counts(
            "FO4",
            byroredux_plugin::esm::reader::GameKind::Fallout4,
            byroredux_plugin::esm::test_paths::fo4_esm(),
        );
    }

    #[test]
    #[ignore = "needs Skyrim.esm on disk; parses the whole master"]
    fn real_skyrim_esm_package_install_counts() {
        report_real_master_package_install_counts(
            "Skyrim",
            byroredux_plugin::esm::reader::GameKind::Skyrim,
            byroredux_plugin::esm::test_paths::skyrim_se_esm(),
        );
    }

    #[test]
    #[ignore = "needs Oblivion.esm on disk; parses the whole master"]
    fn real_oblivion_esm_package_install_counts() {
        report_real_master_package_install_counts(
            "Oblivion",
            byroredux_plugin::esm::reader::GameKind::Oblivion,
            byroredux_plugin::esm::test_paths::oblivion_esm(),
        );
    }

    /// #5864 — the spawn-time winner is not reported (it is chosen before the
    /// alias overlays / restored clock exist); the first-tick confirmation
    /// reports the confirmed one once, and a later unchanged tick reports
    /// nothing.
    #[test]
    fn the_package_transition_is_reported_by_the_first_tick_not_the_spawn() {
        use byroredux_scripting::{ActivePackages, PackageTransition, PendingPackageTransitions};
        let mut world = World::new();
        register_runtime(&mut world, 12.0);
        world.insert_resource(PendingPackageTransitions::default());
        world.insert_resource(ActivePackages::default());
        let actor = world.spawn();
        // Ambush (9), built with no `PLDT`/`PLD2` locations: the fixture authors no
        // wait or zone location, so the package wins without a located behavior.
        // (This used to be `PROCEDURE_DIALOGUE + 1`, which is UseWeapon now.)
        const AMBUSH: u32 = 9;
        let packages = vec![pack(0x700, AMBUSH, None)];
        let npc = NpcRecord {
            form_id: 0xAA,
            ai_packages: vec![0x700],
            ..Default::default()
        };
        let mut index = EsmIndex::default();
        for package in packages.iter().cloned() {
            index.packages.insert(package.form_id, package);
        }
        apply_ai_package_behavior(&mut world, actor, &ResolvedNpc::resolve(&npc, &index), &index);
        assert!(
            world.resource::<PendingPackageTransitions>().0.is_empty(),
            "spawn reported a package the actor has not confirmed"
        );
        assert_eq!(world.resource::<ActivePackages>().0.get(&actor), None);

        install_package_records(&mut world, packages);
        ambient_ai_package_system(&world, 0.0);
        assert_eq!(
            world.resource::<PendingPackageTransitions>().0,
            vec![PackageTransition { actor, from: None, to: Some(0x700) }]
        );
        assert_eq!(world.resource::<ActivePackages>().0.get(&actor), Some(&0x700));

        world.resource_mut::<PendingPackageTransitions>().0.clear();
        if let Some(mut runtimes) = world.query_mut::<AmbientPackageRuntime>() {
            runtimes.get_mut(actor).unwrap().last_evaluated_game_minute = None;
        }
        ambient_ai_package_system(&world, 0.0);
        assert!(
            world.resource::<PendingPackageTransitions>().0.is_empty(),
            "an already-reported winner is not reported again"
        );
    }

    /// #5870 — death reports the running package ending; #5864's load drain
    /// forgets everything the outgoing session reported.
    #[test]
    fn death_retires_the_reported_package_and_a_load_discards_reports() {
        use byroredux_scripting::{ActivePackages, PackageTransition, PendingPackageTransitions};
        let mut world = World::new();
        register_runtime(&mut world, 12.0);
        world.insert_resource(PendingPackageTransitions::default());
        world.insert_resource(ActivePackages::default());
        let actor = world.spawn();
        byroredux_scripting::report_package_transition(&world, actor, None, Some(0x700));
        world.resource_mut::<PendingPackageTransitions>().0.clear();
        world.insert(actor, Dead);

        crate::combat::reconcile_dead_actor(&world, actor);
        assert_eq!(
            world.resource::<PendingPackageTransitions>().0,
            vec![PackageTransition { actor, from: Some(0x700), to: None }]
        );
        assert_eq!(world.resource::<ActivePackages>().0.get(&actor), None);
        crate::combat::reconcile_dead_actor(&world, actor);
        assert_eq!(world.resource::<PendingPackageTransitions>().0.len(), 1, "a second reconcile reports nothing");

        byroredux_scripting::report_package_transition(&world, actor, None, Some(0x701));
        byroredux_scripting::discard_package_reports(&world);
        assert!(world.resource::<PendingPackageTransitions>().0.is_empty());
        assert!(world.resource::<ActivePackages>().0.is_empty());
    }
}
