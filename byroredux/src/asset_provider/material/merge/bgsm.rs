//! BGSM (shader-material) merge arm.
//!
//! Translates a resolved FO4 BGSM sidecar into the canonical
/// `ImportedMaterial` payload. One chain step per call; child-first
/// "first authored value wins" lives in the per-group sentinel structs.

use byroredux_bgsm::BgsmFile;
use byroredux_nif::import::ImportedMaterial;

use super::{fill, MergeOutcome};
use crate::asset_provider::MaterialProvider;
use crate::asset_provider::material::{
    bgsm_blend_to_gamebryo, bgsm_metalness, conductor_diffuse_tint,
    forward_bgsm_env_map_scale, forward_bgsm_phase1_flags, forward_bgsm_rim_subsurface,
};
use crate::material_translate::mirror_gloss::{NEAR_MIRROR_NEUTRAL_ROUGHNESS, NEAR_MIRROR_ROUGHNESS_FLOOR};

/// #5735 — the BGSM texture-slot group of the template walk, one chain
/// step per call. Verbatim move out of `merge_bgsm_arm`'s loop body: the
/// ten `fill` calls plus the greyscale-LUT interlock (#2108/#3898/#4402),
/// whose chain-local `nif_supplied_greyscale_lut` state this group owns
/// (captured before the walk, cleared when a BGSM takes the slot).
struct BgsmTextureSlotState {
    nif_supplied_greyscale_lut: bool,
}

