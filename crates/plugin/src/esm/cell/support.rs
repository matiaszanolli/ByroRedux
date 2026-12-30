//! Walker functions extracted from ../mod.rs (stage B refactor).
//!
//! Functions: parse_modl_group, parse_ltex_group, matt_havok_material, parse_txst_group, parse_scol_group, parse_pkin_group, parse_movs_group, parse_mswp_group.

use super::helpers::{read_mesh_path, read_zstring};
use super::*;
use crate::esm::reader::{GameKind, SubRecord};

/// Build a [`StaticObject`] from a record's already-decoded sub-records.
///
/// Pulled out of `parse_modl_group`'s inner loop in #527 so the records-
/// side walker can share the same MODL-extraction logic when handling
/// dual-target labels (WEAP/ARMO/AMMO/MISC/KEYM/ALCH/INGR/BOOK/NOTE/
/// CONT/NPC_/CREA/ACTI/TERM — every label that ships both a typed
/// record AND wants `cells.statics` populated for visual placement).
/// Pre-#527 the records walker re-decoded these groups end-to-end on a
/// second full pass; the fused walker calls `read_sub_records` once and
/// dispatches both consumers from the same `subs` slice.
///
/// Returns `None` for records that carry neither a model path, a LIGH
/// `DATA` (Skyrim/FO4) or `DAT2` (Starfield, #1567) light chunk, nor an
/// ADDN `DATA`/`DNAM` payload — those would produce an empty
/// `StaticObject` that the cell loader ignores anyway.
///
/// `ARMO` and Oblivion's `CLOT` are the exception to "the model is `MODL`": they
/// author a biped mesh and a world model per gender, and a placed reference draws
/// the world model. xEdit's `wbDefinitions{TES4,FO3,FNV}.pas` lay them out as
/// `MODL`/`MOD3` (biped) and `MOD2`/`MOD4` (world); on Skyrim and later `MODL` is
/// an ARMA FormID and `MOD2`/`MOD4` stay the world models. The worn mesh belongs
/// to the typed item (`CommonItemFields::model_path`, read by the equip path). No
/// shipped master authors `MOD4` without `MOD2`, so `MOD2` alone decides, and a
/// record with no `MOD2` keeps what it has: its biped `MODL` before Skyrim, nothing
/// after (Oblivion 2 ARMO + 3 CLOT, FO3 14, FNV 36 keep a worn mesh, #6691).
///
/// Otherwise only the `MODL` subrecord is read. `BFCB` / `BFCE` are marker
/// subrecords around a base-form component, not a nested container, so this
/// loop already sees a `MODL` written inside one. The Starfield `STAT` /
/// `ACTI` / `ARMO` forms that yield nothing here have no model to recover
/// (#1576; census of the 55 installed masters, 2026-12-27): none holds a
/// `.nif` path anywhere in the record. They are engine markers and volumes,
/// triggers, and `ARMO` with no world model. `BNDS` is spline geometry built
/// from `DNAM`, which would need its own generator.
pub(crate) fn build_static_object_from_subs(
    form_id: u32,
    record_type: &[u8; 4],
    visible_when_distant: bool,
    subs: &[SubRecord],
    remap: &Option<crate::esm::reader::FormIdRemap>,
    game: Option<GameKind>,
) -> Option<StaticObject> {
    let is_ligh = record_type == b"LIGH";
    let is_addn = record_type == b"ADDN";
    // Skyrim+ ARMO records overload MODL with a fixed-width FormID pointing
    // at an ARMA record. The typed item parser resolves that reference via
    // `EsmIndex::armor_addons`; the cell-side StaticObject has no gender/race
    // context and must therefore not reinterpret it as a mesh path (#3056).
    let is_armor = record_type == b"ARMO";
    let has_world_model = is_armor || record_type == b"CLOT";
    let mut editor_id = String::new();
    let mut model_path = String::new();
    let mut world_model = None;
    let mut light_data = None;
    let mut addon_index: Option<i32> = None;
    let mut addon_dnam: Option<(u16, u16)> = None;
    let mut has_script = false;
    let mut script_instance = None;
    let mut script_form_id: u32 = 0;
    let mut xpwr_form_id: Option<u32> = None;
    let mut god_rays_form: Option<u32> = None;
    let mut destruction: Option<DestructionData> = None;
    let is_door = record_type == b"DOOR";
    let mut door = is_door.then(DoorData::default);
    let mut alternate_textures: Vec<AlternateTexture> = Vec::new();

    for sub in subs {
        match &sub.sub_type {
            b"EDID" => editor_id = read_zstring(&sub.data),
            // DRT-REC-001, -002 — a `DOOR`'s flag byte and open / close / loop sounds.
            b"FNAM" if is_door && !sub.data.is_empty() => {
                if let Some(door) = door.as_mut() {
                    door.fnam = crate::esm::sub_reader::SubReader::new(&sub.data).u8_or_default();
                }
            }
            // Oblivion through FO76 author the three sounds as `SNAM` / `ANAM` / `BNAM` FormIDs. Starfield
            // moved them to `DOSH` / `DCSH` / `DLSH` sound references and reuses `ANAM` for the Facing Axis
            // Override enum, while its `BFCB` component blocks carry string `ANAM` / `BNAM`
            // (`wbDefinitionsSF1.pas:11575-11626`), so none of the three tags is a sound there (#7098).
            b"SNAM" | b"ANAM" | b"BNAM"
                if is_door && sub.data.len() >= 4 && game != Some(GameKind::Starfield) =>
            {
                let form = super::super::records::common::remap_fid(
                    crate::esm::sub_reader::SubReader::new(&sub.data).u32_or_default(),
                    remap,
                );
                if let Some(door) = door.as_mut() {
                    let sound = (form != 0).then_some(form);
                    match &sub.sub_type {
                        b"SNAM" => door.open_sound = sound,
                        b"ANAM" => door.close_sound = sound,
                        _ => door.loop_sound = sound,
                    }
                }
            }
            // xEdit `wbDEST`: `DEST` is health (i32), stage count (u8), VATS
            // flag (u8) and two unknown bytes; each `DSTD` opens with health %
            // (u8), index (u8), model damage stage (u8), flags (u8) and self-damage rate (i32).
            b"DEST" if sub.data.len() >= 4 => {
                let health =
                    i32::from_le_bytes([sub.data[0], sub.data[1], sub.data[2], sub.data[3]]);
                destruction = Some(DestructionData {
                    health,
                    stages: Vec::new(),
                });
            }
            b"DSTD" if sub.data.len() >= 4 => {
                if let Some(data) = destruction.as_mut() {
                    let mut stage = crate::esm::sub_reader::SubReader::new(&sub.data);
                    data.stages.push(DestructionStage {
                        health_percent: stage.u8_or_default(),
                        index: stage.u8_or_default(),
                        model_damage_stage: stage.u8_or_default(),
                        flags: stage.u8_or_default(),
                        self_damage_per_second: stage.i32_or_default(),
                    });
                }
            }
            b"MODL" if is_armor && sub.data.len() == 4 => {
                // Consumed by `parse_armo` as an ARMA FormID: a worn mesh, not
                // what a placed reference draws. That is `MOD2`, below.
            }
            b"MOD2" if has_world_model => match read_mesh_path(&sub.data) {
                Ok(p) if !p.is_empty() => world_model = Some(p),
                Ok(_) => {}
                Err(bad) => log::warn!(
                    "{} {:08X}: corrupt MOD2 mesh path (control bytes), ignoring it: {:?}",
                    std::str::from_utf8(record_type).unwrap_or("????"),
                    form_id,
                    bad,
                ),
            },
            b"MODL" => match read_mesh_path(&sub.data) {
                Ok(p) => model_path = p,
                // #1620 — a MODL holding control bytes is a non-string value
                // (FormID-shaped u32) mis-read as a path. Warn (the old path
                // was silent) and leave `model_path` empty so the REFR is
                // treated as model-less rather than caching a garbage key.
                Err(bad) => log::warn!(
                    "#1620 — {} {:08X}: corrupt MODL mesh path (control bytes), \
                     treating as model-less: {:?}",
                    std::str::from_utf8(record_type).unwrap_or("????"),
                    form_id,
                    bad,
                ),
            },
            // #2663 (SCR-D7-NEW11-02) — decode the full VMAD payload,
            // mirroring `CommonNamedFields::from_subs`'s `VMAD` arm. This
            // was presence-only (`has_script = true`, payload dropped)
            // until this fix; the sibling gap to #2189, which taught
            // `CommonItemFields` the same decode for the item family.
            b"VMAD" => {
                has_script = true;
                script_instance = Some(
                    super::super::records::script_instance::ScriptInstanceData::parse_with_remap(
                        &sub.data, remap,
                    ),
                );
            }
            // #3941 — the `SCRI` sibling of the `VMAD` arm above. Oblivion /
            // FO3 / FNV attach ObScript by external SCPT reference rather than
            // by inline Papyrus, and this family (DOOR / FURN / LIGH / TACT /
            // FLOR) routes here rather than to a typed map, so without this
            // arm the form id was simply dropped. Remapped like every other
            // FormID the builder captures — the raw value is master-local.
            b"SCRI" if sub.data.len() >= 4 => {
                has_script = true;
                script_form_id = super::super::records::common::remap_fid(
                    crate::esm::sub_reader::SubReader::new(&sub.data).u32_or_default(),
                    remap,
                );
            }
            // #8106 — `MODS` / `MO2S` / `MO3S` / `MO4S` Alternate Textures:
            // a `u32` count, then per entry a length-prefixed 3D shape name,
            // a TXST FormID and an `i32` 3D index. The TXST's texture slots
            // replace the named shape's authored textures at the Material
            // boundary (#8106). TXST FormIDs are master-local and remapped.
            b"MODS" | b"MO2S" | b"MO3S" | b"MO4S" => {
                let mut r = crate::esm::sub_reader::SubReader::new(&sub.data);
                let count = r.u32_or_default() as usize;
                for _ in 0..count {
                    // Fallout4.esm can reach this arm with an incompatible payload.
                    // Never synthesize entries up to the declared count at EOF.
                    let Ok(name_len) = r.u8() else { break };
                    let Ok(name) = r.take(name_len as usize) else { break };
                    let Ok(txst) = r.u32() else { break };
                    let Ok(shape_index) = r.i32() else { break };
                    let shape_name = String::from_utf8_lossy(name).into_owned();
                    let txst_form_id = super::super::records::common::remap_fid(txst, remap);
                    alternate_textures.push(AlternateTexture {
                        shape_name,
                        txst_form_id,
                        shape_index,
                    });
                }
            }
            b"DATA" if is_ligh && sub.data.len() >= 12 => {
                let radius =
                    u32::from_le_bytes([sub.data[4], sub.data[5], sub.data[6], sub.data[7]]) as f32;
                let r = sub.data[8] as f32 / 255.0;
                let g = sub.data[9] as f32 / 255.0;
                let b = sub.data[10] as f32 / 255.0;
                let flags = if sub.data.len() >= 16 {
                    u32::from_le_bytes([sub.data[12], sub.data[13], sub.data[14], sub.data[15]])
                } else {
                    0
                };
                // Layout per UESP / xEdit `wbDefinitionsSkyrim`, identical
                // in the falloff/FOV prefix to FO3/FNV/FO4, but the two
                // families DIVERGE from byte 24 on and end at different
                // total lengths — this is NOT one struct truncated to
                // different points, it is two different structs that
                // happen to share a 24-byte prefix:
                //   Skyrim+ (48 bytes total):
                //     16-19 falloff exponent (see `LightData.falloff_exponent`)
                //     20-23 FOV (spot light)
                //     24-27 near clip
                //     28-31 flicker period
                //     32-35 intensity amplitude
                //     36-39 movement amplitude
                //     40-43 value, 44-47 weight
                //   Oblivion/FO3/FNV (32 bytes total):
                //     16-19 falloff exponent, 20-23 FOV (same prefix)
                //     24-27 value, 28-31 weight  ← NOT flicker period
                // #2478 / REN-D22-03 — a 32-byte pre-Skyrim record passes
                // `len >= 32` just as validly as a full Skyrim record does,
                // so gating flicker-period/amplitude reads on `len >= 32`
                // (their Skyrim-layout byte offset) read the pre-Skyrim
                // record's Value/Weight fields as flicker data. Bethesda's
                // own tooling always emits the FULL fixed-size struct for
                // whichever layout a game uses (no partial-length Skyrim
                // records exist in the wild), so gate on the complete
                // Skyrim-layout length (48) instead of the byte offset
                // alone — anything shorter is the pre-Skyrim struct, which
                // authors no flicker parameters at all.
                let read_f32 = |off: usize| -> f32 {
                    let mut r = crate::esm::sub_reader::SubReader::new(&sub.data);
                    r.skip_to_or_eof(off);
                    r.f32_or_default()
                };
                let falloff_exponent = if sub.data.len() >= 20 {
                    read_f32(16)
                } else {
                    0.0
                };
                // #2439 / NIFAL-D2-01 — FOV sits in the shared 24-byte
                // prefix (bytes 20-23), present at the same offset in
                // BOTH the pre-Skyrim 32-byte and Skyrim+ 48-byte
                // layouts (unlike period/amplitude below, which are
                // Skyrim+-only). Gate purely on length, not
                // `is_skyrim_plus_layout`.
                let fov_degrees = if sub.data.len() >= 24 {
                    read_f32(20)
                } else {
                    0.0
                };
                let is_skyrim_plus_layout = sub.data.len() >= 48;
                let period_secs = if is_skyrim_plus_layout {
                    read_f32(28)
                } else {
                    0.0
                };
                let intensity_amplitude = if is_skyrim_plus_layout {
                    read_f32(32)
                } else {
                    0.0
                };
                let movement_amplitude = if is_skyrim_plus_layout {
                    read_f32(36)
                } else {
                    0.0
                };
                // VLM-HF-011 — `Near Clip` sits at byte 24 of the Skyrim+ layout (xEdit LIGH `DATA`).
                let near_clip = if is_skyrim_plus_layout { read_f32(24) } else { 0.0 };
                // #6795 — the god-ray one is a separate field at byte 52, present from the 56-byte FO4 forms.
                let god_rays_near_clip = (sub.data.len() >= 56).then(|| read_f32(52));
                light_data = Some(LightData {
                    time_secs: i32::from_le_bytes([sub.data[0], sub.data[1], sub.data[2], sub.data[3]]),
                    radius,
                    color: [r, g, b],
                    flags,
                    falloff_exponent,
                    period_secs,
                    intensity_amplitude,
                    movement_amplitude,
                    fov_degrees,
                    xpwr_form_id: None,
                    god_rays_form: None,
                    near_clip,
                    god_rays_near_clip,
                    starfield_light_type: 0,
                });
            }
            // Starfield LIGH light data (#1567). Starfield LIGH records
            // carry no `DATA` and no top-level `MODL`; the light
            // parameters live in a `DAT2` (76-byte) subrecord with a
            // layout distinct from the Skyrim/FO4 `DATA` arm above.
            // Without this arm every Starfield LIGH returned `None`, was
            // never inserted into `cells.statics`, and the 656 Cydonia
            // REFRs pointing at 62 LIGH forms missed at the static lookup
            // and were silently skipped — the cell rendered markedly
            // under-lit (only NIF-embedded lights + XCLL ambient survived).
            //
            // Byte layout verified against xEdit `wbDefinitionsSF1.pas`
            // (`wbRecord(LIGH … wbStruct(DAT2, 'Data', [...]))`), NOT
            // guessed — the offsets differ from Skyrim's `DATA`:
            //   { 4} Float      Radius   (Skyrim `DATA` stores this as u32)
            //   { 8} ByteColors Color    (RGBA; RGB at 8/9/10)
            //   {12} UInt16     Flags    (Skyrim `DATA` stores u32)
            //        #3987 corroborated this row against the shipped data
            //        after `light_anim.rs` was found asserting the opposite
            //        ("no named Flags field; an undifferentiated wbUnknown
            //        block"): over all 1,575 LIGH records in Starfield.esm the
            //        u16 here takes 16 distinct sparse values (union 0x17F1)
            //        while the u16 at +14 is zero in EVERY record — a
            //        populated 16-bit field with two unused bytes after it,
            //        which is also why the u16 read below is right and a u32
            //        read would not be. The legend is now published (xEdit
            //        `wbDefinitionsSF1.pas`, dev-4.1.6): 0x0002 Can be Carried, 0x0010
            //        Off by Default, 0x0020 Disable Specular, 0x0040 Disable Distance
            //        Attenuation, 0x0080 Is Direct Spotlight, 0x0100 Use PBR Value,
            //        0x0200 Focus Spotlight Beam, 0x1000 Externally Controlled — NO
            //        shape/shadow bits, which is why the spot shape keys off the
            //        DAT2+56 Light Type enum decoded below and a 0x200 spot gate
            //        would have been wrong.
            //   {16} Float      Falloff Exponent
            //   {20} Float      FOV (#2439 / NIFAL-D2-01 — same relative
            //                   position as the Skyrim/FO4 DATA arm above)
            //   {28} Float      Flicker Period
            //   {32} Float      Intensity Amplitude
            //   {36} Float      Movement Amplitude
            // (Near-clip / PBR temperature+lumens / adaptive-light tail at
            // 24..76, excluding 28-39 above, are parsed by xEdit but not yet
            // consumed by our `LightData`.) Gating on the `DAT2` signature is
            // itself the Starfield discriminator — Skyrim/FO4 LIGH use
            // `DATA`, so the `DATA` arm above stays the FO4/Skyrim path
            // untouched.
            b"DAT2" if is_ligh && sub.data.len() >= 11 => {
                let read_f32 = |off: usize| -> f32 {
                    let mut r = crate::esm::sub_reader::SubReader::new(&sub.data);
                    r.skip_to_or_eof(off);
                    r.f32_or_default()
                };
                let radius = read_f32(4);
                let r = sub.data[8] as f32 / 255.0;
                let g = sub.data[9] as f32 / 255.0;
                let b = sub.data[10] as f32 / 255.0;
                let flags = if sub.data.len() >= 14 {
                    u16::from_le_bytes([sub.data[12], sub.data[13]]) as u32
                } else {
                    0
                };
                let falloff_exponent = if sub.data.len() >= 20 {
                    read_f32(16)
                } else {
                    0.0
                };
                // #2439 / NIFAL-D2-01 — same offset as the DATA arm above.
                let fov_degrees = if sub.data.len() >= 24 {
                    read_f32(20)
                } else {
                    0.0
                };
                let period_secs = if sub.data.len() >= 32 {
                    read_f32(28)
                } else {
                    0.0
                };
                let intensity_amplitude = if sub.data.len() >= 36 {
                    read_f32(32)
                } else {
                    0.0
                };
                let movement_amplitude = if sub.data.len() >= 40 {
                    read_f32(36)
                } else {
                    0.0
                };
                // #4424's evidence pass — Starfield moves the light-SHAPE
                // choice into a dedicated enum byte at DAT2+56
                // (`wbDefinitionsSF1.pas`, dev-4.1.6: 0 = Omnidirectional,
                // 1 = Shadow Spotlight, 2 = NonShadow Spotlight). The u16
                // flags at +12 carry no shadow/shape bits at all under the
                // now-published legend — bit 9 is "Focus Spotlight Beam",
                // which is why gating spots on it would have been wrong.
                let starfield_light_type = if sub.data.len() >= 57 {
                    sub.data[56]
                } else {
                    0
                };
                light_data = Some(LightData {
                    time_secs: i32::from_le_bytes([sub.data[0], sub.data[1], sub.data[2], sub.data[3]]),
                    radius,
                    color: [r, g, b],
                    flags,
                    falloff_exponent,
                    period_secs,
                    intensity_amplitude,
                    movement_amplitude,
                    fov_degrees,
                    xpwr_form_id: None,
                    god_rays_form: None,
                    near_clip: 0.0,
                    god_rays_near_clip: None,
                    starfield_light_type,
                });
            }
            // VLM-HF-011 — FO4 `WGDR`, the light's `GDRY` god-ray profile; remapped like XPWR.
            b"WGDR" if is_ligh && sub.data.len() >= 4 => {
                let raw = crate::esm::sub_reader::SubReader::new(&sub.data).u32_or_default();
                god_rays_form = Some(remap.as_ref().map_or(raw, |r| r.remap(raw)));
            }
            b"XPWR" if is_ligh && sub.data.len() >= 4 => {
                // #3314 — a REFR reference like any other. No ECS consumer
                // reads it yet (settlement power circuits), but it is stored
                // for one, so it is remapped at decode time rather than
                // leaving a raw value for a future consumer to trip over.
                let raw = u32::from_le_bytes([sub.data[0], sub.data[1], sub.data[2], sub.data[3]]);
                xpwr_form_id = Some(remap.as_ref().map_or(raw, |r| r.remap(raw)));
            }
            b"DATA" if is_addn && sub.data.len() >= 4 => {
                addon_index = Some(i32::from_le_bytes([
                    sub.data[0],
                    sub.data[1],
                    sub.data[2],
                    sub.data[3],
                ]));
            }
            b"DNAM" if is_addn && sub.data.len() >= 4 => {
                let cap = u16::from_le_bytes([sub.data[0], sub.data[1]]);
                let flags = u16::from_le_bytes([sub.data[2], sub.data[3]]);
                addon_dnam = Some((cap, flags));
            }
            _ => {}
        }
    }

    if let (Some(ld), Some(form)) = (&mut light_data, xpwr_form_id) {
        ld.xpwr_form_id = Some(form);
    }
    if let (Some(ld), Some(form)) = (&mut light_data, god_rays_form) {
        ld.god_rays_form = Some(form);
    }

    let addon_data = if is_addn && (addon_index.is_some() || addon_dnam.is_some()) {
        let (master_particle_cap, flags) = addon_dnam.unwrap_or((0, 0));
        Some(AddonData {
            addon_index: addon_index.unwrap_or(0),
            master_particle_cap,
            flags,
        })
    } else {
        None
    };

    if let Some(world_model) = world_model {
        model_path = world_model;
    }

    if !model_path.is_empty() || light_data.is_some() || addon_data.is_some() {
        Some(StaticObject {
            form_id,
            editor_id,
            model_path,
            // #renderlayer — capture the base record's four-CC so the
            // cell-loader can classify the spawned entity into a
            // RenderLayer (Architecture / Clutter / Actor) for the
            // depth-bias ladder. See `RecordType::render_layer`.
            record_type: crate::record::RecordType(*record_type),
            light_data,
            addon_data,
            has_script,
            script_instance,
            script_form_id,
            visible_when_distant,
            destruction,
            door,
            alternate_textures,
        })
    } else {
        None
    }
}

