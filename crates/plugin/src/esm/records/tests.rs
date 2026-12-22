//! Unit tests for the `parse_esm` walker + `EsmIndex` aggregator.
//! Extracted from `mod.rs` to keep the production-code half of that
//! file readable; pulled in as a child module via `#[cfg(test)] mod tests;`.

use super::*;
// #4219 — these used to ride in on the barrel's own `use` statements.
// The barrel no longer needs them, so the tests that do name them here.
use super::parse::character_rules_profile;
use crate::esm::reader::FormIdRemap;
use byroredux_core::character::CharacterRulesProfile;
use byroredux_core::source_scan::strip_test_modules;

#[path = "spatial_units_tests.rs"]
mod spatial_units;

#[test]
fn esm_header_selects_one_canonical_character_profile() {
    assert_eq!(
        character_rules_profile(GameKind::Fallout3NV, 0.94),
        CharacterRulesProfile::FALLOUT3
    );
    assert_eq!(
        character_rules_profile(GameKind::Fallout3NV, 0.85),
        CharacterRulesProfile::FALLOUT3
    );
    assert_eq!(
        character_rules_profile(GameKind::Fallout3NV, 1.34),
        CharacterRulesProfile::FALLOUT_NEW_VEGAS
    );
    // #6780 — a defaulted header (no HEDR → 0.0) is not a detected FO3.
    assert_eq!(
        character_rules_profile(GameKind::Fallout3NV, 0.0),
        CharacterRulesProfile::FALLOUT_NEW_VEGAS
    );
    assert_eq!(
        character_rules_profile(GameKind::Skyrim, 1.71),
        CharacterRulesProfile::SKYRIM
    );
    assert_eq!(
        character_rules_profile(GameKind::Fallout4, 1.0),
        CharacterRulesProfile::FALLOUT4
    );
    assert_eq!(
        character_rules_profile(GameKind::Fallout76, 1.0),
        CharacterRulesProfile::FALLOUT76
    );
    assert_eq!(
        character_rules_profile(GameKind::Starfield, 1.0),
        CharacterRulesProfile::STARFIELD
    );
}

/// #3095 — every CHARAL builder test elsewhere (`byroredux-core::character`'s
/// own test modules) constructs its resolver FROM the same roster it's
/// testing, so a wrong EditorID in the roster resolves by construction and
/// no synthetic test can catch it. #2986 (AV-prefixed EditorIDs resolving
/// nothing), #3093 (a `MeleeDamage` row keyed on an AVIF vanilla FO4 never
/// authors) and #3094 (an FNV skill spelled by display name, not EditorID)
/// were three independent defects exactly that test shape could not detect.
///
/// These `#[ignore]`'d tests resolve each per-game builder against a real
/// shipped master's actual `AVIF` table (`crate::esm::test_paths`, the
/// house pattern for data-dependent tests — see
/// `esm::cell::tests::integration`) instead of a synthetic fixture, so a
/// roster entry that doesn't correspond to any real authored AVIF fails
/// loudly. Run with `cargo test -p byroredux-plugin -- --ignored
/// real_ruleset_falsifiability`.
mod real_ruleset_falsifiability {
    use super::*;
    use byroredux_core::character::{
        fallout3_ruleset, fallout4_ruleset, falloutnv_ruleset, oblivion_ruleset, skyrim_ruleset,
    };

    /// Parse a real master, skipping (not failing) when the on-disk data
    /// isn't present — the established shape for every `#[ignore]`'d
    /// integration test in this crate.
    fn load(test_name: &str, path: std::path::PathBuf) -> Option<EsmIndex> {
        if !path.exists() {
            crate::esm::test_paths::require_or_skip(&format!("{test_name}: {}", path.display()));
            return None;
        }
        let data = std::fs::read(&path).unwrap();
        Some(parse_esm(&data).unwrap())
    }

    #[test]
    #[ignore = "needs FO3 game data on disk"]
    fn fallout3_ruleset_resolves_against_the_real_master() {
        let Some(index) = load(
            "fallout3_ruleset_resolves_against_the_real_master",
            crate::esm::test_paths::fo3_esm(),
        ) else {
            return;
        };
        let rs = fallout3_ruleset(|id| index.actor_value_form_id(id));
        // Health + AP + the 6 shared stats (Carry Weight, Melee Damage,
        // Critical Chance, Unarmed Damage, Radiation + Poison Resistance) +
        // the 13 player skill rows (#7805). A roster EditorID that doesn't
        // resolve against the real AVIF table silently drops a row and this
        // count falls below 21.
        assert_eq!(
            rs.derived_row_len(),
            21,
            "one or more Fallout3.esm AVIF EditorIDs failed to resolve"
        );
    }

    #[test]
    #[ignore = "needs FNV game data on disk"]
    fn falloutnv_ruleset_resolves_against_the_real_master() {
        let Some(index) = load(
            "falloutnv_ruleset_resolves_against_the_real_master",
            crate::esm::test_paths::fnv_esm(),
        ) else {
            return;
        };
        let rs = falloutnv_ruleset(|id| index.actor_value_form_id(id));
        assert_eq!(
            rs.derived_row_len(),
            21,
            "one or more FalloutNV.esm AVIF EditorIDs failed to resolve"
        );
    }

    #[test]
    #[ignore = "needs FO4 game data on disk"]
    fn fallout4_ruleset_resolves_against_the_real_master() {
        let Some(index) = load(
            "fallout4_ruleset_resolves_against_the_real_master",
            crate::esm::test_paths::fo4_esm(),
        ) else {
            return;
        };
        let rs = fallout4_ruleset(|id| index.actor_value_form_id(id));
        // Health + AP + Carry Weight. #3093 — vanilla Fallout4.esm authors
        // no `MeleeDamage` AVIF, so a resolver-built-from-roster test could
        // never have caught that row being keyed on a non-existent AVIF;
        // this one would have, since the real table simply doesn't have it.
        assert_eq!(
            rs.derived_row_len(),
            3,
            "one or more Fallout4.esm AVIF EditorIDs failed to resolve"
        );
    }

    #[test]
    #[ignore = "needs Skyrim SE game data on disk"]
    fn skyrim_ruleset_resolves_against_the_real_master() {
        let Some(index) = load(
            "skyrim_ruleset_resolves_against_the_real_master",
            crate::esm::test_paths::skyrim_se_esm(),
        ) else {
            return;
        };
        let rs = skyrim_ruleset(|id| index.actor_value_form_id(id));
        // Light Armor Rating + Carry Weight — matches
        // byroredux-core::character::skyrim's own full-resolver synthetic
        // test. #2986 — Skyrim's AVIF EditorIDs are `AV`-prefixed on the
        // wire (`AVLightArmor`); this exercises the real prefix, not a
        // fixture that already knows to add it.
        assert_eq!(
            rs.derived_row_len(),
            2,
            "one or more Skyrim.esm AVIF EditorIDs failed to resolve"
        );
    }

    /// #7202 — Oblivion predates the `AVIF` record type, so the engine
    /// supplies its 72 actor values (`EsmIndex::install_oblivion_actor_values`,
    /// as the loader does) and every resolver sees them as ordinary AVIFs.
    /// Against that installed roster, every attribute and skill the ruleset
    /// names resolves and the builder registers its six rows (Health, Magicka,
    /// four Fatigue): a misspelled roster name or output key fails here, with
    /// no game data needed. The real-master half is the Oblivion `ROSTER_CASES`
    /// entry in `tests/parse_real_esm.rs`.
    #[test]
    fn oblivion_ruleset_resolves_against_the_installed_engine_roster() {
        use byroredux_core::character::{AttributeSet, CharacterRulesProfile, SkillSet};
        let mut index = EsmIndex { game: crate::esm::reader::GameKind::Oblivion, ..Default::default() };
        index.install_oblivion_actor_values(crate::esm::reader::GlobalSlot::Regular(1)).unwrap();
        let unresolved: Vec<&str> = AttributeSet::TES_CLASSIC
            .members()
            .iter()
            .map(|attribute| attribute.editor_id())
            .chain(SkillSet::OBLIVION.skills().iter().map(|skill| skill.editor_id))
            .filter(|name| index.actor_value_form_id(name).is_none())
            .collect();
        assert!(unresolved.is_empty(), "roster names with no installed actor value: {unresolved:?}");
        assert_eq!(oblivion_ruleset(|id| index.actor_value_form_id(id)).derived_row_len(), 6);
        let built = CharacterRulesProfile::OBLIVION
            .build_ruleset(|id| index.actor_value_form_id(id), |_| None, &[])
            .expect("the Oblivion profile builds its ruleset");
        assert_eq!(built.derived_row_len(), 6);
    }
}

/// #5358 — Skyrim's `BODT` body-template decode, pinned against the real
/// master. The issue's byte-walk census found 10 ARMO / 766 ARMA `BODT`
/// sub-records in `Skyrim.esm` (and zero `BOD2` on ARMA); pre-fix every
/// one of them decoded as `biped_flags == 0`, which #5034's
/// `reconcile_worn_gear` then read as "unequipped" — hiding every
/// Draugr's hair and beard on cell return and on load. House pattern:
/// skip, not fail, when the on-disk master is absent.
#[test]
#[ignore = "needs Skyrim SE game data on disk"]
fn skyrim_bodt_body_templates_decode_their_biped_masks() {
    use crate::esm::parse_esm;
    use crate::esm::test_paths;

    let path = test_paths::skyrim_se_esm();
    if !path.is_file() {
        crate::esm::test_paths::require_or_skip(&format!("skyrim_bodt_body_templates: {}", path.display()));
        return;
    }
    let index = parse_esm(&std::fs::read(&path).unwrap()).unwrap();

    // The 10 BODT ARMOs and their authored masks, straight from the
    // census table in #5358: the six creature skins claim Body (0x04),
    // the two Draugr hairs claim Hair (0x02), the two beards claim
    // 0x10.
    let expected: &[(&str, u64)] = &[
        ("SkinDraugr", 0x04),
        ("SkinSkeever", 0x04),
        ("SkinSabrecat", 0x04),
        ("SkinFrostbiteSpider", 0x04),
        ("SkinFrostbiteSpiderCold", 0x04),
        ("SkinSlaughterfish", 0x04),
        ("SkinDraugrHair01", 0x02),
        ("SkinDraugrHair02", 0x02),
        ("SkinDraugrBeard01", 0x10),
        ("SkinDraugrBeard02", 0x10),
    ];
    for &(editor_id, mask) in expected {
        let record = index
            .items
            .values()
            .find(|item| item.common.editor_id == editor_id)
            .unwrap_or_else(|| panic!("{editor_id} must exist in Skyrim.esm"));
        match &record.kind {
            ItemKind::Armor { biped_flags, .. } => assert_eq!(
                *biped_flags, mask,
                "{editor_id}'s BODT mask must decode (#5358)"
            ),
            _ => panic!("{editor_id} must be an ARMO"),
        }
    }

    // ARMA side: 766 BODT bodies and zero BOD2 in the census, so every
    // non-zero `biped_flags` in the addon table is a BODT decode.
    let masked = index
        .armor_addons
        .values()
        .filter(|arma| arma.biped_flags != 0)
        .count();
    eprintln!("[#5358] Skyrim.esm ARMAs with non-zero biped_flags: {masked}");
    assert_eq!(
        masked, 766,
        "the 766 BODT-authored ARMAs must decode their masks (#5358)"
    );
}


/// Build a single STAT-style record bytes for the given type code, form ID,
/// and sub-record list.
fn build_record(typ: &[u8; 4], form_id: u32, subs: &[(&[u8; 4], Vec<u8>)]) -> Vec<u8> {
    let mut sub_data = Vec::new();
    for (st, data) in subs {
        sub_data.extend_from_slice(*st);
        sub_data.extend_from_slice(&(data.len() as u16).to_le_bytes());
        sub_data.extend_from_slice(data);
    }
    let mut buf = Vec::new();
    buf.extend_from_slice(typ);
    buf.extend_from_slice(&(sub_data.len() as u32).to_le_bytes());
    buf.extend_from_slice(&0u32.to_le_bytes()); // flags
    buf.extend_from_slice(&form_id.to_le_bytes());
    buf.extend_from_slice(&[0u8; 8]); // padding
    buf.extend_from_slice(&sub_data);
    buf
}

/// Wrap a record byte blob in a top-level GRUP with the given label.
fn wrap_group(label: &[u8; 4], record: &[u8]) -> Vec<u8> {
    let total = 24 + record.len();
    let mut buf = Vec::new();
    buf.extend_from_slice(b"GRUP");
    buf.extend_from_slice(&(total as u32).to_le_bytes());
    buf.extend_from_slice(label);
    buf.extend_from_slice(&0u32.to_le_bytes()); // group_type = top
    buf.extend_from_slice(&[0u8; 8]);
    buf.extend_from_slice(record);
    buf
}

/// Wrap `content` (already-serialized records/sub-groups) in a NESTED
/// (non-top) group with an explicit `group_type` and `label` — for
/// building the FO4/Starfield-shaped QUST→DIAL→INFO nesting `wrap_group`
/// (hardcoded to group_type = top) can't express. #2908.
fn wrap_sub_group(label: [u8; 4], group_type: u32, content: &[u8]) -> Vec<u8> {
    let total = 24 + content.len();
    let mut buf = Vec::new();
    buf.extend_from_slice(b"GRUP");
    buf.extend_from_slice(&(total as u32).to_le_bytes());
    buf.extend_from_slice(&label);
    buf.extend_from_slice(&group_type.to_le_bytes());
    buf.extend_from_slice(&[0u8; 8]);
    buf.extend_from_slice(content);
    buf
}

#[test]
fn loading_screen_dispatch_preserves_flags_remap_override_and_deletion() {
    let plugin = |tip: &str, flags: u32| {
        let mut record = build_record(b"LSCR", 0x0000_0123, &[
            (b"EDID", b"Screen\0".to_vec()),
            (b"ICON", b"interface\\loading\\screen.dds\0".to_vec()),
            (b"DESC", format!("{tip}\0").into_bytes()),
            (b"WMI1", 0x0000_0456u32.to_le_bytes().to_vec()),
        ]);
        record[8..12].copy_from_slice(&flags.to_le_bytes());
        let mut data = build_record(b"TES4", 0, &[]);
        data.extend_from_slice(&wrap_group(b"LSCR", &record));
        parse_esm_with_load_order(&data, Some(FormIdRemap::regular(3, vec![]))).unwrap()
    };
    let mut index = plugin("First", 0x400);
    let screen = &index.load_screens[&0x0300_0123];
    assert_eq!(screen.flags, 0x400);
    assert_eq!(screen.screen_type, 0x0300_0456);
    assert_eq!(screen.description, "First");
    assert_eq!(screen.icon, "interface\\loading\\screen.dds");
    index.merge_from(plugin("Replacement", 0));
    assert_eq!(index.load_screens[&0x0300_0123].description, "Replacement");
    index.merge_from(plugin("Deleted", 0x20));
    assert!(index.load_screens.is_empty());
}

/// #6298 — CHAL is the FNV layout; a Starfield CHAL (no `DATA`) is not decoded into a zeroed record.
#[test]
fn chal_is_decoded_only_with_the_fnv_layout() {
    let plugin = |hedr_version: f32| {
        let mut hedr = Vec::new();
        hedr.extend_from_slice(&hedr_version.to_le_bytes());
        hedr.extend_from_slice(&0u32.to_le_bytes());
        hedr.extend_from_slice(&0u32.to_le_bytes());
        let mut data = build_record(b"TES4", 0, &[(b"HEDR", hedr)]);
        let mut chal_data = Vec::new();
        for word in [11u32, 3, 0, 1, 0, 0] {
            chal_data.extend_from_slice(&word.to_le_bytes());
        }
        let record = build_record(b"CHAL", 0x0000_0123, &[
            (b"EDID", b"Challenge\0".to_vec()),
            (b"DATA", chal_data),
        ]);
        data.extend_from_slice(&wrap_group(b"CHAL", &record));
        parse_esm_with_load_order(&data, Some(FormIdRemap::regular(0, vec![]))).unwrap()
    };
    let fnv = plugin(1.34);
    assert_eq!(fnv.challenges.get(&0x123).map(|chal| chal.threshold), Some(3));
    assert!(plugin(0.96).challenges.is_empty(), "Starfield's CHAL has a different layout");
}

#[test]
fn extract_records_walks_one_group() {
    let mut subs: Vec<(&[u8; 4], Vec<u8>)> = Vec::new();
    subs.push((b"EDID", b"TestWeap\0".to_vec()));
    subs.push((b"DATA", {
        let mut d = Vec::new();
        d.extend_from_slice(&100u32.to_le_bytes()); // value
        d.extend_from_slice(&0u32.to_le_bytes()); // health
        d.extend_from_slice(&2.0f32.to_le_bytes()); // weight
        d.extend_from_slice(&20u16.to_le_bytes()); // damage
        d.push(8); // clip
        d.push(0);
        d
    }));
    let record = build_record(b"WEAP", 0xCAFE, &subs);
    let group = wrap_group(b"WEAP", &record);

    // Wrap with TES4 dummy header up front so parse_esm's reader skips
    // cleanly into the WEAP group.
    let mut tes4 = build_record(b"TES4", 0, &[]);
    tes4.extend_from_slice(&group);
    let index = parse_esm(&tes4).unwrap();

    assert_eq!(index.items.len(), 1);
    let weap = index.items.get(&0xCAFE).expect("WEAP indexed");
    assert_eq!(weap.common.editor_id, "TestWeap");
    match weap.kind {
        ItemKind::Weapon {
            damage, clip_size, ..
        } => {
            assert_eq!(damage, 20);
            assert_eq!(clip_size, 8);
        }
        _ => panic!("expected weapon"),
    }
}

#[test]
fn carryable_light_dispatch_and_override_keep_world_lighting() {
    let plugin = |carry: bool| {
        let mut data = vec![0; 48];
        data[..4].copy_from_slice(&240i32.to_le_bytes());
        data[4..8].copy_from_slice(&512u32.to_le_bytes());
        data[8..11].copy_from_slice(&[255, 128, 32]);
        data[12] = if carry { 2 } else { 0 };
        data[40..44].copy_from_slice(&25u32.to_le_bytes());
        data[44..48].copy_from_slice(&0.5f32.to_le_bytes());
        let mut bytes = tes4_with_hedr(1.71);
        bytes.extend(wrap_group(
            b"LIGH",
            &build_record(
                b"LIGH",
                0x0100_0010,
                &[
                    (b"FULL", b"Torch\0".to_vec()),
                    (b"MODL", b"clutter\\torch.nif\0".to_vec()),
                    (b"DATA", data),
                    (b"SCRI", 0x0100_0020u32.to_le_bytes().to_vec()),
                ],
            ),
        ));
        parse_esm_with_load_order(&bytes, Some(FormIdRemap::regular(2, vec![0]))).unwrap()
    };
    let mut merged = plugin(true);
    let item = &merged.items[&0x0200_0010];
    assert_eq!(item.kind.label(), "LIGH");
    assert_eq!(item.common.full_name, "Torch");
    assert_eq!(item.common.script_form_id, 0x0200_0020);
    assert_eq!((item.common.value, item.common.weight), (25, 0.5));
    for carry in [false, true] {
        merged.merge_from(plugin(carry));
        assert_eq!(merged.items.contains_key(&0x0200_0010), carry);
        let object = &merged.cells.statics[&0x0200_0010];
        assert_eq!(object.model_path, "clutter\\torch.nif");
        assert_eq!(object.light_data.as_ref().unwrap().radius, 512.0);
        assert_eq!(object.light_data.as_ref().unwrap().flags & 2 != 0, carry);
    }
}

#[test]
fn skyrim_scroll_dispatch_preserves_inventory_model_and_remapped_effects() {
    let mut bytes = tes4_with_hedr(1.71);
    let data = [250u32.to_le_bytes(), 0.5f32.to_le_bytes()].concat();
    let subs = vec![
        (b"EDID" as &[u8; 4], b"ScrollTest\0".to_vec()),
        (b"FULL", b"Scroll of Test\0".to_vec()),
        (b"MODL", b"clutter\\scroll.nif\0".to_vec()),
        (b"DATA", data),
        (b"EFID", 0x0100_0123u32.to_le_bytes().to_vec()),
        (b"EFID", 0x0000_0456u32.to_le_bytes().to_vec()),
    ];
    bytes.extend(wrap_group(
        b"SCRL",
        &build_record(b"SCRL", 0x0100_0010, &subs),
    ));
    let index = parse_esm_with_load_order(&bytes, Some(FormIdRemap::regular(2, vec![0]))).unwrap();
    let item = &index.items[&0x0200_0010];
    assert_eq!(item.common.full_name, "Scroll of Test");
    assert_eq!((item.common.value, item.common.weight), (250, 0.5));
    assert_eq!(item.kind.label(), "SCRL");
    let ItemKind::Scroll { magic_effects } = &item.kind else {
        panic!("expected scroll")
    };
    assert_eq!(magic_effects, &[0x0200_0123, 0x0000_0456]);
    assert_eq!(index.record_types[&0x0200_0010], *b"SCRL");
    assert_eq!(
        index.cells.statics[&0x0200_0010].model_path,
        "clutter\\scroll.nif"
    );
    assert!(!index.spells.contains_key(&0x0200_0010));
    let mut loot = Vec::new();
    crate::equip::expand_leveled_loot(0x0200_0010, 3, 1, &index, &|_| None, &mut loot);
    assert_eq!(loot, vec![(0x0200_0010, 3)]);
}

