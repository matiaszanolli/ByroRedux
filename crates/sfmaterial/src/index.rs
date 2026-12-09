//! #3398 Phase 2 — the compact per-material index over a Component
//! Database, built in one streaming pass without materialising the ~9 GB
//! generic value tree a full `parse` produces (#4274).
//!
//! Everything here is a measured contract from the 2026-09-30 probe run
//! against the vanilla base CDB (`Starfield - Materials.ba2`, 105 MB,
//! 1,438,780 instances), recorded in
//! `docs/audits/SF_CDB_PHASE2_SPIKE_2026-08-29.md` and its addendum:
//!
//! - **Key.** A material path maps to `BSResource::ID` by reflected
//!   CRC-32 (poly `0xEDB88320`, init 0, no final XOR) over the
//!   lowercased backslash path, hashed as two strings — stem, then
//!   directory. The `PersistentID` field labels are rotated: `Dir` holds
//!   the stem CRC and `Ext` the directory CRC (read by name — the decoded
//!   `fields` map iterates alphabetically, not in on-disk order).
//! - **Join.** The `BSComponentDB2::DBFileIndex.Objects` table carries
//!   `PersistentID → DBID`; the two index instances (CompiledDB,
//!   DBFileIndex) precede the component stream, and
//!   `Components[j] ↔ stream instance j + 2` aligned for **1,438,778 of
//!   1,438,778** instances.
//! - **Graph.** A material object's components reference children by
//!   DBID (`.ID.Value`): `LayerID` → layer object → `MaterialID` →
//!   layer-material object → `TextureSetID` → texture-set object, whose
//!   `MRTextureFile` components carry the texture paths with the
//!   per-object component `Index` selecting the slot.
//!
//! What survives the walk (the rest is skipped without decoding):
//! texture slots, ID-shaped child references, `MaterialParamFloat` /
//! `ParamBool` values, alpha / effect / translucency settings, and the
//! two `DBFileIndex` tables needed for the join. Roughly 100–200 MB for
//! the vanilla base CDB, versus 9.19 GB for `parse`.

use crate::error::{Error, Result};
use crate::reader::{
    consume_top_level_value, open_object, parse_schema, peek_top_level_class_name,
    state_has_more_chunks, skip_top_level_value, State,
};
use crate::value::Value;
use crate::ChunkType;

/// `MRTextureFile` slot numbers, derived from the full-corpus filename
/// suffix census (2026-09-30; e.g. slot 0 carries 41,106 `*_color.*`
/// paths, slot 1 carries 46,310 `*_normal.*`). Slot 8 (transmissive) has no
/// canonical `MaterialTextureSet` role yet — see the parked table in
/// `docs/engine/nifal.md` and the #4429 XOR guard.
pub const SLOT_COLOR: u8 = 0;
pub const SLOT_NORMAL: u8 = 1;
pub const SLOT_OPACITY: u8 = 2;
pub const SLOT_ROUGHNESS: u8 = 3;
pub const SLOT_METALNESS: u8 = 4;
pub const SLOT_AMBIENT_OCCLUSION: u8 = 5;
pub const SLOT_HEIGHT: u8 = 6;
pub const SLOT_EMISSIVE: u8 = 7;
pub const SLOT_TRANSMISSIVE: u8 = 8;

/// The kind of an ID-carrying component — how child objects attach.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RefKind {
    Layer,
    Material,
    TextureSet,
    Other,
}

impl RefKind {
    fn from_class_name(name: &str) -> Self {
        match name {
            "BSMaterial::LayerID" => RefKind::Layer,
            "BSMaterial::MaterialID" => RefKind::Material,
            "BSMaterial::TextureSetID" => RefKind::TextureSet,
            _ => RefKind::Other,
        }
    }
}

/// Per-object `EmissiveSettingsComponent` capture:
/// (Enabled, Settings.EmissiveTint rgb, Settings.LuminousEmittance).
type EmissiveCaptureMap = std::collections::HashMap<u32, (Option<bool>, Option<[f32; 3]>, Option<f32>)>;

/// One resolved material, the lookup result. Field names follow the
/// spike's class tables; `None`/absent means the walk found no such
/// component on any visited object.
#[derive(Debug, Clone, Default)]
pub struct CdbMaterial {
    /// Slot (`SLOT_*`) → texture path, first layer wins per slot.
    pub textures: Vec<(u8, String)>,
    /// SMM-SRC-010: for each of [`ONE_LAYER_SLOTS`], the texture and the
    /// replacement of the one layer that slot comes from
    /// ([`one_layer_slots`]). Consumers of those slots read this, never
    /// [`Self::textures`] or [`Self::flat_color_slots`], which fill the two
    /// halves of a slot independently.
    pub one_layer: CdbSlotSet,
    /// `MaterialParamFloat` values by per-object component Index. The
    /// index→semantics mapping (which is roughness, which metalness) is
    /// NOT yet verified, so these are carried but deliberately
    /// untranslated.
    pub param_floats: Vec<(u8, f32)>,
    /// `AlphaSettingsComponent.AlphaTestThreshold`.
    pub alpha_test_threshold: Option<f32>,
    /// `AlphaSettingsComponent.HasOpacity`.
    pub has_opacity: Option<bool>,
    /// `EffectSettingsComponent.IsGlass`.
    pub is_glass: Option<bool>,
    /// `TranslucencySettingsComponent.Settings.UseSSS` (#5673 — the
    /// component, not the nested struct's class).
    pub use_sss: Option<bool>,
    /// `TranslucencySettingsComponent.Settings.TransmissiveScale`.
    pub transmissive_scale: Option<f32>,
    /// `EffectSettingsComponent.BlendingMode` — the authored blend-state
    /// enum string ("AlphaBlend", "None", …). #5277 — the alpha side's
    /// `AlphaSettingsComponent.Blender` → `AlphaBlenderSettings` edge has
    /// ZERO top-level instances in the base CDB (schema probe 2026-10-09
    /// over the shipped `materialsbeta.cdb`), so this Effect-side string
    /// is the only live CDB blend signal.
    pub blending_mode: Option<String>,
    /// `EmissiveSettingsComponent.Enabled` (#5283).
    pub emissive_enabled: Option<bool>,
    /// `EmissiveSettingsComponent.Settings.EmissiveTint` (linear RGB).
    pub emissive_tint: Option<[f32; 3]>,
    /// `EmissiveSettingsComponent.Settings.LuminousEmittance`.
    pub luminous_emittance: Option<f32>,
    /// Enabled `TextureReplacement` colours per texture slot
    /// (`Components.Index`, the same slot space `MRTextureFile` uses) —
    /// Starfield's flat-color materials author a solid colour INSTEAD of
    /// the texture in the slot they replace (measured: 36,866 corpus
    /// instances, `Color` + `Enabled` shapes only, never a path;
    /// 2026-09-30 census). #5190 — keyed per slot: pre-fix the first
    /// walked replacement won for the whole set whatever slot it sat on,
    /// so a normal/roughness/AO replacement fabricated an albedo tint.
    /// Disabled (`Enabled == false`) replacements are skipped at capture;
    /// `Enabled` absent is treated as enabled (4,481 corpus instances).
    pub flat_color_slots: Vec<(u8, [f32; 4])>,
    /// `AlphaSettingsComponent.OpacitySourceLayer` as authored, inherited
    /// down the root's `Parent` chain.
    pub opacity_source_layer: Option<String>,
    /// SMM-OPA-005: what the layer [`Self::opacity_source_layer`] names
    /// (layer 0 when unauthored) supplies, apart from every other layer.
    /// `None` when the material has no such layer, or the name is not
    /// `MATERIAL_LAYER_<n>`.
    pub opacity_layer: Option<CdbSlotSet>,
}

/// What one layer's texture sets author, slot by slot: each set's own
/// entries plus what its `Parent` chain adds, the rule `lookup` reads them by.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct CdbSlotSet {
    /// Slot (`SLOT_*`) → texture path.
    pub textures: Vec<(u8, String)>,
    /// Slot → enabled `TextureReplacement` colour.
    pub flat_color_slots: Vec<(u8, [f32; 4])>,
}

impl CdbSlotSet {
    /// The slot's texture path. An authored empty path is no texture (the
    /// `fo76utils` viewer falls back to the replacement for one,
    /// `glproperty.cpp` `getSFTexture`); it is still kept in
    /// [`Self::textures`], where it stops a `Parent`'s path being inherited.
    pub fn texture(&self, slot: u8) -> Option<&str> {
        let found = self.textures.iter().find(|(s, _)| *s == slot);
        found.map(|(_, path)| path.as_str()).filter(|path| !path.is_empty())
    }

    pub fn replacement(&self, slot: u8) -> Option<[f32; 4]> {
        let found = self.flat_color_slots.iter().find(|(s, _)| *s == slot);
        found.map(|(_, color)| *color)
    }

    pub fn supplies(&self, slot: u8) -> bool {
        self.texture(slot).is_some() || self.replacement(slot).is_some()
    }
}

/// One material's texture data kept apart by layer, for the Starfield
/// material census (SMM-OBS-004, #7420). [`MaterialIndex::lookup`] applies the
/// same one-layer rules to the same sets for the slots that follow them.
#[derive(Debug, Clone, Default)]
pub struct CdbLayeredMaterial {
    /// Texture sets the root object names directly.
    pub root_sets: CdbSlotSet,
    /// (`LayerID` component index, that layer's sets), in authored order.
    pub layers: Vec<(u8, CdbSlotSet)>,
    /// `AlphaSettingsComponent.OpacitySourceLayer` as authored on the root's
    /// `Parent` chain, nearest wins. `None` when no object there authors it.
    pub opacity_source_layer: Option<String>,
    /// `ShaderRouteComponent.Route`, same inheritance.
    pub shader_route: Option<String>,
    /// Whether the root's chain carries an `EffectSettingsComponent`.
    pub has_effect_settings: bool,
}

impl CdbLayeredMaterial {
    /// The root-named set (when it has anything) followed by the numbered
    /// layers. The label is `None` for the root-named set.
    pub fn sets_in_order(&self) -> impl Iterator<Item = (Option<u8>, &CdbSlotSet)> {
        let root = (self.root_sets != CdbSlotSet::default()).then_some((None, &self.root_sets));
        root.into_iter()
            .chain(self.layers.iter().map(|(n, set)| (Some(*n), set)))
    }

    /// SMM-SRC-010: the one layer a roughness, metalness or occlusion slot
    /// comes from — the first in [`Self::sets_in_order`] that has a texture
    /// or an enabled replacement for it.
    pub fn first_supplying(&self, slot: u8) -> Option<(Option<u8>, &CdbSlotSet)> {
        self.sets_in_order().find(|(_, set)| set.supplies(slot))
    }

    /// The numbered layer with `LayerID` component index `n`.
    pub fn layer(&self, n: u8) -> Option<&CdbSlotSet> {
        self.layers.iter().find(|(i, _)| *i == n).map(|(_, set)| set)
    }
}

/// The slots whose texture and replacement must come from one layer
/// (SMM-SRC-010): roughness, metalness and occlusion (#7423).
pub const ONE_LAYER_SLOTS: [u8; 3] = [SLOT_ROUGHNESS, SLOT_METALNESS, SLOT_AMBIENT_OCCLUSION];

/// SMM-SRC-010 over `sets_in_order` (the root-named set, then the numbered
/// layers): each of [`ONE_LAYER_SLOTS`] takes the texture and the replacement
/// of the first set that has either, and nothing from a later one. Shared by
/// the compiled and loose producers (SMM-SRC-002).
pub fn one_layer_slots<'a>(
    sets_in_order: impl Iterator<Item = &'a CdbSlotSet> + Clone,
) -> CdbSlotSet {
    let mut out = CdbSlotSet::default();
    for slot in ONE_LAYER_SLOTS {
        let Some(set) = sets_in_order.clone().find(|set| set.supplies(slot)) else {
            continue;
        };
        if let Some(path) = set.texture(slot) {
            out.textures.push((slot, path.to_owned()));
        }
        if let Some(color) = set.replacement(slot) {
            out.flat_color_slots.push((slot, color));
        }
    }
    out
}

/// `MATERIAL_LAYER_<n>` → `n`, the string form `OpacitySourceLayer` takes
/// (`libfo76utils` `matcomps.cpp` `readLayerNumber`, PRD SMM-OPA-005).
pub fn material_layer_number(name: &str) -> Option<u8> {
    name.strip_prefix("MATERIAL_LAYER_")?.parse().ok()
}

/// The layer opacity comes from (SMM-OPA-005): the named one among `layers`,
/// or layer 0 when `source_layer` is unauthored (`material.cpp` starts it
/// there). Shared by the compiled and loose producers (SMM-SRC-002).
pub fn opacity_layer_of(
    source_layer: Option<&str>,
    layers: Vec<(u8, CdbSlotSet)>,
) -> Option<CdbSlotSet> {
    let number = match source_layer {
        None => 0,
        Some(name) => material_layer_number(name)?,
    };
    layers.into_iter().find(|(n, _)| *n == number).map(|(_, set)| set)
}

/// #5190 — one texture-set object's enabled `TextureReplacement`
/// entries, keyed by the texture slot each replaces (first capture per
/// slot wins).
type TextureReplacements = Vec<(u8, [f32; 4], Option<bool>)>;

/// Compact per-CDB material index. Build once per CDB payload, share
/// across provider rebuilds, look up by material path.
#[derive(Debug, Default)]
pub struct MaterialIndex {
    /// `(stem_crc, dir_crc)` → object DBID, from
    /// `DBFileIndex.Objects.PersistentID`.
    objects_by_key: std::collections::HashMap<(u32, u32), u32>,
    /// `Components[j]` → (ObjectID, Index) — the alignment table that
    /// attributes stream instance `j + 2` to its owning object.
    rows: Vec<Row>,
    /// #5502 — object DBID → its `ObjectInfo.Parent` DBID, non-zero parents
    /// only. The CDB stores a derived object as a diff: a component field it
    /// does not author comes from its parent chain (the loose-material form
    /// of the same data states the rule, `loose_mat.rs`: "a property it
    /// does not author is inherited"). Measured on the base CDB: 500,397 of
    /// 500,403 objects have a parent, including every NIF-referenced root.
    parents: std::collections::HashMap<u32, u32>,
    /// Object → ID-shaped child references.
    child_refs: std::collections::HashMap<u32, Vec<(RefKind, u32, u8)>>,
    /// Object → `MRTextureFile`/`TextureFile` slots (slot, path).
    textures: std::collections::HashMap<u32, Vec<(u8, String)>>,
    /// Object → per-slot `TextureReplacement` (slot, rgba, enabled) —
    /// #5190, first entry per slot wins at lookup.
    flat_colors: std::collections::HashMap<u32, TextureReplacements>,
    /// Object → `MaterialParamFloat` (Index, Value).
    param_floats: std::collections::HashMap<u32, Vec<(u8, f32)>>,
    alpha: std::collections::HashMap<u32, (Option<f32>, Option<bool>)>,
    /// Per object, `AlphaSettingsComponent.OpacitySourceLayer` (#7420).
    opacity_source_layers: std::collections::HashMap<u32, String>,
    /// Per object, `ShaderRouteComponent.Route` (#7420).
    shader_routes: std::collections::HashMap<u32, String>,
    effect: std::collections::HashMap<u32, Option<bool>>,
    /// #5277 — per object, `EffectSettingsComponent.BlendingMode`.
    effect_blend: std::collections::HashMap<u32, Option<String>>,
    /// #5283 — per object, the `EmissiveSettingsComponent` capture:
    /// (Enabled, Settings.EmissiveTint rgb, Settings.LuminousEmittance).
    emissive: EmissiveCaptureMap,
    translucency: std::collections::HashMap<u32, (Option<bool>, Option<f32>)>,
    /// #7174 — `Objects` rows whose `PersistentID` key an earlier row already took (the later
    /// row wins). Zero on the base CDB (500,403 rows, 500,403 keys, measured 2026-11-21).
    key_collisions: usize,
}

