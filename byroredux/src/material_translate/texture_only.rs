//! Texture-only material translation — for populations with no source material record
//! (terrain, LOD, object LOD). Runs the keyword classifier directly on the texture path.

use byroredux_core::ecs::components::material::Material;
use byroredux_renderer::vulkan::material::material_flag::MODEL_SPACE_NORMALS;

/// Canonical `Material` for a drawn surface that has **no source material
/// record** — only a bound diffuse texture path.
///
/// **Corrected (#4043):** originally documented as three exterior draw
/// populations; measured at five caller files / six call sites —
/// `cell_loader/terrain.rs`, `cell_loader/object_lod.rs`,
/// `cell_loader/terrain_lod.rs`, `cell_loader/terrain_lod_btr.rs` (#3336),
/// and `cell_loader/water.rs` twice (#3733). #4245 moved
/// `cell_loader/object_lod.rs` to [`crate::material_translate::translate_material`]: its `.bto`
/// sub-meshes carry a real `ImportedMaterial`, so they never belonged in
/// this population. See
/// [`every_exterior_spawner_inserts_a_boundary_material`] for the guard
/// that owns the current set — it is the source of truth for the count,
/// not this doc. None of them comes from a NIF shader property or a
/// BGSM/BGEM, so [`crate::material_translate::translate_material`] — which takes an
/// `ImportedMaterial` — has nothing to translate. What they *do* have is
/// the real texture they sample, which is exactly the input
/// [`Material::resolve_pbr`]'s keyword classifier consumes.
///
/// #2444 (MAT-D3-02) — before this, all three spawned without any `Material`
/// component at all, so their draws fell into `render/static_meshes.rs`'s
/// no-`Material` arm and picked up an 11-tuple of hardcoded literals
/// (`roughness 0.5`, `metalness 0.0`, …). That was a second materialization
/// site living in the render path, outside the documented single source of
/// truth, and it made the NIFAL invariant "every drawn surface's canonical
/// material is produced at one boundary" false for the entire outdoors. It
/// also shaded landscape with a markedly tighter GGX lobe (0.5) than the
/// stone/dirt statics standing on it (the classifier's 0.85), a visible
/// mismatch at every ground-meets-architecture seam, and gave object-LOD
/// imposters a shading pop on top of their geometric one.
///
/// This is deliberately *not* an ad hoc materialization site with scalar
/// literals of its own choosing: it owns exactly **one** deviation from
/// `Material::default()` — `env_map_scale = 0.0`, documented at its
/// assignment below, the deviation this whole fix is about getting right.
/// Every other canonical value it produces comes from `Material::default()`
/// or from `resolve_pbr`'s classifier, the same one `translate_material`
/// calls, so terrain now classifies by the same rules as the architecture
/// standing on it.
///
/// **Phase-2 resolver coverage (#4264):** `resolve_normal_alpha_spec_roughness`
/// — the spawn-time write-back of the normal-alpha-as-spec roughness
/// scalar — is invoked only on the two spawn paths that carry a source
/// `ImportedMaterial` (the loose-NIF and cell-reference paths, through
/// `scene/mesh_entity.rs`). The three
/// exterior terrain spawners that use this boundary
/// (`cell_loader/terrain.rs`, `cell_loader/terrain_lod.rs`,
/// `cell_loader/terrain_lod_btr.rs`) deliberately do NOT call it: the
/// heuristic is a fallback for content with no smoothness signal of its
/// own, and its overwrite arm cannot fire on this boundary's output —
/// `Material::default()` seeds `specular_strength = 1.0` (the arm requires
/// `> 1.2`), `env_map_scale` is hardcoded 0.0, and when the bound terrain
/// normal is alpha-bearing (`terrain.rs` reads the flag off the DDS) the
/// resolver is a documented no-op because the shader consumes that alpha
/// per-pixel as the specular mask. If a future change widens the
/// resolver's gates, these three spawners are where the new reach must be
/// re-audited before it can touch terrain.
///
/// #4304 — for completeness: the one *drawn* surface family that
/// legitimately bypasses this whole boundary is EXAL ground-cover **blades**
/// (no `Material` at all; shaded from `GroundCoverPalette`). That exemption is
/// recorded in `nifal.md` §3. The Phase C authored-model tier is not part of
/// it: its instanced models resolve a NIFAL `Material` exactly as a placed
/// reference does (`exal-groundcover.md`, Phase C).
pub(crate) fn translate_texture_only_material(texture_path: Option<String>) -> Material {
    translate_texture_only_material_with_clamp(texture_path, 3)
}

