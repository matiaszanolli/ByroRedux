//! `PACK` AI package records — 30-procedure scheduling system (guard
//! patrols, merchant behavior, dialogue triggers, ambient idles).

use super::super::common::{read_zstring, remap_fid, CommonNamedFields};
use super::super::condition::{push_ctda, ConditionList};
use crate::esm::reader::{GameKind, SubRecord};
use crate::esm::sub_reader::SubReader;
use super::super::script_instance::{parse_package_fragments, PackageFragmentEvent, PackageScriptFragment, ScriptInstanceData};

/// Bytes every package location / target body (`PLDT`, `PLD2`, `PTDT`, `PTD2`)
/// must carry: type u32, union u32, count / radius i32. A trailing unknown f32
/// on the FO3/FNV layout is never read, so this is the decode gate. The arms
/// and `parse_location` / `parse_target` / `parse_data_target` all gate on it;
/// the arm guard stays so that a short repeat cannot overwrite a decoded value.
const PACK_LOCATION_LEN: usize = 12;
/// `PKCU` Data Input Count u32, package template FormID, version u32.
const PKCU_MIN_LEN: usize = 12;
/// `PKW3` Use Weapon Data is 24 bytes (fopdoc), but only the first 20 are
/// decoded (flags, fire rate / count, bursts, volley min / max, pause min /
/// max); the trailing word is unread, so a 20-byte body is accepted.
const PKW3_MIN_LEN: usize = 20;
/// The `PKDT` type byte, after the u32 flags. FO3/FNV read it as the procedure;
/// Skyrim+ authors 18 / 19 there.
const PKDT_TYPE: usize = 4;
/// Skyrim+ `PKDT` (12 bytes, xEdit `wbDefinitionsTES5.pas`): type, interrupt
/// override, preferred speed and an unknown byte, then the u16 interrupt flags
/// here. A pre-Skyrim `PKDT` has no interrupt-flags word there: Oblivion's is 8 bytes, and
/// FO3/FNV's measured 12 (ESM-2026-10-31-03) carries other data at that offset, so the
/// type-byte 18 / 19 gate (not the length) is what keeps it from being read as one.
const PKDT_SKYRIM_INTERRUPT_FLAGS: usize = 8;
/// A Skyrim+ `PKDT` that reaches past the interrupt flags.
const PKDT_SKYRIM_MIN_LEN: usize = PKDT_SKYRIM_INTERRUPT_FLAGS + 2;

/// `PACK` AI package record. 30-procedure scheduling system
/// (guard patrols, merchant behavior, dialogue triggers, ambient
/// idles). `NpcRecord.ai_packages` carries PKID form refs; pre-#446
/// those dangled.
///
/// PKDT (package flags + procedure type), PSDT (schedule), and PLDT
/// (location) are captured here. PTDT / PKTG(Skyrim+) / PKCU / PKPA
/// decoding lands with the AI runtime per the `ai_packages_procedures.md`
/// memo. Layout verified against the FO3/FNV xEdit-derived spec:
/// <https://tes5edit.github.io/fopdoc/FalloutNV/Records/PACK.html>.
#[derive(Debug, Clone, Default)]
pub struct PackRecord {
    pub form_id: u32,
    pub editor_id: String,
    /// Flags bitfield from PKDT (schedule / location repeat / weapon
    /// draw / etc.). Low 16 bits on FO3/FNV, u32 on Skyrim+.
    pub package_flags: u32,
    /// Skyrim+ `PKDT` **Interrupt Flags** (u16 @ offset 8): the package-level
    /// behaviours the actor may still perform while it runs — bit `0x1`
    /// *Hellos to player*, `0x2` *Random conversations*, `0x4` *Observe
    /// combat*, … (xEdit `wbPKDTInterruptFlags`). `0` on FO3/FNV/Oblivion
    /// records, whose `PKDT` carries no such word.
    pub interrupt_flags: u16,
    /// Procedure type — the FO3/FNV package-type enum (0..=16):
    /// 0 Find, 1 Follow, 2 Escort, 3 Eat, 4 Sleep, 5 Wander, 6 Travel,
    /// 7 Accompany, 8 UseItemAt, 9 Ambush, 10 FleeNotCombat,
    /// 11 (CastMagic by name; fopdoc lists it as unknown, and **no**
    /// FalloutNV.esm or Fallout3.esm package uses it - 2026-10-24 census),
    /// 12 **Sandbox**, 13 Patrol, 14 Guard, 15 Dialogue, 16 UseWeapon.
    /// Read as a single **byte** at PKDT offset 4.
    pub procedure_type: u32,
    /// Schedule from PSDT (FO3/FNV). `None` when the package has no PSDT
    /// (treated as always-active). Drives which package is *active* at a
    /// given game hour — the M42.1 seat-assignment selector.
    pub schedule: Option<PackSchedule>,
    /// Authored activity center from PLDT. `None` when the package has
    /// no PLDT (rare — most FO3/FNV packages carry one). This is the
    /// Sandbox procedure's "Location" parameter (param #1 of 15 per the
    /// `ai_packages_procedures.md` memo) — the real center a Sandbox
    /// package should search around, replacing the v0 actor-position
    /// approximation in `sandbox_seat_system`.
    pub location: Option<PackLocation>,
    /// FO3/FNV `PLD2` — the second location, the same 12-byte layout as
    /// `PLDT`. **Ambush**'s is the *ambush* location: where an enemy has to
    /// be for the actor to aggro (`PLDT` is the wait location). Vanilla
    /// authors it twice, byte-identical; the first is kept.
    pub location2: Option<PackLocation>,
    /// Target actor/object from PTDT (M42.5). `None` when the package has
    /// no PTDT — most procedures don't need one; Follow/Escort-family
    /// procedures do. On **Use Weapon** this is the *weapon* (type 1 = a
    /// base `WEAP`, type 2 = an object-type enum: 22 ranged / 23 melee),
    /// and the thing to shoot is [`Self::target2`].
    pub target: Option<PackTarget>,
    /// FO3/FNV `PTD2` — the second target. Use Weapon's target to shoot
    /// (`None` there means "fire in the air in the direction they are
    /// facing"). Same layout as [`Self::target`].
    pub target2: Option<PackTarget>,
    /// FO3/FNV `PKW3` — Use Weapon data. `None` on every other procedure.
    pub use_weapon: Option<PackUseWeapon>,
    /// FO3/FNV `PKE2` — the authored **Escort Distance** (world units), the
    /// range at which an escorting actor considers its target collected and
    /// switches from the collect phase to the lead phase.
    ///
    /// Byte-proven and spec-confirmed rather than inferred: xEdit's
    /// `Core/wbDefinitionsFNV.pas` declares it
    /// `wbInteger(PKE2, 'Escort Distance', itU32)`. The FNV corpus agrees —
    /// the sub-record appears on all 12 Escort (`procedure_type == 2`)
    /// packages and on **zero** non-Escort packages across all 4,163 PACK
    /// records in `FalloutNV.esm`, always non-zero, values {200 ×6, 300 ×2,
    /// 500 ×1, 600 ×3}. `None` on every other procedure and every other
    /// game. See #3332.
    pub escort_distance: Option<u32>,
    /// Skyrim+ `PKCU` package-template reference. Concrete type-18
    /// packages normally inherit their procedure tree from a type-19 PACK;
    /// templates themselves carry a null reference.
    pub package_template_form_id: Option<u32>,
    /// FO3/FNV `PKDD` Dialogue Type enum for the Dialogue procedure.
    /// `0` = Conversation (force a full player conversation), `1` =
    /// Say To (one spoken line, no menu), `2+` = other/unused. Census
    /// (#5376): FO3 authors 345 Conversation vs 15 Say-To package
    /// references; Say-To must not install a player conversation.
    pub dialogue_type: u8,
    /// FO3/FNV `PKDD` dialogue-topic reference for the Dialogue procedure
    /// (`procedure_type == 15`): the FormID at offset 4 of the 24-byte
    /// package-data payload. Census 2026-10-07 (#5367 Phase F): 136/386
    /// FO3 and 263/332 FNV proc-15 packs author a topic; the rest write
    /// zero — force-greet opens the master's generic `GREETING` instead.
    /// `None` on every other procedure and when no topic is authored.
    pub dialogue_topic: Option<u32>,
    /// Number of authored package-data inputs declared by `PKCU`.
    pub data_input_count: u32,
    /// CK-maintained package-data schema version from `PKCU`.
    pub package_template_version: u32,
    /// Skyrim+ owning quest from the header QNAM. Package-data alias targets
    /// are interpreted in this quest's alias namespace.
    pub owner_quest_form_id: Option<u32>,
    /// Skyrim+ typed package-data values (`ANAM` + CNAM/PLDT/PTDA/…).
    /// `index` is the sparse template slot carried by the pre-`XNAM` UNAM
    /// list, so procedure `PKC2` references can resolve without assuming
    /// dense or positional numbering.
    pub data_inputs: Vec<PackDataInput>,
    /// Leaf procedures decoded from a Skyrim+ type-19 procedure tree.
    /// Structural Sequence/Simultaneous/Stacked branches remain implicit;
    /// the ordered leaves are sufficient for procedure capability surveys
    /// and the first scene-package executor.
    pub procedures: Vec<PackProcedure>,
    /// `CTDA` conditions gating whether this package is eligible at all
    /// (M42.2). Empty = unconditionally eligible (Bethesda's "no
    /// conditions = always fires"). The plugin crate only *carries* these
    /// — evaluation lives in `byroredux_scripting`'s M47.1 evaluator, so
    /// [`active_package`] and friends take a caller-supplied
    /// `condition_met` predicate rather than reaching across the crate
    /// boundary (scripting depends on plugin, not the reverse).
    pub conditions: ConditionList,
    /// FO3/FNV `INAM` idles attached to package lifecycle events.
    pub event_idles: PackEventIdles,
    /// M47.2 — Skyrim+ `VMAD` scripts section: the `PF_` package fragment
    /// script's properties.
    pub script_instance: Option<ScriptInstanceData>,
    /// M47.2 — the `VMAD` fragment section's Begin / End / Change bindings
    /// ([`parse_package_fragments`]).
    pub script_fragments: Vec<PackageScriptFragment>,
    /// AIP-FIND-006 — the canonical class of an object-type `PTDT` target (`target_type == 2`), translated
    /// once at decode through the owning game's own enum ([`PackObjectClass::from_object_type`]). `None` for
    /// any other target, and for an object type no class names (a driver declines it by the raw number).
    pub object_class: Option<PackObjectClass>,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct PackEventIdles {
    pub begin: Option<u32>,
    pub end: Option<u32>,
    pub change: Option<u32>,
}

/// PACK location data from PLDT — where a package's activity centers.
/// FormIDs in [`PackLocationTarget`] are plugin-local at parse time; the
/// caller must remap them the same way `parse_pack` does internally
/// (via the `FormIdRemap` threaded through `extract_records`, #1666).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PackLocation {
    /// Raw Location Type enum (0..=7) — kept alongside `target` so a
    /// consumer can distinguish `Other` variants without re-deriving it.
    pub location_type: u32,
    pub target: PackLocationTarget,
    /// Search radius (game units) around `target`.
    pub radius: i32,
}

/// The `union` half of PLDT — its meaning depends on the Location Type
/// enum. Only types 0/1/4 carry a resolvable FormID per the FO3/FNV spec;
/// types 2/3/6/7 (Near Current Location / Near Editor Location / Near
/// Linked Reference / At Package Location) are self-referential to the
/// runtime actor or package and carry no FormID to look up.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum PackLocationTarget {
    /// Type 0 — Near Reference. FormID of a REFR/PGRE/PMIS/ACHR/ACRE/PLYR.
    NearReference(u32),
    /// Type 1 — In Cell. FormID of a CELL.
    InCell(u32),
    /// Type 4 — Object ID. FormID of a base-object record (ACTI/DOOR/
    /// STAT/FURN/CREA/SPEL/NPC_/CONT/ARMO/AMMO/MISC/WEAP/BOOK/KEYM/
    /// ALCH/LIGH/…).
    ObjectId(u32),
    /// Types 2 (Near Current Location), 3 (Near Editor Location), 5
    /// (Object Type — an enum value, not a FormID), 6 (Near Linked
    /// Reference), 7 (At Package Location). The raw union bytes are kept
    /// but not interpreted as a FormID.
    Other(u32),
}

/// PACK target data from PTDT (M42.5) — layout verified against
/// <https://tes5edit.github.io/fopdoc/FalloutNV/Records/PACK.html> (the
/// same xEdit-derived reference the PLDT/PSDT arms below already cite),
/// cross-checked against those two *already-implemented* layouts before
/// trusting it for a brand-new sub-record: PSDT's fetched Month/DayOfWeek/
/// Date/Time(@3)/Duration(@4) layout and PLDT's fetched Type/union/Radius
/// (12 bytes) layout both matched this codebase's existing, tested decode
/// exactly. PTDT is the same fixed-width-union shape as PLDT (type plus
/// union plus one more field), 16 bytes: Type u32 @0, Target union u32 @4,
/// Count/Distance i32 @8, and a trailing Unknown f32 @12 that has no known
/// consumer anywhere and isn't stored (same convention PSDT's unused
/// Month/Date bytes already established; its DayOfWeek byte is decoded,
/// see [`PackDays`]).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PackTarget {
    /// Raw Target Type enum (0..=3) — kept alongside `target` so a
    /// consumer can distinguish `Other` without re-deriving it.
    pub target_type: u32,
    pub target: PackTargetKind,
    /// Count or distance (game units) — meaning is procedure-dependent
    /// per the source spec (undocumented generically); Follow interprets
    /// it as a stand-off distance.
    pub count_or_distance: i32,
}

/// FO3/FNV `PKW3` — Use Weapon Data (24 bytes). Flag bits per fopdoc:
/// Always Hit 0x1, Do No Damage 0x100, Crouch To Reload 0x10000, Hold Fire
/// When Blocked 0x1000000.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct PackUseWeapon {
    pub flags: u32,
    /// Fire Rate: `false` Auto Fire (full clips), `true` Volley Fire.
    pub volley_fire: bool,
    /// Fire Count: `true` Repeat Fire (the package has no Done state),
    /// `false` Number of Bursts ([`Self::bursts`]).
    pub repeat_fire: bool,
    pub bursts: u16,
    /// Shots per volley, min and max (volley fire only).
    pub volley_min: u16,
    pub volley_max: u16,
    /// Seconds paused between volleys, min and max.
    pub pause_min: f32,
    pub pause_max: f32,
}

impl PackUseWeapon {
    pub const ALWAYS_HIT: u32 = 0x1;
    pub const DO_NO_DAMAGE: u32 = 0x100;
    pub const CROUCH_TO_RELOAD: u32 = 0x1_0000;
    pub const HOLD_FIRE_WHEN_BLOCKED: u32 = 0x100_0000;

    pub fn does_no_damage(&self) -> bool {
        self.flags & Self::DO_NO_DAMAGE != 0
    }
}

/// One sparse Skyrim+ package-template input and its concrete value.
#[derive(Debug, Clone, PartialEq)]
pub struct PackDataInput {
    pub index: u8,
    pub value_type: String,
    pub value: PackDataValue,
}

/// What a force-greet package installs its carrier to speak, resolved
/// game-agnostically for the #5367 Phase-F bridge. The two dialects:
/// FO3/FNV's `PKDT` procedure 15 (Dialogue) carrying the `PKDD` topic,
/// and Skyrim+'s `ForceGreet` leaf in the `PKCU`/type-19 procedure
/// tree carrying its `Topic` data input (`PDTO` type 0).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ForceGreetLine {
    /// An authored topic FormID.
    Topic(u32),
    /// A force-greet package with no authored topic — the carrier opens
    /// the master's generic greeting instead (the authored shape of the
    /// remainder of both corpora: FNV 69/332 proc-15 packs write a zero
    /// `PKDD`; Skyrim 3/5 `ForceGreet` leaves author only the type-1
    /// `PDTO` constant).
    GenericGreeting,
    /// Not a force-greet package in either dialect.
    NotAForceGreet,
}

/// Typed value carried by a Skyrim+ package data input.
#[derive(Debug, Clone, PartialEq)]
pub enum PackDataValue {
    Bool(bool),
    Integer(u32),
    Float(f32),
    Location(PackLocation),
    Target(PackDataTarget),
    Topics(Vec<PackTopicData>),
    /// Preserves currently-unknown CK input types losslessly.
    Raw {
        sub_type: [u8; 4],
        data: Vec<u8>,
    },
}

/// Skyrim+ 12-byte PTDA target selector used by package data.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PackDataTarget {
    pub target_type: i32,
    pub target: PackDataTargetKind,
    pub count_or_distance: i32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PackDataTargetKind {
    SpecificReference(u32),
    ObjectId(u32),
    ObjectType(u32),
    LinkedReference(u32),
    ReferenceAlias(i32),
    SelfTarget,
    Other(u32),
}

/// One PDTO topic value used by package procedures such as Say.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PackTopicData {
    pub topic_type: u32,
    pub value: u32,
}

/// One leaf in a Skyrim+ custom package procedure tree.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct PackProcedure {
    pub procedure_type: String,
    pub flags: u32,
    pub data_input_indexes: Vec<u8>,
    pub conditions: ConditionList,
}

impl PackProcedure {
    pub fn success_completes_package(&self) -> bool {
        self.flags & 1 != 0
    }
}

/// The `union` half of PTDT. Only types 0/1 carry a resolvable FormID,
/// mirroring [`PackLocationTarget`]'s exact precedent of only naming the
/// FormID-carrying variants.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum PackTargetKind {
    /// Type 0 — Specific Reference. FormID of a REFR/PGRE/PMIS/ACHR/ACRE/PLYR.
    SpecificReference(u32),
    /// Type 1 — Object ID. FormID of a base-object record.
    ObjectId(u32),
    /// Type 2 (Object Type — an enum value, not a FormID) or type 3
    /// (Linked Reference — undocumented, "??" in the source spec). The
    /// raw union bytes are kept but not interpreted as a FormID.
    Other(u32),
}

/// The game-agnostic class an object-type `PTDT` names (AIP-FIND-006): the object-type enum is numbered
/// differently per game, so the number is translated here, once, and no consumer reads the game to interpret it.
/// Only classes the engine can find from its records are named; any other number is `None`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PackObjectClass {
    /// An `APPA` (Oblivion).
    Apparatus,
    Armor,
    Book,
    /// A placed `CONT` (Oblivion: the actor "opens it").
    Container,
    Ingredient,
    Misc,
    /// A placed `FLOR`.
    Flora,
    /// A placed `FURN`.
    Furniture,
    /// Weapons: Any.
    Weapon,
    Ammo,
    Key,
    /// An `ALCH` without the Food Item flag.
    Alchemy,
    /// An `ALCH` with the Food Item flag.
    Food,
    /// NPCs.
    Npcs,
    Creatures,
    /// Actors: Any (FO3 / FNV).
    ActorsAny,
}

