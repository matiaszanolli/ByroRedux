# #7696 AI-1-03: A Once Per Day package that was running when combat, knock-out, restraint or `SetActorsAI 0` suspended it is blocked by its own 24-hour block after the suspension

**Labels**: low,ai,gameplay,bug

From `docs/audits/AUDIT_AI_2026-12-01.md` (`/audit-ai`, audit HEAD 1a5317489).

- **Severity**: LOW
- **Dimension**: 1 (Selection flags) / interaction with the combat suspend (Dim 4 owns the suspend itself)
- **Location**: `byroredux/src/npc_spawn/ai_package.rs:982-999` (`suspend_ambient_behavior_for_combat` sets `active_package_form_id = None`), `:1580` (`current` passed to the scan), `byroredux/src/npc_spawn/package_flags.rs:220-227` (`once_per_day_blocked` exempts only `current == Some(package)`)
- **Status**: NEW
- **Trigger**: any game with Once Per Day packages that install a behaviour (FNV 141, FO3 286, Skyrim 118, most Skyrim ones ForceGreet). An actor running such a package P is attacked (or knocked out, restrained, or AI-disabled by a script) while P's window is open; the suspension ends within the same window.
- **Description**: the module's own rule is "the running one carries on while its window is open" (`package_flags.rs:5-7`, PRD AIP-FLG-001). The suspend clears the runtime's `active_package_form_id` so the pass reselects after the interruption. On that reselect `current` is `None`, so P is no longer "the running package" and its block (first selected < 24 h ago, from `note_selected`) rejects it. The scan falls through to the next package; P cannot win again until 24 game hours after its first selection. The same reset also drops the Must Complete hold, which is arguably intended; the Once Per Day side is not.
- **Evidence**: `scan_with_flags(.., current = runtime.active_package_form_id, ..)` at `ai_package.rs:1576-1583`; the combat/unconscious/restraint tests (`combat_suspends_the_ambient_package_until_it_ends`, `unconsciousness_suspends_...`, `restraint_suspends_...`) use unflagged `pack()` fixtures, and the `package_flags` tests never call the suspend.
- **Impact**: an interrupted once-a-day activity is abandoned for the rest of the day instead of resumed. Narrow reach; no state corruption. Verified by reading the call path; not executed.
- **Related**: #7317 / #7341 / #7340 (the other Once Per Day entry paths, all closed); AI-1-04.
- **Suggested Fix**: remember the suspended winner (e.g. a `suspended_package` field on `AmbientPackageRuntime`, or a marker) and pass it as `current` for the first reselect after the suspension, so the running-package exemption survives the interruption.

## Completeness Checks
- [ ] **SIBLING**: Same pattern checked in the related movers / producers / consumers named above
- [ ] **LOCK_ORDER**: If a query or resource scope changes, TypeId-sorted acquisition and the system's declared `Access` are preserved
- [ ] **SAVE**: If a saved component's shape or a NOT_SAVED reason changes, the registry, `FORMAT_MAJOR` rule and completeness guards are updated
- [ ] **TESTS**: A regression test pins this specific fix
