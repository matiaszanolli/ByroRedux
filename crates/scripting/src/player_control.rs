//! Canonical player/actor control state written by Papyrus fragments.
//!
//! Skyrim's startup scripts selectively disable control domains, restrain the
//! player actor, and hand movement to AI. Keeping those as explicit ECS state
//! lets the app input/controller layer consume the same state without hosting
//! Papyrus-specific logic.

use byroredux_core::ecs::components::ActorValues;
use byroredux_core::ecs::resource::Resource;
use byroredux_core::ecs::sparse_set::SparseSetStorage;
use byroredux_core::ecs::storage::{Component, EntityId};
use byroredux_core::ecs::world::World;

/// Control domains selected by `EnablePlayerControls` /
/// `DisablePlayerControls`. A selected domain is assigned the call's enabled
/// value; an unselected domain is left untouched.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[cfg_attr(feature = "save", derive(serde::Serialize, serde::Deserialize))]
pub struct PlayerControlSelection {
    pub movement: bool,
    pub fighting: bool,
    pub camera_switching: bool,
    pub looking: bool,
    pub sneaking: bool,
    pub menu: bool,
    pub activation: bool,
    pub journal_tabs: bool,
    pub pov_type: i32,
}

impl PlayerControlSelection {
    /// `Game.EnablePlayerControls` defaults (CK wiki): every domain true.
    /// The two global functions do NOT share a default table —
    /// `DisablePlayerControls` defaults camera/looking/sneaking and the
    /// journal tabs to false (#5651). Compiled calls fill absent
    /// arguments from their own function's table, so the single shared
    /// `PAPYRUS_DEFAULT` this replaced (camera/looking/sneaking from
    /// Enable, journal tabs from Disable) matched neither signature.
    pub const ENABLE_PLAYER_CONTROLS_DEFAULT: Self = Self {
        movement: true,
        fighting: true,
        camera_switching: true,
        looking: true,
        sneaking: true,
        menu: true,
        activation: true,
        journal_tabs: true,
        pov_type: 0,
    };

    /// `Game.DisablePlayerControls` defaults (CK wiki): camera switching,
    /// looking, sneaking and the journal tabs false, everything else true.
    pub const DISABLE_PLAYER_CONTROLS_DEFAULT: Self = Self {
        movement: true,
        fighting: true,
        camera_switching: false,
        looking: false,
        sneaking: false,
        menu: true,
        activation: true,
        journal_tabs: false,
        pov_type: 0,
    };
}

/// Engine-facing state of every player input domain plus cinematic modes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[cfg_attr(feature = "save", derive(serde::Serialize, serde::Deserialize))]
pub struct PlayerControlState {
    pub movement_enabled: bool,
    pub fighting_enabled: bool,
    pub camera_switching_enabled: bool,
    pub looking_enabled: bool,
    pub sneaking_enabled: bool,
    pub menu_enabled: bool,
    pub activation_enabled: bool,
    pub journal_tabs_enabled: bool,
    pub disabled_pov_type: i32,
    pub ai_driven: bool,
    pub hud_cart_mode: bool,
}

impl Default for PlayerControlState {
    fn default() -> Self {
        Self {
            movement_enabled: true,
            fighting_enabled: true,
            camera_switching_enabled: true,
            looking_enabled: true,
            sneaking_enabled: true,
            menu_enabled: true,
            activation_enabled: true,
            journal_tabs_enabled: true,
            disabled_pov_type: 0,
            ai_driven: false,
            hud_cart_mode: false,
        }
    }
}

impl Resource for PlayerControlState {}

impl PlayerControlState {
    pub fn apply_selection(&mut self, enabled: bool, selection: PlayerControlSelection) {
        if selection.movement {
            self.movement_enabled = enabled;
        }
        if selection.fighting {
            self.fighting_enabled = enabled;
        }
        if selection.camera_switching {
            self.camera_switching_enabled = enabled;
        }
        if selection.looking {
            self.looking_enabled = enabled;
        }
        if selection.sneaking {
            self.sneaking_enabled = enabled;
        }
        if selection.menu {
            self.menu_enabled = enabled;
        }
        if selection.activation {
            self.activation_enabled = enabled;
        }
        if selection.journal_tabs {
            self.journal_tabs_enabled = enabled;
        }
        self.disabled_pov_type = selection.pov_type;
    }
}

