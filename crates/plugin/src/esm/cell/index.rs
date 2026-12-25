//! The cell-parse result index and its merge machinery, extracted from
//! ../mod.rs (#5805 type-hub split).
//!
//! Types: `EsmCellIndex` (+ `cell_by_form_id` / `merge_from` /
//! `locate_refr`), `CellLocator`, `CellRef` / `OwnedCellRef`, and the
//! `parse_esm_cells*` entry points.

use super::worldspace::PNAM_INHERIT_LAND;
use super::cell_data::ReferenceSlot;
use super::{CellData, PlacedRef, ReleasedRef, StaticObject, TextureSet, WorldspaceRecord};
use crate::esm::reader::PartialFormPayloads;
use anyhow::Result;
use byroredux_core::math::coord::EXTERIOR_CELL_UNITS;
use std::collections::{HashMap, HashSet};

// xEdit's partial-form conflict view resolves an omitted element from the
// preceding override (Core/wbConflict.pas, vnfIsPartialForm). Keep the tag
// checks at the fold, where both decoded records use global FormIDs.
macro_rules! inherit_omitted {
    ($carried:expr, $previous:ident, $partial:ident; $($tag:literal => $($field:ident),+);+ $(;)?) => {
        $(
            if !$carried.contains($tag) {
                $($partial.$field.clone_from(&$previous.$field);)+
            }
        )+
    };
}

fn inherit_partial_cell(previous: &CellData, partial: &mut CellData, carried: &[[u8; 4]]) {
    inherit_omitted!(carried, previous, partial;
        b"EDID" => editor_id;
        b"FULL" => display_name;
        b"DATA" => show_sky, has_water;
        b"XCLC" => grid, land_flags;
        b"XCLL" => lighting;
        b"XCIM" => image_space_form;
        b"XCWT" => water_type_form;
        b"XCAS" => acoustic_space_form;
        b"XCMO" => music_type_form;
        b"XCMT" => music_type_enum;
        b"XCCM" => climate_override, sky_region;
        b"XGDR" => god_rays_form;
        b"XLCN" => location_form;
        b"XEZN" => encounter_zone_form;
        b"XCLR" => regions;
        b"LTMP" => lighting_template_form;
        b"RCLR" => regional_color_override;
        b"XCRI" => precombined_mesh_hashes, absorbed_ref_bakes;
    );
    // The decoder already classifies default-water placeholders as omitted
    // and an authored dry sentinel as explicit with no height.
    if !partial.water_height_is_explicit {
        partial.water_height = previous.water_height;
        partial.water_height_is_explicit = previous.water_height_is_explicit;
    }
    if !carried.iter().any(|tag| matches!(tag, b"XOWN" | b"XRNK" | b"XGLB")) {
        partial.ownership.clone_from(&previous.ownership);
    }
}

fn inherit_partial_worldspace(
    previous: &WorldspaceRecord,
    partial: &mut WorldspaceRecord,
    carried: &[[u8; 4]],
) {
    inherit_omitted!(carried, previous, partial;
        b"NAM0" => usable_min;
        b"NAM9" => usable_max;
        b"WNAM" => parent_worldspace;
        b"PNAM" => parent_flags;
        b"INAM" => image_space_form;
        b"ZNAM" => default_music;
        b"XLCN" => location_form;
        b"SNAM" => music_category;
        b"NAM2" => water_form;
        b"DNAM" => default_water_height;
        b"ICON" => map_texture;
        b"DATA" => flags;
        b"NAM3" => lod_water_form;
        b"NAMA" => distant_lod_multiplier;
        b"NAM4" => lod_water_height;
    );
}

