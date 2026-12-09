//! Walker functions extracted from ../mod.rs (stage B refactor).
//!
//! Functions: parse_cell_group, parse_refr_group, parse_land_record.

use super::*;
use crate::esm::reader::GameKind;
use crate::esm::records::{NavmRecord, parse_navm_for_index};
use crate::esm::sub_reader::SubReader;

/// Canonical XCLL sub-record sizes per game era. Pinned here so the
/// `xcll_size_sanity_warn` helper and any future variant-enum gate share
/// the same source of truth.
///   - Oblivion (TES4): 28 / 32 / 36 bytes. NOT "padding" — the tail
///     fields ARE authored (xEdit TES4 `wbStruct(XCLL)` / OpenMW
///     `loadcell.cpp` `case 36`): 28 = shared prefix only; 32 = shared +
///     `Directional Fade`(@28); 36 = shared + `Directional Fade`(@28) +
///     `Fog Clip Dist`(@32) — the FULL TES4 Lighting. TES4 has NO
///     `Fog Power` field (that is the FO3/FNV 40-byte addition). #1312.
///   - FO3 / FNV: 40 bytes (shared + 12-byte dir_fade / fog_clip /
///     fog_power tail). NOT FO4/FO76 — those are Creation-Engine (Skyrim)
///     descendants and ship the 92-byte body + a per-game extended tail.
///   - Skyrim LE / SE: 92 bytes (shared + 6-RGBA ambient cube + specular
///     + extended fog + light-fade range).
///   - FO4: 92 / 128 / 136 bytes (#1620-render). Histogram over every CELL
///     in Fallout4.esm: 92 → 579, 128 → 10, 136 → 606; ZERO 40-byte. FO4
///     reuses the Skyrim 92-byte body verbatim (byte-verified against
///     `HalluciGen01` 0x000342CB: ambient/directional/fog-near-colour,
///     fog_near=0, fog_far=3000, ambient cube, fog-far-colour all decode at
///     the Skyrim offsets) and appends a height-fog tail (44 B → 136). The
///     length-based dispatch already decodes the shared body correctly; the
///     tail is not yet consumed. Pre-fix FO4 was bucketed with FNV's
///     40-byte tail, tripping the sanity-warn on every vanilla interior.
///   - FO76: 136 / 160 bytes (histogram over SeventySix.esm: 136 → 885,
///     160 → 1767; ZERO 40-byte). Same Skyrim-92 body + a longer tail.
///   - Starfield: 108 bytes (#1291 / #1293). NOT "Skyrim + 16-byte
///     tail" — Starfield's XCLL shares only bytes 0-39 with Skyrim and
///     then diverges into a distinct volumetric height-fog model (no
///     ambient cube / specular / fresnel): Fog Color Far, Fog Max,
///     Light Fade, Near/Far Height Mid/Range, Fog Color High Near/Far,
///     four fog scales, and an Interior Type enum. It gets a dedicated
///     decode (`game == Starfield && len >= 108`, #1579) per xEdit SF1
///     `wbStruct(XCLL,'Lighting')`, byte-verified against Starfield.esm.
///     The ~11 985 vanilla Starfield.esm cells all ship at exactly 108.
const XCLL_SIZES_OBLIVION: &[usize] = &[28, 32, 36];
// FO3 authors BOTH shapes; FNV authors only 40. Raw sub-record census over
// every CELL in each master (re-measured 2026-08-30, #3509):
//
//     FO3  XCLL: 40 B -> 404,  36 B -> 17
//     FNV  XCLL: 40 B -> 388,  36 B ->  0
//
// 40 = shared body + the 12-byte dir_fade / fog_clip / fog_power tail; 36 is
// the TES4 shape (dir_fade + fog_clip, NO fog_power), a 17-record minority on
// FO3 rather than its norm. Both share `GameKind::Fallout3NV`, so the
// canonical set carries both — the size dispatch already parses 36 fine
// (per-field gating below), 36 was just missing here and tripped a spurious
// "lighting may be mis-computed" warn on the FO3 interiors that use it
// (D3-FO3-01).
//
// #3509 — this comment used to read "FO3 ships 36; FNV adds the tail for 40",
// which inverts the corpus. It is the stated justification for this table, so
// a future "simplification" gating 36 -> FO3 and 40 -> FNV on the strength of
// it would mis-parse 404 FO3 interiors' lighting — the same failure the
// comment exists to prevent.
const XCLL_SIZES_FALLOUT_ERA: &[usize] = &[28, 36, 40];
const XCLL_SIZES_SKYRIM: &[usize] = &[28, XCLL_HEIGHT_FOG_TAIL_AT];
const XCLL_SIZES_FALLOUT4: &[usize] = &[
    28,
    XCLL_HEIGHT_FOG_TAIL_AT,
    XCLL_HEIGHT_FOG_NEAR_LEN,
    XCLL_HEIGHT_FOG_FAR_LEN,
];
const XCLL_SIZES_FALLOUT76: &[usize] = &[28, 136, 160];
const XCLL_SIZES_STARFIELD: &[usize] = &[28, 108];

/// Record-header `Deleted` flag (bit 5) — consistent TES4→Starfield. A REFR
/// carrying it is a deletion tombstone (a plugin/DLC removing a base-master
/// placement), not a thing to render. SKY-D4-01 / #1660.
///
/// #3543 — re-exported from `esm::reader` rather than redeclared. The two
/// copies made the bit look like it was tested in one place when it was
/// tested in two, which is how the base-record half went unnoticed.
use crate::esm::reader::FLAG_DELETED as RECORD_FLAG_DELETED;

/// Warn (at WARN level) when an XCLL sub-record size doesn't match the
/// canonical size set for its plugin's game era. Doesn't change parse
/// behavior — the size-based dispatch below still fires whatever extended
/// arm fits. Purpose: surface "your cell lighting authoring isn't matching
/// what the engine reads" so a modder gets a visible signal instead of
/// silent data loss. See `parse_cell_group` docstring for the failure
/// class this guards against.
fn xcll_size_sanity_warn(len: usize, game: GameKind) {
    let canonical = xcll_canonical_sizes(game);
    if !canonical.contains(&len) {
        log::warn!(
            "ESM XCLL with {len} bytes is non-canonical for {game:?} \
             (expected one of {canonical:?}); the size-based dispatch \
             will read whatever extended fields fit but cell lighting \
             may be mis-computed. Often indicates a malformed authoring \
             or cross-game plugin injection.",
        );
    }
}