#[test]
fn fnv_special_loot_records_reach_catalog_and_keep_their_typed_data() {
    let mut bytes = tes4_with_hedr(1.34);
    for (label, id, value, weight) in [
        (b"CCRD", 0x0100_0010, 7u32, None),
        (b"CMNY", 0x0100_0020, 100u32, None),
        (b"IMOD", 0x0100_0030, 250u32, Some(0.5f32)),
    ] {
        let mut data = value.to_le_bytes().to_vec();
        if let Some(weight) = weight {
            data.extend_from_slice(&weight.to_le_bytes());
        }
        let subs = vec![
            (b"EDID" as &[u8; 4], b"SpecialLoot\0".to_vec()),
            (b"FULL", b"Named loot\0".to_vec()),
            (b"MODL", b"clutter\\loot.nif\0".to_vec()),
            (b"DATA", data),
            (b"SCRI", 0x0100_1234u32.to_le_bytes().to_vec()),
        ];
        bytes.extend(wrap_group(label, &build_record(label, id, &subs)));
    }
    let index = parse_esm_with_load_order(&bytes, Some(FormIdRemap::regular(2, vec![0]))).unwrap();
    for (id, value, weight) in [
        (0x0200_0010, 7, 0.0),
        (0x0200_0020, 100, 0.0),
        (0x0200_0030, 250, 0.5),
    ] {
        let item = &index.items[&id];
        assert_eq!(item.common.full_name, "Named loot");
        assert_eq!((item.common.value, item.common.weight), (value, weight));
        assert_eq!(item.common.script_form_id, 0x0200_1234);
        assert!(index.cells.statics.contains_key(&id));
        let mut out = Vec::new();
        crate::equip::expand_leveled_form_id(id, 1, &index, &mut out);
        assert_eq!(out, vec![id]);
    }
    assert!(matches!(
        index.items[&0x0200_0030].kind,
        ItemKind::Mod { was_junk: false }
    ));
    assert!(index.caravan_cards.contains_key(&0x0200_0010));
    assert!(index.caravan_money.contains_key(&0x0200_0020));
    assert_eq!(index.item_mods[&0x0200_0030].value, 250);
}

#[test]
fn oblivion_apparatus_reaches_inventory_and_keeps_world_and_legacy_indexes() {
    let data = [
        vec![2],
        200u32.to_le_bytes().to_vec(),
        3.0f32.to_le_bytes().to_vec(),
        0.5f32.to_le_bytes().to_vec(),
    ]
    .concat();
    let subs: Vec<(&[u8; 4], Vec<u8>)> = vec![
        (b"EDID", b"TestCalcinator\0".to_vec()),
        (b"FULL", b"Apprentice Calcinator\0".to_vec()),
        (b"DATA", data),
        (b"MODL", b"clutter\\calcinator.nif\0".to_vec()),
        (b"SCRI", 0x0100_5678u32.to_le_bytes().to_vec()),
    ];
    let mut bytes = build_oblivion_tes4();
    bytes.extend(wrap_group_obl(
        b"APPA",
        &build_record_obl(b"APPA", 0x0100_1234, &subs),
    ));
    let index = parse_esm_with_load_order(&bytes, Some(FormIdRemap::regular(2, vec![0]))).unwrap();
    let id = 0x0200_1234;
    let item = &index.items[&id];
    assert_eq!(item.kind.label(), "APPA");
    assert_eq!(item.common.full_name, "Apprentice Calcinator");
    assert_eq!((item.common.value, item.common.weight), (200, 3.0));
    assert_eq!(item.common.script_form_id, 0x0200_5678);
    assert_eq!(
        index.cells.statics[&id].model_path,
        "clutter\\calcinator.nif"
    );
    assert!(index.apparatuses.contains_key(&id));
    let mut loot = Vec::new();
    crate::equip::expand_leveled_loot(id, 2, 1, &index, &|_| None, &mut loot);
    assert_eq!(loot, vec![(id, 2)]);
}

#[test]
fn oblivion_clothing_enters_inventory_and_gender_aware_equipment() {
    use crate::equip::{expand_leveled_form_id, resolve_armor_mesh, Gender};
    let mut data = 20u32.to_le_bytes().to_vec();
    data.extend_from_slice(&1.5f32.to_le_bytes());
    let subs: Vec<(&[u8; 4], Vec<u8>)> = vec![
        (b"EDID", b"TestRobe\0".to_vec()),
        (b"FULL", b"Linen Robe\0".to_vec()),
        (b"DATA", data),
        (b"BMDT", vec![0x0c, 0, 0x43, 0]),
        (b"MODL", b"clothes\\robe\\m.nif\0".to_vec()),
        (b"MOD3", b"clothes\\robe\\f.nif\0".to_vec()),
        (b"SCRI", 0x0100_5678u32.to_le_bytes().to_vec()),
    ];
    let mut bytes = build_oblivion_tes4();
    bytes.extend(wrap_group_obl(
        b"CLOT",
        &build_record_obl(b"CLOT", 0x0100_1234, &subs),
    ));
    let index = parse_esm_with_load_order(&bytes, Some(FormIdRemap::regular(2, vec![0]))).unwrap();
    let id = 0x0200_1234;
    let item = &index.items[&id];
    assert_eq!(item.common.full_name, "Linen Robe");
    assert_eq!((item.common.value, item.common.weight), (20, 1.5));
    assert_eq!(item.common.script_form_id, 0x0200_5678);
    match &item.kind {
        ItemKind::Armor {
            biped_flags,
            armor_rating_x100,
            health,
            dt,
            dr,
            ..
        } => {
            assert_eq!(*biped_flags, 0x0c);
            assert_eq!((*armor_rating_x100, *health, *dt, *dr), (0, 0, 0.0, 0));
        }
        _ => panic!("clothing must use the wearable item contract"),
    }
    assert_eq!(
        resolve_armor_mesh(item, Gender::Male, 0, &index, index.game),
        Some("clothes\\robe\\m.nif")
    );
    assert_eq!(
        resolve_armor_mesh(item, Gender::Female, 0, &index, index.game),
        Some("clothes\\robe\\f.nif")
    );
    let mut forms = Vec::new();
    expand_leveled_form_id(id, 1, &index, &mut forms);
    assert_eq!(forms, vec![id]);
    assert!(index.clothing.contains_key(&id));
    assert!(index.cells.statics.contains_key(&id));
}

#[test]
fn soul_gems_reach_inventory_catalog_and_preserve_soul_data_across_eras() {
    for oblivion in [true, false] {
        let raw_id = 0x0100_1234;
        let mut data = 75i32.to_le_bytes().to_vec();
        data.extend_from_slice(&0.25f32.to_le_bytes());
        let subs: Vec<(&[u8; 4], Vec<u8>)> = vec![
            (b"EDID", b"TestSoulGem\0".to_vec()),
            (b"FULL", b"Filled Soul Gem\0".to_vec()),
            (b"MODL", b"clutter\\soulgem.nif\0".to_vec()),
            (b"ICON", b"icons\\soulgem.dds\0".to_vec()),
            (b"SCRI", 0x0100_5678u32.to_le_bytes().to_vec()),
            (b"DATA", data),
            (b"SOUL", vec![2]),
            (b"SLCP", vec![5]),
        ];
        let bytes = if oblivion {
            let mut bytes = build_oblivion_tes4();
            bytes.extend(wrap_group_obl(
                b"SLGM",
                &build_record_obl(b"SLGM", raw_id, &subs),
            ));
            bytes
        } else {
            let mut hedr = 1.71f32.to_le_bytes().to_vec();
            hedr.extend_from_slice(&[0; 8]);
            let mut bytes = build_record(b"TES4", 0, &[(b"HEDR", hedr)]);
            bytes.extend(wrap_group(b"SLGM", &build_record(b"SLGM", raw_id, &subs)));
            bytes
        };
        let index =
            parse_esm_with_load_order(&bytes, Some(FormIdRemap::regular(2, vec![0]))).unwrap();
        assert_eq!(
            index.game,
            if oblivion {
                GameKind::Oblivion
            } else {
                GameKind::Skyrim
            }
        );
        let id = 0x0200_1234;
        let item = &index.items[&id];
        assert_eq!(item.form_id, id);
        assert_eq!(item.common.full_name, "Filled Soul Gem");
        assert_eq!(item.common.model_path, "clutter\\soulgem.nif");
        assert_eq!(item.common.icon_path, "icons\\soulgem.dds");
        assert_eq!(item.common.value, 75);
        assert_eq!(item.common.weight, 0.25);
        assert_eq!(item.common.script_form_id, 0x0200_5678);
        assert!(matches!(item.kind, ItemKind::Misc));
        let gem = &index.soul_gems[&id];
        assert_eq!((gem.current_soul, gem.soul_capacity), (2, 5));
        assert!(index.cells.statics.contains_key(&id));
        let mut inventory_forms = Vec::new();
        crate::equip::expand_leveled_form_id(id, 1, &index, &mut inventory_forms);
        assert_eq!(inventory_forms, vec![id]);
    }
}

/// LTEX.GNAM is the authored bridge from a painted LAND layer to its GRAS
/// record.  Keep the FormID remap at the parser boundary: carrying the raw
/// master-local value here makes DLC terrain silently lose its vegetation.
#[test]
fn ltex_gnam_maps_landscape_layer_to_authored_grass() {
    let ltex_id: u32 = 0x0000_1234;
    let grass_id: u32 = 0x0000_5678;
    let ltex = build_record(
        b"LTEX",
        ltex_id,
        &[(b"GNAM", grass_id.to_le_bytes().to_vec())],
    );
    let group = wrap_group(b"LTEX", &ltex);
    let mut esm = tes4_with_hedr(1.71); // Skyrim
    esm.extend_from_slice(&group);

    let index = parse_esm(&esm).expect("synthetic Skyrim LTEX parses");
    assert_eq!(
        index.cells.landscape_grasses.get(&ltex_id),
        Some(&vec![grass_id]),
        "LTEX.GNAM must survive as the layer's authored GRAS reference (#4642: as a 1-entry array)"
    );
}

/// #6048 — a Skyrim or FO4 LTEX names its Havok material by MATT form; the
/// MATT arm hashes the record's `MNAM` name (BSCRC32, lowercase) to the id
/// the game's collision shapes carry. The expected ids are nif.xml's
/// `SKY_HAV_MAT_STONE` / `SKY_HAV_MAT_GRASS`, which FO4's Havok blobs carry
/// too. Starfield MATTs are routed but resolve to nothing: unmeasured.
#[test]
fn matt_names_hash_to_the_skyrim_and_fo4_havok_material_id() {
    let matt = |id: u32, name: &str| {
        build_record(
            b"MATT",
            id,
            &[
                (b"EDID", b"MaterialTest\0".to_vec()),
                (b"MNAM", format!("{name}\0").into_bytes()),
            ],
        )
    };
    let mut body = matt(0x0001_2F34, "Stone");
    body.extend(matt(0x0001_2F46, "Grass"));
    body.extend(matt(0x0001_2F47, ""));
    let group = wrap_group(b"MATT", &body);

    let mut esm = tes4_with_hedr(1.71); // Skyrim
    esm.extend_from_slice(&group);
    let index = parse_esm(&esm).expect("synthetic Skyrim MATT parses");
    assert_eq!(index.game, GameKind::Skyrim);
    let ids = &index.cells.material_type_havok;
    assert_eq!(ids.get(&0x0001_2F34), Some(&3_741_512_247), "SKY_HAV_MAT_STONE");
    assert_eq!(ids.get(&0x0001_2F46), Some(&1_848_600_814), "SKY_HAV_MAT_GRASS");
    assert_eq!(ids.len(), 2, "an empty MNAM names no material: {ids:?}");

    let mut esm = tes4_with_hedr(1.0); // FO4
    esm.extend_from_slice(&group);
    let index = parse_esm(&esm).expect("synthetic FO4 MATT parses");
    assert_eq!(index.game, GameKind::Fallout4);
    let ids = &index.cells.material_type_havok;
    assert_eq!(ids.get(&0x0001_2F34), Some(&3_741_512_247), "FO4 Stone");
    assert_eq!(ids.get(&0x0001_2F46), Some(&1_848_600_814), "FO4 Grass");

    let mut esm = tes4_with_hedr(0.96); // Starfield
    esm.extend_from_slice(&group);
    let index = parse_esm(&esm).expect("synthetic Starfield MATT parses");
    assert_eq!(index.game, GameKind::Starfield);
    assert!(index.cells.material_type_havok.is_empty());
}

#[test]
fn scen_group_dispatches_into_typed_scene_index() {
    let scene = build_record(
        b"SCEN",
        0x000B_ECD4,
        &[
            (b"EDID", b"MQ101Scene1\0".to_vec()),
            (b"FNAM", 5u32.to_le_bytes().to_vec()),
            (b"HNAM", Vec::new()),
            (b"NAM0", b"Cart ride\0".to_vec()),
            (b"NEXT", Vec::new()),
            (b"NEXT", Vec::new()),
            (b"WNAM", 240u32.to_le_bytes().to_vec()),
            (b"HNAM", Vec::new()),
            (b"ALID", 12u32.to_le_bytes().to_vec()),
            (b"LNAM", 1u32.to_le_bytes().to_vec()),
            (b"DNAM", 26u32.to_le_bytes().to_vec()),
            (b"ANAM", 2u16.to_le_bytes().to_vec()),
            (b"INAM", 120u32.to_le_bytes().to_vec()),
            (b"SNAM", 0u32.to_le_bytes().to_vec()),
            (b"ENAM", 0u32.to_le_bytes().to_vec()),
            (b"SNAM", 2.5f32.to_le_bytes().to_vec()),
            (b"ANAM", Vec::new()),
            (b"PNAM", 0x0003_372Bu32.to_le_bytes().to_vec()),
            (b"INAM", 120u32.to_le_bytes().to_vec()),
        ],
    );
    let group = wrap_group(b"SCEN", &scene);
    let mut esm = build_record(b"TES4", 0, &[]);
    esm.extend_from_slice(&group);

    let index = parse_esm(&esm).expect("parse synthetic SCEN");
    let scene = index.scenes.get(&0x000B_ECD4).expect("SCEN indexed");
    assert_eq!(scene.editor_id, "MQ101Scene1");
    assert_eq!(scene.quest_form_id, Some(0x0003_372B));
    assert_eq!(scene.phases.len(), 1);
    assert_eq!(scene.actors.len(), 1);
    assert_eq!(scene.actions.len(), 1);
    assert_eq!(scene.actions[0].action_type, SceneActionType::Timer);
    assert_eq!(scene.actions[0].timer_seconds, Some(2.5));
    assert_eq!(scene.last_action_index, Some(120));
}

/// Regression: #631 / FNV-D2-03 — `DIAL` records with a nested
/// Topic Children sub-GRUP (`group_type == 7`, label = parent
/// DIAL form_id) must populate `DialRecord.infos` with each
/// child INFO record. Pre-fix the generic `extract_records`
/// walker filtered on `expected_type == "DIAL"` and silently
/// skipped every INFO; every DIAL arrived as an empty shell.
///
/// Fixture builds:
///   GRUP type=0 label="DIAL"
///     DIAL record (form_id 0xCAFE, EDID="MQGreeting", FULL="Hello")
///     GRUP type=7 label=0xCAFE
///       INFO (0x1001, NAM1="Welcome", TRDT emotion=3/response#=5, PNAM=0)
///       INFO (0x1002, NAM1="Wait outside.", PNAM=0x1001)
///
/// Asserts both INFOs land on the parent DIAL with their
/// authored fields.
#[test]
fn dial_topic_children_walked_into_dialogue_infos() {
    // Two INFO records inside the Topic Children sub-GRUP.
    let info_1 = build_record(
        b"INFO",
        0x1001,
        &[
            // TES4 authors TRDT before NAM1 within a response segment
            // (xEdit's `wbRStruct('Response', [TRDT, NAM1, NAM2])`) —
            // #3616 makes a fresh TRDT start a new segment, so this
            // fixture's sub-record order now matters and is corrected to
            // match real data, not just this record's own field values.
            // TES4 TRDT (16 B): EmotionType(u32)=3 (EMO_Fear) +
            // EmotionValue(i32) + unused[4] + Response number(u8)=5 @12
            // + unused[3]. Byte 0 is the emotion, NOT a response number
            // (#1304).
            (
                b"TRDT",
                vec![3, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 5, 0, 0, 0],
            ),
            (b"NAM1", b"Welcome\0".to_vec()),
            (b"PNAM", 0u32.to_le_bytes().to_vec()),
        ],
    );
    let info_2 = build_record(
        b"INFO",
        0x1002,
        &[
            (b"NAM1", b"Wait outside.\0".to_vec()),
            (b"PNAM", 0x1001u32.to_le_bytes().to_vec()),
        ],
    );

    // Topic Children sub-GRUP: group_type = 7, label = parent
    // DIAL form_id (0xCAFE) packed as little-endian bytes.
    let topic_children = {
        let mut content = Vec::new();
        content.extend_from_slice(&info_1);
        content.extend_from_slice(&info_2);
        let total = 24 + content.len();
        let mut buf = Vec::new();
        buf.extend_from_slice(b"GRUP");
        buf.extend_from_slice(&(total as u32).to_le_bytes());
        buf.extend_from_slice(&0xCAFEu32.to_le_bytes()); // label
        buf.extend_from_slice(&7u32.to_le_bytes()); // Topic Children
        buf.extend_from_slice(&[0u8; 8]); // stamp
        buf.extend_from_slice(&content);
        buf
    };

    // DIAL record + its Topic Children sub-GRUP, wrapped in the
    // top-level "DIAL" GRUP.
    let dial = build_record(
        b"DIAL",
        0xCAFE,
        &[
            (b"EDID", b"MQGreeting\0".to_vec()),
            (b"FULL", b"Hello\0".to_vec()),
        ],
    );
    let mut top_content = Vec::new();
    top_content.extend_from_slice(&dial);
    top_content.extend_from_slice(&topic_children);

    let top_total = 24 + top_content.len();
    let mut top_grup = Vec::new();
    top_grup.extend_from_slice(b"GRUP");
    top_grup.extend_from_slice(&(top_total as u32).to_le_bytes());
    top_grup.extend_from_slice(b"DIAL");
    top_grup.extend_from_slice(&0u32.to_le_bytes()); // top group
    top_grup.extend_from_slice(&[0u8; 8]);
    top_grup.extend_from_slice(&top_content);

    // TES4 dummy header so parse_esm reaches the DIAL group.
    let mut buf = build_record(b"TES4", 0, &[]);
    buf.extend_from_slice(&top_grup);
    let index = parse_esm(&buf).expect("parse_esm");

    let dial = index.dialogues.get(&0xCAFE).expect("DIAL indexed");
    assert_eq!(dial.editor_id, "MQGreeting");
    assert_eq!(dial.full_name, "Hello");
    assert_eq!(
        dial.infos.len(),
        2,
        "Topic Children INFOs must land on DialRecord.infos (#631)"
    );
    assert_eq!(dial.infos[0].form_id, 0x1001);
    assert_eq!(dial.infos[0].response_text, "Welcome");
    // TRDT byte 0 is the EmotionType (3 = EMO_Fear), not a response
    // number; the real response index is at offset 12 (#1304).
    assert_eq!(dial.infos[0].emotion_type, 3);
    assert_eq!(dial.infos[0].response_number, 5);
    assert_eq!(dial.infos[0].previous_info, 0);
    assert_eq!(dial.infos[1].form_id, 0x1002);
    assert_eq!(dial.infos[1].response_text, "Wait outside.");
    assert_eq!(
        dial.infos[1].previous_info, 0x1001,
        "INFO chain links must survive the walker (#631)"
    );
}

