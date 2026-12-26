//! Preflight's crafting section (crafting-support PRD CRFT-DATA-003, -004, -008, -011): every authored recipe
//! (a Fallout 3 workbench-script branch among them) with its identity, winning plugin, recipe status and reason; the
//! ways a script reaches crafting with their disposition (`docs/engine/crafting-corpus.md` §9); and the §6.1 interim
//! rules that apply to the title. Reads records only; no script runs.

use super::*;
use crate::cell_loader::load_order::LoadOrder;
use byroredux_plugin::esm::records::condition::ConditionList;
use std::collections::{BTreeMap, HashSet};

/// What the engine does with one authored recipe.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum RecipeStatus {
    /// It translates, and its station runs it.
    Supported,
    /// Well formed, and the engine does not run it.
    Unsupported(String),
    /// The record cannot name a craft as authored.
    Invalid(String),
}

impl RecipeStatus {
    fn label(&self) -> &'static str {
        match self {
            Self::Supported => "supported",
            Self::Unsupported(_) => "unsupported",
            Self::Invalid(_) => "invalid",
        }
    }

    fn reason(&self) -> &str {
        match self {
            Self::Supported => "",
            Self::Unsupported(reason) | Self::Invalid(reason) => reason,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct RecipeEntry {
    pub(crate) form_id: u32,
    /// A workbench script's button; 0 for a record.
    pub(crate) branch: i32,
    pub(crate) editor_id: String,
    /// The authoring record: `COBJ`, `RCPE`, or `SCPT` for a workbench-script branch.
    pub(crate) form: &'static str,
    /// The plugin whose record won.
    pub(crate) plugin: String,
    pub(crate) status: RecipeStatus,
}

impl RecipeEntry {
    /// The recipe's identity as `craft list` prints it.
    fn id(&self) -> String {
        match self.branch {
            0 => format!("{:08X}", self.form_id),
            branch => format!("{:08X}:{branch}", self.form_id),
        }
    }
}

/// A way a script reaches crafting, with its disposition (legacy-mod-compatibility §3).
pub(crate) struct EntryPoint {
    pub(crate) name: &'static str,
    pub(crate) disposition: &'static str,
    pub(crate) note: &'static str,
}

const fn entry(name: &'static str, disposition: &'static str, note: &'static str) -> EntryPoint {
    EntryPoint { name, disposition, note }
}

/// The script entry points of a title, by preflight's game name (corpus §9).
pub(crate) fn entry_points(game: &str) -> &'static [EntryPoint] {
    const FNV: &[EntryPoint] = &[
        entry("ShowRecipeMenu <category> (alias Craft)", "D1", "opens the category's page at the script's owner"),
        entry("Lutana recipe functions (GetFormRecipes, AddRecipeInputForm, ...)", "D4", "read and edit RCPE data at runtime; not served"),
        entry("JIP GetRecipeMenuCategory, GetRecipeMenuSelection", "D4", "read the open recipe menu; not served"),
        entry("RewardXP", "D1", "hosted by the VM"),
        entry("ModPCSkill", "D5", "not shown to work on Fallout 3 or New Vegas"),
    ];
    const FO3: &[EntryPoint] = &[
        entry("workbench OnActivate / GameMode script commands", "D1", "run by the VM; the crafting transaction makes a recognized branch's exchange"),
        entry("RewardXP", "D1", "hosted by the VM"),
        entry("ModPCSkill", "D5", "not shown to work on Fallout 3 or New Vegas"),
    ];
    const SKYRIM: &[EntryPoint] = &[
        entry("Story Manager Craft Item event (OnStoryCraftItem)", "D1", "raised with the bench and its location"),
        entry("OnStoryCraftItem akCreatedItem", "D5", "the event carries no created item"),
        entry("SKSE ConstructibleObject natives", "D4", "read and edit a COBJ at runtime; not served"),
    ];
    const FO4: &[EntryPoint] = &[
        entry("OnPlayerUseWorkBench", "D5", "not raised; its behaviour is unverified"),
        entry("F4SE ConstructibleObject natives", "D4", "read and edit a COBJ at runtime; not served"),
    ];
    const STARFIELD: &[EntryPoint] = &[entry("script crafting events and natives", "D5", "no readable source documents them")];
    match game {
        "fnv" => FNV,
        "fo3" => FO3,
        "skyrim" => SKYRIM,
        "fo4" => FO4,
        "starfield" => STARFIELD,
        _ => &[],
    }
}

/// A §6.1 interim rule: what the engine does where no documented source settles the behaviour, and the issue
/// that tracks the retail trace.
pub(crate) struct InterimRule {
    pub(crate) rule: &'static str,
    pub(crate) issue: u32,
}

/// The §6.1 rules that apply to a title.
pub(crate) fn interim_rules(game: &str) -> &'static [InterimRule] {
    const fn rule(issue: u32, rule: &'static str) -> InterimRule {
        InterimRule { rule, issue }
    }
    const BATCH: &str = "a batch is one commit, one event and one reward";
    const FNV: &[InterimRule] = &[
        rule(7760, "crafting gives no experience or skill advance; each commit raises Items Crafted once"),
        rule(7762, BATCH),
    ];
    const FO3: &[InterimRule] = &[rule(7661, "a crafted condition above full health is stored as full health")];
    const SKYRIM: &[InterimRule] = &[rule(7766, "crafting at a station whose Uses Skill is not Smithing credits no experience")];
    const FO4: &[InterimRule] = &[
        rule(7761, "a chemistry or cooking craft awards floor(min(base + mult x the summed value of its ingredients, max)) experience from the master's cooking settings, a community-level rule, scaled by Intelligence as a script's reward is; a weapon or armor modification and a settlement build award none until their amount is sourced; each operation raises the tracked stat named for it"),
        rule(7764, "bench-to-class, swap, removal and other copies follow the crafting design's equipment contract"),
        rule(7664, "a component shortfall is met by breaking down whole junk items in inventory order, and the surplus returns loose to the inventory; no workshop stock is drawn"),
    ];
    const STARFIELD: &[InterimRule] = &[
        rule(7763, "a recipe shows its authored cost; perks that scale cost or result are not modeled"),
        rule(7765, "research contribution and equipment change follow the crafting design; no retail trace exists"),
        rule(7762, BATCH),
    ];
    match game {
        "fnv" => FNV,
        "fo3" => FO3,
        "skyrim" => SKYRIM,
        "fo4" => FO4,
        "starfield" => STARFIELD,
        _ => &[],
    }
}

