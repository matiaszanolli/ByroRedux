# #7626: MODS-D4-02: Rule 4 passes without putting any mod state in the save, comparing anything after a load, or requiring a removal report

Labels: medium, legacy-compat, bug

> Filed from the mod-support audit report `AUDIT_MODS_2026-11-30.md` (audited at `12831ea37`; the report is not committed at filing time, so this issue carries the whole finding).

## Pre-filing check
A second reader tried to disprove this against committed code before filing. Result: **CORRECTED**.

HEAD run_save_rule replays no scenario step, judges a load only by load_outcome's 'load complete' line and returns True with no removal line (reproduced with a fake session); live_load.rs logs 'load complete' whether or not apply_player_pose succeeded. PRD LMC-DX-003 documents this three-leg boot-state procedure.

### Correction (this overrides the finding text below where they differ)

**Missing context.** The three-leg procedure (save, reload, load without the mod, "every load must complete", at the scenario's launch place or the fixture's cell) is what PRD LMC-DX-003 specifies, so (a) and the shared launch place are not departures from that text. The gap is against §7.3 rule 4's "for the mod's state" and LMC-SAV-002's consequences: LMC-DX-003 does not require any of them to be checked, yet the result is recorded as a rule 4 `pass`. A fix should update LMC-DX-003 too. #6676 still has the §7.3 rule 4 box unchecked.

(b) and (c) are real against the runner's own docstring ("restore the player"; the printed "the save held nothing of the mod's own plugins" is inferred from a missing log line). The removed-launch-cell case was not run; by reading it would more likely fail leg 3 or boot elsewhere than prove LMC-SAV-002. The sky-campfire rule 4 pass is the audit's own run, not a committed record (and that run did print a removal report).

## Finding

- **Severity**: MEDIUM
- **Verification (audit)**: Checked in code: a missing removal report still returns a pass, and no scenario step runs before the save.
- **Dimension**: Conformance Corpus & Gates
- **Location**: `scripts/lmc-conformance.py:442-501` (`run_save_rule`), `:742-753` (launch choice)
- **Status**: NEW (Related: #6676)
- **Description**: PRD §7.3 rule 4 is "save, reload, and the removal case (LMC-SAV-002) pass **for the mod's state**". (a) The three legs are fresh engines that run only `dialogue.end`, `load`, `save`. The scenario's steps are never replayed and the scenario session's save dir is not used (`saves/` is removed at the start of rule 4), so slot 1 holds only what boot created. (b) A load "passes" on the log line `save load: load complete` alone; no state is read before or after. The docstring says each load must "restore the player", but `byroredux/src/save_io/live_load.rs:1136-1151` (line numbers at the audit commit; another session is editing the file) logs `load complete` whether or not `apply_player_pose` returned true. (c) The removal report is optional: with no matching line the rule still passes and prints "the save held nothing of the mod's own plugins", a statement nothing measured. None of LMC-SAV-002's consequences (despawned references, removed and listed inventory items, preserved script state) is checked.
- **Evidence**: synthetic `EngineSession` that only answers `saved slot N` / `queued load` and logs `load complete`, never a removal line: `run_save_rule` returns `(True, "saved, reloaded and loaded without the mod; the save held nothing of the mod's own plugins")`. Also (by reading, not run): all three legs use the same `launch`, including the leg without the mod. For a scenario that launches in a mod-added cell (R5, "a named new interior loads"), leg 3 boots into a cell that no longer exists, so LMC-SAV-002's "a save made in a removed plugin's cell loads" is not what gets measured.
- **Impact**: a regression that drops a mod's saved state, or stops reporting what removal took, still scores rule 4 `pass`. The PRD §7.2 statement that Interesting NPCs "passed ... the save, reload and mod-removal check" (and the live sky-campfire rule 4 pass) rests on this check.
- **Suggested Fix**: replay the scenario (or a `[mod.save]` step list) before slot 1, assert named state after each load, require the removal report when the save holds mod forms (report `incomplete` when it holds none), and give the removal leg its own launch place.
- **Mechanism**: all (save rule); S1/U2 on the corpus mods run. **Game**: FNV, Skyrim SE
- **Confidence**: high (a-c); medium (removed-cell launch)

## Completeness Checks
- [ ] **SIBLING**: Same pattern checked in related files, catalog rows and games
- [ ] **TESTS**: A regression test pins this specific fix
