//! Per-REFR placement expansion + texture overrides.
//!
//! Two related concerns share this module because they both transform a
//! single placed reference into the inputs `spawn_placed_instances`
//! consumes downstream:
//!
//! * **Placement expansion** — PKIN (Pack-In) and SCOL (Static Collection)
//!   REFRs fan out into multiple synthetic placements at composed
//!   transforms. A normal REFR returns a single-entry vec; PKIN/SCOL
//!   return one entry per content reference. See #585 (SCOL) and #589
//!   (PKIN / FO4-DIM4-03).
//!
//! * **Texture overrides** — XATO, XTNM, and XTXR sub-records on a REFR
//!   shadow specific texture slots of its base mesh.
//!   `RefrTextureOverlay` carries the resolved per-slot paths through to
//!   spawn time, where they take precedence over the cached `ImportedMesh`
//!   reads without mutating the cache. See #584 (FO4-DIM6-02).
//!
//! Test coverage lives in three sibling files
//! (`cell_loader_pkin_expansion_tests`, `cell_loader_scol_expansion_tests`,
//! `cell_loader_refr_texture_overlay_tests`); each picks up these items
//! through the `pub(crate) use` re-exports in `cell_loader`.

use byroredux_core::ecs::{GlobalTransform, Transform};
use byroredux_core::math::{Quat, Vec3};
use byroredux_core::string::{FixedString, StringPool};
use byroredux_plugin::esm;

use crate::asset_provider::MaterialProvider;

use crate::zup_yup::euler_zup_to_quat_yup_refr;

/// Per-REFR texture overlay computed from XATO / XTNM / XTXR sub-records
/// (#584). A populated overlay overrides specific texture slots of the
/// REFR's base mesh; precedence is:
///
/// 1. XATO full-TXST overlay (and XTNM for LAND-scoped refs) fills any
///    slots the referenced `TextureSet` carries.
/// 2. XTXR per-slot swaps override individual slots — later XTXR entries
///    win for the same slot.
/// 3. If the overlay picked up a `material_path` (MNAM-only TXSTs), the
///    BGSM chain fills any still-empty slot.
///
/// Applied at spawn time inside `spawn_placed_instances`, shadowing the
/// cached `ImportedMesh` reads. The original `ImportedMesh` is never
/// mutated — the overlay is a per-REFR shadow that respects the
/// process-lifetime NIF import cache.
///
/// Pre-#584, 37 % of vanilla Fallout4.esm TXSTs (140 / 382, MNAM-only)
/// parsed cleanly into `EsmCellIndex.texture_sets` with nowhere to go.
#[derive(Debug, Default, Clone)]
pub(crate) struct RefrTextureOverlay {
    /// Texture-slot paths interned through the engine [`StringPool`]
    /// (#609 / D6-NEW-01) so REFR overlays share the same dedup table
    /// as `ImportedMesh` and avoid per-overlay heap allocations.
    pub(crate) diffuse: Option<FixedString>,
    pub(crate) normal: Option<FixedString>,
    pub(crate) glow: Option<FixedString>,
    pub(crate) height: Option<FixedString>,
    pub(crate) env: Option<FixedString>,
    pub(crate) env_mask: Option<FixedString>,
    /// Raw BSShaderTextureSet slot 6 — Skyrim MultiLayerParallax inner layer,
    /// FO76 specular. Preserved under the wire-slot name so the shared
    /// game-aware table chooses the canonical destination at spawn.
    pub(crate) inner: Option<FixedString>,
    /// BGSM smoothness/specular-strength mask. This is not the standalone
    /// specular-colour role and must remain distinct through translation.
    pub(crate) smooth_spec: Option<FixedString>,
    /// BGSM/BGEM semantic specular-colour role. Kept separate from
    /// `specular`, which is raw BSShaderTextureSet slot 7.
    pub(crate) external_specular: Option<FixedString>,
    pub(crate) specular: Option<FixedString>,
    /// FO4/FO76 TX02 wrinkle texture. This is a distinct canonical role;
    /// aliasing it to `env_mask` is the TXST/NIF ordering regression this
    /// overlay boundary is responsible for preventing.
    pub(crate) wrinkle: Option<FixedString>,
    /// Starfield TXST TX19 (SMM-SRC-009). A named role, like `wrinkle`.
    pub(crate) opacity: Option<FixedString>,
    /// Starfield TXST TX09 and TX08 (SMM-SRC-009), named roles likewise.
    pub(crate) roughness: Option<FixedString>,
    pub(crate) metalness: Option<FixedString>,
    /// Starfield TXST TX17 (SMM-SRC-009), likewise.
    pub(crate) occlusion: Option<FixedString>,
    /// BGSM v>2 / BGEM `lighting_texture`. Like `wrinkle`, this has no
    /// `BSShaderTextureSet` wire-slot analog (a raw TXST/XTXR override
    /// can never carry it) — the only producer is `fill_from_bgsm`, on
    /// a `.bgsm`/`.bgem` `material_path` override. See #2594.
    pub(crate) lighting: Option<FixedString>,
    /// BGSM v>2 `flow_texture` (BGEM does not author this field). Same
    /// no-wire-slot shape as `lighting` above. See #2594.
    pub(crate) flow: Option<FixedString>,
    // ── #4434 — BGSM/BGEM named-role output ─────────────────────────
    //
    // `fill_from_bgsm` used to route these four into the wire-slot fields
    // above (`glow`, `height`, `inner`), which the spawn side resolves
    // through `slot_to_role` — so on an FO4/FO76 host a BGSM displacement
    // map resolved as GreyscaleLut (never Height), a BGSM glow map on a
    // tint-family shape resolved as Tint over the NIF's `_sk` mask, and a
    // BGEM/BGSM inner layer on an FO76-layout host resolved as Specular:
    // the exact wire-vocabulary leak #2695 closed on the NIF side. These
    // fields carry the ROLE the BGSM field names directly (the same roles
    // `merge_external_material` writes); the spawn side binds them
    // without consulting the slot table. Wire-slot fields stay TXST/XTXR
    // only.
    ///
    /// BGSM/BGEM `glow_texture` — the Emissive role.
    pub(crate) bgsm_emissive: Option<FixedString>,
    /// BGSM `displacement_texture` — the Height role (a tessellation
    /// displacement input, NOT a palette LUT).
    pub(crate) bgsm_height: Option<FixedString>,
    /// BGSM `greyscale_texture` / BGEM `grayscale_texture` — the
    /// GreyscaleLut (palette/gradient) role. Carried independently of
    /// `bgsm_height`: a BGSM authoring both (e.g. the mirelurk
    /// `fishingnet_nvtess.bgsm`) binds each to its own role instead of
    /// racing for one wire slot.
    pub(crate) bgsm_greyscale_lut: Option<FixedString>,
    /// BGSM `inner_layer_texture` — the InnerLayer role.
    pub(crate) bgsm_inner_layer: Option<FixedString>,
    pub(crate) material_path: Option<FixedString>,
    /// Resolved MSWP entries from the REFR's `XMSP` sub-record (#971).
    /// Each pair substitutes a BGSM/BGEM material path on the base
    /// mesh's authored material slots — e.g. Raider armour colour
    /// variants, station-wagon rust patterns, Vault decay overlays.
    /// Per-shape application happens at mesh-spawn time (the overlay
    /// itself only tracks a single `material_path`); this list rides
    /// through so the spawn path can walk it once it knows the host
    /// mesh's per-shape material assignments.
    pub(crate) material_swaps: Vec<esm::records::MaterialSwapEntry>,
    /// `TextureSet.flags & 0x04` — DNAM `HasModelSpaceNormals` bit
    /// (FO4 TXST records). Set when the overlay's normal slot came
    /// from a TXST that explicitly authors a model-space normal map
    /// (vs the default tangent-space). Fed into the spawn-side
    /// `effect_shader_flags` OR with the BGSM-sourced bit from
    /// `pack_imported_material_flags` so the renderer's existing
    /// `MAT_FLAG_BGSM_MODEL_SPACE_NORMALS` consumer at
    /// `triangle.frag:1019` fires for direct-TXST overrides too —
    /// not just BGSM-routed materials. See #972 / FO4-D4-NEW-09.
    pub(crate) model_space_normals: bool,
}

