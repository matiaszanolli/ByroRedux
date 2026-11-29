//! Tests for `nif_light_spawn_gate_tests` extracted from ../cell_loader.rs (refactor stage A).
//!
//! Same qualified path preserved (`nif_light_spawn_gate_tests::FOO`).

//! Regression coverage for #632 / FNV-D3-03 — the ESM-fallback
//! `LightSource` must attach when a NIF authored only zero-colour
//! placeholder lights. Pre-fix `spawn_placed_instances` gated on
//! `nif_lights.is_empty()`; placeholders survived the array but
//! got filtered out at spawn time, leaving the cell dark even
//! when both NIF intent and ESM authority agreed it should be
//! lit. Vulkan-free helpers `is_spawnable_nif_light` /
//! `count_spawnable_nif_lights` carry the predicate the gate
//! consults; testing them here pins the contract without a full
//! cell-load harness.
use super::*;
use byroredux_nif::import::{ImportedLight, EmitterKind};

fn light_with_color(rgb: [f32; 3]) -> ImportedLight {
    ImportedLight {
        translation: [0.0, 0.0, 0.0],
        direction: [0.0, 0.0, 0.0],
        color: rgb,
        radius: 100.0,
        kind: EmitterKind::Point,
        outer_angle: 0.0,
        affected_node_names: Vec::new(),
        name: None,
    }
}

/// Regression for #2530 / NIFAL-D3-NEW-01: `spawn_nif_lights` (widened
/// to `pub(crate)` so `scene::nif_loader::load_nif_bytes_with_skeleton`
/// — the loose-NIF / NPC-part load path — can call the exact same
/// construction the cell loader uses) must spawn a real `LightSource`
/// entity for a spawnable authored light. `spawn_nif_lights` takes no
/// `VulkanContext`, so this exercises the full parse-to-ECS contract
/// without standing up a GPU device — the one piece of #2530's fix that
/// `load_nif_bytes_with_skeleton` itself can't be unit-tested through
/// (mesh GPU upload requires a real Vulkan device).
#[test]
fn spawn_nif_lights_attaches_light_source_for_spawnable_light() {
    let mut world = World::new();
    let lights = vec![ImportedLight {
        translation: [10.0, 20.0, 30.0],
        direction: [0.0, 0.0, -1.0],
        color: [0.8, 0.2, 0.1],
        radius: 512.0,
        kind: EmitterKind::Point,
        outer_angle: 0.0,
        affected_node_names: Vec::new(),
        name: None,
    }];

    // No REFR / ESM context (the loose-loader case): identity ref
    // transform, no LightData to prefer a radius from.
    spawn_nif_lights(&mut world, &lights, Vec3::ZERO, Quat::IDENTITY, 1.0, None, 1.0);

    let q = world.query::<LightSource>().expect("LightSource query");
    let spawned: Vec<_> = q.iter().collect();
    assert_eq!(
        spawned.len(),
        1,
        "spawn_nif_lights must attach exactly one LightSource for the one spawnable light"
    );
    let (_, light_source) = spawned[0];
    assert_eq!(
        light_source.emitter.radiant_intensity.get(),
        [0.8, 0.2, 0.1]
    );
    assert_eq!(
        light_source.emitter.range.to_bethesda_units(),
        512.0,
        "authored radius (no ESM override) must survive"
    );
    // #4972 — a NiLight carries no LIGH DATA flags; none may be fabricated
    // into the diagnostic flag words the `light` console command prints.
    assert_eq!(light_source.flags, 0);
    assert_eq!(light_source.shadow_flags, 0);
    assert_eq!(
        light_source.emitter.visibility,
        byroredux_core::lighting::VisibilityMask::for_legacy_local_light()
    );
}

/// #3232 — NiLight direction is NIF-local just like its translation. A
/// placed reference's rotation must carry the cone/directional axis into
/// world space before the canonical emitter is constructed.
#[test]
fn spawn_nif_lights_rotates_direction_by_reference_rotation() {
    let mut world = World::new();
    let lights = vec![ImportedLight {
        translation: [0.0, 0.0, 0.0],
        direction: [1.0, 0.0, 0.0],
        color: [1.0, 1.0, 1.0],
        radius: 512.0,
        kind: EmitterKind::Directional,
        outer_angle: 0.0,
        affected_node_names: Vec::new(),
        name: None,
    }];
    let quarter_turn = Quat::from_rotation_y(std::f32::consts::FRAC_PI_2);

    spawn_nif_lights(&mut world, &lights, Vec3::ZERO, quarter_turn, 1.0, None, 1.0);

    let q = world.query::<LightSource>().expect("LightSource query");
    let (_, spawned) = q.iter().next().expect("spawned directional light");
    let actual = Vec3::from_array(spawned.emitter.direction);
    let expected = quarter_turn * Vec3::X;
    assert!(
        actual.abs_diff_eq(expected, 1.0e-6),
        "reference rotation must transform NIF-local direction: expected {expected:?}, got {actual:?}"
    );
}

