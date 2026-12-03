# #6892 — Fallout 3 offscreen Travel timing

Measured on the original Fallout 3 1.7.0.4, with only `Fallout3.esm` and
the [controlled Travel fixture](../6893/OBSERVATION.md#fallout-3-result-1704-2026-12-03)
loaded. The player stayed in `MegatonClinic`. After restoring a save
made before the trigger, I set `XCTProbeGo` to 1 at GameHour 12.1680.
Every timed sample read the persistent actor's cell and position while
both the origin and the destination were unwatched. No save, reload,
fast travel, or actor-movement command occurred after the trigger.

| Run | Sample GameHour | Elapsed game minutes | Actor state |
|---|---:|---:|---|
| Ordinary play | 12.2368 | 4.1 | `Tenpenny01`, at origin |
| Ordinary play | 12.3338 | 9.9 | `Tenpenny01`, at origin |
| Ordinary play | 12.7593 | 35.5 | `Tenpenny01`, at origin |
| Ordinary play | 13.1287 | 57.6 | `Tenpenny01`, at origin |
| Ordinary play | 13.2726 | 66.3 | `Tenpenny03`, at the package marker |
| Ordinary-play repeat | 13.0851 | 55.0 | `Tenpenny01`, at origin |
| Ordinary-play repeat | 13.2460 | 64.7 | `Tenpenny03`, at the package marker |
| One-hour Wait plus ordinary play | 13.3150 | 68.8 | `Tenpenny03`, at the package marker |

The ordinary-play runs bracketed arrival at 57.6–66.3 and 55.0–64.7 game
minutes after the trigger. At the observed 30× time scale, these ranges
correspond to 115.3–132.6 and 110.1–129.4 seconds of simulation. They include
any delay before the unloaded actor picked up the newly eligible package.

For comparison, the fixture has 2,181.7 units of straight-line legs via
door `00018351`. At ByroRedux's default 100 units per second, a journey
starting immediately would take 10.9 game minutes. The measured
trigger-to-arrival time is longer. Both ranges include the 120-second
estimate cited in #6892. The disassembly of Fallout 3's route-time check
supports a walk-time estimate once the package is evaluated. #6895 tracks
starting a package for an actor that is already unloaded in ByroRedux.
