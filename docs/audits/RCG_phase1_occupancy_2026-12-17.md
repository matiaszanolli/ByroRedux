# RCG Phase 1 — radiance cache occupancy under the finer voxels (2026-12-17)

[The level band](RCG_phase1_level_band_2026-12-17.md) replaced the old level scheme (voxel edge ÷ distance 2.6 to 6,630) with a
logarithmic series that holds 0.0125 to 0.05 of the camera distance, and its "What this does not show" section left the entry count
at the finer voxels unmeasured. This measures it on a radius-12 exterior of Fallout New Vegas and Fallout 4, against the pre-band
build. Raw rows: [RCG_phase1_occupancy_78b50f4b1.tsv](RCG_phase1_occupancy_78b50f4b1.tsv). RTX 4070 Ti, release builds, headless
under xvfb, `--rt-test-lod-telemetry`, ray-quality tier pinned.

**Result.** No overflow and no entry-count defect. Peak occupancy was 38,691 of 1,048,576 slots (3.7 %). The pre-band build held 4 to
5 entries on the same FNV frames. The finer band does leave level-0 and level-1 lookups that miss at the lower update rates (about
12 % of lookups at tier 2, 1 % at tier 3 in 4K); that is a fill-rate effect, not an occupancy one. RCG-MEM-003's Q6 occupancy limit is
the owner's to write at the entry of the phase that first measures it; this note records the numbers and decides nothing against a limit.

## What was measured

`gi.cache` on an engine held open with `--bench-hold` after 120 bench frames (`--bench-mode renderer-static`), two or three reads
about 3 s apart. `occupancy` is the number of slots with a non-zero key that survive the frame's resolve pass; `evictions` is the
number the same pass dropped (stale for more than `cacheStaleFrames` = 4 frames, or a non-finite sample with no history). The header
words are zeroed each frame, so both are per frame, not cumulative. A slot holds one voxel, so occupancy counts slots, not voxels
touched: two voxels that map to one slot overwrite each other.

| | Pre-band | New band |
|---|---|---|
| Binary | detached worktree at `f516fbcab`, own release build | `target/release/byroredux` of `main`, built 2026-12-17 21:01 |
| Level scheme | 64 / 4 / 8, top level from 158 BU | 17.5 / 4 / 350, band 0.0125 to 0.05 |

The new-band binary was built from the working tree that became `ea7aee07e` (committed 21:06); `78b50f4b1` after it is
documentation only. The binary was not compared byte for byte against a build of the commit.

Scenes: FNV `--grid 0,0 --radius 12`; FO4 `--grid 0,0 --radius 12 --wrld Commonwealth` with the base meshes, textures 1 to 9, the
texture patch and the materials archive. Two FNV poses, both at the eye position (2048, 8327.28, −1848):

- **spawn**: the default pose, yaw 0, pitch −26.6°. A standing eye on a hillside, looking down at the slope and grass.
- **horizon**: the same position with `--camera-forward 0,0,-1`, which shows the slope, far terrain and sky.

FO4 ran at its default spawn, (2048, 865.62, −1848); its orientation was not recorded.

## Occupancy

| Scene, pose, tier, window | Build | Occupancy (of 1,048,576) | Evictions | Fragments |
|---|---|---|---|---|
| FNV spawn, 2, default | pre-band | 4, 5 | 0 | 1.24 to 1.26 M |
| FNV spawn, 2, default | new | 16,490, 13,413 (1.3 to 1.6 %) | 1,164, 980 | 1.25 to 1.26 M |
| FNV horizon, 2, default | pre-band | 5, 5, 5 | 0 | 1.75 M |
| FNV horizon, 2, default | new | 18,626 to 18,774 (1.8 %) | 1,403 to 1,427 | 1.75 M |
| FNV horizon, 3, default | new | 22,100 to 22,262 (2.1 %) | 1,425 to 1,498 | 1.75 M |
| FNV horizon, 3, 3840×2160 | pre-band | 5, 5, 5 | 0 | 15.9 M |
| FNV horizon, 3, 3840×2160 | new | 38,605 to 38,691 (3.7 %) | 1,143 to 1,229 | 15.9 M |
| FO4 spawn, 2, default | new | 23,365, 23,244, 22,384 (2.1 to 2.2 %) | 1,693 to 1,927 | 4.2, 4.2, 5.3 M |
| FO4 spawn, 3, default | new | 28,689, 28,669, 27,855 (2.7 %) | 1,827 to 1,866 | 4.2, 4.2, 5.3 M |

