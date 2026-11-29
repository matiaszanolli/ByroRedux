//! A small CPU rasteriser for the comparison tool (TREE-VER-001): textured
//! triangles seen from the side without perspective. It needs no GPU, so
//! synthetic tests run in CI (TREE-VER-004), and it draws the same pixels
//! every time.
//!
//! A pixel is covered when its centre lies in a triangle, both windings
//! alike. A cutout surface discards texels below [`OPAQUE_ALPHA`]. Textures
//! repeat and are read at the nearest texel of the one image given.

use super::silhouette::OPAQUE_ALPHA;

/// Where the light of a review sheet comes from, in view space (right, up,
/// toward the viewer). It shades colour only; no measure reads it.
const LIGHT: [f32; 3] = [0.3, 0.6, 0.74];
/// The share of a texel's colour left on a face turned away from the light.
const AMBIENT: f32 = 0.55;
/// The colour of a surface without a texture.
const UNTEXTURED: [u8; 4] = [150, 150, 150, 255];

/// An 8-bit RGBA image, row-major from the top.
#[derive(Debug, Clone, PartialEq)]
pub struct Texture {
    width: usize,
    height: usize,
    texels: Vec<[u8; 4]>,
}

impl Texture {
    /// `None` when the size is empty or does not match the data.
    pub fn new(width: usize, height: usize, rgba: &[u8]) -> Option<Self> {
        let count = width.checked_mul(height)?;
        if count == 0 || count.checked_mul(4) != Some(rgba.len()) {
            return None;
        }
        Some(Self {
            width,
            height,
            texels: rgba.as_chunks::<4>().0.to_vec(),
        })
    }

    pub fn width(&self) -> usize {
        self.width
    }

    pub fn height(&self) -> usize {
        self.height
    }

    /// The texel at `(u, v)`, V down, repeating outside 0 to 1.
    pub fn sample(&self, uv: [f32; 2]) -> [u8; 4] {
        let index = |t: f32, size: usize| {
            ((t.rem_euclid(1.0) * size as f32) as usize).min(size.saturating_sub(1))
        };
        self.texels[index(uv[1], self.height) * self.width + index(uv[0], self.width)]
    }
}

/// One textured mesh. The four slices follow the engine's meshes: Y up, UVs
/// with V down.
#[derive(Debug, Clone, Copy)]
pub struct Surface<'a> {
    pub positions: &'a [[f32; 3]],
    pub normals: &'a [[f32; 3]],
    pub uvs: &'a [[f32; 2]],
    pub indices: &'a [u32],
    pub texture: Option<&'a Texture>,
    /// Whether texels below the alpha threshold are holes.
    pub cutout: bool,
}

/// The square of the view plane a render covers, in world units: `x` is
/// measured to the right of the vertical axis through the origin, `y` up
/// from the ground.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Window {
    pub left: f32,
    pub bottom: f32,
    pub side: f32,
}

/// A square image of one view.
#[derive(Debug, Clone, PartialEq)]
pub struct Render {
    pub size: usize,
    /// Row-major from the top: 255 where something is drawn, else 0.
    pub alpha: Vec<u8>,
    /// The shaded colour of the covered pixels, for review sheets.
    pub colour: Vec<[u8; 3]>,
}

impl Render {
    /// How many pixels are covered.
    pub fn covered(&self) -> usize {
        self.alpha.iter().filter(|a| **a > 0).count()
    }

    /// The topmost covered row, counted from the top.
    pub fn top_row(&self) -> Option<usize> {
        self.alpha
            .iter()
            .position(|a| *a > 0)
            .map(|i| i / self.size)
    }
}

/// A vertex in view space: pixel position, depth toward the viewer, and what
/// is interpolated across a face.
#[derive(Clone, Copy)]
struct Corner {
    pixel: [f32; 2],
    depth: f32,
    uv: [f32; 2],
    normal: [f32; 3],
}

/// `v` turned about the vertical axis: screen right, up, toward the viewer.
/// At 0 degrees the viewer looks along −Z with +X to the right.
fn turned(v: [f32; 3], sin: f32, cos: f32) -> [f32; 3] {
    [v[0] * cos - v[2] * sin, v[1], v[0] * sin + v[2] * cos]
}

