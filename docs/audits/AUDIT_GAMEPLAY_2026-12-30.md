# Gameplay Audit — 2026-12-30

**HEAD**: 286d4574f · **Baseline**: `docs/audits/AUDIT_GAMEPLAY_2026-12-07.md` (325a9f05f) · **Audited**: 1–6 · **Unchanged since baseline (skimmed)**: none

## Executive Summary

| CRITICAL | HIGH | MEDIUM | LOW | Total new |
|---:|---:|---:|---:|---:|
| 0 | 1 | 4 | 0 | 5 |

**Reloading changes the outcome of two repeatable actions.** In Skyrim SE's BleakFallsBarrow01, killing a revived draugr again after a restart doubled seven loot counts, including gold from 9 to 18. This lost first-grant flag meets the HIGH floor for dropped gameplay state. In New Vegas's GSProspectorSaloonInterior, an in-process load restored all carried ammunition but inherited the outgoing magazine count. Both comparisons used the engine and debugger.

The other three findings follow from source. A repair donor can remain equipped after consumption, terminal locks ignore a password acquired through `AddNote`, and a skill book can exceed the permanent cap after damage heals. The password census locates candidate records in Fallout 3 and New Vegas. It does not prove that a particular quest grants the note or reaches the lock.

## Invariant Matrix

| Invariant | Verdict | Evidence and boundary |
|---|---|---|
| Single damage path | Verified | Reviewed hit producers feed `HitEvent` and the damage pass consumes the supplied damage. Producer order, damage-floor and VATS playback guards passed. Scripted death and environmental death were checked separately. |
| Death reconciled once | Drifted | The seven production `Dead` writes reach immediate, queued or restore reconciliation (see `dim_4.md` for sites). The first-grant guard misses the living, revived case across reload (GP-D4). |
| Index stability | Drifted | The reviewed transfer and improvement paths preserve row positions. Repair leaves a slot and cached weapon referring to an emptied row (GP-D1). |
| Fail-closed consumables | Verified | Failed planning, invalid instances and unavailable items preserve health and counts. GP-D3 concerns the gain on an accepted book action. |
| Stage order | Verified | The built schedule passed activation, hit, provocation, quest, equipment, dialogue, VATS and feedback ordering guards. These do not establish complete access declarations. |
| State saved or re-derived | Drifted | The registry, parked delta, spawn and drain guards pass. GP-D4 loses spent eligibility and GP-D6 retains an outgoing counter. GP-D4 is counted once. |

## Scope and verification

I reviewed the six dimensions sequentially. The counts below use the skill's path lists, first from the baseline date, then from the recorded baseline commit to HEAD. Scopes overlap. I followed changed producers into consumers outside those lists where necessary. Source paths without a repository prefix are relative to `byroredux/src/`.

| Dimension | Date / commit counts | Checks and results |
|---|---:|---|
| 1. Inventory and equipment | 60 / 60 | Checked armor and hand isolation, equipment reconciliation, leveled spawn, crafting re-planning, batch quantity, quest-item reservation, research contributions and barter. Six installed-data tests passed, including Fallout 4 player initialization, Fallout 3 schematics, Skyrim crafting and the New Vegas recipe menu. |
| 2. Interaction and loot | 54 / 53 | The first selection passed 97 with 2 ignored. Both installed-data cases passed separately, including the corpse census and Oblivion voice decode. Checked all 39 reference-state cases, placement isolation, locks, scripted activation, known topics, door motion and playable-only transfers. |
| 3. Consumables | 15 / 15 | The initial selection passed 52 with 4 ignored. All 9 plugin cases and 8 selected data cases passed, including normal and Hardcore stimpaks, disk overlays, addiction data, blood packs and potions. Checked condition evaluation before mutation and restoration cleanup on death. |
| 4. Combat and death | 46 / 44 | Reviewed immediate, Late and restored deaths, the four combat registration calls at `boot/schedule/update/combat.rs:14-19`, one threshold definition and VATS damage. All four named guards passed. Five data cases covered mines, VATS menus, Concentrated Fire, fatal cameras and draugr sound. |
| 5. Feedback and flow | 21 / 21 | The first selection passed 53. Checked bounded feedback, restricted loading screens, spawn clearance, full level-up draft validation and sleep interruption. Nine installed HUD, rest and level-up cases passed. No new finding. |
| 6. State and order | 47 / 46 | Checked saved and replacing columns, post-load drains, pickup markers, protection, encumbrance, locomotion, assault and crime state. Verified the five Update groups, feedback after walk animation and Late cleanup ordering. The specified scan for `rand::`, `Instant::now` and `SystemTime` found no matches in the listed gameplay producers. |