/// Result of parsing an ESM file for cell loading.
#[derive(Debug, Default)]
pub struct EsmCellIndex {
    /// Interior cells, keyed by canonical lookup ID (lowercase). Authored
    /// EditorIDs remain the human-facing key; cells without EDID use the
    /// stable `cell_<FORMID>` identity produced by
    /// [`canonical_interior_cell_id`].
    pub cells: HashMap<String, CellData>,
    /// Exterior cells, keyed by (worldspace_name_lowercase, (grid_x, grid_y)).
    pub exterior_cells: HashMap<String, HashMap<(i32, i32), CellData>>,
    /// The one persistent CELL owned by each worldspace, keyed by the
    /// lowercased worldspace editor ID. Persistent exterior references are
    /// not tied to a streamed `(x, y)` tile: quest actors such as Skyrim's
    /// Hadvar and Ralof live here and must remain instantiated while the
    /// worldspace is active.
    pub worldspace_persistent_cells: HashMap<String, CellData>,
    /// All base object records with model paths, keyed by form ID.
    pub statics: HashMap<u32, StaticObject>,
    /// Landscape texture definitions: LTEX form ID → diffuse texture path.
    /// Resolved via LTEX.TNAM → TXST.TX00 (FO3+) or LTEX.ICON (Oblivion).
    pub landscape_textures: HashMap<u32, String>,
    /// Full landscape material sets keyed by LTEX form ID. FO3+ LTEX records
    /// point at TXST records through TNAM; retaining that association lets
    /// LAND consume the normal/specular channels instead of collapsing the
    /// terrain material back to TX00 diffuse-only. Oblivion ICON-authored
    /// LTEX records have no sibling TXST and therefore do not enter this map.
    pub landscape_texture_sets: HashMap<u32, TextureSet>,
    /// LTEX form ID → the TXST form ID its `TNAM` names (FO3+), kept
    /// unresolved so the join that fills `landscape_textures` and
    /// `landscape_texture_sets` runs against the merged load order.
    ///
    /// #6036 — the join used to run per plugin against that plugin's own
    /// TXSTs and then drop this map, so a DLC LTEX naming a master TXST never
    /// resolved: Honest Hearts' `ScrubBarrenWastes02GrassMix` (TNAM =
    /// `FalloutNV.esm` 0x000357BD) lost its 550 ATXT layers in Zion.
    /// [`Self::resolve_landscape_texture_sets`] re-runs it after every merge.
    pub landscape_texture_txsts: HashMap<u32, u32>,
    /// Authored vegetation mapping: LTEX form ID → the LTEX's `GNAM`
    /// grass references, in authored order.
    ///
    /// #4642 — xEdit defines the grasses as an array
    /// (`wbRArrayS('Grasses', wbFormIDCk(GNAM, 'Grass', [GRAS]))`): 151
    /// of 184 grass-bearing vanilla LTEXs author 2–4 species, which the
    /// old single-`u32` map silently collapsed to the last one. The
    /// reference list is kept independently of the texture-set lookup
    /// because a landscape layer can legitimately have associated grass
    /// models while its texture is unavailable (and conversely).
    /// Consumers must remap the LAND layer's LTEX form ID through this
    /// table before selecting authored ground-cover models.
    pub landscape_grasses: HashMap<u32, Vec<u32>>,
    /// LTEX form ID → the LTEX's editor ID (`EDID`).
    ///
    /// #4899 — the ground-cover affinity table (`groundcover_translate`,
    /// `exal-groundcover.md` §12.1) was derived by tokenising LTEX editor
    /// IDs, and its strongest rule is a `NoGrass` suffix. Grass/NoGrass
    /// variants of one landscape share a diffuse texture, so classifying the
    /// texture path instead inverted every such pair. LTEX records without
    /// an `EDID` are absent here.
    pub landscape_texture_names: HashMap<u32, String>,
    /// Full decoded WRLD records, keyed by lowercased EDID. The
    /// `worldspace_climates` map below carries only the CLMT FormID;
    /// `worldspaces` is the canonical exterior-render entry point and
    /// carries every other authored field (parent, bounds, flags, water, music, map). See
    /// audit OBL-D3-NEW-01 / #965.
    pub worldspaces: HashMap<String, WorldspaceRecord>,
    /// Worldspace climate form IDs: worldspace_name_lowercase → CLMT form ID.
    /// Extracted from the WRLD record's CNAM sub-record; consumed by
    /// `env_translate::climate::resolve_worldspace_climate`.
    pub worldspace_climates: HashMap<String, u32>,
    /// Full TXST records keyed by form ID — all 8 texture slots
    /// (diffuse/normal/glow/parallax/env/env_mask/inner/specular).
    /// Pre-#357 only the diffuse slot was retained (via the
    /// `landscape_textures` LTEX→TXST.TX00 path). See audit S6-11. No
    /// REFR sub-record overrides a placement's textures with one: the
    /// `XATO` / `XTXR` reads were dropped because no game writes them
    /// that way (#7944).
    pub texture_sets: HashMap<u32, TextureSet>,
    /// FO4+ SCOL (Static Collection) records keyed by form ID —
    /// each packages N child base forms + per-child placement arrays.
    /// Pre-#405 every SCOL was routed through the MODL-only parser
    /// and the 15,878 ONAM/DATA placement entries in vanilla
    /// Fallout4.esm were silently discarded. Vanilla rendering
    /// mostly worked via the cached combined mesh at
    /// `SCOL\Fallout4.esm\CM*.NIF`, but mod-added SCOLs (which
    /// rarely ship a CM-file — previsibine is author-gated) rendered
    /// as nothing. The cell loader expands an SCOL REFR into N
    /// synthetic placed refs when the cached NIF is unavailable.
    /// See audit FO4-D4-C2.
    pub scols: HashMap<u32, crate::esm::records::ScolRecord>,
    /// FO4+ pack-in (PKIN) bundles keyed by form ID. PKIN records
    /// group LVLI / CONT / STAT / MSTT children via `CNAM` sub-records
    /// so level designers can drop a reusable "generic workbench loot"
    /// bundle as a single REFR. The cell loader expands a PKIN REFR
    /// into one synthetic placement per `contents` entry at the outer
    /// REFR's transform (analogous to the SCOL expansion in
    /// `expand_scol_placements`). Pre-#589 all 872 vanilla Fallout4.esm
    /// PKIN records were silently dropped because they were routed
    /// through the MODL-only parser (PKIN carries no MODL).
    /// See audit FO4-DIM4-03 / #589.
    pub packins: HashMap<u32, crate::esm::records::PkinRecord>,
    /// FO4+ MOVS (Movable Static) records keyed by form ID. Visually
    /// identical to STAT (one `MODL` pointer); MOVS distinguishes
    /// itself by being driven by Havok at runtime — the referenced
    /// mesh's `bhk` collision chain produces dynamic rigid-body motion
    /// when the cell is alive. Pre-#588 MOVS was routed through the
    /// MODL-only catch-all alongside STAT/FURN/etc., which preserved
    /// visual placement (REFRs targeting MOVS form IDs still rendered
    /// the right mesh) but silently dropped the distinguishing
    /// `LNAM` / `ZNAM` / `DEST` / `VMAD` sub-records. The dedicated
    /// parser captures those into [`MovableStaticRecord`](crate::esm::records::MovableStaticRecord)
    /// here pending physics / sound / destruction subsystems.
    ///
    /// Vanilla `Fallout4.esm` itself ships zero MOVS records — the
    /// impact is on DLC / mod content authoring breakable furniture,
    /// deployable workshop objects, and physics-puzzle props. See
    /// audit `FO4-DIM4-02` / #588.
    pub movables: HashMap<u32, crate::esm::records::MovableStaticRecord>,
    /// FO4+ MSWP (Material Swap) records keyed by form ID. Each
    /// authors a list of `(source.bgsm/.bgem → target.bgsm/.bgem,
    /// optional intensity)` substitutions plus an optional path-prefix
    /// filter. REFR `XMSP` sub-records (FO4-DIM6-02 stage 2) point at
    /// an MSWP form ID and the cell loader looks the table up here to
    /// substitute the base mesh's materials per REFR. Without MSWP every
    /// vanilla Raider armour, settlement clutter colour-variant, and
    /// Vault decay overlay renders identically across REFRs.
    ///
    /// Vanilla `Fallout4.esm` ships ~2,500 MSWP records — see audit
    /// FO4-DIM6-05 / #590.
    pub material_swaps: HashMap<u32, crate::esm::records::MaterialSwapRecord>,
    /// Starfield LMSW (Layered Material Swap) records keyed by form ID
    /// (#5757) — the swap tables REFR `XLMS` lists point at. Vanilla
    /// `Starfield.esm` ships 12,966; resolve a REFR's list through
    /// [`EsmCellIndex::layered_material_swap_entries`].
    pub layered_material_swaps: HashMap<u32, crate::esm::records::LayeredMaterialSwapRecord>,
    /// LTEX form ID → its Havok data (`HNAM` / `MNAM`, #6048): the
    /// ground material, friction and restitution the terrain collider of a
    /// tile painted with the texture carries.
    pub landscape_texture_havok: HashMap<u32, super::LandscapeTextureHavok>,
    /// MATT form ID → the Havok surface material id its name hashes to
    /// (#6048): what an LTEX `MNAM` resolves through. Skyrim and FO4 — see
    /// `support::matt_havok_material` for the sources and why Starfield
    /// stays empty.
    pub material_type_havok: HashMap<u32, u32>,
    /// Starfield MTPT (Material Path) form ID → its `Material` path
    /// (#5757): the source an LMSW entry names through
    /// `KeyMaterialPathForm`. Vanilla `Starfield.esm` ships 877.
    pub material_path_forms: HashMap<u32, String>,
    /// CELL form ID → where that cell lives in the three CELL maps above,
    /// built on first use by [`EsmCellIndex::cell_by_form_id`] and cleared
    /// by [`EsmCellIndex::merge_from`] (#5489). Crate-private: it is derived
    /// state, so it is neither parsed nor documented as index content.
    pub(crate) cell_form_id_lookup: std::sync::OnceLock<HashMap<u32, CellLocator>>,
    /// The locator: placed REFR form ID → its cell and its place among that
    /// cell's references. Built on first use by
    /// [`EsmCellIndex::locate_refr`] and cleared by
    /// [`EsmCellIndex::merge_from`] (#6125). Derived state like
    /// `cell_form_id_lookup`; the `mem:` line reports it as its own field
    /// (MRS-G-007).
    pub(crate) refr_lookup: std::sync::OnceLock<RefLocator>,
    /// How each plugin's records are read again, indexed by the plugin's
    /// load-order position (`RefSource::plugin`). `None` for a plugin nothing
    /// can read again; the references it placed stay held. The locator resolves
    /// a reference whose cell has released its references through these
    /// (MRS-IDX-006, -007).
    pub plugin_sources: Vec<Option<std::sync::Arc<super::PluginDecoder>>>,
    /// What the walks over every cell read from placed references
    /// (MRS-IDX-009). Built on first use, and before any cell releases a
    /// reference; cleared with the locator.
    pub(crate) placement_facts: std::sync::OnceLock<super::PlacementFacts>,
}

/// The locator behind [`EsmCellIndex::locate_refr`]: one entry per placed
/// REFR, pointing into a table with one slot per CELL (so a cell's key is
/// stored once, not once per reference). MRS-IDX-007's "one locator".
#[derive(Debug, Default)]
pub(crate) struct RefLocator {
    cells: Vec<CellLocator>,
    refs: HashMap<u32, LocatorEntry>,
}

/// Where one placed REFR is: in which cell, and at which position among
/// that cell's references.
#[derive(Debug, Clone, Copy)]
pub(crate) struct LocatorEntry {
    /// Index into [`RefLocator::cells`].
    cell: u32,
    /// Index among the cell's references, counting the released ones.
    position: u32,
}

impl RefLocator {
    /// Heap bytes the locator holds, for the `mem:` line.
    pub(crate) fn heap_bytes(&self) -> usize {
        self.refs.capacity() * (std::mem::size_of::<u32>() + std::mem::size_of::<LocatorEntry>() + 1)
            + self.cells.capacity() * std::mem::size_of::<CellLocator>()
            + self
                .cells
                .iter()
                .map(|cell| match cell {
                    CellLocator::Interior(key) | CellLocator::WorldspacePersistent(key) => key.capacity(),
                    CellLocator::Exterior(worldspace, _) => worldspace.capacity(),
                })
                .sum::<usize>()
    }
}

/// Where one CELL sits in an [`EsmCellIndex`] (see
/// [`EsmCellIndex::cell_by_form_id`]).
#[derive(Debug, Clone)]
pub(crate) enum CellLocator {
    Interior(String),
    Exterior(String, (i32, i32)),
    WorldspacePersistent(String),
}

/// Merge an override cell's REFRs onto its base in place: start from the
/// base cell's `references` and overlay `over`'s by REFR FormID
/// (last-write-wins per REFR), appending FormIDs the base didn't have. The
/// result becomes `over.references`, so the caller can then insert `over`
/// (which keeps the override's CELL-level fields) over the base.
///
/// A Bethesda DLC override CELL is a *partial* record — it re-emits only the
/// REFRs it adds or changes — so the whole-vec replacement this fixes
/// dropped every base REFR the DLC didn't re-emit (#1546). Deleted-REFR
/// tombstones (the 0x20 Deleted flag) are skipped at the REFR walk
/// (`walkers.rs`, `RECORD_FLAG_DELETED`, resolved #1660) and never appear in
/// `over` at all — this paragraph describes PLACEMENTS only; the parallel
/// story for base records is `EsmIndex::prune_deleted_records` (#3543),
/// which is a different mechanism reached through
/// `EsmIndex::deleted_record_metadata` — `deleted` (`over`'s own `CellData::deleted_refs`, EX-09/17
/// item 7 / #2370) is the separate signal that removes any matching FormID
/// `base` still carries, so a DLC that *deletes* a base-master REFR no
/// longer leaves the base copy resident across the merge (pre-fix, only the
/// single-plugin case — nothing to place either way — was actually correct;
/// the cross-plugin case silently kept the base copy, since the deletion
/// left no trace once the DLC's own `over.references` no longer mentioned
/// the FormID at all). FormID `0` (legacy fixtures with no REFR identity) is
/// never keyed — those refs always append, so distinct unnamed refs can't
/// collapse onto each other.
fn merge_placed_references(base: &[PlacedRef], over: &mut Vec<PlacedRef>, deleted: &[u32]) {
    let mut merged = base.to_vec();
    if !deleted.is_empty() {
        let tombstoned: HashSet<u32> = deleted.iter().copied().collect();
        merged.retain(|r| r.form_id == 0 || !tombstoned.contains(&r.form_id));
    }
    let mut by_form: HashMap<u32, usize> = merged
        .iter()
        .enumerate()
        .filter(|(_, r)| r.form_id != 0)
        .map(|(i, r)| (r.form_id, i))
        .collect();
    for over_ref in over.drain(..) {
        if over_ref.form_id != 0 {
            if let Some(&i) = by_form.get(&over_ref.form_id) {
                merged[i] = over_ref;
                continue;
            }
            by_form.insert(over_ref.form_id, merged.len());
        }
        merged.push(over_ref);
    }
    *over = merged;
}

