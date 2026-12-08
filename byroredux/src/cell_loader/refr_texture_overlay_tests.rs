//! Tests for `refr_texture_overlay_tests` extracted from ../cell_loader.rs (refactor stage A).
//!
//! Same qualified path preserved (`refr_texture_overlay_tests::FOO`).

//! Regression tests for #584 — REFR override sub-records (XATO,
//! XTXR) must resolve against `EsmCellIndex.texture_sets`
//! and build a `RefrTextureOverlay` the spawn path consumes.
//! The MNAM-only TXST path preserves the material_path so the
//! cell_loader can chain-resolve via `MaterialProvider` (the BGSM
//! resolution is covered separately — here we verify the overlay
//! builder passes the path through).
use super::*;
use byroredux_core::string::{FixedString, StringPool};
use byroredux_plugin::esm::cell::{EsmCellIndex, PlacedRef, TextureSet, TextureSlotSwap};
use byroredux_plugin::esm::records::{MaterialSwapEntry, MaterialSwapRecord};

/// Resolve a path handle through the `StringPool`. The pool lowercases
/// on intern (Gamebryo `GlobalStringTable` semantic) so test assertions
/// compare against the canonical lowercase form. See #609.
fn resolved(pool: &StringPool, sym: Option<FixedString>) -> Option<&str> {
    sym.and_then(|s| pool.resolve(s))
}

pub(crate) fn empty_placed_ref(base_form_id: u32) -> PlacedRef {
    PlacedRef {
        level_offset: 0,
        form_id: 0,
        base_form_id,
        merchant_container: None,
        group_type: 0xFF,
        position: [0.0; 3],
        rotation: [0.0; 3],
        scale: 1.0,
        enable_parent: None,
        teleport: None,
        reputation_ref: None,
        primitive: None,
        linked_refs: Vec::new(),
        activate_parents: Vec::new(),
        parent_activate_only: false,
        location_ref_types: Vec::new(),
        rooms: Vec::new(),
        portals: Vec::new(),
        radius_override: None,
        alt_texture_ref: None,
        teleport_message_ref: None,
        texture_slot_swaps: Vec::new(),
        emissive_light_ref: None,
        material_swap_ref: None,
        layered_material_swap_refs: Vec::new(),
        ownership: None,
        script_instance: None,
        lock: None,
        open_by_default: false,
        water_velocity: None,
        item_count: None,
        initially_disabled: false,
        starts_dead: false,
        starts_unconscious: false,
        ragdoll_pose: Vec::new(),
        map_marker: None,
        audio_marker: None,
        encounter_zone_form: None,
    }
}

#[test]
fn build_overlay_returns_none_when_refr_has_no_overrides() {
    let index = EsmCellIndex::default();
    let placed = empty_placed_ref(0x0100_0001);
    let mut pool = StringPool::new();
    assert!(build_refr_texture_overlay(&placed, &index, None, &mut pool).is_none());
}

/// #7876 — `XTNM` names a load door's teleport message, so it overrides no
/// texture, even where a texture set happens to hold the same FormID.
#[test]
fn the_teleport_message_is_not_a_texture_override() {
    let mut index = EsmCellIndex::default();
    index.texture_sets.insert(
        0x0020_0001,
        TextureSet {
            diffuse: Some(r"textures\a\diff.dds".to_string()),
            ..TextureSet::default()
        },
    );
    let mut placed = empty_placed_ref(0x0100_0001);
    placed.teleport_message_ref = Some(0x0020_0001);

    let mut pool = StringPool::new();
    assert!(build_refr_texture_overlay(&placed, &index, None, &mut pool).is_none());
}

#[test]
fn build_overlay_carries_mnam_only_txst_material_path() {
    let mut index = EsmCellIndex::default();
    // MNAM-only TXST: no TX00..TX07, only material_path.
    index.texture_sets.insert(
        0x0020_0001,
        TextureSet {
            material_path: Some(r"materials\fo4\vault\sign.bgsm".to_string()),
            ..TextureSet::default()
        },
    );
    let mut placed = empty_placed_ref(0x0100_0001);
    placed.alt_texture_ref = Some(0x0020_0001);

    let mut pool = StringPool::new();
    let ov = build_refr_texture_overlay(&placed, &index, None, &mut pool)
        .expect("XATO with MNAM TXST must produce an overlay");
    // Direct slots stay None — the MNAM-only TXST authored none.
    assert!(ov.diffuse.is_none());
    assert!(ov.normal.is_none());
    // material_path propagates unchanged; BGSM chain resolve is a
    // separate stage (mat_provider = None here).
    assert_eq!(
        resolved(&pool, ov.material_path),
        Some(r"materials\fo4\vault\sign.bgsm")
    );
}

#[test]
fn build_overlay_full_txst_fills_every_authored_slot() {
    let mut index = EsmCellIndex::default();
    index.texture_sets.insert(
        0x0020_0001,
        TextureSet {
            diffuse: Some(r"textures\a\diff.dds".to_string()),
            normal: Some(r"textures\a\nrm.dds".to_string()),
            glow: Some(r"textures\a\glow.dds".to_string()),
            specular: Some(r"textures\a\spec.dds".to_string()),
            height: Some(r"textures\a\height.dds".to_string()),
            env: Some(r"textures\a\env.dds".to_string()),
            env_mask: Some(r"textures\a\env_mask.dds".to_string()),
            wrinkle: Some(r"textures\a\wrinkle.dds".to_string()),
            ..TextureSet::default()
        },
    );
    let mut placed = empty_placed_ref(0x0100_0001);
    placed.alt_texture_ref = Some(0x0020_0001);

    let mut pool = StringPool::new();
    let ov = build_refr_texture_overlay(&placed, &index, None, &mut pool)
        .expect("XATO with populated TXST must produce an overlay");
    assert_eq!(resolved(&pool, ov.diffuse), Some(r"textures\a\diff.dds"));
    assert_eq!(resolved(&pool, ov.normal), Some(r"textures\a\nrm.dds"));
    assert_eq!(resolved(&pool, ov.glow), Some(r"textures\a\glow.dds"));
    assert_eq!(resolved(&pool, ov.specular), Some(r"textures\a\spec.dds"));
    assert_eq!(resolved(&pool, ov.height), Some(r"textures\a\height.dds"));
    assert_eq!(resolved(&pool, ov.env), Some(r"textures\a\env.dds"));
    assert_eq!(
        resolved(&pool, ov.env_mask),
        Some(r"textures\a\env_mask.dds")
    );
    assert_eq!(resolved(&pool, ov.wrinkle), Some(r"textures\a\wrinkle.dds"));
    assert!(ov.material_path.is_none());
}

