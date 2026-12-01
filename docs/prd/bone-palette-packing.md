# Bone-Palette Packing — Product Requirements

**Status**: SHIPPED (2026-12-01). Revision 7 records the move: Phases 0–2
met their exits and Q3 closed Phase 3 (§12). Revision 6 clarifies
BPP-UPL-003 and BPP-UPL-004 for Phase 2. Revision 5 files the tracking issues.
Revision 4 records the owner's
approval; revision 3 recorded the answers to Q1–Q3 and folded them into
the requirements, and revision 2 folded in review round 1 on the first
draft, written from #7535 (§12). No statement here concerns how an original engine behaves: the
bone-palette layout is internal to Redux, and BPP-COR holds rendered output
unchanged. Claims about the engine at HEAD name the file and line that
prove them.

**Tracking**: #7672 (parent). Phases: #7673 (0), #7674 (1), #7675 (2), #7676 (3). Phase 0 has no verify items; its survey is #7673.

**Scope**: the memory and upload bandwidth of the GPU bone palette that
every skinned mesh draws from. In scope: how a skinned entity is given
its range of the palette arrays, how much of that range is copied each
frame and at first sight, how the shaders bound a bone index to the
entity's own range, and the telemetry that shows the padding. The promise
is that a skinned entity pays for the bones it binds, not for
`MAX_BONES_PER_MESH`, with skinned output unchanged. Out of scope: the
per-mesh bone ceiling itself (#1135), the M29.3 pre-skinned raster path,
skinning math and bind-inverse semantics, morph-target buffers, and the
per-entity `SkinSlot` vertex-output buffers.

**Related**: this document states the *promise*; the designs below own the
*how*. Every mechanism promised here has an owner in this table, or Phase 0
writes the missing design.

| Mechanism | Owning design |
|---|---|
| Bone-palette layout, slot pool, palette compute, pre-skin dispatch | [Vulkan Renderer § Per-frame draw](../engine/renderer.md#per-frame-draw); Phase 0 writes the GPU skinning section that `renderer.md:127` already links to but that does not exist at HEAD |
| `SkinnedMesh`, the per-mesh ceiling | [Animation](../engine/animation.md), [ECS](../engine/ecs.md) |
| Bone-buffer allocation sizes | [Memory Budget § Scene Buffers](../engine/memory-budget.md#scene-buffers-per-frame-ssbos--ubos) |
| Skin telemetry and the bench line | [Debug CLI § skin.coverage](../engine/debug-cli.md#skincoverage--skinned-blas-refit-coverage-m293-closure) |

Normative terms **MUST**, **SHOULD** and **MAY** have their RFC 2119
meanings, as in the related designs. Requirement IDs use the `BPP-` prefix.

---

## 1. Product thesis

Every skinned mesh gets one bone-palette slot of `MAX_BONES_PER_MESH`
bones, however many bones it binds. The ceiling was sized to the
largest vanilla mesh of the seven games (Fallout 76, see the survey table
beside `MAX_BONES_PER_MESH` in
[skinned_mesh.rs](../../crates/core/src/ecs/components/skinned_mesh.rs)).
Every other mesh pays for that one. The bone budget has been raised three
times after dense cells spilled into bind pose: at M41.0, then in two
steps under #1284 (history at
`crates/renderer/src/vulkan/scene_buffer/constants.rs:39-62`). Each raise
grows every bone-sized allocation in
[Memory Budget § Scene Buffers](../engine/memory-budget.md#scene-buffers-per-frame-ssbos--ubos),
and how much of each is padding has never been measured.

Removing the per-frame refill of the padding (#1794) and narrowing the
copies to dirty slots (#3665) were the cheap halves. What is left touches
the slot pool in `crates/core`, the upload and the shaders in
`crates/renderer`, and the palette assembly in `byroredux`. No figure for
the padding was ever measured (#7535). The first deliverable is therefore
the number, and the rest depends on it (Q3).

The feature is for dense skinned scenes: crowded interiors and city cells,
where spills fall back to bind pose and the copy runs every frame.

**Corollary: a skinned entity reserves the bones it binds, rounded up only
as far as the chosen allocator requires, and nothing it draws changes.**
The engine will not raise the per-mesh ceiling, change how a vertex is
skinned, or trade correctness for density. If the measurement shows the
padding does not matter, the work stops after Phase 1.

---

## 2. Terminology

| Term | Meaning |
|---|---|
| **Palette arrays** | The four arrays indexed by one bone position: `bone_world` (CPU and the staging/device copies), `bind_inverses_persistent`, and the palette output (`bone_device_buffers`). Each is `MAX_TOTAL_BONES` mat4 long at HEAD |
| **Slot** | At HEAD, a fixed `MAX_BONES_PER_MESH`-long range of the palette arrays, identified by a `SkinSlotPool` slot ID; slot 0 is the reserved identity |
| **Span** | The contiguous palette range `[base, base + length)` one skinned entity owns. At HEAD every span is a slot |
| **Bound bones** | `SkinnedMesh::bones.len()` for the entity |
| **Reserved bones** | The span length |
| **Padding** | Reserved bones minus bound bones |
| **Padding fraction** | Σ padding ÷ Σ reserved bones over the live skinned entities |
| **Dirty span** | A span whose pose hash or morph weights changed this frame (`try_mark_pose_dirty`), or which has not yet been copied into every frame-in-flight `bone_world` buffer (`upload.rs:67-70`). The per-frame copy moves dirty spans only |
| **Copied-set padding fraction** | The padding fraction taken over the dirty spans of one frame instead of all live entities |
| **Baselined runtime cell** | A (game, cell) pair with a checked-in runtime-audit baseline, listed in the [runtime audit's cell table](../../.claude/commands/audit-runtime/SKILL.md) |
| **Bone budget** | `MAX_TOTAL_BONES`: the length of every palette array |
| **Size class** | One of a fixed set of span lengths, the allocator Q1 chose; an entity gets the smallest class ≥ its bound bones. Phase 0 sets the lengths; the largest is `MAX_BONES_PER_MESH` |
| **Spill** | An `allocate` call that returns `None`; the entity renders in bind pose and `overflow_attempt_count` rises |
| **First-sight upload** | The one-time copy of an entity's `bind_inverses` into `bind_inverses_persistent` when its span is first assigned |

---

## 3. Core model

The palette's fixed stride is one assumption shared by every site in the
inventory below. Packing changes that assumption at every site in one
release. The table is the state at HEAD on 2026-12-01. Phase 0's
GPU skinning section replaces it as the maintained list; until then this
table is updated by each revision of this PRD.

| # | Site | Role | Today |
|---|---|---|---|
| 1 | `MAX_BONES_PER_MESH` | Per-mesh ceiling and stride | 144 (`crates/core/src/ecs/components/skinned_mesh.rs:52`) |
| 2 | `MAX_TOTAL_BONES`, `MAX_SKIN_SLOTS` | Bone budget; pool capacity in slots | 196 608 and `196608 / 144 − 1` = 1 364 (`crates/renderer/src/vulkan/scene_buffer/constants.rs:70,80`) |
| 3 | `SkinSlotPool` | Assigns spans | Hands out slot IDs from a LIFO free list; capacity in slots (`crates/core/src/ecs/resources/skin_slot_pool.rs:75,162`) |
| 4 | `build_skinned_palettes` | Writes `bone_world` | Offset `slot × 144`; array resized to `(max_used_slot + 1) × 144`; the tail past bound bones is left untouched (`byroredux/src/render/skinned.rs:121,168,199`) |
| 5 | `drain_skin_slot_uploads` | First-sight bind-inverse data | Pads each entity's `bind_inverses` to 144 with identity (`byroredux/src/app_frame.rs:1848-1860`) |
| 6 | `bind_inverse_upload_staging` | First-sight staging | `MAX_SKIN_SLOTS × 144 × 64 B` ≈ 12.6 MB (`crates/renderer/src/vulkan/scene_buffer/buffers.rs:785-790`). The field's doc comment at `buffers.rs:98` still says the persistent buffer is 2 MB; it is 12.6 MB. That is a doc fix that needs no PRD |
| 7 | `upload_bone_worlds` | Staging copy of `bone_world` | Copies a full 144-bone stride per dirty slot, padding included; per-slot dirty state sized `MAX_TOTAL_BONES / 144` (`crates/renderer/src/vulkan/scene_buffer/upload.rs:363-395`, `buffers.rs:1142`) |
| 8 | Palette dispatch planning | Which palette ranges `skin_palette.comp` recomputes | First-sight ranges are `slot × 144 … (slot + 1) × 144` (`crates/renderer/src/vulkan/context/dispatch_skin_and_cluster.rs:186-193`) |
| 9 | Shader bone-index clamp | Keeps a bad index inside the entity's range | `min(index, MAX_BONES_PER_MESH − 1)` in `triangle.vert:160`, `skin_vertices.comp:197`, `include/ray_hit.glsl:169`. This stays inside the entity's own range only because every range is 144 long |
| 10 | Per-draw palette base | Tells shaders where the span starts | `GpuInstance::bone_offset` (160 B struct; `_reserved2a..c` are free lanes) and the 32 B skin push-constant block (`crates/renderer/src/vulkan/scene_buffer/gpu_types.rs`, `skin_vertices.comp:98`) |
| 11 | Telemetry | What a run reports | `skin=L/M+S` and the `skin_pool_live/max/overflow_attempts` bench rows count slots only. No stat reports upload bytes; `bone_input_upload_bytes` holds the end of the flush range, not the bytes copied (`byroredux/src/systems/debug.rs:274`, `byroredux/src/bench.rs:638-640`, `crates/renderer/src/vulkan/scene_buffer/upload.rs:434`) |
| 12 | Mitsuba export | Offline palette clamp | Clamps to `MAX_BONES_PER_MESH − 1` (`byroredux/src/cornell/mitsuba_export.rs:590`) |

The allocation strategies the decisions choose between:

| Strategy | Span length | Base stability | Padding | Fragmentation |
|---|---|---|---|---|
| **Fixed stride** (HEAD) | 144 | Stable for the entity's residency | 144 − bound bones | None |
| **Size classes** | Smallest class ≥ bound bones | Stable (one free list per class) | Bounded by the class gap | Per-class: a free span of one class cannot serve another |
| **Exact spans** | Bound bones | Stable only without compaction | Zero | Unbounded without compaction; compaction moves bases and forces a first-sight upload |

A spill stays a spill: the entity renders in bind pose and the counter
rises, as at HEAD. What changes is the cause the report names (BPP-TEL-002).

---

## 4. Goals and non-goals

### 4.1 Goals

- **BPP-G-001 — Measured padding.** The padding fraction and the per-frame
  `bone_world` upload bytes are reported for every baselined runtime cell.
- **BPP-G-002 — Upload follows bound bones.** The per-frame `bone_world`
  copy and the first-sight bind-inverse copy move bound bones only.
- **BPP-G-003 — Padding bounded.** The live padding fraction on the
  baselined cells falls to the figure Phase 0 predicts for the chosen size
  classes, or lower.
- **BPP-G-004 — More skinned entities.** At the unchanged bone budget
  (Q2), the number of skinned entities the palette holds before the first
  spill rises to the capacity Phase 0 predicts for the chosen size
  classes.
- **BPP-G-005 — Output unchanged.** Every skinned entity draws with the
  same palette matrices as under the fixed stride.

### 4.2 Non-goals

- **BPP-NG-001.** Raising or lowering `MAX_BONES_PER_MESH`. #1135 sized it
  against the vanilla survey; it remains the largest span any allocator
  hands out.
- **BPP-NG-002.** The M29.3 pre-skinned raster path. It is a ROADMAP
  milestone of its own. It would remove one palette reader
  (`triangle.vert`), and this PRD neither waits for nor blocks it.
- **BPP-NG-003.** Changing skinning math, influence count, or the
  `bind_inverses` semantics `skin_palette.comp` documents.
- **BPP-NG-004.** Morph-target buffers and per-entity `SkinSlot` output
  buffers. Their sizing is
  [Memory Budget § Morph-target GPU resources](../engine/memory-budget.md#morph-target-gpu-resources--3661)
  and the skinned-vertex count, not the palette stride.
- **BPP-NG-005.** Any per-game layout. The palette is game-agnostic past
  the NIF import; a per-game difference is a different bound-bone count,
  nothing else.

---

## 5. Requirements by area

### 5.1 Telemetry (`BPP-TEL`)

- **BPP-TEL-001.** The `bench:` line and `DebugStats` MUST report the sum
  of bound bones and the sum of reserved bones twice: over live skinned
  entities, and over the frame's dirty spans. Today they report live and
  maximum slot counts only (`debug.rs:274`).
- **BPP-TEL-002.** A spill MUST be reported with its cause: bone budget
  exhausted, or no free span of the needed length while the budget has
  room. Today a spill has one cause, slot capacity
  (`skin_slot_pool.rs:174-186`).
- **BPP-TEL-003.** The `bench:` line MUST report the bytes the
  `bone_world` staging copy moved in the measured frame: the sum of the
  copy regions. Today nothing reports it, and `bone_input_upload_bytes`
  is the end of the flush range, not that sum (`upload.rs:434`).
- **BPP-TEL-004.** The runtime baselines (`byroredux/src/bench.rs`
  `REQUIRED_METRICS`) SHOULD carry the TEL-001 and TEL-003 figures as rows,
  so a padding or upload regression is a baseline diff.

### 5.2 Upload (`BPP-UPL`)

- **BPP-UPL-001.** The per-frame `bone_world` staging copy MUST copy each
  dirty entity's bound bones and no more. Today it copies the full
  144-bone stride (`upload.rs:385-395`).
- **BPP-UPL-002.** The first-sight bind-inverse upload MUST copy the
  entity's bound bones and no identity padding. Today it pads to 144
  (`app_frame.rs:1848-1860`).
- **BPP-UPL-003.** The palette dispatch for a first-sight entity MUST
  cover its bound bones, not a 144-bone stride. Today it covers the stride
  (`dispatch_skin_and_cluster.rs:186-193`).
- **BPP-UPL-004.** Before a span is first read, its padding MUST hold
  identity in `bind_inverses_persistent` and in the device `bone_world`
  buffer of every frame in flight. The write happens once per span
  assignment, not per frame. Today the padding is defined only because
  UPL-001 and UPL-002 copy it; both device buffers are created
  uninitialised (`buffers.rs:694`, `buffers.rs:773`).

### 5.3 Allocation (`BPP-ALLOC`)

- **BPP-ALLOC-001.** `SkinSlotPool` MUST assign each skinned entity a
  contiguous span whose length is the smallest size class at or above its
  bound bones (Q1). Today every span is 144 long.
- **BPP-ALLOC-002.** An entity's span base MUST NOT change while the
  entity stays resident, unless the change also re-queues its first-sight
  upload in the same frame. Today slots never move
  (`skin_slot_pool.rs:162-195`).
- **BPP-ALLOC-003.** Palette index 0 MUST remain the reserved identity
  that rigid vertices and unresolved bones read. Today slot 0 is reserved
  (`skin_slot_pool.rs:75`).
- **BPP-ALLOC-004.** The pool's capacity MUST be expressed in bones:
  `allocate` refuses a span that would end past `MAX_TOTAL_BONES`, which
  stays at 196 608 (Q2). Today the capacity is `MAX_SKIN_SLOTS` slots.
- **BPP-ALLOC-005.** A span freed by `sweep` MUST return to its size
  class's free list and be reused by the next allocation of that class
  before any fresh span of that class is carved.
- **BPP-ALLOC-006.** The CPU `bone_world` array and the dense palette
  dispatch MUST end at the highest live span end. Today they end at
  `(max_used_slot + 1) × 144` (`skinned.rs:168`).
- **BPP-ALLOC-007.** `MAX_SKIN_SLOTS` MUST be its own constant, the
  skinned-entity cap, and no longer derived from
  `MAX_TOTAL_BONES / MAX_BONES_PER_MESH`. Its value is the capacity
  Phase 0 predicts for the chosen size classes at the 196 608-bone budget
  (Q2). `SKIN_MAX_SLOTS` and the first-sight upload cap keep deriving
  from it. Today it is
  `MAX_TOTAL_BONES / MAX_BONES_PER_MESH − 1` (`constants.rs:80`), and
  both dependants already derive from it (`context/mod.rs:82`,
  `constants.rs:111`).
- **BPP-ALLOC-008.** `bind_inverse_upload_staging` MUST be sized in bones,
  not as `MAX_SKIN_SLOTS × MAX_BONES_PER_MESH` matrices. Today it is the
  latter (`buffers.rs:785-790`).

### 5.4 Shader contract (`BPP-SHD`)

- **BPP-SHD-001.** Every palette reader (`triangle.vert`,
  `skin_vertices.comp`, `include/ray_hit.glsl`) MUST clamp a bone index
  to the entity's own span length minus one. A packed layout puts another
  entity's matrices where the padding was, so today's clamp to
  `MAX_BONES_PER_MESH − 1` would read them.
- **BPP-SHD-002.** The span length MUST reach those readers through an
  existing reserved lane of `GpuInstance`, keeping the struct at 160 B.
  In the same change, three places that share the layout MUST be updated:
  `include/gpu_instance.glsl:65-67` names the lane;
  `groundcover_models.comp:671-677`, which writes `GpuInstance` on the
  GPU, writes 0 to it; and the mirror in
  `include/volumetrics_bindings.glsl:249-253` renames it. The
  shader-contract tests that pin the layout MUST be updated with them.
- **BPP-SHD-003.** The skin push-constant block MUST carry the span
  length, and `push_constants_size_is_32_bytes` (`skin_compute.rs:1510`) MUST be updated to the
  new size in the same change.

### 5.5 Correctness (`BPP-COR`)

- **BPP-COR-001.** A unit test MUST allocate and free a mixed population
  of bound-bone counts through repeated sweeps. It MUST assert that no two
  live spans overlap, that every span lies in `[1, MAX_TOTAL_BONES)`, and
  that bone *i* of every entity lands at `base + i` in the `bone_world`
  write, the staging copy regions, the first-sight destination and the
  dispatch ranges.
- **BPP-COR-002.** A test MUST show that a bone index past an entity's
  bound bones resolves to that entity's last bone, never to a neighbour's.
- **BPP-COR-003.** On every baselined runtime cell, `skin.coverage` MUST
  report `coverage: full` with the same `dispatches_total` as the
  fixed-stride baseline.
- **BPP-COR-004.** The `cargo test -p byroredux --test skinning_e2e --
  --ignored` invariants MUST pass unchanged.

---

## 6. Deliberate deviations and risks

No original-engine behaviour is involved: the palette layout is Redux's
own. The rows below are departures from Redux's behaviour at HEAD.

| # | Behaviour at HEAD | Behaviour after | Becomes redundant | Risk and its requirement |
|---|---|---|---|---|
| 1 | A corrupt bone index between bound bones and 143 reads the slot's padding: identity, or stale matrices from a previous occupant | It reads the entity's last bone (BPP-SHD-001) | The padding as an accidental guard | A vertex that read identity now follows the last bone. Visible only on corrupt content; pinned by BPP-COR-002 |
| 2 | Pool capacity is a slot count | Capacity is a bone count, and spills can come from fragmentation | Raising `MAX_TOTAL_BONES` as the only lever (#1284) | A spill while the budget has room. Reported by cause (BPP-TEL-002); bounded by the Q1 choice |
| 3 | Span bases never move | Unchanged: size classes never compact (Q1) | — | None while Q1 stands. BPP-ALLOC-002 still forces a first-sight upload if a later revision moves bases |
| 4 | `bone_offset` alone locates a palette range | Each reader also needs the span length | — | A reader updated without the length clamps wrong. BPP-SHD-001…003 move together, with the contract tests |
| 5 | The per-frame and first-sight copies write the padding, so the device buffers' padding is always identity or stale data | Phase 2 copies bound bones only, and the shaders still clamp to `MAX_BONES_PER_MESH − 1` until Phase 3 | — | A corrupt index reads uninitialised device memory. BPP-UPL-004 seeds the padding with identity once per span assignment |

---

## 7. Per-game scope and acceptance

### 7.1 Per-game scope

The layout is game-agnostic (BPP-NG-005); a game is in scope wherever its
skinned meshes reach the palette. Acceptance runs on the baselined runtime
cells; why each cell was chosen is in the
[runtime audit's cell table](../../.claude/commands/audit-runtime/SKILL.md).

| Game | In scope | Why / wave |
|---|---|---|
| Oblivion | yes | Skinned NPCs; acceptance cell `ICMarketDistrictTheGildedCarafe` |
| Fallout 3 | yes | Its largest mesh binds the fewest bones of the seven games' largest meshes; Phase 0's distribution gives its per-mesh padding. Acceptance cell `MegatonPlayerHouse` |
| Fallout: New Vegas | yes | `FreesideAtomicWrangler` is the cell whose spills drove #1284; primary acceptance cell |
| Skyrim (LE / SE / AE) | yes | Acceptance cell `WhiterunDragonsreach` |
| Fallout 4 | yes | Acceptance cell `InstituteBioScience` |
| Fallout 76 | yes, no acceptance cell | Sets `MAX_BONES_PER_MESH`; the engine has no baselined FO76 cell, so the unit tests cover it |
| Starfield | yes, no acceptance cell | The runtime audit has no Starfield baseline (`citycydoniamainlevel` is unverified); unit tests cover it |

### 7.2 Acceptance

Each scenario runs headless on the five baselined runtime cells, in two
captures. It needs each game's installed data; nothing is checked in.

- **Static capture**: the runtime audit's `capture.sh`
  (`--bench-mode renderer-static --bench-hold`, then `byro-dbg`), compared
  with the checked-in baseline. It checks coverage, spills and the live
  padding fraction. It cannot check uploads: `renderer-static` runs at
  `dt = 0` (`bench.rs:63-65`, `bench.rs:81`), so animation is frozen and
  almost nothing is dirty in the measured frame.
- **Stepped capture**: `--bench-mode renderer-stepped` with the `static`
  camera, so animation advances at a fixed 1/60 s step. There is no
  checked-in baseline for this mode, so each check is a before/after pair:
  both builds captured in one session on the same host.

A scenario passes when:

1. The `bench:` line carries the BPP-TEL-001 and BPP-TEL-003 figures
   (both captures).
2. `skin.coverage` reports `coverage: full` with the baseline's
   `dispatches_total` (static capture; BPP-COR-003).
3. `skin_pool_overflow_attempts` is no higher than the fixed-stride
   baseline (static capture).
4. The live padding fraction is at or under the Phase 0 prediction for
   the chosen size classes (static
   capture, after Phase 3).
5. The `bone_world` upload bytes are at or under 64 B × the bound bones
   of the frame's dirty spans (stepped capture, after Phase 2).
6. `cargo test -p byroredux-core --features inspect`,
   `cargo test -p byroredux-renderer` and the `skinning_e2e` ignored lane
   pass (BPP-COR-001, -002, -004).

---

## 8. Metrics

Measured per-cell figures go in a row of ROADMAP § Known Issues ›
Performance and measurement while this PRD is open. The bone-buffer
allocation total stays in the Memory Budget Scene Buffers table, where
it lives at HEAD.

| Metric | Definition | Granularity |
|---|---|---|
| Padding fraction | Σ (reserved − bound bones) ÷ Σ reserved bones, live skinned entities | Per baselined cell, per phase |
| Copied-set padding fraction | The padding fraction over the frame's dirty spans (§2) | Per baselined cell, per phase, stepped capture |
| Upload bytes | Bytes the `bone_world` staging → device copy moved in the measured frame | Per baselined cell, per phase, stepped capture |
| Skinned capacity | Live skinned entities the bone budget holds before the first spill, for the Phase 0 per-game bound-bone distribution | Per allocator strategy, per game |
| Spills | `skin_pool_overflow_attempts` at the end of the capture, split by cause after BPP-TEL-002 | Per baselined cell |
| Bone-buffer bytes | Total of the bone-sized allocations | Per release |

---

## 9. Delivery sequence

**Phase 0 — Distribution and decisions (no engine code).** Run
`r6_bone_count_survey` (`crates/nif/examples/`) over every installed
game's mesh archives and check the per-game bound-bone distribution in
under `docs/engine/` as a table. From it, choose the size-class lengths (Q1), and
compute the padding fraction they would leave and the skinned capacity
they would give at the 196 608-bone budget (Q2). Write the GPU skinning section in
[renderer.md](../engine/renderer.md), which takes over §3's inventory
and fixes the dangling `#gpu-skinning` link. Exit: the distribution table
covers every installed game, missing ones listed as not measured; the
size-class lengths, their predicted padding fraction and the predicted
capacity are in the table; the GPU skinning section is merged.

**Phase 1 — Measure.** BPP-TEL-001…004. Exit: the live and copied-set
padding fractions, upload bytes and spills for the five baselined cells
are published per §8, from both captures of §7.2, and Q3 is applied to
them (Q3). A no-go withdraws this PRD with Phase 1's telemetry kept.

**Phase 2 — Copy bound bones only.** BPP-UPL-001…004. The layout keeps its
fixed stride, so no shader changes; BPP-UPL-004 keeps the padding the
shaders can still reach defined (§6 row 5). Exit: acceptance items 1, 2,
3, 5 and 6 pass on the five cells, and in the stepped before/after pair
the upload bytes fall by the before build's copied-set padding fraction,
to within 5 %.

**Phase 3 — Packed layout.** BPP-ALLOC-001…008, BPP-SHD-001…003,
BPP-COR-001…004; runs only if Q3's gate opens it. The Memory Budget
table records the new `MAX_SKIN_SLOTS`. Exit: all six acceptance items
pass on the five cells, and the Phase 0 capacity prediction for the
size classes holds to within 10 %.

---

## 10. Decisions required

1. **Q1 — How are spans allocated?** Recommended: size classes. Phase 0
   picks the classes from the distribution; the largest class is 144.
   Each class has its own free list, so bases never move and allocation
   stays O(1). Padding is bounded by the gap between classes. The
   consequence is a small residual padding and per-class fragmentation.
   Alternative: exact spans with a best-fit free list and coalescing.
   Padding is zero, but fragmentation is unbounded until compaction, and
   compaction moves bases and re-uploads bind inverses (§6 row 3).
   Alternative: stop after Phase 2, copying bound bones but keeping the
   fixed stride. No shader or pool change and no capacity gain; this only
   touches `crates/renderer` and `byroredux` and needs no further PRD
   work.
   **Decided** (2026-12-01): size classes. Phase 0 picks the lengths;
   folded into BPP-ALLOC-001, -005 and §6 row 3.
2. **Q2 — What do the savings buy?** Recommended: keep `MAX_TOTAL_BONES`
   at 196 608 and let skinned capacity rise. Every past change to this
   budget was a spill in a dense cell (#1284), and the bytes are already
   paid. Alternative: shrink `MAX_TOTAL_BONES` to hold today's 1 364
   entities in fewer bytes. Saves VRAM, but the headroom stays where it
   is. Either way, BPP-ALLOC-007 keeps the entity count bounded by the
   `SkinSlot` buffers.
   **Decided** (2026-12-01): keep `MAX_TOTAL_BONES` at 196 608 and let
   skinned capacity rise; folded into BPP-G-004, BPP-ALLOC-004 and -007.
3. **Q3 — When does Phase 1 stop the work?** Recommended: go to Phase 2
   if the padding fraction on any baselined cell is 50 % or more, and to
   Phase 3 if any baselined cell spills or Q2 chose fewer bytes;
   otherwise withdraw after Phase 1. Alternative: commit to Phase 3 now.
   Saves a gate, but spends the shader and pool change on an unmeasured
   gain, the gap #7535 names.
   **Decided** (2026-12-01): the measured gate. With Q2 decided, Phase 2
   goes ahead if any baselined cell's padding fraction is 50 % or more,
   and Phase 3 only if a baselined cell spills; otherwise the PRD is
   withdrawn after Phase 1. Folded into Phases 1 and 3.

---

## 11. Document map

| Need | Go to |
|---|---|
| The frame's skin chain: palette compute, pre-skin, BLAS refit | [Vulkan Renderer § Per-frame draw](../engine/renderer.md#per-frame-draw) |
| `SkinnedMesh` and GPU skinning status | [Animation](../engine/animation.md), [ECS](../engine/ecs.md) |
| Bone-buffer sizes and their total | [Memory Budget § Scene Buffers](../engine/memory-budget.md#scene-buffers-per-frame-ssbos--ubos) |
| `skin.coverage`, the `skin=` stats | [Debug CLI § skin.coverage](../engine/debug-cli.md#skincoverage--skinned-blas-refit-coverage-m293-closure) |
| Live milestone state and published metrics | [ROADMAP.md](../../ROADMAP.md) |

---

## 12. Revision and review log

| Rev | Date | Change | Review |
|---|---|---|---|
| 1 | 2026-12-01 | First draft, from #7535 | — |
| 2 | 2026-12-01 | Review round 1 folded in: budget-raise history, Phase 2 padding initialisation (BPP-UPL-004), stepped bench for upload checks, copy-set definition, GpuInstance producers, ALLOC-007 split, terms, links | claude: revise |
| 3 | 2026-12-01 | Owner's answers to Q1–Q3 recorded (size classes; keep the bone budget, raise capacity; measured gate) and folded into BPP-G-003/004, BPP-ALLOC-001/004/005/007, §6, §7.2 and §9 | — |
| 4 | 2026-12-01 | PROPOSED → APPROVED | owner: approved |
| 5 | 2026-12-01 | APPROVED → ACTIVE: tracking issues filed (#7672 (parent). Phases: #7673 (0), #7674 (1), #7675 (2), #7676 (3)), each with acceptance criteria citing BPP IDs | — |
| 6 | 2026-12-01 | BPP-UPL-003 reads "its bound bones": in Phase 2 a span is still the 144-bone slot, so "its span" named the stride it meant to exclude. BPP-UPL-004's identity comes from slot 0 of `bind_inverses_persistent` by a device-side copy, so BPP-UPL-002's upload carries no padding (owner's choice in #7675; wording only, no promise change) | — |
| 7 | 2026-12-01 | ACTIVE → SHIPPED. Phase 0 exit `e10d9f12c` (distribution, size classes, GPU skinning section); Phase 1 `3d8350fd8` + `802c7f8ea` (telemetry; live padding 89.5–94.7 %, 0 spills; Q3 opens Phase 2 only); Phase 2 `79d729d78` (copy falls 89.5–95.5 %, exactly the bound bones); BPP-COR-003 `coverage: full` on all five cells at `94fd6019a` after #7711 (`b6aa50eeb`). Phase 3 (#7676) not built: closed by Q3 | — |
