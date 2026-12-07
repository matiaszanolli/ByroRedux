#ifndef BYRO_MATERIAL_OCCLUSION_GLSL
#define BYRO_MATERIAL_OCCLUSION_GLSL

// Material occlusion (SMM-AO-001/002, #7423). A material with an occlusion map
// (`GpuMaterial.occlusionMapIndex` != 0) darkens the ambient and indirect terms
// no ray has already occluded; every other material is lit as before. The map
// is read from its red channel, in the file's own colour space. The visible
// surface only: a traced hit shades with its own ambient, which this does not
// touch.
//
// Include after the shader declares `textures[]` and `GpuMaterial`.

// 1.0 where the material has no occlusion source.
float materialOcclusionValue(GpuMaterial mat, vec2 uv) {
    if (mat.occlusionMapIndex == 0u) {
        return 1.0;
    }
    return clamp(texture(textures[nonuniformEXT(mat.occlusionMapIndex)], uv).r, 0.0, 1.0);
}

// The one place screen-space and material occlusion meet. The term takes the
// lower of the two values, never their product, and its floor applies to the
// result (SMM-AO-001). `floorValue` is the floor the term has always had.
float ambientOcclusionTerm(float screenSpace, float material, float floorValue) {
    return max(min(screenSpace, material), floorValue);
}

#endif
