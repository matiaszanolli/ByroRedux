//! Character records — head parts, eyes, hair, combat styles, idles, and the
//! FO3 / FNV radiation sickness stages.

use super::super::common::{read_zstring, remap_fid, CommonNamedFields};
use crate::esm::reader::{FormIdRemap, GameKind, SubRecord};
use crate::esm::sub_reader::SubReader;

/// Head part record (`HDPT`). Used by FaceGen to assemble NPC faces —
/// each part (head, mouth, ears, etc.) references a mesh + texture
/// set and a type flag. Pre-Skyrim head variation is sparse enough
/// that even a stub unblocks NPC_ head-part resolution.
#[derive(Debug, Clone, Default)]
pub struct HdptRecord {
    pub form_id: u32,
    pub editor_id: String,
    pub full_name: String,
    pub model_path: String,
    /// Skyrim's `NAM1` TRI path in the `NAM0` type 1 (animation) slot.
    pub animation_tri: Option<String>,
    /// `DATA` flags byte, stored raw. Skyrim+ (xEdit `wbHDPT`): bit 0
    /// Playable, 1 Male, 2 Female, 3 Is Extra Part, 4 Use Solid Tint. The
    /// part's type is NOT in here — it is [`Self::part_type`].
    pub flags: u8,
    /// #5408 — Skyrim+ `PNAM` part type: 0 Misc, 1 Face, 2 Eyes, 3 Hair,
    /// 4 Facial Hair, 5 Scar, 6 Eyebrows. `None` when the record has no
    /// `PNAM` (pre-Skyrim games).
    pub part_type: Option<u32>,
    /// #5408 — Skyrim+ `HNAM` "Extra Parts": other `HDPT`s that load with
    /// this one (hair → hairline, …), FormIDs in authored order.
    pub extra_parts: Vec<u32>,
}

pub fn parse_hdpt(form_id: u32, subs: &[SubRecord], remap: &Option<FormIdRemap>) -> HdptRecord {
    let mut out = HdptRecord {
        form_id,
        ..Default::default()
    };
    // #2414 / TD2-117 — the universal named fields come from the
    // shared walker instead of a hand-rolled copy of its arms. It
    // ignores every other sub-record, so the per-record loop below
    // is unchanged.
    let common = CommonNamedFields::from_subs_with_remap(subs, remap);
    out.editor_id = common.editor_id;
    out.full_name = common.full_name;
    out.model_path = common.model_path;
    let mut animation_tri_slot = false;
    for sub in subs {
        match &sub.sub_type {
            b"NAM0" => animation_tri_slot = sub.data.as_slice() == 1_u32.to_le_bytes(),
            b"NAM1" if std::mem::take(&mut animation_tri_slot) => {
                let path = read_zstring(&sub.data);
                if !path.is_empty() {
                    out.animation_tri = Some(path);
                }
            }
            b"DATA" if !sub.data.is_empty() => {
                out.flags = sub.data[0];
            }
            b"PNAM" if sub.data.len() >= 4 => {
                out.part_type = Some(SubReader::new(&sub.data).u32_or_default());
            }
            b"HNAM" if sub.data.len() >= 4 => {
                let raw = SubReader::new(&sub.data).u32_or_default();
                out.extra_parts.push(remap_fid(raw, remap));
            }
            _ => {}
        }
    }
    out
}

/// Eye definition (`EYES`). Points NPC_ records at the eye texture +
/// displayable name. Post-Skyrim these are picked via `ALIA`/`HCLF`;
/// FO3 and FNV use this record directly.
#[derive(Debug, Clone, Default)]
pub struct EyesRecord {
    pub form_id: u32,
    pub editor_id: String,
    pub full_name: String,
    pub icon_path: String,
    pub flags: u8,
}

pub fn parse_eyes(form_id: u32, subs: &[SubRecord]) -> EyesRecord {
    let mut out = EyesRecord {
        form_id,
        ..Default::default()
    };
    // #2414 / TD2-117 — the universal named fields come from the
    // shared walker instead of a hand-rolled copy of its arms. It
    // ignores every other sub-record, so the per-record loop below
    // is unchanged.
    let common = CommonNamedFields::from_subs_with_remap(subs, &None);
    out.editor_id = common.editor_id;
    out.full_name = common.full_name;
    out.icon_path = common.icon_path;
    for sub in subs {
        match &sub.sub_type {
            b"DATA" if !sub.data.is_empty() => {
                out.flags = sub.data[0];
            }
            _ => {}
        }
    }
    out
}

