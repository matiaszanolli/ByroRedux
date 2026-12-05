//! Preflight's crafting section (crafting-support PRD CRFT-DATA-003, -004, -008, -011): every authored recipe
//! with its identity, winning plugin, recipe status and reason; the authoring form a title writes as a script; the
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
    pub(crate) editor_id: String,
    /// The authoring record: `COBJ` or `RCPE`.
    pub(crate) form: &'static str,
    /// The plugin whose record won.
    pub(crate) plugin: String,
    pub(crate) status: RecipeStatus,
}

/// A form a title authors recipes in that is no record, with why the engine does not take it into the catalog.
pub(crate) struct ScriptForm {
    pub(crate) form: &'static str,
    pub(crate) name: &'static str,
    pub(crate) reason: &'static str,
}

/// The script authoring forms of a title (CRFT-DATA-008). Each is unsupported until a translator takes it.
pub(crate) fn script_forms(game: &str) -> &'static [ScriptForm] {
    const FO3: &[ScriptForm] = &[ScriptForm {
        form: "SCPT",
        name: "scripted workbench",
        reason: "script recipes are not translated into the catalog yet (Phase 2, #7657); the script still runs in the VM",
    }];
    match game {
        "fo3" => FO3,
        _ => &[],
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
        entry("workbench OnActivate / GameMode script commands", "D1", "run by the VM; the transaction takes them over in Phase 2"),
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
        rule(7761, "crafting awards no experience until the amount is sourced (the original does award it); each operation raises the tracked stat named for it"),
        rule(7764, "bench-to-class, swap, removal and other copies follow the crafting design's equipment contract"),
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

/// Records a recipe's result places in the world rather than putting in an inventory (CRFT-NG-001).
const PLACEABLE: &[&[u8; 4]] = &[b"STAT", b"SCOL", b"MSTT", b"FURN", b"ACTI", b"CONT", b"DOOR", b"TERM", b"FLOR", b"FLST", b"PKIN"];

/// Adds to `record_types` the forms [`recipe_entries`] looks up that the merge does not index. A record in a
/// top-level group no parser routes (Starfield's `GBFM`, `AACT`) is defined all the same, so its type is read from
/// the plugin files; without it a recipe naming one reads as naming nothing. Call it before [`recipe_entries`].
/// `paths` are the plugin files in load order, parallel to `order`.
pub(crate) fn index_unrouted_references(index: &mut EsmIndex, order: &LoadOrder, paths: &[String]) -> anyhow::Result<()> {
    let cobj = index.recipes.values().flat_map(|cobj| {
        std::iter::once(cobj.created_form).chain(cobj.components.iter().map(|&(form, _)| form))
    });
    let rcpe = index.recipe_records.values().flat_map(|rcpe| {
        std::iter::once(rcpe.category).chain(rcpe.ingredients.iter().chain(&rcpe.outputs).map(|&(form, _)| form))
    });
    let unknown: HashSet<u32> =
        cobj.chain(rcpe).filter(|&form| form != 0 && !index.record_types.contains_key(&form)).collect();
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

    let mut entries = BTreeMap::new();
    // Skyrim, Fallout 4 and Starfield author `COBJ`; Fallout 3 / New Vegas recipes are `RCPE`.
    if index.game != GameKind::Fallout3NV && index.game != GameKind::Oblivion {
        let stations: HashSet<u32> = book.bench_keywords.values().flatten().copied().collect();
        for cobj in index.recipes.values() {
            let output_type = index.record_types.get(&cobj.created_form);
            let status = if cobj.created_form == 0 {
                RecipeStatus::Invalid("names no created object".to_owned())
            } else if output_type.is_none() {
                missing("the created object", cobj.created_form)
            } else if output_type.is_some_and(|typ| typ == b"OMOD") {
                RecipeStatus::Unsupported("an object modification (a later phase)".to_owned())
            } else if output_type.is_some_and(|typ| PLACEABLE.contains(&typ)) {
                RecipeStatus::Unsupported("places an object, which crafting does not do (CRFT-NG-001)".to_owned())
            } else if index.game != GameKind::Skyrim {
                RecipeStatus::Unsupported("this title's recipes are a later phase".to_owned())
            } else if cobj.workbench_form == 0 {
                RecipeStatus::Invalid("names no bench keyword".to_owned())
            } else if let Some(status) = items(&cobj.components, "the ingredient") {
                status
            } else if !stations.contains(&cobj.workbench_form) {
                RecipeStatus::Invalid(format!("no bench carries keyword {:08X}", cobj.workbench_form))
            } else if let Some(reason) = unmodeled(&cobj.conditions) {
                RecipeStatus::Unsupported(reason)
            } else {
                RecipeStatus::Supported
            };
            entries.insert(cobj.form_id, ("COBJ", cobj.editor_id.clone(), status));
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
        entries.insert(rcpe.form_id, ("RCPE", rcpe.editor_id.clone(), status));
    }
    entries
        .into_iter()
        .map(|(form_id, (form, editor_id, status))| {
            // Nothing is called supported that the translator did not take.
            let status = if status == RecipeStatus::Supported && book.recipe(form_id).is_none() {
                RecipeStatus::Unsupported("the engine does not translate it".to_owned())
            } else {
                status
            };
            RecipeEntry { form_id, editor_id, form, plugin: plugin(form_id), status }
        })
        .collect()
}

/// The printed section: counts per authoring form and status, each reason with an example, every recipe that is
/// not supported, the entry points and the interim rules.
pub(crate) fn report_lines(game: &str, entries: &[RecipeEntry]) -> Vec<String> {
    let mut lines = vec!["crafting:".to_owned()];
    lines.extend(script_forms(game).iter().map(|form| format!("  {} ({}) unsupported: {}", form.form, form.name, form.reason)));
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
            "  {} {:08X} {} ({}): {}: {}",
            entry.form,
            entry.form_id,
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
                "form_id": format!("{:08X}", entry.form_id), "editor_id": entry.editor_id, "form": entry.form,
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
    let scripts: Vec<serde_json::Value> = script_forms(game)
        .iter()
        .map(|form| serde_json::json!({"form": form.form, "name": form.name, "status": "unsupported", "reason": form.reason}))
        .collect();
    serde_json::json!({"recipes": recipes, "script_forms": scripts, "entry_points": points, "interim_rules": rules})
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

    /// A placement recipe and a later title's recipe are unsupported, each with its reason (CRFT-DATA-004,
    /// CRFT-NG-001).
    #[test]
    fn placements_and_later_titles_are_unsupported() {
        let cobj = |form_id, created_form| CobjRecord { form_id, created_form, workbench_form: FORGE_KW, components: vec![(ITEM, 1)], created_count: 1, ..Default::default() };
        let mut skyrim = index(GameKind::Skyrim);
        skyrim.recipes.insert(1, cobj(1, STATIC));
        skyrim.recipes.insert(2, cobj(2, ITEM));
        let entries = recipe_entries(&skyrim, |_| String::new());
        assert!(matches!(status(&entries, 1), RecipeStatus::Unsupported(reason) if reason.contains("CRFT-NG-001")));
        assert!(matches!(status(&entries, 2), RecipeStatus::Invalid(reason) if reason.contains("no bench")));

        let mut fallout4 = index(GameKind::Fallout4);
        fallout4.recipes.insert(1, cobj(1, ITEM));
        let entries = recipe_entries(&fallout4, |_| String::new());
        assert!(matches!(status(&entries, 1), RecipeStatus::Unsupported(reason) if reason.contains("later phase")));
    }

    /// Fallout 3 authors its workbench as a script, so the section lists that form with a status (CRFT-DATA-008).
    #[test]
    fn fallout_3_lists_its_script_authored_form() {
        let lines = report_lines("fo3", &[]).join("\n");
        assert!(lines.contains("SCPT (scripted workbench) unsupported"), "{lines}");
        let json = report_json("fo3", &[]);
        assert_eq!(json["script_forms"][0]["form"], "SCPT");
        assert_eq!(json["script_forms"][0]["status"], "unsupported");
        assert_eq!(report_json("fnv", &[])["script_forms"], serde_json::json!([]));
    }

    /// Every wave's title lists the §6.1 rules that apply to it (CRFT-DATA-011).
    #[test]
    fn each_title_reports_its_interim_rules() {
        let issues = |game| interim_rules(game).iter().map(|rule| rule.issue).collect::<Vec<_>>();
        assert_eq!(issues("skyrim"), vec![7766]);
        assert_eq!(issues("fnv"), vec![7760, 7762]);
        assert_eq!(issues("fo3"), vec![7661]);
        assert_eq!(issues("fo4"), vec![7761, 7764]);
        assert_eq!(issues("starfield"), vec![7763, 7765, 7762]);
        assert!(issues("oblivion").is_empty());
    }
}