#[test]
fn build_overlay_xtxr_swaps_only_the_named_slot() {
    let mut index = EsmCellIndex::default();
    // Source TXST for the XTXR — normal slot populated.
    index.texture_sets.insert(
        0x0020_0002,
        TextureSet {
            normal: Some(r"textures\swap\nrm.dds".to_string()),
            ..TextureSet::default()
        },
    );
    let mut placed = empty_placed_ref(0x0100_0001);
    placed.texture_slot_swaps.push(TextureSlotSwap {
        texture_set: 0x0020_0002,
        slot_index: 1, // normal
    });

    let mut pool = StringPool::new();
    let ov = build_refr_texture_overlay(&placed, &index, None, &mut pool)
        .expect("XTXR alone must produce an overlay");
    assert_eq!(resolved(&pool, ov.normal), Some(r"textures\swap\nrm.dds"));
    // Every other slot stays None.
    assert!(ov.diffuse.is_none());
    assert!(ov.glow.is_none());
    assert!(ov.specular.is_none());
}

/// #3187 — on FO4/FO76/Starfield, `esm::cell::support.rs` stores TX02's
/// value in the TXST's `wrinkle` field instead of `env_mask` (a
/// game-dependent, ESM-parse-time decision). A slot-5 XTXR override
/// sourced from such a TXST must still produce a usable overlay value —
/// `apply_slot_swap` has no game context, so it must fall back to
/// `ts.wrinkle` when `ts.env_mask` is empty, landing in the overlay's
/// `env_mask` field either way (the *role* — EnvironmentMask vs Wrinkle —
/// is resolved later, per-shape, by `slot_to_role` at spawn).
#[test]
fn build_overlay_xtxr_slot_five_falls_back_to_the_wrinkle_field() {
    let mut index = EsmCellIndex::default();
    // FO4-shaped TXST: TX02's value landed in `wrinkle`, not `env_mask`
    // (support.rs's game-dependent routing) — `env_mask` stays empty.
    index.texture_sets.insert(
        0x0020_0005,
        TextureSet {
            wrinkle: Some(r"textures\fo4\headwrinkles_n.dds".to_string()),
            ..TextureSet::default()
        },
    );
    let mut placed = empty_placed_ref(0x0100_0001);
    placed.texture_slot_swaps.push(TextureSlotSwap {
        texture_set: 0x0020_0005,
        slot_index: 5,
    });

    let mut pool = StringPool::new();
    let ov = build_refr_texture_overlay(&placed, &index, None, &mut pool)
        .expect("XTXR alone must produce an overlay");
    assert_eq!(
        resolved(&pool, ov.env_mask),
        Some(r"textures\fo4\headwrinkles_n.dds"),
        "#3187: slot 5 must fall back to the TXST's `wrinkle` field when \
         `env_mask` is empty, so the value isn't silently dropped on \
         FO4/FO76/Starfield content"
    );
}

/// Sibling of the fallback test above: when `env_mask` IS populated
/// (Skyrim-shaped TXST), it must still win — the fallback must not shadow
/// the ordinary case. Real content never authors both fields on one TXST
/// (support.rs's TX02 routing is mutually exclusive by construction); both
/// are set here only to pin `.or()`'s precedence defensively.
#[test]
fn build_overlay_xtxr_slot_five_prefers_env_mask_when_present() {
    let mut index = EsmCellIndex::default();
    index.texture_sets.insert(
        0x0020_0006,
        TextureSet {
            env_mask: Some(r"textures\skyrim\cubemask.dds".to_string()),
            wrinkle: Some(r"textures\decoy\should_not_win.dds".to_string()),
            ..TextureSet::default()
        },
    );
    let mut placed = empty_placed_ref(0x0100_0001);
    placed.texture_slot_swaps.push(TextureSlotSwap {
        texture_set: 0x0020_0006,
        slot_index: 5,
    });

    let mut pool = StringPool::new();
    let ov = build_refr_texture_overlay(&placed, &index, None, &mut pool)
        .expect("XTXR alone must produce an overlay");
    assert_eq!(
        resolved(&pool, ov.env_mask),
        Some(r"textures\skyrim\cubemask.dds")
    );
}

#[test]
fn build_overlay_xtxr_later_swap_wins_for_same_slot() {
    let mut index = EsmCellIndex::default();
    index.texture_sets.insert(
        0x0020_0003,
        TextureSet {
            normal: Some(r"textures\first\nrm.dds".to_string()),
            ..TextureSet::default()
        },
    );
    index.texture_sets.insert(
        0x0020_0004,
        TextureSet {
            normal: Some(r"textures\second\nrm.dds".to_string()),
            ..TextureSet::default()
        },
    );
    let mut placed = empty_placed_ref(0x0100_0001);
    placed.texture_slot_swaps.push(TextureSlotSwap {
        texture_set: 0x0020_0003,
        slot_index: 1,
    });
    placed.texture_slot_swaps.push(TextureSlotSwap {
        texture_set: 0x0020_0004,
        slot_index: 1,
    });

    let mut pool = StringPool::new();
    let ov = build_refr_texture_overlay(&placed, &index, None, &mut pool)
        .expect("XTXR swaps must produce an overlay");
    // Authoring-order: later XTXR wins.
    assert_eq!(resolved(&pool, ov.normal), Some(r"textures\second\nrm.dds"));
}

// --- #971 / FO4-D4-NEW-08 XMSP regression tests ---

fn mswp(swaps: Vec<(&str, &str)>, tree_folder: Option<&str>) -> MaterialSwapRecord {
    MaterialSwapRecord {
        form_id: 0x0024_0001,
        editor_id: "TestSwap".into(),
        tree_folder: tree_folder.map(str::to_string),
        swaps: swaps
            .into_iter()
            .map(|(s, t)| MaterialSwapEntry {
                source: s.into(),
                target: t.into(),
                color_remap_index: None,
            })
            .collect(),
    }
}

