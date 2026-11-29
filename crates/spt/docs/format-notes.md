# SpeedTree `.spt` Format — Observation Log

Black-box reverse-engineering notes for the SpeedTree binary container
shipped by Oblivion / Fallout 3 / Fallout New Vegas. **No SDK code, no
SDK header copying, no SDK documentation paraphrasing.** Findings here
are derived from the recon harness (`crates/spt/src/recon/`) running
over vanilla BSAs, cross-referenced against the TREE record's
sub-record layout in `crates/plugin/src/esm/records/tree.rs`.

Every claim below is dated and tied to the recon pass that produced
it. Stale claims get struck through (or removed) when a later pass
contradicts them — see project memory `feedback_audit_findings.md`
for the audit-hygiene policy this file follows.

---

## 2026-05-09 — Phase 1.2 baseline corpus sweep

Run command:
```
cargo run -p byroredux-spt --features recon --example spt_recon -- \
    "Fallout New Vegas/Data/Fallout - Meshes.bsa" \
    "Fallout 3 goty/Data/Fallout - Meshes.bsa" \
    "Oblivion/Data/Oblivion - Meshes.bsa"
```

### Per-archive corpus stats

| Game | `.spt` files | Total bytes | Min | Median | Max |
|---|---:|---:|---:|---:|---:|
| FNV | 10 | 67 730 | 5 197 | 6 810 | 8 045 |
| FO3 | 10 | (same as FNV — partial overlap; see note below) | 5 197 | 6 810 | 8 045 |
| Oblivion | 113 | 750 741 | 5 131 | 6 865 | 8 793 |

