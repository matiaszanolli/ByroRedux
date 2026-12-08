# #7895 — RT-8: Three Story Manager gates wait for a log line their filter suppresses

Labels: low, scripting, game:skyrim, bug, test-gap, tech-debt

**Source**: `docs/audits/AUDIT_RUNTIME_2026-12-07.md` · audited at `325a9f05f` · filed against `656a3d804`
**Check at filing**: Observed by running the engine at `325a9f05f`; the gate was not re-run at filing.

- **Severity**: LOW
- **Dimension**: Harness
- **Location**: `docs/smoke-tests/m43-item-drop.sh`, `m43-adia-conversations.sh`, `sm1-story-manager.sh`
- **Game / Cell**: Skyrim
- **Baseline / Current**: pass / time out
- **Description**: `6413d542b` (#6716, 11-06) moved `Installed Story Manager tree` to `byroredux::scene::scene_runtime`. `RUST_LOG` in these three does not include it; `m43-crafting.sh` was updated.
- **Evidence**: All three pass with `byroredux::scene::scene_runtime=info` added.
- **Impact**: Three feature gates dead for a month. The contract check cannot see this.
- **Related**: #6613 (same class)
- **Suggested Fix**: Add the target to the three filters.

## Completeness Checks
- [ ] **SIBLING**: Same pattern checked in related files
- [ ] **TESTS**: A regression test (or the repaired gate) pins this specific fix
