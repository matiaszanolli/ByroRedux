//! `VMAD` (Virtual Machine ADapter) decode — Skyrim+/FO4 per-instance
//! Papyrus script attachments + their authored property values.
//!
//! Pre-M47.2 the parser surfaced only a `has_script: bool` presence
//! flag. M47.2's canonical scripting-translation layer needs the actual
//! attached-script names + property bindings (which quest, which object
//! a script's `ObjectReference Property` resolves to) to populate the
//! canonical behavior components — so this decodes the structure.
//!
//! ## Layout (empirically derived + cross-validated)
//!
//! No public byte-spec was on hand (OpenMW skips VMAD; xEdit not
//! available), so the layout was derived by decoding real `Skyrim.esm`
//! VMAD records and confirming every field cross-validates: version in
//! range, readable ASCII script/property names, property types in the
//! known enum, and `Object` values resolving to sane FormIDs / alias
//! indices. All sampled ACTI VMADs consumed their byte count exactly
//! (e.g. `WinterholdJailTriggerScript` 136/136, `DA16Erandur…` 98/140).
//!
//! ```text
//! i16 version        (5 on Skyrim SE)
//! i16 objectFormat   (2 on Skyrim SE)
//! u16 scriptCount
//! per script:
//!   u16 nameLen + name (ASCII, no null)
//!   u8  status         (only if version >= 4)
//!   u16 propCount
//!   per property:
//!     u16 nameLen + name
//!     u8  type
//!     u8  status       (only if version >= 4)
//!     value, by type:
//!       1  Object  → objectFormat 2: {u16 unused, i16 alias, u32 formId}
//!                    objectFormat 1: {u32 formId, i16 alias, u16 unused}
//!       2  String  → u16 len + chars
//!       3  Int32   → i32
//!       4  Float   → f32
//!       5  Bool    → u8
//!       11-15 Array → u32 count + `count` elements of the base type
//! ```
//!
//! QUST / INFO / PACK / SCEN carry a trailing *fragment* section after
//! the scripts; ACTI / REFR / STAT / CONT (the records the M47.2
//! recognizers consume) do not — the scripts section is the whole VMAD
//! for them. This decoder reads only the scripts section and ignores any
//! trailing bytes; QUST and SCEN fragment sections have their own
//! decoders, [`parse_quest_fragments`] and [`parse_scene_fragments`],
//! below (#1739 / `8a70b81a`).
//!
//! Parsing is bounds-checked and *graceful*: a truncated VMAD yields the
//! scripts decoded so far rather than panicking, matching the engine's
//! recover-don't-crash parse philosophy.

use crate::esm::sub_reader::SubReader;

/// An authored Papyrus property value attached to a script instance.
/// Only the scalar + array core types are decoded; `Object` carries the
/// raw plugin-local FormID (the consumer applies any FormID remap).
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub enum PropertyValue {
    /// Type 1 — a form reference. `alias` is the quest-alias index when
    /// the property is alias-bound (`-1` = none).
    Object {
        #[cfg_attr(feature = "save", serde(with = "byroredux_core::stable_form_id"))]
        form_id: u32,
        alias: i16,
    },
    /// Type 2.
    String(String),
    /// Type 3.
    Int32(i32),
    /// Type 4.
    Float(f32),
    /// Type 5.
    Bool(bool),
    /// Types 11-15 and 17 — homogeneous array of the base type.
    Array(Vec<PropertyValue>),
    /// Type 7 (Fallout 4+) — a struct: its members by name. xEdit
    /// `wbScriptPropertyStruct`: a u32 count of members, each a u16-length
    /// name, a type byte, a flags byte and a value of that type (a nested
    /// struct recursing).
    Struct(Vec<StructMember>),
    /// A property type outside the decoded set (FO4's `Var` (6), which xEdit
    /// itself leaves undecoded, or a malformed type). Carries the raw type
    /// tag; the rest of this script's properties are abandoned (we can't know
    /// the width).
    Unknown(u8),
}

/// One member of a [`PropertyValue::Struct`].
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct StructMember {
    pub name: String,
    /// The member's flags byte (`1` = edited).
    pub flags: u8,
    pub value: PropertyValue,
}

/// One authored property: name + value.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct ScriptProperty {
    pub name: String,
    /// VMAD per-property status byte (version >= 4); `1` = edited, the
    /// common case. `0` on older content where the field is absent.
    pub status: u8,
    pub value: PropertyValue,
}

/// One attached Papyrus script + its authored properties.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct ScriptInstance {
    pub name: String,
    pub status: u8,
    pub properties: Vec<ScriptProperty>,
}

impl ScriptInstance {
    /// First property matching `name` (case-insensitive — Papyrus
    /// identifiers are case-insensitive).
    pub fn property(&self, name: &str) -> Option<&ScriptProperty> {
        self.properties
            .iter()
            .find(|p| p.name.eq_ignore_ascii_case(name))
    }

    /// Convenience: the FormID of an `Object`-typed property by name.
    ///
    /// Requires `alias == -1`. An alias-bound entry needs the
    /// quest-alias-fill subsystem to resolve correctly, so this declines
    /// rather than trusting the raw `form_id` sitting next to a live
    /// alias index — the wire format stores both, and the `form_id` beside
    /// a bound alias is not the intended target.
    ///
    /// #2186 — this used to match `Object { form_id, .. }`, discarding
    /// `alias` entirely, while the parallel `ObjectRef::Property` resolver
    /// in `byroredux-scripting` applied the strict check. That left
    /// `QuestRef::Property` (the only consumer of this helper) resolving
    /// alias-bound quest properties to the wrong quest — a `SetStage` or
    /// objective effect silently mutating unrelated quest state, and a
    /// `QuestAdvanceOnActivate` component stamped with the wrong
    /// `owning_quest`. The strict check now lives here, at the single
    /// shared accessor, so a future caller cannot reintroduce the lax path.
    ///
    /// #5971 — the null object (`form_id == 0`, how an unset `Quest` /
    /// `Form` / `Actor` property is stored) is `None`, not `Some(0)`: a call
    /// on or with `None` is a logged no-op in Papyrus, and every consumer here
    /// treats `Some` as a form to act on, so a `Some(0)` wrote a phantom
    /// quest-0 stage entry or a form-0 inventory row that was then saved.
    pub fn object_form_id(&self, name: &str) -> Option<u32> {
        match self.property(name)?.value {
            PropertyValue::Object { form_id, alias: -1 } if form_id != 0 => Some(form_id),
            _ => None,
        }
    }
}

/// All script instances attached to a record/reference via its VMAD.
///
/// #2381 (SAVE-D1-16) — `Serialize`/`Deserialize` added (alongside the
/// same on `ScriptInstance`/`ScriptProperty`/`PropertyValue`) so a VMAD
/// snapshot can ride inside `byroredux_scripting::FragmentExecutionQueue`'s
/// suspended continuations when that resource is saved. Every field here
/// is plain data (`String`/`i16`/`u32`/`u8`/`bool`/`Vec`) — no `EntityId`,
/// no engine-side handle — so this is a safe, purely-additive derive.
#[derive(Debug, Clone, Default, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct ScriptInstanceData {
    pub version: i16,
    pub object_format: i16,
    pub scripts: Vec<ScriptInstance>,
}

impl ScriptInstanceData {
    /// True when at least one script is attached. The drop-in
    /// replacement for the old `has_script: bool` flag.
    pub fn has_script(&self) -> bool {
        !self.scripts.is_empty()
    }

    /// First attached script matching `name` (case-insensitive).
    pub fn script(&self, name: &str) -> Option<&ScriptInstance> {
        self.scripts
            .iter()
            .find(|s| s.name.eq_ignore_ascii_case(name))
    }

    /// Decode a `VMAD` sub-record payload. Graceful: returns whatever
    /// decoded cleanly before any truncation/unknown-type.
    pub fn parse(data: &[u8]) -> Self {
        Self::parse_with_consumed(data).0
    }

    /// Decode a `VMAD` payload and promote every Object property's FormID
    /// from plugin-local space into the active global load-order space.
    ///
    /// Keep [`Self::parse`] as the identity/no-load-order entry point used by
    /// standalone fixtures and fragment-prefix seeking. Production ESM
    /// walkers must use this variant whenever they have a remap available.
    pub fn parse_with_remap(data: &[u8], remap: &Option<crate::esm::reader::FormIdRemap>) -> Self {
        let mut out = Self::parse(data);
        if let Some(remap) = remap {
            for script in &mut out.scripts {
                for property in &mut script.properties {
                    remap_property_value(&mut property.value, remap);
                }
            }
        }
        out
    }

    /// Decode a `VMAD` scripts section, also returning the byte offset at
    /// which decoding stopped — i.e. the start of any trailing per-record
    /// *fragment* section (QUST / INFO / PACK / SCEN). Object records
    /// (ACTI / REFR / …) have no fragment section, so the offset lands at
    /// `data.len()` for them; the QUST fragment decoder uses this to seek
    /// past the scripts to the stage→`Fragment_N` table.
    ///
    /// `None` means the scripts section did **not** finish cleanly — it was
    /// truncated, or it hit a property type whose width is unknowable — so
    /// wherever the cursor stopped is not a section boundary and nothing may
    /// be decoded from there. A fragment decoder must treat that as "no
    /// fragments" rather than seeking into the tail.
    ///
    /// #2989 / ESM-2026-08-16-D2-01 — this used to return a bare `usize` with
    /// no success channel while the doc promised exactly this distinction, so
    /// both fragment decoders seeked unconditionally and the only thing
    /// standing between a truncated scripts section's tail bytes and being
    /// read as a fragment table was a one-byte `version == 2` test that
    /// passes 1 time in 256 by chance. Bounded by the cursor's `slice::get`
    /// discipline (a mis-parse, never an OOB read), but it is the
    /// untrusted-mod path that makes it worth closing.
    pub fn parse_with_consumed(data: &[u8]) -> (Self, Option<usize>) {
        let mut c = SubReader::new(data);
        let version = c.i16().unwrap_or(0);
        let object_format = c.i16().unwrap_or(0);
        let mut out = ScriptInstanceData {
            version,
            object_format,
            scripts: Vec::new(),
        };
        let Ok(script_count) = c.u16() else {
            // Not even a script count: the 4-byte header may itself have been
            // short (`i16().unwrap_or(0)` above tolerates that), so `c.pos`
            // is not a boundary.
            return (out, None);
        };
        // Cleared by every graceful break below. Only an untouched `true`
        // means `c.pos` is a real section boundary a caller may seek to.
        let mut clean = true;
        let (scripts, scripts_clean) = scripts(&mut c, script_count, version, object_format);
        out.scripts = scripts;
        clean &= scripts_clean;
        (out, clean.then_some(c.position()))
    }
}

