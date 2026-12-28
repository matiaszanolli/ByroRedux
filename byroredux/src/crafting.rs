//! Crafting at a workbench — Skyrim and Fallout 4 `COBJ` recipes (M43).
//!
//! A recipe (`COBJ`) names the item it creates (`CNAM`), how many (`NAM1`), the
//! ingredients (`CNTO`), the bench keyword it is crafted at (`BNAM`) and the
//! conditions the crafter must meet (`CTDA`, the perk gates). A bench is a
//! placed `FURN` whose base carries that keyword among its `KWDA` (the forge's
//! `CraftingSmithingForge`, the cookpot's `CraftingCookpot`, …).
//!
//! Crafting from the bench: list the recipes whose keyword the bench carries
//! ([`recipes_at`]), show which of them the player's ingredients cover, and
//! [`craft`] one — the ingredients leave the inventory, the created item joins
//! it, and the Story Manager's `CRFT` (Craft Item) is raised with the bench in
//! `R1` and the session location in `L1`
//! (`OnStoryCraftItem(akBench, akLocation, akCreatedItem)`).
//!
//! Crafting at a forge raises Smithing: UESP *Skyrim:Smithing* gives the XP of
//! smithing an item as `3 × item value^0.65 + 25` ([`smithing_xp`]), in the
//! skill's usage units, so it banks through the same `AdvanceSkill` path a script
//! uses (`PendingSkillAdvances`). Which benches give it is authored: a Skyrim
//! furniture's `WBDT` names the skill it uses (CRFT-DATA-009), so a forge is
//! credited and a smelter or tanning rack is not. A bench that uses another
//! skill (Dragonborn's staff enchanter) is credited nothing: no source gives
//! the amount (`docs/engine/crafting-corpus.md` §6).
//!
//! A Fallout 4 chemistry lab or cooking stove craft awards character experience: the master's `fCookingExp` settings
//! applied to the summed value of the recipe's ingredients ([`item_experience`], corpus §6, #7761), queued as a modified
//! grant (`PendingPlayerXp`) so the engine scales it by Intelligence the way it does a script's reward. No other
//! operation awards any.
//!
//! **Improving** (tempering) is the other half of the Smithing bench: the recipes at a bench whose `WBDT` Bench
//! Type is Smithing Weapon or Smithing Armor (the grindstone, the armor workbench) name the item they improve and
//! the material it costs, and *improve a held copy* instead of making one ([`improve_item`], with the quality
//! table and XP in [`crate::smithing`]). The perks act through the recipe's own conditions (Arcane Blacksmith
//! lets an enchanted item be improved) and through the `Mod Tempering Health` entry point (the material perks,
//! which unlock the qualities sooner). The perk-improved yields therefore live here, on the improving action —
//! not on the forge craft, which they never touched.
//!
//! A recipe whose conditions the player fails is not listed. One whose eligibility cannot be established, on a
//! condition the engine does not model, is listed blocked and names the condition (CRFT-GATE-003).
//!
//! **Fallout 3** has no recipe record: its workbench is a script, read into the same catalog and run
//! through the same transaction ([`schematics`]).
//!
//! **Fallout 4**'s `COBJ` authors its ingredients as components (`FVPA`), which `parse_cobj` reads; the catalog
//! turns each component into the scrap item that yields it (`component_records`). A modification recipe names
//! no bench and is offered on the selected copy instead ([`modify`]).
//!
//! Not modelled: the crafting animation.

pub(crate) mod modify;
pub(crate) mod report;
mod research;
mod schematics;
pub(crate) mod sourcing;
mod transaction;

#[cfg(test)]
pub(crate) use transaction::craft;
pub(crate) use transaction::{craft_batch, craft_for_copy, CraftingSession};

use crate::inventory::InventoryCatalog;
use crate::systems::PlayerEntity;
use byroredux_core::ecs::components::{Inventory, ItemInstanceId, ItemStack};
use byroredux_core::ecs::storage::EntityId;
use byroredux_core::ecs::world::World;
use byroredux_core::ecs::Resource;
use byroredux_plugin::esm::reader::GameKind;
use byroredux_plugin::esm::records::condition::ConditionList;
use byroredux_plugin::esm::records::{EsmIndex, ItemKind, ObjectModRecord, WorkbenchData};
use std::collections::HashMap;
use std::sync::Arc;

/// A skill requirement: it blocks the craft, never the listing (GECK *Recipe Entry*; CRFT-GATE-002).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct SkillGate {
    /// The ObScript actor-value code (`RCPE` `DATA`), resolved to an AVIF when the recipe is planned.
    pub(crate) code: u32,
    pub(crate) level: u32,
}

/// A perk a recipe requires beside its conditions (Starfield `RQPK`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct PerkGate {
    pub(crate) perk: u32,
    pub(crate) rank: u32,
    pub(crate) name: String,
}

fn perk_gates(index: &EsmIndex, required: &[(u32, u32)]) -> Vec<PerkGate> {
    required
        .iter()
        .map(|&(perk, rank)| {
            let name = index.perks.get(&perk).map(|record| {
                if record.full_name.is_empty() { record.editor_id.clone() } else { record.full_name.clone() }
            });
            PerkGate { perk, rank, name: name.unwrap_or_else(|| format!("perk {perk:08X}")) }
        })
        .collect()
}

/// One craftable recipe.
#[derive(Debug, Clone)]
pub(crate) struct Recipe {
    pub(crate) form_id: u32,
    /// The first (for a Skyrim `COBJ`, the only) item the recipe yields, and how many.
    pub(crate) output: u32,
    pub(crate) output_count: u32,
    /// The items after the first: a New Vegas breakdown yields several (CRFT-DATA-002).
    pub(crate) extra_outputs: Vec<(u32, u32)>,
    pub(crate) ingredients: Vec<(u32, u32)>,
    /// The station selector: Skyrim's bench keyword (`COBJ` `BNAM`) or New Vegas's recipe category
    /// (`RCPE` `DATA`), both of which a station resolves to a set of.
    pub(crate) station: u32,
    pub(crate) conditions: ConditionList,
    /// New Vegas: the skill and level the craft needs.
    pub(crate) gate: Option<SkillGate>,
    pub(crate) perks: Vec<PerkGate>,
    /// The most runs one commit takes (CRFT-UI-002); 1 is one at a time. New Vegas's menu asks for up to
    /// [`NEW_VEGAS_BATCH_LIMIT`], a Starfield Industrial Workbench recipe has no stated maximum, and no source
    /// confirms a quantity at any other station.
    pub(crate) batch_limit: u32,
    /// Starfield: this is a research project, and making it contributes to it ([`research`]).
    pub(crate) research: Option<Arc<research::Project>>,
    /// New Vegas: the recipe's own name in the menu (`FULL`); a `COBJ` is named for what it makes.
    pub(crate) name: Option<String>,
    /// The misc stat a committed craft raises, once per run: New Vegas's `Items Crafted` (corpus §6).
    pub(crate) stat: Option<&'static str>,
    /// The experience a committed craft awards the player: a Fallout 4 chemistry or cooking craft's
    /// [`item_experience`], 0 for every other recipe (corpus §6, #7761).
    pub(crate) experience: u32,
    /// Why the recipe can never be crafted as authored: it is listed and blocked (CRFT-GATE-006).
    pub(crate) unusable: Option<&'static str>,
    /// Whether what it makes runs its `OnAdd` block. A New Vegas recipe's output does not (GECK *Recipe
    /// Entry*, CRFT-TXN-009).
    pub(crate) runs_on_add: bool,
    /// Fallout 3: the workbench-script branch this was read from. `form_id` and `station` are then the
    /// script, and the branch's button tells its recipes apart.
    pub(crate) schematic: Option<Arc<byroredux_scripting::obscript_schematics::Schematic>>,
}

impl Recipe {
    /// What tells recipes of one `form_id` apart: a script branch's button, 0 for a record.
    pub(crate) fn branch(&self) -> i32 {
        self.schematic.as_ref().map_or(0, |schematic| schematic.button)
    }

    /// Every item the recipe yields, in authored order.
    pub(crate) fn outputs(&self) -> impl Iterator<Item = (u32, u32)> + '_ {
        std::iter::once((self.output, self.output_count)).chain(self.extra_outputs.iter().copied())
    }
}

/// Where a craft happens: a placed bench, and for a station that picks a category (a New Vegas bench's
/// `ShowRecipeMenu <category>`) that category. A Skyrim station is its bench's keywords.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Station {
    pub(crate) bench: EntityId,
    pub(crate) category: Option<u32>,
}

impl Station {
    pub(crate) fn at(bench: EntityId) -> Self {
        Self { bench, category: None }
    }

    pub(crate) fn in_category(bench: EntityId, category: u32) -> Self {
        Self { bench, category: Some(category) }
    }
}

impl From<EntityId> for Station {
    fn from(bench: EntityId) -> Self {
        Self::at(bench)
    }
}

/// Every recipe of the load order and the keywords of every furniture base.
/// `NOT_SAVED_BY_DESIGN`: rebuilt from the records every boot.
#[derive(Debug, Default, Clone)]
pub(crate) struct CraftingBook {
    recipes: Arc<Vec<Recipe>>,
    /// Bench keyword → indices into `recipes` (ascending): the station query reads only these (CRFT-UI-004).
    by_keyword: Arc<HashMap<u32, Vec<u32>>>,
    /// What the book was built from, so an unchanged load order reuses it (CRFT-UI-008).
    source: u64,
    /// New Vegas: the activator bases whose script opens a recipe category (`ShowRecipeMenu <category>`),
    /// so the diagnostic path finds a bench the way an activation would.
    bench_categories: Arc<HashMap<u32, u32>>,
    /// New Vegas: the base recipe categories, by name for the page's heading.
    category_names: Arc<HashMap<u32, String>>,
    bench_keywords: Arc<HashMap<u32, Vec<u32>>>,
    /// Furniture bases that carry a keyword some recipe is crafted at.
    bench_bases: Arc<std::collections::HashSet<u32>>,
    /// What each furniture bench does, from its authored workbench data. A base with none (the games that
    /// author or decode no `WBDT`) is [`Workbench::PLAIN`].
    workbenches: Arc<HashMap<u32, Workbench>>,
    /// Item bases that carry an object effect (`EITM`): the enchanted-item gate of the improving recipes.
    enchanted_items: Arc<std::collections::HashSet<u32>>,
    /// `NOTE` bases: a recipe that makes one gives the player the note, not an inventory item (CRFT-TXN-011).
    notes: Arc<std::collections::HashSet<u32>>,
    /// Actor value (AVIF) → its authored name, for a skill requirement's blocking reason.
    skill_names: Arc<HashMap<u32, String>>,
    /// Fallout 4: every object modification (`OMOD`), by form. A recipe that makes one is a modification recipe.
    object_mods: Arc<HashMap<u32, ObjectModRecord>>,
    /// Fallout 4: attach point → the modification recipes (indices into `recipes`) for that slot. A modification
    /// recipe has no bench keyword, so the station query never reaches it; the selected item does (design §8).
    modifications: Arc<HashMap<u32, Vec<u32>>>,
    /// Fallout 4: the weapons and armor a modification can be installed on, by base form.
    moddable: Arc<HashMap<u32, Moddable>>,
    /// Fallout 4: the junk items a component shortfall can be met from, and what each yields (CRFT-TXN-005).
    junk: Arc<sourcing::JunkTable>,
}

/// What a modification recipe's link to an item reads from the item's base record (corpus §5).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Moddable {
    /// The record type: `WEAP` or `ARMO`.
    pub(crate) class: [u8; 4],
    /// `KWDA`: the mod-association keywords.
    pub(crate) keywords: Vec<u32>,
    /// `APPR`: the attach points the item has.
    pub(crate) slots: Vec<u32>,
}

/// What a station does with a recipe, and the skill its crafts use (CRFT-DATA-009).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Workbench {
    /// A recipe here improves a held copy of its item instead of making one.
    pub(crate) improves: bool,
    pub(crate) skill: Option<&'static str>,
    /// Starfield: this bench lists research projects rather than item recipes.
    pub(crate) researches: bool,
    /// Fallout 4: the record type of the held items this bench installs modifications on (`WEAP` at a weapons
    /// bench, `ARMO` at an armor bench), instead of listing item recipes. The interim bench-to-class rule
    /// (design §8, #7665).
    pub(crate) modifies: Option<[u8; 4]>,
}

impl Workbench {
    /// A station with no workbench data: it makes things and uses no skill.
    const PLAIN: Self = Self { improves: false, skill: None, modifies: None, researches: false };

    /// The recipe menu a furniture opens, or `None` when its Bench Type opens none of the menus this title lists
    /// `COBJ` in. Skyrim lists them at the create-object and the two smithing benches (the enchanting and alchemy
    /// menus list none). Fallout 4 lists items at the create-object and alchemy benches (its chemistry and cooking
    /// stations are the alchemy type, [`WorkbenchData::ALCHEMY`]); its weapons and armor benches install
    /// modifications on a held weapon or armor and list no item recipe (crafting design §8). The power-armor and
    /// robot benches are not modelled: no source names which attach points belong to them.
    fn from_data(data: WorkbenchData, game: GameKind) -> Option<Self> {
        let (improves, modifies) = match (game, data.bench_type) {
            (GameKind::Fallout4, WorkbenchData::CREATE_OBJECT | WorkbenchData::ALCHEMY) => (false, None),
            (GameKind::Fallout4, WorkbenchData::SMITHING_WEAPON) => (false, Some(*b"WEAP")),
            (GameKind::Fallout4, WorkbenchData::SMITHING_ARMOR) => (false, Some(*b"ARMO")),
            (GameKind::Fallout4, _) => return None,
            // Starfield's industrial, cooking and chemistry benches are the alchemy type. Its weapon and armor benches
            // install modifications, as Fallout 4's do. Its research benches list research projects and nothing else.
            (GameKind::Starfield, WorkbenchData::ALCHEMY | WorkbenchData::RESEARCH) => (false, None),
            (GameKind::Starfield, WorkbenchData::SMITHING_WEAPON) => (false, Some(*b"WEAP")),
            (GameKind::Starfield, WorkbenchData::SMITHING_ARMOR) => (false, Some(*b"ARMO")),
            (GameKind::Starfield, _) => return None,
            (_, WorkbenchData::CREATE_OBJECT) => (false, None),
            (_, WorkbenchData::SMITHING_WEAPON | WorkbenchData::SMITHING_ARMOR) => (true, None),
            _ => return None,
        };
        let researches = game == GameKind::Starfield && data.bench_type == WorkbenchData::RESEARCH;
        // The skill table `WBDT` indexes is Skyrim's and later; Starfield's byte is not read as one.
        let skill = data.skill_name().filter(|_| game != GameKind::Starfield);
        Some(Self { improves, skill, modifies, researches })
    }
}

/// The skill smithing raises, and whose level sets how far an item can be improved. It is the one skill a craft
/// is credited in: no source gives the amount for another.
const SMITHING_SKILL: &str = "Smithing";

/// UESP *Skyrim:Smithing*, "Crafting Items": the skill XP of smithing one item is
/// `3 × item value^0.65 + 25`.
pub(crate) fn smithing_xp(item_value: u32) -> f32 {
    3.0 * (item_value as f32).powf(0.65) + 25.0
}

/// Records a recipe's result places in the world rather than putting in an inventory (CRFT-NG-001).
const PLACEABLE: &[&[u8; 4]] = &[b"STAT", b"SCOL", b"MSTT", b"FURN", b"ACTI", b"CONT", b"DOOR", b"TERM", b"FLOR", b"FLST", b"PKIN"];

/// Whether a recipe that makes this record type is not an item exchange: it places an object, or it makes an
/// object modification (`OMOD`), which the modify operation owns.
fn is_not_an_exchange_result(record_type: &[u8; 4]) -> bool {
    record_type == b"OMOD" || PLACEABLE.contains(&record_type)
}

/// The tracked stat a Fallout 4 item exchange raises, by the bench keyword its recipe names: the chemistry lab's
/// `WorkbenchChemlab` is `Chems Crafted`, the cooking stove's `WorkbenchCooking` is `Food Cooked`. The two benches
/// are the same bench type and a recipe's output does not tell them apart (14 of the 35 items the lab makes carry the
/// `Food Item` flag), so the keyword's name is the discriminator (corpus §6, #7761). Any other bench raises none.
fn item_stat(index: &EsmIndex, bench_keyword: u32) -> Option<&'static str> {
    if index.game != GameKind::Fallout4 {
        return None;
    }
    match index.keywords.get(&bench_keyword)?.editor_id.as_str() {
        "WorkbenchChemlab" => Some("Chems Crafted"),
        "WorkbenchCooking" => Some("Food Cooked"),
        _ => None,
    }
}

/// Whether recipes at this bench keyword take a quantity: Starfield's Industrial Workbench, whose quantity slider
/// Bethesda documents (help article 61003). The cooking and pharmaceutical stations share its bench type, so the
/// keyword's name is the discriminator.
fn is_batch_bench(index: &EsmIndex, bench_keyword: u32) -> bool {
    index.game == GameKind::Starfield
        && index.keywords.get(&bench_keyword).is_some_and(|keyword| keyword.editor_id == "WorkbenchIndustrialKeyword")
}

/// The experience a Fallout 4 chemistry or cooking craft awards: the cooking settings the master authors applied to
/// the summed value of the recipe's ingredients, `floor(min(fCookingExpBase + fCookingExpMult × value,
/// fCookingExpMax))` (corpus §6, #7761). A community table of the original's XP per craft fits it in 49 of 51 rows
/// (`scripts/crafting-census.py fo4-xp-fit`); the owner accepted it at community level on 2026-12-15. This is the amount
/// before Intelligence's factor, which the experience system applies when the grant drains. 0 when the master
/// authors no cooking setting.
fn item_experience(index: &EsmIndex, ingredients: &[(u32, u32)]) -> u32 {
    let (Some(base), Some(mult), Some(max)) = (
        index.game_setting_float("fCookingExpBase"),
        index.game_setting_float("fCookingExpMult"),
        index.game_setting_float("fCookingExpMax"),
    ) else {
        return 0;
    };
    // The census sums in double precision over the single-precision settings; so does this.
    let value: f64 = ingredients.iter().map(|&(form, count)| f64::from(count) * f64::from(ingredient_value(index, form))).sum();
    (f64::from(base) + f64::from(mult) * value).min(f64::from(max)).floor().max(0.0) as u32
}

/// An ingredient's own value: a component's (not its scrap item's, which is lower), otherwise the item's. 0 for a
/// form the index does not hold.
fn ingredient_value(index: &EsmIndex, form: u32) -> u32 {
    match index.component_records.get(&form) {
        Some(component) => component.value,
        None => index.items.get(&form).map_or(0, |item| item.common.value),
    }
}

