use super::*;
use crate::form_id::LocalFormId;
use std::collections::HashMap;

/// A regular-slots-only load order: slot `i` is `plugins[i]`.
struct Order(Vec<PluginId>);

impl FormIdTranslator for Order {
    fn pair(&self, global: u32) -> Option<FormIdPair> {
        let plugin = *self.0.get((global >> 24) as usize)?;
        Some(FormIdPair { plugin, local: LocalFormId(global & 0x00FF_FFFF) })
    }
    fn global(&self, pair: FormIdPair) -> Option<u32> {
        let slot = self.0.iter().position(|plugin| *plugin == pair.plugin)?;
        Some(((slot as u32) << 24) | pair.local.0)
    }
}

#[derive(Debug, PartialEq, Serialize, Deserialize)]
struct Saved {
    #[serde(with = "crate::stable_form_id")]
    item: u32,
    #[serde(with = "crate::stable_form_id::option")]
    equipped: Option<u32>,
    #[serde(with = "crate::stable_form_id::vec")]
    perks: Vec<u32>,
    #[serde(with = "crate::stable_form_id::map")]
    values: HashMap<u32, f32>,
    count: u32,
}

fn sample() -> Saved {
    Saved {
        item: 0x0200_0800,
        equipped: Some(0x0100_0801),
        perks: vec![0x0000_0010, 0x0100_0802, 0x0200_0803],
        values: HashMap::from([(0x0000_0020, 1.0), (0x0100_0804, 2.0)]),
        count: 0x0100_0000,
    }
}

/// A save made with `ModA.esp` at slot 1 and `ModB.esp` at slot 2 loads into an order where `ModA.esp` is gone and
/// `ModB.esp` moved to slot 1: ModB's forms follow it, ModA's read as absent, the game's are unchanged, and a plain
/// `u32` that is not a FormID is left alone.
#[test]
fn a_save_reads_back_under_a_changed_load_order() {
    let (skyrim, mod_a, mod_b) =
        (PluginId::from_filename("Skyrim.esm"), PluginId::from_filename("ModA.esp"), PluginId::from_filename("ModB.esp"));
    let (json, saved) = with_translator(Rc::new(Order(vec![skyrim, mod_a, mod_b])), || serde_json::to_value(sample()).unwrap());
    assert_eq!(saved.translated, 7);
    assert!(json["item"].is_object(), "a stable identity, not a number: {json}");
    assert_eq!(json["count"], 0x0100_0000, "an unmarked field stays a number");

    let (loaded, report) = with_translator(Rc::new(Order(vec![skyrim, mod_b])), || serde_json::from_value::<Saved>(json).unwrap());
    assert_eq!(loaded.item, 0x0100_0800, "ModB's form follows ModB to slot 1");
    assert_eq!(loaded.equipped, None, "ModA's form is absent");
    assert_eq!(loaded.perks, vec![0x0000_0010, 0x0100_0803]);
    assert_eq!(loaded.values, HashMap::from([(0x0000_0020, 1.0)]));
    assert_eq!(loaded.count, 0x0100_0000);
    assert_eq!(report.absent, BTreeMap::from([(mod_a, 3)]));
}

/// Without a translator the adapters write and read plain numbers, so a unit test's round trip is unchanged; a stable
/// identity read with none installed (a typed preflight) is the null form.
#[test]
fn without_a_translator_the_form_is_the_plain_number() {
    let json = serde_json::to_value(sample()).unwrap();
    assert_eq!(json["item"], 0x0200_0800);
    assert_eq!(serde_json::from_value::<Saved>(json).unwrap(), sample());

    let skyrim = PluginId::from_filename("Skyrim.esm");
    let (json, _) = with_translator(Rc::new(Order(vec![skyrim])), || serde_json::to_value(sample()).unwrap());
    let read = serde_json::from_value::<Saved>(json).unwrap();
    assert_eq!(
        read.perks,
        vec![0x0100_0802, 0x0200_0803],
        "the game's form was written as a pair and reads as absent with no translator; the forms no plugin of that \
         order owns were written as numbers and read back unchanged"
    );
}

/// FormID 0 and a FormID no plugin of the load order owns (an engine-made reference) stay numbers.
#[test]
fn a_form_no_plugin_owns_is_written_as_its_number() {
    let skyrim = PluginId::from_filename("Skyrim.esm");
    let (json, report) = with_translator(Rc::new(Order(vec![skyrim])), || {
        serde_json::to_value(Saved { item: 0, equipped: Some(0xFF00_0001), perks: vec![], values: HashMap::new(), count: 0 })
            .unwrap()
    });
    assert_eq!((json["item"].clone(), json["equipped"].clone()), (serde_json::json!(0), serde_json::json!(0xFF00_0001u32)));
    assert_eq!(report.translated, 0);
}

