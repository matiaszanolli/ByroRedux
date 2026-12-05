// Point/spot attenuation, shadowable light radiance, one-bounce GI irradiance
//
// NON-STANDALONE shader fragment. Included by triangle.frag in dependency
// order via GL_GOOGLE_include_directive; it references symbols (structs,
// SSBO/UBO bindings, helper functions, constants) defined in shader_constants.glsl
// and in earlier includes. Do not compile on its own.

#include "include/groundcover_light.glsl"
#include "include/interior_sky.glsl"

// ── EXAL ground cover §12.5, the terrain receiver (#4057) ───────────
//
// Grass shadowing the ground is the half of §12.5 anyone notices, and it
// attaches here rather than at each of `triangle.frag`'s five
// `shadowableLightRadiance` call sites because this function has the one
// exit every direct-light path leaves through. Splitting it across those
// sites would put the ReSTIR estimator's shadowed subtraction out of step
// with its unshadowed accumulation, which the #1369 invariant forbids —
// pass 1 and pass 2 have to evaluate the identical expression.
//
// Globals rather than parameters because this function already takes 17 of
// them and only one caller in one shader ever sets these. Zero canopy height
// is the neutral state, which is what every non-terrain fragment, every other
// shader including lighting.glsl, and every frame before a ground-cover
// palette resolves leaves them at.
float gGcCanopyHeight = 0.0;   // world units of sward over the fragment
float gGcDGround = 0.0;        // §3's intrinsic density, never `d_draw`

// ── Point / spot distance attenuation (REND-#1451) ──────────────────
//
// Two-term model mirroring the OpenMW / Bethesda light lineage
// (`1/(c + l·d + q·d²) × (1 − quickstep(d/r − 1))`, see
// reference/openmw/files/shaders/lib/light/lighting_util.glsl): a
// PHYSICAL near-zone falloff keyed to the AUTHORED radius, MULTIPLIED
// by a soft CULL window that fades the residual tail full→zero from
// the authored radius out to the cull radius `R`.
//
// `R` is `lights[i].position_radius.w` — the cull radius the CPU
// uploads as `authored × LIGHT_RANGE_EXTENSION` (cluster culling in
// cluster_cull.comp depends on `.w` carrying that, so it stays the
// cull radius and the authored radius is recovered here as
// `knee = kneeFrac × R`).
//
//   kneeFrac = dofParams.z, runtime-tunable for the REND-#1451
//   controlled bench (0 → default 0.5 ⇒ authored radius at half the
//   cull radius, the LIGHT_RANGE_EXTENSION = 2.0 geometry). Lower
//   kneeFrac ⇒ light is dimmer at the authored radius.
//
// The pre-fix formula used ONLY the cull window as the entire
// attenuation, stretched to `R`, so it read 75% at the authored
// radius (`d = R/2`) — the bright near-zone ring (Lonesome Road /
// Ulysses Temple). DBG_LEGACY_LIGHT_ATTEN restores it so both models
// can be A/B'd live in one session.
//
// MUST be called from BOTH the pass-1 reservoir loop in main() AND
// shadowableLightRadiance() so the WRS unshadowed accumulation cancels
// bit-for-bit against the shadowed subtraction (#1369). Spot lights
// call this for the distance term, then multiply the cone factor.
float pointSpotAtten(
    float dist,
    float R,
    float shape,
    float sourceRadius,
    float encodedModel,
    uint dbgFlags
) {
    uint model = uint(clamp(floor(encodedModel + 0.5),
        float(ATTENUATION_MODEL_LEGACY_SOFT_RANGE),
        float(ATTENUATION_MODEL_INVERSE_SQUARE)));
    if (model == ATTENUATION_MODEL_INVERSE_SQUARE) {
        float distanceMeters = dist / WORLD_UNITS_PER_METER;
        float sourceMeters = max(sourceRadius / WORLD_UNITS_PER_METER, 0.001);
        float inverseSquare = 1.0 / max(
            distanceMeters * distanceMeters,
            sourceMeters * sourceMeters
        );
        // `R` is the CULL radius. Recover the authored range through the
        // shared LEGACY_LIGHT_CULL_RANGE_MULTIPLIER rather than a bare
        // `0.5` literal, so retuning the multiplier CPU-side cannot leave
        // the shader silently normalizing against the old geometry (#3575
        // follow-up). `max(.., sourceRadius)` mirrors
        // `Emitter::distance_attenuation`'s `range.max(source_radius)`.
        float authoredRange = max(R / LEGACY_LIGHT_CULL_RANGE_MULTIPLIER, sourceRadius);
        float cullWindow = 1.0 - smoothstep(authoredRange, max(R, authoredRange + 1.0), dist);
        return inverseSquare * cullWindow;
    }
    if ((dbgFlags & DBG_LEGACY_LIGHT_ATTEN) != 0u) {
        float ratio = dist / max(R, 1.0);
        float window = clamp(1.0 - ratio * ratio, 0.0, 1.0);
        return pow(window, shape);
    }
    // Default knee = the authored range recovered from the cull radius.
    // `dofParams.z` stays a deliberate REND-#1451 bench override; the
    // DEFAULT is derived from LEGACY_LIGHT_CULL_RANGE_MULTIPLIER so a
    // debug tunable is not the only thing that knows the upload geometry.
    // `max(.., sourceRadius)` matches both the inverse-square arm above and
    // `Emitter::distance_attenuation`'s `range.max(source_radius)` — the
    // legacy arm was the one place the three disagreed.
    float kneeFrac = (dofParams.z > 0.0001)
        ? dofParams.z
        : (1.0 / LEGACY_LIGHT_CULL_RANGE_MULTIPLIER);
    float knee = max(max(R * kneeFrac, sourceRadius), 1.0);
    float dn = dist / knee;
    // Smooth, bounded near-zone falloff: 1.0 at the source, decaying
    // with the per-light `shape` (falloff_exponent). shape 1 → 50% at
    // the authored radius, ~2.3 → ~30%. Never reaches 0 by itself —
    // the cull window below does the zeroing.
    float phys = 1.0 / (1.0 + shape * dn * dn);
    // Anti-pop-in cull: full at the authored radius, zero at R, C¹ at
    // both ends (smoothstep) so there is no visible circular shoulder
    // on floors (the pre-window-era regression, commit 78632a6).
    float wcull = 1.0 - smoothstep(knee, max(R, knee + 1.0), dist);
    return phys * wcull;
}

