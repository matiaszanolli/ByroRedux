//! What the games' hair assets give the derived inputs of PRD `hair-shading` (§3.4, §9 Phase 0,
//! acceptance A10, #7774): the cards, the labelled sample chosen from them, and the authored
//! values on classed shapes.
//!
//! A **card** is the glossary's "authored polygon strip or shell": one connected piece of a
//! classed shape, joined where two triangles share a vertex position and UV. A shape is
//! classed by the rules of PRD §5.1 as of revision 7, read from the mesh, its material file and
//! the head-part records. Pre-baked heads are left out; they repeat the source hair meshes.
//!
//! **The sample is fixed by this rule and nothing else**, so that no derivation or labeller
//! picks it (Q11):
//!
//! 1. A card is eligible with at least [`MIN_TRIANGLES`] triangles and a UV area of at least
//!    [`MIN_UV_AREA`] of the texture.
//! 2. Cards with one texture, the same UV rectangle (to 1/128) and the same triangle count are
//!    one card, so a strip reused across meshes counts once.
//! 3. Textures are ordered by the FNV-1a hash of their path, cards within a texture by the hash
//!    of their mesh, shape and UV rectangle; ranks are then dealt one card per texture per
//!    round.
//! 4. Ranks 1 to [`SAMPLE`] are the sample. A card nobody can label is replaced by the next
//!    rank, up to [`SAMPLE`] + [`RESERVE`].
//!
//! ```text
//! cargo run --release -p byroredux --example hair_input_census -- \
//!     [--esm <Master.esm>]... [--materials <archive>]... <meshes.bsa|.ba2>...
//! ```
//!
//! Sample and reserve rows go to stdout as TSV; counts and values go to stderr.

mod hair_census;

use byroredux_core::string::StringPool;
use byroredux_nif::corpus::is_nif_entry;
use byroredux_nif::import::{ImportedMesh, import_nif};
use hair_census::{Archive, Materials, Records, Shape, read_records, rooted, shapes};
use std::collections::{BTreeMap, HashMap};
use std::path::Path;

const MIN_TRIANGLES: usize = 2;
const MIN_UV_AREA: f32 = 0.002;
const SAMPLE: usize = 20;
const RESERVE: usize = 20;
const FIRST_FO4_BSVER: u32 = 130;
const FIRST_FO76_BSVER: u32 = 152;

struct Card {
    texture: String,
    archive: String,
    model: String,
    shape: String,
    island: usize,
    triangles: usize,
    /// `u0, v0, u1, v1` as authored; outside `0..1` where the card tiles.
    rect: [f32; 4],
}

impl Card {
    /// Orders cards whose hashes match, as one mesh path in two archives does.
    fn tie(&self) -> (&str, &str, &str, usize) {
        (&self.model, &self.shape, &self.archive, self.island)
    }
}

/// Stable across toolchains, unlike `DefaultHasher`.
fn fnv1a(text: &str) -> u64 {
    text.bytes().fold(0xcbf2_9ce4_8422_2325, |hash, byte| {
        (hash ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3)
    })
}

fn root(parent: &mut [usize], mut at: usize) -> usize {
    while parent[at] != at {
        parent[at] = parent[parent[at]];
        at = parent[at];
    }
    at
}

/// The connected pieces of a mesh: `(triangle count, UV rectangle, UV area)`.
fn islands(mesh: &ImportedMesh) -> Vec<(usize, [f32; 4], f32)> {
    if mesh.uvs.len() != mesh.positions.len() {
        return Vec::new();
    }
    let mut welded = HashMap::new();
    let vertex: Vec<usize> = mesh
        .positions
        .iter()
        .zip(&mesh.uvs)
        .map(|(p, uv)| {
            let key = (
                p.map(|v| (v * 1.0e4).round() as i64),
                uv.map(|v| (v * 1.0e5).round() as i64),
            );
            let next = welded.len();
            *welded.entry(key).or_insert(next)
        })
        .collect();
    let mut parent: Vec<usize> = (0..welded.len()).collect();
    let triangles: Vec<[usize; 3]> = mesh
        .indices
        .as_chunks::<3>()
        .0
        .iter()
        .filter(|t| t.iter().all(|i| (*i as usize) < vertex.len()))
        .map(|t| [t[0] as usize, t[1] as usize, t[2] as usize])
        .collect();
    for t in &triangles {
        for other in [t[1], t[2]] {
            let a = root(&mut parent, vertex[t[0]]);
            let b = root(&mut parent, vertex[other]);
            parent[a] = b;
        }
    }
    let mut found: BTreeMap<usize, usize> = BTreeMap::new();
    let mut out: Vec<(usize, [f32; 4], f32)> = Vec::new();
    for t in &triangles {
        let key = root(&mut parent, vertex[t[0]]);
        let at = *found.entry(key).or_insert_with(|| {
            out.push((0, [f32::MAX, f32::MAX, f32::MIN, f32::MIN], 0.0));
            out.len() - 1
        });
        let [a, b, c] = t.map(|i| mesh.uvs[i]);
        let island = &mut out[at];
        island.0 += 1;
        for uv in [a, b, c] {
            island.1[0] = island.1[0].min(uv[0]);
            island.1[1] = island.1[1].min(uv[1]);
            island.1[2] = island.1[2].max(uv[0]);
            island.1[3] = island.1[3].max(uv[1]);
        }
        island.2 += ((b[0] - a[0]) * (c[1] - a[1]) - (c[0] - a[0]) * (b[1] - a[1])).abs() * 0.5;
    }
    out
}

