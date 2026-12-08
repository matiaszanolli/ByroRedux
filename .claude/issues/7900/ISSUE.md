# #7900 — RT-13: The Fallout level-up sting waits for the level-up menu to close

Labels: low, audio, ui, game:fo3, game:fnv, bug

**Source**: `docs/audits/AUDIT_RUNTIME_2026-12-07.md` · audited at `325a9f05f` · filed against `656a3d804`
**Check at filing**: Observed by running the engine at `325a9f05f`; the gate was not re-run at filing.

- **Severity**: LOW
- **Dimension**: Smoke gate (audio)
- **Location**: `byroredux/src/music/mod.rs` (`music_system`, `Stage::Update`); `docs/smoke-tests/music-fo3.sh`
- **Game / Cell**: FO3 (shared with FNV), `MegatonCratersideSupply`
- **Baseline / Current**: sting immediately / `Sting: none` while `LevelUpMenu` is open
- **Description**: Since `e6900ece9` (11-30) a level-up opens a pausing menu. Paused frames do not run the scheduler, so the queued sting is not consumed.
- **Evidence**: Level 1 to 5, `ui.menus` shows `LevelUpMenu ... paused=yes`, `music.status` shows no sting.
- **Impact**: The sting is late (MUS-STG-002), and the gate is red. Its death-sting step after this was not reached.
- **Related**: RT-14
- **Suggested Fix**: Consume queued stings on paused frames, or decide that the delay is intended and close the menu in the gate.

## Completeness Checks
- [ ] **SIBLING**: Same pattern checked in related files
- [ ] **TESTS**: A regression test (or the repaired gate) pins this specific fix

## Related findings from this suite
- RT-14: #7901
