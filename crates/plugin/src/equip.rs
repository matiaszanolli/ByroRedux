//! Per-game biped-slot bitmask constants and helpers for ARMO records.
//!
//! Sourced verbatim from the xEdit project (TES5Edit / FNVEdit /
//! TES4Edit / FO4Edit), by ElminsterAU and the xEdit team, MPL-2.0
//! licensed:
//!
//!   <https://github.com/TES5Edit/TES5Edit>
//!
//! Specifically `wbDefinitionsTES4.pas` / `wbDefinitionsFNV.pas` /
//! `wbDefinitionsTES5.pas` / `wbDefinitionsFO4.pas` at tag
//! `dev-4.1.6` (commit valid 2026-05-07).
//!
//! Bethesda doesn't ship public `BipedObject` enum headers for any of
//! the targeted games, so xEdit is the canonical community reference
//! — the same definitions every mod-tooling pipeline reads.
//!
//! The bit mappings are NOT consistent across games; FO4 in particular
//! reorganised the layout. Always go through these helpers rather than
//! hard-coding bit positions inline.
//!
//! ## Bit layouts (low bits only — high bits skipped where unused
//! by the helpers below)
//!
//! | bit | Oblivion (BMDT u16) | FO3 / FNV (BMDT low u16) | Skyrim+ (BOD2 u32) | FO4 (BOD2 u32) | FO76 (BOD2 u32) | Starfield (BO64 u64) |
//! |-----|---------------------|--------------------------|--------------------|----------------|-----------------|----------------------|
//! | 0   | Head                | Head                     | 30 - Head          | 30 - Hair Top  | 30 - Hair Top   | Hide Hair            |
//! | 1   | Hair                | Hair                     | 31 - Hair          | 31 - Hair Long | 31 - Hair Long  | Morph Hair           |
//! | 2   | **Upper Body**      | **Upper Body**           | **32 - Body**      | 32 - FaceGen Head | 32 - FaceGen Head | Hide Head        |
//! | 3   | Lower Body          | Left Hand                | 33 - Hands         | **33 - BODY**  | **33 - BODY**   | **BODY**             |
//! | 4   | Hand                | Right Hand               | 34 - Forearms      | 34 - L Hand    | 34 - L Hand     | Hat                  |
//! | 35  | —                   | —                        | —                  | —              | —               | **SS BODY**          |
//!
//! "Main body" — the bit that, when occupied, means the equipped
//! armor's mesh covers the actor's torso/legs/arms enough to make the
//! base body NIF (`upperbody.nif` on FO3/FNV) redundant — is **bit 2**
//! on Oblivion / FO3 / FNV / Skyrim+, **bit 3** on FO4 and FO76, and
//! **bit 3 or bit 35** on Starfield. The helper below routes per game so
//! callers don't need to know.
//!
//! ## FO76 and Starfield (#4074, #6778)
//!
//! FO76 keeps FO4's table: `wbDefinitionsFO76.pas:4211-4215`
//! (`wbBipedObjectFlags`, bit 3 = "33 - BODY") and `:4248` (`BOD2` is one
//! u32). Starfield replaced `BOD2` with `BO64`, one u64 over its own table
//! (`wbDefinitionsSF1.pas:2474-2539`, `wbBO64` at `:2543`, on ARMA `:9631`
//! and ARMO `:9724`): bits 0-31 are the clothing layer (3 = "BODY", 4 =
//! "Hat", 5 = "Backpack") and bits 32-63 the spacesuit layer the same
//! slots shifted by 32 (35 = "SS BODY", 36 = "SS Helmet", 37 = "SS
//! Backpack"). Both layers are worn at once, so the masks are 64-bit end
//! to end. `Starfield.esm` agrees: `Spacesuit_Constellation_01` carries
//! bit 35, its helmet bit 36 and its backpack bit 37 (#6778's audit).

use crate::esm::reader::GameKind;
use crate::esm::records::actor::LeveledPick;
use crate::esm::records::{EsmIndex, ItemKind, ItemRecord};

/// Actor gender as recorded by the ACBS sub-record's flags field.
///
/// Bit 0 of `acbs_flags` is the canonical "Female" flag across every
/// targeted Bethesda game from Oblivion through Starfield (per UESP
/// ACBS documentation). The plugin crate exposes the enum so the
/// equip resolver can dispatch without depending on the binary's
/// version.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Gender {
    Male,
    Female,
}

impl Gender {
    /// Decode the gender bit from an `NpcRecord::acbs_flags` value.
    pub fn from_acbs_flags(flags: u32) -> Self {
        if flags & 0x0000_0001 != 0 {
            Self::Female
        } else {
            Self::Male
        }
    }
}

/// The ARMO biped-mask bits whose occupation means "this armor covers the
/// actor's main body / torso" (any one of them). `None` for games that don't
/// expose ARMO records through this codepath (TES3 — separate format).
pub const fn main_body_mask(game: GameKind) -> Option<u64> {
    match game {
        // BMDT u16 (Oblivion 4-byte total) and BMDT u32 low half
        // (FO3/FNV 8-byte total). Both put Upper Body at bit 2.
        // Skyrim+ BOD2 u32 also lands "32 - Body" at bit 2 (the
        // "32" in the xEdit label is the BSDismemberBodyPartType
        // enum value, NOT the bit position).
        GameKind::Oblivion | GameKind::Fallout3NV | GameKind::Skyrim => Some(1 << 2),
        // FO4 reorganised the layout — bit 2 became "FaceGen Head"
        // and bit 3 became BODY. Cited: wbDefinitionsFO4.pas; FO76 keeps it
        // (wbDefinitionsFO76.pas:4214).
        GameKind::Fallout4 | GameKind::Fallout76 => Some(1 << 3),
        // Starfield's BO64: "3 - BODY" for clothing, "35 - SS BODY" for a
        // spacesuit (wbDefinitionsSF1.pas:2478, :2510), #6778.
        GameKind::Starfield => Some((1 << 3) | (1 << 35)),
    }
}

/// Resolve an `ItemRecord` (assumed to be an ARMO) to the path of the
/// worn mesh that should spawn on an actor of the given gender + race.
/// Returns `None` if the item is not an armor record, has no mesh, or
/// the per-game ARMA dispatch finds no match.
///
/// Per-game shape:
///
/// * **Oblivion / FO3 / FNV** — ARMO carries the worn mesh path
///   directly in `common.model_path`. No ARMA dispatch.
/// * **Skyrim+ / FO4 / FO76 / Starfield** — ARMO's `armatures` field
///   lists ARMA FormIDs. Each ARMA has a primary race (`race_form_id`,
///   from RNAM) plus optional `additional_races`. The resolver picks
///   the first ARMA whose race set contains the actor's race, then
///   returns the gender-appropriate biped model
///   (`male_biped_model` / `female_biped_model`). When no ARMA matches
///   the actor's race, falls back to the first ARMA with a non-empty
///   gender-appropriate mesh — handles "default human" addons that
///   ship without a race link but cover most actors in practice.
///
/// The `&'a str` return borrows from `armor` or `index`, so the
/// caller must keep both alive while consuming the path. For the
/// spawn pipeline that's the cell-load scope, which already holds
/// the `EsmIndex` Arc — no lifetime acrobatics required.
pub fn resolve_armor_mesh<'a>(
    armor: &'a ItemRecord,
    gender: Gender,
    race_form_id: u32,
    index: &'a EsmIndex,
    game: GameKind,
) -> Option<&'a str> {
    resolve_armor_meshes(armor, gender, race_form_id, index, game)
        .into_iter()
        .next()
}

/// Every worn mesh an ARMO contributes for this gender + race.
///
/// #3357 — on Skyrim+ an ARMO links N ARMAs and its `BOD2` mask is the
/// **union** of the regions those addons cover, each supplying its own NIF.
/// The single-`Option` resolver returned the first race-matching addon and
/// stopped, which is right for a one-region item (a cuirass, a ring) and
/// wrong for anything multi-region.
///
/// The race default skin is the case that matters: `SkinNaked`
/// (`0x00000D64`, `BOD2 = Head|Body|Hands|Feet`) carries 25 ARMAs, three of
/// which match any given human race — `NakedTorso`, `NakedHands`,
/// `NakedFeet`. `NakedFeet` sorts first in the armature list, so the skin
/// layer resolved to a *feet* NIF for 2,068 of 5,118 vanilla Skyrim NPCs,
/// and the `hidden_biped_mask` logic then applied a torso/feet displacement
/// mask to the wrong mesh. 166 of 2,762 Skyrim ARMOs have more than one
/// ARMA serving the same race, so the shape is wrong beyond the skin too.
///
/// Paths are de-duplicated: several ARMAs can legitimately name one NIF,
/// and spawning it twice would double-draw the same geometry.
pub fn resolve_armor_meshes<'a>(
    armor: &'a ItemRecord,
    gender: Gender,
    race_form_id: u32,
    index: &'a EsmIndex,
    game: GameKind,
) -> Vec<&'a str> {
    resolve_armor_mesh_slots(armor, gender, race_form_id, index, game)
        .into_iter()
        .map(|(path, _)| path)
        .collect()
}

/// [`resolve_armor_meshes`] with the biped slots each mesh's addon claims: the ARMA's own mask on Skyrim and later
/// (the union of every addon that named the same NIF), the ARMO's on the games with no ARMA. A race skin is several
/// addons over one ARMO mask (Fallout 4's `SkinNaked`: `NakedTorso` on the body slot, `NakedHands` on the two hand
/// slots), so the slots an outfit covers decide per addon whether its mesh is drawn at all.
pub fn resolve_armor_mesh_slots<'a>(
    armor: &'a ItemRecord,
    gender: Gender,
    race_form_id: u32,
    index: &'a EsmIndex,
    game: GameKind,
) -> Vec<(&'a str, u64)> {
    let ItemKind::Armor {
        ref armatures,
        ref female_model_path,
        biped_flags: armor_biped_flags,
        ..
    } = armor.kind
    else {
        return Vec::new();
    };

    let is_skyrim_or_later = matches!(
        game,
        GameKind::Skyrim | GameKind::Fallout4 | GameKind::Fallout76 | GameKind::Starfield
    );

    if !is_skyrim_or_later {
        // Oblivion / FO3 / FNV: the ARMO itself carries the worn mesh — no
        // ARMA dispatch, so never more than one path. But it carries TWO of
        // them: `MODL` (male) and `MOD3` (female).
        //
        // #3416 — this arm ignored its own `gender` parameter and always
        // returned `MODL`, so every female wearer of a two-mesh armour got
        // the male body. Reach on the reference title: `FalloutNV.esm`
        // authors a differing `MOD3` on 213 of its 389 ARMOs, and 987 of
        // 3,816 `NPC_` records set the ACBS female bit. Oblivion (996 ARMO /
        // 549 differing) and FO3 (237 / 138) travel this same branch.
        //
        // 144 of FNV's 389 ARMOs author no `MOD3` at all, so an empty
        // female slot falls back to `MODL` rather than resolving nothing —
        // one mesh for both genders is a legitimate authoring choice, not a
        // missing asset.
        let path = match gender {
            Gender::Female if !female_model_path.is_empty() => female_model_path.as_str(),
            _ => armor.common.model_path.as_str(),
        };
        return if path.is_empty() {
            Vec::new()
        } else {
            vec![(path, armor_biped_flags)]
        };
    }

    // #5510 — Skyrim's CK documents the rule: "If the biped model for
    // female is not defined, it will use the biped model for male"
    // (`ArmorAddon.wiki`, ck.uesp.net). 172 of Skyrim.esm's 766 addons
    // author `MOD2` with no `MOD3` (shields, closed helms, boots on the
    // Stormcloak set …); treating that as "no mesh for a female wearer"
    // left the gear invisible while its occupancy still hid the skin
    // partitions beneath it. The same rule as the pre-Skyrim ARMO arm
    // above (#3416). The Fallout 4 CK page documents no such rule and
    // none is sourced locally, so FO4+ keeps the strict reading until one is.
    let female_falls_back_to_male = game == GameKind::Skyrim;
    let pick_path = |arma: &'a crate::esm::records::ArmaRecord| -> Option<&'a str> {
        let path = match gender {
            Gender::Male => arma.male_biped_model.as_str(),
            Gender::Female
                if arma.female_biped_model.is_empty() && female_falls_back_to_male =>
            {
                arma.male_biped_model.as_str()
            }
            Gender::Female => arma.female_biped_model.as_str(),
        };
        if path.is_empty() {
            None
        } else {
            Some(path)
        }
    };

    // Pass 1: EVERY ARMA whose race set contains the actor's race — the
    // ARMO's biped mask is their union, so taking only the first leaves the
    // other regions bare (#3357). Authored armature order is preserved.
    //
    // #3411 — but "every race-matching ARMA" over-collects wherever addons
    // are *alternatives* rather than complements. Vanilla FO4 authors armour
    // tiers that way: `Armor_Synth_ArmLeft` has a single-bit mask (0x1000)
    // and three ARMAs — SynthLite/Med/HvyArmL — each declaring that SAME bit.
    // They are OMOD-selected variants of one region, so spawning all three
    // stacks three meshes on one arm. `InstM03LvlSynth` reached 20
    // simultaneous armour meshes that way (measured on `Fallout4.esm`).
    //
    // The addon's own `biped_flags` is the discriminator, and it partitions
    // the corpus cleanly: an ARMA that introduces no region the accepted set
    // doesn't already cover is an alternative, so skip it. Measured ARMA
    // `biped_flags` population, whole-master sweeps:
    //
    //   Skyrim.esm     766 /  766 author bits   → 75 ARMOs, 80 redundant
    //   Starfield.esm  (BO64, #6778)            → the rule is live here too
    //     (this row used to read "0 / 1106 author bits, a total no-op": no
    //      decoder read Starfield's 64-bit BO64, so every mask was 0. With
    //      BO64 decoded, all 1017 ARMOs carry a mask, 231 on the spacesuit
    //      layer, and 223 ARMAs a spacesuit bit, measured at #6778.)
    //   Fallout4.esm  739 /  739  author bits   → 48 ARMOs, 118 redundant
    //   SeventySix.esm 3011/ 3026 author bits   → 391 ARMOs, 1480 redundant
    //
    // #5358 — this comment used to call the rule "a no-op on Skyrim by
    // construction: the Skyrim-era ARMA record has no per-addon biped-slot
    // field". That premise was false: the Skyrim-era ARMA carries the
    // pre-BOD2 `BODT` body template (all 766 Skyrim.esm ARMAs author it),
    // which the parser dropped, so every mask read 0. With `BODT` decoded
    // the rule is live on Skyrim and skips 80 redundant same-slot addons
    // across 75 ARMOs (re-measured race-aware per ARMO×race at #5358; the
    // bulk is 68 `KhajiitRaceVampire` circlet pairs, where
    // `Circlet0xArgonianAA` also lists the vampire race so a Khajiit
    // vampire matched both meshes and stacked them). #3357 is preserved by
    // construction: complementary addons (torso/hands/feet) each introduce
    // new bits and are all kept — `SkinNaked`'s set still resolves whole.
    // Which of two same-slot addons the vanilla engine shows is unsourced
    // (DNAM priorities tie on the pairs measured); first-wins in authored
    // order is this rule's existing FO4-proven semantics, kept rather
    // than guessed at.
    // An ARMA declaring `0` carries no region claim at all, so there is
    // nothing to reason about: it is always accepted, as before.
    let mut out: Vec<(&'a str, u64)> = Vec::new();
    let mut covered: u64 = 0;
    for &arma_fid in armatures {
        let Some(arma) = index.armor_addons.get(&arma_fid) else {
            continue;
        };
        let race_match =
            arma.race_form_id == race_form_id || arma.additional_races.contains(&race_form_id);
        if !race_match {
            continue;
        }
        // `!= 0` guard: an unauthored mask means "no claim", not "no regions".
        if arma.biped_flags != 0 && arma.biped_flags & !covered == 0 {
            continue;
        }
        if let Some(path) = pick_path(arma) {
            // A second addon naming the same NIF adds its claim to that mesh; it
            // does not widen `covered`, as it never did.
            match out.iter_mut().find(|(seen, _)| *seen == path) {
                Some((_, slots)) => *slots |= arma.biped_flags,
                None => {
                    out.push((path, arma.biped_flags));
                    covered |= arma.biped_flags;
                }
            }
        }
    }
    if !out.is_empty() {
        return out;
    }

    // Pass 2: no race-match — take the first ARMA with a non-empty
    // gender-appropriate mesh. Vanilla "default human" addons often
    // ship without an explicit RNAM (race_form_id == 0) but still
    // resolve correctly for most humanoid actors. Deliberately still
    // single-valued: without a race match there is no evidence that the
    // remaining addons are meant for this actor, and returning all of
    // them would stack unrelated meshes.
    for &arma_fid in armatures {
        let Some(arma) = index.armor_addons.get(&arma_fid) else {
            continue;
        };
        if let Some(path) = pick_path(arma) {
            return vec![(path, arma.biped_flags)];
        }
    }

    Vec::new()
}

/// Maximum LVLI recursion depth before [`expand_leveled_form_id`] gives
/// up. A master list of regional sub-lists, each referencing variant
/// lists, is the usual shape; the cap also stops circular references
/// from spinning the parser. Hit-the-cap is logged once per fired site
/// and returns whatever was collected up to that point.
///
/// **Measured headroom (#3340).** A full walk of the LVLI graph over
/// vanilla `FalloutNV.esm` (2,738 lists, 13,319 `LVLO` entries, 6,430 of
/// them nested LVLI refs) gives a chain-depth histogram of
/// `{0: 1221, 1: 780, 2: 521, 3: 128, 4: 76, 5: 8, 6: 2, 7: 2}` — maximum
/// **7**, zero chains at 8 or deeper. The margin over real content is one
/// level, not the "comfortable headroom" an earlier revision of this
/// comment claimed. The two depth-7 roots are `VendorChestLydiaMontenegro`-
/// `WeaponsArmor` (`000CAE03`) and `VendorChestProntoFreeformListGoodStuff`
/// (`000BE41B`); both are vendor-*chest* roots with no direct NPC `CNTO`
/// reference, so nothing on the live NPC/player inventory paths comes close.
/// Raise this if a container-loot consumer starts expanding CONT
/// inventories through the same helper.
pub const LVLI_MAX_DEPTH: u32 = 8;

/// `NpcRecord::template_flags` bits. Bit numbering sourced from xEdit
/// `wbDefinitionsFNV.pas` (commit `dev-4.1.6`), the same authority the
/// surrounding biped-slot helpers use — but since `7445506c` these same
/// three constants gate `derive_npc_actor_values` for **every** game
/// `NpcRecord` parses, not just FNV/FO3: the bits are read at a different
/// ACBS byte offset per game family (FO4 offset 14, Skyrim offset 18,
/// FNV/FO3 offset 22 — see the three ACBS parse arms in
/// `esm/records/actor/mod.rs`), but the bit *meanings* are the same across
/// all of them. `NpcRecord::template_flags`'s own doc comment enumerates the
/// full set; the constants below name every bit a `ResolvedNpc` terminal
/// consumes. `0x0200` Script is consumed by the cell loader's VMAD attach
/// through [`scripts_terminal`], not a `ResolvedNpc` field (#4137); `0x0400`
/// Def Pack List is [`ResolvedNpc::default_packages`] (#4137), and Skyrim's
/// `0x0800` Use Attack Data names a block (`ATKD`) the parser does not read at
/// all.
pub const TEMPLATE_FLAG_USE_TRAITS: u16 = 0x0001;
pub const TEMPLATE_FLAG_USE_STATS: u16 = 0x0002;
/// "Use Factions" — consumed by [`resolve_inherited_factions`] (#4093 /
/// D5-02). Previously parsed and stored for the dispatcher with no
/// consumer; `stamp_faction_ranks` read the shell's own (possibly empty or
/// stale) `factions` list unconditionally.
pub const TEMPLATE_FLAG_USE_FACTIONS: u16 = 0x0004;
/// "Use AI Packages" — consumed by [`resolve_inherited_ai_packages`] (#4093
/// / D5-02). Previously parsed and stored for the dispatcher with no
/// consumer; `apply_ai_package_behavior` read the shell's own (possibly
/// empty or stale) `ai_packages` list unconditionally.
pub const TEMPLATE_FLAG_USE_AI_PACKAGES: u16 = 0x0020;
/// #4415 — "Use Actor Effect List" (FO3/FNV) / "Spell List" (Skyrim):
/// the `SPLO` spell list comes from the template (xEdit ACBS Template
/// Flags bit 3). Consumed through [`ResolvedNpc::spells`].
pub const TEMPLATE_FLAG_USE_SPELL_LIST: u16 = 0x0008;
/// #4414 — "Use AI Data": the `AIDT` combat disposition comes from the
/// template (xEdit `wbActorTemplateUseAIData`, bit 4 on FO3/FNV and Skyrim).
/// Consumed through [`ResolvedNpc::ai_data`].
pub const TEMPLATE_FLAG_USE_AI_DATA: u16 = 0x0010;
pub const TEMPLATE_FLAG_USE_INVENTORY: u16 = 0x0100;
/// M47.2 — "Use Base Data" (xEdit bit 7 on FO3/FNV, Skyrim and FO4's
/// "Base Data"): the `ACBS` flags that xEdit tags `wbActorTemplateUseBaseData`,
/// Essential among them, come from the template. Consumed through
/// [`ResolvedNpc::base_data`].
pub const TEMPLATE_FLAG_USE_BASE_DATA: u16 = 0x0080;
/// #6075 — "Use Model/Animation" (xEdit bit 6 on FO3/FNV and Skyrim, FO4's
/// "Model/Animation"): the model — for a `CREA`, its skeleton `MODL` and the
/// `NIFZ` part list beside it — comes from the template. FNV places most of
/// its fauna as model-less spawner shells (`VSpawnTier1CoyoteMed`,
/// `LvlGecko`, ...) whose `TPLT` names an `LVLC`: all 435 templated
/// model-less `CREA` in `FalloutNV.esm` carry this bit. Consumed through
/// [`ResolvedNpc::model`].
pub const TEMPLATE_FLAG_USE_MODEL_ANIMATION: u16 = 0x0040;
/// #6515 — "Use Keywords" (Skyrim `u16 @ 18` bit 12, FO4's "Keywords" — the
/// 13th `TPTA` slot): the actor's own `KWDA` comes from the template. Skyrim.esm
/// sets it on 768 of 5,118 `NPC_`, 716 of them authoring no `KWDA`, so a
/// templated shell (`LvlHorse`, `E3demoGiant01`) answers `HasKeyword` from its
/// template's list. Consumed through [`ResolvedNpc::keywords`] /
/// [`keywords_terminal`].
pub const TEMPLATE_FLAG_USE_KEYWORDS: u16 = 0x1000;
/// #4137 — "Use Script" (Skyrim `u16 @ 18` bit 9): the template's Papyrus scripts are attached **as well as** the
/// actor's own. CK *Template Data* says the actor's own scripts "will be ignored", but the runtime keeps them:
/// decoding four unmodded Skyrim SE saves (2026-11-23) showed every Use-Script actor keeping its own VMAD scripts
/// (221 / 221) and gaining its template chain's (all 55 whose template carries scripts the actor lacks; 50 of them
/// not named by the placed reference), while templated actors without the flag gained none (0 / 6). Consumed
/// through [`scripts_terminal`] by the cell loader's VMAD attach.
pub const TEMPLATE_FLAG_USE_SCRIPT: u16 = 0x0200;
/// #4137 — "Use Def Pack List" (Skyrim `u16 @ 18` bit 10, FO4's "Def Package
/// List" — the 11th `TPTA` slot): the `DPLT` default package list comes from
/// the template. Consumed through [`ResolvedNpc::default_packages`] /
/// [`ResolvedNpc::package_candidates`].
pub const TEMPLATE_FLAG_USE_DEF_PACK_LIST: u16 = 0x0400;

/// Maximum TPLT recursion depth for [`resolve_inherited_record`] and its
/// public wrappers ([`resolve_inherited_inventory`],
/// [`resolve_inherited_stats`], [`resolve_inherited_traits`]). Counts both
/// NPC/CREA template edges and nested LVLN/LVLC selections. Vanilla Skyrim
/// already uses nested actor lists; mod chains and cycles need the same
/// shared bound rather than a fresh budget at each record type.
pub const TPLT_MAX_DEPTH: u32 = 6;

/// Resolve the effective inventory list for an NPC, honouring
/// FNV / FO3 `TPLT` template inheritance. When the NPC's
/// `template_flags` carries [`TEMPLATE_FLAG_USE_INVENTORY`] AND its
/// `template_form_id` resolves to a base NPC_, return THAT base's
/// inventory (with the same recursive walk so chained templates
/// resolve all the way to a leaf with authored CNTO). When TPLT
/// points at an LVLN, pick the leveled-list's highest-level
/// eligible entry that's an NPC_ and use its inventory.
///
/// Without this resolution every vanilla `Lvl*` NPC (Powder
/// Gangers, Caesar's Legion, NCR Troopers, generic settlers) spawns
/// with empty inventory → zero armor / weapon dispatch → naked
/// rendering.
///
/// Returns a borrow into the resolved record's `inventory` vector,
/// or — when no inheritance applies — a borrow of the input NPC's
/// own inventory.
pub fn resolve_inherited_inventory<'a>(
    npc: &'a crate::esm::records::actor::NpcRecord,
    actor_level: i16,
    index: &'a EsmIndex,
) -> &'a [crate::esm::records::actor::NpcInventoryEntry] {
    &resolve_inherited_record(npc, actor_level, index, TEMPLATE_FLAG_USE_INVENTORY, 0).inventory
}