impl RefrTextureOverlay {
    /// First-non-empty-wins fill for an overlay slot. Routes through
    /// the engine [`StringPool`] so the resolved path lives in one
    /// dedup table shared with `ImportedMesh`. See #609.
    fn fill(slot: &mut Option<FixedString>, value: Option<&str>, pool: &mut StringPool) {
        if slot.is_none()
            && let Some(v) = value
                && !v.is_empty() {
                    *slot = Some(pool.intern(v));
                }
    }

    fn merge_from_texture_set(&mut self, ts: &esm::cell::TextureSet, pool: &mut StringPool) {
        // Capture the normal-slot state BEFORE the fill so we can detect
        // whether this TXST actually contributed the normal (first-wins
        // policy in `fill`). The model-space-normals flag is meaningful
        // only when this TXST's normal slot is the one the renderer
        // ends up sampling.
        let normal_was_empty = self.normal.is_none();
        Self::fill(&mut self.diffuse, ts.diffuse.as_deref(), pool);
        Self::fill(&mut self.normal, ts.normal.as_deref(), pool);
        Self::fill(&mut self.glow, ts.glow.as_deref(), pool);
        Self::fill(&mut self.height, ts.height.as_deref(), pool);
        Self::fill(&mut self.env, ts.env.as_deref(), pool);
        Self::fill(&mut self.env_mask, ts.env_mask.as_deref(), pool);
        Self::fill(&mut self.inner, ts.inner.as_deref(), pool);
        Self::fill(&mut self.specular, ts.specular.as_deref(), pool);
        Self::fill(&mut self.wrinkle, ts.wrinkle.as_deref(), pool);
        Self::fill(&mut self.opacity, ts.opacity.as_deref(), pool);
        Self::fill(&mut self.roughness, ts.roughness.as_deref(), pool);
        Self::fill(&mut self.metalness, ts.metalness.as_deref(), pool);
        Self::fill(&mut self.occlusion, ts.occlusion.as_deref(), pool);
        Self::fill(&mut self.material_path, ts.material_path.as_deref(), pool);
        // #972 / FO4-D4-NEW-09 — propagate `HasModelSpaceNormals` (bit 2
        // of `TextureSet.flags`) only when this TXST actually contributed
        // the normal slot. Two TXSTs layered on the same REFR (XATO →
        // XTNM) could disagree on the flag — the one that wrote the
        // normal owns the interpretation. Skip when the normal slot was
        // already populated by an earlier source.
        const TXST_FLAG_MODEL_SPACE_NORMALS: u16 = 0x04;
        if normal_was_empty
            && self.normal.is_some()
            && (ts.flags & TXST_FLAG_MODEL_SPACE_NORMALS) != 0
        {
            self.model_space_normals = true;
        }
    }

