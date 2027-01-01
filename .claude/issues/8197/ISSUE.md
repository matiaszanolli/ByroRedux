# AI-2026-12-31-D1-01: UseMagic wins a tree without a spell or a casting system

[GitHub issue #8197](https://github.com/matiaszanolli/ByroRedux/issues/8197) · medium, ai, gameplay, bug, game:skyrim

The first target's placed reference becomes both `spell_form_id` and target_form_id. Only SpecificReference can pass `target_reference`, so the facing fallback cannot run. Timing slots are inferred from magnitudes, and the location is discarded. The installer returns success without any cast consumer.

### Trigger
Skyrim-style PACK, any cell and active hour. At spawn use a condition-free tree with UseMagic first, a SpecificReference target for an actor, then a valid equal-rank Travel leaf. Synthetic trigger. No vanilla positive claimed.

### Location
`byroredux/src/npc_spawn/ai_package/tree.rs:84–90, 195–199, 419–466` (`tree_decision`, `target_reference`, `leaf_behavior`), `byroredux/src/npc_spawn/ai_package.rs:662–668, 848–850, 1793–1823` (install, `tree_leaf_done`, `rerun_tree_leaf`)

### Evidence
`audit_probe_target_is_not_a_spell` — The tree chose Cast with both IDs set to 0x4321 despite no spell input and a valid Travel alternative. `tree_decision` returns immediately on success. Spawn inserts CastPackageBehavior. All tracked Rust references show no query consuming it, no `cast_package_system` and no insertion of CastPackageStarted. The scheduler declares writes for teardown only. `installs_nothing` recognizes only Sandbox with sitting disabled. A running Cast falls through `tree_leaf_done` to false.

### Impact
No spell fires, the fallback walk is skipped and the actor can stay idle for the full package. AIP-CAST-003 is optional but AIP-TREE-007 requires unimplemented leaves to decline.

### Suggested Fix
Return NoRuntime until a consumer can resolve spell, recipient, cadence and blocking. Test an isolated leaf and a tree with a runnable fallback.

### Related
#6634. Independent of the runtime storage panic in ECS-2026-12-30-D7-01 and the vacuous combined fixture TD9-2026-12-30-02. The ECS probe's 11 unresolved Skyrim declines do not exercise this accepted path.

## Audit source
AI-2026-12-31-D1-01 · 1 (selection and schedules) · `docs/audits/AUDIT_AI_2026-12-31.md` at `c8e3042f9` (audited code). The named probes ran in a disposable checkout. They are synthetic fixtures outside the repository test suite.

## Completeness Checks
- [ ] **SIBLING** — Compare template and instance leaves, including a runnable fallback.
- [ ] **LOCK_ORDER** — Preserve TypeId-sorted acquisition if lock scopes change.
- [ ] **TESTS** — Add a regression test for the trigger and expected outcome above.
