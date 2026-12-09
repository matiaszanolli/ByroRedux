//! TREE — Pre-Skyrim tree base record.
//!
//! Oblivion / Fallout 3 / Fallout New Vegas use TREE records to attach
//! a SpeedTree binary (`.spt`) to a placeable form. Every TREE REFR in a
//! cell points back to a TREE base whose MODL field is the `.spt` path.
//! Skyrim and later dropped `.spt` and bake tree geometry into NIFs
//! rooted at `BSTreeNode`; on Skyrim+, TREE records still exist but their
//! MODL points at a regular NIF (no SpeedTree binary involved).
//!
//! **Sub-record layout** (cross-referenced against OpenMW's
//! `components/esm4/loadtree.cpp` and the FO3 / FNV / Oblivion .esm
//! corpora — fields OpenMW skips are captured here as raw byte arrays
//! so downstream consumers can inspect them without re-walking the
//! sub-record list):
//!
//! - `EDID` — editor ID (z-string).
//! - `OBND` — object bounds (six i16, [−x, −y, −z, +x, +y, +z]).
//! - `MODL` — model path (z-string). Pre-Skyrim points at a `.spt`;
//!   Skyrim+ at a `.nif`.
//! - `MODT` / `MODC` / `MODS` / `MODF` — model-data hashes (skipped).
//! - `ICON` — leaf billboard texture path (z-string).
//! - `MODB` — bound radius (f32).
//! - `SNAM` — on a `.spt` record, SpeedTree seeds: an array of u32
//!   ([UESP](https://en.uesp.net/wiki/Oblivion_Mod:Mod_File_Format/TREE);
//!   xEdit's TES4 and FO3 definitions agree). In Skyrim the same four
//!   letters are the harvest sound's form ID, so they are read as seeds
//!   only when `MODL` names a `.spt`.
//! - `CNAM` — on Oblivion / FO3 / FNV, the eight named fields of
//!   [`TreeData`] in 32 bytes (same two sources; all 142 Oblivion, 9 FO3
//!   and 3 FNV vanilla records have that length). Skyrim's `CNAM` is a
//!   different, longer layout (xEdit TES5) and is not decoded.
//! - `BNAM` — billboard width/height (two f32). Present on 100% of
//!   vanilla Oblivion/FO3/FNV `.spt`-bearing records (Oblivion ships it
//!   too, unlike an earlier claim here); absent on Skyrim+. Captured as
//!   `(width, height)` when shaped like that, else left as `None`.
//! - `FULL` — display name (lstring on localised plugins, else z-string).
//! - `PFIG` — harvest base form (u32 form ID, ALCH or INGR usually).
//! - `PFPC` — per-season harvest probability (skipped — gameplay only).
//!
//! Pre-#TREE wiring this record was collapsed into the generic MODL-only
//! path at [`super::mod`]'s `parse_modl_group` arm alongside STAT / MSTT
//! / FURN / etc., so every field beyond MODL was discarded silently.
//! That's a problem for the FNV / FO3 / Oblivion compatibility path because
//! `.spt` files need ICON for the leaf texture and BNAM for fallback sizing.

use super::common::{find_sub, read_f32_sub, read_u32_sub, remap_fid, CommonNamedFields};
use crate::esm::reader::{FormIdRemap, SubRecord};
use crate::esm::sub_reader::SubReader;

/// Object bounds from an OBND sub-record (6 × i16, [−x, −y, −z, +x, +y, +z]).
/// Captured raw — the cell loader converts to engine units when needed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ObjectBounds {
    pub min: [i16; 3],
    pub max: [i16; 3],
}

impl ObjectBounds {
    /// Wire size of an `OBND` payload: six little-endian `i16`.
    pub const WIRE_SIZE: usize = 12;

    /// Decode the `OBND` sub-record from a record's sub-record list, or
    /// `None` when the record omits it or the payload is truncated.
    ///
    /// Shared with `GRAS` (#3807) rather than re-rolled there — `OBND` is a
    /// universal FO3+ sub-record with one layout, and a second copy of this
    /// walk is a second place for a field-order mistake to hide.
    pub fn from_subs(subs: &[SubRecord]) -> Option<Self> {
        let data = find_sub(subs, b"OBND")?;
        if data.len() < Self::WIRE_SIZE {
            return None;
        }
        let mut r = SubReader::new(data);
        Some(Self {
            min: [r.i16().ok()?, r.i16().ok()?, r.i16().ok()?],
            max: [r.i16().ok()?, r.i16().ok()?, r.i16().ok()?],
        })
    }

