//! Count placed light-beam effect models by interior/exterior cell.
//!
//! `cargo run -p byroredux-plugin --example baked_beam_census -- <game.esm> [sample-model-filter] [sample-cell-filter]`
//!
//! `--refs --data <Data dir> <plugin>...` instead prints one TSV row per beam placement a plugin adds, for the live
//! coverage run (VLM-INT-006, `docs/smoke-tests/beam-converter-coverage.sh`): the REFR's defining plugin and 24-bit
//! local id, its cell, and the base it places. Each plugin is parsed on its own and every raw FormID is resolved
//! through that plugin's own `MAST` list, so a DLC placement of a base-master beam model is counted and an override
//! of a master's placement is not (it keeps the master's row). Positional `MAST` addressing only: Oblivion through
//! Fallout 4 and Skyrim; a Starfield plugin's small and medium masters are not decoded.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

/// A plugin parsed on its own: its `MAST` list, the beam base models it defines (24-bit local id to model path) and
/// the cell index its placements are read from.
struct Plugin {
    name: String,
    masters: Vec<String>,
    beam_bases: HashMap<u32, String>,
    index: byroredux_plugin::esm::records::EsmIndex,
}

fn is_beam_model(path: &str) -> bool {
    let path = path.to_ascii_lowercase();
    path.contains("lightbeam") || path.contains("godray")
}

/// The file named `name` in `dir`, matched without regard to case.
fn find_plugin(dir: &Path, name: &str) -> anyhow::Result<PathBuf> {
    for entry in std::fs::read_dir(dir)? {
        let entry = entry?;
        if entry.file_name().to_string_lossy().eq_ignore_ascii_case(name) {
            return Ok(entry.path());
        }
    }
    anyhow::bail!("{name} not found in {}", dir.display())
}

fn load_plugin(dir: &Path, name: &str) -> anyhow::Result<Plugin> {
    let bytes = std::fs::read(find_plugin(dir, name)?)?;
    let masters = byroredux_plugin::esm::EsmReader::new(&bytes).read_file_header()?.master_files;
    let index = byroredux_plugin::esm::parse_esm(&bytes)?;
    let own = masters.len() as u32;
    let beam_bases = index
        .cells
        .statics
        .iter()
        .filter(|(fid, base)| **fid >> 24 == own && is_beam_model(&base.model_path))
        .map(|(fid, base)| (*fid & 0x00FF_FFFF, base.model_path.clone()))
        .collect();
    Ok(Plugin { name: name.to_string(), masters, beam_bases, index })
}

/// `refs_mode`'s plugin cache: a master is parsed once however many plugins list it.
struct Plugins<'a> {
    dir: &'a Path,
    loaded: HashMap<String, std::rc::Rc<Plugin>>,
}

impl Plugins<'_> {
    fn get(&mut self, name: &str) -> anyhow::Result<std::rc::Rc<Plugin>> {
        let key = name.to_ascii_lowercase();
        if let Some(plugin) = self.loaded.get(&key) {
            return Ok(plugin.clone());
        }
        let plugin = std::rc::Rc::new(load_plugin(self.dir, name)?);
        self.loaded.insert(key, plugin.clone());
        Ok(plugin)
    }
}

/// The plugin that defines `raw` (a FormID as `plugin` stores it) and its 24-bit local id.
fn owner_of(plugin: &Plugin, raw: u32) -> (String, u32) {
    let slot = (raw >> 24) as usize;
    let owner = plugin.masters.get(slot).cloned().unwrap_or_else(|| plugin.name.clone());
    (owner, raw & 0x00FF_FFFF)
}

