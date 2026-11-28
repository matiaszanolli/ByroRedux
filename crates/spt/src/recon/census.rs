//! Whole-file tag census (`TREE-` PRD, Phase 0).
//!
//! The runtime walker stops at [`crate::parser::TAG_MAX`]. This one types
//! every tag from a table of **leads** and walks to end of file, then tests
//! the leads against the corpus. It is a recon tool: nothing in the engine
//! calls it.
//!
//! ## Provenance
//!
//! The payload shapes and short names started from the format notes of the
//! third-party [spttools](https://github.com/anahuj/spttools) project
//! (`FORMAT`, read 2026-11-28). Its README declares the code GPL, so no
//! spttools code or text is copied here (TREE-DEC-007): the table records
//! facts, in our words, and treats each one as unproven.
//!
//! - A **shape** is supported when every corpus file walks to exactly its
//!   last byte with no tag outside the table.
//! - A **name** is [`NameStatus::Verified`] only when a named [`Check`] on
//!   the corpus tests what the name claims. Everything else is open, however
//!   plausible.

use crate::stream::SptStream;
use crate::tag::{SptTagKind, dispatch_tag};
use std::collections::{BTreeMap, BTreeSet};

use SptTagKind::{ArrayBytes, Bare, FixedBytes, String as Str, U8, U32, Vec3};

/// Largest string or array payload the walk accepts. The corpus tops out at a
/// few hundred bytes; the cap stops a corrupt count from allocating.
const MAX_PAYLOAD: usize = 64 * 1024;

/// Section markers: no payload.
const MARKERS: &[u32] = &[
    1001, 1002, 1003, 1004, 1005, 1007, 1008, 1009, 1010, 1011, 1012, 1015, 1016, 1017, 8000, 8001,
    9000, 9001, 9005, 9006, 10000, 10001, 11000, 11001, 12000, 12001, 13000, 13001, 14000, 14001,
    15000, 15001, 16000, 16001, 18000, 18001, 19000, 19001, 20000, 20001,
];

