//! M47.2 — what an actor base record says about the actor, for the natives that
//! read it: `ActorBase.GetSex()` ("the actor's sex": -1 None, 0 Male, 1 Female)
//! and `GetVoiceType()` ("the VoiceType for this actor or talking activator").
//!
//! The sex is the `ACBS` flags' bit 0 (the Female flag, on every game that
//! authors `ACBS`), the voice type the `NPC_`'s `VTCK`. SKSE's `SetVoiceType`
//! overrides that field for the running session, including across cell loads.
//!
//! #6228 — both are "Use Traits" fields, so an *actor's* sex and voice
//! ([`is_female`], [`voice_type`]: `GetIsSex`, `GetVoiceType`) come from its
//! base's Use-Traits terminal, the record its body was spawned from. A base
//! form's own [`ActorBaseTrait`] stays the record's own flags: CK *GetSex -
//! ActorBase* sends a leveled actor's sex through `GetLeveledActorBase`
//! ([`leveled_actor_base`]), not `GetActorBase`.

use std::borrow::Cow;
use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use byroredux_core::ecs::resource::Resource;
use byroredux_core::ecs::sparse_set::SparseSetStorage;
use byroredux_core::ecs::storage::{Component, EntityId};
use byroredux_core::ecs::world::World;
use byroredux_plugin::esm::records::actor::LeveledPick;
use byroredux_plugin::esm::records::{EsmIndex, NpcRecord};

/// #8108 — what a placed actor's template list generated, for the readers that
/// start from the entity's base form. `traits` is the record its body was
/// spawned from. `NOT_SAVED_BY_DESIGN`: each spawn stamps it again from the
/// saved pick.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct GeneratedActor {
    pub pick: LeveledPick,
    pub traits: u32,
}

impl Component for GeneratedActor {
    type Storage = SparseSetStorage<Self>;
}

/// `shell` as `entity` was spawned from it: with its pick, when it rolled one.
pub fn generated_shell<'a>(world: &World, entity: EntityId, shell: &'a NpcRecord) -> Cow<'a, NpcRecord> {
    match world.get::<GeneratedActor>(entity) {
        Some(generated) => Cow::Owned(NpcRecord { leveled_pick: Some(generated.pick), ..shell.clone() }),
        None => Cow::Borrowed(shell),
    }
}

/// One `NPC_` base's traits.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ActorBaseTrait {
    pub female: bool,
    /// ACBS flag `0x20` ("Unique", xEdit `wbDefinitionsTES5`): `ActorBase.IsUnique`.
    pub unique: bool,
    /// The `VTCK` voice type; `0` when the record authors none.
    pub voice: u32,
    /// `CREA`'s `wbCreatureTypeEnum` value (0 Animal ... 7 Giant); `None` for an `NPC_`.
    pub creature_type: Option<u8>,
    /// The base's "Use Traits" terminal (itself when untemplated): the
    /// leveled actor base an actor of this base is (#6228).
    pub traits_base: u32,
}

/// Every `NPC_` base's traits, by base FormID.
#[derive(Debug, Default, Clone)]
pub struct ActorBaseTraits {
    authored: Arc<HashMap<u32, ActorBaseTrait>>,
    voice_types: Arc<HashSet<u32>>,
    voice_overrides: HashMap<u32, u32>,
}

impl Resource for ActorBaseTraits {}

impl ActorBaseTraits {
    pub fn get(&self, base: u32) -> Option<ActorBaseTrait> {
        let mut traits = *self.authored.get(&base)?;
        if let Some(&voice) = self.voice_overrides.get(&base) {
            traits.voice = voice;
        }
        Some(traits)
    }

    /// SKSE64 writes the exact `TESNPC` base's voice pointer. `0` clears it.
    pub(crate) fn set_voice_type(&mut self, base: u32, voice: u32) -> bool {
        if !self.authored.get(&base).is_some_and(|traits| traits.creature_type.is_none())
            || (voice != 0 && !self.voice_types.contains(&voice))
        {
            return false;
        }
        self.voice_overrides.insert(base, voice);
        true
    }
}