/// Whether `form` is an object modification a recipe can install: any `OMOD` on Fallout 4, and on Starfield one
/// for a weapon or armor (its others are ship parts and creature changes). Fallout 76 is out of scope (CRFT-NG-003).
fn is_modification(index: &EsmIndex, form: u32) -> bool {
    match index.game {
        GameKind::Fallout4 => index.object_mods.contains_key(&form),
        GameKind::Starfield => index.object_mods.get(&form).is_some_and(|omod| matches!(&omod.form_type, b"WEAP" | b"ARMO")),
        _ => false,
    }
}

/// The junk a component shortfall can be met from: each Fallout 4 `MISC` that authors component rows, with what
/// breaking it down yields as loose items (each component's scrap item). An item with a component that has no
/// scrap item cannot be broken down whole, so it is left out (§6.1).
fn junk_table(index: &EsmIndex) -> sourcing::JunkTable {
    if index.game != GameKind::Fallout4 {
        return HashMap::new();
    }
    index
        .items
        .values()
        .filter(|item| matches!(item.kind, ItemKind::Junk) && !item.common.components.is_empty())
        .filter_map(|item| {
            let mut yields: std::collections::BTreeMap<u32, u32> = std::collections::BTreeMap::new();
            for &(component, count) in &item.common.components {
                let scrap = index.component_scrap_item(component).filter(|&scrap| scrap != 0)?;
                let total = yields.entry(scrap).or_insert(0);
                *total = total.checked_add(count)?;
            }
            Some((item.form_id, sourcing::Junk { value: item.common.value, yields: yields.into_iter().collect() }))
        })
        .collect()
}

/// The weapons and armor a modification can be installed on: those that author attach points (`APPR`).
fn moddable_items(index: &EsmIndex) -> HashMap<u32, Moddable> {
    index
        .items
        .values()
        .filter(|item| !item.common.attach_parent_slots.is_empty())
        .filter_map(|item| {
            let class = index.record_types.get(&item.form_id).copied().filter(|class| matches!(class, b"WEAP" | b"ARMO"))?;
            Some((item.form_id, Moddable { class, keywords: item.common.keywords.clone(), slots: item.common.attach_parent_slots.clone() }))
        })
        .collect()
}

/// The most the retail New Vegas quantity prompt offers: with materials for 150 crafts it stops at 100 (corpus §6,
/// retail trace #7760).
const NEW_VEGAS_BATCH_LIMIT: u32 = 100;

/// The recipe a New Vegas `RCPE` translates to, or `None` when it is in no menu or makes nothing.
fn recipe_from_rcpe(rcpe: &byroredux_plugin::esm::records::RcpeRecord) -> Option<Recipe> {
    // A zero category is a recipe that is in no menu.
    if rcpe.category == 0 {
        return None;
    }

    let &(output, output_count) = rcpe.outputs.first()?;
    let extra: Vec<(u32, u32)> = rcpe.outputs.iter().skip(1).copied().filter(|&(item, _)| item != 0).collect();

    if output == 0 {
        return None;
    }
    Some(Recipe {
        form_id: rcpe.form_id,
        output,
        output_count,
        extra_outputs: extra.iter().copied().filter(|&(item, _)| item != 0).collect(),
        ingredients: rcpe.ingredients.iter().copied().filter(|&(item, _)| item != 0).collect(),
        station: rcpe.category,
        conditions: rcpe.conditions.clone(),
        batch_limit: NEW_VEGAS_BATCH_LIMIT,
        research: None,
        // A skill of -1 (or a level of 0) asks for nothing.
        gate: u32::try_from(rcpe.skill).ok().filter(|_| rcpe.level > 0).map(|code| SkillGate { code, level: rcpe.level }),
        perks: Vec::new(),
        name: Some(rcpe.full_name.clone()).filter(|name| !name.is_empty()),
        stat: Some("Items Crafted"),
        experience: 0,
        unusable: (rcpe.sub_category == 0).then_some("the recipe has no sub-category, so it cannot be crafted"),
        runs_on_add: false,
        schematic: None,
    })
}

/// The recipe menus: the categories some recipe names as its category (an `RCCT`'s own `DATA` does not tell a
/// menu from a group, see `RcctRecord`).
fn menu_categories(index: &EsmIndex) -> std::collections::HashSet<u32> {
    index.recipe_records.values().map(|recipe| recipe.category).filter(|&category| category != 0).collect()
}

/// The activator bases whose script names a recipe category it opens (`player.ShowRecipeMenu WorkbenchRecipes`):
/// the script's object references that are recipe menus. A script that names none is no bench.
fn category_benches(index: &EsmIndex) -> HashMap<u32, u32> {
    let menus = menu_categories(index);
    index
        .activators
        .values()
        .filter(|activator| activator.script_form_id != 0)
        .filter_map(|activator| {
            let script = index.scripts.get(&activator.script_form_id)?;
            let category = script.refs.iter().find_map(|reference| match reference {
                byroredux_plugin::esm::records::ScriptRef::Object(form) if menus.contains(form) => Some(*form),
                _ => None,
            })?;
            Some((activator.form_id, category))
        })
        .collect()
}

/// The base categories' menu names: the record's `FULL`, else its editor id read as words.
fn category_names(index: &EsmIndex) -> HashMap<u32, String> {
    let menus = menu_categories(index);
    index
        .recipe_categories
        .values()
        .filter(|category| menus.contains(&category.form_id))
        .map(|category| {
            let name = if category.full_name.is_empty() { bench_display_name(&category.editor_id) } else { category.full_name.clone() };
            (category.form_id, name)
        })
        .collect()
}

impl Resource for CraftingBook {}

impl CraftingBook {
    pub(crate) fn from_index(index: &EsmIndex) -> Self {
        let mut recipes: Vec<Recipe> = index
            .recipes
            .values()
            // A recipe with no output or bench names nothing to make. Skyrim and Fallout 4 author their
            // components and yield in the fields `parse_cobj` reads, so no ingredient rows is a free recipe
            // (two vanilla Skyrim improvements; CRFT-DATA-010). Fallout 76 is out of scope (CRFT-NG-003).
            // A Fallout 4 modification recipe names no bench (`BNAM` is absent on all 1 481): the selected item
            // reaches it (design §8).
            .filter(|cobj| cobj.created_form != 0 && (cobj.workbench_form != 0 || is_modification(index, cobj.created_form)))
            .filter(|_| index.game != GameKind::Fallout76)
            // Starfield's ship-building and outpost recipes make no inventory item (CRFT-NG-001). Its modification
            // recipes all name a bench, so one that names none is not offered.
            .filter(|cobj| {
                index.game != GameKind::Starfield
                    || (cobj.workbench_form != 0 && (index.items.contains_key(&cobj.created_form) || is_modification(index, cobj.created_form)))
            })
            .filter(|cobj| !cobj.components.is_empty() || matches!(index.game, GameKind::Skyrim | GameKind::Fallout4))
            // A recipe whose result is placed in the world is not an item exchange (CRFT-NG-001), nor is one
            // that makes an object modification: that has its own selector, and is kept for it.
            .filter(|cobj| {
                is_modification(index, cobj.created_form)
                    || !index.record_types.get(&cobj.created_form).is_some_and(is_not_an_exchange_result)
            })
            .map(|cobj| {
                let stat = item_stat(index, cobj.workbench_form);
                Recipe {
                    form_id: cobj.form_id,
                    output: cobj.created_form,
                    output_count: cobj.created_count.max(1),
                    extra_outputs: Vec::new(),
                    ingredients: cobj.components.iter().map(|&(form, count)| (index.component_scrap_item(form).unwrap_or(form), count)).collect(),
                    station: cobj.workbench_form,
                    conditions: cobj.conditions.clone(),
                    gate: None,
                    perks: perk_gates(index, &cobj.required_perks),
                    batch_limit: if is_batch_bench(index, cobj.workbench_form) { u32::MAX } else { 1 },
                    research: None,
                    name: None,
                    stat,
                    experience: if stat.is_some() { item_experience(index, &cobj.components) } else { 0 },
                    unusable: None,
                    runs_on_add: true,
                    schematic: None,
                }
            })
            .collect();
        // New Vegas: every `RCPE` with a category and an output, whose category a bench script opens
        // (`ShowRecipeMenu`). A NULL category is in no menu (GECK *Recipe Entry*) and is left out.
        recipes.extend(index.recipe_records.values().filter_map(recipe_from_rcpe));
        // Fallout 3: each recognized branch of a schematic workbench's script (CRFT-DATA-007).
        let workbench_scripts = schematics::workbenches(index);
        recipes.extend(workbench_scripts.recognized().map(|(script, schematic)| schematics::recipe(script, schematic)));
        // Starfield: each research project that names a bench keyword.
        recipes.extend(
            index.research_projects.values().filter(|project| project.workbench_keyword != 0).map(|project| research::recipe(index, project)),
        );
        recipes.sort_by_key(|recipe| (recipe.form_id, recipe.branch()));
        let mut by_keyword: HashMap<u32, Vec<u32>> = HashMap::new();
        let mut modifications: HashMap<u32, Vec<u32>> = HashMap::new();
        for (at, recipe) in recipes.iter().enumerate() {
            match index.object_mods.get(&recipe.output).filter(|_| is_modification(index, recipe.output)) {
                Some(omod) => modifications.entry(omod.attach_point).or_default().push(at as u32),
                None => by_keyword.entry(recipe.station).or_default().push(at as u32),
            }
        }
        let crafted_at: std::collections::HashSet<u32> = recipes.iter().map(|recipe| recipe.station).collect();
        // A furniture whose workbench data opens no recipe menu is not a bench, whatever keywords it carries.
        let bench_keywords: HashMap<u32, Vec<u32>> = index
            .furniture_keywords()
            .filter(|(base, _)| index.workbenches.get(base).is_none_or(|&data| Workbench::from_data(data, index.game).is_some()))
            .map(|(base, keywords)| (base, keywords.clone()))
            .collect();
        let workbenches: HashMap<u32, Workbench> = index
            .workbenches
            .iter()
            .filter_map(|(&base, &data)| Some((base, Workbench::from_data(data, index.game)?)))
            .collect();
        let bench_bases = bench_keywords
            .iter()
            .filter(|(base, keywords)| {
                keywords.iter().any(|keyword| crafted_at.contains(keyword))
                    // A modification bench lists what the held items take, not what its keywords craft.
                    || workbenches.get(base).is_some_and(|bench| bench.modifies.is_some() && !modifications.is_empty())
            })
            .map(|(base, _)| *base)
            .collect();
        Self {
            recipes: Arc::new(recipes),
            by_keyword: Arc::new(by_keyword),
            source: source_digest(index),
            bench_categories: Arc::new(category_benches(index).into_iter().chain(workbench_scripts.benches).collect()),
            category_names: Arc::new(category_names(index)),
            bench_keywords: Arc::new(bench_keywords),
            bench_bases: Arc::new(bench_bases),
            workbenches: Arc::new(workbenches),
            enchanted_items: Arc::new(
                index.items.values().filter(|item| item.common.enchantment != 0).map(|item| item.form_id).collect(),
            ),
            skill_names: Arc::new(
                index.actor_values.values().filter(|value| !value.full_name.is_empty()).map(|value| (value.form_id, value.full_name.clone())).collect(),
            ),
            notes: Arc::new(
                index.items.values().filter(|item| matches!(item.kind, ItemKind::Note { .. })).map(|item| item.form_id).collect(),
            ),
            object_mods: Arc::new(if modifications.is_empty() { HashMap::new() } else { index.object_mods.clone() }),
            moddable: Arc::new(if modifications.is_empty() { HashMap::new() } else { moddable_items(index) }),
            modifications: Arc::new(modifications),
            junk: Arc::new(junk_table(index)),
        }
    }

    pub(crate) fn len(&self) -> usize {
        self.recipes.len()
    }

    /// Whether `recipe` makes an object modification, which is installed on a selected copy rather than made.
    fn is_modification(&self, recipe: &Recipe) -> bool {
        self.object_mods.contains_key(&recipe.output)
    }

    /// The selectors a station resolves to: its category, or the keywords its bench's base carries.
    fn selectors(&self, world: &World, station: Station) -> Vec<u32> {
        match station.category {
            Some(category) => vec![category],
            None => base_of(world, station.bench)
                .map(|base| {
                    let mut selectors = self.bench_keywords.get(&base).cloned().unwrap_or_default();
                    selectors.extend(self.bench_categories.get(&base));
                    selectors
                })
                .unwrap_or_default(),
        }
    }

    /// What `station` does: a category menu makes things; a furniture does what its workbench data says.
    fn workbench(&self, world: &World, station: Station) -> Workbench {
        if station.category.is_some() {
            return Workbench::PLAIN;
        }
        base_of(world, station.bench).and_then(|base| self.workbenches.get(&base).copied()).unwrap_or(Workbench::PLAIN)
    }

    /// Whether `category` is a recipe menu some recipe is listed under.
    pub(crate) fn is_category(&self, category: u32) -> bool {
        self.category_names.contains_key(&category)
    }

    /// Whether a base is a station: a furniture with a recipe keyword, or an activator that opens a category.
    pub(crate) fn is_station_base(&self, base: u32) -> bool {
        self.bench_bases.contains(&base) || self.bench_categories.contains_key(&base)
    }

    /// The authored recipe record with this form id. A script branch is no record: see [`Self::branch`].
    fn recipe(&self, form_id: u32) -> Option<&Recipe> {
        self.branch(form_id, 0)
    }

    /// The recipe `(form id, branch)` (the recipes are sorted by it).
    fn branch(&self, form_id: u32, branch: i32) -> Option<&Recipe> {
        self.recipes.binary_search_by_key(&(form_id, branch), |recipe| (recipe.form_id, recipe.branch())).ok().map(|at| &self.recipes[at])
    }

    /// Whether a furniture base carries a keyword some recipe is crafted at.
    pub(crate) fn is_bench_base(&self, base: u32) -> bool {
        self.bench_bases.contains(&base)
    }
}

/// A digest of everything [`CraftingBook::from_index`] reads, so an interior cell load over the same load order
/// finds the catalog it already has. Order-independent: the records sit in hash maps.
fn source_digest(index: &EsmIndex) -> u64 {
    use std::hash::{Hash, Hasher};
    fn one(parts: impl Hash) -> u64 {
        let mut hasher = std::collections::hash_map::DefaultHasher::new();
        parts.hash(&mut hasher);
        hasher.finish()
    }
    let mut total = 0u64;
    for cobj in index.recipes.values() {
        total = total.wrapping_add(one((
            cobj.form_id,
            cobj.created_form,
            cobj.created_count,
            cobj.workbench_form,
            &cobj.components,
            perk_gates(index, &cobj.required_perks).iter().map(|gate| (gate.perk, gate.rank, gate.name.clone())).collect::<Vec<_>>(),
            format!("{:?}", cobj.conditions),
        )));
    }
    for rcpe in index.recipe_records.values() {
        total = total.wrapping_add(one((
            rcpe.form_id,
            rcpe.category,
            rcpe.skill,
            rcpe.level,
            rcpe.sub_category,
            &rcpe.ingredients,
            &rcpe.outputs,
            &rcpe.full_name,
            format!("{:?}", rcpe.conditions),
        )));
    }
    for (base, category) in category_benches(index) {
        total = total.wrapping_add(one((base, category)));
    }
    for project in index.research_projects.values() {
        total = total.wrapping_add(one((format!("{project:?}"), perk_gates(index, &project.required_perks).iter().map(|gate| gate.name.clone()).collect::<Vec<_>>())));
    }
    for category in index.recipe_categories.values() {
        total = total.wrapping_add(one((category.form_id, &category.full_name, &category.editor_id)));
    }
    let workbench_scripts = schematics::workbenches(index);
    for &(base, script) in &workbench_scripts.benches {
        total = total.wrapping_add(one(("schematic bench", base, script)));
    }
    for (script, schematic) in workbench_scripts.recognized() {
        total = total.wrapping_add(one((script, format!("{schematic:?}"))));
    }
    for (base, keywords) in index.furniture_keywords() {
        total = total.wrapping_add(one((base, keywords)));
    }
    for (base, data) in &index.workbenches {
        total = total.wrapping_add(one((base, data)));
    }
    for (form, omod) in &index.object_mods {
        total = total.wrapping_add(one((form, format!("{omod:?}"))));
    }
    for item in index.items.values().filter(|item| !item.common.attach_parent_slots.is_empty()) {
        total = total.wrapping_add(one((item.form_id, &item.common.keywords, &item.common.attach_parent_slots)));
    }
    for (item, junk) in junk_table(index) {
        total = total.wrapping_add(one(("junk", item, junk.value, junk.yields)));
    }
    for value in index.actor_values.values() {
        total = total.wrapping_add(one((value.form_id, &value.full_name)));
    }
    for item in index.items.values() {
        let note = matches!(item.kind, ItemKind::Note { .. });
        if note || item.common.enchantment != 0 {
            total = total.wrapping_add(one((item.form_id, note, item.common.enchantment != 0)));
        }
    }
    total
}

/// Install the catalog for `index`, or keep the one already installed when it was built from the same records
/// (CRFT-UI-008). Either way every outstanding crafting ticket expires (CRFT-GATE-004). Returns the recipe count.
pub(crate) fn install_crafting(world: &mut World, index: &EsmIndex) -> usize {
    world.init_resource::<CraftingSession>();
    let source = source_digest(index);
    let reusable = world.try_resource::<CraftingBook>().filter(|book| book.source == source).map(|book| book.len());
    let count = match reusable {
        Some(count) => count,
        None => {
            let book = CraftingBook::from_index(index);
            let count = book.len();
            world.insert_resource(book);
            if let Some(mut session) = world.try_resource_mut::<CraftingSession>() {
                session.catalog_builds += 1;
            }
            count
        }
    };
    // The VM hands a recognized branch's item exchange to the transaction (CRFT-DATA-007).
    let takeover = world.try_resource::<CraftingBook>().map(|book| schematics::takeover(&book));
    if let Some(takeover) = takeover {
        world.insert_resource(takeover);
    }
    transaction::bump_generation(world);
    count
}

/// The base form of a placed reference (the bench's furniture record).
fn base_of(world: &World, entity: EntityId) -> Option<u32> {
    world
        .get::<byroredux_scripting::SceneAliasCandidate>(entity)
        .map(|identity| identity.base_form_id)
}

