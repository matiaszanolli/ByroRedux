//! Unit tests for `TextureRegistry` — handle lifecycle, refcounting,
//! cache hits / misses, descriptor binding. Extracted from
//! `texture_registry.rs` to keep the production code under ~1400
//! lines.

use super::*;
use super::upload::DdsView;

/// #4197 — one flush must never stage more than `budget` bytes in a single
/// submit. The splitter keeps queue order, covers every upload exactly once,
/// and gives a texture larger than the budget a sub-batch of its own rather
/// than dropping it.
#[test]
fn upload_batch_ranges_bound_each_submit_by_bytes() {
    use super::upload::upload_batch_ranges;

    assert!(upload_batch_ranges(&[], 100).is_empty());

    // 40+40 fit, the next 40 would reach 120 → new batch; 40+90 is over, so
    // 90 starts one; 90+10 lands exactly on the budget and shares it; the
    // last 10 would pass it and starts another.
    let sizes = [40, 40, 40, 90, 10, 10];
    let ranges = upload_batch_ranges(&sizes, 100);
    assert_eq!(ranges, vec![0..2, 2..3, 3..5, 5..6]);
    for range in &ranges {
        let bytes: u64 = sizes[range.clone()].iter().sum();
        assert!(bytes <= 100 || range.len() == 1, "{range:?} = {bytes} B");
    }

    // An oversized texture travels alone and is not dropped.
    assert_eq!(
        upload_batch_ranges(&[10, 500, 10], 100),
        vec![0..1, 1..2, 2..3]
    );

    // Everything fits: one submit, exactly as before #4197.
    assert_eq!(upload_batch_ranges(&[1; 64], 100), vec![0..64]);
}

#[test]
fn normalize_backslashes_and_case() {
    assert_eq!(
        normalize_path(r"Textures\Architecture\Walls\Wall01_d.dds"),
        "textures/architecture/walls/wall01_d.dds"
    );
}

#[test]
fn normalize_already_clean() {
    assert_eq!(
        normalize_path("textures/clutter/food/beerbottle.dds"),
        "textures/clutter/food/beerbottle.dds"
    );
}

/// Regression for #522: prefixed and unprefixed inputs MUST
/// canonicalize to the same cache key. Pre-fix, `landscape/dirt02.dds`
/// and `textures\landscape\dirt02.dds` mapped to different keys,
/// producing silent bindless slot duplication on terrain tiles
/// whose LTEX record omits the prefix (FO3/FNV vanilla) while
/// `spawn_terrain_mesh` (`cell_loader/terrain.rs`) re-calls with the
/// fully-qualified path. Matches the canonicalization that
/// `asset_provider::normalize_texture_path` applies for the
/// archive lookup.
#[test]
fn normalize_prefix_variants_collapse_to_one_key() {
    let unprefixed = normalize_path(r"landscape\dirt02.dds");
    let prefixed = normalize_path(r"textures\landscape\dirt02.dds");
    let mixed_slashes = normalize_path("Textures/LANDSCAPE/dirt02.DDS");
    let forward_only = normalize_path("landscape/dirt02.dds");

    assert_eq!(unprefixed, "textures/landscape/dirt02.dds");
    assert_eq!(prefixed, "textures/landscape/dirt02.dds");
    assert_eq!(mixed_slashes, "textures/landscape/dirt02.dds");
    assert_eq!(forward_only, "textures/landscape/dirt02.dds");
}

/// Edge case: a path that happens to start with something LIKE
/// "textures" but isn't the directory prefix must still get the
/// prefix added. `texturesets/foo.dds` is not a textures-rooted
/// path — it would be rooted at `textures/texturesets/…` on disk.
#[test]
fn normalize_similar_prefix_is_not_swallowed() {
    let similar = normalize_path("texturesets/foo.dds");
    assert_eq!(similar, "textures/texturesets/foo.dds");
}

#[test]
fn should_destroy_pending_honors_frame_gap() {
    assert!(!should_destroy_pending(0, 0));
    assert!(!should_destroy_pending(1, 0));
    assert!(should_destroy_pending(MAX_FRAMES_IN_FLIGHT as u64, 0));
    assert!(should_destroy_pending(1000, 0));
}

#[test]
fn multiple_same_frame_calls_do_not_authorize_destruction() {
    let current_frame = 10;
    for _ in 0..5 {
        assert!(!should_destroy_pending(current_frame, current_frame));
    }
    assert!(should_destroy_pending(
        current_frame + MAX_FRAMES_IN_FLIGHT as u64,
        current_frame
    ));
}

#[test]
fn frame_counter_math_is_wrap_safe() {
    let queued = u64::MAX - 1;
    let current = queued.wrapping_add(MAX_FRAMES_IN_FLIGHT as u64);
    assert!(should_destroy_pending(current, queued));
    let current = queued.wrapping_add(MAX_FRAMES_IN_FLIGHT as u64 - 1);
    assert!(!should_destroy_pending(current, queued));
}

/// Build a registry in a test-only state: `check_slot_available` only
/// reads `textures` + `max_textures`, so we forge a partial
/// `TextureRegistry` without touching Vulkan.
fn make_registry_for_overflow_test(max_textures: u32, occupied: usize) -> TextureRegistry {
    TextureRegistry {
        dynamic_rgba: Default::default(),
        textures: (0..occupied)
            .map(|_| TextureEntry {
                texture: None,
                pending_destroy: VecDeque::new(),
                ref_count: 0,
                view_kind: TextureViewKind::D2,
                has_alpha: false,
                avg_rgb: None,
                residency: None,
            })
            .collect(),
        path_map: HashMap::new(),
        fallback_handle: 0,
        neutral_fallback_handle: 1,
        cube_fallback_handle: None,
        descriptor_pool: vk::DescriptorPool::null(),
        descriptor_set_layout: vk::DescriptorSetLayout::null(),
        bindless_sets: Vec::new(),
        first_level_tables: Vec::new(),
        shared_sampler: vk::Sampler::null(),
        samplers: [vk::Sampler::null(); 4],
        max_sampler_anisotropy: 1.0,
        mip_lod_bias: 0.0,
        max_textures,
        current_frame_id: 0,
        // Unit-test path: `check_slot_available` doesn't touch the
        // pool, so None is safe here.
        staging_pool: None,
        pending_set_writes: vec![Vec::new(); MAX_FRAMES_IN_FLIGHT],
        current_slot: 0,
        fence_confirmed_idle_slot: None,
        pending_dds_uploads: Vec::new(),
        pending_promotions: Vec::new(),
        stream_sources: Default::default(),
        generation_source: None,
        promotable_generation: 0,
        stream_widths: Vec::new(),
        promotion_requests: Vec::new(),
        reads_in_flight: Default::default(),
        stale_reads: Default::default(),
        expected_whole: Default::default(),
        streaming: Default::default(),
        peak_resident_bytes: 0,
        peak_above_floor_bytes: 0,
        stream_counters: Default::default(),
        texture_budget: None,
        texture_budget_sampled: None,
        budget_floor_warned: false,
        budget_scratch: Vec::new(),
        cell_loads_timed: 0,
        last_floor_ready_ms: 0.0,
        slot_capacity_warning_emitted: false,
    }
}

#[test]
fn material_sampler_profiles_preserve_clamp_modes_and_apply_mip_bias() {
    for (index, &(expected_u, expected_v)) in SAMPLER_ADDRESS_MODES.iter().enumerate() {
        let info = material_sampler_info(16.0, -1.585, expected_u, expected_v);
        assert_eq!(info.address_mode_u, expected_u, "sampler {index} U mode");
        assert_eq!(info.address_mode_v, expected_v, "sampler {index} V mode");
        assert_eq!(info.address_mode_w, vk::SamplerAddressMode::REPEAT);
        assert_eq!(info.mipmap_mode, vk::SamplerMipmapMode::LINEAR);
        assert_eq!(info.anisotropy_enable, vk::TRUE);
        assert_eq!(info.max_anisotropy, 16.0);
        assert!((info.mip_lod_bias + 1.585).abs() < f32::EPSILON);
    }
}

#[test]
fn native_sampler_profile_retains_zero_bias_and_anisotropy_fallback() {
    let info = material_sampler_info(
        0.0,
        0.0,
        vk::SamplerAddressMode::REPEAT,
        vk::SamplerAddressMode::REPEAT,
    );
    assert_eq!(info.mip_lod_bias, 0.0);
    assert_eq!(info.anisotropy_enable, vk::FALSE);
    assert_eq!(info.max_anisotropy, 1.0);
}

#[test]
fn slot_available_when_under_bound() {
    let mut reg = make_registry_for_overflow_test(1024, 512);
    reg.check_slot_available()
        .expect("half-full registry should accept new textures");
}

#[test]
fn slot_rejected_at_exact_bound() {
    // Regression for #425 — old code silently wrote past the bindless
    // array bound once textures.len() == max_textures.
    let mut reg = make_registry_for_overflow_test(1024, 1024);
    let err = reg
        .check_slot_available()
        .expect_err("full registry must refuse new textures");
    let msg = format!("{err}");
    assert!(
        msg.contains("1024 of 1024"),
        "message reports counts: {msg}"
    );
    assert!(msg.contains("#425"), "message references the issue: {msg}");
}

#[test]
fn slot_rejected_beyond_bound() {
    let mut reg = make_registry_for_overflow_test(16, 16);
    assert!(reg.check_slot_available().is_err());
}

// ── #2030 / MEM-D3-01 — live/dead slot telemetry ──

/// Every occupied slot from `make_registry_for_overflow_test` has
/// `ref_count: 0` (dead/retired) — mirrors the grow-only-never-reused
/// shape `drop_texture` produces on a cell revisit.
#[test]
fn live_and_dead_slot_counts_split_correctly() {
    let reg = make_registry_for_overflow_test(1024, 100);
    assert_eq!(reg.len(), 100);
    assert_eq!(
        reg.dead_slot_count(),
        100,
        "overflow-test fixture seeds every slot with ref_count 0"
    );
    assert_eq!(reg.live_slot_count(), 0);
}

/// A registry with a live entry (via `make_registry_with_entry`) must
/// count it as live, not dead — the split isn't just "everything is
/// dead".
#[test]
fn live_slot_count_reflects_positive_ref_count() {
    let reg = make_registry_with_entry("chair.dds", 1);
    // Index 0 = fallback (ref_count u32::MAX), index 1 = "chair.dds"
    // (ref_count 1) — both live.
    assert_eq!(reg.live_slot_count(), 2);
    assert_eq!(reg.dead_slot_count(), 0);
}

/// `check_slot_available` logs the approaching-capacity warning exactly
/// once (`slot_capacity_warning_emitted` latches) even across repeated
/// calls past the 90% threshold — a long streaming session must not
/// spam the log once per texture registration.
#[test]
fn slot_capacity_warning_latches_after_first_emit() {
    let mut reg = make_registry_for_overflow_test(100, 90); // 90% — at threshold
    assert!(!reg.slot_capacity_warning_emitted);
    reg.check_slot_available()
        .expect("still under the hard bound");
    assert!(
        reg.slot_capacity_warning_emitted,
        "crossing the 90% threshold must latch the warning flag"
    );
    // Second call must not panic or re-derive anything — flag stays set.
    reg.check_slot_available()
        .expect("still under the hard bound");
    assert!(reg.slot_capacity_warning_emitted);
}

/// Below the 90% threshold, the warning must not fire.
#[test]
fn slot_capacity_warning_does_not_fire_below_threshold() {
    let mut reg = make_registry_for_overflow_test(100, 50);
    reg.check_slot_available()
        .expect("well under the hard bound");
    assert!(!reg.slot_capacity_warning_emitted);
}

/// Seed a registry with the fallback at handle 0 and one
/// path-mapped entry at handle 1 carrying `initial_ref_count`.
/// Both entries have `texture: None` so the pure-Rust bits of
/// `drop_texture` run without calling into Vulkan.
fn make_registry_with_entry(path: &str, initial_ref_count: u32) -> TextureRegistry {
    let mut reg = make_registry_for_overflow_test(16, 0);
    reg.textures.push(TextureEntry {
        texture: None,
        pending_destroy: VecDeque::new(),
        ref_count: u32::MAX,
        view_kind: TextureViewKind::D2,
        has_alpha: false,
        avg_rgb: None,
        residency: None,
    });
    reg.fallback_handle = 0;
    reg.textures.push(TextureEntry {
        texture: None,
        pending_destroy: VecDeque::new(),
        ref_count: initial_ref_count,
        view_kind: TextureViewKind::D2,
        has_alpha: false,
        avg_rgb: None,
        residency: None,
    });
    // 3 = WRAP_S_WRAP_T per nif.xml — the legacy REPEAT entry the
    // pre-#610 cache lookups (`acquire_by_path` / `get_by_path`)
    // implicitly target.
    reg.path_map.insert(clamp_keyed_path(path, 3), 1);
    reg
}

#[test]
fn acquire_by_path_bumps_refcount() {
    // #524 — a second resolve of the same path must acquire a ref,
    // otherwise cell A's unload would free the texture that cell B
    // is still relying on.
    let mut reg = make_registry_with_entry("chair.dds", 1);
    let h1 = reg.acquire_by_path("chair.dds");
    assert_eq!(h1, Some(1));
    assert_eq!(reg.textures[1].ref_count, 2);
    let h2 = reg.acquire_by_path("chair.dds");
    assert_eq!(h2, Some(1));
    assert_eq!(reg.textures[1].ref_count, 3);
}

#[test]
fn acquire_by_path_miss_returns_none() {
    let mut reg = make_registry_with_entry("chair.dds", 1);
    assert_eq!(reg.acquire_by_path("barrel.dds"), None);
    assert_eq!(
        reg.textures[1].ref_count, 1,
        "missed lookups must not touch unrelated entries"
    );
}

#[test]
fn get_by_path_does_not_bump() {
    // Read-only probe — debug/inspect commands rely on this.
    let reg = make_registry_with_entry("chair.dds", 1);
    assert_eq!(reg.get_by_path("chair.dds"), Some(1));
    assert_eq!(reg.textures[1].ref_count, 1);
}

/// Regression for #610 / D4-NEW-02: the cache must distinguish
/// `(path, clamp_mode)` so the same DDS requested with two
/// different `TexClampMode` values gets two separate entries with
/// the right `VkSamplerAddressMode` pair attached. Pre-#610 the
/// cache was keyed by path alone — every texture got REPEAT and
/// CLAMP-authored decals bled at edges.
#[test]
fn cache_separates_entries_by_clamp_mode() {
    let mut reg = make_registry_with_entry("chair.dds", 1);
    // Default `acquire_by_path` looks up the REPEAT (`3`) entry.
    assert_eq!(reg.acquire_by_path("chair.dds"), Some(1));
    assert_eq!(reg.textures[1].ref_count, 2);
    // Same path with `0 = CLAMP_S_CLAMP_T` is a different cache
    // entry — the seeded fixture has no entry under that key, so
    // the lookup MUST miss instead of accidentally adopting the
    // REPEAT-bound texture.
    assert_eq!(
        reg.acquire_by_path_with_clamp("chair.dds", 0),
        None,
        "CLAMP request must NOT alias to the REPEAT entry"
    );
    // The miss didn't touch the REPEAT entry's refcount.
    assert_eq!(reg.textures[1].ref_count, 2);
}

