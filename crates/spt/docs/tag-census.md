# SpeedTree `.spt` tag census

**Generated** by `crates/spt/examples/spt_census.rs`; do not edit. The command is in
that file's header. Method and provenance: `crates/spt/src/recon/census.rs`.

## Corpus

| Archive | `.spt` files |
|---|---:|
| `Fallout New Vegas/Data/Fallout - Meshes.bsa` | 10 |
| `Fallout 3 goty/Data/Fallout - Meshes.bsa` | 10 |
| `Oblivion/Data/Oblivion - Meshes.bsa` | 113 |
| `Oblivion/Data/DLCShiveringIsles - Meshes.bsa` | 26 |

## Walk

159 of 159 files walked to exactly their last byte.

## Checks

| Check | Claim | Files passing |
|---|---|---:|
| VersionString | tag 1000 holds the string `__IdvSpt_02_` | 159 / 159 |
| LevelCount | tags 6000, 15003 and 16002 each occur exactly `1014` times | 159 / 159 |
| LeafMapCount | tag 4003 occurs exactly `1006` times | 159 / 159 |
| FrondMapCount | tag 14002 occurs exactly `13008` times | 159 / 159 |
| TexturePaths | every non-empty string of 2000, 4003 and 14002 names a .tga or .dds file | 159 / 159 |
| Curves | every curve string parses; point first values run from 0 to 1 without decreasing; each point's third and fourth values have length 1; each fifth value and the third header number are not negative | 159 / 159 |
| UnitQuads | every value in the quads of 10002, 10003 and 20005 lies in 0..=1 | 159 / 159 |
| LevelBlocks | there are `1014` blocks bounded by 1016 and 1017, each holding 6000–6017 once, and none of those tags lies outside a block | 159 / 159 |
| LeafSlot | the last block's 6010, 6011 and 6012 are 0, 1 and 0, and an earlier block's 6012 is 0 only in the block before the last | 159 / 159 |
| LeafQuadCount | 10002 holds either no quad or exactly `1006` quads | 159 / 159 |

## Shapes the runtime dictionary disagrees with

- 10004: runtime `U32`, census `Some(ArrayBytes { stride: 32 })`
- 13001: runtime `String`, census `Some(Bare)`
- 13005: runtime `MaybeStringElseBare`, census `Some(String)`
- 13008: runtime `FixedBytes(11)`, census `Some(U32)`
- 13013: runtime `FixedBytes(4)`, census `Some(U32)`

## Levels and fronds

- 3 levels (tag 1014): 26 files
- 4 levels (tag 1014): 121 files
- 5 levels (tag 1014): 12 files
- Files with tag 13007 non-zero: `Fallout 3 goty/Data/Fallout - Meshes.bsa: trees\sycamore01.spt`, `Fallout New Vegas/Data/Fallout - Meshes.bsa: trees\sycamore01.spt`
- Files whose block before the last has 6012 = 0 (read as a leaf frequency of zero): `Oblivion/Data/DLCShiveringIsles - Meshes.bsa: trees\dtree01.spt`, `Oblivion/Data/DLCShiveringIsles - Meshes.bsa: trees\dtree02.spt`, `Oblivion/Data/DLCShiveringIsles - Meshes.bsa: trees\dtree04.spt`, `Oblivion/Data/DLCShiveringIsles - Meshes.bsa: trees\dtree10.spt`, `Oblivion/Data/Oblivion - Meshes.bsa: trees\treekvatchburnt.spt`

## Values by level

Distinct payloads of each repeated tag across the corpus, split by the level that holds it.
A tag with one value at a level is the same in every file there. 6000–6017 are matched to
levels by their enclosing block (LevelBlocks); the others by order of occurrence, which no
check here tests.