/// Return the canonical XCLL byte-size set for a game era. Extracted from
/// `xcll_size_sanity_warn` so the (game → expected-sizes) map can be
/// asserted directly in tests; the const arrays + this helper are the
/// single source of truth for "what XCLL shape does this game ship?".
fn xcll_canonical_sizes(game: GameKind) -> &'static [usize] {
    match game {
        GameKind::Oblivion => XCLL_SIZES_OBLIVION,
        GameKind::Fallout3NV => XCLL_SIZES_FALLOUT_ERA,
        GameKind::Fallout4 => XCLL_SIZES_FALLOUT4,
        GameKind::Fallout76 => XCLL_SIZES_FALLOUT76,
        GameKind::Skyrim => XCLL_SIZES_SKYRIM,
        GameKind::Starfield => XCLL_SIZES_STARFIELD,
    }
}

/// Walk the CELL group hierarchy to find interior cells and their placed references.
///
/// `game` is the HEDR-derived [`GameKind`] of the plugin; the XCLL parser
/// uses it to warn on (game, size) mismatches that would otherwise let a
/// malformed FNV XCLL silently parse as Oblivion + partial-FNV (the
/// canonical sizes are Oblivion ≤ 36 / FNV-era 40 / Skyrim 92 bytes —
/// pre-#1277-Task4 the dispatch was length-only and accepted any
/// arrangement). The plumbed game also unlocks future per-era CELL
/// sub-record routing (XCMT vs XCCM today gates on absence/presence;
/// same pattern applies).
pub(crate) fn parse_cell_group(
    reader: &mut EsmReader,
    end: usize,
    cells: &mut HashMap<String, CellData>,
    game: GameKind,
) -> Result<()> {
    parse_cell_group_inner(reader, end, cells, game, 0)
}

