# #6844 — investigation, 2026-12-27 (at `7f192a94b`)

## Cause: the water-side caustic deposit adds light

`water.frag` splats sun onto the bed pixel under each visible water fragment
(`waterCausticAccum`); `composite.frag` adds `albedo * radiance` on top of the
finished water colour. The bed already receives the full direct sun, so the
deposit is a second copy, and it is not attenuated by the water.

FO4 Commonwealth, hour 12, mean linear radiance inside the water:

| Pose | caustics on | caustics off | neutral prototype |
|---|---|---|---|
| A, cell (-21,22): `--camera-pos -84864,7550,-89868` | 0.1603 | 0.0684 | 0.0723 |
| B, cell (-21,19): `--camera-pos -83328,7550,-79500` | 0.2105 | 0.0985 | 0.1129 |

Both with `--camera-forward 0,-0.5,-0.866 --fly --radius 2`.

With the deposit off, both poses read clearly as water. With it on, B reads as
a lit gravel bed. The deposit exists only where its source water pixel is on
screen, which draws hard-edged rectangles (brighter inside).

## Prototype (reverted): energy-neutral redistribution

Deposit at the wave-refracted landing point, subtract the same amount at the
flat-water landing point (two's complement in the r32ui image, read as int in
composite). Mean brightness returns to the caustics-off level, but the troughs
clip to black, a grid pattern shows, and pose B keeps a visible rectangle from
the pattern's contrast. It needs transmission attenuation and filtering before
it could ship. Patch: `/mnt/data/tmp/byro-6844/prototype-neutral-caustic.patch`.

## Not measured

FNV, FO3, Skyrim and Oblivion shores; original-game reference frames.
The earlier shore-fade theory stays refuted (issue comment, 2026-11-10).
