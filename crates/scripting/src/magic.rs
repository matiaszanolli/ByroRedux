//! Magic runtime (#4415): actor spell lists and the constant (ability)
//! value modifiers they carry.
//!
//! The per-game records (`SPEL` + `SPIT`, `MGEF` archetype + actor value,
//! `SPLO`, `LVSP`) are translated once, at ESM load, into a canonical
//! [`SpellCatalog`]: for every spell, whether its effects persist while the
//! spell is on the actor and, if so, the actor-value changes they make —
//! already resolved to the AVIF FormIDs that key `ActorValues`. Nothing past
//! that boundary branches on the game.
//!
//! What is applied: an actor's constant-effect spells (abilities, diseases,
//! addictions) change the **permanent** modifier of the actor values their
//! Recover-flagged Value Modifier / Peak Value Modifier / Dual Value
//! Modifier effects name — the Creation Kit wiki's "Actor Value" page: the
//! permanent modifier is "adjusted when Abilities or Enchantments change the
//! value", and a Recover effect "will modify their actor value once at the
//! start, then modify it back once the Effect expires". Effects without
//! Recover change the value every second instead; there is no per-second
//! magic tick yet, so they are left out rather than applied once. Cast
//! spells (fire-and-forget, concentration) have no caster runtime and only
//! sit on the list.

use byroredux_core::ecs::components::ActorValues;
use byroredux_core::ecs::resource::Resource;
use byroredux_core::ecs::sparse_set::SparseSetStorage;
use byroredux_core::ecs::storage::{Component, EntityId};
use byroredux_core::ecs::world::World;
use byroredux_plugin::esm::records::{
    EsmIndex, MagicArchetype, SpellType, MGEF_FLAG_DETRIMENTAL, MGEF_FLAG_RECOVER,
};
use std::collections::HashMap;

/// One actor-value change a constant-effect spell makes while it is on the
/// actor: `amount` added to the value's permanent modifier.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ConstantModifier {
    /// The AVIF FormID keying `ActorValues`.
    pub actor_value: u32,
    pub amount: f32,
}

/// A spell as the runtime needs it.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct CanonicalSpell {
    /// The spell's effects persist while it is on the actor (Ability,
    /// Disease, Addiction — the GECK's "Actor Effect" page: their effect
    /// duration "is ignored … lasts until removed").
    pub constant: bool,
    /// For a constant spell, the value changes applied while it is on the
    /// actor; empty otherwise.
    pub constant_modifiers: Vec<ConstantModifier>,
    /// Every effect of the spell that goes on its target ([`CastEffect::lands`]), for `Cast` /
    /// `CastImmediateOnSelf` and an ability's effects (see `magic_effects`).
    pub effects: Vec<crate::magic_effects::CastEffect>,
    /// What a player's cast needs beyond those effects: the whole authored effect list with its costs and
    /// ranges, and the spell header. `None` where the game's effects carry no range (everything but Oblivion).
    pub cast: Option<SpellCastData>,
}

/// A spell as the player's cast sees it (player-spellcasting PRD §3 rows 7 and 10): the spell header and every effect
/// as authored, including the ones the runtime does not model, because the cost and the school count them all.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct SpellCastData {
    /// The spell's name for reports (its full name, else its editor id).
    pub name: String,
    pub spell_type: SpellType,
    /// The stored `SPIT` cost: the spell's cost only when `manual_cost` (the original recomputes the rest).
    pub stored_cost: u32,
    /// The stored `SPIT` mastery level, 0 Novice to 4 Master: the tier a Manual Spell Cost spell requires.
    pub level: u8,
    /// `SPIT` flag bit 0, `Manual Spell Cost`.
    pub manual_cost: bool,
    /// Every effect with the numbers the cost, the school and the range read.
    pub effects: Vec<byroredux_core::character::EffectCostInput>,
    /// The projectile speed multiplier of the first Target-range effect's `MGEF` (`DATA` @28, "a multiplier of the base
    /// speed", CS wiki *Magic Effects*), 0 for a spell with none: the speed the spell flies at is
    /// [`SpellCastModel::projectile_speed`](byroredux_core::character::SpellCastModel::projectile_speed) of it (PSC-TGT-003).
    pub target_speed_multiplier: f32,
}