/// Hair definition (`HAIR`). Each NPC_ references a hair form that
/// supplies the mesh + texture for the head's hair part.
#[derive(Debug, Clone, Default)]
pub struct HairRecord {
    pub form_id: u32,
    pub editor_id: String,
    pub full_name: String,
    pub model_path: String,
    pub icon_path: String,
    pub flags: u8,
}

pub fn parse_hair(form_id: u32, subs: &[SubRecord]) -> HairRecord {
    let mut out = HairRecord {
        form_id,
        ..Default::default()
    };
    // #2414 / TD2-117 — the universal named fields come from the
    // shared walker instead of a hand-rolled copy of its arms. It
    // ignores every other sub-record, so the per-record loop below
    // is unchanged.
    let common = CommonNamedFields::from_subs_with_remap(subs, &None);
    out.editor_id = common.editor_id;
    out.full_name = common.full_name;
    out.model_path = common.model_path;
    out.icon_path = common.icon_path;
    for sub in subs {
        match &sub.sub_type {
            b"DATA" if !sub.data.is_empty() => {
                out.flags = sub.data[0];
            }
            _ => {}
        }
    }
    out
}

// ── AI / dialogue / effect stubs (#446, #447) ────────────────────────
//
// Extended set of record types that pre-#446/#447 fell through to the
// catch-all skip. Same philosophy as the WATR/NAVI/... stubs above:
// capture EDID + FULL + a handful of flags / form refs so that dangling
// cross-references resolve; full per-record decoding lands with the
// consuming subsystem (AI runtime, dialogue system, perk pipeline).

/// CSTY — combat style record. NPC combat AI behavior profile
/// (aggression, stealth preference, ranged vs melee). Per-NPC
/// reference via Skyrim `NPC_.ZNAM`. `CSTD` carries the FO3/FNV payload.
/// See audit `FNV-D2-NEW-02` / #809.
#[derive(Debug, Clone, Default)]
pub struct CstyRecord {
    pub form_id: u32,
    pub editor_id: String,
    /// `CSTD` offset 0..4 — combat-style flag bitfield (u32). Decoded
    /// lazily per-game; vanilla FNV uses ~12 bits.
    pub csty_flags: u32,
    /// Skyrim `DATA` bit 2 (Allow Dual Wielding).
    pub allows_dual_wield: bool,
}

pub fn parse_csty(form_id: u32, subs: &[SubRecord], game: GameKind) -> CstyRecord {
    let mut out = CstyRecord {
        form_id,
        ..Default::default()
    };
    // #2414 / TD2-117 — the universal named fields come from the
    // shared walker instead of a hand-rolled copy of its arms. It
    // ignores every other sub-record, so the per-record loop below
    // is unchanged.
    let common = CommonNamedFields::from_subs_with_remap(subs, &None);
    out.editor_id = common.editor_id;
    for sub in subs {
        match &sub.sub_type {
            b"CSTD" if sub.data.len() >= 4 => {
                out.csty_flags = SubReader::new(&sub.data).u32_or_default();
            }
            b"DATA" if game == GameKind::Skyrim && sub.data.len() == 4 => {
                out.allows_dual_wield = SubReader::new(&sub.data).u32_or_default() & 0x04 != 0;
            }
            _ => {}
        }
    }
    out
}

/// IDLE — idle animation record. NPC behavior tree references —
/// "lean against wall", "smoke", "drink", etc. Each NPC's PACK
/// references IDLEs by form ID. Pre-Skyrim records author a direct `MODL`
/// path; Skyrim+ records route an `ENAM` animation event through the `DNAM`
/// behavior graph.
#[derive(Debug, Clone, Default)]
pub struct IdleRecord {
    pub form_id: u32,
    pub editor_id: String,
    /// `MODL` — animation file path (typically `.kf`).
    pub animation_path: String,
    /// FO3/FNV `DATA` animation group section, with the two flag bits removed.
    pub legacy_group_section: Option<u8>,
    /// `DNAM` — Skyrim behavior-graph path.
    pub behavior_graph_path: String,
    /// `ENAM` — Skyrim behavior event resolved to an animation-set HKX.
    pub animation_event: String,
}

