//! Item record parsers — WEAP, ARMO, AMMO, ALCH, MISC, INGR, BOOK, SCRL, LIGH, APPA, NOTE, KEYM.
//!
//! Every item record shares the same set of "this is a thing in the world"
//! fields (`editor_id`, `full_name`, `model_path`, `value`, `weight`) plus a
//! type-specific data block. We collapse them all into a single `ItemRecord`
//! whose `kind: ItemKind` enum carries the type-specific stats.
//!
//! Field selection is intentionally minimal — just what gameplay systems need.
//! Adding more fields later is straightforward; the parsers walk sub-records
//! by 4-char code and ignore anything they don't recognize.

use super::common::{read_lstring_field, remap_efid, remap_fid, CommonItemFields};
use crate::esm::reader::{FormIdRemap, GameKind, SubRecord};
use crate::esm::sub_reader::SubReader;

// FO3 / FNV `WEAP` `DNAM` byte offsets (xEdit `wbDefinitionsFNV.pas` WEAP), read forward through one
// `SubReader`, a short record leaving the defaults. `WeaponAttack`'s fields say what most of them hold.
const WEAP_DNAM_ANIM_MULT: usize = 4;
const WEAP_DNAM_FLAGS1: usize = 12;
const WEAP_DNAM_MIN_SPREAD: usize = 16;
const WEAP_DNAM_PROJECTILE: usize = 36;
const WEAP_DNAM_VATS_TO_HIT: usize = 40;
const WEAP_DNAM_ATTACK_ANIM: usize = 41;
const WEAP_DNAM_FLAGS2: usize = 56;
const WEAP_DNAM_ATTACK_MULT: usize = 60;
const WEAP_DNAM_AP_COST: usize = 68;
const WEAP_DNAM_SHOTS_PER_SEC: usize = 88;
/// Offset 92 — Reload Time (seconds; xEdit `wbDefinitionsFNV.pas` WEAP DNAM). Read for the reload duration.
const WEAP_DNAM_RELOAD_TIME: usize = 92;
const WEAP_DNAM_SKILL: usize = 104;
/// Offset 168 — Strength Requirement (u32; xEdit `wbDefinitionsFNV.pas` WEAP DNAM). FO3's shorter DNAM
/// carries no mod/requirement tail, so the payload lookup yields `None` there.
const WEAP_DNAM_STRENGTH_REQ: usize = 168;
/// Skyrim's `DNAM` "Skill", an `i32` actor-value code, -1 for none (xEdit `wbDefinitionsTES5.pas`
/// `wbInteger('Skill', itS32, wbSkillEnum)`; UESP *Skyrim Mod:Mod File Format/WEAP* `4C:Skill`).
const SKYRIM_WEAP_DNAM_SKILL: usize = 76;

/// How a FO3 / FNV weapon attacks, from `WEAP` `DNAM` (xEdit `wbDefinitionsFNV.pas` / `wbDefinitionsFO3.pas`):
/// the attack animation group and the inputs that time one attack.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct WeaponAttack {
    /// "Attack Animation" (offset 41, `u8`): 26 AttackLeft, 32 AttackRight, 38 Attack3 … , 255 DEFAULT.
    pub animation: u8,
    /// Flags 1 bit `0x02` "Is Automatic".
    pub automatic: bool,
    /// Flags 2 bit `0x800` "Long Burst".
    pub long_burst: bool,
    /// "Animation Multiplier" (offset 4): the GECK's firing and holstering animation speed.
    pub animation_mult: f32,
    /// "Animation Attack Multiplier" (offset 60): the speed of the attack animation alone.
    pub attack_mult: f32,
    /// "Attack Shots/Sec" (offset 88): how many shots the weapon can fire per second.
    pub shots_per_sec: f32,
}

impl WeaponAttack {
    /// "DEFAULT" in xEdit's Attack Animation enum: the record names no group.
    pub const DEFAULT_ANIMATION: u8 = 255;
}

mod consumable;
pub use consumable::ConsumableEffect;

/// FNV `WEAP.VATS` — the melee VATS **special attack** (xEdit
/// `wbDefinitionsFNV.pas:8881-8889`: *Effect (SPEL), Skill, Dam. Mult, AP, Silent, Mod
/// Required*), which FO3 and FO4 do not author.
///
/// #3324 — `ap_cost` used to be pinned to `0.0` for every FO3/FNV weapon
/// because the parser searched `DNAM` for it. #6350 then called this
/// sub-record's offset 12 the "Override-tab" cost and `DNAM@68` the standard
/// one; #6450 re-measured and inverted the labels. All 45 FNV weapons with a
/// non-zero value here are melee weapons (Super Sledge, Ripper, Lead Pipe,
/// knives, machetes) with skill requirement 50, damage multipliers 0.5-2.0 and
/// a `…KnockdownSpell` effect — the special-move block — so offset 12 is the
/// special attack's own AP. The weapon's regular attack cost is `DNAM@68`
/// (xEdit: "Override - Action Points", present on exactly the records with
/// Flags 2 `0x8` set; 0 otherwise, which falls back to the engine default).
///
/// Layout established from the archive, not from a remembered spec — see
/// `crates/plugin/examples/probe_weap_vats.rs`, which decodes every payload
/// and reports each slot's distribution:
///
/// | offset | type | evidence for the name |
/// |---|---|---|
/// | 0 | `u32` | 13 non-null payloads, **all 13 resolve to `SPEL`** against a whole-file FormID→type map; 232 are null |
/// | 4 | `f32` | exactly two values corpus-wide — `0.0` (x202) and `50.0` (x43): a threshold, not a continuous stat |
/// | 8 | `f32` | clusters at `0.5 / 0.7 / 1.0 / 1.25 / 2.0` — a multiplier around unity |
/// | 12 | `f32` | wholly integral, `14.0..=48.0` on 45 weapons — the Override-tab AP domain (#6350), not the standard cost |
/// | 16 | `u8` | `{0: 3, 1: 239}` |
///
/// Three of the 245 payloads are 16 bytes rather than 20 and carry no
/// silence byte; those parse with `silence_level` left at `0`.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct WeaponVats {
    /// `SPEL` FormID applied on a VATS hit, or `0` for none (232 of 245
    /// vanilla FNV weapons author no effect).
    pub effect_form: u32,
    /// Skill percentage required for the VATS attack. Vanilla authors only
    /// `0.0` or `50.0`.
    pub required_skill: f32,
    /// Damage multiplier applied to the VATS attack.
    pub damage_mult: f32,
    /// Action points of the special attack (offset 12; 45 FNV weapons, all
    /// melee, 14.0..=48.0). Not the weapon's regular VATS cost — that is
    /// `ItemKind::Weapon::ap_cost` — so a regular attack is never charged this
    /// (#6450). `0.0` where the weapon has no special attack, and all of FO3.
    pub special_attack_ap: f32,
    /// Silence level. Vanilla FNV authors only `0` and `1`; the wider enum
    /// domain is deliberately not asserted, since the corpus does not
    /// evidence it. Feeds stealth detection alongside VATS.
    pub silence_level: u8,
}

/// What kind of item this is, with kind-specific stats.
#[derive(Debug, Clone, PartialEq)]
pub enum ItemKind {
    /// APPA alchemy equipment. TES4 uses a type byte and floating quality;
    /// TES5 uses a separate integer tier. Missing fields remain absent.
    Apparatus {
        apparatus_type: Option<u8>,
        quality: Option<f32>,
        quality_tier: Option<i32>,
    },
    /// Carryable LIGH. Rendering properties remain in `cells.statics`.
    Light { duration_seconds: i32 },
    /// Skyrim SCRL: a carried scroll, not a learned SPEL or readable BOOK.
    /// Effect identities are retained; casting is not implemented here.
    Scroll { magic_effects: Vec<u32> },
    /// MISC: weight + value already on the parent record. No extra fields.
    Misc,
    /// Fallout 4 / 76 MISC carrying component rows (`CVPA`). These are shown
    /// under Junk rather than the generic Misc inventory category.
    Junk,
    /// FNV IMOD or Fallout 4 / 76 loose object-mod item. On FO4/76 the
    /// inventory object is a MISC record referenced by an OMOD's `LNAM`;
    /// the OMOD definition itself is not the carried stack.
    Mod {
        /// Whether the underlying MISC record's own `CVPA` classified it
        /// `Junk` before `EsmIndex::classify_fallout_inventory_kinds`
        /// promoted it to `Mod`. Preserved so a later plugin's override
        /// clearing the `OMOD.LNAM` reference (demoting it back out of
        /// `Mod`) restores the record's authored classification instead of
        /// collapsing it to plain `Misc` (#2991).
        was_junk: bool,
    },
    /// BOOK: notes, skill book teach data.
    Book {
        /// The readable Skyrim `BOOK.DESC` text, including its markup.
        text: String,
        /// Skill actor-value AVIF FormID when this is a skill book; 0 for plain books. FO3 / FNV author the
        /// skill as an index in `DATA` byte 1 (0..=13 → the `0x4B0` AVIF block), mapped here; Skyrim authors the
        /// AVIF directly in `DATA`.
        teaches_skill: u32,
        /// Base skill points a skill book grants before the `Adjust Book Skill Points` hook (1 on FO3 / FNV
        /// skill books, 0 otherwise; Skyrim's BOOK has no bonus byte).
        skill_bonus: u8,
        /// Flags (0x01 = scroll, 0x02 = can't be taken).
        flags: u8,
    },
    /// NOTE: holotape / written note. Type tells you sound vs text vs voice.
    Note {
        /// 0 = sound, 1 = text, 2 = image, 3 = voice.
        note_type: u8,
        /// Form ID of attached SOUN/TXT.
        topic_form: u32,
    },
    /// INGR: edible ingredient (rare in FNV; common in older TES games).
    Ingredient { magic_effects: Vec<u32> },
    /// ALCH: consumable / aid (Stimpaks, food, drugs). FNV uses this for nearly
    /// all consumables.
    Aid {
        magic_effects: Vec<u32>,
        addiction_chance: f32,
        /// FO3 / FNV `ENIT` *Withdrawal Effect* (xEdit; the GECK's *Addiction*): the `SPEL` the
        /// actor carries while addicted. `None` when absent or on games without the field.
        withdrawal_effect: Option<u32>,
        /// Complete unconditional, immediate effects (Skyrim / FO3 / FNV).
        /// None means consumption is unsupported, not an empty potion.
        immediate_effects: Option<Vec<super::misc::MagicEffectItem>>,
        /// Authored effect-local conditions, durations, and delivery, including
        /// chains not yet executable. None means malformed/unsupported layout.
        authored_effects: Option<Vec<ConsumableEffect>>,
        /// Header permits simple consumption: no attached script or Skyrim poison;
        /// FO3 / FNV addiction fields are supported (#8145). Effect capability must
        /// still be checked.
        simple_consumption_header: bool,
        /// FO3/FNV ENIT Medicine flag: positive effects scale with Medicine.
        medicine: bool,
        /// FO3/FNV ENIT Food Item flag (0x2): the object type a Find package
        /// calls Food (18) as against Alchemy (17). `false` on other games.
        food: bool,
    },
    /// KEYM: key — same as MISC but the engine treats it specially.
    Key,
    /// AMMO: ammunition (rounds, cells, etc.).
    Ammo {
        damage: f32,
        /// Damage modifier vs DT.
        dt_mult: f32,
        /// Spread modifier (rad).
        spread: f32,
        /// Form ID of the projectile emitted by this ammunition.
        projectile_form: u32,
        /// Form ID of casing item left after firing (FO3 / FNV `DAT2` consumed ammo).
        casing_form: u32,
        /// The FO3 / FNV `DAT2` consumed-percentage chance (0..=100) that firing creates the casing item;
        /// `0.0` where the record authors none or the source format has no field. Composed through entry point 57.
        casing_chance: f32,
        /// Charge / condition carried by the ammunition record (FO4 fusion
        /// cores); zero when the source format has no such field.
        health: u32,
        /// Clip rounds (FNV: usually 0 — meaningful per WEAP).
        clip_rounds: u8,
        /// The ammunition's own `DATA` speed multiplier (Oblivion's arrow speed: every one of the 128
        /// vanilla arrows authors 1.0, xEdit / UESP *Oblivion Mod:Mod File Format/AMMO*; FO3 / FNV author
        /// the same field). `0.0` where the source format has none (Skyrim's speed is its `PROJ`'s).
        speed: f32,
        /// Oblivion's `DATA` flags (UESP *AMMO*: bit 0 *Ignores Normal Weapon Resistance*); `0` on every other
        /// game, whose layouts are not read here (player-archery BOW-AMM-004).
        flags: u32,
    },
    /// ARMO: armor or clothing.
    Armor {
        /// Body parts covered (bitfield). Source varies by game: Oblivion
        /// uses the BMDT u16 Biped Flags (its General Flags byte is not part
        /// of the mask, #5696); FO3/FNV use BMDT low-u32 as biped slots;
        /// Skyrim uses BOD2 u32 biped slots directly; Starfield's `BO64` is
        /// 64 bits, its clothing layer in bits 0-31 and its spacesuit layer in
        /// bits 32-63 (#6778).
        biped_flags: u64,
        /// Damage Threshold (FO3/FNV) — flat damage absorbed. 0 on Skyrim
        /// and later (game uses `armor_rating` instead).
        dt: f32,
        /// Damage Resistance (FO3/FNV) — percentage absorbed. 0 on Skyrim+.
        dr: u32,
        /// Health / condition durability (FO3/FNV/FO4; Skyrim dropped it).
        health: u32,
        /// Armor rating × 100. Sourced from DATA on Oblivion, FNAM on FO4,
        /// and DNAM on Skyrim+. 0 on FO3/FNV, which use `dt`/`dr` instead.
        armor_rating_x100: u32,
        /// `ETYP`, the equip slot (an `EQUP` FormID) on Skyrim and later: Skyrim's shields name its
        /// `Shield` slot, whose one parent is `LeftHand` (Hand Equipment PRD, HND-SLOT-004); `0` on
        /// every other armor and game.
        equip_type: u32,
        /// Skyrim+: armor type from BOD2 second u32 — xEdit `wbArmorTypeEnum`:
        /// 0 = Light Armor, 1 = Heavy Armor, 2 = Clothing (an earlier comment had
        /// clothing and heavy swapped; the armor-rating code in `byroredux/src/armor.rs`
        /// is the first consumer, and a live run caught it). Oblivion sets `Some(0 | 1)` from its `BMDT`
        /// General Flags Heavy Armor bit (0x80); `None` on FO3 / FNV.
        armor_type: Option<u32>,
        /// Oblivion / FO3 / FNV female biped mesh (`MOD3`). The male mesh
        /// is `common.model_path` (`MODL`); this is the female counterpart
        /// the same record authors beside it. Empty when the record ships
        /// only one mesh for both genders, in which case consumers fall
        /// back to `common.model_path`.
        ///
        /// Always empty on Skyrim+, where the per-gender meshes live on the
        /// ARMA records `armatures` points at
        /// (`ArmaRecord::{male,female}_biped_model`) and `MODL` is a FormID
        /// payload rather than a path.
        ///
        /// Census (independent GRUP walk of the shipped masters, #3414):
        /// `FalloutNV.esm` 389 ARMO / 245 author `MOD3` / 213 of those
        /// differ from `MODL`; `Fallout3.esm` 237 / 147 / 138;
        /// `Oblivion.esm` 996 / 582 / 549. Dropping it put the male mesh on
        /// every female wearer — the wrong silhouette, and in the
        /// `m\` / `f\` cases a mesh whose dismember partitions and UVs
        /// were authored against the male body.
        female_model_path: String,
        /// Skyrim+ Armature RArray — FormID references to ARMA records
        /// that supply the actual worn mesh paths (per-race, per-gender).
        /// Empty on Oblivion / FO3 / FNV (those use `common.model_path`
        /// directly as the worn mesh). Populated from successive `MODL`
        /// sub-records on Skyrim+ ARMO records, where MODL is overloaded
        /// to carry 4-byte FormID payloads instead of path strings.
        armatures: Vec<u32>,
    },
    /// WEAP: weapon.
    Weapon {
        /// Form ID of ammo this weapon uses.
        ammo_form: u32,
        /// Base damage per shot.
        damage: u32,
        /// Magazine capacity.
        clip_size: u16,
        /// Animation type: FO3 / FNV / FO4 `DNAM` (xEdit `wbWeaponAnimTypeEnum`: 0
        /// hand-to-hand, 1 one-hand melee, 2 two-hand melee, 3 pistol …), and Skyrim's
        /// `DNAM` byte 0 (0 hand-to-hand, 1 one-hand sword, 2 dagger, 3 axe, 4 mace,
        /// 5 two-hand sword, 6 two-hand axe, 7 bow, 8 staff, 9 crossbow). 0 on
        /// Oblivion, whose type is [`Self::Weapon::oblivion_type`].
        anim_type: u8,
        /// Health / condition durability (Oblivion, FO3/FNV; zero where the source layout carries none).
        /// Fallout 3 / New Vegas WEAP `DATA` stores it right after value: `value(u32) health(u32)`.
        health: u32,
        /// Action point cost (VATS) of the weapon's regular attack.
        /// FO3/FNV read it from `DNAM` offset 68 — xEdit's "Override -
        /// Action Points", authored where Flags 2 `0x8` is set and 0
        /// (engine default) otherwise (#6450) — and FO4 from `DNAM` offset
        /// 112 (wiki-pinned: 10mm 17, hunting rifle 40, sniper 27, minigun
        /// 30, super sledge 38). The melee special attack's cost is
        /// [`WeaponVats::special_attack_ap`], not here.
        ap_cost: f32,
        /// Base VATS to-hit chance (percent, authored per weapon — "set
        /// based upon the size of the weapon" per the GECK wiki). FO3/FNV
        /// `DNAM` offset 40, a `u8` (#6449; 10mm 15, sniper 16, laser rifle
        /// 45, minigun 45, super sledge 45). Offset 28 is Sight FOV — the
        /// iron-sights angle, 0 on every melee weapon — which an earlier
        /// reading took for this. Factored into the VATS hit chance before
        /// distance, skill and screen percentage. `0.0` on games whose DNAM
        /// layout is not decoded yet.
        vats_base_to_hit: f32,
        /// The projectile the weapon fires: FO3/FNV `DNAM` offset 36 (xEdit "Projectile"). `0` where
        /// not decoded (the ammunition's own `PROJ` is the shot on Skyrim and later).
        projectile_form: u32,
        /// `ETYP`, the equipment type: an `EQUP` FormID on Skyrim and later, and on FO3/FNV an enum
        /// (xEdit `wbEquipTypeEnum`, FalloutNV.esm holds 0-7), not a form at all. Nothing here names
        /// a skill; that is [`Self::Weapon`]'s `skill_actor_value`.
        equip_type: u32,
        /// The actor-value code of the skill the weapon uses: FO3/FNV `DNAM`
        /// offset 104, an `i32` (xEdit `Skill`, `wbActorValueEnum`). FalloutNV.esm
        /// holds 34 Energy Weapons, 35 Explosives, 38 Melee Weapons, 41 Guns and
        /// 45 Unarmed among others. Skyrim holds it at offset 76 (6 One Handed,
        /// 7 Two Handed, 8 Archery; -1, for none, reads `None`). `None` on games
        /// whose layout is not decoded, and on a record too short to carry it.
        skill_actor_value: Option<u32>,
        /// Min spread (radians).
        min_spread: f32,
        /// Spread (radians).
        spread: f32,
        /// Critical chance multiplier (`CRDT` "Crit % Mult"; 0 means the weapon never crits, GECK *Weapons*).
        crit_mult: f32,
        /// M65 (SNK-ATK-003) — `CRDT` "Critical Damage" (xEdit `wbDefinitionsFNV`: the leading `u16`), added to a
        /// critical hit's damage. `0.0` where the record authors none.
        crit_damage: f32,
        /// Melee/attack reach in Bethesda units. `0.0` means "not decoded
        /// for this game" (Skyrim/FO3/FNV/76/Starfield DNAM layouts aren't
        /// mapped yet) — combat.rs treats that as "use the unarmed
        /// fallback constant." Populated for Oblivion (DATA) and FO4
        /// (DNAM offset 12, #2992).
        reach: f32,
        /// Attack speed multiplier (1.0 = authored baseline cadence).
        /// Same `0.0`-means-unset convention as `reach`.
        speed: f32,
        /// `DNAM` offset 92 Reload Time (seconds; FNV). `0.0` when unattested (FO3 / modded short
        /// records), where the reload timing falls back to its documented engine default.
        reload_time: f32,
        /// `DNAM` offset 168 Strength Requirement (`u32`; FNV). `0` means no requirement (and on games
        /// whose DNAM layout stops before the requirement tail).
        strength_req: u32,
        /// Oblivion `DATA` weapon type (0 Blade1H, 1 Blade2H, 2 Blunt1H, 3 Blunt2H, 4 Staff, 5 Bow —
        /// the CS `GetWeaponAnimType` page's grouping is derived from it). `0` on every other game, whose
        /// weapons carry [`anim_type`](Self::Weapon::anim_type) instead.
        oblivion_type: u8,
        /// Reload animation (0..n).
        reload_anim: u8,
        /// FNV `VATS` payload — VATS effect spell, required skill, damage
        /// multiplier and silence level. `None` for every other game: FO3
        /// authors no `VATS` sub-record at all (censused: 160 `WEAP` in
        /// `Fallout3.esm`, zero `VATS`), and FO4 folds AP cost back into
        /// `DNAM`. See [`WeaponVats`].
        vats: Option<WeaponVats>,
        /// FO3 / FNV attack animation, fire mode and timing from `DNAM`. `None` on games whose layout is not
        /// decoded. See [`WeaponAttack`].
        attack: Option<WeaponAttack>,
        /// M65 (SNK-DET-016) — FO3/FNV `VNAM` "Sound Level" (xEdit `wbSoundLevelEnum`:
        /// 0 Loud, 1 Normal, 2 Silent): how loud an attack with the weapon is to
        /// detectors. `None` on other games and where the record authors none.
        sound_level: Option<WeaponSoundLevel>,
        /// Oblivion: the weapon ignores an opponent's *Resist Normal Weapons* — the `DATA` flag bit 0 ("Ignores Normal
        /// Weapon Resistance", UESP *Oblivion Mod:Mod File Format/WEAP*; silver and daedric weapons set it) or an
        /// enchantment (`ENAM`), which UESP *Oblivion:The Complete Damage Formula* lists with them ("if using
        /// Silver/Daedric/Enchanted weapons it is always 1"). `false` on every other game, whose resistance rules are not
        /// read here.
        ignores_normal_resistance: bool,
    },
}

/// A weapon's `VNAM` sound level (FO3 / FNV; xEdit `wbSoundLevelEnum`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WeaponSoundLevel {
    Loud,
    Normal,
    Silent,
}

impl WeaponSoundLevel {
    /// Decode the `u32` enum; an unknown value is `None`.
    pub fn from_u32(value: u32) -> Option<Self> {
        match value {
            0 => Some(Self::Loud),
            1 => Some(Self::Normal),
            2 => Some(Self::Silent),
            _ => None,
        }
    }
}

