# Cell-Placed Skinned Statics — Product Requirements

**Status**: SHIPPED (2026-12-31). Revision 9 records #7737 answered by a translated
executable source. Revision 8 records #7738 closed with its gap declared.
Revision 7 corrects what §3, CSS-NG-002 and §6
say an undriven skin draws. Revision 6 records that every phase exit is met.
Revision 5 files the open verify items and the phase
issues. Revision 4 folds in the Phase 0 census:
Q5 is met and Starfield drops out of scope. Revision 3 records the owner's approval:
Q1–Q6 decided as recommended. Revision 2 folds in review round 1 on the
first draft, which was written from #7536 at the owner's request for a PRD
before implementation. Statements about how an original engine or format behaves
cite external sources; a claim that could not be verified is marked
**Phase 0: verify** instead of being stated as fact.

**Tracking**: #7536 (parent). Phases: #7741 (1), #7742 (2). Phase 0 ran under
#7536; its open verify item is #7739 (#7737 and #7740 are answered; #7738 is closed with
its gap declared).

**Scope**: cell-placed references whose model carries skinned geometry. The
promise is that such a placement deforms when the engine moves its bones,
through the same skin translation NPCs already use, and renders exactly as
today when nothing moves them. In scope: the census of that content, node
entities for the bones of in-scope placements, the shared `SkinnedMesh`
binding, GPU morph slots for the meshes it binds, the rigid fallback and its
report. Out of scope: NPC and creature spawns (they already bind), bones
moved by physics (Q4), skinning maths, bind-inverse semantics and the
bone-palette layout ([Bone-Palette Packing](bone-palette-packing.md)), and
Starfield's recovery of absent bone names (#3549).

**Related**: this document states the *promise*; the designs below own the
*how*. Every mechanism promised here has an owner in this table, or Phase 0
writes the missing design.

