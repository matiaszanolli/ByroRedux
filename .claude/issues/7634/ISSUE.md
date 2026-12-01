# #7634: MODS-D5-03: Deferred world writes are applied as one batch per group for all principals, so one bad command drops everyone's writes after their other state has committed

Labels: medium, tech-debt, bug

> Filed from the mod-support audit report `AUDIT_MODS_2026-11-30.md` (audited at `12831ea37`; the report is not committed at filing time, so this issue carries the whole finding).

## Pre-filing check
A second reader tried to disprove this against committed code before filing. Result: **CONFIRMED**.

HEAD commands.rs: each take_resolved_*/apply_pending_* takes the host-wide queue and any one `?` failure discards the group after apply_delivery_result has already committed guest state; the fault goes to record_host_fault with no component; guest-side queue-play-idle and reputation.queue do not validate the form; console execute() ignores the apply result.

## Finding

- **Severity**: MEDIUM
- **Verification (audit)**: Checked in code: each take drains every package's writes and one failed resolution fails the whole drain. No test run.
- **Dimension**: 5 (two-stage commit)
- **Location**: `byroredux/src/extensions/commands.rs:402-706` (the four `apply_pending_*` and `take_resolved_*`); queue-time checks `crates/mod-runtime/src/runtime/host/animation.rs:41-48`, `host/reputation.rs:33-55`
- **Status**: NEW (all-or-nothing within a batch is documented and tested; the cross-principal scope and the committed-but-never-applied guest state are not)
- **Confidence**: CONFIRMED from code (not run)
- **Mechanism**: native host
- **Game**: all (reputation: FNV)
- **Description**: Each `apply_pending_*` takes the whole host-wide queue (`std::mem::take`) and uses `?` per command, so the first failure discards every command in that group from every package and every callback in the pass. By then each contributor's component rows, principal storage, subscriptions and published events are already committed (`apply_delivery_result`), so a guest can record "I granted fame / played the idle / changed the value" for a write that never happened; it gets no callback or result. The fault is recorded under `byro.engine/extension-host`: the offending component is not named and not quarantined, so a recurring-update guest can repeat it every pass. A bad command is easy to produce: `queue-play-idle` checks only entity visibility and `local != 0`, and `reputation.queue` only target visibility, so a form from an unloaded plugin passes the guest-side check and fails at `resolver.global_form_id`. (Actor values check AVIF at queue time, so their realistic failures are rarer.) Console commands print success even when the world batch is then rejected (`ExtensionConsoleCommand::execute` applies after the result is fixed).

  | group | guest can record a write that never happened | failed batch drops other principals' writes | contract says so |
  |---|---|---|---|
  | actor values | yes | yes | README: "stage and validate the full batch"; nothing on scope across principals or on guest state |
  | package re-evaluation | yes (stale handle or missing storage only) | yes | no |
  | animation | yes | yes | README: portable forms resolved first; nothing on batch scope |
  | reputation | yes | yes | README: "unresolved forms reject the complete deferred batch" |

- **Evidence**: `for command in commands { let idle = resolver.global_form_id(command.idle).ok_or_else(..)?; resolved.push(..) }`. `reputation_projection_and_writes_share_canonical_actor_state` pins "an unresolved REPU rejects the batch" with a single source. ECS-007 in the design doc: "Whether a batch is atomic MUST be explicit in the interface"; `host.wit` says only "deferred".
- **Impact**: One buggy package silently disables another's gameplay writes, with the diagnostic pointing at the engine.
- **Confirming test**: world and resolver as in `animation_projection_and_command_share_the_authored_idle_runtime`; two hosted packages; push through `apply_delivery_result` for A `HostCommand::PlayIdle(handle, FormRef::new([99;16], 1))` and for B `PlayIdle(handle, Skyrim.esm:0x55)`; call `apply_pending_world_commands`. Expected: B's idle 0x55 applied, a fault naming A. Predicted: `ActorCinematicState` unchanged, one `byro.engine` fault.
- **Related**: MODS-D5-02.
- **Suggested Fix**: Carry principal/component and a delivery id on each queued command, make the atomic unit one delivery's commands, and attribute the fault to it. State in `host.wit` that world writes are best-effort after the state commit.

## Completeness Checks
- [ ] **SIBLING**: Same pattern checked in related files, catalog rows and games
- [ ] **LOCK_ORDER**: If a RwLock scope changes, TypeId-sorted acquisition is preserved
- [ ] **TESTS**: A regression test pins this specific fix
