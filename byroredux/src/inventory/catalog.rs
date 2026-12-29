//! Item-record metadata, the player character / inventory templates, vitals, and the catalog install that seeds the player.

use super::*;
use byroredux_plugin::esm::reader::GameKind;
use byroredux_plugin::esm::records::{slot_hands, SlotHands};
use byroredux_scripting::hands::{equip_to_hand, weapon_slot_hands, Hand, HandEquip, HandFacts};

/// Immutable display/equipment metadata derived from the active plugin set.
#[derive(Debug, Clone)]
pub(crate) struct InventoryItemDefinition {
    pub(crate) name: String,
    pub(crate) category: &'static str,
    pub(crate) value: u32,
    pub(crate) weight: f32,
    pub(crate) details: String,
    pub(crate) equip_target: Option<EquipTarget>,
    pub(crate) weapon_damage: Option<f32>,
    /// Authored reach/speed, `0.0` when the source game's weapon layout
    /// isn't decoded (see `ItemKind::Weapon::reach`/`speed`). `combat.rs`
    /// treats `0.0` as "fall back to the unarmed constant."
    pub(crate) weapon_reach: f32,
    pub(crate) weapon_speed: f32,
    /// M65 (SNK-DET-016) — the weapon's `VNAM` sound level as a detection action
    /// rating: how loud a strike or shot with it is to detectors. `None` for a
    /// non-weapon and where the game authors none.
    pub(crate) weapon_sound: Option<byroredux_core::stealth::ActionSound>,
    /// M65 (SNK-ATK-003) — the weapon's critical data and melee class, for a sneak attack. `None` for a
    /// non-weapon.
    pub(crate) weapon_sneak: Option<byroredux_core::stealth::SneakWeapon>,
}

/// One caster-runtime effect of an ingestible with the effect-local CTDAs it was authored under (#6610). The
/// runtime evaluates none itself, so [`consume_item`](super::actions) reads them at use time: an effect whose
/// conditions fail is left out, and one whose conditions the evaluator cannot read refuses the whole item.
#[derive(Debug, Clone)]
pub(crate) struct GatedCastEffect {
    pub effect: byroredux_scripting::magic_effects::CastEffect,
    pub conditions: byroredux_plugin::esm::records::condition::ConditionList,
    /// Its `MGEF` is flagged *Hostile*; the effects without the flag are the beneficial ones (GECK *Ingestible*:
    /// "positive ... effects (any effect not flagged as Hostile)").
    pub hostile: bool,
}

/// #8145 — how an ingestible can addict its user (FO3 / FNV `ENIT` *Withdrawal Effect* + *Addiction
/// Chance*, with the `UMON` usage monitor when its effect list carries the hard-coded one).
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct AddictionRule {
    /// The authored `ENIT` *Addiction Chance*, a fraction (`0.1` = 10%), used when the item has no UMON.
    pub(crate) chance: f32,
    /// The `SPEL` the user carries while addicted (`SpellType::Addiction`; its constant modifiers are
    /// the withdrawal effects).
    pub(crate) withdrawal: u32,
    /// The item authors a `UMON` effect: its authored chance is ignored and the usage-monitor formula
    /// runs instead (GECK wiki *Addiction Formula*).
    pub(crate) usage_monitor: bool,
    /// The `UMON` effect's per-use magnitude (Jet's 30, for example), when `usage_monitor` is set.
    pub(crate) usage_magnitude: f32,
}

/// `MGEF` DATA flag *Hostile* (xEdit `wbDefinitionsFNV` / `FO3` `MGEF` flags, bit 0).
const MGEF_FLAG_HOSTILE: u32 = 0x1;
/// The `ALCH` equip type *Chems* (GECK *Equip Type*).
const EQUIP_TYPE_CHEMS: u32 = 10;
/// GECK wiki *UMON*: the default `fAddictionUsageMonitorThreshold`.
const DEFAULT_ADDICTION_USAGE_THRESHOLD: f32 = 70.0;
/// Pack Rat: "Items with a weight of 2 or less weigh half as much for you" (the FNV perk's description).
const LIGHT_ITEM_MAX_WEIGHT: f32 = 2.0;
const LIGHT_ITEM_WEIGHT_MULT: f32 = 0.5;

/// Process-local item lookup rebuilt whenever the plugin index is installed.
#[derive(Debug, Clone, Default)]
pub(crate) struct InventoryCatalog {
    pub(super) restorations: FxHashMap<u32, Vec<byroredux_plugin::consumables::ConditionalRestoration>>,
    /// M47.3 — the magic effects an ingestible starts on its user through the caster runtime: its
    /// scripted effects (a chem's `ScriptEffectStart` / `Update` / `Finish`), and — for an item the
    /// restoration plan does not cover — its value effects too.
    pub(super) script_effects: FxHashMap<u32, Vec<GatedCastEffect>>,
    pub(super) entries: FxHashMap<u32, InventoryItemDefinition>,
    pub(super) containers: rustc_hash::FxHashSet<u32>,
    /// FO3 / FNV ingestibles of equip type *Chems*, for *Modify Positive Chem Duration*.
    pub(super) chems: rustc_hash::FxHashSet<u32>,
    /// #8145 — FO3 / FNV ingestibles with both an addiction chance and a withdrawal spell.
    pub(super) addictions: FxHashMap<u32, AddictionRule>,
    /// #8145 — `fAddictionUsageMonitorThreshold` (GECK default 70.0): the UMON usage value the
    /// addiction formula starts counting from.
    pub(super) addiction_usage_threshold: f32,
    /// FO3 / FNV `RadiationRads`: the value a consumed item's radiation damages.
    pub(super) radiation_value: Option<u32>,
    /// #4699 — the Player `NPC_` base (`player_npc_form_id`): the identity
    /// vanilla authors in `XOWN` for player-owned property.
    pub(super) player_base_form_id: u32,
}

impl InventoryCatalog {
    /// M65 (SNK-DET-016) — a weapon's `VNAM` sound level as a detection action sound.
    pub(crate) fn weapon_sound(&self, base_form_id: u32) -> Option<byroredux_core::stealth::ActionSound> {
        self.entries.get(&base_form_id).and_then(|entry| entry.weapon_sound)
    }

    /// M65 (SNK-ATK-003) — a weapon's critical data and melee class for a sneak attack.
    pub(crate) fn weapon_sneak(&self, base_form_id: u32) -> Option<byroredux_core::stealth::SneakWeapon> {
        self.entries.get(&base_form_id).and_then(|entry| entry.weapon_sneak)
    }
}

