**HEAD**: 286d4574f · **Baseline**: AUDIT_SAVE_2026-12-07.md (325a9f05f) · **Audited**: Dims 1–5, delta-first · **Unchanged since baseline (skimmed)**: none

# Save and load audit — 2026-12-30

## Executive Summary

**8 new findings, 0 critical, 4 high, 3 medium, 1 low.** The most consequential failure is D5-01. A load can free an item in the saved pool while replacing a freshly spawned actor's inventory, then write the spawn's condition over the parked item. D2-01 can strand a placement's saved state after an ordinary plugin reorder. D1-01 and D4-01 affect disabled and seated actors on different sides of the streaming boundary. The original slot remains available in all four cases. Saving the resulting world can preserve the damage.

Reviewed the 618-commit interval by path. The five history scans returned 32, 15, 9, 8 and 38 entries respectively, with overlap. D3 activity was in the format ledger and integration tests. D4 included comment and fixture changes in the validator. The new resource paths warranted checking both existing mechanisms. All findings below are source traces. The executed guards exercise neighboring cases. No combined failure was reproduced in a running engine.

| Design claim in `crates/save/src/lib.rs:1–35` and `crates/save/src/snapshot.rs:1–20` | Verdict | Evidence and boundary |
|---|---|---|
| Full snapshot without a baseline delta log | CODE-CONFIRMED | `crates/save/src/driver.rs:34–55` captures the registered state. Empty additive columns and absent resources can be omitted. Empty replacing columns carry meaning. Extension state travels separately. |
| Size depends only on loaded entities and cannot grow with play length | DRIFTED | The symbol dump, parked state, evicted actors and leveled picks can grow with exploration at constant residency. A snapshot also preserves any inconsistencies already present at capture. |
| Registry closures, entity cursor, symbol order and JSON columns | CODE-CONFIRMED | `crates/save/src/registry.rs:179–223,335–346,439–489` and `crates/save/src/driver.rs:77–136`. Full restore preflights types and bounds before clearing, then restores the allocator and symbols ahead of insertion. |
| Binary framing and integrity check before JSON | CODE-CONFIRMED | `crates/save/src/snapshot.rs:819–888` writes a 32-byte little-endian header. Decode checks magic, major, schema, declared length and payload CRC32. Minor is advisory. CRC covers only the declared payload. Nested maps need not produce identical bytes. |
| Staged replacement and rotating slots | CODE-CONFIRMED | `crates/save/src/disk.rs:42–103,132–165,199–217` uses the shared atomic writer. Directory sync depends on opening the directory. No power-loss simulation. |
| Pre-write referential checks and shared-world capture | CODE-CONFIRMED | `byroredux/src/save_io/commands.rs:224–416` gates the write and checks encoded bytes. These checks have a scope limit illustrated by D4-01. |
| Off-frame load with exclusive world access | CODE-CONFIRMED | `byroredux/src/app_step.rs:835–900` drains behind the transition and presentation checks. |
| The binary clears and repopulates saved entity IDs | DRIFTED | `restore_world` does this for full restores. The live drain tears down the session's cell, reloads current plugins, restores resources and overlays selected rows by identity. It retains the player rig. |

## Data-Loss Class Matrix

IDs below use the prefix `SAVE-2026-12-30-`.

| Class | High | Medium | Low | Total |
|---|---|---|---|---:|
| silent-drop | D1-01 | D5-02 | — | 2 |
| corruption-on-load | D5-01 | — | — | 1 |
| irrecoverable-write | — | — | — | 0 |
| reference-break | D2-01, D4-01 | D5-04 | — | 3 |
| none | — | D5-03 | D1-02 | 2 |

## Completeness Ledger

Compared the live registry's guard-pinned catalog with `byroredux/src/save_io/registry.rs:56–169` and the classifications in `byroredux/src/save_io/registry_completeness_tests.rs:383–1165,1378–1579`. **52 components, 79 resources, 40 overlay columns, 678 distinct allowlisted names.** No overlay entry lacked a registration. No saved name overlapped the allowlist. Counts and set differences are in `/tmp/audit/save/partition.txt`.