/// Install the load order's actor base traits; returns how many bases.
///
/// M65 (#6912) — FO3 / FNV / Oblivion keep their creatures in `EsmIndex::creatures`, not `npcs`, so both maps
/// feed the table: without the creatures every `CREA` read no creature type, `GetIsCreatureType` answered 0 for
/// every creature, and Robotics Expert (target tab `GetIsCreatureType 6`) could never be offered.
pub fn install_actor_base_traits(world: &mut World, index: &EsmIndex) -> usize {
    let traits: HashMap<u32, ActorBaseTrait> = index
        .npcs
        .iter()
        .chain(index.creatures.iter())
        .map(|(&form_id, npc)| {
            (
                form_id,
                ActorBaseTrait {
                    female: npc.acbs_flags & 1 != 0,
                    unique: npc.acbs_flags & 0x20 != 0,
                    voice: npc.voice_form_id,
                    creature_type: npc.creature_stats.map(|stats| stats.creature_type),
                    traits_base: byroredux_plugin::equip::traits_terminal(npc, index).form_id,
                },
            )
        })
        .collect();
    let count = traits.len();
    let voice_types: HashSet<u32> = index.voice_types.keys().copied().collect();
    // Interior and exterior transitions reinstall the table on the same world.
    let mut voice_overrides = world
        .remove_resource::<ActorBaseTraits>()
        .map_or_else(HashMap::new, |previous| previous.voice_overrides);
    voice_overrides.retain(|base, voice| {
        index.npcs.contains_key(base) && (*voice == 0 || voice_types.contains(voice))
    });
    world.insert_resource(ActorBaseTraits {
        authored: Arc::new(traits),
        voice_types: Arc::new(voice_types),
        voice_overrides,
    });
    count
}

/// The leveled actor base of the actor `entity`: its base's Use-Traits
/// terminal — CK *GetLeveledActorBase*, "the temporary ActorBase of a leveled
/// Actor - the one generated by the game from the leveled list".
pub fn leveled_actor_base(world: &World, entity: EntityId) -> Option<u32> {
    let base = world
        .get::<GeneratedActor>(entity)
        .map(|generated| generated.traits)
        .or_else(|| crate::relationships::actor_base(world, entity))?;
    Some(world.try_resource::<ActorBaseTraits>()?.get(base)?.traits_base)
}

/// The traits of the actor `entity`'s leveled base (see the module docs).
fn actor_traits(world: &World, entity: EntityId) -> Option<ActorBaseTrait> {
    let base = leveled_actor_base(world, entity)?;
    world.try_resource::<ActorBaseTraits>()?.get(base)
}

/// Whether the actor `entity` is female (its leveled base's `ACBS` female
/// flag) — *GetIsSex*, both the script getter and condition 70. The sex the
/// player chose in character creation ([`CharacterIdentity`]) wins over the
/// base's. `None` when the entity has neither.
///
/// [`CharacterIdentity`]: byroredux_core::character::CharacterIdentity
pub fn is_female(world: &World, entity: EntityId) -> Option<bool> {
    if let Some(identity) = world.get::<byroredux_core::character::CharacterIdentity>(entity) {
        return Some(identity.female);
    }
    Some(actor_traits(world, entity)?.female)
}

/// The voice type of the actor `entity` (its leveled base's `VTCK`).
pub fn voice_type(world: &World, entity: EntityId) -> Option<u32> {
    let voice = actor_traits(world, entity)?.voice;
    (voice != 0).then_some(voice)
}

#[cfg(test)]
mod tests {
    use super::*;
    use byroredux_plugin::esm::records::NpcRecord;

    #[test]
    fn sex_is_the_acbs_female_bit_and_voice_the_vtck() {
        let mut index = EsmIndex::default();
        index.npcs.insert(1, NpcRecord { form_id: 1, acbs_flags: 0x1, voice_form_id: 0x77, ..Default::default() });
        index.npcs.insert(2, NpcRecord { form_id: 2, acbs_flags: 0x2, ..Default::default() });
        let mut world = World::new();
        assert_eq!(install_actor_base_traits(&mut world, &index), 2);
        let traits = world.resource::<ActorBaseTraits>();
        assert_eq!(traits.get(1), Some(ActorBaseTrait { female: true, unique: false, voice: 0x77, creature_type: None, traits_base: 1 }));
        assert_eq!(traits.get(2), Some(ActorBaseTrait { female: false, unique: false, voice: 0, creature_type: None, traits_base: 2 }));
        assert_eq!(traits.get(3), None);
    }