/// Real-data sanity for #631: opt-in load of FalloutNV.esm
/// asserts at least one DIAL has non-empty `infos`. Pre-fix the
/// whole `dialogues` map's `infos` was empty across every DIAL.
/// Stays `#[ignore]` like the rest of the real-data tests.
#[test]
#[ignore = "needs FNV game data on disk"]
fn parse_real_fnv_dial_infos_populated() {
    let path = crate::esm::test_paths::fnv_esm();
    if !path.exists() {
        crate::esm::test_paths::require_or_skip(&format!("FalloutNV.esm ({})", path.display()));
        return;
    }
    let data = std::fs::read(&path).unwrap();
    let index = parse_esm(&data).expect("parse_esm");

    let total_infos: usize = index.dialogues.values().map(|d| d.infos.len()).sum();
    let dialogues_with_infos = index
        .dialogues
        .values()
        .filter(|d| !d.infos.is_empty())
        .count();
    eprintln!(
        "FNV dialogues: {} total, {} with INFOs ({} INFOs total)",
        index.dialogues.len(),
        dialogues_with_infos,
        total_infos,
    );
    assert!(
        !index.dialogues.is_empty(),
        "FNV must ship at least one DIAL"
    );
    assert!(
        total_infos > 0,
        "FNV must surface at least one INFO across all DIALs (#631)"
    );
}

/// Regression: #2908 / ESM-D4-02. FO4/Starfield nest the whole
/// dialogue/scene tree as children of the top-level `QUST` GRUP
/// instead of shipping separate top-level `DIAL`/`SCEN` groups.
/// Pre-fix, the generic single-type `extract_records` walker used
/// for the `QUST` label silently `skip_record`d every nested DIAL /
/// INFO / SCEN it found.
///
/// Fixture builds (group_type deliberately arbitrary/non-7 —
/// `extract_quest_dialogue_scene_tree` must not depend on a specific
/// `group_type` value, since the exact FO4/Starfield nesting shape
/// isn't independently confirmed against a spec):
/// ```text
/// GRUP type=0 label="QUST"
///   QUST record (form 0x100, EDID="MQ01")
///   GRUP type=999 label=0xFFFF (arbitrary)
///     DIAL record (form 0x200, EDID="MQ01Topic")
///     GRUP type=999 label=0xFFFF (arbitrary, nested one level deeper)
///       INFO record (form 0x300, NAM1="Hello")
///   SCEN record (form 0x400, EDID="MQ01Scene1")
/// ```
///
/// Parsed through `parse_esm_with_load_order` with a non-identity
/// remap (plugin loaded at global slot 2) so every FormID asserted
/// below also pins the plugin-local → global crossing (#1666-style
/// REMAP coverage), not just record routing.
#[test]
fn qust_group_walks_nested_dial_info_scen() {
    let fid = |local: u32| 0x0100_0000 | local;
    let global = |local: u32| 0x0200_0000 | local;

    let qust = build_record(b"QUST", fid(0x100), &[(b"EDID", b"MQ01\0".to_vec())]);
    let dial = build_record(b"DIAL", fid(0x200), &[(b"EDID", b"MQ01Topic\0".to_vec())]);
    let info = build_record(b"INFO", fid(0x300), &[(b"NAM1", b"Hello\0".to_vec())]);
    let scen = build_record(b"SCEN", fid(0x400), &[(b"EDID", b"MQ01Scene1\0".to_vec())]);

    let innermost = wrap_sub_group(*b"\xff\xff\x00\x00", 999, &info);
    let mut dial_children = Vec::new();
    dial_children.extend_from_slice(&dial);
    dial_children.extend_from_slice(&innermost);
    let quest_children = wrap_sub_group(*b"\xff\xff\x00\x00", 999, &dial_children);

    // `wrap_group` just wraps whatever bytes it's given in a top-level
    // GRUP — it isn't limited to a single record, so the concatenated
    // QUST + nested-tree + SCEN payload passes straight through.
    let mut top_content = Vec::new();
    top_content.extend_from_slice(&qust);
    top_content.extend_from_slice(&quest_children);
    top_content.extend_from_slice(&scen);
    let top_grup = wrap_group(b"QUST", &top_content);

    let mut esm = build_record(b"TES4", 0, &[]);
    esm.extend_from_slice(&top_grup);

    let index = parse_esm_with_load_order(&esm, Some(FormIdRemap::regular(2, vec![0])))
        .expect("parse synthetic QUST tree");

    assert_eq!(index.quests.len(), 1, "QUST must still be indexed");
    assert!(
        index.quests.contains_key(&global(0x100)),
        "QUST FormID must cross the plugin-local -> global remap"
    );

    let dial = index
        .dialogues
        .get(&global(0x200))
        .expect("nested DIAL must be indexed, not skip_record'd (#2908)");
    assert_eq!(dial.editor_id, "MQ01Topic");
    assert_eq!(
        dial.infos.len(),
        1,
        "nested INFO must attach to its parent DIAL regardless of group_type/depth"
    );
    assert_eq!(dial.infos[0].form_id, global(0x300));

    let scene = index
        .scenes
        .get(&global(0x400))
        .expect("SCEN sibling to the nested DIAL tree must still be indexed");
    assert_eq!(scene.editor_id, "MQ01Scene1");
}

/// Real-data oracle for #2908: the vanilla FO4 master must surface
/// dialogues/scenes through the QUST-nested tree. Pre-fix,
/// `index.dialogues` and `index.scenes` were both empty on FO4 (the
/// audit's own measured evidence: 117,230 records dropped).
#[test]
#[ignore = "needs FO4 game data on disk"]
fn parse_real_fo4_dialogues_and_scenes_populated() {
    let path = crate::esm::test_paths::fo4_esm();
    if !path.exists() {
        crate::esm::test_paths::require_or_skip(&format!("Fallout4.esm ({})", path.display()));
        return;
    }
    let data = std::fs::read(&path).unwrap();
    let index = parse_esm(&data).expect("parse_esm");

    eprintln!(
        "FO4: {} quests, {} dialogues, {} scenes",
        index.quests.len(),
        index.dialogues.len(),
        index.scenes.len(),
    );
    assert!(
        !index.quests.is_empty(),
        "FO4 must ship at least one QUST — this arm already worked pre-fix"
    );
    assert!(
        !index.dialogues.is_empty(),
        "FO4 QUST-nested DIAL tree must be reachable (#2908)"
    );
    assert!(
        !index.scenes.is_empty(),
        "FO4 QUST-nested SCEN tree must be reachable (#2908)"
    );
}

/// Real-data oracle for #2908 on Starfield — same shape as the FO4
/// oracle above. Starfield ships top-level DIAL/SCEN GRUP labels but
/// empty; the real content is under QUST here too.
#[test]
#[ignore = "needs Starfield game data on disk"]
fn parse_real_starfield_dialogues_and_scenes_populated() {
    let path = crate::esm::test_paths::starfield_esm();
    if !path.exists() {
        crate::esm::test_paths::require_or_skip(&format!("Starfield.esm ({})", path.display()));
        return;
    }
    let data = std::fs::read(&path).unwrap();
    let index = parse_esm(&data).expect("parse_esm");

    eprintln!(
        "Starfield: {} quests, {} dialogues, {} scenes",
        index.quests.len(),
        index.dialogues.len(),
        index.scenes.len(),
    );
    assert!(
        !index.dialogues.is_empty(),
        "Starfield QUST-nested DIAL tree must be reachable (#2908)"
    );
    assert!(
        !index.scenes.is_empty(),
        "Starfield QUST-nested SCEN tree must be reachable (#2908)"
    );
}

/// Parse the real FalloutNV.esm and verify record counts. Skipped on
/// machines without the game data — opt in with `cargo test -p
/// byroredux-plugin -- --ignored`.
///
/// The thresholds are deliberately conservative: FNV ships with ~1700
/// weapons, ~1800 armor pieces, ~5000 misc items, ~3300 NPCs, ~120 races
/// (a lot of variants), ~70 classes, ~250 factions, and a few hundred
/// globals/game settings. We just check we're in the right order of
/// magnitude — exact numbers drift with patches.
#[test]
#[ignore = "needs FNV game data on disk"]
fn parse_real_fnv_esm_record_counts() {
    let path = crate::esm::test_paths::fnv_esm();
    if !path.exists() {
        crate::esm::test_paths::require_or_skip(&format!("FalloutNV.esm ({})", path.display()));
        return;
    }
    let data = std::fs::read(&path).unwrap();
    let index = parse_esm(&data).expect("parse_esm");

    eprintln!(
        "FNV index: {} items, {} containers, {} LVLI, {} LVLN, {} NPCs, \
         {} races, {} classes, {} factions, {} globals, {} game settings",
        index.items.len(),
        index.containers.len(),
        index.leveled_items.len(),
        index.leveled_npcs.len(),
        index.npcs.len(),
        index.races.len(),
        index.classes.len(),
        index.factions.len(),
        index.globals.len(),
        index.game_settings.len(),
    );

    // Floors based on actual FNV.esm counts (April 2026 patch revision):
    // items=2643 containers=2478 LVLI=2738 LVLN=365 NPCs=3816 races=22
    // classes=74 factions=682 globals=218 game_settings=648.
    // Each floor is a couple percent below the observed count so the test
    // stays stable across DLC patches without becoming meaningless.
    assert!(
        index.items.len() > 2500,
        "expected >2.5k items, got {}",
        index.items.len()
    );
    assert!(
        index.containers.len() > 2000,
        "expected >2k containers, got {}",
        index.containers.len()
    );
    assert!(
        index.leveled_items.len() > 2000,
        "expected >2k leveled item lists, got {}",
        index.leveled_items.len()
    );
    assert!(
        index.leveled_npcs.len() > 250,
        "expected >250 leveled NPC lists, got {}",
        index.leveled_npcs.len()
    );
    assert!(
        index.npcs.len() > 3000,
        "expected >3k NPCs, got {}",
        index.npcs.len()
    );
    assert!(
        index.races.len() >= 15,
        "expected ≥15 races, got {}",
        index.races.len()
    );
    assert!(
        index.classes.len() > 50,
        "expected >50 classes, got {}",
        index.classes.len()
    );
    assert!(
        index.factions.len() > 500,
        "expected >500 factions, got {}",
        index.factions.len()
    );
    assert!(
        index.globals.len() > 150,
        "expected >150 globals, got {}",
        index.globals.len()
    );
    assert!(
        index.game_settings.len() > 500,
        "expected >500 game settings, got {}",
        index.game_settings.len()
    );

    // Supplementary records (#458). Floors based on a live FNV.esm
    // parse run on the April 2026 patch — each floor sits a few
    // percent below the observed count so DLC patches stay green.
    //
    // Observed on FalloutNV.esm:
    //   WATR=78, NAVI=1, NAVM=4771 (the per-cell NAVM drain landed in
    //   #1272; pre-fix this counted 0 because NAVM entries live nested
    //   under CELL children groups on FO3/FNV, not at top level),
    //   REGN=276, ECZN=17, LGTM=31, HDPT=61, EYES=12, HAIR=67.
    eprintln!(
        "FNV misc: {} water, {} navi, {} navm, {} region, {} eczn, \
         {} lgtm, {} hdpt, {} eyes, {} hair",
        index.waters.len(),
        index.navi_info.len(),
        index.navmeshes.len(),
        index.regions.len(),
        index.encounter_zones.len(),
        index.lighting_templates.len(),
        index.head_parts.len(),
        index.eyes.len(),
        index.hair.len(),
    );
    assert!(
        index.waters.len() >= 50,
        "expected ≥50 WATR water types, got {}",
        index.waters.len()
    );
    assert_eq!(
        index.navi_info.len(),
        1,
        "expected exactly 1 NAVI master (FNV ships one), got {}",
        index.navi_info.len()
    );
    // #2341 / NAVM-01 — a real assertion in place of the eprintln-only
    // count, so a regression in the per-cell NAVM drain (#1272) is
    // actually caught instead of only visible with --nocapture.
    assert!(
        index.navmeshes.len() >= 4000,
        "expected ≥4000 NAVM navmeshes, got {}",
        index.navmeshes.len()
    );
    assert!(
        index.regions.len() >= 200,
        "expected ≥200 REGN regions, got {}",
        index.regions.len()
    );
    assert!(
        index.encounter_zones.len() >= 10,
        "expected ≥10 ECZN encounter zones, got {}",
        index.encounter_zones.len()
    );
    assert!(
        index.lighting_templates.len() >= 20,
        "expected ≥20 LGTM templates, got {}",
        index.lighting_templates.len()
    );
    assert!(
        index.head_parts.len() >= 40,
        "expected ≥40 HDPT head parts, got {}",
        index.head_parts.len()
    );
    assert!(
        index.eyes.len() >= 8,
        "expected ≥8 EYES definitions, got {}",
        index.eyes.len()
    );
    assert!(
        index.hair.len() >= 50,
        "expected ≥50 HAIR definitions, got {}",
        index.hair.len()
    );

    // #519 — AVIF actor-value records. FNV ships ~70 vanilla
    // AVIFs (7 SPECIAL + 13 governed skills + ~50 derived
    // resources/resistances/VATS targets); audit floor of 30
    // is the conservative threshold from the issue body.
    eprintln!("FNV AVIF: {} actor values", index.actor_values.len());
    assert!(
        index.actor_values.len() >= 30,
        "expected ≥30 AVIF actor values, got {}",
        index.actor_values.len()
    );
    // Sanity: FNV ships AVIFs under the "AV<Name>" convention
    // (AVStrength, AVAgility, AVBigGuns, …). Verify both that
    // the EDIDs round-trip non-empty *and* that the SPECIAL
    // attribute set is present.
    let nonempty = index
        .actor_values
        .values()
        .filter(|av| !av.editor_id.is_empty())
        .count();
    assert!(
        nonempty >= 30,
        "expected ≥30 AVIFs with non-empty editor_id, got {nonempty}"
    );
    for special in [
        "AVStrength",
        "AVPerception",
        "AVEndurance",
        "AVCharisma",
        "AVIntelligence",
        "AVAgility",
        "AVLuck",
    ] {
        let found = index
            .actor_values
            .values()
            .any(|av| av.editor_id == special);
        assert!(found, "expected SPECIAL AVIF '{special}' to be indexed");
    }

    // #629 / FNV-D2-01 — ENCH dispatch. Pre-fix the entire
    // top-level group fell through to the catch-all skip and every
    // weapon EITM dangled. FNV ships ~150 ENCH records (Pulse Gun,
    // This Machine, Holorifle, the energy-weapon variants, and
    // armor-side enchants); the floor is conservative against DLC
    // patch drift.
    eprintln!("FNV ENCH: {} enchantments", index.enchantments.len());
    assert!(
        index.enchantments.len() >= 50,
        "expected ≥50 ENCH enchantments, got {}",
        index.enchantments.len()
    );

    // Spot-check a known FNV item: Varmint Rifle (form 0x0007EA24) should
    // be a Weapon kind. Hard `.expect` (not a silent `if let`) so a
    // regression in this parse path fails loudly instead of no-op'ing.
    // Pre-fix this keyed on 0x000086A8 — a FormID that does not exist in
    // FalloutNV.esm — so the `if let` never matched and the whole
    // spot-check was dead. FNV-D4-03 / #2081.
    let varmint = index
        .items
        .get(&0x0007EA24)
        .expect("Varmint Rifle (0x0007EA24) must be indexed from FalloutNV.esm");
    eprintln!(
        "Varmint Rifle: {:?} kind={}",
        varmint.common.editor_id,
        varmint.kind.label()
    );
    assert_eq!(varmint.kind.label(), "WEAP");

    // Spot-check that NCR faction exists (FNV form 0x000A46E7 — name varies
    // by patch; just check there is a faction with "NCR" in its full name).
    let has_ncr = index
        .factions
        .values()
        .any(|f| f.full_name.contains("NCR") || f.editor_id.starts_with("NCR"));
    assert!(has_ncr, "expected an NCR-related faction");
}

/// Regression: #445 — the load-order remap routes each record's
/// own FormID through its plugin's global load-order slot. A
/// synthetic "DLC" with plugin_index=2 writes a self-referencing
/// form 0x0100_BEEF (mod_index=1 == num_masters=1 → self), which
/// under remap lands as 0x0200_BEEF in the global map.
#[test]
fn parse_esm_with_load_order_remaps_self_form_ids() {
    let mut subs: Vec<(&[u8; 4], Vec<u8>)> = Vec::new();
    subs.push((b"EDID", b"TestWeap\0".to_vec()));
    subs.push((b"VMAD", {
        let mut v = Vec::new();
        v.extend_from_slice(&5i16.to_le_bytes()); // version
        v.extend_from_slice(&2i16.to_le_bytes()); // objectFormat
        v.extend_from_slice(&1u16.to_le_bytes()); // scriptCount
        v.extend_from_slice(&1u16.to_le_bytes());
        v.extend_from_slice(b"S");
        v.push(0); // script status
        v.extend_from_slice(&1u16.to_le_bytes()); // propCount
        v.extend_from_slice(&6u16.to_le_bytes());
        v.extend_from_slice(b"Target");
        v.push(1); // Object
        v.push(0); // property status
        v.extend_from_slice(&0u16.to_le_bytes());
        v.extend_from_slice(&(-1i16).to_le_bytes());
        v.extend_from_slice(&0x0100_CAFEu32.to_le_bytes()); // DLC self-ref
        v
    }));
    subs.push((b"DATA", {
        let mut d = Vec::new();
        d.extend_from_slice(&100u32.to_le_bytes()); // value
        d.extend_from_slice(&0u32.to_le_bytes()); // health
        d.extend_from_slice(&2.0f32.to_le_bytes()); // weight
        d.extend_from_slice(&20u16.to_le_bytes()); // damage
        d.push(8);
        d.push(0);
        d
    }));
    // In-file form_id 0x0100_BEEF — mod_index=1, which for a DLC
    // with one master equals its self-index.
    let record = build_record(b"WEAP", 0x0100_BEEF, &subs);
    let group = wrap_group(b"WEAP", &record);
    let mut tes4 = build_record(b"TES4", 0, &[]);
    tes4.extend_from_slice(&group);

    // Load this synthetic "DLC" at plugin_index=2 with Fallout3
    // (plugin_index=0) as its single master.
    let remap = super::super::reader::FormIdRemap::regular(2, vec![0]);
    let index = parse_esm_with_load_order(&tes4, Some(remap)).unwrap();
    assert_eq!(index.items.len(), 1);
    let remapped_key = 0x0200_BEEFu32;
    assert!(
        index.items.contains_key(&remapped_key),
        "DLC self-ref 0x0100_BEEF must remap to global 0x0200_BEEF at plugin_index=2 (#445)"
    );
    // The pre-remap key must NOT be present.
    assert!(
        !index.items.contains_key(&0x0100_BEEF),
        "raw pre-remap FormID must not leak through once the remap is installed"
    );
    let vmad = index.items[&remapped_key]
        .common
        .script_instance
        .as_ref()
        .expect("WEAP VMAD retained");
    assert_eq!(
        vmad.scripts[0].object_form_id("Target"),
        Some(0x0200_CAFE),
        "VMAD Object properties must land in the same global space as record keys",
    );
}

/// Regression: #443 — a top-level `SCPT` GRUP must dispatch to
/// `parse_scpt` and land in `EsmIndex.scripts`. Pre-fix the whole
/// group fell through to the catch-all skip so every NPC / item
/// `SCRI` FormID cross-reference dangled.
#[test]
fn scpt_group_dispatches_to_scripts_map() {
    let mut schr = Vec::new();
    schr.extend_from_slice(&0u32.to_le_bytes()); // pad
    schr.extend_from_slice(&0u32.to_le_bytes()); // num_refs
    schr.extend_from_slice(&42u32.to_le_bytes()); // compiled_size
    schr.extend_from_slice(&0u32.to_le_bytes()); // var_count
    schr.extend_from_slice(&0u16.to_le_bytes()); // object
    schr.extend_from_slice(&0u32.to_le_bytes()); // flags (FO3 u32 tail)
    let subs: Vec<(&[u8; 4], Vec<u8>)> = vec![
        (b"EDID", b"DummyScript\0".to_vec()),
        (b"SCHR", schr),
        (b"SCDA", vec![0u8; 42]),
    ];
    let record = build_record(b"SCPT", 0xBEEF_0003, &subs);
    let group = wrap_group(b"SCPT", &record);
    let mut tes4 = build_record(b"TES4", 0, &[]);
    tes4.extend_from_slice(&group);
    let index = parse_esm(&tes4).unwrap();
    assert_eq!(index.scripts.len(), 1, "SCPT must land in scripts map");
    let scpt = index.scripts.get(&0xBEEF_0003).expect("SCPT indexed");
    assert_eq!(scpt.editor_id, "DummyScript");
    assert_eq!(scpt.compiled_size, 42);
    assert_eq!(scpt.compiled.len(), 42);
}