/// PRD §5.1 as of revision 7, for one shape of one model.
fn classed(shape: &Shape, bsver: u32, model: &str, records: &Records) -> bool {
    let has = |signal: &str| shape.signals.contains(signal);
    // HAIR-CLS-011: a material file that was read overrules S1 and S11.
    let material_read = shape.material.as_ref().is_some_and(|(_, read)| *read);
    if has("S5") || has("S6") || has("S9") || has("S12") {
        return true;
    }
    if (has("S1") || has("S11")) && !material_read {
        return true;
    }
    // HAIR-CLS-005: Fallout 4 only.
    (FIRST_FO4_BSVER..FIRST_FO76_BSVER).contains(&bsver)
        && (records.extra_models.contains(model)
            || records
                .models
                .get(model)
                .is_some_and(|r| r == "HDPT:3" || r == "HDPT:4"))
}

/// Which of red, green, blue and alpha vary across the shape.
fn varying_channels(mesh: &ImportedMesh) -> String {
    let varies = |c: usize| {
        let (low, high) = mesh
            .colors
            .iter()
            .fold((f32::MAX, f32::MIN), |(l, h), v| (l.min(v[c]), h.max(v[c])));
        high - low > 0.02
    };
    let names: String = "rgba"
        .chars()
        .enumerate()
        .filter(|(c, _)| varies(*c))
        .map(|(_, name)| name)
        .collect();
    if names.is_empty() {
        "none".into()
    } else {
        names
    }
}

fn tally(
    values: &mut BTreeMap<&'static str, BTreeMap<String, usize>>,
    key: &'static str,
    v: String,
) {
    *values.entry(key).or_default().entry(v).or_default() += 1;
}