/// One recipe as the crafting page lists it.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct RecipeView {
    pub(crate) form_id: u32,
    /// See [`Recipe::branch`]: non-zero for a schematic, which only the workbench's own menu makes.
    pub(crate) branch: i32,
    pub(crate) name: String,
    pub(crate) output_count: u32,
    /// The most this station makes in one go; 1 where it takes no quantity.
    pub(crate) max_batch: u32,
    /// `(ingredient name, needed, held)`.
    pub(crate) ingredients: Vec<(String, u32, u32)>,
    pub(crate) craftable: bool,
    /// Why the recipe cannot be crafted now.
    pub(crate) blocked: Option<String>,
    /// What it yields, where the name and count do not already say it.
    pub(crate) results: Vec<String>,
}

fn counted(name: &str, count: u32) -> String {
    if count > 1 {
        format!("{name} \u{d7}{count}")
    } else {
        name.to_owned()
    }
}

/// `Improve Steel Sword: unimproved -> Fine`.
fn improvement_label(name: &str, plan: ImprovePlan) -> String {
    let from = match crate::smithing::quality_name(plan.from) {
        "" => "unimproved",
        from => from,
    };
    format!("Improve {name}: {from} -> {}", crate::smithing::quality_name(plan.to))
}

fn item_name(world: &World, form_id: u32) -> String {
    world
        .try_resource::<InventoryCatalog>()
        .and_then(|catalog| catalog.item_name(form_id).map(str::to_owned))
        .unwrap_or_else(|| format!("Item {form_id:08X}"))
}

/// A modification's name for a menu row or a line: its `FULL`, else its editor id.
fn modification_name(world: &World, omod: u32) -> String {
    world
        .try_resource::<CraftingBook>()
        .and_then(|book| {
            book.object_mods.get(&omod).map(|record| if record.full_name.is_empty() { record.editor_id.clone() } else { record.full_name.clone() })
        })
        .filter(|name| !name.is_empty())
        .unwrap_or_else(|| format!("Modification {omod:08X}"))
}

/// Whether the player's skill meets a recipe's requirement: `Err` names what is short. The skill code is an
/// ObScript actor-value code the loaded game resolves to an AVIF; a code that resolves to none cannot be read,
/// and the craft is blocked rather than let through.
fn perks_met(world: &World, player: EntityId, gates: &[PerkGate]) -> Result<(), String> {
    let owned = world.get::<byroredux_core::character::components::Perks>(player);
    match gates.iter().find(|gate| owned.as_ref().map_or(0, |perks| u32::from(perks.rank(gate.perk))) < gate.rank) {
        Some(gate) => Err(format!("requires {} rank {}", gate.name, gate.rank)),
        None => Ok(()),
    }
}

fn skill_met(world: &World, player: EntityId, gate: Option<SkillGate>, names: &HashMap<u32, String>) -> Result<(), String> {
    let Some(gate) = gate else { return Ok(()) };
    let form = byroredux_scripting::obscript_actor_values::actor_value_form(world, gate.code as f32)
        .ok_or_else(|| format!("skill {} cannot be read in this load order", gate.code))?;
    let have = world.get::<byroredux_core::ecs::components::ActorValues>(player).map_or(0.0, |values| values.current(form));
    if have >= gate.level as f32 {
        Ok(())
    } else {
        Err(match names.get(&form) {
            Some(name) => format!("you need {name} {} ({} now)", gate.level, have as i32),
            None => format!("you need skill {} of {} ({} now)", gate.code, gate.level, have as i32),
        })
    }
}

/// What a recipe's conditions say for the player (CRFT-GATE-002, CRFT-GATE-003).
#[derive(Debug, Clone, PartialEq)]
enum Offer {
    /// The player fails them: the recipe is not listed.
    Hidden,
    /// Eligibility cannot be established: listed and blocked, with the condition that cannot be read.
    Unknown(String),
    Open,
}

/// A condition the evaluator cannot read blocks the recipe unless a readable arm of its OR block already
/// satisfies it, or a readable block already refutes the list.
fn offer(world: &World, player: EntityId, conditions: &ConditionList) -> Offer {
    use byroredux_scripting::condition::{function_label, judge, ConditionContext, Verdict};
    match judge(conditions, world, &ConditionContext::for_subject(player)) {
        Verdict::Met => Offer::Open,
        Verdict::Refuted => Offer::Hidden,
        Verdict::Undecided(at) => {
            Offer::Unknown(format!("{} is not modeled, so this cannot be allowed", function_label(world, &conditions[at])))
        }
    }
}

/// What improving one held item would do.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct ImprovePlan {
    /// The inventory row holding the item.
    pub(crate) stack: usize,
    /// That row's own state. With the row it names the selected copy, so a confirmation refuses another one
    /// that moved into the row (CRFT-GATE-005).
    pub(crate) instance: Option<ItemInstanceId>,
    pub(crate) from: u8,
    pub(crate) to: u8,
}

/// The player's current Smithing level.
fn smithing_level(world: &World, player: EntityId) -> f32 {
    let Some(skill) = world.try_resource::<byroredux_scripting::ActorValueNames>().and_then(|names| names.resolve(SMITHING_SKILL)) else {
        return 0.0;
    };
    world.get::<byroredux_core::ecs::components::ActorValues>(player).map_or(0.0, |values| values.current(skill))
}

/// The improvement the player's best-suited held copy of `recipe`'s item could take, if any: the lowest-quality
/// copy that the Smithing level (and the material perk, when the player has it) can raise.
fn improve_plan(world: &World, player: EntityId, item: u32, enchanted: bool) -> Option<ImprovePlan> {
    let with_perk = byroredux_scripting::tempering::tempering_multiplier(world, player, item, enchanted) > 1.0;
    let target = crate::smithing::best_quality(smithing_level(world, player), with_perk);
    // Copy the matching rows out so the `Inventory` guard is gone before the pool is read (#6561).
    let held: Vec<(usize, byroredux_core::ecs::components::ItemStack)> = world
        .get::<Inventory>(player)?
        .items
        .iter()
        .copied()
        .enumerate()
        .filter(|(_, stack)| stack.base_form_id == item && stack.count > 0)
        .collect();
    held.into_iter()
        .map(|(stack, row)| (stack, row.instance, crate::smithing::stack_quality(world, &row)))
        .filter(|&(_, _, from)| from < target)
        .min_by_key(|&(_, _, from)| from)
        .map(|(stack, instance, from)| ImprovePlan { stack, instance, from, to: target })
}

/// The recipes the bench offers the player, in form-id order, with what the player holds of each
/// ingredient. A recipe whose conditions the player fails is not listed at all (the CK hides it).
pub(crate) fn recipes_at(world: &World, bench: EntityId) -> Vec<RecipeView> {
    recipes_in(world, Station::at(bench))
}

/// The recipes `station` offers the player. Visibility and craftability stay distinct (CRFT-GATE-002): the
/// conditions hide a recipe; its skill, level and materials only block it.
pub(crate) fn recipes_in(world: &World, station: Station) -> Vec<RecipeView> {
    let Some(player) = PlayerEntity::get(world) else {
        return Vec::new();
    };
    let Some(book) = world.try_resource::<CraftingBook>() else {
        return Vec::new();
    };
    let workbench = book.workbench(world, station);
    if workbench.modifies.is_some() {
        return modification_views(world, &book, player, station, workbench);
    }
    let keywords = book.selectors(world, station);
    if keywords.is_empty() {
        return Vec::new();
    }
    let improving = workbench.improves;
    let held = |item: u32| world.get::<Inventory>(player).map_or(0, |inventory| inventory.count_of(item));
    // The station query reads only the recipes at the keywords this bench carries (CRFT-UI-004), in form-id order.
    let mut candidates: Vec<u32> = keywords.iter().filter_map(|keyword| book.by_keyword.get(keyword)).flatten().copied().collect();
    candidates.sort_unstable();
    candidates.dedup();
    transaction::count_evaluations(world, candidates.len() as u64);
    candidates
        .into_iter()
        .map(|at| &book.recipes[at as usize])
        // An improving recipe is offered only for an item the player holds, and is gated with that item's
        // enchantment in context (`EPTemperingItemIsEnchanted`).
        .filter(|recipe| !improving || held(recipe.output) > 0)
        .filter(|recipe| recipe.research.is_some() == workbench.researches)
        // A schematic whose note the player does not hold is locked; a held tier sets what it makes.
        .filter_map(|recipe| research::current(world, recipe))
        .filter_map(|recipe| {
            let enchanted = book.enchanted_items.contains(&recipe.output);
            match byroredux_scripting::tempering::with_item_enchanted(world, enchanted, || offer(world, player, &recipe.conditions)) {
                Offer::Hidden => None,
                Offer::Unknown(reason) => Some((recipe, Some(reason))),
                Offer::Open => Some((recipe, None)),
            }
        })
        .map(|(recipe, unknown)| {
            let recipe = recipe.as_ref();
            let ingredients: Vec<(String, u32, u32)> = recipe
                .ingredients
                .iter()
                .map(|&(item, need)| (item_name(world, item), need, held(item)))
                .collect();
            let enchanted = book.enchanted_items.contains(&recipe.output);
            let notes: Vec<u32> = recipe.outputs().map(|(item, _)| item).filter(|item| book.notes.contains(item)).collect();
            // The transaction's own check, so the menu shows what a confirmation would answer.
            let lookups = transaction::Lookups { notes: &notes, skill_names: &book.skill_names, junk: &book.junk };
            let blocked = unknown.or_else(|| transaction::executable(world, player, recipe, improving, enchanted, &lookups).err());
            let (name, output_count, results) = if improving {
                let name = item_name(world, recipe.output);
                let label = match improve_plan(world, player, recipe.output, enchanted) {
                    Some(plan) => improvement_label(&name, plan),
                    None => format!("{name} (no better quality at your Smithing level)"),
                };
                (label, 1, Vec::new())
            } else {
                // A recipe with its own name, or several outputs, lists what it yields.
                let results = if recipe.name.is_some() || !recipe.extra_outputs.is_empty() {
                    recipe.outputs().map(|(item, count)| counted(&item_name(world, item), count)).collect()
                } else {
                    Vec::new()
                };
                (
                    recipe.name.clone().unwrap_or_else(|| item_name(world, recipe.output)),
                    if recipe.extra_outputs.is_empty() { recipe.output_count } else { 1 },
                    results,
                )
            };
            let max_batch = if blocked.is_none() { transaction::max_batch(world, player, recipe) } else { 1 };
            RecipeView { form_id: recipe.form_id, branch: recipe.branch(), name, output_count, max_batch, craftable: blocked.is_none(), ingredients, blocked, results }
        })
        .collect()
}

/// The modifications a weapons or armor bench offers for the copies the player holds (design §8): the recipes at
/// the attach points the held items of the bench's class have, each for the first copy that takes it. A recipe the
/// conditions hide for every copy is not listed; one the materials or an unreadable condition block is listed
/// blocked. The transaction's own planning decides, so the menu shows what a confirmation would answer.
fn modification_views(world: &World, book: &CraftingBook, player: EntityId, station: Station, workbench: Workbench) -> Vec<RecipeView> {
    let Some(class) = workbench.modifies else { return Vec::new() };
    // The attach points of the held copies of the bench's class, with what their installed modifications open.
    // The rows are copied out so the `Inventory` guard is gone before the pool is read (#6561).
    let rows: Vec<ItemStack> = world.get::<Inventory>(player).map(|inventory| inventory.items.clone()).unwrap_or_default();
    let slots: std::collections::BTreeSet<u32> = rows
        .iter()
        .filter(|row| row.count > 0)
        .filter_map(|row| book.moddable.get(&row.base_form_id).filter(|item| item.class == class).map(|item| (row, item)))
        .flat_map(|(row, item)| {
            let opened = modify::installed(world, row).into_iter().filter_map(|form| book.object_mods.get(&form)).flat_map(|omod| omod.attach_parent_slots.clone());
            item.slots.iter().copied().chain(opened).collect::<Vec<_>>()
        })
        .collect();
    let mut candidates: Vec<u32> = slots.iter().filter_map(|slot| book.modifications.get(slot)).flatten().copied().collect();
    candidates.sort_unstable();
    candidates.dedup();
    // A recipe that names a bench keyword (Starfield's do, Fallout 4's do not) is offered only there.
    let keywords = book.selectors(world, station);
    candidates.retain(|&at| {
        let named = book.recipes[at as usize].station;
        named == 0 || keywords.contains(&named)
    });
    transaction::count_evaluations(world, candidates.len() as u64);
    let held = |item: u32| world.get::<Inventory>(player).map_or(0, |inventory| inventory.count_of(item));
    candidates
        .into_iter()
        .map(|at| &book.recipes[at as usize])
        .filter_map(|recipe| {
            // The first copy that takes it is the default target; no copy that does, or none the conditions let
            // the player see, is no row.
            let copy = transaction::copies_for(world, book, player, recipe, workbench, None).ok()?;
            let blocked = transaction::plan_modification(world, player, recipe, station, workbench, copy.clone(), &book.junk).err();
            let base = world.get::<Inventory>(player).and_then(|inventory| inventory.items.get(copy.0.plan.stack).map(|row| row.base_form_id))?;
            let ingredients = recipe.ingredients.iter().map(|&(item, need)| (item_name(world, item), need, held(item))).collect();
            Some(RecipeView {
                form_id: recipe.form_id,
                branch: 0,
                name: format!("{} on {}", modification_name(world, recipe.output), item_name(world, base)),
                output_count: 1,
                max_batch: 1,
                craftable: blocked.is_none(),
                ingredients,
                blocked,
                results: Vec::new(),
            })
        })
        .collect()
}

/// A recipe's skill requirement as a menu words it (`Survival 25`); `None` when it has none.
pub(crate) fn skill_requirement(world: &World, recipe: u32) -> Option<String> {
    // The book is released before the actor-value lookup takes its own locks.
    let (gate, names) = {
        let book = world.try_resource::<CraftingBook>()?;
        (book.recipe(recipe)?.gate?, std::sync::Arc::clone(&book.skill_names))
    };
    let name = byroredux_scripting::obscript_actor_values::actor_value_form(world, gate.code as f32).and_then(|form| names.get(&form));
    Some(match name {
        Some(name) => format!("{name} {}", gate.level),
        None => format!("skill {} {}", gate.code, gate.level),
    })
}

/// The station whose page is open, if any. `NOT_SAVED_BY_DESIGN`: a menu session.
#[derive(Debug, Default, Clone, Copy)]
pub(crate) struct ActiveCrafting(pub(crate) Option<Station>);

impl Resource for ActiveCrafting {}

/// A station the player activated, waiting for the app to open its page. `NOT_SAVED_BY_DESIGN`.
#[derive(Debug, Default, Clone, Copy)]
pub(crate) struct CraftingRequest(pub(crate) Option<Station>);

impl Resource for CraftingRequest {}

/// Ask for the crafting page at `bench` (the activation of a bench).
pub(crate) fn request_crafting(world: &World, bench: EntityId) {
    if let Some(mut request) = world.try_resource_mut::<CraftingRequest>() {
        request.0 = Some(Station::at(bench));
    }
}

/// A bench script's `ShowRecipeMenu <category>`: ask for the page at the placed reference `source` (the script's
/// owner) with `category`. Refused when no loaded reference has that FormID or the category is not a recipe menu.
pub(crate) fn request_category(world: &World, category: u32, source: u32) -> Result<(), String> {
    if !world.try_resource::<CraftingBook>().is_some_and(|book| book.is_category(category)) {
        return Err("not a recipe category in this load order".to_owned());
    }
    let bench = world
        .query::<byroredux_scripting::SceneAliasCandidate>()
        .and_then(|all| all.iter().find(|(_, identity)| source != 0 && identity.reference_form_id == source).map(|(entity, _)| entity))
        .ok_or("no loaded reference runs that script")?;
    if let Some(mut request) = world.try_resource_mut::<CraftingRequest>() {
        request.0 = Some(Station::in_category(bench, category));
    }
    Ok(())
}

pub(crate) fn take_crafting_request(world: &World) -> Option<Station> {
    world.try_resource_mut::<CraftingRequest>()?.0.take()
}

/// Open a session at `bench`; refused when it offers nothing.
pub(crate) fn begin_crafting(world: &World, station: Station) -> Result<(), String> {
    if recipes_in(world, station).is_empty() {
        return Err("this bench offers no recipes".to_owned());
    }
    let mut active = world.try_resource_mut::<ActiveCrafting>().ok_or("no crafting session slot")?;
    active.0 = Some(station);
    drop(active);
    transaction::bump_generation(world);
    Ok(())
}

/// Close the page. Every outstanding ticket expires with it (CRFT-GATE-004); a save load comes through here too
/// (the load drain, #6574), so a session, preview or pending request never survives a restore (CRFT-SAVE-003).
pub(crate) fn end_crafting(world: &World) {
    if let Some(mut active) = world.try_resource_mut::<ActiveCrafting>() {
        active.0 = None;
    }
    transaction::bump_generation(world);
}

/// The page's snapshot while a session is open.
pub(crate) fn snapshot(world: &World) -> Option<byroredux_native_ui::CraftingSnapshot> {
    let station = world.try_resource::<ActiveCrafting>()?.0?;
    // Rebuilt only when what its recipes read has changed: an idle frame evaluates nothing (CRFT-UI-005).
    let (mut snapshot, rebuilt) =
        transaction::cached_snapshot(world, station, || (build_snapshot(world, station), referenced_by(world, station)));
    if rebuilt {
        transaction::refresh_preview(world);
    }
    snapshot.preview = transaction::shown_preview(world);
    Some(snapshot)
}

/// Why the open page's station can no longer be used: the page closes and gameplay input returns (CRFT-UI-003).
pub(crate) fn lost_station(world: &World) -> Option<String> {
    let station = world.try_resource::<ActiveCrafting>()?.0?;
    transaction::station_lost(world, station)
}

/// What the station's recipe conditions name, for the snapshot's invalidation (CRFT-UI-006).
fn referenced_by(world: &World, station: Station) -> transaction::Referenced {
    let mut referenced = transaction::Referenced::default();
    if let Some(book) = world.try_resource::<CraftingBook>() {
        for selector in book.selectors(world, station) {
            for &at in book.by_keyword.get(&selector).into_iter().flatten() {
                referenced.add(&book.recipes[at as usize].conditions);
            }
        }
    }
    referenced
}

