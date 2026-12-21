# RCG Phase 1 — level steps on the receding plane, with a canopy that makes the cache the thing being measured (2026-12-21)

[The 2026-12-17 measurements note](RCG_phase1_cache_measurements_2026-12-17.md) listed the RCG-LOD-002 threshold as "not
publishable" and read "no step attributable to the cache (5.57 against 5.42)". This note shows that reading was taken on a lab
the cache never reached, adds a canopy to the lab so it does, and measures the step at the two level boundaries the frame
resolves. Raw rows: [RCG_phase1_level_step_2026-12-21.tsv](RCG_phase1_level_step_2026-12-21.tsv). RTX 4070 Ti, dev-profile
engine (`optimized + debuginfo`) under xvfb, `--recede-lab --recede-lab-canopy`, 1920×1080 native (`--upscaler taa
--rt-test-no-jitter`), eye 210 BU (3 m) over the plane, looking level, `--rt-test-ray-quality-tier 2` (the manifest's `tier=3`
column is the runner's default and is not what the engine ran at: every engine log reads `rt_tier=2`).

**Result.** No Phase 1 threshold is published; this is what the cache measures.

- At the **level 0 to 1** boundary (20 m) the cache's luminance over the control's shows no step above the lab's own noise:
  −0.17 % of the final view in both runs, against a null standard deviation of 0.28 to 0.29 %.
- At the **level 1 to 2** boundary (80 m) it shows a small step in the same direction on both runs: **−0.48 %** of the final
  view (−0.484 % and −0.482 %), 4.7 times the null standard deviation (0.10 %), and **−1.4 %** (−1.39 % and −1.33 %) of the
  indirect term alone, 6 times its null standard deviation (0.22 %). Negative means the cache's share is lower on the near, finer
  side than on the far, coarser one.
- In the PRD's own form (largest adjacent-pixel difference over the neighbouring ones) the final view reads 1.22 with the cache
  and 1.22 on the control at level 1 to 2, and 4.3 and 4.4 at level 0 to 1, where the largest falls 40 rows away from the
  boundary on both. The indirect-only view reads 3.8 and 5.5 with the cache against 2.4 and 2.9 on the control at level 1 to 2:
  the cache adds a fixed row-to-row texture to the far side of that boundary (below).
- Boundaries at level 2 to 3 (320 m) and beyond are **not measured**: at this pose and size they lie 12 rows or fewer below the
  horizon, or beyond the canopy.

The thresholds themselves stay Q6's, the owner's to write; nothing here sets one.

## Why the earlier reading was empty

The main pass looks the cache up at the first surface a bounce path shades, not at the primary hit
(`triangle.frag`, `radianceCacheQuery(path.surfacePos, …)`). On the plain lab a bounce off a flat plane under open sky reaches no
surface, so there is no lookup. Read through `gi.cache` at 5 m eye height the plain lab resolves **657 of 459,520 fragments** and
the cache holds 792 entries; the `radiance_cache` debug view is magenta ("no lookup") everywhere. A cache that is never read
produces no step, so the 5.57 against 5.42 of 2026-12-17 was true and said nothing about the cache. Those counters came from a
byro-dbg session and are not in the TSV. The same note's "RCG-PERF-004 flatness figure" was also measured on the plain plane, so it
does not exercise the cache either; this note does not change it.

## The canopy

`--recede-lab-canopy` (new, used with `--recede-lab`; the plain lab is unchanged) adds **66 Lambertian strips** 4 m over the plane
(above the 1.7 m eye of the default pose and the 3 m eye of this gate): 3 m wide, 0.1 m thick, 6 m apart centre to centre so half
the plane is under a strip, 500 m long starting 50 m behind the camera, laid along the view in two groups of 33 either side of the
centre line and offset half a pitch so the camera stands under a gap. The sun is to the side, so a strip's shadow on the plane is a
stripe that runs along the view and is constant along it. About half of each plane pixel's bounce paths now hit a strip at roughly
the pixel's own camera distance, which sets the level of the lookup. At 1.7 m eye height and 720p, read through `gi.cache` in
the same kind of byro-dbg session, the cache resolved about 460k of 725k fragments and held about 48k entries, and the debug view
showed the level bands by distance; the bands' transitions fell on the rows the geometry below predicts. These are session
readings, not gate output.

## The measurement

Level boundaries are `350 · 4^k` BU (20, 80, 320 m …), read from the generated `shader_constants.glsl` by the script, not copied.
A boundary on the plane is not a sharp row: the lookup is at the bounce's first surface, not the plane pixel, so the level of a
pixel at distance *d* is chosen from a distance that varies over about *d*/1.25 to *d*·1.25. The factor 1.25 is **read off the
debug view's level transitions on the canopy lab, not derived**; it gives a smeared region of ±45.6 rows around row 737.8 at
level 0 to 1 and ±11.0 around row 588.9 at level 1 to 2 (1080 rows, 45° vertical field).

For each view the gate takes the mean luminance per image row over the central half of the columns, averaged over 64 frames, for
the cache and for the control (`--cache-sides` off), on two seeds. The step is read from the **ratio** cache/control per row, so
the lab's own gradient and the canopy's shadow pattern divide out: a line with one shared slope and a separate level either side
is fitted to 12 rows beyond the smeared region on each side, and the jump is the near side's level minus the far side's. The same
jump is computed at every row below the horizon (plus 6) that is clear of a boundary: the **null jump**, what the measure reads
where no boundary exists. Its standard deviation and its largest absolute value are published with each boundary. The
PRD's adjacent-pixel form is read as well, on a slice of the boundary's rows ±4 (existing `level_step`: the largest
difference over the mean of the three on either side).

Two views: `final`, and `indirect_only` (the indirect lighting term alone, where the cache's share is largest). Two seeds
(`--rt-test-seed-offset`) and two complete gate runs of the same binary (A and B).

## Results

Jump of the cache/control luminance ratio, near side minus far side, mean of two seeds.

| View | Boundary | At row (± smear) | Jump, run A | Jump, run B | Seed spread (A) | Null sd (A) | Largest null \|jump\| (A, B) |
|---|---|---|---|---|---|---|---|
| final | 0 to 1 (20 m) | 737.8 ± 45.6 | −0.0017 | −0.0017 | 0.0037 | 0.0029 | 0.0142, 0.0139 |
| final | 1 to 2 (80 m) | 588.9 ± 11.0 | −0.0048 | −0.0048 | 0.0005 | 0.0010 | 0.0052, 0.0051 |
| indirect only | 0 to 1 | 737.8 ± 45.6 | −0.0011 | −0.0029 | 0.0055 | 0.0064 | 0.0263, 0.0241 |
| indirect only | 1 to 2 | 588.9 ± 11.0 | −0.0139 | −0.0133 | 0.0004 | 0.0022 | 0.0086, 0.0079 |

Reading it:

- **Level 0 to 1.** Every jump is smaller than the null standard deviation and the seed spread. The measure resolves a step of
  about 0.9 % of the final view here (3 null standard deviations, a derived figure); there is none above that.
- **Level 1 to 2, final view.** The jump repeats between runs (−0.00484, −0.00482) and is larger than the seed spread, so it is
  not seed noise; it is 4.7 null standard deviations. It is, though, about the size of the largest null jump (0.0052), which the
  gate takes over every non-boundary row below the horizon and which I did not trace to a row, so the null's tail is not
  separated from this step by more than the standard-deviation reading. The adjacent-pixel form does not see it (1.219 against
  1.217).
- **Level 1 to 2, indirect only.** −0.0139 and −0.0133, 1.6 times the largest null (0.0086, 0.0079) and 6 null standard
  deviations. This is the cleanest evidence of a boundary effect in the data.
- **The row-to-row texture.** On the indirect-only view the cache/control ratio on rows 570 to 589 (the level 2 side) alternates
  between 1.013 and 1.045 from row to row, and the two seeds agree to the row (for example 1.0443 and 1.0497 at row 572, 1.0424
  and 1.0441 at row 582); on the near side, rows 593 to 603, it is smooth at 1.005 to 1.015. The cache's largest adjacent-pixel
  difference, 0.0005 against a local level of 0.019 (2.6 %), falls at row 582, 7 rows beyond the boundary and inside its
  smeared region, in both seeds; the control's largest is 0.00013. Because it repeats exactly between seeds it is a fixed
  spatial pattern, not noise. That is **consistent with** the level-2 voxels (280 BU, 4 m) differing from one another and each
  covering about two rows at this distance (one row is about 2.2 m at 93 m, a derived figure); I did not test that. It does not
  show in the final view, where the row-to-row differences of cache and control alike have a median of 0.00053, as large as
  the texture itself.

## What this does not show

- Only level 0 to 1 and level 1 to 2. At 1080 rows and a 3 m eye, level 2 to 3 is about 12 rows below the horizon, where the
  smear and the windows no longer fit; level 3 to 4 and beyond are past the 500 m canopy. A taller eye, a longer canopy or 4K
  would reach them; none was run, so any step there is unmeasured.
- One pose, one tier (2), one seed pair per run, one sun. The two runs repeat the same binary and capture, so they test
  run-to-run stability, not another configuration.
- The cache changes the plane's luminance little: over the plane rows the cache/control ratio is 1.000 to 1.012 in the final
  view and 0.998 to 1.048 in the indirect-only view, so a jump is a fraction of an already small difference. The final-view jumps
  are fractions of a percent of the luminance; whether 0.5 % is visible is not tested here. The two views are not convertible:
  the indirect-only values are 0.39 of the final's at rows 570 to 590 and 0.50 at rows 593 to 604, but exceed them (1.35 and
  1.52 times) at rows 730 to 745 and 790 to 800, so the indirect-only view is not a fixed share of the final one.
- The smear factor 1.25 is read off one debug-view capture, and the boundaries' windows depend on it.
- The canopy changes the lab: bounce paths now hit strips, so the cache is exercised on the geometry the strips make, with
  stripe shadows on the plane. It is not the "flat Lambertian receiver" RCG-LOD-002 names; RCG-VAL-005's wording is revised for
  the owner (PRD revision 35).

## Reproduce

```bash
BYROREDUX_MITSUBA_PYTHON=$HOME/mitsuba/bin/python env -u WAYLAND_DISPLAY -u XDG_SESSION_TYPE \
  xvfb-run -a -s "-screen 0 1920x1080x24" scripts/m-light-gates.sh --gates RCG-STEP --out target/m-light-rcg-step
```

About four minutes; it builds the dev-profile engine and writes `target/m-light-rcg-step/manifest.tsv` (`target/` is not committed;
the TSV beside this note is its `RCG-STEP` rows from runs A and B, with the PRD-form maxima of each seed added). The xvfb screen
must be at least 1920×1080: a smaller one makes the engine render a smaller frame and the gate refuses it. The pure metrics are
in `scripts/m-light/cache_lab.py` (`python3 -B -m unittest discover -s scripts/m-light -p 'test_cache_lab.py'`).

The runs were taken at `c577ed6af` plus the working-tree changes this note arrives with (the manifest's revision column reads
`c577ed6af5f2-dirty`): the canopy in `byroredux/src/cornell/recede_lab.rs`, the boundary metrics in `cache_lab.py` and the rewritten
`gate_level_step` in `gates.py`. No shader, include or GLSL file was changed.
