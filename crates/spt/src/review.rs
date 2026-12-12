//! What the owner has judged, and which trees are the originals (TREE PRD
//! `TREE-VER-017`, `-018`, `-024`).
//!
//! Two checked-in text files, both read here with no dependency:
//!
//! - the **review ledger**: one owner verdict per model, with a hash of the
//!   full-detail output that was judged. A verdict applies only while that hash
//!   still matches ([`Ledger::status`]).
//! - the **original manifest**: one fingerprint of the `TREE-GEN-030` inputs
//!   for every `.spt` `TREE` record of the three base masters
//!   ([`Manifest::contains`]).
//!
//! Both fingerprints are FNV-1a over fixed little-endian bytes, so they do not
//! move with the compiler, the platform or a library's hasher. They detect
//! change; they are not a defence against a deliberate collision.

use crate::generate::{Tree, TreeTextures};
use byroredux_core::hash::{FNV1A_64_OFFSET, fnv1a_64_extend};
use std::collections::BTreeMap;
use std::fmt::{self, Write as _};

/// FNV-1a, 64 bit, over the typed and length-prefixed fields below. The hash
/// step itself is the workspace's ([`byroredux_core::hash`]).
#[derive(Debug, Clone, Copy)]
pub struct Fnv1a(u64);

impl Default for Fnv1a {
    fn default() -> Self {
        Self(FNV1A_64_OFFSET)
    }
}

impl Fnv1a {
    pub fn bytes(&mut self, bytes: &[u8]) -> &mut Self {
        self.0 = fnv1a_64_extend(self.0, bytes.iter().copied());
        self
    }

    pub fn u32(&mut self, v: u32) -> &mut Self {
        self.bytes(&v.to_le_bytes())
    }

    pub fn u64(&mut self, v: u64) -> &mut Self {
        self.bytes(&v.to_le_bytes())
    }

    pub fn f32(&mut self, v: f32) -> &mut Self {
        self.u32(v.to_bits())
    }

    /// A length-prefixed byte string, so two fields never run together.
    pub fn field(&mut self, bytes: &[u8]) -> &mut Self {
        self.u64(bytes.len() as u64).bytes(bytes)
    }

    /// `None` and an empty field differ.
    pub fn optional(&mut self, bytes: Option<&[u8]>) -> &mut Self {
        match bytes {
            Some(b) => self.bytes(&[1]).field(b),
            None => self.bytes(&[0]),
        }
    }

    pub fn finish(&self) -> u64 {
        self.0
    }
}

/// What a variant's judged output is: vertex positions, texture coordinates,
/// indices and texture paths, bark then leaves, at full detail (`TREE-VER-017`).
/// Normals and the skeleton are not in it: they follow from these or do not
/// reach the screen.
///
/// `textures` are the paths that resolved; one that did not is a hash of
/// "none", so a texture appearing or going changes the hash.
pub fn variant_hash(tree: &Tree, textures: &TreeTextures) -> u64 {
    let mut h = Fnv1a::default();
    for (positions, uvs, indices) in [
        (&tree.bark.positions, &tree.bark.uvs, &tree.bark.indices),
        (
            &tree.leaves.positions,
            &tree.leaves.uvs,
            &tree.leaves.indices,
        ),
    ] {
        h.u64(positions.len() as u64);
        for v in positions.iter().flatten() {
            h.f32(*v);
        }
        for v in uvs.iter().flatten() {
            h.f32(*v);
        }
        h.u64(indices.len() as u64);
        for &i in indices {
            h.u32(i);
        }
    }
    for resolution in [&textures.bark, &textures.foliage, &textures.fronds] {
        let path = resolution.found.as_ref().map(|p| p.to_ascii_lowercase());
        h.optional(path.as_deref().map(str::as_bytes));
    }
    h.finish()
}

/// One variant's hash, with what names it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VariantHash {
    pub game: String,
    pub editor_id: String,
    /// `None` for a record with no seed whose definition could not be read.
    pub seed: Option<u32>,
    /// [`variant_hash`], or `None` when the variant has no geometry
    /// (a Fallback): that is a state to be judged too.
    pub hash: Option<u64>,
}

