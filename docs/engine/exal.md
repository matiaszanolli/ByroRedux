# EXAL — Exterior Abstraction Layer

**EXAL** (Exterior Abstraction Layer; pronounced "EX-al") is the canonical
translation tier for **outdoors rendering** — the worldspace environment that
sits behind the open world: terrain, sky, sun, weather, water, and distant LOD.
It is the sibling of [`nifal.md`](nifal.md): where NIFAL translates per-game
**NIF geometry/material** data into one canonical representation, EXAL translates
per-game **ESM environment** data (WRLD / CLMT / WTHR / LAND / WATR / CELL
lighting) into one canonical representation the renderer consumes identically for
every game.

"Abstraction" is the brand; the mechanism is **canonical translation** (per-game
`Imported*` → one resolved, game-agnostic representation). The verbs stay
`translate` / `canonical` / `resolve`; **EXAL** names the layer as a whole.

**Status**: ACTIVE. Environment translation and distant LOD are implemented;
foreground-first loading plus deadline-bounded cell application began
2026-07-27 (§5.6 / §7).

**Goal**: every supported engine version (Oblivion / FO3 / FNV / Skyrim LE/SE /
FO4 / FO76 / Starfield) translates its native, per-game exterior data into **one
canonical, fully-resolved representation** through a single explicit `translate()`
boundary per category. The renderer (sky pass, terrain pass, water pass, the sun
directional light, the LOD ring) consumes the canonical representation
**identically for every game** — no per-game branches downstream, no `Option`
"resolve-it-later" fallbacks, no render-time heuristics.

This is the same doctrine NIFAL formalises (never per-game branches in the shader; translate at the parser→Material boundary — see [`architecture.md`](architecture.md) §7; the GameVariant pattern in [`per-game-translation-survey.md`](per-game-translation-survey.md)), now applied to the outdoors pipeline.

---

## 1. The three-tier model

```
                 parse                       translate()                   consume
  ESM records ───────────▶  Imported*  ───────────────────▶  Canonical  ─────────────▶  renderer
  (WRLD/CLMT/WTHR/         (raw, per-game          (one site per         (resolved,       (sky / terrain /
   LAND/WATR/CELL)          record structs:         category: folds       game-agnostic    water passes,
                            WorldspaceRecord,        in every per-game     resources +      sun light,
                            ClimateRecord,           quirk)                components)      LOD ring)
                            WeatherRecord, …)
```