vec3 bethesdaDiffuseLightFactor(
    GpuMaterial mat, vec3 lightingMask, float rawNdotL, float horizon)
{
    // #5191 — the front core carries the geometric-horizon clamp: with the
    // light behind the surface plane (Ng·L <= 0) a positive N·L can only
    // come from the shading normal tilting past the plane, and pre-#5018
    // the viewer-side shadow origin zeroed exactly that band (the ray
    // self-hit). The wrap excess past the terminator is transmission-class
    // (#5192) and stays unclamped.
    float front = max(rawNdotL, 0.0) * horizon;
    if ((mat.materialFlags & MAT_FLAG_SOFT_LIGHTING) == 0u) {
        return vec3(front);
    }

    // Skyrim calls the wrap width lightingEffect1; FO4/BGSM calls it
    // subsurfaceRolloff. Prefer the format-specific non-zero value and keep
    // the authored slot-2 mask independent per colour channel.
    float width = mat.subsurfaceRolloff > 0.0
        ? mat.subsurfaceRolloff : mat.lightingEffect1;
    width = clamp(width, 0.0, 4.0);
    float wrapped = max((rawNdotL + width) / (1.0 + width), 0.0);
    return mix(vec3(front), vec3(wrapped), clamp(lightingMask, 0.0, 1.0));
}

float bethesdaRimFactor(GpuMaterial mat, float NdotV, float frontNdotL) {
    if ((mat.materialFlags & MAT_FLAG_RIM_LIGHTING) == 0u) return 0.0;
    // Skyrim carries the rim exponent in lightingEffect2 (parse_skyrim hard-
    // sets rimlightPower to 0.0 by design); FO4/BGSM carries it in
    // rimlightPower. Zero in BOTH lanes is the "nothing authored" state every
    // no-value default site installs, not an authored exponent of zero — and
    // the flag is already set, so the feature is on. Falling through to the
    // clamp FLOOR there made no-value the BROADEST possible rim (weight 0.56
    // head-on at NdotV 0.9), added across the whole surface instead of at its
    // silhouette. Substitute nif.xml's declared `Lighting Effect 2` default of
    // 2.0 instead — the same treatment bethesdaBackFactor already gives its own
    // no-value case, and the same correction #2589 applied to the sibling
    // grayscale-to-palette / Fresnel fields (#3448).
    float authored = mat.rimlightPower > 0.0
        ? mat.rimlightPower : mat.lightingEffect2;
    float exponent = authored > 0.0 ? authored : FRESNEL_RIM_DEFAULT_EXPONENT;
    exponent = clamp(exponent, FRESNEL_POWER_MIN, FRESNEL_POWER_MAX);
    return pow(clamp(1.0 - NdotV, 0.0, 1.0), exponent) * frontNdotL;
}

float bethesdaBackFactor(GpuMaterial mat, float rawNdotL) {
    if ((mat.materialFlags & MAT_FLAG_BACK_LIGHTING) == 0u) return 0.0;
    // Skyrim's slot-7 back-light map has no separate strength scalar. FO4's
    // BGSM lane does; zero there therefore means the Skyrim unit-strength
    // convention rather than disabling a feature whose flag is already set.
    float strength = mat.backlightPower > 0.0 ? mat.backlightPower : 1.0;
    return max(-rawNdotL, 0.0) * clamp(strength, 0.0, 4.0);
}