/// Per-actor state written by `Actor.SetRestrained`, `Actor.SetUnconscious`,
/// `Actor.SetGhost` and `Actor.SetNotShowOnStealthMeter`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
#[cfg_attr(feature = "save", derive(serde::Serialize, serde::Deserialize))]
pub struct ActorControlState {
    pub restrained: bool,
    /// #5017 — `Actor.SetUnconscious`, and FO4+'s ACHR "Starts Unconscious".
    /// Per the Creation Kit (`SetUnconscious - Actor`), an unconscious actor
    /// cannot move or "think" (pick packages, yell alarms), cannot be talked
    /// to or pickpocketed, and does not react to what it detects. It does not
    /// turn hostile when attacked, but does once conscious again. Mutually
    /// exclusive with [`Self::restrained`]: see [`Self::set_unconscious`].
    pub unconscious: bool,
    /// M47.2 — `Actor.SetGhost`. The CS / GECK *SetGhost* pages: a ghost
    /// "will not enter combat", "cannot be harmed by a weapon or spell in any
    /// way" and "will not be affected by any new magic effects", but "can
    /// inflict damage", "will be hurt by water damage and some traps", and
    /// "is still able to talk".
    pub ghost: bool,
    /// M65 (SNK-DET-014) — `Actor.SetNotShowOnStealthMeter`: "Sets this actor
    /// to not affect the detection level on the stealth meter if he is not
    /// hostile to the player" (CK *SetNotShowOnStealthMeter - Actor*). Only the
    /// indicator reads it; the actor's level still feeds every other consumer.
    pub not_shown_on_stealth_meter: bool,
}

impl ActorControlState {
    /// Flag or clear restrained. Flagging it clears unconscious: the
    /// Creation Kit states the two cannot hold at once.
    pub fn set_restrained(&mut self, restrained: bool) {
        self.restrained = restrained;
        if restrained {
            self.unconscious = false;
        }
    }

    /// Flag or clear unconscious. Flagging it clears restrained.
    pub fn set_unconscious(&mut self, unconscious: bool) {
        self.unconscious = unconscious;
        if unconscious {
            self.restrained = false;
        }
    }
}

impl Component for ActorControlState {
    type Storage = SparseSetStorage<Self>;
}

/// An actor the engine has taken out of the AI for now: down after a `PushActorAway`, or running from
/// a `ForceFlee`. Like an unconscious one it neither walks a package nor starts a fight. Present only
/// while the system that put it there owns the actor. `NOT_SAVED_BY_DESIGN`: transient.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct AiSuspended;

impl Component for AiSuspended {
    type Storage = SparseSetStorage<Self>;
}

/// Whether `entity` is unconscious (#5017). No `ActorControlState` means
/// conscious. An actor in bleedout counts (M47.2): the CK *Kill* page calls
/// bleedout an essential actor's "temporary 'bleedout' state" of being
/// unconscious.
pub fn is_unconscious(world: &World, entity: EntityId) -> bool {
    world
        .get::<ActorControlState>(entity)
        .is_some_and(|state| state.unconscious)
        || crate::bleedout::is_bleeding_out(world, entity)
}

/// Whether `entity` is paralyzed: its `Paralysis` actor value reads above zero (GECK *Stats List*:
/// "If nonzero, the actor is paralyzed"; the base effect archetype sets it to 1 for its duration).
/// `GetKnockedState` already reads the same value; this is the gameplay-control half.
pub fn is_paralyzed(world: &World, entity: EntityId) -> bool {
    let Some(avif) = world
        .try_resource::<crate::ActorValueNames>()
        .and_then(|names| names.resolve("Paralysis"))
    else {
        return false;
    };
    world
        .get::<ActorValues>(entity)
        .is_some_and(|values| values.get(avif).is_some_and(|value| value.current() > 0.0))
}