/// A model's hash: every variant of it, in every game and record that names it,
/// in a fixed order. A verdict on a model so covers all of them
/// (`TREE-VER-018`): if any variant's output changes, it returns to unreviewed.
pub fn model_hash(variants: &[VariantHash]) -> u64 {
    let mut sorted: Vec<&VariantHash> = variants.iter().collect();
    sorted.sort_by(|a, b| (&a.game, &a.editor_id, a.seed).cmp(&(&b.game, &b.editor_id, b.seed)));
    let mut h = Fnv1a::default();
    h.u64(sorted.len() as u64);
    for v in sorted {
        h.field(v.game.as_bytes())
            .field(v.editor_id.as_bytes())
            .optional(v.seed.map(u32::to_le_bytes).as_ref().map(|b| &b[..]))
            .optional(v.hash.map(u64::to_le_bytes).as_ref().map(|b| &b[..]));
    }
    h.finish()
}

/// The generator version a held-out score belongs to (`TREE-VER-022`, `-023`):
/// every model's [`model_hash`], in a fixed order. Any change to what the
/// generator draws for any record changes it.
pub fn generator_version(models: &[(String, u64)]) -> u64 {
    let mut sorted: Vec<&(String, u64)> = models.iter().collect();
    sorted.sort();
    let mut h = Fnv1a::default();
    h.u64(sorted.len() as u64);
    for (model, hash) in sorted {
        h.field(model.as_bytes()).u64(*hash);
    }
    h.finish()
}

/// The `TREE` fields that decide whether a tree is an original
/// (`TREE-GEN-030`), as the record authors them.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct RecordFields {
    /// `MODL`.
    pub model: String,
    /// `ICON`.
    pub icon: String,
    /// `SNAM`, in authored order.
    pub seeds: Vec<u32>,
    /// `CNAM` as its eight values: seven `f32` bit patterns and the shadow
    /// radius; `None` without one.
    pub cnam: Option<[u32; 8]>,
    /// `OBND`; `None` without one.
    pub obnd: Option<[i16; 6]>,
    /// `BNAM`: width, height.
    pub bnam: Option<(f32, f32)>,
    /// `MODB`.
    pub modb: f32,
}

/// The fingerprint of one record's `TREE-GEN-030` inputs: the definition's
/// bytes and the record's fields, paths compared without case.
pub fn fingerprint(definition: &[u8], record: &RecordFields) -> u64 {
    let lower = |s: &str| s.to_ascii_lowercase();
    let mut h = Fnv1a::default();
    h.field(definition)
        .field(lower(&record.model).as_bytes())
        .field(lower(&record.icon).as_bytes())
        .u64(record.seeds.len() as u64);
    for &s in &record.seeds {
        h.u32(s);
    }
    match record.cnam {
        Some(values) => {
            h.bytes(&[1]);
            for v in values {
                h.u32(v);
            }
        }
        None => {
            h.bytes(&[0]);
        }
    }
    match record.obnd {
        Some(values) => {
            h.bytes(&[1]);
            for v in values {
                h.bytes(&v.to_le_bytes());
            }
        }
        None => {
            h.bytes(&[0]);
        }
    }
    match record.bnam {
        Some((w, ht)) => h.bytes(&[1]).f32(w).f32(ht),
        None => h.bytes(&[0]),
    };
    h.f32(record.modb).finish()
}

/// What the ledger says of a model at its current output.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Status {
    /// No verdict.
    Unreviewed,
    /// A verdict was recorded for other output: back to unreviewed.
    Stale(Verdict),
    Approved,
    Rejected(String),
}

impl Status {
    /// Only this lets an original tree draw as a full tree (`TREE-GEN-016`).
    pub fn is_approved(&self) -> bool {
        matches!(self, Self::Approved)
    }
}

/// How many of one set's models hold each status, for the approval rate
/// reported per set (TREE-VER-012).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Tally {
    pub approved: usize,
    pub rejected: usize,
    /// A verdict for other output, which counts as unreviewed (TREE-VER-018).
    pub stale: usize,
    pub unreviewed: usize,
}