// Direct Cook-Torrance contribution of cluster light `i` at this
// fragment — exactly the `brdfResult * unshadowedRadiance` the WRS
// streaming pass accumulates and the shadow pass subtracts on a hit.
// Factored out of the pass-1 loop (#1369) so pass 2 recomputes this
// from the light index instead of caching a vec3 per reservoir. That
// retires the `resRadiance[NUM_RESERVOIRS]` array (192 B/thread of
// local storage at 16 reservoirs), the dominant per-thread footprint
// suppressing WRS occupancy. The body is copied verbatim from the
// pass-1 attenuation + BRDF so both call sites evaluate the identical
// expression and the unshadowed accumulation cancels bit-for-bit
// against the shadowed subtraction. Assumes a point/spot/directional
// light that already cleared the contribution gate.
//
// #5192 — the return value is the REFLECTION-class half only (diffuse
// front core, specular, rim, front-side wrap). The TRANSMISSION-class
// half (wrap excess / back-light / translucency — non-zero only where
// rawNdotL < 0) leaves through `transmissionRadiance`; consumers that
// apply traced shadow visibility multiply the reflection half by the
// shared visibility and the transmission half by
// `traceLightTransmittanceSkippingInstance` — a trace that skips the
// receiver's own instance, since the light-side shadow-ray origin sits
// inside a closed body for exactly these lobes (#5249; the brief
// #5192 interlude left the half unshadowed, which re-opened #4946's
// wall-bleed for every light). The full unshadowed radiance is
// `return + transmissionRadiance`.
vec3 shadowableLightRadiance(
    uint i, vec3 N, vec3 NG, vec3 V, float NdotV, vec3 F0,
    vec3 albedo, vec3 lightingMask, vec3 backLightingMap,
    float roughness, float aaRoughness, float metalness,
    float specStrength, vec3 specColor,
    GpuMaterial mat, vec4 fragTangent, vec3 fragWorldPos, uint dbgFlags,
    out vec3 transmissionRadiance)
{
    vec3 lightPos = lights[i].position_radius.xyz;
    float radius = lights[i].position_radius.w;
    vec3 lightColor = lights[i].color_type.rgb;
    float lightType = lights[i].color_type.w;
    float falloffShape = lights[i].params.x;

    vec3 L;
    float dist;
    float atten;
    if (lightType < 0.5) {
        // Point light.
        vec3 toLight = lightPos - fragWorldPos;
        dist = length(toLight);
        L = toLight / max(dist, 0.001);
        atten = pointSpotAtten(
            dist, radius, falloffShape, lights[i].params.y, lights[i].params.w, dbgFlags);
    } else if (lightType < 1.5) {
        // Spot light.
        vec3 toLight = lightPos - fragWorldPos;
        dist = length(toLight);
        L = toLight / max(dist, 0.001);
        vec3 spotDir = normalize(lights[i].direction_angle.xyz);
        float spotAngle = lights[i].direction_angle.w;
        atten = pointSpotAtten(
            dist, radius, falloffShape, lights[i].params.y, lights[i].params.w, dbgFlags);
        float spotFactor = dot(-L, spotDir);
        // #2205 — guard against a degenerate near-zero authored outer
        // angle (cos ≈ 1.0), matching giLightSample's guard below now
        // that spot lights are actually reachable instead of silently
        // downgraded to point lights.
        atten *= clamp((spotFactor - spotAngle) / max(1.0 - spotAngle, 1e-4), 0.0, 1.0);
    } else {
        // Directional light. Its upload is the sun above the clouds; the
        // cloud-shadow map carries what the clouds take out (SKYAL).
        L = normalize(lights[i].direction_angle.xyz);
        dist = DIRECTIONAL_SHADOW_TRACE_DISTANCE;
        atten = exteriorCloudSunTransmittance(fragWorldPos, L);
    }

    float rawNdotL = dot(N, L);
    float NdotL = max(rawNdotL, 0.0);

    // #5191 (REN-D2-2026-10-03-01) — geometric-horizon clamp. `NG` is the
    // viewer-oriented dFdx/dFdy triangle plane; its side relative to `L`
    // is the side the post-#5018 direction-aware ray origin starts from.
    // The FRONT lobes (diffuse core, specular, rim) must not receive light
    // from behind their own plane: pre-#5018 the viewer-side origin made
    // the shadow ray self-hit and zeroed exactly this band, which acted as
    // a de facto horizon clamp, and post-#5018 open or two-sided geometry
    // (nothing behind within the light's reach) lets the ray through to
    // the light. Clamp them explicitly. The BACK lobes (the soft-light
    // wrap excess below, back-light, translucency — non-zero only where
    // rawNdotL < 0) are #5018's reason for the light-side origin and stay
    // unclamped; their closed-mesh self-occlusion is #5192's separate
    // visibility-convention decision.
    float gNdotL = dot(NG, L);
    float horizon = step(0.0, gNdotL);
    // #5192 (REN-D10-2026-10-03-02) — RESOLVED as a per-lobe visibility
    // convention: this function splits its result into a reflection-class
    // part (returned) and a transmission-class part (`transmissionRadiance`
    // out param). Consumers multiply the reflection part by the shared
    // traced visibility; the transmission part takes its own trace with
    // the fragment's instance skipped (#5249 took the alternative this
    // comment originally deferred). Pre-fix, the post-#5018 light-side
    // origin started the shared shadow ray just inside a closed body and
    // the far wall committed as opaque, zeroing exactly these lobes inside
    // shadowFade while `mix(1, V, shadowFade)` handed them back unshadowed
    // past it — the authored soft terminator and back-lit SSS blinked on
    // at 12 000 BU. #5192 first left the half unshadowed wholesale, which
    // restored the lobes but re-opened #4946's leak-through-walls symptom
    // for every light, the sun and XCLL directional included.

    vec3 H = normalize(V + L);
    float NdotH = max(dot(N, H), 0.0);
    float HdotV = max(dot(H, V), 0.0);

    // `aaRoughness` arrives precomputed (#3983). It used to be derived here
    // from `dFdx(N)`/`dFdy(N)`, but every call site reaches this function
    // through per-invocation-divergent control flow — past the cluster loop's
    // `contribution < 0.001` continue, the ReSTIR temporal and spatial reuse
    // gates, the selected-light block, and the legacy-WRS ray-query test —
    // and GLSL/SPIR-V leave derivative results undefined in non-uniform
    // control flow. Same class #3622 fixed in `parallaxDisplaceUV`. Both
    // inputs are also branch-invariant, so a 16-light cluster was running the
    // dFdx+dFdy+clamp+two-sqrt chain sixteen times for sixteen identical
    // values. `roughness` stays a separate parameter: `disneyDiffuseSplit`
    // below deliberately uses the unfiltered value.
    float D;
    bool anisoUsable = false;
    if (mat.anisotropic > 0.0
        && dot(fragTangent.xyz, fragTangent.xyz) > 1e-4)
    {
        vec3 T = normalize(fragTangent.xyz);
        // #3984 — guard the POST-projection length, like the three sibling
        // TBN builders already do (`perturbNormal`, `parallaxDisplaceUV`,
        // `getRayHitTangentFrame`). The gate above proves only that the RAW
        // tangent is non-zero; when T is parallel to N the Gram-Schmidt
        // projection IS the zero vector and `normalize()` on it is 0/0 → NaN.
        // `N` here is the normal-mapped shading normal (or `glassViewNormal`),
        // not the geometric normal, so a strongly-perturbing normal map is
        // enough to rotate N onto the authored tangent — which is the exact
        // reasoning behind `perturbNormal`'s own guard (#2815). A NaN escaping
        // here does not stay local: this function is the shared BRDF for the
        // pass-1 accumulation, the ReSTIR pHat score and the legacy shadow
        // subtraction, so it poisons the reservoir (which spatial reuse then
        // spreads to neighbours) and the EMA history, which `mix()` can never
        // clear. Fall back to the isotropic lobe: with no tangent left there
        // is no anisotropy to orient.
        vec3 Tproj = T - dot(T, N) * N;
        anisoUsable = dot(Tproj, Tproj) >= 1e-8;
        if (anisoUsable) {
            T = normalize(Tproj);
            // Clamp the interpolated handedness to ±1 (REN-D19-04 / #2512) —
            // the per-vertex ±1 guarantee doesn't survive interpolation across
            // a mixed-sign (UV-fold) triangle, and a raw fractional multiply
            // here shortens B and skews the anisotropic lobe orientation.
            float tangentSign = fragTangent.w < 0.0 ? -1.0 : 1.0;
            vec3 B = normalize(cross(N, T)) * tangentSign;
            float HdotX = dot(H, T);
            float HdotY = dot(H, B);
            float ax;
            float ay;
            deriveAxAy(aaRoughness, mat.anisotropic, ax, ay);
            D = distributionGGXAniso(NdotH, HdotX, HdotY, ax, ay);
        }
    }
    if (!anisoUsable) {
        D = distributionGGX(NdotH, aaRoughness);
    }
    float G = geometrySmith(NdotV, NdotL, aaRoughness);
    vec3 F = fresnelSchlickPower(HdotV, F0, mat.fresnelPower);

    vec3 kD = (1.0 - F) * (1.0 - metalness);
    // M-LIGHT RLT-IBL-011 — the specular lobe in the primary diffuse lobe's
    // convention. `diffuseBrdf` below is the legacy non-/PI Lambert, so a
    // physically normalised D·G·F / (4·NdotV·NdotL) sat a factor of PI below
    // it: against the reference's PI-scaled emitters every point- and
    // sun-light highlight read 1/PI. Environment specular keeps physical
    // units (it never meets `diffuseBrdf`), as `pathHitEmitterBsdf` does for
    // the path's specular lobe (RLT-GI-011).
    vec3 specular = PI * (D * G * F) / max(4.0 * NdotV * NdotL, 0.01);
    // Multi-scatter energy compensation (Fdez-Agüera / Filament). Restores
    // the energy the single-scatter D·G·F lobe loses to microfacet masking
    // as roughness rises — rough conductors stop darkening. Computed inside
    // this shared function so BOTH WRS passes (pass-1 accumulate, pass-2
    // shadowed subtract) evaluate the identical expression and the
    // unshadowed accumulation still cancels bit-for-bit (#1369 invariant).
    // No-op at low roughness, so it cannot affect the reflection gate.
    if ((dbgFlags & DBG_DISABLE_MULTISCATTER) == 0u) {
        specular *= multiScatterEnergyCompensation(F0, NdotV, aaRoughness);
    }
    // M-LIGHT RLT-GI-010 — a reference-rung material is purely Lambertian:
    // no GGX lobe and no (1 - F) weight, so it matches the external
    // renderer's plain diffuse BSDF exactly.
    bool lambertianReference = (mat.materialFlags & MAT_FLAG_LAMBERTIAN_REFERENCE) != 0u;
    if (lambertianReference) {
        kD = vec3(1.0 - metalness);
        specular = vec3(0.0);
    }
    vec3 unshadowedRadiance = lightColor * atten;
    // §12.5 — the canopy the light crossed before it reached this fragment.
    // Directional only: the sun is what a metre of grass measurably
    // attenuates, and a point light standing inside the sward is not
    // travelling through the slab the way this closed form assumes.
    //
    // `L.y` is the cosine of the light's angle from vertical, so a low sun
    // traverses more canopy and its shadow deepens and lengthens on its own —
    // the behaviour that reads as a real shadow, out of a closed form with no
    // BLAS, no TLAS entry and no ray budget.
    if (lightType >= 1.5 && gGcCanopyHeight > 0.0) {
        unshadowedRadiance *=
            byroGcCanopyTransmittance(gGcDGround, gGcCanopyHeight, L.y);
    }
    vec3 diffuseBrdf;
    if ((mat.materialFlags & MAT_FLAG_PBR_BSDF) != 0u && !lambertianReference) {
        float HdotL = max(dot(H, L), 0.0);
        DisneyDiffuseSplit dd = disneyDiffuseSplit(
            albedo, roughness, mat.subsurface, mat.sheen, mat.sheenTint,
            NdotL, NdotV, HdotL
        );
        // This path keeps the legacy non-/PI Lambert convention below.
        // Rescale the complete Disney lobe together so sheen retains the
        // authored weight relative to diffuse.
        diffuseBrdf = (dd.diffuse + dd.sheen) * PI * (1.0 - metalness);
    } else {
        // Canonical legacy non-/PI Lambert convention. Directional, point and
        // spot sources all arrive through this function; triangle.frag no
        // longer carries a duplicate synthetic no-light sun/BRDF arm.
        diffuseBrdf = kD * albedo;
    }
    vec3 diffuseFactor = bethesdaDiffuseLightFactor(mat, lightingMask, rawNdotL, horizon);
    // #5192 — per-lobe split. The transmission-class part of the response
    // is, by construction, non-zero ONLY where rawNdotL < 0 (light behind
    // the shading plane): the wrap excess (there `front` is 0, so
    // `diffuseFactor` itself IS the wrapped transmission), the back-light
    // lobe and the translucency lobe below. `backSide` gates exactly that
    // half-space, so the reflection part keeps the front-side wrap
    // (`rawNdotL >= 0`, ray starts outside the surface — no self-occlusion)
    // and `x - x` / `x - 0` keep it bit-identical to the unsplit value.
    float backSide = rawNdotL < 0.0 ? 1.0 : 0.0;
    vec3 diffuseTransmission = diffuseFactor * backSide;
    vec3 brdfReflection = diffuseBrdf * (diffuseFactor - diffuseTransmission)
        + specular * specStrength * specColor * NdotL * horizon;
    vec3 brdfTransmission = diffuseBrdf * diffuseTransmission;

    // Skyrim's soft/rim mask occupies translated slot 2; its back-light map
    // occupies slot 7. These are direct-light lobes, so evaluating them here
    // keeps ReSTIR selection, visibility, and the legacy shadow subtraction
    // byte-consistent with the ordinary diffuse/specular response.
    float rim = bethesdaRimFactor(mat, NdotV, NdotL * horizon);
    if (rim > 0.0) {
        brdfReflection += albedo * clamp(lightingMask, 0.0, 1.0)
            * rim * (1.0 - metalness);
    }
    float back = bethesdaBackFactor(mat, rawNdotL);
    if (back > 0.0) {
        brdfTransmission += albedo * max(backLightingMap, vec3(0.0))
            * back * (1.0 - metalness);
    }

    // #1147 Phase 2b — BGSM v>=8 subsurface translucency. A back-side
    // wraparound term so light leaks through thin translucent surfaces
    // (skin, leaves, paper, frost-rimed glass). Gated on
    // `MAT_FLAG_TRANSLUCENCY` so legacy content (every NIF without a v>=8
    // BGSM) gets exactly zero contribution. Bethesda-style "fake SSS":
    // back-light by inverted N·L, mixed with the authored subsurface colour.
    // #4946 — evaluated here, beside the Skyrim back-light lobe, so ReSTIR
    // pHat, the finalize and the legacy subtraction all see it. It used to
    // be added to `Lo` from the unshadowed radiance of every cluster light
    // (sun included), leaking through walls and terrain shadow. #5192 — it
    // lands in the TRANSMISSION half of the split (non-zero only where
    // rawNdotL < 0), whose consumers shadow it with the own-instance-
    // skipping trace (#5249) instead of the self-occluding light-side ray.
    if ((mat.materialFlags & MAT_FLAG_TRANSLUCENCY) != 0u) {
        // Peaks at the anti-light direction: the back side.
        float backDotL = max(-rawNdotL, 0.0);
        // Optional turbulence — cheap sinusoidal proxy so SSS doesn't look
        // like a uniform back-light (no extra sample).
        float turb = mat.translucencyTurbulence;
        float turbMod = 1.0 + turb * 0.5
            * sin(NdotV * 11.0 + fragWorldPos.x * 0.013);
        // Thick-object (skin, wax): diffuse, less view-dependent transmission.
        // Thin sheet (leaf, paper): spikes near the silhouette, falls off fast.
        float thicknessShape =
            ((mat.materialFlags & MAT_FLAG_TRANSLUCENCY_THICK_OBJECT) != 0u)
                ? backDotL
                : pow(backDotL, 4.0);
        // Mix-albedo tints the authored subsurface RGB by the surface albedo
        // (skin-like); otherwise the subsurface RGB is used raw (foliage).
        vec3 subsurfaceCol = vec3(
            mat.translucencySubsurfaceR,
            mat.translucencySubsurfaceG,
            mat.translucencySubsurfaceB
        );
        vec3 sssTint =
            ((mat.materialFlags & MAT_FLAG_TRANSLUCENCY_MIX_ALBEDO) != 0u)
                ? subsurfaceCol * albedo
                : subsurfaceCol;
        brdfTransmission += sssTint
            * mat.translucencyTransmissiveScale
            * thicknessShape
            * turbMod;
    }
    transmissionRadiance = brdfTransmission * unshadowedRadiance;
    return brdfReflection * unshadowedRadiance;
}