#[test]
fn cache_separates_2d_and_cubemap_views() {
    let mut reg = make_registry_with_entry("shared.dds", 1);
    assert_eq!(
        reg.acquire_cubemap_by_path_with_clamp("shared.dds", 3),
        None,
        "a samplerCube request must not alias a sampler2D descriptor",
    );
    let outcome = reg
        .queue_or_hit_for_view(
            "shared.dds",
            vec![0; 128],
            3,
            DdsView { view_kind: TextureViewKind::Cube, color_space: TextureColorSpace::Srgb, has_alpha: false, generation: 0 },
        )
        .unwrap();
    assert!(matches!(outcome, EnqueueOutcome::Reserved(2)));
    assert!(reg.path_map.contains_key("textures/shared.dds|3|cube"));
}

#[test]
fn cache_separates_linear_and_srgb_views_only_when_needed() {
    let color = texture_keyed_path_with_color_space(
        "shared.dds",
        3,
        TextureViewKind::D2,
        TextureColorSpace::Srgb,
    );
    let numeric = texture_keyed_path_with_color_space(
        "shared.dds",
        3,
        TextureViewKind::D2,
        TextureColorSpace::Linear,
    );
    assert_eq!(color, "textures/shared.dds|3");
    assert_eq!(numeric, "textures/shared.dds|3|linear");
    assert_ne!(color, numeric);
}

/// RLT-IBL-015 (docs/prd/reference-lighting.md) — the registry side of the
/// derived specular-mask maps, driven with the calls `byroredux/src/legacy_mask.rs`
/// makes: a linear-colour-space acquire, and on a miss a linear 2D queue of the
/// key `derived_keys` builds. Every material on one source and clamp mode holds
/// one slot, so one upload; another clamp mode is a second slot; the two roles
/// of one source stay apart (the registry's normalisation only prefixes
/// `textures/`). The binding logic that makes these calls is pinned against a
/// stand-in store there, since queueing for real needs a device.
#[test]
fn a_derived_map_is_one_slot_per_clamp_mode_shared_by_every_material() {
    const ROUGHNESS: &str = "derived:legacy_mask:v1:roughness:textures\\vehicles\\motorcycle01_n.dds";
    const METALNESS: &str = "derived:legacy_mask:v1:metalness:textures\\vehicles\\motorcycle01_n.dds";
    let mut reg = make_registry_for_overflow_test(16, 2);
    let get_or_queue = |reg: &mut TextureRegistry, key: &str, clamp: u8| {
        match reg.acquire_by_path_with_clamp_and_color_space(key, clamp, TextureColorSpace::Linear) {
            Some(handle) => EnqueueOutcome::Hit(handle),
            // A linear 2D BC4 map, as `enqueue_dds_with_clamp_and_color_space` queues it.
            None => {
                let view = DdsView {
                    view_kind: TextureViewKind::D2,
                    color_space: TextureColorSpace::Linear,
                    has_alpha: false,
                    generation: TextureRegistry::UNSTABLE_SOURCE_GENERATION,
                };
                reg.queue_or_hit_for_view(key, vec![0; 128], clamp, view).unwrap()
            }
        }
    };
    // The first material to wait on the source, clamp 3: a miss, so it queues.
    let roughness = get_or_queue(&mut reg, ROUGHNESS, 3);
    let metalness = get_or_queue(&mut reg, METALNESS, 3);
    assert!(matches!(roughness, EnqueueOutcome::Reserved(_)));
    assert!(matches!(metalness, EnqueueOutcome::Reserved(_)));
    assert_ne!(roughness.handle(), metalness.handle(), "the two roles of one source are two textures");

    // Every later material on that source and mode, waiting or spawned after, finds the same slots.
    for holders in 2..=4u32 {
        let again = get_or_queue(&mut reg, ROUGHNESS, 3);
        assert!(matches!(again, EnqueueOutcome::Hit(h) if h == roughness.handle()));
        assert_eq!(reg.textures[roughness.handle() as usize].ref_count, holders);
    }
    assert_eq!(reg.pending_dds_uploads.len(), 2, "one upload per role, however many materials hold it");

    // A material on the same source with another clamp mode gets a slot of its own.
    let clamped = get_or_queue(&mut reg, ROUGHNESS, 0);
    assert!(matches!(clamped, EnqueueOutcome::Reserved(h) if h != roughness.handle()));
    assert_eq!(get_or_queue(&mut reg, ROUGHNESS, 0).handle(), clamped.handle());
    assert_eq!(reg.pending_dds_uploads.len(), 3);

    // The sRGB view of the key is not the derived map: colour space is part of the key.
    assert_eq!(reg.acquire_by_path_with_clamp_and_color_space(ROUGHNESS, 3, TextureColorSpace::Srgb), None);
}

/// Sibling: `acquire_by_path_with_clamp(path, 3)` must hit the
/// same entry the legacy `acquire_by_path` produced — the default
/// arm is `WRAP_S_WRAP_T = 3` so existing call sites that don't
/// pass a clamp keep their behaviour unchanged.
#[test]
fn legacy_acquire_path_routes_to_clamp_3() {
    let mut reg = make_registry_with_entry("chair.dds", 1);
    let h_legacy = reg.acquire_by_path("chair.dds");
    let h_explicit = reg.acquire_by_path_with_clamp("chair.dds", 3);
    assert_eq!(h_legacy, Some(1));
    assert_eq!(h_explicit, Some(1));
}

/// Sibling: out-of-range `clamp_mode` is clamped to `3` (REPEAT)
/// in `acquire_by_path_with_clamp` — defensive default for
/// upstream parser garbage.
#[test]
fn out_of_range_clamp_mode_falls_back_to_3() {
    let mut reg = make_registry_with_entry("chair.dds", 1);
    let h = reg.acquire_by_path_with_clamp("chair.dds", 99);
    assert_eq!(h, Some(1), "values >3 must clamp to the REPEAT entry");
}

#[test]
fn release_ref_decrements_without_freeing_until_zero() {
    // Cell A + cell B both hold a ref. Cell A unloads: decrement to
    // 1, texture entry stays live. Cell B unloads: decrement to 0, the
    // key stays on its slot but no longer resolves (#7724).
    let mut reg = make_registry_with_entry("chair.dds", 2);
    assert!(
        !reg.release_ref(1),
        "first release should not authorise a GPU drop"
    );
    assert_eq!(reg.textures[1].ref_count, 1);
    // #610 — path_map keys now suffix the clamp_mode (`|3` =
    // WRAP_S_WRAP_T, the default REPEAT). Pre-#610 the key was
    // `"textures/chair.dds"` alone.
    assert_eq!(
        reg.get_by_path("chair.dds"),
        Some(1),
        "cell B still holds a ref — the texture must still resolve"
    );
    assert!(
        reg.release_ref(1),
        "last release must authorise the GPU drop"
    );
    assert_eq!(reg.textures[1].ref_count, 0);
    assert_eq!(reg.get_by_path("chair.dds"), None, "released: not loaded");
    assert_eq!(reg.acquire_by_path("chair.dds"), None);
    assert_eq!(reg.textures[1].ref_count, 0, "a failed lookup takes no ref");
    assert!(!reg.has_any_view_of_path("chair.dds"));
}

#[test]
fn release_refs_batch_preserves_holder_counts_and_unloads_only_freed_paths() {
    let mut reg = make_registry_with_entry("chair.dds", 1);
    reg.textures.push(TextureEntry {
        texture: None,
        pending_destroy: VecDeque::new(),
        ref_count: 2,
        view_kind: TextureViewKind::D2,
        has_alpha: false,
        avg_rgb: None,
        residency: None,
    });
    reg.path_map.insert(clamp_keyed_path("table.dds", 3), 2);
    reg.textures.push(TextureEntry {
        texture: None,
        pending_destroy: VecDeque::new(),
        ref_count: 1,
        view_kind: TextureViewKind::D2,
        has_alpha: false,
        avg_rgb: None,
        residency: None,
    });
    reg.path_map.insert(clamp_keyed_path("lamp.dds", 3), 3);

    let freed = reg.release_refs_batch(&[2, 1, 2]);
    assert_eq!(freed, vec![1, 2]);
    assert_eq!(reg.textures[1].ref_count, 0);
    assert_eq!(reg.textures[2].ref_count, 0);
    assert_eq!(reg.textures[3].ref_count, 1);
    assert_eq!(reg.get_by_path("chair.dds"), None);
    assert_eq!(reg.get_by_path("table.dds"), None);
    assert_eq!(reg.get_by_path("lamp.dds"), Some(3));
}

// ── #7724 — a released slot is filled again by its own key, and only it ──

#[test]
fn released_key_is_uploaded_again_into_its_own_slot() {
    let mut reg = make_registry_for_overflow_test(16, 0);
    let first = reg.queue_or_hit("chair.dds", vec![0; 128], 3).unwrap();
    assert!(matches!(first, EnqueueOutcome::Reserved(0)));
    reg.textures[0].has_alpha = true;
    reg.textures[0].avg_rgb = Some([1.0, 0.0, 0.0]);
    assert!(reg.release_ref(0));
    assert_eq!(reg.pending_dds_upload_count(), 0, "release purged the queued upload");

    let again = reg.queue_or_hit("chair.dds", vec![0; 128], 3).unwrap();
    assert!(
        matches!(again, EnqueueOutcome::Reserved(0)),
        "the same key takes its old slot and queues a real upload: {again:?}"
    );
    assert_eq!(reg.textures.len(), 1);
    assert_eq!(reg.textures[0].ref_count, 1);
    assert_eq!(reg.pending_dds_upload_count(), 1);
    // Nothing of the earlier upload is carried over.
    assert!(!reg.textures[0].has_alpha);
    assert_eq!(reg.textures[0].avg_rgb, None);
    assert!(reg.textures[0].residency.is_none());
    assert_eq!(reg.get_by_path("chair.dds"), Some(0));
}

#[test]
fn a_released_slot_is_never_given_to_another_key() {
    let mut reg = make_registry_for_overflow_test(16, 0);
    reg.queue_or_hit("chair.dds", vec![0; 128], 3).unwrap();
    assert!(reg.release_ref(0));
    for (path, clamp) in [("table.dds", 3), ("chair.dds", 0)] {
        let outcome = reg.queue_or_hit(path, vec![0; 128], clamp).unwrap();
        assert_ne!(outcome.handle(), 0, "{path} clamp {clamp} took chair's slot");
    }
    assert_eq!(reg.textures[0].ref_count, 0);
}

/// The soak's shape: the same cells loaded and unloaded over and over.
#[test]
fn repeated_load_and_unload_keeps_the_slot_count_bounded() {
    let mut reg = make_registry_for_overflow_test(8, 0);
    let cell = ["a.dds", "b.dds", "c.dds", "d.dds", "e.dds", "f.dds"];
    for cycle in 0..100 {
        let held: Vec<TextureHandle> = cell
            .iter()
            .map(|path| {
                reg.queue_or_hit(path, vec![0; 128], 3)
                    .unwrap_or_else(|e| panic!("cycle {cycle}, {path}: {e}"))
                    .handle()
            })
            .collect();
        assert_eq!(held, [0, 1, 2, 3, 4, 5], "cycle {cycle}");
        assert_eq!(reg.release_refs_batch(&held).len(), cell.len());
    }
    assert_eq!(reg.textures.len(), cell.len());
}

/// A menu canvas reopens into its own slot; two open at once never share one.
#[test]
fn keyed_rgba_slots_are_reused_only_after_release() {
    let mut reg = make_registry_for_overflow_test(16, 0);
    let key = || Some("rgba:menus\\loading_menu.xml".to_string());
    let held_entry = || TextureEntry {
        texture: None,
        pending_destroy: VecDeque::new(),
        ref_count: 1,
        view_kind: TextureViewKind::D2,
        has_alpha: false,
        avg_rgb: None,
        residency: None,
    };

    let (first, record) = reg.claim_rgba_slot(key()).unwrap();
    assert_eq!((first, record.as_deref()), (0, key().as_deref()));
    reg.install_key_slot(record.unwrap(), first, held_entry());

    // Still held: a second canvas gets its own slot and takes over nothing.
    let (second, record) = reg.claim_rgba_slot(key()).unwrap();
    assert_eq!((second, record), (1, None));
    reg.textures.push(held_entry());

    assert!(reg.release_ref(first));
    let (again, record) = reg.claim_rgba_slot(key()).unwrap();
    assert_eq!(again, first);
    reg.install_key_slot(record.unwrap(), again, held_entry());
    assert_eq!(reg.textures.len(), 2);
    assert_eq!(reg.textures[0].ref_count, 1);

    // No key: always a new slot.
    assert_eq!(reg.claim_rgba_slot(None).unwrap(), (2, None));
}

/// A full array refuses a new key, not one that already owns a slot.
#[test]
fn a_full_array_still_reloads_its_own_keys() {
    let mut reg = make_registry_for_overflow_test(1, 0);
    reg.queue_or_hit("chair.dds", vec![0; 128], 3).unwrap();
    assert!(reg.release_ref(0));
    assert!(reg.queue_or_hit("table.dds", vec![0; 128], 3).is_err());
    assert!(matches!(
        reg.queue_or_hit("chair.dds", vec![0; 128], 3),
        Ok(EnqueueOutcome::Reserved(0))
    ));
}

// ── #4879 — cancelled streaming applies must not orphan queued uploads ──

/// Production text for the registry files: unlike the `source_scan`
/// helper's `\n#[cfg(test)]\nmod ` marker, `mod.rs` declares its test
/// modules via `#[path]` and `upload.rs` has none, so a plain split is
/// the honest cut here.
fn registry_production_text(src: &str) -> &str {
    src.split("#[cfg(test)]").next().unwrap()
}