impl Tally {
    pub fn add(&mut self, status: &Status) {
        match status {
            Status::Approved => self.approved += 1,
            Status::Rejected(_) => self.rejected += 1,
            Status::Stale(_) => self.stale += 1,
            Status::Unreviewed => self.unreviewed += 1,
        }
    }

    pub fn models(&self) -> usize {
        self.approved + self.rejected + self.stale + self.unreviewed
    }

    /// The share of the set's models approved at their current output;
    /// `None` for an empty set.
    pub fn approval_rate(&self) -> Option<f64> {
        let models = self.models();
        (models > 0).then(|| self.approved as f64 / models as f64)
    }
}

impl fmt::Display for Tally {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} of {} approved", self.approved, self.models())?;
        if let Some(rate) = self.approval_rate() {
            write!(f, " ({:.1} %)", rate * 100.0)?;
        }
        write!(
            f,
            ", {} rejected, {} stale, {} unreviewed",
            self.rejected, self.stale, self.unreviewed
        )
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Verdict {
    Approved,
    Rejected,
}

impl Verdict {
    fn word(self) -> &'static str {
        match self {
            Self::Approved => "approved",
            Self::Rejected => "rejected",
        }
    }
}

/// One owner verdict.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry {
    pub verdict: Verdict,
    /// Why, for a rejection; empty for an approval.
    pub reason: String,
    /// [`model_hash`] of what was judged.
    pub hash: u64,
}

/// Why a ledger or manifest would not read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParseError {
    pub line: usize,
    pub message: String,
}

impl fmt::Display for ParseError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "line {}: {}", self.line, self.message)
    }
}

fn err<T>(line: usize, message: impl Into<String>) -> Result<T, ParseError> {
    Err(ParseError {
        line,
        message: message.into(),
    })
}

fn hash_of(line: usize, text: &str) -> Result<u64, ParseError> {
    if text.len() != 16 {
        return err(line, format!("`{text}` is not a 16-digit hash"));
    }
    u64::from_str_radix(text, 16).or_else(|_| err(line, format!("`{text}` is not a hash")))
}

/// Rows of tab-separated cells; blank lines and `#` lines are skipped.
fn rows(text: &str) -> impl Iterator<Item = (usize, Vec<&str>)> {
    text.lines()
        .enumerate()
        .filter(|(_, l)| !l.trim().is_empty() && !l.starts_with('#'))
        .map(|(i, l)| (i + 1, l.split('\t').collect()))
}

/// The owner's verdicts, by model (`TREE-VER-017`).
///
/// A row: `model<TAB>approved|rejected<TAB>hash<TAB>reason`. The reason is
/// required for a rejection and empty for an approval.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Ledger {
    entries: BTreeMap<String, Entry>,
}

impl Ledger {
    pub fn parse(text: &str) -> Result<Self, ParseError> {
        let mut entries = BTreeMap::new();
        for (line, cells) in rows(text) {
            let [model, verdict, hash, reason] = cells[..] else {
                return err(line, "expected model, verdict, hash and reason");
            };
            if model.is_empty() || model != model.to_ascii_lowercase() {
                return err(line, format!("`{model}` is not a lower-case model name"));
            }
            let verdict = match verdict {
                "approved" => Verdict::Approved,
                "rejected" => Verdict::Rejected,
                other => return err(line, format!("`{other}` is not approved or rejected")),
            };
            let reason = reason.trim();
            match verdict {
                Verdict::Rejected if reason.is_empty() => {
                    return err(line, "a rejection needs its reason");
                }
                Verdict::Approved if !reason.is_empty() => {
                    return err(line, "an approval has no reason");
                }
                _ => {}
            }
            let entry = Entry {
                verdict,
                reason: reason.to_owned(),
                hash: hash_of(line, hash)?,
            };
            if entries.insert(model.to_owned(), entry).is_some() {
                return err(line, format!("`{model}` has two verdicts"));
            }
        }
        Ok(Self { entries })
    }

    /// The ledger as the file holds it: sorted, so a re-write is a small diff.
    pub fn render(&self) -> String {
        let mut out = String::from(
            "# SpeedTree review ledger (TREE-VER-017). Written by `spt_review`; do not edit.\n\
             # model<TAB>approved|rejected<TAB>hash of the judged output<TAB>reason (rejections)\n",
        );
        for (model, e) in &self.entries {
            // `fmt::Write` into a `String` cannot fail.
            let _ = writeln!(
                out,
                "{model}\t{}\t{:016x}\t{}",
                e.verdict.word(),
                e.hash,
                e.reason
            );
        }
        out
    }