// Per-emitter visibility mask shared by direct, reflected and GI paths.
vec3 traceLightTransmittance(
    uint lightIndex,
    vec3 origin,
    vec3 direction,
    float maxDist
) {
    uint visibilityMask = decodeVisibilityMask(lights[lightIndex].params.z);
    if (!visibilityMaskNeedsTrace(lights[lightIndex].params.z)) return vec3(1.0);
    return traceShadowTransmittance(
        origin,
        direction,
        maxDist,
        lights[lightIndex].params.y,
        visibilityMask
    );
}

vec3 traceLightTransmittanceDetailed(
    uint lightIndex,
    vec3 origin,
    vec3 direction,
    float maxDist,
    out uint visibilityMask,
    out uint committedInstance,
    out float committedDistance
) {
    visibilityMask = decodeVisibilityMask(lights[lightIndex].params.z);
    committedInstance = 0xFFFFFFFFu;
    committedDistance = uintBitsToFloat(0x7F800000u);
    if (!visibilityMaskNeedsTrace(lights[lightIndex].params.z)) return vec3(1.0);
    return traceShadowTransmittanceDetailed(
        origin,
        direction,
        maxDist,
        lights[lightIndex].params.y,
        visibilityMask,
        committedInstance,
        committedDistance
    );
}

