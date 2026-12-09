//! The detection tick (SNK-DET-001; design §4.1): the only producer of
//! detection levels. For every live actor within the row's range of the
//! player it computes, on the detector's own timer, the detection value, the
//! level toward the player and the detector's alert state, and keeps the
//! worst counted detector and the indicator state in [`PlayerDetection`].
//!
//! Registered as the first `Stage::Update` segment, so every consumer reads
//! this frame's levels.

use super::{light, light_level_at, sight};
use crate::systems::flee::FleeState;
use byroredux_core::character::CharacterLevel;
use byroredux_core::ecs::components::{ActorValues, Awareness, GlobalTransform, SleepBehavior, Sneaking};
use byroredux_core::ecs::resource::Resource;
use byroredux_core::ecs::{EntityId, World};
use byroredux_core::math::Vec3;
use byroredux_core::stealth::{
    step_alert, AlertState, DetectionInputs, DetectionLevel, DetectionTerms, IndicatorModel, IndicatorState, LevelContext,
    SneakPerkHook, StealthIndicator, StealthKind, StealthPointInputs, StealthPoints, StealthRules, StrikeValue,
};
use byroredux_plugin::esm::records::EsmIndex;

/// The actor values the formulas read, by their `AVIF` name (`ActorValueNames`): the same records the GECK's
/// codes 6, 42, 48, 49 and 50 name on FO3 / FNV, and Skyrim's of those names. Oblivion authors none; its
/// engine-supplied records answer to the same names (`NightEye` is `NightEyeBonus` there), so they read the
/// actor's values on every game (OAV-USE-001).
const AV_PERCEPTION: &str = "Perception";
const AV_SNEAK: &str = "Sneak";
const AV_INVISIBILITY: &str = "Invisibility";
const AV_CHAMELEON: &str = "Chameleon";
const AV_NIGHT_EYE: &str = "NightEye";
const AV_BLINDNESS: &str = "Blindness";
/// Fallout 4's (#6996): `Fallout4.esm` authors `Agility` and `Invisibility`; `Deafness` is an engine value no
/// master authors, so it reads 0, its default.
const AV_AGILITY: &str = "Agility";
const AV_DEAFNESS: &str = "Deafness";
/// Oblivion's Foot biped slot (`ARMO` `BMDT`): the boots whose weight is the CS formula's movement noise.
const OBLIVION_FOOT_SLOT: u8 = 5;

/// The worst counted detector toward the player: its level, alert state and
/// hostility, and the indicator state it asks for, the highest any counted
/// detector asks for (SNK-HUD-002). An actor flagged by
/// `SetNotShowOnStealthMeter` and not hostile is not counted (SNK-DET-014).
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub(crate) struct PlayerDetection {
    pub(crate) level: DetectionLevel,
    pub(crate) alert: AlertState,
    pub(crate) hostile: bool,
    pub(crate) indicator: IndicatorState,
    pub(crate) detector: Option<EntityId>,
}

impl Resource for PlayerDetection {}

/// The action sound the player made since the last tick (SNK-DET-016): the
/// action rating of the weapon's `VNAM` sound level, written when an attack
/// starts and taken by the next tick.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub(crate) struct PlayerActionNoise {
    pub(crate) rating: f32,
}

impl Resource for PlayerActionNoise {}

/// Install the load order's detection rules (SNK-DET-002) and log the row and
/// every setting it read, naming the ones that fell back to the executable's
/// default (SNK-DX-003).
pub(crate) fn install_stealth_rules(world: &mut World, index: &EsmIndex) {
    let kind = index.character_rules.stealth();
    let (rules, readings) = StealthRules::resolve(kind, |editor_id| index.game_setting_float(editor_id));
    let defaulted: Vec<&str> = readings.iter().filter(|r| !r.authored).map(|r| r.name).collect();
    log::info!(
        "Detection rules: {kind:?} ({} settings, {} from the executable default)",
        readings.len(),
        defaulted.len()
    );
    for reading in &readings {
        log::debug!(
            "  {} = {} ({})",
            reading.name,
            reading.value,
            if reading.authored { "authored" } else { "executable default" }
        );
    }
    world.insert_resource(rules);
    let indicator = StealthIndicator::resolve(
        index.character_rules.indicator(),
        |editor_id| index.game_setting_string(editor_id).map(str::to_owned),
        |editor_id| index.perks.values().find(|perk| perk.editor_id.eq_ignore_ascii_case(editor_id)).map(|perk| perk.form_id),
    );
    log::info!(
        "Detection indicator: {:?} [{}]{}",
        indicator.model.style,
        indicator.labels.iter().map(|label| &**label).collect::<Vec<_>>().join(" / "),
        match indicator.gate {
            byroredux_core::stealth::IndicatorGate::Open => String::new(),
            byroredux_core::stealth::IndicatorGate::Perk(form) => format!(", gated on {form:08X?}"),
        }
    );
    world.insert_resource(indicator);
    world.insert_resource(StealthPoints::full(rules.settings.stealth_point_max));
    world.insert_resource(PlayerDetection::default());
    world.insert_resource(PlayerActionNoise::default());
}

