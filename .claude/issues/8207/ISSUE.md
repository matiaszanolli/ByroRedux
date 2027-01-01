# AI-2026-12-31-D5-01: Loading a saved actor snapshot onto an unloaded stub loses completed travel

[GitHub issue #8207](https://github.com/matiaszanolli/ByroRedux/issues/8207) · high, ai, gameplay, bug, save-load

The resident pass matches by FormID. An UnloadedReferenceStub has a FormID and transform. The restore takes the saved row and accepts missing ambient runtime. Promotion later captures ordinary reference state and replaces the stub without carrying its procedure markers over to the new body.

The audit rated this medium. The shared severity rules require **high** because loading silently discards saved gameplay progress.

### Trigger
Skyrim or Fallout exterior, any hour. Save with completed travel parked for an evicted persistent actor and no ledger journey. Reload outside its active tile with a logical stub already present when resident snapshots drain. Then stream in the body.

### Location
`byroredux/src/save_io/live_load.rs:350–362,843–867` (`reload_exterior_session`, `restore_resident_actor_snapshots`), `byroredux/src/cell_loader/stream_snapshot.rs:464–477,512–523,683–704` (`restore_actor_snapshot`, `restore_resident_actor_snapshots`), `byroredux/src/cell_loader/exterior/persistent.rs:181–191,263–272,443–447,547–571` (`promote_persistent_actor_stubs`), `byroredux/src/cell_loader/references/synth_child.rs:64–73,112–128,146–161`, `crates/scripting/src/condition/eval.rs:222–242`

### Evidence
`audit_probe_unloaded_identity_must_not_consume_saved_actor_progress` — The probe round-tripped the store through the save codec and restored its resources. With a stub as the sole match the drain reported applied=1, `stub_traveled`=true, parked=0. After replacing the stub and calling the normal restore, the body lacked Traveled. A second test, `audit_probe_persistent_promotion`, used the WastelandNV fixture at tile (20, −3), outside a radius-three window. It called `ensure_persistent_actor_stubs`, the resident drain, `promote_persistent_actor_stubs` and both restoration paths for the replacement body. The same row was consumed and the replacement again lacked Traveled. The startup order for a particular vanilla save was not measured.

### Impact
An actor can repeat a completed journey after load. Other completion fields share the same destructive read. Only Traveled was asserted here.

### Suggested Fix
Resolve resident rows only to physical bodies. Leave rows parked while the only match is a stub and use the same rule when reconstructing unloaded rows. Test actual promotion after a save round-trip, including the ledger override.

### Related
#7857, #6076, #6074. The spawn path checks for a physical actor before consuming progress. The resident load path lacks that distinction.

## Audit source
AI-2026-12-31-D5-01 · 5 (save/load and streaming) · `docs/audits/AUDIT_AI_2026-12-31.md` at `c8e3042f9` (audited code). The named probes ran in a disposable checkout. They are synthetic fixtures outside the repository test suite.

## Completeness Checks
- [ ] **SIBLING** — Check both resident restore and unresolved parking, including ledger precedence.
- [ ] **LOCK_ORDER** — Preserve TypeId-sorted acquisition if lock scopes change.
- [ ] **TESTS** — Add a regression test for the trigger and expected outcome above.
