//! Invariants for the shared sky dome (`shaders/include/sky.glsl`).
//!
//! The analytic sky used to live inside `composite.frag` and read that
//! pass's `CompositeParams` block directly, which meant a second consumer
//! could only exist by copying ~400 lines of gradient / cloud / celestial
//! logic. It now lives in `include/sky.glsl` behind a `SkyDome` value, so
//! the background pass and any bake (the sky cubemap) run one
//! implementation.
//!
//! That seam has one failure mode worth a guard. `SkyDome` is filled by a
//! per-consumer builder that copies field-for-field out of whatever
//! uniform block that consumer happens to have. GLSL neither
//! zero-initialises a local struct nor warns about a field you forgot, so
//! a builder that misses one hands the sky an **uninitialised** `vec4` and
//! the result is undefined — not a compile error, not a warning, and on
//! most drivers not even obviously wrong at first glance. The check below
//! is a completeness enumeration over the struct's own field list, so
//! adding a field to `SkyDome` fails every builder that has not been
//! updated.
//!
//! There is no runtime state here; the sky dome is pure shader code. This
//! module exists for the tests.

/// Field names declared by `struct SkyDome` in `include/sky.glsl`.
///
/// Parsed from the shader rather than restated, so the list cannot drift
/// from the declaration it is supposed to describe.
#[cfg(test)]
pub(crate) fn sky_dome_fields(sky_glsl: &str) -> Vec<String> {
    let body = sky_glsl
        .split_once("struct SkyDome {")
        .expect("include/sky.glsl still declares `struct SkyDome`")
        .1
        .split_once("};")
        .expect("the SkyDome declaration is still terminated")
        .0;
    body.lines()
        .filter_map(|line| {
            let line = line.trim();
            // Skip comments and blank lines; every real member is `vec4 name;`.
            let rest = line.strip_prefix("vec4 ")?;
            let name = rest.split(';').next()?.trim();
            (!name.is_empty()).then(|| name.to_owned())
        })
        .collect()
}