/// Resolve the NPC record that should supply SPECIAL / class / level for
/// this actor, honouring FNV / FO3 `TPLT` template inheritance the same way
/// [`resolve_inherited_inventory`] does for CNTO (#2956).
///
/// `docs/engine/charal-fo4-ruleset.md`'s inheritance-chain section says that
/// `TPLT` + ACBS Template Flags inherit SPECIAL / level / etc. from the
/// template `NPC_`/`LVLN` when `Use Stats` is set. Before this existed, CHARAL
/// population read the NPC's own `class_form_id` and level unconditionally —
/// measured against vanilla FNV/FO3, 55.0% / 53.4% of templated NPCs carry
/// `Use Stats`, and among those resolving to a direct `NPC_`, 117/1510 (FNV)
/// and 105/720 (FO3) have an own class that disagrees with the template's,
/// silently mis-deriving a full SPECIAL + 15-skill set (each wrong class
/// mis-states 22 actor values, since skills derive from SPECIAL via
/// `base_skill`). The 587 FNV / 159 FO3 `LVLN`-targeted cases were never
/// resolved at all.
///
/// Returns the input NPC unchanged when `Use Stats` isn't set, `template_form_id`
/// is `0`, or the template can't be resolved — the same resolve-or-fall-back
/// contract as the inventory resolver.
pub fn resolve_inherited_stats<'a>(
    npc: &'a crate::esm::records::actor::NpcRecord,
    actor_level: i16,
    index: &'a EsmIndex,
) -> &'a crate::esm::records::actor::NpcRecord {
    resolve_inherited_record(npc, actor_level, index, TEMPLATE_FLAG_USE_STATS, 0)
}

/// Resolve the NPC record that should supply race (and other "traits"
/// fields) for this actor, honouring the same `TPLT` inheritance as
/// [`resolve_inherited_stats`] but gated on [`TEMPLATE_FLAG_USE_TRAITS`]
/// ("Use Traits") instead of "Use Stats" — a separate, independently-set
/// bit (#2956). Measured against vanilla FNV/FO3: of NPCs with `Use
/// Traits` set and a resolvable direct-`NPC_` template, 2/744 (FNV) and
/// 19/337 (FO3) have an own race that disagrees with the template's.
pub fn resolve_inherited_traits<'a>(
    npc: &'a crate::esm::records::actor::NpcRecord,
    actor_level: i16,
    index: &'a EsmIndex,
) -> &'a crate::esm::records::actor::NpcRecord {
    resolve_inherited_record(npc, actor_level, index, TEMPLATE_FLAG_USE_TRAITS, 0)
}

/// #6228 — the "Use Traits" terminal of `shell` at the shell's own effective
/// level: the record [`ResolvedNpc::resolve`] takes `traits` from, for the
/// readers that hold a base FormID rather than a spawn's resolution — sex
/// (`ACBS` bit 0), voice type (`VTCK`) and race, all Use-Traits fields
/// (GECK *Template Data*; xEdit hides `VTCK` under `wbActorTemplateUseTraits`).
pub fn traits_terminal<'a>(
    shell: &'a crate::esm::records::actor::NpcRecord,
    index: &'a EsmIndex,
) -> &'a crate::esm::records::actor::NpcRecord {
    resolve_inherited_traits(shell, crate::esm::records::effective_actor_level(shell), index)
}

/// #6515 — the "Use Keywords" terminal of `shell` at the shell's own effective
/// level: the record [`ResolvedNpc::resolve`] takes `keywords` from, for the
/// readers that hold a base FormID rather than a spawn's resolution (the
/// `HasKeyword` base table).
pub fn keywords_terminal<'a>(
    shell: &'a crate::esm::records::actor::NpcRecord,
    index: &'a EsmIndex,
) -> &'a crate::esm::records::actor::NpcRecord {
    resolve_inherited_record(
        shell,
        crate::esm::records::effective_actor_level(shell),
        index,
        TEMPLATE_FLAG_USE_KEYWORDS,
        0,
    )
}

/// #4137 — the "Use Script" terminal of `shell` at the shell's own effective level, the sibling of
/// [`keywords_terminal`] for a reader that holds a base FormID: the record whose `VMAD` scripts an actor of this base
/// runs beside its own (see [`TEMPLATE_FLAG_USE_SCRIPT`]). `shell` itself when it does not set the flag.
pub fn scripts_terminal<'a>(
    shell: &'a crate::esm::records::actor::NpcRecord,
    index: &'a EsmIndex,
) -> &'a crate::esm::records::actor::NpcRecord {
    resolve_inherited_record(
        shell,
        crate::esm::records::effective_actor_level(shell),
        index,
        TEMPLATE_FLAG_USE_SCRIPT,
        0,
    )
}

/// Resolve the NPC record that should supply faction membership for this
/// actor, honouring the same `TPLT` inheritance as [`resolve_inherited_stats`]
/// / [`resolve_inherited_traits`] but gated on
/// [`TEMPLATE_FLAG_USE_FACTIONS`] ("Use Factions") instead (#4093 / D5-02).
/// `stamp_faction_ranks` previously read the shell's own `factions` list
/// unconditionally, so a templated shell with `Use Factions` set and its
/// own (typically empty) `FACT` list never inherited the template's
/// membership — `GetFactionRank` and faction-gated content saw the wrong
/// (usually empty) answer for that actor.
pub fn resolve_inherited_factions<'a>(
    npc: &'a crate::esm::records::actor::NpcRecord,
    actor_level: i16,
    index: &'a EsmIndex,
) -> &'a crate::esm::records::actor::NpcRecord {
    resolve_inherited_record(npc, actor_level, index, TEMPLATE_FLAG_USE_FACTIONS, 0)
}

/// Resolve the NPC record that should supply AI package membership for
/// this actor, honouring the same `TPLT` inheritance as the other
/// `resolve_inherited_*` functions but gated on
/// [`TEMPLATE_FLAG_USE_AI_PACKAGES`] ("Use AI Packages") instead (#4093 /
/// D5-02). `apply_ai_package_behavior` previously read the shell's own
/// `ai_packages` list unconditionally, so a templated shell with `Use AI
/// Packages` set and its own (typically empty) `PKID` list never inherited
/// the template's behavior — the actor stood idle instead of running its
/// intended Sandbox/Wander/Travel/… package.
pub fn resolve_inherited_ai_packages<'a>(
    npc: &'a crate::esm::records::actor::NpcRecord,
    actor_level: i16,
    index: &'a EsmIndex,
) -> &'a crate::esm::records::actor::NpcRecord {
    resolve_inherited_record(npc, actor_level, index, TEMPLATE_FLAG_USE_AI_PACKAGES, 0)
}

/// Shared `TPLT` walker behind [`resolve_inherited_inventory`],
/// [`resolve_inherited_stats`], [`resolve_inherited_traits`],
/// [`resolve_inherited_factions`] and [`resolve_inherited_ai_packages`]:
/// follow the template chain only while `npc.template_flags & flag` is
/// set, the same depth cap and `LVLN` highest-eligible-tier pick
/// regardless of which category is being resolved (`flag` only gates
/// *whether* to keep following the chain, not how — a chain can
/// legitimately have `Use Stats` set at one level and not the next).
fn resolve_inherited_record<'a>(
    npc: &'a crate::esm::records::actor::NpcRecord,
    actor_level: i16,
    index: &'a EsmIndex,
    flag: u16,
    depth: u32,
) -> &'a crate::esm::records::actor::NpcRecord {
    walk_inherited_records(npc, actor_level, index, flag, depth, &mut |_| {}, &mut None, npc.leveled_pick)
}

/// Resolve one *field* across the same `TPLT` chain, taking the deepest
/// record that actually authors it (#4086).
///
/// The terminal-record walk behind [`resolve_inherited_stats`] and friends
/// returns the chain's *end*, because that is the record a whole category
/// (inventory, factions, AI packages) comes from.
/// A field with an "absent" sentinel is different: `Use Stats` means "take
/// stats from my template", so the template outranks the shell — but when the
/// template does not author the field either, the next-nearest record that
/// does is the answer, not the shell four hops away. Sampling only the two
/// endpoints skipped every intermediate, and with [`TPLT_MAX_DEPTH`] at 6
/// that is up to four records.
///
/// `authored` returns `Some` only for a record that genuinely carries the
/// field, so the sentinel test lives with the field's own definition rather
/// than being re-stated here. Records are visited shell-first and the last
/// `Some` wins, which is what makes "deepest authored value" the rule.
///
/// For a one-hop chain the endpoints are the whole chain. Longer chains
/// can traverse nested actor lists as well as intermediate NPC templates.
pub fn resolve_inherited_field<'a, T>(
    npc: &'a crate::esm::records::actor::NpcRecord,
    actor_level: i16,
    index: &'a EsmIndex,
    flag: u16,
    authored: impl Fn(&'a crate::esm::records::actor::NpcRecord) -> Option<T>,
) -> Option<T> {
    let mut deepest = None;
    walk_inherited_records(
        npc,
        actor_level,
        index,
        flag,
        0,
        &mut |record| {
            if let Some(value) = authored(record) {
                deepest = Some(value);
            }
        },
        &mut None,
        npc.leveled_pick,
    );
    deepest
}