/// Companion: a NIF authoring only zero-colour placeholder lights must
/// spawn NO `LightSource` entity through this path either — same
/// `is_spawnable_nif_light` gate the cell loader's own light spawn
/// already respects.
#[test]
fn spawn_nif_lights_skips_zero_color_placeholder() {
    let mut world = World::new();
    let lights = vec![light_with_color([0.0, 0.0, 0.0])];

    spawn_nif_lights(&mut world, &lights, Vec3::ZERO, Quat::IDENTITY, 1.0, None, 1.0);

    // `query::<T>()` returns `None` when no entity has EVER had `T` — the
    // expected outcome here, since nothing should spawn at all.
    let count = world
        .query::<LightSource>()
        .map(|q| q.iter().count())
        .unwrap_or(0);
    assert_eq!(
        count, 0,
        "a zero-colour placeholder light must not spawn a LightSource"
    );
}

/// Pure-zero RGB → not spawnable. The audit's exact case: an
/// authored-off `NiPointLight` placeholder.
#[test]
fn zero_color_light_is_not_spawnable() {
    let placeholder = light_with_color([0.0, 0.0, 0.0]);
    assert!(!is_spawnable_nif_light(&placeholder));
}

/// W2.9 census pin (light & shadow correctness campaign, 2026-09-18) —
/// the `NiAmbientLight` redesign decision, grounded by
/// `cargo run --release -p byroredux-nif --example ambient_light_census`:
///   Oblivion+SI 17/9,470 files · FNV 8/14,881 · Skyrim SE 0/18,862 ·
///   FO4 0/34,995 — every instance BLACK (luma < 1/255), none with
///   `affected_node_names`, none with a radius.
/// So Gamebryo's subtree-scoped ambient semantic has a zero live vanilla
/// population, uniformly authored-off. The colour-sum gate below is what
/// keeps them dropped; that must stay true, or every one of those 25
/// black placeholder nodes would spawn as a 4096-unit omnidirectional
/// point (`light_radius_or_default`'s attenuation-free fallback with
/// `EmitterKind::Ambient` packing to GPU type 0.0 = point) — a
/// population-wide phantom light source. Non-black ambient lights
/// (modded content only, zero vanilla instances) keep the documented
/// 4096-omni approximation until a real consumer exists; see
/// docs/engine/nifal.md's Lights leak-table entry.
#[test]
fn black_ambient_lights_stay_dropped_census_pinned() {
    let mut ambient = light_with_color([0.0, 0.0, 0.0]);
    ambient.kind = EmitterKind::Ambient;
    assert_eq!(ambient.kind, byroredux_core::ecs::EmitterKind::Ambient);
    assert!(
        !is_spawnable_nif_light(&ambient),
        "the census shows vanilla ambient lights are uniformly black; the \
         colour-sum gate must keep them unspawned or each becomes a phantom \
         4096-unit omni point"
    );
    // And the gate is colour-based, not kind-based: a non-black ambient
    // (modded content) still spawns — the documented approximation.
    let mut lit = ambient;
    lit.color = [0.2, 0.2, 0.2];
    assert!(is_spawnable_nif_light(&lit));
}

/// Just under the `1e-4` threshold — also not spawnable. Locks
/// the boundary so the threshold doesn't drift silently.
#[test]
fn near_zero_color_light_below_threshold_is_not_spawnable() {
    // Sum = 9e-5, below the 1e-4 cutoff.
    let almost = light_with_color([3e-5, 3e-5, 3e-5]);
    assert!(!is_spawnable_nif_light(&almost));
}

/// Any single non-trivial channel → spawnable.
#[test]
fn nonzero_color_light_is_spawnable() {
    let red = light_with_color([0.6, 0.0, 0.0]);
    let green = light_with_color([0.0, 0.4, 0.0]);
    let dim_blue = light_with_color([0.0, 0.0, 0.001]); // sum = 1e-3 > 1e-4
    assert!(is_spawnable_nif_light(&red));
    assert!(is_spawnable_nif_light(&green));
    assert!(is_spawnable_nif_light(&dim_blue));
}