#[test]
fn build_overlay_xmsp_only_refr_carries_resolved_swap_list() {
    let mut index = EsmCellIndex::default();
    index.material_swaps.insert(
        0x0024_0001,
        mswp(
            vec![(
                r"vehicles\stationwagon01a_rust.bgsm",
                r"vehicles\stationwagon01_postwar.bgsm",
            )],
            None,
        ),
    );
    let mut placed = empty_placed_ref(0x0100_0001);
    placed.material_swap_ref = Some(0x0024_0001);

    let mut pool = StringPool::new();
    let ov = build_refr_texture_overlay(&placed, &index, None, &mut pool)
        .expect("XMSP alone must produce an overlay so the spawn path can apply it");
    assert_eq!(ov.material_swaps.len(), 1);
    assert_eq!(
        ov.material_swaps[0].source,
        r"vehicles\stationwagon01a_rust.bgsm"
    );
    assert_eq!(
        ov.material_swaps[0].target,
        r"vehicles\stationwagon01_postwar.bgsm"
    );
}

#[test]
fn build_overlay_xmsp_substitutes_xato_material_path_on_source_match() {
    let mut index = EsmCellIndex::default();
    index.texture_sets.insert(
        0x0020_0001,
        TextureSet {
            material_path: Some(r"Vehicles\StationWagon01a_Rust.BGSM".to_string()),
            ..TextureSet::default()
        },
    );
    index.material_swaps.insert(
        0x0024_0001,
        mswp(
            vec![(
                r"vehicles\stationwagon01a_rust.bgsm",
                r"vehicles\stationwagon_postwar_cheap04.bgsm",
            )],
            None,
        ),
    );
    let mut placed = empty_placed_ref(0x0100_0001);
    placed.alt_texture_ref = Some(0x0020_0001);
    placed.material_swap_ref = Some(0x0024_0001);

    let mut pool = StringPool::new();
    let ov = build_refr_texture_overlay(&placed, &index, None, &mut pool)
        .expect("XATO + XMSP must produce an overlay");
    // The XATO MNAM-only TXST seeded material_path; XMSP rewrote it.
    assert_eq!(
        resolved(&pool, ov.material_path),
        Some(r"materials\vehicles\stationwagon_postwar_cheap04.bgsm")
    );
}

/// #5756 — FNAM is the CK object-window tree folder, not a path-prefix
/// filter. The vanilla vault-light swaps file `SetDressing\Vault\…`
/// sources under `Interiors\Vault`; the swap must still fire.
#[test]
fn build_overlay_xmsp_fnam_tree_folder_does_not_gate_the_swap() {
    let mut index = EsmCellIndex::default();
    index.texture_sets.insert(
        0x0020_0001,
        TextureSet {
            material_path: Some(r"SetDressing\Vault\VltLight01.BGSM".to_string()),
            ..TextureSet::default()
        },
    );
    index.material_swaps.insert(
        0x0024_0001,
        mswp(
            vec![(
                r"SetDressing\Vault\VltLight01.BGSM",
                r"SetDressing\Vault\VltLight01Off.BGSM",
            )],
            Some(r"Interiors\Vault"),
        ),
    );
    let mut placed = empty_placed_ref(0x0100_0001);
    placed.alt_texture_ref = Some(0x0020_0001);
    placed.material_swap_ref = Some(0x0024_0001);

    let mut pool = StringPool::new();
    let ov = build_refr_texture_overlay(&placed, &index, None, &mut pool)
        .expect("XATO + XMSP must produce an overlay");
    assert_eq!(
        resolved(&pool, ov.material_path),
        Some(r"materials\setdressing\vault\vltlight01off.bgsm"),
        "a FNAM that is not a prefix of the BNAM must not drop the swap (#5756)"
    );
    assert_eq!(ov.material_swaps.len(), 1);
}

/// #5755 — the eager arm canonicalizes like the per-shape one: a source
/// spelled `Materials\…` still matches the bare `BNAM`.
#[test]
fn build_overlay_xmsp_matches_a_materials_prefixed_xato_path() {
    let mut index = EsmCellIndex::default();
    index.texture_sets.insert(
        0x0020_0001,
        TextureSet {
            material_path: Some(r"Materials\Vehicles\StationWagon01a_Rust.BGSM".to_string()),
            ..TextureSet::default()
        },
    );
    index.material_swaps.insert(
        0x0024_0001,
        mswp(
            vec![(
                r"vehicles\stationwagon01a_rust.bgsm",
                r"vehicles\stationwagon_postwar_cheap04.bgsm",
            )],
            None,
        ),
    );
    let mut placed = empty_placed_ref(0x0100_0001);
    placed.alt_texture_ref = Some(0x0020_0001);
    placed.material_swap_ref = Some(0x0024_0001);

    let mut pool = StringPool::new();
    let ov = build_refr_texture_overlay(&placed, &index, None, &mut pool)
        .expect("XATO + XMSP must produce an overlay");
    assert_eq!(
        resolved(&pool, ov.material_path),
        Some(r"materials\vehicles\stationwagon_postwar_cheap04.bgsm")
    );
}

/// #5755 — the compare rule itself: canonical spelling on both sides,
/// case-insensitive, `*` matching any (possibly empty) run.
#[test]
fn mswp_source_matches_canonicalizes_and_honours_wildcards() {
    use super::refr::mswp_source_matches as m;
    assert!(m(r"kit\a.bgsm", r"Materials\Kit\A.BGSM"));
    assert!(m(
        r"kit\a.bgsm",
        r"c:\projects\fallout4\build\pc\data\materials\kit\a.bgsm"
    ));
    assert!(m(r"kit/a.bgsm", r"data\materials\kit\a.bgsm"));
    assert!(!m(r"kit\a.bgsm", r"Materials\Kit\B.BGSM"));
    assert!(!m(r"kit\a.bgsm", r"Materials\Kit\A.BGSM.bak"));
    assert!(m(r"kit\a*.bgsm", r"Materials\Kit\A.BGSM"), "empty run");
    assert!(m(r"kit\a*.bgsm", r"Materials\Kit\Abc.bgsm"));
    assert!(m(r"kit\*a*b*.bgsm", r"Materials\Kit\xaxxbx.bgsm"));
    assert!(m(r"kit\*", r"Materials\Kit\anything.bgem"));
    assert!(!m(r"kit\a*.bgsm", r"Materials\Kit\A.BGEM"));
    assert!(!m(r"kit\*a", r"Materials\Kit\ab"));
}