| Tag | Trunk | Middle | Last | Name lead |
|---:|---:|---:|---:|---|
| 6000 | 50 | 55 | 1 | disturbance curve |
| 6001 | 8 | 46 | 2 | gravity curve |
| 6002 | 20 | 47 | 1 | flexibility curve |
| 6003 | 23 | 15 | 2 | flexibility profile curve |
| 6004 | 40 | 130 | 75 | length curve (leaf block: placement distance) |
| 6005 | 51 | 89 | 2 | radius curve |
| 6006 | 50 | 37 | 1 | radius profile curve |
| 6007 | 8 | 114 | 1 | start angle curve |
| 6008 | 18 | 5 | 2 | cross-section segments |
| 6009 | 16 | 17 | 1 | length segments |
| 6010 | 17 | 18 | 1 | next level: first generation point |
| 6011 | 17 | 14 | 1 | next level: last generation point |
| 6012 | 40 | 40 | 1 | next level: frequency |
| 6013 | 9 | 7 | 1 | bark U tiling |
| 6014 | 21 | 20 | 3 | bark V tiling |
| 6015 | 2 | 2 | 1 | bark U absolute |
| 6016 | 2 | 2 | 1 | bark V absolute |
| 6017 | 19 | 48 | 2 | gravity profile curve |
| 15002 | 2 | 2 | 1 | random bark V offset |
| 15003 | 7 | 5 | 1 | bark twist |
| 16002 | 13 | 3 | 1 | segment packing exponent |
| 16003 | 7 | 1 | 1 | flare count |
| 16004 | 8 | 1 | 1 | flare balance |
| 16005 | 9 | 1 | 1 | flare radial influence |
| 16006 | 6 | 1 | 1 | flare radial influence variance |
| 16007 | 13 | 1 | 1 | flare radial exponent |
| 16008 | 15 | 1 | 1 | flare radial distance |
| 16009 | 6 | 1 | 1 | flare radial distance variance |
| 16010 | 17 | 1 | 1 | flare length distance |
| 16011 | 6 | 1 | 1 | flare length distance variance |
| 16012 | 10 | 1 | 1 | flare length exponent |

## Curve headers

Each curve has three header numbers before its points.

| Tag | Curves | First ≤ second | Header is 0 1 0 | Name lead |
|---:|---:|---:|---:|---|
| 6000 | 622 | 622 | 190 | disturbance curve |
| 6001 | 622 | 622 | 26 | gravity curve |
| 6002 | 622 | 622 | 5 | flexibility curve |
| 6003 | 622 | 622 | 615 | flexibility profile curve |
| 6004 | 622 | 622 | 0 | length curve (leaf block: placement distance) |
| 6005 | 622 | 527 | 0 | radius curve |
| 6006 | 622 | 622 | 612 | radius profile curve |
| 6007 | 622 | 622 | 0 | start angle curve |
| 6017 | 622 | 622 | 605 | gravity profile curve |
| 13005 | 159 | 159 | 159 | frond profile curve |

## Parameter table

Names are leads. "open" means no check here tests the name.

