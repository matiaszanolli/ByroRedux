// Shared secondary-ray hit reconstruction and material sampling.
//
// NON-STANDALONE shader fragment. Included after `bindings.glsl` by
// triangle.frag and water.frag. It references the shared GpuInstance /
// GpuMaterial tables, global vertex/index buffers, bindless textures, and
// generated material/instance flag constants.

#include "alpha_compare.glsl"
#include "coverage_alpha.glsl"
#include "ray_origin.glsl"
#include "normal_transform.glsl"

// Look up UV coordinates at a ray hit point using barycentrics + vertex data.
vec2 getHitUV(uint instanceIdx, uint primitiveIdx, vec2 barycentrics) {
    GpuInstance hitInst = instances[instanceIdx];
    uint vOff = hitInst.vertexOffset;
    uint iOff = hitInst.indexOffset;

    // Triangle vertex indices from the global index buffer.
    uint i0 = indexData[iOff + primitiveIdx * 3 + 0];
    uint i1 = indexData[iOff + primitiveIdx * 3 + 1];
    uint i2 = indexData[iOff + primitiveIdx * 3 + 2];

    // Vertex stride + UV offset come from the file-scope
    // `VERTEX_STRIDE_FLOATS` / `VERTEX_UV_OFFSET_FLOATS` constants —
    // one source of truth across every RT hit-fetch site, see REN-D6-NEW-01.
    vec2 uv0 = vec2(vertexData[(vOff + i0) * VERTEX_STRIDE_FLOATS + VERTEX_UV_OFFSET_FLOATS],
                     vertexData[(vOff + i0) * VERTEX_STRIDE_FLOATS + VERTEX_UV_OFFSET_FLOATS + 1]);
    vec2 uv1 = vec2(vertexData[(vOff + i1) * VERTEX_STRIDE_FLOATS + VERTEX_UV_OFFSET_FLOATS],
                     vertexData[(vOff + i1) * VERTEX_STRIDE_FLOATS + VERTEX_UV_OFFSET_FLOATS + 1]);
    vec2 uv2 = vec2(vertexData[(vOff + i2) * VERTEX_STRIDE_FLOATS + VERTEX_UV_OFFSET_FLOATS],
                     vertexData[(vOff + i2) * VERTEX_STRIDE_FLOATS + VERTEX_UV_OFFSET_FLOATS + 1]);

    // Barycentric interpolation: bary.x = u (vertex 1), bary.y = v
    // (vertex 2), w = 1-u-v (vertex 0).
    float w = 1.0 - barycentrics.x - barycentrics.y;
    return w * uv0 + barycentrics.x * uv1 + barycentrics.y * uv2;
}

// Vertex alpha is coverage whenever NiAlphaProperty is present, regardless
// of the shader's Vertex Colors / Vertex Alpha bits. The primary raster path
// therefore always multiplies `fragColor.a`; secondary rays must reconstruct
// the same barycentric value or alpha-tested leaves/grates cast a different
// silhouette from the visible surface.
float getHitVertexAlpha(
    uint instanceIdx, uint primitiveIdx, vec2 barycentrics
) {
    GpuInstance hitInst = instances[instanceIdx];
    uint vOff = hitInst.vertexOffset;
    uint iOff = hitInst.indexOffset;
    uint i0 = indexData[iOff + primitiveIdx * 3 + 0];
    uint i1 = indexData[iOff + primitiveIdx * 3 + 1];
    uint i2 = indexData[iOff + primitiveIdx * 3 + 2];
    float a0 = vertexData[(vOff + i0) * VERTEX_STRIDE_FLOATS
        + VERTEX_COLOR_OFFSET_FLOATS + 3u];
    float a1 = vertexData[(vOff + i1) * VERTEX_STRIDE_FLOATS
        + VERTEX_COLOR_OFFSET_FLOATS + 3u];
    float a2 = vertexData[(vOff + i2) * VERTEX_STRIDE_FLOATS
        + VERTEX_COLOR_OFFSET_FLOATS + 3u];
    float w = 1.0 - barycentrics.x - barycentrics.y;
    return w * a0 + barycentrics.x * a1 + barycentrics.y * a2;
}