/// VMAD Object arrays recursively contain the same Object wire value as a
/// scalar property. Remap at this one typed boundary so every current and
/// future caller gets identical scalar/array behaviour.
fn remap_property_value(value: &mut PropertyValue, remap: &crate::esm::reader::FormIdRemap) {
    match value {
        PropertyValue::Object { form_id, .. } => *form_id = remap.remap(*form_id),
        PropertyValue::Array(values) => {
            for value in values {
                remap_property_value(value, remap);
            }
        }
        PropertyValue::Struct(members) => {
            for member in members {
                remap_property_value(&mut member.value, remap);
            }
        }
        _ => {}
    }
}

/// One quest-stage script-fragment binding decoded from a QUST `VMAD`
/// fragment section: the compiled quest script + the `Fragment_N`
/// function the runtime runs when the quest reaches `stage`.
///
/// This is the M47.2 keystone datum — it binds a quest stage to the
/// Papyrus function whose body the `byroredux_scripting` fragment lowerer
/// turns into canonical ECS effects. Without it the (already built +
/// tested) lowerer and dispatcher never see real game data.
#[derive(Debug, Clone, PartialEq)]
pub struct QuestScriptFragment {
    /// Quest stage index this fragment runs on (leading `u16` of the
    /// per-fragment struct).
    pub stage: u16,
    /// The compiled quest script (`QF_<Quest>_<FormID>`) — the `.pex` to
    /// decompile. Equal to the section's `fileName` on all vanilla
    /// samples, but the per-fragment field is authoritative.
    pub script_name: String,
    /// The fragment function to invoke (`Fragment_N`).
    pub fragment_name: String,
    /// The index of the stage log entry (`QSDT` item, in record order) the
    /// fragment is bound to. xEdit names this field "Log Entry"
    /// (`wbVMADFragmentedQUST`); a stage with several conditional entries binds
    /// one fragment per entry, and the entry's conditions gate it (#7714).
    pub log_entry: i32,
}

/// Decode the trailing *fragment* section of a QUST `VMAD` payload into
/// stage→`Fragment_N` bindings. `vmad` is the whole VMAD sub-record
/// (scripts section first — skipped via [`ScriptInstanceData::parse_with_consumed`]
/// — then the fragment section this reads).
///
/// ## Layout (Skyrim SE, empirically derived + cross-validated)
///
/// No public byte-spec was in-repo (same situation as the scripts
/// section), so the layout was derived by dumping every QUST VMAD in
/// `Skyrim.esm` (`examples/dump_qust_vmad_fragments.rs`) and confirming
/// every field cross-validates: the version byte is `2` on all 856
/// fragment-bearing QUST VMADs; `fileName` / `scriptName` decode to
/// readable `QF_<Quest>_<FormID>` ASCII; `fragmentName` is `Fragment_N`;
/// stage values match the quest's INDX stage set.
///
/// ```text
/// u8      version            (== 2; distinct from the scripts-section version 5)
/// u16     fragmentCount
/// wstring fileName           (the QF_ compiled quest script)
/// fragmentCount × {
///   u16     stage            (the quest stage this fragment runs on)
///   i16     unk0             (0 on every vanilla sample)
///   i32     logEntry         (xEdit "Log Entry": the stage's QSDT item this binds to)
///   u8      flags            (1 on every vanilla sample)
///   wstring scriptName       (== fileName)
///   wstring fragmentName     (Fragment_N)
/// }
/// u16     aliasCount         (trailing alias fragments — not decoded; not
///                             needed for stage dispatch)
/// ```
///
/// Graceful + conservative: an absent/short fragment section (object-only
/// VMADs), or a `version != 2` header (e.g. FO4's differing shape, which
/// needs its own derivation under the no-guessing policy), returns empty
/// rather than guessing — matching the scripts-section decoder's
/// recover-don't-crash contract.
pub fn parse_quest_fragments(vmad: &[u8]) -> Vec<QuestScriptFragment> {
    // #2989 — `None` is a scripts section that broke off mid-decode, so its
    // tail is not a fragment section and must not be read as one.
    let (_, Some(consumed)) = ScriptInstanceData::parse_with_consumed(vmad) else {
        return Vec::new();
    };
    let Some(section) = vmad.get(consumed..) else {
        return Vec::new();
    };
    // Fallout 4 and Starfield (VMAD version 6) carry the same section with a leading
    // byte that is not 2 (3 on the vanilla quests) and the fragment script's own
    // properties before the fragments: the shared walker reads it.
    if ScriptInstanceData::parse_with_consumed(vmad).0.version >= 6 {
        return quest_tail(vmad).fragments;
    }
    let mut c = SubReader::new(section);
    // Skyrim fragment sections are universally version 2; decline any
    // other value rather than misread an underived shape.
    if c.u8().ok() != Some(2) {
        return Vec::new();
    }
    let Ok(count) = c.u16() else {
        return Vec::new();
    };
    let Ok(_file_name) = c.wstring() else {
        return Vec::new();
    };
    let mut out = Vec::with_capacity(count as usize);
    for _ in 0..count {
        let Ok(stage) = c.u16() else { break };
        let (Ok(_unk0), Ok(log_entry), Ok(_flags)) = (c.i16(), c.i32(), c.u8()) else {
            break;
        };
        let Ok(script_name) = c.wstring() else {
            break;
        };
        let Ok(fragment_name) = c.wstring() else {
            break;
        };
        out.push(QuestScriptFragment {
            stage,
            script_name,
            fragment_name,
            log_entry,
        });
    }
    out
}

/// The fragment script of a version-6 (Fallout 4, Starfield) QUST `VMAD` as an attached
/// script: its name and the properties (its alias and quest bindings) the fragment section
/// embeds, which Skyrim keeps in the scripts section. `None` for Skyrim and for a quest
/// whose fragment script has no name. FormIDs are promoted through `remap` like the scripts
/// section's.
pub fn parse_quest_fragment_script_with_remap(
    vmad: &[u8],
    remap: &Option<crate::esm::reader::FormIdRemap>,
) -> Option<ScriptInstance> {
    let mut script = quest_tail(vmad).fragment_script?;
    if let Some(remap) = remap {
        for property in &mut script.properties {
            remap_property_value(&mut property.value, remap);
        }
    }
    Some(script)
}

/// The scripts attached to one quest alias (the QUST `VMAD` alias section).
#[derive(Debug, Clone, Default, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct QuestAliasScripts {
    /// The alias the scripts are attached to (the alias object's index).
    pub alias_id: i16,
    pub scripts: ScriptInstanceData,
}

/// Decode the trailing alias section of a QUST `VMAD`: per alias, the alias
/// object, its own version and object format, and its script entries.
///
/// xEdit's `wbVMADFragmentedQUST` (TES5 and FO4): after the scripts section
/// and the fragment section come `u16 aliasCount` and, per alias, a script
/// property object (the quest and the alias index), `i16 version`,
/// `i16 objectFormat`, `u16 scriptCount` and the script entries. The Skyrim
/// fragment section is `u8 unknown, u16 count, wstring fileName`, then the
/// fragments; Fallout 4's names the script the same way and, when the name is
/// not empty, embeds that script's flags and property table before the
/// fragments (`wbScriptFragmentsQuest`). Fallout 4 and later write VMAD
/// version 6.
///
/// Graceful: a section that cannot be walked yields the aliases decoded so far.
pub fn parse_quest_alias_scripts(vmad: &[u8]) -> Vec<QuestAliasScripts> {
    quest_alias_section(vmad).0
}

/// [`parse_quest_alias_scripts`] with every Object property's FormID promoted
/// into the active global load-order space, as [`ScriptInstanceData::parse_with_remap`]
/// does for the scripts section.
pub fn parse_quest_alias_scripts_with_remap(
    vmad: &[u8],
    remap: &Option<crate::esm::reader::FormIdRemap>,
) -> Vec<QuestAliasScripts> {
    let mut aliases = parse_quest_alias_scripts(vmad);
    if let Some(remap) = remap {
        for alias in &mut aliases {
            for script in &mut alias.scripts.scripts {
                for property in &mut script.properties {
                    remap_property_value(&mut property.value, remap);
                }
            }
        }
    }
    aliases
}

/// [`parse_quest_alias_scripts`], also reporting whether the section was walked
/// to the very last byte of the `VMAD` — what a corpus census checks to prove
/// the layout.
pub fn quest_alias_section(vmad: &[u8]) -> (Vec<QuestAliasScripts>, bool) {
    let tail = quest_tail(vmad);
    (tail.aliases, tail.exact)
}

/// What a QUST `VMAD`'s trailing section holds: the stage fragments and the alias scripts.
#[derive(Default)]
struct QuestTail {
    /// Version 6: the fragment script (`QF_...`) as an attached script, with the properties
    /// (its aliases and quests) the section embeds before the fragments.
    fragment_script: Option<ScriptInstance>,
    fragments: Vec<QuestScriptFragment>,
    aliases: Vec<QuestAliasScripts>,
    /// Whether the section was walked to the very last byte.
    exact: bool,
}