    /// Apply a single XTXR slot swap. `slot_index` selects a NIF texture-set
    /// role on the host mesh. The source TXST has already been translated
    /// from its different TXnn ordering into named roles, so this match is
    /// intentionally NIF-role order rather than raw ESM index order. Later
    /// XTXR for the same role overwrites.
    ///
    /// #3187 — slot 5 is the one exception to "one slot, one ESM field":
    /// `esm::cell::support.rs`'s TX02 routing stores the value in
    /// `ts.env_mask` on Skyrim but in `ts.wrinkle` on FO4/FO76/Starfield
    /// (its own TX02→wrinkle-vs-env_mask branch, keyed on game, decided at
    /// ESM-parse time — see that file). `apply_slot_swap` has no game
    /// context here to pick the right field, but the two are mutually
    /// exclusive on any single `TextureSet` (support.rs's branch always
    /// populates exactly one), so trying both is safe. The *role* this
    /// value actually plays (`EnvironmentMask` vs `Wrinkle`) is still
    /// decided downstream, per-shape, by `slot_to_role` — see
    /// `spawn/mesh_instance.rs`'s `pick(5, .., TextureRole::Wrinkle)`. This
    /// function stays a dumb slot→field carrier; `slot_to_role` remains the
    /// sole arbiter of what a slot means.
    fn apply_slot_swap(
        &mut self,
        ts: &esm::cell::TextureSet,
        slot_index: u32,
        pool: &mut StringPool,
    ) {
        let src = match slot_index {
            0 => ts.diffuse.as_deref(),
            1 => ts.normal.as_deref(),
            2 => ts.glow.as_deref(),
            3 => ts.height.as_deref(),
            4 => ts.env.as_deref(),
            5 => ts.env_mask.as_deref().or(ts.wrinkle.as_deref()),
            6 => ts.inner.as_deref(),
            7 => ts.specular.as_deref(),
            _ => return,
        };
        let Some(path) = src else { return };
        if path.is_empty() {
            return;
        }
        let dest = match slot_index {
            0 => &mut self.diffuse,
            1 => &mut self.normal,
            2 => &mut self.glow,
            3 => &mut self.height,
            4 => &mut self.env,
            5 => &mut self.env_mask,
            6 => &mut self.inner,
            7 => &mut self.specular,
            _ => return,
        };
        *dest = Some(pool.intern(path));
        // #972 / FO4-D4-NEW-09 — XTXR for slot 1 (normal) replaces the
        // normal source, so adopt the new TXST's `HasModelSpaceNormals`
        // bit as well. Later XTXR for the same slot wins on both the
        // path and the flag (authoring-order semantics).
        if slot_index == 1 {
            const TXST_FLAG_MODEL_SPACE_NORMALS: u16 = 0x04;
            self.model_space_normals = (ts.flags & TXST_FLAG_MODEL_SPACE_NORMALS) != 0;
        }
    }

    /// Walk the overlay's `material_path` BGSM/BGEM chain and fill any
    /// still-empty texture slot. Matches `merge_external_material`'s
    /// first-wins policy so REFR overlays and per-mesh imports agree on
    /// precedence for MNAM-only TXSTs. No-op when the path isn't a
    /// `.bgsm` / `.bgem` or the provider can't resolve it.
    ///
    /// #2708 (SF-D9-02) — this is a SECOND, parallel external-material
    /// resolver alongside `asset_provider::merge_external_material`, and
    /// it covers fewer formats: it has no Starfield `.mat` arm, so a `.mat`
    /// `material_path` fills no overlay role here. The material's data
    /// still reaches the spawned mesh: when the overlay's path differs from
    /// the mesh's own, `resolve_mesh_paths` merges it through
    /// `merge_external_material`, whose `.mat` arm reads a loose file or
    /// the Component Database (#4290). What differs is precedence. A
    /// texture filled here overrides the mesh's path, while a `.mat` target
    /// gets only that merge, so a NIF-authored path keeps its slot unless
    /// it resolves in no loaded archive and the target's does (#4636).
    /// Do NOT add a second one-off `.mat` arm here — to close that gap,
    /// route both resolvers through one shared "resolve external material →
    /// roles" helper.
    ///
    /// `pub(crate)` (rather than private) since #973's per-shape MSWP
    /// consumer (`mesh_instance.rs::resolve_mesh_paths`) re-fires this
    /// walk against a shape-scoped clone of the overlay whose
    /// `material_path` has been swapped to that shape's MSWP target —
    /// the REFR-level walk below only ever resolves the overlay's own
    /// single `material_path`.
    pub(crate) fn fill_from_bgsm(
        &mut self,
        provider: &mut MaterialProvider,
        pool: &mut StringPool,
    ) {
        let Some(path_sym) = self.material_path else {
            return;
        };
        // `pool.resolve` returns the canonical lowercased form, so this
        // doubles as the suffix-dispatch check without an extra
        // `to_ascii_lowercase` allocation.
        let path: String = match pool.resolve(path_sym) {
            Some(s) => s.to_string(),
            None => return,
        };
        if path.ends_with(".bgsm") {
            let Some(resolved) = provider.resolve_bgsm(&path) else {
                return;
            };
            for step in resolved.walk() {
                let f = &step.file;
                Self::fill(&mut self.diffuse, Some(f.diffuse_texture.as_str()), pool);
                Self::fill(&mut self.normal, Some(f.normal_texture.as_str()), pool);
                // #4434 — `glow_texture` is the Emissive ROLE; it used to
                // ride the wire-slot-2 field, which on an FO4 tint-family
                // host resolved as Tint over the NIF's `_sk` mask.
                Self::fill(
                    &mut self.bgsm_emissive,
                    Some(f.glow_texture.as_str()),
                    pool,
                );
                Self::fill(
                    &mut self.smooth_spec,
                    Some(f.smooth_spec_texture.as_str()),
                    pool,
                );
                Self::fill(
                    &mut self.external_specular,
                    Some(f.specular_texture.as_str()),
                    pool,
                );
                // #4428 — gate on the authored `environment_mapping` bit,
                // the same bit `forward_bgsm_env_map_scale` honours for the
                // mask scale; mirrors `merge_external_material`'s BGSM arm
                // and both BGEM arms (#2643, this file's own BGEM arm
                // below). A disabled-but-bound cubemap switched the shader
                // into explicit-environment with `env_map_scale` = 0.
                if f.base.environment_mapping {
                    Self::fill(&mut self.env, Some(f.envmap_texture.as_str()), pool);
                }
                Self::fill(&mut self.wrinkle, Some(f.wrinkles_texture.as_str()), pool);
                // #4434 — the four BGSM roles below used to ride the
                // wire-slot fields (`glow`, `height`, `inner`) and were
                // re-resolved through `slot_to_role` at spawn — which on
                // FO4/FO76 hosts turned displacement into GreyscaleLut and
                // a tint-family glow map into Tint. They now carry their
                // ROLE directly (see the field docs above); the spawn side
                // binds them without the slot table.
                Self::fill(
                    &mut self.bgsm_height,
                    Some(f.displacement_texture.as_str()),
                    pool,
                );
                Self::fill(
                    &mut self.bgsm_inner_layer,
                    Some(f.inner_layer_texture.as_str()),
                    pool,
                );
                // `greyscale_texture` no longer shares a field with
                // `displacement_texture`: the old wire-slot-3 sharing made
                // first-wins stand in for the shader-type exclusivity, and
                // on FO4/FO76 it also let displacement WIN the LUT lane.
                // Named roles carry both; a BGSM authoring both binds each
                // to its own role.
                Self::fill(
                    &mut self.bgsm_greyscale_lut,
                    Some(f.greyscale_texture.as_str()),
                    pool,
                );
                // `lighting_texture` / `flow_texture` have no wire-slot
                // analog at all (BGSM-only fields beyond the classic
                // 8-slot `BSShaderTextureSet`) — dedicated overlay
                // fields, wired through at `mesh_instance.rs`.
                Self::fill(&mut self.lighting, Some(f.lighting_texture.as_str()), pool);
                Self::fill(&mut self.flow, Some(f.flow_texture.as_str()), pool);
            }
        } else if path.ends_with(".bgem") {
            let Some(bgem) = provider.resolve_bgem(&path) else {
                return;
            };
            // #4287 / SF-2026-09-11-D9-02 — `base_texture` is BGEM's
            // diffuse role; dropped here entirely pre-fix, unlike
            // `merge_external_material`'s BGEM arm which forwards it into
            // `material.textures.base_color`. Mirrors that reference
            // implementation exactly (same field, same fill-first-wins
            // policy via `Self::fill`).
            Self::fill(&mut self.diffuse, Some(bgem.base_texture.as_str()), pool);
            Self::fill(&mut self.normal, Some(bgem.normal_texture.as_str()), pool);
            // #4434 — Emissive role directly (was the wire-slot-2 `glow`
            // field; see the BGSM arm).
            Self::fill(&mut self.bgsm_emissive, Some(bgem.glow_texture.as_str()), pool);
            // #2643 (SF-D9-2026-08-07-04) SIBLING — gate the envmap
            // texture AND mask fills on the authored `env_mapping_enabled()`
            // bit, exactly like `merge_external_material`'s BGEM arm
            // already does. Pre-fix this filled `env` unconditionally
            // (binding a stale/unused envmap slot even when the material
            // never enabled env mapping) and dropped `envmap_mask_texture`
            // into no field at all.
            if bgem.env_mapping_enabled() {
                Self::fill(&mut self.env, Some(bgem.envmap_texture.as_str()), pool);
                Self::fill(
                    &mut self.env_mask,
                    Some(bgem.envmap_mask_texture.as_str()),
                    pool,
                );
            }
            // #2594 — BGEM sibling of the BGSM roles above.
            // `specular_texture` / `lighting_texture` are the two BGSM
            // v>2 slots BGEM also exposes (#1076 / FO4-D6-002); BGEM
            // authors no `flow_texture` / `wrinkles_texture` per
            // `crates/bgsm/src/bgem.rs`, so those stay unfilled here —
            // matching `merge_external_material`'s BGEM arm exactly.
            Self::fill(
                &mut self.external_specular,
                Some(bgem.specular_texture.as_str()),
                pool,
            );
            Self::fill(
                &mut self.lighting,
                Some(bgem.lighting_texture.as_str()),
                pool,
            );
            // `grayscale_texture` is BGEM's palette/gradient LUT (fire-
            // gradient, electricity-gradient, magic VFX) — carried as the
            // GreyscaleLut role directly (#4434; it used to share the
            // wire-slot-3 `height` field with BGSM displacement).
            Self::fill(
                &mut self.bgsm_greyscale_lut,
                Some(bgem.grayscale_texture.as_str()),
                pool,
            );
        }
    }
}