impl PackObjectClass {
    /// The class `object_type` names in `game`'s object-type enum, if the engine searches for it.
    ///
    /// * **Fallout 3 / New Vegas** — fopdoc's enum, 0-27; Actors: Any is 28 in xEdit's FNV table and 29 in its FO3
    ///   table, and no vanilla Find uses the other number on either game, so both read as Actors: Any. 4 Clothing,
    ///   19 / 20 and the weapon sub-classes 21-23 have no classifier or settled label (AIP-FIND-004, -UW-009).
    /// * **Oblivion** — xEdit `wbDefinitionsTES4.pas` (0-35): there 13 is Weapons: All, 17 Soul Gems and 18 Keys.
    ///   3 Armor and 5 Clothing are both unclassifiable: `CLOT` is carried as the same item kind as `ARMO`, so an
    ///   Armor search would take clothing. 17 Soul Gems are not an item record; 21-25 and the spell classes need
    ///   weapon and spell classifiers.
    /// * Every other game: none.
    pub fn from_object_type(game: GameKind, object_type: u32) -> Option<Self> {
        match game {
            GameKind::Fallout3NV => Some(match object_type {
                2 => Self::Armor,
                3 => Self::Book,
                7 => Self::Ingredient,
                9 => Self::Misc,
                10 => Self::Flora,
                11 => Self::Furniture,
                12 => Self::Weapon,
                13 => Self::Ammo,
                14 => Self::Npcs,
                15 => Self::Creatures,
                16 => Self::Key,
                17 => Self::Alchemy,
                18 => Self::Food,
                28 | 29 => Self::ActorsAny,
                _ => return None,
            }),
            GameKind::Oblivion => Some(match object_type {
                2 => Self::Apparatus,
                4 => Self::Book,
                6 => Self::Container,
                8 => Self::Ingredient,
                10 => Self::Misc,
                11 => Self::Flora,
                12 => Self::Furniture,
                13 => Self::Weapon,
                14 => Self::Ammo,
                15 => Self::Npcs,
                16 => Self::Creatures,
                18 => Self::Key,
                19 => Self::Alchemy,
                20 => Self::Food,
                _ => return None,
            }),
            _ => None,
        }
    }
}

/// `PKDT` Interrupt Flags bit: *Random conversations*.
pub const PKDT_INTERRUPT_RANDOM_CONVERSATIONS: u16 = 0x0002;

/// FO3/FNV package procedure-type index for `Sandbox` — idle activities
/// in an area (sit, wander, use furniture). 56 % of vanilla FNV NPCs
/// carry one; it's the dominant ambient idle behavior. See M42.
pub const PROCEDURE_SANDBOX: u32 = 12;

/// FO3/FNV package procedure-type index for `Wander` — walk to random
/// points within a radius, pause, repeat, with no target reference and no
/// scheduling beyond PSDT/CTDA. First non-Sandbox procedure to get a
/// runtime (M42.3), backed by `wander_system`'s walk-to-point locomotion —
/// NAVM-routed within the actor's resident tile since the 2026-08-23 Phase 3
/// landing, straight-line for anything beyond it. See M42.
pub const PROCEDURE_WANDER: u32 = 5;

/// FO3/FNV package procedure-type index for `Patrol` — authored real
/// Bethesda Patrol packages walk a route defined by linked references. That
/// data lives outside `PACK`'s own sub-records: `XLKR` on the placed
/// references, decoded by `esm::cell::walkers` (#5223) but not yet followed by
/// the Patrol runtime. Until it is, v0 Patrol reduces to
/// exactly `Wander`'s random-point-in-`PLDT`-radius algorithm — not a
/// distinct runtime, just a second procedure type routed onto the same
/// oscillating-walk core (`systems::wander`'s shared helper). See
/// `systems::patrol` module docs. See M42.
pub const PROCEDURE_PATROL: u32 = 13;

/// FO3/FNV package procedure-type index for `Travel` — walk once to the
/// package's PLDT location and stop (no repeat, unlike Wander). Second
/// procedure to reuse `wander_system`'s locomotion primitive (M42.4, via
/// the shared `locomotion::step_toward` helper), and the first to attempt
/// resolving its PLDT target to a real live entity's position (a
/// `NearReference` FormID, via `resolve_entity_by_global_form_id`) rather
/// than only ever approximating with the actor's own spawn position. See
/// M42.
pub const PROCEDURE_TRAVEL: u32 = 6;

/// FO3/FNV package procedure-type index for `Follow` — continuously
/// follow a target actor, closing to (and holding) a stand-off distance.
/// Third procedure to reuse `wander_system`'s locomotion primitive (M42.5,
/// via `systems::locomotion::step_toward`), and the first to track a
/// **live** target position every tick rather than a frozen destination
/// (Travel resolves once and stops; Follow keeps re-reading the target's
/// `GlobalTransform`). Needs `PTDT` (target data), decoded for the first
/// time in this codebase for this procedure. See M42.
pub const PROCEDURE_FOLLOW: u32 = 1;

/// FO3/FNV package procedure-type index for `Escort` — walk to (and
/// collect) a PTDT target, then lead it once to the package's PLDT
/// location and stop. Fourth procedure to reuse `wander_system`'s
/// locomotion primitive (M42.6, via `systems::locomotion::step_toward`),
/// and the first to combine two already-decoded sub-records (`PTDT` from
/// Follow, `PLDT` from Travel) rather than needing new decode work — see
/// `systems::escort` module docs for the two-phase collect-then-lead
/// runtime. See M42.
pub const PROCEDURE_ESCORT: u32 = 2;

/// FO3/FNV package procedure-type index for `Guard` — walk once to the
/// package's PLDT location and hold that post, returning if displaced
/// beyond the authored radius. Needs only `PLDT`, mirroring `Travel`'s
/// read exactly; unlike Travel it never reaches a terminal state (guarding
/// is indefinite, like Wander) — see `systems::guard` module docs. See M42.
pub const PROCEDURE_GUARD: u32 = 14;

/// FO3/FNV procedure index for `Find` (see [`PackRecord::is_find`] for why it
/// needs the flat-shape guard that no other procedure does) - go to a `PTDT` target (a reference,
/// a base object, or an object type searched for in the `PLDT` area) and act
/// on it: pick an item up, attack a creature or hostile actor, activate an
/// activator, talk to a friendly one (GECK *Find Package*). 81 FalloutNV.esm
/// and 78 Fallout3.esm packages (2026-10-24 census).
pub const PROCEDURE_FIND: u32 = 0;

/// FO3/FNV procedure index for `UseItemAt` — go to the `PLDT` location and
/// "use" the `PTDT` item (GECK *Use Item At Package*: furniture and
/// activators are sat in or used, an inventory item plays an animation).
/// 26 FalloutNV.esm and 20 Fallout3.esm packages (2026-10-24 census); in
/// FNV 24 of 26 name furniture - object type 11 (Furniture, the one object
/// type number fopdoc and the data agree on), or a specific chair, throne,
/// stool or marker - so the furniture half runs on Eat's seat runtime.
pub const PROCEDURE_USE_ITEM_AT: u32 = 8;

/// FO3/FNV procedure index for `Ambush` — wait at the `PLDT` location and
/// aggro on an enemy that enters the `PLD2` ambush location (GECK *Ambush
/// Package*). 38 FalloutNV.esm and 25 Fallout3.esm packages (2026-10-24
/// census), 28 and 24 of them on NPC/CREA bases.
pub const PROCEDURE_AMBUSH: u32 = 9;

/// FO3/FNV procedure index for `Accompany` — stay with a `PTDT` actor at
/// its distance (GECK *Accompany Package*: "similar to a Follow, but allows
/// a more loose formation since the actor is pathing directly to the
/// target's destination"). 14 FalloutNV.esm and 24 Fallout3.esm packages
/// (2026-10-24 census), every one a `PTDT` specific reference plus a
/// distance of 50-768 and no `PLDT`: exactly Follow's data. Runs on the
/// Follow runtime; see `AmbientBehavior::Follow`.
pub const PROCEDURE_ACCOMPANY: u32 = 7;

/// FO3/FNV procedure index for `FleeNotCombat` — run from the `PTDT` target
/// until `PTDT`'s distance away, or run to the `PLDT` refuge and hold there,
/// without entering combat (GECK *Flee not Combat Package*). 15 packages in
/// FalloutNV.esm and 8 in Fallout3.esm (2026-10-24 census), all authored
/// with `PTDT` and/or `PLDT` only.
pub const PROCEDURE_FLEE_NOT_COMBAT: u32 = 10;

/// FO3/FNV procedure index for `UseWeapon` — stand at the `PLDT` place and
/// fire a weapon (`PTDT`) at a target (`PTD2`) per `PKW3`'s fire rate and
/// count. 82 FalloutNV.esm and 56 Fallout3.esm packages (2026-10-24
/// census), mostly scripted set pieces: Securitron gunnery, the Hoover Dam
/// snipers, Misfits target practice.
pub const PROCEDURE_USE_WEAPON: u32 = 16;

/// FO3/FNV procedure index for `Eat` — walk to the `PLDT` dining
/// location and sit at the nearest furniture marker for the schedule
/// window. 706 NPC-default references across FalloutNV.esm (2026-10-08
/// census) — the most-referenced procedure without a runtime before M42.
pub const PROCEDURE_EAT: u32 = 3;

/// FO3/FNV procedure index for `Sleep` — walk to the `PLDT` bedroom
/// location and occupy the bed's sleep marker. 617 NPC-default
/// references across FalloutNV.esm (2026-10-08 census).
pub const PROCEDURE_SLEEP: u32 = 4;

/// FO3/FNV procedure index for `Dialogue` — approach the player and
/// open a conversation without activation (the force-greet; #5367
/// Phase F built the bridge, M42 wires it into ambient selection).
/// 141 NPC-default references across FalloutNV.esm (2026-10-08 census).
pub const PROCEDURE_DIALOGUE: u32 = 15;

/// Which days of the week a PACK schedule applies on — PSDT's Day-of-Week byte
/// (#6079). `-1` is "any day"; `0..=6` are Sunday..Saturday and `7..=10` the
/// ranges Weekdays, Weekends, Monday-Wednesday-Friday and Tuesday-Thursday.
///
/// Verified against FalloutNV.esm and Fallout3.esm: the authored EditorIDs
/// name the day they were set to (`…10x6Sun` is 0, `…Mon` 1, `…Thu20x2` 4,
/// `…Sa` 6, `…SS` 8, `…MWF` 9, `…TT` 10) and the 53 FNV / 90 FO3 constrained
/// packages fall exactly in `0..=10`; 7 is the one slot with no name evidence,
/// placed by its position between Saturday and Weekends. A byte outside
/// `-1..=10` is read as "any day", the pre-#6079 behaviour.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum PackDays {
    #[default]
    Any,
    /// One weekday, 0 Sunday .. 6 Saturday.
    Day(u8),
    Weekdays,
    Weekends,
    MonWedFri,
    TueThu,
}

impl PackDays {
    pub fn from_raw(raw: i8) -> Self {
        match raw {
            0..=6 => Self::Day(raw as u8),
            7 => Self::Weekdays,
            8 => Self::Weekends,
            9 => Self::MonWedFri,
            10 => Self::TueThu,
            _ => Self::Any,
        }
    }

    /// True when `weekday` (0 Sunday .. 6 Saturday) is one of the days.
    pub fn includes(self, weekday: u32) -> bool {
        match self {
            Self::Any => true,
            Self::Day(day) => weekday == u32::from(day),
            Self::Weekdays => (1..=5).contains(&weekday),
            Self::Weekends => weekday == 0 || weekday == 6,
            Self::MonWedFri => matches!(weekday, 1 | 3 | 5),
            Self::TueThu => matches!(weekday, 2 | 4),
        }
    }
}

/// The season a PACK schedule can name instead of a month (xEdit `wbPackageScheduleMonthEnum`: Spring (MAM),
/// Summer (JJA), Autumn (SON), Winter (DJF)).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PackSeason {
    Spring,
    Summer,
    Autumn,
    Winter,
}

/// The month a PACK schedule applies in — `PSDT` byte 0, decoded into one canonical value (AIP-SCHED-002).
/// xEdit's enum is `-1` Any, `0..=11` January..December (the game's own twelve months by position) and `12..=15`
/// the four seasons, and it stores the value **+ 1 on records of form version 122 and later**
/// (`wbPackagePSDTMonthValueToInt` / `wbPackagePSDTMonthValueToStr`), so a stored `0` there is Any. The offset is
/// applied here, once; nothing past the parser sees a stored byte. Every vanilla master authors Any: `-1` on
/// Fallout New Vegas and Skyrim, `-1` on the 1,956 Fallout 4 records below version 122 and `0` on the 1,872 at or
/// above it, `0` on every Starfield record (all at or above it).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum PackMonth {
    #[default]
    Any,
    /// One month, 0 (January, Morning Star on Skyrim) .. 11.
    Month(u8),
    Season(PackSeason),
}

impl PackMonth {
    /// Decode the stored `PSDT` month byte of a record of `form_version`. A value outside `-1..=15` reads as Any.
    pub fn from_stored(raw: i8, form_version: u16) -> Self {
        let logical = i16::from(raw) - i16::from(form_version >= 122);
        match logical {
            0..=11 => Self::Month(logical as u8),
            12 => Self::Season(PackSeason::Spring),
            13 => Self::Season(PackSeason::Summer),
            14 => Self::Season(PackSeason::Autumn),
            15 => Self::Season(PackSeason::Winter),
            _ => Self::Any,
        }
    }

    /// True when `month` (0..=11) is the month, or one of the season's three (Spring March-May, Summer
    /// June-August, Autumn September-November, Winter December-February).
    pub fn includes(self, month: u32) -> bool {
        match self {
            Self::Any => true,
            Self::Month(m) => month == u32::from(m),
            Self::Season(PackSeason::Spring) => (2..=4).contains(&month),
            Self::Season(PackSeason::Summer) => (5..=7).contains(&month),
            Self::Season(PackSeason::Autumn) => (8..=10).contains(&month),
            Self::Season(PackSeason::Winter) => matches!(month, 11 | 0 | 1),
        }
    }
}

/// When a package is being asked about: the hour of day and, where the host
/// has a calendar for the game, the weekday (0 Sunday .. 6 Saturday) and
/// the day of the month (1-based, #6257). `None` leaves the matching
/// constraint unevaluated — a bare `f32` hour converts to that, so
/// hour-only callers are unchanged.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PackClock {
    pub hour: f32,
    pub weekday: Option<u32>,
    pub day_of_month: Option<u32>,
    /// The month of the year, 0..=11 (AIP-SCHED-002). `None` leaves a month constraint unevaluated.
    pub month: Option<u32>,
}

impl From<f32> for PackClock {
    fn from(hour: f32) -> Self {
        Self {
            hour,
            weekday: None,
            day_of_month: None,
            month: None,
        }
    }
}

/// PACK schedule window from PSDT. `start_hour = None` when the raw `time`
/// byte is -1 (0xFF) = "any time". `duration_minutes` is the PSDT duration
/// in minutes, whichever unit the record stores it in:
///
/// - FO3/FNV/Oblivion author whole **hours** (xEdit `itU32` 'Duration
///   (Hours)'; verified against FalloutNV.esm: a bartender's `8x12` = 08:00
///   for 12 h, an evening idle `20x2` = 20:00 for 2 h, a `22x10` sleep = 22:00
///   for 10 h wrapping to 08:00), scaled ×60 at decode.
/// - Skyrim/FO4/FO76/Starfield author **minutes** (xEdit `wbDiv(60)`: the
///   field is shown as hours but stored ×60; Skyrim.esm's
///   `WhiterunBraithSleep21x12` stores 720), plus a start `minute` byte
///   carried in `start_minute`. 36 vanilla Skyrim windows are not whole
///   hours, so the unit is kept (#6210).
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct PackSchedule {
    pub start_hour: Option<u8>,
    /// Minute past `start_hour` the window opens (Skyrim+ only; 0 elsewhere).
    pub start_minute: u8,
    pub duration_minutes: u32,
    /// The days the window applies on (#6079). Tested against the weekday of
    /// the moment asked about, including for the post-midnight tail of a
    /// window that wraps: no source says which day owns that tail, and the
    /// three vanilla FNV windows that wrap (`VSpecialGSGeckoHunters…`) come
    /// as MWF/TT/SS triples that cover it either way.
    pub days: PackDays,
    /// PSDT byte 2: the day of the month (1-based) the window applies on,
    /// `0` = any (#6257). Only Oblivion authors one (75 packages, e.g. the
    /// `ImpExRequest02`..`27` family); FO3/FNV author 0 on every package.
    /// Tested like [`Self::days`], against the moment asked about.
    pub date: u8,
    /// PSDT byte 0: the month (or season) the window applies in, offset-corrected for the record's form version
    /// (AIP-SCHED-002). Tested against [`PackClock::month`] like [`Self::days`].
    pub month: PackMonth,
}

impl PackSchedule {
    /// True when the decoded window is one no hour can satisfy — a real
    /// `start_hour` paired with a zero duration (#3352).
    ///
    /// [`Self::active_at`] returns `false` for every hour of every day on such
    /// a schedule, so the package is invisible to `active_package`. That is
    /// what the arithmetic says; whether it is what the original engine did is
    /// **unknown**, and this predicate exists to make the case nameable and
    /// loggable instead of silently swallowed. See `active_at`'s notes for the
    /// census and the evidence gap.
    pub fn is_unsatisfiable(&self) -> bool {
        self.start_hour.is_some() && self.duration_minutes == 0
    }

