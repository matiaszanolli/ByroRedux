//! Measures over a tree's alpha silhouette in the reference-billboard frame
//! (`TREE-` PRD, Phase 0). Pure functions over an alpha plane, so the census
//! that calibrates them and the later comparison tool share one definition.
//!
//! The frame, as the corpus shows it (see the generated
//! `docs/billboard-census.md`): the canvas's bottom edge is the ground and its
//! horizontal centre is the trunk axis. All lengths here are fractions of the
//! canvas, so images of different resolution compare.

/// Alpha at or above this is opaque: the engine's cutout threshold of 0.5.
pub const OPAQUE_ALPHA: u8 = 128;
/// Height bands of the outline profile measure, as the billboard census and
/// the comparison tool use it.
pub const PROFILE_BANDS: usize = 10;
/// Share of the canvas height, from the lowest opaque row up, read as the base.
const BASE_BAND: f32 = 0.02;
/// A row at this share of the widest row starts the crown.
const CROWN_FRACTION: f32 = 0.35;

/// The opaque pixels of one image.
#[derive(Debug, Clone, PartialEq)]
pub struct Silhouette {
    width: usize,
    height: usize,
    /// Row-major from the top.
    opaque: Vec<bool>,
}

/// Where a silhouette sits on its canvas.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Framing {
    /// Empty canvas below the lowest opaque row.
    pub bottom_gap: f32,
    /// Outline centre minus canvas centre.
    pub outline_offset: f32,
    /// Centre of the base band minus canvas centre.
    pub base_offset: f32,
    /// Width of the base band.
    pub base_width: f32,
    /// The larger of the outline's width and height.
    pub outline_fill: f32,
    /// The larger of the height above the ground and twice the farthest reach
    /// from the canvas centre line: 1.0 when a trunk-centred tree exactly
    /// fits its square.
    pub axis_fill: f32,
}

/// The five outline measures of TREE PRD §8.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Outline {
    /// Σ |difference| ÷ Σ reference, over the mean row width per height band.
    pub profile: f32,
    pub height: f32,
    pub width: f32,
    pub crown_base: f32,
    pub cover: f32,
}

impl Outline {
    pub const NAMES: [&'static str; 5] = ["profile", "height", "width", "crown base", "cover"];

    pub fn values(self) -> [f32; 5] {
        [
            self.profile,
            self.height,
            self.width,
            self.crown_base,
            self.cover,
        ]
    }

    /// Whether every measure is within its limit.
    pub fn within(self, limits: [f32; 5]) -> bool {
        self.values()
            .iter()
            .zip(limits)
            .all(|(v, limit)| *v <= limit + 1e-6)
    }
}

impl Silhouette {
    /// `alpha` is row-major from the top. `None` when the sizes disagree or
    /// nothing is opaque.
    pub fn from_alpha(width: usize, height: usize, alpha: &[u8]) -> Option<Self> {
        if width == 0 || height == 0 || width.checked_mul(height) != Some(alpha.len()) {
            return None;
        }
        let opaque: Vec<bool> = alpha.iter().map(|a| *a >= OPAQUE_ALPHA).collect();
        opaque.contains(&true).then_some(Self {
            width,
            height,
            opaque,
        })
    }

    /// Rows from the ground up.
    fn rows(&self) -> impl Iterator<Item = &[bool]> {
        self.opaque.chunks_exact(self.width).rev()
    }

    /// First and one-past-last opaque column of a row.
    fn span(row: &[bool]) -> Option<(usize, usize)> {
        let first = row.iter().position(|o| *o)?;
        let last = row.iter().rposition(|o| *o)?;
        Some((first, last + 1))
    }

    /// Each row's outline width, from the ground up.
    fn row_widths(&self) -> Vec<f32> {
        self.rows()
            .map(|r| Self::span(r).map_or(0.0, |(a, b)| (b - a) as f32 / self.width as f32))
            .collect()
    }

    /// Leftmost and rightmost opaque edges over the rows in `rows`.
    fn extent<'a>(&self, rows: impl Iterator<Item = &'a [bool]>) -> (f32, f32) {
        let (mut left, mut right) = (self.width, 0);
        for (a, b) in rows.filter_map(Self::span) {
            left = left.min(a);
            right = right.max(b);
        }
        (
            left as f32 / self.width as f32,
            right as f32 / self.width as f32,
        )
    }

    /// Lowest and one-past-highest opaque rows, counted from the ground.
    fn vertical(&self) -> (usize, usize) {
        let has = |r: &[bool]| r.contains(&true);
        let low = self.rows().position(has).unwrap_or(0);
        let count = self.height;
        let high = count
            - self
                .opaque
                .chunks_exact(self.width)
                .position(has)
                .unwrap_or(0);
        (low, high)
    }

