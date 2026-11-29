# `.spt` foliage census

**Generated** by `crates/spt/examples/spt_billboard_census.rs --foliage`; do not edit.

Every `.spt` model the three base masters' `TREE` records name, per game: 151. A texture
name counts as shipped if a file of that name, in any folder and with any extension, is in
the texture archives the tool opens for the model's game.

## Leaf texture regions

Models with leaf quads (10002): 139 of 151. Every one has one quad per leaf map. Quads whose
aspect could not be compared (no `ICON`, or a zero side): 0.

| Leaf-map pairs in one definition | Share one quad |
|---|---:|
| naming the same texture | 127 of 133 |
| naming different textures | 5 of 502 |

Leaf card width ÷ height (4005, first ÷ second) against the quad's width ÷ height. "In
texture pixels" scales the quad by the size of the record's `ICON` texture. The mismatched row
pairs each card with every other leaf map's quad in pixels, and shows the share as a count
out of 478.

| Quad measured | Within 2 % | Within 5 % | Within 10 % |
|---|---:|---:|---:|
| in `ICON` texture pixels | 462 | 464 | 465 |
| in texture coordinates only | 327 | 329 | 330 |
| mismatched | 91 | 110 | 121 |

Models with a leaf map more than 2 % off in pixels (card ÷ quad):

- Oblivion `dtree01leaves`: 1.22, 1.22
- Oblivion `dtree02leaves`: 1.22, 1.22
- Oblivion `dtree04leaves`: 1.22, 1.22
- Oblivion `dtree10leaves`: 1.22, 1.22
- Oblivion `shrubenglishhollysnow`: 1.14
- Oblivion `shrubeuonymussu`: 1.05
- Oblivion `treesilverbirchforest01fa`: 1.03
- Oblivion `treesilverbirchforest01su`: 1.03
- Oblivion `treewhitepinefree`: 0.85, 0.85, 1.21, 1.21

Composite-map block: the quad 20005 has only 0 and 1 as values in 151 of 151 models, so it picks
out no region. A composite texture name (20002) is set in 24; it equals the `ICON` name in 8.

## Texture names in the definitions

Distinct (game, file name) pairs that are shipped. Read "not shipped" below beside these rates.

| Names from | Shipped |
|---|---:|
| trunk and branch (2000) | 49 of 49 |
| leaf maps (4003) | 14 of 231 |
| frond maps (14002) | 9 of 27 |
| record `ICON` | 145 of 145 (the tool stops on a missing one) |

Models whose trunk and branch texture name is not shipped (0): none.

## Fronds

Models with 13007 non-zero (the lead: fronds enabled): 1. Frond texture quads (10004) across all
models: 0. Distinct frond map names (14002): 22.

| Model with 13007 non-zero | Frond map textures | Leaf map textures |
|---|---|---|
| Fallout 3 `sycamore01` | `defaultfrond` (**not shipped**) | `treesycamoreleaves01` (**not shipped**), `treesycamoreleaves02` (**not shipped**) |

## Records without an `ICON`, and models without leaf quads

The leaf frequency is 6012 of the block before the last (see `Check::LeafSlot` in the
tag census); its name is a lead.

| Model | `TREE` records | `ICON` | Leaf frequency | Leaf quads | Leaf map textures |
|---|---|---|---:|---:|---|
| Oblivion `dtree01` | DementiaTree01 | **none** | 0 | 0 | `mtreeleaves02c` (**not shipped**) |
| Oblivion `dtree02` | DementiaTree02 | **none** | 0 | 0 | none |
| Oblivion `dtree04` | DementiaTree04 | **none** | 0 | 0 | `mtreeleaves02c` (**not shipped**) |
| Oblivion `dtree10` | DementiaTree10 | **none** | 0 | 0 | `mtreeleaves02c` (**not shipped**) |
| Oblivion `shrubdeadbush` | ShrubDeadBush | **none** | 30 | 0 | `fileloaderror` (**not shipped**) |
| Oblivion `shrubms14boxwood` | ShrubMS14Boxwood | shrubms14boxwoodleaves01.dds | 100 | 0 | `shrubms14boxwoodleaves01`, `shrubms14boxwoodleaves02` |
| Oblivion `treecottonwoodsu` | TreeCottonwoodSU | treecottonwoodleavessu.dds | 300 | 0 | `treecottonwoodleavessu` |
| Oblivion `treegreypoplarforestsu` | TreeGreyPoplarForestSU | treegreypoplarleavessu.dds | 200 | 0 | `treegreypoplarleavessu` |
| Oblivion `treekvatchburnt` | TreeKvatchBurnt | **none** | 0 | 0 | `fileloaderror` (**not shipped**) |
| Oblivion `treems14canvasfreesu` | TreeMS14CanvasFreeSU | treems14canvasleavessu.dds | 100 | 0 | `treems14canvasleaves01su` (**not shipped**), `treems14canvasleaves02su` (**not shipped**), `treems14canvasleaves03su` (**not shipped**) |
| Oblivion `treems14willowoakyoungsu` | TreeMS14WillowOakYoungSU | treems14willowoakleavessu.dds | 200 | 0 | `treems14willowoakleavessu` |
| Oblivion `treeyewforest` | TreeYewForest | treeyewleaves.dds | 400 | 0 | `treeyewleaves` |