impl InventoryCatalog {
    /// A catalog that knows these bases as plain pickup items - the fixture
    /// other systems' tests need to make a placement a pickup target.
    #[cfg(test)]
    pub(crate) fn with_pickup_bases(bases: &[u32]) -> Self {
        let entries = bases
            .iter()
            .map(|&base| {
                (
                    base,
                    InventoryItemDefinition {
                        name: format!("Item {base:X}"),
                        category: "Misc",
                        value: 1,
                        weight: 0.1,
                        details: String::new(),
                        equip_target: None,
                        weapon_damage: None,
                        weapon_reach: 0.0,
                        weapon_speed: 0.0,
                        weapon_sound: None,
                        weapon_sneak: None,
                    },
                )
            })
            .collect();
        Self { entries, player_base_form_id: 0x14, ..Self::default() }
    }

    /// This catalog with `base` known as a weapon of `damage` (a test fixture).
    #[cfg(test)]
    pub(crate) fn with_weapon_damage(mut self, base: u32, damage: f32) -> Self {
        if let Some(entry) = self.entries.get_mut(&base) {
            entry.weapon_damage = Some(damage);
        }
        self
    }

    /// One item's catalogued display name, if it has one.
    pub(crate) fn item_name(&self, base_form_id: u32) -> Option<&str> {
        self.entries.get(&base_form_id).map(|definition| definition.name.as_str())
    }

    /// One `base_form_id` item's weight; 0 for an item outside the catalog.
    pub(crate) fn item_weight(&self, base_form_id: u32) -> f32 {
        self.entries
            .get(&base_form_id)
            .map_or(0.0, |definition| definition.weight)
    }

    /// One `base_form_id` item's gold value; 0 for an item outside the catalog.
    pub(crate) fn item_value(&self, base_form_id: u32) -> u32 {
        self.entries.get(&base_form_id).map_or(0, |definition| definition.value)
    }

    /// One weapon's authored damage, `None` for an item that is not a weapon or is outside the catalog.
    pub(crate) fn weapon_damage(&self, base_form_id: u32) -> Option<f32> {
        self.entries.get(&base_form_id)?.weapon_damage
    }

    /// One copy in `row`: its base weight with its installed modifications.
    pub(crate) fn row_weight(&self, row: &ItemStack, pool: Option<&ItemInstancePool>, book: Option<&CraftingBook>) -> f32 {
        crate::crafting::modify::armor_weight(pool, book, row, self.item_weight(row.base_form_id))
    }

    /// The total weight `inventory` carries (M47.2 encumbrance, the
    /// inventory menu's total). `light_halved` is the carrier's *Modify Light Items* perk
    /// (`compose_light_items_flag`), which the caller reads before it takes its guards.
    pub(crate) fn inventory_weight(
        &self,
        inventory: &Inventory,
        pool: Option<&ItemInstancePool>,
        book: Option<&CraftingBook>,
        light_halved: bool,
    ) -> f32 {
        inventory
            .items
            .iter()
            .map(|stack| {
                let weight = self.row_weight(stack, pool, book);
                let weight = if light_halved && weight <= LIGHT_ITEM_MAX_WEIGHT { weight * LIGHT_ITEM_WEIGHT_MULT } else { weight };
                weight * stack.count as f32
            })
            .sum()
    }

    pub(crate) fn sdk_metadata(&self, form_id: u32) -> Option<ItemMetadata> {
        let definition = self.entries.get(&form_id)?;
        let category = match definition.category {
            "Misc" => ItemCategory::Misc,
            "Junk" => ItemCategory::Junk,
            "Mods" => ItemCategory::Mod,
            "Book" => ItemCategory::Book,
            "Scroll" => ItemCategory::Scroll,
            "Light" => ItemCategory::Light,
            "Apparatus" => ItemCategory::Apparatus,
            "Note" => ItemCategory::Note,
            "Ingredient" => ItemCategory::Ingredient,
            "Aid" => ItemCategory::Aid,
            "Key" => ItemCategory::Key,
            "Ammo" => ItemCategory::Ammo,
            "Armor" => ItemCategory::Armor,
            "Weapon" => ItemCategory::Weapon,
            _ => return None,
        };
        ItemMetadata::new(
            definition.name.clone(),
            category,
            definition.value,
            definition.weight,
        )
        .ok()
    }

    /// A base whose placements are picked up directly: a catalogued item
    /// that is not a container. The per-placement half (no own inventory,
    /// not dead, not already taken) is [`is_pickup_target`].
    pub(crate) fn is_pickup_base(&self, base_form_id: u32) -> bool {
        !self.containers.contains(&base_form_id) && self.entries.contains_key(&base_form_id)
    }
}

impl Resource for InventoryCatalog {}

/// Starting state copied onto the player body once it exists. It is metadata,
/// not live gameplay state: subsequent cell loads may replace this resource
/// but never overwrite an already-spawned player's inventory.
#[derive(Debug, Clone, Default)]
pub(crate) struct PlayerInventoryTemplate {
    pub(super) inventory: Inventory,
    pub(super) equipment: EquipmentSlots,
    pub(super) equipped_weapon: Option<EquippedWeapon>,
}

impl Resource for PlayerInventoryTemplate {}

/// The player's spawn-time CHARAL seed, stamped onto the body once it
/// exists (#4458). Built from the base Player `NPC_` record through
/// `derive_npc_actor_values` — the same derivation every NPC's
/// `stamp_actor_values` performs — so the consumable and drowning paths,
/// which gate on the player carrying `ActorValues` + `ActorVitals`, have a
/// populated (never empty/zero-SPECIAL) set to read. `None` fields mean
/// the derivation yielded nothing (no records / unsupported profile): the
/// body then carries no actor values, the pre-#4458 state, rather than a
/// wrong-by-construction empty one.
#[derive(Debug, Clone, Default)]
pub(crate) struct PlayerCharacterTemplate {
    pub(super) values: Option<byroredux_core::ecs::components::ActorValues>,
    pub(super) vitals: Option<byroredux_core::ecs::components::ActorVitals>,
    /// #4678 (CHAR-2026-09-21-D4-03) — the Player record's own level. The
    /// same derivation that produced `values` is keyed on it, so a player
    /// without a `CharacterLevel` read 0 in `GetLevel` /
    /// `GetXPForNextLevel` while its Health assumed level 1.
    pub(super) level: Option<u16>,
    /// #4678 — race/class provenance straight off the resolved Player
    /// record: exactly what `derive_npc_actor_values` already consumed,
    /// which is the honest value the old note claimed didn't exist.
    pub(super) background: Option<byroredux_core::character::Background>,
    /// #4699 — the Player record's own (TPLT-resolved) faction membership,
    /// the exemption the theft rule reads. Independent of the actor-value
    /// derivation: a record whose values derive to nothing still has its
    /// factions.
    pub(super) factions: Option<byroredux_core::ecs::components::FactionRanks>,
    /// #4415 — the Player record's spell list (own + race `SPLO`, leveled
    /// lists resolved) and the permanent value changes its constant spells
    /// make, translated through the same canonical path as NPC spawn.
    pub(super) spells: Vec<u32>,
    pub(super) spell_modifiers: Vec<byroredux_scripting::ConstantModifier>,
    /// #5413 — the racial `SPLO` subset on its own, exactly what
    /// [`stamp_spell_list`](crate::npc_spawn::stamp_spell_list) stamps on
    /// NPC placement roots. The scripted `AddRaceSpells`/`RemoveRaceSpells`
    /// pair reads the [`byroredux_scripting::RaceSpells`] component it
    /// feeds; without it both were silent no-ops on the player (the only
    /// actor the #4415 lowering ever targets).
    pub(super) racial_spells: Vec<u32>,
    /// #5920 — the Player record's own perks (Skyrim's `PRKR`: 12 innate perks
    /// on the Player `NPC_`), the same `(perk FormID, rank)` source and "ride
    /// no template flag" rule as
    /// [`stamp_character_components`](crate::npc_spawn::stamp_character_components).
    /// Empty on games that author none (FO3 / FNV / Oblivion).
    pub(super) perks: Vec<(u32, u8)>,
}