/// Whether `over`, folded onto `base`, leaves the cell's precombine stale (LMC-REC-012, #7615).
///
/// The winning CELL record carries the `XCRI` list, so a plugin that re-bakes (a different hash or
/// absorbed-ref list, or none) replaces the old bake and ends staleness. A plugin that copies the
/// list forward keeps the old bake, and then stale means that it changed or deleted a placement the bake
/// absorbed: the bake draws the old position and the placed reference draws the new one. A
/// placement the bake does not absorb (a door, an actor, a new reference) leaves it valid. The
/// check is conservative where the data cannot tell: it never reads the geometry, so a
/// copied-forward list with a moved absorbed reference counts as stale even when the move is
/// invisible.
///
/// A plugin can also change, move or delete an absorbed placement without overriding the cell that
/// baked it; [`EsmCellIndex::merge_from`] marks that case (#7731).
///
/// Must run before [`merge_cell_references`] drains `over.references`.
fn precombine_stale_after(base: &CellData, over: &CellData) -> bool {
    if base.precombined_mesh_hashes != over.precombined_mesh_hashes
        || base.absorbed_ref_bakes != over.absorbed_ref_bakes
    {
        return false;
    }
    if base.precombine_stale {
        return true;
    }
    if over.absorbed_ref_bakes.is_empty() {
        return false;
    }
    let absorbed: HashSet<u32> = over.absorbed_ref_bakes.iter().map(|(form, _)| *form).collect();
    over.references.iter().any(|r| absorbed.contains(&r.form_id))
        || over.deleted_refs.iter().any(|form| absorbed.contains(form))
}

fn merge_cell_references(base: &CellData, over: &mut CellData) {
    merge_placed_references(&base.references, &mut over.references, &over.deleted_refs);
}

/// Canonical human/CLI identity for an interior CELL. FO4 legitimately ships
/// interiors without EDID, so FormID is the stable fallback rather than a
/// reason to discard the record and its child hierarchy.
pub(crate) fn canonical_interior_cell_id(form_id: u32, editor_id: &str) -> String {
    if editor_id.is_empty() {
        format!("cell_{form_id:08X}")
    } else {
        editor_id.to_string()
    }
}

/// The map key for interior CELL `form_id`, named `editor_id` (already canonical), in `cells`: its case-folded editor
/// ID, unless a different CELL form already holds that key. Then the cell keeps `previous`, the key it already has, or
/// takes its form-ID key, so neither cell replaces the other. A CELL's identity is its FormID; an editor ID is a name
/// two cells can share (LMC-REC-011). Keying by name alone made the later cell erase the earlier one with every
/// reference in it: Far Harbor's `TestTony` and Nuka-World's `TestCory01` erased Automatron's cells of the same names
/// (619 placements). The first holder keeps the name, so a name lookup (`--cell`, `coc`) finds the cell it found before
/// the later plugin loaded; every FormID lookup (doors, XTEL, `cell_by_form_id`) reaches both.
pub(crate) fn interior_cell_key(
    cells: &HashMap<String, CellData>,
    form_id: u32,
    editor_id: &str,
    previous: Option<&str>,
) -> String {
    let named = editor_id.to_ascii_lowercase();
    match cells.get(&named) {
        Some(holder) if holder.form_id != form_id => {
            let key = previous
                .filter(|previous| *previous != named)
                .map(str::to_owned)
                .unwrap_or_else(|| canonical_interior_cell_id(form_id, "").to_ascii_lowercase());
            log::warn!(
                "interior CELL {form_id:08X} '{editor_id}' shares its editor ID with CELL {:08X}; both kept, \
                 {form_id:08X} keyed '{key}'",
                holder.form_id
            );
            key
        }
        _ => named,
    }
}

fn is_synthetic_interior_cell_id(form_id: u32, editor_id: &str) -> bool {
    editor_id.eq_ignore_ascii_case(&canonical_interior_cell_id(form_id, ""))
}

fn merge_navmeshes(
    base: &[crate::esm::records::NavmRecord],
    over: &mut Vec<crate::esm::records::NavmRecord>,
) {
    let mut merged = base.to_vec();
    let mut by_form: HashMap<u32, usize> = merged
        .iter()
        .enumerate()
        .filter(|(_, navm)| navm.form_id != 0)
        .map(|(index, navm)| (navm.form_id, index))
        .collect();
    for over_navm in over.drain(..) {
        if over_navm.form_id != 0 {
            if let Some(&index) = by_form.get(&over_navm.form_id) {
                merged[index] = over_navm;
                continue;
            }
            by_form.insert(over_navm.form_id, merged.len());
        }
        merged.push(over_navm);
    }
    *over = merged;
}

/// Merge a path grid list the way [`merge_navmeshes`] does: overlay `over`'s
/// by record FormID on the base's, appending FormIDs the base didn't have.
fn merge_pathgrids(
    base: &[crate::esm::records::PathGridRecord],
    over: &mut Vec<crate::esm::records::PathGridRecord>,
) {
    let mut merged = base.to_vec();
    let mut by_form: HashMap<u32, usize> = merged
        .iter()
        .enumerate()
        .filter(|(_, grid)| grid.form_id != 0)
        .map(|(index, grid)| (grid.form_id, index))
        .collect();
    for over_grid in over.drain(..) {
        if over_grid.form_id != 0 {
            if let Some(&index) = by_form.get(&over_grid.form_id) {
                merged[index] = over_grid;
                continue;
            }
            by_form.insert(over_grid.form_id, merged.len());
        }
        merged.push(over_grid);
    }
    *over = merged;
}

/// Apply Bethesda's CELL override contract at the parser boundary (#6086).
///
/// A plugin that overrides a CELL carries the whole CELL *record* — the CK
/// rewrites it — and the winning override replaces it, so a sub-record the
/// override omits is omitted on purpose: Update.esm drops `XCWT` from 28
/// marsh/river cells, a DLC drops `XCRI` to disable a cell's precombine.
/// Every CELL-record field therefore comes from `over` as parsed.
///
/// Only the cell's *child records* are separate records with their own
/// override chain, so only they inherit from `base` (#1546): the placed
/// references (with the incoming tombstones applied), the landscape, the
/// navmeshes and the pathgrids. The one identity-level exception is an EDID
/// the override doesn't carry (FO4 ships EDID-less interiors, #2911), where
/// the base's name stays so the cell keeps its alias.
///
/// The destructure of `base` has no `..`: a new `CellData` field is a
/// compile error here, forcing the inherit-or-not decision, as in
/// [`EsmCellIndex::merge_from`] (#4904).
pub(super) fn merge_cell_override(base: &CellData, over: &mut CellData) {
    let CellData {
        // Identity — the override is the same CELL by construction.
        form_id: _,
        editor_id: base_editor_id,
        is_interior: _,
        // CELL-record fields: the winning override's, absent or not.
        display_name: _,
        show_sky: _,
        has_water: _,
        grid: _,
        land_flags: _,
        lighting: _,
        water_height: _,
        water_height_is_explicit: _,
        image_space_form: _,
        water_type_form: _,
        acoustic_space_form: _,
        music_type_form: _,
        music_type_enum: _,
        climate_override: _,
        sky_region: _,
        god_rays_form: _,
        location_form: _,
        encounter_zone_form: _,
        regions: _,
        lighting_template_form: _,
        ownership: _,
        regional_color_override: _,
        precombined_mesh_hashes: _,
        absorbed_ref_bakes: _,
        // Transient to the one plugin that produced it; consumed by
        // `merge_placed_references` below.
        deleted_refs: _,
        // Computed from both sides below, never copied.
        precombine_stale: _,
        // Child records: separate records with their own override chain.
        references: _,
        // Both cells hold their references at the fold; they are released after the last one.
        released: _,
        landscape: base_landscape,
        navmeshes: base_navmeshes,
        pathgrids: base_pathgrids,
    } = base;
    if is_synthetic_interior_cell_id(over.form_id, &over.editor_id) && !base_editor_id.is_empty() {
        over.editor_id.clone_from(base_editor_id);
    }
    // Before the reference fold: it needs this plugin's own placements, not the merged list.
    over.precombine_stale = precombine_stale_after(base, over);
    merge_cell_references(base, over);
    if over.landscape.is_none() {
        over.landscape.clone_from(base_landscape);
    }
    merge_navmeshes(base_navmeshes, &mut over.navmeshes);
    merge_pathgrids(base_pathgrids, &mut over.pathgrids);
}

