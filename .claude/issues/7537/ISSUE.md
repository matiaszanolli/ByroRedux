# #7537: Renderer: about half of engine processes run the lit geometry phases 2.3x slower for their whole life

State at fetch: OPEN

Labels: renderer, medium, performance

**Severity**: MEDIUM (measurement reliability; whether players are affected is unknown)
**Found by**: the #7432 A/B, 2026-11-29, at `136fd0f07`

## Observation
On one machine (RTX 4070 Ti), about half of the engine processes run some GPU phases about 2.3x slower for their whole life. Same binary, arguments and camera path.

`main_render` per-frame p50, Oblivion exterior boundary pose, trees on:

| | fast processes | slow processes |
|---|---|---|
| `main_render` | 8.72-8.89 ms | 19.52-20.09 ms |
| opaque phase | about 5.5 ms | about 14.6 ms |
| ground-cover models | about 1.3 ms | about 3.4 ms |
| ground-cover blades | about 2.0 ms | about 1.9 ms |

Ground-cover model time separates the two modes (1.3-1.5 against 3.3-3.4 ms in every arm). Runs that overlapped another compile or engine read in between and are left out. Of the 30 clean runs, 15 were fast and 15 slow.

## What it is not, on the evidence
- **Downclocking:** the slow runs sat at P0 with higher, steadier clocks than the fast ones.
- **Another GPU user:** `nvidia-smi pmon`, sampled each second in the last 18 runs, showed none in any slow run.
- **A different scene:** a slow and a fast run of the same arm printed identical per-frame `state_hash` values, and fragment-invocation, TLAS and draw counts match within an arm. The ray tier was pinned at 3.

The cause is unknown.

## Not tested
Other scenes and games; a real display instead of Xvfb; without `BYRO_PROFILE=1`; whether a process ever changes mode while running.

## Why it matters
The gap (about 8 to 11 ms of `main_render`) is far larger than the effects renderer A/B runs try to measure. A few interleaved runs can report a difference of either sign that is only the mode mix. Any `main_render` comparison on this machine needs to separate the modes first. It also changes the effect size: the #7432 delta was +1.04 ms between fast runs and +3.48 ms between slow ones.

## Reproduce
Release build, from the Oblivion `Data` directory, under Xvfb with `BYROREDUX_PRESENT_MODE=immediate BYRO_PROFILE=1 RUST_LOG=info,byroredux_renderer::vulkan::gpu_timers=info`:

```
byroredux --esm Oblivion.esm --grid 0,0 --radius 1 --wrld Tamriel --bsa "Oblivion - Meshes.bsa" --textures-bsa "Oblivion - Textures - Compressed.bsa" --upscaler taa --window-size 1280x720 --rt-test-ray-quality-tier 3 --bench-mode renderer-stepped --bench-camera grid-cross --fly --bench-frames 900
```

Run it several times and compare the `gpu_geometry phases:` log lines. Local logs and scripts: `/mnt/data/tmp/ab-7432/`, `/mnt/data/tmp/ab-7432b/`, `/mnt/data/tmp/ab-7432-scripts/`.

## Acceptance Criteria
- [ ] The cause of the two modes is identified, or a check is documented that tells which mode a run is in
- [ ] Either the slow mode no longer happens, or the bench and audit harnesses report the mode so runs from different modes are not compared