// #5249 — the transmission lobes' own visibility: `traceShadowTransmittance`
// above with the receiver's own instance skipped. See the transport's
// doc comment for why the light-side origin makes the shared trace
// self-occlude exactly these lobes inside a closed mesh.
vec3 traceLightTransmittanceSkippingInstance(
    uint lightIndex,
    vec3 origin,
    vec3 direction,
    float maxDist,
    int skipInstance
) {
    uint visibilityMask = decodeVisibilityMask(lights[lightIndex].params.z);
    if (!visibilityMaskNeedsTrace(lights[lightIndex].params.z)) return vec3(1.0);
    return traceShadowTransmittanceSkippingInstance(
        origin,
        direction,
        maxDist,
        lights[lightIndex].params.y,
        visibilityMask,
        skipInstance
    );
}

// ── Indirect-hit lighting ───────────────────────────────────────────

bool giLightSample(
    uint i, vec3 p, vec3 n, uint dbgFlags,
    out vec3 L, out float dist, out float contrib
) {
    float lightType = lights[i].color_type.w;
    float radius = lights[i].position_radius.w;
    float falloffShape = lights[i].params.x;
    float atten;
    if (lightType < 1.5) {
        vec3 toLight = lights[i].position_radius.xyz - p;
        dist = length(toLight);
        if (dist > radius) return false;
        L = toLight / max(dist, 1e-3);
        atten = pointSpotAtten(
            dist, radius, falloffShape, lights[i].params.y, lights[i].params.w, dbgFlags);
        if (lightType >= 0.5) {
            vec3 spotDir = normalize(lights[i].direction_angle.xyz);
            float spotAngle = lights[i].direction_angle.w;
            float spotFactor = dot(-L, spotDir);
            atten *= clamp(
                (spotFactor - spotAngle) / max(1.0 - spotAngle, 1e-4),
                0.0, 1.0);
        }
    } else {
        L = normalize(lights[i].direction_angle.xyz);
        dist = DIRECTIONAL_SHADOW_TRACE_DISTANCE;
        // The sun above the clouds, dimmed by them at the bounce point.
        atten = exteriorCloudSunTransmittance(p, L);
    }
    contrib = atten * max(dot(n, L), 0.0);
    return contrib >= 1.0e-4;
}