/// Walk a top-level record group and extract any record with a MODL sub-record.
/// Works for STAT, MSTT, FURN, DOOR, ACTI, CONT, LIGH, MISC, etc.
pub(crate) fn parse_modl_group(
    reader: &mut EsmReader,
    end: usize,
    statics: &mut HashMap<u32, StaticObject>,
) -> Result<()> {
    parse_modl_group_inner(reader, end, statics, 0)
}

fn parse_modl_group_inner(
    reader: &mut EsmReader,
    end: usize,
    statics: &mut HashMap<u32, StaticObject>,
    depth: u32,
) -> Result<()> {
    let remap = reader.get_form_id_remap();
    while reader.position() < end && reader.remaining() > 0 {
        if reader.is_group() {
            let sub = reader.read_group_header()?;
            let Some(sub_end) =
                reader.bounded_group_content_end(&sub, depth, end, "parse_modl_group")
            else {
                continue;
            };
            parse_modl_group_inner(reader, sub_end, statics, depth + 1)?;
            continue;
        }

        let header = reader.read_record_header()?;
        let subs = reader.read_sub_records(&header)?;
        if let Some(stat) = build_static_object_from_subs(
            header.form_id,
            &header.record_type,
            header.is_visible_when_distant(),
            &subs,
            &remap,
            reader.game(),
        ) {
            statics.insert(header.form_id, stat);
        }
    }
    Ok(())
}

