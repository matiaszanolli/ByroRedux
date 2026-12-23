# #8081: TD4-2026-12-23-04: `audit-gameplay/SKILL.md:98` reports a combat-feedback ordering bug that #8043 fixed, names a file that does not exist, and says no test pins it

Labels: low, documentation, doc-rot, tech-debt

From `docs/audits/AUDIT_TECH_DEBT_2026-12-23.md` (audit HEAD 77087f049; checked again at origin/main 77087f049 before filing: no commit has landed since the audit, so every finding is as audited).

- **Severity**: LOW (the paragraph tells the next auditor to "check it"; the check is already done and pinned)
- **Dimension**: 4
- **Location**: `.claude/commands/audit-gameplay/SKILL.md:98` ("PostUpdate runs ... combat feedback ...", "So combat feedback now runs BEFORE the walk animation, the reverse of the order `post_update/combat_feedback.rs` and `systems/combat_anim.rs` say its takes rely on, and no test pins that pair; check it.")
- **Status**: NEW (gate FAIL on `post_update/combat_feedback.rs`)
- **Description**: the paragraph was written 2026-12-14 (6b21a5cba) from /audit-incremental finding INC-16 = #8043 (CLOSED 2026-12-16). The fix, 3b37cac28 (12-14), moved
  `make_combat_feedback_system` from PostUpdate into PrePhysics **after** `npc_walk_animation_system` (`byroredux/src/boot/schedule/pre_physics.rs:177-187`) and pinned the pair with
  `combat_feedback_registers_after_walk_animation` (`byroredux/src/boot/schedule/mod.rs:822`). So: combat feedback is no longer in the PostUpdate list; there is no `post_update/combat_feedback.rs`
  (`post_update/` holds `ambient_ai`, `particles`, `transform_propagation`, `world_bound`); and a test does pin the pair. The skill's sync after the fix never revisited the line.
- **Suggested Fix**: delete the bug sentence, remove "combat feedback" from the PostUpdate list and add it to the PrePhysics list after `npc_walk_animation_system`, cite `combat_feedback_registers_after_walk_animation` and #8043. Effort: trivial.

## Completeness Checks
- [ ] **SIBLING**: Same pattern checked in related files