/// Adds to `record_types` the forms [`recipe_entries`] looks up that the merge does not index. A record in a
/// top-level group no parser routes (Starfield's `GBFM`, `AACT`) is defined all the same, so its type is read from
/// the plugin files; without it a recipe naming one reads as naming nothing. Call it before [`recipe_entries`].
/// `paths` are the plugin files in load order, parallel to `order`.
pub(crate) fn index_unrouted_references(index: &mut EsmIndex, order: &LoadOrder, paths: &[String]) -> anyhow::Result<()> {
    let research = index.research_projects.values().flat_map(|project| project.required_items.iter().map(|&(form, _)| form));
    let cobj = index.recipes.values().flat_map(|cobj| {
        std::iter::once(cobj.created_form).chain(cobj.components.iter().map(|&(form, _)| form))
    });
    let rcpe = index.recipe_records.values().flat_map(|rcpe| {
        std::iter::once(rcpe.category).chain(rcpe.ingredients.iter().chain(&rcpe.outputs).map(|&(form, _)| form))
    });
    let unknown: HashSet<u32> =
        cobj.chain(rcpe).chain(research).filter(|&form| form != 0 && !index.record_types.contains_key(&form)).collect();
    if !unknown.is_empty() {
        index.record_types.extend(crate::commands::plugins::unrouted_record_types(order, paths, &unknown)?);
    }
    Ok(())
}