| Capture and replay | Count | Columns |
|---|---:|---|
| SAVED+OVERLAID, reference or script parking | 18 | Inventory, EquipmentSlots, EquippedWeapon, ActorValues, SpellList, Perks, ActorControlState, Bleedout, ScriptPackage, Dead, DismemberRecord, ActiveMagicEffects, WeaponDrawn, IgnoreCrime, TwoStateActivator, ScriptVariables, ScriptTimer, RumbleOnActivate |
| SAVED+OVERLAID, stream snapshot | 5 | Transform, TravelState, Traveled, Escorted, ForceGreetDirective |
| SAVED+OVERLAID, explicit parking exceptions | 17 | WanderState, LightSource, LightFlicker, CharacterLevel, LevelUpPoints, ReadiedSpell, EquippedAmmo, SkillUseLevel, FactionReputation, CharacterIdentity, TimedRestorations, ActorVitals, GuardState, PatrolState, CharacterController, Sneaking, SpeakingLine |
| Structural or identity | 4 | Children, Parent, Name, FormIdComponent. Reload rebuilds the first three and uses the last for remapping. |
| SAVED-only components | 8 | AnimationPlayer, AnimationStack, FollowState, EscortState, Seated, ActorCinematicState, HorseTetherState, Material. The first seven carry runtime references or handles. Live loading retains freshly imported materials. |
| Registered resources | 79 | Present columns restore through their own loaders. Seven are also read before reload. `SessionProfile` keeps the running profile. |

Three resource additions and no new component since the baseline. `LeveledActorPicks` participates in both resource passes, `StreamStateSnapshots` only in the later pass, and the scripting delegate registers `ResearchState` with contributions and completed projects. Checked the continued registrations of controller, material, rumble, fragment queue, cinematic state, vitals and equipped ammo. For replacing columns, an empty saved list removes matched live rows. An omitted additive list leaves them alone. Neither behavior identifies a parked inventory that has already supplanted a spawn.

Spot checks covered player-only progression and controller state, rederived AI and lights, `PickedUp` versus durable tombstones, `GeneratedActor`, `PendingDeathItem`, `CastPackageStarted`, notifications, cinematic readoption and the held torch. The torch reset restarts a burn clock that can consume an item. This is the explicit choice in `docs/prd/hand-equipment.md` rev 21. The parking guard classifies fields, but it cannot establish that a reconstruction retains their meaning.

## Findings

### SAVE-2026-12-30-D5-01: Restoring parked inventory can free another saved item and overwrite the parked item
- **Severity**: HIGH
- **Dimension**: Live Load-Apply
- **Data-Loss Class**: corruption-on-load
- **Location**: `byroredux/src/save_io/live_load.rs:841–869,967–972,1338–1406`, `byroredux/src/cell_loader/reference_state.rs:708–743,1146–1160`, `byroredux/src/cell_loader/unload.rs:955–979`
- **Status**: NEW
- **Description**: A freshly spawned actor has item IDs in the live pool. Capture copies the payload by entity and stack index and leaves those IDs attached. After wholesale resource restore, `restore_resident` replaces a full parked inventory and releases the old IDs into the saved pool. Later, `reinstate_spawned_item_instances` excludes only remapped rows in the component column. A parked inventory came through a resource and escapes that exclusion.
- **Evidence**: A missing Fallout destination can reload the current location (`byroredux/src/save_io/live_load.rs:1888–1933`) where the save has a previously evicted NPC. Spawn materializes damaged gear via `byroredux/src/npc_spawn/resumable/runtime.rs:1117–1122` and `byroredux/src/inventory/mod.rs:33–49`. Consider a fresh NPC stack 0 using live ID 1, saved ID 1 belonging to the player, and a parked NPC stack 0 with its own payload. Release removes the player's payload. The parked allocation can immediately reuse ID 1 (`crates/core/src/ecs/resources/mod.rs:184–214`). The player overlay still points there. Reinstatement then assigns the spawn's payload to NPC stack 0 even if the restored stack names a different item.
- **Impact**: A player item can acquire someone else's state or lose its instance. Even with disjoint IDs the later index write can replace a parked item's condition. Valid IDs alone can hide the damage from the next validation.
- **Confidence**: High in both ordering defects. The slot example is a hand trace. Actual slot collision depends on the two pools and the destination.
- **Related**: #4135 protects teardown of the outgoing cell. #7817 covers an actor with no saved inventory in `byroredux/src/save_io/live_load.rs:1682–1724`. That fixture has no parked replacement.
- **Suggested Fix**: Detach stale spawn IDs before the swap. Rebind surviving spawn items in the installed pool before parked replacement, respecting direct overlays and additions. Test colliding IDs and a changed parked stack order with a player item in the saved pool.

