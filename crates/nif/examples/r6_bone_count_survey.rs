//! Bone-count survey — walks a BSA/BA2, parses every NIF, and reports
//! the per-mesh skin-instance bone count distribution. Built during
//! the 2026-05-17 #1135 fix to inform `MAX_BONES_PER_MESH` sizing
//! against real vanilla content rather than a guess.
//!
//! Inspects:
//!   - `NiSkinInstance.bone_refs.len()`           (Oblivion .. Skyrim)
//!   - `BsDismemberSkinInstance.bone_refs.len()`  (FO3 / FNV / Skyrim body parts)
//!   - `BsSkinInstance.bone_refs.len()`           (FO4+ BSTriShape)
//!
//! Usage:
//! ```bash
//! cargo run --release -p byroredux-nif --example r6_bone_count_survey \
//!     -- "/path/to/Fallout4 - Meshes.ba2" ["/path/to/more.ba2" ...] \
//!     [--classes 8,16,32,64,96,144]
//! ```
//!
//! Output: max, p50/p95/p99 + top-20 highest-bone-count NIFs. The max
//! is the value that constrains `MAX_BONES_PER_MESH` — any mesh above
//! the chosen cap renders in bind pose (importer skip-skinning path).
//!
//! Several archives are pooled into one distribution, so a game whose
//! meshes span more than one archive is one run. The run also prints the
//! full bound-bones histogram (`hist: <bones>x<count> ...`) and, for the
//! fixed 144-bone stride and for every `--classes` list, the padding
//! fraction and the skinned capacity the bone budget would hold
//! (bone-palette-packing PRD, Phase 0 / #7673). Those figures weight each
//! skin instance in the archives once; they are not placed-instance
//! weights. The live figure comes from the Phase 1 telemetry (#7674).
//!
//! A second histogram, `hist_actor:`, covers the skin instances whose NIF
//! path has an actor-like directory (`actors`, `characters`, `creatures`,
//! `armor`, `clothes`). A cell's skinned entities are mostly worn bodies
//! and armour, so this subset is closer to the live mix than the whole
//! archive, which counts every prop with a skin.

use byroredux_bsa::{Ba2Archive, BsaArchive};
use byroredux_nif::blocks::skin::{BsDismemberSkinInstance, BsSkinInstance, NiSkinInstance};
use byroredux_nif::parse_nif;
use std::path::Path;

/// `MAX_BONES_PER_MESH` — the fixed stride at HEAD and the largest size
/// class any allocator hands out.
const STRIDE: usize = 144;
/// `MAX_TOTAL_BONES` (`scene_buffer/constants.rs`): the bone budget.
const BONE_BUDGET: usize = 196_608;

/// Smallest class at or above `bones`; a count past the largest class is
/// the importer's skip-skinning case and is not counted by the caller.
fn class_for(classes: &[usize], bones: usize) -> usize {
    classes
        .iter()
        .copied()
        .find(|&c| c >= bones)
        .unwrap_or(STRIDE)
}

/// Padding fraction and skinned capacity for one span-length list over a
/// bound-bones histogram. Capacity assumes the live population has the
/// archive's mix: the budget, less the identity span at palette index 0
/// (one span of the smallest class, so 144 bones under the fixed stride),
/// over the mean reserved length. It ignores per-class fragmentation, so
/// it is an upper bound for a size-class pool.
fn report_layout(label: &str, classes: &[usize], hist: &std::collections::BTreeMap<usize, usize>) {
    let (mut bound, mut reserved, mut n) = (0usize, 0usize, 0usize);
    for (&b, &c) in hist {
        if b == 0 || b > STRIDE {
            continue;
        }
        bound += b * c;
        reserved += class_for(classes, b) * c;
        n += c;
    }
    if n == 0 {
        return;
    }
    let pad = (reserved - bound) as f64 / reserved as f64;
    let mean = reserved as f64 / n as f64;
    let cap = ((BONE_BUDGET - classes[0]) as f64 / mean).floor();
    println!(
        "  {label}: padding {:.1}%  mean span {:.1}  capacity ~{}",
        pad * 100.0,
        mean,
        cap
    );
}

