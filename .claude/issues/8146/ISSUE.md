# #8146 — Skill books (perk hook 11)

Labels: enhancement, low, gameplay, game:fnv, game:fo3, character

A vanilla Fallout perk uses these entry-point hooks, and the engine has no calculation for them to modify. They are catalogued **Blocked** on this issue (PERK-HOOK-014 in `docs/prd/perk-entry-points.md`; split from #6657, criterion A5).

**Hooks**
- 11 *Adjust Book Skill Points* (`Comprehension`)

**Missing**
Reading a book shows its text and grants no skill points.

**Done when** the mechanic exists, composes the hooks above, and their catalog rows are Consumed (`crates/scripting/src/perk_entry_points/catalog.rs`). Feature-sized work needs an approved PRD before implementation.
