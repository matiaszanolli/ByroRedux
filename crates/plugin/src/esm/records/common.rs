//! Shared sub-record helpers used by every record-type parser.
//!
//! Each parser in `records/` consumes a `&[SubRecord]` slice and walks it
//! to extract the fields it cares about. These helpers cover the patterns
//! that show up in every record: null-terminated strings, full-name lookups,
//! model paths, primitive reads at known offsets.

use crate::esm::reader::{FormIdRemap, GameKind, SubRecord};
use crate::esm::strings_table::StringTableSet;
use std::cell::{Cell, RefCell};
use std::rc::Rc;

thread_local! {
    /// Tracks whether the plugin currently being parsed set the
    /// TES4 `Localized` flag (bit `0x80`). Set by
    /// `records::parse_esm_with_load_order` at the start of a parse
    /// pass and cleared at the end. Consulted by
    /// [`read_lstring_or_zstring`] when decoding FULL / DESC /
    /// similar lstring-bearing sub-records. See audit S6-03 / #348.
    static CURRENT_PLUGIN_LOCALIZED: Cell<bool> = const { Cell::new(false) };

    /// Active `.STRINGS`/`.DLSTRINGS`/`.ILSTRINGS` companion tables for
    /// the plugin currently being parsed. `None` means no table was
    /// provided (or the plugin is not localized). Set/restored by
    /// [`StringsTableGuard`] — the RAII pattern keeps nested parses
    /// correctly stacked. Consulted by [`read_lstring_or_zstring`]
    /// when resolving a 4-byte lstring index. See #989.
    static CURRENT_STRINGS_TABLE: RefCell<Option<Rc<StringTableSet>>> =
        const { RefCell::new(None) };

    /// The detected game of the plugin currently being walked, for the
    /// shared decoders that have no `game` parameter but whose field
    /// semantics split by game (the CTDA FormID-parameter remap, #7109).
    /// Set/restored by [`PluginGameGuard`]; `None` outside a walk.
    static CURRENT_PLUGIN_GAME: Cell<Option<GameKind>> = const { Cell::new(None) };
}

/// The game [`PluginGameGuard`] installed for the walk on this thread, if any.
pub fn current_plugin_game() -> Option<GameKind> {
    CURRENT_PLUGIN_GAME.with(|g| g.get())
}

/// RAII guard that records the walked plugin's game in the thread-local for
/// the duration of a parse scope and restores the previous value on drop,
/// like [`LocalizedPluginGuard`]; installed on the walking thread, so the
/// parallel load-order walk sees each plugin's own game.
pub struct PluginGameGuard {
    prev: Option<GameKind>,
}

impl PluginGameGuard {
    pub fn new(game: GameKind) -> Self {
        let prev = current_plugin_game();
        CURRENT_PLUGIN_GAME.with(|g| g.set(Some(game)));
        Self { prev }
    }
}

impl Drop for PluginGameGuard {
    fn drop(&mut self) {
        CURRENT_PLUGIN_GAME.with(|g| g.set(self.prev));
    }
}

/// Set the thread-local "this plugin uses lstring indirection" flag.
/// Prefer [`LocalizedPluginGuard`] over manual set/clear pairs — the
/// guard restores the previous value on drop (including unwind), so
/// a panic inside a parse pass can't leave the flag in an undefined
/// state for subsequent parses on the same thread. See audit S6-03 /
/// #348 / #624.
pub fn set_localized_plugin(flag: bool) {
    CURRENT_PLUGIN_LOCALIZED.with(|f| f.set(flag));
}

/// Read the thread-local localization flag. Exposed for unit tests
/// and defensive record parsers that want to branch on it.
pub fn is_localized_plugin() -> bool {
    CURRENT_PLUGIN_LOCALIZED.with(|f| f.get())
}

/// RAII guard that sets the localization flag for the duration of a
/// scope and restores the previous value on drop.
///
/// Replaces manual `set_localized_plugin(true)` / `set_localized_plugin(false)`
/// pairs across `parse_esm_with_load_order` (#348). Two failure modes
/// the guard closes (#624 / SK-D6-NEW-01):
///
///   1. **Panic inside parse**. A malformed record that triggers a
///      panic mid-walk used to leave the thread-local set to the last
///      plugin's `Localized` flag forever. The next parse on this
///      thread would inherit it and read FULL/DESC of a non-localized
///      FNV plugin through the lstring branch, returning
///      `<lstring 0x…>` placeholders instead of authored strings.
///
///   2. **Overlapping parses on the same thread**. Walking two ESMs
///      via `parse_esm` calls nested inside one another (e.g. a
///      master + DLC chain that re-enters the parser) clobbered the
///      outer parse's flag. The guard restores the prior value on
///      drop so nested calls are correctly stacked.
///
/// Use as `let _guard = LocalizedPluginGuard::new(localized);` at the
/// start of a parse function; let the binding fall out of scope at
/// the end (or on early-return / panic).
pub struct LocalizedPluginGuard {
    prev: bool,
}

impl LocalizedPluginGuard {
    /// Set the flag to `localized` for the duration of `self`'s scope.
    /// Captures the previous value so `Drop` can restore it.
    pub fn new(localized: bool) -> Self {
        let prev = is_localized_plugin();
        set_localized_plugin(localized);
        Self { prev }
    }
}

impl Drop for LocalizedPluginGuard {
    fn drop(&mut self) {
        set_localized_plugin(self.prev);
    }
}

/// RAII guard that installs a [`StringTableSet`] into the thread-local for
/// the duration of a parse scope and restores the previous value on drop.
///
/// Mirrors [`LocalizedPluginGuard`] — nested parses correctly stack because
/// each guard captures and restores the prior value. Panics inside the parse
/// also restore correctly.
///
/// Typical usage (`text`, not `ignore` — undefined locals, see #3348):
/// ```text
/// let tables = StringTableSet::load(plugin_path, "english");
/// let _strings_guard = StringsTableGuard::new(tables);
/// let index = parse_esm_with_load_order(bytes, remap)?;
/// ```
pub struct StringsTableGuard {
    prev: Option<Rc<StringTableSet>>,
}

