# #7901 — RT-14: music-oblivion expects the old status wording for a death sting

Labels: low, audio, game:oblivion, bug, test-gap, tech-debt

**Source**: `docs/audits/AUDIT_RUNTIME_2026-12-07.md` · audited at `325a9f05f` · filed against `656a3d804`
**Check at filing**: Observed by running the engine at `325a9f05f`; the gate was not re-run at filing.

- **Severity**: LOW
- **Dimension**: Harness
- **Location**: `docs/smoke-tests/music-oblivion.sh:129`; `byroredux/src/music/controller.rs` (`mix_for`)
- **History**: NEW (seen 12-05, not filed)
- **Game / Cell**: Oblivion
- **Baseline / Current**: `a sting's silence` / `Playing (paused under Sting)`
- **Description**: `0ee86586a` moved the audible-sting arm ahead of the silence arm. The music is stopped either way.
- **Evidence**: Every earlier step passes.
- **Impact**: A permanent false failure on the last step.
- **Related**: RT-13
- **Suggested Fix**: Accept either label while the sting plays.

## Completeness Checks
- [ ] **SIBLING**: Same pattern checked in related files
- [ ] **TESTS**: A regression test (or the repaired gate) pins this specific fix

## Related findings from this suite
- RT-13: #7900
