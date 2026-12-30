# Portable save reference inventory

**Status:** COMPLETE (2026-12-29, #7951). Re-checked at HEAD under LMC Phase 7 (#6676). This catalog replaces the 2026-11-15 IN PROGRESS draft, which predated LMC Phase 7 slice 3. It covers every column `byroredux/src/save_io/registry.rs::build_save_registry` registers, walked through its serialized type, nested types and custom codecs, and the six identity classes below.

The authoritative registration entry point is `byroredux/src/save_io/registry.rs::build_save_registry`, including its delegated `register_saved` calls. Each column's wire type is listed in **Registered columns**; every serialized field reachable from one of those types is listed in **Type and field catalog**, with exactly one class. `byroredux/src/save_io/stable_form_id_guard_tests.rs` parses this file and walks the live registry and serialized shapes, so a new registered column, field or changed serialization fails the test until it is classified here.

Component columns serialize rows keyed by the saved entity id: the row envelope's entity id is an **Entity handle** (a session-local saved id, remapped on a live overlay by `build_form_id_remap`, restored verbatim by a full restore). The catalog below classifies the row value; the envelope is one rule for every component column.

## Identity classes

| Class | Meaning and disposition on save/load |
|---|---|
| **Plugin record** | A record authored in a plugin. Its durable identity is the `(plugin, local id)` pair: written through `byroredux_core::stable_form_id` (single fields or collections/maps), or held directly in a durable type (`FormRef`, `FormIdPair`, `QuestFormId`). On load a missing plugin's single value reads as the null form `0`; a missing collection/map element is dropped; a missing `FormRef`/`FormIdPair` entry is dropped or left unresolved. Never aliased to another slot (LMC-SAV-002). |
| **Runtime-created id** | A FormID the session created (or a synthetic engine owner id), not owned by any plugin and outside the load-order slot map. Written as the number itself and never translated; a runtime id is never read as a plugin record. |
| **Entity handle** | An ECS `EntityId` or SDK `EntityRef` handle, valid only within its world/generation. A full restore keeps saved entity ids; the live overlay remaps rows by `build_form_id_remap` and excludes components carrying handles; an entity-bound provider continuation is dropped on load (not rebound). Never resolved as a plugin FormID. |
| **Pool index** | An index/slot/key into a saved pool, vector or table (the item-instance arena, inventory rows, `StringPool` symbols, JContainers heap, input-layer and mod-event builder tables). Restored with that pool or table; never resolved as a plugin FormID. |
| **Sentinel or null** | A reserved value or variant meaning absent/cleared/empty (`0`, `-1`, `None`, `Cleared`). Kept as-is. |
| **Ordinary** | An ordinary integer, count, flag, float, string, enum or structural value that is not an identity. Kept as-is; no identity conversion. |

## Conversion rules checked by the guard

- **`byroredux_core::stable_form_id` adapters** (`stable_form_id`, `::option`, `::vec`, `::map`, `::map_forms`, `::forms`) write a marked FormID as `FormIdPair` through the session load order and read it through the current one. A FormID the translator cannot name (null `0` or an engine-made id) is written as the number and reads back unchanged.
- **Custom stable codecs** (`stable_grants`, `stable_taken`, `stable_bindings`, `stable_changes`, `stable_faction_flags`, `stable_quest_locals`, `stable_reference_forms`, `stable_ref_locals`, `stable_picks`, `stable_owners`, `stable_rows`, `normalized_pairs`) apply the same `SavedForm`/`stable_form_id` rule to tuple/struct keys and values; they are named on each field row.
- **Durable-by-construction fields** hold a `FormRef` (plugin identity bytes + local id), `FormIdPair`, `QuestFormId` or `SavedForm` directly; they are already load-order independent and need no adapter. `StorageUtilValues` stores forms as PapyrusUtil text `0x<local>:<plugin>` and keys are stable by construction; they are classified plugin record but are not translated.
- **Not an identity:** entity handles, pool indices, sentinels and runtime-created ids never enter `stable_form_id`; ordinary values are untouched. `fixed_string_serde` stores a `StringPool` symbol index (a pool index), not a FormID.
- **`register_component_codec` / `SaveError::UnownedFormId`** remain the actor-value path (`ActorValues`, `ActorVitals`, `TimedRestorations`, `SkillProgress` and the active-magic-effect wire types). A codec column's wire type is what this catalog classifies; `UnownedFormId` is a save-time refusal for an actor-value key that has no durable plugin identity, separate from the `stable_form_id` adapter path.

## Pre-reload resources

`byroredux/src/save_io/live_load.rs::PRE_RELOAD_RESOURCES` is the authoritative list of state installed before cell construction. Each of the seven rows is stable (catalog rows below) and resolves against the destination load order before its first spawn-time reader; a later overlay cannot repair it. At HEAD the load keeps a resolvable identity and drops/clears a value naming an absent plugin; it never refuses a load for an absent plugin (LMC-SAV-002). The loader keeps live copies in `LiveReloadLedgers` and reinstates them on an aborted reload; it must not install the saved `ItemInstancePool` before teardown.

| Registered resource | Fields and disposition at HEAD |
|---|---|
| `ReferenceEnableState` | `disabled` / `enabled` reference FormID sets through `stable_form_id::vec`: resolve before spawn; an absent plugin's reference is dropped. |
| `ReferenceLockState` | `overrides` reference FormID map keys through `stable_form_id::map`; `LockOverride`'s `key_form_id` captures are `stable_form_id::option` (an absent key clears, the lock stands). |
| `ReferenceScriptState` | `script_parked` reference FormID set through `stable_form_id::vec`: resolve before spawn; absent entries drop. |
| `ReferenceMotionTypeState` | `overrides` reference FormID map keys through `stable_form_id::map`; values are `MotionType` enum values, not identities. |
| `ScriptedFactionChanges` | `by_reference` custom `stable_changes`: reference and faction FormIDs resolve before faction stamping; rank is an optional ordinary integer. |
| `ActorRelocations` | `placements` / `journeys` reference FormID map keys (`stable_form_id::map`); `Journey.destination` is `stable_form_id`. `CreatedPlacement` is editor-id strings and pose only. |
| `LeveledActorPicks` | `picks` (`(reference, list) -> actor base`) through `stable_picks` (`stable_form_id::map_forms`); value `0` is the sentinel no-pick. Resolves before leveled references spawn. |

## Other identity boundaries

| Type and field | Class and disposition |
|---|---|
| `Inventory.items[].base_form_id` | Plugin record (`stable_form_id`): a missing plugin clears the stack's base in place through `sweep_absent_inventory_stacks`; rows keep their positions so indexed dependents stay aligned. |
| `ItemStack.instance` | Pool index (`ItemInstanceId`) into `ItemInstancePool`; `None` for a plain stack. |
| `ItemInstancePool.instances` / `free` | Pool index table/free list; slot 0 is the reserved sentinel; a live overlay never restores the pool before teardown. |
| `EquipmentSlots.occupants` / `weapon` / `left_hand`, `EquippedWeapon.inventory_index` | Pool index (`InventoryIndex`) into `Inventory.items`; a cleared stack's slot is cleared by `sweep_absent_inventory_stacks`. The spell slots are plugin records (`stable_form_id::option`). |
| `PersistentReferenceStates.rows` / `scripts` | Codec wire `SavedPersistentReferenceStates`: outer `FormIdPair` reference keys and every nested `SavedReferenceState` field are cataloged; an absent reference drops its row. |
| `ActorValues`, `ActorVitals`, `TimedRestorations`, `ActiveMagicEffects`, `SkillProgress` | Actor-value codec wire types use `FormIdPair` keys/values and `SavedForm`; `SaveError::UnownedFormId` guards a key that has no durable identity. |
| `build_form_id_remap` output | Saved entity id to live entity id (`crates/save/src/driver.rs`): an entity-handle remap, separate from plugin-record conversion. |

## Registered columns

| Kind | Column | Serialized type or codec wire type |
|---|---|---|
| comp | `Transform` | `Transform` |
| comp | `Name` | `Name` |
| comp | `Parent` | `Parent` |
| comp | `Children` | `Children` |
| comp | `Inventory` | `Inventory` |
| comp | `EquipmentSlots` | `EquipmentSlots` |
| comp | `LightSource` | `LightSource` |
| comp | `LightFlicker` | `LightFlicker` |
| comp | `AnimationPlayer` | `AnimationPlayer` |
| comp | `AnimationStack` | `AnimationStack` |
| comp | `ScriptTimer` | `ScriptTimer` |
| comp | `TwoStateActivator` | `TwoStateActivator` |
| comp | `ScriptVariables` | `SavedScriptVariables` |
| comp | `ActorValues` | `SavedActorValues` |
| comp | `Perks` | `Perks` |
| comp | `LevelUpPoints` | `LevelUpPoints` |
| comp | `CharacterLevel` | `CharacterLevel` |
| comp | `SkillUseLevel` | `SkillUseLevel` |
| comp | `FactionReputation` | `FactionReputation` |
| comp | `DismemberRecord` | `DismemberRecord` |
| comp | `CharacterIdentity` | `CharacterIdentity` |
| comp | `TimedRestorations` | `SavedTimedRestorations` |
| comp | `SpellList` | `SpellList` |
| comp | `ReadiedSpell` | `ReadiedSpell` |
| comp | `ActorVitals` | `SavedActorVitals` |
| comp | `EquippedWeapon` | `EquippedWeapon` |
| comp | `EquippedAmmo` | `EquippedAmmo` |
| comp | `Dead` | `Dead` |
| comp | `Sneaking` | `Sneaking` |
| comp | `ForceGreetDirective` | `SavedForceGreet` |
| comp | `WanderState` | `WanderState` |
| comp | `TravelState` | `TravelState` |
| comp | `Traveled` | `Traveled` |
| comp | `FollowState` | `FollowState` |
| comp | `EscortState` | `EscortState` |
| comp | `Escorted` | `Escorted` |
| comp | `GuardState` | `GuardState` |
| comp | `PatrolState` | `PatrolState` |
| comp | `Seated` | `Seated` |
| comp | `ActorCinematicState` | `ActorCinematicState` |
| comp | `HorseTetherState` | `HorseTetherState` |
| comp | `ActorControlState` | `ActorControlState` |
| comp | `Bleedout` | `Bleedout` |
| comp | `ScriptPackage` | `ScriptPackage` |
| comp | `CharacterController` | `CharacterController` |
| comp | `Material` | `Material` |
| comp | `RumbleOnActivate` | `RumbleOnActivate` |
| comp | `FormIdComponent` | `FormIdPair` |
| comp | `WeaponDrawn` | `WeaponDrawn` |
| comp | `IgnoreCrime` | `IgnoreCrime` |
| comp | `ActiveMagicEffects` | `SavedActiveMagicEffects` |
| comp | `SpeakingLine` | `SpeakingLine` |
| res | `ItemInstancePool` | `ItemInstancePool` |
| res | `PersistentReferenceStates` | `SavedPersistentReferenceStates` |
| res | `LeveledActorPicks` | `LeveledActorPicks` |
| res | `StreamStateSnapshots` | `StreamStateSnapshots` |
| res | `CurrentCellContext` | `CurrentCellContext` |
| res | `CurrentExteriorContext` | `CurrentExteriorContext` |
| res | `SessionProfile` | `ProfileRecord` |
| res | `PlayerPose` | `PlayerPose` |
| res | `GameTimeRes` | `GameTimeRes` |
| res | `HardcoreMode` | `HardcoreMode` |
| res | `QuestStageState` | `QuestStageState` |
| res | `StoryManagerNodeState` | `StoryManagerNodeState` |
| res | `StoryEventAliasFill` | `StoryEventAliasFill` |
| res | `QuestObjectiveState` | `QuestObjectiveState` |
| res | `QuestScriptVariables` | `QuestScriptVariables` |
| res | `ScriptedFactionChanges` | `ScriptedFactionChanges` |
| res | `LocationAliasBindings` | `LocationAliasBindings` |
| res | `CreatedReferences` | `CreatedReferences` |
| res | `ActorRelocations` | `ActorRelocations` |
| res | `AliasOverrides` | `AliasOverrides` |
| res | `StorageUtilValues` | `StorageUtilValues` |
| res | `JcHeap` | `JcHeap` |
| res | `ReferenceActivationBlocks` | `ReferenceActivationBlocks` |
| res | `MapMarkers` | `MapMarkers` |
| res | `LocationClearState` | `LocationClearState` |
| res | `ScriptedRelationships` | `ScriptedRelationships` |
| res | `QuestScriptObjects` | `QuestScriptObjects` |
| res | `ScriptUpdates` | `ScriptUpdates` |
| res | `MiscStats` | `MiscStats` |
| res | `Achievements` | `Achievements` |
| res | `LinkedRefOverrides` | `LinkedRefOverrides` |
| res | `ObScriptQuestLocals` | `ObScriptQuestLocals` |
| res | `OwnerOverrides` | `OwnerOverrides` |
| res | `FactionCrimeGold` | `FactionCrimeGold` |
| res | `CrimeFactionOverrides` | `CrimeFactionOverrides` |
| res | `PipBoyNotes` | `PipBoyNotes` |
| res | `KillRecords` | `KillRecords` |
| res | `ForcedWeather` | `ForcedWeather` |
| res | `CellVisits` | `CellVisits` |
| res | `ResearchState` | `ResearchState` |
| res | `ObScriptLedger` | `ObScriptLedger` |
| res | `CrimeKnowledge` | `CrimeKnowledge` |
| res | `ChallengeState` | `ChallengeState` |
| res | `SpeechcraftOutcomes` | `SpeechcraftOutcomes` |
| res | `AnimArchetypeOverrides` | `AnimArchetypeOverrides` |
| res | `ScannedReferences` | `ScannedReferences` |
| res | `FormListAdditions` | `FormListAdditions` |
| res | `LocRefTypeOverrides` | `LocRefTypeOverrides` |
| res | `AliasScriptOwners` | `AliasOwnersSaved` |
| res | `AnimationEventRegistrations` | `AnimationEventRegistrations` |
| res | `DestructionStates` | `DestructionStates` |
| res | `HitRegistrations` | `HitRegistrations` |
| res | `MenuEventRegistrations` | `MenuEventRegistrations` |
| res | `InputEventRegistrations` | `InputEventRegistrations` |
| res | `ModEventRegistrations` | `ModEventRegistrations` |
| res | `VmModEventBuilders` | `VmModEventBuilders` |
| res | `LocationKeywordData` | `LocationKeywordData` |
| res | `ReferenceFlags` | `ReferenceFlags` |
| res | `InputLayers` | `InputLayers` |
| res | `FollowerState` | `FollowerState` |
| res | `DistanceWatches` | `DistanceWatches` |
| res | `AliasCollections` | `AliasCollections` |
| res | `EventRegistrations` | `EventRegistrations` |
| res | `SkillProgress` | `SavedSkillProgress` |
| res | `KnownWords` | `KnownWords` |
| res | `ScriptedKeywords` | `ScriptedKeywords` |
| res | `ActorBaseProtectionOverrides` | `ActorBaseProtectionOverrides` |
| res | `DialogueSpokenInfoForms` | `DialogueSpokenInfoForms` |
| res | `Globals` | `Globals` |
| res | `QuestAliasInjectionState` | `QuestAliasInjectionState` |
| res | `PlayerControlState` | `PlayerControlState` |
| res | `FragmentExecutionQueue` | `FragmentExecutionQueue` |
| res | `PapyrusProviderContinuationQueue` | `PapyrusProviderContinuationQueue` |
| res | `ReferenceEnableState` | `ReferenceEnableState` |
| res | `ReferenceLockState` | `ReferenceLockState` |
| res | `ReferenceScriptState` | `ReferenceScriptState` |
| res | `ReferenceMotionTypeState` | `ReferenceMotionTypeState` |
| res | `CinematicPresentationState` | `CinematicPresentationState` |
| res | `FactionRelations` | `FactionRelations` |

## Type aliases and wire substitutions

Aliases are resolved when walking a field's type; the wire substitutions are the types `serde(from/into)` converts through instead of their runtime struct.

| Alias or runtime type | Resolves to / wire type |
|---|---|
| `Rows` | `HashMap<u32, ActorStreamSnapshot>` |
| `Picks` | `BTreeMap<(u32, u32), u32>` |
| `VariableMap` | `HashMap<QuestFormId, HashMap<ConditionStringId, f32>>` |
| `ScriptVariables` | `SavedScriptVariables` (runtime struct has no serialized form) |
| `AliasScriptOwners` | `AliasOwnersSaved` (runtime struct has no serialized form) |
| `EntityId` | `u32` entity id alias (class Entity handle at each field) |
| `FixedString` | `string_interner` symbol (serialized by `fixed_string_serde` as a StringPool pool index) |
| `PluginId` | manual 32-hex string of a 128-bit plugin UUID; modeled below as its one scalar component |
| `ScriptedIds` | manual u32 count of the next script-created FormID; modeled below as its one count field |
| `ConditionStringId` | 64-bit FNV-1a interned name hash (ordinary value, not a FormID) |

## Type and field catalog

| Type | Field | Declared type | Class | Notes |
|---|---|---|---|---|
| `Achievements` | `awarded` | `std::collections::BTreeSet<i32>` | Ordinary |  |
| `ActiveImageSpaceModifier` | `application` | `ImageSpaceModifierApplication` | Ordinary |  |
| `ActiveImageSpaceModifier` | `elapsed_seconds` | `f32` | Ordinary |  |
| `ActorBaseProtectionOverrides` | `0` | `std::collections::HashMap<u32,(Option<bool>,Option<bool>)>` | Plugin record | `actor-base FormID -> (essential, protected)` via `stable_form_id::map`; an absent plugin drops the entry. |
| `ActorBaseRef` | `OfActor.0` | `ActorRef` | Ordinary |  |
| `ActorBaseRef` | `Form.0` | `ObjectRef` | Ordinary |  |
| `ActorCinematicState` | `vehicle` | `Option<EntityId>` | Entity handle | ECS `EntityId`/`EntityRef` handle; session-local, not a FormID. |
| `ActorCinematicState` | `vehicle_local_translation` | `Option<Vec3>` | Ordinary |  |
| `ActorCinematicState` | `vehicle_local_rotation` | `Option<Quat>` | Ordinary |  |
| `ActorCinematicState` | `cart_seat` | `Option<u8>` | Ordinary |  |
| `ActorCinematicState` | `requested_idle_form_id` | `Option<u32>` | Plugin record | Saved through `byroredux_core::stable_form_id`. |
| `ActorCinematicState` | `idle_request_serial` | `u64` | Ordinary |  |
| `ActorCinematicState` | `awaited_event` | `Option<CinematicAnimationEvent>` | Ordinary |  |
| `ActorCinematicState` | `exit_root_motion_rotation` | `Option<Quat>` | Ordinary |  |
| `ActorCinematicState` | `last_animation_event` | `Option<CinematicAnimationEvent>` | Ordinary |  |
| `ActorCinematicState` | `animation_event_serial` | `u64` | Ordinary |  |
| `ActorControlState` | `restrained` | `bool` | Ordinary |  |
| `ActorControlState` | `unconscious` | `bool` | Ordinary |  |
| `ActorControlState` | `ghost` | `bool` | Ordinary |  |
| `ActorControlState` | `not_shown_on_stealth_meter` | `bool` | Ordinary |  |
| `ActorRef` | `Player` | `` | Ordinary |  |
| `ActorRef` | `Object.0` | `ObjectRef` | Ordinary |  |
| `ActorRef` | `Speaker` | `` | Ordinary |  |
| `ActorRelocations` | `placements` | `std::collections::BTreeMap<u32,CreatedPlacement>` | Plugin record | Saved through `byroredux_core::stable_form_id`. |
| `ActorRelocations` | `journeys` | `std::collections::BTreeMap<u32,Journey>` | Plugin record | Saved through `byroredux_core::stable_form_id`. |
| `ActorStreamSnapshot` | `position` | `Vec3` | Ordinary |  |
| `ActorStreamSnapshot` | `rotation` | `Quat` | Ordinary |  |
| `ActorStreamSnapshot` | `active_package_form_id` | `Option<u32>` | Plugin record | Saved through `byroredux_core::stable_form_id`. |
| `ActorStreamSnapshot` | `travel_destination` | `Option<Vec3>` | Ordinary |  |
| `ActorStreamSnapshot` | `traveled` | `bool` | Ordinary |  |
| `ActorStreamSnapshot` | `escorted` | `bool` | Ordinary |  |
| `ActorStreamSnapshot` | `greeted` | `bool` | Ordinary |  |
| `ActorStreamSnapshot` | `scripted_greet` | `Option<crate::systems::forcegreet::SavedForceGreet>` | Ordinary |  |
| `ActorStreamSnapshot` | `find_progress` | `Option<(u32,bool)>` | Ordinary |  |
| `ActorStreamSnapshot` | `seated_furniture_form_id` | `Option<u32>` | Plugin record | Saved through `byroredux_core::stable_form_id`. |
| `ActorStreamSnapshot` | `seated_animation_restore` | `Option<SeatedAnimationRestore>` | Ordinary |  |
| `ActorStreamSnapshot` | `seated_marker_idx` | `Option<u32>` | Ordinary |  |
| `ActorValue` | `base` | `f32` | Ordinary |  |
| `ActorValue` | `set_override` | `f32` | Ordinary |  |
| `ActorValue` | `stored` | `f32` | Ordinary |  |
| `ActorValue` | `permanent_mod` | `f32` | Ordinary |  |
| `ActorValue` | `temporary_mod` | `f32` | Ordinary |  |
| `ActorValue` | `damage` | `f32` | Ordinary |  |
| `ActorValue` | `base_authored` | `bool` | Ordinary |  |
| `ActorValueArg` | `Form.0` | `ObjectRef` | Ordinary |  |
| `ActorValueArg` | `Named.0` | `String` | Ordinary |  |
| `ActorValueReading` | `Base` | `` | Ordinary |  |
| `ActorValueReading` | `Percent` | `` | Ordinary |  |
| `AliasCollections` | `members` | `HashMap<(u32,i16),Vec<u32>>` | Plugin record | Saved through `byroredux_core::stable_form_id`. |
| `AliasOverride` | `Forced.0` | `u32` | Plugin record | Saved through `byroredux_core::stable_form_id`. |
| `AliasOverride` | `Cleared` | `` | Sentinel or null | Test-only alias override sentinel: the alias holds nothing. |
| `AliasOverride` | `ForcedLocation.0` | `u32` | Plugin record | Saved through `byroredux_core::stable_form_id`. |
| `AliasOverrides` | `by_quest` | `HashMap<QuestFormId,HashMap<i32,AliasOverride>>` | Plugin record | Saved through `byroredux_core::stable_form_id`. |
| `AliasOwnersSaved` | `owners[].quest` | `Vec<(u32,i16,u32)>` | Plugin record | Quest FormID; saved through `stable_owners`; an absent plugin drops the allocation. |
| `AliasOwnersSaved` | `owners[].alias` | `Vec<(u32,i16,u32)>` | Ordinary | Alias index within the quest. |
| `AliasOwnersSaved` | `owners[].owner` | `Vec<(u32,i16,u32)>` | Runtime-created id | Synthetic alias-owner FormID (`0xFF00_0000 / next`); engine-made, written raw and never translated. |
| `AliasOwnersSaved` | `next` | `u32` | Ordinary | Next alias-owner synthetic id counter. |
| `AliasOwnersSaved` | `started` | `Vec<u32>` | Plugin record | Saved through `byroredux_core::stable_form_id`. |
| `AnimArchetypeOverrides` | `set` | `std::collections::BTreeMap<u32,u32>` | Plugin record | `actor reference -> keyword FormID` via `stable_form_id::map_forms`; value `0` is the sentinel "back to Neutral". |
| `AnimationEventRegistration` | `owner` | `u32` | Plugin record | Saved through `byroredux_core::stable_form_id`. |
| `AnimationEventRegistration` | `script` | `String` | Ordinary |  |
| `AnimationEventRegistration` | `sender` | `u32` | Plugin record | Saved through `byroredux_core::stable_form_id`. |
| `AnimationEventRegistration` | `event` | `String` | Ordinary |  |
| `AnimationEventRegistrations` | `entries` | `Vec<AnimationEventRegistration>` | Ordinary |  |
| `AnimationLayer` | `clip_handle` | `u32` | Ordinary | Session-local `AnimationClipRegistry` index; validated on load, excluded from the live overlay. |
| `AnimationLayer` | `local_time` | `f32` | Ordinary |  |
| `AnimationLayer` | `playing` | `bool` | Ordinary |  |
| `AnimationLayer` | `speed` | `f32` | Ordinary |  |
| `AnimationLayer` | `weight` | `f32` | Ordinary |  |
| `AnimationLayer` | `reverse_direction` | `bool` | Ordinary |  |
| `AnimationLayer` | `blend_in_remaining` | `f32` | Ordinary |  |
| `AnimationLayer` | `blend_in_total` | `f32` | Ordinary |  |
| `AnimationLayer` | `blend_in_target` | `f32` | Ordinary |  |
| `AnimationLayer` | `blend_out_remaining` | `f32` | Ordinary |  |
| `AnimationLayer` | `blend_out_total` | `f32` | Ordinary |  |
| `AnimationLayer` | `prev_time` | `f32` | Ordinary |  |
| `AnimationPlayer` | `clip_handle` | `u32` | Ordinary | Session-local `AnimationClipRegistry` index; validated on load, excluded from the live overlay. |
| `AnimationPlayer` | `local_time` | `f32` | Ordinary |  |
| `AnimationPlayer` | `playing` | `bool` | Ordinary |  |
| `AnimationPlayer` | `speed` | `f32` | Ordinary |  |
| `AnimationPlayer` | `reverse_direction` | `bool` | Ordinary |  |
| `AnimationPlayer` | `root_entity` | `Option<EntityId>` | Entity handle | ECS `EntityId`/`EntityRef` handle; session-local, not a FormID. |
| `AnimationPlayer` | `prev_time` | `f32` | Ordinary |  |
| `AnimationStack` | `layers` | `Vec<AnimationLayer>` | Ordinary |  |
| `AnimationStack` | `root_entity` | `Option<EntityId>` | Entity handle | ECS `EntityId`/`EntityRef` handle; session-local, not a FormID. |
| `ArithOp` | `Add` | `` | Ordinary |  |
| `ArithOp` | `Sub` | `` | Ordinary |  |
| `ArithOp` | `Mul` | `` | Ordinary |  |
| `ArithOp` | `Div` | `` | Ordinary |  |
| `AttenuationModel` | `LegacySoftRange` | `` | Ordinary |  |
| `AttenuationModel` | `InverseSquare` | `` | Ordinary |  |
| `Bleedout` | `remaining_secs` | `Option<f32>` | Ordinary |  |
| `CellVisits` | `entered` | `BTreeMap<u32,f64>` | Plugin record | Saved through `byroredux_core::stable_form_id`. |
| `ChallengeState` | `entries` | `BTreeMap<u32,Entry>` | Plugin record | Saved through `byroredux_core::stable_form_id`. |
| `ChallengeState` | `discovered_markers` | `std::collections::BTreeSet<u32>` | Plugin record | Saved through `byroredux_core::stable_form_id`. |
| `CharacterController` | `half_height` | `f32` | Ordinary |  |
| `CharacterController` | `radius` | `f32` | Ordinary |  |
| `CharacterController` | `eye_height` | `f32` | Ordinary |  |
| `CharacterController` | `move_speed` | `f32` | Ordinary |  |
| `CharacterController` | `jump_velocity` | `f32` | Ordinary |  |
| `CharacterController` | `gravity` | `f32` | Ordinary |  |
| `CharacterController` | `terminal_velocity` | `f32` | Ordinary |  |
| `CharacterController` | `step_height` | `f32` | Ordinary |  |
| `CharacterController` | `step_min_width` | `f32` | Ordinary |  |
| `CharacterController` | `max_slope_climb_deg` | `f32` | Ordinary |  |
| `CharacterController` | `snap_to_ground` | `f32` | Ordinary |  |
| `CharacterController` | `vertical_velocity` | `f32` | Ordinary |  |
| `CharacterController` | `is_grounded` | `bool` | Ordinary |  |
| `CharacterController` | `wants_jump` | `bool` | Ordinary |  |
| `CharacterController` | `breath_remaining` | `f32` | Ordinary |  |
| `CharacterController` | `drowning_damage_accumulator` | `f32` | Ordinary |  |
| `CharacterIdentity` | `name` | `String` | Ordinary |  |
| `CharacterIdentity` | `female` | `bool` | Ordinary |  |
| `CharacterIdentity` | `race_form_id` | `u32` | Plugin record | Saved through `byroredux_core::stable_form_id`. |
| `CharacterIdentity` | `class_form_id` | `u32` | Plugin record | Saved through `byroredux_core::stable_form_id`. |
| `CharacterLevel` | `level` | `u16` | Ordinary |  |
| `CharacterLevel` | `xp` | `u32` | Ordinary |  |
| `Children` | `0` | `Vec<EntityId>` | Entity handle | ECS `EntityId`/`EntityRef` handle; session-local, not a FormID. |
| `CinematicAnimationEvent` | `PlayImod` | `` | Ordinary |  |
| `CinematicAnimationEvent` | `IdleFurnitureExit` | `` | Ordinary |  |
| `CinematicAnimationEvent` | `ExitCartEnd` | `` | Ordinary |  |
| `CinematicPresentationState` | `sitting_rotation_degrees` | `f32` | Ordinary |  |
| `CinematicPresentationState` | `last_player_animation_event` | `Option<CinematicAnimationEvent>` | Ordinary |  |
| `CinematicPresentationState` | `player_animation_event_serial` | `u64` | Ordinary |  |
| `CinematicPresentationState` | `applied_image_space_modifiers` | `Vec<ImageSpaceModifierApplication>` | Ordinary |  |
| `CinematicPresentationState` | `image_space_modifier_frame` | `ImageSpaceModifier` | Ordinary |  |
| `CinematicPresentationState` | `image_space_modifier_catalog` | `HashMap<u32,ImadRecord>` | Plugin record | Saved through `byroredux_core::stable_form_id`. |
| `CinematicPresentationState` | `active_image_space_modifiers` | `Vec<ActiveImageSpaceModifier>` | Ordinary |  |
| `CinematicPresentationState` | `player_imod_event` | `Option<PlayerAnimationEventRegistration>` | Ordinary |  |
| `CinematicPresentationState` | `player_furniture_exit_event` | `Option<PlayerAnimationEventRegistration>` | Ordinary |  |
| `CinematicPresentationState` | `disable_saving` | `bool` | Ordinary |  |
| `CinematicPresentationState` | `disable_waiting` | `bool` | Ordinary |  |
| `CinematicPresentationState` | `show_controls_disabled_message` | `bool` | Ordinary |  |
| `CinematicPresentationState` | `race_menu_shown_count` | `u32` | Ordinary |  |
| `CinematicPresentationState` | `save_requested_count` | `u32` | Ordinary |  |
| `CinematicPresentationState` | `last_save_was_auto` | `bool` | Ordinary |  |
| `Control` | `Movement` | `` | Ordinary |  |
| `Control` | `Fighting` | `` | Ordinary |  |
| `Control` | `CamSwitch` | `` | Ordinary |  |
| `Control` | `Looking` | `` | Ordinary |  |
| `Control` | `Sneaking` | `` | Ordinary |  |
| `Control` | `Menu` | `` | Ordinary |  |
| `Control` | `Activate` | `` | Ordinary |  |
| `Control` | `Journal` | `` | Ordinary |  |
| `Control` | `Vats` | `` | Ordinary |  |
| `Control` | `Favorites` | `` | Ordinary |  |
| `Control` | `Running` | `` | Ordinary |  |
| `Control` | `Jumping` | `` | Ordinary |  |
| `Control` | `Sprinting` | `` | Ordinary |  |
| `Control` | `ZKey` | `` | Ordinary |  |
| `Control` | `FastTravel` | `` | Ordinary |  |
| `CreatedCell` | `Interior.editor_id` | `String` | Ordinary |  |
| `CreatedCell` | `Exterior.worldspace` | `String` | Ordinary |  |
| `CreatedCell` | `Exterior.grid` | `(i32,i32)` | Ordinary |  |
| `CreatedDeletion` | `Kept` | `` | Ordinary |  |
| `CreatedDeletion` | `WhenAble` | `` | Ordinary |  |
| `CreatedDeletion` | `Deleted` | `` | Ordinary |  |
| `CreatedPlacement` | `cell` | `CreatedCell` | Ordinary |  |
| `CreatedPlacement` | `position_zup` | `[f32;3]` | Ordinary |  |
| `CreatedPlacement` | `rotation_zup` | `[f32;3]` | Ordinary |  |
| `CreatedReference` | `form_id` | `u32` | Runtime-created id | Created-object FormID (`0xFF` slot, `next` low bits); engine-made, no plugin owns it, written raw and never translated. `0` is the null form. |
| `CreatedReference` | `base` | `u32` | Plugin record | Saved through `byroredux_core::stable_form_id`. |
| `CreatedReference` | `level` | `u32` | Ordinary |  |
| `CreatedReference` | `at_reference` | `u32` | Plugin record | Saved through `byroredux_core::stable_form_id`. |
| `CreatedReference` | `placement` | `Option<CreatedPlacement>` | Ordinary |  |
| `CreatedReference` | `deletion` | `CreatedDeletion` | Ordinary |  |
| `CreatedReference` | `instance` | `Option<ItemInstance>` | Ordinary |  |
| `CreatedReferences` | `by_alias` | `HashMap<QuestFormId,HashMap<i32,CreatedReference>>` | Plugin record | Saved through `byroredux_core::stable_form_id`. |
| `CreatedReferences` | `next` | `u32` | Ordinary | Next created-object FormID counter (low 24 bits). |
| `CreatedReferences` | `scripted` | `Vec<CreatedReference>` | Ordinary |  |
| `CreatedReferences` | `scripted_ids` | `ScriptedIds` | Ordinary | Counter shared with the Papyrus VM for `PlaceAtMe` ids. |
| `CrimeEntry` | `knower` | `u32` | Plugin record | Saved through `byroredux_core::stable_form_id`. |
| `CrimeEntry` | `criminal` | `u32` | Plugin record | Saved through `byroredux_core::stable_form_id`. |
| `CrimeEntry` | `kind` | `CrimeKind` | Ordinary |  |
| `CrimeEntry` | `victim` | `u32` | Plugin record | Saved through `byroredux_core::stable_form_id`. |
| `CrimeFactionOverrides` | `set` | `BTreeMap<u32,u32>` | Plugin record | Saved through `byroredux_core::stable_form_id`. |
| `CrimeKind` | `Steal` | `` | Ordinary |  |
| `CrimeKind` | `Pickpocket` | `` | Ordinary |  |
| `CrimeKind` | `Trespass` | `` | Ordinary |  |
| `CrimeKind` | `Attack` | `` | Ordinary |  |
| `CrimeKind` | `Murder` | `` | Ordinary |  |
| `CrimeKnowledge` | `entries` | `BTreeSet<CrimeEntry>` | Ordinary |  |
| `CurrentCellContext` | `cell_editor_id` | `String` | Ordinary | Saved session location/plugin-set metadata text, not a record reference. |
| `CurrentCellContext` | `esm_path` | `String` | Ordinary | Saved session location/plugin-set metadata text, not a record reference. |
| `CurrentCellContext` | `masters` | `Vec<String>` | Ordinary | Saved session location/plugin-set metadata text, not a record reference. |
| `CurrentExteriorContext` | `worldspace_key` | `String` | Ordinary | Saved session location/plugin-set metadata text, not a record reference. |
| `CurrentExteriorContext` | `esm_path` | `String` | Ordinary | Saved session location/plugin-set metadata text, not a record reference. |
| `CurrentExteriorContext` | `masters` | `Vec<String>` | Ordinary | Saved session location/plugin-set metadata text, not a record reference. |
| `CurrentExteriorContext` | `grid` | `(i32,i32)` | Ordinary |  |
| `CurrentExteriorContext` | `radius_load` | `i32` | Ordinary |  |
| `CurrentExteriorContext` | `radius_unload` | `i32` | Ordinary |  |
| `DestructionStates` | `0` | `BTreeMap<u32,ReferenceDestruction>` | Plugin record | Saved through `byroredux_core::stable_form_id`. |
| `DialogueSpokenInfoForms` | `0` | `std::collections::HashSet<(u32,u32)>` | Plugin record | Saved through `byroredux_core::stable_form_id`. |
| `DismemberRecord` | `gone` | `u16` | Ordinary |  |
| `DismemberRecord` | `killing_blow` | `Option<u8>` | Ordinary |  |
| `DistanceTarget` | `Reference.0` | `u32` | Plugin record | Saved through `byroredux_core::stable_form_id`. |
| `DistanceTarget` | `Alias.quest` | `u32` | Plugin record | Saved through `byroredux_core::stable_form_id`. |
| `DistanceTarget` | `Alias.alias` | `i16` | Ordinary |  |
| `DistanceWatch` | `owner` | `u32` | Plugin record | Saved through `byroredux_core::stable_form_id`. |
| `DistanceWatch` | `script` | `String` | Ordinary |  |
| `DistanceWatch` | `a` | `DistanceTarget` | Ordinary |  |
| `DistanceWatch` | `b` | `DistanceTarget` | Ordinary |  |
| `DistanceWatch` | `distance` | `f32` | Ordinary |  |
| `DistanceWatch` | `less` | `bool` | Ordinary |  |
| `DistanceWatches` | `watches` | `Vec<DistanceWatch>` | Ordinary |  |
| `Effect` | `Conditional.guards` | `Vec<FragmentGuard>` | Ordinary |  |
| `Effect` | `Conditional.then_effects` | `Vec<Effect>` | Ordinary |  |
| `Effect` | `Conditional.else_effects` | `Vec<Effect>` | Ordinary |  |
| `Effect` | `SetGlobalValue.global` | `ObjectRef` | Ordinary |  |
| `Effect` | `SetGlobalValue.value` | `ValueExpr` | Ordinary |  |
| `Effect` | `SetStage.quest` | `QuestRef` | Ordinary |  |
| `Effect` | `SetStage.stage` | `u16` | Ordinary |  |
| `Effect` | `StartQuest.quest` | `QuestRef` | Ordinary |  |
| `Effect` | `StopQuest.quest` | `QuestRef` | Ordinary |  |
| `Effect` | `CompleteQuest.quest` | `QuestRef` | Ordinary |  |
| `Effect` | `ResetQuest.quest` | `QuestRef` | Ordinary |  |
| `Effect` | `SetQuestActive.quest` | `QuestRef` | Ordinary |  |
| `Effect` | `SetQuestActive.active` | `bool` | Ordinary |  |
| `Effect` | `SetObjectiveDisplayed.quest` | `QuestRef` | Ordinary |  |
| `Effect` | `SetObjectiveDisplayed.objective` | `i32` | Ordinary |  |
| `Effect` | `SetObjectiveDisplayed.displayed` | `bool` | Ordinary |  |
| `Effect` | `SetObjectiveCompleted.quest` | `QuestRef` | Ordinary |  |
| `Effect` | `SetObjectiveCompleted.objective` | `i32` | Ordinary |  |
| `Effect` | `SetObjectiveCompleted.completed` | `bool` | Ordinary |  |
| `Effect` | `SetObjectiveFailed.quest` | `QuestRef` | Ordinary |  |
| `Effect` | `SetObjectiveFailed.objective` | `i32` | Ordinary |  |
| `Effect` | `SetObjectiveFailed.failed` | `bool` | Ordinary |  |
| `Effect` | `CompleteAllObjectives.quest` | `QuestRef` | Ordinary |  |
| `Effect` | `FailAllObjectives.quest` | `QuestRef` | Ordinary |  |
| `Effect` | `AddItem.container` | `ActorRef` | Ordinary |  |
| `Effect` | `AddItem.item` | `ObjectRef` | Ordinary |  |
| `Effect` | `AddItem.count` | `ItemCount` | Ordinary |  |
| `Effect` | `AddItem.silent` | `bool` | Ordinary |  |
| `Effect` | `EquipItem.actor` | `ActorRef` | Ordinary |  |
| `Effect` | `EquipItem.item` | `ObjectRef` | Ordinary |  |
| `Effect` | `EquipItem.silent` | `bool` | Ordinary |  |
| `Effect` | `EquipItem.left` | `bool` | Ordinary |  |
| `Effect` | `EquipSpell.actor` | `ActorRef` | Ordinary |  |
| `Effect` | `EquipSpell.spell` | `ObjectRef` | Ordinary |  |
| `Effect` | `EquipSpell.left` | `bool` | Ordinary |  |
| `Effect` | `EquipSpell.equip` | `bool` | Ordinary |  |
| `Effect` | `MoveTo.moved` | `ObjectRef` | Ordinary |  |
| `Effect` | `MoveTo.destination` | `ObjectRef` | Ordinary |  |
| `Effect` | `MoveTo.offset` | `[f32;3]` | Ordinary |  |
| `Effect` | `MoveTo.match_rotation` | `bool` | Ordinary |  |
| `Effect` | `MoveToNode.moved` | `ObjectRef` | Ordinary |  |
| `Effect` | `MoveToNode.target` | `ObjectRef` | Ordinary |  |
| `Effect` | `MoveToNode.node` | `String` | Ordinary |  |
| `Effect` | `SetScale.object` | `ObjectRef` | Ordinary |  |
| `Effect` | `SetScale.scale` | `f32` | Ordinary |  |
| `Effect` | `MovePlayerTo.destination` | `ObjectRef` | Ordinary |  |
| `Effect` | `Disable.object` | `ObjectRef` | Ordinary |  |
| `Effect` | `Disable.fade_out` | `bool` | Ordinary |  |
| `Effect` | `Enable.object` | `ObjectRef` | Ordinary |  |
| `Effect` | `Enable.fade_in` | `bool` | Ordinary |  |
| `Effect` | `StartScene.scene` | `ObjectRef` | Ordinary |  |
| `Effect` | `StopScene.scene` | `ObjectRef` | Ordinary |  |
| `Effect` | `Activate.target` | `ObjectRef` | Ordinary |  |
| `Effect` | `Activate.activator` | `Option<ObjectRef>` | Ordinary |  |
| `Effect` | `Activate.native_only` | `bool` | Ordinary |  |
| `Effect` | `SetOpen.target` | `ObjectRef` | Ordinary |  |
| `Effect` | `SetOpen.open` | `bool` | Ordinary |  |
| `Effect` | `SetLocked.target` | `ObjectRef` | Ordinary |  |
| `Effect` | `SetLocked.locked` | `bool` | Ordinary |  |
| `Effect` | `SetLockLevel.target` | `ObjectRef` | Ordinary |  |
| `Effect` | `SetLockLevel.level` | `u8` | Ordinary |  |
| `Effect` | `SetPlayerRestrained.restrained` | `bool` | Ordinary |  |
| `Effect` | `StartPlayerSneaking` | `` | Ordinary |  |
| `Effect` | `SetPlayerControls.enabled` | `bool` | Ordinary |  |
| `Effect` | `SetPlayerControls.selection` | `PlayerControlSelection` | Ordinary |  |
| `Effect` | `SetPlayerAiDriven.ai_driven` | `bool` | Ordinary |  |
| `Effect` | `SetHudCartMode.cart_mode` | `bool` | Ordinary |  |
| `Effect` | `SetInChargen.disable_saving` | `bool` | Ordinary |  |
| `Effect` | `SetInChargen.disable_waiting` | `bool` | Ordinary |  |
| `Effect` | `SetInChargen.show_controls_disabled_message` | `bool` | Ordinary |  |
| `Effect` | `ShowRaceMenu` | `` | Ordinary |  |
| `Effect` | `RequestSave.auto` | `bool` | Ordinary |  |
| `Effect` | `SetEnemy.faction` | `ObjectRef` | Ordinary |  |
| `Effect` | `SetEnemy.other_faction` | `ObjectRef` | Ordinary |  |
| `Effect` | `SetEnemy.self_neutral` | `bool` | Ordinary |  |
| `Effect` | `SetEnemy.other_neutral` | `bool` | Ordinary |  |
| `Effect` | `SetAlly.faction` | `ObjectRef` | Ordinary |  |
| `Effect` | `SetAlly.other_faction` | `ObjectRef` | Ordinary |  |
| `Effect` | `SetAlly.self_friend` | `bool` | Ordinary |  |
| `Effect` | `SetAlly.other_friend` | `bool` | Ordinary |  |
| `Effect` | `StartCombat.actor` | `ActorRef` | Ordinary |  |
| `Effect` | `StartCombat.target` | `ActorRef` | Ordinary |  |
| `Effect` | `SetReferenceVariable.object` | `ObjectRef` | Ordinary |  |
| `Effect` | `SetReferenceVariable.variable` | `String` | Ordinary |  |
| `Effect` | `SetReferenceVariable.value` | `f32` | Ordinary |  |
| `Effect` | `ShowMessage.message` | `ObjectRef` | Ordinary |  |
| `Effect` | `ShowMessage.args` | `Vec<f32>` | Ordinary |  |
| `Effect` | `ShowHelpMessage.message` | `ObjectRef` | Ordinary |  |
| `Effect` | `Notification.text` | `String` | Ordinary |  |
| `Effect` | `PlayBink.file` | `String` | Ordinary |  |
| `Effect` | `PlayBink.interruptable` | `bool` | Ordinary |  |
| `Effect` | `PlayBink.mute_audio` | `bool` | Ordinary |  |
| `Effect` | `PlayBink.pause_music` | `bool` | Ordinary |  |
| `Effect` | `PlayBink.letterbox` | `bool` | Ordinary |  |
| `Effect` | `PlayBink.new_game` | `bool` | Ordinary |  |
| `Effect` | `Interpret.script` | `String` | Ordinary |  |
| `Effect` | `Interpret.function` | `String` | Ordinary |  |
| `Effect` | `Interpret.args` | `Vec<VmStored>` | Ordinary |  |
| `Effect` | `Interpret.resume` | `Option<VmResume>` | Ordinary |  |
| `Effect` | `DeleteWhenAble.object` | `ObjectRef` | Ordinary |  |
| `Effect` | `ShowBarterMenu.vendor` | `ActorRef` | Ordinary |  |
| `Effect` | `ChangeKeyword.object` | `ActorRef` | Ordinary |  |
| `Effect` | `ChangeKeyword.keyword` | `ObjectRef` | Ordinary |  |
| `Effect` | `ChangeKeyword.change` | `crate::keywords::KeywordChange` | Ordinary |  |
| `Effect` | `SetLocal.local` | `String` | Ordinary |  |
| `Effect` | `SetLocal.value` | `ValueExpr` | Ordinary |  |
| `Effect` | `QuestScope.quest` | `QuestRef` | Ordinary |  |
| `Effect` | `QuestScope.effects` | `Vec<Effect>` | Ordinary |  |
| `Effect` | `QuestScope.bindings` | `Vec<(String,String)>` | Ordinary |  |
| `Effect` | `RewardPlayerXp.amount` | `ItemCount` | Ordinary |  |
| `Effect` | `RewardPlayerXp.direct` | `bool` | Ordinary |  |
| `Effect` | `IncrementStat.stat` | `String` | Ordinary |  |
| `Effect` | `IncrementStat.amount` | `i32` | Ordinary |  |
| `Effect` | `AddAchievement.id` | `i32` | Ordinary |  |
| `Effect` | `SetLocationKeywordData.location` | `ObjectRef` | Ordinary |  |
| `Effect` | `SetLocationKeywordData.keyword` | `ObjectRef` | Ordinary |  |
| `Effect` | `SetLocationKeywordData.value` | `ValueExpr` | Ordinary |  |
| `Effect` | `MoveToEditorLocation.moved` | `ObjectRef` | Ordinary |  |
| `Effect` | `MoveToPackageLocation.moved` | `ObjectRef` | Ordinary |  |
| `Effect` | `SetLinkedRef.object` | `ObjectRef` | Ordinary |  |
| `Effect` | `SetLinkedRef.target` | `Option<ObjectRef>` | Ordinary |  |
| `Effect` | `SetLinkedRef.keyword` | `Option<ObjectRef>` | Ordinary |  |
| `Effect` | `DamageActorValue.actor` | `ActorRef` | Ordinary |  |
| `Effect` | `DamageActorValue.actor_value` | `ActorValueArg` | Ordinary |  |
| `Effect` | `DamageActorValue.amount` | `ValueExpr` | Ordinary |  |
| `Effect` | `DamageActorValue.restore` | `bool` | Ordinary |  |
| `Effect` | `SetLocRefType.object` | `ObjectRef` | Ordinary |  |
| `Effect` | `SetLocRefType.ref_type` | `Option<ObjectRef>` | Ordinary |  |
| `Effect` | `AdvanceSkill.skill` | `String` | Ordinary |  |
| `Effect` | `AdvanceSkill.magnitude` | `f32` | Ordinary |  |
| `Effect` | `ObtainWord.word` | `ObjectRef` | Ordinary |  |
| `Effect` | `SetPlayerTeammate.actor` | `ActorRef` | Ordinary |  |
| `Effect` | `SetPlayerTeammate.teammate` | `bool` | Ordinary |  |
| `Effect` | `SetPlayerTeammate.can_do_favor` | `bool` | Ordinary |  |
| `Effect` | `SetDoingFavor.actor` | `ActorRef` | Ordinary |  |
| `Effect` | `SetDoingFavor.doing` | `bool` | Ordinary |  |
| `Effect` | `PlayerCaps.delta` | `i32` | Ordinary |  |
| `Effect` | `PlayerCaps.silent` | `bool` | Ordinary |  |
| `Effect` | `SetRelationshipRank.actor` | `ActorRef` | Ordinary |  |
| `Effect` | `SetRelationshipRank.other` | `ActorRef` | Ordinary |  |
| `Effect` | `SetRelationshipRank.rank` | `i8` | Ordinary |  |
| `Effect` | `Kill.actor` | `ActorRef` | Ordinary |  |
| `Effect` | `Kill.killer` | `Option<ActorRef>` | Ordinary |  |
| `Effect` | `Kill.silent` | `bool` | Ordinary |  |
| `Effect` | `StopCombat.actor` | `ActorRef` | Ordinary |  |
| `Effect` | `SetCrimeFaction.actor` | `ActorRef` | Ordinary |  |
| `Effect` | `SetCrimeFaction.faction` | `Option<ObjectRef>` | Ordinary |  |
| `Effect` | `StopCombatAlarm.actor` | `ActorRef` | Ordinary |  |
| `Effect` | `SetUnconscious.actor` | `ActorRef` | Ordinary |  |
| `Effect` | `SetUnconscious.unconscious` | `bool` | Ordinary |  |
| `Effect` | `SetRestrained.actor` | `ActorRef` | Ordinary |  |
| `Effect` | `SetRestrained.restrained` | `bool` | Ordinary |  |
| `Effect` | `SetGhost.actor` | `ActorRef` | Ordinary |  |
| `Effect` | `SetGhost.ghost` | `bool` | Ordinary |  |
| `Effect` | `SetNotShowOnStealthMeter.actor` | `ActorRef` | Ordinary |  |
| `Effect` | `SetNotShowOnStealthMeter.not_shown` | `bool` | Ordinary |  |
| `Effect` | `AddSpell.actor` | `ActorRef` | Ordinary |  |
| `Effect` | `AddSpell.spell` | `ObjectRef` | Ordinary |  |
| `Effect` | `RemoveSpell.actor` | `ActorRef` | Ordinary |  |
| `Effect` | `RemoveSpell.spell` | `ObjectRef` | Ordinary |  |
| `Effect` | `AddRaceSpells.actor` | `ActorRef` | Ordinary |  |
| `Effect` | `RemoveRaceSpells.actor` | `ActorRef` | Ordinary |  |
| `Effect` | `PlayIdle.actor` | `ActorRef` | Ordinary |  |
| `Effect` | `PlayIdle.idle` | `ObjectRef` | Ordinary |  |
| `Effect` | `SetVehicle.actor` | `ActorRef` | Ordinary |  |
| `Effect` | `SetVehicle.vehicle` | `Option<ObjectRef>` | Ordinary |  |
| `Effect` | `TetherToHorse.cart` | `ObjectRef` | Ordinary |  |
| `Effect` | `TetherToHorse.horse` | `ObjectRef` | Ordinary |  |
| `Effect` | `SetMotionType.target` | `ObjectRef` | Ordinary |  |
| `Effect` | `SetMotionType.motion_type` | `MotionType` | Ordinary |  |
| `Effect` | `SetMotionType.allow_activate` | `bool` | Ordinary |  |
| `Effect` | `SetSittingRotation.degrees` | `f32` | Ordinary |  |
| `Effect` | `ExitCart.actor` | `ObjectRef` | Ordinary |  |
| `Effect` | `ExitCart.seat` | `u8` | Ordinary |  |
| `Effect` | `RegisterPlayerAnimationEvent.event` | `CinematicAnimationEvent` | Ordinary |  |
| `Effect` | `EvaluatePackage.actor` | `ActorRef` | Ordinary |  |
| `Effect` | `Wait.seconds` | `f32` | Ordinary |  |
| `Effect` | `WaitForActors3DLoaded.actors` | `Vec<ActorRef>` | Ordinary |  |
| `Effect` | `WaitForActors3DLoaded.poll_seconds` | `f32` | Ordinary |  |
| `Effect` | `WaitWhile.guards` | `Vec<FragmentGuard>` | Ordinary |  |
| `Effect` | `WaitWhile.poll_seconds` | `f32` | Ordinary |  |
| `Effect` | `RemoveItem.container` | `ActorRef` | Ordinary |  |
| `Effect` | `RemoveItem.item` | `ObjectRef` | Ordinary |  |
| `Effect` | `RemoveItem.count` | `ItemCount` | Ordinary |  |
| `Effect` | `RemoveItem.destination` | `Option<ActorRef>` | Ordinary |  |
| `Effect` | `ModQuestVariable.quest` | `QuestRef` | Ordinary |  |
| `Effect` | `ModQuestVariable.variable` | `String` | Ordinary |  |
| `Effect` | `ModQuestVariable.delta` | `f32` | Ordinary |  |
| `Effect` | `CopyQuestVariable.quest` | `QuestRef` | Ordinary |  |
| `Effect` | `CopyQuestVariable.from` | `String` | Ordinary |  |
| `Effect` | `CopyQuestVariable.to` | `String` | Ordinary |  |
| `Effect` | `SetQuestVariable.quest` | `QuestRef` | Ordinary |  |
| `Effect` | `SetQuestVariable.variable` | `String` | Ordinary |  |
| `Effect` | `SetQuestVariable.value` | `f32` | Ordinary |  |
| `Effect` | `ChangeFaction.actor` | `ActorRef` | Ordinary |  |
| `Effect` | `ChangeFaction.faction` | `ObjectRef` | Ordinary |  |
| `Effect` | `ChangeFaction.change` | `crate::FactionChange` | Ordinary |  |
| `Effect` | `SetActorValue.actor` | `ActorRef` | Ordinary |  |
| `Effect` | `SetActorValue.actor_value` | `ObjectRef` | Ordinary |  |
| `Effect` | `SetActorValue.value` | `ValueExpr` | Ordinary |  |
| `Effect` | `AddToMap.marker` | `ObjectRef` | Ordinary |  |
| `Effect` | `AddToMap.fast_travel` | `bool` | Ordinary |  |
| `Effect` | `SetLocationCleared.location` | `ObjectRef` | Ordinary |  |
| `Effect` | `SetLocationCleared.cleared` | `bool` | Ordinary |  |
| `Effect` | `SetBaseProtection.base` | `ActorBaseRef` | Ordinary |  |
| `Effect` | `SetBaseProtection.protected` | `bool` | Ordinary |  |
| `Effect` | `SetBaseProtection.value` | `bool` | Ordinary |  |
| `Effect` | `SendStoryEvent.keyword` | `ObjectRef` | Ordinary |  |
| `Effect` | `SendStoryEvent.location` | `Option<ObjectRef>` | Ordinary |  |
| `Effect` | `SendStoryEvent.references` | `[Option<ActorRef>;2]` | Ordinary |  |
| `Effect` | `SendStoryEvent.values` | `[i32;2]` | Ordinary |  |
| `Effect` | `BlockActivation.object` | `ObjectRef` | Ordinary |  |
| `Effect` | `BlockActivation.blocked` | `bool` | Ordinary |  |
| `Effect` | `SetActorValueNamed.actor` | `ActorRef` | Ordinary |  |
| `Effect` | `SetActorValueNamed.name` | `String` | Ordinary |  |
| `Effect` | `SetActorValueNamed.value` | `ValueExpr` | Ordinary |  |
| `Effect` | `ForceAlias.alias` | `ObjectRef` | Ordinary |  |
| `Effect` | `ForceAlias.target` | `Option<ActorRef>` | Ordinary |  |
| `Effect` | `ForceLocationTo.alias` | `ObjectRef` | Ordinary |  |
| `Effect` | `ForceLocationTo.location` | `ObjectRef` | Ordinary |  |
| `Effect` | `ChangePerk.actor` | `ActorRef` | Ordinary |  |
| `Effect` | `ChangePerk.perk` | `ObjectRef` | Ordinary |  |
| `Effect` | `ChangePerk.add` | `bool` | Ordinary |  |
| `Effect` | `ProviderCall.0` | `FragmentProviderCall` | Ordinary |  |
| `Effect` | `ShowAppearanceMenu.mode` | `u8` | Ordinary |  |
| `EffectFalloff` | `start_angle` | `f32` | Ordinary |  |
| `EffectFalloff` | `stop_angle` | `f32` | Ordinary |  |
| `EffectFalloff` | `start_opacity` | `f32` | Ordinary |  |
| `EffectFalloff` | `stop_opacity` | `f32` | Ordinary |  |
| `EffectFalloff` | `soft_falloff_depth` | `f32` | Ordinary |  |
| `EmissiveSource` | `None` | `` | Ordinary |  |
| `EmissiveSource` | `Material` | `` | Ordinary |  |
| `EmissiveSource` | `Lighting` | `` | Ordinary |  |
| `EmissiveSource` | `Effect` | `` | Ordinary |  |
| `Emitter` | `kind` | `EmitterKind` | Ordinary |  |
| `Emitter` | `radiant_intensity` | `RadiantIntensityRgb` | Ordinary |  |
| `Emitter` | `range` | `Meters` | Ordinary |  |
| `Emitter` | `source_radius` | `Meters` | Ordinary |  |
| `Emitter` | `direction` | `[f32;3]` | Ordinary |  |
| `Emitter` | `outer_cone_cos` | `f32` | Ordinary |  |
| `Emitter` | `falloff_exponent` | `f32` | Ordinary |  |
| `Emitter` | `attenuation` | `AttenuationModel` | Ordinary |  |
| `Emitter` | `visibility` | `VisibilityMask` | Ordinary |  |
| `EmitterKind` | `Point` | `` | Ordinary |  |
| `EmitterKind` | `Spot` | `` | Ordinary |  |
| `EmitterKind` | `Directional` | `` | Ordinary |  |
| `EmitterKind` | `Ambient` | `` | Ordinary |  |
| `EntityRef` | `world_generation` | `NonZeroU64` | Entity handle | Opaque `EntityRef` handle component (session-local; scoped to a world generation). |
| `EntityRef` | `object` | `NonZeroU64` | Entity handle | Opaque `EntityRef` handle component (session-local; scoped to a world generation). |
| `Entry` | `progress` | `u32` | Ordinary |  |
| `Entry` | `baseline` | `i32` | Ordinary |  |
| `Entry` | `completions` | `u32` | Ordinary |  |
| `Entry` | `unlocked` | `bool` | Ordinary |  |
| `Entry` | `recurring_removed` | `bool` | Ordinary |  |
| `EquipmentSlots` | `occupants` | `[Option<InventoryIndex>;MAX_BIPED_SLOTS]` | Pool index | Array of `Option<InventoryIndex>` saved as a sequence of pool indices. |
| `EquipmentSlots` | `weapon` | `Option<InventoryIndex>` | Pool index | Wielded weapon row index into the saved `Inventory.items` (or `None`). |
| `EquipmentSlots` | `left_hand` | `Option<InventoryIndex>` | Pool index | Left-hand one-handed weapon row index into `Inventory.items` (or `None`). |
| `EquipmentSlots` | `left_spell` | `Option<u32>` | Plugin record | Saved through `byroredux_core::stable_form_id`. |
| `EquipmentSlots` | `right_spell` | `Option<u32>` | Plugin record | Saved through `byroredux_core::stable_form_id`. |
| `EquippedAmmo` | `0` | `Option<u32>` | Plugin record | Saved through `byroredux_core::stable_form_id`. |
| `EquippedWeapon` | `inventory_index` | `InventoryIndex` | Pool index | Row index into the saved `Inventory.items`. |
| `EquippedWeapon` | `base_form_id` | `u32` | Plugin record | Saved through `byroredux_core::stable_form_id`. |
| `EquippedWeapon` | `damage` | `f32` | Ordinary |  |
| `EquippedWeapon` | `reach` | `f32` | Ordinary |  |
| `EquippedWeapon` | `speed` | `f32` | Ordinary |  |
| `EscortState` | `target_entity` | `Option<EntityId>` | Entity handle | ECS `EntityId`/`EntityRef` handle; session-local, not a FormID. |
| `EscortState` | `destination` | `Option<Vec3>` | Ordinary |  |
| `EventRegistration` | `owner` | `u32` | Plugin record | Saved through `byroredux_core::stable_form_id`. |
| `EventRegistration` | `script` | `String` | Ordinary |  |
| `EventRegistration` | `sender` | `super::DistanceTarget` | Ordinary |  |
| `EventRegistration` | `event` | `String` | Ordinary |  |
| `EventRegistration` | `remote` | `bool` | Ordinary |  |
| `EventRegistrations` | `entries` | `Vec<EventRegistration>` | Ordinary |  |
| `FactionChange` | `Add` | `` | Ordinary |  |
| `FactionChange` | `Remove` | `` | Ordinary |  |
| `FactionChange` | `SetRank.0` | `i8` | Ordinary |  |
| `FactionChange` | `RemoveAll` | `` | Ordinary |  |
| `FactionCrimeGold` | `by_faction` | `BTreeMap<u32,(i32,i32)>` | Plugin record | Saved through `byroredux_core::stable_form_id`. |
| `FactionFlag` | `Murder` | `` | Ordinary |  |
| `FactionFlag` | `Steal` | `` | Ordinary |  |
| `FactionFlag` | `Attack` | `` | Ordinary |  |
| `FactionFlag` | `Expelled` | `` | Ordinary |  |
| `FactionFlag` | `Enemy` | `` | Ordinary |  |
| `FactionReactionOverride` | `faction` | `FormRef` | Plugin record | Durable plugin-record identity type. |
| `FactionReactionOverride` | `other_faction` | `FormRef` | Plugin record | Durable plugin-record identity type. |
| `FactionReactionOverride` | `reaction` | `u32` | Ordinary |  |
| `FactionRelations` | `overrides` | `Vec<FactionReactionOverride>` | Ordinary |  |
| `FactionReputation` | `entries` | `Vec<FactionStanding>` | Ordinary |  |
| `FactionStanding` | `repu_form_id` | `u32` | Plugin record | Saved through `byroredux_core::stable_form_id`. |
| `FactionStanding` | `fame` | `u16` | Ordinary |  |
| `FactionStanding` | `infamy` | `u16` | Ordinary |  |
| `FollowState` | `target_entity` | `Option<EntityId>` | Entity handle | ECS `EntityId`/`EntityRef` handle; session-local, not a FormID. |
| `FollowerFlag` | `Teammate` | `` | Ordinary |  |
| `FollowerFlag` | `DoingFavor` | `` | Ordinary |  |
| `FollowerFlags` | `teammate` | `bool` | Ordinary |  |
| `FollowerFlags` | `can_do_favor` | `bool` | Ordinary |  |
| `FollowerFlags` | `doing_favor` | `bool` | Ordinary |  |
| `FollowerState` | `actors` | `HashMap<u32,FollowerFlags>` | Plugin record | Saved through `byroredux_core::stable_form_id`. |
| `ForcedWeather` | `weather` | `Option<u32>` | Plugin record | Saved through `byroredux_core::stable_form_id`. |
| `ForcedWeather` | `locked` | `bool` | Ordinary |  |
| `FormIdPair` | `plugin` | `PluginId` | Plugin record | Durable plugin-record identity type. |
| `FormIdPair` | `local` | `LocalFormId` | Plugin record | Durable plugin-record identity type. |
| `FormListAdditions` | `added` | `std::collections::BTreeMap<u32,Vec<u32>>` | Plugin record | Saved through `byroredux_core::stable_form_id`. |
| `FormRef` | `source` | `[u8;16]` | Plugin record | Durable `FormRef` identity component (plugin UUID bytes / local id); independent of load order. |
| `FormRef` | `local` | `u32` | Plugin record | Durable `FormRef` identity component (plugin UUID bytes / local id); independent of load order. |
| `FragmentExecutionQueue` | `pending` | `Vec<PendingFragmentExecution>` | Ordinary |  |
| `FragmentGuard` | `StageDone.quest` | `QuestRef` | Ordinary |  |
| `FragmentGuard` | `StageDone.stage` | `u16` | Ordinary |  |
| `FragmentGuard` | `StageDone.done` | `bool` | Ordinary |  |
| `FragmentGuard` | `QuestRunning.quest` | `QuestRef` | Ordinary |  |
| `FragmentGuard` | `QuestRunning.running` | `bool` | Ordinary |  |
| `FragmentGuard` | `Stage.quest` | `QuestRef` | Ordinary |  |
| `FragmentGuard` | `Stage.comparison` | `GuardComparison` | Ordinary |  |
| `FragmentGuard` | `Stage.value` | `f32` | Ordinary |  |
| `FragmentGuard` | `ObjectiveDisplayed.quest` | `QuestRef` | Ordinary |  |
| `FragmentGuard` | `ObjectiveDisplayed.objective` | `i32` | Ordinary |  |
| `FragmentGuard` | `ObjectiveDisplayed.expected` | `bool` | Ordinary |  |
| `FragmentGuard` | `ObjectiveCompleted.quest` | `QuestRef` | Ordinary |  |
| `FragmentGuard` | `ObjectiveCompleted.objective` | `i32` | Ordinary |  |
| `FragmentGuard` | `ObjectiveCompleted.expected` | `bool` | Ordinary |  |
| `FragmentGuard` | `Global.global` | `ObjectRef` | Ordinary |  |
| `FragmentGuard` | `Global.comparison` | `GuardComparison` | Ordinary |  |
| `FragmentGuard` | `Global.value` | `f32` | Ordinary |  |
| `FragmentGuard` | `QuestVariable.quest` | `QuestRef` | Ordinary |  |
| `FragmentGuard` | `QuestVariable.variable` | `String` | Ordinary |  |
| `FragmentGuard` | `QuestVariable.comparison` | `GuardComparison` | Ordinary |  |
| `FragmentGuard` | `QuestVariable.value` | `f32` | Ordinary |  |
| `FragmentGuard` | `Any.0` | `Vec<Vec<FragmentGuard>>` | Ordinary |  |
| `FragmentGuard` | `Compare.left` | `ValueExpr` | Ordinary |  |
| `FragmentGuard` | `Compare.comparison` | `GuardComparison` | Ordinary |  |
| `FragmentGuard` | `Compare.right` | `ValueExpr` | Ordinary |  |
| `FragmentGuard` | `ActorDead.actor` | `ActorRef` | Ordinary |  |
| `FragmentGuard` | `ActorDead.dead` | `bool` | Ordinary |  |
| `FragmentGuard` | `HasPerk.actor` | `ActorRef` | Ordinary |  |
| `FragmentGuard` | `HasPerk.perk` | `ObjectRef` | Ordinary |  |
| `FragmentGuard` | `HasPerk.expected` | `bool` | Ordinary |  |
| `FragmentGuard` | `ItemCount.container` | `ActorRef` | Ordinary |  |
| `FragmentGuard` | `ItemCount.item` | `ObjectRef` | Ordinary |  |
| `FragmentGuard` | `ItemCount.comparison` | `GuardComparison` | Ordinary |  |
| `FragmentGuard` | `ItemCount.value` | `f32` | Ordinary |  |
| `FragmentGuard` | `QuestCompleted.quest` | `QuestRef` | Ordinary |  |
| `FragmentGuard` | `QuestCompleted.completed` | `bool` | Ordinary |  |
| `FragmentGuard` | `ScenePlaying.scene` | `ObjectRef` | Ordinary |  |
| `FragmentGuard` | `ScenePlaying.playing` | `bool` | Ordinary |  |
| `FragmentGuard` | `MapMarkerVisible.marker` | `ObjectRef` | Ordinary |  |
| `FragmentGuard` | `MapMarkerVisible.expected` | `bool` | Ordinary |  |
| `FragmentGuard` | `MapMarkerFastTravel.marker` | `ObjectRef` | Ordinary |  |
| `FragmentGuard` | `MapMarkerFastTravel.expected` | `bool` | Ordinary |  |
| `FragmentGuard` | `LocationCleared.location` | `ObjectRef` | Ordinary |  |
| `FragmentGuard` | `LocationCleared.expected` | `bool` | Ordinary |  |
| `FragmentGuard` | `ActorBleedingOut.actor` | `ActorRef` | Ordinary |  |
| `FragmentGuard` | `ActorBleedingOut.expected` | `bool` | Ordinary |  |
| `FragmentGuard` | `ActorInCombat.actor` | `ActorRef` | Ordinary |  |
| `FragmentGuard` | `ActorInCombat.expected` | `bool` | Ordinary |  |
| `FragmentGuard` | `ActorFollower.actor` | `ActorRef` | Ordinary |  |
| `FragmentGuard` | `ActorFollower.flag` | `crate::FollowerFlag` | Ordinary |  |
| `FragmentGuard` | `ActorFollower.expected` | `bool` | Ordinary |  |
| `FragmentGuard` | `ReferenceEnabled.object` | `ObjectRef` | Ordinary |  |
| `FragmentGuard` | `ReferenceEnabled.expected` | `bool` | Ordinary |  |
| `FragmentGuard` | `InFaction.actor` | `ActorRef` | Ordinary |  |
| `FragmentGuard` | `InFaction.faction` | `ObjectRef` | Ordinary |  |
| `FragmentGuard` | `InFaction.expected` | `bool` | Ordinary |  |
| `FragmentGuard` | `Loaded3D.object` | `ObjectRef` | Ordinary |  |
| `FragmentGuard` | `Loaded3D.expected` | `bool` | Ordinary |  |
| `FragmentGuard` | `HasLocRefType.actor` | `ActorRef` | Ordinary |  |
| `FragmentGuard` | `HasLocRefType.ref_type` | `ObjectRef` | Ordinary |  |
| `FragmentGuard` | `HasLocRefType.expected` | `bool` | Ordinary |  |
| `FragmentGuard` | `RelationshipRank.actor` | `ActorRef` | Ordinary |  |
| `FragmentGuard` | `RelationshipRank.other` | `ActorRef` | Ordinary |  |
| `FragmentGuard` | `RelationshipRank.comparison` | `GuardComparison` | Ordinary |  |
| `FragmentGuard` | `RelationshipRank.value` | `f32` | Ordinary |  |
| `FragmentGuard` | `Distance.from` | `ActorRef` | Ordinary |  |
| `FragmentGuard` | `Distance.to` | `ActorRef` | Ordinary |  |
| `FragmentGuard` | `Distance.comparison` | `GuardComparison` | Ordinary |  |
| `FragmentGuard` | `Distance.value` | `f32` | Ordinary |  |
| `FragmentGuard` | `ActorEssential.actor` | `ActorRef` | Ordinary |  |
| `FragmentGuard` | `ActorEssential.expected` | `bool` | Ordinary |  |
| `FragmentGuard` | `LocationKeyword.actor` | `ActorRef` | Ordinary |  |
| `FragmentGuard` | `LocationKeyword.keyword` | `ObjectRef` | Ordinary |  |
| `FragmentGuard` | `LocationKeyword.expected` | `bool` | Ordinary |  |
| `FragmentGuard` | `HasKeyword.object` | `ActorRef` | Ordinary |  |
| `FragmentGuard` | `HasKeyword.keyword` | `ObjectRef` | Ordinary |  |
| `FragmentGuard` | `HasKeyword.expected` | `bool` | Ordinary |  |
| `FragmentGuard` | `SameReference.left` | `ActorRef` | Ordinary |  |
| `FragmentGuard` | `SameReference.right` | `Option<ActorRef>` | Ordinary |  |
| `FragmentGuard` | `SameReference.expected` | `bool` | Ordinary |  |
| `FragmentGuard` | `ActorSneaking.actor` | `ActorRef` | Ordinary |  |
| `FragmentGuard` | `ActorSneaking.expected` | `bool` | Ordinary |  |
| `FragmentGuard` | `DetectedBy.actor` | `ActorRef` | Ordinary |  |
| `FragmentGuard` | `DetectedBy.detector` | `ActorRef` | Ordinary |  |
| `FragmentGuard` | `DetectedBy.expected` | `bool` | Ordinary |  |
| `FragmentProviderCall` | `route` | `String` | Ordinary |  |
| `FragmentProviderCall` | `arguments` | `Vec<byroredux_sdk::script_function::ScriptValue>` | Ordinary |  |
| `FragmentProviderCall` | `principal` | `Option<byroredux_sdk::identity::PrincipalId>` | Ordinary |  |
| `FragmentResumeCondition` | `DelayElapsed` | `` | Ordinary |  |
| `FragmentResumeCondition` | `MovieEnded` | `` | Ordinary |  |
| `FragmentResumeCondition` | `MessageAnswered.ticket` | `u32` | Ordinary | Session message ticket; a load drops the box and the run resumes with default 0. |
| `FragmentResumeCondition` | `GameTimeReached.hours` | `f64` | Ordinary |  |
| `FragmentResumeCondition` | `Actors3DLoaded.actors` | `Vec<ActorRef>` | Ordinary |  |
| `FragmentResumeCondition` | `Actors3DLoaded.poll_seconds` | `f32` | Ordinary |  |
| `FragmentResumeCondition` | `Actors3DLoaded.elapsed_seconds` | `f32` | Ordinary |  |
| `GameTimeRes` | `day` | `u64` | Ordinary |  |
| `GameTimeRes` | `hour` | `f32` | Ordinary |  |
| `GameTimeRes` | `time_scale` | `f32` | Ordinary |  |
| `GameTimeRes` | `resume_time_scale` | `f32` | Ordinary |  |
| `Globals` | `0` | `HashMap<u32,f32>` | Plugin record | Saved through `byroredux_core::stable_form_id`. |
| `GuardComparison` | `Eq` | `` | Ordinary |  |
| `GuardComparison` | `Ne` | `` | Ordinary |  |
| `GuardComparison` | `Lt` | `` | Ordinary |  |
| `GuardComparison` | `Le` | `` | Ordinary |  |
| `GuardComparison` | `Gt` | `` | Ordinary |  |
| `GuardComparison` | `Ge` | `` | Ordinary |  |
| `GuardState` | `anchor` | `Vec3` | Ordinary |  |
| `HairClass` | `Surface` | `` | Ordinary |  |
| `HairClass` | `Fibre.0` | `HairSignal` | Ordinary |  |
| `HairClass` | `Withheld.0` | `HairSignal` | Ordinary |  |
| `HairClass` | `Withheld.1` | `HairWithheld` | Ordinary |  |
| `HairSignal` | `HairTintShader` | `` | Ordinary |  |
| `HairSignal` | `FalloutHairFlag` | `` | Ordinary |  |
| `HairSignal` | `Console` | `` | Ordinary |  |
| `HairWithheld` | `MaterialFileHairOff` | `` | Ordinary |  |
| `HairWithheld` | `ArmorTexture` | `` | Ordinary |  |
| `HardcoreMode` | `enabled` | `bool` | Ordinary |  |
| `HashedEntry` | `name` | `String` | Ordinary | Plugin file name/key text (plugin identity metadata, not a record reference). |
| `HashedEntry` | `content_hash` | `u64` | Ordinary | Plugin file content hash (plugin identity metadata, not a record reference). |
| `HitAggressor` | `Target.0` | `DistanceTarget` | Ordinary |  |
| `HitAggressor` | `Faction.0` | `u32` | Plugin record | Saved through `byroredux_core::stable_form_id`. |
| `HitFilter` | `aggressor` | `Option<HitAggressor>` | Ordinary |  |
| `HitFilter` | `power` | `i32` | Ordinary |  |
| `HitFilter` | `sneak` | `i32` | Ordinary |  |
| `HitFilter` | `bash` | `i32` | Ordinary |  |
| `HitFilter` | `block` | `i32` | Ordinary |  |
| `HitFilter` | `invert` | `bool` | Ordinary |  |
| `HitRegistration` | `owner` | `u32` | Plugin record | Saved through `byroredux_core::stable_form_id`. |
| `HitRegistration` | `script` | `String` | Ordinary |  |
| `HitRegistration` | `target` | `DistanceTarget` | Ordinary |  |
| `HitRegistration` | `filter` | `HitFilter` | Ordinary |  |
| `HitRegistrations` | `entries` | `Vec<HitRegistration>` | Ordinary |  |
| `HorseTetherState` | `horse` | `EntityId` | Entity handle | ECS `EntityId`/`EntityRef` handle; session-local, not a FormID. |
| `HorseTetherState` | `horse_local_translation` | `Vec3` | Ordinary |  |
| `HorseTetherState` | `horse_local_rotation` | `Quat` | Ordinary |  |
| `HorseTetherState` | `route_target_form_id` | `Option<u32>` | Plugin record | Saved through `byroredux_core::stable_form_id`. |
| `ImadColorKey` | `time` | `f32` | Ordinary |  |
| `ImadColorKey` | `color` | `[f32;4]` | Ordinary |  |
| `ImadRecord` | `form_id` | `u32` | Plugin record | Saved through `byroredux_core::stable_form_id`. |
| `ImadRecord` | `editor_id` | `String` | Ordinary |  |
| `ImadRecord` | `flags` | `u32` | Ordinary |  |
| `ImadRecord` | `duration_seconds` | `f32` | Ordinary |  |
| `ImadRecord` | `radial_blur_center` | `[f32;2]` | Ordinary |  |
| `ImadRecord` | `blur_radius` | `Vec<ImadScalarKey>` | Ordinary |  |
| `ImadRecord` | `double_vision_strength` | `Vec<ImadScalarKey>` | Ordinary |  |
| `ImadRecord` | `tint_color` | `Vec<ImadColorKey>` | Ordinary |  |
| `ImadRecord` | `fade_color` | `Vec<ImadColorKey>` | Ordinary |  |
| `ImadRecord` | `radial_blur_strength` | `Vec<ImadScalarKey>` | Ordinary |  |
| `ImadRecord` | `radial_blur_ramp_up` | `Vec<ImadScalarKey>` | Ordinary |  |
| `ImadRecord` | `radial_blur_start` | `Vec<ImadScalarKey>` | Ordinary |  |
| `ImadRecord` | `radial_blur_ramp_down` | `Vec<ImadScalarKey>` | Ordinary |  |
| `ImadRecord` | `radial_blur_down_start` | `Vec<ImadScalarKey>` | Ordinary |  |
| `ImadRecord` | `motion_blur_strength` | `Vec<ImadScalarKey>` | Ordinary |  |
| `ImadRecord` | `saturation_mult` | `Vec<ImadScalarKey>` | Ordinary |  |
| `ImadRecord` | `saturation_add` | `Vec<ImadScalarKey>` | Ordinary |  |
| `ImadRecord` | `brightness_mult` | `Vec<ImadScalarKey>` | Ordinary |  |
| `ImadRecord` | `brightness_add` | `Vec<ImadScalarKey>` | Ordinary |  |
| `ImadRecord` | `contrast_mult` | `Vec<ImadScalarKey>` | Ordinary |  |
| `ImadRecord` | `contrast_add` | `Vec<ImadScalarKey>` | Ordinary |  |
| `ImadScalarKey` | `time` | `f32` | Ordinary |  |
| `ImadScalarKey` | `value` | `f32` | Ordinary |  |
| `ImageSpaceModifier` | `blur_radius_pixels` | `f32` | Ordinary |  |
| `ImageSpaceModifier` | `double_vision_strength` | `f32` | Ordinary |  |
| `ImageSpaceModifier` | `motion_blur_strength` | `f32` | Ordinary |  |
| `ImageSpaceModifier` | `radial_blur_strength` | `f32` | Ordinary |  |
| `ImageSpaceModifier` | `radial_blur_ramp_up` | `f32` | Ordinary |  |
| `ImageSpaceModifier` | `radial_blur_start` | `f32` | Ordinary |  |
| `ImageSpaceModifier` | `radial_blur_ramp_down` | `f32` | Ordinary |  |
| `ImageSpaceModifier` | `radial_blur_down_start` | `f32` | Ordinary |  |
| `ImageSpaceModifier` | `radial_blur_center` | `[f32;2]` | Ordinary |  |
| `ImageSpaceModifier` | `saturation` | `f32` | Ordinary |  |
| `ImageSpaceModifier` | `brightness` | `f32` | Ordinary |  |
| `ImageSpaceModifier` | `contrast` | `f32` | Ordinary |  |
| `ImageSpaceModifier` | `tint_color` | `[f32;4]` | Ordinary |  |
| `ImageSpaceModifier` | `fade_color` | `[f32;4]` | Ordinary |  |
| `ImageSpaceModifierApplication` | `form_id` | `u32` | Plugin record | Saved through `byroredux_core::stable_form_id`. |
| `ImageSpaceModifierApplication` | `strength` | `f32` | Ordinary |  |
| `InputBinding` | `Key.0` | `i32` | Ordinary |  |
| `InputBinding` | `Control.0` | `String` | Ordinary |  |
| `InputBinding` | `Menu.0` | `String` | Ordinary |  |
| `InputEventRegistration` | `owner` | `u32` | Plugin record | Saved through `byroredux_core::stable_form_id`. |
| `InputEventRegistration` | `script` | `Option<String>` | Ordinary |  |
| `InputEventRegistration` | `binding` | `InputBinding` | Ordinary |  |
| `InputEventRegistrations` | `entries` | `Vec<InputEventRegistration>` | Ordinary |  |
| `InputLayers` | `next` | `u32` | Ordinary | Next input-layer handle counter; handles start at 1. |
| `InputLayers` | `layers` | `BTreeMap<u32,BTreeSet<Control>>` | Pool index | Live input layers keyed by runtime-created layer handle; `0` is never a handle. |
| `Inventory` | `items` | `Vec<ItemStack>` | Ordinary |  |
| `InventoryIndex` | `0` | `u32` | Pool index | Row index into the saved `Inventory.items` vector. |
| `ItemCount` | `Literal.0` | `u32` | Ordinary |  |
| `ItemCount` | `Global.0` | `ObjectRef` | Ordinary |  |
| `ItemCount` | `Value.0` | `ValueExpr` | Ordinary |  |
| `ItemInstance` | `quality` | `u8` | Ordinary |  |
| `ItemInstance` | `condition` | `Option<f32>` | Ordinary |  |
| `ItemInstance` | `mods` | `Vec<u32>` | Plugin record | Saved through `byroredux_core::stable_form_id`. |
| `ItemInstanceId` | `0` | `NonZeroU32` | Pool index | Non-zero slot in the saved `ItemInstancePool`; `0` is the reserved absent sentinel (`NonZeroU32`/`Option`). |
| `ItemInstancePool` | `instances` | `Vec<Option<ItemInstance>>` | Pool index | Saved item-instance table; index 0 is the reserved sentinel slot (`None`). |
| `ItemInstancePool` | `free` | `Vec<u32>` | Pool index | Reusable slots of the saved `ItemInstancePool`; never contains slot 0. |
| `ItemStack` | `base_form_id` | `u32` | Plugin record | Saved through `byroredux_core::stable_form_id`. |
| `ItemStack` | `count` | `u32` | Ordinary |  |
| `ItemStack` | `instance` | `Option<ItemInstanceId>` | Pool index | Slot in the saved `ItemInstancePool`; `None` for a plain stack. |
| `JailSentence` | `exit_marker` | `u32` | Plugin record | Saved through `byroredux_core::stable_form_id`. |
| `JailSentence` | `days` | `f32` | Ordinary |  |
| `JcHeap` | `next` | `i32` | Ordinary | Next JContainers object handle counter. |
| `JcHeap` | `objects` | `BTreeMap<i32,JcObject>` | Pool index | JContainers objects keyed by their runtime-created handle; restored with the heap. |
| `JcHeap` | `retains` | `BTreeMap<i32,Retention>` | Pool index | Retain counts keyed by JContainers handle. |
| `JcHeap` | `jdb` | `i32` | Pool index | `JDB` root-map handle; `0` until first used (null handle). |
| `JcObject` | `Array.0` | `Vec<JcValue>` | Ordinary |  |
| `JcObject` | `Map.0` | `BTreeMap<String,(String,JcValue)>` | Ordinary |  |
| `JcObject` | `FormMap.0` | `FormKeyed` | Ordinary |  |
| `JcObject` | `IntMap.0` | `BTreeMap<i32,JcValue>` | Ordinary | JContainers integer map: script-chosen i32 keys, not handles. |
| `JcValue` | `None` | `` | Sentinel or null | Explicit null/empty value variant; written as the variant, never a form. |
| `JcValue` | `Int.0` | `i32` | Ordinary |  |
| `JcValue` | `Float.0` | `f32` | Ordinary |  |
| `JcValue` | `Str.0` | `String` | Ordinary |  |
| `JcValue` | `Form.0` | `FormRef` | Plugin record | Durable plugin-record identity type. |
| `JcValue` | `Object.0` | `i32` | Pool index | JContainers object handle; `0` is the absent handle sentinel. |
| `Journey` | `destination` | `u32` | Plugin record | Saved through `byroredux_core::stable_form_id`. |
| `Journey` | `origin` | `CreatedPlacement` | Ordinary |  |
| `Journey` | `arrival` | `CreatedPlacement` | Ordinary |  |
| `Journey` | `last_door` | `Option<CreatedPlacement>` | Ordinary |  |
| `Journey` | `arrives_at_hours` | `f64` | Ordinary |  |
| `KeywordChange` | `Add` | `` | Ordinary |  |
| `KeywordChange` | `Remove` | `` | Ordinary |  |
| `KeywordChange` | `Reset` | `` | Ordinary |  |
| `KeywordChanges` | `added` | `Vec<u32>` | Plugin record | Saved through `byroredux_core::stable_form_id`. |
| `KeywordChanges` | `removed` | `Vec<u32>` | Plugin record | Saved through `byroredux_core::stable_form_id`. |
| `KillRecords` | `dead_by_base` | `BTreeMap<u32,u32>` | Plugin record | Saved through `byroredux_core::stable_form_id`. |
| `KillRecords` | `killers` | `BTreeMap<u32,u32>` | Plugin record | Saved through `byroredux_core::stable_form_id`. |
| `KnownWords` | `0` | `BTreeSet<u32>` | Plugin record | Saved through `byroredux_core::stable_form_id`. |
| `LegacySkseModEventBuilder` | `event` | `EventId` | Ordinary |  |
| `LegacySkseModEventBuilder` | `arguments` | `Vec<LegacySkseModEventValue>` | Ordinary |  |
| `LegacySkseModEventBuilders` | `next_handle` | `u32` | Ordinary | Next ModEvent builder handle counter; handle 0 is the failure sentinel and is never stored. |
| `LegacySkseModEventBuilders` | `builders` | `BTreeMap<u32,LegacySkseModEventBuilder>` | Pool index | ModEvent builders keyed by runtime-created handle; restored with the builder table. |
| `LegacySkseModEventValue` | `Bool.0` | `bool` | Ordinary |  |
| `LegacySkseModEventValue` | `Int.0` | `i32` | Ordinary |  |
| `LegacySkseModEventValue` | `FloatBits.0` | `u32` | Ordinary |  |
| `LegacySkseModEventValue` | `String.0` | `String` | Ordinary |  |
| `LegacySkseModEventValue` | `Form.0` | `Option<FormRef>` | Plugin record | Durable plugin-record identity type. |
| `LevelUpPoints` | `skill_points` | `u32` | Ordinary |  |
| `LevelUpPoints` | `skill_point_fraction` | `f32` | Ordinary |  |
| `LevelUpPoints` | `perk_points` | `u32` | Ordinary |  |
| `LevelUpPoints` | `pool_picks` | `u32` | Ordinary |  |
| `LeveledActorPicks` | `picks` | `Picks` | Plugin record | `(reference, list) -> generated actor base`; keys and non-zero values are plugin records via `stable_picks`; value `0` is the sentinel "list gave nothing". |
| `LightFlicker` | `animation_flags` | `u32` | Ordinary |  |
| `LightFlicker` | `period_secs` | `f32` | Ordinary |  |
| `LightFlicker` | `intensity_amplitude` | `f32` | Ordinary |  |
| `LightFlicker` | `movement_amplitude` | `f32` | Ordinary |  |
| `LightFlicker` | `base_translation` | `[f32;3]` | Ordinary |  |
| `LightFlicker` | `phase_offset_secs` | `f32` | Ordinary |  |
| `LightSource` | `emitter` | `Emitter` | Ordinary |  |
| `LightSource` | `flags` | `u32` | Ordinary |  |
| `LightSource` | `dimmer` | `f32` | Ordinary |  |
| `LightSource` | `intensity` | `f32` | Ordinary |  |
| `LightSource` | `shadow_flags` | `u32` | Ordinary |  |
| `LinkedRefOverrides` | `links` | `HashMap<(u32,u32),u32>` | Plugin record | Plugin-record identity. |
| `LocRefTypeOverrides` | `types` | `BTreeMap<u32,Vec<u32>>` | Plugin record | `reference -> Vec<ref-type FormID>` via `stable_form_id::map_forms`. |
| `LocalFormId` | `0` | `u32` | Plugin record | Plugin-local record id; identity component of `FormIdPair`. |
| `LocationAliasBindings` | `bound` | `HashMap<QuestFormId,HashMap<i32,u32>>` | Plugin record | Saved through a custom stable-form codec. |
| `LocationClearState` | `cleared` | `std::collections::HashSet<u32>` | Plugin record | Saved through `byroredux_core::stable_form_id`. |
| `LocationClearState` | `dead_bosses` | `std::collections::HashSet<u32>` | Plugin record | Saved through `byroredux_core::stable_form_id`. |
| `LocationKeywordData` | `data` | `HashMap<(u32,u32),f32>` | Plugin record | Saved through `byroredux_core::stable_form_id`. |
| `LockOverride` | `Locked.lock_level` | `u8` | Ordinary |  |
| `LockOverride` | `Locked.key_form_id` | `Option<u32>` | Plugin record | Saved through `byroredux_core::stable_form_id`. |
| `LockOverride` | `Unlocked` | `` | Ordinary |  |
| `LockOverride` | `Broken.lock_level` | `u8` | Ordinary |  |
| `LockOverride` | `Broken.key_form_id` | `Option<u32>` | Plugin record | Saved through `byroredux_core::stable_form_id`. |
| `LockOverride` | `Broken.retried` | `bool` | Ordinary |  |
| `LockOverride` | `LockedOut.lock_level` | `u8` | Ordinary |  |
| `LockOverride` | `LockedOut.key_form_id` | `Option<u32>` | Plugin record | Saved through `byroredux_core::stable_form_id`. |
| `LockOverride` | `LockedOut.retried` | `bool` | Ordinary |  |
| `LuminanceShading` | `lum_emittance` | `f32` | Ordinary |  |
| `LuminanceShading` | `exposure_offset` | `f32` | Ordinary |  |
| `LuminanceShading` | `final_exposure_min` | `f32` | Ordinary |  |
| `LuminanceShading` | `final_exposure_max` | `f32` | Ordinary |  |
| `MapMarkers` | `visible` | `HashSet<u32>` | Plugin record | Saved through `byroredux_core::stable_form_id`. |
| `MapMarkers` | `fast_travel` | `HashSet<u32>` | Plugin record | Saved through `byroredux_core::stable_form_id`. |
| `MapMarkers` | `star_map_visible` | `HashSet<u32>` | Plugin record | Saved through `byroredux_core::stable_form_id`. |
| `Material` | `water_shader_flags` | `u32` | Ordinary |  |
| `Material` | `is_water_shader` | `bool` | Ordinary |  |
| `Material` | `emissive_color` | `[f32;3]` | Ordinary |  |
| `Material` | `emissive_mult` | `f32` | Ordinary |  |
| `Material` | `emissive_source` | `EmissiveSource` | Ordinary |  |
| `Material` | `specular_color` | `[f32;3]` | Ordinary |  |
| `Material` | `specular_authored` | `bool` | Ordinary |  |
| `Material` | `specular_strength` | `f32` | Ordinary |  |
| `Material` | `no_specular` | `bool` | Ordinary |  |
| `Material` | `diffuse_color` | `[f32;3]` | Ordinary |  |
| `Material` | `ambient_color` | `[f32;3]` | Ordinary |  |
| `Material` | `glossiness` | `f32` | Ordinary |  |
| `Material` | `uv_offset` | `[f32;2]` | Ordinary |  |
| `Material` | `uv_scale` | `[f32;2]` | Ordinary |  |
| `Material` | `alpha` | `f32` | Ordinary |  |
| `Material` | `env_map_scale` | `f32` | Ordinary |  |
| `Material` | `normal_map` | `Option<String>` | Ordinary |  |
| `Material` | `texture_path` | `Option<String>` | Ordinary |  |
| `Material` | `material_path` | `Option<String>` | Ordinary |  |
| `Material` | `glow_map` | `Option<String>` | Ordinary |  |
| `Material` | `detail_map` | `Option<String>` | Ordinary |  |
| `Material` | `detail_neutral` | `f32` | Ordinary |  |
| `Material` | `gloss_map` | `Option<String>` | Ordinary |  |
| `Material` | `dark_map` | `Option<String>` | Ordinary |  |
| `Material` | `vertex_color_mode` | `u8` | Ordinary |  |
| `Material` | `alpha_test` | `bool` | Ordinary |  |
| `Material` | `alpha_threshold` | `f32` | Ordinary |  |
| `Material` | `alpha_test_func` | `u8` | Ordinary |  |
| `Material` | `material_kind` | `u32` | Ordinary |  |
| `Material` | `source_shader_type` | `u32` | Ordinary |  |
| `Material` | `hair` | `crate::ecs::components::hair::HairClass` | Ordinary |  |
| `Material` | `wireframe` | `bool` | Ordinary |  |
| `Material` | `flat_shading` | `bool` | Ordinary |  |
| `Material` | `z_test` | `bool` | Ordinary |  |
| `Material` | `z_write` | `bool` | Ordinary |  |
| `Material` | `z_function` | `u8` | Ordinary |  |
| `Material` | `shader_type_fields` | `Option<Box<ShaderTypeFields>>` | Ordinary |  |
| `Material` | `effect_falloff` | `Option<EffectFalloff>` | Ordinary |  |
| `Material` | `wetness` | `Option<WetnessShading>` | Ordinary |  |
| `Material` | `luminance` | `Option<LuminanceShading>` | Ordinary |  |
| `Material` | `effect_shader_flags` | `u32` | Ordinary |  |
| `Material` | `translucency_subsurface_color` | `[f32;3]` | Ordinary |  |
| `Material` | `translucency_transmissive_scale` | `f32` | Ordinary |  |
| `Material` | `translucency_turbulence` | `f32` | Ordinary |  |
| `Material` | `lighting_effect_1` | `f32` | Ordinary |  |
| `Material` | `lighting_effect_2` | `f32` | Ordinary |  |
| `Material` | `subsurface_rolloff` | `f32` | Ordinary |  |
| `Material` | `rimlight_power` | `f32` | Ordinary |  |
| `Material` | `backlight_power` | `f32` | Ordinary |  |
| `Material` | `fresnel_power` | `f32` | Ordinary |  |
| `Material` | `greyscale_texture` | `Option<String>` | Ordinary |  |
| `Material` | `grayscale_to_palette_scale` | `f32` | Ordinary |  |
| `Material` | `metalness` | `f32` | Ordinary |  |
| `Material` | `roughness` | `f32` | Ordinary |  |
| `Material` | `ior` | `f32` | Ordinary |  |
| `Material` | `glass_fresnel_color` | `[f32;3]` | Ordinary |  |
| `Material` | `glass_refraction_scale` | `f32` | Ordinary |  |
| `Material` | `glass_blur_scale` | `f32` | Ordinary |  |
| `Material` | `glass_blur_scale_factor` | `f32` | Ordinary |  |
| `Material` | `subsurface` | `f32` | Ordinary |  |
| `Material` | `sheen` | `f32` | Ordinary |  |
| `Material` | `sheen_tint` | `f32` | Ordinary |  |
| `Material` | `anisotropic` | `f32` | Ordinary |  |
| `Material` | `texture_clamp_mode` | `u8` | Ordinary |  |
| `Material` | `parallax_height_in_alpha` | `bool` | Ordinary |  |
| `Material` | `src_blend_mode` | `u8` | Ordinary |  |
| `Material` | `dst_blend_mode` | `u8` | Ordinary |  |
| `Material` | `parallax_height_scale` | `f32` | Ordinary |  |
| `Material` | `parallax_max_passes` | `f32` | Ordinary |  |
| `MenuEventRegistration` | `owner` | `u32` | Plugin record | Saved through `byroredux_core::stable_form_id`. |
| `MenuEventRegistration` | `script` | `String` | Ordinary |  |
| `MenuEventRegistration` | `menu` | `String` | Ordinary |  |
| `MenuEventRegistrations` | `entries` | `Vec<MenuEventRegistration>` | Ordinary |  |
| `Meters` | `0` | `f32` | Ordinary |  |
| `MiscStats` | `counts` | `BTreeMap<String,i32>` | Ordinary |  |
| `ModEventRegistration` | `owner` | `u32` | Plugin record | Saved through `byroredux_core::stable_form_id`. |
| `ModEventRegistration` | `event` | `String` | Ordinary |  |
| `ModEventRegistration` | `callback` | `String` | Ordinary |  |
| `ModEventRegistrations` | `entries` | `Vec<ModEventRegistration>` | Ordinary |  |
| `MotionType` | `Static` | `` | Ordinary |  |
| `MotionType` | `Keyframed` | `` | Ordinary |  |
| `MotionType` | `Dynamic` | `` | Ordinary |  |
| `MotionType` | `CharacterKinematic` | `` | Ordinary |  |
| `Name` | `0` | `FixedString` | Pool index | Symbol index into the saved `StringPool` (`snapshot.strings`), restored in symbol order; not a plugin form. |
| `ObScriptLedger` | `fame` | `f32` | Ordinary |  |
| `ObScriptLedger` | `infamy` | `f32` | Ordinary |  |
| `ObScriptLedger` | `crime_gold` | `i32` | Ordinary |  |
| `ObScriptLedger` | `amount_sold_stolen` | `i32` | Ordinary |  |
| `ObScriptLedger` | `faction_flags` | `BTreeSet<(FactionFlag,u32)>` | Plugin record | Saved through a custom stable-form codec. |
| `ObScriptLedger` | `talked_to_player` | `BTreeSet<u32>` | Plugin record | Saved through `byroredux_core::stable_form_id`. |
| `ObScriptLedger` | `known_topics` | `BTreeSet<u32>` | Plugin record | Saved through `byroredux_core::stable_form_id`. |
| `ObScriptLedger` | `values` | `BTreeMap<(u16,u32),f32>` | Plugin record | Saved through `byroredux_core::stable_form_id`. |
| `ObScriptLedger` | `weapon_condition` | `BTreeMap<(u32,u32),f32>` | Plugin record | Saved through `byroredux_core::stable_form_id`. |
| `ObScriptLedger` | `last_targets` | `BTreeMap<u32,u32>` | Plugin record | Saved through `byroredux_core::stable_form_id`. |
| `ObScriptLedger` | `reactions` | `BTreeMap<(u32,u32),f32>` | Plugin record | Saved through `byroredux_core::stable_form_id`. |
| `ObScriptLedger` | `tag_skills` | `BTreeMap<u8,u8>` | Ordinary |  |
| `ObScriptLedger` | `stolen_goods` | `BTreeMap<u32,u32>` | Plugin record | Saved through `byroredux_core::stable_form_id`. |
| `ObScriptLedger` | `jail` | `Option<JailSentence>` | Ordinary |  |
| `ObScriptLedger` | `friend_hits` | `BTreeMap<(u32,u32),u32>` | Plugin record | Saved through `byroredux_core::stable_form_id`. |
| `ObScriptQuestLocals` | `values` | `std::collections::BTreeMap<u32,std::collections::BTreeMap<u16,f32>>` | Plugin record | Saved through a custom stable-form codec. |
| `ObScriptQuestLocals` | `delays` | `std::collections::BTreeMap<u32,f32>` | Plugin record | Saved through `byroredux_core::stable_form_id`. |
| `ObjectRef` | `Property.0` | `String` | Ordinary |  |
| `ObjectRef` | `Linked.from` | `Box<ObjectRef>` | Ordinary |  |
| `ObjectRef` | `Linked.keyword` | `Option<Box<ObjectRef>>` | Ordinary |  |
| `ObjectiveStatus` | `displayed` | `bool` | Ordinary |  |
| `ObjectiveStatus` | `completed` | `bool` | Ordinary |  |
| `ObjectiveStatus` | `failed` | `bool` | Ordinary |  |
| `OwnerOverrides` | `owners` | `std::collections::BTreeMap<u32,u32>` | Plugin record | `reference -> owner (faction/actor base)` via `stable_form_id::map_forms`; owner `0` clears it (sentinel). |
| `PapyrusFunctionAlias` | `provider` | `String` | Ordinary |  |
| `PapyrusFunctionAlias` | `function` | `String` | Ordinary |  |
| `PapyrusModEventSender` | `Owner` | `` | Ordinary |  |
| `PapyrusModEventSender` | `Resolved.0` | `Option<FormRef>` | Plugin record | Durable plugin-record identity type. |
| `PapyrusProviderArgument` | `Literal.0` | `ScriptValue` | Ordinary |  |
| `PapyrusProviderArgument` | `Local.name` | `String` | Ordinary |  |
| `PapyrusProviderArgument` | `Local.value_type` | `ScriptValueType` | Ordinary |  |
| `PapyrusProviderArgument` | `Value.value` | `Box<PapyrusProviderValue>` | Ordinary |  |
| `PapyrusProviderArgument` | `Value.value_type` | `ScriptValueType` | Ordinary |  |
| `PapyrusProviderArithmetic` | `Add` | `` | Ordinary |  |
| `PapyrusProviderArithmetic` | `Sub` | `` | Ordinary |  |
| `PapyrusProviderArithmetic` | `Mul` | `` | Ordinary |  |
| `PapyrusProviderArithmetic` | `Div` | `` | Ordinary |  |
| `PapyrusProviderArithmetic` | `Mod` | `` | Ordinary |  |
| `PapyrusProviderArithmetic` | `StrCat` | `` | Ordinary |  |
| `PapyrusProviderComparison` | `Equal` | `` | Ordinary |  |
| `PapyrusProviderComparison` | `NotEqual` | `` | Ordinary |  |
| `PapyrusProviderComparison` | `Less` | `` | Ordinary |  |
| `PapyrusProviderComparison` | `LessOrEqual` | `` | Ordinary |  |
| `PapyrusProviderComparison` | `Greater` | `` | Ordinary |  |
| `PapyrusProviderComparison` | `GreaterOrEqual` | `` | Ordinary |  |
| `PapyrusProviderCondition` | `Literal.0` | `bool` | Ordinary |  |
| `PapyrusProviderCondition` | `Local.0` | `String` | Ordinary |  |
| `PapyrusProviderCondition` | `Call.0` | `PapyrusProviderInvocation` | Ordinary |  |
| `PapyrusProviderCondition` | `Not.0` | `Box<PapyrusProviderCondition>` | Ordinary |  |
| `PapyrusProviderCondition` | `And.0` | `Box<PapyrusProviderCondition>` | Ordinary |  |
| `PapyrusProviderCondition` | `And.1` | `Box<PapyrusProviderCondition>` | Ordinary |  |
| `PapyrusProviderCondition` | `Or.0` | `Box<PapyrusProviderCondition>` | Ordinary |  |
| `PapyrusProviderCondition` | `Or.1` | `Box<PapyrusProviderCondition>` | Ordinary |  |
| `PapyrusProviderCondition` | `Compare.left` | `Box<PapyrusProviderValue>` | Ordinary |  |
| `PapyrusProviderCondition` | `Compare.operator` | `PapyrusProviderComparison` | Ordinary |  |
| `PapyrusProviderCondition` | `Compare.right` | `Box<PapyrusProviderValue>` | Ordinary |  |
| `PapyrusProviderContinuationQueue` | `pending` | `Vec<PendingPapyrusProviderContinuation>` | Ordinary |  |
| `PapyrusProviderInvocation` | `route` | `PapyrusProviderRoute` | Ordinary |  |
| `PapyrusProviderInvocation` | `receiver` | `Option<Box<PapyrusProviderArgument>>` | Ordinary |  |
| `PapyrusProviderInvocation` | `arguments` | `Vec<PapyrusProviderArgument>` | Ordinary |  |
| `PapyrusProviderInvocation` | `result` | `Option<ScriptResultDeclaration>` | Ordinary |  |
| `PapyrusProviderInvocation` | `result_object_type` | `Option<PapyrusProviderObjectType>` | Ordinary |  |
| `PapyrusProviderObjectType` | `ObjectReference` | `` | Ordinary |  |
| `PapyrusProviderRoute` | `qualified_name` | `String` | Ordinary |  |
| `PapyrusProviderRoute` | `declaration` | `ScriptFunctionDeclaration` | Ordinary |  |
| `PapyrusProviderStatement` | `Declare.name` | `String` | Ordinary |  |
| `PapyrusProviderStatement` | `Declare.value` | `ScriptValue` | Ordinary |  |
| `PapyrusProviderStatement` | `AssignCall.name` | `String` | Ordinary |  |
| `PapyrusProviderStatement` | `AssignCall.call` | `PapyrusProviderInvocation` | Ordinary |  |
| `PapyrusProviderStatement` | `AssignValue.name` | `String` | Ordinary |  |
| `PapyrusProviderStatement` | `AssignValue.value` | `PapyrusProviderValue` | Ordinary |  |
| `PapyrusProviderStatement` | `AssignValue.value_type` | `ScriptValueType` | Ordinary |  |
| `PapyrusProviderStatement` | `ArrayWritebackCall.name` | `String` | Ordinary |  |
| `PapyrusProviderStatement` | `ArrayWritebackCall.call` | `PapyrusProviderInvocation` | Ordinary |  |
| `PapyrusProviderStatement` | `Call.0` | `PapyrusProviderInvocation` | Ordinary |  |
| `PapyrusProviderStatement` | `RegisterModEvent.event_name` | `String` | Ordinary |  |
| `PapyrusProviderStatement` | `RegisterModEvent.callback` | `String` | Ordinary |  |
| `PapyrusProviderStatement` | `UnregisterModEvent.event_name` | `String` | Ordinary |  |
| `PapyrusProviderStatement` | `UnregisterAllModEvents` | `` | Ordinary |  |
| `PapyrusProviderStatement` | `SendModEvent.event_name` | `PapyrusProviderArgument` | Ordinary |  |
| `PapyrusProviderStatement` | `SendModEvent.string_arg` | `PapyrusProviderArgument` | Ordinary |  |
| `PapyrusProviderStatement` | `SendModEvent.number_arg` | `PapyrusProviderArgument` | Ordinary |  |
| `PapyrusProviderStatement` | `SendModEvent.sender` | `PapyrusModEventSender` | Ordinary |  |
| `PapyrusProviderStatement` | `Wait.seconds` | `f32` | Ordinary |  |
| `PapyrusProviderStatement` | `If.condition` | `Box<PapyrusProviderCondition>` | Ordinary |  |
| `PapyrusProviderStatement` | `If.then_branch` | `Vec<PapyrusProviderStatement>` | Ordinary |  |
| `PapyrusProviderStatement` | `If.else_branch` | `Vec<PapyrusProviderStatement>` | Ordinary |  |
| `PapyrusProviderValue` | `Literal.0` | `ScriptValue` | Ordinary |  |
| `PapyrusProviderValue` | `Local.0` | `String` | Ordinary |  |
| `PapyrusProviderValue` | `Call.0` | `PapyrusProviderInvocation` | Ordinary |  |
| `PapyrusProviderValue` | `Binary.left` | `Box<PapyrusProviderValue>` | Ordinary |  |
| `PapyrusProviderValue` | `Binary.operator` | `PapyrusProviderArithmetic` | Ordinary |  |
| `PapyrusProviderValue` | `Binary.right` | `Box<PapyrusProviderValue>` | Ordinary |  |
| `Parent` | `0` | `EntityId` | Entity handle | ECS `EntityId`/`EntityRef` handle; session-local, not a FormID. |
| `PatrolState` | `home` | `Vec3` | Ordinary |  |
| `PatrolState` | `target` | `Vec3` | Ordinary |  |
| `PatrolState` | `phase` | `WanderPhase` | Ordinary |  |
| `PatrolState` | `pick_count` | `u32` | Ordinary |  |
| `PendingFragmentExecution` | `context` | `QuestFormId` | Plugin record | Durable plugin-record identity type. |
| `PendingFragmentExecution` | `vmad` | `Option<ScriptInstanceData>` | Ordinary |  |
| `PendingFragmentExecution` | `effects` | `Vec<Effect>` | Ordinary |  |
| `PendingFragmentExecution` | `remaining_seconds` | `f32` | Ordinary |  |
| `PendingFragmentExecution` | `resume_when` | `FragmentResumeCondition` | Ordinary |  |
| `PendingLevel` | `tallies` | `[u16;8]` | Ordinary |  |
| `PendingLevel` | `picks` | `Vec<u8>` | Ordinary |  |
| `PendingPapyrusProviderContinuation` | `remaining_seconds` | `f32` | Ordinary |  |
| `PendingPapyrusProviderContinuation` | `statements` | `Vec<PapyrusProviderStatement>` | Ordinary |  |
| `PendingPapyrusProviderContinuation` | `locals` | `BTreeMap<String,ScriptValue>` | Ordinary |  |
| `PendingPapyrusProviderContinuation` | `principal` | `Option<PrincipalId>` | Ordinary |  |
| `PerkRank` | `perk_form_id` | `u32` | Plugin record | Saved through `byroredux_core::stable_form_id`. |
| `PerkRank` | `rank` | `u8` | Ordinary |  |
| `Perks` | `entries` | `Vec<PerkRank>` | Ordinary |  |
| `PipBoyNotes` | `notes` | `Vec<u32>` | Plugin record | Saved through `byroredux_core::stable_form_id`. |
| `PlayerAnimationEventRegistration` | `quest` | `QuestFormId` | Plugin record | Durable plugin-record identity type. |
| `PlayerAnimationEventRegistration` | `image_space_modifiers` | `Vec<ImageSpaceModifierApplication>` | Ordinary |  |
| `PlayerControlSelection` | `movement` | `bool` | Ordinary |  |
| `PlayerControlSelection` | `fighting` | `bool` | Ordinary |  |
| `PlayerControlSelection` | `camera_switching` | `bool` | Ordinary |  |
| `PlayerControlSelection` | `looking` | `bool` | Ordinary |  |
| `PlayerControlSelection` | `sneaking` | `bool` | Ordinary |  |
| `PlayerControlSelection` | `menu` | `bool` | Ordinary |  |
| `PlayerControlSelection` | `activation` | `bool` | Ordinary |  |
| `PlayerControlSelection` | `journal_tabs` | `bool` | Ordinary |  |
| `PlayerControlSelection` | `pov_type` | `i32` | Ordinary |  |
| `PlayerControlState` | `movement_enabled` | `bool` | Ordinary |  |
| `PlayerControlState` | `fighting_enabled` | `bool` | Ordinary |  |
| `PlayerControlState` | `camera_switching_enabled` | `bool` | Ordinary |  |
| `PlayerControlState` | `looking_enabled` | `bool` | Ordinary |  |
| `PlayerControlState` | `sneaking_enabled` | `bool` | Ordinary |  |
| `PlayerControlState` | `menu_enabled` | `bool` | Ordinary |  |
| `PlayerControlState` | `activation_enabled` | `bool` | Ordinary |  |
| `PlayerControlState` | `journal_tabs_enabled` | `bool` | Ordinary |  |
| `PlayerControlState` | `disabled_pov_type` | `i32` | Ordinary |  |
| `PlayerControlState` | `ai_driven` | `bool` | Ordinary |  |
| `PlayerControlState` | `hud_cart_mode` | `bool` | Ordinary |  |
| `PlayerPose` | `position` | `[f32;3]` | Ordinary |  |
| `PlayerPose` | `yaw` | `f32` | Ordinary |  |
| `PlayerPose` | `pitch` | `f32` | Ordinary |  |
| `PlayerPose` | `character_mode` | `bool` | Ordinary |  |
| `PluginId` | `0` | `u128` | Plugin record | Plugin UUID (128-bit; manual 32-hex serialization); identity component of `FormIdPair`. |
| `ProfileRecord` | `fingerprint` | `u64` | Ordinary |  |
| `ProfileRecord` | `plugins` | `Vec<HashedEntry>` | Ordinary |  |
| `ProfileRecord` | `mod_roots` | `Vec<String>` | Ordinary |  |
| `ProfileRecord` | `extensions` | `Vec<HashedEntry>` | Ordinary |  |
| `ProfileRecord` | `grants` | `Vec<String>` | Ordinary |  |
| `ProfileRecord` | `merge_policy` | `String` | Ordinary |  |
| `PropertyValue` | `Object.form_id` | `u32` | Plugin record | Script property `Object` FormID; `0` with an alias is the null form. |
| `PropertyValue` | `Object.alias` | `i16` | Ordinary | Alias index within the quest; `-1` means the form id is used directly (sentinel). |
| `PropertyValue` | `String.0` | `String` | Ordinary |  |
| `PropertyValue` | `Int32.0` | `i32` | Ordinary |  |
| `PropertyValue` | `Float.0` | `f32` | Ordinary |  |
| `PropertyValue` | `Bool.0` | `bool` | Ordinary |  |
| `PropertyValue` | `Array.0` | `Vec<PropertyValue>` | Ordinary |  |
| `PropertyValue` | `Struct.0` | `Vec<StructMember>` | Ordinary |  |
| `PropertyValue` | `Unknown.0` | `u8` | Ordinary |  |
| `QuestAliasInjectionState` | `inventory_grants` | `HashSet<(QuestFormId,i32,u32,u32,u32)>` | Plugin record | Saved through a custom stable-form codec. |
| `QuestAliasInjectionState` | `taken_quest_objects` | `HashSet<(QuestFormId,i32,u32)>` | Plugin record | Saved through a custom stable-form codec. |
| `QuestFormId` | `0` | `u32` | Plugin record | Saved through `byroredux_core::stable_form_id`. |
| `QuestObjectiveState` | `quests` | `HashMap<QuestFormId,HashMap<i32,ObjectiveStatus>>` | Plugin record | Saved through `byroredux_core::stable_form_id`. |
| `QuestRef` | `OwningQuest` | `` | Ordinary |  |
| `QuestRef` | `SelfRef` | `` | Ordinary |  |
| `QuestRef` | `Property.0` | `String` | Ordinary |  |
| `QuestScriptObjects` | `written` | `HashMap<QuestFormId,HashMap<ConditionStringId,ScriptObject>>` | Plugin record | Saved through `byroredux_core::stable_form_id`. |
| `QuestScriptVariables` | `written` | `VariableMap` | Plugin record | Saved through `byroredux_core::stable_form_id`. |
| `QuestStageData` | `current_stage` | `u16` | Ordinary |  |
| `QuestStageData` | `stages_done` | `HashSet<u16>` | Ordinary |  |
| `QuestStageData` | `status` | `QuestStatus` | Ordinary |  |
| `QuestStageData` | `active` | `bool` | Ordinary |  |
| `QuestStageState` | `quests` | `HashMap<QuestFormId,QuestStageData>` | Plugin record | Saved through `byroredux_core::stable_form_id`. |
| `QuestStatus` | `Running` | `` | Ordinary |  |
| `QuestStatus` | `Stopped` | `` | Ordinary |  |
| `QuestStatus` | `Completed` | `` | Ordinary |  |
| `QuestStatus` | `Failed` | `` | Ordinary |  |
| `RadiantIntensityRgb` | `0` | `[f32;3]` | Ordinary |  |
| `ReadiedSpell` | `0` | `Option<u32>` | Plugin record | Saved through `byroredux_core::stable_form_id`. |
| `ReferenceActivationBlocks` | `blocked` | `HashSet<u32>` | Plugin record | Saved through `byroredux_core::stable_form_id`. |
| `ReferenceDestruction` | `damage` | `f32` | Ordinary |  |
| `ReferenceDestruction` | `destroyed` | `bool` | Ordinary |  |
| `ReferenceEnableState` | `disabled` | `HashSet<u32>` | Plugin record | Saved through `byroredux_core::stable_form_id`. |
| `ReferenceEnableState` | `enabled` | `HashSet<u32>` | Plugin record | Saved through `byroredux_core::stable_form_id`. |
| `ReferenceFlags` | `no_favor` | `HashSet<u32>` | Plugin record | Saved through `byroredux_core::stable_form_id`. |
| `ReferenceFlags` | `actor_cause` | `HashMap<u32,u32>` | Plugin record | Saved through `byroredux_core::stable_form_id`. |
| `ReferenceFlags` | `ignore_friendly_hits` | `HashSet<u32>` | Plugin record | Saved through `byroredux_core::stable_form_id`. |
| `ReferenceFlags` | `can_do_command` | `HashSet<u32>` | Plugin record | Saved through `byroredux_core::stable_form_id`. |
| `ReferenceLockState` | `overrides` | `HashMap<u32,LockOverride>` | Plugin record | Saved through `byroredux_core::stable_form_id`. |
| `ReferenceMotionTypeState` | `overrides` | `HashMap<u32,byroredux_core::ecs::components::MotionType>` | Plugin record | Saved through `byroredux_core::stable_form_id`. |
| `ReferenceScriptState` | `script_parked` | `HashSet<u32>` | Plugin record | Saved through `byroredux_core::stable_form_id`. |
| `ResearchState` | `contributed` | `BTreeMap<(u32,u32),u32>` | Plugin record | Saved through `byroredux_core::stable_form_id`. |
| `ResearchState` | `completed` | `BTreeSet<u32>` | Plugin record | Saved through `byroredux_core::stable_form_id`. |
| `Retention` | `count` | `u32` | Ordinary |  |
| `Retention` | `tag` | `Option<String>` | Ordinary |  |
| `RumbleOnActivate` | `camera_intensity` | `f32` | Ordinary |  |
| `RumbleOnActivate` | `duration` | `f32` | Ordinary |  |
| `RumbleOnActivate` | `repeatable` | `bool` | Ordinary |  |
| `RumbleOnActivate` | `shake_left` | `f32` | Ordinary |  |
| `RumbleOnActivate` | `shake_right` | `f32` | Ordinary |  |
| `RumbleOnActivate` | `state` | `RumbleState` | Ordinary |  |
| `RumbleState` | `Active` | `` | Ordinary |  |
| `RumbleState` | `Busy.wait_remaining_secs` | `f32` | Ordinary |  |
| `RumbleState` | `Inactive` | `` | Ordinary |  |
| `SavedActiveEffect` | `source` | `u32` | Plugin record | Saved through `byroredux_core::stable_form_id`. |
| `SavedActiveEffect` | `mgef` | `u32` | Plugin record | Saved through `byroredux_core::stable_form_id`. |
| `SavedActiveEffect` | `caster` | `u32` | Plugin record | Saved through `byroredux_core::stable_form_id`. |
| `SavedActiveEffect` | `script` | `u32` | Plugin record | Saved through `byroredux_core::stable_form_id`. |
| `SavedActiveEffect` | `duration` | `f32` | Ordinary |  |
| `SavedActiveEffect` | `indefinite` | `bool` | Ordinary |  |
| `SavedActiveEffect` | `elapsed` | `f32` | Ordinary |  |
| `SavedActiveEffect` | `started` | `bool` | Ordinary |  |
| `SavedActiveEffect` | `ending` | `bool` | Ordinary |  |
| `SavedActiveEffect` | `value` | `Option<SavedValueEffect>` | Ordinary |  |
| `SavedActiveEffect` | `ticks` | `u32` | Ordinary |  |
| `SavedActiveEffect` | `locals` | `Vec<(u16,f32)>` | Ordinary |  |
| `SavedActiveEffect` | `ref_locals` | `Vec<(u16,u32)>` | Plugin record | Saved through a custom stable-form codec. |
| `SavedActiveEffect` | `suspended` | `bool` | Ordinary |  |
| `SavedActiveEffect` | `effect_index` | `u16` | Ordinary |  |
| `SavedActiveMagicEffects` | `0` | `Vec<SavedActiveEffect>` | Ordinary |  |
| `SavedActorValues` | `0` | `Vec<(FormIdPair,ActorValue)>` | Plugin record | Durable plugin-record identity type. |
| `SavedActorValues` | `1` | `Vec<(FormIdPair,FormIdPair,FormIdPair)>` | Plugin record | Durable plugin-record identity type. |
| `SavedActorVitals` | `health` | `FormIdPair` | Plugin record | Durable plugin-record identity type. |
| `SavedForceGreet` | `topic` | `Option<u32>` | Plugin record | Saved through `byroredux_core::stable_form_id`. |
| `SavedForceGreet` | `radius` | `f32` | Ordinary |  |
| `SavedPersistentReferenceStates` | `rows` | `Vec<(FormIdPair,SavedReferenceState)>` | Plugin record | `reference FormIdPair -> SavedReferenceState`; an absent reference plugin drops the row. |
| `SavedPersistentReferenceStates` | `scripts` | `Vec<(FormIdPair,ScriptState)>` | Plugin record | `reference FormIdPair -> ScriptState`; an absent reference plugin drops the row. |
| `SavedReferenceState` | `inventory` | `Option<Vec<StoredStack>>` | Ordinary |  |
| `SavedReferenceState` | `equipment` | `Option<EquipmentSlots>` | Ordinary |  |
| `SavedReferenceState` | `weapon` | `Option<EquippedWeapon>` | Ordinary |  |
| `SavedReferenceState` | `actor_values` | `Option<byroredux_scripting::actor_value_save::SavedActorValues>` | Ordinary |  |
| `SavedReferenceState` | `spells` | `Option<Vec<u32>>` | Plugin record | Saved through `byroredux_core::stable_form_id`. |
| `SavedReferenceState` | `perks` | `Option<byroredux_core::character::Perks>` | Ordinary |  |
| `SavedReferenceState` | `control` | `Option<byroredux_scripting::ActorControlState>` | Ordinary |  |
| `SavedReferenceState` | `bleedout` | `Option<byroredux_scripting::Bleedout>` | Ordinary |  |
| `SavedReferenceState` | `dismember` | `Option<byroredux_core::character::DismemberRecord>` | Ordinary |  |
| `SavedReferenceState` | `script_package` | `Option<byroredux_scripting::script_packages::ScriptPackage>` | Ordinary |  |
| `SavedReferenceState` | `dead` | `bool` | Ordinary |  |
| `SavedReferenceState` | `corpse_pose` | `Option<(byroredux_core::math::Vec3,byroredux_core::math::Quat)>` | Ordinary |  |
| `SavedReferenceState` | `picked_up` | `bool` | Ordinary |  |
| `SavedReferenceState` | `magic_effects` | `Option<byroredux_scripting::actor_value_save::SavedActiveMagicEffects>` | Ordinary |  |
| `SavedReferenceState` | `weapon_drawn` | `bool` | Ordinary |  |
| `SavedReferenceState` | `ignore_crime` | `bool` | Ordinary |  |
| `SavedReferenceState` | `additions_only` | `bool` | Ordinary |  |
| `SavedScriptVariables` | `values` | `HashMap<ConditionStringId,f32>` | Ordinary |  |
| `SavedScriptVariables` | `references` | `Vec<(ConditionStringId,ConditionStringId,byroredux_core::stable_form_id::SavedForm)>` | Plugin record | Durable plugin-record identity type. |
| `SavedSkillProgress` | `0` | `Vec<(FormIdPair,f32)>` | Plugin record | Durable plugin-record identity type. |
| `SavedTimedRestoration` | `source_form_id` | `u32` | Plugin record | Saved through `byroredux_core::stable_form_id`. |
| `SavedTimedRestoration` | `actor_value` | `FormIdPair` | Plugin record | Durable plugin-record identity type. |
| `SavedTimedRestoration` | `per_second` | `f32` | Ordinary |  |
| `SavedTimedRestoration` | `remaining` | `f64` | Ordinary |  |
| `SavedTimedRestorations` | `0` | `Vec<SavedTimedRestoration>` | Ordinary |  |
| `SavedValueEffect` | `actor_value` | `FormIdPair` | Plugin record | Durable plugin-record identity type. |
| `SavedValueEffect` | `amount` | `f32` | Ordinary |  |
| `SavedValueEffect` | `recover` | `bool` | Ordinary |  |
| `ScannedReferences` | `scanned` | `BTreeSet<u32>` | Plugin record | Saved through `byroredux_core::stable_form_id`. |
| `ScriptFunctionDeclaration` | `id` | `ScriptFunctionId` | Ordinary |  |
| `ScriptFunctionDeclaration` | `component` | `ComponentId` | Ordinary |  |
| `ScriptFunctionDeclaration` | `parameters` | `Vec<ScriptParameterDeclaration>` | Ordinary |  |
| `ScriptFunctionDeclaration` | `result` | `Option<ScriptResultDeclaration>` | Ordinary |  |
| `ScriptFunctionDeclaration` | `papyrus` | `Option<PapyrusFunctionAlias>` | Ordinary |  |
| `ScriptFunctionDeclaration` | `description` | `String` | Ordinary |  |
| `ScriptInstance` | `name` | `String` | Ordinary |  |
| `ScriptInstance` | `status` | `u8` | Ordinary |  |
| `ScriptInstance` | `properties` | `Vec<ScriptProperty>` | Ordinary |  |
| `ScriptInstanceData` | `version` | `i16` | Ordinary |  |
| `ScriptInstanceData` | `object_format` | `i16` | Ordinary |  |
| `ScriptInstanceData` | `scripts` | `Vec<ScriptInstance>` | Ordinary |  |
| `ScriptObject` | `None` | `` | Sentinel or null | Explicit null/empty value variant; written as the variant, never a form. |
| `ScriptObject` | `Form.0` | `u32` | Plugin record | Saved through `byroredux_core::stable_form_id`. |
| `ScriptObject` | `Alias.quest` | `u32` | Plugin record | Saved through `byroredux_core::stable_form_id`. |
| `ScriptObject` | `Alias.alias` | `i16` | Ordinary |  |
| `ScriptObject` | `Str.0` | `String` | Ordinary |  |
| `ScriptObject` | `Int.0` | `i32` | Ordinary |  |
| `ScriptObject` | `Float.0` | `f32` | Ordinary |  |
| `ScriptObject` | `Bool.0` | `bool` | Ordinary |  |
| `ScriptObject` | `Array.0` | `Vec<ScriptObject>` | Ordinary |  |
| `ScriptObject` | `Struct.0` | `Vec<(String,ScriptObject)>` | Ordinary |  |
| `ScriptPackage` | `package` | `u32` | Plugin record | Saved through `byroredux_core::stable_form_id`. |
| `ScriptPackage` | `constrained` | `bool` | Ordinary |  |
| `ScriptPackage` | `running_secs` | `Option<f32>` | Ordinary |  |
| `ScriptParameterDeclaration` | `id` | `ScriptParameterId` | Ordinary |  |
| `ScriptParameterDeclaration` | `value_type` | `ScriptValueType` | Ordinary |  |
| `ScriptParameterDeclaration` | `optional` | `bool` | Ordinary |  |
| `ScriptProperty` | `name` | `String` | Ordinary |  |
| `ScriptProperty` | `status` | `u8` | Ordinary |  |
| `ScriptProperty` | `value` | `PropertyValue` | Ordinary |  |
| `ScriptResultDeclaration` | `value_type` | `ScriptValueType` | Ordinary |  |
| `ScriptResultDeclaration` | `optional` | `bool` | Ordinary |  |
| `ScriptState` | `two_state` | `Option<byroredux_scripting::TwoStateActivator>` | Ordinary |  |
| `ScriptState` | `variables` | `Option<byroredux_scripting::ScriptVariables>` | Ordinary |  |
| `ScriptState` | `timer` | `Option<byroredux_scripting::ScriptTimer>` | Ordinary |  |
| `ScriptState` | `rumble` | `Option<byroredux_scripting::papyrus_demo::RumbleOnActivate>` | Ordinary |  |
| `ScriptTimer` | `id` | `u32` | Ordinary | Caller-assigned timer id echoed in `TimerExpired`. |
| `ScriptTimer` | `remaining` | `f32` | Ordinary |  |
| `ScriptUpdates` | `registrations` | `Vec<UpdateRegistration>` | Ordinary |  |
| `ScriptUpdates` | `seconds` | `f64` | Ordinary |  |
| `ScriptUpdates` | `game_hours` | `Option<f64>` | Ordinary |  |
| `ScriptValue` | `None` | `` | Sentinel or null | Explicit null/empty value variant; written as the variant, never a form. |
| `ScriptValue` | `Boolean.0` | `bool` | Ordinary |  |
| `ScriptValue` | `Integer.0` | `i64` | Ordinary |  |
| `ScriptValue` | `Float.0` | `f32` | Ordinary |  |
| `ScriptValue` | `String.0` | `String` | Ordinary |  |
| `ScriptValue` | `Form.0` | `FormRef` | Plugin record | Durable plugin-record identity type. |
| `ScriptValue` | `Entity.0` | `EntityRef` | Entity handle | SDK `EntityRef` handle (session-local); an entity-bound provider continuation is dropped on load. |
| `ScriptValue` | `BooleanArray.0` | `Vec<bool>` | Ordinary |  |
| `ScriptValue` | `IntegerArray.0` | `Vec<i64>` | Ordinary |  |
| `ScriptValue` | `FloatArray.0` | `Vec<f32>` | Ordinary |  |
| `ScriptValue` | `StringArray.0` | `Vec<String>` | Ordinary |  |
| `ScriptValue` | `FormArray.0` | `Vec<Option<FormRef>>` | Plugin record | Durable plugin-record identity type. |
| `ScriptValue` | `EntityArray.0` | `Vec<Option<EntityRef>>` | Entity handle | Array of SDK `EntityRef` handles (session-local); an entity-bound provider continuation is dropped on load. |
| `ScriptValueType` | `Boolean` | `` | Ordinary |  |
| `ScriptValueType` | `Integer` | `` | Ordinary |  |
| `ScriptValueType` | `Float` | `` | Ordinary |  |
| `ScriptValueType` | `String` | `` | Ordinary |  |
| `ScriptValueType` | `Form` | `` | Ordinary |  |
| `ScriptValueType` | `Entity` | `` | Ordinary |  |
| `ScriptValueType` | `BooleanArray` | `` | Ordinary |  |
| `ScriptValueType` | `IntegerArray` | `` | Ordinary |  |
| `ScriptValueType` | `FloatArray` | `` | Ordinary |  |
| `ScriptValueType` | `StringArray` | `` | Ordinary |  |
| `ScriptValueType` | `FormArray` | `` | Ordinary |  |
| `ScriptValueType` | `EntityArray` | `` | Ordinary |  |
| `ScriptedFactionChanges` | `by_reference` | `HashMap<u32,Vec<(u32,Option<i8>)>>` | Plugin record | Saved through a custom stable-form codec. |
| `ScriptedIds` | `count` | `u32` | Ordinary | Next script-created FormID counter (low 23 bits); the created ids live in `CreatedReference.form_id`. |
| `ScriptedKeywords` | `0` | `HashMap<u32,KeywordChanges>` | Plugin record | Saved through `byroredux_core::stable_form_id`. |
| `ScriptedRelationships` | `0` | `HashMap<(u32,u32),i8>` | Plugin record | Saved through a custom stable-form codec. |
| `Seated` | `furniture` | `EntityId` | Entity handle | ECS `EntityId`/`EntityRef` handle; session-local, not a FormID. |
| `Seated` | `animation_restore` | `SeatedAnimationRestore` | Ordinary |  |
| `SeatedAnimationRestore` | `clip_handle` | `u32` | Ordinary | Session-local `AnimationClipRegistry` index validated by `validate_animation`. |
| `SeatedAnimationRestore` | `local_time` | `f32` | Ordinary |  |
| `SeatedAnimationRestore` | `prev_time` | `f32` | Ordinary |  |
| `SeatedAnimationRestore` | `playing` | `bool` | Ordinary |  |
| `SeatedAnimationRestore` | `speed` | `f32` | Ordinary |  |
| `ShaderTypeFields` | `skin_tint_color` | `Option<[f32;3]>` | Ordinary |  |
| `ShaderTypeFields` | `skin_tint_alpha` | `Option<f32>` | Ordinary |  |
| `ShaderTypeFields` | `hair_tint_color` | `Option<[f32;3]>` | Ordinary |  |
| `ShaderTypeFields` | `eye_cubemap_scale` | `Option<f32>` | Ordinary |  |
| `ShaderTypeFields` | `eye_left_reflection_center` | `Option<[f32;3]>` | Ordinary |  |
| `ShaderTypeFields` | `eye_right_reflection_center` | `Option<[f32;3]>` | Ordinary |  |
| `ShaderTypeFields` | `parallax_max_passes` | `Option<f32>` | Ordinary |  |
| `ShaderTypeFields` | `parallax_height_scale` | `Option<f32>` | Ordinary |  |
| `ShaderTypeFields` | `multi_layer_inner_thickness` | `Option<f32>` | Ordinary |  |
| `ShaderTypeFields` | `multi_layer_refraction_scale` | `Option<f32>` | Ordinary |  |
| `ShaderTypeFields` | `multi_layer_inner_layer_scale` | `Option<[f32;2]>` | Ordinary |  |
| `ShaderTypeFields` | `multi_layer_envmap_strength` | `Option<f32>` | Ordinary |  |
| `ShaderTypeFields` | `sparkle_parameters` | `Option<[f32;4]>` | Ordinary |  |
| `SkillUseLevel` | `major_increases` | `u16` | Ordinary |  |
| `SkillUseLevel` | `attribute_tallies` | `[u16;8]` | Ordinary |  |
| `SkillUseLevel` | `pending` | `Vec<PendingLevel>` | Ordinary |  |
| `SmNodeRuntime` | `fired` | `Vec<bool>` | Ordinary |  |
| `SmNodeRuntime` | `last_fire_hours` | `Vec<f32>` | Ordinary |  |
| `SmNodeRuntime` | `last_node_fire_hours` | `f32` | Ordinary |  |
| `SpeakingLine` | `topic_form_id` | `u32` | Plugin record | Saved through `byroredux_core::stable_form_id`. |
| `SpeakingLine` | `info_form_id` | `Option<u32>` | Plugin record | Saved through `byroredux_core::stable_form_id`. |
| `SpeakingLine` | `remaining` | `f32` | Ordinary |  |
| `SpeakingLine` | `started` | `bool` | Ordinary |  |
| `SpeechcraftOutcomes` | `bribed` | `BTreeSet<u32>` | Plugin record | Saved through `byroredux_core::stable_form_id`. |
| `SpeechcraftOutcomes` | `intimidated` | `BTreeSet<u32>` | Plugin record | Saved through `byroredux_core::stable_form_id`. |
| `SpellList` | `0` | `Vec<u32>` | Plugin record | Saved through `byroredux_core::stable_form_id`. |
| `StorageUtilValues` | `objects` | `std::collections::BTreeMap<String,ValueDoc>` | Plugin record | PapyrusUtil object store; form keys and `form` values are text `0x<local>/<plugin>`, stable by construction and not translated. |
| `StoredStack` | `base_form_id` | `u32` | Plugin record | Item base FormID through `stable_form_id`; absent plugin empties the stack. |
| `StoredStack` | `count` | `u32` | Ordinary | Stack count. |
| `StoredStack` | `instance` | `Option<ItemInstance>` | Ordinary |  |
| `StoryEventAliasFill` | `0` | `HashMap<QuestFormId,StoryEventFill>` | Plugin record | Saved through `byroredux_core::stable_form_id`. |
| `StoryEventFill` | `reference_forms` | `[Option<u32>;2]` | Plugin record | Saved through a custom stable-form codec. |
| `StoryManagerNodeState` | `nodes` | `HashMap<u32,SmNodeRuntime>` | Plugin record | Saved through `byroredux_core::stable_form_id`. |
| `StreamStateSnapshots` | `by_form_id` | `Rows` | Plugin record | Saved through a custom stable-form codec. |
| `StructMember` | `name` | `String` | Ordinary |  |
| `StructMember` | `flags` | `u8` | Ordinary |  |
| `StructMember` | `value` | `PropertyValue` | Ordinary |  |
| `Transform` | `translation` | `Vec3` | Ordinary |  |
| `Transform` | `rotation` | `Quat` | Ordinary |  |
| `Transform` | `scale` | `f32` | Ordinary |  |
| `TravelState` | `destination` | `Vec3` | Ordinary |  |
| `TwoStateActivator` | `is_open` | `bool` | Ordinary |  |
| `TwoStateActivator` | `is_animating` | `bool` | Ordinary |  |
| `TwoStateActivator` | `do_once` | `bool` | Ordinary |  |
| `TwoStateActivator` | `activated_once` | `bool` | Ordinary |  |
| `UpdateClock` | `RealTime` | `` | Ordinary |  |
| `UpdateClock` | `GameTime` | `` | Ordinary |  |
| `UpdateRegistration` | `owner` | `u32` | Plugin record | Saved through `byroredux_core::stable_form_id`. |
| `UpdateRegistration` | `script` | `String` | Ordinary |  |
| `UpdateRegistration` | `clock` | `UpdateClock` | Ordinary |  |
| `UpdateRegistration` | `recurring` | `bool` | Ordinary |  |
| `UpdateRegistration` | `timer` | `Option<i32>` | Ordinary | Caller-assigned `StartTimer` id; not a form. |
| `UpdateRegistration` | `interval` | `f32` | Ordinary |  |
| `UpdateRegistration` | `due` | `Option<f64>` | Ordinary |  |
| `ValueDoc` | `root` | `Json` | Ordinary |  |
| `ValueExpr` | `Literal.0` | `f32` | Ordinary |  |
| `ValueExpr` | `Stage.0` | `QuestRef` | Ordinary |  |
| `ValueExpr` | `Global.0` | `ObjectRef` | Ordinary |  |
| `ValueExpr` | `QuestVariable.0` | `QuestRef` | Ordinary |  |
| `ValueExpr` | `QuestVariable.1` | `String` | Ordinary |  |
| `ValueExpr` | `ItemCount.0` | `ActorRef` | Ordinary |  |
| `ValueExpr` | `ItemCount.1` | `ObjectRef` | Ordinary |  |
| `ValueExpr` | `Distance.0` | `ActorRef` | Ordinary |  |
| `ValueExpr` | `Distance.1` | `ActorRef` | Ordinary |  |
| `ValueExpr` | `RelationshipRank.0` | `ActorRef` | Ordinary |  |
| `ValueExpr` | `RelationshipRank.1` | `ActorRef` | Ordinary |  |
| `ValueExpr` | `Level.0` | `ActorRef` | Ordinary |  |
| `ValueExpr` | `RandomInt.0` | `i32` | Ordinary |  |
| `ValueExpr` | `RandomInt.1` | `i32` | Ordinary |  |
| `ValueExpr` | `Local.0` | `String` | Ordinary |  |
| `ValueExpr` | `Arith.0` | `Box<ValueExpr>` | Ordinary |  |
| `ValueExpr` | `Arith.1` | `ArithOp` | Ordinary |  |
| `ValueExpr` | `Arith.2` | `Box<ValueExpr>` | Ordinary |  |
| `ValueExpr` | `ActorValue.0` | `ActorRef` | Ordinary |  |
| `ValueExpr` | `ActorValue.1` | `ObjectRef` | Ordinary |  |
| `ValueExpr` | `ActorValueNamed.0` | `ActorRef` | Ordinary |  |
| `ValueExpr` | `ActorValueNamed.1` | `String` | Ordinary |  |
| `ValueExpr` | `ActorValueReading.0` | `ActorValueReading` | Ordinary |  |
| `ValueExpr` | `ActorValueReading.1` | `ActorRef` | Ordinary |  |
| `ValueExpr` | `ActorValueReading.2` | `ActorValueArg` | Ordinary |  |
| `ValueExpr` | `MiscStat.0` | `String` | Ordinary |  |
| `ValueExpr` | `LocationKeywordData.0` | `ObjectRef` | Ordinary |  |
| `ValueExpr` | `LocationKeywordData.1` | `ObjectRef` | Ordinary |  |
| `ValueExpr` | `Abs.0` | `Box<ValueExpr>` | Ordinary |  |
| `VisibilityMask` | `0` | `u8` | Ordinary |  |
| `VmFrame` | `script` | `String` | Ordinary |  |
| `VmFrame` | `function` | `String` | Ordinary |  |
| `VmFrame` | `owner` | `u32` | Plugin record | Saved through `byroredux_core::stable_form_id`. |
| `VmFrame` | `defined_in` | `String` | Ordinary |  |
| `VmFrame` | `state` | `Option<String>` | Ordinary |  |
| `VmFrame` | `path` | `Vec<VmStep>` | Ordinary |  |
| `VmFrame` | `locals` | `Vec<(String,VmStored)>` | Ordinary |  |
| `VmModEventBuilders` | `0` | `byroredux_sdk::event::LegacySkseModEventBuilders` | Ordinary |  |
| `VmResume` | `frames` | `Vec<VmFrame>` | Ordinary |  |
| `VmResume` | `carried_steps` | `u32` | Ordinary |  |
| `VmResume` | `answer` | `Option<i32>` | Ordinary |  |
| `VmStep` | `Statement.0` | `u32` | Ordinary |  |
| `VmStep` | `Branch.0` | `u32` | Ordinary |  |
| `VmStep` | `Replay.0` | `u32` | Ordinary |  |
| `VmStored` | `None` | `` | Sentinel or null | Explicit null/empty value variant; written as the variant, never a form. |
| `VmStored` | `Bool.0` | `bool` | Ordinary |  |
| `VmStored` | `Int.0` | `i32` | Ordinary |  |
| `VmStored` | `Float.0` | `f32` | Ordinary |  |
| `VmStored` | `Str.0` | `String` | Ordinary |  |
| `VmStored` | `Form.0` | `u32` | Plugin record | Saved through `byroredux_core::stable_form_id`. |
| `VmStored` | `Alias.quest` | `u32` | Plugin record | Saved through `byroredux_core::stable_form_id`. |
| `VmStored` | `Alias.alias` | `i16` | Ordinary |  |
| `VmStored` | `Array.0` | `Vec<VmStored>` | Ordinary |  |
| `WanderPhase` | `Walking` | `` | Ordinary |  |
| `WanderPhase` | `Paused.remaining` | `f32` | Ordinary |  |
| `WanderState` | `home` | `Vec3` | Ordinary |  |
| `WanderState` | `target` | `Vec3` | Ordinary |  |
| `WanderState` | `phase` | `WanderPhase` | Ordinary |  |
| `WanderState` | `pick_count` | `u32` | Ordinary |  |
| `WetnessShading` | `spec_scale` | `f32` | Ordinary |  |
| `WetnessShading` | `spec_power` | `f32` | Ordinary |  |
| `WetnessShading` | `min_var` | `f32` | Ordinary |  |
| `WetnessShading` | `env_map_scale` | `f32` | Ordinary |  |
| `WetnessShading` | `fresnel_power` | `f32` | Ordinary |  |
| `Dead` | `(unit)` | `` | Ordinary | Unit marker: presence is the flag; no serialized fields. |
| `Escorted` | `(unit)` | `` | Ordinary | Unit marker: presence is the flag; no serialized fields. |
| `IgnoreCrime` | `(unit)` | `` | Ordinary | Unit marker: presence is the flag; no serialized fields. |
| `Sneaking` | `(unit)` | `` | Ordinary | Unit marker: presence is the flag; no serialized fields. |
| `Traveled` | `(unit)` | `` | Ordinary | Unit marker: presence is the flag; no serialized fields. |
| `WeaponDrawn` | `(unit)` | `` | Ordinary | Unit marker: presence is the flag; no serialized fields. |

## Completeness record

The guard is `byroredux/src/save_io/stable_form_id_guard_tests.rs`:

- `the_field_catalog_matches_every_registered_column_and_serialized_shape` parses this catalog, compares the 131 registered columns against `build_save_registry()`, walks every root wire type through its serialized fields and nested types (including aliases and `serde(from/into)` substitutions), and fails on any unclassified column, field, stale row or class that disagrees with its source annotation. It also checks every `STABLE` column has at least one plugin-record field and every `NO_FORM_IDS` column has none.
- `runtime_created_ids_and_sentinels_keep_their_own_meaning` pins the `Runtime-created id` and `Sentinel or null` classes against a changed load order (created FormIDs, synthetic alias-owner ids and sentinel zero values stay numbers, never plugin forms).
- `entity_handles_pool_indices_and_durable_forms_are_not_translated` pins `Entity handle`, `Pool index` and durable-by-construction fields (handles and indices are untouched by the translator; `FormRef`, `FormIdPair` and `FormIdPair`-backed codecs stay load-order independent).
- `all_stable_form_id_fields_follow_a_shifted_plugin` covers every adapter shape, including the newly marked `ActorBaseProtectionOverrides`, `AnimArchetypeOverrides`, `VmStored` / `VmFrame` and `SavedScriptVariables` fields.

The owner-run live scenario and the PRD's exit criteria remain separate from this static catalog; this document records the complete field classification at this revision.