/// Whether `entity` is in the set [`collect_unconscious`] gathers: unconscious (bleedout included),
/// held out of the AI by the engine ([`AiSuspended`]: knocked down, running from a `ForceFlee`),
/// paralyzed (`Paralysis` actor value), or switched off by a script (`SetActorsAI 0`). The scalar of
/// that bulk form — a per-frame scan uses one, an activation path the other, and #6287 was the two
/// disagreeing — so they share the pieces and `incapacity_scalar_and_bulk_forms_agree` pins them
/// against each other over the state matrix. [`is_unconscious`] stays the strict question ("is it
/// unconscious"), which the ObScript query functions answer; a fleeing or paralyzed actor is
/// incapacitated, not unconscious.
pub fn is_incapacitated(world: &World, entity: EntityId) -> bool {
    is_unconscious(world, entity)
        || world.get::<AiSuspended>(entity).is_some()
        || is_paralyzed(world, entity)
        || crate::obscript_more::ai_disabled_actors(world).contains(&entity)
}

/// Whether `entity` is kept off the stealth meter while not hostile to the
/// player (M65, SNK-DET-014).
pub fn is_hidden_from_stealth_meter(world: &World, entity: EntityId) -> bool {
    world
        .get::<ActorControlState>(entity)
        .is_some_and(|state| state.not_shown_on_stealth_meter)
}

/// Whether `entity` is a ghost (M47.2, `SetGhost`).
pub fn is_ghost(world: &World, entity: EntityId) -> bool {
    world
        .get::<ActorControlState>(entity)
        .is_some_and(|state| state.ghost)
}

/// Every ghost, collected before a per-frame system takes its own queries
/// (the [`collect_unconscious`] discipline).
pub fn collect_ghosts(world: &World, out: &mut Vec<EntityId>) {
    out.clear();
    if let Some(states) = world.query::<ActorControlState>() {
        out.extend(
            states
                .iter()
                .filter(|(_, state)| state.ghost)
                .map(|(entity, _)| entity),
        );
    }
}

/// Refill `out` with every restrained actor (`SetRestrained`), taking one guard and dropping it before
/// returning (the [`collect_unconscious`] discipline). Restrained is not incapacitated: the actor still
/// "thinks" and talks (#7690), so this set is read beside [`collect_unconscious`], never folded into it.
pub fn collect_restrained(world: &World, out: &mut Vec<EntityId>) {
    out.clear();
    if let Some(states) = world.query::<ActorControlState>() {
        out.extend(states.iter().filter(|(_, state)| state.restrained).map(|(entity, _)| entity));
    }
}

/// Whether a restrained actor can still be in a fight where it stands (#7690). The GECK *SetRestrained*
/// page (Oblivion, FO3, FNV): the actor "will not move from their current position, or enter combat".
/// The Creation Kit page (Skyrim and later) says it "will not move from their current position, but will
/// continue to 'think'" and names no combat rule, so there it keeps fighting what is within reach and
/// only loses its legs. An unknown game takes the documented GECK rule, as [`ScriptGame`] never assumes one.
pub fn restrained_actors_may_fight(world: &World) -> bool {
    use byroredux_plugin::esm::reader::GameKind;
    world.try_resource::<crate::ScriptGame>().is_some_and(|game| {
        matches!(game.0, GameKind::Skyrim | GameKind::Fallout4 | GameKind::Fallout76 | GameKind::Starfield)
    })
}