/// Every authored recipe of the load order, in FormID order. `plugin` names the plugin whose record won.
pub(crate) fn recipe_entries(index: &EsmIndex, plugin: impl Fn(u32) -> String) -> Vec<RecipeEntry> {
    let book = CraftingBook::from_index(index);
    // The runtime's own answer to "can this condition be read", against the load order's game and actor values.
    let mut world = World::new();
    byroredux_scripting::register(&mut world);
    byroredux_scripting::install_actor_value_names(&mut world, index);
    let unmodeled = |conditions: &ConditionList| {
        conditions
            .iter()
            .find(|condition| !byroredux_scripting::condition::is_modeled(&world, condition))
            .map(|condition| format!("{} is not modeled", byroredux_scripting::condition::function_label(&world, condition)))
    };
    let present = |form: u32| index.record_types.contains_key(&form);
    let missing = |what: &str, form: u32| RecipeStatus::Invalid(format!("{what} {form:08X} is not in the load order"));
    let items = |rows: &[(u32, u32)], what: &str| {
        rows.iter().find_map(|&(form, count)| {
            if !present(form) {
                Some(missing(what, form))
            } else if count == 0 {
                Some(RecipeStatus::Invalid(format!("{what} {form:08X} has a zero quantity")))
            } else {
                None
            }
        })
    };

    // Fallout 4 and Starfield: a recipe that makes an `OMOD` is a modification (design §8). It is supported when a held weapon or
    // armor can take it: the item class is one a bench modifies, some item of that class has its attach point, the
    // materials resolve, and its conditions can be read. Whether a copy takes it is decided per copy at the bench.
    let modification = |cobj: &byroredux_plugin::esm::records::CobjRecord| -> RecipeStatus {
        let Some(record) = index.object_mods.get(&cobj.created_form) else {
            return RecipeStatus::Invalid(format!("the modification {:08X} has no record data", cobj.created_form));
        };
        if !matches!(&record.form_type, b"WEAP" | b"ARMO") {
            RecipeStatus::Unsupported("modifies a creature or no item class, which no bench installs".to_owned())
        } else if !book.moddable.values().any(|item| item.class == record.form_type && item.slots.contains(&record.attach_point)) {
            RecipeStatus::Invalid(format!("no {} has attach point {:08X}", String::from_utf8_lossy(&record.form_type), record.attach_point))
        } else if let Some(status) = items(&cobj.components, "the ingredient") {
            status
        } else if let Some(&(component, _)) = cobj.components.iter().find(|(form, _)| index.component_scrap_item(*form) == Some(0)) {
            RecipeStatus::Invalid(format!("the component {component:08X} names no scrap item to pay with"))
        } else if let Some(reason) = unmodeled(&cobj.conditions) {
            RecipeStatus::Unsupported(reason)
        } else {
            RecipeStatus::Supported
        }
    };
    let mut entries = BTreeMap::new();
    // Skyrim, Fallout 4 and Starfield author `COBJ`; Fallout 3 / New Vegas recipes are `RCPE`.
    if index.game != GameKind::Fallout3NV && index.game != GameKind::Oblivion {
        let stations: HashSet<u32> = book.bench_keywords.values().flatten().copied().collect();
        for cobj in index.recipes.values() {
            let output_type = index.record_types.get(&cobj.created_form);
            let status = if index.game == GameKind::Fallout76 {
                RecipeStatus::Unsupported("Fallout 76 is out of scope (CRFT-NG-003)".to_owned())
            } else if cobj.created_form == 0 {
                RecipeStatus::Invalid("names no created object".to_owned())
            } else if output_type.is_none() {
                missing("the created object", cobj.created_form)
            } else if output_type.is_some_and(|typ| typ == b"OMOD") {
                match index.game {
                    GameKind::Fallout4 => modification(cobj),
                    GameKind::Starfield if cobj.workbench_form != 0 => modification(cobj),
                    GameKind::Starfield => RecipeStatus::Invalid("names no bench keyword".to_owned()),
                    _ => RecipeStatus::Unsupported("an object modification (a later phase)".to_owned()),
                }
            } else if output_type.is_some_and(|typ| PLACEABLE.contains(&typ)) {
                RecipeStatus::Unsupported("places an object, which crafting does not do (CRFT-NG-001)".to_owned())
            } else if index.game == GameKind::Starfield && !index.items.contains_key(&cobj.created_form) {
                RecipeStatus::Unsupported("makes no inventory item, so it is ship or outpost building (CRFT-NG-001)".to_owned())
            } else if cobj.workbench_form == 0 {
                RecipeStatus::Invalid("names no bench keyword".to_owned())
            } else if let Some(status) = items(&cobj.components, "the ingredient") {
                status
            } else if let Some(&(component, _)) =
                cobj.components.iter().find(|(form, _)| index.component_scrap_item(*form) == Some(0))
            {
                RecipeStatus::Invalid(format!("the component {component:08X} names no scrap item to pay with"))
            } else if !stations.contains(&cobj.workbench_form) {
                RecipeStatus::Invalid(format!("no bench carries keyword {:08X}", cobj.workbench_form))
            } else if let Some(reason) = unmodeled(&cobj.conditions) {
                RecipeStatus::Unsupported(reason)
            } else {
                RecipeStatus::Supported
            };
            entries.insert((cobj.form_id, 0), ("COBJ", cobj.editor_id.clone(), status));
        }
    }
    for rcpe in index.recipe_records.values() {
        let status = if rcpe.category == 0 {
            RecipeStatus::Invalid("its category is NULL, so no menu lists it".to_owned())
        } else if rcpe.outputs.first().is_none_or(|&(item, _)| item == 0) {
            RecipeStatus::Invalid("names no output".to_owned())
        } else if !present(rcpe.category) {
            missing("the category", rcpe.category)
        } else if let Some(status) = items(&rcpe.ingredients, "the ingredient").or_else(|| items(&rcpe.outputs, "the output")) {
            status
        } else if rcpe.sub_category == 0 {
            RecipeStatus::Invalid("its sub-category is NONE: listed, never craftable".to_owned())
        } else if let Some(reason) = unmodeled(&rcpe.conditions) {
            RecipeStatus::Unsupported(reason)
        } else {
            RecipeStatus::Supported
        };
        entries.insert((rcpe.form_id, 0), ("RCPE", rcpe.editor_id.clone(), status));
    }
    // Starfield research projects: a catalog entry at the benches that carry their keyword.
    let stations: HashSet<u32> = book.bench_keywords.values().flatten().copied().collect();
    for project in index.research_projects.values() {
        let status = if project.workbench_keyword == 0 {
            RecipeStatus::Invalid("names no bench keyword".to_owned())
        } else if !stations.contains(&project.workbench_keyword) {
            RecipeStatus::Invalid(format!("no bench carries keyword {:08X}", project.workbench_keyword))
        } else if let Some(status) = items(&project.required_items, "the ingredient") {
            status
        } else if let Some(&missing_project) = project.required_research.iter().find(|form| !index.research_projects.contains_key(form)) {
            missing("the required research", missing_project)
        } else if let Some(reason) = unmodeled(&project.conditions) {
            RecipeStatus::Unsupported(reason)
        } else {
            RecipeStatus::Supported
        };
        entries.insert((project.form_id, 0), ("RSPJ", project.editor_id.clone(), status));
    }
    // Fallout 3's workbench scripts, a row per branch (CRFT-DATA-008). A declined branch keeps its ObScript route.
    for (script, branches) in super::schematics::workbenches(index).scripts {
        let editor_id = index.scripts.get(&script).map(|record| record.editor_id.clone()).unwrap_or_default();
        for (button, branch) in branches {
            let status = match branch {
                Err(reason) => RecipeStatus::Unsupported(format!("{reason}; the script runs it")),
                Ok(schematic) => items(&schematic.ingredients, "the ingredient")
                    .or_else(|| items(&[(schematic.output, 1)], "the output"))
                    .unwrap_or(RecipeStatus::Supported),
            };
            entries.insert((script, button), ("SCPT", editor_id.clone(), status));
        }
    }
    entries
        .into_iter()
        .map(|((form_id, branch), (form, editor_id, status))| {
            // Nothing is called supported that the translator did not take.
            let status = if status == RecipeStatus::Supported && book.branch(form_id, branch).is_none() {
                RecipeStatus::Unsupported("the engine does not translate it".to_owned())
            } else {
                status
            };
            RecipeEntry { form_id, branch, editor_id, form, plugin: plugin(form_id), status }
        })
        .collect()
}