// ABSOLUTE world-space positions of a ray-query hit triangle's three
// vertices. Both branches below return the same frame — see #2747
// (REN-D10-02): pre-fix the rigid branch returned render-origin-RELATIVE
// positions (`hi.model` has been render-origin-relative since the
// markarth cascade's `rebase_model_matrix`) while the skinned branch
// returned ABSOLUTE (`skin_vertices.comp`'s output, same convention
// `tlas_instance_transform` relies on). No wrong pixels resulted — every
// consumer (`getHitTriNormal`, `getRayHitTangentFrame`) differences the
// three positions, and a uniform per-triangle origin offset cancels —
// but the mixed convention was a latent trap for any future absolute
// consumer (re-projection, distance-to-camera, world-space hash,
// second-bounce ray origin), which would get a `renderOrigin`-sized
// displacement on rigid geometry only. Fixed by lifting the rigid branch
// with `+ renderOrigin.xyz`, matching the function's name/header
// contract rather than changing it.
//
// REN-2026-07-28-02 / #2219 — for a skinned instance (boneOffset != 0)
// the BLAS follows the DEFORMED geometry, but before that fix every
// caller reconstructed positions from the BIND-POSE global vertex SSBO
// transformed by the entity's root `model` matrix — correct topology,
// wrong pose. `skin_vertices.comp` writes already-deformed, already-
// absolute-world positions (position-only, SKIN_OUTPUT_STRIDE_FLOATS
// floats/vertex) to a per-entity buffer whose GPU address is threaded
// through `GpuInstance.skinnedVertexAddress`; dereference that instead
// of the bind-pose path when it's set, and skip the model-matrix
// multiply (the deformed positions are already absolute-world — same
// convention `tlas_instance_transform` already uses to emit an identity
// TLAS transform for skinned instances). `i0`/`i1`/`i2` from the shared
// global index buffer are already mesh-local (0-based) — the same
// numbering `skin_vertices.comp`'s output buffer uses — so no offset
// subtraction is needed, only no `+ vOff`.
//
// Smooth attributes are posed separately from the same bone palette below;
// the BLAS output stays position-only.
void getHitTriWorldPositions(
    uint instanceIdx,
    uint primitiveIdx,
    out vec3 w0,
    out vec3 w1,
    out vec3 w2
) {
    GpuInstance hi = instances[instanceIdx];
    uint iOff = hi.indexOffset;
    uint i0 = indexData[iOff + primitiveIdx * 3 + 0];
    uint i1 = indexData[iOff + primitiveIdx * 3 + 1];
    uint i2 = indexData[iOff + primitiveIdx * 3 + 2];
    if (hi.boneOffset != 0u && hi.skinnedVertexAddress != 0ul) {
        SkinnedVertexRef ref = SkinnedVertexRef(hi.skinnedVertexAddress);
        uint p0 = i0 * SKIN_OUTPUT_STRIDE_FLOATS;
        uint p1 = i1 * SKIN_OUTPUT_STRIDE_FLOATS;
        uint p2 = i2 * SKIN_OUTPUT_STRIDE_FLOATS;
        w0 = vec3(ref.data[p0], ref.data[p0 + 1], ref.data[p0 + 2]);
        w1 = vec3(ref.data[p1], ref.data[p1 + 1], ref.data[p1 + 2]);
        w2 = vec3(ref.data[p2], ref.data[p2 + 1], ref.data[p2 + 2]);
        return;
    }
    uint vOff = hi.vertexOffset;
    uint p0 = (vOff + i0) * VERTEX_STRIDE_FLOATS;
    uint p1 = (vOff + i1) * VERTEX_STRIDE_FLOATS;
    uint p2 = (vOff + i2) * VERTEX_STRIDE_FLOATS;
    vec3 v0 = vec3(vertexData[p0], vertexData[p0 + 1], vertexData[p0 + 2]);
    vec3 v1 = vec3(vertexData[p1], vertexData[p1 + 1], vertexData[p1 + 2]);
    vec3 v2 = vec3(vertexData[p2], vertexData[p2 + 1], vertexData[p2 + 2]);
    // #2747 — `hi.model` is render-origin-RELATIVE (rebase_model_matrix
    // subtracts renderOrigin on the CPU); lift to ABSOLUTE here so this
    // branch matches the skinned branch above and the function's
    // documented contract, instead of leaving the caller to discover the
    // mismatch only when it stops differencing the result.
    w0 = (hi.model * vec4(v0, 1.0)).xyz + renderOrigin.xyz;
    w1 = (hi.model * vec4(v1, 1.0)).xyz + renderOrigin.xyz;
    w2 = (hi.model * vec4(v2, 1.0)).xyz + renderOrigin.xyz;
}