    /// True when `hour` (0..24, fractional) falls in `[start, start + duration)`
    /// mod 24, with `start` = `start_hour` + `start_minute` / 60.
    /// Any-time (`start_hour == None`) is always active.
    ///
    /// # The zero-duration hole (#3352) — known, deliberately not "fixed"
    ///
    /// `start_hour = Some(h), duration_minutes = 0` makes the window
    /// `[h, h)` — empty, so this returns `false` at every hour and the
    /// package can never be selected. A census of `FalloutNV.esm` finds **12**
    /// packages in that state, 5 of them `Travel` (an implemented procedure):
    /// `HVPaladinPatrolGoToLocker` (7×0), `RCSecurityUnlockHangar6x0Alt`
    /// (6×0), `VChupacabraNightkinMoveToPen` (0×0) and the two
    /// `Evergreen…GladiatorEntrance` packages (12×0). Their actors will simply
    /// never travel.
    ///
    /// No replacement semantic is adopted here, because none could be
    /// sourced. xEdit's `wbDefinitionsFNV.pas` types the field as a bare
    /// `wbInteger('Duration (Hours)', itU32)` — no sentinel, no enum, no
    /// default — and the GECK documentation reachable from this workspace
    /// never states what a zero-length schedule window does. Picking a value
    /// (always-active? one hour? complete-on-arrival?) would be inventing
    /// engine behaviour, which is the one thing this parser must not do.
    /// What would settle it: the GECK's own `Package` Schedule-tab
    /// documentation, or an observed vanilla actor running one of the five
    /// Travel packages above.
    ///
    /// The complementary cases were censused at the same time and are all
    /// handled correctly — they are pinned by tests so they stay that way:
    /// 2,813 packages use `time = -1` (`start_hour = None`, always active);
    /// 20 records carry `duration > 24`, which degenerates to always-active
    /// through the wrap branch; and **zero** FNV packages carry a negative
    /// duration, so the `duration.max(0)` clamp in `parse_pack` never fires
    /// on this corpus.
    pub fn active_at(&self, clock: impl Into<PackClock>) -> bool {
        let PackClock {
            hour,
            weekday,
            day_of_month,
            month,
        } = clock.into();
        if weekday.is_some_and(|weekday| !self.days.includes(weekday)) {
            return false;
        }
        if month.is_some_and(|month| !self.month.includes(month)) {
            return false;
        }
        if self.date != 0 && day_of_month.is_some_and(|day| day != u32::from(self.date)) {
            return false;
        }
        let Some(start) = self.start_hour else {
            return true;
        };
        let start = start as f32 + self.start_minute as f32 / 60.0;
        let end = start + self.duration_minutes as f32 / 60.0;
        let h = hour.rem_euclid(24.0);
        if end <= 24.0 {
            h >= start && h < end
        } else {
            h >= start || h < end - 24.0 // wraps past midnight
        }
    }
}

impl PackRecord {
    /// The reference this package's location names (`PLDT` type 0, *Near
    /// Reference*, or the first such Skyrim+ `Location` data input): where a
    /// Travel goes, and the package location Papyrus `MoveToPackageLocation`
    /// places an actor at (XCT-LOC-006). `None` for any other location type.
    pub fn location_reference(&self) -> Option<u32> {
        let inputs = self.data_inputs.iter().filter_map(|input| match &input.value {
            PackDataValue::Location(location) => Some(location),
            _ => None,
        });
        self.location.iter().chain(inputs).find_map(|location| match location.target {
            PackLocationTarget::NearReference(form) if form != 0 => Some(form),
            _ => None,
        })
    }

    /// Resolve this package's force-greet line across both dialects
    /// (#5367 Phase F / Skyrim follow-up). FO3/FNV: `PKDT` procedure
    /// 15 (Dialogue) + `PKDD`'s topic. Skyrim+: a `ForceGreet` leaf in
    /// the type-19 tree, its topic read through the leaf's `PKC2`
    /// input indexes (falling back to any `Topic`-typed input when the
    /// leaf authors none — the template inheritance case). The
    /// `procedure_type == 15` byte test can't false-positive on a
    /// Skyrim tree pack: those read 18/19, and the FO3/FNV enum stops
    /// at 16.
    ///
    /// `template` is the `package_template_form_id` chase the caller
    /// already resolves for `AmbientBehavior::from_package` — the
    /// package's `PKCU` template from the loaded index, or the package
    /// itself when it references none. A Skyrim concrete package names
    /// its behaviour only through the template and carries data-input
    /// *values*; the tree lives on the template (#5511 census: 334 of
    /// the 339 Skyrim.esm force-greet packs are template instances —
    /// only the 5 templates author a tree of their own). The leaf is
    /// therefore sought on the package's own tree first, then the
    /// template's; the topic is read from the instance's own data
    /// inputs at the leaf's indexes first, then the template's — the
    /// instance's `PDTO` is the authored override, the template's the
    /// default.
    pub fn force_greet(&self, template: &PackRecord) -> ForceGreetLine {
        const PROCEDURE_DIALOGUE: u32 = 15;
        if self.procedure_type == PROCEDURE_DIALOGUE {
            return match self.dialogue_topic {
                Some(topic) => ForceGreetLine::Topic(topic),
                None => ForceGreetLine::GenericGreeting,
            };
        }
        let Some(leaf) = self
            .procedures
            .iter()
            .chain(template.procedures.iter())
            .find(|procedure| procedure.procedure_type == "ForceGreet")
        else {
            return ForceGreetLine::NotAForceGreet;
        };
        let topic_from = |input: &PackDataInput| {
            let PackDataValue::Topics(topics) = &input.value else {
                return None;
            };
            topics
                .iter()
                .find(|topic| topic.topic_type == 0 && topic.value != 0)
                .map(|topic| topic.value)
        };
        let topic = leaf
            .data_input_indexes
            .iter()
            .find_map(|index| {
                self.data_inputs
                    .iter()
                    .find(|input| input.index == *index)
                    .and_then(topic_from)
                    .or_else(|| {
                        template
                            .data_inputs
                            .iter()
                            .find(|input| input.index == *index)
                            .and_then(topic_from)
                    })
            })
            .or_else(|| {
                // No indexed input carried a topic — the leaf inherits
                // its template's inputs (concrete packs reference the
                // template's slots only through `PKCU`). Any authored
                // `Topic` input on the pack or its template is the same
                // authored line.
                self.data_inputs
                    .iter()
                    .chain(template.data_inputs.iter())
                    .find_map(topic_from)
            });
        match topic {
            Some(topic) => ForceGreetLine::Topic(topic),
            None => ForceGreetLine::GenericGreeting,
        }
    }

    /// Whether the package lets its actor take part in NPC-to-NPC random
    /// conversations (`PKDT` interrupt flag `0x2`, CK *Package Flags*:
    /// "Allow the actor to participate in random conversations").
    pub fn allows_random_conversations(&self) -> bool {
        self.interrupt_flags & PKDT_INTERRUPT_RANDOM_CONVERSATIONS != 0
    }

    /// True when this package's procedure is `Sandbox` (the idle-in-area
    /// behavior that drives furniture use).
    pub fn is_sandbox(&self) -> bool {
        self.procedure_type == PROCEDURE_SANDBOX
    }

    /// True when this package's procedure is `Wander` (walk to random
    /// points within a radius, pause, repeat).
    pub fn is_wander(&self) -> bool {
        self.procedure_type == PROCEDURE_WANDER
    }

    /// True when this package's procedure is `Travel` (walk once to the
    /// PLDT location and stop).
    pub fn is_travel(&self) -> bool {
        self.procedure_type == PROCEDURE_TRAVEL
    }

    /// True when this package's procedure is `Follow` (continuously
    /// follow a target actor).
    pub fn is_follow(&self) -> bool {
        self.procedure_type == PROCEDURE_FOLLOW
    }

    /// True when this package's procedure is `Escort` (collect a target,
    /// then lead it to the PLDT location and stop).
    pub fn is_escort(&self) -> bool {
        self.procedure_type == PROCEDURE_ESCORT
    }

    /// True when this package's procedure is `Guard` (hold the PLDT
    /// location indefinitely, returning if displaced).
    pub fn is_guard(&self) -> bool {
        self.procedure_type == PROCEDURE_GUARD
    }

    /// True when this package's procedure is `Find`.
    ///
    /// Procedure `0` is also what a package with no `PKDT` procedure byte
    /// reads as - every Skyrim+ package, whose procedure tree lives in its
    /// template or its own `procedures` - so a flat FO3/FNV shape is required:
    /// no template reference and no procedure tree of its own.
    pub fn is_find(&self) -> bool {
        self.procedure_type == PROCEDURE_FIND
            && self.package_template_form_id.is_none()
            && self.procedures.is_empty()
    }

    /// True when this package's procedure is `UseItemAt`.
    pub fn is_use_item_at(&self) -> bool {
        self.procedure_type == PROCEDURE_USE_ITEM_AT
    }

    /// True when this package's procedure is `Ambush`.
    pub fn is_ambush(&self) -> bool {
        self.procedure_type == PROCEDURE_AMBUSH
    }

    /// True when this package's procedure is `Accompany`.
    pub fn is_accompany(&self) -> bool {
        self.procedure_type == PROCEDURE_ACCOMPANY
    }

    /// True when this package's procedure is `UseWeapon`.
    pub fn is_use_weapon(&self) -> bool {
        self.procedure_type == PROCEDURE_USE_WEAPON
    }

    /// True when this package's procedure is `FleeNotCombat` (keep away
    /// from the `PTDT` target, or hold at the `PLDT` refuge).
    pub fn is_flee_not_combat(&self) -> bool {
        self.procedure_type == PROCEDURE_FLEE_NOT_COMBAT
    }

    /// True when this package's procedure is `Patrol` (v0: identical to
    /// Wander's random-point-in-radius algorithm — see
    /// [`PROCEDURE_PATROL`]'s doc for why).
    pub fn is_patrol(&self) -> bool {
        self.procedure_type == PROCEDURE_PATROL
    }

    /// Whether this package's schedule includes `hour`. No PSDT → always
    /// active (the package is condition/location-gated, not time-gated).
    pub fn scheduled_active_at(&self, clock: impl Into<PackClock>) -> bool {
        let clock = clock.into();
        self.schedule.is_none_or(|s| s.active_at(clock))
    }
}

/// Selection rule (M42.2): an NPC's *active* package at `hour` — the first
/// package, in priority order (`NpcRecord.ai_packages` order), whose
/// schedule includes `hour` **and** whose CTDA conditions pass. This keeps
/// day-shift workers from being treated as idle sandboxers — e.g. a
/// bartender whose 08:00–20:00 `AtBar` package outranks an evening `Sandbox`
/// package is *not* seated at 10:00 — and now also skips a package whose
/// author-set conditions (e.g. `GetIsID`, `GetActorValue`) don't hold.
///
/// `condition_met` is caller-supplied because the M47.1 condition evaluator
/// lives in `byroredux_scripting`, which depends on this crate — so the
/// evaluation is injected rather than called across the boundary. Pass
/// `|_| true` for the schedule-only behavior (M42.1). Empty condition lists
/// must map to `true` in the caller's predicate (Bethesda's "no conditions
/// = always fires"). Unresolved packages are skipped by the caller (pass
/// only resolved records, in order).
///
/// This is the *only* package selector (#3042). #2031 / PERF-D7-01
/// collapsed the spawn tail onto a single resolve, and the seven
/// `active_package_is_*` predicates plus the eight
/// `active_*_location`/`active_*_target` accessors it replaced were deleted
/// here — they had no remaining call site and `pub` visibility was
/// suppressing the dead-code lint. Callers resolve the winning package once
/// and read `procedure_type` / `location` / `target` (or `PackRecord::is_*`)
/// straight off it, instead of re-running this walk — which re-evaluates
/// every rejected package's CTDA conditions — once per projection. An NPC's
/// active package is a single winning `PackRecord` by construction, so all
/// those projections against the same `(packages, hour, condition_met)`
/// resolved to the same package anyway.
pub fn active_package<'a>(
    packages: impl IntoIterator<Item = &'a PackRecord>,
    clock: impl Into<PackClock>,
    condition_met: impl Fn(&PackRecord) -> bool,
) -> Option<&'a PackRecord> {
    let clock = clock.into();
    packages
        .into_iter()
        .find(|pk| pk.scheduled_active_at(clock) && condition_met(pk))
}

/// A `PTDT` / `PTD2` body: Target Type u32, Target union u32 (FormID or raw
/// value by type), Count/Distance i32 — see [`PackTarget`]. Only types 0
/// (Specific Reference) and 1 (Object ID) carry a FormID that needs
/// remapping to global space; the rest pass through raw. #5504 — Oblivion's
/// PTDT is 12 bytes in all 1,776 records and FO3 authors 26 twelve-byte
/// ones: the trailing f32 of the FO3/FNV layout is never read, so the gate
/// is the three fields decoded.
fn parse_target(data: &[u8], remap: &Option<crate::esm::reader::FormIdRemap>) -> Option<PackTarget> {
    if data.len() < PACK_LOCATION_LEN {
        return None;
    }
    let mut r = SubReader::new(data);
    let target_type = r.u32_or_default();
    let raw = r.u32_or_default();
    let count_or_distance = r.i32_or_default();
    let target = match target_type {
        0 => PackTargetKind::SpecificReference(remap_fid(raw, remap)),
        1 => PackTargetKind::ObjectId(remap_fid(raw, remap)),
        _ => PackTargetKind::Other(raw),
    };
    Some(PackTarget {
        target_type,
        target,
        count_or_distance,
    })
}

fn parse_location(
    data: &[u8],
    remap: &Option<crate::esm::reader::FormIdRemap>,
) -> Option<PackLocation> {
    if data.len() < PACK_LOCATION_LEN {
        return None;
    }
    let mut r = SubReader::new(data);
    let location_type = r.u32_or_default();
    let raw = r.u32_or_default();
    let radius = r.i32_or_default();
    let target = match location_type {
        0 => PackLocationTarget::NearReference(remap_fid(raw, remap)),
        1 => PackLocationTarget::InCell(remap_fid(raw, remap)),
        4 => PackLocationTarget::ObjectId(remap_fid(raw, remap)),
        // Skyrim type 6 is a KYWD FormID, but the legacy public enum does
        // not expose a keyword variant. Keep it raw here; typed scene
        // package execution currently resolves specific references only.
        _ => PackLocationTarget::Other(raw),
    };
    Some(PackLocation {
        location_type,
        target,
        radius,
    })
}

fn parse_data_target(
    data: &[u8],
    remap: &Option<crate::esm::reader::FormIdRemap>,
) -> Option<PackDataTarget> {
    if data.len() < PACK_LOCATION_LEN {
        return None;
    }
    let mut r = SubReader::new(data);
    let target_type = r.i32_or_default();
    let raw = r.u32_or_default();
    let count_or_distance = r.i32_or_default();
    let target = match target_type {
        0 => PackDataTargetKind::SpecificReference(remap_fid(raw, remap)),
        1 => PackDataTargetKind::ObjectId(remap_fid(raw, remap)),
        2 => PackDataTargetKind::ObjectType(raw),
        3 => PackDataTargetKind::LinkedReference(remap_fid(raw, remap)),
        4 => PackDataTargetKind::ReferenceAlias(raw as i32),
        6 => PackDataTargetKind::SelfTarget,
        _ => PackDataTargetKind::Other(raw),
    };
    Some(PackDataTarget {
        target_type,
        target,
        count_or_distance,
    })
}

fn parse_data_value(
    value_type: &str,
    subs: &[SubRecord],
    remap: &Option<crate::esm::reader::FormIdRemap>,
) -> PackDataValue {
    if value_type == "Topic" {
        let topics = subs
            .iter()
            .filter(|sub| sub.sub_type == *b"PDTO" && sub.data.len() >= 8)
            .map(|sub| {
                let mut r = SubReader::new(&sub.data);
                let topic_type = r.u32_or_default();
                let raw = r.u32_or_default();
                PackTopicData {
                    topic_type,
                    value: if topic_type == 0 {
                        remap_fid(raw, remap)
                    } else {
                        raw
                    },
                }
            })
            .collect();
        return PackDataValue::Topics(topics);
    }

    let Some(value) = subs.first() else {
        return PackDataValue::Raw {
            sub_type: *b"NONE",
            data: Vec::new(),
        };
    };
    match (&value.sub_type, value_type) {
        (b"CNAM", "Bool") => PackDataValue::Bool(value.data.first().copied().unwrap_or(0) != 0),
        (b"CNAM", "Integer") if value.data.len() >= 4 => PackDataValue::Integer(
            u32::from_le_bytes(value.data[..4].try_into().expect("four-byte slice")),
        ),
        (b"CNAM", "Float") if value.data.len() >= 4 => PackDataValue::Float(f32::from_bits(
            u32::from_le_bytes(value.data[..4].try_into().expect("four-byte slice")),
        )),
        (b"PLDT", _) => parse_location(&value.data, remap)
            .map(PackDataValue::Location)
            .unwrap_or_else(|| PackDataValue::Raw {
                sub_type: value.sub_type,
                data: value.data.clone(),
            }),
        (b"PTDA", _) => parse_data_target(&value.data, remap)
            .map(PackDataValue::Target)
            .unwrap_or_else(|| PackDataValue::Raw {
                sub_type: value.sub_type,
                data: value.data.clone(),
            }),
        _ => PackDataValue::Raw {
            sub_type: value.sub_type,
            data: value.data.clone(),
        },
    }
}

fn parse_skyrim_package_data(
    subs: &[SubRecord],
    remap: &Option<crate::esm::reader::FormIdRemap>,
) -> Vec<PackDataInput> {
    let Some(pkcu) = subs.iter().position(|sub| sub.sub_type == *b"PKCU") else {
        return Vec::new();
    };
    let Some(xnam) = subs
        .iter()
        .enumerate()
        .skip(pkcu + 1)
        .find_map(|(index, sub)| (sub.sub_type == *b"XNAM").then_some(index))
    else {
        return Vec::new();
    };
    let metadata_start = subs[pkcu + 1..xnam]
        .iter()
        .position(|sub| sub.sub_type == *b"UNAM")
        .map_or(xnam, |offset| pkcu + 1 + offset);
    let indexes: Vec<u8> = subs[metadata_start..xnam]
        .iter()
        .filter(|sub| sub.sub_type == *b"UNAM")
        .filter_map(|sub| sub.data.first().copied())
        .collect();

    let mut inputs = Vec::new();
    let mut cursor = pkcu + 1;
    while cursor < metadata_start {
        if subs[cursor].sub_type != *b"ANAM" {
            cursor += 1;
            continue;
        }
        let value_type = read_zstring(&subs[cursor].data);
        let value_start = cursor + 1;
        let mut value_end = value_start;
        while value_end < metadata_start && subs[value_end].sub_type != *b"ANAM" {
            value_end += 1;
        }
        let ordinal = inputs.len();
        inputs.push(PackDataInput {
            index: indexes
                .get(ordinal)
                .copied()
                .unwrap_or_else(|| ordinal.min(u8::MAX as usize) as u8),
            value: parse_data_value(&value_type, &subs[value_start..value_end], remap),
            value_type,
        });
        cursor = value_end;
    }
    inputs
}

