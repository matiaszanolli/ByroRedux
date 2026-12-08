//! The cloud deck's own noise (SKYAL §2.6.4), generated once per process.
//!
//! Fog keeps the volumes in `volumetrics/noise.rs`; both are built from that
//! module's tileable Perlin and Worley primitives.
//!
//! * **Base**, RGBA: Perlin-Worley in R and Worley at three rising
//!   frequencies in GBA (Schneider & Vos 2015 slides 29-31).
//! * **Detail**, RGBA: a three-frequency Worley fBm in R for edge erosion and
//!   a horizontal curl vector in GB for the swirl that distorts that lookup
//!   (2015 slides 32-33). The swirl is low frequency, so it shares the volume
//!   instead of taking a texture and a binding of its own.
//!
//! Worley is stored inverted ("billow": bright at a cell's centre).

use crate::shader_constants::{
    CLOUD_WEATHER_SECOND_OFFSET_U, CLOUD_WEATHER_SECOND_OFFSET_V, CLOUD_WEATHER_SECOND_SCALE,
};
use crate::vulkan::volumetrics::noise::{tileable_perlin, tileable_worley};
use std::sync::OnceLock;

pub(crate) const CLOUD_BASE_SIZE: u32 = 128;
pub(crate) const CLOUD_DETAIL_SIZE: u32 = 32;
/// The base-volume layer (third axis) the shader reads as its 2D weather map,
/// sampled at the layer's centre (`CLOUD_WEATHER_SLICE_W`).
pub(crate) const CLOUD_WEATHER_SLICE: u32 = CLOUD_BASE_SIZE / 2;

fn billow(uvw: [f32; 3], cells: i32, seed: u32) -> f32 {
    1.0 - tileable_worley(uvw, cells, seed)
}

fn billow_fbm(uvw: [f32; 3], cells: i32, seed: u32) -> f32 {
    billow(uvw, cells, seed) * 0.625
        + billow(uvw, cells * 2, seed ^ 0x9e37_79b9) * 0.25
        + billow(uvw, cells * 4, seed ^ 0x7f4a_7c15) * 0.125
}

fn base_texel(uvw: [f32; 3]) -> [f32; 4] {
    let perlin = tileable_perlin(uvw, 4, 0x243f_6a88) * 0.571_428_6
        + tileable_perlin(uvw, 8, 0x85a3_08d3) * 0.285_714_3
        + tileable_perlin(uvw, 16, 0x1319_8a2e) * 0.142_857_1;
    // 2015 slide 29: the billows are an offset that dilates the Perlin field,
    // keeping its connectedness and adding round shapes. (The 2017 deck's
    // subtractive form clips to zero over much of a Perlin fBm as narrow as
    // this one, which leaves no weather map at high coverage.)
    let billows = billow_fbm(uvw, 4, 0xa409_3822);
    let perlin_worley = billows + perlin * (1.0 - billows);
    [
        perlin_worley,
        billow(uvw, 8, 0x299f_31d0),
        billow(uvw, 16, 0x082e_fa98),
        billow(uvw, 32, 0xec4e_6c89),
    ]
}

fn detail_texel(uvw: [f32; 3]) -> [f32; 4] {
    // The curl of a periodic potential in the horizontal plane. The volume's
    // u, v are world x, z and w is height.
    let step = 1.0 / CLOUD_DETAIL_SIZE as f32;
    let potential = |du: f32, dv: f32| {
        tileable_perlin(
            [(uvw[0] + du).rem_euclid(1.0), (uvw[1] + dv).rem_euclid(1.0), uvw[2]],
            4,
            0x4528_21e6,
        )
    };
    let d_du = potential(step, 0.0) - potential(-step, 0.0);
    let d_dv = potential(0.0, step) - potential(0.0, -step);
    [billow_fbm(uvw, 4, 0x38d0_1377), d_dv, -d_du, 1.0]
}

/// Every texel of a `size³` volume, x fastest, generated one z-slice per task.
fn volume(size: u32, texel: fn([f32; 3]) -> [f32; 4]) -> Vec<[f32; 4]> {
    let n = size as usize;
    let mut texels = vec![[0.0f32; 4]; n * n * n];
    let threads = std::thread::available_parallelism().map_or(4, usize::from);
    let per_thread = n.div_ceil(threads) * n * n;
    std::thread::scope(|scope| {
        for (chunk_index, chunk) in texels.chunks_mut(per_thread).enumerate() {
            scope.spawn(move || {
                for (i, out) in chunk.iter_mut().enumerate() {
                    let index = chunk_index * per_thread + i;
                    let at = [index % n, (index / n) % n, index / (n * n)];
                    *out = texel(at.map(|axis| axis as f32 / n as f32));
                }
            });
        }
    });
    texels
}