impl ItemKind {
    /// The kind the item's own record authored: a loose object mod (`Mod`) is a `MISC` the load-order fold promoted
    /// from `Junk` or `Misc` because an `OMOD` names it (`EsmIndex::classify_fallout_inventory_kinds`), so it demotes
    /// to the one it was. Every other kind is its own.
    pub fn authored(&self) -> std::borrow::Cow<'_, Self> {
        match self {
            Self::Mod { was_junk: true } => std::borrow::Cow::Owned(Self::Junk),
            Self::Mod { was_junk: false } => std::borrow::Cow::Owned(Self::Misc),
            kind => std::borrow::Cow::Borrowed(kind),
        }
    }

    /// Whether two kinds are the same as their records authored them (see [`Self::authored`]).
    pub fn same_authored(a: &Self, b: &Self) -> bool {
        a.authored() == b.authored()
    }

    /// A weapon with every optional field at its "not authored" value
    /// (`0` / `None`) and a neutral `1.0` critical multiplier, for fixtures
    /// and placeholders that pin only the fields they care about (#6372).
    /// Nine of the fourteen `Weapon` fields are zero for almost every fixture,
    /// and a new field used to touch every literal.
    pub fn weapon_stub(damage: u32, clip_size: u16) -> Self {
        ItemKind::Weapon {
            ammo_form: 0,
            damage,
            health: 0,
            clip_size,
            anim_type: 0,
            ap_cost: 0.0,
            vats_base_to_hit: 0.0,
            projectile_form: 0,
            equip_type: 0,
            skill_actor_value: None,
            min_spread: 0.0,
            spread: 0.0,
            crit_mult: 1.0,
            crit_damage: 0.0,
            reach: 0.0,
            speed: 0.0,
            reload_time: 0.0,
            strength_req: 0,
            oblivion_type: 0,
            reload_anim: 0,
            vats: None,
            attack: None,
            sound_level: None,
            ignores_normal_resistance: false,
        }
    }

    /// Set a [`Self::weapon_stub`]'s attack-speed multiplier. No-op on any
    /// other kind.
    pub fn with_weapon_speed(mut self, new_speed: f32) -> Self {
        if let ItemKind::Weapon { speed, .. } = &mut self {
            *speed = new_speed;
        }
        self
    }

    /// Set a [`Self::weapon_stub`]'s skill actor-value code. No-op on any other kind.
    pub fn with_weapon_skill(mut self, skill: u32) -> Self {
        if let ItemKind::Weapon { skill_actor_value, .. } = &mut self {
            *skill_actor_value = Some(skill);
        }
        self
    }

    /// Set a [`Self::weapon_stub`]'s reload time. No-op on any other kind.
    pub fn with_weapon_reload_time(mut self, reload_time: f32) -> Self {
        if let ItemKind::Weapon { reload_time: slot, .. } = &mut self {
            *slot = reload_time;
        }
        self
    }

    /// Set a [`Self::weapon_stub`]'s Strength requirement. No-op on any other kind.
    pub fn with_weapon_strength_req(mut self, strength_req: u32) -> Self {
        if let ItemKind::Weapon { strength_req: slot, .. } = &mut self {
            *slot = strength_req;
        }
        self
    }

    /// Set a [`Self::weapon_stub`]'s VATS stats: AP cost and base to-hit percent. No-op on any
    /// other kind.
    pub fn with_weapon_vats_stats(mut self, ap: f32, to_hit: f32) -> Self {
        if let ItemKind::Weapon { ap_cost, vats_base_to_hit, .. } = &mut self {
            *ap_cost = ap;
            *vats_base_to_hit = to_hit;
        }
        self
    }

    /// Type-name string for diagnostics / counting.
    pub fn label(&self) -> &'static str {
        match self {
            // Junk and Mods are Fallout inventory categories layered over
            // carried MISC records; keep diagnostics truthful about the
            // underlying plugin record type.
            ItemKind::Misc | ItemKind::Junk | ItemKind::Mod { .. } => "MISC",
            ItemKind::Book { .. } => "BOOK",
            ItemKind::Scroll { .. } => "SCRL",
            ItemKind::Light { .. } => "LIGH",
            ItemKind::Apparatus { .. } => "APPA",
            ItemKind::Note { .. } => "NOTE",
            ItemKind::Ingredient { .. } => "INGR",
            ItemKind::Aid { .. } => "ALCH",
            ItemKind::Key => "KEYM",
            ItemKind::Ammo { .. } => "AMMO",
            ItemKind::Armor { .. } => "ARMO",
            ItemKind::Weapon { .. } => "WEAP",
        }
    }
}

/// Parsed item record. The `common` block holds fields shared across types;
/// `kind` carries the type-specific stats.
#[derive(Debug, Clone)]
pub struct ItemRecord {
    pub form_id: u32,
    pub common: CommonItemFields,
    pub kind: ItemKind,
}

// ── Per-type parsers ──────────────────────────────────────────────────

pub fn parse_weap(
    form_id: u32,
    subs: &[SubRecord],
    game: GameKind,
    remap: &Option<FormIdRemap>,
) -> ItemRecord {
    let mut common = CommonItemFields::from_subs_with_remap(subs, remap);
    let mut ammo_form = 0u32;
    let mut damage = 0u32;
    let mut health = 0u32;
    let mut clip_size = 0u16;
    let mut anim_type = 0u8;
    let mut oblivion_type = 0u8;
    let mut ap_cost = 0.0f32;
    let mut vats_base_to_hit = 0.0f32;
    let mut projectile_form = 0u32;
    let mut equip_type = 0u32;
    let mut skill_actor_value = None;
    let mut min_spread = 0.0f32;
    let mut spread = 0.0f32;
    let mut crit_mult = 1.0f32;
    let mut crit_damage = 0.0f32;
    let mut reload_anim = 0u8;
    let mut vats: Option<WeaponVats> = None;
    let mut attack: Option<WeaponAttack> = None;
    let mut reach = 0.0f32;
    let mut speed = 0.0f32;
    let mut reload_time = 0.0f32;
    let mut strength_req = 0u32;
    let mut sound_level = None;
    let mut ignores_normal_resistance = false;

    for sub in subs {
        match &sub.sub_type {
            // Oblivion `ENAM`: the weapon's enchantment, which (like the DATA flag) ignores normal weapon resistance.
            b"ENAM" if matches!(game, GameKind::Oblivion) && sub.data.len() >= 4 => ignores_normal_resistance = true,
            b"DATA" => {
                let mut r = SubReader::new(&sub.data);
                match game {
                    // Oblivion WEAP DATA (30 bytes — measured 100% across 1319
                    // records in Oblivion.esm, see #685):
                    //   type(u32) speed(f32) reach(f32) flags(u32)
                    //   value(u32) health(u32) weight(f32) damage(u16)
                    // Oblivion stores all weapon stats in DATA; there is no
                    // DNAM, no AMMO ref (arrows are separate AMMO records),
                    // no clip (no magazine system). `type` (0..5 →
                    // Blade1H/Blade2H/Blunt1H/Blunt2H/Staff/Bow) doesn't
                    // share semantics with FO3/FNV's anim_type — leave
                    // anim_type at its 0 default rather than mix enums.
                    // #3724 (ESM-2026-08-30-D2-03) — every branch below is
                    // now gated on its own measured on-disk width before
                    // reading a single field. Without this, a truncated
                    // record can make a wide field's `_or_default` fail
                    // (which leaves the cursor exactly where it was — see
                    // `SubReader`'s lenient-read docs) immediately before a
                    // *narrower* field, letting that narrower field
                    // successfully consume bytes that belonged to the wide
                    // field's range instead of also zero-defaulting. Gating
                    // on the full measured width means a short record
                    // leaves every field at its declared default instead of
                    // silently misattributing a stray byte. Hardening only
                    // — no vanilla master ships a record shorter than its
                    // measured width (Dim-2 census).
                    GameKind::Oblivion if sub.data.len() >= 30 => {
                        oblivion_type = r.u32_or_default().min(u32::from(u8::MAX)) as u8;
                        speed = r.f32_or_default();
                        reach = r.f32_or_default();
                        ignores_normal_resistance |= r.u32_or_default() & 1 != 0;
                        common.value = r.u32_or_default();
                        health = r.u32_or_default();
                        common.weight = r.f32_or_default();
                        damage = r.u16_or_default() as u32;
                    }
                    GameKind::Oblivion => {}
                    // FO3/FNV WEAP DATA (15 bytes — measured): value(u32),
                    // health(u32), weight(f32), damage(u16), clip(u8).
                    GameKind::Fallout3NV if sub.data.len() >= 15 => {
                        common.value = r.u32_or_default();
                        health = r.u32_or_default();
                        common.weight = r.f32_or_default();
                        damage = r.u16_or_default() as u32;
                        clip_size = r.u8_or_default() as u16;
                    }
                    GameKind::Fallout3NV => {}
                    // FO4 WEAP has no DATA; all canonical fields are decoded
                    // from its packed 132-byte DNAM below.
                    GameKind::Fallout4 => {}
                    // Skyrim WEAP DATA (10 bytes): value(u32), weight(f32),
                    // damage(u16). No health, no clip. Skyrim dropped the
                    // condition/durability system and clip lives in DNAM.
                    GameKind::Skyrim | GameKind::Fallout76 | GameKind::Starfield
                        if sub.data.len() >= 10 =>
                    {
                        common.value = r.u32_or_default();
                        common.weight = r.f32_or_default();
                        damage = r.u16_or_default() as u32;
                    }
                    GameKind::Skyrim | GameKind::Fallout76 | GameKind::Starfield => {}
                }
            }
            // DNAM is a large, version-dependent stats blob present on
            // FO3/FNV/FO4 but absent on Oblivion (which inlines all
            // weapon stats in DATA). The FO3/FNV layout starts with
            // anim_type(u8); Skyrim rewrote the whole blob (~100 bytes,
            // different field positions) and isn't decoded yet.
            b"DNAM" if matches!(game, GameKind::Fallout3NV) => {
                let mut r = SubReader::new(&sub.data);
                anim_type = r.u8_or_default();
                // Offset 4 - Animation Multiplier; offset 12 - Flags 1. The other bytes up to 16 are not decoded.
                r.skip_to_or_eof(WEAP_DNAM_ANIM_MULT);
                let animation_mult = r.f32_or_default();
                r.skip_to_or_eof(WEAP_DNAM_FLAGS1);
                let flags1 = r.u8_or_default();
                r.skip_to_or_eof(WEAP_DNAM_MIN_SPREAD);
                // Offset 16 — Min Spread (f32). Pre-#1342 this was
                // read as `ap_cost: u32`, a type mislabel confirmed by
                // parsing the Varmint Rifle's raw DNAM: the bytes at
                // offset 16 are a float (~0.024), not an integer.
                min_spread = r.f32_or_default();
                // Offset 20 — next f32 present in the blob; semantic
                // TBD (may or may not duplicate the NAM6 spread). Not
                // stored; NAM6 remains the authoritative spread source.
                let _offset_20 = r.f32_or_default();
                // Offset 36 — Projectile (FormID, xEdit `wbFormIDCk('Projectile', [PROJ, NULL])`):
                // what the weapon fires. Fallout's ammunition names one only in its optional
                // `DAT2`, and FNV's `Ammo9mm` authors none, so the weapon's is the shot.
                r.skip_to_or_eof(WEAP_DNAM_PROJECTILE);
                projectile_form = remap_fid(r.u32_or_default(), remap);
                // Offset 28 — Sight FOV (f32; xEdit `wbDefinitionsFNV.pas:8749-8755`),
                // the iron-sights view angle: 0 on every melee weapon, 38-70 on
                // ranged ones. #6350 mistook it for the base VATS chance; the real
                // one is the `u8` at offset 40 (#6449). Not stored: nothing reads it.
                //
                // Offset 40 — Base VATS To-Hit Chance (u8, percent; GECK: "set based
                // upon the size of the weapon"): FNV 10mm 15, sniper 16, laser rifle
                // 45, hunting rifle 42, minigun 45, super sledge 45. Read from the
                // payload by index so a short record leaves the 0.0 default (modded
                // records must parse, never fail).
                r.skip_to_or_eof(WEAP_DNAM_VATS_TO_HIT);
                vats_base_to_hit = f32::from(r.u8_or_default());
                // Offset 41 - Attack Animation; a record that stops short names none.
                r.skip_to_or_eof(WEAP_DNAM_ATTACK_ANIM);
                let animation = r.u8().unwrap_or(WeaponAttack::DEFAULT_ANIMATION);
                r.skip_to_or_eof(WEAP_DNAM_FLAGS2);
                let flags2 = r.u32_or_default();
                r.skip_to_or_eof(WEAP_DNAM_ATTACK_MULT);
                let attack_mult = r.f32_or_default();
                // Offset 104 — Skill (i32, xEdit `wbActorValueEnum`). Every vanilla
                // record is long enough (FNV 136-204 bytes, FO3 120-136); a short
                // one leaves `None`.
                // The AP cost at 68 sits between the two, so the reads below run in offset order
                // (the reader is forward-only).
                // Offset 68 — Action Points (f32), the regular VATS cost: xEdit's
                // "Override - Action Points", authored on exactly the records with
                // Flags 2 `0x8` set and 0 (the engine default) on the rest (FNV 203
                // set / 58 unset; FO3 117 / 43). Wiki-pinned: FNV 10mm 17, laser
                // rifle 18, hunting rifle 40, sniper 27, minigun 30, super sledge
                // 38, ripper 65; FO3's column matches (10mm 17, super sledge 38).
                // The `VATS` sub-record's AP is the melee special attack (#6450).
                r.skip_to_or_eof(WEAP_DNAM_AP_COST);
                ap_cost = r.f32_or_default();
                r.skip_to_or_eof(WEAP_DNAM_SHOTS_PER_SEC);
                let shots_per_sec = r.f32_or_default();
                // Offset 92 — Reload Time (seconds), read before the forward reader crosses to Skill.
                r.skip_to_or_eof(WEAP_DNAM_RELOAD_TIME);
                reload_time = r.f32_or_default();
                attack = Some(WeaponAttack {
                    animation,
                    automatic: flags1 & 0x02 != 0,
                    long_burst: flags2 & 0x800 != 0,
                    animation_mult,
                    attack_mult,
                    shots_per_sec,
                });
                r.skip_to_or_eof(WEAP_DNAM_SKILL);
                skill_actor_value = r.i32().ok().and_then(|skill| u32::try_from(skill).ok());
                // Offset 168 — Strength Requirement, in the FNV requirement tail; absent (0) on FO3's
                // shorter DNAM or a short modded record.
                strength_req = byroredux_core::bytes::le_u32_at(&sub.data, WEAP_DNAM_STRENGTH_REQ).unwrap_or(0);
            }
            // FNV `VATS` — the per-weapon VATS inputs, in their own
            // sub-record rather than folded into `DNAM` (#3324). Present on
            // 245 of `FalloutNV.esm`'s 261 `WEAP` records; `Fallout3.esm`
            // authors none at all, so the `Fallout3NV` gate is FNV-only in
            // practice. See [`WeaponVats`] for how each slot was
            // established from the archive.
            //
            // 20 bytes normally; 3 vanilla records ship 16 and stop before
            // the silence byte, so every read is length-guarded rather than
            // assuming the full payload.
            b"VATS" if matches!(game, GameKind::Fallout3NV) && sub.data.len() >= 16 => {
                let mut r = SubReader::new(&sub.data);
                // Same null-preserving remap `parse_omod_loose_item` uses:
                // 0 is "no effect", not plugin-local slot 0.
                let raw_effect = r.u32_or_default();
                let effect_form = if raw_effect == 0 {
                    0
                } else {
                    remap.as_ref().map_or(raw_effect, |m| m.remap(raw_effect))
                };
                let required_skill = r.f32_or_default();
                let damage_mult = r.f32_or_default();
                // Offset 12 — the special attack's AP (#6450: all 45 non-zero
                // values are melee weapons' special moves; #3324 read it as the
                // standard cost, #6350 as an "Override-tab" one). The regular
                // cost is DNAM@68 — see the DNAM arm and
                // [`WeaponVats::special_attack_ap`].
                let special_attack_ap = r.f32_or_default();
                let silence_level = sub.data.get(16).copied().unwrap_or(0);
                vats = Some(WeaponVats {
                    effect_form,
                    required_skill,
                    damage_mult,
                    special_attack_ap,
                    silence_level,
                });
            }
            // M65 (SNK-ATK-004) — Skyrim WEAP DNAM (xEdit `wbDefinitionsTES5`): byte 0 is the
            // Animation Type, the index `SkyrimSE.exe` keys the sneak-attack multiplier on
            // (`0x14028c410`). Player-archery BOW-DRW-003 adds the Speed at offset 4 (xEdit `Animation
            // Type`, `unused[3]`, `Speed`, `Reach`; UESP *Skyrim Mod:Mod File Format/WEAP* `04:Speed`), which
            // a bow's draw time divides by. PERK-SUB-003 adds the skill, which `IsWeaponSkillType` reads. The
            // rest of the struct (reach, …) is not decoded here.
            b"DNAM" if matches!(game, GameKind::Skyrim) => {
                anim_type = sub.data.first().copied().unwrap_or(0);
                speed = byroredux_core::bytes::le_f32_at(&sub.data, 4).unwrap_or(0.0);
                skill_actor_value = byroredux_core::bytes::le_u32_at(&sub.data, SKYRIM_WEAP_DNAM_SKILL)
                    .and_then(|skill| u32::try_from(skill as i32).ok());
            }
            // FO4 WEAP DNAM is a packed, unaligned 132-byte structure. Keep
            // the game-specific byte layout here at the parser boundary and
            // expose only canonical item fields to gameplay code.
            b"DNAM" if matches!(game, GameKind::Fallout4) => {
                let mut r = SubReader::new(&sub.data);
                // #3714 SIBLING — embedded AMMO FormID; `index.items` is
                // global-keyed, so a raw id misses on any non-identity remap.
                ammo_form = remap_fid(r.u32_or_default(), remap); // 0: AMMO FormID
                speed = r.f32_or_default(); // 4
                let _reload_speed = r.f32_or_default(); // 8
                reach = r.f32_or_default(); // 12
                let _min_range = r.f32_or_default(); // 16
                let _max_range = r.f32_or_default(); // 20
                let _attack_delay = r.f32_or_default(); // 24
                let _unused = r.f32_or_default(); // 28
                let _out_of_range_mult = r.f32_or_default(); // 32
                let _on_hit = r.u32_or_default(); // 36

                // 40: Skill and 44: Resist are zero on every vanilla record;
                // consume their published slots without claiming semantics.
                let _skill_form = r.u32_or_default();
                let _resist_form = r.u32_or_default(); // 44
                let _flags = r.u32_or_default(); // 48
                clip_size = r.u16_or_default(); // 52
                anim_type = r.u8_or_default(); // 54
                let _secondary_damage = r.f32_or_default(); // 55
                common.weight = r.f32_or_default(); // 59
                common.value = r.u32_or_default(); // 63
                damage = r.u16_or_default() as u32; // 67

                // Sound level plus eight SNDR FormIDs occupy bytes 69..105.
                r.skip_or_eof(36);
                let _accuracy_bonus = r.u8_or_default(); // 105
                let _attack_seconds = r.f32_or_default(); // 106
                r.skip_or_eof(2); // 110: unknown
                ap_cost = r.f32_or_default(); // 112
            }
            b"ANAM" => {
                reload_anim = SubReader::new(&sub.data).u8_or_default();
            }
            // Ammunition reference (FO3/FNV). Skyrim uses ETYP for ammo
            // *type* and per-arrow NAM7; not yet decoded.
            b"AMMO" => {
                // #3714 SIBLING — see the FO4 `DNAM` arm above.
                ammo_form = remap_fid(SubReader::new(&sub.data).u32_or_default(), remap);
            }
            // FO3 / FNV `NAM0` "Ammo" (xEdit `wbFormIDCkNoReach(NAM0, 'Ammo', [AMMO, FLST])`): an AMMO, or a
            // form list of the ammo the weapon takes (`AmmoList10mm`). Skyrim and Fallout 4 author other
            // things under that tag.
            b"NAM0" if matches!(game, GameKind::Fallout3NV) && sub.data.len() >= 4 => {
                ammo_form = remap_fid(SubReader::new(&sub.data).u32_or_default(), remap);
            }
            b"DESC" => {} // description string (we don't store it yet)
            // #3715 — embedded equip-type FormID (an EQUP record) from Skyrim on. FO3 and FNV
            // define it as an s32 enum (`wbEquipTypeEnum`; `wbDefinitionsFNV.pas:3464`,
            // `wbDefinitionsFO3.pas:2864`), so it stays raw there: remapping a small enum value
            // through a plugin slot would turn 3 into 0x0N000003 (#6786).
            b"ETYP" => {
                let raw = SubReader::new(&sub.data).u32_or_default();
                equip_type = if matches!(game, GameKind::Fallout3NV | GameKind::Oblivion) {
                    raw
                } else {
                    remap_fid(raw, remap)
                };
            }
            // #3724 — gated on the full 8-byte leading shape rather than
            // relying on the three lenient/strict reads' own truncation
            // handling; keeps this arm consistent with every other guarded
            // decoder in the file.
            b"CRDT" if sub.data.len() >= 8 => {
                // Critical data (xEdit `wbDefinitionsFNV` / `TES5`): Critical Damage (u16), unused (u16),
                // Crit % Mult (f32). Shared across FO3/FNV; Skyrim extends with extra tail fields but the
                // leading 8 bytes keep this shape.
                let mut r = SubReader::new(&sub.data);
                crit_damage = f32::from(r.u16_or_default());
                let _unused = r.u16_or_default();
                crit_mult = r.f32().unwrap_or(1.0);
            }
            b"NAM6" => {
                // Spread (FO3/FNV). Skyrim doesn't emit NAM6.
                spread = SubReader::new(&sub.data).f32_or_default();
            }
            // M65 (SNK-DET-016) — FO3/FNV `VNAM` "Sound Level", a `u32` enum.
            b"VNAM" if matches!(game, GameKind::Fallout3NV) && sub.data.len() >= 4 => {
                sound_level = WeaponSoundLevel::from_u32(SubReader::new(&sub.data).u32_or_default());
            }
            _ => {}
        }
    }

    ItemRecord {
        form_id,
        common,
        kind: ItemKind::Weapon {
            ammo_form,
            damage,
            health,
            clip_size,
            anim_type,
            ap_cost,
            vats_base_to_hit,
            projectile_form,
            equip_type,
            skill_actor_value,
            min_spread,
            spread,
            crit_mult,
            crit_damage,
            reach,
            speed,
            reload_time,
            strength_req,
            oblivion_type,
            reload_anim,
            vats,
            attack,
            sound_level,
            ignores_normal_resistance,
        },
    }
}

