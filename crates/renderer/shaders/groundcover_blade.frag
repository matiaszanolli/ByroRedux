#version 460
#extension GL_EXT_ray_query : enable
#extension GL_EXT_nonuniform_qualifier : require
#extension GL_GOOGLE_include_directive : require
// `GpuInstance.skinnedVertexAddress` / `SkinnedVertexRef` in bindings.glsl
// need buffer_reference support, same as water.frag.
#extension GL_EXT_buffer_reference : require
#extension GL_ARB_gpu_shader_int64 : require

// EXAL ground cover — blade shading (§5 Stage 1, §12.1/12.2/12.5/12.6;
// #4055 / #4057).
//
// §5 decided the ray-tracing boundary: grass is **receive-only**. It
// rasterizes in the main geometry pass and traces the existing shadow ray like
// any other fragment, so it is correctly lit and shadowed by the world. It
// contributes nothing back — no BLAS, no TLAS entry, no ray budget. Blades as
// TLAS instances are not viable and the design records why: at
// MAX_INSTANCES = 262144 a single mid-density chunk would exhaust the scene
// budget on its own.
//
// ## What this writes, and what it deliberately does not
//
// The blade vertex shader evaluates the same wind and displacement model at
// the current and preceding shared clock sample, so this opaque, depth-writing
// geometry writes a real velocity just like the ordinary opaque path. It is
// therefore not a blanket FSR reactive/transparency exception.
//
// Compile with:
//   glslangValidator -V -Icrates/renderer/shaders groundcover_blade.frag -o groundcover_blade.frag.spv

#include "include/shader_constants.glsl"
#include "include/groundcover_scene.glsl"

layout(location = 0) in vec3 vWorldPos;
layout(location = 1) in vec3 vWorldNormal;
layout(location = 2) in float vBladeT;
layout(location = 3) in float vDGround;
layout(location = 4) flat in uint vSpecies;
layout(location = 5) in float vColourJitter;
layout(location = 6) flat in float vBladeHeight;
layout(location = 7) in float vBladeWidth;
layout(location = 8) in vec4 vCurrClipPos;
layout(location = 9) in vec4 vPrevClipPos;
// §12.3 ground-colour coupling (#4056): the blade-base terrain sample the
// vertex shader captured — splat weights, the rebuilt diffuse UV and the
// terrain-tile slot naming the layer diffuse textures. See the blend below.
layout(location = 17) in vec2 vTerrainUv;
layout(location = 18) in vec4 vTerrainSplat0;
layout(location = 19) in vec4 vTerrainSplat1;
layout(location = 20) flat in uint vTerrainTileSlot;
layout(location = 21) flat in uint vTerrainBaseIndex;
layout(location = 22) in float vClumpTone;
/// Mean colour of the grass this ground grows (linear RGB), `a` = known —
/// from the listed `GRAS` records' own textures; see the vertex stage.
layout(location = 23) flat in vec4 vGrassColour;

layout(location = 0) out vec4 outColor;
layout(location = 2) out vec2 outMotion;
layout(location = 5) out vec4 outAlbedo;
layout(location = 6) out float outFsrReactive;
layout(location = 7) out vec4 outTransparencyAndSun;

/// Follows the vertex stage's 64-byte `GcBladePush`. The host picks the value
/// for whichever temporal resolver reads attachment 6 this frame.
layout(push_constant) uniform GcBladeFragPush {
    layout(offset = 64) float temporalReactive;
} fragPush;

#include "include/bindings.glsl"
#include "include/render_debug_view.glsl"
#include "include/math_common.glsl"
#include "include/ray_origin.glsl"
#include "include/pbr.glsl"
#include "include/ray_hit.glsl"
#include "include/shadow_common.glsl"
#include "include/shadow_transport.glsl"
#include "include/lighting.glsl"
#include "include/groundcover_light.glsl"

layout(std430, set = 2, binding = 6) readonly buffer GcSpeciesBuffer {
    GroundCoverSpecies gcSpecies[];
};