/// What [`MaterialIndex::parent_graph_defects`] found in the `Parent` graph.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
struct ParentGraphDefects {
    /// Distinct cycles.
    cycles: usize,
    /// Objects on a cycle, or whose chain runs into one.
    cyclic: usize,
    /// Objects with more distinct ancestors than `MAX_PARENT_DEPTH`.
    over_deep: usize,
}

#[derive(Debug, Clone, Copy)]
struct Row {
    object: u32,
    index: u8,
}

/// Longest `Parent` chain [`MaterialIndex::collect_settings`] follows. A
/// bound, not a measured depth: it only has to stop a corrupt cyclic
/// `Parent` graph, and real chains are far shorter.
/// The loose `.mat` decoder walks its in-file `Parent` chains under the same bound (#7846).
pub const MAX_PARENT_DEPTH: usize = 64;

/// Reflected CRC-32, poly `0xEDB88320`, init 0, xorout 0 — the variant
/// the 2026-08-29 key probe identified (98.3% of real NIF-named paths
/// resolve; the reversed column assignment matched 0).
fn bethesda_crc32(data: &[u8]) -> u32 {
    let mut crc: u32 = 0;
    for &b in data {
        crc ^= b as u32;
        for _ in 0..8 {
            crc = if crc & 1 != 0 {
                (crc >> 1) ^ 0xEDB8_8320
            } else {
                crc >> 1
            };
        }
    }
    crc
}

/// Normalise a material path to the CDB key: lowercased, backslash
/// separators, no `data\` prefix, split into (directory, stem-without-
/// extension). Returns `(stem_crc, dir_crc)`: the `PersistentID`
/// `Dir` (stem) and `Ext` (directory) columns — the labels are rotated.
pub fn material_key(path: &str) -> (u32, u32) {
    let t = path.trim_end_matches(|c: char| c == '\0' || c.is_ascii_whitespace());
    let mut t = t.replace('/', "\\").to_ascii_lowercase();
    if let Some(stripped) = t.strip_prefix("data\\") {
        t = stripped.to_string();
    }
    let (dir, file) = match t.rsplit_once('\\') {
        Some((d, f)) => (d.to_string(), f.to_string()),
        None => (String::new(), t.clone()),
    };
    let stem = match file.rsplit_once('.') {
        Some((s, _)) => s.to_string(),
        None => file,
    };
    (bethesda_crc32(stem.as_bytes()), bethesda_crc32(dir.as_bytes()))
}

impl MaterialIndex {
    /// Host bytes the index holds, by capacity: each map's entries at their
    /// size, plus the vectors and strings they own. An estimate: hash-map
    /// control bytes are not counted. The Memory Residency PRD's §3.1 row 13,
    /// for the engine's `mem:` line (MRS-TEL-001).
    pub fn heap_bytes(&self) -> usize {
        use std::collections::HashMap;
        use std::mem::size_of;
        fn map<K, V>(m: &HashMap<K, V>) -> usize {
            m.capacity() * size_of::<(K, V)>()
        }
        fn vec<T>(v: &Vec<T>) -> usize {
            v.capacity() * size_of::<T>()
        }
        map(&self.objects_by_key)
            + vec(&self.rows)
            + map(&self.parents)
            + map(&self.child_refs)
            + self.child_refs.values().map(vec).sum::<usize>()
            + map(&self.textures)
            + self
                .textures
                .values()
                .map(|t| vec(t) + t.iter().map(|(_, path)| path.capacity()).sum::<usize>())
                .sum::<usize>()
            + map(&self.flat_colors)
            + self.flat_colors.values().map(vec).sum::<usize>()
            + map(&self.param_floats)
            + self.param_floats.values().map(vec).sum::<usize>()
            + map(&self.alpha)
            + map(&self.opacity_source_layers)
            + self.opacity_source_layers.values().map(String::capacity).sum::<usize>()
            + map(&self.shader_routes)
            + self.shader_routes.values().map(String::capacity).sum::<usize>()
            + map(&self.effect)
            + map(&self.effect_blend)
            + self.effect_blend.values().flatten().map(String::capacity).sum::<usize>()
            + map(&self.emissive)
            + map(&self.translucency)
    }
}

impl MaterialIndex {
    /// Build the index from one CDB payload in a single streaming pass.
    /// The `DBFileIndex` instance's big collection chunks are consumed
    /// element-by-element (never as whole `Value::List`s); every other
    /// uninteresting instance is skipped without decoding.
    pub fn build(bytes: &[u8]) -> Result<Self> {
        let mut state = parse_schema(bytes, crate::ParseLimits::unlimited())?;
        let mut idx = MaterialIndex::default();
        let mut pos: usize = 0;
        // Stream position of the first instance attributed by the
        // Components table: everything before `DBFileIndex` (the
        // `CompiledDB` key map on real files) is skipped whole, and
        // `Components[j]` describes stream instance `base + j`.
        let mut base: Option<usize> = None;
        while state_has_more_chunks(&state) {
            // #7161 — an instance whose class cannot even be read (a type ref outside the class
            // table, a cut first word) is named by position too.
            let class_name = peek_top_level_class_name(&state).map_err(|source| Error::AtInstance {
                index: pos,
                class: "<unreadable>".to_owned(),
                source: Box::new(source),
            })?;
            // #7132 — an ordinary instance's error names where it is.
            let at = |source: Error| Error::AtInstance {
                index: pos,
                class: class_name.clone().unwrap_or_else(|| "unnamed".to_owned()),
                source: Box::new(source),
            };
            if class_name.as_deref() == Some("BSComponentDB2::DBFileIndex") {
                // #7175 — the index's own errors name where it is too (a cut Objects row used to
                // surface as a bare EOF), except the two whose message already says what is
                // wrong with the index as a whole.
                let at_index = |source: Error| match source {
                    Error::NoKeyedObjects { .. } | Error::UnsupportedDbFileIndexChunk { .. } => source,
                    source => at(source),
                };
                if base.is_some() {
                    // #5320 — a second index poisons the row/instance
                    // join; name the cause instead of the old
                    // contextless WrongChunkType { Objt, Objt }.
                    return Err(at_index(Error::DuplicateDbFileIndex));
                }
                stream_db_file_index(&mut state, &mut idx).map_err(at_index)?;
                base = Some(pos + 1);
            } else if let (Some(name), Some(base)) = (&class_name, base) {
                if pos >= base {
                    let value = consume_top_level_value(&mut state).map_err(at)?;
                    idx.capture_instance(pos - base, name, &value);
                } else {
                    skip_top_level_value(&mut state).map_err(at)?;
                }
            } else {
                // `CompiledDB` (48,749-entry key map on the base CDB) and
                // any pre-index noise: skipped without materialising.
                skip_top_level_value(&mut state).map_err(at)?;
            }
            pos += 1;
        }
        // #5320 (PAR-D2-2026-10-05-02) — a degraded build must not look
        // like a successful one. No index means `base` stayed `None` and
        // every instance was skipped: the old return was `Ok` with an
        // empty index, surfaced only as an info-level "0 keyed objects".
        let Some(base) = base else {
            return Err(Error::MissingDbFileIndex);
        };
        // The `Components[j]` ↔ instance `base + j` alignment is the
        // load-bearing join (measured 1,438,778 / 1,438,778 on the base
        // CDB); a mismatch means `capture_instance` silently dropped
        // rows or left rows uncaptured, attributing every texture to the
        // wrong object. Count the post-index stream instances and refuse
        // the misaligned join.
        let instances = pos - base;
        if idx.rows.len() != instances {
            return Err(Error::RowInstanceMismatch {
                rows: idx.rows.len(),
                instances,
            });
        }
        // #7174 — no rows and no instances agree (0 == 0), but such an index describes no
        // component of any object: every lookup would resolve to nothing, with no error.
        if idx.rows.is_empty() {
            return Err(Error::NoComponentRows);
        }
        let defects = idx.parent_graph_defects();
        if defects.cycles > 0 || defects.over_deep > 0 {
            log::warn!(
                "sfmaterial: Parent graph degraded — {} cycle(s), {} object(s) inheriting \
                 through one (no inheritance lost), {} object(s) with a chain past \
                 MAX_PARENT_DEPTH = {MAX_PARENT_DEPTH} (inheritance truncated at the cap)",
                defects.cycles,
                defects.cyclic,
                defects.over_deep
            );
        }
        Ok(idx)
    }

    /// #5900 — the corrupt-`Parent` census, taken once per build: lookups
    /// re-walk the chains per mesh merge and per layer, so warning from the
    /// walk flooded the log on every merge under a bad ancestor. Each object
    /// has at most one parent, so one memoised pass over `parents` (O(n))
    /// gives every object's distinct-ancestor count and whether its chain
    /// ends in a cycle.
    fn parent_graph_defects(&self) -> ParentGraphDefects {
        #[derive(Clone, Copy)]
        enum Seen {
            /// On the walk in progress, at this path index.
            OnPath(usize),
            /// Distinct ancestors, and whether the chain ends in a cycle.
            Done(usize, bool),
        }
        let mut seen: std::collections::HashMap<u32, Seen> =
            std::collections::HashMap::with_capacity(self.parents.len());
        let mut defects = ParentGraphDefects::default();
        let mut path: Vec<u32> = Vec::new();
        for &start in self.parents.keys() {
            if seen.contains_key(&start) {
                continue;
            }
            path.clear();
            let mut current = start;
            // What the last node on `path` inherits from: its parent's
            // state, once the walk reaches a node it has already resolved.
            let mut above = loop {
                match seen.get(&current) {
                    Some(&Seen::Done(ancestors, cyclic)) => break Some((ancestors, cyclic)),
                    Some(&Seen::OnPath(at)) => {
                        // `path[at..]` is a cycle: each member's ancestors
                        // are the cycle's other members.
                        defects.cycles += 1;
                        let len = path.len() - at;
                        for &member in &path[at..] {
                            seen.insert(member, Seen::Done(len - 1, true));
                        }
                        path.truncate(at);
                        break Some((len - 1, true));
                    }
                    None => {}
                }
                seen.insert(current, Seen::OnPath(path.len()));
                path.push(current);
                match self.parents.get(&current) {
                    Some(&parent) => current = parent,
                    None => break None,
                }
            };
            // Resolve the rest of the path child-ward from its top. Only the
            // top can lack a parent (a root, or a parent absent from the
            // table): it has no ancestors. Every node below is a tail whose
            // ancestors are its parent plus the parent's.
            while let Some(node) = path.pop() {
                let (ancestors, cyclic) = above.map_or((0, false), |(a, c)| (a + 1, c));
                seen.insert(node, Seen::Done(ancestors, cyclic));
                above = Some((ancestors, cyclic));
            }
        }
        for state in seen.values() {
            if let Seen::Done(ancestors, cyclic) = *state {
                defects.cyclic += cyclic as usize;
                defects.over_deep += (ancestors > MAX_PARENT_DEPTH) as usize;
            }
        }
        defects
    }

    /// Number of keyed objects (vanilla base CDB: 500,403 — the whole
    /// `DBFileIndex.Objects` table, not just material roots; layers and
    /// texture sets are keyed too).
    pub fn material_count(&self) -> usize {
        self.objects_by_key.len()
    }

    /// `Objects` rows whose key an earlier row already took, warned at build (#7174).
    pub fn key_collisions(&self) -> usize {
        self.key_collisions
    }

    /// Resolve one material path against this index, following the
    /// measured graph shape: material -> `LayerID` children (authored
    /// order) -> each layer's `MaterialID` -> layer material -> its
    /// `TextureSetID` -> the texture set's `MRTextureFile` slots. The
    /// first layer wins a slot. Blender / UV-stream / LOD refs are
    /// blend-graph controls, not texture sources, and are not walked
    /// (their mask textures are an unmodeled feature - deliberate).
    pub fn lookup(&self, path: &str) -> Option<CdbMaterial> {
        let key = material_key(path);
        let root = *self.objects_by_key.get(&key)?;
        let mut out = CdbMaterial::default();
        self.collect_settings(root, &mut out);

        // A single-layer material may instead name its texture set directly
        // off the root; that set is treated as layer order 0.
        for tex_set in self.texture_sets_of(root) {
            self.collect_slots(tex_set, &mut out);
        }

        for (_, mat_obj) in self.layer_materials(root) {
            self.collect_settings(mat_obj, &mut out);
            for tex_set in self.texture_sets_of(mat_obj) {
                self.collect_slots(tex_set, &mut out);
            }
        }
        out.opacity_source_layer = self.opacity_source_layer_of(root);
        let root_sets = self.slot_set(self.texture_sets_of(root));
        let layers = self.layer_slot_sets(root);
        out.one_layer = one_layer_slots(
            std::iter::once(&root_sets).chain(layers.iter().map(|(_, set)| set)),
        );
        out.opacity_layer = opacity_layer_of(out.opacity_source_layer.as_deref(), layers);
        Some(out)
    }

    /// `path`'s texture data layer by layer, walking the same graph as
    /// [`Self::lookup`] without merging across layers.
    pub fn layered(&self, path: &str) -> Option<CdbLayeredMaterial> {
        let root = *self.objects_by_key.get(&material_key(path))?;
        Some(CdbLayeredMaterial {
            root_sets: self.slot_set(self.texture_sets_of(root)),
            layers: self.layer_slot_sets(root),
            opacity_source_layer: self.opacity_source_layer_of(root),
            shader_route: self
                .ancestry(root)
                .find_map(|node| self.shader_routes.get(&node).cloned()),
            has_effect_settings: self.ancestry(root).any(|node| self.effect.contains_key(&node)),
        })
    }

    /// `OpacitySourceLayer` on `root`'s `Parent` chain, nearest first.
    fn opacity_source_layer_of(&self, root: u32) -> Option<String> {
        self.ancestry(root)
            .find_map(|node| self.opacity_source_layers.get(&node).cloned())
    }