/// Oblivion's LTEX `ICON` is relative to the landscape texture folder, not
/// to `textures\`: `TerrainWetSand02_Dark.dds`, `Mania\ManiaWetSand01.dds`.
/// The engine formats it as `%s\Landscape\%s` (`Oblivion.exe` string table)
/// and every vanilla value ships there — `textures\landscape\…` in
/// `Oblivion - Textures - Compressed.bsa`, `textures\landscape\mania\…` in
/// the Shivering Isles archive. Returned relative to the `textures\` root
/// like every other record-authored texture path; a value already rooted at
/// either folder is kept as authored.
pub(crate) fn ltex_icon_texture_path(icon: &str) -> String {
    let lower = icon.to_ascii_lowercase().replace('/', "\\");
    if lower.starts_with("landscape\\") || lower.starts_with("textures\\") {
        icon.to_string()
    } else {
        format!("landscape\\{icon}")
    }
}

/// Everything the LTEX walk extracts, keyed by LTEX FormID (#6048 bundled
/// the out-maps so a new field is one more member, not one more parameter
/// threaded through the recursion).
#[derive(Debug, Default)]
pub(crate) struct LtexTables {
    /// `TNAM` → TXST FormID (FO3 / FNV / Skyrim / FO4).
    pub(crate) ltex_to_txst: HashMap<u32, u32>,
    /// Oblivion `ICON` → direct texture path.
    pub(crate) direct_paths: HashMap<u32, String>,
    /// `GNAM` grasses, in authored order (#4642).
    pub(crate) ltex_to_grass: HashMap<u32, Vec<u32>>,
    /// `EDID` (#4899).
    pub(crate) editor_ids: HashMap<u32, String>,
    /// `HNAM` / `MNAM` Havok data (#6048).
    pub(crate) havok: HashMap<u32, super::LandscapeTextureHavok>,
}