// ── OKLab (Ottosson 2020, "A perceptual color space for image processing") ──
//
// The blade colour is built in OKLab because it separates the three things
// this pass wants to set independently: lightness (fixed, neutral), hue (the
// ground's, preserved exactly) and chroma (the ground's, pushed for vibrance).
// The same operations in RGB shift hue and clip.
vec3 byroLinearToOklab(vec3 c) {
    float l = 0.4122214708 * c.r + 0.5363325363 * c.g + 0.0514459929 * c.b;
    float m = 0.2119034982 * c.r + 0.6806995451 * c.g + 0.1073969566 * c.b;
    float s = 0.0883024619 * c.r + 0.2817188376 * c.g + 0.6299787005 * c.b;
    l = pow(max(l, 0.0), 1.0 / 3.0);
    m = pow(max(m, 0.0), 1.0 / 3.0);
    s = pow(max(s, 0.0), 1.0 / 3.0);
    return vec3(
        0.2104542553 * l + 0.7936177850 * m - 0.0040720468 * s,
        1.9779984951 * l - 2.4285922050 * m + 0.4505937099 * s,
        0.0259040371 * l + 0.7827717662 * m - 0.8086757660 * s);
}

vec3 byroOklabToLinear(vec3 lab) {
    float l = lab.x + 0.3963377774 * lab.y + 0.2158037573 * lab.z;
    float m = lab.x - 0.1055613458 * lab.y - 0.0638541728 * lab.z;
    float s = lab.x - 0.0894841775 * lab.y - 1.2914855480 * lab.z;
    l = l * l * l;
    m = m * m * m;
    s = s * s * s;
    return vec3(
         4.0767416621 * l - 3.3077115913 * m + 0.2309699292 * s,
        -1.2684380046 * l + 2.6097574011 * m - 0.3413193965 * s,
        -0.0041960863 * l - 0.7034186147 * m + 1.7076147010 * s);
}

/// Linear RGB for lightness `L` and chroma plane `ab`, with the chroma pulled
/// toward grey just far enough to land inside the sRGB gamut — hue and
/// lightness are kept, so a vibrance push saturates instead of clipping.
vec3 byroOklabToLinearInGamut(float L, vec2 ab) {
    vec3 rgb = byroOklabToLinear(vec3(L, ab));
    if (min(rgb.r, min(rgb.g, rgb.b)) >= 0.0) {
        return rgb;
    }
    float lo = 0.0;
    float hi = 1.0;
    for (int i = 0; i < int(GROUNDCOVER_GAMUT_BISECTION_STEPS); ++i) {
        float mid = 0.5 * (lo + hi);
        vec3 c = byroOklabToLinear(vec3(L, ab * mid));
        if (min(c.r, min(c.g, c.b)) >= 0.0) {
            lo = mid;
        } else {
            hi = mid;
        }
    }
    return max(byroOklabToLinear(vec3(L, ab * lo)), vec3(0.0));
}

