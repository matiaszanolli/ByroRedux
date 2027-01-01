# AI-2026-12-31-D2-01: A targeted Sit can take a different chair

[GitHub issue #8199](https://github.com/matiaszanolli/ByroRedux/issues/8199) · medium, ai, gameplay, bug, game:skyrim

Sit and UseIdleMarker reduce a specific or keyword-linked target to a generic Eat location. The named piece only bypasses ownership filtering. The candidate set still includes every chair.

### Trigger
Skyrim SitTarget-style tree, any loaded interior and active hour. Give a non-creature actor a sit clip, a target chair A with its only marker reserved, and a free unowned chair B ten units away. Begin at A's pivot with authored distance zero. Constructed case.

### Location
`byroredux/src/npc_spawn/ai_package/tree.rs:395–414` (`leaf_behavior`), `byroredux/src/systems/eat_sleep.rs:408–409, 586–607` (`eat_sleep_system_inner`, `seat_at_marker`), `byroredux/src/systems/sandbox.rs:131–146` (`pick_nearest_seat`)

### Evidence
`audit_probe_specific_sit` — The runtime resolved chair 0xABC by name and seated the actor on 0xDEF. `target_distance` returns None at zero, so the radius defaults to 512. The call passes furniture=None and named=Some(A). Only furniture restricts the marker set. `pick_nearest_seat` removes A's reservation from consideration, selects B and immediately seats the actor within 64 units. The same happens for a free A whose marker lies farther than B's. `docs/engine/npc-spawn-ai-packages.md:194–200` explicitly requires that piece's marker and counts 296 direct Skyrim target references. No observed vanilla misseat claimed.

### Impact
The engine can report the wrong current furniture for the entire package. Successful installation alone misses the error.

### Suggested Fix
Preserve exact-target intent separately from an area search. Restrict Sit to the named piece and retry if unavailable. Test both direct and linked targets with a competing seat.

### Related
AIP-TREE-004 and #6660. #8180 concerns height only. See `a_bed_the_package_names_is_taken_whoever_owns_it`, which uses one bed.

## Audit source
AI-2026-12-31-D2-01 · 2 (procedures) · `docs/audits/AUDIT_AI_2026-12-31.md` at `c8e3042f9` (audited code). The named probes ran in a disposable checkout. They are synthetic fixtures outside the repository test suite.

## Completeness Checks
- [ ] **SIBLING** — Compare directed Sit, linked targets and generic Eat searches.
- [ ] **LOCK_ORDER** — Preserve TypeId-sorted acquisition if lock scopes change.
- [ ] **TESTS** — Add a regression test for the trigger and expected outcome above.
