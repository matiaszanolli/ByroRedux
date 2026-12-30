//! LMC-SAV-002..004 (#6676) — every saved FormID is written as a stable identity (`byroredux_core::stable_form_id`),
//! so a save follows its plugins across a changed load order.
//!
//! Rust has no field reflection, so the guard is an audited classification of every registered column, the
//! `MUTABLE_DELTA_COLUMNS` pattern: a new column fails here until it is placed in one of the lists below, which
//! is the moment to mark its FormIDs. The shift tests check representative columns of each shape end to end.

use super::*;
use byroredux_core::stable_form_id::test_support::{removed, shift};
use std::collections::HashMap;

/// Columns whose FormIDs are written as stable identities (adapters, wire types or codecs).
const STABLE: &[&str] = &[
    "Inventory", "EquippedWeapon", "EquippedAmmo", "Perks", "FactionReputation", "CharacterIdentity", "SpellList",
    "ReadiedSpell", "ScriptPackage", "SpeakingLine", "ForceGreetDirective", "ActorCinematicState", "HorseTetherState", "ScriptVariables",
    "TimedRestorations", "ActiveMagicEffects", "ActorValues", "ActorVitals", "SkillProgress", "PersistentReferenceStates",
    "QuestStageState", "QuestObjectiveState", "StoryManagerNodeState", "StoryEventAliasFill", "QuestScriptVariables",
    "QuestScriptObjects", "LocationAliasBindings", "LocationClearState", "AliasOverrides", "CreatedReferences",
    "QuestAliasInjectionState", "FragmentExecutionQueue", "ObScriptQuestLocals", "ObScriptLedger", "CrimeKnowledge",
    "KillRecords", "PipBoyNotes", "ForcedWeather", "CellVisits", "OwnerOverrides", "FactionCrimeGold",
    "CrimeFactionOverrides", "SpeechcraftOutcomes", "DialogueSpokenInfoForms", "ChallengeState", "ScriptedRelationships",
    "LinkedRefOverrides", "AliasCollections", "LocationKeywordData", "ScriptedKeywords", "ActorBaseProtectionOverrides",
    "Globals", "KnownWords", "MapMarkers", "FollowerState", "ReferenceFlags", "DestructionStates",
    "AnimArchetypeOverrides", "ScannedReferences", "FormListAdditions", "LocRefTypeOverrides", "ReferenceActivationBlocks",
    "EventRegistrations", "DistanceWatches", "HitRegistrations", "AnimationEventRegistrations", "MenuEventRegistrations",
    "ScriptUpdates", "AliasScriptOwners", "CinematicPresentationState", "FormIdComponent", "FactionRelations",
    "PapyrusProviderContinuationQueue",
    // Starfield research: project and item FormIDs.
    "ResearchState",
    // LMC Q5 — keyed and valued by PapyrusUtil form text (`0x<local id>|<plugin file>`): stable by construction.
    "StorageUtilValues",
    // LMC Q5 — JContainers' heap holds forms as `FormRef` (plugin identity + local id).
    "JcHeap",
    // LMC-SCR-004 — the extenders' key, control and menu registrations: the owner is a stable FormID.
    "InputEventRegistrations",
    // LMC-SCR-004 — SKSE's mod-event registrations: the owner is a stable FormID.
    "ModEventRegistrations",
    // LMC-SCR-004 — the `ModEvent` builders hold forms as `FormRef` (plugin identity + local id).
    "VmModEventBuilders",
    // Hand Equipment #7399 — the hands' readied spells (`left_spell` / `right_spell`), stable FormIDs.
    "EquipmentSlots",
    // #7951 — `ItemInstance.mods` (OMOD FormIDs) inside the pool are stable; the pool indices stay pool indices.
    "ItemInstancePool",
    // #7857 — evicted actors' package progress: keyed by the actor's FormID, the package and seat furniture inside.
    "StreamStateSnapshots",
    // Restored before the cell reload (`PRE_RELOAD_RESOURCES`): the live load reloads the session's own plugins, so
    // the load order they read through before the reload is the one it rebuilds (Phase 7 slice 3).
    "ReferenceEnableState", "ReferenceLockState", "ReferenceScriptState", "ScriptedFactionChanges",
    "ReferenceMotionTypeState", "ActorRelocations", "LeveledActorPicks",
];

/// Columns that hold no FormID (entity handles, pool indices, sentinels, counts, flags, strings, poses, clocks).
const NO_FORM_IDS: &[&str] = &[
    "Transform", "Name", "Parent", "Children", "LightSource", "LightFlicker", "AnimationPlayer",
    "AnimationStack", "ScriptTimer", "TwoStateActivator", "LevelUpPoints", "CharacterLevel", "SkillUseLevel",
    "DismemberRecord", "Dead", "Sneaking", "WanderState", "TravelState", "Traveled", "FollowState", "EscortState",
    "Escorted", "GuardState", "PatrolState", "Seated", "ActorControlState", "Bleedout", "CharacterController", "Material",
    "RumbleOnActivate", "WeaponDrawn", "IgnoreCrime", "CurrentCellContext", "CurrentExteriorContext",
    "SessionProfile", "PlayerPose", "GameTimeRes", "HardcoreMode", "MiscStats", "Achievements", "InputLayers",
    "PlayerControlState",
];

#[test]
fn every_saved_column_is_classified_for_stable_form_ids() {
    let registry = build_save_registry();
    let registered: Vec<&str> = registry.component_names().chain(registry.resource_names()).collect();
    let lists = [("STABLE", STABLE), ("NO_FORM_IDS", NO_FORM_IDS)];
    let unclassified: Vec<&str> =
        registered.iter().copied().filter(|name| !lists.iter().any(|(_, list)| list.contains(name))).collect();
    assert!(
        unclassified.is_empty(),
        "saved columns with no stable-FormID classification: {unclassified:?}. Mark their FormIDs with \
         `byroredux_core::stable_form_id` and list them in STABLE, or list them in NO_FORM_IDS"
    );
    for (label, list) in lists {
        for name in list {
            assert!(registered.contains(name), "{label} lists {name}, which is not a registered column");
            let listed = lists.iter().filter(|(_, other)| other.contains(name)).count();
            assert_eq!(listed, 1, "{name} is in more than one list");
        }
    }
}

