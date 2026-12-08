**HEAD**: 325a9f05f · **Baseline**: [AUDIT_PAPYRUS_2026-10-31.md](AUDIT_PAPYRUS_2026-10-31.md) (HEAD `670f81917`) · **Audited**: Dim 1 (PEX Reader & Opcode Decode), Dim 2 (Decompiler Index & Expressions), Dim 3 (Control Flow & Script Lowering), Dim 4 (`.psc` Lexer & Parser, delta only) · **Unchanged since baseline (skimmed)**: none

# Papyrus Frontends Audit: 2026-12-07

Run inside the comprehensive audit suite, solo, from the frozen worktree. No engine launch. This is the first audit of the clean-room rewrite of `crates/pex` (`13831994c` to `982d74dc0`). The rewritten code was judged against `docs/clean-room-pex.md`, the Papyrus language and the game files. Neither the removed implementation nor any other decompiler was read.

## Delta since the baseline

| Change | Commits | Dim |
|---|---|---|
| Reader, opcode table and model rewritten | `13831994c`, `a882306c0` | 1 |
| Decompiler rewritten (`function`, `ops`, `flow`, `script`, `events`, `types`) plus follow-up fixes | `105bee9c8` to `982d74dc0` | 2, 3 |
| Call-site scan: receiver types (`48ad80799`), then charged against the budget (`8d1d38beb`, #7729) | | 1 |
| `.psc` type operand of `as` / `is` must share the keyword's line (`cc3f80e55`, #5445); lint and manifest changes; test fixtures replaced with hand-written scripts (`621f56e3f`) | | 4 |

## Build, test and corpus state

```
cargo test -p byroredux-pex -p byroredux-papyrus
  papyrus 146 unit + 4 round-trip · pex 72 unit + 1 doc-test · 0 failed
cargo test --release -p byroredux-pex --test r5_fidelity -- --ignored      1 passed (Skyrim SE data)
pex_corpus_smoke (release): Skyrim SE, Fallout 4, Starfield Misc, Fallout 76 MiscClient
  decompile -> AST: ok 33,875 (100.0%) · err 0 · panic 0 · exit 0
pex_golden compare: NOT RE-RUN, /mnt/data/tmp/pex-golden no longer exists (PEX-2026-12-07-D3-03)
```

## Executive Summary

| Severity | NEW |
|---|---|
| CRITICAL | 0 |
| HIGH | 3 |
| MEDIUM | 1 |
| LOW | 2 |

**Untrusted-input robustness verdict: NOT MET.** I found no panic, out-of-bounds read or stack overflow. A crafted `.pex` can still make `decompile_script` allocate gigabytes (D2-01), which `catch_unwind` cannot recover from, or hold the calling thread for tens of seconds or longer (D2-02).

**Decompile-rate verdict: 33,875 / 33,875, re-measured. It proves robustness, not fidelity.** Two silent wrong-AST shapes (D3-01, D3-02) are `Ok` results that the rate counts as successes. A separate sweep over 104,116 vanilla functions found no function where a written variable has no assignment in the AST, and no `&&` / `||` assigned to a non-Bool variable. So neither shape is hit by the four base script archives. Both are reachable from mod scripts.

## Decompiler Soundness Matrix

| Stage | Bounds-safe | Terminates | Total | Fidelity-tested |
|---|---|---|---|---|
| Reader (`reader`, `opcode`) | yes | yes | yes | corpus parse 100% |
| Index and expressions (`function`, `ops`) | index yes, memory **no** (D2-01) | yes, quadratic (D2-02) | yes | unit + corpus |
| Control flow and merges (`flow`) | yes | yes (depth and work caps) | yes | **two wrong-AST shapes** (D3-01, D3-02) |
| Script lowering (`script`, `events`) | memory **no** (D2-01) | yes | yes | unit + corpus |
| `.psc` parser | yes | yes | yes | unit + round-trip |

| Req | Test passes | Requirement met |
|---|---|---|
| R1 no panic / hang / unbounded allocation | yes | **no** (D2-01, D2-02) |
| R2 string copy budget | yes | reader yes; the decompiler's own copies are outside it (D2-01) |
| R3 2 MiB stack | yes | yes |
| R4 near-linear cost | yes | **no** (D2-02; the test covers one large function only) |
| R5 bad jumps and operands are errors | yes | yes |
| R6 case-insensitive names and states | yes | yes |
| R7 loops and conditional blocks kept | yes | yes |
| R8 assignments to variables and properties kept | yes | **no** (D3-01) |
| R9 user flags | yes | yes |
| R10 `is` | yes | yes |

## Findings

### PEX-2026-12-07-D3-01: A merge variable marked at the end of an `else` block is never unmarked, so later assignments to it vanish
- **Severity**: HIGH
- **Dimension**: Decompiler Control Flow & Script Lowering
- **Untrusted-Input**: Yes
- **Location**: `crates/pex/src/decompile/ops.rs:165-181` (`define`), `crates/pex/src/decompile/flow.rs:218-224` (`merge_ahead`), `flow.rs:292-293` (the only removal)
- **Status**: NEW
- **Description**: `define` marks a plain variable as `forced` (temporary-like) when `merge_ahead` sees a merge starting at `ip + 1`. `merge_ahead` looks up to the end of the **function** (`self.n`), while `short_circuit` only folds up to the end of the current **block** (`hi`). When the write is the last instruction of an `else` block (which has no closing `jmp`), the block ends before the jump. The pending value is flushed as a bare expression, the outer block lowers the jump as an ordinary `if`, and the name stays in `forced`. Every later write to it in that function is then held as a "temporary" and emitted without its target.
- **Evidence**: Hand-built `.pex` run through `parse` and `decompile_script`. Source shape: `If c: DoA() Else: b = x EndIf` / `If b: b = Other() EndIf` / `b = c`.
  ```
  If c
    ExprStmt self.DoA()
  Else
    ExprStmt x            <- was `b = x`
  If b
    ExprStmt self.Other() <- was `b = Other()`
  ExprStmt c              <- was `b = c`, unrelated and later
  ```
  The same happens when the variable is a script variable (`::isOpen_var`). The compiler does emit the first half of this shape: 6,670 of 13,337 vanilla `else` blocks end without a `jmp`, and 11 end by writing a variable that the next instruction tests (for example `startstopscenetriggerscript.OnTriggerEnter`, `bDoWork`). It only becomes the bug when the following `if` body does nothing but recompute that variable.
- **Impact**: Silent loss of state writes. The VM treats a bare expression statement as a no-op (`call_statement` in `crates/scripting/src/fragment/vm/interp.rs`), and its checker accepts one, so the script runs and does the wrong thing.
- **Related**: D3-02; R8; #5638.
- **Suggested Fix**: Give `define` the current block end and mark the variable only when the jump at `ip + 1` and its target are inside it. Add the probe shape above as an R8 test.

### PEX-2026-12-07-D3-02: `v = a` / `If v` / `v = b` on a non-Bool variable is folded into `v = a && b`
- **Severity**: HIGH
- **Dimension**: Decompiler Control Flow & Script Lowering
- **Untrusted-Input**: Yes
- **Location**: `crates/pex/src/decompile/flow.rs:183-224` (`merge_target`, `merge_ahead`), `crates/pex/src/decompile/ops.rs:167-169`
- **Status**: NEW
- **Description**: The plain-variable merge test checks the jump pattern only. It does not check that the variable is Bool (the only type an `&&` / `||` result can be stored in without a cast), nor that the writes are the compiler's `cast`. The compiler jumps directly on object variables, so an ordinary authored `if` that advances a reference matches.
- **Evidence**: Hand-built `.pex` for `r = GetLinkedRef()` / `If r: r = r.GetLinkedRef() EndIf` / `r.Activate()`, with `r` declared `ObjectReference` (and again with `Int`):
  ```
  Assign r = (self.GetLinkedRef() And r.GetLinkedRef())
  ExprStmt r.Activate()
  ```
  2,103 vanilla conditional jumps test a non-Bool variable directly, so the jump form is real compiler output.
- **Impact**: A fabricated `&&`. The VM evaluates it to `Value::Bool` and stores that into the reference local, so every later call on `r` has the wrong receiver. For a Bool variable the fold is equivalent to the `if`, so only non-Bool types are wrong.
- **Related**: D3-01.
- **Suggested Fix**: Require the variable's declared type to be Bool before marking it. No vanilla script holds such a fold today, so corpus output should not move.

### PEX-2026-12-07-D2-01: The decompiler copies a stored string once per instruction or property that refers to it, outside any budget
- **Severity**: HIGH
- **Dimension**: Decompiler Index & Expressions
- **Untrusted-Input**: Yes
- **Location**: `crates/pex/src/decompile/ops.rs:269-298` (`Cast`), `:363-377` (`ArrayCreate`), `:467-477` (`StructCreate`), `:506-511` (`raw_type`); `crates/pex/src/decompile/script.rs:202` (`property` initial value)
- **Status**: NEW
- **Description**: `string_byte_budget` is enforced in the reader, where a local's type name or a variable's default value is copied once. The decompiler then copies it again for each use: a `cast` / `array_create` / `struct_create` embeds the destination's declared type name in the AST, and each auto property naming the same backing variable embeds its default literal. Both strings can be 65 535 bytes, and neither the instruction nor the property carries any of those bytes.
- **Evidence**: Bytes built, parsed (within budget) and decompiled in a release build, resident memory growth:
  ```
  cast with a 60 000-byte type:   2,000 casts -> 115 MB;  4,000 casts (88 KB file) -> 230 MB
  shared 60 000-byte default:     2,000 props -> 115 MB;  4,000 props (139 KB file) -> 231 MB
  ```
  Growth is linear in the count. By extrapolation (not run), one function of 65 535 casts is a file of about 520 KB and an AST of about 3.7 GB, and more functions multiply it.
- **Impact**: Process abort from one mod script, on the cell-load attach and quest-fragment paths (`decompile_pex`, `crates/scripting/src/fragment/populate.rs`). The `catch_unwind` there does not help.
- **Related**: #4317, #7729 (the same amplification, closed in the reader and the call-site scan); R1.
- **Suggested Fix**: Keep a decompile-wide copy budget, as `call_sites` does, charged before `parse_type` / `literal` copies a string the current instruction or property does not itself hold, and return a `DecompileError` past it.

### PEX-2026-12-07-D2-02: Decompile cost is quadratic: the symbol map is rebuilt from every script variable for every function
- **Severity**: MEDIUM
- **Dimension**: Decompiler Index & Expressions
- **Untrusted-Input**: Yes
- **Location**: `crates/pex/src/decompile/function.rs:97-133` (`FnCx::new`); second path `crates/pex/src/decompile/flow.rs:166-177` + `:245-247` (`uses`)
- **Status**: NEW
- **Description**: `FnCx::new` inserts all `object.variables` into a fresh `HashMap`, cloning and lower-casing each, once per function body. Variables and functions are independent counts. Separately, `short_circuit` scans every operand of the temporary's next mention, so many merges that all point at one long var-arg call are also quadratic.
- **Evidence**: Release build, through `parse` + `decompile_script` (parse stays under 4 ms):
  ```
  variables = functions = 2,000 -> 0.38 s;  8,000 -> 6.3 s;  16,000 (698 KB file) -> 26.5 s
  merges / var-arg padding 5,000/200,000 -> 0.32 s;  20,000/800,000 (1.7 MB file) -> 6.0 s
  ```
- **Impact**: A mod script stalls the thread that attaches scripts for a cell. Vanilla scripts are far too small to notice.
- **Related**: R4; #5878, #5683, #3938 (closed instances of the same class). `r4_large_functions_cost_near_linear_time` uses single large functions and cannot see it.
- **Suggested Fix**: Build the lower-cased variable index once per object and look up params and locals in a per-function overlay. For `uses`, record read positions in the `mentions` index instead of rescanning the operand list.

### PEX-2026-12-07-D3-03: The decompiler's behavioural reference outputs are gone, so the acceptance gate cannot run
- **Severity**: LOW
- **Dimension**: Decompiler Control Flow & Script Lowering
- **Untrusted-Input**: No
- **Location**: `docs/clean-room-pex.md` §Acceptance; `crates/pex/examples/pex_golden.rs`
- **Status**: NEW
- **Description**: The brief calls the recorded outputs "the behavioural specification" and keeps them, with `sources.txt`, under `/mnt/data/tmp/pex-golden/`. That directory does not exist. The unit tests and the smoke gate do not compare output, so a decompiler change (including a fix for the findings above) has no corpus-wide fidelity check.
- **Evidence**: `ls /mnt/data/tmp/pex-golden` reports no such directory.
- **Impact**: Behaviour drift in any of 52,128 recorded scripts would go unnoticed.
- **Related**: D3-01, D3-02.
- **Suggested Fix**: Before touching `decompile/`, re-record with `pex_golden record` from this HEAD (no `parse` or `decompile` change since the accepted `982d74dc0`) into a durable, uncommitted location, and write the source list next to it.

### PEX-2026-12-07-D3-04: Two references to decompiler files the rewrite removed
- **Severity**: LOW
- **Dimension**: Decompiler Control Flow & Script Lowering
- **Untrusted-Input**: No
- **Location**: `crates/papyrus/src/ast.rs:275`; `byroredux/src/workspace_hygiene_tests.rs:877`
- **Status**: NEW
- **Description**: The `Expr::Is` doc cites `lift.rs` and `lower.rs`. The weak-source-cut guard still allowlists `crates/pex/src/decompile/boolean.rs`.
- **Evidence**: `ls crates/pex/src/decompile` shows `events, flow, function, mod, ops, script, tests, types`.
- **Impact**: Doc rot, and an allowlist entry that would silently exempt a new file of that name.
- **Suggested Fix**: Point the doc at `ops.rs` and drop the allowlist entry.

## Checked and not reported

- **Dim 1**: `take` is still the only buffer read; `list` caps capacity at the remaining bytes; `resolve` charges the budget before cloning; the #7729 receiver-type copy is borrowed, charged, then owned; the smoke gate reported no scan stopped at its budget. `crates/pex` inherits `unsafe_code = "forbid"`.
- **Dim 2 and 3**: every `Expr` composite goes through `node` with child depth + 1; `block` and `short_circuit` share the 128 depth cap, below the parser's 256; `lower` keys script scope on the empty-named state and marks at most one auto state.
- **Dim 3, hand-built bytecode only**: `while_loop` emits any statement found between the loop header and its jump **before** the `While`, so it would run once instead of failing closed. A Papyrus `While` condition is an expression, so I found no producer for this shape.
- **Dim 4**: the #5445 fix is in place and pinned (`a_mandatory_operand_on_the_next_line_is_an_error`); the depth and chain guards pass; the lint and manifest changes do not alter behaviour.
- **Dedup**: no open issue in the snapshot concerns `crates/pex` or `crates/papyrus`, and nothing earlier in this suite run reported these.

## Method note

The probes were single-file programs compiled with `rustc` against the release libraries in the suite target directory. They live in the session scratchpad and changed nothing in either tree.

Next step: `/audit-publish docs/audits/AUDIT_PAPYRUS_2026-12-07.md` (domain label `scripting`).