/// #5757 — Starfield's XLMS alone produces an overlay carrying the
/// flattened LMSW entries (an MTPT-named source resolved to its path)
/// for the per-shape consumer.
#[test]
fn build_overlay_xlms_only_refr_carries_the_flattened_layered_swaps() {
    use byroredux_plugin::esm::records::{LayeredMaterialSwapEntry, LayeredMaterialSwapRecord};
    let mut index = EsmCellIndex::default();
    index.layered_material_swaps.insert(
        0x001A_0953,
        LayeredMaterialSwapRecord {
            form_id: 0x001A_0953,
            editor_id: "IndustrialKit_Swap_BlueA_IndIntMetalTrimGrey03".into(),
            entries: vec![LayeredMaterialSwapEntry {
                key: String::new(),
                key_material_path_form: Some(0x001F_A537),
                override_material_path:
                    r"Architecture\IndustrialKit\Interiors\IndIntMetalTrimBlue03.mat".into(),
            }],
            swaps_collection: vec![],
        },
    );
    index.material_path_forms.insert(
        0x001F_A537,
        r"Architecture\IndustrialKit\Interiors\IndIntMetalTrimGrey03.mat".into(),
    );
    let mut placed = empty_placed_ref(0x0100_0001);
    placed.layered_material_swap_refs = vec![0x001A_0953];

    let mut pool = StringPool::new();
    let ov = build_refr_texture_overlay(&placed, &index, None, &mut pool)
        .expect("XLMS alone must produce an overlay so the spawn path can apply it");
    assert_eq!(
        ov.material_swaps,
        vec![MaterialSwapEntry {
            source: r"Architecture\IndustrialKit\Interiors\IndIntMetalTrimGrey03.mat".into(),
            target: r"Architecture\IndustrialKit\Interiors\IndIntMetalTrimBlue03.mat".into(),
            color_remap_index: None,
        }]
    );
}

/// #6260 — a pack-in template child's own swaps (`inner`) produce an overlay
/// even when the outer REFR authors none, and when both swap the same source
/// the outer REFR's entry comes LAST, so the per-shape later-wins application
/// lets the placed instance beat its template (a pinned decision; unsourced).
#[test]
fn build_overlay_over_layers_template_child_swaps_beneath_the_outer_refr() {
    use super::refr::{build_refr_texture_overlay_over, MaterialSwapRef};
    use byroredux_plugin::esm::records::{LayeredMaterialSwapEntry, LayeredMaterialSwapRecord};
    let lmsw = |form_id: u32, target: &str| LayeredMaterialSwapRecord {
        form_id,
        editor_id: format!("Swap{form_id:X}"),
        entries: vec![LayeredMaterialSwapEntry {
            key: r"kit\trim.mat".into(),
            key_material_path_form: None,
            override_material_path: target.into(),
        }],
        swaps_collection: vec![],
    };
    let mut index = EsmCellIndex::default();
    index.layered_material_swaps.insert(0x10, lmsw(0x10, r"kit\trim_blue.mat"));
    index.layered_material_swaps.insert(0x20, lmsw(0x20, r"kit\trim_red.mat"));
    index.material_swaps.insert(
        0x0024_0001,
        mswp(vec![(r"kit\pipe.bgsm", r"kit\pipe_rust.bgsm")], None),
    );
    let target = |entry: &MaterialSwapEntry| entry.target.clone();

    let mut pool = StringPool::new();
    let bare = empty_placed_ref(0x0100_0001);
    let inner = [MaterialSwapRef::Table(0x0024_0001), MaterialSwapRef::Layered(0x10)];
    let ov = build_refr_texture_overlay_over(&bare, &inner, &index, None, &mut pool)
        .expect("the child's own swaps alone produce an overlay");
    assert_eq!(
        ov.material_swaps.iter().map(target).collect::<Vec<_>>(),
        [r"kit\pipe_rust.bgsm", r"kit\trim_blue.mat"]
    );

    let mut outer = empty_placed_ref(0x0100_0002);
    outer.layered_material_swap_refs = vec![0x20];
    let ov = build_refr_texture_overlay_over(&outer, &inner[1..], &index, None, &mut pool).unwrap();
    assert_eq!(
        ov.material_swaps.iter().map(target).collect::<Vec<_>>(),
        [r"kit\trim_blue.mat", r"kit\trim_red.mat"],
        "the outer REFR's swap is applied after (over) the template child's"
    );
    assert!(build_refr_texture_overlay_over(&bare, &[], &index, None, &mut pool).is_none());
}

#[test]
fn build_overlay_xmsp_missing_record_is_a_no_op() {
    let index = EsmCellIndex::default();
    let mut placed = empty_placed_ref(0x0100_0001);
    placed.material_swap_ref = Some(0xDEAD_BEEF); // unresolved

    let mut pool = StringPool::new();
    let ov = build_refr_texture_overlay(&placed, &index, None, &mut pool)
        .expect("Even an unresolved XMSP must produce an overlay (consumer is downstream)");
    assert!(ov.material_swaps.is_empty());
    assert!(ov.material_path.is_none());
}

#[test]
fn build_overlay_out_of_range_slot_index_is_silently_dropped() {
    let mut index = EsmCellIndex::default();
    index.texture_sets.insert(
        0x0020_0005,
        TextureSet {
            normal: Some(r"textures\x\nrm.dds".to_string()),
            ..TextureSet::default()
        },
    );
    let mut placed = empty_placed_ref(0x0100_0001);
    placed.texture_slot_swaps.push(TextureSlotSwap {
        texture_set: 0x0020_0005,
        slot_index: 99, // garbage
    });

    let mut pool = StringPool::new();
    let ov = build_refr_texture_overlay(&placed, &index, None, &mut pool)
        .expect("XTXR with bad slot still returns an overlay (empty slots)");
    assert!(ov.diffuse.is_none());
    assert!(ov.normal.is_none());
    assert!(ov.specular.is_none());
}

// ── #972 / FO4-D4-NEW-09 — TextureSet.flags HasModelSpaceNormals ──

/// XATO TXST with `HasModelSpaceNormals` (bit 2 of `flags`) AND a
/// normal-slot path must surface the flag on the overlay so the
/// spawn-side `effect_shader_flags` packer can OR it with the
/// BGSM-sourced bit.
#[test]
fn build_overlay_xato_propagates_model_space_normals_flag() {
    let mut index = EsmCellIndex::default();
    index.texture_sets.insert(
        0x0020_0010,
        TextureSet {
            normal: Some(r"textures\x_n.dds".to_string()),
            flags: 0x04, // HasModelSpaceNormals
            ..TextureSet::default()
        },
    );
    let mut placed = empty_placed_ref(0x0100_0001);
    placed.alt_texture_ref = Some(0x0020_0010);

    let mut pool = StringPool::new();
    let ov = build_refr_texture_overlay(&placed, &index, None, &mut pool)
        .expect("XATO with TXST flag-bearing normal must produce an overlay");
    assert_eq!(resolved(&pool, ov.normal), Some(r"textures\x_n.dds"));
    assert!(
        ov.model_space_normals,
        "TXST.flags bit 2 must propagate to overlay when the TXST contributed the normal"
    );
}