- **Reads agree within a run.** The FNV horizon reads vary by under 1 %; the two spawn reads differ by 23 %. FO4's third read has
  5.27 M fragments against 4.18 M in the first two, so the scene or camera state moved (that run logged a 12 s frame with physics
  explosion warnings); its occupancy is 3 to 4 % lower.
- **Pixels do not set the count.** Tier 3 at 3840×2160 has 9.1 times the fragments of tier 3 at the default window and 1.74 times
  the occupancy. At the default window `fragments` is about 1.9 times the pixel count (1.75 M against 0.92 M), so the counter
  includes overdraw.
- **The tier moves it little.** Tier 3 updates one path per 4×4 block, tier 2 one per 5×5 (1.56 times as many paths); occupancy
  rose 1.19 times on FNV and 1.23 times on FO4.
- **Evictions are 3 to 9 % of occupancy per frame** on the new band (3.0 to 3.2 % at 4K tier 3, 6.4 to 8.6 % elsewhere) and zero on the pre-band build, whose five entries never go stale.
- **Pre-band put nearly every lookup on level 7.** On the horizon pose 33.2 % of pixels looked up level 7 (voxels 1,048,576 BU across) and 0.04 % level 6; the lookups were 33.2 % of pixels in all, with 4 to 5 entries in the table.

## Where the lookups land, and the ones that miss

`render.debug radiance_cache` at the horizon pose, one capture per configuration, classified pixel by pixel against the shader's
palette after sRGB encoding (palette distance p99 under 1 on every capture). Shares are of the classified pixels, which exclude the
HUD corner and the crosshair.

| | No lookup | Grass | Black | Miss, level 1+ | Hit |
|---|---|---|---|---|---|
| New, tier 2, default | 51.68 % | 12.48 % | 4.87 % | 1.75 % | 29.22 % |
| New, tier 3, default | 51.25 % | 12.37 % | 4.13 % | 1.20 % | 31.06 % |
| New, tier 3, 3840×2160 | 51.49 % | 12.15 % | 2.68 % | 0.23 % | 33.45 % |
| Pre-band, tier 2, default | 51.72 % | 12.45 % | 2.60 % | 0 | 33.23 % |

- **Grass is not a lookup.** `groundcover_blade.frag` and `water.frag` paint `RENDER_DEBUG_NON_PARTICIPANT_GREY` (linear 0.08, 80 in
  the PNG) on every raw debug view. Read as the shader's grey ramp, those pixels look like level-2 misses.
- **Black is ambiguous.** It is the sky background or a level-0 miss. In the pre-band capture all 2.60 % sits in the top 15 % of
  the frame, so that is the sky. The new captures have more black, and less of it at the top as updates per frame fall (60 %, 69 %,
  94 % of it in the top 15 %).
- **Hits sit on levels 0 and 1.** New, tier 2: level 0 10.13 %, level 1 18.88 %, level 2 0.20 % of pixels.
- **Derived miss share.** Counting black above the 2.60 % sky baseline as level-0 misses, lookups are 33.2 to 33.8 % of pixels in
  all four captures (the baseline predicts they agree) and the share of lookups that miss is:

| | Black above the sky | Miss, level 1+ | Miss share of lookups |
|---|---|---|---|
| New, tier 2, default | 2.27 % | 1.75 % | 12.1 % |
| New, tier 3, default | 1.53 % | 1.20 % | 8.1 % |
| New, tier 3, 3840×2160 | 0.08 % | 0.23 % | 0.9 % |
| Pre-band | 0 | 0 | 0 % |

