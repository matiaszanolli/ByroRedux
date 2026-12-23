# #8077: TD3-2026-12-23-07: The `docs/engine` advisory list (51 rows) is unclassified; none are live deleted-file refs, but 38 of them still print on every gate run

Labels: low, documentation, doc-rot, tech-debt

From `docs/audits/AUDIT_TECH_DEBT_2026-12-23.md` (audit HEAD 77087f049; checked again at origin/main 77087f049 before filing: no commit has landed since the audit, so every finding is as audited).

- **Severity**: LOW
- **Dimension**: 3 Stale docs
- **Location**: the "ADVISORY (deleted-file refs)" rows under `docs/engine/` in the gate output
- **Status**: NEW (the 13 memory-note rows are Existing #7989; the audit-skill rows `inspect.rs` and `boot.toml` are Dim 4's)
- **Age**: mixed; `launcher.md` rows date from the launcher design (2026-11)
- **Effort**: small
- **Description**: Triage of every row, none of which is a repo file that was deleted and still named as live:
  - 13 memory-note citations (Existing #7989): `format_abstraction.md` ×6, `cell_record_structure.md`, `ai_packages_procedures.md` ×2, `perk_entry_points.md`, `papyrus_*.md` / `scripting_as_ecs.md` ×3.
  - 10 runtime or user config names the engine reads or writes, not repo files: `profiles.toml`, `boot.toml`, `launcher-boot.toml`, `settings.toml` (`launcher.md`, `dialogue-trees.md`, `mcm-host.md`), `plugin.toml`.
  - 11 in-game menu XML or export names: `hud_main_menu.xml`, `loading_menu.xml`, `message_menu.xml`, `list_box.xml`, `levelup_menu.xml`, `meter.xml` (`ui.md`, `sneak-detection.md`, `playable-vertical-slice.md`), `recipe_menu.xml`, `start_menu.xml`, and `scene.xml` ×2 (`path-tracing.md` export file).
  - 8 deliberate history sentences: `tes3.rs` / `tes4.rs` (`esm-records.md:840`), `npc_spawn.rs` / `ai.rs` (`npc-spawn-ai-packages.md:517,885`), `dispatch_tests.rs` (`testing.md:272`), rapier-internal `sap_axis.rs` ×2 and `rigid_body_components.rs` (`dependencies.md`, `physics.md`, `dependency-update-followups-plan.md`).
  - 9 scratch or planned names: `mem.frag` (a console cell name, `debug-cli.md:440,971`), `volumetrics_local_march.comp` (planned, `fire-volumetrics-plan.md:109`), `p2-combat-feel.sh` (suggested), `flat-floor-probe.rs` / `variant-probe.rs` (/tmp artifacts), `ab.sh`.
- **Evidence**: `sed -n <line>p` on each row; `ls` for the repo-file candidates.
- **Impact**: The gate cannot go quiet, so a real deleted-file ref added later hides among 51 rows ("clear it, do not learn to scroll past it").
- **Suggested Fix**: Italicise the 38 non-memory rows (the SKILL's own instruction), and fold the 13 memory rows into #7989. Do not add an allowlist.

## Completeness Checks
- [ ] **SIBLING**: Same pattern checked in related files