### SAVE-2026-12-30-D2-01: A plugin slot change strands saved placement and parked reference keys
- **Severity**: HIGH
- **Dimension**: Format & Schema Discipline
- **Data-Loss Class**: reference-break
- **Location**: `byroredux/src/cell_loader/references/synth_child.rs:17–22,64–71,929–935`, `crates/save/src/registry.rs:439–460`, `crates/save/src/driver.rs:262–303,327–338`, `byroredux/src/cell_loader/reference_state.rs:278–335,698–705`
- **Status**: NEW
- **Description**: The loader chooses the right plugin name but stores the full load-order number inside `LocalFormId`. The form column and outer keys of parked reference and script rows serialize that runtime pair directly. The live remap compares both fields for equality.
- **Evidence**: `crates/core/src/form_id.rs:153–165,248–255` derives ordinary pair serialization and documents the runtime global value. For object 0x800 moving from regular slot 01 to 02, the same plugin now has local field 0x02000800 against saved 0x01000800. The resolver's passing control in `byroredux/src/cell_loader/load_order.rs:1671–1694` strips the slot. Neither direct pair copy uses that conversion. The installed plugin survives the removed-plugin filter, leaving an unresolved row. `byroredux/src/cell_loader/stream_snapshot.rs:752–753` even keys reconstructed progress by the old number alone.
- **Impact**: Moved placements miss saved inventory, death or script changes. Parked rows can remain unreachable. A different occupant of the old slot could receive stream progress. The remap warns about unresolved keys.
- **Confidence**: High for the pair mismatch. Reassignment to another actor is conditional. No live two-profile run.
- **Related**: #7951, #6676. `docs/engine/portable-save-reference-inventory.md:24,50,105` and `byroredux/src/save_io/stable_form_id_guard_tests.rs:201,606–612` accept the durable type name. The changed-slot weapon and spell test uses the fixed player identity (`byroredux/src/save_io/live_reload_tests.rs:52–78,122–155`). This occurs with a working translator and ordinary slots, independent of #7819, #7950 and ESM's regular slot 254 case.
- **Suggested Fix**: Normalize placement and parked outer keys to plugin-local identities on write. Recompose the destination runtime keys before matching or parking, preserve reserved identities, and version the change. Test a moved placement in both resident and parked states with the former slot occupied.

### SAVE-2026-12-30-D1-01: Rebuilding outer-ring rows loses disabled actors’ script changes or replaces their loadout
- **Severity**: HIGH
- **Dimension**: Snapshot Completeness
- **Data-Loss Class**: silent-drop
- **Location**: `byroredux/src/cell_loader/reference_state.rs:446–449,474–498,708–754,1203–1210,1275–1297,1328–1350`, `byroredux/src/save_io/live_load.rs:934–954`
- **Status**: NEW
- **Description**: Save while a still-disabled actor is resident at `radius_load + 1` with script-written values or items. Reload initially builds only the inner radius. The reconstruction of unresolved rows cannot tell that these were additions to an unbuilt actor.
- **Evidence**: `byroredux/src/cell_loader/references/mod.rs:809–826` and `byroredux/src/cell_loader/enabled.rs:91–101` create the identity with `PlacementContentWithheld`. Scripts can create rows in `crates/scripting/src/fragment/effects/actor_values.rs:84–93` and `crates/scripting/src/fragment/effects/inventory.rs:502–518`. Ordinary eviction sets `additions_only` and keeps scripted values alone. Ring reconstruction decodes the values but skips the actor if there is no inventory, other qualifying state or prior row. If items are present it forces `additions_only: false`. Restore then replaces inventory and values and can remove the authored weapon when the actor is built.
- **Impact**: The script's value can disappear. An added key can displace the actor's authored sword and armor, leaving equipment indices referring to missing stacks.
- **Confidence**: High for both branches. Loadout replacement requires the parked row to meet a built actor, for example after enabling it while away. No live streaming reproduction.
- **Related**: #7824 fixed ordinary eviction and enabling. #5054 added ring reconstruction. The controls in `byroredux/src/cell_loader/reference_state.rs:3285–3360` show the different merge results and round-trip a flag that is already present.
- **Suggested Fix**: Persist which resident references still withheld their content at capture. Share the keep and merge decisions between eviction and ring reconstruction. Test values alone and an added item through save, ring parking, enable and respawn.