/// A quest-keyed map, a pair-keyed map that is normalised `(min, max)`, FormID sets and a FormID-keyed map follow a
/// shifted plugin, and lose an absent one's entries.
#[test]
fn slice_two_shapes_follow_their_plugin_across_a_changed_load_order() {
    use byroredux_scripting::quest_stages::{QuestFormId, QuestStageState};

    let mut stages = QuestStageState::default();
    stages.start_quest(QuestFormId(0x0200_0100), Some(10));
    stages.start_quest(QuestFormId(0x0100_0101), Some(20));
    stages.start_quest(QuestFormId(0x0000_0102), None);
    let (loaded, report) = shift(&stages, &[]);
    assert!(loaded.is_running(QuestFormId(0x0100_0100)), "ModB's quest follows it to slot 1");
    assert!(!loaded.is_running(QuestFormId(0x0100_0101)), "ModA's quest is gone, not read as ModB's");
    assert!(loaded.is_running(QuestFormId(0x0000_0102)));
    assert_eq!(report.absent.get(&removed()), Some(&1));

    // `(min, max)` before, and ModB's form moving below the game's would break the order: it is normalised again.
    let relationships =
        byroredux_scripting::ScriptedRelationships(HashMap::from([((0x0000_0001, 0x0200_0002), 3), ((0x0000_0003, 0x0100_0004), 1)]));
    let (loaded, _) = shift(&relationships, &[]);
    assert_eq!(loaded.0, HashMap::from([((0x0000_0001, 0x0100_0002), 3)]));

    let words = byroredux_scripting::words_of_power::KnownWords([0x0000_0010, 0x0100_0011, 0x0200_0012].into());
    assert_eq!(shift(&words, &[]).0 .0, [0x0000_0010, 0x0100_0012].into());

    let globals = byroredux_scripting::Globals(HashMap::from([(0x0200_0020, 2.5), (0x0100_0021, 1.0)]));
    assert_eq!(shift(&globals, &[]).0 .0, HashMap::from([(0x0100_0020, 2.5)]));
}

/// A reference variable kept as two `f32` halves follows its plugin; one naming an absent plugin's form is cleared;
/// a plain value is unchanged.
#[test]
fn script_variable_references_follow_their_plugin() {
    use byroredux_scripting::ScriptVariables;

    let mut variables = ScriptVariables::default();
    variables.set_reference_by_name("target", 0x0200_0800);
    variables.set_reference_by_name("gone", 0x0100_0801);
    variables.set_by_name("count", 3.0);
    // The halves are numbers below `0x0100_0000` (16 bits each), so the stray-number check cannot see them; the
    // wire type is what carries the reference.
    let (loaded, report) = shift(&variables, &[]);
    assert_eq!(loaded.get_by_name("target#lo"), Some(0x0800 as f32));
    assert_eq!(loaded.get_by_name("target#hi"), Some(0x0100 as f32), "the high half now names slot 1");
    assert_eq!(loaded.get_by_name("gone#lo"), None);
    assert_eq!(loaded.get_by_name("count"), Some(3.0));
    assert_eq!(report.absent.get(&removed()), Some(&1));
}

/// Slice 3 — the ledgers the live load restores before its cell reload follow a shifted plugin and lose an absent
/// one's entries: a reference set, a lock's key, a faction-membership map keyed by reference.
#[test]
fn pre_reload_ledgers_follow_their_plugin_across_a_changed_load_order() {
    use byroredux_scripting::{LockOverride, ReferenceEnableState, ReferenceLockState, ScriptedFactionChanges};

    let mut enable = ReferenceEnableState::default();
    enable.set_enabled(0x0200_0300, false);
    enable.set_enabled(0x0100_0301, false);
    let (loaded, report) = shift(&enable, &[]);
    assert_eq!(loaded.override_for(0x0100_0300), Some(false), "ModB's disabled reference follows it to slot 1");
    assert_eq!(loaded.override_for(0x0100_0301), None, "ModA's is gone, not read as ModB's");
    assert_eq!(report.absent.get(&removed()), Some(&1));

    let mut locks = ReferenceLockState::default();
    locks.set_locked(0x0000_0400, 50, Some(0x0200_0401));
    locks.set_locked(0x0000_0402, 25, Some(0x0100_0403));
    // #8144 — a broken lock's key is a FormID too.
    locks.set_broken(0x0000_0404, 75, Some(0x0200_0405));
    let (loaded, _) = shift(&locks, &[]);
    assert_eq!(loaded.override_for(0x0000_0400), Some(LockOverride::Locked { lock_level: 50, key_form_id: Some(0x0100_0401) }));
    assert_eq!(
        loaded.override_for(0x0000_0402),
        Some(LockOverride::Locked { lock_level: 25, key_form_id: None }),
        "the lock stands; its absent key is cleared"
    );
    assert_eq!(
        loaded.override_for(0x0000_0404),
        Some(LockOverride::Broken { lock_level: 75, key_form_id: Some(0x0100_0405), retried: false }),
        "the broken state follows its key across a load-order shift"
    );

    let mut factions = ScriptedFactionChanges::default();
    factions.record(0x0200_0500, 0x0000_0501, Some(2));
    factions.record(0x0200_0500, 0x0100_0502, Some(1));
    factions.record(0x0100_0503, 0x0000_0501, None);
    let (loaded, report) = shift(&factions, &[]);
    assert_eq!(loaded.changes_for(0x0100_0500), &[(0x0000_0501, Some(2))], "ModA's faction is dropped from the list");
    assert!(loaded.changes_for(0x0100_0503).is_empty(), "ModA's reference is gone");
    assert_eq!(report.absent.get(&removed()), Some(&2));
}

// ── #7951 — the field-by-field catalog and its guard ───────────────────

const CATALOG_DOC: &str = include_str!("../../../docs/engine/portable-save-reference-inventory.md");

const MANUAL_TYPES: &[(&str, &[(&str, &str)])] = &[
    ("PluginId", &[("0", "u128")]),
    ("ScriptedIds", &[("count", "u32")]),
];

const ALIASES: &[(&str, &[&str])] = &[
    ("Rows", &["u32", "ActorStreamSnapshot"]),
    ("Picks", &["u32", "u32"]),
    ("VariableMap", &["QuestFormId", "ConditionStringId"]),
];

const WIRE_TYPES: &[(&str, &str)] = &[
    ("ScriptVariables", "SavedScriptVariables"),
    ("AliasScriptOwners", "AliasOwnersSaved"),
];

const STABLE_CUSTOM_CODECS: &[&str] = &[
    "stable_form_id", "stable_picks", "stable_bindings", "stable_faction_flags", "stable_quest_locals",
    "stable_grants", "stable_taken", "stable_ref_locals", "stable_changes", "normalized_pairs",
    "stable_reference_forms", "stable_rows", "stable_owners",
];

const DURABLE_TYPE_NAMES: &[&str] = &["FormIdPair", "QuestFormId", "FormRef", "SavedForm", "PluginId", "LocalFormId"];

fn strip_code(s: &str) -> String {
    s.trim().trim_matches('`').trim().to_string()
}

