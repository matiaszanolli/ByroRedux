# #7734 — xct.sweep ignores default package lists (DPLT) when picking cross-space targets

URL: https://github.com/matiaszanolli/ByroRedux/issues/7734
Labels: bug,low,tech-debt,ai

Found by reading the code at `33521fddf` during the 2026-12-05 audit-skill sync. Not reproduced in a running engine.

**Problem.** The `xct.sweep` console command (`byroredux/src/commands/scene.rs`) picks cross-space targets from `resolve_inherited_ai_packages(..).ai_packages`, the actor's own `PKID` list. Spawn (`npc_spawn/ai_package.rs`) and revive (`systems/revive.rs`) use `ResolvedNpc::package_candidates`, which also includes the `DPLT` default package list (#4137).

So the sweep skips actors whose packages come only from a default list. This is a diagnostic gap only.