/// The walk itself: visits `npc`, then each record the chain resolves
/// through, and returns the terminal.
///
/// `last_pick_level` receives the authored entry level of the deepest `LVLN` /
/// `LVLC` entry the walk picked (untouched when the chain crosses no list), so
/// a caller can recover the *spawn* level the list handed the terminal (#4232).
///
/// Split out of `resolve_inherited_record` for #4086 so the per-field
/// resolver sees the intermediates without a second copy of the `LVLN`/`LVLC`
/// pick and the depth cap — the two would drift, and the shape of this bug is
/// exactly what drift here produces.
#[allow(clippy::too_many_arguments)]
fn walk_inherited_records<'a>(
    npc: &'a crate::esm::records::actor::NpcRecord,
    actor_level: i16,
    index: &'a EsmIndex,
    flag: u16,
    depth: u32,
    visit: &mut impl FnMut(&'a crate::esm::records::actor::NpcRecord),
    last_pick_level: &mut Option<u16>,
    // #8108 — the placement's pick, carried from the shell down the chain.
    leveled_pick: Option<LeveledPick>,
) -> &'a crate::esm::records::actor::NpcRecord {
    visit(npc);
    if depth >= TPLT_MAX_DEPTH {
        log::debug!(
            "walk_inherited_records: TPLT recursion cap ({}) hit at NPC \
             {:08X} ({}) resolving flag {:#06x} — leaving subtree unresolved",
            TPLT_MAX_DEPTH,
            npc.form_id,
            npc.editor_id,
            flag,
        );
        return npc;
    }
    // #5498 — FO4's per-flag Template Actors: a non-zero TPTA entry for
    // THIS flag's bit overrides the default TPLT for this one edge. All
    // consumed TEMPLATE_FLAG_* are single bits in wbTemplateFlags order,
    // which is the TPTA member order, so the bit index is the slot. The
    // gate admits the walk when either edge is authored — a record can
    // carry a per-flag template with no TPLT at all (1 vanilla FO4
    // record; pre-fix it inherited nothing).
    let tpta_slot = flag.trailing_zeros() as usize;
    let tpta_target = if flag.is_power_of_two() && tpta_slot < 13 {
        npc.template_actors[tpta_slot]
    } else {
        0
    };
    if npc.template_flags & flag == 0 || (npc.template_form_id == 0 && tpta_target == 0) {
        return npc;
    }
    // NPC_/CREA templates may route through nested LVLN/LVLC lists, not
    // just one list. Skyrim's LvlDraugrAmbushMelee2HMale, for example,
    // follows 0001E772 -> 00023C07 -> a real Draugr NPC. Stopping at the
    // second list incorrectly used its shell's placeholder FoxRace.
    // Count list edges against the same budget as NPC edges so list-only
    // and mixed NPC/list cycles cannot reset the recursion limit.
    let mut target = if tpta_target != 0 {
        tpta_target
    } else {
        npc.template_form_id
    };
    for target_depth in (depth + 1)..=TPLT_MAX_DEPTH {
        if let Some(base) = index
            .npcs
            .get(&target)
            .or_else(|| index.creatures.get(&target))
        {
            return walk_inherited_records(
                base,
                actor_level,
                index,
                flag,
                target_depth,
                visit,
                last_pick_level,
                leveled_pick,
            );
        }
        let Some(list) = index
            .leveled_npcs
            .get(&target)
            .or_else(|| index.leveled_creatures.get(&target))
        else {
            return npc;
        };
        if let Some(pick) = leveled_pick.filter(|pick| pick.list == target) {
            *last_pick_level = Some(pick.level);
            target = pick.actor;
            continue;
        }
        // With no placement pick (a reader that holds only the base form), the
        // deterministic highest-eligible policy;
        // max_by_key, like the former stable sort + last, takes the last
        // authored entry on a level tie. Random/ChanceNone selection is
        // a separate unresolved policy, not changed by this traversal fix.
        let Some(pick) = list
            .entries
            .iter()
            .filter(|e| i32::from(e.level) <= i32::from(actor_level))
            .max_by_key(|e| e.level)
        else {
            return npc;
        };
        // #4232 — the entry level the list authored for the actor it picked.
        *last_pick_level = Some(pick.level);
        target = pick.form_id;
    }
    // Exhausted the shared NPC/list budget; retain the last real record.
    npc
}

/// #4457 (D5-06) — the TPLT-resolved view of one NPC record, computed
/// **once at the population boundary** and handed to every consumer, so
/// "which record supplies this category?" is a compile-time question
/// instead of a fresh `resolve_inherited_*` walk per site. This is the
/// structural remedy for the fix-by-addition recurrence the audits kept
/// filing (#2956, #3381, #3382, #3480, #4091, #4092, #4093, #4086): each
/// instance was correct on inspection, but nothing stopped the next
/// population-boundary read from taking `npc.<field>` directly.
///
/// Each field is the chain *terminal* for its template flag — the record
/// a whole category (SPECIAL, race, factions, AI packages, CNTO) comes
/// from. The one exception with different semantics is a single field an
/// intermediate record authors while the terminal leaves it at its
/// "absent" sentinel (#4086's deepest-authored rule); that walk is folded
/// in as [`Self::authored_stat_field`] over the cached Use-Stats chain so
/// it cannot drift from the terminal walk either.
///
/// Category flags are independent (#2956 measured real disagreement
/// rates), so the five terminals are resolved separately — never assume
/// two fields of a record came from the same source. Identity fields
/// (`form_id`, placement, editor id) always come from [`Self::shell`].
pub struct ResolvedNpc<'a> {
    /// The spawning record itself — identity fields and everything not
    /// governed by a template flag.
    pub shell: &'a crate::esm::records::actor::NpcRecord,
    /// "Use Stats" chain terminal: SPECIAL / class / level / ACBS offsets /
    /// `creature_stats`.
    pub stats: &'a crate::esm::records::actor::NpcRecord,
    /// "Use Traits" chain terminal: race, ACBS gender flags, skeleton.
    pub r#traits: &'a crate::esm::records::actor::NpcRecord,
    /// "Use Factions" chain terminal: the `FACT` membership list.
    pub factions: &'a crate::esm::records::actor::NpcRecord,
    /// "Use AI Packages" chain terminal: the `PKID` candidate list.
    pub ai_packages: &'a crate::esm::records::actor::NpcRecord,
    /// #4137 — "Use Def Pack List" chain terminal: the `DPLT` default package
    /// list, the stack beneath `PKID`.
    pub default_packages: &'a crate::esm::records::actor::NpcRecord,
    /// "Use Inventory" chain terminal: the `CNTO` carry list.
    pub inventory: &'a crate::esm::records::actor::NpcRecord,
    /// #4415 — "Use Actor Effect List" / "Spell List" chain terminal: the
    /// `SPLO` spell list.
    pub spells: &'a crate::esm::records::actor::NpcRecord,
    /// "Use AI Data" chain terminal: `AIDT` disposition and Skyrim `ZNAM` combat style.
    pub ai_data: &'a crate::esm::records::actor::NpcRecord,
    /// M47.2 — "Use Base Data" chain terminal: the Essential / Protected
    /// `ACBS` flags.
    pub base_data: &'a crate::esm::records::actor::NpcRecord,
    /// #6075 — "Use Model/Animation" chain terminal: a creature's skeleton
    /// `MODL` and `NIFZ` parts. A list in the chain is picked by the walk's
    /// one policy (the highest entry at or below the shell's level, the last
    /// on a tie), so a spawner shell takes the model of the creature the
    /// other categories resolve to.
    pub model: &'a crate::esm::records::actor::NpcRecord,
    /// #6515 — "Use Keywords" chain terminal: the actor's own `KWDA`.
    pub keywords: &'a crate::esm::records::actor::NpcRecord,
    /// The Use-Stats chain shell-first including the terminal, cached so
    /// [`Self::authored_stat_field`] needs no second traversal.
    stats_chain: Vec<&'a crate::esm::records::actor::NpcRecord>,
    /// #4232 — the authored entry level of the deepest leveled-actor list the
    /// Use-Stats walk picked through, when it crossed one. See [`Self::level`].
    stats_pick_level: Option<u16>,
    /// #7193 — the player's level at this spawn, when the caller knows it ([`Self::with_player_level`]). An Oblivion
    /// actor's leveled lists need it; nothing else reads it.
    player_level: Option<u16>,
}

impl<'a> ResolvedNpc<'a> {
    /// Resolve every template category for `shell` in one pass. Each
    /// terminal walk is flag-gated and returns the shell itself when the
    /// bit is unset or the template can't be resolved, so a plain record
    /// costs five immediate returns and nothing more.
    pub fn resolve(shell: &'a crate::esm::records::actor::NpcRecord, index: &'a EsmIndex) -> Self {
        let shell_level = crate::esm::records::effective_actor_level(shell);
        let mut stats_chain = Vec::new();
        let mut stats_pick_level = None;
        let stats = walk_inherited_records(
            shell,
            shell_level,
            index,
            TEMPLATE_FLAG_USE_STATS,
            0,
            &mut |record| stats_chain.push(record),
            &mut stats_pick_level,
            shell.leveled_pick,
        );
        Self {
            shell,
            stats,
            r#traits: resolve_inherited_record(
                shell,
                shell_level,
                index,
                TEMPLATE_FLAG_USE_TRAITS,
                0,
            ),
            factions: resolve_inherited_record(
                shell,
                shell_level,
                index,
                TEMPLATE_FLAG_USE_FACTIONS,
                0,
            ),
            ai_packages: resolve_inherited_record(
                shell,
                shell_level,
                index,
                TEMPLATE_FLAG_USE_AI_PACKAGES,
                0,
            ),
            default_packages: resolve_inherited_record(
                shell,
                shell_level,
                index,
                TEMPLATE_FLAG_USE_DEF_PACK_LIST,
                0,
            ),
            inventory: resolve_inherited_record(
                shell,
                shell_level,
                index,
                TEMPLATE_FLAG_USE_INVENTORY,
                0,
            ),
            spells: resolve_inherited_record(
                shell,
                shell_level,
                index,
                TEMPLATE_FLAG_USE_SPELL_LIST,
                0,
            ),
            ai_data: resolve_inherited_record(
                shell,
                shell_level,
                index,
                TEMPLATE_FLAG_USE_AI_DATA,
                0,
            ),
            base_data: resolve_inherited_record(
                shell,
                shell_level,
                index,
                TEMPLATE_FLAG_USE_BASE_DATA,
                0,
            ),
            model: resolve_inherited_record(
                shell,
                shell_level,
                index,
                TEMPLATE_FLAG_USE_MODEL_ANIMATION,
                0,
            ),
            keywords: resolve_inherited_record(
                shell,
                shell_level,
                index,
                TEMPLATE_FLAG_USE_KEYWORDS,
                0,
            ),
            stats_chain,
            stats_pick_level,
            player_level: None,
        }
    }

    /// #7193 — this resolution with the player's level at spawn, so [`Self::level`] can resolve an Oblivion actor's
    /// leveled lists. The spawn boundary (`npc_spawn::resumable`) sets it once; a caller with no player leaves it unset.
    #[must_use]
    pub fn with_player_level(mut self, player_level: Option<u16>) -> Self {
        self.player_level = player_level;
        self
    }

    /// #4137 — the ambient package candidates, in the CK package-stack order: the
    /// "Use AI Packages" terminal's own `PKID` list, then the packages of the
    /// "Use Def Pack List" terminal's `DPLT` `FLST` (CK *Package Stack*: the
    /// default list "sits underneath the actor form's AI Packages stack").
    /// Null-form `FLST` slots and a package named twice are dropped; the global
    /// "Default Pack List" Default Object beneath them is not modelled.
    #[must_use]
    pub fn package_candidates(&self, index: &EsmIndex) -> Vec<u32> {
        let mut candidates = self.ai_packages.ai_packages.clone();
        let default_list = self
            .default_packages
            .default_package_list
            .and_then(|form_id| index.form_lists.get(&form_id));
        for &form_id in default_list.iter().flat_map(|list| list.entries.iter()) {
            if form_id != 0 && form_id != u32::MAX && !candidates.contains(&form_id) {
                candidates.push(form_id);
            }
        }
        candidates
    }

    /// #7193 — an Oblivion actor's leveled-list level, or `None` for another game's record or a PC-offset record with
    /// no player level to offset. See [`Self::level`].
    fn oblivion_level(&self) -> Option<i16> {
        self.stats.oblivion_pools?;
        let own = crate::esm::records::actor_level_at_spawn(self.stats, self.player_level)?;
        let held = match (self.stats.oblivion_npc_stats.is_some(), self.player_level) {
            (true, Some(player)) => own.min(player),
            _ => own,
        };
        Some(i16::try_from(held).unwrap_or(i16::MAX))
    }

    /// #4232 — the level this spawn's leveled lists (gear, spells) resolve at.
    ///
    /// [`effective_actor_level`](crate::esm::records::effective_actor_level) of
    /// the Use-Stats terminal, except that a terminal which authors level `0`
    /// (30/3,816 FNV `NPC_` records) takes the entry level of the `LVLN` /
    /// `LVLC` pick that selected it. Every vanilla `LVLI` entry sits at level
    /// ≥ 1, so a literal `0` empties *every* list the actor owns at once. The
    /// pick's level is authored data the spawn context already holds, so
    /// nothing is invented, and `effective_actor_level` itself stays unfloored
    /// (#3081 rejected `.max(1)` there). A terminal reached with no list on the
    /// way, or one that authors a real level, is unchanged.
    ///
    /// #7193 — an Oblivion record (one carrying `oblivion_pools`) is not read
    /// through `effective_actor_level`: its ACBS bit 7 is "PC Level Offset", not
    /// FO3/FNV's multiplier, so `calc_min` is no level at all. Its level is the
    /// spawn level [`actor_level_at_spawn`](crate::esm::records::actor_level_at_spawn)
    /// computes for its stats (player level + offset, clamped), and an NPC's
    /// equipment is then held to the player's level: "The equipment carried by
    /// NPCs is determined by the lowest level between the NPC in question and
    /// the player" (UESP *Oblivion:Leveled Lists*, Items; the CS wiki article
    /// *How Oblivion engine deals with NPC leveled equipment* reproduces it with
    /// an offset, a maximum and a minimum). The sources speak of NPCs, so a
    /// creature keeps its own level. With no player level set (a caller outside
    /// the spawn boundary), a PC-offset record has no level to compute and reads
    /// as before.
    #[must_use]
    pub fn level(&self) -> i16 {
        let own = self.oblivion_level().unwrap_or_else(|| crate::esm::records::effective_actor_level(self.stats));
        match (own, self.stats_pick_level) {
            (0, Some(pick)) => i16::try_from(pick).unwrap_or(i16::MAX),
            _ => own,
        }
    }

    /// #4086's deepest-authored field walk, folded behind the resolved
    /// record: visits the cached Use-Stats chain shell-first and keeps the
    /// last `Some` — identical semantics to [`resolve_inherited_field`]
    /// with `TEMPLATE_FLAG_USE_STATS`, without re-walking the chain.
    pub fn authored_stat_field<T>(
        &self,
        authored: impl Fn(&'a crate::esm::records::actor::NpcRecord) -> Option<T>,
    ) -> Option<T> {
        let mut deepest = None;
        for record in &self.stats_chain {
            if let Some(value) = authored(record) {
                deepest = Some(value);
            }
        }
        deepest
    }
}

/// Name the record class of a leaf that `expand_leveled_inner` is about to
/// drop, when that leaf *is* indexed — just not in `index.items` (#3341).
///
/// `index.items` covers the equippable/carryable set (ARMO / WEAP / MISC /
/// ALCH / KEYM / AMMO / NOTE / BOOK / INGR). FNV additionally dispatches
/// three of its own record types into dedicated maps, and those are the
/// leaves that reach the silent-skip branch on vanilla data. Census of all
/// 13,319 `LVLO` leaf targets in `FalloutNV.esm` by resolved record type:
///
/// ```text
/// {LVLI: 6430, ALCH: 2472, MISC: 1465, WEAP: 1146, ARMO: 941, AMMO: 342,
///  CCRD: 270, CMNY: 97, IMOD: 69, BOOK: 46, KEYM: 38, NOTE: 3}
/// ```
///
/// CCRD + CMNY + IMOD = 436 leaves, 3.3% of the corpus. Caravan cards,
/// caravan money and weapon mods are all correctly excluded from an outfit
/// expansion, so this is a *boundary marker*, not a bug — hence `debug!`
/// and no behaviour change. The `cells.statics` fallback covers the MODL-only
/// world-placement family (STAT/MSTT/FURN/DOOR/**LIGH**/FLOR/…), which is
/// reached because NPC `CNTO` entries — 3 `LIGH` on vanilla FNV — run through
/// this same helper on the inventory path. That map is a catch-all, so the
/// label names the family rather than the exact record type.
///
/// Returns `None` for a genuinely unknown form ID, which stays silent: the
/// caller's own log already names the originating outfit / NPC.
fn non_item_leaf_kind(form_id: u32, index: &EsmIndex) -> Option<&'static str> {
    if index.caravan_cards.contains_key(&form_id) {
        Some("CCRD (caravan card)")
    } else if index.caravan_money.contains_key(&form_id) {
        Some("CMNY (caravan money)")
    } else if index.item_mods.contains_key(&form_id) {
        Some("IMOD (weapon mod)")
    } else if index.caravan_decks.contains_key(&form_id) {
        Some("CDCK (caravan deck)")
    } else if index.poker_chips.contains_key(&form_id) {
        Some("CHIP (poker chip)")
    } else if index.cells.statics.contains_key(&form_id) {
        Some("MODL world-placement family (STAT/MSTT/FURN/DOOR/LIGH/…)")
    } else {
        None
    }
}

