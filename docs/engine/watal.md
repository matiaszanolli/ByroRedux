# WATAL — Water Abstraction Layer

**WATAL** (Water Abstraction Layer; pronounced "WAH-tal") is the canonical
translation tier for **water** — the surfaces, volumes, flow, and submersion the
engine renders *and* simulates: the per-game WATR records and cell/worldspace
water planes that today feed only the shader, plus the buoyancy, currents,
swimming, and drowning that no game's data authors at all. It is the sibling of
[`nifal.md`](nifal.md), [`exal.md`](exal.md), and [`physal.md`](physal.md): where
NIFAL translates per-game **NIF geometry/material** data, EXAL translates per-game
**ESM environment** data, and PHYSAL translates per-game **Havok physics** data,
WATAL translates per-game **water authoring** into one canonical water state that
the renderer *and* the physics solver consume identically for every game.

"Abstraction" is the brand; the mechanism is **canonical translation** (per-game
`Imported*` → one resolved, game-agnostic representation). The verbs stay
`translate` / `canonical` / `resolve`; **WATAL** names the layer as a whole.

**Status**: ACTIVE (design 2026-06-19; implementation checkpoint 2026-09-04).
The layer is now double-ended in production: canonical WATR/XCLW/XCWT state feeds
the renderer, while dynamic Rapier bodies receive `WaterContact`, buoyancy,
submerged damping, and bounded current drag from the same `WaterFlow`. Phase 0 is
closed; Phase 1 and Phase 2 are partial. Character swimming and bounded drowning
damage are live; W0's Skyrim/FNV real-data waterline smoke is closed, while the
remaining Skyrim tail, character traversal, and wider shoreline/LOD visual
matrix remain open. The verified Skyrim underwater fog tail is now promoted;
localized surface disturbance emitters and transient
`SplashEvent`/`RippleEvent` markers plus concrete spatial audio are now live.
The CELL boundary now preserves XCLW as a tri-state: absent **or a "default"
placeholder** (`0x7F7FFFFF` FLT_MAX, `0x4F7FFFC9`) means inherit the WRLD
default, a finite authored height overrides it, and the `#INT_MIN#` no-water
sentinel suppresses a plane. Until 2026-11-25 FLT_MAX was read as dry, which
removed every cell that takes the worldspace height: Boston Harbor and the lower
Charles (FO4), the Sea of Ghosts (Skyrim), the Colorado below Hoover Dam (FNV)
and reaches of the Potomac (FO3). xEdit names the value `Default` for this
field; UESP calls it "no water present". The shipped terrain decides it: those
cells' low ground forms the sea and rivers, meeting the authored river heights.
An inherited plane wholly under its LAND tile spawns nothing.

**Goal**: every supported engine version (Oblivion / FO3 / FNV / Skyrim LE/SE /
FO4 / FO76 / Starfield) translates its native, per-game water authoring into **one
canonical, fully-resolved representation** through a single explicit `translate()`
boundary. The renderer (RT reflection/refraction, Fresnel, flow, foam, caustics,
underwater fog) **and** the physics solver (buoyancy, flow currents, swimming,
drowning) consume the canonical representation **identically for every game** — no
per-game branches downstream, no `Option` "resolve-it-later" fallbacks, no
render-time heuristics.

This is the same doctrine NIFAL formalises (never per-game branches in the shader; translate at the parser→Material boundary — see [`architecture.md`](architecture.md) §7; the GameVariant pattern in [`per-game-translation-survey.md`](per-game-translation-survey.md)), now applied to the water pipeline. WATAL is **double-ended** like PHYSAL: water authoring feeds two
distinct sinks (renderer + solver), so the boundary resolves both concerns into
one canonical spec.

---

## 0. Render-hardening step-0 — the "near water" device-loss was TWO bugs, both *not* water

The reported crash ("the renderer crashes when I get near water") turned out to be
**two independent exterior-streaming bugs stacked on the same symptom** — neither a
water fault. Water only *appeared* implicated because Skyrim's lake/mill/coastal
cells are dense streaming cells (the confirming cell was `BleakfallsBarrowPath`,
grid 2,-10). WATAL records both here because water cannot be exercised in an
exterior cell until streaming stops losing the device. **Both are fixed and
GPU-confirmed** (2026-06-20, RTX 4070 Ti): a fly-through of the cells that always
crashed now loads `(2,-10)` clean and holds ~100 fps with **0 device-loss**.

Method note: the first two written-up theories (RT-cost TDR; static-BLAS
use-after-free) were **both wrong** — refuted by measurement, see §0.3. The real
causes were found only after adding *unconditional per-frame* CPU/GPU phase
instrumentation (`CpuFrameTimings` → `systems/debug.rs` `cpu_ms:` line) and reading
the decisive `cpu_ms` of an actual slow frame. The lesson is in
`feedback_speculative_vulkan_fixes`: instrument and read the failing frame; do not
theorise a Vulkan cause you can't see.

### 0.1 Bug A — physics freeze (the multi-second stall, *not* a GPU fault at all)

The decisive log: a `dt=3170 ms` frame with `cpu_ms: fence_wait=0 …
atw_scheduler=3005`. `fence_wait=0` means the GPU was **not** the bottleneck — the
3 s was pure CPU inside the scheduler. Cause: every streamed Skyrim NPC attaches a
`RagdollTemplate` (18 bodies, each `motion=Dynamic`), spawned **awake** with no
terrain collider, so they free-fall forever. After flying through a few cells,
`physics_sync_system` was stepping **~3000 awake dynamic bodies** every frame →
multi-second CPU stall. That stall starved frame submission and ultimately
manifested as a device-loss downstream.

**Fix (landed, `crates/physics/src/sync.rs`):** in `register_newcomers`, spawn
dynamic bodies **asleep** (`body_builder.sleeping(true)`) and replace the
`pw.wake()` on registration with `pw.update_query_pipeline()` — newcomers no longer
force the whole island awake. Regression test
`sleeping_dynamic_newcomer_does_not_fall_or_pin_sim` (`world.rs`). **Confirmed:**
`atw_scheduler` dropped from **3005 ms → 1 ms** across the full flight. (The proper
*complement* — a terrain/water-plane collider so genuinely-woken bodies rest on the
ground instead of falling — is WATAL §7 Phase 2 + a PHYSAL item, not done yet.)
**#5544 caveat:** since rapier 0.36, "asleep" is asleep-until-processed, not
asleep-until-touched — the begin-touch strong-wake wakes every brand-new collider
on its first stepping frame's narrow phase, so `PhysicsWorld::step` re-sleeps each
`spawn_sleep_pending` newcomer still at its spawn pose after that frame (and drops
its settle force-crossings from the impact batch). The cost contract above holds
through that explicit re-sleep.

### 0.2 Bug B — stale RT-geometry descriptor (bindings 8/9 use-after-free)

The signature that isolated it: device-loss on streaming `(2,-10)`, with the last
*healthy* frame showing **cheap GPU passes** (`main_render=8.7 ms`) and a ~5 s GPU
hang before TDR — a GPU **page fault**, not a cost overrun. Confirmed by a 4-reader
+ adversarial-verify investigation (`device-loss-ssbo-blas-uaf` workflow, HIGH
confidence, verify pass could not refute it). Mechanism:

1. Crossing into a denser cell grows the **global geometry SSBO**
   (`MeshRegistry::rebuild_geometry_ssbo`, `mesh.rs`) — it allocates a **new**
   `VkBuffer` and defers-destroys the old one (`DEFAULT_COUNTDOWN ==
   MAX_FRAMES_IN_FLIGHT == 2`). E.g. 1351207 → 1363605 verts.
2. The RT-shading descriptor **bindings 8/9** (`GlobalVertices`/`GlobalIndices`,
   `scene_buffer/descriptors.rs::write_geometry_buffers`) were written **only once**
   at scene setup (`scene.rs`). Nothing re-pointed them after the realloc — the
   comment in `mesh.rs` *claimed* they were updated "in the same frame," but the
   verify pass proved that update was never wired up.
3. So bindings 8/9 kept naming the **old** buffer. At frame N+2 the deferred-destroy
   tick frees that `VkBuffer` while the descriptor still points at it; the next RT
   ray-query hit-fetch (`getHitUV`/`getHitTriNormal`, reflection/refraction/GI
   paths in `triangle.frag` via `raytrace.glsl`) dereferences freed device memory →
   page fault → ~5 s TDR → `VK_ERROR_DEVICE_LOST`. The 2-frame countdown is exactly
   why the loss lands a couple of frames *after* the healthy cell-stream frame.

The **raster** path never hit this — it re-fetches the global buffer fresh every
frame (`draw.rs` `cmd_bind_vertex_buffers`). Only the once-bound RT descriptor
dangled, which is why it surfaced only in the RT era and stayed invisible to
`cargo test` + sync-validation (a stale-descriptor UAF is not a missing-barrier
hazard).

**Fix (landed):** re-point bindings 8/9 for the **current** frame **every frame**
inside `draw_frame`, immediately after the deferred-destroy tick (i.e. *after* the
fence wait, so `descriptor_sets[frame]` is provably idle) — mirroring `write_tlas`
(binding 2, already re-pointed per frame) and the raster path's per-frame rebind.
Self-healing: any realloc is picked up within the 2-frame window, before the old
buffer is freed. Site: `crates/renderer/src/vulkan/context/draw.rs` (the
`write_geometry_buffers(&device, frame, …)` call after `tick_deferred_destroy`); the
stale `mesh.rs` comment was corrected to document why the rebind lives in
`draw_frame` and not at the realloc site (re-pointing at the realloc site, before
the fence wait, would be a descriptor-update-while-in-use hazard — bindings 8/9 are
not `UPDATE_AFTER_BIND`). **No new barriers, no `device_wait_idle`.**