/// Walk the section after a QUST `VMAD`'s scripts: `u8 unknown, u16 fragmentCount,
/// wstring fileName`; for version 6 (Fallout 4, Starfield), when the file name is not
/// empty, the fragment script's own status byte and property table; the fragments
/// (`u16 stage, i16, i32, u8 flags, wstring script, wstring function`); then
/// `u16 aliasCount` and the alias scripts (xEdit `wbScriptFragmentsQuest` /
/// `wbVMADFragmentedQUST`). Anything it cannot walk ends it with what was decoded.
fn quest_tail(vmad: &[u8]) -> QuestTail {
    let (data, Some(consumed)) = ScriptInstanceData::parse_with_consumed(vmad) else {
        return QuestTail::default();
    };
    let Some(section) = vmad.get(consumed..) else {
        return QuestTail::default();
    };
    let mut c = SubReader::new(section);
    let (Ok(_unknown), Ok(fragment_count), Ok(file_name)) = (c.u8(), c.u16(), c.wstring()) else {
        return QuestTail::default();
    };
    let mut fragment_script = None;
    if data.version >= 6 && !file_name.is_empty() {
        // Fallout 4 and later: the fragment script's own flags and properties.
        let has_status = data.version >= 4;
        let status = if has_status {
            let Ok(status) = c.u8() else {
                return QuestTail::default();
            };
            status
        } else {
            0
        };
        let Ok(property_count) = c.u16() else {
            return QuestTail::default();
        };
        let mut properties = Vec::with_capacity(usize::from(property_count));
        for _ in 0..property_count {
            let (Ok(name), Ok(ptype)) = (c.wstring(), c.u8()) else {
                return QuestTail::default();
            };
            let property_status = if has_status {
                let Ok(status) = c.u8() else {
                    return QuestTail::default();
                };
                status
            } else {
                0
            };
            match property_value(&mut c, ptype, data.object_format) {
                Some(PropertyValue::Unknown(_)) | None => return QuestTail::default(),
                Some(value) => properties.push(ScriptProperty { name, status: property_status, value }),
            }
        }
        fragment_script = Some(ScriptInstance { name: file_name.clone(), status, properties });
    }
    let mut fragments = Vec::with_capacity(usize::from(fragment_count));
    for _ in 0..fragment_count {
        let (Ok(stage), Ok(_), Ok(log_entry), Ok(_), Ok(script_name), Ok(fragment_name)) =
            (c.u16(), c.i16(), c.i32(), c.u8(), c.wstring(), c.wstring())
        else {
            return QuestTail { fragment_script, fragments, ..QuestTail::default() };
        };
        fragments.push(QuestScriptFragment { stage, script_name, fragment_name, log_entry });
    }
    let Ok(alias_count) = c.u16() else {
        return QuestTail { fragment_script, fragments, ..QuestTail::default() };
    };
    let mut aliases = Vec::with_capacity(usize::from(alias_count));
    for _ in 0..alias_count {
        let Some(PropertyValue::Object { alias, .. }) = property_value(&mut c, 1, data.object_format) else {
            break;
        };
        let (Ok(version), Ok(object_format), Ok(count)) = (c.i16(), c.i16(), c.u16()) else {
            break;
        };
        let (scripts, clean) = scripts(&mut c, count, version, object_format);
        aliases.push(QuestAliasScripts {
            alias_id: alias,
            scripts: ScriptInstanceData { version, object_format, scripts },
        });
        if !clean {
            break;
        }
    }
    let exact = c.position() == section.len();
    QuestTail { fragment_script, fragments, aliases, exact }
}

/// Event that invokes one compiled Papyrus fragment attached to a `SCEN`.
///
/// Scene-wide begin/end fragments are selected by bit position in the VMAD
/// header. Phase fragments carry both an event flag and an authored phase
/// index. Unknown values are retained so later game-version work can inspect
/// them without changing the parser's recover-don't-crash contract.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SceneFragmentEvent {
    Begin,
    End,
    PhaseStart { phase_index: u8 },
    PhaseCompletion { phase_index: u8 },
    UnknownScene { flag_bit: u8 },
    UnknownPhase { flag: u8, phase_index: u8 },
}

/// One `SCEN` event → compiled Papyrus function binding.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SceneScriptFragment {
    pub event: SceneFragmentEvent,
    pub script_name: String,
    pub fragment_name: String,
}

/// Decode the trailing Skyrim `SCEN` fragment section of a complete VMAD.
///
/// The scripts prefix is skipped with [`ScriptInstanceData::parse_with_consumed`].
/// The remaining version-2 section stores scene-wide begin/end fragments,
/// followed by phase start/completion fragments. The layout follows xEdit's
/// `wbScriptFragmentsScen` definition and was cross-checked against vanilla
/// `Skyrim.esm` scene VMADs.
///
/// Graceful + conservative: short input or a non-version-2 section yields the
/// complete bindings decoded before the fault (or an empty vector when the
/// header itself cannot be trusted).
pub fn parse_scene_fragments(vmad: &[u8]) -> Vec<SceneScriptFragment> {
    // #2989 — same contract as `parse_quest_fragments`: no clean finish, no
    // fragment section.
    let (_, Some(consumed)) = ScriptInstanceData::parse_with_consumed(vmad) else {
        return Vec::new();
    };
    let Some(section) = vmad.get(consumed..) else {
        return Vec::new();
    };
    let mut c = SubReader::new(section);
    if c.u8().ok() != Some(2) {
        return Vec::new();
    }
    let Ok(scene_flags) = c.u8() else {
        return Vec::new();
    };
    let Ok(_file_name) = c.wstring() else {
        return Vec::new();
    };

    let mut out = Vec::new();
    for bit in 0u8..8 {
        if scene_flags & (1u8 << bit) == 0 {
            continue;
        }
        let Ok(_unknown) = c.u8() else { return out };
        let Ok(script_name) = c.wstring() else {
            return out;
        };
        let Ok(fragment_name) = c.wstring() else {
            return out;
        };
        let event = match bit {
            0 => SceneFragmentEvent::Begin,
            1 => SceneFragmentEvent::End,
            flag_bit => SceneFragmentEvent::UnknownScene { flag_bit },
        };
        out.push(SceneScriptFragment {
            event,
            script_name,
            fragment_name,
        });
    }

    let Ok(phase_count) = c.u16() else {
        return out;
    };
    out.reserve(phase_count as usize);
    for _ in 0..phase_count {
        let (Ok(flag), Ok(phase_index), Ok(_unknown_i16)) = (c.u8(), c.u8(), c.i16()) else {
            break;
        };
        let (Ok(_unknown_0), Ok(_unknown_1)) = (c.u8(), c.u8()) else {
            break;
        };
        let Ok(script_name) = c.wstring() else {
            break;
        };
        let Ok(fragment_name) = c.wstring() else {
            break;
        };
        let event = match flag {
            1 => SceneFragmentEvent::PhaseStart { phase_index },
            2 => SceneFragmentEvent::PhaseCompletion { phase_index },
            flag => SceneFragmentEvent::UnknownPhase { flag, phase_index },
        };
        out.push(SceneScriptFragment {
            event,
            script_name,
            fragment_name,
        });
    }
    out
}

/// One compiled Papyrus fragment bound to an `INFO` response, per xEdit's
/// `wbVMADFragmentedINFO` (TES5): the topic-info script carries a Begin
/// fragment (runs as the line starts) and/or an End fragment (runs when the
/// line is done), and the VMAD fragment section binds each to its compiled
/// function.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct InfoScriptFragment {
    /// `true` for the OnBegin binding (flags bit 0), `false` for OnEnd
    /// (bit 1) — the two the section models.
    pub on_begin: bool,
    /// The compiled `TIF_` topic-info script (e.g. `TIF__000D66E5` for a
    /// topic with no editor ID, `TIF_<editorid>_<formid>` otherwise).
    pub script_name: String,
    /// The compiled function name (`Fragment_N`).
    pub fragment_name: String,
}

/// Decode the trailing Skyrim `INFO` fragment section of a complete VMAD.
///
/// The scripts prefix is skipped with [`ScriptInstanceData::parse_with_consumed`].
/// The remaining version-2 section stores an OnBegin/OnEnd flags byte and the
/// u16-length FileName, then one entry per set flag **ordered OnBegin, OnEnd**
/// (xEdit: "Do NOT sort, ordered OnBegin, OnEnd"), each `{u8 unknown,
/// ScriptName, FragmentName}`. Layout per xEdit `wbVMADFragmentedINFO`
/// (`wbDefinitionsTES5.pas`), cross-checked against vanilla `Skyrim.esm`:
/// 5 257 of 31 465 INFOs carry a VMAD (1 234 OnBegin-only, 3 773 OnEnd-only,
/// 250 both), and every sampled MS01 entry decodes to a `TIF_` script name
/// plus a `Fragment_N` function with the section consuming its bytes exactly.
///
/// Graceful + conservative: short input or a non-version-2 section (FO4's
/// differing shape — its own derivation under the no-guessing policy) yields
/// whatever decoded before the fault, or an empty vector when the header
/// cannot be trusted. Same recover-don't-crash contract as the quest/scene
/// sibling decoders.
pub fn parse_info_fragments(vmad: &[u8]) -> Vec<InfoScriptFragment> {
    // #2989 — same contract as `parse_quest_fragments`: no clean finish, no
    // fragment section.
    let (_, Some(consumed)) = ScriptInstanceData::parse_with_consumed(vmad) else {
        return Vec::new();
    };
    let Some(section) = vmad.get(consumed..) else {
        return Vec::new();
    };
    let mut c = SubReader::new(section);
    if c.u8().ok() != Some(2) {
        return Vec::new();
    }
    let Ok(flags) = c.u8() else {
        return Vec::new();
    };
    let Ok(_file_name) = c.wstring() else {
        return Vec::new();
    };
    let mut out = Vec::new();
    // One entry per set flag, OnBegin (bit 0) first — the array's own order
    // is authoritative per the definition, so read exactly that many entries.
    let entries = usize::from(flags & 0b1 != 0) + usize::from(flags & 0b10 != 0);
    for index in 0..entries {
        let Ok(_unknown) = c.u8() else { break };
        let (Ok(script_name), Ok(fragment_name)) = (c.wstring(), c.wstring()) else {
            break;
        };
        out.push(InfoScriptFragment {
            on_begin: index == 0 && flags & 0b1 != 0,
            script_name,
            fragment_name,
        });
    }
    out
}