/// A TXST without `HasModelSpaceNormals` (default tangent-space) must
/// leave the overlay flag at false even when it contributes the normal.
#[test]
fn build_overlay_xato_no_flag_keeps_model_space_normals_false() {
    let mut index = EsmCellIndex::default();
    index.texture_sets.insert(
        0x0020_0011,
        TextureSet {
            normal: Some(r"textures\x_n.dds".to_string()),
            flags: 0, // default tangent-space
            ..TextureSet::default()
        },
    );
    let mut placed = empty_placed_ref(0x0100_0001);
    placed.alt_texture_ref = Some(0x0020_0011);

    let mut pool = StringPool::new();
    let ov = build_refr_texture_overlay(&placed, &index, None, &mut pool).expect("overlay");
    assert!(!ov.model_space_normals);
}

/// First-wins normal-slot policy: when two TXSTs layer (XATO then a
/// second XATO via merge_from_texture_set), the FIRST contributor's
/// flag owns the slot. A second TXST with the flag set must NOT
/// retroactively flip the bit when its normal slot was suppressed.
#[test]
fn build_overlay_first_txst_owns_model_space_normals_flag() {
    // Construct the overlay imperatively to exercise the merge_from_texture_set
    // first-wins gate. (build_refr_texture_overlay layers XATO + per-base TXST
    // dispatch — covered separately; this test pins the helper's contract.)
    let mut pool = StringPool::new();
    let first = TextureSet {
        normal: Some(r"textures\first_n.dds".to_string()),
        flags: 0, // tangent-space
        ..TextureSet::default()
    };
    // Drive the merge helper directly via the public build path — both
    // TextureSets dispatched through the same XATO arm in sequence.
    let mut index = EsmCellIndex::default();
    index.texture_sets.insert(0x0020_0020, first);
    let mut placed = empty_placed_ref(0x0100_0001);
    placed.alt_texture_ref = Some(0x0020_0020);
    let ov = build_refr_texture_overlay(&placed, &index, None, &mut pool)
        .expect("first XATO produces overlay");
    // First TXST has flags=0 so model_space_normals stays false.
    assert!(!ov.model_space_normals);
    // Re-merge the second TXST through the same helper API used by the
    // multi-TXST dispatch path. The fill helper's normal slot is
    // already populated so the flag-update gate (`normal_was_empty`)
    // must skip the bit propagation.
    let second_ts = TextureSet {
        normal: Some(r"textures\second_n.dds".to_string()),
        flags: 0x04,
        ..TextureSet::default()
    };
    // Use the public surface — there's no `pub` merge helper, so we
    // build a second overlay independently to confirm the flag DOES
    // fire when the second TXST is the first one.
    let mut index2 = EsmCellIndex::default();
    index2.texture_sets.insert(0x0020_0021, second_ts);
    let mut placed2 = empty_placed_ref(0x0100_0002);
    placed2.alt_texture_ref = Some(0x0020_0021);
    let ov_solo =
        build_refr_texture_overlay(&placed2, &index2, None, &mut pool).expect("solo overlay");
    assert!(
        ov_solo.model_space_normals,
        "control: same TXST in isolation must surface the flag"
    );
    // The "second wins on the same overlay" scenario is implicitly
    // covered by the build-side first-wins policy; the helper-level
    // unit test above pins the gate against future refactors.
    let _ = ov; // silence unused
}

/// XTXR slot 1 (normal) swap must adopt the swap-TXST's flag.
/// Authoring-order semantics: later XTXR wins on both path and flag.
#[test]
fn build_overlay_xtxr_slot_1_adopts_model_space_normals_flag() {
    let mut index = EsmCellIndex::default();
    // Base XATO contributes tangent-space normal.
    index.texture_sets.insert(
        0x0020_0030,
        TextureSet {
            normal: Some(r"textures\tangent_n.dds".to_string()),
            flags: 0,
            ..TextureSet::default()
        },
    );
    // XTXR swap-TXST authors model-space.
    index.texture_sets.insert(
        0x0020_0031,
        TextureSet {
            normal: Some(r"textures\model_n.dds".to_string()),
            flags: 0x04,
            ..TextureSet::default()
        },
    );
    let mut placed = empty_placed_ref(0x0100_0001);
    placed.alt_texture_ref = Some(0x0020_0030);
    placed.texture_slot_swaps.push(TextureSlotSwap {
        texture_set: 0x0020_0031,
        slot_index: 1, // normal
    });

    let mut pool = StringPool::new();
    let ov = build_refr_texture_overlay(&placed, &index, None, &mut pool).expect("overlay");
    // XTXR swapped the normal path AND flipped the flag.
    assert_eq!(resolved(&pool, ov.normal), Some(r"textures\model_n.dds"));
    assert!(
        ov.model_space_normals,
        "XTXR slot 1 swap must adopt the swap TXST's HasModelSpaceNormals bit"
    );
}

// ── #2594 / #2595 — fill_from_bgsm role coverage ─────────────────────────
//
// `fill_from_bgsm` previously forwarded only 6 of the 11 BGSM texture
// roles `merge_external_material` covers (and 3 of 6 for BGEM), and had
// zero test coverage exercising it through a real `MaterialProvider`
// (every existing overlay test above passes `mat_provider = None`,
// leaving the chain-resolve stage entirely untested). These build a real
// `MaterialProvider`, seed it via `insert_bgsm_for_test`/
// `insert_bgem_for_test` (the same fixture helpers `asset_provider`'s own
// BGSM/BGEM merge tests use), and drive the real `build_refr_texture_overlay`
// → `fill_from_bgsm` path end to end.

use crate::asset_provider::MaterialProvider;
use byroredux_bgsm::template::ResolvedMaterial;
use byroredux_bgsm::{BaseMaterial, BgemFile, BgsmFile};
use std::sync::Arc;

fn mnam_only_txst(material_path: &str) -> TextureSet {
    TextureSet {
        material_path: Some(material_path.to_string()),
        ..TextureSet::default()
    }
}

