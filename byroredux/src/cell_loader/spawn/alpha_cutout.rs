//! Whether an alpha-tested mesh is a cutout card or a body that merely carries the flag.
//!
//! The collider fallback ([`super::render_geometry_can_collide`]) never gave an alpha-tested mesh a
//! stand-in body: cutouts (leaf cards, fence mesh, cobwebs) are not solid. In FO4+ that also dropped
//! solid bodies whose material only carries the flag. A Med-Tek floor plate is alpha-tested, but its
//! diffuse alpha never falls below the test threshold, so the test removes nothing; with the plate
//! rejected, a corpse laid on the tile fell through it (Refs #6677). Across the vanilla FO4 masters,
//! about half of the 13,033 alpha-rejected meshes discard almost nothing of the surface they draw.
//!
//! So the flag is measured rather than trusted: [`measure_discarded_surface`] takes area-weighted
//! points on the mesh, reads the diffuse alpha at each one, and returns the share the mesh's own
//! alpha test throws away. A mesh whose test discards at most [`MAX_DISCARDED_SURFACE`] of its
//! surface draws the body it describes.
//!
//! The measure follows `triangle.frag` and `alpha_compare.glsl`: the diffuse alpha, sampled through
//! the material's UV transform with wrap addressing, scaled by the material's alpha, and compared
//! with the material's own function and threshold. It leaves out the *vertex* alpha, which the
//! shader also multiplies in. On these bodies vertex alpha is an authored fade (the Med-Tek floor
//! plate's runs 0.18 to 1.0), not the coverage of a card: counting it moved 619 of the 6,300 meshes
//! the texture alone puts under the line (rubble edges, debris piles, wood and floor kits) over it,
//! including the plate this rule exists for. A cutout card is a texture shape.
//!
//! What the value does not mean. The discard fraction has no valley between cutouts and bodies:
//! barrels (15-20%), cinder blocks (11-16%) and stumps (about 40%) are solid and partly
//! transparent, while tree ferns (57-63%) are cards. At 5% the rule keeps to meshes that are
//! opaque in practice and leaves the rest as they were (no collider), so it only ever adds.

use byroredux_core::math::Vec3;
use byroredux_menuxml::Rgba8;
use byroredux_nif::import::{ImportedMaterial, ImportedMesh};

/// The largest share of a mesh's surface its alpha test may discard for the mesh to stand in as a
/// body. Over the FO4 masters (a census on the texture's alpha alone) about half of the
/// alpha-rejected meshes sit at or under it, the Med-Tek floor family at exactly 0%.
pub(super) const MAX_DISCARDED_SURFACE: f32 = 0.05;

/// Surface points per measurement. The standard error of the fraction is `sqrt(p(1-p)/256)`:
/// about 1.4 points near the 5% threshold.
const SURFACE_SAMPLES: usize = 256;

/// Whether the alpha test can remove anything at all. `alphaComparePass` passes everything for
/// compare function `ALWAYS` (0) or a threshold of zero, and `triangle.frag` skips the test for the
/// latter, so such a mesh is opaque however its texture reads.
pub(super) fn alpha_test_can_discard(material: &ImportedMaterial) -> bool {
    material.alpha_threshold > 0.0 && material.alpha_test_func != 0
}

/// `alphaComparePass` (`crates/renderer/shaders/include/alpha_compare.glsl`) for the alpha tests a
/// material can author. The shader is the one definition: keep the arms in step with it.
fn alpha_test_passes(alpha: f32, threshold: f32, func: u8) -> bool {
    if threshold <= 0.0 || func == 0 {
        return true;
    }
    match func {
        1 => alpha < threshold,
        2 => (alpha - threshold).abs() < 1.0 / 255.0,
        3 => alpha <= threshold,
        4 => alpha > threshold,
        5 => (alpha - threshold).abs() >= 1.0 / 255.0,
        6 => alpha >= threshold,
        _ => false, // NEVER
    }
}

/// What a measurement was made from: a cached result is valid for the same inputs only, because a
/// REFR material or texture swap changes the diffuse path and the material scalars while the
/// geometry stays the model's.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct SurfaceKey {
    diffuse: String,
    threshold: u32,
    func: u8,
    mat_alpha: u32,
    uv: [u32; 4],
}

impl SurfaceKey {
    pub(crate) fn new(diffuse: &str, material: &ImportedMaterial) -> Self {
        Self {
            diffuse: diffuse.to_owned(),
            threshold: material.alpha_threshold.to_bits(),
            func: material.alpha_test_func,
            mat_alpha: material.mat_alpha.to_bits(),
            uv: [
                material.uv_scale[0].to_bits(),
                material.uv_scale[1].to_bits(),
                material.uv_offset[0].to_bits(),
                material.uv_offset[1].to_bits(),
            ],
        }
    }
}

