# #7651: MODS-D5-06: A live load does not discard the extension host's queued custom events, so the outgoing session's mod events reach the loaded one

Labels: low, tech-debt, bug

> Filed from the mod-support audit report `AUDIT_MODS_2026-11-30.md` (audited at `12831ea37`; the report is not committed at filing time, so this issue carries the whole finding).

## Pre-filing check
A second reader tried to disprove this against committed code before filing. Result: **CONFIRMED**.

HEAD restore_saved_state and live_load.rs discard_outgoing_session_requests never touch pending_custom_events or reset hosted.custom_subscriptions, while the latter resets VmModEventInbox with the stated no-cross-session rule and extension_custom_event_dispatch_system copies legacy events back into it.

## Finding

- **Severity**: LOW
- **Verification (audit)**: Static reading by one reviewer; the audit did not check it a second time (the pre-filing check above did).
- **Dimension**: 5 (saved state / handles die with the world)
- **Location**: `byroredux/src/extensions/persist.rs:213-296` (`restore_saved_state`); `byroredux/src/save_io/live_load.rs:500-520` (`discard_outgoing_session_requests`); `byroredux/src/extensions/systems.rs` (`extension_custom_event_dispatch_system`)
- **Status**: NEW
- **Confidence**: CONFIRMED from code (not run)
- **Mechanism**: native host
- **Game**: all (legacy half: Skyrim SKSE ModEvents)
- **Description**: `pending_custom_events` holds events published after the last custom-event pass (later Late-stage guests, Late dialogue fragments' `SendModEvent`, debug-console commands). Neither restore nor the load drain clears it. On the first loaded frame the custom pass delivers them to guests and copies the legacy ones into `VmModEventInbox` and `PapyrusModEventRuntime`. The load drain resets `VmModEventInbox` with the stated rule "mod events sent in the outgoing session are not delivered into the loaded one"; this upstream queue undoes it. Related and smaller: runtime legacy subscriptions made by guests are also left in place by a same-session load, while a cold load restores the manifest set (`host.wit` calls them transient, "must be refreshed after load"), so the same save behaves differently in the two cases. The queue is also not saved, so a save taken between publish and delivery keeps the publisher's committed state and loses the event.
- **Evidence**: `restore_saved_state` assigns handles, state, storage, retained rows, containers and builders only.
- **Impact**: A cross-timeline callback or script event after quickload. Narrow window.
- **Confirming test**: `host.enqueue_published_event(..)`; `restore_extension_state(&world, &empty_snapshot())`; assert `pending_custom_events.is_empty()`. Predicted: length 1.
- **Related**: #7229 / #7230 (same class for other session queues).
- **Suggested Fix**: In `restore_saved_state` clear `pending_custom_events` (and the pending world queues) and reset each component's subscriptions to the manifest set.

## Completeness Checks
- [ ] **SIBLING**: Same pattern checked in related files, catalog rows and games
- [ ] **LOCK_ORDER**: If a RwLock scope changes, TypeId-sorted acquisition is preserved
- [ ] **TESTS**: A regression test pins this specific fix
