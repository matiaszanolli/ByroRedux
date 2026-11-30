# #7554: SYNC-2026-11-30-09: M48 loot smoke gates: no occupied-port check, and xvfb-run runs before the missing-data SKIP

**Labels**: low,tech-debt,bug
**URL**: https://github.com/matiaszanolli/ByroRedux/issues/7554

**Severity**: LOW
**Location**: `docs/smoke-tests/m48-fo4-loot.sh`, `m48-oblivion-loot.sh`, `m48-skyrim-loot.sh`

## Description
1. Each uses a fixed default debug port (9927, 9926, 9918; `BYRO_DEBUG_PORT` overrides) and never checks that it is free. `door-runtime.sh`, `dt1-dialogue-layers.sh` and `dt2-skyrim-forcegreet.sh` refuse an occupied port.
2. Each re-executes itself under `xvfb-run` before looking for game data.

## Impact
`byro-dbg` could attach to another engine already holding the port and drive the wrong session. On a host without `xvfb-run`, missing game data would end in a command error instead of exit 77.

## Suggested Fix
Add the `ss -ltn` occupied-port guard the other gates use, and move the data check above the `xvfb-run` re-exec.

_Found during the 2026-11-30 audit-skill sync. Confirmed by reading the code at `76c1dd816`; not reproduced in a running engine, and no tests were run for this finding._

## Completeness Checks
- [ ] **SIBLING**: the same pattern checked in related code