/// The printed section: counts per authoring form and status, each reason with an example, every recipe that is
/// not supported, the entry points and the interim rules.
pub(crate) fn report_lines(game: &str, entries: &[RecipeEntry]) -> Vec<String> {
    let mut lines = vec!["crafting:".to_owned()];
    if entries.is_empty() {
        lines.push(match game {
            "oblivion" => "  no station recipes: effect composition is outside crafting's scope".to_owned(),
            _ => "  no recipe records".to_owned(),
        });
    }
    let mut counts: BTreeMap<(&str, &str), usize> = BTreeMap::new();
    for entry in entries {
        *counts.entry((entry.form, entry.status.label())).or_default() += 1;
    }
    lines.extend(counts.iter().map(|((form, status), count)| format!("  {form} {status}: {count}")));
    lines.extend(entries.iter().filter(|entry| entry.status != RecipeStatus::Supported).map(|entry| {
        format!(
            "  {} {} {} ({}): {}: {}",
            entry.form,
            entry.id(),
            entry.editor_id,
            entry.plugin,
            entry.status.label(),
            entry.status.reason()
        )
    }));
    if !entry_points(game).is_empty() {
        lines.push("  script entry points:".to_owned());
        lines.extend(entry_points(game).iter().map(|point| format!("    {} {}: {}", point.disposition, point.name, point.note)));
    }
    if !interim_rules(game).is_empty() {
        lines.push("  interim rules (no documented source; each awaits a retail trace):".to_owned());
        lines.extend(interim_rules(game).iter().map(|rule| format!("    #{}: {}", rule.issue, rule.rule)));
    }
    lines
}