impl SpellCastData {
    /// The `(stored cost, level)` a [`SpellCastModel`](byroredux_core::character::SpellCastModel) reads for a Manual
    /// Spell Cost spell, `None` for an auto-calculated one.
    pub fn manual(&self) -> Option<(u32, u8)> {
        self.manual_cost.then_some((self.stored_cost, self.level))
    }
}

/// `SPIT` flag bit 0 on Oblivion (xEdit TES4 `SPIT`): the stored cost is the spell's cost.
const SPELL_FLAG_MANUAL_COST: u32 = 1;

/// Every spell of the loaded plugin set, canonical. Installed at ESM load;
/// immutable afterwards.
#[derive(Debug, Clone, Default)]
pub struct SpellCatalog {
    spells: HashMap<u32, CanonicalSpell>,
}

impl Resource for SpellCatalog {}

impl SpellCatalog {
    /// Translate every `SPEL` in `index`.
    pub fn from_index(index: &EsmIndex) -> Self {
        Self {
            spells: index
                .spells
                .keys()
                .map(|&form_id| (form_id, canonical_spell(index, form_id)))
                .collect(),
        }
    }

    pub fn get(&self, form_id: u32) -> Option<&CanonicalSpell> {
        self.spells.get(&form_id)
    }

    /// A catalog of already-translated spells (tests and tools).
    pub fn from_canonical(spells: HashMap<u32, CanonicalSpell>) -> Self {
        Self { spells }
    }

    /// Add or replace one already-translated spell (tests and tools).
    pub fn insert_canonical(&mut self, form_id: u32, spell: CanonicalSpell) {
        self.spells.insert(form_id, spell);
    }
}

/// Translate one spell (see the module doc for what is kept).
pub fn canonical_spell(index: &EsmIndex, form_id: u32) -> CanonicalSpell {
    let Some(spell) = index.spells.get(&form_id) else {
        return CanonicalSpell::default();
    };
    let constant = matches!(
        spell.spell_type,
        SpellType::Ability | SpellType::Disease | SpellType::Addiction
    );
    let mut constant_modifiers = Vec::new();
    if constant {
        for effect in &spell.effects {
            let Some(mgef) = index.resolve_magic_effect(effect.effect_form_id) else {
                continue;
            };
            if mgef.effect_flags & MGEF_FLAG_RECOVER == 0 || !effect.magnitude.is_finite() {
                continue;
            }
            let sign = if mgef.effect_flags & MGEF_FLAG_DETRIMENTAL != 0 {
                -1.0
            } else {
                1.0
            };
            let amount = sign * effect.magnitude;
            let resolve = |reference| index.resolve_actor_value(reference);
            match mgef.archetype {
                Some(MagicArchetype::ValueModifier | MagicArchetype::PeakValueModifier) => {
                    if let Some(actor_value) = index.effect_actor_value(mgef, effect).and_then(resolve) {
                        constant_modifiers.push(ConstantModifier {
                            actor_value,
                            amount,
                        });
                    }
                }
                Some(MagicArchetype::DualValueModifier) => {
                    if let Some(actor_value) = mgef.primary_actor_value.and_then(resolve) {
                        constant_modifiers.push(ConstantModifier {
                            actor_value,
                            amount,
                        });
                    }
                    if let Some(actor_value) = mgef.secondary_actor_value.and_then(resolve) {
                        constant_modifiers.push(ConstantModifier {
                            actor_value,
                            amount: amount * mgef.second_actor_value_weight,
                        });
                    }
                }
                _ => {}
            }
        }
    }
    let effects = spell
        .effects
        .iter()
        .map(|item| crate::magic_effects::cast_effect(index, item))
        .filter(|effect| effect.lands(constant))
        .collect();
    CanonicalSpell {
        constant,
        constant_modifiers,
        effects,
        cast: spell_cast_data(index, spell),
    }
}