fn parse_skyrim_procedures(
    subs: &[SubRecord],
    remap: &Option<crate::esm::reader::FormIdRemap>,
) -> Vec<PackProcedure> {
    let Some(xnam) = subs.iter().position(|sub| sub.sub_type == *b"XNAM") else {
        return Vec::new();
    };
    let mut procedures = Vec::new();
    let mut current: Option<PackProcedure> = None;
    for sub in &subs[xnam + 1..] {
        match &sub.sub_type {
            b"ANAM" => {
                if let Some(procedure) = current.take()
                    && !procedure.procedure_type.is_empty() {
                        procedures.push(procedure);
                    }
                if read_zstring(&sub.data) == "Procedure" {
                    current = Some(PackProcedure::default());
                }
            }
            b"CTDA" | b"CIS1" | b"CIS2" => {
                if let Some(procedure) = current.as_mut() {
                    push_ctda(sub, remap, &mut procedure.conditions);
                }
            }
            b"PNAM" => {
                if let Some(procedure) = current.as_mut() {
                    procedure.procedure_type = read_zstring(&sub.data);
                }
            }
            b"FNAM" if sub.data.len() >= 4 => {
                if let Some(procedure) = current.as_mut() {
                    procedure.flags =
                        u32::from_le_bytes(sub.data[..4].try_into().expect("four-byte slice"));
                }
            }
            b"PKC2" => {
                if let (Some(procedure), Some(index)) =
                    (current.as_mut(), sub.data.first().copied())
                {
                    procedure.data_input_indexes.push(index);
                }
            }
            // A post-tree UNAM begins the public-input metadata array. POBA
            // begins the package-fragment trailer. Neither belongs to a leaf.
            b"UNAM" | b"POBA" => break,
            _ => {}
        }
    }
    if let Some(procedure) = current
        && !procedure.procedure_type.is_empty() {
            procedures.push(procedure);
        }
    procedures
}

pub fn parse_pack(
    form_id: u32,
    subs: &[SubRecord],
    remap: &Option<crate::esm::reader::FormIdRemap>,
    game: GameKind,
) -> PackRecord {
    parse_pack_versioned(form_id, subs, remap, game, 0)
}

/// [`parse_pack`] for a record of a known `form_version` (the record header's): the `PSDT` month byte is stored
/// +1 from form version 122 (AIP-SCHED-002). `parse_pack` is this with version 0, the pre-122 reading.
pub fn parse_pack_versioned(
    form_id: u32,
    subs: &[SubRecord],
    remap: &Option<crate::esm::reader::FormIdRemap>,
    game: GameKind,
    form_version: u16,
) -> PackRecord {
    let mut out = PackRecord {
        form_id,
        ..Default::default()
    };
    // #2414 / TD2-117 — the universal named fields come from the shared
    // walker instead of a hand-rolled copy of its arms. It ignores every
    // other sub-record, so the per-record loop below is unchanged.
    let common = CommonNamedFields::from_subs_with_remap(subs, remap);
    out.editor_id = common.editor_id;
    let mut idle_event = None;
    let pkcu_index = subs.iter().position(|sub| sub.sub_type == *b"PKCU");
    for (sub_index, sub) in subs.iter().enumerate() {
        match &sub.sub_type {
            b"POBA" if game == GameKind::Fallout3NV => idle_event = Some(PackageFragmentEvent::Begin),
            b"POEA" if game == GameKind::Fallout3NV => idle_event = Some(PackageFragmentEvent::End),
            b"POCA" if game == GameKind::Fallout3NV => idle_event = Some(PackageFragmentEvent::Change),
            b"INAM" if sub.data.len() >= 4 => {
                if let Some(event) = idle_event.take() {
                    let idle = remap_fid(SubReader::new(&sub.data).u32_or_default(), remap);
                    let idle = (idle != 0).then_some(idle);
                    match event {
                        PackageFragmentEvent::Begin => out.event_idles.begin = idle,
                        PackageFragmentEvent::End => out.event_idles.end = idle,
                        PackageFragmentEvent::Change => out.event_idles.change = idle,
                    }
                }
            }
            // M47.2 — the package fragment script and its bindings.
            b"VMAD" if !sub.data.is_empty() => {
                out.script_instance = Some(ScriptInstanceData::parse_with_remap(&sub.data, remap));
                out.script_fragments = parse_package_fragments(&sub.data);
            }
            // #5504 — Oblivion's legacy 4-byte PKDT: u16 flags @0, u8
            // procedure @2, one junk byte @3. `Oblivion.esm` authors 561 of
            // them beside 6,648 eight-byte ones; validated against EDIDs
            // (49/50 "…Sleep…" carry 4, 24/24 "…Wander…" carry 5, 14/19
            // "…Follow…" carry 1 — the same 0..=6 procedure enum the
            // 8-byte form uses). Skipping it left 479 Wander/Travel/Eat/
            // Sleep/Follow/Escort packages reading as Find.
            b"PKDT" if (4..8).contains(&sub.data.len()) => {
                let mut r = SubReader::new(&sub.data);
                out.package_flags = u32::from(r.u16_or_default());
                out.procedure_type = r.u8_or_default() as u32;
            }
            b"PKDT" if sub.data.len() >= 8 => {
                let mut r = SubReader::new(&sub.data);
                out.package_flags = r.u32_or_default();
                // Skyrim+ (type byte 18/19): the interrupt flags.
                if sub.data.len() >= PKDT_SKYRIM_MIN_LEN && matches!(sub.data[PKDT_TYPE], 18 | 19) {
                    out.interrupt_flags =
                        SubReader::new(&sub.data[PKDT_SKYRIM_INTERRUPT_FLAGS..]).u16_or_default();
                }
                // FO3/FNV PKDT: the procedure type is a single BYTE at
                // offset 4, followed by type-specific / flags2 bytes.
                // Reading it as a u32 (the pre-M42 bug) polluted the
                // type with the next 3 bytes — e.g. a Sandbox (12)
                // package parsed as 3452816652 / 268 / 65292. Masking to
                // the byte restores the clean 0..=16 enum (verified
                // against a full FalloutNV.esm sweep).
                out.procedure_type = r.u8_or_default() as u32;
            }
            b"PKCU" if sub.data.len() >= PKCU_MIN_LEN => {
                let mut r = SubReader::new(&sub.data);
                out.data_input_count = r.u32_or_default();
                let template = remap_fid(r.u32_or_default(), remap);
                out.package_template_form_id = (template != 0).then_some(template);
                out.package_template_version = r.u32_or_default();
            }
            b"PKDD" if sub.data.len() >= 8 => {
                // #5367 Phase F — the Dialogue procedure's data input: the
                // topic to force. xEdit FO3 (`wbDefinitionsFO3.pas`
                // PKDD) / FNV (`wbDefinitionsFNV.pas` PKDD) layout:
                // FOV f32 @0, Topic FormID @4, Flags u32 @8, unused 4 @12,
                // Dialogue Type u32 @16 (#5376: 0 = Conversation,
                // 1 = Say To — a spoken line without a menu, never a
                // player conversation), unknown 4 @20. The type is
                // `SetOptionalFrom(3)`: 12/16-byte payloads carry none and
                // read as Conversation. Byte 0 is the LOW BYTE OF THE FOV
                // FLOAT (0x00 for every round FOV) — reading it left the
                // Say-To gate dead on all vanilla data (#5492).
                out.dialogue_type = sub
                    .data
                    .get(16..20)
                    .map(|b| u32::from_le_bytes(b.try_into().expect("four-byte slice")))
                    .map_or(0, |ty| u8::try_from(ty).unwrap_or(u8::MAX));
                let topic = remap_fid(
                    u32::from_le_bytes(sub.data[4..8].try_into().unwrap()),
                    remap,
                );
                out.dialogue_topic = (topic != 0).then_some(topic);
            }
            b"PSDT" if sub.data.len() >= 8 => {
                // FO3/FNV PSDT (8 bytes): month i8, dayOfWeek i8, date u8,
                // time i8 (hour; -1/0xFF = any), duration i32 (hours).
                // Verified vs FalloutNV.esm (AtBar 8x12, Evening 20x2,
                // Sleep 22x10). `time` sits at offset 3 in both eras.
                //
                // #2012 / LC0716-01 — Skyrim+ PSDT grew to 12 bytes: the
                // same month/day/date/hour i8 quartet, plus a new
                // `minute` i8 (offset 4) and 3 bytes of padding,
                // pushing `duration` from offset 4 to offset 8. Reading
                // offset 4 unconditionally on a Skyrim+ record misreads
                // `minute` + padding as `duration`. Cross-checked against
                // wrye-bash's MelPackSchedule (new, 12 B) vs
                // MelPackScheduleOld (old, 8 B). `uses_prebaked_facegen`
                // is Redux's existing "post-Skyrim" predicate (Skyrim /
                // FO4 / FO76 / Starfield) — reused here rather than
                // inventing a second one for the same era split.
                //
                // #6210 — and the 12-byte duration is MINUTES: xEdit types it
                // `wbInteger('Duration (Hours)', itU32, wbDiv(60, 4))`
                // (TES5 / FO4 / SF1), i.e. displayed ÷60. Skyrim.esm's
                // `WhiterunBraithSleep21x12` stores hour 21, duration 720.
                // Read as hours, 1,536 of 1,545 timed Skyrim windows ran past
                // 24 h and every scheduled package was active around the clock.
                // The 8-byte FO3/FNV (and Oblivion) duration stays plain hours
                // (`FNV.pas` / `TES4.pas`: bare `itU32`).
                let time = sub.data[3] as i8;
                let skyrim_era = game.uses_prebaked_facegen();
                let duration_offset = if skyrim_era { 8 } else { 4 };
                let duration = if sub.data.len() >= duration_offset + 4 {
                    i32::from_le_bytes([
                        sub.data[duration_offset],
                        sub.data[duration_offset + 1],
                        sub.data[duration_offset + 2],
                        sub.data[duration_offset + 3],
                    ])
                } else {
                    0
                };
                let duration = duration.max(0) as u32;
                // The minute byte is only meaningful under a real hour; an
                // any-time window (-1) or an out-of-range byte opens on the hour.
                let minute = sub.data[4] as i8;
                let schedule = PackSchedule {
                    start_hour: if time < 0 { None } else { Some(time as u8) },
                    start_minute: if skyrim_era && time >= 0 && (0..60).contains(&minute) { minute as u8 } else { 0 },
                    duration_minutes: if skyrim_era { duration } else { duration.saturating_mul(60) },
                    days: PackDays::from_raw(sub.data[1] as i8),
                    date: sub.data[2],
                    month: PackMonth::from_stored(sub.data[0] as i8, form_version),
                };
                // #3352 — a `time >= 0, duration == 0` PSDT decodes to a
                // zero-length window that `active_at` can never satisfy, so
                // the package is unreachable by `active_package` at every
                // hour. Twelve vanilla FNV packages author exactly that
                // (5 of them Travel, an implemented procedure). What the
                // original engine does with a zero-length window is not
                // stated by any source reachable from here — xEdit's FNV
                // definitions type the field as a bare `itU32` with no
                // sentinel value and no enum, so there is no replacement
                // semantic to adopt without guessing at one. Surfaced rather
                // than silently swallowed: see `PackSchedule::active_at`.
                // The decline line (AIP-SCHED-003) is logged once the record is whole and
                // names the package, below.
                out.schedule = Some(schedule);
            }
            // FO3/FNV PLDT: Location Type u32, Location union u32
            // (FormID or raw value depending on type), Radius i32. Per
            // https://tes5edit.github.io/fopdoc/FalloutNV/Records/PACK.html.
            // Only types 0 (Near Reference) / 1 (In Cell) / 4 (Object ID)
            // carry a FormID that needs remapping to global space; the
            // others are self-referential and pass through raw.
            b"PLDT" if sub.data.len() >= PACK_LOCATION_LEN => {
                out.location = parse_location(&sub.data, remap);
            }
            b"PLD2" if sub.data.len() >= PACK_LOCATION_LEN => {
                if out.location2.is_none() {
                    out.location2 = parse_location(&sub.data, remap);
                }
            }
            // FO3/FNV PTDT (M42.5): Target Type u32, Target union u32
            // (FormID or raw value depending on type), Count/Distance i32.
            // A trailing Unknown f32 (offset 12) exists but has no known
            // consumer and isn't read. Per
            // https://tes5edit.github.io/fopdoc/FalloutNV/Records/PACK.html,
            // cross-checked against this file's own PLDT/PSDT arms (see
            // `PackTarget`'s doc comment). Only types 0 (Specific
            // Reference) / 1 (Object ID) carry a FormID that needs
            // remapping to global space; the rest pass through raw.
            // #5504 — Oblivion's PTDT is 12 bytes in all 1,776 records
            // (type i32, target u32, count i32): the FO3/FNV trailing f32
            // does not exist there, and FO3 authors 26 twelve-byte ones
            // too. The unread f32 is the only thing past byte 12, so the
            // gate is the three fields actually decoded.
            b"PTDT" if sub.data.len() >= PACK_LOCATION_LEN => {
                out.target = parse_target(&sub.data, remap);
            }
            // FO3/FNV PTD2 — the second target, the same 16-byte layout as
            // PTDT. Only Use Weapon authors one in vanilla (all 82 FNV and
            // 46 of the 56 FO3 packages — the other 10, scripted set pieces
            // such as the baseball pitching / batting and MS01 mine
            // packages, author none and are declined, #6462): there PTDT names the *weapon* and
            // PTD2 the thing to shoot (fopdoc "Target 2"; the Oliver
            // Ranger snipers' PTD2 is the player, `0x14`).
            b"PTD2" if sub.data.len() >= PACK_LOCATION_LEN => {
                out.target2 = parse_target(&sub.data, remap);
            }
            // FO3/FNV PKW3 — Use Weapon Data, 24 bytes (fopdoc, checked
            // against the vanilla values: the snipers carry Crouch To
            // Reload | Hold Fire When Blocked, the scripted set pieces Do
            // No Damage, every Repeat Fire package count 1).
            b"PKW3" if sub.data.len() >= PKW3_MIN_LEN => {
                let mut r = SubReader::new(&sub.data);
                let flags = r.u32_or_default();
                let fire_rate = r.u8_or_default();
                let fire_count = r.u8_or_default();
                let bursts = r.u16_or_default();
                let volley_min = r.u16_or_default();
                let volley_max = r.u16_or_default();
                let pause_min = r.f32_or_default();
                let pause_max = r.f32_or_default();
                out.use_weapon = Some(PackUseWeapon {
                    flags,
                    volley_fire: fire_rate == 1,
                    repeat_fire: fire_count == 1,
                    bursts,
                    volley_min,
                    volley_max,
                    pause_min,
                    pause_max,
                });
            }
            // PKE2 (FO3/FNV) — Escort Distance, u32 world units. #3332.
            // Escort-exclusive in vanilla FNV; the parser doesn't gate on
            // procedure type because a mod is free to author it anywhere and
            // the consumer (`AmbientBehavior::Escort`) only reads it on an
            // Escort package anyway. Zero is dropped: it means "unset" here
            // the same way a zero PLDT radius and a zero PTDT
            // `count_or_distance` do, and a zero collect range would make the
            // collect phase unsatisfiable.
            b"PKE2" if sub.data.len() >= 4 => {
                let raw = SubReader::new(&sub.data).u32_or_default();
                out.escort_distance = (raw != 0).then_some(raw);
            }
            // Package eligibility conditions (M42.2). A PACK carries a flat
            // CTDA list (no per-block nesting like QUST stages), combined
            // with the standard OR-precedence rule. FormID params are
            // remapped to global load-order space here, same as PLDT above.
            //
            // #3614 (SIBLING) — `CTDT`, the legacy fixed-layout encoding
            // `push_ctda` now also accepts, is not INFO-only: a census of
            // `Oblivion.esm` finds 18 CTDT occurrences across 17 PACK
            // records (alongside 72/45 on INFO and 3/1 on IDLE, which has
            // no condition consumer to fix). Without this arm those 17
            // packages parsed as unconditionally eligible.
            b"CTDA" | b"CTDT" | b"CIS1" | b"CIS2"
                if pkcu_index.is_none_or(|pkcu| sub_index < pkcu) =>
            {
                push_ctda(sub, remap, &mut out.conditions)
            }
            _ => {}
        }
    }
    out.data_inputs = parse_skyrim_package_data(subs, remap);
    out.procedures = parse_skyrim_procedures(subs, remap);
    out.object_class = match out.target {
        Some(PackTarget { target_type: 2, target: PackTargetKind::Other(object_type), .. }) => {
            PackObjectClass::from_object_type(game, object_type)
        }
        _ => None,
    };
    if let Some(pkcu) = subs.iter().position(|sub| sub.sub_type == *b"PKCU") {
        out.owner_quest_form_id = subs[..pkcu]
            .iter()
            .rev()
            .find(|sub| sub.sub_type == *b"QNAM" && sub.data.len() >= 4)
            .map(|sub| {
                remap_fid(
                    u32::from_le_bytes(sub.data[..4].try_into().expect("four-byte slice")),
                    remap,
                )
            })
            .filter(|form_id| *form_id != 0);
    }
    // AIP-SCHED-003 / #3352 — a real start hour with a zero duration is a window no hour satisfies, and no source
    // says what the original engine did with it (xEdit types the field as a bare integer with no sentinel; the
    // GECK says only that "the schedule cannot be in less than one hour blocks"). It stays unselectable, and this
    // is its decline line: the same shape as every other (AIP-DX-002), `pack.ambient` prints the same reason.
    if out.schedule.is_some_and(|schedule| schedule.is_unsatisfiable()) {
        log::debug!(
            "package decline: {:08X} {} procedure {}: {}",
            form_id,
            out.editor_id,
            out.procedure_type,
            ZERO_DURATION_DECLINE,
        );
    }
    out
}

/// The reason an unsatisfiable (zero-duration) schedule window is declined with (AIP-SCHED-003).
pub const ZERO_DURATION_DECLINE: &str = "unsourced-semantics (zero-duration schedule window)";

#[cfg(test)]
mod tests {
    use super::*;
    use crate::esm::records::condition::Condition;
    use crate::esm::records::test_support::sub;

    #[test]
    fn fallout_package_event_idles_are_separate_and_remapped() {
        let remap = Some(crate::esm::reader::FormIdRemap::regular(2, vec![0]));
        let subs = [
            sub(b"INAM", &0x44u32.to_le_bytes()),
            sub(b"POBA", &[]),
            sub(b"INAM", &0x0100_1111u32.to_le_bytes()),
            sub(b"POEA", &[]),
            sub(b"INAM", &0u32.to_le_bytes()),
            sub(b"POCA", &[]),
            sub(b"INAM", &0x2222u32.to_le_bytes()),
        ];
        let package = parse_pack(1, &subs, &remap, GameKind::Fallout3NV);
        assert_eq!(package.event_idles, PackEventIdles {
            begin: Some(0x0200_1111), end: None, change: Some(0x2222),
        });
        let unrelated = parse_pack(1, &subs, &remap, GameKind::Oblivion);
        assert_eq!(unrelated.event_idles, PackEventIdles::default());
    }