/// The detector's level toward the player (`Lost` when it has none yet).
pub(crate) fn level_toward_player(world: &World, detector: EntityId) -> DetectionLevel {
    world.get::<Awareness>(detector).map_or(DetectionLevel::Lost, |awareness| awareness.level)
}

/// Whether `detector` has seen the player (level Seen): the witness, guard rush
/// and `GetDetected` bar (Q5). Without detection rules installed (no load order
/// yet) there are no levels, and awareness of the player is the actor-to-actor
/// sight test, as on a sight-only row.
pub(crate) fn player_seen_by(world: &World, detector: EntityId) -> bool {
    if world.try_resource::<StealthRules>().is_none() {
        return crate::systems::PlayerEntity::get(world).is_some_and(|player| sight::sees(world, detector, player));
    }
    level_toward_player(world, detector) == DetectionLevel::Seen
}

/// Whether `observer` is aware of `target` (`SightQuery`, hostility, flee):
/// toward the player, the observer's level is Seen (SNK-USE-002, Q5); toward
/// anyone else, the actor-to-actor sight test (Q7).
pub(crate) fn detects(world: &World, observer: EntityId, target: EntityId) -> bool {
    if crate::systems::PlayerEntity::get(world) == Some(target) {
        player_seen_by(world, observer)
    } else {
        sight::sees(world, observer, target)
    }
}

/// Whether `actor` takes nothing in: unconscious, knocked down or switched off. A fleeing actor is held out of
/// the AI too ([`is_incapacitated`](byroredux_scripting::is_incapacitated)), but it is awake and keeps what it saw.
fn senseless(world: &World, actor: EntityId) -> bool {
    byroredux_scripting::is_incapacitated(world, actor) && !world.has::<FleeState>(actor)
}

/// #7865 — an actor that is no longer a detector forgets what it had noticed: its stored [`Awareness`] would
/// otherwise stand as it was when it went down, for `GetDetected` and the strike to read. `acting` is the tick's
/// roster; a fleeing actor is outside it and keeps its record.
fn forget_the_senseless(world: &World, acting: &[EntityId]) {
    let Some(mut gone) = world.query::<Awareness>().map(|all| {
        all.iter().map(|(actor, _)| actor).filter(|actor| !acting.contains(actor)).collect::<Vec<_>>()
    }) else {
        return;
    };
    if let Some(flights) = world.query::<FleeState>() {
        gone.retain(|&actor| flights.get(actor).is_none());
    }
    if !gone.is_empty()
        && let Some(mut all) = world.query_mut::<Awareness>()
    {
        for actor in gone {
            all.remove(actor);
        }
    }
}

/// SNK-ATK-001 — whether `target` is unaware of the player at this moment, by the
/// row's bar (V12). FO3 / FNV re-run the value now, as `Fallout3.exe` does at
/// the strike (`0x845580` calls the per-pair routine afresh); Oblivion and
/// Skyrim read the target's stored value (`Oblivion.exe` `0x5ff23a`,
/// `SkyrimSE.exe` `0x1406a2520`), and Oblivion holds a target fighting the
/// player to `iAICombatMinDetection`. A sight-only row, or no rules installed,
/// answers from the sight test. A [`senseless`] target is unaware whatever the
/// row (#7865).
pub(crate) fn unaware_of_player(world: &World, target: EntityId) -> bool {
    let Some(player) = crate::systems::PlayerEntity::get(world) else {
        return false;
    };
    if senseless(world, target) {
        return true;
    }
    let rules = world.try_resource::<StealthRules>().map(|r| *r);
    let Some(rules) = rules.filter(|rules| rules.kind != StealthKind::SightOnly) else {
        return !sight::sees(world, target, player);
    };
    let fighting = world.get::<byroredux_scripting::AiCombatState>(target).is_some_and(|state| state.target == player);
    let mut awareness = world.get::<Awareness>(target).map(|a| *a).unwrap_or_default();
    if rules.strike_value() == StrikeValue::Fresh {
        let Some(player_at) = world.get::<GlobalTransform>(player).map(|t| t.translation) else {
            return false;
        };
        let target_inputs = player_inputs(world, player, player_at);
        evaluate(world, &rules, target, player, target_inputs, 0.0, &[], sight::in_exterior(world), &mut awareness);
    }
    rules.unaware(awareness.terms.value, fighting)
}

