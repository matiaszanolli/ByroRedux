//! Decoding one placement record into a [`PlacedRef`].
//!
//! The cell walker decodes a record as it reaches it; the locator decodes the
//! same record again from its file when a cell's references are no longer held
//! (MRS-IDX-006, -007). One function does both, so a reference read late is
//! the reference read at parse time.

use super::*;
use crate::esm::reader::{
    EsmReader, GameKind, RecordHeader, SubRecord, FLAG_INITIALLY_DISABLED, FLAG_STARTS_DEAD,
    FLAG_STARTS_UNCONSCIOUS,
};
use crate::esm::records::script_instance::ScriptInstanceData;
use crate::esm::sub_reader::SubReader;

/// Decode the placement record `header` and `subs` (a REFR, ACHR, ACRE, PGRE, PHZD or PMIS read from `reader`) found
/// under the group of type `group_type`, read from `source`. `None` for a record with no base object, which places
/// nothing. The caller has already dealt with a deleted record.
pub(crate) fn decode_placed_ref(
    reader: &EsmReader,
    header: &RecordHeader,
    subs: &[SubRecord],
    group_type: u8,
    game: GameKind,
    source: RefSource,
) -> Option<PlacedRef> {
            let mut base_form_id = 0u32;
            let mut position = [0.0f32; 3];
            let mut rotation = [0.0f32; 3];
            let mut scale = 1.0f32;
            let mut enable_parent: Option<EnableParent> = None;
            let mut teleport: Option<TeleportDest> = None;
            let mut reputation_ref: Option<u32> = None;
            let mut primitive: Option<PrimitiveBounds> = None;
            let mut linked_refs: Vec<LinkedRef> = Vec::new();
            let mut activate_parents: Vec<ActivateParent> = Vec::new();
            let mut parent_activate_only = false;
            let mut location_ref_types: Vec<u32> = Vec::new();
            let mut rooms: Vec<u32> = Vec::new();
            let mut portals: Vec<PortalLink> = Vec::new();
            let mut radius_override: Option<f32> = None;
            let mut teleport_message_ref: Option<u32> = None;
            let mut emissive_light_ref: Option<u32> = None;
            let mut material_swap_ref: Option<u32> = None;
            let mut layered_material_swap_refs: Vec<u32> = Vec::new();
            // #692 — per-REFR ownership override. Scopes ownership to a
            // single placed object (chest, bed, locker) when the parent
            // cell is public. Same XOWN / XRNK / XGLB layout as CELL.
            let mut ownership_owner: Option<u32> = None;
            let mut ownership_rank: Option<i32> = None;
            let mut ownership_global: Option<u32> = None;
            // #3098 — REFR lock state. `Some` iff the placement carries
            // an `XLOC` sub-record (the CK/GECK only writes it when
            // "Locked" is checked), so presence alone is the lock gate.
            let mut lock: Option<LockData> = None;
            // DRT-REC-004 — `ONAM`, "Open by Default": an empty sub-record, present or not.
            let mut open_by_default = false;
            let mut water_velocity: Option<[f32; 3]> = None;
            // #4706 — REFR stack size (`XCNT`).
            let mut item_count: Option<u32> = None;
            // #5015 — authored ragdoll pose (`XRGD`).
            let mut ragdoll_pose = Vec::new();
            // M47.2 — `XMRK` opens the map-marker block; its `FNAM` is the
            // marker's flags.
            let mut map_marker: Option<u8> = None;
            let mut merchant_container = None;
            // #6882 — `MMRK` opens the New Vegas audio-marker block.
            let mut audio_marker: Option<AudioMarker> = None;
            let mut encounter_zone_form: Option<u32> = None;
            // FO3/FNV — `XATR` sub-record: TXST (Texture Set) FormID.
            // The TXST's `DNAM` flags (bit 0 = No Specular) control whether
            // the normal map's alpha channel is used as a specular mask.
            let mut texture_set_ref: Option<u32> = None;
            let mut level_offset = 0i32;
            // SCR-D7-01 / #1737 — the REFR's own `VMAD` (Skyrim+
            // objectReference override scripts), decoded so the cell loader
            // can attach them additively with the base record's scripts.
            let mut ref_script_instance: Option<ScriptInstanceData> = None;

            for sub in subs {
                let mut r = SubReader::new(&sub.data);
                match &sub.sub_type {
                    b"NAME" => {
                        base_form_id = reader.remap_form_id(r.u32_or_default());
                    }
                    // VMAD on the placement itself — the same wire format as a
                    // base record's VMAD (version / objectFormat / scriptCount
                    // / scripts...). `ScriptInstanceData::parse` reads only that
                    // prefix and tolerates any trailing objectReference
                    // fragment data, so it is safe on untrusted REFR VMADs.
                    b"VMAD" => {
                        let remap = reader.get_form_id_remap();
                        ref_script_instance =
                            Some(ScriptInstanceData::parse_with_remap(&sub.data, &remap));
                    }
                    b"DATA" if sub.data.len() >= 24 => {
                        // 6 floats: posX, posY, posZ, rotX, rotY, rotZ
                        position = r.f32_array::<3>().unwrap_or([0.0; 3]);
                        rotation = r.f32_array::<3>().unwrap_or([0.0; 3]);
                    }
                    b"XSCL" => {
                        scale = r.f32().unwrap_or(1.0);
                    }
                    // XESP — enable-parent gating (present since Oblivion;
                    // ACRE/ACHR/REFR share the layout — see the ACRE note
                    // ~70 lines above. NOT Skyrim+, per #2088). 4-byte
                    // parent FormID + 1-byte flags; bit 0 = inverted.
                    // The runtime resolves a child's state through its
                    // parent's (#6077, `reference_enabled_from`).
                    b"XESP" if sub.data.len() >= 5 => {
                        let form_id = reader.remap_form_id(r.u32_or_default());
                        let inverted = r.u8_or_default() & 1 != 0;
                        enable_parent = Some(EnableParent { form_id, inverted });
                    }
                    // WMI1 (FNV) — placement-scoped `REPU` override, the
                    // REFR-side half of the faction → reputation edge
                    // (#3325). Remapped like every other embedded FormID.
                    b"WMI1" if sub.data.len() >= 4 => {
                        let mut r = SubReader::new(&sub.data);
                        let raw = r.u32_or_default();
                        reputation_ref = (raw != 0).then(|| reader.remap_form_id(raw));
                    }
                    // XTEL — Teleport destination (doors). Layout per
                    // UESP: DestRef(u32) + pos(3×f32) + rot(3×f32) +
                    // optional flags(u32) = 28 or 32 bytes. We read the
                    // first 28 bytes and ignore the trailing flags so
                    // FO3/FNV (sometimes 28-byte variant) parses the
                    // same as Skyrim/FO4. Pre-#412 every interior door
                    // was dead on activation.
                    b"XTEL" if sub.data.len() >= 28 => {
                        let destination = reader.remap_form_id(r.u32_or_default());
                        let dest_pos = r.f32_array::<3>().unwrap_or([0.0; 3]);
                        let dest_rot = r.f32_array::<3>().unwrap_or([0.0; 3]);
                        teleport = Some(TeleportDest {
                            destination,
                            position: dest_pos,
                            rotation: dest_rot,
                        });
                    }
                    // XPRM — Primitive bounds for trigger / activator
                    // volumes. Layout per UESP: bounds(3×f32) +
                    // color(3×f32) + unknown(f32) + shape_type(u32) =
                    // 32 bytes. Pre-#412 triggers were invisible.
                    b"XPRM" if sub.data.len() >= 32 => {
                        let bounds = r.f32_array::<3>().unwrap_or([0.0; 3]);
                        let color = r.f32_array::<3>().unwrap_or([0.0; 3]);
                        let unknown = r.f32_or_default();
                        let shape_type = r.u32_or_default();
                        primitive = Some(PrimitiveBounds {
                            bounds,
                            color,
                            unknown,
                            shape_type,
                        });
                    }
                    // XLKR — Linked refs. Skyrim layout: keyword(u32) +
                    // target(u32) = 8 bytes. Multiple XLKR allowed per
                    // REFR (patrol markers, door pairs, activator
                    // targets). Pre-#412 NPCs didn't patrol and doors
                    // didn't pair.
                    b"XLKR" if sub.data.len() >= 8 => {
                        let keyword = reader.remap_form_id(r.u32_or_default());
                        let target = reader.remap_form_id(r.u32_or_default());
                        linked_refs.push(LinkedRef { keyword, target });
                    }
                    // XAPR — one activate parent: reference (FormID) + delay (f32,
                    // seconds); XAPD — Parent Activate Only (u8 bool).
                    b"XAPR" if sub.data.len() >= 8 => {
                        let reference = reader.remap_form_id(r.u32_or_default());
                        let delay = r.f32_or_default();
                        activate_parents.push(ActivateParent { reference, delay });
                    }
                    b"XAPD" if !sub.data.is_empty() => parent_activate_only = sub.data[0] != 0,
                    // #5223 — FO3/FNV layout: the linked reference's FormID
                    // alone (xEdit `wbFormIDCk`), no keyword half. Measured
                    // on Fallout3.esm's StatesmanHotel02Dismember01REF
                    // (0x000AB3EB): `XLKR` with a 4-byte payload; the old
                    // `>= 8` gate (written for Skyrim's layout) silently
                    // dropped every FO3/FNV link — all 85 dismember-trigger
                    // links among them — so nothing downstream could ever
                    // see a linked ref on those games.
                    b"XLKR" if sub.data.len() >= 4 => {
                        let target = reader.remap_form_id(r.u32_or_default());
                        linked_refs.push(LinkedRef { keyword: 0, target });
                    }
                    // XLRT — one or more LCRT FormIDs classifying this
                    // placed reference for Radiant Story / quest-alias
                    // selection. xEdit models the payload as a packed array;
                    // tolerate any trailing partial word.
                    b"XLRT" => {
                        while r.remaining() >= 4 {
                            location_ref_types.push(reader.remap_form_id(r.u32_or_default()));
                        }
                    }
                    // XRMR — Room membership. Layout per UESP:
                    // count(u32) + count × room_ref(u32). Pre-#412 FO4
                    // cell-subdivided interior culling couldn't work.
                    // Guard the count against the remaining bytes so a
                    // corrupt record can't over-read.
                    b"XRMR" if sub.data.len() >= 4 => {
                        let count = r.u32_or_default() as usize;
                        let max = r.remaining() / 4;
                        let n = count.min(max);
                        rooms.reserve(n);
                        for _ in 0..n {
                            rooms.push(reader.remap_form_id(r.u32_or_default()));
                        }
                    }
                    // XPOD — Portal origin/destination pair. 8 bytes.
                    // Multiple XPOD sub-records allowed (one per portal
                    // connected to this REFR).
                    b"XPOD" if sub.data.len() >= 8 => {
                        let origin = reader.remap_form_id(r.u32_or_default());
                        let destination = reader.remap_form_id(r.u32_or_default());
                        portals.push(PortalLink {
                            origin,
                            destination,
                        });
                    }
                    // XRDS — Light radius override. Single f32.
                    b"XRDS" => {
                        radius_override = r.f32().ok();
                    }
                    // XTNM — the teleport message box, a MESG FormID
                    // (xEdit; every vanilla Skyrim, FO4 and Starfield
                    // target is a MESG). Not a texture override (#7876).
                    b"XTNM" => {
                        teleport_message_ref = r.u32().ok().map(|fid| reader.remap_form_id(fid));
                    }
                    // XEMI — per-REFR emissive LIGH FormID. 4 bytes.
                    // Used by FO4 signage / floodlights to attach a
                    // placement-specific light to the base mesh. Parsed
                    // for completeness; consumer wiring (per-REFR
                    // emissive light spawn) is follow-up work. #584.
                    b"XEMI" => {
                        emissive_light_ref = r.u32().ok().map(|fid| reader.remap_form_id(fid));
                    }
                    // XMSP — per-REFR MSWP (Material Swap) FormID. 4 bytes.
                    // Resolves against `EsmCellIndex.material_swaps` at
                    // cell-load to substitute BGSM/BGEM material paths on
                    // the base mesh. Pre-#971 the ~2,500 vanilla FO4
                    // MSWP records sat indexed but unused because the
                    // REFR arm was missing — Raider armour colour
                    // variants, settlement clutter colours, station-
                    // wagon rust, and Vault decay overlays all rendered
                    // with the base mesh's textures. See FO4-D4-NEW-08.
                    b"XMSP" => {
                        material_swap_ref = r.u32().ok().map(|fid| reader.remap_form_id(fid));
                    }
                    // #5757 — XLMS, Starfield's per-REFR layered material
                    // swaps: a list of 4-byte LMSW FormIDs (4–28 B in
                    // vanilla; 689,016 Starfield.esm REFRs carry one).
                    // Resolves against `EsmCellIndex.layered_material_swaps`
                    // at cell load, feeding the same per-shape swap path
                    // as XMSP.
                    b"XLMS" => {
                        while let Ok(fid) = r.u32() {
                            layered_material_swap_refs.push(reader.remap_form_id(fid));
                        }
                    }
                    // #692 — per-REFR ownership override (mirrors the
                    // CELL walker arms). XOWN owner FormID, XRNK
                    // faction-rank gate, XGLB global-var gate. Same
                    // 4-byte layout as the CELL form. Cross-game.
                    b"XOWN" => {
                        ownership_owner = r.u32().ok().map(|fid| reader.remap_form_id(fid));
                    }
                    b"XRNK" => {
                        ownership_rank = r.i32().ok();
                    }
                    b"XGLB" => {
                        ownership_global = r.u32().ok().map(|fid| reader.remap_form_id(fid));
                    }
                    // XLOC — lock state (#3098). 12-byte common prefix:
                    // lock_level(u8) + 3 unused + key FormID(u32) +
                    // flags(u8) + 3 unused. Games pad this to 16
                    // (Oblivion) or 20 (Skyrim/FO3) bytes with trailing
                    // fields of unconfirmed purpose — see `LockData`'s
                    // doc for the openmw cross-check. We read the
                    // confirmed prefix and ignore the rest, same as the
                    // `XTEL` tolerant-prefix read above.
                    b"XLOC" if sub.data.len() >= 12 => {
                        let lock_level = r.u8_or_default();
                        r.skip_or_eof(3);
                        let key = reader.remap_form_id(r.u32_or_default());
                        let flags = r.u8_or_default();
                        lock = Some(LockData {
                            lock_level,
                            key_form_id: (key != 0).then_some(key),
                            flags,
                        });
                    }
                    b"ONAM" => open_by_default = true,
                    // XWCU — per-reference water current. Entry 0 of the
                    // XWCN-counted 16-byte array is the linear velocity; see
                    // `xwcu_linear_velocity` for the shipped-data evidence.
                    b"XWCU" => {
                        if let Some(velocity) = super::helpers::xwcu_linear_velocity(&sub.data) {
                            water_velocity = Some(velocity);
                        }
                    }
                    // #4706 — XCNT, the placed stack size of an item REFR
                    // (a signed 32-bit count, same layout on every
                    // supported game; vanilla authors 2–50). Absent means
                    // one; a non-positive count is treated as absent.
                    b"XCNT" => {
                        item_count = r
                            .i32()
                            .ok()
                            .and_then(|count| u32::try_from(count).ok())
                            .filter(|count| *count > 0);
                    }
                    // #5015 — XRGD, the authored ragdoll pose (xEdit
                    // `wbRagdoll`, same layout on every game). Decode only.
                    b"XRGD" => {
                        ragdoll_pose = super::helpers::decode_ragdoll_pose(&sub.data);
                    }
                    // #7935 — see `PlacedRef::level_offset`.
                    b"XLCM" if game == GameKind::Oblivion => level_offset = r.i32().unwrap_or(0),
                    b"XEZN" => {
                        encounter_zone_form = r.u32().ok().map(|fid| reader.remap_form_id(fid));
                    }
                    // FO3/FNV — `XATR` sub-record: TXST (Texture Set) FormID.
                    // The TXST's `DNAM` flags (bit 0 = No Specular) control whether
                    // the normal map's alpha channel is used as a specular mask.
                    b"XATR" if game == GameKind::Fallout3NV => {
                        texture_set_ref = r.u32().ok().map(|fid| reader.remap_form_id(fid));
                    }
                    b"XMRC" if game == GameKind::Fallout3NV && &header.record_type == b"ACHR" => {
                        merchant_container = r.u32().ok().map(|form| reader.remap_form_id(form)).filter(|&form| form != 0);
                    }
                    b"XMRK" => map_marker = Some(0),
                    b"FNAM" if map_marker.is_some() && !sub.data.is_empty() => {
                        map_marker = Some(sub.data[0]);
                    }
                    b"MMRK" => audio_marker = Some(AudioMarker::default()),
                    b"CNAM" | b"BNAM" | b"MNAM" | b"NNAM" if audio_marker.is_some() => {
                        let marker = audio_marker.as_mut().expect("checked above");
                        match &sub.sub_type {
                            b"CNAM" => {
                                marker.controller =
                                    r.u32().ok().map(|fid| reader.remap_form_id(fid)).filter(|&fid| fid != 0)
                            }
                            b"BNAM" => marker.use_controller_values = r.u32().is_ok_and(|flags| flags & 1 != 0),
                            b"MNAM" => marker.layer_triggers[0] = r.f32().unwrap_or_default(),
                            _ => marker.layer_triggers[1] = r.f32().unwrap_or_default(),
                        }
                    }
                    _ => {}
                }
            }


    if base_form_id == 0 {
        return None;
    }
                let ownership = ownership_owner.map(|owner| CellOwnership {
                    owner_form_id: owner,
                    faction_rank: ownership_rank,
                    global_var_form_id: ownership_global,
                });
                let extra = PlacedRefExtra {
                    merchant_container,
                    enable_parent,
                    reputation_ref,
                    teleport,
                    primitive,
                    linked_refs,
                    activate_parents,
                    location_ref_types,
                    rooms,
                    portals,
                    radius_override,
                    teleport_message_ref,
                    emissive_light_ref,
                    material_swap_ref,
                    layered_material_swap_refs,
                    ownership,
                    script_instance: ref_script_instance,
                    lock,
                    water_velocity,
                    item_count,
                    ragdoll_pose,
                    map_marker,
                    audio_marker,
                    encounter_zone_form,
                    texture_set_ref,
                };
                Some(
                    PlacedRef {
                        // REFR's own form ID for the #1188 precombined-
                        // absorption filter. Pre-fix this was dropped on
                        // the floor; only `base_form_id` (the STAT this
                        // REFR placed) was retained.
                        form_id: header.form_id,
                        base_form_id,
                        group_type,
                        position,
                        rotation,
                        scale,
                        parent_activate_only,
                        open_by_default,
                        initially_disabled: header.flags & FLAG_INITIALLY_DISABLED != 0,
                        // #4814 — `ACHR`-only, and only on the 24-byte family
                        // xEdit's TES5 definition covers (see the field doc).
                        starts_dead: &header.record_type == b"ACHR"
                            && reader.variant() == crate::esm::reader::EsmVariant::Tes5Plus
                            && header.flags & FLAG_STARTS_DEAD != 0,
                        // #5017 — bit 13 is "Starts Unconscious" only in the
                        // FO4 / FO76 / Starfield ACHR flag lists; TES5 leaves it
                        // undefined.
                        starts_unconscious: &header.record_type == b"ACHR"
                            && matches!(
                                game,
                                GameKind::Fallout4 | GameKind::Fallout76 | GameKind::Starfield
                            )
                            && header.flags & FLAG_STARTS_UNCONSCIOUS != 0,
                        level_offset,
                        source,
                        extra: None,
                    }
                    .with_extra(extra),
                )
}