impl EsmCellIndex {
    /// Fill omitted header fields before the ordinary child-record fold.
    pub(crate) fn inherit_partial_forms(
        &mut self,
        base: &mut Self,
        forms: &mut PartialFormPayloads,
    ) {
        let fields = &forms.fields;
        if fields.is_empty() {
            return;
        }
        self.inherit_partial_worldspaces(base, fields);

        for (form_id, cell) in std::mem::take(&mut forms.unkeyed_cells) {
            // An exterior sub-block spans several tiles. Its label alone
            // cannot identify the exact tile without XCLC.
            if base.cell_by_form_id(form_id).is_some()
                && let Some(CellLocator::Exterior(world, coord)) = base
                    .cell_form_id_lookup
                    .get()
                    .and_then(|lookup| lookup.get(&form_id))
            {
                self.exterior_cells
                    .entry(world.clone())
                    .or_default()
                    .entry(*coord)
                    .or_insert(cell);
            } else {
                log::warn!(
                    "Partial exterior CELL {form_id:08X} has no XCLC or earlier exterior tile"
                );
            }
        }

        for cell in self
            .cells
            .values_mut()
            .chain(
                self.exterior_cells
                    .values_mut()
                    .flat_map(HashMap::values_mut),
            )
            .chain(self.worldspace_persistent_cells.values_mut())
        {
            if let Some(carried) = fields.get(&cell.form_id)
                && let Some(previous) = base.cell_by_form_id(cell.form_id)
            {
                inherit_partial_cell(previous, cell, carried);
            }
        }
    }

    fn inherit_partial_worldspaces(
        &mut self,
        base: &mut Self,
        fields: &HashMap<u32, Vec<[u8; 4]>>,
    ) {
        let mut partial_keys: Vec<_> = self
            .worldspaces
            .iter()
            .filter(|(_, world)| fields.contains_key(&world.form_id))
            .map(|(key, _)| key.clone())
            .collect();
        if partial_keys.is_empty() {
            return;
        }
        partial_keys.sort_unstable();
        let mut previous_keys: HashMap<_, _> = base
            .worldspaces
            .iter()
            .map(|(key, world)| (world.form_id, key.clone()))
            .collect();
        for key in partial_keys {
            let Some(mut partial) = self.worldspaces.remove(&key) else {
                continue;
            };
            let Some(previous_key) = previous_keys.get(&partial.form_id) else {
                if partial.editor_id.is_empty() {
                    self.exterior_cells.remove(&key);
                    self.worldspace_persistent_cells.remove(&key);
                    self.worldspace_climates.remove(&key);
                    log::warn!(
                        "Partial WRLD {:08X} has no EDID or earlier worldspace",
                        partial.form_id
                    );
                } else {
                    self.worldspaces.insert(key, partial);
                }
                continue;
            };
            let previous = &base.worldspaces[previous_key];
            let carried = &fields[&partial.form_id];
            inherit_partial_worldspace(previous, &mut partial, carried);

            // EDID is the public lookup key, but FormID is the identity.
            // Rename the world and all of its cell buckets together.
            let destination = if partial.editor_id.is_empty()
                || base
                    .worldspaces
                    .get(&key)
                    .is_some_and(|world| world.form_id != partial.form_id)
            {
                partial.editor_id.clone_from(&previous.editor_id);
                self.move_world_children(&key, previous_key);
                previous_key.clone()
            } else {
                if key != *previous_key {
                    let previous = base
                        .worldspaces
                        .remove(previous_key)
                        .expect("previous WRLD key");
                    base.worldspaces.insert(key.clone(), previous);
                    base.move_world_children(previous_key, &key);
                }
                key
            };
            if carried.contains(b"CNAM")
                && self
                    .worldspace_climates
                    .get(&destination)
                    .is_none_or(|&id| id == 0)
            {
                self.worldspace_climates.remove(&destination);
                base.worldspace_climates.remove(&destination);
            }
            previous_keys.insert(partial.form_id, destination.clone());
            self.worldspaces.insert(destination, partial);
        }
    }

    fn move_world_children(&mut self, from: &str, to: &str) {
        if from == to {
            return;
        }
        if let Some(cells) = self.exterior_cells.remove(from) {
            self.exterior_cells
                .entry(to.into())
                .or_default()
                .extend(cells);
        }
        if let Some(cell) = self.worldspace_persistent_cells.remove(from) {
            self.worldspace_persistent_cells.insert(to.into(), cell);
        }
        if let Some(climate) = self.worldspace_climates.remove(from) {
            self.worldspace_climates.insert(to.into(), climate);
        }
        self.cell_form_id_lookup = std::sync::OnceLock::new();
        self.refr_lookup = std::sync::OnceLock::new();
        self.placement_facts = std::sync::OnceLock::new();
    }

    /// #5757 — flatten a REFR's `XLMS` list into MSWP-shaped swap
    /// entries for the cell loader's shared per-shape swap path, in
    /// application order (the consumer applies later-wins): for each
    /// listed LMSW, its `SwapsCollection` members (recursively, in
    /// order), then its own entries. An entry's source is its inline
    /// `Key`, else its MTPT's `Material`; an entry with neither, and an
    /// unknown LMSW form, contribute nothing. A collection that names an
    /// LMSW already on the current chain, or nests past
    /// `MAX_LMSW_NESTING`, is cut there.
    ///
    /// Members-before-own is not sourced: it only decides which swap wins
    /// when a record's own entry and a member's share a source, and 13 of
    /// vanilla's 12,966 records carry both lists.
    pub fn layered_material_swap_entries(
        &self,
        forms: &[u32],
    ) -> Vec<crate::esm::records::MaterialSwapEntry> {
        const MAX_LMSW_NESTING: usize = 16;
        fn visit(
            index: &EsmCellIndex,
            form: u32,
            chain: &mut Vec<u32>,
            out: &mut Vec<crate::esm::records::MaterialSwapEntry>,
        ) {
            if chain.len() >= MAX_LMSW_NESTING || chain.contains(&form) {
                return;
            }
            let Some(record) = index.layered_material_swaps.get(&form) else {
                return;
            };
            chain.push(form);
            for &member in &record.swaps_collection {
                visit(index, member, chain, out);
            }
            chain.pop();
            for entry in &record.entries {
                let source = if entry.key.is_empty() {
                    entry
                        .key_material_path_form
                        .and_then(|mtpt| index.material_path_forms.get(&mtpt))
                        .cloned()
                        .unwrap_or_default()
                } else {
                    entry.key.clone()
                };
                if source.is_empty() {
                    continue;
                }
                out.push(crate::esm::records::MaterialSwapEntry {
                    source,
                    target: entry.override_material_path.clone(),
                    color_remap_index: None,
                });
            }
        }
        let mut out = Vec::new();
        let mut chain = Vec::new();
        for &form in forms {
            visit(self, form, &mut chain, &mut out);
        }
        out
    }

    /// Join `landscape_texture_txsts` against `texture_sets`: every
    /// TNAM-authored LTEX gets its TXST's full set and its TX00 diffuse path.
    ///
    /// Authoritative for those LTEXs, so an override that re-points `TNAM`
    /// replaces what an earlier plugin's TNAM resolved — including dropping it
    /// when the new TXST has no diffuse or is not loaded. ICON-authored
    /// (Oblivion) LTEXs are not in the map and keep their direct path.
    pub(crate) fn resolve_landscape_texture_sets(&mut self) {
        for (&ltex_id, txst_id) in &self.landscape_texture_txsts {
            let set = self.texture_sets.get(txst_id);
            match set.and_then(|s| s.diffuse.as_ref()) {
                Some(diffuse) => {
                    self.landscape_textures.insert(ltex_id, diffuse.clone());
                }
                None => {
                    self.landscape_textures.remove(&ltex_id);
                }
            }
            match set {
                Some(set) => {
                    self.landscape_texture_sets.insert(ltex_id, set.clone());
                }
                None => {
                    self.landscape_texture_sets.remove(&ltex_id);
                }
            }
        }
    }

