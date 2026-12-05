# Clean-room rewrite of `crates/pex`

`crates/pex` reads compiled Papyrus scripts (`.pex`) and decompiles their
bytecode into ByroRedux's Papyrus syntax tree. Its first version was a port of
Champollion, an LGPL-3 decompiler. This document is the brief for replacing
that port with code written without reference to it, and the record of how
the replacement was made.

## Roles

- **Specifier.** Knows the old code. Wrote this brief, the interface stubs and
  the `pex_golden` comparison tool, recorded the reference outputs, and checks
  the result. Writes no implementation code.
- **Implementers.** Have not seen Champollion or the ported code. Write the
  reader, the opcode table and the decompiler from this brief, the sources
  listed below, and the behaviour of the old build as recorded in the golden
  outputs.

## The wall (implementers)

Do **not** read, search, fetch or decompile:

- Champollion, in any form: `/mnt/data/src/reference/Champollion`, its GitHub
  repository or forks, articles quoting its code;
- any other Papyrus compiler or decompiler source (Caprica, PapyrusDotNet,
  Bethesda's compiler and the like);
- the removed implementation: earlier versions of `crates/pex` in git history
  (`git log -p`, `git show <old commit>`, `git diff` against commits before
  `13831994c`, `git blame`), other worktrees or checkouts of this repository
  (`/mnt/data/src/gamebyro-redux`, `/mnt/data/src/byro-pex-oracle`, …), and
  build artefacts made from them;
- write-ups that describe the old code's internals: `docs/engine/m47-2-design.md`,
  the Papyrus sections of `docs/engine/scripting.md`, `docs/audits/`,
  `.claude/issues/`, `HISTORY.md`, and GitHub issue bodies or comments (the
  issue *titles* quoted below are fine).

If you open one by accident, stop and say so in your report.

## Allowed sources

- This brief.
- In this worktree, the interface stubs: `crates/pex/src/model.rs`,
  `opcode.rs`, `decompile/mod.rs`, `lib.rs` (including its tests, which are a
  hand-written `.pex` writer and the reader's acceptance tests),
  `call_sites.rs`, `crates/pex/examples/`, `crates/pex/tests/`.
- The rest of the workspace as it stands in this worktree, in particular
  `crates/papyrus` (the syntax tree the decompiler must produce, and the
  `.psc` parser that produces the same tree from source) and the consumers of
  `pex` in `crates/scripting` and `byroredux/src/preflight*.rs`.
- The UESP page *Compiled Script File Format*:
  `/mnt/data/src/reference/uesp-wiki/Skyrim Mod/Compiled Script File Format.wiki`.
- The Creation Kit wiki dumps, for Papyrus language rules and the lists of
  engine events: `/mnt/data/src/reference/ck-uesp-wiki/`,
  `/mnt/data/src/reference/falloutck-uesp-wiki/`.
- Public documentation of the Papyrus language and of general decompilation
  techniques (structuring control flow from a control-flow graph, expression
  recovery).
- The game files listed in `/mnt/data/tmp/pex-golden/sources.txt` and the
  recorded outputs under `/mnt/data/tmp/pex-golden/` (see *Acceptance*).

## Interface (fixed)

The public types and signatures in the stubs are used by other crates and by
the golden outputs, which are `{:#?}` dumps. Keep every public type, field,
field order, variant, variant order and derive exactly as they are. Do not add
public fields. You may add private items, modules and `DecompileError`
variants. Implement:

- `model.rs`: the method bodies and the three `property_flag` bit values.
- `opcode.rs`: `from_u8`, `name`, `arg_count`, `has_varargs`. The variant order
  is the on-disk byte value. No `unsafe` (the crate now inherits the
  workspace's `unsafe_code = "forbid"`).
- `lib.rs`: `parse`. Keep `PexError`, `string_byte_budget` and the tests.
- `decompile/`: `decompile_script` and everything behind it.

## Behaviour

The new code must produce exactly what the old code produced on every script
in the corpus (*Acceptance*). The recorded outputs are the behavioural
specification: where this brief and the outputs disagree, the outputs win,
except where they would break a requirement below.

Requirements the old code met that the corpus does not exercise. Each came
from a project issue; the title is quoted so its intent is clear.

Untrusted input (a `.pex` can come from any mod):

- R1. No input makes `parse` or `decompile_script` panic, overflow the stack,
  loop forever or allocate without bound. Return `PexError` /
  `DecompileError` instead. (#1710 "Var-arg count pre-allocates up to
  i32::MAX elements before EOF"; #1816 a decompiler panic aborts the cell
  loader.)
- R2. String-table references resolve to owned `String`s, and the total bytes
  so produced are capped by `string_byte_budget(file length)`; past it,
  `PexError::StringBudgetExceeded`. (#4317 "every `.pex` string-table
  reference is cloned into an owned `String`, so a ~330 KB wire-valid file
  exhausts 8 GB and aborts".)
- R3. Decompiling must work on a thread with a 2 MiB stack for every input. A
  function may hold up to 65 535 instructions; a chain of that many
  temporaries feeding one another is well-formed and must give an `Err`
  (`ExpressionTooDeep` or `RecursionLimit`), not a stack overflow. Bound the
  nesting of every tree you build or walk recursively (statements and
  expressions together) far below what a 2 MiB stack can hold. (#3783, #4113,
  #1815, #3933.)
- R4. Cost is near-linear in the input. No per-instruction rescans of the
  instruction list, the CFG, the variable list, the user-flag table or the
  debug-info table; no work exponential in nesting depth. A crafted 65 535-
  instruction function decompiles (or fails) in well under a second in a
  release build. (#2024, #5877, #5683, #5878, #5879, #3938.)
- R5. Jumps that leave the function, malformed jump operands and operands of
  the wrong kind are errors (`JumpOutOfRange`, `BadJumpOffset`,
  `BadJumpCondition`, `ExpectedIdentifier`), never panics.

Papyrus semantics:

- R6. Papyrus identifiers are case-insensitive, including state names and the
  auto state. (#3786, #4473 "case-colliding state names both get is_auto:
  true", #4319 "decompile_script inverts named auto states".)
- R7. A `While` whose body rewrites the loop-condition variable stays a loop.
  (#2655 "silently erases a While loop whose one-statement body writes the
  loop-condition variable"; #1732 a conditional block's statements must not
  be dropped.)
- R8. Assignment to a script variable or property is kept (#5638); a user local
  the compiler renamed `::mangled_<name>_<n>` is kept, compiler temporaries
  are not (#5880, #6262).
- R9. Script, variable and property user flags map onto the syntax tree's
  flags, from the file's user-flag table (#5398, #5685, #5882).
- R10. Opcode 36 (`is`) lowers to `Expr::Is` (#5443).

Each of R1–R10 needs a test through the public API (`parse`,
`decompile_script`), using hand-built `.pex` bytes (the writer in `lib.rs`'s
tests can be moved to a shared test helper) where the corpus cannot show it.

## Acceptance

1. `pex_golden compare` reports `same` for every one of the 52 128 scripts,
   for both `parse` and `decompile_script`:

   ```bash
   cargo build --release -p byroredux-pex --example pex_golden
   tr '\n' '\0' < /mnt/data/tmp/pex-golden/sources.txt | xargs -0 \
     target/release/examples/pex_golden compare /mnt/data/tmp/pex-golden /mnt/data/tmp/pex-new
   ```

   It prints per-source counts and writes `/mnt/data/tmp/pex-new/report.txt`
   (one line per differing script) plus the new outputs of the differing
   scripts, at the same relative paths as the golden ones, so
   `diff /mnt/data/tmp/pex-golden/<path> /mnt/data/tmp/pex-new/<path>` shows
   the difference. A full run takes seconds. Clear `/mnt/data/tmp/pex-new`
   between runs.
2. These pass with no warnings: `cargo test -p byroredux-pex`,
   `cargo test -p byroredux-papyrus`, `cargo test -p byroredux-scripting`,
   `cargo test -p byroredux --bin byroredux`, `cargo check --workspace --tests
   --examples`, and `cargo clippy -p byroredux-pex --all-targets`.
3. R1–R10 have tests.

Use the pinned toolchain and a temp dir inside the worktree:

```bash
TC=$(rustup which --toolchain 1.100.0 cargo); export PATH="$(dirname "$TC"):$PATH" TMPDIR=$PWD/target/tmp
```

## What this process does and does not show

- The implementers worked from the sources listed above. Each reported what it
  read outside its worktree, and the specifier checked every tool call each
  made against *The wall*. No implementer had Champollion or the ported code
  in front of it.
- The specifier had read the old code, and chose what the brief, the
  interface and the requirements say. The interface (the public types) was
  kept from the old version because other crates use it. The requirements
  quote project issues, not code.
- The new code is required to produce **the same output** as the old one on
  every script in the corpus. It therefore reproduces the old version's
  behaviour, including its choices where Papyrus allows more than one
  rendering. It does not reproduce its code: the implementers never saw it,
  and the module layout, algorithms and data structures differ (see
  `crates/pex/src/decompile/mod.rs`).
- The event name list was rebuilt from the Creation Kit wiki's event pages;
  the opcode table and file layout from the UESP page and the game files.
- Earlier commits in this repository's history contain the ported code under
  its LGPL 3 licence. The rewrite does not change their licence.

## Process record

| Date | Step |
|---|---|
| 2026-12-04 | Specifier recorded the golden outputs of the ported build (`fe63145ad`) for 52 128 scripts from Skyrim SE and LE, Fallout 4 with its DLC and installed mods, Starfield and Fallout 76: all parse and decompile. |
| 2026-12-04 | `13831994c`: the ported reader, opcode table and decompiler removed; interface stubs and `pex_golden` committed. |
| 2026-12-04 | `a882306c0`: implementer 1 (fresh context) wrote the reader, opcode table and model methods from the UESP page, the game files and the golden outputs. Specifier's check: `parse` matches on all 52 128 scripts; no `unsafe`; none of implementer 1's 41 tool calls named a source behind the wall. |
| 2026-12-04 | `105bee9c8`…`982d74dc0`: implementer 2 (fresh context) wrote the decompiler (`decompile/{function,flow,ops,script,events,types}.rs`) and the R1, R3–R10 tests from this brief, the `papyrus` crate, the CK wiki event lists, the game files and the golden outputs. It reported opening nothing behind the wall. `92a304d72`: it raised the pex example-count ceiling in `byroredux/src/workspace_hygiene_tests.rs` for `pex_golden.rs`. |
| 2026-12-04 | Specifier's check of phase 2: `pex_golden compare` reports `same` for all 52 128 scripts (parse and decompile); every command in *Acceptance* 2 passes, with no warnings once the specifier's own `pex_golden.rs` took clippy's `sort_by_cached_key`; the public `DecompileError` is unchanged from the stub; none of implementer 2's 228 tool calls named a source behind the wall. |