    /// Extent along `axis` (0 = x, 1 = y, 2 = z), in raw record units.
    ///
    /// Negative when the record's bounds are inverted (authored, not
    /// impossible), so callers that need a magnitude must clamp.
    pub fn extent(&self, axis: usize) -> i32 {
        i32::from(self.max[axis]) - i32::from(self.min[axis])
    }

    /// True when every component is zero — the "bounds were never computed"
    /// state, which is how the Creation Kit ships a record whose model was
    /// never re-bounded. Distinct from a genuinely degenerate model, and the
    /// distinction matters: a consumer must fall back rather than believe a
    /// zero size. 15 of FNV's 24 `GRAS` records and 6 of Skyrim's 27 are in
    /// this state (#3807 census).
    pub fn is_unset(&self) -> bool {
        self.min == [0; 3] && self.max == [0; 3]
    }
}

/// `CNAM` of an Oblivion / Fallout 3 / New Vegas tree. The field names are
/// UESP's and xEdit's; what each does in the original is described by the
/// [Construction Set wiki](https://cs.uesp.net/wiki/Tree).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TreeData {
    pub leaf_curvature: f32,
    pub min_leaf_angle: f32,
    pub max_leaf_angle: f32,
    pub branch_dimming: f32,
    pub leaf_dimming: f32,
    /// How far out the canopy shadow is drawn, in units. The one integer
    /// field (signed, per xEdit). Stored as authored: 7 vanilla Oblivion
    /// records hold xEdit's default, `0xCDCDCDC0`, which is negative.
    pub shadow_radius: i32,
    pub rock_speed: f32,
    pub rustle_speed: f32,
}

impl TreeData {
    /// Payload size of the layout.
    pub const WIRE_SIZE: usize = 32;

    /// Decode a `CNAM` payload; `None` for any other length, which is
    /// another layout.
    pub fn decode(data: &[u8]) -> Option<Self> {
        if data.len() != Self::WIRE_SIZE {
            return None;
        }
        let mut r = SubReader::new(data);
        Some(Self {
            leaf_curvature: r.f32().ok()?,
            min_leaf_angle: r.f32().ok()?,
            max_leaf_angle: r.f32().ok()?,
            branch_dimming: r.f32().ok()?,
            leaf_dimming: r.f32().ok()?,
            shadow_radius: r.i32().ok()?,
            rock_speed: r.f32().ok()?,
            rustle_speed: r.f32().ok()?,
        })
    }
}

/// A parsed TREE base record. Every field defaults to its zero-value /
/// `None` when the corresponding sub-record is absent — the SpeedTree
/// importer falls back to a textured billboard placeholder when the
/// `.spt` data isn't recoverable.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct TreeRecord {
    pub form_id: u32,
    pub editor_id: String,
    /// MODL — `.spt` path on Oblivion / FO3 / FNV; a regular `.nif` path
    /// on Skyrim+. Empty when the author shipped a stub TREE without a
    /// model (rare; observed in some mod content but no vanilla data).
    pub model_path: String,
    /// ICON — leaf billboard texture. Always a `.dds` (or `.tga` on
    /// Oblivion). The SpeedTree runtime samples this for every animated
    /// leaf card; the placeholder fallback uses it as the only visible
    /// surface when `.spt` decoding stalls.
    pub leaf_texture: String,
    /// FULL — localised display name. On localised plugins (Skyrim+
    /// with the TES4 `Localized` flag set) this will be a `<lstring
    /// 0x…>` placeholder until the .strings loader lands; on
    /// non-localised plugins (every Oblivion / FO3 / FNV) it's the
    /// inline cstring.
    pub full_name: String,
    /// MODB — bound radius (object-space). Used by the cell loader's
    /// frustum culler for first-pass rejection.
    pub bound_radius: f32,
    /// OBND — object bounds. `None` on records without OBND (most
    /// pre-Oblivion content, plus rare authoring oversights).
    pub bounds: Option<ObjectBounds>,
    /// SNAM — SpeedTree seeds, in authored order. Empty when the record
    /// has none or its model is not a `.spt`. The placeholder import
    /// ignores them; the tree generator is their consumer (TREE PRD
    /// Phase 2).
    pub seeds: Vec<u32>,
    /// CNAM — `None` when absent or not the 32-byte layout. The generated
    /// tree route reads it (`tree_geometry::leaf_shape`); the placeholder
    /// import does not.
    pub tree_data: Option<TreeData>,
    /// BNAM — billboard width / height. Present on vanilla Oblivion too
    /// (100% of `.spt`-bearing records across all three games); `None`
    /// only on Skyrim+ (TREE records dropped the field).
    pub billboard_size: Option<(f32, f32)>,
    /// PFIG — harvest base form (ALCH on Oblivion, INGR on FO3/FNV).
    /// Empty / `None` on non-harvestable trees and on every Skyrim+
    /// TREE (harvest moved to ACTI activator records).
    pub harvest_form: Option<u32>,
}

