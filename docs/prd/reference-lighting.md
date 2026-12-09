# Reference-Quality Lighting — Product Requirements

**Status**: ACTIVE (2026-12-09). Revision 80; the new wording of
revisions 74 to 80 is not yet approved. The change history is in
§12. Every decision in §10 is decided and every Phase 0 verify item is
closed or filed as an issue (V16 filed in rev 60; V14 closed in rev 61; V15 closed in rev 62, its byte-cap gap decided in rev 63 as Q12).

**Tracking**: #6595 (parent). Phases: #6596 (0), #6601 (1a), #6598 (1b), #6602 (2), #6603 (3), #6604 (4), #7787 (4b), #6599 (5).
Phase 3 children: #6721
(RLT-SHD-012, closed in rev 40), #7091 (the light-animation seed, an
RLT-OPS-004 regression, fixed in rev 41). Phase 3 closed in rev 41. Phase 4 children: #7151 (RLT-IBL-008 F3, fixed in rev 48), #7148 (exterior reference rungs carrying a medium, closed 2026-12-01). Phase 4 closed in rev 50. Phase 4b closed in rev 73 (#7787, 2026-12-06). M51 tools built here: #6600
(exporter, PTR-VAL-004), #6597 (EXR writer, PTR-OUT-001). Verify items
filed: #6605 (V9, closed in rev 15), #6606 (V12), #7786 (V16). The radiance cache that
L4's exit waits on is tracked by the
[Radiance Cache and GI Coverage PRD](radiance-cache-gi-coverage.md)
(#7069). Statements about
how an original engine, a published technique or an external tool behaves
cite external sources (UESP and the Creation Kit wikis, the cited papers
and vendor documentation); a claim that could not be verified is marked
**Phase 0: verify** instead of being stated as fact.

**Scope**: M-LIGHT ([ROADMAP Tier 8](../../ROADMAP.md#tier-8--visual-fidelity-stretch-post-tier-4-horizon))
closes the gap between "lit correctly" and "lit as well as the data allows"
for the four lighting terms the row names: soft shadow penumbrae, contact
shadows, image-based lighting from the sky, and multi-bounce diffuse GI. It
promises two different things, and keeps them apart. On the self-contained
Cornell scene, each term is *measured* against a converged external
reference and held within an owner-decided bias budget by a runnable gate.
On game content, the same terms are held by content gates against each
phase's declared changes (§5.8) and by probes; no game scene is compared to a reference unless Q9 takes
its alternative. Most of the row's mechanisms already ship (§3.2); this PRD
spends its requirements on the measured gap. It also covers one material
translation (RLT-G-007): a legacy Fallout 3 / New Vegas specular mask sets
per-texel roughness and metalness (RLT-IBL-012…020). That is not one of the
four terms and has no reference gate (§3.3). Out of scope: both
path-tracing modes (M51, [path-tracing-reference-mode.md](path-tracing-reference-mode.md)),
any denoiser replacement (M54), volumetric light shafts (M55), skin and
hair (M56 / M57), distant-LOD geometry (M35,
[distant-lod-completion.md](distant-lod-completion.md)), sun shadows on
receivers past the shadow fade (RLT-NG-008), and per-pixel parity with the
original games' look ([anti-scope](../../ROADMAP.md#what-we-are-not-doing-anti-scope)).

**Related**: this document states the *promise*; the designs below own the
*how*. Every mechanism and tool promised here has exactly one owner in this
table, or Phase 0 writes the missing design.

| Mechanism or tool | Owner |
|---|---|
| Units, emitters, visibility layers, adaptive ray budget | [Physical Lighting Backbone](../engine/physical-lighting-backbone.md) |
| ReSTIR-DI, shadow-ratio EMA, TAA clamp, RT seed trade-offs; the far-field screen-space sun term (RLT-CON-004) | [Shadow Pipeline Trade-offs](../engine/shadow-pipeline-tradeoffs.md) |
| Cornell L0–L5 oracle, RT debug views, ray probe; the two component views this PRD adds (RLT-SHD-009, RLT-GI-009) | [RT Lighting & Material Recovery](../engine/rt-lighting-material-recovery.md) |
| Convergence captures, A/B workflow, real-content probe | [Renderer Evaluation](../engine/renderer-evaluation.md) |
| Sky cubemap bake, GGX prefilter, SH irradiance, interior portal lane | [SKYAL](../engine/skyal.md) |
| XCLL / DALC ambient, interior directional key | [Cell Lighting](../engine/lighting-from-cells.md) |
| Ground-cover ray-tracing boundary | [EXAL Ground Cover](../engine/exal-groundcover.md#5-ray-tracing-boundary) |
| SVGF, G-buffer, pass order | [Vulkan Renderer](../engine/renderer.md) |
| External reference renderer (M51 §10 Q5), the Cornell exporter (PTR-VAL-004), the EXR writer (PTR-OUT-001), the PT-mode use of the hash-grid radiance cache (PTR-RT-002) | [Path Tracing Reference Mode PRD](path-tracing-reference-mode.md) alone. What this PRD needs the exporter to do beyond PTR-VAL-004 is filed as change requests against M51 (§5.9, `RLT-EXP`), accepted in M51 revision 4; the rung subsection is [§2 of path-tracing.md](../engine/path-tracing.md#2-reference-lighting-rung-subsection), written early with its exporter section (rev 10); M51's Phase 0 writes the rest of that design |
| The realtime hash-grid radiance cache, and traced GI on every surface in view at any distance (rev 38; RLT-GI-008 and RLT-GI-012 point here) | [Radiance Cache and GI Coverage PRD](radiance-cache-gi-coverage.md) |
| Component-decomposition contract, calibration, rung content policy | This PRD, §3.4 and RLT-REF-008…014 |
| Penumbra-aware shadow filtering | [Penumbra-Aware Shadow Filter](../engine/penumbra-aware-shadow-filter.md) (RLT-SHD-003; written in Phase 0, rev 10) |
| Legacy specular mask → per-texel roughness and metalness (RLT-IBL-012…020) | [Material Abstraction § Legacy specular-mask maps](../engine/material-abstraction.md#legacy-specular-mask-maps) |

Normative terms **MUST**, **SHOULD** and **MAY** have their RFC 2119
meanings, as in the related designs. Requirement IDs use the `RLT-` prefix.

---

## 1. Product thesis

ByroRedux is RT-first ([keep list](../../ROADMAP.md#the-keep-list--what-not-to-change-despite-temptation)):
every light is ray-traced for visibility, the sky is baked and prefiltered,
and diffuse light is gathered along a bounded material-aware path. That
pipeline is "lit correctly" — the Cornell oracle proves which light entered,
which ray was fired and what it hit
([R4](../engine/rt-lighting-material-recovery.md#r4---build-the-cornell-l0-l5-oracle)).
It is not yet "lit as well as the data allows": nothing measures how far a
penumbra, a contact edge, a sky reflection or a bounce is from what a
converged renderer would produce for the same scene, so every tuning since
has been judged by eye. The people this serves are the ones tuning the
renderer, who today have no number to tune against, and the players of
every loaded title, who see the result.

The owner's framing is to benchmark against modern references, not against
the legacy look. Beating the original games' shadow maps (§6 row 1) lands at
"not bad"; the reference this PRD names is a **converged, unbiased render of
the same scene** (§3.4), and the modern real-time techniques it names
(the ratio estimator of Heitz, Hill and McGuire, "Combining Analytic
Direct Illumination and Stochastic Shadows", I3D 2018,
[doi:10.1145/3190834.3190852](https://doi.org/10.1145/3190834.3190852),
cited below as Heitz et al. 2018; NVIDIA's SIGMA shadow denoiser as
publicly described, Fernando's percentage-closer soft shadows, Bend
Studio's screen-space shadows, Karis's split-sum IBL) are the yardsticks
for *how* to approach it, not looks to copy.

The engine will not chase a game's authored look per pixel, will not add
shadow maps, PCF or cascades back as a fallback, will not trade the
adaptive ray budget's frame-time guarantee for fidelity, and will not claim
reference quality for a scene no reference was rendered of. The corollary
that shapes every requirement below: **a lighting term is "reference
quality" only when a named gate measures its distance from the converged
reference, on a quantity both sides define identically, and that distance
is within a budget the owner set** — a mechanism that ships without such a
gate is listed in §3 as shipped-unmeasured, never as done.

---

## 2. Terminology

| Term | Meaning |
|---|---|
| **Term** | One of the four lighting quantities M-LIGHT gates: L1 penumbra, L2 contact, L3 sky IBL, L4 multi-bounce GI (§3.1). Each has exactly one gate. |
| **Mechanism** | An engine component that produces part of a term (§3.2). Mechanisms have no state of their own and are never gated alone. |
| **Converged reference** | An image of a rung rendered by the external renderer (M51 §10 Q5) to negligible noise, from the exporter's scene (RLT-REF-001) with the mapped BSDFs (RLT-REF-008), and with every emitter's intensity scaled at export by its expected factor (RLT-REF-010). No factor is applied to the image. |
| **Raster mode** | The shipped hybrid renderer: rasterised primary visibility, ray-query shadows, reflections and GI ([renderer.md](../engine/renderer.md)). The mode this PRD measures. |
| **Progressive reference** / **interactive PT mode** | M51's two path-tracing modes, as [path-tracing-reference-mode.md §2](path-tracing-reference-mode.md#2-terminology) defines them. Neither exists at HEAD. "PT mode" in the ROADMAP row means the interactive one. |
| **Hash-grid radiance cache** | The world-space radiance cache that terminates the bounded path. Since rev 38 it is specified and built by the [Radiance Cache and GI Coverage PRD](radiance-cache-gi-coverage.md); M51's PT modes consume the same cache (PTR-RT-002, [path-tracing-reference-mode.md §2](path-tracing-reference-mode.md#2-terminology)). The ROADMAP rows' "SHARC" names this component whatever its provenance. |
| **Rung** | A Cornell scene variant built for one measurement, in the sense of the L0–L5 oracle ([R4](../engine/rt-lighting-material-recovery.md#r4---build-the-cornell-l0-l5-oracle)). A **reference rung** is one that has a converged reference and obeys RLT-REF-009. |
| **Component view** | An engine debug view used as one side of a metric; §3.4 states what it contains and the reference recipe that produces the same quantity. |
| **Linear capture** | A raster-mode image of scene-linear radiance taken at composite's HDR output, before bloom, exposure, grading and tone mapping, averaged over a stated number of consecutive frames and written by the EXR writer (RLT-REF-007), as opposed to the 8-bit PNG of the presented swapchain that `screenshot` writes. |
| **Expected factor** / **calibration ratio** | *k*<sub>exp</sub> is the scale between the reference's radiance units and the engine's scene-linear units, derived on paper from the backbone's unit chain (emitter radiant intensity, world units per metre) and the exporter's unit conversion, one value per emitter kind (point, sun, environment). The exporter scales each emitter's intensity by it. The calibration ratio *c* is engine ÷ reference over a calibration rung exported that way (RLT-REF-010), and must be 1 within the combined floor. It is a check, never a fit: *c* ≠ 1 is a bug report against the unit chain or the exporter. No factor is ever applied to a rendered image. |
| **Noise floor** | A metric's value between two captures of the same side that differ only in sampling seed (RLT-REF-006, RLT-REF-013). The lower bound of any threshold, never the threshold itself. |
| **Combined floor** | The floor of a comparison between two sides: the root-sum-square of the two sides' floors, since the two sides' sampling noise is independent. Every "combined noise floor" in this PRD means this. |
| **Representation floor** | The deterministic storage error of an engine capture, which no seed pair can see because it is identical under every seed: the capture targets are RGBA16F, whose one ULP is at most 2<sup>−10</sup> of the value, and composite reads indirect light and albedo from B10G11R11 images. A ratio check allows 2<sup>−10</sup> on top of its combined floor; the engine closure models the B10G11R11 storage in its prediction and reports what it costs `final` (rev 11). |
| **Frozen floor** | A gate's combined floor as measured at the entry of the phase that improves its term (§9, phase entry), or at its first run for a gate no phase improves, and written into the threshold table. Later runs re-measure the floor and report it beside the frozen one; they replace it only under RLT-REF-006's re-freeze rule. |
| **Floor drift margin** | How far a re-measured floor may rise above its frozen floor before the gate fails, set per term with its bias budget (Q6). |
| **Bias budget** | The error a term may carry above its frozen floor, decided per term by the owner (Q6). Raster mode is biased by design (bounded path, luminance clamp, W clamp, SSAO, SVGF), so the budget is a product decision, not a measurement. |
| **Threshold** | A term's frozen floor plus its bias budget. A gate passes when its metric is within the threshold and its re-measured floor is within the drift margin. |
| **Self-consistency gate** | A gate that compares the engine with itself (two engine captures, an engine A/B, an isolated GPU unit test) rather than with the converged reference. Alone it earns state S1+, never S2. |
| **Visibility** | Per pixel of a direct view, direct radiance ÷ unshadowed direct radiance, in [0, 1]. Engine side: the filtered direct view (RLT-SHD-009) divided by the same view captured with `DBG_DISABLE_DIRECT_SHADOWS` (`0x8000000`, `crates/renderer/src/shader_constants_data.rs`). Reference side: the direct recipe divided by the direct recipe with the rung's casters removed. Pixels whose unshadowed direct is below the rung's stated minimum are excluded and counted in the manifest. An A5 band that loses more than 1 % of its pixels this way, on either side, fails the gate. |
| **Visibility error** | Per pixel, \|*V*<sub>raster</sub> − *V*<sub>ref</sub>\| over a region, reported as its mean and its 95th percentile. The metric for every direct-view region that is partly or fully shadowed (filter bands, contact bands), where a ratio to the reference luminance is undefined. |
| **Temporal error** | The relative RMSE, over a region, between an engine linear capture and the engine's parked, converged capture at the same pose and the same blocker position, normalised by the region's mean parked luminance. The gated quantity is the **excess**: the moving run's temporal error minus that of a control *held* at the same pose from frame 0 (`--bench-camera-hold-at`) and sampled at the same frame age, worst across the paired sampling seeds. The view is per gate: A3 reads `direct_only` (owner decision 2026-11-16, RLT-SHD-002); A14 and the γ comparison read `final`. A self-consistency metric: the held control has the same accumulator age and the same bias, so the excess isolates what motion adds — ghosting, lag and boiling (revs 30, 32–35). |
| **Shadow ratio** | The per-pixel ratio Σrad·V ÷ Σrad the direct term is shaded by (Heitz et al. 2018), stored in the ReSTIR reservoir as `accum` ([trade-offs §3](../engine/shadow-pipeline-tradeoffs.md#3-restir-di-replaced-the-transient-m--8-estimator)). |
| **Shadow filter** | `shadow_filter.comp`: the edge-aware spatial filter over the shadow ratio. It writes a correction U·(filtered − raw) that `composite.frag` adds to the direct attachment. |
| **Profile line** | A world-space segment on a receiver, perpendicular to a shadow edge, fixed in the rung's code and recorded in the manifest. |
| **Penumbra width** | The world-space distance along a profile line between the 10 % and 90 % points of a smooth step fitted to the visibility (§2) profile (RLT-SHD-001). Visibility rather than luminance, so the unshadowed light's falloff with distance and incidence angle along the line cannot move the two points. |
| **Contact band** | The receiver strip that borders the line where one caster touches the receiver, defined per caster and fixed in the rung's code. For an upright caster its width is no more than one tenth of *that caster's* height above the receiver, so the band measures contact, not penumbra. For a caster lying flat (the plank, RLT-CON-006) the band is a fixed world-space width stated in the rung's code, independent of the caster's height, and the plank's thickness is no more than that width. |
| **Sky probe** | SKYAL's baked sky cubemap (`sky_cube.comp`), its GGX mip chain (`sky_prefilter.comp`) and its nine SH coefficients (`sky_irradiance.comp`). |
| **Bounded path** | The GI walk in `triangle.frag`: up to `MAX_PATH_SEGMENTS` segments, `MAX_SHADED_HITS` light-evaluated vertices, `MAX_DIFFUSE_BOUNCES` diffuse events. |
| **Energy deficit** | 1 − (indirect luminance in raster mode ÷ indirect luminance in the converged reference), over a named region. Positive means raster mode is darker; negative means it is brighter. |
| **Relative error distribution** | Per pixel, \|raster − reference\| ÷ *L*<sub>region</sub> over a region, where *L*<sub>region</sub> is a fixed normaliser of the region: for the direct-light terms (L1, L2), the region's mean reference direct luminance with every caster removed (its unoccluded luminance); for L3 and L4, the region's mean reference value of the same component (sky specular, sky diffuse or indirect), because removing casters would change the whole indirect field. It is reported as its mean and its 95th percentile, so a light leak and an underestimate cannot cancel in one ratio and a dark pixel cannot make the ratio explode. No metric in this PRD divides by a per-pixel reference value. |
| **Ray quality tier** | The adaptive budget tier 0–3 (`AdaptiveRayBudget`, [backbone §6](../engine/physical-lighting-backbone.md#runtime-contract)); pinned in tests with `--rt-test-ray-quality-tier`. |
| **Settled tier** | The most frequent tier of a scene over a fixed window of frames that follows a fixed warm-up on the reference GPU, both lengths stated in the RLT-PERF-005 harness and recorded in the manifest. The share of window frames spent at any other tier is published with it as the scene's tier oscillation. |
| **Reference GPU** | The RTX 4070 Ti that the ROADMAP bench table is measured on ([How to run a bench](../../ROADMAP.md#how-to-run-a-bench)); replaced only by the RLT-OPS-003 procedure. |
| **Material class** | The pair (translation route, conductor or dielectric) that `byroredux/src/material_translate.rs` assigns a material: the route is the source signal the translate step read (BGSM-authored smoothness, legacy glossiness and specular, the keyword-classified legacy fallback, and any further route the Phase 1b dump finds), and the conductor side is metalness > 0.3, the cut T9 uses. The route list is closed after the Phase 1b dump with a revision row; a route found later is added only through another. Closed in rev 12: `bgsm`, `legacy_keyword`, `legacy_env_map`, `legacy_gloss_map`, `legacy_no_signal` (`--material-dump`, `PbrRoute`). Rev 58 adds one route, `legacy_mask_map` (RLT-IBL-012): a material that would be `legacy_no_signal` but carries a specular mask. |
| **Specular mask** | The per-texel authored "where is it shiny" value of a legacy material when it lives in the alpha of the normal map: the shader's `NORMAL_ALPHA_SPEC_BIT` role, set when a lit surface has no dedicated gloss map and no environment mask but its normal carries alpha. It scales the light-loop highlight and, with no environment mask authored, the environment-reflection term (`normalAlphaSpecMask` in `triangle.frag`). On Fallout 3 and Fallout: New Vegas it also sets per-texel roughness and metalness for the materials RLT-IBL-012 covers (`byroredux/src/legacy_mask.rs`; checked at HEAD on 2026-12-07). That a normal map's alpha is its specular map is documented for Oblivion (CS wiki [Glossary](https://cs.uesp.net/wiki/Glossary), "Alpha Channel"; local dump `cs-uesp-wiki/(main)/Glossary.wiki`). For Fallout 3 and Fallout: New Vegas, xEdit's FNV definition lists the texture set's slots as "Textures (RGB/A)" and names `TX01` "Normal Map / Specular", with `DNAM` bit 0 "No Specular Map"; its FO3 definition reads `DNAM` as one boolean, "No Specular" ([TES5Edit `wbDefinitionsFNV.pas` and `wbDefinitionsFO3.pas`, record TXST](https://github.com/TES5Edit/TES5Edit/tree/dev-4.1.6/Core)). The GECK wiki names the same slot "Normal/Gloss" and the flag "Has specular map" ([TextureSet](https://geckwiki.com/index.php?title=TextureSet), local dump `geck-uesp-wiki/(main)/TextureSet.wiki`). So on those titles too the normal map's alpha is where the specular map lives. How the shader uses it is **Phase 0: verify** (V16, #7786), narrowed in rev 75 to two questions: whether the FO3 / FNV shaders scale specular strength by it, as Oblivion's do, and what a texture set (TXST) with the no-specular flag set draws. The engine parses the TXST `DNAM` flags (`crates/plugin/src/esm/cell/support.rs`) and reads only the model-space-normals bit (`byroredux/src/cell_loader/refr.rs`; checked at HEAD on 2026-12-09). A shader-level source or a GECK page stating either settles it. A dedicated gloss map is a different route (`legacy_gloss_map`) and is not a specular mask here. |
| **Benchmark scenes** | The scenes of the ROADMAP bench table: the Cornell box, FNV Prospector Saloon, Skyrim SE WhiterunBanneredMare, FO4 MedTekResearch01 and FO4 Dugout Inn ([How to run a bench](../../ROADMAP.md#how-to-run-a-bench)). |

---

## 3. Core model

Each of the four terms has one **state**, from a closed set:

| State | Meaning | Reported as |
|---|---|---|
| **S0** | Absent: the term is not computed | "absent" |
| **S1** | Shipped, unmeasured: computed, no gate | "shipped, unmeasured" |
| **S1+** | Self-consistent: computed, and only a self-consistency gate holds it | "self-gated: <gate>" |
| **S2** | Measured: every reference gate of the term reports its distance from the converged reference on a §3.4 quantity, with its floor | "measured: <metric> = <value> (floor <value>)" |
| **S3** | Reference quality: every gate of the term — its reference gates and its temporal self-consistency gates — is within its threshold (frozen floor + Q6 budget) at the tier Q7 decides, on the reference GPU | "reference: <metric> within <threshold>" |

M-LIGHT is complete when all four terms of §3.1 are S3 on the Cornell
reference rungs, the content gate A11 (RLT-CNT-001) passes on every Wave 1
title and on every Wave 2 title for which an install is available, and
every phase stayed within its cost ceiling and the milestone within its
total (RLT-PERF-004, RLT-PERF-006). Two cases change the rule. A term the
owner declares done at its phase entry (Q6) is S3 from then on and its phase drops
it. If Q5 takes Alternative B, L4 completes at S2: its deficit published
and frozen as the raster-mode promise, with no S3 claim. The mechanisms of
§3.2 carry no state; rows that no gate here covers are listed in §3.3 with
their owner.

### 3.1 The four gated terms

| # | Term | Gate |
|---|---|---|
| L1 | Soft penumbra | A2 (width) and A4 (filter bands) against the reference; A3 (camera motion) and A14 (moving blocker) as temporal self-consistency gates |
| L2 | Contact shadow | A5 |
| L3 | Sky IBL, diffuse and specular, exteriors | A6, A17 |
| L4 | Multi-bounce diffuse GI | A7, A8 |

Each term's state lives in the Lighting fidelity table (§8), updated by hand
from each phase's checked-in manifest (RLT-REF-004), in
[ROADMAP § Lighting fidelity](../../ROADMAP.md#lighting-fidelity-m-light-prd), which
replaced this section's hand-written state column from the Phase 1b exit, as rev 3 set
out. Revision 50's §3.1 holds the state at HEAD on 2026-11-01.

### 3.2 Mechanism inventory (not gated)

The inventory is the code each term is built from, as read at HEAD on
2026-11-01. It is a dated snapshot for the reviewer and the Phase 1 issues,
not a status: it is not updated after approval, and the tracking issues
cite the code they change. Requirements refer to these rows by number
instead of restating them.

| # | Mechanism | Term | Today |
|---|---|---|---|
| T1 | Disk-jittered shadow rays: sun cone from `skyTint.w`, local lights from `GpuLight.params.y` (floor 1.0 unit) | L1 | `triangle.frag` ReSTIR finalize; sun radius `SUN_ANGULAR_RADIUS = 0.020` rad in `byroredux/src/env_translate/sky_weather.rs` |
| T2 | ReSTIR-DI reservoirs + shadow-ratio EMA (Heitz et al. 2018), one ratio per cluster (#5020) | L1 | Gated parked only, by the self-consistency test `cornell_parked_penumbra_converges_at_one_shadow_ray` (`byroredux/tests/cornell_rt_oracle.rs`, A1) |
| T3 | `shadow_filter.comp`: 5×5 B3 à-trous over the shadow ratio, 2 iterations (strides 1, 2), normal / distance / ratio edge stops, mesh-ID ownership test (#6249); its correction is added in `composite.frag`, which returns the raw main-pass value for every non-final debug view, so `direct_only` never shows it | L1 | `crates/renderer/src/vulkan/shadow_filter.rs` (`ITERATIONS = 2`); on by default (`shadow_filter_enabled: true`, `context/init.rs`); `r.shadowfilter on\|off`; `rawDebug` early return in `composite.frag`; GPU bracket `shadow_filter` inside `svgf` |
| T4 | 1 / 2 / 4 / 8 direct shadow samples at tiers 0–3 | L1 | `settings_for_tier`, `crates/renderer/src/vulkan/scene_buffer/ray_budget.rs` |
| T5 | Every opaque TLAS caster is traced from the representable-float origin offset with `tMin = 0`; SSAO never darkens the direct term, but it does multiply traced indirect (T12) | L2 | [R3](../engine/rt-lighting-material-recovery.md#execution-status) |
| T6 | Direct shadows fade from 8 000 to 12 000 world units; beyond, receivers keep their unshadowed direct light (#2554). Distant-LOD blocks whose bound is within `LOD_SHADOW_CASTER_DISTANCE` (= `SHADOW_FADE_END + DIRECTIONAL_SHADOW_TRACE_DISTANCE`) enter the TLAS as casters; farther ones are excluded | — (§3.3) | `SHADOW_FADE_START` / `SHADOW_FADE_END`, `crates/renderer/src/shader_constants_data.rs`; `LOD_SHADOW_CASTER_DISTANCE`, `crates/renderer/src/shader_constants.rs`; `tlas_exclusion` (`DistantLodBlock`), `byroredux/src/render/static_meshes.rs` |
| T7 | Exterior sky cube baked **every frame** (128² faces, 8 mips), GGX-prefiltered with 256 Hammersley samples, projected to 9 SH coefficients; scene set 1 bindings 20 / 21, gated on `exteriorSkyTint.w`. The bake evaluates `sky_radiance` (`include/sky.glsl`), which adds the sun disc and its glow, so both reach the prefiltered mips and the SH9 | L3 | [SKYAL §2.2](../engine/skyal.md#22-sky-cubemap--landed); `sky_cube.comp`; `SKY_CUBE_FACE_SIZE`, `crates/renderer/src/vulkan/sky_cube.rs` |
| T8 | SH9 sky irradiance replaces authored ambient on exteriors, cross-faded with the traced share (`tracedDiffuseWeight`) | L3 | `exteriorSkyDiffuseOr`, `include/bindings.glsl`; consumer in `triangle.frag` `main()` |
| T9 | Prefiltered sky on reflection-ray misses and the RT-off fallback, **only** for conductors (`metalness > 0.3`), materials with an authored cube, or Skyrim shader type 1 (EnvironmentMap, `materialKind == 1u`), never for eyes or glass, **only** below `roughness < 0.6`, scaled by a `(1.0 - roughness)` heuristic | L3 | `needsEnvironmentReflection` and `Lo += envColor * F * (1.0 - roughness)` in `triangle.frag`; the split-sum `envBRDFApprox` in `include/pbr.glsl` is used only for multi-scatter compensation |
| T10 | No interior probe; escaped GI rays and the untraced share read the authored DALC cube or XCLL ambient | — (report only, RLT-IBL-006) | `pathEnvironmentRadiance`, `include/lighting.glsl` (gated on `jitter.w`) |
| T11 | Bounded path with `MAX_DIFFUSE_BOUNCES = 2`; light evaluated at up to 2 vertices (tiers 2–3), 1 (tier 1), none (tier 0); per-sample luminance clamp `GI_SAMPLE_LUMINANCE_CLAMP = 1.0`; distance fade 4 000–6 000 units. The ROADMAP row's "currently 1 in raster mode" is stale | L4 | `triangle.frag` GI loop; tiers in `settings_for_tier` |
| T12 | Traced indirect is multiplied by SSAO (`combinedAO`) in all three ambient branches; interiors add authored ambient on top of traced indirect | L4 | `indirectLight` assembly in `triangle.frag` `main()` |
| T13 | SVGF temporal + à-trous over indirect | — (§3.3) | [renderer.md § SVGF](../engine/renderer.md#svgf-temporal-denoiser) |
| T14 | ≥ 2 bounces in PT mode | — (§3.3) | No PT mode at HEAD |

### 3.3 Not gated here

| Row | Why not here | Owner |
|---|---|---|
| T6 shadow reach | A far-field question, not one of the four terms | Recorded as unowned in RLT-NG-008; decided in Q4 and raised with the M35 PRD's review |
| T13 SVGF | The denoiser is M54's (RLT-NG-004); every L4 gate measures the pre-SVGF signal (§3.4) | [neural-denoiser.md](neural-denoiser.md) |
| T14 PT-mode bounces | A PT-mode property | M51, PTR-RT-007, checked by its A10 (RLT-NG-003) |
| Legacy specular-mask derivation (RLT-IBL-012…020) | Not one of the four terms: it translates material data, and no game scene has a reference (RLT-NG-009). Held by unit tests, A9's route counts and the A20 report | This PRD (RLT-G-007); [design](../engine/material-abstraction.md#legacy-specular-mask-maps) |

### 3.4 Component decomposition contract

A metric compares one quantity on both sides or it measures nothing. The
external renderer produces total radiance unless told otherwise, and the
engine's debug views each mix several terms, so this table fixes, per
view, what the engine side contains, what a reference rung removes so that
the view holds one quantity, and the reference recipe that produces the
same quantity. The "Engine side" column is read at HEAD on 2026-12-05 from
`triangle.frag` (`directLight` and `indirectLight` assembly, the
`viewDirectOnly` / `viewIndirectOnly` branches) and `composite.frag` (the
`rawDebug` early return). Renderer-specific parameter names for each recipe
live in the rung subsection of the exporter design (Related table).

| View | Engine side | Rung conditions that leave one quantity | Reference recipe |
|---|---|---|---|
| `direct_only` | `Lo`: each light's diffuse and specular × raw shadow ratio; environment specular (below roughness 0.6, an RT reflection ray for metals and authored environments, with the sky probe on an exterior miss; on exteriors, the prefiltered sky probe for every other material except eyes, glass and the Lambertian reference); eye environment; the glass rim term; plus emissive. Not the shadow filter's correction (T3). Not multiplied by anything downstream | RLT-REF-009 (no emissive, glass or eye materials); interior rungs use only dielectrics without an authored cube, so no environment term is added | Paths with exactly one scattering vertex, lit by the rung's emitters only, no environment |
| Filtered direct (new, RLT-SHD-009) | `direct_only` plus the shadow filter's correction | As `direct_only` | As `direct_only` |
| Visibility (§2) | Filtered direct ÷ filtered direct with `DBG_DISABLE_DIRECT_SHADOWS` | As `direct_only` | Direct recipe ÷ direct recipe with the rung's casters removed |
| `indirect_only` | The single-frame, pre-SVGF `indirectLight`, **not** multiplied by the local albedo: exteriors SH9 sky × (1 − traced weight) × AO + traced; DALC cells cube × AO + traced; other cells ambient × max(AO, 0.3) + traced. Not diffuse-only at HEAD: the GI walk shades hits with a dielectric GGX lobe and samples it on ≥ 5 % of bounces (V11), so L4 rungs switch it off (RLT-GI-010) | Authored ambient zero and no DALC (RLT-REF-009); every material of an L4 rung purely Lambertian — `specular_strength` 0 (`GpuMaterial` offset 28, `crates/renderer/src/vulkan/material.rs`) and metalness 0 on the engine side (RLT-GI-010); averaged over the linear capture's frame count; multiplied by the exporter's albedo for the region's object (every L4 region is one flat-albedo object) | Reference total − reference direct, both at the same sample count, with every L4 material mapped to the renderer's plain diffuse BSDF, so the reference's indirect carries no specular scattering either |
| Traced share (new, RLT-GI-009) | The traced share as it enters `indirectLight`, including whatever multiplies it | As `indirect_only` | As `indirect_only` on interior rungs, where traced share and indirect coincide |
| Sky specular | `direct_only` on the sky-only rung: environment specular alone | The probe alone, with no floor, wall or other probe on either side (RLT-REF-021); the directional light zeroed and the sky dome unchanged (RLT-REF-019); diffuse albedo zero | Environment-only render of that one probe with the specular part of the mapped BSDF (RLT-REF-008), against the RLT-REF-012 environment |
| Sky diffuse | `indirect_only` × albedo on the sky-only rung | As sky specular, with one Lambertian probe alone | Environment-only render of that one Lambertian probe |
| `final` | Direct + filter correction + SVGF'd indirect × albedo + composite terms | Closure rung (RLT-REF-011): SVGF bypassed (RLT-REF-018), no temporal reconstruction or jitter (RLT-REF-020), fog out of range, no volumetric media, no caustic casters | Reference total |

---

## 4. Goals and non-goals

### 4.1 Goals

- **RLT-G-001 — Penumbrae match the reference, and stay stable in
  motion.** Parked penumbra width and the filter bands are within the L1
  threshold of the reference on the Cornell reference rungs; during and
  after a camera pan and under a moving blocker, the temporal error's
  excess over an age-matched held control (§2) is within its L1
  threshold.
- **RLT-G-002 — Contact regions are grounded.** The contact band of every
  caster class — rigid block, thin plank, alpha-tested caster, skinned
  proxy mid-animation, and a normal-mapped receiver — is within the L2
  threshold.
- **RLT-G-003 — Sky lighting is energy-correct.** Diffuse and specular sky
  IBL on the `--cornell-sun` probes are within the L3 threshold, for
  dielectrics and conductors, at the five roughness values of the L5
  sweep, with the sun counted once.
- **RLT-G-004 — The GI energy deficit is known and bounded.** The Cornell
  indirect energy deficit and its relative error distribution are
  published at each ray quality tier and, at the tier Q7 decides, are
  within the L4 threshold.
- **RLT-G-005 — No quality without a gate.** Every term is S3, every gate
  runs where and when RLT-OPS-001 says, and every number has a published
  noise floor.
- **RLT-G-006 — The content promise is stated as what it is.** Game titles
  are held by declared-change content gates (RLT-CNT) and probes, and
  ROADMAP never describes
  a game title as "reference quality" unless Q9 adds a content reference.
- **RLT-G-007 — Authored shine reaches the surface.** On Fallout 3 and
  Fallout: New Vegas, where a material gives no roughness or metalness
  signal but carries a specular mask, the mask shapes both per texel
  without making the surface a conductor (RLT-IBL-012…020). This is a
  translation promise, not a reference-quality claim.

### 4.2 Non-goals

- **RLT-NG-001.** Per-pixel parity with Bethesda's look — ROADMAP
  [anti-scope](../../ROADMAP.md#what-we-are-not-doing-anti-scope).
- **RLT-NG-002.** Shadow maps, PCF or cascades, as primary or fallback path:
  the ROADMAP row excludes them, and RT-first is on the keep list.
- **RLT-NG-003.** Both PT modes and the PT-mode bounce count (T14): M51
  owns them, the bounce count as PTR-RT-007. This PRD consumes from M51 the
  exporter and the EXR writer (its Phase 1 issues) and a second reference
  (RLT-REF-005). The radiance cache Q5 adopts comes from the
  [Radiance Cache and GI Coverage PRD](radiance-cache-gi-coverage.md)
  (rev 38), under RLT-GI-008's allocation contract.
- **RLT-NG-004.** Replacing or gating SVGF (T13): M54 (neural denoiser)
  owns the indirect spatial filter.
- **RLT-NG-005.** Traced shadows from ground-cover blades: decided
  receive-only, with an analytic shadow owed back
  ([exal-groundcover §5](../engine/exal-groundcover.md#5-ray-tracing-boundary)).
- **RLT-NG-006.** Re-filing the main-pass cost of glass-transmitting
  shadows plus the second diffuse bounce: accepted as a quality decision
  (#2161, ROADMAP [Known Issues](../../ROADMAP.md#performance-and-measurement)).
- **RLT-NG-007.** Emissive materials as sampled light sources (next-event
  estimation on emissive triangles). Content lights rooms through LIGH
  records the backbone translates to `Emitter`s; emissive surfaces reach
  other surfaces through the bounded path. Recorded as a known weak spot in
  `cornell.rs` (`ceiling_light_panel`); M51's progressive reference samples
  emissive triangles (its Phase 1), the realtime path does not, and this
  PRD does not change that. Reference rungs therefore carry no emissive
  surface (RLT-REF-009), so no gate absorbs this known bias.
- **RLT-NG-008.** Sun shadows on receivers past `SHADOW_FADE_END`, and what
  is drawn beyond the loaded grid. M35 owns the distant geometry
  ([distant-lod-completion.md](distant-lod-completion.md)); that PRD makes
  no shadow promise, so far-field shadowing was owned by **neither** PRD
  until Q4. Q4 took Alternative A: on-screen sun shadow beyond the fade
  is RLT-CON-004's screen-space term (Phase 3); traced sun shadows past
  `SHADOW_FADE_END` and anything off-screen stay out of scope.
- **RLT-NG-009.** A converged reference of any game scene, unless Q9 takes
  its alternative. Game content is gated against declared changes
  (RLT-G-006, RLT-CNT).

---

## 5. Requirements by area

A sentence that begins "At HEAD on <date>" records the state when it was
written, not the current state. "Met in" sentences and the phase exits in §9
say what has closed since (rev 53).

### 5.1 Reference and measurement (`RLT-REF`)

- **RLT-REF-001.** Every reference rung of this PRD MUST be written by the
  exporter M51 owns (PTR-VAL-004): geometry, emitters, camera and
  per-object BSDF parameters (albedo, roughness, metalness) under the
  RLT-REF-008 mapping, which PTR-VAL-004's export of the `--cornell`
  entities already implies. Everything beyond that — skinned poses,
  normal-map and alpha textures, the sun-free environment, the sun as a
  distant emitter, export-time emitter scaling — is a change request
  against M51 (§5.9, RLT-EXP-001…006). This PRD owns the rung content; M51
  owns the tool. At HEAD on 2026-11-01 no exporter exists; the scene is
  authored only in `cornell.rs` and `cornell/builders.rs`, and
  PTR-VAL-004's text names only "the parity scene".
  Met: `byroredux/src/cornell/mitsuba_export.rs` (checked at HEAD on
  2026-12-05).
- **RLT-REF-002.** Every emitter in a reference rung MUST use an
  attenuation law the external renderer implements, and the engine side of
  the rung MUST use the same law. At HEAD on 2026-11-01 every Cornell
  `spawn_point_light` emitter is built by `LightSource::from_legacy_world_units`
  (`byroredux/src/cornell/builders.rs`), which selects
  `AttenuationModel::LegacySoftRange`, an engine compatibility curve, with a
  source radius of `clamp(range × 0.05, 1, 32)` world units
  (`Emitter::from_legacy_world_units`, `crates/core/src/lighting.rs`). The
  reference rungs MUST therefore spawn `Emitter::inverse_square_point`
  emitters (`AttenuationModel::InverseSquare`, same file) whose cull window
  (`LEGACY_LIGHT_CULL_RANGE_MULTIPLIER` × range) lies outside the box.
  The engine samples a disk of radius *r* facing the shading point, which
  subtends atan(*r*/*d*); a sphere-area emitter of the same radius subtends
  asin(*r*/*d*). Each rung MUST keep *r*/*d* ≤ 0.1 at every measured
  receiver point, where the two angular radii differ by about 0.5 %, and
  the manifest MUST record the largest *r*/*d* used. V1 closed in rev 8
  against Mitsuba 3.9.1's sources: its `point` emitter is inverse-square
  but a delta light with no radius (`src/emitters/point.cpp`), so a rung
  whose measurement depends on the source size (a penumbra) MUST export a
  `sphere` shape carrying an `area` emitter of radius *r* and radiance
  *I* ⁄ (π*r*²), which gives a facing receiver the irradiance *I* ⁄ *d*²
  and is sampled over the asin(*r*/*d*) cone (`src/shapes/sphere.cpp`); a
  rung that measures no penumbra MAY export the delta `point`. Its
  `directional` emitter is a delta light at 3.9.1; an `angle` parameter
  landed on master on 2026-09-21 (commit 67bcc328) in no release yet, so
  the sun of finite angular radius (RLT-EXP-004) is chosen at Phase 3's
  entry between a pinned build carrying that commit and an environment
  map with the disc painted in, and the manifest records which.
  Met: the reference rungs spawn `Emitter::inverse_square_point` emitters
  (`spawn_reference_emitter`; checked at HEAD on 2026-12-05).
- **RLT-REF-003.** Reference images MUST NOT be checked in when the
  reference renderer's licence forbids it; the exporter and a pinned
  renderer version MUST regenerate them locally. V2 closed in rev 8:
  Mitsuba 3's licence (BSD-3-Clause plus an "Enhancements" clause,
  identical at v3.9.1 and master) governs redistribution of the
  software and says nothing about rendered images, so it does not forbid
  checking references in; the cache rule (RLT-REF-015) still keeps them
  local, because they regenerate from the exporter in seconds.
- **RLT-REF-004.** A metric manifest (`manifest.tsv` from
  `scripts/renderer-eval.sh`, extended) MUST record, per case, each §8
  image metric with its frozen floor, its re-measured floor and its threshold,
  the git revision, the ray quality tier, the GPU and driver identity,
  *k*<sub>exp</sub> and the calibration ratio per emitter kind, the
  reference-cache key (RLT-REF-015), and the sampling seeds of both sides. At HEAD on 2026-11-01 the manifest
  records PNG hashes and the `bench:` summary only
  ([renderer-evaluation](../engine/renderer-evaluation.md#quick-start)).
  Met for the gate runner's `manifest.tsv` (`scripts/m-light/gates.py`;
  checked at HEAD on 2026-12-05).
- **RLT-REF-005.** Once M51 ships its progressive reference, its converged
  capture of each RLT reference rung SHOULD agree with the external
  reference within the two references' combined floor (§2); a
  disagreement MUST be filed against M51 or the exporter, not absorbed into
  a threshold. M51's own parity check on its parity scene is PTR-VAL-002;
  this ID covers the RLT rungs only.
- **RLT-REF-006.** Every §8 image metric MUST have a noise floor measured per
  rung on both sides — two engine captures with different sampling seeds
  (RLT-REF-013) and two differently-seeded reference renders — combined
  per §2. Each gate's combined floor MUST be measured and frozen into the
  threshold table at the entry of the phase that improves the gate's term
  (§9), together with the term's baseline and its Q6 bias budget; the
  threshold is the frozen floor plus the budget. Every later run MUST
  re-measure the floor and report it, and MUST fail the gate when the
  re-measured floor exceeds the frozen floor by more than the term's drift
  margin, so a change that makes the image noisier cannot loosen its own
  gate. When a phase intentionally changes a quantity that an
  already-frozen gate of another term reads (for example, a shadow change
  that moves the traced share an L4 gate reads), that phase MUST list the
  gate in its change declaration (RLT-CNT-002) and re-freeze the gate
  with a revision row. The baseline MAY move freely. The floor MAY rise by
  no more than the term's drift margin; a larger rise is a budget change
  and MUST carry a Q6 rationale, because the threshold is the frozen floor
  plus the budget and a higher re-frozen floor would otherwise loosen the
  gate. A term at S3 whose metric falls outside its threshold after the
  change drops to S2; a declaration cannot keep it at S3. A
  frozen floor, a threshold or a content-gate margin (RLT-CNT-001) MUST
  NOT change without a revision row in §12. At HEAD on 2026-11-01 the noise-floor practice exists for
  SKYAL captures ([SKYAL §4](../engine/skyal.md#4-harness)) and no lighting
  threshold exists.
  Since then the frozen floors and thresholds live in
  `docs/audits/MLIGHT_thresholds.tsv` (checked at HEAD on 2026-12-05).
- **RLT-REF-007.** Every §8 image metric MUST be computed on linear captures
  (§2), never on the presented PNG, and the capture's frame count MUST be
  recorded. The EXR file MUST be written by M51's EXR writer
  (PTR-OUT-001). At HEAD on 2026-11-01 the Cornell oracle and
  `scripts/check-render-anchor.sh` compare 8-bit PNGs of the presented,
  tone-mapped swapchain (`cornell_parked_penumbra_converges_at_one_shadow_ray`
  measures "8-bit luma"), and the `image` crate is built with `png` only,
  as M51 records under PTR-OUT-001.
  Met for the gate runner, which computes its metrics on EXR captures and
  records the frame count (checked at HEAD on 2026-12-05); the render-anchor
  script is RLT-IBL-009's.
- **RLT-REF-008.** Every material in a reference rung MUST map to a named
  BSDF of the external renderer through one mapping table, kept in the
  rung subsection of the exporter design, that states for each engine
  lobe (Lambertian diffuse, GGX specular with the engine's multi-scatter
  compensation, conductor Fresnel) the reference BSDF and parameter
  transform. The same table MUST state the normal-map convention both
  sides use: the tangent-space basis and how its tangent frame is built,
  the green-channel orientation, and the texel-to-normal decode, so the
  normal-mapped floor (RLT-CON-007) measures shadowing, not a convention
  mismatch. The table MUST also state, for each rough lobe, whether the
  reference BSDF models multiple scattering (V13). Where it does not,
  every rung that compares specular energy — the material-validation rung
  (RLT-REF-014) and the sky specular sweep (RLT-IBL-003) — MUST either run
  the engine with its compensation off (`DBG_DISABLE_MULTISCATTER`,
  `0x2000`, which at HEAD on 2026-11-02 gates the light loop's
  compensation in `include/lighting.glsl`; the split-sum environment term
  RLT-IBL-001 adds MUST honour the same bit), or record the expected
  difference per roughness and lobe in the table, so neither gate counts
  a modelling difference as error. V13 closed in rev 8: none of Mitsuba
  3's rough BSDFs (`roughconductor`, `roughdielectric`, `roughplastic`,
  `principled`) compensates for multiple scattering — each is the
  single-scattering D·G·F ⁄ 4 cos form with a separable Smith G — so every
  specular-energy comparison runs the engine with
  `DBG_DISABLE_MULTISCATTER`. The table MUST also record, per roughness,
  the difference the engine light loop's Smith *k* = (*r* + 1)² ⁄ 8 remap
  (`geometrySmith`, `include/pbr.glsl`) makes against Mitsuba's GGX, and
  the exporter MUST set `distribution="ggx"` (Mitsuba's default is
  Beckmann) with α = roughness². M51's per-probe mapping of the Cornell
  materials (its V4) is the starting point; this ID covers the materials
  of this PRD's rungs.
  Phase 1a validates the Lambertian row only, the one every Phase 1a rung
  uses; the specular rows are validated at Phase 4's entry, before the sky
  sweep consumes them, with their per-roughness expected difference
  measured on the material rung (rev 11).
- **RLT-REF-009.** A reference rung MUST NOT contain an emissive surface,
  a glass or eye material, authored ambient, a DALC cube, fog within the
  box, or a volumetric medium. At HEAD on 2026-11-01 the classic
  `--cornell` spawns `ceiling_light_panel` and `emissive_cube` and sets a
  flat ambient of 0.03 (`install_cornell_lighting`, `byroredux/src/cornell.rs`),
  and `--cornell-sun` keeps `emissive_cube`.
  Met: the reference rungs carry no ambient, directional, fog or emissive
  (`setup_reference_scene`; checked at HEAD on 2026-12-05).
- **RLT-REF-010.** *k*<sub>exp</sub> (§2) MUST be derived on paper for
  each emitter kind — point, sun, environment — from the backbone's unit
  chain and the exporter's unit conversion, and written into the rung
  subsection of the exporter design before any rung is rendered. The
  exporter MUST scale each emitter's intensity by its *k*<sub>exp</sub>
  (RLT-EXP-005). No factor is applied to a rendered image, so a scene that
  mixes point emitters, the sun and an environment is calibrated per
  emitter. One calibration rung per emitter kind then checks the chain, on
  an export scaled that way, and each MUST give a calibration ratio (§2)
  of 1 within the combined floor:
  - point: one inverse-square point emitter above a white Lambertian
    plane, nothing else, over the plane's centre region, with the ratio
    also constant across the plane (which checks the inverse-square and
    cosine laws);
  - sun: the `direct_only` view of a purely Lambertian plane
    (`specular_strength` 0 and metalness 0, as RLT-GI-010) with no
    authored cube under `--cornell-sun`, so the sky probe cannot
    contribute: no environment specular reaches a lobe-free material, and
    sky diffuse is not in `direct_only` (§3.4);
  - environment: one Lambertian probe on the probe-only sky rung
    (RLT-REF-021), on the sky diffuse view, lit by a uniform environment
    if V6 finds the engine can light a probe by one, and otherwise by a
    deliberately smooth, low-frequency sky with no sun disc and no glow
    on both sides, where the engine's nine-coefficient irradiance is
    accurate. At HEAD on 2026-11-02 zeroing the dome's sun
    (`dome.sun_dir.w`) removes the glow, the disc and the Rayleigh / Mie
    term and keeps the gradient (RLT-REF-019), but `--cornell-sun`'s
    procedural sky also carries a cloud deck (`cloud_coverage` 0.35 from
    `WeatherSkyState::default`), so the smooth sky MUST also zero the
    cloud coverage; V6 found the uniform sky reachable the same way. A ratio other than 1 on
    the full sky with its glow is L3 bias, measured by A6, not a unit
    error; a unit bug is filed only when the ratio is off on the smooth
    sky.
  Met: the `cal-point`, `cal-sun` and `cal-sky` rungs, gated by A15 (checked
  at HEAD on 2026-12-05).

  Each kind's rung is built in the phase that first uses the kind (§9).
  A ratio other than 1 beyond the floor MUST be filed as a bug against the
  unit chain or the exporter, and every absolute metric of that emitter
  kind stays unreported until it is fixed. At HEAD on 2026-11-01 the backbone defines emitters in
  scene-linear radiant intensity
  ([backbone §6](../engine/physical-lighting-backbone.md#runtime-contract))
  and nothing maps that scale to any external renderer.
- **RLT-REF-011.** A closure rung MUST show, on both sides, that the
  component views sum to the total: on the engine, with SVGF bypassed
  (RLT-REF-018) and no temporal reconstruction or jitter (RLT-REF-020), the linear
  `final` capture MUST equal filtered direct + `indirect_only` × albedo
  within the floor; on the reference, total MUST equal direct + indirect
  within its floor. The same rung with SVGF on MUST publish the energy
  SVGF adds or removes over each region, as a report handed to M54
  ([neural-denoiser.md](neural-denoiser.md)), never as part of closure.
- **RLT-REF-012.** The reference environment of every `--cornell-sun` rung
  MUST be the engine's sky radiance for that frame **without the sun
  disc**, evaluated directly from the analytic `sky_radiance`
  (`include/sky.glsl`) at a face resolution at least four times the
  engine's (`SKY_CUBE_FACE_SIZE`, 128², `crates/renderer/src/vulkan/sky_cube.rs`),
  never copied from the engine's baked cube, so the reference does not
  inherit the probe's discretisation and L3 can see a probe-resolution
  error. The resolution MUST be recorded in the manifest; the sun is a
  separate distant emitter (RLT-EXP-004). The sun's glow stays in the
  environment on both sides: it is sky radiance (`include/sky.glsl` treats
  it as clear-sky scattering). This export is change request RLT-EXP-003.
- **RLT-REF-013.** The engine's RT sampling MUST accept a seed offset, so
  two captures of one binary can differ only in sampling. At HEAD on
  2026-11-01 RT sampling is seeded by fragment coordinate and frame
  counter only (`include/math_common.glsl`), so two same-binary captures
  differ only by GPU nondeterminism and an engine-side noise floor cannot
  be measured. Met in Phase 1a: `--rt-test-seed-offset` (checked at HEAD on
  2026-12-05).
- **RLT-REF-014.** A material-validation rung MUST place one flat plane of
  each mapped material (RLT-REF-008) under a single inverse-square
  emitter, plus one plane carrying the RLT-CON-007 normal map, and each
  plane's direct-only radiance MUST match the reference within the floor
  at three or more view angles and, for the normal-mapped plane, three or
  more light azimuths. A white-furnace variant SHOULD be added if the
  engine can light a probe by a uniform environment. V6 closed in rev 8:
  it can, but only through new scene set-up code — with the zenith,
  horizon and lower colours equal, the sun intensity zero, the cloud
  coverage zero and no cloud texture layers, `sky_radiance` is constant
  and so are the baked cube, its mips and the SH9; it must be an exterior
  sky, since interiors get no sky probe, and no CLI flag or console
  command sets those inputs today.
  The normal-mapped plane failed at its third light azimuth (#7671) until
  2026-12-05. The fault was the harness's: the rung's normal map was
  uploaded as sRGB at amplitude 0.6. With a linear upload at 0.5 every A15
  row passes ([record](../audits/MLIGHT_a5_refreeze_2026-12-05.md)).
- **RLT-REF-015.** Reference images MUST be cached locally, keyed by a
  hash of the exporter's output for the rung, the reference renderer's
  version and the sample count, and MUST be re-rendered only when that key
  changes; an engine shader change MUST NOT invalidate the cache. At HEAD
  on 2026-11-01 nothing renders a reference, so no cache exists.
  Met: the gate runner's `ReferenceStore` (checked at HEAD on 2026-12-05).
- **RLT-REF-016.** Phase 1a MUST publish the wall-clock time of one full
  run of the reference gates on the RT development machine, cold (every
  reference rendered) and warm (every reference cached), and the gate
  runner MUST print it at the end of every run. The time MUST include the
  engine's parked, converged capture at every sampled pose of the temporal
  gates (RLT-SHD-002, RLT-SHD-010), which no cache removes, and every phase
  that adds gates MUST re-publish it.
  At HEAD on 2026-12-05 the only publication is Phase 1a's
  ([cold](../audits/MLIGHT_phase1a_exit_262a964b9_cold.tsv),
  [warm](../audits/MLIGHT_phase1a_exit_262a964b9_warm.tsv),
  [metadata](../audits/MLIGHT_phase1a_exit_262a964b9_metadata.txt)). Phases
  3 and 4 added gates and published no full run: **owed**.
- **RLT-REF-017.** A bench mode whose animation clock advances by a fixed
  step and produces the same skinned pose at the same frame index on every
  run MUST exist for the skinned proxy (RLT-CON-003), and the exporter
  MUST export that frame's pose (RLT-EXP-001). At HEAD on 2026-11-01
  `renderer-static` steps 0 s and `renderer-stepped` a fixed 1/60 s
  (`BenchMode::delta_time`, `byroredux/src/bench.rs`). V9 (#6605, rev 15)
  settles it as the existing mode: under `renderer-stepped` the
  `AnimationPlayer` and transform propagation advance 1/60 s before each
  drawn frame, so drawn frame F is clip time (F + 1) / 60 s. Two runs of
  the contact rung with different RT seeds exported every file
  byte-identical at frame 45, frames 0, 44 and 45 differed only in the
  proxy mesh, and the proxy's yaw read back as 0.01 / 0.45 / 0.46 rad
  against the clip's 0.6 (F + 1) / 60. The proxy's bind inverse is the
  identity, so its exported palette is the bone world matrix that
  `build_skinned_palettes` uploads as `skin_palette.comp`'s input; the
  GPU multiply on identical inputs is deterministic. The mode needs an
  explicit `--bench-camera` path; since rev 17 `static` is accepted and
  holds the rung's camera while animation and the RLT-SHD-010 blocker step
  (a parked path would freeze the blocker, which shares its clock).
- **RLT-REF-018.** A switch that bypasses SVGF — both its temporal
  accumulation and its à-trous passes — MUST exist for the closure rung,
  as a `DBG_*` bit listed with its siblings. At HEAD on 2026-11-01
  `DBG_DISABLE_ATROUS` (`0x4000`) skips the à-trous passes only, and
  `DBG_DISABLE_TEMPORAL` (`0x40000`) is ReSTIR's temporal reuse, not
  SVGF's (`crates/renderer/src/shader_constants_data.rs`).
  Met: `DBG_DISABLE_SVGF` (checked at HEAD on 2026-12-05).
- **RLT-REF-019.** The sky-only rung MUST zero the directional light
  without changing the sky dome. At HEAD on 2026-11-01 the dome's sun
  intensity (`dome.sun_dir.w`) scales the sun glow and the disc in
  `sky_radiance` (`include/sky.glsl`, the glow and `disc_base` terms) but
  not the zenith-to-horizon gradient, so zeroing the dome's sun would also
  remove the glow the environment is meant to keep (RLT-REF-012); it also
  scales the Rayleigh / Mie atmospheric term. V10 closed in rev 8: the
  switch is new code. One value, `SkyParamsRes.sun_intensity`, feeds both
  the directional light (`compute_directional_upload`,
  `byroredux/src/render/lights.rs`) and `dome.sun_dir.w`
  (`byroredux/src/render/sky.rs`), and the only independent input,
  `CellLightingRes.directional_color`, is rewritten every exterior frame by
  the weather system and also drives the clouds' sun lighting. The switch
  drops the directional light after `compute_directional_upload` in
  `collect_lights`, leaving the dome untouched.
  Met: the sky-only rungs' `ReferenceSkyOnly` (checked at HEAD on
  2026-12-05).
- **RLT-REF-020.** A capture mode MUST produce a linear `final` with no
  temporal reconstruction and no sub-pixel jitter, for the closure rung
  (RLT-REF-011). At HEAD on 2026-11-01 `--upscaler` accepts only `taa`
  and `fsr3` (`byroredux/src/cli_args.rs`), both of which reconstruct
  `final` temporally, and the TAA jitter is dropped only for raw-output
  debug views (`taa_jitter_gate`,
  `crates/renderer/src/vulkan/context/assemble_camera_and_lights.rs`), so
  this mode is new code.
  Met: `--rt-test-no-jitter` (checked at HEAD on 2026-12-05).
- **RLT-REF-021.** The sky IBL energy rungs (A6) and the environment
  calibration rung MUST contain only the probe under test, on both
  sides: no floor, box wall or second probe, so the engine's reflection
  rays below the horizon and the reference's environment-only render see
  the same scene. Occlusion by a floor is measured by RLT-IBL-004, not by
  the energy sweep. At HEAD on 2026-11-01 `--cornell-sun` removes only the
  ceiling and keeps the floor and walls (`byroredux/src/cornell.rs`), so
  the probe-only variant is new rung content.
  Met: the `sky-probe` rung (checked at HEAD on 2026-12-05).

### 5.2 Soft shadows and penumbrae (`RLT-SHD`)

- **RLT-SHD-001.** On a new Cornell penumbra rung (a blocker at a known
  height above the floor under one finite emitter), the penumbra width
  (§2) MUST be within the L1 threshold of the reference's, at tier 3.
  The measurement MUST: fit the visibility (§2) of the filtered direct
  view (RLT-SHD-009), not its luminance; read a
  fixed set of profile lines; average each profile across a strip of
  pixels along the edge; fit a smooth step whose form the rung's code
  names, by least squares; capture with no temporal reconstruction and no
  sub-pixel jitter on the engine side and a one-pixel box filter on the
  reference side; and place the blocker so the reference penumbra spans at
  least 10 pixels at capture resolution. The sun case MUST be a separate
  rung at the Q3 radius, under the same rule. A sun penumbra is narrow.
  Behind a straight edge, a disk source of angular radius θ gives a full
  penumbra of about 2*h*θ for a blocker at height *h*, and a 10–90 % width
  of about 0.69 of that: the 10 % point is where the edge hides a circular
  segment of one tenth of the disk, about 0.69 radii from its centre. At
  0.0047 rad that is ≈ 0.0065 *h*. The sun rung MUST therefore reach the
  10-pixel minimum with a close-up camera on the shadow edge rather than a
  taller blocker; for a field of view *W* world units wide across *N*
  pixels, *h* ≈ 7.3 *W* ⁄ (θ*N*) is the sizing estimate. Every penumbra
  rung's code MUST assert the 10-pixel minimum on the reference's own
  measured 10–90 % width, not on the estimate. At HEAD on 2026-12-05 no L1 width budget exists, so A2 is report-only and L1
  is S2 until the owner writes one (rev 53). At HEAD on 2026-11-01 every
  non-final debug view forces a native, unreconstructed blit
  (`render_debug_requires_raw_output`, `crates/renderer/src/shader_constants.rs`;
  `is_fsr_dispatch_active`, `context/draw.rs`), and the L2 rung asserts a
  hard edge only ([R4](../engine/rt-lighting-material-recovery.md#r4---build-the-cornell-l0-l5-oracle)).
  Under `--upscaler taa` the camera jitter is off for these views too
  (`taa_jitter_gate`, `context/assemble_camera_and_lights.rs`, #4513).
- **RLT-SHD-002.** During a `--bench-mode renderer-stepped --bench-camera pan`
  run on the penumbra rung, the temporal error (§2) over the penumbra
  region MUST stay within the L1 during-motion threshold at every sampled
  frame of the motion (a fixed stride, recorded in the manifest), and
  within the L1 post-stop threshold at 16 frames after the camera stops.
  Frames 1 and 4 are reported. The two thresholds carry separate budgets (Q6), because temporal
  reuse loses its history while the camera moves. The comparison is the engine against its
  own parked, converged capture at the same pose, never against the
  reference: in the penumbra `final` is dominated by indirect light, so a
  reference comparison would report the L4 deficit as motion error, and it
  would need a converged offline render per sampled pose. Distance from
  the reference is A2's job. **Owner decision, 2026-11-16:** A3 measures
  `direct_only`, exposing shadow-ratio history without indirect convergence
  or TAA. The post-stop control is held at the stop pose from frame zero and
  sampled at the same age; motion controls are held at each sampled pose for
  the same frame count. Both thresholds apply to the worst excess over the
  age-matched control across the two seeds (§2) and live in
  `docs/audits/MLIGHT_thresholds.tsv` (rev 35). A14 and the TAA gamma
  comparison retain `final`.
- **RLT-SHD-003.** The shadow filter's spatial reach SHOULD scale with the
  expected penumbra size rather than using a fixed kernel. The design MUST
  be built from published descriptions only: NVIDIA's NRD README, which
  states that SIGMA takes the per-pixel distance to the occluder as an
  input ([NRD README, "Distance to occluder (SIGMA)"](https://github.com/NVIDIA-RTX/NRD)),
  and the blocker-distance penumbra estimate of Fernando, "Percentage-Closer
  Soft Shadows" (SIGGRAPH 2005 Sketches). Nobody implementing it opens
  NRD's shader sources, and the NRD SDK is not a dependency. At HEAD on
  2026-11-01 the reach is fixed (T3: 6 pixels), and the 36-byte `Reservoir`
  carries the blocker's surface ID (`occluderSurface`), not its distance.
  V3 closed in rev 8: the reservoir has no free 32-bit word (its
  `accum` channels must stay f32 for the parked EMA floor), but each
  pixel's `directUnshadowed[].y` is written as `packHalf2x16(vec2(U.b,
  0.0))` (`triangle.frag`), so its high half is always zero and the
  shadow filter already binds that buffer; the selected ray's blocker
  distance (at most 12 000 units) fits it as an f16 at zero cost. A
  temporally accumulated distance would instead grow the 36-byte
  `Reservoir` to 40 bytes, +8 B/px across both frames in flight (+16.6 MB
  at 1080p). Met in rev 22: the filter's reach follows the penumbra width
  ([design](../engine/penumbra-aware-shadow-filter.md); checked at HEAD on
  2026-12-05).
- **RLT-SHD-004.** With the shadow filter on, the visibility error (§2)
  MUST be within the L1 threshold in a band just outside each penumbra on
  the lit side and on the umbra side, and across the shadow of a thin rod
  a few pixels wide on the penumbra rung. These are
  the places where the filter bleeds light into shadow or shadow into
  light. At HEAD on 2026-11-01 rev 2's version of this gate compared
  `direct_only` with the filter off and on, and those two images are
  identical by construction (T3). The thin rod has no budget yet, so its row is
  report-only (rev 53).
- **RLT-SHD-005.** The bias of `RESERVOIR_W_CLAMP = 64.0` MUST be measured
  as the luminance-integral delta, clamp on versus off, on a dim-plus-hero
  light Cornell variant, and published. At HEAD on 2026-11-01 the
  measurement is owed
  ([trade-offs §1](../engine/shadow-pipeline-tradeoffs.md#1-reservoir_w_clamp--640)).
  At HEAD on 2026-12-05 no result is published, although the command exists
  (`--gates SHD-005`): **owed**.
- **RLT-SHD-006.** The TAA variance clamp γ MUST be re-validated with the
  shadow filter on, by the same pan on the `final` view at γ = 1.5 and γ =
  1.0 (`SHD-006`), independent of A3's direct-light view.
  At HEAD on 2026-11-01 the A/B is owed and predates the shadow filter
  ([trade-offs §2](../engine/shadow-pipeline-tradeoffs.md#2-taa-variance-clamp-γ--15)).
  At HEAD on 2026-12-05 no result is published, although the command exists
  (`--gates SHD-006`): **owed**.
- **RLT-SHD-007.** The sun's angular radius MUST be the value Q3 decides,
  set once in the EXAL translate step (`env_translate/sky_weather.rs`), and
  the reference scene MUST use the same value. At HEAD on 2026-11-01 it is
  0.020 rad for every directional light (T1); the Sun's apparent diameter
  from Earth is 1 919 arc seconds ([NASA Sun Fact Sheet](https://nssdc.gsfc.nasa.gov/planetary/factsheet/sunfact.html)),
  a radius of about 0.0047 rad, so the shipped cone is about 4.3× the
  physical one. Met in rev 19: the exterior sun is 959.5″
  (`SUN_ANGULAR_RADIUS`, `env_translate/sky_weather.rs`); interior directional
  keys keep 0.020 rad, per Q3 (checked at HEAD on 2026-12-05).
- **RLT-SHD-008.** (withdrawn, rev 3) No radius the decisions consider
  exceeds the tangent-plane disk's stated limit.
- **RLT-SHD-009.** A component view that outputs direct light with the
  shadow filter's correction applied MUST exist, listed in the
  `RenderDebugMode` catalog. At HEAD on 2026-11-01 none does (T3). Met in
  Phase 3: `RenderDebugMode::FilteredDirect` (checked at HEAD on 2026-12-05).
- **RLT-SHD-010.** A moving-blocker rung MUST move a blocker along a
  frame-indexed path between emitter and floor, and the RLT-SHD-002
  temporal error on it — against the engine parked and converged with the
  blocker held at that frame's position — MUST be within the RLT-SHD-002
  during-motion and post-stop thresholds; the path ends in a hold, so the
  post-stop frames exist. At HEAD on 2026-11-01
  `--bench-camera` moves only the camera (`byroredux/src/boot/mod.rs`).
  Met: the `penumbra-moving` rung, gated by A14 (checked at HEAD on
  2026-12-05).
- **RLT-SHD-011.** A moving-light variant of RLT-SHD-010 SHOULD be added,
  since ReSTIR's temporal reuse is stressed hardest when the light moves.
- **RLT-SHD-012.** The visibility a light's traced shadow rays report MUST be
  the cosine-weighted occluded fraction of its emitter, the quantity §2
  defines as shadowed over unshadowed luminance and the reference computes,
  not the unweighted fraction of rays that arrive. Each ray's transmission
  is weighted by the receiver's shading normal dotted with that sample's
  offset vector, over the same dot with the emitter centre's. The vectors
  are taken UNNORMALISED, so the weight is linear in the disk offset and its
  mean over the disk is exactly 1: a pixel no occluder touches keeps
  visibility 1 and the unshadowed image (A8, A15) does not move (normalising
  each ray first leaves a second-order deficit of about (R / d)² / 4 on every
  lit pixel). Where the centre cosine is within twice the disk's angular
  reach of the horizon, or under a floor, the horizon clips the disk and the
  ratio is undefined: the weight is 1 there, and the rest is capped. The sun's
  tangent-plane jitter (RLT-SHD-007) takes the same weight. Both fragment
  variants, `triangle.frag.spv` and the opaque early-test
  `triangle_early.frag.spv` (`-DBYRO_OPAQUE_EARLY_TESTS=1`), MUST be rebuilt
  from the source; opaque geometry runs the second. The A5 run MUST read its
  reference at a sample count where the reference's own noise is under the
  band budget; the runner renders A5 references at
  `CONTACT_REFERENCE_SPP_FACTOR` times the run's sample count and records
  the count per row (rev 28; the single-render noise that motivated it is
  in rev 27). At HEAD on 2026-11-20 this is met: `triangle.frag` weights
  each ray on the unnormalised vectors (the main shadow-ray loop), with
  the centre-cosine floor max(`SHADOW_COS_WEIGHT_MIN_CENTRE`,
  twice the disk's angular reach) and the cap `SHADOW_COS_WEIGHT_MAX`
  (`crates/renderer/src/shader_constants_data.rs`), both SPIR-V variants
  are rebuilt, and `shadow_ray_transmission_is_cosine_weighted_on_unnormalised_vectors`
  pins it (rev 28).

### 5.3 Contact shadows (`RLT-CON`)

- **RLT-CON-001.** On a new Cornell contact rung (the tall block and a small
  cube resting on the floor under one emitter), the visibility error (§2)
  across each caster's contact band MUST be within the L2 threshold, at
  tiers 1–3, a deliberate exception to Q7's tier-3 rule. At HEAD on 2026-11-01 no rung measures a
  contact band (T5).
  Since then the `contact` rung measures the bands under A5 (checked at HEAD
  on 2026-12-05).
  The reference MUST be rendered through a near-point film filter, not the
  one-pixel box of RLT-SHD-001: the engine reads one sample at the pixel
  centre, and a contact edge is sharper than a pixel, so an area average
  disagrees with it at the edge (the block band's worst pixel read 0.144
  under the box). The width is fitted, 0.14 px, the widest of a sweep that
  keeps the block band's worst pixel within 0.05 and every A5 band inside its threshold
  ([record](../audits/MLIGHT_filter_storage_noise_2026-12-06.md)). At HEAD
  on 2026-12-06 the contact rungs export it and the block band's worst pixel
  reads 0.049.
- **RLT-CON-002.** The same rung MUST pass with the shadow filter on: the
  filter's normal and distance edge stops MUST NOT lift occlusion in the
  contact band above the threshold. This is measured on the filtered
  direct view, because `direct_only` excludes the filter (T3).
- **RLT-CON-003.** The rung MUST include a skinned actor proxy standing on
  the floor, captured mid-animation in the RLT-REF-017 bench mode, and its
  contact band MUST be within the L2 threshold of a reference rendered at
  that frame's exported pose (RLT-EXP-001). A parked proxy cannot show a
  stale skinned BLAS. At HEAD on 2026-11-01
  `cornell_skinned_actor_receives_light_and_casts_shadows` checks that an
  actor casts a shadow, not where it meets the floor, and
  `renderer-static` freezes simulation
  ([determinism contract](../engine/renderer-evaluation.md#determinism-contract)).
  Since then A5 measures the skinned proxy mid-animation (checked at HEAD on
  2026-12-05).
- **RLT-CON-004.** If Q4 takes Alternative A, a screen-space shadow term
  in the manner of Bend Studio's screen-space shadows MUST apply only
  where no traced shadow exists for that pixel and light (beyond
  `SHADOW_FADE_START`, or a caster reported missing from the TLAS), and
  MUST NOT multiply a traced shadow. Its design MUST be built from Bend's
  published description ([Inside Bend: Screen Space Shadows](https://bendstudio.com/blog/inside-bend-screen-space-shadows))
  only; nobody implementing it opens the code linked there.
  The render-pass integration is specified in [Shadow Pipeline Trade-offs](../engine/shadow-pipeline-tradeoffs.md#far-field-sun-shadows-rlt-con-004).
- **RLT-CON-005.** Contact bands on ground cover are out of this area
  (RLT-NG-005); a contact gate MUST NOT be written against blades.
- **RLT-CON-006.** The contact rung MUST include a thin plank lying on the
  floor, with its own flat-caster contact band (§2) and a thickness no more
  than that band's width.
- **RLT-CON-007.** The contact rung MUST include a normal-mapped floor
  receiver, so a shading normal that disagrees with the geometric normal
  near the crease shows as a contact error. The Cornell builders already
  synthesize a normal map (`synthesize_wavy_normal_map`,
  `byroredux/src/cornell/builders.rs`).
  Since then the rungs' map is `wavy_normal_map_pixels` at
  `REFERENCE_NORMAL_AMPLITUDE`, uploaded linear (checked at HEAD on
  2026-12-05). The earlier map turned patches of this floor black, which
  hid about half of four contact bands from A5; its rows were re-frozen
  ([record](../audits/MLIGHT_a5_refreeze_2026-12-05.md)).
- **RLT-CON-008.** The contact rung MUST include an alpha-tested caster.
  V5 closed in rev 8: no builder sets `alpha_test` today, but a `Material`
  with `alpha_test` set, a non-zero `alpha_threshold` and a cut-out
  texture from `register_rgba`, spawned with `spawn_object`, needs no
  renderer change; traced shadow rays honour alpha test by committing the
  closest hit, testing coverage at mip 0 and re-tracing past holes, up to
  `MAX_ALPHA_SKIP_LAYERS = 8` (`include/shadow_transport.glsl`,
  `include/ray_hit.glsl`), so the caster MUST have fewer than eight
  layers along any measured ray.
- **RLT-CON-009.** Terrain contact cannot be expressed in the Cornell
  box; an exterior capture of terrain contact SHOULD be reported, not
  gated, by A11.

### 5.4 Image-based lighting (`RLT-IBL`)

The ROADMAP row asks for "IBL from per-cell HDR sky probe captured once at
cell load". HEAD does better for exteriors: the probe is re-baked every
frame, so it follows time of day and weather ([SKYAL §2.2](../engine/skyal.md#22-sky-cubemap--landed)).
That half is kept as shipped; the requirements below close what it does not
reach.

- **RLT-IBL-001.** On exteriors, dielectric surfaces MUST receive
  environment specular from the prefiltered sky, weighted by the split-sum
  environment BRDF (Karis, *Real Shading in Unreal Engine 4*, SIGGRAPH
  2013, [course notes](https://cdn2.unrealengine.com/Resources/files/2013SiggraphPresentationsNotes-26915738.pdf),
  sections "Split Sum Approximation" and "Environment BRDF"). The LUT-free
  analytic fit already in `envBRDFApprox` (`include/pbr.glsl`) is a later
  Karis fit, "Physically Based Shading on Mobile" (2014,
  [post](https://www.unrealengine.com/blog/physically-based-shading-on-mobile)),
  per that function's comment. V7 closed in rev 8: both constant vectors, *r*,
  `a004` and the returned scale and bias match the post exactly (read
  from its December 2014 Web Archive copy; the live page refuses), so the
  fit MAY be used as the weight as written. At HEAD on 2026-11-01 an ordinary
  exterior dielectric reflects no sky (T9). Met in rev 48: exterior
  dielectrics reflect the probe mip for their roughness, weighted by the
  split sum from an exactly integrated table (`include/env_brdf_lut.glsl`),
  since the 2014 fit measured 0.83–1.16 of the exact weights on the A6
  sweep. A6 readings:
  [Phase 4 exit gates](../audits/MLIGHT_phase4_exit_gates_A6A17_2026-11-22.tsv).
- **RLT-IBL-002.** Environment specular above `roughness 0.6` MUST come
  from the sky mip for that roughness instead of being dropped; the RT
  reflection ray MAY stay gated at 0.6. At HEAD on 2026-11-01 the whole
  term is skipped above 0.6 (T9). Met in rev 48: the traced ray stays at
  < 0.6 for metals and authored environments, and every other case reads
  the probe mip
  ([A6 rows](../audits/MLIGHT_phase4_exit_gates_A6A17_2026-11-22.tsv)).
- **RLT-IBL-003.** The `(1.0 - roughness)` energy heuristic MUST be
  replaced by the split-sum weight, and the L5 roughness sweep, run on
  the probe-only sky rung (RLT-REF-021), MUST match the reference's sky specular (§3.4) within the L3
  threshold at each of its five roughness values. Met in rev 48: every A6
  energy and p95 row passes its threshold (energy error at most 0.033).
- **RLT-IBL-004.** Sky specular MUST be occluded: in the RLT-CON-001
  contact bands under `--cornell-sun`, sky-specular luminance MUST be
  within the L3 threshold of the reference. Specular occlusion as described
  by Lagarde and de Rousiers, *Moving Frostbite to Physically Based
  Rendering 3.0* (SIGGRAPH 2014,
  [course notes](https://seblagarde.wordpress.com/wp-content/uploads/2015/07/course_notes_moving_frostbite_to_pbr_v32.pdf)),
  is the named technique; a traced visibility term is an acceptable
  alternative the design chooses. Implemented in rev 48 as Lagarde's
  ambient-occlusion form on the probe's share of the environment term (a
  traced ray already sees its occluder). Measured in rev 49 on the new
  `contact-sky` rung (the contact rung's static casters on a
  specular-only conductor floor at roughness 0.74 under the probe-only
  sky): with SSAO as its input the contact bands read outside the budget
  ([record](../audits/MLIGHT_phase4_contact_sky_ssao_2026-11-21.tsv)),
  since SSAO's screen radius cannot see a caster that hides a large part
  of the sky. Met in rev 49 by the traced alternative (owner, 2026-11-22):
  on an exterior, one ray per pixel drawn from the visible-normal GGX lobe
  removes its own direction's sky radiance, weighted G1(L) ⁄ (A + B), from
  the probe share; the bands and the open floor read within the owner's
  contact budget of 0.20
  ([record](../audits/MLIGHT_phase4_exit_gates_A6A17_2026-11-22.tsv)). The residual is
  recorded in §6 (row 12). The traced term applies to the sky probe's
  share; a material that reads an authored cubemap has none and is not
  traced (#7269). Since #7370 (2026-12-02) the ray runs at ray quality tier 1
  and above. Tier 0 uses the SSAO form, whose readings above are outside the
  budget; S3 is judged at tier 3 (Q7).
- **RLT-IBL-005.** (withdrawn, rev 3) A mean-luminance cap would block the
  correct fix: dielectric sky specular raises mean luminance by design.
  Replaced by RLT-IBL-008 and RLT-IBL-009.
- **RLT-IBL-006.** In an interior whose portal lane shows the sky
  (`sky_lower.w` mode 1 or 2,
  [SKYAL interior lane](../engine/skyal.md#the-interior-outdoor-sky-lane-4927-2026-10-01)),
  a GI path that leaves through the aperture SHOULD read the portal sky,
  not the authored ambient. At HEAD on 2026-11-01 the cube already holds
  the portal sky in such interiors (`build_sky_cube_params`,
  `crates/renderer/src/vulkan/context/frame_params.rs`, bakes the
  `portal_outdoor_sky` palette, and `triangle.frag`'s window-portal escape
  reads it through `exteriorSkyRadianceOr(-V, …)`), but the GI escape
  does not (T10). Met in rev 48, in both modes (owner, 2026-11-21): a path
  that misses the TLAS reads the portal sky cube when the interior shows
  the sky (mode 1), or when it crosses one of the marked openings nearest
  the camera (mode 2; their planes at set 1 / binding 27). A12 on FO4
  `DBTechHighSchool01` ([readings](../audits/MLIGHT_phase4_A12_2026-11-21.tsv)):
  the build's traced share follows the hour and the control's does not; the
  build reads above the control at both noon and midnight.
- **RLT-IBL-007.** Lighting from the sky probe and the visible sky MUST NOT
  disagree after a time-of-day or weather change for any frame (the lag is
  zero frames), and the probe MUST NOT become a once-per-cell capture. At
  HEAD on 2026-11-01 it is zero: the bake and the
  composite background evaluate the same `sky_radiance` in the same frame
  (T7). Pinned in rev 49 by
  `the_sky_probe_bakes_every_frame_from_that_frames_composite_parameters`
  (`crates/renderer/src/vulkan/context/build_and_upload_instances.rs`):
  the bake takes the frame's composite parameters, under no condition but
  the pipeline's presence, and is recorded before the geometry pass.
- **RLT-IBL-008.** Before the IBL phase ships RLT-IBL-001, a material dump
  MUST publish, for each Wave 1 benchmark scene and each material class
  (§2), the translated roughness and metalness distributions, and MUST
  raise these flags without human judgement:
  - F1: the share of dielectric surfaces translated below a stated
    roughness (the value is fixed in the dump tool, recommended 0.2, and
    recorded in the manifest);
  - F2: any material with metalness > 0.3 whose source carries no metal
    signal (no BGSM metalness, no authored environment-map conductor
    marker). On Oblivion, FO3 and FNV content the keyword-classified
    legacy route carries no metal signal by construction, so F2 flags
    every conductor that route produces: the owner should expect the
    whole route to be flagged and fixed or accepted as one decision, not
    read each flag as a separate defect;
  - F3: on FO4, any material whose translated roughness differs from
    1 − its authored BGSM smoothness beyond float tolerance — the
    conversion the engine applies to BGSM content
    (`(1.0 - smoothness).clamp(0.04, 1.0)` in
    `byroredux/src/asset_provider/material/merge.rs`, specular enabled
    only), with its 0.5 no-gloss-map fallback excluded from the flag.
    V12 could not be closed in rev 8: the Material-Editor source (`Material-Editor/Main.cs`, the
  Smoothness tooltip, in the local reference dumps) describes `fSmoothness`
  only as "Smoothness of the specular effect." with no
    conversion, and nif.xml's description contradicts the field's name, so
    the conversion is filed as #6606 and F3 checks the engine against its
    own rule, reported as an unverified convention, until it closes.
    Narrowed in rev 48 (#7151) to the materials that rule covers: a BGSM
    with its specular block enabled, neither glass nor an effect material.
    Every one of the 265 MedTek and 56 Dugout flags of rev 47 was one of
    three intended paths
    ([per-path table](../audits/MLIGHT_phase4_F3_paths_2026-11-21.tsv)):
    a disabled specular block, which derives no roughness and leaves the
    NIF side's (#4654); an effect material, which authors no smoothness;
    and glass, whose roughness the shared glass surface sets. The dump
    carries `specular_strength`, which a disabled block zeroes.

  Every flagged class MUST be fixed at the translation boundary or
  recorded as accepted with a reason, never capped in a shader; the owner
  reviews only what is flagged. This is the guard against the "everything
  looks like chrome" regression the dielectric gate in `triangle.frag`
  records: its cause is legacy glossiness translated to too-low roughness,
  or wrong BGSM metalness.
- **RLT-IBL-009.** The mean linear luminance of each Wave 1 benchmark scene,
  HEAD against the pre-IBL anchor, MUST be published by
  `scripts/check-render-anchor.sh` (extended in Phase 1 to read linear
  captures) as a report, not a gate.
  **Not met** at HEAD on 2026-12-05: the script runs
  `byroredux/tests/renderer_anchor.rs`, which loads 8-bit PNGs, and no
  mean-luminance report is published.
- **RLT-IBL-010.** The sun's radiance MUST reach a surface once. On an
  unoccluded plane under `--cornell-sun`, the linear `final` capture MUST
  be within the L3 threshold of the reference built per RLT-REF-012 (sun
  as an emitter, environment without the disc). At HEAD on 2026-11-01 the
  disc is baked into the probe while the directional light also carries
  the sun (T7), so the sun's energy reaches the plane twice. Met in rev 48:
  the probe bakes with the disc off (`SKY_CUBE_SUN_DISC_OFF`) while the
  visible sky keeps it; A6 Lambertian sky diffuse moves 1.0105 → 1.0000 and
  A17 reads 0.9977.
- **RLT-IBL-011.** The light loop's specular lobe MUST be evaluated in the
  primary diffuse lobe's convention, as RLT-GI-011 does at path hits: the
  diffuse response is the non-/π `diffuseBrdf = kD * albedo` and the
  specular is the physically normalised D·G·F ⁄ (4·NdotV·NdotL)
  (`include/lighting.glsl`), so under emitters scaled by *k*<sub>exp</sub>
  = π a highlight reads 1/π of the reference's against a diffuse that
  matches. On the `materials-spec` rung (A15) every conductor plane MUST
  then read engine ÷ reference within the mapping table's recorded
  differences (the Smith remap) at each roughness and view. At HEAD on
  2026-11-20 the conductors read 0.31 at roughness 0.26–0.98 on all three
  views while the diffuse-dominated dielectrics read 0.98–1.00 (rev 44);
  environment specular is in physical units on both sides and is not
  affected (A6 near-mirror 0.993). Added at Phase 4's entry by owner
  decision (2026-11-21); it brightens every point- and sun-light highlight
  on every title, so it ships with its own change declaration, A11 and A13.
  Met in rev 47: with the lobe scaled by π every conductor plane at
  roughness 0.26–0.98 matches its recorded Smith difference
  (`--gates A15-SPEC`, `over_recorded_difference`;
  [readings](../audits/MLIGHT_phase4_ibl011_A15spec_2026-11-21.tsv)).

- **RLT-IBL-012.** A legacy material in route `legacy_no_signal` (§2) that
  carries a specular mask (§2) MUST reach the shader with its roughness and
  metalness set per texel from that mask, through the roughness and
  metalness map slots (SMM-PBR-001 and SMM-PBR-002 in the
  [Starfield Material Maps PRD](starfield-material-maps.md)), and the dump
  MUST report it as route `legacy_mask_map`. The derivation MUST happen at
  the translation boundary: `triangle.frag` MUST NOT gain a branch for it,
  and no shader may branch on the source game
  ([CLAUDE.md invariants](../../CLAUDE.md#architecture-invariants)). The
  scope to Fallout 3 and Fallout: New Vegas (§7.1) is one game check in the
  material spawn hook (`ScriptGame::is_fallout3_nv` in
  `bind_legacy_mask_maps`, `byroredux/src/legacy_mask.rs`; checked at HEAD
  on 2026-12-09). It runs where the material is translated, before any GPU
  data is written, so the per-game difference stays in the translate step
  (R5) and nothing past it branches on the game. Added
  in rev 58 at the owner's request (2026-12-06): rusty and worn metal is
  never perfectly matte, and a legacy NIF with no environment map authors
  where a surface is shiny only in this mask (V14; what the alpha means on
  these titles is V16, §2). The state before the change, with the FNV bike
  that prompted it and the route's share of the A20 ring, is in the
  [Phase 4b record](../audits/MLIGHT_phase4b_a20_and_v15_record.md#rlt-ibl-012-before-phase-4b)
  (moved in rev 75).
  Met in rev 70 (`1307508a8`, `dbcf9425b`) with one exception, removed in
  rev 79: until then the build also skipped a material that had a height map
  bound (`bind_legacy_mask_maps`, `byroredux/src/legacy_mask.rs`), which this
  requirement does not allow. No reason was recorded. The known conflict
  (#3567) is a height value stored in the normal alpha itself, an Oblivion
  case that is out of scope here. **Not met** for height-mapped materials at
  HEAD on 2026-12-09. Measured in rev 78 (`env_mask_census`, base-game
  meshes, per imported shape): FNV 63 and FO3 60 shapes in the route have a
  separate height map and a varying mask, and xEdit names FO3's and FNV's
  texture-set slot TX04 "Parallax Map", apart from TX01 "Normal Map /
  Specular" ([definitions](https://github.com/TES5Edit/TES5Edit/tree/dev-4.1.6/Core)).
  The owner chose (2026-12-09) to narrow the check to a height stored in the
  normal alpha (`Material::parallax_height_in_alpha`); its change
  declaration, which declares every A11 scene unchanged, is
  [MLIGHT_phase5_rlt012_height_declaration.tsv](../audits/MLIGHT_phase5_rlt012_height_declaration.tsv).
  Met since rev 79: the check is `reads_specular_mask`, pinned by
  `a_height_map_disqualifies_only_a_height_stored_in_the_normal_alpha`. No
  A11 run against that declaration is recorded.
- **RLT-IBL-013.** The derivation MUST be linear in the mask value, MUST
  return the `legacy_no_signal` pair (roughness 0.85, metalness 0) for a mask
  of 0, so a texel the artist left unmasked is unchanged, and MUST return
  the bounds Q11 decided for a mask of 1: roughness 0.45
  and metalness 0.30, the T9 conductor cut, so a derived material never
  becomes a conductor, raises no F2 flag and adds no traced reflection ray.
  The constants are the engine's choice, not authored data (§6 row 13); they
  are frozen after A20's captures, and were frozen on 2026-12-06 when the owner judged them (rev 71). Pinned by a unit test of the derivation at
  mask 0, ½ and 1.
  Met in rev 70: `derivation_is_linear_between_the_neutral_pair_and_the_q11_bounds`.
- **RLT-IBL-014.** No material outside route `legacy_no_signal` may change.
  A9's per-route counts and roughness and metalness distributions for
  `bgsm`, `legacy_keyword`, `legacy_env_map` and `legacy_gloss_map`, on the
  Wave 1 scenes and on the A20 ring, MUST equal the rev 57 dump's, and
  `legacy_no_signal` MUST lose exactly the materials that appear under
  `legacy_mask_map`. A surface a keyword arm resolves (cloth, skin, hair,
  wood, stone) is therefore not touched. Textures of characters and clothing
  that carry no keyword are in the route; V14 counts them, and A20's control
  regions and the phase's change declaration (RLT-CNT-002) are where a
  plastic or chrome look on them would show.
  Met in rev 70 for the A20 ring and the interior pose; no per-route
  comparison of the other Wave 1 scenes is recorded.
- **RLT-IBL-015.** A derived map MUST be generated once per source normal
  map and derivation version and shared by every material that references
  the source, whatever its clamp mode. Pinned by
  `a_normal_map_has_one_key_per_role_however_it_is_spelled`,
  `a_waiting_material_is_found_by_its_source_and_bound_late` and
  `every_clamp_mode_waiting_on_a_source_is_bound` (`byroredux/src/legacy_mask.rs`).
  The registry keys a texture by clamp mode as well as path; since
  `0b62670ea` (2026-12-07) each waiting material gets or queues the pair in
  its own mode, so a second mode is no longer released unbound (rev 74
  recorded it as not met). The last two tests use a stand-in for the
  registry. Since rev 77
  `a_derived_map_is_one_slot_per_clamp_mode_shared_by_every_material`
  (`crates/renderer/src/texture_registry_tests.rs`) drives the registry
  itself with the calls the binding makes: every material on one source
  and clamp mode holds one slot per role, queued once; another clamp mode
  gets slots of its own. No test runs the binding against the real
  registry, since queueing for real needs a Vulkan device.
  RLT-IBL-016…020 were clauses of this requirement until revs 74 and 75; code and
  commits that cite RLT-IBL-015 for them mean these. Its clause "registered
  as an ordinary texture in the registry" is RLT-IBL-018's DDS-path clause
  since rev 75.
- **RLT-IBL-016.** The derivation MUST NOT run on the thread that records
  frames: a worker derives a source's pair, and a material whose pair is not
  yet derived draws with the route's neutral scalars until it is ready and
  binds it then (rev 71, approved in rev 72). Met: the engine worker pool's
  `legacy_mask` kind and `poll_legacy_mask`
  (`the_pool_derives_off_the_calling_thread_and_reports_each_source_once`).
- **RLT-IBL-017.** A gate that captures an image MUST wait until no
  derivation is pending, so a capture does not depend on timing (rev 71,
  approved in rev 72). Met for `--screenshot`, the linear capture and
  `--material-dump` (`byroredux/src/app_events/harness.rs`,
  `the_capture_gates_count_the_sources_still_held`). The check is in those
  command-line capture paths only.
- **RLT-IBL-018.** Each derived map MUST be a BC4 texture of the source's
  dimensions and mip count, built with the engine's own BC4 encoder
  (`terrain-height`'s `bc4`) and queued through the registry's DDS path under
  a key of its own, so it is an ordinary registry texture, never as a streaming floor (Q12). On the A20 ring the
  derived maps' resident bytes MUST NOT exceed the full size of the normal
  maps they derive from (Q11). A BC4 block is 8 bytes against a BC3 block's
  16, so a pair equals a BC3 source at every level
  (`the_derived_pair_costs_what_the_source_costs`). Under
  [texture streaming](texture-streaming.md) the source can sit at its floor
  while the pair stays whole. The pair's bytes count against the streaming
  budget from the moment its derivation is submitted, not only once
  resident (`0d1f7f80c`, 2026-12-07: `expect_whole_bytes` at submission,
  `settle_expected_whole` when the job reports;
  `a_whole_texture_on_the_way_counts_against_budget`). Whole since
  `716cb30cf`; no resident-byte reading of the A20 ring is published.
- **RLT-IBL-019.** The derivation MUST reproduce its two values within 0.01
  of the exact result on the A20 bike mask. V15's emulation of the encoder
  measured 0.0076 at most; the Rust encoder is re-measured by
  `the_bike_mask_round_trips_within_one_hundredth` (ignored: needs the New
  Vegas data). Met in rev 80: run on 2026-12-09 at `216e62224` (rustc
  1.100.0, a clean worktree, the base-game textures archives), worst texel
  error 0.0076, the same as V15's emulation.
- **RLT-IBL-020.** The derivation MUST add no per-frame GPU work: no shader
  change and no new pass, with A13 within its ceilings on the benchmark
  scenes and the A20 bike pose while derived maps are bound. Split from
  RLT-IBL-015 in rev 75. Met in rev 70 for Prospector and the bike pose
  (A13's frame p50 and `gpu_main_render` unchanged within run-to-run noise);
  rev 70 records no A13 reading of the other benchmark scenes for this
  phase.

### 5.5 Multi-bounce diffuse GI (`RLT-GI`)

- **RLT-GI-001.** The bounded path MUST evaluate light at two or more
  diffuse vertices at tiers 2 and 3. At HEAD on 2026-11-01 this is met
  (T11); this ID pins it with a shader-contract test so the ROADMAP row's
  stale "1 in raster mode" cannot become true again. At HEAD on
  2026-11-02 `bounded_path_preserves_the_accepted_segment_and_diffuse_budgets`
  pins tier 3 to the shader ceilings and every tier at or below them, but
  nothing pins a floor: dropping tier 2 to one shaded hit, or lowering
  tier 3 and `MAX_SHADED_HITS` together to one, passes every test. The
  pin MUST assert at least two shaded hits and two path segments at tiers
  2 and 3. Met in Phase 1b: `bounded_path_lights_two_diffuse_vertices_at_tiers_two_and_three`
  (`crates/renderer/src/vulkan/scene_buffer/shader_contract_tests.rs`)
  asserts at least two shaded hits and two path segments at tiers 2 and 3,
  `MAX_SHADED_HITS` ≥ 2 and `MAX_DIFFUSE_BOUNCES` ≥ 2 (checked at HEAD on
  2026-12-01); the ceiling test above stays beside it.
- **RLT-GI-002.** The Cornell energy deficit (§2) and its relative error
  distribution MUST be published per ray quality tier on the floor,
  back-wall and ceiling regions, from `indirect_only` × albedo against the
  §3.4 reference recipe, on a reference rung.
- **RLT-GI-003.** At the tier Q7 decides, the energy deficit MUST be
  within the L4 threshold (Q6). Until the Q5 mechanism lands, A7 MUST run
  report-only against this threshold: the deficit is still published on
  every run and the floor drift margin still fails the gate, but a deficit
  above the threshold does not block a phase exit.
- **RLT-GI-004.** The traced share MUST NOT be multiplied by SSAO: with
  `DBG_DISABLE_AO` (`0x800`) set and unset, the traced-share view
  (RLT-GI-009) MUST differ by no more than its noise floor. SSAO MAY keep
  multiplying the untraced share — the exterior SH9 sky's (1 − traced
  weight) part and interior authored ambient — and everything at tier 0
  and past the GI distance fade (T11). At HEAD on 2026-11-01 the traced
  share is multiplied by SSAO in every branch (T12), so contact darkening
  is counted twice. Met in Phase 2 (rev 16 exit, A8 passes).
- **RLT-GI-005.** In interiors, authored ambient MUST combine with traced
  indirect as Q2 decides, and the combination MUST be the same for the DALC
  and the flat-XCLL inputs. At HEAD on 2026-11-01 both branches add
  authored ambient to traced indirect; exteriors cross-fade instead (T8,
  T12). Deferred at Phase 2 (rev 14, Q2): the addition ships. Owner,
  2026-12-05: re-measured at Phase 5 entry with the radiance cache in place,
  and shipped or re-decided before the Phase 5 exit.
- **RLT-GI-006.** The bias of `GI_SAMPLE_LUMINANCE_CLAMP` MUST appear in
  the RLT-GI-002 report as the deficit with the clamp at its shipped value
  and with it disabled.
- **RLT-GI-007.** The FNV real-content probe SHOULD show an isolated
  bounce across the Prospector Saloon floor at tier 3: at the
  `scripts/renderer-eval-fnv.sh` pose, at least 99 % of the pixels in the
  [floor mask](../audits/MLIGHT_gi007_floor_mask.png) SHOULD exceed a
  capture with GI rays disabled by more than 0.001 linear luminance. Both
  captures are 64-frame linear averages of the `DBG_VIZ_GI_BOUNCE` view at
  the same seed offset; composite adds volumetric haze to the view, so the
  uncontrolled capture does not measure the bounce. Not met on 2026-12-05
  ([readings and commands](../audits/MLIGHT_gi007_floor_2026-12-05.txt)):
  14.4 % pass as shipped, where the RT-LOD gate gives 76 % of the floor no
  GI ray, and 99.7 % pass with the gate off. The 2026-07-19 probe that
  prompted this requirement is in
  [trade-offs, real-content finding](../engine/shadow-pipeline-tradeoffs.md#real-content-finding-volumetric-coordinates-are-gamebryo-units);
  the A10 readings of Phases 1b and 2 have no control and cover furniture
  besides floor.
- **RLT-GI-008.** The hash-grid radiance cache Q5 adopts as the bounded
  path's terminator, specified and built by the
  [Radiance Cache and GI Coverage PRD](radiance-cache-gi-coverage.md)
  (rev 38), is held to this PRD's realtime allocation rule (the exception
  PTR-RT-006 hands over): its buffers MUST have a row in
  [memory-budget.md](../engine/memory-budget.md) and its per-pixel query
  and update work MUST be bounded by a `GpuRayBudget` field
  (RLT-PERF-002).
- **RLT-GI-009.** A component view that outputs the traced share as it
  enters `indirectLight`, including whatever multiplies it, MUST exist,
  listed in the `RenderDebugMode` catalog. At HEAD on 2026-11-01
  `indirect_only` mixes the traced share with the untraced sky share or
  authored ambient (§3.4), so no view isolates it. Met in Phase 1a:
  `RenderDebugMode::TracedShare` (checked at HEAD on 2026-12-05).
- **RLT-GI-010.** Every material of an L4 rung MUST be purely Lambertian on
  both sides (§3.4): no specular lobe and no Fresnel weight on the
  engine, the plain diffuse BSDF on the reference, so the deficit measures
  diffuse transport only. V11 closed in rev 8: `specular_strength`
  (`GpuMaterial` offset 28) scales only the light loop's GGX lobe and its
  multi-scatter compensation (`include/lighting.glsl`); the environment
  term is off for a metalness-0 material without an authored cube, but
  the GI walk shades every hit with a dielectric GGX lobe whose F0 comes
  from `ior`, samples that lobe on at least 5 % of bounces, and weights
  every diffuse term by (1 − *F*) (`include/lighting.glsl`,
  `include/pbr.glsl`), and Schlick's grazing term survives `ior` = 1. The
  engine side therefore MUST gain a switch, built in Phase 1a, that makes
  a rung's materials Lambertian in the light loop, at the GI walk's hits
  and in its first-surface throughput.

- **RLT-GI-011.** The bounded path MUST evaluate an emitter's light at
  its hits with the primary lobe's Lambert convention: a hit's diffuse
  response is ρ · *L* · atten · cos θ, as `diffuseBrdf = kD * albedo` gives
  the primary surface, so bounce light stands to direct light as it does
  in the reference, whose emitters carry *k*<sub>exp</sub> = π. The walk's
  specular lobe, hit emission and escaped environment radiance keep their
  physical units. At HEAD on 2026-11-02 the walk shades hits with
  `evaluatePathBsdf`'s ρ ⁄ π (`include/pbr.glsl`, `pathHitRadiance` in
  `include/lighting.glsl`), a factor of π below the primary lobe, the
  largest single share of the A7 deficit (measured in Phase 1a, rev 11).
  Added at Phase 2's entry by owner decision (2026-11-02); shipped at the
  Phase 2 exit (rev 14).
- **RLT-GI-012.** The RT-LOD gate MUST NOT remove the traced share from a
  surface in view at room scale: on the box rung at tiers 2 and 3 the
  traced-share view MUST be non-zero on at least 99 % of every L4 region's
  pixels, within the Q8 cost ceiling (A13). At HEAD on 2026-11-02 the gate
  (`rtLOD >= RT_LOD_GI`, `triangle.frag`) culls GI wherever a pixel's
  world footprint exceeds about 0.67 units, and its footprint is the larger
  screen derivative, so at 1280 × 720 the box's grazing floor and ceiling
  get no traced GI at any tier (A7 deficit 1.00). Added at Phase 2's entry
  by owner decision (2026-11-02), deferred to the Q5 radiance cache (rev
  14). Since rev 38 a surface in view MUST keep traced GI at any distance,
  a wider gate is not an acceptable stopgap, and this requirement is met
  through the [Radiance Cache and GI Coverage PRD](radiance-cache-gi-coverage.md)'s
  RCG-G-005 (measured by RCG-VAL-001 on the box and RCG-VAL-002 on
  content), which owns the cache and the replacement of this gate. The
  record of why the gate was not simply widened, which that PRD cites:
  the isotropic-footprint gate met the coverage clause on the box but not
  the cost clause, tracing GI on every grazing surface in range. Against
  the Phase 1b control with the tier pinned:

  | Scene / configuration | Delta | Settled tier |
  |---|---|---|
  | Prospector / FSR Quality | +3.4 ms | unchanged |
  | Whiterun / TAA | +10.9 ms | 1 → 0 |
  | Whiterun / FSR Quality | +7.7 ms | 3 → 1 |
  | Dugout / FSR Quality | +9.2 ms | 1 → 0 |

  At tier 0 the adaptive budget turns GI off altogether. A narrower
  isotropic gate with the old ceiling still dropped Whiterun / TAA to tier
  0 (rev 14). The Phase 1b gate ships until the cache replaces it, and the
  replacement re-runs A13.

### 5.6 Cost and budget (`RLT-PERF`)

- **RLT-PERF-001.** Every new pass this PRD adds MUST have its own GPU
  timer bracket on the `bench:` line, as `shadow_filter` has inside `svgf`.
- **RLT-PERF-002.** Every new per-ray cost MUST be bounded by a field of
  `GpuRayBudget`, so the adaptive tiers can shed it; no requirement here
  may add rays outside the budget ([backbone §6](../engine/physical-lighting-backbone.md#runtime-contract)).
- **RLT-PERF-003.** Each phase exit MUST report its frame-time delta on the
  benchmark scenes under the ROADMAP methodology (same-machine control,
  pinned camera, isolated settings —
  [How to run a bench](../../ROADMAP.md#how-to-run-a-bench)).
- **RLT-PERF-004.** Each phase's added GPU time on the reference GPU MUST
  stay within the per-phase ceiling Q8 decides, on every game benchmark
  scene, measured with the ray quality tier pinned
  (`--rt-test-ray-quality-tier`) at the scene's Phase 1b settled tier, so
  the adaptive budget cannot pay for a pass in quality and hide its time.
  The Cornell box is excluded from the ceiling, because its frame
  time is too small for a percentage to mean anything, and its pass costs
  are reported.
- **RLT-PERF-005.** Each phase exit MUST publish every benchmark scene's
  settled tier and tier oscillation (§2) on the reference GPU, beside the
  term results, so a reader can see which tier the reference-quality claim
  describes for that scene, and a scene's settled tier MUST NOT fall
  below its Phase 1b value. This is checked separately from RLT-PERF-004.
- **RLT-PERF-006.** The GPU time all phases add together MUST stay within
  the whole-milestone cap Q8 decides, on every game benchmark scene. The
  quantity is the sum of the GPU brackets every phase added (RLT-PERF-001),
  measured with the tier pinned at the scene's Phase 1b settled tier as in
  RLT-PERF-004 — the rule the owner applied to A13 at the Phase 3 exit
  (rev 41) — not a whole-frame delta against the Phase 1b capture, which
  would charge other milestones' renderer changes to M-LIGHT. The Phase 1b
  pinned-tier frame time is only the denominator of Q8's 12 %.

### 5.7 Gate operation (`RLT-OPS`)

- **RLT-OPS-001.** The Cornell gates (A2–A8, A14–A19) MUST be runnable as an
  `m-light` option of `.github/workflows/rt-correctness.yml`, and MUST be
  run, with the resulting manifest checked into `docs/audits/`, at every
  phase exit and before every release that changes a file under
  `crates/renderer/shaders/`; a shader-only change runs against the cached
  references (RLT-REF-015). At HEAD on 2026-11-01 that workflow is
  manual-only and no runner carries its `byroredux-rt` label (the
  workflow's header comment), so the run happens on the RT development
  machine.
  **Not met** at HEAD on 2026-12-05: the `m-light` job passes no `--gates`,
  so it runs the default set, A15 and A16; the others are run by hand.
- **RLT-OPS-002.** Thresholds MUST be fixed on the reference GPU. On any
  other GPU the gates MUST run report-only; a difference beyond the
  combined floor between GPUs MUST be filed as an issue, not absorbed into
  a threshold.
- **RLT-OPS-003.** Replacing the reference GPU MUST follow one procedure:
  re-measure every frozen floor on the new GPU, re-run every gate, carry a
  budget over unchanged when the re-measured baseline still leaves it
  strictly below the baseline (Q6), return any budget that no longer does
  to the owner, and record the replacement as a revision row in §12. The
  old GPU's numbers stay in the manifest history.
- **RLT-OPS-004.** When an M-LIGHT gate fails and the cause is a change
  outside M-LIGHT (another milestone's renderer, sky, material or content
  change, which the gate catches at the run before a shader-changing
  release, RLT-OPS-001), that change MUST either be fixed or reverted,
  with a regression issue filed against the milestone it belongs to, or
  be accepted by the owner as intended, in which case the gate is
  re-frozen under RLT-REF-006 with a revision row naming that change. A
  failing gate is never loosened to absorb it, and the M-LIGHT phase in
  progress does not exit while the failure is open.
- **RLT-OPS-005.** After M-LIGHT completes, its gates MUST stay in
  `rt-correctness.yml` as regression guards and keep running under
  RLT-OPS-001. A later failure MUST drop the term to S2 in ROADMAP until it
  is fixed, and is handled under RLT-OPS-004.

### 5.8 Content non-regression (`RLT-CNT`)

The milestone changes how content looks on purpose: Q2 darkens
ambient-lit interiors, RLT-IBL-010 darkens sun-facing exterior surfaces,
RLT-GI-004 brightens cavities. A literal "nothing changed" gate fails by
design, so content is gated against declared changes.

- **RLT-CNT-001.** A11 MUST compare, per Wave 1 and Wave 2 benchmark scene
  with an install, a linear capture (§2) at the pinned bench pose against
  that scene's anchor, captured at step 4 of the current phase's entry
  (§9). Change MUST be measured on a fixed 32 × 32-pixel grid, including
  partial tiles at image edges. The manifest records the grid. A11 compares
  the mean and the 95th-percentile absolute change in each tile so opposing
  changes cannot cancel. It MUST fail on any tile whose change exceeds the scene's
  tolerance and is not covered by a declaration (RLT-CNT-002). At each
  phase entry, before the new anchor is captured, A11 MUST also run
  against the previous phase's exit capture (Phase 1b's for Phase 2), so a
  change made outside M-LIGHT between phases goes through RLT-OPS-004
  before the phase's work starts instead of being charged to its exit. The tolerance is the scene's two-capture floor plus a
  per-scene margin recorded in the anchor manifest; the margin changes
  only through a revision row, like a frozen floor (RLT-REF-006). The
  benchmark scenes (§2) cover Wave 1 only, so Phase 5's entry MUST name
  one scene and pinned pose per Wave 2 title with an install, in a
  revision row, before that title's anchor is captured; until then A11 has
  no Wave 2 case. At HEAD on 2026-11-01 `scripts/check-render-anchor.sh`
  compares 8-bit PNGs and A11 has no pass condition.
  Since then `scripts/m-light/content.py compare` gives A11 its pass
  condition (checked at HEAD on 2026-12-05).
- **RLT-CNT-002.** Every phase MUST check in a change declaration in a
  commit that precedes the first commit of the code it covers. Each entry
  MUST name one bounded region of one scene's anchor image as a set of
  grid tiles (RLT-CNT-001), one direction (brighter or darker), and an
  expected change in linear luminance with a tolerance. Declared changes
  are checked per tile too: a tile inside a declared region whose change
  is in the declared direction and no larger than the expected size plus
  the tolerance passes; a tile outside every declared region, changed in
  the other direction, or changed more than declared, fails. A declared change that does not appear is
  reported, not failed. The declaration also lists every already-frozen
  gate of another term that the phase re-freezes (RLT-REF-006).
- **RLT-CNT-003.** The shadow filter off / on capture pair on content
  (rev 3's A11) MUST be published as a report beside the RLT-CNT-001
  result, not gated.
- **RLT-CNT-004.** Every A11, A12, A13 and A20 run MUST pin
  `render.texture_streaming` in its isolated settings file to the value its
  anchor, baseline or control was taken with, and its manifest MUST record
  the value it ran with. The anchors and baselines to date were
  taken with streaming off, the default until 2026-12-07 (#6629, the
  [Texture Streaming PRD](texture-streaming.md)); the
  default now streams BA2 sources (Fallout 4, Starfield). Taking new anchors
  with streaming on instead is a revision row. A12 is listed since rev 75:
  its scene is Fallout 4's. Met for A11, A12 and A13 since rev 76:
  `scripts/m-light/baselines.py` (A11 anchors and captures, A13) and
  `scripts/m-light/portal_sky.py` (A12) write the value into every run's
  settings file (`scripts/m-light/streaming.py`). `--texture-streaming`
  picks it; otherwise the baselines runner takes the value recorded in the
  `baselines.tsv` it reads, else `off`, and refuses a flag that contradicts
  that record. The value is recorded in `baselines.tsv`, `run-metadata.txt`
  and the anchors' `manifest.txt`, in `exit-cost.tsv`, and in
  `portal-sky.tsv`. Pinned by `scripts/m-light/test_streaming.py` and
  `test_every_run_pins_texture_streaming`, which
  `scripts/check-playable-smoke-contracts.sh` runs; they check the file a
  stand-in engine is given, and no engine run of the pinned harness is
  recorded. **Not met** for A20, which runs by hand and whose setup records
  no value. What streaming changes in the FO4 captures is not measured.
- **RLT-CNT-005.** A11 MUST refuse to compare a capture whose recorded
  `render.texture_streaming` value (RLT-CNT-004) differs from its anchor's,
  and report the two values. Added in rev 75. Met since rev 76:
  `scripts/m-light/content.py compare` reads each value from the
  `manifest.txt` beside the anchors and beside the capture, and exits 2
  naming both when they differ. A side that records no value is refused
  too. Anchors captured before rev 76 record none, so their directory
  needs the line `texture_streaming=off` written by hand before A11 can use
  them.

### 5.9 Requests to M51 (`RLT-EXP`)

The exporter is M51's (PTR-VAL-004), and that requirement names only the
parity scene. Each item below is a change request against M51's scope.
M51 accepted RLT-EXP-001…006 in its revision 4 (2026-11-02, its §12). A
request added later stays **unowned** until M51's revision log records it
as accepted. An unowned request blocks only the phase that first consumes
it, named at the end of each item; that phase's entry (§9) cannot
complete while it is unowned, and no other phase waits for it.

- **RLT-EXP-001.** The exporter MUST export a skinned mesh at the pose
  the rasteriser drew at a given frame index: that frame's bone palette
  (`bones[]`, set 1 binding 3, which `triangle.vert` applies to the
  bind-pose vertices), never the SkinComputePipeline output buffer the
  skinned BLAS is refit from (`crates/renderer/src/vulkan/acceleration/blas_skinned.rs`).
  A stale BLAS then disagrees with the reference instead of matching it
  (RLT-REF-017, RLT-CON-003). The exporter MUST apply the same skinning
  formula as `triangle.vert`, which at HEAD on 2026-11-02 linearly blends
  the four weighted bone matrices with the weights as authored (not
  renormalised), clamps bone indices to `MAX_BONES_PER_MESH − 1`, and
  treats a vertex whose weight sum is below 0.001 as rigid; otherwise a
  CPU / GPU skinning mismatch shows up as contact error on the skinned
  proxy. Consumed by Phase 3.
- **RLT-EXP-002.** The exporter MUST export normal-map and alpha-cutout
  textures and the normal-map convention of RLT-REF-008 (RLT-CON-007,
  RLT-CON-008). Consumed by Phase 3.
- **RLT-EXP-003.** The exporter MUST export the sun-free analytic
  environment at the RLT-REF-012 resolution. Consumed by Phase 4.
- **RLT-EXP-004.** The exporter MUST export the sun as a distant emitter
  of the Q3 angular radius. Consumed by Phase 3 (the sun penumbra rung and
  the sun calibration rung).
- **RLT-EXP-005.** The exporter MUST scale each emitter's intensity by its
  *k*<sub>exp</sub> (RLT-REF-010) and record the factors it applied.
  Consumed by Phase 1a.
- **RLT-EXP-006.** The exporter MUST support per-rung material and object
  overrides (the RLT-GI-010 plain diffuse mapping; the probe-only sky rung
  of RLT-REF-021) without a second scene definition. Consumed by
  Phase 1a, for the plain diffuse mapping.

---

## 6. Deliberate deviations and risks

| # | Original behaviour | Redux behaviour | Becomes redundant | Risk and its requirement |
|---|---|---|---|---|
| 1 | Oblivion draws shadows from shadow maps with a capped actor-shadow count and a filter level (`iShadowMapResolution`, `iActorShadowCountInt` / `Ext`, `iShadowFilter`; UESP [Oblivion:Oblivion.ini](https://en.uesp.net/wiki/Oblivion_Mod:Oblivion.ini)). Other titles (V8, partly closed in rev 8 — no UESP, GECK or CK INI reference page covers them): FO3 and FNV ship the same set (`iShadowMapResolution` 256–1024, `iActorShadowCountInt` / `Ext` 2–6, `iShadowFilter` 0–2 across their presets; Nukapedia [*Fallout.ini (Gamebryo)*](https://fallout.fandom.com/wiki/Fallout.ini_(Gamebryo))); Skyrim SE's presets carry `iShadowMapResolution`, `iNumFocusShadow` and `fShadowDistance`, FO4's `iShadowMapResolution`, `uiShadowFilter`, `iDirShadowSplits`, `iMaxFocusShadows` and `fShadowDistance` — names from the shipped preset INIs only; what focus shadows and splits do is unverified | Every light ray-traced against the full TLAS, no caster cap (RLT-NG-002) | Shadow-resolution and shadow-count INI tweaks and the mods that ship them | Cost grows with lights; bounded by the adaptive budget → RLT-PERF-002, RLT-PERF-004 |
| 2 | Skyrim interior lighting templates author six directional-ambient colours and one cell-wide directional light "used to simulate bounced light"; the flat ambient colour only seeds the six values and "has no impact on the actual lighting" (CK wiki [Lighting Template](https://ck.uesp.net/wiki/Lighting_Template), local dump `ck-uesp-wiki/(main)/Lighting Template.wiki`) | Authored ambient is added to traced bounce light; RLT-GI-005's cross-fade is deferred to Phase 5 (Q2) | None | Interiors darker or brighter than authored → RLT-GI-005, RLT-IBL-009 (not yet published) |
| 3 | ROADMAP's wording: a sky probe "captured once at cell load" | Re-baked every frame on exteriors | — | None: the probe follows time of day and weather; its cost is the `sky_cube` bracket ([SKYAL reflection filtering](../engine/skyal.md#reflection-filtering-2026-09-14)) → RLT-IBL-007 |
| 4 | — (physical) Sun radius ≈ 0.0047 rad | 0.004652 rad for the exterior sun since rev 19; 0.020 rad for interior directional keys (Q3) | — | Penumbrae wider than the reference unless both use one value → RLT-SHD-007 |
| 5 | — | Dielectric sky specular (RLT-IBL-001) | — | The historical "chrome" look on legacy materials with wrong translated roughness or metalness → RLT-IBL-008 |
| 6 | — | Traced GI no longer double-occluded by SSAO (RLT-GI-004) | — | Cavities read brighter than today's look → RLT-GI-003 holds them to the reference |
| 7 | — | Sun disc removed from the lighting the sky probe feeds (RLT-IBL-010) | — | Exterior surfaces facing the sun lose the doubled energy and read darker than today → RLT-IBL-009 reports it per scene (not yet published). Interior window glass reads the same probe, so a pane looking at the sun no longer shows the disc through it (the visible sky outdoors keeps it) |
| 8 | — | Bounce light at GI hits in the primary lobe's Lambert convention, a factor of π above the pre-Phase-2 walk (RLT-GI-011) | — | Bounce-lit areas on every title read brighter than before Phase 2 → RLT-GI-003 holds the result to the reference; A11 under the Phase 2 declaration |
| 9 | — | Shadow-ray visibility cosine-weighted over the emitter disk on every light (RLT-SHD-012) | — | Small local brightening or darkening in partly occluded pixels on every title (rev 31) → A11 under a change declaration committed before the code (RLT-CNT-002), A13 |
| 10 | — | On-screen sun shadow beyond the traced fade from a screen-space term (RLT-CON-004, Q4) | — | Off-screen casters cast nothing there, and receivers past `SHADOW_FADE_START` darken where they were unshadowed → the CON-004 gate's off-screen control (A19), A11, A13 |
| 11 | — | Light-loop specular in the non-/π diffuse convention, π × today's highlights (RLT-IBL-011) | — | Every point- and sun-light highlight on every title brightens about π× → the change declaration (RLT-CNT-002), A11, A13, and RLT-IBL-008's material flags for over-glossy translations |
| 12 | — | Exterior sky specular occluded by one traced lobe sample per pixel instead of SSAO at ray quality tiers 1–3 (RLT-IBL-004, rev 49; since #7370 tier 0 stays on SSAO) | — | Sky reflections darken beside every caster on exterior glossy surfaces, and the probe's split sum assumes N = V = R, so in a contact band the traced sample over-subtracts by up to 15 % where the real lobe stretches toward the casters (owner budget 0.20) → A6's contact rows, the change declaration (RLT-CNT-002), A11, A13. One more ray per exterior probe pixel at tiers 1–3 |
| 13 | The NIF authors a specular mask and nothing else for the surface (no environment map, glossiness 10, white specular); what the original FO3 and FNV shaders draw from that alpha is V16 | The mask also sets roughness (0.85 → 0.45 at mask 1) and metalness (0 → 0.30 at mask 1) per texel for route `legacy_no_signal` (RLT-IBL-012, RLT-IBL-013; constants frozen 2026-12-06, Q11) | The keyword classifier's neutral pair for masked materials; it stays for unmasked texels and for every other route | Measured at the Phase 4b exit: masked surfaces read darker, not shinier, in `final` at tier 0, because metalness removes diffuse that the new lobe does not return (revs 69–70); the owner accepted that look on 2026-12-06 (rev 71). Clothing, leather and skin with bright masks could still read plastic or chrome-like → RLT-IBL-013's cap keeps every derived texel a dielectric, RLT-IBL-014 holds every other route, A20's control regions and A11 under a change declaration (RLT-CNT-002) check them, and RLT-IBL-008's F1 flags any dielectric below roughness 0.2 |

---

## 7. Per-game scope and acceptance

### 7.1 Per-game scope

Every requirement is downstream of the translation boundary: lights enter
through `LightSource::from_legacy_world_units`, sky and sun through EXAL's
`SkyParamsRes`, ambient through `CellLightingRes` / `DalcCubeYup`. The
per-game differences this PRD touches — which ambient input a cell has, the
sun's angular radius, the translated roughness and metalness — are resolved
in those translate steps; no shader branches on the source game
([CLAUDE.md invariants](../../CLAUDE.md#architecture-invariants)). What
each title loads is the ROADMAP
[compatibility matrix](../../ROADMAP.md#compatibility-matrix)'s "Verified
content" column, linked rather than restated;
[game-compatibility.md](../engine/game-compatibility.md#per-game-support-detail)'s
tier headings lag it (Oblivion is still filed under "cell loader pending").

Wave 0 is the game-free Cornell scene: every reference gate and every
threshold lives there. "In scope" for a game title means declared-change
gates and probes (A9–A13), not a reference comparison (RLT-NG-009). A13
(cost and settled tier) runs on the Wave 1 benchmark scenes only; Wave 2
titles get A9 and A11 (owner, 2026-12-05).

| Game | In scope | Why / wave |
|---|---|---|
| Oblivion | yes | Wave 2: interior and exterior load; XCLL flat ambient input exercises RLT-GI-005 |
| Fallout 3 | yes | Wave 2: shares FNV's ESM path and inputs |
| Fallout: New Vegas | yes | Wave 1: reference title; Prospector Saloon probe (`renderer-eval-fnv.sh`) and benchmark scene |
| Skyrim (LE / SE / AE) | SE / AE yes; LE no | Wave 1 (SE): DALC input and the WhiterunBanneredMare benchmark scene. LE is parse-only at HEAD and inherits this when its cell path lands |
| Fallout 4 | yes | Wave 1: MedTekResearch01 and Dugout Inn benchmark scenes; BGSM-driven metalness feeds T9 and RLT-IBL-008 |
| Fallout 76 | no | No cell loader; nothing is lit |
| Starfield | yes | Wave 2: walkable Cydonia interior; metric-unit normalisation at import ([backbone](../engine/physical-lighting-backbone.md#runtime-contract)) |

RLT-IBL-012 is in scope for Fallout 3 and Fallout: New Vegas first (the
owner's request, 2026-12-06; the first measurement is FNV). Oblivion and
Skyrim SE reach route `legacy_no_signal` through the same translate step.
V14 (rev 61) keeps them out: Oblivion's route has no normal map to read
(99.7 % of its shapes), and Skyrim SE has 5,736 shapes whose normal alpha is
flat 255, which RLT-IBL-012 would read as a full mask over the whole surface,
so it needs its own rule before it is added through a revision row;
Fallout 4 and Starfield author their material values (`bgsm`) and are not
touched (RLT-IBL-014).

### 7.2 Acceptance

A gate passes when its command exits 0 and its metric is within the
threshold (RLT-REF-006); a report passes when its numbers are published.
Cornell scenarios need an RT-capable Vulkan device and a display or Xvfb,
no game data, plus a locally rendered reference where marked. Game
scenarios need the user's own installed data; no game file is checked in.
Renders of game content are checked in as evidence, as
[LEGAL.md](../../LEGAL.md) allows for screenshots.

| # | Scenario | Kind | Command | Data | Requirements |
|---|---|---|---|---|---|
| A1 | Parked penumbra converges (existing) | self-consistency | `cargo test -p byroredux --test cornell_rt_oracle -- --ignored cornell_parked_penumbra_converges_at_one_shadow_ray` | none | regression only |
| A2 | Penumbra width | report pending a budget | `scripts/m-light-gates.sh --gates A2` (local-light and sun rungs) | none + reference | RLT-SHD-001, RLT-SHD-003, RLT-SHD-007 |
| A3 | Penumbra under camera motion | gate (direct-light self-consistency) | `scripts/m-light-gates.sh --gates A3` (moving vs parked at the same pose, with age-matched held controls and paired sampling seeds); `--gates SHD-005,SHD-006` publish the reservoir-cap bias and the `final` γ = 1.5 / 1.0 pan beside it | none | RLT-SHD-002; RLT-SHD-005 and RLT-SHD-006 (reports) |
| A4 | Filter bands and thin rod | gate (visibility error, thin rod pending a budget) | `scripts/m-light-gates.sh --gates A4` | none + reference | RLT-SHD-003, RLT-SHD-004, RLT-SHD-009 |
| A5 | Contact bands | gate (visibility error) | `scripts/m-light-gates.sh --gates A5` (block, cube, plank, normal-mapped floor, alpha-tested caster, skinned proxy mid-animation in the RLT-REF-017 mode). The flat-floor plank is report-only (`--cornell-reference contact-flat`, RLT-SHD-012). | none + reference | RLT-CON-001…003, RLT-CON-006…008, RLT-SHD-012, RLT-REF-017 |
| A6 | Sky IBL energy | gate | `scripts/m-light-gates.sh --gates A6` (probe-only sky rung, L5 sweep, specular-only and Lambertian probes; the `contact-sky` rung's contact bands and open-floor control, RLT-IBL-004, rev 49). The time-of-day step is the renderer test `the_sky_probe_bakes_every_frame_from_that_frames_composite_parameters` (owner, rev 49): the probe re-bakes every frame before the geometry pass from that frame's composite sky, so the lag is zero frames by construction | none + reference | RLT-IBL-001…004, RLT-IBL-007, RLT-REF-021 |
| A7 | GI deficit | report (gate once Q5's mechanism lands, RLT-GI-003) | `scripts/m-light-gates.sh --gates A7` on the Lambertian `--cornell-reference lambert-box` rung: tiers 0–3 pinned, plus the clamp off (`--rt-test-no-gi-clamp`) and the RT-LOD gate off at tier 3; deficit, mean and 95th-percentile relative error per region with both sides' floors in the RLT-REF-004 manifest. The bounded path's tier floor is pinned by `bounded_path_lights_two_diffuse_vertices_at_tiers_two_and_three` and its ceiling by `bounded_path_preserves_the_accepted_segment_and_diffuse_budgets` (both `cargo test -p byroredux-renderer`); the box-rung coverage of RLT-GI-012 is the RCG PRD's RCG-VAL-001, which has no runner command at HEAD on 2026-12-05 (`--gates RCG-COV` measures RCG-VAL-002 on game content) | none + reference | RLT-GI-001, RLT-GI-002, RLT-GI-003, RLT-GI-006, RLT-GI-010, RLT-GI-011, RLT-GI-012 |
| A8 | Traced share free of SSAO | gate | `scripts/m-light-gates.sh --gates A8`: the `traced_share` view with and without `DBG_DISABLE_AO` (`0x800`) on the box rung | none | RLT-GI-004, RLT-GI-009 |
| A9 | Material translation and anchor luminance | report | `--material-dump <tsv>` on a bench run (`scripts/m-light-baselines.sh` runs it for the Wave 1 scenes) and `scripts/check-render-anchor.sh` on linear captures, HEAD vs the pre-IBL anchor | FNV, Skyrim SE, FO4; Wave 2 titles with an install from Phase 5 | RLT-IBL-008, RLT-IBL-009, RLT-IBL-014 |
| A10 | Real-content bounce | report | the `scripts/renderer-eval-fnv.sh` pose, `DBG_VIZ_GI_BOUNCE` view against its no-GI-ray control ([commands](../audits/MLIGHT_gi007_floor_2026-12-05.txt)): the share of floor-mask pixels above the control | FNV | RLT-GI-007 |
| A11 | Content non-regression against declared changes | gate | engine `--bench-frames 300 --bench-hold` (release with `BYRO_DEBUG_SERVER=1`) at the pinned bench pose, linear `final` capture compared with the anchor captured at step 4 of the current phase's entry (§9), under the phase's change declaration (`scripts/m-light/content.py compare --anchors <dir> --capture <exr> --scene <name> --declarations <tsv>`), plus the entry-time check against the previous phase's exit capture (RLT-CNT-001); the filtered-direct `r.shadowfilter off` / `on` pair and one exterior terrain-contact capture published as reports | each Wave 1–2 title's benchmark scene with an install, one exterior | RLT-CNT-001…005, RLT-SHD-009 on content, RLT-CON-009 (report), RLT-PERF-001 bracket |
| A12 | Portal-sky escape | report | `docs/smoke-tests/m-light-portal-sky.sh` (a Show Sky interior held open, the exposure pinned, `indirect_only` and `traced_share` at noon, midnight and noon again, control and build) | FO4 `DBTechHighSchool01` (rev 48: FNV has no Show Sky interior; Skyrim SE `AbandonedShackInterior` and FNV `NellisHangar1` measured and cannot discriminate) | RLT-IBL-006, RLT-CNT-004 |
| A13 | Cost and settled tier | gate | `scripts/m-light-baselines.sh` (settled tier, pinned-tier frame time) and the `bench:` brackets (RLT-PERF-001), per ROADMAP methodology | Wave 1 benchmark scenes' games | RLT-PERF-003…006, RLT-CNT-004 |
| A14 | Moving blocker | self-consistency gate (temporal error) | `scripts/m-light-gates.sh --gates A14` (`renderer-stepped`, `--bench-camera static`, the blocker on the bench clock; excess over the held control from frame 80, both seeds) | none | RLT-SHD-010, RLT-SHD-011 |
| A15 | Calibration and materials | gate | test `cornell_calibration_and_material_rungs` in `byroredux/tests/m_light_gates.rs` (runs `scripts/m-light-gates.sh --gates A15`): calibration ratio 1 per emitter kind over the plane and a 3 × 3 constancy grid, each kind from the phase that first uses it; the Lambertian flat planes at three view angles from Phase 1a, the normal-mapped plane from Phase 3; the specular rows (`--gates A15-SPEC`, the `materials-spec` rung, multiple-scattering compensation off) from Phase 4 | none + reference | RLT-REF-008, RLT-REF-010, RLT-REF-014, RLT-IBL-011 |
| A16 | Closure | gate | test `cornell_components_sum_to_total` in `byroredux/tests/m_light_gates.rs` (`--gates A16`): SVGF bypassed (`DBG_DISABLE_SVGF`), `final` unjittered (`--rt-test-no-jitter`) and read before TAA; SVGF's energy change and the B10G11R11 storage cost reported | none + reference | RLT-REF-011, RLT-REF-018, RLT-REF-020 |
| A17 | Sun counted once | gate | `scripts/m-light-gates.sh --gates A17` on the `sky-sun-plane` rung (linear `final`, SVGF bypassed, no jitter; rev 43) | none + reference | RLT-IBL-010, RLT-REF-012, RLT-REF-019 |
| A18 | Apparatus cost | report | `scripts/m-light-gates.sh` prints its wall-clock at the end of every run; `--cold` empties the reference cache first. RLT-REF-016 requires the temporal gates' parked engine captures in that time from Phase 3 | none | RLT-REF-015, RLT-REF-016 |
| A19 | Far-field sun visibility | gate (engine self-consistency) | `scripts/m-light-gates.sh --gates CON-004 --profile release` on the `far-sun` rung: a near caster darkens through the traced shadow, a far caster darkens through the screen-space term without brightening any pixel by more than 2<sup>−10</sup>, an off-screen caster and `DBG_DISABLE_DIRECT_SHADOWS` change nothing; the pass's GPU bracket reported | none | RLT-CON-004, RLT-PERF-001 |
| A20 | Legacy specular-mask materials | report | by hand, no script: the two poses, controls and flags of the [A20 setup](../audits/MLIGHT_phase4b_a20_and_v15_record.md#a20-setup); `final`, `roughness`, `metalness` and `--material-dump`, HEAD against the `7f7d97e67` anchors | FNV. The FO3 pose due at the Phase 4b entry was never named: **owed** | RLT-IBL-012…020, RLT-CNT-004 |

**A13 exterior sky-probe ray (#7370).** The ray runs at quality tier 1 and
above. Tier 0 uses SSAO. The cost comparison that settled it is recorded in
[the A13 sky-probe ray record](../audits/MLIGHT_a13_sky_probe_ray_2026-12-02.md).

### 7.3 Where the gates run

| Gates | Where | When | Cross-GPU |
|---|---|---|---|
| A2–A8, A14–A19 | `rt-correctness.yml`, `m-light` option, on the RT development machine until a `byroredux-rt` runner exists (RLT-OPS-001), against cached references unless a cache key changed (RLT-REF-015) | Every phase exit; before a release that changes a shader | Thresholds fixed on the reference GPU; other GPUs report-only (RLT-OPS-002) |
| A9–A13 | Local, with the user's game data | Every phase exit | Reference GPU only |
| A20 | Local, with the user's FNV data, by hand | Phase 4b exit (run in rev 70) | Reference GPU only |
| A1 | `rt-correctness.yml`, `cornell` option (existing) | As today | As today |

---

## 8. Metrics

The per-term readings and settled tiers live in ROADMAP's
[Lighting fidelity](../../ROADMAP.md#lighting-fidelity-m-light-prd) section,
added at the Phase 1b exit; frame-time costs
stay in the bench table itself. The other metrics (calibration check, clamp
bias, SVGF energy change, content change, pass cost, gate run time and
derived-map bytes) live
in the checked-in records under `docs/audits/` (RLT-OPS-001). Every gate metric is published with its
noise floor and threshold (RLT-REF-004). This section defines what is
counted. Every metric below except noise floor, settled tier, pass cost,
gate run time and derived-map bytes is an **image metric**: it is computed from a capture.

| Metric | Definition | Granularity |
|---|---|---|
| Penumbra width error | \|raster width − reference width\| ÷ reference width, §2 penumbra width, fitted on the filtered direct view's visibility | per rung, per profile line, per tier |
| Temporal error | §2 definition: the moving run's error against the parked, converged capture, minus the age-matched held control's, worst across the paired seeds; penumbra region (A3 on `direct_only`, A14 on `final`); the worst excess over the motion, and the values at 1, 4 and 16 frames after the stop | per rung (camera pan, moving blocker), per tier |
| Filter band error | Visibility error (§2) in the lit-side and umbra-side bands and across the thin rod's shadow | per band, per tier |
| Contact error | Visibility error (§2) over each caster's contact band | per caster, per tier |
| Sky IBL energy error | Sky specular and sky diffuse luminance error vs reference (§3.4) | per roughness, per dielectric / conductor, per component |
| Sun energy error | Linear `final` vs reference on the unoccluded plane | per scene |
| GI energy deficit | §2 definition on Lambertian-only rungs, with its relative error distribution | per region, per tier, clamp on / off |
| Clamp bias | Luminance-integral delta, `RESERVOIR_W_CLAMP` on vs off | per scene |
| Calibration check | Calibration ratio *c* (§2, RLT-REF-010): engine ÷ reference on an export scaled by *k*<sub>exp</sub>, 1 within the floor | per emitter kind, per renderer version, per GPU |
| Noise floor | §2 definition; frozen value, re-measured value and their ratio against the drift margin | per metric, per rung, per side |
| SVGF energy change | Region luminance with SVGF on minus SVGF bypassed (RLT-REF-011), handed to M54 | per region |
| Content change | Linear-capture change vs the anchor captured at the current phase's entry, declared and undeclared (RLT-CNT-001) | per scene, per tile (mean and 95th percentile) |
| Settled tier | §2 definition, with tier oscillation | per benchmark scene |
| Pass cost | `bench:` bracket milliseconds for each new pass with the tier pinned (RLT-PERF-004); per-phase and cumulative totals | per benchmark scene |
| Gate run time | Wall-clock of one full reference-gate run, cold and warm cache (RLT-REF-016) | per run |
| Derived-map bytes | Resident bytes of the derived specular-mask pairs ÷ full size of their source normal maps (RLT-IBL-018) | per scene |

---

## 9. Delivery sequence

Phases are ordered by what they unblock: decisions and designs first;
then the apparatus the first term needs, proven before any number is
published (1a); then the global baselines (cost, settled tier, material
dump, content anchors) (1b); then the mechanisms, one term at a time,
starting with the L4 slice that proves the pipeline end to end (Q10).
Each piece of apparatus is built in the phase that first uses it, and
each RLT-EXP request blocks only that phase (§5.9).
This PRD depends on M51 for these things only: the exporter (PTR-VAL-004)
and the EXR writer (PTR-OUT-001), which M51 files as their own Phase 1
issues ahead of its progressive reference and which every phase from 1a
on needs; M51's acceptance of each RLT-EXP request before the phase that
consumes it; its Q5 renderer choice; and its progressive reference, for
RLT-REF-005. Since rev 38 the radiance cache Q5 adopts comes from the
[Radiance Cache and GI Coverage PRD](radiance-cache-gi-coverage.md)
(#7069), not from M51; L4's exit at S3 waits on it.

**Phase entry (Phases 2–4).** Every mechanism phase opens the same way,
before it changes the renderer:
1. build the apparatus the phase is the first to use, as listed under it;
2. run the phase's gates against the renderer as it stands, publish the
   term's baseline and combined floor into the Lighting fidelity table,
   which makes the term S2, and freeze the floors (RLT-REF-006);
3. the owner writes the term's bias budget, drift margin and rationale
   into the threshold table, or declares the term done (Q6);
4. run A11 against the previous phase's exit capture, settle any
   outside change through RLT-OPS-004, capture the phase's content
   anchors, and check in the phase's change declaration (RLT-CNT-001,
   RLT-CNT-002).

Mechanism work starts only after step 4.

**Phase 0 — Decisions, verify items and designs (no engine code).**
Resolve Q1–Q10, citing M51's Q5 for the renderer. Write the penumbra-aware
filter design from published descriptions (RLT-SHD-003) and the rung
subsection of the exporter design (rung content, the RLT-REF-008 mapping
table, the §3.4 recipes in the chosen renderer's terms). Close every verify
item in the table below. Exit: every §10 item marked
**Decided**, every V item closed or filed as an issue, and both designs
checked in.

| # | Verify | Settled by |
|---|---|---|
| V1 | The external renderer's inverse-square and finite-cone emitters (RLT-REF-002) | Closed in rev 8: `point` is a delta; `sphere` + `area` is finite and cone-sampled; `directional` is a delta at 3.9.1, `angle` on master only (RLT-REF-002) |
| V2 | Its licence terms for output images (RLT-REF-003) | Closed in rev 8: BSD-3 plus Enhancements; silent on rendered images (RLT-REF-003) |
| V3 | Whether a blocker distance fits the reservoir (RLT-SHD-003) | Closed in rev 8: as an f16 in the free high half of `directUnshadowed[].y` (RLT-SHD-003) |
| V4 | Whether camera jitter is off for debug views under `--upscaler taa` (RLT-SHD-001) | Closed in rev 5: off (`taa_jitter_gate`, `context/assemble_camera_and_lights.rs`) |
| V5 | Whether the Cornell builders can spawn an alpha-tested material (RLT-CON-008) | Closed in rev 8: yes, through `Material` fields and `register_rgba`, no renderer change (RLT-CON-008) |
| V6 | Whether the engine can light a probe by a uniform environment (RLT-REF-014) | Closed in rev 8: yes, with new exterior-sky set-up code (RLT-REF-014) |
| V7 | The `envBRDFApprox` constants (RLT-IBL-001) | Closed in rev 8: they match Karis 2014 exactly (RLT-IBL-001) |
| V8 | The other titles' shadow INI settings (§6 row 1) | Closed in rev 8 for §6 row 1: setting names from the shipped preset INIs; their meanings are unverified and not needed by the row (§6 row 1) |
| V9 | Whether `renderer-stepped` advances animation to a bit-identical skinned pose per frame (RLT-REF-017) | Closed in rev 15 (#6605): yes — the existing mode is the RLT-REF-017 mode; drawn frame F is clip time (F + 1) / 60 s, and two runs export byte-identical posed meshes (RLT-REF-017) |
| V10 | Whether the directional light's intensity can be zeroed independently of `dome.sun_dir.w` (RLT-REF-019) | Closed in rev 8: no — one source feeds both; the switch is new code (RLT-REF-019) |
| V11 | Whether `specular_strength` 0 removes every specular contribution (RLT-GI-010) | Closed in rev 8: no — the GI walk keeps a GGX lobe and (1 − F) weights; a Lambertian switch is needed (RLT-GI-010) |
| V12 | The BGSM smoothness-to-roughness conversion (RLT-IBL-008 F3) | Not verifiable from the cited source; filed in rev 8 as #6606 (Phase 4) |
| V13 | Whether the reference renderer's rough conductor and dielectric BSDFs model multiple scattering (RLT-REF-008) | Closed in rev 8: none does; engine runs `DBG_DISABLE_MULTISCATTER` (RLT-REF-008) |
| V14 | Per title, how many `legacy_no_signal` materials carry a specular mask, the mask's histogram, and the split by texture path into clothing, skin, hair, weapons, architecture and vehicles (RLT-IBL-012, RLT-IBL-014) | Closed in rev 61 (#7784, [census](../audits/MLIGHT_v14_mask_census_2026-12-06.tsv)): most of the FNV and FO3 route's shapes carry a varying normal alpha; Oblivion's route has no normal map to read; Skyrim SE has shapes flat at 255 that would read as a full mask (§7.1). Figures and the rev 65 high-mean check: [record](../audits/MLIGHT_phase4b_a20_and_v15_record.md#v14) |
| V15 | Whether the texture registry can hold a texture derived at run time from another texture's decoded alpha under M39 streaming and the memory-residency caps (RLT-IBL-015) | Closed in rev 62 (#7785), corrected in rev 63: yes, as an ordinary texture shared through the DDS queue; the byte cap needed a decision (Q12). Detail: [record](../audits/MLIGHT_phase4b_a20_and_v15_record.md#v15) |
| V16 | How the original Fallout 3 and Fallout: New Vegas shaders use the normal-map alpha (§6 row 13) | Filed in rev 60 as #7786. Rev 75: xEdit's TXST definitions name `TX01` "Normal Map / Specular" and a "No Specular Map" flag, and the GECK wiki's TextureSet page agrees (§2), so the alpha is the specular map; whether the shader reads the alpha as specular strength, and what a cleared flag draws, stay open, so §6 row 13 states only what the NIF authors |

**Phase 1a — Apparatus for L4 and the global checks, proven.** Depends
on M51's exporter and EXR-writer issues and on the acceptance of
RLT-EXP-005 and RLT-EXP-006, not on M51's Phase 1 exit. Ships the rung
content for the L4, calibration, material and closure rungs
(RLT-REF-001, RLT-REF-009), inverse-square emitters (RLT-REF-002),
*k*<sub>exp</sub> for every emitter kind on paper and export-time
emitter scaling (RLT-REF-010), the point calibration rung, the material
mapping for flat planes (RLT-REF-008) and their validation rung
(RLT-REF-014), the seed offset (RLT-REF-013), linear captures
(RLT-REF-007), the SVGF bypass, the unreconstructed `final` and the
closure rung (RLT-REF-018, RLT-REF-020, RLT-REF-011), the traced-share
view (RLT-GI-009), the Lambertian L4 rungs (RLT-GI-010), the reference
cache (RLT-REF-015), the manifest columns (RLT-REF-004) and the
`m-light` workflow option (RLT-OPS-001). No term baseline is published
in this phase. Exit: A15 gives a calibration ratio of 1 for point
emitters and passes on the flat planes, A16 closes, and A18 publishes
the cold and warm gate run times.

**Phase 1b — Global baselines.** RLT-GI-001's pin; the RLT-GI-007 probe
re-captured; A9 published with the RLT-IBL-008 flags, after which the
material-class route list is closed (§2); A13 published, which fixes each
benchmark scene's settled tier and the pinned-tier frame time that
RLT-PERF-004 and RLT-PERF-006 measure against; the content anchors for
RLT-CNT-001 captured. Exit: the Lighting fidelity table exists in
ROADMAP with its cost and tier rows; each term's row is filled at that
term's phase entry.

**Phase 2 — GI energy (the L4 slice, Q10).** Entry apparatus: none
beyond Phase 1a. Entry baseline: A7 and A8. Then RLT-GI-004, RLT-GI-005
per Q2, RLT-GI-011 and RLT-GI-012 (added at the entry, rev 13), and
RLT-GI-007 on content; the Q5 mechanism for RLT-GI-003 (with
RLT-GI-008, which waits for the cache the RCG PRD builds, rev 38), so
RLT-GI-003 may stay open after this phase exits. At the exit (rev 14)
RLT-GI-004 and RLT-GI-011 shipped. RLT-GI-005 waits on Q2's amended
decision, and RLT-GI-012 waits on the Q5 cache, both by owner decision.
The exit held at rev 16 (`docs/audits/MLIGHT_phase2_exit_metadata.txt`). Exit: A8 passes, A7
publishes the deficit at every tier and passes at its threshold once the
Q5 mechanism lands, A10 is re-published, A11 passes under the phase's
change declaration, and A13 shows the phase within its Q8 ceiling.

**Phase 3 — Shadows and contact.** Entry apparatus, consuming
RLT-EXP-001, RLT-EXP-002 and RLT-EXP-004: the filtered direct view
(RLT-SHD-009); the pan hold segment and the moving-blocker path
(RLT-SHD-002, RLT-SHD-010); the animated bench mode (RLT-REF-017); the
normal-map convention and the normal-mapped validation plane
(RLT-REF-008, RLT-REF-014); the sun as a distant emitter and its
calibration rung (RLT-REF-010); and the penumbra, contact and
moving-blocker rungs. Entry baseline: A2–A5 and A14, with RLT-SHD-005 and
RLT-SHD-006 published. Then RLT-SHD-003 (penumbra-aware reach),
RLT-SHD-007 per Q3, RLT-SHD-004, RLT-SHD-010, RLT-SHD-012, RLT-CON-001…003 and
RLT-CON-006…008, and RLT-CON-004 if Q4 takes Alternative A. Exit: A2–A5
and A14 pass at their thresholds, A11 passes under the phase's change
declaration, and A13 shows the phase within its Q8 ceiling. Closed in rev
41 (owner, 2026-11-20): A11 judged against the re-anchored entry and A13 by
the brackets the phase adds, with the outside residue accepted under
RLT-OPS-004 ([evidence](../audits/MLIGHT_phase3_exit_2026-11-20.md)). A2 and A4's thin
rod have no budget, so L1 is S2, not S3 (rev 53, correcting rev 51).

**Phase 4 — Sky IBL.** Entry apparatus, consuming RLT-EXP-003: the
sun-free analytic environment export (RLT-REF-012); the sky-only switch
and the probe-only rung (RLT-REF-019, RLT-REF-021); and the environment
calibration rung (RLT-REF-010). Entry baseline: A6 and A17. Then
RLT-IBL-008's flagged classes resolved first, then RLT-IBL-001…004,
RLT-IBL-010, RLT-IBL-011 (added at the entry, rev 44) and RLT-IBL-006. Exit: A6 and A17 pass, A9 is re-published
with no unresolved flag, A12 passes on one Wave 1 title, A11 passes under
the phase's change declaration, and A13 shows the phase within its
ceiling. Closed in rev 50 (#6604, owner, 2026-11-22) on rev 49's evidence:
A6 and A17 pass ([exit gates](../audits/MLIGHT_phase4_exit_gates_A6A17_2026-11-22.tsv)),
A9 is re-published with F3 at 0, A12 is published, A11 passes under the
phase declaration and A13 is within every ceiling. After the exit, #7268
moved the GI escape's aperture test into render-origin space, #7269 kept
authored-cubemap materials out of the traced sky occlusion, and `4adcb79b4`
made helper lanes skip that ray (no pixel changes).

**Phase 4b — Legacy specular-mask materials (rev 58; Q11 decided).**
Entry: V14 closed (rev 61); V15 closed (rev 62) and V16 filed; the byte cap decided (Q12, rev 63); A20's anchor captured (rev 66; RLT-CNT-001,
step 4 of the phase entry; the Wave 1 and A20 anchors, rev 69); the phase's change
declaration [committed](../audits/MLIGHT_phase4b_declaration.tsv) before the
code (RLT-CNT-002, rev 69): every tile a spike of the derivation moved on the
two A20 poses and Prospector, darker only, which is the three bikes and also
every other masked surface in those frames, with the controls (the saloon
walls, GSEasyPete's skin, Skyrim SE, Fallout 4 and the synthetic scene) declared
unchanged within the floor. Then RLT-IBL-013's
derivation with its unit test, RLT-IBL-015's shared derived-map cache, the
route in the dump (RLT-IBL-012) and A20. No shader changes. Exit: A9 is
re-published with `legacy_mask_map` per title in scope and no other route
moved (RLT-IBL-014); A20 is published with the `final`, `roughness` and
`metalness` captures; A11 passes under the declaration on every Wave 1
title with an install; A13 is within its ceilings; and the owner has judged
the A20 captures against the controls. Closed in rev 73 (#7787,
2026-12-06) on the evidence of revs 70–73. No A2–A8 / A14–A19 manifest was
checked in for this exit beyond rev 73's A5 run, although RLT-OPS-001
requires one at every phase exit, and A10 and A12 were not re-published
(§7.3): **owed**, closed at Phase 5's exit.

**Phase 5 — Waves and cross-check.** Depends on the
[RCG PRD](radiance-cache-gi-coverage.md) (#7069) for L4 at S3: RLT-GI-003
and RLT-GI-012 close only with its cache. Entry names one scene per Wave 2
title with an install (RLT-CNT-001), needs the owner's A2 and thin-rod
budgets (L1 cannot reach S3 without them), and re-measures RLT-GI-005 with
the cache. Wave 2 titles go through A9 and A11, not A13 (owner,
2026-12-05); RLT-REF-005 once M51's progressive reference ships. Exit: all
four terms S3 (or L4 at S2 under Q5 Alternative B, §3), RLT-GI-005 shipped
or re-decided by the owner, A11 passes on every Wave 1 title and on every
Wave 2 title with an install, and A13 shows the milestone within its
RLT-PERF-006 total on the benchmark scenes. The exit also closes what
earlier phases left open (rev 74; rev 75 adds rows; revs 76, 77 and 80
remove RLT-CNT-005's, RLT-IBL-015's and RLT-IBL-019's):

| Open item | State at HEAD on 2026-12-09 |
|---|---|
| RLT-OPS-001 | The `m-light` workflow runs A15 and A16 only |
| Phase 4b's exit manifest (RLT-OPS-001, §7.3) | Not checked in |
| RLT-IBL-009 | No mean-luminance report |
| RLT-SHD-005, RLT-SHD-006 | No result published |
| RLT-REF-016 | Only Phase 1a's run time is published |
| RLT-IBL-012 | No A11 run against the rev 78 declaration (height-mapped materials) |
| RLT-IBL-014 | No per-route comparison of the Wave 1 scenes other than the A20 ring and the interior pose |
| RLT-IBL-018 | No resident-byte reading of the A20 ring |
| RLT-IBL-020 | No A13 reading of the benchmark scenes other than Prospector for Phase 4b |
| RLT-CNT-004 | A20 records no streaming value; no engine run of the pinned A11, A12 or A13 harness is recorded |
| A20 | No FO3 pose or capture |

---

## 10. Decisions required

Each needs the project owner. The recommendation is the first option.

1. **Q1 — Whether M-LIGHT's reference is external.** Recommended: yes — the
   converged reference is rendered by the external offline renderer M51's
   Q5 adopts
   ([path-tracing-reference-mode.md §10](path-tracing-reference-mode.md#10-decisions-required);
   recommended there: Mitsuba 3, alternative pbrt-v4), fed by M51's
   exporter (PTR-VAL-004) with this PRD's rung content (RLT-REF-001),
   because it shares no shader code with the engine and so cannot share its
   bugs. The renderer is M51's decision and is cited here, not reopened.
   Consequence: only Phase 0 is independent of M51. Every later phase
   waits for M51's exporter and EXR-writer issues (through Phase 1a), and
   each waits for M51's acceptance of the RLT-EXP requests it consumes
   (§5.9). None waits for M51's progressive reference or its Phase 1
   exit, and the ROADMAP M-LIGHT row's "Depends on: M51" must say so on
   approval. Alternative A: M51's
   progressive reference; consequence: Phases 1a–4 wait for M51's Phases
   1–2, and the reference reuses the engine's own BSDF and visibility code,
   so a shared defect passes until PTR-VAL-002 catches it on the parity
   scene, which has no point or directional emitters (§3.4). Alternative B:
   the engine's own parked accumulation at tier 3; consequence: no new
   tool, but the two-bounce cap and the luminance clamp are baked into the
   "reference", so RLT-GI-003 and RLT-GI-006 cannot fail.
   **Decided** (2026-11-02): the recommendation — the external Mitsuba 3
   reference fed by M51's exporter. The owner also authorised building
   M51's exporter (PTR-VAL-004) and EXR writer (PTR-OUT-001) as their own
   stand-alone issues under M51's IDs, with Mitsuba 3 installed as a
   developer tool, never an engine dependency.
2. **Q2 — Interior authored ambient against traced GI.** Recommended:
   cross-fade as exteriors do — authored ambient enters only through the
   untraced share and through rays that escape (`pathEnvironmentRadiance`
   already returns it), so the bounce share is not counted twice;
   consequence: interiors lit mostly by ambient get darker, and Phase 2 has
   to show it on the benchmark scenes before it ships. Alternative: keep
   the addition; consequence: interiors keep today's look, and nothing
   holds interior ambient to a reference, since reference rungs carry no
   ambient (RLT-REF-009).
   **Decided** (2026-11-02): the recommendation — cross-fade, authored
   ambient through the untraced share and escaped rays only. Amended by
   the owner at Phase 2 (2026-11-02, rev 14): the cross-fade is deferred.
   Measured before it shipped, it darkened Whiterun by a median of 26 %
   and by up to 79 % per tile, which is more change than the phase
   declared or meant. RLT-GI-005 stays open, and the addition ships
   unchanged. Revisit point (owner, 2026-12-05, rev 53): re-measure at Phase 5
   entry, once the radiance cache lands.
3. **Q3 — The sun's angular radius.** Recommended: the physical value (≈
   0.0047 rad, RLT-SHD-007) for the exterior sun, and 0.020 rad kept for
   interior XCLL directional keys, which have no physical source; set in
   the EXAL translate step. Consequence: sharper exterior shadows and
   narrower penumbrae for the filter and TAA to hold, and a sun penumbra
   rung that needs a close-up camera on the shadow edge to reach a
   10-pixel penumbra (RLT-SHD-001). Alternative: keep 0.020 rad everywhere; consequence:
   today's look, and the reference scene must use the same inflated cone,
   so the gate measures transport, not realism.
   **Decided** (2026-11-02): the recommendation — the physical radius for
   the exterior sun, 0.020 rad kept for interior directional keys, set in
   the EXAL translate step.
4. **Q4 — Sun shadows past the shadow fade.** At HEAD every TLAS caster is
   traced inside `SHADOW_FADE_END`, and distant-LOD blocks up to
   `LOD_SHADOW_CASTER_DISTANCE` are already TLAS casters (T6), so the
   far-field gap is the fade distance, not missing casters; and
   [distant-lod-completion.md](distant-lod-completion.md) makes no shadow
   promise (RLT-NG-008). Recommended: neither PRD fixes it in this
   milestone; the gap stays recorded in RLT-NG-008 and is raised with the
   M35 PRD's review so the owner accepts it there or moves it into M35.
   Consequence: receivers past 12 000 world units stay unshadowed.
   Alternative A: a Bend-style screen-space term for the sun beyond the
   fade (RLT-CON-004), designed from Bend's published description only;
   consequence: one more pass and screen-space artefacts (off-screen
   casters cast nothing). Alternative B: extend the sun's fade and trace
   distance toward `LOD_SHADOW_CASTER_DISTANCE`; consequence: longer
   directional rays at every tier, bounded by RLT-PERF-002 and measured by
   A13, and no new pass.
   **Decided** (2026-11-02): Alternative A — a Bend-style screen-space sun
   shadow term beyond the fade, built under RLT-CON-004 from Bend's
   published description only, in Phase 3. RLT-NG-008's far-field gap is
   then owned by this PRD for the sun inside the screen; geometry beyond
   the loaded grid stays M35's.
5. **Q5 — How the GI energy tail is closed.** Recommended (as written at
   approval; rev 38 moved the build, see the decision below): publish the
   deficit at Phase 2's entry, then close the tail by reusing M51's hash-grid
   radiance cache (§2; PTR-RT-002, then planned for M51's Phase 5) as the
   bounded path's terminator, with this PRD owning its realtime allocation
   rule (RLT-GI-008, the exception PTR-RT-006 hands over). Consequence:
   RLT-GI-003 closes only after the cache lands; if M51's Q2 had taken its
   no-cache alternative, this would fall to Alternative A or B. Alternative A:
   raise `MAX_DIFFUSE_BOUNCES` with Russian roulette; consequence: more
   rays per pixel on top of the cost #2161 accepted, bounded by the tiers
   and the Q8 ceiling. Alternative B: accept the deficit as the
   raster-mode promise and hold only the PT modes to the reference;
   consequence: RLT-G-004 becomes "published" rather than "bounded", L4
   completes at S2 with its deficit frozen (§3 completion rule), and the
   milestone closes without an L4 reference-quality claim.
   **Decided** (2026-11-02): the recommendation — M51's hash-grid radiance
   cache as the bounded path's terminator; A7 runs report-only
   (RLT-GI-003) until it lands. Revised 2026-11-19 (rev 38, owner): the
   cache is built by the [Radiance Cache and GI Coverage PRD](radiance-cache-gi-coverage.md),
   not in M51's Phase 5.
6. **Q6 — The bias budget of each term.** **Decided** (2026-11-02): the
   recommendation below — the owner writes each term's budget, rationale
   and drift margin (or a done declaration) at that term's phase entry,
   step 3. Each term needs a budget above
   its frozen floor, because raster mode is biased by design and a
   threshold equal to the floor is unreachable. Recommended procedure, the
   same for every term: at the entry of the phase that improves the term
   (§9), after its baseline and frozen floors are published and before
   that phase changes the renderer, the owner writes
   into the threshold table, per term, in the units below:
   - a **bias budget** strictly below the term's entry baseline error
     (above the frozen floor), for a term this phase claims to improve, so the phase's exit cannot be met by the baseline itself;
   - a one-line **rationale** for that budget tied to something outside
     the measurement — a visibility argument (the error at which the term
     is not visible at the capture resolution) or the error a published
     technique reports for the same quantity;
   - a **drift margin** for the term's re-measured floor (RLT-REF-006);
   - or, instead of a budget, a declaration that the term is **done**: its
     baseline is accepted as reference quality, it is S3 from that phase entry, and
     the phase that would improve it drops it.

   Once written, a budget, margin or done declaration changes only
   through a revision row. A later re-freeze (RLT-REF-006, RLT-OPS-004)
   follows RLT-REF-006: the baseline may move, a floor rise beyond the
   drift margin is a budget change with its own rationale, and a term that
   leaves its threshold drops from S3 to S2.

   | Term | Budget expressed as |
   |---|---|
   | L1 penumbra | Relative penumbra width error and filter-band visibility error against the reference; temporal error as two budgets, the maximum during motion and the value at the post-stop frames |
   | L2 contact | Mean and 95th-percentile visibility error over each caster's contact band |
   | L3 sky IBL | Relative energy error (normalised per §2) per roughness and component, and the sun energy error |
   | L4 GI | Energy deficit and its 95th-percentile relative error, per region |

   Consequence: the budgets are informed by measurement but are owner
   decisions on the record, each with a reason that is not "what the
   baseline happened to be", and S3 means something fixed. Alternative A:
   fix numeric budgets now; consequence: no measured basis exists yet, so
   a budget may be unreachable or vacuous and would be revised under
   pressure. Alternative B: threshold equal to the noise floor (rev 2's
   rule); consequence: no biased term can reach S3, so the milestone never
   closes or its thresholds are loosened silently.
7. **Q7 — The tier the promise holds at.** Recommended: S3 is judged at
   tier 3, every term's metric is also published at tiers 0–2, and each
   benchmark scene's settled tier is published beside it (RLT-PERF-005);
   ROADMAP states both, so a reader sees the tier a scene actually runs
   at. Consequence: on a scene that settles below tier 3 the
   reference-quality claim does not describe what is seen there, and the
   published tier says so. Alternative: S3 also at the lowest settled tier
   of any benchmark scene; consequence: the claim describes what players
   see, but L4 at tier 0 has no traced bounce (T11), so it either fails or
   forces Q5 Alternative A's cost into the low tiers. Under either
   option RLT-CON-001 is a stated exception: the contact band sits mostly
   in umbra next to the contact line, so its error should not depend on
   the shadow sample count, and it is held at tiers 1–3 (tier 0 reported).
   **Decided** (2026-11-02): the recommendation — S3 judged at tier 3,
   tiers 0–2 and each scene's settled tier published beside it.
8. **Q8 — The cost ceiling per phase and for the milestone.**
   Recommended: on the reference GPU and on the four game benchmark scenes
   (the Cornell box excluded, its costs reported, RLT-PERF-004): no phase
   may lower any scene's settled tier; the new brackets a phase adds may
   total at most the larger of 5 % of that scene's pinned-tier frame time
   as A13 captured it at Phase 1b (not the ROADMAP bench table, which
   other milestones update) and an absolute floor of 0.25 ms, so a small
   pass is never refused on a fast scene; and all phases together may add
   at most the larger of 12 % of that frame time and the sum of the
   per-phase floors of the phases that add a bracket (RLT-PERF-006), so
   four phases cannot quietly sum to 20 % and the total is never smaller
   than the per-phase rule allows (the floor applies only below 5 ms: on a
   4 ms scene each phase may add 0.25 ms rather than 0.2 ms, and 12 % is
   0.48 ms while three phases at the floor add 0.75 ms, so the total there
   is 0.75 ms). Every figure is measured with
   the tier pinned at the scene's Phase 1b settled tier (RLT-PERF-004),
   and the settled-tier condition is checked separately (RLT-PERF-005). Consequence: the gates cannot be met by spending
   unbounded frame time; a mechanism that does not fit becomes a
   tier-3-only feature or a separate decision. Alternative A: an absolute
   per-phase millisecond ceiling and total; consequence: simpler to state,
   but the same number is generous on a fast scene and tight on
   MedTekResearch01. Alternative B: report only (rev 2's RLT-PERF-003);
   consequence: quality can be bought with unbounded frame time.
   **Decided** (2026-11-02): the recommendation — per phase the larger of
   5 % and 0.25 ms, for the milestone the larger of 12 % and the sum of
   the per-phase floors, no settled-tier drop, Cornell reported only.
9. **Q9 — A converged reference for game content.** Recommended: no — the
   reference gates stay on Cornell, game titles get declared-change gates
   (RLT-CNT) and probes, and ROADMAP says so (RLT-G-006). Consequence: a translation
   defect on real materials is caught only by A9 and A11, not measured.
   Alternative: export one interior per Wave 1 title (Prospector Saloon,
   WhiterunBanneredMare, MedTekResearch01) and gate it like a rung;
   consequence: the exporter and the RLT-REF-008 mapping must cover
   textured legacy materials, alpha, skinning and the authored ambient,
   which is M51's Phase 3 content work, so Phase 5 waits for it.
   **Decided** (2026-11-02): the recommendation — no game-scene
   reference; reference gates stay on Cornell.

10. **Q10 — Which term goes first.** Recommended: an L4 vertical slice —
    after Phase 1b, the first mechanism phase is GI energy (Phase 2):
    RLT-GI-004, RLT-GI-005, the Lambertian rungs and the content probe,
    which exercise the whole pipeline (exporter, calibration, closure,
    linear captures, frozen floors, content declarations) end to end on
    the term the 2026-07-19 FNV probe found weakest, before the shadow and
    IBL phases spend on it. Consequence: RLT-GI-003 itself may stay open
    after Phase 2, until Q5's mechanism lands; the slice proves the
    apparatus, not the closure. Phase 1a builds only what this slice and
    the global checks need, so the slice starts before the shadow and sky
    apparatus exists. Alternative: rev 3's order (shadows, then
    sky IBL, then GI); consequence: the first mechanism phase is the one
    with the most rungs, and a flaw in the apparatus is found after the
    largest phase has built on it.
    **Decided** (2026-11-02): the recommendation — the L4 vertical slice
    is the first mechanism phase.

11. **Q11 — Whether and how a legacy specular mask sets roughness and
    metalness (RLT-IBL-012…015).** Recommended: yes, for Fallout 3 and
    Fallout: New Vegas first, at the translation boundary, with roughness
    0.85 → 0.45 and metalness 0 → 0.30 across the mask (constants frozen
    after A20's captures) and derived maps no larger than the normal maps
    they derive from. Consequence: the bikes and every other masked surface
    in the route gain a visible sheen without becoming conductors, so no F2
    flag and no added traced ray; the constants are the engine's choice,
    recorded in §6 row 13; the route is 78 % of the material instances in
    the sampled ring, so the A11 change declaration is the large part of the
    work, and how many of those carry a mask is V14. Alternative B: the same
    with metalness capped at 0.5; consequence: bare-metal texels read as
    conductors and cast traced reflections (cost in A13), and F2 flags every
    one of them as it flagged the keyword route in rev 47. Alternative C: no
    change, the 0.85 / 0 pair accepted as the neutral for unauthored
    materials as F2 was in rev 47; consequence: rusty and worn metal on every
    FO3 and FNV vehicle and prop stays matte, which the owner asked to change
    on 2026-12-06. Alternative D: a table of asset paths or names that
    receive a metal value; not recommended, since it invents authored data
    and misses every asset whose path carries no word, the classifier's
    existing weakness.
    **Decided** (2026-12-06): the recommendation — a legacy specular mask
    sets roughness (0.85 → 0.45) and metalness (0 → 0.30) per texel for
    route `legacy_no_signal`, Fallout 3 and Fallout: New Vegas first; the
    constants are frozen after A20's captures.
12. **Q12 — The format of a derived specular-mask map (RLT-IBL-018).**
    Found in V15 (rev 62): roughness and metalness each need a map, and two
    `R8_UNORM` maps cost twice a BC3 normal map's bytes. Recommended:
    BC4 maps, built with the engine's own encoder (`terrain-height`'s `bc4`,
    workspace MIT, no new dependency); the pair equals the source's bytes, and
    no shader changes. Consequence: a block holds eight levels between its own
    minimum and maximum, so a derived value is within a few thousandths of
    exact on the bike mask (0.0076 at most, emulated); a harder surface needs
    the encoder to refine its endpoints, which is Phase 4b work if A20 shows
    banding. Alternative B: half the edge in `R8_UNORM`; consequence: half
    the bytes, a coarser mask, no encoder, and the mask's detail is
    lost on a texture whose authored size was chosen for it. Alternative C: one map and a scale
    in the shader; consequence: the same bytes as the recommendation, and a
    shader change in a phase declared without one. Alternative D: restate the
    cap against the maps' actual need; consequence: two maps at twice the
    source, a real cost on a route that is 78 % of the sampled ring's
    instances.
    **Decided** (2026-12-06): BC4 maps. The owner's words: "BC4 maps: exactly
    1.0×. Let's either find a license-compatible or build our own if worth
    it." Found: the engine's own encoder and decoder (V15), so neither is
    needed.

---

## 11. Document map

| Need | Go to |
|---|---|
| The milestone row and its dependency on M51 | [ROADMAP Tier 8](../../ROADMAP.md#tier-8--visual-fidelity-stretch-post-tier-4-horizon) |
| PT modes, external renderer, exporter, EXR writer, the PT-mode use of the radiance cache, PT-mode bounces (the promise; the exporter's design is the next row) | [Path Tracing Reference Mode PRD](path-tracing-reference-mode.md) (§2, §5.5, §5.6, §5.7, §10 Q2 / Q5 / Q6) |
| The exporter's rung subsection: rung content, the BSDF mapping table, *k*<sub>exp</sub>, the Mitsuba recipes | [Path Tracing design §2](../engine/path-tracing.md#2-reference-lighting-rung-subsection) |
| The realtime radiance cache, traced GI on every surface in view, RLT-GI-012's closure | [Radiance Cache and GI Coverage PRD](radiance-cache-gi-coverage.md) |
| Penumbra-aware shadow filter (RLT-SHD-003) | [Penumbra-Aware Shadow Filter](../engine/penumbra-aware-shadow-filter.md) |
| The denoiser this PRD does not gate | [Neural Denoiser PRD](neural-denoiser.md) |
| Distant geometry and its (absent) shadow promise | [Distant LOD Completion PRD](distant-lod-completion.md) |
| Units, emitters, visibility bits, ray budget | [Physical Lighting Backbone](../engine/physical-lighting-backbone.md#runtime-contract) |
| Backbone validation gates and the candle-room reference | [Physical Lighting Backbone § Validation gates](../engine/physical-lighting-backbone.md#validation-gates) |
| ReSTIR, ratio EMA, W clamp, TAA γ, the far-field screen-space sun term | [Shadow Pipeline Trade-offs](../engine/shadow-pipeline-tradeoffs.md) |
| Cornell oracle rungs, debug views, ray probe | [RT Lighting & Material Recovery](../engine/rt-lighting-material-recovery.md) |
| Capture workflow and determinism contract | [Renderer Evaluation](../engine/renderer-evaluation.md#determinism-contract) |
| Sky probe, prefilter, SH, interior portal lane, capture traps | [SKYAL](../engine/skyal.md) |
| Interior ambient inputs | [Cell Lighting](../engine/lighting-from-cells.md) |
| Legacy specular mask → roughness and metalness (RLT-IBL-012…020) | [Material Abstraction](../engine/material-abstraction.md#legacy-specular-mask-maps); the map slots it feeds: [Starfield Material Maps PRD](starfield-material-maps.md) (SMM-PBR-001, -002, -004) |
| Streaming budget, the `render.texture_streaming` default, and where a derived map's bytes are counted (RLT-IBL-018, RLT-CNT-004) | [Texture Streaming PRD](texture-streaming.md) |
| Ground-cover RT boundary | [EXAL Ground Cover §5](../engine/exal-groundcover.md#5-ray-tracing-boundary) |
| SVGF and pass order | [Vulkan Renderer](../engine/renderer.md#svgf-temporal-denoiser) |
| Memory rows for new buffers | [Memory Budget](../engine/memory-budget.md) |
| What each title loads | [ROADMAP § Compatibility matrix](../../ROADMAP.md#compatibility-matrix); tier prose in [Game Compatibility](../engine/game-compatibility.md#per-game-support-detail) |
| Bench methodology, benchmark scenes, reference GPU, the accepted #2161 cost | [ROADMAP § How to run a bench](../../ROADMAP.md#how-to-run-a-bench), [Known Issues](../../ROADMAP.md#performance-and-measurement) |
| Where the RT gates run | `.github/workflows/rt-correctness.yml` |
| Live milestone state and published metrics | [ROADMAP.md](../../ROADMAP.md) |

---

## 12. Revision and review log

| Rev | Date | Change | Review |
|---|---|---|---|
| 1 | 2026-11-01 | First draft | — |
| 2 | 2026-11-01 | Review round 1 folded in: T5 / T6 / T9 / T14 inventory corrections, RLT-REF-002 and RLT-IBL-006 verify items closed from the code, inverse-square reference emitters, linear captures (RLT-REF-007), A8 tool, SIGMA / Karis / CK lighting-template citation precision, per-game tier link, cross-PRD alignment with M51 (shared exporter PTR-VAL-004, external renderer via M51 Q5, hash-grid radiance cache and RLT-GI-008, PTR-RT-007) and with M35 on far-field shadows (RLT-NG-008, Q4) | claude: revise |
| 3 | 2026-11-01 | Review round 2 folded in: §3 split into four gated terms (L1–L4) and a non-gating mechanism inventory, with T6 / T13 / T14 listed as not gated here; S1+ state for self-consistency gates; noise floor separated from threshold, with per-term bias budgets (Q6); component-decomposition contract (§3.4), closure, calibration, material-mapping and material-validation rungs (RLT-REF-008…014); exporter scene content, sun-free environment and seed offset; emissive-free reference rungs; noise floors moved from Phase 0 to Phase 1 and the verify list made a table; scope narrowed to Cornell reference gates plus content non-regression (RLT-G-006, RLT-NG-009, Q9); exporter, EXR writer and renderer choice owned by M51 alone; specular-energy cap replaced by material-translation and anchor reports (RLT-IBL-005 withdrawn, RLT-IBL-008, 009); sun counted once (RLT-IBL-010); contact band and adversarial casters (RLT-CON-006…009); motion measured during and after the pan, moving blocker (RLT-SHD-010, 011); filter gates moved to a filtered direct view after finding that debug views bypass the filter correction (RLT-SHD-004, 009); penumbra-width procedure; clean-room wording replaced by published-descriptions-only; cost ceiling, settled tier and promised tier (RLT-PERF-004, 005, Q7, Q8); gate operation (RLT-OPS); traced-share view (RLT-GI-009); RLT-SHD-008 withdrawn; term-state metric dropped; "bench-of-record" replaced by the defined benchmark scenes | reviewer: revise |
| 4 | 2026-11-01 | Review round 3 folded in: shadowed-region metrics moved to visibility error and every relative error normalised by the region's unoccluded luminance (§2, §8); calibration made a check, not a fit — analytic *k*<sub>exp</sub> applied to emitter intensities at export, *k*<sub>meas</sub> must match, sun factor measured on `direct_only` (RLT-REF-010, RLT-EXP-005); L4 rungs purely Lambertian on both sides (§3.4, RLT-GI-010); motion gates changed to temporal error against the engine's own parked, converged capture (RLT-SHD-002, RLT-SHD-010, A3, A14); floors frozen at Phase 1b with a drift margin, combined floor defined as root-sum-square (§2, RLT-REF-006); per-caster contact bands with a fixed flat-caster band for the plank (§2, RLT-CON-006); content gated against per-phase change declarations on linear captures, filter A/B demoted to a report (§5.8 RLT-CNT-001…003, A11); Q6 budgets strictly below the Phase 1b baseline with an external rationale, terms can be declared done; exporter additions filed as change requests against M51 (§5.9 RLT-EXP-001…006); Phase 1 split into 1a (apparatus proven) and 1b (baselines), L4 vertical slice first (Q10); Q8 excludes Cornell, adds an absolute floor and a milestone total (RLT-PERF-004, RLT-PERF-006); animated bench mode (RLT-REF-017), normal-map convention and normal-mapped validation plane (RLT-REF-008, RLT-REF-014), sky-only switch and one probe per capture (RLT-REF-019, §3.4), analytic high-resolution environment export (RLT-REF-012), closure with SVGF bypassed and SVGF energy reported to M54 (RLT-REF-011, RLT-REF-018), reference cache and gate run time (RLT-REF-015, RLT-REF-016, A18), objective material-class flags (§2, RLT-IBL-008); completion rule aligned with Phase 5 and the Q5 Alternative B case stated (§3); settled-tier warm-up and oscillation (§2, RLT-PERF-005); reference-GPU replacement procedure (RLT-OPS-003); Status paragraph trimmed; T10 untagged | reviewer: revise |
| 5 | 2026-11-01 | Review round 4 folded in: apparatus built in the phase that first uses it, each RLT-EXP request blocking only its consuming phase, Phase 1a narrowed to the L4 slice and global checks, Phase 1b to global baselines, and Q1's M51 dependency corrected (§5.9, §9, Q1, Q10); floors, baselines and budgets frozen at each term's phase entry, with a re-freeze rule for intended cross-term changes and an ownership rule for failures caused outside M-LIGHT (RLT-REF-006, RLT-OPS-004, Q6); cost measured with the tier pinned at the Phase 1b settled tier, settled-tier drop checked separately, and the milestone total made consistent with the per-phase floor (RLT-PERF-004…006, Q8); calibration stated as a ratio of 1 on a scaled export, an environment calibration rung added, and the "converged reference" definition corrected (§2, RLT-REF-010, A15); change declarations bounded per region with size and tolerance, committed before the code, larger-than-declared changes failing, and the content margin under the revision-row rule (RLT-CNT-001, RLT-CNT-002); penumbra width fitted on visibility (§2, RLT-SHD-001); the drawn skinned pose exported, not the BLAS source (RLT-EXP-001); probe-only sky rung on both sides (RLT-REF-021, §3.4); sun rung by close-up camera with its height rule (RLT-SHD-001, Q3); unreconstructed `final` capture mode (RLT-REF-020), V4 closed from `taa_jitter_gate`; component-specific normaliser for L3 / L4 relative error (§2); RLT-NG-008 revision wording, F2's whole-route flag stated, material-class route list closed after the Phase 1b dump, temporal-gate engine captures counted in A18 (RLT-REF-016) | reviewer: revise |
| 6 | 2026-11-02 | Review round 5 (verdict: approved with edits; this revision makes the edits) folded in: multiple-scattering parity between the engine's compensated GGX and the reference BSDF, with V13 and the `DBG_DISABLE_MULTISCATTER` or recorded-difference choice (RLT-REF-008); sun-rung sizing corrected to the 10–90 % width and asserted on the reference's measured width (RLT-SHD-001); re-freeze rule that moves the baseline freely, treats a floor rise beyond the drift margin as a budget change and drops a term that leaves its threshold from S3 to S2 (RLT-REF-006, Q6); separate during-motion and post-stop L1 budgets (RLT-SHD-002, RLT-SHD-010, Q6); environment calibration on a uniform or smooth glow-free sky (RLT-REF-010); content anchors captured at phase entry after an entry-time A11 run, and change measured and declared on a 32 × 32 tile grid (RLT-CNT-001, RLT-CNT-002, §9); A7 report-only until the Q5 mechanism lands (RLT-GI-003); post-completion regression guards (RLT-OPS-005); contact tiers stated as an exception to Q7 (RLT-CON-001); Q8 percentages taken from A13's Phase 1b pinned-tier frame time, with a sub-5 ms example; Q6 wording "this phase"; exporter skinning formula matched to `triangle.vert` (RLT-EXP-001) | reviewer: approved |
| 7 | 2026-11-02 | Owner approval: every §10 decision recorded as **Decided** — Q4 takes Alternative A (screen-space sun term, RLT-CON-004 in Phase 3), every other question its recommendation; Q1's decision authorises building M51's exporter and EXR writer under M51's IDs; RLT-NG-008 updated for Q4; status PROPOSED → APPROVED | owner: approved |
| 8 | 2026-11-02 | Phase 0 verify items folded in from the code at HEAD and the cited sources: V1 (Mitsuba `point` and 3.9.1 `directional` are delta lights; sphere area emitters for finite sources; sun option chosen at Phase 3 entry, RLT-REF-002), V2 (licence silent on images, RLT-REF-003), V3 (blocker distance fits an unused f16, RLT-SHD-003), V5 (alpha-tested caster needs no renderer change, RLT-CON-008), V6 (uniform sky reachable with new set-up code, RLT-REF-014), V7 (constants match, RLT-IBL-001), V8 (preset-INI names, §6 row 1), V10 (one source feeds sun and dome; new switch, RLT-REF-019), V11 (GI walk keeps a GGX lobe and (1 − F); a Lambertian switch is required, RLT-GI-010, §3.4 corrected), V13 (no multiple scattering in Mitsuba; Smith *k* remap and GGX distribution recorded, RLT-REF-008); V9 filed as #6605 and V12 as #6606, with F3 reworded to the engine's own rule; environment calibration also zeroes the cloud deck (RLT-REF-010); RLT-GI-001's pin floor stated | — |
| 9 | 2026-11-02 | APPROVED → ACTIVE: tracking issue #6595 and its phase issues filed, every Phase 0 verify item closed or filed (rev 8) | — |
| 10 | 2026-11-02 | Phase 0 designs checked in: the penumbra-aware filter design (RLT-SHD-003, `PAF-`) and the exporter plus rung subsection in `docs/engine/path-tracing.md` (`PTX-`; *k*<sub>exp</sub> π / π / 1 for point / sun / environment, the flat-plane BSDF mapping, the Mitsuba recipes); Related table points at both | — |
| 11 | 2026-11-02 | Phase 1a exit (#6601): A15 passes (point calibration 0.99927–0.99947 over the plane and its 3 × 3 grid; Lambertian planes 0.99931–0.99954 at three views), A16 closes on both sides, A18 published (cold 291.2 s with 12 references rendered in 6.2 s, warm 260.0 s; engine captures dominate); manifests in `docs/audits/MLIGHT_phase1a_exit_262a964b9_*`. Representation floor added to §2: RGBA16F capture storage (2<sup>−10</sup>) and composite's B10G11R11 indirect and albedo, modelled in the closure prediction. A7, A8, A15, A16, A18 commands now name `scripts/m-light-gates.sh` and `byroredux/tests/m_light_gates.rs`; RLT-REF-008's Phase 1a scope is the Lambertian row. Apparatus findings recorded for their phases: shadow-ray self-intersection near a coordinate plane (#6607, fixed); a renderer-side interior dust medium (0.006 m<sup>−1</sup>, switch `--rt-test-no-dust-floor`); B10G11R11 storage darkens `final`'s indirect by about 1–2 %; SVGF removes 3.6–4.9 % of the blocks' energy (M54 report); for Phase 2's entry, the RT-LOD gate culls GI on grazing room surfaces at 720p and the GI walk shades hits as ρ ⁄ π against the primary lobe's non-/π Lambert | — |
| 12 | 2026-11-02 | Phase 1b exit (#6598). A13: settled tier and pinned-tier frame time per benchmark scene under TAA native (the bench of record's reference, which the Q8 percentages use) and FSR Quality (the shipping default, published beside): Cornell 1 / 2, Prospector 0 / 1 (oscillation 0.42 / 0.34), Whiterun 1 / 3, MedTek 0 / 0, Dugout 0 / 1 — three of the four game scenes run no traced GI at native resolution, the case Q7's consequence names. Settled tier measured past a 240-frame warm-up (the controller's cold-start climb to tier 3 takes 225 frames) over a 300-frame window. A9: material classes per Wave 1 scene with F1 (MedTek 1366 / 4931 and Dugout 365 / 1148 dielectrics below roughness 0.2), F2 (every keyword-route conductor: Prospector 147, MedTek 113, Whiterun 22) and F3 (MedTek 280 / 7492, Dugout 56 / 1204, unverified convention #6606); the material-class route list is closed (§2). RLT-GI-001 pinned; RLT-GI-007 re-captured (the tier-3 isolated bounce is non-zero on every pixel of the Prospector floor, median 0.0023); content anchors captured per scene with their 32 × 32 tile floor. Lighting fidelity table added to ROADMAP; manifests `docs/audits/MLIGHT_phase1b_*_688f42705` | — |
| 13 | 2026-11-02 | Phase 2 entry, steps 2–3 (#6602). Baselines: A7 at tier 3 deficit 1.00 / 0.98 / 1.00 (floor / back wall / ceiling), 0.82 / 0.82 / 0.79 with the RT-LOD gate off, clamp off 0.973 on the back wall; A8 fails at HEAD (−0.54 % over all geometry, run on a new close-up view because SSAO is inert at the front view's distance). L4 is S2. Owner (2026-11-02): budget deficit ≤ 0.10 and p95 relative error ≤ 0.50 per region, drift margin 2× the frozen floor, rationale a visibility argument; frozen floors taken from the RT-LOD-off capture because the gate-on floor is exactly 0. The threshold table lives in `docs/audits/MLIGHT_thresholds.tsv`. The owner also added RLT-GI-011 (hit shading in the primary lobe's convention) and RLT-GI-012 (the RT-LOD gate keeps GI on room-scale surfaces) to Phase 2 | — |
| 14 | 2026-11-02 | Phase 2 owner decisions (#6602), checked in with `2f2dc5380`: RLT-GI-012 deferred to the Q5 radiance cache because the isotropic-footprint gate cost +3.4 to +10.9 ms on content and dropped three settled tiers (the Phase 1b gate ships, and a later widening re-runs A13); Q2 amended, the interior cross-fade (RLT-GI-005) deferred because it darkened Whiterun by a median of 26 % and up to 79 % per tile; RLT-GI-004 and RLT-GI-011 shipped. The exit's A7 / A8 run is in `docs/audits/MLIGHT_phase2_exit_A7A8_a89ca367e.tsv` (A8 passes) | — |
| 15 | 2026-11-04 | V9 closed (#6605): `renderer-stepped` is the RLT-REF-017 mode. Drawn frame F is clip time (F + 1) / 60 s; two runs with different RT seeds export byte-identical scenes at frame 45 and the proxy's yaw matches the clip. A5's mid-animation run now passes a parked `--bench-camera` path, which `renderer-stepped` requires, and checks the yaw as well as the byte identity | — |
| 16 | 2026-11-04 | Phase 2 exit (#6602), evidence in `docs/audits/MLIGHT_phase2_exit_metadata.txt` and `MLIGHT_phase2_exit_A13.tsv`. A8 passes (0 change on every region). A7 is published at every tier: tier 3 deficit 1.00 / 0.93 / 1.00, 0.42 / 0.42 / 0.33 with the RT-LOD gate off. A10 re-published: the tier-3 Prospector floor bounce has mean 0.0191, median 0.0022 and p95 0.0861, with every pixel non-zero (Phase 1b 0.0106 / 0.0023 / 0.047). A11 passes on all five scenes under the Phase 2 declaration (0 tiles outside). A13: every game scene is within its Q8 ceiling and every settled tier is unchanged. Whiterun / TAA read +1.10 ms on 3 runs whose spread is wider than the ceiling, and +0.08 ms on a 7-run rerun, which settles the row. RLT-GI-003, RLT-GI-005 and RLT-GI-012 stay open on the Q5 cache and Q2's amendment | — |
| 17 | 2026-11-04 | Phase 3 entry, step 1 (#6603): the first run of the Phase 3 gates stopped on argument errors in apparatus that had never run. A2 / A4 and A5 passed `--rt-test-no-jitter` without `--upscaler taa`. A14 ran `renderer-stepped` with no camera path, and parking a path would have frozen its blocker, which shares the bench clock. `renderer-stepped` now accepts an explicit `--bench-camera static`: the camera holds while animation and the bench movers step, and a missing path is still refused. A14 and A5's mid-animation run use it (RLT-REF-017, RLT-SHD-010) | — |
| 18 | 2026-11-04 | Phase 3 entry, step 1 (#6603) measured: A2, A3, A4, A5 and A14 ran end to end for the first time at 41b74db49, tier 3, 64 frames, Mitsuba 3.9.1, evidence in `docs/audits/MLIGHT_phase3_entry_41b74db49.tsv` and its metadata file. A2 penumbra width error is 0.0012-0.0017 (local light, three edge heights; reference width 147 px) and 0.0006-0.0014 (sun; 61-62 px). A4 visibility error: umbra band ~0, lit band 0.0009 (local) / 0.0007 (sun), thin rod mean 0.0087, p95 0.023. A5 (filter on, tier 3) mean / p95: block 0.0007 / 0.0009, cube 0.0012 / 0.0010, plank 0.0038 / 0.019, panel 0.0014 / 0.0010, skinned proxy 0.0012 / 0.0059; the plank is the outlier at every tier, and the filter-off `direct_only` plank is as large (0.0040 / 0.021). The first A3 / A14 run read `value == floor` on every row (0.055-0.062 and 0.30-0.035) because its floor captures used `--bench-camera-freeze-at`, which still travels the path up to its frame, so they were the moving run itself (bit-identical EXRs) and the excess was zero by construction. A new `--bench-camera-hold-at F` holds the pose from frame 0, and the floors now come from it. A3 temporal error is 0.055-0.062 against a floor falling 0.053 -> 0.036, an excess of +0.003 at frame 32 growing to +0.024 at frame 112 and +0.025 to +0.027 after the stop, with no decay by 16 frames after it. A14 moving-blocker error is 0.30 (frame 32) falling to 0.036 at the stop against a floor of 0.075 falling to 0.042; the excess is +0.23 at frame 32, +0.08 at frame 80, +0.016 at frame 96 and about -0.007 from frame 112 on. Every row is `report`; steps 2-4 (frozen floors, the owner's L1 / L2 budgets per Q6, anchors and change declaration) are next, and no Phase 3 requirement has been implemented | — |
| 19 | 2026-11-05 | RLT-SHD-007 implemented (#6603): the exterior sun's angular radius is the physical 959.5″ = 0.004652 rad, set once in the EXAL translate step (`env_translate::SUN_ANGULAR_RADIUS`, was 0.020), and the reference sun sphere reads the same value through `build_sky_params`. An interior's own directional key keeps `SkyParams::default()`'s 0.020 rad (Q3), pinned by a test. A2 / A4 on the sun rung re-measured at tier 3 (`docs/audits/MLIGHT_phase3_shd007_A2A4_sun.tsv`, against the entry baseline): reference penumbra width 61.5 -> 14.4 px; width error 0.0006-0.0014 -> 0.0103-0.0105 (relative); A4 umbra band mean 2.8e-5 -> 6.5e-4 and p95 1.0e-4 -> 3.4e-3, lit band mean 6.8e-4 -> 1.1e-3 and p95 6.7e-4 -> 4.1e-3. The filter's fixed 6 px reach is now wide against a 14 px penumbra, which is the bleed RLT-SHD-003 exists to remove. A11 (content non-regression under the phase declaration) and A13 are not yet run for this change | — |
| 20 | 2026-11-05 | Phase 3 entry, steps 2-3 (#6603): frozen floors and the owner's L1 / L2 budgets written into `docs/audits/MLIGHT_thresholds.tsv`. Owner (2026-11-05): A4 shadow bands (umbra and lit, local and sun rungs) mean ≤ 5e-4 and p95 ≤ 2e-3 of the unoccluded luminance, a visibility argument (one 8-bit step is about 1.7 % at mid-grey and 3 % in shadow, so the p95 budget is about an eighth of a step), strictly below the post-SHD-007 sun baselines (mean 6.5e-4 / 1.1e-3, p95 3.4e-3 / 4.1e-3); A5 contact: the 2 cm plank takes a budget (mean ≤ 2e-3, p95 ≤ 1e-2, about half its baseline, which is as large with the filter off), and block, cube, panel and the skinned proxy are declared done (baselines accepted); A3 pan: excess over the hold-from-frame-0 control ≤ 0.02 during motion and ≤ 0.01 sixteen frames after the stop (baseline +0.024 and +0.025); A14 moving blocker: excess ≤ 0.05 from frame 80 on (baseline +0.079), earlier frames reported because they carry the cold start. Drift margin 2× the frozen floor, carried over from rev 13; provisional for the temporal rows, whose excess seed-pair noise is not yet measured. The sun-rung A4 baseline is the post-RLT-SHD-007 one (rev 19), because that change was a decided physical value, not an improvement the budget is measured against. Not yet decided and report-only: A2 penumbra width, the A4 thin-rod shadow, and the A14 frames before 80. The gate runner does not yet read the table (A7 / A8's thresholds are encoded in the script), so A2-A5 and A14 still print `report` | — |
| 21 | 2026-11-05 | The gate runner now reads `docs/audits/MLIGHT_thresholds.tsv` (#6603): every row the table names is judged against its threshold and a floor ceiling of 3× the frozen floor plus 1e-6 (the `2x frozen floor` drift margin; the 1e-6 keeps a band whose two seeded captures agree bit for bit from failing on the smallest noise), and prints `yes` / `no`; other rows stay `report`. A3 and A14 gain the excess-over-hold rows the budgets are written against. Applied to the committed baselines (post-SHD-007 sun rung, tier 3) the runner gives: A4 sun bands `no` (4 of 4) and local lit-band mean `no`; A5 plank `no` (2 of 2); A3 `no` (2 of 2); A14 `no`; the four done casters and the local umbra / lit p95 `yes`. A gate run now exits non-zero until RLT-SHD-003 and its siblings bring those rows inside their budgets | — |
| 22 | 2026-11-05 | RLT-SHD-003 implemented (#6603), design in `docs/engine/penumbra-aware-shadow-filter.md` §7: `triangle.frag` writes each pixel's penumbra width (mean blocker distance of its occluded samples, PAF-001) into the free f16 lane of `directUnshadowed[].y`; `shadow_filter.comp` runs a 9×9 blocker search in iteration 0, sizes a per-pixel kernel radius, gates each iteration on stride ≤ R and weights taps by a Gaussian; the iteration count is per tier (2, 2, 3, 4, `GpuRayBudget.shadow_filter_iterations`). The design's R = w/2f measured too wide, so the radius is scaled by 0.25 (`SHADOW_FILTER_PENUMBRA_RADIUS_SCALE`): at 1.0 the sun-rung A4 bands went 6× worse and the width error doubled (0.010 → 0.020); at 0.25 all four sun-rung bands pass (umbra 2.0e-4 / 9.2e-4, lit 4.3e-4 / 1.6e-3 against 5e-4 / 2e-3) and the width error is 0.0055. Local rung: lit band mean 8.9e-4 → 4.3e-4 (now passes), p95 unchanged; contact bands block / cube / panel / proxy fall 25–55 % below their accepted baselines; plank (3.8e-3 / 1.9e-2), A3 (+0.0243 / +0.0248) and A14 (+0.079) are unchanged, as expected (not filter-caused). Measured at tier 3, `docs/audits/MLIGHT_phase3_shd003_gates.tsv`. Three rows fail on floor drift alone, not on value: local umbra p95 (floor 0 → 1.5e-6), block mean and p95 (2.8e-7 → 1.1e-5, 1.9e-7 → 6.9e-6) — the filter changes the seeds' noise and the frozen floors are near zero; re-freezing them is a budget change that needs the owner's Q6 rationale (RLT-REF-006). Not done: PAF-011 radius debug view, A13 cost, A11 under the phase declaration | — |
| 23 | 2026-11-06 | Phase 3, A5 plank diagnosed (#6603), no code change. Re-run of A5 at tier 3 on the rev 22 tree reproduces the plank: `direct_only` mean / p95 3.6e-3 / 1.96e-2 (tiers 1 and 2: 5.0e-3 / 2.5e-2, 4.0e-3 / 2.1e-2). Per-pixel, the error is not noise (neighbour correlation of the visibility difference 0.08, seed floor 1.9e-4) and not the receiver's unshadowed luminance (engine / reference 0.9995). It sits on the plank's long sides: the end faces carry a mean error of 5e-4 against 4.3e-3 on the long sides; the 25 worst pixels are 0.5-2 world units (3-13 px) beside the long edge, in pixels the reference lights 20-80 %, and the engine reads about 0.04 darker (5-20 % of the reference's value) in all but two of them, so the band holds a systematic darkening inside a wide soft shadow, not a contact crease. Switching ReSTIR spatial reuse, temporal reuse or ReSTIR itself off leaves it unchanged (3.61e-3, 3.59e-3, 3.59e-3), so it is in the single-frame shadow-ray and emitter sampling, not reuse. The origin offset is the ULP-scale `offsetRayOrigin` along the geometric normal, not a coarse bias. The block, cube and panel bands read 0 because they lie in full umbra; the plank is the only band in a wide penumbra, and A4's bands sit outside the penumbra, so no gate measures a mid-penumbra value, which is where this error would have to be looked for. Open: whether the cause is the emitter model (the tangent-plane disk the engine samples against Mitsuba's sphere emitter) or something specific to the thin caster; the next measurement is the mid-penumbra signed visibility error on the penumbra rung, and a per-sample comparison under RenderDoc. The plank budget (rev 20) stays unmet and the A5 rows stay `no` | — |
| 24 | 2026-11-06 | Phase 3, A5 plank: the systematic part is the normal-mapped floor (#6603), measured, no code change. (1) Mid-penumbra value, `direct_only`, tier 3, seed 0, signed engine-minus-reference visibility binned by the reference's visibility: the local-light penumbra rung reads -0.001 to -0.0034 across 0.05-0.75 (-0.4 to -1.2 % of the reference, mean over the rung -0.0003), an order of magnitude under the plank's -0.04 beside its long edge, so the emitter model is not the cause; the sun rung reads +0.007 to +0.011 across 0.05-0.95 (+0.7 to +8 %, 0 outside the penumbra), the opposite sign, a separate open observation. (2) The contact rung re-run with the floor's normal map removed on both sides (the exported `scene.xml` reduced to its inner diffuse BSDF; the engine with `DBG_BYPASS_NORMAL_MAP`): the plank's signed mean error falls from -1.4e-3 to -8e-5 and its mean from 3.6e-3 to 1.9e-3; p95 falls from 2.0e-2 to 1.3e-2. The residual is unsigned scatter (mean inside the 2e-3 budget, p95 still over 1e-2) and is not explained. (3) Mechanism, from `triangle.frag` (4072-4183): the shadow rays are jittered across the emitter disk and their binary hits averaged unweighted, while the radiance is evaluated toward the light's centre `L`. Mitsuba weights each emitter sample by the cosine at that sample, so its visibility (§2: shadowed over unshadowed luminance) is cosine-weighted; on a perturbed normal the cosine varies across the disk more, and the occluded part of the disk is not the average part. This fits (1) and (2) but is not yet tested by an estimator that weights each ray by cos(N, ray) over cos(N, L). Any such change alters every light on every title (A11, A13) and needs a requirement here first; it is not made in this revision | — |
| 25 | 2026-11-06 | RLT-SHD-012 added (#6721, a child of #6603): the visibility of a light's shadow rays is the cosine-weighted occluded fraction of the emitter, as the reference computes it, bounded where the centre cosine is small (§5.2, §9 Phase 3, A5). It is a requirement inside this PRD and not a PRD of its own: it is one crate and one shader path, it details how to meet the L1 / L2 promise already approved, and it meets none of the standard's T1-T5 triggers. Scope stated in the requirement: it is expected to remove the normal-mapped floor's plank bias (rev 24) and not the sun rung's +0.01 excess. Acceptance is the plank budget of rev 20 on the normal-mapped floor with the flat-floor control reported, A8 / A15 unmoved, A11 under the phase declaration, and A13 within its ceiling | — |
| 26 | 2026-11-06 | RLT-SHD-012 withdrawn (#6721): the cosine-weighting mechanism of revs 24-25 is refuted by a direct test. Implemented as designed in `triangle.frag`'s main shadow-ray loop (each ray's transmission times cos(N, ray) / cos(N, L), applied above a centre cosine of 0.1 and capped at 4), the A5 plank reads bit-for-bit what it read before (flat 1.91e-3 / 1.34e-2, normal-mapped 3.61e-3 / 1.96e-2, signed -1.42e-3 unchanged to five digits). Two probes show why: forcing the weight to 0.5 darkens the capture by 1.6 % (so the loop is reached and the new SPIR-V is the one running), and amplifying the weight's deviation from 1 twenty-fold moves the mean luminance by 0.04 %, so the real weights are within about 2 % of 1 (the contact emitter is 0.1 m at about 2.6 m, 0.038 rad) and average to 1. A weighting that small cannot produce a 5-20 % deficit. The change was reverted. What stands from rev 24: the penumbra rung's interior is within -0.4 to -1.2 % (not the emitter model), ReSTIR reuse is not involved, the ray origin is not a coarse bias, and the plank's signed bias disappears when the floor's normal map is removed on both renderers, so the cause is in how a perturbed shading normal meets a partly occluded emitter, in the engine or in the reference's `normalmap` BSDF, and is not yet found. Next: a per-pixel dump of the engine's N, L and visibility at the outlier pixels (rev 23 lists them) against Mitsuba's shading frame there, or a RenderDoc capture; and a tiny-radius emitter control to separate disk integration from the normal | — |
| 27 | 2026-11-06 | RLT-SHD-012 reinstated and measured (#6721); revision 26 was wrong. Opaque geometry runs `triangle_early.frag.spv` (the same source with `-DBYRO_OPAQUE_EARLY_TESTS=1`); the rev 25-26 test recompiled only `triangle.frag.spv`, so the floor never ran the weighted code, and the "bit-for-bit unchanged" result and the 0.5 and 20x probes measured the other variant. What is established: (a) the engine's visibility is identical on a flat and a normal-mapped floor (mean shift -2e-5 over the 930 partial-shadow pixels of the plank band) while the reference's rises by +4.9e-3, so the reference carries the cosine weighting and the engine does not; (b) with the weight in both variants the engine's visibility on those pixels rises by +5.4e-3 and the gap to the reference falls from 5.5e-3 to -1e-5, and the plank band's signed error from -1.42e-3 to +1e-5; (c) in the unfiltered `direct_only` view the penumbra rung then matches the reference to within 4e-4 in every visibility bin, fully lit included (-1e-5); (d) normalising each ray before the ratio (the first form tried) put the A4 penumbra lit band at 2.2e-3 and regressed the A5 non-plank bands further; the unnormalised, linear weight brings the lit band to 9.2e-4, still above the rev 22 baseline. The plank's remaining error is the reference's own noise: two 1024-spp renders differ by a mean 4.5e-3 per pixel in the band (a single render about 3.2e-3, p95 about 1.7e-2), matching the engine's remaining 3.4e-3 / 1.7e-2, and 256 engine frames in place of 64 move it only 3.43e-3 -> 3.22e-3. Gates against the rev 22 baseline (`MLIGHT_phase3_shd003_gates.tsv`), tier 3: A2 widths improve (local 0.00098-0.00149 -> 0.00004-0.00025, sun 0.0052-0.0056 -> 0.0044-0.0048); filtered penumbra-rung bins 0.1-0.7 go from -0.0018 / -0.0032 / -0.0039 to +0.00005 / -0.00033 / -0.00088; the lit-side tail (0.97-0.9999) is unchanged at about -0.0022 to -0.0029, the filter's own error; the plank 3.76e-3 / 1.90e-2 -> 3.53e-3 / 1.71e-2; A8 and A16 pass. Rows that move the wrong way against thresholds frozen on the biased sampler: A4 penumbra lit band mean 4.3e-4 -> 9.2e-4 (threshold 5e-4) and p95 9.0e-4 -> 1.39e-3, sun lit band mean 4.3e-4 -> 7.7e-4, A5 cube and panel p95 (9.3e-4 -> 1.24e-3 and 1.43e-3) pass -> no, and the block, cube, panel and proxy means +3e-4 to +4e-4; fully lit pixels in the filtered view read -9.2e-4 against -5.3e-4. Re-tuning `SHADOW_FILTER_PENUMBRA_RADIUS_SCALE` to 0.15 and 0.08 leaves the penumbra lit band at 9.1e-4 and 8.9e-4 and A5 unchanged, but cuts the sun rung's width error to 0.0015 and 0.0009 and its umbra p95 to about 0: the radius is not the lever for the lit band. Not applied. A15 is not affected and already fails at HEAD: `cal-sun` reads 0.99679 with and without this change (0.99927 at Phase 1a), and `normal-plane-azimuth2` 0.99846 as before. The change is in the working tree, not committed: the lit-band thresholds are the owner's (Q6) and are decided against the exact sampler | — |
| 28 | 2026-11-06 | RLT-SHD-012 implemented (#6721) and the threshold table re-frozen against it, with the owner's go-ahead. `triangle.frag` weights each shadow ray's transmission by `dot(N, sample offset) / dot(N, centre offset)` on the unnormalised vectors, applied above a centre cosine of max(0.1, twice the disk's angular reach) and capped at 4 (`SHADOW_COS_WEIGHT_MIN_CENTRE`, `SHADOW_COS_WEIGHT_MAX`), for local lights and the sun; both `triangle.frag.spv` and `triangle_early.frag.spv` rebuilt; pinned by `shadow_ray_transmission_is_cosine_weighted_on_unnormalised_vectors`. The legacy WRS arm (`ENABLE_LEGACY_WRS`, compiled out) is not changed. The A5 references are rendered at 16 x the run's sample count (`CONTACT_REFERENCE_SPP_FACTOR`, in 2048-spp chunks because one 16384-spp render overflows Mitsuba's CUDA wavefront; the manifest records the count per row). The plank then passes its unchanged rev 20 budget: mean 1.56e-3 (threshold 2.16e-3) and p95 6.5e-3 (1.13e-2), so its error was the reference's noise plus the sampler's -1.4e-3 bias, not geometry. Rows re-frozen in `MLIGHT_thresholds.tsv` (note in the file): A4 local-light umbra p95 and lit p95 floors (0 and 8.8e-12 -> 1.5e-6 each, drift only); A4 lit-band mean on both rungs, budget 5e-4 -> 1e-3 (values 9.2e-4 local, 7.7e-4 sun; this is the filter's own lit-side bleed, 5 % of one 8-bit step at mid-grey, and equals the 8.9e-4 the fixed-reach filter read at Phase 3 entry, the rev 22 figure of 4.3e-4 having been measured against a sampler that read the penumbra interior 0.2-0.4 % dark); A5 block, cube and panel p95 re-baselined by the done-row rule. Evidence: `docs/audits/MLIGHT_phase3_shd012_gates.tsv` (A2, A4, A5 at tier 3); a confirmation run of A4, A5, A8, A15 and A16 against the new table passes every table-judged row (18), A8 and A16 pass, and A15 shows only `cal-sun` (0.99679) and `normal-plane-azimuth2` (0.99846), which read the same on the committed shader without this change. Still open in Phase 3: A3 and A14 (temporal), RLT-CON-004, the PAF-011 view, A11 under the phase declaration, A13; and the A15 `cal-sun` regression since Phase 1a (0.99927), unbisected. The filter's lit-side loss (fully lit pixels read -9e-4 filtered, -1e-5 unfiltered) is the next accuracy item for RLT-SHD-004 | — |
| 29 | 2026-11-06 | Phase 3, A3 attributed (#6603), measured, no engine change. At c7b3f605e, tier 3, seed 0, one capture per row, `scripts/m-light/a3_attribution.py` (evidence in `docs/audits/MLIGHT_phase3_a3_attribution.tsv`; the seed-pair noise of these rows is not measured). A3 still reads +0.0242 during motion and +0.0248 at +16 against budgets 0.02 and 0.01. (1) **The `final` excess is the age of the accumulators, not motion.** The moving run's error against the parked converged capture is 0.0616 / 0.0624 / 0.0605 at +1 / +4 / +16, 0.0461 at +64 and 0.0051 at +256 (0.0153 at +512, non-monotone, unexplained). A run held at the stop pose from frame 0 reads 0.0631 at frame 16, 0.0613 at 24, 0.0590 at 32, 0.0494 at 64, 0.0346 at 135 and 0.0204 at 200: the moving run at +16 is where a purely parked run is at frame 16-24, and at +64 where it is at frame ~72. The hold control the gate uses is a parked run with 135 frames of history, so the excess is a gap in effective sample count (SVGF stores its age capped at 1/floor while moving, `svgf_temporal.comp`), and in the penumbra `final` is dominated by that slowly converging indirect term (the dominance RLT-SHD-002 states for the reference comparison holds for convergence too). No change to the shadow filter or the shadow-ratio EMA can bring it under 0.01 at +16: a parked run is itself at 0.06 at that age. (2) **The shadow-ratio path has its own, smaller, real residual.** On `direct_only` (the in-shader ratio EMA, no SVGF, TAA tap or GI) the moving run reads 0.0322 / 0.0282 / 0.0173 / 0.0064 at +1 / +4 / +16 / +64 against a held run's 0.0140 at frame 16 and 0.0031 at 135. Scaling the +1 value by 17/(17+k) gives 0.0288 / 0.0171 / 0.0068 at +4 / +16 / +64, within 10 % of each: the moving-phase history (an EMA at floor 0.1, capped at 16 frames, and bilinearly reprojected, so blurred) is carried into the parked 1/n average with weight 16/(16+k), and its bias decays only that fast. The excess over the held run at +16 is about 0.014. (3) Not attributed: the during-motion excess (the parked reference for an earlier pose is a different capture, and this tool samples only post-stop frames); the +512 rise. Decisions for the owner (Q6), none taken here: (a) re-base A3's settle row on `direct_only`, where L1's own contribution is visible and 0.014 fails 0.01, which would motivate a requirement to discount moving-phase history on entry to the deep tail in `triangle.frag` (it changes every light on every title, so it needs A11 and A13, and a requirement here first, as rev 24 recorded); or (b) keep `final` and write the settle budget against an age-matched control (a held run at the same frame count), so the row measures what motion adds beyond the accumulators' age. Until one is chosen the A3 rows stay `no`, and A14 (moving blocker, the same two accumulators) is not re-attributed here | — |
| 30 | 2026-11-06 | Correction to rev 29 (2), no engine change. Rev 29 put the `direct_only` excess at +16 at "about 0.014" by reading the moving run at frame 135 (0.0173) against the held run at frame 135 (0.0031). Those are not the same age: the moving run has had 16 parked frames, the held run 135. The age-matched control is the held run at frame 16, 0.0140, so the excess is 0.0173 - 0.0140 = **+0.0033, inside the 0.01 budget**. The 0.014 is the sampling noise of a 16-frame average, which a purely parked run also has; it is not carried moving-phase bias. The 16/(16+k) decay in rev 29 describes the moving run's absolute error, which an age-matched parked run would also show. The same mismatch is the whole `final` result: moving +16 reads 0.0605 against a held 0.0631 at frame 16 (excess -0.0026). So the evidence supports rev 29 option (b) and **not** option (a): no requirement to discount moving-phase history on entry to the deep tail is written, and `triangle.frag` is unchanged. A3's settle row fails only because the gate's control (`gate_temporal`'s `floor_e`, the still run sampled at stop+1..stop+256) is older than the moving run it is subtracted from. Still open: the during-motion row, which has the same control-age mismatch per frame (`cold`, held at each frame's pose from frame 0, is age-matched, so that row is a real +0.0242 and not yet attributed); A14; the +512 rise; the seed-pair noise of every row here. Next: write the settle budget against an age-matched control (owner decision, Q6) | — |
| 31 | 2026-11-10 | RLT-SHD-012 (#6721) acceptance closed, measured, no engine change. (1) **Flat-floor control.** A new rung `contact-flat` (`--cornell-reference contact-flat`) is the contact rung with the floor's normal map left off: same casters, emitter, bands and camera, and the same 7270 plank pixels. A5 runs it at tier 3, plank band only, beside the normal-mapped rows, report-only (the owner has set no budget for it); evidence `docs/audits/MLIGHT_phase3_shd012_a5_flatfloor.tsv`, 16384-spp references. Plank mean / p95: filtered direct 1.28e-3 / 5.12e-3 flat against 1.56e-3 / 6.49e-3 normal-mapped (budget 2.16e-3 / 1.13e-2); `direct_only` 9.4e-4 / 6.1e-3 flat against 1.64e-3 / 8.0e-3 normal-mapped. Both floors pass the plank budget, and the normal map adds about 2.8e-4 mean and 1.4e-3 p95 on the filtered view. Every table-judged A5 row passes in the same run. (2) **A11, isolated to this change.** Phase 3's entry anchors (step 4) were never captured, so the content gate has no Phase 3 anchor; this change is isolated instead: anchors from the engine at `55ba81e20^`, captures from `55ba81e20`, both release builds from worktrees, the Phase 1b pose and tier, TAA without jitter, 64 frames, `content.py compare`, margin 0.01. Without a declaration: Cornell 163 of 754 tiles outside tolerance (143 brighter to +3.3 %, 20 darker to -5.4 %; whole-frame mean +0.40 %), Whiterun 11 of 880 (all brighter, +0.35 % to +4.4 %), Dugout 2 of 833 (darker, -1.7 % and -5.6 %), Prospector 0 of 527, MedTek 0 of 880. `docs/audits/MLIGHT_phase3_shd012_declaration.tsv` declares those regions at their measured sizes and all five scenes then pass; it was written after the code it covers, which RLT-CNT-002 does not allow, and it records measured signs the requirement does not predict (it predicts a change only where an emitter is partly occluded). The shifts are small and local, but a darkening of -5.6 % in two Dugout tiles and -5.4 % in two Cornell tiles is a measured consequence, not a predicted one; whether the owner accepts it is Q6's call. A11 for the rest of Phase 3 (RLT-SHD-003, -007) has no anchor and stays open. (3) **A13.** Pinned-tier frame time against the `55ba81e20^` engine, interleaved, 3 runs per side, 300 frames, release, the Phase 1b settled tiers: every settled tier unchanged; nine of ten rows within the Q8 per-phase ceiling (deltas -0.63 to +0.76 ms against ceilings 0.48 to 1.39 ms; Cornell is reported, not held). `whiterun/fsr-quality` read +0.53 ms against 0.483 in the 3-run pass, with `dugout/fsr-quality` reading -0.63 ms in the same pass, so the 3-run spread is wider than the ceiling; 7 interleaved runs per side give control 10.52 ms, head 10.48 ms, delta -0.04 ms. Evidence `docs/audits/MLIGHT_phase3_shd012_a13.tsv` and `…_a11_a13_metadata.txt`. The ceiling is the per-phase one, applied to this one change. With the plank budget met (rev 28), A8 / A15 as recorded in rev 28, A11 declared and passing and A13 within its ceiling, the four acceptance bullets of #6721 are met; what stays open in Phase 3 is unchanged from rev 28 (A3, A14, RLT-CON-004, the PAF-011 view, the A15 `cal-sun` regression since Phase 1a, and A11 / A13 for the whole phase) | — |
| 32 | 2026-11-16 | Owner selects direct-light A3 measurement; age-match held controls and re-baseline the signal before setting thresholds. Revision 30 corrected the apparent post-stop history error; no shader change is assumed until measured. The owner requests investigation of the rev 31 darkened A11 tiles before accepting the measured change. | — |
| 33 | 2026-11-16 | A3's direct-only, age-matched measurement is report-only pending a new noise floor and owner budget. At pan frame 112 its excess is 0.0260; forcing the held shadow EMA to the moving window reduces it to 0.0167, reproduced at a second seed and another frame. A history-depth debug view shows almost all measured pixels at the 16-frame cap, so the residual is not explained by widespread history rejection in that view; its mechanism remains open. SHD-012's darkening reproduces across two seeds and is already present in the direct view of the flagged Cornell and Dugout tiles. A reference comparison for those regions and the advance-declaration issue remain open; the measured declaration is not accepted. Evidence and limitations: `docs/audits/MLIGHT_A3_DIRECT_2026-11-16.md`, `docs/audits/MLIGHT_SHD012_DARKENING_2026-11-16.md` | — |
| 34 | 2026-11-18 | A14 passes on both seeds with a 0.3 update floor for history affected by a moving blocker. The worst excess is 0.009508 against the existing 0.05 limit. PAF-011 is available as `render.debug shadow_filter_radius`. The Mitsuba exporter uses a distant analytic disk for the sun, correcting the A15 bias caused by sphere PDF precision. A15 sun and uniform sky pass with ratios 0.999399 and 0.999798. The sun's A4 bands pass with 16,384 reference samples under the existing thresholds and floor margins. The A3 runner records the seed-pair spread of the age-matched excess. A11 covers partial edge tiles and applies the declared allowance to both metrics. The historical SHD-012 Cornell comparison has five failures under that check. Phase 4's refreshed A9 still flags legacy conductors and Fallout 4 smoothness mismatches. See the [gate measurements](../audits/MLIGHT_phase3_followup_2026-11-18.tsv) and the [material census](../audits/MLIGHT_materials_2026-11-18.tsv). | — |
| 35 | 2026-11-18 | A3 uses 2% excess during the pan and 1% at frame +16, with the worst value across both seeds. The renderer carries a fixed shadow sampling key through validated receiver reprojection. A3 passes at 0.012885 during the pan and −0.005325 at +16. A14 passes at 0.009508. The isolated A3 content comparison passed all five scenes, and the sampled timing cases stayed within their Q8 allowances. See the [gate manifest](../audits/MLIGHT_A3_exit_2026-11-18.tsv) and [A3 spatial, content, and timing comparisons](../audits/MLIGHT_A3_DIRECT_2026-11-16.md). | — |
| 36 | 2026-11-18 | RLT-CON-004 applies screen-space sun visibility to exterior receivers beyond the full traced fade. Opaque sun radiance shares attachment 7 with the FSR transparency mask. `scripts/m-light-gates.sh --gates CON-004 --profile release` checks a near caster, a far caster, the off-screen control, and the direct-shadow disable. The far scan darkened 422 pixels in the Cornell test and its median bracket was 0.018 ms. A2 reports width errors of at most 0.025% for the local light and 0.416% for the sun, and all judged A4 and A5 rows pass. A11 passes in all five scenes against the immediate control. Full-phase A11 still fails against the recovered entry anchors. All A13 settled tiers pass. Three TAA timing cases exceed the phase cost ceiling, and the isolated far-sun delta fits those three cases' ceilings. See the [Phase 3 evidence](../audits/MLIGHT_phase3_exit_2026-11-18.md). | — |
| 37 | 2026-11-18 | Both historical builds reproduce their own A11 anchors for Prospector, Whiterun, and Dugout. The same three scenes differ between the Phase 2 exit and Phase 3 entry. Within Phase 3, `a290c755f` (#6657) shifts the unshadowed direct-light image in all three. An isolated build that retains the scratch weapon subject and restores the earlier light-animation seeds exactly reproduces the parent images. The original A11 thresholds and anchors still apply. A13 reruns reproduce the TAA cost overruns in Prospector and Dugout. Whiterun passes the rerun and exceeds budget in the original matrix. Phase 3 remains open. See the [Phase 3 evidence](../audits/MLIGHT_phase3_exit_2026-11-18.md). | — |
| 38 | 2026-11-19 | The radiance cache and traced-GI coverage move to their own PRD (Radiance Cache and GI Coverage PRD). RLT-GI-012's deferral no longer waits on M51's Phase 5: the owner requires every surface in view to keep traced GI at any distance, and rejects a widened gate as a stopgap. RLT-GI-008 stays as the allocation contract; Q5's decision is revised to say who builds the cache. Related tables updated. | — |
| 39 | 2026-11-20 | Review round 6 folded in: RLT-SHD-012's state at HEAD (the weighting shipped in rev 28); the A14 command; the ROADMAP M-LIGHT dependency after rev 38; the temporal-error definition as the excess over an age-matched held control, per-gate view (§2, §8, RLT-G-001, RLT-SHD-002); radiance-cache ownership moved to the RCG PRD everywhere (§2, RLT-NG-003, RLT-GI-008, §9 Phases 2 and 5, Q5); document map rows for the exporter design, the RCG PRD and the penumbra-aware filter; acceptance coverage for RLT-CON-004 (new A19), SHD-003, SHD-005, SHD-006, GI-001, GI-011, GI-012 and IBL-007; Wave 2 scenes named at Phase 5's entry (RLT-CNT-001); §6 rows 8–10 for GI-011, SHD-012 and CON-004; measurements moved out of RLT-SHD-002, RLT-SHD-012, RLT-GI-011 and RLT-GI-012; Related row for the far-field term; full Heitz et al. 2018 and Nukapedia citations; #6721 and the RCG tracking issue on the Tracking line | claude: revise |
| 40 | 2026-11-20 | Owner decisions on Phase 3's open items (2026-11-20). (1) RLT-SHD-012's measured change declaration (`docs/audits/MLIGHT_phase3_shd012_declaration.tsv`, rev 31) is accepted as measured; it was written after the code, which RLT-CNT-002 does not allow, and this row records that exception; #6721 is closed. (2) Full-phase A11 under RLT-OPS-004: the early direct-light shift is #6657's boot-time scratch entity re-seeding every flickering light through its `EntityId` ([Phase 3 evidence](../audits/MLIGHT_phase3_exit_2026-11-18.md)). Disposition: fix, then re-anchor. Regression #7091 seeds light animation from the light's world position instead; after it lands, the Phase 3 A11 anchors are re-captured and re-frozen with a revision row naming #7091 and the pre-entry drift | owner: approved |
| 41 | 2026-11-20 | Phase 3 exit (#6603), [evidence](../audits/MLIGHT_phase3_exit_2026-11-20.md). A11: bisects attribute the full-phase drift to four outside changes — #6657's EntityId-seeded light animation (fixed by #7091, which seeds it from the light's world position), #7034 (first-load normal-map alpha, Prospector −13 %), #6775 (the bench pose as yaw / pitch, a sub-pixel Cornell shift) and #6725's fog power (VLM-HF-001, Prospector −4.5 %). The Phase 3 entry anchors are re-captured from the entry with those four applied; against them, under the Phase 3 declarations, Cornell 9, Prospector 84, Whiterun 29, MedTek 46 and Dugout 145 tiles stay outside, in shapes no Phase 3 mechanism makes (an NPC pose, fixture spots, uniform ±1–2 %), within the ~690 outside commits. A13: PAF-012 (no blocker search at ray quality tier 0, [design](../engine/penumbra-aware-shadow-filter.md#34-filtering)) returns the shadow filter to its entry cost where Prospector and Dugout settle (+0.240 → +0.009 ms, +0.311 → +0.008 ms); by bracket Phase 3 adds at most +0.25 ms (Whiterun FSR, ceiling 0.48), every settled tier holds, and the wall-time excess in four cases is outside `main_render` growth and run-to-run noise (1.3 ms between identical builds). Owner: A11 residuals and outside A13 growth accepted under RLT-OPS-004, A13 judged by the brackets the phase adds (Q8), #6725 recorded with #7034 and #6775 as intended outside changes; Phase 3 closed | owner: approved |
| 42 | 2026-11-20 | Phase 4 entry, steps 1–2 for A6 (#6604), [baseline](../audits/MLIGHT_phase4_entry_A6_2026-11-20.tsv). Apparatus: the `sky-env` rung (RLT-REF-012 / RLT-EXP-003: six 90° views at 512² of the sky without its disc, glow kept, resampled by the gate runner into the lat-long `sky_env.exr` the exporter's `envmap` reads — Mitsuba 3.9.1's lookup measured, u = atan2(x, −z) / 2π, v = acos(y) / π, +Y up); the `sky-probe` rung (RLT-REF-021: one probe, nothing else, views 0–10 for the dielectric and conductor L5 sweeps and a Lambertian probe); the sky-only switch (RLT-REF-019, `ReferenceSkyOnly`); `--gates A6`. Apparatus findings: the player's FOV setting overwrote a harness camera's declared FOV (fixed), and exterior reference rungs carried the weather table's fog medium and the haze floor despite RLT-REF-009 (fixed for the sky rungs; the other exterior rungs filed as #7148). A6 at HEAD, tier 3, engine ÷ reference: dielectrics 0 at every roughness (RLT-IBL-001, T9); conductors 0.993 / 0.759 / 0.570 at r 0.02 / 0.26 / 0.50, the `(1 − roughness)` heuristic (RLT-IBL-003), and 0 at 0.74 and 0.98 (RLT-IBL-002); Lambertian sky diffuse 1.010. Every row reports. Still owed at this entry: A17, the specular rows of the RLT-REF-008 mapping table and their RLT-REF-014 validation, the owner's L3 budgets (step 3) and step 4 | — |
| 43 | 2026-11-20 | Phase 4 entry, steps 1–2 for A17 (#6604), [baseline](../audits/MLIGHT_phase4_entry_A17_2026-11-20.tsv): the `sky-sun-plane` rung (an unoccluded Lambertian plane under the sky rungs' sky with the sun on) and `--gates A17` (linear `final`, SVGF bypassed, no jitter, against the reference with the sun as an emitter and the disc-free environment). At HEAD, tier 3, engine ÷ reference is 1.0022 with a relative error mean of 0.021 and p95 of 0.052: with the physical sun radius (RLT-SHD-007) the disc the probe bakes adds about 0.2 % to the plane, so RLT-IBL-010's change to content is expected to be small. Report-only until the L3 budgets | — |
| 44 | 2026-11-21 | Phase 4 entry, RLT-REF-008 / RLT-REF-014 specular rows (#6604), [evidence](../audits/MLIGHT_phase4_entry_A15spec_2026-11-20.tsv): the `materials-spec` rung (Disney-branch dielectric ρ 0.5 and conductor ρ 0.95 planes at the five L5 roughnesses, the material rung's three views) and `--gates A15-SPEC`, run with `DBG_DISABLE_MULTISCATTER` as V13 requires; A6's specular probes now run with the same bit (unchanged values). Dielectric planes read 0.978–0.999. Conductor planes read 0.31 at roughness 0.26–0.98 on every view (0.05–0.09 at 0.02, where the highlight is a sub-region spot): the light loop shades diffuse non-/π and specular physically normalised, so against emitters scaled by *k*<sub>exp</sub> = π every highlight is 1/π of the reference's. Owner (2026-11-21): a requirement, RLT-IBL-011, not a recorded difference; it ships as a Phase 4 mechanism with its own change declaration, A11 and A13 (§6 row 11) | owner: approved |
| 45 | 2026-11-21 | Phase 4 entry, step 3 (#6604): the owner's L3 budgets written into `docs/audits/MLIGHT_thresholds.tsv` with the A6 and A17 floors frozen. Owner (2026-11-21): sky specular probes \|energy ratio − 1\| ≤ 0.10 and p95 relative error ≤ 0.25 per roughness, a visibility argument (about 10 % of the energy is one 8-bit step at mid-grey) and the split-sum fit's published accuracy; the conductor at roughness 0.02 declared done (0.993); Lambertian sky diffuse and the A17 sun plane \|ratio − 1\| ≤ 0.005, their p95 declared done (SH9 order error, which no Phase 4 mechanism changes); drift margin 2× the frozen floor, as revs 13 and 20. The A17 budget sits above its 0.0022 baseline, so that row holds the term rather than measuring an improvement. The runner gains an `energy_error` row; judged at HEAD ([manifest](../audits/MLIGHT_phase4_entry_A6A17_judged_2026-11-21.tsv)) every dielectric and the conductors from 0.26 fail, the Lambertian energy fails (0.0105), and the done rows and A17 pass | owner: approved |
| 46 | 2026-11-21 | Phase 4 entry, step 4 (#6604): A11 against the Phase 3 exit capture (main + #7091 + PAF-012) reads 0 tiles outside tolerance on all five scenes, so no outside change is open; the Phase 4 anchors are captured ([manifest](../audits/MLIGHT_phase4_anchors.tsv)); the change declaration for RLT-IBL-011 is checked in before its code ([declaration](../audits/MLIGHT_phase4_declaration.tsv)), sized on an uncommitted spike of exactly that change: brighter only, frame +6.6 % (Cornell), +5.2 % (Prospector), +0.9 % (Whiterun), +0.3 % (MedTek), +6.3 % (Dugout), per tile up to +211 % on Cornell's glossy spheres; 1 520 tile entries. The remaining Phase 4 mechanisms are declared before their own commits. The entry is complete; mechanism work may start | — |
| 47 | 2026-11-21 | RLT-IBL-011 implemented (#6604): `include/lighting.glsl` scales the light loop's GGX lobe by π, both `triangle.frag` variants rebuilt, pinned by `light_loop_specular_is_in_the_non_pi_diffuse_convention`. A15-SPEC now judges each conductor at roughness ≥ 0.26 against its recorded Smith difference, computed per pixel from the engine's k = (r + 1)² ⁄ 8 against Mitsuba's exact separable G1: all twelve read 0.998–1.000 ([manifest](../audits/MLIGHT_phase4_ibl011_A15spec_2026-11-21.tsv)); A15's Lambertian and calibration rows, A16, A6 and A17 are unmoved. A11 against the Phase 4 anchors under the declaration committed before the code: 0 tiles outside on all five scenes ([A11](../audits/MLIGHT_phase4_ibl011_A11_2026-11-21.tsv)). A13 against the entry commit: every case within its Q8 ceiling (−0.27 to +0.14 ms) and every settled tier held ([A13](../audits/MLIGHT_phase4_ibl011_A13_2026-11-21.tsv)). Owner decisions on RLT-IBL-008 (2026-11-21): F2, the keyword-route conductors without a metal signal (Prospector 147, MedTek 113, Whiterun 22), accepted as one class, since the keyword classifier is the engine's stand-in for metal data the legacy formats do not author and at roughness 0.55 the split-sum weight keeps them satin; F1, dielectrics below roughness 0.2 (MedTek 1306, Dugout 365, Prospector 10), accepted as authored gloss; F3, FO4 materials off the engine's own 1 − smoothness rule (MedTek 265, Dugout 56), to be investigated (#7151), the rule itself accepted meanwhile as an unverified convention under #6606 | owner: approved |
| 48 | 2026-11-21 | RLT-IBL-001…004, RLT-IBL-010 and RLT-IBL-006 implemented (#6604), under the declarations committed before their code. Environment specular is the split sum from an exactly integrated table (`scripts/gen_env_brdf_lut.py`, set 1 / binding 26: a constant array cost the main pass +2 to +8.5 ms), with the probe mip above roughness 0.6, Lagarde's occlusion on the probe share, and the probe baked without the sun disc (`SKY_CUBE_SUN_DISC_OFF`); a GI path that leaves a Show Sky interior, or crosses a marked opening (binding 27, `GpuCamera` 384 B), reads the portal sky. Owner decisions (2026-11-21): the dielectric Fresnel gap as a recorded mapping difference (§6 row 7); the zero floors re-frozen at their current values; the p95 budget 0.45; RLT-IBL-006 in both interior modes. [Gates](../audits/MLIGHT_phase4_ibl001_gates_2026-11-21.tsv): every row passes except A15 `normal-plane-azimuth2` at 0.998461, its value since before Phase 4. [A11](../audits/MLIGHT_phase4_ibl001_A11_2026-11-21.tsv): 0 tiles outside on four scenes and one on Whiterun, a tile that moves between repeats of the same two binaries. [A13](../audits/MLIGHT_phase4_ibl001_A13_2026-11-21.tsv): eight of ten cases within their ceiling and every settled tier held; Prospector and Whiterun FSR read +0.75 / +0.56 ms against 0.53 / 0.48, and the [attribution](../audits/MLIGHT_phase4_ibl001_A13attr_2026-11-21.tsv) run measures them at +0.05 / +0.13 ms wall with every bracket within ±0.1 ms. [A12](../audits/MLIGHT_phase4_A12_2026-11-21.tsv) published on FO4 `DBTechHighSchool01` (the row's title corrected: FNV has no Show Sky interior, and Skyrim SE `AbandonedShackInterior` and FNV `NellisHangar1` cannot discriminate). [A9](../audits/MLIGHT_materials_2026-11-21.tsv) re-published: F3 narrowed to the materials its rule covers (#7151, [per-path table](../audits/MLIGHT_phase4_F3_paths_2026-11-21.tsv)) reads 0 on MedTek and Dugout; F1 and F2 as accepted in rev 47 | owner: approved |
| 49 | 2026-11-22 | RLT-IBL-004 measured and met, RLT-IBL-007 pinned (#6604). A new `contact-sky` rung (the contact rung's static casters on a specular-only conductor floor at roughness 0.74 under the probe-only sky) and A6 contact rows: with SSAO as the occlusion input the bands read 1.42 / 1.75 / 1.15 of the reference against 1.05 on open floor ([SSAO baseline](../audits/MLIGHT_phase4_contact_sky_ssao_2026-11-21.tsv)). Owner decisions (2026-11-22): the traced alternative RLT-IBL-004 names, one lobe ray per exterior probe pixel removing its own direction's sky radiance weighted G1(L) ⁄ (A + B), among five measured forms; the contact-row budget 0.20 (the open floor under rev 45's 0.10), the residual recorded as §6 row 12; RLT-IBL-007's time-of-day step as the contract test `the_sky_probe_bakes_every_frame_from_that_frames_composite_parameters`; A13's Prospector and Whiterun FSR cases of rev 48 accepted as noise; Whiterun A11 tile (37,20), mean +0.0225 against 0.0225 in every capture since rev 48, accepted as an undeclared rev 48 change at the tolerance edge (RLT-OPS-004), correcting rev 48, which called it frame noise. The declaration was committed before the code with no entries (every A11 scene is an interior or the Cornell room, which the exterior-only mechanism does not reach). [A6 and A17](../audits/MLIGHT_phase4_exit_gates_A6A17_2026-11-22.tsv): all 28 gated rows pass; contact bands 0.845 / 0.990 / 0.902, open floor 1.023, A17 0.9977. [A11](../audits/MLIGHT_phase4_ibl004_A11_2026-11-22.tsv): 0 tiles outside on four scenes, the accepted Whiterun tile on the fifth. [A13](../audits/MLIGHT_phase4_ibl004_A13_2026-11-22.tsv) against the rev 48 control: every case within its ceiling (−0.30 to +0.38 ms) and every settled tier held; its scenes are interiors, so the exterior ray's cost is not in it | owner: approved |
| 50 | 2026-11-22 | Phase 4 exit (#6604), on rev 49's evidence: A6 and A17 pass every gated row ([gates](../audits/MLIGHT_phase4_exit_gates_A6A17_2026-11-22.tsv)), A9 is re-published with F3 at 0 and F1 / F2 accepted ([A9](../audits/MLIGHT_materials_2026-11-21.tsv)), A12 is published on FO4 `DBTechHighSchool01` ([A12](../audits/MLIGHT_phase4_A12_2026-11-21.tsv)), A11 passes under the phase declaration with the owner-accepted Whiterun tile ([A11](../audits/MLIGHT_phase4_ibl004_A11_2026-11-22.tsv)), and A13 is within every Q8 ceiling ([A13](../audits/MLIGHT_phase4_ibl004_A13_2026-11-22.tsv)). RLT-IBL-001…004, RLT-IBL-006, RLT-IBL-007, RLT-IBL-010 and RLT-IBL-011 are met; RLT-IBL-008's flags are resolved. Phase 5 (#6599) waits on the RCG radiance cache (#7072) | owner: approved |
| 51 | 2026-11-22 | Review round 7 folded in: §3.1's hand-written state column replaced by the link to the generated Lighting fidelity table its own text promised (revision 50's §3.1 is the 2026-11-01 record); the owner set L1, L2 and L3 at S3 from their Phase 3 and 4 exits, recorded in ROADMAP; §9 records Phase 4 closed in rev 50 with its evidence and the fixes after it (#7268, #7269, `4adcb79b4`); RLT-IBL-004 scoped to the probe's share (#7269); the Tracking line's phase list on one line | claude: revise |
| 52 | 2026-12-01 | Review round 8 folded in: A17's command named as it exists at HEAD (`--gates A17`, not a test that was never written); RLT-GI-001 marked met by its Phase 1b floor pin `bounded_path_lights_two_diffuse_vertices_at_tiers_two_and_three`, named beside the ceiling test in A7; §3.1's Lighting fidelity table described as hand-maintained, not generated; RLT-PERF-006 measured as the sum of the phases' own GPU brackets with the tier pinned (rev 41's rule), the Phase 1b frame time only the 12 % denominator; rev 51 relabelled review round 7 (rev 39 is round 6); RLT-SHD-012's stale line reference dropped | claude: revise |
| 53 | 2026-12-05 | Review round 9 folded in. Owner decisions (2026-12-05): L1 is reported S2, not S3, until A2 and A4's thin rod have budgets (correcting rev 51); RLT-GI-005 is re-measured at Phase 5 entry and shipped or re-decided before its exit; Wave 2 titles get A9 and A11, not A13. Corrections: exterior sun radius in §6 row 4; the tier condition on RLT-IBL-004 and §6 row 12; #7148 closed; the A13 sky-probe-ray note added by `8a01d2c02` (#7370) recorded here; the uncited renderer claim in §1; RLT-IBL-007 states zero frames; RLT-GI-007 marked unclaimed for want of a floor; Met notes on RLT-REF-013, RLT-SHD-003, -007, -009, RLT-GI-004 and -009; scenario commands for A9, A11 and A13; exit readings in RLT-IBL-001, -002, -006 and -011 replaced by links to their evidence, with L1–L3 readings published in ROADMAP | claude: revise |
| 54 | 2026-12-05 | Owner approved revision 53: the review round 9 corrections and the three decisions of 2026-12-05. The RLT-GI-005 re-measurement is filed as #7759 and the Phase 5 issue (#6599) matches §9. RLT-GI-007's minimum is still unset, so it stays unclaimed | owner: approved |
| 55 | 2026-12-05 | RLT-GI-007 given its minimum: at least 99 % of floor-mask pixels more than 0.001 linear luminance above a same-seed capture with GI rays disabled (not met: 14.4 % as shipped, 99.7 % with the RT-LOD gate off); floor mask and readings checked in; A10 names the control. Corrections: the requirement's "not re-run at HEAD" was stale (A10 was re-published in rev 12 and rev 16), and those readings' "every pixel non-zero" is composite haze | claude: revise |
| 56 | 2026-12-05 | Owner approved revision 55: RLT-GI-007's minimum and its two corrections. The requirement is not met at approval, so it stays unclaimed | owner: approved |
| 57 | 2026-12-05 | Review round 10 folded in: the gates the `m-light` workflow runs (RLT-OPS-001 list widened to A14-A19, marked not met); §3.4's engine side since Phases 2 and 4; A7's box-rung command; RLT-IBL-009, RLT-SHD-005 / -006 and RLT-REF-016 publication state; M51's acceptance of RLT-EXP; missing Met notes; "every §8 metric" scoped to image metrics, with the other metrics' homes; RLT-PERF-005 wording; readings moved to links. #7671: the contact floor and validation plane normal map is linear at amplitude 0.5 (RLT-REF-014, RLT-CON-007); with the owner's go-ahead all ten A5 rows are re-frozen on it and an A5 band losing more than 1 % of its pixels now fails (§2; the 1 % limit is the implementation's choice). The owner approved the re-freeze and the guard, not yet the other changes in this row ([record](../audits/MLIGHT_a5_refreeze_2026-12-05.md)) | claude: revise |
| 58 | 2026-12-06 | Owner request (2026-12-06): rusty and worn metal on FO3 and FNV content is drawn as a matte dielectric, the first example the FNV motorbikes outside the Goodsprings Saloon (route `legacy_no_signal`, roughness 0.85, metalness 0; 1,595 of 2,057 material instances in a 3 × 3 ring read that pair; [dump](../audits/MLIGHT_legacy_mask_2026-12-06.tsv)). Adds RLT-IBL-012…015 (a legacy specular mask sets roughness and metalness per texel at the translation boundary, through the SMM map slots; the derivation's bounds; every other route unchanged; one shared derived map per source), the route `legacy_mask_map` and the term *specular mask* (§2), §6 row 13, §7.1's scope paragraph, A20, Phase 4b, V14–V16 and Q11, which the owner decided the same day: the recommendation (the 0.30 dielectric cap). Not yet approved as a revision. No code, shader, threshold or frozen floor changes | claude: revise |
| 59 | 2026-12-06 | Owner approved revision 58: RLT-IBL-012…015, the route `legacy_mask_map`, §6 row 13, A20, Phase 4b and Q11's decision (the 0.30 dielectric cap). V14–V16 and the Phase 4b issues are not filed yet | owner: approved |
| 60 | 2026-12-06 | Phase 4b issues filed: #7787 (the phase), #7784 (V14 census), #7785 (V15 registry), #7786 (V16 original shader use); the Tracking line names #7787. No requirement changes | — |
| 61 | 2026-12-06 | V14 closed (#7784): the [census](../audits/MLIGHT_v14_mask_census_2026-12-06.tsv) for FNV, FO3, Oblivion and Skyrim SE, from `env_mask_census` extended with `--textures` (a normal map's alpha decoded at mip 0, bucketed by mean). Scope paragraph of §7.1 states why Oblivion and Skyrim SE stay out. No requirement changes; the 1,532 high-mean shapes in `other` are a Phase 4b entry check | claude: revise |
| 62 | 2026-12-06 | V15 closed (#7785) from the registry, streaming and unload code: a derived map holds as an ordinary texture and shares through the DDS queue, with the engine's missing alpha decoder and the streaming-floor source named as Phase 4b work. Finding: two derived maps at the source's edge cost 2× the source's bytes, so RLT-IBL-015's cap needs the owner's choice before the change declaration. No requirement changes yet | claude: revise |
| 63 | 2026-12-06 | Owner decision (2026-12-06): derived specular-mask maps are BC4, built with the engine's own encoder (Q12, decided). V15 corrected: the engine has a CPU alpha decoder (`menuxml::tex`), and a BSA floor reads whole, so FO3 and FNV see mip 0. RLT-IBL-015 now names the format, the encoder, the key, the byte equality and a 0.01 error bound, each with its test. Not yet approved as a revision. No code, shader, threshold or frozen floor changes | claude: revise |
| 64 | 2026-12-06 | Owner approved revision 63: Q12 (derived specular-mask maps are BC4, built with the engine's own encoder), the corrected V15 row and RLT-IBL-015's format, key, byte-equality and error-bound requirements | owner: approved |
| 65 | 2026-12-06 | Phase 4b entry, the `other` check (the owner asked for the path listing): the high-mean masks in `other` are wet gore pieces on FNV (1,526 of 1,532) and FO3 (787 of 794), so no cloth, leather or skin sits in the top bucket; `env_mask_census` gains `--list-high <category>`. No requirement changes | claude: revise |
| 66 | 2026-12-06 | Phase 4b entry, the controls and the anchor (the owner chose the in-frame set plus a strict control): A20 now names its control regions, the porch and saloon wood, the Goodsprings door, GSEasyPete's skin and clothing at the bike pose, and the plaster ceiling of `CraftsmanHomesInterior01` as a second pose, and records the anchor captures at `7f7d97e67` for both poses. The strict control I had proposed as wood is plaster; the wood beside it has no mask. No requirement changes | claude: revise |
| 67 | 2026-12-06 | #7781 and #7782 fixed in `b952444d1`: the shadow filter drops differences inside the half-float storage resolution (`SHADOW_FILTER_RATIO_DEADBAND`; the GPU's float-to-half conversion rounds toward zero, which darkened every lit pixel by about 6e-4), and the A5 contact rungs export a 0.15 px Gaussian film filter in place of the one-pixel box. Unapproved wording: the film paragraph added to RLT-CON-001 (RLT-SHD-001's box clause is unchanged and covers A2). A4 `penumbra` `lit_band` p95 re-frozen (baseline 0.000898 -> 0.000673, floor 1.48e-6 -> 7.33e-6; its old baseline held the darkening), unapproved. The block band's worst pixel is 0.055, one pixel over #7782's 0.05, so that issue stays open ([record](../audits/MLIGHT_filter_storage_noise_2026-12-06.md)) | claude: revise |
| 68 | 2026-12-06 | Owner approved revision 67: the near-point film paragraph in RLT-CON-001 (0.15 px Gaussian on the A5 contact rungs) and the A4 `penumbra` `lit_band` p95 re-freeze (baseline 0.000673, floor 7.33e-6). The approval does not accept the block band's 0.055 worst pixel as a recorded difference; #7782 stays open on its 0.05 criterion | owner: approved |
| 69 | 2026-12-06 | Phase 4b entry, the change declaration (RLT-CNT-002) and the A11 anchors: an uncommitted spike of exactly RLT-IBL-012/-013 (BC4 roughness and metalness maps derived from a varying normal alpha, bound at the translation boundary; a flat alpha is left alone) was captured against anchors taken at `7f7d97e67` and sized per tile ([declaration](../audits/MLIGHT_phase4b_declaration.tsv), [anchors](../audits/MLIGHT_phase4b_anchors.tsv), [attribution](../audits/MLIGHT_phase4b_spike_2026-12-06.tsv)). **Findings:** the change is not three bikes. 177 of 920 tiles move on the A20 bike pose (130 are the bikes; the mobile home, the door and the porch posts carry masks too, so rev 66's door control was wrong for this frame), 182 of 920 in the interior pose and 179 of 545 on Prospector, every one darker: metalness 0.30 removes up to 30 % of the diffuse and a roughness 0.45 dielectric lobe does not return it at tier 0, so the bikes read darker rather than reflective in `final` (per tile, p95 up to 0.24 on the bike pose, 0.41 interior and 0.45 Prospector; mean up to 5 %, 12 % and 8 %). Whether that is the look the owner wants is the A20 judgement; the constants stay frozen until it. No requirement changes; the 7f7d97e67 anchors mean the exit compare must run a build that differs from it only by this phase | claude: revise |
| 70 | 2026-12-06 | Phase 4b built (`1307508a8`, `dbcf9425b`; FO3/FNV only, no shader change) and measured against the `7f7d97e67` anchors on a build that differs from them only by this phase. **A9:** no route other than `legacy_no_signal` moved on the A20 ring or the interior pose (`legacy_env_map` 18 and 22 instances, `legacy_keyword` 444 and 58, total instances 2,057 and 455 unchanged); `legacy_no_signal` lost exactly what `legacy_mask_map` gained (bike ring 1,595 → 642 + 953; interior 375 → 104 + 271; [bike](../audits/MLIGHT_a20_phase4b_materials.tsv), [interior](../audits/MLIGHT_a20_phase4b_interior_materials.tsv)). **A11** passes under the declaration on all seven scenes (cornell, whiterun, medtek, Prospector, both A20 poses, Dugout) with two notes. The exit compare found the first build derived nothing on the first interior load of a session (the references spawn before `populate_scene_runtime` installs the game; no declared Prospector or interior tile moved), fixed in `dbcf9425b`. And one tile the spike left inside tolerance, a20-bike (34,15), moves reproducibly (p95 0.0149 and 0.0164, mean −0.0005 and −0.0051), so it is added to the [declaration](../audits/MLIGHT_phase4b_declaration.tsv) after the code and says so there; its cause is not isolated. Dugout (Fallout 4, undeclared) failed one tile on its first run and passed on a re-run; the old binary re-run at the same seed fails a different tile, so that is run-to-run noise in that scene, not this phase. **A20** artefacts: [final](../audits/MLIGHT_a20_phase4b_final.png), [roughness](../audits/MLIGHT_a20_phase4b_roughness.png), [metalness](../audits/MLIGHT_a20_phase4b_metalness.png) and the interior pose's three views (`MLIGHT_a20_phase4b_interior_*`). The metalness view shows the derived mask on the bikes, the door and the posts; the bikes read slightly darker in `final`, not reflective, as the spike said. **RLT-IBL-015:** the pair equals the source's bytes by construction (byte-equality test on 4 × 4, 64 × 64 and non-square chains); the real bike mask round-trips within 0.0076 of the exact derivation (ignored test, New Vegas data); 68 normal maps were derived on the A20 ring in 592 ms of main-thread time on first load (57 ms at most for one). **A13:** frame p50 and `gpu_main_render` are unchanged within run-to-run noise on Prospector and the bike pose (3 interleaved runs each, tier pinned at 0; p50 31.6 / 31.1 / 30.9 ms old against 30.8 / 31.0 / 31.4 new on Prospector, 37.1 / 37.2 / 37.4 against 36.7 / 36.4 / 36.8 on the bike pose). The bike pose's worst frame is higher in all three pairs (`frame_max_ms` 164–193 old, 217–224 new); the derivation runs on the main thread during load, and whether to move it to a worker is open. Not approved as a revision. The constants stay frozen until the owner has judged the A20 captures | claude: revise |
| 71 | 2026-12-06 | The owner judged the A20 captures of Phase 4b ([bike pose](../audits/MLIGHT_a20_phase4b_final.png) against the [anchor](../audits/MLIGHT_a20_anchor_7f7d97e67_final.png), and the interior pose): accepted as they are, so Q11's constants (roughness 0.85 to 0.45, metalness 0 to 0.30) are frozen (RLT-IBL-013); the masked surfaces read slightly darker and not reflective in `final`, as the spike said, and that is the look. The owner also decided that the derivation moves to a worker, and confirmed it after the load-time measurement: the bike pose derives 68 maps (601 ms in total, median 4 ms, largest 58 ms), all inside the initial blocking load and none inside a rendered frame, and rev 70's worst-frame increase (217 to 224 ms against 164 to 193 ms) does not reproduce (three interleaved runs each: 215, 226 and 296 ms before the feature; 183, 258 and 263 ms synchronous; 229, 239 and 268 ms with the worker; equal p50s), so the worker is kept for streamed frames, where a synchronous derivation costs up to 58 ms per new large map on the thread that records frames and which no run has measured: RLT-IBL-015 gains the sentence that names it, with a late bind and a wait before any capture, which is my wording and is not approved. The Phase 4b entry's outside changes (RLT-OPS-004, Phase 4's exit against the `7f7d97e67` anchors) are attributed, and the owner accepted all of them as intended on 2026-12-06, so RLT-OPS-004 is settled for this phase: cornell's 58 tiles appear with c2fb49925 (#7372, environment specular compensated from its LUT) and not before (0 tiles at its parent 8a01d2c02); Prospector's 25 are 17 from the same commit and 8 from 2ced91b23 (#7767, blended surfaces lit by their authored alpha); Whiterun's 13 are 10 from c9e705a74 (Skyrim replaces the model root with the placement, which closed the kitchen floor the owner confirmed) and 3 from 8b80f01e4 (a race-skin addon whose every slot equipment covers is dropped), each found by bisection against the exit anchors (0 tiles at the exit commit itself); Dugout's 3 are noise (the same binary fails different tiles on reruns) and Med-Tek has 0. This row is the revision row RLT-OPS-004 asks for. No other requirement changes | claude: revise |
| 72 | 2026-12-06 | Owner approved the wording still open at this point: the remaining changes of revision 57 (review round 10: RLT-OPS-001 widened to A14-A19 and marked not met, §3.4's engine side, A7's box-rung command, the publication state of RLT-IBL-009, RLT-SHD-005 / -006 and RLT-REF-016, M51's acceptance of RLT-EXP, the missing Met notes, "every §8 metric" scoped to image metrics, RLT-PERF-005's wording, readings moved to links), the 1 % limit on an A5 band's lost pixels (kept at 1 %: the old map lost about half of four bands, 3014 pixels against a limit of 57 on the block band, and the fixed map loses none), and RLT-IBL-015's worker sentence (rev 71). No requirement changes | owner: approved |
| 73 | 2026-12-06 | #7782: the A5 contact film is 0.14 px (was 0.15 px, rev 67 and 68). A sweep of 0.10 to 0.15 px in steps of 0.01 against one engine capture puts the block band's worst pixel at 0.026, 0.031, 0.037, 0.043, 0.049 and 0.055 and the plank band's p95 at 0.0115, 0.0109, 0.0104, 0.00999, 0.00970 and 0.00949 (limit 0.0101); 0.14 px is the widest that meets #7782's 0.05 and leaves the plank's gated limit a 4 % margin (0.13 px passes both with a 1 % margin). The owner chose 0.14 px on 2026-12-06. RLT-CON-001's paragraph names 0.14 px and the block band's worst pixel as 0.049; the A5 gate on that build passes every judged row and no row is re-frozen ([record](../audits/MLIGHT_filter_storage_noise_2026-12-06.md), [manifest](../audits/MLIGHT_filter_storage_noise_2026-12-06_film_0.14.tsv)). The owner approved the width; the paragraph's changed numbers follow from it | owner: approved |
| 74 | 2026-12-07 | Review round 11 folded in. Corrected: §2's specular-mask row and §6 row 13 now state what Phase 4b built and measured, with a CS wiki source for Oblivion and **Phase 0: verify** for FO3 and FNV; Phase 4b's closure recorded; the design section written in Material Abstraction. Recorded as not met: height-mapped materials (RLT-IBL-012), a second clamp mode (RLT-IBL-015, found while folding), Phase 4b's exit manifest and the FO3 A20 pose. **New wording, not approved:** RLT-G-007 with a scope sentence and a §3.3 row; RLT-IBL-015 split into 015…019, with 018 reading the byte cap against the source's full size; RLT-CNT-004 (pin texture streaming in content captures); the open items added to Phase 5's exit; A20 as a report. V14, V15 and A20 detail moved to an audit record. No code, shader, threshold or frozen floor changes | claude: revise |
| 75 | 2026-12-09 | Review round 12 folded in. Corrected against HEAD: RLT-IBL-015's clamp-mode case is met (`0b62670ea`, after rev 74) and RLT-IBL-018's budget sentence now says a pair counts from submission (`0d1f7f80c`); the Material Abstraction design's matching two paragraphs are corrected with it. §2's specular-mask row cites xEdit's FO3 / FNV TXST definitions (`TX01` "Normal Map / Specular", the no-specular `DNAM` flag) and the GECK wiki's TextureSet page, and V16 is narrowed to how the shader uses the alpha. RLT-IBL-012's pre-change history moved to the Phase 4b record. Phase 5's open items gain RLT-IBL-014, -018, -019, -020 and RLT-CNT-005. A document-map row for the Texture Streaming PRD. **New wording, not approved:** RLT-IBL-012 names its game check (`ScriptGame::is_fallout3_nv` in the spawn hook) as the translate step (R5); RLT-IBL-015 keeps one-per-source sharing, its registry clause folded into RLT-IBL-018, and its per-frame cost clause split out as RLT-IBL-020 (met in rev 70 for Prospector and the bike pose); RLT-CNT-004 adds A12 and requires the manifest to record the value; RLT-CNT-005 (A11 refuses a capture whose streaming value differs from its anchor's). No code, shader, threshold or frozen floor changes | claude: revise |
| 76 | 2026-12-09 | RLT-CNT-004 met for A11, A12 and A13: `baselines.py` and `portal_sky.py` pin `render.texture_streaming` in every run's settings file and record it (`scripts/m-light/streaming.py`); A20 still records none. RLT-CNT-005 met: `content.py compare` refuses a capture whose recorded value differs from its anchor's, or that records none. Phase 5 rows updated. | claude: revise |
| 77 | 2026-12-09 | RLT-IBL-015's owed registry test added: `a_derived_map_is_one_slot_per_clamp_mode_shared_by_every_material` drives the texture registry with the binding's calls (one slot and one upload per role and clamp mode, shared by every material). Its Phase 5 row removed. | claude: revise |
| 78 | 2026-12-09 | RLT-IBL-012's height-map exception measured (FNV 63, FO3 60 masked shapes with a separate height map; 11 TXST per game author a parallax map) and, at the owner's choice, to be narrowed to a height stored in the normal alpha. Its change declaration (RLT-CNT-002) is checked in before the code: no A11 scene changes. | claude: revise |
| 79 | 2026-12-09 | RLT-IBL-012 met for height-mapped materials: `reads_specular_mask` skips only a height stored in the normal alpha, pinned by `a_height_map_disqualifies_only_a_height_stored_in_the_normal_alpha`. Its Phase 5 row now names the A11 run owed against the rev 78 declaration. | claude: revise |
| 80 | 2026-12-09 | RLT-IBL-019 met: `the_bike_mask_round_trips_within_one_hundredth` run at `216e62224`, worst texel error 0.0076 (bound 0.01). Its Phase 5 row removed. | claude: revise |