/// One frame of the detection tick.
pub(crate) fn detection_tick_system(world: &World, dt: f32) {
    let Some(rules) = world.try_resource::<StealthRules>().map(|r| *r) else {
        return;
    };
    let Some(player) = crate::systems::PlayerEntity::get(world) else {
        return;
    };
    let Some(player_at) = world.get::<GlobalTransform>(player).map(|t| t.translation) else {
        return;
    };
    let exterior = sight::in_exterior(world);
    let range = rules.range(exterior);
    // Built on the first detector that is due (#7891): most frames none is, and the inputs walk every light.
    let target_sneaking = world.has::<Sneaking>(player);
    let mut target: Option<DetectionInputs> = None;
    let noise = world
        .try_resource_mut::<PlayerActionNoise>()
        .map(|mut noise| std::mem::take(&mut noise.rating))
        .unwrap_or(0.0);
    let events = player_detection_events(world);
    let indicator = world.try_resource::<StealthIndicator>().map(|i| i.model).unwrap_or(IndicatorModel::NONE);
    let points = stealth_points(world);

    let mut summary = PlayerDetection::default();
    let mut hostile_values = HostileValues::default();
    // #7691 — an incapacitated actor does not react to what it detects, so it is no detector.
    let acting = crate::systems::faction_hostility::acting_actors(world);
    forget_the_senseless(world, &acting);
    for detector in acting {
        if detector == player {
            continue;
        }
        let Some(detector_at) = world.get::<GlobalTransform>(detector).map(|t| t.translation) else {
            continue;
        };
        let previous = world.get::<Awareness>(detector).map(|a| *a);
        let distance = pair_distance(&rules, player_at - detector_at);
        if distance > range {
            // Out of range: level Lost; the alert state keeps winding down.
            if let Some(previous) = previous {
                let since = previous.since_noticed + dt;
                let expired = rules.alert_expired(since, points);
                let alert = step_alert(previous.alert, DetectionLevel::Lost, previous.hostile, false, expired);
                write(world, detector, Awareness { level: DetectionLevel::Lost, alert, since_noticed: since, distance, ..previous });
            }
            continue;
        }
        let mut awareness = previous.unwrap_or_default();
        awareness.timer -= dt;
        awareness.since_noticed += dt;
        if previous.is_some() && awareness.timer > 0.0 {
            write(world, detector, awareness);
            fold(world, &indicator, &mut summary, detector, &awareness);
            hostile_values.add(&rules, &awareness, target_sneaking);
            continue;
        }
        let inputs = *target.get_or_insert_with(|| player_inputs(world, player, player_at));
        evaluate(world, &rules, detector, player, inputs, noise, &events, exterior, &mut awareness);
        // Re-armed on its own phase: the remainder carries over (`Fallout3.exe` `0x87445a`); Skyrim draws each
        // period from its range.
        awareness.timer = (awareness.timer + rules.period(period_roll(detector, awareness.since_noticed))).max(0.0);
        write(world, detector, awareness);
        fold(world, &indicator, &mut summary, detector, &awareness);
        hostile_values.add(&rules, &awareness, target_sneaking);
    }
    if let Some(mut detection) = world.try_resource_mut::<PlayerDetection>() {
        *detection = summary;
    }
    if let Some(mut points) = world.try_resource_mut::<StealthPoints>() {
        let inputs = StealthPointInputs {
            highest_hostile_value: hostile_values.highest,
            in_combat: hostile_values.in_combat,
            searching: hostile_values.searching,
            target_sneaking,
            attacked: noise > 0.0,
            detection_event: !events.is_empty(),
            highest_hostile_visual: hostile_values.highest_visual,
            highest_hostile_sound: hostile_values.highest_sound,
            sound_line_of_sight: hostile_values.sound_line_of_sight,
            over_threshold: hostile_values.over_threshold,
            nearest_hostile_distance: hostile_values.nearest,
            exterior,
        };
        rules.step_stealth_points(&mut points, inputs, dt);
    }
}