/// The spell's cast data: `None` unless every effect carries a range (Oblivion's `EFIT`), so a game whose delivery
/// is not decoded never answers a cost it cannot compute.
fn spell_cast_data(index: &EsmIndex, spell: &byroredux_plugin::esm::records::SpelRecord) -> Option<SpellCastData> {
    use byroredux_core::character::{EffectCostInput, EffectRange};
    if spell.effects.is_empty() {
        return None;
    }
    let mut target_speed = None;
    let effects = spell
        .effects
        .iter()
        .map(|item| {
            let range = EffectRange::from_raw(item.range?)?;
            let mgef = index.resolve_magic_effect(item.effect_form_id);
            // A script effect's `SCIT` school wins over its MGEF's (CS wiki *Effect Item*; xOBSE `GetSchool`).
            let school = item.script_school.or(mgef.map(|mgef| mgef.magic_school as u32));
            if range == EffectRange::Target && target_speed.is_none() {
                target_speed = Some(mgef.map_or(0.0, |mgef| mgef.projectile_speed));
            }
            Some(EffectCostInput {
                base_cost: mgef.map_or(0.0, |mgef| mgef.base_cost),
                magnitude: item.magnitude,
                duration: item.duration as f32,
                area: item.area as f32,
                range,
                mgef_flags: mgef.map_or(0, |mgef| mgef.effect_flags),
                school: school.filter(|school| *school <= 5).map(|school| school as u8),
            })
        })
        .collect::<Option<Vec<_>>>()?;
    Some(SpellCastData {
        name: if spell.full_name.is_empty() { spell.editor_id.clone() } else { spell.full_name.clone() },
        spell_type: spell.spell_type,
        stored_cost: spell.cost,
        level: spell.level,
        manual_cost: spell.spell_flags & SPELL_FLAG_MANUAL_COST != 0,
        effects,
        target_speed_multiplier: target_speed.unwrap_or(0.0),
    })
}