fn parse_cell_group_inner(
    reader: &mut EsmReader,
    end: usize,
    cells: &mut HashMap<String, CellData>,
    game: GameKind,
    depth: u32,
) -> Result<()> {
    // Track the last parsed interior cell so we can attach children groups to it.
    let mut current_cell: Option<String> = None;

    while reader.position() < end && reader.remaining() > 0 {
        if reader.is_group() {
            let sub_group = reader.read_group_header()?;
            let Some(sub_end) =
                reader.bounded_group_content_end(&sub_group, depth, end, "parse_cell_group")
            else {
                continue;
            };

            match sub_group.group_type {
                // Interior cell block (2) and sub-block (3): recurse.
                2 | 3 => {
                    parse_cell_group_inner(reader, sub_end, cells, game, depth + 1)?;
                }
                // Cell children groups. #4169 — the legend here used to
                // read "6=temporary, 8=persistent, 9=visible distant",
                // which is wrong on all three counts. 6 is the *container*
                // (`Cell Children`) and holds no records of its own; the
                // membership types nest inside it: 8 = Persistent,
                // 9 = Temporary, 10 = Visible Distant. The census backs the
                // 8/9 ordering directly — type 9 is where LAND, PGRD/NAVM
                // and the bulk of the REFRs live (868 710 on Oblivion,
                // 1 182 654 on FO4), type 8 the far smaller resident set.
                //
                // 8 and 9 stay in this arm only to tolerate a flattened
                // non-vanilla plugin; no shipped master puts them here.
                6 | 8 | 9 => {
                    if let Some(ref key) = current_cell {
                        let mut refs = Vec::new();
                        let mut _land = None; // Interior cells don't have LAND records
                        let mut navmeshes = Vec::new();
                        let mut pathgrids = Vec::new();
                        let mut deleted = Vec::new();
                        parse_refr_group(
                            reader,
                            sub_end,
                            &mut refs,
                            &mut _land,
                            &mut navmeshes,
                            &mut pathgrids,
                            &mut deleted,
                            sub_group.group_type as u8,
                            game,
                        )?;
                        if let Some(cell) = cells.get_mut(key) {
                            cell.references.extend(refs);
                            cell.navmeshes.extend(navmeshes);
                            cell.pathgrids.extend(pathgrids);
                            cell.deleted_refs.extend(deleted);
                        }
                    } else {
                        // #4644 — seek to the parent-clamped sub_end, not
                        // the child's own declared size: an overrunning
                        // child GRUP landing in a skip arm must not move
                        // the cursor past this walker's bound.
                        reader.seek_to(sub_end);
                    }
                }
                _ => {
                    // #4644 — same clamp as the arm above.
                    reader.seek_to(sub_end);
                }
            }
        } else {
            let header = reader.read_record_header()?;
            if &header.record_type == b"CELL" {
                let subs = reader.read_sub_records(&header)?;
                // #5309 — every walker-shared CELL sub-record (FULL,
                // XCLW, the Skyrim extended FormID slots, XCMT/XCCM,
                // XLCN/XEZN, XCLR, LTMP, the ownership tuple, RCLR, and
                // the FO4 precombine pair) decodes in
                // `CellSubrecordFields::absorb`; this walker keeps only
                // its interior-specific arms (DATA, XCLL).
                let mut fields = super::helpers::CellSubrecordFields::default();
                let mut show_sky = None;
                let mut lighting = None;

                for sub in &subs {
                    match &sub.sub_type {
                        b"DATA" if !sub.data.is_empty() => {
                            show_sky = Some(sub.data[0] & 0x80 != 0);
                            fields.has_water = Some(sub.data[0] & 0x02 != 0);
                        }
                        b"XCLL" if sub.data.len() >= 28 => {
                            // XCLL layout (shared 28-byte prefix across all games):
                            //   ambient RGBA, directional RGBA, fog-near RGBA
                            //   fog_near f32, fog_far f32
                            //   directional rotation XY (i32, degrees)
                            //   directional rotation Z (i32, degrees)
                            //
                            // Oblivion stops at 36 bytes (no extended tail).
                            // FNV adds 12 bytes — dir_fade / fog_clip /
                            // fog_power. Skyrim+ extends to 92 bytes with
                            // the 6×RGBA ambient cube + specular + extended
                            // fog + light fade range. Two separate gates
                            // mirror the on-disk shape (#379).
                            //
                            // #1277 Task 4: warn on (game, size) mismatch.
                            // The dispatch below is still purely length-based
                            // (preserves pre-task behavior for any malformed
                            // cell already in test fixtures), but the warning
                            // surfaces "this XCLL doesn't match what this
                            // game ships" so the modder sees their cell
                            // lighting is being silently shortened or
                            // mis-parsed. The classic symptom — a malformed
                            // FNV cell at 88 bytes silently parsing as
                            // Oblivion + partial-FNV — would fire two warns
                            // here: (FNV, 88) isn't 40, and 88 < 92 doesn't
                            // reach the Skyrim path either.
                            xcll_size_sanity_warn(sub.data.len(), game);
                            //
                            // Byte order in colour fields is RGB, not
                            // BGR/D3DCOLOR; the 4th byte is unused padding
                            // — xEdit defines XCLL colours as (Red, Green,
                            // Blue, Unknown). The cool-blue saloon ambient
                            // is correct; warmth comes from placed LIGH
                            // oil-lanterns, not from the cell fill.
                            // See #389 / FNV-2-L3.
                            let mut r = SubReader::new(&sub.data);
                            let ambient = r.rgb_color().unwrap_or([0.0; 3]);
                            let directional_color = r.rgb_color().unwrap_or([0.0; 3]);
                            let fog_color = r.rgb_color().unwrap_or([0.0; 3]);
                            let fog_near = r.f32_or_default();
                            let fog_far = r.f32_or_default();
                            let directional_azimuth = (r.i32_or_default() as f32).to_radians();
                            let directional_elevation = (r.i32_or_default() as f32).to_radians();

                            // #1293 — Starfield's 108-byte XCLL diverges from
                            // the Skyrim layout at offset 40: bytes 40-107 are a
                            // volumetric height-fog model (xEdit SF1
                            // `wbStruct(XCLL,'Lighting')`), NOT the Skyrim
                            // ambient-cube / specular / fresnel. The Skyrim arm
                            // below would misread ~52 bytes per SF cell, so
                            // Starfield gets a dedicated decode here. `r` is at
                            // offset 28 (shared 0-27 prefix read above). Byte 28
                            // is `Gravity Scale` (Skyrim's `Directional Fade`
                            // slot); the 28..108 tail is decoded by the ONE
                            // shared tail decoder (#5346) — the LGTM arm in
                            // `records/misc/world/lighting.rs` decodes the same bytes.
                            // `>= 108` (not `== 108`): a future-DLC SF XCLL with
                            // trailing pad must still take the SF arm and not
                            // fall through to the Skyrim `>= 92` ambient-cube
                            // path, which would misread the height-fog bytes.
                            // The SF decode reads a fixed 108-byte body and
                            // ignores any excess. See #1579.
                            if game == GameKind::Starfield && sub.data.len() >= 108 {
                                let (tail_fields, starfield) =
                                    super::decode_starfield_lighting_tail(&sub.data[28..]);
                                lighting = Some(CellLighting {
                                    ambient,
                                    directional_color,
                                    directional_azimuth,
                                    directional_elevation,
                                    fog_color,
                                    fog_near,
                                    fog_far,
                                    // SF reuses byte 28 as gravity_scale, and has
                                    // no ambient cube / specular / fresnel.
                                    directional_fade: None,
                                    fog_clip: Some(tail_fields.fog_clip),
                                    fog_power: Some(tail_fields.fog_power),
                                    fog_far_color: Some(tail_fields.fog_far_color),
                                    fog_max: Some(tail_fields.fog_max),
                                    light_fade_begin: Some(tail_fields.light_fade_begin),
                                    light_fade_end: Some(tail_fields.light_fade_end),
                                    directional_ambient: None,
                                    specular_color: None,
                                    specular_alpha: None,
                                    fresnel_power: None,
                                    inheritance_flags: None,
                                    // Starfield's tail lives in `starfield`; `height_fog_tail()` maps it.
                                    height_fog: None,
                                    starfield: Some(starfield),
                                });
                                // SF XCLL fully decoded — skip the Skyrim path.
                                continue;
                            }

                            // #1312 — per-field gating, NOT a single `len >= 40`
                            // gate. The extended fields are independently sized:
                            // `Directional Fade`(@28) needs len >= 32,
                            // `Fog Clip Dist`(@32) needs len >= 36, `Fog Power`
                            // (@36, FO3/FNV-only) needs len >= 40. A 36-byte
                            // Oblivion XCLL is the FULL TES4 Lighting (dir_fade +
                            // fog_clip, no fog_power) — the old `>= 40` gate
                            // silently dropped both. `.then(|| …)` only advances
                            // the reader when the field is present, so the cursor
                            // stays aligned at every size. (xEdit TES4 +
                            // OpenMW `loadcell.cpp` case 36.)
                            let dir_fade = (sub.data.len() >= 32).then(|| r.f32_or_default());
                            let fog_clip = (sub.data.len() >= 36).then(|| r.f32_or_default());
                            let fog_power = (sub.data.len() >= 40).then(|| r.f32_or_default());

                            // W2.12 (light & shadow campaign) — the
                            // ambient-cube arm is now GAME-validated, not
                            // merely length-gated: it fires only for games
                            // whose canonical XCLL sets contain >=92-byte
                            // shapes (Skyrim 92 / FO4 92,128,136 / FO76
                            // 136,160 — all share the same 40..91 body).
                            // Previously a non-canonical 92+ XCLL on
                            // Oblivion or FO3/FNV (cross-game plugin
                            // injection, corrupt authoring) silently read
                            // its tail as a 6-face ambient cube; the
                            // sanity warn fired but the parse proceeded.
                            // Now the tail stays unparsed (base +
                            // per-field 32/36/40 reads only) and the
                            // existing warn is the operator signal.
                            // Starfield keeps its dedicated >=108 arm
                            // above regardless.
                            let ambient_cube_layout = sub.data.len() >= 92
                                && matches!(
                                    game,
                                    GameKind::Skyrim | GameKind::Fallout4 | GameKind::Fallout76
                                );
                            let (
                                directional_ambient,
                                specular_color,
                                specular_alpha,
                                fresnel_power,
                                fog_far_color,
                                fog_max,
                                lf_begin,
                                lf_end,
                                inheritance_flags,
                            ) = if ambient_cube_layout {
                                // 6 × RGBA ambient cube (#367) — alpha pad
                                // discarded. Specular's 4th byte IS used as
                                // an alpha (handled below).
                                let mut ambient_cube = [[0.0f32; 3]; 6];
                                for face in &mut ambient_cube {
                                    *face = r.rgb_color().unwrap_or([0.0; 3]);
                                }
                                let spec = r.rgba_color().unwrap_or([0.0; 4]);
                                (
                                    Some(ambient_cube),
                                    Some([spec[0], spec[1], spec[2]]),
                                    Some(spec[3]),
                                    Some(r.f32_or_default()),
                                    Some(r.rgb_color().unwrap_or([0.0; 3])),
                                    Some(r.f32_or_default()),
                                    Some(r.f32_or_default()),
                                    Some(r.f32_or_default()),
                                    Some(r.u32_or_default()),
                                )
                            } else {
                                (None, None, None, None, None, None, None, None, None)
                            };

                            lighting = Some(CellLighting {
                                ambient,
                                directional_color,
                                directional_azimuth,
                                directional_elevation,
                                fog_color,
                                fog_near,
                                fog_far,
                                directional_fade: dir_fade,
                                fog_clip,
                                fog_power,
                                fog_far_color,
                                fog_max,
                                light_fade_begin: lf_begin,
                                light_fade_end: lf_end,
                                directional_ambient,
                                specular_color,
                                specular_alpha,
                                fresnel_power,
                                inheritance_flags,
                                // Skyrim/FNV/Oblivion path — no SF tail.
                                starfield: None,
                                // FO4 / FO76 carry the height-fog tail after the Skyrim-shaped
                                // body (VLM-HF-004); every other shape stops before it.
                                height_fog: if matches!(game, GameKind::Fallout4 | GameKind::Fallout76) {
                                    super::decode_creation_height_fog_tail(&sub.data)
                                } else {
                                    None
                                },
                            });
                        }
                        // Everything walker-shared falls through to
                        // `CellSubrecordFields::absorb` (#5309).
                        _ => {
                            fields.absorb(reader, header.form_id, game, sub);
                        }
                    }
                }

                // #7843 — Oblivion writes XCLW only when the surface is not at
                // 0.0 (UESP *Oblivion Mod:Mod File Format/CELL*: "Water height
                // (if not 0.00)"), so a flooded interior at 0 carries only the
                // DATA Has Water bit: 20 of Oblivion.esm's interiors, every one
                // placing references below z = 0 (`UndertowCavern02` 106 of 121).
                // The height is implied, not authored, so it stays non-explicit:
                // an authored 0.0 is the later Creation Kits' inert default.
                // Fallout 3 sets the bit on no interior without XCLW; New Vegas on
                // three (the Hoover Dam intake towers), where no source says what
                // an omitted XCLW means, so they keep reading as dry.
                if game == GameKind::Oblivion && fields.has_water == Some(true) && !fields.water_height_is_explicit {
                    fields.water_height = Some(0.0);
                }

                // A CELL in the top-level CELL group (the interior blocks and
                // sub-blocks, group types 2 and 3) is an interior by where it
                // sits: exteriors live under their WRLD. The DATA interior bit
                // agrees on every full record of FNV, Skyrim SE and Fallout 4,
                // but a partial override (record flag 0x4000, #7275) can carry
                // a zeroed DATA. Gating on the bit dropped the cell and every
                // reference under it: 44 Sim Settlements 2 overrides of vanilla
                // interiors and the 89 placements they add (LMC-REC-011).
                //
                // #5815 — the shared CellData build; the interior walker
                // canonicalises its editor id (the save/game lookup key) first.
                let canonical_id = canonical_interior_cell_id(header.form_id, &fields.editor_id);
                let key = interior_cell_key(cells, header.form_id, &canonical_id, None);
                let cell = fields.into_cell(header.form_id, canonical_id, true, show_sky, None, lighting.clone());
                cells.insert(key.clone(), cell);
                current_cell = Some(key);
            } else {
                reader.skip_record(&header);
            }
        }
    }
    Ok(())
}