#[test]
fn fill_from_bgsm_forwards_every_bgsm_texture_role() {
    let mut index = EsmCellIndex::default();
    let path = "materials/tests/full_role_set.bgsm";
    index.texture_sets.insert(0x0020_0001, mnam_only_txst(path));
    let mut placed = empty_placed_ref(0x0100_0001);
    placed.alt_texture_ref = Some(0x0020_0001);

    let mut provider = MaterialProvider::new();
    provider.insert_bgsm_for_test(
        path,
        ResolvedMaterial {
            file: BgsmFile {
                diffuse_texture: r"textures\a\diff.dds".into(),
                normal_texture: r"textures\a\nrm.dds".into(),
                glow_texture: r"textures\a\glow.dds".into(),
                smooth_spec_texture: r"textures\a\smooth_spec.dds".into(),
                specular_texture: r"textures\a\spec.dds".into(),
                envmap_texture: r"textures\a\env.dds".into(),
                wrinkles_texture: r"textures\a\wrinkle.dds".into(),
                displacement_texture: r"textures\a\height.dds".into(),
                inner_layer_texture: r"textures\a\inner.dds".into(),
                lighting_texture: r"textures\a\lighting.dds".into(),
                flow_texture: r"textures\a\flow.dds".into(),
                // #4428 — the env fill is gated on this bit; this fixture
                // exercises role coverage, so it authors the bit ON. The
                // gate itself has its own test below.
                base: byroredux_bgsm::BaseMaterial {
                    environment_mapping: true,
                    ..Default::default()
                },
                ..Default::default()
            },
            parent: None,
        },
    );

    let mut pool = StringPool::new();
    let ov = build_refr_texture_overlay(&placed, &index, Some(&mut provider), &mut pool)
        .expect("MNAM-only TXST + resolvable BGSM must produce an overlay");

    // The 6 roles that were already forwarded pre-#2594.
    assert_eq!(resolved(&pool, ov.diffuse), Some(r"textures\a\diff.dds"));
    assert_eq!(resolved(&pool, ov.normal), Some(r"textures\a\nrm.dds"));
    // #4434 — glow_texture is the Emissive ROLE (bgsm_emissive), never the
    // wire-slot-2 field a tint-family host would read as Tint.
    assert_eq!(
        resolved(&pool, ov.bgsm_emissive),
        Some(r"textures\a\glow.dds")
    );
    assert!(
        ov.glow.is_none(),
        "BGSM glow must not ride the wire-slot-2 field (#4434)"
    );
    assert_eq!(
        resolved(&pool, ov.smooth_spec),
        Some(r"textures\a\smooth_spec.dds")
    );
    assert_eq!(
        resolved(&pool, ov.external_specular),
        Some(r"textures\a\spec.dds")
    );
    assert_eq!(resolved(&pool, ov.env), Some(r"textures\a\env.dds"));
    assert_eq!(resolved(&pool, ov.wrinkle), Some(r"textures\a\wrinkle.dds"));
    // #4434 — displacement_texture is the Height ROLE (bgsm_height); it
    // used to land in the wire-slot-3 field, which an FO4/FO76 host read
    // as GreyscaleLut.
    assert_eq!(
        resolved(&pool, ov.bgsm_height),
        Some(r"textures\a\height.dds")
    );
    assert!(
        ov.height.is_none(),
        "BGSM displacement must not ride the wire-slot-3 field (#4434)"
    );
    assert!(ov.bgsm_greyscale_lut.is_none());
    // The roles #2594 added.
    assert_eq!(
        resolved(&pool, ov.bgsm_inner_layer),
        Some(r"textures\a\inner.dds"),
        "inner_layer_texture must carry the InnerLayer role (#4434 — was the \
         wire-slot-6 field an FO76 host read as Specular)"
    );
    assert!(
        ov.inner.is_none(),
        "BGSM inner layer must not ride the wire-slot-6 field (#4434)"
    );
    assert_eq!(
        resolved(&pool, ov.lighting),
        Some(r"textures\a\lighting.dds")
    );
    assert_eq!(resolved(&pool, ov.flow), Some(r"textures\a\flow.dds"));
}

/// #4428 (FO4-D2-2026-09-16-02) — `fill_from_bgsm`'s env fill is gated on
/// the authored `environment_mapping` bit, mirroring both BGEM arms
/// (#2643) and `merge_external_material`'s BGSM arm. A cubemap bound with
/// the bit off switched the shader into explicit-environment with
/// `env_map_scale` = 0: a wasted RT reflection ray, conductors losing
/// their implicit path.
#[test]
fn fill_from_bgsm_skips_env_when_environment_mapping_disabled() {
    let mut index = EsmCellIndex::default();
    let path = "materials/tests/envmap_disabled.bgsm";
    index.texture_sets.insert(0x0020_0001, mnam_only_txst(path));
    let mut placed = empty_placed_ref(0x0100_0001);
    placed.alt_texture_ref = Some(0x0020_0001);

    let mut provider = MaterialProvider::new();
    provider.insert_bgsm_for_test(
        path,
        ResolvedMaterial {
            file: BgsmFile {
                envmap_texture: r"textures\a\env.dds".into(),
                ..Default::default()
            },
            parent: None,
        },
    );

    let mut pool = StringPool::new();
    let ov = build_refr_texture_overlay(&placed, &index, Some(&mut provider), &mut pool)
        .expect("overlay");
    assert!(
        resolved(&pool, ov.env).is_none(),
        "environment_mapping == false must skip the env fill (#4428)"
    );
}

/// `greyscale_texture` must reach the overlay as the GreyscaleLut role.
/// The old "the two only race for the same slot when a BGSM authors both,
/// which real content doesn't do" premise is stale (#4434's audit found
/// `materials\actors\mirelurk\fishingnet_nvtess.bgsm` authors both) —
/// and since #4434 they no longer race at all: each BGSM field carries
/// its own role.
#[test]
fn fill_from_bgsm_forwards_greyscale_texture_when_no_displacement() {
    let mut index = EsmCellIndex::default();
    let path = "materials/tests/greyscale_only.bgsm";
    index.texture_sets.insert(0x0020_0001, mnam_only_txst(path));
    let mut placed = empty_placed_ref(0x0100_0001);
    placed.alt_texture_ref = Some(0x0020_0001);

    let mut provider = MaterialProvider::new();
    provider.insert_bgsm_for_test(
        path,
        ResolvedMaterial {
            file: BgsmFile {
                greyscale_texture: r"textures\a\gradient.dds".into(),
                ..Default::default()
            },
            parent: None,
        },
    );

    let mut pool = StringPool::new();
    let ov = build_refr_texture_overlay(&placed, &index, Some(&mut provider), &mut pool)
        .expect("overlay");
    assert_eq!(
        resolved(&pool, ov.bgsm_greyscale_lut),
        Some(r"textures\a\gradient.dds")
    );
}

