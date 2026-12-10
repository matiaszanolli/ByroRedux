//! `spt_review` — the owner's review ledger and the manifest of original trees
//! (TREE-VER-017, -018, -024). It reads the three base masters and their
//! archives (`recon::games`; `BYROREDUX_STEAM_COMMON` overrides the install
//! root) and needs no GPU.
//!
//! ```text
//! # The manifest of originals, checked in as crates/spt/docs/original-manifest.tsv:
//! cargo run --release -p byroredux-spt --features recon --example spt_review -- manifest \
//!     > crates/spt/docs/original-manifest.tsv
//!
//! # Every model's current hash and what the ledger says of it:
//! cargo run --release -p byroredux-spt --features recon --example spt_review -- status
//!
//! # Record the owner's verdict on a model at its current output, in
//! # crates/spt/docs/review-ledger.tsv. A rejection needs its reason:
//! cargo run --release -p byroredux-spt --features recon --example spt_review -- \
//!     record whiteoak01 approved
//! cargo run --release -p byroredux-spt --features recon --example spt_review -- \
//!     record whiteoak01 rejected "crown too thin"
//! ```
//!
//! A verdict is recorded against the hash of every variant of the model, in
//! every game that has it, so it holds only while that output is unchanged.
//! `record` refuses a held-out model unless the current generator version's
//! held-out score is in `crates/spt/docs/held-out-scores.tsv`: its sheet may
//! not be reviewed before that (TREE-VER-022). The version is
//! `review::generator_version` over every model's hash, as `status` prints it.
//!
//! Exits non-zero if an input cannot be read or a verdict is refused.

use byroredux_bsa::BsaArchive;
use byroredux_plugin::esm::records::TreeRecord;
use byroredux_spt::examples::common::corpus::{definition as review_definition, texture_exists as review_exists};
use byroredux_spt::recon::games::{GAMES, steam_root};
use byroredux_spt::recon::score::ScoreRecord;
use byroredux_spt::recon::variants::{Record, SpeciesSet, approved_split, hashes};
use byroredux_spt::review::{
    Ledger, Manifest, Original, RecordFields, Status, Tally, VariantHash, Verdict, fingerprint,
    generator_version, model_hash,
};
use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;

#[path = "common/corpus.rs"]
mod corpus;
use corpus::{die, extract_from, open_all, speedtree_records, tree_record};

fn docs(file: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("docs")
        .join(file)
}

struct Source {
    label: &'static str,
    meshes: Vec<BsaArchive>,
    textures: Vec<BsaArchive>,
    records: Vec<TreeRecord>,
}

impl Source {
    fn definition(&self, model: &str) -> Vec<u8> {
        review_definition(&self.meshes, model)
    }

    fn exists(&self, path: &str) -> bool {
        review_exists(&self.textures, path)
    }
}

fn load() -> Vec<Source> {
    let root = steam_root();
    GAMES
        .iter()
        .map(|game| Source {
            label: game.label,
            meshes: open_all(&root, game.meshes),
            textures: open_all(&root, game.textures),
            records: speedtree_records(&root, game),
        })
        .collect()
}

fn fields(tree: &TreeRecord) -> RecordFields {
    RecordFields {
        model: tree.model_path.clone(),
        icon: tree.leaf_texture.clone(),
        seeds: tree.seeds.clone(),
        cnam: tree.tree_data.map(|d| {
            [
                d.leaf_curvature.to_bits(),
                d.min_leaf_angle.to_bits(),
                d.max_leaf_angle.to_bits(),
                d.branch_dimming.to_bits(),
                d.leaf_dimming.to_bits(),
                d.shadow_radius as u32,
                d.rock_speed.to_bits(),
                d.rustle_speed.to_bits(),
            ]
        }),
        obnd: tree
            .bounds
            .map(|b| [b.min[0], b.min[1], b.min[2], b.max[0], b.max[1], b.max[2]]),
        bnam: tree.billboard_size,
        modb: tree.bound_radius,
    }
}

fn manifest(sources: &[Source]) -> Manifest {
    let mut originals = Vec::new();
    for source in sources {
        let mut definitions: BTreeMap<String, Vec<u8>> = BTreeMap::new();
        for tree in &source.records {
            let record = tree_record(tree);
            let definition = definitions
                .entry(record.model.clone())
                .or_insert_with(|| source.definition(&record.model));
            originals.push(Original {
                game: source.label.to_owned(),
                editor_id: tree.editor_id.clone(),
                form_id: tree.form_id,
                fingerprint: fingerprint(definition, &fields(tree)),
            });
        }
    }
    Manifest::new(originals)
}