fn refs_mode(args: &[String]) -> anyhow::Result<()> {
    let mut data = None;
    let mut names = Vec::new();
    let mut rest = args.iter();
    while let Some(arg) = rest.next() {
        match arg.as_str() {
            "--data" => data = rest.next().cloned(),
            other => names.push(other.to_string()),
        }
    }
    let data = PathBuf::from(data.ok_or_else(|| anyhow::anyhow!("--refs needs --data <Data dir>"))?);
    anyhow::ensure!(!names.is_empty(), "--refs needs at least one plugin name");
    let mut plugins = Plugins { dir: &data, loaded: HashMap::new() };
    println!("# columns: REF plugin kind worldspace cell gridx gridy refr_local base_owner base_local model disabled enable_parent x y z");
    for name in &names {
        let plugin = plugins.get(name)?;
        println!("# plugin {} masters {:?} own beam bases {}", plugin.name, plugin.masters, plugin.beam_bases.len());
        // A base defined in another plugin is a beam when that plugin's own parse says so.
        let mut owners: HashMap<String, std::rc::Rc<Plugin>> = HashMap::new();
        for master in &plugin.masters {
            owners.insert(master.to_ascii_lowercase(), plugins.get(master)?);
        }
        owners.insert(plugin.name.to_ascii_lowercase(), plugin.clone());
        let mut rows = 0usize;
        let mut emit = |kind: &str, worldspace: &str, grid: Option<(i32, i32)>, cell: &byroredux_plugin::esm::CellData| {
            for reference in &cell.references {
                let (refr_owner, refr_local) = owner_of(&plugin, reference.form_id);
                if !refr_owner.eq_ignore_ascii_case(&plugin.name) {
                    continue; // an override of a master's placement: the master's row counts it
                }
                let (base_owner, base_local) = owner_of(&plugin, reference.base_form_id);
                let Some(model) = owners
                    .get(&base_owner.to_ascii_lowercase())
                    .and_then(|owner| owner.beam_bases.get(&base_local))
                else {
                    continue;
                };
                let (gx, gy) = grid.map_or((String::new(), String::new()), |(x, y)| (x.to_string(), y.to_string()));
                let xesp = reference.enable_parent.as_ref().map_or_else(
                    || "-".to_string(),
                    |parent| {
                        let (owner, local) = owner_of(&plugin, parent.form_id);
                        format!("{owner}:{local:06X}:{}", u8::from(parent.inverted))
                    },
                );
                println!(
                    "REF\t{}\t{kind}\t{worldspace}\t{}\t{gx}\t{gy}\t{refr_local:06X}\t{base_owner}\t{base_local:06X}\t{model}\t{}\t{xesp}\t{:.1}\t{:.1}\t{:.1}",
                    plugin.name,
                    cell.editor_id,
                    u8::from(reference.initially_disabled),
                    reference.position[0],
                    reference.position[1],
                    reference.position[2],
                );
                rows += 1;
            }
        };
        for cell in plugin.index.cells.cells.values() {
            emit("interior", "", None, cell);
        }
        for (worldspace, cells) in &plugin.index.cells.exterior_cells {
            for (&grid, cell) in cells {
                emit("exterior", worldspace, Some(grid), cell);
            }
        }
        for (worldspace, cell) in &plugin.index.cells.worldspace_persistent_cells {
            emit("persistent", worldspace, None, cell);
        }
        eprintln!("{}: {rows} new beam placements", plugin.name);
    }
    Ok(())
}

#[derive(Default)]
struct Counts {
    placed: usize,
    light_within_256: usize,
    light_within_512: usize,
    show_sky: usize,
}

