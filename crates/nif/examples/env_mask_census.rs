//! Compare the inline NIF classifier with and without the environment-mask
//! roughness ceiling. Counts are per imported shape in each archive, not per
//! placed reference. Shapes declaring a material sidecar are tallied separately
//! because external material resolution can replace their NIF scalars.
//!
//! cargo run --release -p byroredux-nif --example env_mask_census -- <BSA or BA2>...
//!
//! V14 (reference-lighting PRD, #7784): with `--textures <BSA>` (repeatable)
//! it also counts, per texture-path category, the `legacy_no_signal` shapes by
//! what their normal map's alpha carries (the specular mask, RLT-IBL-012), and
//! buckets each decoded alpha's mean. Counts are per imported shape and per
//! mip 0, like the rest of this census. `--alpha-of <file.dds>` prints one
//! texture's alpha statistics, the cross-check for the decoder.
//! `--list-high <category>` also lists, for that path category, the base
//! textures of the shapes whose mask mean is 0.65 or more (the V14 follow-up
//! on `other`). `--list-mean <path word>` (repeatable) prints each matching
//! base texture's normal map and mask mean, to name A20's control regions.
//!
//! cargo run --release -p byroredux-nif --example env_mask_census -- \
//!     --textures "Fallout - Textures.bsa" --textures "Fallout - Textures2.bsa" \
//!     "Fallout - Meshes.bsa"

use std::{
    collections::{BTreeMap, HashMap},
    path::Path,
};

use byroredux_bsa::{Ba2Archive, BsaArchive};
use byroredux_core::{
    ecs::components::material::{
        PbrClassifierInputs, PbrRoute, classify_pbr_keyword, classify_pbr_keyword_routed,
    },
    string::StringPool,
};
use byroredux_nif::{corpus::is_nif_entry, import::import_nif, parse_nif};

#[derive(Default)]
struct Counts {
    shapes: usize,
    mask_and_scale: usize,
    reflective_before: usize,
    changed: usize,
    newly_reflective: usize,
}

/// What a normal map's alpha carries, read from the DDS header and mip 0.
#[derive(Clone, Copy)]
enum Alpha {
    /// The format has no alpha channel (BC1, BC4, BC5, RGB-only).
    NoChannel,
    /// An alpha format this census does not decode (BC7, odd bit depths).
    Undecoded,
    Decoded {
        min: u8,
        max: u8,
        mean: f32,
    },
}

fn u32_at(data: &[u8], offset: usize) -> Option<u32> {
    Some(u32::from_le_bytes(
        data.get(offset..offset + 4)?.try_into().ok()?,
    ))
}

/// The eight alpha values a BC3 block's two endpoints span (BC4 rules).
fn bc3_alpha_table(a0: u8, a1: u8) -> [u8; 8] {
    let (f0, f1) = (f32::from(a0), f32::from(a1));
    let mut t = [a0, a1, 0, 0, 0, 0, 0, 0];
    if a0 > a1 {
        for i in 1..7 {
            t[i + 1] = ((f0 * (7 - i) as f32 + f1 * i as f32) / 7.0).round() as u8;
        }
    } else {
        for i in 1..5 {
            t[i + 1] = ((f0 * (5 - i) as f32 + f1 * i as f32) / 5.0).round() as u8;
        }
        t[6] = 0;
        t[7] = 255;
    }
    t
}