| Tier | What it is | Where it lives | Rule |
|---|---|---|---|
| **Raw / `Imported*`** | A faithful, per-game decode of the ESM wire format. May carry `Option`s, per-game quirk fields (Oblivion has no DNAM; Skyrim adds DALC). **This tier is allowed to be messy** — it mirrors the file. | `crates/plugin/src/esm/` (`WorldspaceRecord`, `ClimateRecord`, `WeatherRecord`, WATR/LAND/XCLL parses) | Decode only; never the engine's source of truth. |
| **`translate()` boundary** | The single function per category that resolves a raw `Imported*` into the canonical tier. Folds in every per-game quirk so the output is one convention. | One module: `byroredux/src/env_translate/` (mirrors `material_translate/`; created step 1, split per concern into `lod` / `climate` / `water` / `sky_weather` / `fallback` by #5584). | Exactly **one** site per category. No duplicate construction sites. |
| **Canonical** | The resolved, game-agnostic resource/component the renderer consumes. No `Option` "resolve-later" fields; every per-game decision already made. | ECS resources/components in `byroredux/src/components.rs` + `crates/core`. | The single source of truth. |

### The canonical-type rule (inherited from NIFAL)

> **Where an ECS resource/component already serves the game-agnostic,
> renderer-facing role, that resource IS the canonical type.** Introduce a *new*
> canonical type only where none exists.

The renderer already reads canonical exterior resources today — `CellLightingRes`,
`SkyParamsRes`, `WeatherDataRes`, `CloudSimState`, `WeatherTransitionRes`,
`WaterMaterial`/`WaterFlow`/`WaterKind`. EXAL does **not** fabricate a parallel
`CanonicalSky` struct that these copy from. It reaches the canonical tier by
(a) making one `translate()` site the sole producer of each resource, and
(b) removing residual per-game leaks (scattered `if game == Oblivion`, hardcoded
fallbacks, and the render-time heuristics noted in §2).

The one genuine **gap** where no canonical type yet exists is **distant object
LOD** (§5); that slice introduces a new canonical type, per the rule.

---

## 2. Per-category leak inventory (2026-06-02)

How close each exterior category is to the canonical contract today.

### Terrain (LAND) — **mostly canonical at the GPU layer; translation in one place already**

LAND parsing is format-stable across all games (33×33 vertex grid, 128-unit
spacing, VNML/VCOL bytes, ATXT/VTXT splat). `cell_loader/terrain.rs`
(`spawn_terrain_mesh`, `build_cell_splat_layers`) is effectively a single
translate site producing the GPU mesh + the terrain-tile splat slot — no per-game
branching. **Status: clean, no leaks.** EXAL's only terrain work is (a) bringing
the splat-layer resolution under the named boundary for consistency, and (b)
distant terrain LOD, covered in §5.

### Sky / clouds — **canonical resources exist; translation scattered + has a hardcoded fallback**

The renderer reads `SkyParamsRes` (+ `CloudSimState`) in `composite.frag`'s
`compute_sky` — no per-game branches in the shader. **Good.** But the *producer*
is split across two functions in `scene/world_setup.rs`:
- `apply_worldspace_weather` builds `SkyParamsRes` from a WTHR record.
- `insert_procedural_fallback_resources` builds a **hardcoded warm Mojave desert
  sky** when the worldspace has no climate/weather.

Leak: the fallback is a render-affecting heuristic living outside any boundary,
and the WTHR→Sky mapping is interleaved with texture-acquisition bookkeeping
(`resolve_cloud_layer`, sun-sprite `load_dds`, `sky_textures_to_release`). EXAL
consolidates the WTHR→`SkyParamsRes` decode into one `translate_sky` and keeps the
fallback as an explicit, documented canonical default (not an inline magic block).

### Sun / directional light — **two producers; one hardcoded seed that the other overwrites**

- `apply_worldspace_weather` seeds `CellLightingRes.directional_dir` with a
  **hardcoded** `[-0.4, 0.8, -0.45]` (`world_setup.rs:235`).
- `compute_sun_arc` (`systems/weather.rs`) derives the real per-frame sun
  direction + intensity from the climate's `tod_hours`, overwriting the seed.

Leak: the hardcoded seed is dead for one frame and misleading; the sun model is a
genuine canonical computation but lives in the per-frame system, not at the
translate boundary, and the per-worldspace **latitude tilt** is still a fixed
`z = 0.15` constant (`#802`, with `#1019` deferred). EXAL makes the climate's
`tod_hours` + a per-worldspace tilt the canonical sun inputs, resolved once.

### Weather / TOD — **canonical; the cleanest of the dynamic categories**

`WeatherDataRes` holds the full WTHR NAM0 table + `tod_hours`, authored cloud
motion/tint/alpha tables, precipitation and thunder controls, lightning colour,
aurora flags, and wind direction/speed, plus Skyrim-only
`skyrim_dalc_per_tod` (`Option`, correctly `None` on FNV/FO3/Oblivion). The
matching `SkyParamsRes::weather` is the render-facing copy: it carries the
sampled stars/moon/sun-glare values and the currently blended weather controls.
`weather_system` interpolates these values per frame; `WeatherTransitionRes`
cross-fades them with the cloud simulation rather than snapping the sky. The
`Option<DalcCubeYup>` is **not** a leak — it is the canonical encoding of "this
game has no DALC ambient cube", consumed uniformly. **Status: canonical.** EXAL
only moves the WTHR→`WeatherDataRes`/`SkyParamsRes` decode under the boundary.

Climate resolution is settled at ONE boundary, `env_translate`
(#5423 collapsed the rungs that had accreted beside the cell loader into
`resolve_exterior_climate`): the worldspace `CNAM` (chasing the `WNAM` parent
chain when the `PNAM` climate-inherit bit is set — `resolve_worldspace_climate`,
#2450 / EXAL-02; on Oblivion the #5374 parse stamp gives every child worldspace
the bit, because pre-FO3 authors no `PNAM` at all and "child ⟹ inherit
everything" is the era's rule — the stamp lives at the parse boundary in
`wrld.rs`, one place), else the region chain (the center cell's `XCLR` → REGN
`CNAM` — xEdit-undefined and **0 vanilla occurrences in any game**: 211 REGN in
Oblivion, 317 in Skyrim, 139 in FO3, 106 in FO4, none with a `CNAM`; #5421
disproved the earlier "Oblivion-era regions author one" claim, #5519 retired
it from the docs; the rung is kept for mod data), else — Oblivion only,
table-shaped per game — the CS `"<worldspace>Climate"` naming convention
searched along the **whole `WNAM` chain, root included** (#5388: Tamriel's
children find `TamrielClimate` through the root; vanilla authors no Tamriel
WRLD `CNAM` at all) or, as a logged last resort, the richest-authored climate.
**Landscape (#5505).** The same stamped `PNAM` bit `0x01` ("Use Land Data") is
read for terrain: an Oblivion city worldspace authors LAND only for its own
footprint (BrumaWorld 13 of 57 cells) and an empty ring around it, and its grid
is the city's real position in Tamriel (BrumaWorld's LAND sits at cells
(4..8, 34..38)). `EsmCellIndex::inherit_parent_landscapes` copies the `WNAM`
chain's LAND into each of the child's own LAND-less cells at the same
coordinate (1,040 cells over the 30 vanilla children), once after the load
order is merged and for Oblivion, FO3/FNV, Skyrim and FO4 only (`needs_exterior_processing`;
#6089 measured the FO3 "Use Land Data" children co-located on the Wasteland's
grid; #6464 measured FO4's: `NukaWorldMarket` (median |dz| 69 against the
parent's VHGT vs 448+ for shifted controls) and `NukaWorldAmphitheater` (168 vs
713+) are decisive, while `Goodneighbor`'s dense city leaves its median
inconclusive — consistent, not visually confirmed; #6594 measured Skyrim's seven Tamriel
children: 308 LAND-less cells, every one with LAND in the parent at the same grid
(WhiterunWorld 106 of 113, WindhelmWorld 55, RiftenWorld 17, SolitudeWorld 42,
WhiterunDragonsreachWorld 48, WindhelmPitWorldspace 28, KatariahWorld 12), the children's own
LAND matching Tamriel's at the same coordinate (median |dz| 0-488) and not a shifted one (312-2,376);
the step runs on every shared parse, so an interior-first session reuses its index, #6591) —
not measured on the Starfield or Fallout 76 children. The ring beyond the cells a child authors is the
parent-keyed distant-LOD ring (#5496, `lod_worldspace_key`). Open, unsourced
from the data files: whether vanilla also draws the parent's placed objects
around a city, and whether the empty ring is full LAND or LOD in the original;
the CS wording ("will use the landscape of its parent") is the only source.

The **per-cell `XCCM` override** (`resolve_cell_climate`,
#2451 / EXAL-03) re-resolves on each cell-boundary crossing through
`scene::apply_cell_weather` (with the region tables of §3.2), which re-applies
sky + weather through the same `apply_environment` path a worldspace change uses — so an override
transition gets the normal 8-second crossfade and the normal sky-texture
acquire/release, not a snap. An `XCCM` pointing at an unparsed CLMT falls back to
the worldspace climate (never to the procedural sky), and an override climate
with no resolvable default weather leaves the current sky in place. Default
weather itself is ONE rule (`resolve_default_weather`, #5424): the climate's
highest-chance WTHR, else — while Starfield's WTHS values stay undecoded (schema decoded, #5364; value reader #5627) — the
authored `DefaultWeather` WTHR stands in for WSLT-only climates (#5363), for
the worldspace resolve and the XCCM re-resolve alike.

### Water (WATR) — **carved out into [WATAL](watal.md) (its own double-ended layer)**

> **Moved (2026-06-19):** water graduated from an EXAL sub-category to its own
> first-class **double-ended** layer — [`watal.md`](watal.md) — because water feeds
> the **physics solver** (buoyancy/flow/swim/drown) as well as the renderer, which
> EXAL (render-only) does not model. EXAL retains the `default_water_for_worldspace`
> height-leak below as the shared §4 GameVariant row; WATAL owns the WATR→material
> translate, the canonical-type promotion, and the physics arm.

`WaterMaterial`/`WaterKind`/`WaterFlow` (`crates/core/src/ecs/components/water.rs`)
are a fully-resolved canonical component; `resolve_water_material` (water.rs) is a
single translate site for WATR→`WaterMaterial`. **Good.** The leak is the
**default water height** decision in `default_water_for_worldspace`
(`exterior.rs:88`): an inline `if game == Oblivion { Z=0 } else { DNAM }`. This is
exactly the kind of per-game branch EXAL routes through the GameVariant table (§4).

### LOD distance rendering — **terrain + object LOD live on every legacy and Creation title; tree LOD absent; no canonical model**

`terrain_lod.rs` synthesizes distant terrain from the LAND heightmap directly
(4×4-cell blocks, 12-block Chebyshev radius, stride-8 sampling, single base
texture, no BLAS). This is game-agnostic and works, and as of step 6 (below) it
is now the **universal fallback** behind the games' prebaked assets:
- Skyrim+/FO4 prebaked **`.btr` terrain meshes** + per-quad diffuse are consumed
  (step 6, 2026-06-19) as a per-block source upgrade inside the synth ring, so
  distant terrain is textured rather than flat there. On Oblivion/FO3/FNV
  the authored legacy LOD diffuse/normal quads (`_lod` textures) texture the
  synthesized blocks (`b50a8e6a9`); only the legacy `Landscape\LOD\*.nif`
  terrain *meshes* stay un-consumed (geometry is still synthesized);
- distant **object LOD** is consumed for Skyrim+/FO4/FO76 (baked per-quad
  `.bto` macro-meshes + object atlas, step 6), for FO3/FNV via the
  `landscape\lod\<world>\blocks\` combined quads
  (`ObjectLodScheme::FalloutLegacyBlocks`, #3321, §5.2), **and** for Oblivion
  via the `DistantLOD\*.lod` → `_far.nif` placement scheme
  (`PlacementLodProvider`, `cell_loader/placement_lod.rs`, #1726 — format
  reverse-engineered from the vanilla Oblivion corpus, see §Q3 below);
- distant **tree LOD** (Skyrim `meshes\terrain\<world>\trees\*.btt`) is
  not consumed;
- there is still **no single canonical LOD model** — `terrain_lod` /
  `terrain_lod_btr` / `object_lod` are the per-game providers, fused to the
  streaming ring, with `IsLodTerrain` as the shared renderer-facing marker
  (the trait/`WorldLodRes` was judged forced ceremony — see step 6 note).

(Note: FO4 **precombined/previs** geometry is a *near-field* active-cell
optimization, not distant LOD — it is already handled by the M49 path and is
out of scope here.)

This is the largest gap and the user-flagged must-have — see §5.

---

## 3. The single boundary (proposed)

A top-level module `byroredux/src/env_translate/` (created in step 1, mirroring
`material_translate/`; one file per concern since #5584 — `lod.rs`,
`climate.rs`, `water.rs`, `sky_weather.rs`, `fallback.rs`, with the shared
PNAM walk in `mod.rs`) hosts the per-category translate functions. As built
(steps 1 + 3), every function is **pure** — the caller pre-resolves the
`VulkanContext`-coupled texture handles into a `SkyTextures` and hands them in,
exactly as `material_translate` takes a pre-resolved `ResolvedPaths`:

```rust
// Pure: raw per-game record(s) (+ pre-resolved handles) → canonical value.

pub(crate) fn default_water_for_worldspace(            // step 1 — the GameVariant decision
    wrld: Option<&WorldspaceRecord>, game: GameKind,
) -> (Option<f32>, Option<u32>);                       // (height, type_form)

pub(crate) fn resolve_water_material(                  // step 1 — WATR → WaterMaterial
    waters: &HashMap<u32, WatrRecord>, xcwt_form: Option<u32>,
) -> (WaterMaterial, WaterKind, Option<WaterFlow>, Option<String>);

pub(crate) fn translate_exterior_cell_lighting(        // step 3 — WTHR day-slot → CellLightingRes
    wthr: &WeatherRecord, sun_dir: [f32; 3]) -> CellLightingRes;

pub(crate) fn translate_sky(                           // step 3 — WTHR + pre-resolved handles → SkyParamsRes
    wthr: &WeatherRecord, sun_dir: [f32; 3], textures: SkyTextures) -> SkyParamsRes;

pub(crate) fn translate_weather(                       // step 3 — WTHR (+climate, +IMGS sources) → WeatherDataRes
    wthr: &WeatherRecord, climate: Option<&ClimateRecord>,
    imgs: &ImageSpaceSources<'_>) -> WeatherDataRes;

// #4416/#4914 — the IMGS/worldspace tables `translate_weather` resolves the
// exterior's base image space from (the weather's IMSP, else the worldspace's
// inherited INAM, else the identity grade). A method on the bundle, not a
// caller-side patch: the translation stays the single authority for every
// WeatherDataRes field.
impl ImageSpaceSources<'_> { fn resolve(&self, weather: Option<&WeatherRecord>)
    -> [byroredux_scripting::ImageSpace; 6]; }

// The resolve is SIX slots (the NAM0 time-of-day order: Sunrise, Day,
// Sunset, Night, High Noon, Midnight), not four: the weather's own IMSP
// (Skyrim/FO4; NULL slot = identity, High Noon/Midnight read Day/Night),
// else the worldspace's inherited INAM (FO3/FNV, PNAM bit 5), else the
// identity grade. FO3/FNV then fold the weather's per-slot IMAD
// (\x00IAD..\x05IAD) over the base at full strength, held at its first
// key (t = 0) — the per-weather colour grade: the Mojave's amber noon,
// The Pitt's haze, Anchorage's simulation cast (#1162236fc-era work the
// commit message does not name). A slot with no IMAD reads Day/Night's.
// The IMAD cinematic-code channel remap is per game (imagespace.rs):
// saturation is 0x11 everywhere; brightness is 0x14 on FO3/FNV and 0x12
// elsewhere; 0x13 is contrast; on FO3/FNV 0x12/0x52 is the contrast
// PIVOT and is never decoded as a channel.

// Procedural fallback (no climate/weather) — explicit canonical constructors,
// replacing the old inline hardcoded Mojave block in the render-setup path.
pub(crate) fn procedural_fallback_cell_lighting(sun_dir: [f32; 3]) -> CellLightingRes;
pub(crate) fn procedural_fallback_sky(sun_dir: [f32; 3]) -> SkyParamsRes;
pub(crate) fn procedural_fallback_weather() -> WeatherDataRes;
```

The caller (`scene::world_setup::apply_worldspace_weather`) keeps only
orchestration: pre-resolving cloud/sun textures (`resolve_cloud_layer`,
`resolve_sun_sprite`), world insertion, the bindless-handle release lifecycle,
and the WTHR cross-fade-vs-insert decision. A future *translate_sun* (step 4)
will fold the sun-arc model in the same shape; `translate_cell_lighting` for the
*interior* XCLL path is deferred (its decode already lives correctly in the
parser tier).

**Contract for every function above:**
1. **Single site.** Both the bulk `--grid` loader and the streaming bootstrap
   call these — no second construction of `SkyParamsRes` etc. anywhere.
2. **No render-time fallback.** The "no climate/weather" case is handled *here*
   by returning an explicit, documented canonical default (the current Mojave
   block becomes `SkyParamsRes::procedural_default()`), not by a branch in the
   render loop or a separate `insert_procedural_fallback_resources`.
3. **No `Option` resolve-later leaks** on the canonical output beyond the ones
   that *encode a real game distinction* (e.g. `skyrim_dalc_per_tod: None`,
   `default_water_height: None` = "no default water"). Those are documented as
   canonical sentinels, not "fill it in later".

### 3.1 Engine choice: base-fog strength (EXT-D1-2026-09-29-02)

The canonical `FogMedium.extinction_per_meter` is **not** what the GPU
integrates. Every fitted/transmitted medium is multiplied by
`BASE_FOG_STRENGTH = 0.8` (`byroredux/src/fog.rs`) at the frame boundary —
the single `fog_extinction_per_meter` producer site in `app_frame.rs`, so
every producer (XCLL ramp fit, weather blend, FO4/FO76 authored height
profiles, cell transitions) scales identically.

* **Provenance:** presentation direction, 2026-09-28 — "go just a bit lower
  regarding base fog". The faithful legacy-ramp fit and the authored FO4/FO76
  height profiles both translate correctly but read denser than the vanilla
  look; 0.8 ≈ −0.32 stops of visibly thinner haze with the same colour and
  falloff shape. No authored scalar is being approximated — like
  `SUN_SOUTH_TILT`, this is a documented engine choice, not a translation.
* **Scope: every medium, exterior and interior alike.** The scale is
  game-invariant and sits outside `FogMedium`, so interior XCLL/LGTM fog is
  thinned too, although the rationale cites exterior haze. Revisit if
  interiors ever need the unscaled authored density.
* **Albedo, coverage and scale height are untouched** — fog hue and altitude
  behaviour stay exactly the authored ones.
* **Observability:** `env.health` prints both values (`extinction=` for the
  stored medium and `gpu_extinction=` for the scaled value the renderer
  integrates), so tuning reads what the frame actually does. The translate
  tests and every other `FogMedium` consumer keep reporting the unscaled
  medium by design: 0.8 is a render-side presentation constant, not part of
  the canonical representation.

The per-frame `weather_system` stays where it is — it is a *consumer* that samples
the canonical `WeatherDataRes`, not a translate site. (There is no *SunModel* — see the EXAL-vs-current-code note below; sun state rides `WeatherDataRes`.)

### 3.2 Region weather resolution (VLM-REG, Phase 0 census 2026-11-07)

This section is the design input the Volumetric Lighting PRD (`docs/prd/volumetric-lighting.md` §5.1)
asked for. It records what the shipped masters contain, so the Phase 1 resolver is built on measured
cases rather than on the wiki pages' prose. Probe:
`cargo run --release -p byroredux-plugin --example region_weather_census -- <master.esm> [-v]`
(one master at a time; a DLC's cells name base-game regions the probe cannot resolve).

**Where weather comes from** (shipped in Phase 1; checked at HEAD on 2026-11-26,
`byroredux/src/env_translate/region_weather.rs`). Before Phase 1 only the worldspace climate or a cell `XCCM`
climate supplied weather, and the region tables were decoded and unread. For an exterior cell,
`resolve_cell_weather` now takes, in order:

1. The cell's own `XCCM` climate, when it resolves a weather (VLM-REG-013).
2. The Weather sections of the regions that cover the cell: the region's `RPLD` polygon overlaps the cell
   inside the region's own `WNAM` worldspace (VLM-REG-008). Override sections are walked from the highest
   Priority down. Skip a Priority shared by two or more distinct regions. The first tier with a
   single region and a usable weather row wins (VLM-REG-001, VLM-REG-012).
3. With no usable Override section, one table merged from every covering non-override section (VLM-REG-002,
   the owner's engine choice at VLM PRD §10 Q9, 2026-11-19).
4. Otherwise the climate's default weather (VLM-REG-003).

A region table therefore replaces the climate's weather list; the climate's rows are never added to it. This
is the owner's engine choice (VLM PRD §10 Q20, 2026-12-08), not an observed original rule.

Within a table the highest-chance row whose weather exists wins; ties go to the higher section Priority, then
the lower region FormID, then authored row order. A row that names a readable global takes its chance from it,
and a chance that is not above zero is never chosen (VLM-REG-005). A forced weather is applied on top: an
unlocked one yields at the next cell crossing (VLM-REG-014). A Show Sky interior whose `XCCM` names a region
takes that region's table (VLM-REG-009). The result is a `WeatherRecord` choice at the EXAL boundary
(VLM-REG-010) and carries no region identity downstream. `env.health` prints `weather.source=` and three
engine choices: `region_non_override=merged-highest-chance` (step 3),
`region_table=replaces-climate-list` (steps 2 to 4) and
`weather_order=cell-climate-over-regions` (steps 1 and 2).

For Skyrim, the owner ratified this ordering across distinct regions, including those introduced
or edited by later plugins. Each region is resolved from the loaded records before its Weather
section enters the same Override and Priority comparison. How the original game applies the
Creation Kit's later-plugin precedence statement to newly added regions remains unverified.
[Volumetric Lighting PRD §10 Q16 (#7425)](../prd/volumetric-lighting.md#10-decisions-required)

**What the masters contain** (exterior cells; "weather region" = a region with at least one Weather section):

| Master | Regions with Weather | Cells with 2+ weather regions | …none overriding, tables differ | …2+ overriding | …top Priority shared | Exterior `XCCM` |
|---|---|---|---|---|---|---|
| `Oblivion.esm` | 59 of 211 | 1,201 | 527 (Priorities equal in all 527) | 0 | 0 | 0 |
| `Fallout3.esm` | 14 of 139 | 1,258 | 0 | 1,258 | 0 | 0 |
| `FalloutNV.esm` | 31 of 276 | 13 | 8 (Priorities differ) | 0 | 0 | 0 |
| `Skyrim.esm` | 55 of 317 | 1,940 | 0 | 1,860 | 9 (tables differ) | 0 |
| `Fallout4.esm` | 30 of 106 | 314 | 11 (Priorities differ) | 222 | 0 | 0 |

Every region carries at most one Weather section. The `RDAT` flags byte on Weather sections is 0 or 1
(Oblivion 29 / 30, FO3 6 / 8, FNV 12 / 19, Skyrim 23 / 32, FO4 25 / 5), read as the Override bit.

**Consequences for the resolver.**

- The Override-priority rule (VLM-REG-001) decides almost every multi-region cell on FO3, Skyrim and FO4
  (the 1,258 FO3, 1,860 Skyrim and 222 FO4 overriding overlaps).
- The non-override overlap (VLM-REG-002) is **not moot** on Oblivion, FNV or FO4, and Oblivion's 527 cases
  all have equal Priority, so Priority cannot be the tie-break there. No wiki page states the original rule
  and the census cannot; the owner chose the merge above (§10 Q9).
- The tie at the highest overriding Priority (VLM-REG-012) never occurs on Oblivion, FO3 or FNV, so
  the question is moot for them; Skyrim has 9 such cells (first: Tamriel (-13,26), regions `000C5852`
  and `000C5858`, Priority 50), where the CK page states the fall-through rule.
- The order between a cell climate override and region weather (VLM-REG-013) is moot on every master:
  no exterior cell carries an `XCCM`. The merged official DLC census below also found zero.
- Region membership is the region polygon, not the cell's `XCLR` list (VLM-REG-008): over 99 % of
  Weather-region (cell, region) pairs agree, but `XCLR` omits a covering polygon on Oblivion 1, FO3 23, FNV
  16, Skyrim 1 and FO4 12 pairs (FO3's Washington-top cells have an empty `XCLR` under a covering
  polygon), and names a region whose polygon does not touch the cell on Oblivion 24, FO3 28, Skyrim 42 and
  FO4 88 pairs, only 6 of them within an `RPLI` edge fall-off. The CK page defines the polygon as the area of
  effect.
- Interior sky-from-region (VLM-REG-009, Skyrim and FO4 `XCCM` naming a `REGN`): `Skyrim.esm` has 214 such
  interiors (213 name a region with a Weather section), `Fallout4.esm` 79 (77). On Oblivion and FO3 the tag is
  a climate on 55 of 1,855 and 1 of 421 interiors; FNV has none.

**Not observed.** Whether the original adds the climate list to a region's, or picks among
non-override regions as the merge does, was never observed; both are owner decisions (VLM PRD
§10 Q9 and Q20, #6772). Original-game precedence for an exterior `XCCM` alongside region weather
would need a mod that exercises both.

#### Live region-weather crossing (VLM-REG-007 and VLM-REG-011)

Both A3 routes passed on the same ByroRedux release binary on 2026-11-29.
The engine ran in `--bench-hold` with `--fly`, radius 2, the base game master
and its mesh and texture archives. With the clock paused at noon, the fly
camera moved to the second cell through `cam.pos`. The climate FormID stayed
the same within each worldspace. `env.health` reported the new region and
weather immediately, while the live fog far distance moved through
intermediate values to the target over the eight-second cross-fade.

| Worldspace | Starting cell, region and weather | Destination cell, region and weather | Fog far before, about 4 s after, and settled (world units) |
|---|---|---|---:|
| Skyrim `Tamriel` | `(2,-4)`, `WeatherTundra` (`000C5858`), `SkyrimCloudyTU` (`0010A243`) | `(5,-11)`, `WeatherPineForest` (`0002A72D`), `SkyrimClear` (`0000081A`) | 100,000 → 89,401 → 80,000 |
| FNV `WastelandNV` | Goodsprings `(-17,0)`, `GSWeatherRegion` (`00123CE3`), `NVWastelandGS` (`001237D7`) | Black Mountain `(1,4)`, `NVBlackMountainRegion` (`0016198B`), `NVBlackMountainWeather` (`0016198A`) | 120,000 → 162,108 → 200,000 |

The Skyrim move was `cam.pos 22528 10000 43008`. The FNV move was
`cam.pos 6144 10000 -18432`.

#### Official DLC climate-override census (VLM-REG-013)

The 2026-11-29 census used ByroRedux's load-order remap and merge, then checked each winning
exterior cell for a climate override. A Weather region qualifies when its polygon overlaps
the cell in the same worldspace. [#7426](https://github.com/matiaszanolli/ByroRedux/issues/7426)

| Base master and installed official add-ons | Exterior cells | With `XCCM` | With `XCCM` and a Weather region |
|---|---:|---:|---:|
| Oblivion + 10 | 33,541 | 0 | 0 |
| Fallout 3 + 5 | 50,110 | 0 | 0 |
| Fallout New Vegas + 9 | 43,995 | 0 | 0 |

Oblivion used Horse Armor, Orrery, Wizard's Tower, Thieves Den, Mehrunes' Razor, Spell Tomes,
Vile Lair, Knights of the Nine, Shivering Isles, and Battlehorn Castle in that order. Fallout 3
and New Vegas used the official stacks listed in
[`lmc-fold-conformance.sh`](../smoke-tests/lmc-fold-conformance.sh).

Set `BYROREDUX_REGION_CENSUS_LOAD_ORDER` to the ordered plugin paths separated by the platform's
path-list delimiter (`:` on Linux) and run this command.

```bash
RUST_LOG=byroredux::cell_loader::load_order=warn \
  cargo test -p byroredux --bin byroredux exterior_cell_climate_dlc_census -- --ignored --nocapture
```

### 3.3 Engine choice: fog curve and distance metric (VLM-HF-001)

The authored fog power shapes the linear ramp as
**`saturate((d - near) / (far - near)) ^ power`**, with `d` the **view-space distance**
(`FogMedium::from_legacy_ramp_with_power`, `byroredux/src/fog.rs`).

* **Original:** the GECK *Weather* page documents the power's direction: "A value of 1 is linear, less
  that one pushes the curve toward the near value, and a value above 1 pushes the curve toward the far
  value" (sic; `geck-uesp-wiki/(main)/Weather.wiki`). It states neither the curve's exact form nor the
  distance the fog is measured along. The form and the metric above are therefore engine choices, decided
  in the [Volumetric Lighting PRD](../prd/volumetric-lighting.md) §10 Q19 (2026-12-05). The disassembly
  of a shipped shader package that first suggested the form is not their source.
* **Scope:** every authored ramp that reaches `FogMedium`, in every game. A power of 1, and every
  Oblivion record (no power field), is the linear ramp exactly (VLM-HF-002).
* **Open:** whether the original engine matches, settled by original-engine captures that vary the power,
  the far and the near distance one at a time (#7428). The [capture kit](fnv-fog-capture-kit.md) produces
  and reads them.
* **Observability:** `env.health` prints `fog_curve=ramp-pow fog_distance=view-space` on its
  `engine_choices` line.

---

## 4. The GameVariant doctrine for environment

Per-game quirks must route through a **single `GameKind`-keyed decision**, not
scattered `if game == X` checks. `GameKind` (`crates/plugin/src/esm/reader.rs`)
already exists — Oblivion / Fallout3NV / Skyrim / Fallout4 / Fallout76 /
Starfield. EXAL concentrates the exterior quirks into one table consumed by the
translate functions:

| Quirk | Oblivion | FO3/FNV | Skyrim | FO4 | Source field |
|---|---|---|---|---|---|
| Default water height | sea level `Z=0` if NAM2 present (no DNAM) | WRLD DNAM `[1]` (e.g. WastelandNV −2300) | WRLD DNAM (Tamriel −14000) | WRLD DNAM | `WorldspaceRecord::{water_form, default_water_height}` |
| DALC ambient cube | none | none | per-TOD 6-axis cube | (varies) | `WeatherDataRes::skyrim_dalc_per_tod` |
| XCLL extended tail | base | +40-byte FNV tail | +92-byte Skyrim tail | Skyrim-like | `CellLightingRes` extended fields |
| Per-cell water type (XCWT) | — | worldspace NAM2 only | XCWT override | XCWT override | cell `xcwt` |
| Distant terrain source | `Landscape\LOD\*.nif` + `_lod` tex | same | `<World>.<lvl>.<x>.<y>.btr` + per-quad DDS | same (`.btr`) | §5 |
| Distant object source | `DistantLOD\<W>_<x>_<y>.lod` → `_far.nif` | `landscape\lod\<W>\blocks\<W>.level<L>.x<qx>.y<qy>.nif` combined quads + `<W>.buildings[_n].dds` atlas (`ObjectLodScheme::FalloutLegacyBlocks`, #3321) — zero `distantlod\*.lod` files ship (#2086), but the `blocks\` scheme does | baked `.bto` per quad + atlas, VWD-gated | same (`.bto`) | §5 |

The current `default_water_for_worldspace` is the *prototype* of this pattern
(it already branches on `GameKind`); EXAL generalises it so every row above is one
match arm in one place, and the translate functions never re-derive game behaviour
inline.

---

## 5. LOD distance rendering (the must-have)

LOD is the category with the biggest gap and gets a dedicated canonical model. The
abstraction: the renderer consumes a uniform **LOD ring** description; per-game
providers supply the geometry/textures behind it.

### 5.1 Canonical model (new types — no existing ECS role)

```rust
/// Distance bands, shared by terrain + objects + trees. The renderer
/// selects a band from camera distance; providers fill each band.
pub enum LodBand { Full, Near, Mid, Far }   // Full = streamed full-detail cell

/// One distant-object LOD instance the renderer draws without BLAS /
/// without gameplay components. Produced by the per-game LOD provider.
pub struct LodInstance {
    pub mesh: MeshHandle,
    pub transform: GlobalTransform,
    pub band: LodBand,
    pub material: u32,        // canonical material index (atlas-aware)
}

/// Per-worldspace LOD resource the streaming system maintains.
pub struct WorldLodRes {
    pub terrain_blocks: Vec<TerrainLodBlock>,   // generalises terrain_lod.rs
    pub object_instances: Vec<LodInstance>,     // NEW
}
```

### 5.2 The `LodProvider` trait (GameVariant for LOD)

The research (Q2/Q3) established that the engine lineage uses **two structurally
different distant-LOD schemes**, so the trait abstracts the *runtime authority* of
each:

```rust
trait LodProvider {
    /// Distant terrain for a quad/block. Prebaked providers load the
    /// game's LOD mesh + per-quad textures; the heightmap fallback
    /// synthesizes from LAND (today's path).
    fn terrain_quad(&self, quad: QuadCoord, level: LodLevel) -> Option<TerrainLodBlock>;
    /// Distant static objects for a quad/cell at a given band.
    fn object_lod(&self, quad: QuadCoord, band: LodBand) -> Vec<LodInstance>;
}
```

Per-game impls (the runtime source per the Q3 finding):

- **HeightmapLodProvider** (all games, universal fallback) — the current
  `terrain_lod.rs` synthesis, refactored behind the trait. Keeps distant terrain
  working everywhere on day one and backstops missing prebaked assets. Supplies
  **no** object LOD.
- **CombinedLodProvider** (Skyrim LE/SE, FO4) — the **baked, atlas** scheme.
  - Terrain: `Meshes\Terrain\<World>\<World>.<level>.<x>.<y>.btr` (a renamed NIF;
    `level ∈ {4,8,16,32}` = cells-per-quad, `x`/`y` = SW-corner cell); textured
    from `Textures\Terrain\<World>\<World>.<level>.<x>.<y>.dds` + `_n.dds`. Quad
    sizing comes from the 16-byte binary `LODSettings\<World>.lod`
    (SW cell X/Y, stride, level-min 4 / level-max 32).
  - Objects: baked per-quad `.bto` macro-meshes (also renamed NIFs) + the shared
    `Textures\Terrain\<World>\Objects\<World>.Objects.dds` atlas, **selected by
    filename** (level + quad X/Y). **STAT `MNAM` is generation-time only and is
    NOT read at runtime** — so this provider needs no MNAM parse.
  - **Trees (#4913):** on Skyrim the tree tier is a fourth family the object
    scheme does not bake — `Meshes\Terrain\<World>\Trees\<World>.<level>.<x>.<y>.btt`
    quad files (386 in `Meshes1.bsa`, level-4 only, 43,333 trees), the 9
    `<World>.lst` species lists beside them (the only source of each
    billboard's world size and atlas rect), and the
    `Textures\Terrain\<World>\Trees\<World>Treelod.dds` atlases
    (Textures5/6/7 on the SE install). Vanilla `.bto` files carry no trees.
    `cell_loader/tree_lod.rs` consumes the family on its own level-4 ring:
    the worldspace's `.btt` quads are **selected by archive name** (scanned
    once per streaming state, so the ring needs no lattice origin), and every one within `fTreeLoadDistance` (75000 BU
    at Ultra, `Ultra.ini`) of the player whose footprint touches no resident
    full-detail cell becomes one mesh of **crossed alpha-tested card pairs**
    (one entity per `.btt`, `IsLodTerrain`: no BLAS at spawn, and quads whose
    bound comes within `LOD_SHADOW_CASTER_DISTANCE` of the camera enter the TLAS
    as alpha-tested shadow casters). The engine's own
    billboards face the camera; these are static crosses, an interpretation
    that keeps motion vectors honest and needs no shader change. The alpha
    cutoff (0.5) is unsourced. FO4/FO76 bake their trees into the `.bto` and
    need none of this.
  - **VWD culling rule**: the base record's *Visible-When-Distant* / "Has Distant
    LOD" flag is the one runtime signal the real engine reads — to **cull the full
    model** once its quad's `.bto` is active (otherwise the full mesh and the LOD
    mesh both draw → z-fighting). The flag is parsed (#1731) and, as of #1889,
    **materialised per placement** as the `VisibleWhenDistant` marker
    (`byroredux/src/components.rs`, set at cell-load from
    `StaticObject::visible_when_distant`). Redux does **not** yet run an active
    per-record cull off it. Instead, reconciliation uses the actual resident
    full-cell set: a baked object quad is admitted only when its footprint
    intersects no resident full cell. That keeps the no-z-fight invariant
    without falsely suppressing LOD in never-populated hysteresis cells.
    **Correction (2026-08-26, #3307)**: radius decoupling isn't the only
    obstacle — a cull also needs something to suppress. The bake carries no
    per-source-object identity: a quad's sub-meshes are material/type groups
    (`Obj`, `obj-LargeRef`, `objsnowHD-LargeRef`, …), never object names, and
    nothing carries a FormID (`BSDistantObjectLargeRefExtraData`, despite the
    name, is a single `bool` per nif.xml). A *per-object* cull is therefore
    not expressible.
    **Correction (2026-08-29, #3307)**: the 2026-08-26 note's two supporting
    claims were measured wrong, and its conclusion does not follow. Evidence:
    `crates/nif/examples/bto_segment_census.rs` over `Skyrim - Meshes1.bsa`
    (1078 quads / 1856 level-4 sub-meshes).
      1. A quad is **not** one merged draw — `spawn_object_lod_block` spawns
         one entity per `imported.meshes` entry (1–5 per level-4 quad).
      2. The finest lever is **not** the whole quad. `BSSubIndexTriShape`
         carries a segment table that nif.xml describes, for LOD, as
         "segmented in a **grid**". Measured: at level 4 (`4x4 = 16` cells per
         quad) `num_segments` caps at exactly **16**, and the non-zero
         segments exactly partition the sub-mesh's triangles — **one segment
         per cell**. That is exactly the granularity this engine's streaming
         already works at, since full REFRs spawn per cell. The cull Redux
         needs was never per-object; it is per-cell, and the bake exposes it.
    The real limitation is narrower: the per-cell grid is **level-4 only**.
    Levels 8 and 16 ship exactly one segment on every sub-mesh (384/384 and
    152/152 measured), so there the lever really is per-quad, with the pop-out
    cost the earlier note describes. A design that decouples the VWD radius
    must therefore keep full REFRs under **level-4** quads, where per-cell
    suppression exists, and never under a level-8/16 quad.
    Still not built, but for the remaining reason rather than an
    impossibility: consuming per-cell segments means drawing a LOD sub-mesh as
    index sub-ranges, and together with the radius decoupling that is a
    render-visible change whose failure modes (pop, seam, z-fight at the
    transition) are invisible to `cargo test`. It needs the live validation
    this section already asks for. See #3307. What **is** live (#2371 VWD follow-up): `lod.coverage` audits
    every resident marker instance against the resident object-LOD quads on
    every reconcile
    (`LodCoverageStats::vwd_full_model_overlaps`, wired into `m-exteriors.sh`'s
    hard gate) — always 0 today, proving the ring-separation argument above
    holds on real traversals rather than only by construction, and the gate
    that would catch a regression the day the radius decoupling above lands.
- **PlacementLodProvider** (Oblivion only — see FO3-D4-01/#2086) — the
  **per-object placement** scheme.
  - Terrain: `Meshes\Landscape\LOD\*.nif` + `_lod` diffuse/normal textures.
  - Objects: per-cell `DistantLOD\<World>_<x>_<y>.lod` placement lists that
    instance individual `_far.nif` low-poly meshes (one draw per entry). This is
    genuinely per-object (no atlas, no combined mesh) and is a separate code path
    from the `.bto` scheme — do not try to unify them.
  - **FO3/FNV ship a third scheme: `blocks\` combined quads.** Corrected under
    #3321 — this bullet previously read "FO3/FNV ship neither LOD scheme for
    distant objects", which the archive falsifies.

    What #2086 got right: FO3/FNV ship **zero** `distantlod\` entries, so
    `stream_placement_lod_blocks` (`byroredux/src/cell_loader/placement_lod.rs`)
    is correctly gated to `GameKind::Oblivion` only. What it got wrong was
    inferring from that absence that they have no distant-object LOD at all,
    and guessing that they "fold landmark-object LOD into the terrain-LOD block
    system" — a guess reached without opening one of the files. Re-probing
    `Fallout - Meshes.bsa` (v104, 19,587 entries):

    ```text
    FNV   landscape\lod entries 2663    _far.nif 0    distantlod\ 0
            terrain wastelandnv 1360   level4 1024 / 8 256 / 16 64 / 32 16
            blocks  wastelandnv  295   level4                (+7 worldspaces)
    FO3   landscape\lod entries 2232    _far.nif 2    distantlod\ 0
            blocks  across 15 worldspaces, level4 and level8
    ```

    The "2 `_far.nif`" figure this document attributed to FNV is **FO3's**;
    FNV ships none. And `washmontop` / `dcworld03` / `dcworld09` are not
    "landmark sub-folders" inside the terrain tree — they are ordinary
    worldspace folders, each with its own `blocks\` sibling.

    `meshes\landscape\lod\<world>\blocks\<world>.level<L>.x<qx>.y<qy>.nif`
    is a per-quad **combined** mesh (`BSMultiBoundNode` /
    `BSSegmentedTriShape` / `BSShaderPPLightingProperty`, v20.2.0.7) against
    one shared world atlas,
    `textures\landscape\lod\<world>\blocks\<world>.buildings[_n].dds` —
    structurally the same shape as Skyrim/FO4's baked `.bto`, differing only
    in naming and container. It is therefore consumed by `object_lod.rs`'s
    [`ObjectLodScheme::FalloutLegacyBlocks`] arm, sharing that module's quad
    residency, work budget and eviction, and riding the same legacy band
    ladder its terrain siblings use (`LodBandLadder::for_object_game`). It is
    **not** a `PlacementLodProvider` fix and **not** a `terrain_lod.rs`
    extension — both of those were the pre-#3321 guesses. Two things differ
    from the `.bto` bake (2026-11-27). The atlas's alpha is a cutout mask
    (trees, pylons, signs, ruin outlines) and no `blocks\` quad has a
    `NiAlphaProperty`, so the loader alpha-tests these quads. And the files
    carry no per-cell partition, yet a level-4 quad straddling the resident
    boundary is holed like a `.bto`, each triangle placed by its centroid
    (PRD [`distant-lod-completion`](../prd/distant-lod-completion.md),
    DLOD-OBJ-005 and -008).

- **The legacy family enumerates from an authored index, not a lattice
  (#5222).** `LegacyLodQuadIndex` (`cell_loader/legacy_lod_index.rs`) scans
  the archive name tables once per streaming state — the
  `meshes\landscape\lod\<ws>\blocks\` object tables and the
  `textures\...\lod\<ws>\diffuse\` terrain-colour names — because 26 of 29
  FO3 worldspace/level sets sit off the `(0,0)` grid that any derived origin
  reproduces: every lattice probe missed, and no distant object drew outside
  `wasteland`. The ladder's bands still partition distance; only the
  enumeration is authored. The scan is gated on **either** family table
  (#5518) — the terrain layout and the object scheme are independent
  per-title decisions, and the object ring consumes this same index under
  its own table. `select_authored_lod_quads` then resolves same-level
  footprint overlaps with a majority-residue prune (#5387): leftover runs
  from different LOD generations sit on other lattice residues and overlap
  the dominant tiling (six FO3 worldspaces, `washmontop` worst at 65
  overlapping pairs of 37 level-8 quads); the residue class with the most
  members wins. A count tie (FO3 `dcworld06` 3/3, `dcworld12` 4/4,
  `dlc02baileyscrossroads` 7/7) is decided by authored-cell coverage (#5520):
  the class whose footprints cover more of the LOD source worldspace's
  exterior cells wins (`lod_source_cell_exists`); only a coverage tie falls
  back to the smallest `(rx, ry)`. Which lattice the shipped game itself
  loads is still **open** — coverage is a data-anchored choice, not a
  verified reproduction of the engine's. FNV and the terrain diffuse tables census 0
  overlaps and pass through untouched.

The renderer's draw path reads `WorldLodRes` only — it never knows which provider
filled it. This is the §1 contract applied to LOD: one consumer, per-game
producers. `.btr`/`.bto`/`_far.nif` all parse with the **existing NIF parser**
(just register the extensions); the only verify-against-real-data unknown is the
exact `BSTriShape`/`BSSubIndexTriShape` block flavour inside per-game `.bto`
(Q2, MEDIUM confidence).

### 5.2.1 Distant tree families and per-tree retirement (M35, DLOD-TREE)

Three titles author distant trees, each in its own container. Skyrim's and
Oblivion's draw through the one representation `tree_lod.rs` builds (decision
Q3, DLOD-TREE-006): one mesh per LOD file, `IsLodTerrain`, alpha-tested upright
cards. Fallout 3's draw as authored flat meshes (DLOD-TREE-011). Per-game
differences stop at the parse and translate step; no tree-specific branch
reaches the renderer. Evidence: PRD
[`distant-lod-completion`](../prd/distant-lod-completion.md) §9.1, reproduced by
the `lod_family_census` tests (DLOD-GATE-007).

| Family | Container | Record | State |
|---|---|---|---|
| Skyrim (F8) | `meshes\terrain\<ws>\trees\<ws>.4.<x>.<y>.btt` + `<ws>.lst` + `treelod` atlas | `.btt`: `u32` group count, then `u32` species, `u32` count, 24-byte records `{x, y, z, yaw, scale, REFR FormID}`; `.lst` gives each species' size and atlas rect | Drawn (`tree_lod.rs`) |
| Oblivion (F7) | the `distantlod\<ws>_<x>_<y>.lod` placement groups whose base is a TREE (82 bases, 98 661 placements: most of all `.lod` placements) | the same groups F6 reads (`parse_placement_lod`); the texture is `textures\trees\billboards\<.spt stem>.dds`, one per instanced TREE base (118 shipped) | Drawn (#6638, `tree_lod_legacy.rs`): crossed cards textured from a runtime billboard atlas, one mesh per `.lod` cell |
| Fallout 3 (F9) | `meshes\landscape\lod\<ws>\trees\<ws>.level<L>.x<X>.y<Y>.dtl` + `treetypes.lst` | `.dtl`: `u32` chunk count, then chunks of `u32` tree type, `u32` count (at most 114), 32-byte records `{x, y, z, rotation, scale, REFR FormID, chunk index, 0xFFFFFF00}` (the FormID is the placed reference; its base is a STAT with a `landscape\trees\*.nif` model); `treetypes.lst`: `u32` count and 32-byte entries (`u32` index, seven `f32`) | Drawn (#6638, `tree_lod_legacy.rs`): each tree is its model's authored `<model>_lod_flat.nif`, instanced like a `_far.nif` placement. 38 of 108 `.dtl` and `wasteland`'s `.lst` carry bytes the headers do not declare; no declared chunk references them, so a reader trusts the headers and ignores everything past the last declared chunk and past the `.lst` header count (#6678) |

FNV and FO4 author no tree family: FNV has no `lod\<ws>\trees\` folder in
any archive and shares `GameKind::Fallout3NV` with FO3, so its ring finds no
`.dtl` and spawns nothing (DLOD-TREE-009); FO4's `.bto` sub-meshes name only
`textures\terrain\<ws>\` atlases, and `tree_lod_supported` is `false`.

**Interpretations.** The crossed-card shape is sourced for Skyrim only
(DynDOLOD's *Tree LOD* help: two double-sided planes intersecting at 90
degrees, upright). For Oblivion no document describes the distant tree's shape
(V5), so its cards are an interpretation, not the engine's draw, and the
rustdoc that builds them says so (DLOD-TREE-010). Fallout 3's flat meshes are
authored data. What `fTreeLoadDistance`
bounds on FO3 / FNV is undocumented (on FO4 it is believed unused, V10), so
its use as the `.dtl` ring's reach is also an interpretation. Oblivion's
`uGridDistantTreeRange` (15) and its `…City` variant (4, closed-city worldspaces
only) come from UESP; whether they are radii or diameters has no second source
(V1).

**Per-tree retirement (DLOD-TREE-008).** At HEAD on 2026-11-27 all three tree
rings retire by cell, from each tree's position. Skyrim draws a `.btt` quad
that straddles the resident boundary minus the trees standing in resident cells
(a per-cell hole mask, `quad_resident_mask`; #6639). Fallout 3 does the same
for a `.dtl` file with a cell list, because most files are level 8, more cells
than the mask holds (`resident_cells_in_quad`, `tree_lod_legacy.rs`; #7431).
Oblivion's unit is one `.lod` cell, and only cells outside the resident set are
wanted. `tree_moat_cells` and `full_detail_overlaps` count all three.

**One level per area (#7568).** The `.dtl` ring has no level bands, so it
draws every file it keeps. A file whose every cell coarser files cover is not
one of them (`dtl_files_of`, `tree_lod_legacy.rs`). In the shipped Fallout 3
data only `dcworld09` mixes levels: its 4 level-4 areas lie inside its level-8
files taken together, and all 163 level-4 records name a reference a level-8
file also names (158 within 1 unit of the same position). Drawing the coarser
files is this engine's choice; which level the original loads is not
established.

A Fallout 3 ring whose reach ends inside the full-detail radius wants nothing
(DLOD-BAND-007). The rule has to be explicit: a level-8 file within reach can
extend past the resident cells, and drawing that part would put trees beyond
the reach.

A unit remembers the cells it was built without, drawn or not, and is rebuilt
when they change (`keys_with_stale_holes`, shared by the object and both tree
rings). That includes an empty sentinel: until #7431 the object and Skyrim tree
rings checked drawn units only, so a straddling quad with nothing left to draw
could stay empty after its cells left the resident set.

A finer key than the cell exists. A `.btt` record's
`u32` is the FormID of the placed TREE reference it bakes. Of the
43 333 vanilla Skyrim records, 41 538 resolve in `Skyrim.esm`, every one to a
TREE base, at the baked position and in the baked position's cell; the rest
are DLC references (1 709), a persistent cell's (3), or not in the parsed
references (83, not examined). So a loader that retires LOD trees can key on
the reference FormID, or on the cell of the baked position, and the two agree.
Whether the original hides LOD trees one at a time is not documented; the CK
wiki records only a custom-worldspace bug where tree LOD "will not disappear,
even if you move close to a tree", and DynDOLOD's help lists "tree LOD does not
unload for references added by ESL flagged plugins", which points at a
per-reference key without stating one. A `.dtl` record carries the placed
reference's FormID too (the table above). Oblivion's `.lod` placements carry
none, so they can retire by cell only.

### 5.3 Why a trait here but a `GameKind` table in §4

The §4 quirks are *scalar decisions* (one height, one flag) — a match arm is the
right weight. LOD is a *behaviour with state* (asset lookup, atlas management,
fallback chains) — a trait object is the right weight. Both are "per-game impl,
not scattered version checks"; the doctrine is the same, the mechanism scales to
the complexity.

### 5.4 What the runtime LOD does *not* need

The Q3 research clarified that runtime distant rendering is **asset-driven**, not
NIF-hint-driven:
- It is **not** driven by NIF LOD nodes. The parked `bs_value_node` LOD-distance
  override (NIFAL §"Nodes") and `NiLODNode`-style switches are authoring/in-cell
  detail hints, *not* the open-world distant-LOD authority. EXAL §5 does **not**
  unblock them; they stay parked for a separate in-cell LOD-switch feature.
- It is **not** driven by STAT `MNAM`. We only ever parse `MNAM` if we later build
  our *own* LOD baker (out of scope) — the shipped `.bto`/`.lod` assets already
  encode the result.

What runtime LOD **does** need that we don't parse yet (new, small parser work):
the **VWD / "Has Distant LOD" record-header flag** (§5.2, tracked by #1731).
The WRLD `NAM3`/`NAM4` LOD-water fields **are now parsed** (#1849) onto
`WorldspaceRecord::lod_water_form` / `lod_water_height`. The `OFST`
cell-offset table, parsed alongside them by #1849 for "a future LAND
streamer", is **no longer captured** (#2454 / EXAL-08): that streamer landed
and resolves cells by enumerating the parsed `exterior_cells` index rather
than seeking into the plugin by file offset, so the words — up to ~44k `u32`
per worldspace, 177 KB on FalloutNV.esm — were held for no reader while
reading as a live capability. `OFST` is now walked past like any other
unconsumed sub-record; re-add the capture with its first real consumer, not
before. `NAM3`/`NAM4` are consumed as of
#2449 / EXAL-01: `env_translate::translate_lod_water` reads them, and
`cell_loader::water::spawn_lod_water_plane` spawns ONE worldspace-wide
render-only entity at worldspace entry whose mesh is **per cell** since
#5243 (one quad per wet distant cell at its effective height) and is
**rebuilt** — only the mesh handle swaps — whenever the resident set changes
or the player crosses a grid cell (`rebuild_lod_water_mesh`, #5334; the hole
is the actual resident set, as terrain LOD's is). It is not a
`LodBlock`-style per-block ring (a renderer TLAS/BLAS interaction ruled that
out) and no longer a fixed entry-time snapshot. The LOD-water fields are genuinely
distinct from their full-detail NAM2 / DNAM siblings on real content
(NAM3 ≠ NAM2 on 18/28 Fallout3.esm worldspaces; NAM4 ≠ DNAM water on 22/30
Skyrim.esm), which is why the consumer reads `NAM3` for the plane's
appearance directly. It does *not* read `NAM4` for the height an inherit
(absent-XCLW) cell far-draws at: that is the full-detail default
(`DNAM` / Oblivion sea level), so the water does not step at the streaming
boundary (#5337); Oblivion, which authors no LOD water fields, draws
distant water from the full-detail pair alone (#5335). A worldspace whose WRLD
`DATA` sets "No LOD Water" draws no distant water at all
(`translate_distant_water`, #7581; [WATAL §5.2](watal.md)).

---

### 5.4.1 The inherited-LOD key (#5496) and the authored descriptor

The LOD ring a child worldspace draws is not necessarily its own: a WRLD with
`PNAM` bit `0x02` ("Use LOD Data", the GECK checkbox) owns **no** quads of its
own — every distant-terrain/object ring key resolves on
`lod_source_worldspace`, the nearest ancestor up the `WNAM` chain that does
author LOD. Children that inherit ship bit-inheriting `NAM3`/`NAM4` silence
for exactly this reason; treating a child's own (empty) LOD tables as
authoritative is what #5496 removed.

**The baked-quad lattice origin (#2586).** Every `.btr` / `.bto` quad of a
worldspace tiles from one SW cell, `origin + k * level`, and that cell is
authored in `lodsettings\<lod worldspace>.lod` (Skyrim SE `Meshes0.bsa`, FO4
`Meshes.ba2`; 16 bytes: `i16 x, i16 y`, then `u32` extent in cells, finest
level, coarsest level — `tamriel.lod` is `-96 -96 | 256 4 32`).
`resolve_lod_grid_origin` reads it once per streaming state, on the LOD source
worldspace (the same key the quad paths use), and falls back to WRLD `NAM0`'s
minimum cell only when the descriptor is absent or truncated. `NAM0` is a
stand-in that happens to equal the descriptor for 11 of 12 vanilla Skyrim
worldspaces but not for Tamriel (`NAM0` min (-57, -43) against the descriptor's
(-96, -96)): with it every `tamriel.<L>.*` probe missed and the flagship
worldspace had no baked distant terrain or objects. The descriptor's extent
and level fields are not consumed (the per-ring distances and object densities
it sits beside are still approximated by the INI's `fLODFadeOutMult*` ladder).
Markarth's name table mixes two quad generations (most of its level-4 names sit
on `x, y == 0 (mod 4)`, a minority on the descriptor's lattice), so no single
origin tiles all of it; the descriptor's cell is what is used.

### 5.4.2 The terrain-LOD join (2026-10-26/27)

Where the full-detail terrain ends and the distant-LOD ring begins is its own
seam, and four engine choices live there. All four are EXAL decisions made at
the translation tier (`env_translate/lod.rs`, `cell_loader/terrain_lod*.rs`),
never in a shader or per game at render time.

- **Albedo gain (`terrain_lod_albedo_gain`).** A per-game table of the
  brightness the baked distant ground takes so it meets the full-detail ground
  it stands in for. Skyrim **0.36**, measured on Whiterun (overcast noon, valley as
  LOD against the same valley at full detail, 24 sample boxes: median 2.01x
  before, 0.99 after) and re-measured on Riverwood (clear, 09:00) and Whiterun
  (clear, 17:00): medians 0.99 and 1.00, per-view spread about 5%. FNV, FO4 and
  Oblivion **1.0**, measured (within ~±10% of full detail; Oblivion median
  0.99). FO76 and Starfield are 1.0 *unmeasured*, deliberately: the
  no-guessing policy rules out an unmeasured threshold, and neither draws
  distant terrain. The row applies to every
  block wearing a baked quad diffuse, prebaked `.btr` and synth alike, so a row
  measured later for a legacy game reaches its blocks without consumer edits
  (#6453). The tiled-LTEX fallback is the splat terrain's own albedo and takes
  none. The derivation lives in the function's rustdoc.
- **FO3/FNV quad normal maps are whole surface normals (2026-11-27,
  `normal_holds_surface`).** Red / green / blue are east / north / up with the
  relief included: against Bethesda's own LOD meshes red and green follow the
  true slope (correlation 0.86-0.97 and slope 0.73-0.95 over seven level-4
  quads; 0.81-0.97 over 18 level-8, -16 and -32 quads, level 32 the weakest).
  The synth block therefore takes a world-up vertex normal wherever the map is
  bound, so the east tangent completes a world frame and the map reads as it
  is. Over the LAND normal it had tilted every slope twice: near-black patches
  and a shade step at the full-detail join. Distant hills carry less contrast
  than they did, and a ray hit on a LOD block reads its flat vertex normal.
  Oblivion's `_fn` maps follow the slope at about half strength (0.46-0.55,
  three quads) and keep the LAND normal.
- **Baked colours on the boundary block (`74e1b0788`, `btr_quad_texture`).** The
  finest-band block beside resident ground needs per-cell holes and skirts a
  baked mesh cannot carry, so it takes the synth path. On Skyrim/FO4 that block
  now samples its own quad's baked `.btr` diffuse and model-space normal map
  (UVs matching the `.btr` mesh, MSN material flag, alpha-derived Z source)
  instead of a tiled base LTEX, so the join does not read as a flat,
  differently-coloured band. A quad with no baked diffuse falls back to the
  tiled LTEX.
- **Skirts and the rim mask (#6409).** A synth block hangs a skirt under every
  quad edge that borders a resident full-detail cell, looking the neighbour up
  by cell (it can sit in the next block). A `LodBlock` therefore carries a
  *rim mask* (one bit per cell just outside its four edges) beside its hole
  mask; the ring rebuilds a block when either moves, caches an attempted miss
  against the pair, and takes the prebaked `.btr` only when both are empty.
  Only the finest band carries holes, skirts and rim keys, so coarse quads must
  never touch a resident cell: coarse quads subdivide within `radius_unload`
  plus a one-cell margin (#6094, #6452).
- **Distance softening (`e71451d08`).** Full-detail terrain's tiled layers are
  far sharper than the baked LOD diffuse, so the near terrain's albedo sampling
  gradients widen with camera distance toward the LOD look (albedo only; normal
  and specular keep their true gradients). The ramp is `TERRAIN_LOD_SOFTEN_MIPS`
  (3) mips at full softening, starting at `TERRAIN_LOD_SOFTEN_ONSET_FRACTION`
  (0.5) of the distance of full softening. The host maps the
  `render.terrain_lod_soften` setting (default 0.5, 0 = off, also the session-only
  `terrain.soften` command) to that distance each frame: at setting 1 it is
  0.65x the ring edge (`TERRAIN_LOD_SOFTEN_REACH_SHRINK` = 0.35), so softening
  starts about a third of the way out (#6455). All three numbers are tune-by-eye
  starting points, not measured properties. The reach rides `GpuTerrainTile`
  lane 220 (`lod_soften_end`, see
  [`shader-pipeline.md`](shader-pipeline.md)).

Ground cover's own join with the near terrain is specified in
[`exal-groundcover.md`](exal-groundcover.md).

## 5.5 Ground cover (procedural grass) — see [`exal-groundcover.md`](exal-groundcover.md)

The vegetation stratum on the terrain surface — grass, ferns, moss, low scrub —
is an EXAL category with its own sub-document, in the same relation to this file
as the `charal-*-ruleset.md` files are to [`charal.md`](charal.md).

It is the **one exterior category where EXAL deliberately does not translate the
per-game model faithfully**. Creation-Engine grass keys density to `LTEX`
identity on a 17×17-per-quadrant paint grid inside a hard cull radius, and those
three properties *are* the patchy look; reproducing them faithfully would
reproduce the artifact. So placement authority moves into the engine (a
continuous, terrain-derived density field evaluated per candidate point in a GPU
scatter pass), and per-game `GRAS` / `LTEX` data is demoted to populating a
species palette — colour, size, stiffness — never placement.

The `GRAS` record currently parses to a `MinimalEsmRecord` stub with no
consumer, so nothing is unwound by this. Trees and `FLOR` harvestables stay out
of scope and remain ordinary placed references / §5 LOD-ring content.

---

## 5.6 Foreground-first loading (interior parity)

EXAL also owns the runtime readiness contract for entering an exterior. An
interior becomes usable after one cell transaction; before 2026-07-27 exterior
bootstrap dispatched the whole radius through the worker but then blocked until
every cell had been applied. At the default radius 5, entering outdoors
therefore waited for up to 121 cells before the first interactive frame.

The first convergence slice keeps the center exterior cell as the coherent
foreground transaction and leaves the peripheral radius queued. The second
slice makes distant LOD obey the same progressive contract. The third replaces
the coarse live cell-count cap with a measured, resumable main-thread apply:

1. `compute_streaming_deltas` produces one closest-first desired-cell list.
2. `WorldStreamingState::queue_loads` is the single request boundary for
   bootstrap and player-boundary streaming.
3. `ExteriorCellApplyJob` and the budget-aware reference loader are the shared
   main-thread apply machinery. Synchronous bootstrap drives them with an
   unlimited budget; steady state retains one continuation across frames.
4. Interactive boot, door transitions, and debug exterior loads wait only until
   the center coordinate resolves. The remaining payloads use a cooperative
   4 ms frame deadline spanning NIF finalization and REFR spawning.
5. `--bench-frames` explicitly selects full-radius blocking so performance and
   screenshot baselines still begin from a stable populated world.
6. Foreground-first bootstrap marks the terrain/object/placement LOD reconcile
   pending instead of constructing every block synchronously.
7. A frame that spends any full-detail NIF/setup/REFR unit gets no new LOD work.
   An idle frame permits two archive/import/upload attempts per provider;
   terrain and the active game-specific object scheme therefore cannot starve
   each other.
8. LOD candidates are deterministic and closest-first. Missing assets become
   mask-aware sentinels, so one absent near block cannot be retried forever and
   prevent the outer ring from filling.
9. Reclaims remain immediate even when the construction budget is zero:
   out-of-ring geometry and stale terrain hole masks disappear on the boundary
   crossing, while replacements may arrive over later frames.
10. One active payload progresses through NIF finalization (one NIF/unit),
    atomic terrain/water/precombine setup, then placed references (one
    SCOL/PKIN synthetic child/unit). NPC children go one level deeper:
    placement setup, skeleton, every body/head accessory, and every armor NIF
    are resumable units on both FaceGen paths. A unit already in progress always
    finishes; the next observes the deadline.
11. The cell root is registered before setup begins and each yielded entity
    range extends its `CellRootIndex` entry. A stale generation or worldspace
    drain can therefore reclaim a half-applied cell through `unload_cell`, not a
    second cleanup implementation.

This is not yet a claim that exterior entry is pause-free. LOD work is bounded
by attempt count rather than elapsed time, and one placement cell can still be
much more expensive than one terrain block. A single complex NIF, ordinary
static placement, or terrain/precombine/upload/BLAS setup phase remains atomic
and may exceed the nominal deadline once. The next latency boundary is
byte/mesh-batch slicing for those units plus a measured LOD budget, followed by
provider/cache reuse across transitions. The foreground cell remains the
minimum coherent handoff throughout.

Live FNV validation (WastelandNV `0,0`, radius 2, interactive bootstrap,
2026-07-27) assembled three streamed actors requiring 224.7 ms, 87.4 ms, and
93.7 ms of active work without making any whole actor atomic: 55 top-level NPC
units yielded 40 times while frames continued. The largest surviving unit was
one armor NIF at 47.9 ms. That is the next concrete latency seam — per-NIF
mesh/upload batching — rather than actor-wide assembly.

---

## 6. What stays out of scope

- **Shader passes.** Like NIFAL, no EXAL slice touches the Vulkan render-pass /
  pipeline. `compute_sky`, the terrain pass, `water.frag`, and the sun light
  already consume canonical inputs; EXAL changes only what *produces* those inputs.
  (Ground cover, §5.5, is the exception that proves the rule: it *adds* passes
  rather than changing existing ones, since no grass pipeline exists today.)
- **The per-frame `weather_system`.** It is a canonical *consumer* and stays a
  system; EXAL does not fold it into the boundary.
- **New gameplay** (swim currents, weather-driven AI). The components exist
  (`WaterFlow`); wiring them to gameplay is separate work.

---

## 7. Rollout order

Each step ships independently behind `cargo test`; none touches the Vulkan
render-pass / pipeline.

1. ~~**Boundary skeleton**~~ — **done (2026-06-02).** Created top-level
   `byroredux/src/env_translate/` (then a single file; split per concern by
   #5584; mirrors `material_translate/`); moved
   `default_water_for_worldspace` (from `cell_loader/exterior.rs`) and
   `resolve_water_material` (from `cell_loader/water.rs`) under it verbatim, with
   their tests. Both call sites now go through the boundary. Behaviour-preserving:
   all 6 moved tests green, `cargo check -p byroredux` clean.
2. ~~**GameVariant table (§4)**~~ — **satisfied by step 1 (2026-06-02).** Audit of
   the translate/scene layer (`scene/`, `systems/weather.rs`, `cell_loader/`)
   found the water-default decision is the **only** per-game *environment* branch
   there — every other §4 quirk lives correctly in the parser/`Imported*` tier
   (XCLL tail, DALC, XCWT decode) or as a canonical `Option` sentinel. With one
   entry, a generic `GameKind`-keyed table would be speculative ceremony; the
   `GameKind` match inside `env_translate::default_water_for_worldspace` **is** the
   table. New rows get added there as future quirks surface (the function's doc
   notes this).
3. ~~**Sky + fallback**~~ — **done (2026-06-02).** Folded `apply_worldspace_weather`'s
   WTHR→Sky/lighting/weather mapping into `translate_exterior_cell_lighting` /
   `translate_sky` / `translate_weather`, and the hardcoded Mojave
   `insert_procedural_fallback_resources` block into the
   `procedural_fallback_*` canonical constructors. `apply_worldspace_weather`
   keeps only orchestration (texture pre-resolve, world insertion, handle
   release, cross-fade decision). Verified: 4 new boundary unit tests + 410 total
   green, `cargo check` clean, **live FNV WastelandNV smoke run** (60 frames @
   105 fps, sane sky/lighting values logged, no in-run errors; the post-completion
   `exit=139` is the pre-existing teardown SIGSEGV #732/LIFE-N1, unrelated).
4. ~~**Sun model**~~ — **done (2026-06-02).** The canonical sun inputs are
   `tod_hours` (already produced by `translate_weather`) + the engine south-tilt,
   now the named `weather::SUN_SOUTH_TILT` constant carrying the Q1 rationale (no
   authored latitude exists; engine-defined). The arbitrary `[-0.4, 0.8, -0.45]`
   bootstrap seed is replaced: `apply_worldspace_weather` now seeds the initial
   resources from `compute_sun_arc(bootstrap_hour, tod_hours)` — the same model
   `weather_system` runs each frame. No separate *translate_sun* / *SunModel*
   resource was added — that would be ceremony (same call as step 2): the sun
   model is `compute_sun_arc` (consumer) + `tod_hours` (canonical input) + the
   tilt constant. 410 tests green.
5. ~~**Weather + cell lighting**~~ — **done as part of step 3 (2026-06-02).** The
   WTHR→`WeatherDataRes` decode is `translate_weather`; the WTHR→`CellLightingRes`
   exterior day-slot decode is `translate_exterior_cell_lighting`. The *interior*
   XCLL→`CellLightingRes` path stays in the parser tier (already canonical); a
   `translate_cell_lighting` boundary for it is deferred until an exterior XCLL
   lighting-override consumer exists.
6. **LOD model (§5)** — distant **object** LOD. **First cut done (2026-06-02):**
   - Q2/Q3 verification closed: extracted real vanilla Skyrim `.btr`/`.bto` and
     confirmed they are NIFs (BSVER 100 / v20.2.0.7) that **parse + yield geometry
     through the existing pipeline** (`.bto` → 5 meshes, `.btr` → 1 mesh). The
     `.bto` is **world-absolute** (mesh `translation` already in engine-aligned
     world coords — verified to match the full-detail / terrain-LOD placement), so
     sub-meshes spawn directly at their import transform, no per-quad offset.
   - `byroredux/src/cell_loader/object_lod.rs`: pure quad addressing
     (`object_lod_archive_path`, with `quad_origin` now shared from
     `byroredux/src/cell_loader/lod_support.rs`; unit-tested against the real filenames)
     + `stream_object_lod_blocks` — a streaming ring (mirroring `terrain_lod`)
     that, for Skyrim/FO4 worldspaces, resolves
     `meshes\terrain\<world>\objects\<world>.<level>.<x>.<y>.bto` from the BSA,
     imports it, and spawns each sub-mesh as an `IsLodTerrain` entity (no BLAS
     at spawn, ordinary static draw, shared object atlas). Reuses the existing `IsLodTerrain`
     marker + draw path rather than duplicating one. Quads load only **outside**
     the full-detail ring, so no resident full model conflicts (the runtime half
     of the VWD rule, without needing the flag yet).
   - Wired into both stream sites (bootstrap + per-frame) via a new
     `WorldStreamingState.object_lod_blocks`. **Live-verified on Skyrim Tamriel:**
     `+77 .bto quads loaded`, entities 2552→5501, draws 1190→2866, 30f @ 154 fps,
     no parse/upload errors.

   **Distant terrain `.btr` done (2026-06-19, M35):**
   `byroredux/src/cell_loader/terrain_lod_btr.rs` loads the games' prebaked
   per-quad `.btr` terrain meshes (Skyrim+/FO4) as a *source upgrade* inside
   the existing terrain-LOD ring. Level-4 `.btr` quads align 1:1 with the
   4-cell synth blocks, so `terrain_lod::spawn_lod_block` produces **either** a
   textured `.btr` block **or** a heightmap-synth block per coordinate (never
   both → no double-draw/z-fight); `.btr` is chosen only for fully-distant
   blocks (`hole_mask == 0`), with synth handling boundary holes, missing
   `.btr`, and older games. **Real-data finding (verified, not the doc's
   guess): `.btr` is NOT world-absolute like `.bto`** — every `.btr` at any
   level is a normalized quad-local mesh (constant `X∈[0,4096]`, `Z∈[-4096,0]`,
   identity transform); placement scales the horizontal footprint by the LOD
   `level` (cells/quad) and offsets to the quad's SW world corner, heights
   absolute (`btr_local_to_world`, unit-tested). Live-verified on Skyrim
   Tamriel (grid 2,-4): `+574 LOD blocks spawned (544 prebaked .btr / 30
   synth)`, 0 parse/bake/upload errors, per-quad diffuse resolved from
   `Skyrim - Textures7.bsa`. The LOD-ring log now reports the `.btr`/synth split.

   **Deferred follow-ups** (clearly de-risked now): coarser LOD bands (8/16/32 —
   both terrain + object LOD load level 4 only); the **VWD / "Has Distant LOD"
   record-header flag** to cull full models at finer-than-quad granularity
   (today's actual-resident-cell footprint rule avoids the conflict at whole
   quad granularity);
   `.btr` per-quad **normal map** (`_n`/`_msn` DDS) — wired #2371, and
   **model-space since #4632**: every normal-mapped `.btr` shape authors
   `Model_Space_Normals` (census, zero exceptions), the authored bit rides
   into the canonical `Material` at the translate boundary, and the bound
   DDS's own format decides the z channel (`resolve_msn_z_source`); the
   `PlacementLodProvider` for Oblivion/FO3/FNV (`DistantLOD\*.lod` →
   `_far.nif`).

   **Object/terrain LOD atlas texturing fixed (2026-06-19, M35):** the
   object-LOD atlas (`<world>.objects.dds`) and the per-quad `.btr` terrain
   diffuse both live in `Skyrim - Textures7.bsa`, and the `.btr`/`.bto` meshes
   in `Skyrim - Meshes1.bsa` — none of which the old numeric-sibling auto-loader
   pulled in, since it bailed on any digit-suffixed archive (`Textures0` ⇒ no
   siblings). Root cause of the "atlas often unresolved → LOD untextured"
   symptom (the path/format were always correct; the atlas is a 2048² 32-bpp
   R8G8B8A8 DDS the parser handles). Fixed by teaching `open_with_numeric_
   siblings` (asset_provider.rs) that a `…0`-suffixed archive is Skyrim's
   zero-based series START → auto-load `…1`..`…9`. The minimal `Meshes0` +
   `Textures0` invocation now textures distant terrain + objects with no
   explicit archive list (live-verified: `+Meshes1` + `Textures1..8`
   auto-opened, 544 `.btr` / 75 `.bto` quads, 0 LOD-atlas missing-texture
   warnings).

   Note: no `LodProvider` trait / `WorldLodRes` was introduced. `terrain_lod` is
   already a clean self-contained provider fused to streaming-ring reconciliation;
   wrapping both it and `object_lod` in a trait would be forced ceremony (the
   steps 2/4 reasoning). The two stream functions ARE the per-game providers; the
   renderer's single `IsLodTerrain` draw path is the single source of truth.

Steps 1–5 are refactors that pay down the scattered-quirk debt; step 6 is the new
rendering capability the user asked for, built on the boundary the earlier steps
establish.

7. **Loading continuity (§5.6)** — **first four cuts done (2026-07-27).**
   Interactive exterior entry is foreground-first: the center cell blocks as one
   coherent transaction and the rest of the radius applies through the worker.
   Bootstrap and steady state share request, import, exterior setup, and REFR
   machinery; deterministic `--bench-frames` runs retain full-radius blocking.
   Terrain, `.bto`, and placement LOD share one closest-first reconciler:
   interactive work runs only on full-detail-idle frames at two attempts per
   provider, while stale geometry is reclaimed immediately. Steady-state
   full-detail apply now uses one 4 ms cooperative deadline across per-NIF
   finalization, per-synthetic-reference spawn, and per-NPC top-level NIF
   assembly, with resumable cell roots and cancellation. Follow-ups: split
   atomic terrain/precombine/static-placement GPU work, bring LOD under the
   measured deadline, and reuse providers across door transitions.

---

## 8. Tooling (proposed)

- `env.dump` debug-server command — print the live `SkyParamsRes` /
  `WeatherDataRes` / `CellLightingRes` / `SunModel` for the current worldspace
  (the runtime analogue of NIFAL's `material_dump.rs`).
- `lod.rings` debug command — visualise active `WorldLodRes` bands + instance
  counts per band (validate the LOD selector without a screenshot).
- A per-game environment golden in the runtime audit baselines
  (`.claude/audit-baselines/runtime/`) — sky/sun/water values per worldspace, so
  the boundary refactors (steps 1–5) are provably behaviour-preserving.

---

## 9. Resolved questions (research pass, 2026-06-02)

### Q1 — sun-path latitude/tilt → **no authored source exists; the model is ours to define**

Verified against the CLMT/WRLD parsers and the Gamebryo reference SDKs:

- **CLMT** (`crates/plugin/src/esm/records/climate.rs`) carries WLST (weather
  list) and — since #5363 — Starfield's WSLT seasonal table (rows referencing
  WTHS records; 26 of vanilla SF's 47 climates author only WSLT), FNAM (sun
  texture), and TNAM = `[sunrise_begin, sunrise_end,
  sunset_begin, sunset_end]` in 10-minute units (bytes 4–5, volatility/moon, are
  read-and-dropped). **No sun angle, latitude, or path data.**
- **WRLD** carries climate/parent/bounds/water/music/map/flags — **no latitude.**
- **Gamebryo engine has no astronomical model.** v2.x CoreLibs (our target games'
  lineage) has *no* sky/sun subsystem at all — the sun is just a directional light
  positioned by Bethesda's proprietary game code we don't have. v3.x added
  `NiEnvironment`, but it positions the sun from a **fixed two-angle (azimuth +
  elevation) authored model** driven by **artist-keyframed time-of-day curves**
  (`NiTimeOfDay`) — grep for `latitude|declination|tilt|orbit|equinox|solar`
  across the v3.2 sky/atmosphere/TOD stack returns **zero hits**.

**Conclusion:** `#1019`'s premise ("read a per-worldspace latitude field") is
**false** — there is nothing to read. The sun-path is engine-defined. Two
defensible designs, both lineage-faithful: (a) the Gamebryo-3.x approach — an
engine azimuth/elevation curve keyed to `tod_hours` (what `compute_sun_arc`
already approximates); or (b) a real solar model with an *engine-chosen*
per-worldspace latitude constant (a deliberate addition beyond the lineage, for
physically-plausible seasonal/latitude variation). Either way the value is **our
constant**, set in the translate boundary — not a parse. The current `z = 0.15`
tilt is a legitimate placeholder for (a); pick the final number deliberately, not
from a (nonexistent) field.

### Q2 — terrain/object LOD container + naming → **confirmed (`.btr`/`.bto` are NIFs)**

(Sources: niftools/nifskope#17, OpenMW MR 4376, dyndolod.info, xEdit `wbLOD.pas`.)

- `.btr` (terrain) and `.bto` (object) are **renamed NIF files** — parse with the
  existing NIF parser after registering the extensions. Internal block flavour:
  Skyrim LE classic `NiTriShape`; SE/FO4 `BSTriShape`/`BSSubIndexTriShape`
  (**MEDIUM** confidence — verify against real `.bto` when implementing).
- Naming is **level-first**: `<World>.<level>.<x>.<y>.btr/.dds` where
  `level ∈ {4,8,16,32}` = cells-per-quad and `x`/`y` = SW-corner cell. (My initial
  `<World>.<x>.<y>.<level>` guess was wrong.) Terrain normal sibling = `_n.dds`.
- `LODSettings\<World>.lod` is a **16-byte binary**: SW cell X, SW cell Y, stride,
  LOD-level-min (4), LOD-level-max (32).
- Object atlas: `Textures\Terrain\<World>\Objects\<World>.Objects.dds`
  (`00`/`01`… suffixes on overflow).
- **Old games are a different scheme** (see §5.2 `PlacementLodProvider`): distant
  terrain `Meshes\Landscape\LOD\*.nif` + `_lod` textures; distant objects per-cell
  `DistantLOD\<World>_<x>_<y>.lod` placement lists → `_far.nif`.

### Q3 — object-LOD runtime authority → **resolved: prebaked assets, not MNAM**

(Sources: Sheson/DynDOLOD author on STEP forum, DynDOLOD Reference, UESP STAT
format, corroborated by OpenMW. The decisive runtime claim is confirmed by two
independent lineages — HIGH confidence.)

- **Skyrim+/FO4:** distant objects come **strictly** from the baked per-quad
  `.bto` macro-meshes, selected **by filename** (level + quad X/Y). STAT `MNAM`
  (4 LOD model paths × 260 B = 1040 B) is **generation-time input to the offline
  baker only — the engine never reads it at runtime.** The one runtime base-record
  signal is the **VWD / "Has Distant LOD" flag**, used to **cull the full model**
  in the LOD ring (prevents full-mesh + LOD-mesh z-fighting). My doc's earlier
  guess ("both per-STAT MNAM and baked `.bto` at different bands") was **wrong** —
  it is strictly the baked `.bto`.
- **Oblivion:** the per-object model — runtime reads `DistantLOD\*.lod`
  placement lists and instances individual `_far.nif` meshes. No atlas, no
  combined mesh. **Correction (FO3-D4-01/#2086, 2026-07-18):** this research
  entry originally claimed the scheme was shared across "Oblivion/FO3/FNV" —
  it was reverse-engineered and validated only against Oblivion's `.lod`
  corpus (see the #1726 write-up below). A direct probe of every real FO3/FNV
  vanilla archive found **zero** `distantlod\` files, so FO3/FNV do not ship
  this scheme, and the engine gates `PlacementLodProvider` to
  `GameKind::Oblivion` only. (The same probe's further conclusion — that
  FO3/FNV ship no distant-object scheme at all — was falsified by #3321:
  they ship the `blocks\` combined-quad scheme, see §4 and §5.2.)

This is why §5.2 splits into `CombinedLodProvider` (Skyrim+/FO4) and
`PlacementLodProvider` (older) rather than a single unified path, and why §5.4
records that neither NIF LOD nodes nor STAT MNAM are needed for runtime LOD.

#### `DistantLOD\<World>_<x>_<y>.lod` binary format → **RESOLVED (#1726)**

Reverse-engineered 2026-06-23 against all **9889** vanilla `.lod` files in
`Oblivion - Meshes.bsa` (`distantlod\`). The layout is a **structure-of-arrays
per base-object group** (the per-entry fields are split into parallel blocks —
a naive array-of-structs reader misreads any `count > 1` group):

```text
u32  num_groups
per group:
  u32  base_form_id            // STAT/etc. base record this LODs
  u32  count                   // number of placements of that base
  count × Vec3<f32>  position  // Bethesda Z-up world units
  count × Vec3<f32>  rotation  // Euler radians, Z-up (zero in vanilla)
  count × f32        scale     // PERCENT — divide by 100 → multiplier
```

Validation: the SoA layout consumes **9888/9889** files exactly (the lone
outlier is `toddland`, the CS tutorial world, whose LOD data is degenerate —
the parser errors on it and the streaming ring skips it); all rotations are
within ±2π rad; all scales positive. Positions confine to the single cell
named by the file, so the files are **per-cell** (the streaming ring is a
per-cell Chebyshev ring, not the `.bto` quad ring). The base record's model is
resolved via `record_index.cells.statics`; the distant mesh is that model with
`.nif` → `_far.nif` (130 such entries in the Oblivion meshes BSA). The spawn
reuses the proven `object_lod` import path (`parse_nif` → `import_nif_scene` →
`upload_scene_mesh_global_only` → `IsLodTerrain`), composing each placement's
world transform with the `_far.nif`-local TRS. **Visual verification is pending
an Oblivion exterior smoke test** (a Vulkan device + on-disk Oblivion data, out
of `cargo test` scope — same as the `.bto` provider).

### Still requires real-data verification (before step 6 implementation)

1. Exact `BSTriShape`/`BSSubIndexTriShape` block layout inside per-game `.bto`
   (Q2, MEDIUM) — dump one real `.bto` from Skyrim.esm's BSA.
2. Exact byte offsets/widths of `LODSettings\<World>.lod` and the MNAM
   260-byte-per-entry trailing field (only if we ever build our own baker).
3. The final sun-tilt value/model for Q1 (an engine decision, not a lookup).