/// Refill `out` with every incapacitated entity — unconscious (bleedout included),
/// [`AiSuspended`], paralyzed, or `SetActorsAI 0` ([`is_incapacitated`] is its scalar) — taking
/// one guard at a time and dropping each before returning (#5017). Per-frame
/// systems collect this first, so they never take the guards while holding
/// their own queries.
pub fn collect_unconscious(world: &World, out: &mut Vec<EntityId>) {
    out.clear();
    if let Some(states) = world.query::<ActorControlState>() {
        out.extend(
            states
                .iter()
                .filter(|(_, state)| state.unconscious)
                .map(|(entity, _)| entity),
        );
    }
    if let Some(held) = world.query::<AiSuspended>() {
        for (entity, _) in held.iter() {
            if !out.contains(&entity) {
                out.push(entity);
            }
        }
    }
    // `SetActorsAI 0`: "turns off and on the processing of an actor" (GECK).
    for entity in crate::obscript_more::ai_disabled_actors(world) {
        if !out.contains(&entity) {
            out.push(entity);
        }
    }
    if let Some(bleedouts) = world.query::<crate::bleedout::Bleedout>() {
        out.extend(
            bleedouts
                .iter()
                .map(|(entity, _)| entity)
                .filter(|entity| !out.contains(entity))
                .collect::<Vec<_>>(),
        );
    }
    if let Some(avif) = world
        .try_resource::<crate::ActorValueNames>()
        .and_then(|names| names.resolve("Paralysis"))
        && let Some(values) = world.query::<ActorValues>()
    {
        for (entity, values) in values.iter() {
            if values.get(avif).is_some_and(|value| value.current() > 0.0) && !out.contains(&entity) {
                out.push(entity);
            }
        }
    }
}

/// Apply `f` to `entity`'s `ActorControlState`, inserting a default one
/// first. `false` when the storage is not registered.
pub fn update_actor_control(
    world: &World,
    entity: EntityId,
    f: impl FnOnce(&mut ActorControlState),
) -> bool {
    let Some(mut states) = world.query_mut::<ActorControlState>() else {
        return false;
    };
    match states.get_mut(entity) {
        Some(state) => f(state),
        None => {
            let mut state = ActorControlState::default();
            f(&mut state);
            states.insert(entity, state);
        }
    }
    true
}

pub fn register(world: &mut World) {
    world.register::<ActorControlState>();
    world.init_resource::<PlayerControlState>();
}

/// #6705 — this subsystem's saved column(s). Called by the binary's `build_save_registry` in its
/// row order (the schema fingerprint is order-sensitive).
#[cfg(feature = "save")]
pub fn register_saved(registry: &mut byroredux_save::SaveRegistry) {
    // #2292 / SAVE-D1-09 — `Actor.SetRestrained` per-actor lock. Plain
    // bool, delta-safe. Pre-fix a save taken while an NPC was restrained
    // silently freed it on reload. #5052 — replacing: the first
    // `SetRestrained` inserts it lazily on the process-lifetime player,
    // so loading a save with no row must clear a live restraint rather
    // than leave the player unable to move.
    registry.register_replacing_component::<ActorControlState>("ActorControlState");
}

/// #6705 — this subsystem's saved column(s). Called by the binary's `build_save_registry` in its
/// row order (the schema fingerprint is order-sensitive).
#[cfg(feature = "save")]
pub fn register_saved_player_control_state(registry: &mut byroredux_save::SaveRegistry) {
    // #2292 / SAVE-D1-09 — `Game.EnablePlayerControls`/
    // `DisablePlayerControls` lock state. Plain bool/i32 fields,
    // delta-safe. Pre-fix a save taken mid-scripted-sequence (controls
    // locked) silently reset to all-enabled on reload.
    registry.register_resource::<PlayerControlState>("PlayerControlState");
}

#[cfg(test)]
mod tests {
    use super::*;

    /// #5017 — the Creation Kit: "flagging the actor as unconscious unflags
    /// it as restrained, and vice versa". Clearing one leaves the other.
    #[test]
    fn unconscious_and_restrained_are_mutually_exclusive() {
        let mut state = ActorControlState::default();
        state.set_restrained(true);
        state.set_unconscious(true);
        assert!(state.unconscious && !state.restrained);
        state.set_restrained(true);
        assert!(state.restrained && !state.unconscious);
        state.set_unconscious(false);
        assert!(state.restrained, "clearing unconscious leaves restrained");
    }

    #[test]
    fn selective_disable_leaves_unselected_domains_untouched() {
        let mut state = PlayerControlState::default();
        state.apply_selection(
            false,
            PlayerControlSelection {
                movement: true,
                fighting: false,
                looking: true,
                ..PlayerControlSelection::DISABLE_PLAYER_CONTROLS_DEFAULT
            },
        );

        assert!(!state.movement_enabled);
        assert!(state.fighting_enabled);
        assert!(!state.looking_enabled);
        assert!(state.journal_tabs_enabled);
    }
}