/// The page's snapshot for `bench`, built from scratch: the station query and the snapshot, nothing cached.
fn build_snapshot(world: &World, station: Station) -> byroredux_native_ui::CraftingSnapshot {
    // A category menu is named for its category; a keyword bench for its furniture.
    let bench_name = station
        .category
        .and_then(|category| world.try_resource::<CraftingBook>().and_then(|book| book.category_names.get(&category).cloned()))
        .or_else(|| {
            base_of(world, station.bench)
                .and_then(|base| {
                    world
                        .try_resource::<crate::cell_loader::LoadedCellIndex>()
                        .and_then(|index| index.cells.statics.get(&base).map(|object| object.editor_id.clone()))
                })
                .map(|name| bench_display_name(&name))
        })
        .filter(|name| !name.is_empty())
        .unwrap_or_else(|| "Workbench".to_owned());
    let recipes = recipes_in(world, station)
        .into_iter()
        // A schematic is made through the workbench's own menu, which also pays what it earns.
        .filter(|recipe| recipe.branch == 0)
        .map(|recipe| byroredux_native_ui::CraftingRecipeView {
            form_id: recipe.form_id,
            name: recipe.name,
            count: recipe.output_count,
            ingredients: recipe.ingredients,
            craftable: recipe.craftable,
            blocked: recipe.blocked,
            results: recipe.results,
            max_quantity: recipe.max_batch,
        })
        .collect();
    byroredux_native_ui::CraftingSnapshot { bench_name, recipes, preview: None }
}

/// Wall times of one case, in microseconds, from the sorted samples.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Timing {
    pub(crate) p50_us: f64,
    pub(crate) p95_us: f64,
    pub(crate) max_us: f64,
}

impl Timing {
    fn of(mut micros: Vec<f64>) -> Option<Self> {
        micros.sort_by(f64::total_cmp);
        let at = |fraction: f64| micros.get(((micros.len().checked_sub(1)? as f64) * fraction).round() as usize).copied();
        Some(Self { p50_us: at(0.5)?, p95_us: at(0.95)?, max_us: at(1.0)? })
    }
}

/// What `craft bench` reports: the menu's CPU time and the work behind it (PRD §8; corpus §11).
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Measurement {
    pub(crate) recipes: usize,
    pub(crate) samples: usize,
    /// The first query of a session.
    pub(crate) cold: Timing,
    /// The first query after one ingredient count changed.
    pub(crate) change: Timing,
    /// A query with nothing changed.
    pub(crate) idle: Timing,
    /// Recipe eligibility evaluations one cold query makes.
    pub(crate) evaluations_per_query: u64,
    /// Evaluations over all the idle queries together.
    pub(crate) idle_evaluations: u64,
    pub(crate) catalog_builds: u64,
    pub(crate) catalog_recipes: usize,
}

/// Time the page's query (the station query and the snapshot build, through the cache) at `station`, `samples`
/// times in each of the three cases, after a warm-up. The change case gives the player one more of a listed
/// ingredient and puts the inventory back as it was. Outstanding tickets expire. `None` without a player, a session or a listed
/// recipe that takes an ingredient.
pub(crate) fn measure(world: &World, station: Station, samples: usize) -> Option<Measurement> {
    let samples = samples.clamp(1, 20_000);
    let player = PlayerEntity::get(world)?;
    let evaluations = || world.try_resource::<CraftingSession>().map(|session| session.evaluations.load(std::sync::atomic::Ordering::Relaxed));
    let query = || transaction::cached_snapshot(world, station, || (build_snapshot(world, station), referenced_by(world, station)));
    let timed = || {
        let start = std::time::Instant::now();
        std::hint::black_box(query());
        start.elapsed().as_secs_f64() * 1e6
    };
    let cold = || {
        transaction::bump_generation(world);
        timed()
    };

    let before = evaluations()?;
    transaction::bump_generation(world);
    let listed = query().0.recipes;
    let evaluations_per_query = evaluations()? - before;
    for _ in 0..samples.min(100) {
        cold();
    }
    let cold = Timing::of((0..samples).map(|_| cold()).collect())?;

    // The book is read and released before the inventory is touched or the session taken: the recipe query holds
    // the book while it counts evaluations on the session, so holding the session first closes a lock-order cycle.
    let (ingredient, catalog_recipes) = {
        let book = world.try_resource::<CraftingBook>()?;
        let ingredient = listed.iter().find_map(|view| {
            book.recipes.iter().find(|recipe| recipe.form_id == view.form_id)?.ingredients.first().map(|&(item, _)| item)
        });
        (ingredient?, book.len())
    };
    query();
    let mut changed = Vec::with_capacity(samples);
    let held = world.get::<Inventory>(player)?.clone();
    for _ in 0..samples {
        crate::inventory::add_item_unannounced(world, player, ingredient, 1)?;
        changed.push(timed());
        *world.query_mut::<Inventory>()?.get_mut(player)? = held.clone();
        query();
    }
    let change = Timing::of(changed)?;

    let before_idle = evaluations()?;
    let idle = Timing::of((0..samples).map(|_| timed()).collect())?;
    let idle_evaluations = evaluations()? - before_idle;
    transaction::bump_generation(world);

    let catalog_builds = world.try_resource::<CraftingSession>()?.catalog_builds;
    Some(Measurement {
        recipes: listed.len(),
        samples,
        cold,
        change,
        idle,
        evaluations_per_query,
        idle_evaluations,
        catalog_builds,
        catalog_recipes,
    })
}

/// A bench's editor id as a heading: `CraftingTanningRackMarker` -> `Tanning Rack` (the `Crafting`
/// prefix and `Marker` suffix are authoring words; camel-case words are split).
fn bench_display_name(editor_id: &str) -> String {
    let trimmed = editor_id.strip_prefix("Crafting").unwrap_or(editor_id);
    let trimmed = trimmed.strip_suffix("Marker").unwrap_or(trimmed);
    let mut out = String::new();
    for (i, ch) in trimmed.chars().enumerate() {
        if i > 0 && ch.is_ascii_uppercase() {
            out.push(' ');
        }
        out.push(ch);
    }
    out
}

/// Apply the page's action at the open bench: a recipe's preview, then its confirmation (CRFT-TXN-001).
pub(crate) fn apply_action(world: &World, action: byroredux_native_ui::CraftingAction) -> Result<String, String> {
    use byroredux_native_ui::CraftingAction;
    let station = world
        .try_resource::<ActiveCrafting>()
        .and_then(|active| active.0)
        .ok_or("no bench is open")?;
    match action {
        CraftingAction::Preview { recipe, quantity } => transaction::open_preview(world, recipe, station, quantity),
        CraftingAction::Confirm { token } => transaction::confirm_shown(world, token),
        CraftingAction::Cancel => {
            transaction::cancel_preview(world);
            Ok(String::new())
        }
    }
}

/// A placed bench in the loaded cells: a reference whose base carries a crafting keyword.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct LoadedBench {
    pub(crate) entity: EntityId,
    pub(crate) base: u32,
    pub(crate) reference: u32,
    pub(crate) at: byroredux_core::math::Vec3,
    /// A disabled bench keeps a content-less placement root and is never used (#6539).
    pub(crate) enabled: bool,
}

/// Every bench in the loaded cells, disabled ones included (`craft benches` reports both).
pub(crate) fn loaded_benches(world: &World) -> Vec<LoadedBench> {
    let Some(book) = world.try_resource::<CraftingBook>() else {
        return Vec::new();
    };
    let found: Vec<(EntityId, u32, u32)> = world
        .query::<byroredux_scripting::SceneAliasCandidate>()
        .map(|all| all.iter().filter(|(_, identity)| book.is_station_base(identity.base_form_id)).map(|(entity, identity)| (entity, identity.base_form_id, identity.reference_form_id)).collect())
        .unwrap_or_default();
    drop(book);
    found
        .into_iter()
        .filter_map(|(entity, base, reference)| {
            let at = world.get::<byroredux_core::ecs::components::GlobalTransform>(entity)?.translation;
            let enabled = byroredux_scripting::SceneAliasCandidate::placement_enabled(world, reference);
            Some(LoadedBench { entity, base, reference, at, enabled })
        })
        .collect()
}

/// The enabled bench nearest the player.
pub(crate) fn nearest_bench(world: &World) -> Option<EntityId> {
    let player = PlayerEntity::get(world)?;
    let here = world.get::<byroredux_core::ecs::components::GlobalTransform>(player)?.translation;
    loaded_benches(world)
        .into_iter()
        .filter(|bench| bench.enabled)
        .min_by(|a, b| (a.at - here).length().total_cmp(&(b.at - here).length()))
        .map(|bench| bench.entity)
}

#[cfg(test)]
mod tests {
    use super::*;
    use byroredux_core::ecs::components::ItemStack;
    use byroredux_plugin::esm::records::{CobjRecord, ComponentRecord};

    const FORGE_KW: u32 = 0x88105;
    const COOK_KW: u32 = 0xA5CB3;
    const FORGE: u32 = 0x1000;
    const COOKPOT: u32 = 0x1001;
    const IRON_INGOT: u32 = 0x5ACE4;
    const LEATHER: u32 = 0x800E4;
    const IRON_DAGGER: u32 = 0x12EB7;
    const RECIPE: u32 = 0x2000;

    const SKILL_SMITHING: i8 = 10;
    const SKILL_NONE: i8 = -1;

    /// A furniture base carrying `keyword`, with the workbench data a Skyrim `WBDT` authors.
    fn furniture(index: &mut EsmIndex, base: u32, keyword: u32, bench_type: u8, uses_skill: i8) {
        index.placed_object_keywords.insert(base, vec![keyword]);
        index.record_types.insert(base, *b"FURN");
        index.workbenches.insert(base, WorkbenchData { bench_type, uses_skill });
    }

    /// Phase 1 transaction acceptance across titles.
    mod acceptance;
    /// The Fallout 4 cost and surplus ledger.
    mod ledger;
    /// Fallout 4 modification: the selected copy, swaps, splits and gates.
    mod modification;
    /// Mod-wins fixtures built from real plugin files.
    mod plugin_fixtures;
    /// Fallout 3's scripted schematic workbench (CRFT-DATA-007).
    mod schematics;
    /// The Vanilla Skyrim row over the installed masters.
    mod vanilla;

    /// A world holding `index`'s catalog and an empty-handed player.
    fn crafting_world(index: &EsmIndex) -> (World, EntityId) {
        let mut world = World::new();
        install_crafting_stores(&mut world, index);
        let player = world.spawn();
        world.insert(player, Inventory::new());
        world.insert_resource(PlayerEntity(Some(player)));
        (world, player)
    }

    /// The scripting stores and `index`'s catalog, as a content load leaves them.
    fn install_crafting_stores(world: &mut World, index: &EsmIndex) {
        byroredux_scripting::register(world);
        world.register::<Inventory>();
        world.register::<byroredux_scripting::SceneAliasCandidate>();
        crate::crafting::install_crafting(world, index);
        world.insert_resource(crate::notifications::PlayerNotifications::default());
    }

    /// A placed reference of `base`.
    fn place(world: &mut World, base: u32) -> EntityId {
        let bench = world.spawn();
        world.insert(
            bench,
            byroredux_scripting::SceneAliasCandidate {
                reference_form_id: 0x9000 + base,
                base_form_id: base,
                linked_refs: Vec::new(),
                location_ref_types: Vec::new(),
            },
        );
        bench
    }

    fn world_with_bench() -> (World, EntityId, EntityId, EntityId) {
        let mut index = EsmIndex::default();
        index.recipes.insert(
            RECIPE,
            CobjRecord {
                form_id: RECIPE,
                created_form: IRON_DAGGER,
                workbench_form: FORGE_KW,
                components: vec![(IRON_INGOT, 1), (LEATHER, 1)],
                created_count: 1,
                ..Default::default()
            },
        );
        furniture(&mut index, FORGE, FORGE_KW, WorkbenchData::CREATE_OBJECT, SKILL_SMITHING);
        furniture(&mut index, COOKPOT, COOK_KW, WorkbenchData::CREATE_OBJECT, SKILL_NONE);
        let (mut world, player) = crafting_world(&index);
        let forge = place(&mut world, FORGE);
        let cookpot = place(&mut world, COOKPOT);
        (world, player, forge, cookpot)
    }

    fn give(world: &mut World, player: EntityId, item: u32, count: u32) {
        world.get_mut::<Inventory>(player).unwrap().push(ItemStack::new(item, count));
    }

    /// A disabled bench keeps a content-less placement root; the console lookups skip it (#6539).
    #[test]
    fn a_disabled_bench_is_not_found() {
        use byroredux_core::ecs::components::GlobalTransform;
        let (mut world, player, forge, _cookpot) = world_with_bench();
        // A second forge farther off (the cookpot has no recipe, so it is no bench).
        let far_forge = world.spawn();
        world.insert(far_forge, byroredux_scripting::SceneAliasCandidate { reference_form_id: 0x9500, base_form_id: FORGE, ..Default::default() });
        world.register::<GlobalTransform>();
        world.insert(player, GlobalTransform::default());
        world.insert(forge, GlobalTransform { translation: byroredux_core::math::Vec3::X, ..Default::default() });
        world.insert(far_forge, GlobalTransform { translation: byroredux_core::math::Vec3::X * 50.0, ..Default::default() });
        assert_eq!(nearest_bench(&world), Some(forge));
        let mut authored = byroredux_scripting::AuthoredDisabledReferences::default();
        authored.initially_disabled.insert(0x9000 + FORGE);
        world.insert_resource(authored);
        assert_eq!(nearest_bench(&world), Some(far_forge), "the disabled forge is passed over");
        let enabled: Vec<EntityId> = loaded_benches(&world).into_iter().filter(|bench| bench.enabled).map(|bench| bench.entity).collect();
        assert_eq!(enabled, vec![far_forge]);
        assert_eq!(loaded_benches(&world).len(), 2, "`craft benches` still lists the disabled one");
    }

    #[test]
    fn bench_editor_ids_read_as_headings() {
        assert_eq!(bench_display_name("CraftingTanningRackMarker"), "Tanning Rack");
        assert_eq!(bench_display_name("CraftingSmithingForge"), "Smithing Forge");
        assert_eq!(bench_display_name("Skyforge"), "Skyforge");
    }

    use byroredux_native_ui::CraftingAction;

    /// The page open at the forge, with one dagger's materials plus `spare` extra ingots.
    fn open_page(spare: u32) -> (World, EntityId, EntityId) {
        let (mut world, player, forge, _cookpot) = world_with_bench();
        world.insert_resource(ActiveCrafting::default());
        give(&mut world, player, IRON_INGOT, 1 + spare);
        give(&mut world, player, LEATHER, 1 + spare);
        begin_crafting(&world, Station::at(forge)).unwrap();
        (world, player, forge)
    }

    fn token(world: &World) -> u64 {
        snapshot(world).unwrap().preview.expect("a preview is shown").token
    }

    fn daggers(world: &World, player: EntityId) -> u32 {
        world.get::<Inventory>(player).unwrap().count_of(IRON_DAGGER)
    }

    /// The page previews at the open bench and crafts only on that preview's confirmation (CRFT-TXN-001,
    /// CRFT-TXN-003); cancelling spends the preview; with no bench open every action is refused.
    #[test]
    fn the_page_previews_then_crafts_on_confirmation_only() {
        let (mut closed, _, _, _) = world_with_bench();
        closed.insert_resource(ActiveCrafting::default());
        assert!(apply_action(&closed, CraftingAction::Preview { recipe: RECIPE, quantity: 1 }).is_err(), "no bench open");

        let (world, player, _forge) = open_page(1);
        apply_action(&world, CraftingAction::Preview { recipe: RECIPE, quantity: 1 }).unwrap();
        let preview = snapshot(&world).unwrap().preview.unwrap();
        assert_eq!(preview.consume.iter().map(|(_, need, have)| (*need, *have)).collect::<Vec<_>>(), vec![(1, 2), (1, 2)]);
        assert_eq!(preview.receive.len(), 1);
        assert_eq!(daggers(&world, player), 0, "a preview spends nothing");

        apply_action(&world, CraftingAction::Cancel).unwrap();
        assert!(snapshot(&world).unwrap().preview.is_none());
        assert!(apply_action(&world, CraftingAction::Confirm { token: preview.token }).is_err(), "cancelled");

        apply_action(&world, CraftingAction::Preview { recipe: RECIPE, quantity: 1 }).unwrap();
        let fresh = token(&world);
        assert!(apply_action(&world, CraftingAction::Confirm { token: preview.token }).is_err(), "a stale click");
        apply_action(&world, CraftingAction::Confirm { token: fresh }).unwrap();
        assert_eq!(daggers(&world, player), 1);
        assert!(apply_action(&world, CraftingAction::Confirm { token: fresh }).is_err(), "no second submission");
        assert_eq!(daggers(&world, player), 1);
        assert!(snapshot(&world).unwrap().preview.is_none());
        end_crafting(&world);
        assert!(snapshot(&world).is_none());
    }

    /// A change the preview depends on is drawn at once: counts that leave the effect as it was are redrawn, and
    /// a recipe that can no longer run loses its preview and says why in the list (CRFT-UI-001, CRFT-UI-006).
    #[test]
    fn an_inventory_change_redraws_or_withdraws_the_preview() {
        let (mut world, player, _forge) = open_page(0);
        apply_action(&world, CraftingAction::Preview { recipe: RECIPE, quantity: 1 }).unwrap();
        let first = token(&world);
        give(&mut world, player, IRON_INGOT, 1);
        let redrawn = snapshot(&world).unwrap().preview.unwrap();
        assert_eq!(redrawn.token, first);
        assert_eq!(redrawn.consume.iter().map(|(_, need, have)| (*need, *have)).collect::<Vec<_>>(), vec![(1, 2), (1, 1)]);

        world.get_mut::<Inventory>(player).unwrap().items.clear();
        let page = snapshot(&world).unwrap();
        assert!(page.preview.is_none());
        assert!(page.recipes[0].blocked.as_deref().is_some_and(|reason| reason.starts_with("not enough")));
        assert!(apply_action(&world, CraftingAction::Confirm { token: first }).is_err());
    }

    /// The reason the list shows is the one the transaction refuses with (CRFT-UI-001, CRFT-UI-007).
    #[test]
    fn the_listed_blocking_reason_is_the_transactions_refusal() {
        let (mut world, player, forge, _cookpot) = world_with_bench();
        give(&mut world, player, IRON_INGOT, 1);
        let listed = &recipes_at(&world, forge)[0];
        assert!(!listed.craftable);
        assert_eq!(listed.blocked.as_deref(), Some(craft(&world, RECIPE, forge).unwrap_err().as_str()));
    }

    /// A disabled bench is lost: the open page has a reason to close (CRFT-UI-003), and the next snapshot is
    /// rebuilt and shows no preview (CRFT-UI-006).
    #[test]
    fn a_lost_station_is_reported_and_drops_the_preview() {
        let (mut world, _player, _forge) = open_page(0);
        apply_action(&world, CraftingAction::Preview { recipe: RECIPE, quantity: 1 }).unwrap();
        let shown = token(&world);
        assert_eq!(lost_station(&world), None);
        let mut authored = byroredux_scripting::AuthoredDisabledReferences::default();
        authored.initially_disabled.insert(0x9000 + FORGE);
        world.insert_resource(authored);
        assert_eq!(lost_station(&world).as_deref(), Some("the bench is disabled"));
        assert!(snapshot(&world).unwrap().preview.is_none());
        assert!(apply_action(&world, CraftingAction::Confirm { token: shown }).is_err());
    }

