# #7834 — FO3-D5-002: Scripts cannot see a sleep the player starts, so `IsPCSleeping` and `GetPCSleepHours` stay 0

Labels: medium, scripting, legacy-compat, game:fo3, game:fnv, game:oblivion, bug

**Source**: `docs/audits/AUDIT_FO3_2026-12-07.md` · audited at `325a9f05f` · filed against `656a3d804`
**Check at filing**: The files named under Location are unchanged since the audit; the finding was not re-derived at filing.

- **Severity**: MEDIUM
- **Dimension**: 5; mechanism `/audit-scripting`
- **Location**: `crates/scripting/src/obscript_more/state.rs:257` (`is_pc_sleeping`), `crates/scripting/src/obscript_more/tail.rs:740` (`get_pc_sleep_hours`), `byroredux/src/oblivion_rest.rs:139-171`
- **Description**: Both getters read only `PendingSleep`, the queue that the script command `SetPCSleepHours` (and jail) fills. The rest menu keeps its own `RestSession`, and `step_request` applies the hours in one step without ever writing `PendingSleep`.
- **Evidence**: FO3's `PlayerBedSCRIPT` sets a flag in `OnActivate`, waits for `IsPCSleeping == 1` in `begin menumode`, and only then casts `WellRestedSpell`. Its bases include `HD01BedHeart`, `HD01PlayerBed02`, `HD02PlayerBed02` and `HotelBedQueenLeft` (11 placed references in `Fallout3.esm`). `MS10QuestScript` (Oasis) reads `GetPCSleepHours > 0` to cancel a rest during the Blasphemy sequence, and `DLC03CreatorQuestScript` (Broken Steel, Deep Sleep) reads `IsPCSleeping`.
- **Impact**: The Well Rested XP bonus is never granted from any player bed, the Oasis rest guard never fires, and Deep Sleep has no effect. Mod scripts that watch for sleep see nothing.
- **Related**: FO3-D5-001. `bed_use_system` also ignores `default_activation_blocked`, unlike the door, container and dialogue consumers; no vanilla FO3 bed script withholds `Activate`, so this matters only for mods.
- **Suggested Fix**: Publish the pending hours and a sleeping flag from the rest session into the state those two getters read, for long enough that the `MenuMode` blocks run before the hours are applied, and let `SetPCSleepHours 0` / `WakeUpPC` cancel it.

## Completeness Checks
- [ ] **SIBLING**: Same pattern checked in related files
- [ ] **LOCK_ORDER**: If a RwLock scope changes, TypeId-sorted acquisition is preserved
- [ ] **TESTS**: A regression test (or the repaired gate) pins this specific fix

## Related findings from this suite
- FO3-D5-001: #7833