/// Regression: #519 — a top-level `AVIF` GRUP must dispatch to
/// `parse_avif` and land in `EsmIndex.actor_values`. Pre-fix the
/// whole group fell through to the catch-all skip, so every NPC
/// `skill_bonuses` cross-ref, BOOK skill-book teach ref, and
/// AVIF-keyed condition predicate dangled.
#[test]
fn avif_group_dispatches_to_actor_values_map() {
    let mut avsk = Vec::new();
    avsk.extend_from_slice(&1.0f32.to_le_bytes());
    avsk.extend_from_slice(&0.0f32.to_le_bytes());
    avsk.extend_from_slice(&1.5f32.to_le_bytes());
    avsk.extend_from_slice(&2.0f32.to_le_bytes());
    let subs: Vec<(&[u8; 4], Vec<u8>)> = vec![
        (b"EDID", b"SmallGuns\0".to_vec()),
        (b"FULL", b"Small Guns\0".to_vec()),
        (b"CNAM", 1u32.to_le_bytes().to_vec()),
        (b"AVSK", avsk),
    ];
    let record = build_record(b"AVIF", 0xBEEF_002B, &subs);
    let group = wrap_group(b"AVIF", &record);
    let mut tes4 = build_record(b"TES4", 0, &[]);
    tes4.extend_from_slice(&group);
    let index = parse_esm(&tes4).unwrap();

    assert_eq!(
        index.actor_values.len(),
        1,
        "AVIF must populate the actor_values map"
    );
    let avif = index.actor_values.get(&0xBEEF_002B).expect("AVIF indexed");
    assert_eq!(avif.editor_id, "SmallGuns");
    assert_eq!(avif.full_name, "Small Guns");
    assert_eq!(avif.category, 1);
    assert!(avif.skill_scaling.is_some());
}

/// Regression: #1568 / SF-D4-02 — a top-level `PDCL` GRUP (Starfield
/// `BGSProjectedDecal`) has no consumer yet. It must be CONSCIOUSLY
/// skipped: named in the `skipped_unconsumed_groups` telemetry (not lost
/// in the anonymous `_ => skip_group` catch-all) and never routed into
/// `cells.statics` (decals carry no MODL). Pre-fix the whole group fell
/// through the catch-all and the 1846 Cydonia decal REFRs dangled with
/// zero signal.
#[test]
fn pdcl_group_consciously_skipped_and_counted() {
    let pdcl: [u8; 4] = *b"PDCL";
    let subs: Vec<(&[u8; 4], Vec<u8>)> = vec![(b"EDID", b"DecalGrime01\0".to_vec())];
    let record = build_record(b"PDCL", 0xBEEF_00DE, &subs);
    let group = wrap_group(b"PDCL", &record);
    let mut tes4 = build_record(b"TES4", 0, &[]);
    tes4.extend_from_slice(&group);
    let index = parse_esm(&tes4).unwrap();

    // Counted in telemetry — named, not silently dropped.
    assert!(
        index.skipped_unconsumed_groups.contains(&pdcl),
        "PDCL must be recorded in skip telemetry, not lost to the catch-all"
    );
    // Warned-once: a single PDCL group records exactly one entry, no
    // per-record spam (matches the warned_scol / warned_movs contract).
    assert_eq!(
        index
            .skipped_unconsumed_groups
            .iter()
            .filter(|&&l| l == pdcl)
            .count(),
        1,
        "PDCL skip must be recorded once per parse, not per record"
    );
    // Never routed into statics — decals have no MODL.
    assert!(
        !index.cells.statics.contains_key(&0xBEEF_00DE),
        "PDCL must not leak into cells.statics"
    );
}

/// Regression: #3722 — a top-level GRUP with NO dispatch arm at all (the
/// anonymous `_ => skip_group` catch-all, not one of the named
/// consciously-skipped labels like `PDCL`) must still land in
/// `skipped_unconsumed_groups`. Pre-fix the catch-all silently discarded
/// the label entirely — the routing-coverage signal (95 unrouted labels on
/// Starfield) was invisible at runtime and had to be computed externally.
#[test]
fn genuinely_unrouted_label_is_recorded_in_skip_telemetry() {
    let unrouted: [u8; 4] = *b"ZZZZ"; // not a real Bethesda FourCC; no dispatch arm anywhere
    let record = build_record(
        b"ZZZZ",
        0xBEEF_00FF,
        &[(b"EDID", b"NotARealRecord\0".to_vec())],
    );
    let group = wrap_group(b"ZZZZ", &record);
    let mut tes4 = build_record(b"TES4", 0, &[]);
    tes4.extend_from_slice(&group);
    let index = parse_esm(&tes4).unwrap();

    assert!(
        index.skipped_unconsumed_groups.contains(&unrouted),
        "an unrouted label must be recorded in skip telemetry, not lost to the anonymous catch-all"
    );
}

/// Regression: #3722 sibling — an unrouted label must be deduplicated in
/// `skipped_unconsumed_groups`: one entry per distinct label, not one per
/// group occurrence, matching the O(distinct labels) cost the fix targets.
#[test]
fn genuinely_unrouted_label_is_recorded_once_across_multiple_groups() {
    let unrouted: [u8; 4] = *b"ZZZZ";
    let record_a = build_record(b"ZZZZ", 0xBEEF_0001, &[]);
    let record_b = build_record(b"ZZZZ", 0xBEEF_0002, &[]);
    let mut tes4 = build_record(b"TES4", 0, &[]);
    tes4.extend_from_slice(&wrap_group(b"ZZZZ", &record_a));
    tes4.extend_from_slice(&wrap_group(b"ZZZZ", &record_b));
    let index = parse_esm(&tes4).unwrap();

    assert_eq!(
        index
            .skipped_unconsumed_groups
            .iter()
            .filter(|&&l| l == unrouted)
            .count(),
        1,
        "a repeated unrouted label must be recorded once per parse, not once per group"
    );
}

/// Regression: #442 — a top-level `CREA` GRUP must dispatch to
/// `parse_npc` (schema is NPC_-shaped) and land in
/// `EsmIndex.creatures`. Pre-fix the whole group fell through to
/// the catch-all skip.
#[test]
fn crea_group_dispatches_to_creatures_map() {
    let subs: Vec<(&[u8; 4], Vec<u8>)> = vec![
        (b"EDID", b"Radroach\0".to_vec()),
        (b"FULL", b"Radroach\0".to_vec()),
        (b"MODL", b"Creatures\\Radroach.nif\0".to_vec()),
    ];
    let record = build_record(b"CREA", 0xBEEF_0001, &subs);
    let group = wrap_group(b"CREA", &record);

    let mut tes4 = build_record(b"TES4", 0, &[]);
    tes4.extend_from_slice(&group);
    let index = parse_esm(&tes4).unwrap();

    assert_eq!(
        index.creatures.len(),
        1,
        "CREA must populate the creatures map"
    );
    let crea = index.creatures.get(&0xBEEF_0001).expect("CREA indexed");
    assert_eq!(crea.editor_id, "Radroach");
    assert_eq!(crea.full_name, "Radroach");
    assert_eq!(crea.model_path, "Creatures\\Radroach.nif");
    // CREA must not leak into NPC_'s map.
    assert!(index.npcs.is_empty());
}

/// #3384 — the load-order driver merges `EsmIndex::default()` when a plugin
/// fails to parse. `merge_from` used to adopt that empty index's
/// `character_rules` wholesale, so a parse failure in the *last* plugin
/// switched the whole character layer off: `CharacterRulesProfile::NONE`
/// yields `NpcStatModel::None`, `derive_npc_actor_values` returns empty for
/// every actor in every cell, and no `CharacterRuleset` is built.
#[test]
fn merge_from_keeps_the_profile_when_a_later_plugin_fails_to_parse() {
    let mut merged = EsmIndex::default();
    let good = EsmIndex {
        character_rules: CharacterRulesProfile::FALLOUT_NEW_VEGAS,
        game: GameKind::Fallout3NV,
        ..Default::default()
    };
    merged.merge_from(good);
    assert_eq!(
        merged.character_rules,
        CharacterRulesProfile::FALLOUT_NEW_VEGAS
    );

    // The failed plugin's stand-in.
    merged.merge_from(EsmIndex::default());

    assert_eq!(
        merged.character_rules,
        CharacterRulesProfile::FALLOUT_NEW_VEGAS,
        "an information-free index must not erase the character policy (#3384)"
    );
    assert_ne!(
        merged.character_rules.npc_stat_model(),
        byroredux_core::character::NpcStatModel::None,
        "the whole character layer would be off"
    );
}

/// The FO3/FNV split is a bare `HEDR < 1.0` test, so a third-party plugin
/// authored with a low HEDR would otherwise re-point an entire FNV load
/// order at the FO3 skill roster and Health curve. The base master decides.
#[test]
fn merge_from_keeps_the_first_profile_when_a_later_plugin_disagrees() {
    let mut merged = EsmIndex::default();
    let base = EsmIndex {
        character_rules: CharacterRulesProfile::FALLOUT_NEW_VEGAS,
        ..Default::default()
    };
    merged.merge_from(base);

    let odd = EsmIndex {
        character_rules: CharacterRulesProfile::FALLOUT3,
        ..Default::default()
    };
    merged.merge_from(odd);

    assert_eq!(
        merged.character_rules,
        CharacterRulesProfile::FALLOUT_NEW_VEGAS,
        "a later plugin must not re-point the load order's character rules"
    );
}

/// A genuine first population still works — the field starts at `NONE` and
/// the first plugin that carries a real profile supplies it.
#[test]
fn merge_from_adopts_the_first_real_profile() {
    let mut merged = EsmIndex::default();
    assert_eq!(merged.character_rules, CharacterRulesProfile::NONE);
    merged.merge_from(EsmIndex::default());

    let mut good = EsmIndex {
        character_rules: CharacterRulesProfile::SKYRIM,
        game: GameKind::Skyrim,
        ..Default::default()
    };
    // #3403 — must be observably non-empty (`total() > 0`), or
    // `merge_from`'s empty-index guard (added for `game`, matching the
    // same hazard #3384 closed for `character_rules` above) now treats
    // this exactly like a failed-parse `EsmIndex::default()` and skips
    // the `game` merge — this fixture's whole point is a *real* profile.
    good.scenes.insert(0x0000_0003, ScenRecord::default());
    merged.merge_from(good);

    assert_eq!(merged.character_rules, CharacterRulesProfile::SKYRIM);
    assert_eq!(merged.game, GameKind::Skyrim);
}

/// #3383 — `CNAM` is a CLAS FormID on `NPC_` but names an unrelated record
/// type on `CREA` (measured against vanilla: 0/1578 FNV and 0/533 FO3 CREA
/// `CNAM`s resolve to a CLAS record; 793/197 resolve to an IPDS). `parse_npc`
/// is shared, so the foreign FormID landed in `class_form_id` and reached
/// `Background.class_form_id` on ~990 creature entities, where `GetIsClass`
/// would compare it against real class FormIDs. Creatures must carry no
/// class rather than a confidently wrong one.
#[test]
fn crea_does_not_adopt_cnam_as_a_class_form_id() {
    let subs: Vec<(&[u8; 4], Vec<u8>)> = vec![
        (b"EDID", b"Radroach\0".to_vec()),
        // On CREA this is not a class; on NPC_ the identical bytes are.
        (b"CNAM", 0xBEEF_0999u32.to_le_bytes().to_vec()),
    ];
    let record = build_record(b"CREA", 0xBEEF_0002, &subs);
    let group = wrap_group(b"CREA", &record);
    let mut tes4 = build_record(b"TES4", 0, &[]);
    tes4.extend_from_slice(&group);
    let index = parse_esm(&tes4).unwrap();

    let crea = index.creatures.get(&0xBEEF_0002).expect("CREA indexed");
    assert!(crea.is_creature, "the CREA arm must mark the record");
    assert_eq!(
        crea.class_form_id, 0,
        "a CREA CNAM must not be stored as a class FormID (#3383)"
    );
}

/// The control for the test above: the same subrecord on `NPC_` *is* a class
/// FormID and must still be adopted.
#[test]
fn npc_still_adopts_cnam_as_a_class_form_id() {
    let subs: Vec<(&[u8; 4], Vec<u8>)> = vec![
        (b"EDID", b"Guard\0".to_vec()),
        (b"CNAM", 0xBEEF_0999u32.to_le_bytes().to_vec()),
    ];
    let record = build_record(b"NPC_", 0xBEEF_0003, &subs);
    let group = wrap_group(b"NPC_", &record);
    let mut tes4 = build_record(b"TES4", 0, &[]);
    tes4.extend_from_slice(&group);
    let index = parse_esm(&tes4).unwrap();

    let npc = index.npcs.get(&0xBEEF_0003).expect("NPC_ indexed");
    assert!(!npc.is_creature);
    assert_eq!(npc.class_form_id, 0xBEEF_0999);
}

/// Regression: #448 — a top-level `LVLC` GRUP must dispatch to
/// `parse_leveled_list` and land in `EsmIndex.leveled_creatures`.
/// Pre-fix the whole group fell through to the catch-all skip,
/// so every FO3 encounter zone's creature spawn table came back
/// empty.
#[test]
fn lvlc_group_dispatches_to_leveled_creatures_map() {
    // LVLC shares the LVLI/LVLN layout: LVLD (u8 chance_none),
    // LVLF (u8 flags), LVLO (12 bytes: level u16 + pad u16 + form u32 + count u16 + pad u16).
    let mut subs: Vec<(&[u8; 4], Vec<u8>)> = Vec::new();
    subs.push((b"EDID", b"LL_Raider\0".to_vec()));
    subs.push((b"LVLD", vec![50u8])); // 50% chance none
    subs.push((b"LVLF", vec![1u8])); // calculate_from_all flag
    subs.push((b"LVLO", {
        let mut d = Vec::new();
        d.extend_from_slice(&1u16.to_le_bytes()); // level
        d.extend_from_slice(&0u16.to_le_bytes()); // pad
        d.extend_from_slice(&0xCAFE_F00Du32.to_le_bytes()); // form
        d.extend_from_slice(&1u16.to_le_bytes()); // count
        d.extend_from_slice(&0u16.to_le_bytes()); // pad
        d
    }));
    let record = build_record(b"LVLC", 0xBEEF_0002, &subs);
    let group = wrap_group(b"LVLC", &record);

    let mut tes4 = build_record(b"TES4", 0, &[]);
    tes4.extend_from_slice(&group);
    let index = parse_esm(&tes4).unwrap();

    assert_eq!(
        index.leveled_creatures.len(),
        1,
        "LVLC must populate the leveled_creatures map"
    );
    let lvlc = index
        .leveled_creatures
        .get(&0xBEEF_0002)
        .expect("LVLC indexed");
    assert_eq!(lvlc.editor_id, "LL_Raider");
    assert_eq!(lvlc.entries.len(), 1);
    assert_eq!(lvlc.entries[0].form_id, 0xCAFE_F00D);
    // LVLC must not leak into LVLI / LVLN.
    assert!(index.leveled_items.is_empty());
    assert!(index.leveled_npcs.is_empty());
}

/// Parse real Fallout3.esm and assert the bestiary + spawn tables
/// arrive populated. Ignored by default — opt in with
/// `cargo test -p byroredux-plugin -- --ignored`.
///
/// Sampled counts against FO3 GOTY HEDR=0.94 master on 2026-04-19:
/// 1647 NPCs, 533 creatures, 89 LVLN, 60 LVLC. Floors are set a
/// few percent below observed so the test stays stable across DLC
/// patches without becoming meaningless. The audit body predicted
/// ~700-800 CREA / ~400-500 LVLC; the real numbers are lower, so
/// don't chase the audit's estimates — use the disk-sampled ones.
/// Parse real Fallout3.esm and assert SCPT records arrive + at
/// least one NPC's SCRI FormID resolves into the scripts map.
/// Ignored — opt in with `--ignored`.
#[test]
#[ignore = "needs FO3 game data on disk"]
fn parse_real_fo3_esm_scpt_count_and_scri_resolves() {
    let path = crate::esm::test_paths::fo3_esm();
    if !path.exists() {
        crate::esm::test_paths::require_or_skip(&format!("Fallout3.esm ({})", path.display()));
        return;
    }
    let data = std::fs::read(&path).unwrap();
    let index = parse_esm(&data).expect("parse_esm");
    eprintln!("FO3 SCPT: {} records", index.scripts.len());
    assert!(
        index.scripts.len() > 500,
        "expected >500 SCPT records (FO3 GOTY ships ~1500+), got {}",
        index.scripts.len()
    );

    // Find any NPC / container record whose script_form_id lands
    // inside the scripts map — pre-#443 nothing could satisfy this
    // because scripts was always empty.
    let resolved = index
        .npcs
        .values()
        .filter(|n| n.has_script || n.disposition_base != 0)
        .count();
    // Any SCRI dereference working is sufficient — we don't parse
    // NPC SCRI yet (it's tracked elsewhere), so just assert the map
    // isn't empty and one script has a resolvable SCRV/SCRO ref
    // pointing at another record.
    let cross_ref_count: usize = index
        .scripts
        .values()
        .filter(|s| !s.ref_form_ids.is_empty())
        .count();
    eprintln!(
        "{} scripts carry at least one SCRV/SCRO cross-ref; {} NPCs had context hints",
        cross_ref_count, resolved
    );
    assert!(
        cross_ref_count > 100,
        "expected >100 scripts with SCRV/SCRO cross-refs, got {cross_ref_count}"
    );
}

#[test]
#[ignore = "needs FO3 game data on disk"]
fn parse_real_fo3_esm_crea_and_lvlc_counts() {
    let path = crate::esm::test_paths::fo3_esm();
    if !path.exists() {
        crate::esm::test_paths::require_or_skip(&format!("Fallout3.esm ({})", path.display()));
        return;
    }
    let data = std::fs::read(&path).unwrap();
    let index = parse_esm(&data).expect("parse_esm");
    eprintln!(
        "FO3 index: {} NPCs, {} creatures, {} LVLN, {} LVLC",
        index.npcs.len(),
        index.creatures.len(),
        index.leveled_npcs.len(),
        index.leveled_creatures.len(),
    );
    assert!(
        index.creatures.len() > 400,
        "expected >400 CREA records (observed 533), got {}",
        index.creatures.len()
    );
    assert!(
        index.leveled_creatures.len() > 40,
        "expected >40 LVLC records (observed 60), got {}",
        index.leveled_creatures.len()
    );
}

#[test]
fn esm_index_total_counts_all_categories() {
    let mut idx = EsmIndex::default();
    idx.items.insert(
        1,
        ItemRecord {
            form_id: 1,
            common: Default::default(),
            kind: ItemKind::Misc,
        },
    );
    idx.npcs.insert(
        2,
        NpcRecord {
            form_id: 2,
            editor_id: String::new(),
            full_name: String::new(),
            model_path: String::new(),
            race_form_id: 0,
            class_form_id: 0,
            voice_form_id: 0,
            factions: Vec::new(),
            inventory: Vec::new(),
            default_outfit: None,
            ai_packages: Vec::new(),
            default_package_list: None,
            death_item_form_id: 0,
            level: 1,
            disposition_base: 50,
            acbs_flags: 0,
            has_script: false,
            script_form_id: 0,
            script_instance: None,
            face_morphs: None,
            runtime_facegen: None,
            template_form_id: 0,
            template_flags: 0,
            template_actors: [0; 13],
            ..Default::default()
        },
    );
    assert_eq!(idx.total(), 2);
}

/// #634 / FNV-D2-06 — `total()` and the end-of-parse log line must
/// drive off the same `categories()` table. Verify the table sums
/// to `total()` and that the breakdown line names every category
/// (so a future `index.foos: HashMap<...>` addition that misses a
/// `categories()` row is caught loud). The cells.statics overlap
/// with typed maps is intentional — see `categories()` doc.
#[test]
fn total_and_breakdown_drive_off_same_table() {
    let mut idx = EsmIndex::default();
    idx.items.insert(
        1,
        ItemRecord {
            form_id: 1,
            common: Default::default(),
            kind: ItemKind::Misc,
        },
    );
    idx.activators.insert(
        10,
        ActiRecord {
            form_id: 10,
            ..Default::default()
        },
    );
    idx.enchantments.insert(
        20,
        EnchRecord {
            form_id: 20,
            ..Default::default()
        },
    );
    // Sum the table by hand — must match `total()`.
    let sum: usize = EsmIndex::categories()
        .iter()
        .map(|(_, count, _, _)| count(&idx))
        .sum();
    assert_eq!(idx.total(), sum);
    assert_eq!(idx.total(), 3);

    // The breakdown line must mention every category by label so a
    // future struct-field addition that misses `categories()` is
    // caught here rather than discovered via a silent log drift.
    let line = idx.category_breakdown();
    for (label, _, _, _) in EsmIndex::categories() {
        assert!(
            line.contains(label),
            "breakdown line missing category '{label}': {line}"
        );
    }
    // And the totals from each row must round-trip into the line
    // (non-zero rows specifically — formatted as `<n> <label>`).
    assert!(line.contains("1 items"), "breakdown: {line}");
    assert!(line.contains("1 activators"), "breakdown: {line}");
    assert!(line.contains("1 enchantments"), "breakdown: {line}");
}