| Tag | Family | Shape | Files | Per file | Occurrences | Name lead | Name status |
|---:|---:|---|---:|---|---:|---|---|
| 1000 | 2 | String | 159 | 1 | 159 | file version string | verified (VersionString) |
| 1001 | 2 | Bare | 159 | 1 | 159 | section marker | marker |
| 1002 | 2 | Bare | 159 | 1 | 159 | section marker | marker |
| 1003 | 2 | Bare | 159 | 1 | 159 | section marker | marker |
| 1004 | 2 | Bare | 159 | 1 | 159 | section marker | marker |
| 1005 | 2 | Bare | 159 | 1 | 159 | section marker | marker |
| 1006 | 2 | U32 | 159 | 1 | 159 | number of leaf texture maps | verified (LeafMapCount) |
| 1007 | 2 | Bare | 158 | 1–6 | 527 | section marker | marker |
| 1008 | 2 | Bare | 158 | 1–6 | 527 | section marker | marker |
| 1009 | 2 | Bare | 159 | 1 | 159 | section marker | marker |
| 1010 | 2 | Bare | 159 | 1 | 159 | section marker | marker |
| 1011 | 2 | Bare | 159 | 1 | 159 | section marker | marker |
| 1012 | 2 | Bare | 159 | 1 | 159 | section marker | marker |
| 1014 | 2 | U32 | 159 | 1 | 159 | number of levels | verified (LevelCount) |
| 1015 | 2 | Bare | 159 | 1 | 159 | section marker | marker |
| 1016 | 2 | Bare | 159 | 3–5 | 622 | section marker | marker |
| 1017 | 2 | Bare | 159 | 3–5 | 622 | section marker | marker |
| 2000 | 1 | String | 159 | 1 | 159 | trunk and branch texture | open |
| 2001 | 2 | U32 | 159 | 1 | 159 | LOD far distance | open |
| 2002 | 2 | U8 | 159 | 1 | 159 |  | no name |
| 2003 | 2 | U32 | 159 | 1 | 159 | LOD near distance | open |
| 2005 | 2 | U32 | 159 | 1 | 159 | main seed | open |
| 2006 | 2 | U32 | 159 | 1 | 159 | size | open |
| 2007 | 2 | U32 | 159 | 1 | 159 | size variance | open |
| 3000 | 3 | U32 | 159 | 1 | 159 | blossom distance | open |
| 3001 | 3 | U32 | 159 | 1 | 159 | blossom depth | open |
| 3002 | 3 | U32 | 159 | 1 | 159 | blossom weight | open |
| 3003 | 3 | U8 | 159 | 1 | 159 |  | no name |
| 3004 | 3 | U32 | 159 | 1 | 159 |  | no name |
| 3005 | 3 | U32 | 159 | 1 | 159 |  | no name |
| 3006 | 3 | U8 | 159 | 1 | 159 |  | no name |
| 3007 | 3 | U32 | 159 | 1 | 159 | leaf placement tolerance | open |
| 3008 | 3 | U32 | 159 | 1 | 159 | leaf collision mode | open |
| 3009 | 3 | U8 | 159 | 1 | 159 | leaf dimming on | open |
| 3010 | 3 | U32 | 159 | 1 | 159 | leaf dimming amount | open |
| 4000 | 3 | U8 | 158 | 1–6 | 527 | make blossom | open |
| 4001 | 3 | Vec3 | 158 | 1–6 | 527 | leaf colour | open |
| 4002 | 3 | U32 | 158 | 1–6 | 527 | leaf orientation variance | open |
| 4003 | 1 | String | 158 | 1–6 | 527 | leaf texture of one leaf map | open |
| 4004 | 3 | Vec3 | 158 | 1–6 | 527 | leaf texture origin | open |
| 4005 | 3 | Vec3 | 158 | 1–6 | 527 | leaf card size / 100 | open |
| 4006 | 3 | Vec3 | 158 | 1–6 | 527 |  | no name |
| 4007 | 3 | U32 | 158 | 1–6 | 527 |  | no name |
| 5000 | 11 | Vec3 | 159 | 1 | 159 |  | no name |
| 5001 | 11 | Vec3 | 159 | 1 | 159 |  | no name |
| 5002 | 11 | Vec3 | 159 | 1 | 159 |  | no name |
| 5003 | 11 | Vec3 | 159 | 1 | 159 |  | no name |
| 5004 | 11 | Vec3 | 159 | 1 | 159 |  | no name |
| 5005 | 11 | U32 | 159 | 1 | 159 |  | no name |
| 5006 | 11 | U8 | 159 | 1 | 159 |  | no name |
| 6000 | 4 | String | 159 | 3–5 | 622 | disturbance curve | open |
| 6001 | 4 | String | 159 | 3–5 | 622 | gravity curve | open |
| 6002 | 4 | String | 159 | 3–5 | 622 | flexibility curve | open |
| 6003 | 4 | String | 159 | 3–5 | 622 | flexibility profile curve | open |
| 6004 | 4 | String | 159 | 3–5 | 622 | length curve (leaf block: placement distance) | open |
| 6005 | 4 | String | 159 | 3–5 | 622 | radius curve | open |
| 6006 | 4 | String | 159 | 3–5 | 622 | radius profile curve | open |
| 6007 | 4 | String | 159 | 3–5 | 622 | start angle curve | open |
| 6008 | 4 | U32 | 159 | 3–5 | 622 | cross-section segments | open |
| 6009 | 4 | U32 | 159 | 3–5 | 622 | length segments | open |
| 6010 | 4 | U32 | 159 | 3–5 | 622 | next level: first generation point | open |
| 6011 | 4 | U32 | 159 | 3–5 | 622 | next level: last generation point | open |
| 6012 | 4 | U32 | 159 | 3–5 | 622 | next level: frequency | open |
| 6013 | 4 | U32 | 159 | 3–5 | 622 | bark U tiling | open |
| 6014 | 4 | U32 | 159 | 3–5 | 622 | bark V tiling | open |
| 6015 | 4 | U8 | 159 | 3–5 | 622 | bark U absolute | open |
| 6016 | 4 | U8 | 159 | 3–5 | 622 | bark V absolute | open |
| 6017 | 4 | String | 159 | 3–5 | 622 | gravity profile curve | open |
| 8000 | 5 | Bare | 159 | 1 | 159 | section marker | marker |
| 8001 | 5 | Bare | 159 | 1 | 159 | section marker | marker |
| 8002 | 5 | U32 | 159 | 1 | 159 | branch lighting style | open |
| 8003 | 5 | 52 bytes | 159 | 1 | 159 | branch material | open |
| 8004 | 5 | U32 | 159 | 1 | 159 | leaf lighting style | open |
| 8005 | 5 | 52 bytes | 159 | 1 | 159 | leaf material | open |
| 8006 | 5 | U32 | 159 | 1 | 159 | leaf lighting adjust | open |
| 8007 | 5 | U32 | 159 | 1 | 159 | static lighting and shadow mode | open |
| 8008 | 5 | U32 | 159 | 1 | 159 | frond lighting style | open |
| 8009 | 5 | 52 bytes | 159 | 1 | 159 | frond material | open |
| 9000 | 6 | Bare | 159 | 1 | 159 | section marker | marker |
| 9001 | 6 | Bare | 159 | 1 | 159 | section marker | marker |
| 9002 | 6 | U32 | 159 | 1 | 159 | leaf LOD transition method | open |
| 9003 | 6 | U32 | 159 | 1 | 159 | leaf LOD radius | open |
| 9004 | 6 | U32 | 159 | 1 | 159 | leaf LOD exponent | open |
| 9005 | 6 | Bare | 159 | 1 | 159 | section marker | marker |
| 9006 | 6 | Bare | 159 | 1 | 159 | section marker | marker |
| 9007 | 6 | U32 | 159 | 1 | 159 | branch LOD count | open |
| 9008 | 6 | U32 | 159 | 1 | 159 | branch LOD minimum volume | open |
| 9009 | 6 | U32 | 159 | 1 | 159 | leaf LOD size | open |
| 9010 | 6 | U32 | 159 | 1 | 159 | leaf LOD reduction | open |
| 9011 | 6 | U32 | 159 | 1 | 159 | leaf LOD count | open |
| 9012 | 6 | U32 | 159 | 1 | 159 | branch LOD maximum volume | open |
| 9013 | 6 | U32 | 159 | 1 | 159 | branch LOD fuzziness | open |
| 9014 | 6 | U32 | 159 | 1 | 159 | branch LOD retention | open |
| 10000 | 7 | Bare | 159 | 1 | 159 | section marker | marker |
| 10001 | 7 | Bare | 159 | 1 | 159 | section marker | marker |
| 10002 | 7 | count × 32 bytes | 159 | 1 | 159 | leaf texture quads | open |
| 10003 | 7 | count × 32 bytes | 159 | 1 | 159 | 360-degree billboard texture quads | open |
| 10004 | 7 | count × 32 bytes | 159 | 1 | 159 | frond texture quads | open |
| 11000 | 8 | Bare | 159 | 1 | 159 | section marker | marker |
| 11001 | 8 | Bare | 159 | 1 | 159 | section marker | marker |
| 11002 | 8 | U32 | 159 | 1 | 159 | first level the wind moves | open |
| 12000 | 8 | Bare | 11 | 1 | 11 | section marker | marker |
| 12001 | 8 | Bare | 11 | 1 | 11 | section marker | marker |
| 12002 | 8 | 16 bytes | 11 | 1 | 11 | collision sphere | open |
| 12003 | 8 | 20 bytes | 11 | 1–3 | 15 | collision capsule | open |
| 13000 | 9 | Bare | 159 | 1 | 159 | section marker | marker |
| 13001 | 9 | Bare | 159 | 1 | 159 | section marker | marker |
| 13002 | 9 | U32 | 159 | 1 | 159 | frond level | open |
| 13003 | 9 | U32 | 159 | 1 | 159 | frond blades or extruded profile | open |
| 13004 | 9 | U32 | 159 | 1 | 159 | blades per frond | open |
| 13005 | 9 | String | 159 | 1 | 159 | frond profile curve | open |
| 13006 | 9 | U32 | 159 | 1 | 159 | frond profile segments + 1 | open |
| 13007 | 9 | U8 | 159 | 1 | 159 | fronds enabled | open |
| 13008 | 9 | U32 | 159 | 1 | 159 | number of frond texture maps | open (FrondMapCount passes, but the count never varies) |
| 13009 | 9 | U32 | 159 | 1 | 159 | frond LOD count | open |
| 13010 | 9 | U32 | 159 | 1 | 159 | frond LOD maximum area | open |
| 13011 | 9 | U32 | 159 | 1 | 159 | frond LOD minimum area | open |
| 13012 | 9 | U32 | 159 | 1 | 159 | frond LOD fuzziness | open |
| 13013 | 9 | U32 | 159 | 1 | 159 | frond LOD retention | open |
| 14000 | 10 | Bare | 159 | 1 | 159 | section marker | marker |
| 14001 | 10 | Bare | 159 | 1 | 159 | section marker | marker |
| 14002 | 10 | String | 159 | 1 | 159 | frond texture of one frond map | open |
| 14003 | 10 | U32 | 159 | 1 | 159 |  | no name |
| 14004 | 10 | U32 | 159 | 1 | 159 | frond size factor | open |
| 14005 | 10 | U32 | 159 | 1 | 159 | frond minimum offset angle | open |
| 14006 | 10 | U32 | 159 | 1 | 159 | frond maximum offset angle | open |
| 14007 | 10 | U32 | 159 | 1 | 159 | frond minimum length segments | open |
| 14008 | 10 | U32 | 159 | 1 | 159 | frond minimum profile segments | open |
| 15000 | 10 | Bare | 159 | 1 | 159 | section marker | marker |
| 15001 | 10 | Bare | 159 | 1 | 159 | section marker | marker |
| 15002 | 10 | U8 | 159 | 3–5 | 622 | random bark V offset | open |
| 15003 | 10 | U32 | 159 | 3–5 | 622 | bark twist | open |
| 16000 | 10 | Bare | 159 | 1 | 159 | section marker | marker |
| 16001 | 10 | Bare | 159 | 1 | 159 | section marker | marker |
| 16002 | 10 | U32 | 159 | 3–5 | 622 | segment packing exponent | open |
| 16003 | 10 | U32 | 159 | 3–5 | 622 | flare count | open |
| 16004 | 10 | U32 | 159 | 3–5 | 622 | flare balance | open |
| 16005 | 10 | U32 | 159 | 3–5 | 622 | flare radial influence | open |
| 16006 | 10 | U32 | 159 | 3–5 | 622 | flare radial influence variance | open |
| 16007 | 10 | U32 | 159 | 3–5 | 622 | flare radial exponent | open |
| 16008 | 10 | U32 | 159 | 3–5 | 622 | flare radial distance | open |
| 16009 | 10 | U32 | 159 | 3–5 | 622 | flare radial distance variance | open |
| 16010 | 10 | U32 | 159 | 3–5 | 622 | flare length distance | open |
| 16011 | 10 | U32 | 159 | 3–5 | 622 | flare length distance variance | open |
| 16012 | 10 | U32 | 159 | 3–5 | 622 | flare length exponent | open |
| 16013 | 10 | U32 | 159 | 1 | 159 | flare seed | open |
| 16014 | 10 | U32 | 159 | 1 | 159 | leaf LOD transition / 2 | open |
| 18000 | 10 | Bare | 159 | 1 | 159 | section marker | marker |
| 18001 | 10 | Bare | 159 | 1 | 159 | section marker | marker |
| 18002 | 10 | Vec3 | 159 | 1 | 159 |  | no name |
| 18003 | 10 | Vec3 | 159 | 1 | 159 |  | no name |
| 18004 | 10 | Vec3 | 159 | 1 | 159 |  | no name |
| 18005 | 10 | String | 159 | 1 | 159 | self-shadow texture | open |
| 19000 | 10 | Bare | 159 | 1 | 159 | section marker | marker |
| 19001 | 10 | Bare | 159 | 1 | 159 | section marker | marker |
| 19002 | 10 | U32 | 159 | 1 | 159 |  | no name |
| 20000 | 10 | Bare | 159 | 1 | 159 | section marker | marker |
| 20001 | 10 | Bare | 159 | 1 | 159 | section marker | marker |
| 20002 | 10 | String | 159 | 1 | 159 | composite texture | open |
| 20003 | 10 | U8 | 159 | 1 | 159 |  | no name |
| 20004 | 10 | U8 | 159 | 1 | 159 |  | no name |
| 20005 | 10 | 32 bytes | 159 | 1 | 159 | texture quad | open |
| 21000 | 10 | U32 | 157 | 1 | 157 | wind leaf rock angle | open |
| 21001 | 10 | U32 | 157 | 1 | 157 | wind leaf rustle angle | open |
| 22000 | 10 | U8 | 157 | 1 | 157 | propagate flexibility upward | open |
