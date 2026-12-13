// The bounded material-aware GI path, shared by the main pass (triangle.frag)
// and the radiance cache's update pass (radiance_cache_update.comp), so both see
// the same scene: the same TLAS mask, alpha coverage test, glass handling and
// hit shading (RCG-UPD-004, RCG-CACHE-002).
//
// NON-STANDALONE shader fragment. Include after lighting.glsl; it uses the
// scene bindings, ray_hit.glsl, material_pbr.glsl, math_common.glsl, pbr.glsl
// and lighting.glsl.

#ifndef PATH_WALK_GLSL
#define PATH_WALK_GLSL

struct BoundedPath {
    // Everything the path gathered, its throughput applied.
    vec3 radiance;
    // The first surface the path shaded, and the throughput it arrived with.
    // `radiance` is `surfaceThroughput` times the light leaving that surface
    // back along the path: whatever adds radiance before a shaded surface (an
    // escape to the environment, an effect card) also ends the path.
    bool hasSurface;
    vec3 surfacePos;
    vec3 surfaceThroughput;
};

// Bounded material-aware path. Two diffuse events provide real
// second-bounce illumination and colour bleeding. GGX and glass
// events redirect throughput without consuming that diffuse
// budget, so illumination can cross polished metal or a closed
// bottle/pane before reaching a diffuse receiver. Segment and
// locally-lit-hit caps keep worst-case ray-query work unchanged.
//
// `seedPixel` and `seed` key the path's random events.
BoundedPath traceBoundedPath(
    vec3 pathOrigin, vec3 pathDir, vec3 throughput,
    uvec2 seedPixel, uint seed, uint dbgFlags
) {
    // #5848 — shader-local by design: a per-segment walk-shape
    // ceiling, deliberately NOT one of the budget-table entries
    // (MAX_PATH_SEGMENTS / MAX_SHADED_HITS bound the work; this
    // bounds one segment's event-chain shape).
    const int MAX_DIFFUSE_BOUNCES = 2;
    int pathSegmentLimit = int(clamp(rayBudget.maxPathSegments, 1u, uint(MAX_PATH_SEGMENTS)));
    int shadedHitLimit = int(clamp(rayBudget.maxShadedHits, 1u, uint(MAX_SHADED_HITS)));
    BoundedPath result = BoundedPath(vec3(0.0), false, vec3(0.0), vec3(0.0));
    int diffuseBounces = 0;
    int shadedHits = 0;

    for (int segment = 0; segment < int(MAX_PATH_SEGMENTS); ++segment) {
        if (segment >= pathSegmentLimit) break;
        rayQueryEXT giRQ;
        rayQueryInitializeEXT(
            giRQ, topLevelAS, gl_RayFlagsOpaqueEXT, 0xFF,
            pathOrigin, 0.0, pathDir, RT_SKY_ESCAPE_MAX_DIST);
        while (rayQueryProceedEXT(giRQ)) {}

        if (rayQueryGetIntersectionTypeEXT(giRQ, true)
            == gl_RayQueryCommittedIntersectionNoneEXT) {
            result.radiance += throughput * pathEnvironmentRadiance(pathOrigin, pathDir);
            break;
        }

        int hitIdx = rayQueryGetIntersectionInstanceCustomIndexEXT(giRQ, true);
        int hitPrim = rayQueryGetIntersectionPrimitiveIndexEXT(giRQ, true);
        float hitDist = rayQueryGetIntersectionTEXT(giRQ, true);
        vec3 hitPos = pathOrigin + pathDir * hitDist;

        GpuInstance hitInst = instances[hitIdx];
        GpuMaterial hitMat = materials[hitInst.materialId];
        vec3 rawHitN = getHitTriNormal(uint(hitIdx), uint(hitPrim));
        bool frontFace = dot(pathDir, rawHitN) < 0.0;
        vec3 hitN = frontFace ? rawHitN : -rawHitN;

        vec2 hitBary = rayQueryGetIntersectionBarycentricsEXT(giRQ, true);
        vec2 hitUV = resolveRayHitUV(
            uint(hitIdx), uint(hitPrim), hitBary, pathDir, hitMat);
        vec4 hitBase;
        float blocked;
        bool covered = rayHitHasCoverage(
            uint(hitIdx), uint(hitPrim), hitBary,
            hitInst, hitMat, hitUV, hitBase, blocked);
        // #7767 — a lit blend is hit with the probability of its
        // coverage (stochastic transparency); the path's own
        // accumulation averages it.
        if (!covered || (blocked < 1.0
                && hash2_pixel_frame(seedPixel,
                    seed + uint(segment + 1) * 0x27D4EB2Fu).x >= blocked)) {
            pathOrigin = offsetRayOriginForDirection(
                hitPos, rawHitN, pathDir);
            continue;
        }
        // SMM-PBR-004 — this hit's shading and next bounce read the
        // maps at its texture coordinate.
        applyRayHitPbrMaps(hitMat, hitUV);

        vec3 hitEmission = rayHitEmission(hitMat, hitUV, hitBase.rgb, 0.0);
        if (hitMat.materialKind == MATERIAL_KIND_EFFECT_SHADER) {
            result.radiance += throughput * hitEmission;
            break;
        }

        if (hitMat.materialKind == MATERIAL_KIND_GLASS) {
            vec3 glassTint = clamp(
                hitBase.rgb
                * vec3(hitMat.diffuseR, hitMat.diffuseG, hitMat.diffuseB),
                vec3(0.05), vec3(1.0));
            float ior = max(hitMat.ior, 1.0);
            float eta = frontFace ? (1.0 / ior) : ior;
            float cosTheta = clamp(dot(-pathDir, hitN), 0.0, 1.0);
            float f0 = dielectricF0FromIor(ior);
            float fresnel = fresnelSchlickScalar(cosTheta, f0);
            vec3 transmittedDir = refract(pathDir, hitN, eta);
            vec2 eventRand = hash2_pixel_frame(
                seedPixel,
                seed + uint(segment + 1) * 0x9E3779B9u);
            if (dot(transmittedDir, transmittedDir) < 1e-6
                || eventRand.x < fresnel) {
                pathDir = normalize(reflect(pathDir, hitN));
            } else {
                pathDir = normalize(transmittedDir);
                throughput *= mix(vec3(1.0), glassTint, 0.25);
            }
            pathOrigin = offsetRayOriginForDirection(
                hitPos, rawHitN, pathDir);
            continue;
        }

        vec3 hitAlbedo = clamp(
            rayHitAlbedo(hitMat, hitUV, hitBase.rgb, 0.0, dbgFlags),
            vec3(0.0), vec3(1.0));
        vec3 viewDir = -pathDir;
        if (!result.hasSurface) {
            result.hasSurface = true;
            result.surfacePos = hitPos;
            result.surfaceThroughput = throughput;
        }
        // The first two material hits get GI_VISIBLE_LIGHT_CAP then 1
        // strongest local lights. Later specular hits still carry
        // environment and emission, but cannot expand the accepted
        // shadow-query cap.
        //
        // #4017 — this is the LIVE instance of the cap. #3880 promoted
        // `GI_VISIBLE_LIGHT_CAP` into the generated header on the
        // strength of `giHitIrradiance`'s copy, but that function had
        // had no caller since `f8efde63` and has now been deleted, so
        // the promotion was anchored to unreachable code while the
        // number that actually runs sat here as a bare `2u`. The gate
        // #3880 widened matches declarations (`const T` /
        // object-like `#define`), and a literal inlined into an
        // expression is invisible to it by construction — so it could
        // never have closed this copy on its own.
        vec3 hitDirect = vec3(0.0);
        if (shadedHits < min(int(MAX_SHADED_HITS), shadedHitLimit)) {
            uint visibleLightLimit =
                shadedHits == 0 ? GI_VISIBLE_LIGHT_CAP : 1u;
            hitDirect = pathHitRadiance(
                hitPos, hitN, viewDir,
                hitMat, hitAlbedo, dbgFlags, visibleLightLimit);
            shadedHits++;
        }
        result.radiance += throughput * (hitDirect + hitEmission);

        vec2 bounceRand = hash2_pixel_frame(
            seedPixel,
            seed + uint(segment + 1) * 0x85EBCA6Bu);
        vec2 lobeRand = hash2_pixel_frame(
            seedPixel,
            seed + uint(segment + 1) * 0xC2B2AE35u);
        vec3 bsdfWeight;
        bool sampledSpecular;
        if (!samplePathBsdf(
                hitN, viewDir,
                hitAlbedo, hitMat.metalness, hitMat.roughness, hitMat.ior,
                (hitMat.materialFlags & MAT_FLAG_LAMBERTIAN_REFERENCE) != 0u,
                lobeRand.x, bounceRand,
                pathDir, bsdfWeight, sampledSpecular)) break;

        if (!sampledSpecular) {
            diffuseBounces++;
            if (diffuseBounces >= MAX_DIFFUSE_BOUNCES) break;
        }
        throughput *= bsdfWeight;
        if (max(max(throughput.r, throughput.g), throughput.b) < 0.02) break;

        pathOrigin = offsetRayOriginForDirection(
            hitPos, rawHitN, pathDir);
    }
    return result;
}

#endif // PATH_WALK_GLSL
