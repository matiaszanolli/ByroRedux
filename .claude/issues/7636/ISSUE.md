# #7636: MODS-D5-05: `on-custom-event`'s index is not the manifest subscription index, and it shifts when a legacy channel declared before it is unsubscribed

Labels: medium, tech-debt, bug

> Filed from the mod-support audit report `AUDIT_MODS_2026-11-30.md` (audited at `12831ea37`; the report is not committed at filing time, so this issue carries the whole finding).

## Pre-filing check
A second reader tried to disprove this against committed code before filing. Result: **CONFIRMED**.

host.wit says the callback receives 'the exact manifest subscription index'; HEAD sandbox.rs builds custom_subscriptions as the custom-only filter of manifest.subscriptions, instance.rs passes position() in it and retain()s on unsubscribe. The instance.rs doc comment repeats the promise.

## Finding

- **Severity**: MEDIUM
- **Verification (audit)**: Static reading by one reviewer; the audit did not check it a second time (the pre-filing check above did).
- **Dimension**: 5 (event delivery)
- **Location**: `crates/mod-runtime/src/runtime/instance.rs:377-405` (`on_custom_event`) and `:347-372` (`apply_legacy_mod_event_subscription_commands`); `crates/mod-runtime/src/runtime/sandbox.rs` (list built by filtering `manifest.subscriptions` to custom ids)
- **Status**: NEW
- **Confidence**: shift on unsubscribe CONFIRMED from code; the filtered-list mismatch is CONFIRMED behaviour against the WIT wording, PLAUSIBLE that the wording means the full `subscriptions` list (the only plain reading)
- **Mechanism**: native host
- **Game**: all
- **Description**: `host.wit` says "The callback receives the exact manifest subscription index". The value passed is `position()` in `custom_subscriptions`, a list that (1) holds only custom channels, so `[activate, mod.x.ready]` delivers 0 where the manifest index is 1, and (2) is mutated with `retain`: if a manifest declares `[legacy channel L, native channel N]` and the guest unsubscribes L (or calls unsubscribe-all), N's index changes from 1 to 0. Runtime-added channels append and do not move static ones.
- **Evidence**: `.custom_subscriptions.iter().position(|subscribed| subscribed == &event.event)` then `call_on_custom_event(store, subscription_index)`. All host fixtures declare exactly one subscription (`custom_event_manifest`), so the index is always 0 in tests.
- **Impact**: A guest that dispatches on the index runs the wrong handler for a channel, with no fault.
- **Confirming test**: manifest with subscriptions `[ACTIVATE_EVENT, "mod.<id>.event.ready"]`; guest `on-custom-event` stores its argument in principal storage; publish and dispatch. Expected per WIT: 1. Predicted: 0. Then `[legacy L, native N]`: deliver N (1), apply `Unsubscribe{L}`, deliver N again (predicted 0).
- **Suggested Fix**: Fix each channel's index at instantiation as its position in `manifest.subscriptions` and never renumber (tombstone removed entries; reserve a separate range for runtime channels).

## Completeness Checks
- [ ] **SIBLING**: Same pattern checked in related files, catalog rows and games
- [ ] **LOCK_ORDER**: If a RwLock scope changes, TypeId-sorted acquisition is preserved
- [ ] **TESTS**: A regression test pins this specific fix