/// `(tag, shape, name lead)` for every tag that carries a payload. An empty
/// name means no source offers one.
#[rustfmt::skip]
const PAYLOADS: &[(u32, SptTagKind, &str)] = &[
    (1000, Str, "file version string"),
    (1006, U32, "number of leaf texture maps"),
    (1014, U32, "number of levels"),
    (2000, Str, "trunk and branch texture"),
    (2001, U32, "LOD far distance"),
    (2002, U8, ""),
    (2003, U32, "LOD near distance"),
    (2005, U32, "main seed"),
    (2006, U32, "size"),
    (2007, U32, "size variance"),
    (3000, U32, "blossom distance"),
    (3001, U32, "blossom depth"),
    (3002, U32, "blossom weight"),
    (3003, U8, ""),
    (3004, U32, ""),
    (3005, U32, ""),
    (3006, U8, ""),
    (3007, U32, "leaf placement tolerance"),
    (3008, U32, "leaf collision mode"),
    (3009, U8, "leaf dimming on"),
    (3010, U32, "leaf dimming amount"),
    (4000, U8, "make blossom"),
    (4001, Vec3, "leaf colour"),
    (4002, U32, "leaf orientation variance"),
    (4003, Str, "leaf texture of one leaf map"),
    (4004, Vec3, "leaf texture origin"),
    (4005, Vec3, "leaf card size / 100"),
    (4006, Vec3, ""),
    (4007, U32, ""),
    (5000, Vec3, ""),
    (5001, Vec3, ""),
    (5002, Vec3, ""),
    (5003, Vec3, ""),
    (5004, Vec3, ""),
    (5005, U32, ""),
    (5006, U8, ""),
    (6000, Str, "disturbance curve"),
    (6001, Str, "gravity curve"),
    (6002, Str, "flexibility curve"),
    (6003, Str, "flexibility profile curve"),
    (6004, Str, "length curve (leaf block: placement distance)"),
    (6005, Str, "radius curve"),
    (6006, Str, "radius profile curve"),
    (6007, Str, "start angle curve"),
    (6008, U32, "cross-section segments"),
    (6009, U32, "length segments"),
    (6010, U32, "next level: first generation point"),
    (6011, U32, "next level: last generation point"),
    (6012, U32, "next level: frequency"),
    (6013, U32, "bark U tiling"),
    (6014, U32, "bark V tiling"),
    (6015, U8, "bark U absolute"),
    (6016, U8, "bark V absolute"),
    (6017, Str, "gravity profile curve"),
    (8002, U32, "branch lighting style"),
    (8003, FixedBytes(52), "branch material"),
    (8004, U32, "leaf lighting style"),
    (8005, FixedBytes(52), "leaf material"),
    (8006, U32, "leaf lighting adjust"),
    (8007, U32, "static lighting and shadow mode"),
    (8008, U32, "frond lighting style"),
    (8009, FixedBytes(52), "frond material"),
    (9002, U32, "leaf LOD transition method"),
    (9003, U32, "leaf LOD radius"),
    (9004, U32, "leaf LOD exponent"),
    (9007, U32, "branch LOD count"),
    (9008, U32, "branch LOD minimum volume"),
    (9009, U32, "leaf LOD size"),
    (9010, U32, "leaf LOD reduction"),
    (9011, U32, "leaf LOD count"),
    (9012, U32, "branch LOD maximum volume"),
    (9013, U32, "branch LOD fuzziness"),
    (9014, U32, "branch LOD retention"),
    (10002, ArrayBytes { stride: 32 }, "leaf texture quads"),
    (10003, ArrayBytes { stride: 32 }, "360-degree billboard texture quads"),
    (10004, ArrayBytes { stride: 32 }, "frond texture quads"),
    (11002, U32, "first level the wind moves"),
    (12002, FixedBytes(16), "collision sphere"),
    (12003, FixedBytes(20), "collision capsule"),
    (13002, U32, "frond level"),
    (13003, U32, "frond blades or extruded profile"),
    (13004, U32, "blades per frond"),
    (13005, Str, "frond profile curve"),
    (13006, U32, "frond profile segments + 1"),
    (13007, U8, "fronds enabled"),
    (13008, U32, "number of frond texture maps"),
    (13009, U32, "frond LOD count"),
    (13010, U32, "frond LOD maximum area"),
    (13011, U32, "frond LOD minimum area"),
    (13012, U32, "frond LOD fuzziness"),
    (13013, U32, "frond LOD retention"),
    (14002, Str, "frond texture of one frond map"),
    (14003, U32, ""),
    (14004, U32, "frond size factor"),
    (14005, U32, "frond minimum offset angle"),
    (14006, U32, "frond maximum offset angle"),
    (14007, U32, "frond minimum length segments"),
    (14008, U32, "frond minimum profile segments"),
    (15002, U8, "random bark V offset"),
    (15003, U32, "bark twist"),
    (16002, U32, "segment packing exponent"),
    (16003, U32, "flare count"),
    (16004, U32, "flare balance"),
    (16005, U32, "flare radial influence"),
    (16006, U32, "flare radial influence variance"),
    (16007, U32, "flare radial exponent"),
    (16008, U32, "flare radial distance"),
    (16009, U32, "flare radial distance variance"),
    (16010, U32, "flare length distance"),
    (16011, U32, "flare length distance variance"),
    (16012, U32, "flare length exponent"),
    (16013, U32, "flare seed"),
    (16014, U32, "leaf LOD transition / 2"),
    (18002, Vec3, ""),
    (18003, Vec3, ""),
    (18004, Vec3, ""),
    (18005, Str, "self-shadow texture"),
    (19002, U32, ""),
    (20002, Str, "composite texture"),
    (20003, U8, ""),
    (20004, U8, ""),
    (20005, FixedBytes(32), "texture quad"),
    (21000, U32, "wind leaf rock angle"),
    (21001, U32, "wind leaf rustle angle"),
    (22000, U8, "propagate flexibility upward"),
];

/// The shape the census assumes for `tag`, if it knows the tag.
pub fn lead_kind(tag: u32) -> Option<SptTagKind> {
    if MARKERS.contains(&tag) {
        return Some(Bare);
    }
    PAYLOADS.iter().find(|p| p.0 == tag).map(|p| p.1)
}

/// The unproven name for `tag`; empty when no source offers one.
pub fn lead_name(tag: u32) -> &'static str {
    if MARKERS.contains(&tag) {
        return "section marker";
    }
    PAYLOADS.iter().find(|p| p.0 == tag).map_or("", |p| p.2)
}

/// The `TREE-` PRD §3 family a tag belongs to.
pub fn family(tag: u32) -> u8 {
    match tag {
        2000 | 4003 => 1,
        1000..=2999 => 2,
        3000..=4999 => 3,
        5000..=5999 => 11,
        6000..=6999 => 4,
        8000..=8999 => 5,
        9000..=9999 => 6,
        10000..=10999 => 7,
        11000..=12999 => 8,
        13000..=13999 => 9,
        _ => 10,
    }
}