/// Evaluate one detector toward the player.
#[allow(clippy::too_many_arguments)]
fn evaluate(
    world: &World,
    rules: &StealthRules,
    detector: EntityId,
    player: EntityId,
    target: DetectionInputs,
    noise: f32,
    events: &[(Vec3, f32)],
    exterior: bool,
    awareness: &mut Awareness,
) {
    let points = sight::sight_points(world, detector, player);
    let distance = points.map_or(f32::MAX, |(from, to)| pair_distance(rules, to - from));
    let line_of_sight = points.is_some_and(|_| sight::has_line_of_sight(world, detector, player));
    let in_cone = points.is_some_and(|(from, to)| sight::in_view_cone(world, detector, to - from));
    let (view_angle, view_pitch) = points.and_then(|(from, to)| sight::view_angles(world, detector, to - from)).unwrap_or((0.0, 0.0));
    let hostile = crate::systems::faction_hostility::actor_would_attack(world, detector, player);
    let fighting = world.get::<byroredux_scripting::AiCombatState>(detector).map(|state| state.target);
    let inputs = DetectionInputs {
        distance,
        exterior,
        line_of_sight,
        sees: line_of_sight && in_cone,
        detector_perception: actor_value(world, detector, AV_PERCEPTION),
        detector_sneak_skill: actor_value(world, detector, AV_SNEAK),
        detector_blindness: actor_value(world, detector, AV_BLINDNESS),
        detector_alert: matches!(awareness.alert, AlertState::Alert | AlertState::Lost),
        detector_sleeping: world.has::<SleepBehavior>(detector),
        detector_not_combat_target: fighting.is_some_and(|target| target != player),
        detector_level: world.get::<CharacterLevel>(detector).map_or(1, |level| level.level),
        detector_night_eye: actor_value(world, detector, AV_NIGHT_EYE) > 0.0,
        detector_deafness: actor_value(world, detector, AV_DEAFNESS),
        detector_fighting_target: fighting == Some(player),
        view_angle,
        view_pitch,
        action: noise,
        ..target
    };
    let context = LevelContext {
        hostile,
        target_sneaking: inputs.target_sneaking,
        stealth_points: stealth_points(world),
        distance,
        ..LevelContext::default()
    };
    let perks = |hook, value| detection_perks(world, player, detector, hook, value);
    let (terms, level, mut noticed) = match rules.value_with(&inputs, &perks) {
        Some(terms) => (terms, rules.level(terms.value, LevelContext { terms, ..context }), rules.noticed(terms.value)),
        // A row without a sourced formula answers from the sight test (Q2).
        None => {
            let seen = sight::sees(world, detector, player);
            (DetectionTerms::default(), if seen { DetectionLevel::Seen } else { DetectionLevel::Lost }, false)
        }
    };
    // A detection event the player made (SNK-DET-011): its sound level as the
    // action rating at its own position, heard without the player in sight.
    if let (Some(detector_at), Some(_)) = (world.get::<GlobalTransform>(detector).map(|t| t.translation), rules.value(&inputs)) {
        for &(at, sound_level) in events {
            let heard = DetectionInputs {
                distance: detector_at.distance(at),
                line_of_sight: true,
                sees: false,
                target_moving: false,
                target_running: false,
                action: sound_level,
                ..inputs
            };
            noticed |= rules.value(&heard).is_some_and(|terms| rules.noticed(terms.value));
        }
    }
    if noticed {
        awareness.since_noticed = 0.0;
    }
    let expired = rules.alert_expired(awareness.since_noticed, context.stealth_points);
    awareness.alert = step_alert(awareness.alert, level, hostile, noticed, expired);
    awareness.level = level;
    awareness.terms = terms;
    awareness.distance = distance;
    awareness.line_of_sight = line_of_sight;
    awareness.in_cone = in_cone;
    awareness.hostile = hostile;
}

/// The player's side of the inputs, read once per frame.
fn player_inputs(world: &World, player: EntityId, at: Vec3) -> DetectionInputs {
    let (moving, running) = world
        .try_resource::<crate::interaction::ActionState>()
        .map(|actions| {
            use crate::interaction::InputAction::*;
            let moving = [MoveForward, MoveBackward, StrafeLeft, StrafeRight].into_iter().any(|a| actions.is_held(a));
            (moving, moving && actions.is_held(Sprint))
        })
        .unwrap_or((false, false));
    // SNK-PERK-003 — Silent Running: "If the value is modified to be non-zero, running will be ignored" (GECK).
    // Fallout 4's row also silences movement while sneaking (#6996).
    let silent = byroredux_scripting::perk_entry_points::ignores_running_during_detection(world, player);
    let running = running && !silent;
    let light_level = light_level_at(world, at) * 100.0;
    DetectionInputs {
        target_sneaking: world.has::<Sneaking>(player),
        target_sneak_skill: actor_value(world, player, AV_SNEAK),
        target_chameleon: actor_value(world, player, AV_CHAMELEON),
        target_boot_weight: crate::inventory::equipped_weight_at(world, player, OBLIVION_FOOT_SLOT),
        target_in_combat: byroredux_scripting::is_in_combat(world, player),
        target_swimming: crate::systems::actor_is_swimming(world, player),
        target_level: world.get::<CharacterLevel>(player).map_or(1, |level| level.level),
        target_weight: crate::inventory::equipped_weight(world, player),
        target_moving: moving,
        target_running: running,
        // The engine has walk and sprint: Starfield's sprint is a run that is also a sprint (`0x1419418ea`).
        target_sprinting: running,
        target_stealth_boy: actor_value(world, player, AV_CHAMELEON) > 0.0
            || actor_value(world, player, AV_INVISIBILITY) > 0.0,
        target_invisible: actor_value(world, player, AV_INVISIBILITY) > 0.0,
        target_invisibility: actor_value(world, player, AV_INVISIBILITY),
        target_agility: actor_value(world, player, AV_AGILITY),
        target_silent_movement: silent,
        light_level,
        light_ambient: light::ambient_light(world) * 100.0,
        ..DetectionInputs::default()
    }
}