/// The JSON section: every recipe, supported ones included (CRFT-DATA-003).
pub(crate) fn report_json(game: &str, entries: &[RecipeEntry]) -> serde_json::Value {
    let recipes: Vec<serde_json::Value> = entries
        .iter()
        .map(|entry| {
            serde_json::json!({
                "form_id": format!("{:08X}", entry.form_id), "branch": entry.branch, "editor_id": entry.editor_id, "form": entry.form,
                "plugin": entry.plugin, "status": entry.status.label(), "reason": entry.status.reason(),
            })
        })
        .collect();
    let points: Vec<serde_json::Value> = entry_points(game)
        .iter()
        .map(|point| serde_json::json!({"name": point.name, "disposition": point.disposition, "note": point.note}))
        .collect();
    let rules: Vec<serde_json::Value> =
        interim_rules(game).iter().map(|rule| serde_json::json!({"issue": rule.issue, "rule": rule.rule})).collect();
    serde_json::json!({"recipes": recipes, "entry_points": points, "interim_rules": rules})
}

#[cfg(test)]
mod tests {
    use super::*;
    use byroredux_plugin::esm::records::condition::{ComparisonOp, Condition, ConditionValue};
    use byroredux_plugin::esm::records::{CobjRecord, RcpeRecord};

    const ITEM: u32 = 0x10;
    const BENCH: u32 = 0x20;
    const STATIC: u32 = 0x30;
    const MENU: u32 = 0x40;
    const GROUP: u32 = 0x41;
    const FORGE_KW: u32 = 0x50;

    fn status(entries: &[RecipeEntry], form: u32) -> &RecipeStatus {
        &entries.iter().find(|entry| entry.form_id == form).unwrap().status
    }

    fn index(game: GameKind) -> EsmIndex {
        let mut index = EsmIndex { game, ..Default::default() };
        for (form, typ) in [(ITEM, b"MISC"), (BENCH, b"FURN"), (STATIC, b"STAT"), (MENU, b"RCCT"), (GROUP, b"RCCT")] {
            index.record_types.insert(form, *typ);
        }
        index
    }

    fn unread() -> Vec<Condition> {
        vec![Condition { function_index: 9_999, comparator: ComparisonOp::Eq, comparand: ConditionValue::Literal(1.0), ..Default::default() }]
    }

    /// Each way a New Vegas recipe fails has its own status and reason (CRFT-DATA-004, CRFT-GATE-006).
    #[test]
    fn new_vegas_recipes_carry_a_status_and_reason() {
        let mut index = index(GameKind::Fallout3NV);
        let good = RcpeRecord { category: MENU, sub_category: GROUP, skill: -1, ingredients: vec![(ITEM, 1)], outputs: vec![(ITEM, 1)], ..Default::default() };
        for (form, recipe) in [
            (1, good.clone()),
            (2, RcpeRecord { category: 0, ..good.clone() }),
            (3, RcpeRecord { sub_category: 0, ..good.clone() }),
            (4, RcpeRecord { ingredients: vec![(0x99, 1)], ..good.clone() }),
            (5, RcpeRecord { outputs: Vec::new(), ..good.clone() }),
            (6, RcpeRecord { conditions: unread(), ..good.clone() }),
        ] {
            index.recipe_records.insert(form, RcpeRecord { form_id: form, ..recipe });
        }
        let entries = recipe_entries(&index, |_| "Mod.esp".to_owned());
        assert_eq!(status(&entries, 1), &RecipeStatus::Supported);
        assert!(matches!(status(&entries, 2), RecipeStatus::Invalid(reason) if reason.contains("NULL")));
        assert!(matches!(status(&entries, 3), RecipeStatus::Invalid(reason) if reason.contains("NONE")));
        assert!(matches!(status(&entries, 4), RecipeStatus::Invalid(reason) if reason.contains("00000099")));
        assert!(matches!(status(&entries, 5), RecipeStatus::Invalid(_)));
        assert!(matches!(status(&entries, 6), RecipeStatus::Unsupported(reason) if reason.contains("not modeled")));
        let lines = report_lines("fnv", &entries).join("\n");
        for expected in ["RCPE supported: 1", "RCPE invalid: 4", "RCPE unsupported: 1", "(Mod.esp)", "#7760", "D4 Lutana"] {
            assert!(lines.contains(expected), "{expected} missing from:\n{lines}");
        }
        let json = report_json("fnv", &entries);
        assert_eq!(json["recipes"].as_array().unwrap().len(), 6, "supported recipes are listed too (CRFT-DATA-003)");
        assert!(json["entry_points"].as_array().unwrap().iter().any(|point| point["disposition"] == "D4"));
    }