/// Texture coordinates of [`SURFACE_SAMPLES`] area-weighted points on `geometry`'s surface, through
/// the material's UV transform (`uv * scale + offset`, as `triangle.frag` applies it). `None` when
/// the mesh cannot be sampled: no UVs, no triangles, or no point with a finite coordinate.
fn surface_uvs(geometry: &ImportedMesh, material: &ImportedMaterial) -> Option<Vec<[f32; 2]>> {
    let positions = &geometry.positions;
    let uvs = &geometry.uvs;
    let indices = &geometry.indices;
    if uvs.len() != positions.len() {
        return None;
    }
    let triangles = indices.len() / 3;
    if triangles == 0 {
        return None;
    }

    // Cumulative surface area, to pick triangles in proportion to it.
    let corner = |t: usize, k: usize| indices[t * 3 + k] as usize;
    let mut cumulative = Vec::with_capacity(triangles);
    let mut total = 0.0f64;
    for t in 0..triangles {
        if let (Some(a), Some(b), Some(c)) =
            (positions.get(corner(t, 0)), positions.get(corner(t, 1)), positions.get(corner(t, 2)))
        {
            let (a, b, c) = (Vec3::from_array(*a), Vec3::from_array(*b), Vec3::from_array(*c));
            let area = (b - a).cross(c - a).length() * 0.5;
            if area.is_finite() {
                total += f64::from(area);
            }
        }
        cumulative.push(total);
    }

    // xorshift64, seeded from the geometry's size so one mesh always measures the same.
    let mut state = 0x9E37_79B9_7F4A_7C15u64 ^ ((positions.len() as u64) << 24) ^ indices.len() as u64;
    let mut next = || {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        (state >> 11) as f64 / (1u64 << 53) as f64
    };

    let mut points = Vec::with_capacity(SURFACE_SAMPLES);
    for _ in 0..SURFACE_SAMPLES {
        let t = if total > 0.0 {
            let pick = next() * total;
            cumulative.partition_point(|c| *c < pick).min(triangles - 1)
        } else {
            ((next() * triangles as f64) as usize).min(triangles - 1)
        };
        let (r1, r2) = (next().sqrt(), next());
        let weights = [1.0 - r1, r1 * (1.0 - r2), r1 * r2];
        let mut uv = [0.0f64; 2];
        let mut complete = true;
        for (k, w) in weights.iter().enumerate() {
            let Some(vertex_uv) = uvs.get(corner(t, k)) else {
                complete = false;
                break;
            };
            uv[0] += w * f64::from(vertex_uv[0]);
            uv[1] += w * f64::from(vertex_uv[1]);
        }
        let u = uv[0] as f32 * material.uv_scale[0] + material.uv_offset[0];
        let v = uv[1] as f32 * material.uv_scale[1] + material.uv_offset[1];
        if complete && u.is_finite() && v.is_finite() && u.abs() < 1.0e6 && v.abs() < 1.0e6 {
            points.push([u, v]);
        }
    }
    (!points.is_empty()).then_some(points)
}

/// The share of `texel_alpha` (the diffuse alpha at each surface point) that the material's alpha
/// test discards. `None` for no points.
fn discarded_fraction(material: &ImportedMaterial, texel_alpha: &[u8]) -> Option<f32> {
    if texel_alpha.is_empty() {
        return None;
    }
    let discarded = texel_alpha
        .iter()
        .filter(|&&texel| {
            // `texColor.a *= mat.materialAlpha * fragColor.a`, with the vertex factor left out (see
            // the module doc), then the test.
            let tested = f32::from(texel) / 255.0 * material.mat_alpha;
            !alpha_test_passes(tested, material.alpha_threshold, material.alpha_test_func)
        })
        .count();
    Some(discarded as f32 / texel_alpha.len() as f32)
}

/// The share of `geometry`'s surface its alpha test discards, read from the diffuse texture's DDS
/// bytes. `None` when the mesh cannot be sampled or the texture cannot be read (BC7 and BC6H are
/// not decoded on the CPU), which callers treat as "keep the cutout".
pub(super) fn measure_discarded_surface(
    geometry: &ImportedMesh,
    material: &ImportedMaterial,
    dds: &[u8],
) -> Option<f32> {
    let uvs = surface_uvs(geometry, material)?;
    discarded_fraction(material, &Rgba8::dds_alpha_at_uv(dds, &uvs)?)
}
