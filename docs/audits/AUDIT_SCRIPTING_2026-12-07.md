# Scripting Runtime Audit — 2026-12-07

**HEAD**: 325a9f05f · **Baseline**: AUDIT_SCRIPTING_2026-11-22.md (6e6fdb58b) · **Audited**: all seven dimensions, delta-first (110 commits touch `crates/scripting`) · **Unchanged since baseline (skimmed)**: none

## Executive Summary

| Severity | Count |
|---|---|
| CRITICAL | 0 |
| HIGH | 4 |
| MEDIUM | 1 |
| LOW | 0 |

- **Shipped since the baseline**: SKSE/F4SE natives, JsonUtil, StorageUtil, JContainers, the MCM and MCM Helper hosts, quest-script reset and `OnInit`, mod/input/menu events, the Fallout 3 schematic reader. Compiler frontends are left to `/audit-papyrus`.
- **Untrusted-input verdict**:
  - Compiled ObScript (`SCDA`): the VM and the legacy runtime cap nesting at 32; the new schematic reader does not (D6-01).
  - Provider manifests: no new finding.
  - Mod JSON files: file names are confined and file size is bounded, but values inside them and script-supplied paths are not (D7-01, D7-02).
  - Mod INI/MCM files: reads are bounded, profile writes atomic; no finding.
- **Re-entrant lock paths under the quest guards** (requested follow-up): the only one found is `IsEssential()`, already reported as ECS-D1-01. `Kill` is deferred past the guards, and the condition functions guards evaluate do not read the quest resources. No new sibling.

## Decline-Invariant Audit