    /// What `tex_sets` supply together, by [`Self::lookup`]'s slot rules.
    fn slot_set(&self, tex_sets: impl Iterator<Item = u32>) -> CdbSlotSet {
        let mut slots = CdbMaterial::default();
        for tex_set in tex_sets {
            self.collect_slots(tex_set, &mut slots);
        }
        CdbSlotSet {
            textures: slots.textures,
            flat_color_slots: slots.flat_color_slots,
        }
    }

    /// Each layer `root` reaches with what its own texture sets supply, as
    /// (`LayerID` component index, slots), in authored order.
    fn layer_slot_sets(&self, root: u32) -> Vec<(u8, CdbSlotSet)> {
        let mut by_layer: Vec<(u8, Vec<u32>)> = Vec::new();
        for (number, mat_obj) in self.layer_materials(root) {
            if by_layer.last().is_none_or(|(n, _)| *n != number) {
                by_layer.push((number, Vec::new()));
            }
            if let Some((_, sets)) = by_layer.last_mut() {
                sets.extend(self.texture_sets_of(mat_obj));
            }
        }
        by_layer
            .into_iter()
            .map(|(number, sets)| (number, self.slot_set(sets.into_iter())))
            .collect()
    }

    /// The texture-set objects `obj` names directly, in authored order.
    fn texture_sets_of(&self, obj: u32) -> impl Iterator<Item = u32> + '_ {
        self.child_refs
            .get(&obj)
            .into_iter()
            .flatten()
            .filter(|(kind, _, _)| *kind == RefKind::TextureSet)
            .map(|(_, child, _)| *child)
    }

    /// Each layer material `root` reaches, as (`LayerID` component index,
    /// material object), layers in authored order.
    fn layer_materials(&self, root: u32) -> Vec<(u8, u32)> {
        let mut layer_objects: Vec<(u8, u32)> = self
            .child_refs
            .get(&root)
            .map(|refs| {
                refs.iter()
                    .filter(|(k, _, _)| *k == RefKind::Layer)
                    .map(|(_, child, i)| (*i, *child))
                    .collect()
            })
            .unwrap_or_default();
        layer_objects.sort_unstable();

        let mut materials = Vec::new();
        for (number, layer) in layer_objects {
            if let Some(refs) = self.child_refs.get(&layer) {
                for (kind, child, _) in refs {
                    if *kind == RefKind::Material {
                        materials.push((number, *child));
                    }
                }
            }
        }
        materials
    }

    /// `obj` followed by its `Parent` chain, nearest ancestor first (#5502).
    /// Bounded at `MAX_PARENT_DEPTH` ancestors and cycle-safe: a revisit ends
    /// the walk once every node on the cycle has been yielded. Corrupt-graph
    /// degradations are reported once per build by
    /// [`Self::parent_graph_defects`], not per walk (#5900).
    fn ancestry(&self, obj: u32) -> impl Iterator<Item = u32> + '_ {
        let mut visited = std::collections::HashSet::from([obj]);
        let mut next = Some(obj);
        std::iter::from_fn(move || {
            let current = next?;
            next = self
                .parents
                .get(&current)
                .copied()
                .filter(|parent| visited.insert(*parent));
            Some(current)
        })
        .take(MAX_PARENT_DEPTH + 1)
    }

    /// First-wins slot merge from one texture-set object, inherited down its
    /// `Parent` chain (#5502): a derived texture set authors only the slots it
    /// changes, so each slot comes from the nearest set in the chain that
    /// supplies it. Measured on the base CDB before this walk, 2,051 of the
    /// 10,158 NIF-referenced materials resolved with no texture at all.
    fn collect_slots(&self, tex_set: u32, out: &mut CdbMaterial) {
        // Slots a nearer set explicitly switched off: an authored
        // `Enabled = false` is a value, so it also stops the slot's flat
        // colour from being inherited from further up this chain.
        let mut switched_off: Vec<u8> = Vec::new();
        for node in self.ancestry(tex_set) {
            if let Some(slots) = self.textures.get(&node) {
                for (slot, path) in slots {
                    if !out.textures.iter().any(|(s, _)| s == slot) {
                        out.textures.push((*slot, path.clone()));
                    }
                }
            }
            let Some(replacements) = self.flat_colors.get(&node) else { continue };
            let inherited_off = switched_off.len();
            for (slot, color, enabled) in replacements {
                if *enabled == Some(false) {
                    switched_off.push(*slot);
                    continue;
                }
                // `Enabled` absent (4,481 corpus instances) cannot gate —
                // treat as enabled; only an explicit false skips. First
                // texture set to supply a slot's replacement wins, mirroring
                // the texture-slot merge above.
                if switched_off[..inherited_off].contains(slot) {
                    continue;
                }
                if !out.flat_color_slots.iter().any(|(s, _)| s == slot) {
                    out.flat_color_slots.push((*slot, *color));
                }
            }
        }
    }

    /// Scalars and settings of one object as inherited down its `Parent`
    /// chain (#5502): the object's own authored values first, then each
    /// ancestor's, nearest wins per field (a field is only filled while the
    /// result still has it unset). The chain is bounded and cycle-safe: a
    /// revisit (the start included) ends the walk once every node on the
    /// cycle has contributed, and a chain past `MAX_PARENT_DEPTH` stops at
    /// the cap. Both are reported once per build by
    /// [`Self::parent_graph_defects`], not per walk (#5900).
    fn collect_settings(&self, obj: u32, out: &mut CdbMaterial) {
        for node in self.ancestry(obj) {
            self.collect_own_settings(node, out);
        }
    }

    /// Scalars and settings carried directly on one object (params,
    /// alpha, effect/glass, translucency) - first-wins.
    fn collect_own_settings(&self, obj: u32, out: &mut CdbMaterial) {
        if let Some(params) = self.param_floats.get(&obj) {
            for (i, v) in params {
                if !out.param_floats.iter().any(|(s, _)| s == i) {
                    out.param_floats.push((*i, *v));
                }
            }
        }
        if let Some((threshold, opacity)) = self.alpha.get(&obj) {
            if out.alpha_test_threshold.is_none() {
                out.alpha_test_threshold = *threshold;
            }
            if out.has_opacity.is_none() {
                out.has_opacity = *opacity;
            }
        }
        if let Some(glass) = self.effect.get(&obj)
            && out.is_glass.is_none() {
                out.is_glass = *glass;
            }
        if let Some(blend) = self.effect_blend.get(&obj)
            && out.blending_mode.is_none() {
                out.blending_mode = blend.clone();
            }
        if let Some(emissive) = self.emissive.get(&obj) {
            if out.emissive_enabled.is_none() {
                out.emissive_enabled = emissive.0;
            }
            if out.emissive_tint.is_none() {
                out.emissive_tint = emissive.1;
            }
            if out.luminous_emittance.is_none() {
                out.luminous_emittance = emissive.2;
            }
        }
        if let Some((sss, scale)) = self.translucency.get(&obj) {
            if out.use_sss.is_none() {
                out.use_sss = *sss;
            }
            if out.transmissive_scale.is_none() {
                out.transmissive_scale = *scale;
            }
        }
    }

    /// Attribute one decoded stream instance (`row_index` = position
    /// past the DBFileIndex) to its owning object via the alignment
    /// table, then file its payload.
    fn capture_instance(&mut self, row_index: usize, class_name: &str, value: &Value) {
        let Some(row) = self.rows.get(row_index) else {
            return;
        };
        let Value::Object(o) = value else {
            return;
        };
        match class_name {
            "BSMaterial::MRTextureFile" | "BSMaterial::TextureFile" => {
                let Some(Value::String(path)) = o.fields.get("FileName") else {
                    return;
                };
                self.textures
                    .entry(row.object)
                    .or_default()
                    .push((row.index, path.clone()));
            }
            "BSMaterial::TextureReplacement" => {
                let color = xmcolor4(o, "Color");
                let enabled = match o.fields.get("Enabled") {
                    Some(Value::Bool(v)) => Some(*v),
                    _ => None,
                };
                if let Some(color) = color {
                    // #5190 — `row.index` is the texture SLOT this
                    // replacement replaces; keep every slot's replacement
                    // (first-wins per slot) instead of the first one for
                    // the whole set.
                    let slots = self.flat_colors.entry(row.object).or_default();
                    if !slots.iter().any(|(s, _, _)| *s == row.index) {
                        slots.push((row.index, color, enabled));
                    }
                }
            }
            "BSMaterial::LayerID"
            | "BSMaterial::MaterialID"
            | "BSMaterial::TextureSetID"
            | "BSMaterial::BlenderID"
            | "BSMaterial::UVStreamID"
            | "BSMaterial::LODMaterialID" => {
                let Some(dbid) = id_field(o) else {
                    return;
                };
                if dbid == 0 {
                    return;
                }
                let kind = RefKind::from_class_name(class_name);
                self.child_refs
                    .entry(row.object)
                    .or_default()
                    .push((kind, dbid, row.index));
            }
            "BSMaterial::MaterialParamFloat" => {
                let Some(Value::Float(v)) = o.fields.get("Value") else {
                    return;
                };
                self.param_floats
                    .entry(row.object)
                    .or_default()
                    .push((row.index, *v));
            }
            // #5525 — the alpha, effect and emissive settings components are
            // read by `capture_settings`, shared with the loose `.mat`
            // decoder; this only files the result per object.
            "BSMaterial::AlphaSettingsComponent" => {
                if let Some(Value::String(layer)) = o.fields.get("OpacitySourceLayer") {
                    self.opacity_source_layers
                        .entry(row.object)
                        .or_insert_with(|| layer.clone());
                }
                let Some(c) = crate::capture_settings(class_name, o) else {
                    return;
                };
                self.alpha
                    .entry(row.object)
                    .and_modify(|e| {
                        if e.0.is_none() {
                            e.0 = c.alpha_test_threshold;
                        }
                        if e.1.is_none() {
                            e.1 = c.has_opacity;
                        }
                    })
                    .or_insert((c.alpha_test_threshold, c.has_opacity));
            }
            "BSMaterial::ShaderRouteComponent" => {
                if let Some(Value::String(route)) = o.fields.get("Route") {
                    self.shader_routes
                        .entry(row.object)
                        .or_insert_with(|| route.clone());
                }
            }
            "BSMaterial::EffectSettingsComponent" => {
                let Some(c) = crate::capture_settings(class_name, o) else {
                    return;
                };
                self.effect.entry(row.object).or_insert(c.is_glass);
                self.effect_blend
                    .entry(row.object)
                    .and_modify(|e| {
                        if e.is_none() {
                            *e = c.blending_mode.clone();
                        }
                    })
                    .or_insert(c.blending_mode);
            }
            // #5283 — Enabled + the nested EmittanceSettings (tint /
            // luminous emittance), the authored emissive for the CDB era.
            "BSMaterial::EmissiveSettingsComponent" => {
                let Some(c) = crate::capture_settings(class_name, o) else {
                    return;
                };
                self.emissive.entry(row.object).or_insert((
                    c.emissive_enabled,
                    c.emissive_tint,
                    c.luminous_emittance,
                ));
            }
            // #5673 — Enabled + the nested TranslucencySettings (UseSSS /
            // TransmissiveScale), the same inline-`Settings` shape the
            // emissive arm above reads (#5283). The pre-fix arm matched
            // the nested struct's own class name
            // (`BSMaterial::TranslucencySettings`), which never occurs as
            // a top-level component — all 19,768 vanilla instances arrive
            // as `…Component` — so the capture never fired and `use_sss`
            // / `transmissive_scale` were always `None`. `Enabled` is not
            // kept: the fields stay parked downstream (#5196).
            "BSMaterial::TranslucencySettingsComponent" => {
                let mut sss = None;
                let mut scale = None;
                if let Some(Value::Object(settings)) = o.fields.get("Settings") {
                    if let Some(Value::Bool(v)) = settings.fields.get("UseSSS") {
                        sss = Some(*v);
                    }
                    if let Some(Value::Float(v)) = settings.fields.get("TransmissiveScale") {
                        scale = Some(*v);
                    }
                }
                self.translucency
                    .entry(row.object)
                    .and_modify(|e| {
                        if e.0.is_none() {
                            e.0 = sss;
                        }
                        if e.1.is_none() {
                            e.1 = scale;
                        }
                    })
                    .or_insert((sss, scale));
            }
            _ => {}
        }
    }
}

/// An `XMFLOAT4` value reached through one named wrapper field —
/// `Value` for a `BSMaterial::Color` component, `Color` inside a
/// `TextureReplacement` (`.Color.Value.x…`).
fn xmcolor4(o: &crate::value::ObjectInstance, wrapper: &str) -> Option<[f32; 4]> {
    let Value::Object(color) = o.fields.get(wrapper)? else {
        return None;
    };
    let Value::Object(inner) = color.fields.get("Value")? else {
        return None;
    };
    let g = |n: &str| match inner.fields.get(n) {
        Some(Value::Float(v)) => Some(*v),
        _ => None,
    };
    Some([g("x")?, g("y")?, g("z")?, g("w")?])
}

/// `Some(dbid)` when the object carries an `ID` field of the
/// `BSComponentDB2::ID` shape (`.ID.Value`).
fn id_field(o: &crate::value::ObjectInstance) -> Option<u32> {
    match o.fields.get("ID") {
        Some(Value::Object(inner)) => match inner.fields.get("Value") {
            Some(Value::U32(v)) => Some(*v),
            _ => None,
        },
        _ => None,
    }
}