    /// M65 (#6912) — a `CREA` base (FO3 / FNV `EsmIndex::creatures`) carries its creature type: a securitron
    /// is a Robot (6), which Robotics Expert's `GetIsCreatureType 6` reads.
    #[test]
    fn a_creature_base_carries_its_creature_type() {
        use byroredux_plugin::esm::records::CreatureStats;
        let mut index = EsmIndex::default();
        index.creatures.insert(
            0x0011_2070,
            NpcRecord {
                form_id: 0x0011_2070,
                creature_stats: Some(CreatureStats { creature_type: 6, ..Default::default() }),
                ..Default::default()
            },
        );
        let mut world = World::new();
        assert_eq!(install_actor_base_traits(&mut world, &index), 1);
        assert_eq!(world.resource::<ActorBaseTraits>().get(0x0011_2070).and_then(|t| t.creature_type), Some(6));
    }

    /// #6228 — a Use-Traits shell's actor has its terminal's sex and voice; the
    /// shell form itself keeps its own flags (GetActorBase().GetSex()), and the
    /// leveled base is the terminal.
    #[test]
    fn an_actor_of_a_use_traits_shell_takes_the_terminals_sex_and_voice() {
        const SHELL: u32 = 0x10;
        const TERMINAL: u32 = 0x11;
        let mut index = EsmIndex::default();
        index.npcs.insert(
            SHELL,
            NpcRecord {
                form_id: SHELL,
                voice_form_id: 0xA,
                template_form_id: TERMINAL,
                template_flags: byroredux_plugin::equip::TEMPLATE_FLAG_USE_TRAITS,
                ..Default::default()
            },
        );
        index.npcs.insert(TERMINAL, NpcRecord { form_id: TERMINAL, acbs_flags: 0x1, voice_form_id: 0xB, ..Default::default() });
        let mut world = World::new();
        install_actor_base_traits(&mut world, &index);
        let actor = world.spawn();
        world.insert(
            actor,
            crate::scene::SceneAliasCandidate { reference_form_id: 0x20, base_form_id: SHELL, linked_refs: Vec::new(), location_ref_types: Vec::new() },
        );
        assert_eq!(leveled_actor_base(&world, actor), Some(TERMINAL));
        assert_eq!(is_female(&world, actor), Some(true));
        assert_eq!(voice_type(&world, actor), Some(0xB));
        let shell = world.resource::<ActorBaseTraits>().get(SHELL).unwrap();
        assert!(!shell.female && shell.voice == 0xA, "the shell form keeps its own traits");
    }

    /// #8108 — an actor that rolled its template list answers from the record
    /// it was spawned from, not the base form's shell-level one.
    #[test]
    fn a_generated_actor_takes_its_picks_sex_and_voice() {
        const SHELL: u32 = 0x10;
        const PICKED: u32 = 0x12;
        let mut index = EsmIndex::default();
        index.npcs.insert(SHELL, NpcRecord { form_id: SHELL, voice_form_id: 0xA, ..Default::default() });
        index.npcs.insert(PICKED, NpcRecord { form_id: PICKED, acbs_flags: 0x1, voice_form_id: 0xB, ..Default::default() });
        let mut world = World::new();
        install_actor_base_traits(&mut world, &index);
        let actor = world.spawn();
        world.insert(
            actor,
            crate::scene::SceneAliasCandidate { reference_form_id: 0x20, base_form_id: SHELL, linked_refs: Vec::new(), location_ref_types: Vec::new() },
        );
        assert_eq!(voice_type(&world, actor), Some(0xA));
        world.insert(actor, GeneratedActor { pick: LeveledPick { list: 2, actor: PICKED, level: 8 }, traits: PICKED });
        assert_eq!(leveled_actor_base(&world, actor), Some(PICKED));
        assert_eq!(voice_type(&world, actor), Some(0xB));
        assert_eq!(is_female(&world, actor), Some(true));
    }
}