The primitives added or changed since the baseline (`prim_set_restrained`, `prim_equip_item_ex`, `prim_equip_spell`, `prim_move_to_node`, `prim_set_scale`, the #7288 and two-state-activator fixes) check arity and decline unmodeled shapes. No recognizer finding. The schematic reader also declines on unmodeled shapes; its defect is a resource bound, not a wrong accept.

## Runtime Lifecycle Matrix

| Surface | Produced | Consumed / cleared | Save / load | Result |
|---|---|---|---|---|
| Quest "started" list | `start_quest`, `set_stage` | `reset_started_quests`, later than the deferred write flush | n/a | D2-01 |
| Papyrus floats | VM arithmetic and math natives | quest variables, globals, JContainers | a non-finite value aborts every save | D2-02 |
| Trigger occupancy | `detect_trigger_crossings` | taken and put back each pass | unchanged | ok |
| VM mod-event inbox, external-event registrations | scripts | drained per frame | reset on live load | ok |
| Actor enable edge (#7465) | withheld root | build fills the same entity; no second attach | `NOT_SAVED` | ok |
| `EvaluatePackageRequest` (#7291) | fragments, ObScript | ambient pass, then scene pass | n/a | ok |

## Findings

### SCR-2026-12-07-D2-01: A quest's reset-on-start erases script variables written after `Start()`
- **Severity**: HIGH
- **Dimension**: 2 — Fragment Dispatch, Quest Stages & Lock Nesting
- **Location**: `crates/scripting/src/fragment/reference.rs:997` (`reset_started_quests`), called from `crates/scripting/src/fragment/systems.rs:428` and `:438`; flush in `crates/scripting/src/fragment/effects/deferred.rs:1176`
- **Status**: NEW (introduced by `ba9f1e304`, 2026-11-23)
- **Untrusted-Input**: No
- **Description**: `Start()` records the quest in `QuestStageState`'s started list. Script-variable writes later in the same fragment are deferred and flushed when the quest guards drop. The reset runs after that flush (before the next popped stage, or at the next dispatch) and removes every write for the quest and its aliases, including those the script made after `Start()`. The test `a_quest_resets_its_script_state_as_it_starts_unless_run_once` covers only writes made before `Start()`.
- **Evidence**: Probe over the public API: `B.Start(); B.Count = 7` reads `Some(7.0)` after the first dispatch and `None` after the second; without `Start()` it stays `Some(7.0)`. Vanilla Skyrim SE: quest `t02` (000211D5) stage 90, `qf_t02_000211d5.Fragment_21`, does `T02PostQuest.Start()`, then sets `FastredMoveToRiften` on it, then `SetStage(10)`. The static lowering declines this fragment and the VM accepts it. `T02PostQuest` (000CC794) is not Run Once, and `qf_t02postquest_000cc794.Fragment_2` reads the flag to move Fastred and swap her factions. A scan of 14,026 vanilla scripts found three same-function `Start()`-then-write shapes: this one, one on a Run Once quest (DA02, unaffected) and one false positive (a scene's `Start`).
- **Impact**: State a quest hands to the quest it starts is silently lost; the follow-up takes the default branch. The same shape is common in mod code.
- **Related**: —
- **Suggested Fix**: Order the reset with the deferred writes: apply it at the point of `Start()` in the deferred stream, so writes before it are dropped and writes after it survive. Add the write-after-`Start()` case to the test.

### SCR-2026-12-07-D7-01: A JsonUtil path index sizes an array with no bound
- **Severity**: HIGH
- **Dimension**: 7 — Provider / Extender Layer
- **Location**: `crates/scripting/src/json_util.rs:314` (`set_path`; the index is parsed in `parse_path`, line 137)
- **Status**: NEW
- **Untrusted-Input**: Yes
- **Description**: `.a[N]` parses `N` as any `usize`, and `set_path` calls `array.resize(index + 1, Json::Null)`. `MAX_RESIZE` (500) applies only to the list-resize natives. Reached from the `SetPath*Value`, `SetPathArray`, `SetRawPathValue` and `ClearPathIndex` natives.
- **Evidence**: `set_path(".a[2000000000]")` aborts with "memory allocation of 144000000072 bytes failed". `set_path(".a[18446744073709551615]")` panics with "attempt to add with overflow" at line 314.
- **Impact**: One script call with a bad or computed index kills the engine. Smaller large values allocate gigabytes without failing.
- **Related**: D7-02
- **Suggested Fix**: Refuse an index beyond a fixed bound (or more than a bounded step past the current length) and use `checked_add`.

### SCR-2026-12-07-D7-02: JContainers deep copy and JSON export recurse without a depth bound
- **Severity**: HIGH
- **Dimension**: 7 — Provider / Extender Layer
- **Location**: `crates/scripting/src/jcontainers.rs:342` (`deep_copy`) and `:502` (`object_json`, behind `to_json`)
- **Status**: NEW
- **Untrusted-Input**: Yes
- **Description**: Both walk the object graph by recursion. `__reference|<path>` links let a flat JSON file describe a chain as long as its object count, so the parser's own nesting limit does not apply.
- **Evidence**: A 3,948,870-byte file (under the 4 MiB bound) of 140,000 flat maps chained by references reads successfully (140,001 objects). `JValue.deepCopy` then overflows the stack, and so does `JValue.writeToFile`.
- **Impact**: A mod data file, or a script that nests containers in a loop, aborts the process.
- **Related**: `JArray.addFromArray(a, a)` (`fragment/vm/natives/jcontainers.rs:582`) doubles an array per call with no element cap; not probed.
- **Suggested Fix**: Walk with an explicit stack, or cap the depth and decline past it. Add an element budget to the heap.

### SCR-2026-12-07-D6-01: The schematic workbench reader builds an unbounded tree from `SCDA`
- **Severity**: HIGH
- **Dimension**: 6 — Legacy ObScript
- **Location**: `crates/scripting/src/obscript_schematics.rs:363` (`Reader::body`), with recursive `Drop` of `Node`/`Expr`, `only_bookkeeping` (line 271) and `conjuncts` (line 280)
- **Status**: NEW (`d2fc10dfc`, 2026-12-05)
- **Untrusted-Input**: Yes
- **Description**: The reader tracks open `if`s on a heap stack, so building never overflows, but the result nests as deeply as the bytecode does and is dropped and walked recursively. The other two ObScript readers cap nesting at 32. `recognize` runs on the script of every Fallout 3 / New Vegas activator when the recipe catalog is built, whether or not it is a workbench.
- **Evidence**: Probe calling `recognize`: a `GameMode` block of nested `if 1` / `endif` returns `None` at depth 1,000 and 4,000; at depth 200,000 (2.8 MB of `SCDA`) the process aborts with "has overflowed its stack" (debug build).
- **Impact**: A crafted plugin aborts the engine at load. It needs an `XXXX`-extended `SCDA`, which the editor would not produce, so accidental triggering is unlikely.
- **Related**: —
- **Suggested Fix**: Return `None` past `MAX_OBSCRIPT_VM_NESTING` open `if`s, and bound the expression stack depth the same way.

### SCR-2026-12-07-D2-02: The Papyrus VM stores non-finite floats, after which saving fails
- **Severity**: MEDIUM
- **Dimension**: 2 — Fragment Dispatch, Quest Stages & Lock Nesting
- **Location**: `crates/scripting/src/fragment/vm/value.rs:383`; `fragment/vm/natives/game_utility.rs:30-31` (`sqrt`, `pow`); `fragment/vm/natives/skse_util.rs` (`log`, `exp`); sink `quest_variables.rs:70`
- **Status**: NEW (#7748, closed, fixed the console and MCM slider path only)
- **Untrusted-Input**: No
- **Description**: Integer division by zero stops the script, but float division returns `a / b` unchecked, and the math natives pass through NaN and infinity. The values reach saved state (quest variables, globals, the JContainers heap) with no finite check. The ObScript VM returns 0 for division by zero.
- **Evidence**: Code path read end to end, not run: no `is_finite` check between the operator and `QuestScriptVariables::set`, and `byroredux/src/save_io/commands.rs` aborts a save whose snapshot does not load back, naming a non-finite float as the usual cause.
- **Impact**: One bad computation by a script blocks every later save until the value is overwritten, and the player cannot tell which script did it.
- **Related**: #7748
- **Suggested Fix**: Reject or zero non-finite results where the VM writes persistent state (one shared check), and log the script that produced them.

## Future-Phase Readiness

- The extender surfaces take script-chosen sizes, indices and graph shapes. One shared set of budgets (element count, depth, index) would cover D7-01, D7-02 and later containers.
- Any new reader of `SCDA` should share the existing nesting cap rather than define its own walk.

## Verification Notes

- `cargo test -p byroredux-scripting --lib`: 1617 passed, 11 ignored, 1 failed. The failure is `bleedout::tests::audit_probe_is_essential_guard_under_quest_guards`, a temporary probe from the ECS audit still compiled into the shared audit target; it is not in the source tree. A later run against `/mnt/data/tmp/byro-audit-1207/target` may show it until the crate is rebuilt.
- `cargo test -p byroredux --bin byroredux boot::schedule`: 50 passed.
- Probes and logs: `/tmp/audit/byro-1207/scripting/`.
- Coverage limit: in Dimension 5, the `npc_dialogue` and `dialogue_voice` system diffs were not read line by line.