impl TreeRecord {
    /// True when the model path ends in `.spt` (case-insensitive). Used
    /// by the cell loader to route TREE REFRs through the
    /// `crates/spt/` parser instead of the NIF loader.
    pub fn has_speedtree_binary(&self) -> bool {
        names_speedtree_binary(&self.model_path)
    }
}

/// Whether a `MODL` path ends in `.spt`, in any case.
fn names_speedtree_binary(model_path: &str) -> bool {
    model_path
        .rsplit('.')
        .next()
        .is_some_and(|ext| ext.eq_ignore_ascii_case("spt"))
}

/// Parse a TREE record from its sub-record list. Unknown sub-records
/// (MODT / MODC / MODS / MODF model-data hashes, PFPC harvest
/// probabilities) are ignored; any subrecord we don't recognise just
/// passes through silently rather than panicking — same convention as
/// every other parser in this module.
pub fn parse_tree(form_id: u32, subs: &[SubRecord], remap: &Option<FormIdRemap>) -> TreeRecord {
    // EDID / FULL / MODL / ICON via shared helper — TD3-203 / #1113.
    let common = CommonNamedFields::from_subs_with_remap(subs, remap);
    let bound_radius = read_f32_sub(subs, b"MODB").unwrap_or(0.0);
    // #3401 — `PFIG` names the INGR/ALCH this tree yields.
    let harvest_form = read_u32_sub(subs, b"PFIG").map(|f| remap_fid(f, remap));

    let bounds = ObjectBounds::from_subs(subs);

    // SNAM: every full u32; a trailing partial one is dropped (defensive
    // against a corrupt mod payload). Only a `.spt` record's SNAM holds
    // seeds — see the module doc.
    let seeds = find_sub(subs, b"SNAM")
        .filter(|_| names_speedtree_binary(&common.model_path))
        .map(|data| {
            data.as_chunks::<4>()
                .0
                .iter()
                .map(|c| u32::from_le_bytes(*c))
                .collect()
        })
        .unwrap_or_default();

    let tree_data = find_sub(subs, b"CNAM").and_then(TreeData::decode);

    // BNAM is 2 × f32 (billboard width, billboard height), present on
    // 100% of vanilla `.spt`-bearing records across Oblivion/FO3/FNV
    // (Oblivion ships it too). Skyrim+ TREE records drop BNAM (no
    // SpeedTree binary so no leaf billboards).
    let billboard_size = find_sub(subs, b"BNAM").and_then(|data| {
        if data.len() < 8 {
            return None;
        }
        let mut r = SubReader::new(data);
        Some((r.f32().ok()?, r.f32().ok()?))
    });

    TreeRecord {
        form_id,
        editor_id: common.editor_id,
        model_path: common.model_path,
        leaf_texture: common.icon_path,
        full_name: common.full_name,
        bound_radius,
        bounds,
        seeds,
        tree_data,
        billboard_size,
        harvest_form,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::esm::records::test_support::sub;

    fn obnd_bytes(min: [i16; 3], max: [i16; 3]) -> Vec<u8> {
        let mut v = Vec::with_capacity(12);
        for x in min.iter().chain(max.iter()) {
            v.extend_from_slice(&x.to_le_bytes());
        }
        v
    }

    fn snam_bytes(seeds: &[u32]) -> Vec<u8> {
        let mut v = Vec::with_capacity(seeds.len() * 4);
        for &i in seeds {
            v.extend_from_slice(&i.to_le_bytes());
        }
        v
    }

    fn cnam_bytes(params: &[f32]) -> Vec<u8> {
        let mut v = Vec::with_capacity(params.len() * 4);
        for &p in params {
            v.extend_from_slice(&p.to_le_bytes());
        }
        v
    }

    /// A 32-byte `CNAM` with UESP's example values.
    fn tree_data_bytes(shadow_radius: i32) -> Vec<u8> {
        let mut v = cnam_bytes(&[2.5, 5.0, 85.0, 0.5, 0.7]);
        v.extend_from_slice(&shadow_radius.to_le_bytes());
        v.extend_from_slice(&cnam_bytes(&[1.0, 1.2]));
        v
    }

    /// Realistic FNV TREE record: every sub-record present and MODL points
    /// at a `.spt`.
    #[test]
    fn parse_fnv_full_record_round_trips_every_field() {
        let subs = vec![
            sub(b"EDID", b"TreeJoshua01\0"),
            sub(b"OBND", obnd_bytes([-128, -128, 0], [128, 128, 512])),
            sub(b"MODL", b"meshes\\trees\\treejoshua01.spt\0"),
            sub(b"MODB", 1.5f32.to_le_bytes()),
            sub(b"ICON", b"textures\\trees\\joshua_leaf.dds\0"),
            sub(b"SNAM", snam_bytes(&[0, 2, 5, 7])),
            sub(b"CNAM", tree_data_bytes(263)),
            sub(b"BNAM", cnam_bytes(&[64.0, 128.0])),
            sub(b"PFIG", 0x000A1234u32.to_le_bytes()),
            sub(b"FULL", b"Joshua Tree\0"),
        ];
        let tree = parse_tree(0x000DEAD0, &subs, &None);

        assert_eq!(tree.form_id, 0x000DEAD0);
        assert_eq!(tree.editor_id, "TreeJoshua01");
        assert_eq!(tree.model_path, "meshes\\trees\\treejoshua01.spt");
        assert_eq!(tree.leaf_texture, "textures\\trees\\joshua_leaf.dds");
        assert_eq!(tree.full_name, "Joshua Tree");
        assert_eq!(tree.bound_radius, 1.5);
        assert_eq!(
            tree.bounds,
            Some(ObjectBounds {
                min: [-128, -128, 0],
                max: [128, 128, 512],
            })
        );
        assert_eq!(tree.seeds, vec![0, 2, 5, 7]);
        assert_eq!(
            tree.tree_data,
            Some(TreeData {
                leaf_curvature: 2.5,
                min_leaf_angle: 5.0,
                max_leaf_angle: 85.0,
                branch_dimming: 0.5,
                leaf_dimming: 0.7,
                shadow_radius: 263,
                rock_speed: 1.0,
                rustle_speed: 1.2,
            })
        );
        assert_eq!(tree.billboard_size, Some((64.0, 128.0)));
        assert_eq!(tree.harvest_form, Some(0x000A1234));
        assert!(tree.has_speedtree_binary());
    }

    /// Oblivion TREE: CNAM has the same layout as FO3/FNV, BNAM
    /// is present (100% of vanilla Oblivion `.spt`-bearing records), no
    /// PFIG on non-harvestable trees, no OBND (Oblivion TREE often omits
    /// it), MODB present, MODL still points at a `.spt`.
    #[test]
    fn parse_oblivion_real_shape_no_obnd_no_pfig() {
        let subs = vec![
            sub(b"EDID", b"TreePine01\0"),
            sub(b"MODL", b"trees\\pine01.spt\0"),
            sub(b"MODB", 1.2f32.to_le_bytes()),
            sub(b"ICON", b"trees\\pine_leaf.tga\0"),
            sub(b"CNAM", tree_data_bytes(-842_150_464)),
            sub(b"BNAM", cnam_bytes(&[96.0, 192.0])),
        ];
        let tree = parse_tree(0x00000042, &subs, &None);
        assert_eq!(tree.editor_id, "TreePine01");
        assert!(tree.has_speedtree_binary());
        assert_eq!(
            tree.tree_data.map(|d| d.shadow_radius as u32),
            Some(0xCDCD_CDC0),
            "the filler some vanilla records hold is kept as authored"
        );
        assert_eq!(
            tree.billboard_size,
            Some((96.0, 192.0)),
            "Oblivion TREE records ship BNAM too"
        );
        assert!(tree.harvest_form.is_none());
        assert!(tree.bounds.is_none(), "Oblivion TREE often omits OBND");
    }

    /// Skyrim+ TREE points MODL at a regular `.nif` (BSTreeNode-rooted)
    /// rather than a `.spt`. `has_speedtree_binary` must report false so
    /// the cell loader stays on the NIF path. Its `SNAM` is a harvest
    /// sound and its `CNAM` 12 wind floats (xEdit TES5): neither is a seed
    /// or a [`TreeData`].
    #[test]
    fn skyrim_nif_path_does_not_route_through_spt() {
        let subs = vec![
            sub(b"EDID", b"TreeAspen01\0"),
            sub(b"MODL", b"meshes\\landscape\\trees\\treeaspen01.nif\0"),
            sub(b"ICON", b"textures\\landscape\\trees\\treeaspen.dds\0"),
            sub(b"SNAM", 0x0003_C7E5u32.to_le_bytes()),
            sub(b"CNAM", cnam_bytes(&[1.0; 12])),
        ];
        let tree = parse_tree(0x000ABCDE, &subs, &None);
        assert!(!tree.has_speedtree_binary());
        assert_eq!(tree.editor_id, "TreeAspen01");
        assert!(tree.seeds.is_empty(), "a sound form ID is not a seed");
        assert_eq!(tree.tree_data, None);
        assert!(tree.billboard_size.is_none());
    }

    /// Defensive parsing: a stub TREE record with only EDID still
    /// produces a `TreeRecord` rather than panicking. Every field
    /// defaults; downstream code can branch on `model_path.is_empty()`
    /// to skip placement.
    #[test]
    fn parse_minimal_record_yields_defaults() {
        let subs = vec![sub(b"EDID", b"TreeStub\0")];
        let tree = parse_tree(0x00000001, &subs, &None);
        assert_eq!(tree.editor_id, "TreeStub");
        assert!(tree.model_path.is_empty());
        assert!(tree.leaf_texture.is_empty());
        assert_eq!(tree.bound_radius, 0.0);
        assert!(tree.bounds.is_none());
        assert!(tree.seeds.is_empty());
        assert!(tree.tree_data.is_none());
        assert!(tree.billboard_size.is_none());
        assert!(tree.harvest_form.is_none());
        assert!(!tree.has_speedtree_binary());
    }

    /// Mod-authored TREE with a corrupt SNAM (5 bytes — one full u32 +
    /// a stray byte). The trailing byte must drop silently rather than
    /// taking the whole parser down.
    #[test]
    fn corrupt_snam_truncated_chunk_drops_silently() {
        let mut snam = snam_bytes(&[0xCAFEBABE]);
        snam.push(0x42); // stray trailing byte
        let subs = vec![
            sub(b"EDID", b"TreeBroken\0"),
            sub(b"MODL", b"trees\\broken.spt\0"),
            sub(b"SNAM", &snam),
        ];
        let tree = parse_tree(0xDEADBEEF, &subs, &None);
        assert_eq!(
            tree.seeds,
            vec![0xCAFEBABE],
            "trailing partial u32 dropped, full leading u32 preserved"
        );
    }

    /// A `CNAM` that is not 32 bytes is another layout: no partial decode.
    #[test]
    fn cnam_of_another_length_is_not_decoded() {
        let whole = tree_data_bytes(64);
        assert!(TreeData::decode(&whole).is_some());
        assert_eq!(TreeData::decode(&whole[..28]), None);
        let mut longer = whole;
        longer.extend_from_slice(&[0; 4]);
        assert_eq!(TreeData::decode(&longer), None);
    }

    /// `has_speedtree_binary` is case-insensitive — Bethesda content
    /// ships paths in mixed casing. Pre-fix a `.SPT` path would have
    /// missed the SpeedTree route.
    #[test]
    fn has_speedtree_binary_is_case_insensitive() {
        let mut subs = vec![sub(b"MODL", b"trees\\foo.SPT\0")];
        let tree = parse_tree(0, &subs, &None);
        assert!(tree.has_speedtree_binary());

        // Sanity: a non-spt extension stays on the NIF route regardless
        // of case.
        subs[0] = sub(b"MODL", b"trees\\foo.NIF\0");
        let nif = parse_tree(0, &subs, &None);
        assert!(!nif.has_speedtree_binary());
    }
}