fn main() -> anyhow::Result<()> {
    let mut masters = Vec::new();
    let mut material_archives = Vec::new();
    let mut meshes = Vec::new();
    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--esm" => masters.push(args.next().expect("--esm needs a path")),
            "--materials" => material_archives.push(Archive::open(
                &args.next().expect("--materials needs a path"),
            )?),
            _ => meshes.push(arg),
        }
    }
    assert!(
        !meshes.is_empty(),
        "usage: hair_input_census [--esm <Master.esm>]... [--materials <ba2>] <meshes archive>..."
    );

    let records = read_records(&masters)?;
    let mut materials = Materials::new(material_archives);
    // Keyed by the rule's step 2.
    let mut cards: HashMap<(String, [i64; 4], usize), (u64, Card)> = HashMap::new();
    let mut values: BTreeMap<&'static str, BTreeMap<String, usize>> = BTreeMap::new();
    let (mut shape_count, mut no_mesh, mut no_texture, mut too_small) = (0, 0, 0, 0);

    for path in &meshes {
        let archive = Archive::open(path)?;
        let archive_name = Path::new(path)
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        for entry in archive.list_files() {
            let model = rooted(entry, "meshes");
            if !is_nif_entry(entry) || model.contains("facegen") {
                continue;
            }
            let Some(scene) = archive
                .extract(entry)
                .and_then(|bytes| byroredux_nif::parse_nif(&bytes).ok())
            else {
                continue;
            };
            let found: Vec<(String, Shape)> = shapes(&scene, &mut materials)
                .into_iter()
                .filter(|(_, shape)| classed(shape, scene.bsver, &model, &records))
                .collect();
            if found.is_empty() {
                continue;
            }
            let mut pool = StringPool::new();
            let imported = import_nif(&scene, &mut pool);
            for (name, shape) in found {
                shape_count += 1;
                let Some(mesh) = imported
                    .iter()
                    .find(|m| m.name.as_deref() == Some(name.as_str()))
                else {
                    no_mesh += 1;
                    continue;
                };
                let facts = shape
                    .material
                    .as_ref()
                    .and_then(|(material, _)| materials.facts(material));
                let material = &mesh.material;
                tally(
                    &mut values,
                    "vertex colour channels that vary",
                    varying_channels(mesh),
                );
                tally(
                    &mut values,
                    "NIF glossiness",
                    format!("{:.2}", material.glossiness),
                );
                tally(
                    &mut values,
                    "NIF specular strength",
                    format!("{:.2}", material.specular_strength),
                );
                if let Some(facts) = &facts {
                    tally(&mut values, "BGSM version", facts.version.to_string());
                    tally(
                        &mut values,
                        "BGSM smoothness",
                        format!("{:.2}", facts.smoothness),
                    );
                    tally(
                        &mut values,
                        "BGSM specular mult",
                        format!("{:.2}", facts.specular_mult),
                    );
                    let flow = if facts.flow.is_empty() {
                        "-"
                    } else {
                        facts.flow.as_str()
                    };
                    tally(&mut values, "BGSM flow_texture", flow.to_ascii_lowercase());
                }
                // A material file's base colour replaces the mesh's.
                let texture = facts
                    .as_ref()
                    .map(|f| f.diffuse.clone())
                    .filter(|d| !d.is_empty())
                    .or_else(|| {
                        material
                            .textures
                            .base_color
                            .and_then(|key| pool.resolve(key))
                            .map(str::to_string)
                    });
                let Some(texture) = texture else {
                    no_texture += 1;
                    continue;
                };
                let texture = rooted(texture.trim_end_matches('\0'), "textures");
                for (island, (triangles, rect, area)) in islands(mesh).into_iter().enumerate() {
                    if triangles < MIN_TRIANGLES || area < MIN_UV_AREA {
                        too_small += 1;
                        continue;
                    }
                    let quantised = rect.map(|v| (v * 128.0).round() as i64);
                    let order = fnv1a(&format!("{model}|{name}|{quantised:?}"));
                    let card = Card {
                        texture: texture.clone(),
                        archive: archive_name.clone(),
                        model: model.clone(),
                        shape: name.clone(),
                        island,
                        triangles,
                        rect,
                    };
                    let key = (texture.clone(), quantised, triangles);
                    let earlier = cards
                        .get(&key)
                        .is_some_and(|(kept, other)| (*kept, other.tie()) <= (order, card.tie()));
                    if !earlier {
                        cards.insert(key, (order, card));
                    }
                }
            }
        }
    }

    let mut by_texture: BTreeMap<(u64, String), Vec<(u64, Card)>> = BTreeMap::new();
    let distinct = cards.len();
    for (order, card) in cards.into_values() {
        by_texture
            .entry((fnv1a(&card.texture), card.texture.clone()))
            .or_default()
            .push((order, card));
    }
    let textures = by_texture.len();
    let mut queues: Vec<Vec<(u64, Card)>> = by_texture.into_values().collect();
    for queue in &mut queues {
        // Popped from the back, so the lowest hash is dealt first.
        queue.sort_by(|a, b| (b.0, b.1.tie()).cmp(&(a.0, a.1.tie())));
    }

    println!("rank\trole\ttexture\tarchive\tmodel\tshape\tisland\ttriangles\tu0\tv0\tu1\tv1");
    let mut rank = 0;
    while rank < SAMPLE + RESERVE && queues.iter().any(|q| !q.is_empty()) {
        for queue in &mut queues {
            if rank == SAMPLE + RESERVE {
                break;
            }
            let Some((_, card)) = queue.pop() else {
                continue;
            };
            rank += 1;
            let role = if rank <= SAMPLE { "sample" } else { "reserve" };
            let [u0, v0, u1, v1] = card.rect;
            println!(
                "{rank}\t{role}\t{}\t{}\t{}\t{}\t{}\t{}\t{u0:.4}\t{v0:.4}\t{u1:.4}\t{v1:.4}",
                card.texture, card.archive, card.model, card.shape, card.island, card.triangles,
            );
        }
    }

    eprintln!(
        "# classed shapes {shape_count} (no imported mesh {no_mesh}, no texture {no_texture}), \
         distinct cards {distinct} on {textures} textures, islands below the size rule {too_small}, \
         materials missing {}",
        materials.missing
    );
    for (key, counts) in values {
        let mut top: Vec<(String, usize)> = counts.into_iter().collect();
        top.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
        let total = top.len();
        let shown: Vec<String> = top
            .iter()
            .take(8)
            .map(|(value, count)| format!("{value} x{count}"))
            .collect();
        eprintln!("{key} ({total} distinct): {}", shown.join(", "));
    }
    Ok(())
}