/// A reservation released before its flush (the `ExteriorCellApplyJob::cancel`
/// → `unload_cell` → `drop_textures` path) must drop its queued
/// `PendingDdsUpload` with it. The issue's requested pin: `queue_or_hit` →
/// `release_ref` → the queue no longer names the handle. Without the purge,
/// the next flush installs a texture onto a `ref_count == 0` slot that no
/// future release can free — a session-long GPU leak invisible to
/// `live_slot_count`.
#[test]
fn release_ref_purges_the_freed_handles_queued_dds_upload() {
    let mut reg = make_registry_for_overflow_test(16, 0);
    let outcome = reg
        .queue_or_hit("textures/leaves01.dds", vec![0u8; 64], 3)
        .expect("fresh reserve");
    let handle = outcome.handle();
    assert_eq!(reg.pending_dds_uploads.len(), 1);
    assert_eq!(reg.pending_dds_uploads[0].handle, handle);
    assert_eq!(reg.textures[handle as usize].ref_count, 1);

    assert!(reg.release_ref(handle), "single holder releases freely");
    assert!(
        reg.pending_dds_uploads.is_empty(),
        "the queued upload must go with its released reservation"
    );
    assert_eq!(reg.textures[handle as usize].ref_count, 0);
}

/// Batch variant: only the freed handles' uploads are purged; a handle that
/// still holds references keeps its queued upload.
#[test]
fn release_refs_batch_purges_only_freed_handles_queued_dds_uploads() {
    let mut reg = make_registry_for_overflow_test(16, 0);
    let mut handles = Vec::new();
    for path in ["a.dds", "b.dds", "c.dds"] {
        let outcome = reg.queue_or_hit(path, vec![0u8; 64], 3).unwrap();
        handles.push(outcome.handle());
        // A second holder on the middle entry so its release lands at 1.
        if path == "b.dds" {
            let hit = reg.queue_or_hit(path, vec![0u8; 64], 3).unwrap();
            assert!(matches!(hit, EnqueueOutcome::Hit(_)));
        }
    }
    assert_eq!(reg.pending_dds_uploads.len(), 3);

    let freed = reg.release_refs_batch(&[handles[0], handles[1]]);
    assert_eq!(
        freed,
        vec![handles[0]],
        "only the zero-crossing handle is freed; handles[1] still holds one ref"
    );
    let queued: std::collections::HashSet<u32> = reg
        .pending_dds_uploads
        .iter()
        .map(|u| u.handle)
        .collect();
    assert!(!queued.contains(&handles[0]), "freed handle purged");
    assert!(
        queued.contains(&handles[1]),
        "partially released handle (2→1) keeps its queued upload"
    );
    assert!(queued.contains(&handles[2]), "untouched handle keeps its upload");
}

/// The flush-side skip is the second line of defence (the purge above runs
/// at release time; this re-checks at install time). It cannot run without
/// a device, so pin it source-level: the guard must precede the parse and
/// the `record_dds_upload` call inside `flush_upload_batch`'s record loop.
#[test]
fn flush_upload_batch_skips_released_slots_before_parsing_or_staging() {
    // Raw source, no cut: upload.rs's only `#[cfg(test)]` item is the
    // test-only `queue_or_hit` constructor, and none of the markers below
    // appear inside it.
    let src = include_str!("texture_registry/upload.rs");
    let batch = src
        .split("fn flush_upload_batch(")
        .nth(1)
        .expect("flush_upload_batch present");
    let loop_start = batch
        .find("for (index, upload) in pending.iter().enumerate() {")
        .expect("record loop present");
    let guard = batch[loop_start..]
        .find("entry.ref_count == 0")
        .expect("#4879 released-slot guard must exist in the record loop");
    let parse = batch[loop_start..]
        .find("parse_dds_with_color_space(")
        .expect("parse call present");
    let record = batch[loop_start..]
        .find("record_dds_upload(")
        .expect("record call present");
    // M39 — the residency-change arm stages too, so the skip precedes it.
    let change = batch[loop_start..]
        .find("record_dds_residency_change(")
        .expect("residency-change record call present");
    assert!(
        guard < parse && guard < record && guard < change,
        "the ref_count == 0 skip must fire before any parse or staging work"
    );
}

/// `update_rgba`'s extent-change arm used to quietly revive a released
/// entry (texture back to `Some`, bindless slot re-armed, nothing left to
/// ever release it). It must refuse instead; pinned source-level because
/// the full call needs a device.
#[test]
fn update_rgba_refuses_released_slots_rather_than_reviving() {
    let src = registry_production_text(include_str!("texture_registry/mod.rs"));
    let update = src
        .split("pub fn update_rgba(")
        .nth(1)
        .expect("update_rgba present")
        .split("pub fn write_rgba_inplace(")
        .next()
        .unwrap();
    let guard = update
        .find("ref_count == 0")
        .expect("update_rgba must refuse ref_count == 0 (#4879)");
    let fast_path = update
        .find("entry.texture.as_ref().is_some_and(")
        .expect("extent fast-path present");
    let swap = update
        .find("entry.texture.replace(")
        .expect("extent-change swap present");
    assert!(
        guard < fast_path && guard < swap,
        "the refusal must precede both the fast path and the revive-capable swap"
    );
}

/// #4886 — `recreate_descriptor_sets` must be transactional: the
/// replacement pool and sets are allocated BEFORE the old pool is
/// destroyed. Destroy-first left `self.descriptor_pool` naming a destroyed
/// pool on an allocation failure, which the #2156 `set_upscaler_mode`
/// rollback (re-entering via `recreate_swapchain`) and a fatal resize
/// failure's `TextureRegistry::destroy` would each destroy again. The
/// failure path needs fault injection on a live device, so — matching the
/// #2915 TLAS-scratch precedent — the ordering is pinned at the source
/// level.
#[test]
fn recreate_descriptor_sets_allocates_the_replacement_before_the_old_pool_dies() {
    let src = registry_production_text(include_str!("texture_registry/descriptors.rs"));
    let from = src
        .find("pub fn recreate_descriptor_sets(")
        .expect("recreate_descriptor_sets present");
    let body = &src[from..from + src[from..].find("\n    }\n").expect("fn end")];

    let create_pool = body
        .find("create_descriptor_pool(")
        .expect("the replacement pool must be created");
    let alloc_sets = body
        .find("allocate_descriptor_sets(")
        .expect("the replacement sets must be allocated");
    // The one destroy of the OLD pool: must reference the member (not the
    // local `new_pool` the error arm destroys) and follow both creates.
    let retire_old = body
        .find("destroy_descriptor_pool(self.descriptor_pool")
        .expect("the old pool must still be retired");
    assert!(
        create_pool < alloc_sets && alloc_sets < retire_old,
        "the replacement pool + sets must exist before the old pool is destroyed — \
         a failure after the destroy strands a dead handle the rollback and \
         destroy() would destroy again (#4886)"
    );
    // The allocate error arm must clean up only what THIS call created —
    // destroying the local `new_pool`, never the still-live member — and
    // must sit between the allocate and the retire so no path destroys the
    // old pool twice.
    if let Some(err_arm_destroy) = body.find("destroy_descriptor_pool(new_pool") {
        assert!(
            alloc_sets < err_arm_destroy && err_arm_destroy < retire_old,
            "the allocate error arm may destroy only the local replacement pool, \
             before the old pool is ever touched (#4886)"
        );
    }
    // And the member must be committed only after the retire, so no early
    // return can leave it naming the destroyed old pool.
    let commit = body
        .find("self.descriptor_pool = new_pool;")
        .expect("the member must be committed to the replacement");
    assert!(
        retire_old < commit,
        "self.descriptor_pool must not name the replacement before the old \
         pool is destroyed (#4886)"
    );

    // #5207 — the replacement samplers must be the LAST fallible step.
    // Created before the pool they were a local `Option<[vk::Sampler; 4]>`
    // with no Drop, so the pool/set failure arms leaked all four handles
    // (four more per #2156 rollback retry). Here their creation sits after
    // the set allocation, and their own error arm frees the pool+sets it
    // created, so every failure path still leaves nothing behind.
    let create_samplers = body
        .find("create_material_samplers(")
        .expect("the replacement samplers must still be created");
    assert!(
        alloc_sets < create_samplers,
        "create_material_samplers must run after allocate_descriptor_sets — \
         otherwise a pool/set failure leaks the four sampler handles (#5207)"
    );
    let sampler_err_arm = body[create_samplers..]
        .find("destroy_descriptor_pool(new_pool")
        .expect("the sampler-creation error arm must free the new pool");
    assert!(
        sampler_err_arm < body[create_samplers..]
            .find("destroy_descriptor_pool(self.descriptor_pool")
            .expect("the old pool retire must still follow"),
        "the sampler error arm must clean up before the old pool is touched (#5207)"
    );
}

// ── #4885 — `texture: None` slots must be rewritten on resize ──

/// A freshly recreated set starts with EVERY element unwritten, and a
/// `texture: None` slot is still sampled by live draws (reserved-unflushed
/// #881, dead-after-failed-flush #1922 which stays a cache-hit target,
/// dropped #372). The rewrite planner must give those slots a
/// dimension-matched fallback redirect — not skip them.
#[test]
fn none_d2_slot_is_planned_as_a_checkerboard_fallback_rewrite() {
    let mut reg = make_registry_for_overflow_test(16, 0);
    // Slot 0 = the fallback shape (ref-pinned like `set_fallback` does);
    // slot 1 = a reserved-but-unflushed D2 slot.
    reg.textures.push(TextureEntry {
        texture: None,
        pending_destroy: VecDeque::new(),
        ref_count: u32::MAX,
        view_kind: TextureViewKind::D2,
        has_alpha: false,
        avg_rgb: None,
        residency: None,
    });
    reg.fallback_handle = 0;
    reg.textures.push(TextureEntry {
        texture: None,
        pending_destroy: VecDeque::new(),
        ref_count: 1,
        view_kind: TextureViewKind::D2,
        has_alpha: false,
        avg_rgb: None,
        residency: None,
    });
    assert_eq!(
        reg.slot_rewrite(1),
        Some(SlotRewrite::Fallback {
            binding: 0,
            source: 0,
        }),
        "a reserved/dropped D2 slot must redirect through binding 0 to the \
         checkerboard fallback, exactly as drop_released_texture does (#4885)"
    );
}

/// Cube slots redirect through binding 1 — but only on a registry that has
/// its cube fallback (`set_cube_fallback`; the engine registers one at init,
/// #6624). Without one there is no cube view to donate, matching
/// `drop_released_texture`'s `cube_fallback_handle` filter.
#[test]
fn none_cube_slot_redirects_through_binding_1_only_when_a_cube_fallback_exists() {
    let mut reg = make_registry_for_overflow_test(16, 0);
    reg.textures.push(TextureEntry {
        texture: None,
        pending_destroy: VecDeque::new(),
        ref_count: 1,
        view_kind: TextureViewKind::Cube,
        has_alpha: false,
        avg_rgb: None,
        residency: None,
    });
    assert_eq!(
        reg.slot_rewrite(0),
        None,
        "no cube fallback pinned yet — nothing to donate a cube view (#4885)"
    );

    // Register slot 1 as the cube fallback (`set_cube_fallback`). Slot 0's
    // plan must now redirect to it.
    reg.textures.push(TextureEntry {
        texture: None,
        pending_destroy: VecDeque::new(),
        ref_count: u32::MAX,
        view_kind: TextureViewKind::Cube,
        has_alpha: false,
        avg_rgb: None,
        residency: None,
    });
    reg.cube_fallback_handle = Some(1);
    assert_eq!(
        reg.slot_rewrite(0),
        Some(SlotRewrite::Fallback {
            binding: 1,
            source: 1,
        }),
        "a cube slot must redirect through binding 1 to the pinned cube \
         fallback (#4885)"
    );
}

/// #6624 — a freshly reserved CUBE slot is pointed at the cube fallback, as a
/// reserved 2D slot is at the checkerboard, before `enqueue_dds_for_view`
/// returns: the reserve-then-flush window spans frames on a yielded cell load,
/// and `triangle.frag` samples the cube whenever `envMapIndex != 0`. The
/// decision is the one `enqueue_dds_for_view` applies (`reserved_slot_fallback`).
#[test]
fn a_reserved_cube_slot_is_redirected_to_the_cube_fallback() {
    let mut reg = make_registry_for_overflow_test(16, 0);
    let slot = |view_kind, ref_count| TextureEntry {
        texture: None,
        pending_destroy: VecDeque::new(),
        ref_count,
        view_kind,
        has_alpha: false,
        avg_rgb: None,
        residency: None,
    };
    reg.textures.push(slot(TextureViewKind::D2, u32::MAX)); // 0: checkerboard
    reg.textures.push(slot(TextureViewKind::D2, u32::MAX)); // 1: neutral
    reg.textures.push(slot(TextureViewKind::Cube, u32::MAX)); // 2: cube fallback
    reg.fallback_handle = 0;
    reg.neutral_fallback_handle = 1;
    reg.cube_fallback_handle = Some(2);

    let outcome = reg
        .queue_or_hit_for_view(
            "textures/cubemaps/env.dds",
            vec![0u8; 64],
            3,
            DdsView { view_kind: TextureViewKind::Cube, color_space: TextureColorSpace::Srgb, has_alpha: false, generation: 0 },
        )
        .unwrap();
    assert!(matches!(outcome, EnqueueOutcome::Reserved(3)));
    assert_eq!(
        reg.reserved_slot_fallback(TextureViewKind::Cube),
        Some(SlotRewrite::Fallback { binding: 1, source: 2 }),
        "a reserved cube slot redirects through binding 1 to the cube fallback"
    );
    assert_eq!(
        reg.reserved_slot_fallback(TextureViewKind::D2),
        Some(SlotRewrite::Fallback { binding: 0, source: 0 }),
        "a reserved 2D slot still redirects through binding 0 to the checkerboard"
    );
}

/// #6624 — `enqueue_dds_for_view` must apply that redirect for EVERY view
/// kind: it was gated on `TextureViewKind::D2`, which left a reserved cube
/// slot's binding-1 descriptor unwritten until the flush. A source scan (the
/// function needs a device) so the gate cannot come back.
#[test]
fn enqueue_applies_the_reserved_slot_redirect_for_every_view_kind() {
    let production = crate::source_scan::production_text_or_whole(include_str!("texture_registry/upload.rs"));
    let start = production.find("fn enqueue_dds_for_view(").expect("enqueue_dds_for_view");
    let body = &production[start..production[start..].find("\n    }\n").map_or(production.len(), |e| start + e)];
    assert!(body.contains("self.reserved_slot_fallback(view_kind)"), "{body}");
    assert!(
        !body.contains("view_kind == TextureViewKind::D2"),
        "the reserved-slot redirect must not be D2-only (#6624)"
    );
}

/// An out-of-range handle has no slot to rewrite — the planner is total
/// over the registry like `handle_has_alpha` (#3682), never panicking.
#[test]
fn slot_rewrite_is_none_out_of_range() {
    let reg = make_registry_for_overflow_test(16, 0);
    assert_eq!(reg.slot_rewrite(0), None);
}