- **The telemetry `miss_fraction` is not this.** It read 0.69 to 0.72 on the new band and 0.55 on the pre-band build, because it counts
  every traced path that got no cache result, including paths that reach no surface. The pre-band 0.55 is that second kind alone.

## Reading

- **Entry count is bounded by what the scene presents**, not by update rate or screen size: 9 times the pixels gave 1.74 times the
  entries. The measured peak, 3.7 %, leaves a factor of 27.
- **The table does not grow with the radius** because it is a constant 64 MiB buffer (`CACHE_ENTRY_COUNT` = 2^20). Occupancy at
  another radius was not measured.
- **Misses fall as update paths per voxel per frame rise.** Tier 2 to tier 3 at one window cut the derived miss share from 12.1 %
  to 8.1 %; nine times the update paths cut it to 0.9 %. A level-0 voxel is 25 cm wide, so at 1280×720 many are touched by few or
  no update paths in a frame. Whether raising the update fraction or the stride is worth its cost is a Phase 1 trade-off against
  RCG-PERF-004 and was not measured.
- **For a table this empty, a hash collision is rare.** With a uniform hash the expected share of voxels that lose their slot to
  another is about half the load, under 2 % at 3.7 %. That is an expectation, not a measurement.

## What this does not show

- **One spot per game.** FNV cell (0, 0) at two poses and the FO4 default spawn. No interior, no other radius, no tier 0 or 1, no
  Skyrim or Starfield. The FO4 pose is not a horizon view, and its orientation is unknown.
- **No limit to judge against.** Q6 is unwritten. RCG-MEM-002 still has no test that overfills a table and no overflowed-insert header
  word, so the behaviour at 100 % load is neither measured nor tested.
- **Few frames.** Runs were held at 120 bench frames plus a few seconds; FNV frames took about 230 to 350 ms and the FO4 frames I sampled
  1.3 to 12 s, so each read follows a handful of frames. Reads within a run agree (FNV), except FO4's third.
- **One capture per debug-view configuration**, and the level-0 miss share rests on the sky baseline above, taken from the pre-band
  capture at the same pose and window.
- **The pre-band comparison spans a few minutes of wall time on a Vortex-managed install**, where loose files can redeploy. Fragment
  counts agree within 1.3 % between the builds on the spawn pose and within 0.1 % on the horizon pose.
- **No timing.** Nothing here measures the cost of the update or resolve passes at these occupancies.
- **An underground attempt was discarded.** The first height sweep at y ≤ 4,000 sat below the terrain (about 8,200 BU there) and
  returned an empty frame with frozen counters; none of its readings are used.

## Reproduce

Hold an engine and read the cache from `byro-dbg` (`BYRO_DEBUG_SERVER=1 BYRO_DEBUG_PORT=<port>`; commands on stdin, ending in
`.quit`), launched from the repo root:

```
xvfb-run -a target/release/byroredux --esm "$D/FalloutNV.esm" --grid 0,0 --radius 12 \
    --bsa "$D/Fallout - Meshes.bsa" --textures-bsa "$D/Fallout - Textures.bsa" --rt-test-lod-telemetry \
    --camera-pos 2048,8327.28,-1848 --camera-forward 0,0,-1 --rt-test-ray-quality-tier 2 \
    --bench-frames 120 --bench-mode renderer-static --bench-hold
```

then `gi.cache` (three reads, a few seconds apart) and `cam.where`. The spawn pose omits `--camera-pos` and `--camera-forward`; the 4K
rows add `--window-size 3840x2160`; the pre-band rows run the same line from a worktree at `f516fbcab`. The debug-view captures are
`render.debug radiance_cache`, a few seconds, then `screenshot <name>.png` (written under the engine's `screenshots/`), classified
against the palette in `triangle.frag` (`hue = (1 − level / 7) × 2 / 3` for a hit, `level / 7` grey for a miss, magenta for no
lookup, then sRGB encoding). Run the engine from a headless session with `env -u WAYLAND_DISPLAY -u XDG_SESSION_TYPE`, and only when no
other engine is running (port 9876).
