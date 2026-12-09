//! Dimension-8 cost probe: times the production `parse_esm` entry point on a
//! real master and prints the resulting `EsmIndex` category totals.
//!
//! Usage: cargo run --release -p byroredux-plugin --example esm_dim8_bench -- <file.esm> [mode]
//!
//! Modes (one master per process):
//! - none: parse time and category counts.
//! - `--memory [--loaded-cell <editor id>]`: the record index's heap bytes by
//!   category, placed references split by cell kind and persistence, the
//!   `PlacedRef` optional-data census and the parse's RSS peak (MRS-IDX-011,
//!   docs/prd/memory-residency.md). Heap bytes are the bytes requested from the
//!   allocator, read back as each part of the index is dropped.
//! - `--land`: the size of every `LAND` record payload as stored on disk
//!   (MRS-IDX-003). Reads the records without building the index.
//! - `--digest`: the digest of every placed reference, terrain record and
//!   decoded navmesh (MRS-IDX-005, A5), as `DIGEST\t<path>\tplaced_refs=<hex>
//!   terrain=<hex> navmeshes=<hex>`. Run before and after a change to how the
//!   index holds records; the lines must be equal
//!   (docs/engine/memory-budget.md § Record parity).

use std::alloc::{GlobalAlloc, Layout, System};
use std::collections::HashMap;
use std::mem::{size_of, take};
use std::sync::atomic::{AtomicBool, AtomicIsize, Ordering::Relaxed};

use byroredux_plugin::esm::record_digest::record_digest;
use byroredux_plugin::esm::records::{EsmIndex, parse_esm};
use byroredux_plugin::esm::{CellData, EsmReader, PlacedRef};

/// Counts live heap bytes once [`COUNTING`] is set, which only `--memory` does,
/// so the timing mode pays one load per allocation.
struct Counting;

static COUNTING: AtomicBool = AtomicBool::new(false);
static LIVE: AtomicIsize = AtomicIsize::new(0);

fn count(delta: isize) {
    if COUNTING.load(Relaxed) {
        LIVE.fetch_add(delta, Relaxed);
    }
}

// SAFETY: every call is forwarded unchanged to `System`; the counter touches no
// memory the allocator hands out.
unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        count(layout.size() as isize);
        unsafe { System.alloc(layout) }
    }
    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        count(layout.size() as isize);
        unsafe { System.alloc_zeroed(layout) }
    }
    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        count(-(layout.size() as isize));
        unsafe { System.dealloc(ptr, layout) }
    }
    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
        count(new_size as isize - layout.size() as isize);
        unsafe { System.realloc(ptr, layout, new_size) }
    }
}

#[global_allocator]
static ALLOCATOR: Counting = Counting;

/// Heap bytes `release` frees.
fn freed(release: impl FnOnce()) -> usize {
    let before = LIVE.load(Relaxed);
    release();
    (before - LIVE.load(Relaxed)).max(0) as usize
}

fn mib(bytes: usize) -> f64 {
    bytes as f64 / (1024.0 * 1024.0)
}

/// A `/proc/self/status` field in bytes; 0 where there is no procfs.
fn status_bytes(field: &str) -> usize {
    std::fs::read_to_string("/proc/self/status")
        .unwrap_or_default()
        .lines()
        .find_map(|line| line.strip_prefix(field)?.strip_prefix(':'))
        .and_then(|rest| rest.split_whitespace().next()?.parse::<usize>().ok())
        .map_or(0, |kib| kib * 1024)
}

