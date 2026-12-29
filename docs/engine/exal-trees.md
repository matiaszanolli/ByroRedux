# EXAL — SpeedTree generator and tree rendering

A sub-document of [`exal.md`](exal.md), in the same relation to it as
[`exal-groundcover.md`](exal-groundcover.md): it owns the tree stratum above
ground cover. The [SpeedTree Geometry PRD](../prd/speedtree-geometry.md) states
the promise and the `TREE-` requirements. This document states how the engine
means to keep them: the generator, the import shape, the ray-tracing boundary,
wind, levels of detail and the resemblance tool. Trunk collision is designed in
[PHYSAL](physal.md#8-trees); the distant tree ring stays with the
[Distant LOD Completion PRD](../prd/distant-lod-completion.md).

**Status**: PROPOSED (rewritten 2026-11-28, PRD Phase 0). Of the design, two
parts are partly built (Phase 2): the generator, as trunk, branches, leaf cards
and outcomes (§8.6), and the comparison tool (§11). This rewrite replaces the 2026-08-23 design, which assumed the `.spt`
held geometry to decode and left generation and tree collision out of scope.
Statements about the engine describe commit `a8ee65d44`.

Each statement about the data or the algorithm is one of:

| Label | Meaning |
|---|---|
| **corpus** | A checked-in census tool shows it over the vanilla files |
| **reading** | What a name lead or our own interpretation says; not verified. The generator may use it as **Provisional** (TREE-GEN-028) and Phase 2 tests it (TREE-VER-010) |
| **choice** | An engine decision, with no claim about the original |

## 1. Why the billboard isn't enough, and why it's still worth keeping

Today every `.spt` tree is one camera-facing alpha-cutout quad showing the
shipped whole-plant billboard (`50abc1c22`, not yet checked on screen). It has
no volume up close, casts no believable shadow, does not block the player and
turns with the camera. It stays: it is what a **Partial** or **Fallback**
variant draws (TREE-GEN-010, -027), and the far tier is the same idea sized per
record (§7).

## 2. Where the engine stands

- **Parse.** `parse_and_import_spt` runs inline on the main thread, from
  `spawn_synth_child` for cells and during exterior apply: the streaming
  pre-parse returns `PreflightDecision::SkipSpt`
  (`byroredux/src/streaming/pre_parse.rs`). The loose `--tree` route
  (`byroredux/src/scene/nif_loader.rs`) has no `TREE` record.
- **Cache and sharing.** The cache key is model path plus `TREE` FormID
  (`spt_cache_key`). Placements share one `CachedNifImport`, its mesh handles
  (`acquire_cached` on key and submesh) and so one static BLAS per mesh. A
  placement's position, rotation and scale sit on its root entity.
- **Wind.** The billboard system bends each card on the CPU from the shared
  `WindField`. Every tree gets the same fixed response, `Some((1.0, 0.0))`
  (`cell_loader/references/import.rs`); no `CNAM` word is read for it.
- **Collision.** None. A `.spt` import has no collision shapes and default
  collision authoring, and `TREE` is in the Architecture render layer, so
  `missing_collision_fallback` asks for a triangle-mesh collider; only the
  card's alpha test stops it ([PHYSAL §8](physal.md#8-trees)).
- **No near-field mesh level of detail** and no screen-door fade for static or
  ray-traced instances were found.

## 3. Geometry-tail decode (the actual unknown)

**Resolved 2026-09-07 (#3808): no `.spt` holds geometry.** The earlier plan, in
five steps, was to:

1. extend the recon tools past the walker's stop;
2. confirm two candidate geometry-section tags, `19985` / `19989`. They were
   mis-conversions of `0x4E21` / `0x4E25`, off by 16: the values are `20001` /
   `20005`;
3. recover a vertex layout. There is none to recover: the largest file in the
   corpus is 8 793 bytes;
4. separate branch geometry from leaf geometry;
5. set an acceptance gate.

The bytes past where the first reader stopped are the same tag stream
continuing. With one table of tag shapes (`crates/spt/src/tag.rs`, #7447), all
159 vanilla files walk to their last byte
([tag census](../../crates/spt/docs/tag-census.md), **corpus**). A `.spt` is a
tree **definition**: settings, curves and texture names. Measurements are in
[format notes](../../crates/spt/docs/format-notes.md). The owner chose on
2026-11-28 to generate geometry from the definition (PRD §1).

## 4. Consuming the decoded geometry

(The heading is kept because other documents link to it. The geometry is now
generated.)

### 4.1 Library boundary

The generator lives in `byroredux-spt`, which has no renderer dependency
(TREE-GEN-011). Its input is a typed *TreeInputs*: the decoded definition, the
`TREE` record's shape and appearance values, which textures resolved, one seed
and a detail level. It carries **no name, path, FormID or content hash**, so the
generator cannot branch on a model's identity (TREE-GEN-023), and no value read
from a reference billboard (TREE-GEN-022). Its output is an outcome
(Generated, Partial, Fallback with a reason) and, if there is geometry, the
same `ImportedScene` / `ImportedMesh` types the placeholder returns, so no
per-game renderer path is added (TREE-RND-001).

A variant is at most three meshes: **bark** (opaque, single-sided closed
tubes), **leaf cards** and, when enabled, **fronds** (both alpha-tested and
two-sided, TREE-RND-003).

### 4.2 Textures

| Component | Source | Evidence |
|---|---|---|
| Bark | `textures\trees\branches\<file stem of tag 2000>.dds`; the tag stores an authoring path | **corpus**: all 49 distinct names ship ([foliage census](../../crates/spt/docs/foliage-census.md)). That the file is in that folder for all 151 models was checked 2026-11-28 by a script that is not checked in |
| Leaves | the record's `ICON`, under `textures\trees\leaves\` (TREE-GEN-006) | **corpus**: all 145 distinct values resolve, while only 14 of 231 leaf-map names (4003) ship ([foliage census](../../crates/spt/docs/foliage-census.md)) |
| Leaf region | quad *i* of tag 10002 for leaf map *i*; the whole texture when there is no quad (**choice**, 12 vanilla models) | **corpus**: card and quad aspect agree within 2 % for 462 of 478 leaf maps |
| Fronds | a frond map (14002) that resolves, or a frond quad (10004) on a resolving `ICON` | TREE-GEN-031. No vanilla model has either for an enabled frond |

Foliage and fronds exist only with a texture source (TREE-GEN-031). So **no
vanilla model builds fronds**: the one with tag 13007 set (Fallout 3
*sycamore01*) has no source. Frond geometry (TREE-GEN-004) can be tested only
on synthetic definitions and mods.

### 4.3 Variants and seeds

- **Seeds** are the record's `SNAM` values, distinct and in authored order; a
  record with none uses the definition's tag 2005 (**reading**, listed in `SNAM`
  for 142 of 152 records; #7461).
- **Which seed a placement gets** (**choice**, TREE-GEN-015): a fixed hash of
  the placement's stable identity, `LoadOrderIdentity::pair` of the `REFR`
  FormID (owning plugin and plugin-local object ID), modulo the seed count.
  The stored `PlacedRef::form_id` and the placement's `FormIdPair.local` hold
  the load-order-global number and **must not** be hashed. References expanded
  from one collection share the outer `REFR` and so one seed.
- **Where.** In `spawn_synth_child`, before the cache lookup. The cache key
  becomes `spt_cache_key` plus the seed (TREE-GEN-021); the same key already
  names the mesh handles, so variants never share buffers by accident.

### 4.4 Off the main thread, in memory

TREE-GEN-014 needs generation off the main thread; the PRD (Q5) keeps results
in memory only.

- **Exterior (built):** `pre_parse_cell` grows the cell's variants after the
  model pass (`grow_cell_variants`): the same record, seed and cache key the
  cell loader derives, a variant already cached skipped. They cross in
  `LoadCellPayload::grown_trees` as `GrownVariant`s, plain data with no string
  pool, which is why they are not a `PartialNifImport`. The `SkipSpt` seam is
  unchanged, so a definition never reaches the NIF parser or the negative cache
  (#3735). The apply stages them in `GrownTreeVariants` (one apply at a time, so
  each payload replaces the last), and the cell loader's cache miss takes its
  key from the stage and interns the materials on the main thread
  (`GrownVariant::import`).
- **Interiors (built):** `InteriorCellApplyJob::begin` reads each definition
  the cell asks for and resolves its textures on the main thread, where the
  archive reader is (`Prepared`), then grows the variants as one job on the
  worker pool (`GrowingTrees`, from the same job list as the exterior worker).
  The load's atomic prefix runs meanwhile. A budgeted door transition leaves the
  reference pass for a later frame until the job finishes; a load with no
  frame budget (startup, replay) waits for it inside the call. The results are
  staged in `GrownTreeVariants`.
- **Seen live (2026-12-05, preview on):** `CheydinhalCastleGreatHall` (7
  variants), the door from it into `CheydinhalCastleCountyHall` (6),
  `Tenpenny01` (1) and `Vault22e` (1). A temporary log showed every cache miss
  taking a staged variant. The one variant of `Tenpenny01` and of `Vault22e` is
  a bush over the triangle budget, so those two draw placeholders. No load-time
  difference was measured.
- **A variant nothing staged (built):** the loose `--tree` route, and a cache
  miss no worker prepared (the setting turned on mid-session, a placement
  inside a collection), read the definition on the main thread, then grow it as
  a pool job and wait (`grow_waiting`). The wait is the cost: nothing draws
  until the variant exists, and one grows in under a millisecond.
- On every route, a variant whose generation panics counts as a failure and
  draws the placeholder; the others still grow (#7756).

### 4.5 Residency and shared limits

Tree meshes share fixed engine limits with everything else:

| Limit | Value at `a8ee65d44` |
|---|---|
| Static mesh vertex / index pool | 7 000 000 / 28 000 000, hard, with admission tiers (`pool_limits.rs`). Placed props are its bulk (its comment: FO4 at radius 4, 3.1 M of 6.4 M live vertices, plus 2.7 M of distant object quads). At the New Vegas tree fixture 353 843 vertices were free for trees ([baseline](#baseline-measured-2026-11-28)) |
| Static BLAS budget | a third of the free device heap, clamped to 256 MiB – 1 GiB; over budget a build is declined and rays miss that mesh |
| Top-level instances | 262 144 |
| Parsed-model cache | 2 048 entries by default |

So variants are reference-counted like other meshes and freed with their last
placement (TREE-GEN-025). Tree bytes have their own cap (TREE-GEN-024, PRD §8.1):
a variant that would pass it is not uploaded, its placements stay on the far
tier, and the coverage report says so.
Only placements near enough to draw geometry hold a variant resident. At the
densest default-radius windows the records author at most 249 record–seed pairs
on Oblivion, 5 on Fallout 3 and 7 on New Vegas
([record census](../../crates/spt/docs/tree-record-census.md), **corpus**), so
Oblivion alone sets the variant budget.

The cap does not protect other meshes (TREE-GEN-032). Cell placements share one
admission class, uploads interleave, a refused upload is not retried until its
cell reloads, and streaming keeps adding meshes after trees are resident. So
neither a fixed cap nor a lower admission class is enough alone: either trees
give room back when another upload needs it (the variant is released and its
placements drop to the far tier), or the engine holds room for everything else
from a bound it can state. Phase 2 chooses and records the way. The pool already
counts refusals (`scene_geometry_admission_rejections`), which is what a test
reads.

**As built (Phase 2, piece 5; the owner chose the reserve and a per-game bound,
2026-12-05).** Generated variants upload in a fourth admission class,
`GeometryAdmissionClass::Tree`, below props. `PoolReserve` gains a props' bound,
and the tree ceiling is the cap less every higher tier's *unused* reserve, the
props' included (#7433's rule), so a tree never takes room that props within
their bound would need. The bound is per game (`prop_bound_per_cell` in
`streaming_helpers.rs`): the prop tier's live use at the game's densest tree
fixture (preview off) per loaded cell, times the load ring's cells.

| Game kind | Props per cell (vertices / indices) | From |
|---|---|---|
| Oblivion | 1 203 / 3 429 | `tamriel` −8,6: 751 341 / 2 143 095 over 625 cells |
| Fallout 3 and New Vegas (one kind) | 7 328 / 16 403 | New Vegas `wastelandnv` 2,7: 4 579 835 / 10 251 729; Fallout 3 `wasteland` −4,9 needs less (5 558 / 12 342) |
| any other | the largest row | none of them has `.spt` trees |

- Before a placement spawns, the variant's cost (its meshes not already
  resident) is tested against the tree ceiling (`tree_upload_fit`); if it does
  not fit, the placement draws its placeholder instead
  (`placeholder_if_no_room`) and `tree_geometry_refusals` counts it. A tree
  refusal latches only the tree tier, is not a scene refusal and so never asks
  for a cell reload (#6106), and compaction reopens it.
- The bound covers the load ring it was measured on, not the unload ring: at
  New Vegas's radius 12 the unload ring's 729 cells would claim the whole pool.
  While a crossing holds the extra row, props can exceed the bound by up to that
  row's share.
- Outside an exterior session (interiors, the loose route) the props' bound is
  zero, so trees are admitted like props.

**The cap, as built (TREE-GEN-024).** The same test also holds the resident
trees to PRD §8.1: 1 500 000 pool vertices and 256 MiB
(`TREE_RESIDENT_VERTEX_CAP`, `TREE_RESIDENT_BYTE_CAP` in `pool_limits.rs`).

- Counted bytes: each tree mesh's pool span; the same bytes again for its own
  vertex and index buffers, which every tree upload keeps as BLAS build input;
  and a charge for its BLAS (`BlasCharge`), because the build comes after the
  upload. The charge is fitted from the device's own static-BLAS size query
  (`tree_blas_charge`), which gives the uncompacted size.
- A variant over the cap draws its placeholder and counts in
  `tree_cap_refusals`, apart from the TREE-GEN-032 refusals. The uploader
  refuses it too. Neither latches the tier: a smaller variant may still fit,
  and a drop makes room.
- With `BYROREDUX_GEOMETRY_CENSUS=1`, `geometry-census-trees` prints the
  resident vertices and bytes, the cap refusals, and the tree BLAS bytes
  actually held (`tree_blas_bytes`) beside the charge (`tree_blas_charge`).
- Not counted: the shared pools' dead spans awaiting compaction, and the old
  buffers and BLAS in their two-frame deferred destroy.
- There is no far tier yet (TREE-LOD-001), so "stay on the far tier" is the
  placeholder.
- Measured 2026-12-05, radius 12, preview on: no pool refusal at any fixture.
  New Vegas holds 2 tree meshes (3.0 MB counted) and Fallout 3 4 (6.1 MB).
  Oblivion reaches the **byte** cap: 260 tree meshes, 805 989 vertices,
  268 371 177 bytes, and 86 placements drawn as placeholders by the cap. Of
  those bytes 192.8 MB are geometry and 75.6 MB the BLAS charge; the BLAS
  actually held were 34.7 MB (compaction). Every loaded tree holds geometry
  today; the full-tree distance (8 192 units by default, PRD §8.1) comes with
  the far tier.

**Return to baseline, as measured (TREE-GEN-025).** 2026-12-05, radius 12,
preview on, `grid-soak` (six round trips of two cells along +X), at the
Fallout 3 and Oblivion fixtures above; New Vegas was not run. The tree census
printed after every geometry rebuild shows the same mesh count, vertices,
indices and bytes from the first line to the last: 4 meshes and 6 085 903
bytes in 67 lines (Fallout 3), 260 meshes and 268 371 177 bytes in 26 lines
(Oblivion). No panic or validation error. On Oblivion `tree_cap_refusals` rose
from 86 to 161: it counts refusals, so a placement over the cap counts again
each time it is spawned again.

- What this shows: repeated stream-out and stream-in does not grow resident
  tree memory.
- What it does not: no census line shows the figures falling, so the path did
  not release a shape and load it again. Release on the last drop is covered
  only by the registry test
  `a_tree_upload_past_the_cap_is_refused_without_closing_the_tier`.

## 5. Ray-tracing boundary

Full trees are ordinary static instances: bark and leaf meshes each get a
static BLAS and a top-level instance per placement, visible to shadow,
indirect-light and reflection rays (TREE-RND-002, -006). Two instances per
tree at the densest default-radius window is about 33 600, well inside the
instance cap.

### 5.1 Material and mask

The `TREE` translation step marks leaf and frond materials with a canonical
**foliage** flag (a [NIFAL](nifal.md) material property, not a game branch).
It selects:

- the foliage visibility layer. Today only decals get
  `VISIBILITY_LAYER_FOLIAGE`, and an alpha-tested `TREE` mesh falls into the
  static-prop layer. Phase 4 must check every ray mask that has to see trees;
- two-sided shading that keeps the bent leaf normals. Today a back face gets
  `N = -N` (`triangle.frag`), which would also turn the outward bend inward.
  For foliage, only the component along the card's face normal is reflected;
  the in-plane bend stays;
- the cutout rules below.

### 5.2 Cutouts

Static BLAS geometry is built opaque. A ray emulates a cutout by taking the
closest hit, testing coverage and tracing again, at most
`MAX_ALPHA_SKIP_LAYERS` (8) times. A crown is many card layers, so exhaustion
is the normal case to design for (TREE-RND-008, -009):

| Ray path | Today when the budget runs out | Required |
|---|---|---|
| Surface shadow (`traceShadowTransmittanceDetailed`) | goes on to the glass pass: **lit** | if the last skipped hit was foliage, return occluded |
| Reflection (`traceClosestCoveredHit`) and water reflection | miss: sky or ambient | if the last skipped hit was foliage, return a foliage hit, not sky |
| Indirect light | each hole spends a path segment; no sky term is added | already not unoccluded; measure the cost |
| Volumetric sun (`sunRayVisibilityAlphaAware`) | blocked | nothing |
| `traceShadowBinary`, caustic shadows, local volumetric lights, interior sun | no cutout at all: a card is solid | conservative for TREE-RND-009 but against TREE-RND-008 for shadow rays. Phase 4 applies the cutout, or asks the owner to narrow RND-008 |
| Window-portal and refraction queries | no coverage test | Phase 4 decides whether foliage is in their masks |

The exhaustion rule keeps light from leaking through a crown at the price of
over-darkening a thin one; the PRD §8.1 test bounds both against an unlimited
reference. If it cannot meet the bound, the alternatives are a larger budget
for foliage hits only, or opacity micromaps (hardware that supports them skips
transparent texels inside the traversal). Neither is chosen here.

The translated renderer must not lower any non-tree ray budget (TREE-RND-005).

## 6. Wind response

All wind comes from the one `WindField` (direction, speed, gust amplitude and
frequency) that ground cover and water read. Two motions are drawn, and ray
tracing treats them differently (TREE-RND-007).

### 6.1 Sway: a shear of the whole instance

Each tree leans by a **horizontal shear about its base**: a vertex at height
*y* above the base moves downwind by *s(t)·y*. It is applied to the placement's
model matrix, and the same matrix goes to the top-level instance, so **the
traced tree is exactly the drawn tree: offset 0**. It also gives
TREE-WIND-001 directly: vertices at *y = 0* do not move, higher ones move
more, downwind, and *s* grows with wind speed. *s(t)* takes its phase from the
placement's stable identity (§4.3), so neighbours differ (TREE-WIND-003).

Consequences Phase 5 must handle:

- the ECS transform cannot express a shear, so it is applied where draw and
  instance matrices are built, and culling bounds are padded by the largest
  lean;
- a sheared instance needs inverse-transpose normals. Ray hits use that path
  only for skinned instances or `INSTANCE_FLAG_NON_UNIFORM_SCALE`; the raster
  path needs the same check;
- motion vectors follow from the previous model matrix, which already exists;
- **temporal history risk:** a changed matrix marks an instance as moved, and
  the lighting history is discarded where the previous occluder moved (at most
  `RESTIR_MAX_MOVED_SURFACES`, 64, are listed). A swaying forest would do this
  every frame. Phase 5 leaves sway below a threshold out of the moved set and
  measures the resulting noise and ghosting.

A shear cannot bend branches separately. Branch flexibility (6002, 6003) and
the first level the wind moves (11002) stay **Decoded**, not applied.

### 6.2 Leaf rock and rustle: vertex motion

Each card rotates about two **card-local axes** through its pivot (**choice**;
PRD §6 row 5): *rock* about the card's face normal, scaled by the record's Rock
Speed, and *rustle* about the card's up axis, scaled by Rustle Speed
(TREE-WIND-002; [Construction Set wiki](https://cs.uesp.net/wiki/Tree), which
defines both against the camera axis). Angles come from tags 21000 and 21001
(**reading**), capped so that no vertex moves farther than the PRD §8.1 limit from
its rest position.

This motion is in the vertex shader only. The BLAS holds the rest pose, so:

- **rays that start on a leaf start from its rest-pose position**, passed down
  as a second world position. A leaf then cannot shadow itself against its own
  undisplaced triangle, whatever the phase;
- the crown's shadows and reflections show the rest pose; the drawn surface is
  within the PRD §8.1 limit of the traced one;
- motion vectors need the previous phase, so the shader needs the previous time
  and the wind values; neither was found in the camera uniform.

**Card data** (**choice**, to confirm in Phase 5): the vertex format does not
grow. The two terrain-splat fields (8 bytes) are zero off terrain and read only
behind the terrain gate; for foliage materials they carry the card's face
normal and the vertex's offset from the pivot, which the motion and the
two-sided shading of §5.1 both need. Adding it means the usual shader-struct
sync.

**Self-shadow test** (TREE-RND-007): render one synthetic crown with a fixed
sun at rest, then at several rustle phases at the largest amplitude. The sun
visibility of foliage pixels must match the rest-pose result within the PRD §8.1
limit.

## 7. The LOD chain

| Tier | Content | In the ray-traced scene |
|---|---|---|
| **Full** | all generated geometry | bark and leaf instances |
| **Reduced** (TREE-LOD-003) | the same generator at a lower detail level: the highest branch level's tubes dropped, fewer sides per ring, half the leaf cards scaled up to hold the crown's area (**choice**) | its own two meshes |
| **Far** (TREE-LOD-001) | the reference billboard on a yaw-facing quad, sized from the placing record under the TREE-VER-003 framing; the placeholder if no billboard resolves | as the billboard does today |
| **Distant ring** | outside full-detail cells | owned by the Distant LOD PRD |

Reduced geometry is generated with the full variant from the same seed, so the
two agree in shape. The full and reduced distances are settings (TREE-LOD-004),
measured at the default full-detail radius (TREE-LOD-006).

**Transitions** (TREE-LOD-002) are new work, since no static screen-door fade
exists. In a band around each distance the two tiers draw with complementary
per-pixel dither patterns, and the top-level structure holds **exactly one** of
them, switching at the band's middle: nothing is drawn or traced twice, and
nothing disappears. Where the far tier meets the distant ring, height, width and
base must agree within the PRD §8.1 limit (TREE-LOD-005); on Oblivion the ring draws
crossed cards from a 128-texel atlas tile per species.

## 8. The generator

Determinism first (TREE-GEN-001): every random value comes from a fixed
generator (SplitMix64, **choice**) in a **stream keyed by the branch's path**:
variant seed, then the index at each level. Adding or reordering work at one
branch therefore cannot reshuffle another, one thread and many give the same
bytes, and no hash-map iteration order is used.

Untrusted input (TREE-GEN-012): a non-finite value is rejected, a negative child
count means none, every size is checked against the PRD §8.1 variant budget
before anything of that size is allocated, and every vertex is checked finite.
Passing a budget ends as **Fallback** naming it (TREE-GEN-020); bark that would
pass the vertex or triangle budget is first drawn leaner (§8.4).

### 8.1 Definition structure (corpus)

- The level count (1014) is `L` = 3, 4 or 5 in vanilla files. Blocks 0 …
  `L−2` are branch levels, trunk first; block `L−1` is the **leaf block**.
- Each block holds 6000–6017 once, between tags 1016 and 1017.
- Tags 6010–6012 (first generation point, last, frequency) are stored **one
  block early**: block *k−1* holds them for level *k*, and block `L−2` holds the
  leaves'.
- Curves parse as `BezierSpline a b c { n, n × 5 values }`: point *x* runs from
  0 to 1, the third and fourth values form a unit vector, the fifth and `c` are
  never negative.

### 8.2 Curve readings (all **reading**, #7460)

| Item | Reading | Rival to test |
|---|---|---|
| Header `a b c` | value = `a + (b − a)·y(x) ± c·u`, `u` uniform in −1…1 | `a` base and `b` scale; `c` as a share of the value |
| Point values | position `x`, value `y`, tangent direction, handle length of a cubic Bézier | piecewise linear through `(x, y)` |
| `x` for a branch's length, radius, start angle, gravity, disturbance | where the branch leaves its parent, remapped from the generation range to 0…1 | position along the whole parent |
| `x` for the profile curves 6003, 6006, 6017 | position along the branch itself | — |
| Length and radius units | fractions of the size, tag 2006 (with 2007 as its spread) | absolute units |

All these rivals but the profile one have been run on the tuning set (§8.7).

### 8.3 Settings the generator reads

| Part | Tags (block of level *k* unless stated) | Reading |
|---|---|---|
| Size | 2006, 2007 | model height scale; the world height is that times the length curves times a world scale of 10, fitted on the tuning set (**choice**, §8.7, #7459) |
| Children | 6010, 6011, 6012 of block *k−1* | where along each parent level-*k* branches start and end, and how many |
| Shape | 6004 length, 6005 radius, 6006 radius profile, 6007 start angle (degrees), 6001 gravity with profile 6017, 6000 disturbance | §8.4 |
| Mesh | 6008, 6009 | ring vertices, rings per branch |
| Bark | 6013–6016, 15002, 15003 | U and V tiling, absolute flags, random V offset, twist |
| Flare (trunk) | 16003–16013 | radial lobes on the trunk base (TREE-GEN-003) |
| Leaves | leaf block 6004; per leaf map 4004, 4005, 4002; `CNAM` | placement distance; pivot; card width and height (proportion **corpus**, scale a reading); orientation spread |
| Fronds | 13002–13006, 14004–14008 | Phase 3; no vanilla source (§4.2) |

**The unit of 6012 is open, and one reading is already doubtful.** Read as a
count per parent branch, 104 of the 151 definitions would ask for more than
100 000 leaves (median product 720 000; counted 2026-11-28 by a script that is
not checked in). The candidate is a **total for the
level**, shared among parents by their length; the leaf slot's values then run
0 to 1 500 with a median of 200. A count per unit of parent length is the rival
(**reading**). Neither rival could be judged on the tuning set (§8.7).

### 8.4 Pipeline

1. **Trunk.** One branch from the origin, starting straight up. Its spine takes
   `6009` steps. At each step the heading turns by gravity (toward world up for
   a positive value; rival: downward), scaled by the gravity profile at that
   point, and by disturbance as a random turn. Both need a global angle scale,
   a listed choice. A ring of `6008` vertices is swept along the spine with
   radius = radius curve × radius profile.
2. **Each further branch level.** For each child: an attachment point in the
   parent's generation range; an azimuth from a golden-angle sequence plus
   jitter (**choice**); a start angle from the parent's tangent; then the same
   sweep. A child's base radius is clamped to the parent's radius there
   (**choice**).
3. **Leaf cards.** Sites on every branch above the trunk that has none of its
   own (**choice**, made by eye, §8.7), within the leaf generation range,
   offset by the placement distance. Each card picks one leaf map
   uniformly (**choice**), takes that map's quad, proportion and pivot, faces
   away from its branch with a random tilt between `CNAM`'s minimum and maximum
   leaf angles, and **keeps that orientation** (TREE-GEN-013). One card per
   site (**choice**).
4. **Leaf normals** (TREE-GEN-007, the angle rule PRD Phase 0 asks for;
   **choice**): each corner's normal is `normalize(n + C·r̂)`, where `n` is the
   card's face normal, `r̂` the unit vector in the card's plane from its centre
   to the corner, and `C` the record's Leaf Curvature. Each normal then leans
   `atan(C)` from `n`: 0 at `C = 0`, rising with `C`, always below 90°.
   Vanilla values 2.0 and 2.5 give 63° and 68°. This follows the
   [Construction Set wiki](https://cs.uesp.net/wiki/Tree), which says the four
   normals are "multiplied outward" by the value; the formula is ours.
5. **Ground and axis.** The trunk base ring is centred on the origin at height
   zero (TREE-VER-014, -015).

### 8.5 Decoded and not applied

| Tags | Why |
|---|---|
| 2001, 2003, 9000s | the original's detail levels; ours come from §7 |
| 3000–3002, 4000 | blossom placement; no blossom texture source is established |
| 3007, 3008 | leaf collision culling; changes card count only |
| 3009, 3010, and `CNAM` dimming | ray-traced occlusion darkens instead (PRD §6 row 3) |
| `CNAM` Shadow Radius | canopy shadow effect not drawn (PRD §6 row 6) |
| 6002, 6003, 11002, 22000 | per-branch wind bending; sway is a shear (§6.1) |
| 8000s | the original's lighting materials; materials come from NIFAL |
| 10003, 18005, 20002–20005 | billboard, self-shadow and composite textures |
| 12002, 12003 | collision primitives; use open (#7463) |
| 16002 | segment packing along a spine |

**Not yet interpretable** (no lead, or no reading we can act on): 2002,
3003–3006, 4001, 4006, 4007, 5000–5006, 14003, 18002–18004, 19002, 20003,
20004. Mod definitions with tags the walker does not know end as Partial or
Fallback naming the tag (TREE-DEC-010).

### 8.6 The generator as built (Phase 2, `byroredux-spt` `generate`)

Steps 1 to 5 exist, with the library boundary of §4.1, the texture rules of
§4.2 and the outcomes. Fronds, the detail level and §4.5 do not; the engine route
of §4.3 and §4.4 exists behind the preview setting (**as built**, below). These are the points
§8.2–§8.4 left open; each is a **reading** or a **choice**. Of these, the
world scale was fitted to reference billboards, the gravity angle was fitted
and later kept by the owner, and which branches carry leaves was chosen by eye
against three of them (§8.7):

| Point | As built |
|---|---|
| Trunk curves | read at position 0 (**choice**: it has no parent) |
| Child positions | one per equal part of the generation range, placed at random within it (**choice**) |
| Child count | 6012 as the level's total, shared among parents by length: each takes its exact share rounded down; the rest are spread along the row of parents, one per equal stretch, each to the parent in its stretch whose direction over the ground best offsets the children already given (**choice**, §8.7) |
| Gravity | a value of 1 turns a branch 45° over its length, toward up, never past it (fitted, then kept by the owner, §8.7) |
| Disturbance | each step turns toward a random side by the value in degrees ÷ √turns; its spread is drawn per step |
| First segment | keeps the start direction; gravity and disturbance act after it |
| Azimuth | golden angle per child from a random start on each parent, ±20° |
| World scale | 1 unit of size is 10 world units (fitted, §8.7) |
| Tubes | at least 3 sides and 1 segment; the file's sides and segments, both ends closed, unless the budgets say otherwise (below) |
| Bark coordinates | absolute tiling is repeats over the branch, otherwise repeats per unit of size; twist (15003) shifts U along the branch; 15002 shifts V at random |
| Flare | 16003 lobes spaced evenly (less balance lets them drift), each fading with angle and height by its two exponents; 16013 picks their random draws; more than 32 is rejected |
| Budgets | checked before allocation against PRD §8.1. Leaf cards are placed first. Where the bark does not fit what they leave, its mesh alone is thinned, a step at a time until it fits: the end caps above the trunk, then ring sides (halved) and segments (one fewer) of the deepest level down to 3 and 1, then each level toward the trunk, the trunk last (**choice**). Branches and leaves stay where they grew, and a variant that fits is untouched. Over the branch or leaf-card budget, over four spine joints per vertex of the limit, or over vertices or triangles with the leanest mesh, the variant is a Fallback naming the budget |
| Leaf count and sites | the leaf level's 6012 as a total, shared like children among the branches above the trunk that have none of their own (by eye, §8.7; with no level above the trunk, on the trunk); one card per site, turned by the golden angle round its branch |
| Leaf distance | the leaf block's 6004 curve, a fraction of size, outward from the branch |
| Card size | 4005 as fractions of size. On the white pine and the dead tree, 4006 equals 4005 × size for every leaf map (**corpus**, those two files); on the white oak and the shrub some maps differ. 4006 is not read |
| Card region | quad *i* of 10002 with V counted up from the bottom of the image, so the engine's V is 1 − V (**reading**: only so do the white pine's half-width quads fall on its half-width sprays) |
| Card origin | 4004's first two numbers, as fractions from the card's left and bottom (**reading**: so the shrub's sheet is attached where its stems meet) |
| Card tilt | the card's up leans from along the branch to straight out by a random angle in `CNAM`'s range, and its face points away from the branch (**choice**) |
| Card spin | 4002 as a share of a half turn either way about the card's up (**choice**) |
| No `CNAM` | curvature 2.5 and angles 5° to 85°, xEdit's TES4 defaults (**choice**) |
| What calls for a part | foliage: a leaf count above zero; fronds: tag 13007 (both leads). Without a texture source the part is left out and named (TREE-GEN-031) |
| Frond maps | looked for under `trees\leaves\` then `trees\branches\` (**choice**: no source says where they are) |

**As built in the engine (TREE Phase 2, piece 5).** `render.tree_geometry_preview`
(off by default, TREE-GEN-027) turns the route on; with it off every `.spt`
placement draws the placeholder as before.

| Point | As built |
|---|---|
| Seed per placement | `placement_seed`: SplitMix64's finaliser over the plugin identity and the plugin-local ID, modulo the record's distinct seeds (**choice**: no source assigns them) |
| Cache key | `spt_geometry_cache_key`: the placeholder's key plus `\|seed=<hex>` (`main` when the record authors none) |
| Foliage texture | the `TREE` record's `ICON`; the loose route takes `--tree-icon <name>` because a loose file has no record |
| Fallback | the placeholder import (TREE-GEN-010); the reason is logged |
| Collider | none (TREE-COL-003): the model is marked classic-dialect so no architecture stand-in is synthesized |
| Sway | none; Phase 4 (#7462) |
| No refused upload | the tree tier and the props' bound of §4.5 (TREE-GEN-032) |
| Resident bytes cap | §4.5 (TREE-GEN-024) |
| Return to baseline | §4.5, no growth over a soak (TREE-GEN-025) |

The constants are in `readings.rs` (`Choices`), and the parameters read, with
where each name came from, in `params.rs`, which the
[coverage report](../../crates/spt/docs/coverage.md) lists (TREE-DEC-002, -012).

### 8.7 How the defaults were chosen (#7459, #7460)

`spt_compare --readings` (`recon/fit.rs`) runs every rival over the 84 distinct
tuning-set models that are not exempt, and writes
[readings.md](../../crates/spt/docs/readings.md), with every figure below. The
measure is the spread distance from each model's own reference. Each set of
choices is fitted its own world scale. A rival passes only if it is closer by
more than twice the standard error across species groups, without growing fewer
models or bringing fewer within the height limit; that rule preceded the first
run. The step from one adoption to the next did not: after the first round was
seen, it was set to adopt only the clearest rival that passes and to try all of
them again.

**Outcome (2026-11-29, last re-run 2026-12-07, after over-budget bark was first
drawn leaner, §8.4, so that 83 of the 84 models grow in place of 63).** Until twigs were shared as
below, the search moved one constant: the gravity angle, from 90° to 45°. That
step was small, 0.014 on a distance of 0.29, and with 16 rivals a round at this
margin, one pass by chance would not be surprising. The world scale, 10, was the
fitted 9.97 to the nearest whole number; over the 83 the fit is 10.21.

**Chosen by eye, not by the search (2026-12-07).** Every branch above the trunk
with none of its own carries leaves, in place of the last branch level only;
the owner chose it from the white pine, white oak and shrub sheets. The search
starts from it, measures the other two rules and never adopts them.

**Kept by the owner, not by the search (2026-12-07).** Re-run with the new
sharing from 90°, the search adopted a disturbance of 2° first and ended at 90°
and 2°: a distance of 0.283, 48 of 63 models within the height limit and 416 of
504 seeds within the ground limit, against 0.285, 47 and 432 at 45° and 1°
(that run is not checked in; its ground counts are under the earlier limit,
which also held foliage to the depth limit, §12). The owner kept 45° and 1° on
those figures, without sheets of the other pair. The search now starts from 45°, measures the
rivals of both angles and never adopts them; a disturbance of 2° passes.

| Reading (§8.2) | Rivals | Result on the tuning set |
|---|---|---|
| Curve header `a b` | base and scale | **far worse**; the reading in use is strongly preferred |
| Curve header `c` | a share of the value | worse |
| Curve points | straight lines | worse |
| Where a child's curves are read | along the whole parent | worse |
| 6012 counts | per parent; per parent length | they grow only 6 and 42 of the 84 models: per parent is not decided; per parent length is closer but grows fewer |
| Positive gravity | turns down | closer, but fewer models are within the height limit |
| Leaf block 6004 | not applied | worse, narrowly |
| Branches carrying leaves (§8.4 step 3, added 2026-12-07) | the last branch level; every branch above the trunk | neither is decided |
| Length unit | lengths of their own | the same shapes at other sizes, so judged by height alone: one constant brings 6 of 83 within the limit, against 60 |

**World height.** No outside source read says how the original sizes a tree
(the Construction Set wiki says only that `BNAM` is in units and shapes tree
billboards). What supports size × length curves × 10 is the fit: one constant
puts the generated height within 15 % of the target for 60 of the 83 models
that grow, against 17 for the size setting alone, and within 15 % of `BNAM`'s
height, which no image enters, for 46 against 16. Its limits: it rests on our
unverified curve readings; 1 of the 84 models is over a budget and is not in
it; only 8 of the 83 are Fallout models; and nothing was observed in the
original. #7459 and TREE-GEN-008's provisional target are unchanged by this.

**What stays open.** No name becomes Consumed: this chooses, and the
TREE-VER-010 test that would verify one runs on held-out species, is not built
and has not been run. No rival was tried for what the leaf block's generation
range (6010, 6011) means, or for the profile curves' position.

**Seen on the four Phase 2 sheets, not fitted for.** The white pine has 175
side branches and 50 twigs by its counts. With leaves on the last level only, as
first built, just the twigs carried them, so under the total reading 125 side
branches were bare. Which branches got a twig also leaned to one side: the mean
direction of the branches clothed that way had a length of 0.23 to 0.30 over its
four variants, where 50 random directions would typically give about 0.12 and an
even spread 0 (a temporary probe, not checked in). Both the count reading and
the sharing choice were behind it. The leaf rule chosen by eye (above) clothes
the branches without twigs; the measure does not prefer it.

**Twig sharing (2026-12-07).** Leftover children now go to the parent whose
direction offsets those already given (§8.6), which brings that mean direction
to 0.00 to 0.02 on the white pine. It is a choice made for balance, and the
measure does not favour it: at the same angles it moved from a distance of 0.280,
48 models within the height limit and 443 seeds within the ground limit to
0.285, 47 and 432 (ground counts under the earlier limit, §12). No search rival
covers how children are shared.

## 9. What each parameter must change (TREE-GEN-002)

On a synthetic definition, changing one setting must move the named property of
level *k* in the stated direction and leave **every level below *k*
byte-identical**. The last column names the block edited.

| Setting | Property of level *k* | As the setting rises | Block edited |
|---|---|---|---|
| Branch count (6012) | number of level-*k* branches | more | *k−1* |
| Placement, first (6010) | lowest attachment position along a parent | higher | *k−1* |
| Placement, last (6011) | highest attachment position | higher | *k−1* |
| Length (6004 header `a`, `b`) | mean branch length | longer | *k* |
| Radius (6005 `a`, `b`) | mean base radius | thicker | *k* |
| Taper (6006 value at the tip) | tip radius ÷ base radius | rises | *k* |
| Start angle (6007) | mean angle between a child's first segment and its parent | wider | *k* |
| Gravity (6001) | mean change in elevation from base to tip | rises | *k* |
| Disturbance (6000) | mean turn per segment left after gravity's turn | larger | *k* |
| Ring resolution (6008) | vertices per ring | more | *k* |
| Length resolution (6009) | rings per branch | more | *k* |

**The storage offset is what the second clause tests.** Count and placement for
level *k* are edited in block *k−1*, whose own level must not change. A
generator that read each level's own block would change level *k−1* and fail.
For the trunk (*k = 0*), count, placement and start angle do not apply: there is
one trunk. Directions are properties of **our** generator; for gravity and
disturbance the direction is also a reading, and Phase 2's fit test may reverse
it, which changes this table by a recorded row.

## 10. Open questions

1. ~~Are `19985` / `19989` geometry-section tags?~~ **Answered (#3808):** no
   (§3).
2. ~~What is the per-vertex layout?~~ **Moot:** no vertices are stored.
3. ~~Do texture counts match geometry blocks?~~ **Moot.**
4. **World height** — which of the definition's size, `BNAM`, `OBND` or `MODB`
   fixes it (#7459, Phase 3). **Declared gap:** no external source or original
   game observation settles which size fixes world height. The height check
   uses the PRD's provisional target — framing height (the record's `OBND`
   height where it has one, else `BNAM` height) multiplied by the share of the
   reference billboard's height from the ground to its highest opaque pixel —
   and the generator never sees it: the generator scales from the definition's
   size times the length curves times a world scale of 10, fitted on the
   tuning set (§8.7).
5. **Curves and reused leaf slots** (#7460, Phase 3), including the unit of
   6012 above: the rivals tried are in §8.7, and no name is verified.
6. **Fronds and per-placement seeds** (#7461, Phase 3).
7. **How the original lights moving trees** (#7462, Phase 4).
8. **Collision** (#7463, Phase 5; [PHYSAL §8](physal.md#8-trees)).
9. **Ray rules under load:** whether the §5.2 exhaustion rule meets its bound,
   and what the §6.1 history exemption costs in noise.

## 11. Resemblance tool and metrics

Headless, CPU-only and deterministic: it rasterises the generated meshes
orthographically, discarding texels below alpha 0.5 (**choice**; it needs no
GPU, so synthetic tests run in CI, TREE-VER-001, -004). The measures are those
of `crates/spt/src/recon/silhouette.rs`, so the census that calibrated them and
the tool share one definition.

**Framing** (TREE-VER-003): the ground on the canvas's bottom edge and the
trunk axis at its horizontal centre (**corpus**: ground on the bottom edge in
156 of 157 reference images; for narrow trunks the base, not the outline,
centres, 128 of 137 within 0.02). The canvas is square, and its side in world
units comes from record data only: `OBND` height where present, else `BNAM`
height. It is never fitted to the reference's opaque area.

**Per-tree checks**, per variant:

| Check | Definition |
|---|---|
| Height (TREE-GEN-008) | relative difference between the generated height and the target height |
| Ground (TREE-VER-014 and 029) | heights of the lowest vertex and of the lowest bark vertex ÷ tree height |
| Trunk axis (TREE-VER-015) | horizontal distance of the base ring's centre from the origin ÷ tree height |
| Cover from every side (TREE-VER-007) | smallest ÷ largest opaque cover over the azimuths |
| Textures (TREE-VER-008) | bark and every built component are textured |

**Spread** (the recognition measure). Cut the canvas into `B` height bands and
`2B` columns and take each cell's opaque share. The vector is the mean share per
height band, followed by the mean per distance band from the trunk axis, both
sides folded: `2B` numbers. Distance = Σ|a − b| ÷ Σ(a + b). A model's generated
spread is the mean over every scoring seed and azimuth.

**Recognition score** (TREE-VER-019): rank each model's own reference among all
references not exempt, exact definition-and-image copies counted once. Report
the rank, the best rank of the same species group, chance, the median and the
share in the top five. **Self-recognition** (TREE-VER-020) runs first, before
any reference is read: each model's scoring spread against one tree of every
model, grown from a seed outside the scoring set.

**Outline measures** (profile, height, width, crown base, cover) are reported,
never pass rules ([billboard census](../../crates/spt/docs/billboard-census.md)).

**Outputs:** per-tree results and ranks as a report; one review sheet per model
(the reference beside every variant, in the reference framing and two further
azimuths, TREE-VER-016); a record of every held-out computation with the
generator version (TREE-VER-022, -023). The owner's verdicts live in a
checked-in file with a SHA-256 of the judged full-detail positions, texture
coordinates, indices and texture paths (TREE-VER-017, -018). A second checked-in
tool writes the original-tree manifest (TREE-VER-024).

**As built** (Phase 2, `recon/compare.rs` and `recon/raster.rs`, command
`examples/spt_compare.rs`; its report is
[comparison.md](../../crates/spt/docs/comparison.md)). The checks, outline
measures, ranks and sheets exist, as does the comparison of readings (§8.7).
Self-recognition, the held-out record, the verdicts file and the manifest do
not, so the tool generates and scores
**tuning-set models only**; held-out reference images stand among a ranking's
candidates. These are the points the definitions above left open, each a
**choice**:

| Point | As built |
|---|---|
| Drawing | orthographic, 512 pixels square; a pixel is covered when its centre is; both faces; bark solid, leaf cards cut out; the largest mip at the nearest texel |
| Tree height | from the ground to the highest drawn pixel, as the reference's is read, so a card's clear corner does not count; it divides the ground and axis checks |
| Height, cover from every side | taken in a square fitted to the whole tree, so neither depends on the frame or loses what overflows it |
| Frame | `BNAM` also when `OBND` gives no height |
| Non-square reference | the one 256 × 512 image is compared in its own fractions of width and height |
| A variant with no geometry | not judged, and does not pass |
| Ties in a rank | count against the model |
| The record a model is ranked with | its first by editor ID, in the first game that has the definition-and-image pair; no rank if a scoring seed has no geometry |
| Review sheet | per game and model: the reference, the framed views at 0°, 45° and 90°, then the whole tree at 0° at its own scale; PNG with an HTML page of results. The sheets hold game images and are not checked in |

## 12. Basis for the limits (TREE-VER-006)

The values are in [PRD §8.1](../prd/speedtree-geometry.md#81-limits-tree-ver-006),
the one place they are written. The owner approved them on 2026-11-28 (PRD
revision 17, recorded as 18), and a change needs another approved revision. This
section says what each rests on. "Choice" means nothing but
judgement. No generated tree exists, so no limit has been tested.

### Per-tree checks

| Limit | Basis |
|---|---|
| Height error | the original's own pairs differ in height by 0.08 (season forms, 90th percentile) to 0.28 (near-twins, which differ in seed) |
| Ground, depth | choice; a flared base may dip. Wood only (below) |
| Ground, floating | choice |
| Trunk axis | 128 of 137 narrow-trunked references centre within 0.02 of the canvas |
| Cover ratio | choice; the originals show one azimuth only |

**Why foliage is outside the depth limit (PRD revision 23, approved 2026-12-07).** Measured
2026-12-07 with temporary probes, not checked in, on the tuning set only.

- On the wasteland shrub only leaf cards go under: its lowest wood is 0.3 units
  below the ground, its lowest card 23 % of its height.
- Its cards are 45 to 55 units across on a shrub 94 high, as stored (§8.6), and
  attach 22 % to 33 % of the way up. With every card upright the lowest would
  still reach 13.5 % under.
- The shrub's reference billboard is cut off at its bottom edge, where the
  framing puts the ground (TREE-VER-003): scaled to 384 pixels, its top row is
  4 pixels wide and its bottom row 48. The image cannot show how far it went.
- Over the 63 models that grow, 8 scoring seeds each: the earlier rule passes
  432 of 504 seeds, all 72 failures for depth and none for floating. With the
  depth limit on wood alone 501 pass; the other 3 have wood up to 5.9 % under.

### Recognition and fit

| Limit | Basis |
|---|---|
| Spread bands `B` | on the original's pairs, 8 and 12 bands rank near-twins best (median 9) |
| Azimuths | choice |
| Scoring seeds | choice; fixed so no seed is picked after seeing a score |
| Self-recognition seed | outside the scoring set |
| Floor | chance is about 3 % with some 140 candidates; the original's own near-twins rank their partner in the top five 44–50 % of the time (9 pairs, one hard family) |
| Fraction | choice |
| Fit test (TREE-VER-010) | choice |

### Budgets

| Limit | Basis |
|---|---|
| Full variant | choice; Phase 2 reports real sizes |
| Recursion | vanilla definitions have 3 to 5 (**corpus**); the margin is for mods |
| Reduced variant | choice |
| Resident tree geometry (TREE-GEN-024) | choice: about a fifth of the shared pool. **It exceeds the measured free room at the New Vegas fixture** (353 843 vertices, [baseline](#baseline-measured-2026-11-28)). 249 Oblivion shapes at full size would need about 4 M vertices, so only trees near enough to draw geometry hold it. A cap cannot protect other meshes by itself (§4.5), hence TREE-GEN-032 |
| Default full distance | at most 586 trees at the densest cell centre of the three games |
| Default reduced distance | at most 1 976 trees |
| Frame cost (TREE-G-004) | **target**. The [baseline](#baseline-measured-2026-11-28) gives no usable GPU figure, and CPU timers moved more than the limit between two runs, hence TREE-VER-026 to 028 |
| Generation time | **target** |
| Added load (TREE-GEN-026) | **target**, as PRD §9 allows |

The full and reduced distances are setting defaults, not pass limits.

### Rendering, wind and collision tests

| Limit | Basis |
|---|---|
| Cutout exhaustion (TREE-RND-009) | choice |
| Sway traced offset (TREE-RND-007) | §6.1 by construction; the test checks it |
| Leaf motion limit | choice, about 11 cm |
| Leaf self-shadow test | choice |
| Base-ring displacement (TREE-WIND-001) | exact up to rounding |
| Neighbour phase (TREE-WIND-003) | choice |
| Far-to-ring handoff (TREE-LOD-005) | choice |
| Collider cut-off (TREE-COL-004) | choice, pending #7463 |

### Baseline, measured 2026-11-28

Engine built from `a8ee65d44` (release), with placeholder trees only. Each run:
RTX 4070 Ti under a virtual X server, 1280×720, FSR Quality, ray tier pinned
at 3, radius 12, static camera, `--bench-mode renderer-static`, 600 frames. The
camera stood at the cell with the most placements in a 3×3 block. The runner is
a session script and is **not checked in**.

| | Oblivion | Fallout 3 | New Vegas |
|---|---|---|---|
| World and cell | `tamriel` −8,6 | `wasteland` −4,9 | `wastelandnv` 2,7 |
| Camera position (engine Y-up) | −30720, 3764, −26624 | −14336, 12496, −38912 | 10240, 6744, −30720 |
| Camera forward | −0.383, 0, −0.924 | 0.924, 0, −0.383 | −0.924, 0, −0.383 |
| Placeholder trees resident | 14 863 | 10 938 | 6 434 |
| TLAS instances | 91 670 | 104 127 | 59 592 |
| Pool vertices (cap 7 000 000) | 2 173 172 | 4 876 702 | 6 203 942 |
| Pool indices (cap 28 000 000) | 8 889 303 | 15 186 468 | 18 699 432 |
| BLAS bytes, static / total (MB) | 59 / 96 | 88 / 192 | 106 / 225 |

- **Free room for trees.** Trees upload in the pool's lowest tier, which cannot
  use what terrain and actors still hold in reserve. At the New Vegas fixture
  the geometry census (`BYROREDUX_GEOMETRY_CENSUS=1`) puts that tier's ceiling
  at 6 557 785 vertices, so **353 843 are free** (indices: 8 364 743). The
  census was not run on the other two games, whose free vertices are at most
  7 000 000 less the pool figure above.
- **What runs out.** No run had an upload refused. A refused upload is not
  retried until its cell reloads
  ([`exterior_pool_reserve`](../../byroredux/src/streaming_helpers.rs) and
  `GeometryAdmissionClass`), so tree geometry that overfills the tier can take
  other props with it.
- **Fallout needs few shapes.** The record and seed survey (§4.3) found at most
  5 pairs in any 25×25 window in Fallout 3 and 7 in New Vegas. Seven shapes at
  the full and reduced vertex limits come to 140 000 vertices, which fits.
  Oblivion reaches 249 pairs. Mod content can exceed any of these.
- **GPU time is not comparable on this setup.** The frame is CPU-limited, and
  the GPU lowers its clocks between frames. Two identical Fallout 3 runs gave
  pass totals of 47.0 and 19.4 ms, leaving out the five timers that run inside
  another pass. Clocks were sampled in the second and in two
  later runs (Oblivion, and a New Vegas census run), over loading and benchmark
  together: the Fallout 3 repeat was mostly in P5 with memory at 810 MHz, and
  the other two were mostly in P0 but not always. A 4.0 ms difference cannot be
  judged until the clocks are held fixed.
- **CPU time varies by more than the 1.0 ms limit.** Between those two runs,
  four per-frame CPU timers (systems, render-data build, instance upload, TLAS)
  each moved by 0.5 to 0.7 ms, 2.4 ms together. A 1.0 ms limit needs repeated
  runs and a stated statistic. A build elsewhere on the machine may have
  overlapped the end of the second run.
- **Not measured:** generation time and added load time.

### With generated trees, measured 2026-12-05

The same three poses and settings, built from the piece-5 commits with the
tree tier, preview on (`render.tree_geometry_preview`). Upload refusals and
tree refusals were zero in every run, and no tree fell back for want of room.

| | Oblivion | Fallout 3 | New Vegas |
|---|---|---|---|
| Pool vertices, preview off → on | 2 173 172 → 3 045 253 | 4 876 702 → 4 895 522 | 6 203 981 → 6 213 015 |
| Pool indices, preview off → on | 8 889 303 → 12 303 909 | 15 186 468 → 15 254 304 | 18 699 576 → 18 733 332 |
| TLAS instances, off → on | 91 670 → 105 833 | 104 127 → 115 065 | 59 592 → 66 032 |
| Prop use against the props' bound (vertices) | 751 217 / 751 875 | 3 473 377 / 4 580 000 | 4 579 831 / 4 580 000 |
| Variants that fell back to the placeholder | 11, each over the 20 000-triangle budget (shrubs and one yew seed) | 0 | 0 |

- **What it looks like.** Trunks and branches draw with bark; the foliage is
  sparse next to the placeholder billboards (Oblivion's redwoods read as bare
  trees). That is the generator's leaf placement, not the engine route.
- **The loose route** grows a definition from `--tree` with `--tree-icon`
  (grey poplar: 6 811 bark vertices, 800 leaf-card vertices).
- GPU time is not compared, for the clock reason above.

## 13. Phases

The [PRD §9](../prd/speedtree-geometry.md#9-delivery-sequence) owns the phase
list. This document's parts land as: §3 and §8.1 in Phase 1 (decoding); §4, §8,
§9 and §11 with four species in Phase 2; foliage for every model in Phase 3; §5
and §7 in Phase 4; §6 and collision in Phase 5.

**Out of scope:** the distant ring, ground cover, tree damage or felling, a
SpeedTree runtime or SDK, and a branch-for-branch match with the original.