    /// Only a bench that carries the recipe's keyword offers it, a recipe shows what is held, and a
    /// craft consumes exactly the ingredients, yields the item and raises `CRFT` with the bench in R1.
    #[test]
    fn crafting_consumes_ingredients_yields_the_item_and_raises_craft_item() {
        let (mut world, player, forge, cookpot) = world_with_bench();
        assert!(world.resource::<CraftingBook>().is_bench_base(FORGE));
        assert_eq!(recipes_at(&world, forge).len(), 1);
        assert!(recipes_at(&world, cookpot).is_empty(), "the cookpot does not make daggers");

        give(&mut world, player, IRON_INGOT, 3);
        let listed = &recipes_at(&world, forge)[0];
        assert!(!listed.craftable, "no leather yet");
        assert_eq!(listed.ingredients.iter().map(|(_, need, have)| (*need, *have)).collect::<Vec<_>>(), vec![(1, 3), (1, 0)]);
        assert!(craft(&world, RECIPE, forge).unwrap_err().contains("not enough"));
        assert_eq!(world.get::<Inventory>(player).unwrap().count_of(IRON_INGOT), 3, "a refusal takes nothing");

        give(&mut world, player, LEATHER, 1);
        assert!(craft(&world, RECIPE, cookpot).is_err(), "wrong bench");
        assert!(craft(&world, RECIPE, forge).is_ok());
        let inventory = world.get::<Inventory>(player).unwrap();
        assert_eq!((inventory.count_of(IRON_INGOT), inventory.count_of(LEATHER), inventory.count_of(IRON_DAGGER)), (2, 0, 1));
        drop(inventory);
        let event = world
            .query::<byroredux_scripting::story_manager::StoryEvent>()
            .and_then(|events| events.iter().map(|(_, e)| *e).find(|e| e.mnemonic == *b"CRFT"))
            .expect("CRFT raised");
        assert_eq!(event.slots().reference_1, Some(forge));
    }

    /// UESP *Skyrim:Smithing* works two examples: an iron dagger (value 10) gives 38.4 XP and iron armor
    /// (value 125) gives 94.2; every item carries the flat 25.
    #[test]
    fn smithing_xp_follows_the_uesp_formula() {
        assert!((smithing_xp(10) - 38.4).abs() < 0.05, "the page's iron dagger example");
        assert!((smithing_xp(125) - 94.2).abs() < 0.05, "the page's iron armor example");
        assert!((smithing_xp(0) - 25.0).abs() < f32::EPSILON);
    }

    /// A forge craft queues Smithing XP for the item's value; a craft at any other bench queues none.
    #[test]
    fn a_forge_craft_banks_smithing_xp_and_other_benches_do_not() {
        let (mut world, player, forge, _cookpot) = world_with_bench();
        world.insert_resource(crate::inventory::InventoryCatalog::with_pickup_bases(&[IRON_DAGGER]));
        world.insert_resource(byroredux_scripting::PendingSkillAdvances::default());
        give(&mut world, player, IRON_INGOT, 1);
        give(&mut world, player, LEATHER, 1);
        craft(&world, RECIPE, forge).unwrap();
        let queued = world.resource::<byroredux_scripting::PendingSkillAdvances>().0.clone();
        assert_eq!(queued.len(), 1);
        assert_eq!(queued[0].0, "Smithing");
        assert!((queued[0].1 - smithing_xp(1)).abs() < 1e-4, "the catalog's value for the dagger is 1");
    }

    /// The station's workbench data, not its keyword, names the credited skill: the forge keyword on a bench
    /// that uses no skill, or one whose XP amount is unsourced (Enchanting), credits nothing; a Bench Type that
    /// opens no recipe menu is no bench (CRFT-DATA-009).
    #[test]
    fn the_workbench_data_decides_the_credit_and_whether_it_is_a_bench() {
        let with_data = |bench_type: u8, uses_skill: i8| {
            let (mut world, player, forge, _) = world_with_bench();
            let mut index = EsmIndex::default();
            index.recipes.insert(RECIPE, CobjRecord { form_id: RECIPE, created_form: IRON_DAGGER, workbench_form: FORGE_KW, components: vec![(IRON_INGOT, 1)], created_count: 1, ..Default::default() });
            furniture(&mut index, FORGE, FORGE_KW, bench_type, uses_skill);
            install_crafting(&mut world, &index);
            world.insert_resource(byroredux_scripting::PendingSkillAdvances::default());
            give(&mut world, player, IRON_INGOT, 1);
            (world, forge)
        };
        for uses_skill in [SKILL_NONE, 23] {
            let (world, forge) = with_data(WorkbenchData::CREATE_OBJECT, uses_skill);
            craft(&world, RECIPE, forge).unwrap();
            assert!(world.resource::<byroredux_scripting::PendingSkillAdvances>().0.is_empty(), "skill {uses_skill}");
        }
        // No bench at all, and the enchanting menu.
        for bench_type in [WorkbenchData::NO_BENCH, 3] {
            let (world, forge) = with_data(bench_type, SKILL_SMITHING);
            assert!(!world.resource::<CraftingBook>().is_bench_base(FORGE), "bench type {bench_type}");
            assert!(recipes_at(&world, forge).is_empty());
            assert!(craft(&world, RECIPE, forge).is_err());
        }
    }

    /// Fallout 4's Bench Type decides the menu and names no skill: the create-object and alchemy (chemistry and
    /// cooking) stations list item recipes; the weapon, armor, power-armor and robot stations and a plain
    /// furniture list none (CRFT-DATA-009). A workshop placement recipe at the same keyword is never bench output
    /// (CRFT-NG-001).
    #[test]
    fn a_fallout_4_bench_type_decides_what_it_lists() {
        let item_bench = |bench_type: u8| {
            let mut index = EsmIndex { game: GameKind::Fallout4, ..Default::default() };
            index.recipes.insert(
                RECIPE,
                CobjRecord { form_id: RECIPE, created_form: IRON_DAGGER, workbench_form: COOK_KW, components: vec![(IRON_INGOT, 1)], created_count: 1, ..Default::default() },
            );
            index.recipes.insert(
                RECIPE + 1,
                CobjRecord { form_id: RECIPE + 1, created_form: 0x5000, workbench_form: COOK_KW, components: vec![(IRON_INGOT, 1)], created_count: 1, ..Default::default() },
            );
            index.record_types.extend([(IRON_DAGGER, *b"ALCH"), (0x5000, *b"FURN")]);
            furniture(&mut index, COOKPOT, COOK_KW, bench_type, SKILL_NONE);
            let (mut world, _player) = crafting_world(&index);
            let bench = place(&mut world, COOKPOT);
            (world, bench)
        };
        for bench_type in [WorkbenchData::CREATE_OBJECT, WorkbenchData::ALCHEMY] {
            let (world, bench) = item_bench(bench_type);
            let listed: Vec<u32> = recipes_at(&world, bench).iter().map(|view| view.form_id).collect();
            assert_eq!(listed, vec![RECIPE], "bench type {bench_type}: the item recipe, not the placement");
            assert_eq!(world.resource::<CraftingBook>().workbench(&world, bench.into()).skill, None);
        }
        for bench_type in [WorkbenchData::NO_BENCH, WorkbenchData::POWER_ARMOR, WorkbenchData::ROBOT_MOD] {
            let (world, bench) = item_bench(bench_type);
            assert!(recipes_at(&world, bench).is_empty(), "bench type {bench_type}");
            assert!(!world.resource::<CraftingBook>().is_bench_base(COOKPOT), "bench type {bench_type}");
        }
        // The weapons and armor benches list no item recipe: they install modifications on a held item.
        for (bench_type, class) in [(WorkbenchData::SMITHING_WEAPON, *b"WEAP"), (WorkbenchData::SMITHING_ARMOR, *b"ARMO")] {
            let (world, bench) = item_bench(bench_type);
            assert!(recipes_at(&world, bench).is_empty(), "bench type {bench_type}: the item recipe is not listed");
            assert_eq!(world.resource::<CraftingBook>().workbench(&world, bench.into()).modifies, Some(class));
        }
    }

    /// Starfield: the industrial (alchemy) bench lists a recipe that makes an inventory item, a `RQPK` perk
    /// blocks it until the player holds the rank, a ship-module recipe is left out, and a research station is not
    /// a recipe bench (CRFT-DATA-009, CRFT-GATE-003, CRFT-NG-001).
    #[test]
    fn a_starfield_bench_lists_item_recipes_and_gates_perk_ranks() {
        const PERK: u32 = 0x27CB;
        const FRAME: u32 = 0x246B;
        const MODULE: u32 = 0x5000;
        let bench = |bench_type: u8| {
            let mut index = EsmIndex { game: GameKind::Starfield, ..Default::default() };
            for (id, output) in [(RECIPE, FRAME), (RECIPE + 1, MODULE)] {
                index.recipes.insert(
                    id,
                    CobjRecord { form_id: id, created_form: output, workbench_form: COOK_KW, components: vec![(IRON_INGOT, 1)], created_count: 1, required_perks: vec![(PERK, 2)], ..Default::default() },
                );
            }
            index.items.insert(
                FRAME,
                byroredux_plugin::esm::records::ItemRecord { form_id: FRAME, common: Default::default(), kind: ItemKind::Misc },
            );
            furniture(&mut index, COOKPOT, COOK_KW, bench_type, SKILL_NONE);
            let (mut world, player) = crafting_world(&index);
            world.register::<byroredux_core::character::Perks>();
            let bench = place(&mut world, COOKPOT);
            give(&mut world, player, IRON_INGOT, 1);
            (world, player, bench)
        };
        let (mut world, player, station) = bench(WorkbenchData::ALCHEMY);
        let views = recipes_at(&world, station);
        assert_eq!(views.iter().map(|view| view.form_id).collect::<Vec<_>>(), vec![RECIPE], "the ship module is not listed");
        assert!(views[0].blocked.as_deref().is_some_and(|reason| reason.ends_with("rank 2")), "{:?}", views[0].blocked);
        use byroredux_core::character::components::{PerkRank, Perks};
        world.insert(player, Perks { entries: vec![PerkRank { perk_form_id: PERK, rank: 2 }] });
        assert!(recipes_at(&world, station)[0].craftable);
        let (world, _, station) = bench(WorkbenchData::RESEARCH);
        assert!(recipes_at(&world, station).is_empty());
    }

    /// An Industrial Workbench recipe takes a quantity: every material and output scales, the range ends at
    /// what the stock covers, and one commit spends it. A recipe at any other Starfield station is made once
    /// (CRFT-UI-002).
    #[test]
    fn an_industrial_recipe_crafts_a_batch_in_one_commit() {
        use byroredux_native_ui::CraftingAction;
        const FRAME: u32 = 0x246B;
        let bench = |keyword: &str| {
            let mut index = EsmIndex { game: GameKind::Starfield, ..Default::default() };
            index.keywords.insert(COOK_KW, byroredux_plugin::esm::records::KywdRecord { editor_id: keyword.to_owned(), ..Default::default() });
            index.recipes.insert(
                RECIPE,
                CobjRecord { form_id: RECIPE, created_form: FRAME, workbench_form: COOK_KW, components: vec![(IRON_INGOT, 2)], created_count: 3, ..Default::default() },
            );
            index.items.insert(FRAME, byroredux_plugin::esm::records::ItemRecord { form_id: FRAME, common: Default::default(), kind: ItemKind::Misc });
            furniture(&mut index, COOKPOT, COOK_KW, WorkbenchData::ALCHEMY, SKILL_NONE);
            let (mut world, player) = crafting_world(&index);
            let station = place(&mut world, COOKPOT);
            give(&mut world, player, IRON_INGOT, 7);
            (world, player, station)
        };
        let count = |world: &World, player, item| world.get::<Inventory>(player).unwrap().count_of(item);

        let (world, player, station) = bench("WorkbenchCookingKeyword");
        assert_eq!(recipes_at(&world, station)[0].max_batch, 1);
        assert!(craft_batch(&world, RECIPE, station, 2).unwrap_err().contains("one at a time"));
        assert_eq!(count(&world, player, IRON_INGOT), 7);

        let (world, player, station) = bench("WorkbenchIndustrialKeyword");
        assert_eq!(recipes_at(&world, station)[0].max_batch, 3);
        assert!(craft_batch(&world, RECIPE, station, 0).is_err());
        assert!(craft_batch(&world, RECIPE, station, 4).is_err(), "more than the stock covers");
        assert!(craft_batch(&world, RECIPE, station, u32::MAX).is_err(), "an overflowing batch");
        assert_eq!((count(&world, player, IRON_INGOT), count(&world, player, FRAME)), (7, 0));

        // The page: preview one, change the quantity, confirm the second preview.
        let mut world = world;
        world.insert_resource(ActiveCrafting(Some(Station::at(station))));
        apply_action(&world, CraftingAction::Preview { recipe: RECIPE, quantity: 1 }).unwrap();
        let first = snapshot(&world).unwrap().preview.unwrap();
        assert_eq!((first.quantity, first.max_quantity), (1, 3));
        apply_action(&world, CraftingAction::Preview { recipe: RECIPE, quantity: 3 }).unwrap();
        let shown = snapshot(&world).unwrap().preview.unwrap();
        assert_eq!((shown.quantity, shown.consume[0].1), (3, 6));
        assert!(apply_action(&world, CraftingAction::Confirm { token: first.token }).is_err(), "replaced");
        apply_action(&world, CraftingAction::Confirm { token: shown.token }).unwrap();
        assert_eq!((count(&world, player, IRON_INGOT), count(&world, player, FRAME)), (1, 9));
    }

    /// A research project is listed at its bench with what it still needs, takes what the player holds, completes
    /// when nothing is left and unlocks the recipe that asks for it; a follow-on waits for it (crafting design §9).
    #[test]
    fn research_takes_partial_contributions_and_unlocks_on_completion() {
        use byroredux_native_ui::CraftingAction;
        use byroredux_plugin::esm::records::condition::{ComparisonOp, Condition, ConditionValue};
        use byroredux_plugin::esm::records::misc::RspjRecord;
        use byroredux_scripting::research::ResearchState;
        const PROJECT: u32 = 0x000C_11A5;
        const FOLLOW_ON: u32 = 0x000C_11A6;
        const FRAME: u32 = 0x246B;
        const LAB_KW: u32 = 0x5100;
        const LAB: u32 = 0x5101;

        let mut index = EsmIndex { game: GameKind::Starfield, ..Default::default() };
        for (id, name, requires) in [(PROJECT, "Backpack Research", Vec::new()), (FOLLOW_ON, "Better Backpacks", vec![PROJECT])] {
            index.research_projects.insert(
                id,
                RspjRecord {
                    form_id: id,
                    full_name: name.to_owned(),
                    workbench_keyword: LAB_KW,
                    required_items: vec![(IRON_INGOT, 3), (LEATHER, 2)],
                    required_research: requires,
                    ..Default::default()
                },
            );
        }
        let researched = Condition { function_index: 874, comparator: ComparisonOp::Eq, comparand: ConditionValue::Literal(1.0), param_1: PROJECT, ..Default::default() };
        index.recipes.insert(
            RECIPE,
            CobjRecord { form_id: RECIPE, created_form: FRAME, workbench_form: COOK_KW, components: vec![(IRON_INGOT, 1)], created_count: 1, conditions: vec![researched], ..Default::default() },
        );
        index.items.insert(FRAME, byroredux_plugin::esm::records::ItemRecord { form_id: FRAME, common: Default::default(), kind: ItemKind::Misc });
        furniture(&mut index, COOKPOT, COOK_KW, WorkbenchData::ALCHEMY, SKILL_NONE);
        furniture(&mut index, LAB, LAB_KW, WorkbenchData::RESEARCH, SKILL_NONE);

        let (mut world, player) = crafting_world(&index);
        world.insert_resource(byroredux_scripting::ScriptGame(GameKind::Starfield));
        let lab = place(&mut world, LAB);
        let cookpot = place(&mut world, COOKPOT);
        let count = |world: &World, item| world.get::<Inventory>(player).unwrap().count_of(item);
        let view = |world: &World, id| recipes_at(world, lab).into_iter().find(|view| view.form_id == id);

        assert!(recipes_at(&world, cookpot).is_empty(), "locked behind its research");
        assert!(view(&world, PROJECT).unwrap().blocked.unwrap().contains("none of the materials"));
        assert!(view(&world, FOLLOW_ON).unwrap().blocked.unwrap().contains("requires Backpack Research"));

        // A partial contribution takes what is held, up to the need, and completes nothing.
        give(&mut world, player, IRON_INGOT, 5);
        give(&mut world, player, LEATHER, 1);
        // A contribution whose material goes between the plan and the spend records nothing (CRFT-TXN-002).
        {
            use super::transaction::{confirm_with, preview, Hooks};
            let (_, ticket) = preview(&world, PROJECT, lab).unwrap();
            let lose = |world: &World| {
                byroredux_scripting::remove_items_unannounced(world, player, LEATHER, 1, None);
            };
            let hooks = Hooks { after_output: Some(&lose), ..Default::default() };
            assert!(confirm_with(&world, ticket, &hooks).is_err());
            assert_eq!(*world.resource::<ResearchState>(), ResearchState::default());
            assert_eq!((count(&world, IRON_INGOT), count(&world, LEATHER)), (5, 1));
        }
        craft(&world, PROJECT, lab).unwrap();
        assert_eq!((count(&world, IRON_INGOT), count(&world, LEATHER)), (2, 0));
        assert!(!world.resource::<ResearchState>().is_complete(PROJECT));
        let remaining = view(&world, PROJECT).unwrap().ingredients;
        assert_eq!(remaining.iter().map(|&(_, need, _)| need).collect::<Vec<_>>(), vec![1], "only the leather is left");

        // The page: the preview says it completes, and a second confirm of it spends nothing.
        give(&mut world, player, LEATHER, 4);
        world.insert_resource(ActiveCrafting(Some(Station::at(lab))));
        apply_action(&world, CraftingAction::Preview { recipe: PROJECT, quantity: 1 }).unwrap();
        let shown = snapshot(&world).unwrap().preview.unwrap();
        assert_eq!(shown.receive, vec!["Completes Backpack Research".to_owned()]);
        apply_action(&world, CraftingAction::Confirm { token: shown.token }).unwrap();
        assert!(apply_action(&world, CraftingAction::Confirm { token: shown.token }).is_err());
        assert_eq!(count(&world, LEATHER), 3);
        assert!(world.resource::<ResearchState>().is_complete(PROJECT));

        assert!(view(&world, PROJECT).is_none(), "a completed project leaves the list");
        assert!(craft(&world, PROJECT, lab).unwrap_err().contains("complete"));
        assert!(view(&world, FOLLOW_ON).unwrap().craftable);
        assert_eq!(recipes_at(&world, cookpot).iter().map(|view| view.form_id).collect::<Vec<_>>(), vec![RECIPE]);
        assert!(craft(&world, PROJECT, cookpot).is_err(), "not at this bench");
    }