### SAVE-2026-12-30-D4-01: A saved evicted actor can restore a clip handle from another session
- **Severity**: HIGH
- **Dimension**: Save-Side Gates
- **Data-Loss Class**: reference-break
- **Location**: `byroredux/src/cell_loader/stream_snapshot.rs:87–88,134–143,187–208,414–418,638–667`, `crates/core/src/ecs/components/sandbox.rs:107–116`, `crates/save/src/validate.rs:395–411,453–474`
- **Status**: NEW
- **Description**: v162 serializes the pre-seat animation of an evicted actor alongside the furniture identity. Its numeric clip index belongs to the old registry. The save gate checks resident players and seats, with an exception for the inserted-player sentinel. It cannot check the evicted row in the binary's resource.
- **Evidence**: `byroredux/src/boot/world.rs:225` creates the registry. `crates/core/src/animation/registry.rs:78–94` assigns the next vector index. On a fresh run with a different clip order, the furniture and current sit clip can resolve correctly. `byroredux/src/systems/sandbox.rs:318–338` captures a fresh unseat target, then the stream restore overwrites it with the old one. `byroredux/src/npc_spawn/ai_package.rs:924–936` copies the non-sentinel index to the animation player on unseating.
- **Impact**: An out-of-range index can block subsequent saves while the actor is resident. An occupied index can select an unrelated animation and pass a bounds check.
- **Confidence**: High for the cross-session transfer. The visible consequence depends on rebuilding the seat and the new registry contents.
- **Related**: #3791 covers live seats. #7857 added the saved resource. The same-session fixture at `byroredux/src/cell_loader/stream_snapshot.rs:1099–1108,1148,1187` exercises reservation and carryover with the same clip ID.
- **Suggested Fix**: Keep the pre-seat handle for in-memory eviction only. On disk load retain the respawn's fresh unseat target or resolve a durable clip identity. Update the wire baseline as needed and test a second registry with different contents at the old index.

### SAVE-2026-12-30-D5-02: The second restore erases new leveled actor picks made during reload
- **Severity**: MEDIUM
- **Dimension**: Live Load-Apply
- **Data-Loss Class**: silent-drop
- **Location**: `byroredux/src/save_io/live_load.rs:49–56,783–800,841–856,961–964`, `byroredux/src/cell_loader/leveled_actor.rs:95–142,164–170,192–207`, `crates/save/src/driver.rs:206–215`
- **Status**: NEW
- **Description**: Load a save containing a picks ledger into a profile that adds a leveled placement to the destination. A missing key makes the reload generate an actor and record it in the preinstalled ledger. The second restore overwrites that ledger with its original saved contents.
- **Evidence**: `byroredux/src/cell_loader/references/mod.rs:674` enters the spawn path. The generator reads the live player level (`byroredux/src/npc_spawn/stamps.rs:100–104`) and global chance before player overlay and saved global restore. On an enabled Oblivion roll above one, it also appends companions to `CreatedReferences`. Both resources are ordinary registrations (`byroredux/src/save_io/registry.rs:414` and `crates/scripting/src/created_references.rs:452–454`). `crates/save/src/registry.rs:335–341` replaces each when its saved column exists. The later global seeding does not merge these additions.
- **Impact**: The first actor can reflect the outgoing level. A later visit can roll again under changed inputs, and the new companion records can be lost before realization. Existing saved picks still take the remembered branch. This affects newly generated state during reload.
- **Confidence**: High in the overwrite given the stated columns. Medium in the gameplay effect because a deterministic reroll can agree. The installed New Vegas test demonstrated level 30 selection in isolation.
- **Related**: #7811, #7935, #8108. #7856 handles a similar ordering issue for globals.
- **Suggested Fix**: Evaluate missing picks with the incoming level and globals. Stage newly generated picks and companion requests and commit them against the restored ledgers on success. Test a new placement, a remembered placement and a refused reload.

