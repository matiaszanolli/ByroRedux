// M57 strand frame (HAIR-TAN-001, -002; design: docs/engine/hair-shading.md).
//
// One basis for every game: the vertex tangent runs along texture U and the
// bitangent `cross(N, T) * w` along V. Strands run root to tip toward +V
// until a direction map rotates them within this basis (Phase 3).
#ifndef BYRO_HAIR_FRAME_GLSL
#define BYRO_HAIR_FRAME_GLSL

// The strand direction at a fragment, root to tip, perpendicular to the
// shading normal. `vertexNormal` is the interpolated normal before the
// back-face flip and the normal map: the flipped one would swap root and tip
// on back faces. Returns false where there is no usable tangent, which is
// the `fibre-fallback` outcome (HAIR-TAN-003).
bool hairStrandDirection(
    vec3 vertexNormal, vec4 tangent, vec3 shadingNormal, out vec3 strand) {
    strand = vec3(0.0);
    if (!(dot(tangent.xyz, tangent.xyz) > 1e-4)) {
        return false;
    }
    vec3 alongV = cross(vertexNormal, tangent.xyz) * sign(tangent.w);
    // #3984 — guard the length after the projection, not the raw tangent.
    vec3 projected = alongV - shadingNormal * dot(shadingNormal, alongV);
    float lengthSquared = dot(projected, projected);
    if (!(lengthSquared > 1e-8)) {
        return false;
    }
    strand = projected * inversesqrt(lengthSquared);
    return true;
}

#endif