impl StringsTableGuard {
    /// Install `table` as the active string tables for this thread.
    /// The previous value is captured and will be restored on [`Drop`].
    pub fn new(table: StringTableSet) -> Self {
        let prev = CURRENT_STRINGS_TABLE.with(|t| t.borrow().clone());
        CURRENT_STRINGS_TABLE.with(|t| *t.borrow_mut() = Some(Rc::new(table)));
        Self { prev }
    }
}

impl Drop for StringsTableGuard {
    fn drop(&mut self) {
        CURRENT_STRINGS_TABLE.with(|t| *t.borrow_mut() = self.prev.take());
    }
}

/// Resolve an lstring id against the active strings table, reading `file` first
/// ([`StringTableSet::resolve_in`], #6798).
pub fn resolve_lstring_in(file: crate::esm::StringsFile, id: u32) -> Option<String> {
    CURRENT_STRINGS_TABLE.with(|t| {
        t.borrow()
            .as_ref()
            .and_then(|set| set.resolve_in(file, id))
            .map(str::to_owned)
    })
}

/// Read a null-terminated ASCII string from a sub-record's data buffer.
/// Trailing bytes after the first NUL are ignored. Returns `String::new()`
/// for empty buffers.
pub fn read_zstring(data: &[u8]) -> String {
    let end = data.iter().position(|&b| b == 0).unwrap_or(data.len());
    String::from_utf8_lossy(&data[..end]).to_string()
}

/// Decode a MODL-style mesh-path z-string, validating that it is a real
/// path rather than a non-string value mis-read into the path slot.
///
/// A mesh path is printable ASCII (`meshes\...\foo.nif`); it can never
/// contain an ASCII control byte (`0x00`-`0x1F` or `0x7F`). When one is
/// present, the field was a 4-byte non-string value — e.g. a FormID-shaped
/// `u32` — read as a path: #1620 saw Skyrim REFR base records yield
/// `meshes\-e\x03` (the little-endian bytes of `0x0003652D`) and
/// `meshes\j.\x01` (`0x00012E6A`), the classic read-a-u32-as-a-string
/// signature. The engine logged ZERO warnings — only the negative-cache
/// dump exposed it.
///
/// Returns `Ok(path)` for a clean (possibly empty) path, or `Err(bad)`
/// carrying the corrupt decode so the caller can warn with record context
/// and treat the record as model-less, keeping the garbage key out of the
/// mesh cache. The root cause of *why* a given base record carries a 4-byte
/// MODL is content-specific (needs the plugin bytes to byte-trace); this
/// guard makes the corruption loud and harmless wherever it originates.
pub fn read_mesh_path(data: &[u8]) -> Result<String, String> {
    let s = read_zstring(data);
    if s.bytes().any(|b| b.is_ascii_control()) {
        Err(s)
    } else {
        Ok(s)
    }
}

/// Decode an lstring-bearing sub-record payload.
///
/// When the current plugin is localized (`FileHeader.localized == true`,
/// stashed in the thread-local above) and the payload is exactly 4
/// bytes, interpret those bytes as a little-endian u32 lstring-table
/// index and return `"<lstring 0xNNNNNNNN>"` so downstream callers
/// that naively `.as_str()` the field see a stable placeholder
/// instead of 3-character UTF-8 garbage.
///
/// Otherwise delegates to [`read_zstring`] — every non-localized
/// plugin and every non-4-byte payload reads as the usual inline
/// z-string.
///
/// Used at FULL / DESC / RNAM / CNAM / NAM1 / ITXT / EPF2 / MICO /
/// SHRT / DESC sites throughout `records/*` to close the gap where
/// Skyrim.esm's `u32 0x00012345` was interpreted as the 3-character
/// cstring `"E#\x01"` — corrupting every item / NPC / faction name.
/// Phase 2 (the real `.STRINGS` loader that turns the placeholder
/// into the authored English / language-pack string) is tracked as
/// a follow-up. See audit S6-03 / #348.
///
/// A localized id resolves `.STRINGS` first; a field that xEdit reads from
/// another file goes through [`read_lstring_field`] instead (#6798).
pub fn read_lstring_or_zstring(data: &[u8]) -> String {
    read_lstring_in(crate::esm::StringsFile::Strings, data)
}

/// [`read_lstring_or_zstring`] for sub-record `sub` of a `record` record: a
/// localized id resolves from the companion file that field belongs to
/// ([`crate::esm::StringsFile::for_field`]). The files are separate id
/// namespaces, so `PERK` `DESC` 148 and `CELL` `FULL` 148 are different
/// strings (#6798).
pub fn read_lstring_field(record: &[u8; 4], sub: &[u8; 4], data: &[u8]) -> String {
    read_lstring_in(crate::esm::StringsFile::for_field(record, sub), data)
}

/// Whether `text` is the placeholder [`read_lstring_or_zstring`] leaves for a
/// localized id no installed table resolves.
pub fn is_unresolved_lstring(text: &str) -> bool {
    text.starts_with("<lstring ") && text.ends_with('>')
}

fn read_lstring_in(file: crate::esm::StringsFile, data: &[u8]) -> String {
    if is_localized_plugin() && data.len() == std::mem::size_of::<u32>() {
        let id = u32::from_le_bytes([data[0], data[1], data[2], data[3]]);
        // #4072 (ESM-2026-09-09-D6-07) — id 0 is the authored "no string"
        // convention (mirrors `remap_fid`'s `raw == 0` null convention
        // below), never a real table entry: `skyrim_english`/`fallout4_en`
        // both start at id `0x1`. Without this guard, resolving id 0
        // always misses and synthesizes the placeholder `<lstring
        // 0x00000000>` — indistinguishable from a genuine unresolved id,
        // and it poisons every `.is_empty()` check downstream (a
        // description field the plugin says is empty reads as non-empty
        // placeholder text instead).
        if id == 0 {
            return String::new();
        }
        // Resolve against the active StringTableSet first (#989).
        // Falls back to the placeholder when no table is installed or
        // the ID is absent from all three companion files.
        return resolve_lstring_in(file, id).unwrap_or_else(|| format!("<lstring 0x{:08X}>", id));
    }
    read_zstring(data)
}