### SAVE-2026-12-30-D5-04: Removing a plugin weapon leaves a living NPC’s damage cache equipped
- **Severity**: MEDIUM
- **Dimension**: Live Load-Apply
- **Data-Loss Class**: reference-break
- **Location**: `byroredux/src/save_io/live_load.rs:967–972,1151–1174,1429–1460`, `crates/core/src/ecs/components/inventory.rs:195–201,403–421`, `crates/save/src/validate.rs:245–266`
- **Status**: NEW
- **Description**: A living resident NPC from a retained plugin can have a weapon from a removed plugin. Its stack and `EquippedWeapon` both read back with base form zero. The live sweep empties the stack, frees its instance and releases equipment indices. The separate weapon component still holds its damage.
- **Evidence**: The player gets a weapon re-derivation. The empty-inventory cleanup in `byroredux/src/combat/death.rs:169–193` applies to corpses. The retained index remains in bounds and the two zero bases compare equal. `byroredux/src/combat/common.rs:252–280` reads `weapon.damage` whenever the component is present, taking the armed branch.
- **Impact**: A surviving NPC can deal damage from a removed item until its equipment is rebuilt. The integrity check can accept that inconsistent state.
- **Confidence**: High for the stale component after the drain. Combat consequences require reaching this damage path before another equipment update.
- **Related**: #7906 clears the corresponding parked weapon in `byroredux/src/cell_loader/reference_state.rs:230–257`. The live test in `byroredux/src/save_io/live_load.rs:1737–1770` omits the weapon component. #3488 covers the player.
- **Suggested Fix**: Clear a resident weapon when it names an emptied stack or an absent base. Test a living NPC with another surviving item and verify the resulting damage branch.

### SAVE-2026-12-30-D5-03: Repeated decode passes inflate missing-form counts and add unattributed duplicates
- **Severity**: MEDIUM
- **Dimension**: Live Load-Apply
- **Data-Loss Class**: none
- **Location**: `byroredux/src/save_io/live_load.rs:780–786,841–844,948–964,1465–1518`, `crates/core/src/stable_form_id.rs:38–70,108–117,165–189`, `byroredux/src/cell_loader/reference_state.rs:1166–1179,1195–1206`
- **Status**: NEW
- **Description**: Each translation pass starts with empty sets. Merging adds per-plugin counts and deduplicates listed references only when their source also matches. A pre-reload ledger decoded again during wholesale restore can therefore count one absent form twice.
- **Evidence**: With a nonempty unresolved ring and a parking store, `saved_column` reads the entire inventory without source attribution, including resident rows. The full overlay decodes it again with column and entity via `crates/save/src/registry.rs:72–84,193–198`. A single absent item can produce both “no save column” and “Inventory, entity …”. The passing merge test at `crates/core/src/stable_form_id_tests.rs:172–190` expects six counts from five distinct forms.
- **Impact**: The log overstates losses and spurious entries can consume the 50-detail limit. Counting does not remove additional items.
- **Confidence**: High for summed counts. Duplicate detail requires the extra unscoped read.
- **Related**: #7952. `crates/save/tests/round_trip.rs:927–960` exercises a single translation scope. The formatter test uses an already assembled report.
- **Suggested Fix**: Accumulate unique forms and attributed references across the load or produce the report from one canonical decode. Test one removed item with an unrelated ring row and a missing form read in both resource passes.

### SAVE-2026-12-30-D1-02: Reset reasons overlook package progress restored for evicted actors
- **Severity**: LOW
- **Dimension**: Snapshot Completeness
- **Data-Loss Class**: none
- **Location**: `byroredux/src/save_io/registry_completeness_tests.rs:585,637,657–659,1314`, `byroredux/src/cell_loader/stream_snapshot.rs:380–390,543–562,638–667,738–750`
- **Status**: NEW
- **Description**: The allowlist says greetings and Find runs restart on load and seated actors have to walk back. The reset exception also assumes the actor returns without Find progress. v162 gives previously evicted actors a second path.
- **Evidence**: The stream resource carries greeting completion and Find progress, and can reconstruct a seat when the furniture, marker and clip resolve. The separate ring constructor sets the greeting flag false and omits Find and seat data. Direct component registration is unchanged.
- **Impact**: A maintainer reading the guard gets an incorrect account of which progress may survive. This finding concerns the documented reasons only.
- **Confidence**: High. The eviction, resident restoration and ring controls passed and exercise the distinct paths.
- **Related**: #7857, #7693, #7708, #5458.
- **Suggested Fix**: Qualify the reasons by residency at capture and the saved stream path. Retain the guard against claiming a direct live `Seated` overlay.