/// The enqueue side of the same contract: `queue_or_hit_for_view` must
/// retain the requested view kind on the reserved entry, or the resize
/// planner above cannot know which binding the slot redirects through.
#[test]
fn reserved_slots_retain_their_view_kind() {
    let mut reg = make_registry_for_overflow_test(16, 0);
    let outcome = reg
        .queue_or_hit_for_view(
            "textures/env.dds",
            vec![0u8; 64],
            3,
            DdsView { view_kind: TextureViewKind::Cube, color_space: TextureColorSpace::Srgb, has_alpha: false, generation: 0 },
        )
        .unwrap();
    assert_eq!(
        reg.textures[outcome.handle() as usize].view_kind,
        TextureViewKind::Cube,
        "the reservation must remember it is a cube slot (#4885)"
    );
}

/// #3682 — `handle_has_alpha` moved from a `HashMap<TextureHandle, bool>`
/// probe to a direct `Vec` index on `TextureEntry`. Pin both halves of the
/// contract the old map's `.get(&handle).copied().unwrap_or(false)`
/// carried: a seeded in-range handle reads its stored flag, and a handle
/// past the end of `textures` reads `false` rather than panicking (the
/// map's "absent key" case had no in-range/out-of-range distinction; the
/// `Vec` version must still cover both without indexing out of bounds).
#[test]
fn handle_has_alpha_reads_the_seeded_flag_and_defaults_false_out_of_range() {
    let mut reg = make_registry_for_overflow_test(16, 0);
    reg.textures.push(TextureEntry {
        texture: None,
        pending_destroy: VecDeque::new(),
        ref_count: 1,
        view_kind: TextureViewKind::D2,
        has_alpha: true,
        avg_rgb: None,
        residency: None,
    });
    assert!(reg.handle_has_alpha(0));
    assert!(
        !reg.handle_has_alpha(1),
        "an out-of-range handle must read false, not panic"
    );
}

/// #3682 — same move, same contract, for `handle_avg_rgb`.
#[test]
fn handle_avg_rgb_reads_the_seeded_value_and_is_none_out_of_range() {
    let mut reg = make_registry_for_overflow_test(16, 0);
    reg.textures.push(TextureEntry {
        texture: None,
        pending_destroy: VecDeque::new(),
        ref_count: 1,
        view_kind: TextureViewKind::D2,
        has_alpha: false,
        avg_rgb: Some([0.25, 0.5, 0.75]),
        residency: None,
    });
    assert_eq!(reg.handle_avg_rgb(0), Some([0.25, 0.5, 0.75]));
    assert_eq!(
        reg.handle_avg_rgb(1),
        None,
        "an out-of-range handle must read None, not panic"
    );
}

#[test]
fn release_ref_on_zero_refcount_warns_and_bails() {
    // Double-free guard: returns false without underflowing.
    let mut reg = make_registry_with_entry("chair.dds", 0);
    assert!(!reg.release_ref(1));
    assert_eq!(reg.textures[1].ref_count, 0);
}

#[test]
fn release_ref_on_unknown_handle_is_noop() {
    let mut reg = make_registry_with_entry("chair.dds", 1);
    assert!(!reg.release_ref(99));
    assert_eq!(
        reg.textures[1].ref_count, 1,
        "unrelated handles must not be touched"
    );
}

#[test]
fn fallback_refcount_sticky() {
    // Fallback handle is process-wide and must never underflow
    // from stray drops. `u32::MAX` gives plenty of headroom.
    let reg = make_registry_with_entry("chair.dds", 1);
    assert_eq!(reg.textures[0].ref_count, u32::MAX);
}

// ── #92 pending descriptor-write queue mechanics ────────────────

/// Regression for #92 — a descriptor update against the current
/// recording slot must NOT be pushed to the pending queue (the
/// current slot is written immediately); every OTHER slot must
/// receive a queued write so the caller can flush it safely after
/// that slot's fence signals.
#[test]
fn pending_write_records_on_other_slots_only() {
    let mut reg = make_registry_for_overflow_test(16, 0);
    reg.current_slot = 0;
    let image_view = vk::ImageView::null();
    let sampler = vk::Sampler::null();

    reg.record_pending_writes_for_other_slots(7, 0, image_view, sampler, 0);

    // Current slot (0): empty.
    assert_eq!(reg.pending_set_writes[0].len(), 0);
    // Other slot (1): received the deferred write.
    assert_eq!(reg.pending_set_writes[1].len(), 1);
    assert_eq!(reg.pending_set_writes[1][0].handle, 7);
    assert_eq!(reg.pending_set_writes[1][0].binding, 0);
}

/// Swapping the current slot flips which queue receives deferred
/// writes — the one previously "current" now accumulates pending
/// updates, matching the guarantee `begin_frame` relies on when
/// the caller ticks to a new slot.
#[test]
fn pending_write_current_slot_change_flips_deferred_target() {
    let mut reg = make_registry_for_overflow_test(16, 0);
    reg.current_slot = 0;
    reg.record_pending_writes_for_other_slots(1, 0, vk::ImageView::null(), vk::Sampler::null(), 0);
    assert_eq!(reg.pending_set_writes[0].len(), 0);
    assert_eq!(reg.pending_set_writes[1].len(), 1);

    // Flip to slot 1 as the new current slot (begin_frame would
    // do this after the caller waits on slot 1's fence). A
    // subsequent write now queues on slot 0 instead.
    reg.current_slot = 1;
    reg.record_pending_writes_for_other_slots(2, 0, vk::ImageView::null(), vk::Sampler::null(), 0);
    assert_eq!(reg.pending_set_writes[0].len(), 1);
    assert_eq!(reg.pending_set_writes[0][0].handle, 2);
    // Slot 1's queue is untouched by this call (handle 2 didn't
    // land there) — it still holds the original handle 1 from
    // before the flip.
    assert_eq!(reg.pending_set_writes[1].len(), 1);
    assert_eq!(reg.pending_set_writes[1][0].handle, 1);
}

/// Multiple writes accumulate in deferred slots — each one must
/// be replayed on flush, in authoring order. Guards against a
/// "last-write-wins" regression.
#[test]
fn pending_writes_accumulate_and_preserve_order() {
    let mut reg = make_registry_for_overflow_test(16, 0);
    reg.current_slot = 0;
    for handle in [3, 7, 11, 4] {
        reg.record_pending_writes_for_other_slots(
            handle,
            0,
            vk::ImageView::null(),
            vk::Sampler::null(),
            0,
        );
    }
    let deferred = &reg.pending_set_writes[1];
    assert_eq!(deferred.len(), 4);
    assert_eq!(
        deferred.iter().map(|w| w.handle).collect::<Vec<_>>(),
        vec![3, 7, 11, 4],
    );
}

/// `recreate_descriptor_sets` allocates fresh `VkDescriptorSet`
/// handles, so every pending write queued against the old sets
/// is invalid. Verify the queue is cleared as part of the
/// recreate-path contract (#92 — stale handles must not flow
/// into a fresh set in `flush_pending_set_writes`).
#[test]
fn pending_writes_cleared_by_recreate_semantics() {
    let mut reg = make_registry_for_overflow_test(16, 0);
    reg.current_slot = 0;
    reg.record_pending_writes_for_other_slots(5, 0, vk::ImageView::null(), vk::Sampler::null(), 0);
    assert!(!reg.pending_set_writes[1].is_empty());

    // Simulate the `recreate_descriptor_sets` queue-clear step
    // directly (the Vulkan side needs a real device, out of
    // scope here).
    for queue in &mut reg.pending_set_writes {
        queue.clear();
    }
    assert!(reg.pending_set_writes.iter().all(|q| q.is_empty()));
}

// ── #2715 (CONC-D7-UI-01) fence-confirmed-idle write gating ─────

/// Regression for #2715: `begin_frame`'s contract is that the caller
/// already waited on `slot`'s fence — that's what `fence_confirmed_idle_slot`
/// is meant to record. `note_frame_submitted` must clear it again once a
/// new command buffer is pending against that slot, so a later write
/// outside the fence-confirmed window (e.g. the UI overlay's texture
/// upload, which runs before its iteration's `draw_frame`) can't take the
/// immediate-write fast path against a slot that's actually still pending.
#[test]
fn fence_confirmed_idle_slot_tracks_wait_and_submit() {
    let mut reg = make_registry_for_overflow_test(16, 0);
    assert_eq!(
        reg.fence_confirmed_idle_slot, None,
        "nothing is known-idle before the first fence wait"
    );

    // `begin_frame`'s device-touching half (flush_pending_set_writes) is
    // a no-op when the slot's queue is empty, so the idle-tracking half
    // is exercised directly here rather than through begin_frame (which
    // needs a real ash::Device).
    reg.current_slot = 0;
    reg.fence_confirmed_idle_slot = Some(0);
    assert_eq!(reg.fence_confirmed_idle_slot, Some(0));

    // `queue_submit` for slot 0 succeeded — slot 0 now has a pending
    // command buffer again, so it must no longer read as confirmed-idle.
    reg.note_frame_submitted(0);
    assert_eq!(
        reg.fence_confirmed_idle_slot, None,
        "note_frame_submitted must clear the idle mark for the slot that \
         was just submitted (#2715)"
    );

    // Submitting a DIFFERENT slot than the one currently marked idle must
    // not clear the mark — only the fence wait for THAT slot invalidates
    // it, and this scenario shouldn't arise in practice (begin_frame
    // always re-marks before submit), but the method must stay precise.
    reg.fence_confirmed_idle_slot = Some(1);
    reg.note_frame_submitted(0);
    assert_eq!(
        reg.fence_confirmed_idle_slot,
        Some(1),
        "note_frame_submitted(0) must not clear a mark held by a \
         different slot"
    );
}

/// Regression for #2715: when `current_slot` is NOT fence-confirmed idle
/// (the state `apply_descriptor_write` is in when called before that
/// iteration's `draw_frame`/fence-wait — e.g. the UI overlay's texture
/// upload), the write must queue for EVERY slot, `current_slot` included
/// — not just the "other" slots `record_pending_writes_for_other_slots`
/// targets. Otherwise the payload never reaches `current_slot`'s
/// descriptor set at all once it's later confirmed idle by a future
/// `begin_frame`, since only `flush_pending_set_writes` — driven by the
/// pending queue — applies it then.
#[test]
fn write_queues_for_current_slot_too_when_not_fence_confirmed_idle() {
    let mut reg = make_registry_for_overflow_test(16, 0);
    reg.current_slot = 0;
    reg.fence_confirmed_idle_slot = None; // not yet confirmed for ANY slot

    reg.record_pending_write_for_all_slots(9, 0, vk::ImageView::null(), vk::Sampler::null(), 0);

    assert_eq!(
        reg.pending_set_writes[0].len(),
        1,
        "current_slot (0) must ALSO receive the queued write when it \
         isn't fence-confirmed idle (#2715) — unlike \
         record_pending_writes_for_other_slots, which deliberately skips it"
    );
    assert_eq!(reg.pending_set_writes[0][0].handle, 9);
    assert_eq!(reg.pending_set_writes[1].len(), 1);
    assert_eq!(reg.pending_set_writes[1][0].handle, 9);
}

/// Sibling case: `current_slot` fence-confirmed idle for a DIFFERENT slot
/// than the one currently recording still must not take the
/// immediate-write fast path — `apply_descriptor_write`'s guard compares
/// against `current_slot` specifically, not "any slot is idle".
#[test]
fn stale_idle_mark_for_a_different_slot_does_not_authorize_immediate_write() {
    let mut reg = make_registry_for_overflow_test(16, 0);
    reg.current_slot = 0;
    reg.fence_confirmed_idle_slot = Some(1); // slot 1 was confirmed, not 0

    assert_ne!(
        reg.fence_confirmed_idle_slot,
        Some(reg.current_slot),
        "the guard `apply_descriptor_write` checks (fence_confirmed_idle_slot \
         == Some(current_slot)) must be false here, or the fix's central \
         invariant is broken"
    );
}

// ── #881 pending DDS upload queue mechanics ────────────────────

/// Regression for #881 / CELL-PERF-03: the queueing core
/// (`queue_or_hit`) reserves a fresh bindless slot on cache miss
/// and pushes the upload onto the queue. The slot's `texture`
/// stays `None` until `flush_pending_uploads` populates it; the
/// queue mechanics — slot reservation, refcount = 1, path_map
/// entry, queue length — are exercisable without an
/// `ash::Device`. The fallback descriptor redirect on top of this
/// (in `enqueue_dds_with_clamp_and_color_space`) is gated on the fallback
/// entry's `texture` being `Some` — it's a no-op in production
/// when the fallback is uninitialised, so the queueing core is
/// what actually drives behaviour.
#[test]
fn enqueue_reserves_slot_and_queues_upload_on_miss() {
    let mut reg = make_registry_with_entry("placeholder.dds", 1);
    // Pre-state: 2 entries (fallback + the seeded `placeholder.dds`).
    assert_eq!(reg.textures.len(), 2);
    assert_eq!(reg.pending_dds_upload_count(), 0);

    // Miss path: `chair.dds` not in path_map → reserves slot 2.
    let bytes = vec![0u8; 128];
    let outcome = reg
        .queue_or_hit("chair.dds", bytes, 3)
        .expect("enqueue must succeed under non-overflow fixture");
    assert!(matches!(outcome, EnqueueOutcome::Reserved(2)));
    assert_eq!(reg.textures.len(), 3, "slot was pushed");
    assert!(
        reg.textures[2].texture.is_none(),
        "queued slot has no GPU image yet — flush populates it",
    );
    assert_eq!(
        reg.textures[2].ref_count, 1,
        "fresh enqueue starts at refcount 1 — symmetric with sync load_dds",
    );
    assert!(
        reg.path_map.contains_key("textures/chair.dds|3"),
        "path_map must point at the new handle so a sibling enqueue dedupes",
    );
    assert_eq!(reg.pending_dds_upload_count(), 1);
}

/// #4197 — the cell loader's yield trigger reads the queued byte total, so it
/// must sum exactly what a flush would stage from, and a cache hit (which
/// queues nothing) must not count.
#[test]
fn pending_dds_upload_bytes_sums_the_queue_and_ignores_cache_hits() {
    let mut reg = make_registry_with_entry("chair.dds", 1);
    assert_eq!(reg.pending_dds_upload_bytes(), 0);

    reg.queue_or_hit("table.dds", vec![0u8; 1000], 3).unwrap();
    reg.queue_or_hit("lamp.dds", vec![0u8; 24], 3).unwrap();
    assert_eq!(reg.pending_dds_upload_bytes(), 1024);

    reg.queue_or_hit("chair.dds", vec![0u8; 4096], 3).unwrap();
    assert_eq!(
        reg.pending_dds_upload_bytes(),
        1024,
        "a cache hit queues no upload, so it adds no bytes"
    );
}