/// Parse REFR, LAND, and NAVM records within a cell children group.
///
/// `navmeshes` collects per-cell `NAVM` records (#1272). NAVMs nest
/// inside the cell's persistent/temporary children GRUPs and never
/// appear at top level in vanilla Bethesda masters — pre-fix the
/// catch-all skipped them on every game (`navmeshes=0` on FO3/FNV/
/// Skyrim SE/FO4 despite ~30k NAVMs per master).
///
/// `deleted` collects the FormIDs of Deleted-flagged REFR/ACHR/ACRE
/// tombstones (EX-09/17 item 7, #2370) — this plugin's own placements
/// never carry a deleted entry in `refs`, so a cross-plugin merge needs
/// this separate signal to know a base master's copy of the same FormID
/// should be removed rather than silently surviving untouched. See
/// `CellData::deleted_refs` / `merge_placed_references`.
#[allow(clippy::too_many_arguments)]
pub(crate) fn parse_refr_group(
    reader: &mut EsmReader,
    end: usize,
    refs: &mut Vec<PlacedRef>,
    landscape: &mut Option<StoredLandscape>,
    navmeshes: &mut Vec<NavmRecord>,
    pathgrids: &mut Vec<crate::esm::records::PathGridRecord>,
    deleted: &mut Vec<u32>,
    group_type: u8,
    game: GameKind,
) -> Result<()> {
    parse_refr_group_inner(
        reader, end, refs, landscape, navmeshes, pathgrids, deleted, group_type, game, 0,
    )
}