    /// The share of the canvas height from the ground to the highest opaque
    /// pixel.
    pub fn top(&self) -> f32 {
        self.vertical().1 as f32 / self.height as f32
    }

    /// Outline width ÷ height above the ground.
    pub fn aspect(&self) -> f32 {
        let (left, right) = self.extent(self.rows());
        (right - left) / self.top()
    }

    pub fn framing(&self) -> Framing {
        let (low, high) = self.vertical();
        let band = ((self.height as f32 * BASE_BAND) as usize).max(4);
        let (left, right) = self.extent(self.rows());
        let (base_left, base_right) = self.extent(self.rows().skip(low).take(band));
        let height_fill = (high - low) as f32 / self.height as f32;
        Framing {
            bottom_gap: low as f32 / self.height as f32,
            outline_offset: (left + right) * 0.5 - 0.5,
            base_offset: (base_left + base_right) * 0.5 - 0.5,
            base_width: base_right - base_left,
            outline_fill: (right - left).max(height_fill),
            axis_fill: (high as f32 / self.height as f32).max(2.0 * (0.5 - left).max(right - 0.5)),
        }
    }

    /// The share of the canvas that is opaque.
    pub fn opaque_share(&self) -> f32 {
        self.opaque.iter().filter(|o| **o).count() as f32 / self.opaque.len() as f32
    }

    /// `values` averaged over `bands` equal slices.
    fn banded(values: &[f32], bands: usize) -> Vec<f32> {
        let n = values.len();
        (0..bands)
            .map(|i| {
                let a = i * n / bands;
                let b = ((i + 1) * n / bands).max(a + 1).min(n);
                values[a.min(n - 1)..b].iter().sum::<f32>() / (b - a.min(n - 1)) as f32
            })
            .collect()
    }

    fn crown_base(&self, widths: &[f32]) -> f32 {
        let widest = widths.iter().copied().fold(0.0, f32::max);
        widths
            .iter()
            .position(|w| *w >= CROWN_FRACTION * widest)
            .unwrap_or(0) as f32
            / self.height as f32
    }

    /// The outline measures of `other` against `self` as the reference.
    pub fn outline(&self, other: &Self, bands: usize) -> Outline {
        let (mine, theirs) = (self.row_widths(), other.row_widths());
        let (a, b) = (Self::banded(&mine, bands), Self::banded(&theirs, bands));
        let wide = |s: &Self| {
            let (l, r) = s.extent(s.rows());
            r - l
        };
        let relative = |reference: f32, value: f32| (value - reference).abs() / reference;
        Outline {
            profile: a.iter().zip(&b).map(|(x, y)| (x - y).abs()).sum::<f32>()
                / a.iter().sum::<f32>(),
            height: relative(self.top(), other.top()),
            width: relative(wide(self), wide(other)),
            crown_base: (self.crown_base(&mine) - other.crown_base(&theirs)).abs(),
            cover: relative(self.opaque_share(), other.opaque_share()),
        }
    }

    /// How the opaque area spreads over height, then over distance from the
    /// trunk axis (both sides folded together): `2 * bands` values.
    pub fn spread(&self, bands: usize) -> Vec<f32> {
        let columns = bands * 2;
        let (mut cells, mut totals) = (vec![0u32; bands * columns], vec![0u32; bands * columns]);
        for (y, row) in self.opaque.chunks_exact(self.width).enumerate() {
            let band = y * bands / self.height;
            for (x, opaque) in row.iter().enumerate() {
                let cell = band * columns + x * columns / self.width;
                totals[cell] += 1;
                cells[cell] += u32::from(*opaque);
            }
        }
        let share: Vec<f32> = cells
            .iter()
            .zip(&totals)
            .map(|(c, t)| *c as f32 / (*t).max(1) as f32)
            .collect();
        let mut out: Vec<f32> = share
            .chunks_exact(columns)
            .map(|r| r.iter().sum::<f32>() / columns as f32)
            .collect();
        out.extend((0..bands).map(|radius| {
            share
                .chunks_exact(columns)
                .map(|r| r[bands - 1 - radius] + r[bands + radius])
                .sum::<f32>()
                / columns as f32
        }));
        out
    }
}

/// Σ |difference| ÷ Σ of both, between two [`Silhouette::spread`] vectors.
pub fn spread_distance(a: &[f32], b: &[f32]) -> f32 {
    let difference: f32 = a.iter().zip(b).map(|(x, y)| (x - y).abs()).sum();
    difference / (a.iter().sum::<f32>() + b.iter().sum::<f32>()).max(f32::EPSILON)
}