/// One walked tag. `payload` excludes the tag word; for strings and arrays it
/// includes the leading count.
#[derive(Debug, Clone, Copy)]
pub struct Item<'a> {
    pub tag: u32,
    pub offset: usize,
    pub payload: &'a [u8],
}

impl Item<'_> {
    fn word(&self, index: usize) -> Option<u32> {
        let at = index * 4;
        let b = self.payload.get(at..at + 4)?;
        Some(u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
    }

    fn text(&self) -> std::borrow::Cow<'_, str> {
        String::from_utf8_lossy(self.payload.get(4..).unwrap_or_default())
    }

    /// The floats after the first `skip` words.
    fn floats(&self, skip: usize) -> impl Iterator<Item = f32> + '_ {
        (skip..self.payload.len() / 4).filter_map(|i| self.word(i).map(f32::from_bits))
    }
}

/// Why a walk stopped short of end of file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WalkError {
    pub offset: usize,
    /// `None` when fewer than four bytes remained for a tag word.
    pub tag: Option<u32>,
    pub reason: &'static str,
}

/// Walk a whole `.spt`. `Ok` means the last payload ended on the last byte.
pub fn walk(bytes: &[u8]) -> Result<Vec<Item<'_>>, WalkError> {
    let mut stream = SptStream::new(bytes);
    let mut items = Vec::new();
    while !stream.is_eof() {
        let offset = stream.position();
        let fail = |tag, reason| WalkError {
            offset,
            tag,
            reason,
        };
        let tag = stream
            .read_u32_le()
            .map_err(|_| fail(None, "trailing bytes"))?;
        let kind = lead_kind(tag).ok_or_else(|| fail(Some(tag), "tag not in the table"))?;
        let length = match kind {
            Bare => 0,
            U8 => 1,
            U32 => 4,
            Vec3 => 12,
            FixedBytes(n) => usize::from(n),
            Str | ArrayBytes { .. } => {
                let stride = match kind {
                    ArrayBytes { stride } => usize::from(stride),
                    _ => 1,
                };
                let count = stream
                    .peek_u32_le()
                    .ok_or_else(|| fail(Some(tag), "truncated count"))?;
                (count as usize)
                    .checked_mul(stride)
                    .filter(|n| *n <= MAX_PAYLOAD)
                    .ok_or_else(|| fail(Some(tag), "count over the cap"))?
                    + 4
            }
            SptTagKind::MaybeStringElseBare | SptTagKind::Unknown => {
                return Err(fail(Some(tag), "unusable table shape"));
            }
        };
        let payload = stream
            .read_bytes(length)
            .map_err(|_| fail(Some(tag), "payload runs past end of file"))?;
        items.push(Item {
            tag,
            offset,
            payload,
        });
    }
    Ok(items)
}

/// One control point of a curve. The last three values read as a direction
/// and a handle length because the first two of them form a unit vector
/// across the corpus; that reading is not otherwise verified.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CurvePoint {
    pub x: f32,
    pub y: f32,
    pub direction: [f32; 2],
    pub length: f32,
}

/// A text curve: `BezierSpline a b c { n  <n points of five values> }`.
#[derive(Debug, Clone, PartialEq)]
pub struct Curve {
    /// The three header numbers, meaning unverified.
    pub header: [f32; 3],
    pub points: Vec<CurvePoint>,
}

/// Parse a curve string, rejecting anything outside the grammar.
pub fn parse_curve(text: &str) -> Option<Curve> {
    let mut tokens = text.split_ascii_whitespace();
    if tokens.next()? != "BezierSpline" {
        return None;
    }
    let number = |t: Option<&str>| t?.parse::<f32>().ok().filter(|v| v.is_finite());
    let header = [
        number(tokens.next())?,
        number(tokens.next())?,
        number(tokens.next())?,
    ];
    if tokens.next()? != "{" {
        return None;
    }
    let count: usize = tokens.next()?.parse().ok()?;
    let mut points = Vec::new();
    for _ in 0..count {
        let mut v = [0.0f32; 5];
        for slot in &mut v {
            *slot = number(tokens.next())?;
        }
        points.push(CurvePoint {
            x: v[0],
            y: v[1],
            direction: [v[2], v[3]],
            length: v[4],
        });
    }
    (tokens.next()? == "}" && tokens.next().is_none()).then_some(Curve { header, points })
}