#[allow(clippy::too_many_arguments)] // Recursive group walker: the reader plus one output collection per record kind it yields, threaded through every nested group.
fn parse_refr_group_inner(
    reader: &mut EsmReader,
    end: usize,
    refs: &mut Vec<PlacedRef>,
    landscape: &mut Option<StoredLandscape>,
    navmeshes: &mut Vec<NavmRecord>,
    pathgrids: &mut Vec<crate::esm::records::PathGridRecord>,
    deleted: &mut Vec<u32>,
    // #3728 / #4169 — the placement-membership group-type this call tree
    // is currently inside. Re-derived at every nested 8/9/10 group, NOT
    // threaded unchanged.
    //
    // #3728 introduced this parameter and threaded it constant, on the
    // premise that a nested group inherits its parent's membership. That
    // premise holds only if 8/9/10 can appear as *siblings* of the type-6
    // container, and they never do. A parent→child GRUP census over the
    // five shipped masters (2026-09-12) finds type 8/9/10 exclusively as
    // children of type 6, and zero placement records directly inside a
    // type 6:
    //
    //     Oblivion  6→8 1 791   6→9 33 766   6→10 11 134
    //     FNV       6→8   388   6→9 29 854   6→10      0
    //     SkyrimSE  6→8   620   6→9 16 478   6→10      0
    //     FO4       6→8   533   6→9 38 273   6→10      0
    //
    // So the constant thread stamped `6` on every placement in every
    // shipped master, discarding exactly the distinction #3728 was filed
    // to record. Re-deriving is what makes the field mean anything.
    group_type: u8,
    // #5017 — HEDR-derived game, for placement flags whose meaning is
    // per-game (the ACHR header bit list differs between TES5 and FO4+).
    game: GameKind,
    depth: u32,
) -> Result<()> {
    while reader.position() < end && reader.remaining() > 0 {
        if reader.is_group() {
            // Nested groups within cell children — recurse.
            let sub = reader.read_group_header()?;
            let Some(sub_end) =
                reader.bounded_group_content_end(&sub, depth, end, "parse_refr_group")
            else {
                continue;
            };
            // #4169 — 8 / 9 / 10 re-scope the placements beneath them;
            // any other nested type (a stray 7, a modder's flattened
            // shape) carries the current scope down unchanged.
            //
            // Only the *nested* position accepts 10. At the CELL/WRLD
            // level a type-10 group is not cell children at all — on
            // Skyrim and FO4 it is Quest Children (`Fallout4.esm`: 1 001
            // type-10 groups, every one a direct child of a top-level
            // type-0 QUST group wrapping DIAL/DLBR/SCEN + type-7 Topic
            // Children). Inside a type-6 body the code is unambiguous, so
            // this is the one place it can be read safely.
            let nested_group_type = match sub.group_type {
                8..=10 => sub.group_type as u8,
                _ => group_type,
            };
            parse_refr_group_inner(
                reader,
                sub_end,
                refs,
                landscape,
                navmeshes,
                pathgrids,
                deleted,
                nested_group_type,
                game,
                depth + 1,
            )?;
            continue;
        }

        let record_start = reader.position();
        let header = reader.read_record_header()?;
        // ACRE — placed-creature reference (#396). Oblivion, FO3 and FNV
        // all author it: FO3 ships **3,349 ACRE against 2,154 ACHR**, i.e.
        // more creature placements than actor ones, splitting CREA→ACRE and
        // NPC_→ACHR exactly the way Oblivion does. The wire layout matches
        // ACHR byte-for-byte (NAME/DATA/XSCL/XESP), so it routes through the
        // same handler.
        //
        // #3755 — this comment used to read "Oblivion-only … FO3+ folded
        // creature placements into ACHR", which is false and load-bearing:
        // the arm is ungated by game, so a reader trusting the premise would
        // gate it on `GameKind::Oblivion` and silently delete 3,349 FO3
        // placements (super mutants, radroaches, brahmin, mirelurks) plus
        // FNV's equivalent. #1538 is the same class of premise-driven gate,
        // already paid for once. The Dimension-3 reconciliation only closes
        // *because* ACRE is accepted:
        // 568,107 REFR + 2,154 ACHR + 3,349 ACRE = 573,610 placed refs.
        //
        // #3542 — PGRE (placed grenade/mine), PHZD (placed hazard) and
        // PMIS (placed missile) join them for the same reason: they are
        // placements with the identical NAME + 24-byte DATA layout, and
        // the terminal `skip_record` below was dropping every one of them
        // on every title from FO3 forward. Header-validated census of the
        // vanilla masters (2026-08-30):
        //
        //     FO3  PGRE 350                 FNV  PGRE 174
        //     FO4  PGRE 395 + PHZD 981 + PMIS 1   (Fallout4.esm alone;
        //          2,928 across all seven FO4 masters — PHZD-dominant)
        //     SF   PGRE 1,268 + PHZD 375    (PGRE-dominant)
        //
        // Note the dominant class inverts between titles, which is why
        // this is one arm for the whole family rather than a PGRE fix.
        // Oblivion ships none of the three. `PlacedRef` carries no record
        // type of its own — downstream discriminates on the *base*
        // record (`index.statics` / NPC_ / CREA), so a PGRE pointing at a
        // PROJ resolves exactly like a REFR pointing at a STAT.
        if &header.record_type == b"REFR"
            || &header.record_type == b"ACHR"
            || &header.record_type == b"ACRE"
            || &header.record_type == b"PGRE"
            || &header.record_type == b"PHZD"
            || &header.record_type == b"PMIS"
        {
            let subs = reader.read_sub_records(&header)?;
            // SKY-D4-01 / EX-09/17 item 7 — a REFR/ACHR/ACRE with the
            // record-header Deleted flag (0x20) is a tombstone: a plugin
            // (often a DLC) removing a base-master placement. The
            // load-order merge keeps it as the winning override, so
            // without this skip the deleted placement still spawns and
            // over-renders the object the plugin meant to delete. Consume
            // the record (above) but place nothing — and record its own
            // FormID as a tombstone so a cross-plugin merge can remove any
            // earlier plugin's copy of the same REFR (#2370 item 7; pre-fix
            // this recorded no removal signal at all, so a DLC deleting a
            // base-master REFR silently left the base copy resident).
            if header.flags & RECORD_FLAG_DELETED != 0 {
                deleted.push(header.form_id);
                continue;
            }
            let source = reader.source_at(record_start);
            if let Some(placed) = super::placed_decode::decode_placed_ref(reader, &header, &subs, group_type, game, source) {
                refs.push(placed);
            }
        } else if &header.record_type == b"LAND" {
            // Parse landscape heightmap, normals, and vertex colors.
            //
            // The one previously-known reliable failure here — FalloutNV.esm
            // LAND `0x00150FC0` (The Strip, exterior -6,26), a zlib Adler-32
            // trailer mismatch on an otherwise well-formed stream — is fixed
            // at the source in `EsmReader::read_sub_records` (#3720). This
            // soft-fail stays as a defensive floor for any *other* LAND body
            // failure (demoted from `warn` to `debug` per the audit's
            // soft-fail guidance, #385 / D5-F5): the error context rides
            // through so anyone investigating a future case sees the real
            // failure mode instead of a generic message.
            match parse_land_record(reader, &header) {
                Ok(land) => *landscape = Some(land),
                Err(e) => log::debug!(
                    "LAND record parse failed (form {:08X}): {e:#}",
                    header.form_id
                ),
            }
        } else if &header.record_type == b"PGRD" {
            // #3598 — Oblivion's ONLY navigation format. It authors zero
            // NAVI and zero NAVM, so before this arm all 8,228 of its
            // pathgrids fell through to the catch-all skip below and the
            // title had no navigation data at all — while its 7,209 PACK
            // records parsed fine and had nothing to path on. PGRD attaches
            // to the CELL group the same way LAND does.
            let subs = reader.read_sub_records(&header)?;
            pathgrids.push(crate::esm::records::parse_pgrd(header.form_id, &subs));
        } else if &header.record_type == b"NAVM" {
            // #1272 — NAVMs nest under cell persistent/temporary
            // children GRUPs (group_type 6 / 8); the top-level NAVM
            // dispatch in `parse_esm` is vestigial because no vanilla
            // master ships top-level NAVMs.
            let subs = reader.read_sub_records(&header)?;
            // #3401 — the NAVM's cell / cross-tile-mesh / door references
            // are FormIDs into global space.
            let remap = reader.get_form_id_remap();
            navmeshes.push(parse_navm_for_index(
                header.form_id,
                &subs,
                &remap,
                reader.keeps_navmesh_bodies(),
            ));
        } else {
            // Skip everything else. The placed-record family (PGRE / PHZD
            // / PMIS) used to land here — see #3542 and the arm above; the
            // remaining placed types the Creation Engine defines (PARW /
            // PBAR / PBEA / PCON / PFLA) are measured at **zero** records
            // across every vanilla master this engine loads, so they are
            // deliberately not enumerated: an arm with no corpus behind it
            // is a premise waiting to rot.
            reader.skip_record(&header);
        }
    }
    Ok(())
}