/// Expand a single form ID — which may be either a base item (ARMO /
/// WEAP / MISC) or a leveled-list reference (LVLI) — into a flat list
/// of base form IDs gated on `actor_level`. Pushes results onto `out`
/// in-place so the caller can build a mixed flat list across multiple
/// initial seeds without intermediate allocations.
///
/// **Determinism.** TES5's `Use All` flag (bit 2 / `0x04`) expands every
/// eligible entry, preserving authored armour bundles. Otherwise the resolver
/// single-picks the *highest-level entry whose level ≤ actor_level*.
/// `Calculate for each item` (bit 1 / `0x02`) repeats that one roll for the
/// list entry's count; it does not turn a level-tier ladder into a bundle.
///
/// **`chance_none`.** Not rolled: treated as 0 (always produce a result) for
/// the same render-audit reason. A future RNG-driven dispatch can opt in
/// per-actor; for now stable visible gear is the higher priority. Because this
/// walk does not roll, a list's `LVLG` global is ignored here too — read it
/// through [`crate::esm::records::LeveledList::effective_chance_none`] in a
/// walk that rolls ([`pick_leveled_actor`], `expand_leveled_loot`) (#7978).
///
/// Recursion is capped at [`LVLI_MAX_DEPTH`]; over-cap LVLIs return
/// without expanding further and emit a one-shot debug log.
pub fn expand_leveled_form_id(
    form_id: u32,
    actor_level: i16,
    index: &EsmIndex,
    out: &mut Vec<u32>,
) {
    expand_leveled_inner(form_id, actor_level, index, out, 0);
}

/// The most actors one placed leveled reference generates, so a mod's `u16`
/// count cannot fill a cell. The vanilla maximum is 3.
pub const MAX_LEVELED_ACTORS: u16 = 32;

/// Whether `form_id` is a list a placed reference generates an actor from
/// (`LVLC` / `LVLN`).
pub fn is_leveled_actor_list(form_id: u32, index: &EsmIndex) -> bool {
    index.leveled_creatures.contains_key(&form_id) || index.leveled_npcs.contains_key(&form_id)
}

/// The creature template `list` puts on `actor`: the outermost list on the way
/// from `list` down to the actor that authors one (#7935). The nesting order is
/// an engine choice; no `Oblivion.esm` list gives one actor two answers.
pub fn leveled_actor_template(list: u32, actor: u32, index: &EsmIndex) -> Option<u32> {
    fn walk(list: u32, actor: u32, index: &EsmIndex, depth: u32) -> Option<Option<u32>> {
        let list = index.leveled_creatures.get(&list).or_else(|| index.leveled_npcs.get(&list))?;
        list.entries.iter().find_map(|entry| {
            let below = if entry.form_id == actor {
                None
            } else if depth + 1 < LVLI_MAX_DEPTH {
                walk(entry.form_id, actor, index, depth + 1)?
            } else {
                return None;
            };
            Some(list.creature_template.or(below))
        })
    }
    walk(list, actor, index, 0).flatten()
}

/// #8108 — the first leveled actor list on `shell`'s `TPLT` chain: what a
/// placement of `shell` rolls. `None` for a record that templates no list.
pub fn template_leveled_list(shell: &crate::esm::records::actor::NpcRecord, index: &EsmIndex) -> Option<u32> {
    let mut record = shell;
    for _ in 0..TPLT_MAX_DEPTH {
        if record.template_flags == 0 || record.template_form_id == 0 {
            return None;
        }
        if is_leveled_actor_list(record.template_form_id, index) {
            return Some(record.template_form_id);
        }
        record = index.actor(record.template_form_id)?;
    }
    None
}

/// The entry level `list`, or a list nested in it, authors for `actor`.
pub fn leveled_entry_level(list: u32, actor: u32, index: &EsmIndex) -> Option<u16> {
    fn walk(list: u32, actor: u32, index: &EsmIndex, depth: u32) -> Option<u16> {
        let list = index.leveled_creatures.get(&list).or_else(|| index.leveled_npcs.get(&list))?;
        list.entries.iter().find_map(|entry| {
            if entry.form_id == actor {
                Some(entry.level)
            } else if depth + 1 < LVLI_MAX_DEPTH {
                walk(entry.form_id, actor, index, depth + 1)
            } else {
                None
            }
        })
    }
    walk(list, actor, index, 0)
}

/// #7937 — the marker script attached to a leveled creature list (LVLC SCRI).
/// This script runs on the marker reference BEFORE the marker generates a creature.
/// If it calls SetDestroyed, the marker is destroyed and generates nothing.
pub fn leveled_list_marker_script(list: u32, index: &EsmIndex) -> Option<u32> {
    index.leveled_creatures.get(&list).and_then(|list| list.marker_script)
        .or_else(|| index.leveled_npcs.get(&list).and_then(|list| list.marker_script))
}

/// The base actor a placed leveled-actor reference generates at `player_level`
/// and how many of it, or `None` when the list gives nothing (#7811).
///
/// * Chance None is rolled on every list the walk enters.
/// * The top entry level is the highest one not above the player's.
/// * With "calculate from all levels" the candidates are the entries within
///   `iLevCreaLevelDifferenceMax` of that top level (every lower entry when the
///   master has no such setting); without it, the entries at the top level.
///   Each candidate is equally likely (UESP *Oblivion:Leveled Lists*, whose
///   `LL1MythicEnemy100` table is an all-levels list).
///
/// The count is the picked entries' counts multiplied down the nesting, capped
/// at [`MAX_LEVELED_ACTORS`]; a nested list is rolled once for all of them
/// (no `Oblivion.esm` entry above one names a list). `player_level` is the
/// level after the reference's offset. Not applied: the list's marker script.
///
/// Unlike [`expand_leveled_form_id`], which dresses actors deterministically,
/// this rolls: `roll` supplies one uniform value per decision, and `globals`
/// allows reading the list's `LVLG` global for a chance-none check.
pub fn pick_leveled_actor(
    form_id: u32,
    player_level: u16,
    index: &EsmIndex,
    roll: &mut impl FnMut() -> u64,
    globals: &dyn Fn(u32) -> Option<f32>,
) -> Option<(u32, u16)> {
    pick_leveled_actor_by(form_id, player_level, LevelRule::ListFlags, index, roll, globals)
}

/// Which entry levels of a list a placement may draw from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LevelRule {
    /// The list's own "calculate from all levels" flag decides.
    ListFlags,
    /// Every entry at or below the level (a Fallout *Easy* reference).
    AllBelow,
    /// Only the closest level not above it (*Medium*, *Hard*, *Boss*).
    Closest,
}

/// [`pick_leveled_actor`] under a placement's own level rule (#8108): the GECK
/// *Reference* page's "Leveled Actor" settings override the list's flag.
pub fn pick_leveled_actor_by(
    form_id: u32,
    player_level: u16,
    rule: LevelRule,
    index: &EsmIndex,
    roll: &mut impl FnMut() -> u64,
    globals: &dyn Fn(u32) -> Option<f32>,
) -> Option<(u32, u16)> {
    let mut current = form_id;
    let mut count = 1u16;
    for _ in 0..LVLI_MAX_DEPTH {
        if index.actor(current).is_some() {
            return Some((current, count.min(MAX_LEVELED_ACTORS)));
        }
        let list = index.leveled_creatures.get(&current).or_else(|| index.leveled_npcs.get(&current))?;
        if list.rolls_nothing(globals, roll) {
            return None;
        }
        let top = list.entries.iter().map(|entry| entry.level).filter(|&level| level <= player_level).max()?;
        let floor = match rule {
            LevelRule::AllBelow => 0,
            LevelRule::Closest => top,
            LevelRule::ListFlags if list.flags & 0x01 == 0 => top,
            LevelRule::ListFlags => index
                .game_setting_float("iLevCreaLevelDifferenceMax")
                .map_or(0, |window| top.saturating_sub(window.max(0.0) as u16)),
        };
        let candidates: Vec<_> = list.entries.iter().filter(|entry| (floor..=top).contains(&entry.level)).collect();
        let picked = candidates[(roll() % candidates.len() as u64) as usize];
        current = picked.form_id;
        count = count.saturating_mul(picked.count.max(1));
    }
    log::debug!("pick_leveled_actor: list nesting cap ({LVLI_MAX_DEPTH}) hit from {form_id:08X}");
    None
}

fn expand_leveled_inner(
    form_id: u32,
    actor_level: i16,
    index: &EsmIndex,
    out: &mut Vec<u32>,
    depth: u32,
) {
    // Unknown form ID — neither a base item nor a leveled list. Could be a
    // record the dispatch hasn't categorised yet, or a load-order conflict.
    // Dropping it is correct for the equip use case this helper serves
    // (see `non_item_leaf_kind`), so the caller's log — which already names
    // the originating outfit / NPC — is the only unconditional signal. Name
    // the record class at `debug!` when the form *is* indexed, just not as
    // an item (#3341): a future container/loot consumer reusing this helper
    // needs the boundary to be visible rather than silent.
    let on_unknown = |form_id: u32| {
        if let Some(kind) = non_item_leaf_kind(form_id, index) {
            log::debug!(
                "expand_leveled_form_id: leaf {:08X} resolves to {} — not an \
                 equippable item, dropped. Correct for equip; a loot/container \
                 consumer needs expand_leveled_any (#3341).",
                form_id,
                kind,
            );
        }
    };
    expand_leveled_list(
        form_id,
        actor_level,
        &index.leveled_items,
        &|form_id| index.items.contains_key(&form_id),
        &on_unknown,
        out,
        depth,
    );
}

/// #4415 — [`expand_leveled_form_id`]'s walk over leveled *spell* lists:
/// a `SPLO` entry naming an `LVSP` expands to the SPEL(s) eligible at
/// `actor_level`, with the same deterministic selection. Anything that is
/// neither a SPEL nor an LVSP (a Skyrim shout, `SHOU`) is dropped.
pub fn expand_leveled_spell(form_id: u32, actor_level: i16, index: &EsmIndex, out: &mut Vec<u32>) {
    expand_leveled_list(
        form_id,
        actor_level,
        &index.leveled_spells,
        &|form_id| index.spells.contains_key(&form_id),
        &|_| {},
        out,
        0,
    );
}

/// #4415 — an actor's spell list: its own `SPLO` (through the "Spell List"
/// template chain) followed by its race's, every `LVSP` resolved at the
/// actor's level, duplicates dropped in first-seen order.
pub fn resolve_actor_spells(resolved: &ResolvedNpc<'_>, index: &EsmIndex) -> Vec<u32> {
    let level = resolved.level();
    let mut expanded = Vec::new();
    for &form_id in resolved.spells.spells.iter().chain(racial_spells(resolved, index)) {
        expand_leveled_spell(form_id, level, index, &mut expanded);
    }
    let mut seen = std::collections::HashSet::new();
    expanded.retain(|form_id| seen.insert(*form_id));
    expanded
}

/// #4415 — the actor's RACE-authored `SPLO` set, level-expanded and
/// deduplicated: exactly the spells Papyrus' `AddRaceSpells` /
/// `RemoveRaceSpells` re-apply / clear. Spawn stamps it as the
/// `RaceSpells` component so the scripted pair can operate without an
/// `EsmIndex` at apply time.
pub fn resolve_racial_spells(resolved: &ResolvedNpc<'_>, index: &EsmIndex) -> Vec<u32> {
    let level = resolved.level();
    let mut expanded = Vec::new();
    for &form_id in racial_spells(resolved, index) {
        expand_leveled_spell(form_id, level, index, &mut expanded);
    }
    let mut seen = std::collections::HashSet::new();
    expanded.retain(|form_id| seen.insert(*form_id));
    expanded
}

fn racial_spells<'a>(resolved: &'a ResolvedNpc<'_>, index: &'a EsmIndex) -> &'a [u32] {
    index
        .races
        .get(&resolved.r#traits.race_form_id)
        .map(|race| race.spells.as_slice())
        .unwrap_or_default()
}

/// The shared leveled-list walk behind [`expand_leveled_form_id`] and
/// [`expand_leveled_spell`]: `is_leaf` names the base records the list
/// resolves to, `lists` the leveled records, `on_unknown` sees any form that
/// is neither.
///
/// Deterministic: it never rolls Chance None, so a list's `LVLG` global does
/// not change the gear or spells this returns (stable outfits by design,
/// #7978). A rolling walk reads the chance through
/// [`crate::esm::records::LeveledList::effective_chance_none`] instead.
fn expand_leveled_list(
    form_id: u32,
    actor_level: i16,
    lists: &std::collections::HashMap<u32, crate::esm::records::LeveledList>,
    is_leaf: &dyn Fn(u32) -> bool,
    on_unknown: &dyn Fn(u32),
    out: &mut Vec<u32>,
    depth: u32,
) {
    // Direct base record — push and stop. Most outfit entries land
    // here on the first call.
    //
    // Ordered *above* the depth guard deliberately (#3340): a terminal
    // base record costs no further recursion, so discarding one that
    // happens to sit exactly at the boundary loses a leaf for no
    // benefit. The cap exists to bound list→list chains and to break
    // cycles — and cycles run through the leveled lists, never through
    // the leaves, so this early return can't spin.
    if is_leaf(form_id) {
        out.push(form_id);
        return;
    }
    if depth >= LVLI_MAX_DEPTH {
        log::debug!(
            "expand_leveled_form_id: LVLI recursion cap ({}) hit at form_id {:08X} \
             — leaving subtree unexpanded",
            LVLI_MAX_DEPTH,
            form_id,
        );
        return;
    }
    // Leveled list — recurse on the eligible entry / entries.
    let Some(list) = lists.get(&form_id) else {
        on_unknown(form_id);
        return;
    };

    // Filter entries by `level <= actor_level`, then branch on TES5 `Use All`.
    // `Calculate for each item` (bit 1 / 0x02) changes roll cardinality, not
    // entry selection; treating it as Use All over-equipped 1,491 vanilla
    // Skyrim NPCs (#3217).
    let eligible: Vec<&_> = list
        .entries
        .iter()
        .filter(|e| e.level as i32 <= actor_level as i32)
        .collect();
    if eligible.is_empty() {
        return;
    }

    let multi_pick = list.flags & 0x04 != 0;
    if multi_pick {
        for entry in &eligible {
            expand_leveled_list(
                entry.form_id,
                actor_level,
                lists,
                is_leaf,
                on_unknown,
                out,
                depth + 1,
            );
        }
    } else {
        // Single-pick: highest-level eligible entry. Stable across
        // reloads — no RNG.
        let pick = eligible
            .iter()
            .max_by_key(|e| e.level)
            .expect("eligible non-empty per check above");
        expand_leveled_list(
            pick.form_id,
            actor_level,
            lists,
            is_leaf,
            on_unknown,
            out,
            depth + 1,
        );
    }
}

/// `globals`, falling back to the value `index` ships for a GLOB it does not resolve.
fn with_shipped_globals<'a>(
    index: &'a EsmIndex,
    globals: &'a dyn Fn(u32) -> Option<f32>,
) -> impl Fn(u32) -> Option<f32> + 'a {
    move |global| globals(global).or_else(|| index.globals.get(&global).map(|record| record.value.as_f32()))
}

/// Resolve container loot into `(form_id, count)` stacks. Uses the equipment
/// resolver's stable highest-eligible selection (or every eligible Use All
/// entry), while preserving nested LVLO quantities and non-equipment leaves
/// such as FNV caravan cards. Counts saturate instead of allocating one row
/// per item. Unknown terminal IDs are retained, like direct CONT contents.
///
/// This is deterministic bootstrap loot: partial chance-none probabilities
/// are not rolled yet; a chance-none of 100 is always empty. `globals` gives a
/// GLOB's live value: a list's `LVLG` global replaces its `LVLD` (the Scrounger
/// and Fortune Finder perks work only through these, #7830), and a global it
/// does not resolve falls back to the value the load order ships.
pub fn expand_leveled_loot(
    form_id: u32,
    count: u32,
    level: u16,
    index: &EsmIndex,
    globals: &dyn Fn(u32) -> Option<f32>,
    out: &mut Vec<(u32, u32)>,
) {
    let shipped = with_shipped_globals(index, globals);
    expand_leveled_items(form_id, count, level, &index.leveled_items, &shipped, out);
}

/// [`expand_leveled_loot`] over the leveled item lists alone, for a caller that
/// keeps only those (the scripting runtime's `AddItem`). A `form_id` that is no
/// list comes back as itself.
pub fn expand_leveled_items(
    form_id: u32,
    count: u32,
    level: u16,
    lists: &std::collections::HashMap<u32, crate::esm::records::LeveledList>,
    globals: &dyn Fn(u32) -> Option<f32>,
    out: &mut Vec<(u32, u32)>,
) {
    walk_leveled_items(form_id, count, level, lists, None, globals, &mut |form, count, _| out.push((form, count)));
}

/// Expand authored container or actor loot with its Fallout item condition.
pub fn expand_conditioned_loot(
    form_id: u32,
    count: u32,
    level: u16,
    index: &EsmIndex,
    condition: Option<f32>,
    globals: &dyn Fn(u32) -> Option<f32>,
    out: &mut Vec<(u32, u32, Option<f32>)>,
) {
    let shipped = with_shipped_globals(index, globals);
    walk_leveled_items(form_id, count, level, &index.leveled_items, condition, &shipped, &mut |form, count, condition| {
        out.push((form, count, condition));
    });
}