fn apply_bgsm_texture_slots(
    bgsm: &BgsmFile,
    state: &mut BgsmTextureSlotState,
    material: &mut ImportedMaterial,
    pool: &mut byroredux_core::string::StringPool,
    touched: &mut bool,
    texture_exists: &dyn Fn(&str) -> bool,
) {
    fill(
        &mut material.textures.base_color,
        &bgsm.diffuse_texture,
        touched,
        pool,
        texture_exists,
    );
    fill(
        &mut material.textures.normal,
        &bgsm.normal_texture,
        touched,
        pool,
        texture_exists,
    );
    // #4430 — filled regardless of the BGSM's own `glowmap` bool (65
    // vanilla `glow_texture` materials say false, 249 true). Whether
    // that bool gates the glow sample in FO4 is unsourced, so it is not
    // consulted yet; see the FO4 slot-2 arm in `slot_role.rs`.
    fill(
        &mut material.textures.emissive,
        &bgsm.glow_texture,
        touched,
        pool,
        texture_exists,
    );
    // Smoothness/spec mask — .r encodes per-texel specular
    // strength in the engine's existing gloss_map slot. #453.
    fill(
        &mut material.textures.smooth_spec,
        &bgsm.smooth_spec_texture,
        touched,
        pool,
        texture_exists,
    );
    // #1353 / FO4-D8-07 — BGSM greyscale-to-palette LUT path
    // (`SLSF1::Greyscale_To_PaletteColor`, used by FO4 NPC /
    // creature colour variants; the palette slot is authored on
    // v<=2 BGSMs). First non-empty in the template chain wins, to
    // match the texture fills above. Routed through the common
    // greyscale_lut role and flagged via EFFECT_PALETTE_COLOR in
    // `pack_imported_material_flags` so the lit-path remap samples it.
    //
    // #2108 (SF-D9-01) — the greyscale slot is a legal, always-
    // serialized field; its presence alone does NOT mean the
    // material wants the remap. Capture the authoritative
    // `grayscale_to_palette_color` enable bit from THIS SAME BGSM
    // (not `fill`'s generic helper, and not OR'd across the whole
    // chain) at the exact step that supplies the texture — an
    // ancestor's own enable bit is irrelevant once a closer BGSM
    // already won the texture slot.
    //
    // #3898 — the "slot empty → assign" half below is precedence
    // among BGSMs and stays exactly as #2108 wrote it. What it
    // silently also did was drop the enable bit whenever the NIF's
    // own slot 3 had already filled the role (#2997 made that the
    // common case on FO4), so a BGSM asking for the remap was
    // ignored. Split the two situations:
    //
    //   - this BGSM wins the slot  -> it is authoritative for both the
    //     texture and the enable bit (assignment, including OFF — #2108,
    //     restored by #4402)
    //   - the NIF won the slot     -> the LUT sampled is the NIF's, but
    //     the BGSM still describes this material, so OR its enable bit
    //     in. OR, not assignment: neither source may silently disable
    //     the remap the other asked for, and the NIF's own SLSF1 bit
    //     (#3897) has already been forwarded onto these same fields.
    //   - a closer BGSM won the slot -> unchanged: an ancestor's bit is
    //     irrelevant, which is why this keys on `nif_supplied_greyscale_lut`
    //     rather than on `is_some()`.
    //
    // #4402 — #4286 flipped the first branch to OR on the strength of a
    // Skyrim-layout reachability argument. That argument does not hold:
    // Skyrim's `Greyscale_To_PaletteColor` is an EffectShader-only flag
    // (nif.xml annotates it "in EffectShaderProperty"), and the effect
    // path merges BGEM, not this BGSM arm — so a Skyrim-layout lighting
    // shader cannot forward the bit #4286 was protecting, and the branch
    // is effectively FO4-only. On FO4 the named material file IS the
    // material (the CK authors the remap there; the NIF's SLSF1 word is
    // a cached copy), so the winner-takes-the-bit rule — #2108's
    // original contract, and what the bullet above has said all along —
    // is the sourced behaviour. Assignment restored; the OR stays in
    // the NIF-won branch where #3898 put it.
    //
    // #5106 — the fill runs FIRST and the winner is decided from what
    // it did, because `fill` is also the slot's referee: #4636's
    // dead-path repair hands the slot to this BGSM when the NIF's LUT
    // resolves in no archive and this chain's does. Pre-fix the bit
    // block ran before the fill, so exactly that case fell through the
    // NIF-won OR branch and the material ended up sampling the BGSM's
    // LUT under an enable bit the winning material authored OFF — the
    // single-winner contract above, violated by ordering. A change to
    // the slot (`lut_before_step` ≠ current) means this BGSM's path
    // took it — filled it, or replaced a dead NIF/BGSM path — so the
    // assign branch fires; no change means the incumbent path survived
    // this step, so the NIF-won OR branch is the only other one that
    // applies. `nif_supplied_greyscale_lut` is cleared on takeover so
    // ancestor steps stop OR-ing against a NIF that no longer owns the
    // slot (the same single-winner rule, applied across the chain).
    let lut_before_step = material.textures.greyscale_lut;
    fill(
        &mut material.textures.greyscale_lut,
        &bgsm.greyscale_texture,
        touched,
        pool,
        texture_exists,
    );
    if !bgsm.greyscale_texture.is_empty() {
        if material.textures.greyscale_lut != lut_before_step {
            // #2643 — BGSM has no alpha-variant field, so the color bit
            // is the only one this format can author.
            material.bgsm_greyscale_lut_enabled = bgsm.base.grayscale_to_palette_color;
            material.bgsm_greyscale_lut_color = bgsm.base.grayscale_to_palette_color;
            state.nif_supplied_greyscale_lut = false;
        } else if state.nif_supplied_greyscale_lut {
            material.bgsm_greyscale_lut_enabled |= bgsm.base.grayscale_to_palette_color;
            material.bgsm_greyscale_lut_color |= bgsm.base.grayscale_to_palette_color;
        }
    }
    // Legacy v <= 2 environment cube; newer BGSMs drop the slot.
    // #4428 (FO4-D2-2026-09-16-02) — gate the fill on the authored
    // `environment_mapping` bit, the same bit `forward_bgsm_env_map_scale`
    // honours for the mask scale and both BGEM arms honour since #2643.
    // Unconditional binding switched `triangle.frag` into
    // explicit-environment off a cubemap the material had disabled: the
    // traced reflection ray is scaled by `env_map_scale` (0 for every
    // non-Envmap shader type — 8,806 of the 8,979 affected vanilla shapes),
    // so dielectrics paid an RT ray for a zeroed term, conductors lost the
    // implicit strength-1.0 path, and 173 `shader_type = 1` shapes gained
    // reflections the BGSM turned off. Per-step, like every `fill` here:
    // each chain file's cubemap binds under that file's own enable bit.
    if bgsm.base.environment_mapping {
        fill(
            &mut material.textures.environment,
            &bgsm.envmap_texture,
            touched,
            pool,
            texture_exists,
        );
    }
    fill(
        &mut material.textures.height,
        &bgsm.displacement_texture,
        touched,
        pool,
        texture_exists,
    );
    // #2627 / SF-D9-2026-08-07-02 — the v<=2 legacy texture list
    // reads envmap, glow, inner_layer, wrinkles, displacement (see
    // `bgsm.rs`'s parser comment); this was the one slot in that
    // set the merge never forwarded, even though the sink is a
    // live, populated role — the NIF `BSLightingShaderProperty`
    // multi-layer-parallax path already resolves
    // `MaterialTextureSet::inner_layer` to a real texture handle.
    // A BGSM authoring its inner layer externally (Skyrim SE
    // ice/glass, FO4 layered panes) rendered with the layer
    // silently absent.
    fill(
        &mut material.textures.inner_layer,
        &bgsm.inner_layer_texture,
        touched,
        pool,
        texture_exists,
    );
    // #1076 / FO4-D6-002 — BGSM v>2 standalone slots that
    // pre-fix were parsed but dropped on the floor. Each is
    // empty on the v<=2 path (the parser leaves the String
    // default) so the `fill` no-op suffices to gate the
    // forward without an explicit version check.
    fill(
        &mut material.textures.specular,
        &bgsm.specular_texture,
        touched,
        pool,
        texture_exists,
    );
    fill(
        &mut material.textures.lighting,
        &bgsm.lighting_texture,
        touched,
        pool,
        texture_exists,
    );
    fill(
        &mut material.textures.flow,
        &bgsm.flow_texture,
        touched,
        pool,
        texture_exists,
    );
    fill(
        &mut material.textures.wrinkle,
        &bgsm.wrinkles_texture,
        touched,
        pool,
        texture_exists,
    );
    // #2642 (SF-D9-2026-08-07-03) — `bgsm.distance_field_alpha_texture`
    // (v>=17, FO76/Starfield-era) is deliberately NOT forwarded here.
    // `MaterialTextureSet` has no dedicated role for it — a genuine
    // deferred-consumer gap, not a wiring bug, unlike every other
    // texture slot in this block. Signage/decal cutouts authored
    // with distance-field alpha fall back to plain alpha test until
    // a role + shader consumer exist.
}

/// #5735 — the scalar-PBR group (#583 lineage: emissive, specular,
/// glossiness, Fresnel, palette scale, rim/backlight/subsurface, env-map
/// scale), one chain step per call, verbatim move. Child-first "first
/// authored value wins" lives in these sentinels.
#[derive(Default)]
struct BgsmScalarState {
    set_emissive: bool,
    set_specular: bool,
    set_glossiness: bool,
    set_fresnel: bool,
    set_palette_scale: bool,
    set_rim: bool,
    set_subsurface: bool,
    set_env_map_scale: bool,
}

