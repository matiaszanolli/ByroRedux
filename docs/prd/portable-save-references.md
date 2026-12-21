# Portable Save References — Product Requirements

**Status**: SUPERSEDED (2026-12-09). Revision 10 retires this PRD in favour of LMC-SAV-002 to -004, which built most of its promise (§3); what LMC lacked is carried as #7951 to #7953 (Q3). The text is kept as history; the history is §12.

**Superseded by**: [Legacy Mod Compatibility § Saves and profile changes](legacy-mod-compatibility.md#510-saves-and-profile-changes-lmc-sav) (LMC-SAV-002 to -004)

**Tracking**: #7258 (parent). Phases: #7255 (0), #7256 (1), #7257 (2). All closed on supersession (2026-12-09).

**Scope**: Persisted references to plugin records across save-registered components, resources and nested state, including the live reload path after plugins are added, removed or reordered. Runtime consumers continue to use session keys. This does not promise migration from old save formats, nor does it change original-game save files.

**Related**: this document states the promise; Phase 0 extends the designs to cover every mechanism below.

| Mechanism | Owning design |
|---|---|
| Save container, registry, reload and version rules | [Save and load](../engine/save-load-roundtrip.md) |
| The portable conversion path: `byroredux_core::stable_form_id`'s serde adapters (`crates/core/src/stable_form_id.rs`), built by LMC Phase 7; `register_component_codec` and `SaveError::UnownedFormId` remain the actor-value path | [Save and load](../engine/save-load-roundtrip.md); it has no section on either yet, and Phase 0 writes one |
| Stable saved FormIDs, the column guard, and removed, added or reordered plugins on load | [Legacy Mod Compatibility § Saves and profile changes](legacy-mod-compatibility.md#510-saves-and-profile-changes-lmc-sav) (LMC-SAV-002 to -004) |
| The field-by-field catalog of registry-reachable identities (PSR-ID-001) | [Portable save reference inventory](../engine/portable-save-reference-inventory.md) (in progress since 2026-11-15; it predates LMC Phase 7 slice 3, which made its pre-reload rows stable) |
| Actor-value identity and the motivating changed-order scenario | [Oblivion Actor-Value Identity](oblivion-actor-value-identity.md) |
| Plugin identities and loading | [Plugin Loading](../engine/plugin-loading.md) |

Normative terms **MUST**, **SHOULD** and **MAY** have their RFC 2119 meanings. Requirement IDs use the `PSR-` prefix.

## 1. Product thesis

A player can add, remove or reorder plugins between saving and loading. A saved session must not silently attach inventory, script state or other records to a different plugin because a session slot changed. The actor-value pair codec alone does not provide that guarantee for the rest of the save.

The corollary is that the save boundary must classify each persisted identity by meaning (§3): a plugin record, runtime-created object, entity handle, pool index, sentinel or ordinary integer. Treating every `u32` alike would corrupt state.

## 2. Terminology

| Term | Meaning |
|---|---|
| **Durable record identity** | A plugin identity and local record id, independent of its current load-order slot. |
| **Runtime key** | A session-specific global FormID used by runtime consumers. |
| **Registry field** | A field reachable from any save-registered component or resource, including nested and parked state. |
| **Missing reference** | A durable identity that cannot resolve against the current plugin set. |
| **Pre-reload state** | Saved resources read while the destination cell is being constructed. |

## 3. Core model

Every registry field holding an identity belongs to exactly one class, and the class decides its disposition:

| Class | Meaning | Disposition on save and load | Reported by |
|---|---|---|---|
| **Plugin record** | A record authored in a plugin | Saved as a durable pair; resolved against the destination plugin set; a missing one is dropped where the catalog proves it safe, otherwise the load is refused before teardown (Q2; LMC-SAV-002, built, never refuses for an absent plugin, §9) | PSR-LOAD-004's diagnostic |
| **Runtime-created id** | A form the session created (not owned by any plugin) | Kept with its own meaning, never read as a plugin record | the catalog row |
| **Entity handle** | An ECS entity id | Remapped through `build_form_id_remap` | the catalog row |
| **Pool index** | An index into a saved pool | Saved and restored with its pool | the catalog row |
| **Sentinel or null** | A reserved value such as 0 | Kept as-is | the catalog row |
| **Ordinary integer** | A count, flag or value that is not an identity | Kept as-is | the catalog row |

At HEAD on 2026-12-09, LMC Phase 7 (#6676; [LMC-SAV-004](legacy-mod-compatibility.md#510-saves-and-profile-changes-lmc-sav) records its slices) has built most of this promise, by a different path from the one revision 4 named. `byroredux_core::stable_form_id`'s serde adapters (`crates/core/src/stable_form_id.rs`) write each marked saved FormID as its (plugin, object) pair through the session's load order and read it back through the current one. A pair whose plugin the current load order lacks reads as the null form for a single field and is dropped from a list or map; the scope counts such forms per plugin in a `TranslationReport` for the load report. A session with no load order yet gets one only from the reload: `--load` with no cell, a boot-request Continue, or a load from a loose-NIF or failed-cell session (#7819). Since `72bca41f0` (#7819) the steps after the reload read through the reload's load order (`translator_after_reload` in `live_load.rs`). Since `aa6a7dae0` (#7950) the ledgers restored before the reload read through the same one: `translator_before_reload` builds it from the shared parse of the plugins the reload loads, which the reload then reuses (`LoadOrder::identity`). `pre_reload_ledgers_translate_when_the_session_has_no_load_order` tests this. `byroredux/src/save_io/stable_form_id_guard_tests.rs` places every registered column in a `STABLE` or a `NO_FORM_IDS` list and fails on a column in neither. `Inventory`, `TimedRestorations` and `ActiveMagicEffects` (the fields `docs/audits/AUDIT_SAVE_2026-11-17.md` deferred to this PRD) are stable, and so are the pre-reload ledgers, `ScriptedFactionChanges` and `ActorRelocations` among them (slice 3, save format v147). The live load (`byroredux/src/save_io/live_load.rs`) reloads the session's own plugins and drops a removed plugin's references and inventory stacks. `SaveRegistry::register_component_codec` and `SaveError::UnownedFormId` remain the actor-value path (OAI-SAVE), and `crates/save/src/driver.rs::build_form_id_remap` still maps saved entities to live entities. Not built: the field-by-field class catalog (PSR-ID-001, PSR-ID-004; the guard classifies columns, not fields), a per-reference diagnostic (PSR-LOAD-004) a refusal where a drop would break the enclosing state (PSR-LOAD-005), which LMC-SAV-002 contradicts (§9).

The current session's complete plugin set is the destination; the saved location and gameplay state are restored against it. Pre-reload state must resolve against the destination identity before it is consumed. A runtime-created identity and a sentinel each retain their distinct meaning; they are not assumed to be plugin records.

## 4. Goals and non-goals

### 4.1 Goals

- **PSR-G-001 — Identity preservation.** Persisted plugin-record references resolve to the same durable identities after a load-order change.
- **PSR-G-002 — No aliasing.** A missing plugin cannot cause a saved reference to name a different plugin's record.
- **PSR-G-003 — Complete coverage.** Every registry field is classified and every persisted plugin-record reference has a portable disposition.

### 4.2 Non-goals

- **PSR-NG-001.** Importing or exporting original-game saves; the Redux save container owns this contract.
- **PSR-NG-002.** A migrator chain for pre-change Redux saves; the save format version rule applies.
- **PSR-NG-003.** Changing runtime consumer APIs to expose durable pairs.

## 5. Requirements by area

### 5.1 Inventory and identity (`PSR-ID`)

- **PSR-ID-001.** Phase 0 MUST catalog every save-registered field that contains a record reference, including nested and parked state, with its owning type, its §3 class and its disposition.
- **PSR-ID-002.** A guard MUST detect a newly registered or changed saved type that has not been classified by the catalog. Observable: a test beside `byroredux/src/save_io/registry_completeness_tests.rs` that fails on an unclassified column, run by `cargo test -p byroredux --bin byroredux`. Built for columns by LMC Phase 7 slice 2 (save format v146): `stable_form_id_guard_tests.rs`; the class of each field (PSR-ID-001) is not built.
- **PSR-ID-003.** Every persisted plugin-record reference MUST retain its durable identity across load-order changes, through `byroredux_core::stable_form_id` (§3); actor values keep `register_component_codec` (PSR-ID-005).
- **PSR-ID-004.** Runtime-created ids, entity handles, pool indices, nulls and ordinary integers MUST retain their own semantics rather than being interpreted as plugin identities.
- **PSR-ID-005.** Saved actor-value references MUST continue satisfying the `OAI-SAVE` requirements.

### 5.2 Restore (`PSR-LOAD`)

- **PSR-LOAD-001.** Live load MUST reconstruct the saved location using the current complete plugin set.
- **PSR-LOAD-002.** Each pre-reload reference MUST be resolved against the destination identity before its first consumer runs.
- **PSR-LOAD-003.** A missing reference MUST NOT resolve to a different record occupying its former slot.
- **PSR-LOAD-004.** A missing reference MUST produce a diagnostic identifying the durable identity and its owning field or entity. Observable: one log line per missing reference naming its durable pair and its column or field; when the load is refused, the HUD shows `LOAD_FAILED` through `notify_player` (`live_load.rs`), which carries no text (#7367). At HEAD the load report counts a missing plugin's forms per plugin (`TranslationReport.absent`) and names neither the reference nor its field.
- **PSR-LOAD-005.** When safely dropping a missing reference cannot preserve the enclosing state's invariants, the load MUST fail before destructive teardown.
- **PSR-LOAD-006.** A failed preflight MUST leave the current live session and its ledgers unchanged.
- **PSR-LOAD-007.** Post-reload and parked state MUST use the same destination identity as pre-reload state.

### 5.3 Save compatibility (`PSR-SAVE`)

- **PSR-SAVE-001.** A persisted shape change MUST bump `FORMAT_MAJOR` and record the change in its version history.
- **PSR-SAVE-002.** The registry fingerprint and saved-type shape guard MUST be updated with the affected codecs.
- **PSR-SAVE-003.** A save MUST fail with a named diagnostic when a required runtime record key cannot be converted to a durable identity, as `SaveError::UnownedFormId` already does for actor-value keys.

## 6. Deliberate deviations and risks

This is a Redux save contract, not a claim about an original game's save format. Skyrim's own saves, for example, record the plugin list beside 3-byte RefIDs that index a saved form-id array, with a "Created" type for forms the session made (UESP *Skyrim Mod:Save File Format*, "RefID", "Plugin Info"), and the loader warns about missing content and lets the player continue (row 1).

| # | Original behaviour | Redux behaviour | Becomes redundant | Risk and its requirement |
|---|---|---|---|---|
| 1 | A save that names a missing plugin loads after a prompt: "This save relies on content that is no longer present. Some objects may no longer be available. Continue Loading?" (CK wiki *Category:Settings*, `sSaveGameContentIsMissing`) | A missing reference is dropped per field where the catalog proves it safe; otherwise the load is refused before teardown (PSR-LOAD-003, PSR-LOAD-005); the built LMC-SAV-002 path loads and drops instead (§9) | none | A load the original would allow is refused → the PSR-LOAD-004 diagnostic names the identity and its field |

Risks with no original-engine counterpart:

| # | Risk | Handled by |
|---|---|---|
| 2 | Silent cross-plugin aliasing when slots are reused | PSR-LOAD-003 |
| 3 | Damaging dependent state when a referenced plugin is removed | PSR-LOAD-005 (refusal is the fallback when a safe disposition is not established) |

## 7. Per-game scope and acceptance

### 7.1 Per-game scope

| Game | In scope | Why / wave |
|---|---|---|
| Oblivion | yes | First end-to-end changed-order scenario, required by the actor-value PRD. |
| Fallout 3 | yes | Shared Redux save boundary and authored record identities. |
| Fallout: New Vegas | yes | Shared Redux save boundary and authored record identities. |
| Skyrim (LE / SE / AE) | yes | Shared Redux save boundary, including light-slot identities (SE saves carry a separate light-plugin list, "only for SE save games … info about ESL plugins", UESP *Skyrim Mod:Save File Format*, "Light Plugin Info"). |
| Fallout 4 | yes | Shared save boundary where these systems are supported. |
| Fallout 76 | no | No cell loader and no save session; online, out of the engine's single-player scope. |
| Starfield | yes | Shared save boundary where these systems are supported. |

### 7.2 Acceptance

1. Headless tests with synthetic plugins save and restore reordered regular and light slots, including reused slots, inventory/equipment, pre-reload ledgers, active effects, quests, parked state and runtime-created identities; compare each reference by durable identity.
2. Missing-plugin tests verify the field-specific disposition, named diagnostics, unaffected unrelated state and pre-teardown refusal where needed.
3. A registry-wide catalog guard (PSR-ID-002) passes and reports zero unclassified fields; save-format fingerprint and version tests pass.
4. The owner-run Oblivion smoke gate [oblivion-live-load-plugin-set.sh](../smoke-tests/oblivion-live-load-plugin-set.sh) (#7039) already loads a save live across two plugin sets in both directions and checks the actor values from the console. It gains the missing check: the same base record for an inventory stack whose plugin's slot moved.
5. The touched crates' tests and `python3 scripts/check-prd-conformance.py` pass; owner-run save and incremental audits report no unresolved blocking findings.

## 8. Metrics

| Metric | Definition | Granularity |
|---|---|---|
| Registry field coverage | classified fields divided by all audited fields | per phase |
| Portable reference coverage | portable or justified non-record fields divided by all identified reference fields | per phase |
| Changed-order scenarios | passing scenarios divided by attempted scenarios | per game and phase |

Publish the changed-order result as a "Changed-order load" entry in each in-scope game's row of the ROADMAP compatibility matrix, beside the Oblivion row's existing "a save loads live … across a changed plugin set" sentence (OAI), and link the catalog from the save design.

## 9. Delivery sequence

**Superseded (2026-12-09, Q3).** The owner chose to supersede this PRD by LMC-SAV-002 to -004, which promise its identity contract and built most of it (§3). The phases below were not built under this PRD, and their issues are closed. What LMC lacked is filed under LMC Phase 7 (#6676):
- #7951: the field-by-field catalog (PSR-ID-001, PSR-ID-004) and the save design's `stable_form_id` section;
- #7952: the per-reference diagnostic (PSR-LOAD-004);
- #7953: Q2's refusal before teardown (PSR-LOAD-005) against LMC-SAV-002. Decided (2026-12-21): LMC-SAV-002 stands, and a load is never refused for an absent plugin (LMC revision 77).

**Phase 0 — Catalog and design (no engine code).** Inventory all registry-reachable fields into the [portable save reference inventory](../engine/portable-save-reference-inventory.md), classify each by §3, classify missing-reference outcomes and pre-reload dependencies, and extend the save design with the conversion path's section, a guard and an implementation sequence. Exit: every registered field has a class and a disposition, and each unresolved policy is decided or explicitly tracked.

**Phase 1 — Portable references.** Implement and test the cataloged codecs on `register_component_codec` and the identity handling, including pre-reload and parked state. Exit: the registry guard and synthetic changed-order and missing-plugin scenarios pass.

**Phase 2 — Live reload and acceptance.** Select the current plugin set, preflight conversion before teardown, and run the full reload scenarios. Exit: acceptance scenarios 1–5 pass, including owner-run live verification.

## 10. Decisions required

1. **Q1 — Changed-order scope.** Recommended: make all persisted plugin-record references portable before using the current plugin set for live reload. Alternative: restore only actor values portably while leaving other fields vulnerable to slot aliasing. **Decided** (2026-11-15): the owner approved the recommended broader portability direction.
2. **Q2 — Missing references.** Recommended: use a field-specific safe drop only where the catalog proves invariants hold; otherwise refuse before teardown. Alternative: drop every unresolved value, which can invalidate dependent state. **Decided** (2026-11-15): the owner approved the recommended policy; detailed dispositions are established in Phase 0.
3. **Q3 — Overlap with LMC Phase 7.** Recommended: supersede this PRD by LMC-SAV-002 to -004, carrying what LMC lacks into LMC as requirements or issues. Alternative: re-scope this PRD to that remainder and restate Q2 against LMC-SAV-002, so two PRDs keep sharing the save boundary. **Decided** (2026-12-09): the owner chose supersession. The remainder is #7951 to #7953 (§9), and Q2's conflict with LMC-SAV-002 is #7953.

## 11. Document map

| Need | Go to |
|---|---|
| Save container and reload design | [Save and load](../engine/save-load-roundtrip.md) |
| The Phase 0 catalog | [Portable save reference inventory](../engine/portable-save-reference-inventory.md) |
| Raw keys deferred to this PRD, since made stable by LMC Phase 7 | [Save audit, 2026-11-17](../audits/AUDIT_SAVE_2026-11-17.md) |
| Stable saved FormIDs, the column guard and the removed-plugin policy | [Legacy Mod Compatibility § Saves and profile changes](legacy-mod-compatibility.md#510-saves-and-profile-changes-lmc-sav) |
| Actor-value identity and its acceptance | [Oblivion Actor-Value Identity](oblivion-actor-value-identity.md) |
| Plugin identity | [Plugin Loading](../engine/plugin-loading.md) |
| Published compatibility metrics | [ROADMAP](../../ROADMAP.md) |

## 12. Revision and review log

| Rev | Date | Change | Review |
|---|---|---|---|
| 1 | 2026-11-15 | Proposed full persisted-reference coverage and recorded the owner's direction | — |
| 2 | 2026-11-15 | Recorded the owner's approval and missing-reference policy | owner: approved |
| 3 | 2026-11-15 | PROPOSED → APPROVED at the owner's direction | — |
| 4 | 2026-11-22 | Review round 1 folded in: the existing portable codec path (`register_component_codec`, `SaveError::UnownedFormId`) named as what Phase 1 extends; the Phase 0 inventory and AUDIT_SAVE's deferred fields linked; an identity-class table; observables for PSR-ID-002, PSR-LOAD-004 and scenario 4; the warn-and-continue deviation (CK wiki `sSaveGameContentIsMissing`); Fallout 76 out of scope; the light-plugin source; the metric's ROADMAP column. The tracking issues and the ACTIVE transition are not part of this revision | claude: revise |
| 5 | 2026-11-22 | APPROVED → ACTIVE: tracking issues #7258 (parent) and #7255–#7257 (Phases 0–2) filed; no **Phase 0: verify** items are open | — |
| 6 | 2026-12-09 | Review round 2 folded in: §3 re-measured at HEAD after LMC Phase 7 (`c50456a03`: the session's plugins on reload, stable saved FormIDs through `byroredux_core::stable_form_id`, the column guard); PSR-ID-002 marked built for columns and PSR-ID-003 re-pointed at `stable_form_id`; PSR-LOAD-004's observable matched to `notify_player` and the per-plugin report; scenario 4 linked to `oblivion-live-load-plugin-set.sh`; LMC-SAV linked in Related and §11; the overlap with LMC Phase 7 and the conflict between Q2 and LMC-SAV-002 raised as a hold in §9 for the owner | claude: revise |
| 7 | 2026-12-09 | §3 re-checked against #7819 (`72bca41f0`): in a session with no load order yet, the steps after the reload now read through the reload's load order, but the ledgers restored before it still read with none, uncounted; recorded in §3, PSR-LOAD-002 and PSR-LOAD-007 added to its "Not built" list for that case, the gap added to the §9 hold's list of what LMC lacks, and filed as #7950. No requirement changed | claude: revise |
| 8 | 2026-12-09 | #7950 fixed (`aa6a7dae0`): in a session with no load order yet, the ledgers restored before the reload now read through the load order the reload installs; §3 records it and its test, and PSR-LOAD-002 and PSR-LOAD-007 leave its "Not built" list; the gap leaves the §9 hold's list of what LMC lacks, whose slice 3 text is accurate again. No requirement changed | claude: revise |
| 9 | 2026-12-09 | Owner approved revisions 6 to 8: the review round 2 corrections, and §3 as re-checked against #7819 and #7950. The §9 hold is not decided by this approval and stays open | owner: approved |
| 10 | 2026-12-09 | ACTIVE → SUPERSEDED: the owner decided the §9 hold as Q3, supersession by LMC-SAV-002 to -004; what LMC lacked filed as #7951 to #7953 under LMC Phase 7 (#6676); #7255 to #7258 closed | — |