/// #4912 — the clamp-carrying wrapper for texture-only populations whose
/// sampled art authors an address mode: the terrain-LOD families' baked
/// quads author `0 = CLAMP_S_CLAMP_T`, and the `Material` must agree with
/// the handle's sampler or the seam fix only moves.
pub(crate) fn translate_texture_only_material_with_clamp(
    texture_path: Option<String>,
    texture_clamp_mode: u8,
) -> Material {
    translate_texture_only_material_with_authored_msn(texture_path, false, texture_clamp_mode)
}

/// #4632 — the texture-only variant for populations whose *source data*
/// still authors a model-space-normals bit: `.btr` distant-terrain NIFs
/// carry `Model_Space_Normals` on every normal-mapped shape (census,
/// zero exceptions: SE 9,584/9,584, LE 4,416/4,416, FO4 8,271/8,271), and
/// their per-quad `_n`/`_msn` maps are model-space. The classification
/// happens HERE, at the parser→`Material` boundary — never re-derived at
/// render time — and the Phase-2
/// `resolve_msn_z_source` decides the z channel from the bound DDS at the
/// spawn path. `false` (the [`translate_texture_only_material`] wrapper)
/// stays honest for populations with no source material record at all
/// (near terrain, water plates).
pub(crate) fn translate_texture_only_material_with_authored_msn(
    texture_path: Option<String>,
    model_space_normals: bool,
    texture_clamp_mode: u8,
) -> Material {
    // #5281 — this is the single three-argument body of the texture-only
    // boundary; `_with_clamp` and the bare wrapper below are the two- and
    // one-argument spellings of it. It had a pure-forward twin
    // (`…_and_clamp`, 235a90ba2) whose only difference was the name the
    // spawner guard's needle list had to track.
    let msn_flag = if model_space_normals {
        MODEL_SPACE_NORMALS
    } else {
        0
    };
    let mut material = translate_texture_only_material_inner(texture_path);
    // #4912 — the clamp rides with the MSN bit: both are authored sampler
    // facts about the texture-only population, carried at the boundary so
    // the Material cannot disagree with the resolved handle.
    material.texture_clamp_mode = texture_clamp_mode;
    material.effect_shader_flags |= msn_flag;
    material
}

fn translate_texture_only_material_inner(texture_path: Option<String>) -> Material {
    let mut material = Material {
        texture_path,
        // NaN sentinel = "no authored override" — exactly what
        // `translate_material` seeds for inline-shader content, and what
        // makes `resolve_pbr` run its keyword classifier rather than just
        // clamping the `Material::default()` values through unchanged.
        metalness: f32::NAN,
        roughness: f32::NAN,
        // `Material::default()`'s `env_map_scale` is 1.0 — the raw
        // on-disk `BSShaderPPLighting` field value before #2315 gated its
        // forwarding on an authored environment-mapping flag (see
        // `classify_pbr_keyword`'s env-map arm, #2555, for the current
        // reachability). That default doesn't apply here regardless:
        // these populations have no shader property at all, so nothing
        // authored environment mapping for them and 0.0 is the honest
        // input.
        //
        // Load-bearing twice over. It steers the classifier: a non-zero
        // scale takes `classify_pbr_keyword`'s env_map_scale arm (roughness
        // 0.8) instead of the matte default (0.85) that ordinary
        // architecture lands on, which is the number this whole fix is about
        // matching. And `render/static_meshes.rs` forwards `env_map_scale`
        // to `GpuMaterial` as the cubemap reflection strength — reading
        // `0.0` for these draws before they had a `Material` at all — so
        // inheriting the 1.0 default would have switched distant terrain and
        // LOD imposters into full-strength environment reflections as a side
        // effect of a PBR-scalar fix.
        env_map_scale: 0.0,
        ..Material::default()
    };
    material.resolve_pbr();
    material
}