/// Every variant of every record naming `model`, in every game that has it.
fn variants_of(sources: &[Source], model: &str) -> Vec<VariantHash> {
    let mut out = Vec::new();
    for source in sources {
        let records: Vec<Record> = source
            .records
            .iter()
            .map(tree_record)
            .filter(|r| r.model == model)
            .collect();
        if records.is_empty() {
            continue;
        }
        let definition = source.definition(model);
        let exists = |p: &str| source.exists(p);
        for record in &records {
            out.extend(hashes(source.label, record, &definition, &exists));
        }
    }
    out
}

fn models(sources: &[Source]) -> BTreeSet<String> {
    sources
        .iter()
        .flat_map(|s| s.records.iter().map(|t| tree_record(t).model))
        .collect()
}

/// Every model's hash, and the generator version they make
/// (`review::generator_version`).
fn model_hashes(sources: &[Source]) -> (Vec<(String, u64)>, u64) {
    let hashes: Vec<(String, u64)> = models(sources)
        .into_iter()
        .map(|model| {
            let hash = model_hash(&variants_of(sources, &model));
            (model, hash)
        })
        .collect();
    let version = generator_version(&hashes);
    (hashes, version)
}

fn read_scores() -> ScoreRecord {
    let path = docs("held-out-scores.tsv");
    let text = std::fs::read_to_string(&path)
        .unwrap_or_else(|e| die(format!("cannot read {}: {e}", path.display())));
    ScoreRecord::parse(&text).unwrap_or_else(|e| die(format!("{}: {e}", path.display())))
}

fn read_ledger() -> Ledger {
    let path = docs("review-ledger.tsv");
    match std::fs::read_to_string(&path) {
        Ok(text) => {
            Ledger::parse(&text).unwrap_or_else(|e| die(format!("{}: {e}", path.display())))
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ledger::default(),
        Err(e) => die(format!("cannot read {}: {e}", path.display())),
    }
}

fn status_word(status: &Status) -> String {
    match status {
        Status::Unreviewed => "unreviewed".to_owned(),
        Status::Stale(v) => format!("stale ({v:?} for other output)"),
        Status::Approved => "approved".to_owned(),
        Status::Rejected(reason) => format!("rejected: {reason}"),
    }
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let split = approved_split();
    match args.iter().map(String::as_str).collect::<Vec<_>>()[..] {
        ["manifest"] => {
            let manifest = manifest(&load());
            eprintln!("{} original trees", manifest.originals().len());
            print!("{}", manifest.render());
        }
        ["status"] => {
            let sources = load();
            let ledger = read_ledger();
            let (hashes, version) = model_hashes(&sources);
            let scored = read_scores().has(version);
            println!(
                "# generator version {version:016x}: held-out score {}",
                if scored { "recorded" } else { "not recorded" }
            );
            println!("model\tset\thash\tstatus");
            let mut tallies: BTreeMap<Option<SpeciesSet>, Tally> = BTreeMap::new();
            for (model, hash) in hashes {
                let set = split.get(model.as_str()).map(|l| l.set);
                let status = ledger.status(&model, hash);
                tallies.entry(set).or_default().add(&status);
                let set = set.map_or("unlisted", SpeciesSet::label);
                println!("{model}\t{set}\t{hash:016x}\t{}", status_word(&status));
            }
            // Reported per set (TREE-VER-012).
            for (set, tally) in tallies {
                println!(
                    "# {} set: {tally}",
                    set.map_or("unlisted", SpeciesSet::label)
                );
            }
        }
        ["record", model, verdict, ref reason @ ..] if reason.len() <= 1 => {
            let verdict = match verdict {
                "approved" => Verdict::Approved,
                "rejected" => Verdict::Rejected,
                other => die(format!("`{other}` is not approved or rejected")),
            };
            let Some(listing) = split.get(model) else {
                die(format!("{model}: not in the species split"));
            };
            let sources = load();
            if !models(&sources).contains(model) {
                die(format!("{model}: no `TREE` record names it"));
            }
            if listing.set == SpeciesSet::HeldOut {
                let (_, version) = model_hashes(&sources);
                if !read_scores().has(version) {
                    die(format!(
                        "{model} is held out: TREE-VER-022 needs the held-out score of generator \
                         version {version:016x} recorded before any held-out sheet is reviewed, \
                         and it is not (`spt_compare --score held-out`)"
                    ));
                }
            }
            let hash = model_hash(&variants_of(&sources, model));
            let mut ledger = read_ledger();
            ledger
                .record(model, verdict, reason.first().copied().unwrap_or(""), hash)
                .unwrap_or_else(|e| die(format!("{model}: {e}")));
            let path = docs("review-ledger.tsv");
            std::fs::write(&path, ledger.render())
                .unwrap_or_else(|e| die(format!("cannot write {}: {e}", path.display())));
            eprintln!("{model}: recorded at {hash:016x}");
        }
        _ => die(
            "usage: spt_review manifest | status | record <model> approved|rejected [reason]"
                .to_owned(),
        ),
    }
}
