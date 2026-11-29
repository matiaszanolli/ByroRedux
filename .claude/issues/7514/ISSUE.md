# #7514: TD4-2026-11-28-03: `audit-ui` names the removed field `bench_ui_ns`, and the gate's blanket `bench_*` skip hides it

https://github.com/matiaszanolli/ByroRedux/issues/7514
labels: low, ui, tech-debt, documentation, doc-rot

From the tech-debt audit of 2026-11-28 (`docs/audits/AUDIT_TECH_DEBT_2026-11-28.md`, not committed yet). Audited at a8ee65d44; checked again at b6449ff48 before filing.

- **Severity**: LOW
- **Dimension**: 4
- **Location**: `.claude/commands/audit-ui/SKILL.md:123`; `.claude/commands/_audit-validate.sh` (symbol filter, the `bench_*` arm)
- **Age**: 866c935c7 (2026-11-05, closed #6693) renamed the field
- **Effort**: trivial
- **Description**: The skill symbol is stale. The gate cannot report it because it skips every `bench_*` token as a "baseline TSV column".
- **Evidence**: Skill: "Per-frame cost is timed into `bench_ui_ns`". Measured: `git grep bench_ui_ns` matches only this skill line, `.claude/issues/6693/ISSUE.md` and an old report. The live field is `BenchState::ui_ns` (`byroredux/src/bench_state.rs:86`), written as `self.bench.ui_ns +=` at `byroredux/src/app_frame.rs:674`. The filter line is `[[ "$sym" == bench_* || "$sym" == light_count_* ]] && continue   # baseline TSV columns`, although the corpus already includes `*.tsv` and `*.sh`.
- **Impact**: Any renamed `bench_` symbol in a skill passes the "fatal" gate. In my sample the other `bench_*` citations that I traced still resolve (`bench_frame_max_ms` is in `capture.sh`).
- **Suggested Fix**: Write `BenchState::ui_ns`. Replace the `bench_*` pattern with the exact column names that are absent from the corpus, if any remain.

**Checked before filing:** The central claim was re-checked in the source at b6449ff48.

## Completeness Checks
- [ ] **SIBLING**: Same pattern checked in related files
