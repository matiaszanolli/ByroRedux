---
name: "source-command-audit-sync-skill"
description: "Re-sync every audit skill against the code that landed since the last sync — closed-issue sweep, delta read, premise re-measure, owner-map fold-in"
---

# source-command-audit-sync-skill

Use this skill when the user asks to run the migrated source command `audit-sync-SKILL`.

## Command Template

# Audit-Skill Sync

Audit skills describe the code: struct sizes, counts, test names, known-open issues. Fix commits change the code without touching those files, so the skills go stale. In every sync so far, most of the rot has been closed issues still described as open. This skill brings every `.Codex/commands/audit-*/SKILL.md` and the shared `_audit-*` files back in line with HEAD. It does not audit the code and does not fix it: real bugs that surface are reported to the user, not fixed.

Files in this directory:
- `.Codex/commands/audit-sync/prep.sh`: the deterministic preparation step.
- `brief.tmpl`: the instructions every agent reads.
- `groups.txt`: which agent owns which skills.
- `BASELINE`: the commit the last sync matched.

## Phase 1: Prep

```bash
SCRATCH=<session scratchpad>/audit-sync
.Codex/commands/audit-sync/prep.sh "$SCRATCH"            # base = BASELINE; override with --base <rev>
```

The script writes the following into `$SCRATCH`:
- *BRIEF.md*
- *open.txt*
- *closed_since.tsv*
- *cited_closed_recent_map.txt*
- *weights.tsv*
- *routed.tsv* (every changed file with its risk and owners, for an agent to filter by skill)
- an empty *proposals.md*

It also prints each group's weight: the changed files routed to it through `_audit-owners.md`, and the cited issues closed since the base. It exits non-zero if `groups.txt` misses an `audit-*` directory or lists one twice. A newly added audit skill must go into a group first.

