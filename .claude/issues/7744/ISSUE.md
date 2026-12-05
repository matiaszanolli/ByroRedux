# #7744 TOOL-D3-01: A save load switches off a guest's manifest-declared SKSE mod-event subscriptions

Labels: medium,tech-debt,save-load,bug

From the tooling audit of 2026-12-05 (`docs/audits/AUDIT_TOOLING_2026-12-05.md`), audited at 456c9647a. Found by reading the code; not reproduced at run time.

- **Severity**: MEDIUM
- **Dimension**: SDK Contract
- **Exposure**: modder (and the player of that mod)
- **Location**: `byroredux/src/extensions/persist.rs` (`discard_outgoing_session_queues`); `crates/mod-runtime/src/runtime/instance.rs` (`UnsubscribeAll` arm, `on_custom_event`)
- **Status**: NEW (introduced by 549e212ce, the #7651 fix)
- **Description**: A restore is meant to reset each guest to its manifest's custom subscriptions. The host list is reset that way, but the instance receives `UnsubscribeAll`, which deactivates every active legacy slot, manifest-declared ones included. Only a guest `queue-legacy-subscribe` call reactivates a slot.
- **Evidence**:
  ```rust
  // persist.rs
  hosted.custom_subscriptions = hosted.manifest_custom_subscriptions.clone();
  hosted.instance.apply_legacy_mod_event_subscription_commands(&[
      byroredux_sdk::event::LegacyModEventSubscriptionCommand::UnsubscribeAll,
  ]);
  // instance.rs
  for slot in &mut data.custom_subscriptions {
      if slot.active_event().is_some_and(is_legacy_skse_mod_event_id) { slot.deactivate(); }
  }
  ```
  After the load the host still selects the component, the instance finds no active slot and returns `EventNotSubscribed`, and the delivery is recorded as a fault. `restore_saved_state` runs on every successful live load, including a save with no extension state.
- **Impact**: A package that declares a `legacy.skse.mod-event.*` channel in `[[subscriptions]]` stops receiving it after any load, and logs a fault per publication. It has no reason to re-subscribe a declared channel. Native `mod.<principal>.event.*` channels are unaffected.
- **Related**: #7651, #7636
- **Suggested Fix**: Give `ModInstance` a reset that restores the instantiation slot list (manifest slots active, runtime slots and callbacks dropped) and call it from the restore. Extend `a_restore_discards_undelivered_custom_events_and_runtime_subscriptions` with a declared legacy channel; its package declares none today, so it cannot see this.

## Completeness Checks
- [ ] **SIBLING**: Same pattern checked in related files
- [ ] **TESTS**: A regression test pins this specific fix