/// Does an MSWP entry's `BNAM` source name the material `current`?
///
/// #5755 — the two sides never share a spelling in shipped data. `BNAM`
/// is bare (relative to `Data\Materials\`: every one of Fallout4's
/// 9,065), while a NIF shader names its material `Materials\…` or by
/// the absolute build path (`C:\Projects\Fallout4\Build\PC\Data\
/// materials\…`), interned verbatim. Both sides go through
/// [`normalize_material_path`] before a case-insensitive compare, and
/// `*` in the source matches any run of characters, the CK's
/// documented wildcard (127 vanilla `BNAM`s, e.g.
/// `landscape\ground\craterdebris01*.bgsm`).
///
/// [`normalize_material_path`]: crate::asset_provider::normalize_material_path
pub(crate) fn mswp_source_matches(source: &str, current: &str) -> bool {
    use crate::asset_provider::normalize_material_path;
    let source = normalize_material_path(source);
    let current = normalize_material_path(current);
    wildcard_eq_ignore_ascii_case(source.as_bytes(), current.as_bytes())
}

/// A swap target in the canonical `materials\…` form. MSWP `SNAM` and
/// LMSW `OverrideMaterialPath` are bare (relative to `Data\Materials\`);
/// the BGSM provider canonicalizes on lookup, but Starfield's CDB keys a
/// `.mat` by its directory, `materials\` included (#5757), so the
/// swapped path is stored canonical for every consumer.
pub(crate) fn canonical_swap_target(target: &str) -> String {
    crate::asset_provider::normalize_material_path(target).into_owned()
}

/// Do `a` and `b` name the same material once canonicalized through
/// [`normalize_material_path`](crate::asset_provider::normalize_material_path)?
pub(crate) fn same_material_path(a: &str, b: &str) -> bool {
    use crate::asset_provider::normalize_material_path;
    normalize_material_path(a).eq_ignore_ascii_case(&normalize_material_path(b))
}