The prescribed gameplay baseline passed **848**, with **43 ignored**. I ran **30** distinct selected installed-data tests under the suite data lock. All passed. The schedule and save selection passed **120**, including 23 access-declaration guards. Its first run passed 119 and the sandbox denied a temporary loopback bind in the console activation test. Repeating the same selection with loopback available resolved that failure. These selections overlap and their totals are separate.

**Limits.** This is a delta review with targeted controls. I used the shared repository target and existing release binaries for the two headless comparisons under the exclusive suite GPU lock. Their exact build commit was not independently established. I did not run the full workspace, every smoke route, a live HUD or chargen playthrough, or the Starfield master. The clock scan cannot prove deterministic replay. After the graph transport closed during dimension 6, I used bounded source searches to finish the checks. Scratch, first steps, per-dimension logs, save fixtures and evidence remain in `/tmp/audit/gameplay/`.

## Findings

### GP-D4-2026-12-30-01: Loading a revived actor grants its death loot a second time on the next kill

- **Severity**: HIGH
- **Dimension**: 4, combat and death, with dimension 6 save coverage
- **Location**: `byroredux/src/npc_spawn/stamps.rs:246-249`, `byroredux/src/combat/death.rs:85-99,148-161,177-179,356-372`, `byroredux/src/save_io/registry_completeness_tests.rs:1021`, `byroredux/src/save_io/live_load.rs:962-990,1151-1153`
- **Status**: NEW
- **Trigger**: Skyrim SE, BleakFallsBarrow01, REFR `000383F7`. Kill the draugr, leave the loot on it, use `actor.revive`, save while it is alive and restart with that save. Kill it again.
- **Description**: Reload loses the fact that the actor already received its first death item. The restored inventory still has the loot. A new `PendingDeathItem` from the spawn survives as well, so the next death adds the loot again.
- **Evidence**: The first death takes the marker, and `systems/revive.rs:38-54` revives without replacing it. A new spawn stamps the marker from the Use Traits record's INAM. The save allowlist treats it as reconstructible. The post-load sweep clears it only on actors with `Dead`. The cell restore likewise clears it inside `if state.dead` (`cell_loader/reference_state.rs:790-809`). The passing guard at `combat/tests.rs:733-757` covers a second reconciliation and an already-dead rebuild. Neither case rebuilds a living, previously killed actor.
- **Impact**: A save silently loses a gameplay flag. On the next kill, loot depends on whether the player reloaded. This affects revived actors with a death item and can duplicate items even when the original grant remains intact.
- **Confidence**: Confirmed live for the restart path. Cell eviction alone is a source inference.
- **Related**: #7809 implemented the first grant. Its original missing-loot defect remains fixed.
- **Suggested Fix**: Preserve the spent grant by placement across saves and eviction. Apply it when stamping a living actor even if the original loot has been removed. Extend the guard with a revived save, including a looted variant.

#### Live comparison

The installed master links `000383F7` to NPC `000E9895`. Its template chain also names `DeathItemDraugr` (`0003AD7F`). I used the P2 fixture's player setup, raised player Health to 100000 and set target Health to 1 before each normal bound melee attack. I verified the reference with `mesh.info` and death with `GetDead`. After revival, `GetDead` was 0 when saving slot 9. Both second kills started with identical inventories.

| Observed inventory | Gold (`0000000F`) | Each of six other grant forms | Original three rows |
|---|---:|---:|---|
| Before first kill | 0 | 0 | 1 each |
| First kill, then revival | 9 | 1 | 1 each |
| Second kill in place, entity 14775 | 9 | 1 | 1 each |
| Restart with `--load 9`, before attack, entity 35207 | 9 | 1 | 1 each |
| Second kill after restart, entity 35207 | 18 | 2 | 1 each |

The six forms were `00034CDD`, `000878BB`, `00063B45`, `0005ACE5`, `0002E4E3` and `00065A6A`. Raw inspections and the isolated save are in `/tmp/audit/gameplay/live/`. The comparison is in `/tmp/audit/gameplay/inventory_trace.log`.

### GP-D6-2026-12-30-01: Loading a save with the same pistol keeps the outgoing magazine count