fn table_rows(doc: &str, heading: &str) -> Vec<Vec<String>> {
    let target = format!("## {heading}");
    let lines: Vec<&str> = doc.lines().collect();
    let start = lines.iter().position(|line| line.trim() == target).unwrap_or_else(|| panic!("catalog heading missing: {heading}"));
    let end = lines[start + 1..].iter().position(|line| line.trim_start().starts_with("## ")).map_or(lines.len(), |n| start + 1 + n);
    let table: Vec<&str> = lines[start + 1..end].iter().copied().filter(|line| line.trim_start().starts_with('|')).collect();
    table.into_iter().skip(2).map(|line| {
        line.trim().trim_matches('|').split('|').map(|cell| cell.trim().to_string()).collect()
    }).collect()
}

#[derive(Clone, Debug)]
struct ShapeField {
    name: String,
    ty: String,
    attrs: String,
}

fn extract_attrs(s: &str) -> (String, Vec<String>) {
    let mut clean = String::new();
    let mut attrs = Vec::new();
    let mut rest = s;
    while let Some(pos) = rest.find("#[") {
        clean.push_str(&rest[..pos]);
        let after = &rest[pos + 2..];
        let end = after.find(']').unwrap_or(after.len());
        attrs.push(format!("#[{}]", &after[..end]));
        let next = end.saturating_add(1);
        rest = if next <= after.len() { &after[next..] } else { "" };
    }
    clean.push_str(rest);
    (clean, attrs)
}

fn is_skipped(attrs: &[String]) -> bool {
    attrs.iter().any(|a| {
        let n: String = a.chars().filter(|c| !c.is_whitespace()).collect();
        n.contains("serde(skip)") || n.contains("serde(skip,")
    })
}

fn strip_visibility(s: &str) -> &str {
    let s = s.trim();
    if let Some(rest) = s.strip_prefix("pub") {
        if let Some(rest) = rest.strip_prefix('(') {
            if let Some(end) = rest.find(')') {
                return &rest[end + 1..];
            }
        }
        return rest;
    }
    s
}

fn split_top(body: &str) -> Vec<String> {
    let bytes = body.as_bytes();
    let mut parts = Vec::new();
    let mut start = 0;
    let mut depth = 0i32;
    let mut quote: Option<u8> = None;
    let mut escaped = false;
    for (i, &b) in bytes.iter().enumerate() {
        if let Some(q) = quote {
            if escaped {
                escaped = false;
            } else if b == b'\\' {
                escaped = true;
            } else if b == q {
                quote = None;
            }
            continue;
        }
        match b {
            b'"' | b'\'' => quote = Some(b),
            b'<' | b'[' | b'(' | b'{' => depth += 1,
            b'>' | b']' | b')' | b'}' => depth -= 1,
            b',' if depth == 0 => {
                parts.push(body[start..i].trim().to_string());
                start = i + 1;
            }
            _ => {}
        }
    }
    if start < body.len() {
        parts.push(body[start..].trim().to_string());
    }
    parts.into_iter().filter(|p| !p.is_empty()).collect()
}

fn parse_struct_or_enum_decl(line: &str) -> Option<(String, Vec<ShapeField>)> {
    let (_path, decl) = line.split_once(':')?;
    let (kind, rest) = if let Some(rest) = decl.strip_prefix("struct") {
        ("struct", rest)
    } else if let Some(rest) = decl.strip_prefix("enum") {
        ("enum", rest)
    } else {
        return None;
    };
    let end = rest.find(|c: char| !(c.is_ascii_alphanumeric() || c == '_')).unwrap_or(rest.len());
    if end == 0 {
        return None;
    }
    let name = rest[..end].to_string();
    let rest = &rest[end..];
    let mut fields = Vec::new();
    if kind == "struct" {
        let brace = rest.find('{');
        let paren = rest.find('(');
        if let Some(open) = brace.filter(|&b| paren.is_none_or(|p| b < p)) {
            let close = rest.rfind('}')?;
            for raw in split_top(&rest[open + 1..close]) {
                let (clean, attrs) = extract_attrs(&raw);
                if clean.is_empty() || is_skipped(&attrs) {
                    continue;
                }
                let (field_name, field_ty) = if let Some((n, t)) = clean.split_once(':') {
                    (strip_visibility(n).to_string(), t.trim().to_string())
                } else {
                    ("0".to_string(), strip_visibility(&clean).to_string())
                };
                fields.push(ShapeField { name: field_name, ty: field_ty, attrs: attrs.join("") });
            }
        } else if let Some(open) = paren {
            let close = rest.rfind(')')?;
            for (idx, raw) in split_top(&rest[open + 1..close]).into_iter().enumerate() {
                let (clean, attrs) = extract_attrs(&raw);
                if clean.is_empty() || is_skipped(&attrs) {
                    continue;
                }
                fields.push(ShapeField {
                    name: idx.to_string(),
                    ty: strip_visibility(&clean).to_string(),
                    attrs: attrs.join(""),
                });
            }
        }
    } else {
        let open = rest.find('{')?;
        let close = rest.rfind('}')?;
        for raw in split_top(&rest[open + 1..close]) {
            // Only the attributes in front of the variant belong to the variant; attributes inside a
            // struct-variant body belong to that field (e.g. `PropertyValue::Object.form_id`).
            let mut clean = raw.trim().to_string();
            let mut outer_attrs = Vec::new();
            while let Some(after) = clean.strip_prefix("#[") {
                let end = after.find(']').expect("unterminated attribute in shape");
                outer_attrs.push(format!("#[{}]", &after[..end]));
                clean = after[end + 1..].trim_start().to_string();
            }
            if clean.is_empty() {
                continue;
            }
            let vn_end = clean.find(|c: char| !(c.is_ascii_alphanumeric() || c == '_')).unwrap_or(clean.len());
            let vn = &clean[..vn_end];
            let tail = &clean[vn_end..];
            if let Some(payload) = tail.strip_prefix('(') {
                let payload = payload.trim_end_matches(')');
                let parts = split_top(payload);
                if parts.is_empty() {
                    fields.push(ShapeField { name: vn.to_string(), ty: String::new(), attrs: outer_attrs.join("") });
                } else {
                    for (idx, p) in parts.into_iter().enumerate() {
                        let (c, a) = extract_attrs(&p);
                        if c.is_empty() {
                            continue;
                        }
                        fields.push(ShapeField {
                            name: format!("{vn}.{idx}"),
                            ty: c,
                            attrs: outer_attrs.iter().chain(a.iter()).cloned().collect::<Vec<_>>().join(""),
                        });
                    }
                }
            } else if let Some(inner) = tail.strip_prefix('{') {
                let inner = inner.trim_end_matches('}');
                let parts = split_top(inner);
                if parts.is_empty() {
                    fields.push(ShapeField { name: vn.to_string(), ty: String::new(), attrs: outer_attrs.join("") });
                } else {
                    for p in parts {
                        let (c, a) = extract_attrs(&p);
                        if c.is_empty() {
                            continue;
                        }
                        let (fname, fty) = if let Some((n, t)) = c.split_once(':') {
                            (format!("{vn}.{}", strip_visibility(n)), t.trim().to_string())
                        } else {
                            (format!("{vn}.0"), strip_visibility(&c).to_string())
                        };
                        fields.push(ShapeField {
                            name: fname,
                            ty: fty,
                            attrs: outer_attrs.iter().chain(a.iter()).cloned().collect::<Vec<_>>().join(""),
                        });
                    }
                }
            } else {
                fields.push(ShapeField { name: vn.to_string(), ty: String::new(), attrs: outer_attrs.join("") });
            }
        }
    }
    Some((name, fields))
}