/// Alpha statistics of mip 0 of a DDS file.
fn dds_alpha(data: &[u8]) -> Option<Alpha> {
    if data.get(0..4)? != b"DDS " {
        return None;
    }
    let (height, width) = (u32_at(data, 12)? as usize, u32_at(data, 16)? as usize);
    if width == 0 || height == 0 || width > 16384 || height > 16384 {
        return None;
    }
    let (pf_flags, fourcc) = (u32_at(data, 80)?, data.get(84..88)?);
    let (bit_count, a_mask) = (u32_at(data, 88)?, u32_at(data, 104)?);
    #[derive(PartialEq)]
    enum Coding {
        Bc2,
        Bc3,
        Bgra32,
    }
    let (coding, body) = if pf_flags & 0x4 != 0 {
        match fourcc {
            b"DXT3" => (Coding::Bc2, 128),
            b"DXT5" => (Coding::Bc3, 128),
            b"DX10" => match u32_at(data, 128)? {
                74 | 75 => (Coding::Bc2, 148),
                77 | 78 => (Coding::Bc3, 148),
                98 | 99 => return Some(Alpha::Undecoded),
                28 | 29 | 87 | 91 => (Coding::Bgra32, 148),
                _ => return Some(Alpha::NoChannel),
            },
            _ => return Some(Alpha::NoChannel),
        }
    } else if a_mask != 0 && bit_count == 32 {
        (Coding::Bgra32, 128)
    } else if a_mask != 0 {
        return Some(Alpha::Undecoded);
    } else {
        return Some(Alpha::NoChannel);
    };
    let (mut min, mut max, mut sum, mut count) = (255u8, 0u8, 0u64, 0u64);
    let mut take = |a: u8| {
        min = min.min(a);
        max = max.max(a);
        sum += u64::from(a);
        count += 1;
    };
    let pixels = data.get(body..)?;
    match coding {
        Coding::Bgra32 => {
            let shift = if a_mask == 0 || pf_flags & 0x4 != 0 {
                24
            } else {
                a_mask.trailing_zeros()
            };
            for px in pixels.as_chunks::<4>().0.iter().take(width * height) {
                take((u32::from_le_bytes(*px) >> shift) as u8);
            }
            if count as usize != width * height {
                return None;
            }
        }
        Coding::Bc2 | Coding::Bc3 => {
            let blocks = width.div_ceil(4) * height.div_ceil(4);
            for block in pixels.as_chunks::<16>().0.iter().take(blocks) {
                if coding == Coding::Bc2 {
                    for byte in &block[..8] {
                        take((byte & 0xF) * 17);
                        take((byte >> 4) * 17);
                    }
                } else {
                    let table = bc3_alpha_table(block[0], block[1]);
                    let bits = block[2..8]
                        .iter()
                        .enumerate()
                        .fold(0u64, |acc, (i, b)| acc | u64::from(*b) << (8 * i));
                    for texel in 0..16 {
                        take(table[((bits >> (3 * texel)) & 7) as usize]);
                    }
                }
            }
            if (count as usize) < blocks * 16 {
                return None;
            }
        }
    }
    Some(Alpha::Decoded {
        min,
        max,
        mean: sum as f32 / count as f32 / 255.0,
    })
}

/// V14's texture-path split: where a shape's base texture lives, by path word.
fn path_category(path: &str) -> &'static str {
    let p = path.to_ascii_lowercase().replace('/', "\\");
    let has = |words: &[&str]| words.iter().any(|w| p.contains(w));
    if has(&["hair", "beard", "eyebrow", "eyelash"]) {
        "hair"
    } else if p.contains("\\characters\\")
        && has(&[
            "skin", "head", "hand", "body", "foot", "feet", "torso", "face",
        ])
    {
        "skin"
    } else if has(&["\\armor\\", "\\clothes\\", "\\clothing\\", "\\characters\\"]) {
        "clothing"
    } else if has(&["\\creatures\\"]) {
        "creatures"
    } else if has(&["\\weapons\\"]) {
        "weapons"
    } else if has(&["\\vehicles\\"]) {
        "vehicles"
    } else if has(&["\\architecture\\", "\\dungeons\\", "\\interiors\\"]) {
        "architecture"
    } else if has(&["\\clutter\\", "\\furniture\\"]) {
        "clutter"
    } else if has(&["\\landscape\\", "\\plants\\", "\\trees\\"]) {
        "landscape"
    } else {
        "other"
    }
}

/// The five mean-alpha buckets V14 reports, as upper bounds (exclusive).
const MEAN_BUCKETS: [f32; 4] = [0.05, 0.15, 0.35, 0.65];

#[derive(Default)]
struct MaskRow {
    shapes: usize,
    mean_buckets: [usize; 5],
}

/// V14 state: the texture archives, a per-path alpha cache, and the rows.
struct MaskCensus {
    textures: Vec<BsaArchive>,
    cache: HashMap<String, Option<Alpha>>,
    rows: BTreeMap<(&'static str, &'static str), MaskRow>,
    no_signal: usize,
    parallax_alpha: usize,
    /// RLT-IBL-012: shapes that author a separate height (parallax) map, and of those the
    /// ones whose normal alpha is a varying mask, which `bind_legacy_mask_maps` skips.
    height: usize,
    height_masked: usize,
    /// Their (base texture, normal map) pairs, with shape counts.
    height_masked_textures: BTreeMap<(String, String), usize>,
    /// `--list-high`: the category to list, and its high-mean base textures.
    list_category: Option<String>,
    high: HashMap<String, usize>,
    /// `--list-mean`: path words, and each matching (base, normal) pair's shapes and mean.
    watch: Vec<String>,
    watched: BTreeMap<(String, String), (usize, f32)>,
}

/// A mask mean at or above this is the top bucket of [`MEAN_BUCKETS`].
const HIGH_MEAN: f32 = MEAN_BUCKETS[3];