fn main() -> anyhow::Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.first().map(String::as_str) == Some("--refs") {
        return refs_mode(&args[1..]);
    }
    let path = std::env::args()
        .nth(1)
        .expect("usage: baked_beam_census <game.esm>");
    let sample_filter = std::env::args()
        .nth(2)
        .unwrap_or_else(|| "windowlightbeam".to_string())
        .to_ascii_lowercase();
    let sample_cell_filter = std::env::args()
        .nth(3)
        .map(|value| value.to_ascii_lowercase());
    let bytes = std::fs::read(path)?;
    let index = byroredux_plugin::esm::parse_esm(&bytes)?;
    let beams: HashMap<_, _> = index
        .cells
        .statics
        .iter()
        .filter(|(_, base)| {
            let path = base.model_path.to_ascii_lowercase();
            path.contains("lightbeam") || path.contains("godray")
        })
        .map(|(&fid, base)| (fid, base.model_path.as_str()))
        .collect();
    println!("{} light-beam base forms", beams.len());
    let mut base_forms: Vec<_> = beams.iter().collect();
    base_forms.sort_unstable_by_key(|(fid, _)| **fid);
    for (fid, path) in base_forms {
        println!("  {fid:08X} {path}");
    }
    let mut counts: HashMap<(&str, bool), Counts> = HashMap::new();
    let mut model_samples = 0usize;
    let mut busy_cells = Vec::new();
    let mut record = |cell: &byroredux_plugin::esm::cell::CellData, interior: bool| {
        let beam_refs: Vec<_> = cell
            .references
            .iter()
            .filter(|reference| beams.contains_key(&reference.base_form_id))
            .collect();
        let beam_count = beam_refs.len();
        if beam_count > 0 {
            let neighbors = [256.0f32, 512.0, 1000.0].map(|radius| {
                beam_refs
                    .iter()
                    .map(|center| {
                        beam_refs
                            .iter()
                            .filter(|other| {
                                center
                                    .position
                                    .iter()
                                    .zip(other.position)
                                    .map(|(a, b)| (a - b) * (a - b))
                                    .sum::<f32>()
                                    <= radius * radius
                            })
                            .count()
                    })
                    .max()
                    .unwrap_or(0)
            });
            busy_cells.push((
                beam_count,
                neighbors,
                interior,
                cell.show_sky,
                cell.editor_id.clone(),
                cell.lighting
                    .as_ref()
                    .map(|lighting| (lighting.fog_near, lighting.fog_far)),
            ));
        }
        let local_lights: Vec<_> = cell
            .references
            .iter()
            .filter(|reference| {
                index
                    .cells
                    .statics
                    .get(&reference.base_form_id)
                    .is_some_and(|base| base.light_data.is_some())
            })
            .collect();
        for reference in &cell.references {
            if let Some(&path) = beams.get(&reference.base_form_id) {
                let count = counts.entry((path, interior)).or_default();
                count.placed += 1;
                count.show_sky += usize::from(cell.show_sky == Some(true));
                let nearest_squared = local_lights
                    .iter()
                    .map(|light| {
                        light
                            .position
                            .iter()
                            .zip(reference.position)
                            .map(|(a, b)| (a - b) * (a - b))
                            .sum::<f32>()
                    })
                    .fold(f32::INFINITY, f32::min);
                count.light_within_256 += usize::from(nearest_squared <= 256.0 * 256.0);
                count.light_within_512 += usize::from(nearest_squared <= 512.0 * 512.0);
                if interior
                    && path.to_ascii_lowercase().contains(&sample_filter)
                    && sample_cell_filter
                        .as_ref()
                        .is_none_or(|filter| cell.editor_id.to_ascii_lowercase().contains(filter))
                    && model_samples < 20
                {
                    let nearest = local_lights.iter().min_by(|a, b| {
                        let distance = |light: &byroredux_plugin::esm::cell::PlacedRef| {
                            light
                                .position
                                .iter()
                                .zip(reference.position)
                                .map(|(x, y)| (x - y) * (x - y))
                                .sum::<f32>()
                        };
                        distance(a).total_cmp(&distance(b))
                    });
                    if let Some(light) = nearest {
                        let base = &index.cells.statics[&light.base_form_id];
                        println!(
                            "sample cell={} show_sky={:?} beam={:08X} model={} pos={:?} rot={:?} disabled={} xesp={} nearest LIGH={:08X} {} dist={:.0}",
                            cell.editor_id,
                            cell.show_sky,
                            reference.form_id,
                            path,
                            reference.position,
                            reference.rotation,
                            reference.initially_disabled,
                            reference.enable_parent.is_some(),
                            light.base_form_id,
                            base.editor_id,
                            nearest_squared.sqrt(),
                        );
                        model_samples += 1;
                    }
                }
            }
        }
    };
    for cell in index.cells.cells.values() {
        record(cell, true);
    }
    for cells in index.cells.exterior_cells.values() {
        for cell in cells.values() {
            record(cell, false);
        }
    }
    for cell in index.cells.worldspace_persistent_cells.values() {
        record(cell, false);
    }
    let mut counts: Vec<_> = counts.into_iter().collect();
    counts.sort_unstable_by(|a, b| a.0.cmp(&b.0));
    for ((path, interior), count) in counts {
        println!(
            "{:>5} {} near LIGH 256/512: {:>5}/{:>5} show sky: {:>5} {path}",
            count.placed,
            if interior { "interior" } else { "exterior" },
            count.light_within_256,
            count.light_within_512,
            count.show_sky,
        );
    }
    busy_cells.sort_unstable_by_key(|cell| std::cmp::Reverse(cell.0));
    println!("busiest beam cells:");
    for (count, neighbors, interior, show_sky, editor_id, fog) in busy_cells.into_iter().take(10) {
        println!(
            "  {count:>4} nearby-256/512/1000={neighbors:?} fog={fog:?} show_sky={show_sky:?} {} {editor_id}",
            if interior { "interior" } else { "exterior" }
        );
    }

    // Skyrim in particular authors indoor sunlight as LIGH placements
    // instead of STATIC beam cards. Keep these separate from the painted
    // mesh tally: they already supply real local illumination, but their
    // presence identifies cells where aperture-driven scattering matters.
    let sunlight_lights: HashMap<_, _> = index
        .cells
        .statics
        .iter()
        .filter(|(_, base)| {
            base.light_data.is_some() && base.editor_id.to_ascii_lowercase().contains("sunlight")
        })
        .map(|(&fid, base)| (fid, base))
        .collect();
    let mut sunlight_placements = Vec::new();
    for cell in index.cells.cells.values() {
        for reference in &cell.references {
            if let Some(base) = sunlight_lights.get(&reference.base_form_id) {
                sunlight_placements.push((
                    cell.editor_id.as_str(),
                    cell.show_sky,
                    base.editor_id.as_str(),
                    reference.form_id,
                    reference.position,
                    reference.rotation,
                    base.light_data.as_ref().unwrap().radius,
                    base.light_data.as_ref().unwrap().flags,
                    base.light_data.as_ref().unwrap().fov_degrees,
                ));
            }
        }
    }
    sunlight_placements.sort_unstable_by(|a, b| a.0.cmp(b.0).then(a.2.cmp(b.2)));
    println!(
        "{} sunlight LIGH bases, {} interior placements",
        sunlight_lights.len(),
        sunlight_placements.len()
    );
    for (cell, show_sky, light, fid, position, rotation, radius, flags, fov) in
        sunlight_placements
            .iter()
            .filter(|placement| {
                sample_cell_filter
                    .as_ref()
                    .is_none_or(|filter| placement.0.to_ascii_lowercase().contains(filter))
            })
            .take(30)
    {
        println!(
            "  {cell} show_sky={show_sky:?} {light} REFR={fid:08X} pos={position:?} rot={rotation:?} radius={radius:.0} flags={flags:08X} fov={fov:.1}"
        );
    }
    Ok(())
}