## Guards Verified

Used the repository graph to locate symbols, callers and implementations. Checked exact source, registration strings, historical patches and test bodies where generic dispatch, generated wiring or field values mattered. Ran the following with the pinned 1.100.0 toolchain and the shared repository target. Rows overlap.

| Execution | Result | Retained evidence under `/tmp/audit/save/` |
|---|---|---|
| `cargo test -p byroredux-save` | 42 unit and 16 integration passed | `crate.log` |
| `cargo test -p byroredux --bin byroredux save_io` | 150 passed, 4 ignored by default | `save_io.log` |
| All four ignored save cases under the suite data lock | 4 passed, FO3 water, FNV timed restoratives, Skyrim SE potion, and stimpaks in normal and hardcore modes | `real.log` |
| Serde guards and disk/container subsets | 16 and 20 passed. Cargo rejected two positional filters in the first disk invocation. Reran with `cargo test -p byroredux-save -- disk:: snapshot::` | `serde.log`, `disk_first.log`, `disk.log` |
| App, scheduler, profile, shared writer, extension, purge, load-order, parking, actor and stream filters | 197 passed, 15 ignored, 1 sandbox bind failure. The isolated console activation order case passed with loopback access. The ignored FNV Legionary test passed under the data lock, selecting entry level 30. 14 other ignored cases remained outside the reruns. | `cross.log`, `loopback.log`, `real-leveled.log` |
| Seat, disable, death, torch and package controls, plus extension and notification checks | 29 and 7 passed | `seat.log`, `guest-feedback.log` |
| Core with `--features inspect`, selected atomic file, hash, string and stable identity cases | 32 passed | `core.log` |

### D1 and D2 — registration, shape and identities

- The completeness scan discovers workspace roots and discards test-only items. It checks nonempty discoveries, exclusive classification and reason coverage. The source fixtures include qualified paths and declarations after test items. The delta safety, removal/reconciler, spawn stamp, parking coverage and load-reset wording guards ran. The parking check explicitly exempts `additions_only` from needing its own column (`byroredux/src/save_io/registry_completeness_tests.rs:1411–1421`). This explains how D1-01 passes.
- `FORMAT_MAJOR` and the shape baseline are **166**, minor **0**. The ledger has 144 consecutive steps from 22 to 166. FNV-1a includes ordered keys, domain tags and replacement policy (`crates/save/src/registry.rs:509–526`). Registry fingerprint `0xb796_9451_cd52_2853` and shape `0xac29_45b8_59cf_bdb0` matched. The default, shape, v23 alias, attribute-order, nested payload, catalog and codec guards passed. `byroredux/src/save_io/serde_default_guard_tests.rs:498–526` compares recognized call counts, named codecs and nonempty wire modules. Validation deserializes ordinary types, codec wire types and form pairs. It cannot establish world-dependent conversion success.
- The eight steps cover picks, skill semantics, additions, stream snapshots, research, taken quest objects, known topics and VM/override identities. Checked the three extra fingerprint updates. `5196e49da` adds no saved field and `9a7ac251e` adds enum variants while keeping prior rows readable. **Historical gap** — `c1422be1a` added required `Material.no_specular` (`crates/core/src/ecs/components/material.rs:133`) while remaining at v164. Earlier v164 material rows lack that field. `750320862` and `e589801ef` subsequently advanced the major. HEAD rejects both v164 variants at the header, so this is a closed compatibility window. See `/tmp/audit/save/versions.txt` and `/tmp/audit/save/ledger.txt`.
- Shifted-slot adapters, missing forms, sentinels, script variables, ledgers and the field catalog all ran. D2-01 is a value construction problem outside the type-based check. Extension state has its own version range 2–5 (`crates/sdk/src/component.rs:14–18`). Checked capture, preflight, rebind, retained rows, storage and outgoing queue reset in `byroredux/src/extensions/persist.rs:7–103,202–316,391–470`. Unsupported version and schema mismatch both have passing refusal cases.

### D3 — container and disk