    /// A placement recipe, a later title's recipe and an out-of-scope title's recipe are unsupported, each with
    /// its reason (CRFT-DATA-004, CRFT-NG-001, CRFT-NG-003).
    #[test]
    fn placements_and_later_titles_are_unsupported() {
        let cobj = |form_id, created_form| CobjRecord { form_id, created_form, workbench_form: FORGE_KW, components: vec![(ITEM, 1)], created_count: 1, ..Default::default() };
        let mut skyrim = index(GameKind::Skyrim);
        skyrim.recipes.insert(1, cobj(1, STATIC));
        skyrim.recipes.insert(2, cobj(2, ITEM));
        let entries = recipe_entries(&skyrim, |_| String::new());
        assert!(matches!(status(&entries, 1), RecipeStatus::Unsupported(reason) if reason.contains("CRFT-NG-001")));
        assert!(matches!(status(&entries, 2), RecipeStatus::Invalid(reason) if reason.contains("no bench")));

        let mut starfield = index(GameKind::Starfield);
        starfield.recipes.insert(1, cobj(1, ITEM));
        let entries = recipe_entries(&starfield, |_| String::new());
        assert!(matches!(status(&entries, 1), RecipeStatus::Unsupported(reason) if reason.contains("CRFT-NG-001")));

        let mut fallout76 = index(GameKind::Fallout76);
        fallout76.recipes.insert(1, cobj(1, ITEM));
        let entries = recipe_entries(&fallout76, |_| String::new());
        assert!(matches!(status(&entries, 1), RecipeStatus::Unsupported(reason) if reason.contains("CRFT-NG-003")));
    }

    /// Starfield: a research project and a weapon modification are catalog entries with a status; a project
    /// naming a missing prerequisite, or a keyword no bench carries, is invalid (CRFT-DATA-004).
    #[test]
    fn starfield_research_and_modifications_carry_a_status() {
        use byroredux_plugin::esm::records::misc::RspjRecord;
        const LAB_KW: u32 = 0x77B0;
        let mut starfield = index(GameKind::Starfield);
        starfield.placed_object_keywords.insert(BENCH, vec![LAB_KW]);
        starfield.workbenches.insert(BENCH, WorkbenchData { bench_type: WorkbenchData::RESEARCH, uses_skill: -1 });
        for (id, keyword, requires) in [(1, LAB_KW, Vec::new()), (2, LAB_KW, vec![0x999]), (3, 0x999, Vec::new())] {
            let project = RspjRecord { form_id: id, workbench_keyword: keyword, required_items: vec![(ITEM, 1)], required_research: requires, ..Default::default() };
            starfield.research_projects.insert(id, project);
        }
        let entries = recipe_entries(&starfield, |_| String::new());
        assert_eq!(status(&entries, 1), &RecipeStatus::Supported);
        assert!(matches!(status(&entries, 2), RecipeStatus::Invalid(reason) if reason.contains("required research")));
        assert!(matches!(status(&entries, 3), RecipeStatus::Invalid(reason) if reason.contains("no bench carries")));
    }