/// The audit's headline scenario: a NIF carrying ONE
/// zero-colour placeholder. `nif_lights.is_empty()` returns
/// `false` (there's an entry in the array), but
/// `count_spawnable_nif_lights` returns 0 — so the ESM-fallback
/// gate fires and the LIGH-authored colour reaches the cell.
#[test]
fn placeholder_only_array_counts_zero_so_esm_fallback_fires() {
    let nif_lights = vec![light_with_color([0.0, 0.0, 0.0])];
    // Pre-#632 logic would have looked at `nif_lights.is_empty()`
    // here and seen `false`, blocking the fallback.
    assert!(!nif_lights.is_empty());
    // Post-#632 the gate consults the predicate-based count and
    // sees zero spawnable lights, allowing the ESM fallback.
    assert_eq!(count_spawnable_nif_lights(&nif_lights), 0);
}

/// Mixed array: a real light + a placeholder → count = 1
/// (only the real light spawns). ESM fallback DOESN'T fire
/// because `count > 0` — the NIF already supplied a real light.
#[test]
fn mixed_real_and_placeholder_counts_only_the_real_one() {
    let nif_lights = vec![
        light_with_color([0.5, 0.5, 0.5]), // real
        light_with_color([0.0, 0.0, 0.0]), // placeholder
    ];
    assert_eq!(count_spawnable_nif_lights(&nif_lights), 1);
}

/// Empty array (truly no NIF lights) → count = 0, ESM
/// fallback fires. Locks the no-regression case for cells that
/// rely on the legacy gate.
#[test]
fn empty_array_counts_zero() {
    let nif_lights: Vec<ImportedLight> = Vec::new();
    assert_eq!(count_spawnable_nif_lights(&nif_lights), 0);
}

// ── RT-9 / #672 radius-zero sanitisation ──────────────────────────

/// Authored Bethesda XCLL radii are 256–4096 units; any positive
/// value here must pass through unchanged. Locks the "ground
/// truth from the level designer is preserved" half of the
/// contract.
#[test]
fn light_radius_or_default_passes_positive_radii_through() {
    assert_eq!(super::light_radius_or_default(256.0), 256.0);
    assert_eq!(super::light_radius_or_default(1024.0), 1024.0);
    assert_eq!(super::light_radius_or_default(4096.0), 4096.0);
    // Sub-unit positive — still preserved. The shader's
    // `radius * 0.025 = 0.025u` disk is degenerate, but that's
    // an authored value and the contract says positives ride
    // through unchanged.
    assert_eq!(super::light_radius_or_default(1.0), 1.0);
}

/// Exact zero — the audit's headline failure mode. A LIGH
/// `DATA` sub-record that ships `radius=0` would otherwise
/// zero the shader's `effectiveRange = radius * 4.0`
/// attenuation window AND collapse the shadow-ray jitter disk
/// to the dead 1.5u floor. Sanitisation kicks the radius up
/// to the existing 4096u cell-scale fallback.
#[test]
fn light_radius_or_default_kicks_zero_to_cell_scale() {
    assert_eq!(super::light_radius_or_default(0.0), 4096.0);
}

/// Negative values are nonsensical (radius is a length) but
/// could arrive from a malformed record's `u32 → f32` reading
/// of a value that overflowed sign somewhere upstream. Treated
/// the same as zero.
#[test]
fn light_radius_or_default_kicks_negative_to_cell_scale() {
    assert_eq!(super::light_radius_or_default(-1.0), 4096.0);
    assert_eq!(super::light_radius_or_default(f32::MIN), 4096.0);
}

/// `f32::NAN` propagates through every comparison as `false`,
/// so the `radius > 0.0` guard rejects it and we fall back to
/// the cell-scale default. Without the guard the shader would
/// see `position_radius.w = NaN` and contaminate the entire
/// lighting reservoir downstream — every comparison against a
/// NaN evaluates to false, so the WRS would silently lose this
/// light AND any ratio-based culling that touched it.
#[test]
fn light_radius_or_default_handles_nan() {
    let result = super::light_radius_or_default(f32::NAN);
    assert_eq!(result, 4096.0);
    assert!(result.is_finite());
}