// Rotate `value` by the unit quaternion `q` (x, y, z, w) — the same form the
// composite applies to these aperture planes (`rotateByApertureQuaternion`).
vec3 rotateBySkyApertureQuaternion(vec3 value, vec4 q) {
    return value + 2.0 * cross(q.xyz, cross(q.xyz, value) + q.w * value);
}

// M-LIGHT RLT-IBL-006: does the ray from `origin` (render-origin relative)
// along `direction` cross one of the interior's sky openings?
bool pathCrossesSkyAperture(vec3 origin, vec3 direction) {
    uint count = min(skyApertureHeader.x, uint(MAX_COMPOSITE_SKY_APERTURES));
    for (uint i = 0u; i < count; ++i) {
        SkyAperturePlane aperture = skyApertures[i];
        vec3 localOrigin = rotateBySkyApertureQuaternion(origin - aperture.center.xyz, aperture.inverseRotation);
        vec3 localDir = rotateBySkyApertureQuaternion(direction, aperture.inverseRotation);
        if (abs(localDir.z) < 1.0e-5) continue;
        float t = -localOrigin.z / localDir.z;
        if (t <= 0.0) continue;
        vec2 hit = localOrigin.xy + localDir.xy * t;
        if (all(lessThanEqual(abs(hit), aperture.halfExtents.xy))) return true;
    }
    return false;
}