/// When a package fragment runs (CK *Package Fragments*: "when the package
/// begins, when the package ends, and when the package changes").
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum PackageFragmentEvent {
    Begin,
    /// The package ended normally.
    End,
    /// The package ended or was preempted.
    Change,
}

/// One package (`PACK`) fragment binding: a `PF_` script's `Fragment_N`
/// and the event it runs on.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct PackageScriptFragment {
    pub event: PackageFragmentEvent,
    pub script_name: String,
    pub fragment_name: String,
}

/// Decode a `PACK` `VMAD` fragment section (xEdit `wbScriptFragmentsPack`):
/// version `2`, a flags byte (1 = OnBegin, 2 = OnEnd, 4 = OnChange), the
/// script file name, then one fragment entry per set flag in that order —
/// each an unknown byte, a script name and a fragment name.
pub fn parse_package_fragments(vmad: &[u8]) -> Vec<PackageScriptFragment> {
    let (_, Some(consumed)) = ScriptInstanceData::parse_with_consumed(vmad) else {
        return Vec::new();
    };
    let Some(section) = vmad.get(consumed..) else {
        return Vec::new();
    };
    let mut c = SubReader::new(section);
    if c.u8().ok() != Some(2) {
        return Vec::new();
    }
    let Ok(flags) = c.u8() else {
        return Vec::new();
    };
    let Ok(_file_name) = c.wstring() else {
        return Vec::new();
    };
    let events = [
        (0b001, PackageFragmentEvent::Begin),
        (0b010, PackageFragmentEvent::End),
        (0b100, PackageFragmentEvent::Change),
    ];
    let mut out = Vec::new();
    for (_, event) in events.into_iter().filter(|(bit, _)| flags & bit != 0) {
        let Ok(_unknown) = c.u8() else { break };
        let (Ok(script_name), Ok(fragment_name)) = (c.wstring(), c.wstring()) else {
            break;
        };
        out.push(PackageScriptFragment {
            event,
            script_name,
            fragment_name,
        });
    }
    out
}

/// One indexed fragment binding of a `TERM` or `PERK` `VMAD`: the menu item a
/// `Fragment_Terminal_NN` runs for, or the perk entry a `Fragment_Entry_NN` runs
/// for, with the script and function that implement it.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct IndexedScriptFragment {
    /// The xEdit "Fragment Index": a terminal menu item's `ITID` (which the
    /// function name `Fragment_Terminal_NN` repeats), or a perk entry's `EPFB`
    /// "Perk Entry ID" (`Fragment_Entry_NN`).
    pub index: u32,
    pub script_name: String,
    pub fragment_name: String,
}

/// Decode a `TERM` (and `PERK`) `VMAD` fragment section in the Fallout 4 /
/// Starfield layout (xEdit `wbVMADFragmentedPERK`, "same fragments format as in
/// PERK"): an `s8` version, the fragment script's own entry (name, status byte,
/// property table), a `u16` count, then per fragment a `u32` index, an unknown
/// byte, the script name and the fragment name.
pub fn parse_indexed_fragments(vmad: &[u8]) -> Vec<IndexedScriptFragment> {
    let (data, Some(consumed)) = ScriptInstanceData::parse_with_consumed(vmad) else {
        return Vec::new();
    };
    let Some(section) = vmad.get(consumed..) else {
        return Vec::new();
    };
    let mut c = SubReader::new(section);
    if c.u8().is_err() {
        return Vec::new();
    }
    let (_, clean) = scripts(&mut c, 1, data.version, data.object_format);
    if !clean {
        return Vec::new();
    }
    let Ok(count) = c.u16() else {
        return Vec::new();
    };
    let mut out = Vec::with_capacity(usize::from(count));
    for _ in 0..count {
        let (Ok(index), Ok(_unknown), Ok(script_name), Ok(fragment_name)) =
            (c.u32(), c.u8(), c.wstring(), c.wstring())
        else {
            break;
        };
        out.push(IndexedScriptFragment { index, script_name, fragment_name });
    }
    out
}

/// Decode a Skyrim `PERK` `VMAD` fragment section (xEdit TES5 `wbVMADFragmentedPERK`): after the script table,
/// an `s8` version, the fragment file name, then a `u16` count of fragments, each a `u32` "Fragment Index", one
/// unknown byte, the script name and the fragment name. Unlike the Fallout 4 / Starfield form there is no script
/// entry in the section (PERK-DEC-011).
pub fn parse_skyrim_perk_fragments(vmad: &[u8]) -> Vec<IndexedScriptFragment> {
    let (_, Some(consumed)) = ScriptInstanceData::parse_with_consumed(vmad) else {
        return Vec::new();
    };
    let Some(section) = vmad.get(consumed..) else {
        return Vec::new();
    };
    let mut c = SubReader::new(section);
    let (Ok(_version), Ok(_file_name), Ok(count)) = (c.u8(), c.wstring(), c.u16()) else {
        return Vec::new();
    };
    let mut out = Vec::with_capacity(usize::from(count));
    for _ in 0..count {
        let (Ok(index), Ok(_unknown), Ok(script_name), Ok(fragment_name)) =
            (c.u32(), c.u8(), c.wstring(), c.wstring())
        else {
            break;
        };
        out.push(IndexedScriptFragment { index, script_name, fragment_name });
    }
    out
}

/// `count` script entries: name, status byte (version 4+), and the
/// property table. The bool is `false` when a truncated entry or a
/// property of unknowable width ended the decode early (what decoded is
/// kept).
fn scripts(c: &mut SubReader<'_>, count: u16, version: i16, object_format: i16) -> (Vec<ScriptInstance>, bool) {
    let mut scripts = Vec::new();
    let has_status = version >= 4;
    for _ in 0..count {
        let Ok(name) = c.wstring() else {
            return (scripts, false);
        };
        let status = if has_status { c.u8().unwrap_or(0) } else { 0 };
        let Ok(prop_count) = c.u16() else {
            return (scripts, false);
        };
        let mut properties = Vec::with_capacity(prop_count as usize);
        let mut script_ok = true;
        for _ in 0..prop_count {
            let Ok(pname) = c.wstring() else {
                script_ok = false;
                break;
            };
            let Ok(ptype) = c.u8() else {
                script_ok = false;
                break;
            };
            let pstatus = if has_status { c.u8().unwrap_or(0) } else { 0 };
            match property_value(c, ptype, object_format) {
                Some(value @ PropertyValue::Unknown(_)) => {
                    // Width of an unknown type is unknowable — keep
                    // what we have and stop this script's props.
                    properties.push(ScriptProperty {
                        name: pname,
                        status: pstatus,
                        value,
                    });
                    script_ok = false;
                    break;
                }
                Some(value) => properties.push(ScriptProperty {
                    name: pname,
                    status: pstatus,
                    value,
                }),
                None => {
                    script_ok = false;
                    break;
                }
            }
        }
        scripts.push(ScriptInstance {
            name,
            status,
            properties,
        });
        if !script_ok {
            return (scripts, false);
        }
    }
    (scripts, true)
}

/// Decode one property value by type tag + object format.
fn property_value(c: &mut SubReader<'_>, ptype: u8, object_format: i16) -> Option<PropertyValue> {
    Some(match ptype {
        1 => {
            // Object: byte order flips with objectFormat.
            let (form_id, alias) = if object_format == 1 {
                let f = c.u32().ok()?;
                let a = c.i16().ok()?;
                let _unused = c.u16().ok()?;
                (f, a)
            } else {
                let _unused = c.u16().ok()?;
                let a = c.i16().ok()?;
                let f = c.u32().ok()?;
                (f, a)
            };
            PropertyValue::Object { form_id, alias }
        }
        2 => PropertyValue::String(c.wstring().ok()?),
        3 => PropertyValue::Int32(c.i32().ok()?),
        4 => PropertyValue::Float(c.f32().ok()?),
        5 => PropertyValue::Bool(c.u8().ok()? != 0),
        7 => struct_value(c, object_format)?,
        11..=15 | 17 => {
            // Array of the base type (11 → 1, 12 → 2, …, 17 → 7).
            let base = ptype - 10;
            let count = c.u32().ok()?;
            let mut items = Vec::with_capacity(count.min(4096) as usize);
            for _ in 0..count {
                match property_value(c, base, object_format)? {
                    v @ PropertyValue::Unknown(_) => return Some(v),
                    v => items.push(v),
                }
            }
            PropertyValue::Array(items)
        }
        other => PropertyValue::Unknown(other),
    })
}