// World-space geometric (face) normal of a ray-query hit triangle. Used by
// two-surface glass refraction to refract the ray a second time as it
// exits the glass back face, and by `getRayHitTangentFrame`'s flat-shading
// and degenerate-normal fallbacks.
vec3 getHitTriNormal(uint instanceIdx, uint primitiveIdx) {
    vec3 w0, w1, w2;
    getHitTriWorldPositions(instanceIdx, primitiveIdx, w0, w1, w2);
    return normalize(cross(w1 - w0, w2 - w0));
}

// Shared material sampling for every secondary-ray path. Keeping these rules
// here prevents reflection, refraction, GI, water, and shadow traversal from
// each inventing a different meaning for diffuse alpha or glow maps.
vec2 transformRayHitUV(GpuMaterial mat, vec2 uv) {
    return uv * vec2(mat.uvScaleU, mat.uvScaleV)
         + vec2(mat.uvOffsetU, mat.uvOffsetV);
}

// Vertex ABI matches skin_vertices.comp. Bone lane positions come from the
// generated VERTEX_BONE_*_OFFSET_FLOATS constants. Unweighted vertices retain
// the rigid model transform.
mat3 getHitVertexTransform(GpuInstance inst, uint base) {
    vec4 weights = vec4(vertexData[base + VERTEX_BONE_WEIGHTS_OFFSET_FLOATS],
                        vertexData[base + VERTEX_BONE_WEIGHTS_OFFSET_FLOATS + 1u],
                        vertexData[base + VERTEX_BONE_WEIGHTS_OFFSET_FLOATS + 2u],
                        vertexData[base + VERTEX_BONE_WEIGHTS_OFFSET_FLOATS + 3u]);
    if (dot(weights, vec4(1.0)) < 0.001) return mat3(inst.model);
    uvec4 indices = min(uvec4(
        floatBitsToUint(vertexData[base + VERTEX_BONE_INDICES_OFFSET_FLOATS]),
        floatBitsToUint(vertexData[base + VERTEX_BONE_INDICES_OFFSET_FLOATS + 1u]),
        floatBitsToUint(vertexData[base + VERTEX_BONE_INDICES_OFFSET_FLOATS + 2u]),
        floatBitsToUint(vertexData[base + VERTEX_BONE_INDICES_OFFSET_FLOATS + 3u])),
        uvec4(MAX_BONES_PER_MESH - 1u));
    return mat3(weights.x * bones[inst.boneOffset + indices.x]
              + weights.y * bones[inst.boneOffset + indices.y]
              + weights.z * bones[inst.boneOffset + indices.z]
              + weights.w * bones[inst.boneOffset + indices.w]);
}

vec3 normalizeHitDirection(vec3 direction) {
    return dot(direction, direction) > 1e-8 ? normalize(direction) : vec3(0.0);
}