/// Parse LTEX (Landscape Texture) records.
///
/// FO3/FNV: LTEX has a TNAM sub-record pointing to a TXST form ID.
/// Oblivion: LTEX has an ICON sub-record with a direct texture path.
pub(crate) fn parse_ltex_group(
    reader: &mut EsmReader,
    end: usize,
    game: GameKind,
    tables: &mut LtexTables,
) -> Result<()> {
    parse_ltex_group_inner(reader, end, game, tables, 0)
}

fn parse_ltex_group_inner(
    reader: &mut EsmReader,
    end: usize,
    game: GameKind,
    tables: &mut LtexTables,
    depth: u32,
) -> Result<()> {
    while reader.position() < end && reader.remaining() > 0 {
        if reader.is_group() {
            let sub = reader.read_group_header()?;
            let Some(sub_end) =
                reader.bounded_group_content_end(&sub, depth, end, "parse_ltex_group")
            else {
                continue;
            };
            parse_ltex_group_inner(reader, sub_end, game, tables, depth + 1)?;
            continue;
        }

        let header = reader.read_record_header()?;
        if &header.record_type == b"LTEX" {
            let subs = reader.read_sub_records(&header)?;
            let LtexTables {
                ltex_to_txst,
                direct_paths,
                ltex_to_grass,
                editor_ids,
                havok,
            } = &mut *tables;
            for sub in &subs {
                match sub.sub_type.as_slice() {
                    // #4899 — the editor ID is what the ground-cover
                    // affinity table was derived from (`exal-groundcover.md`
                    // §12.1). Grass/NoGrass variants of one landscape share a
                    // diffuse texture, so only the EDID tells them apart.
                    b"EDID" => {
                        let editor_id = read_zstring(&sub.data);
                        if !editor_id.is_empty() {
                            editor_ids.insert(header.form_id, editor_id);
                        }
                    }
                    // FO3/FNV/Skyrim: TNAM → TXST form ID.
                    b"TNAM" if sub.data.len() >= 4 => {
                        // #3314 — the map KEY (`header.form_id`) is already
                        // remapped by `read_record_header`; the VALUE is a
                        // TXST reference and must be remapped too, or the
                        // TXST lookup misses on every DLC splat.
                        let txst_id = reader.remap_form_id(u32::from_le_bytes([
                            sub.data[0],
                            sub.data[1],
                            sub.data[2],
                            sub.data[3],
                        ]));
                        ltex_to_txst.insert(header.form_id, txst_id);
                    }
                    // FO3/FNV/Skyrim/FO4: GNAM → GRAS form ID. As with
                    // TNAM, the record header is already remapped but the
                    // reference inside the payload must be mapped through
                    // this plugin's master table before the ground-cover
                    // consumer can look it up in `EsmIndex::grasses`.
                    //
                    // #4642 — xEdit defines LTEX grasses as an *array*
                    // (`wbRArrayS('Grasses', wbFormIDCk(GNAM, ...))`):
                    // 151 of 184 grass-bearing vanilla LTEXs author 2–4
                    // GNAMs. The old `HashMap::insert` kept only the
                    // last-authored grass per LTEX; the map now holds
                    // every grass in authored order.
                    b"GNAM" if sub.data.len() >= 4 => {
                        let grass_id = reader.remap_form_id(u32::from_le_bytes([
                            sub.data[0],
                            sub.data[1],
                            sub.data[2],
                            sub.data[3],
                        ]));
                        if grass_id != 0 {
                            ltex_to_grass
                                .entry(header.form_id)
                                .or_default()
                                .push(grass_id);
                        }
                    }
                    // #6048 — Havok data. Oblivion / FO3 / FNV author the
                    // material enum first; Skyrim / FO4 author only friction
                    // and restitution here and name the material in MNAM.
                    b"HNAM" => {
                        let entry = havok.entry(header.form_id).or_default();
                        let pre_skyrim = matches!(game, GameKind::Oblivion | GameKind::Fallout3NV);
                        let (material, rest) = if pre_skyrim {
                            (sub.data.first().copied(), sub.data.get(1..).unwrap_or(&[]))
                        } else {
                            (None, &sub.data[..])
                        };
                        entry.material = material;
                        if let [friction, restitution, ..] = *rest {
                            entry.friction = friction;
                            entry.restitution = restitution;
                        }
                    }
                    b"MNAM" if sub.data.len() >= 4 => {
                        let matt = reader.remap_form_id(u32::from_le_bytes([
                            sub.data[0],
                            sub.data[1],
                            sub.data[2],
                            sub.data[3],
                        ]));
                        havok.entry(header.form_id).or_default().material_type_form =
                            (matt != 0).then_some(matt);
                    }
                    // Oblivion: ICON → direct texture path.
                    b"ICON" => {
                        let path = read_zstring(&sub.data);
                        if !path.is_empty() {
                            direct_paths.insert(header.form_id, ltex_icon_texture_path(&path));
                        }
                    }
                    _ => {}
                }
            }
        } else {
            reader.skip_record(&header);
        }
    }
    Ok(())
}

/// The Havok surface material id a MATT (Material Type) record names
/// (#6048), or `None` where no source states how the game derives it.
///
/// Skyrim: the `SkyrimHavokMaterial` id a NIF `bhk` shape carries is
/// "CRC32 of the lowercase of the Creation Kit Material Name" (nif.xml),
/// which is the MATT `MNAM` string (xEdit `wbString(MNAM, 'Material Name')`)
/// run through Bethesda's `BSCRC32` — the no-pre-inversion, no-final-xor
/// CRC-32 [`byroredux_bsa::bscrc32`] already implements. Checked against
/// vanilla `Skyrim.esm`: 63 of its 78 MATTs hash to a value nif.xml lists,
/// every ground material among them (`Stone` 3741512247, `Dirt`, `Grass`,
/// `Snow`, `Gravel`, `Sand`, `Mud`, `Ice`); the 15 others are block, weapon
/// and creature materials the nif.xml enum does not enumerate.
///
/// FO4: nif.xml has no enum for it, since its shapes ride the Havok packfile
/// blob, so the rule was measured on the data (2026-12-07): 22,686 of the
/// 23,763 blobs in `Fallout4 - Meshes.ba2` hold `BSCRC32` of one of the 147
/// `Fallout4.esm` MATT names (113 distinct names), against 2 hits for the
/// hashes of 147 altered names.
///
/// Starfield authors MATT too, but nothing has measured what id its shapes
/// carry; it stays `None` rather than borrowing the rule.
pub(crate) fn matt_havok_material(game: GameKind, subs: &[SubRecord]) -> Option<u32> {
    if !matches!(game, GameKind::Skyrim | GameKind::Fallout4) {
        return None;
    }
    let name = read_zstring(&subs.iter().find(|s| s.sub_type == *b"MNAM")?.data);
    (!name.is_empty()).then(|| byroredux_bsa::bscrc32(&name))
}

/// Parse TXST (Texture Set) records. Resolves TX00..TX07 into named
/// [`TextureSet`] roles. Pre-#357 only TX00 was retained. See audit
/// S6-11.
pub(crate) fn parse_txst_group(
    reader: &mut EsmReader,
    end: usize,
    texture_sets: &mut HashMap<u32, TextureSet>,
    game: GameKind,
) -> Result<()> {
    parse_txst_group_inner(reader, end, texture_sets, game, 0)
}

