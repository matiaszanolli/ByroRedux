# #6826 — M48 Phase 0 open items for Phases 2-3

https://github.com/matiaszanolli/ByroRedux/issues/6826
Labels: enhancement,low,game:skyrim,ui,test-gap

Filed from the M48 Phase 0 exit (#6643, PRD §9.1 "Open at the Phase 0 exit"). Part of #6641. Owner phases: 2 (#6661) and 3 (#6665). Skyrim LE is in scope ([PRD §7.1](https://github.com/matiaszanolli/ByroRedux/blob/main/docs/prd/game-ui-integration.md#71-per-game-scope), updated 2026-11-27).

Verify items the public sources and the Phase 0 tools could not settle; none blocks Phase 1.

## Phase 2
- [ ] **Skyrim `call` callback reaching the vitals and compass angle.** Bytecode reading only: the registered `call` callback dispatches `SetHealthMeterPercent` / `SetMagickaMeterPercent` / `SetStaminaMeterPercent` and `SetCompassAngle` through `GameDelegate.receiveCall`'s 26-key table, so these may need no injection. Confirm at runtime before the HUD section of `docs/engine/ui.md` is rewritten.
- [x] **AVM2 path-walk adapter.** AS3 has no `eval`, so the AVM1 ExternalInterface probe (`crates/ui/tests/avm1_path_access_probe.rs`, answered yes) does not transfer. Probe an AVM2 twin and record the answer. **Answered: yes** (checked 2026-11-27). Phase 2 (#6661) built the adapter; `avm2_adapter_reports_an_absent_path` (`crates/ui/src/avm2_host/path_helpers.rs`) loads the engine's `build_adapter_abc` output beside a test-built movie, reads, writes and calls members by dotted path, and gets a typed absent result for missing ones. It and the sibling attach test pass. The movie is synthetic; for the real Fallout 4 HUD, #6661's closing comment records the meter gate (`m48-fo4-hud-meters.sh`) passing, which was not rerun for this tick.

## Phase 3
- [ ] **Ruffle's behaviour for the `provisional:` rows** of `gfx-extensions-*.tsv`: they rest on Autodesk Scaleform semantics, not a Ruffle test. Add a test per row or mark the row unsupported.
- [ ] **Skyrim LE** (in scope, PRD §7.1): `ToggleFavorite` (2 arguments, `containermenu`) is missing from the catalog, and LE ships the HUD, journal, race, safezone, text-entry and tutorial menus only as `interface\exported\*.gfx`, while `ScaleformGame::menu_path` hard-codes `interface\hudmenu.swf` (`host-diff-skyrim-le-vs-se.tsv`).




## Comment

Two more verify items for this issue, from the PRD's review round 6 ([§9.1 "Open at the Phase 0 exit"](https://github.com/matiaszanolli/ByroRedux/blob/main/docs/prd/game-ui-integration.md#91-phase-0-results-2026-11-08-6643-corrected-2026-11-27), `075ebf15a`, owner approved in `29b9f7a73`). Both are **Phase 0: verify** rows of §6 that Phase 0 neither answered nor gave an owner.

- [ ] **§6 row 7: do the original menus share one GFx runtime?** Settle it from the SKSE64 and F4SE Scaleform loader definitions. Nothing waits on it, because the engine already renders every movie through one shared wgpu device (GUI-REG-005, #2733).
- [ ] **§6 row 9: does Scaleform show a translation for a text field holding a `$` key?** Settle it from Autodesk's translator documentation or the SKSE64 translation source. Q7's Ruffle text patch rests on this (`third_party/ruffle/PATCHES.md`, test `the_ruffle_text_pass_translates_installed_keys`). If the answer is no, Q7 returns to the owner.

Neither needs engine code. Record the answer and its source in PRD §9.1, then take the row out of the open table.