pub fn parse_armo(
    form_id: u32,
    subs: &[SubRecord],
    game: GameKind,
    remap: &Option<FormIdRemap>,
) -> ItemRecord {
    let mut common = CommonItemFields::from_subs_with_remap(subs, remap);
    let mut biped_flags = 0u64;
    let mut dt = 0.0f32;
    let mut dr = 0u32;
    let mut health = 0u32;
    let mut armor_rating_x100 = 0u32;
    let mut armor_type: Option<u32> = None;
    let mut equip_type = 0u32;
    let mut armatures: Vec<u32> = Vec::new();
    let mut female_model_path = String::new();
    let is_skyrim_or_later = matches!(
        game,
        GameKind::Skyrim | GameKind::Fallout4 | GameKind::Fallout76 | GameKind::Starfield
    );

    for sub in subs {
        match &sub.sub_type {
            // BMDT shape varies. Oblivion (4 bytes): Biped Flags u16, General
            // Flags u8 (Hide Rings 0, Hide Amulets 1, Non-Playable 6, Heavy
            // Armor 7), 1 unused byte — xEdit `wbDefinitionsTES4`, the same
            // shape `parse_clot` reads. FO3/FNV (8 bytes): Biped Flags u32,
            // General Flags u8, 3 pad. Skyrim+ dropped BMDT entirely in
            // favor of BOD2. Measured: Oblivion.esm 996/996 ARMO records
            // use 4-byte BMDT.
            //
            // #5696 — Oblivion used to read the whole sub-record as one u32,
            // so the General Flags byte landed in `biped_flags` bits 16–23
            // on 661 of 996 vanilla armors (`SE32CirionsHelmet4`: `03 00 80
            // 00` decoded to 0x0080_0003). The slots are the low u16 only.
            b"BMDT" => {
                let mut r = SubReader::new(&sub.data);
                biped_flags = u64::from(if game == GameKind::Oblivion {
                    u32::from(r.u16_or_default())
                } else {
                    r.u32_or_default()
                });
                // Oblivion's General Flags byte carries Heavy Armor (bit 7); every Oblivion ARMO is light or
                // heavy (clothing is its own `CLOT` record), so the same `armor_type` the Skyrim path reads
                // (0 light, 1 heavy) names the skill a struck piece feeds (#7051, OSL-USE-003).
                if game == GameKind::Oblivion
                    && let Some(general) = r.u8().ok()
                {
                    armor_type = Some(u32::from(general & 0x80 != 0));
                }
                if game == GameKind::Fallout3NV {
                    common.non_playable = r.u8_or_default() & 0x40 != 0;
                }
            }
            // BOD2 (Skyrim+): biped_slots (u32) + armor_type (u32).
            // armor_type: xEdit `wbArmorTypeEnum` — 0 Light Armor, 1 Heavy Armor, 2 Clothing.
            b"BOD2" => {
                let mut r = SubReader::new(&sub.data);
                biped_flags = u64::from(r.u32_or_default());
                if let Ok(t) = r.u32() {
                    armor_type = Some(t);
                }
            }
            // BODT (Skyrim's pre-BOD2 body template, xEdit `wbBODTBOD2`):
            // biped_flags u32 + general_flags u8 + 3 pad, with the
            // armor_type u32 present only in the 12-byte form. The first
            // u32 is the same biped mask BOD2 carries. #5358 — Skyrim.esm
            // authors 10 ARMOs this way (the Draugr hair/beard set and the
            // creature skins, all with real slot claims), which BOD2-only
            // decoding read as `biped_flags == 0` — "claims no region".
            b"BODT" if is_skyrim_or_later && sub.data.len() >= 8 => {
                let mut r = SubReader::new(&sub.data);
                biped_flags = u64::from(r.u32_or_default());
                if sub.data.len() >= 12 {
                    r.skip_or_eof(4); // general_flags u8 + 3 pad
                    if let Ok(t) = r.u32() {
                        armor_type = Some(t);
                    }
                }
            }
            // BO64 (Starfield, xEdit `wbBO64`, `wbDefinitionsSF1.pas:2543`): one u64 "First Person
            // Flags" over `wbBipedObjectFlags` (`:2474`) — Starfield has no BOD2 on ARMO. #6778:
            // `Spacesuit_Constellation_01` carries bit 35 "SS BODY".
            b"BO64" if game == GameKind::Starfield && sub.data.len() >= 8 => {
                biped_flags = SubReader::new(&sub.data).u64_or_default();
            }
            b"DATA" => {
                let mut r = SubReader::new(&sub.data);
                // #3724 — every branch below is gated on its own measured
                // on-disk width (same rationale as `parse_weap`'s DATA arm).
                match game {
                    // Oblivion ARMO DATA (14 bytes — measured 100% across
                    // 996 records, see #686):
                    //   armor(u16) value(u32) health(u32) weight(f32)
                    // armor is rating × 100, same convention as Skyrim's
                    // DNAM (so we route it through `armor_rating_x100` for
                    // a uniform consumer surface). DT/DR didn't exist
                    // pre-Fallout 3.
                    GameKind::Oblivion if sub.data.len() >= 14 => {
                        armor_rating_x100 = r.u16_or_default() as u32;
                        common.value = r.u32_or_default();
                        health = r.u32_or_default();
                        common.weight = r.f32_or_default();
                    }
                    GameKind::Oblivion => {}
                    // FO3/FNV ARMO DATA (12 bytes):
                    //   value(u32), health(u32), weight(f32).
                    GameKind::Fallout3NV if sub.data.len() >= 12 => {
                        common.value = r.u32_or_default();
                        health = r.u32_or_default();
                        common.weight = r.f32_or_default();
                    }
                    GameKind::Fallout3NV => {}
                    // FO4 keeps the same size but swaps the last two fields:
                    // value(u32), weight(f32), health(u32).
                    GameKind::Fallout4 if sub.data.len() >= 12 => {
                        common.value = r.u32_or_default();
                        common.weight = r.f32_or_default();
                        health = r.u32_or_default();
                    }
                    GameKind::Fallout4 => {}
                    // Skyrim+ ARMO DATA (8 bytes):
                    //   value(u32), weight(f32). No health — condition/repair
                    //   was removed from Skyrim's ARMO data block; equipment
                    //   durability lives in the enchantment/tempering system.
                    GameKind::Skyrim | GameKind::Fallout76 | GameKind::Starfield
                        if sub.data.len() >= 8 =>
                    {
                        common.value = r.u32_or_default();
                        common.weight = r.f32_or_default();
                    }
                    GameKind::Skyrim | GameKind::Fallout76 | GameKind::Starfield => {}
                }
            }
            // Skyrim+ overloads MODL to carry the Armature RArray —
            // each MODL is a 4-byte FormID pointing at an ARMA record
            // (the actual worn mesh + race-specific bindings live
            // there). On pre-Skyrim games MODL is the worn mesh path
            // string; `CommonItemFields::from_subs` already captured
            // it into `common.model_path`, so we leave it alone there.
            // The equip slot (an embedded `EQUP` FormID), Skyrim on: the `Shield` slot on a shield.
            b"ETYP" if is_skyrim_or_later => {
                equip_type = remap_fid(SubReader::new(&sub.data).u32_or_default(), remap);
            }
            b"MODL" if is_skyrim_or_later => {
                if let Ok(id) = SubReader::new(&sub.data).u32() {
                    // #3714 — remap. `EsmIndex.armor_addons` is keyed in
                    // GLOBAL space (`read_record_header` remaps every
                    // record's own FormID), so a raw armature reference
                    // misses the moment the remap is non-identity — which it
                    // is for the second and later plugin of any multi-master
                    // load order, and for every ESL by construction. 326 of
                    // 408 armature references across the three shipped FO4
                    // DLC masters point at an ARMA the same plugin adds.
                    armatures.push(remap_fid(id, remap));
                }
            }
            // #3416 — the female biped mesh on Oblivion / FO3 / FNV. Only
            // `parse_arma` read `MOD3` before, and that is a Skyrim+ record
            // FNV NPC inventories never reference (a census of all 5,394
            // `NPC_`/`CREA` `CNTO` targets in `FalloutNV.esm` found zero
            // ARMA), so the legacy equip path had no gender-aware mesh
            // source at all. Guarded on the era because Skyrim+ authors no
            // `MOD3` on ARMO — the per-gender split moved to the ARMA
            // records.
            b"MOD3" if !is_skyrim_or_later => {
                female_model_path = crate::esm::records::common::read_zstring(&sub.data);
            }
            // DNAM exists on FO3/FNV and Skyrim+ (armor_rating × 100, 4
            // bytes). FO4 uses FNAM instead; Oblivion has no DNAM — armor
            // rating lives in DATA (handled above). FO3/FNV per xEdit:
            // `AR: s16 (×100)`, then FO3 `Flags: u16` (4 bytes) or FNV
            // `unused: 2, DT: f32, Flags: u16, unused: 2` (12 bytes). AR is
            // the Damage Resistance percentage, a multiple of 100 in every
            // vanilla record (FNV 389, FO3 237).
            // #3724 — gated per branch on its own measured width, same
            // rationale as the `DATA` arm above.
            b"DNAM" => {
                let mut r = SubReader::new(&sub.data);
                match game {
                    GameKind::Fallout3NV if sub.data.len() >= 2 => {
                        dr = (r.u16_or_default() as i16).max(0) as u32 / 100;
                        if sub.data.len() >= 8 {
                            r.skip_or_eof(2);
                            dt = r.f32_or_default();
                        }
                    }
                    GameKind::Fallout3NV => {}
                    GameKind::Skyrim | GameKind::Fallout76 | GameKind::Starfield
                        if sub.data.len() >= 4 =>
                    {
                        armor_rating_x100 = r.u32_or_default();
                    }
                    GameKind::Skyrim | GameKind::Fallout76 | GameKind::Starfield => {}
                    GameKind::Oblivion | GameKind::Fallout4 => {}
                }
            }
            // FO4 stores a raw u16 armor rating in FNAM. Canonicalize it to
            // the ×100 unit already used by Oblivion and Skyrim consumers.
            b"FNAM" if matches!(game, GameKind::Fallout4) => {
                armor_rating_x100 = SubReader::new(&sub.data).u16_or_default() as u32 * 100;
            }
            _ => {}
        }
    }

    // On Skyrim+, the path-string read of MODL by `from_subs` produced
    // garbage (MODL is a 4-byte FormID payload there, not a zstring).
    // Clear it so consumers don't try to load a non-path as a mesh.
    if is_skyrim_or_later {
        common.model_path.clear();
    }

    ItemRecord {
        form_id,
        common,
        kind: ItemKind::Armor {
            female_model_path,
            biped_flags,
            dt,
            dr,
            health,
            armor_rating_x100,
            equip_type,
            armor_type,
            armatures,
        },
    }
}

pub fn parse_ammo(
    form_id: u32,
    subs: &[SubRecord],
    game: GameKind,
    remap: &Option<FormIdRemap>,
) -> ItemRecord {
    let mut common = CommonItemFields::from_subs_with_remap(subs, remap);
    let mut damage = 0.0f32;
    let dt_mult = 1.0f32;
    let spread = 0.0f32;
    let mut projectile_form = 0u32;
    let mut casing_form = 0u32;
    let mut casing_chance = 0.0f32;
    let mut health = 0u32;
    let mut clip_rounds = 0u8;
    let mut speed = 0.0f32;
    let mut flags = 0u32;

    for sub in subs {
        match &sub.sub_type {
            b"DATA" => {
                let mut r = SubReader::new(&sub.data);
                // #3724 — every branch below is gated on its own measured
                // on-disk width, same rationale as `parse_weap`'s DATA arm.
                match game {
                    // Oblivion AMMO DATA (18 bytes — measured 100% across
                    // 128 records, see #691):
                    //   speed(f32) flags(u32) value(u32) weight(f32) damage(u16)
                    // Oblivion arrows carry inline damage (the WEAP "bow"
                    // record's damage is the bow's, not the arrow's). No
                    // clipRounds — magazines arrived with FO3.
                    GameKind::Oblivion if sub.data.len() >= 18 => {
                        speed = r.f32_or_default();
                        flags = r.u32_or_default();
                        common.value = r.u32_or_default();
                        common.weight = r.f32_or_default();
                        damage = r.u16_or_default() as f32;
                    }
                    GameKind::Oblivion => {}
                    // FO3/FNV AMMO DATA (13 bytes): speed(f32), flags(u8),
                    // pad(u8)×3, value(u32), clipRounds(u8).
                    GameKind::Fallout3NV if sub.data.len() >= 13 => {
                        speed = r.f32_or_default();
                        let _flags_pad = r.u32_or_default();
                        common.value = r.u32_or_default();
                        clip_rounds = r.u8_or_default();
                    }
                    GameKind::Fallout3NV => {}
                    // FO4 AMMO DATA (8 bytes): value(u32), weight(f32).
                    GameKind::Fallout4 if sub.data.len() >= 8 => {
                        common.value = r.u32_or_default();
                        common.weight = r.f32_or_default();
                    }
                    GameKind::Fallout4 => {}
                    // #3723 (ESM-2026-08-30-D2-02) — Skyrim AMMO DATA is 20
                    // bytes on disk, not the 16 this comment used to claim:
                    // projectile_form(u32), flags(u32), damage(f32),
                    // value(u32), weight(f32). "Ignores weapon resistance"
                    // etc. live in the flags bitfield. Census over
                    // Skyrim.esm (independently re-verified): 35/35 AMMO
                    // DATA sub-records are 20 bytes, and the trailing f32
                    // is `0.1` in every one — a real, uniform per-arrow
                    // weight `common.weight` previously left at 0.
                    // #3724 — the leading 16 bytes (projectile/flags/damage/
                    // value) are now gated the same way as every other arm;
                    // the trailing weight keeps its own narrower
                    // `remaining() >= 4` check (rather than folding it into
                    // the outer guard) so a genuine 16-byte record (FO76/
                    // Starfield share this arm and have not had their own
                    // census run — not assumed 20-byte-Skyrim-shaped) still
                    // decodes its first four fields cleanly with weight
                    // left at 0.
                    GameKind::Skyrim | GameKind::Fallout76 | GameKind::Starfield
                        if sub.data.len() >= 16 =>
                    {
                        // #3715 — embedded projectile FormID.
                        projectile_form = remap_fid(r.u32_or_default(), remap);
                        let _flags = r.u32_or_default();
                        damage = r.f32_or_default();
                        common.value = r.u32_or_default();
                        if r.remaining() >= 4 {
                            common.weight = r.f32_or_default();
                        }
                    }
                    GameKind::Skyrim | GameKind::Fallout76 | GameKind::Starfield => {}
                }
            }
            // DAT2 (FO3/FNV only): projPerShot(u32), proj(formID),
            // weight(f32), consumedAmmo(formID), consumedPercentage(f32).
            // The fourth field is the casing item created on fire; the trailing percentage is its
            // per-shot chance (GECK *Ammo*: "Ammo Consumed (Percentage)", 0..=100). Oblivion stores
            // weight inline in DATA (handled above); Skyrim doesn't emit DAT2.
            b"DAT2" if matches!(game, GameKind::Fallout3NV) => {
                let mut r = SubReader::new(&sub.data);
                let _proj_count = r.u32_or_default();
                // #3715 — both are embedded FormIDs (projectile / casing
                // ammo consumed on fire).
                projectile_form = remap_fid(r.u32_or_default(), remap);
                common.weight = r.f32_or_default();
                casing_form = remap_fid(r.u32_or_default(), remap);
                if sub.data.len() >= 20 {
                    casing_chance = r.f32_or_default();
                }
            }
            // FO4 AMMO DNAM: projectile(FormID), flags(u8), pad[3],
            // damage(f32), health(u32). Damage intentionally remains zero:
            // FO4 authors per-shot damage on WEAP rather than AMMO.
            b"DNAM" if matches!(game, GameKind::Fallout4) => {
                let mut r = SubReader::new(&sub.data);
                // #3715 — embedded projectile FormID.
                projectile_form = remap_fid(r.u32_or_default(), remap);
                let _flags = r.u8_or_default();
                r.skip_or_eof(3);
                let _unused_damage = r.f32_or_default();
                health = r.u32_or_default();
            }
            // DAMG (rare/legacy FO3).
            b"DAMG" => {
                damage = SubReader::new(&sub.data).f32_or_default();
            }
            _ => {}
        }
    }

    ItemRecord {
        form_id,
        common,
        kind: ItemKind::Ammo {
            damage,
            dt_mult,
            spread,
            projectile_form,
            casing_form,
            casing_chance,
            health,
            clip_rounds,
            speed,
            flags,
        },
    }
}

/// Oblivion SGST sigil stone, carried as a miscellaneous item (#7840): loot expansion, the inventory catalog and
/// pickup all read `index.items`. `DATA` is always 9 bytes: uses (u8), value (u32), weight (f32) (UESP
/// *Oblivion Mod:Mod File Format/SGST*; xEdit wbDefinitionsTES4.pas). The enchantment its `EFID`/`EFIT` effects
/// grant is not modelled.
pub fn parse_sgst(form_id: u32, subs: &[SubRecord], remap: &Option<FormIdRemap>) -> ItemRecord {
    let mut common = CommonItemFields::from_subs_with_remap(subs, remap);
    if let Some(data) = subs.iter().find(|sub| &sub.sub_type == b"DATA" && sub.data.len() >= 9) {
        let mut reader = SubReader::new(&data.data);
        let _uses = reader.u8_or_default();
        common.value = reader.u32_or_default();
        common.weight = reader.f32_or_default();
    }
    ItemRecord { form_id, common, kind: ItemKind::Misc }
}

/// Oblivion CLOT: wearable clothing, with no armor rating or durability.
/// BMDT is biped slots (u16), general flags (u8), padding (u8);
/// DATA is value (u32), weight (f32). MODL/MOD3 are worn male/female meshes.
/// Source: xEdit dev-4.1.6, wbDefinitionsTES4.pas CLOT definition.
/// <https://github.com/TES5Edit/TES5Edit/blob/dev-4.1.6/Core/wbDefinitionsTES4.pas>
pub fn parse_clot(form_id: u32, subs: &[SubRecord], remap: &Option<FormIdRemap>) -> ItemRecord {
    let mut common = CommonItemFields::from_subs_with_remap(subs, remap);
    let mut slots = 0;
    let mut female_model_path = String::new();
    for sub in subs {
        match &sub.sub_type {
            b"DATA" if sub.data.len() >= 8 => {
                let mut reader = SubReader::new(&sub.data);
                common.value = reader.u32_or_default();
                common.weight = reader.f32_or_default();
            }
            b"BMDT" if sub.data.len() >= 4 => {
                slots = SubReader::new(&sub.data).u16_or_default();
            }
            b"MOD3" => {
                female_model_path = super::common::read_zstring(&sub.data);
            }
            _ => {}
        }
    }
    ItemRecord {
        form_id,
        common,
        kind: ItemKind::Armor {
            biped_flags: u64::from(slots),
            female_model_path,
            dt: 0.0,
            dr: 0,
            health: 0,
            armor_rating_x100: 0,
            equip_type: 0,
            armor_type: None,
            armatures: Vec::new(),
        },
    }
}

pub fn parse_misc(
    form_id: u32,
    subs: &[SubRecord],
    game: GameKind,
    remap: &Option<FormIdRemap>,
) -> ItemRecord {
    let mut common = CommonItemFields::from_subs_with_remap(subs, remap);
    let mut has_components = false;
    for sub in subs {
        match &sub.sub_type {
            b"DATA" => {
                let mut r = SubReader::new(&sub.data);
                common.value = r.u32_or_default();
                common.weight = r.f32_or_default();
            }
            // FO4 / FO76 MISC CVPA is an array of
            // `(component FormID: u32, count: u32)` rows. Its presence is
            // the authored distinction between junk that can be broken down
            // at a workbench and an ordinary miscellaneous item.
            b"CVPA" if sub.data.len() >= 8 => has_components = true,
            _ => {}
        }
    }
    ItemRecord {
        form_id,
        common,
        kind: if has_components && matches!(game, GameKind::Fallout4 | GameKind::Fallout76) {
            ItemKind::Junk
        } else {
            ItemKind::Misc
        },
    }
}

/// A Fallout 4 / 76 / Starfield object modification (`OMOD`): what it attaches to, which items it fits, and the loose item the
/// player holds it as. The properties it changes are not read here: the selector and the transaction need only
/// identity (crafting-support PRD CRFT-GATE-005, CRFT-TXN-006).
///
/// Layout: xEdit `wbDefinitionsFO4.pas`, `wbRecord(OMOD …)`. `DATA` is `{include count u32, property count u32, 2
/// bool, form type sig, max rank u8, tier u8, attach point form, …}`; `MNAM` is the Target Mod Association
/// keywords an item must all carry; `LNAM` is the optional Loose Mod. Starfield's `DATA` differs from the item class
/// on, and only its class and attach point are read: its slots and property rows stay empty.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ObjectModRecord {
    /// `EDID` / `FULL`, for a menu row and a diagnostic.
    pub editor_id: String,
    pub full_name: String,
    /// `DATA` Form Type: the record signature of the item it fits (`ARMO`, `WEAP`, `NPC_`; `NONE` for a
    /// modification no item takes). All zero when the record carries no `DATA`.
    pub form_type: [u8; 4],
    /// `DATA` Attach Point: the keyword naming the slot this mod fills. It is the category a workbench shows.
    pub attach_point: u32,
    /// `DATA` Attach Parent Slots: the attach points an item that has this mod installed gains, so a mod can open
    /// slots of its own (the CK: a mod's Attach Parent Slots are the attach points that are part of the mod).
    pub attach_parent_slots: Vec<u32>,
    /// The `Keywords` property rows with function ADD: keywords an item with this mod installed carries.
    pub added_keywords: Vec<u32>,
    /// The `Keywords` property rows with function REM.
    pub removed_keywords: Vec<u32>,
    /// What the weapon `Attack Damage` property rows (id 28) of a `WEAP` modification do to the weapon's damage.
    pub attack_damage: SummedEdit,
    pub armor_weight: SummedEdit,
    /// `MNAM`: every keyword the item must carry. Empty matches any item.
    pub target_keywords: Vec<u32>,
    /// `LNAM`: the loose item the player holds the mod as, 0 when it has none (such a mod is built each time).
    /// A zero from an override deliberately clears it.
    pub loose_item: u32,
}

/// What one `OMOD`'s rows do to one summed property: a weapon's `Attack Damage` or an armor's `Weight`.
///
/// Only a float MUL+ADD row with Value 2 = 0 is modelled: the CK says MUL+ADD "multiplies the value against the
/// base value and then adds to the base value", and the several mods on one item are taken to sum their Value 1
/// (the rule the owner accepted at community level, corpus §6, #7788). A SET or ADD row, or a row with a nonzero
/// Value 2, has no sourced rule and leaves the whole item's value as authored.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub enum SummedEdit {
    /// No row on the property (or the modification does not fit that item class).
    #[default]
    None,
    /// The sum of the float MUL+ADD rows' Value 1: the fraction the base value grows by.
    Multiply(f32),
    /// A row whose effect no source gives.
    Unmodeled,
}

impl SummedEdit {
    /// Fold one property row in.
    fn fold(&mut self, row: &[u8; OMOD_PROPERTY_LEN]) {
        let value = |at: usize| f32::from_le_bytes([row[at], row[at + 1], row[at + 2], row[at + 3]]);
        let (one, two) = (value(12), value(16));
        let modelled = row[0] == OMOD_VALUE_FLOAT && row[4] == OMOD_FUNCTION_MUL_ADD && two == 0.0 && one.is_finite();
        *self = match (*self, modelled) {
            (Self::Unmodeled, _) | (_, false) => Self::Unmodeled,
            (Self::Multiply(sum), true) => Self::Multiply(sum + one),
            (Self::None, true) => Self::Multiply(one),
        };
    }
}