pub fn parse_idle(form_id: u32, subs: &[SubRecord]) -> IdleRecord {
    let mut out = IdleRecord {
        form_id,
        ..Default::default()
    };
    // #2414 / TD2-117 — the universal named fields come from the
    // shared walker instead of a hand-rolled copy of its arms. It
    // ignores every other sub-record, so the per-record loop below
    // is unchanged.
    let common = CommonNamedFields::from_subs_with_remap(subs, &None);
    out.editor_id = common.editor_id;
    for sub in subs {
        match &sub.sub_type {
            b"MODL" => out.animation_path = read_zstring(&sub.data),
            b"DATA" if matches!(sub.data.len(), 6..=8) => {
                out.legacy_group_section = Some(sub.data[0] & 0x3f);
            }
            b"DNAM" => out.behavior_graph_path = read_zstring(&sub.data),
            b"ENAM" => out.animation_event = read_zstring(&sub.data),
            _ => {}
        }
    }

    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::esm::records::test_support::sub;

    #[test]
    fn parse_hdpt_picks_edid_model_flags() {
        let subs = vec![
            sub(b"EDID", b"HumanHead01\0"),
            sub(b"FULL", b"Human Head\0"),
            sub(b"MODL", b"meshes\\characters\\head.nif\0"),
            sub(b"DATA", [0x01]),
        ];
        let h = parse_hdpt(0x1111, &subs, &None);
        assert_eq!(h.editor_id, "HumanHead01");
        assert_eq!(h.model_path, "meshes\\characters\\head.nif");
        assert_eq!(h.flags, 0x01);
        assert_eq!(h.part_type, None);
        assert!(h.extra_parts.is_empty());
    }

    #[test]
    fn parse_hdpt_uses_the_animation_tri_slot() {
        let subs = vec![
            sub(b"NAM0", 0u32.to_le_bytes()),
            sub(b"NAM1", b"HeadRaces.tri\0"),
            sub(b"NAM0", 1u32.to_le_bytes()),
            sub(b"NAM1", b"Head.tri\0"),
            sub(b"NAM0", 2u32.to_le_bytes()),
            sub(b"NAM1", b"HeadCharGen.tri\0"),
        ];
        assert_eq!(parse_hdpt(1, &subs, &None).animation_tri.as_deref(), Some("Head.tri"));
    }

    /// #5408 — Skyrim+ `PNAM` is the part type (not a `DATA` bit field) and
    /// each `HNAM` is an extra part that loads with this one.
    #[test]
    fn parse_hdpt_decodes_the_part_type_and_extra_parts() {
        let subs = vec![
            sub(b"EDID", b"HairMaleNord01\0"),
            sub(b"DATA", [0x03]),
            sub(b"PNAM", 3u32.to_le_bytes()),
            sub(b"HNAM", 0x0001_2345u32.to_le_bytes()),
            sub(b"HNAM", 0x0001_2346u32.to_le_bytes()),
        ];
        let h = parse_hdpt(0x1111, &subs, &None);
        assert_eq!(h.part_type, Some(3), "Hair");
        assert_eq!(h.extra_parts, vec![0x0001_2345, 0x0001_2346]);
    }

    #[test]
    fn parse_skyrim_idle_picks_behavior_graph_and_event() {
        let subs = vec![
            sub(b"EDID", b"IdleCartPrisonerASway\0"),
            sub(b"DNAM", b"Actors\\Character\\DefaultMale.hkx\0"),
            sub(b"ENAM", b"IdleCartPrisonerASway\0"),
        ];
        let idle = parse_idle(0x0010_6AE3, &subs);
        assert_eq!(idle.editor_id, "IdleCartPrisonerASway");
        assert_eq!(
            idle.behavior_graph_path,
            "Actors\\Character\\DefaultMale.hkx"
        );
        assert_eq!(idle.animation_event, "IdleCartPrisonerASway");
        assert!(idle.animation_path.is_empty());
    }

    #[test]
    fn parse_eyes_picks_icon_flags() {
        let subs = vec![
            sub(b"EDID", b"EyeBlue\0"),
            sub(b"FULL", b"Blue Eyes\0"),
            sub(b"ICON", b"textures\\characters\\eyes\\blue.dds\0"),
            sub(b"DATA", [0x02]),
        ];
        let e = parse_eyes(0x2222, &subs);
        assert_eq!(e.icon_path, "textures\\characters\\eyes\\blue.dds");
        assert_eq!(e.flags, 0x02);
    }

    #[test]
    fn parse_hair_picks_model_icon_flags() {
        let subs = vec![
            sub(b"EDID", b"HairBrown01\0"),
            sub(b"FULL", b"Brown Hair\0"),
            sub(b"MODL", b"meshes\\characters\\hair\\brown.nif\0"),
            sub(b"ICON", b"textures\\characters\\hair\\brown.dds\0"),
            sub(b"DATA", [0x00]),
        ];
        let h = parse_hair(0x3333, &subs);
        assert_eq!(h.model_path, "meshes\\characters\\hair\\brown.nif");
        assert_eq!(h.icon_path, "textures\\characters\\hair\\brown.dds");
        assert_eq!(h.flags, 0x00);
    }

    #[test]
    fn parse_csty_picks_edid_csty_flags() {
        // `csyAggressive` shape: CSTD with a flag byte at offset 0.
        let mut cstd = [0u8; 124];
        cstd[0..4].copy_from_slice(&0x0000_0042_u32.to_le_bytes());
        let subs = vec![sub(b"EDID", b"csyAggressive\0"), sub(b"CSTD", cstd)];
        let c = parse_csty(0x0008_3122, &subs, GameKind::Fallout3NV);
        assert_eq!(c.editor_id, "csyAggressive");
        assert_eq!(c.csty_flags, 0x42);
    }

    #[test]
    fn skyrim_combat_style_dual_wield_comes_from_data_bit_two() {
        for (bits, expected) in [(0x01_u32, false), (0x02, false), (0x05, true), (0x06, true)] {
            let subs = [sub(b"DATA", bits.to_le_bytes())];
            assert_eq!(parse_csty(1, &subs, GameKind::Skyrim).allows_dual_wield, expected);
            assert!(!parse_csty(1, &subs, GameKind::Fallout4).allows_dual_wield);
        }
        assert!(!parse_csty(1, &[sub(b"DATA", [0x04])], GameKind::Skyrim).allows_dual_wield);
    }

    #[test]
    fn parse_idle_picks_edid_modl() {
        // `IdleStandSmokingCigarette` shape: EDID + MODL pointing at
        // a `.kf` animation file in `meshes\\actors\\character\\` etc.
        let subs = vec![
            sub(b"EDID", b"IdleStandSmokingCigarette\0"),
            sub(b"MODL", b"actors\\character\\idleanims\\smoke.kf\0"),
            sub(b"DATA", &[0x47, 0xff, 0xff, 0x03, 0x00, 0x00, 0x00, 0x00]),
        ];
        let i = parse_idle(0x000A_FB31, &subs);
        assert_eq!(i.editor_id, "IdleStandSmokingCigarette");
        assert!(i.animation_path.contains("smoke.kf"));
        assert_eq!(i.legacy_group_section, Some(7));
    }

    // ── AI / dialogue / effect stubs (#446, #447) ──────────────────
}