impl Resource for PlayerCharacterTemplate {}

/// The native HUD vitals bars' canonical keys — (display label, AVIF FormID)
/// pairs resolved once per plugin load from the same AVIF table `ActorValues`
/// is keyed by. Presentation state only: never serialized, rebuilt from
/// records on every `install_catalog`, exactly like the restorable-effect
/// catalog it sits beside.
#[derive(Debug, Clone, Default)]
pub(crate) struct PlayerVitals {
    /// `(label key, AVIF editor id, AVIF FormID)` per bar; the drawn label is the load order's
    /// word for the key (`UiLabels`, GUI-PAGE-005).
    pub(super) bars: Vec<(&'static str, &'static str, u32)>,
    /// #4675 — canonical AVIF editor id → resolved FormID, from the same
    /// `vital_bar_candidates` table. The HUD drivers' bar tables carry
    /// editor ids (never literal FormIDs — the old hardcoded 0x2C9/0x2D0
    /// were fallout.rs's unit-test fixture ids, not real AVIFs) and
    /// resolve through this once per lookup instead of embedding ids.
    pub(super) by_editor_id: FxHashMap<&'static str, u32>,
    /// The rad meter (FO3 / FNV): `(label, AVIF FormID, full scale)`. The
    /// scale is the highest authored radiation sickness stage (`RADS`
    /// threshold — 1000 rads in `FalloutNV.esm`'s `Rad5`), so the gauge
    /// fills as the player nears the last stage. `None` when the profile
    /// names no radiation value or the master authors no stages.
    pub(super) radiation: Option<(&'static str, &'static str, u32, f32)>,
}

impl PlayerVitals {
    /// The resolved key for a canonical AVIF editor id (#4675).
    pub(crate) fn resolved(&self, editor_id: &str) -> Option<u32> {
        self.by_editor_id.get(editor_id).copied()
    }