/// The `Property` ids of a weapon's `Attack Damage` and an armor's `Weight` (xEdit `wbWeaponPropertyEnum`,
/// `wbArmorPropertyEnum`). A weapon's `Weight` is not read: most shipped weapons' stock modifications change it.
const OMOD_WEAPON_ATTACK_DAMAGE: u16 = 28;
const OMOD_ARMOR_WEIGHT: u16 = 4;
/// A property row's value type for a float and its function type for MUL+ADD (xEdit `wbDefinitionsFO4.pas`).
const OMOD_VALUE_FLOAT: u8 = 1;
const OMOD_FUNCTION_MUL_ADD: u8 = 1;

/// `DATA` leading bytes an [`ObjectModRecord`] reads: through the attach point.
const OMOD_DATA_HEAD_LEN: usize = 20;
/// `DATA` offset of the item class, after the two counts and two flag bytes.
const OMOD_FORM_TYPE_AT: usize = 10;
/// A `DATA` include row (`Mod` form, minimum level, optional, don't-use-all) and property row, in bytes.
const OMOD_INCLUDE_LEN: usize = 7;
const OMOD_PROPERTY_LEN: usize = 24;
/// The `Property` ids of a `Keywords` row: `wbArmorPropertyEnum` 3, `wbWeaponPropertyEnum` 31. A property row's
/// function type 1 removes the form and 2 adds it (`wbOMODDataFunctionTypeDecider`, FormID values).
const OMOD_ARMOR_KEYWORDS: u16 = 3;
const OMOD_WEAPON_KEYWORDS: u16 = 31;

/// The parts of an `OMOD` `DATA` that follow the attach point: its attach parent slots and the keyword edits of its
/// property rows. A body whose arrays do not add up to its length yields neither, so a misread never invents a keyword.
fn omod_data_tail(data: &[u8], remap: &Option<FormIdRemap>, out: &mut ObjectModRecord) {
    let word = |at: usize| data.get(at..at + 4).map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]));
    let (Some(includes), Some(properties)) = (word(0), word(4)) else { return };
    let Some(slot_count) = word(OMOD_DATA_HEAD_LEN) else { return };
    let items_at = OMOD_DATA_HEAD_LEN + 4 + 4 * slot_count as usize;
    let Some(item_count) = word(items_at) else { return };
    let rows_at = items_at + 4 + 8 * item_count as usize + OMOD_INCLUDE_LEN * includes as usize;
    if rows_at + OMOD_PROPERTY_LEN * properties as usize != data.len() {
        return;
    }
    out.attach_parent_slots = super::common::form_id_array(&data[OMOD_DATA_HEAD_LEN + 4..items_at], remap);
    for row in data[rows_at..].as_chunks::<OMOD_PROPERTY_LEN>().0 {
        let (value_type, function) = (row[0], row[4]);
        let property = u16::from_le_bytes([row[8], row[9]]);
        let summed = match (&out.form_type, property) {
            (b"WEAP", OMOD_WEAPON_ATTACK_DAMAGE) => Some(&mut out.attack_damage),
            (b"ARMO", OMOD_ARMOR_WEIGHT) => Some(&mut out.armor_weight),
            _ => None,
        };
        if let Some(edit) = summed {
            edit.fold(row);
            continue;
        }
        if value_type != 4 || !matches!(property, OMOD_ARMOR_KEYWORDS | OMOD_WEAPON_KEYWORDS) {
            continue;
        }
        let keyword = remap_fid(u32::from_le_bytes([row[12], row[13], row[14], row[15]]), remap);
        match function {
            1 => out.removed_keywords.push(keyword),
            2 => out.added_keywords.push(keyword),
            _ => {}
        }
    }
}

/// The item class and the unremapped attach point of a Starfield `OMOD` `DATA`. It has no form-type signature: a
/// length-prefixed, zero-terminated instance-data class name sits at that offset instead, so the attach point moves
/// with the name (xEdit `wbDefinitionsSF1.pas`, `wbRecord(OMOD …)`). The class comes back as the signature Fallout 4
/// authors; `Spaceship_InstanceData` names no item record and stays zero. `None` on a truncated body.
fn starfield_omod_head(data: &[u8]) -> Option<([u8; 4], u32)> {
    let mut reader = SubReader::new(data.get(OMOD_FORM_TYPE_AT..)?);
    let class = match reader.counted(1).ok()?.strip_suffix(b"\0")? {
        b"TESObjectWEAP_InstanceData" => *b"WEAP",
        b"TESObjectARMOR_InstanceData" => *b"ARMO",
        b"TESNPC_InstanceData" => *b"NPC_",
        b"TESFlora_InstanceData" => *b"FLOR",
        b"TESFurniture_InstanceData" => *b"FURN",
        b"Container_InstanceData" => *b"CONT",
        // `Starfield.esm` spells it with a leading space.
        b" NONE" | b"NONE" => *b"NONE",
        _ => [0; 4],
    };
    reader.skip(2).ok()?; // max rank, level tier offset
    Some((class, reader.u32().ok()?))
}

/// Decode an `OMOD`. The linked loose MISC is promoted to [`ItemKind::Mod`] after the complete plugin has been
/// walked, because inventory stacks hold that loose object, never the `OMOD` itself.
pub fn parse_omod(subs: &[SubRecord], game: GameKind, remap: &Option<FormIdRemap>) -> ObjectModRecord {
    let named = super::common::CommonNamedFields::from_subs_with_remap(subs, remap);
    let mut out = ObjectModRecord { editor_id: named.editor_id, full_name: named.full_name, ..Default::default() };
    for sub in subs {
        match &sub.sub_type {
            // Only the head: Starfield numbers its property rows itself, so the Fallout 4 tail is not run on them.
            b"DATA" if game == GameKind::Starfield => {
                if let Some((form_type, attach_point)) = starfield_omod_head(&sub.data) {
                    out.form_type = form_type;
                    out.attach_point = remap_fid(attach_point, remap);
                }
            }
            b"DATA" if sub.data.len() >= OMOD_DATA_HEAD_LEN => {
                out.form_type.copy_from_slice(&sub.data[OMOD_FORM_TYPE_AT..OMOD_FORM_TYPE_AT + 4]);
                out.attach_point = remap_fid(SubReader::new(&sub.data[16..]).u32_or_default(), remap);
                omod_data_tail(&sub.data, remap, &mut out);
            }
            b"MNAM" => out.target_keywords = super::common::form_id_array(&sub.data, remap),
            b"LNAM" if sub.data.len() >= 4 => {
                out.loose_item = remap_fid(SubReader::new(&sub.data).u32_or_default(), remap);
            }
            _ => {}
        }
    }
    out
}

/// A Fallout 4 / 76 `CMPO`, a crafting component. A recipe's `FVPA` row names the component; what pays for it and
/// what it is worth are read from here.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ComponentRecord {
    /// The loose item the component is held as: its `MNAM` "Scrap Item" (xEdit `wbDefinitionsFO4.pas`,
    /// `RegisterRecordDef(CMPO …)`). The stock that pays for a recipe's component row is this item (crafting-support
    /// PRD CRFT-TXN-005). 0 when the record names none.
    pub scrap_item: u32,
    /// The component's own value, its 4-byte `DATA` (every `CMPO` of `Fallout4.esm` carries one). It is not the scrap
    /// item's value: a Cloth component is 4 and its scrap item 1. A chemistry or cooking craft's experience sums it
    /// over the recipe's ingredients (corpus §6, #7761). 0 when the record has none.
    pub value: u32,
}

/// Read a `CMPO` ([`ComponentRecord`]).
pub fn parse_cmpo(subs: &[SubRecord], remap: &Option<FormIdRemap>) -> ComponentRecord {
    let find = |tag: &[u8; 4]| subs.iter().find(|sub| &sub.sub_type == tag && sub.data.len() >= 4);
    ComponentRecord {
        scrap_item: find(b"MNAM").map_or(0, |sub| remap_fid(SubReader::new(&sub.data).u32_or_default(), remap)),
        value: find(b"DATA").map_or(0, |sub| SubReader::new(&sub.data).u32_or_default()),
    }
}

pub fn parse_keym(form_id: u32, subs: &[SubRecord], remap: &Option<FormIdRemap>) -> ItemRecord {
    let mut common = CommonItemFields::from_subs_with_remap(subs, remap);
    for sub in subs {
        // KEYM DATA (8 bytes, shared across every game): value(u32),
        // weight(f32). #3724 — gated on the full width like every other
        // multi-field arm in this file.
        if &sub.sub_type == b"DATA" && sub.data.len() >= 8 {
            let mut r = SubReader::new(&sub.data);
            common.value = r.u32_or_default();
            common.weight = r.f32_or_default();
        }
    }
    ItemRecord {
        form_id,
        common,
        kind: ItemKind::Key,
    }
}

pub fn parse_alch(
    form_id: u32,
    subs: &[SubRecord],
    game: GameKind,
    remap: &Option<FormIdRemap>,
) -> ItemRecord {
    let mut common = CommonItemFields::from_subs_with_remap(subs, remap);
    let mut magic_effects = Vec::new();
    let mut addiction_chance = 0.0f32;
    let mut withdrawal_effect = None;
    let mut fallout_auto_value = false;

    for sub in subs {
        match &sub.sub_type {
            b"DATA" => {
                common.weight = SubReader::new(&sub.data).f32_or_default();
            }
            b"ENIT" => {
                // ENIT (FNV ALCH, xEdit `wbDefinitionsFNV.pas`): value(i32), flags(u8), pad(u8)x3,
                // Withdrawal Effect(formID), Addiction Chance(f32), Sound - Consume(formID)
                let mut r = SubReader::new(&sub.data);
                common.value = if game == GameKind::Fallout3NV {
                    r.i32().unwrap_or_default().max(0) as u32
                } else {
                    r.u32_or_default()
                };
                let flags = r.u32_or_default();
                fallout_auto_value = game == GameKind::Fallout3NV
                    && sub.data.len() >= 20 && common.value == 0 && flags & 1 == 0;
                let raw_withdrawal = r.u32_or_default();
                if game == GameKind::Fallout3NV {
                    let withdrawal = remap_fid(raw_withdrawal, remap);
                    withdrawal_effect = (withdrawal != 0).then_some(withdrawal);
                }
                addiction_chance = r.f32_or_default();
            }
            b"EFID" => {
                // #3714 SIBLING — embedded MGEF FormID. #5076 — Oblivion's
                // is a 4-char effect code, not a FormID, and skips the
                // remap (`remap_efid` carries the rule).
                magic_effects.push(remap_efid(
                    SubReader::new(&sub.data).u32_or_default(),
                    game,
                    remap,
                ));
            }
            _ => {}
        }
    }

    if fallout_auto_value {
        common.value = u32::try_from(magic_effects.len()).unwrap_or(u32::MAX);
    }

    ItemRecord {
        form_id,
        common,
        kind: ItemKind::Aid {
            magic_effects,
            addiction_chance,
            withdrawal_effect,
            immediate_effects: None,
            authored_effects: None,
            simple_consumption_header: false,
            medicine: false,
            food: false,
        },
    }
}

/// Oblivion `ALCH` `ENIT`: Value s32, Flags u8, 3 unused (xEdit TES4).
const OBLIVION_ENIT_LEN: usize = 8;
const OBLIVION_ENIT_FLAGS_AT: usize = 4;
/// Oblivion `ENIT` Flags bit 1: Food Item.
const OBLIVION_ENIT_FOOD_ITEM: u8 = 0x02;

/// Game-specific consumption data, separate from the legacy display-only parser.
pub fn parse_alch_for_game(
    form_id: u32,
    subs: &[SubRecord],
    game: GameKind,
    remap: &Option<FormIdRemap>,
) -> ItemRecord {
    let mut item = parse_alch(form_id, subs, game, remap);
    let authored = consumable::parse_effects(subs, game, remap);
    let immediate = authored
        .as_ref()
        .filter(|effects| {
            effects.iter().all(|entry| {
                entry.conditions.is_empty()
                    && entry.delivery.is_none_or(|delivery| delivery == 0)
                    && entry.effect.magnitude > 0.0
                    && entry.effect.area == 0
                    && entry.effect.duration == 0
            })
        })
        .map(|effects| {
            effects
                .iter()
                .map(|entry| entry.effect.clone())
                .collect::<Vec<_>>()
        });
    // The Food Item flag is read ahead of the consumption-header gates below,
    // which decline addictive and scripted items: those are still food.
    let food_flag = match game {
        GameKind::Fallout3NV => subs
            .iter()
            .find(|s| &s.sub_type == b"ENIT" && s.data.len() >= 8)
            .is_some_and(|s| {
                let mut r = SubReader::new(&s.data);
                r.skip_or_eof(4);
                r.u32_or_default() & 2 != 0
            }),
        // Oblivion's `ENIT` is Value s32 then a one-byte Flags (bit 1 Food Item, xEdit `wbDefinitionsTES4.pas`).
        GameKind::Oblivion => subs
            .iter()
            .find(|s| &s.sub_type == b"ENIT" && s.data.len() >= OBLIVION_ENIT_LEN)
            .is_some_and(|s| {
                let mut r = SubReader::new(&s.data);
                r.skip_to_or_eof(OBLIVION_ENIT_FLAGS_AT);
                r.u8_or_default() & OBLIVION_ENIT_FOOD_ITEM != 0
            }),
        _ => false,
    };
    if let ItemKind::Aid {
        authored_effects,
        food,
        ..
    } = &mut item.kind
    {
        *authored_effects = authored;
        *food = food_flag;
    }
    if !matches!(game, GameKind::Skyrim | GameKind::Fallout3NV | GameKind::Oblivion)
        || subs
            .iter()
            .any(|s| matches!(&s.sub_type, b"VMAD" | b"SCRI"))
    {
        return item;
    }
    let mut valid_header = false;
    let mut medicine_flag = false;
    for sub in subs {
        if &sub.sub_type == b"ENIT" && game == GameKind::Oblivion {
            // Value s32 and a one-byte flags field: no addiction fields, so a present header is simple.
            if sub.data.len() < OBLIVION_ENIT_LEN {
                return item;
            }
            valid_header = true;
        } else if &sub.sub_type == b"ENIT" {
                if sub.data.len() < 20 {
                    return item;
                }
                let mut r = SubReader::new(&sub.data);
                r.skip_or_eof(4);
                let flags = r.u32_or_default();
                let withdrawal = r.u32_or_default();
                let chance = r.f32_or_default();
                // Fallout's flags are one byte plus three padding bytes (often
                // 0xCD in shipping records), not Skyrim's 32-bit poison flags.
                // FO3 / FNV withdrawal + addiction chance are played by the
                // consumable runtime (#8145); other games' ENIT fields are not
                // this layout, so a non-zero there is unsupported.
                if (game == GameKind::Skyrim && flags & 0x20000 != 0)
                    || (game != GameKind::Fallout3NV && (withdrawal != 0 || chance != 0.0))
                {
                    return item;
                }
                valid_header = true;
                medicine_flag = game == GameKind::Fallout3NV && flags & 4 != 0;
            }
    }
    if valid_header
        && let ItemKind::Aid {
            immediate_effects,
            simple_consumption_header,
            medicine,
            ..
        } = &mut item.kind
        {
            *immediate_effects = immediate;
            *medicine = medicine_flag;
            *simple_consumption_header = true;
        }
    item
}

pub fn parse_ingr(
    form_id: u32,
    subs: &[SubRecord],
    game: GameKind,
    remap: &Option<FormIdRemap>,
) -> ItemRecord {
    let mut common = CommonItemFields::from_subs_with_remap(subs, remap);
    let mut magic_effects = Vec::new();
    // #7841 — value and weight, per xEdit: Oblivion's and Fallout 3 / New Vegas's `DATA` is the Weight alone and the
    // Value is `ENIT`'s leading s32; from Skyrim on (FO4 and Starfield too) `DATA` is Value s32 then Weight f32.
    let weight_only_data = matches!(game, GameKind::Oblivion | GameKind::Fallout3NV);
    for sub in subs {
        match &sub.sub_type {
            b"DATA" if weight_only_data => common.weight = SubReader::new(&sub.data).f32_or_default(),
            b"DATA" => {
                let mut r = SubReader::new(&sub.data);
                common.value = r.i32().unwrap_or_default().max(0) as u32;
                common.weight = r.f32_or_default();
            }
            b"ENIT" if weight_only_data => {
                common.value = SubReader::new(&sub.data).i32().unwrap_or_default().max(0) as u32;
            }
            b"EFID" => {
                // #3714 SIBLING — embedded MGEF FormID. #5076 — Oblivion's is
                // a 4-char effect code, not a FormID, and skips the remap.
                magic_effects.push(remap_efid(
                    SubReader::new(&sub.data).u32_or_default(),
                    game,
                    remap,
                ));
            }
            _ => {}
        }
    }
    ItemRecord {
        form_id,
        common,
        kind: ItemKind::Ingredient { magic_effects },
    }
}

/// TES4/TES5 APPA layouts from xEdit's per-game definitions. In particular,
/// TES4 DATA is packed: type(u8), value(u32), weight(f32), quality(f32).
pub fn parse_appa(
    form_id: u32,
    subs: &[SubRecord],
    game: GameKind,
    remap: &Option<FormIdRemap>,
) -> Option<ItemRecord> {
    if !matches!(game, GameKind::Oblivion | GameKind::Skyrim) {
        return None;
    }
    let mut common = CommonItemFields::from_subs_with_remap(subs, remap);
    let mut apparatus_type = None;
    let mut quality = None;
    let mut quality_tier = None;
    for sub in subs {
        let mut reader = SubReader::new(&sub.data);
        match (&sub.sub_type, game) {
            (b"DATA", GameKind::Oblivion) if sub.data.len() >= 13 => {
                apparatus_type = Some(reader.u8_or_default());
                common.value = reader.u32_or_default();
                common.weight = reader.f32_or_default();
                quality = Some(reader.f32_or_default());
            }
            (b"DATA", GameKind::Skyrim) if sub.data.len() >= 8 => {
                common.value = reader.u32_or_default();
                common.weight = reader.f32_or_default();
            }
            (b"QUAL", GameKind::Skyrim) if sub.data.len() >= 4 => {
                quality_tier = Some(i32::from_le_bytes(sub.data[..4].try_into().unwrap()));
            }
            _ => {}
        }
    }
    Some(ItemRecord {
        form_id,
        common,
        kind: ItemKind::Apparatus {
            apparatus_type,
            quality,
            quality_tier,
        },
    })
}

/// Inventory metadata for a carryable LIGH; fixed lights are not items.
pub fn parse_carryable_light(
    form_id: u32,
    subs: &[SubRecord],
    game: GameKind,
    remap: &Option<FormIdRemap>,
) -> Option<ItemRecord> {
    // xEdit's per-game LIGH definitions: the carry flag is bit 1 at
    // offset 12. Starfield uses DAT2 and a u16 flag field; its DAT2 has
    // no economic fields (do not reinterpret its light-temperature data).
    let (tag, value_offset) = match game {
        GameKind::Oblivion | GameKind::Fallout3NV => (b"DATA", Some(24)),
        GameKind::Skyrim => (b"DATA", Some(40)),
        GameKind::Fallout4 | GameKind::Fallout76 => (b"DATA", Some(56)),
        GameKind::Starfield => (b"DAT2", None),
    };
    let data = &subs.iter().rev().find(|sub| &sub.sub_type == tag)?.data;
    if data.len() < 16 || data[12] & 2 == 0 {
        return None;
    }
    let duration_seconds = i32::from_le_bytes(data[..4].try_into().unwrap());
    let mut common = CommonItemFields::from_subs_with_remap(subs, remap);
    if let Some(offset) = value_offset
        && let Some(economics) = data.get(offset..offset + 8) {
            let mut reader = SubReader::new(economics);
            common.value = reader.u32_or_default();
            common.weight = reader.f32_or_default();
        }
    Some(ItemRecord {
        form_id,
        common,
        kind: ItemKind::Light { duration_seconds },
    })
}

/// Skyrim SCRL DATA is value(u32), weight(f32), unlike BOOK's 16-byte DATA.
/// Layout: TES5Edit `Core/wbDefinitionsTES5.pas`, `wbRecord(SCRL, ...)`.
pub fn parse_scrl(form_id: u32, subs: &[SubRecord], remap: &Option<FormIdRemap>) -> ItemRecord {
    let mut common = CommonItemFields::from_subs_with_remap(subs, remap);
    let mut magic_effects = Vec::new();
    for sub in subs {
        match &sub.sub_type {
            b"DATA" if sub.data.len() >= 8 => {
                let mut reader = SubReader::new(&sub.data);
                common.value = reader.u32_or_default();
                common.weight = reader.f32_or_default();
            }
            b"EFID" if sub.data.len() >= 4 => {
                magic_effects.push(remap_fid(SubReader::new(&sub.data).u32_or_default(), remap));
            }
            _ => {}
        }
    }
    ItemRecord {
        form_id,
        common,
        kind: ItemKind::Scroll { magic_effects },
    }
}

pub fn parse_book(
    form_id: u32,
    subs: &[SubRecord],
    game: GameKind,
    remap: &Option<FormIdRemap>,
) -> ItemRecord {
    let mut common = CommonItemFields::from_subs_with_remap(subs, remap);
    let mut teaches_skill = 0u32;
    let mut skill_bonus = 0u8;
    let mut flags = 0u8;
    let mut text = String::new();

    for sub in subs {
        match &sub.sub_type {
            b"DATA" => {
                let mut r = SubReader::new(&sub.data);
                // #3724 — every branch below is gated on its own measured
                // on-disk width, same rationale as `parse_weap`'s DATA arm.
                match game {
                    // FO4 BOOK DATA (8 bytes): value(u32), weight(f32).
                    // Skill/perk teaching moved to its separate DNAM schema.
                    GameKind::Fallout4 if sub.data.len() >= 8 => {
                        common.value = r.u32_or_default();
                        common.weight = r.f32_or_default();
                    }
                    GameKind::Fallout4 => {}
                    // #3716 (ESM-2026-08-30-D2-01) — Skyrim's BOOK DATA is
                    // 16 bytes, not the FNV-modeled 10-byte layout the other
                    // arm decodes: flags(u8), skill_type(u8), unknown(u16),
                    // teaches(u32 AVIF FormID), value(u32), weight(f32).
                    // Census over Skyrim.esm's 821 BOOK DATA sub-records
                    // (independently re-verified against the mounted
                    // Skyrim.esm, matching the audit's own count): every
                    // record is exactly 16 bytes, `value`@8 and `weight`@12
                    // are plausible (0..2500 gold, 0..20.0 weight), and the
                    // FormID-shaped bytes at 4..8 resolve as the skill-book
                    // "Teaches" reference — the field `SKIL` feeds below for
                    // FNV, which Skyrim does not emit. The old shared arm
                    // read `value`@2/`weight`@6 (2 bytes early), producing
                    // ~4-billion-scale values and near-zero denormal
                    // weights on every Skyrim book. Skyrim gets its own
                    // match arm rather than a runtime length check on the
                    // shared one — a 16-byte Skyrim record can never reach
                    // the 10-byte decode at all now, by construction, not
                    // by a fallible check.
                    GameKind::Skyrim if sub.data.len() >= 16 => {
                        flags = r.u8_or_default();
                        let _skill_type = r.u8_or_default();
                        r.skip_or_eof(2); // unknown/padding
                        teaches_skill = r.u32_or_default();
                        common.value = r.u32_or_default();
                        common.weight = r.f32_or_default();
                    }
                    GameKind::Skyrim => {}
                    // FNV BOOK DATA (10 bytes): flags(u8), skill(byte=AVIF
                    // index), value(i32), weight(f32). Preserve the existing
                    // decode for the other families until their BOOK schemas
                    // receive dedicated coverage. #3716 — FO76/Starfield
                    // explicitly need their own census before being moved
                    // off this arm; not assumed 16-byte-Skyrim-shaped.
                    GameKind::Oblivion
                    | GameKind::Fallout3NV
                    | GameKind::Fallout76
                    | GameKind::Starfield
                        if sub.data.len() >= 10 =>
                    {
                        flags = r.u8_or_default();
                        let skill = r.u8_or_default();
                        if game == GameKind::Fallout3NV {
                            // FO3 / FNV `BOOK.DATA` byte 1 is the skill index (0 Barter .. 13 Unarmed;
                            // 0xFF none), not a bonus: 0x4B0..=0x4BD are the AVIFs in index order.
                            if skill <= 13 {
                                teaches_skill = 0x4B0 + u32::from(skill);
                                skill_bonus = 1;
                            }
                        } else {
                            skill_bonus = skill;
                        }
                        common.value = r.u32_or_default();
                        common.weight = r.f32_or_default();
                    }
                    GameKind::Oblivion
                    | GameKind::Fallout3NV
                    | GameKind::Fallout76
                    | GameKind::Starfield => {}
                }
            }
            b"SKIL" => {
                teaches_skill = SubReader::new(&sub.data).u32_or_default();
            }
            b"DESC" if game == GameKind::Skyrim => {
                text = read_lstring_field(b"BOOK", b"DESC", &sub.data);
            }
            _ => {}
        }
    }

    ItemRecord {
        form_id,
        common,
        kind: ItemKind::Book {
            text,
            teaches_skill,
            skill_bonus,
            flags,
        },
    }
}