fn parse_txst_group_inner(
    reader: &mut EsmReader,
    end: usize,
    texture_sets: &mut HashMap<u32, TextureSet>,
    game: GameKind,
    depth: u32,
) -> Result<()> {
    while reader.position() < end && reader.remaining() > 0 {
        if reader.is_group() {
            let sub = reader.read_group_header()?;
            let Some(sub_end) =
                reader.bounded_group_content_end(&sub, depth, end, "parse_txst_group")
            else {
                continue;
            };
            parse_txst_group_inner(
                reader,
                sub_end,
                texture_sets,
                game,
                depth + 1,
            )?;
            continue;
        }

        let header = reader.read_record_header()?;
        if &header.record_type == b"TXST" {
            let subs = reader.read_sub_records(&header)?;
            let mut set = TextureSet::default();
            for sub in &subs {
                // Helper: extract a non-empty zstring path for one slot.
                let extract = |bytes: &[u8]| -> Option<String> {
                    let s = read_zstring(bytes);
                    if s.is_empty() { None } else { Some(s) }
                };
                match sub.sub_type.as_slice() {
                    b"TX00" => set.diffuse = extract(&sub.data),
                    b"TX01" => set.normal = extract(&sub.data),
                    // TXST is *not* stored in BSShaderTextureSet order.
                    // FO3/FNV + Skyrim: TX02 is environment mask /
                    // subsurface tint. FO4/FO76 renamed that lane to
                    // wrinkles. Starfield's xEdit definition has not seen
                    // TX02 in shipped content; retain the FO4-era meaning
                    // if mod content authors one rather than fabricating an
                    // environment mask.
                    b"TX02" => {
                        let path = extract(&sub.data);
                        if matches!(
                            game,
                            GameKind::Fallout4 | GameKind::Fallout76 | GameKind::Starfield
                        ) {
                            set.wrinkle = path;
                        } else {
                            set.env_mask = path;
                        }
                    }
                    b"TX03" => set.glow = extract(&sub.data),
                    b"TX04" => set.height = extract(&sub.data),
                    b"TX05" => set.env = extract(&sub.data),
                    b"TX06" => set.inner = extract(&sub.data),
                    b"TX07" => set.specular = extract(&sub.data),
                    b"TX08" if game == GameKind::Starfield => {
                        set.metalness = extract(&sub.data)
                    }
                    b"TX09" if game == GameKind::Starfield => {
                        set.roughness = extract(&sub.data)
                    }
                    b"TX17" if game == GameKind::Starfield => {
                        set.occlusion = extract(&sub.data)
                    }
                    b"TX19" if game == GameKind::Starfield => {
                        set.opacity = extract(&sub.data)
                    }
                    // FO4+ BGSM material path. 37 % of vanilla
                    // `Fallout4.esm` TXST records (140 / 382) are
                    // MNAM-only with no TX00 at all; pre-#406 they were
                    // silently dropped because the outer `if set !=
                    // default()` guard would fail. See #406.
                    b"MNAM" => set.material_path = extract(&sub.data),
                    // TXST flags (`DNAM`). FO4 = 2 bytes, Skyrim = 1
                    // byte; capture as u16 with the Skyrim path landing
                    // in the low byte. 100 % of vanilla Fallout4.esm
                    // TXSTs ship a DNAM. See #814.
                    b"DNAM" if !sub.data.is_empty() => {
                        set.flags = if sub.data.len() >= 2 {
                            u16::from_le_bytes([sub.data[0], sub.data[1]])
                        } else {
                            sub.data[0] as u16
                        };
                    }
                    // TXST decal-data (`DODT`). Fixed 36-byte layout
                    // per UESP / xEdit `wbDefinitionsFO4`. 207 / 382
                    // vanilla Fallout4.esm TXSTs (every decal-bearing
                    // record) ship a DODT — pre-#813 silently dropped.
                    b"DODT" if sub.data.len() >= 36 => {
                        let d = &sub.data;
                        let f32_at = |o: usize| -> f32 {
                            f32::from_le_bytes([d[o], d[o + 1], d[o + 2], d[o + 3]])
                        };
                        set.decal_data = Some(crate::esm::cell::DecalData {
                            min_width: f32_at(0),
                            max_width: f32_at(4),
                            min_height: f32_at(8),
                            max_height: f32_at(12),
                            depth: f32_at(16),
                            shininess: f32_at(20),
                            parallax_scale: f32_at(24),
                            parallax_passes: d[28],
                            flags: d[29],
                            // d[30..32] is unused per xEdit.
                            color: [d[32], d[33], d[34], d[35]],
                        });
                    }
                    // #4438 — a slot this decode does not model. Capture nothing but make the drop visible: warn
                    // once per FourCC rather than once per record.
                    sub_type
                        if sub_type.starts_with(b"TX")
                            && sub_type.len() == 4
                            && warn_unmodelled_txst_slot(sub_type) =>
                    {
                        log::warn!(
                            "TXST sub-record {} has no modelled slot; texture path dropped",
                            String::from_utf8_lossy(sub_type),
                        );
                    }
                    _ => {}
                }
            }
            // Skip the all-empty case (a TXST with no readable slots
            // is uninteresting and would just bloat the map).
            if set != TextureSet::default() {
                texture_sets.insert(header.form_id, set);
            }
        } else {
            reader.skip_record(&header);
        }
    }
    Ok(())
}

/// #4438 — first-sighting gate for unmodelled TXST `TX*` slots. Returns
/// `true` the first time a given FourCC is seen this process, `false`
/// after — so the parse warns once per slot kind instead of once per
/// record.
pub(super) fn warn_unmodelled_txst_slot(fourcc: &[u8]) -> bool {
    static SEEN: std::sync::OnceLock<std::sync::Mutex<std::collections::HashSet<[u8; 4]>>> =
        std::sync::OnceLock::new();
    first_txst_slot_sighting(
        SEEN.get_or_init(|| std::sync::Mutex::new(std::collections::HashSet::new())),
        fourcc,
    )
}

/// The warn-once contract over a caller-owned seen-set. #4770 — the bool
/// return is the test seam, and it must not be exercised against the
/// process-global set above: a "first sighting" assertion there depends on
/// no other test in the process ever having parsed that FourCC.
pub(super) fn first_txst_slot_sighting(
    seen: &std::sync::Mutex<std::collections::HashSet<[u8; 4]>>,
    fourcc: &[u8],
) -> bool {
    let mut key = [0u8; 4];
    key.copy_from_slice(&fourcc[..4]);
    seen.lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .insert(key)
}

/// Parse SCOL (Static Collection) records. Each record is captured
/// both in the legacy `statics` map (so REFRs targeting the SCOL
/// still resolve its cached combined mesh via MODL) and in the new
/// `scols` map which carries the full ONAM/DATA child-placement
/// data the cell loader needs to expand mod-added SCOLs whose
/// cached `CM*.NIF` isn't shipped. Pre-#405 SCOLs were routed
/// through `parse_modl_group` and the placement arrays were
/// discarded. See audit FO4-D4-C2.
pub(crate) fn parse_scol_group(
    reader: &mut EsmReader,
    end: usize,
    statics: &mut HashMap<u32, StaticObject>,
    scols: &mut HashMap<u32, crate::esm::records::ScolRecord>,
) -> Result<()> {
    parse_scol_group_inner(reader, end, statics, scols, 0)
}

fn parse_scol_group_inner(
    reader: &mut EsmReader,
    end: usize,
    statics: &mut HashMap<u32, StaticObject>,
    scols: &mut HashMap<u32, crate::esm::records::ScolRecord>,
    depth: u32,
) -> Result<()> {
    while reader.position() < end && reader.remaining() > 0 {
        if reader.is_group() {
            let sub = reader.read_group_header()?;
            let Some(sub_end) =
                reader.bounded_group_content_end(&sub, depth, end, "parse_scol_group")
            else {
                continue;
            };
            parse_scol_group_inner(reader, sub_end, statics, scols, depth + 1)?;
            continue;
        }

        let header = reader.read_record_header()?;
        if &header.record_type == b"SCOL" {
            let subs = reader.read_sub_records(&header)?;
            // #3400 — same `reader.get_form_id_remap()` its sibling
            // `parse_modl_group` already resolves; SCOL's ONAM/FLTR
            // children are keyed in global space like every other index
            // map. Read per record so a nested GRUP recursion can't
            // outlive the reader's current plugin.
            let remap = reader.get_form_id_remap();
            let record = crate::esm::records::parse_scol(header.form_id, &subs, &remap);
            // Preserve the MODL-backed StaticObject entry so REFR
            // resolution against the SCOL form ID keeps finding the
            // cached combined mesh. Mirror `parse_modl_group`'s
            // (empty light_data / empty addon_data / has_script)
            // defaults — SCOL carries none of those.
            if !record.model_path.is_empty() || !record.editor_id.is_empty() {
                statics.insert(
                    header.form_id,
                    StaticObject {
                        form_id: header.form_id,
                        editor_id: record.editor_id.clone(),
                        model_path: record.model_path.clone(),
                        record_type: crate::record::RecordType::SCOL,
                        light_data: None,
                        addon_data: None,
                        // `parse_scol` now scans for VMAD presence per
                        // #1178 / FO4-D4-001. Vanilla FO4 has no
                        // script-bearing SCOLs; mod content can attach
                        // (animated decals, conditional visibility, mod
                        // physics). Propagate so Papyrus event dispatch
                        // doesn't skip scripted SCOL placements.
                        has_script: record.has_script,
                        // #2663 — `parse_scol` doesn't decode VMAD past
                        // presence (out of this issue's scope; no vanilla
                        // SCOL carries one). Not the same gap as STAT/etc.
                        script_instance: None,
                        // #3941 — SCOL / PKIN / MOVS are Skyrim+ / FO4-era
                        // record types; `SCRI` is the Oblivion / FO3 / FNV
                        // ObScript attachment and never appears on them.
                        script_form_id: 0,
                        visible_when_distant: header.is_visible_when_distant(),
                        destruction: None,
                        door: None,
                        alternate_textures: Vec::new(),
                    },
                );
            }
            scols.insert(header.form_id, record);
        } else {
            reader.skip_record(&header);
        }
    }
    Ok(())
}