/// Remap a raw plugin-local FormID into global space, leaving `0` (no
/// FormID / null ref) untouched.
///
/// **Every embedded FormID a record parser reads must go through this.**
/// `EsmReader::read_record_header` remaps each record's own FormID, so
/// `EsmIndex`'s maps are keyed in global space; a sub-record reference
/// left raw therefore misses every lookup the moment the remap is
/// non-identity — which it is for the second and later plugin of any
/// multi-master load order, and for every ESL by construction. #3314 made
/// this structural for the `cell/` tier by making the remap a required
/// parameter of its `read_form_id`; #3400 / #3401 finished the sweep on
/// the `records/` tier, where five separate copies of this function had
/// grown up (`actor/mod.rs`, `container.rs`, `misc/pack.rs`,
/// `misc/water.rs`, `outfit.rs`) and a dozen sites read FormIDs raw.
pub fn remap_fid(raw: u32, remap: &Option<FormIdRemap>) -> u32 {
    if raw == 0 {
        return 0;
    }
    remap.as_ref().map_or(raw, |r| r.remap(raw))
}

/// `remap_fid` for xEdit fields typed `wbFormIDCk(…, [TYPE, FFFF])`: the
/// `FFFF` is the authored "none" sentinel, and vanilla authors it heavily
/// (45% of FO4's TRDA emotion rows). Its mod-index byte is 255, so on any
/// multi-master load it lands in `FormIdRemap::remap`'s out-of-range warn
/// arm — one false warning per row, burying the genuinely-malformed case
/// that arm exists to catch. The sentinel (like 0) bypasses the remap and
/// round-trips unchanged; every other value remaps. #4172 fixed the MGEF
/// `associated_item` site inline; #5075 made this the shared form so the
/// family stops growing copies.
pub fn remap_fid_or_sentinel(raw: u32, remap: &Option<FormIdRemap>) -> u32 {
    if raw == 0 || raw == 0xFFFF_FFFF {
        return raw;
    }
    remap.as_ref().map_or(raw, |r| r.remap(raw))
}

/// `remap_fid` for the `EFID` effect chain opener, which is a FormID-shaped
/// MGEF cross-reference on every game except Oblivion — there it is
/// `wbInteger('Magic Effect Name', itU32, wbChar4)` (xEdit
/// `wbDefinitionsTES4.pas:1499`), a 4-char effect code like `b"FIDG"`
/// resolved through `EsmIndex::magic_effects_by_code`, not a FormID.
/// Remapping it reads its ASCII high byte (0x41–0x5A) as a mod index:
/// always out of range, so one false warn per effect on every Oblivion
/// DLC/mod — 717 across the vanilla set — and, with ≥65 masters, a silent
/// rewrite into a real slot's FormID space. #5076 — gated here so every
/// EFID decode site inherits the rule instead of re-deriving it.
pub fn remap_efid(raw: u32, game: GameKind, remap: &Option<FormIdRemap>) -> u32 {
    if game == GameKind::Oblivion {
        return raw;
    }
    remap_fid(raw, remap)
}

/// Find a sub-record by 4-char type code and return its data slice.
pub fn find_sub<'a>(subs: &'a [SubRecord], code: &[u8; 4]) -> Option<&'a [u8]> {
    subs.iter()
        .find(|s| &s.sub_type == code)
        .map(|s| s.data.as_slice())
}

/// Read a sub-record as a null-terminated string. Returns `None` if absent.
pub fn read_string_sub(subs: &[SubRecord], code: &[u8; 4]) -> Option<String> {
    find_sub(subs, code).map(read_zstring)
}

/// Read a sub-record's first four bytes as a little-endian `u32`. Returns
/// `None` if the sub-record is absent or shorter than four bytes.
pub fn read_u32_sub(subs: &[SubRecord], code: &[u8; 4]) -> Option<u32> {
    byroredux_core::bytes::le_u32_at(find_sub(subs, code)?, 0)
}

pub fn read_f32_sub(subs: &[SubRecord], code: &[u8; 4]) -> Option<f32> {
    byroredux_core::bytes::le_f32_at(find_sub(subs, code)?, 0)
}

/// Universal EDID / FULL / MODL / ICON / SCRI / VMAD fields that appear on
/// almost every named record. Use `from_subs` to pre-populate these before
/// the per-record type-specific sub-record walk (TD3-006 / #1045).
///
/// Does NOT include `value` or `weight` — those are item-specific and live
/// on the per-record struct. `CommonItemFields` (below) embeds this struct
/// and adds the item-only scalars.
#[derive(Debug, Default, Clone)]
pub struct CommonNamedFields {
    pub editor_id: String,
    pub full_name: String,
    pub model_path: String,
    pub icon_path: String,
    /// Legacy attached-script reference (`SCRI`, Oblivion / FO3 / FNV).
    pub script_form_id: u32,
    /// True when the record carries a `VMAD` sub-record (Skyrim+ Papyrus VM).
    /// Presence-only (unchanged semantics); the decoded attachments live in
    /// [`Self::script_instance`]. Kept so the many presence-only consumers
    /// don't churn (M47.2).
    pub has_script: bool,
    /// Decoded `VMAD` script attachments + property bindings (Skyrim+).
    /// `None` when the record has no `VMAD`. The M47.2 scripting-translation
    /// layer reads attached-script names + `Quest`/`Object` property refs
    /// from here. See [`super::script_instance`].
    pub script_instance: Option<super::script_instance::ScriptInstanceData>,
    /// `KWDA` keyword FormIDs (Skyrim+; empty on the games without
    /// keywords). A record whose `KWDA` lives inside a sub-block (a quest
    /// alias's) parses that block itself and ignores this.
    pub keywords: Vec<u32>,
}

