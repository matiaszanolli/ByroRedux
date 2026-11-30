# #7589: Oblivion: confiscated goods that miss the jail chest are never delivered again

**Labels**: bug,low,gameplay,scripting,inventory,save-load,game:oblivion
**URL**: https://github.com/matiaszanolli/ByroRedux/issues/7589

**Severity**: LOW
**Location**: `crates/scripting/src/jail.rs` (`confiscate_stolen_goods`, `PendingEvidenceDeposits`), `byroredux/src/crime.rs` (`evidence_deposit_system`), `byroredux/src/save_io/live_load.rs` (`discard_outgoing_session_requests`)

## Description
On the Oblivion path (`PayFine`, `GoToJail`), `confiscate_stolen_goods` removes the goods from the player at once and queues an `EvidenceDeposit` for `evidence_deposit_system` to move into the jail's chest later. The saved `ObScriptLedger` evidence records what was taken, and only the delivery system changes it again, through `release_evidence`. Nothing reads `evidence()` outside tests, so a deposit that does not arrive is never retried.

Ways it can fail to arrive:

1. **Save and reload before delivery.** The queue is `NOT_SAVED_BY_DESIGN` and a load clears it. The delivery system is registered in the interaction and crime group, before the quest and script groups in `Stage::Update`, so a deposit queued by one of their scripts waits for the next frame. Player save requests run after the scheduler in the same frame (`app_events.rs`: `scheduler.run`, then `step_player_save_actions`). A save taken then has the goods in neither the player's inventory nor the chest, only counted in the evidence. The window is one frame.
2. **Unreachable chest.** When `deposit_into_reference` returns `false`, the system logs a warning and drops the deposit. How often this can happen with an installed load order has not been checked.
3. **Jail with no usable chest.** With `evidence_chest: None` (no `StolenGoods` chest, or one that authors contents), the goods are removed and nothing is queued. The module docs say the goods stay in the evidence, but nothing returns them from there. `docs/engine/charal-oblivion-ruleset.md` says all 14 jails in `Oblivion.esm` have a usable chest, so this concerns mod jails.

Two comments also disagree about timing: `PendingEvidenceDeposits` says the queue is "drained within the frame that queued them", while its `NOT_SAVED_BY_DESIGN` entry in `registry_completeness_tests.rs` says it is drained on the next frame and straddles the boundary a save drains on.

## Impact
The confiscated goods are lost to the player: they cannot be fetched back from the chest. The evidence keeps only item counts, so it could not restore an item's improvement quality or condition either.

## Suggested Fix
Skyrim's path had the same shape and was changed in #6573: `deposit_inventory` deposits synchronously through `EvidenceChestDeposit` and removes goods only once the chest has taken them. Doing the same here would remove the queue and cover cases 1 and 2. Whether the ObScript callers can deposit synchronously under the locks they hold has not been checked. Case 3 needs a decision on what happens to goods when a jail has no chest to hold them. Correct whichever timing comment is wrong.

_Found while fixing #7561. Confirmed by reading the code at `12831ea37`; none of the three cases has been reproduced by a test or in a running engine._

## Completeness Checks
- [ ] **TESTS**: a regression test shows confiscated goods are never in neither place, including across a save and load
- [ ] **SIBLING**: other queues that hold removed items across a frame are checked
