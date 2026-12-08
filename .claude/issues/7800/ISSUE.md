# #7800 — Oblivion exterior soak fails intermittently on audio_active_sounds

Labels: medium, bug, audio, game:oblivion

`docs/smoke-tests/m-exteriors.sh oblivion soak` fails intermittently on the `audio_active_sounds` ownership class.

## Measured

2026-12-07, release build at `0d1f7f80c`, headless. Five out-and-back cycles per run.

| Run | #6632 change | Baseline | Final | High water | Per-cycle samples | Result |
|---|---|---|---|---|---|---|
| 1 | applied | 14 | 16 | 16 | 15 16 15 16 16 | FAIL |
| 2 | applied | 17 | 17 | 17 | 16 14 17 17 17 | pass |
| 3 | applied | 15 | 17 | 18 | 18 17 18 17 17 | FAIL |
| 4 | not applied | 16 | 18 | 18 | 16 17 16 17 18 | FAIL |

The pending #6632 change reads Fallout 4 and Starfield faction entries and does not change how Oblivion actors load. The failure appears with and without it.

## What the numbers show

The count moves up and down between 14 and 18 over identical cycles, and the baseline itself differs from run to run. The class is checked with the `Exact` policy (`crates/core/src/ecs/resources/ownership.rs`) and reads `AudioWorld::active_sound_count` (`byroredux/src/ownership_sample.rs`).

## Not established

Whether this is a leak, or an exact check on a count that depends on which sounds happen to be playing when the sample is taken. Which sounds make up the difference has not been looked at.

## Impact

The Oblivion soak cannot be relied on as an acceptance gate: the same build passes or fails by run.

## Completeness Checks
- [ ] **ROOT_CAUSE**: the sounds that differ between a passing and a failing sample are identified
- [ ] **SIBLING**: other `Exact` ownership classes checked for the same timing dependence, `audio_pending_oneshots` first
- [ ] **TESTS**: a regression test pins the fix
- [ ] **SOAK**: repeated Oblivion soaks pass