    /// The CELL record with `form_id`, wherever it is filed (interior,
    /// exterior grid tile, or a worldspace's persistent cell), in O(1).
    ///
    /// No CELL map is keyed by form ID — `cells` is keyed by canonical lookup
    /// ID, `exterior_cells` by worldspace + grid — so a form-ID reference to
    /// a CELL (a PKIN's `CNAM` template cell, #5489) used to cost a scan of
    /// every CELL per lookup. The first call builds the lookup; it is stale
    /// if the CELL maps are edited afterwards, so build the index first
    /// ([`Self::merge_from`] clears it).
    pub fn cell_by_form_id(&self, form_id: u32) -> Option<&CellData> {
        let lookup = self.cell_form_id_lookup.get_or_init(|| {
            let mut map = HashMap::with_capacity(
                self.cells.len()
                    + self
                        .exterior_cells
                        .values()
                        .map(HashMap::len)
                        .sum::<usize>()
                    + self.worldspace_persistent_cells.len(),
            );
            for (key, cell) in &self.cells {
                map.insert(cell.form_id, CellLocator::Interior(key.clone()));
            }
            for (world, grid) in &self.exterior_cells {
                for (&xy, cell) in grid {
                    map.insert(cell.form_id, CellLocator::Exterior(world.clone(), xy));
                }
            }
            for (world, cell) in &self.worldspace_persistent_cells {
                map.insert(
                    cell.form_id,
                    CellLocator::WorldspacePersistent(world.clone()),
                );
            }
            map
        });
        match lookup.get(&form_id)? {
            CellLocator::Interior(key) => self.cells.get(key),
            CellLocator::Exterior(world, xy) => self.exterior_cells.get(world)?.get(xy),
            CellLocator::WorldspacePersistent(world) => self.worldspace_persistent_cells.get(world),
        }
    }

    /// Give every LAND-less exterior cell of a land-inheriting worldspace the
    /// landscape of its `WNAM` parent at the same grid coordinate (#5505).
    ///
    /// The CS: "If you select NONE [as parent], the worldspace will have its
    /// own, editable landscape. Otherwise, this worldspace will use the
    /// landscape of its parent." An Oblivion city worldspace authors LAND only
    /// for its own footprint (BrumaWorld 13 of 57 cells) and a ring of empty
    /// cells around it; those cells are the parent's countryside. The grids
    /// are co-located, not local: BrumaWorld's LAND sits at cells (4..8,
    /// 34..38), which is where Bruma stands in Tamriel.
    ///
    /// Only cells the child already authors are filled — coordinates it has no
    /// CELL for stay with the parent-keyed distant-LOD ring. A cell's own
    /// LAND always wins, and the chain is followed only while each link
    /// carries [`PNAM_INHERIT_LAND`]. Run once after the load order is merged
    /// (the parent may live in a master). Returns the cells filled.
    ///
    /// The caller gates on the game: measured co-located on Oblivion's
    /// city worlds (#5505), on FO3's four "Use Land Data" children —
    /// Oasis and ParadiseFalls decisively, GNRroofWorld and MegatonWorld
    /// consistent though not separately proven (#6089) — and on FO4's
    /// NukaWorldMarket / NukaWorldAmphitheater (decisive) and Goodneighbor
    /// (#6464).
    pub fn inherit_parent_landscapes(&mut self) -> usize {
        // A WNAM chain is a few links long; the cap only stops a cycle.
        const MAX_CHAIN: usize = 16;
        let key_of_form: HashMap<u32, &String> = self
            .worldspaces
            .iter()
            .filter(|(_, w)| w.form_id != 0)
            .map(|(key, w)| (w.form_id, key))
            .collect();

        let mut grants = Vec::new();
        for (key, worldspace) in &self.worldspaces {
            if worldspace.parent_flags & PNAM_INHERIT_LAND == 0 {
                continue;
            }
            let Some(cells) = self.exterior_cells.get(key) else { continue };
            for grid in cells.iter().filter(|(_, cell)| cell.landscape.is_none()).map(|(grid, _)| grid) {
                let mut link = worldspace;
                let land = (0..MAX_CHAIN).find_map(|_| {
                    if link.parent_flags & PNAM_INHERIT_LAND == 0 {
                        return Some(None);
                    }
                    let parent_key = *key_of_form.get(&link.parent_worldspace?)?;
                    if let Some(land) = self
                        .exterior_cells
                        .get(parent_key)
                        .and_then(|parent_cells| parent_cells.get(grid))
                        .and_then(|parent_cell| parent_cell.landscape.as_ref())
                    {
                        return Some(Some(land.clone()));
                    }
                    link = self.worldspaces.get(parent_key)?;
                    None
                });
                if let Some(Some(land)) = land {
                    grants.push((key.clone(), *grid, land));
                }
            }
        }

        let filled = grants.len();
        for (key, grid, land) in grants {
            if let Some(cell) = self.exterior_cells.get_mut(&key).and_then(|c| c.get_mut(&grid)) {
                cell.landscape = Some(land);
            }
        }
        filled
    }

