# #6776: Review: the authored fog power thickens clear-weather exterior haze about 4.6x; re-measure the haze floor default (VLM-HF-001, VLM-SH-011)

Labels: enhancement, renderer, game:fnv, game:skyrim

Found by Phase 1 (#6725); part of the Volumetric Lighting PRD (https://github.com/matiaszanolli/ByroRedux/blob/main/docs/prd/volumetric-lighting.md, VLM-HF-001, VLM-SH-010, VLM-SH-011). Needs the owner's eyes.

## What changed
VLM-HF-001 put the authored fog power into the legacy-ramp fit (`fog = saturate((d - near) / (far - near)) ^ power`, read from the shipped FNV shader bytecode). Authored powers are below 1 on most Skyrim, FNV, FO3 and FO4 weathers (FNV 104 of 126 day/night values, Skyrim 140 of 168, FO4 116 of 142; minima 0.25, 0.20, 0.07), which pushes the fog toward the camera. Measured at noon with `env.health`:

| Cell | gpu_extinction before | after |
|---|---|---|
| FNV Goodsprings | 0.000582 /m | 0.002704 /m |
| Skyrim Whiterun | 0.000583 /m | 0.003347 /m |

The distant hills in the FNV Goodsprings pose now sit in a visible milky haze (`docs/smoke-tests` A6 pose). The assignment of `FogParam.x/y/z` to far / far-near / power is inferred from the shader's arithmetic, not read from it (PRD VLM-HF-001), and the fit uses view-space distance where the shader uses the clip-space xyz length (an engine choice printed by `env.health` as `fog_distance=view-space`).

## Why it matters for the haze floor
The exterior haze floor default (0.0006 /m, horizon gain 6, VLM-SH-011) was chosen against the thin pre-power medium. In clear weather the authored medium now exceeds the floor, so the floor only acts where the authored haze is thinner than it (and `BYRO_SUN_DUST`'s candidate value, revision 15, was measured against the old baseline too).

## Acceptance Criteria
- [ ] The owner judges the powered fog against the game's look on FNV and Skyrim (a few poses, noon and low sun) and says keep, scale, or revert the power term
- [ ] The haze floor default and the `BYRO_SUN_DUST` candidate re-measured against the powered baseline (VLM-SH-011), and the PRD updated


## Comment (2026-11-27)

Status on 2026-11-26. This stays open: only part of the second criterion is answered.

Answered: the haze floor default was re-measured against the powered baseline, and the owner kept it (PRD §10 Q12, revision 36). Revision 36's log says this issue "is answered"; that covered the floor default only. The unmeasured contrast clause of VLM-SH-011 is now tracked in #6773.

Still open:
1. The first criterion. I found no recorded verdict (keep, scale or revert the power term) in this issue, the docs, the ROADMAP, HISTORY or the commit messages that name this issue. Q12 compared the haze floor off and on, not the fog with and without the power term.
2. The `BYRO_SUN_DUST` candidate. Its recorded measurements are from 2026-11-07, before the power term landed on 2026-11-08, and the Q12 re-measure does not include it.

Related: #7428 (the roles of the fog shader's three values, which the power fit relies on).