/// The names of the optional reference data a placement carries: every field
/// but its form ids, transform, group type and flag booleans. The pattern has
/// no `..`, so a new field stops the build until it is classified here.
fn optional_data(r: &PlacedRef) -> Vec<&'static str> {
    let PlacedRef {
        form_id: _,
        base_form_id: _,
        group_type: _,
        position: _,
        rotation: _,
        scale: _,
        parent_activate_only: _,
        open_by_default: _,
        initially_disabled: _,
        starts_dead: _,
        starts_unconscious: _,
        merchant_container,
        enable_parent,
        reputation_ref,
        teleport,
        primitive,
        linked_refs,
        activate_parents,
        location_ref_types,
        rooms,
        portals,
        radius_override,
        alt_texture_ref,
        teleport_message_ref,
        texture_slot_swaps,
        emissive_light_ref,
        material_swap_ref,
        layered_material_swap_refs,
        ownership,
        script_instance,
        lock,
        water_velocity,
        item_count,
        ragdoll_pose,
        map_marker,
        audio_marker,
        encounter_zone_form, level_offset: _,
    } = r;
    let mut present = Vec::new();
    macro_rules! note {
        ($test:ident: $($field:ident),+) => {
            $(if $field.$test() {
                present.push(stringify!($field));
            })+
        };
    }
    note!(is_some: merchant_container, enable_parent, reputation_ref, teleport, primitive,
        radius_override, alt_texture_ref, teleport_message_ref, emissive_light_ref,
        material_swap_ref, ownership, script_instance, lock, water_velocity, item_count,
        map_marker, audio_marker, encounter_zone_form);
    macro_rules! note_filled {
        ($($field:ident),+) => {
            $(if !$field.is_empty() {
                present.push(stringify!($field));
            })+
        };
    }
    note_filled!(
        linked_refs,
        activate_parents,
        location_ref_types,
        rooms,
        portals,
        texture_slot_swaps,
        layered_material_swap_refs,
        ragdoll_pose
    );
    present
}

#[derive(Default)]
struct Census {
    refs: usize,
    without_optional: usize,
    by_group_type: std::collections::BTreeMap<u8, usize>,
    by_field: HashMap<&'static str, usize>,
}

impl Census {
    fn add(&mut self, r: &PlacedRef) {
        self.refs += 1;
        *self.by_group_type.entry(r.group_type).or_default() += 1;
        let present = optional_data(r);
        if present.is_empty() {
            self.without_optional += 1;
        }
        for field in present {
            *self.by_field.entry(field).or_default() += 1;
        }
    }
}

/// Drop a reference's out-of-line data, keeping the slot.
fn strip(r: &mut PlacedRef) {
    *r = PlacedRef::at(r.form_id, r.base_form_id, r.position, r.rotation);
}

/// Measure and drop the placed references of one kind of cell. A reference's
/// bytes are its inline size plus what it owns out of line; `slack` is vector
/// capacity no reference occupies. Returns the temporary references' bytes.
fn placed_refs<'a>(
    kind: &str,
    cells: impl Iterator<Item = &'a mut CellData>,
    census: &mut Census,
) -> usize {
    let mut vectors: Vec<Vec<PlacedRef>> = cells.map(|c| take(&mut c.references)).collect();
    let (mut persistent, mut temporary, mut capacity) = (0usize, 0usize, 0usize);
    for refs in &vectors {
        capacity += refs.capacity();
        for r in refs {
            census.add(r);
            if r.is_persistent() {
                persistent += 1;
            } else {
                temporary += 1;
            }
        }
    }
    // Temporary first: `strip` leaves a slot that reads as persistent.
    let temporary_owned = freed(|| {
        let refs = vectors.iter_mut().flatten();
        refs.filter(|r| !r.is_persistent()).for_each(strip);
    });
    let persistent_owned = freed(|| vectors.iter_mut().flatten().for_each(strip));
    let temporary_bytes = temporary * size_of::<PlacedRef>() + temporary_owned;
    let persistent_bytes = persistent * size_of::<PlacedRef>() + persistent_owned;
    let slack = (capacity - persistent - temporary) * size_of::<PlacedRef>();
    println!(
        "REFS\t{kind}\tcells={}\ttemporary={temporary}\ttemporary_mib={:.1}\t\
         persistent={persistent}\tpersistent_mib={:.1}\tslack_mib={:.1}",
        vectors.len(),
        mib(temporary_bytes),
        mib(persistent_bytes),
        mib(slack),
    );
    drop(vectors);
    temporary_bytes
}

fn all_cells(index: &mut EsmIndex) -> impl Iterator<Item = &mut CellData> {
    let cells = &mut index.cells;
    cells
        .cells
        .values_mut()
        .chain(
            cells
                .exterior_cells
                .values_mut()
                .flat_map(|m| m.values_mut()),
        )
        .chain(cells.worldspace_persistent_cells.values_mut())
}

fn row(category: &str, bytes: usize) {
    println!("BYTES\t{category}\t{:.1}", mib(bytes));
}