    /// Merge `other` into `self` with last-write-wins semantics on
    /// every map. Mirrors `EsmIndex::merge_from`'s contract — the
    /// caller parses plugins in load order and folds each into the
    /// running index.
    ///
    /// Interior cells (`HashMap<String, _>`) and exterior_cells
    /// (`HashMap<String, HashMap<(i32,i32), _>>`) need slightly
    /// different treatment than the flat record maps:
    ///
    /// * An override cell is the whole CELL record, so every CELL-record
    ///   field comes from it as authored (a sub-record it drops stays
    ///   dropped, #6086). The cell's child records — placements, landscape,
    ///   navmeshes, pathgrids — are separate records and are merged by their
    ///   stable identities. In particular, `references` merge per
    ///   REFR FormID rather than being whole-value replaced — Dawnguard's
    ///   `kagrenzel01` override carries 0 REFRs over a 1017-REFR base, and
    ///   replacing the vector made the whole cell empty. See
    ///   [`merge_cell_override`], #1546, and #2910.
    /// * Exterior cells merge per-worldspace so a DLC adding a new
    ///   worldspace doesn't stomp the base game's exterior table.
    ///   Within a shared worldspace, per-(x, y) overrides apply through the
    ///   same CELL override merge as interiors.
    ///
    /// **`worldspaces` is whole-record last-write-wins too** (EX-09/17
    /// item 6, #2370): `self.worldspaces.extend(...)` below is the same as
    /// `statics` and the other flat record maps — an override WRLD entirely
    /// replaces the base's `WorldspaceRecord`, as an override CELL replaces
    /// the base's CELL-record fields. Only child records (the placements
    /// above) have a separate override chain that inherits; a WRLD has no
    /// such children here, so nothing is inherited.
    ///
    /// See M46.0 / #561.
    pub fn merge_from(&mut self, other: EsmCellIndex) {
        // #4904 — exhaustive destructuring (no `..`): a new `EsmCellIndex`
        // field is a compile error here instead of a silently unmerged map.
        // The hand-written extend list dropped `landscape_grasses` (#4642's
        // LTEX→GRAS arrays), so every production load — which starts from
        // `EsmIndex::default()` and merges each plugin, master included —
        // ended with an empty map.
        let EsmCellIndex {
            cells: other_cells,
            exterior_cells: mut other_exterior_cells,
            worldspace_persistent_cells: other_worldspace_persistent_cells,
            statics,
            landscape_textures,
            landscape_texture_sets,
            landscape_texture_txsts,
            landscape_grasses,
            landscape_texture_names,
            worldspaces,
            worldspace_climates,
            texture_sets,
            scols,
            packins,
            movables,
            material_swaps,
            layered_material_swaps,
            material_path_forms,
            landscape_texture_havok,
            material_type_havok,
            cell_form_id_lookup: _,
            refr_lookup: _,
            plugin_sources,
            placement_facts: _,
        } = other;
        if self.plugin_sources.len() < plugin_sources.len() {
            self.plugin_sources.resize(plugin_sources.len(), None);
        }
        for (slot, decoder) in plugin_sources.into_iter().enumerate() {
            if decoder.is_some() {
                self.plugin_sources[slot] = decoder;
            }
        }
        // The lookup is derived from the cell maps this merge is about to
        // change; rebuild it on next use.
        self.cell_form_id_lookup = std::sync::OnceLock::new();
        self.refr_lookup = std::sync::OnceLock::new();
        self.placement_facts = std::sync::OnceLock::new();
        // #7452 — a fallback at the origin cannot displace a different CELL
        // with an authored XCLC, including its placements. Cull it before
        // collecting the incoming placement moves and tombstones.
        for (worldspace, grids) in &mut other_exterior_cells {
            let origin = (0, 0);
            if let Some(base) = self.exterior_cells.get(worldspace).and_then(|g| g.get(&origin))
                && base.grid.is_some()
                && grids.get(&origin).is_some_and(|cell| {
                    cell.grid.is_none() && cell.form_id != base.form_id
                })
            {
                grids.remove(&origin);
            }
        }
        // #3362 — a REFR is a globally-unique FormID: deleting it removes the
        // object wherever it lives, and the CELL GRUP the tombstone happens
        // to be authored under is not part of its identity.
        //
        // `merge_cell_references` only ever applies a cell's own
        // `deleted_refs` against that same cell's base references, so a
        // tombstone authored under a DIFFERENT cell than the base placement
        // matched nothing and the object stayed resident. Bethesda's own DLCs
        // do this routinely — a REFR moved across a cell boundary before
        // being deleted, or a home interior a later master re-authored. On a
        // full Skyrim SE + 3 DLC load, 197 of 202 tombstones were honoured
        // and 5 were not; the user-visible one is HearthFires deleting a
        // cooking pot from Proudspire Manor, which still spawned.
        //
        // Applied BEFORE the per-cell merge loops, while `self` still holds
        // only earlier plugins' data. That is what makes load order come out
        // right with no special-casing: the tombstone clears what came
        // before, and anything this plugin (or a later one) places is merged
        // in afterwards and survives untouched — the un-delete semantics
        // `three_plugin_chain_composes_refr_merge_and_cross_plugin_delete`
        // pins. Doing it after the loops would need a "but not what `other`
        // re-placed" guard, which cannot tell a stale base copy from a fresh
        // placement.
        let tombstones: HashSet<u32> = other_cells
            .values()
            .chain(other_worldspace_persistent_cells.values())
            .chain(other_exterior_cells.values().flat_map(|g| g.values()))
            .flat_map(|c| c.deleted_refs.iter().copied())
            .collect();
        // #6084 — the same identity rule for a MOVE. An override plugin that
        // re-authors a placement under a different CELL (the CK regroups a
        // moved object under its new cell) leaves the base copy in the old
        // cell's list: the per-cell merge below only ever pairs a cell with
        // its own base, so both copies spawned (22 Skyrim SE, 16 FO3, 7 FO4
        // vanilla placements; unofficial patches move objects constantly).
        // Every FormID `other` authors under cell X is therefore removed from
        // every OTHER cell `self` holds; X itself is exempt so the per-cell
        // merge still folds the override over its base copy there. Cells are
        // identified by CELL FormID — the key shapes differ per map but the
        // FormID is the record's identity.
        let mut authored_ids: HashSet<u32> = HashSet::new();
        let mut authored_in: HashSet<(u32, u32)> = HashSet::new();
        if !(self.cells.is_empty()
            && self.exterior_cells.is_empty()
            && self.worldspace_persistent_cells.is_empty())
        {
            for cell in other_cells
                .values()
                .chain(other_worldspace_persistent_cells.values())
                .chain(other_exterior_cells.values().flat_map(|g| g.values()))
            {
                for placed in cell.references.iter().filter(|r| r.form_id != 0) {
                    authored_ids.insert(placed.form_id);
                    authored_in.insert((placed.form_id, cell.form_id));
                }
            }
        }
        if !tombstones.is_empty() || !authored_ids.is_empty() {
            for cell in self
                .cells
                .values_mut()
                .chain(self.worldspace_persistent_cells.values_mut())
                .chain(
                    self.exterior_cells
                        .values_mut()
                        .flat_map(|g| g.values_mut()),
                )
            {
                let cell_id = cell.form_id;
                cell.references.retain(|r| {
                    r.form_id == 0
                        || (!tombstones.contains(&r.form_id)
                            && (!authored_ids.contains(&r.form_id)
                                || authored_in.contains(&(r.form_id, cell_id))))
                });
                // LMC-REC-012 (#7731) — a bake goes on drawing what it absorbed after this
                // plugin deletes, moves or edits it. A bake also absorbs placements listed in
                // another cell (the worldspace persistent cell), so the cell that changes one
                // need not be the cell that baked it: the bake's own list decides. Marked on the
                // base copy, so a re-bake by `other` clears it in `precombine_stale_after`.
                cell.precombine_stale = cell.precombine_stale
                    || cell.absorbed_ref_bakes.iter().any(|(form, _)| {
                        tombstones.contains(form) || authored_ids.contains(form)
                    });
            }
        }

        let mut interior_keys_by_form: HashMap<u32, String> = self
            .cells
            .iter()
            .map(|(key, cell)| (cell.form_id, key.clone()))
            .collect();
        // #7875 — a fixed order, never the map's: the cell `other` already keys by its own name goes first, so it is
        // the one that holds the name here too, and the rest follow by FormID.
        let mut incoming: Vec<(String, CellData)> = other_cells.into_iter().collect();
        incoming.sort_by_cached_key(|(key, cell)| (!key.eq_ignore_ascii_case(&cell.editor_id), cell.form_id));
        for (key, mut over_cell) in incoming {
            let previous_key = interior_keys_by_form.get(&over_cell.form_id).cloned();
            let base = previous_key
                .as_ref()
                .and_then(|existing_key| self.cells.remove(existing_key));
            if let Some(base) = &base {
                merge_cell_override(base, &mut over_cell);
            }
            let insert_key =
                if is_synthetic_interior_cell_id(over_cell.form_id, &over_cell.editor_id) {
                    previous_key.unwrap_or(key)
                } else {
                    interior_cell_key(
                        &self.cells,
                        over_cell.form_id,
                        &over_cell.editor_id,
                        previous_key.as_deref(),
                    )
                };
            interior_keys_by_form.insert(over_cell.form_id, insert_key.clone());
            self.cells.insert(insert_key, over_cell);
        }

        for (worldspace, grids) in other_exterior_cells {
            let entry = self.exterior_cells.entry(worldspace).or_default();
            for (coord, mut over_cell) in grids {
                if let Some(base) = entry.get(&coord) {
                    let replaces_inferred_origin = coord == (0, 0)
                        && base.grid.is_none()
                        && over_cell.grid.is_some()
                        && base.form_id != over_cell.form_id;
                    if !replaces_inferred_origin {
                        if coord == (0, 0) && over_cell.grid.is_none() {
                            over_cell.grid = base.grid;
                            over_cell.land_flags = base.land_flags;
                        }
                        merge_cell_override(base, &mut over_cell);
                    }
                }
                entry.insert(coord, over_cell);
            }
        }

        for (worldspace, mut over_cell) in other_worldspace_persistent_cells {
            if let Some(base) = self.worldspace_persistent_cells.get(&worldspace) {
                merge_cell_override(base, &mut over_cell);
            }
            self.worldspace_persistent_cells
                .insert(worldspace, over_cell);
        }

        self.statics.extend(statics);
        // An LTEX this plugin re-authors with a direct ICON path and no TNAM
        // must not be re-resolved through an earlier plugin's TNAM below.
        for ltex_id in landscape_textures.keys() {
            if !landscape_texture_txsts.contains_key(ltex_id)
                && self.landscape_texture_txsts.remove(ltex_id).is_some()
            {
                self.landscape_texture_sets.remove(ltex_id);
            }
        }
        self.landscape_textures.extend(landscape_textures);
        self.landscape_texture_sets.extend(landscape_texture_sets);
        self.landscape_texture_txsts.extend(landscape_texture_txsts);
        // Last writer per LTEX wins: an override re-authors the whole GNAM
        // array, so replacing (not appending to) the list is correct.
        self.landscape_grasses.extend(landscape_grasses);
        self.landscape_texture_names.extend(landscape_texture_names);
        self.worldspaces.extend(worldspaces);
        self.worldspace_climates.extend(worldspace_climates);
        self.texture_sets.extend(texture_sets);
        self.scols.extend(scols);
        self.packins.extend(packins);
        self.movables.extend(movables);
        self.material_swaps.extend(material_swaps);
        self.layered_material_swaps.extend(layered_material_swaps);
        self.material_path_forms.extend(material_path_forms);
        self.landscape_texture_havok.extend(landscape_texture_havok);
        // A plugin's LTEX may name a master's MATT; keep every plugin's so the
        // terrain lookup resolves across the load order.
        self.material_type_havok.extend(material_type_havok);
        // #6036 — after `texture_sets` holds every plugin so far, so an LTEX
        // naming a master's TXST (or a master LTEX whose TXST a later plugin
        // overrides) resolves against the merged maps.
        self.resolve_landscape_texture_sets();
    }