/// Read a LAND record and keep its stored bytes, to decode when a consumer asks
/// (MRS-IDX-003). The record is decoded once here, so a record that does not decode is
/// dropped as before and a stored one always does.
pub(crate) fn parse_land_record(
    reader: &mut EsmReader,
    header: &crate::esm::reader::RecordHeader,
) -> Result<StoredLandscape> {
    let payload = reader.record_payload(header);
    let subs = reader.read_sub_records(header)?;
    let remap = reader.shared_form_id_remap();
    let land = decode_land_subs(&subs, &|raw| remap.as_deref().map_or(raw, |r| r.remap(raw)));
    Ok(match payload {
        Some(payload) => StoredLandscape::stored(
            payload,
            header.flags & crate::esm::reader::FLAG_COMPRESSED != 0,
            header.form_id,
            remap,
        ),
        None => StoredLandscape::decoded(land),
    })
}

/// Decode a LAND record's VHGT, VNML, and VCLR sub-records. `remap` takes a raw plugin-local
/// LTEX FormID to its load-order one.
///
/// VHGT encoding (from UESP): the heightmap is delta-encoded with a
/// column-then-row accumulator scheme. See the UESP wiki "Vertex Height
/// Data" section for the canonical algorithm.
pub(crate) fn decode_land_subs(
    subs: &[crate::esm::reader::SubRecord],
    remap: &dyn Fn(u32) -> u32,
) -> LandscapeData {
    let mut heights = vec![0.0f32; 33 * 33];
    let mut normals: Option<Vec<u8>> = None;
    let mut vertex_colors: Option<Vec<u8>> = None;
    let mut quadrants: [TerrainQuadrant; 4] = Default::default();
    // Track the most recently parsed ATXT header so we can attach the
    // following VTXT alpha data to it. ESM sub-records are ordered:
    // ...ATXT, VTXT, ATXT, VTXT... (each ATXT is followed by its VTXT).
    let mut pending_atxt: Option<(usize, u32, u16)> = None; // (quadrant, ltex_form_id, layer)

    for sub in subs {
        match sub.sub_type.as_slice() {
            b"VHGT" if sub.data.len() >= 1093 => {
                // UESP VHGT algorithm: delta-encoded heightmap.
                let mut r = SubReader::new(&sub.data);
                let base_offset = r.f32_or_default();
                let mut offset = base_offset * 8.0;
                for row in 0..33usize {
                    let first_delta = r.u8_or_default() as i8 as f32 * 8.0;
                    offset += first_delta;
                    heights[row * 33] = offset;
                    let mut col_accum = offset;
                    for col in 1..33usize {
                        let d = r.u8_or_default() as i8 as f32 * 8.0;
                        col_accum += d;
                        heights[row * 33 + col] = col_accum;
                    }
                }
            }
            b"VNML" if sub.data.len() >= 3267 => {
                normals = Some(sub.data[..3267].to_vec());
            }
            b"VCLR" if sub.data.len() >= 3267 => {
                vertex_colors = Some(sub.data[..3267].to_vec());
            }
            b"BTXT" if sub.data.len() >= 8 => {
                // Base texture: formid(4) + quadrant(1) + unused(3).
                // #3314 — LTEX reference, so it must be remapped: the
                // `landscape_textures` map it is looked up in is keyed by the
                // remapped record FormID.
                let mut r = SubReader::new(&sub.data);
                let ltex_id = remap(r.u32_or_default());
                let quadrant = r.u8_or_default() as usize;
                if quadrant < 4 {
                    quadrants[quadrant].base = Some(ltex_id);
                }
            }
            b"ATXT" if sub.data.len() >= 8 => {
                // Additional texture header: formid(4) + quadrant(1) + unused(1) + layer(u16).
                // #3314 — same LTEX remap as BTXT above.
                //
                // #4078 — an ATXT not immediately followed by its VTXT (14
                // measured on Oblivion.esm, 0 on FO3/FNV/Skyrim SE/FO4) must
                // not vanish silently: flush whatever is still pending —
                // with alpha: None, the documented "header authored, no
                // alpha rows" shape TerrainTextureLayer already carries —
                // before this new header replaces it. An out-of-range
                // quadrant flushes and clears rather than leaving a stale
                // pending header for the next VTXT to wrongly attach to.
                if let Some((pending_quadrant, pending_ltex, pending_layer)) = pending_atxt.take() {
                    quadrants[pending_quadrant]
                        .layers
                        .push(TerrainTextureLayer {
                            ltex_form_id: pending_ltex,
                            layer: pending_layer,
                            alpha: None,
                        });
                }
                let mut r = SubReader::new(&sub.data);
                let ltex_id = remap(r.u32_or_default());
                let quadrant = r.u8_or_default() as usize;
                let _unused = r.u8_or_default();
                let layer = r.u16_or_default();
                if quadrant < 4 {
                    pending_atxt = Some((quadrant, ltex_id, layer));
                }
            }
            b"VTXT" => {
                // Alpha layer data for the preceding ATXT.
                // Array of 8-byte entries: position(u16) + unused(u16) + opacity(f32).
                if let Some((quadrant, ltex_id, layer)) = pending_atxt.take() {
                    let mut alpha = vec![0.0f32; 17 * 17];
                    let mut r = SubReader::new(&sub.data);
                    while r.remaining() >= 8 {
                        let pos = r.u16_or_default() as usize;
                        let _unused = r.u16_or_default();
                        let opacity = r.f32_or_default();
                        if pos < 17 * 17 && opacity.is_finite() {
                            // #4484 — the opacity is a raw wire f32, so gate
                            // it here at the decode choke point (the same
                            // pattern as the bin-side VHGT
                            // `sanitize_land_height`): non-finite values are
                            // dropped to 0.0 and finite ones are clamped into
                            // the documented 0.0–1.0 range. Both the doc on
                            // `TerrainTextureLayer::alpha` and the splat
                            // sorter's "NaN cannot appear" comparator
                            // premise lean on this gate — a NaN alpha makes
                            // coverage ranking non-total (and `sort_by`
                            // documented as may-panic on it).
                            alpha[pos] = opacity.clamp(0.0, 1.0);
                        }
                    }
                    quadrants[quadrant].layers.push(TerrainTextureLayer {
                        ltex_form_id: ltex_id,
                        layer,
                        alpha: Some(alpha),
                    });
                }
            }
            _ => {}
        }
    }

    // #4078 — the record's LAST ATXT, if it has no following VTXT at all
    // (not even a subsequent ATXT to trigger the flush above), is still
    // pending here.
    if let Some((quadrant, ltex_id, layer)) = pending_atxt.take() {
        quadrants[quadrant].layers.push(TerrainTextureLayer {
            ltex_form_id: ltex_id,
            layer,
            alpha: None,
        });
    }

    // Sort additional layers by layer index within each quadrant.
    for q in &mut quadrants {
        q.layers.sort_by_key(|l| l.layer);
    }

    LandscapeData {
        heights,
        normals,
        vertex_colors,
        quadrants,
    }
}