fn main() {
    let mut paths: Vec<String> = Vec::new();
    let mut class_lists: Vec<Vec<usize>> = Vec::new();
    let mut it = std::env::args().skip(1);
    while let Some(a) = it.next() {
        if a == "--classes" {
            let list = it.next().expect("--classes needs a comma list");
            let mut v: Vec<usize> = list
                .split(',')
                .map(|x| x.trim().parse().expect("class length"))
                .collect();
            v.sort_unstable();
            assert_eq!(v.last(), Some(&STRIDE), "largest class must be {STRIDE}");
            class_lists.push(v);
        } else {
            paths.push(a);
        }
    }
    if paths.is_empty() {
        eprintln!("usage: r6_bone_count_survey <bsa-or-ba2>... [--classes a,b,..,144]");
        std::process::exit(2);
    }

    let mut files: Vec<(String, Vec<u8>)> = Vec::new();
    for archive_path in &paths {
        let is_ba2 = Path::new(archive_path)
            .extension()
            .map(|e| e.eq_ignore_ascii_case("ba2"))
            .unwrap_or(false);
        if is_ba2 {
            let arch = Ba2Archive::open(archive_path).expect("open BA2");
            files.extend(
                arch.list_files()
                    .into_iter()
                    .filter(|f| byroredux_nif::corpus::is_nif_entry(f))
                    .filter_map(|f| arch.extract(f).ok().map(|b| (f.to_string(), b))),
            );
        } else {
            let arch = BsaArchive::open(archive_path).expect("open BSA");
            files.extend(
                arch.list_files()
                    .into_iter()
                    .filter(|f| byroredux_nif::corpus::is_nif_entry(f))
                    .filter_map(|f| arch.extract(f).ok().map(|b| (f.to_string(), b))),
            );
        }
    }
    eprintln!("Scanning {} NIF entries...", files.len());

    let mut samples: Vec<(usize, String, &'static str)> = Vec::new();
    for (path, bytes) in &files {
        let Ok(scene) = parse_nif(bytes) else {
            continue;
        };
        for block in &scene.blocks {
            if let Some(s) = block.as_any().downcast_ref::<NiSkinInstance>() {
                samples.push((s.bone_refs.len(), path.clone(), "NiSkin"));
            } else if let Some(s) = block.as_any().downcast_ref::<BsDismemberSkinInstance>() {
                samples.push((s.base.bone_refs.len(), path.clone(), "BsDism"));
            } else if let Some(s) = block.as_any().downcast_ref::<BsSkinInstance>() {
                samples.push((s.bone_refs.len(), path.clone(), "BsSkin"));
            }
        }
    }
    if samples.is_empty() {
        println!("No skin instances found.");
        return;
    }
    samples.sort_by_key(|(n, _, _)| std::cmp::Reverse(*n));

    let total = samples.len();
    let max = samples[0].0;
    let p99 = samples[(total as f64 * 0.01) as usize].0;
    let p95 = samples[(total as f64 * 0.05) as usize].0;
    let p50 = samples[total / 2].0;

    println!("Skin instances surveyed: {}", total);
    println!("  max:   {}", max);
    println!("  p99:   {}", p99);
    println!("  p95:   {}", p95);
    println!("  p50:   {}", p50);
    println!("\nTop 20 by bone count:");
    for (n, path, kind) in samples.iter().take(20) {
        println!("  {:>4}  [{}]  {}", n, kind, path);
    }

    let mut hist: std::collections::BTreeMap<usize, usize> = Default::default();
    let mut hist_actor: std::collections::BTreeMap<usize, usize> = Default::default();
    for (n, path, _) in &samples {
        *hist.entry(*n).or_default() += 1;
        if is_actor_path(path) {
            *hist_actor.entry(*n).or_default() += 1;
        }
    }
    let zero = hist.get(&0).copied().unwrap_or(0);
    println!("\nSkin instances with 0 bones (not counted below): {zero}");
    for (name, h) in [("hist", &hist), ("hist_actor", &hist_actor)] {
        print!("{name}:");
        for (b, c) in h {
            print!(" {b}x{c}");
        }
        println!();
    }
    for (name, h) in [
        ("all skin instances", &hist),
        ("actor-like paths", &hist_actor),
    ] {
        println!("\nLayouts, {name} (asset-weighted, bone budget {BONE_BUDGET}):");
        report_layout(&format!("fixed stride {STRIDE}"), &[STRIDE], h);
        for classes in &class_lists {
            let label = classes
                .iter()
                .map(|c| c.to_string())
                .collect::<Vec<_>>()
                .join("/");
            report_layout(&format!("classes {label}"), classes, h);
        }
    }
}

/// An actor-like directory anywhere in the archive path.
fn is_actor_path(path: &str) -> bool {
    let p = format!("\\{}", path.to_ascii_lowercase().replace('/', "\\"));
    [
        "\\actors\\",
        "\\characters\\",
        "\\creatures\\",
        "\\armor\\",
        "\\clothes\\",
    ]
    .iter()
    .any(|d| p.contains(d))
}