/// Drain `CreateDetectionEvent`s and keep the player's (owner 0x14) as
/// `(position, sound level)`.
fn player_detection_events(world: &World) -> Vec<(Vec3, f32)> {
    let events = world
        .try_resource_mut::<byroredux_scripting::detection_events::PendingDetectionEvents>()
        .map(|mut pending| std::mem::take(&mut pending.0))
        .unwrap_or_default();
    events
        .into_iter()
        .filter(|event| event.owner == byroredux_scripting::PLAYER_REFERENCE)
        .filter_map(|event| {
            let entity = byroredux_scripting::condition::resolve_entity_by_global_form_id(world, event.source)?;
            let at = world.get::<GlobalTransform>(entity)?.translation;
            Some((at, event.sound_level.clamp(0, 100) as f32))
        })
        .collect()
}

/// `actor`'s current value of the actor value `name` (0 where the load order has no such `AVIF`).
pub(crate) fn actor_value(world: &World, actor: EntityId, name: &str) -> f32 {
    let form = world.try_resource::<byroredux_scripting::ActorValueNames>().and_then(|names| names.resolve(name));
    let Some(form) = form else {
        return 0.0;
    };
    world.get::<ActorValues>(actor).map_or(0.0, |values| values.current(form))
}

/// The row's pair distance for the offset from detector to target (Y-up: `y` is the height).
fn pair_distance(rules: &StealthRules, offset: Vec3) -> f32 {
    rules.pair_distance(offset.x.hypot(offset.z), offset.y)
}

/// SNK-PERK-004 — Skyrim's and Fallout 4's detection entry points (47 light, 48 movement, 57 sneak skill) on
/// the player's perks, the detector on tab 1; the identity on a dialect without them.
fn detection_perks(world: &World, player: EntityId, detector: EntityId, hook: SneakPerkHook, value: f32) -> f32 {
    use byroredux_scripting::perk_entry_points::{compose_detection, PerkCalculation};
    let calculation = match hook {
        SneakPerkHook::DetectionLight => PerkCalculation::DetectionLight,
        SneakPerkHook::DetectionMovement => PerkCalculation::DetectionMovement,
        SneakPerkHook::DetectionSneakSkill => PerkCalculation::DetectionSneakSkill,
    };
    compose_detection(world, player, detector, calculation, value)
}

/// The player's stealth points (full when none are kept: every row but Skyrim).
fn stealth_points(world: &World) -> f32 {
    world.try_resource::<StealthPoints>().map_or(f32::MAX, |points| points.points)
}

/// A deterministic 0..1 roll for a detector's next Skyrim period, from its id and its running clock.
fn period_roll(detector: EntityId, clock: f32) -> f32 {
    let mut x = u64::from(detector).wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ u64::from(clock.to_bits());
    x ^= x >> 33;
    x = x.wrapping_mul(0xFF51_AFD7_ED55_8CCD);
    x ^= x >> 33;
    (x >> 40) as f32 / (1u64 << 24) as f32
}

/// The aggressive detectors' summary the stealth points step on (CK *Stealth Points*: "the current MAXIMUM
/// detection level of all AGGRESSIVE actors"); Fallout 4 steps on the visual and sound levels apart (#6996).
#[derive(Default)]
struct HostileValues {
    highest: Option<f32>,
    in_combat: bool,
    searching: bool,
    highest_visual: Option<f32>,
    highest_sound: Option<f32>,
    sound_line_of_sight: bool,
    over_threshold: bool,
    nearest: Option<f32>,
}

impl HostileValues {
    fn add(&mut self, rules: &StealthRules, awareness: &Awareness, target_sneaking: bool) {
        if !awareness.hostile {
            return;
        }
        let max = |slot: Option<f32>, value: f32| Some(slot.map_or(value, |v| v.max(value)));
        let terms = awareness.terms;
        self.highest = max(self.highest, terms.value);
        self.highest_visual = max(self.highest_visual, terms.visual);
        self.highest_sound = max(self.highest_sound, terms.sound);
        self.sound_line_of_sight |= awareness.line_of_sight && terms.sound >= 0.0;
        self.over_threshold |= terms.value > 0.0 && rules.exceeds_stealth_thresholds(&terms, awareness.distance, target_sneaking);
        self.nearest = Some(self.nearest.map_or(awareness.distance, |d| d.min(awareness.distance)));
        self.in_combat |= awareness.alert == AlertState::Combat;
        self.searching |= awareness.alert == AlertState::Lost;
    }
}