- **Severity**: MEDIUM
- **Dimension**: 6, gameplay state on in-process load
- **Location**: `byroredux/src/combat/common.rs:57-72`, `byroredux/src/combat/weapon_handling.rs:130-176,191-244`, `byroredux/src/save_io/registry_completeness_tests.rs:976`, `byroredux/src/save_io/live_load.rs:507-651,1122-1164`
- **Status**: NEW
- **Trigger**: New Vegas, GSProspectorSaloonInterior. Equip the 12-round 10mm pistol (`0000434F`) with 30 rounds (`00004241`). Wait for the equip delay, save, fire 11 shots, then load that save in process with the same gun still equipped.
- **Description**: The inventory returns to 30 rounds, but the pistol behaves as if it still has one round in its magazine. After one shot the player must wait for a reload.
- **Evidence**: #8142 put `rounds_loaded` on `MeleeState`. The save allowlist classifies this component as session-local cooldown and blocking state. The process-lifetime player keeps it across `discard_replaced_session_state`. Rebuilding `EquippedWeapon` from the saved slots leaves the same form. Both `tick_weapon_handling` and `gun_fire_gate` skip the form-change initialization. The next shot decrements the old count to zero in `note_gun_shot`, starting a reload. The normal firing and switch test at `combat/weapon_handling.rs:501-545` passes without replacing the session.
- **Impact**: The previous session determines when firing is blocked. Waiting for the reload restores firing. The saved ammunition count is intact.
- **Confidence**: Confirmed live for a same-form in-process load. I did not test other weapons or a cold start for this case.
- **Related**: #8142 introduced the magazine counter in `82d2f72d1`. The save audit's evicted animation clip and missing-plugin NPC weapon findings involve different components.
- **Suggested Fix**: Reset the player's session-local weapon state when replacing a session and initialize from restored equipment and ammo. If partial magazines should persist, restore the saved count explicitly. Test two different outgoing counts against the same save.

#### Live comparison

In `/tmp/audit/gameplay/magazine3/`, `full.log` shows slot 7 and 30 rounds. The first two attacks left 28 (`control.log`). Eleven confirmed shots left 19 (`spent.log`). After `load 7`, `restored.log` shows 30 and the same pistol in slot 3 on player 2049. Two presses roughly 0.67 seconds apart left 29 with `outcome=reloading` (`result.log`). A later shot left 28 (`recovered.log`). The engine log `gun.err` records 11 shots before load, one after it and one after waiting. It records no attack rejected by the ordinary cooldown. Two preliminary runs lacked the required 11 shots and are excluded.

### GP-D1-2026-12-30-01: Field repair can leave a consumed donor weapon equipped and usable

- **Severity**: MEDIUM
- **Dimension**: 1, inventory and equipment
- **Location**: `byroredux/src/item_condition.rs:227-249,258-304,322-344`, `byroredux/src/inventory/mod.rs:243-252`, `byroredux/src/combat/input.rs:99-145`
- **Status**: NEW
- **Trigger**: New Vegas, any cell, no reload needed. With Jury Rigging, carry a damaged pistol A and one compatible pistol B of a different form. Equip B, have ammunition for B and run `inv.repair <A> <B>`.
- **Description**: Field repair accepts an equipped donor. Spending its last copy clears the instance but leaves both the hand slot and the cached weapon pointing at a zero-count row.
- **Evidence**: `commands/gameplay.rs:179-204` calls `field_repair_by_forms`, which selects by form and count. After repairing A, `consume_row_copy` decrements B and releases its pool entry. It never calls `inventory/loot.rs:196-219` (`update_transferred_equipment`). Both indices still agree, so `drop_stale_player_weapon` skips reconciliation. `fire_player_gun` reads the cached form. Its readiness and projectile paths check available ammunition and the record, with no positive weapon count check (`combat/weapon_handling.rs:191-228`, `systems/projectiles.rs:229-278`).
- **Impact**: B disappears from inventory but can still fire until equipment is reconciled. Selecting an unequipped donor avoids this. A spent worn armor donor likewise leaves its biped slot occupied.
- **Confidence**: High from source. The passing class-matched donor test at `item_condition.rs:684-712` checks counts and repair gain with an unequipped donor. The equipped case was not run.
- **Related**: #8147, #8157 and #8161 concern repair support and stack isolation. The save audit's missing-plugin NPC case has a different trigger.
- **Suggested Fix**: Pass the exact donor index, form and remaining count through the existing equipment release helper after the inventory guard drops. Publish the removal through the shared transfer path. Test an equipped last donor and a multi-copy donor separately.

### GP-D2-2026-12-30-01: A terminal rejects its password when the player learned it through AddNote