    /// A Starfield armor bench lists no item recipe: it installs a modification on a held copy, once its research
    /// is complete, and only the chosen copy changes (CRFT-GATE-005; design §8).
    #[test]
    fn a_starfield_armor_bench_installs_a_researched_modification_on_the_chosen_copy() {
        use byroredux_plugin::esm::records::condition::{ComparisonOp, Condition, ConditionValue};
        use byroredux_plugin::esm::records::ObjectModRecord;
        use byroredux_scripting::research::ResearchState;
        const PROJECT: u32 = 0x000C_11A5;
        const BACKPACK: u32 = 0x002E_DF1F;
        const MOD: u32 = 0x0034_BAA4;
        const SLOT: u32 = 0x5200;
        const ARMOR_KW: u32 = 0x5201;
        const ARMOR_BENCH: u32 = 0x5202;

        let mut index = EsmIndex { game: GameKind::Starfield, ..Default::default() };
        index.record_types.extend([(BACKPACK, *b"ARMO"), (MOD, *b"OMOD")]);
        let common = byroredux_plugin::esm::records::common::CommonItemFields { attach_parent_slots: vec![SLOT], ..Default::default() };
        let kind = ItemKind::weapon_stub(0, 0);
        index.items.insert(BACKPACK, byroredux_plugin::esm::records::ItemRecord { form_id: BACKPACK, common, kind });
        index.object_mods.insert(MOD, ObjectModRecord { full_name: "Medic".to_owned(), form_type: *b"ARMO", attach_point: SLOT, ..Default::default() });
        let researched = Condition { function_index: 874, comparator: ComparisonOp::Eq, comparand: ConditionValue::Literal(1.0), param_1: PROJECT, ..Default::default() };
        index.recipes.insert(
            RECIPE,
            CobjRecord { form_id: RECIPE, created_form: MOD, workbench_form: ARMOR_KW, components: vec![(IRON_INGOT, 2)], created_count: 1, conditions: vec![researched], ..Default::default() },
        );
        furniture(&mut index, ARMOR_BENCH, ARMOR_KW, WorkbenchData::SMITHING_ARMOR, SKILL_NONE);
        let (mut world, player) = crafting_world(&index);
        world.insert_resource(byroredux_scripting::ScriptGame(GameKind::Starfield));
        world.insert_resource(byroredux_core::ecs::resources::ItemInstancePool::default());
        let bench = place(&mut world, ARMOR_BENCH);
        give(&mut world, player, IRON_INGOT, 2);
        give(&mut world, player, BACKPACK, 2);

        assert!(recipes_at(&world, bench).is_empty(), "locked behind its research");
        world.resource_mut::<ResearchState>().complete(PROJECT);
        let views = recipes_at(&world, bench);
        assert!(views[0].craftable, "{:?}", views[0].blocked);
        assert!(views[0].name.starts_with("Medic on "), "{}", views[0].name);

        craft(&world, RECIPE, bench).unwrap();
        let rows = world.get::<Inventory>(player).unwrap().items.clone();
        assert_eq!(rows.iter().filter(|row| row.base_form_id == BACKPACK).map(|row| row.count).sum::<u32>(), 2);
        let modded: Vec<Vec<u32>> =
            rows.iter().filter(|row| row.base_form_id == BACKPACK && row.count > 0).map(|row| modify::installed(&world, row)).collect();
        assert_eq!(modded.iter().filter(|mods| mods.as_slice() == [MOD]).count(), 1, "{modded:?}");
        assert_eq!(world.get::<Inventory>(player).unwrap().count_of(IRON_INGOT), 0);
    }

    /// A recipe with `conditions` over an empty ingredient list, at the forge of a `game` load order.
    fn free_recipe(game: GameKind, conditions: ConditionList) -> (World, EntityId, EntityId) {
        let (mut world, player, forge, _) = world_with_bench();
        let mut index = EsmIndex { game, ..Default::default() };
        index.recipes.insert(RECIPE, CobjRecord { form_id: RECIPE, created_form: IRON_DAGGER, workbench_form: FORGE_KW, created_count: 1, conditions, ..Default::default() });
        furniture(&mut index, FORGE, FORGE_KW, WorkbenchData::CREATE_OBJECT, SKILL_SMITHING);
        install_crafting(&mut world, &index);
        (world, player, forge)
    }

    /// A Skyrim or Fallout 4 recipe with no ingredient rows costs nothing; the same shape from a game whose
    /// component format is not read is no recipe at all.
    #[test]
    fn a_skyrim_recipe_with_no_ingredients_is_free_and_an_unread_cost_is_not() {
        let (world, player, forge) = free_recipe(GameKind::Skyrim, Vec::new());
        assert!(recipes_at(&world, forge)[0].craftable);
        craft(&world, RECIPE, forge).unwrap();
        assert_eq!(world.get::<Inventory>(player).unwrap().count_of(IRON_DAGGER), 1);
        // Fallout 4 reads its components (`FVPA`), so no rows there is a free recipe too (CRFT-DATA-010).
        let (world, _, forge) = free_recipe(GameKind::Fallout4, Vec::new());
        assert!(recipes_at(&world, forge)[0].craftable);
        // Starfield lists a recipe only when its result is an indexed item, which this world has none of.
        let (world, _, forge) = free_recipe(GameKind::Starfield, Vec::new());
        assert!(recipes_at(&world, forge).is_empty());
    }

    /// A recipe that names no created object is not offered. Vanilla Skyrim authors seven, and the retail game
    /// offers none of them (corpus §3).
    #[test]
    fn a_recipe_with_no_created_object_is_not_listed() {
        let (mut world, _, forge, _) = world_with_bench();
        let mut index = EsmIndex { game: GameKind::Skyrim, ..Default::default() };
        index.recipes.insert(RECIPE, CobjRecord { form_id: RECIPE, created_form: 0, workbench_form: FORGE_KW, components: vec![(IRON_INGOT, 1)], created_count: 1, ..Default::default() });
        furniture(&mut index, FORGE, FORGE_KW, WorkbenchData::CREATE_OBJECT, SKILL_SMITHING);
        install_crafting(&mut world, &index);
        assert!(recipes_at(&world, forge).is_empty());
        assert!(craft(&world, RECIPE, forge).is_err());
    }

    /// A condition the engine does not model blocks the recipe and is named, unless a readable arm of its OR
    /// block already allows it; a readable condition that fails hides the recipe whatever else is unread
    /// (CRFT-GATE-003).
    #[test]
    fn an_unmodeled_condition_blocks_unless_a_readable_arm_decides() {
        use byroredux_plugin::esm::records::condition::{ComparisonOp, Condition, ConditionValue};
        const UNREAD: u32 = 9999;
        // `GetItemCount(LEATHER) == n`: readable, true for 0 while the player holds none.
        let held = |n: f32, or_next| Condition { function_index: 47, comparator: ComparisonOp::Eq, comparand: ConditionValue::Literal(n), param_1: LEATHER, or_next, ..Default::default() };
        let unread = |or_next| Condition { function_index: UNREAD, comparator: ComparisonOp::Eq, comparand: ConditionValue::Literal(1.0), or_next, ..Default::default() };

        let (world, player, forge) = free_recipe(GameKind::Skyrim, vec![unread(false)]);
        let listed = &recipes_at(&world, forge)[0];
        assert!(!listed.craftable);
        let reason = listed.blocked.as_ref().expect("blocked, not hidden");
        assert!(reason.contains("condition function 9999"), "{reason}");
        assert_eq!(craft(&world, RECIPE, forge).unwrap_err(), *reason);
        assert_eq!(world.get::<Inventory>(player).unwrap().count_of(IRON_DAGGER), 0);

        // A true readable arm decides the OR block either side of the unread one.
        for conditions in [vec![unread(true), held(0.0, false)], vec![held(0.0, true), unread(false)]] {
            let (world, _, forge) = free_recipe(GameKind::Skyrim, conditions);
            assert!(recipes_at(&world, forge)[0].craftable);
            craft(&world, RECIPE, forge).unwrap();
        }
        // A false readable arm leaves the block turning on the unread one.
        let (world, _, forge) = free_recipe(GameKind::Skyrim, vec![held(5.0, true), unread(false)]);
        assert!(recipes_at(&world, forge)[0].blocked.is_some());
        // A false readable block refutes the list: hidden.
        let (world, _, forge) = free_recipe(GameKind::Skyrim, vec![unread(false), held(5.0, false)]);
        assert!(recipes_at(&world, forge).is_empty());
        assert!(craft(&world, RECIPE, forge).is_err());
    }

    // ── Improving items (Skyrim tempering) ──────────────────────────────────

    const WHEEL_KW: u32 = 0x88106;
    const WHEEL: u32 = 0x1002;
    const STEEL_SWORD: u32 = 0x13989;
    const STEEL_INGOT: u32 = 0x5ACE5;
    const SMITHING: u32 = 0x0000_0F5C;
    const ARCANE_BLACKSMITH: u32 = 0x5218E;
    const TEMPER: u32 = 0x2100;

    /// A grindstone, a temper recipe for the steel sword (one ingot) gated like the vanilla ones — `item is not
    /// enchanted OR HasPerk(ArcaneBlacksmith)` — a player with `skill` Smithing, two swords and three ingots.
    fn tempering_world(skill: f32, enchanted: bool) -> (World, EntityId, EntityId) {
        use byroredux_plugin::esm::records::condition::{ComparisonOp, Condition, ConditionValue};
        let mut world = World::new();
        byroredux_scripting::register(&mut world);
        world.register::<Inventory>();
        world.register::<byroredux_core::ecs::components::ActorValues>();
        world.register::<byroredux_core::ecs::components::EquippedWeapon>();
        world.register::<byroredux_core::character::Perks>();
        world.register::<byroredux_scripting::SceneAliasCandidate>();
        world.insert_resource(byroredux_core::ecs::resources::ItemInstancePool::new());
        world.insert_resource(byroredux_scripting::PendingSkillAdvances::default());
        let mut index = EsmIndex::default();
        let conditions: ConditionList = vec![
            Condition { function_index: 659, comparator: ComparisonOp::Ne, comparand: ConditionValue::Literal(1.0), or_next: true, ..Default::default() },
            Condition { function_index: 448, comparator: ComparisonOp::Eq, comparand: ConditionValue::Literal(1.0), param_1: ARCANE_BLACKSMITH, ..Default::default() },
        ];
        index.recipes.insert(
            TEMPER,
            CobjRecord {
                form_id: TEMPER,
                created_form: STEEL_SWORD,
                workbench_form: WHEEL_KW,
                components: vec![(STEEL_INGOT, 1)],
                created_count: 1,
                conditions,
                ..Default::default()
            },
        );
        // The keyword has no record and no vanilla name: the bench data alone says this station improves.
        furniture(&mut index, WHEEL, WHEEL_KW, WorkbenchData::SMITHING_WEAPON, SKILL_SMITHING);
        if enchanted {
            let mut item = byroredux_plugin::esm::records::ItemRecord { form_id: STEEL_SWORD, common: Default::default(), kind: byroredux_plugin::esm::records::ItemKind::weapon_stub(10, 0) };
            item.common.enchantment = 0xAAA;
            index.items.insert(STEEL_SWORD, item);
        }
        index.actor_values.insert(
            SMITHING,
            byroredux_plugin::esm::records::AvifRecord { form_id: SMITHING, editor_id: "AVSmithing".into(), skill_scaling: Some([1.0, 0.0, 0.25, 300.0]), ..Default::default() },
        );
        byroredux_scripting::install_actor_value_names(&mut world, &index);
        crate::crafting::install_crafting(&mut world, &index);
        world.insert_resource(crate::inventory::InventoryCatalog::with_pickup_bases(&[STEEL_SWORD]));
        world.insert_resource(crate::notifications::PlayerNotifications::default());
        let player = world.spawn();
        world.insert(player, Inventory::new());
        world.insert(player, byroredux_core::ecs::components::ActorValues::from_pairs([(SMITHING, skill)]));
        world.insert_resource(PlayerEntity(Some(player)));
        let wheel = world.spawn();
        world.insert(
            wheel,
            byroredux_scripting::SceneAliasCandidate { reference_form_id: 0x9100, base_form_id: WHEEL, linked_refs: Vec::new(), location_ref_types: Vec::new() },
        );
        give(&mut world, player, STEEL_SWORD, 2);
        give(&mut world, player, STEEL_INGOT, 3);
        (world, player, wheel)
    }

    fn quality_of(world: &World, player: EntityId, row: usize) -> u8 {
        let stack = world.get::<Inventory>(player).unwrap().items[row];
        crate::smithing::stack_quality(world, &stack)
    }

    /// Improving raises one held sword (not a duplicate), splits it from the stack, spends one ingot, and queues
    /// UESP's improvement XP; the second sword can be improved next, and then nothing is left to improve.
    #[test]
    fn improving_raises_a_held_item_in_place_and_never_hands_out_a_copy() {
        let (world, player, wheel) = tempering_world(45.0, false);
        let listed = recipes_at(&world, wheel);
        assert_eq!(listed.len(), 1);
        assert!(listed[0].craftable);
        assert!(listed[0].name.contains("unimproved -> Superior"), "45 Smithing without the perk is Superior: {}", listed[0].name);

        craft(&world, TEMPER, wheel).unwrap();
        let inventory = world.get::<Inventory>(player).unwrap();
        assert_eq!(inventory.count_of(STEEL_SWORD), 2, "no sword was made");
        assert_eq!(inventory.count_of(STEEL_INGOT), 2, "one ingot spent");
        drop(inventory);
        assert_eq!((quality_of(&world, player, 0), world.get::<Inventory>(player).unwrap().items[0].count), (0, 1), "the original stack is down to one plain sword");
        let improved_row = world.get::<Inventory>(player).unwrap().items.iter().position(|s| s.base_form_id == STEEL_SWORD && s.instance.is_some()).expect("an improved row");
        assert_eq!(quality_of(&world, player, improved_row), 2, "Superior");
        let queued = world.resource::<byroredux_scripting::PendingSkillAdvances>().0.clone();
        assert_eq!(queued.len(), 1);
        assert_eq!(queued[0].0, "Smithing");
        assert!(queued[0].1 > 0.0);

        craft(&world, TEMPER, wheel).unwrap();
        assert!(recipes_at(&world, wheel)[0].name.contains("no better quality"), "both swords are at the best quality now");
        assert!(craft(&world, TEMPER, wheel).is_err());
        assert_eq!(world.get::<Inventory>(player).unwrap().count_of(STEEL_INGOT), 1);
    }

    /// #7405 — improving one of two swords held one in each hand splits it off the stack, which leaves one plain
    /// sword: it stays in the right hand and the left hand is empty, not the one sword in both.
    #[test]
    fn improving_one_of_two_dual_wielded_swords_leaves_the_plain_one_in_one_hand() {
        use byroredux_core::ecs::components::{EquipmentSlots, InventoryIndex};
        let (mut world, player, wheel) = tempering_world(45.0, false);
        world.register::<EquipmentSlots>();
        let row = world.get::<Inventory>(player).unwrap().items.iter().position(|s| s.base_form_id == STEEL_SWORD).unwrap();
        let mut slots = EquipmentSlots::default();
        slots.equip_weapon(InventoryIndex(row as u32));
        slots.left_hand = Some(InventoryIndex(row as u32));
        world.insert(player, slots);

        craft(&world, TEMPER, wheel).unwrap();
        assert_eq!(world.get::<Inventory>(player).unwrap().items[row].count, 1, "the plain stack is down to one");
        let slots = world.get::<EquipmentSlots>(player).unwrap();
        assert_eq!((slots.weapon, slots.left_hand), (Some(InventoryIndex(row as u32)), None));
    }

    /// Too little Smithing improves nothing; an enchanted item needs Arcane Blacksmith, whose absence hides the
    /// recipe and whose presence lists it.
    #[test]
    fn the_skill_and_the_arcane_blacksmith_gate_decide_what_can_be_improved() {
        let (world, _player, wheel) = tempering_world(10.0, false);
        assert!(!recipes_at(&world, wheel)[0].craftable, "10 Smithing unlocks no quality");
        assert!(craft(&world, TEMPER, wheel).is_err());

        let (mut world, player, wheel) = tempering_world(45.0, true);
        assert!(recipes_at(&world, wheel).is_empty(), "an enchanted sword needs Arcane Blacksmith");
        assert!(craft(&world, TEMPER, wheel).is_err());
        let mut perks = byroredux_core::character::Perks::default();
        perks.set_rank(ARCANE_BLACKSMITH, 1);
        world.insert(player, perks);
        assert_eq!(recipes_at(&world, wheel).len(), 1, "with the perk the enchanted sword is listed");
        assert!(craft(&world, TEMPER, wheel).is_ok());
    }

    /// Two copies of one base: only the one that qualifies is improved, and a different copy moving into its
    /// row before the confirmation is a changed plan, not a silent substitution (CRFT-GATE-005).
    #[test]
    fn a_modification_is_judged_and_confirmed_on_the_selected_copy() {
        use byroredux_core::ecs::resources::{ItemInstance, ItemInstancePool};
        let copy = |world: &World, quality: u8, condition| {
            world.resource_mut::<ItemInstancePool>().allocate(ItemInstance { quality, condition, ..Default::default() })
        };
        let set_rows = |world: &World, player: EntityId, rows: [byroredux_core::ecs::components::ItemInstanceId; 2]| {
            let mut inventories = world.query_mut::<Inventory>().unwrap();
            let items = &mut inventories.get_mut(player).unwrap().items;
            items.retain(|row| row.base_form_id != STEEL_SWORD);
            for id in rows {
                items.push(ItemStack { base_form_id: STEEL_SWORD, count: 1, instance: Some(id) });
            }
        };
        // 45 Smithing reaches Superior (2): the copy already there does not qualify, the plain one does.
        let (world, player, wheel) = tempering_world(45.0, false);
        let (done, plain) = (copy(&world, 2, None), copy(&world, 0, None));
        set_rows(&world, player, [done, plain]);
        craft(&world, TEMPER, wheel).unwrap();
        let quality = |id| world.resource::<ItemInstancePool>().get(id).unwrap().quality;
        assert_eq!((quality(done), quality(plain)), (2, 2));
        assert!(craft(&world, TEMPER, wheel).is_err(), "neither copy qualifies now");

        // Two equally plain copies trade rows between preview and confirmation.
        let (world, player, wheel) = tempering_world(45.0, false);
        let (first, second) = (copy(&world, 0, None), copy(&world, 0, None));
        set_rows(&world, player, [first, second]);
        let (previewed, ticket) = preview(&world, TEMPER, wheel).unwrap();
        assert_eq!(previewed.improve.unwrap().instance, Some(first));
        set_rows(&world, player, [second, first]);
        let Confirmation::Changed(current, _) = confirm(&world, ticket).unwrap() else { panic!("another copy was improved") };
        assert_eq!(current.improve.unwrap().instance, Some(second));
        assert_eq!(world.resource::<ItemInstancePool>().get(first).unwrap().quality, 0, "nothing was changed");
        assert_eq!(world.get::<Inventory>(player).unwrap().count_of(STEEL_INGOT), 3, "nothing was spent");
    }