/// Take the index apart part by part, printing what each part held.
fn report_memory(mut index: EsmIndex, loaded_cell: Option<&str>) -> anyhow::Result<()> {
    let total = LIVE.load(Relaxed).max(0) as usize;
    println!("SIZE\tPlacedRef\t{}", size_of::<PlacedRef>());
    row("live_heap_after_parse", total);

    let mut census = Census::default();
    // The cell a session would hold, measured apart so the rest is "unloaded".
    if let Some(editor_id) = loaded_cell {
        let key = editor_id.to_ascii_lowercase();
        let cell = index
            .cells
            .cells
            .get_mut(&key)
            .ok_or_else(|| anyhow::anyhow!("no interior cell '{editor_id}'"))?;
        placed_refs("loaded_cell", std::iter::once(cell), &mut census);
    }
    let cells = &mut index.cells;
    let unloaded_temporary = placed_refs("interior", cells.cells.values_mut(), &mut census)
        + placed_refs(
            "exterior",
            cells
                .exterior_cells
                .values_mut()
                .flat_map(|m| m.values_mut()),
            &mut census,
        )
        + placed_refs(
            "worldspace_persistent",
            cells.worldspace_persistent_cells.values_mut(),
            &mut census,
        );
    row("temporary_refs_outside_loaded_cell", unloaded_temporary);

    println!(
        "CENSUS\trefs={}\twithout_optional_data={} ({:.1}%)",
        census.refs,
        census.without_optional,
        100.0 * census.without_optional as f64 / census.refs.max(1) as f64,
    );
    for (group_type, n) in &census.by_group_type {
        println!("CENSUS\tgroup_type={group_type}\t{n}");
    }
    let mut fields: Vec<_> = census.by_field.iter().collect();
    fields.sort_by(|a, b| b.1.cmp(a.1).then(a.0.cmp(b.0)));
    for (field, n) in fields {
        println!("CENSUS\tfield={field}\t{n}");
    }

    let terrain_cells = all_cells(&mut index)
        .filter(|c| c.landscape.is_some())
        .count();
    let terrain = freed(|| all_cells(&mut index).for_each(|c| drop(take(&mut c.landscape))));
    println!("TERRAIN\tcells={terrain_cells}\tmib={:.1}", mib(terrain));
    row("terrain", terrain);

    // The parse drains every cell's navmeshes into the index's map, so what a
    // cell still holds is the emptied vector's capacity.
    row(
        "drained_cell_navmesh_vectors",
        freed(|| all_cells(&mut index).for_each(|c| drop(take(&mut c.navmeshes)))),
    );
    row(
        "navmesh_raw_bodies",
        freed(|| {
            let navmeshes = index.navmeshes.values_mut();
            navmeshes.for_each(|n| drop(take(&mut n.packed_geometry)));
        }),
    );
    row(
        "navmeshes_decoded",
        freed(|| drop(take(&mut index.navmeshes))),
    );
    row(
        "pathgrids",
        freed(|| all_cells(&mut index).for_each(|c| drop(take(&mut c.pathgrids)))),
    );
    row(
        "cell_data_remainder",
        freed(|| {
            drop(take(&mut index.cells.cells));
            drop(take(&mut index.cells.exterior_cells));
            drop(take(&mut index.cells.worldspace_persistent_cells));
        }),
    );
    row("statics", freed(|| drop(take(&mut index.cells.statics))));
    row(
        "cell_index_other_tables",
        freed(|| drop(take(&mut index.cells))),
    );

    // One row per record map of any size; the rest are summed. A field missing
    // from this list is counted in `unlisted_fields`.
    let mut small = 0usize;
    macro_rules! maps {
        ($($field:ident),+ $(,)?) => {
            $({
                let bytes = freed(|| drop(take(&mut index.$field)));
                if mib(bytes) >= 1.0 {
                    row(stringify!($field), bytes);
                } else {
                    small += bytes;
                }
            })+
        };
    }
    maps!(
        record_types,
        deleted_record_metadata,
        partial_records,
        opaque_subrecords,
        items,
        containers,
        leveled_items,
        leveled_npcs,
        leveled_creatures,
        leveled_spells,
        npcs,
        creatures,
        races,
        classes,
        factions,
        globals,
        game_settings,
        game_settings_by_edid,
        movement_types,
        weathers,
        climates,
        weather_settings,
        scripts,
        waters,
        navi_info,
        regions,
        encounter_zones,
        condition_forms,
        keywords,
        equip_slots,
        lighting_templates,
        volumetric_lighting,
        god_rays,
        image_spaces,
        head_parts,
        eyes,
        hair,
        packages,
        quests,
        story_manager_nodes,
        scenes,
        dialogues,
        dialogue_branches,
        messages,
        perks,
        spells,
        enchantments,
        magic_effects,
        actor_values,
        activators,
        terminals,
        form_lists,
        projectiles,
        effect_shaders,
        item_mods,
        armor_addons,
        outfits,
        body_parts,
        trees,
        explosions,
        combat_styles,
        idle_animations,
        impacts,
        impact_data_sets,
        recipes,
        placed_object_keywords,
        media_locations,
        camera_shots,
        camera_paths,
        media_sets,
        music_types,
        music_tracks,
        sounds,
        grasses,
        imagespace_modifiers,
        locations,
        relationships,
        load_screens,
        ragdolls,
        soul_gems,
    );
    row("maps_under_1_mib", small);
    row("unlisted_fields", freed(|| drop(index)));
    Ok(())
}

