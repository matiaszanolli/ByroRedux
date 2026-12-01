# #7631: MODS-D4-07: Smoke gates kill whatever process holds their debug port, two of them right after "refusing to attach" to it

Labels: medium, legacy-compat, bug

> Filed from the mod-support audit report `AUDIT_MODS_2026-11-30.md` (audited at `12831ea37`; the report is not committed at filing time, so this issue carries the whole finding).

## Pre-filing check
A second reader tried to disprove this against committed code before filing. Result: **CORRECTED**.

HEAD lmc-profile-change-save.sh and p5-fnv-quest-persistence.sh install the EXIT trap before the occupied-port check and kill the port holder even with engine_pid empty; dt1's kill is inside the engine_pid guard. A scan of docs/smoke-tests found 19 more scripts with an unguarded holder kill and no port check.

### Correction (this overrides the finding text below where they differ)

**Scope is wider than the two gates.** The two named gates are the ones that say "refusing to attach" and then kill. At HEAD, 19 other files under `docs/smoke-tests/` also kill whatever listens on `$PORT` without checking that this run owns it, and have no occupied-port check at all: `bik-flags`, `bik-start-sequence`, `fnv-new-game`, `fnv-vcg02-route`, `lib/hud_meters.sh`, `m48-5-fnv-hud`, `m48-5-fo3-hud`, `m48-6-skyrim-hud`, `m48-7-fo4-hud`, `m48-menu-stack`, `music-fnv`, `music-fo3`, `music-oblivion`, `p3-hud`, `p3-player-body`, `p4-fnv-quest-route`, `xct-census`, `xct-scripted-move`, `xwma-effects`. Many default to port 9876, the engine's own default debug port (some reach the kill only after launching their engine, others from an EXIT trap). Found by reading; none was run. The fix belongs in a shared helper.

**Re-checked before filing** (read, not run): in `bik-flags.sh`, `p3-hud.sh` and `p5-fnv-quest-persistence.sh` the port-holder kill sits outside the `engine_pid` guard; `dt1-dialogue-layers.sh` keeps it inside. 13 of the scripts that look up the port holder default to 9876, the engine's own debug port.

## Finding

- **Severity**: MEDIUM
- **Verification (audit)**: Checked in code: `trap stop_engine EXIT` is set before the port check, and `stop_engine` kills whatever process listens on the port. Not run here, for that reason.
- **Dimension**: Conformance Corpus & Gates (finding routing per SKILL: the save gate belongs to /audit-save)
- **Location**: `docs/smoke-tests/lmc-profile-change-save.sh:39-59`; same shape in `docs/smoke-tests/p5-fnv-quest-persistence.sh:41-67`
- **Status**: NEW
- **Description**: `trap stop_engine EXIT` is installed **before** the occupied-port check. `stop_engine` runs its port-holder loop even when this gate started nothing (`engine_pid` empty): it looks up any listener on `$PORT` with `ss -ltnp` and sends TERM, then KILL after 30 s. So the `fail "port ... already occupied; refusing to attach to another session"` path kills that session. `PORT` is `${BYRO_DEBUG_PORT:-19887}` in the LMC gate, so a user who exported `BYRO_DEBUG_PORT` for their own held engine, or a second concurrent run of the gate, loses the running process. `dt1-dialogue-layers.sh` is safe only because its holder kill sits inside the `engine_pid` guard.
- **Evidence**: the LMC gate's lines (function, trap, check) copied verbatim into a probe and pointed at a dummy listener the probe started: `FAIL -- port 37783 already occupied; refusing to attach to another session`, then the listener was dead with status 143 (SIGTERM). p5-fnv: by reading (`kill "$orphan"` is outside its `if`, trap at line 56, check at line 65).
- **Impact**: a user's running engine (unsaved state) is killed by a gate that says it will not touch it.
- **Suggested Fix**: do the port check before installing the trap, and kill a port holder only when this run launched an engine (ideally only a descendant of `engine_pid`'s process group).
- **Mechanism**: gate harness. **Game**: FNV
- **Confidence**: high

## Completeness Checks
- [ ] **SIBLING**: Same pattern checked in related files, catalog rows and games
- [ ] **TESTS**: A regression test pins this specific fix