/// #4835 (REN-D5-2026-09-24-02) — the queue is priced by what a flush stages,
/// not by file length. A 16/24-bpp `DDPF_RGB` file is CPU-expanded to
/// R8G8B8A8 at flush, so its staging buffer is up to twice the file; weighing
/// it at `dds_bytes.len()` let the queue exceed the bound #4197's sub-batching
/// exists to keep. Both consumers — the yield trigger's total and the flush's
/// batch budget — read the same `staged_bytes`.
#[test]
fn queued_16bpp_dds_is_priced_at_its_expanded_size() {
    use super::upload::{queued_upload_sizes, upload_batch_ranges};
    use crate::vulkan::dds::tests::make_rgb_header;

    let mut reg = make_registry_with_entry("chair.dds", 1);
    // 64x64 at 16 bpp: 8,192 source bytes that stage 16,384 expanded ones.
    let font = |seed: u8| {
        make_rgb_header(
            64,
            64,
            16,
            [0x7C00, 0x03E0, 0x001F, 0x8000],
            &vec![seed; 64 * 64 * 2],
        )
    };
    let file_len = font(0).len() as u64;
    reg.queue_or_hit("font_a.dds", font(1), 3).unwrap();
    reg.queue_or_hit("font_b.dds", font(2), 3).unwrap();

    let staged = 64 * 64 * 4;
    assert_eq!(
        queued_upload_sizes(&reg.pending_dds_uploads),
        vec![staged, staged],
        "each queued upload is priced at the expanded size, not its file length"
    );
    assert_eq!(reg.pending_dds_upload_bytes(), 2 * staged);

    // The scenario the bound exists for: a budget both files fit under by
    // FILE length but not by STAGED size must split into two submits. Priced
    // by file length (the pre-fix behaviour) they shared one.
    let budget = 20_000;
    assert!(
        2 * file_len <= budget,
        "premise: the file lengths alone fit"
    );
    assert_eq!(
        upload_batch_ranges(&queued_upload_sizes(&reg.pending_dds_uploads), budget),
        vec![0..1, 1..2]
    );
}

/// Repeat enqueue of the same `(path, clamp_mode)` pair must hit
/// the path_map and bump the refcount instead of reserving a
/// second slot — the cache-hit shape is the SAME as
/// `acquire_by_path_with_clamp`.
#[test]
fn enqueue_cache_hit_bumps_refcount_no_queue_growth() {
    let mut reg = make_registry_with_entry("chair.dds", 1);
    // The seeded fixture entry sits at handle 1.
    let outcome = reg
        .queue_or_hit("chair.dds", vec![0u8; 8], 3)
        .expect("cache hit must not allocate");
    assert!(
        matches!(outcome, EnqueueOutcome::Hit(1)),
        "cache hit returns the existing handle without queueing",
    );
    assert_eq!(reg.textures[1].ref_count, 2, "refcount bumped");
    assert_eq!(
        reg.pending_dds_upload_count(),
        0,
        "cache hit must NOT enqueue (no upload work to do)",
    );
}

/// 100 distinct DDS files queue 100 pending uploads — the count
/// is the number of `with_one_time_commands` calls
/// `flush_pending_uploads` collapses into ONE submit. This is the
/// invariant the audit's ~50–100 ms cell-load stall reduction
/// depends on. Pre-#881 each enqueue would have paid its own
/// fence-wait inline.
#[test]
fn one_hundred_uploads_queue_to_one_flush_batch() {
    let mut reg = make_registry_with_entry("placeholder.dds", 1);
    // Pad max_textures up to comfortably hold the test load.
    reg.max_textures = 256;

    for i in 0..100u32 {
        let path = format!("clutter_{i:03}.dds");
        let _ = reg
            .queue_or_hit(&path, vec![0u8; 64], 3)
            .expect("enqueue under non-overflow fixture must succeed");
    }
    assert_eq!(
        reg.pending_dds_upload_count(),
        100,
        "all 100 distinct paths must queue (the cell-load batched-flush invariant)",
    );
    // Sibling: 100 fresh slots reserved, all with `texture: None`.
    assert_eq!(reg.textures.len(), 102, "fallback + seed + 100 queued");
    for entry in &reg.textures[2..102] {
        assert!(entry.texture.is_none());
        assert_eq!(entry.ref_count, 1);
    }
}

/// Sibling: `queue_or_hit` rejects when the bindless array is at
/// the max bound. Mirrors the existing `slot_rejected_at_exact_bound`
/// guard for the synchronous `load_dds_with_clamp` path. Without
/// the rejection, an enqueue would push past the bindless array
/// limit and corrupt descriptor state once the flush ran.
#[test]
fn enqueue_rejects_when_bindless_array_full() {
    let mut reg = make_registry_with_entry("placeholder.dds", 1);
    reg.max_textures = 2; // exact size the fixture has occupied.
    let err = reg
        .queue_or_hit("chair.dds", vec![0u8; 16], 3)
        .expect_err("full registry must refuse enqueue");
    let msg = format!("{err}");
    assert!(
        msg.contains("TextureRegistry is full"),
        "unexpected error: {msg}",
    );
    assert_eq!(
        reg.pending_dds_upload_count(),
        0,
        "queue must stay empty on rejection"
    );
}

/// #5053 — `has_any_view_of_path` reconstructs the 16 keyed-path variants by
/// rewriting the suffix in one reused buffer instead of building 16 Strings.
/// This pins the reconstruction against the authoritative builder: for every
/// (clamp, view-kind, colour-space) combination, a view inserted under the
/// builder's key must be found — a suffix grammar drift would miss resident
/// textures and double-prefetch their bytes.
#[test]
fn has_any_view_of_path_finds_every_key_variant() {
    for clamp_mode in 0..=3u8 {
        for view_kind in [TextureViewKind::D2, TextureViewKind::Cube] {
            for color_space in [TextureColorSpace::Srgb, TextureColorSpace::Linear] {
                // Slot 1 is held; only a key with a holder counts.
                let mut reg = make_registry_with_entry("seed.dds", 1);
                reg.path_map.insert(
                    texture_keyed_path_with_color_space(
                        "shared.dds",
                        clamp_mode,
                        view_kind,
                        color_space,
                    ),
                    1,
                );
                assert!(
                    reg.has_any_view_of_path(r"Shared.dds"),
                    "missed the {view_kind:?} clamp-{clamp_mode} {color_space:?} view"
                );
                assert!(
                    !reg.has_any_view_of_path("other.dds"),
                    "a miss must stay a miss for the {view_kind:?} clamp-{clamp_mode} \
                     {color_space:?} seed"
                );
            }
        }
    }
}

/// A 64×64 BC1 DDS of 7 levels whose payload starts at chain level `from`
/// (0 = the whole file; `from > 0` = a BA2-style floor read).
fn bc1_dds_from_level(from: u32) -> Vec<u8> {
    let mut dds = crate::vulkan::dds::tests::make_dds_header(64, 64, 7, b"DXT1");
    dds.truncate(128);
    let tail: usize = (from..7).map(|l| crate::vulkan::dds::mip_size(64, 64, l, 8, true) as usize).sum();
    dds.resize(128 + tail, 0x5A);
    dds
}

/// A streamed texture's source record over a 64×64, 7-level BC1 header.
fn stream_source(path: &str) -> StreamSource {
    StreamSource {
        path: path.into(),
        clamp_mode: 0,
        color_space: TextureColorSpace::Srgb,
        header: bc1_dds_from_level(7),
        width: 64,
        wanted: None,
        last_wanted_frame: 0,
        last_promoted_frame: None,
        last_demoted_frame: None,
        coarser_since: None,
        level_bytes: (0..7)
            .map(|l| crate::vulkan::dds::mip_size(64, 64, l, 8, true))
            .collect(),
        declined_target: None,
        retry_after_frame: 0,
        generation: 0,
    }
}

fn streamable_entry(mip_count: u32, floor_first: u32) -> TextureEntry {
    TextureEntry {
        texture: None,
        pending_destroy: VecDeque::new(),
        ref_count: 1,
        view_kind: TextureViewKind::D2,
        has_alpha: false,
        avg_rgb: None,
        residency: Some(residency::Residency::at_floor(mip_count, floor_first, 0)),
    }
}

/// M39 TXS-RES-002 — a promotion keeps the texture's handle and adds no
/// slot: it is queued against the handle, and landing it moves only the
/// entry's resident range.
#[test]
fn promotion_keeps_handle_and_slot_count() {
    let mut reg = make_registry_for_overflow_test(64, 0);
    reg.textures.push(streamable_entry(7, 2));
    let handle: TextureHandle = 0;
    let slots = reg.len();
    let change = reg
        .queue_residency_change(handle, 0, bc1_dds_from_level(0), 0, TextureColorSpace::Srgb, "a.dds".into())
        .expect("a floor texture promotes from whole-file bytes");
    assert_eq!(reg.len(), slots, "queueing adds no slot");
    assert_eq!(reg.pending_promotion_count(), 1);
    assert_eq!(reg.pending_promotions[0].handle, handle);
    // Levels 0 and 1 of a 64×64 BC1 chain: 2048 + 512 bytes staged.
    assert_eq!(reg.pending_promotions[0].staged_bytes, 2560);
    // The bookkeeping the flush applies once the new image is installed.
    let entry = &mut reg.textures[handle as usize];
    assert!(entry.residency.as_mut().unwrap().apply(change));
    assert_eq!(entry.residency.unwrap().first_resident, 0);
    assert_eq!(reg.len(), slots, "landing adds no slot");
    // Nothing to do once full.
    assert!(reg
        .queue_residency_change(handle, 0, bc1_dds_from_level(0), 0, TextureColorSpace::Srgb, String::new())
        .is_none());
}

/// M39 — a promotion needs bytes that reach its new first level: a floor
/// read (payload from level 2) cannot promote to level 0, a read from
/// level 1 can promote to 1.
#[test]
fn promotion_refuses_bytes_that_start_below_its_target() {
    let mut reg = make_registry_for_overflow_test(64, 0);
    reg.textures.push(streamable_entry(7, 2));
    let srgb = TextureColorSpace::Srgb;
    assert!(reg.queue_residency_change(0, 0, bc1_dds_from_level(2), 0, srgb, String::new()).is_none());
    assert!(reg.queue_residency_change(0, 1, bc1_dds_from_level(1), 0, srgb, String::new()).is_some());
    assert_eq!(reg.pending_promotions[0].staged_bytes, 512, "only level 1");
}

/// M39 TXS-RES-007 — the last release drops every queued promotion or
/// demotion of the handle with it, as #4879 does for a queued first upload.
#[test]
fn last_drop_cancels_queued_promotion() {
    let mut reg = make_registry_for_overflow_test(64, 0);
    for _ in 0..2 {
        reg.textures.push(streamable_entry(7, 2));
    }
    for handle in [0, 1] {
        reg.queue_residency_change(handle, 0, bc1_dds_from_level(0), 0, TextureColorSpace::Srgb, String::new())
            .expect("queued");
    }
    reg.promotion_requests.push((0, 0));
    assert!(reg.release_ref(0), "last holder of handle 0");
    assert_eq!(reg.pending_promotion_count(), 1, "only handle 1's promotion is left");
    assert_eq!(reg.pending_promotions[0].handle, 1);
    assert!(reg.promotion_requests.is_empty(), "the pending re-read request goes too");
    assert_eq!(reg.release_refs_batch(&[1]), vec![1]);
    assert_eq!(reg.pending_promotion_count(), 0);
    // A released handle cannot be queued again.
    assert!(reg
        .queue_residency_change(0, 0, bc1_dds_from_level(0), 0, TextureColorSpace::Srgb, String::new())
        .is_none());
}

/// M39 — a floor-only read asks the host for its promotion: the request
/// names the archive key, and the bytes the host reads back queue the change.
#[test]
fn promotion_requests_round_trip_through_the_host() {
    let mut reg = make_registry_for_overflow_test(64, 0);
    reg.textures.push(streamable_entry(7, 2));
    reg.stream_sources
        .insert(0, stream_source("textures\\a.dds"));
    reg.promotion_requests.push((0, 0));
    let requests = reg.take_promotion_requests(8);
    assert_eq!(
        requests,
        vec![PromotionRequest { handle: 0, path: "textures\\a.dds".into(), target: 0, chain_bytes: 2744 }]
    );
    assert!(reg.take_promotion_requests(8).is_empty(), "taken once");
    assert_eq!(
        reg.queue_promotion_bytes(0, 0, bc1_dds_from_level(2)),
        PromotionLanding::Unusable,
        "floor bytes cannot promote"
    );
    assert_eq!(reg.queue_promotion_bytes(0, 0, bc1_dds_from_level(0)), PromotionLanding::Queued);
    assert_eq!(reg.pending_promotion_count(), 1);
    assert_eq!(
        reg.queue_promotion_bytes(9, 0, bc1_dds_from_level(0)),
        PromotionLanding::NothingToDo,
        "unknown handle"
    );
}

/// #7129 — a promotion whose read failed (no bytes, or bytes that cannot
/// supply the target) is not requested again until the read-failure backoff
/// has passed, instead of being re-read every frame it stays wanted; then it
/// is asked for again.
#[test]
fn a_failed_promotion_read_backs_off_before_it_is_requested_again() {
    use residency::READ_FAILURE_RETRY_FRAMES;
    let wanted = HashMap::from([(0, residency::WantedMip { level: 0, case: WantedCase::Drawn, distance: 1.0 })]);
    for fail in ["no bytes", "short bytes"] {
        let mut reg = make_registry_for_overflow_test(64, 0);
        reg.textures.push(streamable_entry(7, 2));
        reg.stream_sources.insert(0, stream_source("textures\\a.dds"));
        reg.current_frame_id = 50;
        reg.apply_wanted(&wanted);
        assert_eq!(reg.take_promotion_requests(8).len(), 1, "{fail}: wanted finer, so requested");
        match fail {
            "no bytes" => reg.note_promotion_read_failed(0),
            _ => assert_eq!(reg.queue_promotion_bytes(0, 0, bc1_dds_from_level(2)), PromotionLanding::Unusable),
        }
        for frame in [51, 50 + READ_FAILURE_RETRY_FRAMES - 1] {
            reg.current_frame_id = frame;
            reg.apply_wanted(&wanted);
            assert!(reg.take_promotion_requests(8).is_empty(), "{fail}: frame {frame} is inside the backoff");
        }
        reg.current_frame_id = 50 + READ_FAILURE_RETRY_FRAMES;
        reg.apply_wanted(&wanted);
        assert_eq!(reg.take_promotion_requests(8).len(), 1, "{fail}: asked for again after the backoff");
    }
}