/// The species a model's file stem names: the `tree` / `shrub` prefix and the
/// season and growth-form suffixes removed. A name rule only; near-copies
/// under different names are found from their settings.
pub fn species_name(stem: &str) -> String {
    const PREFIXES: [&str; 2] = ["tree", "shrub"];
    const MARKS: [&str; 4] = ["ms14", "cp", "gc", "generic"];
    const SUFFIXES: [&str; 19] = [
        "snow", "su", "fa", "wi", "sn", "forest", "free", "young", "sapling", "unique", "small",
        "large", "leaves", "all", "fg", "burnt", "bush", "pink", "blue",
    ];
    let mut name = stem.to_ascii_lowercase();
    // The Shivering Isles numbered plants are one family each.
    for family in ["dbush", "dtree", "maniabush", "maniatree"] {
        if name.starts_with(family) {
            return family.to_owned();
        }
    }
    for prefix in PREFIXES {
        if let Some(rest) = name.strip_prefix(prefix) {
            name = rest.to_owned();
            break;
        }
    }
    for mark in MARKS {
        if let Some(rest) = name.strip_prefix(mark) {
            name = rest.to_owned();
            break;
        }
    }
    loop {
        let before = name.len();
        let digits = name.trim_end_matches(|c: char| c.is_ascii_digit()).len();
        name.truncate(digits);
        if let Some(rest) = SUFFIXES
            .iter()
            .find_map(|s| name.strip_suffix(s))
            .filter(|rest| !rest.is_empty())
        {
            name = rest.to_owned();
        }
        if name.len() == before {
            return name;
        }
    }
}

/// A stem without its season suffix, so season forms compare equal.
pub fn without_season(stem: &str) -> &str {
    ["snow", "su", "fa", "wi"]
        .iter()
        .find_map(|s| stem.strip_suffix(s))
        .unwrap_or(stem)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A 16×16 canvas from rectangles `(x0, y0_from_ground, x1, y1_from_ground)`.
    fn canvas(rects: &[(usize, usize, usize, usize)]) -> Silhouette {
        let mut alpha = vec![0u8; 256];
        for &(x0, y0, x1, y1) in rects {
            for y in y0..y1 {
                for x in x0..x1 {
                    alpha[(15 - y) * 16 + x] = 255;
                }
            }
        }
        Silhouette::from_alpha(16, 16, &alpha).expect("opaque")
    }

    #[test]
    fn framing_finds_the_trunk_axis_of_a_lopsided_tree() {
        // A centred trunk under a crown reaching only to the right.
        let tree = canvas(&[(7, 0, 9, 8), (7, 8, 16, 16)]);
        let f = tree.framing();
        assert_eq!(f.bottom_gap, 0.0);
        assert_eq!(f.base_offset, 0.0);
        assert_eq!(f.base_width, 0.125);
        assert!(f.outline_offset > 0.2, "{f:?}");
        assert_eq!(f.axis_fill, 1.0);
    }

    #[test]
    fn a_silhouette_matches_itself_and_a_different_one_does_not() {
        let tall = canvas(&[(7, 0, 9, 16)]);
        let wide = canvas(&[(0, 0, 16, 4)]);
        assert_eq!(tall.outline(&tall, 8).values(), [0.0; 5]);
        assert!(tall.outline(&tall, 8).within([0.0; 5]));
        assert!(!tall.outline(&wide, 8).within([0.2; 5]));
        assert_eq!(spread_distance(&tall.spread(4), &tall.spread(4)), 0.0);
        assert!(spread_distance(&tall.spread(4), &wide.spread(4)) > 0.3);
    }

    #[test]
    fn spread_folds_the_two_sides_of_the_trunk_together() {
        let left = canvas(&[(0, 0, 4, 16)]);
        let right = canvas(&[(12, 0, 16, 16)]);
        assert_eq!(left.spread(4), right.spread(4));
    }

    #[test]
    fn from_alpha_rejects_empty_and_misshapen_input() {
        assert_eq!(Silhouette::from_alpha(2, 2, &[0; 4]), None);
        assert_eq!(Silhouette::from_alpha(2, 2, &[255; 3]), None);
        assert_eq!(Silhouette::from_alpha(0, 0, &[]), None);
    }

    #[test]
    fn species_names_drop_prefix_season_and_form() {
        for (stem, species) in [
            ("treesugarmapleforest01fa", "sugarmaple"),
            ("sugarmaple01", "sugarmaple"),
            ("treems14willowoakyoungsu", "willowoak"),
            ("shrubgenericinkberrysu", "inkberry"),
            ("shrubenglishhollysnow", "englishholly"),
            ("treecpginkgo", "ginkgo"),
            ("euonymusbush01", "euonymus"),
            ("shrubazaleapinksu", "azalea"),
            ("dbush15", "dbush"),
            ("dtree01leaves", "dtree"),
        ] {
            assert_eq!(species_name(stem), species, "{stem}");
        }
        assert_eq!(without_season("treeeasthemlocksnow"), "treeeasthemlock");
    }
}
