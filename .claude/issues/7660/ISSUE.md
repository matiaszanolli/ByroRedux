# #7660: Smoke harnesses without a port check: three can send commands to another engine (one sends engine.quit)

Labels: medium, tech-debt, bug

Follow-up to #7631. That fix gave its 22 files a free-port check before every launch. This is the rest. Three harnesses can send commands to an engine they did not launch, and 18 more lack the check but fail without sending anything.

## What a taken port does

Run headless on the real engine (release build), with a dummy listener holding the debug port:

| Launch | Result |
|---|---|
| with `--bench-hold` | exits with code 2 after the 5 s bind retry and prints `bench-hold-unavailable: ...` (since `b9749eb46`) |
| without `--bench-hold` | keeps running with no debug server |

So a harness reaches the port's owner only if it launches without `--bench-hold`, treats the refusal line as readiness, or sends a command whether or not its own engine came up.

The harness behaviour below is from reading the code. None of these harnesses was run against a live second engine.

## Can send commands to another engine

- [ ] **`docs/smoke-tests/interior-shafts-content.sh`: can quit another session.**
  - Only the first port (`BYRO_PORT0`, default 19900) is checked. `run_cell` launches cell `i` on `PORT0 + i`.
  - The `finally` block of `run_cell` sends `engine.quit` to that port on every path, including `boot-failed` and `boot-timeout`. Whoever holds the port receives it after this run's own engine has exited.
  - The readiness test is `"bench-hold" not in log`, which the `bench-hold-unavailable` line also satisfies. The run then normally goes on to query the port's owner and, if that looks loaded, to drive it (`cam.tp`, `time.set`, `render.debug`, `screenshot`, ...).
  - Overlapping runs are not excluded: a second run started while the first is past cell 0 passes the `PORT0` check, and is unprotected if it catches up with the port the first is on.
- [ ] **`scripts/m-light/portal_sky.py`** (run by `m-light-portal-sky.sh`)
  - No port check; fixed default 19983 (`BYRO_PORTAL_SKY_PORT`).
  - The same `"bench-hold" not in` readiness test, so it normally takes the refusal line as ready. It then queries `entities` and `sky.dump`. If the owner is in a Show Sky interior it also sends `exposure fixed`, `render.debug`, `time.set` and `screenshot`.
- [ ] **`scripts/material-provider-matrix.sh`**
  - No port check, and no `--bench-hold`, so its engine keeps running without a debug server and still logs the `Engine ready` line the script waits for.
  - It then sends `stats`, `render.debug`, `mat.list`, `mat.dump`, `tex.missing` and `screenshot` to the port. The port is `21000 + PID % 10000`, so a collision is unlikely.

## No check, but nothing is sent

Each launches with `--bench-hold`, waits for text the refusal line does not contain (`bench-hold:`, or the full `bench-hold: engine held open` notice), stops when its engine exits, and sends nothing from cleanup. The cost is only diagnosis: the headline says the engine exited early or died, and the cause is in the engine log, which not all of them print.

- `docs/smoke-tests/`: `m-exteriors`, `m-trees`, `m34-day-night`, `m41-equip`, `m41-ragdoll`, `m43-quest-runtime`, `m47-triggers`, `m48-4-oblivion-hud`, `m48-menu-load`, `p0-door-interaction`, `p1-character-traversal`, `p2-melee-core`, `p4-quest-route`, `p6-loading-model`, `r6a_stale_15_bench`, `w1-water-traversal`, `w2-dynamic-water` (all `.sh`)
- `scripts/starfield-material-acceptance.py`

`m48-4-oblivion-hud.sh` also still stops its engine by killing only the `xvfb-run` wrapper, which can leave processes running. `smoke_stop_engine` covers that.

Checked and not affected: `scripts/lmc-conformance.py` and `scripts/lighting-game-matrix.py` pick a free port; `.claude/commands/audit-runtime/capture.sh` checks its port; `exterior-shafts-content.sh` and `fog-grid-seam.sh` set `BYRO_DEBUG_SERVER=0`.

## Correct the wording added by the #7631 fix

The commit message of `9c4d448fd` says a gate on a taken port could not open its debug server "and drove the port's owner". That is wrong for `--bench-hold` launches, which is how those gates launch: the engine exits. The free-port check still fails earlier with a clearer message, but it was not closing that hazard. The same claim is in two files:

- [ ] `docs/smoke-tests/lib/engine_process.sh`, the comment on `smoke_require_free_port`
- [ ] `docs/smoke-tests/README.md`, *Starting and stopping the engine*

## Suggested fix

- In the three harnesses above, check the port before **each** launch. Accept only the full `bench-hold: engine held open` notice as readiness. Send `engine.quit`, or anything else, only once this run's own engine has reported ready.
- For the shell gates, call `smoke_require_free_port` before each launch (`lib/engine_process.sh`).

## Completeness Checks
- [ ] **SIBLING**: Every harness that launches an engine and then talks to a port is covered, including the Python ones
- [ ] **TESTS**: `scripts/check-smoke-engine-lifecycle.sh` pins that no harness accepts the `bench-hold-unavailable` line as ready, and that a computed port is checked at each launch

