# Bone-palette distribution

How many bones each game's skinned meshes bind. This is the evidence for the
[bone-palette packing PRD](../prd/bone-palette-packing.md) Phase 0 (#7673):
the bound-bone distribution, the size-class lengths it chooses (Q1), and the
padding fraction and skinned capacity those classes predict at the
196 608-bone budget (Q2). The palette itself is described in
[Vulkan Renderer § GPU skinning](renderer.md#gpu-skinning).

Measured 2026-12-01 at `a59097333` on every installed game. No game the
engine supports is missing from it.

## Method

`crates/nif/examples/r6_bone_count_survey.rs` parses every NIF in the given
archives and records `bone_refs.len()` of each `NiSkinInstance`,
`BSDismemberSkinInstance` and `BSSkinInstance`. The importer builds
`SkinnedMesh::bones` one-for-one from that list
(`crates/nif/src/import/mesh/skin.rs`), so it is the entity's bound bones.

```bash
cargo build --release -p byroredux-nif --example r6_bone_count_survey
target/release/examples/r6_bone_count_survey <archive>... \
    --classes 2,4,8,12,16,24,32,48,64,96,144
```

| Game | Archives |
|---|---|
| Oblivion | `Oblivion - Meshes.bsa`, `DLCShiveringIsles - Meshes.bsa` |
| Fallout 3 | `Fallout - Meshes.bsa` |
| Fallout: New Vegas | `Fallout - Meshes.bsa` |
| Skyrim LE | `Skyrim - Meshes.bsa` |
| Skyrim SE | `Skyrim - Meshes0.bsa`, `Skyrim - Meshes1.bsa` |
| Fallout 4 | `Fallout4 - Meshes.ba2`, `Fallout4 - MeshesExtra.ba2` |
| Fallout 76 | `SeventySix - Meshes.ba2`, `SeventySix - MeshesExtra.ba2` |
| Starfield | `Starfield - Meshes01.ba2`, `Starfield - Meshes02.ba2`, `Starfield - MeshesPatch.ba2` |

**Weighting.** Every skin instance in the archives counts once. A cell's
live mix weights each mesh by how often it is placed, which only the Phase 1
telemetry measures (#7674). The survey also reports the subset under an
actor-like directory (`actors`, `characters`, `creatures`, `armor`,
`clothes`): it holds 96–98 % of the skin instances on every game except
Fallout 76 (82.5 %) and Starfield (89.9 %), and its figures differ from the
whole set by at most 1.1 points of padding. The skins are worn content, not
props.

## Distribution

Share of skin instances by bound bones:

| Bound bones | Oblivion | Fallout 3 | Fallout: New Vegas | Skyrim LE | Skyrim SE | Fallout 4 | Fallout 76 | Starfield |
|---|---:|---:|---:|---:|---:|---:|---:|---:|
| 1–2 | 12.8 % | 33.7 % | 28.9 % | 75.9 % | 75.1 % | 46.1 % | 30.6 % | 29.3 % |
| 3–4 | 17.1 % | 19.7 % | 17.0 % | 10.8 % | 10.6 % | 2.5 % | 9.6 % | 7.6 % |
| 5–8 | 31.4 % | 16.0 % | 22.0 % | 4.5 % | 4.8 % | 19.4 % | 18.0 % | 7.2 % |
| 9–12 | 20.4 % | 10.9 % | 10.4 % | 1.8 % | 1.7 % | 23.0 % | 8.9 % | 3.5 % |
| 13–16 | 8.3 % | 7.4 % | 9.4 % | 1.5 % | 1.5 % | 1.5 % | 6.3 % | 5.0 % |
| 17–24 | 2.1 % | 9.2 % | 9.2 % | 2.3 % | 2.4 % | 2.0 % | 6.1 % | 19.0 % |
| 25–32 | 1.1 % | 1.3 % | 1.3 % | 1.1 % | 1.4 % | 1.5 % | 4.5 % | 8.0 % |
| 33–48 | 5.1 % | 1.3 % | 0.9 % | 1.9 % | 2.1 % | 1.8 % | 7.1 % | 12.1 % |
| 49–64 | 0.8 % | 0.3 % | 0.5 % | 0.1 % | 0.3 % | 1.5 % | 5.8 % | 6.0 % |
| 65–96 | 0.7 % | 0.1 % | 0.3 % | 0.2 % | 0.2 % | 0.5 % | 2.2 % | 2.0 % |
| 97–144 | 0.2 % | — | — | — | — | 0.2 % | 0.9 % | 0.3 % |
| > 144 | — | — | — | — | — | — | 6 instances | — |

The full per-count histograms are the `hist:` and `hist_actor:` lines of the
survey's output.

## Size classes (Q1)

**Chosen: 2, 4, 8, 12, 16, 24, 32, 48, 64, 96, 144** (11 classes). An
entity gets the smallest class at or above its bound bones. Each class is at
most twice the one below it, so an entity's padding is at most half its span
(a 1-bone mesh in class 2), and under 38 % of it above 2 bones.

The lists compared, by padding fraction over all skin instances (lowest and
highest of the eight games):

| Classes | Count | Padding fraction |
|---|---:|---|
| 144 (fixed stride, HEAD) | 1 | 87.3–97.3 % |
| 16, 32, … 144 (multiples of 16) | 9 | 36.4–77.6 % |
| 1, 2, 4, 8, 16, 32, 64, 144 | 8 | 22.2–30.1 % |
| 2, 10, 20, 40, 66, 144 (optimal for 6) | 6 | 27.2–35.9 % |
| 2, 5, 10, 17, 26, 40, 66, 144 (optimal for 8) | 8 | 20.2–23.7 % |
| 2, 5, 8, 12, 18, 26, 40, 57, 80, 144 (optimal for 10) | 10 | 16.1–19.8 % |
| **2, 4, 8, 12, 16, 24, 32, 48, 64, 96, 144** | **11** | **16.3–19.6 %** |

The "optimal" rows minimise the padding of the eight games with equal weight
per game (each game's histogram normalised). The chosen list matches the
10-class optimum within 0.5 points on every game, and its regular steps keep
the classes independent of this one survey. Below eight classes the padding
rises fast; above eleven it falls by less than a point per extra class,
while each class adds a free list that can strand spans.

## Predictions

At `MAX_TOTAL_BONES` = 196 608, with the identity span at palette index 0
reserved. "Capacity" is the skinned entities the budget holds before the
first spill if the live mix matches the archive's: the budget over the mean
span. It ignores per-class fragmentation, so it is an upper bound.

| Game | NIFs | Skin instances | p50 | p95 | p99 | Max | Padding, fixed stride | Padding, classes | Padding, classes (actor subset) | Mean span | Capacity | Capacity (actor subset) |
|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| Oblivion | 9,470 | 1,934 | 7 | 36 | 61 | 98 | 93.1 % | 17.0 % | 17.1 % | 11.9 | 16,491 | 16,359 |
| Fallout 3 | 10,989 | 2,304 | 4 | 19 | 45 | 76 | 95.1 % | 19.1 % | 19.0 % | 8.8 | 22,431 | 22,568 |
| Fallout: New Vegas | 14,881 | 4,153 | 5 | 19 | 47 | 80 | 94.7 % | 19.4 % | 19.2 % | 9.5 | 20,768 | 20,865 |
| Skyrim LE | 22,466 | 21,422 | 2 | 18 | 37 | 78 | 97.3 % | 19.3 % | 19.3 % | 4.8 | 40,935 | 42,060 |
| Skyrim SE | 32,709 | 26,940 | 2 | 21 | 40 | 78 | 97.1 % | 19.0 % | 19.0 % | 5.1 | 38,484 | 39,564 |
| Fallout 4 | 166,568 | 16,343 | 5 | 26 | 61 | 141 | 94.9 % | 19.6 % | 19.7 % | 9.1 | 21,654 | 21,621 |
| Fallout 76 | 63,305 | 13,894 | 6 | 58 | 95 | 153 | 89.5 % | 16.3 % | 16.0 % | 18.0 | 10,932 | 9,846 |
| Starfield | 68,459 | 5,896 | 15 | 55 | 77 | 128 | 87.3 % | 16.3 % | 16.2 % | 21.8 | 9,005 | 8,404 |

- **Padding (BPP-G-003).** The fixed stride leaves 87–97 % of every reserved
  span unused; the chosen classes leave 16–20 %.
- **Capacity (BPP-G-004, BPP-ALLOC-007).** The lowest figure across the
  games is **8 404** (Starfield, actor subset), 6.2 × today's 1 364. Phase 3
  sets `MAX_SKIN_SLOTS` to that floor. At that count the bones stop being the
  limit: each skinned entity also holds a `SkinSlot` vertex-output buffer and
  a skinned BLAS, whose memory scales with vertex count
  ([Memory Budget](memory-budget.md)). Phase 3 has to show those fit at the
  new cap.

## Findings outside the PRD

- **Fallout 76 has meshes above the 144-bone ceiling (#7677: kept at 144).**
  Six waving-flag meshes bind 153 bones (`meshes\animobjects\animobjectflagwaving.nif`,
  `meshes\animobjects\animobj_emote_wavingflag02.nif`,
  `meshes\props\w05_mqs_203p_flagwaving\w05_mqs_203p_flagwaving.nif` and
  three under `meshes\atx\setdressing\atx_flagwaving\`). The importer skips
  skinning for them, so they draw in bind pose. The ceiling is the PRD's
  non-goal BPP-NG-001. #7677 decided to keep it: raising it to 160 would cost
  every slot 11 % of the bone budget (`MAX_SKIN_SLOTS` 1 364 → 1 227) and
  recompile four shaders, for six props in a game with no cell-load target.
- **The maxima differed from the 2026-05-17 table** beside
  `MAX_BONES_PER_MESH` (`crates/core/src/ecs/components/skinned_mesh.rs`):
  Oblivion 98 (table 61), Fallout 3 76 (47), Skyrim 78 (77), Fallout 4 141
  (118), Fallout 76 153 (133), Starfield 128 (114). This survey includes the
  extra archives listed above; the cause of each difference was not
  investigated. That table now carries the figures above (#7677).

## Live padding on the baselined cells

Measured 2026-12-01 at `3d8350fd8` (bone-palette packing PRD §7.2 and §8,
#7674). Live padding is from a `renderer-static` capture; the copied-set
padding and the copy bytes are from a `renderer-stepped` run
(`--bench-camera static`, 240 frames at 1/60 s), whose last frame is the one
measured. "Bound-only" is what the same copy would move at 64 B per bound
bone. The FO4 runs carried an uncommitted profile edit that adds
`Fallout4 - Animations.ba2`; it can move the copied-set figures, not the live
ones.

| Cell | Skinned | Padding, live | Padding, copied set | `bone_world` copy | Bound-only | Spills |
|---|---:|---:|---:|---:|---:|---:|
| FNV `FreesideAtomicWrangler` | 106 | 91.9 % | 91.6 % | 681 984 B | 57 216 B | 0 |
| FO3 `MegatonPlayerHouse` | 3 | 92.1 % | 92.1 % | 27 648 B | 2 176 B | 0 |
| Oblivion `ICMarketDistrictTheGildedCarafe` | 10 | 93.0 % | 93.0 % | 92 160 B | 6 464 B | 0 |
| Skyrim SE `WhiterunDragonsreach` | 106 | 94.7 % | 95.5 % | 267 264 B | 12 096 B | 0 |
| FO4 `InstituteBioScience` | 86 | 89.5 % | 89.5 % | 718 848 B | 75 200 B | 0 |

Q3: every cell is at least 50 % padded, so Phase 2 (#7675) goes ahead; no
cell spills, so Phase 3 (#7676) does not run.

**Phase 2** (#7675, copy bound bones only). The same `renderer-stepped`
runs, before (`3d8350fd8`) and after, in one session on one host: the copy
moves exactly the bound bones, so it falls by the before build's
copied-set padding on every cell.

| Cell | Copy before | Copy after | Fall |
|---|---:|---:|---:|
| FNV `FreesideAtomicWrangler` | 681 984 B | 57 216 B | 91.6 % |
| FO3 `MegatonPlayerHouse` | 27 648 B | 2 176 B | 92.1 % |
| Oblivion `ICMarketDistrictTheGildedCarafe` | 92 160 B | 6 464 B | 93.0 % |
| Skyrim SE `WhiterunDragonsreach` | 267 264 B | 12 096 B | 95.5 % |
| FO4 `InstituteBioScience` | 718 848 B | 75 200 B | 89.5 % |