// Reconstruct the same view-facing tangent frame used by primary POM, but
// from committed-hit barycentrics instead of fragment derivatives. Authored
// tangents are preferred; the triangle UV gradient is the fallback for
// synthetic meshes that carry a zero tangent.
bool getRayHitTangentFrame(
    uint instanceIdx,
    uint primitiveIdx,
    vec2 barycentrics,
    vec3 viewWorld,
    GpuMaterial mat,
    out vec3 T,
    out vec3 B,
    out vec3 N
) {
    GpuInstance hitInst = instances[instanceIdx];
    uint vOff = hitInst.vertexOffset;
    uint iOff = hitInst.indexOffset;
    uint i0 = indexData[iOff + primitiveIdx * 3 + 0];
    uint i1 = indexData[iOff + primitiveIdx * 3 + 1];
    uint i2 = indexData[iOff + primitiveIdx * 3 + 2];
    uint b0 = (vOff + i0) * VERTEX_STRIDE_FLOATS;
    uint b1 = (vOff + i1) * VERTEX_STRIDE_FLOATS;
    uint b2 = (vOff + i2) * VERTEX_STRIDE_FLOATS;
    float w = 1.0 - barycentrics.x - barycentrics.y;

    vec3 n0 = vec3(
        vertexData[b0 + VERTEX_NORMAL_OFFSET_FLOATS],
        vertexData[b0 + VERTEX_NORMAL_OFFSET_FLOATS + 1],
        vertexData[b0 + VERTEX_NORMAL_OFFSET_FLOATS + 2]);
    vec3 n1 = vec3(
        vertexData[b1 + VERTEX_NORMAL_OFFSET_FLOATS],
        vertexData[b1 + VERTEX_NORMAL_OFFSET_FLOATS + 1],
        vertexData[b1 + VERTEX_NORMAL_OFFSET_FLOATS + 2]);
    vec3 n2 = vec3(
        vertexData[b2 + VERTEX_NORMAL_OFFSET_FLOATS],
        vertexData[b2 + VERTEX_NORMAL_OFFSET_FLOATS + 1],
        vertexData[b2 + VERTEX_NORMAL_OFFSET_FLOATS + 2]);
    mat3 frame0 = getHitVertexTransform(hitInst, b0);
    mat3 frame1 = getHitVertexTransform(hitInst, b1);
    mat3 frame2 = getHitVertexTransform(hitInst, b2);
    bool inverseNormal = hitInst.boneOffset != 0u
        || (hitInst.flags & INSTANCE_FLAG_NON_UNIFORM_SCALE) != 0u;
    n0 = normalizeHitDirection(surfaceNormalTransform(frame0, inverseNormal) * n0);
    n1 = normalizeHitDirection(surfaceNormalTransform(frame1, inverseNormal) * n1);
    n2 = normalizeHitDirection(surfaceNormalTransform(frame2, inverseNormal) * n2);
    vec3 worldN;
    if ((hitInst.flags & INSTANCE_FLAG_FLAT_SHADING) != 0u) {
        worldN = getHitTriNormal(instanceIdx, primitiveIdx);
    } else {
        worldN = w * n0 + barycentrics.x * n1 + barycentrics.y * n2;
    }
    if (dot(worldN, worldN) < 1e-8) {
        worldN = getHitTriNormal(instanceIdx, primitiveIdx);
    }
    N = normalize(worldN);
    if (dot(N, viewWorld) < 0.0) {
        N = -N;
    }

    vec4 t0 = vec4(
        vertexData[b0 + VERTEX_TANGENT_OFFSET_FLOATS],
        vertexData[b0 + VERTEX_TANGENT_OFFSET_FLOATS + 1],
        vertexData[b0 + VERTEX_TANGENT_OFFSET_FLOATS + 2],
        vertexData[b0 + VERTEX_TANGENT_OFFSET_FLOATS + 3]);
    vec4 t1 = vec4(
        vertexData[b1 + VERTEX_TANGENT_OFFSET_FLOATS],
        vertexData[b1 + VERTEX_TANGENT_OFFSET_FLOATS + 1],
        vertexData[b1 + VERTEX_TANGENT_OFFSET_FLOATS + 2],
        vertexData[b1 + VERTEX_TANGENT_OFFSET_FLOATS + 3]);
    vec4 t2 = vec4(
        vertexData[b2 + VERTEX_TANGENT_OFFSET_FLOATS],
        vertexData[b2 + VERTEX_TANGENT_OFFSET_FLOATS + 1],
        vertexData[b2 + VERTEX_TANGENT_OFFSET_FLOATS + 2],
        vertexData[b2 + VERTEX_TANGENT_OFFSET_FLOATS + 3]);
    vec4 localTangent = w * t0
        + barycentrics.x * t1
        + barycentrics.y * t2;
    vec3 worldT = w * normalizeHitDirection(frame0 * t0.xyz)
        + barycentrics.x * normalizeHitDirection(frame1 * t1.xyz)
        + barycentrics.y * normalizeHitDirection(frame2 * t2.xyz);
    float tangentSign = localTangent.w < 0.0 ? -1.0 : 1.0;

    if (dot(worldT, worldT) < 1e-8) {
        // REN-2026-07-28-02 / #2219 — deformed positions for skinned
        // instances, matching getHitTriNormal above (UVs are pose-
        // invariant, so they stay on the bind-pose read below).
        vec3 wp0, wp1, wp2;
        getHitTriWorldPositions(instanceIdx, primitiveIdx, wp0, wp1, wp2);
        vec2 uv0 = transformRayHitUV(
            mat,
            vec2(vertexData[b0 + VERTEX_UV_OFFSET_FLOATS],
                 vertexData[b0 + VERTEX_UV_OFFSET_FLOATS + 1]));
        vec2 uv1 = transformRayHitUV(
            mat,
            vec2(vertexData[b1 + VERTEX_UV_OFFSET_FLOATS],
                 vertexData[b1 + VERTEX_UV_OFFSET_FLOATS + 1]));
        vec2 uv2 = transformRayHitUV(
            mat,
            vec2(vertexData[b2 + VERTEX_UV_OFFSET_FLOATS],
                 vertexData[b2 + VERTEX_UV_OFFSET_FLOATS + 1]));
        vec3 edge1 = wp1 - wp0;
        vec3 edge2 = wp2 - wp0;
        vec2 duv1 = uv1 - uv0;
        vec2 duv2 = uv2 - uv0;
        float uvDet = duv1.x * duv2.y - duv1.y * duv2.x;
        if (abs(uvDet) < 1e-8) {
            return false;
        }
        float invDet = 1.0 / uvDet;
        worldT = (edge1 * duv2.y - edge2 * duv1.y) * invDet;
        vec3 worldB = (edge2 * duv1.x - edge1 * duv2.x) * invDet;
        tangentSign = dot(cross(N, worldT), worldB) < 0.0 ? -1.0 : 1.0;
    }

    worldT -= dot(worldT, N) * N;
    if (dot(worldT, worldT) < 1e-8) {
        return false;
    }
    T = normalize(worldT);
    B = tangentSign * cross(N, T);
    return true;
}