    /// Locate the parent cell of a placed REFR by its placement-level
    /// FormID. Persistent-worldspace REFRs are assigned to the exterior
    /// grid containing their authored world position because their owning
    /// persistent CELL has no `(x, y)` tile of its own. Returns `None` when
    /// no loaded cell contains a REFR with
    /// that FormID — typically because the destination lives in an
    /// unloaded master plugin, a DLC that wasn't passed on the CLI, or
    /// the FormID is malformed.
    ///
    /// M40 Phase 2 Stage 1 (door-teleport plumbing): the `door.teleport`
    /// console command and gameplay activate system feed an
    /// XTEL destination FormID through this helper to decide which
    /// cell to load. The first call builds a reverse index over the interior,
    /// exterior and worldspace-persistent maps (#6125); every lookup after it
    /// is O(1), a miss included. Like [`Self::cell_by_form_id`]'s, it is stale
    /// if the cell maps are edited afterwards — [`Self::merge_from`] clears it.
    pub fn cell_for_refr_form_id(&self, refr_form_id: u32) -> Option<CellRef<'_>> {
        let entry = *self.locator().refs.get(&refr_form_id)?;
        match self.locator().cells.get(entry.cell as usize)? {
            // A persistent reference's grid comes from where it stands, which its cell always holds.
            CellLocator::WorldspacePersistent(_) => self.locate_refr(refr_form_id).map(|(cell, _)| cell),
            _ => self.cell_at(&entry).map(|(cell_ref, _)| cell_ref),
        }
    }

    /// The record of the cell holding `refr_form_id`, under the same
    /// assignment rules as [`Self::cell_for_refr_form_id`] (#8108).
    pub fn cell_data_for_refr(&self, refr_form_id: u32) -> Option<&CellData> {
        let entry = *self.locator().refs.get(&refr_form_id)?;
        if !matches!(self.locator().cells.get(entry.cell as usize)?, CellLocator::WorldspacePersistent(_)) {
            return self.cell_at(&entry).map(|(_, cell)| cell);
        }
        match self.locate_refr(refr_form_id)?.0 {
            CellRef::Exterior { worldspace, grid } => self.exterior_cells.get(worldspace)?.get(&grid),
            CellRef::Interior { .. } => None,
        }
    }

    /// The cell-map key of the interior holding `refr_form_id` (its lower-cased
    /// editor ID, or `cell_<FORMID>` for an unnamed cell); `None` for a
    /// reference in no interior. Read from the same locator as
    /// [`Self::locate_refr`].
    pub(crate) fn interior_cell_key_of_refr(&self, refr_form_id: u32) -> Option<&str> {
        let locator = self.locator();
        let entry = locator.refs.get(&refr_form_id)?;
        match locator.cells.get(entry.cell as usize)? {
            CellLocator::Interior(key) => Some(key),
            _ => None,
        }
    }

    /// The locator, built on first use from the references the cells hold.
    fn locator(&self) -> &RefLocator {
        self.refr_lookup.get_or_init(|| {
            let mut locator = RefLocator::default();
            let add = |locator: &mut RefLocator, cell_locator: CellLocator, data: &CellData| {
                let cell = locator.cells.len() as u32;
                locator.cells.push(cell_locator);
                for (position, slot) in data.slots().enumerate() {
                    let form_id = match slot {
                        ReferenceSlot::Held(reference) => reference.form_id,
                        ReferenceSlot::Released(entry) => entry.form_id,
                    };
                    // The first cell holding a form ID keeps it, in the
                    // interior, exterior, persistent order the scan used.
                    locator.refs.entry(form_id).or_insert(LocatorEntry { cell, position: position as u32 });
                }
            };
            for (key, cell) in &self.cells {
                add(&mut locator, CellLocator::Interior(key.clone()), cell);
            }
            for (worldspace, grids) in &self.exterior_cells {
                for (&grid, cell) in grids {
                    add(&mut locator, CellLocator::Exterior(worldspace.clone(), grid), cell);
                }
            }
            for (worldspace, cell) in &self.worldspace_persistent_cells {
                add(&mut locator, CellLocator::WorldspacePersistent(worldspace.clone()), cell);
            }
            locator
        })
    }

    /// Heap bytes the locator holds once built (0 before it is), for the `mem:` line.
    pub fn locator_heap_bytes(&self) -> usize {
        self.refr_lookup.get().map_or(0, RefLocator::heap_bytes)
    }

    /// Register how plugin `index`'s records are read again. Called by the parse that read the plugin.
    pub fn set_plugin_decoder(&mut self, index: u16, decoder: super::PluginDecoder) {
        let slot = index as usize;
        if self.plugin_sources.len() <= slot {
            self.plugin_sources.resize(slot + 1, None);
        }
        self.plugin_sources[slot] = Some(std::sync::Arc::new(decoder));
    }

    /// Locate a placed REFR by its placement-level FormID, returning both
    /// its parent cell (same assignment rules as
    /// [`Self::cell_for_refr_form_id`]) and the placement record itself.
    ///
    /// The reference is borrowed from its cell while the cell holds it and
    /// decoded from its plugin when the cell has released it (MRS-IDX-007),
    /// so the caller reads it the same either way.
    ///
    /// The interior spawn ladder reads a door's *partner* through this: the
    /// partner's own `XTEL` is the floor-level pose the engine places the
    /// player at when they walk through it into the door's cell.
    pub fn locate_refr(&self, refr_form_id: u32) -> Option<(CellRef<'_>, std::borrow::Cow<'_, PlacedRef>)> {
        use std::borrow::Cow;
        let entry = *self.locator().refs.get(&refr_form_id)?;
        if let CellLocator::WorldspacePersistent(worldspace) = self.locator().cells.get(entry.cell as usize)? {
            let (worldspace, cell) = self.worldspace_persistent_cells.get_key_value(worldspace)?;
            // A persistent cell never releases its references: they are the ones that stay resident.
            let reference = cell.references.get(entry.position as usize)?;
            return (reference.form_id == refr_form_id)
                .then_some((persistent_cell_ref(worldspace, reference), Cow::Borrowed(reference)));
        }
        let (cell_ref, cell) = self.cell_at(&entry)?;
        let position = match cell.released.binary_search_by_key(&entry.position, |released| released.position) {
            Ok(found) => {
                let released = &cell.released[found];
                let source = released.source();
                let decoder = self.plugin_sources.get(source.plugin as usize)?.as_ref()?;
                return match decoder.decode(source, released.group_type) {
                    Ok(Some(reference)) if reference.form_id == refr_form_id => {
                        Some((cell_ref, Cow::Owned(reference)))
                    }
                    Ok(_) => None,
                    Err(error) => {
                        log::warn!("reference {refr_form_id:08X}: its record could not be decoded again: {error:#}");
                        None
                    }
                };
            }
            // Held: its index in `references` skips the released ones before it.
            Err(before) => entry.position as usize - before,
        };
        let reference = cell.references.get(position)?;
        // A stale entry (the maps were edited after the first lookup) must
        // miss, not name another reference.
        (reference.form_id == refr_form_id).then_some((cell_ref, Cow::Borrowed(reference)))
    }

    /// The interior or exterior cell a locator entry points into.
    fn cell_at(&self, entry: &LocatorEntry) -> Option<(CellRef<'_>, &CellData)> {
        match self.locator().cells.get(entry.cell as usize)? {
            CellLocator::Interior(key) => {
                let (key, cell) = self.cells.get_key_value(key)?;
                Some((CellRef::Interior { editor_id: interior_name(key, cell) }, cell))
            }
            CellLocator::Exterior(worldspace, grid) => {
                let (worldspace, grids) = self.exterior_cells.get_key_value(worldspace)?;
                Some((CellRef::Exterior { worldspace, grid: *grid }, grids.get(grid)?))
            }
            CellLocator::WorldspacePersistent(_) => None,
        }
    }

    /// Every reference `cell` places, in order: borrowed while the cell holds
    /// them all, and otherwise with the released ones decoded again from their
    /// plugins. A record that cannot be read back is left out and logged.
    ///
    /// The loader of a cell calls this once and keeps the result while it
    /// spawns (MRS-IDX-006); the walks over every cell read
    /// [`PlacementFacts`](super::PlacementFacts) instead.
    pub fn references_of<'a>(&'a self, cell: &'a CellData) -> std::borrow::Cow<'a, [PlacedRef]> {
        if cell.released.is_empty() {
            return std::borrow::Cow::Borrowed(&cell.references);
        }
        // One open handle per plugin for the whole cell.
        let mut readers: Vec<Option<super::placed_source::PluginReader<'_>>> =
            (0..self.plugin_sources.len()).map(|_| None).collect();
        let mut references = Vec::with_capacity(cell.references.len() + cell.released.len());
        let mut failed = 0usize;
        for slot in cell.slots() {
            let released = match slot {
                ReferenceSlot::Held(reference) => {
                    references.push(reference.clone());
                    continue;
                }
                ReferenceSlot::Released(released) => released,
            };
            let source = released.source();
            let plugin = source.plugin as usize;
            let decoded = self.plugin_sources.get(plugin).and_then(Option::as_ref).and_then(|decoder| {
                if readers[plugin].is_none() {
                    readers[plugin] = decoder
                        .open()
                        .inspect_err(|error| log::warn!("plugin {plugin} could not be opened again: {error:#}"))
                        .ok();
                }
                decoder
                    .decode_from(readers[plugin].as_ref()?, source, released.group_type)
                    .inspect_err(|error| {
                        log::warn!("reference {:08X}: its record could not be decoded again: {error:#}", released.form_id)
                    })
                    .ok()
                    .flatten()
            });
            match decoded {
                Some(reference) if reference.form_id == released.form_id => references.push(reference),
                _ => failed += 1,
            }
        }
        if failed > 0 {
            log::warn!(
                "cell {:08X} ('{}'): {failed} placed references could not be read back from their plugin",
                cell.form_id,
                cell.editor_id
            );
        }
        std::borrow::Cow::Owned(references)
    }

    /// Visit every reference of the load order, released ones included, in a
    /// fixed order: interiors by cell-map key, then exteriors by worldspace and
    /// grid, then the worldspace persistent cells.
    pub(crate) fn for_each_reference(&self, mut visit: impl FnMut(&PlacedRef)) {
        let mut interiors: Vec<_> = self.cells.iter().collect();
        interiors.sort_unstable_by(|a, b| a.0.cmp(b.0));
        let mut exteriors: Vec<_> = self
            .exterior_cells
            .iter()
            .flat_map(|(worldspace, grids)| grids.iter().map(move |(grid, cell)| ((worldspace, grid), cell)))
            .collect();
        exteriors.sort_unstable_by(|a, b| a.0.cmp(&b.0));
        let mut persistent: Vec<_> = self.worldspace_persistent_cells.iter().collect();
        persistent.sort_unstable_by(|a, b| a.0.cmp(b.0));
        let cells = interiors
            .into_iter()
            .map(|(_, cell)| cell)
            .chain(exteriors.into_iter().map(|(_, cell)| cell))
            .chain(persistent.into_iter().map(|(_, cell)| cell));
        for cell in cells {
            for reference in self.references_of(cell).iter() {
                visit(reference);
            }
        }
    }

    /// Every reference the index holds, with the cell it is in: all of them
    /// before a release, and afterwards the ones that stay resident. A walk
    /// that looks only for persistent references, load doors, map markers or
    /// audio markers reads them here.
    pub fn held_references(&self) -> impl Iterator<Item = (CellRef<'_>, &PlacedRef)> {
        let interiors = self.cells.iter().flat_map(|(key, cell)| {
            let cell_ref = CellRef::Interior { editor_id: interior_name(key, cell) };
            cell.references.iter().map(move |reference| (cell_ref, reference))
        });
        let exteriors = self.exterior_cells.iter().flat_map(|(worldspace, grids)| {
            grids.iter().flat_map(move |(&grid, cell)| {
                cell.references
                    .iter()
                    .map(move |reference| (CellRef::Exterior { worldspace, grid }, reference))
            })
        });
        let persistent = self.worldspace_persistent_cells.iter().flat_map(|(worldspace, cell)| {
            cell.references
                .iter()
                .map(move |reference| (persistent_cell_ref(worldspace, reference), reference))
        });
        interiors.chain(exteriors).chain(persistent)
    }

    /// Let go of the references the cell `cell` does not need to keep: the
    /// locator records where each one is and decodes it again on request
    /// (MRS-IDX-006, -007). Persistent references stay, as do the ones
    /// [`PlacedRef::stays_resident`] names. Does nothing for a cell that is not
    /// found or has released already.
    ///
    /// Returns how many references were released.
    pub fn release_cell_references(&mut self, cell: CellRef<'_>) -> usize {
        let target = match cell {
            CellRef::Interior { editor_id } => {
                let key = editor_id.to_ascii_lowercase();
                if self.cells.contains_key(&key) {
                    self.cells.get_mut(&key)
                } else {
                    self.cells.values_mut().find(|c| c.editor_id.eq_ignore_ascii_case(editor_id))
                }
            }
            CellRef::Exterior { worldspace, grid } => {
                self.exterior_cells.get_mut(worldspace).and_then(|grids| grids.get_mut(&grid))
            }
        };
        target.map_or(0, |cell| release(cell, &self.plugin_sources))
    }

    /// The FormIDs a `PKIN` names, its template cells among them.
    pub(crate) fn pack_in_template_forms(&self) -> HashSet<u32> {
        self.packins.values().flat_map(|packin| packin.contents.iter().copied()).collect()
    }

    /// [`Self::release_cell_references`] for every interior and exterior cell.
    /// Pack-in template cells keep theirs: they are prefabs the loader
    /// instances wherever a `PKIN` is placed. Returns how many references were
    /// released.
    ///
    /// Callers go through
    /// [`EsmIndex::release_unloaded_references`](crate::esm::records::EsmIndex::release_unloaded_references),
    /// which reads the placement facts first.
    pub(crate) fn release_all_references(&mut self) -> usize {
        let templates = self.pack_in_template_forms();
        let sources = &self.plugin_sources;
        let interiors = self.cells.values_mut().filter(|cell| !templates.contains(&cell.form_id));
        let exteriors = self.exterior_cells.values_mut().flat_map(|grids| grids.values_mut());
        interiors.chain(exteriors).map(|cell| release(cell, sources)).sum()
    }
}