/// Stored and decoded sizes of every `LAND` record payload.
fn report_land(bytes: &[u8]) -> anyhow::Result<()> {
    // Record flag 0x00040000: the payload is zlib-compressed.
    const COMPRESSED: u32 = 0x0004_0000;
    let mut reader = EsmReader::new(bytes);
    reader.read_file_header()?;
    let (mut stored, mut compressed, mut decoded) = (Vec::new(), 0usize, 0usize);
    reader.for_each_record(bytes.len(), Some(b"LAND"), |header, subs| {
        stored.push(header.data_size as usize);
        compressed += usize::from(header.flags & COMPRESSED != 0);
        // Six bytes of sub-record header (type and u16 size) each.
        decoded += subs.iter().map(|s| 6 + s.data.len()).sum::<usize>();
    })?;
    stored.sort_unstable();
    let at = |percent: usize| {
        let last = stored.len().saturating_sub(1);
        stored.get(last * percent / 100).copied().unwrap_or(0)
    };
    println!(
        "LAND\trecords={}\tcompressed={compressed}\tstored_min={}\tstored_p50={}\t\
         stored_p90={}\tstored_p99={}\tstored_max={}\tstored_mib={:.1}\tdecompressed_mib={:.1}",
        stored.len(),
        at(0),
        at(50),
        at(90),
        at(99),
        at(100),
        mib(stored.iter().sum()),
        mib(decoded),
    );
    Ok(())
}

fn main() -> anyhow::Result<()> {
    const USAGE: &str =
        "usage: esm_dim8_bench <file.esm> [--memory [--loaded-cell <editor id>] | --land | --digest]";
    let args: Vec<String> = std::env::args().skip(1).collect();
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    let (path, memory, land, digest, loaded_cell) = match args[..] {
        [path] => (path, false, false, false, None),
        [path, "--land"] => (path, false, true, false, None),
        [path, "--digest"] => (path, false, false, true, None),
        [path, "--memory"] => (path, true, false, false, None),
        [path, "--memory", "--loaded-cell", cell] => (path, true, false, false, Some(cell)),
        _ => anyhow::bail!(USAGE),
    };
    // Enabled after the arguments are collected, so only the parse is counted.
    COUNTING.store(memory, Relaxed);

    let t_read = std::time::Instant::now();
    let bytes = std::fs::read(path)?;
    let read_ms = t_read.elapsed().as_secs_f64() * 1000.0;
    if land {
        return report_land(&bytes);
    }

    let t = std::time::Instant::now();
    let index = parse_esm(&bytes)?;
    let parse_ms = t.elapsed().as_secs_f64() * 1000.0;
    if digest {
        println!("DIGEST\t{path}\t{}", record_digest(&index));
        return Ok(());
    }

    let interior = index.cells.cells.len();
    let exterior: usize = index.cells.exterior_cells.values().map(|m| m.len()).sum();
    let file_len = bytes.len();
    println!(
        "BENCH\t{}\t{}\t{:.1}\t{:.1}\t{:?}\t{}\t{}\t{}\t{}\t{}",
        path,
        file_len,
        read_ms,
        parse_ms,
        index.game,
        index.total(),
        interior,
        exterior,
        index.cells.statics.len(),
        index.navmeshes.len(),
    );
    println!("{}", index.category_breakdown());
    if memory {
        drop(bytes);
        let peak = status_bytes("VmHWM");
        let after = status_bytes("VmRSS");
        println!(
            "PARSE_RSS\tpeak_mib={:.0}\tafter_mib={:.0}\tpeak_minus_after_over_file={:.2}",
            mib(peak),
            mib(after),
            peak.saturating_sub(after) as f64 / file_len as f64,
        );
        return report_memory(index, loaded_cell);
    }
    // Keep the index alive across the RSS high-water mark.
    std::hint::black_box(&index);
    Ok(())
}