// ── Parallax secant weight ──────────────────────────────────────────
// Shared with `material_sampling.glsl` (included after this file in triangle.frag); lives here
// because `water.frag` and the ground-cover blade include this file but not `math_common.glsl`.
// Where between a march's last two layers the ray meets the surface:
// `afterDepth / (afterDepth - beforeDepth)`. After a `break`, afterDepth <= 0
// < beforeDepth, so the span is negative; a march that runs out of steps has
// no such ordering. The old `+ 1e-6` nudged the span toward zero from below
// and was 0/0 at span == -1e-6 (#6346). A span too small to divide by takes
// -1e-6 instead — the sign of the usual crossing — and every other span is
// untouched, so no ordinary pixel moves.
float parallaxSecantWeight(float afterDepth, float beforeDepth) {
    float span = afterDepth - beforeDepth;
    span = abs(span) < 1.0e-6 ? -1.0e-6 : span;
    return afterDepth / span;
}

// ── Parallax height convention ──────────────────────────────────────
// Every material height source stores HEIGHT: 1 stands at the surface and lower
// values are recessed below it. That is the authored convention (Gamebryo's
// parallax fragment shifts the UV toward the eye as the value rises; the TES4
// CS wiki says of the Oblivion alpha map "black: the pixel is carved, white: the
// pixel is popping out") and the one `byroredux-terrain-height` generates. Both
// material marches walk DEPTH below the surface, so every height sample passes
// through here. Marching the raw sample drew all relief inside out.
float parallaxDepthFromHeight(float height) {
    return 1.0 - height;
}

// Resolve the material UV visible at a secondary ray hit. The BVH remains
// the authored triangle surface (POM cannot change silhouettes or the ray
// intersection), but every material lookup at that hit now follows the same
// height field as the primary raster surface.
vec2 resolveRayHitUV(
    uint instanceIdx,
    uint primitiveIdx,
    vec2 barycentrics,
    vec3 rayDirection,
    GpuMaterial mat
) {
    vec2 uv = transformRayHitUV(
        mat, getHitUV(instanceIdx, primitiveIdx, barycentrics));
    uint dbgFlags = floatBitsToUint(jitter.z);
    // #3530 — bit 31 selects the height CHANNEL and is not part of the index.
    // Masking is mandatory here, not cosmetic: sampling
    // `textures[0x8000000N]` would be a wildly out-of-bounds bindless index.
    uint parallaxIdx = mat.parallaxMapIndex & ~PARALLAX_ALPHA_HEIGHT_BIT;
    bool heightInAlpha =
        (mat.parallaxMapIndex & PARALLAX_ALPHA_HEIGHT_BIT) != 0u;
    if (parallaxIdx == 0u
        || mat.parallaxHeightScale <= 0.0
        || (dbgFlags & DBG_BYPASS_POM) != 0u) {
        return uv;
    }

    vec3 T;
    vec3 B;
    vec3 N;
    vec3 viewWorld = normalize(-rayDirection);
    if (!getRayHitTangentFrame(
            instanceIdx, primitiveIdx, barycentrics, viewWorld, mat, T, B, N)) {
        return uv;
    }

    vec3 viewTangent = vec3(
        dot(viewWorld, T),
        dot(viewWorld, B),
        dot(viewWorld, N));
    float vz = max(viewTangent.z, 0.05);
    vec2 planarSlide =
        viewTangent.xy / vz * mat.parallaxHeightScale;

    // Secondary paths can visit several surfaces per primary pixel. Bound
    // their march to twelve layers and spend that budget near grazing
    // angles; the common four-pass legacy material remains exactly four.
    float layerBudget = clamp(
        mat.parallaxMaxPasses, PARALLAX_PASSES_MIN, PARALLAX_PASSES_SECONDARY_MAX);
    float layerFloor = min(layerBudget, PARALLAX_PASSES_SECONDARY_FLOOR);
    int steps = int(mix(
        layerBudget,
        layerFloor,
        clamp(viewTangent.z, 0.0, 1.0)
    ) + 0.5);
    float layerDepth = 1.0 / float(steps);
    vec2 deltaUV = planarSlide / float(steps);
    vec2 currentUV = uv;
    float currentDepth = 0.0;
    vec4 heightTexel =
        textureLod(textures[nonuniformEXT(parallaxIdx)], currentUV, 0.0);
    float surfaceDepth = parallaxDepthFromHeight(
        heightInAlpha ? heightTexel.a : heightTexel.r);
    for (int i = 0; i < steps; ++i) {
        if (currentDepth >= surfaceDepth) {
            break;
        }
        currentUV -= deltaUV;
        currentDepth += layerDepth;
        heightTexel =
            textureLod(textures[nonuniformEXT(parallaxIdx)], currentUV, 0.0);
        surfaceDepth = parallaxDepthFromHeight(
            heightInAlpha ? heightTexel.a : heightTexel.r);
    }

    vec2 prevUV = currentUV + deltaUV;
    float afterDepth = surfaceDepth - currentDepth;
    vec4 prevTexel =
        textureLod(textures[nonuniformEXT(parallaxIdx)], prevUV, 0.0);
    float beforeDepth =
        parallaxDepthFromHeight(heightInAlpha ? prevTexel.a : prevTexel.r)
        - (currentDepth - layerDepth);
    float weight = parallaxSecantWeight(afterDepth, beforeDepth);
    return mix(currentUV, prevUV, clamp(weight, 0.0, 1.0));
}