    // ── The transaction (CRFT-TXN-001..004, CRFT-GATE-004) ──────────────────

    use super::transaction::{confirm, confirm_with, plan, preview, Confirmation, Hooks};

    /// The player's rows, to compare a state before and after a refusal.
    fn rows(world: &World, player: EntityId) -> Vec<byroredux_core::ecs::components::ItemStack> {
        world.get::<Inventory>(player).unwrap().items.clone()
    }

    fn stocked(count: u32) -> (World, EntityId, EntityId) {
        let (mut world, player, forge, _cookpot) = world_with_bench();
        give(&mut world, player, IRON_INGOT, count);
        give(&mut world, player, LEATHER, count);
        (world, player, forge)
    }

    /// The output cannot be created: nothing is spent and nothing is added (CRFT-TXN-002).
    #[test]
    fn an_output_failure_leaves_the_inventory_unchanged() {
        let (world, player, forge) = stocked(2);
        let before = rows(&world, player);
        let (_, ticket) = preview(&world, RECIPE, forge).unwrap();
        let hooks = Hooks { fail_output: true, ..Default::default() };
        assert!(confirm_with(&world, ticket, &hooks).is_err());
        assert_eq!(rows(&world, player), before);
        // The same holds for an improvement whose copy cannot be created.
        let (world, player, wheel) = tempering_world(45.0, false);
        let before = rows(&world, player);
        let pool_before = world.resource::<byroredux_core::ecs::resources::ItemInstancePool>().live_count();
        let (_, ticket) = preview(&world, TEMPER, wheel).unwrap();
        assert!(confirm_with(&world, ticket, &hooks).is_err());
        assert_eq!(rows(&world, player), before);
        assert_eq!(world.resource::<byroredux_core::ecs::resources::ItemInstancePool>().live_count(), pool_before);
        assert!(world.resource::<byroredux_scripting::PendingSkillAdvances>().0.is_empty(), "no reward for a refusal");
    }

    /// An ingredient consumed after the preview and the re-plan: the apply catches it, spends nothing more and
    /// adds nothing (CRFT-TXN-002).
    #[test]
    fn a_material_consumed_after_the_preview_aborts_before_any_spend() {
        let (world, player, forge) = stocked(1);
        let (_, ticket) = preview(&world, RECIPE, forge).unwrap();
        let consume = |world: &World| {
            byroredux_scripting::fragment::remove_items(world, player, LEATHER, 1, None);
        };
        let hooks = Hooks { after_plan: Some(&consume), ..Default::default() };
        assert!(confirm_with(&world, ticket, &hooks).unwrap_err().contains("changed while crafting"));
        let inventory = world.get::<Inventory>(player).unwrap();
        assert_eq!((inventory.count_of(IRON_INGOT), inventory.count_of(LEATHER), inventory.count_of(IRON_DAGGER)), (1, 0, 0));
    }

    /// A plan that changed since the preview returns the new preview and spends nothing (CRFT-TXN-001): the
    /// quality an improvement reaches follows the Smithing level, which rises between preview and confirm.
    #[test]
    fn a_changed_plan_returns_a_new_preview_and_spends_nothing() {
        let (mut world, player, wheel) = tempering_world(45.0, false);
        let (first, ticket) = preview(&world, TEMPER, wheel).unwrap();
        let before = rows(&world, player);
        world.get_mut::<byroredux_core::ecs::components::ActorValues>(player).unwrap().set_base(SMITHING, 90.0);
        let Confirmation::Changed(second, new_ticket) = confirm(&world, ticket).unwrap() else { panic!("the plan changed") };
        assert!(second.improve.unwrap().to > first.improve.unwrap().to, "{first:?} -> {second:?}");
        assert_eq!(rows(&world, player), before, "a changed plan spends nothing");
        assert!(world.resource::<byroredux_scripting::PendingSkillAdvances>().0.is_empty());
        assert!(confirm(&world, ticket).is_err(), "the old ticket is spent");
        let Confirmation::Done(line) = confirm(&world, new_ticket).unwrap() else { panic!("the new preview commits") };
        assert!(line.contains(crate::smithing::quality_name(second.improve.unwrap().to)), "{line}");
    }

    /// Replay, rapid resubmission and a stale generation each commit at most once (CRFT-TXN-003, CRFT-GATE-004).
    #[test]
    fn a_ticket_commits_at_most_once() {
        let (world, player, forge) = stocked(3);
        let (_, ticket) = preview(&world, RECIPE, forge).unwrap();
        assert!(matches!(confirm(&world, ticket).unwrap(), Confirmation::Done(_)));
        assert!(confirm(&world, ticket).is_err(), "a replay finds the ticket spent");
        assert_eq!(world.get::<Inventory>(player).unwrap().count_of(IRON_DAGGER), 1, "one commit");

        // Rapid resubmission: a second preview replaces the first, so only the newer ticket commits.
        let (_, older) = preview(&world, RECIPE, forge).unwrap();
        let (_, newer) = preview(&world, RECIPE, forge).unwrap();
        assert!(confirm(&world, older).is_err());
        assert!(matches!(confirm(&world, newer).unwrap(), Confirmation::Done(_)));
        assert_eq!(world.get::<Inventory>(player).unwrap().count_of(IRON_DAGGER), 2);

        // Station loss: closing the page ends the session and its tickets.
        let (_, ticket) = preview(&world, RECIPE, forge).unwrap();
        end_crafting(&world);
        assert!(confirm(&world, ticket).unwrap_err().contains("ended"));
        assert_eq!(world.get::<Inventory>(player).unwrap().count_of(IRON_DAGGER), 2);
    }

    /// Two requests for the last ingredient: the first commits, the second is refused for the stock.
    #[test]
    fn competing_requests_for_the_last_ingredient_commit_once() {
        let (world, player, forge) = stocked(1);
        let (_, ticket) = preview(&world, RECIPE, forge).unwrap();
        assert!(matches!(confirm(&world, ticket).unwrap(), Confirmation::Done(_)));
        assert!(craft(&world, RECIPE, forge).unwrap_err().contains("not enough"));
        assert_eq!(world.get::<Inventory>(player).unwrap().count_of(IRON_DAGGER), 1);
    }

    /// A stale station, actor or catalog is rejected (CRFT-GATE-004).
    #[test]
    fn a_stale_station_actor_or_catalog_is_rejected() {
        let (mut world, player, forge) = stocked(2);
        let (_, ticket) = preview(&world, RECIPE, forge).unwrap();
        world.despawn(forge);
        assert!(confirm(&world, ticket).unwrap_err().contains("bench is gone"));

        let (mut world, player2, forge) = stocked(2);
        let (_, ticket) = preview(&world, RECIPE, forge).unwrap();
        let other = world.spawn();
        world.insert(other, Inventory::new());
        world.insert_resource(PlayerEntity(Some(other)));
        assert!(confirm(&world, ticket).unwrap_err().contains("actor changed"));
        let _ = (player, player2);

        // The catalog replaced (a different load order): the generation moves.
        let (mut world, _player, forge) = stocked(2);
        let (_, ticket) = preview(&world, RECIPE, forge).unwrap();
        let mut index = EsmIndex::default();
        index.recipes.insert(RECIPE, CobjRecord { form_id: RECIPE, created_form: IRON_DAGGER, workbench_form: FORGE_KW, components: vec![(IRON_INGOT, 2)], created_count: 1, ..Default::default() });
        index.placed_object_keywords.insert(FORGE, vec![FORGE_KW]);
        index.record_types.insert(FORGE, *b"FURN");
        install_crafting(&mut world, &index);
        assert!(confirm(&world, ticket).unwrap_err().contains("ended"));
    }

    /// Quantity arithmetic is checked before any mutation (CRFT-TXN-004).
    #[test]
    fn quantities_are_checked_before_anything_moves() {
        let recipe = |components: Vec<(u32, u32)>, created_count: u32| {
            let (mut world, player, forge, _) = world_with_bench();
            let mut index = EsmIndex::default();
            index.recipes.insert(RECIPE, CobjRecord { form_id: RECIPE, created_form: IRON_DAGGER, workbench_form: FORGE_KW, components, created_count, ..Default::default() });
            index.placed_object_keywords.insert(FORGE, vec![FORGE_KW]);
            index.record_types.insert(FORGE, *b"FURN");
            install_crafting(&mut world, &index);
            give(&mut world, player, IRON_INGOT, 1);
            (world, player, forge)
        };
        // Repeated rows of one item are one demand: two rows of one ingot need two, and one is short.
        let (world, player, forge) = recipe(vec![(IRON_INGOT, 1), (IRON_INGOT, 1)], 1);
        assert!(plan(&world, RECIPE, forge).unwrap_err().contains("not enough"));
        give_world(&world, player, IRON_INGOT, 1);
        assert_eq!(plan(&world, RECIPE, forge).unwrap().spend, vec![(IRON_INGOT, 2)]);
        assert!(craft(&world, RECIPE, forge).is_ok());
        assert_eq!(world.get::<Inventory>(player).unwrap().count_of(IRON_INGOT), 0);
        // A zero quantity, an overflowing demand and an overflowing output are refusals.
        let (world, _, forge) = recipe(vec![(IRON_INGOT, 0)], 1);
        assert!(plan(&world, RECIPE, forge).unwrap_err().contains("none of"));
        let (world, _, forge) = recipe(vec![(IRON_INGOT, u32::MAX), (IRON_INGOT, 1)], 1);
        assert!(plan(&world, RECIPE, forge).unwrap_err().contains("too large"));
        let (world, player, forge) = recipe(vec![(IRON_INGOT, 1)], 1);
        give_world(&world, player, IRON_DAGGER, u32::MAX);
        assert!(plan(&world, RECIPE, forge).unwrap_err().contains("carry that many"));
        let before = rows(&world, player);
        assert!(craft(&world, RECIPE, forge).is_err());
        assert_eq!(rows(&world, player), before);
    }

    fn give_world(world: &World, player: EntityId, item: u32, count: u32) {
        world.query_mut::<Inventory>().unwrap().get_mut(player).unwrap().items.push(ItemStack::new(item, count));
    }

    // ── The station query and the page (CRFT-UI-004, 005, 006, 008) ─────────

    /// A catalog of `relevant` recipes at the forge and `unrelated` at other keywords.
    fn catalog(relevant: u32, unrelated: u32) -> (World, EntityId, EntityId) {
        let (mut world, player, forge, _) = world_with_bench();
        let mut index = EsmIndex::default();
        for n in 0..relevant {
            let id = 0x10_0000 + n;
            index.recipes.insert(id, CobjRecord { form_id: id, created_form: IRON_DAGGER, workbench_form: FORGE_KW, components: vec![(IRON_INGOT, 1)], created_count: 1, ..Default::default() });
        }
        for n in 0..unrelated {
            let id = 0x20_0000 + n;
            index.recipes.insert(id, CobjRecord { form_id: id, created_form: IRON_DAGGER, workbench_form: 0x30_0000 + (n % 50), components: vec![(IRON_INGOT, 1)], created_count: 1, ..Default::default() });
        }
        index.placed_object_keywords.insert(FORGE, vec![FORGE_KW]);
        index.record_types.insert(FORGE, *b"FURN");
        install_crafting(&mut world, &index);
        (world, player, forge)
    }

    fn evaluations(world: &World) -> u64 {
        world.resource::<CraftingSession>().evaluations.load(std::sync::atomic::Ordering::Relaxed)
    }

    /// Adding unrelated recipes changes no evaluation count for an unchanged station (CRFT-UI-004).
    #[test]
    fn unrelated_recipes_add_no_evaluations_at_a_station() {
        let (sparse, _, forge) = catalog(100, 0);
        let (dense, _, dense_forge) = catalog(100, 10_000);
        let before = (evaluations(&sparse), evaluations(&dense));
        assert_eq!(recipes_at(&sparse, forge).len(), 100);
        assert_eq!(recipes_at(&dense, dense_forge).len(), 100);
        assert_eq!(evaluations(&sparse) - before.0, 100);
        assert_eq!(evaluations(&dense) - before.1, 100, "the same 100 candidates in a 10 100-recipe catalog");
    }

    /// After the first snapshot an idle frame evaluates nothing; a change to what the recipes read rebuilds it
    /// (CRFT-UI-005, CRFT-UI-006).
    #[test]
    fn an_idle_page_evaluates_nothing_and_a_change_rebuilds_it() {
        let (mut world, player, forge) = catalog(20, 0);
        world.insert_resource(ActiveCrafting(Some(Station::at(forge))));
        let first = snapshot(&world).unwrap();
        let built = evaluations(&world);
        assert_eq!(built, 20, "the initial snapshot evaluates its candidates");
        for _ in 0..50 {
            assert_eq!(snapshot(&world).unwrap(), first);
        }
        assert_eq!(evaluations(&world), built, "fifty idle frames evaluate nothing");
        give_world(&world, player, IRON_INGOT, 1);
        let changed = snapshot(&world).unwrap();
        assert_eq!(evaluations(&world), built + 20, "an inventory change rebuilds the snapshot once");
        assert!(changed.recipes.iter().all(|recipe| recipe.craftable));
        assert_ne!(changed, first);
    }

    /// Each kind of eligibility dependency rebuilds the open page on its own: actor values, perks, spells and a
    /// quest variable a recipe condition names (CRFT-UI-006).
    #[test]
    fn each_eligibility_dependency_rebuilds_the_page() {
        use byroredux_core::character::components::{PerkRank, Perks};
        use byroredux_core::ecs::components::ActorValues;
        use byroredux_plugin::esm::records::condition::{ComparisonOp, Condition, ConditionStringId, ConditionValue};
        use byroredux_scripting::quest_stages::QuestFormId;
        use byroredux_scripting::quest_variables::QuestScriptVariables;
        const QUEST: u32 = 0x7777;
        let (mut world, player, forge, _cookpot) = world_with_bench();
        let variable = ConditionStringId::from_text("::Ready_var");
        let mut index = EsmIndex::default();
        let conditions = vec![Condition { function_index: 629, comparator: ComparisonOp::Eq, comparand: ConditionValue::Literal(1.0), param_1: QUEST, param_2_text: Some(variable), ..Default::default() }];
        index.recipes.insert(RECIPE, CobjRecord { form_id: RECIPE, created_form: IRON_DAGGER, workbench_form: FORGE_KW, components: vec![(IRON_INGOT, 1)], created_count: 1, conditions, ..Default::default() });
        furniture(&mut index, FORGE, FORGE_KW, WorkbenchData::CREATE_OBJECT, SKILL_SMITHING);
        install_crafting(&mut world, &index);
        give(&mut world, player, IRON_INGOT, 1);
        world.insert_resource(QuestScriptVariables::default());
        world.insert_resource(ActiveCrafting(Some(Station::at(forge))));
        assert!(snapshot(&world).unwrap().recipes.is_empty(), "the variable is not set");

        let rebuilt = |world: &World, what: &str| {
            let before = evaluations(world);
            let page = snapshot(world).unwrap();
            assert_eq!(evaluations(world), before + 1, "{what} rebuilds the page");
            snapshot(world).unwrap();
            assert_eq!(evaluations(world), before + 1, "once, after {what}");
            page
        };
        world.resource_mut::<QuestScriptVariables>().set(QuestFormId(QUEST), variable, 1.0);
        assert_eq!(rebuilt(&world, "a quest variable").recipes.len(), 1);
        world.insert(player, ActorValues::default());
        world.get_mut::<ActorValues>(player).unwrap().set_base(0x44, 5.0);
        rebuilt(&world, "an actor value");
        world.insert(player, Perks { entries: vec![PerkRank { perk_form_id: 0x99, rank: 1 }] });
        rebuilt(&world, "a perk");
        world.insert(player, byroredux_scripting::magic::SpellList(vec![0x88]));
        rebuilt(&world, "a spell");
    }

    /// An unchanged load order keeps its catalog across cell loads; a changed one rebuilds (CRFT-UI-008).
    #[test]
    fn an_unchanged_load_order_reuses_the_catalog() {
        let (mut world, _, _, _) = world_with_bench();
        let builds = |world: &World| world.resource::<CraftingSession>().catalog_builds;
        assert_eq!(builds(&world), 1);
        let mut index = EsmIndex::default();
        index.recipes.insert(RECIPE, CobjRecord { form_id: RECIPE, created_form: IRON_DAGGER, workbench_form: FORGE_KW, components: vec![(IRON_INGOT, 1), (LEATHER, 1)], created_count: 1, ..Default::default() });
        furniture(&mut index, FORGE, FORGE_KW, WorkbenchData::CREATE_OBJECT, SKILL_SMITHING);
        furniture(&mut index, COOKPOT, COOK_KW, WorkbenchData::CREATE_OBJECT, SKILL_NONE);
        for _ in 0..3 {
            install_crafting(&mut world, &index);
        }
        assert_eq!(builds(&world), 1, "three cell loads over the same records build the catalog once");
        index.recipes.get_mut(&RECIPE).unwrap().created_count = 2;
        install_crafting(&mut world, &index);
        assert_eq!(builds(&world), 2, "a changed record rebuilds it");
    }

    /// `craft bench` times the three cases and reports the work behind them; it evaluates nothing while nothing
    /// changes and leaves the inventory as it found it (PRD §8).
    #[test]
    fn the_bench_measurement_reports_work_and_times() {
        let (world, player, forge) = catalog(30, 500);
        let held = rows(&world, player);
        let m = measure(&world, Station::at(forge), 50).unwrap();
        assert_eq!((m.recipes, m.evaluations_per_query, m.catalog_recipes, m.samples), (30, 30, 530, 50));
        assert_eq!(m.idle_evaluations, 0);
        for time in [m.cold, m.change, m.idle] {
            assert!(time.p50_us <= time.p95_us && time.p95_us <= time.max_us && time.max_us > 0.0, "{time:?}");
        }
        assert_eq!(rows(&world, player), held);
    }

