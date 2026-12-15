# Cloud Styles — Product Requirements

**Status**: ACTIVE (2026-12-14). Revision 5 folds in the Phase 0 findings and
corrects a wrong statement about the deck at high coverage; revision 6 moves the
type axis into Phase 1 (#7940 / #7941); the owner approved revision 3. Statements about how an
original engine, format or tool behaves cite external sources; a claim that
could not be verified is marked **Phase 0: verify** instead of being stated
as fact.

**Tracking**: #7938 (parent), #7939 (Phase 0), #7940 (Phase 1), #7941 (Phase 2),
#7942 (Phase 3)

**Scope**: for players of the supported exteriors, the cloud deck looks like
clouds, changes shape while they watch, and differs with both the weather and
the zone. In: the procedural deck's shape and motion, a cloud type, and the
translation from weather and worldspace to what the renderer draws. Cloud
shadows, reflections and sky light follow because they sample the same deck.
Out: which weather is chosen and when, precipitation and wetness, the games'
authored high cloud layers, and flying through clouds.

**Related**: this document states the *promise*; the designs below own the
*how*. Every mechanism promised here has an owner in this table, or Phase 0
writes the missing design.

| Mechanism | Owning design |
|---|---|
| Cloud march, density, cloud shadows, upper plane | [SKYAL](../engine/skyal.md) |
| WTHR / worldspace → canonical sky inputs | [EXAL](../engine/exal.md) |
| Which weather an exterior gets | [Volumetric Lighting PRD](volumetric-lighting.md) (region weather) |
| Fog's use of the shared noise volumes | [Procedural volumetric fog](../engine/procedural-volumetric-fog.md) |
| Rain, snow and wet surfaces | [Wet-surface accumulation PRD](wet-surface-accumulation.md) |

Normative terms **MUST**, **SHOULD** and **MAY** have their RFC 2119
meanings, as in the related designs. Requirement IDs use the `CLD-` prefix.

---

## 1. Product thesis

The owner, 2026-12-08, comparing our sky with another recreation of the same
game: "They actually look like procedural clouds, and they actually have
motion and morphing unlike ours." And: "The thing we did right is having
proper borders for clouds." After the first prototype: "we need to read some
documentation about procedural clouding to make their shapes more credible,
and different clouding styles according to both the weather and climate of
the zone."

The corollary that shapes every requirement below: **a cloud style is a small
set of numbers chosen outside the renderer.** The games state no climate, so
the zone part of those numbers is our art direction and is labelled as such.
The engine will not guess a cloud type from a texture file name
([SKYAL, FO3/FNV weather evidence](../engine/skyal.md#fo3fnv-weather-evidence-2026-09-14)),
will not branch on a game inside a shader, and will not soften cloud edges to
hide noise.

---

## 2. Terminology

| Term | Meaning |
|---|---|
| **Deck** | The raymarched procedural cloud shell ([SKYAL](../engine/skyal.md)) |
| **Upper plane** | The 2D layer that draws the weather's authored cloud textures behind the deck ([SKYAL §2.4](../engine/skyal.md#24-far-to-near-composite-upper-cloud-plane-aerial-perspective-2026-10-20)) |
| **Coverage** | The fraction of sky columns that hold cloud ([SKYAL §2.5](../engine/skyal.md#25-cloud-coverage-per-column-and-cloud-shadows-2026-10-20)) |
| **Cloud type** | A value from 0 to 1 selecting the density-over-height shape: stratus, stratocumulus, cumulus |
| **Cloud state** | Every number the renderer needs to draw one sky's deck (§3.2) |
| **Weather signal** | A fact a WTHR record states: classification, rain, snow, thunder, wind speed |
| **Zone profile** | Our fair-weather cloud state for one game's worldspace |

---

## 3. Core model

A **zone profile** gives the fair-weather sky of a place. **Weather signals**
move it. The result is one **cloud state**, and only that crosses into the
renderer. A weather cross-fade blends two cloud states.

### 3.1 Cloud types

| Type value | Name | Target look |
|---|---|---|
| 0 | Stratus | A grey layer with a fairly uniform base ([WMO](https://cloudatlas.wmo.int/en/stratus-st.html)) |
| 0.5 | Stratocumulus | A sheet or patches of rounded masses or rolls ([WMO](https://cloudatlas.wmo.int/en/stratocumulus-sc.html)) |
| 1 | Cumulus | Detached, sharp-edged domes with a darker, nearly level base ([WMO](https://cloudatlas.wmo.int/en/cumulus-cu.html)) |

Two modifiers sit on top of the type: **anvil**, for a
[cumulonimbus](https://cloudatlas.wmo.int/en/cumulonimbus-cb.html), and
**rain density**, for the dark diffuse layer of a
[nimbostratus](https://cloudatlas.wmo.int/en/nimbostratus-ns.html).

The ordering of the type axis follows the Nubis cloud map (Schneider & Vos,
[2017](https://advances.realtimerendering.com/s2017/Nubis%20-%20Authoring%20Realtime%20Volumetric%20Cloudscapes%20with%20the%20Decima%20Engine%20-%20Final%20.pdf),
slides 29 and 59).

### 3.2 Cloud state

Coverage, type, base altitude, thickness, anvil, density, lean, drift
velocity and shape-change rate.

### 3.3 Weather signals

Starting values; Phase 2 tunes them and records the result in SKYAL.

| Signal | Effect on the zone profile |
|---|---|
| Pleasant | The profile as written |
| Cloudy | Toward stratocumulus; more coverage |
| Rain | Toward stratus; high coverage; lower, thicker, denser |
| Snow | Toward stratus; high coverage; low base |
| Thunder | Anvil and towers |
| Wind speed | Faster drift and more lean |
| No classification | The profile as written, at today's unclassified coverage |

The original tools document the classification as affecting "water surfaces,
NPC dialogue, and other game logic" and wind speed as affecting cloud and
tree movement (CS and GECK wiki, *Weather*; local dumps
`cs-uesp-wiki` and `geck-uesp-wiki`). Neither documents a cloud type.

### 3.4 What exists

The inventory below is the state at HEAD on 2026-12-08. The Phase 0 baseline
replaces it as the reference.

| # | Mechanism | Today |
|---|---|---|
| 1 | Base noise | One channel, 64³, Perlin with one Worley octave, shared with fog (`volumetrics/noise.rs`) |
| 2 | Detail noise | One channel, 32³, Worley with one Perlin octave (same file) |
| 3 | Edge distortion | None (`shaders/include/clouds.glsl`) |
| 4 | Lean with height | None (`cloud_field_xz`) |
| 5 | Density over height | One fair curve blended toward one storm curve (`cloud_height_gradient`) |
| 6 | Cloud type | None; a storm / stratiform blend only (`cloud_morphology`) |
| 7 | Altitude | Fixed shell (`CLOUD_LAYER_BOTTOM`, `CLOUD_LAYER_TOP`) |
| 8 | Coverage | Five constants chosen by classification (`fog_coverage_from_weather`); not the cloud amount drawn ([SKYAL §2.6.1](../engine/skyal.md#261-measurements-and-the-head-baseline)) |
| 9 | Overcast shadow | A uniform extinction added in the shadow bake. The deck it compensated for was sparse; the stratiform blend now fills it, and the term still applies on top ([SKYAL §2.6.1](../engine/skyal.md#261-measurements-and-the-head-baseline)) |
| 10 | Zone | None; the climate chooses the weather only (`env_translate/climate.rs`) |
| 11 | Motion | The deck drifts with the wind and the 3D noise rises through it, edges faster than bodies (`advance_deck_evolution`, landed under Q3); the weather map does not rise |

---

## 4. Goals and non-goals

### 4.1 Goals

- **CLD-G-001 — Credible shapes.** The owner accepts a capture sheet in which
  each cloud type is recognisable as itself.
- **CLD-G-002 — Living sky.** With the wind stopped, cloud shapes measurably
  change within a minute.
- **CLD-G-003 — Crisp borders kept.** Cumulus edge width is no worse than the
  HEAD baseline.
- **CLD-G-004 — Weather reads.** Fair, overcast, rain and thunder skies are
  different shapes, not one shape at different amounts.
- **CLD-G-005 — Zones read.** The reference worldspaces of §7 have different
  skies under the same forced weather.
- **CLD-G-006 — Affordable.** Cloud passes and memory stay inside the budget.

### 4.2 Non-goals

- **CLD-NG-001.** Choosing or timing weather. Climate and region tables stay
  with the [Volumetric Lighting PRD](volumetric-lighting.md).
- **CLD-NG-002.** Rain, snow, wetness and lightning bolts
  ([wet-surface PRD](wet-surface-accumulation.md)).
- **CLD-NG-003.** Hand-authored or voxel clouds, and a camera inside them.
- **CLD-NG-004.** Matching the original 2D skies
  ([ROADMAP anti-scope](../../ROADMAP.md#what-we-are-not-doing-anti-scope)).
- **CLD-NG-005.** Inferring density or type from cloud texture names.
- **CLD-NG-006.** Saving cloud state. It is derived from the weather and the
  worldspace, so the save format does not change.

---

## 5. Requirements by area

### 5.1 Shape (`CLD-SHAPE`)

References: Schneider & Vos
[2015](https://www.advances.realtimerendering.com/s2015/The%20Real-time%20Volumetric%20Cloudscapes%20of%20Horizon%20-%20Zero%20Dawn%20-%20ARTR.pdf)
(slides 29-37) and 2017 (slides 28-46); Schneider
[2022](https://advances.realtimerendering.com/s2022/SIGGRAPH2022-Advances-NubisEvolved-NoVideos.pdf)
(pages 20-29).

- **CLD-SHAPE-001.** The cloud base noise MUST carry a Perlin-Worley channel
  and three Worley frequencies. Today: one pre-mixed channel.
- **CLD-SHAPE-002.** The base shape MUST be remapped by the Worley
  frequencies, as the 2017 deck does on slide 36.
- **CLD-SHAPE-003.** Fog's noise volumes MUST stay byte-identical, shown by a
  test over the generated texels.
- **CLD-SHAPE-004.** Detail erosion MUST remain wispy at the cloud base and
  billowy above it. Today: shipped in `cloud_density`.
- **CLD-SHAPE-005.** Density over height MUST be a function of cloud type,
  with the bottom and the top shaped independently.
- **CLD-SHAPE-006.** The deck SHOULD distort its detail lookup with a swirl
  (curl) texture.
- **CLD-SHAPE-007.** The deck MUST lean downwind with height by the cloud
  state's lean, and not at all at zero lean.
- **CLD-SHAPE-008.** An anvil value above zero MUST widen coverage near the
  top of the layer.
- **CLD-SHAPE-009.** Coverage at two columns one base-noise tile apart MUST be
  able to differ, so the horizon does not repeat one cloud.
- **CLD-SHAPE-010.** Median cumulus edge width MUST NOT exceed the Phase 0
  baseline.

### 5.2 Motion (`CLD-MOT`)

- **CLD-MOT-001.** With zero wind, two same-seed captures a minute apart MUST
  differ by more than two same-seed captures taken at the same time.
- **CLD-MOT-002.** Edge detail SHOULD change faster than cloud bodies.
- **CLD-MOT-003.** Shape change and drift MUST be accumulated on the host and
  wrapped at whole noise periods, never computed as rate × session time
  (the fault [SKYAL](../engine/skyal.md#weather-driven-cloud-morphology-2026-09-14)
  records for drift and precipitation).

### 5.3 Weather (`CLD-WX`)

- **CLD-WX-001.** The translate step MUST derive the weather part of the cloud
  state from the signals in §3.3 and no others.
- **CLD-WX-002.** A weather cross-fade MUST interpolate every cloud state
  field, with no jump when the fade ends.
- **CLD-WX-003.** At type 0, the fraction of columns the deck alone renders
  opaque MUST be within 0.1 of coverage. Today rain and snow skies are opaque
  in every column, above their coverage of 0.86 and 0.80.
- **CLD-WX-004.** Once CLD-WX-003 holds, the shadow bake's uniform overcast
  term MUST be removed or reduced so the ground is not dimmed twice. Today it
  is.
- **CLD-WX-005.** A weather with thunder MUST resolve to a non-zero anvil.

### 5.4 Zones (`CLD-ZONE`)

- **CLD-ZONE-001.** A zone profile MUST be looked up by game and worldspace
  editor ID together; Oblivion and Skyrim both name a worldspace `Tamriel`.
- **CLD-ZONE-002.** A child worldspace without its own profile MUST inherit
  its parent's, following the chain climate inheritance already walks.
- **CLD-ZONE-003.** An unlisted worldspace, including any a mod adds, MUST get
  a default profile.
- **CLD-ZONE-004.** All profiles MUST live in one table at the translate
  boundary, each marked as art direction or citing its source.
- **CLD-ZONE-005.** The renderer MUST receive the cloud state only, with no
  game, worldspace or record identity.
- **CLD-ZONE-006.** An interior's view of the outdoor sky MUST keep the cloud
  state of the exterior, as it keeps the exterior sun colour today.
- **CLD-ZONE-007.** A console command MUST print the cloud state in effect,
  the weather signals and the profile used, or that it is the default.

### 5.5 Cost and consistency (`CLD-PERF`)

- **CLD-PERF-001.** GPU time of the cloud passes on the worst reference view
  MUST stay within the budget of §10 Q4.
- **CLD-PERF-002.** Added video memory MUST NOT exceed 16 MiB.
- **CLD-PERF-003.** The visible deck, the sky probe and the shadow bake MUST
  use one density function and one cloud state.

---

## 6. Deliberate deviations and risks

| # | Original behaviour | Redux behaviour | Becomes redundant | Risk and its requirement |
|---|---|---|---|---|
| 1 | Clouds are textured layers set per weather (CK wiki, *Weather*, Cloud Textures) | A procedural deck in front of the authored textures (CLD-SHAPE) | Cloud-shape texture replacers, for the deck | An author's sky art is covered; the upper plane keeps it, and §10 Q2 limits the deck to low and middle cloud |
| 2 | A climate is a list of weathers with chances (GECK wiki, *Climate*) | A zone profile also shapes the sky (CLD-ZONE) | None | A mod's worldspace has no profile → CLD-ZONE-003 |
| 3 | Skyrim without mods casts no moving cloud shadow: a community mod is what [adds them](https://wccftech.com/skyrim-gets-dynamic-cloud-shadows-thanks-to-new-mod/). No source was found either way for the other titles | Cloud shadows follow the deck | None | More cloud darkens outdoor scenes → CLD-WX-004 and the direct-sun metric |
| 4 | — | Better shapes cost more noise lookups | None | Frame time → CLD-PERF-001 |

One further risk: SKYAL records three failed attempts to make coverage fill the
sky, which read as slabs or towers
([§2.5](../engine/skyal.md#25-cloud-coverage-per-column-and-cloud-shadows-2026-10-20)).
Phase 2 tries again with a type-dependent profile, and CLD-G-001 is its judge.

---

## 7. Per-game scope and acceptance

### 7.1 Per-game scope

| Game | In scope | Why / wave |
|---|---|---|
| Fallout: New Vegas | yes | Wave 1, the reference title. Its master flags no rain or snow, so the zone profile carries most of the style |
| Skyrim (LE / SE / AE) | yes | Wave 1: has rain, snow and thunder weathers |
| Fallout 3 | yes | Wave 2: shares the New Vegas record shape |
| Oblivion | yes | Wave 2 |
| Fallout 4 | yes | Wave 2 |
| Fallout 76 | no | Not a target ([ROADMAP anti-scope](../../ROADMAP.md#what-we-are-not-doing-anti-scope)) |
| Starfield | no | Gets the default profile; its weather sounds carry no type yet ([SKYAL](../engine/skyal.md#weather-driven-cloud-morphology-2026-09-14)), and planetary skies are a different problem |

Reference worldspaces: `WastelandNV`, Skyrim `Tamriel`, `Wasteland`, Oblivion
`Tamriel`, `Commonwealth`. All five are in the installed masters
([SKYAL §2.6.3](../engine/skyal.md#263-weather-signals-per-master)).

### 7.2 Acceptance

A new script, `docs/smoke-tests/cloud-styles.sh`, drives a held engine with
`byro-dbg` on the installed game data, with a fixed `BYRO_CLOUD_SEED` and
`BYRO_HOUR`, and forces weathers with `weather.force`. It passes when:

1. Each reference worldspace reports its own profile (CLD-ZONE-007).
2. Forced fair, overcast, rain and thunder weathers report different cloud
   states, using Skyrim, which has all four.
3. The motion check of CLD-MOT-001 passes.
4. The edge width, opaque fraction and GPU time are within CLD-SHAPE-010,
   CLD-WX-003 and CLD-PERF-001.
5. The owner has accepted the capture sheet (CLD-G-001).

No game file or capture of one is checked in.

---

## 8. Metrics

The numbers live in [ROADMAP.md](../../ROADMAP.md), in a cloud-styles row
added on approval.

| Metric | Definition | Granularity |
|---|---|---|
| Edge width | Median pixels across a cloud boundary between nearly clear and nearly opaque, fixed seed and view | Per type |
| Opaque fraction | Opaque columns of the deck alone ÷ all columns, against coverage | Per type and coverage |
| Shape change | Image difference over a minute ÷ same-time difference, wind stopped | Per type |
| Cloud GPU time | Sum of the composite and sky cube brackets, worst view. The cloud shadow bracket is nested inside sky cube | Per phase |
| Added memory | Bytes of new cloud textures | Per phase |
| Direct sun | Mean cloud transmittance of the sun over the cloud shadow map, before and after | Per sky |

---

## 9. Delivery sequence

**Phase 0 — Baselines and evidence (no engine code).** Define the edge-width
and opaque-fraction measurements and record them at HEAD with GPU time and
direct sun. Read the sources not yet covered: the WMO species and high-cloud
pages, and sources on cloud bases in desert and cold climates. Census the weather signals of each
in-scope master. Draft the zone table. Write the shape design in SKYAL. Take
the §10 decisions. Exit: a checked-in baseline table, and a zone table in
which every row cites a source or says "art direction".

**Phase 1 — Shape, motion and the type axis.** CLD-SHAPE-001 to -007, -009,
-010, CLD-MOT, CLD-PERF, and the type axis of §3.1 (0 stratus, 0.5
stratocumulus, 1 cumulus) as the input to the height profile. Exit:
CLD-SHAPE-003, CLD-SHAPE-005, CLD-SHAPE-010, CLD-MOT-001 and CLD-PERF-001
pass, and the owner accepts the capture sheet of all types.

**Phase 2 — Weather-driven types.** Choosing the type on Phase 1's axis from
the §3.3 signals, plus CLD-SHAPE-008 and CLD-WX. Exit: CLD-WX-003 passes and
the owner accepts the capture sheet of the fair, overcast, rain and thunder
skies.

**Phase 3 — Zones.** CLD-ZONE and the smoke script, wave 1 then wave 2. Exit:
`docs/smoke-tests/cloud-styles.sh` passes on every in-scope title.

---

## 10. Decisions required

1. **Q1 — Where does a zone's climate come from?** Recommended: a table we
   write per game and worldspace, moved by each weather's signals; the owner
   asked for this draft on that approach. Alternative: derive it from the game
   files alone, which keeps modded worldspaces distinct but has no climate
   field to read, and Skyrim's cloud textures are only numbered.
   **Decided** (2026-12-08): the recommendation.
2. **Q2 — Who draws high clouds?** Recommended: the upper plane, from the
   weather's authored textures, so each game keeps its own high sky and mood.
   Alternative: procedural cirrus from the zone profile, which allows more
   variety and competes with the authored art
   ([SKYAL §2.4.1](../engine/skyal.md#241-the-games-temperature-and-mood-are-the-base-2026-10-20)).
   **Decided** (2026-12-08): the recommendation.
3. **Q3 — What happens to the 2026-12-08 prototype?** It is uncommitted, in a
   separate worktree: shape change over time, a faster calm drift, and cumulus
   shapes tuned by eye. Recommended: land the motion part alone as a tuning
   change, so the sky moves before Phase 1, and drop the by-eye shapes in
   favour of Phase 1. Alternative: land all of it, which improves fair skies
   now and gets rewritten; or hold all of it, which leaves the sky static
   until Phase 1.
   **Decided** (2026-12-08): the recommendation.
4. **Q4 — How much GPU time may clouds take?** Recommended: no more than 1.5×
   the Phase 0 baseline at a 1280×720 render on the worst view, trimming the
   march if exceeded. Alternative: a fixed millisecond ceiling, easier to
   state but tied to one machine; or a quality setting, which adds a second
   path to keep working.
   **Decided** (2026-12-08): the recommendation.

---

## 11. Document map

| Need | Go to |
|---|---|
| Deck, lighting, cost, shadows, prior attempts | [SKYAL](../engine/skyal.md) |
| The translate boundary | [EXAL](../engine/exal.md) |
| Weather selection | [Volumetric Lighting PRD](volumetric-lighting.md) |
| Precipitation and wetness | [Wet-surface accumulation PRD](wet-surface-accumulation.md) |
| The sky probe's lighting promise | [Reference lighting PRD](reference-lighting.md) |
| Height levels by latitude | [WMO Cloud Atlas](https://cloudatlas.wmo.int/en/useful-concepts.html) |
| Live milestone state and published metrics | [ROADMAP.md](../../ROADMAP.md) |

---

## 12. Revision and review log

| Rev | Date | Change | Review |
|---|---|---|---|
| 1 | 2026-12-08 | First draft | — |
| 2 | 2026-12-08 | Owner decided Q1–Q4, each as recommended | — |
| 3 | 2026-12-08 | PROPOSED → APPROVED | owner: approved |
| 4 | 2026-12-08 | APPROVED → ACTIVE: #7938–#7942 filed; the Phase 0 verify items are in #7939 | — |
| 5 | 2026-12-08 | Phase 0 findings. Correction: §3.4 row 9 and CLD-WX-003 said the deck stays sparse at high coverage; measured, it is a full sheet. Direct sun is now measured on the cloud shadow map, not on loaded terrain. Cloud GPU time no longer adds the nested shadow bracket. Verify items closed. §3.4 row 11 records the motion change landed under Q3 | — |
| 6 | 2026-12-14 | The type axis (§3.1) moved from Phase 2 to Phase 1: it is CLD-SHAPE-005's own input and was already built beside the cumulus shape. Phase 2 now only chooses the type from the §3.3 signals, and each phase's exit capture sheet is its own (#7940 / #7941). No requirement changed | owner: approved |
