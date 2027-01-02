# Combustion proxy lighting regression

Run the [response test](../../scripts/m-light/fire_response.py) with a release
build on a ray-query Vulkan device. The capture step needs an X11 display.
Scoring uses Python with NumPy and OpenEXR.

```sh
python3 scripts/m-light/fire_response.py /tmp/fire-response --binary target/release/byroredux
python3 scripts/m-light/fire_response.py /tmp/fire-response
```

The second command rechecks saved frames. Add `--measure-only` to report
a baseline that fails the thresholds. Use separate output directories per build.

## What the test measures

The static combustion lab injects a prescribed signal at the emission moment
producer before quantization. This isolates the lighting path from physical
cooldown. The source ignites on frame 12, jumps 3.1 m on frame 24, turns off
on frame 36 and alternates between full and quarter power every four frames
from frame 48 through 79. Two launches per case interleave even and odd frames
to accommodate the readback delay.

The test scores 288 linear direct-light EXRs at 640×360. For each history
setting it subtracts a matched run with derived lights disabled, then normalizes
each floor patch by its own steady response. Movement uses the midpoint of
each patch's two plateaus. The flicker measurement uses the fundamental of
four cycles. The gain includes the renderer's nonlinear power response, so
the test compares filtered gain against raw gain. The CSV files retain the
four patch measurements before normalization.

## RTX 4070 Ti results

The baseline includes the same scripted source with frame-slot consumption.
The final configuration publishes moments and lights before cluster culling,
checks receiver-local energy and centroid changes, attenuates selected
surface samples through smoke and splits dispersed emitters within budget.

| Filtered direct lighting | Baseline | Final |
| --- | ---: | ---: |
| Ignition to 10% | 2 frames | 0 frames |
| Ignition to 90% | 2 frames | 0 frames |
| Displacement, old and new patch crossings | 2 frames each | 0 frames each |
| Extinction to 10% | 2 frames | 0 frames |
| Residual at eighth sample including extinction frame | 31.72% | 0.00% |
| Flicker phase lag | 1.847 frames | 0.000 frames |
| Flicker gain | 2.101 | 1.306 |

Raw gain was 1.303 in the final run. The raw and filtered paths both passed.
The same-frame pass alone fixed the raw delay, but the filtered path still
retained 41.26% at the eighth extinction sample before the local history
change. These measurements cover direct illumination in the fixed view.
Off-camera smoke lies outside the sampled grid.

## GPU timings

Median GPU timestamps in milliseconds over three runs per scene at 1280×720,
TAA and ray quality tier 3. The fire candidate interval includes early
transport and moment generation. The volumetrics interval covers the later
lighting and integration pass.

| Scene | Fire candidates | Volumetrics | Main render |
| --- | ---: | ---: | ---: |
| Close flame | 0.282 | 0.308 | 8.330 |
| Blast at two seconds | 0.420 | 0.306 | 5.151 |

Smoke attenuation uses four trilinear samples per selected visible proxy and
shares the geometry visibility query. A single close-flame main-pass sample
measured 8.708 ms before smoke attenuation and 8.178 ms after it. These
whole-pass timings include frame variation and cannot resolve the incremental
cost of the texture reads.