void main() {
    // No LOD discard: the segment tier is chosen per chunk and geomorphed in the
    // vertex shader, so every fragment that arrives here belongs to the one
    // representation of its blade (`groundcover_lod.glsl`).
    GroundCoverSpecies sp = gcSpecies[vSpecies];

    // §7's colour gradient: base → tip. Post-#4057 this is the plant's own
    // colour variation and nothing else — the dark base it used to bake as a
    // stand-in for self-shadowing is now §12.1's job, and leaving both in
    // would compound them until the base went black.
    vec3 albedo = mix(sp.baseColour.rgb, sp.tipColour.rgb, vBladeT);

    // ── §12.3 ground-colour coupling (#4056) ────────────────────────────
    //
    // Blend the species gradient toward the terrain's own albedo at the
    // blade base, by the per-species coupling weight riding `tipColour.a`:
    // a meadow on red clay is not the green of one on peat, and when grass
    // and ground disagree the grass reads as a layer resting *on* the
    // terrain rather than as part of it.
    //
    // The layer loop mirrors `triangle.frag`'s splat blend, with two
    // differences that are both load-bearing. The `continue` branches below
    // branch on per-fragment varyings, and a 2×2 pixel quad routinely
    // straddles two blades of thin geometry — so nothing here is
    // quad-uniform and `textureGrad` with explicitly captured varying
    // derivatives is the only sound fetch (#4016's class of hazard; the
    // derivatives are captured unconditionally, before any branch, for the
    // same reason `triangle.frag` captures its splat gradients outside
    // `terrainSplatActive`). And the blend is the terrain's own composition
    // — the BTXT base under the painted layers (#4907) — falling back to the
    // painted-layer average only where the base is unresolved. BTXT-only
    // LAND cells also request a tile (#7149), so the same blend samples
    // their base alone. When the table is full, the cell's carried base
    // still supplies the ground colour (#5174).
    // Widened by `GROUNDCOVER_GROUND_COLOUR_FOOTPRINT`: the ground's colour
    // under a blade is the AVERAGE of the soil around it, not the one texel
    // beneath the root. A per-texel sample hands every blade its own speck of
    // the leaf-litter detail (stray red / blue blades); the larger gradient
    // makes `textureGrad` read the mip whose texel covers that wider area.
    vec2 terrainUvDx = dFdx(vTerrainUv) * GROUNDCOVER_GROUND_COLOUR_FOOTPRINT;
    vec2 terrainUvDy = dFdy(vTerrainUv) * GROUNDCOVER_GROUND_COLOUR_FOOTPRINT;
    // The terrain's own colour at the blade root, when it could be resolved;
    // the luminance anchor below reads it once the branches have run.
    vec3 rootGroundAlbedo = vec3(0.0);
    bool haveRootGround = false;
    if (vTerrainTileSlot != GROUNDCOVER_NO_TERRAIN_TILE) {
        GpuTerrainTile groundTile = terrainTiles[nonuniformEXT(vTerrainTileSlot)];
        // #4907 — the ground colour is the TERRAIN's composition, not a
        // renormalised average of the overlays: the BTXT base under an
        // ordered `mix(base, layer, w)` per lane, via the same
        // `byroTerrainSplatAlbedo` helper `triangle.frag` shades with. The
        // old `sum(w*layer)/sum(w)` read a 0.05 overlay as 100% of the
        // ground colour wherever the base carried the visible 95%, with a
        // discontinuity where the paint thinned to nothing.
        if (groundTile.baseDiffuseIndex != 0u) {
            vec3 baseRGB = textureGrad(
                textures[nonuniformEXT(groundTile.baseDiffuseIndex)],
                vTerrainUv, terrainUvDx, terrainUvDy).rgb;
            // #6196 — the same height-blended lanes the terrain shades with,
            // so the colour under a blade stays the colour the ground shows.
            vec4 groundSplat0 = vTerrainSplat0;
            vec4 groundSplat1 = vTerrainSplat1;
            if (groundTile.heightBlendBand > 0.0) {
                byroTerrainHeightBlend(
                    groundSplat0, groundSplat1, groundTile,
                    vTerrainUv, terrainUvDx, terrainUvDy, groundTile.heightBlendBand);
            }
            vec3 groundAlbedo = byroTerrainSplatAlbedo(
                baseRGB, vTerrainUv, terrainUvDx, terrainUvDy,
                groundSplat0, groundSplat1, groundTile);
            rootGroundAlbedo = groundAlbedo;
            haveRootGround = true;
        } else {
            // Base unresolved (BTXT missing and no default land): the
            // painted-layer average is the best remaining estimate.
            vec3 groundAlbedo = vec3(0.0);
            float weightSum = 0.0;
            for (uint i = 0u; i < TERRAIN_SPLAT_LAYERS; ++i) {
                float w = i < TERRAIN_SPLAT_LANES_PER_WORD
                    ? vTerrainSplat0[i]
                    : vTerrainSplat1[i - TERRAIN_SPLAT_LANES_PER_WORD];
                if (w <= 0.0) continue;
                uint layerIdx = groundTile.layerDiffuseIndex[i];
                if (layerIdx == 0u) continue; // layer slot unused
                groundAlbedo += w * textureGrad(
                    textures[nonuniformEXT(layerIdx)],
                    vTerrainUv, terrainUvDx, terrainUvDy).rgb;
                weightSum += w;
            }
            if (weightSum > 0.0) {
                rootGroundAlbedo = groundAlbedo / weightSum;
                haveRootGround = true;
            }
        }
    } else if (vTerrainBaseIndex != 0u) {
        // #5174 — the tile table is full, so terrain draws its base alone.
        // Use that same texture for the blade's ground colour.
        vec3 groundAlbedo = textureGrad(
            textures[nonuniformEXT(vTerrainBaseIndex)],
            vTerrainUv, terrainUvDx, terrainUvDy).rgb;
        rootGroundAlbedo = groundAlbedo;
        haveRootGround = true;
    }

    // ── Colour from the ground, brightness neutral ──────────────────────
    //
    // The blade's COLOUR is calculated, not authored: the terrain's own
    // composition under the root (BTXT base + painted layers), averaged over a
    // wide footprint in linear light (the mip chain's box filter, which is the
    // physically right way to average reflectance), then blended with the
    // species gradient by the species coupling weight (§12.3; 1.0 on the
    // built-in species, so the ground alone decides). It is carried in OKLab:
    // lightness is set to one neutral value, `GROUNDCOVER_NEUTRAL_LUMA`'s
    // lightness, so the scene's lighting, §12.1 occlusion and §12.5 canopy
    // shadow decide how bright the result reads; hue is the ground's; chroma is
    // the ground's times `GROUNDCOVER_CHROMA_VIBRANCE`, pulled back into gamut
    // along constant hue and lightness. (Anchoring to the ground's luminance,
    // as this block used to, made blades under a dark forest floor black
    // *before* any light touched them: the ground's darkness counted twice.)
    // The source is the grass the ground is *listed* to grow (the records' own
    // textures) mixed with the floor texture under the root, mostly floor at
    // the root and mostly grass at the tip. Either one stands alone where the
    // other is missing: no listed record (snow, bare rock, a worldspace with
    // no texture-to-grass links), or no resolvable terrain texture.
    bool haveGrassColour = vGrassColour.a > 0.5;
    if (haveGrassColour || haveRootGround) {
        float floorShare = !haveRootGround ? 0.0
            : !haveGrassColour ? 1.0
            : mix(GROUNDCOVER_FLOOR_COLOUR_ROOT_SHARE,
                  GROUNDCOVER_FLOOR_COLOUR_TIP_SHARE, vBladeT);
        vec3 paletteLab = byroLinearToOklab(albedo);
        // Mixed after the OKLab conversion, so the share is a share of the
        // colour. The floor is far darker than a grass texture, and mixing the
        // two in linear RGB let the brighter one decide the hue.
        vec3 groundLab = mix(
            byroLinearToOklab(vGrassColour.rgb),
            byroLinearToOklab(rootGroundAlbedo),
            floorShare);
        // A (near-)black ground sample has no reliable chroma to hand on.
        vec2 groundAb = groundLab.x > GROUNDCOVER_CHROMA_MIN_LIGHTNESS
            ? groundLab.yz * GROUNDCOVER_CHROMA_VIBRANCE
            : paletteLab.yz;
        vec2 ab = mix(paletteLab.yz, groundAb, clamp(sp.tipColour.a, 0.0, 1.0));
        albedo = byroOklabToLinearInGamut(
            pow(GROUNDCOVER_NEUTRAL_LUMA, 1.0 / 3.0), ab);
    }

    // Per-blade colour jitter. A field of identically-coloured blades reads as
    // one object with a texture on it rather than as many plants.
    albedo *= mix(
        GROUNDCOVER_COLOUR_JITTER_MIN,
        GROUNDCOVER_COLOUR_JITTER_MAX,
        vColourJitter);
    // Per-clump tone: a warm <-> cool shift shared by every blade of the clump.
    float clumpShift = GROUNDCOVER_CLUMP_TINT_VARIATION * (2.0 * vClumpTone - 1.0);
    albedo *= vec3(1.0 + clumpShift, 1.0, 1.0 - clumpShift);
    vec3 transmissionColour = sp.transmissionSheen.rgb;
    float sheen = max(sp.transmissionSheen.a, 0.0);

    // Two-sided: a blade is a ribbon with no inside, so the shading normal has
    // to follow whichever face the camera is looking at.
    vec3 V = normalize(cameraPos.xyz - vWorldPos);
    vec3 N = normalize(vWorldNormal);
    if (dot(N, V) < 0.0) {
        N = -N;
    }

    // ── The canopy this fragment sits inside (§12.5) ────────────────────
    //
    // §12.5 treats ground cover as a participating slab of thickness equal to
    // the local blade height. A fragment at parametric height `t` therefore
    // has `height * (1 - t)` units of canopy above it: a blade deep in the
    // sward is shadowed by what stands over it while one at the edge — or the
    // tip of any blade — is not, and *that* is what gives a patch interior
    // depth instead of uniform brightness.
    //
    // `vDGround`, never `d_draw` (§3): the view-faded density would make the
    // interior of a meadow brighten as the camera retreats from it.
    float canopyAbove = max(vBladeHeight * (1.0 - vBladeT), 0.0);
    // §12.2's optical thickness — the blade's own tapered width. Kept
    // separate from the canopy depth above: one is how much grass is between
    // this fragment and the sun, the other is how much *leaf* is.
    float bladeTransmittance = byroGcBladeTransmittance(vBladeWidth);

    vec3 lit = vec3(0.0);
    vec3 transmitted = vec3(0.0);
    float sheenTotal = 0.0;
    // Directional lights only. Grass is ankle height across a whole
    // worldspace: the sun is what lights it, and iterating the clustered
    // point/spot set per blade fragment would spend the entire ground-cover
    // budget on lights whose radius rarely reaches the ground plane. Local
    // lights reaching grass is a refinement, not the base case.
    uint count = min(lightCount, MAX_LIGHTS);
    for (uint i = 0u; i < count; ++i) {
        if (lights[i].color_type.w < 1.5) {
            continue;
        }
        vec3 L = normalize(lights[i].direction_angle.xyz);

        // §12.6 front-lit / §12.2 back-lit. These are the two halves of one
        // surface and either alone leaves the meadow flat from one direction,
        // which is why they are computed together rather than in two passes.
        //
        // Diffuse is the tuft's MEAN leaf irradiance, not the ribbon plane's
        // own cosine. A ribbon stands for a tuft of leaves (§6), and §12.5
        // already models that canopy as a spherical leaf-angle distribution
        // (`GROUNDCOVER_CANOPY_EXTINCTION_K`). Its mean projection of leaf
        // area onto the beam is Ross's G-function, which for the spherical
        // distribution is 0.5 at every sun angle — the same number as K,
        // since §12.5's `K / cos θ` is `G(θ) / cos θ` (Ross 1981, "The
        // Radiation Regime and Architecture of Plant Stands"; Campbell &
        // Norman 1998, ch. 15). Using the literal ribbon plane instead made
        // an upright blade edge-on to a high sun: `max(N·L, 0)` was ~0 for
        // every blade at noon, so the meadow rendered as black spikes over
        // sunlit ground whatever the sun did. Depth in the sward (§12.5),
        // the traced shadow, sheen and transmission still shade each blade.
        float diffuse = L.y > 0.0 ? GROUNDCOVER_CANOPY_EXTINCTION_K : 0.0;
        float sheenLobe = byroGcSheenLobe(N, V, L, sheen);
        float lobe = byroGcTransmissionLobe(N, V, L);

        // **The ordering §12.2 exists to keep straight.** Transmission is NOT
        // gated on `max(N·L, 0)`: the geometric self-shadow — the near face of
        // a lit blade — is exactly the case that should glow, and clamping it
        // away is the shape a first implementation reaches for and the reason
        // backlit grass so often comes out flat. The traced shadow below is a
        // different matter and does apply to both: a blade shadowed by a
        // distant rock receives nothing and must not glow.
        if (diffuse <= 0.0 && lobe <= 0.0 && sheenLobe <= 0.0) {
            continue;
        }

        vec3 shadow = vec3(1.0);
        if (sceneFlags.x > 0.5) {
            shadow = traceLightTransmittance(
                i,
                offsetRayOrigin(vWorldPos, N),
                L,
                DIRECTIONAL_SHADOW_TRACE_DISTANCE);
        }
        // Ground cover has no TLAS presence (§5), so that ray cannot hit
        // another blade; it reports the *world's* occluders only, and the
        // canopy's own contribution has to come from the closed form.
        //
        // `L` points from the surface toward the light, so `L.y` is the
        // cosine of the light's angle from vertical.
        float canopy = byroGcCanopyTransmittance(vDGround, canopyAbove, L.y);
        // A directional light's radiance is its colour alone. `params.x` is
        // the point/spot falloff exponent, which `collect_lights` writes as
        // 0.0 for every directional source and `shadowableLightRadiance`
        // never reads on its directional arm — scaling by it here zeroed the
        // sun on every blade (#4291).
        // The upload is the sun above the clouds; the cloud-shadow map
        // carries what the clouds take out (SKYAL).
        vec3 incoming = lights[i].color_type.rgb * shadow * canopy
            * exteriorCloudSunTransmittance(vWorldPos, L);

        lit += incoming * (diffuse + sheenLobe);
        transmitted += incoming * (lobe * bladeTransmittance);
    }

    // §12.1 — contact occlusion. The same slab as §12.5, integrated over the
    // sky instead of along the sun, so ambient dies toward the base of a dense
    // sward and does not in a sparse one. The pre-#4057 stand-in here was a
    // fixed `mix(0.45, 1.0, t)`, which shaded the sparse edge of a patch as
    // dark at the base as the middle of a meadow — when the whole point is
    // that the middle is dark *because* it is the middle.
    float skyVisibility = byroGcSkyOcclusion(vDGround, canopyAbove);
    // §12.6's ambient half: the blade's environment is the sky, and a
    // Fresnel-weighted sky tint at grazing angles is the whole of it.
    vec3 sheenAmbient = exteriorSkyDiffuseOr(N, sceneFlags.yzw)
        * (byroGcSheenAmbient(N, V, sheen) * skyVisibility);

    // Diffuse ambient is NOT added here. This pass leaves the raw-indirect
    // attachment holding the ground's demodulated GI underneath the blade, and
    // composite reassembles `direct + indirect * albedo` per pixel. Writing the
    // blade's own albedo makes that the blade's ambient — lit by the same GI
    // the ground receives, which at ankle height is very nearly its own. A
    // flat `sceneFlags` ambient on top of it counted the sky twice and paired
    // the blade with the *terrain's* albedo, which is what made it glow.
    // §12.1's occlusion rides the albedo, since composite multiplies it in.
    vec3 colour = albedo * (lit + sheenAmbient) + transmissionColour * transmitted;
    outColor = vec4(colour, 1.0);
    outAlbedo = vec4(albedo * skyVisibility, 1.0);
    // #4979 — procedural blades implement no structured view; under any raw
    // one they recede like every other non-participant. Motion and the FSR
    // masks below stay live so temporal state is unaffected.
    if (renderDebug.x == RENDER_DEBUG_GI_ELIGIBLE) {
        outColor = vec4(0.0, 0.0, 0.0, 1.0);
        outAlbedo = vec4(1.0);
    } else if (renderDebugSurfaceRecedes(renderDebug.x)) {
        outColor = vec4(RENDER_DEBUG_NON_PARTICIPANT_GREY, 1.0);
        outAlbedo = vec4(1.0);
    }

    // Match triangle.frag's current-UV → previous-UV convention. The two
    // positions are unjittered; TAA jitter is only applied to gl_Position.
    vec2 currNDC = vCurrClipPos.xy / vCurrClipPos.w;
    vec2 prevNDC = vPrevClipPos.xy / vPrevClipPos.w;
    outMotion = (currNDC - prevNDC) * 0.5;

    // Opaque, depth-writing geometry at every distance, with no cross-fade
    // between segment tiers. TAA still needs telling to distrust its history
    // here (blades share the terrain's mesh ID and normal); FSR does not.
    outFsrReactive = fragPush.temporalReactive;
    outTransparencyAndSun = vec4(0.0);
}