// ── #3557 (RT-11) → #5189 — exporter-artifact default lights ────────

/// The headline regression, as reshaped by #5189: two REFRs each placing
/// a mesh that carries an identically-named `__max_default_light` node
/// must yield ZERO `LightSource` entities. (#3557's original contract was
/// "exactly one" — the de-dup still left one full-white, shadow-traced
/// directional lighting the whole scene, which the legacy engine scoped
/// to its own subtree.) Simulated here as two separate
/// `spawn_nif_lights` calls sharing one `World` (matching how
/// `spawn_placed_instances` is invoked once per REFR from the cell
/// loader's REFR loop).
#[test]
fn spawn_nif_lights_drops_known_exporter_artifact_by_name() {
    let mut world = World::new();
    world.insert_resource(byroredux_core::string::StringPool::new());
    let artifact_light = || ImportedLight {
        translation: [0.0, 0.0, 0.0],
        direction: [0.8947, 0.3716, 0.2478],
        color: [1.0, 1.0, 1.0],
        radius: 512.0,
        kind: EmitterKind::Directional,
        outer_angle: 0.0,
        affected_node_names: Vec::new(),
        name: Some(std::sync::Arc::from("__max_default_light")),
    };

    // First contributing NIF/REFR.
    spawn_nif_lights(
        &mut world,
        &[artifact_light()],
        Vec3::ZERO,
        Quat::IDENTITY,
        1.0,
        None,
        1.0,
    );
    // Second contributing NIF/REFR — identical artifact light.
    spawn_nif_lights(
        &mut world,
        &[artifact_light()],
        Vec3::ZERO,
        Quat::IDENTITY,
        1.0,
        None,
        1.0,
    );

    let count = world
        .query::<LightSource>()
        .map(|q| q.iter().count())
        .unwrap_or(0);
    assert_eq!(
        count, 0,
        "an allowlisted exporter-artifact light never spawns — #5189 \
         removed the survivor #3557's de-dup kept"
    );
}

/// An ordinary content light sharing a name (however unlikely) across
/// two REFRs must NOT be deduplicated — only names on the exporter-
/// artifact allowlist trigger the #3557 skip.
#[test]
fn spawn_nif_lights_does_not_deduplicate_ordinary_named_lights() {
    let mut world = World::new();
    world.insert_resource(byroredux_core::string::StringPool::new());
    let named_light = || ImportedLight {
        translation: [0.0, 0.0, 0.0],
        direction: [0.0, 0.0, -1.0],
        color: [0.9, 0.6, 0.2],
        radius: 256.0,
        kind: EmitterKind::Point,
        outer_angle: 0.0,
        affected_node_names: Vec::new(),
        name: Some(std::sync::Arc::from("Torch01Light")),
    };

    spawn_nif_lights(
        &mut world,
        &[named_light()],
        Vec3::ZERO,
        Quat::IDENTITY,
        1.0,
        None,
        1.0,
    );
    spawn_nif_lights(
        &mut world,
        &[named_light()],
        Vec3::ZERO,
        Quat::IDENTITY,
        1.0,
        None,
        1.0,
    );

    let count = world
        .query::<LightSource>()
        .map(|q| q.iter().count())
        .unwrap_or(0);
    assert_eq!(
        count, 2,
        "an ordinary content light name must never be deduplicated, \
         only names on the exporter-artifact allowlist"
    );
}

#[test]
fn known_exporter_artifact_light_name_matches_only_the_documented_name() {
    assert!(is_known_exporter_artifact_light_name("__max_default_light"));
    assert!(!is_known_exporter_artifact_light_name("Torch01Light"));
    assert!(!is_known_exporter_artifact_light_name(""));
    // #5123 — case-INSENSITIVE by evidence: the vanilla exporter spells
    // the block `__MAX_Default_Light` (Oblivion earshuman.nif's ± pair);
    // the lowercased `__max_default_light` from the audit dump was the
    // StringPool's case-folding, not the NIF string. The old
    // case-sensitive pin matched nothing on the actor-part path and let
    // every earshuman load respawn the pair.
    assert!(is_known_exporter_artifact_light_name("__MAX_Default_Light"));
    assert!(is_known_exporter_artifact_light_name("__MAX_DEFAULT_LIGHT"));
}

