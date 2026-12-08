# #7853 — RT-5: Three more gates fail because a struck NPC now fights back

Labels: medium, combat, game:skyrim, game:oblivion, bug, test-gap, tech-debt

**Source**: `docs/audits/AUDIT_RUNTIME_2026-12-07.md` · audited at `325a9f05f` · filed against `656a3d804`
**Check at filing**: Observed by running the engine at `325a9f05f`; the gate was not re-run at filing.

- **Severity**: MEDIUM
- **Dimension**: Harness (combat)
- **Location**: `docs/smoke-tests/m47-2-bleedout.sh`, `oblivion-ghost.sh`, `oblivion-level-up.sh`
- **History**: NEW (siblings of #7801, which covers `p2-melee-core` only)
- **Game / Cell**: Skyrim, Oblivion
- **Baseline / Current**: written before `36f96b474` (#7678, 12-01, "no smoke gate run") / fail
- **Description**: Each gate assumes the player is the only attacker or takes no damage.
- **Evidence**: bleedout: after 11 swings the player (entity 4521) is dead, `GetDead` = 1. Ghost: `combat.status` `last_target` is the player. Level-up: current Health is 58 where the gate expects 86; a copy reading `GetBaseAV Health` passes.
- **Impact**: Essential bleedout and Resist Normal Weapons are not verified live.
- **Related**: #7801. Its note that other games were not run: FNV and Skyrim `p2-melee-core` also fail this way here (player killed).
- **Suggested Fix**: Take #7801's per-aggressor trace, keep the player alive in these gates, and read base Health.

## Completeness Checks
- [ ] **SIBLING**: Same pattern checked in related files
- [ ] **TESTS**: A regression test (or the repaired gate) pins this specific fix