fn write(world: &World, detector: EntityId, awareness: Awareness) {
    if let Some(mut storage) = world.query_mut::<Awareness>() {
        storage.insert(detector, awareness);
    }
}

/// Fold one detector into the summary: the highest indicator state wins, then
/// the higher level, then the later alert state.
pub(crate) fn fold(world: &World, indicator: &IndicatorModel, summary: &mut PlayerDetection, detector: EntityId, awareness: &Awareness) {
    if !awareness.hostile && byroredux_scripting::is_hidden_from_stealth_meter(world, detector) {
        return;
    }
    let rank = |alert: AlertState| match alert {
        AlertState::Normal => 0,
        AlertState::Alert => 1,
        AlertState::Lost => 2,
        AlertState::Combat => 3,
    };
    let state = indicator.state(awareness.level, awareness.alert, awareness.hostile);
    let better =
        (state, awareness.level, rank(awareness.alert)) > (summary.indicator, summary.level, rank(summary.alert));
    if summary.detector.is_none() || better {
        *summary = PlayerDetection {
            level: awareness.level,
            alert: awareness.alert,
            hostile: awareness.hostile,
            indicator: state,
            detector: Some(detector),
        };
    }
}

/// SNK-USE-008 — a detector that discovers a dead body turns Alert (when it is
/// hostile to the player; a friendly one stays Normal, `step_alert`), and its
/// alert timer restarts.
pub(crate) fn alert_on_discovery(world: &World, detector: EntityId) {
    let Some(player) = crate::systems::PlayerEntity::get(world) else {
        return;
    };
    let hostile = crate::systems::faction_hostility::actor_would_attack(world, detector, player);
    let mut awareness = world.get::<Awareness>(detector).map(|a| *a).unwrap_or_default();
    awareness.hostile = hostile;
    awareness.since_noticed = 0.0;
    awareness.alert = step_alert(awareness.alert, awareness.level, hostile, true, false);
    write(world, detector, awareness);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::detection::DetectionConfig;
    use byroredux_core::math::Quat;
    use byroredux_core::stealth::{StealthKind, StealthRules};

    /// A detector facing the player 400 BU away down −Z, in an interior with no physics (nothing occludes).
    fn scene(kind: StealthKind) -> (World, EntityId, EntityId) {
        let mut world = World::new();
        world.register::<GlobalTransform>();
        world.register::<Awareness>();
        world.register::<Sneaking>();
        world.register::<crate::systems::faction_hostility::CombatDisposition>();
        world.register::<byroredux_core::ecs::components::Dead>();
        let player = world.spawn();
        world.insert(player, GlobalTransform::new(Vec3::new(0.0, 0.0, -400.0), Quat::IDENTITY, 1.0));
        world.insert_resource(crate::systems::PlayerEntity(Some(player)));
        // A bright lamp on the player: light level 1 (100 in the formula's range).
        world.register::<byroredux_core::ecs::components::LightSource>();
        let lamp = world.spawn();
        world.insert(lamp, GlobalTransform::new(Vec3::new(0.0, 0.0, -400.0), Quat::IDENTITY, 1.0));
        world.insert(
            lamp,
            byroredux_core::ecs::components::LightSource {
                emitter: byroredux_core::lighting::Emitter::from_legacy_world_units(
                    512.0,
                    [1.0, 1.0, 1.0],
                    byroredux_core::lighting::EmitterKind::Point,
                    [0.0; 3],
                    0.0,
                    1.0,
                    byroredux_core::lighting::VisibilityMask::for_legacy_local_light(),
                ),
                ..Default::default()
            },
        );
        let detector = world.spawn();
        world.insert(detector, GlobalTransform::new(Vec3::ZERO, Quat::IDENTITY, 1.0));
        world.insert(
            detector,
            crate::systems::faction_hostility::CombatDisposition(byroredux_plugin::esm::records::ActorAiData {
                aggression: byroredux_plugin::esm::records::Aggression::Unaggressive,
                confidence: byroredux_plugin::esm::records::Confidence::Average,
                responsibility: None,
                attack_radius: None,
            }),
        );
        world.insert_resource(StealthRules::resolve(kind, |name| match name {
            "fSneakBaseValue" => Some(-35.0),
            "fSneakMaxDistance" => Some(2500.0),
            _ => None,
        }).0);
        world.insert_resource(DetectionConfig { max_distance: 2500.0, exterior_mult: 2.0 });
        world.insert_resource(PlayerDetection::default());
        world.insert_resource(PlayerActionNoise::default());
        (world, player, detector)
    }

    /// SNK-DET-001: the tick writes a level toward the player and the summary; a fresh detector is
    /// evaluated at once and then waits its own period (SNK-DET-006).
    #[test]
    fn the_tick_writes_each_detectors_level_on_its_own_timer() {
        let (world, player, detector) = scene(StealthKind::FalloutNv);
        detection_tick_system(&world, 0.016);
        let first = *world.get::<Awareness>(detector).expect("evaluated on first sight");
        assert!(first.timer > 0.0 && first.timer <= 0.3 + 1e-6, "re-armed to the period");
        assert!(first.line_of_sight && first.in_cone);
        assert_eq!(world.resource::<PlayerDetection>().detector, Some(detector));
        // Standing in the light, facing the detector, unsneaking: seen.
        assert_eq!(first.level, DetectionLevel::Seen, "{:?}", first.terms);
        assert!(player_seen_by(&world, detector));
        assert!(detects(&world, detector, player));

        // Sneaking, out of the cone (the detector turns away): below Seen.
        world.query_mut::<Sneaking>().unwrap().insert(player, Sneaking);
        world.query_mut::<GlobalTransform>().unwrap().insert(
            detector,
            GlobalTransform::new(Vec3::ZERO, Quat::from_rotation_y(std::f32::consts::PI), 1.0),
        );
        detection_tick_system(&world, 0.1);
        assert_eq!(world.get::<Awareness>(detector).unwrap().level, DetectionLevel::Seen, "the timer has not run out");
        detection_tick_system(&world, 0.3);
        let turned = *world.get::<Awareness>(detector).unwrap();
        assert!(!turned.in_cone, "190° cone, player straight behind");
        assert_eq!(turned.level, DetectionLevel::Lost, "{:?}", turned.terms);
        assert!(!detects(&world, detector, player));
    }

    /// #7691 — "an unconscious actor does not react to what it detects" (CK *SetUnconscious*): it is no
    /// detector, so it takes no level toward the player and stays out of the summary, and a witness count
    /// built on `player_seen_by` cannot include it. Awake again, it is evaluated like any other.
    #[test]
    fn an_incapacitated_actor_is_no_detector() {
        let (mut world, _player, detector) = scene(StealthKind::FalloutNv);
        world.register::<byroredux_scripting::ActorControlState>();
        assert!(byroredux_scripting::update_actor_control(&world, detector, |state| state.set_unconscious(true)));
        detection_tick_system(&world, 0.016);
        assert!(world.get::<Awareness>(detector).is_none(), "no level while unconscious");
        assert_eq!(world.resource::<PlayerDetection>().detector, None, "and not in the summary");
        assert!(!player_seen_by(&world, detector));

        byroredux_scripting::update_actor_control(&world, detector, |state| state.set_unconscious(false));
        detection_tick_system(&world, 0.016);
        assert_eq!(world.get::<Awareness>(detector).map(|a| a.level), Some(DetectionLevel::Seen));
    }

    /// #7865 — an actor knocked out after it saw the player forgets it, and is struck as unaware on every row,
    /// including FO3 / FNV, which re-run the value at the strike. A fleeing one is awake and keeps its record.
    #[test]
    fn knocking_out_an_aware_detector_clears_its_awareness_but_fleeing_does_not() {
        for kind in [StealthKind::Oblivion, StealthKind::Skyrim, StealthKind::FalloutNv, StealthKind::SightOnly] {
            let (mut world, _player, detector) = scene(kind);
            world.register::<byroredux_scripting::ActorControlState>();
            world.register::<byroredux_scripting::AiSuspended>();
            world.register::<FleeState>();
            detection_tick_system(&world, 0.016);
            assert!(world.get::<Awareness>(detector).is_some(), "{kind:?}: evaluated while awake");

            world.insert(detector, byroredux_scripting::AiSuspended);
            world.insert(detector, FleeState { flight: crate::systems::flee::Flight::To(detector), blocked: 0.0, headway: Default::default() });
            detection_tick_system(&world, 0.016);
            assert!(world.get::<Awareness>(detector).is_some(), "{kind:?}: a fleeing actor remembers");
            world.remove::<byroredux_scripting::AiSuspended>(detector);
            world.remove::<FleeState>(detector);

            byroredux_scripting::update_actor_control(&world, detector, |state| state.set_unconscious(true));
            assert!(unaware_of_player(&world, detector), "{kind:?}: unaware before the tick runs");
            detection_tick_system(&world, 0.016);
            assert!(world.get::<Awareness>(detector).is_none(), "{kind:?}: forgotten");
            assert!(!player_seen_by(&world, detector));
        }
    }

    #[test]
    fn oblivion_detection_reads_the_installed_actor_values() {
        use byroredux_plugin::esm::{reader::{GameKind, GlobalSlot}, records::EsmIndex};
        let (mut world, player, detector) = scene(StealthKind::Oblivion);
        let mut index = EsmIndex { game: GameKind::Oblivion, ..Default::default() };
        index.install_oblivion_actor_values(GlobalSlot::Regular(1)).unwrap();
        byroredux_scripting::install_actor_value_names(&mut world, &index);
        let key = |name| index.actor_value_form_id(name).unwrap();
        let sneak = key("Sneak");
        let chameleon = key("Chameleon");
        let blindness = key("Blindness");
        let night_eye = key("NightEyeBonus");
        world.insert(player, Sneaking);
        world.insert(player, ActorValues::from_pairs([(sneak, 20.0), (chameleon, 0.0)]));
        world.insert(detector, ActorValues::from_pairs([(sneak, 50.0), (blindness, 0.0), (night_eye, 0.0)]));
        detection_tick_system(&world, 1.0);
        let before = world.get::<Awareness>(detector).unwrap().terms;
        assert!(before.visual > 0.0 && before.skill != 0.0, "{before:?}");

        world.get_mut::<ActorValues>(player).unwrap().set_base(sneak, 40.0);
        detection_tick_system(&world, 1.0);
        let sneak_changed = world.get::<Awareness>(detector).unwrap().terms;
        assert!(sneak_changed.skill < before.skill);

        world.get_mut::<ActorValues>(detector).unwrap().set_base(night_eye, 1.0);
        detection_tick_system(&world, 1.0);
        let night = world.get::<Awareness>(detector).unwrap().terms;
        assert!(night.visual > sneak_changed.visual, "NightEyeBonus must feed the NightEye input");

        world.get_mut::<ActorValues>(player).unwrap().set_base(chameleon, 50.0);
        detection_tick_system(&world, 1.0);
        let camouflaged = world.get::<Awareness>(detector).unwrap().terms;
        assert!(camouflaged.visual < night.visual);
        world.get_mut::<ActorValues>(detector).unwrap().set_base(blindness, 50.0);
        detection_tick_system(&world, 1.0);
        let blinded = world.get::<Awareness>(detector).unwrap().terms;
        assert!(blinded.visual < camouflaged.visual);
    }

    /// SNK-USE-010 (`detection.getdetectionlevel-player-target`): `GetDetectionLevel` / `GetDetected`
    /// toward the player answer the caller's real level through `SightQuery`, where the original
    /// answered 0. Boot installs `detects` as the query.
    #[test]
    fn get_detection_level_toward_the_player_answers_the_real_level() {
        let (world, player, detector) = scene(StealthKind::Fallout3);
        let seen = Awareness { level: DetectionLevel::Seen, ..Awareness::default() };
        world.query_mut::<Awareness>().unwrap().insert(detector, seen);
        let query = byroredux_scripting::SightQuery(detects);
        assert!((query.0)(&world, detector, player), "Seen toward the player answers 3 / 1");
        world.query_mut::<Awareness>().unwrap().insert(detector, Awareness::default());
        assert!(!(query.0)(&world, detector, player), "level Lost answers 0");
        let boot = include_str!("../boot/world.rs");
        assert!(boot.contains("byroredux_scripting::SightQuery(crate::detection::detects)"));
    }

    /// #6996 — the Fallout 4 row levels from its own sound and visual values: facing the lit player, seen;
    /// turned away, the visual term drops to its base and the quiet sound level stays below 0.
    #[test]
    fn the_fallout4_row_levels_from_its_split_values() {
        let (world, _, detector) = scene(StealthKind::Fallout4);
        detection_tick_system(&world, 0.016);
        let facing = *world.get::<Awareness>(detector).unwrap();
        assert_eq!(facing.level, DetectionLevel::Seen, "{:?}", facing.terms);
        assert!(facing.terms.visual > 0.0 && facing.terms.sound < 0.0, "{:?}", facing.terms);
        assert!(facing.timer >= 1.0 && facing.timer <= 2.0, "fDetectionUpdateTime 1-2 s");
        world.query_mut::<GlobalTransform>().unwrap().insert(
            detector,
            GlobalTransform::new(Vec3::ZERO, Quat::from_rotation_y(std::f32::consts::PI), 1.0),
        );
        detection_tick_system(&world, 2.0);
        let away = *world.get::<Awareness>(detector).unwrap();
        assert_eq!((away.level, away.terms.visual), (DetectionLevel::Lost, -20.0), "{:?}", away.terms);
    }

    /// A sight-only row (Oblivion and Skyrim until Phase 5) answers the level from the sight test.
    #[test]
    fn a_sight_only_row_levels_from_the_sight_test() {
        let (world, _, detector) = scene(StealthKind::SightOnly);
        detection_tick_system(&world, 0.016);
        let awareness = *world.get::<Awareness>(detector).unwrap();
        assert_eq!(awareness.level, DetectionLevel::Seen);
        assert_eq!(awareness.terms, DetectionTerms::default(), "no formula terms");
    }
}
