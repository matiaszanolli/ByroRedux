---
name: "source-command-audit-papyrus-skill"
description: "Deep audit of the Papyrus compiler frontends — .pex reader + clean-room decompiler (crates/pex; requirements R1–R10 in docs/clean-room-pex.md) and the .psc lexer/Pratt parser (crates/papyrus): untrusted-input bounds, decompiler soundness, depth caps"
---

# source-command-audit-papyrus-skill

Use this skill when the user asks to run the migrated source command `audit-papyrus-SKILL`.

## Command Template

# Papyrus Frontend Audit (`crates/pex` + `crates/papyrus`)

Read `.Codex/commands/_audit-common.md` and `.Codex/commands/_audit-severity.md` for shared protocol.

Audit the two frontends that turn Papyrus bytes into the shared `byroredux_papyrus::ast::Script`:
untrusted `.pex` bytecode → decode (`crates/pex`) → decompiler, and `.psc` source → lexer + Pratt
parser (`crates/papyrus`). Both feed the recognizer chain in `/audit-scripting` (which owns
`translate_pex`'s clean-`None` contract and the panic net); this skill owns everything up to the AST.
**Highest bug-density area of the scripting domain** (untrusted input + a tree-recovering decompiler).
Findings here are *silent wrong-AST* (a recognizer then matches it → wrong ECS behavior on vanilla
content) or *process aborts* (OOM / stack overflow — `catch_unwind` cannot recover either, so a panic net
is no substitute for a bound).

**Architecture**: Orchestrator; each dimension is a Task agent (max 3 concurrent).

## Scope

- `crates/pex/src/`: `reader.rs` (+ `reader_tests.rs`, `test_support.rs`), `opcode.rs`, `model.rs`, `lib.rs`
  (`parse`, `PexError`, `string_byte_budget`), `call_sites.rs` (`Pex::call_sites`, the extender-call scan — run by
  `analyze_pex_compatibility` on the `translate_pex` attach and fragment-populate paths as well as by
  `--preflight`'s `pex_catalog_calls`; consumer semantics are `/audit-scripting` Dim 7's),
  `decompile/{mod,function,flow,ops,script,events,types}.rs` (+ `tests.rs`), and `crates/pex/tests/r5_fidelity.rs`.
- `crates/papyrus/src/`: `token.rs`, `lexer.rs`, `ast.rs`, `span.rs`, `error.rs`, `lib.rs`,
  `parser/{mod,expr,stmt,script}.rs`.
- Instruments: `crates/pex/examples/pex_golden.rs` (records / compares the `{:#?}` of `parse` and
  `decompile_script` for every `.pex` in a set of archives — the behavioural ground truth),
  `pex_corpus_smoke.rs` (decompiles every `.pex` in real archives; the source of the decompile-rate claim),
  `pex_dump_fn.rs` (raw-bytecode disassembly of one failing function), `pex_list_fns.rs` (a `.pex`'s typed function signatures, e.g. `Quest.pex` `OnStory*` — read-only convenience, not a gate),
  `pex_find_call.rs` (every call site of one function name across an archive's `.pex`, via `call_sites` — "who calls `ShowRaceMenu`?", read-only, not a gate),
  `pex_corpus_shapes.rs` + `docs/r5/corpus-shape-survey.txt`,
  `crates/bsa/examples/r5_extract_pex_ba2.rs` (corpus extractor).
- Ground truth: `docs/clean-room-pex.md` — the clean-room brief: requirements **R1–R10**, each pinned by a
  test, and the acceptance gate (`pex_golden compare` reports `same` for all 52 128 corpus scripts, for both
  `parse` and `decompile_script`; the recorded outputs are the behavioural spec). Also the crate docstrings
  (`crates/pex/src/lib.rs`, `decompile/mod.rs`), `docs/engine/{papyrus-parser,m47-2-design}.md` ("no opcode
  semantics guessed"), and the UESP *Compiled Script File Format* page for operand order. The decompiler is
  clean-room: audit it against the brief, the golden outputs and the Papyrus language, never against another
  decompiler's source.
- Not here: hkx (`/audit-parsers`), ESM VMAD decode (`/audit-esm`), recognizers/runtime (`/audit-scripting`).

## Parameters / Extra Fields / Severity

`--focus` default all 4 · `--depth shallow` (bounds + depth-cap contracts) | `deep` (trace the recovery of each
jump/temporary shape). Finding fields: **Dimension**: PEX Reader | Decompiler Index & Expressions | Decompiler
Control Flow & Script Lowering | Papyrus Lexer & Parser · **Untrusted-Input**: Yes | No (Yes for any path consuming raw `.pex`/`.psc`).
Escalations over `_audit-severity.md`: panic / OOB / unbounded alloc or recursion reachable from untrusted
bytes → **HIGH** (the crate inherits the workspace's `unsafe_code = "forbid"`, so any new `unsafe` or lint
override in `crates/pex` is itself a finding); decompiler emits a *wrong* AST that a recognizer accepts, or a
pending temporary folds into the wrong consumer, or a merge becomes a fabricated `&&`/`||` → **HIGH** (silent,
all-game blast radius); doc rot → LOW.

## Phase 1: Setup

`mkdir -p /tmp/audit/papyrus`; dedup `gh issue list --repo matiaszanolli/ByroRedux --limit 300 --json number,title,state,labels > /tmp/audit/papyrus/issues.json`;
read the newest `docs/audits/AUDIT_PAPYRUS_*.md` (older findings are in `docs/audits/AUDIT_SCRIPTING_*.md` Dims 1-4; pre-split reports use the old
8-dimension numbering) and `docs/engine/m47-2-design.md` §"Frontends in detail"/"Risks & mitigations" to
separate designed declines from defects. Run `cargo test -p byroredux-pex -p byroredux-papyrus`.
Delta-first: `git log --since=<last report> --format='%h %cs %s' -- crates/pex crates/papyrus` — these crates
are quiet between some passes (and busy in others: the decompiler was rewritten clean-room, see
`docs/clean-room-pex.md`, and M47.2 churned the parser's script items); if there are none, re-verify the guards
below rather than re-reading source.

## Phase 2: Dimensions

### Dimension 1: `.pex` Reader & Opcode Decode (untrusted input — every finding is Untrusted-Input: Yes)
Paths: `crates/pex/src/{reader,reader_tests,opcode,model,lib,call_sites}.rs`
First step: `cargo test -p byroredux-pex`  (then re-read any guard named below that did not run)
- **`take(n)` is the single bounds gate** (`n > remaining()` → `UnexpectedEof`); every fixed-width read goes
  through `array`/`take`. No read path may index `self.data[..]` outside it or `try_into().unwrap()` a short
  slice. Guards: `every_prefix_of_every_wire_valid_sample_is_rejected` (`lib.rs`; exhaustive-prefix over five
  builders: Skyrim LE/BE, extender-dependent BE, Starfield guards, and `build_sample_full_coverage` — FO4
  debug-info skips, getter/setter bodies, non-empty `struct_infos`, `Value::Float`),
  `every_prefix_of_the_every_opcode_file_is_rejected` + `corrupting_any_byte_never_panics` (`reader_tests.rs`;
  one instruction per opcode, LE and BE), `bad_magic_and_short_headers_are_rejected`. A new reader branch no
  sample reaches is the gap to look for.
- **Allocation is bounded by something other than a wire count**: `Reader::list(count)` caps capacity at
  `count.min(remaining())`, the var-arg count must be a non-negative `Integer` (`BadVarArgCount`) and feeds only
  `list`, and `with_capacity(fixed)` is the opcode's `arg_count`. Guards `a_huge_vararg_count_is_an_error_not_an_allocation`,
  `a_vararg_count_must_be_a_non_negative_integer`, `counts_that_the_file_cannot_back_are_errors`.
  **String copies are charged against `string_byte_budget` = `max(64 × file size, 16 MiB)`** (R2,
  `PexError::StringBudgetExceeded`): `Reader::resolve` is the one owned-copy site in `reader.rs`, and
  `call_sites.rs` charges a `ScanBudget` (same formula over the string table's bytes; #4317 — a ~330 KB wire-valid
  file once exhausted 8 GB and aborted) for
  every string a record copies, the receiver's declared type included (#7729 `8d1d38beb`). Any new owned copy of a
  table string (a new model field, a new `CallSite` field, a new scan) must go through one of the two, charged before
  the copy; guards `string_copies_past_the_budget_are_refused` (`lib.rs`), `string_copies_through_operands_are_budgeted`
  + `string_copies_under_the_budget_are_allowed` (`reader_tests.rs`), `call_site_copies_are_bounded_by_the_string_budget`
  and `receiver_type_copies_are_bounded_by_the_string_budget`. Receiver types come from per-object and per-function
  indexes (`type_index`), not a search per call (`calls_carry_the_receivers_declared_type`); `pex_corpus_smoke` fails
  if a vanilla script's scan stops at its budget.
- **Opcode table, no `unsafe`**: `OpCode::from_u8` is a safe `match` over `ALL` (`MAX_OPCODE == 51`; the enum is
  `#[repr(u8)]`, variant order = on-disk byte). Pins: `from_u8_round_trips_every_valid_byte_and_rejects_the_rest`,
  `names_are_unique`. **`arg_count` / `has_varargs` drive operand consumption**: a wrong row desyncs the whole
  stream silently, and `every_opcode_reads_exactly_its_operands` builds its file from the same table, so it only
  catches reader/table disagreement — the table itself is pinned by the golden compare. Spot-check var-arg
  opcodes (`callmethod`/`callparent`/`callstatic`/guard ops) and high-arity rows (`array_findstruct` 5,
  `array_getallmatchingstructs` 6) against UESP.
- `Reader::resolve` → `BadStringIndex` (never `self.strings[idx]`); `value()` accepts tags 0..=5
  (`BadValueType` otherwise), `Integer` sign-reinterprets; endianness from magic (`0xFA57C0DE` LE /
  `0xDEC057FA` BE, always read as a little-endian word first), BE ⇒ `ScriptType::Skyrim`, LE dialect from
  `game_id` (`the_dialect_comes_from_the_magic_and_the_game_id`); Skyrim-vs-FO4+ field gating (`is_skyrim()`:
  `const_flag`, `struct_infos`, property-group/struct-order tables; Starfield-only `guards`) reads in
  FileReader order and the consume-and-discard skips match the writer's byte counts.
- `parse` is all-or-`Err` (`reader::read` returns no partial `Pex`); `call_sites` stops with a diagnostic
  when its budget is exhausted rather than truncating silently.
**Output**: `/tmp/audit/papyrus/dim_1.md`

### Dimension 2: Decompiler — Per-Function Index & Expression Recovery (pending temporaries are the AST-correctness core)
Paths: `crates/pex/src/decompile/{function,ops,types}.rs`
First step: `cargo test -p byroredux-pex -- decompile::tests`
- **Index (`FnCx::new`)**: `index_jumps` validates every jump — target `0 <= ip+offset <= n` (inclusive: `n` is the
  exit anchor) else `JumpOutOfRange`; non-integer offset → `BadJumpOffset`; condition not {identifier, bool,
  int} → `BadJumpCondition`; an operand of the wrong kind → `ExpectedIdentifier` (`ident_arg`, never `unwrap()`).
  Guards (R5) `r5_jump_out_of_range_is_an_error`, `r5_conditional_jump_out_of_range_is_an_error`,
  `r5_jump_offset_must_be_an_integer`, `r5_jump_condition_must_be_a_value`, `r5_destination_operands_must_be_identifiers`.
  The same pass fills `targets`, `incoming`, `back_edge` (last backward `jmp` to an ip = loop header), the `impure`
  prefix sums and the per-temporary `mentions` lists (`read_next` binary-searches them; each entry records whether that instruction reads the temporary, #7845
  `7fc5c5bc9`) — **no
  per-instruction rescan of the instruction list, symbol table, locals or user-flag table** (R4); a new lookup
  that walks any of them per instruction is the regression. The script's variables are indexed ONCE per script
  (`ScriptCx::new`, lower-cased name to `Sym`); `FnCx` keeps only its own parameters/locals/`self` in `own_syms`
  and falls back to the script map — copying the variables per function costs functions × variables (#7845; guards
  `r4_many_functions_over_many_variables_cost_near_linear_time`, `r4_merges_read_by_one_long_call_cost_near_linear_time`).
- **Repeated type strings are budgeted** (#7814 `d2a248a7f`): `Sym` borrows its type name (`&str`), but the tree
  needs an owned `Type` at every cast, `array_create` and `struct_create` (`declared_type` in `ops.rs`) and a
  variable's default is copied into every property it backs (`script.rs`). Each is charged to the script-wide
  `CopyBudget` (`ScriptCx::copies`, sized by `string_byte_budget` over the string table) and fails with
  `DecompileError::StringBudgetExceeded` past it — one 88 KB script once grew 230 MB. A new owned copy of a stored
  string in the tree must go through `copies.charge`; guard `r1_repeating_a_stored_string_is_budgeted`.
- **Pending temporaries** (`slots`/`live`, `set_pending`/`take_pending`): a temp-producing instruction is held, the
  FIRST read consumes it (`operand`), unread ones are flushed in definition order as `ExprStmt` (`flush`;
  `flush_through` when a temporary is overwritten), and a non-temp destination flushes first and becomes an
  `Assign` (`define`). Folding into a non-adjacent consumer would reorder side effects — check every new
  consumer goes through `operand`, never reads `slots` directly. Case-insensitive throughout (R6,
  `r6_identifiers_match_case_insensitively_in_temporaries`).
- **Temp predicate**: `is_temp_name` = `::` prefix and not `::mangled_` (case-insensitive); an *undeclared*
  `::temp<N>` / `::nonevar` also counts (`temp_named`), any other undeclared `::` name is an inherited variable.
  One predicate serves the index and `var_decls` (which prepends one bare `VarDecl` per non-temp local): a second
  copy drifting is the regression. R8 guards `r8_mangled_locals_are_kept_and_temporaries_are_not`,
  `r8_an_undeclared_void_result_is_a_discarded_temporary`, `r8_assignments_to_script_variables_and_properties_are_kept`.
- **Depth is carried on the value** (`Ex::d`) and checked at construction: `FnCx::node` returns
  `ExpressionTooDeep` past `MAX_EXPR_DEPTH` (256) and every composite passes its children's depth + 1. An `Expr`
  built without `node()` bypasses the cap (R3 — a 65 535-instruction temp chain is well-formed). Guards
  `r3_a_temp_chain_of_max_length_is_an_error_not_a_stack_overflow`, `r3_long_call_chains_are_an_error_not_a_stack_overflow`,
  `r3_shorter_chains_decompile_and_drop_on_a_small_stack` (all on a 2 MiB-stack thread; the drop of the result
  must not recurse either).
- **`ops.rs` operand semantics**: `dest_index` names the result operand per opcode (`CallMethod`/`CallStatic`/`PropGet`
  2, `CallParent` 1, …) — a wrong index silently mis-assigns; operand order for the call opcodes is what
  recognizers key on (`SetStage`, `GetStageDone`); cross-check UESP. `Cast` is dropped only when source and
  destination type strings are identical identifiers or the source is `none` (a wrong drop turns a narrowing cast
  into an identity copy; literals keep their cast). `Is` lowers to `Expr::Is` (R10,
  `r10_opcode_is_lowers_to_expr_is`), `StructCreate` to `Expr::NewStruct`. Array methods lower to the lowercase
  names, an unknown destination type to `Object("")`, and an integer jump condition to `Ident("1")` — all
  fixed by the golden outputs, so a finding needs a consumer that keys on one. Bodyless/native functions decompile
  to an empty body (`function_parts` skips `FnCx` when there are no instructions).
**Output**: `/tmp/audit/papyrus/dim_2.md`

### Dimension 3: Decompiler — Control Flow, Merges, Script Lowering & the Corpus Instruments
Paths: `crates/pex/src/decompile/{flow,script,events,mod}.rs`, `crates/pex/examples/{pex_golden,pex_corpus_smoke}.rs`, `crates/pex/tests/r5_fidelity.rs`
First step: `cargo test -p byroredux-pex -- decompile::`; with game data: the `pex_golden compare` run in `docs/clean-room-pex.md` §Acceptance (needs the recorded golden dir), then
`cargo run --release -p byroredux-pex --example pex_corpus_smoke -- <Skyrim - Misc.bsa> <Fallout4 - Misc.ba2>`
- **Structuring is one recursive pass**: `FnCx::block(lo, hi)` walks an instruction range — a loop header
  (`back_edge[ip] < hi`) becomes `While` (`while_loop`); `jmpt`/`jmpf` try `short_circuit` first, else `if_stmt`
  (an `if` body ends in a forward `jmp` whose target is the end of the `else`; `jmp +1` = no `else`;
  `elseif_clauses` is always empty — the golden has none); `Return` is a statement; any other `jmp`, or a shape
  that fits none of these, **fails closed** (`ControlFlowFailed`) — a fix that resumes past the block drops
  statements. R7 guards `r7_a_while_whose_body_writes_the_condition_variable_stays_a_loop`,
  `r7_a_counting_loop_keeps_its_one_statement_body`, `r7_a_conditional_block_keeps_all_its_statements`.
- **`&&` / `||` merges** (`short_circuit`, `merge_target`, `region_end`, `merge_ahead`): `jmpf`/`jmpt v L` over a
  pure region (`impure` prefix sums) whose last instruction writes `v`. A temporary's merged value stays pending;
  a plain variable (`v = a || f()`) is marked `forced` (temp-like) when `merge_ahead` holds and the merge ends in
  one `Assign`. `merge_ahead` requires the variable's DECLARED type to be `Bool` (#7813 `af198afef` — the compiler
  also jumps on object/number variables, and `r = x; if r; r = r.next()` once became `r = x && r.next()`) and looks
  ahead only to `FnCx::limit` — the block, loop condition or merge region being decompiled — the same bound the fold
  uses (#7812 `b27eb4b89`; an unconsumed mark made every later write to the variable lose its target). Guards
  `r8_only_a_bool_variable_takes_a_value_merge`, `r8_a_write_ending_a_block_does_not_hide_later_assignments`; a closing `jmp +1` after the last write is not part of the value, and any other jump into the
  join point makes it an `if` (`incoming` count). These are heuristics tuned to the corpus: adjudicate a
  suspected mis-fold by evidence — a corpus script whose golden output differs, or a hand-built shape the
  compiler really emits — not speculation. A fold that fabricates `&&`/`||` where an `if` was authored, or
  drops a jump target another instruction needs, is the HIGH class.
- **Caps — R1/R3/R4 compose**: `MAX_EXPR_DEPTH = 256` (expressions, `function.rs`), `MAX_BLOCK_DEPTH = 128`
  (statement/condition nesting; `FnCx::enter`/`leave` in `block` and `short_circuit` → `RecursionLimit`) and a
  work budget of `BUDGET_PER_INSTRUCTION = 64` units per instruction + 4096 (`FnCx::tick` at every loop in
  `block`/`while_loop`/`short_circuit` → `ControlFlowFailed`) bound recursion depth and total work, so the
  decompile is near-linear and far below a 2 MiB worker stack. Every new recursive or looping entry must call
  `enter`/`tick`. Guards `r3_deeply_nested_blocks_are_an_error_not_a_stack_overflow`,
  `r3_deeply_nested_loops_are_an_error_not_a_stack_overflow`, `r4_nesting_inside_the_limit_is_not_exponential`,
  `r4_large_functions_cost_near_linear_time` (seven 65 535-instruction shapes). The caps are plain constants
  with no cross-crate assertion: check they stay ≤ the parser's `MAX_EXPR_DEPTH`/`MAX_STMT_DEPTH` (both 256),
  which `/audit-scripting`'s `MAX_CONDITIONAL_DEPTH` aliases. Raising any needs a fresh stack measurement.
  R1 end-to-end: `r1_a_file_with_no_object_is_an_error` (`EmptyPex`), `r1_random_bytecode_never_panics_or_hangs`,
  `r1_corrupting_any_byte_never_panics`.
- **Script lowering (`script::lower`)**: FO4+ `struct_infos` lower to `ScriptItem::Struct` items first (members keep
  their stored defaults); variables lower to `initial_value` via `literal` and a variable that backs an auto
  property is skipped (it is the property's); the object's, variables', struct members' and properties' user
  flags come from the file's own user-flag table (`FlagTable`, built ONCE per `Pex`, names matched
  case-insensitively, `get_mut` guarding the untrusted `flag_index`, `kinds` bounded by 32 bits) into the same
  `ScriptFlags`/`PropertyFlags` the `.psc` header parses — a property takes its own user bits OR its auto
  backing variable's, plus the backing variable's `const_flag` → `CONST`. R9 guards
  `r9_script_flags_come_from_the_file_flag_table`, `r9_flag_names_match_case_insensitively`, `r9_variable_flags_map`,
  `r9_property_flags_map`, `r9_read_only_and_const_auto_properties`, `r9_function_flags_global_and_native`;
  accessors `full_property_accessors_are_lowered` (getter/setter are named `Get`/`Set`).
- **States and events**: **script scope = the empty-named state's functions** (emitted as top-level items, never a
  `State`); every named state → a `State` item; exactly one (the first case-insensitive match of
  `auto_state_name`, `auto_taken`) is `is_auto` — keying scope on the auto match would invert vanilla scripts.
  R6 guards `r6_the_auto_state_is_found_case_insensitively`, `r6_states_that_differ_only_in_case_are_not_both_auto`,
  `r6_no_auto_state_name_means_no_auto_state`, `r6_the_empty_state_is_script_scope_and_never_a_state_item`,
  `a_state_item_kind_is_preserved`. A function is an event iff `is_event` (the sorted lowercase `EVENTS` table in
  `events.rs`, binary-searched, case-insensitive) or its name starts with `::remote_` (stripped to the compiler's
  `Sender_Event` spelling); any other function, even one named `On…`, stays a function — a missing engine event
  silently demotes a handler. Guards `engine_events_become_events_and_the_rest_functions`,
  `the_table_is_sorted_and_unique`, `lookup_ignores_case`. An addition needs corpus evidence (the file header
  cites the CK wiki pages and the events the corpus declares), not a guess.
- **The decompile-rate claim measures robustness, not fidelity.** `pex_corpus_smoke` counts `Err` and panics as
  failures, tallies after `decompile_script`, and exits non-zero on any parse failure, decompile `Err`, panic,
  shape mismatch (#5883) or call-site scan stopped at its copy budget (#7729) — verify that gate still holds. Its `expected_top_level_item_count` is a hand
  re-derivation of `script::lower`'s item rule and must not share an implementation with it (the #3017 check and
  `decompile_script` once shared the wrong auto-state rule and agreed on 983 mis-assembled scripts) — re-check it
  against `script::lower` (which variables are dropped, how states count). Fidelity evidence is the golden
  compare (`pex_golden`: `same` for every script, `parse` and `decompile_script`) plus the `.psc`-vs-`.pex` gate
  owned by `/audit-scripting` Dim 1 (`recognizes_the_stage_gate_and_matches_the_hand_builder_shape`, `.psc` side over
  the hand-written `docs/r5/source/ExampleStageGate.psc`, + `da10_pex_reproduces_hand_builder_byte_for_byte`,
  `#[ignore]`d); `r5_fidelity.rs`
  (`da10_main_door_decompiles_to_the_r5_reference_shape`, `#[ignore]`, needs Skyrim SE data) is the opt-in shape pin.
**Output**: `/tmp/audit/papyrus/dim_3.md`

### Dimension 4: `.psc` Lexer & Pratt Parser (untrusted: `.psc` files and console/debug text)
Paths: `crates/papyrus/src/{token,lexer,ast,error,lib}.rs`, `crates/papyrus/src/parser/{mod,expr,stmt,script}.rs`
First step: `cargo test -p byroredux-papyrus -- depth chain the_two_parser_depth_caps_stay_equal`
- **Depth caps** (stack overflow *and* AST `Drop` recursion): `MAX_EXPR_DEPTH = 256` (`expr.rs`) and
  `MAX_STMT_DEPTH = 256` (`stmt.rs`), both `pub`, equality pinned by `the_two_parser_depth_caps_stay_equal`;
  downstream `MAX_CONDITIONAL_DEPTH` (`/audit-scripting`) aliases `MAX_STMT_DEPTH`, and the decompiler's own `MAX_EXPR_DEPTH`/`MAX_BLOCK_DEPTH` (Dim 3) must stay within them. The Pratt loop **charges `expr_depth`
  for each node a postfix/binary chain wraps** (#4320 — the cap once counted only recursive calls, so
  `a.a.a…` of ~0.4 MB overflowed on Drop) and restores on **every** exit including error paths
  (`long_postfix_and_binary_chains_hit_the_depth_cap`, `realistic_chains_still_parse_and_release_their_depth`,
  `depth_resets_between_top_level_calls`). All recursive expression entry funnels through `parse_expr_bp`.
- **Newline is a terminator in the Pratt loop**: the loop uses `peek_raw()`, not the newline-skipping
  `peek()` (#4321 — a line opening with `(` was glued to the previous statement, a silent wrong AST). Explicit
  `\` continuations are a logos skip rule in `lexer.rs` (#5881 `af4a68ad7` — no pre-pass; the `;` comment callback owns a trailing `\`); an operator ending a line still continues. Verify
  every other `peek()` on a statement boundary: #4472 (six sites, via `check_raw`) and #4763 (seven more —
  `Extends`, variable/function/group flags, property and local initializers) moved construct-continuation
  decisions to the raw stream, each pinned by an `*_on_the_next_line_*` test in `script.rs` plus
  `single_line_forms_of_the_4763_sites_still_parse`. Remaining `peek()`/`check()` sites should sit behind an
  explicit `skip_newlines()` or a bracket-bounded list. `expect()` / `expect_ident()` still skip newlines, so
  a keyword's **mandatory operand** goes through `expect_same_line` / `expect_raw` / `expect_ident_raw`
  (`parser/mod.rs`; #5021, `3b7ffa670`): declaration names, the `Extends` target, the `(` after a function
  name, `State` after `Auto`, the If/ElseIf/While condition start, `New`'s type and `[` — #5331 `fd5aa4ead`,
  `parse_new_expr`; the `[` is optional only for an `Object` type, where a same-line `new S` is FO4's
  `Expr::NewStruct` — the type operand of `as` / `is` (#5445 `cc3f80e55`, `parse_cast`/`parse_is`; `x as` then `Actor` on the next line once parsed clean), and every segment after a qualified name's `:` (`parse_qualified_ident` → `expect_ident_raw`,
  #5885 `3081d23f2`: ScriptName/Extends/Import/event sender/types; `a_namespaced_parent_on_the_next_line_is_still_not_the_parent`) — pinned by
  `a_mandatory_operand_on_the_next_line_is_an_error`, `auto_on_its_own_line_does_not_make_an_auto_state`,
  `extends_with_its_target_on_the_next_line_sets_no_parent`, `single_line_forms_of_the_5021_sites_still_parse`.
  Only closing keywords may keep the newline-skipping `expect`; a new declaration keyword that uses it is the
  regression.
- **Statement termination** (#5322 `a5c3f2428`): `expect_eol` (`parser/mod.rs`) used to accept ANY token after a
  statement, so a tail the Pratt loop stopped at re-parsed as a new statement (`If f is Actor` became a
  truthiness test plus a fabricated `VarDecl`) with zero errors. It now records a recovered `UnexpectedToken` for
  anything but Newline/EOF/DocComment and skips to line end via `skip_to_line_end`, which leaves block terminators
  (`EndIf`, `Else*`, `End*`) unconsumed so a glued `x = 1 EndIf` still closes its block
  (`glued_statement_tail_is_an_error_and_not_a_statement`; `EndStruct` / `EndGroup` stay too, #5444 `3efa1c024`,
  `glued_struct_and_group_terminators_stay_for_their_container`); `parse_expr` (debug console, offline preflight) ends in
  `require_input_end` (`parse_expr_rejects_trailing_tokens`). FO4 `is` is a keyword with an `Expr::Is` type-test
  node at cast precedence (`test_is_type_test`); downstream exhaustive matches treat it as transparent to the operand
  (the `.pex` side lowers `OpCode::Is` to the same `Expr::Is`, #5443; the VM evaluates it as the operand's truthiness).
- **Doc comments and FO4 names** (`e96d687ec`): Papyrus puts an item's `{…}` doc on the line AFTER its header, so
  `take_trailing_doc` (`parser/mod.rs`) consumes one right after each header's `expect_eol` (script header,
  property, group, struct + member, function/event; #5325 — a bodied function's doc once became its first
  "statement" and the function was dropped). `expect_eol` accepts a `{doc}` terminator only when it ends the
  line (#5886 `3081d23f2`, `a_same_line_doc_comment_cannot_share_its_line_with_the_next_item`). There is no
  leading-doc fallback: a top-level `{lead}` is discarded, and inside State/Group/accessor containers it is a
  parse error (#5890 `d148cd27b`, `a_leading_doc_comment_attaches_to_nothing`). Script name, `Extends` target and
  `Import` are qualified idents (`DLC01:Foo`); a remote event `Event Sender.Event(…)` (#5328) is normalised to
  the compiler's `Sender_Event` spelling — what the `.pex` frontend yields and the VM's remote matcher binds,
  while a consumer matching the script's own `OnDeath` does not (#5887 `3081d23f2`,
  `remote_event_handlers_parse_with_their_sender_in_the_name`). `Parent` is a legal name only as a struct-member
  declaration or after `.` (#5888, `parent_is_a_legal_member_name`; the F4SE corpus test's `KNOWN_GAPS` is now
  empty) — via `expect_member_name`, NOT the shared `keyword_as_ident` table: #5888 first put it there and a
  local/parameter named `Parent` then declared fine and parsed every use as `ParentAccess` (#6263 `a87650237`,
  `parent_is_not_a_local_or_parameter_name`; `parse_variable_body(struct_member)` carries the distinction). Pins
  `a_doc_comment_after_a_bodied_function_header_documents_it`, `namespaced_script_name_parent_and_import_keep_every_segment`.
- **Precedence/associativity**: `BinaryOp::precedence` Or=1, And=2, comparisons=3, Add/Sub/StrCat=4,
  Mul/Div/Mod=5, unary=6, cast=7/postfix=8 (`PREC_*` in `expr.rs`); left-assoc hinges on `op_prec <= min_bp →
  break`. (Bethesda's inverted CTDA OR/AND precedence is a *condition-evaluation* concern in
  `/audit-scripting` Dim 3 — `.psc` operators are standard.)
- **Line continuation** (#5881): a `\` followed by blanks / a `;` comment / `\n`, `\r\n` or lone `\r` is one skip rule, so
  spans index the caller's own text with no offset map (#5884 `af4a68ad7` — *preprocess*/*OffsetMap* are gone;
  `spans_after_a_continuation_are_original_offsets`, `ast_spans_stay_in_original_coordinates_after_a_continuation`);
  a trailing `\` at EOF is emitted, not swallowed. Unterminated `;/` block comments, `{` docs and string literals
  are `LexError`s, not a silent swallow to EOF (#5889 `af4a68ad7`, `unterminated_block_comment_string_and_doc_are_lex_errors`). Keywords are
  `ignore(case)` (logos 0.16 dropped *ascii_case*, `15a6b1d2d` — Unicode folding, which differs only for the few
  non-ASCII letters that fold onto ASCII, e.g. U+017F, U+212A, invalid Papyrus either way) and win over the
  `Ident` regex. CK flags matched **contextually** stay out of the lexer: `Default` (script header) and
  `Collapsed` (group) are identifiers checked in their flag position (#5398 `ce90b481c`,
  `default_and_collapsed_remain_identifiers`) — expressions accept only `Token::Ident`, so promoting either to a
  keyword breaks every variable of that name. Lone CR is a line terminator and CRLF one `Newline`
  (`bare_cr_is_a_newline_and_crlf_is_one_newline`, #4479 — a CR-only file once lexed to zero newlines); a `;`
  line comment likewise stops at the first `\r` *or* `\n` (`line_comment_ends_at_a_bare_cr`, #5019 `a75c7dc33` —
  it once searched only `\n`, swallowing a CR-only file to EOF with zero errors);
  `0x` and exponent shapes route through `MalformedNumber` to a `LexError`, not an adjacent token pair.
  `Token` carries `#[allow(clippy::duplicated_attributes)]` with a comment (3c9949ec9): clippy 1.100 flags logos's
  repeated `#[regex]`/`#[token]` helper attributes (distinct patterns sharing a callback or priority); applying its
  suggested removal would delete a lexer rule, so keep the allow and re-run the lexer tests after any lint-driven edit to the enum.
- **Recovery**: `parse_script` returns `Ok((Script, Vec<ParseError>))` for partial success and `Err` only for
  fatal; `skip_to_next_line` always consumes ≥1 token (no infinite loop); callers needing strict-fail check
  `result.1.is_empty()`. No `unwrap()` on `str::parse` of a malformed-but-lexable literal.
**Output**: `/tmp/audit/papyrus/dim_4.md`

## Phase 3: Merge

Combine `/tmp/audit/papyrus/dim_*.md` into `docs/audits/AUDIT_PAPYRUS_<TODAY>.md`: **Executive Summary**
(findings by severity; **untrusted-input robustness verdict** — can a hostile `.pex`/`.psc` panic, OOB, OOM,
or stack-overflow the cell loader / console — must be NO; **decompile-rate verdict** — re-measured, and what
it does and does not prove) · **Decompiler Soundness Matrix** (reader / index+expressions (`function`,`ops`) /
control-flow+merges (`flow`) / script lowering (`script`,`events`) / `.psc` parser × bounds-safe, terminates,
total, fidelity-tested; R1–R10 each marked pinned-and-passing or not, and the `pex_golden compare` result —
or "not re-run" when no game data) · **Findings** (severity order, deduplicated). Cross-audit:
recognizer/runtime → `/audit-scripting`; `.pex` bytes reaching the extender preflight → `/audit-scripting` Dim 7.

## Phase 4: Cleanup

`rm -rf /tmp/audit/papyrus`; tell the user the report is ready; suggest
`/audit-publish docs/audits/AUDIT_PAPYRUS_<TODAY>.md` (domain label `scripting`).