/// The range of one channel over the volume.
fn range(texels: &[[f32; 4]], channel: usize) -> (f32, f32) {
    texels.iter().fold((f32::INFINITY, f32::NEG_INFINITY), |(lo, hi), t| {
        (lo.min(t[channel]), hi.max(t[channel]))
    })
}

fn to_byte(value: f32) -> u8 {
    (value.clamp(0.0, 1.0) * 255.0 + 0.5) as u8
}

/// Base volume texels, each channel stretched over the full byte range so the
/// shader's remaps see the same spread from every channel.
fn generate_base() -> Vec<u8> {
    let texels = volume(CLOUD_BASE_SIZE, base_texel);
    let ranges: [(f32, f32); 4] = std::array::from_fn(|c| range(&texels, c));
    texels
        .iter()
        .flat_map(|t| {
            std::array::from_fn::<u8, 4, _>(|c| {
                let (lo, hi) = ranges[c];
                to_byte((t[c] - lo) / (hi - lo).max(1.0e-4))
            })
        })
        .collect()
}

/// Detail volume texels: the fBm stretched over the byte range, the curl
/// vector scaled by its largest component and centred on one half.
fn generate_detail() -> Vec<u8> {
    let texels = volume(CLOUD_DETAIL_SIZE, detail_texel);
    let (lo, hi) = range(&texels, 0);
    let curl_max = [1, 2]
        .map(|c| {
            let (lo, hi) = range(&texels, c);
            lo.abs().max(hi.abs())
        })
        .into_iter()
        .fold(1.0e-4, f32::max);
    texels
        .iter()
        .flat_map(|t| {
            [
                to_byte((t[0] - lo) / (hi - lo).max(1.0e-4)),
                to_byte(0.5 + 0.5 * t[1] / curl_max),
                to_byte(0.5 + 0.5 * t[2] / curl_max),
                u8::MAX,
            ]
        })
        .collect()
}

pub(crate) fn cloud_base_noise() -> &'static [u8] {
    static CACHE: OnceLock<Vec<u8>> = OnceLock::new();
    CACHE.get_or_init(generate_base)
}

pub(crate) fn cloud_detail_noise() -> &'static [u8] {
    static CACHE: OnceLock<Vec<u8>> = OnceLock::new();
    CACHE.get_or_init(generate_detail)
}

/// The weather map at `(u, v)` in base-noise tiles, as the shader reads it
/// (`cloud_column_coverage`): bilinear over the weather slice, the larger of
/// two lookups at different frequencies so the map does not repeat each tile.
fn weather_map(u: f32, v: f32) -> f32 {
    let size = CLOUD_BASE_SIZE as usize;
    let base = cloud_base_noise();
    let texel = |x: usize, y: usize| {
        let layer = CLOUD_WEATHER_SLICE as usize * size * size;
        f32::from(base[(layer + (y % size) * size + x % size) * 4]) / 255.0
    };
    let bilinear = |u: f32, v: f32| {
        let x = u.rem_euclid(1.0) * size as f32 - 0.5 + size as f32;
        let y = v.rem_euclid(1.0) * size as f32 - 0.5 + size as f32;
        let (x0, y0, fx, fy) = (x as usize, y as usize, x.fract(), y.fract());
        let low = texel(x0, y0) * (1.0 - fx) + texel(x0 + 1, y0) * fx;
        let high = texel(x0, y0 + 1) * (1.0 - fx) + texel(x0 + 1, y0 + 1) * fx;
        low * (1.0 - fy) + high * fy
    };
    bilinear(u, v).max(bilinear(
        u * CLOUD_WEATHER_SECOND_SCALE + CLOUD_WEATHER_SECOND_OFFSET_U,
        v * CLOUD_WEATHER_SECOND_SCALE + CLOUD_WEATHER_SECOND_OFFSET_V,
    ))
}

/// Base tiles after which the two weather lookups repeat together.
const WEATHER_PERIOD_TILES: f32 = 4.0;

fn weather_samples(per_axis: usize, offset: f32) -> Vec<f32> {
    let step = WEATHER_PERIOD_TILES / per_axis as f32;
    (0..per_axis * per_axis)
        .map(|i| {
            weather_map(
                ((i % per_axis) as f32 + offset) * step,
                ((i / per_axis) as f32 + offset) * step,
            )
        })
        .collect()
}