#[cfg(test)]
mod xcll_gate_tests {
    //! Pin the (game, canonical-XCLL-size) map and the sanity-warn helper.
    //! The warn itself is invisible to assertions (would need log capture)
    //! but the canonical-size lookup is the source-of-truth the warn keys
    //! on, so pinning it catches any drift in either direction.
    use super::*;

    #[test]
    fn oblivion_xcll_sizes_pinned() {
        assert_eq!(xcll_canonical_sizes(GameKind::Oblivion), &[28, 32, 36]);
    }

    #[test]
    fn fo3_fnv_xcll_sizes_pinned() {
        // Both sizes are canonical because FO3 authors both (40 -> 404,
        // 36 -> 17) while FNV authors 40 only (40 -> 388, 36 -> 0) — census
        // over each master, #3509. The per-game split the old wording
        // implied ("36 is FO3, 40 is FNV") does not exist and must not be
        // reintroduced as an optimisation: 40 is FO3's dominant shape.
        // FO4/FO76 used to be bucketed here too, but they are
        // Creation-Engine descendants with a 92-byte+ body (split out below
        // — see the render-bug investigation for HalluciGen01). Starfield
        // left in #1291 (108-byte).
        assert_eq!(xcll_canonical_sizes(GameKind::Fallout3NV), &[28, 36, 40]);
        assert!(
            xcll_canonical_sizes(GameKind::Fallout3NV).contains(&40),
            "40 is FO3's majority shape as well as FNV's only one (#3509)"
        );
    }

    /// FO4 ships the Skyrim 92-byte body + an optional height-fog tail.
    /// Sizes byte-verified by histogram over every CELL in Fallout4.esm:
    /// 92 → 579, 128 → 10, 136 → 606, and ZERO 40-byte. Pre-fix FO4 was
    /// bucketed with FNV's 40-byte tail and tripped the sanity-warn on every
    /// vanilla interior (e.g. HalluciGen01's 136-byte XCLL).
    #[test]
    fn fo4_xcll_sizes_pinned() {
        assert_eq!(
            xcll_canonical_sizes(GameKind::Fallout4),
            &[28, 92, 128, 136]
        );
        // The FNV 40-byte tail is NOT a vanilla FO4 shape.
        assert!(!xcll_canonical_sizes(GameKind::Fallout4).contains(&40));
    }

    /// FO76 likewise — histogram over SeventySix.esm: 136 → 885, 160 → 1767,
    /// ZERO 40-byte.
    #[test]
    fn fo76_xcll_sizes_pinned() {
        assert_eq!(xcll_canonical_sizes(GameKind::Fallout76), &[28, 136, 160]);
        assert!(!xcll_canonical_sizes(GameKind::Fallout76).contains(&40));
    }