/// A corpus test of one or more leads.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Check {
    VersionString,
    LevelCount,
    LeafMapCount,
    FrondMapCount,
    TexturePaths,
    Curves,
    UnitQuads,
}

impl Check {
    pub const ALL: [Check; 7] = [
        Check::VersionString,
        Check::LevelCount,
        Check::LeafMapCount,
        Check::FrondMapCount,
        Check::TexturePaths,
        Check::Curves,
        Check::UnitQuads,
    ];

    pub fn describe(self) -> &'static str {
        match self {
            Check::VersionString => "tag 1000 holds the string `__IdvSpt_02_`",
            Check::LevelCount => "tags 6000, 15003 and 16002 each occur exactly `1014` times",
            Check::LeafMapCount => "tag 4003 occurs exactly `1006` times",
            Check::FrondMapCount => "tag 14002 occurs exactly `13008` times",
            Check::TexturePaths => {
                "every non-empty string of 2000, 4003 and 14002 names a .tga or .dds file"
            }
            Check::Curves => {
                "every curve string parses, and each point's third and fourth values have length 1"
            }
            Check::UnitQuads => "every value in the quads of 10002, 10003 and 20005 lies in 0..=1",
        }
    }

    /// The tags whose **names** a pass verifies. A pass of [`Check::Curves`]
    /// or [`Check::UnitQuads`] supports the data's form, not which curve or
    /// quad it is, so it verifies no name.
    pub fn verifies(self) -> &'static [u32] {
        match self {
            Check::VersionString => &[1000],
            Check::LevelCount => &[1014],
            Check::LeafMapCount => &[1006],
            Check::FrondMapCount => &[13008],
            Check::TexturePaths | Check::Curves | Check::UnitQuads => &[],
        }
    }

    /// Whether one walked file passes.
    pub fn passes(self, items: &[Item<'_>]) -> bool {
        let count = |tag| items.iter().filter(|i| i.tag == tag).count();
        let declared = |tag| items.iter().find(|i| i.tag == tag).and_then(|i| i.word(0));
        let matches = |declaring, repeated| declared(declaring) == Some(count(repeated) as u32);
        match self {
            Check::VersionString => items
                .first()
                .is_some_and(|i| i.tag == 1000 && i.text() == "__IdvSpt_02_"),
            Check::LevelCount => [6000, 15003, 16002].iter().all(|&t| matches(1014, t)),
            Check::LeafMapCount => matches(1006, 4003),
            Check::FrondMapCount => matches(13008, 14002),
            Check::TexturePaths => items
                .iter()
                .filter(|i| matches!(i.tag, 2000 | 4003 | 14002))
                .all(|i| {
                    let text = i.text().to_ascii_lowercase();
                    text.is_empty() || text.ends_with(".tga") || text.ends_with(".dds")
                }),
            Check::Curves => items
                .iter()
                .filter(|i| matches!(i.tag, 6000..=6007 | 6017 | 13005))
                .all(|i| {
                    let text = i.text();
                    text.is_empty()
                        || parse_curve(&text).is_some_and(|c| {
                            c.points
                                .iter()
                                .all(|p| (p.direction[0].hypot(p.direction[1]) - 1.0).abs() < 1e-3)
                        })
                }),
            Check::UnitQuads => items.iter().all(|i| {
                let skip = match i.tag {
                    10002 | 10003 => 1,
                    20005 => 0,
                    _ => return true,
                };
                i.floats(skip).all(|v| (-0.001..=1.001).contains(&v))
            }),
        }
    }
}

/// Whether the corpus has tested a name lead.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NameStatus {
    Verified(Check),
    Refuted(Check),
    Open,
}

#[derive(Debug, Default, Clone)]
struct TagStats {
    occurrences: usize,
    files: usize,
    min_per_file: usize,
    max_per_file: usize,
}

/// Aggregate over a corpus. Feed every file to [`Census::add`].
#[derive(Debug, Default)]
pub struct Census {
    pub files: usize,
    pub failures: Vec<(String, WalkError)>,
    tags: BTreeMap<u32, TagStats>,
    passes: BTreeMap<Check, usize>,
    pub check_failures: BTreeMap<Check, Vec<String>>,
    levels: BTreeMap<u32, usize>,
    frond_files: BTreeSet<String>,
}