pub fn parse_note(form_id: u32, subs: &[SubRecord], remap: &Option<FormIdRemap>) -> ItemRecord {
    let mut common = CommonItemFields::from_subs_with_remap(subs, remap);
    let mut note_type = 0u8;
    let mut topic_form = 0u32;

    for sub in subs {
        match &sub.sub_type {
            b"DATA" => {
                let mut r = SubReader::new(&sub.data);
                note_type = r.u8_or_default();
                // Pre-cursor: byte 0 = note_type, weight at offset 4.
                // Cursor jumps from byte 1 to byte 4 — 3 padding bytes.
                r.skip_or_eof(3);
                common.weight = r.f32_or_default();
            }
            b"SNAM" => {
                // #3714 SIBLING — NOTE.SNAM is the linked DIAL topic's
                // FormID; the dialogue index is global-keyed.
                topic_form = remap_fid(SubReader::new(&sub.data).u32_or_default(), remap);
            }
            _ => {}
        }
    }

    ItemRecord {
        form_id,
        common,
        kind: ItemKind::Note {
            note_type,
            topic_form,
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// #7841 — an ingredient's value and weight, from each layout xEdit gives.
    #[test]
    fn ingr_value_and_weight_follow_the_per_game_layout() {
        use crate::esm::records::test_support::sub;

        let mut enit = 300i32.to_le_bytes().to_vec();
        enit.extend([0u8; 4]);
        let older = [sub(b"DATA", 0.5f32.to_le_bytes()), sub(b"ENIT", &enit)];
        for game in [GameKind::Oblivion, GameKind::Fallout3NV] {
            let common = parse_ingr(0x1, &older, game, &None).common;
            assert_eq!((common.value, common.weight), (300, 0.5), "{game:?}");
        }

        let mut data = 12i32.to_le_bytes().to_vec();
        data.extend(0.1f32.to_le_bytes());
        let mut enit = 99i32.to_le_bytes().to_vec();
        enit.extend([0u8; 4]);
        let packed = [sub(b"DATA", &data), sub(b"ENIT", &enit)];
        for game in [GameKind::Skyrim, GameKind::Fallout4, GameKind::Starfield] {
            let common = parse_ingr(0x1, &packed, game, &None).common;
            assert_eq!((common.value, common.weight), (12, 0.1), "{game:?}: DATA, not ENIT's ingredient value");
        }

        let negative = [sub(b"DATA", 0.5f32.to_le_bytes()), sub(b"ENIT", (-5i32).to_le_bytes())];
        assert_eq!(parse_ingr(0x1, &negative, GameKind::Oblivion, &None).common.value, 0);
    }

    #[test]
    fn fallout_auto_value_uses_the_effect_count_for_an_unpriced_ingestible() {
        use crate::esm::records::test_support::sub;

        let data = vec![0; 20];
        let mut effects = vec![sub(b"ENIT", data)];
        for form in [1u32, 2, 3] {
            effects.push(sub(b"EFID", form.to_le_bytes()));
        }
        let parse = |subs: &[SubRecord]| {
            parse_alch(0x0010_3B1E, subs, GameKind::Fallout3NV, &None).common.value
        };
        assert_eq!(parse(&effects), 3);
        effects[0].data[4] = 1;
        assert_eq!(parse(&effects), 0);
    }

    /// AIP-FIND-006 -- Oblivion's `ENIT` is a Value s32 and a one-byte Flags (bit 1 Food Item); FO3 / FNV's is a
    /// type word and a flags word. The Find driver tells Alchemy from Food by the flag on both.
    #[test]
    fn the_food_item_flag_is_read_from_each_games_enit_layout() {
        use crate::esm::records::test_support::sub;
        let food = |game, enit: Vec<u8>| {
            let item = parse_alch_for_game(1, &[sub(b"ENIT", enit)], game, &None);
            matches!(item.kind, ItemKind::Aid { food: true, .. })
        };
        // Oblivion: value 5, flags 0x02 (Food Item); then flags 0x01 (No Auto-Calculate) alone.
        assert!(food(GameKind::Oblivion, vec![5, 0, 0, 0, 0x02, 0, 0, 0]));
        assert!(!food(GameKind::Oblivion, vec![5, 0, 0, 0, 0x01, 0, 0, 0]));
        // FNV: type 0, flags word 0x02.
        assert!(food(GameKind::Fallout3NV, vec![0, 0, 0, 0, 0x02, 0, 0, 0, 0, 0, 0, 0]));
        assert!(!food(GameKind::Fallout3NV, vec![0, 0, 0, 0, 0x01, 0, 0, 0, 0, 0, 0, 0]));
        // No other game reads it.
        assert!(!food(GameKind::Skyrim, vec![0, 0, 0, 0, 0x02, 0, 0, 0, 0, 0, 0, 0]));
    }

    /// #6372 — the stub is "nothing authored" beyond the two fields it takes,
    /// the setters touch only their own fields, and they leave other kinds alone.
    #[test]
    fn weapon_stub_and_setters_pin_only_their_fields() {
        let stub = ItemKind::weapon_stub(22, 12);
        let ItemKind::Weapon {
            ammo_form,
            damage,
            clip_size,
            anim_type,
            ap_cost,
            vats_base_to_hit,
            projectile_form,
            equip_type,
            skill_actor_value,
            min_spread,
            spread,
            crit_mult,
            crit_damage,
            reach,
            speed,
            reload_time,
            strength_req,
            oblivion_type,
            reload_anim,
            vats,
            attack,
            sound_level,
            ignores_normal_resistance,
            health,
        } = stub.clone()
        else {
            panic!("weapon_stub builds a Weapon");
        };
        assert_eq!((damage, clip_size), (22, 12));
        assert_eq!(health, 0);
        assert_eq!((ammo_form, anim_type, equip_type, reload_anim, oblivion_type, projectile_form), (0, 0, 0, 0, 0, 0));
        assert_eq!((ap_cost, vats_base_to_hit, min_spread, spread, reach, speed), (0.0, 0.0, 0.0, 0.0, 0.0, 0.0));
        assert_eq!((reload_time, strength_req), (0.0, 0));
        assert_eq!(crit_mult, 1.0);
        assert_eq!(crit_damage, 0.0);
        assert!(vats.is_none());
        assert!(attack.is_none());
        assert_eq!(skill_actor_value, None);
        assert_eq!(sound_level, None);
        assert!(!ignores_normal_resistance);

        let ItemKind::Weapon { skill_actor_value, .. } = stub.clone().with_weapon_skill(38) else {
            panic!("setters keep the variant");
        };
        assert_eq!(skill_actor_value, Some(38));

        let ItemKind::Weapon { speed, ap_cost, vats_base_to_hit, damage, .. } =
            stub.clone().with_weapon_speed(1.5).with_weapon_vats_stats(17.0, 65.0)
        else {
            panic!("setters keep the variant");
        };
        assert_eq!((speed, ap_cost, vats_base_to_hit, damage), (1.5, 17.0, 65.0, 22));

        // Not a weapon: returned unchanged.
        let ammo = ItemKind::Misc;
        assert_eq!(ammo.clone().with_weapon_speed(2.0).label(), ammo.label());
    }
    use crate::esm::records::test_support::sub;

    #[test]
    fn apparatus_layouts_keep_packed_tes4_data_separate_from_tes5() {
        let data = [
            vec![3],
            150u32.to_le_bytes().to_vec(),
            2.5f32.to_le_bytes().to_vec(),
            0.75f32.to_le_bytes().to_vec(),
        ]
        .concat();
        let item = parse_appa(1, &[sub(b"DATA", &data)], GameKind::Oblivion, &None).unwrap();
        assert_eq!((item.common.value, item.common.weight), (150, 2.5));
        assert!(matches!(
            item.kind,
            ItemKind::Apparatus {
                apparatus_type: Some(3),
                quality: Some(0.75),
                quality_tier: None
            }
        ));
        let data = [500u32.to_le_bytes(), 1.5f32.to_le_bytes()].concat();
        let item = parse_appa(
            1,
            &[sub(b"DATA", &data), sub(b"QUAL", 4i32.to_le_bytes())],
            GameKind::Skyrim,
            &None,
        )
        .unwrap();
        assert_eq!((item.common.value, item.common.weight), (500, 1.5));
        assert!(matches!(
            item.kind,
            ItemKind::Apparatus {
                apparatus_type: None,
                quality: None,
                quality_tier: Some(4)
            }
        ));
    }

    #[test]
    fn apparatus_truncated_data_does_not_decode_partial_fields() {
        for (game, width) in [(GameKind::Oblivion, 13), (GameKind::Skyrim, 8)] {
            for length in 0..width {
                let item = parse_appa(
                    1,
                    &[sub(b"DATA", vec![0xff; length]), sub(b"QUAL", [1, 2, 3])],
                    game,
                    &None,
                )
                .unwrap();
                assert_eq!((item.common.value, item.common.weight), (0, 0.0));
                assert!(matches!(
                    item.kind,
                    ItemKind::Apparatus {
                        apparatus_type: None,
                        quality: None,
                        quality_tier: None
                    }
                ));
            }
        }
        for game in [
            GameKind::Fallout3NV,
            GameKind::Fallout4,
            GameKind::Fallout76,
            GameKind::Starfield,
        ] {
            assert!(parse_appa(1, &[sub(b"DATA", [0; 13])], game, &None).is_none());
        }
    }

    #[test]
    fn carryable_light_economics_use_game_specific_offsets() {
        for (game, offset) in [
            (GameKind::Oblivion, 24),
            (GameKind::Fallout3NV, 24),
            (GameKind::Skyrim, 40),
            (GameKind::Fallout4, 56),
            (GameKind::Fallout76, 56),
        ] {
            let mut data = vec![0; offset + 8];
            data[..4].copy_from_slice(&(-1i32).to_le_bytes());
            data[12] = 2;
            data[offset..offset + 4].copy_from_slice(&25u32.to_le_bytes());
            data[offset + 4..].copy_from_slice(&0.5f32.to_le_bytes());
            let item = parse_carryable_light(1, &[sub(b"DATA", &data)], game, &None).unwrap();
            assert_eq!(
                (item.common.value, item.common.weight),
                (25, 0.5),
                "{game:?}"
            );
            assert!(matches!(
                item.kind,
                ItemKind::Light {
                    duration_seconds: -1
                }
            ));
            data[12] = 0;
            assert!(parse_carryable_light(1, &[sub(b"DATA", &data)], game, &None).is_none());
        }
    }

    #[test]
    fn light_optional_economics_and_short_headers_are_safe() {
        let mut data = [0; 32];
        data[12] = 2;
        data[24..28].copy_from_slice(&25u32.to_le_bytes());
        for length in 0..32 {
            let item = parse_carryable_light(
                1,
                &[sub(b"DATA", &data[..length])],
                GameKind::Oblivion,
                &None,
            );
            if length < 16 {
                assert!(item.is_none());
            } else {
                let item = item.unwrap();
                assert_eq!((item.common.value, item.common.weight), (0, 0.0));
            }
        }
    }

    #[test]
    fn starfield_light_does_not_interpret_photometry_as_economics() {
        let mut data = vec![0x40; 76];
        data[12] = 2;
        let item =
            parse_carryable_light(1, &[sub(b"DAT2", &data)], GameKind::Starfield, &None).unwrap();
        assert_eq!((item.common.value, item.common.weight), (0, 0.0));
        assert!(
            parse_carryable_light(1, &[sub(b"DATA", &data)], GameKind::Starfield, &None).is_none()
        );
    }

    #[test]
    fn scroll_truncated_fields_do_not_invent_value_weight_or_effects() {
        for length in 0..8 {
            let data = [250u32.to_le_bytes(), 0.5f32.to_le_bytes()].concat();
            let item = parse_scrl(
                1,
                &[sub(b"DATA", &data[..length]), sub(b"EFID", [1, 2, 3])],
                &None,
            );
            assert_eq!((item.common.value, item.common.weight), (0, 0.0));
            let ItemKind::Scroll { magic_effects } = item.kind else {
                panic!("expected scroll")
            };
            assert!(magic_effects.is_empty());
        }
    }

    /// #5076 — the ALCH/INGR EFID arms route through the same game gate
    /// as the SPEL/ENCH accumulator: Oblivion's 4-char effect code skips
    /// the remap even with masters (its ASCII high byte would read as an
    /// out-of-range mod index), while every other game's FormID EFID
    /// keeps the `parse_spel_efid_is_remapped` contract.
    #[test]
    fn oblivion_alch_and_ingr_efid_codes_skip_the_remap() {
        let remap = Some(FormIdRemap::regular(2, vec![0]));
        let code = u32::from_le_bytes(*b"FIDG");

        let alch = parse_alch(0x1, &[sub(b"EFID", b"FIDG")], GameKind::Oblivion, &remap);
        let ItemKind::Aid { magic_effects, .. } = alch.kind else {
            panic!("ALCH is an Aid")
        };
        assert_eq!(magic_effects, vec![code], "the code is verbatim, not a FormID");

        let ingr = parse_ingr(0x2, &[sub(b"EFID", b"FIDG")], GameKind::Oblivion, &remap);
        let ItemKind::Ingredient { magic_effects } = ingr.kind else {
            panic!("INGR is an Ingredient")
        };
        assert_eq!(magic_effects, vec![code], "the code is verbatim, not a FormID");

        // The gate is per game, not global: a self-referencing FormID
        // EFID remaps onto the plugin's own global slot on Skyrim and
        // stays verbatim on Oblivion.
        let self_ref = 0x0100_7777u32.to_le_bytes();
        let alch = parse_alch(0x3, &[sub(b"EFID", self_ref)], GameKind::Skyrim, &remap);
        let ItemKind::Aid { magic_effects, .. } = alch.kind else {
            panic!("ALCH is an Aid")
        };
        assert_eq!(magic_effects, vec![0x0200_7777]);
        let alch = parse_alch(0x4, &[sub(b"EFID", self_ref)], GameKind::Oblivion, &remap);
        let ItemKind::Aid { magic_effects, .. } = alch.kind else {
            panic!("ALCH is an Aid")
        };
        assert_eq!(magic_effects, vec![0x0100_7777]);
    }

    fn build_data_weap(value: u32, weight: f32, damage: u16, clip: u8) -> Vec<u8> {
        let mut d = Vec::new();
        d.extend_from_slice(&value.to_le_bytes());
        d.extend_from_slice(&0u32.to_le_bytes()); // health
        d.extend_from_slice(&weight.to_le_bytes());
        d.extend_from_slice(&damage.to_le_bytes());
        d.push(clip);
        d.push(0); // pad
        d
    }

    #[test]
    fn weap_extracts_common_and_kind_fields() {
        let subs = vec![
            sub(b"EDID", b"WeapTest\0"),
            sub(b"FULL", b"Test Pistol\0"),
            sub(b"MODL", b"meshes\\weapons\\pistol.nif\0"),
            sub(b"DATA", build_data_weap(250, 1.5, 12, 8)),
            sub(b"AMMO", 0xDEADBEEFu32.to_le_bytes()),
        ];
        let item = parse_weap(0x100, &subs, GameKind::Fallout3NV, &None);
        assert_eq!(item.form_id, 0x100);
        assert_eq!(item.common.editor_id, "WeapTest");
        assert_eq!(item.common.full_name, "Test Pistol");
        assert_eq!(item.common.model_path, "meshes\\weapons\\pistol.nif");
        assert_eq!(item.common.value, 250);
        assert!((item.common.weight - 1.5).abs() < 1e-6);
        match item.kind {
            ItemKind::Weapon {
                ammo_form,
                damage,
                clip_size,
                ..
            } => {
                assert_eq!(ammo_form, 0xDEADBEEF);
                assert_eq!(damage, 12);
                assert_eq!(clip_size, 8);
            }
            _ => panic!("expected Weapon kind"),
        }
    }

    /// FO3 / FNV `WEAP.DATA` carries `value(u32) health(u32)`; New Vegas's `Weap10mmPistol` authors 80.
    #[test]
    fn fo3nv_weapon_data_decodes_its_authored_health() {
        let mut d = Vec::new();
        d.extend_from_slice(&750u32.to_le_bytes());
        d.extend_from_slice(&80u32.to_le_bytes());
        d.extend_from_slice(&1.5f32.to_le_bytes());
        d.extend_from_slice(&10u16.to_le_bytes());
        d.push(12);
        let item = parse_weap(0x0000_434F, &[sub(b"DATA", d)], GameKind::Fallout3NV, &None);
        let ItemKind::Weapon { health, .. } = item.kind else { panic!("expected Weapon kind") };
        assert_eq!(health, 80);
    }

    /// FO3 / FNV author a weapon's ammunition under `NAM0` (an AMMO, or the form list of the ammo it takes —
    /// `Weap10mmPistol` names `AmmoList10mm`), not under the `AMMO` tag the first decoder looked for.
    #[test]
    fn a_fallout_weapons_nam0_is_its_ammo_form() {
        let subs = vec![sub(b"EDID", b"Weap10mmPistol\0"), sub(b"DATA", build_data_weap(250, 1.5, 12, 8)), sub(b"NAM0", 0x0015_37E6u32.to_le_bytes())];
        let item = parse_weap(0x434F, &subs, GameKind::Fallout3NV, &None);
        let ItemKind::Weapon { ammo_form, .. } = item.kind else { panic!("expected Weapon kind") };
        assert_eq!(ammo_form, 0x0015_37E6);
        // Another game's NAM0 is not an ammunition reference.
        let skyrim = parse_weap(0x434F, &subs, GameKind::Skyrim, &None);
        let ItemKind::Weapon { ammo_form, .. } = skyrim.kind else { panic!("expected Weapon kind") };
        assert_eq!(ammo_form, 0);
    }

    /// M65 (SNK-DET-016) — FO3/FNV `VNAM` is the weapon's sound level (xEdit `wbSoundLevelEnum`:
    /// 0 Loud, 1 Normal, 2 Silent); another game's `VNAM` is not read, nor is an unknown value.
    #[test]
    fn a_fallout_weapons_vnam_is_its_sound_level() {
        let level = |game, value: u32| {
            let subs = vec![sub(b"DATA", build_data_weap(250, 1.5, 12, 8)), sub(b"VNAM", value.to_le_bytes())];
            let ItemKind::Weapon { sound_level, .. } = parse_weap(0x434F, &subs, game, &None).kind else {
                panic!("expected Weapon kind")
            };
            sound_level
        };
        assert_eq!(level(GameKind::Fallout3NV, 0), Some(WeaponSoundLevel::Loud));
        assert_eq!(level(GameKind::Fallout3NV, 1), Some(WeaponSoundLevel::Normal));
        assert_eq!(level(GameKind::Fallout3NV, 2), Some(WeaponSoundLevel::Silent));
        assert_eq!(level(GameKind::Fallout3NV, 7), None);
        assert_eq!(level(GameKind::Skyrim, 0), None);
    }

    /// #3724 (ESM-2026-08-30-D2-03) — the issue's own worked case: a
    /// 13-byte FO3/FNV `WEAP DATA` (real layout is 15 bytes) truncates
    /// inside the trailing `damage(u16)` field, leaving exactly 1 byte for
    /// it. Pre-fix, `damage`'s `u16_or_default` failed and left the cursor
    /// unmoved, so the immediately following `clip_size = u8_or_default()`
    /// silently consumed that stray byte instead of also defaulting —
    /// neither field's value came from where its name says it should.
    /// Post-fix the whole arm is gated on the full 15-byte width, so a
    /// 13-byte record decodes to every field at its zero default instead.
    #[test]
    fn truncated_fo3nv_weap_data_does_not_field_shift() {
        let mut data = Vec::new();
        data.extend_from_slice(&250u32.to_le_bytes()); // value
        data.extend_from_slice(&0u32.to_le_bytes()); // health
        data.extend_from_slice(&1.5f32.to_le_bytes()); // weight
        data.push(0x2A); // one stray byte of what would be `damage`
        assert_eq!(
            data.len(),
            13,
            "test fixture must match the issue's worked case exactly"
        );

        let item = parse_weap(0x100, &[sub(b"DATA", &data)], GameKind::Fallout3NV, &None);
        assert_eq!(
            item.common.value, 0,
            "a short record must not partially decode"
        );
        assert_eq!(item.common.weight, 0.0);
        match item.kind {
            ItemKind::Weapon {
                damage, clip_size, ..
            } => {
                assert_eq!(damage, 0, "damage must default, not read a truncated field");
                assert_eq!(
                    clip_size, 0,
                    "clip_size must default, not consume damage's stray byte (0x2A)"
                );
            }
            _ => panic!("expected Weapon kind"),
        }
    }

    /// FO3/FNV DNAM offset 104 is the weapon's skill (xEdit `Skill`, an actor-value `i32`): 38 on a
    /// melee weapon, and no skill at all on a record too short to carry it or a negative value.
    #[test]
    fn fallout_dnam_decodes_the_weapon_skill() {
        let parse = |dnam: &[u8]| match parse_weap(0x100, &[sub(b"DNAM", dnam)], GameKind::Fallout3NV, &None).kind {
            ItemKind::Weapon { skill_actor_value, .. } => skill_actor_value,
            _ => panic!("expected Weapon kind"),
        };
        let mut dnam = vec![0u8; 136];
        dnam[104..108].copy_from_slice(&38i32.to_le_bytes());
        assert_eq!(parse(&dnam), Some(38));
        assert_eq!(parse(&dnam[..107]), None, "too short");
        dnam[104..108].copy_from_slice(&(-1i32).to_le_bytes());
        assert_eq!(parse(&dnam), None, "no skill");
        // `ETYP` is the equip type, an enum on these games: it must not read as the skill.
        dnam[104..108].copy_from_slice(&38i32.to_le_bytes());
        let both = [sub(b"ETYP", 3i32.to_le_bytes()), sub(b"DNAM", &dnam)];
        let ItemKind::Weapon { equip_type, skill_actor_value, .. } =
            parse_weap(0x100, &both, GameKind::Fallout3NV, &None).kind
        else {
            panic!("expected Weapon kind");
        };
        assert_eq!((equip_type, skill_actor_value), (3, Some(38)));
        // Another game's DNAM has another layout: the same bytes mean nothing there.
        dnam[104..108].copy_from_slice(&38i32.to_le_bytes());
        dnam[76..80].copy_from_slice(&(-1i32).to_le_bytes());
        let skyrim = parse_weap(0x100, &[sub(b"DNAM", &dnam)], GameKind::Skyrim, &None);
        assert!(matches!(skyrim.kind, ItemKind::Weapon { skill_actor_value: None, .. }));
    }

    /// #8142 — FNV DNAM offset 92 is Reload Time (seconds) and offset 168 is Strength Requirement (`u32`).
    /// FO3's shorter DNAM carries neither: both stay at their zero defaults.
    #[test]
    fn fnv_dnam_decodes_reload_time_and_strength_requirement() {
        let mut dnam = vec![0u8; 204];
        dnam[92..96].copy_from_slice(&1.3f32.to_le_bytes()); // WeapNV9mmPistol-style reload time
        dnam[168..172].copy_from_slice(&5u32.to_le_bytes());
        let ItemKind::Weapon { reload_time, strength_req, .. } =
            parse_weap(0x100, &[sub(b"DNAM", &dnam)], GameKind::Fallout3NV, &None).kind
        else {
            panic!("expected Weapon kind");
        };
        assert!((reload_time - 1.3).abs() < 1e-6);
        assert_eq!(strength_req, 5);
        // A 136-byte FO3 DNAM carries Reload Time (offset 92) but stops before the FNV requirement tail.
        let short = &dnam[..136];
        let ItemKind::Weapon { reload_time, strength_req, .. } =
            parse_weap(0x100, &[sub(b"DNAM", short)], GameKind::Fallout3NV, &None).kind
        else {
            panic!("expected Weapon kind");
        };
        assert!((reload_time - 1.3).abs() < 1e-6);
        assert_eq!(strength_req, 0);
        // A short FNV payload leaves Reload Time at its default too.
        let short = &dnam[..95];
        let ItemKind::Weapon { reload_time, .. } =
            parse_weap(0x100, &[sub(b"DNAM", short)], GameKind::Fallout3NV, &None).kind
        else {
            panic!("expected Weapon kind");
        };
        assert_eq!(reload_time, 0.0);
    }

    /// #6350 / #6449 — the FO3/FNV DNAM slots the VATS model consumes: base
    /// to-hit (a `u8`) at offset 40, regular AP cost at offset 68. Sight FOV
    /// at offset 28 (65.0 here, the vanilla 10mm's) must NOT leak into the
    /// to-hit chance. Fixture values are the measured `Weap10mmPistol` triple
    /// (15 % to-hit / 17 AP / 65 FOV); the blob mirrors the vanilla 136-byte
    /// FO3 DNAM shape.
    #[test]
    fn fallout_dnam_decodes_base_to_hit_and_ap_cost() {
        let mut dnam = vec![0u8; 136];
        dnam[0] = 3; // anim type
        dnam[16..20].copy_from_slice(&0.5f32.to_le_bytes()); // min spread
        dnam[28..32].copy_from_slice(&65.0f32.to_le_bytes()); // sight FOV
        dnam[40] = 15; // base VATS to-hit
        dnam[68..72].copy_from_slice(&17.0f32.to_le_bytes()); // AP cost
        let subs = vec![
            sub(b"EDID", b"Weap10mmPistol\0"),
            sub(b"DATA", build_data_weap(100, 2.0, 17, 12)),
            sub(b"DNAM", &dnam),
        ];
        match parse_weap(0x1002, &subs, GameKind::Fallout3NV, &None).kind {
            ItemKind::Weapon {
                ap_cost,
                vats_base_to_hit,
                min_spread,
                ..
            } => {
                assert_eq!(ap_cost, 17.0, "standard AP cost is DNAM offset 68");
                assert_eq!(vats_base_to_hit, 15.0, "base VATS to-hit is the u8 at DNAM offset 40, not the sight FOV at 28");
                assert_eq!(min_spread, 0.5);
            }
            _ => panic!("expected Weapon kind"),
        }
        // A short DNAM (the 120/124/196/204-byte classes, or a mod's
        // truncated blob) must decode what it carries and default the
        // rest — never fail the record.
        let mut d40 = vec![0u8; 41]; // reaches offset 40, not 68
        d40[40] = 45;
        let subs = vec![sub(b"EDID", b"ShortDnam\0"), sub(b"DNAM", &d40)];
        match parse_weap(0x1003, &subs, GameKind::Fallout3NV, &None).kind {
            ItemKind::Weapon {
                ap_cost,
                vats_base_to_hit,
                ..
            } => {
                assert_eq!(vats_base_to_hit, 45.0);
                assert_eq!(ap_cost, 0.0, "offset 68 past the payload defaults");
            }
            _ => panic!("expected Weapon kind"),
        }
    }

    /// VATS-PLAY-008 / -010 - the attack group, fire-mode flags and timing inputs `DNAM` carries. The values are
    /// the vanilla Minigun's shape: AttackSpin, Automatic, Long Burst, 20 shots a second.
    #[test]
    fn fallout_dnam_decodes_the_attack_animation_and_fire_mode() {
        let mut dnam = vec![0u8; 136];
        dnam[0] = 8;
        dnam[4..8].copy_from_slice(&1.25f32.to_le_bytes()); // animation multiplier
        dnam[12] = 0x02; // Flags 1: Is Automatic
        dnam[41] = 80; // AttackSpin
        dnam[56..60].copy_from_slice(&0x800u32.to_le_bytes()); // Flags 2: Long Burst
        dnam[60..64].copy_from_slice(&0.5f32.to_le_bytes()); // attack multiplier
        dnam[88..92].copy_from_slice(&20.0f32.to_le_bytes()); // shots a second
        let attack = |dnam: &[u8], game| {
            let subs = vec![sub(b"EDID", b"WeapMinigun\0"), sub(b"DNAM", dnam)];
            match parse_weap(0x1004, &subs, game, &None).kind {
                ItemKind::Weapon { attack, .. } => attack,
                _ => panic!("expected Weapon kind"),
            }
        };
        let expected = WeaponAttack {
            animation: 80,
            automatic: true,
            long_burst: true,
            animation_mult: 1.25,
            attack_mult: 0.5,
            shots_per_sec: 20.0,
        };
        assert_eq!(attack(&dnam, GameKind::Fallout3NV), Some(expected));
        // A record that stops before offset 41 names no group.
        let short = attack(&dnam[..40], GameKind::Fallout3NV).expect("FO3 / FNV DNAM");
        assert_eq!(
            (short.animation, short.automatic, short.long_burst),
            (WeaponAttack::DEFAULT_ANIMATION, true, false)
        );
        assert_eq!(attack(&dnam, GameKind::Skyrim), None);
    }

    /// #3324/#6350/#6450 — FNV authors the melee VATS special-attack block in
    /// its own `VATS` sub-record. The bytes below are the verbatim payload of vanilla
    /// `WeapKnifeCombatCass` (`FalloutNV.esm`), which the census reported as
    /// `effect=00000000 @4=50.00 @8=0.70 @12=14.00 @16=1`.
    ///
    /// Offset 12 is the special attack's AP (`special_attack_ap`), NOT the
    /// weapon's regular cost — that is `DNAM@68` (wiki-pinned; Cass's knife
    /// itself charges 17, not 14). The unit fixture carries no DNAM, so
    /// `ap_cost` stays 0.0 here and the special-attack AP decodes separately.
    #[test]
    fn fnv_weap_vats_decodes_the_override_block() {
        let mut vats = Vec::new();
        vats.extend_from_slice(&0u32.to_le_bytes()); // 0: no VATS effect
        vats.extend_from_slice(&50.0f32.to_le_bytes()); // 4: required skill
        vats.extend_from_slice(&0.7f32.to_le_bytes()); // 8: damage mult
        vats.extend_from_slice(&14.0f32.to_le_bytes()); // 12: AP override
        vats.extend_from_slice(&[1, 0, 0, 0]); // 16: silence + 3 pad
        assert_eq!(vats.len(), 20, "vanilla VATS payload is 20 bytes");

        let subs = vec![
            sub(b"EDID", b"WeapKnifeCombatCass\0"),
            sub(b"DATA", build_data_weap(100, 1.0, 9, 0)),
            sub(b"VATS", &vats),
        ];
        let item = parse_weap(0x1000, &subs, GameKind::Fallout3NV, &None);
        match item.kind {
            ItemKind::Weapon { ap_cost, vats, .. } => {
                // No DNAM in this fixture: the standard cost stays at its
                // default and the special-attack AP must NOT leak into it (#6450).
                assert_eq!(ap_cost, 0.0);
                let vats = vats.expect("FNV WEAP with a VATS sub-record must decode it");
                assert_eq!(vats.effect_form, 0);
                assert_eq!(vats.required_skill, 50.0);
                assert!((vats.damage_mult - 0.7).abs() < 1e-6);
                assert_eq!(vats.special_attack_ap, 14.0);
                assert_eq!(vats.silence_level, 1);
            }
            _ => panic!("expected Weapon kind"),
        }
    }

    /// Three vanilla FNV payloads are 16 bytes and stop before the silence
    /// byte. They must still yield their special-attack AP rather than being
    /// rejected or over-read.
    #[test]
    fn fnv_weap_vats_accepts_the_short_sixteen_byte_payload() {
        let mut vats = Vec::new();
        vats.extend_from_slice(&0u32.to_le_bytes());
        vats.extend_from_slice(&0.0f32.to_le_bytes());
        vats.extend_from_slice(&1.0f32.to_le_bytes());
        vats.extend_from_slice(&48.0f32.to_le_bytes());
        assert_eq!(vats.len(), 16);

        let subs = vec![sub(b"EDID", b"ShortVats\0"), sub(b"VATS", &vats)];
        match parse_weap(0x1001, &subs, GameKind::Fallout3NV, &None).kind {
            ItemKind::Weapon { ap_cost, vats, .. } => {
                assert_eq!(ap_cost, 0.0, "the regular cost comes from DNAM, not the special attack");
                let vats = vats.expect("short payload still decodes");
                assert_eq!(vats.special_attack_ap, 48.0);
                assert_eq!(vats.silence_level, 0);
            }
            _ => panic!("expected Weapon kind"),
        }
    }

    /// The arm is gated to the Fallout3NV kind. FO4 folds AP cost back into
    /// `DNAM` offset 112 and must not be re-read from a stray `VATS`, and
    /// `Fallout3.esm` authors no `VATS` at all (160 `WEAP`, zero `VATS`) —
    /// so a `VATS` on any other game is not FNV data.
    #[test]
    fn weap_vats_is_not_read_outside_the_fallout_legacy_gate() {
        let mut vats = vec![0u8; 20];
        vats[12..16].copy_from_slice(&48.0f32.to_le_bytes());
        for game in [GameKind::Fallout4, GameKind::Skyrim, GameKind::Oblivion] {
            let subs = vec![sub(b"EDID", b"NotFnv\0"), sub(b"VATS", &vats)];
            match parse_weap(0x1002, &subs, game, &None).kind {
                ItemKind::Weapon { ap_cost, vats, .. } => {
                    assert_eq!(ap_cost, 0.0, "{game:?} must not read VATS");
                    assert!(vats.is_none(), "{game:?} must not populate WeaponVats");
                }
                _ => panic!("expected Weapon kind"),
            }
        }
    }

    /// Regression for #1342 / D2-01 — DNAM offset 16 must be read as f32
    /// (Min Spread), not u32 (pre-fix `ap_cost` mislabel). The mislabel was
    /// confirmed by inspecting the Varmint Rifle's raw DNAM: the 4 bytes at
    /// offset 16 are a float (~0.024), not an integer. A u32 read would
    /// produce ~3.16 billion, which the struct's `ap_cost` would silently
    /// accept. Verified by seeding a known float and asserting round-trip.
    #[test]
    fn fnv_weap_dnam_reads_min_spread_as_f32_not_u32() {
        let known_min_spread: f32 = 0.024; // typical Varmint Rifle value
        let mut dnam = vec![0u8; 36]; // anim_type + 15 pad + f32 + f32 + tail
        dnam[0] = 2u8; // anim_type = rifle
        dnam[16..20].copy_from_slice(&known_min_spread.to_le_bytes());
        // offset 20: put a sentinel so we'd notice if it were consumed as min_spread
        dnam[20..24].copy_from_slice(&1234.5f32.to_le_bytes());

        let subs = vec![
            sub(b"EDID", b"VarminRifle\0"),
            sub(b"DATA", build_data_weap(100, 5.5, 18, 5)),
            sub(b"DNAM", &dnam),
        ];
        let item = parse_weap(0x14DCE, &subs, GameKind::Fallout3NV, &None);
        match item.kind {
            ItemKind::Weapon {
                anim_type,
                min_spread,
                ..
            } => {
                assert_eq!(anim_type, 2, "anim_type should round-trip from byte 0");
                assert!(
                    (min_spread - known_min_spread).abs() < 1e-6,
                    "offset 16 must be read as f32 Min Spread; pre-fix u32 read \
                     would give ~3.16 billion, got {min_spread}"
                );
            }
            _ => panic!("expected Weapon kind"),
        }
    }

    /// FO3's DNAM is 4 bytes — AR then flags, no DT.
    #[test]
    fn fo3_armo_dnam_is_damage_resistance_only() {
        let mut dnam = Vec::new();
        dnam.extend_from_slice(&4000i16.to_le_bytes());
        dnam.extend_from_slice(&0u16.to_le_bytes());
        let subs = vec![sub(b"EDID", b"PowerArmor\0"), sub(b"DNAM", &dnam)];
        match parse_armo(0x201, &subs, GameKind::Fallout3NV, &None).kind {
            ItemKind::Armor { dt, dr, .. } => {
                assert_eq!(dr, 40);
                assert_eq!(dt, 0.0);
            }
            _ => panic!("expected Armor kind"),
        }
    }

    #[test]
    fn armo_extracts_dt_and_biped_flags() {
        let mut bmdt = Vec::new();
        bmdt.extend_from_slice(&0x00000004u32.to_le_bytes()); // biped (Hair flag for example)
        bmdt.extend_from_slice(&0u32.to_le_bytes()); // general flags
        let mut data = Vec::new();
        data.extend_from_slice(&500u32.to_le_bytes()); // value
        data.extend_from_slice(&100u32.to_le_bytes()); // health
        data.extend_from_slice(&5.0f32.to_le_bytes()); // weight
        // FNV DNAM: AR (DR × 100, s16), 2 unused, DT (f32), flags, 2 unused.
        let mut dnam = Vec::new();
        dnam.extend_from_slice(&3000i16.to_le_bytes());
        dnam.extend_from_slice(&[0, 0]);
        dnam.extend_from_slice(&15.5f32.to_le_bytes());
        dnam.extend_from_slice(&[0, 0, 0, 0]);

        let subs = vec![
            sub(b"EDID", b"ArmorTest\0"),
            sub(b"BMDT", &bmdt),
            sub(b"DATA", &data),
            sub(b"DNAM", &dnam),
        ];
        let item = parse_armo(0x200, &subs, GameKind::Fallout3NV, &None);
        match item.kind {
            ItemKind::Armor {
                biped_flags,
                dt,
                dr,
                health,
                armor_rating_x100,
                armor_type,
                ..
            } => {
                assert_eq!(biped_flags, 0x00000004);
                assert!((dt - 15.5).abs() < 1e-6);
                assert_eq!(dr, 30);
                assert_eq!(health, 100);
                assert_eq!(armor_rating_x100, 0);
                assert_eq!(armor_type, None);
            }
            _ => panic!("expected Armor kind"),
        }
    }

    #[test]
    fn misc_extracts_value_and_weight() {
        let mut data = Vec::new();
        data.extend_from_slice(&15u32.to_le_bytes());
        data.extend_from_slice(&0.25f32.to_le_bytes());
        let subs = vec![sub(b"EDID", b"M\0"), sub(b"DATA", &data)];
        let item = parse_misc(0x300, &subs, GameKind::Fallout3NV, &None);
        assert_eq!(item.common.value, 15);
        assert!((item.common.weight - 0.25).abs() < 1e-6);
        assert!(matches!(item.kind, ItemKind::Misc));
    }

    #[test]
    fn fallout_component_misc_is_junk_but_legacy_misc_stays_misc() {
        let mut component = Vec::new();
        component.extend_from_slice(&0x1234_5678u32.to_le_bytes());
        component.extend_from_slice(&2u32.to_le_bytes());
        let subs = vec![sub(b"CVPA", &component)];

        let fallout4 = parse_misc(0x301, &subs, GameKind::Fallout4, &None);
        assert!(matches!(&fallout4.kind, ItemKind::Junk));
        assert_eq!(fallout4.kind.label(), "MISC");
        assert!(matches!(
            parse_misc(0x301, &subs, GameKind::Fallout76, &None).kind,
            ItemKind::Junk
        ));
        assert!(matches!(
            parse_misc(0x301, &subs, GameKind::Fallout3NV, &None).kind,
            ItemKind::Misc
        ));
    }

    #[test]
    fn omod_lnam_resolves_the_loose_mod_inventory_item() {
        let subs = vec![sub(b"LNAM", 0x0100_1234u32.to_le_bytes())];
        let remap = Some(FormIdRemap::regular(2, vec![0]));

        assert_eq!(parse_omod(&subs, GameKind::Fallout4, &remap).loose_item, 0x0200_1234);
        assert_eq!(parse_omod(&[], GameKind::Fallout4, &remap).loose_item, 0);
    }

    /// An `OMOD` names the item class it fits, the slot it fills and the keywords an item must carry (xEdit
    /// `wbRecord(OMOD)`); the form IDs follow the load order like every other reference.
    #[test]
    fn omod_data_names_the_item_class_the_attach_point_and_the_association_keywords() {
        let mut data = vec![0u8; 24];
        data[10..14].copy_from_slice(b"WEAP");
        data[16..20].copy_from_slice(&0x0100_0AAAu32.to_le_bytes());
        let mut keywords = Vec::new();
        keywords.extend_from_slice(&0x0100_0001u32.to_le_bytes());
        keywords.extend_from_slice(&0x0100_0002u32.to_le_bytes());
        let subs = vec![
            sub(b"EDID", b"mod_Test\0"),
            sub(b"DATA", data),
            sub(b"MNAM", keywords),
            sub(b"LNAM", 0x0100_0BBBu32.to_le_bytes()),
        ];
        let remap = Some(FormIdRemap::regular(2, vec![0]));
        let omod = parse_omod(&subs, GameKind::Fallout4, &remap);
        assert_eq!(omod.editor_id, "mod_Test");
        assert_eq!(&omod.form_type, b"WEAP");
        assert_eq!(omod.attach_point, 0x0200_0AAA);
        assert_eq!(omod.target_keywords, vec![0x0200_0001, 0x0200_0002]);
        assert_eq!(omod.loose_item, 0x0200_0BBB);
        let bare = parse_omod(&[sub(b"EDID", b"mod_Bare\0")], GameKind::Fallout4, &remap);
        assert_eq!((bare.form_type, bare.attach_point, bare.loose_item), ([0; 4], 0, 0));
        assert!(bare.target_keywords.is_empty());
    }

    /// The attach parent slots a mod opens and the keywords it adds or removes follow the fixed head, in the order
    /// xEdit gives (`wbRecord(OMOD)`): slots, items, includes, then 24-byte property rows.
    #[test]
    fn omod_data_reads_the_slots_it_opens_and_the_keywords_it_adds_and_removes() {
        let mut data = vec![0u8; 20];
        data[0..4].copy_from_slice(&1u32.to_le_bytes()); // one include
        data[4..8].copy_from_slice(&3u32.to_le_bytes()); // three properties
        data[10..14].copy_from_slice(b"ARMO");
        data[16..20].copy_from_slice(&0x0100_0AAAu32.to_le_bytes());
        data.extend_from_slice(&1u32.to_le_bytes()); // one parent slot
        data.extend_from_slice(&0x0100_0C01u32.to_le_bytes());
        data.extend_from_slice(&0u32.to_le_bytes()); // no items
        data.extend_from_slice(&[0u8; 7]); // the include
        let row = |value_type: u8, function: u8, property: u16, value: u32| {
            let mut row = vec![0u8; 24];
            row[0] = value_type;
            row[4] = function;
            row[8..10].copy_from_slice(&property.to_le_bytes());
            row[12..16].copy_from_slice(&value.to_le_bytes());
            row
        };
        data.extend(row(4, 2, 3, 0x0100_0D01)); // armor Keywords ADD
        data.extend(row(4, 1, 31, 0x0100_0D02)); // weapon Keywords REM
        data.extend(row(1, 0, 3, 0x3f80_0000)); // a float property: not a keyword edit
        let remap = Some(FormIdRemap::regular(2, vec![0]));
        let omod = parse_omod(&[sub(b"DATA", data.clone())], GameKind::Fallout4, &remap);
        assert_eq!(omod.attach_parent_slots, vec![0x0200_0C01]);
        assert_eq!(omod.added_keywords, vec![0x0200_0D01]);
        assert_eq!(omod.removed_keywords, vec![0x0200_0D02]);
        // A body whose arrays do not add up to its length is misread, so it invents nothing.
        data.push(0);
        let ragged = parse_omod(&[sub(b"DATA", data)], GameKind::Fallout4, &remap);
        assert!(ragged.attach_parent_slots.is_empty() && ragged.added_keywords.is_empty());
        assert_eq!(ragged.attach_point, 0x0200_0AAA, "the fixed head is still read");
    }

    /// #7873 — Starfield puts a class name where Fallout 4 puts the form-type signature, so the attach point's offset
    /// moves with the name. Read at the Fallout 4 offsets, the attach point was four characters of the name.
    #[test]
    fn starfield_omod_data_reads_the_class_name_and_the_attach_point_after_it() {
        let body = |name: &[u8]| {
            let mut data = vec![0u8; 10];
            data.extend_from_slice(&(name.len() as u32).to_le_bytes());
            data.extend_from_slice(name);
            data.extend_from_slice(&[1, 0]); // max rank, level tier offset
            data.extend_from_slice(&0x0100_0AAAu32.to_le_bytes());
            data.extend_from_slice(&1u32.to_le_bytes()); // one parent slot
            data.extend_from_slice(&0x0100_0C01u32.to_le_bytes());
            data.extend_from_slice(&0u32.to_le_bytes());
            data
        };
        let remap = Some(FormIdRemap::regular(2, vec![0]));
        let parse = |data: Vec<u8>| parse_omod(&[sub(b"DATA", data)], GameKind::Starfield, &remap);
        for (name, class) in [
            (&b"TESObjectWEAP_InstanceData\0"[..], b"WEAP"),
            (b"TESObjectARMOR_InstanceData\0", b"ARMO"),
            (b"TESNPC_InstanceData\0", b"NPC_"),
            (b" NONE\0", b"NONE"),
            (b"Spaceship_InstanceData\0", &[0; 4]),
        ] {
            let omod = parse(body(name));
            assert_eq!((&omod.form_type, omod.attach_point), (class, 0x0200_0AAA), "{}", String::from_utf8_lossy(name));
            assert!(omod.attach_parent_slots.is_empty(), "the tail is not read");
        }
        // Cut inside the attach point: neither field is half read.
        let mut short = body(b"TESObjectWEAP_InstanceData\0");
        short.truncate(10 + 4 + 27 + 2 + 3);
        let omod = parse(short);
        assert_eq!((omod.form_type, omod.attach_point), ([0; 4], 0));
    }

    /// A weapon's `Attack Damage` (property 28) and an armor's `Weight` (property 4): float MUL+ADD rows with
    /// Value 2 = 0 sum their Value 1, and any other row on the property leaves the whole modification unmodelled.
    /// The ids mean something else on the other item class, so they are not read there.
    #[test]
    fn omod_summed_properties_take_modelled_rows_and_decline_the_rest() {
        let omod_of = |class: &[u8; 4], rows: &[(u8, u8, u16, f32, f32)]| {
            let mut data = vec![0u8; 24];
            data[4..8].copy_from_slice(&(rows.len() as u32).to_le_bytes());
            data[10..14].copy_from_slice(class);
            data.extend_from_slice(&0u32.to_le_bytes()); // no items
            for &(value_type, function, property, one, two) in rows {
                let mut row = vec![0u8; 24];
                row[0] = value_type;
                row[4] = function;
                row[8..10].copy_from_slice(&property.to_le_bytes());
                row[12..16].copy_from_slice(&one.to_le_bytes());
                row[16..20].copy_from_slice(&two.to_le_bytes());
                data.extend(row);
            }
            let omod = parse_omod(&[sub(b"DATA", data)], GameKind::Fallout4, &None);
            (omod.attack_damage, omod.armor_weight)
        };
        // 1 = float, function 1 = MUL+ADD, 2 = ADD, 0 = SET.
        use SummedEdit::{Multiply, None as Untouched, Unmodeled};
        let damage = |rows: &[(u8, u8, u16, f32, f32)]| omod_of(b"WEAP", rows).0;
        assert_eq!(damage(&[]), Untouched);
        assert_eq!(damage(&[(1, 1, 28, 0.25, 0.0)]), Multiply(0.25));
        assert_eq!(damage(&[(1, 1, 28, 0.25, 0.0), (1, 1, 28, -0.1, 0.0)]), Multiply(0.25 - 0.1));
        assert_eq!(damage(&[(1, 1, 28, 0.25, 0.0), (1, 1, 30, 0.5, 0.0)]), Multiply(0.25), "another property is not damage");
        assert_eq!(damage(&[(1, 1, 28, 0.25, 0.0), (1, 2, 28, 3.0, 0.0)]), Unmodeled, "an ADD row");
        assert_eq!(damage(&[(1, 0, 28, 3.0, 0.0)]), Unmodeled, "a SET row");
        assert_eq!(damage(&[(1, 1, 28, 0.25, 0.2)]), Unmodeled, "a nonzero Value 2");
        assert_eq!(damage(&[(0, 1, 28, 0.0, 0.0)]), Unmodeled, "an integer row");
        assert_eq!(omod_of(b"ARMO", &[(1, 1, 28, 0.25, 0.0)]), (Untouched, Untouched), "armor has no weapon damage");
        assert_eq!(omod_of(b"ARMO", &[(1, 1, 4, -0.4, 0.0), (1, 1, 5, 0.1, 0.0)]), (Untouched, Multiply(-0.4)));
        assert_eq!(omod_of(b"ARMO", &[(1, 2, 4, 1.0, 0.0)]).1, Unmodeled, "an ADD row");
        assert_eq!(omod_of(b"WEAP", &[(1, 1, 4, -0.4, 0.0)]).1, Untouched, "property 4 is not a weapon's weight");
    }

    #[test]
    fn cmpo_mnam_names_the_scrap_item_a_component_is_held_as() {
        let subs = vec![sub(b"EDID", b"c_Steel\0"), sub(b"MNAM", 0x0100_31A4u32.to_le_bytes())];
        let remap = Some(FormIdRemap::regular(2, vec![0]));
        assert_eq!(parse_cmpo(&subs, &remap).scrap_item, 0x0200_31A4);
        assert_eq!(parse_cmpo(&[sub(b"EDID", b"c_Steel\0")], &remap).scrap_item, 0, "no MNAM, no scrap item");
        assert_eq!(parse_cmpo(&[sub(b"MNAM", [0u8; 4])], &remap).scrap_item, 0, "a NULL stays NULL");
    }

    /// A component's `DATA` is its own value (Cloth 4, not its scrap item's 1), kept beside the scrap item and read
    /// as 0 when absent or short (#7761).
    #[test]
    fn cmpo_data_is_the_components_own_value() {
        let remap = None;
        let subs = vec![sub(b"MNAM", 0x0001_5000u32.to_le_bytes()), sub(b"DATA", 4u32.to_le_bytes())];
        assert_eq!(parse_cmpo(&subs, &remap), ComponentRecord { scrap_item: 0x0001_5000, value: 4 });
        assert_eq!(parse_cmpo(&[sub(b"MNAM", 0x0001_5000u32.to_le_bytes())], &remap).value, 0, "no DATA");
        assert_eq!(parse_cmpo(&[sub(b"DATA", [4u8, 0])], &remap).value, 0, "a short DATA is not read");
    }

    // ── Fallout 4 item-schema regression guards (#2992–#2996) ──────────

    #[test]
    fn fo4_weap_dnam_decodes_packed_canonical_stats() {
        // Ammo10mm / 10mm Pistol anchors from Fallout4.esm. The packed
        // structure deliberately places floats and integers unaligned.
        let mut dnam = vec![0u8; 132];
        dnam[0..4].copy_from_slice(&0x0001_F276u32.to_le_bytes()); // ammo
        dnam[4..8].copy_from_slice(&1.25f32.to_le_bytes()); // speed
        dnam[12..16].copy_from_slice(&64.0f32.to_le_bytes()); // reach
        dnam[40..44].copy_from_slice(&0x0000_1234u32.to_le_bytes()); // unverified slot
        dnam[52..54].copy_from_slice(&12u16.to_le_bytes()); // capacity
        dnam[54] = 9; // Gun
        dnam[59..63].copy_from_slice(&3.0f32.to_le_bytes()); // weight
        dnam[63..67].copy_from_slice(&45u32.to_le_bytes()); // value
        dnam[67..69].copy_from_slice(&18u16.to_le_bytes()); // base damage
        dnam[112..116].copy_from_slice(&28.0f32.to_le_bytes()); // AP cost

        let item = parse_weap(
            0x0000_1234,
            &[sub(b"DNAM", &dnam)],
            GameKind::Fallout4,
            &None,
        );
        assert_eq!(item.common.value, 45);
        assert!((item.common.weight - 3.0).abs() < 1e-6);
        match item.kind {
            ItemKind::Weapon {
                ammo_form,
                damage,
                clip_size,
                anim_type,
                ap_cost,
                skill_actor_value,
                reach,
                speed,
                ..
            } => {
                assert_eq!(ammo_form, 0x0001_F276);
                assert_eq!(damage, 18);
                assert_eq!(clip_size, 12);
                assert_eq!(anim_type, 9);
                assert!((ap_cost - 28.0).abs() < 1e-6);
                assert_eq!(skill_actor_value, None, "unverified FO4 Skill slot stays unencoded");
                assert!(
                    (speed - 1.25).abs() < 1e-6,
                    "speed at DNAM offset 4 (#3096)"
                );
                assert!(
                    (reach - 64.0).abs() < 1e-6,
                    "reach at DNAM offset 12 (#3096)"
                );
            }
            _ => panic!("expected Weapon kind"),
        }
    }

    #[test]
    fn fo4_armo_data_and_fnam_keep_field_order_and_units() {
        let mut data = Vec::new();
        data.extend_from_slice(&25u32.to_le_bytes());
        data.extend_from_slice(&5.0f32.to_le_bytes());
        data.extend_from_slice(&750u32.to_le_bytes());
        let fnam = 3u16.to_le_bytes();
        let item = parse_armo(
            0x0000_1234,
            &[sub(b"DATA", &data), sub(b"FNAM", fnam)],
            GameKind::Fallout4,
            &None,
        );
        assert_eq!(item.common.value, 25);
        assert!((item.common.weight - 5.0).abs() < 1e-6);
        match item.kind {
            ItemKind::Armor {
                health,
                armor_rating_x100,
                dt,
                dr,
                ..
            } => {
                assert_eq!(health, 750);
                assert_eq!(armor_rating_x100, 300);
                assert_eq!(dt, 0.0);
                assert_eq!(dr, 0);
            }
            _ => panic!("expected Armor kind"),
        }
    }

    #[test]
    fn fo4_ammo_uses_data_and_dnam_layouts() {
        let mut data = Vec::new();
        data.extend_from_slice(&200u32.to_le_bytes());
        data.extend_from_slice(&4.0f32.to_le_bytes());
        let mut dnam = Vec::new();
        dnam.extend_from_slice(&0x0000_C0DEu32.to_le_bytes());
        dnam.extend_from_slice(&[1, 0, 0, 0]);
        dnam.extend_from_slice(&99.0f32.to_le_bytes());
        dnam.extend_from_slice(&500u32.to_le_bytes());
        let item = parse_ammo(
            0x0000_1234,
            &[sub(b"DATA", &data), sub(b"DNAM", &dnam)],
            GameKind::Fallout4,
            &None,
        );
        assert_eq!(item.common.value, 200);
        assert!((item.common.weight - 4.0).abs() < 1e-6);
        match item.kind {
            ItemKind::Ammo {
                damage,
                projectile_form,
                health,
                ..
            } => {
                assert_eq!(damage, 0.0, "FO4 damage belongs to WEAP");
                assert_eq!(projectile_form, 0x0000_C0DE);
                assert_eq!(health, 500);
            }
            _ => panic!("expected Ammo kind"),
        }
    }

    #[test]
    fn fo4_book_data_is_value_then_weight() {
        let mut data = Vec::new();
        data.extend_from_slice(&125u32.to_le_bytes());
        data.extend_from_slice(&0.5f32.to_le_bytes());
        let item = parse_book(
            0x0000_1234,
            &[sub(b"DATA", &data)],
            GameKind::Fallout4,
            &None,
        );
        assert_eq!(item.common.value, 125);
        assert!((item.common.weight - 0.5).abs() < 1e-6);
        assert!(matches!(
            item.kind,
            ItemKind::Book {
                teaches_skill: 0,
                skill_bonus: 0,
                flags: 0,
                ..
            }
        ));
    }

    /// FO3 / FNV `BOOK.DATA` byte 1 is the skill index, not a bonus: Small Guns' index 9 names AVIF
    /// `0x4B9` (`AVSmallGuns`) and the base bonus is one point; the 0xFF sentinel is a plain book.
    #[test]
    fn fo3nv_book_data_maps_the_skill_index_to_its_avif_and_base_bonus() {
        // Real FalloutNV.esm `BookSkillGuns` (`0x0003403E`) DATA bytes: flags 0, skill 9, value 50, weight 2.0.
        let data = [0x00, 0x09, 0x32, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x40];
        let item = parse_book(0x0003_403E, &[sub(b"DATA", data)], GameKind::Fallout3NV, &None);
        assert_eq!(item.common.value, 50);
        assert!((item.common.weight - 2.0).abs() < 1e-6);
        match item.kind {
            ItemKind::Book { teaches_skill, skill_bonus, flags, .. } => {
                assert_eq!(teaches_skill, 0x4B9, "Small Guns AVIF");
                assert_eq!(skill_bonus, 1, "base skill point per book");
                assert_eq!(flags, 0);
            }
            other => panic!("expected Book kind, got {other:?}"),
        }

        let plain = [0x00, 0xFF, 0x01, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x40];
        let item = parse_book(0x000C_5634, &[sub(b"DATA", plain)], GameKind::Fallout3NV, &None);
        match item.kind {
            ItemKind::Book { teaches_skill, skill_bonus, .. } => {
                assert_eq!((teaches_skill, skill_bonus), (0, 0), "0xFF teaches no skill");
            }
            other => panic!("expected Book kind, got {other:?}"),
        }
    }

    /// #3716 (ESM-2026-08-30-D2-01) — a real Skyrim BOOK DATA payload
    /// (skill book `0x0010FD60` from the mounted `Skyrim.esm`, independently
    /// re-verified against the raw record bytes): flags=4, skill_type=0,
    /// teaches=`0x0010DDEC`, value=730, weight=1.0. The pre-fix 10-byte
    /// decode read `value`@2/`weight`@6 instead, producing 3,723,231,232
    /// and a ~3.2e-34 denormal — this pins the 16-byte layout instead.
    #[test]
    fn skyrim_book_data_is_16_bytes_teaches_value_weight() {
        let data: [u8; 16] = [
            0x04, 0x00, 0x00, 0x00, 0xEC, 0xDD, 0x10, 0x00, 0xDA, 0x02, 0x00, 0x00, 0x00, 0x00,
            0x80, 0x3F,
        ];
        let item = parse_book(0x0000_1234, &[sub(b"DATA", data)], GameKind::Skyrim, &None);
        assert_eq!(
            item.common.value, 730,
            "value must read from offset 8, not 2"
        );
        assert!(
            (item.common.weight - 1.0).abs() < 1e-6,
            "weight must read from offset 12, not 6 (got {})",
            item.common.weight
        );
        match item.kind {
            ItemKind::Book {
                teaches_skill,
                flags,
                skill_bonus,
                ..
            } => {
                assert_eq!(
                    teaches_skill, 0x0010_DDEC,
                    "teaches must read from offset 4"
                );
                assert_eq!(flags, 4);
                assert_eq!(
                    skill_bonus, 0,
                    "Skyrim's 16-byte layout has no skill_bonus byte"
                );
            }
            other => panic!("expected Book kind, got {other:?}"),
        }
    }

    /// Sibling of the above: a book that teaches no skill authors the
    /// FormID field as the Bethesda "none" sentinel `0xFFFFFFFF`, not `0`
    /// (real sample from the same census, form `0x0010F786`).
    #[test]
    fn skyrim_book_data_none_teaches_sentinel_is_preserved() {
        let data: [u8; 16] = [0; 16]
            .into_iter()
            .enumerate()
            .map(|(i, _)| if (4..8).contains(&i) { 0xFF } else { 0 })
            .collect::<Vec<u8>>()
            .try_into()
            .unwrap();
        let item = parse_book(0x0000_1234, &[sub(b"DATA", data)], GameKind::Skyrim, &None);
        match item.kind {
            ItemKind::Book { teaches_skill, .. } => {
                assert_eq!(teaches_skill, 0xFFFF_FFFF);
            }
            other => panic!("expected Book kind, got {other:?}"),
        }
        assert_eq!(item.common.value, 0);
        assert_eq!(item.common.weight, 0.0);
    }

    // ── Skyrim regression guards (issue #347 / S6-02) ──────────────────

    #[test]
    fn skyrim_weap_data_is_10_bytes_no_health_no_clip() {
        // Skyrim WEAP DATA: value(u32) + weight(f32) + damage(u16).
        // Same 10 bytes that would be the *first 10* of an FO3/FNV DATA,
        // but with different field meanings — FNV's byte 12 is the u16
        // damage; Skyrim's byte 8 is. Confirms the dispatch picks the
        // right layout.
        let mut data = Vec::new();
        data.extend_from_slice(&1000u32.to_le_bytes()); // value
        data.extend_from_slice(&12.0f32.to_le_bytes()); // weight
        data.extend_from_slice(&17u16.to_le_bytes()); // damage
        let subs = vec![sub(b"EDID", b"IronSword\0"), sub(b"DATA", &data)];
        let item = parse_weap(0x12EB7, &subs, GameKind::Skyrim, &None);
        assert_eq!(item.common.value, 1000);
        assert!((item.common.weight - 12.0).abs() < 1e-6);
        match item.kind {
            ItemKind::Weapon {
                damage, clip_size, ..
            } => {
                assert_eq!(damage, 17, "Skyrim damage at byte 8, not 12");
                assert_eq!(clip_size, 0, "Skyrim has no clip field");
            }
            _ => panic!("expected Weapon kind"),
        }
    }

    #[test]
    fn skyrim_armo_uses_bod2_and_4byte_dnam() {
        // BOD2: biped slots u32 + armor type u32.
        let mut bod2 = Vec::new();
        bod2.extend_from_slice(&0x00004000u32.to_le_bytes()); // slot 30 / body
        bod2.extend_from_slice(&2u32.to_le_bytes()); // armor_type = heavy
                                                     // DATA (Skyrim): value + weight only.
        let mut data = Vec::new();
        data.extend_from_slice(&1250u32.to_le_bytes()); // value
        data.extend_from_slice(&35.0f32.to_le_bytes()); // weight
                                                        // DNAM: armor rating × 100 as u32.
        let mut dnam = Vec::new();
        dnam.extend_from_slice(&4000u32.to_le_bytes()); // armor_rating = 40.00

        let subs = vec![
            sub(b"EDID", b"ArmorSteelCuirass\0"),
            sub(b"BOD2", &bod2),
            sub(b"DATA", &data),
            sub(b"DNAM", &dnam),
        ];
        let item = parse_armo(0x13938, &subs, GameKind::Skyrim, &None);
        assert_eq!(item.common.value, 1250);
        assert!((item.common.weight - 35.0).abs() < 1e-6);
        match item.kind {
            ItemKind::Armor {
                biped_flags,
                dt,
                dr,
                health,
                armor_rating_x100,
                armor_type,
                ..
            } => {
                assert_eq!(biped_flags, 0x00004000);
                assert_eq!(armor_type, Some(2));
                assert_eq!(armor_rating_x100, 4000);
                // Pre-Skyrim fields must remain zero on Skyrim records.
                assert_eq!(dt, 0.0, "Skyrim ARMO has no DT");
                assert_eq!(dr, 0, "Skyrim ARMO has no DR");
                assert_eq!(health, 0, "Skyrim ARMO has no health");
            }
            _ => panic!("expected Armor kind"),
        }
    }

    /// #5358 — Skyrim also authors the body template as `BODT` (the
    /// pre-BOD2 form, xEdit `wbBODTBOD2`): biped mask u32 + general flags
    /// u8 + 3 pad, with the armor-type u32 present only in the 12-byte
    /// form. Skyrim.esm's 10 BODT ARMOs are the Draugr hair/beard parts
    /// and the creature skins — every one with a real slot claim that
    /// BOD2-only decoding read as `biped_flags == 0`.
    #[test]
    fn skyrim_armo_reads_bodt_body_template() {
        // 12-byte form: SkinDraugrHair01 — Hair (0x02), general flags,
        // armor type.
        let bodt12 = [
            0x0000_0002_u32.to_le_bytes().to_vec(),
            vec![0x01, 0, 0, 0],
            1_u32.to_le_bytes().to_vec(),
        ]
        .concat();
        let item = parse_armo(
            0x0006_7D33,
            &[sub(b"EDID", b"SkinDraugrHair01\0"), sub(b"BODT", bodt12)],
            GameKind::Skyrim,
            &None,
        );
        match item.kind {
            ItemKind::Armor {
                biped_flags,
                armor_type,
                ..
            } => {
                assert_eq!(biped_flags, 0x0000_0002, "the leading u32 is the biped mask");
                assert_eq!(armor_type, Some(1), "the 12-byte tail carries the armor type");
            }
            _ => panic!("expected Armor kind"),
        }

        // 8-byte form: mask + general flags, no armor-type tail.
        let bodt8 = [0x0000_0004_u32.to_le_bytes().to_vec(), vec![0x01, 0, 0, 0]].concat();
        let item = parse_armo(
            0x0001_0D67,
            &[sub(b"EDID", b"SkinDraugr\0"), sub(b"BODT", bodt8)],
            GameKind::Skyrim,
            &None,
        );
        match item.kind {
            ItemKind::Armor {
                biped_flags,
                armor_type,
                ..
            } => {
                assert_eq!(biped_flags, 0x0000_0004, "Body slot");
                assert_eq!(armor_type, None, "no 12-byte tail, no armor type");
            }
            _ => panic!("expected Armor kind"),
        }

        // Truncated (<8 bytes) BODT stays ignored.
        let item = parse_armo(
            1,
            &[sub(b"BODT", 0x0000_0004_u32.to_le_bytes())],
            GameKind::Skyrim,
            &None,
        );
        match item.kind {
            ItemKind::Armor { biped_flags, .. } => assert_eq!(biped_flags, 0),
            _ => panic!("expected Armor kind"),
        }
    }

    #[test]
    fn skyrim_armo_with_fnv_layout_produces_zeros_not_garbage() {
        // Guard against the pre-fix behavior: feeding a Skyrim-shaped 8-byte
        // DATA to the FO3/FNV parser produced zeroed `weight` and
        // garbage-read DNAM fields. With the GameKind dispatch, the Skyrim
        // path reads the 8-byte DATA cleanly, and pre-Skyrim fields stay 0.
        let mut data = Vec::new();
        data.extend_from_slice(&500u32.to_le_bytes());
        data.extend_from_slice(&10.0f32.to_le_bytes());
        let mut dnam = Vec::new();
        dnam.extend_from_slice(&2500u32.to_le_bytes()); // armor_rating_x100
        let subs = vec![sub(b"DATA", &data), sub(b"DNAM", &dnam)];
        let item = parse_armo(0x1, &subs, GameKind::Skyrim, &None);
        match item.kind {
            ItemKind::Armor {
                dt,
                dr,
                armor_rating_x100,
                ..
            } => {
                assert_eq!(dt, 0.0);
                assert_eq!(dr, 0);
                assert_eq!(armor_rating_x100, 2500);
            }
            _ => panic!("expected Armor kind"),
        }
    }

    // ── Oblivion regression guards (issues #685 / #686 / #691) ─────────
    //
    // Sample byte sequences captured directly from Oblivion.esm via
    // crates/plugin/examples/dump_item_data_sizes.rs. Anchoring tests in
    // real on-disk bytes prevents the audit-cycle that produced the
    // original audit's incorrect "15-byte WEAP / 16-byte ARMO" claims:
    // the actual Oblivion shapes are 30 / 14 / 18.

    #[test]
    fn oblivion_weap_data_is_30_bytes_with_value_at_16() {
        // SE13TrophySword1 (form 0x000966A9): a Blade2H trophy sword.
        // Layout: type(u32) speed(f32) reach(f32) flags(u32)
        //         value(u32) health(u32) weight(f32) damage(u16)
        // Decoded from disk: type=1, speed=0.8, reach=1.3, flags=1,
        //                    value=500, health=300, weight=35.0, damage=14.
        let data = [
            0x01, 0x00, 0x00, 0x00, // type = Blade2H
            0xcd, 0xcc, 0x4c, 0x3f, // speed = 0.8
            0x66, 0x66, 0xa6, 0x3f, // reach = 1.3
            0x01, 0x00, 0x00, 0x00, // flags
            0xf4, 0x01, 0x00, 0x00, // value = 500
            0x2c, 0x01, 0x00, 0x00, // health = 300
            0x00, 0x00, 0x0c, 0x42, // weight = 35.0
            0x0e, 0x00, // damage = 14
        ];
        assert_eq!(data.len(), 30);
        let subs = vec![sub(b"EDID", b"SE13TrophySword1\0"), sub(b"DATA", data)];
        let item = parse_weap(0x000966A9, &subs, GameKind::Oblivion, &None);
        assert_eq!(item.common.value, 500, "value at offset 16, not 0");
        assert!(
            (item.common.weight - 35.0).abs() < 1e-6,
            "weight at offset 24, not 8"
        );
        match item.kind {
            ItemKind::Weapon {
                damage,
                clip_size,
                reach,
                speed,
                oblivion_type,
                ..
            } => {
                assert_eq!(oblivion_type, 1, "DATA type u32 at offset 0: Blade2H");
                assert_eq!(damage, 14, "damage u16 at offset 28");
                assert_eq!(clip_size, 0, "Oblivion has no magazine system");
                assert!(
                    (speed - 0.8).abs() < 1e-6,
                    "speed at offset 4 (#3096 — previously discarded)"
                );
                assert!(
                    (reach - 1.3).abs() < 1e-6,
                    "reach at offset 8 (#3096 — previously discarded)"
                );
            }
            _ => panic!("expected Weapon kind"),
        }
    }

    #[test]
    fn oblivion_weap_with_fnv_layout_would_corrupt_every_field() {
        // Guard against the pre-fix behavior: an Oblivion DATA fed to
        // the FO3/FNV arm would read `value` from offset 0 (which is
        // the WEAP `type` u32), `weight` from offset 8 (which is the
        // upper bytes of `reach`), etc. Demonstrate that the per-game
        // dispatch now keeps these distinct.
        let oblivion_data = [
            0x01, 0x00, 0x00, 0x00, // type
            0xcd, 0xcc, 0x4c, 0x3f, // speed
            0x66, 0x66, 0xa6, 0x3f, // reach
            0x01, 0x00, 0x00, 0x00, // flags
            0xf4, 0x01, 0x00, 0x00, // value = 500
            0x2c, 0x01, 0x00, 0x00, // health
            0x00, 0x00, 0x0c, 0x42, // weight = 35.0
            0x0e, 0x00, // damage
        ];
        let subs = vec![sub(b"DATA", oblivion_data)];
        let oblivion = parse_weap(0x1, &subs, GameKind::Oblivion, &None);
        let fnv = parse_weap(0x1, &subs, GameKind::Fallout3NV, &None);
        assert_eq!(oblivion.common.value, 500);
        assert_ne!(
            fnv.common.value, 500,
            "FO3/FNV arm reads `type` as `value` — confirms separation matters"
        );
    }

    #[test]
    fn oblivion_armo_data_is_14_bytes_armor_u16_then_value_health_weight() {
        // SE32CirionsHelmet4 (form 0x000972BB): a Shivering Isles helmet.
        // BMDT is 4 bytes (Oblivion drops the second flags word).
        // DATA is 14 bytes: armor(u16) value(u32) health(u32) weight(f32).
        // Decoded from disk: armor_x100=575 (5.75), value=400, health=775,
        //                    weight=9.8.
        // The real record's BMDT (#5696): Head+Hair slots (u16 0x0003),
        // General Flags 0x80 (Heavy Armor), 1 unused byte.
        let bmdt = [0x03, 0x00, 0x80, 0x00];
        let data = [
            0x3f, 0x02, // armor = 575 (= 5.75 × 100)
            0x90, 0x01, 0x00, 0x00, // value = 400
            0x07, 0x03, 0x00, 0x00, // health = 775
            0xcd, 0xcc, 0x1c, 0x41, // weight = 9.8
        ];
        assert_eq!(data.len(), 14);
        assert_eq!(bmdt.len(), 4);
        let subs = vec![
            sub(b"EDID", b"SE32CirionsHelmet4\0"),
            sub(b"BMDT", bmdt),
            sub(b"DATA", data),
        ];
        let item = parse_armo(0x000972BB, &subs, GameKind::Oblivion, &None);
        match &item.kind {
            ItemKind::Armor { biped_flags, armor_type, .. } => {
                assert_eq!(
                    *biped_flags, 0x3,
                    "the General Flags byte (0x80, Heavy) must not leak into bits 16-23"
                );
                assert_eq!(*armor_type, Some(1), "General Flags 0x80 is Heavy Armor");
            }
            _ => panic!("expected Armor kind"),
        }
        assert_eq!(
            item.common.value, 400,
            "value at offset 2 (after armor u16)"
        );
        assert!(
            (item.common.weight - 9.8).abs() < 1e-4,
            "weight at offset 10, not 8"
        );
        match item.kind {
            ItemKind::Armor {
                health,
                armor_rating_x100,
                dt,
                dr,
                ..
            } => {
                assert_eq!(armor_rating_x100, 575, "armor u16 at offset 0");
                assert_eq!(health, 775);
                assert_eq!(dt, 0.0, "Oblivion has no DT/DR");
                assert_eq!(dr, 0);
            }
            _ => panic!("expected Armor kind"),
        }
    }

    #[test]
    fn starfield_armo_reads_its_64_bit_bo64_mask() {
        // #6778 — `Spacesuit_Constellation_01` (Starfield.esm 001E2B18): BO64 = 08 00 00 00 at the high
        // dword, bit 35 "SS BODY" (wbDefinitionsSF1.pas:2510). Starfield authors no BOD2.
        let subs = vec![sub(b"BO64", (1u64 << 35).to_le_bytes())];
        let item = parse_armo(0x001E_2B18, &subs, GameKind::Starfield, &None);
        match item.kind {
            ItemKind::Armor { biped_flags, .. } => assert_eq!(biped_flags, 1 << 35),
            _ => panic!("expected Armor kind"),
        }
        // Another game's ARMO ignores a BO64 it does not author.
        let item = parse_armo(0x1, &subs, GameKind::Fallout4, &None);
        assert!(matches!(item.kind, ItemKind::Armor { biped_flags: 0, .. }));
    }

    #[test]
    fn oblivion_armo_4byte_bmdt_no_longer_drops_biped_flags() {
        // Pre-fix the parser required `len >= 8` on BMDT, so Oblivion's
        // 4-byte BMDT silently dropped biped_flags entirely. Guard that
        // a 4-byte BMDT is now accepted on Oblivion records.
        // Biped Flags u16 = 0x0004 (bit 2 = UpperBody in Oblivion), General
        // Flags 0xC0 (Non-Playable | Heavy) — must not reach biped_flags.
        let bmdt = [0x04, 0x00, 0xC0, 0x00];
        let data = [
            0x00, 0x00, 0xc8, 0x00, 0x00, 0x00, 0x10, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
        ];
        let subs = vec![sub(b"BMDT", bmdt), sub(b"DATA", data)];
        let item = parse_armo(0x1, &subs, GameKind::Oblivion, &None);
        match item.kind {
            ItemKind::Armor { biped_flags, armor_type, .. } => {
                assert_eq!(biped_flags, 0x4);
                assert_eq!(armor_type, Some(1), "0xC0 includes Heavy");
            }
            _ => panic!("expected Armor kind"),
        }
    }

    #[test]
    fn starfield_armo_modl_is_resolved_as_arma_form_id() {
        let arma_form_id = 0x0012_3456u32;
        let subs = vec![
            sub(b"EDID", b"StarfieldArmor\0"),
            sub(b"MODL", arma_form_id.to_le_bytes()),
        ];
        let item = parse_armo(0x0000_0042, &subs, GameKind::Starfield, &None);
        match item.kind {
            ItemKind::Armor { armatures, .. } => {
                assert_eq!(armatures, vec![arma_form_id]);
            }
            _ => panic!("expected Armor kind"),
        }
        assert!(
            item.common.model_path.is_empty(),
            "the fixed-width reference must not become a string path"
        );
    }

    #[test]
    fn oblivion_ammo_data_is_18_bytes_with_damage_not_clip_rounds() {
        // SE30MadnessMagicArrowA (form 0x0009277E): an Oblivion arrow.
        // Layout: speed(f32) flags(u32) value(u32) weight(f32) damage(u16)
        // Decoded from disk: speed=1.0, flags=2, value=2, weight=0.1, damage=9.
        let data = [
            0x00, 0x00, 0x80, 0x3f, // speed = 1.0
            0x00, 0x00, 0x00, 0x00, // flags = 0
            0x02, 0x00, 0x00, 0x00, // value = 2
            0xcd, 0xcc, 0xcc, 0x3d, // weight = 0.1
            0x09, 0x00, // damage = 9
        ];
        assert_eq!(data.len(), 18);
        let subs = vec![
            sub(b"EDID", b"SE30MadnessMagicArrowA\0"),
            sub(b"DATA", data),
        ];
        let item = parse_ammo(0x0009277E, &subs, GameKind::Oblivion, &None);
        assert_eq!(item.common.value, 2);
        assert!((item.common.weight - 0.1).abs() < 1e-4);
        match item.kind {
            ItemKind::Ammo {
                damage,
                clip_rounds,
                casing_form,
                ..
            } => {
                assert!(
                    (damage - 9.0).abs() < 1e-4,
                    "Oblivion damage at offset 16, u16 cast to f32"
                );
                assert_eq!(clip_rounds, 0, "no magazine system on Oblivion");
                assert_eq!(casing_form, 0, "no projectile/casing on Oblivion AMMO");
            }
            _ => panic!("expected Ammo kind"),
        }
    }

    /// Oblivion armor and resistance (#7057 follow-up): a weapon whose `DATA` flag bit 0 is set (silver, daedric) or that
    /// carries an `ENAM` enchantment ignores an opponent's Resist Normal Weapons; a plain one does not.
    #[test]
    fn oblivion_weapon_ignores_resistance_by_flag_or_enchantment() {
        let data = |flags: u32| {
            let mut data = Vec::new();
            for word in [5u32, 1f32.to_bits(), 1f32.to_bits(), flags, 100, 50, 1f32.to_bits()] {
                data.extend_from_slice(&word.to_le_bytes());
            }
            data.extend_from_slice(&8u16.to_le_bytes());
            data
        };
        let ignores = |subs: Vec<SubRecord>| match parse_weap(0x1, &subs, GameKind::Oblivion, &None).kind {
            ItemKind::Weapon { ignores_normal_resistance, .. } => ignores_normal_resistance,
            _ => panic!("expected Weapon kind"),
        };
        assert!(!ignores(vec![sub(b"EDID", b"IronBow\0"), sub(b"DATA", data(0))]), "a plain weapon");
        assert!(ignores(vec![sub(b"EDID", b"SilverBow\0"), sub(b"DATA", data(1))]), "the flag");
        assert!(ignores(vec![sub(b"EDID", b"FireBow\0"), sub(b"ENAM", 0x1234u32.to_le_bytes()), sub(b"DATA", data(0))]), "an enchantment");
    }

    /// player-archery BOW-DRW-003 — a Skyrim bow's authored speed (WEAP `DNAM` offset 4, after the animation type and
    /// three unused bytes: xEdit `wbDefinitionsTES5`, UESP *WEAP*) is kept next to its animation type 7.
    #[test]
    fn skyrim_weapon_dnam_keeps_the_speed() {
        let mut dnam = vec![0u8; 100];
        dnam[0] = 7; // bow
        dnam[4..8].copy_from_slice(&0.9f32.to_le_bytes());
        let subs = vec![sub(b"EDID", b"HuntingBow\0"), sub(b"DNAM", &dnam)];
        match parse_weap(0x13985, &subs, GameKind::Skyrim, &None).kind {
            ItemKind::Weapon { anim_type, speed, .. } => assert_eq!((anim_type, speed), (7, 0.9)),
            _ => panic!("expected Weapon kind"),
        }
        // A DNAM too short to carry the speed leaves it undecoded rather than panicking.
        let subs = vec![sub(b"EDID", b"Stub\0"), sub(b"DNAM", [3u8])];
        match parse_weap(0x1, &subs, GameKind::Skyrim, &None).kind {
            ItemKind::Weapon { anim_type, speed, .. } => assert_eq!((anim_type, speed), (3, 0.0)),
            _ => panic!("expected Weapon kind"),
        }
    }

    /// player-archery BOW-AMM-004 — the arrow's speed and the "Ignores Normal Weapon Resistance" flag (UESP *Oblivion
    /// Mod:Mod File Format/AMMO*, bit 0) are kept, not dropped.
    #[test]
    fn oblivion_ammo_keeps_the_speed_and_the_resistance_flag() {
        let mut data = Vec::new();
        data.extend_from_slice(&1.5f32.to_le_bytes()); // speed
        data.extend_from_slice(&1u32.to_le_bytes()); // flags: ignores normal weapon resistance
        data.extend_from_slice(&2u32.to_le_bytes()); // value
        data.extend_from_slice(&0.1f32.to_le_bytes()); // weight
        data.extend_from_slice(&9u16.to_le_bytes()); // damage
        let subs = vec![sub(b"EDID", b"SilverArrow\0"), sub(b"DATA", &data)];
        let item = parse_ammo(0x1, &subs, GameKind::Oblivion, &None);
        match item.kind {
            ItemKind::Ammo { speed, flags, .. } => {
                assert!((speed - 1.5).abs() < 1e-6);
                assert_eq!(flags & 1, 1);
            }
            _ => panic!("expected Ammo kind"),
        }
        // A game whose speed the layout does not carry reads 0, not a made-up 1.
        let mut skyrim = Vec::new();
        for word in [0xC0DEu32, 0, 8f32.to_bits(), 1] {
            skyrim.extend_from_slice(&word.to_le_bytes());
        }
        let subs = vec![sub(b"EDID", b"ArrowIron\0"), sub(b"DATA", &skyrim)];
        match parse_ammo(0x2, &subs, GameKind::Skyrim, &None).kind {
            ItemKind::Ammo { speed, flags, .. } => assert_eq!((speed, flags), (0.0, 0)),
            _ => panic!("expected Ammo kind"),
        }
    }

    #[test]
    fn skyrim_ammo_data_is_projectile_form_flags_damage_value() {
        // Skyrim AMMO DATA: projectile_form(u32) + flags(u32) + damage(f32)
        //                 + value(u32) [+ weight(f32), #3723 — this fixture
        // is deliberately the truncated 16-byte shape, to pin that a short
        // record still decodes cleanly (weight stays 0) rather than
        // panicking; skyrim_ammo_data_includes_trailing_weight below pins
        // the real, full 20-byte shape]. No clipRounds, no speed.
        let mut data = Vec::new();
        data.extend_from_slice(&0xC0DEu32.to_le_bytes()); // projectile form
        data.extend_from_slice(&0x1u32.to_le_bytes()); // flags
        data.extend_from_slice(&8.0f32.to_le_bytes()); // damage
        data.extend_from_slice(&1u32.to_le_bytes()); // value
        let subs = vec![sub(b"EDID", b"ArrowIron\0"), sub(b"DATA", &data)];
        let item = parse_ammo(0x139BE, &subs, GameKind::Skyrim, &None);
        assert_eq!(item.common.value, 1);
        assert_eq!(
            item.common.weight, 0.0,
            "a truncated (16-byte) record must not panic; weight defaults to 0"
        );
        match item.kind {
            ItemKind::Ammo {
                damage,
                projectile_form,
                clip_rounds,
                ..
            } => {
                assert!((damage - 8.0).abs() < 1e-6);
                assert_eq!(
                    projectile_form, 0xC0DE,
                    "Skyrim projectile FormID reaches the canonical projectile field"
                );
                assert_eq!(clip_rounds, 0);
            }
            _ => panic!("expected Ammo kind"),
        }
    }

    /// #3723 (ESM-2026-08-30-D2-02) — the real, full 20-byte Skyrim AMMO
    /// `DATA` payload (`ArrowIron`'s own shape, `0x0001397D` from the
    /// mounted `Skyrim.esm`, independently re-verified: 35/35 records are
    /// 20 bytes, trailing weight `0.1` in all of them). The decoder's own
    /// comment used to claim 16 bytes and silently dropped this field.
    #[test]
    fn skyrim_ammo_data_includes_trailing_weight() {
        let mut data = Vec::new();
        data.extend_from_slice(&0xC0DEu32.to_le_bytes()); // projectile form
        data.extend_from_slice(&0x1u32.to_le_bytes()); // flags
        data.extend_from_slice(&8.0f32.to_le_bytes()); // damage
        data.extend_from_slice(&1u32.to_le_bytes()); // value
        data.extend_from_slice(&0.1f32.to_le_bytes()); // weight (bytes 16..20)
        assert_eq!(data.len(), 20);
        let subs = vec![sub(b"DATA", &data)];
        let item = parse_ammo(0x0001_397D, &subs, GameKind::Skyrim, &None);
        assert!(
            (item.common.weight - 0.1).abs() < 1e-6,
            "the trailing f32 at offset 16 must reach common.weight, got {}",
            item.common.weight
        );
    }

    /// #3715 — Skyrim AMMO DATA's `projectile_form` was read raw despite
    /// `parse_ammo` already taking `remap`.
    #[test]
    fn skyrim_ammo_projectile_form_is_remapped() {
        let remap = Some(FormIdRemap::regular(2, vec![0]));
        let mut data = Vec::new();
        data.extend_from_slice(&0x0100_00C0u32.to_le_bytes()); // self-reference
        data.extend_from_slice(&0x1u32.to_le_bytes()); // flags
        data.extend_from_slice(&8.0f32.to_le_bytes()); // damage
        data.extend_from_slice(&1u32.to_le_bytes()); // value
        let subs = vec![sub(b"DATA", &data)];
        let item = parse_ammo(0x139BE, &subs, GameKind::Skyrim, &remap);
        match item.kind {
            ItemKind::Ammo {
                projectile_form, ..
            } => {
                assert_eq!(projectile_form, 0x0200_00C0);
            }
            _ => panic!("expected Ammo kind"),
        }
    }

    /// #3715 — FO3/FNV AMMO DAT2's `projectile_form` / `casing_form` were
    /// read raw.
    #[test]
    fn fo3_ammo_dat2_projectile_and_casing_form_are_remapped() {
        let remap = Some(FormIdRemap::regular(2, vec![0]));
        let mut data = Vec::new();
        data.extend_from_slice(&1u32.to_le_bytes()); // proj_count
        data.extend_from_slice(&0x0100_1111u32.to_le_bytes()); // self-reference
        data.extend_from_slice(&0.5f32.to_le_bytes()); // weight
        data.extend_from_slice(&0x0000_2222u32.to_le_bytes()); // master reference
        data.extend_from_slice(&25.0f32.to_le_bytes()); // consumed percentage / casing chance
        let subs = vec![sub(b"DAT2", &data)];
        let item = parse_ammo(0x1000, &subs, GameKind::Fallout3NV, &remap);
        match item.kind {
            ItemKind::Ammo {
                projectile_form,
                casing_form,
                casing_chance,
                ..
            } => {
                assert_eq!(projectile_form, 0x0200_1111, "self-reference remaps");
                assert_eq!(casing_form, 0x0000_2222, "master reference is unchanged");
                assert!((casing_chance - 25.0).abs() < 1e-6, "consumed percentage decoded");
            }
            _ => panic!("expected Ammo kind"),
        }
    }

    /// #3715 — FO4 AMMO DNAM's `projectile_form` was read raw.
    #[test]
    fn fo4_ammo_dnam_projectile_form_is_remapped() {
        let remap = Some(FormIdRemap::regular(2, vec![0]));
        let mut data = Vec::new();
        data.extend_from_slice(&0x0100_3333u32.to_le_bytes()); // self-reference
        data.push(0); // flags
        data.extend_from_slice(&[0u8; 3]); // pad
        data.extend_from_slice(&0.0f32.to_le_bytes()); // unused damage
        data.extend_from_slice(&5u32.to_le_bytes()); // health
        let subs = vec![sub(b"DNAM", &data)];
        let item = parse_ammo(0x2000, &subs, GameKind::Fallout4, &remap);
        match item.kind {
            ItemKind::Ammo {
                projectile_form, ..
            } => {
                assert_eq!(projectile_form, 0x0200_3333);
            }
            _ => panic!("expected Ammo kind"),
        }
    }

    /// #3715 — WEAP `ETYP` was read raw.
    #[test]
    fn weap_etyp_equip_type_is_remapped() {
        let remap = Some(FormIdRemap::regular(2, vec![0]));
        let subs = vec![sub(b"ETYP", 0x0100_4444u32.to_le_bytes())];
        let item = parse_weap(0x3000, &subs, GameKind::Skyrim, &remap);
        match item.kind {
            ItemKind::Weapon { equip_type, .. } => {
                assert_eq!(equip_type, 0x0200_4444);
            }
            _ => panic!("expected Weapon kind"),
        }
    }

    /// #6786 — on FO3/FNV `ETYP` is an enum: a plugin with masters must not shift it into a slot.
    #[test]
    fn weap_etyp_is_a_raw_enum_on_fo3_fnv() {
        let remap = Some(FormIdRemap::regular(2, vec![0]));
        let subs = vec![sub(b"ETYP", 3u32.to_le_bytes())];
        let item = parse_weap(0x3000, &subs, GameKind::Fallout3NV, &remap);
        let ItemKind::Weapon { equip_type, .. } = item.kind else {
            panic!("expected Weapon kind");
        };
        assert_eq!(equip_type, 3);
    }

    /// M65 (SNK-ATK-004) — Skyrim's `DNAM` byte 0 is the animation type the sneak-attack table keys on
    /// (a dagger, 2); FO3 / FNV's `DNAM` arm does not run on Skyrim.
    #[test]
    fn skyrim_weap_dnam_carries_the_animation_type() {
        let mut dnam = vec![0u8; 100];
        dnam[0] = 2;
        let item = parse_weap(0x1397E, &[sub(b"DNAM", &dnam)], GameKind::Skyrim, &None);
        let ItemKind::Weapon { anim_type, .. } = item.kind else {
            panic!("expected Weapon kind");
        };
        assert_eq!(anim_type, 2);
    }

    /// PERK-SUB-003 — Skyrim's `DNAM` offset 76 is the weapon's skill: 6 (One Handed) on a sword, and no skill
    /// for -1 or on a record too short to carry it.
    #[test]
    fn skyrim_weap_dnam_carries_the_skill() {
        let parse = |dnam: &[u8]| match parse_weap(0x12EB7, &[sub(b"DNAM", dnam)], GameKind::Skyrim, &None).kind {
            ItemKind::Weapon { skill_actor_value, .. } => skill_actor_value,
            _ => panic!("expected Weapon kind"),
        };
        let mut dnam = vec![0u8; 100];
        dnam[76..80].copy_from_slice(&6i32.to_le_bytes());
        assert_eq!(parse(&dnam), Some(6));
        assert_eq!(parse(&dnam[..79]), None, "too short");
        dnam[76..80].copy_from_slice(&(-1i32).to_le_bytes());
        assert_eq!(parse(&dnam), None, "no skill");
    }
}