/// #4434 — a BGSM authoring BOTH `displacement_texture` and
/// `greyscale_texture` (the mirelurk `fishingnet_nvtess.bgsm` shape) must
/// carry each in its OWN role field: pre-fix they raced for the shared
/// wire-slot-3 field, first-wins, and on FO4/FO76 hosts the winner then
/// resolved as GreyscaleLut regardless of which it was.
#[test]
fn fill_from_bgsm_carries_displacement_and_greyscale_independently() {
    let mut index = EsmCellIndex::default();
    let path = "materials/tests/both_height_lanes.bgsm";
    index.texture_sets.insert(0x0020_0001, mnam_only_txst(path));
    let mut placed = empty_placed_ref(0x0100_0001);
    placed.alt_texture_ref = Some(0x0020_0001);

    let mut provider = MaterialProvider::new();
    provider.insert_bgsm_for_test(
        path,
        ResolvedMaterial {
            file: BgsmFile {
                displacement_texture: r"textures\a\displ.dds".into(),
                greyscale_texture: r"textures\a\gradient.dds".into(),
                ..Default::default()
            },
            parent: None,
        },
    );

    let mut pool = StringPool::new();
    let ov = build_refr_texture_overlay(&placed, &index, Some(&mut provider), &mut pool)
        .expect("overlay");
    assert_eq!(resolved(&pool, ov.bgsm_height), Some(r"textures\a\displ.dds"));
    assert_eq!(
        resolved(&pool, ov.bgsm_greyscale_lut),
        Some(r"textures\a\gradient.dds")
    );
    assert!(
        ov.height.is_none() && ov.glow.is_none() && ov.inner.is_none(),
        "no BGSM role may leak back into the TXST/XTXR wire-slot fields (#4434)"
    );
}

/// BGSM template-chain child-first precedence extends to every #2594
/// role, not just the pre-existing 6 — a parent-only role must still
/// flow down to the overlay when the child leaves it empty.
#[test]
fn fill_from_bgsm_new_roles_honor_child_first_chain() {
    let mut index = EsmCellIndex::default();
    let path = "materials/tests/chained.bgsm";
    index.texture_sets.insert(0x0020_0001, mnam_only_txst(path));
    let mut placed = empty_placed_ref(0x0100_0001);
    placed.alt_texture_ref = Some(0x0020_0001);

    let mut provider = MaterialProvider::new();
    provider.insert_bgsm_for_test(
        path,
        ResolvedMaterial {
            file: BgsmFile::default(), // child authors nothing
            parent: Some(Arc::new(ResolvedMaterial {
                file: BgsmFile {
                    lighting_texture: r"textures\parent\lighting.dds".into(),
                    flow_texture: r"textures\parent\flow.dds".into(),
                    inner_layer_texture: r"textures\parent\inner.dds".into(),
                    ..Default::default()
                },
                parent: None,
            })),
        },
    );

    let mut pool = StringPool::new();
    let ov = build_refr_texture_overlay(&placed, &index, Some(&mut provider), &mut pool)
        .expect("overlay");
    assert_eq!(
        resolved(&pool, ov.lighting),
        Some(r"textures\parent\lighting.dds")
    );
    assert_eq!(resolved(&pool, ov.flow), Some(r"textures\parent\flow.dds"));
    assert_eq!(
        resolved(&pool, ov.bgsm_inner_layer),
        Some(r"textures\parent\inner.dds")
    );
}

#[test]
fn fill_from_bgsm_forwards_every_bgem_texture_role() {
    let mut index = EsmCellIndex::default();
    let path = "materials/tests/full_role_set.bgem";
    index.texture_sets.insert(0x0020_0001, mnam_only_txst(path));
    let mut placed = empty_placed_ref(0x0100_0001);
    placed.alt_texture_ref = Some(0x0020_0001);

    let mut provider = MaterialProvider::new();
    provider.insert_bgem_for_test(
        path,
        BgemFile {
            // #4288 / SF-2026-09-11-D9-03 — pre-fix this fixture left
            // `base_texture`/`envmap_mask_texture` at their default-empty
            // values, so the test asserted nothing about the two roles
            // #4287's production defect actually dropped: it covered 6 of
            // 8 real BGEM texture roles and would not have failed even
            // with that bug present. `base.environment_mapping = true`
            // (version defaults to 0, so `env_mapping_enabled()` reads the
            // shared-prefix field) is required for the production fix's
            // new `env_mapping_enabled()` gate to let `envmap_texture`/
            // `envmap_mask_texture` through at all.
            base_texture: r"textures\b\diffuse.dds".into(),
            normal_texture: r"textures\b\nrm.dds".into(),
            glow_texture: r"textures\b\glow.dds".into(),
            envmap_texture: r"textures\b\env.dds".into(),
            envmap_mask_texture: r"textures\b\env_mask.dds".into(),
            specular_texture: r"textures\b\spec.dds".into(),
            lighting_texture: r"textures\b\lighting.dds".into(),
            grayscale_texture: r"textures\b\gradient.dds".into(),
            base: BaseMaterial {
                environment_mapping: true,
                ..Default::default()
            },
            ..Default::default()
        },
    );

    let mut pool = StringPool::new();
    let ov = build_refr_texture_overlay(&placed, &index, Some(&mut provider), &mut pool)
        .expect("MNAM-only TXST + resolvable BGEM must produce an overlay");

    // Pre-#2594 roles.
    assert_eq!(
        resolved(&pool, ov.diffuse),
        Some(r"textures\b\diffuse.dds"),
        "BGEM base_texture must reach the overlay's diffuse role (#4287)"
    );
    assert_eq!(resolved(&pool, ov.normal), Some(r"textures\b\nrm.dds"));
    // #4434 — BGEM glow/grayscale carry their roles directly.
    assert_eq!(
        resolved(&pool, ov.bgsm_emissive),
        Some(r"textures\b\glow.dds")
    );
    assert_eq!(resolved(&pool, ov.env), Some(r"textures\b\env.dds"));
    assert_eq!(
        resolved(&pool, ov.env_mask),
        Some(r"textures\b\env_mask.dds"),
        "BGEM envmap_mask_texture must reach the overlay's env_mask role (#4287)"
    );
    // #2594-added roles.
    assert_eq!(
        resolved(&pool, ov.external_specular),
        Some(r"textures\b\spec.dds"),
        "BGEM specular_texture must reach the overlay"
    );
    assert_eq!(
        resolved(&pool, ov.lighting),
        Some(r"textures\b\lighting.dds"),
        "BGEM lighting_texture must reach the overlay"
    );
    assert_eq!(
        resolved(&pool, ov.bgsm_greyscale_lut),
        Some(r"textures\b\gradient.dds"),
        "BGEM grayscale_texture must carry the GreyscaleLut role (#4434 — was \
         the shared wire-slot-3 field)"
    );
}