/// Guard against an `EsmIndex` field addition that forgets to wire
/// a row in `categories()`. We can't enumerate fields at runtime,
/// but we can pin the row count: every public top-level map +
/// `cells.cells` + `cells.statics` is one row. If you add a new
/// `pub foos: HashMap<...>` field, increment this.
#[test]
fn categories_table_row_count_pinned() {
    // The pinned count below is the live number; the history follows.
    // Bumped from 37 → 38 in #624 (image_spaces map for IMGS dispatch).
    // Bumped from 38 → 39 in #630 (form_lists map for FLST dispatch).
    // Bumped from 39 → 44 in #808 (FNV-D2-NEW-01: PROJ + EFSH +
    //   IMOD + ARMA + BPTD stubs for FNV gameplay coverage).
    // Bumped from 44 → 51 in #809 (FNV-D2-NEW-02: REPU + EXPL +
    //   CSTY + IDLE + IPCT + IPDS + COBJ stubs for NPC AI /
    //   crafting / impact-effect / faction-reputation coverage).
    // Bumped from 51 → 82 in #810 (FNV-D2-NEW-03: 31 long-tail
    //   minimal-stub records covering audio metadata, visual /
    //   world, hardcore mode, Caravan + Casino, recipe residuals).
    //   All 31 share `MinimalEsmRecord` via
    //   `parse_minimal_esm_record` — replace with dedicated
    //   per-record parsers via the #808/#809 pattern when a
    //   consumer arrives.
    // Bumped from 82 → 87 in #817 (FO4-D4-NEW-05: 5 FO4-architecture
    //   maps that live on `EsmCellIndex` rather than `EsmIndex` —
    //   texture_sets, scols, packins, movables, material_swaps —
    //   were silently uncovered by `category_breakdown()` and
    //   would let regressions slip through CI).
    // Bumped 87 → 88 in #896 (Phase B: outfits — Skyrim+ OTFT
    //   record map for the equip pipeline).
    // Bumped 88 → 93 in #966 (OBL-D3-NEW-02: BSGN, CLOT, APPA,
    //   SGST, SLGM — Oblivion-unique base records that previously
    //   fell through the catch-all skip).
    // Bumped 93 → 94 in #969 (OBL-D3-NEW-05: magic_effects_by_code —
    //   Oblivion-only 4-char-code → MGEF FormID secondary index for
    //   SPEL/ENCH/ALCH/INGR EFID resolution).
    // Bumped 94 → 95 in #1773 (FNV-D4-NEW-01: trees — TREE typed map was
    //   the lone populated map missing from `categories()`, so a TREE
    //   category-wipe passed the parse-rate CI floor silently).
    // Bumped 95 → 96 for typed Skyrim+ SCEN phase/action records.
    // Bumped 96 → 98 in #2636 (SF-D4-05: sound_echoes +
    //   audio_occlusion_primitives — the Starfield-era SECH/AOPF pair
    //   had zero dispatch and fell to the bare catch-all skip, so
    //   neither had a category row to regress against).
    // Bumped 98 → 99 in #2990 (ESM-2026-08-16-D4-01: object_mods —
    //   one entry per parsed OMOD record, merged by hand and absent from
    //   `categories()`, so `total()` and the census under-reported by 2,409
    //   on Fallout4.esm and OMOD never appeared in the breakdown at all).
    // Bumped 99 → 100 in #3617 (OBL-D3-05: leveled_spells — `RecordType::LVSP`
    //   had a constant but no dispatch arm at all, so 306 vanilla Oblivion
    //   leveled-spell lists produced nothing and had no category row to
    //   regress against).
    // Bumped 100 → 101 in #5037 (dialogue_branches — Skyrim+ DLBR, the
    //   Top-Level / Blocking structure DIAL.BNAM points into).
    // Bumped 101 → 102 (load_screen_transforms — FO4+ TRNS, the stage
    //   transform an LSCR's TNAM points at; without a row a TRNS wipe
    //   passed the parse-rate floor silently and every FO4 load screen
    //   fell to the missing-artwork rejection).
    // Bumped 102 → 103 in #5366 (story_manager_nodes — Skyrim+ SMBN/SMEN/
    //   SMQN quest-autostart tree; without a row an SM category wipe would
    //   pass the parse-rate floor silently and 65% of Skyrim's quests would
    //   lose their autostart path invisibly).
    // Bumped 103 → 104 in #5364 (weather_settings — Starfield WTHS, the
    //   reflection-blob weather; a wipe would pass the parse-rate floor
    //   silently and every WSLT row would dangle).
    // Bumped 104 → 105 in M47.2 (locations — Skyrim+ LCTN, the hierarchy and
    //   keywords GetInCurrentLoc / LocationHasKeyword and the location
    //   aliases read).
    // Bumped 105 → 106 in M47.2 (location_ref_types — LCRT, so cleared
    //   locations can find the `Boss` ref type by name).
    // Bumped 106 → 107 in M47.2 (relationships — RELA, for
    // GetRelationshipRank).
    // Bumped 107 → 108 in M47.2 (condition_forms — Starfield CNDF, the lists
    //   `ConditionForm.IsTrue` evaluates).
    // Bumped 108 → 109 in M47.2 (keywords — KYWD editor ids, which name the
    //   AnimArchetype keywords `ChangeAnimArchetype` swaps between).
    // Bumped 109 → 111 in #5757 (layered_material_swaps + material_path_forms
    //   — Starfield LMSW / MTPT, what REFR `XLMS` resolves through).
    // Bumped 111 → 112 in M43 (furniture_keywords — FURN `KWDA`, what marks a crafting bench).
    // Bumped 112 → 114 in M43 (placed_object_keywords — ACTI/FLOR/CONT/FURN `KWDA`; attraction_rules — FO4
    //   AORU, what the attraction-object story event reads).
    // Bumped 114 → 115 in #3816 (music_tracks — Skyrim MUST, what a MUSC `TNAM` lists).
    // Bumped 115 → 117 in #6725 (volumetric_lighting + god_rays — Skyrim SE VOLI and FO4 GDRY, the authored
    //   god-ray profiles of VLM-HF-010 / -011, decoded for the census and consumed by nothing).
    // Bumped 117 → 118 in M65 (movement_types — Skyrim / FO4 MOVT, whose `SPED` sets the sneak stance's speed).
    // Dropped 118 → 117 in #6670 (furniture_keywords — the furniture entries of placed_object_keywords, read through
    //   `EsmIndex::furniture_keywords`, so the list merge tracks one copy).
    // Bumped from 117 → 118 for the Hand Equipment PRD (#7398: equip_slots for EQUP dispatch).
    // Bumped 118 → 119 in #7656 (workbenches — Skyrim FURN `WBDT`, what a crafting bench does).
    // Bumped 119 → 120 in #7658 (component_scrap_items — Fallout 4 / 76 CMPO, the loose item a recipe's component
    //   row is paid with).
    // Bumped 120 → 121 for research_projects (Starfield RSPJ — 82 research projects, CRFT-DATA-009).
    // Bumped 121 → 122 for AIP-SEAT-007 (furniture_markers — Fallout 4 / Starfield FURN `SNAM`, where a furniture's
    //   actors sit, lie and lean).
    assert_eq!(EsmIndex::categories().len(), 122);
}

/// Regression test for #989 — `.STRINGS` companion file resolves lstring
/// placeholders when a [`StringsTableGuard`] is active during `parse_esm`.
///
/// Fixture: a localized WEAP record with FULL = 4-byte lstring ID 0x0001.
/// A synthetic `.STRINGS` table maps 0x0001 → "Iron Sword".
/// After parsing with the guard active, `item.common.full_name` must be
/// "Iron Sword" — NOT the `<lstring 0x00000001>` placeholder.
#[test]
fn lstring_resolved_via_strings_table_guard() {
    use crate::esm::strings_table::{StringTableSet, StringsTable};

    // ── Build a synthetic .STRINGS table ─────────────────────────────
    // Binary layout: [count:u32][data_size:u32][id:u32, offset:u32 × count][blob]
    let string_data = b"Iron Sword\0";
    let mut strings_bytes = Vec::new();
    strings_bytes.extend_from_slice(&1u32.to_le_bytes()); // count = 1
    strings_bytes.extend_from_slice(&(string_data.len() as u32).to_le_bytes()); // data_size
    strings_bytes.extend_from_slice(&0x0001u32.to_le_bytes()); // id = 1
    strings_bytes.extend_from_slice(&0u32.to_le_bytes()); // offset = 0
    strings_bytes.extend_from_slice(string_data);

    let table = StringsTable::parse(&strings_bytes, false).unwrap();
    assert_eq!(table.get(0x0001), Some("Iron Sword"), "table round-trip");

    let set = StringTableSet {
        strings: Some(table),
        dlstrings: None,
        ilstrings: None,
    };

    // ── Build a localized ESM fixture ─────────────────────────────────
    // TES4 record with flags = 0x80 (Localized bit), then a WEAP GRUP.
    let lstring_id: u32 = 0x0001;

    // WEAP record: EDID="TestBlade" + FULL=4-byte lstring ID
    let mut weap_subs = Vec::<(&[u8; 4], Vec<u8>)>::new();
    weap_subs.push((b"EDID", b"TestBlade\0".to_vec()));
    weap_subs.push((b"FULL", lstring_id.to_le_bytes().to_vec()));
    // Minimal DATA sub-record (FNV-style: value + health + weight + damage + clip)
    weap_subs.push((b"DATA", {
        let mut d = Vec::new();
        d.extend_from_slice(&100u32.to_le_bytes()); // value
        d.extend_from_slice(&0u32.to_le_bytes()); // health
        d.extend_from_slice(&1.5f32.to_le_bytes()); // weight
        d.extend_from_slice(&15u16.to_le_bytes()); // damage
        d.push(0); // clip_size
        d.push(0);
        d
    }));
    let weap_record = build_record(b"WEAP", 0xBEEF, &weap_subs);
    let weap_group = wrap_group(b"WEAP", &weap_record);

    // TES4 with Localized flag (bit 0x80)
    let tes4 = build_localized_tes4();

    let mut esm_bytes = tes4;
    esm_bytes.extend_from_slice(&weap_group);

    // ── Parse without guard: must get placeholder ─────────────────────
    {
        let index = parse_esm(&esm_bytes).unwrap();
        let item = index.items.get(&0xBEEF).expect("WEAP indexed");
        assert_eq!(
            item.common.full_name, "<lstring 0x00000001>",
            "without StringsTableGuard the placeholder must survive"
        );
    }

    // ── Parse with guard: must get the resolved string ─────────────────
    {
        let _guard = StringsTableGuard::new(set);
        let index = parse_esm(&esm_bytes).unwrap();
        let item = index.items.get(&0xBEEF).expect("WEAP indexed");
        assert_eq!(
            item.common.full_name, "Iron Sword",
            "StringsTableGuard must resolve the lstring placeholder"
        );
    }

    // ── After guard drop: back to placeholder ─────────────────────────
    {
        let index = parse_esm(&esm_bytes).unwrap();
        let item = index.items.get(&0xBEEF).expect("WEAP indexed");
        assert_eq!(
            item.common.full_name, "<lstring 0x00000001>",
            "guard drop must restore placeholder behaviour"
        );
    }
}

/// Build a TES4 record with the `Localized` flag set (bit `0x80`).
fn build_localized_tes4() -> Vec<u8> {
    // Minimal TES4: HEDR sub-record (12 bytes) only.
    let mut hedr = Vec::new();
    hedr.extend_from_slice(b"HEDR");
    hedr.extend_from_slice(&12u16.to_le_bytes());
    hedr.extend_from_slice(&1.7f32.to_le_bytes()); // version (Skyrim)
    hedr.extend_from_slice(&0u32.to_le_bytes()); // record_count
    hedr.extend_from_slice(&0u32.to_le_bytes()); // next_object_id

    let mut buf = Vec::new();
    buf.extend_from_slice(b"TES4");
    buf.extend_from_slice(&(hedr.len() as u32).to_le_bytes()); // data size
    buf.extend_from_slice(&0x80u32.to_le_bytes()); // flags = 0x80 (Localized)
    buf.extend_from_slice(&0u32.to_le_bytes()); // form_id
    buf.extend_from_slice(&[0u8; 8]); // padding
    buf.extend_from_slice(&hedr);
    buf
}

// ── #969 / OBL-D3-NEW-05 — Oblivion `magic_effects_by_code` map ─────
//
// Oblivion uses a 20-byte record / group header. The `EsmVariant`
// detector triggers Oblivion mode when bytes 20..24 of the file are
// `b"HEDR"`. The Tes5Plus helpers above all use 24-byte headers so we
// add Oblivion-shaped builders here, scoped to this regression.

/// Build an Oblivion-format record (20-byte header).
fn build_record_obl(typ: &[u8; 4], form_id: u32, subs: &[(&[u8; 4], Vec<u8>)]) -> Vec<u8> {
    let mut sub_data = Vec::new();
    for (st, data) in subs {
        sub_data.extend_from_slice(*st);
        sub_data.extend_from_slice(&(data.len() as u16).to_le_bytes());
        sub_data.extend_from_slice(data);
    }
    let mut buf = Vec::new();
    buf.extend_from_slice(typ);
    buf.extend_from_slice(&(sub_data.len() as u32).to_le_bytes());
    buf.extend_from_slice(&0u32.to_le_bytes()); // flags
    buf.extend_from_slice(&form_id.to_le_bytes());
    buf.extend_from_slice(&[0u8; 4]); // vc_info (4 bytes on Oblivion vs 8 on Tes5Plus)
    buf.extend_from_slice(&sub_data);
    buf
}

/// Wrap an Oblivion record blob in a top-level GRUP (20-byte header).
fn wrap_group_obl(label: &[u8; 4], record: &[u8]) -> Vec<u8> {
    let total = 20 + record.len();
    let mut buf = Vec::new();
    buf.extend_from_slice(b"GRUP");
    buf.extend_from_slice(&(total as u32).to_le_bytes());
    buf.extend_from_slice(label);
    buf.extend_from_slice(&0u32.to_le_bytes()); // group_type = top
    buf.extend_from_slice(&[0u8; 4]); // stamp (4 bytes on Oblivion)
    buf.extend_from_slice(record);
    buf
}

/// Build an Oblivion TES4 header with HEDR 1.0. The variant detector
/// picks `EsmVariant::Oblivion` because bytes 20..24 spell `"HEDR"`
/// (only possible with the 20-byte record header).
fn build_oblivion_tes4() -> Vec<u8> {
    let mut hedr = Vec::new();
    hedr.extend_from_slice(b"HEDR");
    hedr.extend_from_slice(&12u16.to_le_bytes());
    hedr.extend_from_slice(&1.0f32.to_le_bytes()); // Oblivion HEDR version
    hedr.extend_from_slice(&0u32.to_le_bytes()); // record_count
    hedr.extend_from_slice(&0u32.to_le_bytes()); // next_object_id

    let mut buf = Vec::new();
    buf.extend_from_slice(b"TES4");
    buf.extend_from_slice(&(hedr.len() as u32).to_le_bytes());
    buf.extend_from_slice(&0u32.to_le_bytes()); // flags
    buf.extend_from_slice(&0u32.to_le_bytes()); // form_id
    buf.extend_from_slice(&[0u8; 4]); // vc_info — keeps total header at 20 bytes
    buf.extend_from_slice(&hedr);
    buf
}

/// Regression for #969 / OBL-D3-NEW-05. Oblivion MGEF records carry
/// EDIDs that are the fixed-format 4-char effect code (e.g., `b"FIDG"`
/// for Feather, `b"DGFA"` for Damage Fatigue). SPEL/ENCH/ALCH/INGR
/// reference effects via `EFID` whose raw bytes ARE the 4-char code,
/// NOT a u32 FormID. The `magic_effects_by_code` side index lets a
/// (pending) magic-system runtime resolve EFID lookups on Oblivion
/// content without re-walking the FormID-keyed map.
#[test]
fn oblivion_mgef_populates_magic_effects_by_code() {
    let mut buf = build_oblivion_tes4();

    // Two MGEF records: "FIDG" (Feather) at form_id 0x111, "DGFA"
    // (Damage Fatigue) at 0x222. Both use a 5-byte EDID payload
    // (4 chars + trailing null).
    let mgef_feather = build_record_obl(
        b"MGEF",
        0x0000_0111,
        &[
            (b"EDID", b"FIDG\0".to_vec()),
            (b"FULL", b"Feather\0".to_vec()),
            (b"DATA", 0x0000_0001u32.to_le_bytes().to_vec()),
        ],
    );
    let mgef_damage_fatigue = build_record_obl(
        b"MGEF",
        0x0000_0222,
        &[
            (b"EDID", b"DGFA\0".to_vec()),
            (b"FULL", b"Damage Fatigue\0".to_vec()),
            (b"DATA", 0x0000_0002u32.to_le_bytes().to_vec()),
        ],
    );

    let mut group_content = Vec::new();
    group_content.extend_from_slice(&mgef_feather);
    group_content.extend_from_slice(&mgef_damage_fatigue);
    let mgef_group = wrap_group_obl(b"MGEF", &group_content);
    buf.extend_from_slice(&mgef_group);

    let index = parse_esm(&buf).expect("parse_esm");
    assert_eq!(
        index.game,
        GameKind::Oblivion,
        "fixture must classify as Oblivion (HEDR 1.0 + 20-byte header)"
    );

    // FormID-keyed map still populated unchanged.
    assert_eq!(index.magic_effects.len(), 2);
    assert!(index.magic_effects.contains_key(&0x0000_0111));
    assert!(index.magic_effects.contains_key(&0x0000_0222));

    // Secondary 4-char-code map populated for both effects.
    assert_eq!(
        index.magic_effects_by_code.len(),
        2,
        "Oblivion MGEFs with 4-char EDIDs must populate magic_effects_by_code (#969)"
    );
    assert_eq!(index.magic_effects_by_code.get(b"FIDG"), Some(&0x0000_0111));
    assert_eq!(index.magic_effects_by_code.get(b"DGFA"), Some(&0x0000_0222));
}

/// Sibling check for #969 — FO3/FNV/Skyrim+ MGEF EDIDs are full names
/// (e.g., `"RadiationPoisoning"`) and use FormID-keyed EFID lookups.
/// The 4-char-code secondary map must stay empty on non-Oblivion
/// content so it can't shadow the FormID-keyed lookup or accidentally
/// resolve to the wrong MGEF if the consumer queries it.
#[test]
fn non_oblivion_mgef_leaves_magic_effects_by_code_empty() {
    let subs: Vec<(&[u8; 4], Vec<u8>)> = vec![
        (b"EDID", b"RadiationPoisoning\0".to_vec()),
        (b"DATA", 0x0000_0009u32.to_le_bytes().to_vec()),
    ];
    let mgef = build_record(b"MGEF", 0x0000_00A7, &subs);
    let mgef_group = wrap_group(b"MGEF", &mgef);

    // Default TES4 (Tes5Plus, HEDR 0.0) classifies as Fallout3NV.
    let mut buf = build_record(b"TES4", 0, &[]);
    buf.extend_from_slice(&mgef_group);

    let index = parse_esm(&buf).expect("parse_esm");
    assert_eq!(index.game, GameKind::Fallout3NV);
    assert_eq!(index.magic_effects.len(), 1);
    assert!(
        index.magic_effects_by_code.is_empty(),
        "non-Oblivion MGEFs must NOT populate magic_effects_by_code (#969) — \
         FormID-keyed `magic_effects` is the only valid lookup for these games"
    );
}

/// Defensive case for #969 — an Oblivion MGEF with an unexpected
/// EDID length (not exactly 4 bytes after null-strip) must not panic
/// and must not pollute `magic_effects_by_code`. Real Oblivion content
/// always uses 4-char codes, but mod content / corrupt files might
/// not, and the parser must remain robust.
#[test]
fn oblivion_mgef_with_non_4char_edid_skips_by_code_map() {
    let mut buf = build_oblivion_tes4();
    let mgef = build_record_obl(
        b"MGEF",
        0x0000_0333,
        &[
            (b"EDID", b"TooLong\0".to_vec()), // 7 chars — not Oblivion shape
            (b"DATA", 0u32.to_le_bytes().to_vec()),
        ],
    );
    buf.extend_from_slice(&wrap_group_obl(b"MGEF", &mgef));

    let index = parse_esm(&buf).expect("parse_esm");
    assert_eq!(index.game, GameKind::Oblivion);
    assert_eq!(index.magic_effects.len(), 1);
    assert!(
        index.magic_effects_by_code.is_empty(),
        "Oblivion MGEFs with non-4-char EDIDs must NOT populate the map (#969)"
    );
}