/// A copy's installed modifications are saved by durable identity (crafting-support PRD CRFT-SAVE-001,
/// CRFT-SAVE-002): the same modification resolves after the plugins around it are reordered, and one whose plugin
/// is gone is dropped, while the rest of the copy's state is kept.
#[cfg(feature = "inspect")]
#[test]
fn an_installed_modification_survives_a_reordered_load_order() {
    use crate::ecs::resources::{ItemInstance, ItemInstancePool};
    let (fallout4, mod_a, mod_b) =
        (PluginId::from_filename("Fallout4.esm"), PluginId::from_filename("ModA.esp"), PluginId::from_filename("ModB.esp"));
    let mut pool = ItemInstancePool::new();
    let id = pool.allocate(ItemInstance { quality: 2, condition: Some(0.5), mods: vec![0x0000_4822, 0x0100_0801, 0x0200_0802] });
    let (json, _) = with_translator(Rc::new(Order(vec![fallout4, mod_a, mod_b])), || serde_json::to_value(&pool).unwrap());

    // The two mods swap places: each modification follows its plugin.
    let (reordered, _) =
        with_translator(Rc::new(Order(vec![fallout4, mod_b, mod_a])), || serde_json::from_value::<ItemInstancePool>(json.clone()).unwrap());
    let instance = reordered.get(id).unwrap();
    assert_eq!(instance.mods, vec![0x0000_4822, 0x0200_0801, 0x0100_0802]);
    assert_eq!((instance.quality, instance.condition), (2, Some(0.5)));

    // ModA is removed: its modification is dropped and the others stay.
    let (without, report) =
        with_translator(Rc::new(Order(vec![fallout4, mod_b])), || serde_json::from_value::<ItemInstancePool>(json).unwrap());
    assert_eq!(without.get(id).unwrap().mods, vec![0x0000_4822, 0x0100_0802]);
    assert_eq!(report.absent, BTreeMap::from([(mod_a, 1)]));
}

/// #7952 — each saved reference read as absent is listed with the column and entity that held it; a form read twice
/// from one place is one entry, and from two places is two; the per-plugin count stays per distinct form.
#[test]
fn an_absent_reference_is_listed_with_where_the_save_held_it() {
    let (skyrim, mod_a) = (PluginId::from_filename("Skyrim.esm"), PluginId::from_filename("ModA.esp"));
    let saved = || Saved { item: 0x0100_0800, equipped: None, perks: vec![], values: HashMap::new(), count: 0 };
    let (json, _) = with_translator(Rc::new(Order(vec![skyrim, mod_a])), || serde_json::to_value(saved()).unwrap());
    let read = |column, entity| {
        let _ = with_source(column, entity, || serde_json::from_value::<Saved>(json.clone()).unwrap());
    };

    let (_, report) = with_translator(Rc::new(Order(vec![skyrim])), || {
        read("Inventory", Some(4));
        read("Inventory", Some(4)); // a second decode pass: not a second entry
        read("Inventory", Some(9));
        read("Quests", None);
        // Outside any source, and after one: the source is restored.
        serde_json::from_value::<Saved>(json.clone()).unwrap();
    });
    let entry = |column, entity| AbsentReference { plugin: mod_a, local: LocalFormId(0x800), column, entity };
    assert_eq!(
        report.absent_references,
        [entry(Some("Inventory"), Some(4)), entry(Some("Inventory"), Some(9)), entry(Some("Quests"), None), entry(None, None)]
    );
    assert_eq!(report.absent_references_unlisted, 0);
    assert_eq!(report.absent, BTreeMap::from([(mod_a, 1)]), "one distinct form, however many places held it");
}

/// The list is bounded, the rest is counted, and the per-plugin count is still exact.
#[test]
fn the_absent_reference_list_is_bounded() {
    let (skyrim, mod_a) = (PluginId::from_filename("Skyrim.esm"), PluginId::from_filename("ModA.esp"));
    let total = ABSENT_REFERENCES_LISTED + 7;
    let perks: Vec<u32> = (0..total as u32).map(|local| 0x0100_0000 | local).collect();
    let (json, _) = with_translator(Rc::new(Order(vec![skyrim, mod_a])), || {
        serde_json::to_value(Saved { item: 0, equipped: None, perks, values: HashMap::new(), count: 0 }).unwrap()
    });
    let (_, report) = with_translator(Rc::new(Order(vec![skyrim])), || {
        with_source("Perks", Some(1), || serde_json::from_value::<Saved>(json).unwrap())
    });
    assert_eq!(report.absent_references.len(), ABSENT_REFERENCES_LISTED);
    assert_eq!(report.absent_references_unlisted, 7);
    assert_eq!(report.absent, BTreeMap::from([(mod_a, total)]));
}

/// With no translation scope, naming a source does nothing and nothing is recorded.
#[test]
fn naming_a_source_outside_a_scope_is_harmless() {
    assert_eq!(with_source("Inventory", Some(1), || 5), 5);
}

/// Two decode passes of one load merge into one report: counts add, the same reference is listed once, and the bound
/// holds across the passes.
#[test]
fn reports_of_two_passes_merge_distinctly_and_within_the_bound() {
    let mod_a = PluginId::from_filename("ModA.esp");
    let reference = |local| AbsentReference { plugin: mod_a, local: LocalFormId(local), column: Some("Inventory"), entity: Some(1) };
    let pass = |locals: std::ops::Range<u32>| TranslationReport {
        translated: 2,
        absent: BTreeMap::from([(mod_a, locals.len())]),
        absent_references: locals.map(reference).collect(),
        absent_references_unlisted: 0,
    };
    let mut merged = pass(0..3);
    merged.merge(pass(2..5));
    assert_eq!((merged.translated, merged.absent[&mod_a]), (4, 6));
    assert_eq!(merged.absent_references, (0..5).map(reference).collect::<Vec<_>>());

    let mut bounded = pass(0..ABSENT_REFERENCES_LISTED as u32);
    bounded.merge(pass(ABSENT_REFERENCES_LISTED as u32 - 1..ABSENT_REFERENCES_LISTED as u32 + 2));
    assert_eq!(bounded.absent_references.len(), ABSENT_REFERENCES_LISTED);
    assert_eq!(bounded.absent_references_unlisted, 2, "the one already listed is not counted again");
}