/// #5123 (RT-2026-09-29-02) → #5189 (REN-D10-2026-10-03-01) — Oblivion's
/// `earshuman.nif` carries TWO `NiDirectionalLight` nodes named
/// `__MAX_Default_Light` (the classic Max key/fill ± pair), and the
/// player body / NPC head assembly loads it more than once per process.
/// #5123 fixed the multiplicity (case-insensitive de-dup, first carrier
/// wins); #5189 removed the survivor entirely: the artifact is scoped to
/// its own subtree by the legacy engine, has no LIGH authority, and every
/// vanilla instance is the exporter artifact — so an allowlisted name
/// NEVER spawns as a scene light, on any load, in any order. Simulated
/// as two consecutive `spawn_nif_lights` calls using the EXACT vanilla
/// spelling.
#[test]
fn spawn_nif_lights_never_spawns_known_exporter_artifact_lights() {
    let mut world = World::new();
    world.insert_resource(byroredux_core::string::StringPool::new());
    let ear_pair = || {
        vec![
            ImportedLight {
                translation: [0.0, 0.0, 0.0],
                direction: [0.8947, 0.3716, 0.2478],
                color: [1.0, 1.0, 1.0],
                radius: 0.0,
                kind: EmitterKind::Directional,
                outer_angle: 0.0,
                affected_node_names: Vec::new(),
                name: Some(std::sync::Arc::from("__MAX_Default_Light")),
            },
            ImportedLight {
                translation: [0.0, 0.0, 0.0],
                direction: [-0.8947, -0.3716, -0.2478],
                color: [1.0, 1.0, 1.0],
                radius: 0.0,
                kind: EmitterKind::Directional,
                outer_angle: 0.0,
                affected_node_names: Vec::new(),
                name: Some(std::sync::Arc::from("__MAX_Default_Light")),
            },
        ]
    };

    // First actor-part load (e.g. an NPC's head assembly).
    spawn_nif_lights(
        &mut world,
        &ear_pair(),
        Vec3::ZERO,
        Quat::IDENTITY,
        1.0,
        None,
        1.0,
    );
    // Second load (the player body's own earshuman.nif).
    spawn_nif_lights(
        &mut world,
        &ear_pair(),
        Vec3::ZERO,
        Quat::IDENTITY,
        1.0,
        None,
        1.0,
    );

    let count = world
        .query::<LightSource>()
        .map(|q| q.iter().count())
        .unwrap_or(0);
    assert_eq!(
        count, 0,
        "the Max exporter artifact never spawns as a scene light — \
         pre-#5189 one full-white shadow-traced directional survived the \
         de-dup and lit the whole scene"
    );
}

/// #5264 (NIF-D4-2026-10-05-02) — the count gate and the spawn loop must
/// share one predicate. A LIGH whose model carries only the
/// `__MAX_Default_Light` pair (full-white, so the colour half passes)
/// must count ZERO, or the ESM LIGH `LightSource` fallback in
/// `spawn_placed_instances` / `spawn_mesh_instance` is suppressed by a
/// phantom "spawned" NIF light and the fixture renders dark — the #632
/// failure shape returning through #5189's unconditional name skip.
#[test]
fn artifact_only_array_counts_zero_so_esm_fallback_fires() {
    let nif_lights = vec![ImportedLight {
        translation: [0.0, 0.0, 0.0],
        direction: [0.8947, 0.3716, 0.2478],
        color: [1.0, 1.0, 1.0],
        radius: 0.0,
        kind: EmitterKind::Directional,
        outer_angle: 0.0,
        affected_node_names: Vec::new(),
        name: Some(std::sync::Arc::from("__MAX_Default_Light")),
    }];
    // The colour half alone would pass — the name half is what rejects.
    assert!(
        !is_spawnable_nif_light(&nif_lights[0]),
        "a known exporter-artifact light must fail the shared spawnable \
         predicate (#5264)"
    );
    assert_eq!(
        count_spawnable_nif_lights(&nif_lights),
        0,
        "an artifact-only array must count zero so the ESM LIGH fallback fires"
    );
}

// ── M46.0 / #561 multi-plugin helpers ─────────────────────────────

#[test]
fn plugin_basename_lc_strips_path_and_lowercases() {
    assert_eq!(
        super::load_order::plugin_basename_lc("Skyrim.esm"),
        "skyrim.esm"
    );
    assert_eq!(
        super::load_order::plugin_basename_lc("/some/abs/Path/Dawnguard.esm"),
        "dawnguard.esm"
    );
    assert_eq!(
        super::load_order::plugin_basename_lc("Update.ESM"),
        "update.esm",
        "Bethesda content uses case-insensitive plugin names"
    );
}

