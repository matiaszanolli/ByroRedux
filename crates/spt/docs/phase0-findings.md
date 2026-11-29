# SpeedTree Phase 0 findings

The state of each verify item of the
[SpeedTree PRD](../../../docs/prd/speedtree-geometry.md) tracked in #7446, as of
2026-11-28. Numbers come from the generated reports beside this file:
[tag census](tag-census.md), [foliage census](foliage-census.md),
[billboard census](billboard-census.md), [record census](tree-record-census.md).
"151" is the distinct models the base masters' `TREE` records name; "159" is
every `.spt` in the four mesh archives. An item marked **open** has no source or
corpus test that settles it; the issue beside it names the phase that closes it.

## Summary

| Item | Question | State |
|---|---|---|
| V1 | Leaf-mesh section in vanilla files | closed: none |
| V2 | Level attribution, one-block-earlier storage, leaf slots | closed, except what a reused slot means (open, #7460, Phase 2) |
| V3 | Curve header and point values | shape closed; meaning open, #7460, Phase 2 |
| V4 | Fallout `SNAM` / `CNAM` layout | closed |
| V5 | Which models enable fronds | answered by an unverified name; open, #7461, Phase 3 |
| V6 | Are the quads the leaf-card regions | closed for 10002: yes |
| V7 | Leaf Curvature angle rule | set as an engine choice: each corner normal leans `atan(C)` outward ([EXAL Trees §8.4](../../../docs/engine/exal-trees.md#84-pipeline)) |
| V8 | What fixes world size | filed as #7459, Phase 2 |
| V9 | Main seed; seed per placement | main seed supported; assignment open, #7461, Phase 3 |
| V10 | How the original shades moving trees | open, #7462, Phase 4 |
| V11 | Collider fields, primitives, cut-off, Fallout | rule documented for Oblivion; the rest open, #7463, Phase 5 |
| V12 | Collision override on Fallout | open, #7463, Phase 5 |
| V13 | Reference-billboard framing | closed |
| V14 | Unfit reference images | closed: six exempted (PRD revisions 15 and 16) |
| V15 | `TREE.MODL` in later games | closed |
| V16 | Which `ICON`-less records are bare | closed: all six have nothing to draw leaves with |

## V2 — levels and leaf slots

- Each file holds `1014` blocks bounded by tags 1016 and 1017, each with
  6000–6017 once, and none of those tags outside a block (LevelBlocks,
  159 of 159). So a block is one level, in order from the trunk.
- The generation values 6010–6012 are stored one block early. The last
  block's three are 0, 1 and 0 in every file, and an earlier block's 6012 is 0
  only in the block before the last (LeafSlot, 159 of 159). That happens in
  exactly five definitions, `dtree01`, `02`, `04`, `10` and
  `treekvatchburnt`, whose records have no `ICON`. Read the other way, with
  each block holding its own values, every file's last level would have a
  frequency of zero. This is structural support for the offset; it does not
  verify the three names.
- The last block is the leaf block. Many branch settings that vary at other
  levels are the same there in every file, among them start angle and length
  segments ([tag census, Values by level](tag-census.md#values-by-level)). Its
  6004 curve varies widely. What a reused slot means in the leaf block cannot
  be tested from structure: **open**.
- Tags 15002–16012 also occur once per level. They are matched to levels by
  order, which no check tests.
- The unit of 6012 is open. As a count per parent branch it would ask for more
  than 100 000 leaves in 104 of the 151 (median product 720 000; a script that is
  not checked in), so a total for the level is the candidate reading
  ([EXAL Trees §8.3](../../../docs/engine/exal-trees.md#83-settings-the-generator-reads)).

## V3 — curves

Every curve in the 159 files parses (Curves): point first values run from 0 to 1
without decreasing, the third and fourth have length 1, and the fifth value and
the third header number are never negative. The first header number is at most
the second in every curve but some 6005 radius curves
([Curve headers](tag-census.md#curve-headers)); in the 151, all 87 such curves
are the leaf block's `0.001 0 0`. The four "profile" curves are `0 1 0` in
nearly all files. All of this fits a header of low, high and spread, and points
of position, value, tangent direction and tangent length, but none of it tells
that reading from another. **Open**: a generator-fit test (TREE-VER-010).

## V5 — fronds

- Tag 13007 (lead: fronds enabled) is set in one of the 151: Fallout 3's
  `sycamore01`. The New Vegas archive's `sycamore01`, which no New Vegas
  `TREE` record names, sets it too. With so few positives no corpus check can
  test the name: **open**.
- No definition has a frond texture quad (10004), so none picks a frond region
  out of the `ICON` texture. `sycamore01` names the frond map `DefaultFrond`,
  and no `.bsa` in the three games' `Data` folders holds a file of that name.
- Tag 13008 was reported as a verified name on the strength of FrondMapCount.
  Every file has one frond map, so the check compared 1 with 1 and could not
  fail for any tag that is always 1. The census now treats a count check as
  uninformative unless the count varies: **three** names are verified, not four.

## V6 — leaf texture regions

For the 139 models that have leaf quads (10002), there is one per leaf map. A
quad's width ÷ height, scaled by the size of the record's `ICON` texture, agrees
within 2 % with the leaf card's width ÷ height (4005) for 462 of 478 leaf maps.
Mismatched pairs agree for about 91 of 478, and ignoring the texture's size for
327. Leaf maps naming one texture share a quad in 127 of 133 pairs, against 5
of 502 for different names. So quad *i* is the region of the `ICON` texture that
leaf map *i* draws, and 4005's first two numbers give the card's proportion
(its scale is not tested). The leaf maps' own names are mostly not files the
games ship (14 of 231), as expected if the `ICON` texture is what is drawn. The
composite-map quad 20005 picks out no region.

10002 stays "open" in the parameter table, because that table verifies a name
only on a check every file passes and 16 leaf maps miss. Twelve models have no
leaf quad; what their cards sample is an engine choice for the generator design.

## V9 — seeds

[UESP](https://en.uesp.net/wiki/Oblivion_Mod:Mod_File_Format/TREE) calls `SNAM`
SpeedTree seeds, and the [Construction Set wiki](https://cs.uesp.net/wiki/Tree)
says they are numbers added in SpeedTreeCAD. Definition tag 2005 is listed in
its record's `SNAM` for 142 of the 152 records that have one
([record census](tree-record-census.md)). That supports reading 2005 as the
definition's seed; it is not an all-files check. Neither page, nor a web search
on 2026-11-28, says which seed a placement gets: **open**. TREE-GEN-015 needs a
stable choice either way.

## V10 — how the original lights moving trees

The Construction Set wiki describes a canopy shadow drawn to the record's Shadow
Radius, and darkening of the trunk and inner leaves (Branch and Leaf Dimming).
No source read says whether any shadow follows moving branches or leaves. Also
read: the [GECK wiki](https://geckwiki.com) setting list (names only) and a
[community INI guide](https://stepmodifications.org/wiki/Guide:Oblivion_INI/SpeedTree),
which says only that `iCanopyShadowScale` affects distant trees' shadows.
**Open**; the deviation (PRD §6 row 7) stays unverified.

## V11 and V12 — collision

The [Construction Set wiki](https://cs.uesp.net/wiki/Tree), for Oblivion: hulls
are made from the trunk's height and radius in the `.spt`; small values, such as
a bush's, get none; a `.nif` of the same name in `Data\Meshes\Trees` makes one
by hand. It gives no tag, no size cut-off and no use for the definition's own
collision shapes (12002 and 12003, in 11 files). The GECK wiki's Tree page says
nothing about collision. **Open.**

Counted 2026-11-28: files directly in `meshes\trees\` whose stem is a shipped
`.spt` model: **17** in Oblivion (7 in `Oblivion - Meshes.bsa`, 10 in
`DLCShiveringIsles - Meshes.bsa`, all models a `TREE` record names), none in the
Fallout 3 or New Vegas mesh archive. PRD TREE-COL-002 says seven. So vanilla
Fallout data cannot show whether the override applies there.

## V14 — exemption list (TREE-VER-009)

All 151 reference billboards were viewed on 2026-11-28, before any tree was
generated. Six are painted pictures, not renders of the geometry. Their names
all contain `ms14`:

| Model | Image |
|---|---|
| `treems14canvasfreesu` | blank canvas in a tree's shape |
| `treems14willowoakforest01su` | brush-textured shape |
| `treems14willowoakforestsu` | brush-textured shape |
| `treems14willowoakfreesu` | brush-textured shape, nearly solid |
| `treems14willowoakyoungsu` | flat blobs |
| `shrubms14boxwood` | dark flat blobs, nearly solid |

The owner chose on 2026-11-28 to excuse all six from the height check (TREE-GEN-008, whose target is
read from the image) and to leave them out of the recognition score (PRD
revisions 15 and 16). The other
per-tree checks and owner review still apply. Five are in the held-out
`canvas+willowoak` group and `shrubms14boxwood` is in the tuning set, so the
held-out set would score 60 models, not 65. Solidity alone does not find them:
several ordinary shrubs are as solid. `wastelandundergrowth01`, whose image does
not reach the bottom edge, is a normal render and is not on the list.

## V16 — records without an `ICON`

The six are `DementiaTree01`, `02`, `04`, `10`, `TreeKvatchBurnt` and
`ShrubDeadBush`. None of their definitions has a leaf quad, and with no `ICON`
there is no foliage texture. Five also read a leaf frequency of zero;
`shrubdeadbush` reads 30 and names only `FileLoadError`
([foliage census](foliage-census.md#records-without-an-icon-and-models-without-leaf-quads)).
The reference images of all six show bare wood. The `…leaves` variants of the
four `dtree` models are separate definitions with an `ICON`.

## Two components with nothing to texture them

Under PRD §3 a variant is **Generated** only if every enabled component has its
texture, and TREE-G-001 requires every vanilla model to reach it. Two cannot, if
the settings are read as enabling the component:

- `shrubdeadbush`: leaf frequency 30, but no `ICON` and no leaf quad.
- Fallout 3 `sycamore01`: 13007 set, but no frond quad, and its frond map
  `DefaultFrond` does not ship.

The owner chose on 2026-11-28 that foliage and fronds count only with a texture
source (TREE-GEN-031, PRD revisions 15 and 16).

## Placement mix

In Fallout 3's main worldspace 38 672 of 38 686 `.spt` placements are
`WastelandUndergrowth01` or `WastelandShrub01`. In New Vegas's, 17 998 of
18 050 are `WastelandShrub01`, with 51 `EuonymusBush01` and one `WhiteOak01`
([record census](tree-record-census.md)). So shrubs decide how those two games
look and what their forests cost. Fallout's trunk collision fixtures are
`OasisElm01` and that one oak.