impl CommonNamedFields {
    /// Walk `subs` and populate the universal named fields; all other
    /// sub-records are silently ignored, the caller handles them in its own
    /// loop.
    ///
    /// `remap` is not optional, by design. #4175 — there used to be an
    /// identity `from_subs(subs)` wrapper passing `&None`, and ~40 parsers
    /// called it, including 18 that had a real `FormIdRemap` in scope and
    /// silently discarded it. That was harmless only because none of those
    /// records happened to keep `script_form_id`/`script_instance` past
    /// this struct — an invariant nothing enforced, and the same trap
    /// #2189 and #4067 already sprang twice for this exact method pair.
    /// Genuinely remap-free callers now pass `&None` explicitly, which is
    /// a visible claim rather than a default.
    pub fn from_subs_with_remap(
        subs: &[SubRecord],
        remap: &Option<crate::esm::reader::FormIdRemap>,
    ) -> Self {
        let mut out = Self::default();
        for (sub, after_effect) in subs.iter().zip(follows_nested_name_start(subs)) {
            // An effect's or template combination's name is not the record's: see [`is_nested_name`].
            if is_nested_name(sub, after_effect) {
                continue;
            }
            match &sub.sub_type {
                b"EDID" => out.editor_id = read_zstring(&sub.data),
                b"FULL" => out.full_name = read_lstring_or_zstring(&sub.data),
                b"MODL" => out.model_path = read_zstring(&sub.data),
                b"ICON" => out.icon_path = read_zstring(&sub.data),
                b"SCRI" if sub.data.len() >= 4 => {
                    // #4067 — remap here, unconditionally, rather than
                    // leaving it to each caller: `parse_container` remapped
                    // its own copy, `parse_npc` and the statics builder
                    // (#3941) remapped theirs, but `parse_acti`/`parse_term`
                    // and the other `CommonItemFields` consumers passed the
                    // raw plugin-local id straight through — a silent
                    // collision or dangling id on any multi-plugin load,
                    // invisible on the identity-remap single-master case
                    // every default CLI invocation uses. Un-bypassable now:
                    // every `from_subs_with_remap` caller gets the composed
                    // global id for free.
                    let raw =
                        crate::esm::sub_reader::SubReader::new(&sub.data).u32_or_default();
                    out.script_form_id = remap_fid(raw, remap);
                }
                b"KWDA" => out.keywords.extend(kwda_words(&sub.data).into_iter().map(|id| remap_fid(id, remap))),
                b"VMAD" => {
                    // Presence flag unchanged; the decoded attachments +
                    // property bindings are now available alongside it.
                    out.has_script = true;
                    out.script_instance = Some(
                        super::script_instance::ScriptInstanceData::parse_with_remap(
                            &sub.data, remap,
                        ),
                    );
                }
                _ => {}
            }
        }
        out
    }
}

/// For each sub-record, whether a block that names its own entries has started: an effect list (`EFID`) or an object
/// template (`OBTE`).
pub(crate) fn follows_nested_name_start(subs: &[SubRecord]) -> impl Iterator<Item = bool> + '_ {
    let mut started = false;
    subs.iter().map(move |sub| {
        let follows = started;
        started |= matches!(&sub.sub_type, b"EFID" | b"OBTE");
        follows
    })
}

/// Whether `sub` names an entry inside the record rather than the record. An Oblivion script effect names itself with a
/// `FULL` after its `SCIT`, so a `FULL` after the first `EFID` is an effect's name: 143 Oblivion.esm ENCH / SPEL /
/// INGR / ALCH records (Greenmote's would read "Greenmote Rapture"; 54 have no name of their own). A Fallout 4 or
/// Starfield object template likewise names each combination after its `OBTE` (the Starfield Miner backpack's last one
/// replaced its name with an id no string table holds). [`CommonNamedFields::from_subs_with_remap`] skips it, so it is
/// undecoded, and the opaque collector (`esm::opaque`, LMC-REC-010) keeps it: the decode table lists tags, not
/// positions, and `FULL` is listed wherever a record's own name is decoded.
pub(crate) fn is_nested_name(sub: &SubRecord, after_start: bool) -> bool {
    after_start && &sub.sub_type == b"FULL"
}

/// Common name+model+value+weight bundle that nearly every item record carries.
/// Filled in by walking sub-records once before the type-specific dispatch.
#[derive(Debug, Default, Clone)]
pub struct CommonItemFields {
    pub editor_id: String,
    pub full_name: String,
    pub model_path: String,
    pub icon_path: String,
    /// Legacy attached-script reference (`SCRI`, Oblivion / FO3 / FNV).
    /// Form ID of the SCPT record bound to this item. Skyrim+ records
    /// use `VMAD` (Papyrus VM attached data) instead — see `has_script`.
    pub script_form_id: u32,
    pub value: u32,
    pub weight: f32,
    /// The base form's Quest Item flag (record header bit 10) on Oblivion and Fallout 3/New Vegas; see
    /// [`Self::header_quest_item`].
    pub quest_item: bool,
    /// Fallout 3/New Vegas armor marked Non-Playable in `BMDT`.
    pub non_playable: bool,
    /// Fallout equip type (`ETYP`) distinguishes food, alcohol, medicine and chems.
    pub fallout_equip_type: Option<u32>,
    /// True when the record carries a `VMAD` sub-record (Skyrim+ Papyrus
    /// VM). Presence-only; the decoded attachments live in
    /// [`Self::script_instance`]. Kept so the many presence-only consumers
    /// don't churn — mirrors [`CommonNamedFields::has_script`].
    pub has_script: bool,
    /// Decoded `VMAD` script attachments + property bindings (Skyrim+).
    /// `None` when the record has no `VMAD`.
    ///
    /// #2189 — this field did not exist until M47.2's attach path was
    /// audited: `CommonItemFields` set only the presence flag while its
    /// sibling [`CommonNamedFields`] fully decoded the blob, so
    /// `Index::base_record_script_instance` structurally could not reach
    /// the item family (`WEAP`/`ARMO`/`AMMO`/`MISC`/`KEYM`/`ALCH`/`INGR`/
    /// `BOOK`/`NOTE`) — there was nowhere for an `items` arm to read from.
    /// Every scripted weapon, armor piece, potion, book or key silently
    /// failed to attach its script. The field doc previously blamed this
    /// on scripting-as-ECS work "gated on M30.2/M48", which had long since
    /// shipped; #369's fix reached `CommonNamedFields` only.
    pub script_instance: Option<super::script_instance::ScriptInstanceData>,
    /// `KWDA` keyword FormIDs (Skyrim+), what a vendor's buy/sell list
    /// matches. Empty on the games without keywords.
    pub keywords: Vec<u32>,
    /// `APPR` attach parent slots (Fallout 4 / 76 `WEAP`/`ARMO`): the keyword attach points an object modification
    /// can fill on this item. A modification is offered only for a slot listed here (crafting-support PRD
    /// CRFT-GATE-005, corpus §5). Empty on every other record.
    pub attach_parent_slots: Vec<u32>,
    /// `CVPA` component rows (Fallout 4 / 76 `MISC`): `(component FormID, count)` — what breaking the item down
    /// yields (crafting-support PRD §6.1, CRFT-TXN-005). Empty on every other record.
    pub components: Vec<(u32, u32)>,
    /// `EITM` — the item's object effect (an `ENCH`), `0` when it carries none. An item with one is
    /// *enchanted*, which tempering (improving) is gated on (`EPTemperingItemIsEnchanted`).
    pub enchantment: u32,
}