/// #5084 — the magic runtime and consumables planners resolve effects
/// through [`EsmIndex::resolve_magic_effect`], which routes Oblivion's
/// 4-char `EFID` codes through `magic_effects_by_code`. The fixture is
/// a real SPEL walk: an ability whose `EFID` bytes are `b"FOAT"`
/// (Fortify Attribute) referencing the MGEF whose EDID is `FOAT`.
///
/// Pre-fix the runtime looked the code up in the FormID-keyed
/// `magic_effects` map and silently hit nothing — #969 predicted this
/// failure mode for exactly this runtime.
#[test]
fn resolve_magic_effect_routes_oblivion_efid_codes() {
    let mut buf = build_oblivion_tes4();

    let mgef_fortify = build_record_obl(
        b"MGEF",
        0x0000_0111,
        &[
            (b"EDID", b"FOAT\0".to_vec()),
            (b"FULL", b"Fortify Attribute\0".to_vec()),
            (b"DATA", 0x0000_0001u32.to_le_bytes().to_vec()),
        ],
    );
    // Oblivion SPEL: SPIT word 0 = spell type (4 = Ability); EFID carries
    // the 4-char code; EFIT is 24 bytes led by the same code, integer
    // magnitude @4 (the accumulator reads area @8, duration @12).
    let words = |w: [u32; 6]| w.iter().flat_map(|v| v.to_le_bytes()).collect::<Vec<u8>>();
    let spell = build_record_obl(
        b"SPEL",
        0x0000_0020,
        &[
            (b"EDID", b"AbilityFortify\0".to_vec()),
            (b"SPIT", words([4, 42, 0, 0, 0, 0])),
            (b"EFID", b"FOAT".to_vec()),
            (
                b"EFIT",
                words([u32::from_le_bytes(*b"FOAT"), 25, 0, 0, 0, 0]),
            ),
        ],
    );
    let mut group_content = Vec::new();
    group_content.extend_from_slice(&wrap_group_obl(b"MGEF", &mgef_fortify));
    group_content.extend_from_slice(&wrap_group_obl(b"SPEL", &spell));
    buf.extend_from_slice(&group_content);

    let index = parse_esm(&buf).expect("parse_esm");
    assert_eq!(index.game, GameKind::Oblivion);

    let ability = index.spells.get(&0x0000_0020).expect("SPEL parsed");
    let effect = &ability.effects[0];
    assert_eq!(effect.effect_form_id, u32::from_le_bytes(*b"FOAT"));
    assert_eq!(effect.magnitude, 25.0);

    // The accessor resolves the code to the MGEF record…
    let mgef = index
        .resolve_magic_effect(effect.effect_form_id)
        .expect("Oblivion EFID code must resolve through magic_effects_by_code (#5084)");
    assert_eq!(mgef.form_id, 0x0000_0111);
    // …while the FormID-keyed lookup the runtime used pre-fix misses —
    // the silent no-op this test exists to keep fixed.
    assert!(
        !index.magic_effects.contains_key(&effect.effect_form_id),
        "an Oblivion EFID code must not double as a FormID"
    );
}

/// #5084 sibling — on non-Oblivion games the accessor is a plain
/// FormID lookup: the same fixture shape classified as Fallout3NV
/// resolves by FormID, and a code-shaped id finds nothing.
#[test]
fn resolve_magic_effect_uses_formids_off_oblivion() {
    let subs: Vec<(&[u8; 4], Vec<u8>)> = vec![
        (b"EDID", b"FortifyAttribute\0".to_vec()),
        (b"DATA", 0x0000_0001u32.to_le_bytes().to_vec()),
    ];
    let mgef = build_record(b"MGEF", 0x0000_0111, &subs);
    let mut buf = build_record(b"TES4", 0, &[]);
    buf.extend_from_slice(&wrap_group(b"MGEF", &mgef));

    let index = parse_esm(&buf).expect("parse_esm");
    assert_eq!(index.game, GameKind::Fallout3NV);
    assert!(
        index
            .resolve_magic_effect(0x0000_0111)
            .is_some_and(|mgef| mgef.form_id == 0x0000_0111),
        "non-Oblivion effects resolve by FormID"
    );
    assert!(
        index
            .resolve_magic_effect(u32::from_le_bytes(*b"FOAT"))
            .is_none(),
        "a code-shaped id must not resolve off Oblivion"
    );
}

// ── #1277 Task 3: FO4-only record-type gate ─────────────────────────────
//
// SCOL / PKIN / MOVS / MSWP didn't exist before Fallout 4. Pre-gate they
// were parsed unconditionally so a cross-game plugin stack that injected
// these GRUPs into a non-FO4 master would silently consume them. The gate
// at `parse_esm` skips the whole GRUP when `GameKind` isn't FO4-or-later
// and warns once per record-type per parse. These tests pin the skip
// behavior so a regression that re-enables the unconditional dispatch
// produces visible test failures.

/// Build a TES4 file header with an HEDR sub-record carrying a specific
/// `Version` float. The HEDR sub-record's first 12 bytes are
/// `(version: f32, record_count: u32, next_form_id: u32)` per
/// `reader::read_file_header`'s decode. The `Version` float is what
/// `GameKind::from_header` keys on (FNV = 1.34, FO4 = 1.0, …).
fn tes4_with_hedr(version: f32) -> Vec<u8> {
    let mut hedr = Vec::with_capacity(12);
    hedr.extend_from_slice(&version.to_le_bytes());
    hedr.extend_from_slice(&0u32.to_le_bytes()); // record_count
    hedr.extend_from_slice(&0u32.to_le_bytes()); // next_form_id
    build_record(b"TES4", 0, &[(b"HEDR", hedr)])
}

/// Build a minimal record of the given type — no sub-records. Sufficient
/// for the FO4-gate test since we only care whether the GRUP was walked
/// (record landed in the typed map) or skipped (map stays empty).
fn minimal_record(typ: &[u8; 4], form_id: u32) -> Vec<u8> {
    build_record(typ, form_id, &[])
}

/// Pin: HEDR routes correctly. Sanity check before the gate tests — if
/// `GameKind::from_header` mis-classified the synthetic HEDR these
/// fixtures use, the gate tests below would be testing the wrong gate.
#[test]
fn synthetic_hedr_routes_to_expected_gamekind() {
    // FNV (1.34) → Fallout3NV
    let esm = tes4_with_hedr(1.34);
    let index = parse_esm(&esm).expect("parse_esm FNV");
    assert!(
        matches!(index.game, GameKind::Fallout3NV),
        "HEDR 1.34 must route to Fallout3NV, got {:?}",
        index.game,
    );
    // FO4 (1.0) → Fallout4
    let esm = tes4_with_hedr(1.0);
    let index = parse_esm(&esm).expect("parse_esm FO4");
    assert!(
        matches!(index.game, GameKind::Fallout4),
        "HEDR 1.0 must route to Fallout4, got {:?}",
        index.game,
    );
}

#[test]
fn fallout_inventory_categories_follow_components_and_loose_mod_links() {
    let loose_mod_id = 0x0001_0100u32;
    let junk_id = 0x0001_0101u32;
    let misc_id = 0x0001_0102u32;

    // Put OMOD before MISC deliberately. Category resolution must happen
    // after the full walk rather than depending on Bethesda's GRUP order.
    let omod = build_record(
        b"OMOD",
        0x0002_0001,
        &[(b"LNAM", loose_mod_id.to_le_bytes().to_vec())],
    );
    let mut misc_records = build_record(
        b"MISC",
        loose_mod_id,
        &[(b"FULL", b"Long Barrel\0".to_vec())],
    );
    let mut component = Vec::new();
    component.extend_from_slice(&0x0003_0001u32.to_le_bytes());
    component.extend_from_slice(&2u32.to_le_bytes());
    misc_records.extend_from_slice(&build_record(
        b"MISC",
        junk_id,
        &[(b"FULL", b"Desk Fan\0".to_vec()), (b"CVPA", component)],
    ));
    misc_records.extend_from_slice(&build_record(
        b"MISC",
        misc_id,
        &[(b"FULL", b"Overdue Book\0".to_vec())],
    ));

    let mut esm = tes4_with_hedr(1.0);
    esm.extend_from_slice(&wrap_group(b"OMOD", &omod));
    esm.extend_from_slice(&wrap_group(b"MISC", &misc_records));
    let index = parse_esm(&esm).expect("parse Fallout inventory categories");

    assert!(matches!(
        index.items[&loose_mod_id].kind,
        ItemKind::Mod { .. }
    ));
    assert!(matches!(index.items[&junk_id].kind, ItemKind::Junk));
    assert!(matches!(index.items[&misc_id].kind, ItemKind::Misc));
    assert_eq!(index.object_mods[&0x0002_0001].loose_item, loose_mod_id);
}

/// #1538 — SCOL is a Gamebryo-Fallout record (FO3 54, FNV 98), NOT FO4-only.
/// FNV must PARSE its SCOL GRUP; pre-fix the `is_fo4_plus` gate skipped it,
/// dropping all 98 FalloutNV.esm SCOL bases and orphaning 1084 REFRs.
#[test]
fn scol_grup_parsed_when_game_is_fnv() {
    let mut esm = tes4_with_hedr(1.34); // FNV
    esm.extend_from_slice(&wrap_group(b"SCOL", &minimal_record(b"SCOL", 0x0001_2345)));
    let index = parse_esm(&esm).expect("parse_esm");
    assert_eq!(
        index.cells.scols.len(),
        1,
        "FNV plugin's SCOL GRUP must be parsed (the is_fo4_plus gate wrongly \
         skipped it), got {} records",
        index.cells.scols.len(),
    );
    assert!(
        index.cells.scols.contains_key(&0x0001_2345),
        "form id 0x00012345 must appear in scols map",
    );
}

#[test]
fn scol_grup_parsed_when_game_is_fo4() {
    let mut esm = tes4_with_hedr(1.0); // FO4
    esm.extend_from_slice(&wrap_group(b"SCOL", &minimal_record(b"SCOL", 0x0001_2345)));
    let index = parse_esm(&esm).expect("parse_esm");
    assert_eq!(
        index.cells.scols.len(),
        1,
        "FO4 plugin's SCOL GRUP must be parsed, but the gate dropped it",
    );
    assert!(
        index.cells.scols.contains_key(&0x0001_2345),
        "form id 0x00012345 must appear in scols map",
    );
}

#[test]
fn pkin_grup_skipped_when_game_is_not_fo4_plus() {
    let mut esm = tes4_with_hedr(1.34); // FNV
    esm.extend_from_slice(&wrap_group(b"PKIN", &minimal_record(b"PKIN", 0x0055_0001)));
    let index = parse_esm(&esm).expect("parse_esm");
    assert!(
        index.cells.packins.is_empty(),
        "FNV plugin's PKIN GRUP must be skipped, found {} records",
        index.cells.packins.len(),
    );
}

#[test]
fn movs_grup_skipped_when_game_is_not_fo4_plus() {
    let mut esm = tes4_with_hedr(1.34); // FNV
    esm.extend_from_slice(&wrap_group(b"MOVS", &minimal_record(b"MOVS", 0x0044_0001)));
    let index = parse_esm(&esm).expect("parse_esm");
    assert!(
        index.cells.movables.is_empty(),
        "FNV plugin's MOVS GRUP must be skipped, found {} records",
        index.cells.movables.len(),
    );
}

#[test]
fn mswp_grup_skipped_when_game_is_not_fo4_plus() {
    let mut esm = tes4_with_hedr(1.34); // FNV
    esm.extend_from_slice(&wrap_group(b"MSWP", &minimal_record(b"MSWP", 0x0024_9A4E)));
    let index = parse_esm(&esm).expect("parse_esm");
    assert!(
        index.cells.material_swaps.is_empty(),
        "FNV plugin's MSWP GRUP must be skipped, found {} records",
        index.cells.material_swaps.len(),
    );
}

/// Skyrim (HEDR 1.7) also predates FO4; the gate must skip there too.
/// Separate test from FNV so a regression that only flipped the FNV arm
/// shows up as a specific Skyrim failure (and vice versa).
#[test]
fn scol_grup_skipped_for_skyrim_too() {
    let mut esm = tes4_with_hedr(1.7); // Skyrim
    esm.extend_from_slice(&wrap_group(b"SCOL", &minimal_record(b"SCOL", 0x0001_2345)));
    let index = parse_esm(&esm).expect("parse_esm");
    assert!(
        matches!(index.game, GameKind::Skyrim),
        "sanity: HEDR 1.7 routes to Skyrim",
    );
    assert!(
        index.cells.scols.is_empty(),
        "Skyrim plugin's SCOL GRUP must be skipped, found {} records",
        index.cells.scols.len(),
    );
}

/// FO76 is FO4+ — should parse. Pins the upper end of the
/// `is_fo4_plus` predicate against drift.
#[test]
fn scol_grup_parsed_for_fo76() {
    // #4643 — FO76's HEDR is a live-service value that drifts with
    // patches (68.0 → 266.0 → 279.0 → 280.0 over the project's history;
    // the installed `SeventySix.esm` / `NW.esm` read 280.0 / rec_ver 210
    // on 2026-11-08, #6779). Probe the current value plus historical ones —
    // the classification floor (>= 60.0), not the sample, is what
    // routes FO76.
    for hedr in [280.0f32, 279.0, 266.0] {
        let mut esm = tes4_with_hedr(hedr);
        esm.extend_from_slice(&wrap_group(b"SCOL", &minimal_record(b"SCOL", 0x0001_2345)));
        let index = parse_esm(&esm).expect("parse_esm");
        assert!(
            matches!(index.game, GameKind::Fallout76),
            "sanity: HEDR {hedr} routes to Fallout76",
        );
        assert_eq!(
            index.cells.scols.len(),
            1,
            "FO76 plugin's SCOL GRUP must be parsed, but the gate dropped it",
        );
    }
}

/// `merge_from` must carry `magic_effects_by_code` across DLC merges
/// with last-write-wins semantics, matching the `magic_effects` map
/// itself. Without this, a multi-plugin Oblivion load (Oblivion.esm +
/// DLC) would lose the side index from earlier plugins.
#[test]
fn merge_from_carries_magic_effects_by_code() {
    let mut a = EsmIndex::default();
    a.magic_effects_by_code.insert(*b"FIDG", 0x0000_0111);
    a.magic_effects_by_code.insert(*b"DGFA", 0x0000_0222);

    let mut b = EsmIndex::default();
    // Overrides "FIDG" — last-write-wins.
    b.magic_effects_by_code.insert(*b"FIDG", 0x0000_0AAA);
    b.magic_effects_by_code.insert(*b"DGAT", 0x0000_0BBB);

    a.merge_from(b);

    assert_eq!(a.magic_effects_by_code.len(), 3);
    assert_eq!(a.magic_effects_by_code.get(b"FIDG"), Some(&0x0000_0AAA));
    assert_eq!(a.magic_effects_by_code.get(b"DGFA"), Some(&0x0000_0222));
    assert_eq!(a.magic_effects_by_code.get(b"DGAT"), Some(&0x0000_0BBB));
}

/// Integration test for DIAL conversation tree resolution (WI-1.3).
/// Builds a DIAL + multiple INFOs with PNAM chains and TCLT edges;
/// asserts the tree correctly orders by PNAM and surfaces TCLT links.
#[test]
fn dial_conversation_tree_resolves_pnam_chains_and_tclt_edges() {
    use super::misc::dialogue::build_conversation_tree;

    // Build INFOs in scrambled order with a PNAM chain: A (head) <- B <- C
    // and TCLT edges from C to another topic.
    let info_a = build_record(
        b"INFO",
        0x1001,
        &[
            (b"NAM1", b"First response\0".to_vec()),
            (b"PNAM", 0u32.to_le_bytes().to_vec()), // Head: previous_info == 0
        ],
    );
    let info_c = build_record(
        b"INFO",
        0x1003,
        &[
            (b"NAM1", b"Third response\0".to_vec()),
            (b"PNAM", 0x1002u32.to_le_bytes().to_vec()), // Points back to B
            // TCLT to another topic
            (b"TCLT", 0x5555u32.to_le_bytes().to_vec()),
        ],
    );
    let info_b = build_record(
        b"INFO",
        0x1002,
        &[
            (b"NAM1", b"Second response\0".to_vec()),
            (b"PNAM", 0x1001u32.to_le_bytes().to_vec()), // Points back to A
        ],
    );

    // Topic Children sub-GRUP with all three INFOs (in C, B, A order to test scrambling).
    let topic_children = {
        let mut content = Vec::new();
        content.extend_from_slice(&info_c);
        content.extend_from_slice(&info_b);
        content.extend_from_slice(&info_a);
        let total = 24 + content.len();
        let mut buf = Vec::new();
        buf.extend_from_slice(b"GRUP");
        buf.extend_from_slice(&(total as u32).to_le_bytes());
        buf.extend_from_slice(&0xCAFEu32.to_le_bytes()); // label
        buf.extend_from_slice(&7u32.to_le_bytes()); // Topic Children
        buf.extend_from_slice(&[0u8; 8]);
        buf.extend_from_slice(&content);
        buf
    };

    // Parent DIAL.
    let dial = build_record(
        b"DIAL",
        0xCAFE,
        &[
            (b"EDID", b"MultiBranch\0".to_vec()),
            (b"FULL", b"Complex Topic\0".to_vec()),
        ],
    );
    let mut top_content = Vec::new();
    top_content.extend_from_slice(&dial);
    top_content.extend_from_slice(&topic_children);

    let top_total = 24 + top_content.len();
    let mut top_grup = Vec::new();
    top_grup.extend_from_slice(b"GRUP");
    top_grup.extend_from_slice(&(top_total as u32).to_le_bytes());
    top_grup.extend_from_slice(b"DIAL");
    top_grup.extend_from_slice(&0u32.to_le_bytes());
    top_grup.extend_from_slice(&[0u8; 8]);
    top_grup.extend_from_slice(&top_content);

    // TES4 header + DIAL group.
    let mut buf = build_record(b"TES4", 0, &[]);
    buf.extend_from_slice(&top_grup);
    let index = parse_esm(&buf).expect("parse_esm");

    let dial = index.dialogues.get(&0xCAFE).expect("DIAL indexed");
    assert_eq!(dial.infos.len(), 3, "should have all 3 INFOs");

    // Build conversation tree from the parsed INFOs.
    let tree = build_conversation_tree(&dial.infos).expect("build_conversation_tree");

    // Should have one chain: [0x1001 (A), 0x1002 (B), 0x1003 (C)]
    assert_eq!(tree.chains.len(), 1, "should have 1 PNAM chain");
    assert_eq!(
        tree.chains[0],
        vec![0x1001, 0x1002, 0x1003],
        "PNAM chain should be ordered A→B→C"
    );

    // INFO C (0x1003) should have TCLT edge to 0x5555.
    assert_eq!(
        tree.topic_links.len(),
        1,
        "should have 1 INFO with TCLT edges"
    );
    assert_eq!(
        tree.topic_links.get(&0x1003),
        Some(&vec![0x5555]),
        "INFO C should link to topic 0x5555"
    );
}

/// Regression: #2636 / SF-D4-05 — top-level `SECH` (`BGSSoundEcho`) and
/// `AOPF` (`BGSAudioOcclusionPrimitive`) GRUPs must reach
/// `dispatch_misc_stub_group` and land in typed `EsmIndex` maps.
///
/// Pre-fix both fell to the bare `_ => skip_group` catch-all: no typed
/// capture, no counter, no `skipped_unconsumed_groups` entry — unlike
/// every one of their audio-metadata siblings (`ASPC`, `ALOC`, `MUSC`, …).
/// Neither type carries a mesh, so nothing visible was lost; the cost was
/// diagnostic. `CityCydoniaMainLevel` alone has 190 SECH + 30 AOPF REFRs,
/// and a future FourCC repurposing or content patch would have been
/// invisible. Both are genuine Starfield-era FourCCs (Gibbed
/// `FormType.cs`), not garbage.
#[test]
fn sech_and_aopf_groups_dispatch_into_typed_audio_maps() {
    let sech = build_record(
        b"SECH",
        0xBEEF_0101,
        &[(b"EDID", b"EchoCydoniaHall\0".to_vec())],
    );
    let aopf = build_record(
        b"AOPF",
        0xBEEF_0102,
        &[(b"EDID", b"OcclusionCydoniaDoor\0".to_vec())],
    );
    let mut tes4 = build_record(b"TES4", 0, &[]);
    tes4.extend_from_slice(&wrap_group(b"SECH", &sech));
    tes4.extend_from_slice(&wrap_group(b"AOPF", &aopf));
    let index = parse_esm(&tes4).unwrap();

    assert_eq!(
        index.sound_echoes.len(),
        1,
        "SECH must populate the sound_echoes map, not fall to the catch-all skip"
    );
    assert_eq!(
        index
            .sound_echoes
            .get(&0xBEEF_0101)
            .expect("SECH indexed")
            .editor_id,
        "EchoCydoniaHall"
    );

    assert_eq!(
        index.audio_occlusion_primitives.len(),
        1,
        "AOPF must populate the audio_occlusion_primitives map, not fall to the catch-all skip"
    );
    assert_eq!(
        index
            .audio_occlusion_primitives
            .get(&0xBEEF_0102)
            .expect("AOPF indexed")
            .editor_id,
        "OcclusionCydoniaDoor"
    );
}

