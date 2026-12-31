// Shared constants that appear in both Rust renderer code and GLSL shaders.
//
// `build.rs` generates `shaders/include/shader_constants.glsl` from this
// same data (both files `include!` `shader_constants_gen.rs` + `shader_constants_data.rs`). Every
// affected shader then `#include "include/shader_constants.glsl"` at the
// top, compiled with `glslangValidator -V -I crates/renderer/shaders …`.
//
// Adding a constant: edit `shader_constants_data.rs`, run
// `cargo build -p byroredux-renderer` (re-gen header), recompile shaders.

// Pull in the header generator (its row macros first: `macro_rules!` is
// textually scoped), then all pub consts from the single source of truth.
include!("shader_constants_gen.rs");
include!("shader_constants_data.rs");

/// Total cluster count (derived — not emitted to GLSL header separately).
pub const TOTAL_CLUSTERS: u32 = CLUSTER_TILES_X * CLUSTER_TILES_Y * CLUSTER_SLICES_Z;

/// Per-vertex size in bytes (derived from VERTEX_STRIDE_FLOATS).
pub const VERTEX_STRIDE_BYTES: u64 = VERTEX_STRIDE_FLOATS as u64 * 4;

/// Skinned-vertex output size in bytes (derived from
/// `SKIN_OUTPUT_STRIDE_FLOATS`). This is both the `SkinSlot::output_buffer`
/// allocation stride and the `vertexStride` handed to the skinned-BLAS
/// build/refit — they are the same number by construction, which is the
/// point of deriving it here rather than spelling `12` at three sites
/// (#2170).
pub const SKIN_OUTPUT_STRIDE_BYTES: u64 = SKIN_OUTPUT_STRIDE_FLOATS as u64 * 4;

/// Conservative camera-space radius for exterior LOD shadow casters. A
/// receiver can retain a shadow through `SHADOW_FADE_END`, and its directional
/// ray can travel another `DIRECTIONAL_SHADOW_TRACE_DISTANCE` toward a caster.
pub const LOD_SHADOW_CASTER_DISTANCE: f32 = SHADOW_FADE_END + DIRECTIONAL_SHADOW_TRACE_DISTANCE;

/// Whether a debug visualization is a correctness oracle that must bypass
/// fog, caustics, bloom, temporal upscaling, grading, exposure, and tone
/// mapping. This includes categorical/scalar views and the direct/indirect
/// term-isolation views: automatic exposure can otherwise turn a zero-light
/// Cornell rung grey and destroy the meaning of a black pixel.
///
/// #2978 — evaluated from [`DBG_VIZ_RAW_OUTPUT_ANY`] / [`DBG_VIZ_RAW_OUTPUT_ALL`]
/// rather than re-spelling their contents, so this and the GLSL
/// `DBG_VIZ_REQUIRES_RAW_OUTPUT(flags)` macro `build.rs` emits from the same
/// two catalogs cannot disagree about what an oracle is.
pub const fn debug_viz_requires_raw_output(flags: u32) -> bool {
    if flags & dbg_viz_raw_output_any_mask() != 0 {
        return true;
    }
    let mut i = 0;
    while i < DBG_VIZ_RAW_OUTPUT_ALL.len() {
        let mask = DBG_VIZ_RAW_OUTPUT_ALL[i].1;
        if flags & mask == mask {
            return true;
        }
        i += 1;
    }
    false
}

