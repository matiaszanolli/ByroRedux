**HEAD**: c1422be1a · **Baseline**: [AUDIT_PAPYRUS_2026-12-07.md](AUDIT_PAPYRUS_2026-12-07.md) (HEAD `325a9f05f`) · **Audited**: Dim 2 (Decompiler Index & Expressions, delta), Dim 3 (Decompiler Control Flow & Script Lowering, delta), Dim 4 (`.psc` Lexer & Parser, doc delta only) · **Unchanged since baseline (skimmed)**: Dim 1 (PEX Reader & Opcode Decode)

# Papyrus Frontends Audit: 2026-12-29

Delta-first run. No engine launch. Nothing changed in either frontend since 2026-12-07 except five fix commits for the previous report's own findings; no new findings. The clean-room decompiler was judged against `docs/clean-room-pex.md`, the Papyrus language and the game files; no other decompiler was read.

## Delta since the baseline

| Change | Commits | Dim |
|---|---|---|
| Merge mark bounded by `FnCx::limit` (fix PEX-2026-12-07-D3-01, #7812) | `b27eb4b89` | 3 |
| Plain-variable value merge requires a `Bool` declared type (fix PEX-2026-12-07-D3-02, #7813) | `af198afef` | 3 |
| Decompiler string copies charged to a script-wide `CopyBudget` (fix PEX-2026-12-07-D2-01, #7814) | `d2a248a7f` | 2 |
| Script variables indexed once per script; mention index records reads (fix PEX-2026-12-07-D2-02, #7845) | `7fc5c5bc9` | 2 |
| `Expr::Is` doc points at `decompile/ops.rs`; stale `boolean.rs` allowlist entry dropped (fix PEX-2026-12-07-D3-04, #7888) | `4fdee6cee` | 3, 4 |

## Build, test and corpus state

```
cargo test -p byroredux-pex -p byroredux-papyrus
  papyrus 146 unit + 4 round-trip · pex 77 unit + 1 doc-test · 0 failed (1 ignored: r5_fidelity)
cargo test -p byroredux-papyrus -- depth chain the_two_parser_depth_caps_stay_equal   11 passed
cargo test --release -p byroredux-pex --test r5_fidelity -- --ignored                 1 passed (Skyrim SE data)
pex_corpus_smoke (release): Skyrim SE, Fallout 4, Starfield Misc, Fallout 76 MiscClient
  parse ok 33,949 / 33,949 · decompile -> AST ok 33,949 (100.0%) · err 0 · panic 0 · shape mismatch 0 · exit 0
  call-site scan: 0 stopped at the copy budget (most copied 1,623,755 bytes)
pex_golden compare: NOT RE-RUN, /mnt/data/tmp/pex-golden does not exist (#7887, still open)
```

## Executive Summary

| Severity | NEW |
|---|---|
| CRITICAL | 0 |
| HIGH | 0 |
| MEDIUM | 0 |
| LOW | 0 |

**Untrusted-input robustness verdict: NO known path (MET).** The two resource-exhaustion paths the 2026-12-07 report found are closed: the decompiler's repeated string copies now charge a script-wide `CopyBudget` (`#7814`, `d2a248a7f`) and the quadratic symbol-map rebuild / merge rescan are replaced by a per-script index and a read flag in the mention index (`#7845`, `7fc5c5bc9`). No panic, out-of-bounds read, unbounded allocation or stack overflow was found in the delta; the reader is unchanged and its guards still pass.

**Decompile-rate verdict: 33,949 / 33,949 re-measured (100.0%, exit 0), it proves robustness, not fidelity.** The two silent wrong-AST shapes from the previous report (D3-01, D3-02) are fixed and pinned by new R8 tests, but the behavioural acceptance gate still cannot run because the recorded golden outputs are missing (`#7887`). Fidelity evidence is the R1–R10 unit pins, the length/shape smoke check and the opt-in `r5_fidelity` shape pin; corpus-wide golden comparison remains absent.

## Decompiler Soundness Matrix

| Stage | Bounds-safe | Terminates | Total | Fidelity-tested |
|---|---|---|---|---|
| Reader (`reader`, `opcode`) | yes | yes | yes | corpus parse 100% (unchanged) |
| Index and expressions (`function`, `ops`) | yes | yes | yes | unit + corpus |
| Control flow and merges (`flow`) | yes | yes (depth and work caps) | yes | unit + corpus (D3-01, D3-02 fixed and pinned) |
| Script lowering (`script`, `events`) | yes | yes | yes | unit + corpus |
| `.psc` parser | yes | yes | yes | unit + round-trip (unchanged) |

| Req | Test passes | Requirement met |
|---|---|---|
| R1 no panic / hang / unbounded allocation | yes | yes (`CopyBudget` closes D2-01; per-script symbol index and mention reads close D2-02) |
| R2 string copy budget | yes | yes (reader + `call_sites` + decompiler `CopyBudget`, `r1_repeating_a_stored_string_is_budgeted`) |
| R3 2 MiB stack | yes | yes |
| R4 near-linear cost | yes | yes (`r4_many_functions_over_many_variables_cost_near_linear_time`, `r4_merges_read_by_one_long_call_cost_near_linear_time`) |
| R5 bad jumps and operands are errors | yes | yes |
| R6 case-insensitive names and states | yes | yes |
| R7 loops and conditional blocks kept | yes | yes |
| R8 assignments to variables and properties kept | yes | yes (`r8_a_write_ending_a_block_does_not_hide_later_assignments`, `r8_only_a_bool_variable_takes_a_value_merge`) |
| R9 user flags | yes | yes |
| R10 `is` | yes | yes |

## Prior findings — verified fixes

- **PEX-2026-12-07-D3-01** (HIGH, #7812) — fixed in `b27eb4b89`: `merge_ahead` calls `merge_target(ip + 1, self.limit, lc)`, the same block/loop/region bound `short_circuit` folds within; a write ending an `else` block no longer leaves the variable marked `forced`. Pinned by `r8_a_write_ending_a_block_does_not_hide_later_assignments`.
- **PEX-2026-12-07-D3-02** (HIGH, #7813) — fixed in `af198afef`: `merge_ahead` requires the declared type (via `FnCx::sym`, script or own symbols) to be `Bool` before marking a plain variable. Pinned by `r8_only_a_bool_variable_takes_a_value_merge` (non-Bool yields `if`; `BOOL` still folds).
- **PEX-2026-12-07-D2-01** (HIGH, #7814) — fixed in `d2a248a7f`: `ScriptCx.copies` (`CopyBudget`, sized by `string_byte_budget` over the string table) charges `declared_type` at every `Cast` / `ArrayCreate` / `StructCreate` and each auto-property default before `literal` clones it; past budget returns `DecompileError::StringBudgetExceeded`. Pinned by `r1_repeating_a_stored_string_is_budgeted`. Type names in `Sym` now borrow (`&'a str`).
- **PEX-2026-12-07-D2-02** (MEDIUM, #7845) — fixed in `7fc5c5bc9`: `ScriptCx` builds the lower-cased variable map once per script, `FnCx::own_syms` overlays per-function names and `FnCx::sym` falls back to the script map; `mentions` stores `(ip, reads)` and `read_next` binary-searches it. Pinned by `r4_many_functions_over_many_variables_cost_near_linear_time`, `r4_merges_read_by_one_long_call_cost_near_linear_time`.
- **PEX-2026-12-07-D3-03** (LOW, #7887) — **still open**; `/mnt/data/tmp/pex-golden` is absent, so `pex_golden compare` remains not re-run.
- **PEX-2026-12-07-D3-04** (LOW, #7888) — fixed in `4fdee6cee`: the `Expr::Is` doc names `decompile/ops.rs`, and the dead `crates/pex/src/decompile/boolean.rs` allowlist entry is removed (the doc now names the allowlist's real sites).

## Findings

No new findings in the changed code.

## Checked and not reported

- **Dim 1 (unchanged)**: every test in `crates/pex` still passes; `take(n)` remains the single bounds gate, `list(count)` caps capacity at `remaining`, string copies stay charged to `string_byte_budget`, and `crates/pex` still has no `unsafe`.
- **Dim 2 delta**: a full sweep of `parse_type` / `Identifier::new` / `literal` copies in `decompile/` finds the remaining ones are one-to-one with a stored declaration (reader-charged) or per-instruction operands (reader-charged), so no uncharged amplification remains; `read_next`'s read flag is the exact `uses()` predicate the old rescan evaluated, and the unit suite and the smoke run both hold.
- **Dim 3 delta**: the merge bound and Bool guard only tighten `define`/`merge_ahead`; a mark consistent with `self.limit` is always consumed by `short_circuit` at the following `JmpT`/`JmpF`, and a mark that previously could leak was the D3-01 defect. `#7845`'s corpus claim (unchanged output on 43,173 shipped scripts) is consistent with the 33,949-script smoke run here.
- **Dim 4 delta**: `crates/papyrus/src/ast.rs` changed one doc sentence (`lift.rs` -> `lower.rs` -> `decompile/ops.rs`); no code change. Depth/chain tests (`11 passed`) and the 146 unit + 4 round-trip tests hold.
- **Dim 4 / whole parser**: the pre-existing `while_loop` note from 2026-12-07 (statements between a loop header and its jump are emitted before `While`; no Papyrus producer found) is unchanged and not re-filed.
- **Dedup**: the open snapshot has only #7887 for these frontends (`PEX-2026-12-07-D3-03`); #8089 is an unrelated SDK dead-code finding.

## Method note

Delta-first; `git log --since=2026-12-07 -- crates/pex crates/papyrus` returned the five fix commits above. Tests were run in the working tree; `pex_corpus_smoke` and the `#[ignore]`d `r5_fidelity` ran against installed Skyrim SE, Fallout 4, Starfield and Fallout 76 data.

Next step: `/audit-publish docs/audits/AUDIT_PAPYRUS_2026-12-29.md` (domain label `scripting`).