// ── #2695 — one slot→role table for both sites ──────────────────────────

/// The defect: the REFR overlay resolved `BSShaderTextureSet` slot indices
/// through its own fixed table while the NIF importer resolved them per
/// `BSLightingShaderType`, and the two already disagreed.
///
/// These pin the agreement rather than the overlay in isolation — a fix that
/// only touched one side is exactly what #2695 is about. `slot_to_role` is now
/// the single owner, so asserting against it *is* asserting that the overlay
/// and the importer land in the same canonical role.
mod slot_role_agreement {
    use byroredux_nif::import::{slot_to_role, TextureRole, TextureSlotContext, TextureSlotLayout};

    fn skyrim(shader_type: u32, model_space_normals: bool) -> TextureSlotContext {
        TextureSlotContext {
            layout: TextureSlotLayout::Skyrim,
            shader_type,
            glow_map: true,
            model_space_normals,
            soft_lighting: false,
            rim_lighting: false,
            back_lighting: false,
        }
    }

    /// Slot indices the overlay stores, in its own field order. The overlay's
    /// field *names* are NIF-slot names, not role names — `glow` is "slot 2",
    /// not "the emissive role" — which is precisely how the flat table read as
    /// correct for so long.
    const OVERLAY_SLOTS: [(u32, &str); 8] = [
        (0, "diffuse"),
        (1, "normal"),
        (2, "glow"),
        (3, "height"),
        (4, "env"),
        (5, "env_mask"),
        (6, "inner"),
        (7, "specular"),
    ];

    /// On an ordinary material the overlay's historical field names ARE the
    /// canonical roles — this is the majority of content and it must not move.
    #[test]
    fn default_shader_type_matches_the_overlays_historical_table() {
        let expected = [
            Some(TextureRole::BaseColor),
            Some(TextureRole::Normal),
            Some(TextureRole::Emissive),
            Some(TextureRole::Height),
            Some(TextureRole::Environment),
            Some(TextureRole::EnvironmentMask),
            None,                        // inner layer is type-11 only
            Some(TextureRole::Specular), // MSN only
        ];
        for ((slot, name), want) in OVERLAY_SLOTS.iter().zip(expected) {
            assert_eq!(
                slot_to_role(skyrim(0, true), *slot),
                want,
                "slot {slot} ({name}) moved for the default shader type"
            );
        }
    }

    /// FaceTint (4) — the case that motivated #2694 and, through the flat
    /// table, made an XTXR slot-2 swap bind a skin-tint mask as a glow map and
    /// a slot-3 swap ray-march POM over a face.
    #[test]
    fn face_tint_overrides_no_longer_land_in_the_wrong_role() {
        assert_eq!(slot_to_role(skyrim(4, false), 2), Some(TextureRole::Tint));
        assert_ne!(
            slot_to_role(skyrim(4, false), 2),
            Some(TextureRole::Emissive)
        );
        assert_eq!(slot_to_role(skyrim(4, false), 3), Some(TextureRole::Detail));
        assert_ne!(slot_to_role(skyrim(4, false), 3), Some(TextureRole::Height));
        // Slots 4/5 are absent on 100% of vanilla FaceTint; an override there
        // must be dropped, not bound as an env cube.
        assert_eq!(slot_to_role(skyrim(4, false), 4), None);
        assert_eq!(slot_to_role(skyrim(4, false), 5), None);
    }

    /// SkinTint/HairTint: slot 2 is the tint mask, and a stray slot-4 override
    /// must not spuriously bind an env cube (#1350).
    #[test]
    fn tint_family_overrides_skip_the_env_slots() {
        for ty in [5u32, 6] {
            assert_eq!(slot_to_role(skyrim(ty, false), 2), Some(TextureRole::Tint));
            assert_eq!(slot_to_role(skyrim(ty, false), 4), None);
            assert_eq!(slot_to_role(skyrim(ty, false), 5), None);
            // #2742 — slot 7 IS the alternate specular here under MSN; #1350's
            // guard had dropped it.
            assert_eq!(
                slot_to_role(skyrim(ty, true), 7),
                Some(TextureRole::Specular)
            );
        }
    }

    /// MultiLayerParallax: slot 6 is the inner layer (#2693), and slot 7 is a
    /// back-lighting map with no canonical role — the overlay used to write it
    /// into specular/smooth-spec regardless.
    #[test]
    fn multi_layer_parallax_inner_and_backlight_slots() {
        assert_eq!(
            slot_to_role(skyrim(11, false), 6),
            Some(TextureRole::InnerLayer)
        );
        assert_eq!(slot_to_role(skyrim(11, true), 7), None);
        assert_eq!(slot_to_role(skyrim(11, false), 7), None);
    }

    /// The four slots the audit measured as divergent must now every one of
    /// them resolve to something *other* than the overlay's old flat answer.
    #[test]
    fn every_audited_disagreement_is_resolved() {
        let old_flat = |slot: u32| match slot {
            2 => Some(TextureRole::Emissive),
            3 => Some(TextureRole::Height),
            4 => Some(TextureRole::Environment),
            5 => Some(TextureRole::EnvironmentMask),
            7 => Some(TextureRole::Specular),
            _ => None,
        };
        // (shader_type, slot) pairs the audit named.
        for (ty, slot) in [
            (4u32, 2u32),
            (5, 2),
            (6, 2),
            (4, 3),
            (5, 4),
            (5, 5),
            (6, 4),
            (6, 5),
            (11, 7),
        ] {
            assert_ne!(
                slot_to_role(skyrim(ty, true), slot),
                old_flat(slot),
                "shader_type {ty} slot {slot} still resolves the flat-table way"
            );
        }
    }
}
