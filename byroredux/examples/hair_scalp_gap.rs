//! How far hair cards sit from the head under them (PRD `hair-shading` HAIR-SHD-010, #7774): the
//! gap a shadow ray has to resolve for a card to shadow the skin.
//!
//! Two sources of "a head with its hair", one per kind of game:
//!
//! - `--worn <Master.esm>` (Fallout 3 / New Vegas): every hair model an adult human NPC wears,
//!   against the unmorphed head of that sex, plus the brow and beard meshes of the hair folder.
//! - `--facegen <plugin.esm>` (Skyrim): the pre-baked heads, which hold head and hair together.
//!   One file per distinct set of shape names is measured.
//!
//! Each hair vertex and triangle centroid is measured to the nearest point of the head, signed by
//! the head's vertex normals. Points whose nearest head point is on an open rim (hair hanging past
//! the neck) are left out. Distances are in game units.
//!
//! ```text
//! cargo run --release -p byroredux --example hair_scalp_gap -- --worn <esm> <meshes.bsa>...
//! cargo run --release -p byroredux --example hair_scalp_gap -- --facegen <esm> <meshes.bsa>...
//! ```

mod hair_census;

use byroredux_core::math::{Quat, Vec3};
use byroredux_core::string::StringPool;
use byroredux_nif::import::import_nif;
use hair_census::{Archive, Materials, Records, classed, rooted, shapes};
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::Path;

/// Points farther than this from the head are hanging hair, not a card lying on the skin.
const NEAR: f32 = 3.0;
/// The ray origin's offset is this share of the largest coordinate relative to the render origin
/// (`include/ray_origin.glsl`): the values at 1,000 units and at one 4,096-unit cell.
const OFFSETS: [f32; 2] = [0.0305, 0.125];

struct Part {
    name: String,
    hair: bool,
    positions: Vec<Vec3>,
    normals: Vec<Vec3>,
    triangles: Vec<[usize; 3]>,
}

fn parts(archives: &[Archive], materials: &mut Materials, model: &str) -> Vec<Part> {
    let Some(scene) = archives
        .iter()
        .find_map(|a| a.extract(model))
        .and_then(|bytes| byroredux_nif::parse_nif(&bytes).ok())
    else {
        return Vec::new();
    };
    // No head-part records: the Fallout 4 record rule of `classed` is not needed here.
    let hair: BTreeSet<String> = shapes(&scene, materials)
        .into_iter()
        .filter(|(_, shape)| classed(shape, scene.bsver, model, &Records::default()))
        .map(|(name, _)| name)
        .collect();
    let mut pool = StringPool::new();
    import_nif(&scene, &mut pool)
        .into_iter()
        .map(|mesh| {
            let name = mesh.name.as_deref().unwrap_or("").to_string();
            let rotation = Quat::from_array(mesh.rotation);
            // Skinned geometry ignores its node's transform: the head shapes carry a node offset
            // at head height that their vertices, like the hair's, are not authored against.
            let offset = if mesh.skin.is_some() { Vec3::ZERO } else { Vec3::from_array(mesh.translation) };
            Part {
                hair: hair.contains(&name),
                positions: mesh
                    .positions
                    .iter()
                    .map(|p| offset + rotation * (Vec3::from_array(*p) * mesh.scale))
                    .collect(),
                normals: mesh.normals.iter().map(|n| rotation * Vec3::from_array(*n)).collect(),
                triangles: mesh
                    .indices
                    .as_chunks::<3>()
                    .0
                    .iter()
                    .map(|t| t.map(|i| i as usize))
                    .collect(),
                name,
            }
        })
        .collect()
}

/// A head with the edges of its open rims, found by welding vertices at one position.
struct Head {
    part: Part,
    rim_edges: BTreeSet<(usize, usize)>,
    welded: Vec<usize>,
}

impl Head {
    fn new(part: Part) -> Self {
        let mut first: HashMap<[i64; 3], usize> = HashMap::new();
        let welded: Vec<usize> = part
            .positions
            .iter()
            .enumerate()
            .map(|(i, p)| *first.entry(p.to_array().map(|v| (v * 1000.0).round() as i64)).or_insert(i))
            .collect();
        let mut uses: HashMap<(usize, usize), usize> = HashMap::new();
        for t in &part.triangles {
            for k in 0..3 {
                let (a, b) = (welded[t[k]], welded[t[(k + 1) % 3]]);
                *uses.entry((a.min(b), a.max(b))).or_default() += 1;
            }
        }
        let rim_edges = uses.into_iter().filter(|(_, n)| *n == 1).map(|(e, _)| e).collect();
        Self { part, rim_edges, welded }
    }