impl CommonItemFields {
    /// The Quest Item checkbox: bit 10 of the base record's header on Oblivion and Fallout 3/New Vegas (xEdit
    /// *Quest Item*; UESP *Oblivion:Quest Items*: one "cannot be dropped or sold"). Skyrim and later mark quest
    /// objects through quest aliases, not the base record, so the bit is not read there.
    pub(crate) fn header_quest_item(game: GameKind, record_flags: u32) -> bool {
        const QUEST_ITEM: u32 = 1 << 10;
        matches!(game, GameKind::Oblivion | GameKind::Fallout3NV) && record_flags & QUEST_ITEM != 0
    }

    /// Load-order-aware item common-field decode. Item records retain their
    /// VMAD attachments, so production dispatch must use this entry point.
    pub fn from_subs_with_remap(
        subs: &[SubRecord],
        remap: &Option<crate::esm::reader::FormIdRemap>,
    ) -> Self {
        // #2414 / TD2-117 — the six universal arms here were a verbatim
        // second copy of `CommonNamedFields::from_subs`. That copy has
        // already cost real bugs: #2189's own field doc below records that
        // #369's `script_instance` decode "reached `CommonNamedFields`
        // only", leaving every scripted WEAP/ARMO/ALCH/BOOK silently
        // unattached until it was found again. Delegating makes the two
        // structurally impossible to diverge; `value`/`weight` stay on this
        // struct and are filled by the per-record parser as before.
        let named = CommonNamedFields::from_subs_with_remap(subs, remap);
        Self {
            editor_id: named.editor_id,
            full_name: named.full_name,
            model_path: named.model_path,
            icon_path: named.icon_path,
            script_form_id: named.script_form_id,
            has_script: named.has_script,
            script_instance: named.script_instance,
            keywords: named.keywords,
            attach_parent_slots: subs
                .iter()
                .filter(|sub| &sub.sub_type == b"APPR")
                .flat_map(|sub| form_id_array(&sub.data, remap))
                .collect(),
            components: subs
                .iter()
                .filter(|sub| &sub.sub_type == b"CVPA")
                .flat_map(|sub| {
                    sub.data.as_chunks::<8>().0.iter().map(|row| {
                        let word = |at: usize| u32::from_le_bytes(row[at..at + 4].try_into().unwrap());
                        (remap_fid(word(0), remap), word(4))
                    })
                })
                .collect(),
            enchantment: subs
                .iter()
                .find(|sub| &sub.sub_type == b"EITM" && sub.data.len() >= 4)
                .map(|sub| remap_fid(u32::from_le_bytes(sub.data[..4].try_into().unwrap()), remap))
                .unwrap_or(0),
            ..Self::default()
        }
    }
}

/// Every `KWDA` keyword FormID of a record's sub-records, load-order remapped (Skyrim+; empty elsewhere).
pub fn kwda_keywords(subs: &[crate::esm::reader::SubRecord], remap: &Option<FormIdRemap>) -> Vec<u32> {
    subs.iter()
        .filter(|sub| &sub.sub_type == b"KWDA")
        .flat_map(|sub| kwda_words(&sub.data))
        .map(|id| remap_fid(id, remap))
        .collect()
}

/// The FormID words of a `KWDA` body, through `SubReader::u32_array` like every FormID array (#6782): a
/// body that is not a whole number of words is a malformed array and yields none, rather than a shorter
/// valid-looking list. No vanilla body is ragged (Skyrim.esm: 8,800+ `KWDA` over 16 record types), so the
/// earlier "padded vanilla body" tolerance had no source (#7107).
fn kwda_words(data: &[u8]) -> Vec<u32> {
    crate::esm::sub_reader::SubReader::new(data).u32_array().unwrap_or_default()
}

/// A sub-record that is an array of FormIDs (`KWDA`, an `OMOD`'s `MNAM`, a `WEAP`/`ARMO`'s `APPR`), load-order
/// remapped. The same whole-word rule as [`kwda_keywords`]: a ragged body yields none.
pub fn form_id_array(data: &[u8], remap: &Option<FormIdRemap>) -> Vec<u32> {
    kwda_words(data).into_iter().map(|id| remap_fid(id, remap)).collect()
}

#[cfg(test)]
mod mesh_path_tests {
    use super::read_mesh_path;

    /// #1620 — a clean printable path round-trips (NUL-terminated, trailing
    /// bytes ignored), and the empty-MODL case stays `Ok("")` (model-less is
    /// not corruption).
    #[test]
    fn clean_mesh_path_accepted() {
        assert_eq!(
            read_mesh_path(b"meshes\\clutter\\common\\bucket01.nif\0junk"),
            Ok("meshes\\clutter\\common\\bucket01.nif".to_string())
        );
        assert_eq!(read_mesh_path(b""), Ok(String::new()));
        assert_eq!(read_mesh_path(b"\0"), Ok(String::new()));
    }

