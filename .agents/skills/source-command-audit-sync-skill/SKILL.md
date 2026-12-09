---
name: source-command-audit-sync-skill
description: Refresh the canonical ByroRedux audit instructions against repository changes since the last sync. Recheck issue state, code premises, ownership, and Codex wrapper descriptions. Use when the user requests an audit-skill refresh against the code or invokes audit-sync.
---

# Audit-Skill Sync

Use the Claude Code command as the canonical workflow instead of maintaining a duplicated snapshot.

## Load the Canonical Command

1. Read `.claude/commands/audit-sync/SKILL.md` completely.
2. Run its `prep.sh` exactly as described; it renders `brief.tmpl` into the scratch directory and validates `groups.txt`.
3. Follow its five phases: prep, fan-out by `groups.txt`, collect proposals, verify (validator + skill-reading Rust tests), close (update `BASELINE`, report gaps and fixed-but-open issues).

## Adapt Claude Conventions to Codex

- Treat the user's text after the skill request as the command arguments described by the canonical skill's `argument-hint`.
- Interpret Claude background agent fan-out as Codex sub-agent delegation, one per `groups.txt` line, all launched together as the canonical command does, each told not to start sub-agents or run the validator; without delegation, work through the groups sequentially using the rendered brief.
- Do not commit unless the user asks.

Do not copy the canonical command body into this skill. The Claude command is the single source of truth.