    /// Signed distance from `p`, or `None` when the nearest head point lies on a rim.
    fn gap(&self, p: Vec3) -> Option<f32> {
        let mut best = (f32::MAX, Vec3::ZERO, [0.0f32; 3], [0usize; 3]);
        for t in &self.part.triangles {
            let [a, b, c] = t.map(|i| self.part.positions[i]);
            let (point, weights) = closest(p, a, b, c);
            let distance = (p - point).length_squared();
            if distance < best.0 {
                best = (distance, point, weights, *t);
            }
        }
        let (distance, point, weights, t) = best;
        for k in 0..3 {
            // The nearest point is on the edge opposite corner `k`.
            if weights[k] <= 1e-5 {
                let (a, b) = (self.welded[t[(k + 1) % 3]], self.welded[t[(k + 2) % 3]]);
                if self.rim_edges.contains(&(a.min(b), a.max(b))) {
                    return None;
                }
            }
        }
        let normal: Vec3 = (0..3).map(|k| self.part.normals[t[k]] * weights[k]).sum();
        let distance = distance.sqrt();
        Some(if (p - point).dot(normal) < 0.0 { -distance } else { distance })
    }
}

/// The closest point of triangle `abc` to `p` and its barycentric weights
/// (Ericson, *Real-Time Collision Detection*, §5.1.5).
fn closest(p: Vec3, a: Vec3, b: Vec3, c: Vec3) -> (Vec3, [f32; 3]) {
    let (ab, ac, ap) = (b - a, c - a, p - a);
    let (d1, d2) = (ab.dot(ap), ac.dot(ap));
    if d1 <= 0.0 && d2 <= 0.0 {
        return (a, [1.0, 0.0, 0.0]);
    }
    let bp = p - b;
    let (d3, d4) = (ab.dot(bp), ac.dot(bp));
    if d3 >= 0.0 && d4 <= d3 {
        return (b, [0.0, 1.0, 0.0]);
    }
    let vc = d1 * d4 - d3 * d2;
    if vc <= 0.0 && d1 >= 0.0 && d3 <= 0.0 {
        let v = d1 / (d1 - d3);
        return (a + ab * v, [1.0 - v, v, 0.0]);
    }
    let cp = p - c;
    let (d5, d6) = (ab.dot(cp), ac.dot(cp));
    if d6 >= 0.0 && d5 <= d6 {
        return (c, [0.0, 0.0, 1.0]);
    }
    let vb = d5 * d2 - d1 * d6;
    if vb <= 0.0 && d2 >= 0.0 && d6 <= 0.0 {
        let w = d2 / (d2 - d6);
        return (a + ac * w, [1.0 - w, 0.0, w]);
    }
    let va = d3 * d6 - d5 * d4;
    if va <= 0.0 && d4 - d3 >= 0.0 && d5 - d6 >= 0.0 {
        let w = (d4 - d3) / ((d4 - d3) + (d5 - d6));
        return (b + (c - b) * w, [0.0, 1.0 - w, w]);
    }
    let denom = 1.0 / (va + vb + vc);
    let (v, w) = (vb * denom, vc * denom);
    (a + ab * v + ac * w, [1.0 - v - w, v, w])
}

fn kind(name: &str) -> &'static str {
    let name = name.to_ascii_lowercase();
    if name.contains("brow") {
        "brows"
    } else if name.contains("beard") || name.contains("mustache") || name.contains("stubble") {
        "beard"
    } else if name.contains("hairline") {
        "hairline"
    } else {
        "hair"
    }
}

#[derive(Default)]
struct Tally {
    shapes: usize,
    gaps: Vec<f32>,
    rim: usize,
}

fn measure(head: &Head, part: &Part, label: &str, out: &mut BTreeMap<&'static str, Tally>) {
    let tally = out.entry(kind(label)).or_default();
    tally.shapes += 1;
    let centroids = part
        .triangles
        .iter()
        .map(|t| t.iter().map(|&i| part.positions[i]).sum::<Vec3>() / 3.0);
    for p in part.positions.iter().copied().chain(centroids) {
        match head.gap(p) {
            Some(gap) => tally.gaps.push(gap),
            None => tally.rim += 1,
        }
    }
}

fn report(out: BTreeMap<&'static str, Tally>) {
    println!("part\tshapes\tpoints\tpast a rim\tinside the head\toutside, within {NEAR}: points\tp1\tp5\tp25\tmedian\tunder {}\tunder {}", OFFSETS[0], OFFSETS[1]);
    for (part, mut tally) in out {
        tally.gaps.sort_by(f32::total_cmp);
        let total = tally.gaps.len();
        let inside = tally.gaps.iter().filter(|g| **g <= 0.0).count();
        let outside: Vec<f32> = tally.gaps.iter().copied().filter(|g| *g > 0.0 && *g <= NEAR).collect();
        let at = |q: f32| outside.get(((outside.len() as f32 - 1.0) * q) as usize).copied().unwrap_or(f32::NAN);
        let share = |n: usize, of: usize| format!("{:.1}%", 100.0 * n as f32 / of.max(1) as f32);
        let under = |limit: f32| share(outside.iter().filter(|g| **g < limit).count(), outside.len());
        println!(
            "{part}\t{}\t{}\t{}\t{}\t{}\t{:.3}\t{:.3}\t{:.3}\t{:.3}\t{}\t{}",
            tally.shapes,
            total + tally.rim,
            tally.rim,
            share(inside, total),
            outside.len(),
            at(0.01),
            at(0.05),
            at(0.25),
            at(0.5),
            under(OFFSETS[0]),
            under(OFFSETS[1]),
        );
    }
}

