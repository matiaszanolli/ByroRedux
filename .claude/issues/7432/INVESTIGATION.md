# #7432 — DLOD-PERF-003 A/B, 2026-11-29

## Setup

Release build of `136fd0f07` in a detached worktree. One binary, three arms, chosen by temporary environment
switches (never committed):

- **on** — as shipped;
- **off** — `stream_legacy_tree_lod_blocks` returns before doing anything;
- **notlas** — cards drawn, but the card entities get `TlasExclusion::DistantLodBlock`.

Pose: `m-exteriors.sh oblivion boundary` (`Tamriel --grid 0,0 --radius 1`, `renderer-stepped`, `grid-cross`,
`--upscaler taa`, 900 frames), with `--rt-test-ray-quality-tier 3`, 1280x720, a fresh `XDG_CONFIG_HOME` per run,
Xvfb, `BYROREDUX_PRESENT_MODE=immediate`, `BYRO_PROFILE=1`. `main_render` is the p50 of the per-frame
`gpu_geometry phases` samples after 240 warm-up frames. Same-machine control = the off arm, with its run-to-run
spread as the noise. 33 runs in 11 rounds, arm order rotated. 3 runs that overlapped another session's compile or
engine are left out.

Scripts, the diagnostic patch and the result table: `/mnt/data/tmp/ab-7432-scripts/`; raw logs:
`/mnt/data/tmp/ab-7432/`, `/mnt/data/tmp/ab-7432b/`.

## Two speed modes

About half the processes run the opaque and ground-cover-model phases about 2.3x slower for their whole life.
Ground-cover model time separates them (1.3-1.5 ms against 3.3-3.4 ms), independently of the arm. In the slow runs
the GPU was at P0 with higher, steadier clocks than in the fast ones, `nvidia-smi pmon` (second matrix) showed no
other GPU user, and a slow and a fast run of one arm printed identical per-frame `state_hash` values. Grass blades
and the other passes do not slow down. **Cause unknown.** It is not specific to this issue, and it is larger than
the effect measured here, so any renderer A/B on this machine has to separate the modes.

## main_render (p50 per run; median and range across runs)

| Mode | Arm | Runs | main_render ms | vs off | opaque | gc models | gc blades | fragment invocations | TLAS |
|---|---|---|---|---|---|---|---|---|---|
| fast | off | 7 | 7.80 [7.57-7.96] | | 4.18 | 1.45 | 2.15 | 6.80 M | 1920 |
| fast | on | 4 | 8.84 [8.72-8.89] | +1.04 | 5.52 | 1.30 | 1.97 | 10.39 M | 2053 |
| fast | notlas | 4 | 8.79 [8.73-8.91] | +0.98 | 5.49 | 1.29 | 1.99 | 10.39 M | 1920 |
| slow | off | 4 | 16.55 [14.37-17.17] | | 11.20 | 3.34 | 1.96 | 6.80 M | 1920 |
| slow | on | 5 | 20.03 [19.52-20.09] | +3.48 | 14.64 | 3.42 | 1.93 | 10.39 M | 2053 |
| slow | notlas | 6 | 18.72 [17.31-19.07] | +2.17 | 13.36 | 3.33 | 1.97 | 10.39 M | 1920 |

No other GPU pass rose by 0.15 ms or more.

## Cause

The delta is outside the control's spread in both modes. It is in `main_render`'s opaque phase: the cards add
3.59 M fragment shader invocations a frame (+53%, about 3.9 per output pixel). In the fast mode that raster work is
the whole cost: taking the 133 near cards out of the TLAS changes nothing, which refutes the first guess (near
alpha-tested ray casters). In the slow mode, where each traced fragment is dearer, about 1.3 of the 3.5 ms does go
with TLAS membership.

Not measured: how the added invocations split between texels the alpha test discards and fragments that go on to
full lighting. That split decides which fix could help.

The 2026-11-08 report found the same delta at 209 and 821 resident units. That fits cost coming from the near cards,
which cover most of the screen area, but the 821-unit setup was not re-run, so this is an inference.

## Frame time

Recorded, but it cannot answer the question. Under Xvfb presentation blocks `submit` for 31-44 ms of a 33-47 ms
frame with either present mode. Fast mode p50: off 34.27 [33.16-35.80], on 35.33 [33.67-35.64]. The 2026-11-08
figures (11.60 to 12.84 ms) were evidently not taken this way. A meaningful frame time needs a window on a real
display.

## Outcome

Owner decisions, 2026-11-29: accept the cost (PRD `distant-lod-completion` revision 14); do not run the
desktop-window frame-time pass; file the slow mode separately (#7537). No engine code changed.