fn apply_bgsm_scalars(
    bgsm: &BgsmFile,
    state: &mut BgsmScalarState,
    material: &mut ImportedMaterial,
    touched: &mut bool,
) {
    // Scalar PBR forwarding (#583). Child-first: first authored
    // value wins. Parser already decodes these fields; the
    // pre-fix merge dropped them on the floor.
    if !state.set_emissive && bgsm.emit_enabled {
        material.emissive_color = bgsm.emittance_color;
        material.emissive_mult = bgsm.emittance_mult;
        state.set_emissive = true;
        *touched = true;
    }
    if !state.set_specular {
        // #4654 — honour the authored `specular_enabled` bit (the
        // first chain step to carry the block decides, child-first
        // like every sentinel here). Disabled zeroes BOTH fields the
        // way walker.rs's disabled-NiSpecularProperty arm does
        // (#696), so nothing downstream can re-promote specular:
        // the audit counted 467 FO4 + 653 FO76 BGSMs authored off —
        // paintings, magazines, signage — currently rendering with
        // full-strength white specular from their left-in-place
        // authoring defaults.
        if bgsm.specular_enabled {
            material.specular_color = bgsm.specular_color;
            material.specular_strength = bgsm.specular_mult;
        } else {
            material.specular_color = [0.0, 0.0, 0.0];
            material.specular_strength = 0.0;
        }
        state.set_specular = true;
        *touched = true;
    }
    if !state.set_glossiness {
        if !bgsm.specular_enabled {
            // #4654 — smoothness rode the specular block the artist
            // disabled; a matte material must not derive glossiness
            // (or, via `1 - smoothness`, roughness) from it.
        } else {
            // BGSM authors `smoothness` 0–1 (Bethesda Material Editor
            // convention); `Material::glossiness` is on the 0–100 NIF
            // scale (`classify_pbr_keyword` divides by 100). Multiply
            // by 100 to normalize — without this, BGSM-driven FO4
            // materials that don't keyword-match the metal/wood/glass
            // arms in `classify_pbr_keyword` fall through to the
            // glossiness fallback
            // with `roughness=0.95`, killing direct specular and the
            // RT-reflection metalness/roughness gate (Med-Tek floors).
            material.glossiness = bgsm.smoothness * 100.0;
        }
        state.set_glossiness = true;
        *touched = true;
    }
    // #1454 — BGSM authors Fresnel power (Schlick exponent for the
    // rim Fresnel term). Child-first: first BGSM in the template
    // chain wins. Vanilla FO4 defaults to 5.0, matching the
    // `ImportedMesh` default, so no vanilla regression; mod-authored
    // non-default values (power armor, shiny metals) were silently
    // falling back to 5.0 before this fix.
    if !state.set_fresnel {
        material.fresnel_power = bgsm.fresnel_power;
        state.set_fresnel = true;
        *touched = true;
    }
    // #1455 — BGSM authors greyscale-to-palette scale. Child-first.
    // Modulates the LUT remap intensity for NPC creature colour
    // variants (deathclaw, supermutant). Default 1.0 = no change.
    if !state.set_palette_scale {
        material.grayscale_to_palette_scale = bgsm.grayscale_to_palette_scale;
        state.set_palette_scale = true;
        *touched = true;
    }
    // #2607 / #2608 (FO4-D7-02 / FO4-D7-03) — two more BGSM field
    // groups that decoded correctly and were dropped at this exact
    // hop. Both are enable-bit gated; see the fn docs for why
    // unconditional forwarding would be fabrication rather than
    // translation.
    forward_bgsm_rim_subsurface(material, bgsm, &mut state.set_rim, &mut state.set_subsurface, touched);
    forward_bgsm_env_map_scale(material, bgsm, &mut state.set_env_map_scale, touched);
}

/// #5735 — the alpha / texture-addressing / boolean-flag group (mat
/// alpha, UV offset/scale, clamp mode, two-sided/decal, alpha-test with
/// its chain-local threshold sentinel (#2212), alpha-blend), one chain
/// step per call, verbatim move.
#[derive(Default)]
struct BgsmAlphaAddressingState {
    set_alpha: bool,
    set_uv: bool,
    set_clamp_mode: bool,
    set_blend: bool,
    set_alpha_test: bool,
}

fn apply_bgsm_alpha_and_addressing(
    bgsm: &BgsmFile,
    state: &mut BgsmAlphaAddressingState,
    material: &mut ImportedMaterial,
    touched: &mut bool,
) {
    if !state.set_alpha {
        material.mat_alpha = bgsm.base.alpha;
        state.set_alpha = true;
        *touched = true;
    }
    if !state.set_uv {
        material.uv_offset = [bgsm.base.u_offset, bgsm.base.v_offset];
        material.uv_scale = [bgsm.base.u_scale, bgsm.base.v_scale];
        state.set_uv = true;
        *touched = true;
    }
    // #3507 — `tile_u`/`tile_v` are BGSM's own texture-address-mode
    // authoring channel (`base.rs:174-175` decodes them from the
    // same bit-packed byte nif.xml's `TexClampMode` enum uses:
    // bit 1 = S-axis wrap, bit 0 = T-axis wrap), separate from and
    // in addition to the NIF shader property's `texture_clamp_mode`
    // field this issue's sibling fix restores.
    if !state.set_clamp_mode {
        material.texture_clamp_mode =
            ((bgsm.base.tile_u as u8) << 1) | (bgsm.base.tile_v as u8);
        state.set_clamp_mode = true;
        *touched = true;
    }
    // Boolean gameplay flags OR across the template chain — if
    // ANY ancestor marks the material as two-sided / decal /
    // alpha-test, the concrete instance is too.
    if bgsm.base.two_sided {
        material.two_sided = true;
        *touched = true;
    }
    if bgsm.base.decal {
        material.is_decal = true;
        *touched = true;
    }
    // #2212 (NIFAL-D8-01) — the boolean itself stays a pure OR
    // across the chain (matches the `two_sided` / `decal` siblings
    // above and the doc comment's stated policy), but the
    // threshold payload uses the chain-local `set_alpha_test`
    // sentinel, not `material.alpha_test`'s value, so a NIF
    // F4SF2-bit-25-synthesized default (pre-set before this loop
    // runs) can never outrank the authored BGSM `alpha_test_ref`.
    if bgsm.base.alpha_test {
        material.alpha_test = true;
        if !state.set_alpha_test {
            material.alpha_threshold = f32::from(bgsm.base.alpha_test_ref) / 255.0;
            state.set_alpha_test = true;
        }
        *touched = true;
    }
    // BGSM alpha-blend forwarding. FO4+ moved per-material blend
    // state out of NiAlphaProperty into BGSM, so a BGSM-only
    // glass / decal authored with `alpha_blend_mode.function == 1`
    // (Standard) leaves the NIF-side `has_alpha` at false and
    // every Institute / lab pane renders fully opaque
    // (`INSTANCE_FLAG_ALPHA_BLEND` never sets → MATERIAL_KIND_GLASS
    // never classifies → opaque path).
    //
    // Child-first precedence (matches the texture / scalar walks):
    // first authored function > 0 wins. function == 0 (None)
    // intentionally does NOT clear an already-set blend — a leaf
    // that opts out shouldn't erase a parent's blend authoring.
    //
    // BGSM `src_blend` / `dst_blend` are already Gamebryo-native
    // values — `bgsm_blend_to_gamebryo` just narrows the `u32`
    // to the `u8` the renderer's blend-factor field expects, no
    // translation. See its doc for why (#1823, regression of a
    // wrong #1651 fix that assumed a GL-style enum requiring a
    // swap).
    if !state.set_blend && bgsm.base.alpha_blend_mode.function > 0 {
        material.has_alpha = true;
        material.src_blend_mode = bgsm_blend_to_gamebryo(bgsm.base.alpha_blend_mode.src_blend);
        material.dst_blend_mode = bgsm_blend_to_gamebryo(bgsm.base.alpha_blend_mode.dst_blend);
        state.set_blend = true;
        *touched = true;
    }
}