    /// A table resolving exactly `pairs` (canonical editor id, AVIF FormID), for a test that needs the HUD
    /// bars to resolve without building an `EsmIndex`.
    #[cfg(test)]
    pub(crate) fn resolving(pairs: &[(&'static str, u32)]) -> Self {
        Self { bars: Vec::new(), by_editor_id: pairs.iter().copied().collect(), radiation: None }
    }
}

impl Resource for PlayerVitals {}

pub(super) fn build_player_vitals(index: &EsmIndex) -> PlayerVitals {
    // #4679 — the roster is `CharacterRulesProfile` data (same move #4447
    // made for `body_condition_base`), so a pool the game does not author
    // (or an index with no actor-value records installed) drops out per
    // candidate instead of the consumer guessing per GameKind. Oblivion's
    // pools resolve through the engine-supplied roster (#7010).
    let mut by_editor_id = FxHashMap::default();
    let bars = index
        .character_rules
        .vital_pools()
        .iter()
        .filter_map(|&(label, editor_id)| {
            let avif = index.actor_value_form_id(editor_id)?;
            by_editor_id.insert(editor_id, avif);
            Some((label, editor_id, avif))
        })
        .collect();
    let radiation = index.character_rules.radiation_gauge().and_then(|(label, editor_id)| {
        let avif = index.actor_value_form_id(editor_id)?;
        let scale = index.radiation_stages.values().map(|stage| stage.threshold).max()?;
        (scale > 0).then(|| {
            by_editor_id.insert(editor_id, avif);
            (label, editor_id, avif, scale as f32)
        })
    });
    PlayerVitals { bars, by_editor_id, radiation }
}

/// Compose the player's vitals bars from canonical `ActorValues`. Returns
/// `None` when there is no player body, it carries no actor values, or the
/// catalog resolved no bars — the HUD then draws nothing rather than empty
/// bars. `max` is the composed undamaged value (`base + set_override +
/// permanent + temporary`); `current` additionally subtracts the damage layer, so the
/// bar shows the red-equivalent missing share the same way combat damage
/// and restorative consumption read it.
pub(crate) fn vitals_snapshot(
    world: &World,
) -> Option<Vec<byroredux_native_ui::VitalBarView>> {
    use byroredux_core::ecs::components::ActorValues;
    // M48 GUI-HUD-004 — an original HUD that is up draws the player's vitals itself (the vanilla
    // meters the path service feeds, or the MenuXml bars); the native layer draws no second copy.
    // `hud.off` hides the original, and the native bars come back.
    if world.try_resource::<crate::hud::HudControl>().is_some_and(|control| control.visible) {
        return None;
    }
    let player = PlayerEntity::get(world)?;
    let vitals = world.try_resource::<PlayerVitals>()?;
    let values = world.get::<ActorValues>(player)?;
    let labels = world.try_resource::<byroredux_core::ui_labels::UiLabels>().map(|labels| labels.clone()).unwrap_or_default();
    let mut bars: Vec<byroredux_native_ui::VitalBarView> = vitals
        .bars
        .iter()
        .filter_map(|&(label, actor_value, avif)| {
            let entry = values.get(avif)?;
            let max = entry.undamaged();
            if max <= 0.0 {
                return None;
            }
            Some(byroredux_native_ui::VitalBarView {
                label: labels.shared(label),
                actor_value,
                current: max - entry.damage,
                max,
            })
        })
        .collect();
    // The rad meter accumulates rather than depletes: it shows the current
    // rads (none yet is an empty gauge, not a missing one) against the
    // last sickness stage, and is drawn only beside real pools.
    if let (Some((label, actor_value, avif, scale)), false) = (vitals.radiation, bars.is_empty()) {
        bars.push(byroredux_native_ui::VitalBarView {
            label: labels.shared(label),
            actor_value,
            current: values.current(avif).clamp(0.0, scale),
            max: scale,
        });
    }
    (!bars.is_empty()).then_some(bars)
}

/// Derive the player's actor values from the base Player `NPC_` record —
/// never the placed reference (`0x14`) — mirroring `stamp_actor_values`
/// (`npc_spawn/stamps.rs`) line for line: `derive_npc_actor_values`, then vitals
/// keyed by the resolved Health AVIF only when Health actually landed.
///
/// #4674 (CHAR-2026-09-21-D4-01) — with one difference from the NPC path:
/// the ruleset's `PlayerOnly` rows (FO3/FNV/FO4 Health + AP, Skyrim Light
/// Armor, Oblivion's pools) are evaluated HERE, for the player, against
/// the remaining seed — and the NPC-baked carried answers for those same
/// keys are dropped first. The NPC path answers Health/AP by baked values
/// or an NPC curve; the captures state the player's live values come from
/// the player formulas (FO4: Health 85 / AP 70, not the carried 150/100
/// the PRPS-then-DNAM push order was leaving). Stamping the evaluated
/// values means every consumer — `GetActorValue`'s carried fast path,
/// `vitals_snapshot`, combat damage, drowning — reads them without
/// needing player identity.
///
/// #5039 — the stamp is a cache of the formula, not a one-shot:
/// `attach_to_player` re-runs [`CharacterRuleset::refresh_player_only_bases`]
/// after the record's constant spells land, and
/// [`player_derived_stats_system`] re-runs it whenever an input (END, AGI,
/// level, …) moves afterwards.
///
/// [`CharacterRuleset::refresh_player_only_bases`]: byroredux_core::character::CharacterRuleset::refresh_player_only_bases
pub(super) fn build_player_character_template(index: &EsmIndex) -> PlayerCharacterTemplate {
    build_player_character_template_as(index, None)
}

/// The Player record as a character of `race` (#7828): the record itself for `None` or its own race.
/// A race chosen in character creation changes what the record's race feeds (skill bonuses, `SPLO`),
/// and nothing else of the record.
fn player_record_as(index: &EsmIndex, race: Option<u32>) -> Option<std::borrow::Cow<'_, byroredux_plugin::esm::records::NpcRecord>> {
    let record = index.npcs.get(&player_npc_form_id(index.game))?;
    Some(match race.filter(|race| *race != record.race_form_id) {
        Some(race) => std::borrow::Cow::Owned(byroredux_plugin::esm::records::NpcRecord { race_form_id: race, ..record.clone() }),
        None => std::borrow::Cow::Borrowed(record),
    })
}

/// [`build_player_character_template`] for a Player of `race` instead of the record's.
fn build_player_character_template_as(index: &EsmIndex, race: Option<u32>) -> PlayerCharacterTemplate {
    let Some(player) = player_record_as(index, race) else {
        return PlayerCharacterTemplate::default();
    };
    let player = &*player;
    // #4457 — resolve once, derive through the resolved view.
    let resolved = byroredux_plugin::equip::ResolvedNpc::resolve(player, index);
    let factions = crate::npc_spawn::faction_ranks_of(&resolved);
    let spells = byroredux_plugin::equip::resolve_actor_spells(&resolved, index);
    // #5413 — the racial subset beside the merged list, same pair
    // `stamp_spell_list` stamps on NPC roots, so the scripted
    // AddRaceSpells/RemoveRaceSpells pair works on the player too.
    let racial_spells = byroredux_plugin::equip::resolve_racial_spells(&resolved, index);
    let spell_modifiers: Vec<_> = spells
        .iter()
        .flat_map(|&spell| {
            byroredux_scripting::magic::canonical_spell(index, spell).constant_modifiers
        })
        .collect();
    let perks = resolved.shell.perks.clone();
    let pairs = byroredux_plugin::esm::records::derive_resolved_actor_values(&resolved, index);
    // #4678 — level + Background ride the same resolved Player record the
    // derivation consumes, so the stamps can't disagree with the values they
    // sit beside. #5047 — from the terminals, exactly like
    // `stamp_character_components`: level from the Use-Stats source,
    // race from the Use-Traits source, class from the Use-Stats source —
    // a templated Player record then stamps one consistent answer instead
    // of a terminal body race beside a shell Background race.
    let level = byroredux_plugin::esm::records::effective_actor_level(resolved.stats);
    let background = Some(byroredux_core::character::Background {
        race_form_id: resolved.r#traits.race_form_id,
        class_form_id: resolved.stats.class_form_id,
    });
    if pairs.is_empty() {
        // #6767 — pure record provenance, independent of the derivation:
        // Profiles without a population model can derive nothing, but their
        // Player still has a level and a race/class, as every
        // NPC does (`stamp_character_components` is unconditional).
        return PlayerCharacterTemplate {
            level: Some(level.max(0) as u16),
            background,
            factions,
            spells,
            spell_modifiers,
            racial_spells,
            perks,
            ..Default::default()
        };
    }
    // The ruleset is optional (profiles that build none); without it the
    // derivation stays the NPC answer, the pre-#4674 behaviour, rather
    // than an invented empty seed.
    match crate::npc_spawn::build_character_ruleset(index) {
        Some(ruleset) => {
            let player_only = ruleset.player_only_output_avifs();
            // Drop the NPC path's answers for player-only stats, then
            // evaluate the rows against the remaining SPECIAL/skills seed.
            let seed: Vec<_> = pairs
                .into_iter()
                .filter(|(id, _)| !player_only.contains(id))
                .collect();
            let mut values = byroredux_core::ecs::components::ActorValues::from_pairs(seed);
            let level = level.max(0) as u16;
            // Only Absolute rows are stamped (the #2933 contract): a
            // Multiplier row's eval is a ratio no consumer may read as a
            // value.
            ruleset.refresh_player_only_bases(&mut values, level);
            let health = index.health_actor_value_key().filter(|health| {
                values.get(*health).is_some()
            });
            PlayerCharacterTemplate {
                values: Some(values),
                vitals: health.map(|health| byroredux_core::ecs::components::ActorVitals {
                    health,
                }),
                level: Some(level),
                background,
                factions,
                spells,
                spell_modifiers,
                racial_spells,
                perks,
            }
        }
        None => {
            let health = index
                .health_actor_value_key()
                .filter(|health| pairs.iter().any(|(form_id, _)| form_id == health));
            PlayerCharacterTemplate {
                values: Some(byroredux_core::ecs::components::ActorValues::from_pairs(
                    pairs,
                )),
                vitals: health.map(|health| byroredux_core::ecs::components::ActorVitals {
                    health,
                }),
                level: Some(level.max(0) as u16),
                background,
                factions,
                spells,
                spell_modifiers,
                racial_spells,
                perks,
            }
        }
    }
}

/// The effects an ingestible starts on its user through the caster runtime: every authored effect of
/// an item the restoration plan does not cover, or only the scripted ones of an item it does (`planned`).
/// `None` refuses the whole item (#6229), with the restoration plan's all-or-nothing rule: the caster
/// runtime delivers only to self and plays no poison, so a header that is not simple consumption, a
/// touch/target delivery, an area, an effect the runtime does not model (other than the hard-coded
/// `UMON` usage monitor, #8145), or an effect-local CTDA that cannot be carried (alias / global /
/// swap-subject flags, a text or extra-data parameter) makes the item unavailable rather than partial.
/// An addiction needs a valid addiction chance and a withdrawal spell when it authors one (#8145);
/// the roll itself runs in [`byroredux::inventory::actions`].
///
/// #6610 — an effect-local CTDA that CAN be carried is: it travels with its effect
/// ([`GatedCastEffect`]) and is evaluated when the item is used. Refusing every conditioned effect left
/// New Vegas's Nuka-Cola unusable, its script effect being authored `GetIsID(player) == 1`.
pub(super) fn caster_effects(
    index: &EsmIndex,
    form_id: u32,
    planned: bool,
) -> Option<Vec<GatedCastEffect>> {
    let ItemKind::Aid {
        authored_effects: Some(authored),
        simple_consumption_header: true,
        addiction_chance,
        withdrawal_effect,
        ..
    } = &index.items.get(&form_id)?.kind
    else {
        return None;
    };
    if !addiction_chance.is_finite() || *addiction_chance < 0.0 {
        return None;
    }
    if let Some(withdrawal) = withdrawal_effect
        && *addiction_chance > 0.0
    {
        use byroredux_plugin::esm::records::SpellType;
        if !index
            .spells
            .get(withdrawal)
            .is_some_and(|spell| spell.spell_type == SpellType::Addiction)
        {
            return None;
        }
    }
    let umon = byroredux_scripting::magic_effects::UMON_EFFECT;
    let cast = byroredux_scripting::magic_effects::consumable_cast_effects(index, form_id);
    let mut effects = Vec::new();
    for (entry, effect) in authored.iter().zip(cast) {
        if planned && effect.script == 0 && effect.mgef != umon {
            continue; // the plan applies it; the usage monitor always starts through the caster
        }
        if (!effect.is_modelled() && effect.mgef != umon)
            || !conditions_are_carriable(entry)
            || entry.delivery.is_some_and(|delivery| delivery != 0)
            || entry.effect.area != 0
        {
            return None;
        }
        let hostile = index
            .resolve_magic_effect(entry.effect.effect_form_id)
            .is_some_and(|mgef| mgef.effect_flags & MGEF_FLAG_HOSTILE != 0);
        effects.push(GatedCastEffect { effect, conditions: entry.conditions.clone(), hostile });
    }
    Some(effects)
}

/// Whether an effect's CTDAs are plain enough to be evaluated later against the user: every flag byte is a
/// bare comparator (no `Use Global` / `Swap Subject and Target` / alias / package-data bits), the subject is the
/// user or the target (the same one at ingestion), and no parameter is text or extra data.
fn conditions_are_carriable(entry: &byroredux_plugin::esm::records::items::ConsumableEffect) -> bool {
    use byroredux_plugin::esm::records::condition::{ConditionValue, RunOn};
    entry.conditions.len() == entry.condition_flags.len()
        && entry.conditions.iter().zip(&entry.condition_flags).all(|(condition, flags)| {
            flags & 0x1e == 0
                && flags >> 5 <= 5
                && matches!(condition.run_on, RunOn::Subject | RunOn::Target)
                && condition.extra_data_id == 0
                && condition.param_1_text.is_none()
                && condition.param_2_text.is_none()
                && matches!(condition.comparand, ConditionValue::Literal(value) if value.is_finite())
        })
}

/// Rebuild item presentation metadata and the base player's starting loadout
/// from the resolved plugin index.
pub(crate) fn install_catalog(world: &mut World, index: &EsmIndex) {
    let mut restorations: FxHashMap<_, _> = index
        .items
        .keys()
        .filter_map(|&id| {
            byroredux_plugin::consumables::restoration_plan(index, id).map(|effects| (id, effects))
        })
        .collect();
    let mut script_effects: FxHashMap<_, _> = FxHashMap::default();
    for &id in index.items.keys() {
        let planned = restorations.contains_key(&id);
        match caster_effects(index, id, planned) {
            Some(effects) if !effects.is_empty() => {
                script_effects.insert(id, effects);
            }
            Some(_) => {}
            // A planned item whose scripted effect is refused is refused whole, never half-drunk.
            None if planned => {
                restorations.remove(&id);
            }
            None => {}
        }
    }
    let entries = index
        .items
        .iter()
        .map(|(&form_id, item)| {
            let authored_name = item.common.full_name.trim();
            let editor_id = item.common.editor_id.trim();
            let name = if !authored_name.is_empty() {
                authored_name.to_owned()
            } else if !editor_id.is_empty() {
                editor_id.to_owned()
            } else {
                format!("Item {form_id:08X}")
            };
            let (category, mut details, equip_target) = describe_kind(&item.kind);
            // Ammunition is equippable only where the game has a player bow (BOW-MOD-001): a Fallout gun takes the
            // first accepted ammunition the player carries and has no arrow slot.
            let equip_target = equip_target.filter(|target| *target != EquipTarget::Ammo || index.character_rules.bow().is_some());
            // A carried light is held in a hand only where the game has the hand model (Skyrim; Hand Equipment
            // HND-SLOT-005).
            let hand_model = index.game == byroredux_plugin::esm::reader::GameKind::Skyrim;
            let equip_target = equip_target.filter(|target| *target != EquipTarget::Torch || hand_model);
            if matches!(item.kind, ItemKind::Light { .. }) && equip_target.is_some() {
                details = "Torch (left hand)".to_owned();
            }
            if matches!(item.kind, ItemKind::Aid { .. }) {
                details = if let Some(plan) = restorations.get(&form_id) {
                    if plan.iter().any(|e| e.duration > 0) {
                        "Restores vital resources over time".to_owned()
                    } else if plan.iter().any(|e| !e.conditions.is_empty()) {
                        "Restores vital resources when its conditions are met".to_owned()
                    } else {
                        "Restores vital resources immediately".to_owned()
                    }
                } else if script_effects.contains_key(&form_id) {
                    "Applies its effects when used".to_owned()
                } else {
                    "Consumable (effects unavailable)".to_owned()
                };
            }
            let (weapon_damage, weapon_reach, weapon_speed, weapon_sound, weapon_sneak) = match &item.kind {
                ItemKind::Weapon {
                    damage,
                    reach,
                    speed,
                    sound_level,
                    crit_mult,
                    crit_damage,
                    anim_type,
                    oblivion_type,
                    ..
                } => (
                    Some(*damage as f32),
                    *reach,
                    *speed,
                    sound_level.map(action_sound),
                    // The game's own weapon-type codes; each ruleset row reads the one it keys on (FO3 / FNV
                    // melee is animation types 0-2, Skyrim's table is indexed by its animation type, Oblivion's
                    // ladder by its `DATA` type).
                    Some(byroredux_core::stealth::SneakWeapon {
                        critical_damage: *crit_damage,
                        critical_chance_mult: *crit_mult,
                        anim_type: *anim_type,
                        oblivion_type: *oblivion_type,
                    }),
                ),
                _ => (None, 0.0, 0.0, None, None),
            };
            (
                form_id,
                InventoryItemDefinition {
                    name,
                    category,
                    value: item.common.value,
                    weight: item.common.weight.max(0.0),
                    details,
                    equip_target,
                    weapon_damage,
                    weapon_reach,
                    weapon_speed,
                    weapon_sound,
                    weapon_sneak,
                },
            )
        })
        .collect();
    // #8145 — the addiction rules for FO3 / FNV ingestibles: the GECK precondition is both a
    // non-zero Addiction Chance and a Withdrawal Effect spell.
    let addictions: FxHashMap<u32, AddictionRule> = index
        .items
        .iter()
        .filter_map(|(&form_id, item)| {
            let ItemKind::Aid {
                magic_effects,
                addiction_chance,
                withdrawal_effect,
                authored_effects,
                ..
            } = &item.kind
            else {
                return None;
            };
            let withdrawal = (*withdrawal_effect)?;
            if !addiction_chance.is_finite() || *addiction_chance <= 0.0 {
                return None;
            }
            let usage_magnitude = authored_effects
                .as_ref()
                .and_then(|effects| {
                    effects
                        .iter()
                        .find(|entry| entry.effect.effect_form_id == byroredux_scripting::magic_effects::UMON_EFFECT)
                        .map(|entry| entry.effect.magnitude)
                })
                .filter(|magnitude| magnitude.is_finite() && *magnitude >= 0.0);
            let usage_monitor = magic_effects.contains(&byroredux_scripting::magic_effects::UMON_EFFECT);
            Some((
                form_id,
                AddictionRule {
                    chance: *addiction_chance,
                    withdrawal,
                    usage_monitor,
                    usage_magnitude: usage_magnitude.unwrap_or(0.0),
                },
            ))
        })
        .collect();
    let addiction_usage_threshold = index
        .game_setting_float("fAddictionUsageMonitorThreshold")
        .filter(|value| value.is_finite() && *value >= 0.0)
        .unwrap_or(DEFAULT_ADDICTION_USAGE_THRESHOLD);
    world.insert_resource(InventoryCatalog {
        restorations,
        script_effects,
        entries,
        containers: index.containers.keys().copied().collect(),
        player_base_form_id: player_npc_form_id(index.game),
        // Only the FO3 / FNV parsers record an ingestible's equip type.
        chems: index
            .items
            .iter()
            .filter(|(_, item)| {
                matches!(item.kind, ItemKind::Aid { .. }) && item.common.fallout_equip_type == Some(EQUIP_TYPE_CHEMS)
            })
            .map(|(&form_id, _)| form_id)
            .collect(),
        addictions,
        addiction_usage_threshold,
        radiation_value: index.actor_value_form_id("RadiationRads"),
    });
    world.insert_resource(build_player_template(index));
    world.insert_resource(build_player_character_template(index));
    world.insert_resource(build_player_vitals(index));
}

pub(super) fn describe_kind(kind: &ItemKind) -> (&'static str, String, Option<EquipTarget>) {
    match kind {
        ItemKind::Armor {
            biped_flags,
            dt,
            dr,
            armor_rating_x100,
            ..
        } => {
            let protection = if *armor_rating_x100 > 0 {
                format!("Armor rating {:.1}", *armor_rating_x100 as f32 / 100.0)
            } else if *dt > 0.0 || *dr > 0 {
                format!("DT {:.1} · DR {}", dt, dr)
            } else {
                "Armor".to_owned()
            };
            (
                "Armor",
                protection,
                // The authored mask verbatim — every bit of it addresses a
                // biped slot, including bit 31 (#3112).
                (*biped_flags != 0).then_some(EquipTarget::BipedSlots(*biped_flags)),
            )
        }
        ItemKind::Weapon { damage, .. } => (
            "Weapon",
            format!("Damage {damage}"),
            Some(EquipTarget::Weapon),
        ),
        ItemKind::Ammo { damage, .. } => ("Ammo", format!("Damage {damage:.1}"), Some(EquipTarget::Ammo)),
        ItemKind::Aid { .. } => ("Aid", "Consumable".to_owned(), None),
        ItemKind::Ingredient { .. } => ("Ingredient", "Ingredient".to_owned(), None),
        ItemKind::Book { .. } => ("Book", "Book".to_owned(), None),
        ItemKind::Scroll { .. } => ("Scroll", "Scroll (casting unavailable)".to_owned(), None),
        ItemKind::Apparatus { .. } => (
            "Apparatus",
            "Alchemy apparatus (crafting unavailable)".to_owned(),
            None,
        ),
        ItemKind::Light { .. } => (
            "Light",
            "Carried light (equipping unavailable)".to_owned(),
            Some(EquipTarget::Torch),
        ),
        ItemKind::Note { .. } => ("Note", "Note".to_owned(), None),
        ItemKind::Key => ("Key", "Key".to_owned(), None),
        ItemKind::Mod { .. } => ("Mods", "Loose object modification".to_owned(), None),
        ItemKind::Junk => ("Junk", "Scrappable components".to_owned(), None),
        ItemKind::Misc => ("Misc", "Miscellaneous item".to_owned(), None),
    }
}

pub(super) fn build_player_template(index: &EsmIndex) -> PlayerInventoryTemplate {
    build_player_template_for(index, player_npc_form_id(index.game))
}

pub(super) fn build_player_template_for(index: &EsmIndex, player_form_id: u32) -> PlayerInventoryTemplate {
    let Some(player) = index.npcs.get(&player_form_id) else {
        log::error!(
            "Player inventory unavailable: {:?} NPC_ {:08X} is missing from the resolved index",
            index.game,
            player_form_id,
        );
        return PlayerInventoryTemplate::default();
    };
    // #4457 — the player path resolves the TPLT view once and reads both
    // the derivation and the CNTO carry list through it.
    // #5047 — level and outfit read the Use-Stats / Use-Inventory
    // terminals, the same sources `NpcSpawnJob` consumes, so a templated
    // Player expands its gear at the level the engine actually uses.
    let resolved = byroredux_plugin::equip::ResolvedNpc::resolve(player, index);
    let actor_level = effective_actor_level(resolved.stats);
    let mut inventory = Inventory::new();
    let mut equipment = EquipmentSlots::new();
    let mut equipped_weapon = None;
    let mut expanded = Vec::new();

    // Skyrim+ authors initial worn gear through OTFT. Older games generally
    // equip armor directly from CNTO, so their carried armor is equipped below.
    if let Some(outfit_id) = resolved.inventory.default_outfit
        && let Some(outfit) = index.outfits.get(&outfit_id) {
            for &form_id in &outfit.items {
                expanded.clear();
                byroredux_plugin::equip::expand_leveled_form_id(
                    form_id,
                    actor_level,
                    index,
                    &mut expanded,
                );
                for resolved in expanded.drain(..) {
                    let item_index = add_stack(&mut inventory, resolved, 1);
                    equip_armor(index, &mut equipment, resolved, item_index);
                    prefer_weapon(index, resolved, item_index, &mut equipped_weapon);
                }
            }
        }

    let equip_carried_armor = resolved.inventory.default_outfit.is_none();
    for entry in &resolved.inventory.inventory {
        let count = entry.count.max(0) as u32;
        if count == 0 {
            continue;
        }
        expanded.clear();
        byroredux_plugin::equip::expand_leveled_form_id(
            entry.item_form_id,
            actor_level,
            index,
            &mut expanded,
        );
        for resolved in expanded.drain(..) {
            let item_index = add_stack(&mut inventory, resolved, count);
            if equip_carried_armor {
                equip_armor(index, &mut equipment, resolved, item_index);
            }
            prefer_weapon(index, resolved, item_index, &mut equipped_weapon);
        }
    }

    let equipped_weapon = equip_starting_weapon(index, &inventory, &mut equipment, equipped_weapon);
    PlayerInventoryTemplate {
        inventory,
        equipment,
        equipped_weapon,
    }
}

pub(super) fn add_stack(inventory: &mut Inventory, form_id: u32, count: u32) -> InventoryIndex {
    inventory.add(ItemStack::new(form_id, count))
}

pub(super) fn equip_armor(
    index: &EsmIndex,
    equipment: &mut EquipmentSlots,
    form_id: u32,
    inventory_index: InventoryIndex,
) {
    let Some(ItemKind::Armor { biped_flags, .. }) =
        index.items.get(&form_id).map(|item| &item.kind)
    else {
        return;
    };
    if *biped_flags != 0 {
        equipment.equip(*biped_flags, inventory_index);
    }
}

/// Select one deterministic weapon from authored inventory: highest base
/// damage wins, then lowest FormID breaks ties. Multiple LVLI outcomes can
/// still be carried, but only one becomes live combat state.
pub(crate) fn prefer_weapon(
    index: &EsmIndex,
    form_id: u32,
    inventory_index: InventoryIndex,
    equipped: &mut Option<EquippedWeapon>,
) {
    let Some(ItemKind::Weapon {
        damage,
        reach,
        speed,
        equip_type,
        ..
    }) = index.items.get(&form_id).map(|item| &item.kind)
    else {
        return;
    };
    if index.game == GameKind::Skyrim && weapon_slot_hands(index, *equip_type) == SlotHands::None {
        return;
    }
    let candidate = EquippedWeapon {
        inventory_index,
        base_form_id: form_id,
        damage: *damage as f32,
        reach: *reach,
        speed: *speed,
    };
    if equipped.is_none_or(|current| {
        candidate.damage > current.damage
            || (candidate.damage == current.damage && candidate.base_form_id < current.base_form_id)
    }) {
        *equipped = Some(candidate);
    }
}

/// Assign the chosen starting weapon to its authored hand and keep the right-hand combat cache in sync.
pub(crate) fn equip_starting_weapon(
    index: &EsmIndex,
    inventory: &Inventory,
    equipment: &mut EquipmentSlots,
    selected: Option<EquippedWeapon>,
) -> Option<EquippedWeapon> {
    let weapon = selected?;
    if index.game != GameKind::Skyrim {
        equipment.equip_weapon(weapon.inventory_index);
        return Some(weapon);
    }
    let ItemKind::Weapon { equip_type, .. } = &index.items.get(&weapon.base_form_id)?.kind else {
        return None;
    };
    let hands = weapon_slot_hands(index, *equip_type);
    let shields_worn = if matches!(hands, SlotHands::Left | SlotHands::Both) {
        worn_skyrim_shields(index, inventory, equipment).collect()
    } else {
        Vec::new()
    };
    equip_to_hand(
        equipment,
        HandEquip::Weapon { index: weapon.inventory_index, hands },
        Hand::Right,
        &HandFacts { shields_worn, ..Default::default() },
    )?;
    (equipment.weapon == Some(weapon.inventory_index)).then_some(weapon)
}

/// Worn armor rows whose authored equip slot occupies Skyrim's left hand.
pub(crate) fn worn_skyrim_shields<'a>(
    index: &'a EsmIndex,
    inventory: &'a Inventory,
    equipment: &'a EquipmentSlots,
) -> impl Iterator<Item = InventoryIndex> + 'a {
    equipment.occupants.iter().flatten().copied().filter(move |&row| {
        let Some(stack) = inventory.get(row) else { return false };
        matches!(index.items.get(&stack.base_form_id).map(|item| &item.kind),
            Some(ItemKind::Armor { equip_type, .. }) if slot_hands(&index.equip_slots, *equip_type) == SlotHands::Left)
    })
}