    /// Fallout 4: an item recipe at a stove is supported; a workshop placement and a modification are each
    /// unsupported with their reason; a component with no scrap item, and a bench no furniture opens, are
    /// invalid (CRFT-DATA-004, CRFT-NG-001, CRFT-DATA-009).
    #[test]
    fn fallout_4_recipes_carry_a_status_and_reason() {
        const COMPONENT: u32 = 0x6A00;
        const STOVE_KW: u32 = 0x77A0;
        let mut fallout4 = index(GameKind::Fallout4);
        fallout4.record_types.extend([(COMPONENT, *b"CMPO"), (0x70, *b"OMOD"), (0x71, *b"OMOD"), (0x72, *b"OMOD"), (0x73, *b"WEAP")]);
        // A weapon with one attach point; a modification for it, one for a creature, and one for a slot no weapon has.
        fallout4.items.insert(
            0x73,
            byroredux_plugin::esm::records::ItemRecord {
                form_id: 0x73,
                common: byroredux_plugin::esm::records::common::CommonItemFields { attach_parent_slots: vec![0x900], ..Default::default() },
                kind: byroredux_plugin::esm::records::ItemKind::weapon_stub(1, 0),
            },
        );
        for (omod, form_type, attach_point) in [(0x70, *b"WEAP", 0x900), (0x71, *b"NPC_", 0x900), (0x72, *b"WEAP", 0x901)] {
            fallout4.object_mods.insert(omod, byroredux_plugin::esm::records::ObjectModRecord { form_type, attach_point, ..Default::default() });
        }
        fallout4.placed_object_keywords.insert(BENCH, vec![FORGE_KW]);
        fallout4.workbenches.insert(BENCH, WorkbenchData { bench_type: WorkbenchData::ALCHEMY, uses_skill: -1 });
        fallout4.component_records.insert(COMPONENT, byroredux_plugin::esm::records::ComponentRecord { scrap_item: ITEM, value: 0 });
        let cobj = |form_id, created_form, workbench_form, components: Vec<(u32, u32)>| CobjRecord {
            form_id,
            created_form,
            workbench_form,
            components,
            created_count: 1,
            ..Default::default()
        };
        for recipe in [
            cobj(1, ITEM, FORGE_KW, vec![(COMPONENT, 2), (ITEM, 1)]),
            cobj(2, STATIC, FORGE_KW, vec![(COMPONENT, 2)]),
            cobj(3, 0x70, 0, vec![(COMPONENT, 2)]),
            cobj(4, ITEM, FORGE_KW, vec![(0x80, 1)]),
            cobj(5, ITEM, STOVE_KW, Vec::new()),
            cobj(6, ITEM, FORGE_KW, Vec::new()),
            cobj(7, 0x71, 0, vec![(COMPONENT, 2)]),
            cobj(8, 0x72, 0, vec![(COMPONENT, 2)]),
        ] {
            fallout4.recipes.insert(recipe.form_id, recipe);
        }
        fallout4.record_types.insert(0x80, *b"CMPO");
        fallout4.component_records.insert(0x80, byroredux_plugin::esm::records::ComponentRecord::default());
        let entries = recipe_entries(&fallout4, |_| String::new());
        assert_eq!(status(&entries, 1), &RecipeStatus::Supported);
        assert!(matches!(status(&entries, 2), RecipeStatus::Unsupported(reason) if reason.contains("CRFT-NG-001")));
        assert_eq!(status(&entries, 3), &RecipeStatus::Supported, "a held weapon can take it: no bench keyword is needed");
        assert!(matches!(status(&entries, 7), RecipeStatus::Unsupported(reason) if reason.contains("creature")));
        assert!(matches!(status(&entries, 8), RecipeStatus::Invalid(reason) if reason.contains("attach point")));
        assert!(matches!(status(&entries, 4), RecipeStatus::Invalid(reason) if reason.contains("scrap item")));
        assert!(matches!(status(&entries, 5), RecipeStatus::Invalid(reason) if reason.contains("no bench carries")));
        assert_eq!(status(&entries, 6), &RecipeStatus::Supported, "no component rows is a free recipe");
    }

    /// Every wave's title lists the §6.1 rules that apply to it (CRFT-DATA-011).
    #[test]
    fn each_title_reports_its_interim_rules() {
        let issues = |game| interim_rules(game).iter().map(|rule| rule.issue).collect::<Vec<_>>();
        assert_eq!(issues("skyrim"), vec![7766]);
        assert_eq!(issues("fnv"), vec![7760, 7762]);
        assert_eq!(issues("fo3"), vec![7661]);
        assert_eq!(issues("fo4"), vec![7761, 7764, 7664]);
        assert_eq!(issues("starfield"), vec![7763, 7765, 7762]);
        assert!(issues("oblivion").is_empty());
    }
}