Note on the FNV/FO3 figure overlap: both games' `Fallout - Meshes.bsa`
ship 10 `.spt` each, in the same byte-size range, but the **embedded
authoring paths differ** (FO3's strings reference `C:\Hope\Fallout3\…`
and `C:\Projects\Fallout3\…`, FNV's reference `C:\Noah\Fallout\…`).
So the file *count* is coincidental, not a duplication artifact.

### File size profile

All vanilla `.spt` files cluster in the **5 KB to 9 KB** range. That's
small enough that the parser can comfortably load the whole file into
memory before parsing — same approach as the NIF parser (`NifScene`
materialises every block up-front).

### Cross-reference: TREE record count vs `.spt` file count

| Game | TREE base records | `.spt` files in BSA | Notes |
|---|---:|---:|---|
| FNV | 3 | 10 | 70 % of `.spt` files unreferenced by vanilla TREE bases (DLC stubs / unused content) |
| FO3 | 9 | 10 | ~90 % referenced |
| Oblivion | 142 | 113 | TREE > `.spt` — multiple TREE bases share `.spt` geometry, vary only by tint / scale params at the TREE-record level |

(TREE counts come from `parse_real_esm.rs` integration test output.)

---

## Magic prefix — unified across all three games

**Major finding.** Every single one of the 133 vanilla `.spt` files
across FNV / FO3 / Oblivion begins with the same 20-byte signature:

```
offset 0  : E8 03 00 00          u32 LE = 1000   (presumed format version code)
offset 4  : 0C 00 00 00          u32 LE = 12     (length of next inline string)
offset 8  : 5F 5F 49 64 76 …     12 ASCII bytes  = "__IdvSpt_02_"
```

Pinned in `crates/spt/src/version.rs::MAGIC_HEAD`.

**Implication for the parser:** there's **no need for a V4-vs-V5 code
split** at the entry point. A single dispatcher recognises every
vanilla `.spt`. Whether the body section layout downstream of the
20-byte magic diverges between Oblivion (SpeedTree 4.x era) and
FO3/FNV (SpeedTree 5.x era) is **not yet confirmed unified** —
that's the next recon pass.

The string `__IdvSpt_02_` is the SpeedTree Reference Application
identifier; presence in vanilla content is observation-only and tells
us nothing about the body bytes. The SpeedTree exporter that produced
these files appears to have been the same build across the entire
2006–2010 Bethesda release window.

---

## Embedded printable strings — what the body carries

Across the three corpora, **printable ASCII runs ≥ 8 chars** found
inside `.spt` bodies fall into three families:

### Family A — exporter authoring paths

Source-asset paths from the SpeedTree authoring environment, e.g.

- `C:\Hope\Fallout3\Bushes\\WastelandShrub01Bark.tga`
- `C:\Projects\Fallout3\Game\Data\Trees\\OasisTreeTopBark01.dds`
- `C:\Hope\Fallout3\Trees\Pine\\PineBark01.tga`
- `C:\Hope\Fallout3\Trees\SugarMaple\\SugarMapleBark01.tga`
- `C:\Hope\IDV\Azalea\\ShrubAzaleaBark.tga`
- `C:\Noah\Oblivion\Trees\ShrubGeneric\\ShrubAzaleaBark.tga`
- `C:\Noah\Fallout\Trees\WastelandShrub01\\WastelandShrub01Bark.tga`

These are **build-time scribbles** stamped into the binary by the
SpeedTree exporter. They will not be present at runtime resolution —
the runtime texture path comes from the cross-referenced TREE record's
ICON sub-record. We can ignore exporter paths during parsing (skip the
length-prefixed string instead of resolving it).

### Family B — `BezierSpline <param>` entries

Hundreds of distinct `BezierSpline <number>` runs:

- `BezierSpline 0`, `BezierSpline 1`, `BezierSpline 0.5`,
  `BezierSpline 0.25`, `BezierSpline 0.05`, …
- Negative values: `BezierSpline -90`
- Larger values: `BezierSpline 3`

These mark **animation curve definitions**. SpeedTree's wind / branch
sway / leaf flutter system is curve-driven — each `BezierSpline` is a
named keyframe-animated parameter. The body bytes immediately
following each `BezierSpline` label likely carry control-point data
(observed printable runs of `<t> <v> <tan_in_x> <tan_in_y> <weight>`
shape — see Family C).

### Family C — control-point quintets

Repeating five-number runs that look like Hermite / Bezier control
points:

- `0 0 0.707107 0.707107 0.079604`
- `1 1 0.707107 0.707107 0.107006`
- `0 1 0.714831 -0.699297 0.079604`
- `1 0.000782381 0.699609 -0.714526 0.107006`
- `0 0.5 0.89466 0.446747 0.113537`

Pattern: `<t> <value> <tangent_x> <tangent_y> <weight>` — the standard
shape for a 2D Bezier control point in animation tooling.

The presence of these as **printable ASCII** is itself a finding:
SpeedTree's exporter is serialising at least some of the body as
text-encoded floats with delimiter spaces, not pure binary IEEE 754.
That's unusual for a binary container. It suggests the format may be
either:
1. Mixed binary + length-prefixed-text-blob sections (a hybrid that
   matches the Family A authoring-path strings), or
2. A "binary container" that's mostly thin wrapping around an inner
   text serialisation — like SpeedTree's Reference Application output
   format, which is documented externally as text-mode in some
   community write-ups.

The next recon pass needs to confirm which one.

---

## Open questions for Phase 1.3

1. **Section structure.** Where does the magic header end and the
   body begin? Is the body chunked (TOC + sized sections) or
   sequential? Recon pass 2: hunt for repeated 4-byte tags after the
   magic; cross-reference against file size to confirm section offsets
   sum to file length.
2. **Text vs binary.** Family C printable runs suggest large stretches
   of body bytes are text-encoded floats. How is the textual region
   delimited? Length-prefixed string blocks (matching the Family A
   pattern), or terminator-driven (newlines / null bytes)?
3. **Geometry layout.** Branches / fronds / leaves are the visible
   primitives. Where do their vertex / index buffers live? If the body
   is mostly text, geometry might be in distinct tail-side binary
   sections.
4. **Leaf billboard layout.** TREE record's `SNAM` carries leaf
   indices. The `.spt` must carry corresponding leaf-card definitions
   keyed by index. Recon: dump bytes between Family-B `BezierSpline`
   labels and look for repeating ~32-byte structs (position + size +
   UV rect).
5. **Oblivion-vs-FO3/FNV body divergence.** Confirmed unified at the
   magic prefix. Body sections may still differ — recon pass 2
   compares section structure across the two eras.

---

## Acceptance gate (per the SpeedTree compatibility plan)

Phase 1.3 commits to a real parser only when the recon harness
partitions ≥ 95 % of FNV's `.spt` corpus into known sections (i.e.
when section count / section types / section size totals are predicted
correctly for ≥ 9 of FNV's 10 vanilla files). Below that, Phase 1
ships the **placeholder fallback**: a yaw-billboard quad textured with
the TREE record's `ICON` and sized by `BNAM`. Strictly better than
today's silent drop.

---

## 2026-05-09 (later) — Phase 1.3 prep, single-file dissection

`spt_dissect` (companion to `spt_recon`) drills into one
representative `.spt` and dumps post-magic hex + every printable
ASCII run + length-prefix string candidates. First target was
`trees\euonymusbush01.spt` (FNV, 6 757 B, magic OK). Findings.

### Body is a TLV stream of (u32 tag, payload) pairs

After the 20-byte magic, the file is a sequence of records keyed on a
4-byte little-endian tag. The payload type depends on the tag:

```
20: ea 03 00 00 d0 07 00 00 31 00 00 00 43 3a 5c 48
36: 6f 70 65 5c 46 61 6c 6c 6f 75 74 33 5c 42 75 73
52: 68 65 73 5c 5c 57 61 73 74 65 6c 61 6e 64 53 68
68: 72 75 62 30 31 42 61 72 6b 2e 74 67 61 d1 07 00
84: 00 00 80 89 44 d2 07 00 00 00 d3 07 00 00 00 00
100: c8 42 d5 07 00 00 61 99 04 00 d6 07 00 00 00 00
```

Decoded:

| Offset | u32 LE | Decoded |
|---:|---:|---|
| 20 | 1002 | tag (`0x3EA`, leading parameter, payload type unknown) |
| 24 | 2000 | tag (`0x7D0` — bark texture string follows) |
| 28 | 49 | u32 length of next inline string |
| 32 | — | 49 ASCII bytes: `C:\Hope\Fallout3\Bushes\\WastelandShrub01Bark.tga` |
| 81 | 2001 | tag (`0x7D1`) |
| 85 | f32 1100.0 | f32 payload |
| 89 | 2002 | tag (`0x7D2`) |
| 93 | f32 0.0 | f32 payload |
| 97 | 2003 | tag (`0x7D3`) |
| 101 | f32 100.0 | f32 payload |
| 105 | 2005 | tag (`0x7D5`) |
| 109 | (inline data) | (next field per tag's dispatch) |

So the runtime parser shape is:

```
loop {
    let tag = read_u32_le()?;
    match tag {
        2000 | 2010 | … => read_length_prefixed_string()?,  // texture / curve
        2001..=2007 | … => read_f32_le()?,                  // numeric params
        1016 | …        => begin_subsection(),              // nested
        _               => bail / log / skip,
    }
}
```

The full tag dictionary is what Phase 1.3 still has to enumerate by
walking the dissector across more `.spt` corpora and building the
observed-tag → payload-type map.

### Strings are u32-length + raw ASCII (no NUL terminator)

Confirmed via the length-prefix candidate scan — every string in the
file (texture path, exporter scribble, **and the BezierSpline curve
blobs**) has the same shape: `u32 LE length | length raw ASCII bytes`.
No NUL terminator. No alignment padding.

The `__IdvSpt_02_` magic itself is one of these length-prefixed
strings (offset 4: `len=12`, payload starts at offset 8).

### `BezierSpline` curves are length-prefixed *text* blobs

The Family-B `BezierSpline` runs identified in the corpus sweep are
not separate fields — they're each a single length-prefixed string
holding the entire curve as text. Sample (FNV bush, offset 142):

```
len=92, payload:
"BezierSpline 0\t1\t0\n{\n\n\t2\n\t0 0 0.707107 0.707107 0.079604\n\t1 1 0.707107 0.707107 0.107006\n\n}\n"
```

Curve format (eyeball-derived; not verified beyond pattern match):

```
BezierSpline <a>\t<b>\t<c>\n
{\n\n
    \t<num_control_points>\n
    \t<t> <v> <tan_x> <tan_y> <weight>\n
    \t<t> <v> <tan_x> <tan_y> <weight>\n
    …
    \n
}\n
```

The text-blob serialisation is unusual but consistent. It means
curve values can be parsed with `str::split_whitespace` /
`f32::parse` rather than IEEE 754 reads — handy for testing, and
rules out per-platform endian / NaN-handling drift.

### Geometry is in the binary tail

Past offset ~5060 the printable-run scan starts producing junk
characters (`?333?`, `?ff&?`, `L=.#`) — that's the binary geometry
+ leaf-billboard payload past the last text curve. File tail:

```
6693: 00 00 00 25 4e 00 00 00 00 80 3f 00 00 80 3f 00
6709: 00 00 00 00 00 80 3f 00 00 00 00 00 00 00 00 00
6725: 00 80 3f 00 00 00 00 21 4e 00 00 08 52 00 00 00
6741: 00 80 3e 09 52 00 00 cd cc cc 3e f0 55 00 00 00
```

The repeated `00 00 80 3f` = f32 `1.0` blocks suggest float-vector
data (positions / UVs / normals). Tag `0x4E25` (= ~~19 989~~ **20 005**)
and `0x4E21` (= ~~19 985~~ **20 001**) at offsets 6 696 / 6 732 fit the
TLV pattern at
much higher tag values than the parameter section's `~2000` band —
likely the geometry subsection IDs.

> **Corrected 2026-09-07 (#3808).** Two errors in the paragraph above,
> left in place because they are what four months of downstream docs
> were quoting. (1) The decimal conversions are **wrong by 16**:
> `0x4E25` = **20 005** and `0x4E21` = **20 001**. 19 985/19 989 occur
> in zero of the 159 corpus files. (2) "Geometry subsection IDs" is not
> what these are — the region is this same TLV parameter stream
> continuing past `parser::TAG_MAX`, and no `.spt` is large enough to
> hold geometry. See the 2026-09-07 entry at the end of this file.

### Updated parser plan for Phase 1.3

1. Validate the 20-byte magic (`MAGIC_HEAD` already pinned).
2. Implement a TLV-stream reader: read u32 tag, dispatch on tag.
3. Build the tag → payload-type table iteratively from corpus
   dissections (`spt_dissect` runs across additional files).
4. Curves: length-prefix string → `parse_bezier_spline_text(s: &str)`
   — pure text parser, fully unit-testable.
5. Geometry tail: deferred to a follow-up sub-phase once the TLV
   walker reaches the high-tag (~~19 985~~ **20 001**+) region cleanly.
   *(2026-09-07, #3808: the region is reached, and is not geometry —
   see the closing entry of this file.)*

Acceptance gate stays: ≥ 95 % of FNV's `.spt` corpus parses through
the TLV walker without falling into the unknown-tag bail-out.

---

## 2026-05-09 (later still) — Phase 1.3 analyzer pass: tag dictionary

`spt_dissect` scales to one file at a time. Two new corpus-wide
analyzers fold its findings into a dictionary:

- **`spt_tagmap`** — walks the file as a TLV stream and records
  per-tag (string vs bare-marker vs inline) classification. Handles
  the three classification kinds explicitly. Bails when the next
  4-byte tag falls outside `[100, 13 999]`.
- **`spt_transitions`** — scans every aligned position for tag-shaped
  values and records `(tag, byte_distance_to_next_tag, next_tag)`.
  The modal byte distance per tag is the empirically observed
  payload size, recovered without committing to any one
  classification heuristic up front. This is what cracked the
  variable-payload-size cases (tag 2002 has a 1-byte payload, not
  4 — explains the original walker's bail-out at offset ~93).

### Recovered tag → payload-size table

Run command (as of 2026-05-09):
```
cargo run -p byroredux-spt --features recon --example spt_transitions -- \
    "Fallout New Vegas/Data/Fallout - Meshes.bsa" \
    "Fallout 3 goty/Data/Fallout - Meshes.bsa" \
    "Oblivion/Data/Oblivion - Meshes.bsa" \
    > /tmp/spt_transitions.md
```

Aggregated across 133 files. Confidence ≥ 99 % unless noted.

#### Bare markers (0-byte payload)

These tags consume only their own 4 bytes and the next thing in the
stream is another tag. They serve as section / structure markers.

`1001`, `1002`, `1003`, `1004`, `1005`, `1007`, `1008`, `1009`, `1010`, `1011`, `1012`, `1015`, `1016`, `1017`, `5644`, `8000`, `8001`, `9000`, `9001`, `9005`, `9006`, `10000`, `10001`, `11000`, `11001`, `12000`, `12001`, `13000`, `13005`

#### 4-byte payload (u32 / f32, type per tag)

`1006`, `1014`, `2001`, `2003`, `2005`, `2006`, `2007`, `3000`, `3001`,
`3002`, `3004`, `3005`, `3007`, `3008`, `3010`, `4002`, `4007`, `5005`,
`6008-6014`, `8002`, `8004`, `8006`, `8007`, `8008`, `9002-9004`,
`9007-9014`, `10003`, `10004`, `11002`, `13002`, `13003`, `13004`,
`13006`, `13009-13012`

Sample values (confirmed via `spt_dissect`):
- `2001` — f32 1100.0 (consistent across all 133 files)
- `2003` — f32 100.0
- `2005` — f32 0.0 (or close)

#### 1-byte payload (u8 / bool)

`2002`, `3003`, `3006`, `3009`, `5006`, `6015`, `6016`, `13007`

These were the "stuck" cases for the pre-transition walker — the
1-byte payload doesn't fit u32 alignment, and reading the next
4 bytes produces nonsense.

#### 12-byte payload (vec3 / 3 × f32 — color or coord triple)

`4001`, `4004`, `4005`, `4006`, `5000-5004`

Likely: leaf-card colour tints + tree-frame vec3 parameters.

#### Variable / string-prefix payload

`2000` — u32 length + raw ASCII (texture path; observed lengths 26-89 B)
`4003` — u32 length + raw ASCII (texture path; 21-84 B)
`6000-6007`, `6017` — u32 length + raw ASCII text blobs. **These
  are the BezierSpline curve definitions** — each is a 90-200 B
  text-encoded curve. ~85% of curve tags carry strings; the 0-B
  cases in the histogram are confounders from the analyser misreading
  a string-length value as a tag (numeric coincidence — see
  "false-tag confounders" below).

`13001` — string payload, observed lengths 62-525 B. Modal length
  75 B (~41 % of cases). Probably a name / metadata string.

#### 52-byte fixed payload

`8003`, `8005`, `8009` — fixed 52-byte payloads, 100 % confidence.
Layout unknown (52 bytes = 13 × f32 = matrix-ish? or 12 floats + 4
bytes flags?). Likely leaf billboard descriptors.

#### Other notable tags

- `6017` — string-prefix tag with a wide length distribution.
- `10002` — `u32 count + count × 32 B` (8 f32s per entry; #4122
  corrected the 2026-05-09 stride-1 reading).
- `10003` — `u32 count + count × 32 B`, same entry shape as `10002`
  (#4122 corrected the stride-8 reading).
- `13008` — modal 11-byte payload; probably small fixed struct.
- `13013` — 4-byte payload, a lone f32 (the same ≈0.0509 constant in
  every corpus sample; #4122 corrected the 7-byte reading).
- `12002` (16 B), `12003` (20 B) — sized as `FixedBytes` in `tag.rs`.
  This section originally recorded **no corpus observation for either**;
  #4122's 2026-09-24 tail walk supplied one (see "Side confirmation"
  under the desync entry): both decode cleanly to their next tags, so
  the sizes are boundary-verified even though their interiors remain
  unpinned. `12000`/`12001` appear among the bare markers above. An
  earlier revision of `tag.rs`'s comment glossed 12002 as
  "4 × f32 = matrix row?" — that was an unsupported interpretation
  riding along with the load-bearing size and has since been removed.

### False-tag confounders

The analyser sometimes reports tags in unusual ranges that aren't
real tags but coincidentally fall in `[100, 13 999]`:

- **String length values** — every BezierSpline string body has a
  u32 length prefix. Curve text blobs are typically 90-200 bytes,
  so the length values land in `[100, 200]` and look like tags.
  Confirms our `100-212` "tags" all → successors `{6001-6008, 1017}`,
  i.e. they're really string lengths and the next real tag is the
  one after the curve body.
- **Hex-aligned multiples** — `4096` (0x1000), `4608` (0x1200),
  `5376` (0x1500), `5888-7680` (0x1700-0x1E00), `11776` (0x2E00),
  `13568` (0x3500). All have successor uniformly `13001`. These
  are likely length values of preceding `13001` payloads, or some
  other fixed-section-length field. Either way, not standalone tags.

Both confounder classes are easy to filter at parse time: a real
TLV walker advances the stream by `tag_width + payload_width` and
never reads inside a string body.

### Updated Phase 1.3 parser plan

1. **Walker module `crates/spt/src/tlv.rs`.** Defines
   `SptTagKind { Bare, U8, U32, F32, Vec3, FixedBytes(u32), String,
   Unknown }` and a `dispatch_tag(tag: u32) -> SptTagKind` lookup
   driven by the dictionary above.
2. **Reader module.** `read_u32_le`, `read_string_lp`, etc., wrapped
   in a `SptStream` shaped like `NifStream`.
3. **TLV walker** consumes (tag, payload) pairs until tag is outside
   `[TAG_MIN, TAG_MAX]` — that's the binary geometry tail, deferred.
4. **Test corpus.** Run the walker through every `.spt` in the
   FNV/FO3/OB BSAs; assert ≥ 95 % FNV files reach the geometry tail
   with zero unknown-tag bail-outs in between.
5. **Synthetic fixtures.** Build a tiny known-tags `.spt` byte
   sequence for unit tests — round-trips parse_spt, no game-data
   dependency in CI.
6. **Curve text parser** (`parse_bezier_spline(s: &str)`) — pure
   whitespace-and-newline split, populates a typed
   `Vec<BezierKey { t, value, tan_in, tan_out, weight }>`.

The dictionary above stays an observation log — it gets re-derived
every time `spt_transitions` runs. The parser code embeds a smaller,
opinionated subset (the modal payload size for each tag) and falls
back to `Unknown` for anything outside the table.

---

## 2026-05-09 (later still still) — Phase 1.3 parser landed

The TLV walker is live in `crates/spt/src/{tag.rs, stream.rs, scene.rs,
parser.rs}`. Public entry point: `pub fn parse_spt(bytes: &[u8]) ->
io::Result<SptScene>`. Run it as:

```rust
use byroredux_spt::parse_spt;
let scene = parse_spt(&bytes)?;
println!("{} entries", scene.entries.len());
println!("bark: {:?}", scene.bark_textures());
println!("leaf: {:?}", scene.leaf_textures());
println!("curves: {} blobs", scene.curves().len());
```

### Acceptance gate hit on first ship

The plan's gate was ≥ 95 % FNV coverage. Observed in the
`parse_real_spt::*` integration tests (env-var gated, `#[ignore]`):

| Game | Files | Coverage |
|---|---:|---:|
| FNV | 10 | **100 %** |
| FO3 | 10 | **100 %** |
| Oblivion | 113 | **96.46 %** |

The 4 Oblivion outliers (e.g. `trees\shrubms14boxwood.spt`) parse
cleanly all the way to the last known tag (`13005`) and bail on
the next u32 — value `104`, in `[TAG_MIN, TAG_MAX]` but unknown.
Inspection via `spt_walk` confirms `104` is the **length prefix of
a trailing curve text blob** in those files: tag `13005` ends one
section, and the next section in those files appears to be a list
of curve strings without their own tag headers (or with a tag that
the analyser miscategorised as a string-length confounder). The
walker's behaviour is correct in the sense that the parameter
section walked is intact; the 4-file gap is a follow-up dictionary
refinement, not a parser bug.

### Dictionary corrections from the first parse pass

* **Tag `4000`** — initially missed. Has a 1-byte (`u8`) payload at
  modal=1B / 100 % confidence. Every vanilla `.spt` carries it at
  ~offset 4500-5800; the walker bailed on it before this fix.
* **Tag `10002`** — analyser histogram was bimodal (`4 / 68 / 100 /
  132 / 164 / 196 B`). Re-classified as `ArrayBytes { stride: 1 }`
  — a `u32 count + count bytes` blob. Same shape as a String but
  binary, so the existing `read_string_lp`-style reader works
  modulo the value-type distinction.
  *#4122 correction (2026-09-24): the buckets are `4 + N×32` for
  N ∈ {0, 2, 3, 4, 5, 6} — the stride is 32 (8 f32s per entry), not 1.
  The stride-1 reading under-consumed by 31 B per entry and desynced
  65 corpus files; see the 2026-09-24 entry below.*
* **Tag `10003`** — bimodal (`4 / 36 B`). `4 + 4×8 = 36` ⇒
  `ArrayBytes { stride: 8 }`. Removed from the U32 dispatch arm
  because the 4-byte case is just `count = 0` and the analyser's
  71 % U32-confidence was masking the array shape.

### New `SptTagKind::ArrayBytes { stride }` variant

Variable-payload tags ship as `u32 count + count × stride bytes`.
The parser stores them on the scene as
`SptValue::ArrayBytes { stride, count, bytes }` with the raw bytes
preserved for downstream typed decoding. Two confirmed cases today
(stride 1 and stride 8); future dictionary additions plug in here
when their histograms reveal an array-shaped pattern.

### Unit + integration test coverage

* 24 unit tests in `crates/spt/src/{tag,stream,scene,parser,version}.rs`
  — every dispatch arm + every reader primitive + a synthetic
  round-trip exercising every payload kind.
* 3 ignored integration tests in `crates/spt/tests/parse_real_spt.rs`
  asserting the ≥ 95 % coverage gate per game. Env-var gated
  (`BYROREDUX_FNV_DATA` / `_FO3_DATA` / `_OBL_DATA`) so CI doesn't
  require user-provided BSAs.

### Next sub-phase

* Refine the dictionary to absorb the 4 Oblivion outliers (likely a
  new tag in the 13005-13010 range with a complex payload).
* Decode the geometry tail past `tail_offset` — vertex / leaf-card
  binary blobs.
* Plug the parser into the importer (`crates/spt/src/import/`) so
  `byroredux/src/cell_loader.rs` can route `.spt` REFRs through
  the SpeedTree path.
* Curve-text decoder (`parse_bezier_spline_text`).

---

## Recon harness — how to reproduce

```bash
# Build with the recon feature.
cargo build -p byroredux-spt --features recon --example spt_recon

# Run over any combination of BSAs, redirect to your scratch file.
cargo run -p byroredux-spt --features recon --example spt_recon -- \
    /path/to/Fallout - Meshes.bsa \
    /path/to/Oblivion - Meshes.bsa \
    > /tmp/spt_recon.md
```

Output is plain Markdown (a per-archive table + per-bucket string
samples) — append it under a dated heading in this file when you run
a follow-up pass.

---

## 2026-05-13 — Tag 13005 bimodal payload (closeout of #999)

Four Oblivion vanilla `.spt` files emit tag 13005 with an optional
104-byte BezierSpline curve string instead of bare:

| File | Bail offset (pre-fix) |
|---|---:|
| `trees\treems14canvasfreesu.spt` | 6047 |
| `trees\treecottonwoodsu.spt` | 5477 |
| `trees\shrubms14boxwood.spt` | 4343 |
| `trees\treems14willowoakyoungsu.spt` | 5782 |

The other 109 vanilla files emit tag 13005 bare. Modal-classifier in
`spt_transitions` collapsed both forms to "Bare" because 109/113 ≫ 4/113.

**Resolution**: `SptTagKind::MaybeStringElseBare` (new variant). Walker
peeks the next u32 after the tag — if it's a known dictionary tag,
the current entry is `Bare`; otherwise consume `u32` length + raw
bytes as a `String`. Robust against observed vanilla (the 104-byte
curve length doesn't coincide with any dictionary tag).

### Zero-length candidate: `Bare` (settled 2026-08-29, #3531)

#1822 later narrowed the String arm further, requiring the peeked
candidate bytes to be printable-ASCII curve text. That left one length
the discriminator cannot discriminate: **zero**. `Iterator::all` is
vacuously true on an empty slice and `peek_string_lp_bytes` returns
`Some(&[])` for a declared length of `0`, so a bare 13005 before a tail
whose leading `u32` is `0` still took the String arm.

Measured before deciding: instrumenting the `MaybeStringElseBare` arm and
running it over every vanilla `.spt` in `Fallout - Meshes.bsa` (FNV, 10
files), `Fallout - Meshes.bsa` (FO3, 10) and `Oblivion - Meshes.bsa`
(113) reaches the arm **exactly 4 times across all 133 files** — the four
bimodal Oblivion files above, every one `len=104, plausible=true`. A
zero-length payload **never occurs in vanilla content**, so the corpus
cannot select the arm directly.

The **risk asymmetry** selects it instead. A zero-length curve string
carries no curve, so classifying it `Bare` discards nothing; classifying
a tail's leading `0` as a string consumes 4 bytes and desynchronises
every byte after it — the #1822 failure mode. `Bare` is therefore the
arm, enforced by the `!bytes.is_empty()` guard in
`is_plausible_spt_curve_string` and pinned by
`tag_13005_before_zero_leading_tail_resolves_as_bare`. Revisit only if
mod content is ever observed emitting a genuine zero-length 13005 string.

### Settled: tag `768` bail in the 4 outliers (corrected 2026-07-04, #1821; root-caused 2026-09-24, #4122)

After the #999 fix, the same 4 files decode 28 more entries each but
then bail again — the walker reads tag `768` (offsets 4507 / 5641 /
5946 / 6211) and stops, since `768` is in-range (`TAG_MIN..=TAG_MAX`)
but not in `dispatch_tag`'s dictionary, so it's recorded into
`unknown_tags` rather than misparsed.

An earlier version of this note dismissed `768` as a mis-decode,
claiming the real read at that point was tag `14007` (out of the then
`TAG_MAX = 13999` range) at a hand-picked hex offset 3 bytes earlier.
That was wrong — reproduced against the live corpus
(`shrubms14boxwood.spt`, `Oblivion - Meshes.bsa`) via `spt_walk`:

```text
  off   4488  tag 13012  U32(0)
  off   4496  tag 13013  Fixed(7 bytes)
unknown_tags = [(768, 4507)]
tail_offset  = 4507
```

The walker's own byte accounting explains this exactly — no mis-decode
involved. Tag `13013` (`FixedBytes(7)`) consumes 4 (tag) + 7 (payload)
= 11 bytes starting at 4496, landing the cursor at 4507:

```text
4496: d5 32 00 00              tag u32 = 13013
4500: cc cc 4c 3d               payload bytes 0-3 (f32 ≈ 0.05)
4504: b7 36                     payload bytes 4-5 (u16 = 0x36b7 = 14007)
4506: 00                        payload byte 6    (u8 = 0)
4507: 00 03 00 00               next tag u32 = 0x0300 = 768  ← walker bails here
```

The `14007` value the earlier note keyed off is real — it's the
trailing `u16` field inside tag `13013`'s own 7-byte payload (bytes
4504-4505), not a tag the walker ever reads as one. Eyeballing a hex
dump 3 bytes ahead of the walker's actual cursor is what produced the
false "14000-band" pattern; there is no evidence of any tag beyond
`TAG_MAX` here, and raising `TAG_MAX` would not touch this bail at
all — `768` is already inside `TAG_MIN..=TAG_MAX`.

Follow-up, corrected: this is an in-range, undictionaried tag (or
geometry-tail noise that happens to fall in `TAG_MIN..=TAG_MAX` by
chance — not yet distinguished). A `spt_transitions` pass focused on
what follows tag `13013` across the full corpus (not a `TAG_MAX` bump)
would tell us which. Non-blocking: the placeholder fallback already
covers these 4 trees and Oblivion remains above the 95 % acceptance
gate.

Tracked here rather than as a dedicated issue — the placeholder
fallback already covers these 4 trees today, and Oblivion is well
above the 95 % acceptance gate.

**Root cause (2026-09-24, #4122)**: both readings above were wrong in
the same way — `13013`'s payload is **4 bytes** (the lone f32 at
4500-4503), not 7. The "768" word is a misaligned read *inside* the
region after it: with the true boundary at 4504, the tail opens with
tag `14007` (u32 payload `3`) then `14008` — the exact recurring
tail-side cluster (`14007` ranks in 151/159 tails, once per file, 8 B
before `14008` in every one). The "trailing u16 = 14007" reading
happened to point at real bytes but attributed them to the payload;
the "768 = in-range unknown tag" reading kept the walker stopping 3
bytes into the tail. With `FixedBytes(4)` the 4 outliers walk past
`13013` and stop cleanly on `14007`, no unknown tag. The byte-level
decode is in the 2026-09-24 entry below.

---

## 2026-09-07 — Phase 2.1 geometry-tail dissection (closeout of #3808)

Run with the new `spt_tail` recon tool over FNV + FO3 + Oblivion (incl.
Shivering Isles) `Meshes` archives — **159 files, all 159 parsed**:

```bash
cargo run -p byroredux-spt --features recon --example spt_tail -- \
    ".../Fallout New Vegas/Data/Fallout - Meshes.bsa" \
    ".../Fallout 3 goty/Data/Fallout - Meshes.bsa" \
    ".../Oblivion/Data/Oblivion - Meshes.bsa" \
    ".../Oblivion/Data/DLCShiveringIsles - Meshes.bsa"
```

Three findings, in the order they invalidate each other's premises.

### 1. The two candidate markers never existed — arithmetic error

The 2026-05-09 note reads `0x4E25` as 19 989 and `0x4E21` as 19 985.
Both conversions are wrong by exactly 16:

| hex | claimed decimal | actual decimal |
|---|---:|---:|
| `0x4E25` | ~~19 989~~ | **20 005** |
| `0x4E21` | ~~19 985~~ | **20 001** |

19 985 and 19 989 appear in **zero** of the 159 corpus tails. 20 001 and
20 005 appear in **100 %** of them, exactly once per file. The error
propagated verbatim into `exal-trees.md` §3.2 and §10 and into #3808's own
body, so "confirm or refute the two candidate markers" was unanswerable as
written — the named values are not in the data.

### 2. The tail is not a geometry section — it is this same TLV stream

`parser::TAG_MAX = 13_999` is a hard cap: the walker stops at the first
u32 outside `TAG_MIN..=TAG_MAX` and records that offset as `tail_offset`.
Every tag family found past it sits immediately above that constant
(14 000 / 15 000 / 16 000 / 18 000 / 19 000 / 20 000 / 21 000 / 22 000
bands), which is what a continuing tag vocabulary looks like, not what a
geometry payload looks like.

Measured: **159 / 159 files (100 %)** contain values past `tail_offset`
that the *existing* parameter dictionary already classifies, at 4-byte
alignment. Not stragglers — a coherent recurring set:

| known tag past `tail_offset` | files (of 159) |
|---:|---:|
| 10001, 10004, 13000, 13002, 13003, 13004, 13005 | 151 |
| 13006, 13007 | 149 |
| 10003 | 147 |

The byte-exact confirmation, from `trees\treecottonwoodsu.spt`
(Oblivion), reading from `tail_offset + 1`:

```
5646: b8 36 00 00   tag   14008
5650: 01 00 00 00   u32   1
5654: d0 32 00 00   tag   13008        ← already in the dictionary
5658: 01 00 00 00   u32   1
5662: b0 36 00 00   tag   14000
5666: b2 36 00 00   tag   14002
5670: 10 00 00 00   u32   16           ← length prefix
5674: 44 65 66 61 …  "DefaultFrond.tga" (exactly 16 bytes)
5690: b3 36 00 00   tag   14003
```

This is the `SptTagKind::String` shape — `u32` length then raw ASCII —
already dictionaried for tags 2000 / 4003 / 13001. The declared length
matching the string's actual length **exactly** is what makes this
self-validating, and is why it is not the same class of claim as the
2026-07-04 note's debunked `14007` sighting: that one keyed off a single
value eyeballed 3 bytes off the walker's cursor, with nothing to check it
against. A length prefix that predicts its own payload boundary cannot be
produced by reading float data at the wrong offset.

### 3. `tail_offset` is a desync point, not a section boundary

For each file, the byte shift from `tail_offset` that maximises
known-tag hits:

| shift | files |
|---:|---:|
| 0 | 86 |
| 1 | 36 |
| 2 | 33 |
| 3 | 4 |

**46 % of the corpus needs a 1–3 byte shift to resync**, so in nearly half
of all files the walker stopped *inside* a payload it mis-sized rather
than at any boundary. `SptScene::tail_offset`'s doc comment ("start of the
binary geometry tail") describes something the data does not support.

*(2026-09-24, #4122: localized and fixed — mis-sized dictionary entries
`10002`/`10003` (stride) and `13013` (size); the corpus now reads
159/159 on the true boundary. See the 2026-09-24 entry below.)*

### 4. No baked geometry can be present at all

| metric | bytes |
|---|---:|
| smallest `.spt` in corpus | 5 131 |
| mean | 6 632 |
| **largest `.spt` in corpus** | **8 793** |

A single indexed mesh of N vertices carrying position + normal + UV as
`f32` costs 32 N bytes before indices. The largest file in the entire
corpus is under that cost for **274 vertices** — and that is the whole
file, parameter section included. Branch + frond + leaf-card geometry for
a tree does not fit in any `.spt` this corpus contains, at any layout.

Combined with what the parameter section already decodes — BezierSpline
curve text (Family B), control-point quintets (Family C), texture names
like `DefaultFrond.tga` — the consistent reading is that `.spt` is a
**procedural tree definition**, not a geometry container: parameters and
curves from which a generator produces the mesh. Whether that generator is
the IDV runtime is not observable from the files and does not need to be:
the engine-side consequence is the same either way, and ByroRedux cannot
decode geometry that is not in the file.

### Consequence for the rollout

`exal-trees.md` §3 asks for exactly this to be recorded rather than
silently abandoned: Phase 2.2 (branch/frond import "once 2.1 confirms the
layout") and 2.3 (leaf-card canopy) have no layout to confirm, because
there is no geometry to lay out. They need re-scoping, not scheduling.
Recorded in `exal-trees.md` §3 and §10; the option set belongs to a
follow-up design pass, not to this dissection.

What Phase 2.1 *did* unblock is a concrete, bounded parser task: the tag
bands past `TAG_MAX` are ordinary TLV in the format this crate already
walks. Raising the cap and dictionarying the 14 000–22 000 bands by the
same measured-modal-payload method that built the current table would
convert ~1 KB per file of currently-opaque bytes into parameters — with
the desync in finding 3 fixed first, since a walker that stops mid-payload
cannot be extended past the stop.

---

## 2026-09-24 — #4122: the desync localized to two mis-sized dictionary entries

The 2026-09-07 dissection (finding 3) measured that 73 of 159 corpus
files need a 1–3 byte shift from `tail_offset` to resync, and named the
follow-up: pair the per-file resync shift with the last decoded tag to
localize the culprit. Done — `spt_tail --culprit` (the shift computation
moved into the library as `parser::best_resync_shift` so the recon tool
and the acceptance-gate test share one implementation).

### The (last tag, kind) → shift histogram over all 159 files

| last decoded tag | kind | shift 0 | shift 1 | shift 2 | shift 3 |
|---:|---|---:|---:|---:|---:|
| 10002 | ArrayBytes (then stride 1) | 82 | 28 | 33 | 4 |
| 10003 | ArrayBytes (then stride 8) | 4 | 0 | 0 | 0 |
| 13013 | FixedBytes (then 7 B) | 0 | 8 | 0 | 0 |

65 + 8 = 73 — exactly the desync table's non-zero rows. Every desynced
file's walk ends at one of two array tags plus the fixed-size `13013`.

### Culprit 1: `10002` — stride 1 → 32

The count u32 is a **record count**, not a byte count: payload is
`count × 32 B` (8 f32s per entry). Byte-verified on FNV
`sugarmaple01` (count 2) and `whiteoak01` (count 3): the float run
after the count prefix ends **exactly at tag `10003`'s word** in both,
and entry 0 is byte-identical across files
(`1.0, 0.5, 0.0, 0.5, 0.0, 0.0, 1.0, 0.0`). The 2026-05-09 histogram
buckets re-read as `4 + N×32` for N ∈ {0, 2, 3, 4, 5, 6} — the old
note's "count u32 = N×64" mis-modeled the same numbers. The mod-4
arithmetic confirms per shift: under-consumption is `31×count`, and
`31×2 mod 4 = 2` (sugarmaple's shift), `31×3 mod 4 = 1` (whiteoak's).

The 82 shift-0 files ending at `10002` carried count 0 (or counts whose
31×N error is a multiple of 4 — see the gate below for why that no
longer matters).

### Culprit 2: `13013` — 7 → 4 bytes

A lone f32 (the same ≈0.0509 constant in every sample). With the true
boundary at payload+4, the tail opens with tag `14007` (u32 `3`) then
`14008` — clean TLV, byte-verified on all three Oblivion 13013-enders
(`shrubms14boxwood`, `treems14willowoakyoungsu`, `treems14canvasfreesu`).
This root-causes the "768 bail" section above: both the "14007 is a
tag 3 bytes off the cursor" claim (2026-07-04) and the "768 is an
in-range unknown tag" rebuttal (same day) were misaligned reads of the
same 12-byte region. `14007` *is* a real tail-side tag — it recurs in
151/159 tails, once per file, always 8 B before `14008` — it just sits
beyond `TAG_MAX`, where the walker never reaches it.

### Culprit 3 (found by the stronger gate): `10003` — stride 8 → 32

The shift only sees mis-sizing *mod 4*, so after fixing `10002` and
`13013` the corpus read 159/159 shift-0 — and still stopped inside a
payload in 39 Oblivion files (stop words: float bits `0x3F000000`, or
`0`). The new acceptance gate (stop word ∈ [14 000, 23 000]) caught
what the shift cannot. All 39 end at `10003`, count 1: the true payload
is `count × 32 B` (8 f32s), byte-verified on `shrubvinemaplesnow` —
`[1.0, 0.73, 0.0, 0.73, 0.0, 0.0, 1.0, 0.0]` ending exactly at tag
`10004`. The old "36 B = 4 + 4×8" bucket is `4 + 1×32`.

Side confirmation: the same tail decodes `12002` (16 B) and `12003`
(20 B) cleanly to their next tags — the two FixedBytes sizes that had
no recorded corpus observation now have one.

### Gate result

`parse_real_spt::walker_stops_on_true_tlv_boundary` (new, `#[ignore]`,
game-data gated): every non-EOF stop in the 159-file corpus must land
with its stop word in `[14 000, 23 000]` **and** resync shift 0.
Pre-fix: 86/159 shift-0, stop words including float bits, `768`, `0`.
Post-fix: **159/159 on boundary, 159/159 shift-0**; Oblivion's decoded
entry count rises 21 526 → 22 092 (the previously-skipped payloads are
now consumed and stored). FNV and FO3 were already boundary-clean and
stay so.

The desync fix is the precondition the 2026-09-07 closeout named for
raising `TAG_MAX` and dictionarying the 14 000–22 000 bands; the walker
now stops at the true boundary in every vanilla file, so that follow-up
can start from real boundaries instead of mid-payload stops.

---

## 2026-11-28 — whole-file tag census (`TREE-` PRD Phase 0, #7446)

**Method change, recorded.** Everything above was derived from the corpus
alone. This pass starts from **leads** in the format notes of the third-party
[spttools](https://github.com/anahuj/spttools) project, allowed by the PRD's
decision Q1. Its README declares the code GPL, so none of it is copied
(TREE-DEC-007). A lead is not a fact here until a corpus check agrees. No SDK
code or SDK documentation was used.

Tool: `examples/spt_census.rs` (`src/recon/census.rs`); generated report:
[tag-census.md](tag-census.md). The counts live there.

**Established on the whole vanilla corpus**

- With the lead payload shapes, every file walks from byte 0 to exactly its
  last byte with no tag outside the table. This supports the sizes. It says
  nothing about what a value means.
- The walk finds no tag at or above 71000, so no vanilla file carries the
  leaf-mesh section.
- Per-level blocks: tags 6000, 15003 and 16002 each occur once per level
  counted by 1014. Leaf and frond map blocks occur as often as 1006 and 13008
  declare.
- Every curve string fits one grammar: `BezierSpline`, three numbers, a point
  count, then five numbers per point. The third and fourth numbers of every
  point form a unit vector.
- The runtime dictionary (`tag.rs`) gives different shapes for some tags (see
  the report). It stops before most of them, which is why its walk never
  failed on them. Phase 1 must reconcile them when it raises `TAG_MAX`.

**Not established**

- All but four names are open (see the report's table).
- Which per-level block holds which level's generation settings, and what the
  leaf block reuses.
- What a curve's three header numbers and each point's values mean.
- How the size parameter (2006) becomes a world height. Across records, `BNAM`
  height divided by 2006 is not constant.

**Record-side observations** (base masters, 2026-11-28):

- The definition's 2005 value appears in the placing record's `SNAM` for 142 of
  154 `TREE` records; two records have no `SNAM`.
- `CNAM` fields 1–5, 7 and 8 fall in matching ranges in Oblivion, Fallout 3 and
  New Vegas, in the order UESP gives. Field 6 reads as a plausible integer
  radius except, all in Oblivion, ten zeros, seven records holding
  `0xCDCDCDC0` and one holding 48846700.
  *(Corrected the same day: first recorded as `0xCDCDCD00`, a misconversion of
  the measured value 3452816832.)*

All of these are reproduced by the checked-in
[record and placement census](tree-record-census.md), which supersedes the
uncommitted script they were first measured with.

**Placements the engine does not load.** `Oblivion.esm` authors 90 more
direct tree references than the parsed cell index holds. They sit in second
grid-less exterior cells of four worldspaces (`MS37World`, `Toddland`,
`TestGragtown`, `TestWorld`), found with a scratch script. The exterior walker
(`crates/plugin/src/esm/cell/wrld.rs`) skips any exterior CELL without `XCLC`
other than the persistent one, with all its references, not only trees, and
logs a warning. Whether the original treats such a cell as grid (0, 0) is not
established here.

---

## 2026-11-28 — reference billboards: framing and what silhouettes can tell (#7446)

Tool: `examples/spt_billboard_census.rs`; generated report:
[billboard-census.md](billboard-census.md). The figures live there.

**Framing (TREE-VER-003).** The canvas's bottom edge is the ground, with one
exception in the corpus (`wastelandundergrowth01`). The horizontal centre is
the **trunk axis**, not the outline's centre: among images with a narrow base,
the base sits at the canvas centre far more often than the outline does.
Most images fill the square from the ground or the trunk axis. This agrees
with the UESP tutorial's bottom-aligned square canvas and corrects its
"centred" for lopsided trees. It is an observation of the images, not of the
tool Bethesda used.

**What outline measures can tell.** They separate species well when the layout
is the same: every season pair shares its main seed. Between near-twins
(settings almost equal, main seed different) the measures spread nearly as
widely as between unrelated species, and limits taken from season pairs pass
none of them. This includes `dbush08` / `09` / `15`, whose shape settings
differ only in tags read as bark texture mapping. A measure of how the opaque
area spreads over height and distance from the trunk ranks a near-twin's
partner much nearer than chance, but far from reliably.

**Limits of this evidence.** There are nine near-twin pairs, all Shivering
Isles plants, several differing in a few other settings (the report lists
them). They are sparse, twisted shapes, likely the hardest case; dense
conifers may vary less between seeds. That is not measured. The measures were
chosen after looking at these pairs. A near-twin's seed is also not proven to
be the only cause of its different layout.

**Seen by eye, not by a measure** (one pass over a contact sheet): the images
of the six `TREE` records with no `ICON` (`DementiaTree01`, `02`, `04`, `10`,
`ShrubDeadBush`, `TreeKvatchBurnt`) are bare. Six `ms14` images
(`treems14canvasfreesu`, the four `treems14willowoak*`, `shrubms14boxwood`)
look painted and close to solid: candidates for the TREE-VER-009 list.

---

## 2026-11-28 — proposed tuning / held-out split (TREE-VER-011, #7446)

Generated: [species-split.md](species-split.md)
(`examples/spt_billboard_census.rs --split`; assignment in
`src/recon/split.rs`). It is a proposal until the PRD records the owner's
approval.

- Three draws, one salt, none after a generator existed. (1) Balanced by
  definition files, unused ones included. (2) Balanced by the models `TREE`
  records name: all 49 groups kept their side and only the totals changed.
  (3) The owner then chose to balance species that only Fallout records name
  apart from the rest, **after seeing that draw 2 held none of them out**, and
  before draw 3 was run. Six groups changed side.
- Draw 3 holds out `Pine01` and `WastelandUndergrowth01`, which only Fallout 3
  names. Its costs: no New Vegas model is held out (two of the three are Phase 2
  species, and `EuonymusBush01` fell to tuning); the linked oak-and-maple group
  and the euonymus group moved to tuning, so the held-out side is smaller and
  more nearly all Oblivion than before.
- Colour-form suffixes (`pink`, `blue`) were added to the species-name rule for
  this split. That moved a few pairs between the billboard census's "other
  forms" and "different species" classes; the report was regenerated. Its
  season-form and near-twin figures did not change.

---

## 2026-11-28 — what fixes a tree's world height (open, #7459)

The game data examined does not settle it. The measurements, their limits, the
provisional target the owner approved for the Phase 2 check and the ways to
close the question are in
[#7459](https://github.com/matiaszanolli/ByroRedux/issues/7459). They were made
by scripts that are not checked in. One result bears on code that is:
Oblivion's `MODB` equals max(`BNAM` width, height) × (1 + √2) / 2 in 132 of
142 records, so it is not an independent size. `compute_billboard_size`'s
`MODB` tier reads it as a width, with twice that as the height; no vanilla
record reaches that tier.


---

## 2026-11-28 — level blocks, leaf regions and one withdrawn name

The state of every Phase 0 verify item, with its evidence, is in
[phase0-findings.md](phase0-findings.md). On the format itself: each level's
settings sit in one 1016…1017 block, the last block is the leaf block, the
6010–6012 values are stored one block early, and leaf quad *i* (10002) is the
region of the record's `ICON` texture that leaf map *i* draws.

**Correction** to the tag census entry above: three names are verified, not
four. The check that "verified" 13008 compared a frond-map count of 1 with one
occurrence in every file, so it could not fail. The census no longer lets a
count that never varies verify a name.

## 2026-11-28 — one reader (TREE Phase 1, #7447)

The engine's reader and the census now share one walk and one shape table
(`src/tag.rs`). The engine's walk therefore reaches the last byte; the earlier
stop at tag 13 999 is gone, and with it `spt_tail`, which examined the bytes
past that stop. Entries above that mention either describe the reader as it was.

Compared with the previous reader on all 159 files (a session script, not
checked in):

- All 30 796 entries it produced come out with the same tag, offset and bytes.
  Two tags are typed differently. 10004 was read as a `u32` that is 0 in every
  file; it is a count of 32-byte quads. 13013 was four opaque bytes; it is a
  4-byte word.
- 13 645 further entries follow, to the last byte of each file.
- The texture paths of tags 2000 and 4003, which the placeholder reads, are the
  same in every file.
- The tag census regenerates with one change: the section listing the shapes on
  which the two readers disagreed is gone. The billboard, foliage,
  species-split and record censuses regenerate byte for byte.

Tags 13001 and 13008 never appeared in the previous walk, so its readings of
them (a string; 11 bytes) were not exercised on these files. 13001 is a marker,
followed by 15000 in all 159; 13008 is a 4-byte word.

13005: the previous reader decided at each occurrence whether the tag had a
payload (#999, #1822, #3531). In all 159 files it carries a non-empty curve
string, so it is now an ordinary counted string, which also reads an empty one.

A walk that cannot continue — a tag outside the table, a payload cut off, a
count over 64 KiB — now returns what it read with the tag, offset and reason.

## 2026-11-28 — `TREE` seeds and tree data decoded (TREE-DEC-006, -009, #7447)

`parse_tree` now reads `SNAM` as SpeedTree seeds and the 32-byte `CNAM` as
eight named fields with a signed integer Shadow Radius. Sources: UESP's
Oblivion TREE page and xEdit's TES4 and FO3 definitions. xEdit gives Shadow
Radius the default -842150464, which is `0xCDCDCDC0`, the filler seven
Oblivion records hold. xEdit's TES5 definition shows both four-letter names
reused: there `SNAM` is the harvest sound and `CNAM` is twelve wind floats, so
neither is decoded for a record whose model is not a `.spt`, or for another
`CNAM` length. The record census, regenerated through the new fields, is
byte-identical.

## 2026-11-29 — leaf cards: quad direction, origin and card size (TREE Phase 2, #7448)

From the settings of the four Phase 2 species and the `ICON` leaf sheets of the
three that have one (all tuning set; no reference billboard was read).

- **Quads (10002) count V from the bottom of the image.** The white pine has two
  half-width quads at V 0.586 to 1 and two full-width ones at V 0 to 0.586. Its
  512 × 512 sheet has the two half-width sprays at the **top**. So the engine's
  V, counted from the top, is 1 − V.
- **4004 is the card's attach point from its left and bottom.** On the
  wasteland shrub, the first map's (0.54, 0.22) then falls where the sheet's
  stems meet, near the bottom.
- **4006 follows 4005 × size (2006).** It does so for every leaf map of the
  white pine and the dead tree, and for some of the white oak's and the shrub's.
  The generator reads 4005 as a fraction of size and does not read 4006.

All three are readings, untested by any fit.

## 2026-11-29 — readings against their rivals, tuning set only (TREE Phase 2, #7459, #7460)

Generator-fit evidence for choosing defaults; **no name is verified by it**. The
figures are in [readings.md](readings.md) (`spt_compare --readings`), the method
and its limits in
[EXAL Trees §8.7](../../../docs/engine/exal-trees.md#87-how-the-defaults-were-chosen-7459-7460).

- Header `a b` read as the values at shape 0 and 1 is strongly preferred to
  base and scale. Bézier points and reading a child's curves within the
  generation range are preferred narrowly. `c` is not decided.
- Neither rival to "6012 is the level's total" can be judged: most models then
  pass a budget.
- One constant, 10, turns the generated height into the reference's within 15 %
  for 48 of 63 models, and into `BNAM`'s for 41. The size setting alone does so
  for at most 28 and 20, each at its own best constant. No outside source read
  states how the original sizes a tree.