/// #7828 — the player's race changed in character creation (`Game.ShowRaceMenu`): move what the old
/// race gave onto what the new one gives, leaving everything else the player has (SPECIAL spent on
/// the next screen, tagged skills, gear, other spells) as it is. The stamps [`attach_to_player`] made
/// came from the Player record's own race, and nothing else reads the chosen one.
///
/// - Actor values: each key's base moves by the difference between the two races' derivations, so a
///   Nord's Illusion 15 becomes a High Elf's 25 and a skill both races share is untouched. The pools
///   that follow the formulas are refreshed from the new bases.
/// - Spells: the racial abilities only the old race had come off with their modifiers
///   (`remove_spell`), the new race's go on (`add_spell`).
/// - `RaceSpells`: the new race's set, which `AddRaceSpells` / `RemoveRaceSpells` act on.
///
/// The saved columns (`ActorValues`, `SpellList`) carry the result across a load; `RaceSpells` is
/// not saved and is re-stamped from the saved identity ([`restamp_race_spells`]).
pub(crate) fn change_player_race(world: &mut World, player: byroredux_core::ecs::EntityId, from: u32, to: u32) {
    if from == to {
        return;
    }
    let Some(index) = world.try_resource::<crate::components::LoadedCellIndex>().map(|index| index.0.clone()) else {
        return;
    };
    let before = build_player_character_template_as(&index, Some(from));
    let after = build_player_character_template_as(&index, Some(to));
    if let (Some(old), Some(new)) = (&before.values, &after.values)
        && let Some(mut live) = world.query_mut::<byroredux_core::ecs::components::ActorValues>()
        && let Some(live) = live.get_mut(player)
    {
        let base = |values: &byroredux_core::ecs::components::ActorValues, key| values.get_base(key).map_or(0.0, |entry| entry.base);
        let keys: std::collections::BTreeSet<u32> = old.iter().chain(new.iter()).map(|(key, _)| key).collect();
        for key in keys {
            let delta = base(new, key) - base(old, key);
            if delta != 0.0 {
                let moved = base(live, key) + delta;
                live.set_base(key, moved);
            }
        }
    }
    for spell in before.spells.iter().filter(|spell| !after.spells.contains(spell)) {
        byroredux_scripting::magic::remove_spell(world, player, *spell);
    }
    for spell in after.spells.iter().filter(|spell| !before.spells.contains(spell)) {
        byroredux_scripting::magic::add_spell(world, player, *spell);
    }
    world.insert(player, byroredux_scripting::RaceSpells(after.racial_spells));
    if let Some(mut backgrounds) = world.query_mut::<byroredux_core::character::Background>()
        && let Some(background) = backgrounds.get_mut(player)
    {
        background.race_form_id = to;
    }
    // The pools that follow the formulas (Health, Magicka, ...) read the new bases.
    crate::systems::player_derived_stats_system(world, 0.0);
}