// ── The embedded-FormID remap guards (#4066 / #4069 / #4070 / #4071) ──
//
// Source guard for the #3314 rule, extended to the record tier.
//
// `read_record_header` remaps every record's own FormID, so `EsmIndex`'s
// maps are keyed in global space. A parser that reads an *embedded*
// FormID without applying the same remap therefore stores a key that
// misses every lookup the moment the remap is non-identity — which it is
// for the second and later plugin of any multi-master load order, and for
// every ESL by construction. #3314 made this structural for `cell/` by
// making the remap a required parameter of its `read_form_id`; the guards
// below pin the same property for every parser in `records/`.
//
// Coarse by design, like `cell_loader::load`'s water-ordering guard: they
// read the sources rather than the behaviour, because the alternative for
// a latent field with no consumer is no check at all.
//
// #4069 replaced a hardcoded allowlist with this directory walk. The
// allowlist shipped four "fixes" for this class (#3400, #3401, #3714,
// #3715) and the class kept recurring, because a list of parsers someone
// remembered to write down cannot see the parser nobody wrote down.


/// Every `pub fn parse_*` in `records/`, discovered by walking the
/// directory at test time. Returns `(file, parser, signature, body)`.
///
/// #4069 — the walk is the point. The guard this replaced fed itself a
/// hardcoded list of `(file, parser)` pairs, so a parser nobody
/// remembered to add was invisible to it; that is exactly how
/// `parse_clmt` (#4066), `parse_wthr`, `parse_scpt` (#4069),
/// `parse_spel`, `parse_ench` and `parse_mesg` (#4071) each shipped an
/// unremapped cross-reference *after* #3400, #3401, #3714 and #3715 had
/// all supposedly closed this class. A list cannot detect the drift it
/// was written to prevent. `include_str!` is deliberately not used: it
/// needs literal paths, which would reintroduce a hand-maintained file
/// list one level down.
fn all_record_parsers() -> Vec<(String, String, String, String)> {
    fn walk(dir: &std::path::Path, out: &mut Vec<std::path::PathBuf>) {
        for entry in std::fs::read_dir(dir).expect("records/ is readable") {
            let path = entry.expect("readable dir entry").path();
            if path.is_dir() {
                walk(&path, out);
            } else if path.extension().is_some_and(|e| e == "rs")
                && path.file_name().is_some_and(|f| f != "tests.rs")
            {
                out.push(path);
            }
        }
    }
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src/esm/records");
    let mut files = Vec::new();
    walk(&root, &mut files);
    files.sort();
    assert!(
        files.len() > 20,
        "records/ walk found only {} files — the walk is broken, not the tree",
        files.len()
    );

    let mut found = Vec::new();
    for path in files {
        let src = std::fs::read_to_string(&path).expect("source is readable");
        // Fixtures in a `#[cfg(test)]` module are not production decoders.
        // Excise each test module by brace-matching it rather than
        // truncating the file at the first `#[cfg(test)]`: a truncating
        // strip hides every production parser defined *below* a test
        // module, which is a blind spot of exactly the kind this guard
        // exists to remove. Caught by the probe in
        // `guard_fires_on_an_unlisted_new_parser`.
        let prod = strip_test_modules(&src);
        let rel = path
            .strip_prefix(&root)
            .expect("under records/")
            .to_string_lossy()
            .into_owned();
        let prod = prod.as_str();
        for vis in [
            "pub fn parse_",
            "pub(crate) fn parse_",
            "pub(super) fn parse_",
        ] {
            let mut from = 0;
            while let Some(rel_at) = prod[from..].find(vis) {
                let at = from + rel_at;
                from = at + vis.len();
                let name_start = at + vis.len() - "parse_".len();
                let Some(paren) = prod[name_start..].find('(') else {
                    continue;
                };
                let name = prod[name_start..name_start + paren].trim().to_string();
                if !name.chars().all(|c| c.is_alphanumeric() || c == '_') {
                    continue;
                }
                // Signature spans to the `{` that opens the body.
                let Some(brace_rel) = prod[at..].find(" {") else {
                    continue;
                };
                let body_start = at + brace_rel + 1;
                let signature = prod[at..body_start].to_string();
                // Brace-match the body.
                let bytes = prod.as_bytes();
                let (mut depth, mut i, mut end) = (0usize, body_start, prod.len());
                while i < bytes.len() {
                    match bytes[i] {
                        b'{' => depth += 1,
                        b'}' => {
                            depth -= 1;
                            if depth == 0 {
                                end = i;
                                break;
                            }
                        }
                        _ => {}
                    }
                    i += 1;
                }
                found.push((
                    rel.clone(),
                    name,
                    signature,
                    prod[body_start..end].to_string(),
                ));
            }
        }
    }
    found
}

/// Does this signature declare the load-order remap? Accepts the
/// fully-qualified spelling too.
///
/// #4069 — the predecessor matched the literal string
/// `"remap: &Option<FormIdRemap>"`, so `parse_dial`, `parse_info` and
/// `parse_pack` — which spell it `&Option<crate::esm::reader::FormIdRemap>`
/// and are entirely correct — would have *failed* the guard had anyone
/// added them to its list. A guard that rejects correct code is how a
/// guard gets narrowed until it stops guarding.
fn signature_declares_remap(signature: &str) -> bool {
    let Some(at) = signature.find("remap:") else {
        return false;
    };
    let rest = &signature[at..];
    let Some(open) = rest.find("&Option<") else {
        return false;
    };
    let Some(close) = rest[open..].find('>') else {
        return false;
    };
    rest[open..open + close].trim_end().ends_with("FormIdRemap")
}

/// The u32-read idioms a FormID can arrive through in this crate.
fn reads_u32(body: &str) -> bool {
    body.contains("u32::from_le_bytes")
        || body.contains("read_u32_sub")
        || body.contains("read_sub::<")
        || body
            .match_indices(".u32")
            .any(|(i, _)| body[i..].starts_with(".u32(") || body[i..].starts_with(".u32_"))
}

/// Parsers that decode **no** u32 at all from sub-record data. The guard
/// verifies that claim mechanically, so adding any u32 read to one of
/// these fails this test and forces a decision about whether the new
/// field is a FormID. That is the half of the check the old allowlist
/// could never do.
const EXEMPT_NO_U32_READS: &[(&str, &str)] = &[
    // M65 — the MOVT movement type: EditorID, `MNAM` name and `SPED` f32s, no FormID.
    ("movt.rs", "parse_movt"),
    // M43 — the FO4 `AORU` attraction rule: three f32 and two flag bytes, no FormID.
    ("misc/world/keyword.rs", "parse_aoru"),
    // #5152 — the INFO VMAD fragment section: flags bytes and
    // length-prefixed strings only; the scripts section (which carries the
    // FormIDs) is consumed by `ScriptInstanceData::parse_with_consumed`
    // before this decoder starts, remap included.
    ("script_instance.rs", "parse_info_fragments"),
    // M47.2 — the PACK twin of the INFO decoder: flags and strings only.
    ("script_instance.rs", "parse_package_fragments"),
    ("misc/equipment.rs", "parse_bptd"),
    // CRFT-DATA-009 — the Skyrim `FURN` `WBDT`: a bench-type byte and a signed actor-value index, no FormID.
    ("misc/equipment.rs", "parse_workbench"),
    // CRFT-DATA-009 — the Starfield `FURN` `WBDT`: bench type byte only, no FormID.
    ("misc/equipment.rs", "parse_workbench_starfield"),
    // CRFT-DATA-002 — the FNV `RCCT` recipe category: EditorID, `FULL` and a flag byte, no FormID.
    ("misc/recipe.rs", "parse_rcct"),
    // TRNS carries no FormIDs at all — EDID + a pos/rot/scale/zoom float
    // struct. The only cross-record reference in the pairing (LSCR.TNAM →
    // TRNS) lives on the LSCR side, and parse_lscr remaps it.
    ("load_screen.rs", "parse_trns"),
    ("misc/effects.rs", "parse_efsh"),
    // #4219 — the walker entry points moved to `parse.rs`; the exemption
    // follows the code, and the table's mechanical no-u32-reads check still
    // verifies the claim from the new location.
    ("parse.rs", "parse_esm"),
    ("parse.rs", "parse_esm_with_load_order"),
    ("parse.rs", "parse_esm_with_options"),
    ("parse.rs", "parse_esm_file"),
    ("misc/effects.rs", "parse_expl"),
    ("misc/character.rs", "parse_eyes"),
    ("global.rs", "parse_glob"),
    ("global.rs", "parse_gmst"),
    ("god_rays.rs", "parse_gdry"),
    ("god_rays.rs", "parse_voli"),
    ("misc/character.rs", "parse_hair"),
    ("misc/character.rs", "parse_hdpt"),
    ("misc/character.rs", "parse_idle"),
    ("misc/world/lighting.rs", "parse_imgs"),
    ("misc/effects.rs", "parse_imod"),
    ("misc/effects.rs", "parse_ipct"),
    ("misc/effects.rs", "parse_ipds"),
    ("misc/equipment.rs", "parse_minimal_esm_record"),
    ("mswp.rs", "parse_mswp"),
    ("pathgrid.rs", "parse_pgrd"),
    ("script_instance.rs", "parse_quest_fragments"),
    ("misc/effects.rs", "parse_repu"),
    ("script_instance.rs", "parse_scene_fragments"),
    ("misc/equipment.rs", "parse_slgm"),
    ("soun.rs", "parse_soun"),
    ("soun.rs", "parse_sndr"),
];

/// Parsers that *do* read u32s but still take no remap, each with the
/// hand-audited reason why that is correct. This list is deliberately
/// short and every entry costs a human decision — that is the point.
const EXEMPT_JUSTIFIED: &[(&str, &str, &str)] = &[
    (
        "script_instance.rs",
        "parse_skyrim_perk_fragments",
        "The one u32 it reads per fragment is the \"Fragment Index\" an activate entry's `EPF3` names, not a FormID; \
         the scripts section that carries the FormIDs is consumed by `ScriptInstanceData::parse_with_consumed` first.",
    ),
    (
        "script_instance.rs",
        "parse_indexed_fragments",
        "The one u32 it reads is the fragment index (a terminal menu item id), \
         not a FormID; the scripts section that carries the FormIDs is consumed \
         by `ScriptInstanceData::parse_with_consumed` first, and the fragment \
         script's own property table is walked for width only.",
    ),
    (
        "script_instance.rs",
        "parse_quest_alias_scripts",
        "The raw decoder: `parse_quest_alias_scripts_with_remap` is the \
         production entry point and promotes every Object property's FormID, \
         as `ScriptInstanceData::parse_with_remap` does for the scripts \
         section.",
    ),
    (
        "actor/class.rs",
        "parse_clas",
        "CLAS DATA is attribute/specialization/skill *indices* and a flag \
         word — ordinals into a fixed roster, not FormIDs. See CHARAL's \
         AVIF handling for where the ids actually come from.",
    ),
    (
        "misc/character.rs",
        "parse_csty",
        "The legacy CSTD flags and Skyrim DATA flags are bitfields.",
    ),
    (
        "condition.rs",
        "parse_ctda",
        "The post-pass idiom: `parse_ctda` is the raw decoder and is never \
         a walker's entry point. `push_ctda` owns the remap and runs \
         `remap_condition_form_ids` over the decoded Condition — which is \
         what remaps `reference_form_id`, a `Use Global` comparand and \
         `param_1`. A function-scoped read scan reports this as a false \
         positive; see #3715's note and `parse_regn`/`parse_navm`.",
    ),
    (
        "gras.rs",
        "parse_gras",
        "GRAS DATA's u32 is `water_distance_application`, an enum tag.",
    ),
    (
        "reflection.rs",
        "parse_bgs_reflection",
        "The BGS reflection container's u32s are the BETH version/chunk \
         count and per-chunk payload sizes — container framing, not \
         FormIDs. The only cross-record FormID (RFDP) is read by \
         `parse_wths`, which takes the remap.",
    ),
    (
        "misc/imagespace.rs",
        "parse_imad",
        "IMAD DNAM's u32 is an animatable-field flag word.",
    ),
    (
        "misc/world/navigation.rs",
        "parse_navi",
        "NAVI NVER's u32 is a format version number.",
    ),
    (
        "script_instance.rs",
        "parse_with_consumed",
        "The raw half of a two-variant decoder, and an associated fn on \
         ScriptInstanceData rather than a dispatch-level record parser. \
         VMAD Object-property FormIDs are remapped by `parse_with_remap`, \
         which is what the production walkers call (`common.rs`'s \
         CommonNamedFields and `misc/quest.rs`). The two in-file uses of \
         this variant discard the parsed properties entirely and keep only \
         the consumed-length boundary for fragment decoding.",
    ),
    (
        "misc/effects.rs",
        "parse_proj",
        "PROJ DATA's u32 is a flag word; the record's FormID-bearing \
         fields are not decoded yet, so `EXEMPT_NO_U32_READS`'s mechanical \
         check would not cover it.",
    ),
];

/// **The inversion (#4069).** Every record parser must take the
/// load-order remap, or appear in one of the two exemption tables above
/// with a reason. The default is "must remap"; an exemption costs a
/// deliberate edit and a written justification.
///
/// What this catches that the old allowlist could not: a *new* parser,
/// or one nobody thought to list. What it still cannot catch: a parser
/// that takes `remap` and then forgets to apply it on one arm — that was
/// `parse_perk`'s `EPFD` (#4069), and it is guarded separately by
/// [`parsers_that_take_a_remap_actually_use_it`] below. Say what a guard
/// does not cover, or the next audit rediscovers it as a surprise.
#[test]
fn every_record_parser_takes_a_remap_or_is_explicitly_exempt() {
    let parsers = all_record_parsers();
    assert!(
        parsers.len() > 60,
        "expected the whole records/ parser surface, found {}",
        parsers.len()
    );

    let no_u32: std::collections::HashSet<_> = EXEMPT_NO_U32_READS.iter().copied().collect();
    let justified: std::collections::HashSet<_> =
        EXEMPT_JUSTIFIED.iter().map(|(f, p, _)| (*f, *p)).collect();

    let mut missing = Vec::new();
    let mut broke_no_u32 = Vec::new();
    let mut seen = std::collections::HashSet::new();

    for (file, parser, signature, body) in &parsers {
        let key = (file.as_str(), parser.as_str());
        seen.insert((file.clone(), parser.clone()));
        if signature_declares_remap(signature) {
            continue;
        }
        if no_u32.contains(&key) {
            if reads_u32(body) {
                broke_no_u32.push(format!("{file}::{parser}"));
            }
            continue;
        }
        if justified.contains(&key) {
            continue;
        }
        missing.push(format!("{file}::{parser}"));
    }

    assert!(
        missing.is_empty(),
        "these record parsers neither take `remap: &Option<FormIdRemap>` nor \
         carry an exemption:\n  {}\n\nA parser that reads a cross-record \
         FormID MUST take the remap (see #4066 / #4069 / #4070 / #4071). If \
         it genuinely reads none, add it to EXEMPT_NO_U32_READS; if it reads \
         u32s that are not FormIDs, add it to EXEMPT_JUSTIFIED with the \
         reason.",
        missing.join("\n  ")
    );
    assert!(
        broke_no_u32.is_empty(),
        "these parsers are listed in EXEMPT_NO_U32_READS but now read a u32 \
         from sub-record data:\n  {}\n\nDecide whether the new field is a \
         cross-record FormID. If it is, thread `remap` and wrap the read in \
         `remap_fid`. If it is not, move the entry to EXEMPT_JUSTIFIED with \
         the reason.",
        broke_no_u32.join("\n  ")
    );

    // A stale exemption is how the old allowlist rotted: entries outlived
    // the code they described and nobody noticed.
    let all_exemptions = EXEMPT_NO_U32_READS
        .iter()
        .map(|(f, p)| (*f, *p))
        .chain(EXEMPT_JUSTIFIED.iter().map(|(f, p, _)| (*f, *p)));
    for (file, parser) in all_exemptions {
        assert!(
            seen.contains(&(file.to_string(), parser.to_string())),
            "stale exemption: {file}::{parser} no longer exists — remove it"
        );
    }
    for (_, parser, reason) in EXEMPT_JUSTIFIED {
        assert!(
            reason.len() > 30,
            "{parser}'s exemption reason is too thin to be a justification"
        );
    }
}

/// The guards above are only as trustworthy as their three pure helpers,
/// so exercise each directly with a passing AND a failing case. #3715's
/// predecessor test made this point and it still holds: a detector that
/// has only ever been run against already-correct sources proves nothing.
/// Every case below was an actual defect during #4069's implementation,
/// not a hypothetical.
#[test]
fn guard_helpers_detect_what_they_claim_to() {
    // --- signature_declares_remap ---
    assert!(!signature_declares_remap(
        "pub fn parse_clmt(form_id: u32, subs: &[SubRecord], game: GameKind) -> ClimateRecord {"
    ));
    assert!(signature_declares_remap(
        "pub fn parse_clmt(form_id: u32, subs: &[SubRecord], remap: &Option<FormIdRemap>) -> C {"
    ));
    // The fully-qualified spelling `parse_dial` / `parse_info` / `parse_pack`
    // actually use. The predecessor matched a literal string and would have
    // rejected all three as missing the parameter.
    assert!(signature_declares_remap(
        "pub fn parse_dial(f: u32, s: &[SubRecord], remap: &Option<crate::esm::reader::FormIdRemap>) -> D {"
    ));
    // A same-named parameter of a different type must not satisfy it.
    assert!(!signature_declares_remap(
        "pub fn parse_x(remap: &Option<SomethingElse>) -> X {"
    ));

    // --- strip_test_modules ---
    // Block form: the module goes, the code after it stays.
    let block = "pub fn parse_a() {}\n#[cfg(test)]\nmod tests { fn t() {} }\npub fn parse_b() {}\n";
    let s = strip_test_modules(block);
    assert!(s.contains("parse_a") && s.contains("parse_b"), "{s}");
    assert!(!s.contains("fn t()"), "{s}");
    // Block-LESS form (`gras.rs`, `mod.rs`, `actor/mod.rs`). Looking for
    // `{` before `;` here brace-matches into the *next* function and eats
    // it — the bug that let an unlisted probe parser pass this guard.
    let declless =
        "#[cfg(test)]\n#[path = \"g_tests.rs\"]\nmod tests;\npub fn parse_below() -> G { g() }\n";
    let s = strip_test_modules(declless);
    assert!(
        s.contains("parse_below"),
        "a parser defined below a block-less `mod tests;` must stay visible: {s}"
    );

    // --- reads_u32 ---
    assert!(reads_u32("let v = u32::from_le_bytes(b);"));
    assert!(reads_u32("let v = r.u32_or_default();"));
    assert!(reads_u32("let v = r.u32();"));
    assert!(reads_u32("read_sub::<MagicEffectHeader>(sub)"));
    assert!(!reads_u32(
        "let v = r.u16_or_default(); let w = r.f32_or_default();"
    ));
    // `.u32` as a prefix of an unrelated identifier must not count.
    assert!(!reads_u32("let v = cfg.u32max;"));
}

/// The second blind spot (#4069): `parse_perk` held `remap` and used it
/// for `PRKE`'s quest/spell ids, but built the `EPFD` function-type-4
/// payload raw. A parser that declares the parameter and never calls
/// `remap_fid` (or forwards it) is either dead weight or a bug.
#[test]
fn parsers_that_take_a_remap_actually_use_it() {
    let mut unused = Vec::new();
    for (file, parser, signature, body) in all_record_parsers() {
        if !signature_declares_remap(&signature) {
            continue;
        }
        let uses = body.contains("remap_fid(")
            || body.contains("remap)")
            || body.contains("remap,")
            || body.contains("remap.")
            || body.contains(".remap(");
        if !uses {
            unused.push(format!("{file}::{parser}"));
        }
    }
    assert!(
        unused.is_empty(),
        "these parsers declare `remap` but never use it:\n  {}",
        unused.join("\n  ")
    );
}

