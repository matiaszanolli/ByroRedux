# Volumetric Lighting — Product Requirements

**Status**: ACTIVE (2026-12-30). Revision 84 records A6, the A11 ridge results and the parity score. Revision 83 records the owner-selected pine region and fresh measurements. Revision 81 records the Phase 3 exit after the fresh A9 and A10 runs. Revision 79 records the #6776 captures and re-measurement (not yet approved by the owner). The owner approved revision 63, which folds in review round 4 with
the owner's Q18 and Q19 decisions (revision 64); revision 65 records the fog-curve `env.health` key
and record that follow from Q19. The owner approved revision 71, the Q21 rewording,
on 2026-12-24 (revision 72). The owner approved revision 77’s A9 gate wording on 2026-12-30 (revision 80). The revision history is §12. This document covers
the remainder of ROADMAP milestone M55 after the froxel fog slice, the transported
combustion solver and the interior godray vertical slice shipped. Statements about
how an original engine, a record format, a paper or another engine behaves cite
external sources (the local CK / GECK / CS / Fallout CK wiki dumps, xEdit's record
definitions, published papers, vendor documentation); a claim that could not be
verified is marked **Phase 0: verify** instead of being stated as fact.

**Scope**: What M55 still promises on top of the shipped participating
medium, for every player of the supported titles: weather and fog chosen per
exterior cell by the region records that paint it; the full authored fog
profile (falloff power, the second height layer, the cell and lighting-
template height-fog tails, and the authored god-ray records of Skyrim SE and
FO4) translated into the one canonical medium or listed with the reason it
is not; sunlight shafts outdoors that are visible, stable and measured;
interior shafts validated on real openings across titles rather than on one
fixture; and an aerial-perspective tail for distant geometry that agrees
with the sky drawn behind it. Fire, smoke and explosions are **outside**
this document: the transported combustion solver, its local grid, its
surface lights, the calibration of its solid boundary and the Known Issue
on their derived reach are owned by the six-phase
[fire volumetrics plan](../engine/fire-volumetrics-plan.md) (tracking #6531)
and the fog design's
[follow-up boundary](../engine/procedural-volumetric-fog.md#follow-up-boundary),
which this PRD cites and does not re-own (§10 Q1). Path-traced
heterogeneous media belong to the
[path-tracing reference mode PRD](path-tracing-reference-mode.md)
(PTR-CNT-004; VLM-NG-002).

**Related**: this document states the *promise*; the designs below own the
*how*. Every mechanism promised here has an owner in this table, or Phase 0
writes the missing design.

| Mechanism | Owning design |
|---|---|
| Froxel medium, temporal reprojection, analytic beyond-grid tail, legacy-ramp fit, measurement table, decoded-field corpus findings | [Procedural Volumetric Fog](../engine/procedural-volumetric-fog.md) |
| Fire, smoke, explosions: combustion solver, local grid, fire surface lights, boundary calibration | [Fire/Smoke/Explosions Plan](../engine/fire-volumetrics-plan.md), [Phase 0 survey](../engine/fire-volumetrics-phase0.md) |
| Interior shafts, sky apertures, painted-beam converters | [Interior Godrays Status](../engine/interior-godrays-status.md) |
| Sky, cloud shadows, portal sun, sky-side aerial perspective | [SKYAL](../engine/skyal.md) |
| Climate / weather translation boundary, base-fog strength choice | [EXAL](../engine/exal.md) |
| Region weather resolution (`RDWT` tables, Override / Priority, `XCCM` sky-from-region) | Shipped in Phase 1 (2026-11-08): [EXAL §3.2](../engine/exal.md#32-region-weather-resolution-vlm-reg-phase-0-census-2026-11-07) records the census and the rules; the resolver is `env_translate/region_weather.rs` |
| Authored god-ray records (Skyrim SE `VOLI`, FO4 `GDRY`) | Census recorded in the fog design's [corpus findings](../engine/procedural-volumetric-fog.md#corpus-findings); decode shipped in Phase 1 (VLM-HF-010, -011); what they feed is §10 Q8 |
| Which decoded fog and god-ray fields are consumed, and why the rest are not | [Field disposition table](../engine/procedural-volumetric-fog.md#fog-and-god-ray-field-disposition-vlm-hf-009) |
| Measurement records behind the requirements | [M55 requirement records](../engine/procedural-volumetric-fog.md#m55-requirement-records) |
| Units, emitters, visibility masks, adaptive ray budget | [Physical Lighting Backbone](../engine/physical-lighting-backbone.md) |
| Per-game engine tiers | [Game Compatibility](../engine/game-compatibility.md) |
| Path-traced media (majorant, ratio tracking) | [Path Tracing Reference Mode PRD](path-tracing-reference-mode.md) |

Normative terms **MUST**, **SHOULD** and **MAY** have their RFC 2119
meanings, as in the related designs. Requirement IDs use the `VLM-` prefix.

**Tracking**: #6729 (parent). Phases: #6724 (0), #6725 (1), #6726 (2), #6727 (3), #6728 (4).

---

## 1. Product thesis

The ROADMAP's M55 row names the moment it exists for: "sunlight through
Megaton's church windows, dust motes in Doc Mitchell's hallway, fog rolling
off WastelandNV grass at dusk" — the cinematic beat Bethesda interiors and
exteriors most lack ([ROADMAP Tier 8](../../ROADMAP.md#tier-8--visual-fidelity-stretch-post-tier-4-horizon)).
The medium that delivers it already exists: one froxel calculation for fog,
shafts and emissive media, ray-traced against the scene TLAS
([Decision record](../engine/procedural-volumetric-fog.md#decision-record)).
What is missing is the data feeding it and the evidence that it shows:

1. **The world's fog was not the authored fog; Phase 1 (2026-11-08) closed most of
   the gap.** Before it, exterior weather came from the climate alone, region
   weather tables (what the original editors use to give a valley its own
   weather) were parsed and never read, several authored fog fields stopped at
   the parser, and the god-ray records Skyrim SE and FO4 author were not parsed.
   What is still open is what the far height layer and the god-ray records feed
   into the medium (VLM-HF-003, §10 Q8).
2. **Outdoor shafts exist mechanically but are unproven.** The froxel sun
   term traces exteriors already; nothing measures whether a shaft is
   visible under vanilla weather, how far it reaches, or what it costs.
3. **Interior shafts are proven on one lab and a few assets.** The godray
   handoff says so itself: "Completion still means the requested behavior
   across Bethesda titles and actual openings".

The owner's standing direction is to benchmark against modern engines, not
the legacy renderers: matching a 2008–2015 forward renderer's look is
explicitly anti-scope
([What we are NOT doing](../../ROADMAP.md#what-we-are-not-doing-anti-scope)).
The ROADMAP M55 row already names the modern reference: Hillaire's
Frostbite volumetrics (SIGGRAPH 2015). This PRD measures against it
(VLM-G-005) and asks the owner only whether to change it (§10 Q6).

The corollary that shapes every requirement below: **authored data decides
*where* and *how much* medium there is; physics decides how it looks.** Every
legacy fog, weather and region field is translated once at the EXAL boundary
into the canonical `FogMedium`; nothing past that boundary branches on game,
record or provenance. The engine will not reproduce the legacy distance-ramp
look, will not reintroduce painted beam cards, and will not invent a medium
the content did not author without recording it as an engine choice; it supplies three,
the exterior haze floor (VLM-SH-010), the interior shaft dust (VLM-INT-007) and the
interior aperture dust floor (VLM-INT-008).

---

## 2. Terminology

| Term | Meaning |
|---|---|
| **Froxel grid** | The view-aligned volume the inject and integrate passes fill (`crates/renderer/src/vulkan/volumetrics.rs`, `volumetrics_{inject,integrate}.comp`); range set by `--fog-grid-far-m`. |
| **Analytic tail** | The beyond-grid exponential height-fog term in `composite.frag` (`heightFogOpticalDepth`) that continues the grid's boundary radiance to distant geometry and sky. |
| **`FogMedium`** | The canonical medium (`byroredux/src/fog.rs`): extinction per metre, single-scatter albedo, coverage, scale height. The only fog type the renderer consumes. |
| **Legacy ramp** | An authored near / far (and, where present, power and maximum-opacity) fog distance set in `XCLL` or `WTHR` `FNAM`, fitted once into a `FogMedium` (`FogMedium::from_legacy_ramp`). |
| **Height profile** | The authored altitude fields of a medium: FO4 / FO76 `WTHR` `FNAM` near / far height mid and range plus high-density scale (`WeatherHeightFog`), the FO4 / FO76 `XCLL` and `LGTM` tail, and Starfield's `XCLL` / `LGTM` height-fog block (`StarfieldLighting`). |
| **Authored god-ray profile** | A record that tunes the original renderer's volumetric light: Skyrim SE `VOLI` (intensity, colour, density, phase function, sampling), referenced per time of day by `WTHR` `HNAM`; FO4 `GDRY` (back / forward colour and phase, air colour, intensity), referenced by `WTHR` `WGDR`, `CELL` `XGDR`, `LGTM` `WGDR` and `LIGH` `WGDR`. |
| **Region weather table** | A `REGN` `RDAT` section of type Weather and its `RDWT` rows (weather, chance, optional global), with the section's Override flag and Priority (`RegionDataEntry`, `RegionWeather`). |
| **Weather source** | Which authored record chose the weather in effect: a forced weather, a region weather table, a cell `XCCM`, or the climate. |
| **Override lock** | The optional second argument of ObScript `ForceWeather` that keeps a forced weather until `ReleaseWeatherOverride` (`ForcedWeather::locked`). |
| **Shaft** | A visible difference in in-scattered radiance between lit and occluded parts of the medium along the view, produced by the froxel sun or local-light term and RT visibility. |
| **Shaft contrast** | On content: the share of the froxel in-scatter that the exterior sun shadow removes from a pose's sample region, 1 − (mean with the froxel sun shadow on) ÷ (mean with it off, `BYRO_FROXEL_SUN_OCCLUSION=0`), over the same pixels of two `render.debug volumetric_radiance` captures at one pose, each pixel made linear as −ln(1 − v) of its channel mean. The sample region is a rectangle fixed for the pose before measuring and is not re-selected from the captures being measured. A pose passes the **content contrast rule** when its low-sun value is at least 0.05 and more than twice the repeat noise, \|value − repeat value\|, the repeat being a second run of the same on / off pair (§10 Q15); the lab's solid-variant ceiling has no content counterpart. `exterior-shafts-content.sh` computes both (VLM-SH-012; §10 Q14, Q15). |
| **Lab shaft contrast** | What `exterior-shafts.sh` computes: (lit − shadow) / (lit + shadow) over the wall body (rows 335–519, columns 375–904 at the default 55 m; the same part of the wall, projected into the 90 m camera, is rows 404–516, columns 479–800) of an 8-bit grayscale `render.debug volumetric_term` capture, which shows `max(1 − exp(−radiance), opacity)` and is not linear radiance. Lit columns are the gaps and shadow columns the slats, found from a finished frame of the open lab. |
| **Sky aperture** | A marked source plane, `FogProfile::SkyAperture` ([handoff](../engine/interior-godrays-status.md#what-is-implemented)). The froxel sun is accepted through it when the path from the froxel to 24 BU before the plane is clear (`FOG_APERTURE_RIM_PLANE_TOLERANCE_BU`); opaque geometry beyond that point is bypassed (`volumetrics_inject.comp`; §6 row 14, §10 Q18). Acceptance does not prove that the geometry behind the plane is open. |
| **Portal sun** | The outdoor sun an interior's medium sees through an opening ([SKYAL interior lane](../engine/skyal.md#the-interior-outdoor-sky-lane-4927-2026-10-01)). |
| **Combustion field** | The transported fire / smoke state; owned by the fire plan, named here only to scope it out. |

---

## 3. Core model

M55's mechanisms fall into four ownership classes. The class is how a
reader finds who answers for a mechanism, and how the ROADMAP row reports it.

| Class | Meaning | Reported in ROADMAP as |
|---|---|---|
| **Shipped** | In the engine at HEAD; this PRD only cites it. | "shipped" in the M55 row |
| **Open (VLM)** | Promised by this PRD; requirements in §5. | the requirement area and its metric |
| **Owned elsewhere** | Promised by another document with its own tracking; listed so it is not lost. | the owning document's tracking issue |
| **Non-goal** | Deliberately out (§4.2). | not listed |

The inventory below states what holds at HEAD on 2026-12-05, re-checked by symbol and test name. Each row names the
requirement that owns it and the symbol or test that proves it (R4); line numbers
are not cited because they drift. It stays hand-written until the ROADMAP M55 row
links the measurement table and the per-area acceptance results, and is then frozen.

| # | Mechanism | Class | Today |
|---|---|---|---|
| 1 | Froxel grid: inject + integrate, temporal history, RT sun and local-light visibility | Shipped | `VolumetricsConfig::DEFAULT` (`crates/renderer/src/vulkan/upscaling.rs`): 8 px per froxel column, 64 Z slices, 128 m far plane, far plane validated to 32–512 m; `volumetrics_inject.comp` traces the sun with `traceShadowBinary` over `VISIBILITY_MASK_ALL_OPAQUE` |
| 2 | Exterior sun in-scatter in the froxels | Shipped | `volumetric_open_sky_flag` (`context/post_passes.rs`) is 1 for an exterior and for an interior with Show Sky; evidence scripts `exterior-shafts.sh` (lab), `exterior-shafts-content.sh` (content), `interior-godrays.sh`; content shaft contrast is recorded at the five VLM-SH-012 poses (VLM-SH-006); the owner accepted the haze floor's noon change at those poses (VLM-SH-011, met 2026-11-27) |
| 3 | Cloud shadow on the froxel sun | Shipped | `volumetric_sun` multiplies the sun by one camera-column value, `camera_cloud_sun_transmittance` (`post_passes.rs`); stays so under §10 Q3 (VLM-SH-004) |
| 4 | Legacy ramp → `FogMedium` fit (near, far, maximum opacity) | Shipped | `FogMedium::from_legacy_ramp` (`byroredux/src/fog.rs`) |
| 5 | Authored fog power in the fit | Shipped (VLM-HF-001, -002) | `FogMedium::from_legacy_ramp_with_power`; test `unit_fog_power_keeps_the_linear_fit` |
| 6 | FO4 / FO76 `WTHR` near height range | Shipped | `FogMedium::with_authored_height_range` (#3956); `height_mid` deliberately unread |
| 7 | FO4 / FO76 `WTHR` far height layer and high-density scale | Open (VLM-HF-003) | Decoded into `WeatherHeightFog`; unread until #6771 settles the semantics |
| 8 | FO4 / FO76 `XCLL` and `LGTM` height-fog tail | Shipped (VLM-HF-004) | `decode_creation_height_fog_tail` feeds `CellLighting::height_fog` (`esm/cell/walkers.rs`) and `LgtmRecord::height_fog` (`esm/records/misc/world/lighting.rs`); tests `parse_cell_fo4_xcll_decodes_height_fog_tail`, `parse_lgtm_fo4_decodes_height_fog_tail` |
| 9 | Starfield `XCLL` / `LGTM` height fog | Shipped (VLM-HF-005) | Reaches `FogMedium` through `FogMedium::from_authored_fog`, the near height range only, as VLM-HF-003 allows. A12 exercises the `XCLL` path |
| 10 | Region weather tables (`RDWT`) | Shipped (VLM-REG-001 to -004, -008) | `resolve_cell_weather` (`byroredux/src/env_translate/region_weather.rs`) reads `RegionDataPayload::Weather`; tests under A1 |
| 11 | Weather choice | Shipped | `resolve_cell_weather` takes the cell's `XCCM` climate, else the region tables' weather, else `resolve_default_weather`'s highest-chance climate row (the one rule EXAL fixes, #5424); `apply_cell_weather` (`scene/world_setup.rs`) re-resolves per cell crossing and applies the same 8-second `WeatherTransitionRes` cross-fade a worldspace change uses ([EXAL](../engine/exal.md) §3.2) |
| 12 | Skyrim / FO4 interior `XCCM` sky-from-region | Shipped (VLM-REG-009) | `CellData::sky_region` is read in `env_translate/region_weather.rs` and `scene/world_setup.rs`; test `an_interior_region_takes_its_own_table_and_its_worldspaces_climate` |
| 13 | Forced weather | Shipped (VLM-REG-006, -014) | `forced_or` (`scene/world_setup.rs`) outranks the climate default; `ForcedWeather::locked` is read by `release_unlocked_forced_weather`, so an unlocked force yields at the next crossing |
| 14 | Interior shafts and sky apertures | Shipped | Coverage is open (VLM-INT); `--godray-lab` + `docs/smoke-tests/interior-godrays.sh`; its gate is green again (#6730: the lab states the two values the engine stopped supplying a cell-less harness, `db28aa9b2`); its 25-level bar is calibrated to the lab's radiance, not to weather; aperture upload keeps the nearest apertures and counts the dropped ones (VLM-INT-005, `context/sky_apertures.rs`) |
| 15 | Analytic tail for distant geometry | Shipped (VLM-HF-007, VLM-AP-002) | `composite.frag` continues the grid boundary radiance, clamped to four times the authored fog luminance, and fades exterior surfaces through `sky_air_terms` (`shaders/include/sky.glsl`); the monotonic ridge sweep (VLM-AP-001) is unmeasured |
| 16 | Aerial-perspective volume (Hillaire 2020) | Open (VLM-AP-003, conditional on §10 Q4) | No aerial LUT in `crates/renderer` (`rg -i "aerial.*lut"` is empty); [measurement table](../engine/procedural-volumetric-fog.md#measurement-table) row "Aerial LUT on" is empty |
| 17 | Alpha-tested cutouts in the froxel sun trace | Shipped (VLM-SH-009) | `sunRayBlockedAlphaAware` (`volumetrics_inject.comp`) re-walks a sun ray the binary trace calls blocked, open sky only; `traceShadowBinary` itself stays opaque, so interiors and the local-light traces are unchanged |
| 18 | Authored god-ray profiles (Skyrim SE `VOLI`, FO4 `GDRY`) | Shipped | Decode only (VLM-HF-010, -011), and feeding the medium is §10 Q8; `parse_voli`, `parse_gdry` (`crates/plugin/src/esm/records/god_rays.rs`); census in the fog design's [corpus findings](../engine/procedural-volumetric-fog.md#corpus-findings); no field feeds `FogMedium` |
| 19 | Combustion solid boundary: no-through, inward-normal removal, tangential slip, wall friction, transported overpressure | Owned elsewhere (fire plan, fog design follow-up 1) | `include/combustion_transport.glsl` removes the inward normal component and applies `COMBUSTION_WALL_FRICTION_PER_SECOND` (since `715b9230b`); overpressure transport since `2155cc917`; calibration is open ([follow-up boundary](../engine/procedural-volumetric-fog.md#follow-up-boundary) item 1) |
| 20 | Fire surface-light reach | Owned elsewhere ([fire plan Phase 5](../engine/fire-volumetrics-plan.md#phase-5-fire-as-a-light-source-in-the-ray-traced-path)) | Range is `sqrt(luma / COMBUSTION_LIGHT_CUTOFF_IRRADIANCE)` clamped to `COMBUSTION_LIGHT_MAX_RANGE_METERS` (`crates/renderer/src/vulkan/volumetrics/combustion.rs`); [Known Issue](../../ROADMAP.md#correctness-and-content) |
| 21 | Majorant grid / ratio tracking for path-traced media | Non-goal (VLM-NG-002) | No code (`rg -i "majorant\|ratio.track"` is empty) |
| 22 | Non-RT cascade visibility for the froxels | Non-goal (VLM-NG-006) | No cascade path; [measurement table](../engine/procedural-volumetric-fog.md#measurement-table) row "cascade, 1 tap" is empty |
| 23 | Exterior haze floor | Shipped | `ExteriorHazeFloor::DEFAULT` and `with_exterior_haze_floor` (`byroredux/src/fog.rs`), applied in `render/mod.rs`; `env.health` prints `haze_floor` (VLM-SH-010, -011; -011 met 2026-11-27) |
| 24 | Interior shaft dust | Shipped | `INTERIOR_SHAFT_DUST_PER_METER`, sun term only, `volumetrics_inject.comp`, never under open sky, which includes Show Sky interiors (§10 Q13); `env.health` prints `shaft_dust` (VLM-INT-007) |
| 25 | Interior aperture dust floor | Shipped | `FogMedium::with_sky_aperture_dust_floor`, applied in `render/mod.rs`, which records the decision; `env.health` prints `aperture_dust_floor` (VLM-INT-008) |

---

## 4. Goals and non-goals

### 4.1 Goals

- **VLM-G-001 — Region weather.** Every exterior cell whose regions author
  a weather table takes its weather from that table, and the source is
  reported (VLM-REG).
- **VLM-G-002 — The whole authored profile.** Every authored fog or
  god-ray field the parser decodes reaches `FogMedium` or is listed with the
  reason it does not (VLM-HF).
- **VLM-G-003 — Measured outdoor shafts.** Exterior shafts have a lab, a
  real-content capture per exterior title, a contrast metric and a
  per-pass cost (VLM-SH).
- **VLM-G-004 — Interior coverage beyond the lab.** Interior shafts pass on
  a named cell list per title, day and night (VLM-INT).
- **VLM-G-005 — Modern parity.** The feature list of the modern reference
  (ROADMAP's Frostbite 2015 unless §10 Q6 changes it) is met or each gap
  is recorded as a non-goal (§8).

### 4.2 Non-goals

- **VLM-NG-001.** Fire, smoke and explosion quality, cost and lighting,
  including the derived-reach Known Issue and the calibration of the
  combustion boundary: owned by the
  [fire plan](../engine/fire-volumetrics-plan.md) (#6531) and the fog
  design's [follow-up boundary](../engine/procedural-volumetric-fog.md#follow-up-boundary),
  §10 Q1.
- **VLM-NG-002.** Path-traced heterogeneous media (majorant grid, ratio
  tracking): owned by the
  [path-tracing reference mode PRD](path-tracing-reference-mode.md)
  (PTR-CNT-004), milestone M51.
- **VLM-NG-003.** Reproducing the legacy distance-ramp fog or the painted
  `fxlightrays` beam look. The design already suppresses those cards
  ([Runtime contract](../engine/procedural-volumetric-fog.md#runtime-contract)),
  and per-pixel legacy parity is anti-scope.
- **VLM-NG-004.** Volumetric clouds and their shadows: built and owned by
  [SKYAL §2.5](../engine/skyal.md#25-cloud-coverage-per-column-and-cloud-shadows-2026-10-20);
  this PRD only consumes the shadow map (VLM-SH-004).
- **VLM-NG-005.** Rain and snow surface state (`WeatherSurfaceState`): owned
  by the [weathered ground response](../engine/procedural-volumetric-fog.md#weathered-ground-response)
  and the [wet-surface accumulation PRD](wet-surface-accumulation.md)
  (M61). Region weather changes which weather is active and therefore what
  that PRD's classification sees; it does not change the classification.
- **VLM-NG-006.** A non-RT shadow-map cascade path for the froxels. The
  ROADMAP M55 row already decides it: "RT-shadowed (no shadow-map cascade
  hack — we already have RT visibility)"
  ([Tier 8](../../ROADMAP.md#tier-8--visual-fidelity-stretch-post-tier-4-horizon)).
  The design's "cascade, 1 tap" measurement row stays empty.

---

## 5. Requirements by area

### 5.1 Region-driven weather (`VLM-REG`)

*Phase 1 (2026-11-08) shipped VLM-REG-001 to -014:* `resolve_cell_weather` / `resolve_region_weather` / `resolve_interior_region_weather` in `byroredux/src/env_translate/region_weather.rs`, `apply_cell_weather` and `release_unlocked_forced_weather` in `scene/world_setup.rs`, and the `weather.source=` line of `env.health`. The owner ratified the non-override merge in §10 Q9 and precedence among distinct regions in §10 Q16. Test names below are the shipped ones.


The `REGN` record carries no fog field: xEdit's `RDAT` type enum is
Objects, Weather, Map, Land, Grass, Sound, Imposter and unknowns, and only
the Weather section points at fog-bearing data
([wbDefinitionsTES5.pas L12293-L12311](https://github.com/TES5Edit/TES5Edit/blob/9058a79437367c2cb1b757a9021ab443d743012d/Core/wbDefinitionsTES5.pas#L12293-L12311);
the TES4, FNV and FO4 `REGN` definitions start at L4218, L9426 and L14937
of their files at the same commit). The CK, GECK and CS editors give a
region a *Weather* tab whose rows are a weather type and a percentage
chance, optionally represented by a global variable (local dumps under
`/mnt/data/src/reference/`: `ck-uesp-wiki/(main)/Region.wiki`, *Weather
Tab*; `geck-uesp-wiki/(main)/Regions.wiki`;
`cs-uesp-wiki/(main)/Regions.wiki`). Per-cell fog is therefore the fog of
the weather the cell's regions choose. xEdit defines the rows as `RDWT`
`Weather Types` = weather, chance, global
([wbDefinitionsTES5.pas L12373](https://github.com/TES5Edit/TES5Edit/blob/9058a79437367c2cb1b757a9021ab443d743012d/Core/wbDefinitionsTES5.pas#L12373));
Oblivion's rows are weather and chance only
([wbDefinitionsTES4.pas L4310](https://github.com/TES5Edit/TES5Edit/blob/9058a79437367c2cb1b757a9021ab443d743012d/Core/wbDefinitionsTES4.pas#L4310)).
All three wikis state that a region's Priority is compared only when its
Override box is checked, per data tab, and that higher priority wins; only
the CK page states a tie rule. A region's Weather section replaces the
climate's weather list rather than adding to it: **an engine choice**, decided
by the owner at §10 Q20 and recorded under VLM-HF-008. No cited page states it
for the weather system. The CK and Fallout CK `FindWeather` pages search "the
currently occupied region (if applicable) or climate" (`ck-uesp-wiki/(main)/`
and `falloutck-uesp-wiki/(main)/FindWeather - Weather.wiki`), which agrees for
Skyrim and FO4 but describes a script lookup and covers no other title.

- **VLM-REG-001.** For an exterior cell, start at the highest Priority among
  Weather sections with the Override flag set. The first tier with exactly
  one region and a usable weather row MUST supply the weather
  (VLM-REG-005, VLM-REG-012). Regions introduced by later plugins follow
  the same rule. *Shipped in Phase 1* (`resolve_cell_weather`, `env_translate/region_weather.rs`).
  Test: `region_weather_override_priority_wins`. The owner ratified this
  rule for Skyrim in §10 Q16 (#7425).
- **VLM-REG-002.** When the Override tiers yield no usable weather, the rows of every covering non-override section MUST form one table and the highest-chance row MUST win (§10 Q2's rule across the merged table), ties going to the higher section Priority, then the lower region FormID, then the authored row order. *Ratified by the owner at §10 Q9 (2026-11-19); shipped in Phase 1 as an engine choice recorded under VLM-HF-008.* Tests: `non_override_regions_merge_and_the_highest_chance_wins`, `a_merged_tie_goes_to_priority_then_the_lower_region_form`, `an_override_section_outranks_the_merged_table`. **Phase 0, census:** none of the three wiki pages
  states which non-override region wins when several overlap. **Census,
  2026-11-07** (`crates/plugin/examples/region_weather_census.rs`, one master at a
  time; exterior cells whose `XCLR` names two or more Weather-carrying regions,
  none overriding, with differing weather tables): Oblivion 527 cells (of 1,108
  overlaps), every one with equal Priority on both sections, so Priority cannot
  decide them; FNV 8, all with different Priorities; FO4 11 (of 75), all with
  different Priorities; Fallout 3 and Skyrim 0. The rule is **not moot** on
  Oblivion, FNV or FO4. **Settled** (#6772, closed 2026-12-08): no original-engine observation was made; the rule is the owner's decision, not an inference.
- **VLM-REG-003.** When none of the cell's regions authors a Weather
  section, the weather MUST come from the climate exactly as today
  (`resolve_exterior_climate` → `resolve_default_weather`). Test: `cell_without_region_weather_keeps_climate_weather`.
- **VLM-REG-004.** Within a chosen table, the weather picked MUST follow the
  rule §10 Q2 decides (recommended: the highest-chance row, the rule
  `resolve_default_weather` applies to climates today).
- **VLM-REG-005.** A row whose global is set MUST take its chance from that
  global's value at resolution time (CK *Weather Tab*: "you may optionally
  choose a global variable that will represent the chance"). Oblivion's
  rows carry no global (xEdit TES4 L4310 above), so the rule is a no-op there by data, not by branch. The FO3 rows carry the global too: weather, chance, global
  ([wbDefinitionsFO3.pas L8960](https://github.com/TES5Edit/TES5Edit/blob/9058a79437367c2cb1b757a9021ab443d743012d/Core/wbDefinitionsFO3.pas#L8960)). Test: `a_rows_global_replaces_its_authored_chance`.
- **VLM-REG-006.** A forced weather set with the override lock
  (`ForcedWeather { locked: true }`, set by ObScript `ForceWeather <w> 1` and
  `weather.force <w> lock`) MUST outrank the region and climate choices until
  released, as the GECK `ForceWeather` page states
  (`geck-uesp-wiki/(main)/ForceWeather.wiki`: "If
  OverrideWeatherFlag is 1, the weather will not change again until
  ReleaseWeatherOverride is called"). `forced_or` (`scene/world_setup.rs`) outranks the climate default. Test: `forced_weather_outranks_region_weather`.
- **VLM-REG-007.** Crossing from one exterior cell into another whose
  resolved weather differs MUST start the existing `WeatherTransitionRes`
  cross-fade instead of replacing `WeatherDataRes` directly. The region path
  MUST install through `apply_environment`, the call a worldspace change
  uses, not a second install path. *Shipped:* `apply_cell_weather` calls it
  (`scene/world_setup.rs`). Test: `only_a_seen_weather_cross_fades` (`scene/world_setup.rs`).
- **VLM-REG-008.** Region membership MUST be the region's `RPLD` polygon overlapping the cell's square, within the region's own `WNAM` worldspace (`RegnRecord::covers_cell`); the cell's `XCLR` list (`CellData::regions`) MUST NOT be consulted for weather. Test: `only_regions_covering_the_cell_in_its_worldspace_count`. *Shipped in Phase 1.* **Phase 0, settled:** the CK page says "it is
  the exact shape of the region as drawn in the Region Preview Window that
  will decide its actual area of effect", not the per-cell list. **Census,
  2026-11-07** (same probe; a region covers a cell when its `RPLD` polygon
  overlaps the cell's 4096-unit square, restricted to the region's own `WNAM`
  worldspace): the two agree on almost every Weather-region pair (Oblivion 9,892
  in both; FO3 4,493; FNV 1,589; Skyrim 9,935; FO4 4,234) and disagree on a
  small, real remainder. Pairs whose polygon holds the cell centre but whose
  cell `XCLR` omits the region: Oblivion 1, FO3 23, FNV 16, Skyrim 1, FO4 12
  (FO3's Washington-top cells have an empty `XCLR` under a covering polygon).
  Pairs `XCLR` names that the polygon does not touch: Oblivion 24, FO3 28,
  FNV 0, Skyrim 42, FO4 88; the `RPLI` edge fall-off explains only 6 of them
  (Oblivion). `XCLR` is a stale snapshot in both directions, so the gate's
  condition is met: **this requirement is revised to the polygon test** (the
  region polygon covers the cell, per the CK page) before Phase 1, and `XCLR`
  is not consulted for weather.
- **VLM-REG-009.** On Skyrim and FO4, an interior whose `XCCM` names a
  region (xEdit: "Sky/Weather from Region",
  [TES5 L6544](https://github.com/TES5Edit/TES5Edit/blob/9058a79437367c2cb1b757a9021ab443d743012d/Core/wbDefinitionsTES5.pas#L6544),
  [FO4 L9052](https://github.com/TES5Edit/TES5Edit/blob/9058a79437367c2cb1b757a9021ab443d743012d/Core/wbDefinitionsFO4.pas#L9052))
  MUST take its portal palette and portal sun from that region's weather
  table. *Shipped in Phase 1* (`CellData::sky_region` is read in `env_translate/region_weather.rs`); test `an_interior_region_takes_its_own_table_and_its_worldspaces_climate`. Census, 2026-11-07 (`region_weather_census`): Skyrim.esm has 214 such interiors, all naming a region present in the master, 213 of them with a Weather section and none with more than one overriding section; Fallout4.esm has 79, 77 with a Weather section. On Oblivion / FO3 / FNV the same tag is a climate (`XCCM` is `wbFormIDCk(XCCM, 'Climate', [CLMT])` in [wbDefinitionsTES4.pas L2354](https://github.com/TES5Edit/TES5Edit/blob/9058a79437367c2cb1b757a9021ab443d743012d/Core/wbDefinitionsTES4.pas#L2354) and [wbDefinitionsFO3.pas L4868](https://github.com/TES5Edit/TES5Edit/blob/9058a79437367c2cb1b757a9021ab443d743012d/Core/wbDefinitionsFO3.pas#L4868); and
  [FNV L5236](https://github.com/TES5Edit/TES5Edit/blob/9058a79437367c2cb1b757a9021ab443d743012d/Core/wbDefinitionsFNV.pas#L5236));
  the parser already splits the two readings, so no per-game branch is added
  downstream.
- **VLM-REG-010.** Region weather resolution MUST run once per cell
  crossing inside `env_translate`, and its output MUST be a `WeatherRecord`
  choice only: no region, game or record identity reaches `WeatherDataRes`,
  `SkyParamsRes` or the renderer
  ([EXAL single boundary](../engine/exal.md#3-the-single-boundary-proposed)).
- **VLM-REG-011.** `env.health` MUST print one `weather.source=` line naming
  the weather source class (§2), the deciding record's EDID and form ID, and
  for a region its Priority and Override bit; in an interior the line names
  the source of the portal weather.
- **VLM-REG-012.** When two or more distinct regions have overriding
  Weather sections at the same Priority, the resolver MUST skip that tier
  and continue at the next lower Priority, following the CK page's tie rule.
  The same fall-through applies across plugins (§10 Q16, #7425). When all
  override tiers have been exhausted, use the non-override merge
  (VLM-REG-002) and fall back to the climate if needed (VLM-REG-003). Test:
  `region_weather_priority_tie_falls_through`. **Phase 0: verify**
  the rule on Oblivion / FO3 / FNV, whose CS and GECK pages state no tie
  rule. **Census, 2026-11-07: moot there.** Cells with two or more overriding
  Weather sections: Oblivion 0, FNV 0, FO3 1,258, and no FO3 cell shares its
  highest Priority between two regions. No vanilla Oblivion / FO3 / FNV
  exterior cell exercises the rule. Skyrim (where the CK page states it) has 9
  cells whose top Priority is shared by regions with different weather tables
  (first: Tamriel (-13,26), regions `000C5852` and `000C5858`, Priority 50).
  The polygon-based `region_weather_coverage_census` covers the resolver's
  real-data fall-through to climate weather in four Skyrim cells. FO4 has
  0 top-Priority ties in the master census.
- **VLM-REG-013.** On Oblivion / FO3 / FNV, the order between a cell's
  `XCCM` climate override and its regions' Weather sections MUST be the shipped one: the cell's `XCCM` climate outranks its regions' Weather sections (test `a_cell_climate_override_outranks_the_regions`), an engine choice recorded under VLM-HF-008 because no cited page states the original's order.
  **Census, 2026-11-07: moot.** No exterior cell of `Oblivion.esm`,
  `Fallout3.esm` or `FalloutNV.esm` carries an `XCCM` (0 of 33,540, 41,958 and
  30,096 cells); the tag appears on interiors only (Oblivion 55 of 1,855, FO3 1
  of 421, FNV 0 of 388). The merged DLC census on 2026-11-29 (#7426) found zero
  exterior `XCCM` overrides across all three official load orders
  ([counts and command](../engine/exal.md#official-dlc-climate-override-census-vlm-reg-013)).
  **Phase 0: verify** the original's order if a third-party mod supplies a
  cell that exercises both inputs.
- **VLM-REG-014.** A forced weather set without the override lock MUST
  yield to the resolved region or climate weather at the next weather
  resolution (the cell crossing of VLM-REG-010). This is the deterministic
  reading, under §10 Q2's recommendation, of the GECK page's "Otherwise, the
  weather will change back in the normal fashion according to the weather
  system", and `ForcedWeather::locked` carries it
  (its doc comment, `crates/scripting/src/obscript_state.rs`). Test:
  `unlocked_forced_weather_yields_at_next_crossing`.

### 5.2 Authored fog profile (`VLM-HF`)

- **VLM-HF-001.** The legacy-ramp fit MUST include the authored fog power
  where the record carries one (FO3 / FNV / Skyrim / FO4 / FO76 `WTHR`
  `FNAM`; `XCLL` on FO3 / FNV and later). The GECK *Weather* page defines
  it: "Fog effects are calculated as a curve. A value of 1 is linear, less
  that one pushes the curve toward the near value, and a value above 1
  pushes the curve toward the far value" (sic). *Shipped in Phase 1:* authored
  fog reaches `FogMedium::from_legacy_ramp_with_power` through
  `from_authored_fog`. The GECK page documents a power curve between the near and far values and its
  direction, not its exact form or the distance it is measured along. The engine fits
  `fog = saturate((d - near) / (far - near))^power` over view-space distance `d`: a power of 1 is linear,
  below 1 raises the fog sooner and above 1 later, the GECK page's direction. The exact form and the
  distance metric are **engine choices** recorded under VLM-HF-008 (§10 Q19; [EXAL §3.3](../engine/exal.md#33-engine-choice-fog-curve-and-distance-metric-vlm-hf-001)
  records both, and `env.health` prints `fog_curve=ramp-pow fog_distance=view-space`, test
  `engine_choices_name_the_fog_curve_and_its_distance`). Revision 18's source for the form, a disassembly of a
  shipped shader package, is no longer this requirement's source (§10 Q19). **Phase 0: verify** (#7428)
  whether the original matches the fit, with original-engine captures that vary the power, the far and the
  near distance one at a time.
- **VLM-HF-002.** *Shipped in Phase 1 (`FogMedium::from_legacy_ramp_with_power`, `unit_fog_power_keeps_the_linear_fit`; the power-1 fit is bit-identical).* A power of 1 MUST reproduce today's fitted extinction exactly, so that every Oblivion record (its `WTHR` `FNAM` is day / night
  near and far only,
  [wbDefinitionsTES4.pas L4726-L4731](https://github.com/TES5Edit/TES5Edit/blob/9058a79437367c2cb1b757a9021ab443d743012d/Core/wbDefinitionsTES4.pas#L4726-L4731))
  and every power-1 record is unchanged. Test:
  `unit_fog_power_keeps_the_linear_fit`.
- **VLM-HF-003.** The FO4 / FO76 `WTHR` far height layer (Far Height Mid,
  Far Height Range) and High Density Scale (`WeatherHeightFog`) MUST be decoded and carried (shipped, Phase 1) and MUST reach `FogMedium` once #6771 settles their semantics (open). xEdit names the fields
  ([wbDefinitionsFO4.pas L15730-L15748](https://github.com/TES5Edit/TES5Edit/blob/9058a79437367c2cb1b757a9021ab443d743012d/Core/wbDefinitionsFO4.pas#L15730-L15748))
  but documents no semantics. **Phase 0: verify** (#6771) what the near / far
  layers and the density scale mean (two stacked exponentials, a near-to-far
  distance blend, or a density multiplier above the mid height); settled by a
  corpus census of the authored values per weather together with matched
  captures from the original engine of two weathers that differ only in those
  fields. The census and the pairs it found are
  [recorded](../engine/procedural-volumetric-fog.md#far-height-layer-census-and-capture-pairs-vlm-hf-003). Until
  then the fields stay unread. `height_mid` also stays unread, for a
  different reason: the shader anchors the profile to the measured ground
  (`with_authored_height_range`).
- **VLM-HF-004.** The FO4 and FO76 height-fog tail MUST be decoded from
  both `CELL` `XCLL` and `LGTM` `DATA`. xEdit defines it after the
  Skyrim-shaped body: Near Height Mid, Near Height Range, Fog Color High
  Near / High Far, High Density Scale, four near / far / high scales, Far
  Height Mid, Far Height Range
  ([XCLL, wbDefinitionsFO4.pas L9003-L9013](https://github.com/TES5Edit/TES5Edit/blob/9058a79437367c2cb1b757a9021ab443d743012d/Core/wbDefinitionsFO4.pas#L9003-L9013);
  [LGTM, L11667-L11677](https://github.com/TES5Edit/TES5Edit/blob/9058a79437367c2cb1b757a9021ab443d743012d/Core/wbDefinitionsFO4.pas#L11667-L11677)).
  *Shipped in Phase 1: `CellLighting::height_fog` / `LgtmRecord::height_fog` hold the `HeightFogTail` (FO4 / FO76, bytes 92..; `CellLighting::height_fog_tail()` maps Starfield's onto the same type).* Before Phase 1 the parser accepted the FO4 128 / 136-byte `XCLL` sizes (`fo4_xcll_sizes_pinned`) but decoded the tail of either record only for Starfield. Tests: `parse_cell_fo4_xcll_decodes_height_fog_tail`, `parse_lgtm_fo4_decodes_height_fog_tail`.
- **VLM-HF-005.** Cell height fog from VLM-HF-004 and from Starfield's `StarfieldLighting` MUST be translated by one shared function into the same `FogMedium` fields the weather path fills, consuming the near height range only until VLM-HF-003's semantics are settled (#6771). *Shipped in Phase 1: `FogMedium::from_authored_fog` is the one translation (ramp, power, maximum opacity and near height range) the weather day / night media, the day snapshot and `CellLightingRes::from_cell_lighting` all use; only the near height range is consumed, per VLM-HF-003.* A12 passed on 2026-11-29. `from_starfield_xcll_preserves_authored_fog_scale_height` exercises the path from a synthetic Starfield plugin to `FogMedium`. Before Phase 1 `CellLightingRes.starfield` was forwarded and unread.
- **VLM-HF-006.** Every new `FogMedium` field MUST interpolate in
  `FogMedium::lerp` so weather and time-of-day cross-fades carry it, as the
  scale height does today (`lerp_interpolates_the_scale_height`).
- **VLM-HF-007.** The froxel grid and the analytic tail MUST evaluate the
  same height profile: with a pinned camera on an exterior fixture,
  changing `--fog-grid-far-m` from its default to its maximum MUST NOT move
  the mean luminance of pixels beyond the larger far plane by more than `SEAM_TOLERANCE`, 2.5 levels of 255 (§10 Q11; the repeat noise is zero in `renderer-stepped`) (the regression `composite.frag` records as "the mountains changing appearance when the grid's reach changes"). *Shipped in Phase 4 (2026-11-08); the gate is `fog-grid-seam.sh`.* The [record](../engine/procedural-volumetric-fog.md#grid-seam-cause-re-measurement-and-baseline-vlm-hf-007) holds the cause, the re-measurement and the earlier baseline.
- **VLM-HF-008.** Any fog-profile value the engine supplies that the
  content did not author (a default scale height, a curve chosen because
  VLM-HF-001 could not be verified, an exterior dust floor from §10 Q7)
  MUST be recorded as an engine choice in the style of
  [EXAL §3.1](../engine/exal.md#31-engine-choice-base-fog-strength-ext-d1-2026-09-29-02)
  and printed by `env.health`. `BASE_FOG_STRENGTH` is one such choice and is
  not reopened here; it MUST scale the new fields' extinction identically. At
  HEAD on 2026-12-05 `env.health` prints `fog_curve=ramp-pow`,
  `fog_distance=view-space`, `region_non_override=merged-highest-chance`,
  `region_table=replaces-climate-list` (§10 Q20),
  `weather_order=cell-climate-over-regions` (VLM-REG-013), `haze_floor`,
  `aperture_dust_floor`, `shaft_dust` and the scaled extinction on its fog
  line. Written records: EXAL §3.1 (base fog), §3.2 (region rules)
  and §3.3 (fog curve and distance).
- **VLM-HF-009.** A decoded fog or god-ray field that Phase 0 rules out of
  the medium MUST be listed with its reason in the design's
  [corpus findings](../engine/procedural-volumetric-fog.md#corpus-findings). The
  [disposition table](../engine/procedural-volumetric-fog.md#fog-and-god-ray-field-disposition-vlm-hf-009)
  (2026-11-26) lists every decoded field. **Open:** its *Not ruled* rows have
  no reason yet, so VLM-G-002 is not met for them.
- **VLM-HF-010.** Skyrim SE's per-time-of-day `WTHR` `HNAM` "Volumetric
  Lighting" references and the `VOLI` records they name MUST be decoded
  (xEdit:
  [WTHR HNAM L13145-L13150, VOLI L13164-L13178](https://github.com/TES5Edit/TES5Edit/blob/9058a79437367c2cb1b757a9021ab443d743012d/Core/wbDefinitionsTES5.pas#L13145-L13178),
  both under `IsSSE`). *Shipped in Phase 1: `parse_voli`, `WeatherRecord::volumetric_lighting`, `EsmIndex::volumetric_lighting`.* Test: `parse_wthr_sse_hnam_and_voli`. **Starfield:** `Starfield.esm` also has 42 `VOLI` records (and `ShatteredSpace.esm` 2), but they are 1,832-byte `BETH` reflection blobs (`REFL`, `BGSVolumetricLighting`: `VLFog_Weather_Clear`, `VLFogHeightUniqueRedmile`, …), not Skyrim's thirteen floats; Phase 1 walks and does not store them, and they need the reflection decoder (the one `WTHS` uses). The Skyrim SE records live in the add-on masters, not in `Skyrim.esm`, so the decode runs over the merged load order; the per-master counts and the field ranges are in the fog design's [corpus findings](../engine/procedural-volumetric-fog.md#corpus-findings) (census 2026-11-07). Whether any decoded field reaches
  `FogMedium` is §10 Q8; until then each is listed under VLM-HF-009.
- **VLM-HF-011.** FO4's `GDRY` god-ray records and the four links to them —
  `WTHR` `WGDR` per time of day, `CELL` `XGDR`, `LGTM` `WGDR`, `LIGH` `WGDR`
  with its god-ray near clip (`DATA` byte 52, `LightData::god_rays_near_clip`; byte 24 is the
  separate shadow-bias `Near Clip`, #6795) — MUST be decoded (xEdit FO4:
  [WTHR L15795-L15804](https://github.com/TES5Edit/TES5Edit/blob/9058a79437367c2cb1b757a9021ab443d743012d/Core/wbDefinitionsFO4.pas#L15795-L15804),
  [CELL L9057](https://github.com/TES5Edit/TES5Edit/blob/9058a79437367c2cb1b757a9021ab443d743012d/Core/wbDefinitionsFO4.pas#L9057),
  [LGTM L11680](https://github.com/TES5Edit/TES5Edit/blob/9058a79437367c2cb1b757a9021ab443d743012d/Core/wbDefinitionsFO4.pas#L11680),
  [LIGH L12849-L12856](https://github.com/TES5Edit/TES5Edit/blob/9058a79437367c2cb1b757a9021ab443d743012d/Core/wbDefinitionsFO4.pas#L12849-L12856),
  [GDRY L15956-L15969](https://github.com/TES5Edit/TES5Edit/blob/9058a79437367c2cb1b757a9021ab443d743012d/Core/wbDefinitionsFO4.pas#L15956-L15969)).
  The Fallout CK documents the light-side use: "Volumetric Light: Whether
  this light should cast Volumetric rays (GodRays)" and "If 'Volumetric
  Light' is checked here you HAVE TO choose the God Ray profile"
  (`falloutck-uesp-wiki/(main)/Light.wiki`). **Census, 2026-11-07** (`Fallout4.esm`): 61 `GDRY` with a 60-byte `DATA` in every record; 63 weathers carry a 32-byte `WGDR` (8 time-of-day slots, 40 weathers non-null, 54 distinct `GDRY`), 7 cells an `XGDR`, 20 lights a `WGDR`, no lighting template one; every reference resolves. `Intensity` runs 0 to 50 (mean 3.5). *Shipped in Phase 1: `parse_gdry`, `EsmIndex::god_rays`, `WeatherRecord::god_rays`, `CellData::god_rays_form`, `LgtmRecord::god_rays_form`, `LightData::god_rays_form` and `LightData::god_rays_near_clip`; the parsed index agrees with the raw census (61 `GDRY`, 63 weathers, 7 cells, 20 lights).* Tests: `parse_fo4_gdry_and_links`, `parse_cell_xgdr_god_rays`, `parse_ligh_wgdr_and_near_clip`. Consumption follows §10 Q8.

### 5.3 Exterior light shafts (`VLM-SH`)

UE5's Volumetric Fog supports "a single Directional Light, with shadowing
from Cascaded Shadow Maps or static shadowing" and shows fog "coming from the
directional light source off screen through the arch", using "a heavy
temporal reprojection filter"; its View Distance is "the distance from the
camera over which Volumetric Fog will be computed"
([Epic, Volumetric Fog in Unreal Engine](https://dev.epicgames.com/documentation/en-us/unreal-engine/volumetric-fog-in-unreal-engine)).
The froxel grid follows Wronski's unified compute-shader froxel scheme
([Wronski 2014](https://bartwronski.com/wp-content/uploads/2014/08/bwronski_volumetric_fog_siggraph2014.pdf))
and Hillaire's physically based, energy-conserving integration
([Hillaire 2015, Physically Based and Unified Volumetric Rendering in Frostbite](https://www.frostbite.com/2015/08/physically-based-unified-volumetric-rendering-in-frostbite/)).
The RT visibility replaces cascades (VLM-NG-006).

- **VLM-SH-001.** A game-data-free exterior lab (`--shaft-lab`, a sibling of `--godray-lab`) MUST place a slotted occluder under a low sun
  in open sky with an authored homogeneous medium, in an open and a solid
  variant.
- **VLM-SH-002.** The script `docs/smoke-tests/exterior-shafts.sh` MUST
  capture the open and solid lab variants, plus a repeat of the open one, and
  fail unless all three of these hold for lab shaft contrast (§2): the open
  value exceeds the solid value by more than twice the repeat noise
  (|open − open repeat|); the open value is at least 0.05; and the solid
  value is at most 0.02.
- **VLM-SH-003.** The lab MUST be pinned by a golden frame,
  `shaft_lab_golden_frame` (`byroredux/tests/golden_frames.rs`), in the
  pattern of `combustion_lab_golden_frame`.
- **VLM-SH-004.** The froxel sun term MAY take its cloud shadow from the
  single camera-column value (`volumetric_sun`; §10 Q3). Per-froxel sampling
  of the SKYAL cloud-shadow map is not promised. A map texel is 125 m
  (`CLOUD_SHADOW_MAP_EXTENT` 64,000 m over `CLOUD_SHADOW_MAP_SIZE` 512).
  VLM-SH-005's 90 m is shorter than one texel; the default grid and its
  maximum reach further than one, and the error that causes is unmeasured
  (§6 row 12).
- **VLM-SH-005.** The lab MUST pass VLM-SH-002's three conditions with the
  occluder 90 m from the camera at the default 128 m grid
  (`--shaft-lab-distance 90`, the range §10 Q10 accepts); the range is
  observable as the farthest occluder distance that still passes. *Met
  2026-11-26:* `exterior-shafts.sh` runs the 90 m case with its own crop (§2)
  ([record](../engine/procedural-volumetric-fog.md#shaft-range-gate-at-90-m-vlm-sh-005)). The
  [2026-11-07 sweep](../engine/procedural-volumetric-fog.md#shaft-range-sweep-vlm-sh-005) is the earlier range
  measurement.
- **VLM-SH-006.** On each exterior fixture of §7.2, a noon and a low-sun
  capture under the fixture's vanilla weather MUST be recorded, the low-sun
  one with the shaft contrast (§2) across a named occluder (§10 Q14). Phase 0 measured clear-weather extinction (rev 3: 0.000349 /m at FNV Goodsprings, about 4.5 % optical depth over the froxel range) and §10 Q7 decided the haze floor (VLM-SH-010) on that evidence. **Content measurement, 2026-11-08** (`docs/smoke-tests/exterior-shafts-content.sh`, #6773): the in-scatter term at noon, 07:00 and 17:30 on the five fixtures is recorded in the fog design (the sun response is large on every fixture), but a contrast across a named occluder is not measurable at the default poses: the froxel view samples at pixel depth, so an occluder's column reads darker from nearness, not shadow. The restated need is VLM-SH-012. *Met 2026-11-27:* both captures and the low-sun contrast are recorded at the five VLM-SH-012 poses ([record](../engine/procedural-volumetric-fog.md#content-shaft-contrast-from-the-checked-in-script-vlm-sh-006--012-2026-11-27)).
- **VLM-SH-007.** Under a pinned camera and frozen clock, frame-to-frame
  luminance variation inside a shaft region MUST be captured as a frame
  sequence (`--bench-capture-every`, `--bench-capture-dir`) and reviewed by
  the owner; the author does not judge noise, as the fire plan's ground rule
  sets ([ground rules](../engine/fire-volumetrics-plan.md#ground-rules)).
  **Owner accepted 2026-11-18:** the current 12-frame exterior lab sequence,
  recorded in [M55 measurements](../audits/M55_LIGHTING_GATES_2026-11-15.md#current-build-recheck-2026-11-18).
- **VLM-SH-008.** Inject and integrate GPU time MUST be recorded
  separately, not combined, at the default grid on each exterior fixture,
  following ROADMAP's bench methodology
  ([How to run a bench](../../ROADMAP.md#how-to-run-a-bench)), and published
  in the design's
  [measurement table](../engine/procedural-volumetric-fog.md#measurement-table)
  (the table itself asks for this split).
- **VLM-SH-009.** The lab MUST include an alpha-tested card in three matched variants (`--shaft-lab-card`,
  `--shaft-lab-card-geo`, `--shaft-lab-card-solid`): one panel whose odd stripes are cut out by alpha, the
  same stripes as real holes, and one unbroken panel. Their finished frames are identical, so the in-scatter
  term over the hole columns differs only where the froxel sun trace stops at a cutout. The cutout panel MUST
  come within 2 % of the geometry holes (`exterior-shafts.sh`), the backbone's "Cutouts use alpha coverage"
  rule ([runtime contract](../engine/physical-lighting-backbone.md#runtime-contract)) observed in the froxels.
  *Met 2026-11-07* by the alpha-aware sun trace (§3 row 17). The measurement and the withdrawn first criterion
  are [recorded](../engine/procedural-volumetric-fog.md#cutout-card-measurement-vlm-sh-009).

- **VLM-SH-010.** The engine MUST supply an exterior haze floor, a minimum
  outdoor extinction recorded as an engine choice under VLM-HF-008 (§10 Q7).
  It MUST raise the global medium's extinction only where the authored
  extinction is below it, so it never thins authored haze; it MUST be a smooth
  function of the sun's elevation that rises toward the horizon, where the
  slanted path through air and dust is longer; and it MUST be zero in an
  interior, where the interior aperture dust floor (VLM-INT-008) and, with the
  sky closed, the shaft dust (VLM-INT-007) apply instead, and below the
  horizon at night.
- **VLM-SH-011.** The floor's default MUST be chosen from captures and
  published: on each exterior fixture of §7.2 a noon and a low-sun capture with
  the floor off and on, the low-sun shaft contrast across a named occluder
  (VLM-SH-006) and the mean luminance change of pixels outside any shaft. The default MUST
  make the low-sun shaft pass the content contrast rule (§2) and MUST keep the
  noon non-shaft luminance change inside the tolerance the owner reviews in
  the capture set, so the floor makes shafts visible without washing out the
  authored look. The floor MUST be adjustable at run time through the existing
  volumetrics settings surface and MUST report its live value on `env.health`.
  *Met 2026-11-27:* the default value is decided (§10 Q12;
  [record](../engine/procedural-volumetric-fog.md#haze-floor-re-measure-and-decision-vlm-sh-011)), `fog.haze`
  adjusts the floor at run time and `env.health` prints its live value. Captures at the VLM-SH-012 poses with the
  shipped floor ([record](../engine/procedural-volumetric-fog.md#content-shaft-contrast-from-the-checked-in-script-vlm-sh-006--012-2026-11-27)) and
  with it off ([record](../engine/procedural-volumetric-fog.md#haze-floor-off-at-the-content-views-vlm-sh-011-2026-11-27)) are
  published (#6773), and the default meets the content contrast rule at all five. The owner accepted the noon change
  measured at these poses, in the finished frame's mean, floor off to default:

  | Fixture | Noon change | Note |
  |---|---:|---|
  | Oblivion | +0.13 % | — |
  | FNV | −0.01 % | One floor-off run differs from all three floor-on runs; cause not established |
  | FO3 | 0 | — |
  | FO4 | 0 | — |
  | Skyrim | −0.60 % | Within what its floor-on runs differ by |

  All five poses also meet the content contrast rule with the floor off, so a pass does not show that the floor is working. This
  PRD does not define the pixels outside any shaft. At noon the record's figures hold at every cut-off it tried; the
  low-sun figures depend on the cut-off, are published at three, and have no bar.

- **VLM-SH-012.** Each exterior fixture of §7.2 MUST have one depth-matched pose, a far surface behind a named occluder, with its sample region (§2), checked into `docs/smoke-tests/exterior-shafts-content.sh`. VLM-SH-006's shaft contrast is recorded on it at one of the script's low-sun hours (07:00 or 17:30), and the same pose is also captured at noon, where no shaft is required (§10 Q14). The owner names the poses and occluders (decided 2026-11-19). **Named 2026-11-27:** all five poses of the [scouting record](../engine/procedural-volumetric-fog.md#content-shaft-pose-scouting-vlm-sh-012-2026-11-26), each with its camera, sample region, occluder and the low-sun hour measured there (07:00; Oblivion 17:30). The Oblivion pose is temporary: its occluder is the SpeedTree placeholder billboard, so it MUST be measured again when real tree geometry replaces that billboard, and its shaft does not show in the finished frame. *Met 2026-11-27:* the script holds all five poses, computes the contrast and applies the content contrast rule, and all five passed ([record](../engine/procedural-volumetric-fog.md#content-shaft-contrast-from-the-checked-in-script-vlm-sh-006--012-2026-11-27)). The Oblivion re-measure is still owed when that billboard is replaced (#7429). **No longer met on Oblivion, found 2026-12-05:** the view's occluder was the placeholder's leaf sheet, which `50abc1c22` replaced on 2026-11-28, and the view now fails the content contrast rule ([record](../engine/procedural-volumetric-fog.md#exterior-shafts-re-run-2026-12-05-6726)). The other four pass. **Met again 2026-12-13:** the owner named a replacement Oblivion view, which passes the content contrast rule, is temporary on the same terms, and whose shaft barely shows in the finished frame ([record](../engine/procedural-volumetric-fog.md#exterior-shafts-re-run-with-a-new-oblivion-view-2026-12-13-6726)). **Preview check 2026-12-30:** the [generated pine](../engine/procedural-volumetric-fog.md#oblivion-pine-with-generated-trees-2026-12-30-7429) passes contrast but fails depth matching. **Owner selection 2026-12-30:** the same pine and camera now use columns 578–677 and rows 21–52. [Fresh measurements](../engine/procedural-volumetric-fog.md#approved-pine-region-measured-2026-12-30) pass depth and contrast for both the default billboard and generated preview. Repeat when generated trees replace the billboard by default (#7429).

### 5.4 Interior coverage (`VLM-INT`)

- **VLM-INT-001.** An opening inventory MUST be checked in for the cells of
  A9's list (§7.2): per cell, each sky aperture or shaft medium, the
  geometry evidence that it borders outdoors, and its converter, as the
  handoff's open item 1 asks
  ([open work](../engine/interior-godrays-status.md#open-work-and-next-experiments)).
  It is met when every A9 `shaft` cell has a checked-in row naming, per
  volume, the exterior counterpart found, or "none found" with the probe
  that looked. A "none found" row meets this requirement and does not stop
  the cell's A9 pass counting (§10 Q18). *Met 2026-12-24* (records in
  [interior shaft openings](../engine/interior-shaft-openings.md) and the
  [Nellis noon-ray A/B](../audits/M55_LIGHTING_GATES_2026-11-15.md#nellis-noon-ray-provenance-2026-11-29)):

  | Cell(s) | Volumes inventoried | Exterior counterpart | Visibility path of the A9 pass |
  |---|---|---|---|
  | `NellisHangar1`, `NellisHangar1b`, `NellisHangar2` | 0 volumes and 0 marked planes since `c119c39c8` (2026-12-08); the 96 planes of the [2026-11-29 record](../engine/interior-shaft-openings.md#nellis-hangar-aperture-geometry-2026-11-29) were painted-card artefacts and are gone ([HEAD measurement](../engine/interior-shaft-openings.md#a9-on-the-nellis-hangars-at-head-2026-12-16-6727)) | Not recorded: the sun now enters through the shell's own openings | Alpha-aware sun ray through the daylight-backdrop shell, which VLM-INT-002's pose rule names only since Q21 (frozen run, searched poses) |
  | `ConcordMuseum01` | 10 of 10 shaft boxes ([record](../engine/interior-shaft-openings.md#concord-museum-window-shaft-geometry-2026-11-29)) | Balcony panes found, with opaque backing ([record](../engine/interior-shaft-openings.md#commonwealth-facade-correspondence-2026-11-29)); boarded window open | Not recorded |
  | `CambridgePD01` | 6 of 6 shafts, 3 panes ([record](../engine/interior-shaft-openings.md#cambridge-police-station-shaft-and-facade-geometry-2026-11-29)) | None found by the door projections | Not recorded |
  | `UniversityPoint01` | 4 of 4 shafts, boarded and solid-backed ([record](../engine/interior-shaft-openings.md#university-point-shaft-geometry-and-noon-response-2026-11-29)) | None found by the door projections | Show Sky rays that miss the panes |
  | `zInstituteRotunda` | 6 of 6 shafts ([record](../engine/interior-shaft-openings.md#db-technical-high-school-trinity-tower-and-institute-rotunda-openings-2026-12-24-6727)) | CIT rotunda facade window sheets, by authored placement | Not recorded |
  | `DBTechHighSchool01`, `TrinityTower01` | 76 of 76 and 12 of 12 shafts ([record](../engine/interior-shaft-openings.md#db-technical-high-school-trinity-tower-and-institute-rotunda-openings-2026-12-24-6727)) | None found: the placement probe does not separate from displaced points | Not recorded |
- **VLM-INT-002.** Each listed `shaft` cell MUST pass the day / night
  procedure below through `--bench-hold` + `byro-dbg`, as
  `interior-shafts-content.sh` runs it. A cell with no fog volume or sky
  aperture fails, except a daylight-backdrop cell (§10 Q21): it runs frozen on the direct route from
  poses the script searches for, and otherwise follows the procedure. A pass counts whichever visibility path supplies its
  pixels, including the marked-plane exception (§2 *Sky aperture*) and Show
  Sky rays that miss the authored opening (§10 Q18, §6 row 14).

  | Step | Rule |
  |---|---|
  | Setup | Free camera (`--fly`); at least 150 entities and a stable count; game clock paused; exposure fixed at 1.0; `render.debug volumetric_radiance`; 1280×720 |
  | Frames per pose | Camera unmoved: noon, midnight, noon again, each after the harness's 12 s time settle |
  | Counted pixel | Rec. 709 luma of the 8-bit capture; the mean of the two noon frames exceeds midnight by more than max(3 levels, 2 × the 99th percentile of \|noon − noon repeat\|) |
  | First poses | `cam.tp` onto up to 4 volumes spread evenly through the first non-empty set: marked sky apertures, else light-shaft volumes, else any volume |
  | Blob | The counted pixels, opened with a 3×3 square; its largest 8-connected component |
  | Pass | At the best pose, the blob covers at least 0.08 % of the frame (737 pixels) |
  | Extension | If the first poses do not pass, every remaining volume of that set is measured too |
  | Invalid, never a pass | A frozen frame (all three identical and not black), a moved or unreadable camera, or an unloaded cell |
- **VLM-INT-003.** A `sealed` control, a listed interior with no sun path,
  MUST pass the same procedure with no sampled pose's blob reaching 0.08 % of
  the frame. A control samples only the first poses (no extension, §6 row 13);
  one with no volume uses up to 4 entities spread through those near its
  spawn. This is the property `interior-godrays.sh` proves on the lab.
- **VLM-INT-004.** Each listed shaft and sealed control MUST pass its day /
  night criterion on direct `--cell` boot and after an exterior-to-interior
  door transition. The two Oblivion controls named in §10 Q17 MUST pass
  direct entry and have an inapplicable door row; so MUST the three Nellis hangars (daylight-backdrop cells,
  §10 Q21), which pass direct entry frozen.
- **VLM-INT-005.** When marked sky apertures exceed `MAX_SKY_APERTURES`,
  the renderer MUST log the number dropped once per cell and MUST keep the
  apertures nearest the camera. *Shipped* (`context/sky_apertures.rs`: nearest-first selection that counts the dropped apertures; the log latch is keyed to the loaded interior root, rev 31).
- **VLM-INT-006.** Converter coverage MUST be published per game as
  converted placed beam references ÷ placed beam references from
  `crates/plugin/examples/baked_beam_census.rs`, extended to the DLC masters
  and to FO4 and Starfield, which the handoff says are unsurveyed. The ratio MUST be read from a live cell,
  not from the unit tests: a converter that no loader path reaches measures 0 ÷ N however well its tests pass.
  **Published, 2026-12-25.** [Live ratios for all six titles, base and DLC](../engine/interior-shaft-openings.md#live-beam-converter-coverage-base-and-dlc-2026-12-25), in the ROADMAP M55 row.

- **VLM-INT-007.** In an interior closed to the sky (its cell does not set Show Sky), where the sun's ray
  is accepted through an authored aperture (a marked `SkyAperture` plane, §2, or a `LightShaft` cone),
  the sun term MUST scatter off an engine-supplied shaft dust (`INTERIOR_SHAFT_DUST_PER_METER`, an engine
  choice recorded under VLM-HF-008, the interior counterpart of VLM-SH-010). It MUST ride the sun term only,
  so the dark room, the local lights and the night gain nothing from it. It MUST NOT apply to glass or
  rim-probe visibility, or under open sky: an exterior, or a Show Sky interior, where the froxel pass tests
  no authored aperture (§10 Q13). [Record](../engine/procedural-volumetric-fog.md#interior-shaft-dust-measurement-vlm-int-007). `env.health`
  MUST print its live value, as VLM-HF-008 requires. *Shipped:* the `shaft_dust` line reads 0 in an exterior
  and under open sky, and the per-metre value where the froxel pass tests authored apertures.
- **VLM-INT-008.** In an interior whose cell shows the sky (Show Sky), holds a `LightShaft` fog volume or
  shows architectural window glass, the engine MUST raise the global medium's extinction to at least
  0.005 / m, an engine choice recorded under VLM-HF-008. A stronger authored medium keeps its value, and a
  diagnostic fog override disables the floor. It applies before `BASE_FOG_STRENGTH`, so the GPU integrates at
  least 0.004 / m. Unlike VLM-INT-007 it thickens the whole room's medium, at every hour. *Shipped*
  (`FogMedium::with_sky_aperture_dust_floor`, applied in `render/mod.rs`); the test
  `sky_aperture_adds_clear_air_dust_without_overriding_stronger_fog` covers the floor function, not the three
  conditions. `env.health` MUST print its live value. *Shipped:* the frame builder records the decision it
  applies, and the `aperture_dust_floor` line reports it; the test
  `the_aperture_dust_floor_decision_is_recorded_as_applied` covers a Show Sky interior, a sealed one and an
  exterior. The light-shaft and glass conditions have no test.

### 5.5 Aerial perspective for distant geometry (`VLM-AP`)

SKYAL already applies Hillaire's Earth atmosphere to cloud layers through a
closed-form Chapman integral, chromatically neutral by the owner's rule
([SKYAL §2.4](../engine/skyal.md#24-far-to-near-composite-upper-cloud-plane-aerial-perspective-2026-10-20)).
Hillaire 2020 adds a camera-frustum aerial-perspective volume applied to
opaque geometry as a post process, 32 × 32 over the screen by default
([Hillaire 2020, A Scalable and Production Ready Sky and Atmosphere Rendering Technique](https://sebh.github.io/publications/egsr2020.pdf), §5.4).

- **VLM-AP-001.** Distant geometry MUST fade toward the sky drawn behind it:
  on an exterior fixture with a far ridge against the horizon, the linear
  luminance difference between ridge pixels and the adjacent sky pixels
  MUST decrease monotonically with ridge distance across the distant-LOD
  band ([distant-LOD completion PRD](distant-lod-completion.md) owns the
  geometry). Before Phase 4 the analytic tail's source was the grid boundary radiance clamped to the authored fog luminance, not the sky. *Phase 4 shipped the air fade: every exterior surface now fades through `sky_air_terms` toward `sky_clear_radiance` (the clouds' own haze colour).* The [tracked ridge sweep](../engine/procedural-volumetric-fog.md#aerial-perspective-on-two-tracked-ridges-2026-12-30) measured non-monotonic contrast on both fixtures. A11 remains open.
- **VLM-AP-002.** The tail's air term MUST be the same function SKYAL uses
  for cloud layers (`sky_air_terms`, `shaders/include/sky.glsl`), so the
  haze in front of a mountain and in front of a cloud at the same distance
  match; a pinned shader-source test (`analytic_tail_uses_the_sky_air_terms`) keeps them shared. *Shipped in Phase 4.*
- **VLM-AP-003.** If §10 Q4 chooses the aerial-perspective volume, its GPU
  time MUST be recorded in the measurement table's "Aerial LUT on" row and
  the visual difference against the analytic tail captured for the owner.

---

## 6. Deliberate deviations and risks

| # | Original behaviour | Redux behaviour | Becomes redundant | Risk and its requirement |
|---|---|---|---|---|
| 1 | Fog follows the authored near / far ramp with a power curve (GECK *Weather*, *Pow*) | A physical medium fitted once at the EXAL boundary ([runtime contract](../engine/procedural-volumetric-fog.md#runtime-contract)) | — | Density or hue drift from the authored look → VLM-HF-001, VLM-HF-002, VLM-HF-008 |
| 2 | Painted beam cards and cone fans draw shafts | Cards suppressed; shafts emerge from medium and RT visibility | — | An opening with no converter loses its beam → VLM-INT-006 |
| 3 | The weather system changes weather over time by chance, as often as the climate's volatility sets (CK / GECK *Climate*: "Use volatility slider to determine how often the weather should change"; GECK *ForceWeather*: "the weather will change back in the normal fashion according to the weather system") | Per §10 Q2: a deterministic highest-chance pick per table | — | Less weather variety than the original → VLM-REG-004, VLM-REG-014, Q2 |
| 4 | Fog thickness as authored | Every medium thinned by `BASE_FOG_STRENGTH` ([EXAL §3.1](../engine/exal.md#31-engine-choice-base-fog-strength-ext-d1-2026-09-29-02)) | — | Faint outdoor shafts → VLM-SH-006; the haze floor Q7 decided thickens a clear exterior beyond its authored look → VLM-SH-010, VLM-SH-011 |
| 5 | Skyrim SE and FO4 author god-ray tuning records (`VOLI` per weather time of day; `GDRY` per weather, cell, lighting template and light — xEdit, §5.2; Fallout CK *Light*), and FO4 scripts can switch god rays off (`falloutck-uesp-wiki/(main)/ForceDisableSSRGodraysDirLight - Game.wiki`) | One medium for fog, shafts and local media, RT-shadowed; the authored god-ray records are decoded and translated only as §10 Q8 decides | — | Shaft range bounded by the grid → VLM-SH-005, Q3; authored god-ray intent lost → VLM-HF-010, VLM-HF-011, Q8. census in the fog design's [corpus findings](../engine/procedural-volumetric-fog.md#corpus-findings) |
| 6 | An interior shows the sky of its region (Skyrim / FO4 `XCCM`) | Same (VLM-REG-009, shipped) | — | Interiors whose `XCCM` region has no Weather section keep the worldspace palette → VLM-REG-009 |
| 7 | Fog power shapes the authored ramp (GECK *Weather*: "Fog effects are calculated as a curve") | The power enters the one fit (VLM-HF-001) | — | Clear-weather exteriors about 4.6x thicker on FNV and Skyrim than before Phase 1 (rev 20), above the haze floor → VLM-HF-002, VLM-SH-011, #6776 |
| 8 | The CK / GECK / CS region pages do not state which non-override region wins, or whether a region's list replaces the climate's | An engine merge rule (VLM-REG-002); the region table replaces the climate list | — | Different weather in overlapping regions, or climate weathers missing inside a region, if the original differs → §10 Q9, Q20 |
| 9 | — (engine-supplied; no original counterpart is cited) | The sun term scatters off an engine-supplied interior shaft dust (VLM-INT-007) | — | A shaft where the original drew none; Show Sky interiors get none of this dust, so their shafts rest on the medium they already have → VLM-INT-007, VLM-INT-002, VLM-HF-008, §10 Q13 |
| 10 | The GECK *Weather* page documents the fog power's direction, not the curve's exact form or its distance metric (VLM-HF-001) | An engine-chosen power curve fitted against view-space distance ([EXAL §3.3](../engine/exal.md#33-engine-choice-fog-curve-and-distance-metric-vlm-hf-001), §10 Q19) | — | Fog onset can differ from the authored look; the difference is unmeasured → VLM-HF-001, VLM-HF-008, #7428 |
| 11 | — (engine-supplied; no original counterpart is cited) | Qualifying interiors get a minimum medium extinction | — | Haze in a room the content authored clear, at night too → VLM-INT-008, VLM-HF-008 |
| 12 | — (engine limit; no original counterpart is cited) | The froxel sun takes one cloud-shadow value from the camera column | — | Beyond one 125 m texel, shafts can disagree with the cloud shadow on the ground; unmeasured → VLM-SH-004 |
| 13 | — (verification limit) | A failing `shaft` cell is searched at more poses than a `sealed` control | — | A control can pass because a leaking pose was never sampled → VLM-INT-002, -003 |
| 14 | A painted beam card draws the shaft; the roof or wall behind it is authored solid (the placed beam meshes, [beam census](../engine/interior-shaft-openings.md)) | A marked plane admits the froxel sun and bypasses opaque geometry beyond it (§2 *Sky aperture*); a Show Sky interior also admits open-sky rays that miss the authored opening | The beam card | Sunlight through geometry the content authored solid, counted as an A9 pass (Nellis Hangar 1, University Point) → VLM-INT-001, VLM-INT-002, VLM-INT-007, §10 Q18 |

The *Becomes redundant* column names only what this PRD can cite. **No community mod is named** (#7427,
checked 2026-12-08); row 14's entry is original content, not a mod.

- **Fog-distance and fog-removal mods are not made redundant.** The engine reads authored fog, so such a
  plugin's edit still applies, and no departure above removes fog (row 4 thins it; rows 7, 9 and 11 can
  add to it). LOOT lists, for example, Oblivion's
  [Jhaerik's Dungeon Fog Remover](https://www.nexusmods.com/oblivion/mods/40555/), tagged `C.Light`.
- **God-ray strength mods are not replaced.** The authored god-ray records feed nothing yet (§10 Q8), so
  an edit to them is lost, not made unnecessary (row 5). LOOT lists FO4's
  `Clarity Stronger Godrays Addon.esp` ([Clarity](https://www.nexusmods.com/fallout4/mods/31991/)).
- **No beam-card texture or screen-space god-ray mod is cited.** LOOT lists plugins only, and Nexus
  refused automated fetches (HTTP 403), so no listing's text was read. Neither category is claimed
  redundant. Naming one later needs a listing that someone has read.

Searched: `masterlist.yaml` on branch `v0.29` of the `loot/` repositories for Oblivion (`f3c0e7f53`),
Fallout 3 (`76e62d547`), New Vegas (`79b2bb6db`), Skyrim SE (`d7e1d5759`), Fallout 4 (`4c7858a84`) and
Starfield (`9c4f8cf7a`).

---

## 7. Per-game scope and acceptance

### 7.1 Per-game scope

The waves follow the engine tiers in
[Game Compatibility](../engine/game-compatibility.md#per-game-support-detail):
the region and profile work is translation-only and lands for every title
whose records carry it; the acceptance captures need a loading cell route.

| Game | In scope | Why / wave |
|---|---|---|
| Oblivion | yes | Wave 1. Region weather tables with the weather-and-chance row (VLM-REG); no fog power (VLM-HF-002 keeps it unchanged); exterior fixtures already run in `m-exteriors.sh` |
| Fallout 3 | yes | Wave 1. Region weather with globals (xEdit [wbDefinitionsFO3.pas L8960](https://github.com/TES5Edit/TES5Edit/blob/9058a79437367c2cb1b757a9021ab443d743012d/Core/wbDefinitionsFO3.pas#L8960)); fog power; MegatonWorld exterior and the painted-fan interiors the handoff lists |
| Fallout: New Vegas | yes | Wave 1, reference title. WastelandNV exteriors; Repcon / Helios / Nellis interiors |
| Skyrim (LE / SE / AE) | yes | Wave 1. Region weather; interior `XCCM` sky-from-region (VLM-REG-009); Tamriel exteriors. SE / AE also carry `VOLI` (VLM-HF-010); LE does not (xEdit gates it on `IsSSE`) |
| Fallout 4 | yes | Wave 2. `WTHR` far height layer, the `XCLL` / `LGTM` tail and `GDRY` (VLM-HF-003, -004, -011), gated on their Phase 0 semantics; Commonwealth exteriors |
| Fallout 76 | translation only | The `WTHR`, `XCLL` and `LGTM` translation is shared with FO4 and lands with it; no acceptance capture, because FO76 exteriors are a named policy skip in `m-exteriors.sh` (#4507). The region resolver is shared and takes no per-game branch, but no census covers FO76 `REGN`, so VLM-REG is not promised for it |
| Starfield | interiors only | Wave 2. `XCLL` / `LGTM` height fog for walkable interiors (VLM-HF-005); Starfield exteriors are a named policy skip in `m-exteriors.sh`, so VLM-REG and VLM-SH do not apply |

No requirement adds a per-game branch past `env_translate`: the `RDWT`
stride, the `XCCM` reading, the `XCLL` / `LGTM` tail layouts and the
god-ray records are settled at the parser, and region and profile choices
at the EXAL boundary.

### 7.2 Acceptance

Each scenario names its data. Game files are read from the user's install
through `--game <profile>`; nothing is checked in but scripts, fixtures that
name cells, and captured numbers. New smoke scripts are indexed in
[`docs/smoke-tests/README.md`](../smoke-tests/README.md) in the commit that
adds them.

| # | Scenario | Drives | Data | Passes when |
|---|---|---|---|---|
| A1 | Region weather resolution | `cargo test` names in VLM-REG-001, -003, -006, -012, -014 | none (synthetic records) | all pass |
| A2 | Region weather census | `crates/plugin/examples/region_weather_census.rs` (rules and counts) and the ignored `region_weather_coverage_census` test in `env_translate/region_weather.rs` (the resolver over every exterior cell: `BYROREDUX_REGION_CENSUS_ESM=<master> cargo test -p byroredux --bin byroredux -- --ignored --nocapture region_weather_coverage_census`) | Oblivion, FO3, FNV, Skyrim, FO4 masters | every exterior cell with a Weather-bearing region reports a region source; tie and `XCCM`-plus-region counts recorded (VLM-REG-012, -013); coverage published in the ROADMAP M55 row (§8) |
| A3 | Live region weather | `--bench-hold` + `byro-dbg`: `env.health` before and after `cam.pos` crosses into a different weather region | FNV `WastelandNV`: Goodsprings `(-17,0)` and Black Mountain `(1,4)`. Skyrim `Tamriel`: Whiterun plains `(2,-4)` and Pine Forest `(5,-11)` | the two `weather.source=` lines name different regions, and the live fog values cross-fade between them (VLM-REG-007, -011). [Both passed 2026-11-29](../engine/exal.md#live-region-weather-crossing-vlm-reg-007-and-vlm-reg-011) |
| A4 | Sky-from-region interior | `--bench-hold` + `byro-dbg`: `env.health` in one `XCCM` interior | Skyrim `WhiterunJorrvaskr` (region `WeatherWhiterun`, run 2026-11-08, #6725) | the `weather.source=` line names the `XCCM` region, not the worldspace climate (VLM-REG-009, -011) |
| A5 | Fog profile translation | `cargo test` names in VLM-HF-002, -004, -010, -011 plus the Phase 1 translate tests | none | all pass |
| A6 | Grid seam | `docs/smoke-tests/fog-grid-seam.sh`: pinned `--camera-pos` / `--camera-forward`, `renderer-stepped`, captures at two `--fog-grid-far-m` values (a gate since Phase 4, tolerance 2.5 levels) | FNV and Skyrim exterior fixtures | VLM-HF-007 holds |
| A7 | Exterior shaft lab | `docs/smoke-tests/exterior-shafts.sh`, `shaft_lab_golden_frame` | none | VLM-SH-002, -003, -005 and -009 pass. [Recheck and golden refresh, 2026-11-29](../audits/M55_LIGHTING_GATES_2026-11-15.md#exterior-shaft-lab-recheck-2026-11-29) |
| A8 | Exterior shafts on content | `docs/smoke-tests/exterior-shafts-content.sh` at each VLM-SH-012 pose: `volumetric_radiance` and finished frames at noon and a low-sun hour, run again with `BYRO_FROXEL_SUN_OCCLUSION=0` | the `m-exteriors.sh` fixture cells for Oblivion, FO3, FNV, Skyrim, FO4 | per-pass ms recorded (VLM-SH-008); low-sun contrast recorded on the VLM-SH-012 poses (VLM-SH-006), each passing the content contrast rule (§2) |
| A9 | Interior day / night | `--bench-hold` + `byro-dbg` per VLM-INT-002, `docs/smoke-tests/interior-shafts-content.sh` | the [sun-path census list](../engine/interior-shaft-openings.md#sun-path-census-vlm-int-001-measured-2026-11-09-6727) contains nine shaft cells, 12 sealed controls, and one reported gap. Oblivion's `TestCave01` and `WarehouseCaveGeneric` are direct-only (§10 Q17) | each listed shaft passes VLM-INT-002 and each control passes VLM-INT-003 on the routes designated in VLM-INT-004. Record the whole list on one commit from a clean tree. `BYRO_BENCH_HOLD_FREEZE_SIM=1` MAY be used only for a direct-route sealed control whose live failure is traced to moving geometry, with a live-sun positive control under the same setting, and for a daylight-backdrop cell (§10 Q21), where the frozen sealed controls are the negative control. Record that result as frozen. [Passed after repeats on `b12ca1d1d`](../audits/M55_LIGHTING_GATES_2026-11-15.md#fresh-a9-and-a10-matrix-2026-12-30) |
| A10 | Interior lab regression | `docs/smoke-tests/interior-godrays.sh` | matched open-roof and sealed-roof lab scenes | the opening produces a localized shaft and exposes the outdoor sky. [Passed on `b12ca1d1d`](../audits/M55_LIGHTING_GATES_2026-11-15.md#fresh-a9-and-a10-matrix-2026-12-30) |
| A11 | Distant-ridge fade | Pinned-camera scene-linear captures at increasing ridge distance | [Depth-checked New Vegas and Skyrim SE ridges](../engine/procedural-volumetric-fog.md#aerial-perspective-on-two-tracked-ridges-2026-12-30) | VLM-AP-001: the ridge-to-sky linear luminance difference falls monotonically with distance on the same tracked terrain point. Skyrim SE passes with a fixed sightline. New Vegas fails. |
| A12 | Starfield interior height fog | `cargo test -p byroredux --bin byroredux from_starfield_xcll_preserves_authored_fog_scale_height` | a synthetic Starfield interior `CELL` with a 108-byte `XCLL` and distinct near and far height ranges | the authored near height range of 42 m reaches `FogMedium::scale_height_meters` (VLM-HF-005). Passed 2026-11-29 |

A scenario passes when every row it names passes on the same commit and the
captures are retained under the run's output directory.

---

## 8. Metrics

One home for the numbers: the ROADMAP M55 row
([Tier 8](../../ROADMAP.md#tier-8--visual-fidelity-stretch-post-tier-4-horizon))
holds the coverage and pass counts and links the design's
[measurement table](../engine/procedural-volumetric-fog.md#measurement-table)
for per-pass milliseconds. The row publishes the A9 pass counts and live
beam converter fixture ratios as of 2026-11-29. Profile field coverage
as the ratio below, full base and DLC converter coverage, exterior
shaft contrast and shaft range are still due there. The M55 row publishes the scored modern-parity checklist.

| Metric | Definition | Granularity |
|---|---|---|
| Region weather coverage | exterior cells whose weather source is a region ÷ exterior cells a Weather-bearing region's `RPLD` polygon covers (VLM-REG-008) | per game master |
| Profile field coverage | decoded fog and god-ray fields reaching `FogMedium` ÷ decoded fields not ruled out under VLM-HF-009 | per game |
| Exterior shaft contrast | VLM-SH shaft contrast (§2) at low sun | per exterior fixture |
| Shaft range | farthest passing occluder distance in the lab (VLM-SH-005) | per grid configuration |
| Interior pass count | listed cells passing VLM-INT-002 to -004 ÷ listed cells | per game |
| Converter coverage | VLM-INT-006 | per game, base and DLC |
| Volumetric cost | inject ms and integrate ms, separately | per fixture, per grid configuration, per bench record |
| Modern parity | items of the §8.1 checklist met ÷ items not declared non-goals | per revision |

### 8.1 Modern-parity checklist

The features Sébastien Hillaire's talk presents as part of Frostbite's system,
read from the
[course slides](https://advances.realtimerendering.com/s2015/Frostbite%20PB%20and%20unified%20volumetrics.pptx)
("Physically Based and Unified Volumetric Rendering in Frostbite", SIGGRAPH
2015; slide text and speaker notes read 2026-11-26; file SHA-256
`c37d2105787f76329b14db98006abb92c71616823f3206de2df3f476aa527a41`). Slide
numbers are the file's slide numbers. Its future-work slide and performance
figures are left out. **7/17 met, 5 partial, 5 unmet** on 2026-12-30. See the [scored checklist](../engine/procedural-volumetric-fog.md#frostbite-feature-parity).
Listing an item neither promises it nor declares it a non-goal; a new non-goal
is the owner's call.

| # | Feature in the talk | Slides | Existing non-goal that bears on it |
|---|---|---|---|
| 1 | Frustum-aligned froxel volumes (the talk's default: 8×8-pixel tiles, 64 depth slices) | 12 | — |
| 2 | Separate stages for material properties, froxel light scattering and final integration | 13 | — |
| 3 | Physical medium parameters: scattering and absorption (or albedo and extinction), emission and a single-lobe Henyey-Greenstein phase | 15, 16 | — |
| 4 | Depth fog, height fog and local fog volumes, with or without density textures, summed per froxel with an averaged phase | 16 | — |
| 5 | Ambient lighting from a diffuse SH probe, weighted by the phase function | 19 | — |
| 6 | Sun scattering shadowed by opaque geometry (the talk uses cascaded shadow maps) | 19 | VLM-NG-006 covers the cascade technique, not the shadowing |
| 7 | Local-light scattering from culled light lists | 20 | — |
| 8 | Shadowed local lights in the medium | 20 | — |
| 9 | Temporal integration: a jitter offset shared along each view ray and by material and lighting samples, reprojection, exponential blending, no history outside the previous frustum | 23 | — |
| 10 | Energy-conserving integration of each slice against its own transmittance | 28–30 | — |
| 11 | The result applied to opaque surfaces per pixel | 31 | — |
| 12 | The result applied to transparent surfaces (the talk evaluates per vertex) | 31 | — |
| 13 | Results validated against a single-scattering path tracer (the talk uses Mitsuba) | 32–34 | — |
| 14 | Volumetric shadow maps from extinction volumes, received by opaque surfaces, particles and media | 38, 39, 51 | — |
| 15 | Particles voxelized so they cast volumetric shadows | 40, 52–56 | VLM-NG-001 bears on fire and smoke only |
| 16 | High-quality sun scattering and self-shadowing for particles (Fourier opacity maps) | 43 | VLM-NG-001 bears on fire and smoke only |
| 17 | Physically based sky and atmosphere | 44 | — (SKYAL owns the sky) |

---

## 9. Delivery sequence

Dependencies: M34 (exterior lighting and time of day, completed), M44 (the
REGN-parsing dependency the ROADMAP row names, completed),
SKYAL cloud shadows (shipped), and the exterior fixtures of
`m-exteriors.sh`. The fire plan (#6531) runs independently; neither blocks
the other.

**Phase 0 — Verify, census and baseline (no engine code).** Resolve §10.
Close every **Phase 0: verify** item: region weather replacing the climate
list (§5.1), the non-override region rule (VLM-REG-002), `XCLR` versus
region polygons (VLM-REG-008), the tie rule off Skyrim (VLM-REG-012), the
`XCCM`-versus-region order (VLM-REG-013), the fog-power curve (VLM-HF-001),
the far height layer and density-scale semantics (VLM-HF-003), the
`VOLI` / `GDRY` census (§6 row 5), whether vanilla clear weather yields
visible exterior shafts (VLM-SH-006), and the cutout behaviour of the
froxel trace (VLM-SH-009). Write the region-weather section into
[EXAL](../engine/exal.md) and the god-ray findings into the fog design's
corpus findings. Run the region census probe (read-only example) and the
`XCCM` interior census; extend `baked_beam_census` to DLC, FO4 and
Starfield; capture the exterior baseline (A6, A8) at HEAD. Exit: the verify list is closed or filed as issues, the two design sections, the census
tables and the baseline captures with their per-pass milliseconds are
checked in, and §10 carries **Decided** on every item.

*Status, 2026-11-07 (#6724).* Closed: VLM-REG-008 (revised to the polygon
test), -012 and -013 (moot on Oblivion / FO3 / FNV), VLM-HF-001 (curve form
read from shipped bytecode; relabelled an engine choice at revision 63, §10 Q19), VLM-SH-006's extinction question (the haze floor,
Q7) and VLM-SH-009 (the alpha-aware trace). Filed: VLM-REG-002 and the
replace-versus-add question (#6772), VLM-HF-003 (#6771), VLM-SH-006's contrast
across a named occluder (#6773), converter coverage beyond FO3 / FNV (#6774),
and a bench-harness defect found on the way (#6775). Written: EXAL §3.2, the
fog design's corpus findings, the beam-census table. Baselines: A6 (fails at
HEAD, `fog-grid-seam.sh`) and A8's per-pass milliseconds (revision 14).

**Phase 1 — Region weather and the authored profile.** VLM-REG-001 to -014 and VLM-HF-001 to -011, translation and parser only (VLM-HF-003's `FogMedium` half waits on #6771). Exit: A1, A2, A3, A4
and A5 pass; region weather coverage and profile field coverage are
published in the ROADMAP M55 row; `m-exteriors.sh all cycle` stays green.

**Phase 2 — Exterior shafts.** VLM-SH-001 to -012, with the range and the
cloud-shadow sampling Q3 decides and any haze floor Q7 decides. Exit: A7
passes; A8's contrast (on the VLM-SH-012 poses) and inject / integrate milliseconds are published against the Phase 0 baseline on the same machine; the owner has reviewed
the VLM-SH-007 sequences.

*Status, 2026-12-14 (#6726).* VLM-SH-001 to -012 are met or shipped. A7 passes, its golden frame against a new
reference for the reshaped clouds; A8 passes all five views, with a new Oblivion view named by the owner; inject and
integrate milliseconds are published against the Phase 0 baseline
([record](../engine/procedural-volumetric-fog.md#exterior-shafts-re-run-with-a-new-oblivion-view-2026-12-13-6726));
the owner accepted the VLM-SH-007 sequence (2026-11-18); shaft contrast and range are published in the ROADMAP M55
row (§8). The Oblivion re-measure (#7429) is owed when real tree geometry replaces the placeholder billboard.

**Phase 3 — Interior coverage.** VLM-INT-001 to -008. Exit: A9's interior
pass count is published per game with every listed cell passing, A10
still passes, and VLM-INT-001 and VLM-INT-006 are met.

*Status, 2026-12-05 (#6727 open).* The A9 pass count is published per game in the ROADMAP M55 row, with every
scored row passing on clean build `090381767`, and A10 passed on the same binary (2026-11-29). Under §10 Q18
those passes count, including Nellis Hangar 1 and University Point. Open: VLM-INT-001 (three FO4 cells not
inventoried, and the open counterparts in its table) and VLM-INT-006 (full base and DLC live ratios). Skyrim's
`AbandonedShackInterior` remains the reported gap outside the list.

*Status, 2026-12-16 (#6727 open).* The 2026-12-05 paragraph no longer holds for FNV. `c119c39c8` (2026-12-08)
removed the marked planes the three Nellis hangars passed A9 on, and A9 at HEAD does not pass them: with no volume
to aim at the script's poses are arbitrary props (two cells invalid, one FAIL), and on the 2026-12-08 poses the live
repeat noise (8 to 21 levels, local-light drift) exceeds the shaft's 4 to 7 level change, while the same poses
frozen read 3.5, 2.5 and 14.8 % at under 2 levels of noise ([record](../engine/interior-shaft-openings.md#a9-on-the-nellis-hangars-at-head-2026-12-16-6727)).
The published FNV rows of the ROADMAP M55 row (8 of 8 on `090381767`) stand for that build only. A10 passes at HEAD.
The owner decided Q21 (option B) the same day: the three hangars are measured frozen on the direct route from searched poses, with an inapplicable door row, and all three pass that ([record](../engine/interior-shaft-openings.md#a9-on-the-nellis-hangars-frozen-with-a-pose-search-prd-q21-2026-12-16-6727)). Phase 3's exit is not met: VLM-INT-001's three FO4 cells and VLM-INT-006's full
base and DLC ratios are open as before. The owner approved the VLM-INT-002 and -004 wording that Q21 needs
on 2026-12-24 (revision 72).

*Status, 2026-12-24 (#6727 open).* VLM-INT-001 is met: every A9 `shaft` cell now has its rows. The Nellis
hangars have no volume to name, and Concord's boarded window (`000308EF`, counterpart unverified) counts as none
found. The last three FO4 cells rest on an authored-placement probe, weaker than the 2026-11-29 ray probes
([record](../engine/interior-shaft-openings.md#db-technical-high-school-trinity-tower-and-institute-rotunda-openings-2026-12-24-6727)).
The A9 matrix was then re-run on one commit since Q21 (`b36be2a8c`, clean tree, copied binaries): the direct route
scored 20 of 21 rows and the door route 16 of 16, the Skyrim gap stays open on both, and A10 passes. The one
failure is the Skyrim sealed control `HillgrundsTomb01`: 0.19 % on its first pose and 0.24 % on a repeat against the
0.1 % floor, 0.0069 % through the door, and the changed pixels of the two runs barely overlap (16 shared pixels between sets of 1,511 and 2,512),
and the band is the repeat noise of the cell's 42 flame and warp fog volumes: moving them away removes it, and the gate's
p99 noise estimate does not bound it ([record](../audits/M55_LIGHTING_GATES_2026-11-15.md#what-draws-the-hillgrundstomb01-band-2026-12-24)).
An opt-in coherent-blob gate (`BYRO_INTERIOR_GATE=blob`, `2192ae8df`; the default is unchanged) passes the cell on all four
direct runs, at 0.008 % to 0.050 % against a 0.05 % floor, where the pixel count fails three of the four; `TrinityTower01`
holds at 0.117 % and 0.123 % on one reproducible pose, and the floor is not settled ([record](../audits/M55_LIGHTING_GATES_2026-11-15.md#the-coherent-blob-gate-as-an-opt-in-prototype-2026-12-24)).
Phase 3's exit is still not met: the direct route fails a listed cell under the default gate, and VLM-INT-006's full base and DLC
ratios are open. How to treat the control, and which gate to use, is the owner's call.

*Status, 2026-12-25 (#6727 open).* The owner adopted the coherent-blob count at 0.08 % as the VLM-INT-002 / -003
gate. Replayed through it, the `b36be2a8c` captures score 21 of 21 rows on the direct route and 16 of 16 on the
door route, `HillgrundsTomb01` included; the Skyrim gap stays open ([record](../audits/M55_LIGHTING_GATES_2026-11-15.md#the-blob-count-adopted-2026-12-25)).
This is a replay of one commit's captures, not a new run. VLM-INT-006's full base and DLC ratios remain open.

*Status, 2026-12-25, later (#6727 open).* VLM-INT-006 is met: the [full base and DLC live ratios](../engine/interior-shaft-openings.md#live-beam-converter-coverage-base-and-dlc-2026-12-25) are
published, from 1,298 boots with none failed. VLM-INT-001 is met and A10 passes. What is not settled is A9 "with
every listed cell passing": under the adopted gate it rests on a replay, and that gate's wording awaits approval.

*Status, 2026-12-30 (#6727).* Phase 3 met. The owner approved revision 77. The
[fresh matrix](../audits/M55_LIGHTING_GATES_2026-11-15.md#fresh-a9-and-a10-matrix-2026-12-30) on clean build `b12ca1d1d` scored
18/21 direct on the first run and 21/21 after repeats, with 16/16 door returns on the
first run. Concord required a stable camera repeat. Hillgrund and Trinity Tower varied
between runs. Only the live Trinity Tower repeat counts. Skyrim's gap remains open
outside the score. A10 passed on the same binary. The opening inventory and converter
coverage above meet VLM-INT-001 and -006.

**Phase 4 — Aerial perspective.** VLM-AP-001 to -003, in the form Q4
decides. Exit: A6 and the VLM-AP-001 ridge sweep pass on the FNV and Skyrim
fixtures, and the modern-parity metric is published.

*Status, 2026-11-19.* The air fade, the shared air term (VLM-AP-002) and A6 are met; the exit is not: the VLM-AP-001 ridge sweep and the modern-parity metric are unmeasured, and the ROADMAP M55 row must say so. A11 holds the sweep and
§8.1 the unscored parity checklist. The phase issue #6728 was closed on
2026-11-08 with this exit unmet and reopened on 2026-11-26.

*Status, 2026-12-30 (#6728 and #6729 open).* A6 passed for both fixtures.
The [A11 measurements](../engine/procedural-volumetric-fog.md#aerial-perspective-on-two-tracked-ridges-2026-12-30) track one ridge point per game.
The fixed-sightline Skyrim series passes. New Vegas misses monotonicity. The parity score is published
at 7/17. Phase 4 remains open. Q4 still selects the analytic tail, with an
aerial-perspective volume conditional on the outcome.

---

## 10. Decisions required

Each needs the project owner. The recommendation is the first option.

1. **Q1 — Does fire belong under this PRD?** Recommended: no. The
   [fire plan](../engine/fire-volumetrics-plan.md) predates the PRD gate,
   has its own tracking (#6531 and phase issues), owner-reviewed stages and
   ground rules; this PRD lists its items in §3 and treats them as owned
   elsewhere (VLM-NG-001). The ROADMAP M55 row and its Known Issue would then
   name #6531 as the owner of the combustion follow-ups and of the derived
   reach. Alternative: absorb it as an area `VLM-CMB` restating the plan's
   phase exits as requirements, with the consequence that the same work is
   tracked twice and the already-reviewed stages need re-review under the
   rubric.
   **Decided** (2026-11-07): the recommendation — fire stays under the fire plan (#6531); VLM-NG-001 stands.
2. **Q2 — How is a weather picked from a region's table?** Recommended: the
   highest-chance row, the one rule EXAL already fixes for climates
   (`resolve_default_weather`, #5424), so a cell's weather is deterministic,
   saves need no new state, and an unlocked forced weather yields at the
   next cell crossing (VLM-REG-014). Alternative: chance-weighted rolls over
   game time, as the original weather system does; the consequence is a
   seeded random stream in the save (M45), a roll interval derived from the
   climate's volatility (CK / GECK *Climate* name the slider but give no
   formula, so it starts as a **Phase 0: verify** item), and a scope that
   reaches past M55 into weather simulation — EXAL's one-rule default would
   be reopened for climates too.
   **Decided** (2026-11-07): the recommendation — the highest-chance row; an unlocked forced weather yields at the next cell crossing (VLM-REG-014).
3. **Q3 — How far must outdoor shafts reach?** Recommended: the froxel grid
   only — the default far plane, adjustable to the existing
   `--fog-grid-far-m` maximum — with the analytic tail unshadowed; this is
   the bounded-range model UE5 also uses ("View Distance … over which
   Volumetric Fog will be computed", §5.3), and VLM-SH-004 stays on the
   camera-column cloud value. Alternative A: a second, coarser far cascade
   of froxels for long shafts from ridges and cloud gaps, costing a second
   inject / integrate pair and per-froxel cloud-shadow sampling (VLM-SH-004
   active). Alternative B: shadowed in-scattering in the analytic tail by a
   ray march against the cloud-shadow map only, giving crepuscular rays from
   clouds but not from terrain.
   **Decided** (2026-11-07): the recommendation — the froxel grid only, with the analytic tail unshadowed; VLM-SH-004 stays on the camera-column cloud value.
4. **Q4 — Aerial perspective for geometry.** Recommended: keep the analytic
   tail and give it SKYAL's closed-form air term (VLM-AP-002), adding the
   Hillaire 2020 volume only if VLM-AP-001 fails with it. Alternative: build
   the camera-frustum aerial-perspective volume now (the fog design's
   follow-up 4), which adds a pass and a resident 3D texture before any
   measurement says the analytic tail is insufficient.
   **Decided** (2026-11-07): the recommendation — the analytic tail gets SKYAL's closed-form air term (VLM-AP-002); the Hillaire 2020 volume only if VLM-AP-001 fails with it.

**Q5** — withdrawn, rev 2. Rev 1 asked whether to build a non-RT cascade
visibility path; the ROADMAP M55 row already rules it out, so it is cited
as VLM-NG-006 instead of being reopened.
**Decided** (2026-11-07): withdrawn at rev 2; settled by VLM-NG-006.

6. **Q6 — Which modern reference sets the parity checklist?** Recommended:
   keep the one ROADMAP's M55 row names, Hillaire's Frostbite volumetrics
   (SIGGRAPH 2015), which the design's references
   list from 2026-11-26 (rev 38 corrects the earlier claim that they already did), so the PRD and the
   design measure against one source and nothing already decided is
   reopened. Alternative A: UE5 Volumetric Fog with Exponential Height Fog,
   publicly documented and current (§5.3); the consequence is a ROADMAP row
   edit, and the parity metric is still a feature-list reading, because no
   UE5 build renders the same content. Alternative B: Red Dead Redemption
   2's atmosphere as a higher bar, which has no public build or
   documentation beyond talks and would make the metric a reading of a talk.
   **Decided** (2026-11-07): the recommendation — Hillaire's Frostbite volumetrics (SIGGRAPH 2015) stays the one parity reference.
7. **Q7 — An exterior haze floor if vanilla weather shows no shafts.**
   Recommended: none; shafts appear where the content authors haze, and
   VLM-SH-006 reports where they do not. Alternative: a minimum outdoor
   extinction recorded as an engine choice (VLM-HF-008), like the interior
   `with_sky_aperture_dust_floor`, which makes shafts visible everywhere at
   the cost of thickening every clear exterior beyond its authored look.
   **Decided** (2026-11-07): the alternative, not the recommendation — the engine supplies a minimum outdoor extinction recorded as an engine choice under VLM-HF-008. It exists so exterior shafts are visible on clear weather, which the owner's goal requires; its form is bounded by VLM-SH-010 so it never thins authored haze and is sun-angle aware, and VLM-SH-011 owns its measurement. The consequence the alternative names (a thicker clear exterior than the authored look) is accepted, and VLM-SH-011 caps it.
8. **Q8 — What do the authored god-ray records feed?** Recommended: decode
   and census them (VLM-HF-010, -011) and feed nothing into `FogMedium`
   until a cited source settles each field's meaning; fields that
   tune the original screen-space effect rather than describe the medium
   are listed under VLM-HF-009, consistent with VLM-NG-003. Alternative A:
   map them now onto the medium (density and phase-function fields onto
   extinction and anisotropy, colour onto albedo), which gives Skyrim SE and
   FO4 their authored shaft look at the cost of guessing semantics no source
   documents. Alternative B: declare them a non-goal and skip the decode,
   which saves parser work but leaves VLM-G-002's "whole authored profile"
   short by two record types on two titles.
   **Decided** (2026-11-07): the recommendation — decode and census the authored god-ray records (VLM-HF-010, -011); feed nothing into `FogMedium` until a cited source settles each field's meaning.
   *Amended 2026-11-26 with the owner's agreement:* both sentences first named Phase 0, which has since closed.

9. **Q9 — Does the owner ratify the non-override region merge (VLM-REG-002)?**
   Recommended: ratify it as an engine choice recorded under VLM-HF-008: with
   no Override section, the rows of every covering Weather section form one
   table, the highest chance wins, ties go to the higher section Priority,
   then the lower region FormID, then the authored row order. It ships today
   and none of the three wiki pages states the original's rule (#6772 holds the
   observation). Alternative A: use one covering region's table only (the
   lowest FormID); simpler to explain, but it discards authored rows and
   changes Oblivion's 527 equal-Priority cells. Alternative B: keep it
   provisional until #6772; the PRD could not stay ACTIVE with an open item.
   **Decided** (2026-11-19): the recommendation — the merge is an engine choice, revisited only if the #6772 observation disagrees.
10. **Q10 — What outdoor shaft range does VLM-SH-005 require?**
    Recommended: the measured range, a pass at 90 m of the default 128 m grid,
    which is what Q3's "froxel grid only" delivers. Alternative A: require the
    full 128 m, which needs a change to the grid's far fall-off or a larger
    default grid and its inject cost. Alternative B: reopen Q3 for a second far
    cascade, which is scope past M55's current slice.
    **Decided** (2026-11-19): the recommendation — VLM-SH-005 requires a pass at 90 m on the default grid.
11. **Q11 — Which tolerance gates the grid seam (VLM-HF-007)?**
    Recommended: `SEAM_TOLERANCE` 2.5 levels of 255, because the literal
    "within repeat noise" bar cannot hold where the grid resolves real shadows
    beyond 128 m (measured moves are at most about 2 levels). Alternative A: 2.0
    levels, closer to the worst case with less headroom on other hardware.
    Alternative B: keep the literal bar, which fails by construction.
    **Decided** (2026-11-19): the recommendation — the gate is 2.5 levels.
12. **Q12 — What happens to the exterior haze floor now that the authored fog power thickens the medium (#6776)?**
    Recommended: keep the floor and its default, `0.0006 / m x (1 + 6 x (1 - sin e)^3)`
    faded around the horizon. It is a maximum, so since the power entered the fit it
    binds on 0 of 13 sampled hours on FO3 and Skyrim, 2 on FO4, 3 on FNV and 11 on
    Oblivion, whose records carry no fog power and whose exteriors it is therefore the
    only haze for ([re-measure](../engine/procedural-volumetric-fog.md#haze-floor-after-the-authored-fog-power-q12-re-measure-2026-11-19)).
    Alternative A: lower the horizon gain; only Oblivion and the horizon hours move, at
    the cost of fainter low-sun shafts there, and no lower value has been measured.
    Alternative B: withdraw VLM-SH-010 and -011, which reverses Q7 and returns Oblivion
    to its authored 0.00043 / m (the floor-off captures show that look).
    **Decided** (2026-11-19): the recommendation — the floor and its default stand.
13. **Q13 — Does a Show Sky interior get the interior shaft dust (VLM-INT-007)?**
    Recommended: no. Keep the shipped behaviour and say that the dust applies only in
    interiors closed to the sky. The froxel pass treats a Show Sky interior as open
    sky and tests no authored aperture there. FO4's six `shaft` cells are Show Sky
    cells (rev 26), and rev 30 records all six passing on 2026-11-18 on a build,
    `9bbc76bc88a1`, that already skipped that test under open sky, so those passes
    did not depend on the dust.
    Alternative: test authored apertures in Show Sky interiors too and give those rays
    the dust. That is a shader change that adds an engine-supplied medium to those
    cells' shafts, and their day / night results would need measuring again.
    **Decided** (2026-11-26): the recommendation — the behaviour stands.
14. **Q14 — How is shaft contrast measured on content, and at which hours?**
    Recommended: compare the same pixels with the froxel sun shadow on and off over
    a region fixed per pose (§2), and require a shaft at low sun only. Noon is still
    captured, and VLM-SH-011 still judges the haze's change outside any shaft there.
    The earlier same-frame measure, a shaft region minus an adjacent occluded one,
    had the wrong sign at the one FNV pose scouted on 2026-11-26: the shadowed sky
    near the sun read brighter than the lit sky, with the froxel sun shadow both on
    and off
    ([scouting record](../engine/procedural-volumetric-fog.md#content-shaft-pose-scouting-vlm-sh-012-2026-11-26)).
    That search found no distant shaft at noon among the views it tried around one
    FNV occluder; it covered no other FNV site and no other fixture. The five
    low-sun poses recorded afterwards read about 0.01 or less at noon; they were
    chosen for low sun, and no noon pose was searched for on the other four.
    Alternative: keep the same-frame measure and require a shaft at both hours. It
    needs lit and occluded regions that scatter sunlight equally toward the camera,
    and a pose with a distant shaft at noon on each fixture; neither has been shown.
    **Decided** (2026-11-27): the recommendation.
15. **Q15 — What content shaft contrast passes?**
    Recommended: the two bars VLM-SH-002 sets for the open lab variant, as the
    content contrast rule (§2): at least 0.05 and more than twice the repeat noise.
    The five scouted poses read 0.135 to 0.235 on 2026-11-26 and -27, with repeat
    noise of at most 0.0015
    ([scouting record](../engine/procedural-volumetric-fog.md#content-shaft-pose-scouting-vlm-sh-012-2026-11-26)).
    The bar was set after those values were read, on regions chosen at a strong part
    of each shaft, so its use is to catch a later loss of contrast. It measures froxel
    radiance, so a pose can pass while its shaft does not show in the finished frame,
    as Oblivion's does. The lab's solid-variant ceiling is not carried over: a content
    pose has no solid variant.
    Alternative: record the value and set no bar. VLM-SH-011's contrast clause and
    A8's contrast cell would then have no value that fails.
    **Decided** (2026-11-27): the recommendation.
16. **Q16 — How should Skyrim region weather resolve overlaps across plugins?**
    **Decided** (2026-11-29, [#7425](https://github.com/matiaszanolli/ByroRedux/issues/7425)).
    Keep the shipped ordering for distinct regions. Once plugin records
    are resolved, compare Weather sections by Override and descending
    Priority, skip tied Override tiers, and use the Q9 merge when no usable
    Override tier remains. This applies to newly added regions and to
    regions whose records were edited by later plugins.
    The CK *Region Data* page also gives a later-plugin precedence rule
    for newly added regions. Its interaction with Override, Priority and
    ties in the original game remains unverified. The test launch stopped
    before reaching a save because Proton could not connect to Steam.
    [Creation Kit Region Data](https://skyrimck.uesp.net/wiki/Region#Region_Data)
17. **Q17 — Which A9 routes apply to the two Oblivion controls without exterior access?**
    **Decided** (2026-11-29). Keep `TestCave01` and `WarehouseCaveGeneric`
    as direct-only sealed controls. Their door rows are inapplicable.
    `TestCave01` links to `TestCave02` with no route from outdoors, and
    `WarehouseCaveGeneric` has no authored cross-cell teleport door.
    [Authored route census](../engine/interior-shaft-openings.md#direct-only-a9-controls)
18. **Q18 — Does an A9 pass count when the marked-plane exception or Show Sky rays that miss the opening supply it?**
    Recommended: report such a pass separately and do not count it toward VLM-G-004. Nellis Hangar 1's response
    is 0 % with the exception off, and University Point's sun-lit rays do not cross its panes (VLM-INT-001 table),
    so neither shows sunlight through an authored opening. The consequence is a lower A9 pass count.
    Alternative A: count every pass whatever its path, recording the path where the inventory has measured it
    and the risk as §6 row 14. Alternative B: remove the exception from the shader and re-run A9, which Nellis
    would likely fail.
    **Decided** (2026-12-05): Alternative A, not the recommendation. A pass counts whichever visibility path
    supplies it (VLM-INT-002); VLM-INT-001 records the path where measured, and §6 row 14 records the risk.
19. **Q19 — What is VLM-HF-001's source for the fog curve's exact form?**
    Recommended: cite the GECK *Weather* page for what it documents (a power curve between near and far, and
    its direction) and record the exact form and distance metric as engine choices under VLM-HF-008. Revision
    18 settled the form by disassembling a shipped shader package, before the owner's 2026-11-20 ruling against
    decoding original binaries to settle rules. No code changes. Alternative A: keep the disassembly as the
    source, as a stated exception to that ruling. Alternative B: mark the form **Phase 0: verify** and settle it
    by original-engine captures (widening #7428).
    **Decided** (2026-12-05): the recommendation. VLM-HF-001 and §6 row 10 are relabelled; #7428 stays as the
    capture check of whether the original matches.

20. **Q20 — Does a region's Weather section replace the climate's weather list or add to it?**
    Recommended: it replaces it, as shipped, recorded as an engine choice under VLM-HF-008. The CK and Fallout
    CK `FindWeather` pages agree for Skyrim and FO4 (§5.1). Alternative A: add the region rows to the climate
    list, which needs a rule for combining their chances and a code change. Alternative B: take the same choice
    and keep #6772 open for an original-engine observation.
    **Decided** (2026-12-08): the recommendation. #6772 closes on this and Q9, without an observation.
21. **Q21 — How is A9 measured on a cell whose sun path is a daylight-backdrop shell, which has no volume to aim at?**
    VLM-INT-002 fails a cell with no fog volume or sky aperture, and `c119c39c8` left the three Nellis hangars with
    neither: the sun reaches their air through the shell's own window cut-outs (the alpha-aware froxel ray). At HEAD
    the live pass cannot see the shaft: it changes the in-scatter by 4 to 7 levels where local-light drift gives a
    repeat noise of 8 to 21 ([record](../engine/interior-shaft-openings.md#a9-on-the-nellis-hangars-at-head-2026-12-16-6727)).
    Recommended: B, the only option with a measurement behind it. Alternative A: keep VLM-INT-002 as written, count
    the three hangars as failing (FNV 5 of 8 on the 2026-11-29 matrix's terms) and treat the faint shaft as engine
    work (strength is the owner's call, VLM-INT-007); Phase 3's exit then waits on that. Alternative B: a
    daylight-backdrop cell is measured on the direct route with the world frozen (`BYRO_BENCH_HOLD_FREEZE_SIM=1`),
    from poses the harness finds without naming them (a pose search over the shell's interior), with its door row
    inapplicable as in Q17 and the frozen sealed controls as the negative control for that setting; Hangar 1 gave
    3.5, 2.5 and 14.8 % on three of four frozen poses. Alternative C: add a sun-term-only radiance view and score
    every shaft cell on it, which removes light drift on both routes and keeps the door row; it is renderer work (a
    debug view, a shader change, SPIR-V) and no measurement yet shows the view is quiet live.
    **Decided** (2026-12-16): Alternative B, the recommendation. VLM-INT-002, VLM-INT-004 and A9's freeze rule follow
    (revision 71, approved 2026-12-24); the three hangars pass it ([record](../engine/interior-shaft-openings.md#a9-on-the-nellis-hangars-frozen-with-a-pose-search-prd-q21-2026-12-16-6727)).

---

## 11. Document map

| Need | Go to |
|---|---|
| How the froxel medium, the fit and the analytic tail work | [Procedural Volumetric Fog](../engine/procedural-volumetric-fog.md) |
| Per-pass milliseconds and the cost targets | [Measurement table](../engine/procedural-volumetric-fog.md#measurement-table) |
| Decoded fog fields and why some are unread | [Corpus findings](../engine/procedural-volumetric-fog.md#corpus-findings) |
| Combustion boundary calibration, aerial LUT and majorant follow-ups | [Follow-up boundary](../engine/procedural-volumetric-fog.md#follow-up-boundary) |
| Fire, smoke, explosions and the fire-light reach | [Fire/Smoke/Explosions Plan](../engine/fire-volumetrics-plan.md) |
| Interior shafts, apertures, converters, candidate cells | [Interior Godrays Status](../engine/interior-godrays-status.md) |
| Cloud shadows, portal sun, sky aerial perspective | [SKYAL](../engine/skyal.md) |
| Climate / weather boundary, base-fog strength, region weather (after Phase 0) | [EXAL](../engine/exal.md) |
| Visibility masks, units, adaptive ray budget | [Physical Lighting Backbone](../engine/physical-lighting-backbone.md) |
| Engine tiers per game | [Game Compatibility](../engine/game-compatibility.md) |
| Path-traced media | [Path Tracing Reference Mode PRD](path-tracing-reference-mode.md) |
| Shadows, contact shadows, sky IBL and GI (M-LIGHT; M55 is out of its scope) | [Reference-Quality Lighting PRD](reference-lighting.md) |
| The world-space radiance cache and traced GI at any distance; a possible later consumer is froxel in-scatter, not promised here | [Radiance Cache and GI Coverage PRD](radiance-cache-gi-coverage.md) |
| Distant-LOD geometry the aerial tail fades | [Distant LOD Completion PRD](distant-lod-completion.md) |
| Weather-driven surface wetness | [Wet-Surface Accumulation PRD](wet-surface-accumulation.md) |
| Sun-path census, placed-beam census, opening evidence | [Interior Shaft Openings](../engine/interior-shaft-openings.md) |
| Gate measurements and rechecks (A6 to A10 evidence) | [M55 lighting gates](../audits/M55_LIGHTING_GATES_2026-11-15.md) |
| Requirement measurement records and decoded-field dispositions | [M55 requirement records](../engine/procedural-volumetric-fog.md#m55-requirement-records), [field disposition](../engine/procedural-volumetric-fog.md#fog-and-god-ray-field-disposition-vlm-hf-009) |
| Live milestone state and published metrics | [ROADMAP.md](../../ROADMAP.md) |

---

## 12. Revision and review log

| Rev | Date | Change | Review |
|---|---|---|---|
| 1 | 2026-11-01 | First draft | — |
| 2 | 2026-11-01 | Review round 1 folded in: per-cell `XCCM` cross-fade and region-record reads corrected from HEAD; authored god-ray records (VLM-HF-010, -011, Q8); FO4 `LGTM` tail; region tie rule, `XCCM`-versus-region order and forced-weather lock (VLM-REG-012 to -014); froxel cutout visibility (VLM-SH-009); non-RT cascade cited as ROADMAP-decided (VLM-NG-006, Q5 withdrawn); Q6 keeps ROADMAP's Frostbite reference; REGN no-fog claim cited; sibling PRDs linked | claude: revise |
| 3 | 2026-11-07 | Owner decisions recorded: Q1–Q4, Q6 and Q8 the recommendation, Q5 closed against VLM-NG-006, **Q7 decided for the exterior haze floor** (new VLM-SH-010, VLM-SH-011). Phase 0 evidence taken the same day on FNV Goodsprings: clear-weather `gpu_extinction` is 0.000349/m, about 4.5 % optical depth over the 128 m froxel range, so the recommendation for Q7 would have left clear-day exterior shafts faint | owner: approved |
| 4 | 2026-11-07 | → ACTIVE: parent #6729 and phase issues #6724–#6728 filed; Phase 2 carries the haze floor (VLM-SH-010, -011) and Phase 3 the interior coverage the goal needs | — |
| 5 | 2026-11-07 | Phase 2 and 3 first slices landed: VLM-SH-001, -002, -010, -011 (the shaft lab, its gate, the haze floor and its measured default) and VLM-INT-005 (nearest-first aperture cap with a once-per-episode log). §3 row 14 corrected: the interior lab gate A10 is red at HEAD and before this work (#6730). Open under #6726: VLM-SH-003, -004, -005, -006, -007, -008, -009 | — |
| 6 | 2026-11-07 | VLM-INT-007 added: the interior shaft dust, an engine choice that makes a proven aperture's sun shaft visible. Found with the new `render.debug volumetric_radiance` (the existing `volumetric_term` is opacity-floored) and the `--godray-lab-marked` control, which shows the marked-aperture path itself works (column 40.63 against 40.63 for an open hole, sealed 0.00). VLM-INT-002 now measurable and met on NellisHangar1 | claude: revise |
| 7 | 2026-11-07 | VLM-SH-003 met: `shaft_lab_golden_frame` pins the exterior shaft lab under the default haze floor (passes unchanged; the solid-wall control differs on 32.6 % of pixels against the 1 % gate). Content measurement redone with exposure settled and a drift control: the floor changes structure (aerial perspective), not brightness; the earlier percentages are withdrawn | — |
| 8 | 2026-11-07 | VLM-INT-006 clarified: the live ratio, not the unit tests, is the measure. The census-versus-engine reconciliation found the loader's `fxlight` early return starving every FNV `FXLightBeam*` converter; fixed, and `Vault11a`, `SLAbandonedShack03INT` and `HooverDamIntPowerPlant01b` now carry passive cones | — |
| 9 | 2026-11-07 | VLM-SH-009 reworked and Phase 0 measured: the first criterion (cutout against opaque texels) passes on an opaque trace because of the haze beyond the panel, so it is replaced by a matched-geometry comparison (cutout card against the same stripes as real holes). The lab now has the three variants; the cutout reads 9.9 % below the holes, so the gate is known red until the trace honours alpha | claude: revise |
| 10 | 2026-11-07 | VLM-SH-009 met: the froxel sun trace honours alpha coverage under open sky (`sunRayBlockedAlphaAware`; material table at binding 32 and the bindless set as the pipeline's second descriptor set). Lab gate: cutout 129.18 against geometry 129.16. Cost on FNV Goodsprings: inject +0.08 ms at noon, +0.15 ms at 07:00 (0.18 to 0.26, 0.19 to 0.35); finished frames identical (no cutout casters in view). Interiors keep the binary trace | claude: revise |
| 11 | 2026-11-07 | VLM-SH-005 measured: the lab shaft passes the 0.05 bar out to between 90 and 110 m (0.071 at 90 m, 0.031 at 110 m) and vanishes at the 128 m far plane; the lab takes `--shaft-lab-distance <m>` for the sweep. Cloud-shadow sampling (VLM-SH-004) stays on the camera-column value per Q3 | claude: revise |
| 12 | 2026-11-07 | VLM-SH-007 sequence prepared for the owner, not judged: `byroredux --shaft-lab --fly --window-size 1280x720 --upscaler taa --bench-mode renderer-static --bench-camera static --bench-frames 180 --bench-capture-every 15 --bench-capture-dir <dir>` writes 12 frames. Over the wall body (rows 335-520, columns 375-905) the finished frame's mean absolute change from the previous captured frame is 0.8 to 2.5 levels of 255, the per-pixel temporal std over frames 30 to 165 averages 1.0 (max 36.8, at slat edges). The in-scatter term alone is bit-identical frame to frame under `renderer-stepped` (noise 0.000000, `exterior-shafts.sh`) | claude: revise |
| 13 | 2026-11-07 | VLM-INT-006 FNV coverage measured on real meshes: 22 of 24 listed beam models convert (about 99 % of placements), all but one population are Show-Sky-off fixture beams beside a local light, and the converters were 0 % live until the `fxlight` loader fix. `2CCampGolfResort`, the busiest cell, runs 104 volumes at 0.68 ms inject. FO3, Oblivion, Skyrim, FO4 and Starfield remain unsurveyed | claude: revise |
| 14 | 2026-11-07 | VLM-SH-008 recorded: inject and integrate separately on the five exterior fixtures at noon and 07:00 (inject 0.30 to 0.77 ms, integrate 0.02 ms), with the alpha-aware trace's share (+0.11 to +0.34 ms at 07:00) from a same-binary `BYRO_SUN_ALPHA=0` A/B; table in the fog design doc. VLM-SH-006 contrast across a named occluder is not recorded for these default-spawn poses | claude: revise |
| 15 | 2026-11-07 | Candidate engine choice for the owner, built behind `BYRO_SUN_DUST` and off by default: an open-sky sun-term-only dust, the exterior counterpart of VLM-INT-007. At 2.0 per metre it gave a real-content shaft on one pose (Oblivion canopy, 07:00) without the frame wash of a stronger extinction floor, but more poses and hours show it is not a usable default: 17:30 and second-grid captures change the frame by 10 to 72 levels, and even 0.25 per metre changes four of the strongest cases by 4 to 32 levels (see the fog design doc). Not a decided Q7 value: it is an artistic scattering strength with no matching extinction, one pose per title. Elevation shaping since added (`1 - smoothstep(0.2, 0.7, sun_y)`): across the five fixtures at 2.0 every noon frame is unchanged and the 07:00 shafts remain. Adopting it still needs the owner's choice of value and shaping edges, then a VLM-HF-008 entry | claude: revise |
| 16 | 2026-11-07 | Phase 0 census landed (#6724): `region_weather_census` and `fog_godray_census`. VLM-REG-012 and -013 moot on Oblivion / FO3 / FNV; VLM-REG-002 not moot (Oblivion 527 equal-Priority cells, FNV 8, FO4 11) and keeps an in-game observation open; VLM-REG-008 revised to the polygon test (`XCLR` is stale in both directions); interior `XCCM`, `VOLI` / `GDRY` / height-fog and per-title placed-beam censuses recorded (the beam denominators for every official master and DLC: [interior-shaft-openings](../engine/interior-shaft-openings.md#placed-beam-census-every-title-and-official-dlc-vlm-int-006-denominators-measured-2026-11-07)) (REG-009, HF-003, -010, -011; EXAL §3.2; fog design corpus findings). Open: HF-001 curve form, HF-003 semantics (matched captures), the REG-002 / replace-vs-add observation, live converter coverage for Oblivion, FO4 and Starfield beams, A6 / A8 baselines | — |
| 17 | 2026-11-07 | A6 baseline captured (#6724): `docs/smoke-tests/fog-grid-seam.sh`. VLM-HF-007 fails at HEAD on both fixtures (distant regions move 4.2 to 6.0 levels against a repeat noise of at most 0.004 when the grid reach goes 128 m to 512 m; FNV hills left, Skyrim forest and both whole frames stay under 1). A8's per-pass milliseconds were already recorded in revision 14; its contrast across a named occluder (VLM-SH-006) is not. Found while capturing: on the FNV pose `--bench-mode renderer-stepped --bench-camera static` renders the 3D scene rolled 180 degrees (HUD upright; `system-live` is upright; the Skyrim pose is upright in both), so the script rotates only the FNV frames back | — |
| 18 | 2026-11-07 | VLM-HF-001 settled by disassembly (#6724): FNV's `shaderpackage010.sdp` fog term is `fog = saturate((d - near) / (far - near)) ^ power` in the vertex shader (121 identical sequences), with `d` the clip-space xyz length; `scripts/sdp-fog-term.py` reproduces it. VLM-HF-002 holds by construction (power 1 is the linear ramp). Open: the distance metric as an engine choice (HF-008), and the 34 `pow` pixel shaders | — |
| 19 | 2026-11-07 | Phase 0 closed out (#6724): the census, the two design sections and the baselines are checked in; the verify items still open are filed (#6771 to #6775) and the Phase 0 paragraph of §9 carries the status. Revision 13's "FO3 unsurveyed" is superseded: FO3 was measured through the shared `GameKind` (interior-shaft-openings), and the placed-beam denominators now cover every official master and DLC. Phase 1 inherits two decisions the census forces: the polygon test for region membership (VLM-REG-008) and a fog distance metric (the shipped shader uses the clip-space xyz length, not view distance) to record under VLM-HF-008 | — |
| 20 | 2026-11-08 | Phase 1 landed (#6725): region weather (VLM-REG-001 to -014: `resolve_cell_weather`, `apply_cell_weather`, interior sky-from-region, `env.health` `weather.source=`; live on FNV Goodsprings / Black Mountain and Skyrim Jorrvaskr), the authored fog power in the ramp fit (HF-001, -002), the FO4 / FO76 height-fog tail and one authored-fog translation (HF-004 to -006), and the `VOLI` / `GDRY` decode (HF-010, -011). New finding: Starfield's `VOLI` is a 1,832-byte reflection blob, not Skyrim's layout. Effect to review: with the authored power in the fit, clear-weather exterior extinction rises about 4.6x (FNV Goodsprings noon 0.000582 -> 0.002704 /m, Skyrim Whiterun 0.000583 -> 0.003347 /m), above the exterior haze floor (VLM-SH-010), which the floor's measured default was chosen against (filed for owner review as #6776) | — |
| 21 | 2026-11-08 | Phase 1 region-weather coverage published (A2): the resolver, run over every exterior cell of each master, takes a region's weather for Oblivion 8,476 of the 8,533 cells a Weather-bearing region polygon covers, FO3 3,068 of 3,068, FNV 1,595 of 1,595, Skyrim 7,756 of 7,760, FO4 3,911 of 3,920; the shortfall is read off the resolver's own output: Oblivion's `ms14world` and FO4's `diamondcity` regions author a Weather section with no rows (the cells keep the climate's weather; one Oblivion cell resolves to no weather at all), and Skyrim's four are Tamriel cells such as (-13, 26) where two Override regions share Priority 50 and no lower tier exists, so the CK tie rule leaves neither to apply (VLM-REG-012) | — |
| 22 | 2026-11-08 | A8 content measurement (#6773): `exterior-shafts-content.sh` records the in-scatter radiance at 12:00 / 07:00 / 17:30 on the five fixtures (fog design table); VLM-SH-006's occluder contrast is not measurable at the default poses (depth confound) and is restated as a depth-matched-pose need | — |
| 23 | 2026-11-08 | VLM-INT-006 live converter coverage for every title (#6774): FO4 ~100 % (DBTechHighSchool01: 83 placements, 238 volumes), Oblivion 92.9 % (the #6731 gate widened to include it; WarehouseCaveGeneric 52 placements, 66 volumes), Skyrim 0 of 1, Starfield 0 of 1; `baked_beam_converter_coverage` generalises the FNV-only test | — |
| 24 | 2026-11-08 | Phase 4 landed (#6728), measured: VLM-HF-007 holds within a 2.5-level tolerance (the tail now shares the grid's mean density factor and clamped height profile; A6 is a gate in `fog-grid-seam.sh`), VLM-AP-002 shipped with its source pin, and every exterior surface fades through `sky_air_terms` toward the clear sky (VLM-AP-001's fade). Not measured: VLM-AP-001's monotonic ridge sweep (needs a distant-LOD fixture) and a Q4 volume (not built; Q4 decided the analytic tail). Look change to review: distant terrain now reads as layered aerial perspective rather than a single blue wash on the Skyrim pose | — |
| 25 | 2026-11-08 | A9 interior day / night measured on real cells (#6727, VLM-INT-001 to -003): `interior-shafts-content.sh` (free camera, paused clock, fixed exposure, in-scatter view, noon / midnight / noon with the repeat as the noise floor). Pass count per game: FNV 2 of 4, FO3 0 of 1, Skyrim 1 of 2, Oblivion 1 of 2, FO4 2 of 2, Starfield 0 of 1. Only `NellisHangar1` and `ConcordMuseum01` show a sun-driven shaft above the noise; the four sealed controls hold. The failures are mostly fixture-beam cones with no sun path (HELIOS, REPCONN, Tenpenny, `WarehouseCaveGeneric`), so the list the handoff proposed needs narrowing to cells whose census shows a sun path; Skyrim `AbandonedShackInterior` (Show Sky on, sun 0.51, six passive volumes, indoor sun as `LIGH`) and Starfield (no medium) are engine gaps. VLM-INT-004 (door transition) is not run; VLM-INT-001's outdoor-border geometry evidence is not produced. Phase 3's exit (every listed cell passing) is not met | — |
| 26 | 2026-11-09 | Sun-path census (#6727, VLM-INT-001) and the A9 list narrowed by it: `interior_sun_path_census` runs the converter chain over every interior base model of FNV, FO3, Oblivion, Skyrim, FO4 and Starfield. Only nine interiors can carry a sun-driven shaft (FNV: three Nellis hangars with `SkyAperture` planes; FO4: six Show Sky cells with `LightShaft`); FO3, Skyrim and Starfield have none, Oblivion's four `LightShaft` cells are test and cave cells with Show Sky off. On the census list A9 measures 9 of 9 `shaft` cells positive, and 12 of 12 controls clean on their last run (two controls showed a marginal single-run false positive near flickering lights, one a harness error; none repeated); the five `LightShaft` cells with Show Sky off and no marked aperture show no change. Open: VLM-INT-004, the outdoor-border geometry evidence, and the gap (Skyrim `AbandonedShackInterior`: Show Sky, sunlight `LIGH`, no medium; 205 Skyrim, 58 Oblivion and 29 FO4 interiors like it), which is new converter work. The census list is evidence for the rule over ten cells, not proof | — |
| 27 | 2026-11-09 | VLM-INT-004 first measurement (#6727): `interior-shafts-content.sh` gains `BYRO_INTERIOR_ROUTE=door` (out through the cell's exit door, back in through the exterior door, then the same day / night pass). Of the nine census cells seven pass through the door (`NellisHangar1`, `NellisHangar2`, FO4 `ConcordMuseum01`, `zInstituteRotunda`, `UniversityPoint01`, `DBTechHighSchool01`, and `TrinityTower01` narrowly: 0.09 % on one run, 0.13 % on the repeat, floor 0.1 %); two are not resolved because the route cannot start (`NellisHangar1b`: the door at its exterior arrival led to `NellisHangar1` on one run and no door was in reach on the next; `CambridgePD01`: no door in reach at spawn). Phase 3's exit (every listed cell passing on both routes) is not met; the gap, the outdoor-border geometry evidence and the pass-count publication stay open | — |
| 28 | 2026-11-10 | VLM-INT-004 door route completed (#6727): the way back in is now chosen by destination (`door.list`, a read-only console command) instead of by the camera ray, which resolved the two cells the first measurement could not start (`NellisHangar1b`: its exterior door stands 112 units from Hangar 1's; `CambridgePD01` passes through its door). Eight of nine census cells pass through a door; `TrinityTower01` has no door route (both exit doors arrive inside the tower beside an elevator lift panel) and its earlier door result is withdrawn. Open: a door-route interior of `CambridgePD01` carries 2,578 named entities and 30 fog volumes against 7,499 and 37 on a direct boot (actors and part of the placed objects missing), with the shaft that reads 44 % direct reading 0 to 7 % through the door; whether that is a revisit effect or a transition-path defect is not yet known. FO4 door runs are flaky in time (one run found no door to `UniversityPoint01` in five minutes). The gap and the outdoor-border geometry evidence stay open | — |
| 29 | 2026-11-16 | Cambridge discrepancy investigated and corrected in the working tree: the first interior reference pass ran before the load order's authored enable-parent table was installed; re-entry had that table. Staging it before references and restoring the prior table on cancellation gives 2,578 named entities and the same 30 volume identities on direct boot and door return. Corrected Cambridge A9 passes direct (18.48% of the best sampled frame) and door (1.81%); those are different poses, not a brightness comparison. Corrected A9 passes all three FNV Nellis hangars on both direct and door routes; the FO4 ConcordMuseum01, DBTechHighSchool01, zInstituteRotunda and UniversityPoint01 door batch passes 4/4. Evidence and per-run noise are in `docs/audits/M55_LIGHTING_GATES_2026-11-15.md`. Other cells and routes, the aperture geometry evidence and the ridge sweep remain open | — |
| 30 | 2026-11-18 | On release `9bbc76bc88a1`, the interior lab, exterior contrast and cutout checks, and both fog-grid seam fixtures pass on the RTX 4070 Ti. The owner accepted the pinned exterior frame sequence (VLM-SH-007). The exterior golden was refreshed after its drift was attributed to the intentional reversed-Z depth and TAA silhouette changes; the rerun passes. TrinityTower01's initial four direct-entry A9 poses fail, with best region 0.0335% against 0.1%. A diagnostic of all 12 shaft volumes finds a passing pose at 0.616%. The interior harness now measures the remaining shaft or aperture volumes when the first four miss the existing threshold; the updated Trinity direct run passes at 0.128%. Concord Museum, DB Technical High School, the Institute rotunda, University Point and Cambridge also pass direct-entry A9 on the current build, giving FO4 6/6 with Trinity. All three FNV Nellis hangars also pass direct entry and door return on the current build (3/3 each), as do all six FO4 cells (6/6); Trinity Tower exited to Commonwealth (0,-6) and returned through its matching door. A selection with only unavailable door routes reports skip. The exterior content harness isolates settings, checks capture size, reports incomplete five-fixture runs as skipped, and accepts a pinned pose for one fixture. Evidence and limits: [M55 measurements](../audits/M55_LIGHTING_GATES_2026-11-15.md#current-build-recheck-2026-11-18). Phase exits remain open. | — |
| 31 | 2026-11-19 | VLM-INT-005 corrected: the overflow warning was keyed by the dropped count rather than cell identity, so equal overflows in adjacent cells could suppress a warning and count changes could repeat it. The renderer now keys its once-per-cell latch to the loaded interior root; selection still keeps the nearest apertures. A sealed-control rerun is in progress on a dirty release based on `549c2dd3b`: NCR Prison Block B failed one pose, while five other controls passed. Repeatability and cause remain open; [measurements](../audits/M55_LIGHTING_GATES_2026-11-15.md#current-build-sealed-controls-2026-11-19). Exterior contrast and the ridge sweep remain unverified. | — |
| 32 | 2026-11-19 | The sealed-control batch finished 11/12, with NCR Prison Block B failing. Its failing view includes a moving NPC and changed surface depths; the change persisted with the froxel sun disabled. An opt-in held-session mode pauses world systems while debug commands and rendering continue. Under it, all four NCR poses pass, nine sampled depths agree across noon/midnight at the failing target, and a Nellis Hangar 1 positive control still shows a day/night shaft. These are sampled evidence, not a synchronized per-pixel depth mask. The opening geometry inventory, exterior contrast and floor comparison, original-engine weather semantics, and ridge sweep remain open; [measurements](../audits/M55_LIGHTING_GATES_2026-11-15.md#current-build-sealed-controls-2026-11-19). | — |
| 33 | 2026-11-19 | The FNV ridge investigation found that an exterior camera more than 4,096 units above terrain could fall back to its own height for the height-fog reference, creating a large change between nearby views. The exterior ground query now reaches the camera far plane; interiors keep their prior limit. On a clear-sky diagnostic pair the corrected terrain references reduce ridge-to-sky contrast from 0.566749 to 0.481416 as distance increases. The FNV and Skyrim fog-grid seam gate passes after the change. This is not the full VLM-AP-001 sweep: the vanilla-weather band, Skyrim sweep, opening inventory and exterior named-occluder comparisons remain open. [Measurements and limits](../audits/M55_LIGHTING_GATES_2026-11-15.md#fnv-ridge-sweep-investigation-2026-11-19). | — |
| 34 | 2026-11-19 | Review round 2 folded in: §3 inventory re-measured at HEAD and frozen to symbols, stale Today sentences and line references removed, REG-013 and HF-003 and HF-007 and SH-005 restated, tests named for REG-002, -005, -007, -008, -009, -011, -013, document map and Related rows brought current, §6 deviations 7 to 9 added and uncited mod claims turned into a Phase 0: verify item, §8 coverage denominator fixed, VLM-SH-012 added, header layout fixed. Owner decisions recorded: Q9 (merge rule), Q10 (shaft range), Q11 (seam tolerance); the haze floor default stays open behind a re-measure (VLM-SH-011, #6776) | claude: revise |
| 35 | 2026-11-19 | Q12 haze-floor re-measure recorded (VLM-SH-011, #6776): authored extinction against the floor at thirteen hours on five fixtures, and floor-off against shipped frames on Oblivion, FNV and FO3; the default is still the owner's to decide | claude: revise |
| 36 | 2026-11-19 | Q12 decided by the owner: the exterior haze floor and its default stand (VLM-SH-010, -011); VLM-SH-011's noon tolerance is the measured change; #6776 is answered | — |
| 37 | 2026-11-19 | Scope table cross-links the [Radiance Cache and GI Coverage PRD](radiance-cache-gi-coverage.md): the world-space radiance cache is owned there, and froxel in-scatter querying it is a possible later consumer, not a requirement of M55. No requirement changed. | — |
| 38 | 2026-11-26 | Review round 3 (20 findings) folded in. Corrected claims: cross-fade path, fog fit and `VOLI` state, EXAL §3.2, parity reference, §3 inventory (re-checked 2026-11-26, rows 23–25 added). New: VLM-INT-008 (the shipped aperture dust floor), §8.1 parity checklist, CK load-order verify item, §6 rows 10–13, A11, A12. Reworded: VLM-SH-002 and -005 (the script's lab metric and bars), VLM-SH-004 (matches Q3), VLM-INT-002 and -003 (the harness's pass rule), VLM-HF-005, A7, A9 (one-commit run, frozen-capture rule), Q8; Q6 wording corrected. Open items marked on VLM-HF-005, -008, -009, VLM-SH-005, -011 and the INT dust lines. Measurement logs moved to the fog design. The owner accepted the review's five recommendations on 2026-11-26; **approval of the revised text is pending** for VLM-INT-007 (added at rev 6), VLM-SH-012 (rev 34), VLM-INT-008, the rewording listed here and Q8. Tracking repairs (#6728, #6776, unfiled verify items) are not done in this revision | claude: revise |
| 39 | 2026-11-26 | Owner approved revision 38, covering VLM-INT-007 (added at rev 6), VLM-SH-012 (rev 34), VLM-INT-008, the rewording listed in rev 38 (with A9's one-commit and frozen-capture rules and §7.1's FO76 statement) and the Q8 amendment | owner: approved |
| 40 | 2026-11-26 | Tracking repairs after approval: #6728 reopened (its exit is unmet); VLM-SH-011's contrast clause added to #6773; verify items filed as #7425 (CK load-order rule), #7426 (`XCCM` against regions), #7427 (mods made redundant) and #7428 (fog shader roles). #6776 stays open: rev 36's "answered" covered the haze floor default only, and its power-term verdict and `BYRO_SUN_DUST` re-measure are not recorded. Corrected VLM-HF-001's verify method, which said Pow captures alone would settle all three roles. No requirement or promise changed | — |
| 41 | 2026-11-26 | `env.health` now prints the cell-climate-over-region order and both interior dust values (closes the open notes on VLM-HF-008, VLM-INT-007 and -008), with the frame builder recording the aperture-floor decision. A lock-order inversion in the same command is fixed. `exterior-shafts.sh` runs VLM-SH-005's 90 m case, which passes; §2 gains the 90 m crop, the same wall area projected into that camera, because the 55 m crop reads sky and open haze there. VLM-INT-007 now records that Show Sky interiors get no shaft dust. No requirement or promise changed | — |
| 42 | 2026-11-26 | Owner decision Q13: Show Sky interiors get no shaft dust, and the shipped behaviour stands. VLM-INT-007 reworded to apply only in interiors closed to the sky and to name Show Sky interiors as open sky; the VLM-SH-010 cross-reference, §3 row 24 and §6 row 9 follow. No code change. The reworded text awaits the owner's approval | claude: revise |
| 43 | 2026-11-26 | Owner approved revision 42: VLM-INT-007 as reworded, with Q13 | owner: approved |
| 44 | 2026-11-27 | Owner decision Q14: content shaft contrast compares the same pixels with the froxel sun shadow on and off over a region fixed per pose, and a shaft is required at low sun only. §2, VLM-SH-006, -011, -012, A8 and the §8 metric follow. Two consequences are part of the new wording: the capture view is `volumetric_radiance`, not `composite_term`, whose sky and surface light would dilute the share; and VLM-SH-002's rule still has no content pass bar. Candidate poses for all five fixtures are recorded in the fog design; none is named or checked in. No code change. The reworded text awaits the owner's approval | claude: revise |
| 45 | 2026-11-27 | Owner approved revision 44: Q14, with its two stated consequences, and the reworded §2, VLM-SH-006, -011, -012, A8 and §8 metric | owner: approved |
| 46 | 2026-11-27 | Owner decisions: all five scouted poses named for VLM-SH-012, Oblivion's as temporary, and Q15, the content pass bar. §2 gains the content contrast rule; VLM-SH-011 and A8 require it; VLM-SH-011's open note and VLM-SH-012 follow. The poses are not yet in the content script, so both requirements stay open. No code change. The reworded text awaits the owner's approval | claude: revise |
| 47 | 2026-11-27 | Owner approved revision 46: the five named poses, Q15, and the reworded §2, VLM-SH-011, VLM-SH-012 and A8, including that A8 requires the content contrast rule | owner: approved |
| 48 | 2026-11-27 | `exterior-shafts-content.sh` now holds the five VLM-SH-012 poses, computes the shaft contrast and fails when a pose misses the content contrast rule; all five passed. Status notes follow: VLM-SH-006 and -012 met, VLM-SH-011 still open for its floor-off captures and its luminance change outside a shaft; §2 and §3 row 2 follow. No requirement or promise changed | — |
| 49 | 2026-11-27 | Haze-floor-off run at the five VLM-SH-012 poses recorded. All five meet the content contrast rule with the floor off as well as at the shipped default. Where the floor clearly acts (FNV 07:00, Oblivion) contrast falls slightly while the light the shadow removes rises. VLM-SH-011 stays open for the owner's review of the noon change; §3 row 2 follows. No requirement or promise changed | — |
| 50 | 2026-11-27 | Owner accepted the haze floor's noon change at the five VLM-SH-012 poses, from the revision 49 record, and directed that VLM-SH-011 be marked met. §3 rows 2 and 23 follow. No requirement or promise changed | — |
| 51 | 2026-11-27 | Tracking: the Oblivion re-measure owed under VLM-SH-012 is filed as #7429, and its note links it. #6773 was closed the same day. No requirement or promise changed | — |
| 52 | 2026-11-29 | Owner ratified the shipped Skyrim region-weather precedence across plugins (#7425, Q16). VLM-REG-001, VLM-REG-012 and EXAL §3.2 record the decision | — |
| 53 | 2026-11-29 | VLM-REG-013 surveyed the merged official Oblivion, Fallout 3 and New Vegas add-on load orders (#7426). A3 passed the Skyrim and New Vegas live weather crossings. A7 contrast and cutouts passed, and the golden passed after a refresh for the shipped specular changes. A12 pins Starfield's interior height range from the plugin to the fog medium (VLM-HF-005) | — |
| 54 | 2026-11-29 | Owner kept TestCave01 and WarehouseCaveGeneric as direct-only A9 controls (Q17). The harness reports their door rows as inapplicable and picks exits by exterior destination | — |
| 55 | 2026-11-29 | Published the full A9 matrix on clean build 090381767. All scored rows passed after the frozen NCR direct check with the paired Nellis positive and the live Trinity door repeat. The Skyrim gap remained open on both routes | — |
| 56 | 2026-11-29 | A10 interior godray lab passed on the same clean release binary as A9 (090381767) | — |
| 57 | 2026-11-29 | Recorded shell intersections for 96 marked Nellis apertures and live converted-REFR ratios for base-game fixtures in all six titles. Exterior registration, other A9 geometry and full base/DLC coverage remain open | — |
| 58 | 2026-11-29 | Traced the Nellis noon response to the marked-aperture exception and verified it with a shader A/B. Probed all ten Concord Museum shaft boxes against the live scene. Nine align with the modeled pane. Exterior alignment and the remaining opening geometry stay open | — |
| 59 | 2026-11-29 | Located the boarded window for Concord shaft `000308EF` and verified clear slits from inside. Tracing the previously clear noon rays farther back encountered room geometry. Exterior alignment remains open | — |
| 60 | 2026-11-29 | Identified the exterior counterparts of Concord's two balcony panes and measured opaque backing on the live Commonwealth facade. Rigid alignment and the boarded window's exterior correspondence remain open | — |
| 61 | 2026-11-29 | Traced six Cambridge shafts to three interior panes, with clear paths from 160 BU back along each shaft. The door-based projections found no corresponding exterior pane | — |
| 62 | 2026-11-29 | Traced the four University Point shafts to boarded windows with opaque backing. The noon readback and a sun-off A/B identified the Show Sky contribution at the passing pose. The twelve door-based projections found no exterior match | — |
| 63 | 2026-12-05 | Review round 4 (13 findings) folded in. Corrected: §2 *Sky aperture* and VLM-INT-007 (the marked plane is accepted, not proven, and bypasses geometry beyond it), VLM-HF-011's `LightData::god_rays_near_clip`, §3's check date. Owner decisions: Q18 (an A9 pass counts whatever its visibility path, the alternative to the recommendation; VLM-INT-002 and new §6 row 14 follow) and Q19 (VLM-HF-001's curve form is an engine choice beside the GECK's documented direction; §6 row 10 follows). New: VLM-INT-001's pass rule and status table, Phase 2 and Phase 3 status paragraphs, VLM-INT-001 and -006 added to Phase 3's exit. A11 states that no fixture exists. The status line, VLM-INT-001's narrative and VLM-HF-010's census numbers now link to their records, VLM-SH-011's noon changes are a table, and VLM-REG-006 cites its GECK page. The reworded text awaits the owner's approval | claude: revise |
| 64 | 2026-12-05 | Owner approved revision 63: the review round 4 corrections, Q18, Q19, and the reworded §2, §6 rows 10 and 14, VLM-HF-001, VLM-INT-001, -002 and -007, A11 and the §9 Phase 2 and 3 status and Phase 3 exit | owner: approved |
| 65 | 2026-12-05 | Closed VLM-HF-001's open note, which follows from Q19: `env.health` prints `fog_curve=ramp-pow` beside `fog_distance=view-space` (test `engine_choices_name_the_fog_curve_and_its_distance`), and EXAL §3.3 now records the curve form and the distance metric from the GECK page, not from the disassembly. VLM-HF-008's key list follows. No requirement or promise changed | — |
| 66 | 2026-12-05 | Phase 2 re-run at `77c60ea66` (#6726): A7 passed. A8 fails on the Oblivion view, whose occluder was the tree placeholder's leaf sheet that `50abc1c22` replaced; the other four pass. VLM-SH-012's note and the Phase 2 status follow, and shaft contrast and range are published in the ROADMAP M55 row. No requirement or promise changed | — |
| 67 | 2026-12-08 | §6 verify item closed (#7427): the LOOT masterlists for the six games give no mod that a departure makes redundant, and Nexus listings could not be fetched, so no mod is named and the *Becomes redundant* cells stay as they were. The note under the table records the search. No requirement or promise changed | — |
| 68 | 2026-12-08 | Owner decided Q20: a region's Weather section replaces the climate's list (engine choice, `env.health` `region_table=replaces-climate-list`). #6772 closed on Q9 and Q20; §5.1, VLM-REG-002, VLM-HF-008, §6 row 8 and EXAL §3.2 follow. No behaviour changed | — |
| 69 | 2026-12-14 | Phase 2 re-run at `c71d3d0d6` (#6726) with the Oblivion view the owner named on 2026-12-13: A8 passes all five views; A7's golden frame has a new, owner-approved reference for the reshaped clouds; inject and integrate are published against the Phase 0 baseline. VLM-SH-012's note, the Phase 2 status and the ROADMAP M55 row follow. No requirement or promise changed | — |
| 70 | 2026-12-16 | #6727: A9 re-measured on the Nellis hangars at HEAD. They no longer pass (the marked planes were removed on 2026-12-08); the cause is the pose rule and live light drift, not an absent shaft (frozen, Hangar 1 reads 3.5, 2.5 and 14.8 % on three poses). VLM-INT-001's Nellis row and the Phase 3 status follow. A10 passes at HEAD. No requirement or promise changed; the ROADMAP M55 row gains a note | — |
| 71 | 2026-12-16 | Owner decided Q21 (#6727): a daylight-backdrop cell, the three Nellis hangars, is measured on the direct route with the world frozen, from poses the script searches for, and its door row is inapplicable. `interior-shafts-content.sh` does that (`BACKDROP`, `screen_poses`) and all three hangars pass (6.40, 1.86 and 99.56 %; the Hangar 2 best pose faces the baked sky and its inward pose reads 58.0 %). VLM-INT-002, VLM-INT-004 and A9's freeze rule are reworded for it; the reworded text awaits the owner's approval. The Phase 3 status follows | claude: revise |
| 72 | 2026-12-24 | Owner approved revision 71: the VLM-INT-002, VLM-INT-004 and A9 freeze-rule wording that Q21 needs. The Phase 3 status and §10 Q21 follow. No requirement or promise changed | owner: approved |
| 73 | 2026-12-24 | #6727: VLM-INT-001 met. The last three FO4 cells are inventoried (94 volumes); the Institute rotunda has an exterior counterpart, DB Technical High School and Trinity Tower read none found. The probe is authored placements and CPU rays, with a displaced-point null control. The VLM-INT-001 table and the Phase 3 status follow. No requirement or promise changed | — |
| 74 | 2026-12-24 | #6727: A9 re-run on one commit since Q21 (`b36be2a8c`, copied binaries, FNV from the vanilla view). Direct route 20 of 21 scored rows, door route 16 of 16, A10 passes. The Skyrim sealed control `HillgrundsTomb01` fails on the direct route twice (0.19 %, 0.24 %) and passes through the door. Phase 3 status follows; no requirement or promise changed | — |
| 75 | 2026-12-24 | #6727: the `HillgrundsTomb01` band is traced. It is the repeat noise of the cell's 42 flame and warp fog volumes: moving them away makes the frame repeatable and the reading 0.0000 %, and the p99 noise estimate does not bound a tail under 1 % of the frame. Whether the flames also carry a small day-night response is unsettled. A coherent-blob count is tested on the matrix frames as a candidate gate; nothing is changed. The Phase 3 status follows; no requirement or promise changed | — |
| 76 | 2026-12-24 | #6727: the coherent-blob count is built as an opt-in gate in the A9 script (`BYRO_INTERIOR_GATE=blob`, `2192ae8df`); the default gate and every existing verdict are unchanged. Four direct runs of `HillgrundsTomb01`: the pixel count reads 0.195 %, 0.239 %, 0.042 % and 0.213 % (three fail the 0.1 % floor), the largest blob 0.031 %, 0.038 %, 0.008 % and 0.0496 % (all pass a 0.05 % floor, the last by 0.8 %). `TrinityTower01` direct: one pose reproduces across the matrix and a live run (blob 0.117 % and 0.123 %); the matrix's best pose by pixel count did not reproduce. Which gate and floor to use is open. The Phase 3 status follows; no requirement or promise changed | — |
| 77 | 2026-12-25 | Owner decided the A9 gate (#6727): the largest coherent blob at 0.08 % of the frame replaces the pixel count at 0.1 %. VLM-INT-002 and -003 are reworded for it and `interior-shafts-content.sh` defaults to it; the reworded text awaits the owner's approval. The `b36be2a8c` captures replayed through it score 21 of 21 direct and 16 of 16 door rows. The Phase 3 status follows | — |
| 78 | 2026-12-25 | #6727: VLM-INT-006 published: full base and DLC live converter coverage for all six titles. The VLM-INT-006 note and the Phase 3 status follow. No requirement or promise changed | — |
| 79 | 2026-12-27 | #6776: the `BYRO_SUN_DUST` candidate re-measured against the powered baseline ([fog design](../engine/procedural-volumetric-fog.md#exterior-shafts-and-the-haze-floor-2026-11-07-6726)); revision 15's finding stands and the term stays off. Power-on / off captures taken for the owner's keep, scale or revert verdict, which stays open. No requirement or promise changed | — |
| 80 | 2026-12-30 | Owner approved revision 77’s wording for VLM-INT-002 and -003, including the 0.08% coherent-region gate | owner: approved |
| 81 | 2026-12-30 | #6727 fresh A9 and A10 measurements on b12ca1d1d and Phase 3 exit after repeats. No requirement changed | — |
| 82 | 2026-12-30 | #7429 records preview contrast, foreground depth and a candidate region. No change to the approved fixture or requirement | — |
| 83 | 2026-12-30 | #7429 owner selected the replacement Oblivion region. Fresh A8 measurements pass in both tree modes. The default replacement check remains pending | — |
| 84 | 2026-12-30 | #6728 and #6729: A6 passes. A11 passes on Skyrim SE along a fixed sightline and fails in New Vegas. Published the modern-parity score. Phase 4 remains open | — |