// Radiance seen by a bounded path that escapes the TLAS. Interiors retain
// their authored cell ambient; Skyrim DALC cells use the authored directional
// cube; exteriors blend horizon ambient into the sky zenith along the actual
// ray direction. The old path returned `sceneFlags.yzw * 0.5` everywhere,
// which made an upward sky ray and a downward horizon ray indistinguishable.
//
// #2472 — `sceneFlags.yzw` (XCLL cell ambient) is `sampleDalcCube`'s
// sibling everywhere else this shader treats them interchangeably (see
// the `ambientFallback` ternary in `triangle.frag`): both are authored
// irradiance. #2244 converted the DALC arm below to radiance (`* (1.0 /
// PI)`) but left the sky-mix and interior-fallback arms in irradiance
// units, so a Skyrim DALC cell's bounded-path escape came out ~π× dimmer
// than an otherwise-identical FO3/FNV/Oblivion XCLL cell. `skyTint` is
// already rendered sky radiance and is untouched by the conversion — see
// the RT-miss blends that consume it directly as radiance,
// `triangle.frag`'s `skyTint.xyz * 0.5 + sceneFlags.yzw * 0.5` and its
// `include/raytrace.glsl` `missCol` twin. (#3620: this used to cite a
// `skyColor = skyTint.rgb` "background write" in `triangle.frag`. That
// line is gone — #3323 rewrote it to `skyColor = exteriorSkyTint.rgb`,
// and it was never a background write but the glass window-portal escape,
// a branch whose own comment warns it must not be generalised. The units
// argument holds; the citation pointed at the one special case.)
//
// `origin` is the path's absolute world position (the GI path is traced from
// `fragWorldPos`); the aperture planes are render-origin relative, so the
// aperture test below takes `origin - renderOrigin.xyz` (#7268).
vec3 pathEnvironmentRadiance(vec3 origin, vec3 direction) {
    vec3 rayDir = normalize(direction);
    if (jitter.w > 0.5) {
        // SKYAL — an exterior path that escapes the TLAS escapes into the
        // actual sky, so sample the baked cubemap along the ray. The
        // horizon-ambient blend below it is kept as the fallback for when
        // the bake is absent (see `exteriorSkyTint.w`).
        //
        // The blend it replaces was a one-dimensional approximation of
        // exactly this: `smoothstep` on `rayDir.y` alone, lerping cell
        // ambient into a single zenith colour. It has no azimuthal
        // variation at all, so sky-lit indirect was identical toward the
        // sun and away from it, and no cloud ever cast its colour into a
        // bounce. The cubemap carries the same radiance the background is
        // painted with, already in radiance units (like `skyTint`, and
        // unlike the irradiance arms below it — see the #2472 note above,
        // whose unit argument applies unchanged).
        float skyWeight = smoothstep(-0.2, 0.8, rayDir.y);
        vec3 skyRadiance = exteriorSkyRadianceOr(rayDir, skyTint.xyz);
        // A live cube includes the horizon and lower hemisphere itself.
        // Keep the authored blend only as the unavailable-bake fallback.
        if (exteriorSkyTint.w > 0.5) return skyRadiance;
        return mix(sceneFlags.yzw * (1.0 / PI), skyRadiance, skyWeight);
    }
    // M-LIGHT RLT-IBL-006 — an interior that shows the sky: a path that leaves
    // the cell (Show Sky), or leaves it through a marked opening (bounded
    // apertures), sees the portal sky the cube is baked from, not the authored
    // ambient. The cube carries that portal palette in such interiors.
    if (exteriorSkyTint.w > 0.5 && interiorSkyShowsSky(interiorSky.x)
        && (!interiorSkyIsBounded(interiorSky.x) || pathCrossesSkyAperture(origin - renderOrigin.xyz, rayDir))) {
        return exteriorSkyRadianceOr(rayDir, exteriorSkyTint.rgb);
    }
    if (dalcFlags.x > 0.5) {
        // DALC stores directional irradiance; an escaping path needs
        // environment radiance before multiplying by its throughput.
        return sampleDalcCube(rayDir) * (1.0 / PI);
    }
    return sceneFlags.yzw * (1.0 / PI) * 0.5;
}

// M-LIGHT RLT-GI-011 — the BSDF an emitter's light meets at a path hit, in
// the primary lobe's convention: the primary surface shades emitters with
// the legacy non-/PI Lambert (`diffuseBrdf = kD * albedo` above), so the
// hit's diffuse lobe is scaled by PI to match; otherwise bounce light sat a
// factor of PI below the direct light it comes from. The specular lobe,
// hit emission and escaped environment radiance keep physical units.
vec3 pathHitEmitterBsdf(
    vec3 n, vec3 viewDir, vec3 L, GpuMaterial mat, vec3 baseColor,
    out float diffusePdf, out float specularPdf
) {
    vec3 specularLobe;
    vec3 diffuseLobe = evaluatePathBsdfLobes(
        n, viewDir, L, baseColor, mat.metalness, mat.roughness, mat.ior,
        (mat.materialFlags & MAT_FLAG_LAMBERTIAN_REFERENCE) != 0u,
        diffusePdf, specularPdf, specularLobe);
    return diffuseLobe * PI + specularLobe;
}

