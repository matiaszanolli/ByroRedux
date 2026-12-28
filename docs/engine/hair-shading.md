# Hair shading

The design for [PRD hair-shading](../prd/hair-shading.md) (M57, tracking
#7773). The **design** comes first and is a proposal from Phase 0 (#7774). The
owner agreed its changes to the PRD and the Oblivion direction rule on 2026-12-06;
they are in PRD revision 10, approved the same day.
The measurements it rests on follow, in the order they were taken. The labelled
sample is the first 20 cards per game that are hair (Q11, amended 2026-12-06),
20 on each of five games; Oblivion's and Fallout 4's twentieth hair card is at
rank 67 and 64 of the 100-rank dealing.

## Design (2026-12-06, proposed)

How the engine will meet the PRD. Phase 1 built the hair class, the `armor` folder rule and the two debug views
([below](#phase-1-class-and-views-2026-12-07)) and Phase 2 the edges and shadows
([below](#phase-2-edges-and-shadows-2026-12-28)); the rest is not built. The evidence is in the measurement sections
that follow.
Requirement IDs name what a part answers; their text is in the PRD. A value called an *engine choice* has no external
source and is judged on the captures of the phase that builds it.

### What changed in the PRD (revision 10)

Reading the two model papers together, and integrating the model, turned up three places where the wording of
revision 9 could not be built as written.

| Revision 9 text | What was wrong | Revision 10 |
|---|---|---|
| HAIR-BSDF-003 and Q1: absorption from Chiang et al. Eq. 9 | Eq. 9 was fitted so that a *path-traced* hair volume, with all its bounces between fibres, ends up the input colour. One fibre then transmits far more than the colour (0.74 to 0.54 at colour 0.1, against 0.32). A real-time model that does not trace those bounces would wash dark hair out. | The real-time model uses Karis's absorption, a power of the colour (slides 28 and 32). Eq. 9 stays with the offline reference. |
| HAIR-BSDF-004: longitudinal **and azimuthal** roughness from canonical roughness | Karis's azimuthal distributions have fixed widths (slides 29 and 32). | Only the longitudinal widths follow roughness. |
| HAIR-BSDF-007: names Chiang's fourth lobe as one way to scatter light between fibres | That lobe is the higher bounces *inside one fibre* (Chiang §3.4); the paper leaves scattering between fibres to the path tracer. | Drop it from the sentence. |

`scripts/hair-fibre-check.py` reproduces the colour numbers. Chiang does not restate the path length Eq. 9 was fitted
against, so both readings are shown; the conclusion holds under either.

### Class and carriers

- The translate step sets the hair class on the canonical `Material` (HAIR-CLS-001) with its signal row, core
  threshold and the threshold's provenance.
- On Skyrim, a base-colour texture inside an `armor` folder withholds the class from a Hair Tint shape
  (HAIR-CLS-016). The check is on the folder name in the translate step; the renderer never sees a path.
- The renderer sees one bit, `material_flags` bit 25 (Q2; bits 25 to 31 are free). `material_kind` is untouched, so
  kind 6 keeps its tint multiply.
- Canonical roughness of a hair-class material is the engine constant **0.5** (Starfield: the authored value,
  HAIR-CLS-015). Today it is 0.6 on the Wave 1 actors, from the texture-path keyword rule, whatever the NIF
  authored. No authored scalar could be shown to describe hair: New Vegas and Fallout 3 use three glossiness
  values, Oblivion one, Skyrim SE sixteen from 7 to 150, and every Fallout 4 hair material says smoothness 1.0
  (its smooth-spec maps were not read). 0.5 puts the R highlight's width at 7°, inside Marschner's 5° to 10°
  (Table 1). This closes HAIR-BSDF-004's verify item as "no authored carrier".

### Strand frame

- One basis, the one the vertex already has: tangent along texture U, bitangent `cross(N, T) · w` along V. No
  importer change (HAIR-TAN-001, -002). `N` here is the vertex normal **before** the back-face flip and before the
  normal map; using the flipped one would reverse root and tip on back faces.
- The strand direction `u` runs root to tip: `u = normalize(T·d.x + B·d.y)`, with `d` from the direction map or the
  default `(0, 1)`, that is toward +v. The default is the weaker half of the labels' evidence: strands lie nearer V
  on 11, 10, 12, 18 and 15 of 20 cards (FNV, FO3, Skyrim SE, Oblivion, FO4), and the tip is toward +v on 14 of 18,
  15 of 18, 14 of 20, 19 of 20 and 10 of 17 cards with a known root.
- A fragment whose tangent is degenerate shades with the surface lobe and is counted (HAIR-TAN-003, -005).

### Edges: core and fringe

Render collection (`byroredux/src/render/static_meshes.rs`) emits **two draws** for a hair-class entity, whatever the
authored alpha state:

| | Core | Fringe |
|---|---|---|
| Pipeline | opaque, late fragment tests | blended, source alpha over |
| Alpha test | coverage ≥ T (func 6) | coverage < T (func 1), and discard under 1/255 |
| Depth | test and write | test only |
| TLAS | as today | **not in it** (a second copy would attenuate shadow rays twice) |
| Order | with the opaque draws | with the alpha-over draws, back to front (HAIR-EDGE-006) |

T is the rule of "Core threshold" below. The test already runs on the full coverage chain (texture or opacity map ×
material alpha × vertex alpha), so the only shader change for the split is the fringe's 1/255 discard. The skinned
BLAS refit already ignores a repeated entity.

**What the fringe writes** (HAIR-EDGE-005). A third G-buffer mode beside today's two, pinned by a pipeline-state test:

| Attachment | Fringe |
|---|---|
| HDR colour | blends |
| Normal, motion, mesh ID | **not written**: they stay those of the surface underneath, which owns the depth |
| Raw indirect, albedo | blend by coverage, as blends do today |
| FSR reactive and transparency | `min(coverage, 0.9)`, max (HAIR-TMP-002) |

Today a blended fragment sets the no-history bit, which is why New Vegas hair gets no TAA at all. With the identity
left alone, a fringe over the core reprojects as the hair, and a fringe over the background as the background, both
with history. Writing the hair's own identity instead was rejected: it pairs hair metadata with the background's
depth.

Two cases a plain split gets wrong:

- A material alpha under 1 (a fade) draws once, blended, with no core (HAIR-EDGE-007).
- A diffuse with no alpha channel, no opacity map and no authored test has nothing to split: one opaque draw. A
  synthesised test would otherwise switch on BC1's punch-through, which the shader ignores today.

**Risks to look at in Phase 2** (A12): the core takes the opaque lighting path and the fringe the blended one, which
may show a seam at T; a moving actor's fringe over a static background reprojects with the background's motion, and
the HAIR-TMP-004 pan moves only the camera, so Phase 2 adds a capture with the actor animating; Skyrim SE and
Fallout 4 test-only hair gains a soft edge where the art expected a hard cut.

### Shadows through hair

Built on the ray half of #7767.

- A ray hit on a hair-class surface takes the lit-blend branch of `rayHitHasCoverage` whatever its alpha test: it
  blocks its coverage's share (HAIR-SHD-009). The walk counts such a hit as alpha-sensitive. The volumetric
  injection's copy of the coverage chain gets the same branch.
- A walk that runs out of its 8 layers returns the transmittance gathered so far, which is what #7767's walk does
  (HAIR-SHD-004). No hair-specific budget. The exhaustion counter joins the `rayBudget` counters (HAIR-SHD-008).
- Visibility buckets are unchanged (HAIR-SHD-005).
- HAIR-SHD-006 needs no transport change: the fibre response is returned in the reflection half of
  `shadowableLightRadiance`, so it is shadowed by the ordinary walk from the light's side of the card, which
  includes the other cards of the same instance. The own-instance skip stays for skin and foliage.
- The Cornell rung compares visibility with `Π(1 − αᵢ)` computed from the stored 8-bit alphas, within **0.01**
  absolute (the walk's own early-out).
- Reflection and GI rays that stop at a surface stop at hair from half coverage, the rule #7767 gives every blend.

### Fibre model

Direct light only (HAIR-BSDF-001), in `shadowableLightRadiance`, so ReSTIR selection sees the same function that
shades. It replaces the surface diffuse and specular lobes (HAIR-BSDF-009). There is **no N·L factor and no
horizon clamp**: a light behind the card is what TT is for.

With `sin θ = ω · u`, `θd = (θr − θi) / 2`, `φ` the angle between the two directions around the fibre, `C` the
resolved colour clamped to [1e-4, 1], and `n = normalize(ωr − u (u · ωr))`:

```
f = 0.99 · π · [ R + TRT + ½ TT + ½ · 0.87 · √C · (n · ωi + 1) / 4π ]
```

| Lobe | Longitudinal: Gaussian in `sin θi + sin θr − α`, width β | α | Azimuthal and absorption (Karis) |
|---|---|---|---|
| R | β = r² | −2s | slide 20 |
| TT | β = r² / 2 | s | slides 24 to 29 |
| TRT | β = 2 r² | 4s | slide 32 |

- `r` is canonical roughness, the widths and shifts are slide 43. `s = 7.5°`, the middle of Marschner's 5° to 10°
  cuticle tilt (Table 1). IOR 1.55 (slide 26). All are named constants in the Rust→GLSL contract (HAIR-BSDF-002,
  -011).
- `π` is the engine's convention: its diffuse lobe has no `/π`, and the specular lobe is scaled to match.
- **Scattering between fibres** (HAIR-BSDF-007) is Karis's wrapped term (slide 39), changed in one way. As
  published it is added on top of the three lobes and the total reaches 2.0 in a white furnace. Here it is paid for
  out of TT: half of the forward-scattered energy comes back as the wrapped term (0.87 √C is just under TT's own
  energy). The half is an engine choice. Karis's saturation exponent is left out, because the function runs before
  visibility is known.
- **Energy** (HAIR-BSDF-005): the lobes alone reach 1.008 from the published curve fits; with the 0.99 the whole
  response is at most 0.9934 on a grid of roughness 0.1 to 1, colour 0.0001 to 1 and view angles −80° to 88°
  (`scripts/hair-fibre-check.py`). The Rust mirror test repeats it in Phase 3. The domain guards for HAIR-BSDF-006:
  `cos θd ≥ 0.001`, colour clamped as above, and `cos φ = 1` when a direction is parallel to the fibre.
- The normal map, specular map and authored specular strength are not read for hair.
- **Indirect light** on a hair fragment stays the diffuse term it is today; no specular reflection ray is traced
  for the class. **A secondary ray hitting hair** (HAIR-BSDF-008) shades it as a diffuse surface of its colour,
  pinned by a source-contract test. `rayHitAlbedo` does not apply the kind 6 hair tint today; Phase 3 adds it, or
  Skyrim hair reflects untinted.
- Lobe switches for A/B (HAIR-OBS-003) are debug flags, one per lobe and one for the scattering term.
- Phase 4, once their inputs exist: variation moves the shift s between strands (HAIR-BSDF-010); layer depth
  scales the light by a factor that never rises with depth (-012); colour variation is held to the resolved colour
  as a coverage-weighted mean within **1/255** per channel (-013, -014).

### Derived inputs

| Input | Source in Phase 3 | Rule |
|---|---|---|
| Strand direction | authored map, else derived, else `(0, 1)` | below |
| Root-to-tip | authored map, else constant | no ramp derivation has been scored; Phase 4 (only Oblivion's root *end* passed Q11) |
| Strand variation | authored map, else 0 | no confidence rule or tolerance yet; judged on a render in Phase 4 |
| Layer depth | authored map, else outermost | no source found |

**Direction.** The structure tensor of coverage-weighted luminance, smoothed over 5 % of the texture's longer side,
gives an axis per texel in texel space. Its sign is fixed per connected region of coverage, never per texel, or the
highlight would jump where the axis crosses horizontal: the region's mean axis points toward +v (toward +u when it
lies within 45° of U), and its texels agree with it.

**Confidence** (HAIR-DER-006). The map is used when the median coherence over its covered texels is at least
**0.40**; otherwise the material keeps the default. On the labelled sample no kept card is wrong on any game, and 18,
19, 14, 17 and 20 of 20 are kept (FNV, FO3, Oblivion, Skyrim SE, FO4; `hair-derive-prototype.py`). The cut was
chosen after seeing the sample, and the sample measured one card at a time; Phase 3 re-scores it on whole textures.

**Oblivion** misses Q11's direction share when its defaulted cards count as misses (70 %). The owner chose to let
the confidence rule govern it all the same (Q11, revision 10), so no game is switched off and the derivation takes
none as input (HAIR-DER-012).

**Pipeline.** The same shape as the legacy specular mask (`byroredux/src/legacy_mask.rs`): a worker-pool kind
`hair_direction`; the material renders with the default until the result is bound; the map goes through the
texture registry under its own key. The disk cache follows the terrain-height cache (key: generator version and the
bytes of every source). The map is BC5, two blocks of the BC4 encoder the engine has: 1 MiB at the 1024² cap, 1.4
with mips, half the RG8 figure of "Derived-data budget". That leaves room for a second BC5 map (root-to-tip and
variation) inside the same per-material bytes in Phase 4.

**A mod's own maps** (Q10, HAIR-DER-013) are named by a descriptor at `byro\hair\<diffuse path>.toml`, the diffuse
path without `textures\` and `.dds`, read from the same archives and loose folders as textures:

```toml
version = 1
diffuse = "textures\\actors\\character\\hair\\example.dds"  # must match the material's
direction = "textures\\..."         # RG: texel-space direction, root to tip, as 0.5 + 0.5 v
root_to_tip = "textures\\..."       # R: 0 root, 1 tip
strand_variation = "textures\\..."  # R
layer_depth = "textures\\..."       # R: 0 outermost
```

Each map key is optional and stands for its own input. A descriptor whose `diffuse` does not match, or a named file
that cannot be read, is ignored with one warning, and `mat.dump` shows the provenance that resulted.

### Distance

Beyond the "Distance threshold" below, a hair draw skips the prepared-input fetches and uses the defaults. Both
draws, the model and the shadows are unchanged, so the saving is small; what costs is not known until it is built,
and A14 decides whether more is dropped. The two paths must agree within **5 %** mean luminance on the probe
(HAIR-LOD-002).

### Not settled

- The shadow ray's start offset can be four times HAIR-SHD-010's 0.03 unit gap at the far side of a cell
  ("Card-to-head gap" below). Phase 2 kept the shared offset ([Phase 2](#phase-2-edges-and-shadows-2026-12-28)).

## Signal census (2026-12-05)

Reproduce with `byroredux/examples/hair_signal_census.rs`:

```bash
cargo run --release -p byroredux --example hair_signal_census -- \
    --esm <Master.esm>... --materials <materials.ba2>... <meshes.bsa|.ba2>...
```

Inputs: base game and official DLC archives and masters of the installed
copies, no mods. Fallout 4 also reads `Fallout4 - MeshesExtra.ba2`. Every
mesh parsed. Signal names S1 to S12 are those of PRD §3.1. A *classed* shape
carries S1, S5, S6, S9, S11 or S12, before the overrule of HAIR-CLS-011. Counts are per shape in an archive, not per
placed actor.

### Coverage

| Game | Meshes parsed | Classed shapes | Classed models | of which FaceGen | Signals that class |
|---|---|---|---|---|---|
| Fallout: New Vegas | 20,691 | 159 | 92 | 2 | S6 |
| Fallout 3 | 17,172 | 158 | 90 | 2 | S6 |
| Oblivion | 9,537 | 52 | 51 | 0 | S12 |
| Skyrim SE | 32,709 | 10,817 | 3,485 | 3,042 | S1 |
| Skyrim LE (base game only) | 22,466 | 8,748 | 2,897 | 2,462 | S1 |
| Fallout 4 | 235,082 | 3,335 | 1,699 | 1,235 | S1, S5, S11 |
| Starfield | 108,816 | 0 | 0 | 0 | none in the meshes |

Starfield material files and the material database were not read, so S10
stays open.

### Models a hair record names

| Game | Record | Models | with a class signal |
|---|---|---|---|
| Fallout: New Vegas | `HAIR` | 61 | 61 |
| Fallout 3 | `HAIR` | 61 | 61 |
| Oblivion | `HAIR` | 57 | 45 |
| Skyrim SE | `HDPT` type 3 (hair) | 189 | 171 |
| Skyrim SE | `HDPT` type 4 (facial hair) | 50 | 50 |
| Skyrim SE | `HDPT` type 6 (eyebrows) | 4 | 2 |
| Skyrim LE | `HDPT` types 3 / 4 / 6 | 187 / 50 / 4 | 169 / 50 / 2 |
| Fallout 4 | `HDPT` type 3 | 91 | 67 |
| Fallout 4 | `HDPT` type 4 | 42 | 3 |

Every model a record names was found in the archives. The Fallout 4 masters
hold no `HDPT` of type 5 or 6; their type 3 models all sit in `hair` folders
and type 4 in `beards`. That is consistent with Skyrim's numbering but is not
the xEdit check PRD S7 asks for.

### Alpha state as authored

`NiAlphaProperty` bits on classed shapes, before the importer's own rules. Every one of these shapes writes depth.

| Game | Shapes | test only | blend only | test and blend | neither |
|---|---|---|---|---|---|
| Fallout: New Vegas | 159 | 0 | 107 | 52 | 0 |
| Fallout 3 | 158 | 0 | 105 | 53 | 0 |
| Oblivion | 52 | 0 | 2 | 49 | 1 |
| Skyrim SE | 10,817 | 3,400 | 6,889 | 500 | 28 |
| Skyrim LE | 8,748 | 2,756 | 5,559 | 406 | 27 |
| Fallout 4 | 3,335 | 1,204 | 1,396 | 607 | 128 |

Fallout 4 material files carry their own alpha state, which this table does
not include. A shape with both test and blend is imported today as a cut-out
with no soft edge (PRD P9).

### Findings behind PRD revision 7

The rules drawn from these are in the PRD (revision 7, approved 2026-12-05).

1. **Fallout 4: S1 is not reliable on its own.** 133 shapes in 100
   architecture, crate and power-armour models carry shader type 6 while the
   material file they name has `bHair` off (six material files, mostly
   high-tech metal panels). Letting that file overrule S1 and S11
   (HAIR-CLS-011) removes them. It also drops three hair shapes that no
   head-part record loads (two in `hairlong03` / `hairlong05`, one on a load
   screen). Two effect example meshes carry S1 with no material file.
2. **Oblivion authors a signal the first PRD missed.** 52 shapes in 51 models
   name their `NiMaterialProperty` `Hair` (S12), 45 of the 57 `HAIR` models
   among them. Of the other 12, six are Argonian spikes, fins, ridges and
   spines, and six are Khajiit manes whose material is named `skin`.
3. **A hair record does not mean hair.** Oblivion's `HAIR` records also name
   the Argonian parts, a blindfold and headbands, and their `DATA` flags do
   not separate them. On Skyrim the 18 type 3 head parts without S1 are
   Argonian horns, and the two type 6 parts are Argonian brows (LE agrees).
4. **Fallout 4 needs the record.** 24 of 91 type 3 and 39 of 42 type 4 models
   have no class signal; their names are all hair or beard names, and the
   beard material files have `bHair` off.
5. **Fallout 4 FaceGen shapes can be linked to their head part.** Of 4,086
   hair- or beard-named FaceGen shapes, 2,795 carry S1 or S11 and 1,291 carry
   neither, with no material file for S5. All 4,086 names equal, exactly, the
   editor ID of a type 3 or 4 head part or of a part one lists in `HNAM`
   (the 1,291: 346 type 3, 485 type 4, 152 and 308 extras of each). The match
   was against every head part in the masters, not each NPC's own list.
6. **Skyrim: S1 also marks shapes not named as hair.** 28 Khajiit earring
   shapes use the long-hair texture, and 2 shapes of a Stalhrim load-screen
   model use hair and beard textures. 3 Falmer cuirass shapes use the cuirass
   texture. None was looked at on screen.

### Verify items

| Item | Finding |
|---|---|
| S5 / S11 / S1 agreement (FO4) | They do not agree. Hair assets mostly carry S5 alone (345 shapes); FaceGen hair carries S11, with S1 on 1,765 and without it on 1,030 |
| S9 (Oblivion) | No `HairShaderProperty` block in any censused mesh of any game. Oblivion's signal is S12 |
| HAIR-CLS-007 (creature fur) | Only Oblivion: S12 on zombie hair and the land dreugh's tail fin |
| HAIR-CLS-010 (overlap) | No classed shape also carries a skin or eye signal |
| S10 (Starfield) | **Found**: `BSMaterial::HairSettingsComponent` on 11 hair and beard materials; see [Starfield](#starfield-hair-signal-s10-2026-12-06) |
| S7 (FO4 `PNAM` numbering) | Closed: xEdit's `wbDefinitionsFO4.pas` (TES5Edit `dev-4.1.6`, `wbRecord(HDPT`) numbers 3 Hair, 4 Facial Hair, 6 Eyebrows, as Skyrim does |
| HAIR-CLS-013 | Holds: 1,290 of the 1,291 signal-less hair shapes name a part of their own NPC; see [FaceGen](#facegen-link-per-npc-hair-cls-013-2026-12-06) |

### Limits of the method

- S5 is read from the named material file only, not through its template.
  25 Fallout 4 material files were not found in the archives given.
- Depth write comes from the imported shape of the same name, without the
  material-file merge.
- "Hair- or beard-named" matches words in the mesh path and shape name. It is
  the census denominator, never a classification input (HAIR-CLS-006).
- Whether today's build tints the Fallout 4 architecture of finding 1 as hair
  was not checked on screen.
- Textures and head-part names are printed for reading rows by hand and for
  testing the identity link. Neither sets a class.

## Input census and labelled sample (2026-12-05)

Reproduce with `byroredux/examples/hair_input_census.rs`, same arguments as
the signal census. Its population is the shapes classed by PRD §5.1 as of
revision 7, outside pre-baked heads.

### Cards and the sample

A **card** is the PRD glossary's authored strip or shell: one connected piece
of a classed shape. Textures cannot be the unit, because Oblivion's classed
hair uses only seven. The rule that picks the sample is in the tool's header
and its constants; it takes no input from a person or a derivation. Its output
is checked in under `docs/data/hair-cards/`, 20 sample and 80 reserve cards
per game (the first 40 rows are the earlier dealing, unchanged), as asset paths and UV rectangles with no texture data.

| Game | Classed shapes | Distinct cards | Textures | Textures in the sample |
|---|---|---|---|---|
| Fallout: New Vegas | 155 | 513 | 27 | 20 |
| Fallout 3 | 154 | 511 | 28 | 20 |
| Oblivion | 52 | 486 | 7 | 7 |
| Skyrim SE | 444 | 1,526 | 25 | 20 |
| Fallout 4 | 506 | 7,077 | 18 | 18 |

- 18 of the 20 sample cards are the same in New Vegas and Fallout 3, so the
  100 sample rows are 82 distinct cards.
- Four Fallout 4 sample cards and one Skyrim card have a UV rectangle that
  tiles past the texture. Whether they can be labelled is not yet known; the
  reserve ranks replace any that cannot.
- Skyrim LE shares Skyrim's sample. Starfield has no classed shape.
- Rows are taken from the archives given (base game and official DLC).

### Authored values on classed shapes

| Item (PRD verify) | Finding |
|---|---|
| Flow maps (§3.4, HAIR-TAN-002) | No vanilla Fallout 4 hair material can name one: all 481 read are BGSM version 2, and `flow_texture` exists only above version 2. 25 classed shapes had no readable material file |
| Roughness, FNV / FO3 (HAIR-BSDF-004) | Imported glossiness takes three values: 10, 30, 38 |
| Roughness, Oblivion | 10 on 49 of 52 shapes |
| Roughness, Skyrim SE | 16 glossiness values from 7 to 150; the commonest are 10, 150, 8 and 70 |
| Roughness, FO4 | BGSM smoothness is 1.0 on all 481; specular multiplier takes five values (0.05 to 1.0). The smooth-spec maps were not read |
| Vertex colour, FNV / FO3 | Red alone varies on 119 shapes in each; green, the tint mask of #6130, varies on 18 (FNV) and 16 (FO3) |
| Vertex colour, Oblivion | Red alone on 20, green varies on 20 of 52 |
| Vertex colour, Skyrim SE | None on 180, alpha only on 178, colour on 85 |
| Vertex colour, FO4 | Alpha only on 277, none on 211, colour on 18 |

What the varying red channel encodes is not established.

Read from the labels (20 hair cards per game, each with at least three
strokes; strands run along V on 11 of 20 FNV, 10 of 20 FO3, 12 of 20 Skyrim SE,
18 of 20 Oblivion and 15 of 20 FO4 cards, along U on the rest; the root sits
behind the strokes' start on 14 of 18 FNV, 14 of 18 FO3, 20 of 20 Skyrim SE, 19
of 20 Oblivion and 16 of 17 FO4 cards that name one, at a median v of 0.4 on
FNV/FO3, 0.3 on Skyrim SE, 0.2 on FO4 and 0 on Oblivion). FNV, FO3 and Skyrim
therefore have no single axis default. Within one card the owner's own strokes
disagree by a median of 7.5° (FO4) to 21° (FO3) from the card mean; the 15° bar
Q11 first set sat inside that, so the bar is 25° as amended.
Glossiness values are what the importer carries; no judgement that they
describe hair has been made.

### Labelling the sample

`scripts/hair-card-label.py` serves a page on this machine for the owner to
label the sample; its header gives the export, `prepare` and `serve` steps.
The page shows only the texture, the card's triangles and the hair shape, so
nothing a derivation produces can steer a label. Card pictures are game data
and stay under `target/`; the labels are written to
`docs/data/hair-cards/labels.json`.

- A label is at least three strokes along strands, root toward tip, and a
  root point. The root may be left unknown, and the strokes' sense then means
  nothing. Angles are in texture pixels from +u toward +v.
- A card that cannot be labelled, and a card marked not hair, is replaced by
  the next reserve rank: the sample is the first 20 cards of the dealing that
  are hair. Marks and their reasons are kept in `labels.json`.
- New Vegas and Fallout 3 ship the same paintings compressed separately, so a
  card is shared when the texture path and the strip's UVs match and the
  pictures differ by at most 2 of 255 on average. That leaves 82 cards.
- 13 of the 162 distinct ranked cards name a texture that is in none of the
  base and DLC archives read (`textures\grey.dds` on Oblivion's Orc styles,
  two Skyrim hair textures, one Fallout 4 hairline texture). They count as
  unlabelable.

A hair record can carry its own texture (`HairRecord::icon_path`), which the
NPC spawn does not read today; it takes the record's model and tint. Whether
these placeholders are what that texture replaces has not been checked.


## Derivation prototype (A10, 2026-12-06)

`scripts/hair-derive-prototype.py` scores candidate derivations against the labelled sample with the bars of
PRD Q11 (revision 8): direction passes when a card's median axis error over its strokes is at most 25° and at
least 80 % of a game's 20 cards pass; the root end must be right on at least 90 %. It is offline Python, takes no
game as input (HAIR-DER-012), and reads the card pictures and geometry the labelling `prepare` step cut. The
Rust preparation code (`hair_derive`) is Phase 3.

**These numbers are measured on the cards the rules were written against.** The window sizes and the cue
combinations were declared before they were run and every one is reported, but the sample is the only data there
is, so they show that a rule is plausible, not that it generalises. The labels are also the owner's strokes on
the strands they could see, so the direction scores say how well the tensor agrees where a strand is visible.

### Strand direction

A structure tensor of the luminance (weighted by coverage), inside the card's own UV footprint with the
silhouette edge eroded, gives an axis. Two readings of it:

| Game | One axis per card (luminance) | Per-texel field, window 5 % / 10 % / 20 % of the picture, read at each stroke |
|---|---|---|
| FNV | 16 of 20, median 12.6° | 20 / 20 / 19 of 20 |
| FO3 | 14 of 20, median 13.3° | 20 / 20 / 17 of 20 |
| Oblivion | 13 of 20, median 14.0° | 15 / 15 / 15 of 20 |
| Skyrim SE | 15 of 20, median 15.7° | 20 / 20 / 19 of 20 |
| FO4 | 19 of 20, median 3.5° | 20 / 20 / 20 of 20 |

- One axis per card misses on cards whose own strokes fan out by 30° or more (curls, waves), which no single
  axis can match. HAIR-DER-002 stores direction per texel, so the per-texel field is the reading that matches
  the requirement. Coverage (alpha) alone is worse than luminance on every game, and both together add nothing.
- By Q11's bar the per-texel direction passes on FNV, FO3, Skyrim SE and FO4 at windows of 5 % and 10 %, and
  misses on Oblivion (75 %). All five Oblivion misses are the one painting `short.dds`, with coherence 0.21 to
  0.35 and errors of 31° to 49°: the tensor is confident of an orientation the labeller did not follow. The
  cause is not established.

**Confidence rule (HAIR-DER-006).** The engine has no strokes, so a rule can only read the picture. The one scored
here is the median per-texel coherence over a card's covered texels (alpha above 0.5, window 5 %): keep the derived
field at or above a cut, else keep the default. Right of kept, with 20 cards a game:

| Cut | FNV | FO3 | Oblivion | Skyrim SE | FO4 |
|---|---|---|---|---|---|
| 0.30 | 20 / 20 | 20 / 20 | 15 / 17 | 18 / 18 | 20 / 20 |
| 0.35 | 20 / 20 | 20 / 20 | 15 / 16 | 18 / 18 | 20 / 20 |
| 0.40 | 18 / 18 | 19 / 19 | 14 / 14 | 17 / 17 | 20 / 20 |
| 0.45 | 15 / 15 | 17 / 17 | 12 / 12 | 16 / 16 | 20 / 20 |

At 0.40 no kept card is wrong, and 88 of the 100 cards are kept. Counting a default as a miss, FNV, FO3, Skyrim SE
and FO4 still pass Q11 (90, 95, 85 and 100 %); Oblivion is at 70 %.

### Root end

Each cue names the tip end of the derived axis; a cue is scored on the cards whose root is labelled.

| Game | Coverage thins toward the tip | Darker end is the root | Tip toward +v | Tip hangs lower (Y-up height) |
|---|---|---|---|---|
| FNV | 10 / 18 | 7 / 18 | 14 / 18 | 15 / 18 |
| FO3 | 11 / 18 | 7 / 18 | 15 / 18 | 13 / 18 |
| Oblivion | 18 / 20 | 13 / 20 | 19 / 20 | 16 / 20 |
| Skyrim SE | 13 / 20 | 10 / 20 | 14 / 20 | 14 / 20 |
| FO4 | 11 / 17 | 13 / 17 | 10 / 17 | 15 / 17 |

- No single cue reaches 90 % on any game but Oblivion's UV convention (95 %), which FO4 does not share (59 %).
- Majority of taper, height and UV: FNV 14 of 18, FO3 14 of 18, Oblivion 19 of 20, Skyrim SE 15 of 20, FO4 12 of
  17. Only Oblivion meets 90 %.
- Using the root end only where the three agree is right on 7 of 7 (FNV), 7 of 7 (FO3), 14 of 14 (Oblivion), 8
  of 10 (Skyrim SE) and 9 of 11 (FO4), but on only 7, 7, 14, 10 and 11 cards; the rest would keep the default.

### What this says about Q11

- Direction: derivable from the picture per texel on four of five games. Oblivion misses the bar as the
  question is written and would ship as `default`.
- Root end: as written ("right on at least 90 % of the sample") no game but Oblivion passes, and Oblivion's
  pass rests on a UV convention FO4 does not follow. The rule that fits the data is HAIR-DER-006's confidence
  rule: derive where the cues agree, else default. Q11 does not say whether the 90 % applies to the derived
  cards or to the whole sample, and the answer decides the verdict. That wording is the owner's.
  Decided in PRD revision 9 (draft): the 90 % counts the whole sample, so root end is `default` on every game
  but Oblivion on this data. No second labelling set: the owner judged the first one enough.
- Strand variation is prototyped below, under "Strand variation"; layer depth is not, and vertex colour as its carrier is below.

### Vertex colour (A10, 2026-12-06)

`scripts/hair-vertex-colour-cues.py` scores each vertex-colour channel on the same 20-card samples. The census
export now carries the colours (`colors` in `export.json`), and `hair-card-label.py prepare` passes them to the
per-card geometry; the card set and identities are unchanged.

- **Root to tip: no carrier.** On no game does any channel trend along the labelled strand direction
  (|r| >= 0.5) on more than one card of 20. Red varies on 13 of 20 FNV cards, 13 FO3 and 5 Oblivion, but never
  with distance along the strand, so the red channel is not a root-to-tip ramp. Skyrim SE and FO4 carry alpha
  on 3 and 2 cards, with one downward trend each. HAIR-DER-006 gets nothing from vertex colour here.
- **Layer depth: nothing to score, nothing found.** The labels hold no depth truth, so this is only a
  correlation with a geometric proxy (the vertex's horizontal distance from its shape's centroid). Median r is
  within +/-0.2 for every game and channel except Oblivion's green (-0.42, 9 shapes). That is not evidence of
  a depth channel; the PRD default (outermost) stands for HAIR-SHD-004 until a depth reference exists.
- **What stays open.** What FNV / FO3 red encodes is still unknown (it varies, but not along a strand), and the
  proxy ignores the head mesh, which the importer export does not carry.

## Strand variation (HAIR-DER-004, 2026-12-06)

**Candidate** (`scripts/hair-strand-variation-prototype.py`, offline). The value at a texel is the card picture's
luminance times coverage, averaged **along** the strand and not across it: a Gaussian line average along the
per-texel direction field of the derivation prototype above (window 10 % of the picture), then stretched to 0..1
between the card's 2nd and 98th percentiles. Averaging along the strand should leave the value steady along it and
keep neighbouring strands apart.

**Score.** The labels give the strand's direction at a place, not the path of one strand (a hand-drawn straight
stroke leaves a strand a pixel or two wide), so "constant along a strand" is scored as anisotropy at the strokes:
how far the value moves a short step along the stroke, divided by how far it moves the same step across it. Below 1
means steadier along than across; lower is better. 20 cards per game, the Q11 sample. Controls: the unsmoothed
picture; the same smoothing along each stroke's labelled direction (the best a direction field could do); and the
same smoothing turned a right angle (which should be worse than doing nothing).

Step of 1 % of the picture's longer side, smoothing length (Gaussian sigma) 10 % of it:

| Game | Unsmoothed picture | **Derived direction** | Labelled direction | Turned a right angle | Strokes steadier along than across (derived) |
|---|---|---|---|---|---|
| FNV | 0.73 | **0.49** | 0.33 | 1.33 | 78 % |
| FO3 | 0.67 | **0.47** | 0.31 | 1.25 | 80 % |
| Oblivion | 0.84 | **0.67** | 0.42 | 1.04 | 68 % |
| Skyrim SE | 0.68 | **0.48** | 0.30 | 1.16 | 90 % |
| FO4 | 0.51 | **0.30** | 0.19 | 0.88 | 88 % |

At a step of 4 % the derived ratio is 0.64, 0.62, 0.75, 0.71 and 0.42, and the value moves 0.08 to 0.14 of its range
along the strand, against 0.03 to 0.06 at 1 %. Smoothing lengths of 5 % and 10 % give nearly the same ratios at 1 %;
20 % is worse there and about equal at 4 %. 10 % is the choice, made after seeing all three.

**Reading.**

- The derivation does what it is meant to on four games: it is clearly steadier along strands than across them,
  better than the picture itself, and the right-angle control goes the other way. It is weakest on Oblivion, which is
  also the game whose direction derivation misses Q11.
- The direction is the limit. With the labelled direction the ratios fall by a further third, so a better direction
  field is worth more than a better smoother.
- "Constant along a strand" holds locally, not end to end: the value drifts as the step grows, because a straight
  line average leaves a curving strand. Following the field along its curve is the obvious next refinement; it is not
  tried here.
- **The tolerance HAIR-DER-004 asks for is not set here.** Any bar read off this table would be fitted to it. Whether this
  value is good enough to move the highlight (HAIR-BSDF-010) is a judgement on a render, which Phase 4 can make with
  the debug view of HAIR-OBS-007; the design records the tolerance then.
- No confidence rule (HAIR-DER-006) is established for it: a contrast threshold of 0.10 on the raw spread keeps 17 to
  20 of 20 cards, and nothing here shows that the cards it drops are the bad ones. Until a rule exists the input stays
  `default` (zero).
- **What it costs.** "Derived-data budget" below is set for the direction. Strand variation (and root-to-tip where
  derived) is a second map of the same size: another 1.4 MiB with mips at the 1024² cap as BC5, inside the
  per-material figure. Twelve materials at the cap with both maps come to 32 MiB, the scene's whole allowance, so
  Phase 4 checks it again when it designs the map.

**Limits.** No ground truth for strand identity: nothing shows that two neighbouring values belong to two different
strands, only that the value changes more across than along. The value is a smoothed brightness, so it also carries
any painted shading that runs along the strands. The sample is the one the rule was written against.

## Starfield hair signal (S10, 2026-12-06)

The component database the engine already reads (`materials\materialsbeta.cdb`, 97 classes) declares a class
named for hair: `BSMaterial::HairSettingsComponent`, with 26 fields. Its instances were counted by a capture added to the material index (kept as a patch, not applied) and a probe over every material path named by the meshes of
`Starfield - Meshes01/02/Patch`, `FaceMeshes`, `LODMeshes` and `LODMeshesPatch` (19,809 of 19,864 distinct `.mat`
paths resolved; the capture and probe are `docs/data/hair-cards/starfield-hair-probe.patch`, the rows are
`starfield-hair.tsv`). The capture follows `Parent` and layer links as the index does.

- **Fields.** `Enabled`, `IsSpikyHair`, `SpecScale`, `SpecularTransmissionScale`, `DirectTransmissionScale`,
  `DiffuseTransmissionScale`, `Roughness`, `ContactShadowSoftening`, `BackscatterStrength`, `BackscatterWrap`,
  `VariationStrength`, `IndirectSpecularScale`, `IndirectSpecularTransmissionScale`, `IndirectSpecRoughness`,
  `EdgeMaskContrast`, `EdgeMaskMin`, `EdgeMaskDistanceMin`, `EdgeMaskDistanceMax`, `MaxDepthOffset`,
  `DitherScale`, `DitherDistanceMin`, `DitherDistanceMax`, `Tangent`, `TangentBend`,
  `DepthOffsetMaskVertexColorChannel`, `AOVertexColorChannel`. Several of them name what HAIR-BSDF, HAIR-EDGE and
  HAIR-TAN have to decide: an authored roughness, a transmission split, an edge mask with a distance range, a
  depth-offset mask and a dither.
- **Who carries it.** 12 mesh-named materials: both beard materials under `Faces\Beards` and 10 of the 11 under
  `Actors\Human\Hair` (`long_straight_hair_shared` appears in two letter cases, so 11 distinct materials). The
  one hair material without it is `Bobble_Shared`. No eyebrow, eyelash, face, eye or teeth material carries it, nor
  any of the other 19,797 resolved materials: no false positive among what the meshes name. The creature material
  `OctopedeA_RockCrab_Hair` has none. The class has 15 instances in all; 3 are not reached from any mesh-named
  material and were not traced.
- **Authored values are sparse.** Only fields that differ from a default are stored. Across the 15 instances
  `Roughness` is authored on 8 (0.25 to 0.5125 on the 12 reached), `MaxDepthOffset` on 7 (0.01), `EdgeMaskMin`
  on 7 (0.5 or 1), `DitherScale` on 7 (1); `Tangent`, `BackscatterStrength`, `BackscatterWrap`, `VariationStrength`
  and the dither and edge distances are authored once each.
- **`Enabled` is almost never authored** (2 of 15: one true, one false), as on every other settings component
  (alpha 0 of 45,940, translucency 19 of 19,768, effect 0 of 2,412). The 12 reached instances author none.
  Where the component is plainly live without it, the component's presence is what carries the meaning, and the
  default of the class is not stored in the file. That reading is an inference; whether an unauthored `Enabled`
  means on is **not verified**. The count is `starfield-hair-enabled-count.rs`.

What this does to the PRD: S10's "no hair signal is known" is wrong for Starfield, and Starfield's "conditional,
only if Phase 0 finds a hair signal" condition is met. Whether Starfield joins a wave is the owner's call; the
component is the first hair signal that is both a shader-class marker and an authored parameter set. Neither is
changed here; the PRD row and wave table are for a revision.

## FaceGen link per NPC (HAIR-CLS-013, 2026-12-06)

`hair_signal_census` now reads each Fallout 4 head's NPC (the file name is the NPC's FormID, the folder its
plugin) and tests whether a hair- or beard-named shape's name is the editor id of a part in that NPC's own list:
its `PNAM` head parts and, recursively, the extra parts they list in `HNAM`. The masters are parsed with a
FormID remap, so a DLC NPC's list can name a part of `Fallout4.esm`. Result on the 4,086 hair- or beard-named
FaceGen shapes in 1,375 heads:

| Shapes | Own NPC's list | Not in the NPC's list | No part list on the NPC | NPC not found |
|---|---|---|---|---|
| Carry S1, S5 or S11 (2,795) | 2,463 | 38 | 292 | 2 |
| Carry none (1,291) | **1,290** | 0 | 0 | **1** |

- The rule of HAIR-CLS-013 holds for 1,290 of the 1,291 shapes that need it. The one left is `Beard02` in
  `fallout4.esm\0024a0ad.nif`, whose NPC the parse did not find.
- A first run parsing each master alone put 912 of the 1,291 in the list and 351 in "no list": a DLC NPC's parts
  live in `Fallout4.esm` and need the remap. A census of this link must resolve FormIDs across the load order.
- The 292 shapes on NPCs with no part list of their own all carry a signal, so they classify by it. Whether such an
  NPC takes its parts from a template was not checked.
- The 38 shapes with a signal whose name is not in the NPC's list are not decided by this rule.


## Core threshold (HAIR-EDGE-003, 2026-12-06)

The rule has to cover every authored alpha state of §"Alpha state as authored". The census now also reads the test's
reference value (`hair_signal_census`, column `ref`; a `.bgsm` alpha is not read, so Fallout 4's numbers are the
`NiAlphaProperty` ones). Classed shapes, distinct per mesh and shape:

| Game | Shapes | Test off | Test on, reference 0 | Test on, reference above 0 | References above 0 |
|---|---|---|---|---|---|
| Fallout: New Vegas | 159 | 107 | 52 | 0 | none |
| Fallout 3 | 158 | 105 | 53 | 0 | none |
| Oblivion | 52 | 3 | 49 | 0 | none |
| Skyrim SE | 10,817 | 6,917 | 500 | 3,400 | 130 (999), 77 (792), 100 (635), 90 (300), 52 (296), 128 (109), 75 (81), 37 (80), and 7 values on 108 shapes (17 to 146) |
| Fallout 4 | 3,335 | 1,524 | 101 | 1,710 | 90 (1,458), 30 (240), 165 (11), 128 (1) |

A reference of 0 passes every fragment, so a test with reference 0 is a test that was never set. Skyrim SE and
Fallout 4 are the only games that author a reference (5,110 shapes, median 90 of 255; 100 on Skyrim SE, 90 on
Fallout 4).

**The rule.** The core threshold of a hair draw is the authored test reference when the alpha test is on and the
reference is above 0, and the engine constant `T0 = 217 / 255 = 0.85` otherwise (Phase 2; it was 90 / 255). `mat.dump` prints the value and
`authored` or `engine constant`. Phase 0 proposed the median of the authored references, 90 / 255, so that a shape
with none would get what the shapes of the same games that have one get. The Phase 2 close-ups rejected it: an
authored reference belongs to art drawn for a hard cut, and a shape without one is drawn as a soft blend. On Skyrim
SE's untested hairline shape, 90 / 255 turned the whole gradient above a third coverage solid (a jagged nape and
hairline, near-black brows). 0.60 kept the heavy brows; 0.85 matched the blended art on both games. 0.85 is an
engine choice judged on one actor per game.

How much `T0` matters, from the base-colour alpha of the labelled sample's own textures (share of the texels with
any coverage that have alpha at or above the threshold, median over textures):

| Game | Textures | Partial-alpha texels | at 0.1 | at 0.353 | at 0.5 |
|---|---|---|---|---|---|
| Fallout: New Vegas | 24 | 43 % | 0.93 | 0.85 | 0.82 |
| Fallout 3 | 25 | 41 % | 0.93 | 0.85 | 0.83 |
| Oblivion | 5 | 39 % | 0.96 | 0.89 | 0.86 |
| Skyrim SE | 16 | 64 % | 0.92 | 0.83 | 0.65 |
| Fallout 4 | 7 | 22 % | 0.96 | 0.92 | 0.91 |

For the three games that author no reference the core share moves by 10 to 11 points across the whole range 0.1 to 0.5,
and 2 to 3 points from 0.353 to 0.5, so the constant is not delicate there. Skyrim's blend-only shapes (6,889) are
where it matters: the share falls 18 points from 0.353 to 0.5. Which value looks right on the rendered fringe is
a Phase 2 question (A12 close-ups); the rule fixes where the value comes from, not that it is final.

## Distance threshold (HAIR-LOD-001, 2026-12-06)

A card's width is its second principal extent (the card is a strip: first extent its length). Over the 101 labelled
cards, in engine units, with the length of the median card:

| Game | Cards | Width p10 / median / p90 | Median length |
|---|---|---|---|
| Fallout: New Vegas | 38 | 2.0 / 6.2 / 11.5 | 10.6 |
| Fallout 3 | 38 | 2.0 / 6.1 / 12.3 | 9.3 |
| Oblivion | 21 | 2.0 / 3.2 / 8.5 | 9.9 |
| Skyrim SE | 35 | 1.8 / 5.6 / 13.6 | 10.2 |
| Fallout 4 | 22 | 1.2 / 2.7 / 11.1 | 9.3 |

(New Vegas and Fallout 3 share cards, so their rows overlap.) The camera's vertical field of view is 45° (the
`Camera` default, `crates/core/src/ecs/components/camera.rs`), so a card of width `w` at distance `d` covers
`w · (H / 2) / (d · tan 22.5°)` pixels for a render height `H`.

**The rule.** A hair draw takes the cheaper path when the median card width of its shape projects to under
**2 pixels**: `d_switch = w_median · H / (4 · tan 22.5°)`. Two pixels is the sampling limit for a strip: below it
no strand-scale highlight inside the card survives, and the fibre lobes would only alias. The width is a property
of the shape and is computed with the other prepared inputs (HAIR-DER), so the rule costs a division per draw.
At the median card of each game and `H = 720` that is 2,684 units (New Vegas), 2,645 (Fallout 3), 1,410 (Oblivion),
2,450 (Skyrim SE) and 1,165 (Fallout 4); at `H = 1080`, 1.5 times that. FSR Quality renders at two thirds of the
output height, so it reaches the threshold at two thirds of the distance. The 2 pixels is an engine choice; the
widths are measured. What the cheaper path drops is in "Distance" above.

## Derived-data budget (HAIR-DER-014, 2026-12-06)

The base textures of the labelled sample are 512 × 512 on 23 of 24 New Vegas textures, 24 of 25 on Fallout 3 and 4
of 5 on Oblivion; Skyrim SE has 9 at 512², 4 at 2048², 1 at 1024² and 2 at 256 × 128; Fallout 4 has 5 at 1024² and
2 at 2048².

This covers the direction only; see "Strand variation" for what a further input costs.

**The budget.** At most 2.7 MiB of derived data per hair material, mips included, and no map larger than
1024 × 1024 (a direction field is smooth, so a 2048² texture is derived at half size). A scene's derived hair data
stays within **32 MiB**. The design stores direction as BC5, one byte a texel: 1.4 MiB with mips at the cap and
0.33 MiB at 512², which leaves room for a second BC5 map in Phase 4. Preparation runs off the main thread
(HAIR-DER-010) and its time is reported (HAIR-DER-014); the time budget is set when Phase 3 can measure it (PRD revision
12), because no derivation runs in the engine yet. The sizes are measured, the caps are an engine choice.

## Baselines and budgets (A6, A7, A8; 2026-12-06)

Everything here is measured by `scripts/hair-baseline.py` on one machine (release build, `xvfb-run`, the
rendering device of the owner's workstation), at HEAD `0b98612a3` before any hair code. The data is retained
under `docs/data/hair-baseline/<game>/`; the debug-view captures are reproducible and not kept. Wave 1 is
Fallout: New Vegas and Skyrim SE ([PRD §7](../prd/hair-shading.md)).

**Poses.** One named actor per game in a bench-of-record scene, the camera orbiting the head at three yaws
(front, profile, back), fixed in `POSES` in the script: New Vegas, the Prospector Saloon interior (`GSProspectorSaloonInterior`
of `scripts/lighting-game-matrix.py`); Skyrim SE, the Bannered Mare (`WhiterunBanneredMare`). The world is frozen
(`BYROREDUX_FIXED_DT=0`: an idle animation moves the hair and would be counted as instability), the HUD is off, and the
engine settles 1000 frames after load before the first capture.

**Which pixels are hair.** The hair class does not exist before the feature, so the pixels are found by painting:
the actor's hair materials (`mat.set`: colour, diffuse and emissive colour green `0 1 0`, emissive 4) are captured
against a plain capture of the same frame, and a pixel is hair when it differs by more than 0.4. The post-feature run
MUST use the same method so the two pixel sets are comparable, even though the class then exists
(HAIR-TMP-003 asks for selection by class; the class mask and the paint mask are checked against each other
when the class lands). Hiding the hair was rejected: it changes shadows and GI, so the difference covers far more than the hair.

### A6: close-up pairs

Retained: `<game>/{front,profile,back}-final.png` (1280 × 720) and `hair-materials.txt` (`mat.dump` of every hair
material of the actor). The script also writes `direct_only`, `shadow_visibility` and `material_role` views of each pose
under `--output`; the lobe-off differences of HAIR-G-002 are taken from the same poses after the feature. The PRD's A6
row names `lighting-game-matrix.py`; the close-ups need an actor-relative camera that script does not have, so they
come from `hair-baseline.py captures <game>`, which reuses its scene loader and shares
`scripts/byro_debug.py` with it. (This change also fixes `lighting-game-matrix.py`, whose captures had been broken by the
screenshot-path rule of #5142 and by the missing `BYRO_DEBUG_SERVER`.)

Hair pixels per view: New Vegas 4,500 (front), 19,000 (profile), 19,700 (back); Skyrim SE 19,400, 43,700, 31,200.

### A7: temporal stability (HAIR-TMP-003)

64 screenshots per view, still camera, `--upscaler taa` and `--upscaler fsr3 --fsr-quality quality`, two runs each.
The metric is the mean over hair pixels of the per-pixel standard deviation of luminance (`hair_std_mean`, 0 to 1).
The scene outside the hair is measured the same way and is 6 to 16 times quieter on New Vegas and 1 to 5 times on
Skyrim SE, so the instability the requirement guards against is the hair's own.

**The tolerance rule.** The limit is the baseline mean plus `max(2 × run spread, 10 % of the mean)`. The spread is the
difference between the two runs of a cell; the floor stops a lucky pair of runs from setting a limit tighter than
the measurement can hold. The 2 and 10 % are engine choices; the spreads are measured.

| Game | View | TAA baseline | TAA limit | FSR baseline | FSR limit |
|---|---|---|---|---|---|
| New Vegas | front | 0.01681 | 0.01849 | 0.02126 | 0.02339 |
| New Vegas | profile | 0.01956 | 0.02269 | 0.02660 | 0.03372 |
| New Vegas | back | 0.04165 | 0.04699 | 0.02650 | 0.03813 |
| Skyrim SE | front | 0.00578 | 0.00788 | 0.00980 | 0.01078 |
| Skyrim SE | profile | 0.00183 | 0.00202 | 0.00380 | 0.00417 |
| Skyrim SE | back | 0.00278 | 0.00306 | 0.00574 | 0.00631 |

Two cells need a note. The Skyrim SE back view has an NPC walking behind the hair, which the frozen world does not
stop, so its baseline carries scene motion that is not hair; it is kept in the table but does not gate. The New Vegas
back view under TAA is high (0.042); in that view the hair sits against the saloon's bright windows, the likeliest source (not isolated).

**TAA mesh-ID rejection.** Measured below, in "TAA history on hair (HAIR-TMP-003)": the mesh-ID test does not fire on
hair; the blend opt-out does, on every hair pixel in New Vegas.

### HAIR-TMP-004: pan

Camera turned 5° from the still pose; the mean absolute luminance difference on hair pixels against a still
capture of the same view is taken 1, 2, 4, 8 and 16 `stats` requests later (each is roughly one frame, not an exact count).
`floor` is the difference between two still captures of the same view, the noise of the metric.

| Game | Upscaler, view | floor | +1 | +2 | +4 | +8 | +16 |
|---|---|---|---|---|---|---|---|
| New Vegas | TAA front | 0.0143 | 0.0146 | 0.0144 | 0.0104 | 0.0149 | 0.0088 |
| New Vegas | TAA profile | 0.0168 | 0.0196 | 0.0202 | 0.0179 | 0.0211 | 0.0157 |
| New Vegas | TAA back | 0.0461 | 0.0535 | 0.0491 | 0.0596 | 0.0446 | 0.0281 |
| New Vegas | FSR front | 0.0239 | 0.0187 | 0.0254 | 0.0265 | 0.0235 | 0.0219 |
| New Vegas | FSR profile | 0.0262 | 0.0227 | 0.0255 | 0.0286 | 0.0281 | 0.0258 |
| New Vegas | FSR back | 0.0181 | 0.0171 | 0.0177 | 0.0210 | 0.0195 | 0.0179 |
| Skyrim SE | TAA front | 0.0068 | 0.0126 | 0.0085 | 0.0084 | 0.0098 | 0.0059 |
| Skyrim SE | TAA profile | 0.0022 | 0.0060 | 0.0039 | 0.0041 | 0.0027 | 0.0022 |
| Skyrim SE | TAA back | 0.0036 | 0.0069 | 0.0053 | 0.0043 | 0.0046 | 0.0063 |
| Skyrim SE | FSR front | 0.0103 | 0.0134 | 0.0160 | 0.0119 | 0.0148 | 0.0157 |
| Skyrim SE | FSR profile | 0.0046 | 0.0104 | 0.0075 | 0.0066 | 0.0069 | 0.0058 |
| Skyrim SE | FSR back | 0.0077 | 0.0121 | 0.0101 | 0.0086 | 0.0085 | 0.0066 |

Read plainly: today the pan difference is at the metric's floor in every New Vegas cell (its floor is high because
the hair is noisy), and on Skyrim SE it is up to twice the floor one frame after the pan and back within noise
of it by the sixteenth in most cells. The baseline therefore shows no trail the feature could be graded against; what it sets is
the figure the feature must not exceed.

**The tolerance rule.** Each `+N` value after the feature MUST NOT exceed its baseline by more than
`max(25 %, 0.003)` (the larger of a quarter of the baseline value and 0.003 absolute). 0.003 is the
size of the run-to-run scatter in the smallest cells (Skyrim SE profile, TAA). Both numbers are engine choices.

### A8: cost (HAIR-G-005)

`--bench-frames 300` at the pinned pose, ray quality tier pinned to 2 (`--rt-test-ray-quality-tier 2`; unpinned the
adaptive tier changes the work under test), three runs, one binary. The cost metric is `gpu_main_render` of the
`bench:` line. Wall-clock frame time is not used: under `xvfb` the frame is bound by presentation, not by the GPU.
The values are milliseconds per frame; FSR rows are Quality at 853 × 480 render size, TAA rows 1280 × 720.

| Game | View | Upscaler | `gpu_main_render` | Run spread | Budget |
|---|---|---|---|---|---|
| New Vegas | front | TAA | 33.26 | 0.14 | 1.66 |
| New Vegas | profile | TAA | 19.35 | 0.39 | 1.00 |
| New Vegas | back | TAA | 26.47 | 0.43 | 1.32 |
| New Vegas | profile | FSR | 10.46 | 1.07 | 1.00 |
| Skyrim SE | front | TAA | 20.34 | 0.45 | 1.02 |
| Skyrim SE | profile | TAA | 20.39 | 0.49 | 1.02 |
| Skyrim SE | back | TAA | 21.18 | 1.04 | 1.06 |
| Skyrim SE | profile | FSR | 8.34 | 0.52 | 1.00 |

**The budget rule.** The feature's cost is the difference between the mean `gpu_main_render` of the post-feature
binary and of the pre-feature control, runs alternated on the same machine in one session
(`hair-baseline.py cost <game> --control <binary>`). It MUST stay under `max(1.0 ms, 5 % of the control mean)` per
cell: the table's last column. The spread of three runs reaches 1.0 ms in two cells (New Vegas FSR profile, Skyrim SE
back), so a difference under about a millisecond cannot be told from noise, and a smaller budget could not
be checked; this is why the floor is 1.0 ms and not lower. Both numbers are engine choices.

### A14: crowd cost, before any hair code

Two interiors with many actors, picked by the count of spawned actors that have hair
(`probe_cells <ESM> --actors` ranks the cells) and checked on screen for hair from near to far.

| Game | Cell | Actors / with hair | Upscaler | `gpu_main_render` | Run spread |
|---|---|---|---|---|---|
| New Vegas | `TOPSCasino` | 24 / 20 | TAA | 12.68 | 0.85 |
| New Vegas | `TOPSCasino` | 24 / 20 | FSR | 8.30 | 2.27 |
| Skyrim SE | `Sovngarde01` | 25 / 25 | TAA | 12.81 | 0.36 |
| Skyrim SE | `Sovngarde01` | 25 / 25 | FSR | 9.00 | 0.65 |

Values are the mean of three runs in milliseconds per frame, A8's method and pinned tier, build `ddd22ac9d`; the
camera poses are `POSES[...]["crowd"]` in the script and the data is `cost-<game>-crowd.json`. The world is frozen:
with it live, three runs of one cell spread by up to 8.5 ms. Freezing leaves out the skinned BLAS refit (about 2 ms
in New Vegas and 0.25 ms in Skyrim SE), which the hair phases are not expected to change. The New Vegas FSR cell
still spreads by more than 2 ms, so a smaller difference cannot be read there from three runs. The per-path draw
counts A14 also asks for need the hair paths.

### Reproduce

```bash
cargo build --release -p byroredux
env -u WAYLAND_DISPLAY -u XDG_SESSION_TYPE xvfb-run -a python3 scripts/hair-baseline.py captures <fnv|skyrim_se>
env -u WAYLAND_DISPLAY -u XDG_SESSION_TYPE xvfb-run -a python3 scripts/hair-baseline.py temporal <game>
env -u WAYLAND_DISPLAY -u XDG_SESSION_TYPE xvfb-run -a python3 scripts/hair-baseline.py pan <game>
env -u WAYLAND_DISPLAY -u XDG_SESSION_TYPE xvfb-run -a python3 scripts/hair-baseline.py cost <game> [--control <old binary>]
env -u WAYLAND_DISPLAY -u XDG_SESSION_TYPE xvfb-run -a python3 scripts/hair-baseline.py cost <game> --views crowd --upscalers taa fsr
python3 scripts/hair-baseline.py report <game>      # the tolerance and pan tables above
```

## Card-to-head gap (HAIR-SHD-010, 2026-12-06)

`byroredux/examples/hair_scalp_gap.rs` measures from each hair vertex and triangle centroid to the nearest point of
the head, signed by the head's normals. New Vegas has no baked heads, so it takes every hair model an adult human
NPC wears on the unmorphed head of that sex (58 shapes), plus two brow and two beard meshes. Skyrim SE takes the
pre-baked heads, one per distinct set of shape names (2,140 of 2,549; 7,408 hair shapes). Points past an open rim of
the head mesh are left out, and the percentiles are over points outside the head and within 3 units of it.

| Game, part | Inside the head | p1 | p5 | Median | Under 0.03 | Under 0.125 |
|---|---|---|---|---|---|---|
| New Vegas hair | 6.6 % | 0.021 | 0.093 | 0.52 | 1.4 % | 7.2 % |
| New Vegas beard | 0 % | 0.047 | 0.054 | 0.135 | 0.1 % | 48 % |
| New Vegas brows | 0 % | 0.065 | 0.092 | 0.099 | 0 % | 93 % |
| Skyrim SE hair | 3.5 % | 0.021 | 0.040 | 0.88 | 3.2 % | 11 % |
| Skyrim SE hairline | 2.7 % | 0.016 | 0.030 | 0.30 | 5.7 % | 37 % |
| Skyrim SE beard | 2.9 % | 0.018 | 0.028 | 0.047 | 15 % | 64 % |
| Skyrim SE brows | 0.1 % | 0.006 | 0.008 | 0.010 | 100 % | 100 % |

**There is no smallest gap.** Cards cross the skin, so the literal minimum is zero. The value for the Cornell rung of
HAIR-SHD-010 is **0.03 units**: the 5th percentile of the Wave 1 hair and hairline cards that lie closest (Skyrim SE
hairline). Brows are left out of it: Skyrim's lie about 0.01 units off the face, painted on in effect. Taking the 5th
percentile is an engine choice.

**The ray offset is the limit, and it varies with position.** A shadow ray starts at `tMin` 0 from an origin moved
along the normal by 0.0000305 × the point's largest coordinate relative to the render origin
(`include/ray_origin.glsl`), and the origin snaps to the 4,096-unit cell grid. That is 0.03 units at 1,000 and 0.125
at 4,096, so the same card shadows the skin or does not according to where in the cell the head stands. The rung has
to fix that distance. At 0.125, 7 to 11 % of hair points, 37 % of Skyrim SE hairline points and half to two thirds of
beard points are too close to shadow the skin under them. Whether that shows is not known; Phase 2 decides whether
rays leaving skin need a smaller offset.

**Limits.** New Vegas heads are unmorphed; a card is sampled at its vertices and centroids, not over its surface;
New Vegas covers adult humans only.

## FO3 / FNV hair tint (PRD §6 row 2, 2026-12-06)

`scripts/hair-tint-shader-check.py` re-reads the shader packages of both installed games and runs the instructions
that consume `HairTint`. Packages 003 to 019 (15 of them; 002 has none) hold 8 such pixel shaders each, and **all
240 compute `2 · lerp(0.5, HairTint, vertex green)`**, which is what `fallout_hair_tint_factor` bakes. The same
check with the mask taken from red matches none. The vertex shaders numbered with them pass the mesh's colour or
write 1.0, so a mesh without a colour stream reads as a white mask, as the bake assumes. Nothing clamps the factor,
which reaches 2, so the clamp of HAIR-BSDF-003 stands.

In packages 009, 018 and 019, four of the eight (`003` and `015`) also use the blend before doubling it, as
`0.3 · blend + 0.2`, in a second term. What that term lights was not traced, and the bake does not reproduce it.

## Skyrim cuirass shapes with Hair Tint (PRD §6 row 12, 2026-12-06)

The three shapes are `falmerCuirasssfix` in the male first-person Falmer heavy cuirass (both weights) and the one
shape of its dropped-item model, `cuirass_go.nif`. Both models were opened in the studio view and the shape painted:
it is **solid chitin plate**, most of the first-person arm armour and the whole of the dropped item. The worn cuirass
(male and female) and the female first-person mesh carry no hair signal, so this is an authoring slip in the game's
data, not a use of the shader.

Classed as the PRD has it, the plates would be shaded as fibre and split into core and fringe, on armour the player
sees in first person. A translate-step rule, "Hair Tint is not hair when the base-colour texture is in an `armor\`
folder", matches exactly these three shapes in vanilla Skyrim SE and no other classed shape (signal census). The
owner adopted it (2026-12-06): HAIR-CLS-016.

## Shadow-walk depth in hair (HAIR-SHD-004, 2026-12-06)

The question the PRD left as **Phase 0: verify**: do shadow rays through hair come near `MAX_ALPHA_SKIP_LAYERS` (8),
so that the shared budget needs a hair-specific value? The walk in `traceShadowTransmittanceDetailed` spends one
layer on every alpha-sensitive hit, whether the texel is covered or a cutout hole, so the number to compare with 8 is
all of those hits on the way to the light.

**Method.** `scripts/hair-layer-depth.py`, with a throwaway probe in the `shadow_visibility` debug view
(`docs/data/hair-baseline/hair-layer-depth-probe.patch`; applied to a scratch worktree, not committed to the shader).
Each fragment of a painted hair material casts two rays, with no layer cap (40 steps):

- **Light ray**: toward the light ReSTIR selected for that pixel that frame, to the light or 5 m, whichever is nearer.
  It records the covered hair hits and every alpha-sensitive hit.
- **Hemisphere ray**: one cosine-weighted ray of 0.25 m about the surface normal, turned toward the camera, which
  needs no light and shows how deep the hair itself is.

The same poses and frozen world as the baselines above, 48 captures per view (the ray and the selected light change
every frame), each pixel read back and decoded; pixels whose decoded counts are not whole numbers are dropped. The
hair set here is every pixel of a painted hair material, so it is larger than the baselines' diff mask (which drops
faint fringe): New Vegas 6,771, 25,866 and 24,145 pixels; Skyrim SE 21,469, 46,621 and 32,985. Where ReSTIR
selects no light the light ray is not cast: under 0.2 % of samples in New Vegas and the Skyrim front view, 22 % in
the Skyrim back view and 29 % in its profile view; those samples are in the hemisphere column only.

| Game, view | Light-ray samples | Share of light rays that hit hair | Walk length: mean / p99 / max | Rays at 8 or more | Covered hair cards: p99 / max |
|---|---|---|---|---|---|
| FNV front | 325,008 | 4.8 % | 0.08 / 2 / 7 | 0 | 2 / 7 |
| FNV profile | 1,241,472 | 13.4 % | 0.25 / 3 / 9 | 48 | 3 / 7 |
| FNV back | 1,158,864 | 17.1 % | 0.27 / 2 / 7 | 0 | 2 / 6 |
| Skyrim SE front | 1,029,285 | 6.3 % | 0.16 / 2 / 5 | 0 | 2 / 5 |
| Skyrim SE profile | 1,592,498 | 31.2 % | 0.51 / 4 / 7 | 0 | 3 / 7 |
| Skyrim SE back | 1,230,823 | 17.9 % | 0.31 / 3 / 8 | 48 | 3 / 7 |

The hemisphere ray is shallower still: its p99 is at most 1 and its largest value 4.

**Reading.**

- On Wave 1 the shared budget of 8 is enough. Across 6.6 million light-ray samples the walk reached 8 on 96, and
  those 96 are one pixel in each of two views, reaching 8 in all 48 captures: the FNV profile and the Skyrim back
  view. Over the rays that hit hair that is 0.03 % and 0.02 % in those two views and zero in the other four. The
  walk exhaustion metric (§8) therefore starts at about zero; its value is that it will move if a later change
  deepens the walk.
- The deepest stack of covered cards seen is 7, one short of the budget. HAIR-SHD-003 asks for the product
  `Π(1 − αᵢ)` up to the budget, and the data does not show a head of hair thicker than that in these two scenes.
- No hair-specific value is needed for FNV or Skyrim SE. The choice HAIR-SHD-004 asks of the design (the
  transmittance accumulated so far when the walk is exhausted) stays a design decision with a rare trigger.

**Limits.** One actor and one cell per game, three camera yaws, and the lights that cell has. A back-lit head in a
sunlit exterior, long styles (Wave 2 and 3 games), and hair under a hat or hood are not measured. The probe's hair
test is the painted emissive, so a hit on an unpainted alpha card (a beard, a hat) counts as a layer but not as a
covered hair card. The probe walks every instance, where production masks the walk to the opaque layers
(`VISIBILITY_MASK_ALL_OPAQUE`), so an instance outside that mask would add a layer in the probe and not in production;
that can only make these numbers higher.

```bash
git apply docs/data/hair-baseline/hair-layer-depth-probe.patch      # in a scratch worktree; rebuild both triangle SPIR-V files
env -u WAYLAND_DISPLAY -u XDG_SESSION_TYPE xvfb-run -a python3 scripts/hair-layer-depth.py capture <fnv|skyrim_se> --binary <probe engine>
python3 scripts/hair-layer-depth.py report fnv skyrim_se            # reads docs/data/hair-baseline/<game>/layer-depth.json
```

## TAA history on hair (HAIR-TMP-003, 2026-12-06)

The question the PRD left as **Phase 0: verify**: how often does TAA's mesh-ID rejection fire on hair edges, which
bounds what HAIR-TMP-003 can achieve? `taa.comp` discards a pixel's history for four reasons: the reprojected pixel is
off-screen or sky; no pixel in the 3x3 around it carries the same stable mesh ID with a normal within 0.85; the current
fragment is alpha-blended (mesh-ID bit 31, the "no history" bit, P11); or the reactive mask is 1. The measurement
separates them.

**Method.** `scripts/hair-taa-rejection.py`, with a throwaway probe in `taa.comp`
(`docs/data/hair-baseline/hair-taa-rejection-probe.patch`, applied in a scratch worktree, not committed to the shader),
started with `--rt-test-taa-gamma 7` as the probe's switch. For every hair pixel it writes the shader's own decision as
a colour code instead of the colour, 48 consecutive frames per view, still camera with TAA jitter on, the same poses
and frozen world as above. Hair pixels are those painted green, picked in the TAA input by green excess
(`g - (r + b) / 2 > 0.2`); that rule gives, per frame, 4,006 / 18,666 / 17,883 pixels (front, profile, back) in New Vegas
against the baselines' diff mask of 4,500 / 19,000 / 19,700, and 19,395 / 43,104 / 30,957 in Skyrim SE against 19,400 /
43,700 / 31,200. Pixels the unpainted run already shows (interface, 40 to 348 pixels) are dropped.
"Edge" is a hair pixel with a 4-neighbour that is not hair that frame.

| Game, view | Hair px / frame | History used | Rejected: blended now | Rejected: mesh ID, blended before, or normal | Reactive, off-screen, sky |
|---|---|---|---|---|---|
| FNV front | 4,006 | 0.00 % | 100.00 % | 0.000 % | 0 |
| FNV profile | 18,666 | 0.08 % | 99.91 % | 0.006 % | 0 |
| FNV back | 17,883 | 0.00 % | 100.00 % | 0.000 % | 0 |
| Skyrim SE front | 19,395 | 73.1 % | 26.8 % | 0.09 % | 0 |
| Skyrim SE profile | 43,104 | 81.9 % | 18.1 % | 0.02 % | 0 |
| Skyrim SE back | 30,957 | 72.7 % | 27.3 % | 0.03 % | 0 |

On the edge pixels alone the mesh-ID, blended-before and normal rejections reach at most 0.7 % (Skyrim SE front, 0.46 %
of it the normal test) and are under 0.15 % in every other view; the blended share on edges is 25 to 40 % in Skyrim SE
and 99 to 100 % in New Vegas.

**Reading.**

- The mesh-ID test is not what stops TAA on hair. It rejects between 0 and 0.1 % of hair pixel-frames, and on edges at
  most 0.7 %. The caveat in HAIR-TMP-003 ("bounds what this requirement can achieve") does not apply to it.
- The blend opt-out is. **Every hair pixel in New Vegas is blended on every frame, so TAA never touches New Vegas
  hair today**; its baseline temporal variance (0.017 to 0.020, A7) is the jittered main pass with no resolve. In
  Skyrim SE 73 to 82 % of hair pixels use history and 18 to 27 % are blended; the `hairline` shape's material is
  authored without an alpha test while the `hair` shape has one at 0.302 (materials dump), which fits that split but was
  not separated by shape here. This agrees with the baselines: Skyrim SE's hair variance (0.0018 to 0.0053) is a tenth
  of New Vegas's.
- So the requirement can achieve a good deal in New Vegas: a solid core drawn in the opaque pipeline (HAIR-EDGE-001)
  gets history, and the baseline is not a floor. The part that stays out of TAA is the fringe (P11, HAIR-EDGE-005), and
  the A7 limit as set (baseline plus the larger of two run spreads or 10 %) will pass a New Vegas run that improves
  on it. The Skyrim SE limit protects a baseline that already has TAA on most of its hair, so the core must not
  lose it: a core that took the blend path would lose TAA on those pixels and move toward New Vegas's variance.
- The rejection by *previous* blended pixels (code 6), the cost of P11 to the surfaces a fringe covers, is 0.00 to 0.14 %
  here. It is the part HAIR-EDGE-005 changes, so re-read it after the feature.

**Limits.** The hair set comes from a colour rule, not the class, which does not exist yet; the post-feature run reads
the class and checks it against this rule. Parked camera only: a pan raises the mesh-ID and normal rejections, which
HAIR-TMP-004 covers through its own table. One actor per game.

```bash
git apply docs/data/hair-baseline/hair-taa-rejection-probe.patch    # in a scratch worktree; rebuild taa.comp.spv
env -u WAYLAND_DISPLAY -u XDG_SESSION_TYPE xvfb-run -a python3 scripts/hair-taa-rejection.py capture <fnv|skyrim_se> --binary <probe engine>
python3 scripts/hair-taa-rejection.py report fnv skyrim_se          # reads docs/data/hair-baseline/<game>/taa-rejection.json
```

## Phase 1: class and views (2026-12-07)

#7775. The canonical `Material` carries the hair class with its signal row, or the reason it was withheld; the
renderer gets one bit. Hair is still shaded with the surface lobe. The rules are in
`ImportedMaterial::hair_class` (`crates/nif/src/import/types/material.rs`), the strand frame in
`crates/renderer/shaders/include/hair_frame.glsl`. The core threshold the design puts beside the class is not
built. Console and view usage: [debug CLI](debug-cli.md).

### A2: coverage and false classes

`hair_signal_census` runs the engine's own classification on every imported mesh of the base-game and DLC archives
and compares it with the raw signals.

| Game | Meshes parsed | Classed | Withheld | Classed without S1 or S6 | S1 or S6 left unclassed |
|---|---|---|---|---|---|
| Fallout: New Vegas | 20,691 | 159 (S6) | 0 | 0 | 0 |
| Skyrim SE | 32,709 | 10,813 (S1) | 3 (HAIR-CLS-016) | 0 | 0 |

Hair-named shapes with no signal (45 and 323) stay `surface`. The signal census counts 10,817 Skyrim SE shapes, one
more than 10,813 + 3: `HairShortHumanFOld:0` in `hairshorthumanfold.nif` has no vertex data and no skin partition,
so it imports as no mesh and there is nothing to class.

### The class on screen

Retained beside the Phase 0 finals: `<game>/{front,profile,back}-hair_tangent.png`, `hair-materials.txt` (now with
the `hair_class` line) and `classmask.json` (HAIR-OBS-005). `hair-baseline.py classmask <game>` compares the pixels
`material_lobe` calls hair with the pixels that change when the actor's hair shapes are painted.

| Game | Painted pixels also classed (front, profile, back) | Classed pixels also painted |
|---|---|---|
| Fallout: New Vegas | 86.9 %, 97.0 %, 84.8 % | 64.1 %, 88.5 %, 82.4 % |
| Skyrim SE | 98.8 %, 98.9 %, 99.5 % | 95.2 %, 97.0 %, 97.4 % |

The class also covers the brows, which the paint list does not (in the views, green on both actors' brows). New
Vegas's hair is blended and the views cut texels under the core threshold, which would account for painted pixels
outside the class; that was not checked pixel by pixel. No pixel of either actor was `fibre-fallback`.

The strand directions follow the hairstyles: on Hulda they run from the hairline back to the tie and down the tail,
so hair swept up from the nape reads as pointing up.

### The final image does not change

Controls are a release build of the parent commit (`71639fa78`), frozen world, same poses, each view captured
without a debug view before it. New Vegas: new against control is at the control's own run-to-run difference on all
three views (mean 8-bit difference 0.03 to 0.06). Skyrim SE's front view has two run-to-run states **in the control
itself**, bright pixels along the hairline and brows that differ between runs of one binary (about 1,200 face pixels
over 8 levels). The new build matched one control run as closely as it matched itself (mean 0.04 to 0.07). A first
comparison against two control runs that had both landed in the other state looked like a change; it was not.
Anything that judges hairline pixels on this view needs several runs of each binary.

Two things a later phase should know:

- **Compare against your own parent.** The finals retained in Phase 0 differ from today's control on all six views
  (mean 0.8 to 4.9), from work since then that this section did not trace.
- **A debug view disturbs the next final.** `captures` took each pose's debug views before the next pose's final, so
  those finals were still grainy (mean 2.5 on New Vegas's profile). It now takes every final first.

## Phase 2: edges and shadows (2026-12-28)

#7776. A hair-class draw splits into the core and the fringe of the design above (`render/hair_edges.rs`), and a
shadow walk takes each hair card's coverage as partial visibility. The fibre response is still Phase 3's. Data:
`docs/data/hair-baseline/<game>/phase2-*`. The control is the parent of the first Phase 2 commit (`b7d919c78`),
run in the same session, same poses, frozen world.

### Close-ups (A12)

`cargo test -p byroredux-renderer hair_edge` passes. `mat.dump` prints the threshold and its source: New Vegas's two
hair shapes and Skyrim SE's `hairline` take the engine constant, Skyrim SE's `hair` its authored 0.3020. In New
Vegas the control drew the hair as black, broken patches; with a core it reads as hair on all three views. On
Skyrim SE the soft nape, hairline and brows match the control at the chosen threshold, and the core now writes
depth. A thin dark line runs along the New Vegas hairline in the front view (the control has a wider black band
there). With the actor animating (idle, four captures 10 frames apart per game) no trail was seen; the New Vegas
bun shows slight speckle.

### Shadows

The Cornell rung `cornell_hair_card_stack_matches_analytic_visibility` passes: stacks of 1, 2, 4 and 8 cards within
0.01 of `Π(1 − αᵢ)`, and a card 0.03 units above the surface shades it. It holds at the render origin and at 900
units. **Declared gap:** past about 980 units from the render origin the shared ray-origin offset steps over a 0.03
unit gap, and past about 4,000 over cards 0.1 apart. No smaller offset for skin was added: the offset is the one
that stopped self-hits on other surfaces (#6607).

**Walk exhaustion** (§8, `hair.walk`): 0 on every Wave 1 view, at spawn and at the three poses. The froxel sun query
is not counted.

### Temporal stability (A7)

Mean per-pixel luminance spread over hair pixels, mean of two runs. Limits are Phase 0's.

| Game, view | TAA control | TAA now | TAA limit | FSR control | FSR now | FSR limit |
|---|---|---|---|---|---|---|
| New Vegas front | 0.0182 | 0.0074 | 0.0185 | 0.0186 | 0.0089 | 0.0234 |
| New Vegas profile | 0.0200 | 0.0075 | 0.0227 | 0.0176 | 0.0057 | 0.0337 |
| New Vegas back | 0.0417 | 0.0274 | 0.0470 | 0.0448 | 0.0359 | 0.0381 |
| Skyrim SE front | 0.0056 | 0.0027 | 0.0079 | 0.0102 | 0.0057 | 0.0108 |
| Skyrim SE profile | 0.0019 | 0.0012 | 0.0020 | 0.0040 | 0.0027 | 0.0042 |
| Skyrim SE back (not gating) | 0.0028 | 0.0013 | 0.0031 | 0.0057 | 0.0032 | 0.0063 |

Every cell is within its limit. A lower threshold is steadier in New Vegas (at 90 / 255 the front and profile TAA
spreads were 0.0042 and 0.0039), because more of each card is core with a history; the choice above gives some of
that up for the art's edges.

**Pan (HAIR-TMP-004).** Every `+N` value is within Phase 0's limit except New Vegas TAA back at +16 (0.0456 against
0.0352). That view looks into the saloon windows, its still-to-still floor is 0.040 to 0.045, and the control
itself reads about 0.055 there, so the cell does not show a trail.

### Cost

`gpu_main_render`, mean of three runs, ray tier 2, against the control. Phase 3 is the gate (HAIR-G-005); the
budget is for the whole feature, and two cells are already over it before the fibre model.

| Game, view, upscaler | Control ms | Now ms | Delta | Budget |
|---|---|---|---|---|
| New Vegas front TAA | 57.97 | 60.03 | +2.06 | 2.90 |
| New Vegas profile TAA | 50.78 | 52.09 | +1.31 | 2.54 |
| New Vegas back TAA | 39.07 | 40.48 | +1.41 | 1.95 |
| New Vegas profile FSR | 25.73 | 26.33 | +0.59 | 1.29 |
| Skyrim SE front TAA | 24.23 | 25.58 | +1.35 | **1.21** |
| Skyrim SE profile TAA | 30.36 | 32.24 | +1.88 | **1.52** |
| Skyrim SE back TAA | 37.36 | 38.73 | +1.37 | 1.87 |
| Skyrim SE profile FSR | 15.51 | 16.42 | +0.91 | 1.00 |

Where the time goes was not separated (the second draw, or the shadow walk through hair). The absolute values are
far above Phase 0's, in the control too, so only the deltas compare.