| Mechanism | Owning design |
|---|---|
| `ImportedSkin` and its translation to `SkinnedMesh` | [NIFAL — NIF Abstraction Layer](../engine/nifal.md) (Skinning) |
| The cell spawn of a placed model | [Asset Pipeline § 15. Spawn the renderable entity](../engine/asset-pipeline.md#15-spawn-the-renderable-entity) |
| Node entities of a placed model (M47.2) | [Scripting § Animation graphs of placed objects](../engine/scripting.md#animation-graphs-of-placed-objects-m472) |
| Placement animation players, channel target resolution | [Animation § Player and state](../engine/animation.md#player-and-state) |
| Skin slots, bone palette, morph slots | [Vulkan Renderer § GPU skinning](../engine/renderer.md#gpu-skinning) |
| Skin telemetry | [Debug CLI § skin.coverage](../engine/debug-cli.md#skincoverage--skinned-blas-refit-coverage-m293-closure) |
| Havok bodies and constraints (excluded driver) | [PHYSAL](../engine/physal.md) |
| The census and the site inventory | [Cell-placed skinned content — census](../engine/cell-skinned-census.md) |

Normative terms **MUST**, **SHOULD** and **MAY** have their RFC 2119
meanings, as in the related designs. Requirement IDs use the `CSS-` prefix.

---

## 1. Product thesis

A NIF placed by a cell can carry skinned geometry: a mesh bound by an
`NiSkinInstance` or `BSSkin::Instance` to bones that are NiNodes of the same
file. The engine reads that skin on every load path, but only the loose-NIF
and NPC path turns it into a `SkinnedMesh`. The cell loader spawns the mesh
rigid, so whatever moves its bones in the source content is lost and the mesh
holds its bind pose (#7536; history in #2440). Which vanilla content this is,
and what moves its bones in each game, had not been counted when this was
written: the content named in [NIFAL § Skinning](../engine/nifal.md) (Skyrim and
Fallout 4 banners, chains, hanging statics) was the repository's own claim.
Phase 0's census counts it
([findings](../engine/cell-skinned-census.md#4-findings-against-the-prds-premises)).

The owner chose on 2026-12-01 to write this PRD before any implementation
work, because the fix changes the shape of the cell spawn (§3) and its
benefit depends on what drives the bones, which a binding alone does not
supply.

The feature is for placed props that move by their skeleton: the content the
census finds in the sequence-driven and graph-driven classes of §3.

**Corollary: a cell-placed skinned mesh is bound through the same
`ImportedSkin` → `SkinnedMesh` translation the loose-NIF path uses, and only
where something in the engine moves its bones; at rest it renders as it does
today wherever the model's node rest pose matches its skin's bind pose (Q6
settles the models where it does not).** The engine will not add a second binding routine for the cell
path, will not simulate Havok cloth or any other physics driver it cannot
read (proprietary dependencies are parsed, never linked), will not change
skinning maths, bind-inverse semantics or `MAX_BONES_PER_MESH`, and will not
give a skin slot to a mesh whose bones nothing moves.

---

## 2. Terminology

| Term | Meaning |
|---|---|
| **Skinned placement** | A reference placed by a cell (directly or as an `SCOL` / `PKIN` child) whose model has at least one mesh with an `ImportedMesh.skin`. Actor bases are excluded (§3) |
| **Bone driver** | What moves a skinned mesh's bones in the engine |
| **Driver class** | One of §3's four classes: sequence-driven, graph-driven, physics-driven, undriven |
| **In-scope class** | A driver class Q1 gives a binding to |
| **Binding** | A `SkinnedMesh` on a mesh entity, built from its `ImportedSkin` by the shared translation (census §6 row 2) |
| **Node tree** | The NiNode hierarchy of one placement kept as entities under its placement root (`graph_nodes`, census §6 row 4) |
| **Rigid fallback** | Today's flat spawn, kept for a skinned placement that is out of scope or cannot be fully bound (Q3) |
| **Census** | The Phase 0 table of every skinned model the vanilla masters place, with the columns in §9 |
| **Skin slot**, **bone palette** | As in [Vulkan Renderer § GPU skinning](../engine/renderer.md#gpu-skinning) |

---

## 3. Core model

A skinned mesh deforms only when its bones move. The model therefore sorts
cell-placed skinned content by its **bone driver**, the thing that moves the
bones in the engine:

| Driver class | What moves the bones | Outcome this PRD promises | Today (at HEAD on 2026-12-01) |
|---|---|---|---|
| **Sequence-driven** | An `NiControllerSequence` or standalone controller in the NIF whose channels target bone NiNodes | Node entities for the bones and a `SkinnedMesh`. A sequence that plays from spawn (a looping `Idle` or `SpecialIdle`, #6471, #6543) moves them on the placement's existing player; any other sequence moves them only once a script starts it with `PlayGroup` | The placement's players are scoped to the placement root and resolve channel targets by `Name` in its subtree (`byroredux/src/cell_loader/spawn.rs:1064-1074`, `byroredux/src/anim_convert.rs:26`). The flat spawn creates no entity for a bone node, so a channel aimed at one resolves nothing |
| **Graph-driven** | A Havok behavior graph whose clips move NiNodes (M47.2) | The same binding, onto the node entities M47.2 already spawns | Node entities exist only for a NIF that names a behavior graph (`byroredux/src/cell_loader/nif_import_registry.rs:394-403`), and only for nodes that host a mesh or a collision, plus their ancestors (`byroredux/src/cell_loader/graph_nodes.rs:215-226`). A bone that hosts neither gets no entity, and no `SkinnedMesh` is built |
| **Physics-driven** | Cloth data (`BSClothExtraData`, "Fallout 4 Cloth data", versions FO4 and FO76 per [nif.xml](https://github.com/niftools/nifxml) `BSClothExtraData`), or a Havok body or constraint on a bone node | Out (§1 corollary). Stays rigid at rest and is counted, so the gap is visible | Rigid, like every class |
| **Undriven** | Nothing: the skin is authored, no driver is | Stays rigid: binding would cost a skin slot, and renders the same pose where the node pose matches the bind pose (#7739) | Rigid |

Which class each vanilla model falls in, per game, and how many placements
each class has, is measured in the
[census](../engine/cell-skinned-census.md#1-result) (Phase 0). How the source
engine moves each class's bones is answered there where a source says
([§5](../engine/cell-skinned-census.md#5-how-the-source-engine-moves-the-bones));
the solver the source engine runs on `BSClothExtraData`, whose payload nif.xml
leaves an opaque byte array, stays unsourced, while Havok bodies' drive into
bone nodes is documented ([§5.2](../engine/cell-skinned-census.md#52-what-the-sources-do-say-7737-7738)).
nif.xml lists `BSClothExtraData` for FO4 and FO76, but the
census finds it in Starfield too.

A bound mesh at rest draws each vertex through its bones' node pose times
their bind inverses. That equals the rigid spawn only where the model's node
rest pose matches the skin's bind pose; the census measures the deviation per
model, and Q6 decides which output is right where they differ.

The sites the feature touches are listed in
[census §6](../engine/cell-skinned-census.md#6-sites-the-feature-touches), which
took the table over from this document at Phase 0.

A placement that falls back keeps today's flat rigid spawn: an `ImportedMesh`
whose bones cannot all be given entities, or whose driver is not one the
engine runs, renders as it does at HEAD and is reported, not half-bound.

---

## 4. Goals and non-goals

### 4.1 Goals

- **CSS-G-001 — Counted content.** The census reports, per installed game,
  the skinned models and placements of each driver class.
- **CSS-G-002 — Driven placements deform.** Every model of an in-scope class
  that the census lists is bound when spawned, or falls back with a reported
  reason, in a headless spawn sweep over the census models (§7.2 item 8).
- **CSS-G-003 — Unchanged at rest.** A bound placement whose rest pose
  matches its bind pose renders the same vertex positions at rest as its rigid
  spawn does today.
- **CSS-G-004 — One translation.** The cell path and the loose-NIF path build
  `SkinnedMesh` through one function.

### 4.2 Non-goals

- **CSS-NG-001.** Physics-driven bones (cloth data, Havok bodies or
  constraints on bone nodes) stay rigid: proprietary middleware is parsed,
  never linked, so no source-engine cloth solver can run, and articulating
  bones from Havok bodies belongs to the physics layer (Q4).
- **CSS-NG-002.** Undriven placements stay rigid: a binding would take a skin
  slot for bones nothing moves (Q1). Where the node pose differs from the bind
  pose, which of the two the source engine draws is open (#7739).
- **CSS-NG-003.** The NPC and loose-NIF spawn paths change only by calling
  the shared binding; what they build is unchanged.
- **CSS-NG-004.** Skinning maths, bind inverses, `MAX_BONES_PER_MESH` and the
  palette layout are [Bone-Palette Packing](bone-palette-packing.md)'s and
  the renderer's; this PRD consumes them.
- **CSS-NG-005.** Starfield bone names the file does not carry are not
  recovered here; the external-skeleton slice (#3549, NIFAL Skinning) owns
  that. A placement left with unnamed bones takes the rigid fallback.

---

## 5. Requirements by area

### 5.1 Census (`CSS-CEN`)

- **CSS-CEN-001.** The census MUST run as one `#[ignore]`d real-data test per
  game that skips with a message when the game's data is not installed.
  Today no such census exists.
- **CSS-CEN-002.** Each census row MUST carry the eight columns of §9 Phase 0.
- **CSS-CEN-003.** The census MUST classify each model by §9's ordered driver
  rules and list every rule a model matches.
- **CSS-CEN-004.** The census MUST print per-game totals of models and
  placements per driver class, and the checked-in table MUST match them.
- **CSS-CEN-005.** The census MUST name, per in-scope game, one reference
  model and one cell that places it, used by §7.2. Where the game has a
  sequence-driven model that plays from spawn, the reference MUST be one.

### 5.2 Shared binding (`CSS-BIND`)

- **CSS-BIND-001.** The `ImportedSkin` → `SkinnedMesh` translation MUST be one
  function, called by the loose-NIF path and the cell path with a name →
  entity map. Today it is private to `scene/nif_loader.rs`
  (`attach_nif_skin_binding`, census §6 row 2).
- **CSS-BIND-002.** The cell path MUST attach a `SkinnedMesh` to every mesh
  with an `ImportedMesh.skin` in a placement of an in-scope class that is
  fully bound (CSS-FALL-001). Today it attaches none.
- **CSS-BIND-003.** The cell path MUST create the GPU morph slot
  (`try_spawn_morph_slot`) for each mesh it binds, and for no other mesh.
  Today it creates none (census §6 row 6).
- **CSS-BIND-004.** A placement of a class outside Q1's set MUST receive no
  `SkinnedMesh` and no skin slot.
- **CSS-BIND-005.** A bound mesh MUST NOT enter cross-path geometry sharing
  or receive a static BLAS, as a loose-NIF skinned mesh does not
  (`mesh_instance.rs:830-831`, `nif_loader.rs:1410-1413`).

### 5.3 Node tree (`CSS-NODE`)

- **CSS-NODE-001.** A placement of an in-scope class MUST spawn a node entity,
  named as its NiNode, for every bone in its skins' bone lists and for each
  skin's skeleton root, with their ancestors, under the placement root.
  Today `spawn_nodes` spawns mesh and collision hosts only (census §6 row 4).
- **CSS-NODE-002.** A sequence-driven placement MUST get its node tree whether
  or not its model names a behavior graph. Today only behavior-graph models
  get one (census §6 row 4).
- **CSS-NODE-003.** Every node entity MUST be stamped with the placement's
  cell root, so the cell unload releases it with the placement.
- **CSS-NODE-004.** At spawn, each node entity's `GlobalTransform` MUST equal
  the pose of its NiNode composed with the placement transform, within
  1e-4 BU in translation and 1e-4 rad in rotation (the angle of
  `q_a⁻¹·q_b`).

### 5.4 Rest pose (`CSS-REST`)

- **CSS-REST-001.** For every bound mesh of a model whose census rest-vs-bind
  deviation is below 1e-3 BU, the skinned vertex positions at the rest pose
  MUST equal the rigid spawn's world positions within 1e-3 BU. A model above
  that deviation draws what Q6 decides.
- **CSS-REST-002.** A bound placement's proxy bounds MUST be the same as its
  rigid spawn's (census §6 row 7).

### 5.5 Animation (`CSS-ANIM`)

- **CSS-ANIM-001.** On a sequence-driven reference model whose sequence
  plays from spawn, the placement's existing player MUST resolve each bone
  channel to a node entity, so the count of unresolved channel targets is
  zero.
- **CSS-ANIM-002.** On the same model, the world position of at least one
  skinned vertex MUST change between two frames of the playing sequence.
- **CSS-ANIM-003.** On a graph-driven reference model (Q1), a bone the
  graph's clip moves MUST move the vertices weighted to it.

### 5.6 Fallback and report (`CSS-FALL`)

- **CSS-FALL-001.** A placement MUST be bound only when every mesh with a
  skin resolves every bone and its skeleton root to a node entity and binds
  no more than `MAX_BONES_PER_MESH` bones; otherwise the whole placement MUST
  take the rigid fallback (Q3).
- **CSS-FALL-002.** The rigid fallback of an in-scope placement MUST log one
  line per model and reason per load order, naming the model and the reason:
  `unresolved-bone <name>`, `node-tree-declined <reason>` or
  `bones-over-ceiling <count>`. Per-placement counts are CSS-FALL-003's.
- **CSS-FALL-003.** `skin.coverage` MUST report the counts of cell-bound
  skinned placements and of in-scope rigid fallbacks, the latter by reason.

---

## 6. Deliberate deviations and risks

| # | Original behaviour | Redux behaviour | Becomes redundant | Risk and its requirement |
|---|---|---|---|---|
| 1 | **Phase 0: verify** whether the source engine skins an undriven placement at all (#7739) | Rigid (CSS-BIND-004, Q1) | — | None at rest where the node pose matches the bind pose. Where it does not, a source engine that skins these draws the node pose; the census lists the models ([§5.4](../engine/cell-skinned-census.md#54-undriven-skins-7739)) |
| 2 | **Phase 0: verify** how the source engine moves the bones of a model carrying `BSClothExtraData` (FO4 / FO76 cloth data per nif.xml) or Havok bodies on bone nodes (#7738, #7737). #7737 is answered: a non-keyframed body's transform is copied into its node by the collision object's world-data update; #7738 stays a declared gap | Rigid (CSS-NG-001, Q4) | — | Cloth hangs still and bodies stay inert. Counted by the census, so the gap is visible (CSS-CEN-004) |
| 3 | — | The whole placement falls back when any bone fails to resolve (CSS-FALL-001, Q3) | — | A placement with one bad bone stays rigid; reported (CSS-FALL-002) |
| 4 | Draws the node pose where it differs from the bind pose: inferred from game files, not seen in the original game ([census §5.1](../engine/cell-skinned-census.md#51-rest-pose-against-bind-pose-7740), #7740) | Q6's answer (CSS-REST-001) | — | Where the two differ, binding changes the pose at rest; the census counts those models |
| 5 | — | Bound placements take skin slots from the shared pool | — | Dense cells could spill skinned actors into bind pose; the pool and its spill counter are BPP's ([Bone-Palette Packing](bone-palette-packing.md)); §8 measures the slots this feature adds |

---

## 7. Per-game scope and acceptance

### 7.1 Per-game scope

Each title in scope is in only if the census finds placements of an in-scope
class there (Q5). Delivery is one wave: the binding has no per-game branch,
since `ImportedSkin` is already game-agnostic at the NIFAL boundary.

| Game | In scope | Why / wave |
|---|---|---|
| Oblivion | yes | Cells load; `NiSkinInstance` is imported. In if the census finds in-scope placements |
| Fallout 3 | yes | As Oblivion |
| Fallout: New Vegas | yes | As Oblivion |
| Skyrim (LE / SE / AE) | yes | As Oblivion; the census finds in-scope placements in Skyrim SE and Fallout 4 |
| Fallout 4 | yes | As Skyrim; `BSSkin::Instance` is imported |
| Fallout 76 | n/a | No cell loads ([ROADMAP compatibility matrix](../../ROADMAP.md#compatibility-matrix): "out of M48: no cell loads") |
| Starfield | no | The [census](../engine/cell-skinned-census.md#1-result) finds no sequence- or graph-driven placement (Q5) |

### 7.2 Acceptance

Unit scenarios run under `cargo test -p byroredux` with synthetic imports;
live scenarios use the census's reference model and cell per game
(CSS-CEN-005) with a `--bench-hold` engine and `byro-dbg`, scripted under
`docs/smoke-tests/`. Game files are never checked in.

A scenario passes when:

1. The census runs on every installed game and its totals match the
   checked-in table (CSS-CEN-001…005).
2. A synthetic skinned placement whose model names no behavior graph binds
   through the shared translation with every bone resolved; its rest-pose
   vertices equal the rigid spawn's; each bound mesh has a morph slot only if
   it carries morph targets, and no unbound mesh has one; no bound mesh
   enters geometry sharing or queues a static BLAS (CSS-BIND-001, -002, -003,
   -005, CSS-NODE-001, -002, -004, CSS-REST-001, -002).
3. A synthetic placement with one unresolvable bone, one with a declined node
   tree and one over the bone ceiling each fall back rigid with the matching
   log line (CSS-FALL-001, -002).
4. An undriven and a physics-driven synthetic placement get no `SkinnedMesh`
   and no skin slot (CSS-BIND-004).
5. On each in-scope game's reference cell, `skin.coverage` reports the
   reference placement bound, `coverage: full`, and no in-scope fallback the
   census did not predict (CSS-FALL-003).
6. On each in-scope game's sequence-driven reference placement, a frame pair
   shows a skinned vertex move and zero unresolved channel targets
   (CSS-ANIM-001, -002).
7. The loose-NIF and NPC suites pass unchanged (CSS-NG-003).
8. A headless sweep spawns every census model of an in-scope class once per
   in-scope game and reports each as bound or as a fallback with its reason;
   it passes when no model is neither (CSS-G-002).
9. Unloading a cell with a bound placement despawns every node entity of
   that placement and releases its skin and morph slots (CSS-NODE-003).
10. On each in-scope game with a graph-driven reference placement, a bone the
    graph's clip moves moves its weighted vertices across a frame pair
    (CSS-ANIM-003).

---

## 8. Metrics

The numbers are published in a row for #7536 added under ROADMAP's Known
Issues § Correctness and content, and the row stays there once the PRD ships.

| Metric | Definition | Granularity |
|---|---|---|
| Skinned placements by class | Census placements per driver class | Per game |
| Bound fraction | In-scope census models bound ÷ in-scope census models, from the §7.2 item 8 sweep | Per game |
| Fallbacks by reason | In-scope rigid fallbacks per CSS-FALL-002 reason | Per game |
| Added skin slots | `skin_pool_live` at the feature's build minus the Phase 1 base commit's, on the reference cell at the same camera pose | Per game |

---

## 9. Delivery sequence

**Phase 0 — Census and decisions (no engine code).** A census of every
skinned model the vanilla masters place through a cell, per installed game,
run as an `#[ignore]`d real-data test beside the cell loader (the shape the
music census in `byroredux/src/music/census_tests.rs` uses), with the bone
counting of `r6_bone_count_survey` (`crates/nif/examples/`) reused rather than
re-written. For each game it walks every cell's placed references, including
the children of `SCOL` / `PKIN` placements, resolves each base record's model,
and parses the models that carry a skin instance (`NiSkinInstance`,
`BSDismemberSkinInstance`, `BSSkin::Instance`). Actor bases (`NPC_`, `CREA`)
are out: they spawn through the NPC path, which already binds (census §6 row 2). Each
skinned model gets one row:

| Column | Value |
|---|---|
| Model | Archive path |
| Base types | The record types placing it (`STAT`, `MSTT`, `ACTI`, `FURN`, `DOOR`, …) |
| Placements | Placed references across the game's masters, `SCOL` / `PKIN` children counted once per parent placement |
| Driver class | §3's class, by the first rule that matches, in order: **Graph-driven** when the root names a behavior graph (`extract_behavior_graph_file`, the M47.2 trigger); **Sequence-driven** when an `NiControllerSequence` or a transform controller targets a node that is a bone of the skin or an ancestor of one, below the model root; **Physics-driven** when the model carries `BSClothExtraData` (FO4 / FO76 only, per nif.xml) or a Havok body or constraint on a bone node; **Undriven** otherwise. A model matching more than one rule lists every match |
| Bound bones | The largest bone count among its skin instances, against `MAX_BONES_PER_MESH` |
| Node tree | Whether `graph_nodes::build` accepts the model (the mesh-for-mesh match and the root-transform check, census §6 row 4), and the reason when it declines |
| Plays from spawn | For a sequence-driven model: whether a driving sequence plays from spawn (a looping `Idle` / `SpecialIdle`) or only on `PlayGroup` |
| Rest vs bind | The largest distance, in BU, between a vertex skinned through the node rest pose and the same vertex placed rigidly |

The table is checked in as `docs/engine/cell-skinned-census.md` with per-game
totals of models and placements per class, and that file takes over §3's site
table. The census applies Q5 and reports what Q6's answer changes at rest. Phase 0 also closes the **Phase 0: verify** items of §1 and §3:
which content is affected (the census), and, for the sequence-driven and
physics-driven models it finds, how the source engine moves those bones, each
answered from the CK / GECK / Creation Kit documentation (local dumps under
`/mnt/data/src/reference/`) or filed as an open item with what would settle
it. Exit: the census covers every installed game, missing ones listed as not
measured; every row has all eight columns; each verify item is closed with a
citation or filed.

**Phase 1 — Shared binding and node tree.** CSS-BIND-001…005,
CSS-NODE-001…004, CSS-REST-001…002, CSS-FALL-001…003, on synthetic imports
first and then on the in-scope games' reference cells. Depends on M47.2 (the
node tree), M29 (GPU skinning and `skin.coverage`) and the shipped
[Bone-Palette Packing](bone-palette-packing.md) layout. Exit: acceptance
items 2, 3, 4, 5, 7, 8 and 9 pass, and the bound fraction and fallbacks by
reason are published per §8 for every in-scope game.

**Phase 2 — Driven placements move.** CSS-ANIM-001…003: the placement
players and, per Q1, behavior-graph clips move the bone entities Phase 1
spawned. Depends on Phase 1 and the M47.3 placement players. Exit:
acceptance item 6 passes on every in-scope game with a sequence-driven
reference placement that plays from spawn, item 10 on every one with a
graph-driven reference placement, and the added skin slots are published per
§8.

---

## 10. Decisions required

1. **Q1 — Which driver classes get a binding?** Recommended: sequence-driven
   and graph-driven. Those are the classes whose bones the engine already
   moves once they have entities, so the binding is what makes them deform.
   Physics-driven and undriven models keep the flat rigid spawn (§3).
   Alternative: sequence-driven only, leaving graph-driven props rigid. Smaller
   first step, but the graph-driven path already spawns nodes (census §6 row 4), so
   most of its cost is paid. Alternative: bind every skinned placement,
   undriven included. One rule and no classifier, but every undriven placement
   takes a skin slot from the shared pool
   ([Bone-Palette Packing](bone-palette-packing.md)) and renders the same pose.
   **Decided** (2026-12-05): as recommended: sequence-driven and graph-driven
   models get a binding.
2. **Q2 — Where do the bone entities come from?** Recommended: extend the
   M47.2 node tree (`graph_nodes`). Build it for every model in an in-scope
   class, not only for behavior-graph models, and spawn the skin's bones and
   skeleton root beside the mesh and collision hosts. Both drivers then share
   one node-tree path in the cell loader, and the owner's rule of improving
   existing code over duplicating it holds. Consequence: a model that
   `graph_nodes::build` declines (census §6 row 4) stays rigid unless that check is
   widened; the census counts how many. Alternative: spawn skinned placements
   through the loose-NIF loader (`scene/nif_loader.rs`), which already builds
   every node. No new node code, but cell content then has two spawners that
   differ in REFR overlays, render layers, collision and unload stamping, and
   every later cell-spawn fix has to land twice.
   **Decided** (2026-12-05): as recommended: extend the `graph_nodes` node tree.
3. **Q3 — What happens to a placement that cannot be fully bound?**
   Recommended: the whole placement keeps the flat rigid spawn and is reported
   by model and reason (an unresolved bone, a declined node tree, more bones
   than `MAX_BONES_PER_MESH`). At rest it looks as it does today. Alternative:
   bind with the unresolved bones left empty, as the loose-NIF path does. More
   placements deform, but a vertex weighted to an empty bone is skinned by the
   identity matrix and stretches toward the model origin (the comment at
   `byroredux/src/scene/nif_loader.rs:1802-1813` describes the artefact).
   **Decided** (2026-12-05): as recommended: the whole placement falls back rigid
   and is reported by model and reason.
4. **Q4 — Is the physics-driven class in a later phase of this PRD?**
   Recommended: no. It stays counted and rigid here. No source-engine cloth
   solver can run (proprietary middleware is parsed, never linked), and
   `BSClothExtraData`'s payload is opaque in nif.xml; bones
   driven by Havok bodies or constraints would need the ragdoll articulation of
   the physics layer, a separate scope. Alternative: add a phase that drives
   bone nodes from their Havok bodies through that articulation. Covers more
   content, but makes this PRD span the physics crate and its acceptance
   depend on simulation, not on a pose.
   **Decided** (2026-12-05): as recommended: no later phase here; physics-driven
   models stay counted and rigid.
5. **Q5 — When does the census stop the work?** Recommended: go to Phase 1 if
   the in-scope classes (Q1) have at least one placement in any installed
   game's masters; otherwise withdraw this PRD with the census kept and #7536
   closed against it. Alternative: a minimum count per game before a game is
   in scope (§7.1). Spends nothing on a game with a handful of props, but
   leaves those props rigid. Alternative: commit to Phase 1 now. Saves the
   gate, but spends the cell-spawn change on content nobody has counted, the
   gap §1 names.
   **Decided** (2026-12-05): as recommended: Phase 1 follows if any installed game's
   masters place at least one in-scope model; otherwise the PRD is withdrawn.
6. **Q6 — Which output is right at rest where the node rest pose differs
   from the bind pose?** Recommended: the skinned output, since binding is
   what the model authors, pending the §6 row 4 verify of what the source
   engine draws. The census reports which models change at rest, so the
   change is known before Phase 1. Alternative: keep such models on the
   rigid fallback, reported as `rest-differs-from-bind`. Nothing changes at
   rest, but those models never deform even where a driver moves them.
   **Decided** (2026-12-05): as recommended: the skinned output.

---

## 11. Document map

| Need | Go to |
|---|---|
| How a NIF's skin is imported and translated | [NIFAL — NIF Abstraction Layer](../engine/nifal.md) |
| How the cell loader spawns a placed model | [Asset Pipeline](../engine/asset-pipeline.md#15-spawn-the-renderable-entity) |
| The node tree of animated props (M47.2) | [Scripting](../engine/scripting.md#animation-graphs-of-placed-objects-m472) |
| How a player finds its targets | [Animation](../engine/animation.md#player-and-state) |
| Skin slots, palette, morph slots | [Vulkan Renderer](../engine/renderer.md#gpu-skinning) |
| The palette layout and its capacity | [Bone-Palette Packing — PRD](bone-palette-packing.md) |
| The census and the site inventory | [Cell-placed skinned census](../engine/cell-skinned-census.md) |
| Live milestone state and published metrics | [ROADMAP.md](../../ROADMAP.md) |

---

## 12. Revision and review log

| Rev | Date | Change | Review |
|---|---|---|---|
| 1 | 2026-12-01 | First draft, from #7536 | — |
| 2 | 2026-12-01 | Review round 1 folded in: BSClothExtraData cited to nif.xml (FO4/FO76 cloth, solver verify), §6 row 3 claim dropped, rest-vs-bind deviation (census column, CSS-REST-001 condition, Q6), ancestor controllers in the driver rule, plays-from-spawn column, CSS-G-002 measurability, acceptance coverage for ANIM-003/NODE-002/-003/BIND-003/-005, NODE-004 rotation unit, FALL-002 per-model logging, §8 baseline and ROADMAP row, milestone dependencies, census file named | claude: revise |
| 3 | 2026-12-05 | PROPOSED → APPROVED: Q1–Q6 decided as recommended; Phase 0's text no longer waits on those answers | owner: approved |
| 4 | 2026-12-05 | Phase 0 census folded in: §3's class counts and site table move to the census, Starfield out of scope (Q5), BSClothExtraData found in Starfield | — |
| 5 | 2026-12-05 | APPROVED → ACTIVE: phase issues and the four open verify items filed; §1 and §7.1 premises answered by the census | — |
| 6 | 2026-12-07 | ACTIVE → SHIPPED: Phases 1 and 2 closed (#7741, #7742). Run again on this date: §7.2 items 1 and 8 by the census (figures unchanged); 2, 3, 4, 7 and 9 by the tests; 5, 6, 9 and 10 by `docs/smoke-tests/cell-skinned-statics.sh all` (five games). Tests were added for item 2's morph-slot, static-BLAS and proxy-bounds clauses, item 4's spawn side and item 9's unload; item 9's morph-slot release is the unload's per-victim filter and has no test of its own. Item 6 is applied to bone channels, as CSS-ANIM-001 words it: channels on nodes no skin depends on do not play ([census §2.2](../engine/cell-skinned-census.md#22-phase-2-channel-and-motion-results-7742)). Added skin slots are the Phase 1 figures, not re-measured. Nothing was judged visually. §6 row 4 records #7740's answer; #7737–#7739 stay open. No requirement changed | — |
| 7 | 2026-12-14 | #7739 not answered. Looking into it showed that the census counted Fallout 4 and Starfield Havok bodies as undriven ([census §1](../engine/cell-skinned-census.md#1-result)). §3's undriven row, CSS-NG-002 and §6 row 1 no longer say an undriven skin draws the same pose either way: that holds only where the node pose matches the bind pose. No requirement changed | — |
| 8 | 2026-12-15 | The owner closed #7738 with its gap declared. The payload is identified as a Havok Cloth packfile ([census §5.2](../engine/cell-skinned-census.md#52-what-the-sources-do-say-7737-7738)) and public documentation gives the data flow ([§5.3](../engine/cell-skinned-census.md#53-public-documentation-on-havok-cloth-7738)); how the solver steps it and the payload's member layout stay unsourced. #7737 and #7739 stay open. §6 row 2 and CSS-NG-001 are unchanged: these models stay rigid. No requirement changed | — |
| 9 | 2026-12-31 | #7737 answered by [nv-rs](https://github.com/slaterain/nv-rs), a typed translation of `FalloutNV.exe` 1.4.0.525: the collision object's world-data update copies a non-keyframed body's transform into its node (`hktoNiTransform` → `SetTransform`) and a keyframed body's node transform into its body (`NitohkTransform`), and constraints act through the simulated bodies ([census §5.2](../engine/cell-skinned-census.md#52-what-the-sources-do-say-7737-7738)). Only #7739 stays open. §6 row 2 records the answer; CSS-NG-001 is unchanged: these models stay rigid. No requirement changed | — |