impl MaskCensus {
    fn alpha(&mut self, path: &str) -> Option<Option<Alpha>> {
        if let Some(hit) = self.cache.get(path) {
            return Some(*hit);
        }
        let bytes = self.textures.iter().find_map(|a| a.extract(path).ok())?;
        let alpha = dds_alpha(&bytes);
        self.cache.insert(path.to_string(), alpha);
        Some(alpha)
    }

    fn record(
        &mut self,
        category: &'static str,
        base: &str,
        normal: Option<&str>,
        parallax_alpha: bool,
        has_height: bool,
    ) {
        self.no_signal += 1;
        if parallax_alpha {
            // The normal's alpha is the parallax height, not a specular mask
            // (`normal_alpha_spec_binding_applies`).
            self.parallax_alpha += 1;
            return;
        }
        let (state, mean) = match normal.map(|path| self.alpha(path)) {
            None => ("no_normal_map", None),
            Some(None) => ("normal_not_in_archives", None),
            Some(Some(None)) => ("unreadable_dds", None),
            Some(Some(Some(Alpha::NoChannel))) => ("no_alpha_channel", None),
            Some(Some(Some(Alpha::Undecoded))) => ("alpha_undecoded", None),
            Some(Some(Some(Alpha::Decoded { min, max, mean }))) => match (min == max, max == 255) {
                (true, true) => ("alpha_flat_opaque", None),
                (true, false) => ("alpha_flat_other", None),
                _ => ("alpha_varying", Some(mean)),
            },
        };
        if has_height {
            self.height += 1;
            if let (Some(_), Some(normal)) = (mean, normal) {
                self.height_masked += 1;
                *self
                    .height_masked_textures
                    .entry((base.to_ascii_lowercase(), normal.to_ascii_lowercase()))
                    .or_default() += 1;
            }
        }
        if let (Some(mean), Some(normal)) = (mean, normal) {
            let base = base.to_ascii_lowercase();
            if self.watch.iter().any(|word| base.contains(word.as_str())) {
                self.watched.entry((base, normal.to_string())).or_insert((0, mean)).0 += 1;
            }
        }
        if mean.is_some_and(|mean| mean >= HIGH_MEAN)
            && self.list_category.as_deref() == Some(category)
        {
            *self.high.entry(base.to_ascii_lowercase()).or_default() += 1;
        }
        let row = self.rows.entry((category, state)).or_default();
        row.shapes += 1;
        if let Some(mean) = mean {
            row.mean_buckets[MEAN_BUCKETS.iter().position(|b| mean < *b).unwrap_or(4)] += 1;
        }
    }
}

fn scan(
    entries: Vec<&str>,
    mut extract: impl FnMut(&str) -> Option<Vec<u8>>,
    counts: &mut BTreeMap<(u32, bool), Counts>,
    mut masks: Option<&mut MaskCensus>,
) {
    let (mut parsed, mut skipped) = (0, 0);
    for path in entries.into_iter().filter(|path| is_nif_entry(path)) {
        let Some(scene) = extract(path).and_then(|bytes| parse_nif(&bytes).ok()) else {
            skipped += 1;
            continue;
        };
        parsed += 1;
        let mut pool = StringPool::new();
        for mesh in import_nif(&scene, &mut pool) {
            let mat = mesh.material;
            let row = counts
                .entry((mat.material_kind, mat.material_path.is_some()))
                .or_default();
            row.shapes += 1;
            let inputs = PbrClassifierInputs {
                texture_path: mat.textures.base_color.and_then(|key| pool.resolve(key)),
                glossiness: mat.glossiness,
                env_map_scale: mat.env_map_scale,
                has_normal_map: mat.textures.normal.is_some(),
                specular_color: mat.specular_color,
                specular_authored: mat.specular_authored,
                has_gloss_map: mat.textures.smooth_spec.is_some(),
                has_env_mask: false,
            };
            if let Some(masks) = masks.as_deref_mut()
                && mat.material_kind < 100
                && mat.material_path.is_none()
                && classify_pbr_keyword_routed(PbrClassifierInputs {
                    has_env_mask: mat.textures.environment_mask.is_some(),
                    ..inputs
                })
                .1 == PbrRoute::NoSignal
            {
                masks.record(
                    path_category(inputs.texture_path.unwrap_or("")),
                    inputs.texture_path.unwrap_or(""),
                    mat.textures.normal.and_then(|key| pool.resolve(key)),
                    mat.parallax_height_in_alpha,
                    mat.textures.height.is_some(),
                );
            }
            if mat.env_map_scale <= 0.3 || mat.textures.environment_mask.is_none() {
                continue;
            }
            row.mask_and_scale += 1;
            let before = classify_pbr_keyword(inputs).roughness;
            let after = classify_pbr_keyword(PbrClassifierInputs {
                has_env_mask: true,
                ..inputs
            })
            .roughness;
            row.reflective_before += usize::from(before < 0.6);
            row.changed += usize::from(after < before);
            row.newly_reflective += usize::from(before >= 0.6 && after < 0.6);
        }
    }
    println!("# parsed={parsed} skipped={skipped}");
}