/// M39 TXS-WANT-005 — a demotion of a streamed texture is queued from its
/// source's header alone (it uploads nothing), never coarser than the
/// floor, and only when it moves the texture.
#[test]
fn demotion_queues_from_the_header_alone() {
    let mut reg = make_registry_for_overflow_test(64, 0);
    let mut entry = streamable_entry(7, 2);
    entry.residency.as_mut().unwrap().first_resident = 0;
    reg.textures.push(entry);
    assert!(!reg.queue_demotion(0, 1), "not streamed: no source");
    reg.stream_sources
        .insert(0, stream_source("textures\\a.dds"));
    assert!(!reg.queue_demotion(0, 0), "already at level 0");
    assert!(reg.queue_demotion(0, 5), "demotes, clamped to the floor");
    assert_eq!(reg.pending_promotion_count(), 1);
    let queued = &reg.pending_promotions[0];
    assert_eq!(queued.staged_bytes, 0, "a demotion stages nothing");
    let change = queued.change.expect("a residency change");
    assert_eq!((change.old_first, change.new_first), (0, 2));
    assert_eq!(queued.dds_bytes.len(), 128, "header only");
}

/// M39 TXS-UP-004 — one promotion flush takes changes in queue order while
/// their staged bytes fit the bound, and always at least one.
#[test]
fn promotion_flush_takes_in_order_within_the_byte_bound() {
    let queued = |staged_bytes| PendingDdsUpload {
        handle: 0,
        dds_bytes: Vec::new(),
        staged_bytes,
        clamp_mode: 0,
        view_kind: TextureViewKind::D2,
        color_space: TextureColorSpace::Srgb,
        path: String::new(),
        change: None,
        generation: 0,
        dx10_record: false,
    };
    let pending: Vec<PendingDdsUpload> = [300u64, 300, 500, 10].into_iter().map(queued).collect();
    assert_eq!(upload::promotion_take_count(&pending, 600, 64), 2);
    assert_eq!(upload::promotion_take_count(&pending, 100, 64), 1, "first always goes");
    assert_eq!(upload::promotion_take_count(&pending, 2_000, 64), 4);
    assert_eq!(upload::promotion_take_count(&[], 2_000, 64), 0);
    assert_eq!(
        upload::promotion_take_count(&pending, 2_000, 3),
        3,
        "the change-count cap binds even when the bytes fit"
    );
}

/// M39 TXS-WANT-003/004 — the wanted pass turns deficits into promotion
/// requests ordered drawn before TLAS-only, then larger deficit, then
/// nearer; a streamed texture no instance wants is wanted at its floor.
#[test]
fn promotion_queue_orders_drawn_first() {
    use residency::{WantedCase, WantedMip};
    let mut reg = make_registry_for_overflow_test(64, 0);
    for handle in 0..4 {
        reg.textures.push(streamable_entry(7, 3));
        reg.stream_sources
            .insert(handle, stream_source("textures\\a.dds"));
    }
    let want = |level, case, distance| WantedMip {
        level,
        case,
        distance,
    };
    let wanted = HashMap::from([
        (0, want(2, WantedCase::TlasOnly, 1.0)),
        (1, want(1, WantedCase::Drawn, 50.0)),
        (2, want(0, WantedCase::Drawn, 80.0)),
        // handle 3 is not drawn anywhere: wanted at its floor, no request.
    ]);
    let stats = reg.apply_wanted(&wanted);
    assert_eq!((stats.deficits, stats.requests, stats.demotions), (3, 3, 0));
    // Drawn first (larger deficit first among them), TLAS-only last.
    assert_eq!(reg.promotion_requests, vec![(2, 0), (1, 1), (0, 2)]);
    assert_eq!(
        reg.stream_sources[&3].wanted,
        Some((3, WantedCase::Neither))
    );
    // The list is rebuilt each pass, not appended to.
    reg.apply_wanted(&wanted);
    assert_eq!(reg.promotion_requests.len(), 3);
}

/// M39 TXS-WANT-005 — a texture wanted coarser than it is resident is
/// demoted only after `DEMOTE_AFTER_FRAMES` frames of it, and not within
/// that many frames of its last promotion.
#[test]
fn wanted_pass_demotes_only_after_the_hysteresis_window() {
    use residency::DEMOTE_AFTER_FRAMES;
    let mut reg = make_registry_for_overflow_test(64, 0);
    let mut entry = streamable_entry(7, 3);
    entry.residency.as_mut().unwrap().first_resident = 0;
    reg.textures.push(entry);
    reg.stream_sources
        .insert(0, stream_source("textures\\a.dds"));
    let none = HashMap::new();
    reg.current_frame_id = 10;
    reg.stream_sources.get_mut(&0).unwrap().last_promoted_frame = Some(10);
    for frame in 10..10 + DEMOTE_AFTER_FRAMES {
        reg.current_frame_id = frame;
        assert_eq!(
            reg.apply_wanted(&none).demotions,
            0,
            "frame {frame}: inside the window"
        );
    }
    reg.current_frame_id = 10 + DEMOTE_AFTER_FRAMES;
    assert_eq!(reg.apply_wanted(&none).demotions, 1);
    let change = reg.pending_promotions[0].change.unwrap();
    assert_eq!(
        (change.old_first, change.new_first),
        (0, 3),
        "down to the floor"
    );
}

/// M39 TXS-TEL-002 — landed changes are counted, and a promotion and a
/// demotion of one texture landing within the hysteresis window of each
/// other (either order) count as churn; outside it they do not.
#[test]
fn landed_changes_count_churn_inside_the_hysteresis_window() {
    use residency::{ResidencyChange, DEMOTE_AFTER_FRAMES};
    let mut reg = make_registry_for_overflow_test(64, 0);
    reg.stream_sources
        .insert(0, stream_source("textures\\a.dds"));
    let promote = ResidencyChange { mip_count: 7, old_first: 2, new_first: 0 };
    let demote = ResidencyChange { mip_count: 7, old_first: 0, new_first: 2 };
    reg.current_frame_id = 100;
    reg.note_change_landed(0, promote);
    assert_eq!(reg.stream_sources[&0].last_promoted_frame, Some(100));
    reg.current_frame_id = 100 + DEMOTE_AFTER_FRAMES;
    reg.note_change_landed(0, demote);
    assert_eq!(reg.stream_counters.churn, 0, "a demotion after the window is not churn");
    reg.current_frame_id += DEMOTE_AFTER_FRAMES - 1;
    reg.note_change_landed(0, promote);
    assert_eq!(reg.stream_counters.churn, 1, "promoted back inside the window");
    reg.current_frame_id += 1;
    reg.note_change_landed(0, demote);
    assert_eq!(reg.stream_counters.churn, 2, "demoted inside the window of a promotion");
    assert_eq!(
        (reg.stream_counters.promotions, reg.stream_counters.demotions),
        (2, 2)
    );
    // A change of an unstreamed handle still counts, but cannot churn.
    reg.note_change_landed(9, promote);
    assert_eq!(reg.stream_counters.promotions, 3);
    assert_eq!(reg.stream_counters.churn, 2);
}

/// M39 TXS-TEL-002 — a cell load's floor-ready time is recorded only once
/// nothing is left queued to upload.
#[test]
fn cell_load_ready_records_only_when_nothing_is_queued() {
    let mut reg = make_registry_for_overflow_test(64, 0);
    let started = std::time::Instant::now();
    reg.pending_dds_uploads.push(PendingDdsUpload {
        handle: 0,
        dds_bytes: Vec::new(),
        staged_bytes: 0,
        clamp_mode: 0,
        view_kind: TextureViewKind::D2,
        color_space: TextureColorSpace::Srgb,
        path: String::new(),
        change: None,
        generation: 0,
        dx10_record: false,
    });
    assert_eq!(reg.record_cell_load_ready(started), None, "an upload is still queued");
    assert_eq!(reg.cell_loads_timed, 0);
    reg.pending_dds_uploads.clear();
    let ready = reg.record_cell_load_ready(started).expect("recorded");
    assert!(ready >= 0.0);
    assert_eq!(reg.cell_loads_timed, 1);
    assert_eq!(reg.last_floor_ready_ms, ready);
}

/// M39 — the registry is idle once no promotion is requested or queued; a
/// queued demotion does not hold it busy.
#[test]
fn promotions_idle_ignores_queued_demotions() {
    let mut reg = make_registry_for_overflow_test(64, 0);
    let mut entry = streamable_entry(7, 2);
    entry.residency.as_mut().unwrap().first_resident = 0;
    reg.textures.push(entry);
    reg.stream_sources
        .insert(0, stream_source("textures\\a.dds"));
    assert!(reg.promotions_idle());
    assert!(reg.queue_demotion(0, 2));
    assert!(reg.promotions_idle(), "a demotion is not a promotion");
    reg.promotion_requests.push((0, 0));
    assert!(!reg.promotions_idle());
}

/// M39 TXS-SRC-004 — a BA2 DX10 record read whole for its floor is counted
/// apart from a whole BSA or loose file, and every DX10 first upload counts
/// as resolved, a whole-by-class one (no floor) included.
#[test]
fn dx10_whole_file_fallbacks_are_counted_apart_from_bsa_and_loose_reads() {
    let mut reg = make_registry_for_overflow_test(64, 0);
    reg.note_first_install(true, Some(false)); // DX10 tail read
    reg.note_first_install(true, Some(true)); // DX10 single chunk
    reg.note_first_install(true, None); // DX10 cubemap or tiny texture
    reg.note_first_install(false, Some(true)); // BSA
    reg.note_first_install(false, Some(true)); // loose
    reg.note_first_install(false, None); // whole BSA texture
    let mut t = byroredux_core::ecs::TextureResidencyTelemetry::default();
    reg.fill_residency_telemetry(&mut t);
    assert_eq!((t.floors_from_tail, t.floors_from_whole_file), (1, 2));
    assert_eq!((t.dx10_records_resolved, t.floors_dx10_whole_file), (3, 1));
}

/// M39 TXS-SRC-004 — the host's DX10 mark lands on that handle's queued
/// first upload only.
#[test]
fn the_dx10_mark_lands_on_the_marked_handles_queued_upload() {
    let mut reg = make_registry_for_overflow_test(64, 0);
    let a = reg.queue_or_hit("textures/a.dds", Vec::new(), 0).unwrap().handle();
    reg.queue_or_hit("textures/b.dds", Vec::new(), 0).unwrap();
    reg.mark_queued_dx10_record(a);
    let marks: Vec<bool> = reg.pending_dds_uploads.iter().map(|u| u.dx10_record).collect();
    assert_eq!(marks, [true, false]);
}

/// M39 decision Q6 — `Auto` floors a first upload read from a BA2 DX10 record
/// and leaves a BSA or loose one whole; `On` floors both and `Off` neither. A
/// tail read holds nothing finer, so it installs as a floor in any mode.
#[test]
fn auto_streaming_floors_only_dx10_records() {
    use byroredux_core::settings::builtin::TextureStreamingMode as Mode;
    let mut reg = make_registry_for_overflow_test(64, 0);
    let dds = crate::vulkan::dds::tests::make_dds_header(1024, 1024, 11, b"DXT1");
    let meta = crate::vulkan::dds::parse_dds_with_color_space(&dds, TextureColorSpace::Srgb).unwrap();
    let floor = residency::floor_first_level(1024, 1024, 11);
    assert!(floor.is_some());
    for (mode, dx10, other) in [(Mode::Off, None, None), (Mode::Auto, floor, None), (Mode::On, floor, floor)] {
        reg.set_streaming(mode);
        let first = |dx10_record, payload_first| {
            reg.first_upload_floor(&meta, TextureViewKind::D2, 0, dx10_record, payload_first)
        };
        assert_eq!((first(true, 0), first(false, 0)), (dx10, other), "{mode:?}");
        assert_eq!(first(true, 4), Some(4), "{mode:?}: a tail read");
    }
}

// ── M39 Phase 3: the texture pool budget (TXS-BUD) ───────────────────────

/// Payload bytes of the 64×64, 7-level BC1 chain the helpers build, from a
/// first resident level: 2048 / 512 / 128 / 32 / 8 / 8 / 8 per level.
const BC1_FROM_0: u64 = 2744;
const BC1_FROM_3: u64 = 56;

fn budget_of(bytes: u64) -> TextureBudget {
    TextureBudget {
        bytes,
        source: BudgetSource::Override,
        capacity_bytes: 0,
        reserve_bytes: 0,
    }
}

/// A registry of streamed textures with floors from level 3. `resident[h]`
/// is handle `h`'s first resident level.
fn budgeted_registry(resident: &[u32], budget: u64) -> TextureRegistry {
    let mut reg = make_registry_for_overflow_test(64, 0);
    for (handle, &first) in resident.iter().enumerate() {
        let mut entry = streamable_entry(7, 3);
        entry.residency.as_mut().unwrap().first_resident = first;
        reg.textures.push(entry);
        reg.stream_sources
            .insert(handle as u32, stream_source("textures\\a.dds"));
    }
    reg.set_texture_budget(budget_of(budget));
    reg
}

fn drawn(level: u32) -> residency::WantedMip {
    residency::WantedMip {
        level,
        case: residency::WantedCase::Drawn,
        distance: 1.0,
    }
}

fn queued_targets(reg: &TextureRegistry) -> Vec<(TextureHandle, u32)> {
    reg.pending_promotions
        .iter()
        .filter_map(|upload| upload.change.map(|c| (upload.handle, c.new_first)))
        .collect()
}

/// TXS-BUD-003 — over budget, the texture nothing wants is demoted first,
/// down to its floor, and the wanted ones keep their levels: the loss lands
/// where nothing is looking.
#[test]
fn over_budget_the_unwanted_texture_is_demoted_first() {
    // Dropping handle 1 to its floor saves exactly the 2688 B over budget.
    let mut reg = budgeted_registry(&[0, 0, 0], 3 * BC1_FROM_0 - 2688);
    let wanted = HashMap::from([(0, drawn(0)), (2, drawn(0))]);
    let stats = reg.apply_wanted(&wanted);
    assert_eq!(queued_targets(&reg), vec![(1, 3)], "handle 1: not drawn");
    assert_eq!((stats.evictions, stats.demotions), (1, 1));
    assert_eq!(reg.stream_counters.evictions, 1);
}

/// TXS-BUD-002/003 — wanted textures are demoted one level at a time, never
/// below the floor, when the budget is below what they want; floors alone
/// over the budget end the pass at the floors.
#[test]
fn a_budget_below_the_wanted_set_demotes_to_the_floors_and_no_further() {
    let mut reg = budgeted_registry(&[0, 0], 10);
    let wanted = HashMap::from([(0, drawn(0)), (1, drawn(0))]);
    reg.apply_wanted(&wanted);
    assert_eq!(queued_targets(&reg), vec![(0, 3), (1, 3)]);
    assert!(reg.budget_floor_warned, "floors alone exceed the budget: one warning");
    // The pass does not ask for the textures back (they are queued, floors).
    assert!(reg.promotion_requests.is_empty());
}