fn walk_leveled_items(
    form_id: u32,
    count: u32,
    level: u16,
    lists: &std::collections::HashMap<u32, crate::esm::records::LeveledList>,
    condition: Option<f32>,
    globals: &dyn Fn(u32) -> Option<f32>,
    out: &mut impl FnMut(u32, u32, Option<f32>),
) {
    // What one walk holds fixed. `path` is the chain of lists above the node
    // being visited: it caps the depth and stops a list that names itself.
    struct Walk<'a, F> {
        level: u16,
        lists: &'a std::collections::HashMap<u32, crate::esm::records::LeveledList>,
        globals: &'a dyn Fn(u32) -> Option<f32>,
        out: &'a mut F,
        path: Vec<u32>,
    }

    impl<F: FnMut(u32, u32, Option<f32>)> Walk<'_, F> {
        fn visit(&mut self, form_id: u32, count: u32, condition: Option<f32>) {
            if count == 0 {
                return;
            }
            let lists = self.lists;
            let Some(list) = lists.get(&form_id) else {
                (self.out)(form_id, count, condition);
                return;
            };
            if list.effective_chance_none(self.globals) >= 100
                || self.path.len() >= LVLI_MAX_DEPTH as usize
                || self.path.contains(&form_id)
            {
                return;
            }
            self.path.push(form_id);
            let level = self.level;
            let eligible = list.entries.iter().filter(|entry| entry.level <= level);
            if list.flags & 0x04 != 0 {
                for entry in eligible {
                    self.visit(entry.form_id, count.saturating_mul(u32::from(entry.count)), entry.condition.or(condition));
                }
            } else if let Some(entry) = eligible.max_by_key(|entry| entry.level) {
                self.visit(entry.form_id, count.saturating_mul(u32::from(entry.count)), entry.condition.or(condition));
            }
            self.path.pop();
        }
    }

    Walk { level, lists, globals, out, path: Vec::new() }.visit(form_id, count, condition);
}

#[cfg(test)]
#[path = "equip_template_tests.rs"]
mod template_tests;

#[cfg(test)]
mod tests {
    use super::*;

    // #4714 — these pins used to assert through `armor_covers_main_body`, a
    // wrapper nothing in production called. They pin the per-game table
    // through `main_body_mask`, which the spawn pipeline's
    // `NpcEquipState::main_body_covered` reads.

    #[test]
    fn fnv_upper_body_bit_is_2() {
        // 0x0004 = bit 2 = "Upper Body" per xEdit wbDefinitionsFNV.pas:4031
        assert_eq!(main_body_mask(GameKind::Fallout3NV), Some(1 << 2));
    }

    #[test]
    fn oblivion_upper_body_bit_is_2() {
        // wbDefinitionsTES4.pas:1332 — bit 2 = "Upper Body".
        assert_eq!(main_body_mask(GameKind::Oblivion), Some(1 << 2));
    }

    #[test]
    fn skyrim_body_bit_is_2() {
        // wbDefinitionsTES5.pas:2593 — bit 2 = "32 - Body".
        assert_eq!(main_body_mask(GameKind::Skyrim), Some(1 << 2));
    }

    #[test]
    fn fo4_and_fo76_body_bit_is_3() {
        // wbDefinitionsFO4.pas — bit 3 = "33 - BODY". Bit 2 is
        // "32 - FaceGen Head", which does NOT cover the actor's
        // torso even though the SBP enum value is the same as
        // Skyrim's body slot. FO76: wbDefinitionsFO76.pas:4214, the same.
        assert_eq!(main_body_mask(GameKind::Fallout4), Some(1 << 3));
        assert_eq!(main_body_mask(GameKind::Fallout76), Some(1 << 3));
    }

    /// #6778 — Starfield's BO64: "3 - BODY" for clothing and "35 - SS BODY"
    /// for a spacesuit (wbDefinitionsSF1.pas:2478, :2510); bit 2 ("Hide
    /// Head") and bit 36 ("SS Helmet") cover neither.
    #[test]
    fn starfield_body_is_bit_3_or_the_spacesuits_bit_35() {
        let mask = main_body_mask(GameKind::Starfield).unwrap();
        assert_eq!(mask, (1 << 3) | (1 << 35));
        assert!(mask & (1 << 35) != 0, "Spacesuit_Constellation_01 covers the body");
        assert!(mask & ((1 << 2) | (1 << 36)) == 0);
    }

    // ── resolve_armor_mesh ────────────────────────────────────────────

    use crate::esm::records::{
        common::CommonItemFields, ArmaRecord, EsmIndex, ItemKind, ItemRecord,
    };

    fn fnv_armor(model_path: &str) -> ItemRecord {
        fnv_armor_gendered(model_path, "")
    }