/// The spells an actor carries, in the order they arrived: its record's and
/// its race's `SPLO` lists (leveled lists resolved at spawn), then any a
/// script added. Saved — a script's `AddSpell` must survive a reload.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
#[cfg_attr(feature = "save", derive(serde::Serialize, serde::Deserialize))]
pub struct SpellList(#[cfg_attr(feature = "save", serde(with = "byroredux_core::stable_form_id::vec"))] pub Vec<u32>);

impl Component for SpellList {
    type Storage = SparseSetStorage<Self>;
}

/// #4415 — the actor's RACE-authored `SPLO` set, level-resolved at spawn
/// (the exact spells `AddRaceSpells` re-applies and `RemoveRaceSpells`
/// clears). Spawn-derived, re-derived identically on every reload, so it
/// is deliberately not part of a save.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RaceSpells(pub Vec<u32>);

impl Component for RaceSpells {
    type Storage = SparseSetStorage<Self>;
}

/// A dropped spell op is a *dropped effect* worth one line, not one per call:
/// an authored per-frame `GameMode` block (`VNovacChupacabraNightkinSCRIPT`'s
/// `addspell` on a persistent-cell actor with no `SpellList`) otherwise writes
/// 50-300 WARN lines a second (#6059). True only the first time an
/// `(op, actor, spell)` triple is seen; entity ids are never reused, so the key
/// stays valid for the process. Capped so a pathological script cannot grow it
/// without bound — past the cap further drops are silent.
fn first_dropped_spell_op(op: &'static str, actor: EntityId, spell: u32) -> bool {
    use std::collections::HashSet;
    use std::sync::{Mutex, OnceLock};
    const CAP: usize = 4096;
    type Dropped = (&'static str, EntityId, u32);
    static SEEN: OnceLock<Mutex<HashSet<Dropped>>> = OnceLock::new();
    let mut seen = SEEN
        .get_or_init(|| Mutex::new(HashSet::new()))
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    seen.len() < CAP && seen.insert((op, actor, spell))
}

/// Put `spell` on `actor` (Papyrus `Actor.AddSpell`) and, if it is a
/// constant spell, apply its value changes. `false` — and no change — when
/// the actor already carries it or has no `SpellList`. The second is a
/// dropped effect, not Papyrus' own no-op, so it is logged once per
/// `(actor, spell)` (#4822, #6059).
pub fn add_spell(world: &World, actor: EntityId, spell: u32) -> bool {
    let mut has_list = false;
    let added = world.query_mut::<SpellList>().is_some_and(|mut lists| {
        lists.get_mut(actor).is_some_and(|list| {
            has_list = true;
            let fresh = !list.0.contains(&spell);
            if fresh {
                list.0.push(spell);
            }
            fresh
        })
    });
    if !has_list && first_dropped_spell_op("AddSpell", actor, spell) {
        log::warn!("AddSpell({spell:08X}) on entity {actor} dropped — the actor has no SpellList");
    }
    if added {
        apply_constant_modifiers(world, actor, spell, 1.0);
        start_constant_script_effects(world, actor, spell);
    }
    added
}

/// An ability's scripted effects run for as long as the spell is on the actor ("their effect duration
/// is ignored ... lasts until removed"). Its value changes are the constant modifiers above, so only the
/// script effects start here.
fn start_constant_script_effects(world: &World, actor: EntityId, spell: u32) {
    let scripted: Vec<crate::magic_effects::CastEffect> = world
        .try_resource::<SpellCatalog>()
        .and_then(|catalog| catalog.get(spell).filter(|s| s.constant).map(|s| s.effects.iter().filter(|e| e.script != 0).cloned().collect()))
        .unwrap_or_default();
    if !scripted.is_empty() {
        crate::magic_effects::start_effects(world, actor, None, spell, &scripted, true);
    }
}

/// Take `spell` off `actor` (Papyrus `Actor.RemoveSpell`), undoing its value
/// changes. `false` when the actor did not carry it, logged like
/// [`add_spell`] when it has no `SpellList` at all (#4822).
pub fn remove_spell(world: &World, actor: EntityId, spell: u32) -> bool {
    let mut has_list = false;
    let removed = world.query_mut::<SpellList>().is_some_and(|mut lists| {
        lists.get_mut(actor).is_some_and(|list| {
            has_list = true;
            let before = list.0.len();
            list.0.retain(|&s| s != spell);
            list.0.len() != before
        })
    });
    if !has_list && first_dropped_spell_op("RemoveSpell", actor, spell) {
        log::warn!(
            "RemoveSpell({spell:08X}) on entity {actor} dropped — the actor has no SpellList"
        );
    }
    if removed {
        apply_constant_modifiers(world, actor, spell, -1.0);
        crate::magic_effects::dispel(world, actor, Some(spell));
    }
    removed
}

/// #4415 — re-apply the actor's racial `SPLO` set (`AddRaceSpells`): the
/// spawn-stamped [`RaceSpells`] component minus what the live `SpellList`
/// already carries. `false` when nothing was missing (Papyrus' idempotent
/// no-op); logged like [`add_spell`] when the actor has no `SpellList`.
pub fn add_race_spells(world: &World, actor: EntityId) -> bool {
    let racial = world
        .get::<RaceSpells>(actor)
        .map(|spells| spells.0.clone())
        .unwrap_or_default();
    let mut any = false;
    for &spell in &racial {
        any |= add_spell(world, actor, spell);
    }
    any
}

/// #4415 — clear exactly the racial set (`RemoveRaceSpells`): every racial
/// spell still on the live list goes, each undoing its constant modifiers;
/// a scripted `AddSpell` survives. `false` when none were present.
pub fn remove_race_spells(world: &World, actor: EntityId) -> bool {
    let racial = world
        .get::<RaceSpells>(actor)
        .map(|spells| spells.0.clone())
        .unwrap_or_default();
    let mut any = false;
    for &spell in &racial {
        any |= remove_spell(world, actor, spell);
    }
    any
}

/// Apply (`direction` 1) or undo (-1) one spell's constant modifiers on the
/// actor's permanent modifiers. Spawn applies an actor's authored spells
/// through this same function, so authored and scripted spells can never
/// disagree about what a spell does. A change that takes Health to zero (a
/// Fortify Health ability removed from a wounded actor) queues the death
/// like every other script Health write (#6232).
pub fn apply_constant_modifiers(world: &World, actor: EntityId, spell: u32, direction: f32) {
    let modifiers = world
        .try_resource::<SpellCatalog>()
        .and_then(|catalog| catalog.get(spell).map(|s| s.constant_modifiers.clone()))
        .unwrap_or_default();
    if modifiers.is_empty() {
        return;
    }
    {
        let Some(mut values) = world.query_mut::<ActorValues>() else {
            return;
        };
        let Some(values) = values.get_mut(actor) else {
            return;
        };
        apply_modifiers(values, &modifiers, direction);
    }
    crate::fragment::queue_health_death_by(world, actor, || None);
}

/// Add (`direction` 1) or remove (-1) constant modifiers on one actor's
/// values — the single application rule spawn and `AddSpell` share.
pub fn apply_modifiers(values: &mut ActorValues, modifiers: &[ConstantModifier], direction: f32) {
    for modifier in modifiers {
        values.mod_permanent(modifier.actor_value, modifier.amount * direction);
    }
}

/// #6705 — this subsystem's saved column(s). Called by the binary's `build_save_registry` in its
/// row order (the schema fingerprint is order-sensitive).
#[cfg(feature = "save")]
pub fn register_saved(registry: &mut byroredux_save::SaveRegistry) {
    // #4415 — the actor's spells. Stamped at spawn from SPLO and mutated
    // by AddSpell / RemoveSpell; the ActorValues column above already
    // carries the permanent changes those spells made, so the two must
    // round-trip together.
    registry.register_component::<SpellList>("SpellList");
    // Player-spellcasting (PSC-RDY-004) — the player's readied spell (a spell form id), registered after `SpellList`.
    // Replacing: a saved absence clears a live readied spell on the process-lifetime player.
    registry.register_replacing_component::<crate::player_cast::ReadiedSpell>("ReadiedSpell");
}

#[cfg(test)]
mod tests {
    use super::*;
    use byroredux_plugin::esm::reader::GameKind;
    use byroredux_plugin::esm::records::{
        ActorValueRef, AvifRecord, MagicEffectItem, MgefRecord, SpelRecord,
    };

    const HEALTH: u32 = 0x100;
    const STAMINA: u32 = 0x101;

    /// #6059 — a per-frame authored `addspell` on an actor with no `SpellList`
    /// logs its dropped effect once per `(op, actor, spell)`, not per call.
    #[test]
    fn a_dropped_spell_op_is_reported_once_per_actor_and_spell() {
        // Ids no other test uses; the seen-set is process-wide.
        let (actor, other_actor, spell) = (0x6059_0001, 0x6059_0002, 0x6059_00A0);
        assert!(first_dropped_spell_op("AddSpell", actor, spell));
        for _ in 0..1000 {
            assert!(!first_dropped_spell_op("AddSpell", actor, spell));
        }
        // A different actor, spell or op is a different dropped effect.
        assert!(first_dropped_spell_op("AddSpell", other_actor, spell));
        assert!(first_dropped_spell_op("AddSpell", actor, spell + 1));
        assert!(first_dropped_spell_op("RemoveSpell", actor, spell));
    }

    #[test]
    fn add_spell_without_a_spell_list_still_returns_false_every_time() {
        let world = World::new();
        for _ in 0..3 {
            assert!(!add_spell(&world, 0x6059_0100, 0x6059_00B0));
        }
    }

    fn mgef(form_id: u32, flags: u32, archetype: MagicArchetype) -> MgefRecord {
        MgefRecord {
            form_id,
            effect_flags: flags,
            archetype: Some(archetype),
            primary_actor_value: Some(ActorValueRef::Form(HEALTH)),
            secondary_actor_value: Some(ActorValueRef::Form(STAMINA)),
            second_actor_value_weight: 0.5,
            ..Default::default()
        }
    }

    fn spell(form_id: u32, spell_type: SpellType, effects: &[(u32, f32)]) -> SpelRecord {
        SpelRecord {
            form_id,
            spell_type,
            effects: effects
                .iter()
                .map(|&(effect_form_id, magnitude)| MagicEffectItem {
                    effect_form_id,
                    magnitude,
                    area: 0,
                    duration: 0,
                    actor_value: None,
                    script_form_id: 0, range: None, script_school: None, conditions: Vec::new(),
                })
                .collect(),
            ..Default::default()
        }
    }

    /// An FO4-shaped index (effects name AVIFs directly): a Recover
    /// fortify, a Recover detrimental drain, a non-Recover regen, and a
    /// Dual Value Modifier.
    fn index() -> EsmIndex {
        let mut index = EsmIndex {
            game: GameKind::Fallout4,
            ..EsmIndex::default()
        };
        for form_id in [HEALTH, STAMINA] {
            index.actor_values.insert(
                form_id,
                AvifRecord {
                    form_id,
                    ..Default::default()
                },
            );
        }
        for m in [
            mgef(0x10, MGEF_FLAG_RECOVER, MagicArchetype::ValueModifier),
            mgef(
                0x11,
                MGEF_FLAG_RECOVER | MGEF_FLAG_DETRIMENTAL,
                MagicArchetype::ValueModifier,
            ),
            mgef(0x12, 0, MagicArchetype::ValueModifier),
            mgef(0x13, MGEF_FLAG_RECOVER, MagicArchetype::DualValueModifier),
        ] {
            index.magic_effects.insert(m.form_id, m);
        }
        for s in [
            spell(
                0x20,
                SpellType::Ability,
                &[(0x10, 25.0), (0x11, 5.0), (0x12, 3.0)],
            ),
            spell(0x21, SpellType::Spell, &[(0x10, 50.0)]),
            spell(0x22, SpellType::Disease, &[(0x13, 10.0)]),
            // #8145 — an FO3 / FNV withdrawal: SpellType::Addiction is a constant spell whose
            // detrimental value modifier is the negative withdrawal.
            spell(0x23, SpellType::Addiction, &[(0x11, 1.0)]),
        ] {
            index.spells.insert(s.form_id, s);
        }
        index
    }

    /// #4415 — only constant spells carry modifiers; Recover value
    /// modifiers apply (Detrimental negated), per-second ones do not, and a
    /// Dual Value Modifier scales its second value by the weight.
    #[test]
    fn catalog_translates_constant_value_modifiers() {
        let catalog = SpellCatalog::from_index(&index());
        let ability = catalog.get(0x20).unwrap();
        assert!(ability.constant);
        assert_eq!(
            ability.constant_modifiers,
            vec![
                ConstantModifier {
                    actor_value: HEALTH,
                    amount: 25.0
                },
                ConstantModifier {
                    actor_value: HEALTH,
                    amount: -5.0
                },
            ],
            "the non-Recover regen needs a per-second tick and is left out"
        );
        let cast = catalog.get(0x21).unwrap();
        assert!(!cast.constant && cast.constant_modifiers.is_empty());
        let withdrawal = catalog.get(0x23).unwrap();
        assert!(withdrawal.constant, "an Addiction spell is a constant Actor Effect");
        assert_eq!(
            withdrawal.constant_modifiers,
            vec![ConstantModifier {
                actor_value: HEALTH,
                amount: -1.0
            }],
            "the detrimental Recover modifier is the withdrawal penalty"
        );
        assert_eq!(
            catalog.get(0x22).unwrap().constant_modifiers,
            vec![
                ConstantModifier {
                    actor_value: HEALTH,
                    amount: 10.0
                },
                ConstantModifier {
                    actor_value: STAMINA,
                    amount: 5.0
                },
            ]
        );
    }

    /// #5084 — on Oblivion the SPEL `EFID` is the 4-char effect code,
    /// not a FormID. Pre-fix `canonical_spell` looked the code up in the
    /// FormID-keyed `magic_effects` map, every Oblivion ability silently
    /// translated to no modifiers (#969 predicted this), and the same
    /// miss empties the consumables restoration planners.
    #[test]
    fn oblivion_ability_translates_through_the_effect_code_side_index() {
        let mut index = EsmIndex {
            game: GameKind::Oblivion,
            ..EsmIndex::default()
        };
        index.actor_values.insert(
            HEALTH,
            AvifRecord {
                form_id: HEALTH,
                ..Default::default()
            },
        );
        index.magic_effects.insert(
            0x10,
            mgef(0x10, MGEF_FLAG_RECOVER, MagicArchetype::ValueModifier),
        );
        index.magic_effects_by_code.insert(*b"FOAT", 0x10);
        index.spells.insert(
            0x20,
            spell(
                0x20,
                SpellType::Ability,
                &[(u32::from_le_bytes(*b"FOAT"), 25.0)],
            ),
        );

        let catalog = SpellCatalog::from_index(&index);
        let ability = catalog.get(0x20).unwrap();
        assert!(ability.constant);
        assert_eq!(
            ability.constant_modifiers,
            vec![ConstantModifier {
                actor_value: HEALTH,
                amount: 25.0
            }],
            "an Oblivion EFID code must resolve through magic_effects_by_code (#5084), \
             not silently no-op in the FormID-keyed map"
        );
    }

    #[test]
    fn oblivion_fortify_skill_uses_the_effect_items_actor_value() {
        use byroredux_plugin::esm::reader::{GlobalSlot, SubRecord};
        let mut index = EsmIndex { game: GameKind::Oblivion, ..Default::default() };
        index.install_oblivion_actor_values(GlobalSlot::Regular(2)).unwrap();
        let mut data = vec![0u8; 36];
        data[..4].copy_from_slice(&(MGEF_FLAG_RECOVER | (1 << 19)).to_le_bytes());
        let effect = byroredux_plugin::esm::records::parse_mgef_for_game(0x10, &[SubRecord { sub_type: *b"DATA", data }], GameKind::Oblivion, &None);
        index.magic_effects.insert(0x10, effect);
        index.magic_effects_by_code.insert(*b"FOSK", 0x10);
        let mut ability = spell(0x20, SpellType::Ability, &[(u32::from_le_bytes(*b"FOSK"), 12.0)]);
        ability.effects[0].actor_value = Some(ActorValueRef::Index(31));
        index.spells.insert(0x20, ability);
        let sneak = index.actor_value_form_id("Sneak").unwrap();
        let mut values = ActorValues::from_pairs([(sneak, 25.0)]);
        let canonical = canonical_spell(&index, 0x20);
        apply_modifiers(&mut values, &canonical.constant_modifiers, 1.0);
        assert_eq!(values.current(sneak), 37.0);
        apply_modifiers(&mut values, &canonical.constant_modifiers, -1.0);
        assert_eq!(values.current(sneak), 25.0);
    }

    /// #4415 — AddSpell applies a constant spell's changes to the permanent
    /// modifier exactly once; RemoveSpell undoes them; a cast spell only
    /// joins the list.
    #[test]
    fn add_and_remove_spell_apply_and_undo_permanent_modifiers() {
        let mut world = World::new();
        world.register::<SpellList>();
        world.insert_resource(SpellCatalog::from_index(&index()));
        let actor = world.spawn();
        let mut values = ActorValues::new();
        values.set_base(HEALTH, 100.0);
        world.insert(actor, values);
        world.insert(actor, SpellList::default());
        let health = |world: &World| world.get::<ActorValues>(actor).unwrap().current(HEALTH);

        assert!(add_spell(&world, actor, 0x20));
        assert_eq!(health(&world), 120.0);
        assert!(
            !add_spell(&world, actor, 0x20),
            "already carried: no double apply"
        );
        assert_eq!(health(&world), 120.0);
        assert!(add_spell(&world, actor, 0x21));
        assert_eq!(health(&world), 120.0, "a cast spell changes nothing");
        assert_eq!(world.get::<SpellList>(actor).unwrap().0, vec![0x20, 0x21]);

        assert!(remove_spell(&world, actor, 0x20));
        assert_eq!(health(&world), 100.0);
        assert!(!remove_spell(&world, actor, 0x20));
        assert_eq!(world.get::<SpellList>(actor).unwrap().0, vec![0x21]);
    }

    /// #6232 — removing a Fortify Health ability from a wounded actor can take
    /// Health to zero; that queues the death like any script Health write.
    #[test]
    fn removing_a_fortify_ability_from_a_wounded_actor_queues_its_death() {
        let mut world = World::new();
        world.register::<SpellList>();
        world.insert_resource(SpellCatalog::from_index(&index()));
        world.insert_resource(crate::story_manager::PendingScriptKills::default());
        let actor = world.spawn();
        let mut values = ActorValues::new();
        values.set_base(HEALTH, 100.0);
        world.insert(actor, values);
        world.insert(actor, SpellList::default());
        world.insert(actor, byroredux_core::ecs::components::ActorVitals { health: HEALTH });
        let pending =
            |world: &World| world.resource::<crate::story_manager::PendingScriptKills>().0.clone();

        assert!(add_spell(&world, actor, 0x20));
        world.query_mut::<ActorValues>().unwrap().get_mut(actor).unwrap().apply_damage(HEALTH, 110.0);
        assert!(pending(&world).is_empty(), "10 health left under the +20 ability");
        assert!(remove_spell(&world, actor, 0x20));
        assert_eq!(pending(&world), vec![(actor, None, false)]);
    }

    /// #4415 — `AddRaceSpells` / `RemoveRaceSpells` operate on exactly the
    /// spawn-stamped racial set: re-apply adds only what is missing
    /// (constant modifiers included), clear removes only the racial
    /// entries and leaves a scripted `AddSpell` alone.
    #[test]
    fn race_spell_pair_reapplies_and_clears_only_the_racial_set() {
        let mut world = World::new();
        world.register::<SpellList>();
        world.register::<RaceSpells>();
        world.insert_resource(SpellCatalog::from_index(&index()));
        let actor = world.spawn();
        // Racial set: 0x20 (constant +25 health) and 0x30. Live list starts
        // with 0x20 already present plus a scripted 0x21.
        world.insert(actor, RaceSpells(vec![0x20, 0x30]));
        world.insert(actor, SpellList(vec![0x20, 0x21]));

        assert!(add_race_spells(&world, actor), "0x30 was missing");
        assert_eq!(
            world.get::<SpellList>(actor).unwrap().0,
            vec![0x20, 0x21, 0x30]
        );
        assert!(!add_race_spells(&world, actor), "idempotent the second time");

        assert!(remove_race_spells(&world, actor));
        assert_eq!(
            world.get::<SpellList>(actor).unwrap().0,
            vec![0x21],
            "the scripted AddSpell survives the racial clear"
        );
        assert!(!remove_race_spells(&world, actor));
    }
}
