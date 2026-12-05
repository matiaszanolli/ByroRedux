#ifndef BYRO_INTERIOR_SKY_GLSL
#define BYRO_INTERIOR_SKY_GLSL
// The interior sky mode, as the host packs it (`interior_sky_mode`, sky_apertures.rs) into the composite's
// `sky_lower.w` and the camera's `interiorSky.x`. The mode is a float lane; the values are INTERIOR_SKY_* in
// `shader_constants_data.rs`, and every shader asks through these predicates, which compare against the midpoints
// between two named modes, so a renumbering cannot leave one consumer classifying a room differently from another.

#include "include/shader_constants.glsl"

// Show Sky or bounded apertures: an outdoor palette is drawn in this interior.
bool interiorSkyShowsSky(float mode) { return mode > float(INTERIOR_SKY_SHOW_SKY) - 0.5; }
// Only through marked openings (a sealed room is this mode with none).
bool interiorSkyIsBounded(float mode) { return mode > float(INTERIOR_SKY_BOUNDED) - 0.5; }
// The whole cell is open to the sky.
bool interiorSkyIsShowSky(float mode) { return interiorSkyShowsSky(mode) && !interiorSkyIsBounded(mode); }

#endif