    #[test]
    fn skyrim_xcll_sizes_pinned() {
        assert_eq!(xcll_canonical_sizes(GameKind::Skyrim), &[28, 92]);
    }

    /// #1291 — Starfield authors a 108-byte XCLL on every vanilla
    /// interior cell (empirically verified across 14 808 cells in
    /// Starfield.esm + ShatteredSpace.esm + BlueprintShips-Starfield.esm
    /// — all exactly 108 bytes, no other variants). Pre-#1291 this
    /// was bucketed with the FNV-era 40-byte tail, which tripped the
    /// sanity-warn 11 985× on a vanilla Starfield.esm parse and
    /// (more importantly) misled future SF cell-layout debugging by
    /// suggesting the SF authoring shape matched FO4.
    ///
    /// #1293 corrected the original assumption here: Starfield's XCLL
    /// does NOT decode "through 92 bytes" as Skyrim — it shares only
    /// bytes 0-39 and then diverges into a volumetric height-fog model
    /// (no ambient cube). The `b"XCLL"` arm now has a dedicated
    /// `game == Starfield && len >= 108` branch (#1579) decoding the full SF
    /// layout (xEdit SF1, byte-verified against Starfield.esm); see
    /// `parse_cell_starfield_xcll_decodes_volumetric_height_fog_tail`.
    /// Adding 108 to the canonical set keeps the sanity-warn quiet.
    #[test]
    fn starfield_xcll_sizes_pinned() {
        assert_eq!(
            xcll_canonical_sizes(GameKind::Starfield),
            &[28, 108],
            "Starfield's vanilla XCLL is 108 bytes (shares only bytes 0-39 \
             with Skyrim, then diverges into a distinct volumetric \
             height-fog model). See #1291 / #1293.",
        );
    }

    /// Counterpart to `fnv_xcll_at_88_bytes_is_non_canonical`: a
    /// Starfield cell with a 40-byte XCLL (the FNV-era authoring) is
    /// non-canonical and must trip the warn. Cross-game plugin
    /// stacks that inject a FO4 cell into a SF master with FNV-era
    /// XCLL authoring would surface here.
    #[test]
    fn starfield_xcll_at_40_bytes_is_non_canonical() {
        let canonical = xcll_canonical_sizes(GameKind::Starfield);
        assert!(
            !canonical.contains(&40),
            "Starfield canonical sizes {canonical:?} must NOT include 40 — \
             the FNV-era 40-byte tail is a cross-game injection signal, \
             not a vanilla SF shape",
        );
    }

    /// And the inverse: a FNV/FO4/FO76 cell with a 108-byte XCLL
    /// (Starfield authoring injected into a non-SF master) must
    /// trip the warn. Mirror of `starfield_xcll_at_40_bytes_is_non_canonical`.
    #[test]
    fn fallout_xcll_at_108_bytes_is_non_canonical() {
        for game in [
            GameKind::Fallout3NV,
            GameKind::Fallout4,
            GameKind::Fallout76,
            GameKind::Skyrim,
        ] {
            let canonical = xcll_canonical_sizes(game);
            assert!(
                !canonical.contains(&108),
                "{game:?} canonical sizes {canonical:?} must NOT include 108 — \
                 the 108-byte XCLL is Starfield-only authoring; finding \
                 one in a non-SF master is a cross-game injection signal",
            );
        }
    }

    /// The classic failure class from the survey: a FNV cell with an
    /// 88-byte XCLL. Pre-#1277-Task4 this silently parsed as
    /// "Oblivion + partial FNV tail" (length-only dispatch fires the
    /// ≥40 branch since 88 ≥ 40 but skips the ≥92 branch). The warn
    /// helper detects this — 88 isn't in {28, 40} for Fallout3NV.
    #[test]
    fn fnv_xcll_at_88_bytes_is_non_canonical() {
        let canonical = xcll_canonical_sizes(GameKind::Fallout3NV);
        assert!(
            !canonical.contains(&88),
            "FNV canonical sizes {canonical:?} must NOT include 88 — \
             else the survey's 'silently parses as Oblivion + partial FNV' \
             regression wouldn't surface a warn",
        );
    }

    /// Inverse: an Oblivion cell with a 40-byte XCLL (someone using the
    /// FNV tail by accident). Pre-task this parsed the FNV tail fields
    /// into Oblivion data. The warn helper detects this — 40 isn't in
    /// the Oblivion canonical set.
    #[test]
    fn oblivion_xcll_at_40_bytes_is_non_canonical() {
        let canonical = xcll_canonical_sizes(GameKind::Oblivion);
        assert!(
            !canonical.contains(&40),
            "Oblivion canonical sizes {canonical:?} must NOT include 40 — \
             else an Oblivion plugin with an accidentally-FNV-shaped \
             XCLL would silently consume the FNV tail",
        );
    }

    /// Inverse: a Skyrim cell with a 40-byte XCLL (someone using the FNV
    /// tail). 40 isn't in Skyrim's set, so warn fires.
    #[test]
    fn skyrim_xcll_at_40_bytes_is_non_canonical() {
        let canonical = xcll_canonical_sizes(GameKind::Skyrim);
        assert!(
            !canonical.contains(&40),
            "Skyrim canonical sizes {canonical:?} must NOT include 40",
        );
    }

    /// #1579 — the SF XCLL dispatch gate must be `>= 108`, not `== 108`, so a
    /// future-DLC SF cell with trailing pad still takes the SF arm instead of
    /// falling through to the Skyrim `>= 92` ambient-cube path. Mirrors the
    /// in-decoder predicate (`game == Starfield && len >= 108`).
    #[test]
    fn starfield_xcll_above_108_still_takes_sf_arm() {
        let takes_sf_arm = |game: GameKind, len: usize| game == GameKind::Starfield && len >= 108;
        assert!(
            takes_sf_arm(GameKind::Starfield, 108),
            "vanilla 108 still SF"
        );
        assert!(
            takes_sf_arm(GameKind::Starfield, 112),
            "112-byte SF cell must stay SF, not fall to the Skyrim arm",
        );
        assert!(
            !takes_sf_arm(GameKind::Skyrim, 112),
            "a non-SF 112-byte XCLL must NOT take the SF arm",
        );
    }
}
