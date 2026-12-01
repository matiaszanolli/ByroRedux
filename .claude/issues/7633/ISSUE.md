# #7633: MODS-D5-02: The pending-command caps are global, so the principal that happens to hit a full queue is quarantined, including for another principal's (or a legacy script's) traffic, and well within its own per-entry budget

Labels: medium, tech-debt, bug

> Filed from the mod-support audit report `AUDIT_MODS_2026-11-30.md` (audited at `12831ea37`; the report is not committed at filing time, so this issue carries the whole finding).

## Pre-filing check
A second reader tried to disprove this against committed code before filing. Result: **CONFIRMED**.

HEAD extensions/commands.rs checks host-wide pending_* length plus this batch and calls reject_deferred_commands (sets Quarantined) on the submitter; install.rs enqueue_published_event feeds the same custom-event Vec from SendModEvent; world queues drain only after a whole dispatch call; host.wit states no 256 limit; SCALE-013 wording matches the design doc.

## Finding

- **Severity**: MEDIUM
- **Verification (audit)**: Checked in code: the pending counts include every package's entries, and the rejection quarantines the package being committed.
- **Dimension**: 5 (two-stage commit / fault isolation)
- **Location**: `byroredux/src/extensions/commands.rs:243-368` (cap checks) and `:370-378` (`reject_deferred_commands`); `byroredux/src/extensions/install.rs` (`enqueue_published_event`, which feeds the same custom-event queue from VM `SendModEvent`)
- **Status**: NEW
- **Confidence**: CONFIRMED from code (not run)
- **Mechanism**: native host
- **Game**: all
- **Description**: `pending_{custom_events, setting_writes, actor_value_writes, package_evaluations, animation_commands, reputation_writes}` are single host-wide vectors, 256 entries each (custom events also 1 MiB). `apply_delivery_result` checks `existing + this batch` and, on overflow, rejects the whole batch (own component state and storage too) and permanently quarantines the component that submitted it. World queues are drained only after a whole `dispatch_*` call, i.e. after every event of that family this frame times every component; custom events only once per frame at the next Late pass; settings once per frame. So: (a) package A fills the queue, package B publishes one event and B is quarantined; (b) legacy-script `SendModEvent` traffic fills the custom-event queue and the next publishing guest is quarantined; (c) one correct package that queues one package re-evaluation (or actor-value write) per cell-load or hit event is quarantined at the 257th event of one frame; (d) one callback queuing 257 world writes is quarantined although `max_commands_per_entry` is 1024.
- **Evidence**: `let next_event_count = pending_custom_events.len().checked_add(staged_events.len())...; if next_event_count > MAX_PENDING_CUSTOM_EVENTS { return Err(..) }` → `hosted.instance.reject_deferred_commands(phase, ..)`. `custom_event_queue_overflow_rejects_the_entire_deferred_batch` pins the rejection with the queue pre-filled under the same principal; no test fills it from another one. Design doc SCALE-013: "Resource exhaustion MUST degrade by rejecting or quarantining the responsible principal, not by violating other principals' budgets." Dimension bullet "one faulted package must not block another" does not hold for this path. The 256 limits are not in `host.wit` (grep), so a guest cannot know them.
- **Impact**: A well-behaved package is disabled for the session, with a fault naming it as the offender.
- **Confirming test**: two packages A and B in one host (`install_package` twice with `manifest(id)`); set `host.pending_custom_events` to `MAX_PENDING_CUSTOM_EVENTS` events with `sender = A`; call `apply_delivery_result(&mut host.components[1], Ok(vec![HostCommand::PublishEvent(<B-namespace event>)]), LifecyclePhase::Activate, &B, delivery_commit_context!(host, stats))`. Expected per SCALE-013: B stays `Active`. Predicted: `Quarantined`.
- **Related**: MODS-D5-03.
- **Suggested Fix**: Account the caps per principal. Treat a full shared queue as back-pressure (reject or truncate the batch with a diagnostic) and quarantine only a principal that exceeds its own published budget.

## Completeness Checks
- [ ] **SIBLING**: Same pattern checked in related files, catalog rows and games
- [ ] **LOCK_ORDER**: If a RwLock scope changes, TypeId-sorted acquisition is preserved
- [ ] **TESTS**: A regression test pins this specific fix