/// Case-insensitive match of `text` against `pattern`, where each `*` in
/// `pattern` matches any (possibly empty) byte run. Greedy with
/// single-point backtracking: on a mismatch, the last `*` absorbs one
/// more byte and matching resumes after it.
fn wildcard_eq_ignore_ascii_case(pattern: &[u8], text: &[u8]) -> bool {
    let (mut p, mut t) = (0, 0);
    let mut star: Option<(usize, usize)> = None;
    while t < text.len() {
        if p < pattern.len() && pattern[p] == b'*' {
            star = Some((p, t));
            p += 1;
        } else if p < pattern.len() && pattern[p].eq_ignore_ascii_case(&text[t]) {
            p += 1;
            t += 1;
        } else if let Some((star_p, star_t)) = star {
            p = star_p + 1;
            t = star_t + 1;
            star = Some((star_p, star_t + 1));
        } else {
            return false;
        }
    }
    pattern[p..].iter().all(|&c| c == b'*')
}

/// One material-swap reference a placement authors: an `XMSP` MSWP table
/// (#971) or an `XLMS` layered swap (#5757).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum MaterialSwapRef {
    Table(u32),
    Layered(u32),
}

/// One synthetic placement a SCOL / PKIN expansion produces:
/// `(base_form_id, pos, rot, scale, swaps)`. `swaps` are the material swaps a
/// pack-in template child authors on its own REFR (#6260), the deepest
/// nesting level first; empty for SCOL parts, base-record fan-out and the
/// pack-in's own identity entry (the outer REFR's overlay covers those).
pub(crate) type SynthPlacement = (u32, Vec3, Quat, f32, Vec<MaterialSwapRef>);

/// `placed`'s own material swaps, `XMSP` before `XLMS` (the order
/// [`build_refr_texture_overlay`] has always applied them in).
fn placed_material_swaps(placed: &esm::cell::PlacedRef) -> Vec<MaterialSwapRef> {
    placed
        .material_swap_ref
        .map(MaterialSwapRef::Table)
        .into_iter()
        .chain(
            placed
                .layered_material_swap_refs
                .iter()
                .map(|&form| MaterialSwapRef::Layered(form)),
        )
        .collect()
}

/// Build a texture overlay for a REFR when its parser-side override
/// sub-records (XATO, XTNM, XTXR) carry actionable TXST FormIDs. Returns
/// `None` when the REFR has no overrides — the hot path for interior
/// cells where > 99 % of REFRs use their base mesh's textures verbatim.
pub(crate) fn build_refr_texture_overlay(
    placed: &esm::cell::PlacedRef,
    index: &esm::cell::EsmCellIndex,
    mat_provider: Option<&mut MaterialProvider>,
    pool: &mut StringPool,
) -> Option<RefrTextureOverlay> {
    build_refr_texture_overlay_over(placed, &[], index, mat_provider, pool)
}

/// [`build_refr_texture_overlay`] for one pack-in template child (#6260):
/// `inner` is the child's own swaps (a [`SynthPlacement`]'s), applied
/// beneath the outer REFR's.
pub(crate) fn build_refr_texture_overlay_over(
    placed: &esm::cell::PlacedRef,
    inner: &[MaterialSwapRef],
    index: &esm::cell::EsmCellIndex,
    mat_provider: Option<&mut MaterialProvider>,
    pool: &mut StringPool,
) -> Option<RefrTextureOverlay> {
    if placed.alt_texture_ref.is_none()
        && placed.land_texture_ref.is_none()
        && placed.texture_slot_swaps.is_empty()
        && placed.material_swap_ref.is_none()
        && placed.layered_material_swap_refs.is_empty()
        && inner.is_empty()
    {
        return None;
    }

    let mut ov = RefrTextureOverlay::default();

    // XATO — mesh-scoped TXST override.
    if let Some(txst_ref) = placed.alt_texture_ref
        && let Some(ts) = index.texture_sets.get(&txst_ref) {
            ov.merge_from_texture_set(ts, pool);
        }
    // XTNM — LAND-scoped override; same wire layout as XATO. Fills slots
    // XATO didn't cover. Typical REFRs carry only one of the two.
    if let Some(txst_ref) = placed.land_texture_ref
        && let Some(ts) = index.texture_sets.get(&txst_ref) {
            ov.merge_from_texture_set(ts, pool);
        }

    // XTXR — per-slot swaps applied after the full-TXST overlay so
    // individual slot swaps can override what XATO/XTNM set. Later XTXR
    // for the same slot wins (authoring-order semantics).
    for swap in &placed.texture_slot_swaps {
        if let Some(ts) = index.texture_sets.get(&swap.texture_set) {
            ov.apply_slot_swap(ts, swap.slot_index, pool);
        }
    }

    // XMSP — MSWP material-swap table (#971 / FO4-D4-NEW-08). Resolved
    // against `EsmCellIndex.material_swaps`. The table substitutes
    // BGSM/BGEM source-path → target-path on the base mesh's authored
    // material slots. Entries are kept in authoring order — the spawn
    // path applies them per shape with later-wins semantics matching
    // the MSWP file format. The record's FNAM is the CK's object-window
    // tree folder, not a filter (#5756), so it gates nothing here.
    // Clone is cheap — vanilla MSWPs ship ~2.18 entries on average.
    // XLMS — Starfield's layered material swaps (#5757), flattened into
    // the same `(source, target)` shape and appended, so they ride the
    // same per-shape path (and its #4290 `.mat` re-merge through the
    // CDB). Starfield ships no MSWP record for an XMSP to resolve, so
    // the order between the two lists only matters for a cross-game
    // plugin stack.
    //
    // #6260 — a pack-in template child's own swaps (`inner`) go first and
    // the placed REFR's after them, so under the later-wins application the
    // pack-in instance's swap beats its template child's for a shared
    // source material. That order is a decision, not a sourced fact: no
    // document says which wins.
    for swap in inner.iter().copied().chain(placed_material_swaps(placed)) {
        match swap {
            MaterialSwapRef::Table(form) => {
                if let Some(table) = index.material_swaps.get(&form) {
                    ov.material_swaps.extend(table.swaps.iter().cloned());
                }
            }
            MaterialSwapRef::Layered(form) => {
                ov.material_swaps
                    .extend(index.layered_material_swap_entries(&[form]));
            }
        }
    }
    // Apply the XATO-set material_path swap eagerly when the overlay
    // already carries one (XATO MNAM-only TXST path). Multi-shape
    // per-slot application happens at mesh-spawn time using
    // `material_swaps`.
    if let Some(current) = ov.material_path.and_then(|sym| pool.resolve(sym).map(str::to_owned)) {
        for entry in &ov.material_swaps {
            if !entry.target.is_empty() && mswp_source_matches(&entry.source, &current) {
                ov.material_path = Some(pool.intern(&canonical_swap_target(&entry.target)));
            }
        }
    }

    // BGSM chain fill — MNAM-only TXSTs contribute nothing to the 8
    // direct slots, but their `material_path` resolves through the BGSM
    // template chain to real textures. Matches import-time
    // `merge_external_material` semantics. Runs after the MSWP substitution
    // above so the chain walks the swapped target BGSM, not the source.
    if ov.material_path.is_some()
        && let Some(mp) = mat_provider {
            ov.fill_from_bgsm(mp, pool);
        }

    Some(ov)
}