/// Draw `surfaces` as seen from `azimuth` degrees round the vertical axis
/// into a `size` × `size` image of `window`. What falls outside the window
/// is not drawn. A triangle with a missing or non-finite vertex is skipped.
pub fn render(surfaces: &[Surface<'_>], azimuth: f32, window: Window, size: usize) -> Render {
    let mut out = Render {
        size,
        alpha: vec![0; size * size],
        colour: vec![[0; 3]; size * size],
    };
    if size == 0 || !(window.side > 0.0 && window.side.is_finite()) {
        return out;
    }
    let mut depth = vec![f32::NEG_INFINITY; size * size];
    let (sin, cos) = azimuth.to_radians().sin_cos();
    let scale = size as f32 / window.side;
    for surface in surfaces {
        let corner = |index: u32| -> Option<Corner> {
            let i = index as usize;
            let p = turned(*surface.positions.get(i)?, sin, cos);
            let pixel = [
                (p[0] - window.left) * scale,
                (window.bottom + window.side - p[1]) * scale,
            ];
            let finite = pixel.iter().all(|c| c.is_finite()) && p[2].is_finite();
            finite.then_some(Corner {
                pixel,
                depth: p[2],
                uv: *surface.uvs.get(i)?,
                normal: turned(*surface.normals.get(i)?, sin, cos),
            })
        };
        for triangle in surface.indices.as_chunks::<3>().0 {
            let [Some(a), Some(b), Some(c)] = triangle.map(corner) else {
                continue;
            };
            fill([a, b, c], surface, &mut out, &mut depth);
        }
    }
    out
}

/// Twice the signed area of the triangle `a b p`.
fn edge(a: [f32; 2], b: [f32; 2], p: [f32; 2]) -> f32 {
    (b[0] - a[0]) * (p[1] - a[1]) - (b[1] - a[1]) * (p[0] - a[0])
}

fn fill(corners: [Corner; 3], surface: &Surface<'_>, out: &mut Render, depth: &mut [f32]) {
    let [a, b, c] = corners;
    let area = edge(a.pixel, b.pixel, c.pixel);
    if !area.is_finite() || area == 0.0 {
        return;
    }
    // The pixels whose centres can lie in the triangle, clipped to the image.
    let range = |axis: usize| {
        let values = corners.map(|k| k.pixel[axis]);
        let low = values.into_iter().fold(f32::INFINITY, f32::min);
        let high = values.into_iter().fold(f32::NEG_INFINITY, f32::max);
        let first = (low - 0.5).ceil().max(0.0) as usize;
        let end = ((high - 0.5).floor() + 1.0).clamp(0.0, out.size as f32) as usize;
        first..end
    };
    for y in range(1) {
        for x in range(0) {
            let p = [x as f32 + 0.5, y as f32 + 0.5];
            // Barycentric weights; all non-negative inside, either winding.
            let w = [
                edge(b.pixel, c.pixel, p) / area,
                edge(c.pixel, a.pixel, p) / area,
                edge(a.pixel, b.pixel, p) / area,
            ];
            if w.iter().any(|w| *w < 0.0) {
                continue;
            }
            let mix = |f: fn(&Corner) -> f32| w[0] * f(&a) + w[1] * f(&b) + w[2] * f(&c);
            let at = y * out.size + x;
            let near = mix(|k| k.depth);
            if near <= depth[at] {
                continue;
            }
            let texel = surface.texture.map_or(UNTEXTURED, |texture| {
                texture.sample([mix(|k| k.uv[0]), mix(|k| k.uv[1])])
            });
            if surface.cutout && texel[3] < OPAQUE_ALPHA {
                continue;
            }
            let normal = [
                mix(|k| k.normal[0]),
                mix(|k| k.normal[1]),
                mix(|k| k.normal[2]),
            ];
            depth[at] = near;
            out.alpha[at] = u8::MAX;
            out.colour[at] = shade(texel, normal);
        }
    }
}

fn shade(texel: [u8; 4], normal: [f32; 3]) -> [u8; 3] {
    let length = normal.iter().map(|c| c * c).sum::<f32>().sqrt();
    let facing = if length > 0.0 {
        normal
            .iter()
            .zip(LIGHT)
            .map(|(n, l)| n * l)
            .sum::<f32>()
            .abs()
            / length
    } else {
        0.0
    };
    let light = AMBIENT + (1.0 - AMBIENT) * facing.min(1.0);
    std::array::from_fn(|i| (f32::from(texel[i]) * light) as u8)
}

#[cfg(test)]
mod tests {
    use super::*;

    const WINDOW: Window = Window {
        left: -4.0,
        bottom: 0.0,
        side: 8.0,
    };

    /// A quad facing +Z from `(x0, y0)` to `(x1, y1)` at depth `z`, with the
    /// whole texture on it.
    struct Quad {
        positions: [[f32; 3]; 4],
        normals: [[f32; 3]; 4],
        uvs: [[f32; 2]; 4],
        indices: [u32; 6],
    }

    impl Quad {
        fn new(x0: f32, y0: f32, x1: f32, y1: f32, z: f32) -> Self {
            Self {
                positions: [[x0, y0, z], [x1, y0, z], [x1, y1, z], [x0, y1, z]],
                normals: [[0.0, 0.0, 1.0]; 4],
                uvs: [[0.0, 1.0], [1.0, 1.0], [1.0, 0.0], [0.0, 0.0]],
                indices: [0, 1, 2, 0, 2, 3],
            }
        }

        fn surface<'a>(&'a self, texture: Option<&'a Texture>, cutout: bool) -> Surface<'a> {
            Surface {
                positions: &self.positions,
                normals: &self.normals,
                uvs: &self.uvs,
                indices: &self.indices,
                texture,
                cutout,
            }
        }
    }

    /// The covered pixels as `(column, row from the top)`.
    fn pixels(render: &Render) -> Vec<(usize, usize)> {
        (0..render.alpha.len())
            .filter(|&i| render.alpha[i] > 0)
            .map(|i| (i % render.size, i / render.size))
            .collect()
    }

    #[test]
    fn a_quad_covers_the_pixels_whose_centres_it_holds_in_either_winding() {
        let quad = Quad::new(0.0, 0.0, 2.0, 1.0, 0.0);
        let image = render(&[quad.surface(None, false)], 0.0, WINDOW, 8);
        // Right of the axis, on the ground: the bottom row.
        assert_eq!(pixels(&image), [(4, 7), (5, 7)]);
        let mut back = Quad::new(0.0, 0.0, 2.0, 1.0, 0.0);
        back.indices = [0, 2, 1, 0, 3, 2];
        let reversed = render(&[back.surface(None, false)], 0.0, WINDOW, 8);
        assert_eq!(pixels(&reversed), pixels(&image));
        assert_eq!(image.top_row(), Some(7));
    }

    #[test]
    fn turning_the_view_mirrors_at_180_and_flattens_at_90_degrees() {
        let quad = Quad::new(0.0, 0.0, 2.0, 1.0, 0.0);
        let surfaces = [quad.surface(None, false)];
        let behind = render(&surfaces, 180.0, WINDOW, 8);
        assert_eq!(pixels(&behind), [(2, 7), (3, 7)]);
        assert_eq!(render(&surfaces, 90.0, WINDOW, 8).covered(), 0);
    }

    #[test]
    fn what_lies_outside_the_window_is_clipped() {
        let quad = Quad::new(-100.0, -100.0, 100.0, 100.0, 0.0);
        let image = render(&[quad.surface(None, false)], 0.0, WINDOW, 8);
        assert_eq!(image.covered(), 64);
        assert_eq!(image.top_row(), Some(0));
    }

    #[test]
    fn only_a_cutout_surface_discards_transparent_texels() {
        // Left texel opaque, right texel just under the threshold.
        let texture = Texture::new(2, 1, &[9, 9, 9, 128, 9, 9, 9, 127]).unwrap();
        let quad = Quad::new(-4.0, 0.0, 4.0, 8.0, 0.0);
        let cut = render(&[quad.surface(Some(&texture), true)], 0.0, WINDOW, 8);
        assert_eq!(cut.covered(), 32);
        assert!(pixels(&cut).iter().all(|&(x, _)| x < 4));
        let solid = render(&[quad.surface(Some(&texture), false)], 0.0, WINDOW, 8);
        assert_eq!(solid.covered(), 64);
    }

    #[test]
    fn the_nearer_surface_wins_and_a_hole_shows_what_is_behind() {
        let red = Texture::new(1, 1, &[200, 0, 0, 255]).unwrap();
        let green = Texture::new(2, 1, &[0, 200, 0, 255, 0, 200, 0, 0]).unwrap();
        let (far, near) = (
            Quad::new(-4.0, 0.0, 4.0, 8.0, -1.0),
            Quad::new(-4.0, 0.0, 4.0, 8.0, 1.0),
        );
        let surfaces = [
            near.surface(Some(&green), true),
            far.surface(Some(&red), true),
        ];
        let image = render(&surfaces, 0.0, WINDOW, 8);
        assert!(image.colour[0][1] > 0 && image.colour[0][0] == 0);
        assert!(image.colour[7][0] > 0 && image.colour[7][1] == 0);
    }

    #[test]
    fn bad_input_draws_nothing_instead_of_panicking() {
        let mut quad = Quad::new(0.0, 0.0, 2.0, 2.0, 0.0);
        quad.positions[0] = [f32::NAN, 0.0, 0.0];
        quad.indices = [0, 1, 2, 9, 2, 3];
        let image = render(&[quad.surface(None, false)], 0.0, WINDOW, 8);
        assert_eq!(image.covered(), 0);
        let flat = Window {
            side: 0.0,
            ..WINDOW
        };
        assert_eq!(render(&[], 0.0, flat, 8).covered(), 0);
        assert_eq!(Texture::new(2, 2, &[0; 4]), None);
        assert_eq!(Texture::new(0, 1, &[]), None);
    }
}