/// The BGSM (shader-material) arm of [`crate::asset_provider::material::merge::merge_external_material`].
///
/// `Some(outcome)` means the merge is finished and the caller returns it
/// verbatim — the two resolve-failure paths; `None` means the arm merged what
/// it had and the caller continues to the shared tail.
///
/// The ~16 `set_*` sentinels move in here with it. The issue proposed lifting
/// them into a `MergeSentinels` struct threaded through both arms, on the
/// assumption they were shared state — they are not. Every one is written and
/// read only within this arm (the BGEM arm has its own `authored_*` locals),
/// so they are plain locals and the struct is unnecessary. They track "has a
/// BGSM in THIS resolver chain already claimed this slot", which is why they
/// cannot be inferred from the field values: the NIF side defaults several of
/// them to concrete values.
pub(super) fn merge_bgsm_arm(
    material: &mut ImportedMaterial,
    provider: &mut MaterialProvider,
    pool: &mut byroredux_core::string::StringPool,
    path: &str,
    cdb_pbr_fallback: bool,
    touched: &mut bool,
    texture_exists: &dyn Fn(&str) -> bool,
) -> Option<MergeOutcome> {
    // BGSM/BGEM scalar-override state. The `Option<String>` slots use
    // `is_none()` to detect "NIF left this empty", but scalar PBR fields
    // default to concrete values on the NIF side (e.g. emissive_mult = 0.0,
    // specular_strength = 1.0), so we can't key off the default.
    // Instead we track per-field "has a BGSM entry already overridden
    // this slot" flags — BGSM resolver chain is walked child-first so
    // the first authored value wins, matching the texture-slot policy.
    // Pre-#583 every scalar the BGSM parser decoded was silently dropped
    // and the mesh rendered on NIF-fallback PBR.
    // #3507 — `tile_u`/`tile_v` (BGSM's texture-address authoring channel)
    // dropped on the floor, same shape as the NIF-side arm this issue
    // paired with.
    // #2607 — the v<8 rim / backlight / subsurface group. Backlight shares
    // `set_rim`: the format gives it no enable bit of its own.
    // #2608 — env-map mask scale, authored only on the v<10 base layout.
    // #2212 (NIFAL-D8-01) — chain-local, unlike `material.alpha_test`
    // itself. The NIF F4SF2 bit-25 path (`dedicated_shader.rs`) can
    // pre-set `material.alpha_test = true` before this loop ever runs, so
    // gating the threshold payload on `!material.alpha_test` (as the code
    // used to) let that lower-priority NIF-synthesized default block the
    // authored BGSM `alpha_test_ref` from ever landing. Track "has a BGSM
    // in THIS chain already set the threshold" separately from the
    // OR'd boolean, matching every other payload-carrying field above.

    let Some(resolved) = provider.resolve_bgsm(path) else {
        // #3230 — a Starfield session reaches here having genuinely
        // tried and missed, which is the state the CDB flip describes.
        // Taking it BEFORE the diagnostic below is deliberate: that
        // warning's whole premise ("keeps its NIF-native keyword-
        // classified material") is false once the flip runs.
        if cdb_pbr_fallback {
            // #5284 — the shared tail (this hand copy skipped the trace).
            return Some(super::resolve_through_cdb(
                material, provider, pool, path, touched, texture_exists, None,
            ));
        }
        // #2601 — `resolve_bgsm` already logged WHY the resolve failed
        // (missing archive entry, parse error, template-cycle recovery
        // failure — see its own `log::warn!` sites) and recorded `path`
        // into `failed_paths` so repeat failures don't re-spam the log.
        // What neither of those says is the CONSEQUENCE decided right
        // here: this mesh keeps whatever `into_imported_material`
        // (crates/nif) already guessed from the NIF-native keyword
        // classifier — visually indistinguishable from a material that
        // was deliberately authored non-PBR. That's the documented root
        // cause of the recurring "chrome/posterized FO4 surface" class
        // (see feedback_chrome_means_missing_textures) — a broken BGSM
        // reference silently looks identical to intentional legacy
        // authoring. Logging the causal link at the point it's decided
        // means grepping for "keeps its keyword-classified fallback"
        // finds every mesh affected in one search, instead of having to
        // correlate `resolve_bgsm`'s low-level reason against which
        // REFRs actually dispatched as BGSM.
        log::warn!(
            "material '{}': BGSM resolve failed — mesh keeps its NIF-native \
             keyword-classified material (legacy Lambert guess) instead of \
             the authoritative BGSM PBR data",
            path
        );
        return Some(MergeOutcome::Unresolved);
    };
    // BGSM resolution succeeded — telemetry-only flag (no renderer
    // branch); the substantive work happens in the spec-glossiness
    // → metallic-roughness translation below.
    material.from_bgsm = true;
    // #4283 — both meanings this flag used to overload: the FO4
    // spec-glossiness convention, and "an external material resolved"
    // (the glass-promotion provenance `classify_glass_into_material_with_provenance`
    // reads).
    material.external_material_resolved = true;
    // HAIR-CLS-011 — the hair flag of the file the mesh names. Every `.bgsm`
    // stores the field, so its template's value is not consulted.
    material.material_file_hair = Some(resolved.file.hair);
    *touched = true;
    // #1352 — any successful BGSM resolve routes the material through
    // the Disney/PBR diffuse lobe, unconditionally. #2700 (FO4-D2-01):
    // `a0f75fc5` narrowed this to `resolved.walk().any(|s| s.file.pbr)`
    // — "BGSM is a container, not a BRDF declaration" — measured at 0
    // of 6,616 vanilla FO4 BGSMs, so the narrower gate silently
    // reverted #1352 across every vanilla FO4 surface with a green
    // test suite covering the divergence. It also went unnoticed that
    // this makes `forward_bgsm_rim_subsurface`'s rim/backlight/
    // subsurface scalars (#2607) dead weight for the same 100% of
    // content: that lobe is the only consumer of those fields, and it
    // was never selected. The metalness/roughness/F0 derivation just
    // below already treats every BGSM material as physically based
    // regardless of the `pbr` bit — that bit only changes HOW
    // metalness is derived (spec-color-as-F0 vs spec-color
    // chromaticity), never WHETHER the material is PBR — so gating
    // only the diffuse lobe on a bit real content essentially never
    // sets was an internally inconsistent narrower contract, not a
    // deliberate one (the `a0f75fc5` commit message never mentions
    // PBR routing). Restored to #1352's original, still-documented
    // intent (see the sibling tests in `tests/bgsm_merge.rs`).
    material.is_pbr = true;

    // ── Translation layer (BGSM spec-glossiness → standard PBR) ──
    //
    // The renderer consumes a single PBR contract: `albedo`,
    // `metalness`, `roughness`, `F0 = mix(0.04, albedo, metalness)`.
    // BGSM authors a DIFFERENT contract; how `specular_color * mult`
    // relates to metalness depends on the BGSM's `pbr` flag:
    //
    // * `pbr == true` (rare — 0 of 793 sampled vanilla FO4 BGSMs set
    //   it; almost exclusively modded content): the material was
    //   authored in a metallic-roughness workflow and `spec_color *
    //   mult` IS F0 directly (dielectric ≈ 0.04, conductor ≈ tinted).
    //   Luminance → metalness is correct here.
    //
    // * `pbr == false` (legacy spec-glossiness — essentially all
    //   vanilla FO4 architecture/clutter): `spec_color` is the Blinn
    //   highlight TINT, not F0. It is ~white `[1,1,1]` for every
    //   dielectric (concrete, wood, plaster, painted metal) and the
    //   `mult` only scales highlight strength. Keying metalness off
    //   luminance is not just wrong but BACKWARDS: vanilla
    //   `paintpeelingconcrete` authors `spec=[1,1,1] mult=1.0`
    //   (lum 1.0 → metalness 1.0, mirror-chrome concrete) while real
    //   metals author LOWER, often TINTED spec — `metalrubberductpipe`
    //   `[1,1,1] mult=0.73`, `metallocker` `[1,0.85,0.70] mult=0.45`.
    //   The only legacy signal that actually distinguishes a conductor
    //   is spec CHROMATICITY (conductor F0 is tinted; dielectric F0 is
    //   achromatic grey), so we derive metalness from spec-color
    //   saturation, which is invariant to `mult`. White spec → 0
    //   (concrete is dielectric); tinted spec → metallic (brass/gold/
    //   copper keep their look). Pure-white-spec steel reads dielectric
    //   — a minor under-read, but never the pervasive chrome the old
    //   luminance path produced. (Per-texel metalness from the spec
    //   map would recover white-spec steel; deferred — needs a
    //   metalness-map shader binding. See `feedback_format_translation`.)
    //
    // Roughness is `1 - smoothness` either way (the per-texel
    // `gloss_map` then modulates it in-shader: `mix(1, roughness,
    // glossSample)`), so the scalar is only the smooth-end of the lobe.
    //
    // Derivation is LEAF-only — the leaf author's choice is
    // authoritative; template parents are background defaults the
    // artist explicitly overrode if they set a different value.
    //
    // For metallic materials, also tint `material.diffuse_color` toward
    // the authored spec_color so the per-pixel `F0 = mix(0.04,
    // albedo, metalness)` lands on the right conductor tint when
    // the diffuse texture is BC1-desaturated (a known FO4 issue —
    // raw_metal_diff DDS textures lose saturation vs the authored
    // spec RGB). Pure dielectric materials keep `diffuse_color`
    // untouched so painted-plastic textures aren't shifted.
    let leaf = &resolved.file;
    // #4654 (PAR-D5-2026-09-21-02) / #4836 — everything derived from the
    // specular block is gated on the authored `specular_enabled` bit, because
    // a disabled block's fields are authoring defaults, not data:
    //
    // * roughness — the audit measured those files carrying authoring-default
    //   smoothness 1.0 (paintings, magazines, signage), so `1 - smoothness`
    //   would fabricate a near-mirror finish the specular-off choice exists to
    //   prevent;
    // * metalness — the same block feeds `bgsm_metalness`, and its defaults
    //   (white, mult 1) derive 1.0 on the `pbr` branch: a full conductor whose
    //   specular colour and strength were just zeroed below, which the shader
    //   renders as an ambient-only metal with no direct light at all. 405 of
    //   FO76's 25,888 BGSMs are exactly that;
    // * the conductor diffuse tint — a consequence of that metalness, so it
    //   must not fire on a metalness that was never derived.
    //
    // Roughness and the tint are left to whatever the NIF side classified —
    // the same treatment walker.rs gives a disabled `NiSpecularProperty`
    // (#696), which zeroes specular and leaves roughness to the classifier.
    // That includes the #3639 near-mirror fallback below, which is gated on
    // the enabled bit for exactly this reason (#5012). Metalness is not (#4941): FO4's spec-gloss model expresses a conductor
    // only through its specular block, so a disabled block authors a
    // dielectric. Deferring to the NIF side was assumed to land there too —
    // but `classify_pbr_keyword`'s metal arms (`metal`/`steel`/`iron`…,
    // `gold`/`silver`…) return 0.9 / 0.95 from the diffuse path alone, before
    // specular is consulted. Every FO4 NIF that inlines its diffuse beside the
    // `.bgsm` name was keyword-classified that way, so 33 vanilla shapes
    // (Sanctuary / Concord residential trim `trimmetalresidential01`,
    // `wroughtiron01` fences and gates, Diamond City railings) became
    // zero-specular conductors: 10% of the diffuse and no highlight.
    if !leaf.specular_enabled {
        material.metalness_override = Some(0.0);
    } else {
        let spec_r = leaf.specular_color[0] * leaf.specular_mult;
        let spec_g = leaf.specular_color[1] * leaf.specular_mult;
        let spec_b = leaf.specular_color[2] * leaf.specular_mult;
        // pbr: spec*mult is F0. Legacy: mult-free specular_color, since
        // `mult` only scales highlight strength, not F0 — see
        // `bgsm_metalness` doc comment (#1476).
        let metalness = if leaf.pbr {
            bgsm_metalness([spec_r, spec_g, spec_b], true)
        } else {
            bgsm_metalness(leaf.specular_color, false)
        };
        let roughness = (1.0 - leaf.smoothness).clamp(NEAR_MIRROR_ROUGHNESS_FLOOR, 1.0);
        material.metalness_override = Some(metalness);
        material.roughness_override = Some(roughness);
        if metalness > 0.5 {
            // #1591 — blend toward the mult-free `specular_color`, NOT
            // `spec_*` (= specular_color × specular_mult); the mult-bearing
            // `spec_*` stays for the pbr F0-luminance path above where
            // mult-as-scale is correct. See `conductor_diffuse_tint`.
            material.diffuse_color =
                conductor_diffuse_tint(material.diffuse_color, leaf.specular_color);
        }
    }
    // #2609 — the flag whose meaning is "authoritative PBR scalars were
    // merged", set at the exact site that merges them. Both arms above merge
    // one: the enabled arm both scalars, the disabled arm the dielectric
    // metalness its disabled block implies (#4941). `from_bgsm` above
    // cannot serve that role: the BGEM arm sets it too while leaving both
    // overrides `None` (BGEM authors no smoothness/specular), so a
    // consumer reading `from_bgsm` as "scalars present" is wrong on every
    // effect material. Keep this write adjacent to the two it describes.
    material.bgsm_pbr_scalars_authored = true;
    // #3898 — whether the NIF itself supplied the greyscale LUT before any
    // BGSM in this chain got a turn. `fill` is first-non-empty-wins, so a
    // NIF-supplied slot 3 (#2997) means every BGSM's own greyscale texture
    // LOSES the role — but the BGSM's palette *enable* bit is a statement
    // about the material, not about which texture resource is sampled, and
    // dropping it silently is what left the remap off. Captured before the
    // walk so a closer BGSM winning the slot mid-walk is distinguishable
    // from the NIF having won it outright — and CLEARED (#5106) the moment
    // a BGSM's path actually takes the slot, so ancestors of that BGSM key
    // on the real owner, not on the NIF that no longer holds it.
    let mut tex_slots = BgsmTextureSlotState {
        nif_supplied_greyscale_lut: material.textures.greyscale_lut.is_some(),
    };
    let mut scalars = BgsmScalarState::default();
    let mut alpha_addressing = BgsmAlphaAddressingState::default();
    for step in resolved.walk() {
        let bgsm = &step.file;
        // #5735 — the walk body moved verbatim into the three group
        // helpers above the fn; execution order is unchanged.
        apply_bgsm_texture_slots(
            bgsm,
            &mut tex_slots,
            material,
            pool,
            touched,
            texture_exists,
        );
        forward_bgsm_phase1_flags(material, bgsm, touched);

        // #1147 Phase 2b — BGSM v>=8 translucency suite. Same
        // child-first precedence as the flags above. The
        // `has_translucency` flag is the gate; if the child
        // already set it, the corresponding subsurface params
        // also came from the child and we don't overwrite them.
        // If `has_translucency` is set by this chain entry but
        // the params are still at default-zero, propagate them.
        if bgsm.translucency
            && material.translucency_transmissive_scale == 0.0
            && material.translucency_subsurface_color == [0.0; 3]
        {
            material.translucency_subsurface_color = bgsm.translucency_subsurface_color;
            material.translucency_transmissive_scale = bgsm.translucency_transmissive_scale;
            material.translucency_turbulence = bgsm.translucency_turbulence;
            material.translucency_thick_object = bgsm.translucency_thick_object;
            material.translucency_mix_albedo = bgsm.translucency_mix_albedo_with_subsurface_color;
            *touched = true;
        }
        apply_bgsm_scalars(bgsm, &mut scalars, material, touched);
        apply_bgsm_alpha_and_addressing(bgsm, &mut alpha_addressing, material, touched);
        // #2704 (FO4-D7-02) — Deferred: no consumer. These eleven BGSM
        // scalars decode correctly on the parser side (`bgsm.rs`) but
        // have no `ImportedMaterial` sink here, same deferred-consumer
        // class as the BGEM v21+/v22 glass-overlay suite above:
        //   * the entire wetness-control suite — `wetness_control_spec_scale`,
        //     `wetness_control_spec_power_scale`, `wetness_control_spec_min_var`,
        //     `wetness_control_env_map_scale`, `wetness_control_fresnel_power`,
        //     `wetness_control_metalness` — the authored input the ROADMAP
        //     M61 wet-surface feature would need
        //   * `custom_porosity`, `porosity_value` (v>=9 porosity pair)
        //   * `adaptive_emissive_exposure_offset` (v>=13 adaptive-emissive tuning)
        //   * `aniso_lighting`
        //   * `external_emittance`
        // No runtime effect today; flagging so the next completeness
        // sweep can tell "not yet wired" from "overlooked".
        //
        // #4667 (PAR-D5-2026-09-21-03) — the ledger extends to the fields
        // the audit's `bgsm-fields` probe measured as authored-but-dropped
        // beyond the eleven above. Same bucket: decoded on the parser
        // side, no sink here, no per-field visual claim made (the runtime
        // semantics are unverified against a reference renderer). Counts
        // are vanilla files authoring a non-default value:
        //   * FO76 v22 emissive model — `lum_emittance != 0`: 25,813 BGSM;
        //     `use_adaptive_emissive`: 3,272; BGEM
        //     `adaptive_emissive_final_exposure_max`: 4,101
        //   * FO76 `base.depth_bias`: 230; `base.mask_writes != ALL`: 57
        //     (the two with clear renderer sinks — stencil/depth control
        //     — so they are the first candidates to WIRE, not just record)
        //   * FO4 `decal_no_fade`: 356; `dissolve_fade`: 23;
        //     `glowmap`: 154 (FO4) / 289 (FO76) — see #4430, which tracks
        //     the glowmap FLAG from the NIF side
        //   * BGEM `falloff_color_enabled`: 2 / 107; `envmap_min_lod`: 11/19
        //   * `cast_shadows=false`: 327 / 778 — the NIF-side
        //     `Cast_Shadows` equivalent is equally unread
        // Correctly NOT in this ledger: `receive_shadows=false` appears on
        // 6,552/6,616 FO4 and 25,888/25,888 FO76 BGSMs, so it cannot
        // plausibly mean "unshadowed" and is rightly left alone (#2704's
        // original note already declined it).
        //
        // #6848 (FO4-2026-11-10-D2-04) — the remaining parsed-but-unmerged
        // groups, counted over vanilla Fallout4 (6,616 BGSM / 283 BGEM)
        // files authoring a non-default value; no visual claim is made:
        //   * `base.z_buffer_write = false`: 17 BGSM (8 are blended decals,
        //     which the spawn path already forces to `z_write = false`; the
        //     other 9 are hair, a sign and a minigun belt); `= true` on 40
        //     BGEM; `base.z_buffer_test = false`: 1 BGSM / 1 BGEM. The only
        //     group with a canonical sink on the other side
        //     (`Material.z_write` / `z_test`, fed from the NIF only; FO4
        //     BSTriShape carries no NiZBufferProperty). Wire it only after
        //     a capture shows a difference.
        //   * `screen_space_reflections`: 17; `wetness_control_ssr`: 2
        //     (the engine has no SSR pass); `non_occluder`: 138;
        //     `refraction_falloff`: 7
        //   * `hair_tint_color`: 18 (`hair` itself is read, for the hair
        //     class), `skin_tint`: 20, `facegen`:
        //     12, `tree`: 60, `tessellate`: 70, `skew_specular_alpha`: 1,
        //     `assume_shadowmask`: 12, `enable_editor_alpha_ref`: 258
        //   * BGEM `emittance_color`; `blood_enabled` / `falloff_enabled`
        //     (read only by the glass predicate); the `adaptive_emissive_*`
        //     tuning, `adaptive_emissive_final_exposure_min` included
        //
        // #7140 (PAR-D5-2026-11-20-03) — the groups #6848 still left out,
        // counted by the parsers audit's `bgsmcount` probe over vanilla
        // Fallout4 and SeventySix materials; no visual claim is made:
        //   * `base.refraction` / `refraction_power` (BGSM and BGEM): FO4
        //     `refraction_power != 0` 10 BGSM / 6 BGEM; FO76 `refraction` 53
        //     / 44, `refraction_power != 0` 69 / 98. Not glass (#2626, see
        //     `material/mod.rs`): a screen-space distortion (heat shimmer,
        //     force fields) the engine has no pass for — the first
        //     candidate here to WIRE once one exists
        //   * `environment_mapping_window`: 13, `environment_mapping_eye`: 8
        //     (FO4); `hide_secret`
        //   * the tessellation scalars beside the `tessellate` flag —
        //     `displacement_texture_bias`, `displacement_texture_scale`,
        //     `tessellation_pn_scale`, `tessellation_base_factor`,
        //     `tessellation_fade_distance`: non-zero on all 25,948 FO76
        //     BGSMs, the parser's default rather than authored intent, and
        //     the engine does not tessellate (the displacement texture slot
    //     itself is bound above)
        //   * FO76's terrain block: `terrain` (150 BGSM),
        //     `terrain_unk_int1`, `terrain_threshold_falloff`,
        //     `terrain_tiling_distance`, `terrain_rotation_angle`
        //
        // #7165 — two deferrals documented elsewhere in this file, named here
        // so the ledger holds every unmerged field:
        //   * `distance_field_alpha_texture` (#2642, beside the texture
        //     fills): no texture role or shader consumer yet
        //   * BGEM `environment_mapping_mask_scale` (#2608, in the BGEM arm):
        //     left unforwarded deliberately, pending its own shading evidence
        //
        // #7178 — the field names BGSM and BGEM both declare, recorded per
        // struct (one plain mention above used to clear both). Same deferred
        // class as the entries above: parsed, no sink, no visual claim:
        //   * BGSM `adaptive_emissive_exposure_offset`, BGSM
        //     `adaptive_emissive_final_exposure_min`, BGSM
        //     `adaptive_emissive_final_exposure_max`, BGSM `glowmap`
        //   * BGEM `adaptive_emissive_exposure_offset`, BGEM
        //     `adaptive_emissive_final_exposure_min`, BGEM `glowmap` (BGEM
        //     `adaptive_emissive_final_exposure_max` and BGEM `emittance_color`
        //     are named above)
        // `bgsm_merge.rs`'s `every_parsed_sidecar_field_is_merged_or_in_the_ledger`
        // fails when a parser field is neither read here nor named in this
        // ledger.
    }
    // #3639 — `smoothness == 1.0` lowers `roughness` to the 0.04 clamp
    // floor above (near-mirror dielectric). `triangle.frag` only
    // modulates that back up via the per-texel gloss map (`mat.
    // glossMapIndex != 0u` branch: `roughness = mix(1.0, roughness,
    // glossTexel.r)`); with no map there is nothing to modulate with,
    // and the material is stuck at the floor with no per-pixel escape.
    // The walk above is the full template-chain resolution (a parent
    // can still supply the slot the leaf doesn't), so only fall back
    // once it's had every chance to fill `smooth_spec`. The fallback is
    // the classifier's no-signal roughness for materials without a usable
    // gloss binding (#6818).
    //
    // #3905 (NIFAL-2026-09-05-D1-01) — this predicate is the AUTHORED
    // path; the shader escape it restores is gated on the RESOLVED
    // bindless index (`glossMapIndex != 0u`). An authored-but-
    // unresolvable gloss map (missing from the archive, failed load)
    // satisfies `is_some()` here and still resolves to handle 0 there, so
    // it stayed pinned at the floor. That gap cannot be closed here:
    // `MaterialProvider.archives` is the MATERIALS pool
    // (`--materials-ba2` + the mesh archives scanned for CDBs), while
    // textures resolve out of `TextureProvider`'s separate
    // `texture_archives` pool — this boundary has no way to ask whether a
    // texture path will resolve. What it does have, and spawn does not,
    // is the full template chain. So the split is by what each site can
    // see: this arm owns "no gloss map authored anywhere in the chain",
    // and `material_translate::resolve_unresolved_gloss_neutral_roughness`
    // owns "authored, but resolved to handle 0", using the shader's own
    // predicate. Both apply `NEAR_MIRROR_NEUTRAL_ROUGHNESS`, and the
    // spawn pass is a no-op on materials this arm already neutralised.
    //
    // #5012 — only on the enabled arm. The premise ("smoothness 1.0 lowered
    // roughness to the floor above") holds only there; a disabled specular
    // block derives no roughness, so its left-in-place smoothness 1.0 must
    // not reach one through this back door either. Ungated, 247 FO4 and 619
    // FO76 spec-off files took 0.5 while the other spec-off files kept the
    // NIF-side value — one authoring intent, two outcomes.
    if leaf.specular_enabled {
        let spec_r = leaf.specular_color[0] * leaf.specular_mult;
        let spec_g = leaf.specular_color[1] * leaf.specular_mult;
        let spec_b = leaf.specular_color[2] * leaf.specular_mult;
        let metalness = if leaf.pbr {
            bgsm_metalness([spec_r, spec_g, spec_b], true)
        } else {
            bgsm_metalness(leaf.specular_color, false)
        };
        let roughness = (1.0 - leaf.smoothness).clamp(NEAR_MIRROR_ROUGHNESS_FLOOR, 1.0);
        material.metalness_override = Some(metalness);
        material.roughness_override = Some(roughness);
        if metalness > 0.5 {
            material.diffuse_color = conductor_diffuse_tint(material.diffuse_color, leaf.specular_color);
        }
    }
    // #3639 — `smoothness == 1.0` lowers `roughness` to the renderer's 0.04
    // clamp floor (near-mirror dielectric). `triangle.frag` only
    // modulates that back up via the per-texel gloss map (`mat.
    // glossMapIndex != 0u` branch: `roughness = mix(1.0, roughness,
    // glossTexel.r)`); with no map there is nothing to modulate with,
    // and the material is stuck at the floor with no per-pixel escape.
    // The walk above is the full template-chain resolution (a parent
    // can still supply the slot the leaf doesn't), so only fall back
    // once it's had every chance to fill `smooth_spec`. The fallback is
    // the classifier's no-signal roughness for materials without a usable
    // gloss binding (#6818).
    //
    // #3905 (NIFAL-2026-09-05-D1-01) — this predicate is the AUTHORED
    // path; the shader escape it restores is gated on the RESOLVED
    // bindless index (`glossMapIndex != 0u`). An authored-but-
    // unresolvable gloss map (missing from the archive, failed load)
    // satisfies `is_some()` here and still resolves to handle 0.
    // What it does not have, and spawn does not, is the full template
    // chain. So the split is by what each site can see: this arm owns
    // "no gloss map authored anywhere in the chain",
    // and `material_translate::resolve_unresolved_gloss_neutral_roughness`
    // owns "authored, but resolved to handle 0", using the shader's own
    // predicate. Both apply `NEAR_MIRROR_NEUTRAL_ROUGHNESS`, and the
    // spawn pass is a no-op on materials this arm already neutralised.
    //
    // #5012 — only on the enabled arm. The premise ("smoothness 1.0 lowered
    // roughness to the floor above") holds only there; a disabled specular
    // block derives no roughness, so its left-in-place smoothness 1.0 must
    // not reach one through this back door either. Ungated, 247 FO4 and 619
    // FO76 spec-off files took 0.5 while the other spec-off files kept the
    // NIF-side value — one authoring intent, two outcomes.
    if leaf.specular_enabled && leaf.smoothness >= 1.0 && material.textures.smooth_spec.is_none() {
        material.roughness_override = Some(NEAR_MIRROR_NEUTRAL_ROUGHNESS);
    }

    None
}