// Direct outgoing radiance at a bounded-path hit. Candidate selection remains
// bounded by GI_HIT_LIGHT_CAP and the caller-selected visible-light limit, but
// scores and accumulates the actual material BRDF rather than treating every
// hit as Lambertian `baseColor / PI`.
vec3 pathHitRadiance(
    vec3 p, vec3 n, vec3 viewDir,
    GpuMaterial mat, vec3 baseColor,
    uint dbgFlags, uint visibleLightLimit
) {
    uint selected[GI_HIT_LIGHT_CAP];
    float selectedScore[GI_HIT_LIGHT_CAP];
    for (uint k = 0u; k < GI_HIT_LIGHT_CAP; ++k) {
        selected[k] = 0xFFFFFFFFu;
        selectedScore[k] = -1.0;
    }

    for (uint i = 0u; i < lightCount; ++i) {
        vec3 candidateL;
        float candidateDist;
        float candidateContrib;
        if (!giLightSample(
                i, p, n, dbgFlags,
                candidateL, candidateDist, candidateContrib)) continue;
        float diffusePdf;
        float specularPdf;
        vec3 candidateBsdf = pathHitEmitterBsdf(
            n, viewDir, candidateL, mat, baseColor, diffusePdf, specularPdf);
        float score = candidateContrib
            * pathLuminance(lights[i].color_type.rgb * candidateBsdf);
        int insertAt = -1;
        for (uint k = 0u; k < GI_HIT_LIGHT_CAP; ++k) {
            if (score > selectedScore[k]) {
                insertAt = int(k);
                break;
            }
        }
        if (insertAt < 0) continue;
        for (int k = int(GI_HIT_LIGHT_CAP) - 1; k > insertAt; --k) {
            selected[k] = selected[k - 1];
            selectedScore[k] = selectedScore[k - 1];
        }
        selected[insertAt] = i;
        selectedScore[insertAt] = score;
    }

    vec3 radiance = vec3(0.0);
    uint visibleCount = 0u;
    for (uint k = 0u; k < GI_HIT_LIGHT_CAP; ++k) {
        uint i = selected[k];
        if (i == 0xFFFFFFFFu) break;
        vec3 L;
        float dist;
        float contribution;
        if (!giLightSample(
                i, p, n, dbgFlags, L, dist, contribution)) continue;
        float diffusePdf;
        float specularPdf;
        vec3 bsdf = pathHitEmitterBsdf(
            n, viewDir, L, mat, baseColor, diffusePdf, specularPdf);
        if (pathLuminance(bsdf) <= 1e-6) continue;
        vec3 visibility = traceLightTransmittance(
            i, offsetRayOrigin(p, n), L, max(dist, 0.05));
        if (max(max(visibility.r, visibility.g), visibility.b) <= 0.001) continue;
        radiance += lights[i].color_type.rgb
            * contribution * bsdf * visibility;
        visibleCount++;
        if (visibleCount >= visibleLightLimit) break;
    }
    return radiance;
}

// Reflection/refraction rays run per glossy primary fragment, so evaluating
// the full GI light cap here multiplies one primary ray into dozens of nested
// queries in glass-heavy views. Pick the single strongest local light and use
// one opaque visibility query. The wider glass-aware evaluator remains on the
// low-rate diffuse GI path.
vec3 reflectionHitIrradiance(vec3 p, vec3 n, uint dbgFlags) {
    const int REFLECTION_LIGHT_CANDIDATES = 4;
    uint selected[REFLECTION_LIGHT_CANDIDATES];
    float selectedScore[REFLECTION_LIGHT_CANDIDATES];
    for (int k = 0; k < REFLECTION_LIGHT_CANDIDATES; ++k) {
        selected[k] = 0xFFFFFFFFu;
        selectedScore[k] = -1.0;
    }

    for (uint i = 0u; i < lightCount; ++i) {
        vec3 L;
        float dist;
        float contrib;
        if (!giLightSample(i, p, n, dbgFlags, L, dist, contrib)) continue;
        float score = contrib
            * dot(max(lights[i].color_type.rgb, vec3(0.0)), LUMA_REC709);
        int insertAt = -1;
        for (int k = 0; k < REFLECTION_LIGHT_CANDIDATES; ++k) {
            if (score > selectedScore[k]) {
                insertAt = k;
                break;
            }
        }
        if (insertAt >= 0) {
            for (int k = REFLECTION_LIGHT_CANDIDATES - 1; k > insertAt; --k) {
                selected[k] = selected[k - 1];
                selectedScore[k] = selectedScore[k - 1];
            }
            selected[insertAt] = i;
            selectedScore[insertAt] = score;
        }
    }

    // Try candidates in local-importance order. The former single-choice
    // estimator returned black whenever its strongest light was occluded even
    // if the next lamp was plainly visible in the reflection/refraction.
    for (int k = 0; k < REFLECTION_LIGHT_CANDIDATES; ++k) {
        uint i = selected[k];
        if (i == 0xFFFFFFFFu) break;
        vec3 L;
        float dist;
        float contrib;
        if (!giLightSample(i, p, n, dbgFlags, L, dist, contrib)) continue;
        vec3 visibility = traceLightTransmittance(
            i, offsetRayOrigin(p, n), L, max(dist, 0.05));
        if (max(max(visibility.r, visibility.g), visibility.b) <= 0.001) continue;
        return lights[i].color_type.rgb * contrib * visibility;
    }
    return vec3(0.0);
}