/// Stream the `BSComponentDB2::DBFileIndex` instance without building
/// its collection `Value`s whole: consume the OBJT payload's inline
/// fields by layout, then its side-chunk collection fields in read
/// order, decoding the big LISTs one element at a time.
fn stream_db_file_index(state: &mut State<'_>, idx: &mut MaterialIndex) -> Result<()> {
    // #5320 — the payload's inline fields are read in offset order, which only holds for whole
    // (non-diff) payloads; a diff payload indexes fields by declaration slot. Vanilla's index is
    // an OBJT, so a DIFF / USRD index is refused loudly rather than silently misparsed.
    let kind = state.peek_kind()?;
    if matches!(kind, ChunkType::Diff | ChunkType::Usrd) {
        return Err(Error::UnsupportedDbFileIndexChunk { kind });
    }
    let mut object = open_object(state)?;
    let (type_ref, is_diff) = (object.type_ref, object.is_diff);
    let cur = &mut object.cur;
    let (field_layout, read_order) = {
        let class = state.class_for(type_ref)?;
        (class.fields.clone(), class.read_order.clone())
    };

    let mut chunk_fields = Vec::new();
    for i in &read_order {
        let field = &field_layout[*i as usize];
        if state.is_chunk_type(field.type_ref) {
            chunk_fields.push(field.clone());
        } else {
            let _ = crate::reader::read_value(state, field.type_ref, cur, is_diff)?;
        }
    }

    // Rows the Objects table held, keyed or not (0 when it is empty or the class declares none).
    let mut objects_rows = 0usize;
    for field in chunk_fields {
        match field.name.as_str() {
            "Components" => stream_list(state, |v| {
                let Value::Object(o) = v else { return };
                let Some(object) = id_named(o, "ObjectID") else { return };
                let index = match o.fields.get("Index") {
                    Some(Value::U16(i)) => *i,
                    _ => return,
                };
                idx.rows.push(Row {
                    object,
                    index: index.min(u8::MAX as u16) as u8,
                });
            })?,
            "Objects" => {
                // #5672 — a DBID or Parent whose shape isn't
                // `{ Value: u32 }` used to drop the row (or its
                // inheritance edge) silently; schema drift in a mod
                // CDB would wholesale-disable #5502 inheritance with
                // no signal. Count and warn once. The Components
                // table keeps its stricter typed error (#5320's
                // RowInstanceMismatch): a misattributed row corrupts
                // neighbouring materials, while an unkeyed object
                // only loses its own lookup.
                //
                // #5899 — a `PersistentID` that drifts off `{ Dir: u32,
                // Ext: u32 }` is the same silent class, but it unkeys every
                // row at once, so it is counted too, and a table whose
                // keyable rows ALL miss is a typed error.
                let mut dbid_misses = 0usize;
                let mut parent_misses = 0usize;
                let mut pid_misses = 0usize;
                let mut keyable_rows = 0usize;
                stream_list(state, |v| {
                    let Value::Object(o) = v else { return };
                    let Some(dbid) = id_named(o, "DBID") else {
                        dbid_misses += 1;
                        return;
                    };
                    keyable_rows += 1;
                    // #5502 — record the inheritance edge (0 = no parent).
                    if o.fields.contains_key("Parent") {
                        match id_named(o, "Parent") {
                            Some(parent) if parent != 0 => {
                                idx.parents.insert(dbid, parent);
                            }
                            Some(_) => {}
                            None => parent_misses += 1,
                        }
                    }
                    // #5465 — read the columns by NAME. `fields` is a
                    // `BTreeMap`, so iteration order is alphabetical
                    // (Dir, Ext, File), not the on-disk order (Dir, File,
                    // Ext). The labels are rotated: `Dir` holds the stem
                    // CRC, `Ext` the directory CRC, and `File` the constant
                    // "mat" (unused).
                    let pid = match o.fields.get("PersistentID") {
                        Some(Value::Object(pid)) => {
                            match (u32_field(pid, "Dir"), u32_field(pid, "Ext")) {
                                (Some(stem), Some(dir)) => Some((stem, dir)),
                                _ => None,
                            }
                        }
                        _ => None,
                    };
                    match pid {
                        Some(key) => {
                            // #7174 — last row wins, as before, but counted: rows that all
                            // drift onto one key used to pass with one surviving key, silently.
                            if idx.objects_by_key.insert(key, dbid).is_some() {
                                idx.key_collisions += 1;
                            }
                        }
                        None => pid_misses += 1,
                    }
                })?;
                let collisions = idx.key_collisions;
                if dbid_misses + parent_misses + pid_misses + collisions > 0 {
                    log::warn!(
                        "sfmaterial: Objects table decode degraded — {dbid_misses} row(s) \
                         dropped (no keyable DBID), {parent_misses} Parent edge(s) dropped \
                         (shape drift from {{ Value: u32 }}?), {pid_misses} PersistentID \
                         key(s) dropped (shape drift from {{ Dir: u32, Ext: u32 }}?), \
                         {collisions} row(s) whose key an earlier row took (the later wins)"
                    );
                }
                objects_rows = dbid_misses + keyable_rows;
            }
            // Edges encode the blend graph; lookups follow ID refs
            // directly (measured), so count these past without keeping
            // them.
            "Edges" => stream_list(state, |_| {})?,
            _other => {
                // ComponentTypes (a MAPC) and any future collection
                // field: consume generically without retaining.
                skip_top_level_value(state)?;
            }
        }
    }

    // #7124, #7154 — an index that keys no material path is the same failure whether every row
    // missed, the Objects table had no rows, or the class declares no Objects table at all: every
    // `.mat` lookup would miss with no error. Checked after every field, so the last case is too.
    if idx.objects_by_key.is_empty() {
        return Err(Error::NoKeyedObjects { rows: objects_rows });
    }
    // #5320 — the inline payload must end exactly at the last declared field, or the index was
    // built against a payload whose layout doesn't match its class declaration.
    object.finish()
}

fn u32_field(o: &crate::value::ObjectInstance, name: &str) -> Option<u32> {
    match o.fields.get(name) {
        Some(Value::U32(v)) => Some(*v),
        _ => None,
    }
}

fn id_named(o: &crate::value::ObjectInstance, name: &str) -> Option<u32> {
    match o.fields.get(name) {
        Some(Value::Object(inner)) => match inner.fields.get("Value") {
            Some(Value::U32(v)) => Some(*v),
            _ => None,
        },
        _ => None,
    }
}

/// Consume one LIST chunk, handing each element's decoded value to `f`
/// without retaining it. Walks through `reader::walk_list`, so the count
/// check and the trailing-bytes check are the read and skip paths' own (#7124).
fn stream_list(state: &mut State<'_>, mut f: impl FnMut(&Value)) -> Result<()> {
    crate::reader::walk_list(state, |state, elem_ref, cur| {
        f(&crate::reader::read_value(state, elem_ref, cur, false)?);
        Ok(())
    })
}


