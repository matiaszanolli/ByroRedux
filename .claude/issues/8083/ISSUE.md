# #8083: TD6-2026-12-23-01: Starfield research and workbench decoders (`RSPJ`, `parse_workbench_starfield`) are parsed and indexed but nothing reads them, and the consumer that read them was reverted

Labels: low, esm-plugin, game:starfield, bug, tech-debt

From `docs/audits/AUDIT_TECH_DEBT_2026-12-23.md` (audit HEAD 77087f049; checked again at origin/main 77087f049 before filing: no commit has landed since the audit, so every finding is as audited).

- **Severity**: LOW
- **Dimension**: 6 Stubs and placeholders
- **Location**: `crates/plugin/src/esm/records/index.rs:645` (`research_projects`), `crates/plugin/src/esm/records/dispatch_misc_gameplay_b.rs:201` (the writer), `crates/plugin/src/esm/records/misc/equipment.rs` (`parse_rspj`, `RspjRecord`, `parse_workbench_starfield`, `WorkbenchData::STARFIELD_{INDUSTRIAL,WEAPON,SPACESUIT,CHEMISTRY}`, `is_starfield_research_bench`), `crates/plugin/src/esm/records/dispatch_world_placement.rs:44-51`
- **Status**: NEW (feature phase tracked by open #7659, Crafting Phase 4; the debt remnant itself has no issue)
- **Age**: 5914a4b5a (2026-12-12) added parser + consumer; bc3b4afd9 (2026-12-13, "fix: make the engine binary build again") removed the consumer (`ResearchProject`, `ResearchProgress`, `plan_research`, the research menu page; `git grep -i ResearchProgress` is empty at HEAD) and left the parsers
- **Effort**: small (wire in Phase 4) / trivial (drop the unused half)
- **Description**: `research_projects` is filled for every Starfield load (82 RSPJ records, a row in the 121-row category table) and has no reader outside `crates/plugin/src/esm` (`git grep -nw research_projects` = writer, field, category-table row, one test comment). `parse_workbench_starfield` has no production caller: `dispatch_world_placement.rs:44` only runs `parse_workbench` for `Skyrim | Fallout4`, and `equipment.rs:351` says "Starfield's layout is not read by this". So the four `STARFIELD_*` bench-type consts and `is_starfield_research_bench` are reachable only from tests. The commit body of 5914a4b5a still lists "Research Menu UI ... Research Transaction ... ResearchProgress" as landed; none of it exists at HEAD.
- **Evidence**: `git grep -nw parse_workbench_starfield` -> `misc.rs:75` re-export + 5 test lines in `equipment.rs:787-807`. `docs/smoke-tests/crafting-starfield.sh` is phase-gated (`CRAFT_PHASE_LANDED=0`, SKIP) and `docs/engine/crafting.md:398` lists research as Phase 4, so no doc claims it is wired.
- **Impact**: Low. Parse-only data that costs a map and a decode per Starfield load; the risk is that Phase 4 starts from a decoder written against a consumer that is gone.
- **Related**: #7659 (OPEN, Phase 4), TD8-2026-12-23-02 (same pattern: scheduled/parsed with no producer or reader), bc3b4afd9
- **Suggested Fix**: Land Phase 4 (read `index.research_projects` in `crafting.rs` and dispatch `parse_workbench_starfield` for `GameKind::Starfield` in `dispatch_world_placement.rs`), or, if Phase 4 is not next, leave as is and publish nothing: this is an in-flight parser-ahead-of-consumer, not a false claim. Do not file separately if #7659 is scheduled this cycle.
- **Merge note**: Dim 8 listed `WorkbenchData::is_starfield_research_bench` and the four `STARFIELD_*` constants as new rows for open #8006 (accessors called only from tests). They are the same symbols; keep them here and do not add them to #8006.

## Completeness Checks
- [ ] **SIBLING**: Same pattern checked in related files
- [ ] **TESTS**: A regression test pins this specific fix