/// Maximum nesting depth for PKIN-of-PKIN / SCOL-of-SCOL / cross-recursion
/// (#635 / FNV-D3-06, #1180, #1182). Vanilla FO4 has zero nesting; mods
/// occasionally chain a few levels deep but never (sanely) more than a
/// handful. The cap exists as a guard against author-error cycles, not a
/// normal-case constraint. Shared across the PKIN and SCOL expanders so
/// a deep PKIN-of-SCOL-of-PKIN chain inherits the same author-loop
/// guard.
const MAX_PKIN_DEPTH: u32 = 4;

/// Expand a PKIN (Pack-In) REFR into synthetic children.
///
/// A PKIN's `CNAM` names its **template CELL** (#5231): the pack-in's
/// contents are that CELL's references. Fallout 4's CK *bakes* those
/// placements into ordinary REFRs when the pack-in is dropped, so vanilla
/// FO4 data carries zero PKIN-based REFRs. **Starfield does not bake**: 97,981
/// of its 3,291,860 REFRs (3,557 cells) keep the PKIN as their base, and
/// the game instances the template cell's references under the REFR's
/// transform (#5489 — on `citycydoniamainlevel`, 370 pack-ins carry 12,218
/// template children, none of them baked elsewhere). A CELL-typed `CNAM` is
/// therefore instanced here: each of the template cell's references is
/// composed under the outer transform exactly as a SCOL part is
/// (`GlobalTransform::compose_trs`), nested PKIN / SCOL children expanding
/// recursively under [`MAX_PKIN_DEPTH`]. Template children flagged
/// initially-disabled are skipped (a scripted `Enable()` is not modelled for
/// them; the same dropped state as every other synthetic child).
///
/// The outer PKIN's own `(base, outer transform)` stays FIRST in the result
/// whenever a template was instanced, so the REFR keeps its identity (quest
/// reference, VMAD, trigger primitive) on the primary synthetic child, as it
/// did when it fell through to the default path. Its base is the nominal
/// empty-model static `parse_pkin_group` registers, so it spawns no mesh.
///
/// The fan-out of base-record `CNAM`s at the SAME outer transform is the
/// mod-authored base-record shape, kept from #589 (PKIN carries no per-child
/// placement data of its own, unlike SCOL).
///
/// PKIN-of-PKIN nesting is resolved recursively up to [`MAX_PKIN_DEPTH`]
/// levels (#635 / FNV-D3-06) so a child PKIN's contents fan out instead
/// of being silently dropped at the caller's `index.statics.get` lookup.
/// Children that resolve to a non-PKIN form pass through unchanged.
/// Children that resolve to a SCOL recurse too (#1180): the SCOL expander
/// (`expand_scol_placements`, #585) applies its own SCOL-of-SCOL gate
/// (#1182), bounded by the same shared `MAX_PKIN_DEPTH`. LVLI children are
/// the one case that still stays single-level — no LVLI helper exists yet
/// (#386).
///
/// Returns `None` when the outer REFR's base isn't a PKIN, when the
/// PKIN's `contents` list is empty, or when nothing was placeable (an
/// empty template cell; the caller then runs the outer REFR through the
/// default single-entry path, whose miss accounting names it).
///
/// Pre-#589 all 872 vanilla Fallout4.esm PKIN records silently produced
/// no world content because the MODL-only parser discarded the CNAM
/// list. See audit FO4-DIM4-03.
pub(crate) fn expand_pkin_placements(
    base_form_id: u32,
    outer_pos: Vec3,
    outer_rot: Quat,
    outer_scale: f32,
    index: &esm::cell::EsmCellIndex,
) -> Option<Vec<SynthPlacement>> {
    expand_pkin_placements_with_depth(base_form_id, outer_pos, outer_rot, outer_scale, index, 0)
}

fn expand_pkin_placements_with_depth(
    base_form_id: u32,
    outer_pos: Vec3,
    outer_rot: Quat,
    outer_scale: f32,
    index: &esm::cell::EsmCellIndex,
    depth: u32,
) -> Option<Vec<SynthPlacement>> {
    let pkin = index.packins.get(&base_form_id)?;
    if pkin.contents.is_empty() {
        return None;
    }
    let mut out = Vec::with_capacity(pkin.contents.len());
    let mut instanced_template = false;
    for &child_form_id in &pkin.contents {
        // #5489 — the CNAM is the pack-in's template CELL: instance its
        // references under the outer transform.
        if let Some(template) = index.cell_by_form_id(child_form_id) {
            let before = out.len();
            for placed in &template.references {
                if placed.initially_disabled {
                    continue;
                }
                let local_pos =
                    Vec3::from_array(byroredux_core::math::coord::zup_to_yup_pos(placed.position));
                let local_rot = euler_zup_to_quat_yup_refr(
                    placed.rotation[0],
                    placed.rotation[1],
                    placed.rotation[2],
                );
                let (pos, rot, scale) = GlobalTransform::compose_trs(
                    outer_pos,
                    outer_rot,
                    outer_scale,
                    local_pos,
                    local_rot,
                    placed.scale,
                );
                // #6260 — the child's own XMSP / XLMS ride with it.
                push_expanded_child(
                    &mut out,
                    placed.base_form_id,
                    Transform::new(pos, rot, scale),
                    placed_material_swaps(placed),
                    index,
                    depth,
                );
            }
            instanced_template |= out.len() > before;
            continue;
        }
        push_expanded_child(
            &mut out,
            child_form_id,
            Transform::new(outer_pos, outer_rot, outer_scale),
            Vec::new(),
            index,
            depth,
        );
    }
    // Nothing placeable (an empty template cell, or an empty contents
    // list): `None` runs the outer REFR through the default single-entry
    // path instead of spawning nothing without a trace.
    if out.is_empty() {
        return None;
    }
    if instanced_template && depth == 0 {
        // The REFR's own identity rides the primary synthetic child; the
        // template's contents follow it (see the doc above).
        out.insert(0, (base_form_id, outer_pos, outer_rot, outer_scale, Vec::new()));
    }
    Some(out)
}