/// #3398 — synthetic CDB fixture shared with the downstream merge-arm
/// tests in `byroredux`. Compiled only for this crate's tests and under the
/// `test-support` feature, which the binary enables from its
/// `[dev-dependencies]` (#6951), so it never ships in the library.
#[cfg(any(test, feature = "test-support"))]
#[doc(hidden)]
pub mod test_support {
    /// One synthetic-CDB chunk: fourCC + payload, header stripped so
    /// tests can splice the instance stream freely.
    pub type SyntheticCdbChunks = Vec<(&'static [u8; 4], Vec<u8>)>;

    use super::*;

    // ── synthetic CDB builder ────────────────────────────────────────
    //
    // A minimal but structurally faithful CDB: STRT names, TYPE + CLAS
    // schemas, one DBFileIndex instance whose Components/Objects tables
    // live in LIST side-chunks, then a component stream mirroring the
    // measured shape (CTName/TextureSetID/MaterialID/LayerID/MRTextureFile).

    /// STRT payload: a flat NUL-separated blob with offset 0 = "" (the
    /// leading NUL), names following.
    fn strt(strings: &[&str]) -> Vec<u8> {
    // Leading NUL = the empty string at offset 0; strings[0] IS that
    // empty string, so it adds nothing and is skipped.
    let mut blob = vec![0u8];
    for s in &strings[1..] {
        blob.extend_from_slice(s.as_bytes());
        blob.push(0);
    }
    blob
    }

    /// STRT offset of `name` under the blob layout above: 1 + the sum of
    /// (len+1) for every preceding name (names[0] is the empty string at
    /// offset 0, so real names start at 1).
    fn strt_offsets<'a>(strings: &[&'a str]) -> std::collections::HashMap<&'a str, i32> {
    let mut map: std::collections::HashMap<&str, i32> = std::collections::HashMap::new();
    let mut off = 1i32;
    for (i, s) in strings.iter().enumerate() {
        if i == 0 {
            continue; // the empty string lives at 0
        }
        map.insert(*s, off);
        off += s.len() as i32 + 1;
    }
    map
    }

    /// Field declaration: (name offset, type ref, offset, size).
    type FieldDecl = (i32, i32, u16, u16);

    fn clas(name_off: i32, type_id: u32, flags: u16, fields: &[FieldDecl]) -> Vec<u8> {
    let mut p = Vec::new();
    p.extend_from_slice(&name_off.to_le_bytes());
    p.extend_from_slice(&type_id.to_le_bytes());
    p.extend_from_slice(&flags.to_le_bytes());
    p.extend_from_slice(&(fields.len() as u16).to_le_bytes());
    for (n, t, o, s) in fields {
        p.extend_from_slice(&n.to_le_bytes());
        p.extend_from_slice(&t.to_le_bytes());
        p.extend_from_slice(&o.to_le_bytes());
        p.extend_from_slice(&s.to_le_bytes());
    }
    p
    }

    fn push_chunk(bytes: &mut Vec<u8>, kind_fourcc: &[u8; 4], payload: &[u8]) {
    bytes.extend_from_slice(kind_fourcc);
    bytes.extend_from_slice(&(payload.len() as u32).to_le_bytes());
    bytes.extend_from_slice(payload);
    }

    /// A string builtin type ref (`0xFFFFFF02`).
    const T_STRING: i32 = 0xFFFF_FF02u32 as i32;
    /// A Bool builtin type ref.
    const T_BOOL: i32 = 0xFFFF_FF10u32 as i32;
    /// A u32 builtin type ref.
    pub const T_U32: i32 = 0xFFFF_FF0Du32 as i32;
    /// A u16 builtin type ref (`ComponentInfo::Type` / `::Index`).
    const T_U16: i32 = 0xFFFF_FF0Bu32 as i32;
    /// A Float builtin type ref (`XMFLOAT4` channels).
    pub const T_FLOAT: i32 = 0xFFFF_FF11u32 as i32;
    /// A List builtin type ref.
    const T_LIST: i32 = 0xFFFF_FF03u32 as i32;
    /// A Map builtin type ref.
    const T_MAP: i32 = 0xFFFF_FF04u32 as i32;

    /// What one texture set supplies for one slot: (slot, texture path,
    /// enabled replacement red).
    pub type SlotEntry<'a> = (u8, Option<&'a str>, Option<f32>);

    /// One material's texture sets, for [`layered_index`].
    pub struct LayeredCase<'a> {
        pub path: &'a str,
        /// The set the root names directly; empty for none.
        pub root_set: &'a [SlotEntry<'a>],
        /// Numbered from 0: what each layer's set supplies.
        pub layers: &'a [&'a [SlotEntry<'a>]],
    }

    /// An index holding `cases`, in the measured root → layer → material →
    /// texture-set shape, for consumers that test slot resolution without a
    /// binary payload.
    pub fn layered_index(cases: &[LayeredCase]) -> MaterialIndex {
        let mut idx = MaterialIndex::default();
        for (case_number, case) in cases.iter().enumerate() {
            let root = case_root(case_number);
            idx.objects_by_key.insert(material_key(case.path), root);
            if !case.root_set.is_empty() {
                let set = root + 1;
                idx.child_refs
                    .entry(root)
                    .or_default()
                    .push((RefKind::TextureSet, set, 0));
                add_slots(&mut idx, set, case.root_set);
            }
            for (number, entries) in case.layers.iter().enumerate() {
                let layer = root + 10 * (number as u32 + 1);
                let (material, set) = (layer + 1, layer + 2);
                idx.child_refs
                    .entry(root)
                    .or_default()
                    .push((RefKind::Layer, layer, number as u8));
                idx.child_refs.insert(layer, vec![(RefKind::Material, material, 0)]);
                idx.child_refs.insert(material, vec![(RefKind::TextureSet, set, 0)]);
                add_slots(&mut idx, set, entries);
            }
        }
        idx
    }

    /// The root object [`layered_index`] gives case `case_number`.
    fn case_root(case_number: usize) -> u32 {
        1000 * (case_number as u32 + 1)
    }

    fn add_slots(idx: &mut MaterialIndex, set: u32, entries: &[SlotEntry]) {
        for (slot, texture, replacement) in entries {
            if let Some(texture) = texture {
                idx.textures.entry(set).or_default().push((*slot, texture.to_string()));
            }
            if let Some(red) = replacement {
                let color = [*red, *red, *red, 1.0];
                idx.flat_colors.entry(set).or_default().push((*slot, color, Some(true)));
            }
        }
    }

    /// One material's authored opacity data, for [`opacity_index`] (SMM).
    pub struct OpacityCase<'a> {
        pub path: &'a str,
        /// `AlphaSettingsComponent` on the root; each field may be unauthored.
        pub has_opacity: Option<bool>,
        pub threshold: Option<f32>,
        pub source_layer: Option<&'a str>,
        /// Numbered from 0: each layer's slot-2 (texture, replacement red).
        pub layers: &'a [(Option<&'a str>, Option<f32>)],
    }

    /// [`layered_index`] for opacity cases, with each root's alpha settings.
    pub fn opacity_index(cases: &[OpacityCase]) -> MaterialIndex {
        let entries: Vec<Vec<[SlotEntry; 1]>> = cases
            .iter()
            .map(|case| {
                case.layers
                    .iter()
                    .map(|&(texture, red)| [(SLOT_OPACITY, texture, red)])
                    .collect()
            })
            .collect();
        let layers: Vec<Vec<&[SlotEntry]>> = entries
            .iter()
            .map(|case| case.iter().map(|layer| layer.as_slice()).collect())
            .collect();
        let layered: Vec<LayeredCase> = cases
            .iter()
            .zip(&layers)
            .map(|(case, layers)| LayeredCase {
                path: case.path,
                root_set: &[],
                layers,
            })
            .collect();
        let mut idx = layered_index(&layered);
        for (case_number, case) in cases.iter().enumerate() {
            let root = case_root(case_number);
            idx.alpha.insert(root, (case.threshold, case.has_opacity));
            if let Some(name) = case.source_layer {
                idx.opacity_source_layers.insert(root, name.to_string());
            }
        }
        idx
    }

    /// Build a CDB whose stream is:
    ///   [0] CTName (noise, proves skipping)
    ///   [1] DBFileIndex (Objects/Components/Edges in LIST side-chunks)
    ///   [2..] component instances attributed by the Components table.
    ///
    /// Classes are declared in this order; `TYPE` slots index them.
    /// The graph mirrors the measured shape:
    ///   material 10 ──LayerID(0)──> layer 11 ──MaterialID──> 12
    ///   12 ──TextureSetID──> 13; 13 carries MRTextureFile slots 0/1/3.
    pub fn synthetic_material_cdb() -> Vec<u8> {
        synthetic_material_cdb_with_color("Data\\Textures\\widget_color.DDS")
    }

    /// #5197 — the same graph with a slot-0 colour path whose *filename*
    /// the PBR keyword classifier would fabricate a conductor from
    /// (`iron`). Lets consumer-side tests pin that a CDB hit stamps
    /// dielectric-neutral scalars instead of re-running the classifier
    /// over the resolved colour path.
    pub fn synthetic_material_cdb_with_iron_color() -> Vec<u8> {
        synthetic_material_cdb_with_color(
            "Data\\Textures\\actors\\human\\faces\\eyes\\iris_iron_color.DDS",
        )
    }

    pub fn synthetic_material_cdb_with_color(color_path: &'static str) -> Vec<u8> {
        assemble_synthetic_cdb(&synthetic_cdb_chunks(color_path))
    }

    /// #5320 — the synthetic CDB as (fourCC, payload) chunks, WITHOUT the
    /// BETH header, so tests can mutate the instance stream (drop /
    /// duplicate / corrupt the DBFileIndex, append unlisted instances)
    /// and re-serialize with [`assemble_synthetic_cdb`]. The unmutated
    /// list assembles byte-identical to the pre-refactor fixture.
    pub fn synthetic_cdb_chunks(color_path: &'static str) -> SyntheticCdbChunks {
        synthetic_cdb_chunks_with(color_path, false)
    }

    /// #5277/#5283/#5673 — the base graph plus the Effect (glass +
    /// AlphaBlend), Emissive, and Translucency settings components on
    /// the layer material, for tests that pin those captures. Opt-in:
    /// the shared fixtures (the #5197 neutral-scalars pin among them)
    /// must not silently become glass.
    pub fn synthetic_material_cdb_with_effect_settings() -> Vec<u8> {
        assemble_synthetic_cdb(&synthetic_cdb_chunks_with(
            "Data\\Textures\\widget_color.DDS",
            true,
        ))
    }

    pub fn synthetic_cdb_chunks_with(
        color_path: &'static str,
        effect_components: bool,
    ) -> SyntheticCdbChunks {
    let names = [
        "", // STRT index 0: empty string
        "BSComponentDB2::ID",
        "BSResource::ID",
        "BSComponentDB2::DBFileIndex::ComponentInfo",
        "BSComponentDB2::DBFileIndex::ObjectInfo",
        "BSComponentDB2::DBFileIndex",
        "Value",
        "Dir",
        "File",
        "Ext",
        "ObjectID",
        "Type",
        "Index",
        "DBID",
        "HasData",
        "Parent",
        "ParentPersistentID",
        "PersistentID",
        "Objects",
        "Components",
        "Edges",
        "ComponentTypes",
        "Optimized",
        "BSComponentDB::CTName",
        "m_Name",
        "BSMaterial::LayerID",
        "ID",
        "BSMaterial::MaterialID",
        "BSMaterial::TextureSetID",
        "BSMaterial::MRTextureFile",
        "FileName",
        "XMFLOAT4",
        "x",
        "y",
        "z",
        "w",
        "BSMaterial::Color",
        "Color",
        "Enabled",
        "BSMaterial::TextureReplacement",
        "BSMaterial::EffectSettingsComponent",
        "IsGlass",
        "BlendingMode",
        "BSMaterial::EmissiveSettingsComponent",
        "Settings",
        "BSMaterial::EmittanceSettings",
        "EmissiveTint",
        "LuminousEmittance",
        "BSMaterial::TranslucencySettingsComponent",
        "BSMaterial::TranslucencySettings",
        "UseSSS",
        "TransmissiveScale",
    ];
    // STRT offsets (index into the STRT chunk's own table; name i sits
    // at table slot i). parse_class resolves `strings.get(name_offset)`
    // where offset 0 is the empty string.
    let n = strt_offsets(&names);
    let g = |s: &str| n[s];

    let is_struct = crate::ClassFlags::IS_STRUCT;
    // Type refs for classes use the target's name_offset (the
    // canonical type-map key).
    let t_id_class = g("BSComponentDB2::ID");
    let t_rid_class = g("BSResource::ID");
    let t_cinfo = g("BSComponentDB2::DBFileIndex::ComponentInfo");
    let t_oinfo = g("BSComponentDB2::DBFileIndex::ObjectInfo");
    let t_color = g("BSMaterial::Color");
    let t_texrep = g("BSMaterial::TextureReplacement");
    let classes: Vec<Vec<u8>> = vec![
        clas(g("BSComponentDB2::ID"), 1, is_struct, &[(g("Value"), T_U32, 0, 4)]),
        clas(
            g("BSResource::ID"),
            2,
            is_struct,
            &[(g("Dir"), T_U32, 0, 4), (g("File"), T_U32, 4, 4), (g("Ext"), T_U32, 8, 4)],
        ),
        clas(
            g("BSComponentDB2::DBFileIndex::ComponentInfo"),
            3,
            is_struct,
            &[
                (g("ObjectID"), t_id_class, 0, 4),
                (g("Type"), T_U16, 4, 2),
                (g("Index"), T_U16, 6, 2),
            ],
        ),
        clas(
            g("BSComponentDB2::DBFileIndex::ObjectInfo"),
            4,
            is_struct,
            &[
                (g("DBID"), t_id_class, 0, 4),
                (g("HasData"), T_BOOL, 4, 1),
                (g("Parent"), t_id_class, 5, 4),
                (g("ParentPersistentID"), t_rid_class, 9, 12),
                (g("PersistentID"), t_rid_class, 21, 12),
            ],
        ),
        clas(
            g("BSComponentDB2::DBFileIndex"),
            5,
            is_struct,
            &[
                (g("Objects"), T_LIST, 0, 8),
                (g("Components"), T_LIST, 8, 8),
                (g("Edges"), T_LIST, 16, 8),
                (g("ComponentTypes"), T_MAP, 24, 8),
                (g("Optimized"), T_BOOL, 32, 1),
            ],
        ),
        clas(g("BSComponentDB::CTName"), 6, is_struct, &[(g("m_Name"), T_STRING, 0, 4)]),
        clas(g("BSMaterial::LayerID"), 7, is_struct, &[(g("ID"), t_id_class, 0, 4)]),
        clas(g("BSMaterial::MaterialID"), 8, is_struct, &[(g("ID"), t_id_class, 0, 4)]),
        clas(g("BSMaterial::TextureSetID"), 9, is_struct, &[(g("ID"), t_id_class, 0, 4)]),
        clas(g("BSMaterial::MRTextureFile"), 10, is_struct, &[(g("FileName"), T_STRING, 0, 4)]),
        // 10: XMFLOAT4 { x, y, z, w }
        clas(
            g("XMFLOAT4"),
            11,
            is_struct,
            &[
                (g("x"), T_FLOAT, 0, 4),
                (g("y"), T_FLOAT, 4, 4),
                (g("z"), T_FLOAT, 8, 4),
                (g("w"), T_FLOAT, 12, 4),
            ],
        ),
        // 11: BSMaterial::Color { Value: XMFLOAT4 }
        clas(g("BSMaterial::Color"), 12, is_struct, &[(g("Value"), g("XMFLOAT4"), 0, 16)]),
        // 12: TextureReplacement { Color, Enabled }
        clas(
            g("BSMaterial::TextureReplacement"),
            13,
            is_struct,
            &[(g("Color"), t_color, 0, 16), (g("Enabled"), T_BOOL, 16, 1)],
        ),
        // #5277/#5283 — the effect/emissive component shapes as probed
        // off the shipped CDB (2026-10-09), minimal field subsets:
        //   EffectSettingsComponent { IsGlass, BlendingMode }
        //   EmittanceSettings { EmissiveTint: Color, LuminousEmittance }
        //   EmissiveSettingsComponent { Enabled, Settings: Emittance }
        clas(
            g("BSMaterial::EffectSettingsComponent"),
            14,
            is_struct,
            &[(g("IsGlass"), T_BOOL, 0, 1), (g("BlendingMode"), T_STRING, 1, 4)],
        ),
        clas(
            g("BSMaterial::EmittanceSettings"),
            15,
            is_struct,
            &[(g("EmissiveTint"), t_color, 0, 16), (g("LuminousEmittance"), T_FLOAT, 16, 4)],
        ),
        clas(
            g("BSMaterial::EmissiveSettingsComponent"),
            16,
            is_struct,
            &[(g("Enabled"), T_BOOL, 0, 1), (g("Settings"), g("BSMaterial::EmittanceSettings"), 4, 20)],
        ),
        // #5673 — the translucency pair, same nested-Settings shape:
        //   TranslucencySettings { UseSSS, TransmissiveScale }
        //   TranslucencySettingsComponent { Enabled, Settings }
        clas(
            g("BSMaterial::TranslucencySettings"),
            17,
            is_struct,
            &[(g("UseSSS"), T_BOOL, 0, 1), (g("TransmissiveScale"), T_FLOAT, 4, 4)],
        ),
        clas(
            g("BSMaterial::TranslucencySettingsComponent"),
            18,
            is_struct,
            &[(g("Enabled"), T_BOOL, 0, 1), (g("Settings"), g("BSMaterial::TranslucencySettings"), 4, 8)],
        ),
    ];

    let strt_payload = strt(&names);

    // ── DBFileIndex instance payload + side chunks ──
    // Inline fields by read_order: Optimized (Bool) at offset 32.
    let mut dbfile_objt = Vec::new();
    dbfile_objt.extend_from_slice(&g("BSComponentDB2::DBFileIndex").to_le_bytes());
    dbfile_objt.push(0u8); // Optimized = false

    // Objects LIST: one row — DBID 10, PersistentID (stem, dir, ext).
    let (stem_crc, dir_crc) = material_key("materials\\test\\widget.mat");
    let mut objects = Vec::new();
    objects.extend_from_slice(&t_oinfo.to_le_bytes());
    objects.extend_from_slice(&1i32.to_le_bytes()); // count
    {
        let dbid = 10u32;
        objects.extend_from_slice(&dbid.to_le_bytes()); // DBID.Value
        objects.push(0); // HasData
        objects.extend_from_slice(&0u32.to_le_bytes()); // Parent.Value
        objects.extend_from_slice(&0u32.to_le_bytes()); // PPID Dir
        objects.extend_from_slice(&0u32.to_le_bytes()); // PPID File
        objects.extend_from_slice(&0u32.to_le_bytes()); // PPID Ext
        // PersistentID in read_order byte layout: Dir←stem crc,
        // File←"mat" packed ASCII, Ext←dir crc (the labels-are-rotated
        // shape measured on the real CDB).
        objects.extend_from_slice(&stem_crc.to_le_bytes());
        objects.extend_from_slice(&0x0074_616Du32.to_le_bytes());
        objects.extend_from_slice(&dir_crc.to_le_bytes());
    }

    // Components LIST: rows for stream instances 2.., in order:
    //   obj 10: LayerID(0)            → instance 2
    //   obj 11: MaterialID(0)         → instance 3
    //   obj 12: TextureSetID(0)       → instance 4
    //   obj 13: MRTextureFile(0)      → instance 5
    //   obj 13: MRTextureFile(1)      → instance 6
    //   obj 13: MRTextureFile(3)      → instance 7
    //   obj 13: TextureReplacement(0) → instance 8 (flat colour)
    //   obj 13: TextureReplacement(1) → instance 9 (flat normal, #5190 —
    //                                   a NON-colour-slot replacement that
    //                                   must not tint the albedo)
    //   obj 10: CTName(0)             → instance 10 (noise)
    //   obj 12: EffectSettings(0)     → instance 11 (#5277 — glass +
    //                                   AlphaBlend on the LAYER MATERIAL,
    //                                   where collect_settings reads it)
    //   obj 12: EmissiveSettings(0)   → instance 12 (#5283)
    let component_rows: &[(u32, u32, u32)] = &[
        (10, 7, 0),
        (11, 8, 0),
        (12, 9, 0),
        (13, 10, 0),
        (13, 10, 1),
        (13, 10, 3),
        (13, 13, 0),
        (13, 13, 1),
        (10, 6, 0),
    ];
    let mut component_rows: Vec<(u32, u32, u32)> = component_rows.to_vec();
    if effect_components {
        component_rows.push((12, 14, 0));
        component_rows.push((12, 16, 0));
        component_rows.push((12, 18, 0));
    }
    let mut components = Vec::new();
    components.extend_from_slice(&t_cinfo.to_le_bytes());
    components.extend_from_slice(&(component_rows.len() as i32).to_le_bytes());
    for (obj, ty, index) in &component_rows {
        components.extend_from_slice(&obj.to_le_bytes());
        components.extend_from_slice(&(*ty as u16).to_le_bytes());
        components.extend_from_slice(&(*index as u16).to_le_bytes());
    }

    // Edges LIST: empty.
    let mut edges = Vec::new();
    edges.extend_from_slice(&t_id_class.to_le_bytes());
    edges.extend_from_slice(&0i32.to_le_bytes());

    // ComponentTypes MAPC: empty (the index never reads it; the
    // reader consumes it generically).
    let mut component_types = Vec::new();
    component_types.extend_from_slice(&T_U32.to_le_bytes());
    component_types.extend_from_slice(&T_U32.to_le_bytes());
    component_types.extend_from_slice(&0i32.to_le_bytes());

    // ── component stream payloads ──
    let ctname_objt = {
        let mut p = Vec::new();
        p.extend_from_slice(&g("BSComponentDB::CTName").to_le_bytes());
        let name = b"widget_material1";
        p.extend_from_slice(&(name.len() as u16).to_le_bytes());
        p.extend_from_slice(name);
        p
    };
    let layer_objt = id_objt(g("BSMaterial::LayerID"), 11);
    let material_objt = id_objt(g("BSMaterial::MaterialID"), 12);
    let texset_objt = id_objt(g("BSMaterial::TextureSetID"), 13);
    let tex0 = texture_objt(g("BSMaterial::MRTextureFile"), color_path);
    let tex1 = texture_objt(g("BSMaterial::MRTextureFile"), "Data\\Textures\\widget_normal.DDS");
    let tex3 = texture_objt(g("BSMaterial::MRTextureFile"), "Data\\Textures\\widget_rough.DDS");
    // TextureReplacement: Color.Value = (0.25, 0.5, 0.75, 1.0), Enabled.
    // Inline class fields carry no per-field type tag — the class layout
    // (Color → BSMaterial::Color → Value → XMFLOAT4) drives the read, so
    // the payload after the instance type ref is just 16 float bytes +
    // the Enabled bool.
    let mut texrep = Vec::new();
    texrep.extend_from_slice(&t_texrep.to_le_bytes());
    for f in [0.25f32, 0.5, 0.75, 1.0] {
        texrep.extend_from_slice(&f.to_le_bytes());
    }
    texrep.push(1u8); // Enabled
    // #5190 — a second replacement on slot 1 (the NORMAL slot): a flat
    // ≈[0.1, 0.2, 0.3, 1] that a slot-agnostic consumer would have applied
    // as an albedo tint. Capture must key it to slot 1; the merge must
    // park it.
    let mut texrep_normal = Vec::new();
    texrep_normal.extend_from_slice(&t_texrep.to_le_bytes());
    for f in [0.1f32, 0.2, 0.3, 1.0] {
        texrep_normal.extend_from_slice(&f.to_le_bytes());
    }
    texrep_normal.push(1u8); // Enabled

    // #5277 — EffectSettingsComponent on the layer material: glass on,
    // standard alpha blend authored.
    let mut effect_objt = Vec::new();
    effect_objt.extend_from_slice(&g("BSMaterial::EffectSettingsComponent").to_le_bytes());
    effect_objt.push(1u8); // IsGlass = true
    let blend = b"AlphaBlend";
    effect_objt.extend_from_slice(&(blend.len() as u16).to_le_bytes());
    effect_objt.extend_from_slice(blend);
    // #5283 — EmissiveSettingsComponent: enabled, warm tint,
    // luminous emittance 432 (the probed real value).
    let mut emissive_objt = Vec::new();
    emissive_objt.extend_from_slice(&g("BSMaterial::EmissiveSettingsComponent").to_le_bytes());
    emissive_objt.push(1u8); // Enabled = true
    // Settings (EmittanceSettings): EmissiveTint Color (16 B) then
    // LuminousEmittance f32 — inline, per the class layout.
    for f in [1.0f32, 0.8, 0.6, 1.0] {
        emissive_objt.extend_from_slice(&f.to_le_bytes());
    }
    emissive_objt.extend_from_slice(&432.0f32.to_le_bytes());
    // #5673 — TranslucencySettingsComponent: enabled with SSS on and a
    // transmissive scale, both inside the nested Settings.
    let mut translucency_objt = Vec::new();
    translucency_objt
        .extend_from_slice(&g("BSMaterial::TranslucencySettingsComponent").to_le_bytes());
    translucency_objt.push(1u8); // Enabled = true
    translucency_objt.push(1u8); // Settings.UseSSS = true
    translucency_objt.extend_from_slice(&1.5f32.to_le_bytes()); // Settings.TransmissiveScale

    let mut chunks: SyntheticCdbChunks = vec![
        (b"STRT", strt_payload),
        (b"TYPE", (classes.len() as u32).to_le_bytes().to_vec()),
        (b"OBJT", dbfile_objt),
        (b"LIST", objects),
        (b"LIST", components),
        (b"LIST", edges),
        (b"MAPC", component_types),
        (b"OBJT", layer_objt),
        (b"OBJT", material_objt),
        (b"OBJT", texset_objt),
        (b"OBJT", tex0),
        (b"OBJT", tex1),
        (b"OBJT", tex3),
        (b"OBJT", texrep),
        (b"OBJT", texrep_normal),
        (b"OBJT", ctname_objt),
    ];
    if effect_components {
        chunks.push((b"OBJT", effect_objt));
        chunks.push((b"OBJT", emissive_objt));
        chunks.push((b"OBJT", translucency_objt));
    }
    // One CLAS per class, right after TYPE.
    chunks.splice(
        2..2,
        classes
            .into_iter()
            .map(|c| (b"CLAS" as &'static [u8; 4], c)),
    );
    chunks
    }

    /// Serialize a chunk list (see [`synthetic_cdb_chunks`]) back into a
    /// full BETH-prefixed CDB payload. Chunk count includes BETH, as the
    /// on-disk format counts it.
    pub fn assemble_synthetic_cdb(chunks: &SyntheticCdbChunks) -> Vec<u8> {
    let mut bytes = Vec::new();
    bytes.extend_from_slice(&0x4854_4542u32.to_le_bytes()); // BETH
    bytes.extend_from_slice(&8u32.to_le_bytes()); // header size
    bytes.extend_from_slice(&4u32.to_le_bytes()); // file version
    bytes.extend_from_slice(&((chunks.len() + 1) as u32).to_le_bytes());
    for (kind, payload) in chunks {
        push_chunk(&mut bytes, kind, payload);
    }
    bytes
    }

    fn id_objt(type_ref: i32, value: u32) -> Vec<u8> {
    let mut p = Vec::new();
    p.extend_from_slice(&type_ref.to_le_bytes());
    p.extend_from_slice(&value.to_le_bytes());
    p
    }

    fn texture_objt(type_ref: i32, path: &str) -> Vec<u8> {
    let mut p = Vec::new();
    p.extend_from_slice(&type_ref.to_le_bytes());
    p.extend_from_slice(&(path.len() as u16).to_le_bytes());
    p.extend_from_slice(path.as_bytes());
    p
    }
}

#[cfg(test)]
mod tests {
    use super::test_support::{
        assemble_synthetic_cdb, synthetic_cdb_chunks, synthetic_cdb_chunks_with,
        synthetic_material_cdb, synthetic_material_cdb_with_effect_settings, T_FLOAT, T_U32,
        SyntheticCdbChunks,
    };
    use super::*;

    /// A hand-built index: root `10` (parent `20`, parent `30`), no layers.
    fn inheritance_index() -> (MaterialIndex, u32) {
        let mut idx = MaterialIndex::default();
        let key = material_key("materials\\x\\child.mat");
        idx.objects_by_key.insert(key, 10);
        idx.parents.insert(10, 20);
        idx.parents.insert(20, 30);
        (idx, 10)
    }

    /// #5502 — a field the object does not author comes from its parent
    /// chain, nearest ancestor first: the grandparent supplies `IsGlass`
    /// and the emissive `Enabled`, the parent overrides `BlendingMode` and
    /// the luminance, and the object's own value beats both.
    #[test]
    fn lookup_inherits_settings_down_the_parent_chain_nearest_wins() {
        let (mut idx, root) = inheritance_index();
        idx.effect.insert(30, Some(true));
        idx.effect_blend.insert(30, Some("None".to_string()));
        idx.effect_blend.insert(20, Some("AlphaBlend".to_string()));
        idx.emissive.insert(30, (Some(true), Some([1.0, 0.5, 0.25]), Some(139.0)));
        idx.emissive.insert(20, (None, None, Some(150.0)));
        idx.emissive.insert(root, (None, Some([0.1, 0.2, 0.3]), None));

        let m = idx.lookup("materials\\x\\child.mat").expect("keyed root");
        assert_eq!(m.is_glass, Some(true), "inherited from the grandparent");
        assert_eq!(m.blending_mode.as_deref(), Some("AlphaBlend"), "parent beats grandparent");
        assert_eq!(m.emissive_enabled, Some(true), "inherited Enabled");
        assert_eq!(m.luminous_emittance, Some(150.0), "parent beats grandparent");
        assert_eq!(m.emissive_tint, Some([0.1, 0.2, 0.3]), "own value beats ancestors");
    }

    /// #5502 — a derived texture set authors only the slots it changes; the
    /// rest come from its `Parent` chain, nearest set first per slot. Wiring:
    /// root `10` -> layer material `11` -> texture set `40` (parent `41`,
    /// parent `42`).
    fn texture_inheritance_index() -> MaterialIndex {
        let mut idx = MaterialIndex::default();
        idx.objects_by_key.insert(material_key("materials\\x\\child.mat"), 10);
        idx.child_refs.insert(10, vec![(RefKind::TextureSet, 40, 0)]);
        idx.parents.insert(40, 41);
        idx.parents.insert(41, 42);
        idx
    }

    #[test]
    fn lookup_inherits_texture_slots_from_the_texture_sets_parent_chain() {
        let mut idx = texture_inheritance_index();
        idx.textures.insert(42, vec![(0, "base_color.dds".into()), (1, "base_normal.dds".into())]);
        idx.textures.insert(41, vec![(1, "mid_normal.dds".into()), (2, "mid_rough.dds".into())]);
        idx.textures.insert(40, vec![(2, "own_rough.dds".into())]);

        let m = idx.lookup("materials\\x\\child.mat").expect("keyed root");
        let slot = |want: u8| m.textures.iter().find(|(s, _)| *s == want).map(|(_, p)| p.as_str());
        assert_eq!(slot(0), Some("base_color.dds"), "only the root of the chain authors colour");
        assert_eq!(slot(1), Some("mid_normal.dds"), "parent beats grandparent");
        assert_eq!(slot(2), Some("own_rough.dds"), "the set's own slot beats its ancestors");
        assert_eq!(m.textures.len(), 3, "each slot appears once");
    }

    /// #5502 — a flat-colour replacement inherits like a texture slot, and an
    /// authored `Enabled = false` on a nearer set switches it off for the
    /// chain instead of letting the ancestor's colour through.
    #[test]
    fn lookup_inherits_flat_colours_unless_a_nearer_set_switches_them_off() {
        let mut idx = texture_inheritance_index();
        idx.flat_colors.insert(
            42,
            vec![(0, [1.0, 0.0, 0.0, 1.0], Some(true)), (3, [0.0, 1.0, 0.0, 1.0], None)],
        );
        idx.flat_colors.insert(41, vec![(3, [0.0, 0.0, 0.0, 0.0], Some(false))]);
        idx.flat_colors.insert(40, vec![(0, [0.0, 0.0, 1.0, 1.0], None)]);

        let m = idx.lookup("materials\\x\\child.mat").expect("keyed root");
        assert_eq!(m.flat_color_slots, vec![(0, [0.0, 0.0, 1.0, 1.0])], "own colour wins; slot 3 stays off");
    }

    /// #5502 — a `Parent` cycle among texture sets terminates and still
    /// yields every member's slots.
    #[test]
    fn lookup_terminates_on_a_texture_set_parent_cycle() {
        let mut idx = texture_inheritance_index();
        idx.parents.insert(42, 41); // 40 -> 41 -> 42 -> 41 -> …
        idx.textures.insert(42, vec![(0, "base_color.dds".into())]);
        let m = idx.lookup("materials\\x\\child.mat").expect("keyed root");
        assert_eq!(m.textures, vec![(0, "base_color.dds".to_string())]);
    }

    /// #5502 — a corrupt `Parent` cycle (including one that never returns
    /// to the looked-up object) terminates instead of hanging the lookup.
    #[test]
    fn lookup_terminates_on_a_parent_cycle() {
        let (mut idx, _) = inheritance_index();
        idx.parents.insert(30, 20); // 10 -> 20 -> 30 -> 20 -> …
        idx.effect.insert(20, Some(true));
        let m = idx.lookup("materials\\x\\child.mat").expect("keyed root");
        assert_eq!(m.is_glass, Some(true));
    }

    /// #5578 — the `ObjectInfo.Parent` DECODE in `stream_db_file_index`
    /// is exercised through a real (synthetic) CDB, not a hand-set
    /// `idx.parents`. The fixture's effect settings are moved off the layer
    /// material (reached through the join chain) onto object 99, which only
    /// the root's `Parent` edge reaches. A decoder that stops reading
    /// `Parent` (renamed field, changed layout, `id_named` shape mismatch)
    /// fails here in the default lane, no game data needed.
    #[test]
    fn parent_edge_is_decoded_from_the_dbfile_index_and_inherited() {
        let build = |parent: u32| {
            let mut chunks = synthetic_cdb_chunks_with("Data\\Textures\\widget_color.DDS", true);
            let dbfile = chunks
                .iter()
                .position(|(kind, _)| **kind == *b"OBJT")
                .expect("the fixture carries the DBFileIndex OBJT");
            // Objects LIST (right after the DBFileIndex OBJT): list type ref
            // (4) + count (4) + DBID (4) + HasData (1) → Parent.Value at 13.
            let objects = &mut chunks[dbfile + 1].1;
            objects[13..17].copy_from_slice(&parent.to_le_bytes());
            // Components LIST: type ref (4) + count (4) + 8-byte rows; the
            // last three rows are the Effect / Emissive / Translucency
            // settings components.
            let comps = &mut chunks[dbfile + 2].1;
            let rows = (comps.len() - 8) / 8;
            for r in rows - 3..rows {
                let at = 8 + r * 8;
                comps[at..at + 4].copy_from_slice(&99u32.to_le_bytes());
            }
            MaterialIndex::build(&assemble_synthetic_cdb(&chunks)).expect("synthetic CDB indexes")
        };

        let inherited = build(99);
        assert_eq!(inherited.parents.get(&10), Some(&99), "Parent decoded off the wire");
        let mat = inherited.lookup("Materials\\Test\\Widget.mat").expect("keyed root");
        assert_eq!(mat.is_glass, Some(true), "IsGlass inherited through the decoded edge");
        assert_eq!(mat.blending_mode.as_deref(), Some("AlphaBlend"));
        assert_eq!(mat.emissive_enabled, Some(true));

        // Control: with no Parent edge the same rows are unreachable, so the
        // test discriminates the decode instead of passing on the join chain.
        let orphaned = build(0);
        assert!(orphaned.parents.is_empty());
        let mat = orphaned.lookup("Materials\\Test\\Widget.mat").expect("keyed root");
        assert_eq!(mat.is_glass, None);
        assert_eq!(mat.emissive_enabled, None);
    }

    /// The error inside an `AtInstance` naming the DBFileIndex (#7175); panics on anything else.
    fn at_the_index(err: Error) -> Error {
        match err {
            Error::AtInstance { class, source, .. } if class == "BSComponentDB2::DBFileIndex" => *source,
            other => panic!("expected an error at the DBFileIndex, got {other:?}"),
        }
    }

    /// The chunk list of the unmutated synthetic CDB, with the position
    /// of the DBFileIndex instance (the first OBJT) handy.
    fn mutable_chunks() -> (SyntheticCdbChunks, usize) {
        let chunks = synthetic_cdb_chunks("Data\\Textures\\widget_color.DDS");
        let dbfile = chunks
            .iter()
            .position(|(kind, _)| **kind == *b"OBJT")
            .expect("the fixture carries the DBFileIndex OBJT");
        (chunks, dbfile)
    }

    /// #5320 (PAR-D2-2026-10-05-02) — a CDB with no DBFileIndex used to
    /// build `Ok` with an empty index (only visible as an info-level
    /// "0 keyed objects"); it must be a typed error instead.
    #[test]
    fn build_rejects_a_cdb_without_a_dbfile_index() {
        let (mut chunks, dbfile) = mutable_chunks();
        chunks.remove(dbfile);
        let err = MaterialIndex::build(&assemble_synthetic_cdb(&chunks))
            .expect_err("an index-less CDB must not build an empty index");
        assert!(
            matches!(err, Error::MissingDbFileIndex),
            "expected MissingDbFileIndex, got {err:?}"
        );
    }

    /// #5320 — a second DBFileIndex poisons the row/instance join; name
    /// the cause instead of the old contextless
    /// WrongChunkType { wanted: Objt, got: Objt }.
    #[test]
    fn build_rejects_a_second_dbfile_index() {
        let (mut chunks, dbfile) = mutable_chunks();
        let dup = chunks[dbfile].clone();
        // After the DBFileIndex's four queued side chunks (Objects /
        // Components / Edges LISTs + ComponentTypes MAPC) — inside them
        // would corrupt the FIRST index's own stream instead.
        chunks.insert(dbfile + 5, dup);
        let err = MaterialIndex::build(&assemble_synthetic_cdb(&chunks))
            .expect_err("a duplicate DBFileIndex must be rejected");
        assert!(
            matches!(at_the_index(err), Error::DuplicateDbFileIndex),
            "expected DuplicateDbFileIndex at the second index"
        );
    }

    /// #5320 — a stream instance without a Components row shifts the
    /// load-bearing join; every capture past the gap attributes materials
    /// to the wrong object. `build` must refuse rather than misattribute.
    #[test]
    fn build_rejects_a_row_instance_mismatch() {
        let (mut chunks, _) = mutable_chunks();
        // The trailing CTName instance duplicated: rows stay at 9, the
        // post-index instance stream grows to 10.
        let extra = chunks.last().expect("stream instances").clone();
        chunks.push(extra);
        let err = MaterialIndex::build(&assemble_synthetic_cdb(&chunks))
            .expect_err("an unlisted stream instance must break the join");
        assert!(
            matches!(err, Error::RowInstanceMismatch { rows: 9, instances: 10 }),
            "expected RowInstanceMismatch {{ rows: 9, instances: 10 }}, got {err:?}"
        );
    }

    /// #5320 — the DBFileIndex inline payload must end exactly at its
    /// last declared field, mirroring consume_object's trailing-bytes
    /// contract (stream_db_file_index had no such check).
    #[test]
    fn build_rejects_trailing_bytes_in_the_dbfile_index() {
        let (mut chunks, dbfile) = mutable_chunks();
        chunks[dbfile].1.push(0xAB);
        let err = MaterialIndex::build(&assemble_synthetic_cdb(&chunks))
            .expect_err("trailing bytes past the declared fields must be rejected");
        assert!(
            matches!(at_the_index(err), Error::ObjectTrailingBytes { leftover: 1 }),
            "expected ObjectTrailingBytes {{ leftover: 1 }} at the index"
        );
    }

    /// #7124 — the DBFileIndex's Objects / Components / Edges LIST chunks are
    /// held to the read path's guards: a payload that runs past its declared
    /// elements (trailing bytes, or a count lowered below what it holds) is
    /// an error, and an Objects table with no rows keys nothing, so it is the
    /// typed `NoKeyedObjects` rather than an `Ok` index every lookup misses.
    #[test]
    fn build_rejects_dbfile_index_lists_that_disagree_with_their_payload() {
        let (base, dbfile) = mutable_chunks();
        let lists = dbfile + 1..dbfile + 4;
        assert!(
            base[lists.clone()].iter().all(|(kind, _)| **kind == *b"LIST"),
            "Objects, Components and Edges follow the DBFileIndex"
        );
        for list in lists.clone() {
            let mut chunks = base.clone();
            chunks[list].1.extend_from_slice(&[0xAB; 8]);
            let err = MaterialIndex::build(&assemble_synthetic_cdb(&chunks))
                .expect_err("trailing bytes in a DBFileIndex LIST must be rejected");
            assert!(
                matches!(at_the_index(err), Error::ObjectTrailingBytes { leftover: 8 }),
                "LIST chunk {list}: expected ObjectTrailingBytes {{ leftover: 8 }} at the index"
            );
        }
        for list in lists {
            let mut chunks = base.clone();
            let count = i32::from_le_bytes(chunks[list].1[4..8].try_into().unwrap());
            if count == 0 {
                continue;
            }
            chunks[list].1[4..8].copy_from_slice(&(count - 1).to_le_bytes());
            let err = MaterialIndex::build(&assemble_synthetic_cdb(&chunks))
                .expect_err("a count below the elements a LIST holds must be rejected");
            assert!(
                matches!(at_the_index(err), Error::ObjectTrailingBytes { .. }),
                "LIST chunk {list}: expected ObjectTrailingBytes at the index"
            );
        }
        let mut chunks = base.clone();
        chunks[dbfile + 1].1.truncate(4);
        chunks[dbfile + 1].1.extend_from_slice(&0i32.to_le_bytes());
        let err = MaterialIndex::build(&assemble_synthetic_cdb(&chunks))
            .expect_err("an empty Objects table must not build an index that keys nothing");
        assert!(
            matches!(err, Error::NoKeyedObjects { rows: 0 }),
            "expected NoKeyedObjects {{ rows: 0 }}, got {err:?}"
        );
    }

    /// #7154 — a DBFileIndex whose class declares no `Objects` table keys no
    /// material path either, so it is the same typed error, not an `Ok` index
    /// every lookup misses. The class is made to declare none by renaming the
    /// field in the string table (same length, so every offset holds); its
    /// LIST chunk is then consumed as an unknown collection field.
    #[test]
    fn build_rejects_a_dbfile_index_that_declares_no_objects_table() {
        let (chunks, _) = mutable_chunks();
        let mut cdb = assemble_synthetic_cdb(&chunks);
        let name = b"Objects\0";
        let at: Vec<usize> = cdb.windows(name.len()).enumerate().filter(|(_, w)| w == name).map(|(i, _)| i).collect();
        assert_eq!(at.len(), 1, "the field name appears once, in the string table");
        assert!(MaterialIndex::build(&cdb).is_ok(), "the unrenamed fixture builds");
        cdb[at[0] + 6] = b'z';
        let err = MaterialIndex::build(&cdb).expect_err("an index with no Objects table keys nothing");
        assert!(
            matches!(err, Error::NoKeyedObjects { rows: 0 }),
            "expected NoKeyedObjects {{ rows: 0 }}, got {err:?}"
        );
    }

    /// #7132 — an error inside an ordinary stream instance names the
    /// instance's stream position and class, with the reader's error as its
    /// source; the layer object is the first instance after the DBFileIndex.
    #[test]
    fn an_instance_error_names_its_stream_position_and_class() {
        let (mut chunks, dbfile) = mutable_chunks();
        let layer = dbfile + 5;
        assert_eq!(*chunks[layer].0, *b"OBJT", "the layer object follows the index's side chunks");
        chunks[layer].1.push(0xAB);
        let err = MaterialIndex::build(&assemble_synthetic_cdb(&chunks))
            .expect_err("trailing bytes in an instance must be rejected");
        match &err {
            Error::AtInstance { index, class, source } => {
                assert_eq!((*index, class.as_str()), (1, "BSMaterial::LayerID"));
                assert!(matches!(**source, Error::ObjectTrailingBytes { leftover: 1 }), "{source:?}");
            }
            other => panic!("expected AtInstance, got {other:?}"),
        }
        assert!(err.to_string().starts_with("CDB stream instance 1 (BSMaterial::LayerID): "), "{err}");
    }

    /// #7174 — an `Objects` row whose key an earlier row took is counted (the later still
    /// wins), and an index with no component rows and no instances after it is refused instead
    /// of passing the row/instance join at 0 == 0.
    #[test]
    fn colliding_keys_are_counted_and_an_index_without_component_rows_is_refused() {
        let (base, dbfile) = mutable_chunks();
        assert_eq!(MaterialIndex::build(&assemble_synthetic_cdb(&base)).unwrap().key_collisions(), 0);
        let mut chunks = base.clone();
        let objects = &mut chunks[dbfile + 1].1;
        assert_eq!(i32::from_le_bytes(objects[4..8].try_into().unwrap()), 1, "one Objects row");
        let row = objects[8..].to_vec();
        objects.extend_from_slice(&row);
        objects[4..8].copy_from_slice(&2i32.to_le_bytes());
        let index = MaterialIndex::build(&assemble_synthetic_cdb(&chunks)).expect("a duplicated row still builds");
        assert_eq!((index.material_count(), index.key_collisions()), (1, 1));
        // Components emptied, and the instances after the index removed with them.
        let mut chunks = base.clone();
        chunks[dbfile + 2].1.truncate(4);
        chunks[dbfile + 2].1.extend_from_slice(&0i32.to_le_bytes());
        chunks.truncate(dbfile + 5);
        let err = MaterialIndex::build(&assemble_synthetic_cdb(&chunks)).expect_err("no component rows");
        assert!(matches!(err, Error::NoComponentRows), "expected NoComponentRows, got {err:?}");
    }

    /// #7175 — an error inside the DBFileIndex's own stream (here an `Objects` row cut short)
    /// names the index's stream position and class, as every other instance's does; the index's
    /// whole-index verdicts (`NoKeyedObjects`, `UnsupportedDbFileIndexChunk`) stay as they are.
    #[test]
    fn an_error_inside_the_dbfile_index_names_where_it_is() {
        let (mut chunks, dbfile) = mutable_chunks();
        let objects = &mut chunks[dbfile + 1].1;
        objects.truncate(objects.len() - 4);
        let err = MaterialIndex::build(&assemble_synthetic_cdb(&chunks)).expect_err("a cut Objects row");
        let message = err.to_string();
        assert!(message.starts_with("CDB stream instance 0 (BSComponentDB2::DBFileIndex): "), "{message}");
        assert!(!matches!(at_the_index(err), Error::AtInstance { .. }), "wrapped once");
        let mut chunks = mutable_chunks().0;
        chunks[dbfile].0 = b"DIFF";
        let err = MaterialIndex::build(&assemble_synthetic_cdb(&chunks)).expect_err("a DIFF index");
        assert!(matches!(err, Error::UnsupportedDbFileIndexChunk { .. }), "a whole-index verdict stays bare: {err:?}");
    }

    /// #7161 — an instance whose class reference is outside the class table
    /// is named by its stream position too, its class marked unreadable.
    #[test]
    fn an_instance_whose_class_cannot_be_read_names_its_stream_position() {
        let (mut chunks, dbfile) = mutable_chunks();
        let layer = dbfile + 5;
        assert_eq!(*chunks[layer].0, *b"OBJT", "the layer object follows the index's side chunks");
        chunks[layer].1[..4].copy_from_slice(&0x7fff_fff0i32.to_le_bytes());
        let err = MaterialIndex::build(&assemble_synthetic_cdb(&chunks))
            .expect_err("an instance of an undeclared class must be rejected");
        match &err {
            Error::AtInstance { index, class, source } => {
                assert_eq!((*index, class.as_str()), (1, "<unreadable>"));
                assert!(matches!(**source, Error::UnknownTypeRef { id: 0x7fff_fff0 }), "{source:?}");
            }
            other => panic!("expected AtInstance, got {other:?}"),
        }
    }

    /// #5320 — a DIFF-shaped DBFileIndex was "supported" but misread (its
    /// inline fields were consumed in offset order, not diff field-index
    /// order); it must now be a loud typed error.
    #[test]
    fn build_rejects_a_diff_shaped_dbfile_index() {
        let (mut chunks, dbfile) = mutable_chunks();
        chunks[dbfile].0 = b"DIFF";
        let err = MaterialIndex::build(&assemble_synthetic_cdb(&chunks))
            .expect_err("a DIFF-shaped DBFileIndex must be rejected");
        assert!(
            matches!(
                err,
                Error::UnsupportedDbFileIndexChunk {
                    kind: ChunkType::Diff
                }
            ),
            "expected UnsupportedDbFileIndexChunk {{ Diff }}, got {err:?}"
        );
    }

    #[test]
    fn index_builds_and_resolves_the_full_join_chain() {
        let cdb = synthetic_material_cdb_with_effect_settings();
        let index = MaterialIndex::build(&cdb).expect("synthetic CDB indexes");
        assert_eq!(index.material_count(), 1, "one keyed material object");

        let mat = index
            .lookup("Materials\\Test\\Widget.mat")
            .expect("path resolves through the CRC key + PersistentID join");
        let slot = |s: u8| {
            mat.textures
                .iter()
                .find(|(k, _)| *k == s)
                .map(|(_, p)| p.clone())
        };
        assert_eq!(slot(SLOT_COLOR).as_deref(), Some("Data\\Textures\\widget_color.DDS"));
        assert_eq!(slot(SLOT_NORMAL).as_deref(), Some("Data\\Textures\\widget_normal.DDS"));
        assert_eq!(slot(SLOT_ROUGHNESS).as_deref(), Some("Data\\Textures\\widget_rough.DDS"));
        // #5190 — per-slot replacements, keyed by the texture-set
        // Components.Index: the fixture carries slot 0 (colour) and slot 1
        // (normal).
        assert_eq!(
            mat.flat_color_slots,
            vec![
                (SLOT_COLOR, [0.25, 0.5, 0.75, 1.0]),
                (SLOT_NORMAL, [0.1, 0.2, 0.3, 1.0]),
            ],
            "enabled TextureReplacements land per slot, not slot-agnostically"
        );
        // #5277 — the Effect-side authored blend state rides the same
        // layer-material settings pass as IsGlass.
        assert_eq!(mat.is_glass, Some(true));
        assert_eq!(mat.blending_mode.as_deref(), Some("AlphaBlend"));
        // #5283 — the nested EmittanceSettings capture.
        assert_eq!(mat.emissive_enabled, Some(true));
        assert_eq!(mat.emissive_tint, Some([1.0, 0.8, 0.6]));
        assert_eq!(mat.luminous_emittance, Some(432.0));
        // #5673 — the nested TranslucencySettings capture: the arm keys
        // on the `…Component` class, so the component's inline `Settings`
        // actually resolves (pre-fix this arm never fired and both
        // fields stayed `None`).
        assert_eq!(mat.use_sss, Some(true));
        assert_eq!(mat.transmissive_scale, Some(1.5));
    }

    #[test]
    fn lookup_misses_return_none() {
        let cdb = synthetic_material_cdb();
        let index = MaterialIndex::build(&cdb).unwrap();
        assert!(index.lookup("materials\\test\\absent.mat").is_none());
        assert!(index.lookup("materials\\other\\widget.mat").is_none());
    }

    /// #5672 — the three formerly-silent degradations now warn while
    /// keeping the decode `Ok`: an `Objects` row whose `Parent` shape
    /// drifted off `{ Value: u32 }` (the fixture's `ObjectInfo.Parent`
    /// is redeclared as a plain u32 by hand — the row still keys, the
    /// edge drops), a `Parent` chain one link past `MAX_PARENT_DEPTH`,
    /// and a cycle that does not pass through the start. The
    /// depth/cycle legs also pin the walk's reach: the ancestor at the
    /// cap contributes, the one past it does not.
    #[test]
    fn degraded_objects_rows_and_parent_walks_warn_instead_of_truncating_silently() {
        // The binary's other tests warn too (`lookup_terminates_on_a_
        // parent_cycle` deliberately builds the very cycle this warns
        // about) and threads interleave, so assert on captured message
        // CONTENT, never on a global count.
        static MSGS: std::sync::Mutex<Vec<String>> = std::sync::Mutex::new(Vec::new());
        struct SfWarnCollector;
        impl log::Log for SfWarnCollector {
            fn enabled(&self, _metadata: &log::Metadata) -> bool {
                true
            }
            fn log(&self, record: &log::Record) {
                let message = format!("{}", record.args());
                if message.starts_with("sfmaterial:") {
                    MSGS.lock().unwrap().push(message);
                }
            }
            fn flush(&self) {}
        }
        static LOGGER: SfWarnCollector = SfWarnCollector;
        let _ = log::set_logger(&LOGGER);
        log::set_max_level(log::LevelFilter::Warn);
        let saw = |needle: &str| MSGS.lock().unwrap().iter().any(|m| m.contains(needle));

        // 1) Parent shape drift: chunks[2..] are the CLAS chunks in
        // class order and ObjectInfo is the fourth class; its field 2
        // (Parent, at payload byte 12 + 2*12 + 4) is re-typed from the
        // ID class to a plain u32 — same byte width, wrong shape.
        let mut chunks = synthetic_cdb_chunks_with("Data\\Textures\\widget_color.DDS", true);
        let objectinfo_clas = &mut chunks[5].1;
        objectinfo_clas[40..44].copy_from_slice(&T_U32.to_le_bytes());
        let drifted = MaterialIndex::build(&assemble_synthetic_cdb(&chunks))
            .expect("a drifted Parent shape degrades, it does not fail");
        assert!(
            saw("1 Parent edge(s) dropped"),
            "the Parent shape drift warns: {:?}",
            MSGS.lock().unwrap()
        );
        assert!(
            drifted.parents.is_empty(),
            "the drifted edge is dropped, not guessed at"
        );

        // 2) The walk: a hand-built index — obj 0 chained 66 ancestors
        // deep (past the cap), with the at-cap ancestor carrying param slot
        // 7 and the one past it slot 8.
        let mut index = MaterialIndex::default();
        for i in 0..=65u32 {
            index.parents.insert(i, i + 1);
        }
        index.param_floats.insert(64, vec![(7, 1.0)]);
        index.param_floats.insert(65, vec![(8, 2.0)]);
        let mut out = CdbMaterial::default();
        index.collect_settings(0, &mut out);
        assert!(
            out.param_floats.iter().any(|(slot, _)| *slot == 7),
            "the ancestor at the cap still contributes"
        );
        assert!(
            !out.param_floats.iter().any(|(slot, _)| *slot == 8),
            "the ancestor past the cap does not"
        );
        // #5900 — the over-deep chain is reported by the build-time census
        // (objects 0 and 1 have 66 and 65 ancestors), not by each walk.
        assert_eq!(
            index.parent_graph_defects(),
            ParentGraphDefects {
                cycles: 0,
                cyclic: 0,
                over_deep: 2
            }
        );

        // 3) A cycle that never passes back through the start: the
        // revisit ends the walk after every ancestor contributed.
        let mut index = MaterialIndex::default();
        index.parents.insert(100, 101);
        index.parents.insert(101, 102);
        index.parents.insert(102, 101);
        index.param_floats.insert(102, vec![(9, 3.0)]);
        let mut out = CdbMaterial::default();
        index.collect_settings(100, &mut out);
        assert!(
            out.param_floats.iter().any(|(slot, _)| *slot == 9),
            "the pre-revisit ancestors still contribute"
        );
        assert_eq!(
            index.parent_graph_defects(),
            ParentGraphDefects {
                cycles: 1,
                cyclic: 3,
                over_deep: 0
            }
        );

        // 4) #5899 — `PersistentID.Dir` re-typed from u32 to a Float of the
        // same width (chunks[3] is BSResource::ID; field 0's type ref sits
        // at payload byte 12 + 4). Every row unkeys, so the build is a typed
        // error instead of an `Ok` with no keyed objects, and it warns.
        let mut chunks = synthetic_cdb_chunks("Data\\Textures\\widget_color.DDS");
        chunks[3].1[16..20].copy_from_slice(&T_FLOAT.to_le_bytes());
        let err = MaterialIndex::build(&assemble_synthetic_cdb(&chunks))
            .expect_err("a PersistentID that keys no row must not build an empty index");
        assert!(
            matches!(err, Error::NoKeyedObjects { rows: 1 }),
            "expected NoKeyedObjects {{ rows: 1 }}, got {err:?}"
        );
        assert!(
            saw("1 PersistentID key(s) dropped"),
            "the PersistentID shape drift warns: {:?}",
            MSGS.lock().unwrap()
        );
    }

    /// #5900 — a cycle back through the start (`A -> B -> A`, the self-loop
    /// `A -> A`) is the same corrupt graph as one that is not, and the
    /// census counts it; the walk still visits each node once. Clean
    /// chains and tails into nothing report no defects.
    #[test]
    fn parent_census_counts_start_cycles_and_tails_and_ignores_clean_chains() {
        let mut index = MaterialIndex::default();
        index.parents.insert(1, 2);
        index.parents.insert(2, 1); // 1 -> 2 -> 1
        index.parents.insert(3, 3); // self-loop
        index.parents.insert(4, 1); // a tail into the first cycle
        index.parents.insert(5, 6); // clean: 5 -> 6 -> 7 (7 has no parent)
        index.parents.insert(6, 7);
        index.param_floats.insert(2, vec![(1, 1.0)]);
        let mut out = CdbMaterial::default();
        index.collect_settings(1, &mut out);
        assert_eq!(out.param_floats, vec![(1, 1.0)], "the cycle member contributes once");
        assert_eq!(
            index.parent_graph_defects(),
            ParentGraphDefects {
                cycles: 2,
                cyclic: 4,
                over_deep: 0
            }
        );

        let mut clean = MaterialIndex::default();
        for i in 0..MAX_PARENT_DEPTH as u32 {
            clean.parents.insert(i, i + 1);
        }
        assert_eq!(clean.parent_graph_defects(), ParentGraphDefects::default());
    }

    /// Root 1 → layer 0 (replacement only for roughness) and layer 1
    /// (texture only for roughness), the split SMM-SRC-010 forbids merging.
    fn split_layer_index() -> MaterialIndex {
        let mut idx = MaterialIndex::default();
        idx.objects_by_key.insert(material_key("materials\\split.mat"), 1);
        idx.child_refs.insert(1, vec![(RefKind::Layer, 21, 1), (RefKind::Layer, 20, 0)]);
        idx.child_refs.insert(20, vec![(RefKind::Material, 30, 0)]);
        idx.child_refs.insert(21, vec![(RefKind::Material, 31, 0)]);
        idx.child_refs.insert(30, vec![(RefKind::TextureSet, 40, 0)]);
        idx.child_refs.insert(31, vec![(RefKind::TextureSet, 41, 0)]);
        idx.flat_colors.insert(40, vec![(SLOT_ROUGHNESS, [0.25, 0.0, 0.0, 1.0], Some(true))]);
        idx.textures.insert(41, vec![(SLOT_ROUGHNESS, "one_rough.dds".to_string())]);
        idx
    }

    #[test]
    fn layered_keeps_each_layer_apart_while_lookup_mixes_them() {
        let idx = split_layer_index();
        let merged = idx.lookup("materials\\split.mat").expect("resolves");
        assert_eq!(merged.textures, vec![(SLOT_ROUGHNESS, "one_rough.dds".to_string())]);
        assert_eq!(merged.flat_color_slots.len(), 1, "from the other layer");

        let layered = idx.layered("materials\\split.mat").expect("resolves");
        let numbers: Vec<u8> = layered.layers.iter().map(|(n, _)| *n).collect();
        assert_eq!(numbers, vec![0, 1]);
        let (number, set) = layered.first_supplying(SLOT_ROUGHNESS).expect("supplied");
        assert_eq!(number, Some(0));
        assert_eq!(set.texture(SLOT_ROUGHNESS), None);
        assert_eq!(set.replacement(SLOT_ROUGHNESS), Some([0.25, 0.0, 0.0, 1.0]));
        assert!(layered.first_supplying(SLOT_METALNESS).is_none());
    }

    /// SMM-SRC-010: two layers that each supply half of a slot. The first one
    /// supplying either half is the only source; the colour slot keeps the
    /// independent first-wins merge.
    #[test]
    fn a_slots_texture_and_replacement_come_from_one_layer() {
        use super::test_support::{layered_index, LayeredCase};
        let idx = layered_index(&[LayeredCase {
            path: "materials\\halves.mat",
            root_set: &[],
            layers: &[
                &[
                    (SLOT_ROUGHNESS, None, Some(0.25)),
                    (SLOT_METALNESS, Some("zero_metal.dds"), None),
                    (SLOT_AMBIENT_OCCLUSION, Some("zero_ao.dds"), None),
                    (SLOT_COLOR, None, Some(0.5)),
                ],
                &[
                    (SLOT_ROUGHNESS, Some("one_rough.dds"), None),
                    (SLOT_METALNESS, None, Some(1.0)),
                    (SLOT_AMBIENT_OCCLUSION, None, Some(0.5)),
                    (SLOT_COLOR, Some("one_color.dds"), None),
                ],
            ],
        }]);
        let found = idx.lookup("materials\\halves.mat").expect("resolves");
        let chosen = &found.one_layer;
        assert_eq!(chosen.texture(SLOT_ROUGHNESS), None);
        assert_eq!(chosen.replacement(SLOT_ROUGHNESS), Some([0.25, 0.25, 0.25, 1.0]));
        assert_eq!(chosen.texture(SLOT_METALNESS), Some("zero_metal.dds"));
        assert_eq!(chosen.replacement(SLOT_METALNESS), None);
        // Occlusion (#7423): the later layer's replacement is not combined with
        // the earlier layer's texture.
        assert_eq!(chosen.texture(SLOT_AMBIENT_OCCLUSION), Some("zero_ao.dds"));
        assert_eq!(chosen.replacement(SLOT_AMBIENT_OCCLUSION), None);
        // Only the one-layer slots are in it.
        assert_eq!(chosen.texture(SLOT_COLOR), None);
        assert_eq!(found.textures.iter().find(|(s, _)| *s == SLOT_COLOR),
            Some(&(SLOT_COLOR, "one_color.dds".to_string())));
        assert!(found.flat_color_slots.iter().any(|(s, _)| *s == SLOT_COLOR));
    }

    /// The root-named set is checked before the layers, and a later layer
    /// supplies a slot no earlier one does. An empty path supplies nothing.
    #[test]
    fn the_one_layer_is_the_first_supplying_in_order() {
        use super::test_support::{layered_index, LayeredCase};
        let idx = layered_index(&[LayeredCase {
            path: "materials\\order.mat",
            root_set: &[(SLOT_ROUGHNESS, None, Some(0.75))],
            layers: &[
                &[(SLOT_ROUGHNESS, Some("zero_rough.dds"), None), (SLOT_METALNESS, Some(""), None)],
                &[(SLOT_METALNESS, Some("one_metal.dds"), None)],
            ],
        }]);
        let chosen = idx.lookup("materials\\order.mat").expect("resolves").one_layer;
        assert_eq!(chosen.texture(SLOT_ROUGHNESS), None);
        assert_eq!(chosen.replacement(SLOT_ROUGHNESS), Some([0.75, 0.75, 0.75, 1.0]));
        assert_eq!(chosen.texture(SLOT_METALNESS), Some("one_metal.dds"));
    }

    /// SMM-OPA-005: texture and replacement come from the named layer only.
    #[test]
    fn lookup_takes_opacity_from_the_named_layer_alone() {
        let mut idx = split_layer_index();
        idx.textures.insert(40, vec![(SLOT_OPACITY, "zero_opacity.dds".to_string())]);
        idx.flat_colors.insert(41, vec![(SLOT_OPACITY, [0.5, 0.5, 0.5, 1.0], Some(true))]);
        // Unauthored: layer 0.
        let opacity = idx.lookup("materials\\split.mat").expect("resolves").opacity_layer;
        let layer = opacity.expect("layer 0 exists");
        assert_eq!(layer.texture(SLOT_OPACITY), Some("zero_opacity.dds"));
        assert_eq!(layer.replacement(SLOT_OPACITY), None);

        for (name, replacement) in
            [("MATERIAL_LAYER_1", Some([0.5, 0.5, 0.5, 1.0])), ("MATERIAL_LAYER_4", None)]
        {
            idx.opacity_source_layers.insert(1, name.to_string());
            let found = idx.lookup("materials\\split.mat").expect("resolves");
            assert_eq!(found.opacity_source_layer.as_deref(), Some(name));
            let layer = found.opacity_layer;
            assert_eq!(layer.is_some(), replacement.is_some(), "{name}");
            assert_eq!(layer.and_then(|l| l.replacement(SLOT_OPACITY)), replacement);
        }
        assert_eq!(opacity_layer_of(Some("Layer 1"), idx.layer_slot_sets(1)), None);
    }

    /// An authored empty path is no texture: the layer supplies the slot only
    /// through its replacement.
    #[test]
    fn an_empty_texture_path_is_no_texture() {
        let mut set = CdbSlotSet {
            textures: vec![(SLOT_OPACITY, String::new())],
            flat_color_slots: Vec::new(),
        };
        assert_eq!(set.texture(SLOT_OPACITY), None);
        assert!(!set.supplies(SLOT_OPACITY));
        set.flat_color_slots.push((SLOT_OPACITY, [1.0; 4]));
        assert!(set.supplies(SLOT_OPACITY));
    }

    #[test]
    fn a_root_named_set_comes_before_the_numbered_layers() {
        let mut idx = split_layer_index();
        idx.child_refs.get_mut(&1).expect("root").push((RefKind::TextureSet, 42, 0));
        idx.textures.insert(42, vec![(SLOT_ROUGHNESS, "root_rough.dds".to_string())]);
        let layered = idx.layered("materials\\split.mat").expect("resolves");
        let (number, set) = layered.first_supplying(SLOT_ROUGHNESS).expect("supplied");
        assert_eq!((number, set.texture(SLOT_ROUGHNESS)), (None, Some("root_rough.dds")));
    }

    #[test]
    fn layered_reads_opacity_layer_and_route_down_the_parent_chain() {
        let mut idx = split_layer_index();
        idx.parents.insert(1, 2);
        idx.rows = vec![Row { object: 2, index: 0 }, Row { object: 2, index: 0 }];
        let object = |name: &str, value: &str| {
            Value::Object(crate::value::ObjectInstance {
                class_name: String::new(),
                type_id: 0,
                fields: [(name.to_string(), Value::String(value.to_string()))]
                    .into_iter()
                    .collect(),
            })
        };
        idx.capture_instance(
            0,
            "BSMaterial::AlphaSettingsComponent",
            &object("OpacitySourceLayer", "MATERIAL_LAYER_1"),
        );
        idx.capture_instance(1, "BSMaterial::ShaderRouteComponent", &object("Route", "Effect"));
        let layered = idx.layered("materials\\split.mat").expect("resolves");
        assert_eq!(layered.opacity_source_layer.as_deref(), Some("MATERIAL_LAYER_1"));
        assert_eq!(layered.shader_route.as_deref(), Some("Effect"));
        assert!(!layered.has_effect_settings);
        assert_eq!(material_layer_number("MATERIAL_LAYER_1"), Some(1));
        assert_eq!(material_layer_number("Layer 1"), None);
    }

    #[test]
    fn material_key_normalises_paths() {
        // Same key across case, separators, data\ prefix, and the
        // extension the reference happens to carry (.bgsm/.mat both key
        // on the stem — the CDB's ext column is always "mat").
        let a = material_key("Materials\\Test\\Widget.mat");
        assert_eq!(a, material_key("materials/test/widget.mat"));
        assert_eq!(a, material_key("Data\\Materials\\TEST\\Widget.BGSM"));
        assert_eq!(a, material_key("materials\\test\\widget"));
        // A different directory or stem is a different key.
        assert_ne!(a, material_key("materials\\other\\widget.mat"));
        assert_ne!(a, material_key("materials\\test\\gadget.mat"));
    }
}