/// TXS-BUD-003 — one level at a time: a budget that needs only part of a
/// texture's levels takes only those.
#[test]
fn eviction_stops_as_soon_as_the_budget_is_met() {
    // Level 0 (2048 B) must go, nothing more.
    let mut reg = budgeted_registry(&[0, 0], 2 * BC1_FROM_0 - 2048);
    let wanted = HashMap::from([(0, drawn(0)), (1, drawn(0))]);
    reg.apply_wanted(&wanted);
    assert_eq!(queued_targets(&reg), vec![(0, 1)], "one level of one texture");
}

/// TXS-BUD-003 — textures with the same last-wanted frame each give up one
/// level before any gives up a second.
#[test]
fn tied_textures_each_give_up_one_level() {
    // One byte more than level 0 must go: one level of each, not two of one.
    let mut reg = budgeted_registry(&[0, 0], 2 * BC1_FROM_0 - 2049);
    reg.apply_wanted(&HashMap::from([(0, drawn(0)), (1, drawn(0))]));
    assert_eq!(queued_targets(&reg), vec![(0, 1), (1, 1)]);
}

/// TXS-BUD-003 — among textures with the same last-wanted frame, levels finer
/// than wanted go before wanted ones.
#[test]
fn tied_textures_give_up_surplus_before_wanted_levels() {
    // Handle 1 is wanted at level 1: its level 0 is surplus and goes first.
    // One more byte is then needed, and the wanted levels start in handle order.
    let mut reg = budgeted_registry(&[0, 0], 2 * BC1_FROM_0 - 2048);
    reg.apply_wanted(&HashMap::from([(0, drawn(0)), (1, drawn(1))]));
    assert_eq!(queued_targets(&reg), vec![(1, 1)]);

    let mut reg = budgeted_registry(&[0, 0], 2 * BC1_FROM_0 - 2049);
    reg.apply_wanted(&HashMap::from([(0, drawn(0)), (1, drawn(1))]));
    assert_eq!(queued_targets(&reg), vec![(0, 1), (1, 1)]);
}

/// TXS-BUD-003 / TXS-WANT-005 — the window comes before surplus: a recently
/// promoted texture keeps even its surplus while a texture outside the window
/// can still give up a wanted level.
#[test]
fn a_recent_texture_keeps_its_surplus_while_an_outside_one_loses_a_wanted_level() {
    let mut reg = budgeted_registry(&[0, 0], 2 * BC1_FROM_0 - 2048);
    reg.current_frame_id = 1000;
    reg.stream_sources.get_mut(&0).unwrap().last_promoted_frame = Some(990);
    reg.apply_wanted(&HashMap::from([(0, drawn(1)), (1, drawn(0))]));
    assert_eq!(queued_targets(&reg), vec![(1, 1)]);
}

/// TXS-BUD-004 — a promotion evicts only textures last wanted strictly before
/// it: one wanted this frame keeps even its surplus.
#[test]
fn a_promotion_cannot_take_surplus_from_a_texture_wanted_this_frame() {
    let mut reg = budgeted_registry(&[3, 0], BC1_FROM_0 + BC1_FROM_3 + 100);
    reg.current_frame_id = 10;
    // Handle 1 is drawn but only needs its floor.
    let stats = reg.apply_wanted(&HashMap::from([(0, drawn(0)), (1, drawn(3))]));
    assert!(reg.promotion_requests.is_empty(), "declined");
    assert!(queued_targets(&reg).is_empty(), "a declined promotion evicts nothing");
    assert_eq!((stats.declines, stats.evictions), (1, 0));
}

/// TXS-BUD-004 — nor from an older texture inside the hysteresis window.
#[test]
fn a_promotion_cannot_take_from_a_texture_inside_the_hysteresis_window() {
    let mut reg = budgeted_registry(&[3, 0], BC1_FROM_0 + BC1_FROM_3 + 100);
    reg.current_frame_id = 1000;
    let older = reg.stream_sources.get_mut(&1).unwrap();
    older.last_wanted_frame = 900;
    older.last_promoted_frame = Some(950);
    let stats = reg.apply_wanted(&HashMap::from([(0, drawn(0))]));
    assert!(reg.promotion_requests.is_empty(), "declined");
    assert!(queued_targets(&reg).is_empty(), "a declined promotion evicts nothing");
    assert_eq!((stats.declines, stats.evictions), (1, 0));
}

/// TXS-BUD-004 — funding follows TXS-BUD-003's order: the oldest first, then
/// tied textures one level each.
#[test]
fn funding_takes_the_oldest_first_and_ties_one_level_each() {
    // Handles 1..=3 are unwanted; 3 was wanted longest ago and holds only
    // level 2 (128 B) above its floor.
    let held = BC1_FROM_3 + 2 * BC1_FROM_0 + (BC1_FROM_3 + 128);
    let promotion = BC1_FROM_0 - BC1_FROM_3;
    // `short` bytes have to be found for handle 0's promotion.
    let short_by = |short: u64| {
        let mut reg = budgeted_registry(&[3, 0, 0, 2], held + promotion - short);
        reg.current_frame_id = 1000;
        for (handle, wanted_at) in [(1, 500), (2, 500), (3, 400)] {
            reg.stream_sources.get_mut(&handle).unwrap().last_wanted_frame = wanted_at;
        }
        reg.apply_wanted(&HashMap::from([(0, drawn(0))]));
        assert_eq!(reg.promotion_requests, vec![(0, 0)], "short by {short}: funded");
        queued_targets(&reg)
    };
    assert_eq!(short_by(100), vec![(3, 3)], "only the oldest pays");
    // One byte more than the oldest and one level 0: both of the tied pay.
    assert_eq!(short_by(128 + 2049), vec![(1, 1), (2, 1), (3, 3)]);
}

/// TXS-BUD-004 — two promotions funded in one pass continue the same round: a
/// tied texture does not give up a second level before the others gave one.
#[test]
fn a_second_funded_promotion_continues_the_round() {
    // Handles 2 and 3 are unwanted and tied. The first promotion is 1 byte
    // short and takes handle 2's level 0, leaving 2047 B over; the second
    // is then 641 B short.
    let held = 2 * BC1_FROM_3 + 2 * BC1_FROM_0;
    let promotion = BC1_FROM_0 - BC1_FROM_3;
    let mut reg = budgeted_registry(&[3, 3, 0, 0], held + promotion - 1);
    reg.current_frame_id = 1000;
    let near = residency::WantedMip { distance: 5.0, ..drawn(0) };
    let far = residency::WantedMip { distance: 50.0, ..drawn(0) };
    reg.apply_wanted(&HashMap::from([(0, near), (1, far)]));
    assert_eq!(reg.promotion_requests, vec![(0, 0), (1, 0)]);
    assert_eq!(queued_targets(&reg), vec![(2, 1), (3, 1)]);
}

/// TXS-BUD-004 — a promotion that does not fit evicts first: a texture
/// nothing wants gives up its levels so the drawn one can have its own.
#[test]
fn a_promotion_that_does_not_fit_evicts_the_unwanted_first() {
    let mut reg = budgeted_registry(&[3, 0], BC1_FROM_0 + BC1_FROM_3 + 100);
    // Past frame 0, so the unwanted texture was last wanted strictly earlier.
    reg.current_frame_id = 10;
    let wanted = HashMap::from([(0, drawn(0))]);
    let stats = reg.apply_wanted(&wanted);
    assert_eq!(reg.promotion_requests, vec![(0, 0)], "the drawn texture is promoted");
    assert_eq!(queued_targets(&reg), vec![(1, 3)], "funded by the unwanted one");
    assert_eq!((stats.declines, stats.evictions), (0, 1));
}

/// TXS-BUD-004 / TXS-BUD-007 — when eviction cannot make room the promotion
/// is declined, counted once, and the texture stays exactly as it was; the
/// wanted texture that holds the memory is not evicted to fund it.
#[test]
fn a_promotion_that_cannot_fit_is_declined_once_and_nothing_thrashes() {
    let mut reg = budgeted_registry(&[0, 3], BC1_FROM_0 + BC1_FROM_3 + 100);
    let wanted = HashMap::from([(0, drawn(0)), (1, drawn(0))]);
    for pass in 0..3 {
        let stats = reg.apply_wanted(&wanted);
        assert!(reg.promotion_requests.is_empty(), "pass {pass}: declined");
        assert!(queued_targets(&reg).is_empty(), "pass {pass}: the holder is untouched");
        assert_eq!(stats.declines, u32::from(pass == 0), "counted once per episode");
    }
    assert_eq!(reg.stream_counters.declines, 1);
    // The textures are as they were.
    assert_eq!(reg.textures[0].residency.unwrap().first_resident, 0);
    assert_eq!(reg.textures[1].residency.unwrap().first_resident, 3);
}

/// Priority decides who gets the room: of two drawn promotions that cannot
/// both fit, the one the queue ranks first is kept.
#[test]
fn the_higher_priority_promotion_gets_the_room() {
    let mut reg = budgeted_registry(&[3, 3], 2 * BC1_FROM_3 + (BC1_FROM_0 - BC1_FROM_3) + 100);
    let near = residency::WantedMip { distance: 5.0, ..drawn(0) };
    let far = residency::WantedMip { distance: 50.0, ..drawn(0) };
    let stats = reg.apply_wanted(&HashMap::from([(0, far), (1, near)]));
    assert_eq!(reg.promotion_requests, vec![(1, 0)]);
    assert_eq!((stats.requests, stats.declines), (1, 1));
}

/// No budget, no budget pass: today's behaviour is unchanged.
#[test]
fn without_a_budget_nothing_is_evicted_or_declined() {
    let mut reg = budgeted_registry(&[0, 3], 1);
    reg.texture_budget = None;
    let wanted = HashMap::from([(0, drawn(0)), (1, drawn(0))]);
    let stats = reg.apply_wanted(&wanted);
    assert_eq!(reg.promotion_requests, vec![(1, 0)]);
    assert_eq!((stats.evictions, stats.declines), (0, 0));
    assert!(queued_targets(&reg).is_empty());
}

/// A queued change counts against the budget even though it has not landed:
/// two promotions in flight cannot together overrun it.
#[test]
fn queued_changes_count_against_the_budget() {
    let mut reg = budgeted_registry(&[3, 3], BC1_FROM_0 + BC1_FROM_3 + 100);
    reg.queue_residency_change(0, 0, bc1_dds_from_level(0), 0, TextureColorSpace::Srgb, String::new())
        .expect("queued");
    let stats = reg.apply_wanted(&HashMap::from([(0, drawn(0)), (1, drawn(0))]));
    assert!(reg.promotion_requests.is_empty(), "handle 1 would overrun");
    assert_eq!(stats.declines, 1);
}

/// TXS-WANT-005 under pressure — when the budget has to drop a level from one
/// of two equally wanted textures, the one promoted inside the hysteresis
/// window is spared and the other gives it up (handle order would pick the
/// first).
#[test]
fn budget_eviction_spares_a_texture_promoted_inside_the_hysteresis_window() {
    let mut reg = budgeted_registry(&[0, 0], 2 * BC1_FROM_0 - 2048);
    reg.current_frame_id = 1000;
    reg.stream_sources.get_mut(&0).unwrap().last_promoted_frame = Some(990);
    reg.apply_wanted(&HashMap::from([(0, drawn(0)), (1, drawn(0))]));
    assert_eq!(queued_targets(&reg), vec![(1, 1)], "handle 1 is the victim");

    // Outside the window the order falls back to handle order.
    let mut reg = budgeted_registry(&[0, 0], 2 * BC1_FROM_0 - 2048);
    reg.current_frame_id = 1000;
    reg.stream_sources.get_mut(&0).unwrap().last_promoted_frame = Some(1000 - 500);
    reg.apply_wanted(&HashMap::from([(0, drawn(0)), (1, drawn(0))]));
    assert_eq!(queued_targets(&reg), vec![(0, 1)]);
}

/// The bytes the budget pass has to account for once everything queued has
/// landed: each streamed texture at its queued level, else its resident one.
fn planned_bytes(reg: &TextureRegistry) -> u64 {
    let queued: HashMap<TextureHandle, u32> = queued_targets(reg).into_iter().collect();
    reg.stream_sources
        .iter()
        .map(|(handle, source)| {
            let first = queued.get(handle).copied().unwrap_or_else(|| {
                reg.textures[*handle as usize].residency.unwrap().first_resident
            });
            source.bytes_from(first)
        })
        .sum()
}

/// #7724 — a read taken before a release is for the texture as it was then.
/// It must not land on the slot once it is loaded again.
#[test]
fn a_read_overtaken_by_a_release_never_lands_on_the_reload() {
    for lands in [true, false] {
        let mut reg = make_registry_for_overflow_test(64, 0);
        reg.textures.push(streamable_entry(7, 2));
        reg.stream_sources.insert(0, stream_source("textures\\a.dds"));
        reg.promotion_requests.push((0, 0));
        assert_eq!(reg.take_promotion_requests(8).len(), 1);

        assert!(reg.release_ref(0));
        reg.textures[0] = streamable_entry(7, 2);
        reg.stream_sources.insert(0, stream_source("textures\\a.dds"));

        if lands {
            assert_eq!(
                reg.queue_promotion_bytes(0, 0, bc1_dds_from_level(0)),
                PromotionLanding::NothingToDo
            );
            assert_eq!(reg.pending_promotion_count(), 0);
        } else {
            reg.note_promotion_read_failed(0);
            assert_eq!(reg.stream_sources[&0].retry_after_frame, 0, "no backoff");
        }
        // Only that one read is discarded.
        assert_eq!(
            reg.queue_promotion_bytes(0, 0, bc1_dds_from_level(0)),
            PromotionLanding::Queued
        );
    }
}

/// Room for one promotion to level 0 beside one floor, and not for two.
const ROOM_FOR_ONE: u64 = BC1_FROM_0 + BC1_FROM_3 + 100;

/// A registry whose handle 0 has a promotion to level 0 being read by the host.
fn registry_reading_handle_0() -> TextureRegistry {
    let mut reg = budgeted_registry(&[3, 3], ROOM_FOR_ONE);
    reg.apply_wanted(&HashMap::from([(0, drawn(0))]));
    assert_eq!(reg.take_promotion_requests(8).len(), 1, "handle 0 is handed to the host");
    reg
}