- **Severity**: MEDIUM
- **Dimension**: 2, interaction and locks
- **Location**: `byroredux/src/lockpick.rs:109-118,188-205`, `byroredux/src/interaction.rs:238-263,803-831,840-850,918-921`
- **Status**: NEW
- **Trigger**: New Vegas, Vault34b, REFR `0013E318`, or Fallout 3, NtnlArchives01, REFR `000B4246`. Start with no lock override. Grant the terminal's password by `AddNote` (respectively `0013A727` or `00021E93`), without a duplicate inventory item. Attempt the normal lock action, also exposed as `lock.open <entity>`.
- **Description**: The base terminal's password becomes the required key. Both the interaction snapshot and the committed key check consult only inventory. The player can own the note and pass `GetHasNote` while the lock still refuses the password.
- **Evidence**: `cell_loader/references/synth_child.rs:989-1001` uses `terminal_lock` in the absence of XLOC. It maps PNAM to `key_form_id`. `RequiresKey` becomes level 255 (`crates/plugin/src/esm/records/misc/world/activator_terminal.rs:157-192,381-392`), above the hack limit of 100. `crates/scripting/src/obscript_effects/presentation.rs:18-27` changes only `PipBoyNotes`, the state read by `get_has_note` (`crates/scripting/src/obscript_effects/getters.rs:97-102`). Neither key check consults it. The guard at `lockpick.rs:577-608` checks the derived lock, ending before activation.
- **Impact**: Password-only locks have no normal hack fallback. Lower tiers can incorrectly spend a hack attempt and record a lockout. A script can still unlock the reference directly. This finding concerns the lock state, independent of the unimplemented terminal menu.
- **Confidence**: High from source and a read-only census of installed base masters. Of non-deleted REFRs without XLOC pointing to a locked TERM with a recognized DNAM tier and PNAM resolving to a NOTE, 9 of 37 in Fallout 3 and 4 of 22 in New Vegas require the key. These are candidate placements. The count includes test cells and does not establish quest reachability or live failures.
- **Related**: #8144 added the skill and retry rules. The earlier ESM terminal field issue concerned decoding.
- **Suggested Fix**: Use the same held-key rule for the prompt and the committed action. Accept a matching terminal password in the player's note ledger while preserving ordinary key and NPC inventory checks. Cover AddNote, RemoveNote, a saved note and the level-255 case.

### GP-D3-2026-12-30-01: Recovering skill damage after reading a book can take the permanent skill above 100

- **Severity**: MEDIUM
- **Dimension**: 3, consumable actions
- **Location**: `byroredux/src/inventory/actions.rs:148-155,315-341`, `crates/core/src/ecs/components/actor_values.rs:91-108,230-232,277-289`
- **Status**: NEW
- **Trigger**: Fallout 3 or New Vegas, any cell, Comprehension and a skill at 99 with 5 points of recoverable actor-value damage. Read a matching book, then restore those 5 points. No reload required.
- **Description**: The book awards a permanent increase but computes room under the documented 100 cap from the damaged current value.
- **Evidence**: `read_skill_book` reads `current()` (94), admits both Comprehension points because there is 6 points of apparent room and calls `mod_permanent`. The permanent result is 101. `restore` removes damage without changing that result. The documented cap and unmodified 99 → 100 case are in `docs/engine/charal-fnv-fo3-ruleset.md:666-672` and `byroredux/src/inventory/tests.rs:4551-4553`. The value-effect path can apply and restore actor-value damage (`crates/scripting/src/magic_effects.rs:122-129,470-479`).
- **Impact**: A transient penalty changes the lasting reward from the same book. Waiting for restoration before reading avoids the excess.
- **Confidence**: High for the layer arithmetic, moderate for exposure. This is a constructed state under the repository's skill-cap rule. No specific vanilla encounter or retail behavior was verified.
- **Related**: #8146 introduced the book action and its unmodified cap test.
- **Suggested Fix**: Calculate room from the permanent skill before damage and temporary offsets. Add a damaged-skill case that checks the restored result and one-copy consumption.

## Known-Open Register

The shared snapshot lists 208 open issues. These related entries already have owners. A tracking issue can remain open after individual functions ship.

| Area | Existing scope |
|---|---|
| Inventory and crafting | #8161 field repair and perks. #7664, #7761–#7765 cover material sources, rewards, batch semantics, modifiers and retail traces. #7788 and #7791 cover Fallout 4 properties and appearance. #8113 covers Starfield perk challenges. |
| Actors and combat | #8118 tracks lost kill-XP damage share on unload. #8137 tracks the leveled NPC chance-none global. #6350 and #6644–#6650 track VATS phases including limbs, playback, perks and Fallout 4. |
| Interaction and feedback | #7057 and #7059–#7062 track doors. #8149 and #8166 track enemy health on the HUD. #7949 covers the Oblivion sleep and level-up headless route. |

I checked the snapshot, prior reports, closed issue searches and suite titles. The prior gameplay report's non-playable loot and crafting documentation issues were addressed under #7837 and #7880. The existing ragdolled-player revival gap concerns a body pose. GP-D4 concerns a living NPC's grant history. I excluded the scripting audit's known-topic draws, the save audit's parked items, remaps, missing-plugin NPC weapon and actor picks, the concurrency audit's wear lock order, the ECS audit's access declarations and the technical debt audit's duplicated skill range.

No publication or issue creation was performed. The separate publication command is `/audit-publish docs/audits/AUDIT_GAMEPLAY_2026-12-30.md`.
