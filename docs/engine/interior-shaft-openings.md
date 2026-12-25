# Interior shaft openings: inventory (VLM-INT-001)

**State on 2026-11-07.** A partial inventory: the cells below were measured in the running engine
(`entities FogVolume`, `inspect`, `sky.dump`, `render.debug volumetric_radiance`), not read from the ESM.
It is the evidence for [VLM-INT-001 / -006](../prd/volumetric-lighting.md) so far, and it records where the
base-ESM census and the live engine disagree. The design and the findings behind it are in
[Interior Godrays Status](interior-godrays-status.md).

The 2026-11-29 recheck adds [live converter ratios by placed reference](#live-beam-converter-fixture-coverage-2026-11-29)
and the [Nellis aperture geometry inventory](#nellis-hangar-aperture-geometry-2026-11-29). The 2026-12-24 pass adds
[the last three FO4 cells](#db-technical-high-school-trinity-tower-and-institute-rotunda-openings-2026-12-24-6727).
The 2026-12-25 run publishes [full base and DLC converter coverage](#live-beam-converter-coverage-base-and-dlc-2026-12-25).

## How an entry was made

1. Boot the cell held open: `byroredux --esm <Game.esm> --cell <Cell> --bsa … --bench-hold`, with
   `BYRO_DEBUG_SERVER=1 BYRO_DEBUG_PORT=<port>` in the environment (use a fresh port: a just-killed engine can
   leave the old one bound, and the server then reports `did not bind`).
2. `entities FogVolume` lists every fog volume; `inspect <id>` gives its profile, bounds and world transform.
3. `sky.dump` prints the portal sun and the Show Sky gate the cell's volume receives; `time.set 12` and
   `time.set 0` give the day and night pair (`BYRO_HOUR` is not applied to an interior boot).
4. `render.debug volumetric_radiance` isolates the sun-driven light; `volumetric_term` is opacity-floored and
   must not be used to judge a shaft.

## Cells

| Game | Cell | Show Sky | Marked planes | Media | Converter | Result |
|---|---|---|---|---|---|---|
| none | `--godray-lab` (lab) | set by the lab | 0, an unmarked 200 BU hole | 1 room dust box | the unmarked-hole path | `interior-godrays.sh` passes (centre delta 45.5, side 22.2) |
| none | `--godray-lab-marked` (lab) | false | 1 (200 x 200 BU under the roof) | 1 room dust box | the marked-aperture path | column 40.63 against 40.63 for an open hole, sealed control 0.00 |
| FNV | `NellisHangar1` | false | 32 `SkyAperture` planes (about 8 m x 1.4 m, tilted 40 degrees from vertical) | 32 `Homogeneous` boxes | `NVNellisHangarInteriorLightBeam` (4 panels per placed asset) | sun-driven shaft after VLM-INT-007: shaft region 28.3 at noon against 21.6 at midnight (radiance), 46.4 against 42.1 (finished) |
| FNV | `Vault11a` | false | 0 | 14 passive `Homogeneous` cones (the census counts 14 `FXLightBeamSuperWide01` placements); 0 before the loader fix | `fnv_superwide_beam_volume_from_mesh` | passive medium beside local lights, not a sky shaft |
| FNV | `SLAbandonedShack03INT` | false | 0 | 5 `Homogeneous` cones (the census counts 5); 0 before the loader fix | `authored_cone_beam_volume_from_mesh` | passive medium, no marked plane |
| FNV | `HooverDamIntPowerPlant01b` | false | 0 | 47 cones and 19 boxes; 0 cones before the loader fix | the cone converters | passive media beside local lights |

## What the inventory shows so far

- Only one real cell produces a converted, marked-aperture shaft: `NellisHangar1`. The other FNV cells' beams are
  passive cones beside local lights: the converters mark no `SkyAperture` for them, by design.
- **The census and the engine now agree, after a loader bug.** `synth_child.rs` returned a bare placement
  root for every model whose name contains `fxlight`, so no `FXLightBeam*` placement ever loaded its NIF and no
  beam converter ran in the live engine (the converters' unit tests used synthetic meshes, which is why nothing
  caught it). The branch now keeps the early return only for `fxlightrays` and for `fxlight` bases with `LIGH`
  data (`is_fxlight_sprite_placement`). Measured after the change: `Vault11a` 14 cones for 14 placements,
  `SLAbandonedShack03INT` 5 for 5. A beam card no converter claims is still dropped from the raster by the
  `IsFxMesh` texture rule, so it adds an entity and no draw.
- **The exemption is limited to `GameKind::Fallout3NV` (#6731).** Oblivion also ships `fxlightbeam*.nif`, but its
  converter coverage and beam texture paths are unmeasured, so it keeps the synthetic path. FO3 shares the game
  kind and was measured on 2026-11-07 by running `fnv_baked_beam_converter_coverage` against FO3's
  `Fallout - Meshes.bsa`: all 22 beam models it lists that exist there convert (`NVFXLightBeamStreetLight` and
  `FXLightBeamNVStrip` are FNV-only). Widen the gate per game only after the same census.
- The converted Nellis planes are thin ribbons, so the sun slab through each is about 0.7 m thick. That, with a
  portal sun of about 1.0 and 0.01 / m haze, is why the shaft was invisible before VLM-INT-007 and is faint after it.
- Not yet inventoried: every other interior in every title. Cells to do first, from the PRD's A9 list: Skyrim
  `AbandonedShackInterior`, an Oblivion `CaveDaylight` mine, FO3 Tenpenny, FNV Repcon and Helios, FO4 Concord
  Museum, one Starfield interior.

## FNV converter coverage (VLM-INT-006), measured 2026-11-07

- **What the beams are.** `baked_beam_census` over `FalloutNV.esm`: of the roughly 3,600 baked-beam placements
  (`FXLightBeam*`, `Brt*`, `W*`, `SuperWide01`, `VaultWidow*`, `RepLightBeams`, `Helios`), every interior
  population is in a cell with Show Sky off and most sit within 256 BU of a `LIGH` (for example
  `FXLightBeamBrt04`: 557 interior placements, 472 near a light). They are fixture beams, not sun shafts. The
  one sun-driven interior in FNV is `NellisHangar1`.
- **What the converters claim.** `fnv_baked_beam_converter_coverage` (ignored, needs `BYROREDUX_FNV_DATA`) runs
  the converter chain on the real meshes: 22 of the 24 beam models it lists convert, the exceptions being
  `NVFXLightBeamStreetLight` (an exterior street light) and `FXLightBeamNVStrip` (deliberately left to the raster,
  its 81-vertex effect mesh would otherwise draw twice). By placements that is about 99 %.
- **Before the loader fix that was 0 % live**, because no beam placement loaded its NIF (the `fxlight` early
  return). So about 3,500 placements gained a passive local-light cone in one change.
- **Worst case.** `2CCampGolfResort` (286 placements, the busiest) boots with 104 fog volumes against the 512
  cap, `gpu_volumetrics_inject` 0.68 ms, no log of dropped volumes, and a finished frame without visible artifacts.
  `JacobstownLodge` (249) and `HooverDamIntOliverArea` (208) were not booted.

## Placed beam census, every title and official DLC (VLM-INT-006 denominators), measured 2026-11-07

`cargo run --release -p byroredux-plugin --example baked_beam_census -- <master.esm>`, one master at a time,
over every official master and DLC found on this machine (Oblivion, Fallout 3 and its five DLCs, Fallout: New
Vegas and its DLCs, Skyrim SE and its three DLCs, Fallout 4 and its DLCs, Starfield and Shattered Space).
The census counts placed references whose base model path contains `lightbeam` or `godray`; Skyrim's
indoor sunlight is authored as `LIGH` placements and is counted separately.

| Master | Beam base models | Interior placements | …in a Show Sky cell | …within 256 BU of a `LIGH` | Exterior placements |
|---|---|---|---|---|---|
| `Oblivion.esm` | 9 | 1,249 | 2 | 877 | 10 |
| `Fallout3.esm` | 24 | 6,363 | 0 | 5,391 | 71 |
| FO3 DLCs (Anchorage, The Pit, Broken Steel, Point Lookout, Zeta) | 0 | 0 | 0 | 0 | 0 |
| `FalloutNV.esm` | 30 | 3,051 | 0 | 2,425 | 214 |
| `DeadMoney.esm` | 3 | 18 | 0 | 5 | 22 |
| `OldWorldBlues.esm` / `LonesomeRoad.esm` | 2 / 2 | 2 / 1 | 0 | 2 / 0 | 0 |
| Other FNV DLCs (Honest Hearts, Gun Runners' Arsenal, the five item packs) | 0 | 0 | 0 | 0 | 0 |
| `Skyrim.esm` | 3 | 1 | 0 | 0 | 0 |
| `Dawnguard.esm` | 2 | 2 | 2 | 0 | 6 |
| `Update.esm`, `HearthFires.esm`, `Dragonborn.esm` | 0 | 0 | 0 | 0 | 0 |
| `Fallout4.esm` | 21 | 1,604 | 657 | 1,578 | 359 |
| `DLCNukaWorld.esm` | 2 | 51 | 0 | 51 | 0 |
| `DLCCoast.esm` | 1 | 0 | 0 | 0 | 2 |
| Other FO4 DLCs (Robot, the three workshops, Ultra High Resolution) | 0 | 0 | 0 | 0 | 0 |
| `Starfield.esm` | 1 | 0 | 0 | 0 | 1 |
| `ShatteredSpace.esm` | 0 | 0 | 0 | 0 | 0 |

- **Fixture beams dominate every title but Fallout 4.** Oblivion, FO3 and FNV place their beams in cells with
  Show Sky off (FO3 0 of 6,363, FNV 0 of 3,051, Oblivion 2 of 1,249), most within 256 BU of a `LIGH`: fixture
  haze, as the FNV finding above says. **Fallout 4 is the exception**: 657 of its 1,604 interior placements sit in
  Show Sky cells (`WindowLightBeam` 114 of 114, `FluorescentLightBeam` 142 of 258, `LightBeamThinDustyShort02`
  130 of 480), and the busiest cell, `DBTechHighSchool01` (83), is one. Fallout 4 is the title where the
  converted-beam coverage most needs a live measurement.
- **Skyrim places almost no beam meshes.** `Skyrim.esm` has 1 interior beam
  (`FXDweCenterLightBeamObservatory.nif` in `Mzulft03`); its indoor sun is 50 sunlight `LIGH` bases placed 853
  times in interiors (e.g. `AbandonedShackInterior`, `DefaultSunlight01Closer03` and `BounceAmb01NS`), with
  Dawnguard adding 2 bases and 1 placement.
- **Starfield and its DLC place one beam**: `Activator_LightBeamTall01` in the exterior cell `POI070Ext02`. By
  this name filter Starfield has no baked interior beams; a different authoring route (not found by the
  census) is not ruled out.
- **Converter coverage, every title (2026-11-08, #6774).** `baked_beam_converter_coverage` (ignored; `BYROREDUX_BEAM_ARCHIVE`
  and `BYROREDUX_BEAM_MODELS`, the census base-model paths) runs the converter chain on the real meshes of any title:
  - **Fallout 4**: all 9 placed beam models convert their primary mesh (`EmergencyLightBeam*`, `FluorescentLightBeam*`,
    `LightBeamThinDusty*`, `WindowLightBeam`; the second mesh of `EmergencyLightBeam01` and `-Set` is not a beam), so
    about 100 % of its 1,963 placements. They never met the `fxlight` gate (no such name), so they were already live:
    `DBTechHighSchool01` (83 placements, the busiest Show-Sky beam cell) boots with 238 `FogVolume` entities.
  - **Oblivion**: of the 8 listed models 6 convert; `FXLightBeamDust01` (a mesh-less emitter NIF, 80 placements) and
    `FXLightBeamPink01` (9) do not, so 92.9 % of its 1,259 placements. The #6731 gate now includes Oblivion, and live
    `WarehouseCaveGeneric` (52 placements) boots with 66 `FogVolume` entities. Whether the new volumes read well in the
    dungeons is the owner's look.
  - **Skyrim**: 0 of 1 (`FXDweCenterLightBeamObservatory`, five meshes, none claimed); its indoor sun is `LIGH`, not beams.
  - **Starfield**: 0 of 1 (`Activator_LightBeamTall01` imports no mesh from its NIF; its geometry lives outside it).
  - Fallout 3 / FNV as above (22 of 22 and 22 of 24).

## Live beam converter fixture coverage, 2026-11-29

On release build `090381767`, the denominator in each fixture is the set of
base-master placed beam REFRs selected by the `baked_beam_census` model-path
filter (`lightbeam` or `godray`). The numerator counts distinct members of
that set that own a live `FogVolume`. Run `entities FogVolume` in the held
fixture, then `mesh.info <entity>` to resolve each volume's REFR up its
parent chain. Joining by FormID excludes other fog in the cell and counts
only one conversion when a placed beam emits several volumes.

| Game | Live fixture | Converted / placed REFRs | Base-master census | Listed DLC census |
|---|---|---:|---:|---:|
| Oblivion | `WarehouseCaveGeneric` | 52 / 52 | 1,259 | — |
| Fallout 3 | `Tenpenny01` | 103 / 103 | 6,434 | 0 |
| Fallout: New Vegas | `Vault11a`, `SLAbandonedShack03INT`, three Nellis hangars | 14 / 14, 5 / 5, 24 / 24 | 3,265 | 43 |
| Skyrim SE | `Mzulft03` | 0 / 1 | 1 | 8 |
| Fallout 4 | `DBTechHighSchool01`, `ConcordMuseum01` | 83 / 83, 25 / 26 | 1,963 | 53 |
| Starfield | `LC135World` (1, 0), `POI070Ext02` | 0 / 1 | 1 | 0 |

The Nellis numerator joins the eight beam parents in each hangar to their
authored placements. Concord's unmatched REFR is `00061F27`
(`FluorescentLightBeam.nif`). Its non-inverted enable parent `0009A6AF`
is initially disabled. The census includes that placement. The live
engine produced 26 beam-derived volumes there from the other 25
references. The Starfield boot reached the exterior cell containing
REFR `000145A2` and returned an empty `FogVolume` listing.

The base and DLC columns sum the [published per-master census](#placed-beam-census-every-title-and-official-dlc-vlm-int-006-denominators-measured-2026-11-07)
across interior and exterior placements. Each title's fraction applies to
its named fixtures. The [2026-12-25 run](#live-beam-converter-coverage-base-and-dlc-2026-12-25) covers every game and DLC. The
per-master census parses each plugin separately, so DLC references to beam
bases defined in another master also need a merged-load-order census.

## Live beam converter coverage, base and DLC, 2026-12-25

VLM-INT-006 in full. [`beam-converter-coverage.sh`](../smoke-tests/beam-converter-coverage.sh) `all`, release
binaries copied at `bf9186083`, New Vegas read from a vanilla view. The denominator is every placed REFR whose
base model path contains `lightbeam` or `godray` (`baked_beam_census --refs`, DLC placements of base-master
models included). The numerator counts the placements that own at least one live `FogVolume` in a held engine on
the cell, or on the 3x3 grid around it, under the owner plugin's own master chain. 1,298 boots, none failed.

| Game | Base masters | DLC | Both | Both, without disabled or enable-parented |
|---|---:|---:|---:|---:|
| Oblivion | 1,174 / 1,267 (92.7 %) | 27 / 41 (65.9 %) | 1,201 / 1,308 (91.8 %) | 1,201 / 1,308 (91.8 %) |
| Fallout 3 | 6,376 / 6,434 (99.1 %) | 2,129 / 2,272 (93.7 %) | 8,505 / 8,706 (97.7 %) | 8,437 / 8,446 (99.9 %) |
| Fallout: New Vegas | 3,102 / 3,265 (95.0 %) | 818 / 877 (93.3 %) | 3,920 / 4,142 (94.6 %) | 3,902 / 4,008 (97.4 %) |
| Skyrim SE | 0 / 1 (0.0 %) | 0 / 8 (0.0 %) | 0 / 9 (0.0 %) | 0 / 9 |
| Fallout 4 | 1,786 / 1,963 (91.0 %) | 764 / 1,375 (55.6 %) | 2,550 / 3,338 (76.4 %) | 2,436 / 2,436 (100 %) |
| Starfield | 0 / 1 (0.0 %) | — | 0 / 1 (0.0 %) | 0 / 1 |

The script's definition keeps initially disabled and enable-parented placements in the denominator; the last
column leaves them out. These ratios replace the fixture ratios of 2026-11-29 as the published figures. They count
volumes, so they do not say a beam reads well, and a beam a converter claims without emitting a volume counts as
unconverted.

Models with unconverted placements (unconverted / placed):

- **Oblivion**: `FXLightBeamDust01` 91 / 91 (a mesh-less emitter NIF), `FXLightBeamPink01` 16 / 16.
- **Fallout 3**: `FXLightBeam01` 106 / 1,423, `FXLightBeamW03` 37 / 1,324, `FXLightBeam03` 26 / 148,
  `FXLightBeamSuperWide01` 14 / 670, `LightBeamsFog` 8 / 8, `FXLightBeamBrt01` 5 / 1,777, `FXLightBeam04` 3 / 586,
  `FXintroLightBeams` 1 / 1, `FXLightBeamBrtW02` 1 / 170.
- **New Vegas**: `FXLightBeamNVStrip` 67 / 67 (deliberately left to the raster), `NVFXLightBeamStreetLight` 33 / 33
  (an exterior street light), `NVNellisHangarInteriorLightBeam` 32 / 32 (painted cards, claimed with no medium since
  `c119c39c8`), `FreesideLightBeam` 15 / 15, `NVDLC01FXLightBeamW01` 15 / 15, `FXHelios_Godray2` 12 / 12,
  `FXHelios_Godray1` 6 / 6, and six each of `FXLightBeamW02` (/ 100), `FXLightBeamBrtW01` (/ 204),
  `FXLightBeam05` (/ 283) and `FXLightBeam01` (/ 109), `FXLightBeamBrtW03` 4 / 143.
- **Skyrim SE**: `DLC1WayShrineLightBeam01` 7 / 7, `FXDweCenterLightBeamObservatory` 1 / 1,
  `DawnguardLightBeam01` 1 / 1.
- **Fallout 4**: `LightBeamThinDusty01` 621 / 925, `EmergencyLightBeamShort` 80 / 260,
  `LightBeamThinDustyShort02` 53 / 849, `FluorescentLightBeam` 16 / 333, `EmergencyLightBeam01` 10 / 372,
  `EmergencyLightBeamSet` 5 / 342, `DLC03ProjectorLightBeam` 2 / 2, `FluorescentLightBeamThin` 1 / 109. All of
  them are disabled or enable-parented placements.
- **Starfield**: `Activator_LightBeamTall01` 1 / 1.

Where no reason is given above, it has not been investigated. The per-plugin and per-placement records are the run's
`results.jsonl` and `summary.md`, which are not committed.

## Sun-path census (VLM-INT-001), measured 2026-11-09 (#6727)

`interior_sun_path_census` (ignored test in `byroredux/src/cell_loader/nif_import_registry_tests.rs`, beside
`baked_beam_converter_coverage`; `BYROREDUX_SUNPATH_ESM=<master.esm> BYROREDUX_BEAM_ARCHIVE=<mesh archives,
comma-separated> cargo test -p byroredux --bin byroredux --release -- --ignored --nocapture interior_sun_path_census`)
runs the engine's own beam converter chain on every distinct interior base model, then counts per interior cell the
volumes the loader would build:

- `shaft`: `LightShaft` volumes; `aperture`: `SkyAperture` volumes (a proved source plane). The two producers that can
  follow the sun. Every sun-capable producer is one of these; authored fog meshes are always `Homogeneous`.
- `passive`: `Homogeneous` volumes from the beam chain: fixture beams beside local lights (authored fog meshes are not
  counted, so this under-counts).
- `sunlight`: placed `LIGH` bases with `sunlight` in the editor id (Skyrim's indoor sun, which nothing turns into a
  medium: a gap marker, not a sun path).

| Game | Interior cells | With `shaft` or `aperture` | …with `aperture` | …in a Show Sky cell | Passive only | Show Sky cells | …with no medium at all | With sunlight `LIGH` |
|---|---|---|---|---|---|---|---|---|
| FNV | 388 | 6 | 3 | 0 | 179 | 0 | 0 | 7 |
| FO3 | 421 | 0 | 0 | 0 | 283 | 2 | 2 | 73 |
| Oblivion | 1,855 | 4 | 0 | 0 | 225 | 59 | 58 | 0 |
| Skyrim SE | 590 | 0 | 0 | 0 | 0 | 230 | 230 | 205 |
| FO4 | 1,195 | 6 | 0 | 6 | 183 | 83 | 29 | 0 |
| Starfield | 11,985 | 0 | 0 | 0 | 0 | 0 (flag unverified) | 0 | 0 |

The sun-capable models are four: FNV `NVNellisHangarInteriorLightBeam.nif` (4 apertures and 4 passive volumes per
placement) and `RepLightBeams.nif` (5 `LightShaft` cones), Oblivion `Dungeons\Misc\LightBeam01.NIF`, and FO4
`WindowLightBeam.nif`. Every other beam model converts to a passive cone or is not claimed.

- **FNV**: the three Nellis hangars (`NellisHangar1`, `1b`, `2`: 32 apertures each) and three `RepLightBeams` cells
  (`RocketLabTop` 60, `NCRPrisonBlockB` 30, `2EOVault21GiftShop` 25), none in a Show Sky cell.
- **Oblivion**: `TestJuanGoblinLair` 11, `TestCave01` 7, `AnvilCastleSmugglersCave` 2, `TestShrine` 2 `LightShaft`
  volumes, none Show Sky. 58 of its 59 Show Sky interiors build no medium.
- **FO4**: six cells, all Show Sky: `DBTechHighSchool01` 76, `TrinityTower01` 12, `ConcordMuseum01` 10, `CambridgePD01` 6,
  `zInstituteRotunda` 6, `UniversityPoint01` 4 `LightShaft` volumes. 29 of its 83 Show Sky interiors build no medium.
- **FO3, Skyrim, Starfield**: no sun-capable volume in any interior. Skyrim has 230 Show Sky interiors and 205 with
  sunlight `LIGH`, none with a medium; the chain builds no volume in any Starfield interior.

The census only says what the engine would build. A sun-capable volume is not sun-lit: the loader's design needs a
clear geometry ray through a real opening (see the handoff). The measurement below finds the split.

## Nellis hangars: sun through modeled openings, 2026-12-08

The 96 marked planes below are gone. The owner reported them as rectangles of
sky across the roof and window walls: composite paints sky wherever a view ray
crosses a marked plane before the surface behind it, and these planes came from
the painted beam cards, not from openings.

What replaced them:

- `fnv_nellis_hangar_beam_volumes_from_mesh` claims the beam cards and emits
  nothing.
- `daylight_backdrop_material_flags` marks `NVNellisHangarInteriorLight.NIF`
  (`Box01:15`, the unlit box around the shell). In a cell holding one, the
  froxel sun follows the alpha-aware ray: window cut-outs and holes pass it,
  the box does not block it, and that sun earns the interior shaft dust.
  Since #7948 the box also draws as the baked outdoor sky rather than its own
  white ([window cards](#fo3fnv-window-daylight-cards-2026-12-08-7948)).

Measured on `NellisHangar1`, `volumetric_radiance`, 1280x720, `time.pause`,
`exposure fixed 1.0`, share of pixels more than 3 levels brighter than at hour
0. Poses are `cam.pos` / `input.look`:

| View | Pose | Hour 8 | Hour 12 | Hour 17 |
|---|---|---:|---:|---:|
| End wall | `-18 200 -400`, `0 20` | 17.6 % | 0.8 % | 0.0 % |
| Side A | `900 200 300`, `90 10` | 0.3 % | 6.6 % | 21.8 % |
| Side B | `-900 200 300`, `270 10` | 57.5 % | 44.9 % | 39.6 % |

The volumetric pass median stayed at 0.4 ms. The A9 content gate scores noon
only, from poses near the spawn when a cell has no volume, and the three
hangars fail it: their earlier pass came from the marked-plane exception.

## FO3/FNV window daylight cards, 2026-12-08 (#7948)

Many Fallout 3 and New Vegas interior windows put a flat, opaque, white
emissive card a few units behind the pane to stand for the daylight outside.
A model can be solid behind its card (the Prospector saloon's: hiding the
card exposes boards), and a marked `SkyAperture` plane on the card painted
sky over the frame and wall around the window (composite accepts a surface within
`FOG_APERTURE_RIM_PLANE_TOLERANCE_BU` of the plane, and the card sits closer
than that to its frame).

What the engine does instead:

- `fog::is_window_daylight_card` matches the card: two triangles, flat,
  untextured or `white.dds` / `fxwhite.dds`, opaque, white emissive, at least
  16 units on a side, with a blended pane of the same model within
  `WINDOW_CARD_PANE_DEPTH_BU` (64) of its plane covering a quarter of it.
- In an interior placement only, the spawn site gives it
  `MAT_FLAG_DAYLIGHT_BACKDROP` (`mesh_instance.rs::daylight_backdrop_flags`).
  `jtownlodge_window` (25 placements) and 14 of `nv_genstorewindow`'s 133 are
  exterior; those keep the white card.
- `triangle.frag` draws a backdrop surface as the baked outdoor sky cube along
  the view ray, ahead of the unlit branch. The card stays in the depth buffer
  and the TLAS, so it still occludes what the model has behind it.
- A blended architectural-glass pane whose view ray next hits a backdrop
  surface is shaded as a plain lit blend, not as glass or a window portal, so
  its texture alpha is the dirt's coverage over the sky.

Matched models, from `window_daylight_card_census`: 15 in New Vegas
(`dungeons\nv_goodsprings`, `dungeons\nv_ushome`, `nv_genstorewindow`,
`jtownlodge_window`, `subrmwindowseperate01_glows`) and 2 in Fallout 3, which
`Fallout3.esm` never places. The vault's `vrmwallwindow01` (a painted glass
texture, no card) and the Nellis shell do not match
(`fnv_window_daylight_cards_are_the_window_models`).

Checked on `GSProspectorSaloonInterior` at noon, `cam.pos 45 3576 741`,
yaw 160 / 180 / 200: the window shows the sky with the pane's cracks and edge
dirt over it; frame, wall and room lighting match the base build.

## A9 on the Nellis hangars at HEAD, 2026-12-16 (#6727)

`c119c39c8` (2026-12-08) removed the marked planes the A9 pass of 2026-11-29 rested on, and said the three hangars
would fail the content gate. This is that failure measured, with what it does and does not show. Binary:
`target/release/byroredux` of 2026-12-15 17:45, which holds every volumetrics commit to date. FNV ran from a
vanilla view directory (`FalloutNV.esm`, `Fallout - Meshes.bsa`, both texture archives and `Update.bsa`, nothing
loose), because the Vortex-managed `Data` holds a loose `meshes/effects/nvnellishangarinteriorlightbeam.nif`, the
model the hangar converter claims. RTX 4070 Ti under `xvfb-run`.

**Unmodified `interior-shafts-content.sh`, direct route.** Inventory: 0 fog volumes and 0 apertures in all three
cells, Show Sky off.

| Cell | Result | Why |
|---|---|---|
| `NellisHangar1` | invalid | the camera moved between captures at all four poses; every region read 0.00 % (repeat-noise p99 24.6 to 90.2 levels) |
| `NellisHangar1b` | invalid | the camera moved at three of four poses (0.00 to 0.03 %, noise 41 to 199); the one that held still read 6.11 % (mean 33.5 levels, noise 13.7), which the validity rule does not count |
| `NellisHangar2` | FAIL | 0.00 % at all four poses, camera steady (noise p99 1.9 to 6.9) |

With no volume to aim at, the script aims `cam.tp` at entities near the spawn (`door frame01`, `wheel`, `a01`, a
hall segment), which puts the camera at an offset of (0, 50, 200) from each, whatever the room around it. Those
poses are not aimed at an opening, so a 0.00 % there says nothing about whether the sun shaft exists. Why the
camera moved on two of the cells is not isolated.

**What the shaft does, on `NellisHangar1`** (`render.debug volumetric_radiance`, `time.pause`, exposure fixed, the
A9 per-pose cycle of noon, hour 0, noon after 12 s settles, the A9 pixel rule). The poses are the 2026-12-08 ones
(`cam.pos` x y z, `input.look` yaw pitch) and the spawn view:

| Pose | Live: repeat p99 / region | Frozen (`BYRO_BENCH_HOLD_FREEZE_SIM=1`): repeat p99 / region (mean dL) |
|---|---|---|
| `-18 200 -400`, `0 20` | 14.8 / 0.00 % | 0.8 / 3.51 % (3.9) |
| `900 200 300`, `90 10` | 21.1 / 0.16 % | 1.8 / 2.47 % (6.8) |
| `-900 200 300`, `270 10` | 8.3 / 0.00 % | 1.0 / 14.80 % (4.3) |
| spawn `2429.7 117 2187.2`, `90 0` | 6.6 / 0.00 % | 0.7 / 0.00 % |

Two things follow. The sun-driven shaft is there: with the world frozen, three poses clear the 0.1 % gate by a wide
margin and the noise is under 2 levels. And a live run cannot see it: the shaft's change is 4 to 7 levels and the
repeat noise of the same pose is 8 to 21. The noise is drift, not frame noise: back-to-back captures with no time
change differ by p99 1.0, 2.0 and 3.1 levels at 1, 2 and 3 s, and freezing the world systems removes it. Which
system drives it (light flicker, an animation or an actor) is not isolated. A frozen run cannot take the door route
(`BYRO_BENCH_HOLD_FREEZE_SIM` is rejected there: the transition needs live systems).

**A quarter-turn sweep at the spawn is not an answer.** A scratch edit aiming four headings (0, 90, 180, 270, pitch
10) at the camera's own position gave `NellisHangar1` FAIL (0.00 %, noise 0.72), `NellisHangar2` PASS (0.20 %, mean
dL 4.4, noise 1.93) and `NellisHangar1b` an error (a screenshot never appeared during a 1 s frame stall). The spawn
is 2,400 to 3,600 units from the three 2026-12-08 camera positions, so the sweep passes one cell by the heading it
happens to land on. The edit is not kept.

The owner chose how to measure these cells on 2026-12-16 (PRD §10 Q21, option B): see the next section. A10 passes on the same
binary (centre 48.4, side 23.7 levels; sky 187.3 through the opening, 35.7 on the roof).

## A9 on the Nellis hangars, frozen with a pose search (PRD Q21), 2026-12-16 (#6727)

`interior-shafts-content.sh` now measures the three hangars (`BACKDROP`) on the direct route with the world frozen
and poses it finds itself; their door row is inapplicable (a door transition needs live systems). `screen_poses`
takes up to 48 entities spread through the cell, uses the 16 or fewer positions among them at least 300 units apart
(a prop's camera spot, `cam.tp`'s offset (0, 50, 200) from it), views each at four headings (yaw 0 / 90 / 180 / 270,
pitch 10), and scores one noon pass against one midnight pass by the pixels more than 3 levels brighter at noon (the
world is frozen, so moving the camera between the two passes is fair). The best four poses then take the VLM-INT-002
cycle unchanged: camera unmoved, noon, hour 0, noon, the 0.1 % rule. The sealed controls already run frozen on the
direct route, so they are the negative control for this setting.

Same binary, vanilla FNV view, RTX 4070 Ti, direct route:

| Cell | Result | Best pose (`cam.pos` x y z; `input.look` yaw pitch) | Region / mean dL / repeat p99 | Poses over the 0.1 % rule |
|---|---|---|---|---|
| `NellisHangar1` | PASS | `2520.4 184.1 -875.2`; `180 10` | 6.40 % / 8.8 / 2.00 | 4 of 4 |
| `NellisHangar1b` | PASS | `1762.4 98.1 764.3`; `180 10` | 1.86 % / 4.8 / 2.00 | 3 of 4 (the fourth read 0.00 %) |
| `NellisHangar2` | PASS | `-349.6 83.5 2784.6`; `180 10` | 99.56 % / 14.7 / 0.93 | 4 of 4 (97.9, 97.1 and 58.0 % at the other headings) |

What the Hangar 2 number is, from its finished frames at that position (noon, world frozen): yaw 180 faces the
baked outdoor sky, so its 99.56 % is sun-lit haze along a long, unobstructed ray toward the backdrop, not a shaft
across a window. Yaw 0 faces into the hangar (window panes with dust visible in them) and reads 58.0 % at mean dL
3.9. The rule counts all four, and the best pose is the outward one. Hangar 1's and 1b's best poses were not
inspected in the finished frame; the in-scatter frame of Hangar 1's shows steel framing in a lit haze.

Limits: one screening pass, one noon pass and one midnight pass per candidate, so a pose the 16 positions and four
headings do not land on is never seen; the positions are where props stand, not where the sun falls; a run of the
three cells takes about 35 minutes under `xvfb-run`; the verdict is the in-scatter view, which holds every light's
medium, so with the world frozen it is the sun that changes between hour 12 and hour 0 and nothing else. A live
run of these cells still fails (the drift above).

**The section below is superseded for these cells.** The 96 marked planes it inventories no longer exist; the
geometry facts (shell intersections, clear-ray counts) describe the removed planes, not the openings the sun now
uses.

## Nellis hangar aperture geometry, 2026-11-29

The [per-aperture inventory](interior-shaft-opening-inventory.csv) covers
all 96 marked planes in `NellisHangar1`, `NellisHangar1b` and
`NellisHangar2`. Each cell has eight
`effects\NVNellisHangarInteriorLightBeam.NIF` placements. For each one,
`fnv_nellis_hangar_beam_volumes_from_mesh` converts panels 0, 2, 3 and 4
to one `SkyAperture` and one companion `Homogeneous` medium each.
The table uses the placed REFR FormID and panel index as its key.

| Cell | Marked apertures | Any outward ray clear at the plane | Clear ray from below through the plane | Clear ray from below toward noon sun |
|---|---:|---:|---:|---:|
| `NellisHangar1` | 32 | 18 | 15 | 0 |
| `NellisHangar1b` | 32 | 18 | 15 | 0 |
| `NellisHangar2` | 32 | 18 | 15 | 0 |

Each cell had 4,500 rays through the marked footprints. In each, 102 rays
cleared the modeled interior shell starting at the plane, and 69 still
cleared starting 600 BU back along the ray. All 69 came from the west
side of the hangar at oblique angles. Each of the three clear noon
samples at the plane was already above a covered roof triangle. Tracing
from below hit the shell 7.36–12.42 BU before those sample points.
The 15 oblique candidates per cell have evidence of a path through the
interior shell. One live depth sample per candidate confirmed that
its first depth lay beyond the plane. Of the 45 candidates sampled
this way, 42 reached a depth consistent with `Box01:15` in
`NVNellisHangarInteriorLight.NIF`. The other three had a nearer finite
depth. All nine noon samples from below reached roof depth before the
plane. Registering the paths against the separately loaded exterior
hangars remains open. In Hangar 1 the two door pairs imply translations
about 136 BU apart when using the exterior hangar's rotation.

For the measurement, boot each cell on release build `090381767` with
`--bench-hold --fly --upscaler taa --rt-test-no-jitter --window-size 1280x720`
and `BYRO_BENCH_HOLD_FREEZE_SIM=1`. Get each aperture's local
`FogVolume.bounds` and `GlobalTransform` with `inspect`. Compose the
center, orientation and scale in renderer Y-up coordinates. At the
plane, use the grid of half-extent fractions −0.8, −0.4, 0, 0.4, 0.8
along local X and −0.65, 0, 0.65 along local Y. For the CSV's zero-based
sample index, advance X across each row before incrementing Y.
Trace vertical, the plane normal, the
noon portal-sun direction `(0.378, 0.914, 0.148)`, and eight compass
directions at 45° elevation. Keep directions on the outward side of the
plane. A zero ray count means the direction faced the other way.

Triangle evidence comes from the placed `NVNellisHangarInterior*`
shell meshes in the shipped BSA archives, using the loader's root
transform replacement and REFR transform. Two-sided intersections
check physical shell coverage. Apply the NIF alpha-test threshold to
the bilinear mip-0 texture sample multiplied by material and vertex
alpha. Start the plane rays one BU back and stop at the first covering
triangle. For the rays that clear the shell, repeat from 600 BU back.

For the center-depth comparison, aim at each plane center from 24 BU
back along pitch 89° and yaw 0°. After each pose change, discard the
prior depth readback and request a fresh one. Center depths in the live
buffer agreed with the authored triangles to within 0.05 BU across
all 96 planes. At the earlier sky-colored roof view in Hangar 1
(`-18, 500, -400`, yaw 0°, pitch 60°), the center pixel read 1,042.21 BU.
The center ray reached `000FFCB2`, shape `NVNellisHangarInteriorLeft:2`,
at 1,041.87 BU. The ray sampled `urbansigns.dds` at alpha 1.0
against a threshold of 0.2353. The colored strip therefore includes
covered roof geometry.

Raw readbacks, triangle results and analysis probes are in
`/tmp/byro-opening-inventory.7aMnqw`. The measured A9 radiance passes
and the remaining geometry work for the other A9 cells are recorded
[in the run log](../audits/M55_LIGHTING_GATES_2026-11-15.md).

The [Nellis noon ray trace](../audits/M55_LIGHTING_GATES_2026-11-15.md#nellis-noon-ray-provenance-2026-11-29)
explains the A9 pass. All sampled sunlit froxels at the scored pose and
the interior view took the marked-aperture exception despite a covered
hit on the full sun ray. Disabling that exception reduced both measured
views to zero qualifying pixels.

## Concord Museum window shaft geometry, 2026-11-29

`window_beam_volume_from_mesh` converts the ten
`effects\ambient\WindowLightBeam.nif` placements in `ConcordMuseum01`
into `LightShaft` boxes. None carries a marked plane. In the live GPU
trace the cell set Show Sky, so the injector used open-sky opaque
visibility with alpha coverage and skipped the marked-aperture lookup.

The readback probed 27 points per box at local fractions −0.65, 0 and
0.65 of each half extent. Each point was tested against the live
acceleration structure toward the noon sun, along both signs of the
thin local Z axis, and along both signs of the long local Y axis.
A clear ray had zero alpha-accepted opaque hits within 12,000 BU.
The glass columns count clear rays that also intersected a glass
triangle. The two held views and a repeated test agreed on all three
shared directions and the first-hit mesh identities.

| Beam REFR | World center in Y-up BU | Noon clear / 27 | Noon clear with glass | Thin axis clear +Z / −Z | Long axis clear +Y / −Y | +Y clear with glass | First covering hit from center at noon |
|---|---|---:|---:|---:|---:|---:|---|
| `000308E9` | (838.41, 759.63, −88.69) | 3 | 3 | 0 / 0 | 15 / 0 | 15 | Wood panel, 103.6 BU |
| `000308EA` | (852.09, 766.26, −88.00) | 6 | 0 | 6 / 0 | 19 / 0 | 10 | Wood panel, 69.8 BU |
| `000308EB` | (838.16, 702.95, 105.87) | 5 | 5 | 0 / 0 | 18 / 0 | 18 | Wood panel, 100.9 BU |
| `000308EC` | (840.92, 724.43, 105.48) | 5 | 2 | 0 / 0 | 16 / 0 | 13 | Wood panel, 88.1 BU |
| `000308EF` | (−1271.67, 749.82, 1597.09) | 6 | 0 | 3 / 0 | 6 / 0 | 0 | Plaster ceiling, 123.9 BU |
| `000308F2` | (835.28, 658.48, 93.14) | 3 | 3 | 0 / 5 | 5 / 0 | 5 | Wood panel, 120.4 BU |
| `000308F3` | (835.28, 658.48, −91.58) | 2 | 2 | 0 / 6 | 4 / 0 | 4 | Wood panel, 128.3 BU |
| `00053258` | (852.09, 718.26, 104.00) | 9 | 0 | 6 / 0 | 21 / 0 | 12 | Wood panel, 76.0 BU |
| `0007BB06` | (836.09, 710.26, −88.00) | 5 | 5 | 0 / 0 | 25 / 0 | 25 | Wood panel, 118.3 BU |
| `0007BB07` | (844.09, 734.26, −88.00) | 6 | 0 | 0 / 0 | 24 / 0 | 18 | Wood panel, 97.2 BU |

The ten boxes had 50 clear noon rays between them. Twenty of those
rays, across six boxes, also intersected the glass mesh. Looking
along each box's +Y axis found at least one clear ray intersecting
the pane for nine boxes. They all hit the same precombined
`reswindowglasssheet_d.dds` mesh as reported by `mesh.info` (entity
6812 in this run). The nearest center blockers for those nine boxes
were wood panels from the same precombined assembly. The glass
uses the glass shader and carries the Clutter layer in this build.
The rays establish a relationship between the beam boxes and the
interior window assembly. The exterior correspondence is measured below.

Raw per-ray outputs, mesh information and the diagnostic shader for
the ten-box sweep are in `/tmp/byro-sun-rays.h44qAd`.

### Boarded window at `000308EF`

The separated shaft points toward `0001894C`
(`BldWoodPSmWallWindow01.nif`), the window wall at
`(-1280, 640, 1664)` in renderer Y-up BU. The two authored plywood
placements are `000440DD` and `00044128`. Their positions, rotations
and 0.75 scale match the precombined meshes that the live rays hit.
The ray from the shaft center along local +Y hits the first board
53.90 BU away.

From the room side at `(-1272, 749, 1420)`, yaw 180° and pitch 0°,
the original A9 binary showed the pane-sized frame with slits between
the boards. In the 1280×720 depth readback, pixel `(640, 360)` reached
background through a slit, while `(640, 350)` hit a board at 224.03 BU.
The diagnostic build cast 2,091 rays from that same origin toward
a 51×41 grid on `z=1646`, at 2.5 BU horizontal and 4 BU vertical
spacing. Forty-two rays cleared the opaque scene. Every clear ray
mapped to a background pixel in the raster depth readback within
the window frame. The neighboring rays hit the plywood, plaster
or wood paneling. The clear rays recorded zero glass intersections.

| Previously clear rays rechecked | At the original sample | 64 BU back along the ray | 160 BU back along the ray |
|---|---:|---:|---:|
| Noon sun direction | 6 / 6 | 3 / 6 | 0 / 6 |
| Shaft's local +Y | 6 / 6 | 0 / 6 | 0 / 6 |

At 64 BU back, all six local +Y rays hit the plywood before
reaching their old sample points. Three noon rays hit the
plywood at that retreat and the other three still started
beyond the window's placement plane. At 160 BU back the six noon rays
hit the floor, ceiling, wall or debris before reaching the
window. The boarded opening is now localized. The measured
clear paths from the room are the more nearly horizontal
slits, and the earlier clear noon samples do not establish a
path from the room through those slits.

The boarded window still needs an exterior match. Interior doors `00077D22` and
`0001B94A` are 243.51 BU apart horizontally. Their exterior
counterparts `0001AC07` and `0001D22F` are 86.76 BU apart, so
those door positions alone cannot register a rigid transform.
The installed master places the exterior `ConcordMuseum01.nif`
as `0001CC81` in Commonwealth `(-14, 16)`. Depth captures, live
ray readbacks and placement dumps are in
`/tmp/byro-concord-opening.MkyFoN`.

### Commonwealth facade correspondence, 2026-11-29

The nine shafts at the balcony wall trace to the two arched panes in
interior wall REFR `0001EEAF` (`BldWoodPSmWallMusCircle01.nif`).
Its `Object42:10` mesh has two connected panes flanking the load
door `0001B94A`. The exterior `ConcordMuseum01.nif` has a matching
pair in `ConcordMuseum01:10 - L1_Mesh:10`, alongside the linked
exterior door `0001D22F`. That pair is at local `z=1178` in the
exterior asset. Each pane's width and the pair's 185.28 BU center
spacing match the interior mesh.

| Pane | Shaft REFRs with a pane intersection | Width, interior / exterior (BU) | Height, interior / exterior (BU) |
|---|---|---:|---:|
| Short | `000308EB`, `000308EC`, `000308F2`, `00053258` | 43.25 / 43.25 | 125.66 / 119.50 |
| Tall | `000308E9`, `000308EA`, `000308F3`, `0007BB06`, `0007BB07` | 43.44 / 43.44 | 134.78 / 128.50 |

The paired panes identify the balcony facade in both cells. A single
rigid transform cannot match the linked door and both window outlines.
The interior pane sills are 34.59 BU above the linked door's origin.
In the exterior they are 49.40 BU below its counterpart. The exterior
panes are also shorter by 6.16 and 6.28 BU.

In the live Commonwealth scene, the diagnostic sampled nine points
along the normal into each exterior pane from 24, 96 and 230 BU
away. All 27 casts per pane hit opaque geometry. The center casts
from the nearest origin hit the glass plane at 24.00 BU and the
opaque `concrete01.bgsm` backing at 25.00 BU. The two exterior glass
surfaces share the interior glass texture. Sampled near the edges,
the first opaque hit can instead be trim or railing. These results
establish the facade counterpart and a covered exterior path along
the measured normal.

The boarded street-facing window is on that same exterior facade.
Its live planks resolve to `0018EFDA` (`ShackDoorBarricade01Dest.nif`).
That placement is about 215 BU horizontally from the exterior
balcony door. The interior boarded window is about 2,729 BU from the
paired interior door, on an orthogonal wall. The exterior barricade
also uses distinct geometry from both of the interior plywood
placements. A corresponding exterior window for `000308EF` remains
unverified. The shipped mesh comparison, exterior captures and live
ray readbacks are in `/tmp/byro-concord-exterior.dtheAi`.

## Cambridge Police Station shaft and facade geometry, 2026-11-29

All six `CambridgePD01` shafts are `LightShaft` boxes from
`window_beam_volume_from_mesh` and
`effects\ambient\WindowLightBeam.nif`. Each points toward one of
three `BldGlassTransExt01.nif` placements. The live pane mesh
(`Object173:0`) uses the architectural glass layer and the emissive
`glassglowext01.bgem` material. The cell has Show Sky enabled.

The probe on the A9 source build `090381767` traced a 3×3×3 grid
in each shaft at local fractions −0.65, 0 and 0.65 of its half extents.
All 162 noon-direction casts hit opaque geometry. Every shaft had
clear casts intersecting its pane along local +Y, the long axis.
The counts below require that the same ray still intersects the same
pane with no alpha-accepted opaque hit. Moving the origin 160 BU back
along the ray retained 65 of the 95 pane intersections across the
six shafts.

| Beam REFR | Shaft center in Y-up BU | Glass REFR | Clear through pane at sample / 64 BU back / 160 BU back |
|---|---|---|---:|
| `000E5727` | (1462.41, 240.38, −2377.47) | `0019925C` | 12 / 12 / 9 |
| `000EAF2E` | (2110.99, 62.49, −2261.31) | `00199261` | 18 / 18 / 9 |
| `000EAF2F` | (2114.98, 121.68, −2252.52) | `00199261` | 15 / 15 / 12 |
| `000EAF30` | (2097.60, 101.70, −2253.26) | `00199261` | 24 / 24 / 15 |
| `000EAF31` | (1245.70, 352.14, −2996.09) | `0019925E` | 14 / 14 / 8 |
| `000EAF32` | (1242.04, 386.04, −3006.14) | `0019925E` | 12 / 12 / 12 |

The three linked door pairs reach Commonwealth `(-8, 2)` and share
a 236.72° REFR heading difference. Applying that rotation to the
interior and matching one door position at a time yields three
translations separated by 3,041–4,291 BU. None of those transforms
aligned any of the three panes with an exterior pane. For each of the
nine projections, the live exterior probe cast through a 3×3 grid
from both sides. None found glass or a covering triangle within
24 BU of the projected plane. Several hit brick or roof trim farther
along the ray.

The nearby exterior pieces `DecoMainA1x1Win02.nif` and
`DecoMainA1x1Win03.nif` each place a window-textured sheet on the
same plane as a continuous brick face. Their sheets are about 68 BU
wide against the interior pane meshes' 256 BU width. The measured
interior paths reach three authored glass assemblies. Exterior
counterparts for those assemblies remain unverified.

The geometry probes used direct entry. The earlier clean A9 run
measured the same 30 fog volumes, including six shaft boxes, on
direct entry and door return. Authored placements, the diagnostic
shader, facade captures and per-ray records are in
`/tmp/byro-cambridge-opening.ZaL1eh`.

## University Point shaft geometry and noon response, 2026-11-29

`UniversityPoint01` has Show Sky enabled and four `LightShaft` boxes
from `effects\\ambient\\WindowLightBeam.nif` through
`window_beam_volume_from_mesh`. Each box points toward a separate
`DebrisInteriorWoodWindowBoards01.nif` assembly backed by
`BldGlassSolid01.nif`. The backing mesh (`BldGlassSolid01:19`) is a
continuous 256 × 256 BU quad. In the live scene it uses
`solidglass01.bgsm` with full opacity and no alpha test.

The probe on the A9 source build `090381767` sampled a 3×3×3 grid
in each box at local fractions −0.65, 0 and 0.65 of its half extents.
Every cast in the noon sun direction and every cast along the long
axis toward the boards (local +Y) hit alpha-accepted opaque geometry.
The table gives the +Y first hits on the identified board or pane.
Other hits landed on the frame, room geometry or furniture. The
center ray hit plywood in each box.

| Beam REFR | Shaft center in Y-up BU | Board REFR | Solid pane REFR | Board / pane first hits out of 27 |
|---|---|---|---|---:|
| `000EE162` | (4529.78, 286.72, 2160.27) | `000EE165` | `000EE166` | 9 / 1 |
| `000EE17D` | (5048.85, 320.94, 2163.98) | `000EE163` | `000EE164` | 10 / 2 |
| `000EE17E` | (5066.97, 37.85, 2172.63) | `000EE169` | `000EE16A` | 15 / 3 |
| `000EE17F` | (4547.90, 3.63, 2168.92) | `000EE167` | `000EE168` | 10 / 7 |

At the scored A9 direct-entry pose (`cam.tp 9518`), 3,695 sampled
froxels in front of the camera depth surface had positive direct sun.
All used the Show Sky path with no opaque hit on the noon ray. Of
these, 30 were inside a shaft box. None of the 3,695 rays crossed
the four pane quads. A frozen-simulation capture at the same pose
on the clean binary measured 57.80% of the image above the A9
threshold of four luma levels at noon versus midnight. With
`BYRO_FROXEL_SUN=0`, the noon image exceeded the sun-on midnight
image by that threshold in 0.09% of pixels. The prior live A9 scored
19.48% on direct entry and 15.34% on door return.

The three linked door pairs reach Commonwealth `(6, -15)`. Two
door centers are 2,941 BU apart inside and 1,474 BU apart outside,
ruling out a rigid registration through all three door centers.
Aligning each door pair independently by its REFR position and
orientation produced twelve exterior pane projections. A 3×3 grid
cast from both sides of each projection found zero opaque or glass
hits within 24 BU of its plane. The four solid panes account for
the authored shaft placements, and an exterior counterpart remains
unverified. The mesh dumps, same-binary A/B captures and per-ray
readbacks are in `/tmp/byro-university-opening.r74b62`.

## DB Technical High School, Trinity Tower and Institute rotunda openings, 2026-12-24 (#6727)

The three FO4 cells the 2026-11-29 records did not cover. All 94 volumes are `LightShaft` boxes from
`effects\ambient\WindowLightBeam.nif` through `window_beam_volume_from_mesh` (DB Technical High School 76, Trinity
Tower 12, Institute rotunda 6); every cell has Show Sky on and none has a marked plane. The boxes and their placed
REFRs were read from the running engine (`inspect`, `mesh.info`, release build of 2026-12-24).

**This probe is weaker than the 2026-11-29 ones.** Their diagnostic shaders are gone. This one reads authored REFR
poses from `Fallout4.esm` and casts CPU rays at the base NIF meshes. It does not trace the renderer's acceleration
structure, and it was a throwaway script that is not checked in.

**Interior side: what each box hangs from.**

| Cell | How the window piece was chosen | First hit along the box's +Y axis (27 rays per box) |
|---|---|---|
| `DBTechHighSchool01` | Window, board or glass piece whose origin is inside the box or nearest it (70 of 76 inside, the rest within 70 BU) | A board or transom-glass piece is the commonest first hit for 61 of 76 boxes; the others meet ceiling, roof or door pieces |
| `zInstituteRotunda` | The same rule (all six within 3 BU) | Ceiling and trim pieces, ahead of the window wall |
| `TrinityTower01` | The shutter or window-wall piece the +Y rays hit, because these wall modules' origins sit 180 to 1,200 BU from the pane | A shutter or window-wall piece for 9 of 12 boxes; in the other 3 most rays leave the 2,000 BU cast range and the next hit is such a piece |

**Exterior counterpart probe.** For every window piece, two points (the piece's origin and the +Y end of one of
its boxes) were carried to Commonwealth through each linked door pair, rotated by the doors' heading difference
and by that plus 180°. At each point the probe took the nearest triangle, among the exterior statics within
1,500 BU, whose material name contains `glass` or `window`. A dense facade puts such a triangle near almost any
point, so the same run was repeated with every point displaced by (137, 211, 97), (−211, −137, −97) and
(311, −173, 61) BU as a null control.

| Cell (window pieces) | Door pairs | Pieces within 8 / 24 / 32 BU | Displaced points, range of three |
|---|---:|---|---|
| `DBTechHighSchool01` (38) | 3 | 4 / 7 / 10 | 0–7 / 1–10 / 1–11 |
| `TrinityTower01` (11) | 2 | 0 / 0 / 1 | 0–1 / 0–1 / 1 |
| `zInstituteRotunda` (6) | 8 | 4 / 6 / 6 | 0–1 / 0–1 / 1–2 |

Only the Institute rotunda separates from the control. Its counterpart is the CIT building's static collections in
Commonwealth (`CITRotundaChunk03` and `CITBuildingChunk11`, `14` and `15`): through the door pair at `000C305F`
all six pieces fall within 16 BU of a `windowsheetdeco01.bgsm` sheet, under a transform that is a translation to
within 0.6°. DB Technical High School and Trinity Tower score no better than displaced points, so their rows
say none found; a near hit there is not evidence of a counterpart.

The probe misses a window painted into a shell whose material name says neither word, and anything that is not a
placed static.

### Institute rotunda (6 volumes)

The third column is the matched exterior collection and the distance in BU.

| Shaft REFRs | Window piece (REFR, model) | Exterior counterpart |
|---|---|---|
| `001C75A1` | `000C7593` `debrisinteriorwoodwindowboards04` | `cm00139fd3` 10 |
| `001C759E` | `0022DD61` `cit2x1wina01full01glass` | `cm00139ff7` 16 |
| `001C759F` | `0022DD63` `cit2x1wina01full01glass` | `cm00139ffa` 16 |
| `001C75B3` | `0022DD89` `debrisinteriorwoodwindowboards05` | `cm00139e4f` 2 |
| `001C75B2` | `0022DE6C` `debrisinteriorwoodwindowboards04` | `cm00139e4f` 5 |
| `001C75A2` | `0022DEBB` `debrisinteriorwoodwindowboards03` | `cm00139fd3` 11 |

### Trinity Tower (12 volumes)

| Shaft REFRs | Window piece (REFR, model) | Exterior counterpart |
|---|---|---|
| `000F62A9` | `00019AD8` `hitsmrmwallwinmid01` | none found |
| `000F443C` | `00019ADC` `hitlgrmbotwallwinmid01` | none found |
| `000F443D` | `00019ADE` `hitwinintshuttersmid01` | none found |
| `000F443B` | `00019AEF` `hitlgrmmidcorinwincapr01` | none found |
| `000F4439` | `00019EF2` `hitwinintshutterscapl01` | none found |
| `000F62AA` | `00019F01` `hitwinintshuttersmid01` | none found |
| `000F474E` `000F474F` | `00019F04` `hitwinintshuttersmid01` | none found |
| `000F4438` | `00019F10` `hitwinintshutterscapr01` | none found |
| `000F443A` | `00019F11` `hitwinintshutterscapl01` | none found |
| `000F4750` | `00019F1D` `hitwinintshutterscapl01` | none found |
| `000F4751` | `00019F1E` `hitwinintshuttersmid01` | none found |

### DB Technical High School (76 volumes)

| Shaft REFRs | Window piece (REFR, model) | Exterior counterpart |
|---|---|---|
| `000E2195` `000E2196` | `000E219F` `debrisinteriorwoodwindowboards05` | none found |
| `000E21A6` `000E21A7` | `000E21A2` `bldglasstransext01opaque` | none found |
| `000E21F1` `000E21F2` | `000E21F6` `bldglasstransext01opaque` | none found |
| `000E21FA` `000E21FB` | `000E21FF` `bldglasstransext01opaque` | none found |
| `000E22F7` `000E22F8` | `000E22F6` `debrisinteriorwoodwindowboards04` | none found |
| `000E22FC` `000E22FD` | `000E22FB` `debrisinteriorwoodwindowboards05` | none found |
| `000E2301` `000E2302` | `000E2300` `debrisinteriorwoodwindowboards01` | none found |
| `000E2306` `000E2307` | `000E2305` `debrisinteriorwoodwindowboards05` | none found |
| `000E230B` `000E230C` | `000E230A` `debrisinteriorwoodwindowboards01` | none found |
| `000E230F` `000E2310` | `000E2311` `debrisinteriorwoodwindowboards01` | none found |
| `000E2314` `000E2315` | `000E2316` `debrisinteriorwoodwindowboards05` | none found |
| `000E2319` `000E231A` | `000E231B` `debrisinteriorwoodwindowboards02` | none found |
| `000E2367` `000E2368` | `000E2369` `debrisinteriorwoodwindowboards05` | none found |
| `000E236C` `000E236D` | `000E236E` `debrisinteriorwoodwindowboards04` | none found |
| `000E2371` `000E2372` | `000E2373` `debrisinteriorwoodwindowboards01` | none found |
| `000E2376` `000E2377` | `000E2378` `debrisinteriorwoodwindowboards04` | none found |
| `000E237B` `000E237C` | `000E237D` `debrisinteriorwoodwindowboards05` | none found |
| `000E2380` `000E2381` | `000E2382` `debrisinteriorwoodwindowboards01` | none found |
| `000E2385` `000E2386` | `000E2387` `debrisinteriorwoodwindowboards01` | none found |
| `000E238A` `000E238B` | `000E238C` `debrisinteriorwoodwindowboards05` | none found |
| `000E238F` `000E2390` | `000E2391` `debrisinteriorwoodwindowboards02` | none found |
| `000E2394` `000E2395` | `000E2396` `debrisinteriorwoodwindowboards03` | none found |
| `000E2399` `000E239A` | `000E239B` `debrisinteriorwoodwindowboards01` | none found |
| `000E239E` `000E239F` | `000E23A0` `debrisinteriorwoodwindowboards04` | none found |
| `000E23A5` `000E23AE` | `000E23A4` `debrisinteriorwoodwindowboards05` | none found |
| `000E23A6` `000E23A7` | `000E23A8` `debrisinteriorwoodwindowboards01` | none found |
| `000E23A3` `000E23AB` | `000E23AC` `debrisinteriorwoodwindowboards02` | none found |
| `000E23B3` `000E23BC` | `000E23B2` `debrisinteriorwoodwindowboards02` | none found |
| `000E23B4` `000E23B5` | `000E23B6` `debrisinteriorwoodwindowboards01` | none found |
| `000E23B9` `000E23BF` | `000E23BA` `debrisinteriorwoodwindowboards04` | none found |
| `000E23D2` `000E23D3` | `000E23D4` `debrisinteriorwoodwindowboards01` | none found |
| `000E23D7` `000E23D8` | `000E23D9` `debrisinteriorwoodwindowboards05` | none found |
| `000E23DC` `000E23DD` | `000E23DE` `debrisinteriorwoodwindowboards04` | none found |
| `000E23EC` `000E23ED` | `000E23F0` `debrisinteriorwoodwindowboards01` | none found |
| `000E23F2` `000E23F3` | `000E23F6` `debrisinteriorwoodwindowboards04` | none found |
| `000E23F8` `000E23F9` | `000E23FC` `debrisinteriorwoodwindowboards01` | none found |
| `000E249E` `000E249F` | `000E24A0` `debrisinteriorwoodwindowboards01` | none found |
| `000E24A3` `000E24A4` | `000E24A5` `debrisinteriorwoodwindowboards05` | none found |

## A9 day / night results (VLM-INT-001 to -003), measured 2026-11-08 and 09 (#6727)

`docs/smoke-tests/interior-shafts-content.sh` boots each cell held open on the free camera, with the game clock
paused and the exposure fixed, and for up to four poses (`cam.tp` onto its volumes: marked apertures first, then
light-shaft volumes, then any; a control with no volume uses the entities nearest its spawn) captures the froxel
in-scatter view at `time.set 12`, `time.set 0` and `time.set 12` again. A pose's region is the pixels where the mean
noon frame beats midnight by more than max(3 levels, 2 x p99 of |noon - noon repeat|); a `shaft` cell passes when its
best pose's region is at least 0.1 % of the frame, a `sealed` control when no pose reaches that. The in-scatter view
is used, not the finished frame, because a window or roof hole shows a sky that differs between noon and midnight
whether or not any shaft exists. The repeat noise is large on many cells (p99 up to 39 levels): fixture lights flicker.

That is the rule these results were scored by. Since 2026-12-25 (PRD rev 77) the gate reads the largest coherent blob
of the region against 0.08 % of the frame; see the
[replay record](../audits/M55_LIGHTING_GATES_2026-11-15.md#the-blob-count-adopted-2026-12-25).

The first A9 list (the handoff's candidates) failed on cells the census shows have no sun-capable volume (HELIOS One,
REPCONN HQ, Tenpenny, an Oblivion cave of passive cones). The list is now the census's: a `shaft` cell is one the census
predicts can show a shaft (a marked aperture, or `LightShaft` volumes in a Show Sky cell), a `sealed` control has no such
path, and a `gap` cell has an authored sun and no medium.

| Role | Cell | Census | Best pose: region / mean dL / noise p99 | Result |
|---|---|---|---|---|
| shaft | FNV `NellisHangar1` | 32 apertures | 23.5 % / 18.4 / 5.5 | PASS |
| shaft | FNV `NellisHangar1b` | 32 apertures | 14.6 % / 21.6 / 6.5 | PASS |
| shaft | FNV `NellisHangar2` | 32 apertures | 78.4 % / 13.0 / 2.9 | PASS |
| shaft | FO4 `ConcordMuseum01` | 10 shaft, Show Sky | 92.3 % / 9.3 / 2.8 | PASS |
| shaft | FO4 `DBTechHighSchool01` | 76 shaft, Show Sky | 3.5 % / 10.4 / 3.1 | PASS (after aiming at its `LightShaft` volumes; aimed at all volumes evenly it showed 0.01 %) |
| shaft | FO4 `TrinityTower01` | 12 shaft, Show Sky | 4.4 % / 8.9 / 3.7 | PASS |
| shaft | FO4 `zInstituteRotunda` | 6 shaft, Show Sky | 100 % / 29.5 / 2.0 | PASS |
| shaft | FO4 `CambridgePD01` | 6 shaft, Show Sky | 42.8 % / 15.8 / 6.0 | PASS |
| shaft | FO4 `UniversityPoint01` | 4 shaft, Show Sky | 14.4 % / 23.1 / 6.0 | PASS |
| gap | Skyrim `AbandonedShackInterior` | Show Sky, 4 sunlight `LIGH`, no medium | 0.00 % / 0 / 6.7 | GAP-OPEN |
| control | FNV `RocketLabTop` | 60 shaft, Show Sky off | 0.00 % (one earlier run 0.60 %, not repeated) | PASS |
| control | FNV `NCRPrisonBlockB`, `2EOVault21GiftShop` | 30 / 25 shaft, Show Sky off | 0.00 % | PASS |
| control | Oblivion `AnvilCastleSmugglersCave`, `TestCave01` | 2 / 7 shaft, Show Sky off | 0.00 % | PASS |
| control | FNV `HELIOSOneDeck`, `HiddenValleyBunker1`; FO3 `Tenpenny01`; Skyrim `HillgrundsTomb01`; Oblivion `WarehouseCaveGeneric`, `ImperialSewers03`; FO4 `Vault111Cryo` | passive or no medium | 0.00 % to 0.01 % | PASS |

Per game: FNV shaft 3 of 3, controls 5 of 5; FO4 shaft 6 of 6, control 1 of 1; Oblivion controls 4 of 4 (no shaft
cell); FO3 control 1 of 1 (no shaft cell); Skyrim control 1 of 1 and one open gap; Starfield has no entry.

What it shows:

- **The census predicts the measurement on this sample.** The nine census-predicted cells all show a sun-driven change
  above the noise; the five cells with `LightShaft` volumes but Show Sky off and no marked aperture (REPCONN labs, NCR
  prison, Vault 21 gift shop, two Oblivion caves) show none. The first ten cells measured fixed the rule (a marked
  aperture, or `LightShaft` in a Show Sky cell); the next four (`NellisHangar1b`, `NellisHangar2`, `CambridgePD01`,
  `UniversityPoint01`) were predicted before they were measured and all passed. Ten cells is a small sample: it is
  evidence for the rule, not proof, and a `LightShaft` cell without Show Sky could still pass if a clear ray exists.
- **The mechanism covers very little.** Nine interiors across the six titles (three in FNV, six of FO4's 1,195) have a
  candidate the sun can light. FO3, Skyrim and Starfield have none; Skyrim's 230 Show Sky interiors and 205 with
  sunlight `LIGH`, and Oblivion's 58 Show Sky interiors with no medium, are the gap `AbandonedShackInterior` stands for.
- **The gate is not noise-free.** Across the runs two controls each showed one marginal false positive (`RocketLabTop`
  0.60 % once, `Vault111Cryo` 0.19 % once, both in cells with flickering fixture lights) and one cell hit a harness error
  (`TestCave01`, a screenshot that never appeared). Each passed on repeat. The 0.1 % floor sits close to the noise on
  cells with flicker.
- `WarehouseCaveGeneric` booted with 52 `FogVolume` entities here against the 66 recorded under #6774; not reconciled.

Limits: at most four poses per cell, so a FAIL means no sampled pose showed a change, not that none exists. VLM-INT-004
(the same pass through an exterior-to-interior door) is run for eight of the nine listed cells; see the section below.
The A9 radiance run measures a lighting response. The separate
[geometry inventory](#nellis-hangar-aperture-geometry-2026-11-29) records
the sampled shell paths in Nellis. The census reads the Show Sky flag
as 0 for every Starfield interior, where that flag remains unverified.

## A9 through a door (VLM-INT-004), measured 2026-11-09 and 2026-11-10 (#6727)

**Clean-build matrix, 2026-11-29.** The direct and door rows passed on
`090381767` with the frozen NCR direct check and the live Trinity door
repeat. The matrix retains the initial failures and both routes' open
Skyrim gap. [Complete A9 results](../audits/M55_LIGHTING_GATES_2026-11-15.md#a9-clean-build-interior-matrix-2026-11-29)

**One-commit re-run, 2026-12-24.** Direct 20 of 21 and door 16 of 16 on `b36be2a8c`; the Skyrim sealed control
`HillgrundsTomb01` fails the direct route and passes through the door. [Results](../audits/M55_LIGHTING_GATES_2026-11-15.md#a9-interior-matrix-on-one-commit-since-q21-2026-12-24-6727)

**Current-build update, 2026-11-18.** All nine listed shaft cells pass
both direct entry and a door round trip, FNV 3/3 and FO4 6/6. Trinity
Tower exited to Commonwealth `(0,-6)` and returned through a door to
`TrinityTower01`, with the same named-entity count before and after.
The door capture's best qualifying region was 0.241% against the 0.1%
threshold. The earlier no-route observation below is retained as history.
The outdoor-border geometry evidence remains open beyond the sampled
[Nellis interior shell paths](#nellis-hangar-aperture-geometry-2026-11-29).
[Measurements and captures](../audits/M55_LIGHTING_GATES_2026-11-15.md#current-build-recheck-2026-11-18)

### Direct-only A9 controls

The load-door graph built from the installed `Oblivion.esm` gives
`TestCave01` a single cross-cell exit. Reference `00015C22` links to
`00015C23` in `TestCave02`, and the graph has no path to `TestCave01` from
an exterior worldspace. `WarehouseCaveGeneric` has no cross-cell
`XTEL` edge. The owner kept both cells as direct-only sealed controls.
[Volumetric Lighting PRD §10 Q17](../prd/volumetric-lighting.md#10-decisions-required)

### Earlier door measurements

`BYRO_INTERIOR_ROUTE=door docs/smoke-tests/interior-shafts-content.sh` boots each listed cell as before, then takes its own
exit door out (`door.teleport`, the console frontend of the E-key path) and, from the exterior arrival, the door that
leads back to the cell, and runs the same day / night pass on the cell that second transition delivered. `door.list`
(read-only, new) names the loaded teleport doors with the cell each leads to, so the way back in is chosen by
destination. The first measurement (2026-11-09) took whichever door the camera ray hit and could not resolve two
cells; that was the picker, not the cells: the Nellis hangars' exterior doors stand 112 units apart, and the ray took
Hangar 1's door when 1b's was meant. The exterior leg is not asked for a stable entity count (a streaming exterior
never has one); the door is polled for, up to five minutes, because FO4's exterior streams in at about one frame per
second under xvfb.

| Cell | Result through the door | Best pose: region / noise p99 | Note |
|---|---|---|---|
| FNV `NellisHangar1` | PASS | 29.6 % / 8.6 (earlier run 10.6 %) | direct boot: 23.5 % / 5.5 |
| FNV `NellisHangar1b` | PASS | 29.2 % / 8.7 (earlier run 85.9 %) | its own exterior door, beside Hangar 1's |
| FNV `NellisHangar2` | PASS | 89.4 % / 2.1 | direct boot: 78.4 % / 2.9 |
| FO4 `ConcordMuseum01` | PASS | 99.8 % / 2.0 | |
| FO4 `zInstituteRotunda` | PASS | 100 % / 4.2 | its exit door leads to an exterior |
| FO4 `UniversityPoint01` | PASS | 15.1 % / 4.0 (earlier 24.5 %) | one run found no door to it in five minutes; the next two did |
| FO4 `DBTechHighSchool01` | PASS | 4.3 % / 3.0 (earlier 3.5 %) | |
| FO4 `CambridgePD01` | PASS, pose-dependent | 0.7 %, 1.0 %, 6.7 % over three runs / 5 to 8 | direct boot: 44 % on the first pose, 0 on the others (see below) |
| FO4 `TrinityTower01` | no door route | none | both exit doors arrive inside the tower's shaft next to an elevator lift panel (`near` lists `elevatorliftpanel01`); no loaded door leads back, so the way in is the elevator, not a door |

Eight of nine pass through a door. `TrinityTower01` has no door route; its first measurement (0.09 to 0.13 %) was
taken with the ray picker and cannot be reproduced with destination-based picking, so it is withdrawn, not carried
forward. Its direct boot (4.4 %) stands.

**Two routes, two populations.** `CambridgePD01` booted directly has 7,499 named entities and 37 `FogVolume`s; the
same cell reached through its door (after the direct boot, an exit, and the return) has 2,578 and 30, stable for four
minutes. The difference is mostly actors (every `*_finger`, `spine`, `neck_skin` and outfit bone is missing) and a share
of the placed objects (cabinets, crates, debris: 20 against 8, 27 against 15). The shaft pose that reads 44 % on the
direct boot reads 0 % on the door route. Both routes run the same `InteriorCellApplyJob`, so this is not a loader fork;
a revisit effect (the second load of a cell in one session) is not excluded, since the door route always loads the
cell for the second time. Not explained, and it bounds how much the door route says about a fresh entry.

## Next steps

- Reconcile the remaining census placements against live `FogVolume` entities in the cells not yet booted
  (done for `Vault11a`, `SLAbandonedShack03INT`, `HooverDamIntPowerPlant01b`). `baked_beam_census` now prints
  the base model, `disabled` and `xesp` for each sample, so a placement the loader withholds is visible.
- Judge whether the new passive cones read as light shafts or as haze in a finished frame, per cell, before
  the owner reviews them: they are lit by the local light the cone sits beside, not by a sun.
- The day and night pair (VLM-INT-002) is taken for the A9 list above, aimed with `cam.tp` at each volume rather than
  at the slab the noon sun predicts (plane centre minus `t` times the portal sun direction); aiming at the predicted slab
  would sharpen the poses for the marked-aperture cells.
- Explain the two-population difference above: enter `CambridgePD01` through its door from a fresh boot at the exterior
  (no earlier load of the cell) and compare with the direct boot; if the population still differs, the transition
  path drops actors and objects, which is an engine defect and a VLM-INT-004 finding in its own right. Give
  `TrinityTower01` an elevator route (activate the lift panel) or accept it as direct-boot only.
- Decide the gap: Skyrim's sunlight `LIGH` (205 interiors), Oblivion's and FO4's Show Sky interiors with no medium (58
  and 29) have a sun and nothing to carry it. A converter for them is new engine work, not a list change.
