# #7950: Live load: the pre-reload ledgers still read with no load order when the session has none (remainder of #7819)

State: OPEN · Labels: bug, medium, save-load

**Source**: re-check of `docs/prd/portable-save-references.md` §3 against #7819 (`72bca41f0`) · checked at `deef98bb3`

- **Severity**: MEDIUM
- **Location**: `byroredux/src/save_io/live_load.rs:780` (translator taken), `:788-790` (pre-reload restore), `:776-778` (stale comment); `PRE_RELOAD_RESOURCES` at `:43-56`
- **Status**: the remainder of #7819. Its commit message says: "The pre-reload ledger restore still runs before any load order exists in that state; the post-reload wholesale restore re-asserts them through the right translator."
- **Data-Loss Class**: silent-drop during the reload. The post-reload restore re-asserts the saved values.

**Description.** #7819 makes the steps after the reload translate through the load order the reload installs (`translator_after_reload`, `:825`). The pre-reload restore of `PRE_RELOAD_RESOURCES` still runs with the translator taken before the reload. In a session that has no `LoadOrderIdentity` yet, that translator is `None`. The states that reach this are the ones #7819 lists: `--load N` with no `--cell` / `--grid` / `--wrld` and no `[defaults].cell`, a boot request `Action::Continue`, and F9 / `load` in a loose-NIF or failed-cell session.

**Evidence.** `translated(None, f)` runs `f` plainly (`save_io.rs:105`). A pair read with no translator installed "reads as the null form and counts nothing" (`crates/core/src/stable_form_id.rs:13-15`). Every plugin-keyed entry of the seven pre-reload ledgers is therefore dropped from what `restore_resources_subset` installs: `ReferenceEnableState`, `ReferenceLockState`, `ReferenceScriptState`, `ScriptedFactionChanges`, `ReferenceMotionTypeState`, `ActorRelocations` and `LeveledActorPicks`. The `TranslationReport` records none of it.

**Impact (not reproduced).** The reload's spawn-time consumers read these ledgers with every saved entry missing: `placement_is_disabled`, `skipped_at_home`, `scripted_motion_type`, `actor_base` and `stamp_quest_reference`. The post-reload `restore_resources` installs the saved values afterwards. The #3789 note in this file says the post-reload pass is additive-only and can neither spawn nor despawn. A reference the save disabled is therefore expected to spawn. A relocated actor is expected to appear at home, and a leveled actor to roll a new base. None of these was measured.

The comment at `:776-778` ("which the reload rebuilds unchanged, so even the ledgers restored before it translate through the right one") is false in this state.

**Related**: #7819, #6676, #3789; PSR-LOAD-002, PSR-LOAD-007 (`docs/prd/portable-save-references.md`); LMC-SAV-004.

**Suggested fix.** Build the translator before the pre-reload restore from the plugin list the reload will use. In this state, that is the save's own list, which the drain already falls back to (`session_plugin_list` returns `None` and `load_destination` uses the save's). Use the same translator for every step, so PSR-LOAD-007 holds by construction. Correct the comment at `:776-778`. Add a drain-level test with no `LoadOrderIdentity` that checks a pre-reload ledger entry is present while the reload places references.

## Completeness Checks
- [ ] **SIBLING**: every `translated(translator.clone(), …)` call in the drain uses the same translator
- [ ] **TESTS**: a regression test pins the pre-reload ledgers in a session without a load order
- [ ] **DOCS**: PSR §3 and LMC slice 3 text updated once fixed

