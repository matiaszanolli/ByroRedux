# Fire lighting on the RTX 4070 Ti (#6537)

The GPU reads the previous completed frame slot’s 8×4×8 emission grid, combines four bins per block and ranks the occupied blocks by emitted power. One workgroup adds up to 64 candidates to the authored light list before cluster culling. This keeps the existing ReSTIR-DI selection and shadow rays. The CPU readback and 4× gain are gone. The maximum derived cull radius is 7.3 × 70 × 2 = 1,022 BU, below the 1,024 BU warning threshold.

A block is suppressed when its centroid and an authored local light share a transported source volume. This uses the existing conservative bounding sphere. The close-flame lab with derived lights disabled loses the floor glow. The source still renders through the volume pass. The lab exercises the shadow path, though these captures alone cannot establish shadow accuracy or rule out all overlaps in authored scenes.

## Noise review

The reported frame reused a bounce direction across four frames during camera motion. The revised shader refreshes that direction every frame with a nonempty fire-light suffix. Near emitters use the midpoint in angle across the froxel depth interval, weighted by the reciprocal probability density. Sampling on the centre ray keeps the phase calculation aligned with the light field.

![Three matched crops at twice their original size](fire-volumetrics-phase5/comparison.png)

Close flame · [Original](fire-volumetrics-phase5/s1-original.png) · [Reported](fire-volumetrics-phase5/s1-reported.png) · [Revised](fire-volumetrics-phase5/s1-revised.png)

Nuclear blast · [Original](fire-volumetrics-phase5/s3a-original.png) · [Reported](fire-volumetrics-phase5/s3a-reported.png) · [Revised](fire-volumetrics-phase5/s3a-revised.png)

Each crop is 228×110 pixels. Its top-left corner is (530,164), (60,568) or (1062,210) in the 1280×720 image. For each RGB mean intensity I in 8-bit units, the table gives the standard deviation of (I[y+d] + I[y−d] − 2 I[y]) / √6 over valid rows. Smaller values mean less spatial variation at that spacing. Shading, quantization and edges also affect these measurements. They cover a single frame and cannot measure flicker.

| Region | Pixel spacing | Original | Reported | Revised |
|---|---:|---:|---:|---:|
| Wall | 9 | 0.516 | 0.863 | 0.468 |
| Floor | 9 | 0.542 | 0.763 | 0.570 |
| Right wall | 9 | 0.675 | 1.128 | 0.592 |
| Wall | 1 | 0.280 | 0.328 | 0.302 |
| Floor | 1 | 0.323 | 0.488 | 0.443 |
| Right wall | 1 | 0.278 | 0.302 | 0.284 |

The wider pattern fell 46%, 25% and 48% against the reported image. Fine floor variation remains 37% above the original. Visual acceptance is pending.

## GPU timestamps

Vulkan selected the NVIDIA GeForce RTX 4070 Ti. The release build used the Phase 5 changes with unrelated in-progress app and neural denoiser edits excluded. Captures used Xvfb, TAA, ray quality tier 3, 1280×720, a 160×90×64 froxel grid and renderer-stepped simulation. Each column uses three final-frame GPU timestamp samples per scene. Passes overlap or nest. The candidate bracket runs before cluster culling, outside the volumetrics bracket. The original CPU reduction had no GPU timestamp.

### Close flame

The camera pans for 300 frames. All runs reached simulation time 5.033344 s with state hash `d40172f03c9f46f5`.

| Pass | Original median (ms) | Revised median (ms) | Δ (ms) | Revised range (ms) |
|---|---:|---:|---:|---:|
| `main_render` | 8.587 | 8.825 | +0.238 | 8.420–9.208 |
| `svgf` | 2.002 | 1.890 | -0.112 | 1.706–2.016 |
| `shadow_filter` | 1.273 | 1.169 | -0.104 | 0.985–1.295 |
| `sky_cube` | 0.376 | 0.376 | +0.000 | 0.374–0.378 |
| `cluster_cull` | 0.191 | 0.223 | +0.032 | 0.208–0.253 |
| `composite` | 0.450 | 0.470 | +0.020 | 0.454–0.911 |
| `bloom` | 0.039 | 0.040 | +0.001 | 0.039–0.043 |
| `taa` | 0.055 | 0.053 | -0.002 | 0.052–0.054 |
| `presentation` | 0.014 | 0.014 | +0.000 | 0.014–0.015 |
| `volumetrics` | 0.883 | 0.601 | -0.282 | 0.600–0.758 |
| `volumetrics_inject` | 0.793 | 0.460 | -0.333 | 0.458–0.608 |
| `volumetrics_integrate` | 0.027 | 0.025 | -0.002 | 0.024–0.029 |
| `volumetrics_local_sim` | 0.058 | 0.111 | +0.053 | 0.111–0.116 |
| `fire_candidates` | — | 0.006 | — | 0.006–0.006 |

### Nuclear blast at two seconds

The camera pans for 600 frames. All runs reached simulation time 10.033352 s with state hash `be390d346b8761a5`.

| Pass | Original median (ms) | Revised median (ms) | Δ (ms) | Revised range (ms) |
|---|---:|---:|---:|---:|
| `main_render` | 5.912 | 6.152 | +0.240 | 5.970–6.506 |
| `svgf` | 1.605 | 1.571 | -0.034 | 1.347–1.734 |
| `shadow_filter` | 0.732 | 0.720 | -0.012 | 0.458–0.861 |
| `sky_cube` | 0.446 | 0.448 | +0.002 | 0.442–0.456 |
| `cluster_cull` | 0.183 | 0.204 | +0.021 | 0.185–0.284 |
| `composite` | 0.936 | 0.911 | -0.025 | 0.903–0.921 |
| `bloom` | 0.047 | 0.045 | -0.002 | 0.045–0.046 |
| `taa` | 0.057 | 0.060 | +0.003 | 0.059–0.085 |
| `presentation` | 0.017 | 0.017 | +0.000 | 0.017–0.017 |
| `volumetrics` | 0.667 | 1.022 | +0.355 | 0.847–1.062 |
| `volumetrics_inject` | 0.567 | 0.578 | +0.011 | 0.569–0.806 |
| `volumetrics_integrate` | 0.029 | 0.063 | +0.034 | 0.030–0.348 |
| `volumetrics_local_sim` | 0.067 | 0.145 | +0.078 | 0.128–0.241 |
| `fire_candidates` | — | 0.007 | — | 0.007–0.008 |

The volumetrics median fell by 0.282 ms for the flame and rose by 0.355 ms for the blast. The latter varied across runs, especially integration. Main rendering took longer in both scenes. These short samples establish the pass costs for these captures. Longer runs would be needed to estimate sustained performance.

## Reproduction

Run the [capture script](fire-volumetrics-baseline/capture.sh) on each release binary with `BYRO_CAPTURE_EXTRA="--rt-test-ray-quality-tier 3"`. Pass the same output directory, three repeats and the prefixes `s1` and `s3a` in turn. The [aggregator](fire-volumetrics-baseline/aggregate.py) reads the final benchmark line of each log. The revised images use run one. The original and reported images use run three.