    /// #1620 — the exact corrupting bytes from the audit: a FormID-shaped u32
    /// read as a path. `0x0003652D` → `-e\x03`, `0x00012E6A` → `j.\x01`. Both
    /// carry a control byte and must be rejected (returned as `Err` so the
    /// caller warns + treats the record as model-less), never accepted as a
    /// path that would reach the mesh cache.
    #[test]
    fn formid_shaped_u32_rejected() {
        // 0x0003652D little-endian = [0x2D, 0x65, 0x03, 0x00].
        assert_eq!(
            read_mesh_path(&[0x2D, 0x65, 0x03, 0x00]),
            Err("-e\u{3}".to_string())
        );
        // 0x00012E6A little-endian = [0x6A, 0x2E, 0x01, 0x00].
        assert_eq!(
            read_mesh_path(&[0x6A, 0x2E, 0x01, 0x00]),
            Err("j.\u{1}".to_string())
        );
        // A tab (0x09) mid-string is equally invalid for a mesh path.
        assert!(read_mesh_path(b"meshes\\a\tb.nif").is_err());
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::esm::records::test_support::sub;

    /// M47.2 — `CommonNamedFields` decodes VMAD into `script_instance`
    /// (attached-script names + property bindings) alongside the
    /// presence-only `has_script`. The translate layer reads this.
    #[test]
    fn common_named_fields_decodes_vmad_script_instance() {
        // version 5, objectFormat 2, 1 script "DoorScript", 0 props.
        let mut vmad = Vec::new();
        vmad.extend_from_slice(&5i16.to_le_bytes());
        vmad.extend_from_slice(&2i16.to_le_bytes());
        vmad.extend_from_slice(&1u16.to_le_bytes());
        let name = b"DoorScript";
        vmad.extend_from_slice(&(name.len() as u16).to_le_bytes());
        vmad.extend_from_slice(name);
        vmad.push(0); // script status
        vmad.extend_from_slice(&0u16.to_le_bytes()); // propCount = 0
        let subs = vec![sub(b"EDID", b"ScriptedActi\0"), sub(b"VMAD", &vmad)];
        let c = CommonNamedFields::from_subs_with_remap(&subs, &None);
        assert!(c.has_script, "presence flag preserved");
        let inst = c
            .script_instance
            .expect("VMAD decoded into script_instance");
        assert_eq!(inst.scripts.len(), 1);
        assert_eq!(inst.scripts[0].name, "DoorScript");
    }

    #[test]
    fn common_named_fields_without_vmad_has_no_instance() {
        let c = CommonNamedFields::from_subs_with_remap(&[sub(b"EDID", b"Plain\0")], &None);
        assert!(!c.has_script);
        assert!(c.script_instance.is_none());
    }

    /// #2189 — the item family must decode VMAD exactly like its
    /// `CommonNamedFields` sibling, not just flag its presence.
    ///
    /// `CommonItemFields` backs every `WEAP`/`ARMO`/`AMMO`/`MISC`/`KEYM`/
    /// `ALCH`/`INGR`/`BOOK`/`NOTE` parser. While it stored only
    /// `has_script`, `Index::base_record_script_instance` could not reach
    /// the item family even in principle — there was no decoded blob for
    /// an `items` arm to return — so a scripted weapon, potion, book or
    /// key silently never attached its script.
    #[test]
    fn common_item_fields_decodes_vmad_script_instance() {
        // Byte-identical VMAD to the CommonNamedFields test above, so the
        // two structs are pinned to the same decode.
        let mut vmad = Vec::new();
        vmad.extend_from_slice(&5i16.to_le_bytes());
        vmad.extend_from_slice(&2i16.to_le_bytes());
        vmad.extend_from_slice(&1u16.to_le_bytes());
        let name = b"WeaponEnchantScript";
        vmad.extend_from_slice(&(name.len() as u16).to_le_bytes());
        vmad.extend_from_slice(name);
        vmad.push(0); // script status
        vmad.extend_from_slice(&0u16.to_le_bytes()); // propCount = 0
        let subs = vec![sub(b"EDID", b"ScriptedSword\0"), sub(b"VMAD", &vmad)];
        let c = CommonItemFields::from_subs_with_remap(&subs, &None);
        assert!(c.has_script, "presence flag preserved");
        let inst = c
            .script_instance
            .expect("VMAD decoded into script_instance (#2189)");
        assert_eq!(inst.scripts.len(), 1);
        assert_eq!(inst.scripts[0].name, "WeaponEnchantScript");
    }

    #[test]
    fn common_item_fields_without_vmad_has_no_instance() {
        let c = CommonItemFields::from_subs_with_remap(&[sub(b"EDID", b"PlainSword\0")], &None);
        assert!(!c.has_script);
        assert!(c.script_instance.is_none());
    }

    /// A Fallout 4 weapon or armor lists the attach points a modification can fill in `APPR`, next to its `KWDA`
    /// keywords; both follow the load order.
    #[test]
    fn item_appr_reads_the_attach_parent_slots() {
        let mut appr = Vec::new();
        appr.extend_from_slice(&0x0100_0010u32.to_le_bytes());
        appr.extend_from_slice(&0x0100_0011u32.to_le_bytes());
        let subs = vec![sub(b"APPR", appr), sub(b"KWDA", 0x0100_0020u32.to_le_bytes())];
        let remap = Some(FormIdRemap::regular(2, vec![0]));
        let c = CommonItemFields::from_subs_with_remap(&subs, &remap);
        assert_eq!(c.attach_parent_slots, vec![0x0200_0010, 0x0200_0011]);
        assert_eq!(c.keywords, vec![0x0200_0020]);
        assert!(CommonItemFields::from_subs_with_remap(&[], &remap).attach_parent_slots.is_empty());
    }

    /// A Fallout 4 junk item lists its components in `CVPA` as `(component, count)` rows, load-order remapped; a
    /// ragged tail is not read as a row.
    #[test]
    fn item_cvpa_reads_the_component_rows() {
        let mut cvpa = Vec::new();
        for word in [0x0100_0010u32, 3, 0x0100_0011, 1] {
            cvpa.extend_from_slice(&word.to_le_bytes());
        }
        cvpa.extend_from_slice(&[7, 7, 7]);
        let remap = Some(FormIdRemap::regular(2, vec![0]));
        let c = CommonItemFields::from_subs_with_remap(&[sub(b"CVPA", cvpa)], &remap);
        assert_eq!(c.components, vec![(0x0200_0010, 3), (0x0200_0011, 1)]);
        assert!(CommonItemFields::from_subs_with_remap(&[], &remap).components.is_empty());
    }

    /// Regression: #369 — VMAD presence on item records flips
    /// `has_script`. Full Papyrus VM data decoding is deferred.
    #[test]
    fn item_vmad_flips_has_script() {
        let subs = vec![
            sub(b"EDID", b"ScriptedItem\0"),
            sub(b"VMAD", b"\x05\x00\x02\x00\x00\x00"),
        ];
        let c = CommonItemFields::from_subs_with_remap(&subs, &None);
        assert!(c.has_script);
        assert_eq!(c.editor_id, "ScriptedItem");
    }

    #[test]
    fn item_without_vmad_has_script_false() {
        let subs = vec![sub(b"EDID", b"PlainItem\0")];
        let c = CommonItemFields::from_subs_with_remap(&subs, &None);
        assert!(!c.has_script);
    }

    /// A `FULL` inside an object template names the combination, not the record.
    #[test]
    fn a_template_combination_name_does_not_replace_the_record_name() {
        let sub = |tag: &[u8; 4], data: &[u8]| SubRecord { sub_type: *tag, data: data.to_vec() };
        let subs = [sub(b"FULL", b"Miner Pack\0"), sub(b"OBTE", &1u32.to_le_bytes()), sub(b"OBTF", b""), sub(b"FULL", b"Default\0")];
        assert_eq!(CommonNamedFields::from_subs_with_remap(&subs, &None).full_name, "Miner Pack");
    }

    // ── #348 / audit S6-03 — lstring helper regression tests ────────
    //
    // The thread-local guard means these tests run one-at-a-time
    // (single-threaded within the default `cargo test` harness is fine
    // since the flag lives in `thread_local!`). Each test sets + clears
    // the flag so ordering doesn't leak into unrelated cases in this
    // module.

    /// On a non-localized plugin (pre-Skyrim, or Skyrim without the
    /// flag set), `read_lstring_or_zstring` must be a pass-through to
    /// `read_zstring`. Guards against an incorrect placeholder firing
    /// on legitimate inline names.
    #[test]
    fn read_lstring_or_zstring_non_localized_reads_inline_cstring() {
        set_localized_plugin(false);
        let data = b"IronSword\0";
        assert_eq!(read_lstring_or_zstring(data), "IronSword");
    }

    /// On a localized plugin, a 4-byte FULL payload is an lstring
    /// table reference — render as `<lstring 0xNNNNNNNN>`. Mirrors
    /// the Skyrim.esm `0x00012345` example the audit calls out as
    /// the `"E#\x01"` corruption source.
    #[test]
    fn read_lstring_or_zstring_localized_4_bytes_is_placeholder() {
        set_localized_plugin(true);
        let data = [0x45u8, 0x23, 0x01, 0x00]; // u32 LE = 0x00012345
        assert_eq!(read_lstring_or_zstring(&data), "<lstring 0x00012345>");
        set_localized_plugin(false);
    }

    /// #4072 (ESM-2026-09-09-D6-07) — id 0 is the authored "no string"
    /// convention (no companion table has an entry at 0; both
    /// `skyrim_english` and `fallout4_en` start at `0x1`), not a genuine
    /// unresolved reference. It must decode to an empty string, never the
    /// `<lstring 0x00000000>` placeholder — that placeholder is
    /// indistinguishable from a real miss and poisons `.is_empty()` checks
    /// on every field that legitimately has no description/text authored.
    #[test]
    fn read_lstring_or_zstring_localized_zero_id_is_empty_not_placeholder() {
        set_localized_plugin(true);
        let data = [0x00u8, 0x00, 0x00, 0x00];
        assert_eq!(read_lstring_or_zstring(&data), "");
        set_localized_plugin(false);
    }

    /// Localized plugins sometimes ship legitimate inline strings on
    /// sub-records that AREN'T lstring-indirected — the helper only
    /// triggers the placeholder on exactly-4-byte payloads. Any other
    /// length (including 3-byte "abc\0" counting as a trailing-null
    /// cstring — payload 3 bytes of data + an implicit NUL isn't how
    /// subrecords work; always explicit) falls through to the inline
    /// path.
    #[test]
    fn read_lstring_or_zstring_localized_wrong_size_falls_through() {
        set_localized_plugin(true);
        // 5 bytes: not lstring-shaped, read as regular cstring.
        let data = b"hi!\0\0";
        assert_eq!(read_lstring_or_zstring(data), "hi!");
        set_localized_plugin(false);
    }

    /// Empty payload must NOT hit the placeholder path — it's
    /// well-defined as an empty string regardless of localization.
    #[test]
    fn read_lstring_or_zstring_empty_payload_returns_empty_string() {
        set_localized_plugin(true);
        assert_eq!(read_lstring_or_zstring(&[]), "");
        set_localized_plugin(false);
    }

    /// Regression for the full integration path: CommonItemFields
    /// routes FULL through the lstring helper. On a localized plugin
    /// with 4-byte FULL payload, the item record's `full_name`
    /// surfaces as `<lstring 0x…>` instead of three garbage UTF-8
    /// characters. Pre-#348 this produced names like `"E#\x01"`.
    #[test]
    fn common_item_fields_localized_full_becomes_lstring_placeholder() {
        set_localized_plugin(true);
        let subs = vec![
            sub(b"EDID", b"WeapIronSword\0"),
            sub(b"FULL", [0x45u8, 0x23, 0x01, 0x00]),
        ];
        let c = CommonItemFields::from_subs_with_remap(&subs, &None);
        assert_eq!(c.editor_id, "WeapIronSword");
        assert_eq!(c.full_name, "<lstring 0x00012345>");
        set_localized_plugin(false);
    }

    /// Symmetric guard: clearing the localization flag after a
    /// localized parse must route subsequent parses back through the
    /// inline cstring path. Pins the "clear on exit" invariant
    /// `parse_esm_with_load_order` relies on so stale state doesn't
    /// leak across plugin boundaries.
    #[test]
    fn set_localized_plugin_toggle_clears_stale_state() {
        set_localized_plugin(true);
        assert!(is_localized_plugin());
        set_localized_plugin(false);
        assert!(!is_localized_plugin());
        // Post-clear FULL reads as inline cstring.
        let subs = vec![sub(b"FULL", b"PlainName\0")];
        let c = CommonItemFields::from_subs_with_remap(&subs, &None);
        assert_eq!(c.full_name, "PlainName");
    }

    /// Regression for #624 / SK-D6-NEW-01. Pre-fix the manual
    /// set/clear pair around `parse_esm_with_load_order` could leak
    /// state in two ways:
    ///   1. A panic mid-parse skipped the clear, leaving the
    ///      thread-local set forever.
    ///   2. Nested / overlapping parses on the same thread clobbered
    ///      the outer parse's flag.
    ///
    /// The `LocalizedPluginGuard` restores the previous value on drop
    /// (including unwind), closing both holes.
    #[test]
    fn localized_plugin_guard_restores_value_on_panic_unwind() {
        // Establish baseline.
        set_localized_plugin(false);
        assert!(!is_localized_plugin());

        // Run a scope that creates a guard, then panics. `catch_unwind`
        // captures the panic; the guard's Drop runs during the unwind
        // and must restore the prior `false` value.
        let result = std::panic::catch_unwind(|| {
            let _guard = LocalizedPluginGuard::new(true);
            assert!(is_localized_plugin(), "guard set the flag");
            panic!("simulated panic mid-parse");
        });
        assert!(result.is_err(), "panic must propagate");
        assert!(
            !is_localized_plugin(),
            "guard's Drop must restore the prior value on panic unwind"
        );
    }

    #[test]
    fn localized_plugin_guard_restores_value_on_normal_drop() {
        set_localized_plugin(false);
        {
            let _guard = LocalizedPluginGuard::new(true);
            assert!(is_localized_plugin());
        }
        assert!(
            !is_localized_plugin(),
            "guard's Drop must restore the prior value at end of scope"
        );
    }

    /// Nested guards must stack — the inner guard restores to the
    /// outer's value, not blanket false. Pre-fix the explicit `false`
    /// clear at the end of `parse_esm_with_load_order` collapsed any
    /// nested parse's flag regardless of caller intent.
    #[test]
    fn localized_plugin_guard_nests_correctly() {
        set_localized_plugin(false);
        {
            let _outer = LocalizedPluginGuard::new(true);
            assert!(is_localized_plugin(), "outer set true");
            {
                let _inner = LocalizedPluginGuard::new(false);
                assert!(!is_localized_plugin(), "inner overrode to false");
            }
            // Inner dropped — must restore to outer's true, NOT to a
            // blanket false.
            assert!(
                is_localized_plugin(),
                "inner Drop must restore to outer's true, not false"
            );
        }
        assert!(!is_localized_plugin(), "outer Drop restores baseline");
    }

    /// #6566 - `kwda_keywords` is the one `KWDA` reader: every `KWDA` chunk of four bytes becomes a
    /// keyword (several sub-records concatenate, a trailing partial chunk is dropped, other
    /// sub-records are ignored), and the FURN arm calls it instead of re-spelling the loop, so a
    /// future fix to the helper reaches the keywords that decide what counts as a crafting bench.
    #[test]
    fn kwda_keywords_reads_every_kwda_chunk_and_furn_uses_it() {
        let subs = [
            sub(b"EDID", b"BenchFurn\0"),
            sub(b"KWDA", [0x01, 0, 0, 0, 0x02, 0, 0, 0]),
            sub(b"KWDA", [0x03, 0, 0, 0, 0xFF, 0xEE]),
            sub(b"KSIZ", [3, 0, 0, 0]),
        ];
        // The ragged second body is declined whole (#7107); the first still reads.
        assert_eq!(kwda_keywords(&subs, &None), vec![1, 2]);
        assert!(kwda_keywords(&[sub(b"EDID", b"X\0")], &None).is_empty());

        let furn = include_str!("dispatch_world_placement.rs");
        let arm = &furn[furn.find("b\"FURN\" =>").expect("the FURN arm")..];
        let arm = &arm[..arm.find("b\"TREE\" =>").unwrap_or(arm.len())];
        assert!(arm.contains("kwda_keywords(subs, &remap)"), "the FURN arm must call the helper");
        assert!(!arm.contains("chunks_exact(4)"), "the FURN arm must not re-spell the KWDA loop");
    }

    /// An Oblivion script effect's FULL (after its SCIT) is the effect's name, not the record's: Greenmote keeps its
    /// own name, and an enchantment with no FULL of its own stays unnamed.
    #[test]
    fn a_script_effect_full_does_not_rename_the_record() {
        let effect = |name: &'static [u8]| [sub(b"EFID", b"SEFF"), sub(b"EFIT", [0u8; 24]), sub(b"SCIT", [0u8; 16]), sub(b"FULL", name)];
        let mut ingredient = vec![sub(b"EDID", b"Greenmote\0"), sub(b"FULL", b"Greenmote\0"), sub(b"ENIT", [0u8; 8])];
        ingredient.extend(effect(b"Greenmote Rapture\0"));
        assert_eq!(CommonItemFields::from_subs_with_remap(&ingredient, &None).full_name, "Greenmote");
        let mut enchantment = vec![sub(b"EDID", b"EnTestScripted\0"), sub(b"ENIT", [0u8; 16])];
        enchantment.extend(effect(b"Script Effect\0"));
        assert_eq!(CommonNamedFields::from_subs_with_remap(&enchantment, &None).full_name, "");
    }
}