Look at the printed weights. If one group carries well over ~2× the median of either number, split it in `groups.txt` before fanning out. Ten groups was the right size for ~300 commits; the per-game audits each get their own group when their routed counts dwarf the rest (the 2026-10-12 run used fourteen for 239 commits, with `fo3` and `oblivion` split out of the old `fo3-oblivion` pair; the 2026-10-15 run used sixteen for 337 commits, splitting `scripting` (157 routed files, 22 cited-closed: the M47.2 VM wave) from `papyrus-character` and `fo4` from `starfield`; the 2026-10-20 run used seventeen for 379 commits, giving `performance` its own group apart from `renderer`; the 2026-10-24 run kept the same seventeen for 197 commits, as did the 2026-10-27 run for 198, the 2026-10-31 run for 136 and the 2026-11-06 run for 296; the 2026-11-09 run used eighteen for 246, splitting `tech-debt` out of `safety`: 211 routed files and 16 cited-closed was ~2× the median; the 2026-11-14 run kept the eighteen for 123 commits, as did the 2026-11-19 run for 332, the 2026-11-20 run for 76, the 2026-11-22 run for 142 and the 2026-11-22 second run for 52, the 2026-11-23 run for 143 and the 2026-11-23 second run for 71; the 2026-11-28 run used nineteen for 191, splitting `gameplay` from `physics audio`: 25 cited-closed issues were `gameplay`'s alone; the 2026-11-30 run kept the nineteen for 138; the 2026-12-05 run used twenty-one for 312, the new `ai` and `mods` skills in groups of their own; the 2026-12-07 run used twenty-two for 217, splitting `runtime` from `exterior`: 14 cited-closed was well over 2x the median; the 2026-12-09 run kept the twenty-two for 233). Two skills' routed counts are inflated by churn, not code: `regression` (every `.Codex/issues/` note) and `tech-debt` (the `docs/audits/` reports, other `docs/` edits, `.Codex/commands/`). Discount those two before splitting.

## Phase 2: Fan out

Launch one background `general-purpose` agent per `groups.txt` line with `model: "sonnet"`, all in a single message. Each prompt contains:
- an instruction to read `$SCRATCH/BRIEF.md` first and follow it exactly;
- the exact files the agent owns (`.Codex/commands/audit-<skill>/SKILL.md` plus any helper scripts in that directory);
- the main delta paths for its skills (crates and `byroredux/src` modules from `_audit-owners.md`);
- any skill-specific hot spots: issues from `cited_closed_recent_map.txt`, or a session closeout in HISTORY.md that touched the area.

The `meta` group also owns the following, and should check that every shim's description still matches its skill:
- `_audit-common.md`, `_audit-owners.md`, `_audit-severity.md`, `_audit-validate.sh`, `_audit-route.sh`;
- all Codex wrappers matching `.agents/skills/*/SKILL.md`. Follow each wrapper's reference to its canonical command or shared file under `.Codex/commands/` and compare the descriptions.
- the `.Codex/agents/*.md` specialists: they rotted for five months
  because no sync group and no validator glob reached them; 88ea1a2f6
  (#5839) added them to the validator corpus and this group, and their
  layout facts must point at AGENTS.md / docs/engine (or a live `ls` /
  `grep`) instead of hand-typed trees or file lists.

Agents must not start sub-agents. A nested agent's completion notice never reaches its parent (see `/audit-suite`, orchestration hazard).

## Phase 3: Collect

As each report arrives:
1. Append its "proposed edits to files I don't own", code gaps and fixed-but-open issues to `$SCRATCH/proposals.md`. Keep a heading per group.
2. Once that agent is finished, fold any proposal aimed at another agent's skill into that skill yourself. Never edit a file whose owning agent is still running. Check each claim against the code before you write it: an agent's proposal is a lead, not a fact.

After the `meta` agent finishes, fold in all the `_audit-owners.md` row proposals:
- Rows are first-match prefixes, so a specific row goes **above** the general row it narrows.
- Never drop an owner that the general row gave the path, unless the proposal says why.
- Check each new row with `printf '%s\n' <path> | .Codex/commands/_audit-route.sh`.

## Phase 4: Verify

```bash
bash .Codex/commands/_audit-validate.sh 2>&1 | grep -E 'FAIL|STALE|OK:|ADVISORY — closed'
git diff --stat -- .Codex .agents
```

Run it once, here, and tell agents not to run it themselves: 22 concurrent runs pushed load to ~45 on 2026-12-07, and each run saw the others' half-edits as failures; they self-check backticked paths with `git ls-files` and symbols with `git grep -nw` instead. The validator takes ~80-150 s (longer while other agents compile). It exits 1 on a stale path or on a backticked symbol in a skill that no tracked source file contains (7f1e0db7a, #6381: the corpus now includes `scripts/*`, native sources, `.tsv` and `Cargo.lock`), including any part of a qualified `A::b` span that appears on no non-comment code line (cefeae46b, #7515; another project's names need an entry in the script's external qualified-name list, and `bench_*` names are checked since 44911e4b1, #7514), and the exit happens *before* its later advisories print, so a symbol failure hides the closed-issue list until it is fixed. A passing run prints `OK:`. Its last advisory, `ADVISORY — closed issues described as open` (1f6594b18, #6383), is a free second pass over the main source of drift: every `file:line #N CLOSED` row is a cited issue GitHub now reports closed beside a "known open / still open" cue. It catches issues closed *after* the baseline too, which `cited_closed_recent_map.txt` cannot. Fix each row the way Phase 2 describes; `SKIP_ISSUE_STATE_CHECK=1` silences it.

Skill-reading tests: rerun any whose matched text was touched.

| Test | Reads | Run |
|---|---|---|
| `gpu_material_size_claims` (4 tests) | every `.Codex/commands` file | `cargo test -p byroredux-renderer --lib gpu_material_size_claims` |
| `the_audit_skill_does_not_claim_the_rt_integrity_chain_is_unread` | `audit-renderer` | bin crate, below |
| `prose_states_the_live_reservoir_stride` | every `.Codex/commands` file | `cargo test -p byroredux-renderer --lib prose_states_the_live_reservoir_stride` |
| `documented_texture_role_list_matches_the_struct` | `audit-nifal`, `audit-fo4`, `_audit-common.md` | bin crate, below |

To re-derive the list: `git grep -n '\.Codex/commands' -- '*.rs'`, keeping the non-comment hits. The `skin_offsets_hasher_tests.rs` guards pin `_audit-common.md`'s hot-path rule in code but never read the file.

The bin crate needs rustc ≥ 1.97 (wasmtime 51's MSRV; `rust-version` in the workspace `Cargo.toml`):
`TC=$(rustup which --toolchain 1.100.0 cargo); PATH="$(dirname "$TC"):$PATH" "$TC" test -p byroredux --bin byroredux -- <filter>`.

## Phase 5: Close

1. Write the HEAD that prep reported (`<short-hash> <YYYY-MM-DD>`) into `BASELINE`. That is the commit the agents synced against, not a later HEAD.
2. Report to the user:
   - one line per skill on what was wrong and what changed;
   - **real code gaps or bugs to file**, after checking each one yourself;
   - **issues fixed in code but still open**, with their fixing commits. A `Fix #A, #B` subject auto-closes only `#A`.
3. Commit only when the user asks: `docs(audit): re-sync audit skills against <base>..<head>`.