/// Parse PKIN (Pack-In) records. Each record is captured in the
/// `packins` map with its CNAM-driven content-reference list, and
/// also gets a nominal `StaticObject` entry with an empty
/// `model_path` so REFR resolution still finds the base form at cell
/// load time — the cell loader uses "statics[base].model_path empty
/// AND base in packins" as the signal to expand into synthetic
/// placements.
///
/// Pre-#589 PKIN records were routed through the MODL-only parser
/// (which only pulls EDID when MODL is absent) and the CNAM content
/// list was silently dropped. Vanilla Fallout4.esm ships 872 PKIN
/// records — every FO4 workshop-content bundle REFR rendered as
/// nothing. See audit FO4-DIM4-03.
pub(crate) fn parse_pkin_group(
    reader: &mut EsmReader,
    end: usize,
    statics: &mut HashMap<u32, StaticObject>,
    packins: &mut HashMap<u32, crate::esm::records::PkinRecord>,
) -> Result<()> {
    parse_pkin_group_inner(reader, end, statics, packins, 0)
}

fn parse_pkin_group_inner(
    reader: &mut EsmReader,
    end: usize,
    statics: &mut HashMap<u32, StaticObject>,
    packins: &mut HashMap<u32, crate::esm::records::PkinRecord>,
    depth: u32,
) -> Result<()> {
    while reader.position() < end && reader.remaining() > 0 {
        if reader.is_group() {
            let sub = reader.read_group_header()?;
            let Some(sub_end) =
                reader.bounded_group_content_end(&sub, depth, end, "parse_pkin_group")
            else {
                continue;
            };
            parse_pkin_group_inner(reader, sub_end, statics, packins, depth + 1)?;
            continue;
        }

        let header = reader.read_record_header()?;
        if &header.record_type == b"PKIN" {
            let subs = reader.read_sub_records(&header)?;
            // #3400 — see `parse_scol_group`.
            let remap = reader.get_form_id_remap();
            let record = crate::esm::records::parse_pkin(header.form_id, &subs, &remap);
            // Register a nominal StaticObject so REFR base-form lookup
            // succeeds. Empty `model_path` + `contents.len() > 0` is
            // the cell loader's expansion trigger (see
            // `expand_pkin_placements`). Keeping the `editor_id`
            // populated lets debug logging surface the PKIN name when
            // a spawn fails to find the base.
            if !record.editor_id.is_empty() {
                statics.insert(
                    header.form_id,
                    StaticObject {
                        form_id: header.form_id,
                        editor_id: record.editor_id.clone(),
                        model_path: String::new(),
                        record_type: crate::record::RecordType::PKIN,
                        light_data: None,
                        addon_data: None,
                        has_script: false,
                        script_instance: None,
                        // #3941 — SCOL / PKIN / MOVS are Skyrim+ / FO4-era
                        // record types; `SCRI` is the Oblivion / FO3 / FNV
                        // ObScript attachment and never appears on them.
                        script_form_id: 0,
                        // Nominal expansion-trigger entry (empty model_path);
                        // the flag rides the real PKIN header for completeness,
                        // though the synthetic child placements are what render.
                        visible_when_distant: header.is_visible_when_distant(),
                        destruction: None,
                        door: None,
                        alternate_textures: Vec::new(),
                    },
                );
            }
            packins.insert(header.form_id, record);
        } else {
            reader.skip_record(&header);
        }
    }
    Ok(())
}

/// Parse MOVS (Movable Static) records. Visually identical to STAT —
/// MOVS distinguishes itself by being driven by Havok at runtime — so
/// every record gets its standard `StaticObject` registration via the
/// MODL pointer (REFR base-form resolution stays unchanged) AND its
/// typed `MovableStaticRecord` shape lands on `EsmCellIndex::movables`
/// for downstream physics / sound / destruction wiring. Pre-#588 MOVS
/// was lumped into the MODL-only catch-all alongside STAT/FURN/etc.
/// which preserved visual placement but silently dropped the
/// distinguishing `LNAM`/`ZNAM`/`DEST`/`VMAD` sub-records.
///
/// Vanilla Fallout4.esm itself ships zero MOVS records — the impact is
/// felt on DLC / mod content that authors breakable furniture,
/// deployable workshop objects, and physics-puzzle props. See audit
/// `FO4-DIM4-02` / #588.
pub(crate) fn parse_movs_group(
    reader: &mut EsmReader,
    end: usize,
    statics: &mut HashMap<u32, StaticObject>,
    movables: &mut HashMap<u32, crate::esm::records::MovableStaticRecord>,
) -> Result<()> {
    parse_movs_group_inner(reader, end, statics, movables, 0)
}

fn parse_movs_group_inner(
    reader: &mut EsmReader,
    end: usize,
    statics: &mut HashMap<u32, StaticObject>,
    movables: &mut HashMap<u32, crate::esm::records::MovableStaticRecord>,
    depth: u32,
) -> Result<()> {
    while reader.position() < end && reader.remaining() > 0 {
        if reader.is_group() {
            let sub = reader.read_group_header()?;
            let Some(sub_end) =
                reader.bounded_group_content_end(&sub, depth, end, "parse_movs_group")
            else {
                continue;
            };
            parse_movs_group_inner(reader, sub_end, statics, movables, depth + 1)?;
            continue;
        }

        let header = reader.read_record_header()?;
        if &header.record_type == b"MOVS" {
            let subs = reader.read_sub_records(&header)?;
            // #3401 — see `parse_scol_group`.
            let remap = reader.get_form_id_remap();
            let record = crate::esm::records::parse_movs(header.form_id, &subs, &remap);
            // Preserve the MODL-backed StaticObject entry so REFR
            // resolution against the MOVS form ID keeps finding the
            // visual mesh. Mirror `parse_modl_group`'s defaults
            // (empty light/addon data; `has_script` flips on `VMAD`
            // presence). Skip records with neither EDID nor MODL —
            // those are header-only stubs that wouldn't render anyway.
            if !record.model_path.is_empty() || !record.editor_id.is_empty() {
                statics.insert(
                    header.form_id,
                    StaticObject {
                        form_id: header.form_id,
                        editor_id: record.editor_id.clone(),
                        model_path: record.model_path.clone(),
                        record_type: crate::record::RecordType::MOVS,
                        light_data: None,
                        addon_data: None,
                        has_script: record.has_script,
                        // #2663 — `parse_movs` doesn't decode VMAD past
                        // presence (out of this issue's scope; vanilla
                        // Fallout4.esm ships zero MOVS records).
                        script_instance: None,
                        // #3941 — SCOL / PKIN / MOVS are Skyrim+ / FO4-era
                        // record types; `SCRI` is the Oblivion / FO3 / FNV
                        // ObScript attachment and never appears on them.
                        script_form_id: 0,
                        visible_when_distant: header.is_visible_when_distant(),
                        destruction: None,
                        door: None,
                        alternate_textures: Vec::new(),
                    },
                );
            }
            movables.insert(header.form_id, record);
        } else {
            reader.skip_record(&header);
        }
    }
    Ok(())
}

/// Walk an MSWP group and parse every `MSWP` record into the
/// `material_swaps` map. Sub-groups (rare in vanilla but common in
/// mods that nest under MSWP) recurse like every other group walker
/// in this file. Pre-#590 the entire group was `skip_group`'d so all
/// ~2,500 vanilla Fallout4.esm material-swap tables were silently
/// discarded — every Raider armour, station-wagon rust variant, and
/// vault-decay overlay rendered identically across REFRs.
///
/// Stores nothing on `statics` — MSWP isn't a placeable base form,
/// only a substitution table consumed at REFR-spawn time when the
/// REFR carries `XMSP`. See audit FO4-DIM6-05.
pub(crate) fn parse_mswp_group(
    reader: &mut EsmReader,
    end: usize,
    material_swaps: &mut HashMap<u32, crate::esm::records::MaterialSwapRecord>,
) -> Result<()> {
    parse_mswp_group_inner(reader, end, material_swaps, 0)
}