    // ── New Vegas recipes (CRFT-DATA-002, CRFT-GATE-001/002) ───────────────

    const CAT_RELOAD: u32 = 0x7001;
    const CAT_CAMP: u32 = 0x7002;
    /// Vanilla recipes with a category all name a sub-category too.
    const SUB_CATEGORY: u32 = 0x7003;
    const BENCH_REF: u32 = 0x9200;
    const REPAIR_CODE: i32 = 39;
    const AV_REPAIR: u32 = 0x4B7;
    const BREAKDOWN: u32 = 0x8001;
    const MAKE_ROUND: u32 = 0x8002;
    const STEAK: u32 = 0x8003;
    const CASE: u32 = 0xA1;
    const POWDER: u32 = 0xA2;
    const PRIMER: u32 = 0xA3;
    const LEAD: u32 = 0xA4;
    const ROUND: u32 = 0xA5;
    const MEAT: u32 = 0xA6;
    const GECKO_STEAK: u32 = 0xA7;

    /// A New Vegas world: a reloading category with a make and a breakdown recipe, a campfire category, and a
    /// player with `repair` Repair standing at a bench.
    fn fnv_world(repair: f32) -> (World, EntityId, EntityId) {
        use byroredux_plugin::esm::records::RcpeRecord;
        let mut world = World::new();
        byroredux_scripting::register(&mut world);
        world.register::<Inventory>();
        world.register::<byroredux_core::ecs::components::ActorValues>();
        world.register::<byroredux_scripting::SceneAliasCandidate>();
        world.insert_resource(byroredux_scripting::MiscStats::default());
        world.insert_resource(byroredux_scripting::ScriptGame(byroredux_plugin::esm::reader::GameKind::Fallout3NV));
        let mut index = EsmIndex::default();
        let rcpe = |form_id: u32, name: &str, category: u32, skill: i32, level: u32, ingredients: Vec<(u32, u32)>, outputs: Vec<(u32, u32)>| RcpeRecord {
            form_id,
            editor_id: name.into(),
            full_name: name.into(),
            skill,
            level,
            category,
            sub_category: SUB_CATEGORY,
            ingredients,
            outputs,
            ..Default::default()
        };
        // The round: 1 case, 12 powder, 1 primer, 31 lead -> 1 round; the breakdown reverses it into four outputs.
        index.recipe_records.insert(MAKE_ROUND, rcpe(MAKE_ROUND, "Recipe127mm", CAT_RELOAD, REPAIR_CODE, 60, vec![(CASE, 1), (POWDER, 12), (PRIMER, 1), (LEAD, 31)], vec![(ROUND, 1)]));
        index.recipe_records.insert(BREAKDOWN, rcpe(BREAKDOWN, "RecipeBreakdown127mm", CAT_RELOAD, REPAIR_CODE, 60, vec![(ROUND, 1)], vec![(CASE, 1), (POWDER, 10), (PRIMER, 1), (LEAD, 28)]));
        index.recipe_records.insert(STEAK, rcpe(STEAK, "RecipeGeckoSteak", CAT_CAMP, -1, 0, vec![(MEAT, 1)], vec![(GECKO_STEAK, 1)]));
        index.recipe_records.insert(0x8009, rcpe(0x8009, "RecipeNoMenu", 0, -1, 0, vec![(MEAT, 1)], vec![(GECKO_STEAK, 1)]));
        index.actor_values.insert(AV_REPAIR, byroredux_plugin::esm::records::AvifRecord { form_id: AV_REPAIR, editor_id: "AVRepair".into(), ..Default::default() });
        byroredux_scripting::install_actor_value_names(&mut world, &index);
        install_crafting(&mut world, &index);
        world.insert_resource(crate::notifications::PlayerNotifications::default());
        let player = world.spawn();
        world.insert(player, Inventory::new());
        world.insert(player, byroredux_core::ecs::components::ActorValues::from_pairs([(AV_REPAIR, repair)]));
        world.insert_resource(PlayerEntity(Some(player)));
        let bench = world.spawn();
        world.insert(bench, byroredux_scripting::SceneAliasCandidate { reference_form_id: BENCH_REF, base_form_id: 0x9201, ..Default::default() });
        (world, player, bench)
    }

    /// Every authored output and quantity of a breakdown arrives, and the recipe is named as the record names
    /// it; a NULL-category recipe is in no menu (CRFT-DATA-002).
    #[test]
    fn a_breakdown_yields_all_four_outputs_and_a_null_category_is_in_no_menu() {
        let (mut world, player, bench) = fnv_world(70.0);
        assert_eq!(world.resource::<CraftingBook>().len(), 3, "the NULL-category recipe is left out");
        give(&mut world, player, ROUND, 2);
        let station = Station::in_category(bench, CAT_RELOAD);
        let line = craft(&world, BREAKDOWN, station).unwrap();
        assert_eq!(line, "Crafted RecipeBreakdown127mm");
        let inventory = world.get::<Inventory>(player).unwrap();
        assert_eq!(
            (inventory.count_of(ROUND), inventory.count_of(CASE), inventory.count_of(POWDER), inventory.count_of(PRIMER), inventory.count_of(LEAD)),
            (1, 1, 10, 1, 28)
        );
        drop(inventory);
        assert_eq!(byroredux_scripting::obscript_more::misc_stat(&world, "Items Crafted"), 1, "one run");
    }

    /// A category lists its own recipes only (CRFT-GATE-001); the bench itself names none.
    #[test]
    fn a_station_lists_its_category() {
        let (world, _player, bench) = fnv_world(70.0);
        let listed = |category: u32| recipes_in(&world, Station::in_category(bench, category)).iter().map(|view| view.form_id).collect::<Vec<_>>();
        assert_eq!(listed(CAT_RELOAD), vec![BREAKDOWN, MAKE_ROUND], "form-id order");
        assert_eq!(listed(CAT_CAMP), vec![STEAK]);
        assert!(recipes_at(&world, bench).is_empty(), "a bench with no keywords and no category offers nothing");
        assert!(craft(&world, STEAK, Station::in_category(bench, CAT_RELOAD)).unwrap_err().contains("does not make"));
    }

    /// Skill and level block a craft and leave the recipe listed; materials block it too; nothing is spent on a
    /// refusal; a condition the player fails hides the recipe (CRFT-GATE-002).
    #[test]
    fn skill_and_materials_block_while_conditions_hide() {
        use byroredux_plugin::esm::records::condition::{ComparisonOp, Condition, ConditionValue};
        let (mut world, player, bench) = fnv_world(30.0);
        for (item, count) in [(CASE, 1), (POWDER, 12), (PRIMER, 1), (LEAD, 31)] {
            give(&mut world, player, item, count);
        }
        let station = Station::in_category(bench, CAT_RELOAD);
        let before = rows(&world, player);
        let listed = recipes_in(&world, station);
        let make = listed.iter().find(|view| view.form_id == MAKE_ROUND).expect("still listed at Repair 30");
        assert!(!make.craftable, "Repair 30 is under the 60 the recipe asks");
        assert!(craft(&world, MAKE_ROUND, station).unwrap_err().contains("you need skill 39 of 60"));
        assert_eq!(rows(&world, player), before, "a skill refusal spends nothing");

        world.get_mut::<byroredux_core::ecs::components::ActorValues>(player).unwrap().set_base(AV_REPAIR, 60.0);
        assert!(recipes_in(&world, station).iter().find(|view| view.form_id == MAKE_ROUND).unwrap().craftable);
        assert!(craft(&world, MAKE_ROUND, station).is_ok());
        assert_eq!(world.get::<Inventory>(player).unwrap().count_of(ROUND), 1);
        assert!(craft(&world, MAKE_ROUND, station).unwrap_err().contains("not enough"), "the materials are gone");

        // A visibility condition the player fails hides the recipe altogether.
        let mut index = EsmIndex::default();
        let mut recipe = byroredux_plugin::esm::records::RcpeRecord { form_id: STEAK, editor_id: "RecipeGeckoSteak".into(), category: CAT_CAMP, sub_category: SUB_CATEGORY, skill: -1, outputs: vec![(GECKO_STEAK, 1)], ..Default::default() };
        // `GetGlobalValue` (74) of a global the load order does not set reads 0, so `== 1` fails.
        recipe.conditions = vec![Condition { function_index: 74, comparator: ComparisonOp::Eq, comparand: ConditionValue::Literal(1.0), param_1: 0x5555, ..Default::default() }];
        index.recipe_records.insert(STEAK, recipe);
        install_crafting(&mut world, &index);
        assert!(recipes_in(&world, Station::in_category(bench, CAT_CAMP)).is_empty(), "hidden, not merely blocked");
    }

    /// The `(item, count, added)` transfers announced to scripts so far.
    fn announced(world: &World, player: EntityId) -> Vec<(u32, u32, bool)> {
        world
            .get::<byroredux_scripting::ItemEventBatch>(player)
            .map(|batch| batch.0.iter().map(|t| (t.item_form_id, t.count, t.added)).collect())
            .unwrap_or_default()
    }

    /// The reloading category with one recipe of `outputs` from one piece of meat, under `sub_category`.
    fn fnv_recipe(sub_category: u32, outputs: Vec<(u32, u32)>, note: Option<u32>) -> (World, EntityId, EntityId) {
        use byroredux_plugin::esm::records::{ItemRecord, RcpeRecord};
        let (mut world, player, bench) = fnv_world(70.0);
        let mut index = EsmIndex::default();
        index.recipe_records.insert(
            STEAK,
            RcpeRecord { form_id: STEAK, editor_id: "RecipeTest".into(), category: CAT_CAMP, sub_category, skill: -1, ingredients: vec![(MEAT, 1)], outputs, ..Default::default() },
        );
        if let Some(form_id) = note {
            index.items.insert(form_id, ItemRecord { form_id, common: Default::default(), kind: ItemKind::Note { note_type: 1, topic_form: 0 } });
        }
        install_crafting(&mut world, &index);
        give(&mut world, player, MEAT, 1);
        (world, player, bench)
    }

    /// A New Vegas craft announces the materials leaving and no arrival, so the output's `OnAdd` does not run
    /// (CRFT-TXN-009); a Skyrim one announces both.
    #[test]
    fn a_new_vegas_output_arrives_without_its_on_add_event() {
        let (world, player, bench) = fnv_recipe(SUB_CATEGORY, vec![(GECKO_STEAK, 2)], None);
        craft(&world, STEAK, Station::in_category(bench, CAT_CAMP)).unwrap();
        assert_eq!(world.get::<Inventory>(player).unwrap().count_of(GECKO_STEAK), 2);
        assert_eq!(announced(&world, player), vec![(MEAT, 1, false)]);

        let (world, player, forge) = stocked(1);
        craft(&world, RECIPE, forge).unwrap();
        assert_eq!(announced(&world, player), vec![(IRON_DAGGER, 1, true), (IRON_INGOT, 1, false), (LEATHER, 1, false)]);
    }

    /// A craft that rolls back after the output was added announces nothing at all (CRFT-TXN-010).
    #[test]
    fn a_rolled_back_craft_announces_no_item_event() {
        let (world, player, forge) = stocked(1);
        let consume = |world: &World| {
            world.query_mut::<Inventory>().unwrap().get_mut(player).unwrap().items.retain(|row| row.base_form_id != LEATHER);
        };
        let before = rows(&world, player);
        let (_, ticket) = preview(&world, RECIPE, forge).unwrap();
        let hooks = Hooks { after_output: Some(&consume), ..Default::default() };
        assert!(confirm_with(&world, ticket, &hooks).unwrap_err().contains("changed while crafting"));
        assert_eq!(rows(&world, player), before, "the output is taken back");
        assert!(announced(&world, player).is_empty());
        assert!(crate::notifications::drain(&world).is_empty());
    }

    /// A recipe that names a category and no sub-category is listed and cannot be crafted (CRFT-GATE-006).
    #[test]
    fn a_recipe_with_no_sub_category_is_listed_and_blocked() {
        let (world, player, bench) = fnv_recipe(0, vec![(GECKO_STEAK, 1)], None);
        let station = Station::in_category(bench, CAT_CAMP);
        let listed = &recipes_in(&world, station)[0];
        assert!(!listed.craftable);
        assert!(listed.blocked.as_deref().is_some_and(|reason| reason.contains("sub-category")));
        assert!(craft(&world, STEAK, station).unwrap_err().contains("sub-category"));
        assert_eq!(world.get::<Inventory>(player).unwrap().count_of(MEAT), 1);
    }

    /// A Note a recipe makes is a note the player holds, which `GetHasNote` answers, and no inventory item
    /// (CRFT-TXN-011).
    #[test]
    fn a_crafted_note_is_held_as_a_note() {
        use byroredux_plugin::esm::records::condition::{ComparisonOp, Condition, ConditionValue};
        const NOTE: u32 = 0x8801;
        let (world, player, bench) = fnv_recipe(SUB_CATEGORY, vec![(NOTE, 1)], Some(NOTE));
        let has_note = Condition { function_index: 382, comparator: ComparisonOp::Eq, comparand: ConditionValue::Literal(1.0), param_1: NOTE, ..Default::default() };
        let answers = || {
            let context = byroredux_scripting::condition::ConditionContext::for_subject(player);
            byroredux_scripting::condition::evaluate(&vec![has_note], &world, &context)
        };
        assert!(!answers());
        craft(&world, STEAK, Station::in_category(bench, CAT_CAMP)).unwrap();
        assert!(answers(), "GetHasNote");
        let inventory = world.get::<Inventory>(player).unwrap();
        assert_eq!((inventory.count_of(NOTE), inventory.count_of(MEAT)), (0, 0));
    }

    // ── Activation: ShowRecipeMenu and the category benches (CRFT-GATE-001) ─

    const BENCH_BASE: u32 = 0x9201;
    const BENCH_SCRIPT: u32 = 0x9300;

    /// `fnv_world` plus an activator base whose script names the reloading category, as `CraftingReloadingBenchRecipesScript`
    /// does (`player.ShowRecipeMenu ReloadingBenchRecipes`), and a placed reference of it.
    fn bench_world() -> (World, EntityId, EntityId) {
        use byroredux_plugin::esm::records::{ActiRecord, RcctRecord, ScriptRecord, ScriptRef};
        let (mut world, player, bench) = fnv_world(70.0);
        let mut index = EsmIndex::default();
        // The recipes again (a rebuild replaces the book), then the categories and the bench.
        let source = world.resource::<CraftingBook>().recipes.clone();
        for recipe in source.iter().filter(|recipe| recipe.name.is_some()) {
            index.recipe_records.insert(
                recipe.form_id,
                byroredux_plugin::esm::records::RcpeRecord {
                    form_id: recipe.form_id,
                    editor_id: recipe.name.clone().unwrap(),
                    full_name: recipe.name.clone().unwrap(),
                    skill: -1,
                    category: recipe.station,
                    sub_category: SUB_CATEGORY,
                    ingredients: recipe.ingredients.clone(),
                    outputs: recipe.outputs().collect(),
                    ..Default::default()
                },
            );
        }
        for (form_id, name, sub) in [(CAT_RELOAD, "ReloadingBenchRecipes", false), (CAT_CAMP, "CampfireRecipes", false), (0x7003, "AmmoSubRecipes", true)] {
            index.recipe_categories.insert(form_id, RcctRecord { form_id, editor_id: name.into(), full_name: String::new(), data: u8::from(sub) });
        }
        index.activators.insert(BENCH_BASE, ActiRecord { form_id: BENCH_BASE, editor_id: "ReloadingBench".into(), script_form_id: BENCH_SCRIPT, ..Default::default() });
        index.scripts.insert(
            BENCH_SCRIPT,
            ScriptRecord { form_id: BENCH_SCRIPT, refs: vec![ScriptRef::Variable(1), ScriptRef::Object(0x7003), ScriptRef::Object(CAT_RELOAD)], ..Default::default() },
        );
        install_crafting(&mut world, &index);
        world.register::<byroredux_core::ecs::components::GlobalTransform>();
        world.insert(bench, byroredux_core::ecs::components::GlobalTransform::default());
        (world, player, bench)
    }

    /// A bench's script names its category: the diagnostic path finds the bench and lists that category, and the
    /// page is headed with the category's name (a sub-category in the script's references is not the menu).
    #[test]
    fn an_activator_whose_script_names_a_category_is_a_station() {
        let (world, _player, bench) = bench_world();
        let book = world.resource::<CraftingBook>();
        assert!(book.is_station_base(BENCH_BASE) && !book.is_bench_base(BENCH_BASE), "a station, but not a keyword bench: the script opens it");
        drop(book);
        assert_eq!(loaded_benches(&world).iter().map(|loaded| loaded.entity).collect::<Vec<_>>(), vec![bench]);
        assert_eq!(recipes_at(&world, bench).iter().map(|view| view.form_id).collect::<Vec<_>>(), vec![BREAKDOWN, MAKE_ROUND]);
        let page = build_snapshot(&world, Station::in_category(bench, CAT_RELOAD));
        assert_eq!(page.bench_name, "Reloading Bench Recipes");
        assert_eq!(page.recipes.len(), 2);
    }

    /// `ShowRecipeMenu <category>` asked by the bench's script opens the page at that bench; a request nothing
    /// owns, or one that is not a recipe menu, is refused.
    #[test]
    fn a_show_recipe_menu_request_opens_the_category_page_at_its_bench() {
        use byroredux_scripting::obscript_more::{MenuRequest, PendingMenus};
        let (mut world, _player, bench) = bench_world();
        world.insert_resource(CraftingRequest::default());
        world.insert_resource(ActiveCrafting::default());
        world.insert_resource(PendingMenus(vec![MenuRequest::coded("recipes", Some(1077), CAT_RELOAD).asked_by(BENCH_REF)]));
        world.insert_resource(crate::systems::script_requests::ScriptRequestLog::default());
        crate::systems::script_requests::script_ui_request_system(&world, 0.0);
        let request = take_crafting_request(&world).expect("the page was requested");
        assert_eq!(request, Station::in_category(bench, CAT_RELOAD));
        begin_crafting(&world, request).unwrap();
        assert_eq!(snapshot(&world).unwrap().recipes.len(), 2);
        assert!(request_category(&world, CAT_RELOAD, 0x1).is_err(), "no loaded reference runs that script");
        assert!(request_category(&world, 0x7003, BENCH_REF).is_err(), "a sub-category is not a menu");
        assert!(request_category(&world, 0xDEAD, BENCH_REF).is_err());
    }
}