/// FO3 / FNV radiation sickness stage (`RADS`, the GECK *Radiation Levels*
/// dialog: "Rads: Radiation level (integer). Sickness: the Actor Effect
/// associated with the radiation"). `DATA` is that pair: a `u32` rads
/// threshold, then the sickness `SPEL` FormID. `FalloutNV.esm` authors five,
/// `Rad1`..`Rad5` at 200 / 400 / 600 / 800 / 1000 rads.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RadiationStageRecord {
    pub form_id: u32,
    pub editor_id: String,
    /// The rads at which this stage's sickness applies.
    pub threshold: u32,
    /// The stage's sickness Actor Effect (global space; `0` if unauthored).
    pub sickness_effect: u32,
}

pub fn parse_rads(form_id: u32, subs: &[SubRecord], remap: &Option<FormIdRemap>) -> RadiationStageRecord {
    let mut out = RadiationStageRecord {
        form_id,
        editor_id: CommonNamedFields::from_subs_with_remap(subs, remap).editor_id,
        ..Default::default()
    };
    if let Some(data) = subs.iter().find(|sub| &sub.sub_type == b"DATA") {
        let mut r = SubReader::new(&data.data);
        out.threshold = r.u32_or_default();
        out.sickness_effect = remap_fid(r.u32_or_default(), remap);
    }
    out
}

#[cfg(test)]
mod rads_tests {
    use super::*;
    use crate::esm::records::test_support::sub;

    /// `FalloutNV.esm` `Rad5` (`000335A0`), `DATA` bytes verbatim: the fatal
    /// 1000-rad stage and its sickness effect `00033597`.
    #[test]
    fn parse_rads_reads_the_threshold_and_sickness() {
        let subs = vec![
            sub(b"EDID", b"Rad5\0"),
            sub(b"DATA", [0xe8u8, 0x03, 0x00, 0x00, 0x97, 0x35, 0x03, 0x00]),
        ];
        let stage = parse_rads(0x0003_35A0, &subs, &None);
        assert_eq!(stage.editor_id, "Rad5");
        assert_eq!(stage.threshold, 1000);
        assert_eq!(stage.sickness_effect, 0x0003_3597);
    }
}