/// Append one PKIN child placement, expanding it first when it is itself a
/// PKIN or a SCOL (bounded by [`MAX_PKIN_DEPTH`]); anything else — or a
/// nested expansion that placed nothing — is a leaf placement, so it at
/// least reaches the loader's `stat_miss` accounting (bounded against
/// accidental cycles). `swaps` (the child REFR's own material swaps, #6260)
/// follow every placement it expands to, after the nested level's own.
fn push_expanded_child(
    out: &mut Vec<SynthPlacement>,
    child_form_id: u32,
    placement: Transform,
    swaps: Vec<MaterialSwapRef>,
    index: &esm::cell::EsmCellIndex,
    depth: u32,
) {
    let Transform { translation: pos, rotation: rot, scale } = placement;
    let inherit = |nested: Vec<SynthPlacement>, out: &mut Vec<SynthPlacement>| {
        out.extend(nested.into_iter().map(|(base, pos, rot, scale, mut own)| {
            own.extend_from_slice(&swaps);
            (base, pos, rot, scale, own)
        }));
    };
    // Recurse into nested PKINs up to the depth cap (#635).
    if depth + 1 < MAX_PKIN_DEPTH && index.packins.contains_key(&child_form_id)
        && let Some(nested) =
            expand_pkin_placements_with_depth(child_form_id, pos, rot, scale, index, depth + 1)
        {
            inherit(nested, out);
            return;
        }
    // #1180 / FO4-D4-003 — when a PKIN child resolves to a SCOL, fan the
    // SCOL out via its own expander. Otherwise modded PKINs containing SCOL
    // form IDs emit base-form-only placements and silently drop the SCOL's
    // child tree. The SCOL expander applies its own SCOL-of-SCOL recursion
    // gate (#1182), bounded by the shared `MAX_PKIN_DEPTH`. LVLI children
    // are still single-level — unimplemented per #386.
    if depth + 1 < MAX_PKIN_DEPTH && index.scols.contains_key(&child_form_id) {
        let nested = expand_scol_placements_with_depth(
            child_form_id,
            pos,
            rot,
            scale,
            index,
            &|_| false,
            depth + 1,
        );
        if !nested.is_empty() {
            inherit(nested, out);
            return;
        }
    }
    out.push((child_form_id, pos, rot, scale, swaps));
}

/// Produce the list of `(base_form_id, composed_pos, composed_rot,
/// composed_scale)` placements to spawn for one REFR.
///
/// Normal (non-SCOL) REFR: returns a single-entry vec with the outer
/// REFR's own base form ID + world-space transform — the hot path for
/// interior cells (~99 % of REFRs).
///
/// SCOL REFR with no cached `CM*.NIF`: flattens `ScolRecord.parts` into
/// synthetic children. Each `ScolPlacement` (Z-up Euler-radian local
/// transform per `records/scol.rs`) composes with the outer REFR's
/// world-space transform:
///
/// ```text
/// final_pos    = outer_rot * (outer_scale * local_pos) + outer_pos
/// final_rot    = outer_rot * local_rot
/// final_scale  = outer_scale * local_scale
/// ```
///
/// Vanilla FO4 ships 2616 / 2617 SCOLs with a cached `CM*.NIF` in
/// `statics[base].model_path`, so the normal path runs for those.
/// Mod-added SCOLs hit the expansion branch. The gate is `model_path`
/// emptiness only here: a SCOL whose `MODL` is set but whose CM file is
/// absent from the archives (13 vanilla placements) or sits under a
/// different name (114 DLCRobot SCOLs author dev-plugin `MODL` paths; the
/// shipped CM is `scol\<owner>\cm<local id>.nif`) is handled by the loader
/// through [`expand_scol_placements_if`] and [`scol_cm_path`] (#5523): the
/// derived CM is drawn when it exists, else the SCOL is expanded. A SCOL
/// nested under a PKIN keeps the emptiness-only gate. SCOL-of-SCOL
/// nesting is resolved recursively up to [`MAX_PKIN_DEPTH`] levels
/// (#1182 / FO4-D4-005) so a child SCOL's placements fan out instead
/// of being silently dropped at the caller's `index.statics.get`
/// lookup. Vanilla FO4 has no SCOL-of-SCOL — the recursion is forward
/// insurance against future Bethesda DLC / modded content. See #585.
#[cfg(test)]
pub(crate) fn expand_scol_placements(
    base_form_id: u32,
    outer_pos: Vec3,
    outer_rot: Quat,
    outer_scale: f32,
    index: &esm::cell::EsmCellIndex,
) -> Vec<SynthPlacement> {
    expand_scol_placements_if(base_form_id, outer_pos, outer_rot, outer_scale, index, &|_| false)
}

/// [`expand_scol_placements`] that also expands a SCOL whose combined mesh
/// resolves nowhere: `cm_missing(scol)` is true when neither its authored
/// `MODL` nor the derived `scol\<owner>\cm<id>.nif` (see
/// [`scol_cm_path`]) is in the archives (#5523). The expander itself has no
/// archive access, so the caller supplies that answer.
pub(crate) fn expand_scol_placements_if(
    base_form_id: u32,
    outer_pos: Vec3,
    outer_rot: Quat,
    outer_scale: f32,
    index: &esm::cell::EsmCellIndex,
    cm_missing: &dyn Fn(u32) -> bool,
) -> Vec<SynthPlacement> {
    expand_scol_placements_with_depth(
        base_form_id,
        outer_pos,
        outer_rot,
        outer_scale,
        index,
        cm_missing,
        0,
    )
}