/// TXS-BUD-008 — a promotion counts against the budget from the hand-off of
/// its read until it lands, the read fails or the texture is released: another
/// texture cannot take the same room meanwhile, and the landing keeps the plan
/// within the budget.
#[test]
fn promotion_read_in_flight_counts_against_budget() {
    let mut reg = registry_reading_handle_0();
    // Handle 0 leaves view and handle 1 competes for the room before the read
    // lands.
    let wanted = HashMap::from([(1, drawn(0))]);
    for pass in 0..3 {
        let stats = reg.apply_wanted(&wanted);
        assert!(reg.take_promotion_requests(8).is_empty(), "pass {pass}: no room");
        assert_eq!(stats.evictions, 0, "pass {pass}: a texture being read is not evicted");
    }
    assert_eq!(reg.queue_promotion_bytes(0, 0, bc1_dds_from_level(0)), PromotionLanding::Queued);
    assert!(planned_bytes(&reg) <= ROOM_FOR_ONE, "planned {}", planned_bytes(&reg));
    reg.apply_wanted(&wanted);
    assert!(reg.take_promotion_requests(8).is_empty(), "the queued change still counts");
    assert!(planned_bytes(&reg) <= ROOM_FOR_ONE);

    // A read that fails, either way, gives the room back.
    for fail in ["no bytes", "short bytes"] {
        let mut reg = registry_reading_handle_0();
        match fail {
            "no bytes" => reg.note_promotion_read_failed(0),
            _ => assert_eq!(
                reg.queue_promotion_bytes(0, 0, bc1_dds_from_level(2)),
                PromotionLanding::Unusable
            ),
        }
        reg.apply_wanted(&wanted);
        assert_eq!(reg.promotion_requests, vec![(1, 0)], "{fail}: handle 1 gets the room");
    }

    // So does a release, through either path.
    for batch in [false, true] {
        let mut reg = registry_reading_handle_0();
        if batch {
            assert_eq!(reg.release_refs_batch(&[0]), vec![0]);
        } else {
            assert!(reg.release_ref(0));
        }
        reg.apply_wanted(&wanted);
        assert_eq!(reg.promotion_requests, vec![(1, 0)], "batch {batch}: handle 1 gets the room");
        assert_eq!(
            reg.queue_promotion_bytes(0, 0, bc1_dds_from_level(0)),
            PromotionLanding::NothingToDo,
            "batch {batch}: the late read has nothing to land on"
        );
    }
}

/// TXS-BUD-002 — a whole texture the host is still making holds its room: a
/// promotion that would take it is declined, so the arrival cannot push the
/// plan over the budget. Settling gives the room back (#7417).
#[test]
fn a_whole_texture_on_the_way_counts_against_budget() {
    let room = BC1_FROM_0 + BC1_FROM_3;
    let wanted = HashMap::from([(0, drawn(0)), (1, drawn(3))]);

    let mut reg = budgeted_registry(&[3, 3], room);
    reg.apply_wanted(&wanted);
    assert_eq!(reg.promotion_requests, vec![(0, 0)], "the promotion fits the budget");

    let mut reg = budgeted_registry(&[3, 3], room);
    reg.expect_whole_bytes("derived:pair", 1);
    let stats = reg.apply_wanted(&wanted);
    assert!(!reg.promotion_requests.contains(&(0, 0)), "one byte of it is spoken for");
    assert!(stats.declines > 0);

    reg.settle_expected_whole("derived:pair");
    reg.apply_wanted(&wanted);
    assert_eq!(reg.promotion_requests, vec![(0, 0)], "nothing came, the room is free again");
}

/// TXS-BUD-008 — a texture whose promotion is being read is not asked for
/// again, though it is still wanted finer than it is resident.
#[test]
fn a_texture_being_read_is_not_requested_again() {
    let mut reg = registry_reading_handle_0();
    let stats = reg.apply_wanted(&HashMap::from([(0, drawn(0))]));
    assert_eq!(stats.deficits, 1, "still short of detail");
    assert!(reg.promotion_requests.is_empty());
}

/// TXS-BUD-002 — when the budget shrinks while a read is in flight, the pass
/// takes the room from other textures. When only the read and floors are left,
/// the plan stays over until the read lands; the landing adds nothing to it,
/// and the next pass takes the landed texture down.
#[test]
fn a_budget_that_shrinks_under_a_read_takes_from_others_then_the_landed_texture() {
    // Handle 1 is resident in full and unwanted: it pays for the shrink.
    let mut reg = budgeted_registry(&[3, 0], 2 * BC1_FROM_0);
    reg.apply_wanted(&HashMap::from([(0, drawn(0))]));
    assert_eq!(reg.take_promotion_requests(8).len(), 1);
    assert!(queued_targets(&reg).is_empty(), "both fit");
    reg.set_texture_budget(budget_of(ROOM_FOR_ONE));
    // Handle 0 has left view, so only the read in flight can ask for the room.
    reg.apply_wanted(&HashMap::new());
    assert_eq!(queued_targets(&reg), vec![(1, 3)]);

    // Below even the read and the other floor: nothing is left to take.
    let mut reg = registry_reading_handle_0();
    reg.set_texture_budget(budget_of(100));
    reg.apply_wanted(&HashMap::from([(0, drawn(0))]));
    assert!(queued_targets(&reg).is_empty(), "the read cannot be evicted");
    assert_eq!(reg.queue_promotion_bytes(0, 0, bc1_dds_from_level(0)), PromotionLanding::Queued);
    assert_eq!(planned_bytes(&reg), BC1_FROM_0 + BC1_FROM_3, "as counted while reading");
    // The flush lands the change; the next pass takes it back down.
    let change = reg.pending_promotions.remove(0).change.unwrap();
    assert!(reg.textures[0].residency.as_mut().unwrap().apply(change));
    reg.note_change_landed(0, change);
    reg.apply_wanted(&HashMap::from([(0, drawn(0))]));
    assert_eq!(queued_targets(&reg), vec![(0, 3)]);
}

/// A queued descriptor write names the view that was current when it was
/// queued; by the time its slot replays, a promotion or a release may have
/// replaced and destroyed that view (the soak crash: `vkUpdateDescriptorSets`
/// on an invalid `VkImageView` inside `begin_frame`). The replay is resolved
/// against the live entries: a released handle with no live fallback drops
/// the write instead of passing the stale view through, and only the latest
/// write per handle and binding survives.
#[test]
fn replayed_descriptor_writes_never_name_a_view_the_entry_no_longer_holds() {
    use ash::vk::Handle;
    let mut reg = make_registry_for_overflow_test(64, 0);
    reg.textures.push(streamable_entry(7, 2)); // handle 0, no live texture
    let stale = |handle, raw| PendingSetWrite {
        handle,
        binding: 0,
        image_view: vk::ImageView::from_raw(raw),
        sampler: vk::Sampler::null(),
        first_level: 0,
    };
    let resolved = reg.resolve_pending_set_writes(vec![stale(0, 0xdead), stale(0, 0xbeef), stale(5, 0xf00d)]);
    assert!(
        resolved.is_empty(),
        "no entry holds a live image and there is no fallback: nothing may replay, got {resolved:?}"
    );
}

// ── #7028 — every `Vec<GpuBuffer>` the registry owns is drained by `destroy` ──

/// Names of the `Vec<GpuBuffer>` fields `TextureRegistry` declares.
fn registry_buffer_families(src: &str) -> Vec<String> {
    let from = src
        .find("pub struct TextureRegistry {")
        .expect("TextureRegistry struct");
    let body = &src[from..from + src[from..].find("\n}\n").expect("struct end")];
    body.lines()
        .filter_map(|line| {
            let (name, ty) = line.trim().strip_prefix("pub ").unwrap_or(line.trim()).split_once(':')?;
            (ty.trim() == "Vec<GpuBuffer>,").then(|| name.trim().to_string())
        })
        .collect()
}

/// A missed per-frame buffer family leaks the allocator `Arc`, so shutdown's
/// `Arc::try_unwrap` fails and the device is deliberately leaked (the #6521
/// shape, there for `SceneBuffers`). `destroy` needs a live device, so pin the
/// coverage at the source: each `Vec<GpuBuffer>` field must be drained.
#[test]
fn destroy_drains_every_per_frame_buffer_family() {
    let src = registry_production_text(include_str!("texture_registry/mod.rs"));
    let families = registry_buffer_families(src);
    assert!(
        families.contains(&"first_level_tables".to_string()),
        "the field scan lost its footing (found {families:?}); fix `registry_buffer_families`"
    );
    let from = src
        .find("pub fn destroy(&mut self, device: &ash::Device")
        .expect("TextureRegistry::destroy");
    let destroy = &src[from..from + src[from..].find("\n    }\n").expect("destroy end")];
    for family in &families {
        assert!(
            destroy.contains(&format!("self.{family}.drain(..)"))
                || destroy.contains(&format!("in &mut self.{family}")),
            "`TextureRegistry::destroy` never drains `{family}` — its buffers' allocations \
             outlive the allocator teardown (#7028)"
        );
    }
}

// ── #7034 — alpha presence is known at slot reservation, before the flush ──

/// Spawn reads `handle_has_alpha(normal)` into `MaterialTextureHandles::
/// normal_has_alpha` while the texture is still only queued (the flush runs at
/// the end of the cell load), and nothing refreshes the component afterwards.
/// A reservation that carried the `false` placeholder made the flag false for
/// every first-seen texture. The caller's header read must land on the slot.
#[test]
fn a_reserved_slot_reports_alpha_before_any_flush() {
    let mut reg = make_registry_for_overflow_test(16, 0);
    let alpha = match reg
        .queue_or_hit_for_view(
            "textures/a_n.dds",
            vec![0; 128],
            3,
            DdsView { view_kind: TextureViewKind::D2, color_space: TextureColorSpace::Linear, has_alpha: true, generation: 0 },
        )
        .unwrap()
    {
        EnqueueOutcome::Reserved(handle) => handle,
        other => panic!("expected a fresh reservation, got {other:?}"),
    };
    let opaque = match reg
        .queue_or_hit_for_view(
            "textures/b_n.dds",
            vec![0; 128],
            3,
            DdsView { view_kind: TextureViewKind::D2, color_space: TextureColorSpace::Linear, has_alpha: false, generation: 0 },
        )
        .unwrap()
    {
        EnqueueOutcome::Reserved(handle) => handle,
        other => panic!("expected a fresh reservation, got {other:?}"),
    };
    assert_eq!(reg.pending_dds_upload_count(), 2, "both are still queued, none flushed");
    assert!(reg.handle_has_alpha(alpha), "a DXT5-class texture must read alpha before the flush");
    assert!(!reg.handle_has_alpha(opaque));
}

/// The two public enqueue entry points parse the header before reserving a
/// slot; each must hand its `format_has_alpha(meta.format)` to the reservation
/// (a device is needed to call them, so pin the wiring at the source).
#[test]
fn both_enqueue_entry_points_pass_the_parsed_alpha_to_the_reservation() {
    let src = registry_production_text(include_str!("texture_registry/upload.rs"));
    for entry in [
        "pub fn enqueue_dds_from_generation(",
        "pub fn enqueue_cubemap_dds_with_clamp(",
    ] {
        let from = src.find(entry).unwrap_or_else(|| panic!("`{entry}` not found"));
        let body = &src[from..from + src[from..].find("\n    }\n").expect("fn end")];
        assert!(
            body.contains("crate::vulkan::dds::format_has_alpha(meta.format)"),
            "`{entry}` must pass the parsed alpha presence to `enqueue_dds_for_view` (#7034)"
        );
    }
}

/// Terrain heights and derived mask maps are queued under keys no archive holds, so a floor of
/// one could never be promoted (TXS §3.2: they stay whole). The entry point needs a device to
/// run, so its half is pinned at the source; the floor decision is run.
#[test]
fn an_engine_generated_upload_is_never_floored() {
    let src = registry_production_text(include_str!("texture_registry/upload.rs"));
    let from = src
        .find("pub fn enqueue_dds_with_clamp_and_color_space(")
        .expect("the generated-texture entry point");
    let body = &src[from..from + src[from..].find("\n    }\n").expect("fn end")];
    assert!(body.contains("Self::UNSTABLE_SOURCE_GENERATION"), "it must queue without a promotion source");
    let mut reg = make_registry_for_overflow_test(64, 0);
    reg.set_streaming(byroredux_core::settings::builtin::TextureStreamingMode::On);
    let dds = crate::vulkan::dds::tests::make_dds_header(1024, 1024, 11, b"DXT1");
    let meta = crate::vulkan::dds::parse_dds_with_color_space(&dds, TextureColorSpace::Srgb).unwrap();
    let floor = |generation| reg.first_upload_floor(&meta, TextureViewKind::D2, generation, false, 0);
    assert_eq!(floor(TextureRegistry::UNSTABLE_SOURCE_GENERATION), None, "it must stay whole");
    assert!(floor(0).is_some(), "the same upload from an archive floors");
}

/// A retained exterior provider can queue a floor after a different provider notices an archive
/// replacement. The floor must still carry the generation of its own provider (#7380).
#[test]
fn a_floor_promotes_only_under_the_generation_it_was_read_from() {
    static COUNTER: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let wanted = HashMap::from([
        (0, residency::WantedMip { level: 0, case: WantedCase::Drawn, distance: 1.0 }),
        (1, residency::WantedMip { level: 0, case: WantedCase::Drawn, distance: 1.0 }),
        (2, residency::WantedMip { level: 0, case: WantedCase::Drawn, distance: 1.0 }),
    ]);
    let mut reg = make_registry_for_overflow_test(64, 0);
    reg.set_source_generation_counter(&COUNTER);
    let queue_floor = |reg: &mut TextureRegistry, path, provider_generation| {
        let handle = reg.queue_or_hit_for_view(path, bc1_dds_from_level(2), 0, DdsView {
            view_kind: TextureViewKind::D2,
            color_space: TextureColorSpace::Srgb,
            has_alpha: false,
            generation: provider_generation,
        }).unwrap().handle();
        let queued = std::mem::take(&mut reg.pending_dds_uploads);
        assert_eq!(queued[0].generation, provider_generation);
        reg.textures[handle as usize] = streamable_entry(7, 2);
        reg.record_floor_sources(&queued, vec![(handle, 0, 128)]);
    };
    let requested = |reg: &mut TextureRegistry, frame| {
        reg.current_frame_id = frame;
        reg.apply_wanted(&wanted);
        // Read the list without taking it: a taken read stays in flight until
        // it is reported back, and would not be asked for again (TXS-BUD-008).
        let mut handles: Vec<TextureHandle> =
            reg.promotion_requests.iter().map(|&(handle, _)| handle).collect();
        handles.sort_unstable();
        handles
    };
    let exterior_generation = reg.source_generation();
    queue_floor(&mut reg, "textures/before_replacement.dds", exterior_generation);
    assert_eq!(requested(&mut reg, 10), [0], "a floor promotes under the reads it was floored with");
    // Another provider notices a replacement. The exterior worker still reads the old archive.
    COUNTER.store(1, std::sync::atomic::Ordering::Relaxed);
    queue_floor(&mut reg, "textures/retained_provider.dds", exterior_generation);
    let new_generation = reg.source_generation();
    queue_floor(&mut reg, "textures/rebuilt_provider.dds", new_generation);
    assert_eq!(requested(&mut reg, 11), [0, 1], "the old provider may promote both old floors");
    // The streamer rebuilds; its reads now come from the new file.
    reg.set_promotable_generation(1);
    assert_eq!(requested(&mut reg, 12), [2], "only the new provider's floor may promote");
}