#[test]
fn plugin_for_form_id_resolves_top_byte_to_load_order_basename() {
    let load_order = super::load_order::LoadOrder::all_regular(vec![
        "skyrim.esm".to_string(),
        "update.esm".to_string(),
        "dawnguard.esm".to_string(),
    ]);
    // Top byte 0 → first plugin in the order.
    assert_eq!(
        super::load_order::plugin_for_form_id(0x0001_2345, &load_order),
        Some("skyrim.esm")
    );
    assert_eq!(
        super::load_order::plugin_for_form_id(0x0100_BEEF, &load_order),
        Some("update.esm")
    );
    assert_eq!(
        super::load_order::plugin_for_form_id(0x0200_DEAD, &load_order),
        Some("dawnguard.esm")
    );
    // Out-of-range mod-index byte (e.g. malformed FormID, or a
    // plugin not in the loaded order) returns None so the
    // diagnostic can mark it as `???` instead of indexing past.
    assert_eq!(
        super::load_order::plugin_for_form_id(0xFF00_0000, &load_order),
        None,
        "out-of-range mod-index byte must return None, not panic"
    );
}

/// #3366 — with an ESL anywhere but last, load-order *position* and global
/// *slot* diverge, and the diagnostic must follow the slot.
///
/// `allocate_global_slot` draws from two counters: regular plugins take
/// `0x00..=0xFD`, light masters take a 12-bit sub-index in the `0xFE` space. In
/// the order below `_resourcepack.esl` sits third, so `dragonborn.esm` is at
/// position 4 but holds regular slot `0x03`. Pre-fix, indexing the name list by
/// the top byte reported every Dragonborn-owned form as `_resourcepack.esl`,
/// and every ESL-owned form (top byte `0xFE` = 254) fell off the end as `None`
/// — which callers render as `"???"` / `"Engine.esm"`, sending the user to add
/// a master they already have.
///
/// The order is legal: `_ResourcePack.esl` declares
/// `["Skyrim.esm","Update.esm","HearthFires.esm"]` as its masters.
#[test]
fn plugin_for_form_id_follows_global_slots_not_positions_with_an_esl() {
    use byroredux_plugin::esm::reader::GlobalSlot;

    let load_order = super::load_order::LoadOrder::new(
        vec![
            "skyrim.esm".to_string(),
            "update.esm".to_string(),
            "hearthfires.esm".to_string(),
            "_resourcepack.esl".to_string(),
            "dragonborn.esm".to_string(),
        ],
        vec![
            GlobalSlot::Regular(0x00),
            GlobalSlot::Regular(0x01),
            GlobalSlot::Regular(0x02),
            GlobalSlot::Light(0x000),
            // Position 4, but slot 0x03 — the ESL consumed no regular byte.
            GlobalSlot::Regular(0x03),
        ],
    );

    // The regression: top byte 0x03 is Dragonborn, NOT the ESL at position 3.
    // These are real Dragonborn FormIDs / editor IDs from the audit.
    for form_id in [0x0302_8434u32, 0x0303_84C1, 0x0301_85ED] {
        assert_eq!(
            super::load_order::plugin_for_form_id(form_id, &load_order),
            Some("dragonborn.esm"),
            "{form_id:08X} is Dragonborn content; pre-#3366 it was attributed \
             to the ESL sitting at load-order position 3"
        );
    }

    // ESL-owned forms are nameable now instead of reporting None.
    for form_id in [0xFE00_00E4u32, 0xFE00_014D] {
        assert_eq!(
            super::load_order::plugin_for_form_id(form_id, &load_order),
            Some("_resourcepack.esl"),
            "{form_id:08X} lives in the 0xFE light-master space and must resolve \
             to the ESL, not fall off the end of the name list"
        );
    }

    // Plugins before the ESL are unaffected — position and slot still agree.
    assert_eq!(
        super::load_order::plugin_for_form_id(0x0001_2345, &load_order),
        Some("skyrim.esm")
    );
    assert_eq!(
        super::load_order::plugin_for_form_id(0x0200_0001, &load_order),
        Some("hearthfires.esm")
    );

    // A slot nobody holds still returns None so the caller can print `???`.
    assert_eq!(
        super::load_order::plugin_for_form_id(0x7F00_0000, &load_order),
        None,
        "an unallocated regular slot must return None, not panic"
    );
    assert_eq!(
        super::load_order::plugin_for_form_id(0xFE00_F001, &load_order),
        None,
        "an unallocated light sub-index must return None"
    );
}