/// Raw-output decision for the full structured/legacy debug contract.
pub const fn render_debug_requires_raw_output(flags: u32, mode: u32) -> bool {
    if mode == RENDER_DEBUG_LEGACY_FLAGS {
        debug_viz_requires_raw_output(flags)
    } else {
        mode != RENDER_DEBUG_FINAL
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // #1860 — `DBG_BITS` moved to `shader_constants_data.rs` (shared with
    // `build.rs`'s header emit, see that file's doc comment) so it's a
    // single source of truth for the emit, the value-pin below, the
    // no-redeclare guard (`triangle_frag_dbg_bits_not_redeclared`), and
    // the count-parity test right below. `use super::*` (top of this
    // module) brings it into scope from the `include!`d data file.

    /// #1860 — pins that `DBG_BITS` cannot silently drift behind a new
    /// `pub const DBG_*` again: every constant declared in
    /// `shader_constants_data.rs` must have a matching catalog entry.
    /// Counts `pub const DBG_` occurrences in the data file's source text
    /// rather than re-declaring the list, so this test fails the moment a
    /// new DBG_* constant is added without a catalog entry — the exact
    /// gap #1482 fixed once and #1860 found had regrown to 5 constants.
    #[test]
    fn dbg_bits_catalog_covers_every_dbg_constant() {
        let data_src = include_str!("shader_constants_data.rs");
        // Count only the `u32` bit constants. The `DBG_*` catalogs
        // (`DBG_BITS`, and #2978's `DBG_VIZ_RAW_OUTPUT_ANY`/`_ALL`) are
        // typed `&[(&str, u32)]` — they list bits, they are not bits — so
        // the type suffix, rather than a growing name deny-list, is what
        // separates them.
        let declared = data_src
            .lines()
            .filter(|l| l.trim_start().starts_with("pub const DBG_"))
            .filter(|l| l.contains(": u32 ="))
            .count();
        assert_eq!(
            DBG_BITS.len(),
            declared,
            "DBG_BITS has {} entries but shader_constants_data.rs declares {} \
             `pub const DBG_*` constants — a new DBG_* constant was added \
             without a matching DBG_BITS catalog entry",
            DBG_BITS.len(),
            declared,
        );
    }

    /// #4347 — the generated `LUMA_REC709` shader constant and the CPU's
    /// `linear_srgb_luminance` weights are the same three numbers, so CPU and
    /// GPU cannot disagree on what "brightness" means.
    #[test]
    fn luma_rec709_matches_core_radiometry() {
        assert_eq!(LUMA_REC709, byroredux_core::radiometry::LINEAR_SRGB_LUMA);
    }

    /// #3563 / REN-2026-08-30-D3-01 — the census guard above compares
    /// `DBG_BITS.len()` against a TEXT count of `pub const DBG_*` lines; it
    /// asserts nothing about the values. That is the one guard the `DBG_*`
    /// field cannot afford to be missing, because its `u32` is fully
    /// allocated: bits 0-31 are all taken, so a 33rd debug view can only be
    /// spelled as a duplicate of an existing bit — and a duplicate keeps the
    /// entry count in step, so it passes the census guard,
    /// `generated_header_contains_all_defines`, and
    /// `triangle_frag_dbg_bits_not_redeclared`, then ships as two debug views
    /// silently firing each other.
    ///
    /// Modelled on `instance_flag_bits_unique_and_outside_packed_windows`
    /// (`vulkan/scene_buffer/constants.rs`), which has defended the sibling
    /// `INSTANCE_FLAG_*` field — the one that still has free bits — since
    /// #869. The three compound views are unions of bits listed above them
    /// rather than bits of their own, so they are skipped by name and then
    /// checked separately.
    #[test]
    fn dbg_bits_are_single_bit_and_pairwise_disjoint() {
        const COMPOUNDS: &[&str] = &[
            "DBG_VIZ_MATERIAL_LOBES",
            "DBG_VIZ_RT_LOD",
            "DBG_VIZ_SHADOW_VISIBILITY",
        ];

        let singles: Vec<(&str, u32)> = DBG_BITS
            .iter()
            .copied()
            .filter(|(name, _)| !COMPOUNDS.contains(name))
            .collect();

        let mut union = 0u32;
        for (i, (a_name, a)) in singles.iter().enumerate() {
            assert_eq!(
                a.count_ones(),
                1,
                "{a_name} ({a:#010x}) is not a single bit — every non-compound \
                 DBG_* constant selects one debug view and must own exactly one bit"
            );
            for (b_name, b) in singles.iter().skip(i + 1) {
                assert_eq!(
                    a & b,
                    0,
                    "{a_name} ({a:#010x}) and {b_name} ({b:#010x}) share a bit. The \
                     DBG_* u32 is fully allocated (bits 0-31), so a new view cannot be \
                     given a fresh value, and both recyclable slots are spent (bit 9 \
                     became DBG_VIZ_AO, bit 5 DBG_DISABLE_SVGF). Add a named view to \
                     RenderDebugMode instead; the GpuCamera.render_debug.w lane \
                     carries weather-surface state and is not available for another \
                     debug payload. See #3563."
                );
            }
            union |= a;
        }

        // Compounds must be unions of bits that are already allocated above —
        // never a way to smuggle in an unlisted bit.
        for (name, mask) in DBG_BITS.iter().filter(|(n, _)| COMPOUNDS.contains(n)) {
            assert!(
                mask.count_ones() > 1,
                "{name} ({mask:#010x}) is listed as a compound view but holds a single \
                 bit — either it is a real bit (drop it from COMPOUNDS) or it lost a term"
            );
            assert_eq!(
                mask & !union,
                0,
                "{name} ({mask:#010x}) sets bit(s) outside the allocated single-bit set \
                 ({union:#010x}) — a compound view must be a union of DBG_* bits that \
                 are themselves catalogued"
            );
        }

        // Make the exhaustion visible rather than tribal knowledge: every bit
        // of the word is a real view or ablation now. Bit 9 was recycled into
        // DBG_VIZ_AO and bit 5 into DBG_DISABLE_SVGF (M-LIGHT RLT-REF-018), so
        // no `DBG_RESERVED_*` placeholder remains to recycle.
        assert_eq!(
            (!union).count_ones(),
            0,
            "a DBG_* bit is unallocated — catalogue it, or add it as a named view"
        );
        assert!(
            !singles.iter().any(|(n, _)| n.starts_with("DBG_RESERVED")),
            "a reserved placeholder came back while every bit is allocated"
        );
    }

    /// Top-level constants are the shader-side equivalent of public API:
    /// they are visible to every function in a stage and are easy to mistake
    /// for a cross-shader contract. Keep the exceptions explicit and scoped
    /// by file; a new top-level literal must either move into
    /// `shader_constants_data.rs` or make its local-only status a deliberate
    /// review decision.
    const SHADER_LOCAL_CONSTANT_EXEMPTIONS: &[(&str, &str)] = &[
        ("ssao.comp", "PI"),
        ("ssao.comp", "NUM_SAMPLES"),
        ("svgf_atrous.comp", "SIGMA_N"),
        ("svgf_atrous.comp", "SIGMA_L"),
        ("svgf_atrous.comp", "SIGMA_A"),
        ("svgf_atrous.comp", "EPS"),
        ("svgf_atrous.comp", "DEPTH_EPS"),
        ("include/combustion_sources.glsl", "PI"),
        ("include/combustion_medium.glsl", "AMBIENT_TEMPERATURE_K"),
        (
            "include/combustion_sources.glsl",
            "COMBUSTION_WALL_FRICTION_PER_SECOND",
        ),
        ("include/combustion_medium.glsl", "COMBUSTION_FUEL_VAPOUR_SIGMA_T"),
        (
            "include/combustion_medium.glsl",
            "COMBUSTION_FUEL_VAPOUR_SINGLE_SCATTER_ALBEDO",
        ),
        (
            "include/combustion_sources.glsl",
            "COMBUSTION_LIGHT_TRANSMITTANCE_STEPS",
        ),
        (
            "include/combustion_sources.glsl",
            "COMBUSTION_LIGHT_TRANSMITTANCE_REACH_METERS",
        ),
        // ── #3880 ────────────────────────────────────────────────────
        // Everything below became visible when the gate was widened to walk
        // `shaders/` recursively, read `.glsl`, recognise `#define`, and stop
        // requiring brace depth 0. None of these is a CPU/GPU contract value:
        // each is consumed only by the stage that declares it, with no Rust
        // counterpart that could drift out of step. They are listed rather
        // than filtered so that promoting one later is a deliberate edit
        // here, not an invisible bypass — which is the whole point of the
        // gate. `GI_VISIBLE_LIGHT_CAP` was the one genuine duplicate the
        // widening exposed and has been promoted to shader_constants_data.rs
        // instead of exempted.

        // Pure math / format constants — no tuning meaning.
        ("include/math_common.glsl", "PI"),
        ("include/ray_origin.glsl", "ORIGIN"),
        ("include/ray_origin.glsl", "FLOAT_SCALE"),
        ("include/ray_origin.glsl", "INT_SCALE"),
        ("include/caustic_kernel.glsl", "CAUSTIC_GAUSS5"),
        ("include/blue_noise.glsl", "BLUE_NOISE_RANKS"),
        // The rank table's tile side (#4379) — its format, not a tuning value.
        ("include/blue_noise.glsl", "BLUE_NOISE_TILE"),
        ("taa.comp", "OFFSETS"),
        ("taa.comp", "N"),
        // Stage-local velocity ramp for TAA's current-frame weight.
        ("taa.comp", "TAA_MOTION_ALPHA_MAX"),
        ("taa.comp", "TAA_MOTION_FULL_PX"),
        // Stage-local sampling / quality tuning, consumed nowhere else.
        ("include/pbr.glsl", "SPECULAR_AA_VARIANCE"),
        ("include/pbr.glsl", "SPECULAR_AA_THRESHOLD"),
        ("include/lighting.glsl", "REFLECTION_LIGHT_CANDIDATES"),
        ("include/shadow_transport.glsl", "MAX_GLASS_INTERFACES"),
        ("triangle.frag", "RT_LOD_SCALE"),
        ("triangle.frag", "RT_LOD_REFLECT"),
        ("triangle.frag", "RT_LOD_GI"),
        ("triangle.frag", "REFRACT_MAX_REACH"),
        ("triangle.frag", "AMBIENT_FILL"),
        ("triangle.frag", "AMBIENT_AO_FLOOR"),
        // The shared GI walk's event-chain shape (#5848).
        ("include/path_walk.glsl", "MAX_DIFFUSE_BOUNCES"),
        // A stage switch for include/pbr.glsl, not a value.
        ("radiance_cache_update.comp", "BYRO_NO_DERIVATIVES"),
        // ReSTIR reservoir tuning — one stage, no CPU mirror.
        ("triangle.frag", "RESERVOIR_W_CLAMP"),
        ("triangle.frag", "NUM_RESERVOIRS"),
        ("triangle.frag", "RESTIR_LUMA_X"),
        ("triangle.frag", "RESTIR_LUMA_Y"),
        ("triangle.frag", "RESTIR_LUMA_Z"),
        ("triangle.frag", "RESTIR_M_CAP"),
        ("triangle.frag", "SPATIAL_SAMPLES"),
        ("triangle.frag", "SPATIAL_RADIUS"),
        ("triangle.frag", "SPATIAL_M_CAP"),
        // Water + caustics.
        ("caustic_splat.comp", "TINT_CHANNEL_FLOOR"),
        ("caustic_splat.comp", "CAUSTIC_TEMPORAL_JITTER_PX"),
        // #4588 — the glass-occlusion gate's relative tolerance is local to
        // the gate it parameterizes (the CPU mirror in
        // `shader_contract_tests.rs` reads it out of the shader), not a
        // cross-shader budget.
        ("caustic_splat.comp", "OCCLUSION_EPS"),
        ("composite.frag", "CAUSTIC_FIREFLY_MAX"),
        ("water.frag", "NORMAL_PLANE_EPS"),
        // ── #4052, the EXAL ground-cover §11.1 sampling bench ────────
        // `BENCH_PATH` is a specialization constant, not a value: it exists
        // so one shader compiles into two pipelines (path A / path B), and
        // its Rust counterpart is the `VkSpecializationMapEntry` in
        // `groundcover_bench.rs`, not a shared numeric literal. Promoting it
        // to the generated header would fix it at compile time and collapse
        // the two pipelines the bench exists to compare.
        ("include/groundcover_bench.glsl", "BENCH_PATH"),
        // The R2 low-discrepancy lattice's two basis constants (Roberts
        // 2018), derived from the plastic number. Mathematical constants of
        // the sequence, in the one include both the production scatter and
        // the §11.1 bench draw candidates from (#4348) — no CPU mirror to
        // drift against.
        ("include/groundcover_candidate.glsl", "A1"),
        ("include/groundcover_candidate.glsl", "A2"),
        // ── #4054 / #4055, EXAL ground cover ─────────────────────────
        // The terrain vertex spacing, bound once as a local so the
        // Laplacian stencil reads as a stencil. `LAND_VERTEX_SPACING`
        // itself is shared and comes from the header. #4057 moved the
        // stencil into the shared density include so §12.5's terrain
        // receiver runs the identical curvature; the exemption moved with
        // it, and the scatter now reaches it through a wrapper.
        ("include/groundcover_density.glsl", "H"),
        // Counter-buffer section offsets. These DO have a Rust
        // counterpart that must match (`COUNTER_HIST_BASE` /
        // `COUNTER_OVERFLOW` in `vulkan/groundcover.rs`) and are
        // therefore exempted only because they are *derived* from
        // constants the header already carries — promoting the
        // derivation would put the same arithmetic in two places rather
        // than one. The match is pinned directly by
        // `groundcover::tests::scatter_counter_layout_matches_the_host`.
        ("groundcover_scatter.comp", "HIST_BASE"),
        ("groundcover_scatter.comp", "OVERFLOW_SLOT"),
        ("groundcover_scatter.comp", "EXTREMA_BASE"),
        ("groundcover_scatter.comp", "SLOT_MIN_DGROUND"),
        ("groundcover_scatter.comp", "SLOT_MAX_DGROUND"),
        ("groundcover_scatter.comp", "SLOT_MIN_VIEWDIST"),
        ("groundcover_scatter.comp", "SLOT_MAX_VIEWDIST"),
        ("groundcover_scatter.comp", "SLOT_FACTOR_BASE"),
        ("groundcover_scatter.comp", "SLOT_COVERED"),
        // A specialization constant, not a value: it exists so one vertex
        // shader compiles into the blade pipeline and the Phase 1 debug
        // point view. Its Rust counterpart is the
        // `VkSpecializationMapEntry`, not a shared literal.
        ("groundcover_blade.vert", "GC_DEBUG_POINTS"),
        // The two-triangles-from-four-corners index table, consumed by the
        // line below it. Topology, not tuning.
        ("groundcover_blade.vert", "QUAD"),
        // ── #4776 ────────────────────────────────────────────────────
        // The R3 low-discrepancy rotation in 0.32 fixed point, consumed only
        // by `froxelJitter` in the stage that declares it. The volumetrics
        // test `froxel_jitter_rotation_keeps_full_resolution_over_a_session`
        // parses it back out of the shader and checks it against R3.
        ("volumetrics_inject.comp", "R3_ROTATION_FIXED_0_32"),
        // #6533 — the local-grid close-range march and its irradiance field.
        // Tuning of one stage each, not CPU/GPU contract values.
        ("volumetrics_inject.comp", "LOCAL_IRRADIANCE_HISTORY_WEIGHT"),
        ("volumetrics_inject.comp", "LOCAL_DIRECTION_HISTORY_WEIGHT"),
        ("composite.frag", "LOCAL_FIRE_MAX_STEPS_PER_BOX"),
        ("composite.frag", "LOCAL_FIRE_ISOTROPIC_PHASE"),
        ("composite.frag", "LOCAL_FIRE_OPAQUE_TRANSMITTANCE"),
        ("composite.frag", "LOCAL_FIRE_MAX_BRICK_JUMPS"),
        ("composite.frag", "LOCAL_FIRE_MAX_STEP_CELLS"),
        ("composite.frag", "LOCAL_FIRE_BUSY_THRESHOLD"),
        // Close-range flame brightness scale, fine-grid vs coarse-field tuning.
        ("composite.frag", "LOCAL_FIRE_EMISSION_SCALE"),
        // Specialization constants set per pipeline by `CompositePipeline`.
        ("composite.frag", "LOCAL_FIRE_SUNLIT"),
        ("composite.frag", "LOCAL_FIRE_ENABLED"),
        // Derived from the shared LOCAL_GRID_DIM / LOCAL_GRID_BRICK, not a new value.
        ("include/local_grid_params.glsl", "LOCAL_GRID_BRICKS_PER_AXIS"),
        // The UBO binding slot differs per pass (inject set 0 binding 26,
        // composite binding 12), so each includer defines it for its own set.
        ("composite.frag", "LOCAL_GRID_PARAMS_BINDING"),
        ("include/volumetrics_bindings.glsl", "LOCAL_GRID_PARAMS_BINDING"),
    ];

    fn shader_constant_data_names() -> std::collections::HashSet<&'static str> {
        include_str!("shader_constants_data.rs")
            .lines()
            .filter_map(|line| {
                let declaration = line.trim_start().strip_prefix("pub const ")?;
                let (name, _) = declaration.split_once(':')?;
                is_screaming_shader_name(name.trim()).then_some(name.trim())
            })
            .collect()
    }

    fn is_screaming_shader_name(name: &str) -> bool {
        !name.is_empty()
            && name
                .chars()
                .all(|ch| ch == '_' || ch.is_ascii_uppercase() || ch.is_ascii_digit())
            && name.chars().any(|ch| ch.is_ascii_uppercase())
    }

    /// Return top-level `const float|uint|int NAME =` declarations without
    /// treating comments or function-local constants as declarations of the
    /// shader's public surface. This is a deliberately small GLSL lexer: the
    /// source files do not need a full parser for this provenance check.
    fn top_level_shader_constants(src: &str) -> Vec<(usize, String)> {
        let bytes = src.as_bytes();
        let mut tokens = Vec::new();
        let mut block_comment = false;
        let mut brace_depth = 0usize;
        let mut index = 0usize;

        while index < bytes.len() {
            if block_comment {
                if bytes[index] == b'*' && bytes.get(index + 1) == Some(&b'/') {
                    block_comment = false;
                    index += 2;
                } else {
                    index += 1;
                }
                continue;
            }
            if bytes[index] == b'/' && bytes.get(index + 1) == Some(&b'/') {
                index += 2;
                while index < bytes.len() && bytes[index] != b'\n' {
                    index += 1;
                }
                continue;
            }
            if bytes[index] == b'/' && bytes.get(index + 1) == Some(&b'*') {
                block_comment = true;
                index += 2;
                continue;
            }

            if bytes[index].is_ascii_alphabetic() || bytes[index] == b'_' {
                let start = index;
                index += 1;
                while index < bytes.len()
                    && (bytes[index].is_ascii_alphanumeric() || bytes[index] == b'_')
                {
                    index += 1;
                }
                tokens.push((src[start..index].to_owned(), start, brace_depth));
                continue;
            }

            match bytes[index] {
                b'{' => {
                    tokens.push(("{".to_owned(), index, brace_depth));
                    brace_depth += 1;
                }
                b'}' => {
                    brace_depth = brace_depth.saturating_sub(1);
                    tokens.push(("}".to_owned(), index, brace_depth));
                }
                b'=' => tokens.push(("=".to_owned(), index, brace_depth)),
                _ => {}
            }
            index += 1;
        }

        let mut declarations = Vec::new();
        for window in tokens.windows(4) {
            // Brace depth is still tracked by the tokenizer, but no longer
            // filters: see the #3880 note below.
            let [(qualifier, position, _), (ty, _, _), (name, _, _), (equals, _, _)] = window
            else {
                continue;
            };
            // #3880 — the #3815 version additionally required
            // `*_depth == 0` on all four tokens, which made every
            // function-local `const` invisible by construction. That is
            // where this codebase actually puts its ray/loop budgets
            // (`triangle.frag`'s MAX_SHADOW_RAYS, MAX_PATH_SEGMENTS,
            // RESTIR_M_CAP, SPATIAL_SAMPLES, ...), so the gate reached only
            // a minority of declarations and every constant that bypassed
            // `shader_constants_data.rs` sat in the blind spot. Depth is
            // still recorded, so a caller can treat function-local
            // declarations as a softer class if it wants; the exemption
            // list is what makes each one a recorded decision.
            if qualifier == "const"
                && matches!(
                    ty.as_str(),
                    "float"
                        | "uint"
                        | "int"
                        | "bool"
                        | "vec2"
                        | "vec3"
                        | "vec4"
                        | "ivec2"
                        | "ivec3"
                        | "ivec4"
                        | "uvec2"
                        | "uvec3"
                        | "uvec4"
                )
                && is_screaming_shader_name(name)
                && equals == "="
            {
                let line = src[..*position]
                    .bytes()
                    .filter(|&byte| byte == b'\n')
                    .count()
                    + 1;
                declarations.push((line, name.clone()));
            }
        }

        // #3880 — `#define NAME <literal>` was entirely unreachable, which
        // mattered doubly: it is the form the generated header itself emits,
        // so the shared-name redeclaration branch could only ever fire
        // against the `const` spelling. Only object-like macros expanding to
        // a numeric literal count; function-like macros (`NAME(x)`) and
        // expression macros are not constants in the sense this gate means.
        for (line_index, text) in src.lines().enumerate() {
            let trimmed = text.trim_start();
            let Some(rest) = trimmed.strip_prefix("#define") else {
                continue;
            };
            let mut parts = rest.split_whitespace();
            let (Some(name), Some(value)) = (parts.next(), parts.next()) else {
                continue;
            };
            if name.contains('(') || !is_screaming_shader_name(name) {
                continue;
            }
            let literal = value
                .trim_start_matches('-')
                .chars()
                .next()
                .is_some_and(|c| c.is_ascii_digit() || c == '.');
            if literal {
                declarations.push((line_index + 1, name.to_owned()));
            }
        }
        declarations.sort();
        declarations.dedup();
        declarations
    }

    /// #3880 — recursively collect every GLSL source under `shaders/`.
    ///
    /// The #3815 version called `read_dir` once and kept only
    /// `frag`/`vert`/`comp`, so `shaders/include/` was never opened and
    /// `.glsl` was not in the list — meaning no include file was scanned at
    /// all, `include/shader_constants.glsl` itself included. Names are
    /// returned relative to `shaders/` so an include file is addressable
    /// (`include/pbr.glsl`) and top-level names keep their old spelling.
    fn collect_shader_files(dir: &std::path::Path, prefix: &str, out: &mut Vec<(String, String)>) {
        let entries = std::fs::read_dir(dir).expect("renderer shader directory must be readable");
        for entry in entries {
            let path = entry
                .expect("renderer shader directory entry must be readable")
                .path();
            let file_name = path
                .file_name()
                .expect("renderer shader path must have a filename")
                .to_string_lossy()
                .into_owned();
            if path.is_dir() {
                let nested = format!("{prefix}{file_name}/");
                collect_shader_files(&path, &nested, out);
                continue;
            }
            if !matches!(
                path.extension().and_then(|extension| extension.to_str()),
                Some("frag") | Some("vert") | Some("comp") | Some("glsl")
            ) {
                continue;
            }
            // The generated header is the source of truth this gate checks
            // *against* — every `#define` in it is by definition a shared
            // constant with correct provenance, so scanning it would report
            // the entire contract as a redeclaration of itself.
            if file_name == "shader_constants.glsl" {
                continue;
            }
            let source =
                std::fs::read_to_string(&path).expect("renderer shader source must be readable");
            out.push((format!("{prefix}{file_name}"), source));
        }
    }

    fn renderer_shader_sources() -> Vec<(String, String)> {
        let shader_dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("shaders");
        let mut found = Vec::new();
        collect_shader_files(&shader_dir, "", &mut found);
        found.sort();
        found.into_iter().collect()
    }

    fn shader_constant_provenance_violations(
        shader: &str,
        source: &str,
        shared_names: &std::collections::HashSet<&'static str>,
    ) -> Vec<String> {
        top_level_shader_constants(source)
            .into_iter()
            .filter_map(|(line, name)| {
                let exempt = SHADER_LOCAL_CONSTANT_EXEMPTIONS
                    .iter()
                    .any(|&(file, local)| file == shader && local == name);
                if shared_names.contains(name.as_str()) {
                    Some(format!(
                        "{shader}:{line}: {name} redeclares a shared shader constant; use the generated header"
                    ))
                } else if exempt {
                    None
                } else {
                    Some(format!(
                        "{shader}:{line}: {name} is a new top-level shader constant; add it to shader_constants_data.rs or document a file-scoped exemption"
                    ))
                }
            })
            .collect()
    }

    /// #3815 / TD7-2026-09-03 — scan the complete shader directory rather
    /// than maintaining a growing per-name allowlist. The shared-name branch
    /// also keeps the older redeclaration class load-bearing: a `#define`
    /// from the generated header must not be shadowed by a local `const`.
    #[test]
    fn every_top_level_shader_constant_has_one_provenance() {
        let shared_names = shader_constant_data_names();
        let violations = renderer_shader_sources()
            .into_iter()
            .flat_map(|(shader, source)| {
                shader_constant_provenance_violations(&shader, &source, &shared_names)
            })
            .collect::<Vec<_>>();
        assert!(
            violations.is_empty(),
            "shader constant provenance violations:\n{}",
            violations.join("\n")
        );
    }

    /// The provenance gate above only sees declared SCREAMING constants, so a
    /// clamp range repeated as bare literals in several includes slips past it
    /// (TD7-2026-10-25-04). Pin the specific ranges that must stay shared, and
    /// tie the CPU default parallax budget to the shader's floor.
    #[test]
    fn material_authored_clamps_are_not_repeated_as_inline_literals() {
        use crate::shader_constants::{
            PARALLAX_PASSES_MIN, PARALLAX_PASSES_PRIMARY_MAX, PARALLAX_PASSES_SECONDARY_MAX,
            PRESENTATION_RADIAL_TAPS,
        };
        assert_eq!(
            byroredux_core::ecs::components::material::DEFAULT_PARALLAX_MAX_PASSES,
            PARALLAX_PASSES_MIN,
            "an unauthored material must keep exactly the shader's minimum pass count"
        );
        const {
            assert!(PARALLAX_PASSES_MIN <= PARALLAX_PASSES_SECONDARY_MAX);
            assert!(PARALLAX_PASSES_SECONDARY_MAX <= PARALLAX_PASSES_PRIMARY_MAX);
            assert!(PRESENTATION_RADIAL_TAPS >= 1);
        }

        let banned: &[(&str, &[&str])] = &[
            ("include/pbr.glsl", &["0.25, 16.0"]),
            ("include/lighting.glsl", &["0.25, 16.0"]),
            ("include/material_sampling.glsl", &["4.0, 32.0"]),
            ("include/ray_hit.glsl", &["4.0, 12.0"]),
            ("presentation.frag", &["/ 6.0", "/ 7.0", "i <= 6"]),
        ];
        let sources = renderer_shader_sources();
        for (file, literals) in banned {
            let (_, source) = sources
                .iter()
                .find(|(name, _)| name == file)
                .unwrap_or_else(|| panic!("{file} missing from the shader corpus"));
            for literal in *literals {
                assert!(
                    !source.contains(literal),
                    "{file} repeats the inline literal `{literal}`; use the shader_constants_data.rs name"
                );
            }
        }
    }

    #[test]
    fn shader_constant_provenance_gate_rejects_synthetic_shared_redeclaration() {
        let shared_names = shader_constant_data_names();
        let violations = shader_constant_provenance_violations(
            "synthetic.frag",
            "const float BLOOM_INTENSITY = 0.5;\n",
            &shared_names,
        );
        assert_eq!(violations.len(), 1);
        assert!(violations[0].contains("BLOOM_INTENSITY"));

        // A genuinely stage-local value remains legal only because its
        // file/name pair is explicitly recorded above.
        assert!(shader_constant_provenance_violations(
            "ssao.comp",
            "const float PI = 3.14159265359;\n",
            &shared_names,
        )
        .is_empty());
    }

    /// #3880 — the three narrowings that made #3815's gate reach only a
    /// minority of declarations.
    ///
    /// Its doc comment promised to "scan the complete shader directory
    /// rather than maintaining a growing per-name allowlist", but the
    /// implementation (a) called `read_dir` once and excluded `.glsl`, so
    /// `shaders/include/` was never opened at all; (b) required brace depth
    /// 0, making every function-local `const` invisible — which is where
    /// this codebase actually puts its ray and loop budgets; and (c) matched
    /// only `const float|uint|int`, so `#define` was unreachable even though
    /// that is the form the generated header itself emits.
    ///
    /// Each assertion below fails on the pre-#3880 scanner.
    #[test]
    fn the_provenance_gate_reaches_includes_locals_and_defines() {
        // (b) function-local `const` — depth no longer disqualifies.
        let local =
            top_level_shader_constants("void main() {\n    const int MAX_PATH_SEGMENTS = 6;\n}\n");
        assert!(
            local.iter().any(|(_, name)| name == "MAX_PATH_SEGMENTS"),
            "function-local constants must be visible: {local:?}"
        );

        // (c) object-like `#define` with a literal value.
        let defined = top_level_shader_constants("#define SPECULAR_AA_VARIANCE 0.25\n");
        assert!(
            defined
                .iter()
                .any(|(_, name)| name == "SPECULAR_AA_VARIANCE"),
            "#define constants must be visible: {defined:?}"
        );
        // A function-like macro is not a constant in the sense this gate means.
        assert!(
            top_level_shader_constants("#define SATURATE(x) clamp(x, 0.0, 1.0)\n").is_empty(),
            "function-like macros are not constants"
        );

        // (a) the include tree is scanned, and the generated header is not
        // (it is the source of truth this gate checks against).
        let names: Vec<String> = renderer_shader_sources()
            .into_iter()
            .map(|(name, _)| name)
            .collect();
        assert!(
            names
                .iter()
                .any(|n| n.starts_with("include/") && n.ends_with(".glsl")),
            "shaders/include/*.glsl must be scanned: {names:?}"
        );
        assert!(
            !names.iter().any(|n| n.ends_with("shader_constants.glsl")),
            "the generated header must be excluded, not reported as redeclaring itself"
        );
    }

    #[test]
    fn max_bones_per_mesh_matches_core() {
        // #3882 — now trivially true, which is the desired end state: the
        // constant is a re-export, so divergence is a compile error rather
        // than something this assertion has to catch at test time. Kept so
        // the identity is still stated where a reader looks for it.
        assert_eq!(
            MAX_BONES_PER_MESH as usize,
            byroredux_core::ecs::components::MAX_BONES_PER_MESH,
            "shader_constants::MAX_BONES_PER_MESH must equal \
             byroredux_core::ecs::components::MAX_BONES_PER_MESH"
        );
    }

    #[test]
    fn correctness_debug_views_require_raw_frame_graph_output() {
        assert!(debug_viz_requires_raw_output(DBG_VIZ_SELECTED_LIGHT));
        assert!(debug_viz_requires_raw_output(DBG_VIZ_SHADOW_VISIBILITY));
        assert!(debug_viz_requires_raw_output(DBG_VIZ_MATERIAL_LOBES));
        assert!(debug_viz_requires_raw_output(DBG_VIZ_RT_LOD));
        assert!(debug_viz_requires_raw_output(DBG_VIZ_DIRECT));
        assert!(debug_viz_requires_raw_output(DBG_VIZ_RAW_INDIRECT));
        for mode in 1..=RENDER_DEBUG_MODE_MAX {
            assert!(render_debug_requires_raw_output(0, mode));
        }
        assert!(!render_debug_requires_raw_output(0, RENDER_DEBUG_FINAL));
        assert!(render_debug_requires_raw_output(
            DBG_VIZ_DIRECT,
            RENDER_DEBUG_LEGACY_FLAGS
        ));
    }

    /// #6844 / #8129 — water caustics redistribute the bed's sunlight as a factor on the refracted colour,
    /// inside the water column's absorption. Nothing splats or adds light: the additive deposit read as a
    /// second sun.
    #[test]
    fn water_caustics_are_a_factor_on_the_refracted_bed_not_a_deposit() {
        let water = include_str!("../shaders/water.frag");
        assert!(!water.contains("imageAtomicAdd("));
        assert!(water.contains("absorbWaterColumn(hitColor * causticFactor, columnDist, cameraUnderwater)"));
        // The mean factor is 1 only while the swing is clamped symmetrically about it.
        assert!(water
            .contains("return 1.0 + clamp(focus, -WATER_CAUSTIC_MAX_SWING, WATER_CAUSTIC_MAX_SWING);"));
    }

    #[test]
    fn outdoor_sky_consumers_keep_the_exterior_gate() {
        let bindings = include_str!("../shaders/include/bindings.glsl");
        let raytrace = include_str!("../shaders/include/raytrace.glsl");
        let lighting = include_str!("../shaders/include/lighting.glsl");
        let water = include_str!("../shaders/water.frag");
        let triangle = include_str!("../shaders/triangle.frag");
        let diffuse = bindings
            .split_once("vec3 exteriorSkyDiffuseOr(")
            .unwrap()
            .1
            .split_once("vec3 exteriorSkyRadianceOr(")
            .unwrap()
            .0;
        assert!(diffuse.contains("jitter.w <= 0.5 || exteriorSkyTint.w <= 0.5"));
        let reflection = raytrace.split_once("vec4 traceReflection(").unwrap().1;
        assert!(reflection.contains("bool _isExt = jitter.w > 0.5;"));
        assert!(reflection.contains("vec3 missCol = _isExt"));
        let environment = lighting
            .split_once("vec3 pathEnvironmentRadiance(")
            .unwrap()
            .1;
        assert!(environment.contains("if (jitter.w > 0.5) {"));
        assert!(environment.contains("exteriorSkyRadianceOr(rayDir"));
        let water_main = water.split_once("void main()").unwrap().1;
        let sky_sample = water_main.find("exteriorSkyRadianceOr(R,").unwrap();
        assert!(water_main[..sky_sample]
            .rfind("if (jitter.w > 0.5) {")
            .is_some());
        // Two triangle.frag calls are intentionally ungated: the window-
        // portal escape, whose ray has crossed out of an interior and must see
        // the outdoor sky, and a daylight backdrop (#7948), a surface that
        // stands for the outdoors. The remaining glass/environment sites are
        // exterior only, and the count catches new consumers that lack a guard.
        assert_eq!(triangle.matches("exteriorSkyRadianceOr(").count(), 6);
        let backdrop = triangle
            .split_once("if ((mat.materialFlags & MAT_FLAG_DAYLIGHT_BACKDROP) != 0u && !viewRestirRaw) {")
            .expect("the backdrop sky is gated on its material flag")
            .1;
        assert!(backdrop
            .split_once("return;")
            .unwrap()
            .0
            .contains("exteriorSkyRadianceOr(-V, exteriorSkyTint.rgb)"));
        // M-LIGHT RLT-IBL-004 (rev 49): the traced sky-specular occlusion's
        // sky lookup runs only on an exterior sky probe.
        let occlusion = triangle
            .split_once("if (exteriorSkyProbe && probeShare > 0.0 && reflectionGlassRayEnabled")
            .expect("the traced occlusion is gated on the exterior sky probe")
            .1;
        assert!(occlusion
            .split_once("exteriorSkyRadianceOr(lobeL, ambientFallback, 0.0)")
            .is_some());
        assert!(triangle.contains("bool exteriorSkyProbe = jitter.w > 0.5 && exteriorSkyTint.w > 0.5;"));
        assert!(triangle.contains("if (!hitsInterior)"));
        assert!(triangle.contains("bool isExteriorGlass = jitter.w > 0.5;"));
        assert!(triangle.contains("vec3 reflColor = isExteriorGlass\n            ? exteriorSkyRadianceOr"));
        assert!(triangle.contains("refrColor = isExteriorGlass\n                    ? exteriorSkyRadianceOr"));
        assert!(triangle.contains("if (jitter.w > 0.5) {\n                ambientFallback = exteriorSkyRadianceOr"));
    }

    #[test]
    fn legacy_visualization_bits_are_disabled_in_named_debug_modes() {
        let triangle = include_str!("../shaders/triangle.frag");
        assert!(triangle.contains("uint vizFlags = legacyDebugMode ? dbgFlags : 0u;"));
        for bit in [
            "DBG_VIZ_NORMALS",
            "DBG_VIZ_TANGENT",
            "DBG_VIZ_RENDER_LAYER",
            "DBG_VIZ_GLASS_PASSTHRU",
            "DBG_VIZ_AO",
            "DBG_VIZ_MOTION",
            "DBG_VIZ_MATERIAL_STATE",
            "DBG_VIZ_GI_BOUNCE",
            "DBG_VIZ_FSR_TEMPORAL",
            "DBG_VIZ_NONFINITE",
            "DBG_VIZ_SHADOW_OFFSET",
            "DBG_VIZ_NORMAL_DIVERGENCE",
        ] {
            assert!(
                triangle.contains(&format!("vizFlags & {bit}")),
                "{bit} uses the legacy-only mask"
            );
            assert!(
                !triangle.contains(&format!("dbgFlags & {bit}")),
                "{bit} bypasses the legacy-only mask"
            );
        }
    }

    #[test]
    fn water_and_composition_proxy_use_full_fsr_masks() {
        let water = include_str!("../shaders/water.frag");
        let triangle = include_str!("../shaders/triangle.frag");
        let water_main = water.split_once("void main()").unwrap().1;
        assert!(water_main.contains("Water's wave, reflection and refraction"));
        assert!(water_main.contains("outFsrReactive = 1.0;"));
        assert!(water_main.contains("outTransparencyAndSun = vec4(1.0, 0.0, 0.0, 0.0);"));
        let proxy = triangle
            .split_once("if (proxyCoverage < 0.01)")
            .unwrap()
            .1
            .split_once("// ── FO3/FNV BSShaderNoLightingProperty")
            .unwrap()
            .0;
        assert!(proxy.contains("outFsrReactive = 1.0;"));
        assert!(proxy.contains("outTransparencyAndSun.r = 1.0;"));
    }

    /// #5113 (TD7-2026-09-29-01) — the splat channel count and lanes-per-word
    /// are derived from the same `Vertex` fields the weights upload from, not
    /// independent tunables: `TERRAIN_SPLAT_LAYERS` is the two RGBA8 weight
    /// words' combined lane count and `TERRAIN_SPLAT_LANES_PER_WORD` is one
    /// word's. A `Vertex` weight-packing change that stops matching fails
    /// here instead of silently truncating (or over-reading) every splat
    /// consumer — `GpuTerrainTile`'s arrays, the shader loops and the
    /// terrain packer's budget all size from these two constants.
    #[test]
    fn terrain_splat_constants_match_the_vertex_weight_lanes() {
        let vertex = crate::Vertex::new([0.0; 3], [0.0; 3], [0.0; 3], [0.0; 2]);
        assert_eq!(
            TERRAIN_SPLAT_LANES_PER_WORD as usize,
            std::mem::size_of_val(&vertex.splat_weights_0),
            "TERRAIN_SPLAT_LANES_PER_WORD must equal one Vertex splat weight word"
        );
        assert_eq!(
            TERRAIN_SPLAT_LAYERS as usize,
            2 * std::mem::size_of_val(&vertex.splat_weights_0),
            "TERRAIN_SPLAT_LAYERS must equal both Vertex splat weight words"
        );
        assert_eq!(
            TERRAIN_SPLAT_LAYERS as usize,
            2 * TERRAIN_SPLAT_LANES_PER_WORD as usize,
            "the two splat constants must agree with each other"
        );
    }

    #[test]
    fn vertex_stride_matches_vertex_struct() {
        assert_eq!(
            (VERTEX_STRIDE_FLOATS * 4) as usize,
            std::mem::size_of::<crate::Vertex>(),
            "VERTEX_STRIDE_FLOATS ({VERTEX_STRIDE_FLOATS}) × 4 must equal size_of::<Vertex>()"
        );
        for (name, shader_offset, rust_offset) in [
            (
                "color",
                VERTEX_COLOR_OFFSET_FLOATS,
                std::mem::offset_of!(crate::Vertex, color),
            ),
            (
                "normal",
                VERTEX_NORMAL_OFFSET_FLOATS,
                std::mem::offset_of!(crate::Vertex, normal),
            ),
            (
                "uv",
                VERTEX_UV_OFFSET_FLOATS,
                std::mem::offset_of!(crate::Vertex, uv),
            ),
            (
                "tangent",
                VERTEX_TANGENT_OFFSET_FLOATS,
                std::mem::offset_of!(crate::Vertex, tangent),
            ),
            (
                "bone_indices",
                VERTEX_BONE_INDICES_OFFSET_FLOATS,
                std::mem::offset_of!(crate::Vertex, bone_indices),
            ),
            (
                "bone_weights",
                VERTEX_BONE_WEIGHTS_OFFSET_FLOATS,
                std::mem::offset_of!(crate::Vertex, bone_weights),
            ),
        ] {
            assert_eq!(
                (shader_offset * 4) as usize,
                rust_offset,
                "VERTEX_{name}_OFFSET_FLOATS must match Vertex::{name}"
            );
        }
        assert_eq!(
            [
                RENDER_LAYER_ARCHITECTURE,
                RENDER_LAYER_CLUTTER,
                RENDER_LAYER_ACTOR,
                RENDER_LAYER_DECAL,
            ],
            [
                byroredux_core::ecs::components::RenderLayer::Architecture as u32,
                byroredux_core::ecs::components::RenderLayer::Clutter as u32,
                byroredux_core::ecs::components::RenderLayer::Actor as u32,
                byroredux_core::ecs::components::RenderLayer::Decal as u32,
            ]
        );
        assert_eq!(
            [
                FOG_VOLUME_SHAPE_SPHERE,
                FOG_VOLUME_SHAPE_ELLIPSOID,
                FOG_VOLUME_SHAPE_BOX,
                FOG_VOLUME_SHAPE_CONE,
            ],
            [
                byroredux_core::ecs::components::FogShape::Sphere as u32,
                byroredux_core::ecs::components::FogShape::Ellipsoid as u32,
                byroredux_core::ecs::components::FogShape::Box as u32,
                byroredux_core::ecs::components::FogShape::Cone as u32,
            ]
        );
    }

    /// The committed header must be exactly what `SHADER_DEFINES` renders —
    /// the whole former hand-typed `(name, format!)` pin list in one
    /// comparison (#5097). This pins every value, every `u` suffix, every
    /// float format, the DBG_* catalog emits (#1482/#1860), the #2978
    /// raw-output fold, and the RT_COMPILE_ABLATION_MASK override wrapper;
    /// a constant edited in the data file without regenerating (or a table
    /// entry that lies about the format) fails here instead of shipping a
    /// stale or lying `.spv`.
    ///
    /// The retired list also carried two history notes worth keeping:
    /// #2234 (REN-D9-01) — `SKIN_OUTPUT_STRIDE_FLOATS` was once emitted by
    /// build.rs but missing from the pin list, baking a stale value into
    /// `skin_vertices.comp`'s committed `.spv`; and `BGSM_AUTHORED` is
    /// deliberately NOT mirrored to GLSL.
    #[test]
    fn generated_header_matches_the_define_table_byte_for_byte() {
        let header = include_str!("../shaders/include/shader_constants.glsl");
        let rendered = render_shader_constants_header();
        assert_eq!(
            header, rendered,
            "shader_constants.glsl drifted from SHADER_DEFINES — run \
             `cargo build -p byroredux-renderer` to regenerate, then \
             recompile the affected shaders"
        );
    }

    /// Every SCREAMING_CASE constant in the data file must be either emitted
    /// by the table or on this documented exclusion list — the enforcement
    /// that a new constant is "one edit plus one table line" (#5097).
    ///
    /// Exclusions are the catalog constants (their *contents* are emitted
    /// entry by entry: `DBG_BITS` as `Define` rows,
    /// `DBG_VIZ_RAW_OUTPUT_ANY`/`_ALL` through
    /// [`HeaderLine::DbgVizRequiresRawOutput`], `FOG_VOLUME_PROFILES` as
    /// individual defines) and three Rust-side-only scalars that no shader
    /// reads today.
    #[test]
    fn the_define_table_covers_every_screaming_shader_constant() {
        const NOT_EMITTED: &[&str] = &[
            // The table itself (this scan reads the file it lives in).
            "SHADER_DEFINES",
            // Catalogs — emitted entry by entry, not as a whole.
            "DBG_BITS",
            "DBG_VIZ_RAW_OUTPUT_ANY",
            "DBG_VIZ_RAW_OUTPUT_ALL",
            "FOG_VOLUME_PROFILES",
            // Rust-side-only scalars (no GLSL consumer today).
            "COMBUSTION_AEROSOL_LINGER_SECONDS",
            "GROUNDCOVER_MODEL_MAX_INSTANCES",
            "GROUNDCOVER_MODEL_STATS_WORDS",
        ];

        let table_names: std::collections::HashSet<&str> = SHADER_DEFINES
            .iter()
            .filter_map(|line| match line {
                HeaderLine::Define(name, _) | HeaderLine::Overridable(name, _) => Some(*name),
                _ => None,
            })
            .collect();
        assert!(
            table_names.len() > 300,
            "the table lost most of its defines — the extraction broke, not the data"
        );

        let mut not_emitted: std::collections::HashSet<&str> =
            NOT_EMITTED.iter().copied().collect();
        for name in shader_constant_data_names() {
            assert!(
                table_names.contains(name) || not_emitted.remove(name),
                "`{name}` is declared in shader_constants_data.rs but has no \
                 SHADER_DEFINES entry and no exclusion — add the HeaderLine::Define \
                 row (the table IS the header) or document why it is not emitted"
            );
        }
        assert!(
            not_emitted.is_empty(),
            "stale NOT_EMITTED entries (the constant is gone): {not_emitted:?}"
        );

        // Reverse direction: a table name that is not a real const is a typo
        // that renders a zero-initialized lie into the header.
        let declared = shader_constant_data_names();
        for name in &table_names {
            assert!(
                declared.contains(name),
                "SHADER_DEFINES emits `{name}` but no such const is declared"
            );
        }
    }

    /// Direct-light shadow reach is scene policy, not cell-kind policy.
    /// Pin every directional-shadow consumer to the generated constants so
    /// interior geometry, exterior terrain, water, and volumetrics cannot
    /// quietly grow different trace/fade distances.
    #[test]
    fn directional_shadow_consumers_share_distance_contract() {
        let triangle = include_str!("../shaders/triangle.frag");
        let lighting = include_str!("../shaders/include/lighting.glsl");
        let water = include_str!("../shaders/water.frag");
        let volumetrics = crate::source_scan::volumetrics_inject_glsl();

        assert!(triangle.contains("smoothstep(SHADOW_FADE_START, SHADOW_FADE_END, worldDist)"));
        for (name, source) in [
            ("triangle.frag", triangle),
            ("lighting.glsl", lighting),
            ("water.frag", water),
            ("volumetrics_inject.comp", volumetrics),
        ] {
            assert!(
                source.contains("DIRECTIONAL_SHADOW_TRACE_DISTANCE"),
                "{name} must use the shared directional shadow distance"
            );
        }
    }

    #[test]
    fn every_shadow_query_pass_uses_the_shared_policy_contract() {
        for (name, source) in [
            ("triangle.frag", include_str!("../shaders/triangle.frag")),
            ("water.frag", include_str!("../shaders/water.frag")),
            (
                "volumetrics_inject.comp",
                crate::source_scan::volumetrics_inject_glsl(),
            ),
            (
                "caustic_splat.comp",
                include_str!("../shaders/caustic_splat.comp"),
            ),
        ] {
            assert!(
                source.contains("#include \"include/shadow_common.glsl\""),
                "{name} must decode the shared per-light shadow policy"
            );
        }
        for (name, source) in [
            ("triangle.frag", include_str!("../shaders/triangle.frag")),
            ("water.frag", include_str!("../shaders/water.frag")),
        ] {
            assert!(
                source.contains("#include \"include/shadow_transport.glsl\""),
                "{name} must use shared material-aware shadow transport"
            );
        }
    }

    /// An empty light buffer is an ingestion/scene result, not permission to
    /// invent a renderer-owned sun. Pin removal of the former hard-coded
    /// no-cluster directional arm: L0 must stay exactly black so a dead light
    /// ingestion or upload path cannot masquerade as plausible illumination.
    #[test]
    fn zero_lights_do_not_synthesize_a_directional_source() {
        let triangle = include_str!("../shaders/triangle.frag");
        assert!(
            triangle.contains("Zero submitted lights means zero direct-light transport"),
            "the zero-light transport contract must remain explicit"
        );
        assert!(
            !triangle.contains("Fallback: single directional light")
                && !triangle.contains("normalize(vec3(0.4, 0.8, 0.5))"),
            "zero lights must not fall back to a synthetic directional source"
        );
    }

    /// #2768 — the CPU-side dispatch grid must be derived from the same
    /// `WORKGROUP_X` / `WORKGROUP_Y` the shader's `local_size` qualifier is
    /// generated from, never a literal that happens to match today.
    ///
    /// The failure mode is silent and one-directional: raise the tile and
    /// you over-dispatch (harmless, the shader bounds-checks); *lower* it and
    /// the bottom-right of the output image is never written, so that slot
    /// keeps the previous cycle's contents and composite samples them as this
    /// frame's HDR. `bloom.rs` and `volumetrics.rs` already imported the
    /// constants; the other four kept the literal.
    #[test]
    fn compute_dispatches_derive_their_grid_from_the_generated_workgroup_size() {
        for (file, src) in [
            ("taa.rs", include_str!("vulkan/taa.rs")),
            ("svgf.rs", include_str!("vulkan/svgf.rs")),
            ("ssao.rs", include_str!("vulkan/ssao.rs")),
            ("caustic.rs", include_str!("vulkan/caustic.rs")),
            ("bloom.rs", include_str!("vulkan/bloom.rs")),
            ("volumetrics.rs", include_str!("vulkan/volumetrics.rs")),
            // #5620 — the ground-cover bench bake took its tile from the
            // header in GLSL but kept an 8 here. (`sky_cube/filter.rs` opens
            // with a `#[cfg(test)] mod tests;` declaration, which would cut
            // its production text to nothing — it is checked below.)
            ("groundcover_bench.rs", include_str!("vulkan/groundcover_bench.rs")),
        ] {
            // Code lines only, same reason as the sibling test below.
            let production: String = crate::source_scan::production_text_or_whole(src)
                .lines()
                .filter(|line| !line.trim_start().starts_with("//"))
                .collect::<Vec<_>>()
                .join("\n");
            assert!(
                !production.contains(&format!("div_ceil({WORKGROUP_X})")),
                "{file}: dispatch grid uses a literal tile size — import \
                 WORKGROUP_X / WORKGROUP_Y instead, so lowering the tile \
                 cannot leave the pass's output partially unwritten (#2768)"
            );
            assert!(
                production.contains("WORKGROUP_X") && production.contains("WORKGROUP_Y"),
                "{file}: must derive its dispatch grid from the generated \
                 workgroup constants (#2768)"
            );
        }
    }

    /// #5620 — the two single-workgroup tree reductions and the SH SSBO take
    /// their widths and counts from the generated header, and the host
    /// dispatch / byte size derive from the same Rust constants.
    #[test]
    fn single_workgroup_reductions_derive_from_the_generated_constants() {
        let irradiance = include_str!("../shaders/sky_irradiance.comp");
        for pinned in [
            "layout(local_size_x = SKY_IRRADIANCE_WORKGROUP) in;",
            "vec4 coefficients[SKY_SH_COEFFICIENTS];",
            "shared vec3 partialSum[SKY_IRRADIANCE_WORKGROUP];",
            "sampleIndex += uint(SKY_IRRADIANCE_WORKGROUP)",
            "stride = uint(SKY_IRRADIANCE_WORKGROUP) / 2u",
        ] {
            assert!(irradiance.contains(pinned), "sky_irradiance.comp: {pinned:?}");
        }
        assert!(!irradiance.contains("local_size_x = 64") && !irradiance.contains("coefficients[9]"));
        // The consumer side: the SSBO declaration and the evaluation loop in
        // `bindings.glsl` read the same count (#6983).
        let bindings = include_str!("../shaders/include/bindings.glsl");
        assert!(
            bindings.contains("vec4 skyDiffuseCoefficients[SKY_SH_COEFFICIENTS];")
                && bindings.contains("i < uint(SKY_SH_COEFFICIENTS);")
                && !bindings.contains("skyDiffuseCoefficients[9]"),
            "bindings.glsl must size and walk skyDiffuseCoefficients by SKY_SH_COEFFICIENTS"
        );
        for (file, src) in [
            ("sky_prefilter.comp", include_str!("../shaders/sky_prefilter.comp")),
            ("groundcover_bench_bake.comp", include_str!("../shaders/groundcover_bench_bake.comp")),
        ] {
            assert!(
                src.contains("layout(local_size_x = WORKGROUP_X, local_size_y = WORKGROUP_Y"),
                "{file} must take its tile from the generated header (#5620)"
            );
        }
        // Code lines only: these two files are siblings of tests that live in
        // separate files, and `filter.rs` opens with `#[cfg(test)] mod tests;`.
        let code = |src: &str| {
            src.lines()
                .filter(|line| !line.trim_start().starts_with("//"))
                .collect::<Vec<_>>()
                .join("\n")
        };
        let host = code(include_str!("vulkan/sky_cube/irradiance.rs"));
        assert!(
            host.contains("cmd_dispatch(cmd, SKY_SH_COEFFICIENTS, 1, 1)")
                && host.contains("SKY_SH_COEFFICIENTS as u64 * 16"),
            "irradiance.rs must size its dispatch and SSBO from SKY_SH_COEFFICIENTS"
        );
        let filter = code(include_str!("vulkan/sky_cube/filter.rs"));
        assert!(
            filter.contains("edge.div_ceil(WORKGROUP_X)")
                && filter.contains("edge.div_ceil(WORKGROUP_Y)")
                && !filter.contains("div_ceil(8)"),
            "sky_cube/filter.rs must derive its dispatch grid from the generated tile (#2768)"
        );
        // The shader's basis switch must cover exactly that many coefficients:
        // explicit `case 0u..=(N-2)u`, then `default:` for the last one.
        let sh = include_str!("../shaders/include/sky_sh.glsl");
        let last_explicit = format!("case {}u:", SKY_SH_COEFFICIENTS - 2);
        assert!(
            sh.contains(&last_explicit) && sh.contains("default:"),
            "sky_sh.glsl must define {SKY_SH_COEFFICIENTS} basis functions (`{last_explicit}` + default)"
        );
        assert!(
            !sh.contains(&format!("case {}u:", SKY_SH_COEFFICIENTS - 1)),
            "the last coefficient is the `default:` arm"
        );
    }

    /// #2771 — every temporal pass that reads "last frame's slot" must use
    /// the general `(f + N - 1) % N` form, not `(f + 1) % N`.
    ///
    /// The two are equal only at `MAX_FRAMES_IN_FLIGHT == 2`. At 3 the short
    /// form names the frame *two* steps back — a slot that may still be in
    /// flight — so it silently converts a raise of the sync tier into a
    /// history-aliasing bug. `sync.rs`'s `== 2` gate (#870) is the real
    /// ceiling today, but its own comment enumerates the remedies that would
    /// let it be relaxed, so relaxing it is a contemplated change and these
    /// call sites must not be what breaks.
    #[test]
    fn temporal_history_indexing_uses_the_general_previous_slot_form() {
        // #3442 — the original four-file list plus the two frame-driver
        // files. The defect this pin exists to catch had moved to
        // `sync_and_acquire_frame.rs` (the fence wait, split out of
        // `draw_frame`) where neither the file list nor the needle could
        // reach it.
        for (file, src) in [
            ("taa.rs", include_str!("vulkan/taa.rs")),
            ("svgf.rs", include_str!("vulkan/svgf.rs")),
            ("restir.rs", include_str!("vulkan/restir.rs")),
            ("volumetrics.rs", include_str!("vulkan/volumetrics.rs")),
            // #2256 — the construction half moved to `volumetrics/init.rs`.
            // This is a NEGATIVE scan, so dropping a file does not fail, it
            // just stops looking: the same way #3442's own gap opened when
            // #3282 moved the fence wait out of `draw.rs`.
            (
                "volumetrics/init.rs",
                include_str!("vulkan/volumetrics/init.rs"),
            ),
            ("context/draw.rs", include_str!("vulkan/context/draw.rs")),
            (
                "context/sync_and_acquire_frame.rs",
                include_str!("vulkan/context/sync_and_acquire_frame.rs"),
            ),
        ] {
            // Code lines only — the prose above these call sites names the
            // rejected form in order to explain why it is rejected.
            //
            // #3442 — this used to also truncate at the first `#[cfg(test)]`.
            // That works for a file whose tests are one trailing module, and
            // silently defeats the pin on one whose test modules are
            // interleaved: `context/draw.rs` has 19 of them, the first at
            // line 238 of 3,397, so the scan covered 7 % of the file. Every
            // remaining occurrence across all six files is either a comment
            // (dropped just below) or the `current_frame` advance carved out
            // further down, so scanning the whole file costs no false
            // positives and is what makes adding `draw.rs` to the list mean
            // anything.
            let production: String = src
                .lines()
                .filter(|line| !line.trim_start().starts_with("//"))
                .collect::<Vec<_>>()
                .join("\n");
            // #3442 — match any path-qualified spelling, not just the bare
            // one. The site this pin missed wrote
            // `% super::super::sync::MAX_FRAMES_IN_FLIGHT`, which the old
            // literal needle could never match; adding its file to the list
            // above would not have helped.
            //
            // Carve-out: `self.current_frame = (self.current_frame + 1) % N`
            // is the frame-slot *advance*, where "+ 1" is the whole point.
            // Only a read that means "the previous slot" is the defect, so
            // the exemption is keyed on assigning to `current_frame` rather
            // than on a file, which would exempt every other line in it too.
            for line in production.lines() {
                let Some((before, after)) = line.split_once("+ 1) %") else {
                    continue;
                };
                let names_the_constant = after
                    .trim()
                    .trim_end_matches(&[';', ',', ')'][..])
                    .ends_with("MAX_FRAMES_IN_FLIGHT");
                if !names_the_constant {
                    continue;
                }
                if before.contains("current_frame =") {
                    continue;
                }
                panic!(
                    "{file}: `(f + 1) % MAX_FRAMES_IN_FLIGHT` names the \
                     previous slot only at exactly 2 — use `(f + \
                     MAX_FRAMES_IN_FLIGHT - 1) % MAX_FRAMES_IN_FLIGHT`, or \
                     wait on the whole fence array (#2771, #3442).\n  {line}"
                );
            }
        }
    }

    /// Verify all affected shaders include the shared header.
    ///
    /// #1780 (D14-LOW-01) — this allow-list MUST cover every shader that
    /// consumes a generated macro from `shader_constants.glsl`; a shader
    /// that drops the `#include` would otherwise compile against undefined
    /// identifiers (`WORKGROUP_X`, `INSTANCE_FLAG_CAUSTIC_SOURCE`, …) and no
    /// `cargo test` would catch it (the SPIR-V is pre-compiled). The list
    /// previously omitted six header-including shaders — `caustic_splat.comp`
    /// (uses `INSTANCE_FLAG_CAUSTIC_SOURCE` + `WORKGROUP_X/Y`), `water.frag`
    /// (`WATER_*` + `CAUSTIC_FIXED_SCALE`), and the four compute passes whose
    /// `local_size_x = WORKGROUP_X` qualifier reads the header
    /// (`ssao.comp`, `svgf_atrous.comp`, `svgf_temporal.comp`, `taa.comp`).
    /// #2984 (TD9-2026-08-16-02) closed a second round of the same
    /// omission — `presentation.frag`, `water.vert`, `bloom_apply.comp`.
    /// Cross-check when adding a shader: `grep -L` the include across
    /// `shaders/*.{comp,frag,vert}` and reconcile against this list.
    #[test]
    fn affected_shaders_include_constants_header() {
        for (shader, src) in [
            (
                "cluster_cull.comp",
                include_str!("../shaders/cluster_cull.comp"),
            ),
            ("triangle.frag", include_str!("../shaders/triangle.frag")),
            ("triangle.vert", include_str!("../shaders/triangle.vert")),
            (
                "skin_vertices.comp",
                include_str!("../shaders/skin_vertices.comp"),
            ),
            (
                "skin_palette.comp",
                include_str!("../shaders/skin_palette.comp"),
            ),
            ("composite.frag", include_str!("../shaders/composite.frag")),
            (
                "bloom_downsample.comp",
                include_str!("../shaders/bloom_downsample.comp"),
            ),
            (
                "bloom_upsample.comp",
                include_str!("../shaders/bloom_upsample.comp"),
            ),
            (
                "volumetrics_inject.comp",
                crate::source_scan::volumetrics_inject_glsl(),
            ),
            (
                "volumetrics_integrate.comp",
                include_str!("../shaders/volumetrics_integrate.comp"),
            ),
            // #1780 — previously-unlisted header consumers.
            (
                "caustic_splat.comp",
                include_str!("../shaders/caustic_splat.comp"),
            ),
            ("water.frag", include_str!("../shaders/water.frag")),
            ("ssao.comp", include_str!("../shaders/ssao.comp")),
            (
                "svgf_atrous.comp",
                include_str!("../shaders/svgf_atrous.comp"),
            ),
            (
                "svgf_temporal.comp",
                include_str!("../shaders/svgf_temporal.comp"),
            ),
            ("taa.comp", include_str!("../shaders/taa.comp")),
            // #2984 / TD9-2026-08-16-02 — presentation.frag gained the
            // include in 5f970bae (2026-08-15) and was never added here;
            // it consumes DBG_VIZ_SELECTED_LIGHT/DIRECT/RAW_INDIRECT/RT_LOD.
            // Re-verifying the reconciliation this issue asked for
            // (`grep -l` across shaders/*.{comp,frag,vert}) also found two
            // MORE gaps that opened after the issue was filed:
            // water.vert (WATER_WATERFALL, c7561d74, 2026-08-19) and
            // bloom_apply.comp (BLOOM_INTENSITY/WORKGROUP_X/Y, #2796,
            // 2026-08-22, new this session). All three added together so
            // this reconciliation doesn't need a fourth round.
            (
                "presentation.frag",
                include_str!("../shaders/presentation.frag"),
            ),
            ("water.vert", include_str!("../shaders/water.vert")),
            (
                "bloom_apply.comp",
                include_str!("../shaders/bloom_apply.comp"),
            ),
        ] {
            assert!(
                src.contains("#include \"include/shader_constants.glsl\""),
                "{shader}: must `#include \"include/shader_constants.glsl\"` at the top",
            );
        }
    }

    /// TD4-203 / #1126 — `composite.frag` must NOT redeclare
    /// `BLOOM_INTENSITY` as a `const float`. The `#define`d value
    /// from the included `shader_constants.glsl` is the single source
    /// of truth. A local `const float BLOOM_INTENSITY = ...;` after
    /// `#include` shadows the macro and breaks recompile-from-source
    /// (textually substitutes to `const float 0.15 = 0.15;`). Positive
    /// coverage that the value flows through correctly lives in
    /// `generated_header_contains_all_defines` (verifies the `#define`
    /// is emitted with the right value).
    #[test]
    fn composite_frag_bloom_intensity_not_redeclared() {
        let src = include_str!("../shaders/composite.frag");
        assert!(
            !src.contains("const float BLOOM_INTENSITY"),
            "composite.frag must not redeclare BLOOM_INTENSITY — \
             the #define from shader_constants.glsl is the source of truth (#1126)",
        );
    }

    /// TD4-204 / #1126 — same shape as the BLOOM_INTENSITY check above.
    #[test]
    fn composite_frag_volume_far_not_redeclared() {
        let src = include_str!("../shaders/composite.frag");
        assert!(
            !src.contains("const float VOLUME_FAR"),
            "composite.frag must not redeclare VOLUME_FAR — \
             the #define from shader_constants.glsl is the source of truth (#1126)",
        );
    }

    /// TD4-205 / #1256 — Water motion-kind enum source-of-truth.
    /// Pre-#1256 water.frag declared local `const uint WATER_CALM = 0u;`
    /// (etc.) duplicating the `#define`s in `shader_constants.glsl`.
    /// #1256 made water.frag `#include` the generated header so the
    /// constants flow through directly; the local `const uint`
    /// declarations now collide with the macros at compile time
    /// (preventing the redeclaration class of bug).
    ///
    /// Post-#1256 this test verifies water.frag does NOT redeclare —
    /// mirror of `triangle_frag_dbg_bits_not_redeclared` (line 189)
    /// pattern. The positive coverage that the values flow through
    /// correctly lives in `generated_header_contains_all_defines`
    /// (verifies each `#define` is emitted with the right value).
    #[test]
    fn water_frag_motion_enum_matches() {
        let src = include_str!("../shaders/water.frag");
        for name in [
            "WATER_CALM",
            "WATER_RIVER",
            "WATER_RAPIDS",
            "WATER_WATERFALL",
            "WATER_LAVA",
        ] {
            let needle = format!("const uint {name}");
            assert!(
                !src.contains(&needle),
                "water.frag must not redeclare {name} — \
                 the #define from shader_constants.glsl is the source of truth (#1256)",
            );
        }
    }

    /// #3745 / TD7-2026-08-30-01 — `water.frag` used to hand-declare
    /// `REFLECTION_MAX_DIST` / `REFRACTION_MAX_DIST` / `DIST_FALLOFF`
    /// locally, with a comment claiming `DIST_FALLOFF` "matches
    /// triangle.frag" that was never true (`0.0015` appeared nowhere in
    /// `triangle.frag`). Both files now `#include` the shared
    /// `RT_*`-prefixed `#define`s from `shader_constants.glsl` instead —
    /// mirrors `water_frag_motion_enum_matches`'s redeclaration-guard
    /// shape.
    #[test]
    fn water_frag_rt_reach_budgets_not_redeclared() {
        let src = include_str!("../shaders/water.frag");
        for name in ["REFLECTION_MAX_DIST", "REFRACTION_MAX_DIST", "DIST_FALLOFF"] {
            let needle = format!("const float {name}");
            assert!(
                !src.contains(&needle),
                "water.frag must not redeclare {name} — \
                 the shared RT_{name} #define from shader_constants.glsl is the source of truth (#3745)",
            );
        }
        assert!(
            !src.contains("matches triangle.frag"),
            "water.frag's false 'matches triangle.frag' comment should have been \
             removed alongside the redeclaration it sat next to (#3745)",
        );
    }

    #[test]
    fn water_wave_sentinels_flow_from_core_into_glsl() {
        use byroredux_core::ecs::components::water::{
            WaterMaterial, DEFAULT_WATER_WAVE_AMPLITUDE, DEFAULT_WATER_WAVE_FREQUENCY,
        };

        let default = WaterMaterial::default();
        assert_eq!(default.wave_amplitude, DEFAULT_WATER_WAVE_AMPLITUDE);
        assert_eq!(default.wave_frequency, DEFAULT_WATER_WAVE_FREQUENCY);

        let header = include_str!("../shaders/include/shader_constants.glsl");
        assert!(header.contains("#define DEFAULT_WATER_WAVE_AMPLITUDE 0.05"));
        let shader = include_str!("../shaders/water.frag");
        assert!(shader.contains("push.tune.w / DEFAULT_WATER_WAVE_AMPLITUDE"));
        // #7567 — `wave_frequency` is a rate: the vertex ripple reads it,
        // and the fragment stage tiles by each layer's own UV scale alone.
        assert!(!shader.contains("push.misc.y"));
        assert!(!shader.contains("freqScale"));
        let vert = include_str!("../shaders/water.vert");
        assert!(vert.contains("float frequency = max(abs(water.misc.y), 0.0);"));
        assert!(!shader.contains("push.tune.w / 0.05"));
        assert!(!shader.contains("push.misc.y / 0.6"));
        // #4285 — the Starfield concentration reference was the one
        // per-game token in any shader source; the WATAL boundary
        // normalizes now, so it must stay out of GLSL entirely.
        assert!(
            !shader.contains("STARFIELD"),
            "water.frag grew a per-game token — per-game unit conventions \
             belong at the parser→canonical translate boundary (#4285)"
        );
    }

    /// TD4-206 / #1162 — `triangle.frag` must NOT redeclare any of the
    /// `DBG_*` bit flags (the shared `DBG_BITS` catalog) as `const uint`.
    /// The `#define`d values from the included `shader_constants.glsl` are
    /// the single source of truth. A local `const uint DBG_FOO = 0xN u;`
    /// after `#include` shadows the macro and breaks recompile-from-source
    /// (textually substitutes to `const uint 1u = 0x1u;`). Positive
    /// coverage that the value flows through correctly lives in
    /// `generated_header_contains_all_defines` (verifies each `#define`
    /// is emitted with the right value) — both tests now iterate the same
    /// `DBG_BITS` list, so they cannot drift (#1482).
    #[test]
    fn triangle_frag_dbg_bits_not_redeclared() {
        let src = include_str!("../shaders/triangle.frag");
        for (name, _) in DBG_BITS {
            let needle = format!("const uint {name}");
            assert!(
                !src.contains(&needle),
                "triangle.frag must not redeclare {name} — \
                 the #define from shader_constants.glsl is the source of truth (#1162)",
            );
        }
    }

    #[test]
    fn material_lobe_view_is_an_explicit_compound_selector() {
        assert_eq!(
            DBG_VIZ_MATERIAL_LOBES,
            DBG_VIZ_MATERIAL_STATE | DBG_VIZ_SELECTED_LIGHT
        );
        let src = include_str!("../shaders/triangle.frag");
        assert!(src.contains("(vizFlags & DBG_VIZ_MATERIAL_LOBES) == DBG_VIZ_MATERIAL_LOBES"));
        assert!(src.contains("MAT_FLAG_TRANSLUCENCY"));
        assert!(src.contains("MAT_FLAG_PBR_BSDF"));
        let lobe_view = src
            .find("(vizFlags & DBG_VIZ_MATERIAL_LOBES) == DBG_VIZ_MATERIAL_LOBES")
            .expect("material-lobe compound view branch");
        let glass_ior = src
            .find("if (glassIORAllowed)")
            .expect("thick-glass IOR branch");
        assert!(
            lobe_view < glass_ior,
            "material-lobe oracle must run before thick glass returns early"
        );
    }

    #[test]
    fn rt_lod_view_precedes_constituent_debug_views() {
        assert_eq!(DBG_VIZ_RT_LOD, DBG_VIZ_MATERIAL_STATE | DBG_VIZ_GI_BOUNCE);
        let src = include_str!("../shaders/triangle.frag");
        let compound = src
            .find("(vizFlags & DBG_VIZ_RT_LOD) == DBG_VIZ_RT_LOD")
            .expect("rtLOD compound view branch");
        let constituent = src
            .find("(vizFlags & DBG_VIZ_GI_BOUNCE) != 0u")
            .expect("GI constituent view branch");
        assert!(compound < constituent);
        let glass_ior = src
            .find("if (glassIORAllowed)")
            .expect("thick-glass IOR branch");
        assert!(
            compound < glass_ior,
            "rtLOD oracle must run before thick glass returns early"
        );
    }

    /// #7963 — the #7948 pane through-ray finds a `MAT_FLAG_DAYLIGHT_BACKDROP`
    /// surface or nothing, and only a frame whose static draws include one can
    /// have it. The host sends that as `renderDebug.z` bit 3, and the pane
    /// condition tests it before anything else, so a scene without a backdrop
    /// never traces the ray.
    #[test]
    fn the_pane_through_ray_runs_only_in_a_scene_with_a_daylight_backdrop() {
        let shader = include_str!("../shaders/triangle.frag");
        let camera = include_str!("vulkan/context/assemble_camera_and_lights.rs");
        assert!(shader.contains(
            "const bool sceneHasDaylightBackdrop = (renderDebug.z & 8u) != 0u;"
        ));
        let gate = shader
            .find("if (sceneHasDaylightBackdrop && isGlass")
            .expect("the pane ray condition must start with the scene bit");
        let ray = shader[gate..]
            .find("traceClosestCoveredHit(")
            .expect("the pane ray follows its condition");
        assert!(
            ray < 400,
            "the scene bit must gate the through-ray itself, not an earlier block"
        );
        assert!(
            camera.contains("(u32::from(sky_params.interior_daylight_backdrop) << 3)"),
            "renderDebug.z bit 3 must carry the frame's daylight-backdrop summary"
        );
    }

    #[test]
    fn rt_lod_scale_and_counters_are_explicit_diagnostic_contracts() {
        let shader = include_str!("../shaders/triangle.frag");
        let bindings = include_str!("../shaders/include/bindings.glsl");
        // #3282 / TD1-2026-08-24-01 — the `GpuCamera` build these strings pin
        // moved from `draw.rs` into `assemble_camera_and_lights.rs`.
        let draw = include_str!("vulkan/context/assemble_camera_and_lights.rs");
        assert!(shader.contains("renderDebug.y == 0u"));
        assert!(shader.contains("uintBitsToFloat(renderDebug.y)"));
        assert!(shader.contains("bool rtLodTelemetryEnabled = (renderDebug.z & 1u) != 0u"));
        for counter in [
            "rtLodFragments",
            "rtLodBin0",
            "rtLodBin1",
            "rtLodBin2",
            "rtLodBin3",
            "rtReflectionTraced",
            "rtReflectionLodCulled",
            "rtGiTraced",
            // rtGiLodCulled is no longer incremented in the shader: Phase 2 of
            // the Radiance Cache PRD removes the LOD cull, so gi_lod_culled
            // always reads 0 (RCG-DBG-002). The counter word remains in the
            // GpuRayBudget struct for telemetry layout stability.
            "rtCacheResolved",
            "rtCacheMisses",
        ] {
            assert!(
                bindings.contains(counter),
                "missing shader ABI counter {counter}"
            );
            assert!(shader.contains(&format!("rayBudget.{counter}")));
        }
        assert!(draw.contains("rt_test_lod_scale_bits.unwrap_or(0)"));
        assert!(draw.contains("u32::from(self.renderer_config.rt_test_lod_telemetry)"));
        assert!(
            shader.find("if (rtLodTelemetryEnabled)").unwrap()
                < shader.find("atomicAdd(rayBudget.rtLodFragments").unwrap(),
            "shipping frames must skip the diagnostic atomics"
        );
    }

    #[test]
    fn shadow_visibility_view_is_raw_and_distinguishes_no_sample() {
        assert_eq!(
            DBG_VIZ_SHADOW_VISIBILITY,
            DBG_VIZ_SELECTED_LIGHT | DBG_VIZ_DIRECT
        );
        let src = include_str!("../shaders/triangle.frag");
        let visibility = src
            .find("(vizFlags & DBG_VIZ_SHADOW_VISIBILITY) == DBG_VIZ_SHADOW_VISIBILITY")
            .expect("shadow-visibility compound view branch");
        let selected = src
            .find("(vizFlags & DBG_VIZ_SELECTED_LIGHT) != 0u")
            .expect("selected-light constituent view branch");
        let direct = src
            .find("(vizFlags & DBG_VIZ_DIRECT) != 0u")
            .expect("direct constituent view branch");
        assert!(visibility < selected && visibility < direct);
        assert!(src.contains("selectedVisibilityDebug = visibility"));
        assert!(src.contains("vec3(1.0, 0.0, 1.0)"));
    }

    /// TD4-208 / #1151 — `cluster_cull.comp` must NOT redeclare
    /// `THREADS_PER_CLUSTER` as a `const uint`. The `#define`d value
    /// from the included `shader_constants.glsl` is the single source
    /// of truth. Positive coverage that the value flows through
    /// correctly lives in `generated_header_contains_all_defines`.
    #[test]
    fn cluster_cull_threads_per_cluster_not_redeclared() {
        let src = include_str!("../shaders/cluster_cull.comp");
        assert!(
            !src.contains("const uint THREADS_PER_CLUSTER"),
            "cluster_cull.comp must not redeclare THREADS_PER_CLUSTER — \
             the #define from shader_constants.glsl is the source of truth (#1151)",
        );
    }

    /// #2229 / REN-D3-02 — `volumetrics_inject.comp` must NOT redeclare
    /// `FOG_VOLUME_CLUSTER_DIM`/`MAX_FOG_VOLUMES_PER_CLUSTER` (or the
    /// pre-fix shorter name `FOG_CLUSTER_DIM`) as local `const uint`s. Both
    /// were previously hand-written directly in the shader with no shared
    /// source against the Rust-side `vulkan::volumetrics` copies — the
    /// exact defect class #1190/#1401 already fixed once for other
    /// constant pairs. Positive coverage that the values flow through
    /// lives in `generated_header_contains_all_defines`.
    #[test]
    fn volumetrics_fog_cluster_constants_not_redeclared() {
        let src = crate::source_scan::volumetrics_inject_glsl();
        for needle in [
            "const uint FOG_CLUSTER_DIM",
            "const uint FOG_VOLUME_CLUSTER_DIM",
            "const uint MAX_FOG_VOLUMES_PER_CLUSTER",
        ] {
            assert!(
                !src.contains(needle),
                "volumetrics_inject.comp must not redeclare {needle} — \
                 the #define from shader_constants.glsl is the source of truth (#2229)",
            );
        }
        for name in [
            "FOG_VOLUME_PROFILE_HOMOGENEOUS",
            "FOG_VOLUME_PROFILE_SMOKE",
            "FOG_VOLUME_PROFILE_FLAME",
            "FOG_VOLUME_PROFILE_EXPLOSION",
            "FOG_VOLUME_PROFILE_EXPLOSION_OIL",
            "FOG_VOLUME_PROFILE_EXPLOSION_NUCLEAR",
        ] {
            assert!(
                !src.contains(&format!("const float {name}")),
                "volumetrics_inject.comp must consume generated {name}, not redeclare it",
            );
        }
    }

    #[test]
    fn volumetric_debug_view_isolated_after_froxel_integration() {
        let src = include_str!("../shaders/composite.frag");
        assert!(src.contains("debugMode != RENDER_DEBUG_VOLUMETRIC_TERM"));
        assert!(src.contains("sampledVolume = vol;"));
        assert!(src.contains("debugMode == RENDER_DEBUG_VOLUMETRIC_TERM"));
        assert!(src.contains("max(mappedRadiance, vec3(opacity))"));
        // The radiance view has NO opacity floor (#6727): a dense, unlit medium must stay black.
        let radiance_view = src.split("debugMode == RENDER_DEBUG_VOLUMETRIC_RADIANCE").nth(1).unwrap().split("debugMode == RENDER_DEBUG_VOLUMETRIC_TERM").next().unwrap();
        assert!(radiance_view.contains("sampledVolume.rgb") && !radiance_view.contains("vec3(opacity)"));
    }

    /// #6734 - the blade shaders' tunables are named constants, not inline numbers: the near-black
    /// ground cutoff, the gamut-search step count and the height-field lattice offset were left inline
    /// by the grass-colour change. (The OKLab matrices are Ottosson's published ones and stay literal.)
    #[test]
    fn groundcover_blade_tunables_are_named_constants() {
        let frag = crate::source_scan::strip_glsl_comments(include_str!("../shaders/groundcover_blade.frag"));
        let vert = crate::source_scan::strip_glsl_comments(include_str!("../shaders/groundcover_blade.vert"));
        let header = include_str!("../shaders/include/shader_constants.glsl");
        for name in [
            "GROUNDCOVER_CHROMA_MIN_LIGHTNESS",
            "GROUNDCOVER_GAMUT_BISECTION_STEPS",
            "GROUNDCOVER_HEIGHT_FIELD_OFFSET_X",
            "GROUNDCOVER_HEIGHT_FIELD_OFFSET_Y",
        ] {
            assert!(header.contains(&format!("#define {name} ")), "{name} must reach the generated header");
        }
        assert!(frag.contains("groundLab.x > GROUNDCOVER_CHROMA_MIN_LIGHTNESS"));
        assert!(frag.contains("i < int(GROUNDCOVER_GAMUT_BISECTION_STEPS)"));
        assert!(!frag.contains("groundLab.x > 0.") && !frag.contains("i < 6;"), "an inline tunable came back");
        assert!(vert.contains("vec2(GROUNDCOVER_HEIGHT_FIELD_OFFSET_X, GROUNDCOVER_HEIGHT_FIELD_OFFSET_Y)"));
        assert!(!vert.contains("17.3") && !vert.contains("41.9"), "the height-field offset is inline again");
    }

    /// #4026 — the FSR plan's phase-3 status line attributed the 1×1
    /// exposure producer to composite's tone-map, contradicted five lines
    /// later in its own header by phase 4's "presentation pass that owns
    /// exposure + ACES". A reader chasing an exposure mismatch — the exact
    /// invariant #2833 covers — was sent to the wrong shader.
    ///
    /// Deliberately bidirectional. It fires if the stale attribution comes
    /// back, and it fires if exposure/ACES ever move back into
    /// `composite.frag`, which would make the *corrected* sentence the wrong
    /// one. A one-way ban on the old phrasing would have rotted the same way
    /// the original did.
    #[test]
    fn fsr_plan_attributes_exposure_to_the_shader_that_applies_it() {
        let plan = include_str!("../../../docs/engine/fsr3-upscaler-integration-plan.md");
        let composite = include_str!("../shaders/composite.frag");
        let presentation = include_str!("../shaders/presentation.frag");

        // Ground truth first — the doc sentence is only right while this holds.
        // Stage 1 (RENDERING-PLAN.md): exposure is sampled from the per-frame
        // `exposureTex` (the same texel FSR normalized against) and applied
        // in presentation ahead of the display-transform dispatch, which
        // selects ACES or AgX. #5482 — the multiply moved ahead of the
        // cinematic grade (its contrast pivot is in exposed units); it is
        // still this shader's, and still the only one.
        assert!(
            presentation.contains("vec3 exposed = scene.rgb * exposure;"),
            "presentation.frag no longer applies the sampled exposure to the \
             scene; the FSR plan's phase-3 attribution needs re-checking \
             (#4026, Stage 1)",
        );
        assert!(
            presentation.contains("texelFetch(exposureTex"),
            "presentation.frag must source exposure from the per-frame \
             exposure texture — a push-constant scalar would let the tone \
             mapper and FSR reconstruction drift apart again (#2833 class)",
        );
        for absent in ["params.exposure", "aces("] {
            assert!(
                !composite.contains(absent),
                "composite.frag grew `{absent}` — exposure/ACES moved back \
                 into composite and the FSR plan's phase-3 sentence, which \
                 now names presentation.frag, has become the stale one (#4026)",
            );
        }

        // Needle composed at runtime so this assertion's own source text
        // cannot satisfy the scan it performs.
        let stale = format!("consumed by the composite {}", "tonemap");
        assert!(
            !plan.contains(&stale),
            "fsr3-upscaler-integration-plan.md again attributes exposure to \
             composite; phase 4 moved it to presentation.frag (#4026)",
        );
        assert!(
            plan.contains("exposure producer consumed by the presentation"),
            "fsr3-upscaler-integration-plan.md must name the live exposure \
             consumer in its phase-3 status line (#4026)",
        );

        // #4878 — §1.4's exposure row outlived the Stage-1 meter by still
        // saying auto exposure was off. Pin the ground truth (auto is the
        // default, fixed mode is the opt-out) and reject the stale sentence;
        // needle composed at runtime for the same reason as above.
        let meter = include_str!("vulkan/exposure_meter.rs");
        assert!(
            meter.contains("x = mode (0 fixed, 1 auto)"),
            "exposure_meter.rs no longer has a fixed/auto mode switch; the FSR \
             plan's §1.4 exposure row needs re-checking (#4878)",
        );
        let stale_auto = format!("Auto exposure is {} enabled", "not");
        assert!(
            !plan.contains(&stale_auto),
            "fsr3-upscaler-integration-plan.md §1.4 again says auto exposure is \
             off; the Stage-1 exposure meter ships and is on by default (#4878)",
        );
        assert!(
            plan.contains("exposure meter") && plan.contains("AgX"),
            "fsr3-upscaler-integration-plan.md §1.4 must name the exposure meter \
             that writes the FSR exposure texel and the AgX display transform \
             that consumes it (#4878)",
        );
    }

    /// #2045 (TD7-101) — `triangle.frag` must NOT redeclare
    /// `INST_RENDER_LAYER_SHIFT`/`_MASK` (the pre-fix hand-written
    /// names) or `INSTANCE_RENDER_LAYER_SHIFT`/`_MASK` (the generated
    /// names) as a local `const uint`. Pre-fix, these two were
    /// hand-written directly in the shader with no lockstep test — a
    /// regression back to that pattern would silently drop the
    /// `#define`d values from `shader_constants.glsl`.
    #[test]
    fn triangle_frag_render_layer_bits_not_redeclared() {
        let src = include_str!("../shaders/triangle.frag");
        for needle in [
            "const uint INST_RENDER_LAYER_SHIFT",
            "const uint INST_RENDER_LAYER_MASK",
            "const uint INSTANCE_RENDER_LAYER_SHIFT",
            "const uint INSTANCE_RENDER_LAYER_MASK",
        ] {
            assert!(
                !src.contains(needle),
                "triangle.frag must not redeclare {needle} — \
                 the #define from shader_constants.glsl is the source of truth (#2045)",
            );
        }
    }

    /// #1190 (TD4-NEW-01) — `triangle.frag` must NOT redeclare any
    /// `MAT_FLAG_*` bit as a local `const uint`. The `#define`d
    /// values from the included `shader_constants.glsl` are the
    /// single source of truth, mirrored from `material_flag::*` in
    /// `crates/renderer/src/vulkan/material.rs`. A local
    /// `const uint MAT_FLAG_FOO = 0xN u;` after `#include` shadows
    /// the macro and breaks recompile-from-source (textually
    /// substitutes to `const uint 1u = 0x1u;`).
    #[test]
    fn triangle_frag_mat_flag_bits_not_redeclared() {
        let src = include_str!("../shaders/triangle.frag");
        for name in [
            "MAT_FLAG_VERTEX_COLOR_EMISSIVE",
            "MAT_FLAG_EFFECT_SOFT",
            "MAT_FLAG_EFFECT_PALETTE_COLOR",
            "MAT_FLAG_EFFECT_PALETTE_ALPHA",
            "MAT_FLAG_EFFECT_LIT",
            "MAT_FLAG_THIN_GLASS",
        ] {
            let needle = format!("const uint {name}");
            assert!(
                !src.contains(&needle),
                "triangle.frag must not redeclare {name} — \
                 the #define from shader_constants.glsl is the source of truth (#1190)",
            );
        }
    }

    /// #1401 — `triangle.frag` must NOT redeclare `MATERIAL_KIND_*`
    /// as local `const uint`. The `#define`d values from the included
    /// `shader_constants.glsl` are the single source of truth,
    /// mirrored from `scene_buffer/constants.rs`. A local
    /// `const uint MATERIAL_KIND_GLASS = 100u;` after `#include`
    /// shadows the macro and breaks recompile-from-source.
    #[test]
    fn triangle_frag_material_kind_not_redeclared() {
        let src = include_str!("../shaders/triangle.frag");
        for name in [
            "MATERIAL_KIND_GLASS",
            "MATERIAL_KIND_EFFECT_SHADER",
            "MATERIAL_KIND_NO_LIGHTING",
            "MATERIAL_KIND_FIRE_REFRACTION",
        ] {
            let needle = format!("const uint {name}");
            assert!(
                !src.contains(&needle),
                "triangle.frag must not redeclare {name} — \
                 the #define from shader_constants.glsl is the source of truth (#1401)",
            );
        }
    }

    /// Fire refraction runs in the blended composition phase. Its HDR
    /// replacement coverage is deliberately strength², while auxiliary
    /// albedo/indirect coverage stays zero so the proxy cannot reappear as
    /// a dark rectangle during the later composite.
    #[test]
    fn fire_refraction_preserves_opaque_auxiliary_buffers() {
        let src = include_str!("../shaders/triangle.frag");
        let start = src
            .find("if (mat.materialKind == MATERIAL_KIND_FIRE_REFRACTION)")
            .expect("fire-refraction shader branch");
        let end = src[start..]
            .find("// ── FO3/FNV BSShaderNoLightingProperty")
            .map(|offset| start + offset)
            .expect("end of fire-refraction shader branch");
        let branch = &src[start..end];

        assert!(branch.contains("float proxyCoverage = distortionStrength * distortionStrength;"));
        assert!(branch.contains("outColor = vec4(distortedScene.rgb, proxyCoverage);"));
        assert!(branch.contains("outRawIndirect = vec4(0.0);"));
        assert!(branch.contains("outAlbedo = vec4(0.0);"));
    }

    /// #1401 — Pin shader-side `MATERIAL_KIND_*` values against the
    /// authoritative Rust constants in `scene_buffer/constants.rs`.
    #[test]
    fn material_kind_matches_scene_buffer_consts() {
        use crate::vulkan::scene_buffer::{
            MATERIAL_KIND_EFFECT_SHADER as SB_EFFECT_SHADER,
            MATERIAL_KIND_FIRE_REFRACTION as SB_FIRE_REFRACTION, MATERIAL_KIND_GLASS as SB_GLASS,
            MATERIAL_KIND_NO_LIGHTING as SB_NO_LIGHTING,
        };
        assert_eq!(MATERIAL_KIND_GLASS, SB_GLASS);
        assert_eq!(MATERIAL_KIND_EFFECT_SHADER, SB_EFFECT_SHADER);
        assert_eq!(MATERIAL_KIND_NO_LIGHTING, SB_NO_LIGHTING);
        assert_eq!(MATERIAL_KIND_FIRE_REFRACTION, SB_FIRE_REFRACTION);
    }

    /// Shared scan for `<accessor> & N` where `N` is a bare numeric
    /// literal instead of a `#define`d `INSTANCE_FLAG_*` name. `accessor`
    /// is matched as a plain substring (e.g. `"inst.flags"` for the
    /// triangle shaders' struct-field access, or `"flags"` for
    /// `caustic_splat.comp`'s local variable — case-sensitive, so it
    /// doesn't false-match `sceneFlags` / `render_debug_flags`, whose
    /// `Flags`/`_flags` casing or trailing context never lands on a
    /// bare `accessor & digit` pattern). Skips comment lines. The regex
    /// would be `accessor\s*&\s*\d+u`, but a hand-rolled scan keeps the
    /// test free of regex deps.
    fn assert_no_bare_flags_literal(path: &str, src: &str, accessor: &str) {
        for (lineno, line) in src.lines().enumerate() {
            let trimmed = line.trim_start();
            if trimmed.starts_with("//") || trimmed.starts_with("/*") {
                continue;
            }
            let Some(start) = line.find(accessor) else {
                continue;
            };
            let rest = &line[start + accessor.len()..];
            // The next non-whitespace char must be either nothing
            // (declaration like `<accessor> = ...`), `.` (field
            // access — there is none today, but future-proof),
            // or `&`. If it's `&`, the token immediately after
            // the `&` and whitespace must NOT be a digit.
            let rest_trimmed = rest.trim_start();
            let Some(after_amp) = rest_trimmed.strip_prefix('&') else {
                continue;
            };
            let after_amp_trimmed = after_amp.trim_start();
            let Some(first_char) = after_amp_trimmed.chars().next() else {
                continue;
            };
            assert!(
                !first_char.is_ascii_digit(),
                "{path}:{} uses bare numeric literal on `{accessor}`; \
                 use the `INSTANCE_FLAG_*` `#define` from shader_constants.glsl. \
                 Offending line: `{}`",
                lineno + 1,
                line.trim(),
            );
        }
    }

    /// #1190 (TD4-NEW-01) — `triangle.frag` + `triangle.vert` must
    /// NOT test `inst.flags` with bare numeric literals. Every
    /// active `inst.flags & N` site must use a `#define`d
    /// `INSTANCE_FLAG_*` name from the included
    /// `shader_constants.glsl`. The flat_shading bit (formerly
    /// pinned at 128u by a single-purpose test) is now covered here
    /// alongside every other instance-flag bit.
    ///
    /// This catches both the recurrence of the
    /// `& 128u` / `& 8u` / `& 2u` / `& 1u` patterns the original
    /// audit flagged, and any future hand-rolled bit added without
    /// going through `shader_constants_data.rs`.
    #[test]
    fn triangle_shaders_use_named_instance_flag_constants() {
        for (path, src) in [
            ("triangle.frag", include_str!("../shaders/triangle.frag")),
            ("triangle.vert", include_str!("../shaders/triangle.vert")),
        ] {
            assert_no_bare_flags_literal(path, src, "inst.flags");
        }
    }

    /// #1234 / #1934 (CAUSTIC-D14-01) — `caustic_splat.comp` reads its
    /// per-instance flags into a local `flags` variable
    /// (`uint flags = instances[instIdx].flags;`) and tests it as
    /// `flags & INSTANCE_FLAG_CAUSTIC_SOURCE`. The #1234 fix (bare `4u` →
    /// the named constant) had no regression coverage: this shader isn't
    /// in `triangle_shaders_use_named_instance_flag_constants`'s list, and
    /// even if it were, that test searches for the `inst.flags` struct-
    /// access token, not caustic's local-variable accessor — a revert to
    /// `flags & 4u` would compile clean and pass the whole suite. Reuses
    /// the same bare-literal scan with `"flags"` as the accessor.
    #[test]
    fn caustic_splat_comp_uses_named_instance_flag_constant() {
        assert_no_bare_flags_literal(
            "caustic_splat.comp",
            include_str!("../shaders/caustic_splat.comp"),
            "flags",
        );
    }

    /// #1190 (TD4-NEW-01) — The shader-side mirror of `INSTANCE_FLAG_*`
    /// in `shader_constants_data.rs` must equal the authoritative
    /// Rust-side values in `scene_buffer/constants.rs`. Two layers,
    /// one truth: drift here means the shader and the CPU pipeline
    /// disagree on which bit means which thing.
    #[test]
    fn instance_flag_bits_match_scene_buffer_consts() {
        use crate::vulkan::scene_buffer::{
            INSTANCE_FLAG_ALPHA_BLEND as SB_ALPHA_BLEND,
            INSTANCE_FLAG_CAUSTIC_SOURCE as SB_CAUSTIC_SOURCE,
            INSTANCE_FLAG_DIFFUSE_ALPHA as SB_DIFFUSE_ALPHA,
            INSTANCE_FLAG_FLAT_SHADING as SB_FLAT_SHADING,
            INSTANCE_FLAG_LOD_BLOCK as SB_LOD_BLOCK,
            INSTANCE_FLAG_MOVED_THIS_FRAME as SB_MOVED_THIS_FRAME,
            INSTANCE_FLAG_NON_UNIFORM_SCALE as SB_NON_UNIFORM_SCALE,
            INSTANCE_FLAG_TERRAIN_PATCH as SB_TERRAIN_PATCH,
            INSTANCE_FLAG_TERRAIN_SPLAT as SB_TERRAIN_SPLAT,
        };
        assert_eq!(INSTANCE_FLAG_NON_UNIFORM_SCALE, SB_NON_UNIFORM_SCALE);
        assert_eq!(INSTANCE_FLAG_ALPHA_BLEND, SB_ALPHA_BLEND);
        assert_eq!(INSTANCE_FLAG_CAUSTIC_SOURCE, SB_CAUSTIC_SOURCE);
        assert_eq!(INSTANCE_FLAG_TERRAIN_SPLAT, SB_TERRAIN_SPLAT);
        assert_eq!(INSTANCE_FLAG_FLAT_SHADING, SB_FLAT_SHADING);
        assert_eq!(INSTANCE_FLAG_DIFFUSE_ALPHA, SB_DIFFUSE_ALPHA);
        assert_eq!(INSTANCE_FLAG_TERRAIN_PATCH, SB_TERRAIN_PATCH);
        // #7377 — the CPU packs both from `scene_buffer/constants.rs` while the shaders read the
        // generated define: `MOVED_THIS_FRAME` drives the ReSTIR mover taint (#6250) and
        // `LOD_BLOCK` the distant-LOD shading path, and editing one file's bit alone split the
        // two silently.
        assert_eq!(INSTANCE_FLAG_LOD_BLOCK, SB_LOD_BLOCK);
        assert_eq!(INSTANCE_FLAG_MOVED_THIS_FRAME, SB_MOVED_THIS_FRAME);
    }

    /// #2045 (TD7-101) — `INSTANCE_RENDER_LAYER_SHIFT`/`_MASK` were
    /// previously hand-written directly in `triangle.frag` with no
    /// lockstep test, unlike every other `INSTANCE_FLAG_*` bit pinned by
    /// `instance_flag_bits_match_scene_buffer_consts` above. Now sourced
    /// from the generated header; this pins the shader-side mirror in
    /// `shader_constants_data.rs` equal to the authoritative
    /// `scene_buffer::constants` values so `RenderLayer`'s bit-packing
    /// can't silently drift between the two layers.
    #[test]
    fn instance_render_layer_bits_match_scene_buffer_consts() {
        use crate::vulkan::scene_buffer::{
            INSTANCE_RENDER_LAYER_MASK as SB_RENDER_LAYER_MASK,
            INSTANCE_RENDER_LAYER_SHIFT as SB_RENDER_LAYER_SHIFT,
        };
        assert_eq!(INSTANCE_RENDER_LAYER_SHIFT, SB_RENDER_LAYER_SHIFT);
        assert_eq!(INSTANCE_RENDER_LAYER_MASK, SB_RENDER_LAYER_MASK);
    }

    /// #4027 — the terrain-tile window was the last packed field in
    /// `GpuInstance.flags` that GLSL unpacked by hand: the CPU packed it
    /// with `INSTANCE_TERRAIN_TILE_SHIFT`/`_MASK` in
    /// `build_and_upload_instances.rs` while `triangle.frag` read a bare
    /// `>> 16` / `& 0xFFFFu`, so widening the window (bounded at 65535 *by
    /// this encoding*, `MAX_TERRAIN_TILES` being well under it today) would
    /// have moved only the Rust half. The shader would then have indexed
    /// `terrainTiles[]` through a truncated slot — wrong diffuse/normal/
    /// specular layers on every exterior cell, with no test failure and no
    /// validation error. Same fix #2045 applied to the render-layer bits.
    #[test]
    fn instance_terrain_tile_bits_match_scene_buffer_consts() {
        use crate::vulkan::scene_buffer::{
            INSTANCE_TERRAIN_TILE_MASK as SB_TERRAIN_TILE_MASK,
            INSTANCE_TERRAIN_TILE_SHIFT as SB_TERRAIN_TILE_SHIFT,
        };
        assert_eq!(INSTANCE_TERRAIN_TILE_SHIFT, SB_TERRAIN_TILE_SHIFT);
        assert_eq!(INSTANCE_TERRAIN_TILE_MASK, SB_TERRAIN_TILE_MASK);
    }

    /// #4027 — the pin above only guarantees the two Rust layers agree; it
    /// says nothing about which values the shader actually applies. This
    /// asserts `triangle.frag` unpacks the tile slot through the generated
    /// macros and has not regressed to the literals, which would silently
    /// re-open the one-directional gap.
    #[test]
    fn triangle_frag_unpacks_terrain_tile_through_the_generated_macros() {
        let src = include_str!("../shaders/triangle.frag");
        assert!(
            src.contains(
                "(inst.flags >> INSTANCE_TERRAIN_TILE_SHIFT) & INSTANCE_TERRAIN_TILE_MASK"
            ),
            "triangle.frag must unpack the terrain-tile slot with the \
             INSTANCE_TERRAIN_TILE_SHIFT/_MASK #defines from \
             shader_constants.glsl, not literals (#4027)",
        );
        // The literal form the fix removed. Composed at runtime so this
        // assertion's own source text cannot satisfy the scan it performs.
        let literal = format!("inst.flags {} 16", ">>");
        assert!(
            !src.contains(&literal),
            "triangle.frag re-hand-wrote the terrain-tile shift — \
             use INSTANCE_TERRAIN_TILE_SHIFT (#4027)",
        );
        // And it must not shadow the macros with locals, the way #2045's
        // pre-fix render-layer constants did.
        for name in ["INSTANCE_TERRAIN_TILE_SHIFT", "INSTANCE_TERRAIN_TILE_MASK"] {
            let needle = format!("const uint {name}");
            assert!(
                !src.contains(&needle),
                "triangle.frag must not redeclare {name} — the #define from \
                 shader_constants.glsl is the source of truth (#4027)",
            );
        }
    }

    /// #1190 (TD4-NEW-01) — Same pin, for `MAT_FLAG_*` against
    /// `material_flag::*` in `vulkan/material.rs`.
    #[test]
    fn material_flag_bits_match_material_consts() {
        use crate::vulkan::material::material_flag;
        assert_eq!(
            MAT_FLAG_VERTEX_COLOR_EMISSIVE,
            material_flag::VERTEX_COLOR_EMISSIVE
        );
        assert_eq!(MAT_FLAG_EFFECT_SOFT, material_flag::EFFECT_SOFT);
        assert_eq!(
            MAT_FLAG_EFFECT_PALETTE_COLOR,
            material_flag::EFFECT_PALETTE_COLOR
        );
        assert_eq!(
            MAT_FLAG_EFFECT_PALETTE_ALPHA,
            material_flag::EFFECT_PALETTE_ALPHA
        );
        assert_eq!(MAT_FLAG_EFFECT_LIT, material_flag::EFFECT_LIT);
        // Bits 5-9 — Disney BSDF / SSS / model-space-normals suite
        // (#1285, was hand-written in triangle.frag without this pin).
        assert_eq!(MAT_FLAG_PBR_BSDF, material_flag::PBR_BSDF);
        assert_eq!(MAT_FLAG_TRANSLUCENCY, material_flag::TRANSLUCENCY);
        assert_eq!(
            MAT_FLAG_MODEL_SPACE_NORMALS,
            material_flag::MODEL_SPACE_NORMALS
        );
        assert_eq!(
            MAT_FLAG_TRANSLUCENCY_THICK_OBJECT,
            material_flag::TRANSLUCENCY_THICK_OBJECT
        );
        assert_eq!(
            MAT_FLAG_TRANSLUCENCY_MIX_ALBEDO,
            material_flag::TRANSLUCENCY_MIX_ALBEDO
        );
        assert_eq!(MAT_FLAG_THIN_GLASS, material_flag::THIN_GLASS);
        assert_eq!(MAT_FLAG_SOFT_LIGHTING, material_flag::SOFT_LIGHTING);
        assert_eq!(MAT_FLAG_RIM_LIGHTING, material_flag::RIM_LIGHTING);
        assert_eq!(MAT_FLAG_BACK_LIGHTING, material_flag::BACK_LIGHTING);
        // #2826 (REN-D19-02) — model-space normal map Z-source bit.
        assert_eq!(
            MAT_FLAG_MSN_HAS_AUTHORED_Z,
            material_flag::MSN_HAS_AUTHORED_Z
        );
        assert_eq!(MAT_FLAG_HAIR, material_flag::HAIR);
        assert_eq!(MAT_FLAG_HAIR_ENGINE_CORE, material_flag::HAIR_ENGINE_CORE);
        assert_eq!(MAT_FLAG_DAYLIGHT_BACKDROP, material_flag::DAYLIGHT_BACKDROP);
        // Lighting-influence shift — a byte-field offset, not a single-bit flag.
        assert_eq!(MAT_FLAG_EFFECT_LI_SHIFT, material_flag::EFFECT_LI_SHIFT);
        // BGSM_AUTHORED intentionally NOT mirrored to GLSL — see build.rs.
    }

    /// #1799 / PERF-D5-NEW-01 — the shipped default must keep the legacy
    /// WRS arm preprocessed OUT of `triangle.frag`. Flipping this back to
    /// `1` (e.g. to A/B) is a deliberate, source-controlled, recompile-
    /// required action; it must never silently become the shipped default.
    #[test]
    fn legacy_wrs_arm_defaults_to_disabled() {
        assert_eq!(
            ENABLE_LEGACY_WRS, 0,
            "ENABLE_LEGACY_WRS must default to 0 (compiled out) — flipping \
             it to 1 re-enables the per-frame register/local-memory cost \
             this issue exists to eliminate"
        );
    }

    /// #1799 / PERF-D5-NEW-01 — the legacy 16-slot WRS reservoir arrays
    /// (`resLight`/`resWSel`) must be declared strictly inside an
    /// `#if ENABLE_LEGACY_WRS` / `#endif` block, not merely read/written
    /// behind a runtime `if`. A runtime-only guard around the *usage*
    /// doesn't stop the compiler from still declaring — and therefore
    /// budgeting the per-invocation register / local-memory footprint
    /// of — the arrays on every frame, including the ~100% of production
    /// frames that take the ReSTIR path and never touch them.
    #[test]
    fn triangle_frag_legacy_wrs_arrays_are_compile_time_gated() {
        let src = include_str!("../shaders/triangle.frag");

        let gate_pos = src
            .find("#if ENABLE_LEGACY_WRS")
            .expect("triangle.frag must have an ENABLE_LEGACY_WRS compile-time gate");
        let decl_pos = src
            .find("uint  resLight[NUM_RESERVOIRS];")
            .expect("triangle.frag must declare the legacy resLight reservoir array");
        let endif_pos = src[gate_pos..]
            .find("#endif")
            .map(|i| gate_pos + i)
            .expect("the ENABLE_LEGACY_WRS gate must be closed with #endif");

        assert!(
            gate_pos < decl_pos && decl_pos < endif_pos,
            "resLight[NUM_RESERVOIRS] must be declared strictly inside the \
             FIRST #if ENABLE_LEGACY_WRS / #endif block (#1799 / PERF-D5-NEW-01)"
        );
        // #4582 — pass 2 must not bind as the `else` of the RESTIR_LIGHT
        // view block that sits between pass 1 and the preprocessor gate
        // (the view block `return`s, so the else bound to it and legacy
        // pass 2 ran on every non-view pixel, including ReSTIR pixels).
        // The arm is now guarded by its own explicit skip flag.
        let skip_pos = src[gate_pos..]
            .find("bool legacyArm = !useRestir && !viewRestirLight;")
            .map(|i| gate_pos + i)
            .expect("legacy pass 2 must carry the explicit legacyArm skip flag (#4582)");
        assert!(
            skip_pos > gate_pos,
            "the legacyArm flag belongs inside the gate"
        );
    }

    /// The renderer-evaluation suite relies on these switches representing
    /// independent estimator dimensions. Keep this contract close to the
    /// shader source so a refactor cannot silently turn the A/B captures into
    /// equivalent modes.
    #[test]
    fn triangle_frag_restir_reuse_dimensions_are_independently_gated() {
        let src = include_str!("../shaders/triangle.frag");

        assert!(
            src.contains("bool useSpatial = !disableRestirReuse")
                && src.contains("(dbgFlags & DBG_DISABLE_SPATIAL) == 0u;"),
            "DBG_DISABLE_SPATIAL must independently gate spatial reservoir reuse"
        );
        assert!(
            src.contains("bool useTemporal = !disableRestirReuse")
                && src.contains("(dbgFlags & DBG_DISABLE_TEMPORAL) == 0u;"),
            "DBG_DISABLE_TEMPORAL must independently gate temporal reservoir reuse"
        );
        assert!(
            src.contains("(dbgFlags & DBG_DISABLE_RESTIR) != 0u;")
                && src.matches("!disableRestirReuse").count() >= 2,
            "DBG_DISABLE_RESTIR must disable both reuse dimensions even when \
             the legacy WRS arm is compiled out"
        );
        // #2554 — the `&& shadowFade > 0.01` clause this used to pin was
        // removed; gating reservoir reuse on the distance fade is part of
        // what zeroed distant lights. This test's subject is the `useTemporal`
        // gate itself, which is unchanged. The fade's own contract now lives
        // in `restir::tests::restir_far_field_converges_to_unshadowed_radiance`.
        assert!(
            src.contains("if (useTemporal && stableTemporalSurface"),
            "temporal reprojection must be conditional on useTemporal"
        );
    }

    #[test]
    fn triangle_frag_direct_visualization_excludes_indirect_attachments() {
        let src = include_str!("../shaders/triangle.frag");
        let branch = src
            .split("} else if (viewDirectOnly) {")
            .nth(1)
            .expect("triangle.frag must implement the structured direct-only view");
        let branch = branch
            .split("} else if")
            .next()
            .expect("direct-only branch must terminate before normal output");
        assert!(branch.contains("outColor = vec4(directLight, 1.0);"));
        assert!(branch.contains("outRawIndirect = vec4(0.0);"));
        assert!(branch.contains("outAlbedo = vec4(1.0);"));
    }

    #[test]
    fn triangle_frag_clamps_gi_sample_luminance_at_svgf_boundary() {
        let src = include_str!("../shaders/triangle.frag");
        assert!(
            src.contains("float boundedPathLum = pathLuminance(boundedPathSample);")
                && src.contains("boundedPathSample *= GI_SAMPLE_LUMINANCE_CLAMP / boundedPathLum;")
                && src.contains("indirect = boundedPathSample;"),
            "the complete GI path sample must be chroma-preserving luminance-clamped before SVGF"
        );
        assert!(
            !src.contains("indirect = min(pathRadiance, vec3(8.0));"),
            "the old per-channel 8x ceiling admits white fireflies into SVGF"
        );
    }

    #[test]
    fn triangle_frag_does_not_modulate_ambient_with_single_sample_gi_ao() {
        let src = include_str!("../shaders/triangle.frag");
        assert!(
            // SSAO, joined by material occlusion (#7423); no traced term.
            src.contains(
                "float combinedAO = ambientOcclusionTerm(\n        \
                 ((dbgFlags & DBG_DISABLE_AO) != 0u) ? 1.0 : texture(aoTexture, aoUV).r,"
            ),
            "ambient occlusion must use the stable SSAO signal"
        );
        assert!(
            !src.contains("min(ao, rtAO)")
                && !src.contains("float rtAO")
                && !src.contains("rtAO = mix"),
            "the one-sample GI path must not become an undenoised AO multiplier"
        );
    }

    #[test]
    fn triangle_frag_metallic_ambient_is_demodulated_exactly_once() {
        let src = include_str!("../shaders/triangle.frag");
        assert!(
            src.contains("vec3 metallicAmbient = sceneFlags.yzw * metalness * 0.5;"),
            "the indirect metallic ambient must stay lighting-only so the \
             composite's albedo multiplication supplies conductor tint once"
        );
        assert!(
            !src.contains("metallicAmbient = sceneFlags.yzw * albedo"),
            "including albedo here would produce albedo-squared after composite"
        );
    }

    /// Skyrim interiors frequently carry all authored ambience in XCLL's
    /// DALC cube and leave the legacy flat ambient black. Rough conductors
    /// outside the sharp RT-reflection reach must therefore use the DALC cube
    /// as their low-frequency environment probe, sampled in the reflection
    /// direction rather than the surface-normal direction. Because DALC is
    /// diffuse irradiance, the specular path must convert it to an approximate
    /// incident radiance instead of injecting the full irradiance as a chrome
    /// reflection.
    #[test]
    fn triangle_frag_metal_reflection_fallback_uses_energy_normalized_dalc_probe() {
        let src = include_str!("../shaders/triangle.frag");

        assert!(
            src.contains("ambientFallback = dalcFlags.x > 0.5")
                && src.contains("? sampleDalcCube(R) * (1.0 / PI)"),
            "rough-metal reflection fallback must convert DALC irradiance along R to radiance"
        );
    }

    /// Rough reflection detail is already blurred by the hit mip and its
    /// energy is attenuated once when added to `Lo`. Applying the same
    /// `(1 - roughness)` factor to the ray/fallback mix suppresses authored
    /// rough-metal scene detail a second time.
    #[test]
    fn triangle_frag_rough_reflection_detail_is_not_double_attenuated() {
        let src = include_str!("../shaders/triangle.frag");

        assert!(
            src.contains("envColor = mix(ambientFallback, reflResult.rgb, rayFade);")
                && !src.contains("reflClarity * rayFade"),
            "rough reflection must use distance/LOD fade only; roughness is handled by mip blur and the final energy attenuation"
        );
    }

    /// Thin glass must be a surface-wide behavior decision. A regression to
    /// the per-fragment IOR budget gate recreates the close-range checkerboard
    /// when a large dome consumes the remaining budget non-uniformly.
    #[test]
    fn triangle_frag_thin_glass_bypasses_volume_ior_and_faces_viewer() {
        let src = include_str!("../shaders/triangle.frag");

        assert!(
            src.contains("bool glassIORAllowed = isGlass && !isThinGlass"),
            "thin glass must be excluded before the per-fragment ray-budget claim"
        );
        assert!(
            src.contains("if (dot(glassViewNormal, V) < 0.0)"),
            "two-sided glass must orient its smooth coverage normal toward the viewer"
        );
        assert!(
            src.contains("N = glassViewNormal;"),
            "the non-IOR glass base path must use the same view-facing macro normal"
        );
    }

    /// Material identity must not depend on a per-fragment LOD or roughness
    /// value. The old tier-3 arm set `isGlass=false`, so a glass mesh crossed
    /// into opaque legacy/PBR shading with distance; derivative variation made
    /// the transition happen triangle-by-triangle on large curved meshes.
    #[test]
    fn triangle_frag_keeps_glass_identity_and_ior_across_rt_lods() {
        let src = include_str!("../shaders/triangle.frag");
        let executable: String = src
            .lines()
            .map(str::trim_start)
            .filter(|line| !line.starts_with("//"))
            .collect::<Vec<_>>()
            .join("\n");

        assert!(
            executable.contains("bool isGlass = mat.materialKind == MATERIAL_KIND_GLASS;"),
            "glass classification must key only on the canonical material kind"
        );
        // #7948 — the one demotion keys on what is behind the pane (a
        // daylight backdrop), never on roughness or LOD.
        let backdrop_pane = "& MAT_FLAG_DAYLIGHT_BACKDROP) != 0u) {\nisGlass = false;";
        assert_eq!(executable.matches("isGlass = false").count(), 1);
        assert!(
            executable.contains(backdrop_pane) && !executable.contains("roughness < 0.35"),
            "roughness/LOD must not demote glass into an opaque shading family"
        );
        assert!(
            executable.contains(
                "bool glassIORAllowed = isGlass && !isThinGlass\n&& reflectionGlassRayEnabled && !isWindow && !viewRestirRaw;"
            ) && !executable.contains("rtLOD < RT_LOD_IOR"),
            "thick glass transmission must be adaptive-quality bounded, not distance-disabled"
        );
    }

    /// Complex legacy meshes can place many independently-authored glass
    /// submeshes along one view ray. Interface depth grows only when the
    /// adaptive controller has measured headroom, and every extra query is
    /// included in telemetry. The tier must apply coherently to all eligible
    /// fragments; unordered atomic admission produces visible stipple.
    #[test]
    fn triangle_frag_scales_glass_interface_depth_with_honest_ray_cost() {
        let src = include_str!("../shaders/triangle.frag");

        assert!(src.contains("refractPassthruBudget = 2 + int(budgetTier) * 2;"));
        assert!(src.contains("glassRayCost = GLASS_RAY_COST + budgetTier * 2u;"));
        // #3879 — this was a third hand-typed literal with the tier count
        // baked into it (`8` == `2 + 3 * 2`), so raising MAX_RAY_QUALITY_TIER
        // would have left the loop ceiling behind while every test stayed
        // green. Assert the derivation instead of the digit.
        assert!(src.contains("passthru <= int(MAX_REFRACT_PASSTHRUS)"));
        assert_eq!(
            MAX_REFRACT_PASSTHRUS,
            2 + 2 * MAX_RAY_QUALITY_TIER,
            "the glass interface allowance grows by two per quality tier from \
             2 at tier 0, so its ceiling must track the top tier"
        );
        assert!(src.contains("passthru < refractPassthruBudget"));
        assert!(src.contains("atomicAdd(rayBudget.rayBudgetCount, glassRayCost)"));
        assert!(
            !src.contains("old + glassRayCost <= rayBudget.glassRayLimit"),
            "glass IOR must not depend on unordered atomic winners; alpha glass \
             bypasses history, so the split is permanent salt-and-pepper noise"
        );
        assert!(
            !src.contains("REFRACT_PASSTHRU_BUDGET = 2"),
            "glass traversal must not regress to the fixed two-interface limit"
        );
    }

    /// Same-IOR overlapping shells are one optical medium. A blind boolean
    /// toggle at every committed glass hit treats an internal body/wing/scale
    /// overlap as another air boundary and produces a triangle-shaped chrome
    /// mosaic on articulated glass meshes.
    #[test]
    fn triangle_frag_tracks_glass_medium_depth_from_hit_facing() {
        let src = include_str!("../shaders/triangle.frag");
        assert!(src.contains("int glassMediumDepth = 1;"));
        assert!(src.contains("rayQueryGetIntersectionFrontFaceEXT(refrRQ, true)"));
        assert!(src.contains("bool entersGlass = !wasInsideGlass && nextMediumDepth > 0;"));
        assert!(src.contains("bool exitsGlass = wasInsideGlass && nextMediumDepth == 0;"));
        assert!(
            !src.contains("bool rayInsideGlass"),
            "glass traversal must not blindly toggle medium state at every overlap"
        );
    }

    /// Regression for #2245 (REN-D19-01): `material_sampling.glsl`'s
    /// derivative-based fallback (`perturbNormal` Path 2, and
    /// `parallaxDisplaceUV`'s matching branch) must not carry a
    /// `sign(det)` correction on top of `cross(N, T)` — the un-divided
    /// Lengyel numerator `T` already carries that sign (see the doc
    /// comment on `perturbNormal`'s Path 2 for the derivation), so a
    /// second multiply cancels it and silently reintroduces the exact
    /// mirrored-UV bug #1104 shipped to fix. Source-text guard: this bug
    /// class is invisible to `cargo test` otherwise (GLSL isn't compiled
    /// or executed by the Rust test suite).
    #[test]
    fn material_sampling_derivative_fallback_does_not_double_flip_handedness() {
        let src = include_str!("../shaders/include/material_sampling.glsl");
        assert!(
            !src.contains("screenSign") && !src.contains("uvDet"),
            "material_sampling.glsl must not reintroduce a second sign(det) \
             correction on the derivative-based T/B reconstruction (#2245)"
        );
        assert!(
            src.contains("vec3 B = cross(N, T);"),
            "perturbNormal's Path 2 must reconstruct B as a plain cross(N, T), \
             matching what the already-signed T reconstructs correctly (#2245)"
        );
    }

    /// Pin the underlying math itself (independent of GLSL, which the
    /// Rust test suite never compiles or executes): for a UV-mirrored
    /// fragment (Jacobian determinant < 0), `cross(N, T)` built from the
    /// un-divided Lengyel numerator T must already equal the true
    /// bitangent (`B_raw / det`) with no further sign correction. Two
    /// independent mirror constructions (single-axis-negate, axis-swap)
    /// both confirmed by hand before this fix landed.
    #[test]
    fn path2_cross_product_reconstructs_true_bitangent_under_uv_mirroring() {
        use byroredux_core::math::Vec3;

        struct Case {
            d_pdx: Vec3,
            d_pdy: Vec3,
            n: Vec3,
            d_uvdx: [f32; 2],
            d_uvdy: [f32; 2],
        }
        let cases = [
            Case {
                // Single-axis-negate mirror: flip U's screen-space gradient only.
                d_pdx: Vec3::new(1.0, 0.0, 0.0),
                d_pdy: Vec3::new(0.0, 1.0, 0.0),
                n: Vec3::new(0.0, 0.0, 1.0),
                d_uvdx: [-1.0, 0.0],
                d_uvdy: [0.0, 1.0],
            },
            Case {
                // Axis-swap mirror: U and V screen-space gradients swapped.
                d_pdx: Vec3::new(1.0, 0.0, 0.0),
                d_pdy: Vec3::new(0.0, 1.0, 0.0),
                n: Vec3::new(0.0, 0.0, 1.0),
                d_uvdx: [0.0, 1.0],
                d_uvdy: [1.0, 0.0],
            },
        ];

        for case in cases {
            let det = case.d_uvdx[0] * case.d_uvdy[1] - case.d_uvdx[1] * case.d_uvdy[0];
            assert!(det < 0.0, "fixture must be a mirrored (det < 0) case");

            let t_raw = case.d_pdx * case.d_uvdy[1] - case.d_pdy * case.d_uvdx[1];
            let b_raw = case.d_pdy * case.d_uvdx[0] - case.d_pdx * case.d_uvdy[0];
            let b_true = (b_raw / det).normalize();

            // perturbNormal's Path 2, current (post-fix) formula.
            let mut t = t_raw.normalize();
            t = (t - case.n * t.dot(case.n)).normalize();
            let b_reconstructed = case.n.cross(t);

            assert!(
                (b_reconstructed - b_true).length() < 1e-4,
                "cross(N, T) must match the true bitangent under mirroring: \
                 got {b_reconstructed:?}, want {b_true:?}"
            );
        }
    }

    /// DBG_BYPASS_DETAIL must gate the detail combine on the secondary-ray
    /// albedo too, not just the raster primary: `rayHitAlbedo` shades the
    /// reflection, GI, refraction and water-ray termini, and a detail A/B
    /// that leaves the term live there understates the diff. Source-text
    /// guard: GLSL happily compiles an unused parameter, so neither the
    /// SPIR-V build nor the artifact gate can catch the gate going missing.
    #[test]
    fn detail_bypass_flag_gates_every_albedo_combine() {
        let primary = include_str!("../shaders/triangle.frag");
        assert!(
            primary.contains(
                "if (mat.detailMapIndex != 0u && (dbgFlags & DBG_BYPASS_DETAIL) == 0u) {"
            ),
            "triangle.frag's primary detail combine must keep its DBG_BYPASS_DETAIL gate"
        );

        let ray_hit = include_str!("../shaders/include/ray_hit.glsl");
        assert!(
            ray_hit.contains("float lod, uint dbgFlags) {"),
            "rayHitAlbedo must receive the debug flags from its callers"
        );
        assert!(
            ray_hit.lines().any(|line| {
                line.trim_start()
                    .starts_with("if (mat.detailMapIndex != 0u")
                    && line.contains("(dbgFlags & DBG_BYPASS_DETAIL) == 0u")
            }),
            "rayHitAlbedo's detail combine must gate on DBG_BYPASS_DETAIL, \
             matching the primary combine"
        );

        // Every caller must actually feed the flags in; whitespace is
        // stripped so reformatting a call across lines cannot defeat the pin.
        for (name, src, needles) in [
            (
                "triangle.frag + path_walk.glsl",
                crate::MAIN_PASS_SOURCE,
                &[
                    "rayHitAlbedo(tMat,tUV,tAlbedo,refrMip,dbgFlags)",
                    "rayHitAlbedo(hitMat,hitUV,hitBase.rgb,0.0,dbgFlags)",
                ][..],
            ),
            (
                "include/raytrace.glsl",
                include_str!("../shaders/include/raytrace.glsl"),
                &["rayHitAlbedo(hitMat,hitUV,hitBaseRgb,mipBias,floatBitsToUint(jitter.z))"][..],
            ),
            (
                "water.frag",
                include_str!("../shaders/water.frag"),
                &["rayHitAlbedo(mat,uv,baseSample.rgb,0.0,floatBitsToUint(jitter.z))"][..],
            ),
        ] {
            let flat: String = src.chars().filter(|c| !c.is_whitespace()).collect();
            for needle in needles {
                assert!(
                    flat.contains(needle),
                    "{name}: rayHitAlbedo must be called with the debug flags \
                     (missing `{needle}` after whitespace stripping)"
                );
            }
        }
    }

    /// #4828 — the fog-volume profile lane must be bounded to the HIGHEST
    /// generated profile everywhere it is classified. `0572bfd5a` added
    /// `FOG_VOLUME_PROFILE_LIGHT_SHAFT` (6.0) above `EXPLOSION_NUCLEAR`
    /// (5.0) and widened the clamp at one site; `evaluateCombustionSource`
    /// kept its private `clamp(.., EXPLOSION_NUCLEAR)`, so `clamp(6.0, .., 5.0)`
    /// = 5.0 turned every LightShaft / SkyAperture volume into a
    /// nuclear-explosion combustion source (dense absorbing fuel vapour in the
    /// very shaft the profile exists to draw). This half pins the constant the
    /// shader half derives its expected bound from: adding a profile above
    /// LIGHT_SHAFT fails here, and the shader pin below then demands the
    /// helper's bound move with it.
    #[test]
    fn highest_generated_fog_profile_is_steam() {
        let (name, _) = FOG_VOLUME_PROFILES
            .iter()
            .copied()
            .fold(None::<(&str, f32)>, |best, (n, v)| match best {
                Some((_, bv)) if bv >= v => best,
                _ => Some((n, v)),
            })
            .expect("FOG_VOLUME_PROFILES is non-empty");
        assert_eq!(
            name, "FOG_VOLUME_PROFILE_STEAM",
            "the highest generated fog profile changed: update `volumeProfileKind` in \
             volumetrics_inject.comp to clamp to it (#4828)"
        );
    }

    /// #4828 — shader half. Whitespace-stripped source pins: the raw
    /// `profile_params.x` lane is clamped in exactly ONE place
    /// (`volumeProfileKind`), that clamp's upper bound is the highest
    /// generated profile, and every classification site reads the lane through
    /// it rather than keeping a private clamp with a stale upper bound.
    #[test]
    fn fog_profile_lane_is_clamped_only_through_volume_profile_kind() {
        let shader: String = crate::source_scan::volumetrics_inject_glsl()
            .chars()
            .filter(|c| !c.is_whitespace())
            .collect();

        let max_name = "FOG_VOLUME_PROFILE_STEAM";
        let helper = format!(
            "floatvolumeProfileKind(GpuFogVolumevolume){{returnclamp(volume.profile_params.x,\
             FOG_VOLUME_PROFILE_HOMOGENEOUS,{max_name});}}"
        );
        assert!(
            shader.contains(&helper),
            "volumeProfileKind must clamp the profile lane to {max_name} — the highest \
             generated profile (#4828)"
        );
        assert_eq!(
            shader.matches("clamp(volume.profile_params.x,").count(),
            1,
            "no site may keep a private clamp of the profile lane: a stale upper bound \
             reclassifies the highest profile as a lower one (#4828)"
        );
        // The three sites that classify a volume by profile.
        assert!(
            shader.matches("=volumeProfileKind(volume);").count() >= 3,
            "evaluateLocalFogVolume, flameSourceSampleRatio and evaluateCombustionSource \
             must each read the profile through volumeProfileKind (#4828)"
        );

        // And the concrete regression: `evaluateCombustionSource` must not
        // bound the lane at the nuclear explosion any more.
        let start = shader
            .find("boolevaluateCombustionSource(")
            .expect("evaluateCombustionSource must exist");
        let body: String = shader[start..].chars().take(900).collect();
        assert!(
            !body.contains("FOG_VOLUME_PROFILE_EXPLOSION_NUCLEAR"),
            "evaluateCombustionSource must not clamp the profile at EXPLOSION_NUCLEAR \
             (LightShaft / SkyAperture would classify as a nuclear explosion, #4828)"
        );
    }
}