/// A [`PropertyValue::Struct`]: a u32 count of named, typed members.
fn struct_value(c: &mut SubReader<'_>, object_format: i16) -> Option<PropertyValue> {
    let count = c.u32().ok()?;
    let mut members = Vec::with_capacity(count.min(256) as usize);
    for _ in 0..count {
        let name = c.wstring().ok()?;
        let ty = c.u8().ok()?;
        let flags = c.u8().ok()?;
        match property_value(c, ty, object_format)? {
            // A member of unknowable width ends the whole value.
            v @ PropertyValue::Unknown(_) => return Some(v),
            value => members.push(StructMember { name, flags, value }),
        }
    }
    Some(PropertyValue::Struct(members))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// One script entry: `name`, its status byte and an Int property.
    fn push_script(v: &mut Vec<u8>, name: &str, property: &str, value: i32) {
        push_wstring(v, name);
        v.push(0); // status
        v.extend_from_slice(&1u16.to_le_bytes());
        push_wstring(v, property);
        v.push(3); // Int32
        v.push(1); // property status
        v.extend_from_slice(&value.to_le_bytes());
    }

    /// An alias object: `{u16 unused, i16 alias, u32 quest}` (object format 2).
    fn push_alias_object(v: &mut Vec<u8>, alias: i16, quest: u32) {
        v.extend_from_slice(&0u16.to_le_bytes());
        v.extend_from_slice(&alias.to_le_bytes());
        v.extend_from_slice(&quest.to_le_bytes());
    }

    /// The QUST `VMAD` alias section, Skyrim shape (version 5): the fragment
    /// script is named by the file name alone.
    #[test]
    fn quest_alias_scripts_decode_after_the_skyrim_fragment_section() {
        let mut vmad = Vec::new();
        vmad.extend_from_slice(&5i16.to_le_bytes());
        vmad.extend_from_slice(&2i16.to_le_bytes());
        vmad.extend_from_slice(&0u16.to_le_bytes()); // no quest scripts
        vmad.push(2); // fragment header
        vmad.extend_from_slice(&1u16.to_le_bytes());
        push_wstring(&mut vmad, "QF_Test_00001234");
        vmad.extend_from_slice(&30u16.to_le_bytes());
        vmad.extend_from_slice(&0i16.to_le_bytes());
        vmad.extend_from_slice(&0i32.to_le_bytes());
        vmad.push(1);
        push_wstring(&mut vmad, "QF_Test_00001234");
        push_wstring(&mut vmad, "Fragment_4");
        vmad.extend_from_slice(&2u16.to_le_bytes()); // two aliases
        for (alias, name, value) in [(3i16, "WEAliasScript", 7), (9, "SwapAliasOnDeath", -1)] {
            push_alias_object(&mut vmad, alias, 0x1234);
            vmad.extend_from_slice(&5i16.to_le_bytes());
            vmad.extend_from_slice(&2i16.to_le_bytes());
            vmad.extend_from_slice(&1u16.to_le_bytes());
            push_script(&mut vmad, name, "Count", value);
        }
        let (aliases, exact) = quest_alias_section(&vmad);
        assert!(exact, "the section is walked to the last byte");
        assert_eq!(aliases.len(), 2);
        assert_eq!(aliases[0].alias_id, 3);
        assert_eq!(aliases[0].scripts.scripts[0].name, "WEAliasScript");
        assert_eq!(aliases[0].scripts.scripts[0].properties[0].value, PropertyValue::Int32(7));
        assert_eq!(aliases[1].alias_id, 9);
        assert_eq!(aliases[1].scripts.scripts[0].properties[0].value, PropertyValue::Int32(-1));
    }

    /// Fallout 4 (version 6) embeds the fragment script's flags and properties
    /// after its name.
    #[test]
    fn quest_alias_scripts_skip_the_fallout4_fragment_script_data() {
        let mut vmad = Vec::new();
        vmad.extend_from_slice(&6i16.to_le_bytes());
        vmad.extend_from_slice(&2i16.to_le_bytes());
        vmad.extend_from_slice(&0u16.to_le_bytes());
        vmad.push(2);
        vmad.extend_from_slice(&1u16.to_le_bytes());
        push_wstring(&mut vmad, "Fragments:Quests:QF_Test_00001234");
        vmad.push(0); // script flags
        vmad.extend_from_slice(&1u16.to_le_bytes());
        push_wstring(&mut vmad, "Alias_Boss");
        vmad.push(1); // Object
        vmad.push(1); // property status
        push_alias_object(&mut vmad, 4, 0x1234);
        vmad.extend_from_slice(&10u16.to_le_bytes());
        vmad.extend_from_slice(&0i16.to_le_bytes());
        vmad.extend_from_slice(&0i32.to_le_bytes());
        vmad.push(1);
        push_wstring(&mut vmad, "Fragments:Quests:QF_Test_00001234");
        push_wstring(&mut vmad, "Fragment_2");
        vmad.extend_from_slice(&1u16.to_le_bytes());
        push_alias_object(&mut vmad, 4, 0x1234);
        vmad.extend_from_slice(&6i16.to_le_bytes());
        vmad.extend_from_slice(&2i16.to_le_bytes());
        vmad.extend_from_slice(&1u16.to_le_bytes());
        push_script(&mut vmad, "DefaultAliasOnDeath", "Flag", 1);
        let (aliases, exact) = quest_alias_section(&vmad);
        assert!(exact);
        assert_eq!(aliases.len(), 1);
        assert_eq!(aliases[0].alias_id, 4);
        assert_eq!(aliases[0].scripts.version, 6);
        assert_eq!(aliases[0].scripts.scripts[0].name, "DefaultAliasOnDeath");
    }

    /// A quest with only attached scripts has no alias section.
    #[test]
    fn a_quest_vmad_without_a_fragment_section_has_no_alias_scripts() {
        let mut vmad = Vec::new();
        vmad.extend_from_slice(&5i16.to_le_bytes());
        vmad.extend_from_slice(&2i16.to_le_bytes());
        vmad.extend_from_slice(&0u16.to_le_bytes());
        assert!(parse_quest_alias_scripts(&vmad).is_empty());
    }

    // Synthetic Skyrim-shape VMAD: version 5, objectFormat 2, one script
    // "TestScript" with one Object property "MyQuest" → FormID 0x000242af
    // alias -1. Mirrors the real `Skyrim.esm` ACTI layout the decoder was
    // derived from.
    fn synthetic_vmad() -> Vec<u8> {
        synthetic_vmad_with_form_id(0x0002_42af)
    }

    fn synthetic_vmad_with_form_id(form_id: u32) -> Vec<u8> {
        let mut v = Vec::new();
        v.extend_from_slice(&5i16.to_le_bytes()); // version
        v.extend_from_slice(&2i16.to_le_bytes()); // objectFormat
        v.extend_from_slice(&1u16.to_le_bytes()); // scriptCount
                                                  // script
        let name = b"TestScript";
        v.extend_from_slice(&(name.len() as u16).to_le_bytes());
        v.extend_from_slice(name);
        v.push(0); // script status (version >= 4)
        v.extend_from_slice(&1u16.to_le_bytes()); // propCount
                                                  // property: Object "MyQuest"
        let pname = b"MyQuest";
        v.extend_from_slice(&(pname.len() as u16).to_le_bytes());
        v.extend_from_slice(pname);
        v.push(1); // type = Object
        v.push(1); // prop status
        v.extend_from_slice(&0u16.to_le_bytes()); // unused (objectFormat 2)
        v.extend_from_slice(&(-1i16).to_le_bytes()); // alias
        v.extend_from_slice(&form_id.to_le_bytes()); // formId
        v
    }

    #[test]
    fn decodes_synthetic_skyrim_vmad() {
        let v = synthetic_vmad();
        let d = ScriptInstanceData::parse(&v);
        assert_eq!(d.version, 5);
        assert_eq!(d.object_format, 2);
        assert!(d.has_script());
        assert_eq!(d.scripts.len(), 1);
        let s = d
            .script("testscript")
            .expect("case-insensitive script lookup");
        assert_eq!(s.name, "TestScript");
        assert_eq!(s.properties.len(), 1);
        assert_eq!(s.object_form_id("MyQuest"), Some(0x0002_42af));
        match &s.property("myquest").unwrap().value {
            PropertyValue::Object { form_id, alias } => {
                assert_eq!(*form_id, 0x0002_42af);
                assert_eq!(*alias, -1);
            }
            other => panic!("expected Object, got {other:?}"),
        }
    }

    /// #5971 — an unset object property is stored as form 0 (the null
    /// object). It must read as absent, so a consumer skips the effect
    /// instead of acting on form 0.
    #[test]
    fn a_null_object_property_reads_as_absent() {
        let d = ScriptInstanceData::parse(&synthetic_vmad_with_form_id(0));
        let script = &d.scripts[0];
        assert!(
            matches!(
                script.property("MyQuest").unwrap().value,
                PropertyValue::Object { form_id: 0, alias: -1 }
            ),
            "the property itself still decodes as the null object"
        );
        assert_eq!(script.object_form_id("MyQuest"), None);
        // A set property is unaffected.
        let set = ScriptInstanceData::parse(&synthetic_vmad_with_form_id(0x0002_42AF));
        assert_eq!(set.scripts[0].object_form_id("MyQuest"), Some(0x0002_42AF));
    }

    #[test]
    fn object_properties_remap_to_global_load_order_space() {
        // One declared master means raw mod index 1 is a self-reference.
        // Load the plugin at global regular slot 2 so identity-remap bugs
        // cannot make this test pass accidentally.
        let remap = Some(crate::esm::reader::FormIdRemap::regular(2, vec![0]));
        let d =
            ScriptInstanceData::parse_with_remap(&synthetic_vmad_with_form_id(0x0102_42AF), &remap);
        assert_eq!(d.scripts[0].object_form_id("MyQuest"), Some(0x0202_42AF));
    }

    #[test]
    fn object_arrays_remap_recursively_and_preserve_null() {
        let mut v = Vec::new();
        v.extend_from_slice(&5i16.to_le_bytes()); // version
        v.extend_from_slice(&2i16.to_le_bytes()); // objectFormat
        v.extend_from_slice(&1u16.to_le_bytes()); // scriptCount
        v.extend_from_slice(&1u16.to_le_bytes());
        v.extend_from_slice(b"S");
        v.push(0); // script status
        v.extend_from_slice(&1u16.to_le_bytes()); // propCount
        v.extend_from_slice(&1u16.to_le_bytes());
        v.extend_from_slice(b"A");
        v.push(11); // Object array
        v.push(0); // property status
        v.extend_from_slice(&2u32.to_le_bytes()); // element count
        for form_id in [0u32, 0x0100_1234] {
            v.extend_from_slice(&0u16.to_le_bytes());
            v.extend_from_slice(&(-1i16).to_le_bytes());
            v.extend_from_slice(&form_id.to_le_bytes());
        }

        let remap = Some(crate::esm::reader::FormIdRemap::regular(2, vec![0]));
        let d = ScriptInstanceData::parse_with_remap(&v, &remap);
        let PropertyValue::Array(values) = &d.scripts[0].property("A").unwrap().value else {
            panic!("expected Object array")
        };
        assert_eq!(
            values,
            &vec![
                PropertyValue::Object {
                    form_id: 0,
                    alias: -1,
                },
                PropertyValue::Object {
                    form_id: 0x0200_1234,
                    alias: -1,
                },
            ]
        );
    }

    #[test]
    fn empty_or_truncated_vmad_is_graceful() {
        assert!(!ScriptInstanceData::parse(&[]).has_script());
        // version + objectFormat present, scriptCount says 1 but the
        // script body is truncated → no script, no panic.
        let mut v = Vec::new();
        v.extend_from_slice(&5i16.to_le_bytes());
        v.extend_from_slice(&2i16.to_le_bytes());
        v.extend_from_slice(&1u16.to_le_bytes());
        let d = ScriptInstanceData::parse(&v);
        assert_eq!(d.version, 5);
        assert!(!d.has_script());
    }

    /// Real-data regression fixture: the `WinterholdJailTriggerScript`
    /// ACTI VMAD from vanilla `Skyrim.esm` (136 bytes, captured verbatim).
    /// This is the empirical record the layout was derived from — pinning
    /// it here makes the real-data validation a permanent guard rather
    /// than a one-off external decode. version 5 / objectFormat 2, one
    /// script, three Object (faction/ref) properties.
    const WINTERHOLD_JAIL_VMAD_HEX: &str = "0500020001001b0057696e746572686f6c644a61696c547269676765725363726970740003000d00506c6179657246616374696f6e01010000ffffb10d00001c0057696e746572686f6c644a61696c4578744174726f6e61636852656601010000ffff4a620900150057696e746572686f6c644a61696c46616374696f6e01010000ffffa80e0000";

    fn from_hex(s: &str) -> Vec<u8> {
        (0..s.len())
            .step_by(2)
            .map(|i| u8::from_str_radix(&s[i..i + 2], 16).unwrap())
            .collect()
    }

    #[test]
    fn decodes_real_skyrim_acti_vmad_fixture() {
        let bytes = from_hex(WINTERHOLD_JAIL_VMAD_HEX);
        assert_eq!(bytes.len(), 136);
        let d = ScriptInstanceData::parse(&bytes);
        assert_eq!(d.version, 5);
        assert_eq!(d.object_format, 2);
        assert_eq!(d.scripts.len(), 1);
        let s = &d.scripts[0];
        assert_eq!(s.name, "WinterholdJailTriggerScript");
        assert_eq!(s.properties.len(), 3);
        assert_eq!(s.object_form_id("PlayerFaction"), Some(0x0000_0db1));
        assert_eq!(
            s.object_form_id("WinterholdJailExtAtronachRef"),
            Some(0x0009_624a)
        );
        assert_eq!(s.object_form_id("WinterholdJailFaction"), Some(0x0000_0ea8));
        // All three are non-alias-bound (alias = -1).
        for p in &s.properties {
            match p.value {
                PropertyValue::Object { alias, .. } => assert_eq!(alias, -1),
                ref other => panic!("expected Object, got {other:?}"),
            }
        }
    }

    #[test]
    fn scalar_property_types_decode() {
        // version 2 (no status bytes), objectFormat 2, one script with
        // Int32 / Float / Bool properties.
        let mut v = Vec::new();
        v.extend_from_slice(&2i16.to_le_bytes()); // version (< 4 → no status)
        v.extend_from_slice(&2i16.to_le_bytes());
        v.extend_from_slice(&1u16.to_le_bytes());
        let name = b"S";
        v.extend_from_slice(&(name.len() as u16).to_le_bytes());
        v.extend_from_slice(name);
        // no status byte (version < 4)
        v.extend_from_slice(&3u16.to_le_bytes()); // propCount
        for (pn, ty, bytes) in [
            (&b"I"[..], 3u8, 42i32.to_le_bytes().to_vec()),
            (&b"F"[..], 4u8, 1.5f32.to_le_bytes().to_vec()),
            (&b"B"[..], 5u8, vec![1u8]),
        ] {
            v.extend_from_slice(&(pn.len() as u16).to_le_bytes());
            v.extend_from_slice(pn);
            v.push(ty);
            // no per-prop status (version < 4)
            v.extend_from_slice(&bytes);
        }
        let d = ScriptInstanceData::parse(&v);
        let s = &d.scripts[0];
        assert_eq!(s.property("I").unwrap().value, PropertyValue::Int32(42));
        assert_eq!(s.property("F").unwrap().value, PropertyValue::Float(1.5));
        assert_eq!(s.property("B").unwrap().value, PropertyValue::Bool(true));
    }

    // ---- QUST fragment section ----------------------------------------

    /// A minimal, valid empty scripts section (version 5, objectFormat 2,
    /// zero scripts) — 6 bytes. `parse_with_consumed` stops right after
    /// it, so a fragment section appended here starts at offset 6. Real
    /// QUST VMADs carry a populated scripts section first; the fragment
    /// decoder only cares where it *ends*, so an empty one exercises the
    /// same seek-past-scripts path.
    fn empty_scripts_prefix() -> Vec<u8> {
        let mut v = Vec::new();
        v.extend_from_slice(&5i16.to_le_bytes()); // version
        v.extend_from_slice(&2i16.to_le_bytes()); // objectFormat
        v.extend_from_slice(&0u16.to_le_bytes()); // scriptCount = 0
        v
    }

    /// Build a QUST fragment section per the derived layout.
    fn fragment_section(file_name: &str, frags: &[(u16, &str, &str)]) -> Vec<u8> {
        let mut v = Vec::new();
        v.push(2u8); // version
        v.extend_from_slice(&(frags.len() as u16).to_le_bytes());
        v.extend_from_slice(&(file_name.len() as u16).to_le_bytes());
        v.extend_from_slice(file_name.as_bytes());
        for (stage, script, frag) in frags {
            v.extend_from_slice(&stage.to_le_bytes());
            v.extend_from_slice(&0i16.to_le_bytes()); // unk0
            v.extend_from_slice(&0i32.to_le_bytes()); // stageIndex/logentry
            v.push(1u8); // flags
            v.extend_from_slice(&(script.len() as u16).to_le_bytes());
            v.extend_from_slice(script.as_bytes());
            v.extend_from_slice(&(frag.len() as u16).to_le_bytes());
            v.extend_from_slice(frag.as_bytes());
        }
        v.extend_from_slice(&0u16.to_le_bytes()); // aliasCount = 0
        v
    }

    /// The real `DA08FriendKill` (`0010FAEE`) fragment section from
    /// `Skyrim.esm` — 82 bytes, one fragment (stage 0 → `Fragment_2`),
    /// captured via `examples/dump_qust_vmad_fragments.rs`. Ground-truth
    /// fidelity fixture for the empirically-derived layout.
    const DA08_FRAGMENT_SECTION_HEX: &str = "0201001a0051465f4441303846726965\
6e644b696c6c5f303031304641454500\
00000000000000011a0051465f444130\
38467269656e644b696c6c5f30303130\
464145450a00467261676d656e745f32\
0000";

    #[test]
    fn decodes_real_skyrim_qust_fragment_section() {
        let mut vmad = empty_scripts_prefix();
        let frag = from_hex(DA08_FRAGMENT_SECTION_HEX);
        assert_eq!(frag.len(), 82);
        vmad.extend_from_slice(&frag);

        let frags = parse_quest_fragments(&vmad);
        assert_eq!(frags.len(), 1);
        assert_eq!(frags[0].stage, 0);
        assert_eq!(frags[0].script_name, "QF_DA08FriendKill_0010FAEE");
        assert_eq!(frags[0].fragment_name, "Fragment_2");
    }

    /// #7714 — the `i32` after the stage is the stage log entry the fragment binds to (xEdit "Log
    /// Entry"; MQ101 stage 0 binds `Fragment_27` / `Fragment_156` to entries 3 and 4).
    #[test]
    fn keeps_the_log_entry_each_fragment_binds_to() {
        let name = "QF_MQ101_0003372B";
        let mut section = vec![2u8];
        section.extend_from_slice(&3u16.to_le_bytes());
        section.extend_from_slice(&(name.len() as u16).to_le_bytes());
        section.extend_from_slice(name.as_bytes());
        for (stage, entry, frag) in [(0u16, 3i32, "Fragment_27"), (0, 4, "Fragment_156"), (75, 0, "Fragment_13")] {
            section.extend_from_slice(&stage.to_le_bytes());
            section.extend_from_slice(&0i16.to_le_bytes());
            section.extend_from_slice(&entry.to_le_bytes());
            section.push(1u8);
            section.extend_from_slice(&(name.len() as u16).to_le_bytes());
            section.extend_from_slice(name.as_bytes());
            section.extend_from_slice(&(frag.len() as u16).to_le_bytes());
            section.extend_from_slice(frag.as_bytes());
        }
        section.extend_from_slice(&0u16.to_le_bytes()); // aliasCount
        let mut vmad = empty_scripts_prefix();
        vmad.extend_from_slice(&section);

        let bound: Vec<_> = parse_quest_fragments(&vmad)
            .into_iter()
            .map(|f| (f.stage, f.log_entry, f.fragment_name))
            .collect();
        assert_eq!(
            bound,
            [
                (0, 3, "Fragment_27".to_owned()),
                (0, 4, "Fragment_156".to_owned()),
                (75, 0, "Fragment_13".to_owned()),
            ]
        );
    }

    #[test]
    fn decodes_multi_fragment_section_preserving_stage_binding() {
        // Mirrors the real DA15Return shape: three fragments, stages out
        // of authoring/name order — the stage u16 is authoritative, NOT
        // the Fragment_N ordinal.
        let mut vmad = empty_scripts_prefix();
        vmad.extend_from_slice(&fragment_section(
            "QF_DA15Return_0010FF8F",
            &[
                (0, "QF_DA15Return_0010FF8F", "Fragment_6"),
                (200, "QF_DA15Return_0010FF8F", "Fragment_3"),
                (10, "QF_DA15Return_0010FF8F", "Fragment_5"),
            ],
        ));
        let frags = parse_quest_fragments(&vmad);
        assert_eq!(frags.len(), 3);
        assert_eq!(
            (frags[0].stage, &*frags[0].fragment_name),
            (0, "Fragment_6")
        );
        assert_eq!(
            (frags[1].stage, &*frags[1].fragment_name),
            (200, "Fragment_3")
        );
        assert_eq!(
            (frags[2].stage, &*frags[2].fragment_name),
            (10, "Fragment_5")
        );
    }

    #[test]
    fn declines_non_version_2_fragment_section() {
        // A version byte the layout wasn't derived against (e.g. FO4's
        // differing shape) declines rather than misreads.
        let mut vmad = empty_scripts_prefix();
        let mut section = fragment_section("QF_X_0", &[(0, "QF_X_0", "Fragment_0")]);
        section[0] = 5; // corrupt the fragment version
        vmad.extend_from_slice(&section);
        assert!(parse_quest_fragments(&vmad).is_empty());
    }

    #[test]
    fn object_only_vmad_yields_no_fragments() {
        // A real ACTI-shaped VMAD (scripts only, no fragment section)
        // returns no fragments — the consumed offset lands at the end.
        let bytes = from_hex(WINTERHOLD_JAIL_VMAD_HEX);
        assert!(parse_quest_fragments(&bytes).is_empty());
    }

    #[test]
    fn truncated_fragment_section_recovers_gracefully() {
        // Cut a valid two-fragment section mid-way through the second
        // fragment: the first fragment survives, decode stops cleanly.
        let mut vmad = empty_scripts_prefix();
        let section = fragment_section(
            "QF_Y_0",
            &[(1, "QF_Y_0", "Fragment_0"), (2, "QF_Y_0", "Fragment_1")],
        );
        // Keep the prefix + the whole first fragment + a few bytes of the
        // second (enough to read its stage, not its strings).
        let keep = vmad.len() + section.len() - 10;
        vmad.extend_from_slice(&section);
        vmad.truncate(keep);
        let frags = parse_quest_fragments(&vmad);
        assert_eq!(frags.len(), 1);
        assert_eq!(frags[0].fragment_name, "Fragment_0");
    }

    /// #2989 / ESM-2026-08-16-D2-01 — a scripts section that broke off
    /// mid-decode has no section boundary, so neither fragment decoder may
    /// seek into its tail.
    ///
    /// Pre-fix both seeked unconditionally: the sole protection against
    /// reading a truncated scripts section's tail as a fragment table was the
    /// `version == 2` byte test, which passes 1 time in 256 by chance. The
    /// fixture below is built to pass exactly that test, so it fails against
    /// the old code and passes against the new.
    #[test]
    fn a_truncated_scripts_section_yields_no_fragments_even_when_its_tail_looks_valid() {
        // A scripts header claiming one script, then a name whose declared
        // length runs past the end of the data: `wstring()` returns None and
        // the decode breaks gracefully mid-script.
        let mut vmad = Vec::new();
        vmad.extend_from_slice(&5i16.to_le_bytes()); // version
        vmad.extend_from_slice(&2i16.to_le_bytes()); // objectFormat
        vmad.extend_from_slice(&1u16.to_le_bytes()); // scriptCount = 1
        vmad.extend_from_slice(&64u16.to_le_bytes()); // name length, unbacked
        let broke_at = vmad.len();

        // The garbage tail. Its first byte is 2 — the fragment version the
        // decoders accept — followed by a plausible count and filename, i.e.
        // the 1-in-256 coincidence the old code had no other defence against.
        let mut tail = fragment_section("QF_Z_0", &[(3, "QF_Z_0", "Fragment_0")]);
        assert_eq!(tail[0], 2, "the fixture must hit the version test");
        vmad.append(&mut tail);

        // The defect itself first: pre-fix, `c.pos` after the graceful break
        // landed exactly on this tail, so both decoders read it as a section.
        assert!(
            parse_quest_fragments(&vmad).is_empty(),
            "the QUST decoder seeked into a truncated scripts section's tail"
        );
        assert!(
            parse_scene_fragments(&vmad).is_empty(),
            "the SCEN decoder seeked into a truncated scripts section's tail"
        );

        let (scripts, clean_end) = ScriptInstanceData::parse_with_consumed(&vmad);
        assert_eq!(
            clean_end, None,
            "a scripts section that breaks mid-script has no boundary to report"
        );
        // The graceful decode still returns what it read — the signal is
        // separate from the data, which is the whole point of the fix.
        assert_eq!(scripts.version, 5);
        assert!(scripts.scripts.is_empty());

        // Proof the fixture is live rather than vacuous: the very same tail,
        // placed after a scripts section that DOES finish cleanly, decodes.
        let mut valid = empty_scripts_prefix();
        assert_eq!(valid.len(), broke_at - 2);
        valid.extend_from_slice(&fragment_section("QF_Z_0", &[(3, "QF_Z_0", "Fragment_0")]));
        let frags = parse_quest_fragments(&valid);
        assert_eq!(frags.len(), 1);
        assert_eq!(frags[0].stage, 3);
    }

    /// The clean-finish signal is not "consumed == data.len()": an object
    /// VMAD ends exactly at the boundary, while a QUST VMAD finishes cleanly
    /// with a whole fragment section still ahead of the cursor. Both are
    /// `Some`, which is why the fix needed a separate channel rather than a
    /// length comparison at the call sites.
    #[test]
    fn a_clean_finish_is_reported_whether_or_not_bytes_remain() {
        let object_only = from_hex(WINTERHOLD_JAIL_VMAD_HEX);
        let (_, clean_end) = ScriptInstanceData::parse_with_consumed(&object_only);
        assert_eq!(clean_end, Some(object_only.len()));

        let mut with_fragments = empty_scripts_prefix();
        let prefix_len = with_fragments.len();
        with_fragments
            .extend_from_slice(&fragment_section("QF_W_0", &[(7, "QF_W_0", "Fragment_0")]));
        let (_, clean_end) = ScriptInstanceData::parse_with_consumed(&with_fragments);
        assert_eq!(clean_end, Some(prefix_len));
        assert!(prefix_len < with_fragments.len());
    }

    /// FO4 struct (7) and array-of-struct (17) properties decode by xEdit's
    /// `wbScriptPropertyStruct` layout, and the properties after them still
    /// decode.
    #[test]
    fn struct_properties_decode_and_the_rest_follow() {
        let mut v = Vec::new();
        v.extend_from_slice(&6i16.to_le_bytes()); // version
        v.extend_from_slice(&2i16.to_le_bytes()); // object format
        v.extend_from_slice(&1u16.to_le_bytes()); // scripts
        push_wstring(&mut v, "WorkshopScript");
        v.push(0); // script status
        v.extend_from_slice(&3u16.to_le_bytes()); // properties
        let object = |v: &mut Vec<u8>, form: u32| {
            v.extend_from_slice(&0u16.to_le_bytes());
            v.extend_from_slice(&(-1i16).to_le_bytes());
            v.extend_from_slice(&form.to_le_bytes());
        };
        // Data: Struct { Ref: Object 0x1234, Count: Int32 5 }
        push_wstring(&mut v, "Data");
        v.push(7);
        v.push(1);
        v.extend_from_slice(&2u32.to_le_bytes());
        push_wstring(&mut v, "Ref");
        v.push(1);
        v.push(1);
        object(&mut v, 0x1234);
        push_wstring(&mut v, "Count");
        v.push(3);
        v.push(1);
        v.extend_from_slice(&5i32.to_le_bytes());
        // Rows: Array of Struct [ { N: Int32 9 } ]
        push_wstring(&mut v, "Rows");
        v.push(17);
        v.push(1);
        v.extend_from_slice(&1u32.to_le_bytes());
        v.extend_from_slice(&1u32.to_le_bytes());
        push_wstring(&mut v, "N");
        v.push(3);
        v.push(1);
        v.extend_from_slice(&9i32.to_le_bytes());
        // After: Int32 7
        push_wstring(&mut v, "After");
        v.push(3);
        v.push(1);
        v.extend_from_slice(&7i32.to_le_bytes());

        let (data, end) = ScriptInstanceData::parse_with_consumed(&v);
        assert_eq!(end, Some(v.len()), "decoded cleanly to the end");
        let properties = &data.scripts[0].properties;
        assert_eq!(
            properties[0].value,
            PropertyValue::Struct(vec![
                StructMember {
                    name: "Ref".into(),
                    flags: 1,
                    value: PropertyValue::Object {
                        form_id: 0x1234,
                        alias: -1
                    },
                },
                StructMember {
                    name: "Count".into(),
                    flags: 1,
                    value: PropertyValue::Int32(5),
                },
            ])
        );
        assert_eq!(
            properties[1].value,
            PropertyValue::Array(vec![PropertyValue::Struct(vec![StructMember {
                name: "N".into(),
                flags: 1,
                value: PropertyValue::Int32(9),
            }])])
        );
        assert_eq!(properties[2].value, PropertyValue::Int32(7));
    }

    /// A PACK fragment section binds one fragment per set flag, in
    /// Begin / End / Change order.
    #[test]
    fn package_fragments_decode_by_flag() {
        let mut vmad = empty_scripts_prefix();
        vmad.push(2);
        vmad.push(0b101); // OnBegin + OnChange
        push_wstring(&mut vmad, "PF_WalkHome_000ABCDE");
        for fragment in ["Fragment_0", "Fragment_2"] {
            vmad.push(0);
            push_wstring(&mut vmad, "PF_WalkHome_000ABCDE");
            push_wstring(&mut vmad, fragment);
        }
        let fragments = parse_package_fragments(&vmad);
        assert_eq!(fragments.len(), 2);
        assert_eq!(fragments[0].event, PackageFragmentEvent::Begin);
        assert_eq!(fragments[0].fragment_name, "Fragment_0");
        assert_eq!(fragments[1].event, PackageFragmentEvent::Change);
        assert_eq!(fragments[1].fragment_name, "Fragment_2");
    }

    /// PERK-DEC-011 -- a Skyrim PERK fragment section: an s8 version, the file name, a u16 count, then per fragment
    /// a u32 index, an unknown byte and the script and fragment names. No script entry, unlike the Fallout 4 form.
    #[test]
    fn skyrim_perk_fragments_decode_index_script_and_function() {
        let mut vmad = empty_scripts_prefix();
        vmad.push(2); // extra bind data version
        push_wstring(&mut vmad, "PRKF_Test_00012345");
        vmad.extend_from_slice(&2u16.to_le_bytes());
        for (index, function) in [(0u32, "Fragment_0"), (3, "Fragment_3")] {
            vmad.extend_from_slice(&index.to_le_bytes());
            vmad.push(0);
            push_wstring(&mut vmad, "PRKF_Test_00012345");
            push_wstring(&mut vmad, function);
        }
        let fragments = parse_skyrim_perk_fragments(&vmad);
        assert_eq!(fragments.len(), 2);
        assert_eq!((fragments[1].index, fragments[1].script_name.as_str()), (3, "PRKF_Test_00012345"));
        assert_eq!(fragments[1].fragment_name, "Fragment_3");
        assert!(parse_skyrim_perk_fragments(&empty_scripts_prefix()).is_empty(), "no fragment section");
    }

    /// A TERM fragment section (xEdit `wbVMADFragmentedPERK`, Fallout 4): an
    /// s8 version, the fragment script's entry, a u16 count, and per fragment
    /// a u32 index, an unknown byte and the script and function names.
    #[test]
    fn terminal_fragments_decode_index_script_and_function() {
        let mut vmad = Vec::new();
        vmad.extend_from_slice(&6i16.to_le_bytes()); // version
        vmad.extend_from_slice(&2i16.to_le_bytes()); // objectFormat
        vmad.extend_from_slice(&0u16.to_le_bytes()); // scriptCount = 0
        vmad.push(3); // extra bind data version
        push_wstring(&mut vmad, "Fragments:Terminals:TERM_Test_00000001");
        vmad.push(0); // status
        vmad.extend_from_slice(&0u16.to_le_bytes()); // propCount = 0
        vmad.extend_from_slice(&2u16.to_le_bytes());
        for (index, function) in [(1u32, "Fragment_Terminal_01"), (7, "Fragment_Terminal_07")] {
            vmad.extend_from_slice(&index.to_le_bytes());
            vmad.push(0);
            push_wstring(&mut vmad, "Fragments:Terminals:TERM_Test_00000001");
            push_wstring(&mut vmad, function);
        }
        let fragments = parse_indexed_fragments(&vmad);
        assert_eq!(fragments.len(), 2);
        assert_eq!((fragments[0].index, fragments[0].fragment_name.as_str()), (1, "Fragment_Terminal_01"));
        assert_eq!((fragments[1].index, fragments[1].fragment_name.as_str()), (7, "Fragment_Terminal_07"));
        assert!(parse_indexed_fragments(&empty_scripts_prefix()).is_empty(), "object-only VMAD");
    }

    // ---- SCEN fragment section ----------------------------------------

    fn push_wstring(bytes: &mut Vec<u8>, value: &str) {
        bytes.extend_from_slice(&(value.len() as u16).to_le_bytes());
        bytes.extend_from_slice(value.as_bytes());
    }

    fn scene_fragment_section() -> Vec<u8> {
        let mut v = Vec::new();
        v.push(2); // fragment version
        v.push(0b11); // begin + end scene fragments
        push_wstring(&mut v, "SF_MQ101Scene1New_000BECD4");

        for fragment in ["Fragment_0", "Fragment_1"] {
            v.push(0); // unknown
            push_wstring(&mut v, "SF_MQ101Scene1New_000BECD4");
            push_wstring(&mut v, fragment);
        }

        v.extend_from_slice(&2u16.to_le_bytes()); // phase fragment count
        for (flag, phase_index, fragment) in [(1, 3, "Fragment_2"), (2, 3, "Fragment_3")] {
            v.push(flag);
            v.push(phase_index);
            v.extend_from_slice(&0i16.to_le_bytes());
            v.push(0);
            v.push(0);
            push_wstring(&mut v, "SF_MQ101Scene1New_000BECD4");
            push_wstring(&mut v, fragment);
        }
        v
    }

    #[test]
    fn decodes_scene_begin_end_and_phase_fragment_bindings() {
        let mut vmad = empty_scripts_prefix();
        vmad.extend_from_slice(&scene_fragment_section());

        let fragments = parse_scene_fragments(&vmad);
        assert_eq!(fragments.len(), 4);
        assert_eq!(fragments[0].event, SceneFragmentEvent::Begin);
        assert_eq!(fragments[0].fragment_name, "Fragment_0");
        assert_eq!(fragments[1].event, SceneFragmentEvent::End);
        assert_eq!(
            fragments[2].event,
            SceneFragmentEvent::PhaseStart { phase_index: 3 }
        );
        assert_eq!(
            fragments[3].event,
            SceneFragmentEvent::PhaseCompletion { phase_index: 3 }
        );
        assert!(fragments
            .iter()
            .all(|fragment| fragment.script_name == "SF_MQ101Scene1New_000BECD4"));
    }

    #[test]
    fn scene_fragment_decode_is_conservative_and_truncation_safe() {
        let mut unknown_version = empty_scripts_prefix();
        let mut section = scene_fragment_section();
        section[0] = 5;
        unknown_version.extend_from_slice(&section);
        assert!(parse_scene_fragments(&unknown_version).is_empty());

        let mut truncated = empty_scripts_prefix();
        let mut section = scene_fragment_section();
        section.truncate(section.len() - 10);
        truncated.extend_from_slice(&section);
        let fragments = parse_scene_fragments(&truncated);
        assert_eq!(fragments.len(), 3);
        assert_eq!(
            fragments[2].event,
            SceneFragmentEvent::PhaseStart { phase_index: 3 }
        );
    }

    // ── #2186 — alias-bound properties must decline ─────────────────

    fn instance_with_alias(alias: i16) -> ScriptInstance {
        ScriptInstance {
            name: "TestScript".to_string(),
            status: 0,
            properties: vec![ScriptProperty {
                name: "MyQuest".to_string(),
                status: 1,
                value: PropertyValue::Object {
                    form_id: 0x0002_42af,
                    alias,
                },
            }],
        }
    }

    /// #2186 — an alias-bound `Object` property must NOT resolve to the
    /// raw `form_id` sitting beside the alias index.
    ///
    /// The wire format stores both, and once a property is alias-bound
    /// the `form_id` is not the intended target — resolving it anyway
    /// makes a `SetStage`/objective fragment effect mutate an unrelated
    /// quest, and stamps `QuestAdvanceOnActivate` with the wrong
    /// `owning_quest`. The `ObjectRef::Property` sibling resolver always
    /// applied this check; this accessor (the only `QuestRef::Property`
    /// resolver) did not.
    #[test]
    fn object_form_id_declines_alias_bound_property() {
        for alias in [0i16, 3, 7, i16::MAX] {
            assert_eq!(
                instance_with_alias(alias).object_form_id("MyQuest"),
                None,
                "alias={alias} is alias-bound and must decline (#2186)"
            );
        }
    }

    /// The unbound sentinel (`-1`) still resolves — the fix must not
    /// turn the strict check into a blanket decline.
    #[test]
    fn object_form_id_resolves_unbound_property() {
        assert_eq!(
            instance_with_alias(-1).object_form_id("MyQuest"),
            Some(0x0002_42af)
        );
    }

    /// Fallout 4 and Starfield quests (VMAD version 6) carry their stage fragments behind a
    /// leading byte that is not 2 and the fragment script's own property table: before the
    /// shared walker, none of the 920 / 1,349 scripted quests bound a single fragment.
    #[test]
    #[ignore = "needs Fallout4.esm and Starfield.esm on disk (~1 GB resident each)"]
    fn version_6_quest_vmads_bind_their_stage_fragments() {
        let starfield = crate::esm::test_paths::starfield_data_dir().join("Starfield.esm");
        let fo4 = crate::esm::test_paths::fo4_esm();
        for path in [starfield, fo4] {
            if !path.is_file() {
                if std::env::var("BYROREDUX_REQUIRE_GAME_DATA").is_ok_and(|v| v != "0")
                {
                    panic!("game data required, but {path:?} is not a file");
                }
                continue;
            }
            let index = crate::esm::parse_esm(&std::fs::read(&path).unwrap()).unwrap();
            let bound = index.quests.values().filter(|quest| !quest.fragments.is_empty()).count();
            let scripted = index.quests.values().filter(|quest| quest.script_instance.is_some()).count();
            assert!(bound * 2 > scripted, "{path:?}: {bound} of {scripted} scripted quests bound fragments");
        }
        // Starfield's FC05 binds 35 fragments, its stage 1600 among them.
        let path = crate::esm::test_paths::starfield_data_dir().join("Starfield.esm");
        if path.is_file() {
            let index = crate::esm::parse_esm(&std::fs::read(&path).unwrap()).unwrap();
            let fc05 = &index.quests[&0x001F_0267];
            assert_eq!(fc05.fragments.len(), 35);
            assert!(fc05.fragments.iter().any(|f| f.stage == 1600 && f.fragment_name == "Fragment_Stage_1600_Item_00"));
        }
    }
}