/// The name an interior goes by in a [`CellRef`]. A cell kept under a key other
/// than its own editor ID (it shares the name with another cell, LMC-REC-011)
/// is named by that key: a lookup by the editor ID reaches the other cell (#7829).
fn interior_name<'a>(key: &'a str, cell: &'a CellData) -> &'a str {
    let form_key = canonical_interior_cell_id(cell.form_id, "").to_ascii_lowercase();
    if key == form_key && !key.eq_ignore_ascii_case(&cell.editor_id) {
        key
    } else {
        cell.editor_id.as_str()
    }
}

/// The exterior cell a worldspace persistent reference stands in.
fn persistent_cell_ref<'a>(worldspace: &'a str, reference: &PlacedRef) -> CellRef<'a> {
    let grid = (
        (reference.position[0] / EXTERIOR_CELL_UNITS).floor() as i32,
        (reference.position[1] / EXTERIOR_CELL_UNITS).floor() as i32,
    );
    CellRef::Exterior { worldspace, grid }
}

/// Release what `cell` need not keep. A reference no plugin can decode again
/// stays, since dropping it would lose it.
fn release(cell: &mut CellData, sources: &[Option<std::sync::Arc<super::PluginDecoder>>]) -> usize {
    if !cell.released.is_empty() {
        return 0;
    }
    let stays = |reference: &PlacedRef| {
        reference.stays_resident() || sources.get(reference.source.plugin as usize).is_none_or(Option::is_none)
    };
    if cell.references.iter().all(stays) {
        return 0;
    }
    let mut released = Vec::new();
    let mut held = Vec::new();
    for (position, reference) in std::mem::take(&mut cell.references).into_iter().enumerate() {
        if stays(&reference) {
            held.push(reference);
        } else {
            released.push(ReleasedRef::new(position as u32, &reference));
        }
    }
    held.shrink_to_fit();
    cell.references = held;
    cell.released = released.into_boxed_slice();
    cell.released.len()
}

/// Result of `EsmCellIndex::cell_for_refr_form_id` — either an interior
/// cell (load via `--cell <editor_id>`) or an exterior cell (load the
/// containing worldspace's grid via `--wrld <name> --grid <gx>,<gy>`).
///
/// Lifetime is tied to the `EsmCellIndex` whose maps own the strings.
/// Callers that need owned data should clone the editor_id / worldspace
/// strings explicitly via [`CellRef::to_owned`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CellRef<'a> {
    Interior {
        /// The cell's name in the interior map: its editor ID, or its `cell_<FORMID>` key when another cell holds that
        /// editor ID (#7829).
        editor_id: &'a str,
    },
    Exterior {
        worldspace: &'a str,
        grid: (i32, i32),
    },
}

impl<'a> CellRef<'a> {
    /// Materialise an owned (`String`-backed) copy so the result can
    /// outlive the borrowing `EsmCellIndex`. Console commands that
    /// log the result rely on this.
    pub fn to_owned(&self) -> OwnedCellRef {
        match self {
            CellRef::Interior { editor_id } => OwnedCellRef::Interior {
                editor_id: (*editor_id).to_string(),
            },
            CellRef::Exterior { worldspace, grid } => OwnedCellRef::Exterior {
                worldspace: (*worldspace).to_string(),
                grid: *grid,
            },
        }
    }
}

/// Owned-string variant of [`CellRef`] for sites that need to outlive
/// the borrowing `EsmCellIndex` (logs, returned values, resource
/// queries). Produced by [`CellRef::to_owned`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum OwnedCellRef {
    Interior {
        editor_id: String,
    },
    Exterior {
        worldspace: String,
        grid: (i32, i32),
    },
}

/// Parse an ESM file and extract cells, worldspaces, and base object definitions.
pub fn parse_esm_cells(data: &[u8]) -> Result<EsmCellIndex> {
    parse_esm_cells_with_load_order(data, None)
}

/// Parse an ESM file's cells with an explicit FormID load-order remap.
///
/// Pass `None` for single-plugin loads (the default). Pass
/// `Some(FormIdRemap { ... })` when loading a DLC / mod in a
/// multi-plugin stack so record FormIDs get rewritten to global
/// load-order indices before they land in `EsmCellIndex` maps. Without
/// this remap Anchorage's static 0x01002345 and BrokenSteel's
/// 0x01002345 would collide in `statics`. See #445.
pub fn parse_esm_cells_with_load_order(
    data: &[u8],
    remap: Option<crate::esm::reader::FormIdRemap>,
) -> Result<EsmCellIndex> {
    // #527 — fused single-pass walker. Pre-fix this function was the
    // first of two top-level walks over the whole ESM byte slice; the
    // typed-records walker in `crate::esm::records::parse_esm_with_load_order`
    // ran the same loop again to populate items / containers / NPCs
    // / etc. The fused walker now lives in records/mod.rs and produces
    // both maps in one pass — this entry point becomes a thin wrapper
    // that discards the typed maps for callers that only want cells.
    crate::esm::records::parse_esm_with_load_order(data, remap).map(|i| i.cells)
}
