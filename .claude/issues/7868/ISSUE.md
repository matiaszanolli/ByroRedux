# #7868 — CHAR-2026-12-07-D4-03: Fallout vendor services read the class from the Use-Traits terminal

Labels: low, character, game:fo3, game:fnv, bug

**Source**: `docs/audits/AUDIT_CHARACTER_2026-12-07.md` · audited at `325a9f05f` · filed against `656a3d804`
**Check at filing**: The files named under Location are unchanged since the audit; the finding was not re-derived at filing.

- **Severity**: LOW
- **Dimension**: Population Boundary
- **Game**: FO3, FNV
- **Location**: `byroredux/src/barter/fallout.rs:11-15`
- **Description**: `services` takes the auto-calc class from `npc.r#traits.class_form_id`. Class rides "Use Stats" (`ResolvedNpc::stats`: "SPECIAL / class / level"), which every other class reader uses. The `resolve_inherited_call_sites_are_enumerated_and_pinned` guard counts calls, so a wrong-terminal field read passes it.
- **Evidence**: Through `ResolvedNpc` the two terminals name different classes on 203 FNV and 207 FO3 actors. None of those has the auto-calc service bit, so no vanilla vendor is affected today.
- **Impact**: A modded vendor that inherits traits and stats from different templates sells the wrong item categories.
- **Suggested Fix**: Read `npc.stats.class_form_id`, with a test whose two templates disagree.

## Completeness Checks
- [ ] **SIBLING**: Same pattern checked in related files
- [ ] **TESTS**: A regression test (or the repaired gate) pins this specific fix