No new finding. Bad magic, truncation, major and schema mismatch, payload CRC, stale staging cleanup, failed temp creation, failed rename, slot parsing, resume and mtime ties all have exercised controls. `crates/core/src/atomic_file.rs:58–73,291–313` writes all bytes, flushes, syncs, rereads and byte-compares before rename. Failures through rename attempt staged-file cleanup. The clobber guard's negative fixtures, production rename scan and profile writer tests passed. Save slots use a PID and sequence in a sibling stage. Startup reclaims matching stale regular files after ten minutes. Higher slot wins a recency tie. `BYROREDUX_SAVE_DIR` and cursor advance on successful quicksave are covered. JsonUtil files commit separately after the slot.

### D4 — save-side refusals

`crates/save/src/validate.rs:71–80` checks hierarchy, equipment, saved entity references, animation, inventory instances and material finiteness. `byroredux/src/save_io/commands.rs:24–156,328–406` adds form, cinematic and actor-value checks including parked identities, releases the save state guard, captures translated state and extensions, then decodes and type-checks the encoded bytes before writing. Exercised dangling IDs, stale live clips, bad inventory references, missing pool, non-finite required fields and an unowned actor-value key. Entity bounds alone do not prove liveness. Required-float tests say little about optional fields.

Checked VATS, transition, missing context, character creation and pending-move gates. Console saves refuse outstanding moves. Queued actions defer for up to three ticks. Tests cover FIFO, cursor on refusal, last-writer supersession, quit waiting, corrupt and undecodable newest-slot fallback. Typed refusal precedes queueing. Extension preflight is later in the drain.

### D5 — live application and frame order

- `byroredux/src/app_events.rs:946–956` captures the pose after the scheduler, drains player actions and then services loads. Transition flag order, loading cover and invalidation of the created, relocated and enabled step keys were checked in `byroredux/src/app_step.rs:835–900`. `byroredux/src/app_frame.rs:311,934–936` drains the bounded eight-message feedback queue. The order and single-consumption test passed.
- `byroredux/src/save_io/live_load.rs:688–869` preflights types and extensions, then captures and translates the enable, lock, script, faction, motion, relocation and leveled-pick ledgers. The live item pool stays through teardown. Checked rollback of these ledgers, both parked stores and day blocks on refusal, session plugin selection, location fallback, cache invalidation, cinematic purge, player protection and the cell resource release path. The full-radius check stops overlay if the worker disconnects with cells pending (`byroredux/src/save_io/live_load.rs:392–423`). Once teardown has happened the original world cannot generally be rolled back.
- Traced outgoing story, package, unload, reset and request cleanup, held torch, MCM, JsonUtil and guest resets. Checked context and day-block reassertion, missing globals, resident restore, continuation dropping, remap, script pre-seat, alias refresh, early pose, reselection, pruning, unresolved partition, parking and full overlay. The order pin and separate fixture tests do not combine D5-01 or D5-02.
- `byroredux/src/save_io/live_load.rs:961–1048,1151–1185` handles missing stacks, actor, gear, perk, faction and watch reconciliation, diagnostic validation, profile comparison, music, body sync, final pose and completion. The failure arm for the full overlay reconciles dead actors and returns before final pose. `byroredux/src/save_io/player.rs:186–240` guards position and angles and follows the live mode. The character placement path updates both transforms, momentum, fall tracking and the kinematic body. Checked failure-only HUD notification and log-only profile differences.

## Deduplication and limits

Compared prior reports, the suite's 208 open issues, targeted closed-issue searches and the shared ID list. No matching pre-2026-06-07 report surfaced for these findings. The Dec 7 cases have working controls for startup translation (#7819 and #7950), missing globals (#7856), evicted package progress (#7857) and parked missing stacks (#7906). #8114's aborted-load store protection also passed. #6676 tracks compatibility broadly. The eight entries above describe distinct paths. No issues were created.

The tests exercise disk saves, typed refusal, resource restoration, remapping and overlays. The real-master fixtures at `byroredux/src/save_io/consumable_tests.rs:211–240,462–488,561–620` drain the snapshot into test worlds without a cell reload. The shifted-slot helper in `byroredux/src/save_io/live_reload_tests.rs:63–78` has the same limit. No GPU session, full gameplay round trip, cross-process clip reorder, power cut or directory-sync fault was exercised. Source guards were checked against their anchors, assertions and available negative fixtures without modifying production code. Handwritten serializers were sampled. No exhaustive serializer or platform matrix was run.

Dimension notes and logs remain in `/tmp/audit/save/`. Optional later publication command (not run) is `/audit-publish docs/audits/AUDIT_SAVE_2026-12-30.md`.
