---
description: "Fetch a GitHub issue, investigate, plan, implement, test, and commit the fix"
argument-hint: "<issue-number>"
model: sonnet
effort: high
---

# Fix Issue Pipeline

## Phase 1: Fetch
`$ARGUMENTS` is one issue number. If it lists several or a range, give each to its own
`general-purpose` subagent (`model: "sonnet"`), one at a time, in order. Each reads this file and
runs Phases 1–8 for its one issue, with its own commit and close. Put the commit rules from your
memory notes in its brief; if Phase 4 applies, it stops and reports instead of editing. Keep only
its one-paragraph result. Use `.claude/issues/<number>/ISSUE.md` for each, never the whole
argument string.
If `.claude/issues/<number>/ISSUE.md` already exists (`/audit-publish` writes a curated one), read it and skip the fetch; never overwrite it.
```bash
gh issue view $ARGUMENTS --repo matiaszanolli/ByroRedux --json title,body,labels,state
```
Otherwise save the details to `.claude/issues/$ARGUMENTS/ISSUE.md`.

## Phase 2: Classify Domain
Classify the issue — the matched crate becomes the `-p` test target in Phase 6:
- **renderer** → `byroredux-renderer` — Vulkan, pipeline, GPU memory, sync, shaders, RT acceleration
- **ecs** → `byroredux-core` — Storage, queries, world, systems, resources, components
- **nif** → `byroredux-nif` — NIF parsing, block types, version handling, import pipeline
- **animation** → `byroredux-core` (+ `byroredux-nif` for KF import) — interpolation, blending, animation system
- **bsa** → `byroredux-bsa` — BSA/BA2 archive reading, extraction, decompression
- **esm** → `byroredux-plugin` — ESM record parsing, cell loading, XCLL lighting
- **platform** → `byroredux-platform` — Windowing, input, OS abstractions
- **cxx** → `byroredux-cxx-bridge` — C++ interop
- **binary** → `byroredux` — Game loop, scene setup, demo code

## Phase 3: Investigate
Read only the source files on the code path — don't pre-read a whole crate, and
don't re-read files already in context. `rg` for the symbol first, then Read with
`offset`/`limit` around it; never Read a whole large file. Trace the path inline.
Batch independent searches and reads into one command (`rg` plus several `sed -n a,bp`
ranges in one Bash call) instead of one call per file: each extra call costs a full turn
of context.

**Specialist agents are a last resort, not a default.** Each one is a fresh
context window — only delegate when the issue genuinely spans 2+ domains *and*
you can't trace it yourself. When you do, ask the agent for a conclusion
(file:line + cause), not file dumps.

**INVESTIGATION.md is optional.** Skip it for single-site fixes — the commit body
covers those. Write it only when the investigation uncovered non-obvious findings
worth preserving (cross-file interactions, a wrong-looking-but-correct invariant).

## Phase 4: Scope Check
If fix touches >5 files, pause and confirm with the user before proceeding.

## Phase 5: Implement
Follow project conventions from CLAUDE.md.
- Shaders: recompile SPIR-V if GLSL changed
- No new dependencies without user approval
- **Inner loop = `cargo check -p <crate>`** (the Phase 2 crate), not the full
  workspace. It's the fastest signal while iterating. Do *not* run `cargo test`
  on every edit — save it for Phase 6.

## Phase 6: Verify
Scope first, widen only at the end. Keep output quiet so test logs don't flood
context — `-q` prints dots for passes and full detail only for failures.

```bash
cargo test -q -p <crate>          # the Phase 2 crate — the only suite that can regress for a scoped fix
# Full workspace ONLY when the fix changes an item other crates use, or touches
# core/shared code. Filter the output; the dots are noise:
cargo test -q 2>&1 | grep -E 'test result|FAILED|panicked|^error|^warning'
```
All tests must pass with zero warnings. For a fix confined to one crate with no
cross-crate surface, the scoped run is sufficient — say that you scoped it.

## Phase 7: Completeness Checks
Before committing, verify:
- [ ] **UNSAFE**: Any new unsafe blocks have safety comments
- [ ] **SIBLING**: Same bug pattern checked in related files
- [ ] **DROP**: Vulkan object lifecycle correct (destroy-before-parent)
- [ ] **TESTS**: Regression test added if applicable
- [ ] **PINS**: A HIGH/CRITICAL fix whose proof is an `#[ignore]`d real-data test
      appends `<lane> <test fn>` to `.github/real-data-pins.txt` (#6224)

## Phase 8: Commit & Close
Commit with conventional message referencing the issue:
```
Fix #<number>: <description>
```
Close the issue:
```bash
gh issue close $ARGUMENTS --repo matiaszanolli/ByroRedux --comment "Fixed in <commit-hash>"
```