vec4 sampleRayHitBase(GpuInstance inst, GpuMaterial mat, vec2 uv, float lod) {
    return textureLod(textures[nonuniformEXT(inst.textureIndex)], uv,
        residentLod(inst.textureIndex, lod));
}

// `blocked` is the share of a ray the surface stops where it is covered: all of
// it, except on a lit blended surface, where it is the coverage the raster path
// blends by (#7767), and on hair, where it is the card's coverage whatever its
// alpha state (HAIR-SHD-009). Visibility walks multiply the rest through
// (`shadow_transport.glsl`); the path tracer accepts the hit with that
// probability; a ray that needs one surface to shade asks `rayHitStopsSharpRay`.
bool rayHitHasCoverage(
    uint instanceIdx,
    uint primitiveIdx,
    vec2 barycentrics,
    GpuInstance inst,
    GpuMaterial mat,
    vec2 uv,
    out vec4 baseSample,
    out float blocked
) {
    blocked = 1.0;
    baseSample = sampleRayHitBase(inst, mat, uv, 0.0);
    float alpha = baseSample.a;
    // Match the primary BC1 contract: without an authored alpha channel,
    // BC1's index-3 zero is an encoder choice except on explicit alpha-test
    // materials.
    if ((inst.flags & INSTANCE_FLAG_DIFFUSE_ALPHA) == 0u
        && (mat.alphaThreshold == 0.0
            || (mat.materialFlags & MAT_FLAG_HAIR_ENGINE_CORE) != 0u)) {
        alpha = 1.0;
    }
    // SMM-OPA-002 — the same coverage source as the visible surface. The
    // carried sample takes it too: glass shadow attenuation reads its alpha.
    alpha = coverageAlphaLod(mat.opacityMapIndex, alpha, uv);
    if (mat.opacityMapIndex != 0u) {
        baseSample.a = alpha;
    }
    alpha *= mat.materialAlpha
        * getHitVertexAlpha(instanceIdx, primitiveIdx, barycentrics);
    // #3986 — the raster path composites up to four NiTexturingProperty decal
    // overlays alpha-over BEFORE evaluating the alpha test, and this function
    // did not. Because the composite is alpha-over, the raster alpha is always
    // >= the un-composited one wherever a slot is bound, so the RT silhouette
    // was a strict SUBSET of the visible one: shadow, reflection, refraction,
    // GI and water rays punched through texels the surface covers. Exactly the
    // divergence `getHitVertexAlpha`'s own docstring names ("alpha-tested
    // leaves/grates cast a different silhouette from the visible surface").
    //
    // Gated so the common path pays four uint compares and nothing else. The
    // census behind that gate: across Oblivion, FO3, FNV, Skyrim SE and FO4 —
    // 119,946 files, 368,814 meshes — exactly ZERO bind a decal slot, so no
    // vanilla mesh reaches the loop at all. The slots are a live mod-facing
    // path (`NiTexturingProperty::decal_textures` -> `MaterialInfo::decal_maps`
    // -> `GpuMaterial::decalMap*Index`), which is why the divergence is closed
    // rather than the feature removed.
    if (mat.decalMap0Index != 0u || mat.decalMap1Index != 0u
        || mat.decalMap2Index != 0u || mat.decalMap3Index != 0u) {
        uint rayDecals[4] = uint[4](
            mat.decalMap0Index,
            mat.decalMap1Index,
            mat.decalMap2Index,
            mat.decalMap3Index
        );
        for (int decalIndex = 0; decalIndex < MATERIAL_DECAL_SLOTS; ++decalIndex) {
            uint handle = rayDecals[decalIndex];
            if (handle == 0u) {
                continue;
            }
            // Explicit LOD: secondary-ray hits have no quad and therefore no
            // implicit derivatives, the same reason `sampleRayHitBase` takes
            // one. Level 0 matches the base sample this composites onto.
            float decalAlpha =
                textureLod(textures[nonuniformEXT(handle)], uv, 0.0).a;
            alpha = decalAlpha + alpha * (1.0 - decalAlpha);
        }
    }
    // M57 — a hair card keeps `1 - coverage` of a ray at this hit, with no
    // threshold and no random accept: the raster core's cut-off is where the
    // card turns solid on screen, not where it starts to shade.
    if ((mat.materialFlags & MAT_FLAG_HAIR) != 0u) {
        blocked = clamp(alpha, 0.0, 1.0);
        return alpha >= (1.0 / 255.0);
    }
    if (!alphaComparePass(alpha, mat.alphaThreshold, mat.alphaTestFunc)) {
        return false;
    }
    // Physical dielectric transmission is reserved for MATERIAL_KIND_GLASS.
    // Effect cards keep binary coverage: they light a ray rather than shade it.
    if ((inst.flags & INSTANCE_FLAG_ALPHA_BLEND) != 0u
        && mat.materialKind != MATERIAL_KIND_GLASS) {
        if (mat.materialKind != MATERIAL_KIND_EFFECT_SHADER
            && mat.materialKind != MATERIAL_KIND_FIRE_REFRACTION) {
            blocked = clamp(alpha, 0.0, 1.0);
        }
        return alpha >= (1.0 / 255.0);
    }
    return true;
}