/// The weather-map value above which a column holds cloud, so that a
/// `coverage` fraction of all columns does: the `1 - coverage` quantile of the
/// map over its whole period. This is what makes `coverage` a horizontal cloud
/// fraction (the meteorological cloud amount) rather than a threshold on 3D
/// noise, which a 3.5 km column through the shell almost always exceeds
/// somewhere. `>= 1` for zero coverage: no column qualifies.
pub(crate) fn cloud_column_threshold(coverage: f32) -> f32 {
    static SORTED: OnceLock<Vec<f32>> = OnceLock::new();
    let sorted = SORTED.get_or_init(|| {
        let mut samples = weather_samples(512, 0.5);
        samples.sort_unstable_by(f32::total_cmp);
        samples
    });
    let coverage = if coverage.is_finite() { coverage.clamp(0.0, 1.0) } else { 0.0 };
    if coverage <= 0.0 {
        return 1.0;
    }
    let index = (((1.0 - coverage) * sorted.len() as f32) as usize).min(sorted.len() - 1);
    sorted[index]
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::shader_constants::CLOUD_WEATHER_SLICE_W;

    /// CLD-SHAPE-001: four distinct channels, each using the byte range.
    #[test]
    fn the_base_volume_carries_four_distinct_channels() {
        let base = cloud_base_noise();
        assert_eq!(base.len(), (CLOUD_BASE_SIZE as usize).pow(3) * 4);
        for channel in 0..4 {
            let values = || base.iter().skip(channel).step_by(4).copied();
            assert_eq!(values().min(), Some(0), "channel {channel}");
            assert_eq!(values().max(), Some(255), "channel {channel}");
        }
        for (a, b) in [(0, 1), (1, 2), (2, 3)] {
            let differing = base.as_chunks::<4>().0.iter().filter(|t| t[a].abs_diff(t[b]) > 16);
            assert!(
                differing.count() > base.len() / 4 / 4,
                "channels {a} and {b} are near copies"
            );
        }
    }

    /// The swirl has no net direction: it distorts the erosion, and must not
    /// push the whole deck.
    #[test]
    fn the_curl_channels_have_no_net_drift() {
        let detail = cloud_detail_noise();
        for channel in [1, 2] {
            let values = detail.iter().skip(channel).step_by(4);
            let count = (CLOUD_DETAIL_SIZE as usize).pow(3) as f32;
            let mean = values.map(|&v| f32::from(v)).sum::<f32>() / count;
            assert!((mean - 127.5).abs() < 2.0, "channel {channel} mean {mean}");
        }
    }

    /// The column threshold makes `coverage` the fraction of columns that hold
    /// cloud, measured on points the quantile was not built from.
    #[test]
    fn cloud_column_threshold_selects_the_coverage_fraction_of_columns() {
        let columns = weather_samples(301, 0.13);
        for coverage in [0.1f32, 0.4, 0.55, 0.7, 0.86] {
            let threshold = cloud_column_threshold(coverage);
            let above = columns.iter().filter(|&&w| w >= threshold).count() as f32
                / columns.len() as f32;
            assert!(
                (above - coverage).abs() < 0.02,
                "coverage {coverage}: {above} of the columns pass threshold {threshold}"
            );
        }
        assert!(cloud_column_threshold(0.0) >= 1.0, "no coverage, no cloudy column");
        assert!(cloud_column_threshold(0.4) > cloud_column_threshold(0.86));
        assert_eq!(
            CLOUD_WEATHER_SLICE_W,
            (CLOUD_WEATHER_SLICE as f32 + 0.5) / CLOUD_BASE_SIZE as f32,
            "the shader must sample the slice the threshold is measured on"
        );
    }

    /// CLD-SHAPE-009: columns one base tile apart can differ, and the map still
    /// repeats where the deck's drift wraps (four tiles).
    #[test]
    fn the_weather_map_does_not_repeat_every_base_tile() {
        let mut differing = 0;
        for i in 0..400 {
            let (u, v) = ((i % 20) as f32 / 20.0, (i / 20) as f32 / 20.0);
            differing += u32::from((weather_map(u, v) - weather_map(u + 1.0, v)).abs() > 0.05);
            assert!(
                (weather_map(u, v) - weather_map(u + 4.0, v + 4.0)).abs() < 1.0e-3,
                "the map must repeat at the drift wrap"
            );
        }
        assert!(differing > 80, "only {differing} of 400 columns differ one tile away");
    }
}