fn parse_mswp_group_inner(
    reader: &mut EsmReader,
    end: usize,
    material_swaps: &mut HashMap<u32, crate::esm::records::MaterialSwapRecord>,
    depth: u32,
) -> Result<()> {
    while reader.position() < end && reader.remaining() > 0 {
        if reader.is_group() {
            let sub = reader.read_group_header()?;
            let Some(sub_end) =
                reader.bounded_group_content_end(&sub, depth, end, "parse_mswp_group")
            else {
                continue;
            };
            parse_mswp_group_inner(reader, sub_end, material_swaps, depth + 1)?;
            continue;
        }

        let header = reader.read_record_header()?;
        if &header.record_type == b"MSWP" {
            let subs = reader.read_sub_records(&header)?;
            let record = crate::esm::records::parse_mswp(header.form_id, &subs);
            material_swaps.insert(header.form_id, record);
        } else {
            reader.skip_record(&header);
        }
    }
    Ok(())
}

#[cfg(test)]
mod ligh_dat2_tests {
    use super::build_static_object_from_subs;
    use crate::esm::records::test_support::sub;

    /// Build a 76-byte Starfield LIGH `DAT2` payload per the verified
    /// xEdit `wbDefinitionsSF1.pas` layout, with caller-supplied
    /// radius / color / flicker so the test pins the exact field offsets.
    fn dat2_bytes(radius: f32, rgb: [u8; 3], flags: u16) -> Vec<u8> {
        let mut d = vec![0u8; 76];
        // { 0} Time (i32) — left zero.
        d[4..8].copy_from_slice(&radius.to_le_bytes()); // { 4} Float Radius
        d[8] = rgb[0]; // { 8} ByteColors Color: R
        d[9] = rgb[1]; //          G
        d[10] = rgb[2]; //         B
        d[11] = 255; //  A (unused for color)
        d[12..14].copy_from_slice(&flags.to_le_bytes()); // {12} U16 Flags
        // {14} Unused(2)
        d[16..20].copy_from_slice(&2.0f32.to_le_bytes()); // {16} Falloff Exponent
        d[20..24].copy_from_slice(&90.0f32.to_le_bytes()); // {20} FOV
        d[28..32].copy_from_slice(&1.5f32.to_le_bytes()); // {28} Flicker Period
        d[32..36].copy_from_slice(&0.25f32.to_le_bytes()); // {32} Intensity Amplitude
        d[36..40].copy_from_slice(&0.5f32.to_le_bytes()); // {36} Movement Amplitude
        d
    }

    /// #1567 regression: a Starfield LIGH carrying a `DAT2` light chunk but
    /// NO `MODL` and NO `DATA` must decode to a `StaticObject` with
    /// `light_data` (color + radius from the verified offsets) — pre-fix it
    /// returned `None` and the form was never indexed, dropping 656 Cydonia
    /// lights.
    #[test]
    fn starfield_ligh_dat2_decodes_to_light_data() {
        // Cydonia LIGH skeleton from the audit dump (000027BB), trimmed to
        // the fields that matter: EDID + the top-level DAT2. No MODL/DATA.
        let subs = vec![
            sub(b"EDID", b"TestSconce\0"),
            sub(b"DAT2", dat2_bytes(512.0, [200, 150, 100], 0x0010)),
        ];

        let obj = build_static_object_from_subs(0x000027BB, b"LIGH", false, &subs, &None, None)
            .expect("Starfield LIGH with DAT2 must produce a StaticObject");

        let ld = obj.light_data.expect("DAT2 must yield light_data");
        assert_eq!(ld.radius, 512.0, "radius is a Float at DAT2 offset 4");
        assert!((ld.color[0] - 200.0 / 255.0).abs() < 1e-6, "R at offset 8");
        assert!((ld.color[1] - 150.0 / 255.0).abs() < 1e-6, "G at offset 9");
        assert!((ld.color[2] - 100.0 / 255.0).abs() < 1e-6, "B at offset 10");
        assert_eq!(ld.flags, 0x0010, "Flags is a U16 at offset 12");
        assert_eq!(ld.falloff_exponent, 2.0, "Falloff Exponent at offset 16");
        assert_eq!(
            ld.fov_degrees, 90.0,
            "FOV at DAT2 offset 20 (#2439 / NIFAL-D2-01)"
        );
        assert_eq!(ld.period_secs, 1.5, "Flicker Period at offset 28");
        assert_eq!(
            ld.intensity_amplitude, 0.25,
            "Intensity Amplitude at offset 32"
        );
        assert_eq!(
            ld.movement_amplitude, 0.5,
            "Movement Amplitude at offset 36"
        );
        assert!(obj.model_path.is_empty(), "Starfield LIGH carries no MODL");
    }

    /// The Skyrim/FO4 `DATA`-layout LIGH path is untouched: a record with a
    /// `DATA` chunk (radius as u32, not the Starfield float) still decodes,
    /// proving the new arm is additive and gated on the `DAT2` signature.
    #[test]
    fn skyrim_ligh_data_path_still_decodes() {
        // Skyrim DATA: { 4} u32 Radius=300, { 8..11} RGB, {12} u32 flags.
        let mut data = vec![0u8; 32];
        data[4..8].copy_from_slice(&300u32.to_le_bytes());
        data[8] = 255;
        data[9] = 200;
        data[10] = 128;
        let subs = vec![sub(b"DATA", data)];
        let obj = build_static_object_from_subs(0x1, b"LIGH", false, &subs, &None, None)
            .expect("Skyrim LIGH DATA must still produce a StaticObject");
        let ld = obj.light_data.expect("DATA must yield light_data");
        assert_eq!(ld.radius, 300.0, "Skyrim radius is a u32 cast to f32");
    }

    /// #2478 / REN-D22-03 regression: a pre-Skyrim (Oblivion/FO3/FNV)
    /// 32-byte `DATA` layout has Value at bytes 24-27 and Weight at
    /// 28-31 — NOT near-clip/flicker-period. Pre-fix, `len >= 32` alone
    /// gated the flicker-period read at offset 28, so a light with a
    /// nonzero Weight (a completely ordinary, expected value — every
    /// real LIGH has one) decoded that Weight as `period_secs`. Pin
    /// that a 32-byte record decodes NO flicker parameters at all,
    /// regardless of what garbage-if-misread values sit at those bytes.
    #[test]
    fn pre_skyrim_32_byte_data_never_reads_value_weight_as_flicker() {
        let mut data = vec![0u8; 32];
        data[4..8].copy_from_slice(&300u32.to_le_bytes()); // radius
        data[8] = 255;
        data[9] = 200;
        data[10] = 128;
        data[16..20].copy_from_slice(&2.0f32.to_le_bytes()); // falloff exponent
        // Bytes 24-27: Value (u32) — an ordinary nonzero game-gold value.
        data[24..28].copy_from_slice(&50u32.to_le_bytes());
        // Bytes 28-31: Weight (f32) — an ordinary nonzero encumbrance
        // value. Pre-fix this was misread as `period_secs`.
        data[28..32].copy_from_slice(&1.5f32.to_le_bytes());
        let subs = vec![sub(b"DATA", data)];
        let obj = build_static_object_from_subs(0x3, b"LIGH", false, &subs, &None, None)
            .expect("pre-Skyrim LIGH DATA must still produce a StaticObject");
        let ld = obj.light_data.expect("DATA must yield light_data");
        assert_eq!(ld.falloff_exponent, 2.0, "falloff exponent is still read");
        assert_eq!(
            ld.period_secs, 0.0,
            "32-byte pre-Skyrim DATA authors no flicker period — must not \
             read the record's Weight field as one"
        );
        assert_eq!(
            ld.intensity_amplitude, 0.0,
            "32-byte pre-Skyrim DATA authors no intensity amplitude"
        );
        assert_eq!(
            ld.movement_amplitude, 0.0,
            "32-byte pre-Skyrim DATA authors no movement amplitude"
        );
    }