    pub fn get(&self, model: &str) -> Option<&Entry> {
        self.entries.get(model)
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// A model's status at its current [`model_hash`] (`TREE-VER-018`): a
    /// verdict holds only while the hash matches.
    pub fn status(&self, model: &str, current: u64) -> Status {
        match self.entries.get(model) {
            None => Status::Unreviewed,
            Some(e) if e.hash != current => Status::Stale(e.verdict),
            Some(Entry {
                verdict: Verdict::Approved,
                ..
            }) => Status::Approved,
            Some(e) => Status::Rejected(e.reason.clone()),
        }
    }

    /// Record a verdict, replacing any earlier one for the model.
    pub fn record(
        &mut self,
        model: &str,
        verdict: Verdict,
        reason: &str,
        hash: u64,
    ) -> Result<(), String> {
        let reason = reason.trim();
        if model.is_empty() || model != model.to_ascii_lowercase() || model.contains(['\t', '\n']) {
            return Err(format!("`{model}` is not a lower-case model name"));
        }
        if reason.contains(['\t', '\n']) {
            return Err("the reason must be one line with no tab".to_owned());
        }
        match verdict {
            Verdict::Rejected if reason.is_empty() => {
                return Err("a rejection needs its reason".to_owned());
            }
            Verdict::Approved if !reason.is_empty() => {
                return Err("an approval has no reason".to_owned());
            }
            _ => {}
        }
        self.entries.insert(
            model.to_owned(),
            Entry {
                verdict,
                reason: reason.to_owned(),
                hash,
            },
        );
        Ok(())
    }
}

/// One original `TREE` record.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Original {
    pub game: String,
    pub editor_id: String,
    pub form_id: u32,
    pub fingerprint: u64,
}

/// The original trees (`TREE-VER-024`): every `.spt` `TREE` record of the
/// three base masters.
///
/// A row: `game<TAB>editor id<TAB>form id<TAB>fingerprint`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Manifest {
    originals: Vec<Original>,
}

impl Manifest {
    /// Sorted by game, form ID, then editor ID, so the file does not depend on
    /// the order the records were read.
    pub fn new(mut originals: Vec<Original>) -> Self {
        originals.sort_by(|a, b| {
            (&a.game, a.form_id, &a.editor_id).cmp(&(&b.game, b.form_id, &b.editor_id))
        });
        Self { originals }
    }

    pub fn parse(text: &str) -> Result<Self, ParseError> {
        let mut originals = Vec::new();
        for (line, cells) in rows(text) {
            let [game, editor_id, form_id, fingerprint] = cells[..] else {
                return err(line, "expected game, editor id, form id and fingerprint");
            };
            let form_id = u32::from_str_radix(form_id, 16)
                .or_else(|_| err(line, format!("`{form_id}` is not a form ID")))?;
            originals.push(Original {
                game: game.to_owned(),
                editor_id: editor_id.to_owned(),
                form_id,
                fingerprint: hash_of(line, fingerprint)?,
            });
        }
        Ok(Self::new(originals))
    }

    pub fn render(&self) -> String {
        let mut out = String::from(
            "# SpeedTree original manifest (TREE-VER-024). Written by `spt_review manifest`; \
             do not edit.\n# game<TAB>editor id<TAB>form id<TAB>fingerprint of the TREE-GEN-030 \
             inputs\n",
        );
        for o in &self.originals {
            let _ = writeln!(
                out,
                "{}\t{}\t{:08x}\t{:016x}",
                o.game, o.editor_id, o.form_id, o.fingerprint
            );
        }
        out
    }

    pub fn originals(&self) -> &[Original] {
        &self.originals
    }

    /// Whether a tree's inputs equal an entry (`TREE-GEN-030`).
    pub fn contains(&self, fingerprint: u64) -> bool {
        self.originals.iter().any(|o| o.fingerprint == fingerprint)
    }
}

#[cfg(test)]
mod tests;