// A reflection or water ray shades one surface and has no estimator to average
// a partial hit, so it takes the nearer answer: stop at half coverage or more.
bool rayHitStopsSharpRay(float blocked) {
    return blocked >= 0.5;
}

// #3902 — mirrors the raster path's `texColor`/`albedo` composition
// (`triangle.frag`, the decal loop right after the base sample, then the
// diffuse-tint/tintMap/innerLayer/dark/detail chain further down) so a
// secondary ray shades the SAME surface colour the primary pass shows.
// Pre-fix this function applied only the constant diffuse tint — every
// texture-driven albedo-modifying role composed by the raster path was
// invisible to RT reflections, GI and water refraction. The five roles,
// in raster order:
//   1. decals[0..3] (legacy `NiTexturingProperty` overlays, alpha-over)
//   2. diffuse tint (already present pre-fix)
//   3. tintMap     (Skyrim/FO4 tint family)
//   4. innerLayer  (MultiLayerParallax second surface, gated on that kind)
//   5. dark        (Oblivion/Gamebryo baked-shadow lightmap, multiplicative)
//   6. detail      (2x-UV high-frequency modulation, divided by the
//      producer-declared encoded neutral — #4422)
//
// `dbgFlags` rides along so role 6 honours the same DBG_BYPASS_DETAIL
// gate the primary combine in triangle.frag applies: without it a
// detail-map A/B via the debug bit left the term live on every
// reflection, GI, refraction and water-ray albedo, so the diff
// understated the detail contribution. Every caller holds the flags —
// `triangle.frag` decodes them once in main, `raytrace.glsl` and
// `water.frag` bitcast them from `jitter.z` like everyone else.
//
// The COVERAGE half of the decal composite (texColor.a via
// `rayHitHasCoverage`) was already fixed by #3986 — this closes the
// remaining colour half. All texture fetches use the caller-supplied
// explicit `lod` (not a hardcoded 0) so a blurred base sample (rough
// reflections, refraction mip floor) composites correspondingly blurred
// decal/tint/inner-layer/dark/detail texels instead of artificially sharp
// ones — the same explicit-LOD discipline `sampleRayHitBase`/
// `rayHitEmission` already use for secondary rays (no fragment quad, no
// implicit derivatives).
//
// Deliberately NOT ported: vertex-colour modulation (`fragColor`) and
// terrain splat blending — neither is one of the five roles this issue
// named, and both need per-vertex/per-tile data this function doesn't
// receive. Not a per-game branch: every role gates on the same
// game-agnostic `GpuMaterial` fields the raster path reads (NIFAL
// boundary preserved).
vec3 rayHitAlbedo(GpuMaterial mat, vec2 uv, vec3 baseRgb, float lod, uint dbgFlags) {
    vec3 rgb = baseRgb;

    uint decals[4] = uint[4](
        mat.decalMap0Index,
        mat.decalMap1Index,
        mat.decalMap2Index,
        mat.decalMap3Index
    );
    for (int decalIndex = 0; decalIndex < MATERIAL_DECAL_SLOTS; ++decalIndex) {
        uint handle = decals[decalIndex];
        if (handle == 0u) {
            continue;
        }
        vec4 decalSample =
            textureLod(textures[nonuniformEXT(handle)], uv, residentLod(handle, lod));
        rgb = mix(rgb, decalSample.rgb, decalSample.a);
    }

    rgb *= vec3(mat.diffuseR, mat.diffuseG, mat.diffuseB);

    // #4423 — same TINT_ALPHA_WEIGHT_BIT gate as the primary path (see
    // triangle.frag): an alpha-less tint texture carries no authored weight
    // and must not multiply the secondary-ray albedo either.
    if ((mat.tintMapIndex & ~TINT_ALPHA_WEIGHT_BIT) != 0u
        && (mat.tintMapIndex & TINT_ALPHA_WEIGHT_BIT) != 0u) {
        vec4 tintSample = textureLod(
            textures[nonuniformEXT(mat.tintMapIndex & ~TINT_ALPHA_WEIGHT_BIT)], uv,
            residentLod(mat.tintMapIndex & ~TINT_ALPHA_WEIGHT_BIT, lod));
        rgb = mix(rgb, rgb * tintSample.rgb, tintSample.a);
    }

    if (mat.materialKind == MATERIAL_KIND_MULTI_LAYER_PARALLAX
        && mat.innerLayerMapIndex != 0u) {
        vec2 authoredInnerScale = abs(vec2(
            mat.multiLayerInnerScaleU,
            mat.multiLayerInnerScaleV
        ));
        vec2 innerScale = vec2(
            authoredInnerScale.x > 0.0001 ? authoredInnerScale.x : 1.0,
            authoredInnerScale.y > 0.0001 ? authoredInnerScale.y : 1.0
        );
        vec4 innerSample = textureLod(
            textures[nonuniformEXT(mat.innerLayerMapIndex)], uv * innerScale,
            residentLod(mat.innerLayerMapIndex, lod));
        float innerWeight = clamp(mat.multiLayerInnerThickness, 0.0, 1.0)
            * innerSample.a;
        rgb = mix(rgb, innerSample.rgb, innerWeight);
    }

    if (mat.darkMapIndex != 0u) {
        vec3 darkSample = textureLod(
            textures[nonuniformEXT(mat.darkMapIndex)], uv,
            residentLod(mat.darkMapIndex, lod)).rgb;
        rgb *= darkSample;
    }

    // #4422 — same producer-declared neutral as the primary path: raw
    // UNORM view, divide by `detailNeutral`. Kept in lockstep with
    // triangle.frag's combine (see the note there), including its
    // DBG_BYPASS_DETAIL gate.
    if (mat.detailMapIndex != 0u && (dbgFlags & DBG_BYPASS_DETAIL) == 0u) {
        vec3 detailSample = textureLod(
            textures[nonuniformEXT(mat.detailMapIndex)], uv * 2.0,
            residentLod(mat.detailMapIndex, lod)).rgb;
        rgb *= detailSample / max(mat.detailNeutral, 1e-4);
    }

    return max(rgb, vec3(0.0));
}

vec3 rayHitEmission(GpuMaterial mat, vec2 uv, vec3 baseRgb, float lod) {
    vec3 mask = baseRgb;
    if (mat.glowMapIndex != 0u) {
        mask = textureLod(
            textures[nonuniformEXT(mat.glowMapIndex)], uv,
            residentLod(mat.glowMapIndex, lod)).rgb;
    }
    return max(
        vec3(mat.emissiveR, mat.emissiveG, mat.emissiveB)
        * mat.emissiveMult * mask,
        vec3(0.0));
}