/// The derived location of a SCOL's combined mesh:
/// `meshes\scol\<owner plugin>\cm<plugin-local id, 8 hex>.nif`. A
/// SCOL's `MODL` is not always where the CM ships — 114 DLCRobot SCOLs
/// author dev-plugin paths (`SCOL\Gravato_DLC01SCOL.esp\CM0000F3AD.NIF`)
/// while the shipped mesh sits under the owning master (#5523). `None` when
/// the load order has no plugin for the form's slot.
pub(crate) fn scol_derived_cm_path(
    base_form_id: u32,
    load_order: &super::load_order::LoadOrder,
) -> Option<String> {
    let owner = super::load_order::plugin_for_form_id(base_form_id, load_order)?;
    let local = byroredux_scripting::load_order::plugin_local_object_id(base_form_id);
    Some(format!("meshes\\scol\\{owner}\\cm{local:08x}.nif"))
}

/// The combined-mesh path a SCOL REFR should spawn, or `None` when the CM is
/// in no archive (the caller then expands the SCOL's parts instead, #5523):
/// the authored `MODL` when it resolves, else the derived
/// [`scol_derived_cm_path`] when that does. Both the expansion gate and the
/// static-mesh spawn read this, so they cannot disagree about which file a
/// SCOL is drawn from.
pub(crate) fn scol_cm_path(
    base_form_id: u32,
    index: &esm::cell::EsmCellIndex,
    load_order: &super::load_order::LoadOrder,
    mesh_exists: &dyn Fn(&str) -> bool,
) -> Option<String> {
    if let Some(authored) = index
        .statics
        .get(&base_form_id)
        .map(|s| s.model_path.as_str())
        .filter(|path| !path.is_empty())
        && mesh_exists(authored) {
            return Some(authored.to_owned());
        }
    scol_derived_cm_path(base_form_id, load_order).filter(|path| mesh_exists(path))
}

fn expand_scol_placements_with_depth(
    base_form_id: u32,
    outer_pos: Vec3,
    outer_rot: Quat,
    outer_scale: f32,
    index: &esm::cell::EsmCellIndex,
    cm_missing: &dyn Fn(u32) -> bool,
    depth: u32,
) -> Vec<SynthPlacement> {
    // Expand only when the outer REFR's base is a SCOL with no valid
    // cached model. `statics.get(base).model_path` empty — or the base
    // isn't in `statics` at all (mod-added SCOL without EDID/MODL) — or
    // the CM resolves in no archive (#5523) — plus the base form IS in
    // `scols`.
    let must_expand = index.scols.contains_key(&base_form_id)
        && (index
            .statics
            .get(&base_form_id)
            .is_none_or(|s| s.model_path.is_empty())
            || cm_missing(base_form_id));
    if !must_expand {
        return vec![(base_form_id, outer_pos, outer_rot, outer_scale, Vec::new())];
    }

    let Some(scol) = index.scols.get(&base_form_id) else {
        // Defensive: if contains_key passed but get returned None
        // (shouldn't happen outside concurrent mutation), fall back to
        // the non-expanded single-entry path so the REFR at least gets
        // logged as a stats miss rather than silently dropped.
        return vec![(base_form_id, outer_pos, outer_rot, outer_scale, Vec::new())];
    };

    let mut out = Vec::new();
    for part in &scol.parts {
        for p in &part.placements {
            // Z-up Bethesda → Y-up renderer, matching the outer REFR
            // conversion policy in `load_references`. #1617 — through the
            // coord SoT (bit-identical to the prior inline `(x, z, -y)`).
            let local_pos = Vec3::from_array(byroredux_core::math::coord::zup_to_yup_pos(p.pos));
            let local_rot = euler_zup_to_quat_yup_refr(p.rot[0], p.rot[1], p.rot[2]);
            let (final_pos, final_rot, final_scale) = GlobalTransform::compose_trs(
                outer_pos,
                outer_rot,
                outer_scale,
                local_pos,
                local_rot,
                p.scale,
            );
            // #1182 / FO4-D4-005 — recurse into nested SCOLs up to
            // the shared depth cap. Past the cap, fall through to the
            // leaf path so the synthetic placement at least gets
            // logged via stat-miss accounting (matches PKIN behaviour
            // — bounded against accidental cycles).
            if depth + 1 < MAX_PKIN_DEPTH && index.scols.contains_key(&part.base_form_id) {
                let nested = expand_scol_placements_with_depth(
                    part.base_form_id,
                    final_pos,
                    final_rot,
                    final_scale,
                    index,
                    cm_missing,
                    depth + 1,
                );
                if !nested.is_empty() {
                    out.extend(nested);
                    continue;
                }
            }
            // #2611 / FO4-D8-001 — the symmetric direction of #1180. That
            // fix taught the PKIN expander to fan out a child that resolves
            // to a SCOL; this teaches the SCOL expander to fan out a part
            // that resolves to a PKIN. Without it a SCOL nesting a PKIN
            // emitted the PKIN's base form as a leaf placement and silently
            // dropped its whole `contents` list. No vanilla FO4 SCOL nests
            // a PKIN — this is mod/DLC content only — but the asymmetry was
            // an accident of which direction #1180 happened to fix, not a
            // deliberate limit. Same depth cap, same "empty result falls
            // through to the leaf path" contract as the SCOL arm above.
            if depth + 1 < MAX_PKIN_DEPTH && index.packins.contains_key(&part.base_form_id)
                && let Some(nested) = expand_pkin_placements_with_depth(
                    part.base_form_id,
                    final_pos,
                    final_rot,
                    final_scale,
                    index,
                    depth + 1,
                )
                    && !nested.is_empty() {
                        out.extend(nested);
                        continue;
                    }
            out.push((part.base_form_id, final_pos, final_rot, final_scale, Vec::new()));
        }
    }
    out
}
