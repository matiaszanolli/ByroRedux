# SKYAL — Sky Abstraction Layer

**Status: PARTIAL (2026-10-20).** Shared sky evaluation, volumetric clouds,
the sky cubemap, and GGX-prefiltered reflection mips are implemented.
Clouds and local fog/combustion now share the phase-function and slab
integration implementation. Diffuse sky irradiance now comes from the baked
sky; weather-driven cloud morphology and a palette-preserving atmospheric
approximation are implemented. Since 2026-10-20 the sky composites far to
near — celestials, the games' own cloud textures on a 9 km upper shell, the
low volumetric deck — with physical aerial perspective (§2.4), the deck
decides coverage per column, and surfaces receive position-dependent cloud
shadows instead of a weather-wide sun dimming (§2.5). A full atmospheric LUT
and explicit authored cloud taxonomy remain unfinished. See §3.

Sibling of [NIFAL](nifal.md), [EXAL](exal.md), [PHYSAL](physal.md),
[WATAL](watal.md), [CHARAL](charal.md). SKYAL sits **downstream of EXAL**:
EXAL already translates per-game WTHR/CLMT into the canonical
`SkyParamsRes`, so everything here is game-agnostic by construction. Do
not add a per-game branch to any of it — that is what the EXAL boundary
is for (see *feedback_format_translation*).

---

## 1. Why this layer exists

### 1.1 The measured defect

Skyrim SE, Tamriel 5,-24, weather `SkyrimCloudy`, deterministic capture
(`--camera-pos 5000,10500,-49000 --camera-forward 0.2,0.15,-1.0
--bench-frames 180 --screenshot`), reproducible run-to-run to a mean of
0.078/255.

| Quantity | Authored (WTHR) | Rendered (pre-fix) |
|---|---|---|
| zenith RGB | `0.161, 0.380, 0.459` | `0.572, 0.822, 0.914` |
| zenith R/B (hue) | 0.35 | 0.81 |
| zenith→horizon gradient | large | ~4% |

The sky was a flat near-white wash. Decomposition through the
`composite_term` debug view (pre-bloom, pre-tonemap, linear) isolated it:

* pre-bloom `(0.335, 0.477, 0.539)` — **matches the analytic prediction**
  `mix(horizon, zenith, sqrt(sin(elev)))` for that view direction, i.e.
  the sky assembly was correct;
* post-bloom `(0.572, 0.822, 0.914)` — a flat **1.71×** on all three
  channels.

Bloom had no bright-pass anywhere in its chain. Over a large uniform
region a bloom pyramid's "local blurred average" converges to that
region's own value, so `scene += bloom * BLOOM_INTENSITY` degenerates
from a highlight glow into a **pure gain** — and the sky is the largest
uniform bright region an exterior frame has. ACES then compressed the
result into its shoulder, which is what destroyed the gradient and the
hue. The sky was not too bright; it was being multiplied into the part of
the curve that cannot represent it.

**Fixed** (`62a09fd9`) by a Karis/Jimenez soft knee at the pyramid seed.
Same capture after: `(0.424, 0.550, 0.591)`, a 1.01× bloom gain. See
`BLOOM_THRESHOLD` in `shader_constants_data.rs` for the constants and the
deliberate emissive trade-off.

### 1.2 What is still wrong

Fixing the gain does not make the sky good, because the sky *model* is a
two-colour vertical lerp:

* **No atmosphere.** `mix(horizon, zenith, sqrt(t))` cannot produce a
  real sky. There is no Rayleigh/Mie separation, so no sun-relative
  azimuthal variation at all: the sky is identical 180° away from the sun
  as toward it.
* ~~**Clouds are UV-projected planes.**~~ Up to four WTHR cloud textures
  were projected onto an infinite plane (`dir.xz / dir.y`), streaking
  toward the horizon behind a `smoothstep(0, 0.12, elevation)` fade.
  **Resolved:** the volumetric deck (§2.3) is the low cloud body and the
  textures sit on a curved upper shell behind it (§2.4).
* **Reflections and GI never see the sky.** `raytrace.glsl`'s miss
  returns `skyTint * 0.5 + sceneFlags.yzw * 0.5` — a single flat colour.
  Every sky reflection and every sky-lit indirect bounce in the engine is
  currently a uniform blob, regardless of where the sun is or what the
  clouds are doing.

---

## 2. Architecture

```
EXAL (per-game WTHR/CLMT)  →  SkyParamsRes  →  SkyDome  →  sky_radiance()
                                                              │
                                            ┌─────────────────┴──────────────┐
                                            │                                │
                                   background pixel                   sky cubemap bake
                                   (composite.frag)                   (sky_cube.comp)
                                                                             │
                                                    ┌────────────────────────┼─────────────┐
                                                    │                        │             │
                                              RT miss / GI          rough reflections   ambient
                                             (triangle.frag)         (prefiltered mips)   (SH)
```

### 2.1 Shared sky — LANDED (`b7abdaa5`)

`shaders/include/sky.glsl` holds the one implementation, parameterised by
a `SkyDome` value rather than a uniform block, because the consumers do
not share a descriptor set. Verified behaviour-identical to the inlined
original: mean 0.0122/255 final, 0.0262 pre-bloom, against a 0.0777
noise floor.

`sky_dome.rs` guards the seam's one silent failure mode: GLSL neither
zero-initialises a local struct nor warns about a field a builder forgot,
so a missed field is undefined data, not a diagnostic.

### 2.2 Sky cubemap — LANDED

**Why a cubemap rather than calling `sky_radiance` from the RT path.**
Three independent reasons, in increasing order of weight:

1. Cost: one evaluation per texel (6 × 128² ≈ 98k) instead of per ray.
2. Prefiltering: mip level selects roughness for glossy reflections;
   there is no other way to get that from an analytic sky.
3. **It is what makes volumetric clouds affordable at all.** A raymarched
   cloud layer cannot be evaluated per RT ray or per background pixel.
   Baked once per frame into a cubemap, it can.

There is also a hard plumbing reason: `triangle.frag` binds the bindless
arrays at **set 0**, `composite.frag` at **set 1**. `include/sky.glsl`
declares `textures[]` at set 1, so it cannot simply be included into
`triangle.frag`. A cubemap is one `samplerCube` sample with no sky code
and no set conflict.

**Shape.**

* `R16G16B16A16_SFLOAT` cube, 6 faces, 128² (tunable), `CUBE_COMPATIBLE`,
  with a mip chain for roughness prefiltering.
* Two views: `TYPE_2D_ARRAY` (storage, for the bake) and `CUBE`
  (sampled). `GpuImageDesc` needs a `flags` field and a `color_cube`
  constructor — extend it, do not add a second image path.
* `sky_cube.comp`: dispatch `(N/8, N/8, 6)`, one invocation per texel,
  `imageStore(skyFaces, ivec3(x, y, face), vec4(sky_radiance(dome, dir), 1))`.
