---
name: source-command-audit-speedtree-skill
description: Audit ByroRedux SpeedTree (.spt) for Oblivion, Fallout 3, and Fallout New Vegas. Covers the parameter reader, TREE-to-billboard and wind wiring, procedural trunk, branch, and leaf generation and its preview-gated engine route, and the reference-billboard comparison harness. Use for SpeedTree, .spt, tree billboard, or procedural tree generation audits.
---

# SpeedTree Subsystem Audit

Use the Claude Code command as the canonical workflow instead of maintaining a duplicated snapshot.

## Load the Canonical Command

1. Read `.claude/commands/audit-speedtree/SKILL.md` completely.
2. Read `.claude/commands/_audit-common.md` and `.claude/commands/_audit-severity.md` completely before auditing.
3. Verify the canonical command's premises, then follow its test lanes, generator and comparison checks, and finding format. Apply its tuning-set restrictions when collecting or reporting model-level evidence.

## Adapt Claude Conventions to Codex

- Treat the user's text after the skill request as the command arguments described by the canonical skill's `argument-hint`.
- Resolve each `/audit-<name>` reference to that audit's `SKILL.md` under `.claude/commands/`, and route Skyrim and later `BSTreeNode` trees to `audit-nif`, distant tree LOD to `audit-exterior`, and NIFAL material-translation findings to `audit-nifal`.
- Prefer the repository's codebase-memory graph tools for TREE wiring and import-path tracing; use text search for tag numbers, `.spt` literals, guard test names, and graph gaps.
- Run the requested dimensions inline in the canonical risk order.
- Preserve the canonical output path and do not create GitHub issues; publishing remains a separate audit-publish action.

Do not copy the canonical command body into this skill. The Claude command is the single source of truth.