impl Census {
    pub fn add(&mut self, path: &str, bytes: &[u8]) {
        self.files += 1;
        let items = match walk(bytes) {
            Ok(items) => items,
            Err(error) => {
                self.failures.push((path.to_owned(), error));
                return;
            }
        };
        let mut per_file: BTreeMap<u32, usize> = BTreeMap::new();
        for item in &items {
            *per_file.entry(item.tag).or_default() += 1;
            match item.tag {
                1014 => *self.levels.entry(item.word(0).unwrap_or(0)).or_default() += 1,
                13007 if item.payload.first().is_some_and(|b| *b != 0) => {
                    self.frond_files.insert(path.to_owned());
                }
                _ => {}
            }
        }
        for (tag, n) in per_file {
            let stats = self.tags.entry(tag).or_default();
            stats.occurrences += n;
            stats.files += 1;
            stats.min_per_file = if stats.files == 1 {
                n
            } else {
                stats.min_per_file.min(n)
            };
            stats.max_per_file = stats.max_per_file.max(n);
        }
        for check in Check::ALL {
            if check.passes(&items) {
                *self.passes.entry(check).or_default() += 1;
            } else {
                self.check_failures
                    .entry(check)
                    .or_default()
                    .push(path.to_owned());
            }
        }
    }

    pub fn walked(&self) -> usize {
        self.files - self.failures.len()
    }

    /// A name is verified only by a check that every walked file passes.
    pub fn name_status(&self, tag: u32) -> NameStatus {
        let Some(check) = Check::ALL.into_iter().find(|c| c.verifies().contains(&tag)) else {
            return NameStatus::Open;
        };
        match self.passes.get(&check) {
            Some(&n) if n == self.walked() && n > 0 => NameStatus::Verified(check),
            _ => NameStatus::Refuted(check),
        }
    }