    /// #3042 — the seven production `active_package_is_*` wrappers were
    /// deleted as dead code (#2031 collapsed the spawn tail onto a single
    /// `active_package` resolve and left them unreachable). Their coverage
    /// is worth keeping: it pins the selector's priority / schedule / CTDA
    /// gating and the by-construction mutual exclusivity of the procedure
    /// classes. These test-local shims express exactly what the deleted
    /// wrappers did, over the surviving `active_package` +
    /// `PackRecord::is_*` pair the spawn tail actually calls.
    macro_rules! active_package_is {
        ($name:ident, $pred:ident) => {
            fn $name<'a>(
                packages: impl IntoIterator<Item = &'a PackRecord>,
                hour: f32,
                condition_met: impl Fn(&PackRecord) -> bool,
            ) -> bool {
                active_package(packages, hour, condition_met).is_some_and(PackRecord::$pred)
            }
        };
    }
    active_package_is!(active_package_is_sandbox, is_sandbox);
    active_package_is!(active_package_is_wander, is_wander);
    active_package_is!(active_package_is_travel, is_travel);
    active_package_is!(active_package_is_follow, is_follow);
    active_package_is!(active_package_is_escort, is_escort);
    active_package_is!(active_package_is_guard, is_guard);
    active_package_is!(active_package_is_patrol, is_patrol);

    /// FNV `DefaultAmbushPackage1024Hide`: PLDT is the wait location, PLD2
    /// (authored twice, identical) the ambush location.
    #[test]
    fn ambush_decodes_its_wait_and_ambush_locations() {
        let mut pkdt = Vec::new();
        pkdt.extend_from_slice(&0x0080_0000u32.to_le_bytes());
        pkdt.extend_from_slice(&[9, 0, 0, 0]);
        pkdt.extend_from_slice(&[0, 0, 0, 0]);
        let location = |kind: u32, form: u32, radius: i32| {
            let mut v = Vec::new();
            v.extend_from_slice(&kind.to_le_bytes());
            v.extend_from_slice(&form.to_le_bytes());
            v.extend_from_slice(&radius.to_le_bytes());
            v
        };
        let pack = parse_pack(
            0x1,
            &[
                sub(b"PKDT", &pkdt),
                sub(b"PKAM", Vec::<u8>::new()),
                sub(b"PLDT", location(3, 0, 256)),
                sub(b"PLD2", location(6, 0, 1024)),
                sub(b"PLD2", location(6, 0, 1024)),
            ],
            &None,
            GameKind::default(),
        );
        assert!(pack.is_ambush());
        assert_eq!(pack.location.map(|l| (l.location_type, l.radius)), Some((3, 256)));
        assert_eq!(pack.location2.map(|l| (l.location_type, l.radius)), Some((6, 1024)));
    }

    /// FNV `VHDOliverRangerSniperLeftLanePackage`, byte for byte: PTDT is
    /// the weapon (an Object ID), PTD2 the target (the player), PKW3 the
    /// fire data (Crouch To Reload | Hold Fire When Blocked, Repeat Fire).
    #[test]
    fn use_weapon_decodes_its_weapon_target_and_fire_data() {
        let mut pkdt = Vec::new();
        pkdt.extend_from_slice(&0x0C80_3000u32.to_le_bytes());
        pkdt.extend_from_slice(&[16, 0, 0, 0]);
        pkdt.extend_from_slice(&[0, 0, 0, 0]);
        let target = |kind: u32, form: u32, distance: i32| {
            let mut v = Vec::new();
            v.extend_from_slice(&kind.to_le_bytes());
            v.extend_from_slice(&form.to_le_bytes());
            v.extend_from_slice(&distance.to_le_bytes());
            v.extend_from_slice(&0f32.to_le_bytes());
            v
        };
        let mut pkw3 = Vec::new();
        pkw3.extend_from_slice(&0x0101_0000u32.to_le_bytes());
        pkw3.extend_from_slice(&[0, 1]);
        pkw3.extend_from_slice(&1u16.to_le_bytes());
        pkw3.extend_from_slice(&1u16.to_le_bytes());
        pkw3.extend_from_slice(&6u16.to_le_bytes());
        pkw3.extend_from_slice(&1.0f32.to_le_bytes());
        pkw3.extend_from_slice(&2.0f32.to_le_bytes());
        pkw3.extend_from_slice(&[0; 4]);
        let pack = parse_pack(
            0x1,
            &[
                sub(b"PKDT", &pkdt),
                sub(b"PTDT", target(1, 0x001724F2, 0)),
                sub(b"PKW3", &pkw3),
                sub(b"PTD2", target(0, 0x14, 0)),
            ],
            &None,
            GameKind::default(),
        );
        assert!(pack.is_use_weapon());
        assert_eq!(pack.target.map(|t| t.target), Some(PackTargetKind::ObjectId(0x001724F2)));
        assert_eq!(pack.target2.map(|t| t.target), Some(PackTargetKind::SpecificReference(0x14)));
        let fire = pack.use_weapon.expect("PKW3 decodes");
        assert!(fire.repeat_fire && !fire.volley_fire && !fire.does_no_damage());
        assert_eq!(fire.flags, PackUseWeapon::CROUCH_TO_RELOAD | PackUseWeapon::HOLD_FIRE_WHEN_BLOCKED);
        assert_eq!((fire.bursts, fire.volley_min, fire.volley_max), (1, 1, 6));
        assert_eq!((fire.pause_min, fire.pause_max), (1.0, 2.0));
    }

    #[test]
    fn parse_pack_picks_pkdt_flags_and_procedure() {
        let mut pkdt = Vec::new();
        pkdt.extend_from_slice(&0x0000_0421u32.to_le_bytes()); // flags
        pkdt.extend_from_slice(&6u32.to_le_bytes()); // procedure 6 = Travel
        let subs = vec![sub(b"EDID", b"TravelToWork\0"), sub(b"PKDT", &pkdt)];
        let p = parse_pack(0xA1A1, &subs, &None, GameKind::default());
        assert_eq!(p.editor_id, "TravelToWork");
        assert_eq!(p.package_flags, 0x0000_0421);
        assert_eq!(p.procedure_type, 6);
        assert!(!p.is_sandbox());
    }

    /// Skyrim+ `PKDT`: u32 flags, u8 type (18/19), u8 interrupt override,
    /// u8 speed, u8 unknown, u16 interrupt flags @ 8. *Random conversations*
    /// is `0x2`; an FO3/FNV record, whose same offset is something else,
    /// never reads it.
    #[test]
    fn skyrim_pkdt_interrupt_flags_carry_random_conversations() {
        let skyrim = |flags: u16| {
            let mut pkdt = Vec::new();
            pkdt.extend_from_slice(&0u32.to_le_bytes());
            pkdt.extend_from_slice(&[18, 0, 0, 0]);
            pkdt.extend_from_slice(&flags.to_le_bytes());
            pkdt.extend_from_slice(&[0, 0]);
            parse_pack(0x1, &[sub(b"PKDT", &pkdt)], &None, GameKind::default())
        };
        assert!(skyrim(0x0003).allows_random_conversations(), "hellos | random conversations");
        assert!(!skyrim(0x0001).allows_random_conversations(), "hellos alone");
        assert!(!skyrim(0).allows_random_conversations());

        let mut fnv = Vec::new();
        fnv.extend_from_slice(&0u32.to_le_bytes());
        fnv.extend_from_slice(&[12, 0, 0, 0]);
        fnv.extend_from_slice(&0x0002u16.to_le_bytes());
        fnv.extend_from_slice(&[0, 0]);
        let fnv = parse_pack(0x1, &[sub(b"PKDT", &fnv)], &None, GameKind::default());
        assert!(!fnv.allows_random_conversations(), "a FO3/FNV PKDT word is not the Skyrim one");
    }

    /// `force_greet` across both dialects. The FO3/FNV arm is the
    /// procedure-15 byte + `PKDD`; the Skyrim arm is the `ForceGreet`
    /// tree leaf + its `Topic` data input, reached through the leaf's
    /// `PKC2` indexes first and the any-input fallback second.
    #[test]
    fn force_greet_resolves_both_dialects() {
        // FO3/FNV: procedure 15 with and without a PKDD topic, and a
        // non-dialogue procedure refusing entirely.
        let mut pkdt = Vec::new();
        pkdt.extend_from_slice(&0u32.to_le_bytes());
        pkdt.extend_from_slice(&15u32.to_le_bytes());
        let mut pkdd = Vec::new();
        pkdd.extend_from_slice(&0u32.to_le_bytes());
        pkdd.extend_from_slice(&0x0000_0C8Eu32.to_le_bytes());
        let with_topic = parse_pack(
            0x1,
            &[sub(b"PKDT", &pkdt), sub(b"PKDD", &pkdd)],
            &None,
            GameKind::default(),
        );
        assert_eq!(
            with_topic.force_greet(&with_topic),
            ForceGreetLine::Topic(0xC8E)
        );
        let no_topic = parse_pack(
            0x2,
            &[sub(b"PKDT", pkdt.clone())],
            &None,
            GameKind::default(),
        );
        assert_eq!(
            no_topic.force_greet(&no_topic),
            ForceGreetLine::GenericGreeting
        );
        let mut travel = Vec::new();
        travel.extend_from_slice(&0u32.to_le_bytes());
        travel.extend_from_slice(&6u32.to_le_bytes());
        let travel_pack = parse_pack(
            0x3,
            &[sub(b"PKDT", &travel)],
            &None,
            GameKind::default(),
        );
        assert_eq!(
            travel_pack.force_greet(&travel_pack),
            ForceGreetLine::NotAForceGreet
        );

        // Skyrim: a ForceGreet leaf whose PKC2 indexes the Topic input.
        // An own-tree pack (the 5 templates) is its own template.
        let mut skyrim = PackRecord {
            form_id: 0x4,
            ..Default::default()
        };
        skyrim.procedures.push(PackProcedure {
            procedure_type: "ForceGreet".to_string(),
            data_input_indexes: vec![7],
            ..Default::default()
        });
        skyrim.data_inputs.push(PackDataInput {
            index: 7,
            value_type: "Topic".to_string(),
            value: PackDataValue::Topics(vec![
                // The type-1 PDTO constant the corpus authors alongside
                // the topic — skipped by the resolver.
                PackTopicData {
                    topic_type: 1,
                    value: 0x4F4B_4308,
                },
                PackTopicData {
                    topic_type: 0,
                    value: 0x000B_BA8B,
                },
            ]),
        });
        assert_eq!(
            skyrim.force_greet(&skyrim),
            ForceGreetLine::Topic(0xBBA8B)
        );

        // Template inheritance: the leaf authors no PKC2 indexes, the
        // Topic input still rides the pack — resolved by fallback.
        skyrim.procedures[0].data_input_indexes.clear();
        assert_eq!(
            skyrim.force_greet(&skyrim),
            ForceGreetLine::Topic(0xBBA8B)
        );

        // A ForceGreet leaf with no topic anywhere greets generically —
        // the authored shape of 3 of the corpus's 5 packs.
        skyrim.data_inputs.clear();
        assert_eq!(
            skyrim.force_greet(&skyrim),
            ForceGreetLine::GenericGreeting
        );

        // A tree without a ForceGreet leaf is not a force-greet pack,
        // even when it carries a Topic input (the Say procedure's shape).
        skyrim.procedures[0].procedure_type = "Say".to_string();
        skyrim.data_inputs.push(PackDataInput {
            index: 7,
            value_type: "Topic".to_string(),
            value: PackDataValue::Topics(vec![PackTopicData {
                topic_type: 0,
                value: 0x000B_BA8B,
            }]),
        });
        assert_eq!(
            skyrim.force_greet(&skyrim),
            ForceGreetLine::NotAForceGreet
        );

        // The #5511 dialect — a concrete template instance. The tree
        // (and the leaf's PKC2 indexes) live on the template; the
        // instance carries only its own data-input values. This is the
        // authored shape of 334 of Skyrim.esm's 339 force-greet packs
        // (e.g. VigilantofStendarrForcegreetDaedric 0x000CD613, whose
        // template is the 0x0003C1C4 ForceGreet pack).
        skyrim.procedures[0].procedure_type = "ForceGreet".to_string();
        let template = skyrim.clone();
        let mut instance = PackRecord {
            form_id: 0x5,
            package_template_form_id: Some(0x4),
            ..Default::default()
        };
        instance.data_inputs.push(PackDataInput {
            index: 7,
            value_type: "Topic".to_string(),
            value: PackDataValue::Topics(vec![PackTopicData {
                topic_type: 0,
                value: 0x000B_30FA,
            }]),
        });
        assert_eq!(
            instance.force_greet(&template),
            ForceGreetLine::Topic(0xB30FA),
            "the instance's own PDTO topic must win at the template \
             leaf's indexes"
        );
        // Without its own topic the instance inherits the template's —
        // the default-value semantic of the leaf's input slot.
        instance.data_inputs.clear();
        assert_eq!(
            instance.force_greet(&template),
            ForceGreetLine::Topic(0xBBA8B)
        );
        // No topic anywhere on the pair: generic greeting (14 of the
        // 334 corpus instances, whose templates author none either).
        let mut bare_template = template.clone();
        bare_template.data_inputs.clear();
        assert_eq!(
            instance.force_greet(&bare_template),
            ForceGreetLine::GenericGreeting
        );
        // An instance whose template has no ForceGreet tree at all
        // classifies NotAForceGreet, not generic — it isn't one.
        let mut wander_template = bare_template.clone();
        wander_template.procedures[0].procedure_type = "Wander".to_string();
        assert_eq!(
            instance.force_greet(&wander_template),
            ForceGreetLine::NotAForceGreet
        );
    }

    /// The procedure type is a single BYTE at PKDT offset 4. Real FNV
    /// PKDTs carry type-specific data in the 3 bytes after it; the
    /// pre-M42 u32 read polluted the type with them (a Sandbox package
    /// parsed as e.g. 0xCC…0C instead of 12). Masking to the byte must
    /// recover 12.
    #[test]
    fn parse_pack_reads_procedure_as_byte_not_polluted_u32() {
        let mut pkdt = Vec::new();
        pkdt.extend_from_slice(&0x0000_1234u32.to_le_bytes()); // flags
        pkdt.push(12); // procedure byte = Sandbox
        pkdt.extend_from_slice(&[0xAB, 0xCD, 0xEF]); // type-specific junk
        let subs = vec![sub(b"EDID", b"DefaultSandbox\0"), sub(b"PKDT", &pkdt)];
        let p = parse_pack(0xB2B2, &subs, &None, GameKind::default());
        assert_eq!(
            p.procedure_type, 12,
            "procedure must be the byte value, not the polluted u32"
        );
        assert!(p.is_sandbox());
    }

    #[test]
    fn parse_pack_reads_skyrim_template_and_sparse_data_inputs() {
        let mut pkcu = Vec::new();
        pkcu.extend_from_slice(&3u32.to_le_bytes());
        pkcu.extend_from_slice(&0x0001_6FAAu32.to_le_bytes());
        pkcu.extend_from_slice(&3u32.to_le_bytes());
        let location = pldt(0, 0x000B_62F9, 128);
        let float = 2048.0f32.to_le_bytes();
        let subs = vec![
            sub(b"QNAM", 0x0003_372Bu32.to_le_bytes()),
            sub(b"PKCU", &pkcu),
            sub(b"ANAM", b"Location\0"),
            sub(b"PLDT", &location),
            sub(b"ANAM", b"Bool\0"),
            sub(b"CNAM", [1]),
            sub(b"ANAM", b"Float\0"),
            sub(b"CNAM", float),
            sub(b"UNAM", [0]),
            sub(b"UNAM", [2]),
            sub(b"UNAM", [4]),
            sub(b"XNAM", [5]),
        ];
        let p = parse_pack(0xA1, &subs, &None, GameKind::Skyrim);
        assert_eq!(p.package_template_form_id, Some(0x0001_6FAA));
        assert_eq!(p.owner_quest_form_id, Some(0x0003_372B));
        assert_eq!(p.data_input_count, 3);
        assert_eq!(p.package_template_version, 3);
        assert_eq!(p.data_inputs.len(), 3);
        assert_eq!(p.data_inputs[0].index, 0);
        assert_eq!(
            p.data_inputs[0].value,
            PackDataValue::Location(PackLocation {
                location_type: 0,
                target: PackLocationTarget::NearReference(0x000B_62F9),
                radius: 128,
            })
        );
        assert_eq!(p.data_inputs[1].index, 2);
        assert_eq!(p.data_inputs[1].value, PackDataValue::Bool(true));
        assert_eq!(p.data_inputs[2].index, 4);
        assert_eq!(p.data_inputs[2].value, PackDataValue::Float(2048.0));
    }

    #[test]
    fn parse_pack_reads_skyrim_procedure_leaves_and_completion_flag() {
        let subs = vec![
            sub(b"XNAM", [5]),
            sub(b"ANAM", b"Sequence\0"),
            sub(b"CITC", 0u32.to_le_bytes()),
            sub(b"PRCB", [1, 0, 0, 0, 0, 0, 0, 0]),
            sub(b"ANAM", b"Procedure\0"),
            sub(b"CITC", 0u32.to_le_bytes()),
            sub(b"PNAM", b"Travel\0"),
            sub(b"FNAM", 1u32.to_le_bytes()),
            sub(b"PKC2", [0]),
            sub(b"PKC2", [2]),
            sub(b"PKC2", [4]),
            sub(b"UNAM", [0]),
            sub(b"BNAM", b"Place to Travel\0"),
        ];
        let p = parse_pack(0xA1, &subs, &None, GameKind::Skyrim);
        assert_eq!(p.procedures.len(), 1);
        assert_eq!(p.procedures[0].procedure_type, "Travel");
        assert!(p.procedures[0].success_completes_package());
        assert_eq!(p.procedures[0].data_input_indexes, vec![0, 2, 4]);
    }

    #[test]
    fn parse_pack_keeps_package_and_procedure_conditions_separate() {
        let mut package_condition = vec![0u8; 32];
        package_condition[8..12].copy_from_slice(&72u32.to_le_bytes());
        let mut procedure_condition = vec![0u8; 32];
        procedure_condition[8..12].copy_from_slice(&58u32.to_le_bytes());
        let mut pkcu = Vec::new();
        pkcu.extend_from_slice(&0u32.to_le_bytes());
        pkcu.extend_from_slice(&0x0001_6FAAu32.to_le_bytes());
        pkcu.extend_from_slice(&1u32.to_le_bytes());
        let subs = vec![
            sub(b"CTDA", &package_condition),
            sub(b"PKCU", &pkcu),
            sub(b"XNAM", [1]),
            sub(b"ANAM", b"Procedure\0"),
            sub(b"CTDA", &procedure_condition),
            sub(b"PNAM", b"Travel\0"),
            sub(b"FNAM", 1u32.to_le_bytes()),
        ];

        let p = parse_pack(0xA1, &subs, &None, GameKind::Skyrim);

        assert_eq!(p.conditions.len(), 1);
        assert_eq!(p.conditions[0].function_index, 72);
        assert_eq!(p.procedures.len(), 1);
        assert_eq!(p.procedures[0].conditions.len(), 1);
        assert_eq!(p.procedures[0].conditions[0].function_index, 58);
    }

    #[test]
    fn parse_pack_reads_skyrim_ptda_target_variants() {
        let mut target = Vec::new();
        target.extend_from_slice(&4i32.to_le_bytes());
        target.extend_from_slice(&7u32.to_le_bytes());
        target.extend_from_slice(&256i32.to_le_bytes());
        let subs = vec![
            sub(b"PKCU", 12u8.to_le_bytes()),
            sub(b"ANAM", b"TargetSelector\0"),
            sub(b"PTDA", &target),
            sub(b"UNAM", [9]),
            sub(b"XNAM", [1]),
        ];
        let p = parse_pack(0xA1, &subs, &None, GameKind::Skyrim);
        assert_eq!(
            p.data_inputs[0].value,
            PackDataValue::Target(PackDataTarget {
                target_type: 4,
                target: PackDataTargetKind::ReferenceAlias(7),
                count_or_distance: 256,
            })
        );
    }

    fn pack(procedure: u32, schedule: Option<PackSchedule>) -> PackRecord {
        PackRecord {
            procedure_type: procedure,
            schedule,
            ..Default::default()
        }
    }

    fn sched(start_hour: Option<u8>, duration_hours: u32) -> Option<PackSchedule> {
        Some(PackSchedule {
            start_hour,
            duration_minutes: duration_hours * 60,
            ..Default::default()
        })
    }

    /// #3352 — pins the zero-duration hole as *known*, not as correct.
    /// `HVPaladinPatrolGoToLocker` (0x0e327d) authors `time = 7,
    /// duration = 0`; the resulting window is `[7, 7)`, empty at every hour,
    /// so `active_package` can never select it. Twelve vanilla FNV packages
    /// are in this state. If a future change adopts a real semantic for zero
    /// duration — sourced, not guessed — this test is the one to update, and
    /// `is_unsatisfiable` is the predicate that names the case.
    #[test]
    fn zero_duration_window_is_unsatisfiable_at_every_hour() {
        let schedule = PackSchedule {
            start_hour: Some(7),
            duration_minutes: 0,
            ..Default::default()
        };
        assert!(schedule.is_unsatisfiable());
        for hour in 0..24 {
            assert!(
                !schedule.active_at(hour as f32),
                "hour {hour} must not satisfy an empty [7, 7) window (#3352)"
            );
        }
        // `VChupacabraNightkinMoveToPen` — start_hour 0 takes the same arm.
        assert!(!PackSchedule {
            start_hour: Some(0),
            duration_minutes: 0,
            ..Default::default()
        }
        .active_at(0.0));
    }

    /// The complementary shapes from the same #3352 census, all of which are
    /// handled correctly today. Pinned so the eventual zero-duration fix
    /// cannot quietly break them: 2,813 FNV packages are `time = -1`, and 20
    /// carry `duration > 24`.
    #[test]
    fn always_active_schedule_shapes_stay_always_active() {
        // `time = -1` → start_hour None → always active regardless of duration.
        for duration in [0, 1, 24, 128] {
            let any = PackSchedule {
                start_hour: None,
                duration_minutes: duration * 60,
                ..Default::default()
            };
            assert!(!any.is_unsatisfiable());
            for hour in 0..24 {
                assert!(any.active_at(hour as f32), "any-time must cover {hour}");
            }
        }
        // `duration > 24` degenerates to always-active through the wrap
        // branch (Patrol 128, Travel 73 / 71 / 128, … — 20 records).
        for (start, duration) in [(6u8, 128u32), (0, 73), (18, 71), (23, 25)] {
            let wrapping = PackSchedule {
                start_hour: Some(start),
                duration_minutes: duration * 60,
                ..Default::default()
            };
            for hour in 0..24 {
                assert!(
                    wrapping.active_at(hour as f32),
                    "{start}x{duration} must cover hour {hour}"
                );
            }
        }
        // Exactly 24 hours is the boundary between the two branches and must
        // also be always-active from either side.
        for start in [0u8, 7, 23] {
            let full_day = PackSchedule {
                start_hour: Some(start),
                duration_minutes: 24 * 60,
                ..Default::default()
            };
            for hour in 0..24 {
                assert!(full_day.active_at(hour as f32), "{start}x24 misses {hour}");
            }
        }
    }

    #[test]
    fn parse_pack_reads_psdt_schedule() {
        // AtBar `8x12`: time byte = 8, duration i32 = 12 → 08:00 for 12 h.
        let psdt = [0xff, 0xff, 0x00, 0x08, 0x0c, 0, 0, 0];
        assert_eq!(
            parse_pack(0x1, &[sub(b"PSDT", psdt)], &None, GameKind::default()).schedule,
            sched(Some(8), 12)
        );
        // Any-time sandbox: time byte = -1 (0xFF) → start_hour None.
        let any = [0xff, 0xff, 0x00, 0xff, 0, 0, 0, 0];
        assert_eq!(
            parse_pack(0x2, &[sub(b"PSDT", any)], &None, GameKind::default()).schedule,
            sched(None, 0)
        );
    }

    /// A Skyrim+ (12-byte) PSDT whose month byte is `month`, any day, 08:00 for 12 hours.
    fn psdt_with_month(month: u8) -> [u8; 12] {
        [month, 0xff, 0x00, 0x08, 0x00, 0, 0, 0, 0xd0, 0x02, 0, 0]
    }

    fn month_of(month: u8, form_version: u16) -> PackMonth {
        parse_pack_versioned(0x1, &[sub(b"PSDT", psdt_with_month(month))], &None, GameKind::Fallout4, form_version)
            .schedule
            .expect("schedule decoded")
            .month
    }

    /// AIP-SCHED-002 — the month byte decodes to one canonical value, and the form-version-122 offset (xEdit
    /// stores month + 1 from there) is applied inside the parser.
    #[test]
    fn a_v122_month_zero_is_any() {
        // Below 122 the byte is the value: -1 is Any, 0 is January.
        assert_eq!(month_of(0xff, 98), PackMonth::Any);
        assert_eq!(month_of(0, 98), PackMonth::Month(0), "a stored 0 below 122 is January");
        assert_eq!(month_of(11, 98), PackMonth::Month(11));
        // At 122 and later the byte is value + 1: a stored 0 is Any, a stored 1 January.
        assert_eq!(month_of(0, 122), PackMonth::Any, "a stored 0 at 122 is Any");
        assert_eq!(month_of(1, 122), PackMonth::Month(0));
        assert_eq!(month_of(12, 122), PackMonth::Month(11));
        assert_eq!(month_of(0, 121), PackMonth::Month(0), "121 is still below the offset");
        assert_eq!(month_of(0, 200), PackMonth::Any, "a later Starfield version keeps the offset");
    }

    #[test]
    fn the_psdt_month_decodes_seasons_and_refuses_the_rest_as_any() {
        assert_eq!(month_of(12, 98), PackMonth::Season(PackSeason::Spring));
        assert_eq!(month_of(13, 98), PackMonth::Season(PackSeason::Summer));
        assert_eq!(month_of(14, 98), PackMonth::Season(PackSeason::Autumn));
        assert_eq!(month_of(15, 98), PackMonth::Season(PackSeason::Winter));
        assert_eq!(month_of(16, 98), PackMonth::Any, "past the enum");
        assert_eq!(month_of(13, 122), PackMonth::Season(PackSeason::Spring), "the offset moves seasons too");
        assert_eq!(month_of(0x80, 98), PackMonth::Any, "a negative byte other than -1");
        // The old FO3/FNV 8-byte layout carries the byte in the same place.
        let fnv = [0xff, 0xff, 0x00, 0x08, 12, 0, 0, 0];
        assert_eq!(
            parse_pack(0x1, &[sub(b"PSDT", fnv)], &None, GameKind::default()).schedule.unwrap().month,
            PackMonth::Any
        );
    }

    /// AIP-SCHED-002 — a month constraint gates the window when the clock knows the month, and is left
    /// unevaluated when it does not.
    #[test]
    fn psdt_month_gates_the_schedule() {
        let schedule = |month| PackSchedule { start_hour: None, month, ..Default::default() };
        let at = |schedule: PackSchedule, month: Option<u32>| {
            schedule.active_at(PackClock { hour: 12.0, weekday: None, day_of_month: None, month })
        };
        let march = schedule(PackMonth::Month(2));
        assert!(at(march, Some(2)));
        assert!(!at(march, Some(3)) && !at(march, Some(1)));
        assert!(at(march, None), "no calendar month: unevaluated, as a day constraint is");
        assert!(at(schedule(PackMonth::Any), Some(7)));

        let winter = schedule(PackMonth::Season(PackSeason::Winter));
        assert!([11, 0, 1].into_iter().all(|m| at(winter, Some(m))), "December, January, February");
        assert!([2, 5, 8, 10].into_iter().all(|m| !at(winter, Some(m))));
        let spring = schedule(PackMonth::Season(PackSeason::Spring));
        assert!([2, 3, 4].into_iter().all(|m| at(spring, Some(m))) && !at(spring, Some(5)) && !at(spring, Some(1)));
        let summer = schedule(PackMonth::Season(PackSeason::Summer));
        assert!([5, 6, 7].into_iter().all(|m| at(summer, Some(m))) && !at(summer, Some(8)));
        let autumn = schedule(PackMonth::Season(PackSeason::Autumn));
        assert!([8, 9, 10].into_iter().all(|m| at(autumn, Some(m))) && !at(autumn, Some(11)));
    }

    /// AIP-SCHED-003 — a zero-duration window is still unselectable at every hour; its decline reason is the
    /// shared constant `pack.ambient` prints.
    #[test]
    fn a_zero_duration_window_stays_unselectable_with_a_named_reason() {
        let mut psdt = psdt_with_month(0xff);
        psdt[8..12].copy_from_slice(&0u32.to_le_bytes());
        let pack = parse_pack_versioned(0x1, &[sub(b"PSDT", psdt)], &None, GameKind::Skyrim, 44);
        let schedule = pack.schedule.expect("schedule decoded");
        assert!(schedule.is_unsatisfiable());
        assert!((0..24).all(|hour| !schedule.active_at(hour as f32)));
        assert!(ZERO_DURATION_DECLINE.starts_with("unsourced-semantics"));
    }

    /// #2012 / LC0716-01 — Skyrim+ PSDT is 12 bytes: the same
    /// month/day/date/hour i8 quartet at offsets 0-3, a new `minute` i8
    /// at offset 4, 3 bytes of padding, then `duration` i32 at offset 8
    /// (not offset 4, where the pre-fix code read unconditionally).
    /// Pins that a Skyrim+ `GameKind` reads `duration` from the correct
    /// offset instead of misreading `minute` + padding as the duration.
    #[test]
    fn parse_pack_reads_skyrim_plus_psdt_schedule_from_offset_8() {
        // month=0xff day=0xff date=0x00 hour=0x08 minute=0x1e(30)
        // pad=[0,0,0] duration=720 minutes (0xd0020000 LE) — the 12-byte
        // Skyrim+ layout: 08:30 for 12 h.
        let psdt = [0xff, 0xff, 0x00, 0x08, 0x1e, 0, 0, 0, 0xd0, 0x02, 0, 0];
        assert_eq!(
            parse_pack(0x1, &[sub(b"PSDT", psdt)], &None, GameKind::Skyrim).schedule,
            Some(PackSchedule {
                start_hour: Some(8),
                start_minute: 30,
                duration_minutes: 720,
                ..Default::default()
            }),
            "Skyrim+ PSDT must read duration from offset 8, not offset 4 \
             (which holds `minute` + padding under the 12-byte layout), \
             and keep it in minutes"
        );

        // Same bytes read under Fallout3NV (the old 8-byte-layout era)
        // must reinterpret offset 4 (`minute`=0x1e=30) as `duration`,
        // in hours, proving the two branches genuinely diverge on this
        // input rather than coincidentally agreeing.
        assert_eq!(
            parse_pack(0x2, &[sub(b"PSDT", psdt)], &None, GameKind::Fallout3NV).schedule,
            sched(Some(8), 30),
        );
    }

    /// #6210 — the 12-byte (Skyrim/FO4/FO76/Starfield) PSDT duration is
    /// minutes (xEdit `wbDiv(60)`). Read as hours, Skyrim.esm's
    /// `WhiterunBraithSleep21x12` (hour 21, duration 720) became a 741-hour
    /// window whose wrap arm matched every hour, so every scheduled package
    /// was active around the clock.
    #[test]
    fn skyrim_plus_psdt_duration_is_minutes_so_the_window_closes() {
        let braith_sleep = [0xff, 0xff, 0x00, 21, 0, 0, 0, 0, 0xd0, 0x02, 0, 0];
        for game in [GameKind::Skyrim, GameKind::Fallout4, GameKind::Starfield] {
            let schedule = parse_pack(0x1, &[sub(b"PSDT", braith_sleep)], &None, game)
                .schedule
                .expect("schedule decoded");
            assert_eq!(schedule.duration_minutes, 720, "{game:?}");
            // 21:00 for 12 h wraps to 09:00.
            for hour in [21.0, 23.5, 0.0, 8.99] {
                assert!(schedule.active_at(hour), "{game:?}: {hour} is inside 21:00+12h");
            }
            for hour in [9.0, 12.0, 20.99] {
                assert!(!schedule.active_at(hour), "{game:?}: {hour} is outside 21:00+12h");
            }
        }

        // A 90-minute window opening at 08:30 survives to the minute.
        let half_past = [0xff, 0xff, 0x00, 8, 30, 0, 0, 0, 90, 0, 0, 0];
        let schedule = parse_pack(0x2, &[sub(b"PSDT", half_past)], &None, GameKind::Skyrim)
            .schedule
            .expect("schedule decoded");
        assert!(!schedule.active_at(8.25));
        assert!(schedule.active_at(8.5));
        assert!(schedule.active_at(9.99));
        assert!(!schedule.active_at(10.0));

        // An any-time window ignores the minute byte.
        let any_time = [0xff, 0xff, 0x00, 0xff, 0xff, 0, 0, 0, 0, 0, 0, 0];
        let schedule = parse_pack(0x3, &[sub(b"PSDT", any_time)], &None, GameKind::Skyrim)
            .schedule
            .expect("schedule decoded");
        assert_eq!((schedule.start_hour, schedule.start_minute), (None, 0));
    }

    /// #6079 — PSDT's Day-of-Week byte decodes into `PackSchedule::days` and
    /// gates `active_at` against the caller's weekday (0 Sunday .. 6
    /// Saturday). The vanilla Primm patrol / gecko hunters come as
    /// MWF (9) / TT (10) / SS (8) variants that all pass the hour test.
    #[test]
    fn psdt_day_of_week_gates_the_schedule() {
        let psdt = |day: i8| {
            // month -1, dayOfWeek, date 0, time 8, duration 4
            let mut data = vec![0xFF, day as u8, 0, 8];
            data.extend_from_slice(&4i32.to_le_bytes());
            parse_pack(0x1, &[sub(b"PSDT", data)], &None, GameKind::Fallout3NV)
                .schedule
                .expect("schedule decoded")
        };
        let at = |schedule: &PackSchedule, weekday: u32| {
            schedule.active_at(PackClock {
                hour: 9.0,
                weekday: Some(weekday),
                day_of_month: None,
                month: None,
            })
        };

        let any = psdt(-1);
        assert_eq!(any.days, PackDays::Any);
        assert!((0..7).all(|day| at(&any, day)));

        let mwf = psdt(9);
        assert_eq!(mwf.days, PackDays::MonWedFri);
        assert_eq!(
            (0..7).filter(|&day| at(&mwf, day)).collect::<Vec<_>>(),
            [1, 3, 5]
        );
        let tt = psdt(10);
        assert_eq!(
            (0..7).filter(|&day| at(&tt, day)).collect::<Vec<_>>(),
            [2, 4]
        );
        let weekends = psdt(8);
        assert_eq!(
            (0..7).filter(|&day| at(&weekends, day)).collect::<Vec<_>>(),
            [0, 6]
        );
        let weekdays = psdt(7);
        assert_eq!(
            (0..7).filter(|&day| at(&weekdays, day)).collect::<Vec<_>>(),
            [1, 2, 3, 4, 5]
        );
        let sunday = psdt(0);
        assert_eq!(sunday.days, PackDays::Day(0));
        assert!(at(&sunday, 0) && !at(&sunday, 1));
        assert_eq!(psdt(6).days, PackDays::Day(6));
        // Out-of-range bytes keep the pre-#6079 any-day reading.
        assert_eq!(psdt(11).days, PackDays::Any);
        assert_eq!(psdt(-2).days, PackDays::Any);

        // The hour test still applies on a matching day, and a host without a
        // calendar (`weekday: None`, a bare hour) leaves the constraint alone.
        assert!(!mwf.active_at(PackClock {
            hour: 13.0,
            weekday: Some(1),
            day_of_month: None,
            month: None,
        }));
        assert!(mwf.active_at(9.0));
    }

    /// #6257 — PSDT byte 2 is the day of the month (0 = any); Oblivion's
    /// `ImpExRequest02` authors `date 2, time 12, duration 5`. A clock with
    /// no calendar date leaves it unevaluated.
    #[test]
    fn psdt_date_byte_gates_on_the_day_of_the_month() {
        let mut data = vec![0xFF, 0xFF, 2, 12];
        data.extend_from_slice(&5i32.to_le_bytes());
        let schedule = parse_pack(0x1, &[sub(b"PSDT", data)], &None, GameKind::Oblivion)
            .schedule
            .expect("schedule decoded");
        assert_eq!(schedule.date, 2);
        let at = |day_of_month| {
            schedule.active_at(PackClock {
                hour: 13.0,
                weekday: Some(3),
                day_of_month,
                month: None,
            })
        };
        assert!(at(Some(2)));
        assert!(!at(Some(3)) && !at(Some(1)));
        assert!(at(None), "no calendar date: unevaluated");
        assert!(!schedule.active_at(PackClock {
            hour: 18.0,
            weekday: None,
            day_of_month: Some(2),
            month: None,
        }), "the hour window still applies");

        let mut any = vec![0xFF, 0xFF, 0, 12];
        any.extend_from_slice(&5i32.to_le_bytes());
        let any = parse_pack(0x2, &[sub(b"PSDT", any)], &None, GameKind::Oblivion)
            .schedule
            .unwrap();
        assert!((1..=31).all(|day| any.active_at(PackClock {
            hour: 13.0,
            weekday: None,
            day_of_month: Some(day),
            month: None,
        })));
    }

    /// #6079 — `active_package` walks past a package whose day does not match
    /// to the next one in priority order.
    #[test]
    fn active_package_skips_a_package_scheduled_for_another_day() {
        let mut mwf = pack(PROCEDURE_TRAVEL, sched(Some(8), 4));
        mwf.form_id = 0x10;
        mwf.schedule.as_mut().unwrap().days = PackDays::MonWedFri;
        let mut tt = pack(PROCEDURE_TRAVEL, sched(Some(8), 4));
        tt.form_id = 0x11;
        tt.schedule.as_mut().unwrap().days = PackDays::TueThu;
        let packages = [mwf, tt];
        let pick = |weekday| {
            active_package(
                packages.iter(),
                PackClock {
                    hour: 9.0,
                    weekday: Some(weekday),
                    day_of_month: None,
                    month: None,
                },
                |_| true,
            )
            .map(|p| p.form_id)
        };
        assert_eq!(pick(1), Some(0x10));
        assert_eq!(pick(2), Some(0x11));
        assert_eq!(pick(0), None);
    }

    fn pldt(location_type: u32, raw: u32, radius: i32) -> Vec<u8> {
        let mut data = Vec::new();
        data.extend_from_slice(&location_type.to_le_bytes());
        data.extend_from_slice(&raw.to_le_bytes());
        data.extend_from_slice(&radius.to_le_bytes());
        data
    }

    #[test]
    fn parse_pack_no_pldt_leaves_location_none() {
        let p = parse_pack(
            0x1,
            &[sub(b"EDID", b"NoLocation\0")],
            &None,
            GameKind::default(),
        );
        assert!(p.location.is_none());
    }

    #[test]
    fn parse_pack_reads_pldt_near_reference() {
        // Type 0 = Near Reference, radius 512 (the FNV DefaultSandbox
        // package radius).
        let data = pldt(0, 0x0001_2345, 512);
        let p = parse_pack(0x1, &[sub(b"PLDT", &data)], &None, GameKind::default());
        let loc = p.location.expect("PLDT should populate location");
        assert_eq!(loc.location_type, 0);
        assert_eq!(loc.target, PackLocationTarget::NearReference(0x0001_2345));
        assert_eq!(loc.radius, 512);
    }

    #[test]
    fn parse_pack_reads_pldt_in_cell_and_object_id() {
        let cell = pldt(1, 0x0002_ABCD, 0);
        let p = parse_pack(0x1, &[sub(b"PLDT", &cell)], &None, GameKind::default());
        assert_eq!(
            p.location.unwrap().target,
            PackLocationTarget::InCell(0x0002_ABCD)
        );

        let obj = pldt(4, 0x0003_1111, 256);
        let p = parse_pack(0x1, &[sub(b"PLDT", &obj)], &None, GameKind::default());
        assert_eq!(
            p.location.unwrap().target,
            PackLocationTarget::ObjectId(0x0003_1111)
        );
    }

    /// Types other than 0/1/4 (Near Current Location, Near Editor
    /// Location, Object Type, Near Linked Reference, At Package
    /// Location) carry no FormID — the raw union value passes through
    /// unremapped as `Other`.
    #[test]
    fn parse_pack_reads_pldt_other_types_pass_through_raw() {
        for location_type in [2u32, 3, 5, 6, 7] {
            let data = pldt(location_type, 0x0009_9999, 128);
            let p = parse_pack(0x1, &[sub(b"PLDT", &data)], &None, GameKind::default());
            let loc = p.location.unwrap();
            assert_eq!(loc.location_type, location_type);
            assert_eq!(loc.target, PackLocationTarget::Other(0x0009_9999));
        }
    }

    /// PLDT's Near Reference FormID is plugin-local at parse time; a
    /// self-reference (top byte == master count) must remap to the
    /// plugin's own global slot, mirroring `remap_condition_form_ids`'s
    /// contract for the same #1666 pattern.
    #[test]
    fn parse_pack_pldt_near_reference_remaps_form_id() {
        let remap = crate::esm::reader::FormIdRemap::regular(2, vec![0]);
        // mod_index 1 == master_slots.len() → self-reference.
        let raw = (1u32 << 24) | 0x0000_5678;
        let data = pldt(0, raw, 512);
        let p = parse_pack(
            0x1,
            &[sub(b"PLDT", &data)],
            &Some(remap),
            GameKind::default(),
        );
        assert_eq!(
            p.location.unwrap().target,
            PackLocationTarget::NearReference((2u32 << 24) | 0x0000_5678)
        );
    }

    fn ptdt(target_type: u32, raw: u32, count_or_distance: i32) -> Vec<u8> {
        let mut data = Vec::new();
        data.extend_from_slice(&target_type.to_le_bytes());
        data.extend_from_slice(&raw.to_le_bytes());
        data.extend_from_slice(&count_or_distance.to_le_bytes());
        data.extend_from_slice(&0.0f32.to_le_bytes()); // trailing Unknown f32, not read
        data
    }

    /// #3332 — `PKE2` is the authored Escort Distance. Confirmed against
    /// xEdit's `Core/wbDefinitionsFNV.pas`, which declares it
    /// `wbInteger(PKE2, 'Escort Distance', itU32)` — a spec read, not a
    /// corpus inference. All 12 vanilla FNV Escort packages carry one
    /// (values {200 x6, 300 x2, 500 x1, 600 x3}), and no non-Escort package
    /// anywhere in the 4,163-record `FalloutNV.esm` does.
    #[test]
    fn parse_pack_reads_pke2_escort_distance() {
        let p = parse_pack(
            0x0e_327d,
            &[sub(b"PKE2", 600u32.to_le_bytes())],
            &None,
            GameKind::default(),
        );
        assert_eq!(p.escort_distance, Some(600));

        // Absent on every other procedure — must stay None, not 0.
        let p = parse_pack(0x1, &[], &None, GameKind::default());
        assert_eq!(p.escort_distance, None);

        // Zero means "unset" here, the same way a zero PLDT radius and a zero
        // PTDT count_or_distance do — a zero collect range would make the
        // collect phase unsatisfiable.
        let p = parse_pack(
            0x2,
            &[sub(b"PKE2", 0u32.to_le_bytes())],
            &None,
            GameKind::default(),
        );
        assert_eq!(p.escort_distance, None);

        // A short payload is ignored rather than half-read.
        let p = parse_pack(0x3, &[sub(b"PKE2", [1u8, 2])], &None, GameKind::default());
        assert_eq!(p.escort_distance, None);
    }

    #[test]
    fn parse_pack_no_ptdt_leaves_target_none() {
        let p = parse_pack(
            0x1,
            &[sub(b"EDID", b"NoTarget\0")],
            &None,
            GameKind::default(),
        );
        assert!(p.target.is_none());
    }

    #[test]
    fn parse_pack_reads_ptdt_specific_reference() {
        // Type 0 = Specific Reference, distance 256.
        let data = ptdt(0, 0x0001_2345, 256);
        let p = parse_pack(0x1, &[sub(b"PTDT", &data)], &None, GameKind::default());
        let target = p.target.expect("PTDT should populate target");
        assert_eq!(target.target_type, 0);
        assert_eq!(
            target.target,
            PackTargetKind::SpecificReference(0x0001_2345)
        );
        assert_eq!(target.count_or_distance, 256);
    }

    /// AIP-FIND-006 -- the object-type number is translated through the owning game's enum at decode: 18 is Food
    /// on FO3 / FNV and Keys on Oblivion, and a number no class names stays `None`.
    #[test]
    fn parse_pack_translates_the_object_type_through_the_games_enum() {
        let class = |game, target_type, object_type| {
            let data = ptdt(target_type, object_type, 1);
            parse_pack(0x1, &[sub(b"PTDT", &data)], &None, game).object_class
        };
        assert_eq!(class(GameKind::Fallout3NV, 2, 18), Some(PackObjectClass::Food));
        assert_eq!(class(GameKind::Oblivion, 2, 18), Some(PackObjectClass::Key));
        assert_eq!(class(GameKind::Oblivion, 2, 13), Some(PackObjectClass::Weapon));
        assert_eq!(class(GameKind::Fallout3NV, 2, 13), Some(PackObjectClass::Ammo));
        assert_eq!(class(GameKind::Oblivion, 2, 6), Some(PackObjectClass::Container));
        assert_eq!(class(GameKind::Fallout3NV, 2, 6), None, "Containers are not searched on FO3 / FNV");
        assert_eq!(class(GameKind::Oblivion, 2, 3), None, "Armor shares CLOT's item kind on Oblivion");
        assert_eq!(class(GameKind::Skyrim, 2, 18), None, "no table for the game");
        assert_eq!(class(GameKind::Oblivion, 1, 18), None, "an Object ID target carries a FormID, not a type");
        assert_eq!(class(GameKind::Oblivion, 0, 18), None);
    }

    #[test]
    fn parse_pack_reads_ptdt_object_id_and_other_types() {
        let obj = ptdt(1, 0x0003_1111, 128);
        let p = parse_pack(0x1, &[sub(b"PTDT", &obj)], &None, GameKind::default());
        assert_eq!(
            p.target.unwrap().target,
            PackTargetKind::ObjectId(0x0003_1111)
        );

        for target_type in [2u32, 3] {
            let data = ptdt(target_type, 0x0009_9999, 0);
            let p = parse_pack(0x1, &[sub(b"PTDT", &data)], &None, GameKind::default());
            assert_eq!(p.target.unwrap().target, PackTargetKind::Other(0x0009_9999));
        }
    }

    #[test]
    fn parse_pack_ptdt_specific_reference_remaps_form_id() {
        let remap = crate::esm::reader::FormIdRemap::regular(2, vec![0]);
        let raw = (1u32 << 24) | 0x0000_5678; // mod_index 1 == master_slots.len() → self-reference
        let data = ptdt(0, raw, 0);
        let p = parse_pack(
            0x1,
            &[sub(b"PTDT", &data)],
            &Some(remap),
            GameKind::default(),
        );
        assert_eq!(
            p.target.unwrap().target,
            PackTargetKind::SpecificReference((2u32 << 24) | 0x0000_5678)
        );
    }

    #[test]
    fn pack_schedule_active_at_windows() {
        let bar = PackSchedule {
            start_hour: Some(8),
            duration_minutes: 12 * 60,
            ..Default::default()
        }; // 08:00–20:00
        assert!(bar.active_at(10.0));
        assert!(!bar.active_at(21.0));
        assert!(!bar.active_at(7.9));
        let sleep = PackSchedule {
            start_hour: Some(22),
            duration_minutes: 10 * 60,
            ..Default::default()
        }; // 22:00–08:00 (wraps midnight)
        assert!(sleep.active_at(23.0));
        assert!(sleep.active_at(2.0));
        assert!(!sleep.active_at(10.0));
        let any = PackSchedule {
            start_hour: None,
            duration_minutes: 0,
            ..Default::default()
        };
        assert!(any.active_at(0.0) && any.active_at(15.0));
    }

    #[test]
    fn active_package_selector_respects_priority_and_schedule() {
        // Bartender's daytime package outranks an evening Sandbox fallback.
        let bartender = pack(6, sched(Some(8), 12)); // Travel/AtBar 08–20
        let evening = pack(PROCEDURE_SANDBOX, sched(Some(20), 2)); // sandbox 20–22
                                                                   // 10:00 → bartender active → NOT treated as sandbox (the Trudy bug).
        assert!(!active_package_is_sandbox(
            [&bartender, &evening],
            10.0,
            |_| true
        ));
        // 21:00 → bartender off-shift, evening sandbox active.
        assert!(active_package_is_sandbox(
            [&bartender, &evening],
            21.0,
            |_| true
        ));
        // Any-time saloon sandbox behind an inactive sleep package → sandbox.
        let sleep = pack(4, sched(Some(22), 10));
        let anytime_sandbox = pack(PROCEDURE_SANDBOX, None);
        assert!(active_package_is_sandbox(
            [&sleep, &anytime_sandbox],
            10.0,
            |_| true
        ));
        // No resolvable packages → not sandbox.
        assert!(!active_package_is_sandbox(
            std::iter::empty::<&PackRecord>(),
            10.0,
            |_| true
        ));
    }

    #[test]
    fn active_package_selector_gates_on_conditions() {
        // Two packages both scheduled-active at 10:00: a higher-priority
        // Sandbox whose condition fails, and a lower-priority Sandbox with no
        // conditions. The condition predicate must skip the first and pick
        // the second — proving CTDA gating changes the selection, not just
        // the boolean.
        let mut gated = pack(PROCEDURE_SANDBOX, None);
        gated.editor_id = "GatedSandbox".into();
        gated.conditions = vec![Condition {
            function_index: 72, // GetIsID (arbitrary — the predicate decides)
            ..Default::default()
        }];
        let fallback = pack(PROCEDURE_SANDBOX, None); // no conditions
                                                      // Predicate: a package passes iff it has no conditions (models the
                                                      // caller's fail path for the gated one).
        let cond_met = |pk: &PackRecord| pk.conditions.is_empty();
        // Still sandbox overall — the fallback wins.
        assert!(active_package_is_sandbox(
            [&gated, &fallback],
            10.0,
            cond_met
        ));
        // With only the gated package, its failing condition drops it → no
        // active package → not sandbox. Contrast `|_| true` which passes it.
        assert!(!active_package_is_sandbox([&gated], 10.0, cond_met));
        assert!(active_package_is_sandbox([&gated], 10.0, |_| true));
    }

    #[test]
    fn active_package_is_wander_selector_respects_priority_and_schedule() {
        // Mirrors active_package_selector_respects_priority_and_schedule
        // with Wander swapped in for Sandbox.
        let bartender = pack(6, sched(Some(8), 12)); // Travel/AtBar 08–20
        let evening = pack(PROCEDURE_WANDER, sched(Some(20), 2)); // wander 20–22
                                                                  // 10:00 → bartender active → NOT treated as wander.
        assert!(!active_package_is_wander(
            [&bartender, &evening],
            10.0,
            |_| true
        ));
        // 21:00 → bartender off-shift, evening wander active.
        assert!(active_package_is_wander(
            [&bartender, &evening],
            21.0,
            |_| true
        ));
        // Any-time wander behind an inactive sleep package → wander.
        let sleep = pack(4, sched(Some(22), 10));
        let anytime_wander = pack(PROCEDURE_WANDER, None);
        assert!(active_package_is_wander(
            [&sleep, &anytime_wander],
            10.0,
            |_| true
        ));
        // No resolvable packages → not wander.
        assert!(!active_package_is_wander(
            std::iter::empty::<&PackRecord>(),
            10.0,
            |_| true
        ));
    }

    #[test]
    fn active_package_is_wander_selector_gates_on_conditions() {
        // Mirrors active_package_selector_gates_on_conditions with Wander.
        let mut gated = pack(PROCEDURE_WANDER, None);
        gated.editor_id = "GatedWander".into();
        gated.conditions = vec![Condition {
            function_index: 72, // GetIsID (arbitrary — the predicate decides)
            ..Default::default()
        }];
        let fallback = pack(PROCEDURE_WANDER, None); // no conditions
        let cond_met = |pk: &PackRecord| pk.conditions.is_empty();
        assert!(active_package_is_wander(
            [&gated, &fallback],
            10.0,
            cond_met
        ));
        assert!(!active_package_is_wander([&gated], 10.0, cond_met));
        assert!(active_package_is_wander([&gated], 10.0, |_| true));
    }

    #[test]
    fn active_package_is_sandbox_and_is_wander_are_mutually_exclusive() {
        // A single winning PackRecord can only satisfy one procedure check
        // — Sandbox and Wander selection over the same package list/hour
        // must never both report true.
        let sandbox_only = pack(PROCEDURE_SANDBOX, None);
        assert!(active_package_is_sandbox([&sandbox_only], 10.0, |_| true));
        assert!(!active_package_is_wander([&sandbox_only], 10.0, |_| true));

        let wander_only = pack(PROCEDURE_WANDER, None);
        assert!(!active_package_is_sandbox([&wander_only], 10.0, |_| true));
        assert!(active_package_is_wander([&wander_only], 10.0, |_| true));
    }

    #[test]
    fn active_package_is_travel_selector_respects_priority_and_schedule() {
        // Mirrors active_package_is_wander_selector_respects_priority_and_schedule
        // with Travel swapped in for Wander. Bartender uses Follow (1) here
        // — procedure 6 is now Travel itself, so it can't stand in as the
        // generic "some other procedure" placeholder anymore.
        let bartender = pack(1, sched(Some(8), 12)); // Follow/AtBar 08–20
        let evening = pack(PROCEDURE_TRAVEL, sched(Some(20), 2)); // travel 20–22
                                                                  // 10:00 → bartender active → NOT treated as travel.
        assert!(!active_package_is_travel(
            [&bartender, &evening],
            10.0,
            |_| true
        ));
        // 21:00 → bartender off-shift, evening travel active.
        assert!(active_package_is_travel(
            [&bartender, &evening],
            21.0,
            |_| true
        ));
        // Any-time travel behind an inactive sleep package → travel.
        let sleep = pack(4, sched(Some(22), 10));
        let anytime_travel = pack(PROCEDURE_TRAVEL, None);
        assert!(active_package_is_travel(
            [&sleep, &anytime_travel],
            10.0,
            |_| true
        ));
        // No resolvable packages → not travel.
        assert!(!active_package_is_travel(
            std::iter::empty::<&PackRecord>(),
            10.0,
            |_| true
        ));
    }

    #[test]
    fn active_package_is_travel_selector_gates_on_conditions() {
        // Mirrors active_package_is_wander_selector_gates_on_conditions with Travel.
        let mut gated = pack(PROCEDURE_TRAVEL, None);
        gated.editor_id = "GatedTravel".into();
        gated.conditions = vec![Condition {
            function_index: 72, // GetIsID (arbitrary — the predicate decides)
            ..Default::default()
        }];
        let fallback = pack(PROCEDURE_TRAVEL, None); // no conditions
        let cond_met = |pk: &PackRecord| pk.conditions.is_empty();
        assert!(active_package_is_travel(
            [&gated, &fallback],
            10.0,
            cond_met
        ));
        assert!(!active_package_is_travel([&gated], 10.0, cond_met));
        assert!(active_package_is_travel([&gated], 10.0, |_| true));
    }

    #[test]
    fn active_package_is_sandbox_wander_and_travel_are_mutually_exclusive() {
        // A single winning PackRecord can only satisfy one procedure check
        // — Sandbox, Wander, Travel, and Follow selection over the same
        // package list/hour must never report true for more than one.
        let sandbox_only = pack(PROCEDURE_SANDBOX, None);
        assert!(active_package_is_sandbox([&sandbox_only], 10.0, |_| true));
        assert!(!active_package_is_wander([&sandbox_only], 10.0, |_| true));
        assert!(!active_package_is_travel([&sandbox_only], 10.0, |_| true));
        assert!(!active_package_is_follow([&sandbox_only], 10.0, |_| true));

        let wander_only = pack(PROCEDURE_WANDER, None);
        assert!(!active_package_is_sandbox([&wander_only], 10.0, |_| true));
        assert!(active_package_is_wander([&wander_only], 10.0, |_| true));
        assert!(!active_package_is_travel([&wander_only], 10.0, |_| true));
        assert!(!active_package_is_follow([&wander_only], 10.0, |_| true));

        let travel_only = pack(PROCEDURE_TRAVEL, None);
        assert!(!active_package_is_sandbox([&travel_only], 10.0, |_| true));
        assert!(!active_package_is_wander([&travel_only], 10.0, |_| true));
        assert!(active_package_is_travel([&travel_only], 10.0, |_| true));
        assert!(!active_package_is_follow([&travel_only], 10.0, |_| true));

        let follow_only = pack(PROCEDURE_FOLLOW, None);
        assert!(!active_package_is_sandbox([&follow_only], 10.0, |_| true));
        assert!(!active_package_is_wander([&follow_only], 10.0, |_| true));
        assert!(!active_package_is_travel([&follow_only], 10.0, |_| true));
        assert!(active_package_is_follow([&follow_only], 10.0, |_| true));
    }

    #[test]
    fn active_package_is_follow_selector_respects_priority_and_schedule() {
        // Mirrors active_package_is_travel_selector_respects_priority_and_schedule
        // with Follow swapped in. Bartender uses Escort (2) here — 1 is now
        // Follow itself, so it can't stand in as the generic placeholder.
        let bartender = pack(2, sched(Some(8), 12)); // Escort/AtBar 08–20
        let evening = pack(PROCEDURE_FOLLOW, sched(Some(20), 2)); // follow 20–22
        assert!(!active_package_is_follow(
            [&bartender, &evening],
            10.0,
            |_| true
        ));
        assert!(active_package_is_follow(
            [&bartender, &evening],
            21.0,
            |_| true
        ));
        let sleep = pack(4, sched(Some(22), 10));
        let anytime_follow = pack(PROCEDURE_FOLLOW, None);
        assert!(active_package_is_follow(
            [&sleep, &anytime_follow],
            10.0,
            |_| true
        ));
        assert!(!active_package_is_follow(
            std::iter::empty::<&PackRecord>(),
            10.0,
            |_| true
        ));
    }

    #[test]
    fn active_package_is_follow_selector_gates_on_conditions() {
        let mut gated = pack(PROCEDURE_FOLLOW, None);
        gated.editor_id = "GatedFollow".into();
        gated.conditions = vec![Condition {
            function_index: 72,
            ..Default::default()
        }];
        let fallback = pack(PROCEDURE_FOLLOW, None);
        let cond_met = |pk: &PackRecord| pk.conditions.is_empty();
        assert!(active_package_is_follow(
            [&gated, &fallback],
            10.0,
            cond_met
        ));
        assert!(!active_package_is_follow([&gated], 10.0, cond_met));
        assert!(active_package_is_follow([&gated], 10.0, |_| true));
    }

    #[test]
    fn active_package_is_escort_selector_respects_priority_and_schedule() {
        // Mirrors active_package_is_follow_selector_respects_priority_and_schedule
        // with Escort swapped in. Bartender uses Wander (5) here — 2 is now
        // Escort itself, so it can't stand in as the generic placeholder.
        let bartender = pack(PROCEDURE_WANDER, sched(Some(8), 12)); // Wander/AtBar 08–20
        let evening = pack(PROCEDURE_ESCORT, sched(Some(20), 2)); // escort 20–22
        assert!(!active_package_is_escort(
            [&bartender, &evening],
            10.0,
            |_| true
        ));
        assert!(active_package_is_escort(
            [&bartender, &evening],
            21.0,
            |_| true
        ));
        let sleep = pack(4, sched(Some(22), 10));
        let anytime_escort = pack(PROCEDURE_ESCORT, None);
        assert!(active_package_is_escort(
            [&sleep, &anytime_escort],
            10.0,
            |_| true
        ));
        assert!(!active_package_is_escort(
            std::iter::empty::<&PackRecord>(),
            10.0,
            |_| true
        ));
    }

    #[test]
    fn active_package_is_escort_selector_gates_on_conditions() {
        let mut gated = pack(PROCEDURE_ESCORT, None);
        gated.editor_id = "GatedEscort".into();
        gated.conditions = vec![Condition {
            function_index: 72,
            ..Default::default()
        }];
        let fallback = pack(PROCEDURE_ESCORT, None);
        let cond_met = |pk: &PackRecord| pk.conditions.is_empty();
        assert!(active_package_is_escort(
            [&gated, &fallback],
            10.0,
            cond_met
        ));
        assert!(!active_package_is_escort([&gated], 10.0, cond_met));
        assert!(active_package_is_escort([&gated], 10.0, |_| true));
    }

    #[test]
    fn active_package_is_sandbox_wander_travel_follow_and_escort_are_mutually_exclusive() {
        // A single winning PackRecord can only satisfy one procedure check.
        let escort_only = pack(PROCEDURE_ESCORT, None);
        assert!(!active_package_is_sandbox([&escort_only], 10.0, |_| true));
        assert!(!active_package_is_wander([&escort_only], 10.0, |_| true));
        assert!(!active_package_is_travel([&escort_only], 10.0, |_| true));
        assert!(!active_package_is_follow([&escort_only], 10.0, |_| true));
        assert!(active_package_is_escort([&escort_only], 10.0, |_| true));

        let follow_only = pack(PROCEDURE_FOLLOW, None);
        assert!(!active_package_is_escort([&follow_only], 10.0, |_| true));
    }

    #[test]
    fn active_package_is_guard_selector_respects_priority_and_schedule() {
        // Mirrors active_package_is_travel_selector_respects_priority_and_schedule
        // with Guard swapped in. Bartender uses Follow (1) here — 14 is now
        // Guard itself, so it can't stand in as the generic placeholder.
        let bartender = pack(PROCEDURE_FOLLOW, sched(Some(8), 12)); // Follow/AtBar 08–20
        let evening = pack(PROCEDURE_GUARD, sched(Some(20), 2)); // guard 20–22
        assert!(!active_package_is_guard(
            [&bartender, &evening],
            10.0,
            |_| true
        ));
        assert!(active_package_is_guard(
            [&bartender, &evening],
            21.0,
            |_| true
        ));
        let sleep = pack(4, sched(Some(22), 10));
        let anytime_guard = pack(PROCEDURE_GUARD, None);
        assert!(active_package_is_guard(
            [&sleep, &anytime_guard],
            10.0,
            |_| true
        ));
        assert!(!active_package_is_guard(
            std::iter::empty::<&PackRecord>(),
            10.0,
            |_| true
        ));
    }

    #[test]
    fn active_package_is_guard_selector_gates_on_conditions() {
        let mut gated = pack(PROCEDURE_GUARD, None);
        gated.editor_id = "GatedGuard".into();
        gated.conditions = vec![Condition {
            function_index: 72,
            ..Default::default()
        }];
        let fallback = pack(PROCEDURE_GUARD, None);
        let cond_met = |pk: &PackRecord| pk.conditions.is_empty();
        assert!(active_package_is_guard([&gated, &fallback], 10.0, cond_met));
        assert!(!active_package_is_guard([&gated], 10.0, cond_met));
        assert!(active_package_is_guard([&gated], 10.0, |_| true));
    }

    #[test]
    fn active_package_is_patrol_selector_respects_priority_and_schedule() {
        // Mirrors active_package_is_wander_selector_respects_priority_and_schedule
        // with Patrol swapped in. Bartender uses Guard (14) here — 13 is
        // now Patrol itself, so it can't stand in as the generic placeholder.
        let bartender = pack(PROCEDURE_GUARD, sched(Some(8), 12)); // Guard/AtBar 08–20
        let evening = pack(PROCEDURE_PATROL, sched(Some(20), 2)); // patrol 20–22
        assert!(!active_package_is_patrol(
            [&bartender, &evening],
            10.0,
            |_| true
        ));
        assert!(active_package_is_patrol(
            [&bartender, &evening],
            21.0,
            |_| true
        ));
        let sleep = pack(4, sched(Some(22), 10));
        let anytime_patrol = pack(PROCEDURE_PATROL, None);
        assert!(active_package_is_patrol(
            [&sleep, &anytime_patrol],
            10.0,
            |_| true
        ));
        assert!(!active_package_is_patrol(
            std::iter::empty::<&PackRecord>(),
            10.0,
            |_| true
        ));
    }

    #[test]
    fn active_package_is_patrol_selector_gates_on_conditions() {
        let mut gated = pack(PROCEDURE_PATROL, None);
        gated.editor_id = "GatedPatrol".into();
        gated.conditions = vec![Condition {
            function_index: 72,
            ..Default::default()
        }];
        let fallback = pack(PROCEDURE_PATROL, None);
        let cond_met = |pk: &PackRecord| pk.conditions.is_empty();
        assert!(active_package_is_patrol(
            [&gated, &fallback],
            10.0,
            cond_met
        ));
        assert!(!active_package_is_patrol([&gated], 10.0, cond_met));
        assert!(active_package_is_patrol([&gated], 10.0, |_| true));
    }

    #[test]
    fn active_package_is_sandbox_wander_travel_follow_escort_guard_and_patrol_are_mutually_exclusive(
    ) {
        // A single winning PackRecord can only satisfy one procedure check.
        let guard_only = pack(PROCEDURE_GUARD, None);
        assert!(!active_package_is_sandbox([&guard_only], 10.0, |_| true));
        assert!(!active_package_is_wander([&guard_only], 10.0, |_| true));
        assert!(!active_package_is_travel([&guard_only], 10.0, |_| true));
        assert!(!active_package_is_follow([&guard_only], 10.0, |_| true));
        assert!(!active_package_is_escort([&guard_only], 10.0, |_| true));
        assert!(active_package_is_guard([&guard_only], 10.0, |_| true));
        assert!(!active_package_is_patrol([&guard_only], 10.0, |_| true));

        let patrol_only = pack(PROCEDURE_PATROL, None);
        assert!(!active_package_is_sandbox([&patrol_only], 10.0, |_| true));
        assert!(!active_package_is_wander([&patrol_only], 10.0, |_| true));
        assert!(!active_package_is_travel([&patrol_only], 10.0, |_| true));
        assert!(!active_package_is_follow([&patrol_only], 10.0, |_| true));
        assert!(!active_package_is_escort([&patrol_only], 10.0, |_| true));
        assert!(!active_package_is_guard([&patrol_only], 10.0, |_| true));
        assert!(active_package_is_patrol([&patrol_only], 10.0, |_| true));
    }

    /// #2031 / PERF-D7-01 — the NPC spawn path (`byroredux::npc_spawn`) collapsed the
    /// per-procedure `active_package_is_*`/`active_*_location`/
    /// `active_*_target` calls into a single `active_package(...)` resolve,
    /// then reads `procedure_type`/`location`/`target` directly off the one
    /// resolved package. #3042 deleted those getters outright, so there is
    /// no longer a second implementation to compare against; what these two
    /// tests pin is the property the spawn tail depends on — one resolve
    /// carries the full payload. Travel is the PLDT-only shape (mirrors
    /// Sandbox/Wander/Guard/Patrol); Follow is the PTDT-only shape (mirrors
    /// Escort's target-plus-location).
    #[test]
    fn active_package_single_resolve_exposes_travel_location_payload() {
        let mut p = pack(PROCEDURE_TRAVEL, None);
        let authored = PackLocation {
            location_type: 0,
            target: PackLocationTarget::NearReference(0xDEAD_BEEF),
            radius: 512,
        };
        p.location = Some(authored);
        let resolved = active_package([&p], 10.0, |_| true);
        assert_eq!(
            resolved.and_then(|pk| pk.location),
            Some(authored),
            "single active_package resolve must carry the authored PLDT payload"
        );
        assert!(resolved.is_some_and(PackRecord::is_travel));
    }

    #[test]
    fn active_package_single_resolve_exposes_follow_target_payload() {
        let mut p = pack(PROCEDURE_FOLLOW, None);
        let authored = PackTarget {
            target_type: 0,
            target: PackTargetKind::SpecificReference(0xCAFE_F00D),
            count_or_distance: 128,
        };
        p.target = Some(authored);
        let resolved = active_package([&p], 10.0, |_| true);
        assert_eq!(
            resolved.and_then(|pk| pk.target),
            Some(authored),
            "single active_package resolve must carry the authored PTDT payload"
        );
        assert!(resolved.is_some_and(PackRecord::is_follow));
    }

    #[test]
    fn parse_pack_captures_ctda_conditions() {
        // PKDT (sandbox) + one CTDA → the condition lands on the record so
        // the caller can evaluate it. 28-byte FO3/FNV CTDA: type byte at 0,
        // function_index (u32) at offset 8.
        let mut pkdt = Vec::new();
        pkdt.extend_from_slice(&0u32.to_le_bytes()); // flags
        pkdt.push(PROCEDURE_SANDBOX as u8); // procedure byte
        pkdt.extend_from_slice(&[0u8; 3]); // pad to 8
        let mut ctda = vec![0u8; 28];
        ctda[8..12].copy_from_slice(&72u32.to_le_bytes()); // function_index
        let p = parse_pack(
            0x1,
            &[sub(b"PKDT", &pkdt), sub(b"CTDA", &ctda)],
            &None,
            GameKind::default(),
        );
        assert!(p.is_sandbox());
        assert_eq!(p.conditions.len(), 1);
        assert_eq!(p.conditions[0].function_index, 72);
    }

    /// #5367 Phase F — the Dialogue procedure's `PKDD` topic decode: the
    /// FormID at offset 4, zero meaning "the generic greeting", remapped
    /// like every other cross-record reference.
    #[test]
    fn pkdd_decodes_the_dialogue_topic() {
        let mut pkdd = vec![0u8; 24];
        pkdd[4..8].copy_from_slice(&0x0003_06CFu32.to_le_bytes());
        let subs = vec![
            sub(b"EDID", b"CitGunnyGreetPlayer\0"),
            sub(b"PKDT", {
                let mut d = vec![0u8; 8];
                d[4] = 15; // Dialogue procedure
                d
            }),
            sub(b"PKDD", pkdd),
        ];
        let pack = parse_pack(0x0006_13BB, &subs, &None, GameKind::Fallout3NV);
        assert_eq!(pack.procedure_type, 15);
        assert_eq!(pack.dialogue_topic, Some(0x0003_06CF));

        // Zero topic: force-greet with the generic greeting.
        let mut zero = vec![0u8; 24];
        zero[4..8].copy_from_slice(&0u32.to_le_bytes());
        let subs = vec![sub(b"PKDD", zero)];
        let pack = parse_pack(1, &subs, &None, GameKind::Fallout3NV);
        assert_eq!(pack.dialogue_topic, None);
    }

    /// #5492 — `PKDD` Dialogue Type is the u32 at offset 16, not byte 0
    /// (the low byte of the FOV float, 0x00 for every round FOV). A 24-byte
    /// payload with FOV 100.0 and type 1 must read as Say To; 12/16-byte
    /// payloads (`SetOptionalFrom(3)`) read as Conversation.
    #[test]
    fn pkdd_dialogue_type_is_the_u32_at_offset_16() {
        let build = |len: usize, fov: f32, ty: u32| {
            let mut d = vec![0u8; len];
            d[0..4].copy_from_slice(&fov.to_le_bytes());
            d[4..8].copy_from_slice(&0x0003_06CFu32.to_le_bytes());
            if len >= 20 {
                d[16..20].copy_from_slice(&ty.to_le_bytes());
            }
            parse_pack(1, &[sub(b"PKDD", d)], &None, GameKind::Fallout3NV)
        };
        assert_eq!(build(24, 100.0, 1).dialogue_type, 1, "Say To");
        assert_eq!(build(24, 100.0, 0).dialogue_type, 0, "Conversation");
        // A FOV whose low byte is non-zero must not leak into the type.
        assert_eq!(build(24, f32::from_bits(0x42C8_0001), 0).dialogue_type, 0);
        // The topic decode is unchanged.
        assert_eq!(build(24, 100.0, 1).dialogue_topic, Some(0x0003_06CF));
        // Optional-from-3: short payloads carry no type.
        assert_eq!(build(12, 100.0, 1).dialogue_type, 0);
        assert_eq!(build(16, 100.0, 1).dialogue_type, 0);
    }

    /// #5504 — Oblivion's legacy 4-byte `PKDT` (u16 flags, u8 procedure,
    /// junk byte) decodes instead of leaving the package reading as Find,
    /// and its 12-byte `PTDT` (type, target, count — no trailing f32)
    /// yields a target.
    #[test]
    fn oblivion_legacy_pkdt_and_twelve_byte_ptdt_decode() {
        let mut pkdt = Vec::new();
        pkdt.extend_from_slice(&0x0121u16.to_le_bytes()); // flags
        pkdt.push(1); // procedure 1 = Follow
        pkdt.push(0xCD); // junk byte
        let mut ptdt = Vec::new();
        ptdt.extend_from_slice(&0u32.to_le_bytes()); // Specific Reference
        ptdt.extend_from_slice(&0x0000_0014u32.to_le_bytes()); // the player
        ptdt.extend_from_slice(&50i32.to_le_bytes());
        let subs = vec![sub(b"PKDT", &pkdt), sub(b"PTDT", &ptdt)];
        let pack = parse_pack(0xA2, &subs, &None, GameKind::Oblivion);
        assert_eq!(pack.procedure_type, 1);
        assert_eq!(pack.package_flags, 0x0121);
        let target = pack.target.expect("the 12-byte PTDT yields a target");
        assert_eq!(target.target, PackTargetKind::SpecificReference(0x14));
        assert_eq!(target.count_or_distance, 50);
        // The 8-byte form is untouched.
        let mut pkdt8 = 0x0000_0421u32.to_le_bytes().to_vec();
        pkdt8.extend_from_slice(&6u32.to_le_bytes());
        let pack = parse_pack(0xA3, &[sub(b"PKDT", &pkdt8)], &None, GameKind::Oblivion);
        assert_eq!((pack.package_flags, pack.procedure_type), (0x421, 6));
    }
}