* Bound at **scene set 1 / binding 20**, not into the `cubemaps[]`
  bindless array. The bindless route was rejected: `TextureRegistry`
  entries own their `Texture`, so an externally-owned per-frame view would
  need a new ownership kind threaded through the destroy path *and* would
  have to respect the fence-gated descriptor-write protocol (#92 / #2715).
  Binding 20 follows the `aoTexture` / `depthHistoryTex` precedent — a
  renderer-owned per-frame image written into the scene set once at init —
  which is simpler and has no ownership ambiguity.
* `GpuCamera::exterior_sky_tint`'s previously-reserved `w` lane carries a
  **ready flag**. The bake is optional (VRAM pressure) and binding 20 is
  PARTIALLY_BOUND, so consumers must gate on the flag rather than on the
  binding existing.
* The bake needs **two** descriptor sets: its own, plus the bindless array
  at set 1, because `include/sky.glsl` samples the WTHR cloud layers and
  the CLMT sun sprite by index. The bindless layout's `stageFlags` also
  had to gain `COMPUTE`. Both are accepted by the shader compiler and
  rejected at pipeline creation
  (VUID-VkComputePipelineCreateInfo-layout-07988) — validation-layer-only
  failures, invisible to `cargo test`. Both were hit for real.

**Face mapping** — derived from the Vulkan spec §16.5.4 cube-map face
selection table by inverting it (`|ma| = 1`, `u = 2s-1 = sc`,
`v = 2t-1 = tc`), not guessed:

| face | major axis | direction from (u, v) |
|---|---|---|
| 0 | +X | `( 1, -v, -u)` |
| 1 | -X | `(-1, -v,  u)` |
| 2 | +Y | `( u,  1,  v)` |
| 3 | -Y | `( u, -1, -v)` |
| 4 | +Z | `( u, -v,  1)` |
| 5 | -Z | `(-u, -v, -1)` |

**Consumers, in the order they should be wired:**

1. `raytrace.glsl` miss — replaces the flat `skyTint * 0.5 + ambient *
   0.5`. Largest visible win; reflections and sky GI become real.
2. `lighting.glsl`'s bounded-path escape — same substitution.
3. Rough reflections via prefiltered mips.
4. Diffuse ambient via an irradiance projection, replacing the
   hand-rolled `sceneFlags.yzw` term.

The **background stays analytic**. A 128² face cannot represent a sharp
sun disc, and the background pixel can afford the full evaluation. Once
volumetric clouds exist, the background samples the cubemap for the cloud
layer and keeps the disc analytic on top.

### 2.3 Volumetric clouds — LANDED, VISIBLE (`564d0d2f`, `9ac8a929`, `5d5d6ddd`)

`include/clouds.glsl` is the cloud body `sky_radiance` paints, so the
composite background (per clear-depth pixel) and the sky-cube bake (per
texel) draw the same clouds. It replaced the 2D procedural FBM body in the
same slot, on the same coverage lane. Ray-traced rays never march it; they
sample the baked cube.

**Shape** follows Schneider & Vos, "The Real-Time Volumetric Cloudscapes of
Horizon: Zero Dawn", SIGGRAPH 2015: a spherical-shell layer (1.5-5 km),
Perlin-Worley base remapped by coverage (subtracted, not multiplied),
Worley edge erosion, and a height gradient. The density volumes are the
cloud deck's own (`vulkan/cloud_noise/generate.rs`, since Phase 1 of §2.6;
before that, fog's two), uploaded once into a context-owned
`CloudNoiseVolumes` that both consumers bind. Composite is mandatory,
rebuilt on resize, and not PARTIALLY_BOUND, so the volumes can belong to
neither pipeline.

**Lighting** follows Hillaire 2016, "Physically Based Sky, Atmosphere and
Cloud Rendering in Frostbite" (SIGGRAPH 2016 PBS course notes):

| Term | Value | Source |
|---|---|---|
| Phase | two-lobe HG, g0 0.8, g1 -0.5, blend 0.5 | Hillaire slides 36/38 |
| Ambient | sky mean over both hemispheres, exact for this sky gradient (2/3, 5/6) | Hillaire §5.5.1 |
| Integration | energy-conserving analytic slab | Hillaire §5.6.3 |
| Multiple scattering | N = 3 octaves: scattering × aⁿ, extinction × bⁿ, eccentricity × cⁿ | Hillaire §5.8 Eq. 19-20 (after Wrenninge et al. 2013); N from Fig. 40, its "exaggerated" setting, the owner's choice (§2.6.6) |
| a, b, c | 0.5 each | **No primary citation.** Skybolt's open-source value, adopted with the project owner's sign-off (2026-09-13). Satisfies a ≤ b. |
| Extinction | 0.12 m⁻¹ at density 1, albedo 1 | Top of the cumulus range, Hess, Koepke & Schult 1998, as cited in Hillaire §5.2 |
| Powder | `1 - exp(-2d)` on the sun term, d the optical depth toward the sun, weighted `(1 - cos θ) / 2` toward views away from the sun | Schneider & Vos 2015 slide 62 for the term and k = 2. **The weight is tuned**: slides 66-67 leave the gradient unspecified. An artistic approximation, not physics (§2.6.6) |

**Calibration.** The sun term is `SkyParams::sun_illuminance`, the same
`compute_directional_upload` value surfaces are lit by — not the sun-disc
colour times its raw 0-4 scale. This engine's diffuse compensates the
BRDF's 1/π, so a white surface facing the sun has radiance E. Hillaire
states a dense cloud "should converge to what an opaque diffuse surface
would look like". Any normalised phase averages 1/(4π) over the sphere,
so matching the white surface on average fixes K = 4π / Σaⁿ. The phase
keeps its angular shape: the silver lining exceeds E, the sun-away side
falls below it.

Before calibration the clouds rendered darker than the sky in every
measured case (luminance 0.21-0.31 against 0.525): single scattering with
a normalised phase was lit by a sun far too weak relative to the
LDR-authored WTHR sky.

**Sampling.** Both marches were aliasing at the sourced extinction:

* View march: Schneider's adaptive scheme (slides 74-80). Cheap base-shape
  samples run at `ray_length / mix(128, 64, dir.y)` until the iso-surface.
  The march then steps back once, never behind what a full sample has
  covered, and takes full samples of one mean free path at the local
  density, capped at half the cheap step. Short of the cheap sample that
  found the cloud, an empty full sample advances a quarter of a cheap step;
  past it, a whole one, back in cheap mode (§2.6.6). The iteration bound of
  512 is derived and never truncates. The fixed 48-step march it replaced
  had optical depth ~9 per step. Pinning the jitter to 0.5 turned the grain
  into terraces, which proved the steps — not the upscaler — were the
  cause.
* Self-shadow march: six samples (Schneider slide 89), spaced
  geometrically (Hillaire §5.5.2) from one mean free path out to where the
  sun ray rises above the highest cloud of this sky (`cloud_ceiling`). The
  six even 583 m steps it replaced produced the flat cyan-grey undersides
  that had been blamed on the two-octave limit.

**Cost** before Phase 1 of §2.6 (§2.6.6 has the current figures), at
1280×720 render: `gpu_composite` ~1.2 ms on a cloud-filled
view and 0.7-1.2 ms over terrain (large run-to-run variance);
`gpu_sky_cube` ~0.1 ms before the cloud-shadow bake existed. With it
(2026-10-21, RTX 4070 Ti, TAA, FNV, sun up, coverage 0.4): `gpu_sky_cube`
0.21-0.23 ms inclusive, of which the nested `gpu_cloud_shadow` bracket is
0.034 ms, the same in an interior as in an exterior since the map is fixed
size (#6316). Re-read across the bench-of-record's 75 runs (`BENCH_stepped-camera_d9a201c71.tsv`,
five scenes, all interior or enclosed): `gpu_cloud_shadow` is 0.034 ms in every one. Gating the bake
off in interiors was weighed and not done (#6316): it would save at most that 0.034 ms, about 0.3 %
of an 11 ms frame, and an interior still needs the camera column for the portal sun. The march scales
with pixel count, so the worst view at 4K is roughly 10 ms.

Still open:

* ~~Faint horizontal striation in undersides~~ — **resolved.** Fixed
  light-sample distances were sweeping through the noise field. Each
  sample now slides within its geometric cell by `ratio^(jitter − 0.5)`,
  relying on temporal jittering as Hillaire §5.5.2 does; the bake passes
  jitter 0.5, so its offset is zero. Row striation on the reference crop
  dropped from 0.182 to 0.136; edge high-frequency energy from 0.72 to 0.64.
* **Cloud type** (stratus / cumulus / cumulonimbus). The height profile and
  shape follow a type state (`SkyWeatherParams::cloud_type`, §2.6.6), which
  the translate step still fills with the old storm weight turned round
  (`cloud_type_from_weather`). Choosing it from weather signals is Phase 2 of
  the [Cloud Styles PRD](../prd/cloud-styles.md) (#7941).
* ~~**Coverage mapping provenance.**~~ **Documented as an engine choice
  (W3.14 census, 2026-09-18).** Coverage is `SkyDome::weather_aurora.z`,
  derived in `env_translate::fog_coverage_from_weather` as a fixed
  0.86 / 0.80 / 0.70 / 0.40 / 0.55 per classification flag. The census
  (`crates/plugin/examples/weather_coverage_census.rs`) established that
  no authored scalar exists to derive it from: the 2D engines' coverage
  emerged from the cloud textures' own alpha channels multiplied by the
  JNAM per-layer brightness multipliers, which do not reduce to a scalar
  (32 of 84 `Skyrim.esm` weathers author no JNAM at all; the 16 authored
  `pleasant` records average a max-layer alpha of 0.99 — the one weak
  directional signal is their layer-0 mean of 0.78 vs 1.0 elsewhere).
  Retuning the constants against that signal would be a guess; the
  mapping stands as a defensible engine value like `SUN_SOUTH_TILT`,
  with the texture-alpha provenance recorded here as its citation.
* **Noise shape frequencies** (`CLOUD_BASE_NOISE_FREQUENCY` 0.00008 /
  `CLOUD_DETAIL_NOISE_FREQUENCY` 0.0009 per metre, `shader_constants_data.rs`)
  predate the sourced pass and are not yet justified.
* **In-shader cloud-shape literals are uncited** (#4314, 2026-09-14 audit
  D18-03; re-confirmed 2026-09-23). Schneider & Vos's height-gradient
  discussion states no breakpoints:
  * `cloud_height_gradient`'s four breakpoints per type;
  * erosion strength `erosion * 0.45`, its sheet share `0.4`, and the
    erosion height blend `local_height * 3.0`.
  These shape silhouettes; treat them, and the `CLOUD_*` shape values of
  §2.6.6, as engine-tuned values pending a citation, not as reference values
  from the paper. The carried-over 2D literals (tint `0.45`/`0.08`, alpha
  `0.78`/`0.96`, horizon fade `0.015/0.16`) ARE verbatim from the
  pre-volumetric `composite.frag` body and stay cited by that provenance.
* **Rendered-march acceptance is manual** (2026-09-19): unit tests pin the
  coverage → density source shape and `m-exteriors.sh cycle` only image-healths
  its PNGs — no gate checks a cloud invariant in pixels, so the cloudscape
  verdict is human-only (EXT-D7-2026-09-19-06 item 3).

### 2.4 Far-to-near composite, upper cloud plane, aerial perspective (2026-10-20)

**Order.** `sky_radiance` composites far to near, each cloud layer by its own
transmittance: the clear sky (gradient, Rayleigh/Mie structure, sun glow) →
the sun disc, stars, moon and aurora → the **upper plane** → the **volumetric
deck**. Before, the deck was drawn first and the four WTHR textures were
painted *over* it, so the games' high layers sat nearer than 1.5 km cumulus,
and the disc, glow and night sky were dimmed by fixed shares (0.94 / 0.82) of
an accumulated alpha. Those factors are gone (`sun_visibility`,
`glow_visibility`, `sky_visibility` are pinned absent by
`cloud_layers_composite_far_to_near_over_the_celestial_sky`).

**Upper plane.** The authored layers are drawn on a spherical shell at
`CLOUD_UPPER_PLANE_ALTITUDE` = 9 km — the midpoint of the WMO high étage
(cirrus, 5–13 km in temperate regions), above `CLOUD_LAYER_TOP`. The shell has
no projection singularity: toward the horizon its UVs converge to
√(2R/h) ≈ 38 tile units, and at the zenith they equal the old plane's, so
`tile_scale` keeps its authored meaning. The analytic mip is
`0.5·log2(distance / altitude)`, which equals the old `0.5·log2(1/elevation)`
above ~3°.

**Aerial perspective.** Air between the viewer and a layer dims it and adds
in-scattered sky light in front of it. Extinction is Hillaire 2020's Earth
atmosphere (Rayleigh (5.802, 13.558, 33.1)·10⁻⁶ m⁻¹, 8 km; Mie 3.996·10⁻⁶ +
4.40·10⁻⁶ absorption, 1.2 km); the in-scattered colour stays the authored WTHR
sky's, so palettes are kept. The column integral is the closed-form Chapman
integral over a curved ground, `√(πRH/2)·[erfcx(x₀) − e^(x₀²−x₁²)·erfcx(x₁)]`,
with erfcx from Abramowitz & Stegun 7.1.26 / 7.1.14. It is within 0.02% of a
numerical integral through the true sphere at every elevation and cloud
distance (`chapman_column_matches_numerical_integration`); two approximations
tried first were 15–17% off at low elevations and were not adopted. The share
of the haze in front of a layer is `(1 − T(d)) / (1 − T(∞))` (single
scattering, uniform source).

The deck gets full aerial perspective at its opacity-weighted mean depth. The
upper plane gets only the air **beyond its zenith path**: the authored
textures and PNAM tints were made to be composited straight onto the authored
sky, so the air above an overhead view is already in them; applying it again
washed the games' cloud art out. Overhead the authored look is exact; toward
the horizon the extra air fades it into the haze — what the old 0.12 fade did.

**World anchoring.** `SkyDome::cloud_origin` carries the absolute camera
position in metres. Both marches look the noise up at camera-relative
position + origin and the upper plane's UVs include it, so clouds parallax as
the viewer moves and the shadows they cast stay put
(`the_cloud_field_is_world_anchored`).

**Creation-era layer selection.** Skyrim, FO4 and FO76 author 32 cloud layers
and a `NAM1` disabled-layer mask. The four drawn slots used to be layers 0–3
verbatim, which Skyrim disables whenever they hold legacy references:
`SkyrimCloudy` names `OblivionCloudCloudyUpper01.dds` and
`WastelandCloudHorizon01.dds` there (not shipped with Skyrim SE), with
`NAM1 = 0xEF9EF0FF` disabling 0–7, and authors its live decks at 8–11, 16, 21,
22 and 28 — so **no Skyrim sky drew any authored cloud**. The slots are now
the first four enabled, textured layers, carrying their own PNAM colours, JNAM
alphas and RNAM/QNAM speeds (`select_creation_cloud_layers`,
`creation_cloud_slots_skip_layers_disabled_by_nam1`). All 71 FO4 weathers
author `NAM1` too.

FO4 sunsets are therefore *less* vivid than before, by design: `CommonwealthClear`
authors its big streaked deck (`CloudsLower04_d`, layer 2) at alpha 0, and the
old 4-slot read of the 1,024-byte JNAM gave that layer layer 1's 0.75. The
muted lavender is the weather as authored (`fo4_jnam_alphas_use_the_eight_slot_stride`).

**Textured-layer drift cap (2026-10-26).** The authored scroll rates are UV per
second with no notion of altitude, so on the 9 km shell a legacy layer would
travel at up to ~1 700 m/s (Oblivion's layer 0: 0.0143 UV/s under a 0.075 tile
scale). `cap_cloud_layer_drift` (`systems/weather.rs`) bounds every textured
layer to `CLOUD_LAYER_MAX_DRIFT_M_PER_S` = 20 m/s of ground drift, scaling the
scroll vector down and keeping its heading. The ground speed of a scroll `s` is
`s / tile_scale * CLOUD_UPPER_PLANE_ALTITUDE`, so the cap on the UV rate is
`tile_scale * 20 / CLOUD_UPPER_PLANE_ALTITUDE`; a layer with no texture is left
alone. The 20 m/s is a calibration chosen with the user ("near real life"), **not
an authored value**: it silently overrides the WTHR scroll rate, so an authored
rate that does not match the rendered motion is this cap, not a decode bug.
Rationale and measurements: [`watal.md`](watal.md) (the "sky layers are capped"
paragraph).

**The volumetric deck drifts at the same figure (2026-11-11).** User report: the
volumetric clouds never moved. `cloud_wind_offset` advected the field by
`time * 0.00002` in base-lookup units, which is 0.25 m/s at full wind. A scan of
every master's WTHR `DATA` byte 0 puts the vanilla medians at 25 (Oblivion,
Skyrim), 50 (FO3, FNV) and 115 (FO4), so the deck travelled 2-5 cm/s and read as
frozen. The 20 m/s cap moved into the renderer as `CLOUD_MAX_DRIFT_M_PER_S`
(`shader_constants_data.rs`; `weather.rs`'s cap now aliases it), and the deck
now reaches it at full wind: 2 m/s at the Oblivion/Skyrim medians, 4 m/s at
FO3/FNV's, 9 m/s at FO4's, 14 m/s in the strongest non-FX storms (byte ~178).
The Creation Kit documents wind speed only as a unitless 0-1, so the mapping is
this calibration, not a decoded unit. Two more defects in the same term were
fixed with it:

(The heading itself, #7808: `WTHR DATA[17]` is a byte over the whole circle, so
the translation scales it by 360/256. Skyrim and Fallout 4 author it; the other
games keep the worldspace-name fallback. Which world axis 0° names is not
established.)

* **Direction.** The offset was *added* to the lookup, which moves the pattern
  toward `-direction`, upwind of the grass, trees and water that follow
  `WindField::direction` (#4729). `cloud_field_xz` now subtracts it.
* **One body.** The erosion took its own `wind_offset * 3.0` in detail-lookup
  units. At 11.25x the base frequency that slid the eroded edges through the
  body at 73% of its speed. Every lookup now scales the one displaced
  coordinate, so the weather map, the base shape and the erosion move together.

The displacement is in the fair-weather frame and not scaled by
`morphology.x`. That scale changes continuously through a weather transition,
and scaling the accumulated displacement would sweep the field by kilometres
after an hour. The cost is that a full-storm deck (scale 0.58) travels 1.7x its
wind. Pinned by
`sky_dome::tests::the_cloud_deck_drifts_downwind_in_metres_as_one_body`.

**The drift is integrated on the host (2026-11-15, #6939).** The wind term had
the same hazard: the shader computed the current wind times the session time,
so any change of wind speed or direction moved the whole deck (and its shadow
bake) by the change times the session time, about 14 km for a 0.1 -> 0.5 change
after 30 minutes, past the 12.5 km base period. `advance_deck_drift`
(`systems/weather.rs`) now adds each frame's step to `CloudSimState::deck_drift_m`
(f64, surviving interior visits like the textured scroll), wrapped at
`CLOUD_DECK_DRIFT_WRAP_M` = 50 km, a whole number of both noise periods (4 base,
45 detail). The host packs X into `weather_wind.w` and Z into `cloud_origin.w`,
the two free lanes, so no struct layout changed; `cloud_wind_offset` reads them.
Pinned by `deck_drift_tests` and `sky_dome::tests::wind_consumers_match_the_host_packing`.

The deck starts at a session-seeded position in that periodic field, rather
than always showing the same formation at a given location. Set
`BYRO_CLOUD_SEED` to an unsigned integer for repeatable captures. The state
survives cell transitions. Cloud-altitude drift is 10 m/s in calm surface
weather, rising linearly to 20 m/s at full authored wind; it follows the
resolved worldspace wind direction, including the legacy fallback. This is an
engine choice, not a measurement of the game's authored upper-air wind. The
floor was 3 m/s until 2026-12-08, when the owner reported the sky as having no
motion; the 11 November paragraph above gives the figures from before either
floor.

**The deck changes shape (2026-12-08).** Drift alone slides a rigid field. The
3D noise now also rises through it: the base shape at 2 m/s and the edge
erosion at three times that, so edges churn faster than bodies. The weather
map does not rise, so a cloud keeps its place and footprint (as in Schneider &
Vos 2017, slide 45, where only the detail animates). The rise is vertical only,
so it cannot slide edges through the body, and is integrated on the host
(`advance_deck_evolution`, `CloudSimState::deck_evolution_m`), wrapped with the
drift. It reaches the shaders in `sun_illuminance.w`, so the march, the sky
probe and the shadow bake all see it. Both rates are engine choices, not
measured updrafts.

### 2.4.1 The game's temperature and mood are the base (2026-10-20)

The per-world colour temperature — FO3/FNV and every DLC author their own: the
Pitt's grey-sepia, Point Lookout's teal, Big MT's lavender, Dead Money's orange —
comes from the worldspace `INAM` image space plus each weather's per-time-of-day
IMAD, and from the weather's own sky and cloud colours (*environment_temperature_grading*).
Everything SKYAL adds sits on that base and must not re-colour it:

* **Aerial perspective is chromatically neutral.** The atmosphere's extinction is
  averaged over the three channels (`sky_air_terms`). A per-channel Rayleigh share
  (blue scatters ~6x red) tilted every distant layer toward blue — the Pitt's
  sepia deck turned lavender at low elevations — by re-colouring a palette that is
  authored, not simulated.
* **Volumetric clouds take their chroma from the authored cloud colour**
  (`cloud_authored_colour`): each layer's mean texture colour (a heavily blurred
  mip of its sprite) times its tint, weighted by mean opacity, so a hidden layer
  contributes nothing. The Pitt's sepia is in its cloud *textures*, not its tints,
  which is why the tint alone was not enough. Physical lighting sets the puffs'
  brightness and shading; the authored colour sets their chroma
  (`CLOUD_MOOD_CHROMA_WEIGHT` 0.75, so sunset and storm lighting still read).
* **Overcast-class coverage becomes a stratiform deck** (`cloud_morphology`'s
  `stratiform` term, zero up to `CLOUD_STRATIFORM_START` 0.55 so scattered skies
  are unchanged): continuous and deep, lit by the same authored sun and ambient.

Verified per DLC at noon against the pre-change build (Pitt, Point Lookout, Zion,
Big MT, Divide, Dead Money): each world's sky tint matches its baseline to a few
8-bit levels (e.g. Dead Money 172,112,61 -> 177,119,68).

### 2.5 Cloud coverage per column, and cloud shadows (2026-10-20)

**Per-column coverage.** Coverage used to be subtracted from the 3D base noise
at every height. A 3.5 km column through 3D noise crosses a dense value
somewhere almost always, so the deck was a near-total sheet overhead at every
coverage (Skyrim and FNV "pleasant" 0.40 skies, measured straight up). Schneider
& Vos decide coverage per column from a 2D weather map; here that map is one
horizontal slice of the base volume (`CLOUD_WEATHER_SLICE_W`), thresholded at
the host-computed quantile that makes a `coverage` fraction of columns pass
(`cloud_column_threshold`, packed in `weather_aurora.w`). Since Phase 1 of
§2.6 the map is the larger of two lookups of that slice at different
frequencies, and a column reaches full local coverage a fixed ramp above the
threshold instead of at the map's maximum. Within a column the
3D shape is remapped by the column's own coverage and scaled by it (Schneider,
GPU Pro 7: `base_cloud_with_coverage *= cloud_coverage`). `coverage` is now a
horizontal cloud fraction — the meteorological cloud amount.

**Cloud shadows.** `cloud_shadow.comp` bakes direct-sun transmittance through
the deck into a camera-centred, texel-snapped R16F 512² map over 64 km (scene
set 1 / binding 24), with 10 Beer–Lambert samples per column at the sourced
extinction, spread over the part of the layer that can hold cloud. A texel is the column above the point where a sun ray crosses the
deck base, so receivers at any altitude look up their own crossing. The
directional upload (`compute_directional_upload`) is now the sun **above** the
clouds; every direct-sun site multiplies by the map
(`exteriorCloudSunTransmittance` — `lighting.glsl`'s two directional arms,
the effect-lit one-light pass in `triangle.frag` (#6244), grass, the water
glint, and composite's underwater god rays, which take the camera's own column
through `sky_aperture_count.y` (#6415)), and passes that light with one sun value — the froxel
volumetrics, the interior portal sun, caustics — use the camera's own column,
read back from the bake after its fence (`camera_cloud_sun_transmittance`).
Beyond the map's edge there is no local cloud data, so the bake fades each
texel of the outer tenth from its full column to the uniform overcast term
alone (`cloud_shadow_edge_weight`), and the clamped sampler beyond the edge
returns that term rather than smearing a local shadow over distant terrain
(found with a forced checkerboard map, which also proved the map, binding and
world addressing reach surfaces). The fade used to live in the lookup and ran
to 1.0, which dropped the overcast term too: once the deck-base crossing left
the map (sun below ~3 degrees), overcast ground got the full above-cloud sun
while the froxels stayed dark (#6310).
The clouds themselves are lit by the unattenuated sun, since their march
self-shadows. `every_direct_sun_site_applies_the_cloud_shadow` pins the sites.

**Overcast cover (2026-10-20).** `coverage` makes a `coverage` fraction of
weather-map columns eligible, but a column's density ramps linearly from zero at
the threshold, so only the densest columns are opaque: at the default 0.40 about
3% of the shadow map is shadowed, and a forced overcast-class weather (Skyrim
`SkyrimFog`, coverage 0.70) drew a few cumulus puffs over a mostly sunlit
ground. Three attempts to make coverage the cloudy sky fraction all failed on
look (a narrow value ramp gave giant flat-based slabs; a 4x finer weather map,
vertical-walled towers; a wide quantile ramp with column-scaled height still
read as towers from the ground) and were reverted. Instead the bake adds the
broad stratiform cover the discrete deck does not model: a uniform extinction
that starts at `CLOUD_OVERCAST_ONSET` (0.40, the pleasant weather's coverage, so
clear and pleasant skies are untouched) and reaches
`CLOUD_OVERCAST_OPTICAL_DEPTH` (2.5, the removed `exp(-2.5 * coverage)`'s full-deck
depth, ~8% of the sun) at full coverage; the deck's local shadows ride on top.
Measured on Skyrim at noon, direct-sun mean over the loaded terrain: pleasant
56.0; forced overcast 34.7 (64.0 before this term; 26.7 under the baseline's
blanket dimming). Cloud shadows themselves are confirmed on screen (FO4, and
Skyrim under an experimental denser deck: large soft-edged patches). What is
still missing is cloud *shape* variety at high coverage — a weather-map
height/type channel.

*Superseded 2026-12-08:* this section described the deck before the
`stratiform` blend of §2.4.1 filled it. Measured in §2.6.1, rain and snow skies
are a complete sheet, and the uniform term still applies on top.

The authored upper plane casts **no** shadow. It is sky art, not a measured
medium: Skyrim draws one deck four times at different scrolls, and multiplying
those opacities blacked out the ground under a clear sky. The deck's coverage
already follows the weather classification, so overcast still shadows. The
plane does still occlude the sun disc in the sky, as the 2D path did.

### 2.6 Cloud styles: baseline, design and zone table (2026-12-08)

§2.6.1-2.6.5 are Phase 0 of the [Cloud Styles PRD](../prd/cloud-styles.md)
(#7939): "HEAD" in them is the tree before Phase 1, and the design is what
Phases 1-3 build. §2.6.6 records Phase 1 as built.

#### 2.6.1 Measurements and the HEAD baseline

`cargo test -p byroredux-renderer --lib cloud_deck_metrics -- --ignored --nocapture`
runs the shipped cloud shaders headless on the real noise volumes, with no game
data and no engine. With coverage 0 it reports no cloud and no shadow.

| Measure | Definition |
|---|---|
| Cloudy columns | Shadow-bake columns, sun overhead, uniform overcast term divided out, with transmittance ≤ 0.9 |
| Opaque columns | The same with transmittance ≤ 0.1. This is the PRD's *opaque fraction* |
| Direct sun | Mean cloud transmittance over the shadow map, sun at 60° elevation, overcast term included |
| Edge width | Median pixels between alpha 0.1 and alpha 0.9 along rows and columns of a 1280×720 view (75° horizontal, 35° pitch, four headings, four field origins) |
| Soft share | Cloud pixels (alpha > 0.1) below alpha 0.9 |

RTX 4070 Ti:

| Sky | Coverage | Cloudy columns | Opaque columns | Direct sun | Cloud pixels | Soft share | Edge px | Edges |
|---|---|---|---|---|---|---|---|---|
| pleasant | 0.40 | 1.1% | 0.6% | 0.990 | 3.8% | 58.0% | 11 | 10015 |
| unclassified | 0.55 | 2.1% | 1.1% | 0.525 | 7.4% | 66.3% | 10 | 27368 |
| cloudy | 0.70 | 79.8% | 67.2% | 0.067 | 89.9% | 11.8% | 28 | 33448 |
| snow | 0.80 | 100% | 100% | 0.000 | 100% | 0% | - | 0 |
| rain | 0.86 | 100% | 100% | 0.000 | 100% | 0% | - | 0 |
| thunder | 0.86 | 100% | 100% | 0.000 | 100% | 0% | - | 0 |

What the table says:

* **Coverage is not the cloud amount.** A pleasant sky asks for 40% and draws
  cloud over 1% of columns; 0.55 draws 2%; 0.70 draws 80%, because
  `CLOUD_STRATIFORM_START` switches on between them. Fair skies are nearly empty
  and the deck jumps to overcast.
* **Rain, snow and thunder are one featureless sheet.** There is no edge to
  measure.
* **The cumulus edge limit** (CLD-SHAPE-010) is the pleasant sky's 11 px.
* **Overcast ground is dimmed twice.** Under `cloudy` the deck alone passes
  about 23% of the sun and the uniform term takes that to 6.7%.

#### 2.6.2 Cloud GPU time

Brackets from the engine's own GPU timers, in milliseconds, median / p95, RTX
4070 Ti, 1280×720 with TAA, FNV `WastelandNV` looking up, headless. `composite`
is the whole pass, cloud march included. `cloud_shadow` is nested inside
`sky_cube`, so cloud time is `composite` + `sky_cube`. `main_render` draws no
cloud and is listed for context; it does not follow the GPU clock closely enough
to serve as a control. The log prints 0.1 ms steps.

The baseline is the build of `d2a248a7f`, before the motion change of §2.4.
"Motion" is that change on `ab5cc882b` (the commits between touch no rendering).
The cloudy sky is weather `0000015E`, forced and locked.

| Sky | Pair | Build | composite | sky_cube | cloud_shadow | main_render median |
|---|---|---|---|---|---|---|
| pleasant | — | baseline | 0.6 / 1.5 | 0.2 / 0.5 | 0.0 / 0.1 | 8.7 |
| cloudy | 1 | baseline | 2.5 / 3.5 | 0.4 / 0.6 | 0.0 / 0.1 | 4.7 |
| cloudy | 2 | baseline | 3.1 / 6.4 | 0.5 / 0.9 | 0.1 / 0.1 | 5.8 |
| cloudy | 3 | baseline | 2.6 / 4.4 | 0.4 / 0.7 | 0.1 / 0.1 | 5.4 |
| cloudy | 1 | motion | 3.6 / 7.7 | 0.6 / 1.0 | 0.1 / 0.1 | 6.3 |
| cloudy | 2 | motion | 5.9 / 9.5 | 0.8 / 1.7 | 0.1 / 0.2 | 6.4 |
| cloudy | 3 | motion | 3.9 / 9.7 | 0.6 / 1.3 | 0.1 / 0.2 | 5.5 |

These milliseconds do not hold from run to run. The GPU clock ranged from 210 to
2865 MHz during pairs 2 and 3, with utilisation near 35%, and the motion runs sat
at lower median clocks (1260 and 1770 MHz) than the baseline runs (2280 and
2392 MHz).

The motion build read higher in all three pairs (`composite` 1.4–1.9×), so the
march itself was timed (2026-12-08): the `d2a248a7f` and motion shaders in one
command buffer, 1280×720, cloudy coverage, 20 samples each, order rotated.

| Comparison | 16 states of the engine runs | 64 random states |
|---|---|---|
| Motion code ÷ baseline code, same field, no rise | 1.002 | 1.003 |
| Field after motion ÷ field before, motion code | 0.93 (0.83–1.01) | 0.92 (0.50–1.54) |

With no rise the two shader sets draw identical pixels. The motion change does
not make the march dearer; the engine readings are put down to the clock, which
is an inference. Which cloud is in view moves the cost of one view by half either
way, so a CLD-PERF-001 check must average many field positions, and the engine
brackets above cannot resolve a change of this size on their own.

#### 2.6.3 Weather signals per master

`cargo run --release -p byroredux-plugin --example weather_coverage_census -- <master.esm>...`.
Classification bits can overlap, so a row can sum past its total. Thunder is the
engine's rule (§3, *Weather-driven cloud morphology*).

| Master | Weathers | Pleasant | Cloudy | Rain | Snow | None | Thunder | Wind byte median / max | Reference worldspace (climate) |
|---|---|---|---|---|---|---|---|---|---|
| FalloutNV | 63 | 45 | 13 | 0 | 0 | 5 | 0 | 50 / 130 | `WastelandNV` (`NVDefaultClimate`) |
| Skyrim | 84 | 36 | 16 | 12 | 4 | 16 | 6 | 25 / 178 | `Tamriel` (`SkyrimClimate`) |
| Fallout3 | 27 | 13 | 11 | 0 | 0 | 3 | 0 | 50 / 90 | `Wasteland` (`WastelandClimate`) |
| Oblivion | 37 | 8 | 10 | 6 | 3 | 10 | 13 | 25 / 188 | `Tamriel` (none) |
| Fallout4 | 71 | 36 | 7 | 8 | 6 | 14 | 7 | 115 / 255 | `Commonwealth` (`DefaultClimate`) |

#### 2.6.4 Shape design

References: Schneider & Vos, SIGGRAPH Advances 2015 and 2017 (slide numbers
below).

| Part | Design | Requirement |
|---|---|---|
| Base volume | A cloud-only 128³ RGBA8 volume: Perlin-Worley in R, three Worley frequencies in GBA (2015 slide 31). `CloudNoiseVolumes` stops uploading the fog's volumes and generates its own; `volumetrics/noise.rs` output for fog is untouched | CLD-SHAPE-001, -003 |
| Base shape | `remap(R, worley_fbm(G, B, A), 1, 0, 1)` (2017 slide 36), then the column coverage as today | CLD-SHAPE-002 |
| Detail volume | 32³ with three Worley frequencies (2015 slide 32), keeping the wispy-below, billowy-above inversion | CLD-SHAPE-004 |
| Swirl | A 128² two-channel curl texture offsetting the detail lookup, strongest at the base (2015 slide 33) | CLD-SHAPE-006 |
| Height profile | `bottom(h) * top(h)` over the layer's own 0-1, four breakpoints interpolated by type. Thickness carries depth, type carries shape | CLD-SHAPE-005 |
| Lean | `position += height_fraction * wind_direction * lean_m` (2017 slide 45) | CLD-SHAPE-007 |
| Anvil | `coverage = pow(coverage, remap(h, 0.7, 0.8, 1.0, mix(1.0, 0.5, anvil)))` (2017 slide 46) | CLD-SHAPE-008 |
| Repetition | A second coverage lookup at 3/4 the base frequency. It repeats every 16.7 km against the base's 12.5 km, so the pair repeats every 50 km, which is `CLOUD_DECK_DRIFT_WRAP_M` and so adds no jump. `cloud_column_threshold` is recomputed for the combined values | CLD-SHAPE-009 |
| Coverage meaning | Coverage is the cloudy-column fraction of §2.6.1, within 0.1, at every type. The step at `CLOUD_STRATIFORM_START` goes away: type, not coverage, makes a sheet | CLD-WX-003 |
| Layer altitude | `CLOUD_LAYER_BOTTOM` / `TOP` become base and thickness in `SkyDome`, read by the march and the shadow bake. The fixed 1.5-5 km shell cannot express a low stratus | §3.2 of the PRD |

Added video memory is about 8.2 MiB (8 MiB base, 128 KiB detail, 32 KiB curl),
inside CLD-PERF-002's 16 MiB. Host generation time for the 128³ volume was
left as a Phase 1 check. §2.6.6 says where the build departs from this table.

Starting height breakpoints as (bottom start, bottom full, top start fading, top
end). Cumulus is today's fair-weather curve; the other two are ours, to be tuned
against the capture sheet. The 2017 deck publishes numbers for stratus only
(slide 28), inside a fixed layer, which is a different parameterisation.

| Type | Breakpoints |
|---|---|
| 0 stratus | 0.00, 0.05, 0.85, 1.00 |
| 0.5 stratocumulus | 0.00, 0.10, 0.70, 1.00 |
| 1 cumulus | 0.00, 0.15, 0.55, 1.00 |

What the WMO Cloud Atlas adds beyond the PRD's three genera (§3.1):

* Cumulus [mediocris](https://cloudatlas.wmo.int/en/species-cumulus-mediocris-cu-med.html),
  moderate depth with small sprouts, is the fair-weather target.
  [Congestus](https://cloudatlas.wmo.int/en/species-cumulus-congestus-cu-con.html),
  sharp-edged cauliflower towers, is the deep case thunder moves toward.
  [Fractus](https://cloudatlas.wmo.int/en/species-cumulus-fractus-cu-fra.html),
  ragged and quickly changing, is what detail erosion and swirl should produce
  at thin edges.
* [Cirrus](https://cloudatlas.wmo.int/en/cirrus-ci.html),
  [cirrostratus](https://cloudatlas.wmo.int/en/cirrostratus-cs.html) and
  [cirrocumulus](https://cloudatlas.wmo.int/en/cirrocumulus-cc.html) are high
  cloud, left to the authored upper plane (PRD Q2).
* [Altocumulus](https://cloudatlas.wmo.int/en/altocumulus-ac.html) and
  [altostratus](https://cloudatlas.wmo.int/en/altostratus-as.html) are middle
  cloud. One deck draws one layer, so a middle sky is a raised base, not a second
  layer.

#### 2.6.5 Draft zone table

The fair-weather sky of each place (CLD-ZONE-004). **Every number is art
direction.** The sources support only which way a place differs: no game states
a climate, and none of these worlds is a real location's weather record.

| Game, worldspace | Coverage | Type | Base m | Thickness m | Why it differs |
|---|---|---|---|---|---|
| default | 0.40 | 1.0 | 1500 | 2000 | Today's pleasant coverage and shell base |
| FNV `WastelandNV` | 0.20 | 1.0 | 2800 | 1200 | Desert: dry air raises the base [1] [2] |
| FO3 `Wasteland` | 0.35 | 0.8 | 1500 | 1500 | Temperate, dry after the war |
| Skyrim `Tamriel` | 0.45 | 0.5 | 1000 | 1200 | Cold: low, layered cloud [3] |
| Oblivion `Tamriel` | 0.40 | 1.0 | 1500 | 2000 | Temperate fair-weather cumulus |
| FO4 `Commonwealth` | 0.45 | 0.7 | 1200 | 1500 | Cool coast, more broken cover |

1. [Lifting condensation level](https://en.wikipedia.org/wiki/Lifting_condensation_level):
   base height ≈ 125 m × (temperature − dew point), so a spread of 22 °C gives
   about 2.8 km.
2. [Castellanus](https://en.wikipedia.org/wiki/Castellanus): bases in the
   American West can reach 4 km.
3. [Maillard et al., ACP 21, 4079 (2021)](https://acp.copernicus.org/articles/21/4079/2021/):
   from buoys deployed at the North Pole, "the great majority of first layer
   bases" were below 120 m. Skyrim is not the Arctic; the row takes the direction
   only.

#### 2.6.6 Phase 1 as built (2026-12-08, #7940)

Shape and motion, on the cumulus type. The owner has not yet accepted the
cumulus captures, so the phase's exit is open.

Where the build departs from §2.6.4, or adds to it. Constants are in
`shader_constants_data.rs`, and every value not taken from a source is an engine
choice tuned on captures.

| Part | Built | Why |
|---|---|---|
| Perlin-Worley | The billows dilate the Perlin field (2015 slide 29) | The 2017 subtraction clips to zero over much of a Perlin fBm this narrow, leaving no weather map at high coverage |
| Base shape | Half of the Worley web is remapped away, not all of it (`CLOUD_BASE_BILLOW_EROSION`) | Captures |
| Swirl | The curl vector is in the detail volume's G and B, with no 128² texture or new binding | The swirl is low frequency |
| Column coverage | Full a ramp above the threshold (`CLOUD_COLUMN_RAMP`, wider for sheets) | Ramping to the map's maximum left all but the peaks too thin to form cloud |
| Cumulus height | Columns top out at about 175-525 m (`CLOUD_CUMULUS_TOP_*`); breakpoints 0.00, 0.07, 0.45, 1.00 over the column's own height | The owner judged taller clouds "way too tall" |
| Cumulus lumps | Mid-frequency Worley creases cut into the body (`CLOUD_LUMP_*`) | Clouds this flat are too shallow for the base volume's cells to shape |
| Cumulus ambient | Dimmed with depth into the cloud (`CLOUD_AMBIENT_OCCLUSION`) | Undersides had no relief |
| Sheet cloud | Rounded masses about 630 m deep, lighter where thin (`CLOUD_SHEET_*`) | No sunlight reaches a sheet's underside, so nothing else gives it form |
| Sunlit rim | Toward the sun, radiance above `CLOUD_RIM_KNEE` rolls off to `CLOUD_RIM_LIMIT`; sheets take `CLOUD_SHEET_SUN` of the direct sun. Both depart from the sourced lighting of §2.3. The values (0.5, 0.6, 0.1) are the owner's pick of two captured strengths | A hard white outline round clouds, and a bright band round every opening of an overcast |
| Marches | View, sun and shadow marches stop at `cloud_ceiling`; the shadow bake takes 10 samples | Cost |

**The type axis (2026-12-21, #7940).** The type is a state of its own, as PRD
§9 puts it in Phase 1: `SkyWeatherParams::cloud_type`, 0 stratus, 0.5
stratocumulus, 1 cumulus, packed into `SkyDome::cloud_state.x`
(`CompositeParams::cloud_state`, appended last, so no earlier offset moved; yzw
are reserved for the anvil, density and base). `cloud_morphology` no longer
derives it from the storm amount: its `z` is the host's type, and the profile
and shape code read it. `env_translate::cloud_type_from_weather` fills it with
the value the shader used to derive (1 minus the largest of precipitation,
thunder frequency and the stratiform blend), so every weather draws as before,
and the weather cross-fade interpolates the type like the rest of the state
(CLD-WX-002). The storm amount still sets the horizontal scale and the erosion
scale (`morphology.xy`) and the coverage ramp's sheet blend (`morphology.w`):
those are not the type. `sky.cloud_type [off | <0..1>]` draws the deck at a type
of the caller's choosing (`CloudSimState::cloud_type_override`, never saved),
for the capture sheet. The anvil (CLD-SHAPE-008), coverage as the drawn cloud
amount (CLD-WX-003) and layer base and thickness in `SkyDome` are not built.

The harness of §2.6.1 reproduces every row of the table below to the digit with
the translated type, and sweeps the type at the pleasant and cloudy coverages
(same shaders and noise, 1280×720, four origins, RTX 4070 Ti):

| Coverage | Type | Cloudy columns | Opaque columns | Direct sun | Cloud pixels | Soft share | Median edge px | Edges |
|---|---|---|---|---|---|---|---|---|
| 0.40 | 0 | 22.1% | 21.9% | 0.749 | 34.5% | 3.6% | 4 | 75745 |
| 0.40 | 0.5 | 22.1% | 21.9% | 0.751 | 34.1% | 5.1% | 5 | 75332 |
| 0.40 | 1 | 18.9% | 15.5% | 0.818 | 23.0% | 18.4% | 10 | 59741 |
| 0.70 | 0 | 68.1% | 63.4% | 0.095 | 81.3% | 3.8% | 5 | 97624 |
| 0.70 | 0.5 | 68.1% | 63.3% | 0.095 | 80.9% | 4.4% | 6 | 98330 |
| 0.70 | 1 | 47.6% | 25.4% | 0.176 | 48.5% | 34.8% | 17 | 88201 |

The axis does render as its input: cumulus is the taller, rounder, sharper-edged
end (median edge 10 and 17 px, soft share 18-35%), the sheet end is
flatter, with narrower edges and little soft cloud. Types 0 and 0.5 differ by little in these metrics, because
both draw the sheet shape and differ only in the height profile's breakpoints;
whether the two read as different clouds is for the capture sheet. Read at the
cloudy coverage, the type 1 row is not a weather the engine draws (cloudy
translates to 0.352): it shows what the axis does under the same coverage.

**Multiple scattering and powder, tried against the rim setting (2026-12-08).**
The question was whether the pale line round cumulus is missing multiple
scattering rather than too much sun. The octave sum of §2.3 is Hillaire 2016
§5.8, Eq. 19-20 (p. 41), after Wrenninge et al. 2013, which was not read. The
notes give no values for a, b, c; Figure 40 shows N = 2 as multiple scattering
and N = 3 as "exaggerated". The build then had N = 2 and a = b = c = 0.5
(Skybolt, §2.3). Eq. 20 as printed scales the phase angle, p(θ × cⁿ); the build
scales the eccentricity g. Two variants were captured on FNV `WastelandNV`,
weathers `001237D7` and `0000015E`, seed 7, hour 16.5, camera
(-70780, 8700, -2048), headings 0/90/180/270° at 14° up and 90° at 26° up:

| Variant | Source | Tuned | Result against the rim setting |
|---|---|---|---|
| N = 3 | Hillaire Figure 40 | Nothing | Cumulus interiors 3-4 levels brighter (8-bit); the rim's peak unchanged (232-233) |
| N = 3 plus Beer's-powder, `1 - exp(-2d)` on the sun term, d the optical depth toward the sun | Schneider & Vos 2015, slide 62 | The weight `(1 - cos θ) / 2` between view and sun: slides 66-67 say only that the effect grows looking away from the sun | Looking away from the sun, sunlit tops dull and small clouds fade into the sky; toward the sun, no change |

The captures do not show a rim on every side. Under the rim setting the line is
brightest looking toward the sun (heading 90°, the silver lining) and absent
looking away (270°). The owner chose the second, N = 3 with powder; it is
built, and its shaders compile byte-identical to the captured variant. The
overcast deck gained no rim:
either variant changed at most 2.4% of its sky pixels, against 2.8-4.0% between
two runs of the same build.

The third octave lifts the gain of cloud with almost nothing toward the sun
to 0.554 at a right angle to the sun, over the 0.50 knee, so where the sunward
roll-off ends the sun term steps by up to 3.5%. The owner accepted the step;
`sky_cube.rs` bounds it at 5%.

GPU cost against the rim setting, timed in the cloud-metrics harness with both
builds alternating in one submission (RTX 4070 Ti; pleasant, unclassified,
cloudy and rain skies; views 10°, 35° and 75° up; 32 positions each; two
runs): the view march took 0.29-0.93 ms per case on both, ratios 0.92-1.04,
with every case's gap inside its run-to-run swing; the shadow bake, the same
shader on both sides as a null control, held at 1.00. No cost difference
shows. Another session's engine was running at the time.

**Contour lines and slices.** The first build drew cumulus as contour lines and
horizontal slices. Two causes: the step back before full samples did not search
the stretch it had stepped over, so a ray through a flat base lost its jitter;
and the sun march reached to the 5 km layer top, spending samples above clouds a
few hundred metres tall. Against a reference march (eight times the view
samples, 32 sun samples), pixels off by more than 8 levels fell from 30.7% to
8.4%.

**Measurements**, by the harness of §2.6.1:

| Sky | Coverage | Cloudy columns | Opaque columns | Direct sun | Cloud pixels | Soft share | Edge px | Edges |
|---|---|---|---|---|---|---|---|---|
| pleasant | 0.40 | 18.9% | 15.5% | 0.818 | 23.0% | 18.4% | 10 | 59741 |
| unclassified | 0.55 | 28.3% | 23.4% | 0.390 | 35.1% | 16.4% | 10 | 77907 |
| cloudy | 0.70 | 68.1% | 63.3% | 0.095 | 81.0% | 4.2% | 5 | 98281 |
| snow | 0.80 | 100% | 100% | 0.000 | 100% | 0% | - | 0 |
| rain | 0.86 | 100% | 100% | 0.000 | 100% | 0% | - | 0 |
| thunder | 0.86 | 100% | 100% | 0.000 | 100% | 0% | - | 0 |

CLD-SHAPE-010 passes: the pleasant sky's median edge is 10 px against 11.
CLD-SHAPE-003 is pinned by `the_fog_volumes_are_byte_identical_to_the_pinned_ones`.

**Motion.** FNV `WastelandNV`, cloud seed 7, hour 16.5, two captures a minute
apart; the share of pixels differing by more than 4 levels. Drift and shape
change were stopped separately with a temporary switch, because zero wind still
drifts at the calm speed. Measured before the march change.

| Compared | cloudy | pleasant |
|---|---|---|
| Two runs at the same time (control) | 0.0% | 0.0% |
| One minute, drift and shape change stopped | 2.5% | 0.5% |
| One minute, shape change only | 30.3% | 7.5% |
| One minute, zero wind | 59.8% | 14.1% |

CLD-MOT-001 passes. CLD-MOT-002 is measured below.

**CLD-MOT-002, edge detail against cloud bodies (2026-12-21).** The PRD gives no
measurement, so this one is defined here
(`cloud_noise/metrics.rs`, `cloud_deck_motion`). Two views of one sky, drift
stopped, the noise risen `gap` seconds apart at the host's 2 m/s (the erosion
rises at three times that). Each view is split by a box blur into a body (the
blur) and a detail band (the view minus the blur). A band's change is one minus
the Pearson correlation of its two frames, over the pixels whose neighbourhood
holds cloud: 0 is no change, 1 no resemblance. 1280×720, four origins by four
headings at 35° up, sun 60°, RTX 4070 Ti, 4.0-13.1 million pixels a cell. Two
identical renders match bit for bit.

The detail band changes more than the body band in every cell measured, five
skies, five gaps, blur radii 8 and 16 px: the smallest detail-to-body ratio is
1.9 (cloudy, 60 s, radius 8), and at 15 s it runs from 4.7 (cloudy) to 28 (the
sheet types) at radius 8.
That alone does not show the design. Fine scales decorrelate sooner than coarse
ones when a field moves at one rate, so the control pass compiles the same
shader with the erosion rising at the body's rate (1×). Radius 8, body and
detail change, 3× (built) against 1× (control):

| Sky | Gap s | Body 3× | Body 1× | Detail 3× | Detail 1× |
|---|---|---|---|---|---|
| pleasant (type 1) | 5 | 0.005 | 0.002 | 0.099 | 0.052 |
| pleasant | 15 | 0.034 | 0.017 | 0.379 | 0.247 |
| pleasant | 60 | 0.141 | 0.121 | 0.717 | 0.678 |
| unclassified (type 1) | 5 | 0.006 | 0.002 | 0.106 | 0.055 |
| unclassified | 15 | 0.036 | 0.019 | 0.390 | 0.260 |
| unclassified | 60 | 0.149 | 0.139 | 0.713 | 0.695 |
| cloudy (type 0.352) | 5 | 0.021 | 0.021 | 0.176 | 0.176 |
| cloudy | 15 | 0.115 | 0.116 | 0.542 | 0.541 |
| cloudy | 60 | 0.479 | 0.479 | 0.931 | 0.930 |
| 0.40 stratus (type 0) | 5 | 0.001 | 0.001 | 0.043 | 0.042 |
| 0.40 stratus | 15 | 0.005 | 0.005 | 0.141 | 0.137 |
| 0.40 stratus | 60 | 0.042 | 0.042 | 0.418 | 0.415 |
| 0.40 stratocumulus (type 0.5) | 5 | 0.001 | 0.001 | 0.042 | 0.040 |
| 0.40 stratocumulus | 15 | 0.005 | 0.004 | 0.142 | 0.132 |
| 0.40 stratocumulus | 60 | 0.041 | 0.041 | 0.430 | 0.424 |

So CLD-MOT-002 holds as defined, on every sky. The 3× is what does it only on
cumulus: it raises the detail band's change by 1.5-1.9× at 5-15 s (0.099 against
0.052 at 5 s), and the body's with it. On the cloudy weather and on the two sheet
types it changes nothing measurable, so there the detail band's lead over the
body comes from the scale effect, not from the 3×. Hypothesis, not tested: a
sheet's opacity saturates, so the erosion has little alpha to move. Radius 16
gives the same ordering throughout (the full grid prints from the harness
command above). Not measured: precipitating skies, which are opaque in every
column and have no structure to move, and drift together with rise.

**CLD-PERF-003, one density function and one cloud state (2026-12-21).**
*Density function.* `cloud_density`, `cloud_base_shape`, `cloud_column_coverage`,
`cloud_morphology`, `cloud_wind_offset`, `cloud_evolution`, `cloud_lean` and
`cloud_ceiling` are each declared once, in `include/clouds.glsl`. They are called
from the march (`cloud_march`, reached through `sky_radiance` by the composite
pass at `composite.frag` and by the sky probe at `sky_cube.comp`) and from
`cloud_shadow.comp`, and nowhere else: no shader, Rust file or example holds a
second copy. Existing guards pin this (`composite_does_not_carry_its_own_copy_of_the_sky`,
the shadow-bake term list in `sky_cube.rs`).
*Cloud state.* Every lane the functions read lives in `SkyDome`, packed once by
`pack_sky_dome`. In an exterior the composite UBO and the probe's `SkyCubeParams`
are built in the same call (`SkyCubeParams::from_composite`), the shadow bake
binds the probe's per-frame UBO (`sky_cube/cloud_shadow.rs` is handed the same
buffers), and all three read one `CloudNoiseVolumes`. A frame's bakes and its
composite use the same frame's parameters. `interior_sky_cube_packs_the_outdoor_palette_like_an_exterior_composite`
now compares `cloud_origin` and `cloud_state` too. An interior composites its own
parameters and bakes the outdoor palette for window rays, by design (#4925).
*What differs, none of it density or state:* the bake adds the uniform overcast
term (CLD-WX-004, Phase 2), marches a flat layer with `CLOUD_SHADOW_STEPS` midpoint
samples, and omits what `cloud_march` applies after the march (the horizon fade
`smoothstep(0.015, 0.16, dir.y)`, the 0.96 opacity cap, the authored tint).
*Numeric check* (`cloud_noise/metrics.rs`, `cloud_deck_consistency`): the view
march toward the sun from 1024 columns, against the bake's texel for the same
column (a ground receiver's shadow is the view ray from it), with wind lean,
drift and noise rise all non-zero and the horizon fade and cap applied to the
bake's side. At the zenith, the same state agrees to 0.002-0.003 mean absolute
opacity, correlation 0.999-1.000, no column off by more than 0.25. Each control
changes one lane in the bake only; the measure sees it:

| Bake differs by | pleasant | unclassified | cloudy (type 0.352) |
|---|---|---|---|
| nothing | 0.002 / 0.999 | 0.003 / 0.999 | 0.003 / 1.000 |
| noise risen 120 m more | 0.018 / 0.970 | 0.023 / 0.973 | 0.103 / 0.804 |
| type flipped | 0.031 / 0.921 | 0.064 / 0.876 | 0.381 / 0.250 |
| drift 250 m more | 0.069 / 0.794 | 0.095 / 0.799 | 0.220 / 0.543 |
| coverage +0.1 | 0.047 / 0.884 | 0.307 / 0.140 | 0.376 / - |
| lean removed | 0.004 / 0.997 | 0.010 / 0.993 | 0.008 / 0.996 |

(Mean absolute opacity difference / correlation. Lean is the weakest lane at the
zenith, and both passes call the same `cloud_lean`.) With the sun lower, the same
state agrees less, and the cause is the bake's sampling, not the state:

| Sun up | pleasant, bake 10 / 80 samples | unclassified, 10 / 80 | cloudy, 10 / 80 |
|---|---|---|---|
| 30° | 0.008 / 0.002 | 0.008 / 0.002 | 0.022 / 0.004 |
| 10° | 0.034 / 0.009 | 0.043 / 0.011 | 0.056 / 0.005 |
| 5° | 0.042 / 0.021 | 0.051 / 0.023 | 0.048 / 0.016 |

(Mean absolute opacity difference. The 80-sample bake is the same shader built
with `CLOUD_SHADOW_STEPS` 80; at 5° its step is about 600-900 m with the shipped
10.) The bake measures the height fraction from a flat plane where the march uses
the radial altitude (`the_cloud_density_profile_uses_radial_altitude` covers
`clouds.glsl` only); a view march given the flat convention agrees no better
(0.047 against 0.042 at 5°, pleasant), so that convention is not what separates
them. What remains at 5° with 80 samples (0.016-0.023, correlation 0.90-0.96) is
not isolated; the deck's base crosses the sun ray about 270 m sooner on the
sphere than on the plane at that elevation, which is a hypothesis, untested.
*Not checked:* the sky probe's cubemap pixels against the composite's, which share
the call `sky_radiance` and differ in jitter and resolution; the check is of the
call, not of images. The numeric check is an ignored GPU test, not a CI gate.

**Sheet types stand up as walls at a fair sky's coverage (2026-12-21, #7940).**
The capture sheet of the three types (FNV `WastelandNV`, weather `001237D7`,
coverage 0.40) shows type 1 as cumulus, and types 0 and 0.5 as flat-topped slabs
with near-vertical sides, hardly different from each other. `cloud_deck_section`
(`section.comp`, run with `CLOUD_SECTION_DIR` set to also write the images) reads
the deck's own density on plan views and on vertical sections, the way the bake
reads it, at the harness origin with no wind:

| Sky | Footprint at 0.06 / 0.18 of the layer | Depth 10% to 90%, m (edges) | Deepest column, m | Footprint kept to 0.18, clouds over / under 1 km |
|---|---|---|---|---|
| pleasant, type 0 | 21.7% / 19.3% | 85 (8) | 610 | 88% (6) / 31% (6) |
| pleasant, type 0.5 | 21.7% / 19.2% | 85 (8) | 595 | 88% (6) / 28% (6) |
| pleasant, type 1 | 15.2% / 0.0% | 290 (8) | 420 | 0% (4) / 0% (90) |
| cloudy, type 0 | 55.6% / 12.9% | 970 (3) | 615 | none over 1 km / 0% (72) |
| cloudy, type 0.352 | 55.0% / 12.3% | 945 (3) | 605 | none over 1 km / 0% (68) |

(Footprint is the share of the 15.4 km plan view with density above 0.05.
Depth is the horizontal run over which a column's depth rises from a tenth to
nine tenths of the deepest, in 5 m pixels. Pleasant type 1's footprint is 15.4 /
15.2 / 5.4 / 0 at 0.02 / 0.06 / 0.10 / 0.14.) The pleasant sheet types keep their
footprint from the base to the top and rise to a 600 m depth over 85 m: walls at
about 80°. Cloudy sheets lose three quarters of their footprint over the same
heights and rise over about 950 m.

Two things in `cloud_base_shape` make that, and both are in the code. A sheet's
top is `CLOUD_SHEET_TOP`, 0.18 of the layer, whatever the footprint: every sheet
row's deepest column is 595-615 m, where a cumulus's top follows its column
(`cloud_top_fraction`, whose comment records that filling the layer over every
footprint "stood them up as pillars"). And a sheet's depth is
`mix(0.1, 1, edge)`, with `edge` rising over 0.3 of sheet mass above
`gap = (1 - coverage) * CLOUD_SHEET_BREAK`. At the pleasant sky the column
coverage rises from 0.1 to 0.9 over 360 m (`CLOUD_COLUMN_RAMP` 0.07), so a
`CLOUD_SHEET_BREAK` of 1.7 moves the gap through that 0.3 window within a small
part of the ramp. The cloudy sky takes the sheet ramp of 0.4 and its coverage is
blended toward 1, which should leave the gap moving little; that was not
measured apart from the rest.

Controls, each the shipping shader compiled with one include patched; they are
diagnostics, not candidate fixes:

| Control | Coverage ramp 0.1 to 0.9, m | Depth 10% to 90%, m (edges) | Footprint at 0.06, type 0 |
|---|---|---|---|
| shipping | 360 | 85 (8) | 21.7% |
| column ramp x2 for sheet types | 740 | 140 (5) | 9.9% |
| column ramp x3 for sheet types | 1160 | 135 (5) | 2.3% |
| `CLOUD_SHEET_BREAK` 0.85 | 360 | 130 (7) | 28.6% |
| `CLOUD_SHEET_BREAK` 0.4 | 360 | 410 (4) | 96.7% |
| sheet ramp 0.4 for sheet types | - | - | 0.0% |

The wall widens with the ramp from 1x to 2x and not from 2x to 3x, whose five
edges stand on a 2% footprint. It widens with a smaller break, but a break under
1 opens cloud where the column's coverage is zero: at 0.4 the sky is 97% cloud
whatever the weather map holds. At 1.7 no mass opens until the coverage passes
about 0.41 (one minus 1/1.7), and with the 0.4 ramp the pleasant sky is empty. So
the wall cannot be softened by moving either number alone without changing how
much of the sky a coverage fills.

The two clouds-by-size rows say small clouds keep 28-31% of their footprint to
0.18 and large ones 88%, from six clouds each; that is a rough figure. Types 0
and 0.5 look alike because the type changes only the height profile and the
sheet's contrast, and footprint, depth and edge come from the sheet branch
(both rows' footprint at 0.06 is 21.7%). *Not checked:* the sections are at the
harness origin, not the capture's location; the 20 m plan pixel floors the
plan-view edge widths at 20 m, so those are left out above; the edge counts are
3 to 8; and the owner had not judged whether the slabs were wrong when this was
written. The fix below followed it.

**The sheet's opening follows the weather map gently (2026-12-21, #7940).**
`cloud_column_coverage` returns a `CloudColumn`: the coverage it always did, and
the `excess`, how far the weather map stands above the host's threshold, which
keeps changing where the coverage has saturated. A fair-weather sheet opens at
`gap = CLOUD_SHEET_OPENING - CLOUD_SHEET_OPENING_SLOPE * excess` (0.5 and 3),
blended toward the old `(1 - coverage) * CLOUD_SHEET_BREAK` by the stratiform
share. Rain, snow and thunder (share 1) therefore open as before, and cumulus
never reads the gap. The section harness, with the control that restores the old
opening:

| Sky | | Footprint at 0.06 / 0.18 | Depth 10% to 90%, m (edges) | Footprint kept to 0.18, clouds over / under 1 km |
|---|---|---|---|---|
| pleasant, type 0 | before | 21.7% / 19.3% | 85 (8) | 88% (6) / 31% (6) |
| | after | 43.9% / 17.2% | 510 (3) | 35% (3) / 0% (34) |
| pleasant, type 0.5 | before | 21.7% / 19.2% | 85 (8) | 88% (6) / 28% (6) |
| | after | 43.5% / 16.4% | 490 (4) | 33% (3) / 0% (36) |
| cloudy, type 0 | before | 55.6% / 12.9% | 970 (3) | none / 0% (72) |
| | after | 61.0% / 21.8% | 1140 (3) | none / 0% (35) |
| cloudy, type 0.352 | before | 55.0% / 12.3% | 945 (3) | none / 0% (68) |
| | after | 60.7% / 21.1% | 1145 (3) | none / 0% (37) |

Pleasant type 1 is identical before and after (the harness gates on it to 1e-3),
and `cloud_deck_section` also gates the shipped deck: a pleasant sheet's edge at
least 300 m, and its footprint at 0.06 within 0.1 of the coverage. Openings tried
and not taken: 0.65 with slope 2 (footprint 19.3% at 0.06, edge 885 m), 0.65 with
slope 4 (27.6%, 965 m) and 0.8 with slope 3 (11.0%, 595 m). 0.5 with slope 3 is
the one whose footprint lands on the coverage (0.40) with an edge near 500 m; the
values are engine choices.

The deck metrics of §2.6.6 after the change (same four origins and views), the
rows that moved:

| Coverage | Type | Cloudy columns | Opaque columns | Direct sun | Cloud pixels | Soft share | Median edge px | Edges |
|---|---|---|---|---|---|---|---|---|
| 0.40 | 0 | 48.4% | 46.0% | 0.516 | 57.8% | 3.6% | 4 | 101558 |
| 0.40 | 0.5 | 48.3% | 46.0% | 0.518 | 57.3% | 4.5% | 5 | 102251 |
| 0.70 | 0 | 71.5% | 68.0% | 0.084 | 85.4% | 2.6% | 5 | 69175 |
| 0.70 | 0.5 | 71.4% | 67.9% | 0.085 | 85.1% | 3.0% | 6 | 69727 |
| cloudy (type 0.352) | | 71.4% | 67.9% | 0.085 | 85.1% | 2.9% | 5 | 69694 |

The pleasant, unclassified, snow, rain and thunder rows, and every type 1 row,
are as before to the digit. The median edge stays 4 to 6 px on the sheet types,
so the borders are no softer. What changes is how much a sheet covers: a fair
sky's sheet draws about twice the cloud it did (opaque columns 21.9% to 46.0%
against coverage 0.40, direct sun 0.75 to 0.52), and the cloudy sky the engine
draws moves from 63.3% to 67.9% opaque and from 0.095 to 0.085 direct sun, nearer
its coverage of 0.70. Capture sheets before and after are in
`~/Downloads/cloud-types-7940/` and its `fix/` folder: on `WastelandNV` at the
pleasant weather the straight-walled slabs and the pillar under them are gone,
types 0 and 0.5 now differ (a layer against billowing masses), and the cloud
borders stay crisp. The bake and the view still agree (`cloud_deck_consistency`:
0.002 to 0.003 at the zenith, as before). *Not checked:* the cloudy sky's look,
which moved a little, and the owner's judgement of any of it. Rain and snow are
still opaque in every column at the state this describes; the coverage cliff paragraph
below (the audit's) changes that.

*GPU cost of the fix.* `cloud_deck_cost` times the march (`march_cost.comp`, which
keeps the scattered light so the light march stays) and the bake, each as shipped
and with the opening a sheet had before the fix, alternating in one command buffer
with timestamps either side of each dispatch: 1280×720, sun 60°, 32 field
positions, the mean of a dispatch, the median of five, RTX 4070 Ti. A third pass
of the shipped shader rotates with them, and its ratio to the shipped pass is the
noise floor: 1.00 in every cell, and two runs agree within 1%. Milliseconds,
before → after (ratio):

| Sky | View 10° up | 35° up | 75° up | Shadow bake |
|---|---|---|---|---|
| pleasant (type 1) | 0.547 → 0.550 (1.01×) | 0.477 → 0.481 (1.01×) | 0.307 → 0.309 (1.00×) | 0.070 → 0.071 (1.00×) |
| pleasant, type 0 | 0.738 → 0.974 (1.32×) | 0.608 → 0.851 (1.40×) | 0.423 → 0.655 (1.55×) | 0.140 → 0.199 (1.42×) |
| pleasant, type 0.5 | 0.699 → 0.813 (1.16×) | 0.568 → 0.702 (1.24×) | 0.395 → 0.543 (1.37×) | 0.129 → 0.156 (1.20×) |
| unclassified (type 1) | 0.685 → 0.688 (1.00×) | 0.594 → 0.597 (1.01×) | 0.397 → 0.397 (1.00×) | 0.098 → 0.098 (1.00×) |
| cloudy (type 0.352) | 0.981 → 0.950 (0.97×) | 0.988 → 0.976 (0.99×) | 0.817 → 0.826 (1.01×) | 0.168 → 0.173 (1.03×) |
| cloudy, type 0 | 0.948 → 0.924 (0.97×) | 0.956 → 0.941 (0.98×) | 0.788 → 0.792 (1.01×) | 0.168 → 0.173 (1.03×) |
| rain (type 0) | 0.736 → 0.736 (1.00×) | 0.855 → 0.856 (1.00×) | 0.863 → 0.863 (1.00×) | 0.176 → 0.177 (1.01×) |

The dearest view, the cloudy sky at 35° up, goes from 0.988 to 0.976 ms (0.99×),
and with that sky's bake added the dearest goes from 1.156 to 1.174 ms (1.02×).
Only the forced pleasant sheet types cost more (march 1.16-1.55×, bake
1.20-1.42×), because they now draw about twice the cloud; the weather does not
choose them at a fair sky today. The cloudy sky the engine draws is within 3%,
and cumulus, the unclassified sky and rain are unchanged. These are ratios within
one run: the absolute figures were not taken with the table above and are not
comparable with it. *Not timed:* the composite's own work around the march, the
sky probe's march, snow and thunder.

*Why the cloudy sheet types look flat.* `cloud_deck_shade` (`shade.comp`) reads the
colour the march gives a view 14° up, over the pixels the cloud covers (opacity 0.9 or
more), 16 views a sky (four field positions, four headings), lit as the engine's
`sky.dump` printed the cloudy weather `0000015E` at 16:30 (sun 35° up, the dome's
zenith, horizon and lower radiance, the sun's illuminance). The harness's other
tables use an empty dome, which drops the sky light that nearly all of a sheet's
colour is. *Structure* is the root-mean-square of a pixel's luminance from the cloud-only
mean over a window of 3, 12 and 48 px, over the mean luminance; *p90/p10* is how far
the cloud's lights lie from its darks; *steps* is the share of neighbouring cloud
pixels differing by more than 5%. Depth structure is the same measure on the
distance to the scattering, in metres.

| Cloudy sky | Structure 3 / 12 / 48 px | p90/p10 | Steps | Depth structure 3 / 12 / 48 px (m) |
|---|---|---|---|---|
| type 0 | 0.009 / 0.023 / 0.046 | 1.21 | 0.5% | 54 / 133 / 394 |
| type 0.5 | 0.020 / 0.061 / 0.128 | 1.72 | 2.6% | 51 / 129 / 390 |
| as chosen (0.352) | 0.017 / 0.049 / 0.102 | 1.54 | 1.8% | 51 / 129 / 391 |
| type 1 | 0.033 / 0.090 / 0.183 | 2.31 | 6.2% | 31 / 94 / 373 |

A sheet's shading holds about a quarter of a cumulus's structure at type 0
(0.009 against 0.033 at 3 px, 0.046 against 0.183 at 48 px), and its lights and
darks lie within 21% of each other. Its shape is not what is flat: its distance
varies as much as the cumulus's or more at every scale. Controls, each one change
to the shipped shader, on the cloudy sky at type 0 (the same on 0.5 in brackets):

| Control | Structure 3 / 12 / 48 px | p90/p10 | Steps |
|---|---|---|---|
| as shipped | 0.009 / 0.023 / 0.046 (0.020 / 0.061 / 0.128) | 1.21 (1.72) | 0.5% (2.6%) |
| sky light even (`sky_share` 1) | 0.005 / 0.010 / 0.016 (0.005 / 0.010 / 0.017) | 1.04 (1.05) | 0.2% (0.1%) |
| no sun | 0.007 / 0.020 / 0.042 (0.020 / 0.059 / 0.126) | 1.20 (1.72) | 0.2% (2.2%) |
| sun at full strength (`sheet_sun` 1) | 0.051 / 0.098 / 0.165 (0.052 / 0.117 / 0.213) | 1.56 (2.01) | 5.5% (6.8%) |
| erosion as cumulus's | 0.009 / 0.023 / 0.046 (0.021 / 0.061 / 0.128) | 1.21 (1.72) | 0.5% (2.6%) |
| sky light as cumulus's (its own depth) | 0.030 / 0.046 / 0.059 (0.020 / 0.033 / 0.046) | 1.17 (1.12) | 8.4% (3.7%) |

* **The colour is sky light.** With the sun taken away the cloud's mean luminance goes
  from 0.373 to 0.370 at type 0: the sun is about 1% of it, because
  `CLOUD_SHEET_SUN` takes a tenth of it ("at 1 the sheet's thin edges outline every
  opening").
* **The sky light's variation is the mass map and nothing else.** A sheet's
  `sky_share` is `CLOUD_SHEET_BRIGHT` to `CLOUD_SHEET_DARK` by the one noise value
  `mass`, which is not the surface's slope, depth or what lies above it, and stratus
  takes 0.35 of that contrast (`mix(0.35, 1.0, ...)` by type). With it even, at type 0, 45% of the fine and 65% of the
  coarse structure goes (at 0.5, 75% and 87%), and the sheet is a flat grey but for its openings.
* **The shape is there and the light ignores it.** Let the sun in and structure at
  3 px rises 5.7 times at type 0. That brings back the bright band round each
  opening and contour rings in the bright patches, which is what `CLOUD_SHEET_SUN`
  was set to hide; so does giving the sheet a cumulus's own-depth sky light (rings
  and steps, fine structure up and the coarse falls at type 0.5 from 0.128 to
  0.046). Neither is a fix as it stands.
* **Not the erosion.** A cumulus's erosion strength on a sheet changes nothing.
* **The dark patches with hard edges in the capture are openings,** the sky seen
  through them: a sheet's soft share is 2.6% (the deck table, 0.70 type 0), so a
  pixel is clear or opaque. The harness view shows the same shapes; I have not
  matched them pixel for pixel to the capture.

*Not checked:* a sun other than 35° up or a heading fixed to the sun's; the colour
after the composite's aerial perspective and tonemap; whether the owner reads
"flat" as the lack of shading or as the openings.

*A sheet's sky light has contrast and mottle.* The controls say the sun and the
cumulus's own-depth sky light are not the way (the band and the rings), so the fix
works on the one term that is a sheet's colour. `CLOUD_SHEET_BRIGHT` and
`CLOUD_SHEET_DARK` go from 1.6 and 0.65 to 2.0 and 0.5; a stratus takes 0.7 of that
contrast, not 0.35 (`CLOUD_SHEET_STRATUS_CONTRAST`); and a sheet's sky light is
mottled by the detail noise the sample already reads,
`1 + CLOUD_SHEET_MOTTLE * (2 * detail - 1)` with `CLOUD_SHEET_MOTTLE` 0.4, by the
share of the sky that is not cumulus. The sun's share stays at the owner's 0.10;
a cumulus, a sheet's opacity, its shape and the shadow bake do not change, since
`sky_share` enters only the colour. Tried as controls on the way, no longer in the
harness: contrast alone (stratus 0.7, bright 2.0, dark 0.5) took type 0 to 0.023 /
0.066 / 0.137 (1.80), and the mottle on top of it to the figures below; a sun of
0.2 on top of that added 0.001 to 0.002 of structure and up to two points of
steps, so it was left out. The mottle samples the detail volume at the sample's height, which
the view march jitters; the harness fixes the jitter, so its rings would show, and
none do (below).

Cloudy and pleasant skies, as shipped against before the shading fix
(`before the shading fix` in the harness), the same measure as above:

| Sky | Structure 3 / 12 / 48 px | p90/p10 | Steps | Mean luminance |
|---|---|---|---|---|
| cloudy, type 0 | 0.009 / 0.023 / 0.046 → 0.034 / 0.090 / 0.173 | 1.21 → 1.90 | 0.5% → 6.1% | 0.3734 → 0.3625 |
| cloudy, type 0.5 | 0.020 / 0.061 / 0.128 → 0.039 / 0.113 / 0.227 | 1.72 → 2.47 | 2.6% → 7.4% | 0.3501 → 0.3513 |
| cloudy, as chosen (0.352) | 0.017 / 0.049 / 0.102 → 0.037 / 0.106 / 0.210 | 1.54 → 2.27 | 1.8% → 7.0% | 0.3570 → 0.3547 |
| cloudy, type 1 | 0.033 / 0.090 / 0.183, unchanged | 2.31 | 6.2% | 0.5124 |
| pleasant, type 0 | 0.014 / 0.029 / 0.054 → 0.043 / 0.103 / 0.185 | 1.21 → 1.88 | 1.6% → 10.1% | 0.2589 → 0.2493 |
| pleasant, type 0.5 | 0.027 / 0.071 / 0.140 → 0.050 / 0.130 / 0.245 | 1.70 → 2.43 | 4.8% → 11.9% | 0.2413 → 0.2406 |
| pleasant, type 1 | 0.054 / 0.131 / 0.263, unchanged | 2.54 | 11.5% | 0.3189 |
| rain, snow, thunder (type 0, lit as the cloudy sky) | 0.005 / 0.019 / 0.041 → 0.026 / 0.081 / 0.163 | 1.22 → 2.01 | 0.1% → 4.2% | 0.3786 → 0.3871 |

A type 0 sheet now holds as much shading structure as the cumulus of its sky (0.173
against 0.183 at 48 px, 0.034 against 0.033 at 3 px) and a type 0.5 sheet a little
more at the coarse scales; the stratus is still the more even of the two (0.173
against 0.227 at 48 px). The distance structure is identical to the table above, to
the metre. The gates in `shade_table` hold the fix to it: every sheet at least 1.5
times the structure at every scale, none past 1.25 times its sky's cumulus in lights
over darks, the stratus more even than the stratocumulus, a cumulus unmoved, the mean
luminance within 10%. In the images the sheets read as billows with a mottle in them,
without the band round the openings or contour rings; the openings stay as crisp as
before.

Cost (`cloud_deck_cost`, the same method as above, one run, the shipped shader against
the shipped shader with the shading fix taken out): every cell 0.95 to 1.04 times, the
null pair within 5%; the dearest view, a forced pleasant stratus 10° up, 1.062 →
1.061 ms (1.00×), with that sky's bake 1.274 → 1.270 ms. The opening comparison, run
again alongside, reproduces the ratios above to within 0.06 (the forced pleasant types
1.18-1.60×; the dearest view 1.081 → 1.053 ms, 0.97×); its milliseconds are about 9%
higher than in that run, so only ratios within a run compare.

*Rain, snow and thunder take the change too:* they are sheet types, and the march
reads no precipitation in its shading, so their rows equal each other. A deck that
was a near-uniform grey (lights within 22% of darks) is now mottled (2.0 over 1),
which may not be what a rain deck should be; the weather's storm share is the lever
if it is not, and none is built. The light of those rows is the cloudy sky's, as no
capture of their own was taken.

*Not checked:* the mottle in motion under the engine's per-pixel jitter and TAA, a
sun other than 35° up, the colour after the composite's haze beyond the captures,
and the owner's judgement.

**The sheet types against the PRD (audit, 2026-12-21, #7940).** What the harness
measures of stratus (type 0), stratocumulus (0.5) and the sheet weathers, at the
state of `af8c2b303`; the owner has not judged a capture, so CLD-G-001 is open.

*CLD-WX-003* (a type 0 deck's opaque columns within 0.1 of coverage), the
`cloud_deck_metrics` sweep with the type forced:

| Coverage | Opaque columns, type 0 | Type 0.5 | Type 1 | Type 0 against coverage |
|---|---|---|---|---|
| 0.20 | 24.8% | 24.8% | 5.7% | +0.05 |
| 0.40 | 46.0% | 46.0% | 15.5% | +0.06 |
| 0.55 | 59.9% | 59.8% | 23.4% | +0.05 |
| 0.70 | 68.0% | 67.9% | 25.4% | −0.02 |
| 0.75 | 100.0% | 100.0% | 70.9% | +0.25 |
| 0.80 | 100.0% | 100.0% | 84.7% | +0.20 |
| 0.86 | 100.0% | 100.0% | 84.7% | +0.14 |

It holds to 0.70 and fails from 0.75: the opaque share goes from 68% to 100% in
0.05 of coverage, then has no openings, no edges and no direct sun (the rain, snow
and thunder rows of the deck table, 0.86 / 0.80 / 0.86, are the same). The likely
cause is in the code and not isolated by a control: `cloud_morphology`'s
`stratiform` is `smoothstep(CLOUD_STRATIFORM_START 0.55, CLOUD_STRATIFORM_FULL 0.80,
coverage)`, a function of the coverage, and `cloud_column_coverage` mixes the
coverage to 1 by it. So at high coverage the coverage makes the sheet, not the type
(a type 1 deck at 0.86 is 84.7% opaque, and has edges), which the §3.1 table's
"sheet" row does not say. The next paragraph fixes it.

*The types against each other (CLD-G-001, CLD-SHAPE-005).* Stratus and stratocumulus
are one deck in every deck measure: cloudy columns 26.7 / 26.7, 48.4 / 48.3,
62.3 / 62.2 and 71.5 / 71.4% at 0.20 / 0.40 / 0.55 / 0.70, opaque columns within
0.2 point, median edge 4-5 against 5-6 px, soft share 2.6-5.7% against 3.0-7.0%;
the section table after the opening fix has a footprint at 0.06 of 43.9% and 43.5%
and a depth of 510 and 490 m. They differ in the shading contrast (0.7 against 1.0 of the sheet's
bright and dark: 0.173 against 0.227 of structure at 48 px, cloudy light) and in the
height profile's breakpoints (`cloud_height_gradient`, 0 / 0.05 / 0.85 / 1 against
0 / 0.10 / 0.70 / 1). Whether that reads as two types is the owner's call; the PRD
§3.1 asks of stratocumulus "a sheet or patches of rounded masses or rolls", and no
patches or rolls are built: at 0.40 its columns are as continuous as stratus's.

*Edges (CLD-G-003).* A sheet's median edge is 4-6 px against a cumulus's 9-17 px
from coverage 0.20 to 0.70 (22-23 above it); its soft share 2.6-7.0% against
16-35% over the same range. The shading fix does not touch opacity, so the borders
are as the opening fix left them.

*Repeat (CLD-SHAPE-009; `cloud_deck_repeat`).* The correlation of the density at
0.06 of the layer with the same plan moved along x, over the pixels both hold cloud
in (the share of the view they are, in brackets), 768² pixels at 20 m, so 15.4 km.
Shifts that are periods of nothing (3.7, 6.3 km) are the controls:

| Sky | 3.7 km | 5 km | 6.3 km | 6.87 km | 8.62 km | 10 km | 12.5 km | 13.74 km | 25 km |
|---|---|---|---|---|---|---|---|---|---|
| pleasant, type 0 | 0.00 (20%) | **0.48** (21%) | 0.02 | −0.05 | 0.04 | **0.48** (21%) | −0.08 | 0.02 | **0.79** (32%) |
| pleasant, type 0.5 | 0.00 (20%) | **0.31** (21%) | 0.00 | −0.04 | 0.02 | **0.32** (21%) | −0.06 | 0.02 | **0.71** (31%) |
| pleasant, type 1 | 0.06 (2%) | −0.18 | 0.15 | −0.18 | −0.07 | −0.22 | **0.91** (9%) | 0.25 | **0.90** (8%) |
| cloudy, as chosen (0.352) | −0.04 (42%) | −0.03 | 0.11 | **0.38** (41%) | 0.02 | −0.04 | 0.04 | **0.37** (40%) | −0.04 |
| rain, type 0 | −0.11 (100%) | −0.10 | 0.05 | 0.10 | **0.994** (100%) | 0.13 | −0.12 | −0.10 | 0.18 |

The period of a sheet is its 5 km (`CLOUD_SHEET_FREQUENCY`) over the storm scale
`x` of `cloud_morphology`, 1 to 0.58: 5 km in a fair sky, 6.87 km in the cloudy sky
(`stratiform` 0.648 at coverage 0.70, `x` 0.728), 8.62 km in rain. The columns above
are those periods and the multiples tried, and the correlation is there at each of them. A
fair sheet's masses repeat at 5 and 10 km with 0.3-0.5 correlation, 0.7-0.8 at
25 km, where the weather map's lookup also repeats; the cloudy sheet at 0.37-0.38;
a rain deck is the same deck at 8.62 km to 0.994, having full coverage, so there
is no weather map's opening to tell one tile from the next. CLD-SHAPE-009 asks the
columns one base-noise tile (12.5 km) apart to be able to differ: they can (the sheet
rows at 12.5 km are −0.12 to 0.04), and a cumulus's repeat at 12.5 km (0.91) is its
base tile as designed. The rain deck is the case where they cannot, because
nothing but the sheet's 8.62 km pattern is in the sky. *Not checked:* whether this
reads on the screen as a repeat: this is the density at one altitude on a plan, not
the view from the ground.

*Motion (CLD-MOT-001, -002; `cloud_deck_motion`, passed).* In the rows for a 0.40
stratus and stratocumulus the body and the detail band both change with the gap
(a minute apart, body 0.360 / 0.352 and detail 0.886 / 0.879 at a split of 8 px;
a second apart 0.001 and 0.019 / 0.016), and the detail band changes more than the
body in every row (detail over body 2.5 at a minute, 34.7 / 31.1 at a second), so
MOT-002 holds. Two things the rows say that the PRD does not ask: a sheet's body
changes in a minute 2.6 times as much as a cumulus's (0.360 against 0.141 at 8 px),
which fits its masses being read at 2.5 times the base volume's frequency under the
same 2 m/s rise (a fit, not isolated); and the 3× erosion rise gives a sheet nothing
(detail change 0.886 against 0.885, 0.019 against 0.019 at a second, with the rise at
the body's rate), where it doubles a cumulus's at a second (0.010 against 0.005). MOT-001 was measured in the
engine on the pleasant and cloudy skies (above), not on a forced sheet type.

*Cost (CLD-PERF-001, -003).* Not re-timed against `d2a248a7f`. Within runs: the
opening fix made the forced pleasant sheet types 1.16-1.55× in the march and
1.20-1.42× in the bake against the sheet before it, the cloudy sky 0.97-1.03×, and
the shading fix is 0.95-1.04×. The dearest sheet view of the later run, a forced
pleasant stratus 10° up, takes 1.061 ms in the march and 1.270 ms with the bake,
against 1.020 and 1.062 ms for the baseline's worst view in the GPU table below: 1.04×
and 1.20× across two runs whose milliseconds differ by about 9%, so under the 1.5× of
PRD §10 Q4 on any drift that size, but not a measured ratio. The weather does not
choose a forced pleasant sheet today.

*What the audit leaves open:* the owner's judgement of the captures; the rain, snow
and thunder deck (full, even, repeating at 8.62 km, and now mottled); whether
`stratiform` should be set by the type; patches or rolls for stratocumulus; the
baseline's `d2a248a7f` timing was not re-run, only ratios within a run compare.

**The sheet's opening no longer jumps with coverage (2026-12-21, #7940).** The
audit's CLD-WX-003 cliff, a type 0 deck from 68% opaque at coverage 0.70 to 100% at
0.75, came from the sheet's opening: `gap` blended the weather map's law toward
`(1 - coverage) * CLOUD_SHEET_BREAK` by `morphology.w`, the stratiform share, which
is `smoothstep(0.55, 0.80, coverage)` and so a function of coverage. At full share
the column coverage is 1 everywhere and the gap is nothing, a whole deck. The fix
drops the blend: a sheet opens by `CLOUD_SHEET_OPENING - CLOUD_SHEET_OPENING_SLOPE *
excess` at every coverage, the law the fair sky already used, so the weather map
says which columns open at any coverage and the type, not the coverage, makes a
sheet (the design table's "Coverage meaning" row). `CLOUD_SHEET_BREAK` is gone, the
harness's controls carry its 1.7. The stratiform share still sets the storm scale,
the column ramp and the type the host picks; a cumulus deck does not read the gap.
The harness controls (`before the cliff fix`) restore the blend. Type 0 opaque
columns, the deck metrics with the type forced:

| Coverage | Before | After | After against coverage |
|---|---|---|---|
| 0.20 | 24.8% | 24.8% | +0.05 |
| 0.40 | 46.0% | 46.0% | +0.06 |
| 0.55 | 59.9% | 59.9% | +0.05 |
| 0.70 | 68.0% | 74.4% | +0.04 |
| 0.75 | 100.0% | 77.5% | +0.03 |
| 0.80 | 100.0% | 82.1% | +0.02 |
| 0.86 | 100.0% | 87.7% | +0.02 |
| 0.90 | not measured | 91.3% | +0.01 |
| 0.95 | not measured | 95.1% | +0.00 |
| 0.98 | not measured | 98.1% | +0.00 |
| 1.00 | not measured | 100.0% | 0.00 |

Type 0.5 is within 0.1 point of type 0 in every row. The pleasant, unclassified and
type 1 rows are as before to the digit, and the section harness's cumulus planes
differ from both controls by under 1e-3. The rows that moved:

| Row | Opaque columns | Direct sun | Soft share | Median edge px |
|---|---|---|---|---|
| snow, 0.80 | 100% → 82.1% | 0.000 → 0.032 | 0% → 0.6% | none → 5 |
| rain and thunder, 0.86 | 100% → 87.7% | 0.000 → 0.017 | 0% → 0.2% | none → 4 |
| cloudy, type 0.352, 0.70 | 67.9% → 74.3% | 0.085 → 0.069 | 2.9% → 1.5% | 5 → 5 |

*Rain, snow and thunder now have openings* (12-18% of columns), which is what
CLD-WX-003 asks of them and a different sky from the whole deck they had; their
edges are as crisp as a sheet's. The cloudy sky the engine draws covers more
(opaque 67.9% to 74.3%, direct sun 0.085 to 0.069), nearer its coverage of 0.70.
The section harness reads the cloudy sheet's footprint at 0.06 of the layer as 61.0%
to 68.3% and its edge, the depth over which a column rises from 10% to 90%, as
1140 m to 460 m (the pleasant sheet's is 510 m; the gate's floor is 300 m, now
applied to the cloudy rows too), with fewer small clouds (35 to 10 counted). The
cloudy sky's openings are therefore the more abrupt, not softer.

Gates, all in the harness: `opaque_follows_coverage` over every type 0 row of the
deck table (within 0.1 of the coverage, and between neighbouring rows the opaque
share rises within 0.1 of the coverage's own rise; a plain unit test runs the old
rows through it and it fails on 0.75); the section gates for the cloudy sheet; the
cumulus planes against both controls. The consistency check passes with the bake and
the march agreeing on the cloudy sky better than before (zenith 0.003 to 0.001; 30°
0.022 to 0.011, 10° 0.056 to 0.025, 5° 0.048 to 0.022, bake at 10 samples), with one
column of 1024 off by more than a quarter (view 0.703, bake 0.387) which the bake at
80 samples does not have: a thin edge the ten samples miss. The zenith gate allows
two such columns at the engine's samples and none at 80. `run_on_device` now tears
the rig down before it returns a gate's error, which used to surface as a leaked
image instead.

*Cost* (`cloud_deck_cost`, one run, the shipped shader against the shipped shader with
the blend restored): every cell 0.92 to 1.06 times, the null pair within 3%; the
dearest view, a forced pleasant stratus 10° up, 1.023 → 1.027 ms (1.00×), and with
the sky's bake added 1.228 → 1.228 ms. The engine's cloudy sky 0.93-0.99× in the
march; rain 1.06× at 10° up, 1.04× at 35° and 0.93× at 75°, inside the noise of the
runs. Pleasant and cumulus rows are unchanged, as the
law there is the same.

*Shading, motion, repeat.* The cloudy sheet's shading structure is as before
(type 0 0.033 / 0.091 / 0.175 and p90/p10 1.93; rain 0.026 / 0.078 / 0.160 and 2.01).
The cloudy sky's motion at a minute: body 0.432 → 0.388, detail 0.921 → 0.871 (detail
over body 2.13 → 2.24). On the repeat measure (`cloud_deck_repeat`) the rain deck at
8.62 km falls from 0.994 to 0.749 over 74% of the view (a reading, not isolated: its
openings now follow the weather map, which has not that period), and the cloudy sky at its 6.87 km rises
from 0.38 to 0.59 over half of the view (0.37 to 0.59 at 13.74 km): more of its
density is the sheet's own masses, which repeat, and less is the openings. Both are
still repeats, so CLD-SHAPE-009 is not met for a storm deck, and the cloudy sky's
repeat is stronger than it was; why is not isolated. Engine captures of the cloudy
sky as chosen and forced to type 0 and 0.5, four headings each, are in
`~/Downloads/cloud-types-7940/cliff-fix/`: a continuous mottled deck with crisp
openings, no rings and no grain; the owner has not judged them.

*Open from this:* CLD-WX-004 is due now that CLD-WX-003 holds (the bake's uniform
overcast term, which dims the ground a second time under a deck that now has
openings, is untouched); a type 1 deck does not respond to coverage above 0.80 (its
opaque share is 84.7% from 0.80 to 1.00); the storm deck's 8.62 km repeat;
no rain, snow or thunder capture in the engine (FNV has no rainy weather).

**GPU time.** The `d2a248a7f` shaders and noise against Phase 1, alternating in
one command buffer, 1280×720, 32 field positions per view, median of five, RTX
4070 Ti, milliseconds as baseline → Phase 1. The march runs in the harness's
compute shader, not the engine's composite pass (§2.6.2 says why the engine
brackets cannot do this).

| Sky | View 10° up | 35° up | 75° up | Shadow bake |
|---|---|---|---|---|
| pleasant | 0.552 → 0.606 | 0.597 → 0.439 | 0.431 → 0.289 | 0.033 → 0.073 |
| unclassified | 0.560 → 0.705 | 0.626 → 0.571 | 0.445 → 0.385 | 0.034 → 0.099 |
| cloudy | 0.649 → 0.744 | 1.020 → 0.681 | 1.006 → 0.564 | 0.042 → 0.117 |
| rain | 0.280 → 0.775 | 0.390 → 0.854 | 0.378 → 0.858 | 0.043 → 0.180 |

CLD-PERF-001 passes read as worst view against worst view: the march goes from
1.020 to 0.858 ms (0.84×), and march plus shadow bake from 1.062 to 1.038 ms
(0.98×), under the 1.5× of PRD §10 Q4. It does not hold sky by sky: rain's march
costs 2.2-2.8× its baseline, and the shadow bake 2.2-4.1×. Snow, thunder and the
sky probe's own march were not timed.

**Memory.** The cloud volumes are 8,519,680 B, 7.8 MiB more than the two R8
volumes they replace (CLD-PERF-002 allows 16 MiB).

**Generation time.** The volumes are generated on the CPU once per process,
in threads, and the column threshold is sorted on first use. Fog's two volumes
used to be the cloud volumes as well, so all of this is new boot time. Ryzen 9
7950X on a quiet machine, `taskset` to the cores shown, median of five, ms:

| Build | Cores | 128³ base | 32³ detail | Column threshold | Total | Fog volumes (before too) |
|---|---|---|---|---|---|---|
| release | 32 | 151.6 | 2.1 | 14.4 | 168 | 66.2 |
| release | 8 | 321.3 | 4.3 | 14.1 | 340 | 66.5 |
| release | 4 | 482.4 | 4.7 | 14.2 | 501 | 65.8 |
| dev | 32 | 235.2 | 3.1 | 19.5 | 258 | 114.2 |
| dev | 8 | 467.4 | 5.4 | 19.1 | 492 | 112.0 |
| dev | 4 | 743.8 | 7.3 | 19.2 | 770 | 111.3 |

The base volume gains only 2.1× from 8 to 32 cores. No requirement bounds this
time.

**Open.** Far, low cumulus still show grain. The openings of an overcast keep a
faint pale outline, and one opening of the FNV cloudy sky has a pink patch of
unknown cause. Cumulus keep a pale line along their lower edges. It is direct
sunlight on thin cloud: without the sun term the line goes, and so does the
cloud's form; without the depth dimming it stays. The rim roll-off barely reaches
it (the FNV pleasant capture reads 221 before and 218 after, on 8-bit levels,
against 201 inside the cloud). Rain, snow and thunder are still a complete sheet.
Rain was captured in the engine (Skyrim) before the last rim change; snow and
thunder were not.

---

## 3. Sequencing

| Step | State |
|---|---|
| Bloom bright-pass (the overdrive fix) | **DONE** `62a09fd9` |
| Shared `include/sky.glsl` + `SkyDome` guard | **DONE** `b7abdaa5` |
| `GpuImageDesc` cube support | **DONE** |
| Cubemap resource + `sky_cube.comp` bake | **DONE** |
| Construct + dispatch in `VulkanContext` / `draw_frame` | **DONE** — baked every frame before the geometry pass |
| Bind into scene set 1 / binding 20 + ready flag | **DONE** — a dedicated binding rather than the bindless array; see below |
| RT miss + bounded-path escape consume it | **DONE** |
| Volumetric cloud march into the cube | **DONE** |
| Background pass adopts the cloud march | **DONE** `564d0d2f` |
| Sourced, calibrated cloud lighting (Hillaire 2016) | **DONE** `564d0d2f` |
| Adaptive view march (Schneider & Vos 2015) | **DONE** `9ac8a929` |
| Geometric self-shadow march | **DONE** `5d5d6ddd` |
| Temporal jitter of shadow samples (striation) | **DONE** |
| Prefiltered mips for rough reflections | Implemented — GPU energy/lobe test and in-engine capture |
| Irradiance projection for ambient | **DONE** — nine-coefficient GPU SH projection at scene set 1 / binding 21 |
| Weather-driven cloud morphology | **DONE** — precipitation/thunder form broader, denser storm decks; explicit WTHR cloud taxonomy remains TODO |
| Palette-preserving Rayleigh/Mie sky structure | **DONE** — analytical bridge pending a full atmosphere LUT |
| Far-to-near composite, 9 km upper plane, aerial perspective | **DONE** 2026-10-20 (§2.4) |
| World-anchored cloud field | **DONE** 2026-10-20 (§2.4) |
| Creation-era `NAM1` cloud-layer selection | **DONE** 2026-10-20 (§2.4) |
| Per-column deck coverage (2D weather map) | **DONE** 2026-10-20 (§2.5) |
| Position-dependent cloud shadows | **DONE** 2026-10-20 (§2.5) |

### Reflection filtering (2026-09-14)

The 128² cube now allocates eight mip levels. `sky_prefilter.comp` computes
levels 1–7 with 256 deterministic GGX importance samples per texel, following
[Karis 2013, Pre-Filtered Environment Map](https://cdn2.unrealengine.com/Resources/files/2013SiggraphPresentationsNotes-26915738.pdf).
Every dispatch reads a **base-level-only** cube view and writes a disjoint
single-mip storage view. The base bake is made visible to compute; filtered
writes are made visible to fragment sampling. Resources remain per frame slot.
Storage rises from 786,432 to 1,048,560 bytes per slot.

Reflection misses translate the existing `roughness * 8` hit-texture bias back
to roughness and explicitly select the corresponding sky mip. Exterior
distance/RT-disabled reflection fallbacks use the same filtered sky. Diffuse
path escapes and clear glass retain mip zero. Explicit LOD avoids undefined
derivatives in divergent ray paths. This does not yet replace the surface
shader's historical roughness cutoff or its heuristic specular energy factor.

Verification: the isolated GPU test runs the actual shader against a constant
HDR cube and a bright +X face. It checks every mip/face/texel for constant
radiance preservation, bounds the directional result, and verifies the lobe
spreads to adjacent directions. It passed on the RTX 4070 Ti, including a run
with Khronos synchronization validation enabled and no reported API hazards.
Run it with:

```bash
cargo test -p byroredux-renderer \
  vulkan::sky_cube::filter::tests::gpu_filter_preserves_constant_radiance_and_broadens_a_lobe \
  --lib -- --ignored --exact --nocapture
```

The Skyrim sky capture exercised bake + filtering at about 0.16 ms total on
the RTX 4070 Ti. This is an observation, not a controlled performance delta.
The full-scene validation capture also reports water push-constant, texture
copy-size, and buffer-fill hazards outside this pass; it is not a clean
renderer-wide validation result.

### Diffuse exterior illumination (2026-09-14)

`sky_irradiance.comp` projects the freshly baked base cube into nine real,
order-two spherical-harmonic coefficients. It integrates exact cube-texel
solid angles and pre-applies the clamped-cosine bands, so the stored result is
Lambertian outgoing radiance (`E / pi`), not raw irradiance. The 144-byte
per-frame buffer is bound at scene set 1 / binding 21 together with the cube.

`exteriorSkyDiffuseOr` reconstructs the result at the shading normal. On an
exterior surface it replaces the old hand-authored ambient fallback; while the
path tracer is active it cross-fades only the untraced share, avoiding a second
copy of sky energy. This makes cloud cover and authored sky colour affect
terrain and geometry even when the indirect-ray budget fades out. The fallback
itself is unoccluded — nine SH coefficients carry no local-visibility data —
and that is fine because every consumer applies its own occlusion term
(W3.15 consumer verification, 2026-09-18): `triangle.frag`'s primary
diffuse ambient multiplies the SH result by `combinedAO`, and
`groundcover_blade.frag`'s ambient is gated by §12.1's dedicated
`skyVisibility` canopy-occlusion term. The remaining
`exteriorSkyRadianceOr` sites (reflection/path-escape misses in
`raytrace.glsl`, `lighting.glsl`, `water.frag`, `triangle.frag`) are
escaped-ray sites by construction — a traced ray that reaches the sky
genuinely sees it, so occlusion is structurally inapplicable there. The
`sky_visibility_pin` source test holds both diffuse gates so neither can
silently regress.

Verification uses the actual projection shader in the isolated Vulkan test.
A constant HDR cube must reconstruct exactly at three normals; a bright +X
cube face is checked against an independently integrated cosine reference over
124 normals. The latter permits the expected order-two ringing at its hard
edge, while still catching coefficient order, cube orientation, normalization,
and buffer visibility bugs. The test passed on the RTX 4070 Ti with Khronos
synchronization validation enabled.


**The ground under the diffuse sky (2026-11-27).** Below the horizon the cube
paints the weather's `SKY_LOWER` and horizon colours, which are a backdrop, not
light. Projected as sky, they lit downward faces about as hard as upward ones (at
FO3's The Pitt noon, 0.68 against 0.69 on the white-surface scale, an offline
estimate without clouds, while the sun on flat ground was 0.27). So for the nine
coefficients only, `sky_irradiance.comp` replaces the lower hemisphere with a
Lambertian ground: `albedo × (sky irradiance on flat ground / π + sun_illuminance
× max(sun_dir.y, 0))`. The albedo is `SKY_GROUND_ALBEDO` (0.2, chosen, not
measured from the terrain). The visible sky, the prefiltered reflection mips and
escaped-ray samples keep the painted sky. `SkyParams::ground_albedo` is 0 on the
reference scenes (`ReferenceEnvironment`), whose probes have no ground and are
rendered against the sky as it is, so those rungs see the same projection as
before. The sun term ignores cloud shadow on the ground. This does not add sky
**visibility**: an untraced surface facing up still receives the whole sky.

### Joining weather clouds and explosion smoke

`include/medium_transport.glsl` now owns Henyey–Greenstein scattering and
homogeneous Beer–Lambert slab integration for both sky clouds and local
fog/combustion. The integral has a cancellation-safe vacuum limit, preserving
thin wisps and zero-extinction emission without over-brightening dense smoke.
Density generation, transport, albedo, and emission remain producer inputs:
cloud droplets must not inherit soot absorption or combustion temperature.

The local-volume path already transports fuel, temperature, soot, and velocity
with cooling, wind, buoyancy, and turbulence; see
[procedural volumetric fog](procedural-volumetric-fog.md). Cloud self-shadowing
and multiple scattering are not yet shared with that path. Next steps must
join the optical treatment while retaining the sky shell and local explosion
domains and their very different spatial scales.

### ~~Weather-driven direct-sun attenuation (2026-09-14)~~ — superseded by §2.5

The exterior directional upload used to apply a weather-wide
`exp(-2.5 * coverage)` after the time-of-day ramp. Clear weather was not
unchanged as intended: "pleasant" maps to coverage 0.40, so every clear sky
lost 63% of its sun (FNV noon illuminance 0.37), auto-exposure compensated for
the dim ground, and the sky blew out to white. The clouds were also lit by the
dimmed value although their march self-shadows. Replaced 2026-10-20 by the
position-dependent cloud-shadow map (§2.5).

### Sun-disc luminance floor (engine constant — record)

`shaders/include/sky.glsl` (the shared sky implementation, §2.1) lifts the
authored sun-disc term by a luminance ratio only, floored at
`local_sky_lum * 1.8 / disc_lum` (never attenuating — `max(1.0, …)`): the
authored `disc_color × sun_intensity × sun_glare` product reaches the horizon
glow's own scale only for bright-authored suns (FNV's [1.0, 0.49, 0.16] at
×3.5), and Skyrim's dim [0.33, 0.10, 0.0] slid under the horizon glow and
rendered no disc at all — a diffuse bright band with no sun in it. The 1.8
multiple is an engine calibration choice (documented only in the shader
comment before this entry): it shapes every golden-hour capture, so a retune
belongs beside this note. Hue is preserved (the ratio multiplies all
channels), and noon discs already dominate so the floor never fires there.

### The sunset hold (TOD key chain)

`weather.rs`'s time-of-day key chain holds `TOD_SUNSET` twice: the sun touches
the horizon at the authored `sunset_end`, and the key chain keeps the sunset
palette from `sunset_begin` through `sunset_hold_end = sunset_end` (clamped
inside `(sunset_begin + 0.05, night − 0.05)` so the chain stays strictly
increasing on broken-data extremes), before `TOD_NIGHT` takes over at
`night = (sunset_end + 2.0).max(sunset_begin + 0.1)`. Without the hold the
palette interpolates straight from sunset into night across the sun's own
descent, halving the golden hour the authored colours describe. Every
golden-hour capture rides this key shape.

### Weather-driven cloud morphology (2026-09-14)

The cloud shell now derives continuous morphology from the weather fields
already present in `SkyDome`: rain/snow precipitation and thunder frequency.
Fair weather retains the original broken-cumulus profile. Storm weather lowers
the cloud base, raises and broadens the top, reduces horizontal frequency, and
reduces erosion, yielding coherent deep decks instead of simply increasing
opacity. This affects the shared `cloud_march`, therefore the direct
background and baked reflection/GI sky cannot diverge.

This is deliberately not a guessed mapping from a cloud texture filename to
stratus/cumulonimbus. WTHR’s authored layers and per-TOD tints remain the
colour/detail authority; an explicit, evidence-backed taxonomy can refine the
morphology controls later.

**The thunder input is decoded, not divided (2026-11-11).** WTHR DATA byte 10
is an inverted slider. UESP `Skyrim Mod:Mod File Format/WTHR` gives it as
"255 low to 15 high", and xEdit's FO4 definition defaults it to 255. The old
`byte / 255` therefore read every untouched fair-weather record as a full storm.
That covers Skyrim 77/84, FNV 50/63, Oblivion 22/37 and FO3 15/27. Those skies
got the storm deck, the 1.7× storm drift (§2.4) and, on Oblivion, whose clear
weathers all author a lightning colour, a flash about 0.8 times a second.
`lightning_frequency` (`env_translate/sky_weather.rs`) now maps 255→0 and
15→1. Bytes below 15, which the CK displays as "low", map to 0.

The byte alone does not say whether a weather has lightning:
- FO4 authors 137 on 34 of its 36 pleasant weathers.
- FO3/FNV author 50 or 15 on every cloudy weather.
- Classification isn't the gate either. Oblivion's gate storms are classified
  none, yet UESP's Oblivion Gates page has thunder "occasionally heard". FO4's
  radstorms are classified snow.

In the vanilla masters (Oblivion, FO3, FNV, Skyrim, FO4: 282 WTHRs), the
weathers that storm are exactly those whose SNAM lists a Thunder-typed (3)
sound, and no FO3/FNV weather lists one. So a weather without one decodes to
0. **This gate comes from the data, not from documented engine code.** The
CS/GECK/CK wikis say only that thunder sounds play "when a lightning strike
is initiated by the system". Starfield's WSLD sound list has no type, so
Starfield weathers decode to 0 until that list is understood.

The composite flash (`composite.frag` `weather_precipitation`) now takes
frequency as a rate only. Its brightness used to scale by frequency, which
would have erased the decoded Skyrim storms (246 → 0.04) and FO4 rain
(250 → 0.02). Pinned by
`lightning_frequency_decodes_the_inverted_byte_behind_a_thunder_sound` and
`parse_wthr_snam_thunder_sound_sets_the_lightning_signal`.

**The precipitation overlay's motion is integrated (#7566, 2026-11-30).** The
rain grid's slant and fall, the snow's sideways drift and the lightning burst
count follow the live wind and thunder values. The composite used to multiply
those rates by the session time, so during a cross-fade the speed was
`rate + time · d(rate)/dt`: half an hour in, a falling wind ran the rain
upward at ~35 grid cells/s. `advance_precipitation_motion` now adds them up on
the host beside the cloud deck's drift (`CloudSimState::precipitation`), and
the shader reads `CompositeParams::precipitation_motion`. The deck had the
same fault (#6939), as did the water normals (#7563). The snow's fall rate and
the aurora's are constants and stay `rate · time`.

### FO3/FNV weather evidence (2026-09-14)

Direct WTHR record inspection confirms that a filename is not a cloud-type
field. FNV `NVWastelandClear` uses `NVCloudlight.dds`; `NVWastelandHazy` uses
`NV_WastelandUpperSky2.dds`; `NVBlackMountainWeather` and
`NVSearchlightWeather` select different regional upper/overcast layers. FO3
similarly distinguishes `WastelandClear` (mostly `Alpha.dds` placeholders),
`WastelandEast` (`WastelandCloudCloudyUpper01.dds`), and `UrbanOvercast`
(`UrbanCloudOvercastUpper01.dds`). These assets occupy DNAM/CNAM/ANAM/BNAM
slots alongside non-cloud assets such as star fields and full-sky layers.

Therefore the procedural generator must retain the parsed layer slot and its
authored tint/opacity as data, then classify *role* (upper cloud, lower cloud,
horizon/full-sky, celestial) from the record/asset content. It must not infer
density or morphology directly from a path containing `cloud`; doing so would
turn starfield/horizon assets into false cloud cover and erase the distinct
wasteland climates the records actually author.

### Palette-preserving atmospheric structure (2026-09-14)

`sky_atmospheric_inscatter` augments the authored vertical WTHR gradient with
a low-amplitude Rayleigh angular phase and forward Mie haze toward the sun.
It derives its tints from the authored horizon, zenith, and sun colours rather
than imposing a generic Earth-blue palette, so desert, ash, snow, and modded
weather palettes remain recognizable. The cloud shell then composites its own
transmittance over the clear-air result; only `include/clouds.glsl` consumes
the canonical weather coverage lane.

This is a controlled bridge, not a replacement for a transmittance /
multiple-scattering LUT. It adds the previously missing sun-relative sky
variation while retaining the low cost and shared background/cubemap function.
The phase structure follows the atmosphere/cloud approach discussed in
[Hillaire’s SIGGRAPH 2016 Frostbite course](https://blog.selfshadow.com/publications/s2016-shading-course/).

The final deterministic Skyrim capture differed from the pre-extraction
capture by normalized mean absolute error `3.83e-8` (ImageMagick), confirming
that sharing the optical code preserved the current sky appearance. This is
a refactoring check, not evidence that the remaining sky realism work is done.

### FO3/FNV climate evidence (2026-09-14)

Read directly from the installed `Fallout3.esm` and `FalloutNV.esm` with
`dump_wthr_subs`. The following are authored inputs, not inferred cloud types:

| Weather | Classification | Authored layer assets (excluding alpha.dds) |
|---|---|---|
| FNV `NVWastelandClear` | Pleasant | `NVCloudlight.dds` |
| FNV `NVWastelandHazy` | Pleasant | `NV_WastelandUpperSky2.dds` |
| FNV `NVBlackMountainWeather` | Pleasant | `wastelandcloudcloudyupper01.dds` |
| FNV `NVSearchlightWeather` | Pleasant | `urbancloudovercastupper01.dds` |
| FNV `NVWastelandClearNight` | Pleasant | `NVWastelandStarfieldSky.dds` |
| FO3 `WastelandClear` | Pleasant | `WastelandCloudHorizon01.dds` |
| FO3 `WastelandEast` | Pleasant | cloudy upper + horizon 01 + cloudy lower |
| FO3 `UrbanOvercast` | Cloudy | overcast upper + horizon 02 + overcast lower |

Classification alone therefore cannot recover wasteland cloud coverage or
shape. Weather-layer slots can contain a starfield or a complete sky texture,
so treating every layer's alpha as cloud density would also be incorrect.
The climate adaptation must distinguish those asset roles, retain authored
layer motion/tint and time-of-day lighting, and translate the cloud inputs
into canonical generator parameters at EXAL. No cloud-type mapping is claimed
implemented by this evidence collection.

---

### The interior outdoor-sky lane (#4927, 2026-10-01)

Interiors carry **two skies**: the room's own XCLL lighting for surfaces,
and the worldspace-scoped outdoor palette (`SkyParamsRes` survives the cell
transition, #1199; an interior-only boot installs the canonical procedural
default, #4902) as the *portal palette* — what windows, apertures and
volumetrics see. `byroredux/src/render/sky.rs`'s `build_sky_params`
assembles the lane every frame; nothing is re-derived in the render loop
(#4902 removed that fallback).

The #2226/#3323 "interior sky is isolated" rule is **superseded in
practice** by this split: interior *surface* lighting stays isolated (XCLL
ambient/directional — `weather_system` never writes an interior's
`CellLightingRes`), while the outdoor palette is deliberately carried into
interiors for the portal, the aperture background and the portal sun. The
lane's pieces:

* **Interior ambient cube** — `interior_dalc_cube` reads the cell's XCLL
  `directional_ambient` (plus specular colour/fresnel power) into
  `SkyParams.dalc_cube` each frame. This is a per-frame read of authored
  data, not a bake; the weather-sampled `current_dalc_cube` on
  `SkyParamsRes` belongs to the exterior side of the lane.
* **`sky_lower.w` modes** — the composite packs the interior outdoor-sky
  mode into `sky_lower.w`: `0` = no outdoor sky, `1` = Show Sky
  (`InteriorSkyExposureRes`, from XCLL/Show Sky), `2` = bounded aperture.
  Night-sky details (stars, moon, aurora) gate on
  `depth_params.x <= 0.5 && sky_lower.w <= 0.5` so an interior that shows
  the sky keeps its night details even though the room's weather gate is
  off (#4908).
* **`jitter.w` = `is_exterior`** — the camera UBO's jitter vec4 carries the
  exterior flag in `w` (1.0 exterior, 0.0 interior / no exterior load). It
  gates `triangle.frag`'s half-sky reflection/refraction miss blend, the
  exterior-glass branch, and the ambient fallback: the
  `SkyParams::default()` clear-noon zenith must not bleed into interior
  glass (#1125 / REN-D9-NEW-01).
* **Portal-cloud lighting (#4839)** — the interior's portal palette calls
  `outdoor_sky_params` with `cell_directional = None`, so clouds seen
  through a window are lit by the exterior's own sunlight colour
  (`WeatherSkyState::sunlight_color`, HNAM-dimmed, cloud-transmittance
  scaled) instead of the room's XCLL key — matching the same weather
  outdoors.
* **`portal_sun` (#4909)** — direction is the outdoor `sun_direction`;
  radiance is the outdoor `sun_illuminance` (the same value that lights the
  exterior terrain — sunlight colour × dimmer × daylight fraction × cloud
  transmittance), black below the horizon. Volumetrics consume it only
  after a geometry ray proves an opening.
* **`exterior_zenith_color` (#3323)** — the window-portal escape colour for
  `triangle.frag`'s clear-depth portal pixels; pinning it to the default
  made every FNV interior window transmit clear-noon blue at 03:00.

| Piece | Consumer | Gate |
|---|---|---|
| `interior_dalc_cube` (XCLL cube) | scene UBO `dalc_cube` | `interior_xcll_cube_reaches_sky_params_without_exterior_resource` (`render/sky.rs`) |
| portal palette assembly | `portal_outdoor_sky`, `exterior_zenith_color` | `interior_only_session_bakes_procedural_outdoor_sky`, `interior_without_an_outdoor_environment_gets_no_portal_sky`, `stale_exterior_sky_params_res_does_not_leak_into_interior` |
| `sky_lower.w` 1/2 modes | `weather_sky_details` (include/sky.glsl) | `night_sky_details_follow_the_outdoor_palette_not_the_weather_flag` (`sky_dome.rs`), `interior_portal_sky_preserves_room_weather_gate` (`context/frame_params.rs`) |
| `jitter.w` is_exterior | `triangle.frag` glass/ambient branches | jitter-pin batch in `shader_constants.rs` (#1125) |
| portal-cloud lighting | cloud shell's `sun_illuminance` | `interior_portal_sky_clouds_are_lit_by_the_exterior_sunlight` |
| `portal_sun` direction/radiance | volumetrics light shafts | `interior_only_boot_uses_live_clock_for_portal_sun`, `the_portal_sun_is_the_sun_above_the_clouds` (dimmed renderer-side by the camera's cloud column, `volumetric_sun_uses_portal_lane_only_inside`), `interior_portal_sun_stays_dark_below_horizon` |
| Show Sky exposure | aperture background | `show_sky_interior_allows_open_sky_visibility_without_exterior_lighting` |

EXT-D4-01 (a stale `SkyParamsRes` misreading as a lighting regression)
follows from this gap: the lane above is the contract that turn of events
violates.

---

## 4. Harness

The measurements above are reproducible, and any change to this layer
should be checked the same way — `cargo test` cannot see any of it.

```bash
./target/release/byroredux --game skyrim_se --new-game \
  --camera-pos 5000,10500,-49000 --camera-forward 0.2,0.15,-1.0 \
  --bench-frames 180 --screenshot out.png
```

Framing is deliberate: above the terrain, so the frame is pure sky with
the below-horizon `SKY_LOWER` band visible for reference. Add
`--render-debug-mode composite_term` for the pre-bloom, pre-tonemap,
linear scene — that view is what separates a sky-assembly change from a
tone-mapping or bloom change.

Two traps, both hit while producing the numbers above:

* **Screenshots are sRGB-encoded.** The swapchain is `B8G8R8A8_SRGB`, so
  PNG values must be sRGB-decoded before being compared against authored
  linear colours.
* **A recompiled `.spv` does not reliably trigger a `cargo` rebuild.**
  `include_bytes!` dependency tracking did not pick up the regenerated
  SPIR-V, so captures silently ran a stale binary and produced a
  ~6.9/255 mean "regression" that did not exist. Always
  `touch crates/renderer/src/lib.rs` after `glslangValidator` and before
  `cargo build`, and establish the run-to-run noise floor (two captures
  of the same binary) before trusting any delta.