/// #7828 — put the racial `SPLO` set of the race saved with the character back on the player after
/// a load. The values and the spell list come back from the save with the new race already applied;
/// `RaceSpells` is re-stamped at every spawn from the Player record's race.
pub(crate) fn restamp_race_spells(world: &World, player: byroredux_core::ecs::EntityId, race: u32) {
    let Some(index) = world.try_resource::<crate::components::LoadedCellIndex>().map(|index| index.0.clone()) else {
        return;
    };
    let Some(record) = player_record_as(&index, Some(race)) else {
        return;
    };
    let resolved = byroredux_plugin::equip::ResolvedNpc::resolve(&record, &index);
    let racial = byroredux_plugin::equip::resolve_racial_spells(&resolved, &index);
    if let Some(mut stamps) = world.query_mut::<byroredux_scripting::RaceSpells>() {
        stamps.insert(player, byroredux_scripting::RaceSpells(racial));
    }
}

/// Attach canonical inventory state to a newly-created player body.
pub(crate) fn attach_to_player(world: &mut World, player: byroredux_core::ecs::EntityId) {
    let template = world
        .try_resource::<PlayerInventoryTemplate>()
        .map(|template| template.clone())
        .unwrap_or_default();
    world.insert(player, template.inventory);
    world.insert(player, template.equipment);
    if let Some(weapon) = template.equipped_weapon {
        world.insert(player, weapon);
    }
    // #4458 — the player's CHARAL seed rides the same one-shot attach as
    // the inventory seed: `ActorValues` + `ActorVitals` derived from the
    // base Player NPC_ record, the exact stamps `stamp_actor_values` puts
    // on every NPC. The consumable (`consume_item`) and drowning
    // (`apply_player_drowning_damage`) paths gate on precisely these two
    // components; before this they were structurally Unavailable in every
    // fresh session.
    let character = world
        .try_resource::<PlayerCharacterTemplate>()
        .map(|template| template.clone())
        .unwrap_or_default();
    if let Some(mut values) = character.values {
        // #4415 — the Player record's constant spells (racial abilities).
        byroredux_scripting::magic::apply_modifiers(&mut values, &character.spell_modifiers, 1.0);
        // #5039 — the template evaluated the player-only pools before these
        // modifiers existed; an END/AGI ability must reach Health/AP now.
        if let (Some(ruleset), Some(level)) = (
            world.try_resource::<byroredux_core::character::CharacterRuleset>(),
            character.level,
        ) {
            ruleset.refresh_player_only_bases(&mut values, level);
        }
        world.insert(player, values);
    }
    world.insert(player, byroredux_scripting::SpellList(character.spells));
    // #5413 — the racial subset beside the list, the same pair
    // `stamp_spell_list` stamps on NPC placement roots: the scripted
    // AddRaceSpells/RemoveRaceSpells pair reads this component, and the
    // player body path is the one placement route that skips the stamp.
    world.insert(player, byroredux_scripting::RaceSpells(character.racial_spells));
    if let Some(vitals) = character.vitals {
        world.insert(player, vitals);
    }
    // #4678 — the level the Health derivation assumed, and the race/class
    // provenance from the same record: `GetLevel`/`GetXPForNextLevel` and
    // the loot/melee level-1 defaults now read real data instead of
    // divergent fallbacks (0 in one consumer, 1 in the next).
    if let Some(level) = character.level {
        world.insert(
            player,
            byroredux_core::character::CharacterLevel {
                level,
                xp: 0,
            },
        );
    }
    if let Some(background) = character.background {
        world.insert(player, background);
    }
    // #4699 — the player's own authored factions (FNV PlayerFaction and
    // 21 more; 4 on Skyrim), so the theft rule's membership exemption and
    // `GetFactionRank`/`GetInFaction` on the player read real data.
    if let Some(factions) = character.factions {
        world.insert(player, factions);
    }
    // #5920 — the Player record's own perks (Skyrim authors 12), stamped like
    // the NPC path does: the component only exists when there is something to
    // own, and `levelup perk` / script `AddPerk` create it on demand.
    if !character.perks.is_empty() {
        world.insert(
            player,
            byroredux_core::character::Perks {
                entries: character
                    .perks
                    .iter()
                    .map(|&(perk_form_id, rank)| byroredux_core::character::PerkRank { perk_form_id, rank })
                    .collect(),
            },
        );
    }
}

/// A weapon's `VNAM` sound level as the detection formula's action sound.
fn action_sound(level: byroredux_plugin::esm::records::WeaponSoundLevel) -> byroredux_core::stealth::ActionSound {
    use byroredux_core::stealth::ActionSound;
    use byroredux_plugin::esm::records::WeaponSoundLevel;
    match level {
        WeaponSoundLevel::Loud => ActionSound::Loud,
        WeaponSoundLevel::Normal => ActionSound::Normal,
        WeaponSoundLevel::Silent => ActionSound::Silent,
    }
}