/// The 12-bit light sub-index is read from bits 12..24, mirroring
/// `GlobalSlot::compose`, so two ESLs are told apart by their sub-index rather
/// than by the shared `0xFE` byte.
#[test]
fn plugin_for_form_id_distinguishes_multiple_esls_by_sub_index() {
    use byroredux_plugin::esm::reader::GlobalSlot;

    let load_order = super::load_order::LoadOrder::new(
        vec![
            "skyrim.esm".to_string(),
            "first.esl".to_string(),
            "second.esl".to_string(),
        ],
        vec![
            GlobalSlot::Regular(0x00),
            GlobalSlot::Light(0x000),
            GlobalSlot::Light(0x001),
        ],
    );

    // compose(Light(0), raw) -> 0xFE000000 | (0 << 12) | raw
    assert_eq!(
        super::load_order::plugin_for_form_id(GlobalSlot::Light(0x000).compose(0x123), &load_order),
        Some("first.esl")
    );
    assert_eq!(
        super::load_order::plugin_for_form_id(GlobalSlot::Light(0x001).compose(0x123), &load_order),
        Some("second.esl")
    );
}

/// #4938 (LC-D2-01) — on the cell path a lamp NIF's authored lights take
/// their radius from the REFR's LIGH record, so they must take its falloff
/// too. An FO3/FNV `LightData` carrying the pre-Skyrim `0.0` "field absent"
/// sentinel resolves (through the same canonicalizer the caller in
/// `synth_child.rs` feeds `spawn_placed_instances` with) to k = 2.0 — the
/// value the ESM-light fallback already gets for the same record. Pre-fix
/// `spawn_nif_lights` passed a literal `0.0`, which `Emitter`'s net turned
/// into 1.0, so one LIGH base rendered two falloff shapes depending only on
/// whether its NIF carried a spawnable `NiLight`. The loose-NIF path
/// (`light_data == None`) stays on the `Emitter` default 1.0.
#[test]
fn spawn_nif_lights_consumes_the_canonical_ligh_falloff_lane() {
    use byroredux_plugin::esm::reader::GameKind;

    let ligh = byroredux_plugin::esm::cell::LightData {
        time_secs: -1,
        radius: 300.0,
        color: [1.0, 0.9, 0.7],
        flags: 0,
        period_secs: 0.0,
        intensity_amplitude: 0.0,
        movement_amplitude: 0.0,
        // Pre-Skyrim 32-byte DATA — no falloff field authored.
        falloff_exponent: 0.0,
        fov_degrees: 0.0,
        xpwr_form_id: None,
        god_rays_form: None,
        near_clip: 0.0,
        god_rays_near_clip: None,
        starfield_light_type: 0,
    };
    let lamp = || vec![light_with_color([1.0, 0.9, 0.7])];
    let spawned_falloff = |world: &World| {
        let q = world.query::<LightSource>().expect("LightSource query");
        let falloffs: Vec<f32> = q.iter().map(|(_, l)| l.emitter.falloff_exponent).collect();
        assert_eq!(falloffs.len(), 1, "exactly one lamp light must spawn");
        falloffs[0]
    };

    for (game, expected) in [
        (GameKind::Fallout3NV, 2.0),
        (GameKind::Oblivion, 2.0),
        (GameKind::Skyrim, 1.0),
    ] {
        let mut world = World::new();
        let falloff = crate::light_translate::canonical_light_falloff_exponent(game, ligh.falloff_exponent);
        spawn_nif_lights(
            &mut world,
            &lamp(),
            Vec3::ZERO,
            Quat::IDENTITY,
            1.0,
            Some(&ligh),
            falloff,
        );
        assert_eq!(
            spawned_falloff(&world),
            expected,
            "{game:?}: a NIF-authored lamp light must take the REFR's \
             canonicalized LIGH falloff, not Emitter's 1.0 net (#4938)"
        );
    }

    // Loose-NIF path: no LIGH record, genuinely non-ESM → Emitter default.
    let mut world = World::new();
    spawn_nif_lights(&mut world, &lamp(), Vec3::ZERO, Quat::IDENTITY, 1.0, None, 1.0);
    assert_eq!(spawned_falloff(&world), 1.0);
}