/// Top-level function names a GLSL source declares: lines of the shape
/// `type name(` with the known scalar/vector return types. Indented lines
/// (locals, call sites, struct members) and comments do not match — a
/// declaration with an initializer (`float x = foo(`) fails the name check
/// on the space in `x = foo`, so the result is the *declaration* set, which
/// is exactly what a forked copy must re-declare (#5180).
#[cfg(test)]
fn glsl_function_names(src: &str) -> Vec<String> {
    const TYPES: [&str; 7] = ["vec2", "vec3", "vec4", "float", "bool", "int", "uint"];
    src.lines()
        .filter_map(|line| {
            let line = line.trim();
            if line.is_empty() || line.starts_with("//") {
                return None;
            }
            let (ty, rest) = line.split_once(char::is_whitespace)?;
            if !TYPES.contains(&ty) {
                return None;
            }
            let name = rest.split('(').next()?.trim();
            (!name.is_empty() && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_'))
                .then(|| name.to_owned())
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    const SKY_GLSL: &str = include_str!("../../shaders/include/sky.glsl");
    const COMPOSITE: &str = include_str!("../../shaders/composite.frag");

    /// Sanity on the parser itself — if it silently matched nothing, every
    /// completeness check below would pass vacuously.
    #[test]
    fn the_sky_dome_declares_the_fields_the_sky_actually_reads() {
        let fields = sky_dome_fields(SKY_GLSL);
        assert!(
            fields.len() >= 19,
            "parsed only {} SkyDome fields — the parser has lost the declaration",
            fields.len(),
        );
        // Every `dome.<field>` the shader reads must be a declared member.
        // Catches a rename that updates the reads but not the struct.
        let mut read: Vec<&str> = SKY_GLSL
            .match_indices("dome.")
            .map(|(at, _)| {
                let rest = &SKY_GLSL[at + "dome.".len()..];
                let end = rest
                    .find(|c: char| !c.is_alphanumeric() && c != '_')
                    .unwrap_or(rest.len());
                &rest[..end]
            })
            .collect();
        read.sort_unstable();
        read.dedup();
        for name in read {
            assert!(
                fields.iter().any(|f| f == name),
                "sky.glsl reads `dome.{name}` but SkyDome declares no such field",
            );
        }
    }

    /// Every consumer's builder must assign every `SkyDome` field.
    ///
    /// A GLSL local struct is uninitialised; a forgotten field is undefined
    /// behaviour rather than a diagnostic. This is the whole reason the
    /// struct-parameterised seam needs a guard at all.
    #[test]
    fn every_sky_dome_builder_assigns_every_field() {
        let fields = sky_dome_fields(SKY_GLSL);
        // (shader name, source, builder function name). Add a row when a
        // new consumer grows its own builder — the sky cubemap bake will.
        for (shader, src, builder) in [("composite.frag", COMPOSITE, "SkyDome build_sky_dome()")] {
            let body = src
                .split_once(builder)
                .unwrap_or_else(|| panic!("{shader} no longer defines `{builder}`"))
                .1
                .split_once("return dome;")
                .unwrap_or_else(|| panic!("{shader}'s builder no longer returns `dome`"))
                .0;
            for field in &fields {
                assert!(
                    body.contains(&format!("dome.{field} =")),
                    "{shader}'s builder never assigns `dome.{field}` — GLSL leaves it \
                     uninitialised and the sky reads undefined data",
                );
            }
        }
    }

    /// The point of the extraction: exactly one implementation. If the sky
    /// functions reappear in a consumer, the include has been bypassed.
    ///
    /// #5180 — the forbidden set is *derived* from the declarations in
    /// `sky.glsl` + `clouds.glsl`, not hand-listed: the previous four hard
    /// needles had rotted (two named functions retired by 564d0d2fe), so the
    /// guard's only remaining teeth were the include line, and neither live
    /// entry point (`sky_radiance`, `cloud_march`) nor the other consumer
    /// (`sky_cube.comp`) was checked at all.
    #[test]
    fn composite_does_not_carry_its_own_copy_of_the_sky() {
        const CLOUDS_GLSL: &str = include_str!("../../shaders/include/clouds.glsl");
        const SKY_CUBE: &str = include_str!("../../shaders/sky_cube.comp");

        let mut forbidden = glsl_function_names(SKY_GLSL);
        forbidden.extend(glsl_function_names(CLOUDS_GLSL));
        forbidden.sort();
        forbidden.dedup();
        // Sanity on the parser itself: if the declaration walk silently
        // matched nothing, every fork check below would pass vacuously.
        assert!(
            forbidden.len() >= 15,
            "parsed only {} sky/cloud function names — the parser has lost the \
             declarations",
            forbidden.len()
        );
        for live in [
            "sky_radiance",
            "cloud_march",
            "weather_sky_details",
            "weather_star_field",
        ] {
            assert!(
                forbidden.iter().any(|name| name == live),
                "the derived sky function set lost `{live}` — the live entry \
                 points must stay pinned"
            );
        }

        for (shader, src) in [("composite.frag", COMPOSITE), ("sky_cube.comp", SKY_CUBE)] {
            assert!(
                src.contains("#include \"include/sky.glsl\""),
                "{shader} must consume the shared sky dome, not its own copy"
            );
            let declared = glsl_function_names(src);
            for name in &forbidden {
                assert!(
                    !declared.contains(name),
                    "{shader} re-declares `{name}` — the sky has been forked \
                     back out of include/sky.glsl"
                );
            }
            // `cloud_march` is internal to the sky include: consumers reach
            // the clouds through `sky_radiance`. A copy of the march body
            // under a new local name would evade the declaration check
            // above; a call site cannot evade this one.
            assert!(
                !src.contains("cloud_march("),
                "{shader} calls `cloud_march(` directly — the cloud march is \
                 sky.glsl's implementation detail"
            );
        }
    }

    /// #4908 — stars, moon and aurora follow "an outdoor palette is drawn",
    /// not the room's weather flag. An interior composite packs
    /// `depth_params.x = 0` (no rain, no height fog) and `sky_lower.w` = 1
    /// (Show Sky) or 2 (bounded aperture) — pinned by `build_composite_params`'
    /// `interior_portal_sky_preserves_room_weather_gate` — so a gate on
    /// `depth_params.x` alone painted those skies without any night detail.
    #[test]
    fn night_sky_details_follow_the_outdoor_palette_not_the_weather_flag() {
        let body = SKY_GLSL
            .split_once("vec3 weather_sky_details(")
            .expect("sky.glsl still defines weather_sky_details")
            .1;
        let gate = body
            .split_once("float night")
            .expect("weather_sky_details still computes its night factor")
            .0;
        assert!(
            gate.contains("if (dome.depth_params.x <= 0.5 && !interiorSkyShowsSky(dome.sky_lower.w)) {"),
            "weather_sky_details must return early only when neither the exterior \
             flag nor an interior outdoor-sky mode is set (#4908)",
        );
    }

    /// Every shader reading `weather_wind` must match the host packing,
    /// `[dir.x, speed, dir.z, deck drift x]` (the drift since #6939). The field's own comments once said
    /// "dir x/z, normalized speed", which reads as `.xy` / `.z`; the cloud
    /// march took it that way and advected with speed folded into the
    /// direction. The authored-plane path read it correctly, so the two
    /// cloud representations drifted in different directions.
    #[test]
    fn wind_consumers_match_the_host_packing() {
        // #5087 — `pack_sky_dome` moved to `context/frame_params.rs`.
        let draw = include_str!("context/frame_params.rs");
        let packing = draw
            .split_once("weather_wind: [")
            .expect("pack_sky_dome still packs weather_wind (#4925)")
            .1
            // The closing bracket on its own line — a bare `"],"` would stop
            // inside `wind_direction[0],`.
            .split_once("\n        ],")
            .expect("that packing is still terminated")
            .0;
        let lanes: Vec<&str> = packing
            .lines()
            .map(str::trim)
            .filter(|l| !l.is_empty())
            .collect();
        assert_eq!(
            lanes,
            [
                "sky.weather.wind_direction[0],",
                "sky.weather.wind_speed,",
                "sky.weather.wind_direction[1],",
                "sky.weather.cloud_drift[0],",
            ],
            "the host weather_wind packing changed — every shader swizzle below is \
             now suspect",
        );

        let clouds = include_str!("../../shaders/include/clouds.glsl");
        assert!(
            clouds.contains("vec2(dome.weather_wind.w, dome.cloud_origin.w)"),
            "clouds.glsl must read the host-integrated deck drift from the two w lanes (#6939)",
        );
        assert!(
            draw.contains("sky.weather.cloud_drift[1],\n        ],"),
            "pack_sky_dome must put the drift's Z half in cloud_origin.w (#6939)",
        );
        for bad in ["weather_wind.xy", "weather_wind.z "] {
            assert!(
                !clouds.contains(bad),
                "clouds.glsl reads `{bad}`, which is not how the host packs wind",
            );
        }
        // The 2D procedural body that was the second wind reader is gone. If
        // a new reader appears in sky.glsl it must read the same lanes.
        for bad in ["weather_wind.xy", "weather_wind.z "] {
            assert!(
                !SKY_GLSL.contains(bad),
                "sky.glsl reads `{bad}`, which is not how the host packs wind",
            );
        }
    }

    /// The volumetric deck drifts at a real ground speed, downwind, as one
    /// body. Its advection was `time * 0.00002` in base-lookup units (0.25 m/s
    /// at full wind, 2-5 cm/s at the vanilla median weathers, so the deck
    /// looked frozen), it was added to the lookup (which moves the pattern
    /// upwind, against the #4729 sense), and the erosion took its own
    /// `wind_offset * 3.0`, sliding the edges through the body.
    #[test]
    fn the_cloud_deck_drifts_downwind_in_metres_as_one_body() {
        let clouds = include_str!("../../shaders/include/clouds.glsl");
        let body = |name: &str| -> &str {
            let start = clouds
                .find(&format!("{name}("))
                .unwrap_or_else(|| panic!("clouds.glsl lost `{name}`"));
            let rest = &clouds[start..];
            &rest[..rest.find("\n}\n").expect("function body is terminated")]
        };

        // #6939 — the drift is integrated on the host (`advance_deck_drift`, at the
        // shared CLOUD_MAX_DRIFT_M_PER_S the textured layers are capped at). Derived
        // here from the session time, any wind change jumped the whole deck.
        let offset = body("vec2 cloud_wind_offset");
        assert!(
            offset.contains("return vec2(dome.weather_wind.w, dome.cloud_origin.w);"),
            "the deck's drift must be the host-integrated one: {offset}"
        );
        assert!(
            !offset.contains("weather_params.w") && !offset.contains("time"),
            "the drift is derived from the session time again (#6939): {offset}"
        );
        assert!(!offset.contains("0.00002"), "the lookup-unit wind scale is back");

        assert!(
            body("vec2 cloud_field_xz").contains("position.xz * morphology.x - wind_offset"),
            "the displacement must be SUBTRACTED from the looked-up position, or the \
             pattern moves upwind (#4729)"
        );
        // Every lookup that carries the wind goes through the one coordinate,
        // so the weather map, the base shape and the erosion travel together.
        for function in [
            "CloudColumn cloud_column_coverage",
            "float cloud_base_shape",
            "float cloud_density",
        ] {
            let src = body(function);
            assert!(
                src.contains("cloud_field_xz(position, wind_offset, morphology)"),
                "`{function}` must look up through `cloud_field_xz`"
            );
            assert!(
                !src.contains("+ wind_offset") && !src.contains("wind_offset *"),
                "`{function}` applies the wind on its own again"
            );
        }
        // Shape change rises through the deck and never slides across it, and
        // the weather map that places the clouds does not take it at all.
        assert!(!body("CloudColumn cloud_column_coverage").contains("evolution"));
        assert!(body("float cloud_base_shape").contains("(position.y - evolution)"));
        assert!(body("float cloud_density").contains("(position.y - 3.0 * evolution)"));
        assert!(
            !clouds.contains("0.00008") && !clouds.contains("0.0009"),
            "the noise frequencies must come from shader_constants.glsl, so the \
             erosion's frequency ratio to the base cannot drift"
        );
    }

    /// W3.15 (light & shadow campaign) — the SH sky-ambient fallback is
    /// deliberately unoccluded (nine SH coefficients cannot carry local
    /// visibility), so the occlusion duty lives on the CONSUMERS. Pin both
    /// diffuse sites' gates: the primary fragment ambient must keep
    /// multiplying by `combinedAO`, and the blade ambient by the §12.1
    /// `skyVisibility` term. The `exteriorSkyRadianceOr` miss sites have no
    /// gate BY DESIGN (an escaped ray genuinely sees sky) — if a new
    /// DIFFUSE consumer of `exteriorSkyDiffuseOr` appears, it must gate on
    /// an occlusion term or extend this pin.
    #[test]
    fn sky_visibility_pin() {
        let triangle = include_str!("../../shaders/triangle.frag");
        let blades = include_str!("../../shaders/groundcover_blade.frag");
        let bindings = include_str!("../../shaders/include/bindings.glsl");
        assert!(
            bindings.contains("vec3 exteriorSkyDiffuseOr(vec3 normal, vec3 fallback)"),
            "the SH diffuse accessor signature moved — re-check the consumers below"
        );
        let gate = "exteriorSkyDiffuseOr(N, vec3(0.0)) * primaryDiffuseWeight;";
        let pos = triangle
            .find(gate)
            .expect("triangle.frag's SH diffuse consumer moved");
        let tail = &triangle[pos..pos + 220];
        assert!(
            tail.contains("* combinedAO"),
            "triangle.frag's SH sky-diffuse ambient must stay multiplied by \
             combinedAO — the SH fallback is unoccluded by construction and \
             enclosed exterior geometry reads unoccluded sky without this \
             gate (skyal.md §Diffuse exterior illumination, W3.15)"
        );
        let bpos = blades
            .find("exteriorSkyDiffuseOr(N, sceneFlags.yzw)")
            .expect("groundcover_blade.frag's SH ambient consumer moved");
        let btail = &blades[bpos..bpos + 120];
        assert!(
            btail.contains("skyVisibility"),
            "the blade SH ambient must stay gated by §12.1's skyVisibility — \
             without it a dense sward's base glows with unoccluded sky"
        );
    }

    /// `sky.glsl` owns the set-1 bindless array (it is the only thing in
    /// either consumer that samples it). Two declarations of one binding in
    /// the same stage is a compile error, so a consumer that re-declares it
    /// breaks the build — but only for whoever includes both, which may not
    /// be the person who added the line.
    #[test]
    fn the_bindless_array_is_declared_once_by_the_include() {
        assert!(
            SKY_GLSL.contains("layout(set = 1, binding = 0) uniform sampler2D textures[];"),
            "include/sky.glsl must declare the bindless texture array it samples",
        );
        assert!(
            !COMPOSITE.contains("uniform sampler2D textures[]"),
            "composite.frag must not re-declare the set-1 bindless array — \
             include/sky.glsl owns it",
        );
    }

    /// Host mirror of `sky.glsl`'s `sky_erfcx`, line for line.
    fn erfcx(x: f64) -> f64 {
        if x < 2.0 {
            let t = 1.0 / (1.0 + 0.3275911 * x);
            return t * (0.254829592 + t * (-0.284496736 + t * (1.421413741
                + t * (-1.453152027 + t * 1.061405429))));
        }
        let mut f = x + 3.0 / x;
        for k in [2.5, 2.0, 1.5, 1.0, 0.5] {
            f = x + k / f;
        }
        0.5641895835477563 / f
    }

    /// Host mirror of `sky.glsl`'s `sky_air_column`.
    fn air_column(mu: f64, distance: f64, scale_height: f64) -> f64 {
        let r = crate::shader_constants::CLOUD_PLANET_RADIUS as f64;
        let x0 = mu.max(0.0) * (r / (2.0 * scale_height)).sqrt();
        let mut column = erfcx(x0);
        if distance >= 0.0 {
            let x1 = x0 + distance / (2.0 * r * scale_height).sqrt();
            column -= ((x0 - x1) * (x0 + x1)).exp() * erfcx(x1);
        }
        (std::f64::consts::FRAC_PI_2 * r * scale_height).sqrt() * column.max(0.0)
    }

    /// The aerial perspective's air column (`sky.glsl` `sky_air_column`) is
    /// the Chapman integral in closed form. Checked against a direct
    /// numerical integral of `exp(-z / H)` through the TRUE sphere — not the
    /// second-order altitude the closed form assumes — for both atmosphere
    /// constituents, from the zenith to the horizon, out to each cloud
    /// layer and to space. And `erfcx` against its own integral definition
    /// `2/sqrt(pi) * int_0^inf exp(-u^2 - 2 x u) du`, independent of the
    /// polynomial and continued fraction it is built from.
    #[test]
    fn chapman_column_matches_numerical_integration() {
        use crate::shader_constants::{
            ATMOSPHERE_MIE_SCALE_HEIGHT, ATMOSPHERE_RAYLEIGH_SCALE_HEIGHT, CLOUD_LAYER_BOTTOM,
            CLOUD_LAYER_TOP, CLOUD_PLANET_RADIUS, CLOUD_UPPER_PLANE_ALTITUDE,
        };
        // The mirror above must be the shader's formula, not a paraphrase.
        for term in [
            "float t = 1.0 / (1.0 + 0.3275911 * x);",
            "f = x + 0.5 / f;",
            "float x0 = max(mu, 0.0) * sqrt(R / (2.0 * scale_height));",
            "float x1 = x0 + distance / sqrt(2.0 * R * scale_height);",
            "column -= exp((x0 - x1) * (x0 + x1)) * sky_erfcx(x1);",
        ] {
            assert!(SKY_GLSL.contains(term), "sky.glsl's air column lost `{term}`");
        }

        let integrate = |f: &dyn Fn(f64) -> f64, end: f64, steps: usize| -> f64 {
            let h = end / steps as f64;
            (0..steps).map(|i| f((i as f64 + 0.5) * h) * h).sum()
        };
        for x in [0.0, 0.3, 1.0, 1.9, 2.1, 4.0, 12.0, 45.0] {
            let reference = std::f64::consts::FRAC_2_SQRT_PI
                * integrate(&|u| (-u * u - 2.0 * x * u).exp(), 8.0, 400_000);
            let relative = (erfcx(x) - reference).abs() / reference;
            assert!(relative < 5.0e-5, "erfcx({x}) off by {relative:.2e}");
        }

        let r = CLOUD_PLANET_RADIUS as f64;
        for scale_height in [ATMOSPHERE_RAYLEIGH_SCALE_HEIGHT, ATMOSPHERE_MIE_SCALE_HEIGHT] {
            let h = scale_height as f64;
            for mu in [1.0, 0.5, 0.2, 0.1, 0.05, 0.02, 0.005, 0.0] {
                let density = |s: f64| {
                    let altitude = (r * r + s * s + 2.0 * r * s * mu).sqrt() - r;
                    (-altitude / h).exp()
                };
                for altitude in [CLOUD_LAYER_BOTTOM, CLOUD_LAYER_TOP, CLOUD_UPPER_PLANE_ALTITUDE] {
                    let a = altitude as f64;
                    let b = r * mu;
                    let distance = -b + (b * b + 2.0 * r * a + a * a).sqrt();
                    let reference = integrate(&density, distance, 200_000);
                    let relative = (air_column(mu, distance, h) - reference).abs() / reference;
                    assert!(
                        relative < 1.0e-3,
                        "column to {a} m at mu {mu}, H {h}: off by {relative:.2e}"
                    );
                }
                // To space: far enough that the remaining air is negligible.
                let reference = integrate(&density, 2.0e6, 400_000);
                let relative = (air_column(mu, -1.0, h) - reference).abs() / reference;
                assert!(relative < 2.0e-3, "column to space at mu {mu}, H {h}: {relative:.2e}");
            }
        }
    }

    /// VLM-AP-002 — distant geometry fades through the same air function the clouds' aerial perspective
    /// uses (`sky_air_terms`), toward the same clear-sky colour (`sky_clear_radiance`), so the haze in front
    /// of a mountain and in front of a cloud at one distance match.
    #[test]
    fn analytic_tail_uses_the_sky_air_terms() {
        assert!(COMPOSITE.contains("sky_air_terms("), "composite.frag must fade geometry through sky_air_terms");
        assert!(COMPOSITE.contains("sky_clear_radiance("), "composite.frag must fade toward the clear sky");
        assert!(
            SKY_GLSL.matches("sky_air_terms(").count() >= 3,
            "sky.glsl keeps defining and using the one air function (definition, cloud fade, upper plane)"
        );
        // The clouds' haze colour is the very function the geometry fades toward, not a copy.
        assert!(
            SKY_GLSL.contains("vec3 clear_sky = sky;") && SKY_GLSL.contains("sky_clear_radiance(dome, dir)"),
            "sky_radiance must take its clear sky from sky_clear_radiance"
        );
    }

    /// VLM-HF-007 — the analytic tail's height term clamps at the reference height exactly as the froxel
    /// inject's `proceduralDensityScale` does, and the host passes the tail the grid's mean noise factor:
    /// without either, the same ray changes appearance with the grid's reach.
    #[test]
    fn the_analytic_tail_and_the_grid_share_one_height_profile() {
        let inject = include_str!("../../shaders/volumetrics_inject.comp");
        assert!(
            inject.contains("max(worldPos.y - refHeight, 0.0)"),
            "the grid's height term clamps at the reference height; the tail's integral must follow"
        );
        assert!(
            COMPOSITE.contains("exp(-max(aboveStart, 0.0)")
                && COMPOSITE.contains("crossing")
                && COMPOSITE.contains("expRunOpticalDepth("),
            "heightFogOpticalDepth must integrate the clamped profile piecewise"
        );
        // #6828 — the overflowing forms must not return: an exponential run is
        // `(sigmaStart - sigmaEnd) / slope` from the two end densities, never
        // `sigmaStart * (1 - exp(-slope * length)) / slope` (exp(+r) overflows
        // fp32 near r = 88.7) and never a `min(.., 80.0)`-clamped sigmaStart.
        assert!(
            COMPOSITE.contains("(sigmaStart - sigmaEnd) / slope"),
            "expRunOpticalDepth must use the end-density form"
        );
        assert!(
            !COMPOSITE.contains("(1.0 - exp(-slope * length))")
                && !COMPOSITE.contains("min(aboveStart / safeScale, 80.0)"),
            "the overflowing exp(+r) form of the descending segment is back (#6828)"
        );
        let frame_params = include_str!("context/frame_params.rs");
        assert!(
            frame_params.contains("fog_mean_density_scale(fog_coverage)"),
            "the tail's coefficient must carry the grid's mean density factor"
        );
    }
}
