# M48 Phase 0 open item: do QUST stage-0 log-entry conditions (`MQQuickstart`) gate the `ShowRaceMenu` placeholder?

GitHub: https://github.com/matiaszanolli/ByroRedux/issues/6824

Filed from the M48 Phase 0 exit (#6643, PRD §9.1 "Open at the Phase 0 exit"). Part of #6641. Owner phase: Phase 5 (#6667).

## Question
Phase 0 could not check whether the runtime honours the QUST stage-0 log-entry conditions (the `MQQuickstart` path). If it does not, the stage 0 `ShowRaceMenu` calls are reachable on an ordinary new game start.

**Updated 2026-11-27 for [PRD revision 12](https://github.com/matiaszanolli/ByroRedux/blob/main/docs/prd/game-ui-integration.md#72-acceptance).** The two stage 0 callers, `Fragment_156` and `Fragment_27` (gated by `MQQuickstart` 4 and 3), are developer quickstarts. Scenario 9 (A9, GUI-PAGE-002) now sets MQ101 to **stage 75**, whose `Fragment_13` calls `Game.ShowRaceMenu()` with no condition; no MQ101 script scanned sets that stage, so what sets it is unknown. `ShowRaceMenu` now opens the native race and sex page and is no longer a placeholder.

## To do
- [ ] Trace the stage-0 log-entry condition path in the quest runtime and state whether conditions are evaluated before the fragment runs.
- [ ] If not honoured, file or fix the gap before A9 (`QF_MQ101_0003372B`, stage 75 / `Fragment_13`) is wired, so the stage 0 quickstart fragments (`Fragment_156` / `_27`) cannot run on an ordinary start.
- [ ] Record the answer in PRD §9.1 and close.

Source: PRD §9.1 (`ShowRaceMenu` callers, and "Open at the Phase 0 exit") and §7.2 scenario 9.