/// (head model, hair model) for what adult human NPCs wear, and the brow and beard meshes.
fn worn_pairs(master: &str) -> anyhow::Result<BTreeSet<(String, String)>> {
    let index = byroredux_plugin::esm::parse_esm(&std::fs::read(master)?).map_err(|e| anyhow::anyhow!(e))?;
    let head = |female: bool| {
        let file = if female { "headfemale" } else { "headhuman" };
        format!("meshes\\characters\\head\\{file}.nif")
    };
    let mut pairs = BTreeSet::new();
    for npc in index.npcs.values() {
        let Some(race) = index.races.get(&npc.race_form_id) else {
            continue;
        };
        let race = race.editor_id.to_ascii_lowercase();
        // Adult humans: the other races have their own head meshes.
        if ["child", "ghoul", "old"].iter().any(|n| race.contains(n))
            || !["caucasian", "africanamerican", "asian", "hispanic"].iter().any(|n| race.starts_with(n))
        {
            continue;
        }
        let female = npc.acbs_flags & 1 != 0;
        let Some(hair) = npc
            .runtime_facegen
            .as_ref()
            .and_then(|r| r.hair_form_id)
            .and_then(|id| index.hair.get(&id))
            .filter(|h| !h.model_path.is_empty())
        else {
            continue;
        };
        pairs.insert((head(female), rooted(&hair.model_path, "meshes")));
    }
    for (female, file) in [(false, "eyebrowm"), (true, "eyebrowf"), (false, "beardfull"), (false, "beardgoateewide")] {
        pairs.insert((head(female), format!("meshes\\characters\\hair\\{file}.nif")));
    }
    Ok(pairs)
}

fn main() -> anyhow::Result<()> {
    let mut args = std::env::args().skip(1);
    let mode = args.next().unwrap_or_default();
    let master = args.next().unwrap_or_default();
    let paths: Vec<String> = args.collect();
    anyhow::ensure!(
        matches!(mode.as_str(), "--worn" | "--facegen") && !paths.is_empty(),
        "usage: hair_scalp_gap <--worn|--facegen> <Master.esm> <meshes archive>..."
    );
    let archives = paths.iter().map(|p| Archive::open(p)).collect::<anyhow::Result<Vec<_>>>()?;
    let mut materials = Materials::new(Vec::new());
    let mut out = BTreeMap::new();
    let mut measured = 0;
    if mode == "--worn" {
        for (head_model, hair_model) in worn_pairs(&master)? {
            let Some(head) = parts(&archives, &mut materials, &head_model).into_iter().next() else {
                eprintln!("# no head {head_model}");
                continue;
            };
            let head = Head::new(head);
            let file = Path::new(&hair_model.replace('\\', "/"))
                .file_stem()
                .map(|s| s.to_string_lossy().into_owned())
                .unwrap_or_default();
            for part in parts(&archives, &mut materials, &hair_model).iter().filter(|p| p.hair) {
                // A hair NIF carries both a worn-with-hat shape and a bare one.
                if part.name.eq_ignore_ascii_case("hat") {
                    continue;
                }
                measured += 1;
                measure(&head, part, &file, &mut out);
            }
        }
    } else {
        let plugin = Path::new(&master)
            .file_name()
            .map(|n| n.to_string_lossy().to_ascii_lowercase())
            .unwrap_or_default();
        let folder = format!("facegendata\\facegeom\\{plugin}\\");
        let mut files: Vec<String> = archives
            .iter()
            .flat_map(|a| a.list_files())
            .filter(|f| f.to_ascii_lowercase().replace('/', "\\").contains(&folder))
            .map(str::to_string)
            .collect();
        files.sort();
        let mut seen = BTreeSet::new();
        for file in &files {
            let mut found = parts(&archives, &mut materials, file);
            let names: Vec<String> = found.iter().map(|p| p.name.to_ascii_lowercase()).collect();
            if !seen.insert(names) {
                continue;
            }
            let Some(at) = found
                .iter()
                .position(|p| !p.hair && p.name.to_ascii_lowercase().contains("head"))
            else {
                continue;
            };
            let head = Head::new(found.remove(at));
            for part in found.iter().filter(|p| p.hair) {
                measured += 1;
                measure(&head, part, &part.name, &mut out);
            }
        }
        eprintln!("# {} pre-baked heads, {} distinct shape sets", files.len(), seen.len());
    }
    eprintln!("# {measured} hair shapes measured");
    report(out);
    Ok(())
}