    /// Sibling of the above: the full 48-byte Skyrim+ `DATA` layout must
    /// still decode its flicker period / intensity / movement amplitude
    /// correctly — the #2478 fix narrows the gate, it must not zero out
    /// the legitimate Skyrim+ path.
    #[test]
    fn skyrim_plus_48_byte_data_still_decodes_flicker_parameters() {
        let mut data = vec![0u8; 48];
        data[4..8].copy_from_slice(&300u32.to_le_bytes()); // radius
        data[16..20].copy_from_slice(&1.0f32.to_le_bytes()); // falloff exponent
        data[24..28].copy_from_slice(&512.0f32.to_le_bytes()); // near clip
        data[28..32].copy_from_slice(&2.0f32.to_le_bytes()); // flicker period
        data[32..36].copy_from_slice(&0.25f32.to_le_bytes()); // intensity amplitude
        data[36..40].copy_from_slice(&0.1f32.to_le_bytes()); // movement amplitude
        let subs = vec![sub(b"DATA", data)];
        let obj = build_static_object_from_subs(0x4, b"LIGH", false, &subs, &None, None)
            .expect("Skyrim+ LIGH DATA must produce a StaticObject");
        let ld = obj.light_data.expect("DATA must yield light_data");
        assert_eq!(ld.period_secs, 2.0, "flicker period at offset 28");
        assert_eq!(
            ld.intensity_amplitude, 0.25,
            "intensity amplitude at offset 32"
        );
        assert_eq!(
            ld.movement_amplitude, 0.1,
            "movement amplitude at offset 36"
        );
    }

    /// #2439 / NIFAL-D2-01 regression: FOV (bytes 20-23) sits in the
    /// prefix SHARED by the pre-Skyrim 32-byte and Skyrim+ 48-byte `DATA`
    /// layouts (unlike period/amplitude, which are Skyrim+-only) — must
    /// decode at both lengths, not just the 48-byte one.
    #[test]
    fn fov_decodes_from_data_at_both_pre_skyrim_and_skyrim_plus_lengths() {
        let mut pre_skyrim = vec![0u8; 32];
        pre_skyrim[4..8].copy_from_slice(&300u32.to_le_bytes());
        pre_skyrim[20..24].copy_from_slice(&35.0f32.to_le_bytes());
        let obj =
            build_static_object_from_subs(0x5, b"LIGH", false, &[sub(b"DATA", pre_skyrim)], &None, None)
                .expect("pre-Skyrim LIGH DATA must produce a StaticObject");
        assert_eq!(
            obj.light_data.expect("must yield light_data").fov_degrees,
            35.0,
            "FOV at DATA offset 20, 32-byte pre-Skyrim layout"
        );

        let mut skyrim_plus = vec![0u8; 48];
        skyrim_plus[4..8].copy_from_slice(&300u32.to_le_bytes());
        skyrim_plus[20..24].copy_from_slice(&35.0f32.to_le_bytes());
        let obj =
            build_static_object_from_subs(0x6, b"LIGH", false, &[sub(b"DATA", skyrim_plus)], &None, None)
                .expect("Skyrim+ LIGH DATA must produce a StaticObject");
        assert_eq!(
            obj.light_data.expect("must yield light_data").fov_degrees,
            35.0,
            "FOV at DATA offset 20, 48-byte Skyrim+ layout"
        );
    }

    /// A non-LIGH record carrying a `DAT2` (e.g. FO3/FNV AMMO weapon data)
    /// must NOT be misread as light data — the arm is `is_ligh`-gated.
    #[test]
    fn non_ligh_dat2_is_not_treated_as_light() {
        let subs = vec![sub(b"DAT2", dat2_bytes(512.0, [200, 150, 100], 0))];
        // AMMO with only a DAT2 and no MODL → no light_data, no model → None.
        let obj = build_static_object_from_subs(0x2, b"AMMO", false, &subs, &None, None);
        assert!(
            obj.is_none() || obj.unwrap().light_data.is_none(),
            "DAT2 on a non-LIGH record must not synthesize light_data"
        );
    }
}

#[cfg(test)]
mod starfield_armo_modl_tests {
    use super::build_static_object_from_subs;
    use crate::esm::reader::SubRecord;

    #[test]
    fn fixed_width_modl_is_not_reported_as_corrupt_mesh_path() {
        let subs = vec![
            SubRecord {
                sub_type: *b"EDID",
                data: b"StarfieldArmor\0".to_vec(),
            },
            SubRecord {
                sub_type: *b"MODL",
                data: 0x0012_3456u32.to_le_bytes().to_vec(),
            },
        ];

        // ARMO's FormID is consumed by `parse_armo` and resolved through the
        // ARMA table. With no world model the cell-side extractor has no
        // placement mesh, so it must simply decline the StaticObject without
        // logging the generic #1620 corrupt-path warning.
        assert!(build_static_object_from_subs(0x42, b"ARMO", false, &subs, &None, None).is_none());
    }

    #[test]
    fn alternate_textures_stop_at_the_first_incomplete_entry() {
        let mut data = 3u32.to_le_bytes().to_vec();
        data.extend_from_slice(b"\x01A");
        data.extend_from_slice(&42u32.to_le_bytes());
        data.extend_from_slice(&1i32.to_le_bytes());
        data.extend_from_slice(b"\x08truncated");
        let subs = [
            SubRecord { sub_type: *b"MODL", data: b"fixture.nif\0".to_vec() },
            SubRecord { sub_type: *b"MODS", data },
        ];
        let object = build_static_object_from_subs(1, b"STAT", false, &subs, &None, None).unwrap();
        assert_eq!(object.alternate_textures.len(), 1);
        assert_eq!(object.alternate_textures[0].txst_form_id, 42);
    }

    fn model_of(record_type: &[u8; 4], subs: &[(&[u8; 4], &[u8])]) -> String {
        let subs: Vec<SubRecord> = subs
            .iter()
            .map(|(sub_type, data)| SubRecord {
                sub_type: **sub_type,
                data: data.to_vec(),
            })
            .collect();
        build_static_object_from_subs(0x42, record_type, false, &subs, &None, None)
            .expect("a record with a model path")
            .model_path
    }

    /// #6691 — a placed armor draws `MOD2`, not its biped `MODL`: the worn mesh
    /// carries dismemberment caps and hangs in its bind pose.
    #[test]
    fn placed_armor_and_clothing_take_the_world_model_over_the_biped_mesh() {
        for record_type in [b"ARMO", b"CLOT"] {
            assert_eq!(
                model_of(
                    record_type,
                    &[
                        (b"MODL", b"armor\\kings\\m.nif\0"),
                        (b"MOD2", b"armor\\kings\\go.nif\0"),
                        (b"MOD3", b"armor\\kings\\f.nif\0"),
                        (b"MOD4", b"armor\\kings\\go_f.nif\0"),
                    ],
                ),
                "armor\\kings\\go.nif"
            );
        }
    }

    /// Skyrim+ `MODL` is an ARMA FormID, and `MOD2` is still the world model.
    #[test]
    fn a_formid_modl_armor_takes_its_world_model() {
        let arma = 0x0012_3456u32.to_le_bytes();
        assert_eq!(
            model_of(
                b"ARMO",
                &[(b"MODL", &arma), (b"MOD2", b"armor\\iron\\go.nif\0")]
            ),
            "armor\\iron\\go.nif"
        );
    }

    /// FO3 14 and FNV 36 ARMO author no world model and keep their biped mesh. Any
    /// dismemberment cap on one is the spawn paths' shared gate to hide.
    #[test]
    fn an_armor_without_a_world_model_keeps_its_biped_mesh() {
        assert_eq!(
            model_of(b"ARMO", &[(b"MODL", b"armor\\m.nif\0")]),
            "armor\\m.nif"
        );
        assert_eq!(
            model_of(b"ARMO", &[(b"MODL", b"armor\\m.nif\0"), (b"MOD2", b"\0")]),
            "armor\\m.nif",
            "an empty MOD2 is no world model"
        );
    }

    /// `MOD2` means something else on other records, so only these two take it.
    #[test]
    fn other_records_ignore_mod2() {
        assert_eq!(
            model_of(
                b"WEAP",
                &[
                    (b"MODL", b"weapons\\gun.nif\0"),
                    (b"MOD2", b"weapons\\1st.nif\0")
                ]
            ),
            "weapons\\gun.nif"
        );
    }
}

#[cfg(test)]
mod ltex_icon_tests {
    use super::ltex_icon_texture_path;

    /// Bare and subfoldered Oblivion icons resolve under the landscape
    /// folder; values already rooted there (or at `textures\`) are kept.
    #[test]
    fn ltex_icon_resolves_under_the_landscape_folder() {
        assert_eq!(
            ltex_icon_texture_path("TerrainWetSand02_Dark.dds"),
            "landscape\\TerrainWetSand02_Dark.dds"
        );
        assert_eq!(
            ltex_icon_texture_path("Mania\\ManiaWetSand01.dds"),
            "landscape\\Mania\\ManiaWetSand01.dds"
        );
        assert_eq!(
            ltex_icon_texture_path("Landscape\\Dirt01.dds"),
            "Landscape\\Dirt01.dds"
        );
        assert_eq!(
            ltex_icon_texture_path("textures/landscape/dirt01.dds"),
            "textures/landscape/dirt01.dds"
        );
    }
}