**GPU-confirmed:** `(2,-10) BleakfallsBarrowPath` loads clean ("92 entities, terrain
BLAS 1/1"), 0 device-loss, recovers to 97–106 fps. The only residual hitch is a
single ~200–290 ms `atw_post`-dominated frame on cell-load (synchronous per-cell
upload cost, then bounded by the *MAX_CELLS_SPAWNED_PER_FRAME* cap, which has
since been removed) — GPU idle (`fence_wait=0`), nowhere
near the ~2 s watchdog; a separate perf item, not a fault.

### 0.3 Refuted alternatives (recorded so they aren't re-investigated)

- **RT-cost TDR from the denoiser overhaul (commit `6b061120`)** — *refuted* by the
  ~7 ms GPU measurement (≈280× under the ~2 s watchdog). The `dt` values are the
  device-loss *host-block symptom*, not a 2 s GPU frame. The RT overhaul is fine.
- **Static-BLAS use-after-free in `evict_unused_blas`** — *refuted as the active
  crash*. The original §0 confidently blamed this; the deferred-destroy fix to
  `evict_unused_blas` was landed and **did not stop the crash** (tell: no "BLAS
  eviction: freed" log lines — eviction never even fired during the burst). The
  change is **kept as latent `MEM-01` hardening** (the invariant is still correct;
  it just wasn't the bug). The real geometry UAF was bindings 8/9 (§0.2), which the
  later investigation proved BLAS do **not** touch (BLAS reference **per-mesh**
  buffers by device address, never the global SSBO).
- **Geometry-SSBO realloc dangling the BLAS device address** — *refuted*; BLAS bake
  the **per-mesh** `vertex_buffer`/`index_buffer` address, which `rebuild_geometry_
  ssbo` never touches. (The realloc *did* dangle a descriptor — bindings 8/9 — but
  that is a shading-read UAF, §0.2, not a BLAS/TLAS address fault.)
- **Water render fault** — *refuted*; water draw is RT-gated, a 4-vertex quad, every
  `water.frag` RT helper early-outs. The mill-pond scene renders correctly post-fix.
- **VRAM exhaustion** — *refuted*; an OOM surfaces as a caught `anyhow::Err`, never
  `DEVICE_LOST`.

> **Shared dependency:** both fixes share the Rapier/GPU lifecycle discipline with
> the exterior-reroute and the WATAL Phase 2 buoyancy work — "free a resource (or
> re-point its descriptor) only with respect to the frame that referenced it" is the
> same rule as "wake/sleep a body only when the sim genuinely changed." §7 Phase 2
> co-designs them — and Bug A's missing terrain collider is literally the WATAL
> water-plane-collider precursor.

---

## 1. The three-tier model (double-ended)

```
                 parse                    translate()                consume
  ESM/NIF  ───────────────▶  Imported*  ────────────────▶  Canonical  ──────┬───▶  renderer
  (WATR DATA/DNAM/NAM2-4/    (raw, per-game     (one site:      (resolved,    │     (water.frag:
   GNAM/XCLW/XCWT,            WatrRecord,       resolve_water_  game-agnostic │      reflect / refract /
   BSWaterShaderProperty)     WorldspaceRecord) material folds  components +  │      foam / caustics)
                                              in every quirk)   a Resource)   │
                                                                              └───▶  physics solver
                                                                                    (buoyancy / flow /
                                                                                     swim / drown)
```

| Tier | What it is | Where it lives | Rule |
|---|---|---|---|
| **Raw / `Imported*`** | A faithful, per-game decode of the WATR wire format (Oblivion DATA ~102 B, FO3/FNV DATA 196 B, Skyrim DNAM 252 B+) + cell `XCLW`/`XCWT` + worldspace `NAM2`/`DNAM`. May carry `Option`s and undecoded `raw_data`/`raw_dnam` tails. **Allowed to be messy.** | `crates/plugin/src/esm/records/misc/water.rs`, `crates/plugin/src/esm/cell/wrld.rs` | Decode only; never the engine's source of truth. |
| **`translate()` boundary** | One composition boundary per authored family: ESM WATR/worldspace records and NIF mesh-water shader properties. Each folds its source quirks into the same convention. | `byroredux/src/env_translate/` (`water.rs::resolve_water_material`, `lod.rs::default_water_for_worldspace`) and `byroredux/src/material_translate/water.rs` (`attach_mesh_water` plus its pure helpers). | Exactly one site per source family; no consumer-side construction. |
| **Canonical** | The resolved, game-agnostic components/resources the renderer + solver consume. No `Option` "resolve-later" fields. | ECS components in `crates/core/src/ecs/components/water.rs` + a `PhysicsWaterConstants` resource. | The single source of truth. |

### The canonical-type rule (inherited from NIFAL)

> **Where an ECS component already serves the game-agnostic, engine-facing role,
> that component IS the canonical type.** Introduce a *new* canonical type only
> where none exists.

The render-facing components already exist and are mature:
`WaterKind` / `WaterMaterial` / `WaterPlane` / `WaterFlow` / `WaterVolume` /
`SubmersionState`. WATAL does **not** fabricate a parallel `CanonicalWater` struct
these copy from. It reaches the canonical tier by **(a)** promoting the missing
Skyrim-authored *render* fields onto `WaterMaterial`, **(b)** adding the missing
*physics* state (the one place no component exists), and **(c)** routing every
source-specific decision through its EXAL or NIFAL boundary before either
renderer or physics sees it.

The genuinely **new** canonical types (no prior ECS role) are: shipped
`PhysicsWaterConstants` (engine-defined buoyancy/current params — *no game authors
these*) and `WaterContact` (generalises camera-only `SubmersionState` to all
dynamic bodies); the LOD translation/spawn path is live without a standalone
`WaterLod` ECS component. Transient `SplashEvent` / `RippleEvent` markers are
live and now feed a bounded surface-normal ripple in the water fragment path.

---

## 2. Per-category maturity inventory (updated 2026-08-10)

How close each water concern is to the canonical contract today.

### Components — **canonical render core + live body-physics core**

`crates/core/src/ecs/components/water.rs` is well-designed and *richer than
Oblivion/FO3/FNV already* on the render side — exactly the "Skyrim as canonical
base" target. `WaterMaterial` carries 24+ shading fields; `WaterFlow`,
`WaterVolume`, `SubmersionState`, `WaterContact`, and `PhysicsWaterConstants` are
live canonical inputs/state. Wave amplitude/frequency, authored sun-specular
power, worldspace LOD water, authored NAM2–4 noise, and bounded scatter have
reached the canonical tier. **Missing:** remaining Skyrim DNAM-tail fields
and cross-game visual smoke coverage. Character swim/drown state,
localized surface spray emitters, and transient `SplashEvent`/`RippleEvent`
markers are now live. Authored NAM2–4 noise indices are now
part of the canonical GPU material contract.

### Decode + translate — **good (render), Skyrim tail partially promoted**

`water.rs` decodes Oblivion's authoritative TES4 DATA shape (including its
separate scroll-speed, fog/color, rain-simulator, and displacement-simulator offsets), the
authoritative FO3/FNV 186/196-byte visual layout, Skyrim's extended DNAM, the
distinct FO4 and FO76 visual-data layouts, and Starfield's absorption-based
DNAM layout; `NNAM`/`TNAM` texture and Skyrim+ NAM2/NAM3/NAM4
noise paths are parsed, with Skyrim SE NAM5 promoted to the third layer for
flowing water. GNAM daytime/nighttime/underwater links are preserved and the
first two now resolve into runtime surface palettes (the third feeds the
underwater tint/fog response); `raw_data`/`raw_dnam` tails remain available.
`resolve_water_material`
(`env_translate/water.rs`) captures colors/fog/fresnel/reflectivity/flow.
Wave amplitude/frequency, reflection tint, and the per-game sun-specular exponent
now cross the boundary. NAM2/NAM3/NAM4 noise layers and the FO3/FNV long-tail
noise UV scales now resolve through the bindless water-material contract; FO3/FNV
and FO4 below-water fog ranges now cross the canonical boundary, and Skyrim's
underwater fog, displacement force, three noise UV scales, three noise
amplitude scales, and depth weights are verified against the installed master.
FO4/FO76 displacement force/velocity plus starting-size/falloff/dampener,
all three authored normal-layer wind vectors,
and all three authored noise amplitudes and UV scales now cross the same
canonical boundary; FO4's separate underwater tint also drives the underwater
composite and underwater fog amount now scales the underwater extinction,
while older games fall back to deep tint. Skyrim's authored underwater fog
amount (DNAM[140]) now crosses the canonical boundary alongside its near/far
tail. FO4's three authored noise-falloff
values now use the layer-one value for the shared distance fade. Skyrim/FO4 physical normal magnitude
also scales the canonical noise amplitudes (Skyrim DNAM[92], FO4 DNAM[52]).
FO76 deep-fog range zeroes retain the authored depth-amount fallback instead
of collapsing to a one-unit fog span.
Skyrim's above-water fog amount (DNAM[132]) scales the canonical refraction
absorption weight while preserving the authored near/far distance ramp.
Skyrim's Noise Falloff (DNAM[96]) now fades high-frequency water normals by
camera distance; its zero sentinel preserves the legacy always-on response.
The Skyrim displacement simulator's starting size, radial falloff, and
dampener (DNAM[72,84,88]) now shape transient ripple width and attenuation;
records without those fields retain the shared ripple profile.
FO4/FO76 physical normal falloff multipliers (DNAM[56,60,72]) and Starfield's
equivalent trio (DNAM[52,56,60]) now scale the shallow, deep, and surface-effect
normal contributions; an all-zero triplet preserves the legacy response.
FO3/FNV's long-tail Light Radius and Light Brightness (DATA[164,168]) now
feed the shared reflection-width and specular-intensity controls.
Their Distortion Amount and Shininess (DATA[152,156]) now feed the shared
refraction magnitude and local highlight-power lanes.
Its Reflection HDR Multiplier (DATA[160]) now scales the resolved reflection
tint before upload, preserving bright authored reflections without changing
the fixed GPU ABI.
Their displacement-simulator starting size, radial falloff, and dampener
(DATA[72,84,88]) likewise reach the shared ripple profile.
The legacy rain-simulator starting-size field (TES4 DATA[96], FO3/FNV
DATA[92]) now controls the rendered rain-ripple scale; zero remains the
procedural compatibility sentinel.
Its authored rain velocity (TES4 DATA[64], FO3/FNV DATA[60]) now controls
the ripple animation rate through the existing fixed UBO contract.
Rain falloff and dampener (TES4 DATA[68,72], FO3/FNV DATA[64,68]) share that
packed lane and respectively widen and attenuate the procedural rain ripple.
Skyrim's Sun Sparkle Magnitude (DNAM[200]) now folds into the canonical
direct-sun glint multiplier alongside the existing specular magnitude;
Specular Brightness (DNAM[168]) contributes to that same intensity.
Sun Sparkle Power (DNAM[224]) similarly scales the canonical direct-sun
exponent; its authored default of `1.0` is neutral.
WATR.ANAM surface opacity now reaches the water fragment path; records without
ANAM retain the procedural 0.88 fallback.
These WATR wind vectors remain water-local normal motion. The shared EXAL
`WindField` is refreshed from live `WeatherDataRes::wind_speed` during weather
transitions and now drives both atmospheric water-normal drift and coherent
SpeedTree sway. Billboard impostors and full geometry-backed tree meshes both
consume the same field; TREE response metadata controls each mesh's bend while
the authored placement pose is restored when weather calms.
WATR `NAM0` linear velocity is projected from Gamebryo Z-up into renderer X/Z
coordinates for authored water motion and flow direction.
`XWCU` is an `XWCN`-counted array of 16-byte entries, not a single vector
(2026-09-14 census). On REFRs, entry 0 is the linear velocity — all 128
Skyrim.esm payloads mirror their placed water activator's WATR `NAM0` — and
it feeds current-marker volumes. CELL-level `XWCU` (21 Skyrim cells) carries
no velocity in shipped data (entry 0 is always zero; `EvergreenGroveExterior`
authors position/axis-like entries of unknown meaning), so it is not read as
a current; planes take their current from the WATR.
WATR `NAM1` angular velocity is now retained for all supported layouts; its
Gamebryo-up-axis component rotates authored normal-layer scroll in both the
renderer and the CPU wave-height sampler, while shared weather wind keeps its
world-space direction.
Modern WATR `FNAM` flags now cross the same boundary: bit `0x01` drives the
canonical damage hazard and bit `0x08` gates Skyrim-family `NAM5` flow normals;
Skyrim bit `0x10` also gates authored normal-layer blending; records without
FNAM retain the compatibility layered-normal and flow-texture behavior.
The `FNAM`-bit-0x01 mechanism above is real but never authored on vanilla
FO3/FNV content (#3200): every vanilla `WATR`'s `FNAM` clears the bit and its
`DATA` damage word is zero. That era's actual hazard is `XNAM`, a `SPEL`
("water quality") FormID link present on 73/78 FNV and 51/53 FO3 records,
now captured on `WatrRecord::effect_form` at the parse boundary — see the
table below.
The modern family's `TNAM` is likewise captured at the parse boundary with no
consumer yet: a `MATT` surface impact-material FormID
(`WatrRecord::material_type_form`, authored on 9 vanilla records — Skyrim 5,
FO4 2, FO76 2), deliberately distinct from Oblivion's text `TNAM` diffuse
path — consumer pending.
An all-zero `NAM0` is treated as a sentinel: named or flow-textured rivers
retain their bounded kind fallback current instead of becoming motionless.
That explicit velocity is also retained as provenance and promotes a neutral
or localized WATR editor ID to `River`, so FO76/Starfield-style authored flow
cannot silently fall back to calm-water physics just because its name is not
an English `river`/`stream` token. Its bounded magnitude drives the canonical
current speed as well; velocities at the documented rapids threshold select
the stronger `Rapids` foam/normal profile. The placed-water merge arm follows
the same rule (#5183): a REFR `XWCU` current on a Calm WATR promotes the
merged plane's kind through the identical Rapids-threshold logic instead of
returning a `WaterFlow` onto a plane whose kind says "no directed current"
(8 FO4 REFRs — 7 interior ponds and `ExtOldGulletWater` — carried a physics
current the visible calm surface disagreed with).
Starfield's DNAM color-absorption values survive translation as per-channel
extinction coefficients; consumers apply Beer–Lambert transmission as
`exp(-distance * coefficient)`. Older games retain the zero sentinel and the
established scalar fog response. Its authored pigment concentrations arrive
in their vanilla 0..20 range and are normalized at the WATAL translate
boundary — ÷ the shared `STARFIELD_WATER_CONCENTRATION_REFERENCE`, in
`env_translate/water.rs` (#4285: a per-game unit conversion at render time was the
defect that commit fixed; `water.frag` only clamps). `oceanness` retains its
native 0..1 scale and feeds both absorption and forward scattering.
#5151 lifted Starfield's DNAM metres → Bethesda units at the same boundary
(`spatial_units::normalize`, Starfield-gated; FO76 gets its absorption lift only, #5169): depth,
underwater fog near/far, and noise falloff ×70, absorption ÷70.
Three DNAM lane families keep an **unsettled unit**, tracked capture-gated
in #5170: the noise-UV tile sizes (120/124/128, vanilla 72.11 / 39 / 13 —
metric would tile normals ~70× too finely, and a 72.11 m tile read as BU
is 5 048, past the translate clamp), the displacement simulator
(72/76/80), and the normal falloff triplet (52/56/60). None is lifted;
`starfield_watr_defers_the_unclassified_dnam_lanes` pins the deferral.
FO76 shares Starfield's DNAM decoder. Its distances are engine units, but its
absorption triplet is per-metre (five vanilla records author Starfield's exact
0.3 / 0.075 / 0.01), so `spatial_units::normalize` lifts that lane alone ÷70
(#5169). Its fourth concentration lane is authored 0.16–75.7 — not a 0..1
oceanness — and keeps the zero sentinel; what it controls is **OPEN**. The
three leading lanes (pigments) are authored 9e-5–0.52, not Starfield's 0–20,
so they keep the zero sentinel too (`concentration_pigments_are_starfield_scale`,
#5343) rather than inheriting Starfield's `/ 20` at an unmeasured scale; what
they control is likewise **OPEN**.
Its leading DNAM float is carried independently as `depth_amount`; xEdit's
current Starfield definition names it `Depth Amount`, so it is not reused as
an above-water fog distance. Creation-2 records retain the canonical fog
defaults until an explicit authored near/far pair exists.
Its authored flow-map scale is preserved, and surface roughness now softens
geometry-hit reflections in addition to shaping the shared direct-sun
highlight exponent. Skyrim's separate Specular Radius is also preserved and
widens that environment-reflection lobe. FO4/FO76 silt amount plus light/dark colors now blend into the
canonical shallow, deep, and underwater palette at the same boundary.
FO4/FO76 shallow/deep alpha and their authored distance thresholds now drive
the transparent surface alpha ramp directly (their ANAM byte is unused);
older layouts retain the constant-opacity sentinel.
Oblivion's authored rain-simulator force now scales the shared precipitation
ripple response; records without that TES4 tail retain the neutral
weather-driven value.
Oblivion's displacement-simulator starting size, radial falloff, and dampener
(DATA[76,88,92]) now shape the canonical ripple profile alongside its force and
velocity, so TES4 water no longer loses its authored disturbance width.
Skyrim's displacement-simulator velocity (DNAM[80]) now supplies the canonical
wave-frequency input instead of falling back to the unnamed short-prefix value.
The remaining Skyrim tail fields stay raw after these verified visual fields. The
Dedicated NIF mesh-water shaders now also cross NIFAL: Oblivion/FO3/FNV
`WaterShaderProperty` and Skyrim+ `BSWaterShaderProperty` set a canonical
mesh-water marker, and both cell and loose-NIF spawn paths route those meshes
through the same water pipeline (including authored normal-map handles). The
Skyrim+ authored water-flag word is retained on the canonical mesh material;
nonzero records now gate the dedicated pass's reflection/refraction lobes,
while the zero-word legacy sentinel preserves FO3/FNV/Oblivion compatibility.
Explicit legacy mesh names also promote river/rapids/waterfall kinds and their
canonical flow vectors; vertical waterfall sheets intentionally do not create
swimmable AABB volumes.
`WaterKind` classification combines authored NAM0 linear flow, Skyrim+ flow-
normal texture provenance, and conservative EDID compatibility tokens
(`rapid`/`waterfall`/`falls`/`river`/`stream`). Horizontal cell planes
deliberately demote waterfall names to `River`; dedicated vertical waterfall
meshes use geometry classification in the NIF path. The EDID tokens remain a
compatibility fallback for records whose native flow metadata is absent.

Mesh-bound water now also contributes a bounds-derived `WaterVolume` in both
cell and loose-NIF spawn paths, with its top pinned to the rendered surface;
legacy water meshes therefore participate in swimming, buoyancy, and current
queries through the same canonical component as CELL water. The installed
Oblivion, FNV, Skyrim SE, and FO4 parse-rate gates plus the Skyrim default-WATR
tail and cross-master water-field matrix pass when run with local game data.
The bounded Vulkan exterior smoke also passes for all four installed profiles;
the wider FO3/FO76/Starfield visual matrix still depends on those game data
sets being available.

**Wind-angle frame per game (#4932, scoped by #4910).** `WaterParams::noise_wind_directions` (and
the `wind_direction` alias) is stored untransformed, in the record's own frame;
`watr_angle_to_engine_xz` applies the +90° bearing rotation at the translate
boundary **only for the games whose census supports it** — the conversion is
per-game, not a convention shared by every layout. Per-game evidence (layer
angle minus the engine-frame NAM0 flow heading `atan2(−y, x)`, circular mean
over speed > 0 layers):

| Game | Source | Authored frame | Conversion | Census evidence |
|---|---|---|---|---|
| Skyrim | DNAM[100/104/108], degrees; layer 1 promoted into `wind_direction` | wind-FROM compass bearing, Z-up: 0 = from game north (pattern travels south), 90° = from east, clockwise from above | +90° applied | −84.1° raw mean, 51 non-zero layers, R = 0.72, 48/51 negative, Rayleigh p ≈ 6e-12; direction-named editor IDs corroborate per record (#4727, #4932) |
| FO4 | DNAM[128/132/136], degrees; layer 1 promoted | same wind-FROM bearing | +90° applied | −87.7° raw mean, 108 layers, R = 0.65, p ≈ 1e-19 (re-run: −88.5°, n = 107, p ≈ 2e-20) |
| FO76 | DNAM[84/88/92], degrees; layer 1 promoted | wind-FROM bearing, tentatively | +90° applied | +12.5° corrected mean, R = 0.36 — closer to converted than any mirror, but weak (re-run: −77.5° raw, n = 138, p ≈ 1e-8); **tentative**, both frames not fully excluded |
| Starfield | DNAM[84/88/92], degrees; layer 1 promoted | **unverified — no census support** | none applied (+90° retired 2026-10-01) | +50.3° raw mean, n = 36, R = 0.21, p ≈ 0.2 — supports neither frame. The un-rotated read is the pre-2026-09-24 status quo, not a claim about the authored frame |
| FO3 / FNV | layers: DNAM/DATA[100/104/108], degrees; `wind_direction`: DATA/DNAM[4] | **untestable by this method** — 71/78 FNV and 47/53 FO3 records carry non-zero layer speeds but none ships a NAM0 to census against | none applied | no NAM0 ⇒ no flow heading to diff against. `wind_direction` is the dead editor default 90.0 on every shipped record, so it never counts as authored |
| Oblivion | layer 0: `atan2(y, x)` of the DATA[28]/[32] scroll-speed pair; `wind_direction`: DATA[4] | layer 0 is a **Cartesian direction-of-travel angle** counter-clockwise from the pair's x axis, not a bearing | none applied (#4910: the +90° read turned (x, y) into (−y, x) with no evidence for any Oblivion record, `DefaultWater` among them) — **frame OPEN**, see the #5182 table in the next section: "not a bearing" refutes the +90° formula but does not establish φ = θ | no census backs the un-rotated read; `wind_direction` varies per record and is authored when present |

Engine XZ: φ is measured from +X toward +Z, and +Z is game **south**, because
Z-up (x, y, z) maps to Y-up (x, z, −y). Whether `wind_direction` is an authored
heading is decided at parse time (`WaterParams::wind_direction_authored`, #4931),
never re-tested at translate time. A missing field or a short DNAM is not
authored. The Starfield / FO3 / FNV rows are recorded as OPEN frames — the
per-game scoping (`wind_angle_conversion_is_scoped_per_game`) pins that they
do not convert until a census does.

### Spawn — **functional, coarse**

`cell_loader/water.rs` spawns one tessellated plane per cell (interior: a
bounded reference-derived center and horizontal extent with a 256-unit minimum;
exterior: LAND-height-clipped 4096-unit tile). Per-game default height via
`default_water_for_worldspace`. Exterior LAND samples now suppress fully dry
triangles, clip mixed shoreline cells at the interpolated XCLW crossing, split
disconnected wet regions into matching physics volumes, and give shoreline
coverage without inventing a polygon absent from the cell format. **Gaps:** one
render plane per cell still cannot represent
multiple independent bodies at different heights, and rivers spanning cells
still need authored continuity.

### Render — **mature, with documented fragilities**

RT reflection/refraction (Schlick Fresnel, Snell, Beer-Lambert, TIR guard),
shoreline + flow-aligned foam, dual scrolling normal layers, procedural normal
fallback, underwater fog, water-side caustic splat. Battle-tested across many
closed bug IDs, correctly RT-gated. The former 128-byte `WaterPush` ceiling is
removed: authored material records now live in a per-frame, indexed 64 KiB UBO
(215 records at the current 304-byte stride), while a 16-byte push selector chooses the draw's record. Waves
combine bounded raster-side vertex displacement with fragment normal
perturbation. Reflection rays now shade their material-aware hit and apply the
per-WATR tint.

**Reflection contract (#4543, 2026-09-20; CK semantics 2026-11-16):** the
pre-#4543 stack serially multiplied the reflection tint, the "Reflections"
depth weight (DNAM[208]), Reflection Magnitude (DNAM[196]) and Reflectivity
Amount (DNAM[20]) into the ray colour, capping `RiverWaterFlowNE`'s mirror at
~1% of sky radiance. #4543 kept Reflection Magnitude as the intensity and
Reflectivity as a Fresnel-share scale, which still left that mirror at ~3% of
the sky at a downward look. Both readings contradict the Creation Kit
WaterType page, which the contract now follows: **Reflection Magnitude** is
how much the wave normals distort the reflection (0% still, 100% full) — it
bends the reflection ray, the sibling of Refraction Magnitude, and never
scales its colour; **Reflectivity Amount** blends the solid **Reflection
Color** with the rendered reflection (the colour is a fill, not a filter on
geometry hits); the surface mix is Fresnel alone, with TIR pinned at full
energy. The "Reflections" depth weight still gates the geometry-hit arm — the
CK page lists the four Depth Properties without describing them, so that
reading (and the flat Normals weight) stays unverified. The `water_refl`
render-debug oracle exposes the term alone (non-water surfaces paint flat 0.08
grey) and `m-exteriors.sh water` floors its capture mean —
`reflection_intensity_contract_tests` in `vulkan/water.rs` pins the GLSL
source shape.

**Flowing-water transport composition (#5245, 2026-10-04):** on flowing kinds
(River/Rapids/Waterfall) the canonical flow term owns visible transport and
the atmospheric weather scroll is damped to
`WaterKind::FLOWING_WATER_WEATHER_TRANSPORT` (0.35) — applied identically by
the renderer upload and the CPU crest sampler, so the #3207
visible-water/gameplay phase contract holds. Measured on the White River
fixture: full-rate weather (up to ~0.33 UV/s cross-wind) swept the surface
several times faster than the authored ~0.13 UV/s downstream flow. The
wind's chop amplitude stays full strength — only transport is damped. The
Rapids third normal layer also now scrolls at the CPU-baked authored rate
(#4929): its former arm read the current's BU/s directly as UV/s (44x too
fast), strobing the whitewater. Since 2026-11-16 the flow term moves the pattern at
the physics current's own speed (see the directional-scroll paragraph below),
so on Skyrim rivers the authored layer rates carry nearly all visible
transport. The wind term follows the same rule: `wave_scrolls` decodes
the (kind-damped) weather scroll back to a wind strength and adds the wind's
share of the calm drift band above its dead-calm floor, in BU/s, converted by
each layer's own UV scale. It used to add the weather scroll as a raw UV rate,
which on Skyrim's finest layer swept the pattern sideways ~6× faster than
intended; at the wind field's maximum a river now drifts ~8.5 BU/s with the
wind on layer A.

**Directional-scroll frame (#4544 superseded by #4727, 2026-09-24; scoped per
game by #4910, 2026-10-01):** WATR's per-layer wind angles are wind-FROM
compass bearings in the record's Z-up frame (0 = from game north; see the §2
per-game table), and the engine XZ plane reads them rotated +90° — the
conversion lives at the translate boundary (`watr_angle_to_engine_xz` in
`env_translate/water.rs`), so the authored layers run downstream and compose with
the flow term verbatim. The #4544 paragraph this replaces treated the same
measurement as authoring: it confined each layer to the flow axis
(`WATER_CROSS_STREAM_SCROLL = 0.25`) and halved the perpendicular shear —
masking the ~90° frame error by discarding ~70% of the authored speed
profile while what survived still pointed mostly sideways. With the frame
corrected the confinement is gone. **The perpendicular shear itself is gone
too (2026-11-16):** no game authors it (the CK scrolls each layer along its
own wind direction only), and on the White River fixture it made layer B the
fastest pattern on the surface — ~400 BU/s across a 2.9 BU/s current, read as
water sloshing between the banks. The flow term is now per layer,
`flow.speed × |uv_scale_i|` UV/s, so each layer's flow share moves at the
physics current's own world speed; the former single
`WATER_SCROLL_UV_PER_BU_PER_S` constant ignored the layer scale and ran the
Skyrim flow term ~75× faster than the current. Census: Skyrim's 51 non-zero
layers sit −84.1° off their own NAM0 raw (R = 0.72, Rayleigh p ≈ 6e-12),
+5.9° under the fix; FO4's 108 layers −87.7° → +2.3°. The physics current
fallback for NAM0-less records reads the same field through the same
conversion, and only when the parser marked it authored
(`wind_direction_authored`, #4734 / #4931). Otherwise no physics flow is
emitted and the surface scrolls from its converted authored layers alone.

**#4910 — the +90° conversion is scoped per game** (`watr_angle_to_engine_xz`
takes the `GameKind`, threaded through `resolve_water_material` and every
water spawn/merge site). The census supports only some layouts, and
2026-09-24's unscoped conversion changed authored motion on the rest without
evidence:

| Game | Frame | Basis |
|---|---|---|
| Skyrim | converts (+90°) | census R = 0.74, mean +6.2° after conversion |
| FO4 | converts (+90°) | census R = 0.65, mean +1.5° |
| FO76 | converts (+90°), **tentative** | re-run census mean +12.5° but R = 0.36 — closer to converted than any mirror, yet weak |
| Oblivion | **un-rotated, OPEN** | layer 0 is `atan2(y, x)` of the editor's (x, y) scroll *pair*, and "the angle is not a bearing" only refutes the +90° formula — it does not establish φ = θ. If the pair is a world-frame Z-up vector, the doc's own Z-up→Y-up map (§ above: (x, y, z) → (x, z, −y)) sends it to engine (x, −y), i.e. φ = −θ — the un-rotated read would mirror north/south (census θ = 45° DefaultWater, 63° dungeons, read NE/NNE world-frame vs SE/SSE un-rotated). If it is a UV-space vector the relation depends on Oblivion's water UV convention, which nobody has established. Settle with a capture or the shader's UV basis before calling a frame. |
| FO3 / FNV | **un-rotated, OPEN** | 71/78 FNV and 47/53 FO3 records carry non-zero layer speeds but none has a NAM0 to census against; the un-rotated read is the pre-2026-09-24 status quo, not a frame claim |
| Starfield | **un-rotated, OPEN** | R = 0.21 supports neither frame |

The same scoping silently changed Oblivion's `wind_direction` (`DATA[4]`,
authored per #4931, the physics-current fallback for NAM0-less records at
`env_translate/water.rs`'s `wind_direction` read): it went from the +90° read to
un-rotated, so it inherits the same OPEN frame question as layer 0. Latent in
vanilla — no Oblivion WATR has a directional kind (no river/stream/creek/rapid
name, no NAM5, no NAM0), so the fallback never fires on shipped content.

The Oblivion, FO3/FNV and Starfield frames stay open until a census basis exists
(XWCU-agreeing river placements are the most promising source, the #4911
helper makes the pattern side comparable). Pinned by
`wind_angle_conversion_is_scoped_per_game`,
`authored_layer_motion_runs_downstream_and_composes_verbatim`,
`dead_default_wind_direction_yields_no_physics_flow_for_named_creeks`,
`riverwater_flowne_layers_run_downstream_under_the_corrected_frame`, and the
ignored real-data sibling `riverwater_flowne_real_record_layers_run_downstream`
in `env_translate/water.rs`.

**Caustic camera-visibility gate (#4545, 2026-09-20):** the refracted-sun
caustic deposit is projected to the floor hit's screen pixel, so an occluder
that wins that pixel (the Riverwood bridge's deck and beams over the riverbed)
inherited the bed's caustic net. Every deposit now passes one
terminate-on-first-hit ray from the floor hit back toward the camera; water is
not TLAS-eligible so the surface cannot self-occlude the query from either
side. Pinned by `caustic_deposits_are_gated_on_camera_visibility` in
`vulkan/water.rs`. The glass-side `caustic_splat.comp` projected the same way
without an occlusion test — fixed the same day with its compute-native twin:
the landing pixel's `depthTex` sample is compared against the hit's own NDC
depth through `depth_convention.glsl`'s new `depthIsInFront` predicate
(mapping-agnostic, so a reversed-Z flip cannot invert the test), with a slop
band for same-surface quantization; opaque depth is preserved under blended
glass, so panes between the camera and the pool correctly do NOT reject.
Verified on the Cornell glass scene (pools survive the gate); pinned by
`glass_caustic_deposits_are_gated_on_landing_pixel_visibility` in
`vulkan/caustic.rs`.

**River water has no procedural flow-streak foam (2026-10-26).** The
0.25-weight `foamFlowStreaks` term on `WATER_RIVER` painted fine diagonal
bands over every calm river plane (Skyrim White River 5,-10 and the FO4
Commonwealth shore in the `m-exteriors.sh water` captures); with the term
removed the same poses show the river bed through clean water, and FNV is
unchanged. A river's whitewater is authored as the `fxrapids*` / `fxcreek*`
effect meshes, so the shader term only double-counted it. Rapids and
waterfalls keep their streaks (no defect measured there). Method: the
`water_term` oracle's green channel is the foam mask but is too faint to
read by eye; the decisive check was an A/B capture of the same fixture pose
with the term compiled out.

**The "blocky sky-cube reflection" on Oblivion was the noise hash, not the cube
(2026-10-26).** The cloud reflection on procedural-normal water showed a grid of
hard flat diamond tiles. A 512² sky-cube bake (the cube is 128²) left the tile
grid on exactly the same screen positions, so the cube resolution was
exonerated; the tiles were in the `water_normal` oracle itself. The cause was
`hash21`'s float `fract(p * 443.897)`: the finer octaves' lattice coordinates
reach the thousands, the product passes 2^21 and float32 keeps almost no
fractional bits, so the hash collapsed to a few levels. `hash21` is now an
integer PCG hash (`pcgHash`), the tile grid is gone on Oblivion, FO3 and FNV
(the three procedural-normal games), and
`water_noise_hash_is_integer_exact_and_rivers_have_no_streak_foam` pins it. The
white crescent noted alongside it is a separate, still-open item.

**Terrain through water is not a ray-hit defect (2026-10-26).** The "refraction
hits shade terrain with the base BTXT only" item (`ray_hit.glsl` deliberately
does not port splat blending) is real in the code but has no visible effect at
any of the five water fixtures: a probe that paints every LAND hit in
`traceWaterRay` magenta found 0 of 921 600 pixels on Skyrim's White River pose
and 15 on FNV Lake Mead, so the lake bed seen through the surface is the raster
scene, not a ray hit. A splat-blending port into the water ray (the blend
helpers are shared: `byroTerrainSplatAlbedo`, `byroTerrainHeightBlend`, the
vertex lanes at `VERTEX_SPLAT0/1_OFFSET_FLOATS`) was written and reverted
unshipped because it could not be exercised on shipped content. Revisit it if a
pose is found where a water ray does land on terrain (a reflection of far land
at a grazing angle is the likely one).

**Calm water drifts with the wind, and the sky layers are capped (2026-10-26).**
User report: water and clouds move far faster than they would in life. Measured
with the new `pattern_speed` line of `water.dump` (the uploaded scroll over each
layer's UV-per-unit scale, 70 BU = 1 m): FNV/FO3/Oblivion lakes 0.1-0.6 m/s,
Skyrim's calm lake 1.2 m/s, Fallout 4's distant water 3.3 m/s on layer A,
whatever the weather was doing (the scroll was authored UV/s plus a flow term
calibrated to the default *look*, not to a world speed, and `water.vert`'s wave
rate follows the same scroll magnitude). A plane flagged `WaterMaterial::
wind_driven` — set at the translate boundary for `Calm` water and for a `River`
whose current is at or below `WaterFlow::SPEED_MIN` (placeholder motion on
still water: Skyrim's `DefaultWater` lakes, the unauthored defaults) — now keeps
its authored scroll *heading* but takes its *rate* from the weather wind,
`WATER_CALM_DRIFT_MIN/MAX_BU_PER_S` (2.1 to 26.25 BU/s, 3 to 37.5 cm/s) across
the wind field's range (first set at 1.4 to 17.5; the user asked for 50% more
speed after seeing it). Every lake fixture reads 0.03-0.08 m/s at the fixture
wind; rivers with an authored current keep their flow-driven scroll.
Both the renderer and the CPU crest sampler read `wave_scrolls`, so buoyancy
follows the slower crest. The numbers are a calibration chosen with the user,
not an authored value; the constants are in `components/water.rs`. The textured
cloud layers (`sky_upper_cloud_layer`: `uv = shell_uv * tile_scale + scroll`,
`shell_uv` in units of the 9 km shell) travelled `scroll / tile_scale * 9000`
m/s, ~1 700 m/s for Oblivion's layer 0 (tile 0.075) on paper;
`cap_cloud_layer_drift` now bounds every layer to 20 m/s. The volumetric deck's
own wind advection was `0.25 m/s` per unit of normalised wind and was not
touched then; since 2026-11-11 it shares the 20 m/s figure at full wind
(`CLOUD_MAX_DRIFT_M_PER_S`, skyal.md §2.4). Measured sky drift on Skyrim before
the cap was ~0.5 deg/s.

**Where the pattern is comes from an integral, not a rate × uptime (#7563,
2026-11-30).** `wave_scrolls` is a velocity, and it follows the gusting,
changing wind. Both water stages used to multiply it by the session time, whose
rate of change is `velocity + time · d(velocity)/dt`: after ten minutes at a
median wind the surface slewed by ±500 BU/s against an intended 4.5, growing
with uptime, and every weather change jumped it. The host now integrates the
wind (`WaterDriftClock`, shared totals so equal water types stay continuous
across cells) and uploads each layer's offset
(`WaterMaterial::wave_offsets` → `GpuWaterParams::drift_ab` / `drift_c`);
`water.frag` samples at `uv - drift`. The vertex ripple's rate cannot be
integrated that way (a clamped vector length), so by owner decision it is
**wind-free**: `ripple_scroll_speeds`, read by `water.vert` and the CPU crest
sampler. Wind still sets ripple and swell height, ripple heading and pattern
drift. This replaces the 2026-10-26 note above that the wave rate follows the
scroll magnitude. A waterfall sheet's drift is straight down at its wind-free
speed. Any new time-animated term driven by a live value must integrate it.

**`wave_frequency` is a rate, not a tiling density (#7567, 2026-11-30).**
`water.frag` used to scale the normal sample's *position* by
`wave_frequency / 0.6` (#2240) but not its motion, so a textured pattern moved
at `0.6 / wave_frequency` of its intended speed (71 % on most Skyrim and FO4
water, 60 % or 2.4× on FO3/FNV) and a zero value collapsed the sample to one
texel. Skyrim/FO4 decode the field from the displacement simulator's
*velocity*. Owner decision: it no longer touches tiling. Each normal layer
tiles by its own UV scale; the field drives the vertex ripple's rate
(`water.vert` and the CPU crest sampler). Ripple density therefore changed on
every water whose value is not the 0.6 default; it has not been compared on
screen.

**Waves, shores and river motion share one bed field (2026-10-26).** User
direction: "basic motion physics for rivers, and waves and shores for lakes and
oceans, for all games". Both need the depth of water over the bed and the way
the shore lies, and the LAND heightfield under the plane is the only authored
description of the bed, so it is sampled once. `cell_loader/water.rs::
bed_field_from_land` builds a `WaterBedField` (core: signed surface-minus-bed
depth on LAND's 33x33 lattice, bilinear `sample` returning depth and the unit
shoreward direction, clamped after interpolation so the waterline is exact);
the same samples are baked into each mesh vertex's colour (`r` depth over
`WATER_BED_DEPTH_MAX`, `gb` shoreward direction, `a` the sentinel
`WATER_BED_VALID_ALPHA` = 0.5004, not a k/255 value so no authored 8-bit alpha
on a placed water mesh can be mistaken for bed data) and attached to the plane
entity as the component physics reads. Interior, LOD and placed-mesh water
carry no bed and take the open-water path.

*Waves.* Wind-driven water (`WaterMaterial::wind_driven`, calm water) now
carries a travelling swell (`WaterSwell`, core): wavelength 1000 BU (14 m),
speed from the deep-water dispersion `w = sqrt(g k)` (a ~4 m/s crest), height
from the weather wind (1.5 BU in dead calm to 28 BU at the wind field's
maximum), heading the wind's. Over a rising bed it shoals (Green's law,
`(900/depth)^(1/4)`, gain capped at 1.6), refracts into the shore (below 900 BU
of depth; see #7807 below) and is capped by breaking at 0.39 of the depth, which
also takes it to zero at the waterline so it cannot lift the surface off the
shore it meets. `water.vert` and `authored_wave_height_over_bed` (physics, the
CPU crest sampler the camera, the player and buoyancy all read) evaluate the
same law from the same constants; the camera and player sites now pass the
plane's bed field. Breakers: `water.frag` lays foam in the shallow band at the
shore, brightest as swell crests pass, scaled by the swell's height.

*Rivers.* Over the bed, a river's pattern no longer moves as one vector: it
runs faster over the deep middle than the shallows (`WATER_RIVER_SPEED_MIN`
0.35 at the waterline to the plane's speed at `WATER_RIVER_DEPTH_FULL`) and,
near the banks, turns toward the bank-parallel direction (keeping the sign of
the authored flow), so the visible current bends with the channel. The same rule is
`WaterFlow::over_bed` in core: the physics current on floating bodies
(`apply_buoyancy`) and the `WaterContact` it publishes use it at the body's
position, so clutter in a river follows the visible bank turn and slows over
the shallows (`river_current_on_a_floating_body_follows_the_bed`). The swimming
player's current takes the same rule. Both samplers read a plane's flow through
one entry point, `byroredux_physics::local_current` (River and Rapids over a
bed run `over_bed`; every other kind keeps the plane's flow), so a new reader of
`WaterFlow` that feeds a force or a contact goes through it too (#6488;
`a_river_current_over_a_shallow_bed_matches_the_dynamic_bodys_flow`).

*Verified:* the bed data arrives intact on the Skyrim river (depth and
direction render as smooth continuous fields over the water, dry ground
excluded); a gale-height swell on Lake Mead rolls and keeps the shoreline
clean; Oblivion's island beach shows swell ridges parallel to the shore. The
default wind is mild, so the everyday swell is a few world units.

**The pale-blue slivers on Oblivion and FO4 water were a terrain-LOD crack, not
water (2026-10-26).** Thin sky-coloured ribbons crossed the water in the Oblivion
and FO4 surface captures. They were absent from the `water_term` and
`water_normal` oracle views, survived removing the distant-water plane, and
survived hiding all water: the seabed itself had a gap along the join between
full-detail terrain and the synthetic terrain-LOD ring, where the LOD block's
straight 1 024-unit chord sits above the true full-detail edge (which follows
the terrain every 128 units) and no front face covers the join. The water,
semi-transparent over the sea floor, simply made it conspicuous.
`append_lod_skirts` (`cell_loader/terrain_lod.rs`) now hangs a vertical wall
640 units under every LOD quad edge that borders a resident full-detail cell,
wound to face the hole side; the ribbon is gone from both captures. Not WATAL
code, found through WATAL captures.

**The ruled line along Oblivion's island bases is gone (2026-10-26).** The older
capture showed a straight horizontal line where an island met the water — the
exterior water mesh's coarse chord cutting the shore. Re-captured on the same
cell (Tamriel 13,7) at sea level facing both shores after the 128-unit-lattice
water mesh (`4a56fd9c7`) and the LOD skirts: both island bases meet the water
along the terrain's own contour with breaker foam, no ruled line.

**Water caustics redistribute the bed's light (2026-12-28, #8129).** `water.frag`
scales the refraction hit's colour, before the water column absorbs it, by a
factor whose mean is 1: it follows the sun ray back from the bed to the surface,
takes the divergence of the wave slope there, and brightens where the waves
converge and darkens where they spread (`waterCausticFactor`, clamped
symmetrically by `WATER_CAUSTIC_MAX_SWING`, weighted by the sun's share of the
light). Nothing is splatted, so there is no grid pattern and no dependence on
which water pixels are on screen. `WATER_CAUSTIC_GAIN` is a look setting, not a
derived value. Two limits: the pattern is softer than true focusing, and a camera
under water sees no caustics on the bed. The `water_caustic` debug view holds the
bed's luminance without and with the factor per pixel;
[`water-caustics.sh`](../smoke-tests/water-caustics.sh) requires the two means to
agree within 5 % (measured 1.007 and 0.996 at two FO4 poses).

The splat it replaces was switched off by #6844 (2026-12-27): it added a second
sun on a bed already lit (mean linear radiance inside FO4's creek water was
2.1-2.3x the value with it off) and ended in hard rectangles where the source
water pixel left the screen. The two splat tunings below (`shallowFade`, the
floor-facing weight) are history; the splat, both constants and the deposit
switch are gone. Its accumulator image and composite read remain unused until
#8154 removes them.

**The white strip along lake shores was mostly the water-side caustic deposit
(2026-10-26).** Measured on FO3's Potomac shore (cell 14,-24): with the deposit the
band reads 240-247; with it disabled, 106-163; foam off and sun glint off changed
nothing. `water.frag` deposits `sunIntensity x NdotSun x travelFall` at each water
fragment's floor-hit pixel, and `travelFall` is 1 at zero depth, so at the
waterline a caustic that cannot focus yet still added a whole extra sun on a bed
that already receives it. The deposit now builds up over the first
`WATER_CAUSTIC_SHALLOW_FADE_BU` (96) of floor distance (`shallowFade`). FO3's band
became a thin surf fringe, Skyrim's shore merges into the grass, and the pale rock
shelf there reads as rock. Before/after: `~/Downloads/byro-watal-godrays/fo3_shore_before_after.png`.
The foam and coverage work below was done first and still applies.

*Resolved (2026-10-26):* a one-pixel-wide white diagonal streak on the Skyrim W1
shore view (camera `-33024 1060 64640`, yaw 0, pitch -6) was the caustic deposit
piling up on an edge-on floor face. Bisect: multiplying the deposit by one bit of
the floor hit's instance index at a time kept the streak for bits 0-6 and lost it
for bits 7-13, so every deposit on the streak hit instance 127 (a bit-count
reading of the crops: `fx:maxima` saturates at 1 for any glint, so the first run's
numbers said nothing and the crops were compared by eye). That instance is the
distant terrain LOD tile `tamriel.4.-12.-12`; its skirts are not involved
(disabling them left the streak). Splitting deposits on the floor face's facing
to the camera: only faces with `|dot(n, toCamera)| < 0.25` draw it. The deposit
splats at the floor hit's SCREEN pixel, so a face seen edge-on collects many water
pixels into a few screen pixels. Fix: weight the deposit by how foreshortened the
floor face is against the water plane, `smoothstep(WATER_CAUSTIC_FACING_MIN 0.5,
WATER_CAUSTIC_FACING_FULL 1.0, cosFloor / cosWater)` (a floor parallel to the
surface is 1). The ratio alone (clamped, no smoothstep) only dimmed it; threshold
sweeps put the streak at ratios 0.5-0.7. The streak is gone on Skyrim W1, the
FO3 lake lost a thin white line along its far shoreline, FNV lake is unchanged.
The 0.5 / 1.0 pair is chosen from that sweep, not derived: a derivative-based
screen Jacobian would be exact but needs uniform control flow around the floor
ray. Earlier bisects (source-region, 1/4 and 1/16 scaling, composite cap)
are consistent with this: it needs a fan of sources, not a fixed-point wrap.

**Lake shores faded to a solid white strip instead of merging with the land
(2026-10-26).** Two shore foam terms (the contact ray and the breaker band) both
reached full strength at zero depth and were blended in as opaque white, over
water that stayed fully opaque to the waterline. Now the water's coverage fades
to nothing over the last `WATER_SHORE_FADE_DEPTH_BU` (20) of depth — by the baked
LAND depth and, for statics standing in the shallows, by the traced refraction
distance — so the terrain shows through at the waterline; and shore foam is
carved into lace by two scales of value noise and capped at
`WATER_SHORE_FOAM_MAX` (0.45), leaving a thin broken fringe offshore of the
waterline. Other foam sources (rapids streaks, crests) are unchanged. Before and
after on the Skyrim W1 shore: `~/Downloads/byro-watal-godrays/lake_shore_before_after.png`.
(Superseded in part by the caustic finding above: much of the pale shelf was the
caustic deposit too.) The pale rock shelf in the Skyrim W1 foreground is not foam (foam reads 5-25 %
there, coverage 1, the refraction hit is traced): it is the placed
`MountainTrim02RiverbedEdge01` landscape slab, whose texture is pale. Lighting the
refraction hit like the main shader does (`reflectionHitIrradiance`, albedo x
(irradiance / pi + ambient)) compiled and ran but changed nothing visible there
and cost about 0.6 ms (7.1 vs 6.5 ms `main_render` on that view), so it was not
kept; `traceWaterRay` still returns bare albedo + emission for its hits. Checked
on Skyrim (lake), Oblivion (sea shores) and FNV (Lake Mead); FO3 was not.

**A varying heading never multiplies a world position (#7807, 2026-12-08).**
Shore refraction turned each vertex's heading, and the wind turns it over time
(Skyrim cross-fades, gusts on a current). `sin(k · dot(p, dir))` then swings by
`k · |p| · Δdir`: away from the world origin neighbouring crests had nothing to
do with each other. Now every wave of heading `h` is the blend of the two fixed
carriers either side of it, one every 22.5° (`carrier_wave` in core,
`carrierWave` in `water.vert`), so only the weight follows `h`. Refraction no
longer turns anything: a shoreward swell hands over to a wave whose phase is the
bed depth (one crest per 300 BU of depth, `WaterSwell::height_near_shore`), so
its crests follow the depth contours and roll into the shallows. The shore
wave's normal assumes a 0.2 bed slope, as the bed field carries no steepness,
and the small ripples no longer turn at shores. **Owner decision; not yet judged
on screen.** Any new wave term must take its heading through the carriers.

**Hairline cracks along cell borders at grazing angles (2026-10-26).** Thin
light lines ran across open water along the border between two cells' water
meshes. Each cell bakes its own shoreward direction from its own side of the
edge (the bilinear bed gradient picks a different quad on each side), and the
swell turns toward that direction, so the shared border vertex was displaced
differently by the two meshes wherever the bed is shallower than the
refraction depth. LAND edge heights match exactly (checked over 81 Skyrim
cell pairs), so only the direction disagreed. Vertices on the plane's edge
now carry no shoreward direction (`BORDER_EPSILON` in `cell_loader/water.rs`);
`neighbouring_cells_bake_identical_colour_on_a_shared_edge` fails without it.
The water-normal view at the same pose lost the diagonal and the dash row.

**Riverwood bank wedge was a VFX sheet, not water (2026-10-26).** The character
capsule stuck on the Riverwood riverbank because the missing-collision fallback
built a solid `Fixed TriMesh` from `Effects\FXrapidsBig01.nif` (two alpha-blended
`BSEffectShaderProperty` quads, no bhk). Effect-shader meshes are now excluded
(`render_geometry_can_collide`, `cell_loader/spawn.rs`); the sheets no longer
appear in `phys.census`, and the capsule wades, swims and walks out in all four
directions from three bank positions along the river.

**Regression guard, not a remaining fragility:** the procedural-noise hash
bands past ~176k world units (#1502) are fixed — `sampleScrollingNormal` and
`foamFlowStreaks` both subtract `originOffset` before hashing, rebased twice
since as new call sites were added (#1997, #2469). The *textured* normal
branch stays absolute deliberately, not as a residual bug: it needs a
seamless wrap at a render-origin crossing, so #2496 bounds its precision by
subtracting only the texel-integral part of the origin's own UV instead of
origin-relating it like the procedural branch. Both fixes are guarded only by
in-shader comments today, not a `cargo test`-visible regression test — a
future edit that reintroduces absolute-UV hashing in the procedural branch,
or that makes the textured branch origin-relative and breaks its wrap seam,
would compile clean and pass every existing test.

### Physics / gameplay — **dynamic bodies live; character swim core live**

`systems/water.rs` writes camera `SubmersionState` with waterline hysteresis and
drives underwater presentation. `crates/physics/src/water.rs` runs before the
Rapier step: dynamic bodies overlapping a `WaterVolume` receive `WaterContact`,
Archimedes lift, submerged damping, and a mass-correct velocity-matching force
toward `WaterFlow`; authored wave displacement plus the live weather wind
scroll/strength is sampled on the same contact surface so dynamic bodies,
swimmers, and camera submersion follow the rendered wave crest. Dry→wet wake and
settled-body sleep are regression-tested so
water does not reintroduce the exterior physics freeze. The kinematic
`CharacterController` now samples the same authored water AABBs: gravity is
replaced by bounded buoyancy while the capsule overlaps a volume, the jump
action becomes a capped swim stroke, and horizontal flow contributes a
fractional current drift. Drowning, localized surface spray, transient
splash/ripple markers, and listener-scoped underwater low-pass audio are live;
water-walking and freezing remain open.

**W1 traversal closed 2026-09-09.** The swim core is now a *traversable*
one, with four reference-anchored corrections and one observability change
(all in `byroredux/src/systems/character.rs`, reference = OpenMW's movement
solver per §9 Q3):

- **Full 3D swim movement** (`swim_motion`, `movementsolver.cpp:161-165`).
  Below swimlevel the movement vector is rotated by pitch *and* yaw where a
  walker's is rotated by yaw alone, so "look down, hold forward" is the dive
  control — the reference engine has no separate ascend/descend axis and
  neither do we. Strafe stays horizontal, as rotating about the pitch axis
  requires.
- **Input takes precedence over the buoyancy spring.** At the shipped
  stiffness the restoring velocity cancelled the pitched swim input exactly
  ~23 BU below the neutral point: measured live, a held dive stalled at depth
  45 with the spring returning +13.9 BU/s. The reference gives a live swimmer
  no restoring force at all, so an active stroke now drops the spring term and
  keeps only water drag; releasing it hands the swimmer back to the spring.
- **Surface clamp** (`clamp_swim_ascent`, `movementsolver.cpp:205-213` —
  *"don't allow to swim up into the air"*). A swimmer starting below swimlevel
  whose step would end above it has that vertical component rejected, velocity
  included. This is what keeps the jump-stroke a stroke rather than a launch.
- **A swimmer is never grounded** (`resolve_ground_contact`,
  `movementsolver.cpp:379`). The reference ground-tests only at or above
  swimlevel; `kcc_grounded` arrives from Rapier, which knows nothing about
  water, so a capsule brushing the bed in the shallows used to read grounded
  while buoyant — re-arming the terrestrial jump and the support probe.
- **Water exit starts from rest** (`terrestrial_carry_velocity`,
  `movementsolver.cpp:427-428`). The reference zeroes inertia on every
  below-swimlevel frame; ours keeps the spring's state in
  `vertical_velocity`, which the exit frame handed to `integrate_vertical` as
  a launch (rising spring) or a phantom descent (sinking one).
- **The player publishes a canonical `WaterContact`**
  (`sync_player_water_contact`). It is the one body `apply_buoyancy_with_scratch`
  structurally cannot reach — that pass selects `MotionType::Dynamic` plus
  ragdoll bones, and `clear_stale_water_contacts` skips it for the same
  reason — so the character system owns the row outright: wet each frame, the
  dry sentinel once on exit. That puts the player in `water.contacts`, gives
  `player.status` its water line, and is where the exit transition recovers
  last frame's swim verdict from. SpeedTree billboard placements also
consume the shared weather `WindField`, including direction changes while the
camera is stationary.

---

## 3. Canonical translation boundaries

WATAL extends the existing EXAL water arm rather than adding a module. Convention:
**AUTHORED** = copied from the parsed record; **SENTINEL** = explicit canonical
game-default (`WaterParams::default` / `WaterMaterial::default`), **never** a
render-time guess.

```rust
// byroredux/src/env_translate/water.rs  (WATAL is EXAL's water arm)

pub(crate) fn resolve_water_material(
    waters: &HashMap<u32, WatrRecord>,
    xcwt_form: Option<u32>,
) -> (
    WaterMaterial,
    WaterKind,
    Option<WaterFlow>,
    Option<String>,
    [Option<String>; 3],
);

pub(crate) fn default_water_for_worldspace(
    worldspaces: &HashMap<String, WorldspaceRecord>,
    worldspace_key: &str,
    game: GameKind,
) -> (Option<f32>, Option<u32>);

// NIF-authored mesh water crosses the sibling NIFAL boundary once:
pub(crate) fn attach_mesh_water(/* canonical Material + mesh geometry */);
```

The final two return fields are the optional normal path and three optional
noise-layer paths; absence is the procedural-texture sentinel.

**Pre-FO3 parent inheritance (#5374).** Oblivion authors no `PNAM` at all:
a child worldspace (`WNAM` set) inherits every inheritable field from its
parent — "child ⟹ inherit everything" is the era's rule, where FO3+ spells
the same thing in PNAM bits. The rule is stamped at the parse boundary
(`cell/wrld.rs`: every Oblivion child gets the inherit-all word
`LAND|LOD|WATER|CLIMATE` in `parent_flags`), so `default_water_for_worldspace`
resolves an Oblivion child's `NAM2` through the same bit-gated
`inherit_up_chain` walk every other era uses — one walk, no second
game-aware copy at the consumer side (#5516 removed the flag-less fallback
that had accreted beside it). Census premise: 54/54 Oblivion roots author
`NAM2`, 0/30 children do, and the below-sea-level cells cluster exactly in
the children (Bravil's canals, Leyawiin's river, the Imperial City lake
shore, New Sheoth). The same stamp governs Oblivion climate inheritance
(exal.md's climate rungs).

**Mesh water volume.** Skyrim's placed water meshes author their gameplay
volume as a `bhkSimpleShapePhantom` (`collision::extract_phantom_bounds`), and
`attach_mesh_water` places that box under the REFR transform. Every vanilla
`meshes\water\*.nif` phantom tops out at the rendered surface: `water1024.nif`
is 1024 across and 1024 deep, `tundrastream*` ≈69 deep along the bed, and
`waterpuddlelong.nif` hangs its convex phantom off a child node. Only water
meshes with no phantom fall back to the named `4 × radius` depth heuristic —
before this, a 1.5-scaled `water1024` at Tamriel 29,-3 reached 4 344 units
below its surface instead of the authored 1 536.

**Contract for every function above:**

1. **One composition site per authored family.** ESM WATR/XCWT content resolves
   only through `resolve_water_material`; NIF shader-property water resolves
   only through `material_translate::attach_mesh_water`. Both produce the same
   canonical components, and neither renderer nor physics consumer reclassifies
   them.
2. **No render-time fallback.** A missing/absent WATR field is resolved *here* by
   returning the documented canonical SENTINEL, not by a branch in `water.frag` or
   the physics systems.
3. **No `Option` resolve-later leaks** on canonical component fields. Optional
   `WaterFlow` means calm water; optional texture paths mean the procedural
   normal/noise sentinel. Water LOD is separate worldspace state, not part of
   the per-WATR material return.
4. **Physics is game-invariant.** No game's WATR authors buoyancy/density/swim —
   those are `PhysicsWaterConstants` engine constants. `GameKind` never enters the
   physics path; older games contribute a coarser *synthesized* `WaterFlow`
   through the same boundary (see §4).

---

## 4. The GameVariant doctrine for water

Per-game quirks route through a **single `GameKind`-keyed decision**, not scattered
`if game == X` checks. For water there is exactly **one** genuine per-game leak —
the default water height — already prototyped in `default_water_for_worldspace`.
Everything else is a SENTINEL the older game leaves unset, identical across games.

| Concern | Oblivion | FO3 / FNV | Skyrim (canonical) | Source field |
|---|---|---|---|---|
| WATR appearance payload | DATA 102/86/62/42/2 B | DNAM 196/184 B (majority) or DATA 186 B plus 2 B damage | Skyrim DNAM 228/232 B; FO4 201/188 B; FO76 148 B; Starfield 152 B | `water.rs` per-game decoders |
| shallow/deep color, reflectivity, fresnel | AUTHORED | AUTHORED | AUTHORED | DATA/DNAM RGBA |
| surface opacity | AUTHORED (`ANAM`) | AUTHORED (`ANAM`) | AUTHORED (`ANAM`) | ANAM (u8 / 255) |
| legacy water damage | AUTHORED on 5/23 (`FNAM` bit 0x01; trailing or standalone DATA u16) | **SENTINEL on vanilla** — `FNAM` bit 0x01 is never set, `DATA` damage is always 0 | SENTINEL | `DATA` uint16 damage + `FNAM` |
| water hazard (FO3/FNV era) | n/a | AUTHORED via `XNAM` → `SPEL` ("water quality") FormID link, e.g. `WaterHeal1Rads500`/`WaterHeal5Terrible` (#3200) | n/a | `XNAM` → `WatrRecord::effect_form`; not yet resolved past the parse boundary — needs a SPEL/magic-effect runtime |
| `fog_near`/`fog_far` | AUTHORED on 17 full 102 B records; sentinel on short layouts | AUTHORED | AUTHORED | per-era DATA/DNAM decoder |
| FO4 surface depth ramp | SENTINEL | SENTINEL | AUTHORED | DNAM[0] (`Depth Amount`) |
| FO4 underwater fog amount | SENTINEL | SENTINEL | AUTHORED | DNAM[40] |
| surface diffuse texture | AUTHORED `TNAM` on 15/23 (preserved; not sampled as a normal) | n/a | n/a | Oblivion `TNAM` → `diffuse_texture_path` |
| normal/noise texture | **SENTINEL** `u32::MAX` → procedural | AUTHORED (`NNAM`) | AUTHORED (`TNAM`) | NNAM/TNAM role resolved by `GameKind` |
| surface material / medium | AUTHORED `MNAM`; `lava` on 2/23 | n/a | n/a | Oblivion `MNAM` → `material_name` → `WaterKind::Lava` |
| surface sound | AUTHORED `SNAM` on 17/23 (consumer pending) | AUTHORED `SNAM` (consumer pending) | AUTHORED `SNAM` (consumer pending) | `SNAM` → `WatrRecord::sound_form` (#6045): a remapped FormID, `SOUN` on Oblivion/FO3/FNV and `SNDR` on Skyrim+; 0 = none |
| surface impact material | n/a | n/a | AUTHORED `TNAM` on 9 vanilla records (consumer pending) | Skyrim/FO4/FO76 `TNAM` → MATT `material_type_form` (Skyrim 5, FO4 2, FO76 2); not a texture path — Oblivion's text `TNAM` is the diffuse-texture row above |
| noise layers (`NAM2`/`NAM3`/`NAM4`, flowing `NAM5`) | **SENTINEL** `[u32::MAX;3]` | **SENTINEL** | AUTHORED (NAM5 replaces layer 3 for flow) | NAM2-5 |
| below-water fog split | **SENTINEL** (reuse above) | **SENTINEL** | AUTHORED (DNAM tail) | DNAM[144..152] |
| `wave_amplitude/frequency` | AUTHORED | AUTHORED (displacement force/velocity) | AUTHORED (displacement force overrides amplitude) | FO3/FNV DATA[76..84], DNAM[76..80] |
| physical normal magnitude | SENTINEL | SENTINEL | AUTHORED (scales noise amplitudes) | Skyrim DNAM[92]; FO4 DNAM[52] |
| physical normal falloff multipliers | SENTINEL | SENTINEL | AUTHORED (shallow/deep/surface response) | FO4/FO76 DNAM[56,60,72]; Starfield DNAM[52,56,60] |
| above-water fog amount | SENTINEL | SENTINEL | AUTHORED (scales refraction absorption) | Skyrim DNAM[132] |
| depth response weights | SENTINEL | SENTINEL | AUTHORED | DNAM[208..224] |
| reflection/specular controls | SENTINEL | SENTINEL | AUTHORED | DNAM[152..156,196..204] |
| authored normal-layer wind (direction / UV speed) | SENTINEL | SENTINEL | AUTHORED (3 layers) | Skyrim DNAM[100..120]; FO4 DNAM[128..148] |
| authored linear water velocity | SENTINEL | SENTINEL | AUTHORED | NAM0 (`vec3`, X/Y → renderer X/−Z) |
| per-reference local water velocity | — (not authored) | — (not authored) | AUTHORED when REFR `XWCU` is present | REFR `XWCU` entry 0 (X/Y → renderer X/−Z); CELL `XWCU` is not a velocity |
| `sun_power` | AUTHORED (was skipped) | AUTHORED | AUTHORED | DATA[16] |
| `WaterFlow` | SYNTHESIZED from wind | SYNTHESIZED from wind | AUTHORED flow | wind / DNAM flow |
| `ior` 1.33, `shoreline_width` 32, foam-by-kind | SENTINEL | SENTINEL | SENTINEL | engine-invariant |
| **default plane height** | **GameVariant:** Z=0 if `NAM2` (no WRLD DNAM, 0/84 in Oblivion.esm) | WRLD `DNAM[1]` (WastelandNV −2300) | WRLD `DNAM[1]` (Tamriel −14000) | `wrld.rs:120-132` |
| **physics** (buoyancy/swim/drown) | engine constant | engine constant | engine constant | **not in any WATR** |

The bottom row is the load-bearing finding: **physics translate-up is zero-cost and
game-invariant.** The older games are not "harder" for physics — they simply
contribute a coarser synthesized `WaterFlow` through the same channel.
Radioactive/dirty FO3/FNV water is **not** a distinct format (ordinary authored
color/fog/fresnel) — no special-case arm.

---

## 5. New canonical types

Per the NIFAL "promote, don't add a 3rd type" rule, most fields promote onto
existing components. Four genuinely new types fill gaps where no ECS role exists.

### 5.1 Promote onto `WaterMaterial` (render gaps; sentinel for older games)

`sun_power` (A7 — landed; the Skyrim tail folds Specular Brightness /
Sun-Sparkle Magnitude / Sun-Specular Magnitude into the canonical scalar and
Sparkle Power into the sun exponent) · `scatter_color`/`scatter_amount`/
`scatter_extinction` (A8 sunlight sub-surface glow — landed, per the §2
component inventory and the §7 Phase-3 list) ·
`wave_amplitude`/`wave_frequency` (A11, including Skyrim's displacement
force override — landed) · authored three-layer noise UV and amplitude scales ·
authored reflection/specular/refraction controls ·
`normal_octaves: u8`
(A1, allow ≥4-6 to match Skyrim chop; sentinel 2 = today's `scroll_a/b`) ·
`noise_layers: [u32;3]` (resolved Skyrim NAM2-4 handles; sentinel `[u32::MAX;3]`) ·
`caustic_intensity`/`caustic_scale` (B4) · `reflection_source: { Rt, Cubemap,
Procedural }` (A13) · `below_water_fog: { near, far, color }` (Skyrim DNAM split;
sentinel = reuse above-water fog).

### 5.2 Distant water — live, per cell, without a parallel material type

Distant worldspace water reuses canonical `WaterPlane` / `WaterMaterial`; it
does not introduce a second *WaterLod* material representation. Since #5243
(2026-10-04, W2-01) the mesh is **per cell**: one quad per distant cell at
that cell's *effective* water height — explicit `XCLW` → that height, absent
`XCLW` → the **full-detail default** (`default_water_for_worldspace`: `DNAM`,
or Oblivion's sea level 0 — #5337: not `NAM4`, which differs on real content
and which a near cell does not use), authored dry sentinel → skipped —
out to the terrain-LOD reach, with quads whose LAND minimum sits above their
water skipped as fully occluded. The hole is the **resident set** (#5334),
not a radius: streaming requests only out to `radius_load` and unloads only
beyond `radius_unload`, so the ring at `radius_load`+1 is resident as
hysteresis at best — a `radius_unload` disc left it with neither near nor
distant water at worldspace entry and along the leading edge of travel.
Every wet cell that is not resident gets a quad, as terrain LOD holes only
actual residency (`cell_is_full_detail`). The old one-cell margin
(#1871 heritage, from the wrong-height-sheet era) cut a permanent waterless
ring at every boundary. The pre-#5243 single sheet at
the worldspace
default was wrong wherever a cell authors its own height: distant Lake Mead rendered
4,900 BU below its own rim. (#5243's census also reported **zero** inherit cells
for FNV, Skyrim and FO4; that was the FLT_MAX misreading above, so its
"authored-dry basins" are inherit cells.)
`crates/plugin/examples/xclw_census.rs` is the re-checkable census.
The render-only `WaterLodInfo { height, water_form, quad_heights }`
component retains provenance (default height, water form, and the live
quad-height histogram `water.dump` reports) for diagnostics and streaming
teardown. The default height and form are settled once at the translate
boundary (`env_translate::resolve_distant_water`): the full-detail pair
(`DNAM`/`NAM2`) for inherit cells, the authored `NAM3` form where there is
one. Oblivion authors `NAM2` but no `NAM3`/`NAM4`/`DNAM`, so it takes sea
level 0 and the `NAM2` form from the full-detail resolver and draws distant
water like every other title (#5335); worldspaces with neither draw none.
Neither does a worldspace whose WRLD `DATA` sets "No LOD Water" (`0x10` on
Oblivion / FO3 / FNV, `0x08` from Skyrim on; `translate_distant_water`, #7581).
The flag is the worldspace's own and is not inherited; full-detail water in
resident cells ignores it. In the installed masters it is set on 30 Oblivion
city and Shivering Isles worldspaces, 8 in `Fallout3.esm` (WashMonTop,
MegatonWorld and the other small worlds), 3 in `FalloutNV.esm`, Skyrim's
WhiterunWorld and FO4's DiamondCity, and on none of the main worldspaces.
Residency changes and grid crossings rebuild the mesh
(`rebuild_lod_water_mesh`, coalesced to 250 ms, ring re-selected from a
per-cell projection computed once at spawn — #5289) — the hole is *which
cells are skipped*, so the old translate-the-annulus trick cannot follow a
per-cell mesh; only the mesh handle swaps. An emptied ring keeps the entity
mesh-less (and zeroes the `water.dump` histogram) until a later rebuild
finds water again; a failed upload keeps the previous mesh and is retried
on the next real change, not every frame (#5339).

### 5.3 `PhysicsWaterConstants` — engine-defined buoyancy (ECS Resource)

```rust
pub struct PhysicsWaterConstants {
    density, linear_damping_in/out, angular_damping_in/out,
    swim_speed_mult, buoyancy_scale, current_drag,
    f_swim_height_scale, hold_breath_time, drown_dps,
}
```
**Game-invariant** — Bethesda's buoyancy is engine-defined, *not* in any WATR
(verified: no game authors physics params). Identical for all games.

### 5.4 `WaterContact` — per-body submersion (generalises camera-only `SubmersionState`)

```rust
pub struct WaterContact {
    surface_entity: Option<EntityId>,
    depth: f32,
    submerged_fraction: f32,
    head_submerged: bool,
    flow: Option<WaterFlow>,
    damage_per_second: f32,
}
```
`submerged_fraction` (displaced-volume estimate from collider-AABB vs
`WaterVolume` overlap) is the field buoyancy needs that the scalar `depth` cannot
provide.

### 5.5 `SplashEvent` / `RippleEvent` — transient markers

Modelled on `crates/scripting` `ActivateEvent`/`HitEvent`. Emitted on surface
crossing / submerged movement, feeding *both* the render ripple-normal injection
(A10) and audio — unifying render ripple and physics splash into one event.

---

## 6. What stays out of scope

- **Shader passes.** Like NIFAL/EXAL, no WATAL slice rewrites the Vulkan
  render-pass / pipeline. `water.frag` already consumes canonical inputs; WATAL
  changes only what *produces* them (and the §0 crash-fix bounds RT *cost*, not
  water sync). The one render plumbing change—moving water params off the full
  128-byte `WaterPush` to an indexed, growable per-frame SSBO—is complete, so
  the richer canonical material can grow without another pipeline-layout
  migration.
- **OpenMW-style RTT planar reflection cameras.** The flat-mesh + RT-ray
  substitution is the canonical realisation of reflection/refraction; keep it. The
  canonical *type* still carries DISPLACEMENT/LOD/DEPTH/REFLECTIONS/REFRACTIONS
  flags so the per-game translate can disable rays for opaque waterfalls
  (the water shaders branch on the `WATER_WATERFALL` / `WATER_LAVA` kind
  constants) without a shader per-game branch.
- **Per-frame BLAS water displacement.** Water receives raster-side displacement
  only; it remains outside the TLAS, so amplitude/frequency do not cause per-frame
  acceleration-structure rebuilds.

---

## 7. Rollout order

Each phase ships independently behind `cargo test` (pure translate + system unit
tests); the render/physics-device parts are validated by the smoke-test pattern
(`docs/smoke-tests/README.md`) since they need a Vulkan device + game data.

1. **Phase 0 — CRASH-FIX FIRST — CLOSED 2026-06-20** (§0). Folded into the
   exterior reroute. The test gate was a validation-clean exterior fly through
   the water-adjacent grid `(2,-10)` under the watchdog.

2. **Phase 1 — CANONICAL TYPE + TRANSLATE — PARTIAL.** Wave amplitude/frequency,
reflection tint, authored direct-sun glint, per-game default-water height,
authored worldspace LOD water, NAM2–4 noise layers, and bounded sunlight
   scattering, localized surface disturbance emitters, transient disturbance
   markers, and concrete spatial audio for splash/ripple interaction are live.
   An ignored real-master fixture asserts finite, ordered canonical fields
   across installed Oblivion, FNV, Skyrim SE, and FO4 masters. The cross-game
   `m-exteriors.sh cycle` gate keeps each exterior live while sampling
   sunrise/noon/night, and requires healthy captures, finite environment and
   pre-tonemap state, and resident canonical water at every phase. Remaining
   translation work is the rest of the Skyrim DNAM-tail decode.

3. **Phase 2 — PHYSICS FORCE API + BUOYANCY / FLOW — BODY CORE LIVE
   2026-08-10.** Force/reset APIs, pre-step application, `WaterContact`, buoyancy,
   submerged damping, and bounded current drift are live with real-solver tests.
   Current force matches velocity along the canonical flow axis instead of adding
   an unbounded constant acceleration. Water remains a trigger volume, not a
   solid Rapier plane, so entering it cannot block bodies or the character.
   W0's real-data waterline GPU smoke is closed, and the real-data
   dynamic-body gate (`w2-dynamic-water.sh`, 2026-10-26) runs on FNV's Lake Mead:
   two authored clutter bodies reach the contact sink, float at a submerged
   fraction of 0.6 and hold it; with the swell they ride a moving surface and stay awake, so the gate asserts that only the floats are ever awake, not that the world reaches zero. The *current* half of that
   gate is not observable on shipped content: none of the five fixtures has an
   authored dynamic body in a flowing plane (`water.contacts` at each fixture:
   FNV 2 bodies in calm water, FO3 1, Oblivion/Skyrim/FO4 0). **Player traversal closed
   2026-09-09** — see the W1 block in §2 and the
   `w1-water-traversal.sh` gate in §8. The existing
   dry→wet one-shot wake and settled-float sleep
   discipline remains load-bearing: water must never pin the exterior physics
   world awake. Test gate for body physics is closed (rise, settle, downstream
   drift, calm-water quiescence); the real-data dynamic-body gate is
   `w2-dynamic-water.sh` (contact and float; current unobservable).

4. **Phase 3 — RENDER-FIDELITY + GAMEPLAY POLISH — OPEN (two items left).**
   The indexed per-frame water UBO, authored noise layers, bounded sunlight
   scattering, the kinematic swim core, bounded breath/drowning damage, the
   OpenMW-style swimlevel threshold, `SplashEvent`/`RippleEvent` → particle +
   audio, bounded ripple normal injection (A10), and the data-driven
   `WaterKind` classification (W3.18 audit, 2026-09-18: authored `NAM0`
   linear velocity and `NAM5` flow noise drive Rapids/River, `material_name`
   drives Lava, and the EDID name is only the fallback signal in
   `classify_water_kind_and_flow` — the "replace the heuristic" item is
   done) are all live. Underwater god-rays (2026-10-26): `composite.frag`
   `underwaterGodRays` marches 24 jittered steps down the view ray through the
   water column. Each sample refracts the sun (Snell, n = 1.333), finds where its
   sun ray crossed the surface, takes a ridged two-scale value-noise focusing
   pattern there (the wave crests acting as lenses), and attenuates along the sun
   path and the view path with the authored fog span (`k = 2 / span`, matching
   `underwater_extinction`). The result is light columns that converge in
   perspective and follow the refracted sun direction — the screen-space streak
   fan it replaces could not. The camera's depth below the surface and the fog
   span reach the shader through `UnderwaterView.surface` into the reserved
   `caustic_flags.zw` lanes. Scene occluders block the light through a
   depth-buffer contact test (`underwaterSunVisibility`: three taps up the refracted
   sun ray to the surface and three along the unrefracted ray above it, blocked
   when the scene surface at the tap's pixel lies 6–160 BU in front of it) — a
   screen-space term, so off-screen geometry casts nothing, and there is no TLAS
   in composite, so it is not a trace. *Shown in a capture:* under Riften's docks
   (Skyrim, Tamriel 41,-24, camera `168200 10380 96496` looking up) the same pose
   with the test disabled floods the haze across the area under the boardwalk;
   enabled, the light is confined to the opening between the beams.
   Captures: `~/Downloads/byro-watal-godrays/`. Taps that only reached the water
   surface (the first version) could not see overhead docks — the above-surface
   taps are what make it work. The focusing pattern is procedural, not the live wave field; its scales (70 /
   37 BU), sharpness (ridge^6) and the 0.12 energy factor are chosen values. Remaining: the §2 remainder (residual
   unnamed Skyrim DNAM tail bytes — xEdit dev-4.1.6 marks every still-
   unread offset unnamed, so nothing meaningful is left to decode there).
   Each sub-item independently shippable.

---

## 8. Tooling

- **Shipped 2026-08-10:** `water.dump` prints every live canonical
  `WaterMaterial`/`WaterFlow`/`WaterVolume`, identifies the plane containing the
  active camera, and reports camera submersion.
- **Shipped 2026-08-10:** `water.contacts` lists every body with a
  `WaterContact` (depth, submerged fraction, full-submersion flag, flow, and
  source material). `m-exteriors.sh` captures both commands in its retained
  per-game debug artifact.
- **Shipped 2026-08-20:** `water.dump` now reports the worldspace-level LOD
  water entity, authored height, and resolved NAM3 water form when present;
  the provenance is attached to the render-only LOD entity and disappears with
  it on unload.
- **Shipped 2026-09-04:** `m-exteriors.sh water` is the real-data W0 GPU gate.
  It runs the Skyrim `(2,-10)` flowing-water fixture and FNV Lake Mead
  `(19,13)`, retaining paired above/below captures, `water.dump`,
  `water.contacts`, finite-output telemetry, and an image-delta verdict.
  That delta oracle is deliberately weak (a >0.01 full-frame mean difference
  between poses 250–450 units apart with different look angles), so
  above/below material fidelity beyond it is MANUAL acceptance
  (EXT-D7-2026-09-19-06 item 5). Dynamic-body contact remains a separate
  open gate.
- **Shipped 2026-09-09:** `docs/smoke-tests/w1-water-traversal.sh` is the W1
  traversal gate — a real `CharacterController` capsule walking shore → swim →
  dive → surface → shore → water-adjacent cell boundary on both frozen
  profiles, driven entirely through `ActionBindings` → `ActionState` → the
  Rapier KCC with no teleport in the route. It pins the swimming/grounded
  exclusion, the player's canonical `WaterContact`, the surface clamp, the
  from-rest water exit, support across the streaming boundary, and a bounded
  camera-waterline transition count (the anti-strobe check). Fixtures declare
  what their water can physically gate: FNV Lake Mead (deep, head submersion +
  camera waterline) and Skyrim's White River at Tamriel (4,-11) (~96 BU deep,
  so `W1_HEAD_SUBMERSION=0` and the descent is gated on depth alone).
- **Shipped 2026-09-09:** `player.status` carries a water line — wet/dry, the
  swim verdict through the same `depth_reaches_swimlevel` predicate the
  controller decides on, depth, submerged fraction, the canonical
  head-submerged flag, breath, and flow.
- A per-game translate-up unit harness (Phase 1) asserting SENTINEL-identity across
  Oblivion / FNV / Skyrim WATR inputs.

---

## 9. Resolved questions (research pass, 2026-06-19)

### Standing WATR carrier census (installed vanilla masters, 2026-08-20)

This is the re-checkable ground truth for §4's payload row; it distinguishes
visual carriers from the separate short damage DATA records.

| Master | WATR records | Visual/damage carrier lengths |
|---|---:|---|
| Oblivion.esm | 23 | DATA: 102×17, 86×2, 62×1, 42×2, 2×1 |
| Fallout3.esm | 53 | DNAM: 196×41, 184×1; DATA: 186×11, 2×42 |
| FalloutNV.esm | 78 | DNAM: 196×69, 184×1; DATA: 186×8, 2×70 |
| Skyrim.esm | 34 | DNAM: 228×31, 232×3; DATA: 2×34 |
| Fallout4.esm | 42 | DNAM: 201×40, 188×2; DATA: 0×42 |
| SeventySix.esm | 47 | DNAM: 148×47; DATA: 0×47 |
| Starfield.esm | 15 | DNAM: 152×15; DATA: 0×15 |

Sources: OpenMW (`/mnt/data/src/reference/openmw/`), nif.xml
(`/mnt/data/src/reference/nifxml/nif.xml`), Havok 2013
(`/mnt/data/src/reference/havok-2013`), and the in-repo decode/translate code.

### Q1 — Is Skyrim's WATR really a superset of the older games? → **Yes.**

Oblivion DATA (~102 B) ⊂ FO3/FNV DATA (196 B) ⊂ Skyrim DNAM (252 B+) share a
60-byte wind/wave/reflect/fresnel/fog/color prefix (`water.rs:135-209`). Skyrim
only *adds* fields (NAM2-4 noise paths, GNAM related-water links, displacement/LOD/depth
flags, linear-velocity flow). Skyrim is the natural canonical schema; older games
leave Skyrim-only fields at sentinel exactly as `decode_data` already does.
nif.xml gates `WaterShaderProperty` as `#FO3_AND_LATER#` (`:6322`) and
`BSWaterShaderProperty` as `#SKY_AND_LATER#` (`:6695`) — confirming the era split.

### Q2 — Does any game author water *physics* params? → **No.**

No game's WATR authors buoyancy, density, swim speed, or current drag — in
Bethesda these are engine-defined. Authoritative buoyancy semantics come from
Havok `hkpBuoyancyAction` (Havok 2013) and the Skyrim havok water material
(nif.xml `:596` `SKY_HAV_MAT_WATER`, `:773` `SKYL_CLUTTER` "float on water
surface", `:780` `SKYL_WATER`). So `PhysicsWaterConstants` is engine-canonical and
game-invariant (§4 bottom row, §5.3).

### Q3 — What is the reference swim / submersion model? → **OpenMW movementsolver.**

`swimlevel = waterLevel − halfExtentsZ·fSwimHeightScale`
(`movementsolver.cpp:149`, `worldimp.cpp:2111-2134`); below it, gravity off + full
3D movement + clamp to surface (`:149-380`); inert/dead bodies float to surface
(`:155-161` — the closest OpenMW gets to buoyancy; true Archimedes is the one
feature OpenMW lacks, sourced from Havok per Q2). Drowning: `fHoldBreathTime` then
3 dmg/sec (`actors.cpp:963-1010`). Water plane: `btStaticPlaneShape(+Z, height)`
on `CollisionType_Water` (`physicssystem.cpp:811-847`). Ripples: per-actor
emitters on movement > 10 u (`ripplesimulation.cpp:148-195`).

### Q4 — Skyrim surface-render feature set? → **multi-octave normals + depth-aware refraction + scattering.**

6-octave animated normals with wave-weight blending (OpenMW `water.frag:60-134`,
`WAVE_SCALE=75`), Fresnel reflection mix (`:144`), depth-aware refraction with
shore suppression + Beer-Lambert tint (`:147-202`), sun specular (`:160-176`),
sunlight scattering (`:202-212`), wobbly-shore + foam (`:217-233`), rain/disturbance
ripple injection (`:82-133`). The engine now uses a six-octave procedural
fallback for textureless legacy water plus authored texture layers where present;
`normal_octaves` (§5.1) lets the canonical reach Skyrim chop.

### Q5 — Open item: exact byte offsets of the remaining Skyrim tail. → **MEDIUM confidence; verify before relying.**

The verified Skyrim underwater fog amount/pair at DNAM offsets 140/144/148, physical normal
magnitude at 92, displacement
force at 76, all three noise UV scales at 172/176/180, three noise amplitude
scales at 184/188/192, and depth weights at 208/212/216/220 now feed the
canonical presentation path, with reflection/specular controls at 152/156/196/204;
the separate specular magnitude at 160, Specular Brightness at 168, and Sun
Sparkle Magnitude at 200 now scale the sun-glint intensity; Sun Sparkle Power
at 224 scales its exponent;
the Skyrim SE-only 232-byte extension's flow-map tile scale at 228 now scales
the visual scroll rate while leaving the canonical physics current bounded;
remaining authored tail fields remain `raw_dnam`
and **best-effort** across Skyrim 1.5/1.6. FO3/FNV DATA offsets 144/148 (underwater
fog) and 172/176 (noise UV scales), plus FO4 DNAM offsets
44/48 (underwater fog), 76/80 (displacement), 152/156/160 (noise amplitudes),
and 164/168/172 (noise UV scales), now feed canonical water fields;
Skyrim's DNAM rain-simulator force/velocity/falloff/dampener at 56/60/64/68
now feed the shared precipitation ripple path;
the remaining Skyrim fields should be byte-decoded via the extract→trace method
([[nif_v10x_stride_drift_resolved]]). Until then they stay SENTINEL — correctness
is not blocked, only fidelity.

The authoritative Skyrim WATR definition also contains a one-byte `Texture
Blend` value after the three legacy RGB colors. xEdit does not assign it a
runtime meaning, so it remains preserved in `raw_dnam` rather than being
guessed into the normal-layer or opacity paths. The authored underwater tint
and near/far fog pair are now part of the runtime
water UBO. When the camera is below a horizontal surface, the fragment pass
uses that response; records without a valid underwater tail retain the shared
above-water ramp and legacy tint behavior.
Starfield's authored flow-map tile scale now multiplies visual wave scroll
rates only; the bounded physics current remains independent.
GNAM's related-water underwater link is also resolved one hop into the
canonical underwater tint/fog payload, with a safe fallback for missing or
self-referential links.
The daytime/nighttime GNAM links are blended per frame using the same
climate-authored TOD factor as the sky and fog system, so FO3/FO76 climates
with non-default sunrise/sunset breakpoints do not snap water at fixed hours.