fn main() {
    let mut args = std::env::args().skip(1);
    let (mut paths, mut texture_paths) = (Vec::new(), Vec::new());
    let (mut list_category, mut watch) = (None, Vec::new());
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--textures" => texture_paths.push(args.next().expect("--textures <BSA>")),
            "--list-mean" => watch.push(args.next().expect("--list-mean <path word>").to_ascii_lowercase()),
            "--list-high" => list_category = Some(args.next().expect("--list-high <category>")),
            "--alpha-of" => {
                let file = args.next().expect("--alpha-of <file.dds>");
                match dds_alpha(&std::fs::read(&file).expect("read DDS")) {
                    Some(Alpha::Decoded { min, max, mean }) => {
                        println!("{file}\tmin={min}\tmax={max}\tmean={mean:.4}")
                    }
                    Some(Alpha::NoChannel) => println!("{file}\tno alpha channel"),
                    Some(Alpha::Undecoded) => println!("{file}\talpha format not decoded"),
                    None => println!("{file}\tunreadable"),
                }
                return;
            }
            _ => paths.push(arg),
        }
    }
    assert!(
        !paths.is_empty(),
        "usage: env_mask_census [--textures <BSA>]... <BSA or BA2>... | --alpha-of <file.dds>"
    );
    let mut masks = (!texture_paths.is_empty()).then(|| MaskCensus {
        textures: texture_paths
            .iter()
            .map(|path| BsaArchive::open(path).expect("open texture BSA"))
            .collect(),
        cache: HashMap::new(),
        rows: BTreeMap::new(),
        no_signal: 0,
        parallax_alpha: 0,
        height: 0,
        height_masked: 0,
        height_masked_textures: BTreeMap::new(),
        list_category,
        high: HashMap::new(),
        watch,
        watched: BTreeMap::new(),
    });
    let mut counts = BTreeMap::new();
    for path in &paths {
        println!("# {path}");
        let extension = Path::new(path).extension().and_then(|ext| ext.to_str());
        if extension.is_some_and(|ext| ext.eq_ignore_ascii_case("ba2")) {
            let archive = Ba2Archive::open(path).expect("open BA2");
            scan(
                archive.list_files(),
                |name| archive.extract(name).ok(),
                &mut counts,
                masks.as_mut(),
            );
        } else {
            let archive = BsaArchive::open(path).expect("open BSA");
            scan(
                archive.list_files(),
                |name| archive.extract(name).ok(),
                &mut counts,
                masks.as_mut(),
            );
        }
    }
    println!(
        "kind\tsidecar_declared\tshapes\tmask_and_scale\treflective_before\troughness_changed\tnewly_reflective"
    );
    for ((kind, sidecar), row) in counts {
        println!(
            "{kind}\t{sidecar}\t{}\t{}\t{}\t{}\t{}",
            row.shapes,
            row.mask_and_scale,
            row.reflective_before,
            row.changed,
            row.newly_reflective
        );
    }
    if let Some(masks) = masks {
        println!(
            "# V14: {} legacy_no_signal shapes; {} read their normal alpha as parallax height (not a mask)",
            masks.no_signal, masks.parallax_alpha
        );
        println!(
            "# RLT-IBL-012: {} of them author a separate height map, {} of those with a varying normal alpha",
            masks.height, masks.height_masked
        );
        for ((base, normal), shapes) in &masks.height_masked_textures {
            println!("height_masked\t{shapes}\t{base}\t{normal}");
        }
        println!(
            "category\tmask_state\tshapes\tmean<0.05\tmean<0.15\tmean<0.35\tmean<0.65\tmean>=0.65"
        );
        for ((category, state), row) in &masks.rows {
            let b = row.mean_buckets;
            println!(
                "{category}\t{state}\t{}\t{}\t{}\t{}\t{}\t{}",
                row.shapes, b[0], b[1], b[2], b[3], b[4]
            );
        }
        for ((base, normal), (shapes, mean)) in &masks.watched {
            println!("mean\t{shapes}\t{mean:.3}\t{base}\t{normal}");
        }
        if let Some(category) = &masks.list_category {
            let mut high: Vec<_> = masks.high.iter().collect();
            high.sort_by(|a, b| b.1.cmp(a.1).then(a.0.cmp(b.0)));
            println!("# high-mean (>= {HIGH_MEAN}) base textures in '{category}': shapes\tbase texture");
            for (path, shapes) in high {
                println!("high\t{shapes}\t{path}");
            }
        }
    }
}