    /// FO3/FNV/Oblivion ARMO with both worn meshes: `MODL` (male) and
    /// `MOD3` (female). Pass `""` for the female slot to model the 144 of
    /// FalloutNV.esm's 389 ARMOs that author only one mesh.
    fn fnv_armor_gendered(model_path: &str, female_model_path: &str) -> ItemRecord {
        ItemRecord {
            form_id: 0x0001_FFFF,
            common: CommonItemFields {
                model_path: model_path.to_string(),
                ..Default::default()
            },
            kind: ItemKind::Armor {
                female_model_path: female_model_path.to_string(),
                biped_flags: 0x0004,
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

    /// #3416 (FNV-2026-08-27-D4-01) — the legacy arm ignored its own
    /// `gender` parameter and always returned `MODL`, so every female
    /// wearer of a two-mesh FO3/FNV/Oblivion armour got the male body.
    /// `ArmorWhiteGloveSociety`'s real pair, from `FalloutNV.esm`.
    #[test]
    fn legacy_armo_selects_the_female_mesh_for_a_female_wearer() {
        let idx = empty_index();
        let armor = fnv_armor_gendered(r"armor\tuxedo\tuxedo_M.NIF", r"armor\tuxedo\tuxedo_F.NIF");
        for game in [GameKind::Fallout3NV, GameKind::Oblivion] {
            assert_eq!(
                resolve_armor_meshes(&armor, Gender::Female, 0, &idx, game),
                vec![r"armor\tuxedo\tuxedo_F.NIF"],
                "{game:?}: a female wearer must get MOD3"
            );
            assert_eq!(
                resolve_armor_meshes(&armor, Gender::Male, 0, &idx, game),
                vec![r"armor\tuxedo\tuxedo_M.NIF"],
                "{game:?}: a male wearer must still get MODL"
            );
        }
    }

    /// 144 of `FalloutNV.esm`'s 389 ARMOs author no `MOD3` at all — one
    /// mesh for both genders is a legitimate authoring choice, so an empty
    /// female slot falls back to `MODL` rather than resolving nothing.
    #[test]
    fn legacy_armo_without_mod3_falls_back_to_the_male_mesh() {
        let idx = empty_index();
        let armor = fnv_armor(r"armor\papakhan\papakhan.NIF");
        assert_eq!(
            resolve_armor_meshes(&armor, Gender::Female, 0, &idx, GameKind::Fallout3NV),
            vec![r"armor\papakhan\papakhan.NIF"],
        );
    }

    /// The single-path wrapper the spawn pipeline calls must inherit the
    /// selection — it is the entry point `npc_spawn` actually uses.
    #[test]
    fn resolve_armor_mesh_wrapper_is_gender_aware_too() {
        let idx = empty_index();
        let armor = fnv_armor_gendered(
            r"armor\combatarmor\m\mark2combat.NIF",
            r"armor\combatarmor\f\mark2combatf.NIF",
        );
        assert_eq!(
            resolve_armor_mesh(&armor, Gender::Female, 0, &idx, GameKind::Fallout3NV),
            Some(r"armor\combatarmor\f\mark2combatf.NIF"),
        );
    }

    /// Skyrim+ must be untouched: `MOD3` is never authored on those ARMOs
    /// (the per-gender split moved to `ArmaRecord::{male,female}_biped_model`)
    /// and the parser leaves the field empty there by construction.
    #[test]
    fn skyrim_path_ignores_the_legacy_female_slot() {
        let nord_race = 0x0001_3746;
        let mut armor = skyrim_armor(vec![0x0000_0D67]);
        if let ItemKind::Armor {
            ref mut female_model_path,
            ..
        } = armor.kind
        {
            // Even if something authored one, the Skyrim arm must not read it.
            *female_model_path = r"should\never\be\used.nif".to_string();
        }
        let mut idx = empty_index();
        idx.armor_addons.insert(
            0x0000_0D67,
            arma_for_race(0x0000_0D67, nord_race, vec![], "male.nif", "female.nif"),
        );
        assert_eq!(
            resolve_armor_meshes(&armor, Gender::Female, nord_race, &idx, GameKind::Skyrim),
            vec!["female.nif"],
        );
    }

    fn skyrim_armor(armatures: Vec<u32>) -> ItemRecord {
        ItemRecord {
            form_id: 0x0001_AAAA,
            common: CommonItemFields::default(),
            kind: ItemKind::Armor {
                female_model_path: String::new(),
                biped_flags: 0x0004,
                dt: 0.0,
                dr: 0,
                health: 0,
                armor_rating_x100: 0,
                equip_type: 0,
                armor_type: Some(1),
                armatures,
            },
        }
    }

    fn arma_for_race(
        form_id: u32,
        race: u32,
        additional: Vec<u32>,
        male: &str,
        female: &str,
    ) -> ArmaRecord {
        ArmaRecord {
            form_id,
            editor_id: String::new(),
            // #3411/#5358 — `0` pins the zero-mask arm on purpose. This
            // comment used to justify it with "Skyrim's ARMA record has no
            // biped-slot field at all; 0 of 766 carry a non-zero mask" —
            // that was the `BODT` misread: all 766 author the pre-BOD2
            // body template, which the parser dropped. Real Skyrim addons
            // decode masks now, so masked fixtures for this index shape
            // should author one; `0` here keeps the "unauthored mask is no
            // claim, never gated" arm (`zero_mask_armas_are_never_gated`)
            // exercised alongside them.
            biped_flags: 0,
            general_flags: 0,
            dt: 0,
            dr: 0,
            race_form_id: race,
            male_biped_model: male.to_string(),
            female_biped_model: female.to_string(),
            additional_races: additional,
        }
    }

    fn empty_index() -> EsmIndex {
        EsmIndex {
            game: GameKind::Skyrim,
            ..Default::default()
        }
    }

    #[test]
    fn fnv_returns_armo_modl_directly() {
        let armor = fnv_armor(r"armor\dressclothes\dressm.nif");
        let idx = EsmIndex {
            game: GameKind::Fallout3NV,
            ..Default::default()
        };
        let path = resolve_armor_mesh(&armor, Gender::Male, 0, &idx, GameKind::Fallout3NV);
        assert_eq!(path, Some(r"armor\dressclothes\dressm.nif"));
    }

    #[test]
    fn fnv_empty_modl_returns_none() {
        let armor = fnv_armor("");
        let idx = EsmIndex {
            game: GameKind::Fallout3NV,
            ..Default::default()
        };
        assert_eq!(
            resolve_armor_mesh(&armor, Gender::Male, 0, &idx, GameKind::Fallout3NV),
            None
        );
    }

    /// #3357 — the race default skin is the case the single-`Option`
    /// resolver got wrong. `SkinNaked` (`0x00000D64`) carries 25 ARMAs and
    /// its `BOD2` is the union `Head|Body|Hands|Feet`; three addons match
    /// any given human race. `NakedFeet` sorts first in the armature list,
    /// so the old resolver returned a *feet* NIF for the whole skin layer —
    /// 2,068 of 5,118 vanilla Skyrim NPCs rendered with no torso and no
    /// hands. FormIDs and mesh paths below are the real vanilla values.
    #[test]
    fn skyrim_skin_resolves_every_race_matching_arma() {
        let nord_race = 0x0001_3746;
        let generic_human = 0x0000_0019;
        let armor = skyrim_armor(vec![0x0000_0D6E, 0x0000_0D6C, 0x0000_0D67]);
        let mut idx = empty_index();
        // Authored order: Feet, Hands, Torso — all three reach Nord via
        // `additional_races`, exactly as SkinNaked does.
        for (fid, male, female) in [
            (
                0x0000_0D6E_u32,
                r"Actors\Character\Character Assets\MaleFeet_1.nif",
                r"Actors\Character\Character Assets\FemaleFeet_1.nif",
            ),
            (
                0x0000_0D6C,
                r"Actors\Character\Character Assets\MaleHands_1.nif",
                r"Actors\Character\Character Assets\FemaleHands_1.nif",
            ),
            (
                0x0000_0D67,
                r"Actors\Character\Character Assets\MaleBody_1.NIF",
                r"Actors\Character\Character Assets\FemaleBody_1.nif",
            ),
        ] {
            idx.armor_addons.insert(
                fid,
                arma_for_race(fid, generic_human, vec![nord_race], male, female),
            );
        }

        let paths = resolve_armor_meshes(&armor, Gender::Male, nord_race, &idx, GameKind::Skyrim);
        assert_eq!(
            paths,
            vec![
                r"Actors\Character\Character Assets\MaleFeet_1.nif",
                r"Actors\Character\Character Assets\MaleHands_1.nif",
                r"Actors\Character\Character Assets\MaleBody_1.NIF",
            ],
            "all three race-matching addons must contribute a mesh, in authored \
             order — returning only the first leaves torso and hands bare (#3357)"
        );

        // The thin wrapper still yields one path for callers that want one.
        assert_eq!(
            resolve_armor_mesh(&armor, Gender::Male, nord_race, &idx, GameKind::Skyrim),
            Some(r"Actors\Character\Character Assets\MaleFeet_1.nif")
        );
    }

    /// #5510 — a Skyrim addon with a male biped model and no female one
    /// (`MOD2` without `MOD3`: 172 of Skyrim.esm's 766 ARMAs) draws its male
    /// mesh on a female wearer, per the CK ("If the biped model for female
    /// is not defined, it will use the biped model for male"). A female
    /// model, when authored, still wins; the fallback applies on both
    /// resolution passes, and not on FO4+ where no such rule is sourced.
    #[test]
    fn skyrim_female_wearer_falls_back_to_the_male_biped_model() {
        let nord_race = 0x0001_3746;
        let armor = skyrim_armor(vec![0x0001_0001, 0x0001_0002]);
        let mut idx = empty_index();
        idx.armor_addons.insert(
            0x0001_0001,
            arma_for_race(0x0001_0001, nord_race, vec![], r"Armor\Stormcloak\BootsM_1.nif", ""),
        );
        idx.armor_addons.insert(
            0x0001_0002,
            arma_for_race(
                0x0001_0002,
                nord_race,
                vec![],
                r"Armor\Stormcloak\CuirassM_1.nif",
                r"Armor\Stormcloak\CuirassF_1.nif",
            ),
        );

        assert_eq!(
            resolve_armor_meshes(&armor, Gender::Female, nord_race, &idx, GameKind::Skyrim),
            vec![
                r"Armor\Stormcloak\BootsM_1.nif",
                r"Armor\Stormcloak\CuirassF_1.nif",
            ],
            "male-only addon falls back to its male mesh; an authored female mesh wins"
        );
        assert_eq!(
            resolve_armor_meshes(&armor, Gender::Male, nord_race, &idx, GameKind::Skyrim),
            vec![
                r"Armor\Stormcloak\BootsM_1.nif",
                r"Armor\Stormcloak\CuirassM_1.nif",
            ]
        );

        // Pass 2 (no race match): the first addon with a usable mesh for the
        // wearer — the male-only shield now qualifies for a female.
        assert_eq!(
            resolve_armor_meshes(&armor, Gender::Female, 0xDEAD, &idx, GameKind::Skyrim),
            vec![r"Armor\Stormcloak\BootsM_1.nif"]
        );

        // FO4 has no sourced fallback rule: the strict reading stays.
        assert_eq!(
            resolve_armor_meshes(&armor, Gender::Female, nord_race, &idx, GameKind::Fallout4),
            vec![r"Armor\Stormcloak\CuirassF_1.nif"]
        );
    }

    /// Several ARMAs can legitimately name one NIF; spawning it twice would
    /// double-draw the same geometry.
    #[test]
    fn skyrim_duplicate_arma_paths_are_deduped() {
        let nord_race = 0x0001_3746;
        let armor = skyrim_armor(vec![0xA1, 0xA2]);
        let mut idx = empty_index();
        idx.armor_addons.insert(
            0xA1,
            arma_for_race(0xA1, nord_race, vec![], "shared.nif", "shared_f.nif"),
        );
        idx.armor_addons.insert(
            0xA2,
            arma_for_race(0xA2, nord_race, vec![], "shared.nif", "shared_f.nif"),
        );
        assert_eq!(
            resolve_armor_meshes(&armor, Gender::Male, nord_race, &idx, GameKind::Skyrim),
            vec!["shared.nif"]
        );
    }

    /// A single-region item still yields exactly one mesh — the common case
    /// must not change shape.
    #[test]
    fn skyrim_single_region_armor_still_yields_one_mesh() {
        let nord_race = 0x0001_3746;
        let armor = skyrim_armor(vec![0xB1]);
        let mut idx = empty_index();
        idx.armor_addons.insert(
            0xB1,
            arma_for_race(0xB1, nord_race, vec![], "cuirass_m.nif", "cuirass_f.nif"),
        );
        assert_eq!(
            resolve_armor_meshes(&armor, Gender::Male, nord_race, &idx, GameKind::Skyrim),
            vec!["cuirass_m.nif"]
        );
    }

    /// The no-race-match fallback stays single-valued: without a race match
    /// there is no evidence the remaining addons are meant for this actor,
    /// and returning all of them would stack unrelated meshes.
    #[test]
    fn skyrim_fallback_without_race_match_stays_single() {
        let armor = skyrim_armor(vec![0xC1, 0xC2]);
        let mut idx = empty_index();
        idx.armor_addons.insert(
            0xC1,
            arma_for_race(0xC1, 0x999, vec![], "first.nif", "f.nif"),
        );
        idx.armor_addons.insert(
            0xC2,
            arma_for_race(0xC2, 0x999, vec![], "second.nif", "s.nif"),
        );
        assert_eq!(
            resolve_armor_meshes(&armor, Gender::Male, 0x0001_3746, &idx, GameKind::Skyrim),
            vec!["first.nif"]
        );
    }

    /// Legacy games have no ARMA dispatch — one record, one mesh.
    #[test]
    fn fnv_yields_at_most_one_mesh() {
        let armor = fnv_armor(r"armor\dressclothes\dressm.nif");
        let idx = EsmIndex {
            game: GameKind::Fallout3NV,
            ..Default::default()
        };
        assert_eq!(
            resolve_armor_meshes(&armor, Gender::Male, 0, &idx, GameKind::Fallout3NV),
            vec![r"armor\dressclothes\dressm.nif"]
        );
        assert!(
            resolve_armor_meshes(&fnv_armor(""), Gender::Male, 0, &idx, GameKind::Fallout3NV)
                .is_empty()
        );
    }

    #[test]
    fn skyrim_picks_race_matched_arma_male() {
        let nord_race = 0x0001_3746;
        let armor = skyrim_armor(vec![0xAA, 0xBB]);
        let mut idx = empty_index();
        // Beast-race ARMA — wrong race, should be skipped.
        idx.armor_addons.insert(
            0xAA,
            arma_for_race(
                0xAA,
                0x0001_3744, /* Khajiit */
                vec![],
                "beast_m.nif",
                "beast_f.nif",
            ),
        );
        // Human ARMA — matches via primary RNAM.
        idx.armor_addons.insert(
            0xBB,
            arma_for_race(0xBB, nord_race, vec![], "human_m.nif", "human_f.nif"),
        );
        let path = resolve_armor_mesh(&armor, Gender::Male, nord_race, &idx, GameKind::Skyrim);
        assert_eq!(path, Some("human_m.nif"));
    }

    #[test]
    fn skyrim_picks_via_additional_races() {
        let imperial_race = 0x0001_3741;
        let nord_race = 0x0001_3746;
        let armor = skyrim_armor(vec![0xCC]);
        let mut idx = empty_index();
        // Primary RNAM is Nord, but Imperial is in additional_races.
        idx.armor_addons.insert(
            0xCC,
            arma_for_race(
                0xCC,
                nord_race,
                vec![imperial_race],
                "shared_m.nif",
                "shared_f.nif",
            ),
        );
        let path = resolve_armor_mesh(
            &armor,
            Gender::Female,
            imperial_race,
            &idx,
            GameKind::Skyrim,
        );
        assert_eq!(
            path,
            Some("shared_f.nif"),
            "additional_races membership must count as a race match"
        );
    }

    #[test]
    fn skyrim_falls_back_to_first_arma_when_no_race_match() {
        let nord_race = 0x0001_3746;
        let unknown_race = 0xDEAD_BEEF;
        let armor = skyrim_armor(vec![0xDD, 0xEE]);
        let mut idx = empty_index();
        idx.armor_addons.insert(
            0xDD,
            arma_for_race(0xDD, nord_race, vec![], "first_m.nif", "first_f.nif"),
        );
        idx.armor_addons.insert(
            0xEE,
            arma_for_race(0xEE, nord_race, vec![], "second_m.nif", "second_f.nif"),
        );
        // Actor race doesn't match either ARMA — fallback to first.
        let path = resolve_armor_mesh(&armor, Gender::Male, unknown_race, &idx, GameKind::Skyrim);
        assert_eq!(path, Some("first_m.nif"));
    }

    #[test]
    fn skyrim_no_armatures_returns_none() {
        let armor = skyrim_armor(Vec::new());
        let idx = empty_index();
        assert_eq!(
            resolve_armor_mesh(&armor, Gender::Male, 0, &idx, GameKind::Skyrim),
            None
        );
    }

    #[test]
    fn skyrim_dangling_arma_refs_skipped() {
        let armor = skyrim_armor(vec![0x_BAAD_F00D]);
        let idx = empty_index();
        assert_eq!(
            resolve_armor_mesh(&armor, Gender::Male, 0, &idx, GameKind::Skyrim),
            None,
            "ARMA refs that don't resolve in the index must be skipped \
             rather than panic"
        );
    }

    // ── expand_leveled_form_id (M41 Phase 2 LVLI dispatch) ──────────

    use crate::esm::records::container::{LeveledEntry, LeveledList};

    fn add_armo(idx: &mut EsmIndex, fid: u32) {
        idx.items.insert(fid, skyrim_armor(vec![]));
    }

    fn add_lvli(idx: &mut EsmIndex, fid: u32, flags: u8, entries: Vec<(u16, u32, u16)>) {
        idx.leveled_items.insert(
            fid,
            LeveledList {
                creature_template: None,
                marker_script: None,
                form_id: fid,
                editor_id: String::new(),
                chance_none: 0,
                chance_none_global: None,
                flags,
                entries: entries
                    .into_iter()
                    .map(|(level, form_id, count)| LeveledEntry {
                        level,
                        form_id,
                        count,
                        condition: None,
                    })
                    .collect(),
            },
        );
    }

    #[test]
    fn leveled_loot_preserves_nested_quantities_and_non_equipment_leaves() {
        let mut index = empty_index();
        add_lvli(&mut index, 1, 0x04, vec![(1, 2, 3), (1, 30, 5)]);
        add_lvli(&mut index, 2, 0, vec![(1, 10, 2), (5, 20, 4), (20, 40, 1)]);
        let mut out = Vec::new();
        expand_leveled_loot(1, 2, 5, &index, &|_| None, &mut out);
        assert_eq!(out, vec![(20, 24), (30, 10)]);
    }

    #[test]
    fn leveled_loot_rejects_empty_ineligible_and_cyclic_branches() {
        let mut index = empty_index();
        add_lvli(
            &mut index,
            1,
            0x04,
            vec![(1, 1, 1), (1, 2, 0), (20, 3, 1), (1, 4, 1)],
        );
        add_lvli(&mut index, 4, 0, vec![(1, 5, 1)]);
        index.leveled_items.get_mut(&4).unwrap().chance_none = 100;
        let mut out = Vec::new();
        expand_leveled_loot(1, 1, 5, &index, &|_| None, &mut out);
        assert!(out.is_empty());
        expand_leveled_loot(99, 0, 5, &index, &|_| None, &mut out);
        assert!(out.is_empty());
    }

    /// #7830 — a Scrounger list ships `LVLD` 0 with a global at 100 (never): it must be empty until the perk's script
    /// sets the global lower, and a Fortune Finder list (`LVLD` 100, global 100) must fill once it does.
    #[test]
    fn a_chance_none_global_decides_whether_a_list_yields() {
        const GLOBAL: u32 = 0x77;
        let mut index = empty_index();
        add_lvli(&mut index, 1, 0, vec![(1, 20, 4)]);
        add_lvli(&mut index, 2, 0, vec![(1, 30, 1)]);
        for (list, authored) in [(1, 0), (2, 100)] {
            let list = index.leveled_items.get_mut(&list).unwrap();
            list.chance_none = authored;
            list.chance_none_global = Some(GLOBAL);
        }
        index.globals.insert(
            GLOBAL,
            crate::esm::records::GlobalRecord {
                form_id: GLOBAL,
                editor_id: "ScroungerOdds".into(),
                value: crate::esm::records::SettingValue::Float(100.0),
            },
        );
        let yields = |list: u32, live: Option<f32>| {
            let mut out = Vec::new();
            expand_leveled_loot(list, 1, 5, &index, &|id| live.filter(|_| id == GLOBAL), &mut out);
            !out.is_empty()
        };
        // The shipped 100 empties both, whatever the authored `LVLD` says.
        assert!(!yields(1, None) && !yields(2, None));
        // The perk's script sets the odds to 25: the walker rolls no partial chance, so both produce.
        assert!(yields(1, Some(25.0)) && yields(2, Some(25.0)));
        // A script putting it back to 100 empties them again.
        assert!(!yields(1, Some(100.0)));
        // A conditioned expansion reads the same global.
        let mut rows = Vec::new();
        expand_conditioned_loot(2, 1, 5, &index, None, &|_| Some(25.0), &mut rows);
        assert_eq!(rows, vec![(30, 1, None)]);
    }

    #[test]
    fn leveled_loot_saturates_counts_without_expanding_each_copy() {
        let mut index = empty_index();
        add_lvli(&mut index, 1, 0x02, vec![(1, 2, u16::MAX)]);
        let mut out = Vec::new();
        expand_leveled_loot(1, u32::MAX, 1, &index, &|_| None, &mut out);
        assert_eq!(out, vec![(2, u32::MAX)]);
    }

    /// Direct ARMO ref passes through: the resolver pushes the form ID
    /// verbatim and recursion never happens.
    #[test]
    fn expand_leveled_direct_armo_passthrough() {
        let mut idx = empty_index();
        add_armo(&mut idx, 0x0011_1111);
        let mut out = Vec::new();
        expand_leveled_form_id(0x0011_1111, 10, &idx, &mut out);
        assert_eq!(out, vec![0x0011_1111]);
    }

    /// Single-level LVLI with one ARMO entry: resolver picks the
    /// only eligible entry and returns the ARMO form ID.
    #[test]
    fn expand_leveled_single_entry_lvli() {
        let mut idx = empty_index();
        add_armo(&mut idx, 0x0022_2222);
        add_lvli(&mut idx, 0x0033_3333, 0, vec![(1, 0x0022_2222, 1)]);
        let mut out = Vec::new();
        expand_leveled_form_id(0x0033_3333, 10, &idx, &mut out);
        assert_eq!(out, vec![0x0022_2222]);
    }

    /// Level-gated pick: actor_level=5 sees only the level≤5 entries;
    /// the highest-eligible (level=5) wins over level=1.
    #[test]
    fn expand_leveled_picks_highest_eligible() {
        let mut idx = empty_index();
        add_armo(&mut idx, 0x0044_4444); // level 1
        add_armo(&mut idx, 0x0055_5555); // level 5
        add_armo(&mut idx, 0x0066_6666); // level 20 (gated out)
        add_lvli(
            &mut idx,
            0x0077_7777,
            0,
            vec![
                (1, 0x0044_4444, 1),
                (5, 0x0055_5555, 1),
                (20, 0x0066_6666, 1),
            ],
        );
        let mut out = Vec::new();
        expand_leveled_form_id(0x0077_7777, 5, &idx, &mut out);
        assert_eq!(out, vec![0x0055_5555], "highest eligible (level=5) wins");
    }

    /// Below-floor actor: no entry has `level ≤ actor_level` → empty result.
    #[test]
    fn expand_leveled_actor_below_floor_returns_empty() {
        let mut idx = empty_index();
        add_armo(&mut idx, 0x0088_8888);
        add_lvli(&mut idx, 0x0099_9999, 0, vec![(10, 0x0088_8888, 1)]);
        let mut out = Vec::new();
        expand_leveled_form_id(0x0099_9999, 5, &idx, &mut out);
        assert!(
            out.is_empty(),
            "actor_level=5 with floor=10 must produce no equip"
        );
    }

    /// #3217 — TES5 LVLF bit 1 means "calculate for each item in count",
    /// not "Use All". A level-tier ladder with that flag still selects one
    /// highest eligible tier instead of equipping the whole ladder.
    #[test]
    fn expand_leveled_calculate_each_item_still_picks_one_tier() {
        let mut idx = empty_index();
        add_armo(&mut idx, 0x00AA_AAAA);
        add_armo(&mut idx, 0x00BB_BBBB);
        add_armo(&mut idx, 0x00DD_DDDD);
        add_lvli(
            &mut idx,
            0x00CC_CCCC,
            0x03, // calculate-from-all-levels + calculate-for-each-item
            vec![
                (1, 0x00AA_AAAA, 1),
                (4, 0x00BB_BBBB, 1),
                (7, 0x00DD_DDDD, 1),
            ],
        );
        let mut out = Vec::new();
        expand_leveled_form_id(0x00CC_CCCC, 5, &idx, &mut out);
        assert_eq!(out, vec![0x00BB_BBBB]);
    }

    /// #3217 — the real-world shape (`dunIronbindBeemJa`'s outfit) that
    /// motivated this fix: a `flags = 0x03` tier ladder whose entries are
    /// themselves `flags = 0x03` enchant-variant sublists. Treating `0x02`
    /// as multi-pick multiplied the two levels of expansion together
    /// (18 tiers × 5 variants → hundreds of items on one actor); with only
    /// `0x04` triggering multi-pick, both levels single-pick and the whole
    /// outfit slot resolves to exactly one item.
    #[test]
    fn expand_leveled_nested_tier_ladders_do_not_combinatorially_explode() {
        let mut idx = empty_index();
        // Five enchant variants for the tier the actor's level actually
        // reaches (level 4) — a `0x03` sublist, same as the tier itself.
        for variant in 0..5u32 {
            add_armo(&mut idx, 0x00A0_0000 + variant);
        }
        add_lvli(
            &mut idx,
            0x00B0_0000, // tier-4 enchant sublist
            0x03,
            (0..5u32)
                .map(|variant| (1, 0x00A0_0000 + variant, 1))
                .collect(),
        );
        // A second tier the actor's level does NOT reach, to prove the
        // outer ladder still single-picks instead of unioning tiers.
        add_lvli(&mut idx, 0x00C0_0000, 0x03, vec![(1, 0x00A0_0000, 1)]);
        add_lvli(
            &mut idx,
            0x00D0_0000, // outer tier ladder
            0x03,
            vec![(1, 0x00C0_0000, 1), (4, 0x00B0_0000, 1)],
        );
        let mut out = Vec::new();
        expand_leveled_form_id(0x00D0_0000, 5, &idx, &mut out);
        assert_eq!(
            out.len(),
            1,
            "nested 0x03 ladders must single-pick at every level, not multiply: got {out:?}"
        );
    }

    #[test]
    fn expand_leveled_use_all_flag_lands_all_eligible() {
        let mut idx = empty_index();
        add_armo(&mut idx, 0x00CC_CCCC);
        add_armo(&mut idx, 0x00DD_DDDD);
        add_lvli(
            &mut idx,
            0x00EE_EEEE,
            0x04, // TES5 LVLF Use All
            vec![(1, 0x00CC_CCCC, 1), (1, 0x00DD_DDDD, 1)],
        );
        let mut out = Vec::new();
        expand_leveled_form_id(0x00EE_EEEE, 10, &idx, &mut out);
        assert_eq!(out, vec![0x00CC_CCCC, 0x00DD_DDDD]);
    }

    /// Nested LVLI: an outer list whose pick is itself a leveled list
    /// recurses correctly to the inner ARMO.
    #[test]
    fn expand_leveled_nested_lvli_recurses() {
        let mut idx = empty_index();
        add_armo(&mut idx, 0x00DD_DDDD);
        add_lvli(&mut idx, 0x00EE_EEEE, 0, vec![(1, 0x00DD_DDDD, 1)]);
        // Outer LVLI: single entry pointing at the inner LVLI.
        add_lvli(&mut idx, 0x00FF_FFFF, 0, vec![(1, 0x00EE_EEEE, 1)]);
        let mut out = Vec::new();
        expand_leveled_form_id(0x00FF_FFFF, 10, &idx, &mut out);
        assert_eq!(
            out,
            vec![0x00DD_DDDD],
            "nested LVLI must resolve to the innermost ARMO"
        );
    }

    /// Regression for #3340: a terminal base item sitting exactly at the
    /// depth boundary is collected, not discarded.
    ///
    /// Pre-fix the `depth >= LVLI_MAX_DEPTH` guard ran *before* the
    /// `index.items` push, so the leaf of a chain whose final hop lands at
    /// depth 8 was thrown away even though pushing it costs no further
    /// recursion. Build the deepest possible chain — `LVLI_MAX_DEPTH`
    /// nested lists, so the ARMO is reached at `depth == LVLI_MAX_DEPTH`.
    #[test]
    fn expand_leveled_base_item_at_depth_boundary_is_kept() {
        let mut idx = empty_index();
        add_armo(&mut idx, 0x00AA_AAAA);

        // Chain of LVLI_MAX_DEPTH lists: list[i] at depth i, so list[0] is
        // entered at depth 0 and the ARMO it bottoms out in is reached at
        // depth LVLI_MAX_DEPTH.
        let list_fid = |i: u32| 0x0100_0000 + i;
        for i in 0..LVLI_MAX_DEPTH {
            let target = if i + 1 < LVLI_MAX_DEPTH {
                list_fid(i + 1)
            } else {
                0x00AA_AAAA
            };
            add_lvli(&mut idx, list_fid(i), 0, vec![(1, target, 1)]);
        }

        let mut out = Vec::new();
        expand_leveled_form_id(list_fid(0), 10, &idx, &mut out);
        assert_eq!(
            out,
            vec![0x00AA_AAAA],
            "a base item reached at exactly LVLI_MAX_DEPTH must be collected — \
             the cap bounds LVLI->LVLI recursion, not terminal leaves (#3340)"
        );
    }

    /// The #3340 reordering must not weaken the cycle guard: a cycle runs
    /// through `leveled_items`, never through `items`, so moving the item
    /// push above the depth check cannot make one spin. One extra LVLI hop
    /// past the boundary still stops with nothing collected.
    #[test]
    fn expand_leveled_lvli_past_depth_boundary_still_stops() {
        let mut idx = empty_index();
        add_armo(&mut idx, 0x00BB_BBBB);
        let list_fid = |i: u32| 0x0200_0000 + i;
        // One list deeper than the previous test: the ARMO now sits at
        // depth LVLI_MAX_DEPTH + 1, behind a list entered at the cap.
        for i in 0..=LVLI_MAX_DEPTH {
            let target = if i < LVLI_MAX_DEPTH {
                list_fid(i + 1)
            } else {
                0x00BB_BBBB
            };
            add_lvli(&mut idx, list_fid(i), 0, vec![(1, target, 1)]);
        }

        let mut out = Vec::new();
        expand_leveled_form_id(list_fid(0), 10, &idx, &mut out);
        assert!(
            out.is_empty(),
            "an LVLI reached at the cap must not expand further (#3340)"
        );
    }

    /// Regression for #3341: FNV-unique non-item leaves are classified by
    /// `non_item_leaf_kind` so the drop is visible to a future loot
    /// consumer, while expansion behaviour is unchanged (they stay dropped).
    #[test]
    fn non_item_leaves_are_classified_but_still_dropped() {
        use crate::esm::records::MinimalEsmRecord;

        let mut idx = empty_index();
        let ccrd = 0x00C0_0001;
        let cmny = 0x00C0_0002;
        let unknown = 0x00C0_0003;
        idx.caravan_cards.insert(ccrd, MinimalEsmRecord::default());
        idx.caravan_money.insert(cmny, MinimalEsmRecord::default());

        assert_eq!(non_item_leaf_kind(ccrd, &idx), Some("CCRD (caravan card)"));
        assert_eq!(non_item_leaf_kind(cmny, &idx), Some("CMNY (caravan money)"));
        assert_eq!(
            non_item_leaf_kind(unknown, &idx),
            None,
            "a genuinely unknown form ID stays silent — the caller already logs it"
        );

        // Behaviour is unchanged: still not expanded into the outfit.
        let mut out = Vec::new();
        expand_leveled_form_id(ccrd, 10, &idx, &mut out);
        expand_leveled_form_id(cmny, 10, &idx, &mut out);
        assert!(
            out.is_empty(),
            "caravan cards / money are not equippable — #3341 adds a log, not a behaviour change"
        );
    }

    /// Recursion cap at LVLI_MAX_DEPTH: a circular self-reference
    /// returns without panic instead of stack-overflowing.
    #[test]
    fn expand_leveled_circular_reference_caps_at_max_depth() {
        let mut idx = empty_index();
        // Self-referencing LVLI — entry points back at itself.
        add_lvli(&mut idx, 0x0123_4567, 0, vec![(1, 0x0123_4567, 1)]);
        let mut out = Vec::new();
        // No panic, no infinite recursion. Output is empty (the cap
        // hits before any base ARMO is reached).
        expand_leveled_form_id(0x0123_4567, 10, &idx, &mut out);
        assert!(out.is_empty());
    }

    /// Unknown form IDs (neither ARMO nor LVLI in the index) are
    /// silently skipped — handles WEAP / KEYM / NOTE references that
    /// the dispatch hasn't categorised yet, plus load-order conflicts.
    #[test]
    fn expand_leveled_unknown_form_id_silently_skipped() {
        let idx = empty_index();
        let mut out = Vec::new();
        expand_leveled_form_id(0x0DEA_DEAD, 10, &idx, &mut out);
        assert!(out.is_empty());
    }

    // ── TPLT inventory inheritance (FNV PowderGangers / NCRTroopers)

    use crate::esm::records::actor::{NpcInventoryEntry, NpcRecord};

    fn npc_with(form_id: u32, edid: &str) -> NpcRecord {
        NpcRecord {
            form_id,
            editor_id: edid.to_string(),
            full_name: String::new(),
            model_path: String::new(),
            race_form_id: 0,
            class_form_id: 0,
            voice_form_id: 0,
            factions: Vec::new(),
            inventory: Vec::new(),
            default_outfit: None,
            ai_packages: Vec::new(),
            default_package_list: None,
            death_item_form_id: 0,
            level: 1,
            disposition_base: 50,
            acbs_flags: 0,
            has_script: false,
            script_form_id: 0,
            script_instance: None,
            face_morphs: None,
            runtime_facegen: None,
            template_form_id: 0,
            template_flags: 0,
            template_actors: [0; 13],
            ..Default::default()
        }
    }

    #[test]
    fn no_template_passes_through_own_inventory() {
        let mut npc = npc_with(0x0010_0001, "BaseNPC");
        npc.inventory.push(NpcInventoryEntry {
            item_form_id: 0xAAAA,
            count: 1,
            condition: None,
        });
        let idx = empty_index();
        let inv = resolve_inherited_inventory(&npc, 1, &idx);
        assert_eq!(inv.len(), 1);
        assert_eq!(inv[0].item_form_id, 0xAAAA);
    }

    /// #5498 — FO4 TPTA: a non-zero per-flag Template Actor overrides the
    /// default TPLT for that one flag. The census shape: 763 Fallout4.esm
    /// records (e.g. `EncBoSSoldier07PowerArmorLegendary`, Inventory →
    /// `EncBoS_PowerArmor_Auto_Template` instead of the non-PA
    /// `EncBoSSoldierTemplate`) resolved through TPLT and spawned with the
    /// wrong gear.
    #[test]
    fn tpta_entry_overrides_tplt_for_its_flag() {
        let mut shell = npc_with(0x0100_0001, "EncShell");
        shell.template_form_id = 0x0100_0002; // TPLT: the default template
        shell.template_flags = TEMPLATE_FLAG_USE_INVENTORY | TEMPLATE_FLAG_USE_STATS;
        // Inventory (bit 8) overridden to the PA template; Stats (bit 1)
        // keeps the default.
        shell.template_actors[8] = 0x0100_0003;

        let mut default_tpl = npc_with(0x0100_0002, "DefaultTemplate");
        default_tpl.inventory.push(NpcInventoryEntry {
            item_form_id: 0xDDDD,
            count: 1,
            condition: None,
        });
        default_tpl.level = 10;
        let mut pa_tpl = npc_with(0x0100_0003, "PowerArmorTemplate");
        pa_tpl.inventory.push(NpcInventoryEntry {
            item_form_id: 0xBBBB,
            count: 2,
            condition: None,
        });
        pa_tpl.level = 5;

        let mut idx = empty_index();
        idx.npcs.insert(default_tpl.form_id, default_tpl);
        idx.npcs.insert(pa_tpl.form_id, pa_tpl);

        let inv = resolve_inherited_inventory(&shell, 1, &idx);
        assert_eq!(
            inv.iter().map(|e| e.item_form_id).collect::<Vec<_>>(),
            vec![0xBBBB],
            "the Inventory flag must resolve through its TPTA entry"
        );
        let resolved = ResolvedNpc::resolve(&shell, &idx);
        assert_eq!(
            resolved.stats.level, 10,
            "an un-overridden flag keeps the default TPLT"
        );
    }

    /// #5498 — a record can author a per-flag template with no TPLT at
    /// all (1 vanilla FO4 record). Pre-fix the `template_form_id == 0`
    /// gate meant it inherited nothing.
    #[test]
    fn tpta_entry_without_tplt_still_inherits() {
        let mut shell = npc_with(0x0100_0011, "TptaOnly");
        shell.template_form_id = 0;
        shell.template_flags = TEMPLATE_FLAG_USE_INVENTORY;
        shell.template_actors[8] = 0x0100_0012;

        let mut base = npc_with(0x0100_0012, "Base");
        base.inventory.push(NpcInventoryEntry {
            item_form_id: 0xEEEE,
            count: 1,
            condition: None,
        });
        let mut idx = empty_index();
        idx.npcs.insert(base.form_id, base);

        let inv = resolve_inherited_inventory(&shell, 1, &idx);
        assert_eq!(inv.len(), 1);
        assert_eq!(inv[0].item_form_id, 0xEEEE);
    }

    /// #5498 real-data pin — `EncBoSSoldier07PowerArmorLegendary` authors
    /// TPTA Inventory = `EncBoS_PowerArmor_Auto_Template` (the PA gear)
    /// while TPLT is the non-PA `EncBoSSoldierTemplate`; pre-fix the
    /// legendary spawned without power armor. Gated on the installed
    /// FO4 data.
    #[test]
    #[ignore = "needs FO4 game data on disk"]
    fn installed_fo4_tpta_resolves_the_power_armor_inventory() {
        let bytes = std::fs::read(crate::esm::test_paths::fo4_esm()).expect("read Fallout4.esm");
        let index = crate::esm::records::parse_esm(&bytes).expect("parse");
        let shell = index
            .npcs
            .values()
            .find(|npc| npc.editor_id == "EncBoSSoldier07PowerArmorLegendary")
            .expect("record exists")
            .clone();
        // The record's own TPTA Inventory slot must name the PA template.
        assert_ne!(
            shell.template_actors[8], 0,
            "fixture premise: TPTA Inventory entry is authored"
        );
        let resolved = ResolvedNpc::resolve(&shell, &index);
        assert_eq!(
            resolved.inventory.form_id, shell.template_actors[8],
            "Inventory must resolve through the TPTA entry, not TPLT"
        );
        let tpl = index.npcs.get(&shell.template_actors[8]);
        assert!(
            tpl.is_some_and(|tpl| tpl
                .editor_id
                .contains("PowerArmor")),
            "the TPTA target is the PA template"
        );
    }

    #[test]
    fn template_flag_clear_passes_through_own_inventory() {
        let mut npc = npc_with(0x0010_0002, "Lvl");
        npc.template_form_id = 0x0010_0003;
        npc.template_flags = 0; // Use Inventory bit NOT set
        let mut base = npc_with(0x0010_0003, "Base");
        base.inventory.push(NpcInventoryEntry {
            item_form_id: 0xBBBB,
            count: 1,
            condition: None,
        });
        let mut idx = empty_index();
        idx.npcs.insert(base.form_id, base);

        let inv = resolve_inherited_inventory(&npc, 1, &idx);
        assert!(inv.is_empty(), "no Use-Inventory bit → keep own (empty)");
    }

    #[test]
    fn template_npc_inherits_inventory_through_use_inventory_bit() {
        // The canonical FNV Lvl* → base NPC case. PowderGangers
        // author no CNTO and rely on TPLT + 0x0100.
        let mut npc = npc_with(0x0010_0010, "LvlGoodspringsPowderGanger");
        npc.template_form_id = 0x0010_0011;
        npc.template_flags = TEMPLATE_FLAG_USE_INVENTORY;
        let mut base = npc_with(0x0010_0011, "BasePowderGanger");
        base.inventory.push(NpcInventoryEntry {
            item_form_id: 0x000A_4730, // PowderGang armor 03
            count: 1,
            condition: None,
        });
        let mut idx = empty_index();
        idx.npcs.insert(base.form_id, base);

        let inv = resolve_inherited_inventory(&npc, 1, &idx);
        assert_eq!(inv.len(), 1);
        assert_eq!(inv[0].item_form_id, 0x000A_4730);
    }

    #[test]
    fn template_lvln_picks_highest_eligible_variant() {
        // TPLT → LVLN → NPC_ variant. Pick rule mirrors LVLI
        // (highest level ≤ actor_level).
        let mut npc = npc_with(0x0010_0020, "LvlSomething");
        npc.template_form_id = 0x0010_0021;
        npc.template_flags = TEMPLATE_FLAG_USE_INVENTORY;
        let mut low = npc_with(0x0010_0022, "LowVariant");
        low.inventory.push(NpcInventoryEntry {
            item_form_id: 0xC0FFEE,
            count: 1,
            condition: None,
        });
        let mut high = npc_with(0x0010_0023, "HighVariant");
        high.inventory.push(NpcInventoryEntry {
            item_form_id: 0xBADF00D,
            count: 1,
            condition: None,
        });
        let mut idx = empty_index();
        idx.npcs.insert(low.form_id, low);
        idx.npcs.insert(high.form_id, high);
        // LVLN with two variants — actor_level=10 sees both, picks
        // the higher-level one (level=8).
        idx.leveled_npcs.insert(
            0x0010_0021,
            crate::esm::records::container::LeveledList {
                creature_template: None,
                marker_script: None,
                form_id: 0x0010_0021,
                editor_id: String::new(),
                chance_none: 0,
                chance_none_global: None,
                flags: 0,
                entries: vec![
                    crate::esm::records::container::LeveledEntry {
                        level: 1,
                        form_id: 0x0010_0022,
                        count: 1,
                        condition: None,
                    },
                    crate::esm::records::container::LeveledEntry {
                        level: 8,
                        form_id: 0x0010_0023,
                        count: 1,
                        condition: None,
                    },
                ],
            },
        );

        let inv = resolve_inherited_inventory(&npc, 10, &idx);
        assert_eq!(inv.len(), 1);
        assert_eq!(
            inv[0].item_form_id, 0xBADF00D,
            "highest-eligible LVLN variant wins"
        );
    }

    /// #4232 — a Use-Stats terminal that authors level 0, reached through an
    /// `LVLN` pick, must resolve its leveled lists at the pick's entry level,
    /// not at 0 (every vanilla LVLI entry is ≥ 1, so 0 empties them all).
    #[test]
    fn level_zero_terminal_takes_the_lvln_pick_entry_level() {
        use crate::esm::records::container::{LeveledEntry, LeveledList};
        let mut shell = npc_with(0x0010_0070, "VarTrooper");
        shell.level = 1;
        shell.template_form_id = 0x0010_0071; // the LVLN
        shell.template_flags = TEMPLATE_FLAG_USE_STATS;
        let mut trooper = npc_with(0x0010_0072, "TrooperLevelZero");
        trooper.level = 0;
        let mut idx = empty_index();
        idx.npcs.insert(trooper.form_id, trooper);
        idx.leveled_npcs.insert(
            0x0010_0071,
            LeveledList {
                creature_template: None,
                marker_script: None,
                form_id: 0x0010_0071,
                editor_id: String::new(),
                chance_none: 0,
                chance_none_global: None,
                flags: 0,
                entries: vec![LeveledEntry { level: 1, form_id: 0x0010_0072, count: 1, condition: None }],
            },
        );
        add_armo(&mut idx, 0x0044_4444);
        add_lvli(&mut idx, 0x0077_7777, 0, vec![(1, 0x0044_4444, 1)]);

        let resolved = ResolvedNpc::resolve(&shell, &idx);
        assert_eq!(resolved.stats.form_id, 0x0010_0072);
        assert_eq!(
            crate::esm::records::effective_actor_level(resolved.stats),
            0,
            "effective_actor_level stays unfloored (#3081)"
        );
        assert_eq!(resolved.level(), 1);
        let mut out = Vec::new();
        expand_leveled_form_id(0x0077_7777, resolved.level(), &idx, &mut out);
        assert_eq!(out, vec![0x0044_4444], "min-level-1 list must not be empty");
    }

    /// #4232 — the pick level only backfills a literal 0: an authored level
    /// wins, and a chain with no list in it is untouched.
    #[test]
    fn pick_level_does_not_override_an_authored_level_or_a_listless_chain() {
        use crate::esm::records::container::{LeveledEntry, LeveledList};
        let mut shell = npc_with(0x0010_0080, "Shell");
        shell.level = 5;
        shell.template_form_id = 0x0010_0081;
        shell.template_flags = TEMPLATE_FLAG_USE_STATS;
        let mut real = npc_with(0x0010_0082, "RealLevel");
        real.level = 7;
        let mut idx = empty_index();
        idx.npcs.insert(real.form_id, real);
        idx.leveled_npcs.insert(
            0x0010_0081,
            LeveledList {
                creature_template: None,
                marker_script: None,
                form_id: 0x0010_0081,
                editor_id: String::new(),
                chance_none: 0,
                chance_none_global: None,
                flags: 0,
                entries: vec![LeveledEntry { level: 3, form_id: 0x0010_0082, count: 1, condition: None }],
            },
        );
        assert_eq!(ResolvedNpc::resolve(&shell, &idx).level(), 7);

        // No list crossed: a plain level-0 actor stays 0.
        let mut plain = npc_with(0x0010_0090, "PlainZero");
        plain.level = 0;
        assert_eq!(ResolvedNpc::resolve(&plain, &idx).level(), 0);
    }

    /// #7193 — an Oblivion actor's leveled gear and spells resolve at its own spawn level (player level + its PC Level
    /// Offset, clamped by calc min/max), and an NPC's is held to the player's level (UESP *Oblivion:Leveled Lists*: "the
    /// lowest level between the NPC in question and the player"), not at FO3/FNV's `calc_min` multiplier stand-in.
    #[test]
    fn oblivion_leveled_lists_resolve_at_the_actor_level_held_to_the_players() {
        use crate::esm::records::actor::{OblivionActorPools, OblivionNpcStats};
        let idx = empty_index();
        let oblivion = |form_id: u32, level: i16, offset: bool, calc_min: u16, calc_max: u16, npc: bool| {
            let mut record = npc_with(form_id, "Oblivion");
            record.level = level;
            record.calc_min = calc_min;
            record.acbs_flags = if offset { 0x80 } else { 0 };
            record.oblivion_pools = Some(OblivionActorPools { magicka: 0, fatigue: 0, calc_max });
            if npc {
                record.oblivion_npc_stats = Some(OblivionNpcStats { skills: [0; 21], health: 0, attributes: [0; 8] });
            }
            record
        };
        let at = |record: &crate::esm::records::actor::NpcRecord, player: Option<u16>| {
            ResolvedNpc::resolve(record, &idx).with_player_level(player).level()
        };
        // A marauder at offset -3 with no bounds: player 31 -> 28 (below the player), player 10 -> 7.
        let marauder = oblivion(0x0020_0001, -3, true, 0, 0, true);
        assert_eq!(at(&marauder, Some(31)), 28);
        assert_eq!(at(&marauder, Some(10)), 7);
        // calc_min 0 used to read as level 1 at every player level.
        assert_ne!(at(&marauder, Some(31)), 1);
        // The CS wiki's cases: offset +20 at player 10 is level 30, but its gear is the player's 10; a calc max of 10 at
        // player 31 holds it to 10; a calc min of 30 at player 10 still carries level-10 gear.
        assert_eq!(at(&oblivion(0x0020_0002, 20, true, 0, 0, true), Some(10)), 10);
        assert_eq!(at(&oblivion(0x0020_0003, 0, true, 0, 10, true), Some(31)), 10);
        assert_eq!(at(&oblivion(0x0020_0004, 0, true, 30, 0, true), Some(10)), 10);
        // A fixed-level NPC above the player carries the player's tier ("boss-level NPCs will not carry better equipment").
        assert_eq!(at(&oblivion(0x0020_0005, 25, false, 0, 0, true), Some(15)), 15);
        assert_eq!(at(&oblivion(0x0020_0006, 5, false, 0, 0, true), Some(15)), 5);
        // A creature keeps its own level; the sources state the cap for NPCs.
        assert_eq!(at(&oblivion(0x0020_0007, 20, true, 0, 0, false), Some(10)), 30);
        // With no player level known, a PC-offset record reads as before, and a non-Oblivion record is untouched.
        assert_eq!(at(&marauder, None), 1);
        let mut fallout = npc_with(0x0020_0008, "Fallout");
        fallout.level = 1000;
        fallout.calc_min = 6;
        fallout.acbs_flags = 0x80;
        assert_eq!(at(&fallout, Some(30)), 6, "FO3/FNV's PC Level Mult keeps its calc_min stand-in");
    }

    #[test]
    fn template_chain_breaks_on_cycle_via_depth_cap() {
        // A → B → A self-cycle via TPLT. Must terminate at the cap
        // and fall back to the leaf's own inventory rather than
        // stack-overflowing.
        let mut a = npc_with(0x0010_0030, "A");
        a.template_form_id = 0x0010_0031;
        a.template_flags = TEMPLATE_FLAG_USE_INVENTORY;
        let mut b = npc_with(0x0010_0031, "B");
        b.template_form_id = 0x0010_0030;
        b.template_flags = TEMPLATE_FLAG_USE_INVENTORY;
        b.inventory.push(NpcInventoryEntry {
            item_form_id: 0xDEAD,
            count: 1,
            condition: None,
        });
        let mut idx = empty_index();
        idx.npcs.insert(b.form_id, b);

        let _inv = resolve_inherited_inventory(&a, 1, &idx);
        // No panic, no overflow. The exact returned slice depends on
        // the cap-depth parity (odd → A's empty, even → B's one
        // item); both are acceptable cycle-broken outcomes. Success
        // here is "returned without recursion overrun".
    }

    // ── TPLT stats/traits inheritance (#2956) ──────────────────────────
    //
    // `resolve_inherited_stats`/`resolve_inherited_traits` share
    // `resolve_inherited_record` with `resolve_inherited_inventory` above,
    // so the LVLN-tier-pick and cycle/depth-cap behavior already covered
    // for inventory applies identically here — these tests focus on what's
    // actually new: per-flag gating (`Use Stats` and `Use Traits` are
    // independent bits from `Use Inventory` and from each other).

    #[test]
    fn use_stats_bit_pulls_class_and_level_from_the_template() {
        // The canonical case the issue measures: a Lvl* shell whose own
        // class/level the engine ignores once `Use Stats` is set.
        let mut npc = npc_with(0x0010_0040, "LvlNCRTrooper");
        npc.class_form_id = 0xBAD_C1A55; // shell's own — must be ignored
        npc.level = 1;
        npc.template_form_id = 0x0010_0041;
        npc.template_flags = TEMPLATE_FLAG_USE_STATS;
        let mut base = npc_with(0x0010_0041, "BaseNCRTrooper");
        base.class_form_id = 0x000C_1A55;
        base.level = 12;
        let mut idx = empty_index();
        idx.npcs.insert(base.form_id, base);

        let resolved = resolve_inherited_stats(&npc, 1, &idx);
        assert_eq!(resolved.class_form_id, 0x000C_1A55);
        assert_eq!(resolved.level, 12);
    }

    #[test]
    fn use_stats_bit_clear_keeps_the_npcs_own_class() {
        let mut npc = npc_with(0x0010_0050, "Unique");
        npc.class_form_id = 0x0000_C1A5;
        npc.template_form_id = 0x0010_0051;
        npc.template_flags = 0; // Use Stats NOT set
        let mut base = npc_with(0x0010_0051, "Base");
        base.class_form_id = 0xBAD_C1A55;
        let mut idx = empty_index();
        idx.npcs.insert(base.form_id, base);

        let resolved = resolve_inherited_stats(&npc, 1, &idx);
        assert_eq!(
            resolved.class_form_id, 0x0000_C1A5,
            "no Use-Stats bit → keep own class"
        );
    }

    #[test]
    fn use_traits_bit_pulls_race_from_the_template_independent_of_stats() {
        // #2956's other named flag: Use Traits (race) is set/cleared
        // independently of Use Stats (class/level) on the same NPC.
        let mut npc = npc_with(0x0010_0060, "LvlRaider");
        npc.race_form_id = 0xBAD_2ACE;
        npc.class_form_id = 0x0000_C1A5; // own class, kept: Use Stats not set
        npc.template_form_id = 0x0010_0061;
        npc.template_flags = TEMPLATE_FLAG_USE_TRAITS; // Use Stats NOT set
        let mut base = npc_with(0x0010_0061, "BaseRaider");
        base.race_form_id = 0x0000_2ACE;
        base.class_form_id = 0xBAD_C1A55;
        let mut idx = empty_index();
        idx.npcs.insert(base.form_id, base);

        let traits = resolve_inherited_traits(&npc, 1, &idx);
        assert_eq!(
            traits.race_form_id, 0x0000_2ACE,
            "Use Traits → template race"
        );

        let stats = resolve_inherited_stats(&npc, 1, &idx);
        assert_eq!(
            stats.class_form_id, 0x0000_C1A5,
            "Use Stats not set on this NPC → own class, unaffected by Use Traits"
        );
    }

    /// #4457 — `ResolvedNpc` must agree with the per-category helpers it
    /// folds, field for field, so the hoist is a pure refactor of WHERE
    /// the chains walk, never of what they answer.
    #[test]
    fn resolved_npc_matches_the_per_category_terminals() {
        let mut npc = npc_with(0x0010_0070, "LvlMixedShell");
        npc.class_form_id = 0x0000_C1A5;
        npc.race_form_id = 0xBAD_2ACE;
        npc.template_form_id = 0x0010_0071;
        npc.template_flags = TEMPLATE_FLAG_USE_STATS
            | TEMPLATE_FLAG_USE_TRAITS
            | TEMPLATE_FLAG_USE_FACTIONS
            | TEMPLATE_FLAG_USE_AI_PACKAGES
            | TEMPLATE_FLAG_USE_INVENTORY;
        let mut base = npc_with(0x0010_0071, "BaseMixed");
        base.class_form_id = 0x000C_1A55;
        base.race_form_id = 0x0000_2ACE;
        let mut idx = empty_index();
        idx.npcs.insert(base.form_id, base.clone());

        let resolved = ResolvedNpc::resolve(&npc, &idx);
        assert_eq!(resolved.shell.form_id, npc.form_id, "identity stays the shell");
        assert_eq!(
            resolved.stats.class_form_id,
            resolve_inherited_stats(&npc, 1, &idx).class_form_id
        );
        assert_eq!(
            resolved.r#traits.race_form_id,
            resolve_inherited_traits(&npc, 1, &idx).race_form_id
        );
        assert_eq!(
            resolved.factions.form_id,
            resolve_inherited_factions(&npc, 1, &idx).form_id
        );
        assert_eq!(
            resolved.ai_packages.form_id,
            resolve_inherited_ai_packages(&npc, 1, &idx).form_id
        );
        assert_eq!(resolved.inventory.form_id, base.form_id);
    }

    /// #4457 — the #4086 deepest-authored walk folded onto the resolved
    /// record must answer exactly like `resolve_inherited_field` over the
    /// same chain, including the intermediate-record case that motivated
    /// #4086 (an intermediate authors the field; the terminal does not).
    #[test]
    fn resolved_npc_authored_stat_field_matches_resolve_inherited_field() {
        // shell → mid (authors Health) → base (terminal, leaves Health at 0)
        let mut npc = npc_with(0x0010_0080, "Shell");
        npc.calculated_health = 0;
        npc.template_form_id = 0x0010_0081;
        npc.template_flags = TEMPLATE_FLAG_USE_STATS;
        let mut mid = npc_with(0x0010_0081, "Mid");
        mid.calculated_health = 77;
        mid.template_form_id = 0x0010_0082;
        mid.template_flags = TEMPLATE_FLAG_USE_STATS;
        let mut base = npc_with(0x0010_0082, "Base");
        base.calculated_health = 0;
        let mut idx = empty_index();
        idx.npcs.insert(mid.form_id, mid);
        idx.npcs.insert(base.form_id, base);

        let resolved = ResolvedNpc::resolve(&npc, &idx);
        let via_resolved = resolved.authored_stat_field(|record| {
            (record.calculated_health > 0).then_some(record.calculated_health)
        });
        let via_helper = resolve_inherited_field(&npc, 1, &idx, TEMPLATE_FLAG_USE_STATS, |record| {
            (record.calculated_health > 0).then_some(record.calculated_health)
        });
        assert_eq!(via_resolved, via_helper);
        assert_eq!(via_resolved, Some(77), "the intermediate's authored value wins");
    }
}

#[cfg(test)]
mod arma_alternative_gate_tests {
    use super::*;
    use crate::esm::records::{ArmaRecord, ItemRecord};

    fn arma(form_id: u32, race: u32, bits: u64, mesh: &str) -> ArmaRecord {
        ArmaRecord {
            form_id,
            editor_id: String::new(),
            biped_flags: bits,
            general_flags: 0,
            dt: 0,
            dr: 0,
            race_form_id: race,
            male_biped_model: mesh.to_string(),
            female_biped_model: mesh.to_string(),
            additional_races: Vec::new(),
        }
    }

    fn armor(form_id: u32, bits: u64, armatures: Vec<u32>) -> ItemRecord {
        ItemRecord {
            form_id,
            common: crate::esm::records::common::CommonItemFields::default(),
            kind: ItemKind::Armor {
                female_model_path: String::new(),
                biped_flags: bits,
                dt: 0.0,
                dr: 0,
                health: 0,
                armor_rating_x100: 0,
                equip_type: 0,
                armor_type: Some(1),
                armatures,
            },
        }
    }

    const RACE: u32 = 0x0001_3746;

    /// #3411 — vanilla FO4 `Armor_Synth_ArmLeft` exactly: a single-bit ARMO
    /// (0x1000) with three ARMAs that each declare that SAME bit. They are
    /// OMOD-selected tiers (Lite / Med / Hvy) of one region, not three
    /// regions, so only the first may spawn. Pre-fix all three did, and
    /// `InstM03LvlSynth` ended up wearing 20 simultaneous armour meshes.
    #[test]
    fn same_region_arma_alternatives_collapse_to_one() {
        let mut index = EsmIndex {
            game: GameKind::Fallout4,
            ..Default::default()
        };
        for (i, tier) in ["Lite", "Med", "Hvy"].iter().enumerate() {
            let fid = 0x0010_0000 + i as u32;
            index.armor_addons.insert(
                fid,
                arma(
                    fid,
                    RACE,
                    0x0000_1000,
                    &format!("Armor\\Synth\\Synth{tier}ArmL.nif"),
                ),
            );
        }
        let item = armor(
            0x0010_0100,
            0x0000_1000,
            vec![0x0010_0000, 0x0010_0001, 0x0010_0002],
        );
        let out = resolve_armor_meshes(&item, Gender::Male, RACE, &index, GameKind::Fallout4);
        assert_eq!(
            out,
            vec!["Armor\\Synth\\SynthLiteArmL.nif"],
            "three ARMAs declaring the same single region are alternatives"
        );
    }

    /// The complementary case #3357 exists for: `SkinSynthGen2`'s two ARMAs
    /// declare DISJOINT regions (body 0x00c00008, hands 0x00000030), so both
    /// must still resolve. The gate must not undo #3357.
    #[test]
    fn disjoint_region_armas_all_resolve() {
        let mut index = EsmIndex {
            game: GameKind::Fallout4,
            ..Default::default()
        };
        index.armor_addons.insert(
            0x0010_0200,
            arma(
                0x0010_0200,
                RACE,
                0x00c0_0008,
                "Actors\\Synths\\SynthGen2Body.nif",
            ),
        );
        index.armor_addons.insert(
            0x0010_0201,
            arma(
                0x0010_0201,
                RACE,
                0x0000_0030,
                "Actors\\Synths\\SynthGen2Hands.nif",
            ),
        );
        let item = armor(0x0010_0202, 0x00c0_0038, vec![0x0010_0200, 0x0010_0201]);
        let out = resolve_armor_meshes(&item, Gender::Male, RACE, &index, GameKind::Fallout4);
        assert_eq!(
            out.len(),
            2,
            "disjoint regions are complements, not alternatives"
        );
    }

    /// Each mesh carries its own addon's slots, so a caller can tell a skin's
    /// torso from its hands; the pre-ARMA games give the ARMO's mask.
    #[test]
    fn each_resolved_mesh_carries_its_addons_slots() {
        let mut index = EsmIndex {
            game: GameKind::Fallout4,
            ..Default::default()
        };
        index
            .armor_addons
            .insert(0x0010_0400, arma(0x0010_0400, RACE, 0x00c0_0008, "Body.nif"));
        index
            .armor_addons
            .insert(0x0010_0401, arma(0x0010_0401, RACE, 0x0000_0030, "Hands.nif"));
        let item = armor(0x0010_0402, 0x0000_0038, vec![0x0010_0400, 0x0010_0401]);
        assert_eq!(
            resolve_armor_mesh_slots(&item, Gender::Male, RACE, &index, GameKind::Fallout4),
            vec![("Body.nif", 0x00c0_0008), ("Hands.nif", 0x0000_0030)]
        );
    }

    /// A partially-overlapping ARMA still contributes: it covers a region the
    /// accepted set does not. Only a strict subset is an alternative.
    #[test]
    fn partially_overlapping_arma_still_contributes() {
        let mut index = EsmIndex {
            game: GameKind::Fallout4,
            ..Default::default()
        };
        index
            .armor_addons
            .insert(0x0010_0300, arma(0x0010_0300, RACE, 0b0011, "a.nif"));
        index
            .armor_addons
            .insert(0x0010_0301, arma(0x0010_0301, RACE, 0b0110, "b.nif"));
        let item = armor(0x0010_0302, 0b0111, vec![0x0010_0300, 0x0010_0301]);
        let out = resolve_armor_meshes(&item, Gender::Male, RACE, &index, GameKind::Fallout4);
        assert_eq!(out.len(), 2);
    }

    /// An ARMA authoring `biped_flags == 0` declares no region claim, so
    /// the gate must be a total no-op for it — unauthored is "no claim",
    /// not "no regions". Starfield's whole ARMA population is exactly that
    /// (0/1106, whole-master sweep; its ARMA has no per-addon slot field).
    /// #5358 — this doc used to count Skyrim in (a false "0/766" that was
    /// the `BODT` misread; all 766 decode masks now), but the zero-mask
    /// arm itself stays real: mods author mask-less addons, and it is what
    /// keeps #3357's `SkinNaked` torso/hands/feet resolution intact should
    /// a mask be absent.
    #[test]
    fn zero_mask_armas_are_never_gated() {
        let mut index = EsmIndex {
            game: GameKind::Skyrim,
            ..Default::default()
        };
        for (i, part) in ["Body", "Hands", "Feet"].iter().enumerate() {
            let fid = 0x0010_0400 + i as u32;
            index
                .armor_addons
                .insert(fid, arma(fid, RACE, 0, &format!("skin{part}.nif")));
        }
        let item = armor(
            0x0010_0410,
            0x008d,
            vec![0x0010_0400, 0x0010_0401, 0x0010_0402],
        );
        let out = resolve_armor_meshes(&item, Gender::Male, RACE, &index, GameKind::Skyrim);
        assert_eq!(
            out.len(),
            3,
            "#3357 must survive: 0-mask ARMAs are all kept"
        );
    }

    /// #3417 — `p2-melee-core.sh`'s Skyrim arm pins the weapon leaf its
    /// frozen draugr (`000383F7` / base `000E9895`) is expected to
    /// carry. The fixture used to also pin `DraugrBattleAxe`
    /// (`0001CB64`), which the level-1 half of `LItemDraugr02Weapon2H`
    /// (`00024300`) does author — but this expander is deliberately
    /// single-pick and RNG-free (#3217), so the tie resolves to exactly
    /// one leaf and the gate was RED from the day it was written. This
    /// test pins that leaf so a future change to the tie-break shows up
    /// here rather than as a mysterious smoke-gate failure.
    #[test]
    #[ignore = "needs Skyrim SE game data on disk"]
    fn real_skyrim_bleak_falls_draugr_expands_to_one_weapon_leaf() {
        let path = crate::esm::test_paths::skyrim_se_esm();
        if !path.exists() {
            crate::esm::test_paths::require_or_skip(&format!("Skyrim.esm ({})", path.display()));
            return;
        }
        let data = std::fs::read(&path).unwrap();
        let index = crate::esm::records::parse_esm(&data).expect("parse_esm");
        let npc = index
            .npcs
            .get(&0x000E_9895)
            .expect("Skyrim.esm must ship EncDraugr01AmbushMelee2HHeadM06");

        let mut leaves = Vec::new();
        for entry in &npc.inventory {
            expand_leveled_form_id(entry.item_form_id, npc.level, &index, &mut leaves);
        }
        assert_eq!(
            leaves,
            vec![0x0002_36A5],
            "the fixture's draugr resolves to DraugrGreatsword alone (#3417)",
        );
    }
}