    /// The Markdown report, deterministic for a given corpus.
    pub fn render(&self) -> String {
        use std::fmt::Write;
        let mut out = String::new();
        let o = &mut out;
        // `fmt::Write` into a `String` cannot fail.
        let _ = writeln!(o, "## Walk\n");
        let _ = writeln!(
            o,
            "{} of {} files walked to exactly their last byte.\n",
            self.walked(),
            self.files
        );
        for (path, e) in &self.failures {
            let _ = writeln!(
                o,
                "- `{path}`: {} at byte {} (tag {:?})",
                e.reason, e.offset, e.tag
            );
        }
        let _ = writeln!(
            o,
            "## Checks\n\n| Check | Claim | Files passing |\n|---|---|---:|"
        );
        for check in Check::ALL {
            let _ = writeln!(
                o,
                "| {check:?} | {} | {} / {} |",
                check.describe(),
                self.passes.get(&check).copied().unwrap_or(0),
                self.walked()
            );
        }
        for (check, paths) in &self.check_failures {
            let _ = writeln!(o, "\nFailing {check:?}: `{}`", paths.join("`, `"));
        }
        let _ = writeln!(o, "\n## Shapes the runtime dictionary disagrees with\n");
        let mut disagreements = 0;
        for &tag in self.tags.keys() {
            let (runtime, lead) = (dispatch_tag(tag), lead_kind(tag));
            if runtime != SptTagKind::Unknown && Some(runtime) != lead {
                disagreements += 1;
                let _ = writeln!(o, "- {tag}: runtime `{runtime:?}`, census `{lead:?}`");
            }
        }
        if disagreements == 0 {
            let _ = writeln!(o, "None.");
        }
        let _ = writeln!(o, "\n## Levels and fronds\n");
        for (levels, n) in &self.levels {
            let _ = writeln!(o, "- {levels} levels (tag 1014): {n} files");
        }
        let _ = writeln!(
            o,
            "- Files with tag 13007 non-zero: `{}`",
            self.frond_files
                .iter()
                .map(String::as_str)
                .collect::<Vec<_>>()
                .join("`, `")
        );
        let _ = writeln!(
            o,
            "\n## Parameter table\n\nNames are leads. \"open\" means no check here tests \
             the name.\n\n| Tag | Family | Shape | Files | Per file | Occurrences | Name lead | \
             Name status |\n|---:|---:|---|---:|---|---:|---|---|"
        );
        for (&tag, s) in &self.tags {
            let status = match self.name_status(tag) {
                _ if lead_name(tag).is_empty() => "no name".to_owned(),
                _ if MARKERS.contains(&tag) => "marker".to_owned(),
                NameStatus::Verified(c) => format!("verified ({c:?})"),
                NameStatus::Refuted(c) => format!("**refuted** ({c:?})"),
                NameStatus::Open => "open".to_owned(),
            };
            let per_file = if s.min_per_file == s.max_per_file {
                s.min_per_file.to_string()
            } else {
                format!("{}–{}", s.min_per_file, s.max_per_file)
            };
            let shape = match lead_kind(tag) {
                Some(FixedBytes(n)) => format!("{n} bytes"),
                Some(ArrayBytes { stride }) => format!("count × {stride} bytes"),
                Some(kind) => format!("{kind:?}"),
                None => String::new(),
            };
            let _ = writeln!(
                o,
                "| {tag} | {} | {shape} | {} | {per_file} | {} | {} | {status} |",
                family(tag),
                s.files,
                s.occurrences,
                lead_name(tag)
            );
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn word(out: &mut Vec<u8>, v: u32) {
        out.extend_from_slice(&v.to_le_bytes());
    }

    fn string(out: &mut Vec<u8>, tag: u32, text: &str) {
        word(out, tag);
        word(out, text.len() as u32);
        out.extend_from_slice(text.as_bytes());
    }

    #[test]
    fn table_has_no_duplicate_tags() {
        let mut seen = BTreeSet::new();
        for tag in MARKERS.iter().chain(PAYLOADS.iter().map(|p| &p.0)) {
            assert!(seen.insert(*tag), "tag {tag} listed twice");
        }
    }

    #[test]
    fn walk_consumes_every_shape_to_the_last_byte() {
        let mut b = Vec::new();
        string(&mut b, 1000, "__IdvSpt_02_");
        word(&mut b, 1001);
        word(&mut b, 2002);
        b.push(1);
        word(&mut b, 10002);
        word(&mut b, 1);
        b.extend_from_slice(&[0; 32]);
        word(&mut b, 4001);
        b.extend_from_slice(&[0; 12]);
        let items = walk(&b).expect("walks");
        assert_eq!(
            items.iter().map(|i| i.tag).collect::<Vec<_>>(),
            [1000, 1001, 2002, 10002, 4001]
        );
        assert!(Check::VersionString.passes(&items));
        assert!(Check::UnitQuads.passes(&items));
    }

    #[test]
    fn walk_rejects_unknown_truncated_and_oversized_input() {
        let mut unknown = Vec::new();
        word(&mut unknown, 12_345);
        assert_eq!(walk(&unknown).unwrap_err().tag, Some(12_345));

        let mut short = Vec::new();
        word(&mut short, 2005);
        short.push(0);
        assert_eq!(
            walk(&short).unwrap_err().reason,
            "payload runs past end of file"
        );

        let mut huge = Vec::new();
        word(&mut huge, 10002);
        word(&mut huge, u32::MAX);
        assert_eq!(walk(&huge).unwrap_err().reason, "count over the cap");

        assert_eq!(walk(&[1, 2]).unwrap_err().reason, "trailing bytes");
    }

    #[test]
    fn curve_grammar_is_strict() {
        let text = "BezierSpline 0.5\t0.5\t0.15\n{\n\n\t2\n\t0 1 1 0 0.1\n\t1 0 0 -1 0.2\n\n}\n";
        let curve = parse_curve(text).expect("parses");
        assert_eq!(curve.header, [0.5, 0.5, 0.15]);
        assert_eq!(curve.points.len(), 2);
        assert_eq!(curve.points[1].direction, [0.0, -1.0]);
        for bad in [
            "BezierSpline 0 1 0 { 2 0 1 1 0 0.1 }",
            "BezierSpline 0 1 0 { 1 0 1 1 0 0.1 } extra",
            "BezierSpline 0 1 NaN { 0 }",
            "Spline 0 1 0 { 0 }",
        ] {
            assert_eq!(parse_curve(bad), None, "{bad}");
        }
    }

    #[test]
    fn a_name_is_verified_only_when_every_walked_file_passes_its_check() {
        let file = |declared: u32| {
            let mut b = Vec::new();
            word(&mut b, 1006);
            word(&mut b, declared);
            string(&mut b, 4003, "leaf.tga");
            b
        };
        let mut census = Census::default();
        census.add("a", &file(1));
        assert_eq!(
            census.name_status(1006),
            NameStatus::Verified(Check::LeafMapCount)
        );
        census.add("b", &file(2));
        assert_eq!(
            census.name_status(1006),
            NameStatus::Refuted(Check::LeafMapCount)
        );
        assert_eq!(census.name_status(2005), NameStatus::Open);
    }
}