/// The five hand-rolled copies of `remap_fid` that had grown up across
/// `records/` are gone; `common::remap_fid` is the one definition. A
/// sixth copy is how the rule drifts out of a parser again.
#[test]
fn remap_fid_has_exactly_one_definition() {
    let sources = [
        ("actor/mod.rs", include_str!("actor/mod.rs")),
        ("actor/npc.rs", include_str!("actor/npc.rs")),
        ("actor/race.rs", include_str!("actor/race.rs")),
        ("actor/class.rs", include_str!("actor/class.rs")),
        ("actor/faction.rs", include_str!("actor/faction.rs")),
        ("container.rs", include_str!("container.rs")),
        ("misc/pack.rs", include_str!("misc/pack.rs")),
        ("misc/water.rs", include_str!("misc/water.rs")),
        ("outfit.rs", include_str!("outfit.rs")),
        ("scol.rs", include_str!("scol.rs")),
        ("pkin.rs", include_str!("pkin.rs")),
        ("misc/world/navigation.rs", include_str!("misc/world/navigation.rs")),
        ("misc/world/region.rs", include_str!("misc/world/region.rs")),
        ("misc/world/keyword.rs", include_str!("misc/world/keyword.rs")),
        ("misc/world/lighting.rs", include_str!("misc/world/lighting.rs")),
        ("misc/world/activator_terminal.rs", include_str!("misc/world/activator_terminal.rs")),
    ];
    for (file, source) in sources {
        assert!(
            !source.contains("fn remap_fid("),
            "{file} re-defines remap_fid — import common::remap_fid instead",
        );
    }
    assert!(
        include_str!("common.rs").contains("pub fn remap_fid("),
        "common.rs must own the single definition",
    );
}

/// #4278 — [`DISPATCH_HANDLED_FOURCCS`] must stay in lockstep with the
/// `match &label` arms it describes. That list is what `sf_smoke` reports
/// routing coverage from, and while it was hand-maintained in the tool it
/// drifted three times, each time calling a live dispatch arm "skip".
///
/// The arm set is re-derived from `parse.rs`'s own source at test time,
/// and
/// only from the slice between the match and its catch-all — so the
/// const's own literals cannot be what the scan finds.
#[test]
fn dispatch_handled_fourccs_matches_the_live_dispatch_arms() {
    const PARSE_RS: &str = include_str!("parse.rs");

    let start = PARSE_RS
        .find("        match &label {")
        .expect("the top-level dispatch match");
    let end = PARSE_RS[start..]
        .find("            _ => {")
        .expect("the dispatch catch-all arm")
        + start;

    let mut arms: Vec<[u8; 4]> = Vec::new();
    for line in PARSE_RS[start..end].lines() {
        if line.trim_start().starts_with("//") {
            continue;
        }
        let mut rest = line;
        while let Some(at) = rest.find("b\"") {
            rest = &rest[at + 2..];
            let Some(close) = rest.find('"') else { break };
            if close == 4 {
                let mut fourcc = [0u8; 4];
                fourcc.copy_from_slice(&rest.as_bytes()[..4]);
                if !arms.contains(&fourcc) {
                    arms.push(fourcc);
                }
            }
            rest = &rest[close + 1..];
        }
    }
    assert!(
        arms.len() > 100,
        "the arm scan found only {} labels — the scan broke, not the list",
        arms.len()
    );

    // PDCL's arm skips consciously and routes nowhere; see the const's doc.
    arms.retain(|fourcc| fourcc != b"PDCL");
    arms.sort_unstable();
    let mut listed = DISPATCH_HANDLED_FOURCCS.to_vec();
    listed.sort_unstable();

    let name = |f: &[u8; 4]| String::from_utf8_lossy(f).into_owned();
    let missing: Vec<String> = arms
        .iter()
        .filter(|f| !listed.contains(f))
        .map(name)
        .collect();
    let extra: Vec<String> = listed
        .iter()
        .filter(|f| !arms.contains(f))
        .map(name)
        .collect();
    assert!(
        missing.is_empty() && extra.is_empty(),
        "DISPATCH_HANDLED_FOURCCS has drifted from the dispatch match: \
         dispatched but unlisted {missing:?}, listed but not dispatched {extra:?}"
    );
}

/// #5758 — the checked-in `.claude/audit-baselines/sf-esm/*.tsv` files
/// predate ten dispatch arms, so every `handled` flag they recorded for
/// those FourCCs was wrong and the audit skill's "diff against the
/// baseline" first step showed 20 expected diffs — enough noise for a
/// genuinely dropped arm to hide in. This default-lane test reads the
/// committed TSVs (no game data needed) and pins the `handled` column
/// against [`DISPATCH_HANDLED_FOURCCS`] in both directions: a top-level
/// row may not claim `handled=1` for an unlisted FourCC, and a listed
/// FourCC that appears as a top-level row may not read `handled=0` — the
/// latter is the tripwire that turns "new dispatch arm landed without
/// regenerating the baseline" red instead of silent. Regenerate with
/// `cargo run --release -p byroredux-plugin --example sf_smoke --
/// <Starfield>/Data/<name>.esm --tsv --recurse`. Leaf rows are checked in the
/// stale direction only (#6807): a dispatched FourCC may not read `handled=0`
/// on a leaf row either, since a half-regenerated baseline hides a genuinely
/// dropped arm behind spurious 0 -> 1 diffs.
#[test]
fn sf_esm_baseline_handled_column_tracks_the_dispatch_list() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let baselines = [
        "Starfield",
        "BlueprintShips-Starfield",
        "Constellation",
        "OldMars",
        "ShatteredSpace",
    ];
    let listed: Vec<String> = DISPATCH_HANDLED_FOURCCS
        .iter()
        .map(|f| String::from_utf8_lossy(f).into_owned())
        .collect();
    let mut failures = Vec::new();
    for name in baselines {
        let path = root
            .join(".claude/audit-baselines/sf-esm")
            .join(format!("{name}.tsv"));
        let tsv = std::fs::read_to_string(&path)
            .unwrap_or_else(|e| panic!("cannot read {}: {e}", path.display()));
        for line in tsv.lines().filter(|l| !l.starts_with('#')) {
            let cols: Vec<&str> = line.split('\t').collect();
            // columns: scope fourcc grup_count bytes_total immediate_records handled byte_error
            let is_leaf = cols.first() == Some(&"leaf");
            if (cols.first() != Some(&"top") && !is_leaf) || cols.len() < 7 {
                continue;
            }
            let (fourcc, handled) = (cols[1], cols[5]);
            let is_listed = listed.iter().any(|l| l == fourcc);
            match (handled, is_listed) {
                ("1", false) if !is_leaf => failures.push(format!(
                    "{name}: {fourcc} claims handled=1 but has no dispatch arm"
                )),
                (_, true) if handled != "1" => failures.push(format!(
                    "{name}: {fourcc} is a dispatched arm but the baseline still reads \
                     handled={handled} — regenerate the TSV (see this test's doc)"
                )),
                _ => {}
            }
        }
    }
    assert!(
        failures.is_empty(),
        "sf-esm baseline `handled` column is stale against the dispatch list \
         (#5758):\n{}",
        failures.join("\n"),
    );
}

/// #4175 — a parser that has a real `FormIdRemap` in scope must never
/// hand `&None` to `CommonNamedFields`/`CommonItemFields`, which would
/// decode that record's `SCRI`/`VMAD` FormIDs in plugin-local space and
/// silently drop the load-order composition the caller was given.
///
/// There used to be an identity `from_subs(subs)` wrapper doing exactly
/// that at 18 of its ~40 call sites. Deleting it fixed those sites, but
/// nothing stopped the next parser from passing `&None` by hand — and the
/// damage is invisible on the single-master case every default CLI
/// invocation uses, which is how #2189 and #4067 each survived a release.
///
/// The `records/` tree is walked at test time rather than compared against
/// a list of files, because the file nobody wrote down is precisely the one
/// a hardcoded list cannot see.
#[test]
fn no_parser_with_a_remap_in_scope_passes_an_identity_remap() {
    fn enclosing_fn_signature(src: &str, at: usize) -> &str {
        let head = &src[..at];
        let mut cursor = head.len();
        while let Some(line_start) = head[..cursor].rfind('\n') {
            let line = &head[line_start + 1..];
            let trimmed = line.trim_start();
            if trimmed.starts_with("fn ") || trimmed.starts_with("pub fn ") {
                let end = line.find('{').unwrap_or(line.len().min(400));
                return &line[..end];
            }
            cursor = line_start;
        }
        ""
    }

    // Composed at runtime so this test's own source cannot satisfy the scan.
    let identity = format!("{}{}", ",&", "None)");
    let mut offenders: Vec<String> = Vec::new();
    let mut scanned = 0usize;
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src/esm/records");
    let mut stack = vec![root];
    while let Some(dir) = stack.pop() {
        for entry in std::fs::read_dir(&dir).expect("records/ must be readable") {
            let path = entry.expect("readable dir entry").path();
            if path.is_dir() {
                stack.push(path);
                continue;
            }
            if path.extension().and_then(|e| e.to_str()) != Some("rs") {
                continue;
            }
            let src = std::fs::read_to_string(&path).expect("readable source file");
            scanned += 1;
            for (at, _) in src.match_indices("::from_subs_with_remap(") {
                // Whitespace-insensitive: rustfmt may have split the call
                // across lines, and a wrapped call is exactly the one a
                // line-oriented scan would wave through.
                let tail: String = src[at..]
                    .chars()
                    .take_while(|c| *c != ';')
                    .filter(|c| !c.is_whitespace())
                    .collect();
                if !tail.contains(&identity) {
                    continue;
                }
                let signature = enclosing_fn_signature(&src, at);
                if signature.contains("remap") {
                    offenders.push(format!(
                        "{}: {}",
                        path.file_name().unwrap_or_default().to_string_lossy(),
                        signature.trim()
                    ));
                }
            }
        }
    }
    assert!(
        scanned > 20,
        "the records/ walk scanned only {scanned} files — the walk broke, not the code"
    );
    assert!(
        offenders.is_empty(),
        "these parsers take a `remap` but pass the identity remap to the shared \
         common-field decoder, so their SCRI/VMAD FormIDs stay plugin-local \
         (#4175): {offenders:?}"
    );
}

/// #6790 -- an FO4 `MUST` (Skyrim's layout) lands in `music_tracks`; Starfield's different layout stays out.
#[test]
fn must_tracks_are_stored_for_skyrim_fo4_and_fo76_only() {
    let plugin = |hedr_version: f32| {
        let mut hedr = hedr_version.to_le_bytes().to_vec();
        hedr.extend_from_slice(&[0; 8]);
        let mut data = build_record(b"TES4", 0, &[(b"HEDR", hedr)]);
        data.extend(wrap_group(
            b"MUST",
            &build_record(
                b"MUST",
                0x77,
                &[
                    (b"EDID", b"FoTrack\0".to_vec()),
                    (b"CNAM", 0x6ED7_E048u32.to_le_bytes().to_vec()),
                    (b"ANAM", b"music\\a.wav\0".to_vec()),
                ],
            ),
        ));
        data
    };
    let fo4 = parse_esm(&plugin(1.0)).unwrap();
    assert_eq!(fo4.game, GameKind::Fallout4);
    assert_eq!(fo4.music_tracks[&0x77].file, "music\\a.wav");
    let starfield = parse_esm(&plugin(0.96)).unwrap();
    assert_eq!(starfield.game, GameKind::Starfield);
    assert!(starfield.music_tracks.is_empty());
}

/// #6791 -- an FO76 `VOLI` (Skyrim's layout minus `LNAM`) lands in `volumetric_lighting`, so the weather
/// `HNAM` references resolve; Starfield's reflection-blob `VOLI` stays walked and unstored.
#[test]
fn voli_is_stored_for_skyrim_and_fo76_only() {
    let plugin = |hedr_version: f32| {
        let mut hedr = hedr_version.to_le_bytes().to_vec();
        hedr.extend_from_slice(&[0; 8]);
        let mut data = build_record(b"TES4", 0, &[(b"HEDR", hedr)]);
        data.extend(wrap_group(
            b"VOLI",
            &build_record(
                b"VOLI",
                0x55,
                &[(b"EDID", b"FoVoli\0".to_vec()), (b"CNAM", 2.5f32.to_le_bytes().to_vec())],
            ),
        ));
        data
    };
    let fo76 = parse_esm(&plugin(280.0)).unwrap();
    assert_eq!(fo76.game, GameKind::Fallout76);
    assert_eq!(fo76.volumetric_lighting[&0x55].intensity, 2.5);
    let starfield = parse_esm(&plugin(0.96)).unwrap();
    assert!(starfield.volumetric_lighting.is_empty());
}

/// LMC-REC-011 — a NAVM a later plugin marks Deleted leaves the merged index. The #1272 drain moved each cell's NAVMs
/// into `navmeshes` after the plugin's own #3543 prune, so the tombstone survived its plugin's parse and the fold put it
/// back over the master's pruned copy: Dawnguard's 59 deleted Skyrim.esm navmeshes (71 on Skyrim SE + DLC, 8 on
/// Fallout 4 + DLC) stayed resident.
#[test]
fn a_navmesh_a_later_plugin_deletes_leaves_the_merged_index() {
    const CELL: u32 = 0x0000_0A00;
    const NAVM: u32 = 0x0000_0A01;
    let plugin = |masters: &[&str], navm_flags: u32| {
        let mast: Vec<(&[u8; 4], Vec<u8>)> = masters.iter().map(|m| (b"MAST", format!("{m}\0").into_bytes())).collect();
        let mut data = build_record(b"TES4", 0, &mast);
        let mut navm = build_record(b"NAVM", NAVM, &[]);
        navm[8..12].copy_from_slice(&navm_flags.to_le_bytes());
        let cell = build_record(b"CELL", CELL, &[(b"EDID", b"NavCell\0".to_vec()), (b"DATA", vec![0x01])]);
        let temporary = wrap_sub_group(CELL.to_le_bytes(), 9, &navm);
        let children = wrap_sub_group(CELL.to_le_bytes(), 6, &temporary);
        let sub_block = wrap_sub_group(0u32.to_le_bytes(), 3, &[cell, children].concat());
        let block = wrap_sub_group(0u32.to_le_bytes(), 2, &sub_block);
        data.extend_from_slice(&wrap_group(b"CELL", &block));
        parse_esm(&data).unwrap()
    };
    let mut merged = plugin(&[], 0);
    assert!(merged.navmeshes.contains_key(&NAVM), "the master's navmesh is indexed");
    let deleting = plugin(&["Master.esm"], 0x20);
    assert!(!deleting.navmeshes.contains_key(&NAVM), "a plugin's own parse drops the NAVM it tombstones");
    merged.merge_from(deleting);
    assert!(!merged.navmeshes.contains_key(&NAVM), "the deletion removes the master's navmesh from the fold");
    assert!(merged.cells.cells.contains_key("navcell"), "the cell itself stays");
}

/// #7842 — Oblivion's Quest Item flag (record header bit 10) reaches every item arm: the shared item dispatch
/// (`MISC`) and the two that bypass it (`CLOT`, `SLGM`). Skyrim marks quest objects through aliases, so the same
/// bit on a Skyrim record is not a quest item.
#[test]
fn the_quest_item_header_flag_is_read_on_oblivion_items_and_not_on_skyrim() {
    const QUEST_ITEM: u32 = 1 << 10;
    let flagged = |mut record: Vec<u8>| {
        record[8..12].copy_from_slice(&QUEST_ITEM.to_le_bytes());
        record
    };
    let mut data = 5u32.to_le_bytes().to_vec();
    data.extend_from_slice(&0.5f32.to_le_bytes());
    let subs: Vec<(&[u8; 4], Vec<u8>)> = vec![
        (b"EDID", b"TestQuestThing\0".to_vec()),
        (b"MODL", b"clutter\\thing.nif\0".to_vec()),
        (b"DATA", data),
    ];
    let mut bytes = build_oblivion_tes4();
    for (label, form) in [(b"MISC", 0x0100_1001u32), (b"CLOT", 0x0100_1002), (b"SLGM", 0x0100_1003)] {
        bytes.extend(wrap_group_obl(label, &flagged(build_record_obl(label, form, &subs))));
    }
    bytes.extend(wrap_group_obl(b"KEYM", &build_record_obl(b"KEYM", 0x0100_1004, &subs)));
    let index = parse_esm_with_load_order(&bytes, Some(FormIdRemap::regular(2, vec![0]))).unwrap();
    assert_eq!(index.game, GameKind::Oblivion);
    for (form, quest) in [(0x0200_1001, true), (0x0200_1002, true), (0x0200_1003, true), (0x0200_1004, false)] {
        assert_eq!(index.items[&form].common.quest_item, quest, "{form:08X}");
    }

    let mut hedr = 1.71f32.to_le_bytes().to_vec();
    hedr.extend_from_slice(&[0; 8]);
    let mut bytes = build_record(b"TES4", 0, &[(b"HEDR", hedr)]);
    bytes.extend(wrap_group(b"MISC", &flagged(build_record(b"MISC", 0x0100_1001, &subs))));
    let index = parse_esm_with_load_order(&bytes, Some(FormIdRemap::regular(2, vec![0]))).unwrap();
    assert_eq!(index.game, GameKind::Skyrim);
    assert!(!index.items[&0x0200_1001].common.quest_item);
}

/// #8047 — the Quest Item flag also reaches the Fallout New Vegas item arms that bypass the shared item dispatch: `IMOD`
/// (a weapon mod is itself the carried item), `CCRD` and `CMNY`. A walker that drops the record flags left a mod's quest
/// weapon mod droppable and sellable.
#[test]
fn the_quest_item_header_flag_is_read_on_new_vegas_weapon_mods_and_caravan_items() {
    const QUEST_ITEM: u32 = 1 << 10;
    let flagged = |mut record: Vec<u8>| {
        record[8..12].copy_from_slice(&QUEST_ITEM.to_le_bytes());
        record
    };
    let subs: Vec<(&[u8; 4], Vec<u8>)> = vec![
        (b"EDID", b"TestQuestThing\0".to_vec()),
        (b"MODL", b"clutter\\thing.nif\0".to_vec()),
        (b"DATA", 5u32.to_le_bytes().to_vec()),
    ];
    let mut bytes = tes4_with_hedr(1.34);
    for (label, id, quest) in [
        (b"IMOD", 0x0100_0010u32, true),
        (b"IMOD", 0x0100_0011, false),
        (b"CCRD", 0x0100_0020, true),
        (b"CCRD", 0x0100_0021, false),
        (b"CMNY", 0x0100_0030, true),
        (b"CMNY", 0x0100_0031, false),
    ] {
        let record = build_record(label, id, &subs);
        bytes.extend(wrap_group(label, &if quest { flagged(record) } else { record }));
    }
    let index = parse_esm_with_load_order(&bytes, Some(FormIdRemap::regular(2, vec![0]))).unwrap();
    assert_eq!(index.game, GameKind::Fallout3NV);
    for (form, quest) in [
        (0x0200_0010, true),
        (0x0200_0011, false),
        (0x0200_0020, true),
        (0x0200_0021, false),
        (0x0200_0030, true),
        (0x0200_0031, false),
    ] {
        assert_eq!(index.items[&form].common.quest_item, quest, "{form:08X}");
    }
}

/// #7840 — an Oblivion sigil stone is an item: its 9-byte `DATA` (uses, value, weight) reaches `index.items`, which
/// loot expansion, the inventory catalog and pickup read, and a leveled list holding it expands to it. The
/// name-only `sigil_stones` table and the placement static stay.
#[test]
fn an_oblivion_sigil_stone_becomes_an_item() {
    let mut data = vec![10u8];
    data.extend_from_slice(&800u32.to_le_bytes());
    data.extend_from_slice(&0.5f32.to_le_bytes());
    let subs: Vec<(&[u8; 4], Vec<u8>)> = vec![
        (b"EDID", b"SigilStone5A\0".to_vec()),
        (b"FULL", b"Transcendent Sigil Stone\0".to_vec()),
        (b"MODL", b"oblivion\\sigilstone\\sigilstone01.nif\0".to_vec()),
        (b"ICON", b"oblivion\\sigilstone.dds\0".to_vec()),
        (b"DATA", data),
        (b"EFID", b"FIDG".to_vec()),
        (b"EFIT", vec![0; 24]),
    ];
    let mut bytes = build_oblivion_tes4();
    bytes.extend(wrap_group_obl(b"SGST", &build_record_obl(b"SGST", 0x0100_1234, &subs)));
    let index = parse_esm_with_load_order(&bytes, Some(FormIdRemap::regular(2, vec![0]))).unwrap();
    let id = 0x0200_1234;
    let item = &index.items[&id];
    assert_eq!(item.common.full_name, "Transcendent Sigil Stone");
    assert_eq!((item.common.value, item.common.weight), (800, 0.5));
    assert_eq!(item.common.icon_path, "oblivion\\sigilstone.dds");
    assert!(matches!(item.kind, ItemKind::Misc));
    assert!(index.sigil_stones.contains_key(&id) && index.cells.statics.contains_key(&id));
    let mut inventory_forms = Vec::new();
    crate::equip::expand_leveled_form_id(id, 1, &index, &mut inventory_forms);
    assert_eq!(inventory_forms, vec![id]);
}