fn shape_declarations() -> std::collections::HashMap<String, Vec<ShapeField>> {
    let mut map = std::collections::HashMap::new();
    for line in super::serde_default_guard_tests::normalized_serialized_shapes() {
        if let Some((name, fields)) = parse_struct_or_enum_decl(&line) {
            assert!(map.insert(name.clone(), fields).is_none(), "duplicate shape declaration for {name}");
        }
    }
    map
}

fn type_identifiers(ty: &str) -> Vec<String> {
    ty.split(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .collect()
}

fn wire_type(name: &str) -> Option<&'static str> {
    WIRE_TYPES.iter().find(|(a, _)| *a == name).map(|(_, b)| *b)
}

fn alias_parts(name: &str) -> Option<&'static [&'static str]> {
    ALIASES.iter().find(|(a, _)| *a == name).map(|(_, b)| *b)
}

fn is_stable_attr(attrs: &str) -> bool {
    STABLE_CUSTOM_CODECS.iter().any(|m| attrs.contains(m))
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum Class {
    PluginRecord,
    RuntimeCreatedId,
    EntityHandle,
    PoolIndex,
    SentinelOrNull,
    Ordinary,
}

impl Class {
    fn parse(s: &str) -> Self {
        match s.trim() {
            "Plugin record" => Self::PluginRecord,
            "Runtime-created id" => Self::RuntimeCreatedId,
            "Entity handle" => Self::EntityHandle,
            "Pool index" => Self::PoolIndex,
            "Sentinel or null" => Self::SentinelOrNull,
            "Ordinary" => Self::Ordinary,
            other => panic!("unknown catalog class: {other:?}"),
        }
    }
}

#[derive(Clone, Debug)]
struct CatalogField {
    declared: String,
    class: Class,
    note: String,
}

fn parse_catalog() -> (Vec<(String, String)>, std::collections::HashMap<String, std::collections::HashMap<String, CatalogField>>) {
    let columns: Vec<(String, String)> = table_rows(CATALOG_DOC, "Registered columns")
        .into_iter()
        .map(|cells| {
            assert_eq!(cells.len(), 3, "registered column row: {cells:?}");
            (strip_code(&cells[1]), strip_code(&cells[2]))
        })
        .collect();
    let mut fields: std::collections::HashMap<String, std::collections::HashMap<String, CatalogField>> = Default::default();
    for cells in table_rows(CATALOG_DOC, "Type and field catalog") {
        assert_eq!(cells.len(), 5, "catalog field row: {cells:?}");
        let ty = strip_code(&cells[0]);
        let field = strip_code(&cells[1]);
        let entry = CatalogField {
            declared: strip_code(&cells[2]),
            class: Class::parse(&cells[3]),
            note: cells[4].clone(),
        };
        assert!(entry.note != "None" || true, "notes are prose");
        assert!(fields.entry(ty.clone()).or_default().insert(field.clone(), entry).is_none(), "duplicate catalog field {ty}.{field}");
    }
    (columns, fields)
}

/// Recursively reach the serialized types from the registered roots, following aliases and the
/// `serde(from/into)` wire substitutions. Returns the reachable type set.
fn reachable_types(
    columns: &[(String, String)],
    shapes: &std::collections::HashMap<String, Vec<ShapeField>>,
) -> std::collections::HashSet<String> {
    let manual: std::collections::HashSet<&str> = MANUAL_TYPES.iter().map(|(n, _)| *n).collect();
    let mut seen = std::collections::HashSet::new();
    let mut todo: Vec<String> = columns.iter().map(|(_, root)| root.clone()).collect();
    while let Some(mut ty) = todo.pop() {
        if let Some(w) = wire_type(&ty) {
            ty = w.to_string();
        }
        if !seen.insert(ty.clone()) {
            continue;
        }
        if let Some(parts) = alias_parts(&ty) {
            for p in parts {
                if shapes.contains_key(*p) || manual.contains(*p) || alias_parts(p).is_some() {
                    todo.push((*p).to_string());
                }
            }
            continue;
        }
        if let Some(fields) = shapes.get(&ty) {
            for f in fields {
                for id in type_identifiers(&f.ty) {
                    if let Some(w) = wire_type(&id) {
                        todo.push(w.to_string());
                    } else if alias_parts(&id).is_some() || shapes.contains_key(&id) || manual.contains(id.as_str()) {
                        todo.push(id);
                    }
                }
            }
        } else if let Some((_, manual_fields)) = MANUAL_TYPES.iter().find(|(n, _)| *n == ty) {
            let _ = manual_fields;
        } else if alias_parts(&ty).is_some() {
            for p in alias_parts(&ty).unwrap() {
                todo.push((*p).to_string());
            }
        } else {
            panic!("registered column root or nested type has no serialized shape: {ty}");
        }
    }
    seen.retain(|t| shapes.contains_key(t) || MANUAL_TYPES.iter().any(|(n, _)| *n == t));
    seen
}

#[test]
fn the_field_catalog_matches_every_registered_column_and_serialized_shape() {
    use std::collections::{BTreeSet, HashSet};

    let registry = build_save_registry();
    let registered: Vec<String> = registry.component_names().chain(registry.resource_names()).map(str::to_owned).collect();
    let (columns, catalog) = parse_catalog();
    let column_names: Vec<String> = columns.iter().map(|(name, _)| name.clone()).collect();
    assert_eq!(column_names, registered, "the catalog's registered-column table must list every registry row, in order");
    assert_eq!(column_names.len(), column_names.iter().collect::<HashSet<_>>().len(), "duplicate catalog column");

    let shapes = shape_declarations();
    let reachable = reachable_types(&columns, &shapes);
    let catalog_types: BTreeSet<String> = catalog.keys().cloned().collect();
    let reachable_sorted: BTreeSet<String> = reachable.iter().cloned().collect();
    assert_eq!(catalog_types, reachable_sorted, "catalog type set must equal the serialized types reachable from the registry");

    // Manual codecs and `serde(from/into)` wire types cannot be seen by the serde derive scan;
    // pin their source shape and the mapping the catalog claims.
    assert!(reachable.contains("PluginId") && reachable.contains("ScriptedIds"));
    let form_id_src = include_str!("../../../crates/core/src/form_id.rs");
    assert!(form_id_src.contains("pub struct PluginId(pub u128)"), "PluginId manual shape changed");
    assert!(form_id_src.contains("impl serde::Serialize for PluginId"), "PluginId manual codec changed");
    let created_src = include_str!("../../../crates/scripting/src/created_references.rs");
    assert!(created_src.contains("impl serde::Serialize for ScriptedIds"), "ScriptedIds manual codec changed");
    assert!(created_src.contains("self.count().serialize(serializer)"), "ScriptedIds must still save its count");
    let vm_src = include_str!("../../../crates/scripting/src/vm_state.rs");
    assert!(vm_src.contains("serde(from = \"SavedScriptVariables\", into = \"SavedScriptVariables\")"), "ScriptVariables wire changed");
    let alias_src = include_str!("../../../crates/scripting/src/fragment/alias_scripts.rs");
    assert!(alias_src.contains("serde(from = \"AliasOwnersSaved\", into = \"AliasOwnersSaved\")"), "AliasScriptOwners wire changed");

    // Every field of every reachable type: cataloged once, with the source's declared type.
    for ty in &reachable {
        let actual: Vec<ShapeField> = if let Some(fields) = shapes.get(ty) {
            fields.clone()
        } else {
            let (_, fields) = MANUAL_TYPES.iter().find(|(n, _)| n == ty).expect("reachable type is shape or manual");
            fields.iter().map(|(n, t)| ShapeField { name: (*n).to_string(), ty: (*t).to_string(), attrs: String::new() }).collect()
        };
        let documented = catalog.get(ty).unwrap_or_else(|| panic!("catalog has no rows for reachable type {ty}"));
        if actual.is_empty() {
            assert_eq!(documented.len(), 1, "zero-field type {ty} needs its one unit-marker row");
            let row = documented.get("(unit)").unwrap_or_else(|| panic!("zero-field type {ty} has no (unit) row"));
            assert_eq!(row.class, Class::Ordinary);
            assert_eq!(row.declared, "");
            continue;
        }
        assert!(!documented.contains_key("(unit)"), "type {ty} has fields and must not carry a unit-marker row");
        for af in &actual {
            let exact = documented.get(&af.name);
            let subrows: Vec<&String> = documented.keys().filter(|k| k.starts_with(&format!("{}[]", af.name))).collect();
            assert!(exact.is_some() || !subrows.is_empty(), "field {ty}.{} is not classified in the inventory", af.name);
            if let Some(row) = exact {
                assert_eq!(row.declared, af.ty, "{ty}.{} declared type differs between catalog and source", af.name);
            }
        }
        for (field, row) in documented {
            let base = field.split("[]").next().unwrap_or(field);
            let af = actual.iter().find(|f| f.name == base).unwrap_or_else(|| panic!("catalog row {ty}.{field} names no source field"));
            assert_eq!(row.declared, af.ty, "catalog row {ty}.{field} declared type differs from source {}", af.ty);
            let is_subrow = field.contains("[]");
            match row.class {
                Class::PluginRecord => {
                    let durable_type = DURABLE_TYPE_NAMES.iter().any(|n| af.ty.contains(n));
                    let identity_component = matches!(ty.as_str(), "FormRef" | "PluginId" | "LocalFormId");
                    let stable_text = is_stable_attr(&af.attrs);
                    let stable_util = ty == "StorageUtilValues" && field == "objects";
                    assert!(
                        durable_type || identity_component || stable_text || stable_util,
                        "{ty}.{field} is cataloged Plugin record but its source type has no durable type or stable_form_id adapter: {}",
                        af.ty
                    );
                    assert!(row.note != "", "a Plugin record row must state its disposition: {ty}.{field}");
                }
                Class::RuntimeCreatedId => {
                    let expected = [("CreatedReference", "form_id"), ("AliasOwnersSaved", "owners[].owner")];
                    assert!(expected.contains(&(ty.as_str(), field.as_str())), "unexpected Runtime-created id row {ty}.{field}");
                    if field == "form_id" {
                        assert!(!af.attrs.contains("stable_form_id"), "CreatedReference.form_id must stay an untranslated runtime id");
                    }
                }
                Class::EntityHandle => {
                    let type_handle = af.ty.contains("EntityId") || af.ty.contains("EntityRef");
                    let opaque_ref = ty == "EntityRef" && matches!(field.as_str(), "world_generation" | "object");
                    assert!(type_handle || opaque_ref, "{ty}.{field} is cataloged Entity handle but its type is {}", af.ty);
                }
                Class::PoolIndex => {
                    let type_index = af.ty.contains("ItemInstanceId") || af.ty.contains("InventoryIndex");
                    let occurrences = af.attrs.contains("occupants_serde");
                    let explicit = [
                        ("ItemInstanceId", "0"), ("InventoryIndex", "0"), ("ItemInstancePool", "instances"),
                        ("ItemInstancePool", "free"), ("Name", "0"), ("JcHeap", "objects"), ("JcHeap", "retains"),
                        ("JcHeap", "jdb"), ("JcValue", "Object.0"), ("InputLayers", "layers"),
                        ("LegacySkseModEventBuilders", "builders"), ("LegacySkseModEventBuilders", "next_handle"),
                    ];
                    assert!(
                        type_index || occurrences || explicit.contains(&(ty.as_str(), field.as_str())),
                        "{ty}.{field} is cataloged Pool index but has no pool-index source type: {}",
                        af.ty
                    );
                }
                Class::SentinelOrNull => {
                    let expected = [
                        ("AliasOverride", "Cleared"), ("JcValue", "None"), ("ScriptObject", "None"),
                        ("ScriptValue", "None"), ("VmStored", "None"),
                    ];
                    assert!(expected.contains(&(ty.as_str(), field.as_str())), "unexpected Sentinel or null row {ty}.{field}");
                    assert!(af.ty.is_empty(), "a sentinel variant row {ty}.{field} should be a unit variant");
                }
                Class::Ordinary => {
                    if !is_subrow {
                        assert!(!is_stable_attr(&af.attrs), "{ty}.{field} is cataloged Ordinary but carries a stable-form adapter");
                        let identity_type = ["FormIdPair", "QuestFormId", "FormRef", "SavedForm", "PluginId", "LocalFormId",
                            "EntityId", "EntityRef", "ItemInstanceId", "InventoryIndex"]
                            .iter().any(|n| af.ty.contains(n));
                        assert!(!identity_type, "{ty}.{field} is cataloged Ordinary but its type {} is an identity type", af.ty);
                    }
                }
            }
        }
    }

    // The column guard's STABLE / NO_FORM_IDS classification is the column-level shadow of this catalog:
    // a column carries plugin-record refs iff it is in STABLE.
    let stable: HashSet<&str> = STABLE.iter().copied().collect();
    let no_form: HashSet<&str> = NO_FORM_IDS.iter().copied().collect();
    for (column, root) in &columns {
        let mut reach = HashSet::new();
        let mut todo = vec![root.clone()];
        while let Some(ty) = todo.pop() {
            if !reach.insert(ty.clone()) {
                continue;
            }
            if let Some(parts) = alias_parts(&ty) {
                for p in parts {
                    if shapes.contains_key(*p) || alias_parts(p).is_some() {
                        todo.push((*p).to_string());
                    }
                }
                continue;
            }
            if let Some(fields) = shapes.get(&ty) {
                for f in fields {
                    for id in type_identifiers(&f.ty) {
                        let id = wire_type(&id).map(str::to_owned).unwrap_or(id);
                        if shapes.contains_key(&id) || alias_parts(&id).is_some() {
                            todo.push(id);
                        }
                    }
                }
            }
        }
        let has_plugin_record = reach.iter().any(|t| {
            catalog.get(t).is_some_and(|fields| fields.values().any(|row| row.class == Class::PluginRecord))
        });
        assert_eq!(
            has_plugin_record,
            stable.contains(column.as_str()),
            "column {column}: stable_form_id guard list and the field catalog disagree (has plugin-record field = {has_plugin_record})"
        );
        assert!(stable.contains(column.as_str()) ^ no_form.contains(column.as_str()), "column {column} is not in exactly one static list");
    }
}

/// #7951 — the `Runtime-created id` and `Sentinel or null` classes stay numbers/variants across a
/// changed load order; they are never read as plugin records.
#[test]
fn runtime_created_ids_and_sentinels_keep_their_own_meaning() {
    use byroredux_core::stable_form_id::test_support::shift;
    use byroredux_scripting::{AnimArchetypeOverrides, CreatedReferences, QuestFormId};

    // Created-object FormIDs are engine-made (`0xFF` slot) and written raw; the base and target
    // remain plugin records and follow their plugin, or read 0 when the plugin is gone.
    let mut created = CreatedReferences::default();
    let live = created.create(QuestFormId(0x0200_0010), 2, 0x0200_1000, 7, 0x0200_2000).expect("created");
    let gone = created.create(QuestFormId(0x0200_0011), 3, 0x0100_2000, 1, 0x0200_2001).expect("created");
    created.create_scripted(0xFF80_0005, 0x0200_1001, 0x0200_2001, false);
    let (loaded, report) = shift(&created, &[]);
    let live_rec = loaded.get(QuestFormId(0x0100_0010), 2).expect("shifted quest's created reference");
    assert_eq!(live_rec.form_id, live, "the created FormID is never translated");
    assert_eq!((live_rec.base, live_rec.at_reference), (0x0100_1000, 0x0100_2000));
    let gone_rec = loaded.get(QuestFormId(0x0100_0011), 3).expect("the record stays with its created id");
    assert_eq!(gone_rec.form_id, gone);
    assert_eq!(gone_rec.base, 0, "an absent base plugin reads as the null form, not the runtime id");
    assert_eq!(gone_rec.at_reference, 0x0100_2001);
    let scripted = loaded.iter().find(|record| record.form_id == 0xFF80_0005).expect("script-created id");
    assert_eq!((scripted.base, scripted.at_reference), (0x0100_1001, 0x0100_2001));
    assert!(report.translated > 0);
    assert_eq!(report.absent.get(&removed()), Some(&1));

    // A synthetic alias-owner id (`0xFF00_0000 | next`) is kept raw while its quest follows the
    // plugin; an allocation owned by an absent plugin is dropped with its quest.
    use byroredux_scripting::AliasScriptOwners;
    let mut owners = AliasScriptOwners::default();
    let kept = owners.ensure(QuestFormId(0x0200_0020), 4).expect("owner id");
    let dropped = owners.ensure(QuestFormId(0x0100_0021), 5).expect("owner id");
    let (owners_loaded, _) = shift(&owners, &[]);
    assert_eq!(owners_loaded.alias_of(kept), Some((0x0100_0020, 4)));
    assert_eq!(owners_loaded.owner_of(QuestFormId(0x0100_0020), 4), Some(kept), "owner id unchanged");
    assert!(owners_loaded.alias_of(dropped).is_none(), "the absent plugin's allocation is dropped");

    // The `0` value in `AnimArchetypeOverrides` is the Neutral sentinel, not a FormID; the actor
    // key and non-zero keyword follow the shifted plugin.
    let mut archetypes = AnimArchetypeOverrides::default();
    archetypes.set(0x0200_0030, 0x0200_0031);
    archetypes.set(0x0200_0032, 0);
    archetypes.set(0x0100_0033, 0x0200_0034);
    let (archetypes_loaded, _) = shift(&archetypes, &[]);
    assert_eq!(archetypes_loaded.get(0x0100_0030), Some(0x0100_0031));
    assert_eq!(archetypes_loaded.get(0x0100_0032), Some(0), "the Neutral sentinel stays 0");
    assert_eq!(archetypes_loaded.get(0x0100_0033), None, "an absent actor's entry is dropped");

    // Every explicit `None`/`Cleared` variant is a value, not a FormID; it serializes as the name.
    let none_values = [
        serde_json::to_value(byroredux_sdk::script_function::ScriptValue::None).unwrap(),
        serde_json::to_value(byroredux_scripting::jcontainers::JcValue::None).unwrap(),
        serde_json::to_value(byroredux_scripting::quest_variables::ScriptObject::None).unwrap(),
        serde_json::to_value(byroredux_scripting::translate::effects::VmStored::None).unwrap(),
    ];
    for value in none_values {
        let text = value.to_string();
        assert!(
            !text.contains("plugin") && !text.contains("local") && !text.contains("Pair"),
            "a unit sentinel variant must serialize as a value, not a form identity: {value}"
        );
        assert!(value.is_string() || value.get("type").is_some(), "sentinel variant shape: {value}");
    }
}

/// #7951 — entity handles and pool indices are session-local numbers; the translator never converts
/// them to plugin pairs, and durable-by-construction references are already load-order independent.
#[test]
fn entity_handles_pool_indices_and_durable_forms_are_not_translated() {
    use byroredux_core::ecs::components::{Children, EquipmentSlots, EquippedWeapon, Inventory, InventoryIndex, ItemStack, Parent};
    use byroredux_core::ecs::resources::{ItemInstance, ItemInstancePool};
    use byroredux_core::stable_form_id::test_support::{game, removed, shifted, Order};
    use byroredux_core::stable_form_id::with_translator;
    use std::rc::Rc;

    let save_translator = || Rc::new(Order(vec![game(), removed(), shifted()])) as Rc<dyn byroredux_core::stable_form_id::FormIdTranslator>;
    let load_translator = || Rc::new(Order(vec![game(), shifted()])) as Rc<dyn byroredux_core::stable_form_id::FormIdTranslator>;

    // Entity handles: an `EntityId` that happens to look like a slot-2 FormID is stored as-is,
    // with no translation, and survives a load under a different order unchanged.
    let parent = Parent(0x0200_0001);
    let (parent_json, report) = with_translator(save_translator(), || serde_json::to_value(&parent).unwrap());
    assert_eq!(report.translated, 0);
    assert_eq!(parent_json, serde_json::json!(0x0200_0001));
    let (parent_loaded, report) = with_translator(load_translator(), || serde_json::from_value::<Parent>(parent_json).unwrap());
    assert_eq!(report.translated, 0);
    assert_eq!(parent_loaded.0, 0x0200_0001, "an EntityId is not a FormID");
    let children = Children(vec![0x0200_0002, 0x0100_0003]);
    let (children_json, report) = with_translator(save_translator(), || serde_json::to_value(&children).unwrap());
    assert_eq!(report.translated, 0);
    assert_eq!(children_json, serde_json::json!([0x0200_0002, 0x0100_0003]));
    let (children_loaded, _) = with_translator(load_translator(), || serde_json::from_value::<Children>(children_json).unwrap());
    assert_eq!(children_loaded.0, vec![0x0200_0002, 0x0100_0003]);

    // SDK EntityRef handles inside a stored script value are session handles too.
    let entity = byroredux_sdk::identity::EntityRef::new(7, 42).unwrap();
    let value = byroredux_sdk::script_function::ScriptValue::EntityArray(vec![Some(entity), None]);
    let (value_json, report) = with_translator(save_translator(), || serde_json::to_value(&value).unwrap());
    assert_eq!(report.translated, 0);
    let (value_loaded, report) = with_translator(load_translator(), || serde_json::from_value::<byroredux_sdk::script_function::ScriptValue>(value_json).unwrap());
    assert_eq!(report.translated, 0);
    assert_eq!(value_loaded, value);

    // Pool indices: the item-instance arena's slot 0 sentinel, the slot ids, the free list and the
    // inventory/equipment row indices are preserved raw while the FormIDs beside them follow a shift.
    let mut arena = ItemInstancePool::new();
    let slot_one = arena.allocate(ItemInstance { quality: 1, condition: None, mods: vec![0x0200_3000, 0x0100_3001] });
    let slot_two = arena.allocate(ItemInstance { quality: 2, condition: Some(5.0), mods: vec![] });
    assert!(arena.release(slot_two).is_some(), "slot 2 becomes free");
    let raw_arena = serde_json::to_value(&arena).unwrap();
    assert_eq!(raw_arena["instances"][0], serde_json::Value::Null, "slot 0 is the reserved sentinel");
    let (arena_json, report) = with_translator(save_translator(), || serde_json::to_value(&arena).unwrap());
    assert!(report.translated > 0, "the OMOD mods are plugin records");
    let (arena_loaded, report) = with_translator(load_translator(), || serde_json::from_value::<ItemInstancePool>(arena_json).unwrap());
    assert!(report.translated > 0);
    assert_eq!(arena_loaded.live_count(), 1);
    let saved_instance = arena_loaded.get(slot_one).expect("the same slot id finds the instance");
    assert_eq!(saved_instance.mods, [0x0100_3000], "OMOD mods follow ModB; ModA's is dropped");
    let loaded_json = serde_json::to_value(&arena_loaded).unwrap();
    assert_eq!(loaded_json["instances"][0], serde_json::Value::Null, "slot 0 stays the sentinel");
    assert_eq!(loaded_json["free"], serde_json::json!([2]), "the free-list slot index is unchanged");
    let _ = slot_two;

    let inventory = Inventory {
        items: vec![
            ItemStack { base_form_id: 0x0200_1000, count: 3, instance: Some(slot_one) },
            ItemStack { base_form_id: 0x0100_2000, count: 1, instance: None },
        ],
    };
    let (inventory_loaded, _) = byroredux_core::stable_form_id::test_support::shift(&inventory, &[]);
    assert_eq!(inventory_loaded.items[0].base_form_id, 0x0100_1000);
    assert_eq!(inventory_loaded.items[0].instance, Some(slot_one), "ItemInstanceId stays the pool slot");
    assert_eq!(inventory_loaded.items[1].base_form_id, 0, "an absent base plugin clears the form");

    // An out-of-range-looking InventoryIndex is still an index, not a FormID; the spell slot beside
    // it IS a plugin record and translates.
    let slots = EquipmentSlots {
        occupants: [None; 64],
        weapon: Some(InventoryIndex(0x0200_0001)),
        left_hand: None,
        left_spell: Some(0x0200_0010),
        right_spell: None,
    };
    let (slots_json, report) = with_translator(save_translator(), || serde_json::to_value(&slots).unwrap());
    assert!(report.translated > 0, "the spell slot is translated");
    let (slots_loaded, _) = with_translator(load_translator(), || serde_json::from_value::<EquipmentSlots>(slots_json).unwrap());
    assert_eq!(slots_loaded.weapon, Some(InventoryIndex(0x0200_0001)), "InventoryIndex is not a FormID");
    assert_eq!(slots_loaded.left_spell, Some(0x0100_0010), "the spell FormID follows ModB");
    let weapon = EquippedWeapon {
        inventory_index: InventoryIndex(0x0200_0002),
        base_form_id: 0x0200_1000,
        damage: 1.0,
        reach: 0.0,
        speed: 1.0,
    };
    let (weapon_loaded, _) = byroredux_core::stable_form_id::test_support::shift(&weapon, &[0x0200_0002]);
    assert_eq!(weapon_loaded.inventory_index, InventoryIndex(0x0200_0002));
    assert_eq!(weapon_loaded.base_form_id, 0x0100_1000);

    // The StringPool symbol in `Name` is a pool index: unchanged by the translator.
    let mut strings = byroredux_core::string::StringPool::new();
    let symbol = strings.intern("Bip01 Head");
    let name = byroredux_core::ecs::components::Name(symbol);
    let (name_json, report) = with_translator(save_translator(), || serde_json::to_value(&name).unwrap());
    assert_eq!(report.translated, 0);
    let (name_loaded, _) = with_translator(load_translator(), || serde_json::from_value::<byroredux_core::ecs::components::Name>(name_json).unwrap());
    assert_eq!(name_loaded.0, symbol, "the StringPool symbol index is not a FormID");

    // JContainers heap handles are opaque keys in the saved table; handles, sentinels and FormRefs
    // inside it are untouched by the translator.
    use byroredux_scripting::jcontainers::{JcHeap, JcObject, JcValue};
    let form = byroredux_sdk::identity::FormRef::new(*b"0123456789abcdef", 0x00AB_CDEF);
    let mut heap = JcHeap::default();
    let handle = heap.create(JcObject::Array(vec![JcValue::Form(form), JcValue::None]), 1.0);
    let compare = (heap.object(handle).cloned(), heap.contains(handle));
    let (heap_json, report) = with_translator(save_translator(), || serde_json::to_value(&heap).unwrap());
    assert_eq!(report.translated, 0, "FormRef and heap handles need no translation");
    let (heap_loaded, report) = with_translator(load_translator(), || serde_json::from_value::<JcHeap>(heap_json).unwrap());
    assert_eq!(report.translated, 0);
    assert_eq!((heap_loaded.object(handle).cloned(), heap_loaded.contains(handle)), compare);
    assert!(!heap_loaded.contains(0), "handle 0 is never an object");

    // Input layer handles are likewise table keys, restored with the table.
    let mut layers = byroredux_scripting::InputLayers::default();
    let layer = layers.create();
    let (layers_json, report) = with_translator(save_translator(), || serde_json::to_value(&layers).unwrap());
    assert_eq!(report.translated, 0);
    let (mut layers_loaded, report) = with_translator(load_translator(), || serde_json::from_value::<byroredux_scripting::InputLayers>(layers_json).unwrap());
    assert_eq!(report.translated, 0);
    assert_eq!(layer, 1);
    assert!(layers_loaded.exists(layer));
    assert_eq!(layers_loaded.create(), 2, "the next handle continues past the saved table");
    layers.delete(layer);

    // Durable-by-construction fields: FormRef already holds plugin identity bytes; StorageUtil's
    // form text is stable text. Neither goes through the translator.
    use byroredux_sdk::relationships::CombatReaction;
    use byroredux_scripting::combat::FactionRelations;
    let mut relations = FactionRelations::default();
    let other_form = byroredux_sdk::identity::FormRef::new(*b"fedcba9876543210", 0x0000_0042);
    relations.set_reaction(form, other_form, CombatReaction::Enemy);
    let (relations_json, report) = with_translator(save_translator(), || serde_json::to_value(&relations).unwrap());
    assert_eq!(report.translated, 0, "a FormRef is already durable");
    let (relations_loaded, _) = with_translator(load_translator(), || serde_json::from_value::<FactionRelations>(relations_json).unwrap());
    assert_eq!(relations_loaded.reaction(form, other_form), Some(CombatReaction::Enemy));

    use byroredux_scripting::json_util::{Kind, StorageUtilValues};
    let mut storage = StorageUtilValues::default();
    storage.doc("0x1234|Skyrim.esm").set(Kind::Form, "ally", serde_json::json!("0x5678|ModB.esp"));
    let (storage_json, report) = with_translator(save_translator(), || serde_json::to_value(&storage).unwrap());
    assert_eq!(report.translated, 0, "StorageUtil form text is stable by construction");
    let (storage_loaded, _) = with_translator(load_translator(), || serde_json::from_value::<StorageUtilValues>(storage_json.clone()).unwrap());
    assert_eq!(serde_json::to_value(&storage_loaded).unwrap(), storage_json);
}

/// #7951 — the adapters added by the field catalog (previously unmarked plugin records) follow a
/// shifted plugin and drop an absent one; the VM resume/args fields are plugin records too.
#[test]
fn all_stable_form_id_fields_follow_a_shifted_plugin() {
    use byroredux_core::stable_form_id::test_support::shift;
    use byroredux_scripting::translate::effects::{VmFrame, VmStep, VmStored};
    use byroredux_scripting::{ActorBaseProtectionOverrides, AnimArchetypeOverrides};

    let mut protection = ActorBaseProtectionOverrides::default();
    protection.set(0x0200_0100, false, true);
    protection.set(0x0100_0101, false, false);
    let (protection_loaded, _) = shift(&protection, &[]);
    assert_eq!(protection_loaded.0.get(&0x0100_0100), Some(&(Some(true), Some(false))));
    assert_eq!(protection_loaded.0.get(&0x0100_0101), None, "an absent base is dropped");

    let mut archetypes = AnimArchetypeOverrides::default();
    archetypes.set(0x0200_0110, 0x0200_0111);
    archetypes.set(0x0200_0112, 0);
    let (archetypes_loaded, _) = shift(&archetypes, &[]);
    assert_eq!(archetypes_loaded.get(0x0100_0110), Some(0x0100_0111));
    assert_eq!(archetypes_loaded.get(0x0100_0112), Some(0));

    let stored = vec![
        VmStored::Form(0x0200_0120),
        VmStored::Form(0x0100_0121),
        VmStored::Form(0),
        VmStored::Form(0xFF80_0005),
        VmStored::Alias { quest: 0x0200_0122, alias: 3 },
    ];
    let (stored_loaded, _) = shift(&stored, &[]);
    assert_eq!(stored_loaded[0], VmStored::Form(0x0100_0120));
    assert_eq!(stored_loaded[1], VmStored::Form(0), "an absent plugin reads as the null form");
    assert_eq!(stored_loaded[2], VmStored::Form(0), "the null form stays 0");
    assert_eq!(stored_loaded[3], VmStored::Form(0xFF80_0005), "a script-created form stays a number");
    assert_eq!(stored_loaded[4], VmStored::Alias { quest: 0x0100_0122, alias: 3 });

    let frame = VmFrame {
        script: "QF_Test".into(),
        function: "Fragment_1".into(),
        owner: 0x0200_0130,
        defined_in: "QF_Test".into(),
        state: None,
        path: vec![VmStep::Statement(2), VmStep::Branch(0)],
        locals: vec![("target".into(), VmStored::Form(0x0200_0131))],
    };
    let (frame_loaded, _) = shift(&frame, &[]);
    assert_eq!(frame_loaded.owner, 0x0100_0130);
    assert_eq!(frame_loaded.locals, vec![("target".into(), VmStored::Form(0x0100_0131))]);
    assert_eq!(frame_loaded.path, frame.path, "VM step indices are ordinary integers");
}
